mod builder;
mod film;
mod library;
mod login;
mod server;
use film::*;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

const HELP: &str = "Vundu_AAV: makes .vav films, and plays them in your browser.

  vundu-aav                          open the page (http://localhost:8570)
  vundu-aav encode IN [OUT.vav]      make a film
      --quality best|good|small|tiny never bigger than the original. Good is the usual choice.
                                     Or 0 to 63, where 0 is nearly perfect, whatever size that needs
      --size 900M                    or make it fit a size: K, M or G
      --height 720                   the tallest picture wanted. Left out, it is chosen for you
      --effort 0|1|2|3               quick, normal, thorough or slowest
  vundu-aav music SONG PICTURE... [--height 1080] [--fade no] [--quality good]
                                     make a music video from a song and pictures
      --sound 256|320|lossless       for films and songs. Any number from 48 to 450 kbps works too.
                                     Left out, films get 128 and songs 256
      --tracks 1,2                   which sound tracks of a film to keep. Left out, only the first
      --no-hdr                       change an HDR film to ordinary colour
  vundu-aav decode IN.vav OUT.y4m    turn it back into plain pictures. Use - for OUT to pipe it
  vundu-aav info IN.vav              what is inside
  vundu-aav --port 8571              use another port
      --data FOLDER                  where the library is kept (Vundu_AAV in your home folder)
      --videos FOLDER                a folder to choose files from (Videos in your home folder)
      --public                       let other computers open the page. Everyone has to sign in
      --address https://...          where the page is opened, if a web server in front hides it
  vundu-aav reset-login [--data FOLDER]
                                     forget the password and passkeys, to set new ones
";

pub fn quality(s: &str) -> Result<Aim> {
    Ok(match s {
        "best" => Aim::Quality(31.0),
        "good" => Aim::Quality(37.0),
        "small" => Aim::Quality(42.0),
        "tiny" => Aim::Quality(47.0),
        n => n.parse().ok().filter(|q| (0.0..=63.0).contains(q)).map(Aim::Exact).ok_or("Quality is best, good, small, tiny, or a number from 0 to 63.")?,
    })
}

pub fn sound(s: &str) -> Result<Sound> {
    Ok(match s {
        "" => Sound::Chosen,
        "lossless" => Sound::Lossless,
        n => Sound::Opus(n.parse().ok().filter(|k| (48..=450).contains(k)).ok_or("Sound is lossless, or a number of kbps from 48 to 450, such as 256.")?),
    })
}

pub fn size(s: &str) -> Result<u64> {
    let t = s.trim().to_ascii_uppercase();
    let t = t.trim_end_matches('B');
    let (n, k) = match t.chars().last() { Some('K') => (&t[..t.len() - 1], 1e3), Some('M') => (&t[..t.len() - 1], 1e6), Some('G') => (&t[..t.len() - 1], 1e9), _ => (t, 1.0) };
    n.trim().parse::<f64>().ok().map(|n| (n * k) as u64).filter(|&n| n >= 1000).ok_or_else(|| format!("\"{s}\" is not a size. Try 900M or 1G."))
}

fn main() {
    if let Err(e) = run() {
        if e.contains("Broken pipe") {
            return;
        }
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut words = Vec::new();
    let mut opts = std::collections::HashMap::new();
    let mut a = std::env::args().skip(1);
    while let Some(w) = a.next() {
        match w.strip_prefix("--") {
            Some("help") => { print!("{HELP}"); return Ok(()) }
            Some("version") => { println!("Vundu_AAV {}", env!("CARGO_PKG_VERSION")); return Ok(()) }
            Some("no-hdr") => { opts.insert("no-hdr".into(), String::new()); }
            Some("public") => { opts.insert("public".into(), String::new()); }
            Some(k @ ("quality" | "size" | "height" | "effort" | "port" | "fade" | "sound" | "tracks" | "data" | "videos" | "address")) => { opts.insert(k.to_string(), a.next().ok_or(format!("--{k} needs a value."))?); }
            Some(k) => return Err(format!("There is no --{k}. See --help.")),
            None => words.push(w),
        }
    }
    let words: Vec<&str> = words.iter().map(|w| w.as_str()).collect();
    // Docker says these with VAV_DATA, VAV_VIDEOS, VAV_PUBLIC and VAV_ADDRESS.
    let set = |k: &str| opts.get(k).cloned().or_else(|| std::env::var(format!("VAV_{}", k.to_uppercase())).ok().filter(|v| !v.is_empty()));
    let folder = |k: &str, or: &str| set(k).map_or_else(|| library::home().join(or), PathBuf::from);
    let sound = sound(opts.get("sound").map_or("", |s| s))?;
    match words[..] {
        [] => server::run(server::Options {
            port: opts.get("port").map_or(Ok(8570), |p| p.parse().map_err(|_| "The port is a number, such as 8571."))?,
            public: opts.contains_key("public") || set("public").is_some(),
            folder: folder("data", "Vundu_AAV"),
            videos: folder("videos", "Videos"),
            address: set("address"),
        }),
        ["reset-login"] => match std::fs::remove_file(folder("data", "Vundu_AAV").join("account.json")) {
            Ok(()) => { println!("Done. Restart Vundu_AAV: it will show a new setup code."); Ok(()) }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("There is no password to forget in that folder.".into()),
            Err(e) => Err(format!("The password could not be removed: {e}")),
        },
        ["encode", src, ref rest @ ..] if rest.len() < 2 => {
            let src = PathBuf::from(src);
            let out = rest.first().map(PathBuf::from).unwrap_or_else(|| free_name(src.parent().unwrap_or(".".as_ref()), &src.file_stem().unwrap_or_default().to_string_lossy()));
            if out.exists() {
                return Err(format!("{} is already there. Choose another name.", out.display()));
            }
            let aim = match (opts.get("size"), opts.get("quality")) {
                (Some(_), Some(_)) => return Err("Choose --size or --quality, not both.".into()),
                (Some(s), _) => Aim::Size(size(s)?),
                (_, q) => quality(q.map_or("good", |q| q))?,
            };
            let height = opts.get("height").map(|h| h.parse().map_err(|_| "The height is a number, such as 720.")).transpose()?;
            let effort = opts.get("effort").map_or(Ok(1), |e| e.parse().ok().filter(|e| *e < 4).ok_or("Effort is 0, 1, 2 or 3."))?;
            lower_priority();
            let tracks = opts.get("tracks").map_or(Ok(vec![]), |t| t.split(',').map(|n| n.trim().parse::<usize>().ok().filter(|n| *n > 0).map(|n| n - 1).ok_or("Tracks are numbers with commas, such as 1,3.")).collect())?;
            make(&Source::Video(src, tracks), &out, Wish { sound, aim, height, effort, plain: opts.contains_key("no-hdr") })
        }
        ["music", song, ref pictures @ ..] if !pictures.is_empty() => {
            let song = PathBuf::from(song);
            let tall: usize = opts.get("height").map_or(Ok(1080), |h| h.parse().ok().filter(|h| (360..=2160).contains(h)).ok_or("The height is a number from 360 to 2160."))? / 2 * 2;
            let out = free_name(song.parent().unwrap_or(".".as_ref()), &song.file_stem().unwrap_or_default().to_string_lossy());
            let turn = if opts.get("fade").is_some_and(|f| f == "no") { Turn::Cut } else { Turn::Fade };
            let from = Source::Song { sound: song, shots: pictures.iter().map(|p| Shot { path: p.into(), seconds: 0.0, start: 0.0, fill: false, zoom: 0, turn, turn_long: 1.0 }).collect(), again: false, others: vec![], size: (tall * 16 / 9 / 2 * 2, tall) };
            lower_priority();
            make(&from, &out, Wish { sound, aim: quality(opts.get("quality").map_or("good", |q| q))?, height: None, effort: 0, plain: false })
        }
        ["decode", src, out] => {
            if out == "-" {
                return film::decode(src.as_ref(), &mut std::io::BufWriter::new(std::io::stdout().lock())).map(|_| ());
            }
            let f = std::fs::File::create_new(out).map_err(|e| format!("{out} could not be made: {e}"))?;
            let n = film::decode(src.as_ref(), &mut std::io::BufWriter::new(f))?;
            println!("{n} pictures");
            Ok(())
        }
        ["info", src] => {
            let m = film::open(src.as_ref())?;
            let i = m.info;
            let fps = i.rate.0 as f64 / i.rate.1 as f64;
            let secs = i.pictures as f64 / fps;
            println!("{}x{}, {fps:.3} pictures a second, {:.1} seconds, {} groups\nSound: {}", i.w, i.h, secs, m.groups.len(), if i.sound_size > 0 { format!("{:.0} kbps", i.sound_size as f64 * 8.0 / secs / 1000.0) } else { "none".into() });
            let (d, cover) = film::details(src.as_ref())?;
            for (k, v) in d.as_object().into_iter().flatten() {
                match v {
                    serde_json::Value::String(t) if !t.is_empty() => println!("{k}: {t}"),
                    serde_json::Value::Array(l) if !l.is_empty() => println!("{k}: {}", l.len()),
                    _ => {}
                }
            }
            if !cover.is_empty() { println!("cover: {} KB", cover.len() / 1024) }
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

fn make(from: &Source, out: &std::path::Path, wish: Wish) -> Result<()> {
    let m = encode(from, out, wish, &serde_json::json!({}), &AtomicBool::new(false), &|p| {
        eprint!("\r\x1b[K{}: {:.0}%  {}", p.stage, p.done * 100.0, if p.speed > 0.0 { format!("{:.1} pictures a second", p.speed) } else { String::new() });
    }).inspect_err(|_| eprintln!())?;
    eprintln!("\r\x1b[K{}: {}x{}, {:.1} MB", out.display(), m.w, m.h, m.bytes as f64 / 1e6);
    if let Some(n) = m.note { eprintln!("{n}") }
    Ok(())
}

/// Keeps the computer pleasant to use while a film is being made.
pub fn lower_priority() {
    if cfg!(unix) {
        let _ = std::process::Command::new("renice").args(["-n", "10", "-p", &std::process::id().to_string()]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    }
}
