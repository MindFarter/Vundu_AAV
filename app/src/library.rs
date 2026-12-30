//! The films that have been made, and the ones waiting to be made. Both are kept on disk, so a restart loses nothing.
use crate::film::{self, Aim, Progress, Result, Shot, Source, Turn, Wish};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

pub fn random_id() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the computer gave no random numbers");
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// What to make a film from, as the page says it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum From {
    /// Something sent to the server.
    Upload(String),
    /// A file in the videos folder.
    Videos(String),
    /// Any file. Only when the page is open to this computer alone.
    Path(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shown {
    pub from: From,
    #[serde(default)]
    pub seconds: f64,
    /// Where in a clip to begin.
    #[serde(default)]
    pub start: f64,
    #[serde(default)]
    pub fill: bool,
    /// in, out, or nothing.
    #[serde(default)]
    pub zoom: String,
    /// The transition from the one before it. Lists from before there was a choice have only `fade`, for all of them.
    pub turn: Option<String>,
    pub turn_long: Option<f64>,
}

/// Another version of a song, such as one without the singing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub from: From,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
    pub from: From,
    /// Pictures and clips for a song. None for a film.
    pub pictures: Option<Vec<Shown>>,
    #[serde(default)]
    pub fade: bool,
    /// The shape of a music video: wide, square or tall.
    #[serde(default)]
    pub shape: String,
    #[serde(default)]
    pub quality: String,
    pub mb: Option<f64>,
    pub height: Option<usize>,
    #[serde(default)]
    pub effort: u8,
    /// 128 to 320, or lossless. Empty to have it chosen.
    #[serde(default)]
    pub sound: String,
    #[serde(default)]
    pub details: Value,
    /// Which sound tracks of a film to keep. Empty for the first.
    #[serde(default)]
    pub tracks: Vec<usize>,
    /// Bring HDR down to ordinary colour.
    #[serde(default)]
    pub plain: bool,
    /// Start again from the first picture when they end before the song.
    #[serde(default)]
    pub again: bool,
    #[serde(default)]
    pub versions: Vec<Version>,
}

