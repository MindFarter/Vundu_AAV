//! Stores raw 4:2:0 pictures and checks the decoder gives back the same. trial in.yuv w h qp effort [group] > out.yuv
use std::io::{Read, Write};
use vav::{decoder::*, encoder::*};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h): (usize, usize) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let set = Settings { qp: a[4].parse().unwrap(), effort: a[5].parse().unwrap() };
    let group: usize = a.get(6).map_or(240, |g| g.parse().unwrap());
    let mut raw = Vec::new();
    std::fs::File::open(&a[1]).unwrap().read_to_end(&mut raw).unwrap();
    let (y, c) = (w * h, w * h / 4);
    let pics: Vec<Picture> = raw.chunks_exact(y + 2 * c).map(|f| Picture { planes: [f[..y].to_vec(), f[y..y + c].to_vec(), f[y + c..].to_vec()], deep: false }).collect();
    let t = std::time::Instant::now();
    let mut bytes = 0;
    let mut by = [0usize; 8];
    let mut dec = 0.0;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let groups: Vec<&[Picture]> = pics.chunks(group).collect();
    let coded = std::sync::Mutex::new(vec![None; groups.len()]);
    let at = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| loop {
                let i = at.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= groups.len() { break }
                let c: Vec<(u8, Vec<u8>)> = encode_group(groups[i], w, h, set, &Default::default()).into_iter().map(|c| (c.level, c.data)).collect();
                coded.lock().unwrap()[i] = Some(c);
            });
        }
    });
    let enc = t.elapsed().as_secs_f64();
    let mut d = Decoder::new(w, h);
    let quiet = std::env::var("QUIET").is_ok();
    let (mut shown, mut fault) = (0, 0.0);
    for g in coded.into_inner().unwrap() {
        d.reset();
        for (l, data) in g.unwrap() {
            bytes += data.len();
            by[l as usize] += data.len();
            let t = std::time::Instant::now();
            d.decode(&data).unwrap();
            dec += t.elapsed().as_secs_f64();
            while let Some(f) = d.next() {
                let mut e = 0f64;
                for y in 0..h {
                    e += p_row(&f, y, w).iter().zip(&pics[shown].planes[0][y * w..]).map(|(&a, &b)| { let d = a as i32 - b as i32 * 4; (d * d) as u64 }).sum::<u64>() as f64;
                }
                fault += 10.0 * (1020.0 * 1020.0 * (w * h) as f64 / e.max(1.0)).log10();
                shown += 1;
                if quiet { continue }
                for (c, p) in f.planes.iter().enumerate() {
                    let sh = (c > 0) as usize;
                    for y in 0..h >> sh {
                        for &v in p.row(0, y, w >> sh) { out.write_all(&v.to_le_bytes()).unwrap() }
                    }
                }
            }
        }
    }
    if let Ok(p) = std::env::var("LEARN") {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap();
        for l in d.learned() {
            writeln!(f, "{}", l.iter().map(|c| c.settled().map_or(-1, |v| v as i32).to_string()).collect::<Vec<_>>().join(" ")).unwrap();
        }
    }
    eprintln!("psnr {:.3} bytes {bytes} levels {by:?} encode {:.1} fps decode {:.0} fps", fault / shown as f64, pics.len() as f64 / enc, pics.len() as f64 / dec);
}
fn p_row(f: &vav::frame::Frame, y: usize, w: usize) -> &[u16] { f.planes[0].row(0, y, w) }
