//! Builds people's own players: a web page, JavaScript files, a Python file, or an Android project.
use crate::film::Result;
use crate::library::safe_name;
use serde::Deserialize;
use serde_json::{json, Value};

pub const PLAYER: &str = include_str!("../../player/aav-player.js");
const PAGE: &str = include_str!("../../player/template.html");
const PYTHON: &str = include_str!("../players/player.py");
const JAVA: &str = include_str!("../players/android/Player.java");
/// Android's web view gets Range headers wrong, so the part wanted goes in the address. Player.java reads it.
const ASK: &str = "<script>{ const real = fetch; window.fetch = (url, more) => { const part = more?.headers?.Range?.slice(6); return part ? real(url + \"/\" + part).then(r => r.ok ? new Response(r.body, { status: 206 }) : r) : real(url, more); }; }</script>\n<script>";
const MANIFEST: &str = include_str!("../players/android/AndroidManifest.xml");

#[derive(Deserialize)]
pub struct Wanted {
    /// web, javascript, python or android.
    kind: String,
    config: Value,
}

/// Keeps only the settings the player knows, so nothing else can get into someone's page.
fn clean(c: &Value) -> Result<Value> {
    let name: String = c["name"].as_str().unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(60).collect();
    let mut out = json!({ "name": if name.is_empty() { "AAV Player" } else { &name }, "round": c["round"] != false });
    for k in ["accent", "back", "text", "bar"] {
        match c[k].as_str() {
            Some(v) if v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) => out[k] = json!(v),
            Some(v) if !v.is_empty() => return Err(format!("{v} is not a colour.")),
            _ => {}
        }
    }
    let lang = c["lang"].as_str().unwrap_or("en");
    if !["en", "es", "fr", "de", "it", "pt"].contains(&lang) {
        return Err("The player does not speak that language yet.".into());
    }
    out["lang"] = json!(lang);
    if let Some(l) = c["logo"].as_str().filter(|l| !l.is_empty()) {
        let data = ["png", "jpeg", "webp"].iter().find_map(|k| l.strip_prefix(&format!("data:image/{k};base64,"))).ok_or("The logo must be a PNG, JPG or WebP picture.")?;
        if l.len() > 1_400_000 || !data.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)) {
            return Err("The logo must be a picture smaller than 1 MB.".into());
        }
        out["logo"] = json!(l);
    }
    let show = ["skip", "subtitles", "speed", "volume", "full", "title"].into_iter().map(|k| (k.to_string(), json!(c["show"][k] != false))).collect();
    out["show"] = Value::Object(show);
    Ok(out)
}