impl Order {
    /// Every file this film is made from.
    fn files(&self) -> impl Iterator<Item = &From> {
        std::iter::once(&self.from).chain(self.pictures.iter().flatten().map(|p| &p.from)).chain(self.versions.iter().map(|v| &v.from))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub order: Order,
    pub problem: Option<String>,
    /// How many times it was begun. A film that keeps stopping the whole server must not be tried for ever.
    #[serde(default)]
    pub tries: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub file: String,
    pub title: String,
    pub by: String,
    pub kind: String,
    pub w: usize,
    pub h: usize,
    pub seconds: f64,
    pub bytes: u64,
    #[serde(default)]
    pub old: u64,
    pub note: Option<String>,
    /// How long it took to make, in seconds.
    #[serde(default)]
    pub took: u64,
    /// Goes up with each one added, so the newest can come first.
    pub number: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Books {
    films: BTreeMap<String, Entry>,
    jobs: Vec<Job>,
}

pub struct Library {
    pub folder: PathBuf,
    pub videos: PathBuf,
    /// True when the page is open to this computer alone, so any file on it may be used.
    pub local: bool,
    books: Mutex<Books>,
    now: Mutex<Option<(String, Progress, Arc<AtomicBool>, std::time::Instant)>>,
    bell: Condvar,
}

impl Library {
    pub fn open(folder: PathBuf, videos: PathBuf, local: bool) -> Result<Self> {
        for d in ["films", "covers", "incoming"] {
            std::fs::create_dir_all(folder.join(d)).map_err(|e| format!("{} could not be used: {e}", folder.join(d).display()))?;
        }
        let list = folder.join("library.json");
        let books = match std::fs::read(&list) {
            Ok(d) => serde_json::from_slice(&d).map_err(|e| format!("{} is damaged: {e}. Move it away to start a new library. Your films are safe in the films folder.", list.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Books::default(),
            Err(e) => return Err(format!("{} could not be read: {e}", list.display())),
        };
        // Half-made films from last time will be made again from the start.
        for f in std::fs::read_dir(folder.join("films")).into_iter().flatten().flatten() {
            if f.path().to_string_lossy().ends_with(".vav.part") {
                let _ = std::fs::remove_file(f.path());
            }
        }
        Ok(Library { folder, videos, local, books: Mutex::new(books), now: Mutex::new(None), bell: Condvar::new() })
    }

    fn books(&self) -> MutexGuard<'_, Books> {
        self.books.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn now(&self) -> MutexGuard<'_, Option<(String, Progress, Arc<AtomicBool>, std::time::Instant)>> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, b: &Books) -> Result<()> {
        write_safely(&self.folder.join("library.json"), &serde_json::to_vec_pretty(b).map_err(|e| e.to_string())?)
    }

    pub fn film(&self, id: &str) -> Result<PathBuf> {
        Ok(self.folder.join("films").join(&self.books().films.get(id).ok_or("That film is not in the library.")?.file))
    }
    pub fn cover(&self, id: &str) -> Result<PathBuf> {
        self.film(id)?;
        Ok(self.folder.join("covers").join(id))
    }
    pub fn entry(&self, id: &str) -> Option<Entry> {
        self.books().films.get(id).cloned()
    }

    /// Where a file sent to the server is kept until it is used.
    pub fn incoming(&self, id: &str) -> Result<PathBuf> {
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("That is not a file this server knows.".into());
        }
        Ok(self.folder.join("incoming").join(id))
    }

    /// The real file behind what the page asked for. Never lets it leave the folders it may use.
    pub fn find(&self, f: &From) -> Result<PathBuf> {
        match f {
            From::Upload(id) => {
                // Its name is kept beside it, because FFmpeg and people both like names.
                let d = self.incoming(id)?;
                let f = std::fs::read_dir(&d).ok().and_then(|mut l| l.next()).and_then(|f| f.ok()).ok_or("That file is no longer here. Send it again.")?;
                Ok(f.path())
            }
            From::Videos(p) => {
                let root = self.videos.canonicalize().map_err(|_| "There is no videos folder.")?;
                let p = root.join(p).canonicalize().map_err(|_| "That file is no longer in the videos folder.")?;
                if p.starts_with(&root) && p.is_file() { Ok(p) } else { Err("That file is not in the videos folder.".into()) }
            }
            From::Path(p) if self.local => {
                let p = p.trim().trim_matches(['"', '\'']);
                let p = match p.strip_prefix("~/") { Some(r) => home().join(r), None => PathBuf::from(p) };
                if p.is_file() { Ok(p) } else { Err("There is no file there. Give the full path, such as /home/me/Videos/film.mp4".into()) }
            }
            From::Path(_) => Err("Send the file instead, or put it in the videos folder.".into()),
        }
    }

    /// Videos, songs and pictures in the videos folder, up to 2000.
    pub fn list_videos(&self) -> Vec<Value> {
        const KINDS: &str = " mp4 mkv mov avi webm m4v ts m2ts mpg mpeg wmv flv ogv 3gp vob mts mp3 flac wav ogg opus m4a aac wma aiff jpg jpeg png webp bmp vav ";
        let mut out = Vec::new();
        let mut todo = vec![(self.videos.clone(), 0)];
        while let Some((d, deep)) = todo.pop() {
            for f in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let (p, name) = (f.path(), f.file_name().to_string_lossy().into_owned());
                let Ok(kind) = f.file_type() else { continue };
                if name.starts_with('.') || p == self.folder {
                    continue;
                }
                if kind.is_dir() && deep < 6 {
                    todo.push((p, deep + 1));
                } else if kind.is_file() && p.extension().is_some_and(|e| KINDS.contains(&format!(" {} ", e.to_string_lossy().to_lowercase()))) {
                    if let Ok(r) = p.strip_prefix(&self.videos) {
                        out.push(json!({ "path": r.to_string_lossy(), "bytes": f.metadata().map_or(0, |m| m.len()) }));
                    }
                }
                if out.len() >= 2000 {
                    return out;
                }
            }
        }
        out.sort_by_key(|v| v["path"].as_str().unwrap_or("").to_lowercase());
        out
    }

    pub fn state(&self) -> Value {
        // Take the two locks one after the other, never together.
        let now = self.now().as_ref().map(|(id, p, _, t)| json!({ "id": id, "stage": p.stage, "done": p.done, "speed": p.speed, "w": p.w, "h": p.h, "bytes": p.bytes, "seconds": t.elapsed().as_secs() }));
        let b = self.books();
        let mut films: Vec<Value> = b.films.iter().map(|(id, f)| { let mut v = json!(f); v["id"] = json!(id); v }).collect();
        films.sort_by_key(|f| std::cmp::Reverse(f["number"].as_u64()));
        json!({ "now": now, "jobs": b.jobs.iter().map(|j| json!({ "id": j.id, "name": j.name, "problem": j.problem })).collect::<Vec<_>>(), "films": films })
    }

    pub fn order(&self, o: Order) -> Result<String> {
        if o.pictures.as_ref().is_some_and(|p| p.is_empty() || p.len() > 1000) {
            return Err("Add at least one picture or clip, and no more than 1000.".into());
        }
        if o.pictures.iter().flatten().any(|p| !(0.0..=86400.0).contains(&p.seconds) || !(0.0..=360_000.0).contains(&p.start)) {
            return Err("The seconds for a picture must be a number that is not below zero.".into());
        }
        if o.versions.len() > 8 {
            return Err("A music video can have up to 8 other versions of the song.".into());
        }
        wish(&o)?;
        let src = self.find(&o.from)?;
        for f in o.files() {
            self.find(f)?;
        }
        let name = o.details["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| src.file_stem().unwrap_or_default().to_string_lossy().into_owned());
        let id = random_id();
        let mut b = self.books();
        b.jobs.push(Job { id: id.clone(), name, order: o, problem: None, tries: 0 });
        self.save(&b)?;
        self.bell.notify_all();
        Ok(id)
    }

    /// Stops or forgets a film that is waiting, being made, or has failed.
    pub fn cancel(&self, id: &str) -> Result<()> {
        let stop = || self.now().as_ref().filter(|n| n.0 == id).map(|n| n.2.store(true, Ordering::Relaxed)).is_some();
        if !stop() {
            self.finish(id, None)?;
            // It may have been begun in this very moment.
            stop();
        }
        Ok(())
    }

    pub fn retry(&self, id: &str) -> Result<()> {
        let mut b = self.books();
        b.jobs.iter_mut().find(|j| j.id == id).map(|j| (j.problem, j.tries) = (None, 0)).ok_or("That film is no longer waiting.")?;
        self.save(&b)?;
        self.bell.notify_all();
        Ok(())
    }

    fn finish(&self, id: &str, film: Option<(String, Entry)>) -> Result<()> {
        let mut b = self.books();
        let gone = b.jobs.iter().position(|j| j.id == id).map(|i| b.jobs.remove(i));
        if let Some((id, mut e)) = film {
            e.number = b.films.values().map(|f| f.number).max().unwrap_or(0) + 1;
            b.films.insert(id, e);
        }
        self.save(&b)?;
        // Sent files are not needed any more, unless another waiting film uses them too.
        if let Some(j) = gone {
            for f in j.order.files() {
                let used = b.jobs.iter().any(|j| j.order.files().any(|g| g == f)) || matches!(f, From::Upload(u) if self.draft_uses(u));
                if let (From::Upload(u), false) = (f, used) {
                    let _ = std::fs::remove_dir_all(self.incoming(u)?);
                }
            }
        }
        Ok(())
    }

    /// Makes the waiting films, one at a time, for ever. Each uses all the cores.
    pub fn work(&self) {
        loop {
            let job = {
                let mut b = self.books();
                loop {
                    if let Some(j) = b.jobs.iter().find(|j| j.problem.is_none()) { break j.clone() }
                    b = self.bell.wait(b).unwrap_or_else(|e| e.into_inner());
                }
            };
            {
                let mut b = self.books();
                let Some(j) = b.jobs.iter_mut().find(|j| j.id == job.id) else { continue };
                {
                    j.tries += 1;
                    if j.tries > 3 {
                        j.problem = Some("The server stopped each time it made this film. It may have too little memory. Try a smaller picture size.".into());
                    }
                }
                if let Err(e) = self.save(&b) { eprintln!("{e}") }
                if job.tries >= 3 { continue }
            }
            let stop = Arc::new(AtomicBool::new(false));
            let began = std::time::Instant::now();
            *self.now() = Some((job.id.clone(), Progress { stage: "Starting", ..Default::default() }, stop.clone(), began));
            let tell = |p: Progress| if let Some(n) = self.now().as_mut() { n.1 = p };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.make(&job, &stop, &tell))).unwrap_or_else(|_| Err("Something went wrong with that file. Please report it.".into()));
            let r = match r {
                Ok((id, mut e)) => { e.took = began.elapsed().as_secs(); self.finish(&job.id, Some((id, e))) }
                Err(e) if e == "Stopped." => self.finish(&job.id, None),
                Err(e) => {
                    let mut b = self.books();
                    if let Some(j) = b.jobs.iter_mut().find(|j| j.id == job.id) { j.problem = Some(e) }
                    self.save(&b)
                }
            };
            if let Err(e) = r {
                eprintln!("{e}");
                // The disk is probably full. Do not spin.
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
            *self.now() = None;
        }
    }

    /// The server is being closed on purpose, so the film in hand has done nothing wrong.
    pub fn closing(&self) {
        let mut b = self.books();
        b.jobs.iter_mut().for_each(|j| j.tries = 0);
        let _ = self.save(&b);
    }

    fn make(&self, job: &Job, stop: &AtomicBool, tell: &(dyn Fn(Progress) + Sync)) -> Result<(String, Entry)> {
        let o = &job.order;
        let src = self.find(&o.from)?;
        let old = src.metadata().map_or(0, |m| m.len());
        let from = match &o.pictures {
            None => Source::Video(src, o.tracks.clone()),
            Some(p) => {
                let tall = o.height.unwrap_or(1080).clamp(720, 2160) / 2 * 2;
                let wide = tall * 16 / 9 / 2 * 2;
                let size = match o.shape.as_str() { "square" => (tall, tall), "tall" => (tall, wide), _ => (wide, tall) };
let shots = p.iter().map(|p| Ok(Shot { path: self.find(&p.from)?, seconds: p.seconds, start: p.start, fill: p.fill, zoom: match p.zoom.as_str() { "in" => 1, "out" => -1, _ => 0 }, turn: Turn::named(p.turn.as_deref().unwrap_or(if o.fade { "fade" } else { "" })), turn_long: p.turn_long.unwrap_or(1.0) })).collect::<Result<_>>()?;
                let others = o.versions.iter().map(|v| Ok((self.find(&v.from)?, v.label.chars().take(60).collect()))).collect::<Result<_>>()?;
                Source::Song { sound: src, shots, again: o.again, size, others }
            }
        };
        let out = film::free_name(&self.folder.join("films"), &safe_name(&job.name));
        film::encode(&from, &out, wish(o)?, &o.details, stop, tell).map(|m| {
            let id = random_id();
            let mut e = describe(&out);
            (e.note, e.old) = (m.note, if o.pictures.is_none() { old } else { 0 });
            self.keep_cover(&id, &out);
            (id, e)
        })
    }

    fn keep_cover(&self, id: &str, film: &Path) {
        if let Ok((_, c)) = film::details(film) {
            let _ = if c.is_empty() { std::fs::remove_file(self.folder.join("covers").join(id)) } else { std::fs::write(self.folder.join("covers").join(id), c) };
        }
    }

    /// Puts a .vav film that was made elsewhere in the library.
    pub fn import(&self, f: &From) -> Result<String> {
        let src = self.find(f)?;
        film::open(&src)?;
        let out = film::free_name(&self.folder.join("films"), &safe_name(&src.file_stem().unwrap_or_default().to_string_lossy()));
        std::fs::copy(&src, &out).map_err(|e| format!("The film could not be copied: {e}"))?;
        if let From::Upload(u) = f {
            let _ = std::fs::remove_dir_all(self.incoming(u)?);
        }
        let id = random_id();
        self.keep_cover(&id, &out);
        self.finish("", Some((id.clone(), describe(&out))))?;
        Ok(id)
    }

    /// Changes what a film says about itself. `change` gets the details and the cover.
    pub fn edit(&self, id: &str, change: impl FnOnce(&mut Value, &mut Vec<u8>) -> Result<()>) -> Result<()> {
        // Holding the list keeps two edits of one film apart.
        let mut b = self.books();
        let e = b.films.get(id).cloned().ok_or("That film is not in the library.")?;
        let p = self.folder.join("films").join(&e.file);
        let (mut d, mut c) = film::details(&p)?;
        change(&mut d, &mut c)?;
        film::set_details(&p, &d, &c)?;
        self.keep_cover(id, &p);
        let new = describe(&p);
        b.films.insert(id.into(), Entry { title: new.title, by: new.by, bytes: new.bytes, ..e });
        self.save(&b)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let mut b = self.books();
        let e = b.films.remove(id).ok_or("That film is not in the library.")?;
        match std::fs::remove_file(self.folder.join("films").join(&e.file)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("The film could not be deleted: {e}")),
            _ => {}
        }
        let _ = std::fs::remove_file(self.folder.join("covers").join(id));
        self.save(&b)
    }

