//! The page and everything it asks for.
use crate::film::{self, Result};
use crate::library::{safe_name, wish, From, Library, Order};
use crate::login::{Login, Next};
use crate::builder;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path as At, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::middleware::{self, Next as Then};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

const PAGE: &str = include_str!("../web/index.html");
const SCRIPT: &str = include_str!("../web/app.js");
const EDITOR: &str = include_str!("../web/editor.js");

pub struct Options {
    pub port: u16,
    /// Reachable from other computers, so everyone must sign in.
    pub public: bool,
    pub folder: PathBuf,
    pub videos: PathBuf,
    /// Where people open the page, if it cannot be told from their requests.
    pub address: Option<String>,
}

struct App {
    lib: Library,
    login: Option<Login>,
    port: u16,
    address: Option<String>,
    /// Only a few small pictures are taken out of clips at once.
    stills: tokio::sync::Semaphore,
    /// Only one time estimate at once: they use the processor.
    estimate: tokio::sync::Mutex<()>,
    /// Stops working out a size that nobody is waiting for any more.
    expecting: std::sync::Mutex<Arc<AtomicBool>>,
    /// What the last tried film taught, so another quality can be answered at once.
    tried: tokio::sync::Mutex<Option<(String, [f64; 2])>>,
}
type S = State<Arc<App>>;

impl App {
    /// Stops the size being worked out now, and gives the next one its own stop.
    fn stop_expecting(&self) -> Arc<AtomicBool> {
        let new = Arc::<AtomicBool>::default();
        std::mem::replace(&mut *self.expecting.lock().unwrap_or_else(|e| e.into_inner()), new.clone()).store(true, Ordering::Relaxed);
        new
    }
}

/// An error people can read, with the right number for the browser.
struct Oops(StatusCode, String);
impl<T: ToString> std::convert::From<T> for Oops {
    fn from(e: T) -> Self {
        Oops(StatusCode::BAD_REQUEST, e.to_string())
    }
}
impl IntoResponse for Oops {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
type Reply = std::result::Result<Json<Value>, Oops>;

fn done() -> Reply {
    Ok(Json(json!({})))
}

/// Runs work that takes a while without holding up other people's requests.
async fn aside<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.unwrap_or_else(|_| Err("Something went wrong with that file.".into()))
}

