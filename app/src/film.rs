//! Turns any video FFmpeg can read into a .vav film, and a song with pictures into a music video.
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
    /// Kbps of the sound, if the file says.
    pub sound_kbps: Option<f64>,
    pub w: usize,
    pub h: usize,
    pub rate: (u32, u32),
    pub seconds: f64,
    pub sound: bool,
    /// What the sound is stored as, such as "flac", and whether nothing was thrown away to make it.
    pub codec: String,
    pub whole: bool,
    /// More than 16 bits in each sample.
    pub deep: bool,
    /// Samples a second.
    pub hz: u32,
    pub interlaced: bool,
    pub hdr: bool,
    /// False for a song. Its cover, if it has one, is not a video.
    pub video: bool,
    pub cover: bool,
    /// What the file says about itself: title, artist, album and so on.
    pub tags: Value,
    pub chapters: Vec<Value>,
    /// Subtitles made of text: which one, its language and its name.
    pub subtitles: Vec<(usize, String, String)>,
}

/// What to make a film from.
#[derive(Clone, Debug)]
pub enum Source {
    Video(PathBuf),
    /// A song, and pictures with how many seconds each is shown. 0 shares out the time that is left.
    Song { sound: PathBuf, pictures: Vec<(PathBuf, f64)>, fade: bool, size: (usize, usize) },
}