    /// The music video being edited, kept here so closing the page loses nothing.
    pub fn draft(&self) -> Value {
        std::fs::read(self.folder.join("draft.json")).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or(Value::Null)
    }
    pub fn keep_draft(&self, d: &Value) -> Result<()> {
        let old = self.draft().to_string();
        let new = d.to_string();
        write_safely(&self.folder.join("draft.json"), new.as_bytes())?;
        // Files that were only waiting for the old one are not needed any more.
        let b = self.books();
        for f in std::fs::read_dir(self.folder.join("incoming")).into_iter().flatten().flatten() {
            let id = f.file_name().to_string_lossy().into_owned();
            if old.contains(&id) && !new.contains(&id) && !b.jobs.iter().any(|j| j.order.files().any(|g| *g == From::Upload(id.clone()))) {
                let _ = std::fs::remove_dir_all(f.path());
            }
        }
        Ok(())
    }
    /// Files in the draft stay, so the video can be changed and made again. Its text holds their long random names.
    fn draft_uses(&self, id: &str) -> bool {
        std::fs::read_to_string(self.folder.join("draft.json")).is_ok_and(|t| t.contains(id))
    }

    /// Forgets files that were sent but never used, after two days.
    pub fn sweep(&self) {
        let used: Vec<String> = self.books().jobs.iter().flat_map(|j| j.order.files().filter_map(|f| if let From::Upload(u) = f { Some(u.clone()) } else { None }).collect::<Vec<_>>()).collect();
        for d in std::fs::read_dir(self.folder.join("incoming")).into_iter().flatten().flatten() {
            let old = d.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() > 2 * 86400);
            let id = d.file_name().to_string_lossy().into_owned();
            if old && !used.contains(&id) && !self.draft_uses(&id) {
                let _ = std::fs::remove_dir_all(d.path());
            }
        }
    }
}