pub fn run(o: Options) -> Result<()> {
    let lib = Library::open(o.folder.clone(), o.videos, !o.public)?;
    let login = if o.public { Some(Login::open(o.folder.join("account.json"))?) } else { None };
    let app = Arc::new(App { lib, login, port: o.port, address: o.address.map(|a| a.trim_end_matches('/').to_string()), stills: tokio::sync::Semaphore::new(2), estimate: Default::default(), expecting: Default::default(), tried: Default::default() });
    tokio::runtime::Runtime::new().map_err(|e| e.to_string())?.block_on(async move {
        let place = if o.public { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
        let socket = tokio::net::TcpListener::bind((std::net::Ipv4Addr::from(place), o.port)).await.map_err(|_| format!("Port {} is busy. Vundu_AAV may already be open, or choose another: --port {}", o.port, o.port.wrapping_add(1)))?;
        let url = format!("http://localhost:{}", o.port);
        println!("Vundu_AAV {} is running. Open {}\nFilms are kept in {}", env!("CARGO_PKG_VERSION"), app.address.as_deref().unwrap_or(&url), o.folder.display());
        if let Some(c) = app.login.as_ref().and_then(|l| l.code()) {
            println!("\n  Setup code: {c}\n\nType it on the page to become the owner of this server.");
        }
        if !o.public {
            open_browser(&url);
        }
        crate::lower_priority();
        let a = app.clone();
        std::thread::spawn(move || {
            a.lib.sweep();
            a.lib.work()
        });
        let b = app.clone();
        axum::serve(socket, routes(app)).with_graceful_shutdown(async move { until_told().await; b.lib.closing() }).await.map_err(|e| e.to_string())
    })?;
    // A film that was being made starts again next time.
    std::process::exit(0)
}

async fn until_told() {
    #[cfg(unix)]
    {
        let mut t = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signals work");
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = t.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    // Open pages must not keep the server alive.
    tokio::spawn(async { tokio::time::sleep(std::time::Duration::from_secs(2)).await; std::process::exit(0) });
}

fn open_browser(url: &str) {
    let (cmd, args): (&str, &[&str]) = if cfg!(windows) { ("cmd", &["/C", "start"]) } else if cfg!(target_os = "macos") { ("open", &[]) } else { ("xdg-open", &[]) };
    let quiet = std::process::Stdio::null;
    let _ = std::process::Command::new(cmd).args(args).arg(url).stdout(quiet()).stderr(quiet()).spawn();
}

fn routes(app: Arc<App>) -> Router {
    let inside = Router::new()
        .route("/api/state", get(async |s: S| Json(s.lib.state())))
        .route("/api/videos", get(async |s: S| aside(move || Ok(json!(s.lib.list_videos()))).await.map(Json).map_err(Oops::from)))
        .route("/api/upload/{id}", put(upload))
        .route("/api/look", post(look))
        .route("/api/estimate", post(estimate))
        .route("/api/expect", post(expect))
        .route("/api/make", post(async |s: S, Json(o): Json<Order>| -> Reply { s.stop_expecting(); Ok(Json(json!({ "id": aside(move || s.lib.order(o)).await? }))) }))
        .route("/api/import", post(async |s: S, Json(f): Json<From>| -> Reply { Ok(Json(json!({ "id": aside(move || s.lib.import(&f)).await? }))) }))
        .route("/api/draft", get(async |s: S| Json(s.lib.draft())).put(async |s: S, Json(d): Json<Value>| -> Reply { aside(move || s.lib.keep_draft(&d)).await?; done() }))
        .route("/api/media", get(media))
        .route("/api/still", get(still))
        .route("/api/job/{id}", delete(async |s: S, At(id): At<String>| -> Reply { s.lib.cancel(&id)?; done() }))
        .route("/api/job/{id}/again", post(async |s: S, At(id): At<String>| -> Reply { s.lib.retry(&id)?; done() }))
        .route("/api/film/{id}", get(details).post(edit).delete(async |s: S, At(id): At<String>| -> Reply { aside(move || s.lib.delete(&id)).await?; done() }))
        .route("/api/film/{id}/film.vav", get(send_film))
        .route("/api/film/{id}/cover", get(send_cover).post(new_cover))
        .route("/api/film/{id}/subtitles", post(add_subtitles))
        .route("/api/film/{id}/subtitles/{n}", delete(remove_subtitles))
        .route("/api/player", post(async |Json(b): Json<builder::Wanted>| -> std::result::Result<Response, Oops> {
            let (name, d) = builder::build(&b)?;
            Ok(([(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream")), (header::CONTENT_DISPOSITION, attached(&name))], d).into_response())
        }))
        .route("/api/passkey", post(async |s: S, h: HeaderMap| -> Reply { Ok(Json(login(&s)?.add(&address(&s, &h))?)) }))
        .route("/api/passkey/done", post(passkey_done))
        .route("/api/passkey/remove", post(passkey_remove))
        .route("/api/password", post(password))
        .route_layer(middleware::from_fn_with_state(app.clone(), signed_in));
    Router::new()
        .route("/", get(async || ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], PAGE)))
        .route("/app.js", get(async || ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], SCRIPT)))
        .route("/editor.js", get(async || ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], EDITOR)))
        .route("/aav-player.js", get(async || ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], builder::PLAYER)))
        .route("/health", get(async || "ok"))
        .route("/api/session", get(async |s: S, h: HeaderMap| Json(session(&s, &h))))
        .route("/api/setup", post(set_up))
        .route("/api/login", post(sign_in))
        .route("/api/login/passkey", post(passkey_answer))
        .route("/api/logout", post(async |s: S, h: HeaderMap| -> Response {
            if let Some(l) = &s.login { l.leave(cookie(&h)) }
            ([(header::SET_COOKIE, "vav=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict")], Json(json!({}))).into_response()
        }))
        .merge(inside)
        .fallback(async || Oops(StatusCode::NOT_FOUND, "There is nothing at that address.".into()))
        .layer(middleware::from_fn_with_state(app.clone(), from_this_page))
        .layer(DefaultBodyLimit::max(8 << 20))
        .with_state(app)
}