impl Source {
    pub fn path(&self) -> &Path {
        match self { Source::Video(p) => p, Source::Song { sound, .. } => sound }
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
    let heard = streams.iter().find(|s| s["codec_type"] == "audio");
    let sound = heard.is_some();
    let heard = heard.unwrap_or(&Value::Null);
    let codec = heard["codec_name"].as_str().unwrap_or("").to_string();
    let video = s.is_some();
    if !video && !sound {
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
    let kbps = |s: &Value| s["bit_rate"].as_str().and_then(|b| b.parse::<f64>().ok()).map(|b| b / 1000.0);
    let others: f64 = streams.iter().filter(|s| s["codec_type"] == "audio").filter_map(kbps).sum();
    let all = src.metadata().map_or(0.0, |m| m.len() as f64);
    Ok(About {
        video_codec: s["codec_name"].as_str().unwrap_or("").into(),
        video_bytes: kbps(s).map_or(all - others * 125.0 * seconds, |k| k * 125.0 * seconds).clamp(all * 0.02, all),
        sound_kbps: kbps(heard),
        w: w.round() as usize,
        h: h as usize,
        rate,
        seconds,
        sound,
        whole: codec.starts_with("pcm_") || codec.starts_with("dsd_") || ["flac", "alac", "wavpack", "ape", "tta", "truehd", "mlp", "tak", "shorten", "als"].contains(&codec.as_str()),
        deep: heard["bits_per_raw_sample"].as_str().and_then(|b| b.parse::<u32>().ok()).map_or(matches!(heard["sample_fmt"].as_str(), Some("s32" | "s32p" | "flt" | "fltp" | "dbl" | "dblp")), |b| b > 16),
        hz: heard["sample_rate"].as_str().and_then(|r| r.parse().ok()).unwrap_or(48000),
        codec,
        video,
        cover: streams.iter().any(|s| s["disposition"]["attached_pic"] == 1),
        tags: tags(&v, streams),
        chapters: v["chapters"].as_array().unwrap_or(&none).iter().filter_map(|c| Some(json!({ "at": c["start_time"].as_str()?.parse::<f64>().ok()?, "title": c["tags"]["title"].as_str().unwrap_or("") }))).take(500).collect(),
        subtitles: streams.iter().filter(|s| s["codec_type"] == "subtitle").enumerate().filter(|(_, s)| matches!(s["codec_name"].as_str(), Some("subrip" | "ass" | "ssa" | "mov_text" | "webvtt" | "text")))
            .map(|(i, s)| (i, s["tags"]["language"].as_str().unwrap_or("und").to_string(), s["tags"]["title"].as_str().unwrap_or("").to_string())).collect(),
        interlaced: matches!(s["field_order"].as_str(), Some("tt" | "bb" | "tb" | "bt")),
        hdr: matches!(s["color_transfer"].as_str(), Some("smpte2084" | "arib-std-b67")),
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

fn read(src: &Path, a: &About, (w, h): (usize, usize), from: f64, most: Option<usize>) -> Result<(Reading, BufReader<std::process::ChildStdout>)> {
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error"]);
    if from > 0.0 {
        c.args(["-ss", &format!("{from:.3}")]);
    }
    c.arg("-i").arg(src).args(["-map", "0:V:0", "-an", "-sn"]);
    let calm = if a.interlaced { "yadif," } else { "" };
    // HDR is brought down to ordinary colour properly, if this FFmpeg can.
    let hdr = if a.hdr && can_tone() { "zscale=t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv444p10le," } else { "" };
    let filter = format!("{calm}{hdr}scale={w}:{h}:flags=lanczos:out_color_matrix=bt709:out_range=tv,format=yuv420p");
    c.args(["-vf", &filter, "-fps_mode", "cfr", "-r", &format!("{}/{}", a.rate.0, a.rate.1)]);
    if let Some(n) = most {
        c.args(["-frames:v", &n.to_string()]);
    }
    let mut child = c.args(["-f", "rawvideo", "-"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(missing)?;
    let out = BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
    Ok((Reading(child), out))
}

fn picture(r: &mut impl Read, w: usize, h: usize) -> Option<Picture> {
    let mut p = Picture { planes: [vec![0; w * h], vec![0; w * h / 4], vec![0; w * h / 4]] };
    for q in &mut p.planes {
        r.read_exact(q).ok()?;
    }
    Some(p)
}

/// Where pictures come from, one after another.
enum Pictures {
    Video(#[allow(dead_code)] Reading, BufReader<std::process::ChildStdout>),
    Slides { all: Vec<(Picture, f64)>, fade: bool, fps: f64, at: u32, end: u32 },
}

impl Pictures {
    fn next(&mut self, w: usize, h: usize) -> Option<Picture> {
        match self {
            Pictures::Video(_, r) => picture(r, w, h),
            Pictures::Slides { all, fade, fps, at, end } => {
                if at >= end {
                    return None;
                }
                let t = *at as f64 / *fps;
                *at += 1;
                let i = all.iter().rposition(|s| s.1 <= t + 1e-9).unwrap_or(0);
                let since = t - all[i].1;
                let long = if i > 0 { (all.get(i + 1).map_or(f64::MAX, |n| n.1) - all[i].1).min(1.0) } else { 0.0 };
                if !*fade || i == 0 || since >= long {
                    return Some(all[i].0.clone());
                }
                let k = (since / long * 256.0) as u32;
                Some(Picture { planes: std::array::from_fn(|c| all[i - 1].0.planes[c].iter().zip(&all[i].0.planes[c]).map(|(&a, &b)| ((a as u32 * (256 - k) + b as u32 * k + 128) >> 8) as u8).collect()) })
            }
        }
    }
}

/// When each picture starts. The ones without a time of their own share what is left of the song.
fn timetable(want: &[f64], song: f64) -> Vec<f64> {
    let set: f64 = want.iter().filter(|&&s| s > 0.0).sum();
    let free = want.iter().filter(|&&s| s <= 0.0).count();
    let share = if free > 0 { ((song - set) / free as f64).max(0.5) } else { 0.0 };
    let mut at = 0.0;
    want.iter().map(|&s| { let from = at; at += if s > 0.0 { s } else { share }; from }).collect()
}

/// One picture on the whole screen, over a soft copy of itself if its shape is different.
fn slide(p: &Path, (w, h): (usize, usize)) -> Result<Picture> {
    let filter = format!("split[a][b];[a]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},boxblur=min(40\\,min(w\\,h)/8):3,eq=brightness=-0.12[c];[b]scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos[d];[c][d]overlay=(W-w)/2:(H-h)/2:format=rgb,scale={w}:{h}:out_color_matrix=bt709:out_range=tv,format=yuv420p");
    let out = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-i"]).arg(p).args(["-map", "0:v:0", "-frames:v", "1", "-vf", &filter, "-f", "rawvideo", "-"]).stdin(Stdio::null()).output().map_err(missing)?;
    picture(&mut &out.stdout[..], w, h).ok_or_else(|| format!("{} is not a picture that FFmpeg can read.", p.file_name().unwrap_or_default().to_string_lossy()))
}

/// How different two pictures are, from 0 to 255, and how their light is spread.
struct Scene {
    small: Vec<u8>,
    last: f32,
}

impl Scene {
    fn cut(&mut self, p: &Picture, w: usize) -> bool {
        let y = &p.planes[0];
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
pub fn expect(src: &Path, wish: Wish, stop: &AtomicBool, known: Option<[f64; 2]>) -> Result<(f64, [f64; 2])> {
    let a = probe(src)?;
    let (Aim::Quality(q) | Aim::Exact(q)) = wish.aim else { return Err("The size is already chosen.".into()) };
    let m = match known { Some(m) => m, None => sample(src, &a, fit(&a, wish.height.unwrap_or(2160)), 0, stop, &|_| {})? };
    let picture = (m[0] + m[1] * q as f64).exp() * if wish.effort == 0 { 1.0 } else { 0.93 } * a.seconds * a.rate.0 as f64 / a.rate.1 as f64;
    let sound = match wish.sound {
        _ if !a.sound => 0.0,
        Sound::Lossless => 0.0,
        Sound::Opus(r) => r as f64,
        Sound::Chosen => a.sound_kbps.unwrap_or(128.0).clamp(48.0, 128.0),
    };
    Ok((ceiling(&a, wish.aim).map_or(picture, |c| picture.min(c)) + sound * 125.0 * a.seconds, m))
}

/// Packs the sound into a file of its own, and says what it became.
/// A file, not a pipe: FLAC and MP3 write their length at the start when they finish, and players need it for skipping.
fn pack_sound(src: &Path, a: &About, wish: Wish, song: bool, side: &Path, stop: &AtomicBool, tell: &(dyn Fn(Progress) + Sync)) -> Result<String> {
    tell(Progress { stage: "Packing the sound", ..Default::default() });
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-y", "-progress", "pipe:1", "-i"]).arg(src).args(["-map", "0:a:0", "-vn", "-map_metadata", "-1"]);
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
                (_, Aim::Size(b)) => (b as f64 * 8.0 / a.seconds / 1000.0 * 0.12).clamp(48.0, 128.0) as u32,
                // Nothing is gained by giving sound more than it had.
                _ => a.sound_kbps.map_or(128, |k| (k as u32).clamp(48, 128)),
            };
            c.args(["-ac", "2", "-af", "aresample=async=1:first_pts=0", "-ar", "48000", "-c:a", "libopus", "-b:a", &format!("{rate}k"), "-f", "ogg"]);
            format!("Opus, {rate} kbps")
        }
    };
    let mut c = Reading(c.arg(side).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(missing)?);
    for l in BufReader::new(c.0.stdout.take().unwrap()).lines().map_while(std::io::Result::ok) {
        if stop.load(Ordering::Relaxed) { return Err("Stopped.".into()) }
        if let Some(t) = l.strip_prefix("out_time_us=").and_then(|t| t.parse::<f64>().ok()) {
            tell(Progress { stage: "Packing the sound", done: (t / 1e6 / a.seconds).clamp(0.0, 1.0) as f32, ..Default::default() });
        }
    }
    // Sound cut short by a damaged file or a full disk must not pass for the whole of it.
    if c.0.wait().is_ok_and(|s| s.success()) { Ok(words) } else { Err("The sound could not be packed. The file may be damaged, or the disk full.".into()) }
}

/// The longest group: about five seconds, or less for big pictures, so memory and skipping stay reasonable.
fn longest(w: usize, h: usize, song: bool) -> usize {
    // Still pictures unpack quickly, so a song can have longer groups, and fewer whole pictures to store.
    match w * h { 0..=1_300_000 => 129, ..=4_500_000 => if song { 129 } else { 65 }, _ => if song { 65 } else { 33 } }
}

fn workers(w: usize, h: usize, song: bool) -> usize {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    // Pictures being worked on may use up to a third of the memory.
    let group = w * h * 3 / 2 * longest(w, h, song) + (w + 192) * (h + 192) * 40;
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
    let pics: Vec<Picture> = std::iter::from_fn(|| picture(&mut r, cw, ch)).collect();
    if pics.is_empty() {
        return Err("FFmpeg could not read any pictures from that video.".into());
    }
    let t = std::time::Instant::now();
    encode_group(&pics, cw, ch, Settings { qp, effort }, &AtomicBool::new(false));
    let one = pics.len() as f64 * (cw * ch) as f64 / t.elapsed().as_secs_f64() / (w * h) as f64;
    // Cores share memory and heat, so many together do less than their sum.
    Ok(one * (workers(w, h, false) as f64).powf(0.85))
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
    for part in todo.chunks(workers(size.0, size.1, false).min(4)) {
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped.".into());
        }
        let got: Vec<(usize, [f64; 2])> = std::thread::scope(|s| {
            let hands: Vec<_> = part.iter().map(|&i| s.spawn(move || {
                let from = a.seconds * (i as f64 + 0.5) / n as f64 - len as f64 / fps / 2.0;
                let (_c, mut r) = read(src, a, size, from.max(0.0), Some(len)).ok()?;
                let pics: Vec<Picture> = std::iter::from_fn(|| picture(&mut r, size.0, size.1)).collect();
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
    let mut a = probe(from.path())?;
    let mut slides = None;
    match from {
        Source::Video(_) if !a.video => return Err("That file has sound but no video. Make a music video from it instead.".into()),
        Source::Video(_) => {}
        Source::Song { pictures, fade, size, .. } => {
            if !a.sound {
                return Err("There is no sound in that file.".into());
            }
            if pictures.is_empty() {
                return Err("Add at least one picture.".into());
            }
            (a.w, a.h, a.rate, a.hdr, a.interlaced) = (size.0, size.1, if pictures.len() == 1 { (2, 1) } else if *fade { (24, 1) } else { (12, 1) }, false, false);
            let times = timetable(&pictures.iter().map(|p| p.1).collect::<Vec<_>>(), a.seconds);
            let mut all = Vec::new();
            for (i, (p, at)) in pictures.iter().zip(times).enumerate() {
                if at >= a.seconds { break }
                if stop.load(Ordering::Relaxed) { return Err("Stopped.".into()) }
                tell(Progress { stage: "Reading the pictures", done: i as f32 / pictures.len() as f32, w: size.0, h: size.1, ..Default::default() });
                all.push((slide(&p.0, *size)?, at));
            }
            slides = Some((all, *fade));
        }
    }
    let part = out.with_extension("vav.part");
    let r = work(from, &a, &part, wish, slides, stop, tell).and_then(|m| {
        tell(Progress { stage: "Adding the details", done: 0.999, w: m.w, h: m.h, bytes: m.bytes, ..Default::default() });
        let (mut json, cover) = gather(from, &a, given);
        json["sound"] = json!(m.sound);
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

fn work(from: &Source, a: &About, part: &Path, wish: Wish, slides: Option<(Vec<(Picture, f64)>, bool)>, stop: &AtomicBool, tell: &(dyn Fn(Progress) + Sync)) -> Result<Made> {
    let fail = |e: std::io::Error| if e.kind() == std::io::ErrorKind::StorageFull { "The disk is full.".to_string() } else { format!("The film could not be written: {e}") };
    let src = from.path();
    let song = slides.is_some();
    let mut f = std::fs::File::create(part).map_err(fail)?;
    f.write_all(&[0; file::HEAD]).map_err(fail)?;
    let fps = a.rate.0 as f64 / a.rate.1 as f64;
    let expected = (a.seconds * fps).max(1.0);

    // Sound first, because its size is needed to share out the rest.
    let (mut sound, mut words) = (0, String::new());
    if a.sound {
        let side = part.with_extension("sound.vav.part");
        let r = pack_sound(src, a, wish, song, &side, stop, tell).and_then(|w| {
            words = w;
            sound = std::io::copy(&mut std::fs::File::open(&side).map_err(fail)?, &mut f).map_err(fail)?;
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
    let most = longest(w, h, song);
    let hands = workers(w, h, song);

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
            let mut r = match slides {
                Some((all, fade)) => Pictures::Slides { all, fade, fps, at: 0, end: expected.ceil() as u32 },
                None => { let (c, r) = read(src, a, size, 0.0, None)?; Pictures::Video(c, r) }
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
                    let Some(p) = held.take().or_else(|| r.next(w, h)) else { open = false; break };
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
    let info = file::Info { w: w as u16, h: h as u16, rate: a.rate, pictures, index_at: at, sound_at: if sound > 0 { file::HEAD as u64 } else { 0 }, sound_size: sound, ..Default::default() };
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
    if a.hdr && note.is_none() {
        note = Some(if can_tone() { "The original is HDR. It was changed to ordinary colour." } else { "The original is HDR, which .vav does not keep yet. Colours may look pale." }.into());
    }
    Ok(Made { bytes, w, h, note, sound: words })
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
    const JPEG: [&str; 8] = ["-frames:v", "1", "-vf", "scale='min(1000,iw)':-2", "-q:v", "4", "-f", "mjpeg"];
    let cover = match from {
        Source::Song { pictures, .. } => run(&[], &pictures[0].0, &JPEG),
        Source::Video(p) => run(&["-ss", &format!("{:.2}", a.seconds * 0.12)], p, &[&["-map", "0:V:0"], &JPEG[..]].concat()),
    };
    (d, cover)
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
    write!(out, "YUV4MPEG2 W{w} H{h} F{}:{} Ip A1:1 C420mpeg2\n", m.info.rate.0, m.info.rate.1).map_err(end)?;
    let mut d = vav::decoder::Decoder::new(w, h);
    let mut px = vec![0; w * h * 3 / 2];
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
                f.show(w, h, &mut px);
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
    fn pictures_fade() {
        let p = |v| Picture { planes: [vec![v; 4], vec![v], vec![v]] };
        let mut s = Pictures::Slides { all: vec![(p(0), 0.0), (p(200), 1.0)], fade: true, fps: 4.0, at: 0, end: 10 };
        let seen: Vec<u8> = std::iter::from_fn(|| s.next(2, 2)).map(|p| p.planes[0][0]).collect();
        assert_eq!(seen, [0, 0, 0, 0, 0, 50, 100, 150, 200, 200]);
    }
}