pub fn wish(o: &Order) -> Result<Wish> {
    let aim = match o.mb {
        Some(mb) if !(0.1..=1e6).contains(&mb) => return Err("Type a size in MB, such as 900.".into()),
        Some(mb) => Aim::Size((mb * 1e6) as u64),
        None => crate::quality(if o.quality.is_empty() { "good" } else { &o.quality })?,
    };
    Ok(Wish { sound: crate::sound(&o.sound)?, aim, height: o.height.map(|h| h.clamp(720, 2160)), effort: o.effort.min(3), plain: o.plain })
}

fn describe(p: &Path) -> Entry {
    let d = film::details(p).map(|d| d.0).unwrap_or_default();
    let text = |k: &str| d[k].as_str().unwrap_or("").to_string();
    let info = film::open(p).map(|f| f.info).unwrap_or_default();
    let file = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Entry {
        title: Some(text("title")).filter(|t| !t.is_empty()).unwrap_or_else(|| file.trim_end_matches(".vav").into()),
        by: text("artist"),
        kind: if text("kind") == "music" { "music" } else { "film" }.into(),
        w: info.w as usize,
        h: info.h as usize,
        seconds: info.pictures as f64 * info.rate.1 as f64 / info.rate.0.max(1) as f64,
        bytes: p.metadata().map_or(0, |m| m.len()),
        file,
        old: 0,
        note: None,
        took: 0,
        number: 0,
    }
}