/* ---- Who is asking ---- */

fn text<'a>(h: &'a HeaderMap, k: &str) -> Option<&'a str> {
    h.get(k)?.to_str().ok()
}
fn cookie(h: &HeaderMap) -> Option<&str> {
    text(h, "cookie")?.split(';').find_map(|c| c.trim().strip_prefix("vav="))
}
/// The address this page is open at. A web server in front says whether it is https.
fn address(s: &App, h: &HeaderMap) -> String {
    s.address.clone().unwrap_or_else(|| format!("{}://{}", if text(h, "x-forwarded-proto") == Some("https") { "https" } else { "http" }, text(h, "host").unwrap_or("")))
}

/// Other websites open in the same browser must not be able to use this server.
async fn from_this_page(s: S, r: Request, then: Then) -> Response {
    let h = r.headers();
    let host = text(h, "host").unwrap_or("");
    let known = s.login.is_some() || ["localhost", "127.0.0.1"].iter().any(|n| host == format!("{n}:{}", s.port));
    let ours = text(h, "origin").is_none_or(|o| o.split_once("://").is_some_and(|(_, o)| o == host) || s.address.as_deref() == Some(o));
    if !known || !ours {
        return Oops(StatusCode::FORBIDDEN, "Open Vundu_AAV from its own address.".into()).into_response();
    }
    let mut r = then.run(r).await;
    let h = r.headers_mut();
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    h.insert("content-security-policy", HeaderValue::from_static("default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src blob:; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; media-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"));
    r
}

async fn signed_in(s: S, r: Request, then: Then) -> Response {
    if s.login.as_ref().is_none_or(|l| l.is_in(cookie(r.headers()))) {
        then.run(r).await
    } else {
        Oops(StatusCode::UNAUTHORIZED, "Sign in first.".into()).into_response()
    }
}

