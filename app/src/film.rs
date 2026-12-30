//! Turns any video FFmpeg can read into a .vav film, and a song with pictures into a music video.
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use vav::encoder::{encode_group, Picture, Settings};
use vav::file;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug)]
pub struct About {
    /// What the video is stored as, such as "h264", and about how many bytes it takes.
    pub video_codec: String,
    pub video_bytes: f64,
    pub w: usize,
    pub h: usize,
    pub rate: (u32, u32),
    pub seconds: f64,
    /// Every sound track, in the file's own order.
    pub tracks: Vec<Track>,
    /// More than 8 bits in each pixel.
    pub deep: bool,
    pub interlaced: bool,
    /// PLAIN, HDR_PQ or HDR_HLG.
    pub colour: u8,
    /// How FFmpeg brings it down to ordinary colour, if that was asked for.
    pub flat: &'static str,
    /// False for a song. Its cover, if it has one, is not a video.
    pub video: bool,
    pub cover: bool,
    /// What the file says about itself: title, artist, album and so on.
    pub tags: Value,
    pub chapters: Vec<Value>,
    /// Subtitles made of text: which one, its language and its name.
    pub subtitles: Vec<(usize, String, String)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Track {
    /// What it is stored as, such as "flac", and whether nothing was thrown away to make it.
    pub codec: String,
    pub whole: bool,
    /// More than 16 bits in each sample.
    pub deep: bool,
    /// Samples a second.
    pub hz: u32,
    /// If the file says.
    pub kbps: Option<f64>,
    pub lang: String,
    pub label: String,
}

/// A picture or a video clip in a music video.
#[derive(Clone, Debug)]
pub struct Shot {
    pub path: PathBuf,
    /// How long it is shown. 0 shares out the time that is left.
    pub seconds: f64,
    /// Where in the clip to begin.
    pub start: f64,
    /// Fill the whole screen and cut off the edges. Otherwise all of it is seen, over a soft copy of itself.
    pub fill: bool,
    /// A picture that slowly comes closer (1) or moves away (-1).
    pub zoom: i8,
    /// How it takes over from the one before it, and for how many seconds.
    pub turn: Turn,
    pub turn_long: f64,
}

/// A transition. The editor has the same ones, in `layers`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn { Cut, Fade, Black, Flip, ZoomIn, ZoomOut, Slide }

impl Turn {
    /// Anything unknown is a plain cut.
    pub fn named(s: &str) -> Turn {
        match s { "fade" => Turn::Fade, "black" => Turn::Black, "flip" => Turn::Flip, "zoomin" => Turn::ZoomIn, "zoomout" => Turn::ZoomOut, "slide" => Turn::Slide, _ => Turn::Cut }
    }

    /// What is drawn on black, `k` of the way through (0 to 1): the new one or the old one, its width and height, how far it is moved sideways, and how solid it is.
    fn layers(self, k: f64) -> Vec<(bool, f64, f64, f64, f64)> {
        let e = k * k * (3.0 - 2.0 * k);
        let c = (std::f64::consts::PI * e).cos().abs();
        let new = k >= 0.5;
        match self {
            Turn::Cut => vec![(true, 1.0, 1.0, 0.0, 1.0)],
            Turn::Fade => vec![(false, 1.0, 1.0, 0.0, 1.0), (true, 1.0, 1.0, 0.0, k)],
            Turn::Black => vec![(new, 1.0, 1.0, 0.0, (2.0 * k - 1.0).abs())],
            Turn::Flip => vec![(new, c, 0.9 + 0.1 * c, 0.0, 0.35 + 0.65 * c)],
            Turn::ZoomIn => vec![(false, 1.0 + 0.8 * e, 1.0 + 0.8 * e, 0.0, 1.0), (true, 1.8 - 0.8 * e, 1.8 - 0.8 * e, 0.0, ((k - 0.3) / 0.4).clamp(0.0, 1.0))],
            Turn::ZoomOut => vec![(new, c, c, 0.0, 1.0)],
            Turn::Slide => vec![(false, 1.0, 1.0, -e, 1.0), (true, 1.0, 1.0, 1.0 - e, 1.0)],
        }
    }
}

/// What to make a film from.
#[derive(Clone, Debug)]
pub enum Source {
    /// A video, and which of its sound tracks to keep. The first of them is the one that plays.
    Video(PathBuf, Vec<usize>),
    /// A song, and what to look at. `again`: start from the first shot again when they end before the song.
    /// `others`: more versions of the song, such as one without the singing, with their names.
    Song { sound: PathBuf, shots: Vec<Shot>, again: bool, size: (usize, usize), others: Vec<(PathBuf, String)> },
}

impl Source {
    pub fn path(&self) -> &Path {
        match self { Source::Video(p, _) => p, Source::Song { sound, .. } => sound }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// 0 is nearly perfect, 63 is very rough. Made rougher if the film would come out bigger than the original.
    Quality(f32),
    /// The same, whatever size it needs.
    Exact(f32),
    /// The whole file, in bytes.
    Size(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// Suits the film: 128 kbps, less if it has to fit a small size, and 256 for songs.
    Chosen,
    /// Opus, in kbps.
    Opus(u32),
    /// Every sample as it was.
    Lossless,
}

#[derive(Clone, Copy, Debug)]
pub struct Wish {
    pub sound: Sound,
    pub aim: Aim,
    /// The tallest picture wanted, or None to choose.
    pub height: Option<usize>,
    pub effort: u8,
    /// Bring HDR down to ordinary colour.
    pub plain: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub stage: &'static str,
    pub done: f32,
    pub speed: f32,
    pub w: usize,
    pub h: usize,
    pub bytes: u64,
}

pub struct Made {
    pub bytes: u64,
    pub w: usize,
    pub h: usize,
    pub note: Option<String>,
    /// What the sound became, in words.
    pub sound: String,
    /// Every sound track: its name, language, and where it is in the file.
    pub sounds: Vec<Value>,
}

fn missing(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound { "Vundu_AAV needs FFmpeg to read videos. On Ubuntu: sudo apt install ffmpeg".into() } else { format!("FFmpeg could not start: {e}") }
}

pub fn probe(src: &Path) -> Result<About> {
    if !src.is_file() {
        return Err("There is no video there. Give the full path, such as /home/me/Videos/film.mp4".into());
    }
    let out = Command::new("ffprobe").args(["-v", "error", "-show_streams", "-show_format", "-show_chapters", "-of", "json", "-i"]).arg(src).stdin(Stdio::null()).output().map_err(missing)?;
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let none = vec![];
    let streams = v["streams"].as_array().unwrap_or(&none);
    let s = streams.iter().find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1);
    let kbps = |s: &Value| s["bit_rate"].as_str().and_then(|b| b.parse::<f64>().ok()).map(|b| b / 1000.0);
    let tracks: Vec<Track> = streams.iter().filter(|s| s["codec_type"] == "audio").take(32).map(|s| {
        let codec = s["codec_name"].as_str().unwrap_or("").to_string();
        Track {
            whole: codec.starts_with("pcm_") || codec.starts_with("dsd_") || ["flac", "alac", "wavpack", "ape", "tta", "truehd", "mlp", "tak", "shorten", "als"].contains(&codec.as_str()),
            deep: s["bits_per_raw_sample"].as_str().and_then(|b| b.parse::<u32>().ok()).map_or(matches!(s["sample_fmt"].as_str(), Some("s32" | "s32p" | "flt" | "fltp" | "dbl" | "dblp")), |b| b > 16),
            hz: s["sample_rate"].as_str().and_then(|r| r.parse().ok()).unwrap_or(48000),
            kbps: kbps(s),
            lang: s["tags"]["language"].as_str().filter(|l| *l != "und").unwrap_or("").chars().take(20).collect(),
            label: s["tags"]["title"].as_str().unwrap_or("").chars().take(60).collect(),
            codec,
        }
    }).collect();
    let video = s.is_some();
    if !video && tracks.is_empty() {
        return Err("There is no video or sound in that file, or FFmpeg cannot read it.".into());
    }
    let s = s.unwrap_or(&Value::Null);
    let frac = |v: &Value, c: char| -> Option<(u32, u32)> {
        let (a, b) = v.as_str()?.split_once(c)?;
        let (a, b) = (a.parse().ok()?, b.parse().ok()?);
        (a > 0 && b > 0).then_some((a, b))
    };
    let (mut w, mut h) = (s["width"].as_u64().unwrap_or(0) as f64, s["height"].as_u64().unwrap_or(0) as f64);
    if let Some((a, b)) = frac(&s["sample_aspect_ratio"], ':') {
        w = w * a as f64 / b as f64;
    }
    let turned = s["side_data_list"].as_array().unwrap_or(&none).iter().filter_map(|d| d["rotation"].as_f64()).any(|r| (r.abs() % 180.0 - 90.0).abs() < 1.0);
    if turned {
        std::mem::swap(&mut w, &mut h);
    }
    let ok = |r: &(u32, u32)| (1.0..=60.5).contains(&(r.0 as f64 / r.1 as f64));
    let rate = frac(&s["avg_frame_rate"], '/').filter(ok).or(frac(&s["r_frame_rate"], '/').filter(ok)).unwrap_or((30, 1));
    let seconds = |v: &Value| v["duration"].as_str().and_then(|d| d.parse::<f64>().ok());
    let seconds = seconds(&v["format"]).or(seconds(s)).filter(|d| d.is_finite() && *d > 0.0).ok_or("The length of that video could not be found.")?;
    if video && (w < 16.0 || h < 16.0) {
        return Err("That video is too small.".into());
    }
    let others: f64 = tracks.iter().filter_map(|t| t.kbps).sum();
    let all = src.metadata().map_or(0.0, |m| m.len() as f64);
    Ok(About {
        video_codec: s["codec_name"].as_str().unwrap_or("").into(),
        video_bytes: kbps(s).map_or(all - others * 125.0 * seconds, |k| k * 125.0 * seconds).clamp(all * 0.02, all),
        w: w.round() as usize,
        h: h as usize,
        rate,
        seconds,
        deep: s["pix_fmt"].as_str().is_some_and(|p| ["p10", "p12", "p14", "p16", "x2"].iter().any(|d| p.contains(d))),
        video,
        cover: streams.iter().any(|s| s["disposition"]["attached_pic"] == 1),
        tags: tags(&v, streams),
        chapters: v["chapters"].as_array().unwrap_or(&none).iter().filter_map(|c| Some(json!({ "at": c["start_time"].as_str()?.parse::<f64>().ok()?, "title": c["tags"]["title"].as_str().unwrap_or("") }))).take(500).collect(),
        subtitles: streams.iter().filter(|s| s["codec_type"] == "subtitle").enumerate().filter(|(_, s)| matches!(s["codec_name"].as_str(), Some("subrip" | "ass" | "ssa" | "mov_text" | "webvtt" | "text")))
            .map(|(i, s)| (i, s["tags"]["language"].as_str().unwrap_or("und").to_string(), s["tags"]["title"].as_str().unwrap_or("").to_string())).collect(),
        interlaced: matches!(s["field_order"].as_str(), Some("tt" | "bb" | "tb" | "bt")),
        colour: match s["color_transfer"].as_str() { Some("smpte2084") => file::HDR_PQ, Some("arib-std-b67") => file::HDR_HLG, _ => file::PLAIN },
        flat: "",
        tracks,
    })
}

/// The file's own words about itself, under the names .vav uses.
fn tags(v: &Value, streams: &[Value]) -> Value {
    // Films keep these on the whole file. Ogg and Opus songs keep them on the sound.
    let places: Vec<&Value> = std::iter::once(&v["format"]["tags"]).chain(streams.iter().filter(|s| s["codec_type"] == "audio").map(|s| &s["tags"])).collect();
    let find = |names: &[&str]| places.iter().filter_map(|p| p.as_object()).flatten().find(|(k, _)| names.iter().any(|n| k.eq_ignore_ascii_case(n))).and_then(|(_, v)| v.as_str()).map(|t| t.trim().chars().take(4000).collect::<String>());
    json!({ "title": find(&["title"]), "artist": find(&["artist", "album_artist"]), "album": find(&["album"]), "year": find(&["date", "year"]).map(|d| d.chars().take(4).collect::<String>()), "genre": find(&["genre"]), "description": find(&["description", "synopsis", "comment"]) })
}

/// The size to store: never bigger than the original, and even. "720" means it fits a 1280x720 screen,
/// so a wide film keeps its width. A film taller than it is wide fits the same screen on its side.
fn fit(a: &About, tall: usize) -> (usize, usize) {
    let (long, short) = (a.w.max(a.h) as f64, a.w.min(a.h) as f64);
    let k = (tall as f64 / short).min(tall as f64 * 16.0 / 9.0 / long).min(1.0);
    let even = |v: usize| ((v as f64 * k / 2.0).round() as usize * 2).clamp(16, 8192);
    (even(a.w), even(a.h))
}

fn can_tone() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| Command::new("ffmpeg").args(["-hide_banner", "-filters"]).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(" zscale ")))
}