/// A name every system can use for a file.
pub fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).take(80).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim_matches(['.', ' ']);
    if t.is_empty() { "Film".into() } else { t.into() }
}

/// Writes beside the file and swaps at the end, so a power cut cannot leave half of it.
pub fn write_safely(p: &Path, d: &[u8]) -> Result<()> {
    use std::io::Write;
    let new = p.with_extension("new");
    let go = || {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let mut f = o.open(&new)?;
        f.write_all(d)?;
        f.sync_all()?;
        std::fs::rename(&new, p)
    };
    go().map_err(|e: std::io::Error| format!("{} could not be saved: {e}", p.display()))
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map_or_else(std::env::temp_dir, PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn files_stay_in_their_folders() {
        let t = std::env::temp_dir().join(format!("vav-test-{}", random_id()));
        std::fs::create_dir_all(t.join("videos/in")).unwrap();
        std::fs::write(t.join("secret.mp4"), "x").unwrap();
        std::fs::write(t.join("videos/in/a.mp4"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(t.join("secret.mp4"), t.join("videos/link.mp4")).unwrap();
        let l = Library::open(t.join("data"), t.join("videos"), false).unwrap();
        assert!(l.find(&From::Videos("in/a.mp4".into())).is_ok());
        for p in ["../secret.mp4", "in/../../secret.mp4", "link.mp4", "in", ""] {
            assert!(l.find(&From::Videos(p.into())).is_err(), "{p}");
        }
        assert!(l.find(&From::Videos(t.join("secret.mp4").to_string_lossy().into())).is_err());
        assert!(l.find(&From::Path(t.join("secret.mp4").to_string_lossy().into())).is_err());
        assert!(l.find(&From::Upload("../../secret".into())).is_err());
        assert_eq!(l.list_videos().len(), 1);
        std::fs::remove_dir_all(t).unwrap();
        assert_eq!(safe_name("../a/b: c?\n"), "a b c");
        assert_eq!(safe_name("..."), "Film");
    }
}