fn login(s: &App) -> Result<&Login> {
    s.login.as_ref().ok_or_else(|| "This page is only open to this computer, so there is nothing to sign in to.".into())
}
fn welcome(s: &App, h: &HeaderMap, id: &str) -> Response {
    let safe = if address(s, h).starts_with("https") { "; Secure" } else { "" };
    ([(header::SET_COOKIE, format!("vav={id}; Path=/; Max-Age=604800; HttpOnly; SameSite=Strict{safe}"))], Json(json!({ "in": true }))).into_response()
}
fn session(s: &App, h: &HeaderMap) -> Value {
    let mut v = s.login.as_ref().map_or(json!({ "setup": false, "in": true, "keys": [] }), |l| l.about(cookie(h)));
    v["local"] = json!(s.login.is_none());
    v["version"] = json!(env!("CARGO_PKG_VERSION"));
    if v["in"] == true {
        v["cores"] = json!(std::thread::available_parallelism().map_or(1, |n| n.get()));
    }
    v
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Words {
    code: String,
    password: String,
    new: String,
    name: String,
    id: String,
    ticket: String,
    answer: Value,
}

async fn set_up(s: S, h: HeaderMap, Json(w): Json<Words>) -> std::result::Result<Response, Oops> {
    let id = login(&s)?.set_up(&w.code, &w.password).await?;
    Ok(welcome(&s, &h, &id))
}
async fn sign_in(s: S, h: HeaderMap, Json(w): Json<Words>) -> std::result::Result<Response, Oops> {
    Ok(match login(&s)?.enter(&w.password).await? {
        Next::In(id) => welcome(&s, &h, &id),
        Next::Passkey(ticket, question) => Json(json!({ "ticket": ticket, "question": question })).into_response(),
    })
}
async fn passkey_answer(s: S, h: HeaderMap, Json(w): Json<Words>) -> std::result::Result<Response, Oops> {
    let a = serde_json::from_value(w.answer).map_err(|_| "That passkey was not accepted.")?;
    let id = login(&s)?.answer(&w.ticket, a)?;
    Ok(welcome(&s, &h, &id))
}
async fn passkey_done(s: S, h: HeaderMap, Json(w): Json<Words>) -> Reply {
    let a = serde_json::from_value(w.answer).map_err(|_| "That passkey was not accepted.")?;
    login(&s)?.added(&address(&s, &h), &w.name, a)?;
    done()
}
async fn passkey_remove(s: S, h: HeaderMap, Json(w): Json<Words>) -> Reply {
    login(&s)?.remove(&w.password, &w.id, cookie(&h)).await?;
    done()
}
async fn password(s: S, h: HeaderMap, Json(w): Json<Words>) -> Reply {
    login(&s)?.new_password(&w.password, &w.new, cookie(&h)).await?;
    done()
}

/* ---- Files ---- */

#[derive(Deserialize)]
struct Piece {
    name: String,
    at: u64,
}

/// Takes a big file in pieces, so a lost connection costs little and web servers in front do not refuse it.
/// Says how much has arrived, which is where the next piece must start.
async fn upload(s: S, At(id): At<String>, Query(p): Query<Piece>, body: Body) -> Reply {
    let dir = s.lib.incoming(&id)?;
    let file = dir.join(safe_name(&p.name));
    let gone = |e: std::io::Error| if e.kind() == std::io::ErrorKind::StorageFull { "The server's disk is full.".to_string() } else { format!("The file could not be kept: {e}") };
    if p.at == 0 {
        let _ = tokio::fs::remove_dir_all(&dir).await;
        tokio::fs::create_dir_all(&dir).await.map_err(gone)?;
    }
    let mut f = tokio::fs::OpenOptions::new().create(p.at == 0).append(true).open(&file).await.map_err(|_| "That file is no longer here. Send it again.")?;
    let have = f.metadata().await.map_err(gone)?.len();
    if have != p.at {
        return Ok(Json(json!({ "at": have })));
    }
    let (mut body, mut got) = (body.into_data_stream(), 0);
    while let Some(b) = body.next().await {
        // What came before a break is kept.
        let Ok(b) = b else { break };
        got += b.len() as u64;
        if got > 64 << 20 {
            return Err("Send files in pieces of up to 64 MB.".into());
        }
        f.write_all(&b).await.map_err(gone)?;
    }
    f.flush().await.map_err(gone)?;
    Ok(Json(json!({ "at": have + got })))
}

async fn look(s: S, Json(f): Json<From>) -> Reply {
    let v = aside(move || {
        let p = s.lib.find(&f)?;
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bytes = p.metadata().map_or(0, |m| m.len());
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("vav")) {
            film::open(&p)?;
            return Ok(json!({ "kind": "vav", "name": name, "bytes": bytes }));
        }
        let a = film::probe(&p)?;
        Ok(json!({ "kind": if a.video { "video" } else { "music" }, "name": name, "bytes": bytes, "w": a.w, "h": a.h, "seconds": a.seconds, "video": a.video_codec, "fps": a.rate.0 as f64 / a.rate.1 as f64, "tracks": a.tracks, "cover": a.cover, "hdr": a.colour != vav::file::PLAIN, "tags": a.tags, "subtitles": a.subtitles.len(), "chapters": a.chapters.len() }))
    }).await?;
    Ok(Json(v))
}