struct Reading(Child);
impl Drop for Reading {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Brings HDR down to ordinary colour properly, if this FFmpeg can.
fn tone(a: &About) -> &'static str {
    if a.colour != file::PLAIN && can_tone() { "zscale=t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv444p10le," } else { "" }
}

/// What the video says about itself, with its HDR taken away if that was asked for.
fn prepare(src: &Path, wish: Wish) -> Result<About> {
    let mut a = probe(src)?;
    if a.colour != file::PLAIN && wish.plain {
        a.flat = tone(&a);
        a.colour = file::PLAIN;
    }
    Ok(a)
}

fn read(src: &Path, a: &About, (w, h): (usize, usize), from: f64, most: Option<usize>) -> Result<(Reading, BufReader<std::process::ChildStdout>)> {
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error"]);
    if from > 0.0 {
        c.args(["-ss", &format!("{from:.3}")]);
    }
    c.arg("-i").arg(src).args(["-map", "0:V:0", "-an", "-sn"]);
    let calm = if a.interlaced { "yadif," } else { "" };
    let filter = format!("{calm}{}scale={w}:{h}:flags=lanczos:out_color_matrix={}:out_range=tv,format={}", a.flat, if a.colour == file::PLAIN { "bt709" } else { "bt2020" }, if a.deep { "yuv420p10le" } else { "yuv420p" });
    c.args(["-vf", &filter, "-fps_mode", "cfr", "-r", &format!("{}/{}", a.rate.0, a.rate.1)]);
    if let Some(n) = most {
        c.args(["-frames:v", &n.to_string()]);
    }
    let mut child = c.args(["-f", "rawvideo", "-"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(missing)?;
    let out = BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
    Ok((Reading(child), out))
}

fn picture(r: &mut impl Read, w: usize, h: usize, deep: bool) -> Option<Picture> {
    let k = 1 + deep as usize;
    let mut p = Picture { planes: [vec![0; w * h * k], vec![0; w * h / 4 * k], vec![0; w * h / 4 * k]], deep };
    for q in &mut p.planes {
        r.read_exact(q).ok()?;
    }
    Some(p)
}

/// Where pictures come from, one after another.
enum Pictures {
    Video(#[allow(dead_code)] Reading, BufReader<std::process::ChildStdout>, bool),
    Reel(Reel),
}

impl Pictures {
    fn next(&mut self, w: usize, h: usize) -> Result<Option<Picture>> {
        match self {
            Pictures::Video(_, r, deep) => Ok(picture(r, w, h, *deep)),
            Pictures::Reel(r) => r.next(),
        }
    }
}

/// The pictures and clips of a music video, one after another along the song.
struct Reel {
    shots: Vec<Shot>,
    /// When each one starts.
    starts: Vec<f64>,
    rate: (u32, u32),
    size: (usize, usize),
    at: u32,
    end: u32,
    /// The shot being shown, and the one before it while it goes away.
    now: Option<(usize, Look)>,
    old: Option<(usize, Look)>,
}

/// How much closer a zoomed picture comes.
const CLOSER: f64 = 1.15;

enum Look {
    Still(Picture),
    /// Made a little bigger than the screen, so there is detail to come closer to. Its size, and which way it goes.
    Zoom(Picture, (usize, usize), i8),
    /// The last picture is held if the clip ends too soon.
    Clip(#[allow(dead_code)] Reading, BufReader<std::process::ChildStdout>, Option<Picture>),
}

impl Reel {
    fn new(mut shots: Vec<Shot>, song: f64, again: bool, rate: (u32, u32), size: (usize, usize)) -> Self {
        let mut starts = timetable(&shots.iter().map(|s| s.seconds).collect::<Vec<_>>(), song);
        let round: f64 = shots.iter().map(|s| s.seconds).sum();
        if again && round >= 0.5 && shots.iter().all(|s| s.seconds > 0.0) {
            let n = shots.len();
            let mut turn = 1.0;
            while turn * round < song {
                for i in 0..n {
                    starts.push(starts[i] + turn * round);
                    shots.push(shots[i].clone());
                }
                turn += 1.0;
            }
        }
        let end = (song * rate.0 as f64 / rate.1 as f64).ceil() as u32;
        Reel { shots, starts, rate, size, at: 0, end, now: None, old: None }
    }

    /// How long shot i takes to take over. Never more than half of it.
    fn turning(&self, i: usize) -> f64 {
        match self.shots.get(i) {
            Some(s) if i > 0 && s.turn != Turn::Cut => s.turn_long.clamp(0.1, 3.0).min((self.starts.get(i + 1).copied().unwrap_or(f64::MAX) - self.starts[i]) / 2.0),
            _ => 0.0,
        }
    }

    fn open(&self, i: usize) -> Result<Look> {
        let s = &self.shots[i];
        let a = kind(&s.path)?;
        if let Some(a) = a {
            let long = self.starts.get(i + 1).copied().unwrap_or(f64::MAX).min(self.end as f64) - self.starts[i];
            let (child, out) = clip(s, &a, self.size, self.rate, long + self.turning(i + 1) + 0.5)?;
            return Ok(Look::Clip(child, out, None));
        }
        let even = |v: usize| (v as f64 * CLOSER / 2.0).round() as usize * 2;
        Ok(if s.zoom == 0 { Look::Still(slide(&s.path, self.size, s.fill)?) } else {
            let big = (even(self.size.0), even(self.size.1));
            Look::Zoom(slide(&s.path, big, s.fill)?, big, s.zoom)
        })
    }

    /// One picture of shot i, `since` seconds after it began.
    fn frame(&self, i: usize, l: &mut Look, since: f64) -> Result<Picture> {
        let (w, h) = self.size;
        Ok(match l {
            Look::Still(p) => p.clone(),
            Look::Zoom(p, big, way) => {
                let long = (self.starts.get(i + 1).copied().unwrap_or(self.end as f64 * self.rate.1 as f64 / self.rate.0 as f64) - self.starts[i]).max(0.1);
                let k = (since / (long + self.turning(i + 1))).clamp(0.0, 1.0);
                closer(p, *big, (w, h), if *way > 0 { k } else { 1.0 - k })
            }
            Look::Clip(_, r, last) => {
                if let Some(p) = picture(r, w, h, false) {
                    *last = Some(p);
                }
                last.clone().ok_or_else(|| format!("{} has no pictures in the part that was chosen.", self.shots[i].path.file_name().unwrap_or_default().to_string_lossy()))?
            }
        })
    }

    fn next(&mut self) -> Result<Option<Picture>> {
        if self.at >= self.end {
            return Ok(None);
        }
        let t = self.at as f64 * self.rate.1 as f64 / self.rate.0 as f64;
        self.at += 1;
        let i = self.starts.iter().rposition(|&s| s <= t + 1e-9).unwrap_or(0);
        if self.now.as_ref().is_none_or(|n| n.0 != i) {
            // The next one is opened only now, so a long list of clips does not fill the memory.
            let new = self.open(i)?;
            self.old = self.now.replace((i, new));
        }
        let since = t - self.starts[i];
        let mut now = self.now.take().unwrap();
        let mut p = self.frame(i, &mut now.1, since)?;
        self.now = Some(now);
        let long = self.turning(i);
        if since >= long {
            self.old = None;
        }
        if let Some(mut old) = self.old.take() {
            let q = self.frame(old.0, &mut old.1, t - self.starts[old.0])?;
            let mut out = Picture { planes: std::array::from_fn(|c| vec![if c == 0 { 16 } else { 128 }; p.planes[c].len()]), deep: false };
            for (new, wide, high, aside, solid) in self.shots[i].turn.layers(since / long) {
                lay(&mut out, if new { &p } else { &q }, self.size, (wide, high), aside, solid);
            }
            p = out;
            self.old = Some(old);
        }
        Ok(Some(p))
    }
}

/// Draws a picture over another, made bigger or smaller around its middle, moved sideways by part of the width, and more or less solid.
fn lay(out: &mut Picture, p: &Picture, (w, h): (usize, usize), (wide, high): (f64, f64), aside: f64, solid: f64) {
    let solid = (solid * 256.0).round() as u32;
    for (c, (out, s)) in out.planes.iter_mut().zip(&p.planes).enumerate() {
        let (w, h) = if c > 0 { (w >> 1, h >> 1) } else { (w, h) };
        // For each pixel, the two it comes from and how much of the second, in 256ths. None where the picture does not reach.
        let from = |n: usize, size: f64, moved: f64| -> Vec<Option<(usize, usize, u32)>> {
            let half = n as f64 / 2.0;
            (0..n).map(|i| {
                let v = (i as f64 + 0.5 - half - moved * n as f64) / size.max(1e-6) + half;
                (v >= 0.0 && v < n as f64).then(|| {
                    let v = ((v - 0.5).clamp(0.0, (n - 1) as f64) * 256.0) as usize;
                    (v >> 8, ((v >> 8) + 1).min(n - 1), v as u32 & 255)
                })
            }).collect()
        };
        let xs = from(w, wide, aside);
        for (row, y) in out.chunks_exact_mut(w).zip(from(h, high, 0.0)) {
            let Some((y0, y1, fy)) = y else { continue };
            let (a, b) = (&s[y0 * w..][..w], &s[y1 * w..][..w]);
            for (d, x) in row.iter_mut().zip(&xs) {
                let Some((x0, x1, fx)) = *x else { continue };
                let top = a[x0] as u32 * (256 - fx) + a[x1] as u32 * fx;
                let low = b[x0] as u32 * (256 - fx) + b[x1] as u32 * fx;
                let v = (top * (256 - fy) + low * fy + 32768) >> 16;
                *d = ((*d as u32 * (256 - solid) + v * solid + 128) >> 8) as u8;
            }
        }
    }
}

/// The middle of a big picture, from all of it (k = 0) to a screenful of its own pixels (k = 1). It moves by parts of a pixel, so it is smooth.
fn closer(p: &Picture, (bw, bh): (usize, usize), (w, h): (usize, usize), k: f64) -> Picture {
    let part = 1.0 - k * (1.0 - 1.0 / CLOSER);
    let planes = std::array::from_fn(|c| {
        let sh = (c > 0) as usize;
        let (bw, bh, w, h) = (bw >> sh, bh >> sh, w >> sh, h >> sh);
        let s = &p.planes[c];
        // Where each pixel comes from, in 256ths of a pixel.
        let from = |n: usize, big: usize| -> Vec<(usize, u32)> {
            let step = big as f64 * part / n as f64;
            let first = big as f64 * (1.0 - part) / 2.0 + step / 2.0 - 0.5;
            (0..n).map(|i| { let v = ((first + step * i as f64).clamp(0.0, (big - 1) as f64) * 256.0) as usize; ((v >> 8).min(big - 2), (v - (v >> 8).min(big - 2) * 256) as u32) }).collect()
        };
        let xs = from(w, bw);
        let mut out = Vec::with_capacity(w * h);
        for (y, fy) in from(h, bh) {
            let (a, b) = (&s[y * bw..][..bw], &s[(y + 1) * bw..][..bw]);
            out.extend(xs.iter().map(|&(x, fx)| {
                let top = a[x] as u32 * (256 - fx) + a[x + 1] as u32 * fx;
                let low = b[x] as u32 * (256 - fx) + b[x + 1] as u32 * fx;
                ((top * (256 - fy) + low * fy + 32768) >> 16) as u8
            }));
        }
        out
    });
    Picture { planes, deep: false }
}

/// What a clip says about itself, or None for a still picture.
pub fn kind(p: &Path) -> Result<Option<About>> {
    let still = p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "webp", "bmp", "heic", "avif", "tif", "tiff"].iter().any(|k| e.eq_ignore_ascii_case(k)));
    if still { return Ok(None) }
    probe(p).map_err(|e| format!("{}: {e}", p.file_name().unwrap_or_default().to_string_lossy())).and_then(|a| if a.video { Ok(Some(a)) } else { Err("A song cannot be used as a picture.".into()) })
}

/// When each picture starts. The ones without a time of their own share what is left of the song.
fn timetable(want: &[f64], song: f64) -> Vec<f64> {
    let set: f64 = want.iter().filter(|&&s| s > 0.0).sum();
    let free = want.iter().filter(|&&s| s <= 0.0).count();
    let share = if free > 0 { ((song - set) / free as f64).max(0.5) } else { 0.0 };
    let mut at = 0.0;
    want.iter().map(|&s| { let from = at; at += if s > 0.0 { s } else { share }; from }).collect()
}

/// How to put a picture of any shape on the whole screen: filling it, or whole over a soft copy of itself.
fn place((w, h): (usize, usize), fill: bool) -> String {
    let end = format!("scale={w}:{h}:out_color_matrix=bt709:out_range=tv,setsar=1,format=yuv420p");
    if fill {
        return format!("scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{h},{end}");
    }
    format!("split[a][b];[a]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},boxblur=min(40\\,min(w\\,h)/8):3,eq=brightness=-0.12[c];[b]scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos[d];[c][d]overlay=(W-w)/2:(H-h)/2:format=rgb,{end}")
}

fn slide(p: &Path, size: (usize, usize), fill: bool) -> Result<Picture> {
    let out = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-i"]).arg(p).args(["-map", "0:v:0", "-frames:v", "1", "-vf", &place(size, fill), "-f", "rawvideo", "-"]).stdin(Stdio::null()).output().map_err(missing)?;
    picture(&mut &out.stdout[..], size.0, size.1, false).ok_or_else(|| format!("{} is not a picture that FFmpeg can read.", p.file_name().unwrap_or_default().to_string_lossy()))
}

/// Part of a clip, already the size and speed of the music video. Its own sound is left out.
fn clip(s: &Shot, a: &About, (w, h): (usize, usize), rate: (u32, u32), long: f64) -> Result<(Reading, BufReader<std::process::ChildStdout>)> {
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-ss", &format!("{:.3}", s.start), "-t", &format!("{:.3}", long.min(86400.0)), "-i"]).arg(&s.path).args(["-map", "0:V:0", "-an", "-sn"]);
    // A clip of the same shape needs no soft copy behind it, which saves a lot of time.
    let same = (a.w as f64 / a.h as f64 / (w as f64 / h as f64) - 1.0).abs() < 0.01;
    let filter = format!("fps={}/{},{}{}scale='trunc(iw*sar/2)*2':ih,setsar=1,{}", rate.0, rate.1, if a.interlaced { "yadif," } else { "" }, tone(a), place((w, h), s.fill || same));
    let mut child = c.args(["-vf", &filter, "-f", "rawvideo", "-"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(missing)?;
    let out = BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
    Ok((Reading(child), out))
}

/// How different two pictures are, from 0 to 255, and how their light is spread.
struct Scene {
    small: Vec<u8>,
    last: f32,
}

impl Scene {
    fn cut(&mut self, p: &Picture, w: usize) -> bool {
        let y = &p.planes[0];
        // With two bytes a pixel, the top eight of the ten bits are enough here.
        let flat: Vec<u8>;
        let y = if p.deep { flat = y.as_chunks::<2>().0.iter().map(|b| (u16::from_le_bytes(*b) >> 2) as u8).collect(); &flat } else { y };
        let small: Vec<u8> = y.chunks(w * 8).flat_map(|r| r[..w].chunks(8).map(|c| (c.iter().map(|&v| v as u32).sum::<u32>() / c.len() as u32) as u8)).collect();
        if self.small.len() != small.len() {
            (self.small, self.last) = (small, 0.0);
            return false;
        }
        let d = small.iter().zip(&self.small).map(|(&a, &b)| a.abs_diff(b) as u64).sum::<u64>() as f32 / small.len() as f32;
        let yes = d > 14.0 && d > self.last * 2.5;
        self.last = d * 0.6 + self.last * 0.4;
        self.small = small;
        yes
    }
}

/// The most bytes the pictures may take, so that a film never comes out bigger than the video it was made from.
/// A video that was already packed small has lost its fine detail, and storing what is left perfectly is a waste.
pub fn ceiling(a: &About, aim: Aim) -> Option<f64> {
    let Aim::Quality(q) = aim else { return None };
    // Best may use nearly as much as the original, Good about two thirds, and so on down.
    let share = (0.95 - (q as f64 - 31.0) * 0.04).clamp(0.3, 0.95);
    // Newer formats had less to spare.
    let newer = match a.video_codec.as_str() { "hevc" | "vp9" => 1.35, "av1" => 1.6, _ => 1.0 };
    Some(a.video_bytes * (share * newer).min(0.95))
}

/// About how many bytes the film will take, from short pieces of it. `known` is what an earlier try found, to change the quality without trying again.
/// The sound is left out when it is lossless, because its size cannot be told beforehand.
pub fn expect(src: &Path, wish: Wish, keep: &[usize], stop: &AtomicBool, known: Option<[f64; 2]>) -> Result<(f64, [f64; 2])> {
    let a = prepare(src, wish)?;
    let (Aim::Quality(q) | Aim::Exact(q)) = wish.aim else { return Err("The size is already chosen.".into()) };
    let m = match known { Some(m) => m, None => sample(src, &a, fit(&a, wish.height.unwrap_or(2160)), 0, stop, &|_| {})? };
    let picture = (m[0] + m[1] * q as f64).exp() * if wish.effort == 0 { 1.0 } else { 0.93 } * a.seconds * a.rate.0 as f64 / a.rate.1 as f64;
    let sound: f64 = kept(&a, keep).iter().map(|&i| match wish.sound {
        Sound::Lossless => 0.0,
        Sound::Opus(r) => r as f64,
        Sound::Chosen => a.tracks[i].kbps.unwrap_or(128.0).clamp(48.0, 128.0),
    }).sum();
    Ok((ceiling(&a, wish.aim).map_or(picture, |c| picture.min(c)) + sound * 125.0 * a.seconds, m))
}

/// The sound tracks to keep, in the order asked for. The first one if none were chosen.
fn kept(a: &About, keep: &[usize]) -> Vec<usize> {
    let mut v: Vec<usize> = Vec::new();
    for &k in keep {
        if k < a.tracks.len() && !v.contains(&k) { v.push(k) }
    }
    if v.is_empty() && !a.tracks.is_empty() { v.push(0) }
    v
}

/// One sound to pack: which file, which track in it, and what people will see it called.
struct Heard {
    path: PathBuf,
    track: usize,
    about: Track,
    lang: String,
    label: String,
}

/// Packs the sound into a file of its own, and says what it became.
/// A file, not a pipe: FLAC and MP3 write their length at the start when they finish, and players need it for skipping.
fn pack_sound(t: &Heard, seconds: f64, share: f64, wish: Wish, song: bool, side: &Path, stop: &AtomicBool, tell: &(dyn Fn(Progress) + Sync)) -> Result<String> {
    tell(Progress { stage: "Packing the sound", ..Default::default() });
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-y", "-progress", "pipe:1", "-i"]).arg(&t.path).args(["-map", &format!("0:a:{}", t.track), "-vn", "-map_metadata", "-1"]);
    let a = &t.about;
    let khz = a.hz as f64 / 1000.0;
    let words = match wish.sound {
        // Browsers play these as they are, so nothing is gained by packing them again.
        Sound::Lossless if song && a.codec == "mp3" => { c.args(["-c:a", "copy", "-f", "mp3"]); "MP3, exactly as it was".into() }
        Sound::Lossless if song && a.codec == "opus" => { c.args(["-c:a", "copy", "-f", "ogg"]); "Opus, exactly as it was".into() }
        Sound::Lossless => {
            if !song { c.args(["-af", "aresample=async=1:first_pts=0"]); }
            // Sound that already lost something has nothing to put in the extra bits.
            let deep = a.deep && a.whole;
            c.args(["-c:a", "flac", "-compression_level", "8", "-sample_fmt", if deep { "s32" } else { "s16" }, "-f", "flac"]);
            format!("Lossless FLAC, {}-bit, {khz} kHz", if deep { 24 } else { 16 })
        }
        w => {
            let rate = match (w, wish.aim) {
                (Sound::Opus(r), _) => r,
                _ if song => 256,
                // With little room, sound gets less too, but never under 48 kbps.
                (_, Aim::Size(b)) => (b as f64 * 8.0 / seconds / 1000.0 * 0.12 * share).clamp(48.0, 128.0) as u32,
                // Nothing is gained by giving sound more than it had.
                _ => a.kbps.map_or(128, |k| (k as u32).clamp(48, 128)),
            };
            c.args(["-ac", "2", "-af", "aresample=async=1:first_pts=0", "-ar", "48000", "-c:a", "libopus", "-b:a", &format!("{rate}k"), "-f", "ogg"]);
            format!("Opus, {rate} kbps")
        }
    };
    let mut c = Reading(c.arg(side).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(missing)?);
    for l in BufReader::new(c.0.stdout.take().unwrap()).lines().map_while(std::io::Result::ok) {
        if stop.load(Ordering::Relaxed) { return Err("Stopped.".into()) }
        if let Some(at) = l.strip_prefix("out_time_us=").and_then(|t| t.parse::<f64>().ok()) {
            tell(Progress { stage: "Packing the sound", done: (at / 1e6 / seconds).clamp(0.0, 1.0) as f32, ..Default::default() });
        }
    }
    // Sound cut short by a damaged file or a full disk must not pass for the whole of it.
    if c.0.wait().is_ok_and(|s| s.success()) { Ok(words) } else { Err("The sound could not be packed. The file may be damaged, or the disk full.".into()) }
}

/// The longest group: about five seconds, or less for big pictures, so memory and skipping stay reasonable.
fn longest(w: usize, h: usize, still: bool) -> usize {
    // Still pictures unpack quickly, so they can have longer groups, and fewer whole pictures to store.
    match w * h { 0..=1_300_000 => 129, ..=4_500_000 => if still { 129 } else { 65 }, _ => if still { 65 } else { 33 } }
}

fn workers(w: usize, h: usize, still: bool, deep: bool) -> usize {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    // Pictures being worked on may use up to a third of the memory.
    let group = w * h * 3 / 2 * (1 + deep as usize) * longest(w, h, still) + (w + 192) * (h + 192) * 40;
    cores.min(memory() / 3 / group).max(1)
}

/// The memory this program may use, in bytes. Docker can set a limit of its own.
fn memory() -> usize {
    let read = |p: &str| std::fs::read_to_string(p).ok();
    let all = read("/proc/meminfo").and_then(|t| t.lines().next()?.split_whitespace().nth(1)?.parse::<usize>().ok()).map_or(8_000_000_000, |k| k * 1024);
    let limit = read("/sys/fs/cgroup/memory.max").and_then(|t| t.trim().parse().ok()).unwrap_or(usize::MAX);
    all.min(limit)
}

/// About how many pictures a second this computer will make, from a moment's work on a piece of this very video.
pub fn pace(src: &Path, height: Option<usize>, qp: f32, effort: u8) -> Result<f64> {
    let a = probe(src)?;
    let (w, h) = fit(&a, height.unwrap_or(2160));
    let (cw, ch) = (w.min(640) / 16 * 16, h.min(368) / 16 * 16);
    let out = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-ss", &format!("{:.2}", a.seconds * 0.4), "-i"]).arg(src)
        .args(["-map", "0:V:0", "-frames:v", "17", "-vf", &format!("scale={w}:{h},crop={cw}:{ch},format=yuv420p"), "-f", "rawvideo", "-"]).stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(missing)?;
    let mut r = &out.stdout[..];
    let pics: Vec<Picture> = std::iter::from_fn(|| picture(&mut r, cw, ch, false)).collect();
    if pics.is_empty() {
        return Err("FFmpeg could not read any pictures from that video.".into());
    }
    let t = std::time::Instant::now();
    encode_group(&pics, cw, ch, Settings { qp, effort }, &AtomicBool::new(false));
    let one = pics.len() as f64 * (cw * ch) as f64 / t.elapsed().as_secs_f64() / (w * h) as f64;
    // Cores share memory and heat, so many together do less than their sum.
    Ok(one * (workers(w, h, false, a.deep) as f64).powf(0.85))
}

/// Bytes for each picture at a few qualities, from short pieces spread through the film.
fn sample(src: &Path, a: &About, size: (usize, usize), effort: u8, stop: &AtomicBool, tell: &dyn Fn(f32)) -> Result<[f64; 2]> {
    const QP: [f32; 2] = [28.0, 42.0];
    let fps = a.rate.0 as f64 / a.rate.1 as f64;
    let n = ((a.seconds / 40.0).ceil() as usize).clamp(3, 12);
    let len = 33.min((a.seconds * fps / n as f64) as usize).max(1);
    let mut total = [0f64; 2];
    let mut count = 0;
    let todo: Vec<usize> = (0..n).collect();
    for part in todo.chunks(workers(size.0, size.1, false, a.deep).min(4)) {
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped.".into());
        }
        let got: Vec<(usize, [f64; 2])> = std::thread::scope(|s| {
            let hands: Vec<_> = part.iter().map(|&i| s.spawn(move || {
                let from = a.seconds * (i as f64 + 0.5) / n as f64 - len as f64 / fps / 2.0;
                let (_c, mut r) = read(src, a, size, from.max(0.0), Some(len)).ok()?;
                let pics: Vec<Picture> = std::iter::from_fn(|| picture(&mut r, size.0, size.1, a.deep)).collect();
                (!pics.is_empty()).then(|| {
                    let b = QP.map(|qp| {
                        let c = encode_group(&pics, size.0, size.1, Settings { qp, effort: 0 }, stop);
                        // The first picture is costly, and full groups have fewer of them than these short pieces.
                        let key = c[0].data.len() as f64;
                        let share = (pics.len() as f64 / (longest(size.0, size.1, false) as f64 * 0.7)).min(1.0);
                        c[1..].iter().map(|c| c.data.len() as f64 + 4.0).sum::<f64>() + key * share
                    });
                    (pics.len(), b)
                })
            })).collect();
            hands.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
        });
        for (k, b) in got {
            count += k;
            total[0] += b[0];
            total[1] += b[1];
        }
        tell((part[part.len() - 1] + 1) as f32 / n as f32);
    }
    if count == 0 {
        return Err("FFmpeg could not read any pictures from that video.".into());
    }
    // Quick is used here whatever was asked for. It comes out about 7% bigger than the others.
    let more = if effort == 0 { 1.0 } else { 0.93 };
    let [x, y] = total.map(|t| (t / count as f64 * more).max(1.0).ln());
    let slope = ((y - x) / (QP[1] - QP[0]) as f64).min(-0.02);
    Ok([x - slope * QP[0] as f64, slope])
}

struct Shared {
    queue: Vec<(usize, f32, Vec<Picture>)>,
    done: BTreeMap<usize, (usize, f32, Vec<Vec<u8>>)>,
    busy: usize,
    finished: bool,
}

/// Makes a film. `given` holds the details that were typed in, which win over the file's own.
pub fn encode(from: &Source, out: &Path, wish: Wish, given: &Value, stop: &AtomicBool, tell: &(dyn Fn(Progress) + Sync)) -> Result<Made> {
    let mut a = prepare(from.path(), wish)?;
    let mut reel = None;
    let mut sounds: Vec<Heard> = Vec::new();
    match from {
        Source::Video(..) if !a.video => return Err("That file has sound but no video. Make a music video from it instead.".into()),
        Source::Video(p, keep) => sounds.extend(kept(&a, keep).into_iter().map(|i| { let t = &a.tracks[i]; Heard { path: p.clone(), track: i, about: t.clone(), lang: t.lang.clone(), label: t.label.clone() } })),
        Source::Song { sound, shots, again, size, others } => {
            if a.tracks.is_empty() {
                return Err("There is no sound in that file.".into());
            }
            if shots.is_empty() {
                return Err("Add at least one picture or video clip.".into());
            }
            sounds.push(Heard { path: sound.clone(), track: 0, about: a.tracks[0].clone(), lang: String::new(), label: String::new() });
            for (p, label) in others {
                let t = probe(p)?.tracks.into_iter().next().ok_or("There is no sound in one of the other versions of the song.")?;
                sounds.push(Heard { path: p.clone(), track: 0, about: t, lang: String::new(), label: label.clone() });
            }
            // As many pictures a second as the quickest clip, up to 30. Still pictures need far fewer.
            let mut rate = if shots.len() == 1 && shots[0].zoom == 0 { (2, 1) } else if shots.iter().any(|s| s.zoom != 0 || s.turn != Turn::Cut) { (24, 1) } else { (12, 1) };
            let mut clips = false;
            for (i, s) in shots.iter().enumerate() {
                if stop.load(Ordering::Relaxed) { return Err("Stopped.".into()) }
                tell(Progress { stage: "Looking at the pictures", done: i as f32 / shots.len() as f32, w: size.0, h: size.1, ..Default::default() });
                if !s.path.is_file() { return Err(format!("{} is no longer there.", s.path.display())) }
                let Some(c) = kind(&s.path)? else { continue };
                if s.start >= c.seconds { return Err(format!("{} is shorter than the place it should start from.", s.path.file_name().unwrap_or_default().to_string_lossy())) }
                let fps = |r: (u32, u32)| r.0 as f64 / r.1 as f64;
                let own = if fps(c.rate) > 30.5 { (30, 1) } else { c.rate };
                rate = if !clips { if fps(own) < 23.0 { (24, 1) } else { own } } else if fps(own) > fps(rate) { own } else { rate };
                clips = true;
            }
            (a.w, a.h, a.rate, a.colour, a.deep, a.interlaced) = (size.0, size.1, rate, file::PLAIN, false, false);
            reel = Some((Reel::new(shots.clone(), a.seconds, *again, rate, *size), !clips));
        }
    }
    let part = out.with_extension("vav.part");
    let r = work(from, &a, &sounds, &part, wish, reel, stop, tell).and_then(|m| {
        tell(Progress { stage: "Adding the details", done: 0.999, w: m.w, h: m.h, bytes: m.bytes, ..Default::default() });
        let (mut json, cover) = gather(from, &a, given);
        json["sound"] = json!(m.sound);
        if m.sounds.len() > 1 { json["sounds"] = json!(m.sounds) }
        if a.colour != file::PLAIN { json["colour"] = json!(if a.colour == file::HDR_PQ { "HDR10" } else { "HDR (HLG)" }) }
        let bytes = set_details(&part, &json, &cover)?;
        Ok(Made { bytes, ..m })
    });
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
        return if stop.load(Ordering::Relaxed) { Err("Stopped.".into()) } else { r };
    }
    // Never replaces a film that is already there.
    if out.exists() {
        return Err(format!("{} is already there. The new film is in {}", out.display(), part.display()));
    }
    std::fs::rename(&part, out).map_err(|e| format!("The film could not be saved: {e}"))?;
    r
}

#[allow(clippy::too_many_arguments)]
fn work(from: &Source, a: &About, tracks: &[Heard], part: &Path, wish: Wish, reel: Option<(Reel, bool)>, stop: &AtomicBool, tell: &(dyn Fn(Progress) + Sync)) -> Result<Made> {
    let fail = |e: std::io::Error| if e.kind() == std::io::ErrorKind::StorageFull { "The disk is full.".to_string() } else { format!("The film could not be written: {e}") };
    let src = from.path();
    let song = reel.is_some();
    let still = reel.as_ref().is_some_and(|r| r.1);
    let mut f = std::fs::File::create(part).map_err(fail)?;
    f.write_all(&[0; file::HEAD]).map_err(fail)?;
    let fps = a.rate.0 as f64 / a.rate.1 as f64;
    let expected = (a.seconds * fps).max(1.0);

    // Sound first, because its size is needed to share out the rest.
    let (mut sound, mut first) = (0, 0);
    let mut sounds: Vec<Value> = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let side = part.with_extension("sound.vav.part");
        let r = pack_sound(t, a.seconds, 1.0 / tracks.len() as f64, wish, song, &side, stop, tell).and_then(|words| {
            let size = std::io::copy(&mut std::fs::File::open(&side).map_err(fail)?, &mut f).map_err(fail)?;
            sounds.push(json!({ "label": t.label, "lang": t.lang, "what": words, "at": file::HEAD as u64 + sound, "size": size }));
            if i == 0 { first = size }
            sound += size;
            Ok(())
        });
        let _ = std::fs::remove_file(&side);
        r?;
    }

    // Choose the picture's size and quality.
    let mut note = None;
    let full = a.w.min(a.h).max(a.w.max(a.h) * 9 / 16);
    let mut talls: Vec<usize> = match wish.height { Some(t) => vec![t.max(16)], None => vec![full.min(2160)] };
    let (mut size, mut qp, mut model, mut budget) = (fit(a, talls[0]), 30.0f32, None, None);
    if let Aim::Quality(q) | Aim::Exact(q) = wish.aim {
        qp = q;
    }
    let mut finest = 6.0;
    // A video with plenty of data for each pixel never comes near its ceiling, so it need not be tried first.
    let dense = a.video_bytes * 8.0 / (expected * (a.w * a.h) as f64) > 0.12;
    if let (Some(room), false, false) = (ceiling(a, wish.aim), song, dense) {
        let (w, h) = size;
        let say = |d| tell(Progress { stage: "Trying short pieces", done: d, w, h, ..Default::default() });
        let m = sample(src, a, size, wish.effort, stop, &say)?;
        finest = qp;
        // The whole file has to stay under the original too: sound, cover, subtitles and all.
        let whole = src.metadata().map_or(room, |m| m.len() as f64) * 0.96 - sound as f64 - 150_000.0 - expected * 0.4;
        let room = room.min(whole).max(room * 0.4);
        qp = qp.max((((room / expected).ln() - m[0]) / m[1]) as f32).min(62.0);
        if qp > finest + 1.0 {
            note = Some("The original was already packed small, so this was kept smaller still.".into());
        }
        (model, budget) = (Some(m), Some(room));
    }
    if let (Aim::Size(bytes), false) = (wish.aim, song) {
        let room = bytes as f64 * 0.985 - sound as f64 - file::HEAD as f64 - expected * 0.4;
        if room < expected * 40.0 {
            return Err(format!("That is too small for a film this long. Try {} MB or more.", ((sound as f64 + expected * 200.0) / 0.97 / 1e6).ceil()));
        }
        if wish.height.is_none() {
            talls.extend([1440, 1080, 720].into_iter().filter(|&t| t < full));
        }
        let want = (room / expected).ln();
        let mut i = 0;
        loop {
            size = fit(a, talls[i]);
            let (w, h) = size;
            let say = |d| tell(Progress { stage: "Trying short pieces", done: d, w, h, ..Default::default() });
            say(0.0);
            let m = sample(src, a, size, wish.effort, stop, &say)?;
            qp = (((want - m[0]) / m[1]) as f32).clamp(8.0, 60.0);
            model = Some(m);
            // Rougher than this, and a smaller picture looks better. Guess which size will do, then try it.
            let good = |t: usize| {
                let (x, y) = fit(a, t);
                let less = 0.8 * ((x * y) as f64 / (w * h) as f64).ln();
                (want - m[0] - less) / m[1] <= 39.0
            };
            if qp <= 39.5 || i + 1 == talls.len() {
                break;
            }
            i = (i + 1..talls.len()).find(|&k| good(talls[k])).unwrap_or(talls.len() - 1);
        }
        if qp > 48.0 {
            note = Some("There was little room for a film this long, so the picture is rough. A bigger size will look better.".into());
        }
        budget = Some(room);
    }
    let (w, h) = size;
    let most = longest(w, h, still);
    let hands = workers(w, h, still, a.deep);

    let shared = Mutex::new(Shared { queue: vec![], done: BTreeMap::new(), busy: 0, finished: false });
    let bell = Condvar::new();
    let quit = AtomicBool::new(false);
    let began = std::time::Instant::now();
    tell(Progress { stage: "Making the film", w, h, ..Default::default() });
    let mut index: Vec<file::Group> = Vec::new();
    let mut at = file::HEAD as u64 + sound;
    let mut pictures = 0u32;
    let mut problem: Option<String> = None;

    std::thread::scope(|s| {
        for _ in 0..hands {
            s.spawn(|| loop {
                let mut g = shared.lock().unwrap();
                let (i, qp, pics) = loop {
                    if quit.load(Ordering::Relaxed) { return }
                    if !g.queue.is_empty() { break g.queue.remove(0) }
                    if g.finished { return }
                    g = bell.wait(g).unwrap();
                };
                drop(g);
                let coded = encode_group(&pics, w, h, Settings { qp, effort: wish.effort }, stop).into_iter().map(|c| c.data).collect();
                let mut g = shared.lock().unwrap();
                g.done.insert(i, (pics.len(), qp, coded));
                g.busy -= 1;
                bell.notify_all();
            });
        }
        let run = || -> Result<()> {
            let mut r = match reel {
                Some((r, _)) => Pictures::Reel(r),
                None => { let (c, r) = read(src, a, size, 0.0, None)?; Pictures::Video(c, r, a.deep) }
            };
            let mut scene = Scene { small: vec![], last: 0.0 };
            let mut held: Option<Picture> = None;
            let (mut sent, mut wrote) = (0, 0);
            let (mut spent, mut guessed) = (0f64, 0f64);
            let mut open = true;
            while open || wrote < sent {
                if stop.load(Ordering::Relaxed) {
                    return Err("Stopped.".into());
                }
                // Gather one group, ending early where the scene changes.
                let mut pics = Vec::new();
                while open && pics.len() < most {
                    let Some(p) = (match held.take() { Some(p) => Some(p), None => r.next(w, h)? }) else { open = false; break };
                    let cut = scene.cut(&p, w);
                    if cut && pics.len() >= 8 {
                        held = Some(p);
                        break;
                    }
                    pics.push(p);
                }
                if !pics.is_empty() {
                    if let (Some(m), Some(room)) = (model, budget) {
                        // Steer towards the size asked for, trusting what really happened more as the film goes on.
                        let past = pictures as f64 / expected;
                        let trust = past / (past + 0.08);
                        let real = if guessed > 0.0 { 1.0 + (spent / guessed - 1.0) * trust } else { 1.0 };
                        let ahead = (shared.lock().unwrap().busy * most) as f64;
                        let left = (expected - pictures as f64 - ahead).max(expected * 0.01);
                        let flying = ahead * (m[0] + m[1] * qp as f64).exp() * real;
                        let want = ((room - spent - flying).max(room * 0.002) / left / real).ln();
                        let next = ((want - m[0]) / m[1]) as f32;
                        let step = if past > 0.9 { 6.0 } else { 2.0 };
                        qp = next.clamp(qp - step, qp + step).clamp(finest, 62.0);
                    }
                    let mut g = shared.lock().unwrap();
                    g.queue.push((sent, qp, pics));
                    g.busy += 1;
                    sent += 1;
                    bell.notify_all();
                }
                // Write what is ready, in order. Wait if enough is already on its way.
                loop {
                    let mut g = shared.lock().unwrap();
                    while !g.done.contains_key(&wrote) && (g.busy > hands || (!open && wrote < sent)) && !stop.load(Ordering::Relaxed) {
                        g = bell.wait_timeout(g, std::time::Duration::from_millis(300)).unwrap().0;
                    }
                    let Some((n, q, coded)) = g.done.remove(&wrote) else { break };
                    drop(g);
                    let mut d = Vec::with_capacity(coded.iter().map(|c| c.len() + 4).sum());
                    for c in &coded {
                        d.extend((c.len() as u32).to_le_bytes());
                        d.extend(c);
                    }
                    f.write_all(&d).map_err(fail)?;
                    index.push(file::Group { first: pictures, count: n as u32, at, size: d.len() as u32, check: file::crc(&d) });
                    at += d.len() as u64;
                    pictures += n as u32;
                    wrote += 1;
                    spent += d.len() as f64;
                    if let Some(m) = model {
                        guessed += n as f64 * (m[0] + m[1] * q as f64).exp();
                    }
                    tell(Progress { stage: "Making the film", done: (pictures as f64 / expected).min(0.999) as f32, speed: pictures as f32 / began.elapsed().as_secs_f32(), w, h, bytes: at });
                }
            }
            // A stopped group is cut short, so it must never end up in a finished film.
            if stop.load(Ordering::Relaxed) { Err("Stopped.".into()) } else { Ok(()) }
        };
        problem = run().err();
        quit.store(problem.is_some(), Ordering::Relaxed);
        shared.lock().unwrap().finished = true;
        bell.notify_all();
    });
    if let Some(p) = problem {
        return Err(p);
    }
    if pictures == 0 {
        return Err("FFmpeg could not read any pictures from that video.".into());
    }
    let list = file::write_index(&index);
    f.write_all(&list).map_err(fail)?;
    let info = file::Info { w: w as u16, h: h as u16, colour: a.colour, rate: a.rate, pictures, index_at: at, sound_at: if first > 0 { file::HEAD as u64 } else { 0 }, sound_size: first, ..Default::default() };
    f.seek(SeekFrom::Start(0)).map_err(fail)?;
    f.write_all(&info.write()).map_err(fail)?;
    f.sync_all().map_err(fail)?;
    let bytes = at + list.len() as u64;
    if note.is_none() {
        if let Aim::Size(want) = wish.aim {
            if bytes > want {
                note = Some(format!("It came out {:.0}% over the size you asked for.", (bytes as f64 / want as f64 - 1.0) * 100.0));
            }
        }
    }
    let old = src.metadata().map_or(0, |m| m.len());
    if note.is_none() && !song && bytes > old && matches!(wish.aim, Aim::Quality(_)) {
        note = Some("This is bigger than the original, which was already packed hard. Choose Small, or a size.".into());
    }
    if !a.flat.is_empty() && note.is_none() {
        note = Some("The original is HDR. It was changed to ordinary colour, as you asked.".into());
    }
    if wish.plain && a.flat.is_empty() && note.is_none() && matches!(from, Source::Video(..)) && probe(src).is_ok_and(|a| a.colour != file::PLAIN) {
        note = Some("The original is HDR, and this FFmpeg cannot change it to ordinary colour properly. Colours may look pale.".into());
    }
    let words = sounds.first().map_or(String::new(), |s| s["what"].as_str().unwrap_or("").to_string());
    Ok(Made { bytes, w, h, note, sound: words, sounds })
}

/// The details for a new film: what was typed in, then what the file says, with its subtitles, chapters and a cover.
fn gather(from: &Source, a: &About, given: &Value) -> (Value, Vec<u8>) {
    let mut d = a.tags.clone();
    d["kind"] = json!(if matches!(from, Source::Song { .. }) { "music" } else { "film" });
    for (k, v) in tidy(given).as_object().into_iter().flatten() {
        d[k] = v.clone();
    }
    if d["title"].as_str().is_none_or(str::is_empty) {
        d["title"] = json!(from.path().file_stem().unwrap_or_default().to_string_lossy());
    }
    d["chapters"] = json!(a.chapters);
    let run = |args: &[&str], p: &Path, more: &[&str]| Command::new("ffmpeg").args(["-nostdin", "-v", "error"]).args(args).arg("-i").arg(p).args(more).arg("-").stdin(Stdio::null()).stderr(Stdio::null()).output().map_or(vec![], |o| o.stdout);
    let subs: Vec<Value> = a.subtitles.iter().take(40).filter_map(|(i, lang, label)| {
        let t = String::from_utf8(run(&[], from.path(), &["-map", &format!("0:s:{i}"), "-f", "webvtt"])).ok()?;
        t.contains("-->").then(|| json!({ "lang": lang, "label": label, "text": t }))
    }).collect();
    d["subtitles"] = json!(subs);
    let small = format!("{}scale='min(1000,iw)':-2", tone(&probe(from.path()).unwrap_or_else(|_| a.clone())));
    let jpeg = ["-map", "0:v:0", "-frames:v", "1", "-vf", &small, "-q:v", "4", "-f", "mjpeg"];
    let cover = match from {
        Source::Song { shots, .. } => {
            let clip = kind(&shots[0].path).ok().flatten();
            let small = format!("{}scale='min(1000,iw)':-2", clip.as_ref().map_or("", tone));
            let at = format!("{:.2}", shots[0].start + shots[0].seconds * 0.3);
            let begin = ["-ss", &at];
            run(if clip.is_some() { &begin } else { &[] }, &shots[0].path, &[&jpeg[..5], &[&small], &jpeg[6..]].concat())
        }
        Source::Video(p, _) => run(&["-ss", &format!("{:.2}", a.seconds * 0.12)], p, &[&["-map", "0:V:0"], &jpeg[2..]].concat()),
    };
    (d, cover)
}

/// One small picture out of a clip, for the editor.
pub fn still(p: &Path, at: f64) -> Result<Vec<u8>> {
    let a = kind(p)?;
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error"]);
    if let Some(a) = &a {
        // The very end of a clip has no picture after it.
        c.args(["-ss", &format!("{:.2}", at.clamp(0.0, (a.seconds - 0.2).max(0.0)))]);
    }
    let o = c.arg("-i").arg(p).args(["-map", "0:v:0", "-frames:v", "1", "-vf", &format!("{}scale='min(480,iw)':-2", a.as_ref().map_or("", tone)), "-q:v", "5", "-f", "mjpeg", "-"]).stdin(Stdio::null()).output().map_err(missing)?;
    if o.stdout.is_empty() { Err("There is no picture there.".into()) } else { Ok(o.stdout) }
}

/// A picture made ready to be a cover.
pub fn cover_from(p: &Path) -> Result<Vec<u8>> {
    let o = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-i"]).arg(p).args(["-frames:v", "1", "-vf", "scale='min(1000,iw)':-2", "-q:v", "4", "-f", "mjpeg", "-"]).stdin(Stdio::null()).output().map_err(missing)?;
    if o.stdout.is_empty() { Err("That is not a picture FFmpeg can read.".into()) } else { Ok(o.stdout) }
}

/// Keeps only the details .vav knows, at sensible lengths.
pub fn tidy(v: &Value) -> Value {
    let mut out = json!({});
    for k in ["title", "artist", "album", "year", "genre", "description", "language"] {
        if let Some(t) = v[k].as_str() {
            out[k] = json!(t.trim().chars().take(4000).collect::<String>());
        }
    }
    out
}

pub fn details(p: &Path) -> Result<(Value, Vec<u8>)> {
    let mut m = open(p)?;
    if m.info.details_at == 0 || m.info.details_size > 1 << 26 {
        return Ok((json!({}), vec![]));
    }
    let mut d = vec![0; m.info.details_size as usize];
    let ok = m.f.seek(SeekFrom::Start(m.info.details_at)).and_then(|_| m.f.read_exact(&mut d)).is_ok();
    Ok(file::read_details(&d).filter(|_| ok).map_or((json!({}), vec![]), |(j, c)| (serde_json::from_str(j).unwrap_or_default(), c.to_vec())))
}

/// Changes a film's details without making it again. Returns its new size.
/// shortcut: the old details stay in the file as unused space, copy the film without them if edits ever add up.
pub fn set_details(p: &Path, json: &Value, cover: &[u8]) -> Result<u64> {
    let fail = |e: std::io::Error| format!("The details could not be saved: {e}");
    let mut info = open(p)?.info;
    let d = file::write_details(&json.to_string(), cover);
    if d.len() > 1 << 26 {
        return Err("The cover and subtitles are too big together.".into());
    }
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(p).map_err(fail)?;
    let at = f.seek(SeekFrom::End(0)).map_err(fail)?;
    // The new details are safely in place before the film points to them, so stopping halfway loses nothing.
    f.write_all(&d).and_then(|_| f.sync_all()).map_err(fail)?;
    (info.details_at, info.details_size) = (at, d.len() as u32);
    f.seek(SeekFrom::Start(0)).and_then(|_| f.write_all(&info.write())).and_then(|_| f.sync_all()).map_err(fail)?;
    Ok(at + d.len() as u64)
}

pub struct Film {
    pub info: file::Info,
    pub groups: Vec<file::Group>,
    pub f: std::fs::File,
}

pub fn open(p: &Path) -> Result<Film> {
    let mut f = std::fs::File::open(p).map_err(|_| "There is no .vav file there.".to_string())?;
    let mut head = [0; file::HEAD];
    f.read_exact(&mut head).map_err(|_| "This is not a .vav file.".to_string())?;
    let info = file::Info::read(&head)?;
    const CUT: &str = "The end of this film is missing.";
    f.seek(SeekFrom::Start(info.index_at)).map_err(|e| e.to_string())?;
    let mut start = [0; 8];
    f.read_exact(&mut start).map_err(|_| CUT)?;
    let mut d = vec![0; file::index_size(&start).ok_or(CUT)?];
    d[..8].copy_from_slice(&start);
    f.read_exact(&mut d[8..]).map_err(|_| CUT)?;
    let groups = file::read_index(&d)?;
    Ok(Film { info, groups, f })
}

/// Writes every picture as Y4M, which FFmpeg and most video tools read.
pub fn decode(p: &Path, out: &mut impl Write) -> Result<u32> {
    let mut m = open(p)?;
    let (w, h) = (m.info.w as usize, m.info.h as usize);
    let end = |e: std::io::Error| e.to_string();
    let deep = m.info.colour != file::PLAIN;
    write!(out, "YUV4MPEG2 W{w} H{h} F{}:{} Ip A1:1 {}\n", m.info.rate.0, m.info.rate.1, if deep { "C420p10 XYSCSS=420P10" } else { "C420mpeg2" }).map_err(end)?;
    let mut d = vav::decoder::Decoder::new(w, h);
    let mut px = vec![0; w * h * 3 / 2 * (1 + deep as usize)];
    let mut n = 0;
    let whole = m.f.metadata().map_err(end)?.len();
    for g in &m.groups {
        if g.at + g.size as u64 > whole {
            return Err("The end of this file is missing.".into());
        }
        let mut data = vec![0; g.size as usize];
        m.f.seek(SeekFrom::Start(g.at)).map_err(end)?;
        m.f.read_exact(&mut data).map_err(end)?;
        if file::crc(&data) != g.check {
            return Err(format!("Part of this film is damaged, from picture {}.", g.first));
        }
        d.reset();
        for pic in file::pictures(&data) {
            d.decode(pic).map_err(|_| "Part of this film is damaged.".to_string())?;
            while let Some(f) = d.next() {
                if deep { f.show_deep(w, h, &mut px) } else { f.show(w, h, &mut px) }
                out.write_all(b"FRAME\n").and_then(|_| out.write_all(&px)).map_err(end)?;
                n += 1;
            }
        }
    }
    out.flush().map_err(end)?;
    Ok(n)
}

/// A name for the new film beside `dir`, not used by anything yet.
pub fn free_name(dir: &Path, stem: &str) -> PathBuf {
    (1..).map(|i| dir.join(if i == 1 { format!("{stem}.vav") } else { format!("{stem} {i}.vav") })).find(|p| !p.exists() && !p.with_extension("vav.part").exists()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pictures_share_the_song() {
        assert_eq!(timetable(&[0.0, 0.0], 60.0), vec![0.0, 30.0]);
        assert_eq!(timetable(&[10.0, 0.0, 0.0], 60.0), vec![0.0, 10.0, 35.0]);
        assert_eq!(timetable(&[40.0, 40.0, 0.0], 60.0), vec![0.0, 40.0, 80.0]);
    }
    #[test]
    fn shots_start_again() {
        let shot = |seconds| Shot { path: "a.png".into(), seconds, start: 0.0, fill: false, zoom: 0, turn: Turn::Fade, turn_long: 1.0 };
        let r = Reel::new(vec![shot(4.0), shot(6.0)], 25.0, true, (24, 1), (16, 16));
        assert_eq!(&r.starts[..5], &[0.0, 4.0, 10.0, 14.0, 20.0]);
        assert_eq!(r.shots.len(), r.starts.len());
        // Without it, the last one stays until the end.
        assert_eq!(Reel::new(vec![shot(4.0), shot(6.0)], 25.0, false, (24, 1), (16, 16)).starts, [0.0, 4.0]);
    }
    #[test]
    fn transitions_begin_with_the_old_and_end_with_the_new() {
        let grey = |v| Picture { planes: [vec![v; 32 * 16], vec![v; 16 * 8], vec![v; 16 * 8]], deep: false };
        for t in ["fade", "black", "flip", "zoomin", "zoomout", "slide"] {
            for (k, want) in [(0.0, 60), (0.5, 0), (1.0, 200)] {
                let mut out = grey(16);
                for (new, wide, high, aside, solid) in Turn::named(t).layers(k) {
                    lay(&mut out, &grey(if new { 200 } else { 60 }), (32, 16), (wide, high), aside, solid);
                }
                assert!(k == 0.5 || out.planes.iter().flatten().all(|&v| v == want), "{t} at {k}");
            }
        }
        // Never longer than half of the shot, and the very first one just starts.
        let shot = |seconds| Shot { path: "a.png".into(), seconds, start: 0.0, fill: false, zoom: 0, turn: Turn::Flip, turn_long: 9.0 };
        let r = Reel::new(vec![shot(4.0), shot(1.0), shot(20.0)], 25.0, false, (24, 1), (16, 16));
        assert_eq!([0, 1, 2, 3].map(|i| r.turning(i)), [0.0, 0.5, 3.0, 0.0]);
    }
    #[test]
    fn coming_closer_stays_inside() {
        let (big, size) = ((74, 38), (64, 32));
        let p = Picture { planes: [(0..big.0 * big.1).map(|i| (i % big.0 * 3) as u8).collect(), vec![9; 37 * 19], vec![200; 37 * 19]], deep: false };
        for k in [0.0, 0.3, 1.0] {
            let q = closer(&p, big, size, k);
            assert_eq!(q.planes.each_ref().map(|p| p.len()), [2048, 512, 512]);
            assert!(q.planes[0][..64].is_sorted() && q.planes[1].iter().all(|&v| v == 9));
        }
    }
}