/// Settings written so that they are safe inside a page's script.
fn script(c: &Value) -> String {
    c.to_string().replace('<', "\\u003c")
}
fn page(c: &Value) -> String {
    PAGE.replacen("/*@CONFIG@*/{}", &script(c), 1).replacen("<title>AAV Player<", &format!("<title>{}<", html(c["name"].as_str().unwrap_or(""))), 1)
}
fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The file's name and what is in it.
pub fn build(w: &Wanted) -> Result<(String, Vec<u8>)> {
    let mut c = clean(&w.config)?;
    let name = c["name"].as_str().unwrap_or("").to_string();
    let file: String = safe_name(&name).chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' }).collect();
    let file = file.split_whitespace().collect::<Vec<_>>().join("_");
    let file = if file.is_empty() { "Player".to_string() } else { file };
    let licence = "The player is part of Vundu_AAV: free and open source, MIT licence, copyright (c) 2026 MindFarter.\nhttps://github.com/MindFarter/Vundu_AAV\n";
    Ok(match w.kind.as_str() {
        "web" => (format!("{file}.html"), page(&c).into_bytes()),
        "javascript" => {
            let example = include_str!("../players/example.html").replace("@NAME@", &html(&name)).replace("@CONFIG@", &script(&c)).replace("@LANG@", c["lang"].as_str().unwrap_or("en"));
            let read = format!("{name}\n\nPut these files on your website with your .vav films, and change film.vav in index.html to your film's name.\nThe player is one tag: <aav-player src=\"film.vav\"></aav-player>\nIt has the same names as a normal video: play(), pause(), currentTime, volume, playbackRate and so on.\nFor a list of films, call open([\"one.vav\", \"two.vav\"]).\nThe website has to be able to send part of a file (almost all can). To try it on your computer, run: npx http-server\n\n{licence}");
            (format!("{file}_JavaScript.zip"), zip(&[("index.html", example.as_bytes()), ("aav-player.js", PLAYER.as_bytes()), ("README.txt", read.as_bytes())]))
        }
        "python" => {
            c["films"] = json!("films");
            c["alive"] = json!("alive");
            let py = format!("{file}.py");
            // The name goes inside Python text, so characters that could end it are left out.
            let plain: String = name.chars().filter(|c| !"\"\\{}'".contains(*c)).collect();
            let page = base64(page(&c).as_bytes());
            (py.clone(), PYTHON.replace("@NAME@", &plain).replace("@FILE@", &py).replace("@BACK@", c["back"].as_str().unwrap_or("#14161b")).replace("@HOT@", c["accent"].as_str().unwrap_or("#ff8a1f")).replace("@PAGE@", &page).into_bytes())
        }
        "android" => {
            c["films"] = json!("films");
            let id: String = name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
            let package = format!("vundu.player.a{id}");
            let get = |k: &str, or: &str| c[k].as_str().unwrap_or(or).to_string();
            let (back, hot, path) = (get("back", "#14161b"), get("accent", "#ff8a1f"), package.replace('.', "/"));
            let label = html(&name).replace('\'', "\\'").replace('@', "\\@").replace('?', "\\?");
            let files = [
                ("settings.gradle".into(), include_str!("../players/android/settings.gradle").replace("@FILE@", &file)),
                ("gradle.properties".into(), "org.gradle.jvmargs=-Xmx2g\n".into()),
                ("gradle/wrapper/gradle-wrapper.properties".into(), include_str!("../players/android/gradle-wrapper.properties").into()),
                ("app/build.gradle".into(), include_str!("../players/android/build.gradle").replace("@PACKAGE@", &package)),
                ("app/src/main/AndroidManifest.xml".into(), MANIFEST.into()),
                (format!("app/src/main/java/{path}/Player.java"), JAVA.replace("@PACKAGE@", &package).replace("@BACK@", &back)),
                ("app/src/main/assets/player.html".into(), page(&c).replacen("<script>", ASK, 1)),
                ("app/src/main/res/values/values.xml".into(), format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n    <string name=\"name\">{label}</string>\n    <color name=\"back\">{back}</color>\n    <style name=\"Player\" parent=\"@android:style/Theme.Material.NoActionBar\">\n        <item name=\"android:windowBackground\">@color/back</item>\n        <item name=\"android:colorAccent\">{hot}</item>\n    </style>\n</resources>\n")),
                ("app/src/main/res/drawable/icon.xml".into(), "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n    <background android:drawable=\"@color/back\" />\n    <foreground android:drawable=\"@drawable/mark\" />\n</adaptive-icon>\n".into()),
                ("app/src/main/res/drawable/mark.xml".into(), format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<vector xmlns:android=\"http://schemas.android.com/apk/res/android\" android:width=\"108dp\" android:height=\"108dp\" android:viewportWidth=\"108\" android:viewportHeight=\"108\">\n    <path android:fillColor=\"{hot}\" android:pathData=\"M42,32L78,54L42,76z\" />\n</vector>\n")),
                ("README.txt".into(), format!("{name} for Android\n\n1. Unpack this folder.\n2. In Android Studio choose Open, and pick the folder.\n3. Plug in your phone and press Run. To make a file to share: Build > Generate App Bundles or APKs > Generate APKs.\n\n{licence}")),
            ];
            let files: Vec<(String, String)> = files.into_iter().map(|(n, d)| (format!("{file}_Android/{n}"), d)).collect();
            (format!("{file}_Android.zip"), zip(&files.iter().map(|(n, d)| (n.as_str(), d.as_bytes())).collect::<Vec<_>>()))
        }
        _ => return Err("Choose web, JavaScript, Python or Android.".into()),
    })
}

/// A plain .zip. The files are not squeezed: they are small.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, d) in files {
        let at = out.len() as u32;
        let mut h = Vec::new();
        // Version 2, names in UTF-8, stored, 1 January 2026.
        for v in [20u16, 0x0800, 0, 0, (46 << 9) | (1 << 5) | 1] { h.extend(v.to_le_bytes()) }
        for v in [vav::file::crc(d), d.len() as u32, d.len() as u32] { h.extend(v.to_le_bytes()) }
        h.extend((name.len() as u16).to_le_bytes());
        h.extend(0u16.to_le_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&h);
        out.extend(name.as_bytes());
        out.extend(*d);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&h);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let at = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 { out.extend((files.len() as u16).to_le_bytes()) }
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn base64(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for (i, c) in d.chunks(3).enumerate() {
        if i > 0 && i % 25 == 0 { s.push('\n') }
        let n = c.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - c.len()));
        for k in 0..4 { s.push(if k <= c.len() { A[(n >> (18 - 6 * k)) as usize & 63] as char } else { '=' }) }
    }
    s
}