/// About how long a film will take here, from a moment's real work.
async fn estimate(s: S, Json(o): Json<Order>) -> Reply {
    let _one = s.estimate.lock().await;
    let busy = s.lib.state()["now"].is_object();
    let s2 = s.0.clone();
    let seconds = aside(move || {
        let p = s2.lib.find(&o.from)?;
        let w = wish(&o)?;
        let a = film::probe(&p)?;
        let qp = if let film::Aim::Quality(q) | film::Aim::Exact(q) = w.aim { q } else { 37.0 };
        Ok(a.seconds * a.rate.0 as f64 / a.rate.1 as f64 / film::pace(&p, w.height, qp, w.effort)?)
    }).await?;
    Ok(Json(json!({ "seconds": seconds, "busy": busy })))
}

/// About how big a film will be. Takes up to a minute or so the first time.
async fn expect(s: S, Json(o): Json<Order>) -> Reply {
    let stop = s.stop_expecting();
    let mut tried = s.tried.lock().await;
    let key = format!("{:?} {:?} {}", o.from, o.height, o.plain);
    let known = tried.as_ref().filter(|t| t.0 == key).map(|t| t.1);
    let s2 = s.0.clone();
    let (bytes, m) = aside(move || film::expect(&s2.lib.find(&o.from)?, wish(&o)?, &o.tracks, &stop, known)).await?;
    *tried = Some((key, m));
    Ok(Json(json!({ "bytes": bytes })))
}

#[derive(Deserialize)]
struct Which {
    upload: Option<String>,
    videos: Option<String>,
    path: Option<String>,
    #[serde(default)]
    at: f64,
}

impl Which {
    fn file(self, s: &App) -> Result<PathBuf> {
        let f = match self {
            Which { upload: Some(u), .. } => From::Upload(u),
            Which { videos: Some(v), .. } => From::Videos(v),
            Which { path: Some(p), .. } => From::Path(p),
            _ => return Err("Which file?".into()),
        };
        let p = s.lib.find(&f)?;
        // Only songs, pictures and clips. Never a web page or a script, which could run here.
        const SEEN: &str = " mp4 mkv mov avi webm m4v ts m2ts mpg mpeg wmv flv ogv 3gp vob mts mp3 flac wav ogg opus m4a aac wma aiff jpg jpeg png webp bmp ";
        if p.extension().is_some_and(|e| SEEN.contains(&format!(" {} ", e.to_string_lossy().to_lowercase()))) { Ok(p) } else { Err("That file cannot be shown.".into()) }
    }
}

/// Other websites must not be able to show or read files through this server.
fn asked_here(h: &HeaderMap) -> std::result::Result<(), Oops> {
    if text(h, "sec-fetch-site").is_none_or(|f| f == "same-origin") { Ok(()) } else { Err(Oops(StatusCode::FORBIDDEN, "Open Vundu_AAV from its own address.".into())) }
}

/// A song, picture or clip for the editor to play.
async fn media(s: S, Query(w): Query<Which>, r: Request) -> std::result::Result<Response, Oops> {
    asked_here(r.headers())?;
    let mut a = file(w.file(&s)?, r).await;
    a.headers_mut().insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    Ok(a)
}

/// One small picture out of a clip.
async fn still(s: S, Query(w): Query<Which>, h: HeaderMap) -> std::result::Result<Response, Oops> {
    asked_here(&h)?;
    let _turn = s.stills.acquire().await.map_err(|e| e.to_string())?;
    let at = if w.at.is_finite() { w.at.clamp(0.0, 1e6) } else { 0.0 };
    let p = w.file(&s)?;
    let d = aside(move || film::still(&p, at)).await?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=3600"), (header::HeaderName::from_static("cross-origin-resource-policy"), "same-origin")], d).into_response())
}

fn attached(name: &str) -> HeaderValue {
    let n: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-' { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    HeaderValue::from_str(&format!("attachment; filename*=UTF-8''{n}")).unwrap_or(HeaderValue::from_static("attachment"))
}

async fn file(p: PathBuf, r: Request) -> Response {
    use tower_http::services::ServeFile;
    match ServeFile::new(p).try_call(r).await {
        Ok(r) => r.map(Body::new),
        Err(_) => Oops(StatusCode::NOT_FOUND, "That file is no longer there.".into()).into_response(),
    }
}

async fn send_film(s: S, At(id): At<String>, u: Uri, r: Request) -> std::result::Result<Response, Oops> {
    let mut a = file(s.lib.film(&id)?, r).await;
    a.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("video/x-vav"));
    if u.query() == Some("save") {
        let name = s.lib.entry(&id).map_or("film".into(), |e| safe_name(&e.title));
        a.headers_mut().insert(header::CONTENT_DISPOSITION, attached(&(name + ".vav")));
    }
    Ok(a)
}

async fn send_cover(s: S, At(id): At<String>, r: Request) -> std::result::Result<Response, Oops> {
    let mut a = file(s.lib.cover(&id)?, r).await;
    a.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    Ok(a)
}

async fn new_cover(s: S, At(id): At<String>, Json(f): Json<From>) -> Reply {
    aside(move || {
        let c = film::cover_from(&s.lib.find(&f)?)?;
        s.lib.edit(&id, |_, cover| { *cover = c; Ok(()) })
    }).await?;
    done()
}

async fn details(s: S, At(id): At<String>) -> Reply {
    let v = aside(move || {
        let (mut d, _) = film::details(&s.lib.film(&id)?)?;
        // The page only needs to know which subtitles there are.
        for t in d["subtitles"].as_array_mut().into_iter().flatten() {
            t.as_object_mut().map(|t| t.remove("text"));
        }
        Ok(json!({ "details": d, "entry": s.lib.entry(&id) }))
    }).await?;
    Ok(Json(v))
}

async fn edit(s: S, At(id): At<String>, Json(new): Json<Value>) -> Reply {
    aside(move || s.lib.edit(&id, |d, _| {
        for (k, v) in film::tidy(&new).as_object().into_iter().flatten() {
            d[k] = v.clone();
        }
        if let Some(c) = new["chapters"].as_array() {
            let mut c: Vec<Value> = c.iter().take(500).filter_map(|c| Some(json!({ "at": c["at"].as_f64().filter(|a| (0.0..1e6).contains(a))?, "title": c["title"].as_str().unwrap_or("").chars().take(200).collect::<String>() }))).collect();
            c.sort_by(|a, b| a["at"].as_f64().partial_cmp(&b["at"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
            d["chapters"] = json!(c);
        }
        Ok(())
    })).await?;
    done()
}

async fn add_subtitles(s: S, At(id): At<String>, Json(b): Json<Value>) -> Reply {
    aside(move || {
        let t = b["text"].as_str().filter(|t| t.contains("-->")).ok_or("That is not a subtitle file. Use .srt or .vtt.")?;
        let short = |k: &str| b[k].as_str().unwrap_or("").chars().take(60).collect::<String>();
        s.lib.edit(&id, |d, _| {
            if !d["subtitles"].is_array() { d["subtitles"] = json!([]) }
            let l = d["subtitles"].as_array_mut().unwrap();
            if l.len() >= 60 { return Err("There are already 60 subtitles in this film.".into()) }
            l.push(json!({ "lang": short("lang"), "label": short("label"), "text": t }));
            Ok(())
        })
    }).await?;
    done()
}

async fn remove_subtitles(s: S, At((id, n)): At<(String, usize)>) -> Reply {
    aside(move || s.lib.edit(&id, |d, _| match d["subtitles"].as_array_mut() {
        Some(l) if n < l.len() => { l.remove(n); Ok(()) }
        _ => Err("Those subtitles are no longer there.".into()),
    })).await?;
    done()
}

