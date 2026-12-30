//! Chooses how to store each block: tries several ways and keeps the best picture for the fewest bits.
use crate::block::*;
use crate::decoder::*;
use crate::entropy::*;
use crate::filter;
use crate::frame::*;
use crate::syntax::*;
use crate::tables::*;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A picture to store: 4:2:0, exactly w x h, with w and h even.
#[derive(Clone)]
pub struct Picture {
    pub planes: [Vec<u8>; 3],
    /// Pixels have 10 bits, two bytes each with the lower one first. Otherwise 8 bits.
    pub deep: bool,
}

impl Picture {
    /// Row y of plane c, as 10-bit pixels.
    fn row(&self, c: usize, y: usize, w: usize, out: &mut [u16]) {
        if self.deep {
            for (o, s) in out[..w].iter_mut().zip(self.planes[c][y * w * 2..].as_chunks::<2>().0) {
                *o = u16::from_le_bytes(*s).min(1023);
            }
        } else {
            for (o, &s) in out[..w].iter_mut().zip(&self.planes[c][y * w..]) {
                *o = (s as u16) << 2;
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// 0 is nearly perfect, 63 is very rough.
    pub qp: f32,
    /// 0 quick, 1 normal, 2 thorough, 3 slowest.
    pub effort: u8,
}

/// Pictures between two anchors. The ones inside are made from both sides.
const SPAN: usize = 16;

struct Source {
    planes: [Plane; 3],
    small: Small,
}

/// A quarter-size copy, for finding big movements quickly.
struct Small {
    w: usize,
    h: usize,
    px: Vec<u16>,
}

fn source(p: &Picture, w: usize, h: usize) -> Source {
    let (cw, ch) = (padded(w), padded(h));
    let planes = std::array::from_fn(|c| {
        let sh = (c > 0) as usize;
        let mut q = Plane::new(cw >> sh, ch >> sh);
        let (sw, shh) = (w >> sh, h >> sh);
        for y in 0..q.h {
            let row = q.row_mut(0, y, cw >> sh);
            p.row(c, y.min(shh - 1), sw, row);
            let last = row[sw - 1];
            row[sw..].fill(last);
        }
        q
    });
    let l = &planes[0];
    let (sw, sh) = (cw / 4, ch / 4);
    let mut px = vec![0; sw * sh];
    for y in 0..sh {
        for x in 0..sw {
            let s: u32 = (0..4).map(|j| l.row(x * 4, y * 4 + j, 4).iter().map(|&v| v as u32).sum::<u32>()).sum();
            px[y * sw + x] = (s / 16) as u16;
        }
    }
    Source { planes, small: Small { w: sw, h: sh, px } }
}

pub struct Coded {
    pub data: Vec<u8>,
    pub level: u8,
    #[cfg(test)]
    pub made: Vec<u16>,
    #[cfg(test)]
    pub time: usize,
}

struct Stored {
    time: usize,
    anchor: bool,
    small: Rc<Source>,
    frame: Rc<Frame>,
}

/// Stores one group of pictures. Once `stop` is true it gives up early, and what it returns must be thrown away. The first can be shown without any other, so skipping can start there.
pub fn encode_group(pics: &[Picture], w: usize, h: usize, set: Settings, stop: &AtomicBool) -> Vec<Coded> {
    let mut g = Group { w, h, set, slots: Default::default(), chances: fresh_chances(), polish: Default::default(), out: Vec::new(), stop };
    if pics.is_empty() {
        return g.out;
    }
    g.picture(&pics[0], 0, 0, true, &[]);
    let mut last = 0;
    while last + 1 < pics.len() && !stop.load(Ordering::Relaxed) {
        let next = (last + SPAN).min(pics.len() - 1);
        for s in g.slots.iter_mut() {
            if s.as_ref().is_some_and(|s| !s.anchor || s.time + SPAN < last) {
                *s = None;
            }
        }
        g.picture(&pics[next], next, 1, true, &[last]);
        g.between(pics, last, next, 2);
        last = next;
    }
    g.out
}

struct Group<'a> {
    stop: &'a AtomicBool,
    w: usize,
    h: usize,
    set: Settings,
    slots: [Option<Stored>; SLOTS],
    chances: Vec<Vec<Chance>>,
    polish: [filter::Polish; LEVELS],
    out: Vec<Coded>,
}

impl Group<'_> {
    fn between(&mut self, pics: &[Picture], a: usize, b: usize, level: u8) {
        if b - a < 2 || self.stop.load(Ordering::Relaxed) {
            return;
        }
        let m = (a + b) / 2;
        self.picture(&pics[m], m, level, b - a > 2, &[a, b]);
        self.between(pics, a, m, level + 1);
        self.between(pics, m, b, level + 1);
    }

    fn picture(&mut self, p: &Picture, time: usize, level: u8, keep: bool, near: &[usize]) {
        let src = Rc::new(source(p, self.w, self.h));
        // The nearest on each side first, then the next nearest.
        let mut refs: Vec<usize> = Vec::new();
        for &t in near {
            refs.extend(self.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.time == t)));
        }
        let mut rest: Vec<(usize, usize)> = self.slots.iter().enumerate().filter(|(i, _)| !refs.contains(i)).filter_map(|(i, s)| s.as_ref().map(|s| (s.time.abs_diff(time), i))).collect();
        rest.sort_unstable();
        let most = if level == 0 { 0 } else if self.set.effort < 2 { near.len() } else { 3 };
        refs.extend(rest.into_iter().map(|r| r.1));
        refs.truncate(most);
        let add = [-3.0, -1.0, 2.0, 4.0, 5.0, 6.0, 6.0, 6.0][level as usize];
        let qp = (self.set.qp + add).round().clamp(0.0, 63.0) as u8;
        let slot = if keep { self.room(near.first().copied().unwrap_or(0)) } else { 255 };
        let head = Header { key: level == 0, formulas: true, level, qp, time: time as u16, keep: slot, refs: refs.iter().map(|&r| r as u8).collect() };
        let stored: Vec<&Stored> = refs.iter().map(|&r| self.slots[r].as_ref().unwrap()).collect();
        let work = Work::new(padded(self.w), padded(self.h), time as i32, stored.iter().map(|s| s.frame.clone()).collect());
        let small: Vec<Rc<Source>> = stored.iter().map(|s| s.small.clone()).collect();
        let step = STEP[qp as usize] as f64 / 16.0;
        let lambda = 0.125 * [0.85, 0.95, 1.05, 1.15, 1.25, 1.35, 1.35, 1.35][level as usize] * step * step;
        let calm = calmness(&src, level);
        let mut e = Picker { w: work, src: &src, small, chances: self.chances[level as usize].clone(), qp, lambda, effort: self.set.effort, seen: [[None; 4]; 4], big: Vec::new(), usual: [(0.0, 0.0); 4], least: if self.set.effort == 0 && level > 0 && self.w.min(self.h) >= 720 { 16 } else { 8 } };
        let mut writer = Writer::new(&mut self.chances[level as usize]);
        let mut last_qp = qp as i32;
        let (cw, ch) = (e.w.dw * 4, e.w.dh * 4);
        let mut i = 0;
        for y in (0..ch).step_by(BIG) {
            for x in (0..cw).step_by(BIG) {
                let q = (qp as i32 + calm.get(i).copied().unwrap_or(0)).clamp(0, 63);
                i += 1;
                e.set_qp(q as u8, lambda * ((STEP[q as usize] as f64 / STEP[qp as usize] as f64).powi(2)));
                write_qp(&mut writer, q - last_qp);
                last_qp = q;
                e.chances.copy_from_slice(writer.chances);
                e.find_big(x, y);
                let (node, _) = e.tree(x, y, BIG, f64::MAX, [None; 4]);
                e.w.mark(x, y, BIG, false);
                if let Some(n) = node {
                    e.write(&mut writer, &n, x, y, BIG);
                }
            }
        }
        let mut f = e.w.f;
        filter::smooth(&mut f);
        fit(&mut f, &src.planes[0], &mut writer, &mut self.polish[level as usize], lambda, qp as usize, self.set.effort);
        let body = writer.finish();
        if keep {
            f.planes.iter_mut().for_each(Plane::pad);
        }
        let mut data = head.write();
        data.extend(body);
        self.out.push(Coded {
            data,
            level,
            #[cfg(test)]
            made: tests::pixels(&f),
            #[cfg(test)]
            time,
        });
        if keep {
            self.slots[slot as usize] = Some(Stored { time, anchor: level < 2, small: src, frame: Rc::new(f) });
        }
    }

    /// A slot to keep a picture in: an empty one, or one that no later picture is close to.
    fn room(&self, from: usize) -> u8 {
        if let Some(i) = self.slots.iter().position(|s| s.is_none()) {
            return i as u8;
        }
        (0..SLOTS).filter(|&i| self.slots[i].as_ref().unwrap().time < from).min_by_key(|&i| self.slots[i].as_ref().unwrap().time).unwrap_or(0) as u8
    }
}

/// How much finer (below 0) or rougher each big block should be. Eyes notice faults most in smooth and dark parts.
fn calmness(s: &Source, level: u8) -> Vec<i32> {
    if level > 1 {
        return Vec::new();
    }
    let p = &s.planes[0];
    let mut v = Vec::new();
    for y in (0..p.h).step_by(BIG) {
        for x in (0..p.w).step_by(BIG) {
            let (mut busy, mut light, mut n) = (0.0, 0.0, 0.0);
            for j in (y..(y + BIG).min(p.h)).step_by(8) {
                for i in (x..(x + BIG).min(p.w)).step_by(8) {
                    let (mut a, mut b) = (0u64, 0u64);
                    for k in 0..8 {
                        for &q in p.row(i, j + k, 8) {
                            a += q as u64;
                            b += q as u64 * q as u64;
                        }
                    }
                    busy += ((b as f64 - (a * a) as f64 / 64.0) / 64.0 + 16.0).log2();
                    light += a as f64 / 64.0;
                    n += 1.0;
                }
            }
            v.push((busy / n, light / n));
        }
    }
    let mean = v.iter().map(|a| a.0).sum::<f64>() / v.len() as f64;
    v.iter().map(|&(busy, light)| (((busy - mean) * 0.55).clamp(-4.0, 3.0) - 2.5 * (1.0 - light / 260.0).max(0.0)).round() as i32).collect()
}

enum Node {
    Leaf(Box<Block>),
    Split(Vec<Option<Node>>),
}

struct Saved {
    planes: [Vec<u16>; 3],
    parts: Vec<Part>,
}

struct Picker<'a> {
    w: Work,
    src: &'a Source,
    small: Vec<Rc<Source>>,
    chances: Vec<Chance>,
    qp: u8,
    lambda: f64,
    effort: u8,
    /// Big movements found for this 64x64 block and its quarters, for each earlier picture.
    seen: [[Option<Mv>; 4]; 4],
    big: Vec<Mv>,
    /// What whole blocks of each size have cost so far in this picture, and how many there were.
    usual: [(f64, f64); 4],
    /// The smallest block tried. In big pictures the smallest ones cover too little to be worth the time on Quick.
    least: usize,
}

fn sad(a: &[u16], p: &Plane, o: usize, n: usize, limit: u32) -> u32 {
    let mut t = 0u32;
    for (j, row) in a.chunks_exact(n).enumerate() {
        let b = &p.px[o + j * p.stride..][..n];
        t += row.iter().zip(b).map(|(&a, &b)| (a as i32 - b as i32).unsigned_abs()).sum::<u32>();
        if t >= limit {
            return u32::MAX;
        }
    }
    t
}

/// Numbers smaller than this share of a step are never worth storing.
const LEAST: f32 = 0.55;

/// Two 8x8 squares side by side, so the computer can work on both at once.
type Rows = [[i16; 16]; 8];

#[inline(always)]
fn pairs<const H: usize>(d: &mut Rows) {
    for j in 0..8 {
        if j & H == 0 {
            let (a, b) = (d[j], d[j + H]);
            for i in 0..16 {
                d[j][i] = a[i].wrapping_add(b[i]);
                d[j + H][i] = a[i].wrapping_sub(b[i]);
            }
        }
    }
}

#[inline(always)]
fn turn(d: &Rows) -> Rows {
    // Three rounds of taking every other number turn both squares on their sides.
    let mut d = *d;
    for _ in 0..3 {
        let mut t = [[0i16; 16]; 8];
        for j in 0..4 {
            for i in 0..4 {
                t[2 * j][2 * i] = d[j][i];
                t[2 * j][2 * i + 1] = d[j + 4][i];
                t[2 * j][2 * i + 8] = d[j][i + 8];
                t[2 * j][2 * i + 9] = d[j + 4][i + 8];
                t[2 * j + 1][2 * i] = d[j][i + 4];
                t[2 * j + 1][2 * i + 1] = d[j + 4][i + 4];
                t[2 * j + 1][2 * i + 8] = d[j][i + 12];
                t[2 * j + 1][2 * i + 9] = d[j + 4][i + 12];
            }
        }
        d = t;
    }
    d
}

#[inline(always)]
fn weigh(mut d: Rows) -> [u32; 2] {
    pairs::<4>(&mut d);
    pairs::<2>(&mut d);
    pairs::<1>(&mut d);
    let mut d = turn(&d);
    pairs::<4>(&mut d);
    pairs::<2>(&mut d);
    // The last pairing: |a + b| + |a - b| is twice the larger of the two.
    let mut m = [0u16; 16];
    for j in [0, 2, 4, 6] {
        for i in 0..16 {
            m[i] += d[j][i].unsigned_abs().max(d[j + 1][i].unsigned_abs()).min(8191);
        }
    }
    let sum = |v: &[u16]| v.iter().map(|&v| v as u32).sum::<u32>();
    [sum(&m[..8]), sum(&m[8..])]
}

/// How hard the difference would be to store: adds up its patterns, 8x8 at a time. n is 8 or more.
/// Gives up as soon as the total reaches `limit`.
fn effort_of(a: &[u16], b: &[u16], n: usize, limit: u32) -> u32 {
    let mut total = 0;
    for (ra, rb) in a[..n * n].chunks_exact(n * 8).zip(b[..n * n].chunks_exact(n * 8)) {
        if n == 8 {
            let mut d: Rows = [[0; 16]; 8];
            for j in 0..8 {
                for i in 0..8 {
                    d[j][i] = ra[j * 8 + i] as i16 - rb[j * 8 + i] as i16;
                }
            }
            return (weigh(d)[0] + 1) >> 1;
        }
        for x in (0..n).step_by(16) {
            let mut d: Rows = [[0; 16]; 8];
            for j in 0..8 {
                let (p, q): (&[u16; 16], &[u16; 16]) = (ra[j * n + x..j * n + x + 16].try_into().unwrap(), rb[j * n + x..j * n + x + 16].try_into().unwrap());
                for i in 0..16 {
                    d[j][i] = p[i] as i16 - q[i] as i16;
                }
            }
            let t = weigh(d);
            total += ((t[0] + 1) >> 1) + ((t[1] + 1) >> 1);
        }
        if total >= limit {
            return u32::MAX;
        }
    }
    total
}

fn mv_bits(a: Mv, b: Mv) -> u32 {
    let f = |d: i32| if d == 0 { 1 } else { 2 * (32 - d.unsigned_abs().leading_zeros()) + 1 };
    f(a.x as i32 - b.x as i32) + f(a.y as i32 - b.y as i32)
}

fn sse(a: &[u16], p: &Plane, x: usize, y: usize, n: usize) -> f64 {
    let mut t = 0u64;
    for (j, row) in a.chunks_exact(n).enumerate() {
        t += row.iter().zip(p.row(x, y + j, n)).map(|(&a, &b)| { let d = a as i32 - b as i32; (d * d) as u32 }).sum::<u32>() as u64;
    }
    t as f64
}

/// The same patterns the player uses, scaled to keep energy the same, and turned on their side.
fn patterns(lg: usize) -> &'static [Vec<f32>; 2] {
    static T: std::sync::OnceLock<[[Vec<f32>; 2]; 4]> = std::sync::OnceLock::new();
    &T.get_or_init(|| {
        std::array::from_fn(|s| {
            let n = 4 << s;
            let m: Vec<f32> = tables().dct[s].iter().map(|&v| v as f32 / (64.0 * (n as f32).sqrt())).collect();
            let t = (0..n * n).map(|i| m[i % n * n + i / n]).collect();
            [m, t]
        })
    })[lg - 2]
}

/// `least` is the smallest number that matters. Rows that cannot reach it are left at nothing, which saves half their work.
fn forward(d: &[f32], n: usize, least: f32, out: &mut [f32]) {
    match n {
        4 => forward_n::<4>(d, least, out),
        8 => forward_n::<8>(d, least, out),
        16 => forward_n::<16>(d, least, out),
        _ => forward_n::<32>(d, least, out),
    }
}

#[inline(always)]
fn forward_n<const N: usize>(d: &[f32], least: f32, out: &mut [f32]) {
    let [m, t] = patterns(N.trailing_zeros() as usize);
    let d: &[[f32; N]] = as_rows(d);
    let (m, t): (&[[f32; N]], &[[f32; N]]) = (as_rows(m), as_rows(t));
    // The patterns are the same from both ends, or the opposite, so opposite rows are paired first.
    let mut half = [[[0f32; N]; 16]; 2];
    for y in 0..N / 2 {
        for i in 0..N {
            let (a, b) = (d[y][i], d[N - 1 - y][i]);
            half[0][y][i] = a + b;
            half[1][y][i] = a - b;
        }
    }
    for k in 0..N {
        let mut col = [0f32; N];
        for (row, &c) in half[k & 1][..N / 2].iter().zip(&m[k][..N / 2]) {
            for i in 0..N {
                col[i] += c * row[i];
            }
        }
        // No number in this row can be bigger than the size of all of it together.
        let mut sum = [0f32; 4];
        for v in col.as_chunks::<4>().0 {
            for i in 0..4 {
                sum[i] += v[i] * v[i];
            }
        }
        let mut row = [0f32; N];
        if sum.iter().sum::<f32>() >= least * least {
            for x in 0..N {
                for i in 0..N {
                    row[i] += col[x] * t[x][i];
                }
            }
        }
        out[k * N..k * N + N].copy_from_slice(&row);
    }
}

fn as_rows<const N: usize>(v: &[f32]) -> &[[f32; N]] {
    v.as_chunks::<N>().0
}

struct Best {
    block: Block,
    cost: f64,
    saved: Option<Saved>,
}

impl Picker<'_> {
    fn set_qp(&mut self, qp: u8, lambda: f64) {
        self.qp = qp;
        self.lambda = lambda;
    }

    /// Looks for big movements of the whole 64x64 block in quarter-size copies.
    fn find_big(&mut self, x: usize, y: usize) {
        self.seen = [[None; 4]; 4];
        let s = &self.src.small;
        let (bx, by) = (x / 4, y / 4);
        let (bw, bh) = (16.min(s.w - bx), 16.min(s.h - by));
        for (r, other) in self.small.iter().enumerate() {
            let o = &other.small;
            let cost = |mx: i32, my: i32, limit: u32| -> u32 {
                let (px, py) = (bx as i32 + mx, by as i32 + my);
                if px < 0 || py < 0 || px as usize + bw > o.w || py as usize + bh > o.h {
                    return u32::MAX;
                }
                let mut t = (mx.unsigned_abs() + my.unsigned_abs()) * 2;
                for j in 0..bh {
                    let a = &s.px[(by + j) * s.w + bx..][..bw];
                    let b = &o.px[(py as usize + j) * o.w + px as usize..][..bw];
                    t += a.iter().zip(b).map(|(&a, &b)| (a as i32 - b as i32).unsigned_abs()).sum::<u32>();
                    if t >= limit {
                        return u32::MAX;
                    }
                }
                t
            };
            let (mut at, mut best) = ((0, 0), cost(0, 0, u32::MAX));
            if let Some(b) = self.big.get(r) {
                let p = ((b.x / 16) as i32, (b.y / 16) as i32);
                let c = cost(p.0, p.1, best);
                if c < best { (at, best) = (p, c) }
            }
            let far = if self.effort < 2 { 12 } else { 24 };
            for my in (-far..=far).step_by(2) {
                for mx in (-far..=far).step_by(2) {
                    let c = cost(mx, my, best);
                    if c < best { (at, best) = ((mx, my), c) }
                }
            }
            for (mx, my) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)].map(|d| (at.0 + d.0, at.1 + d.1)) {
                let c = cost(mx, my, best);
                if c < best { (at, best) = ((mx, my), c) }
            }
            let v = Mv { x: (at.0 * 16) as i16, y: (at.1 * 16) as i16 };
            self.seen[r][0] = Some(v);
            if self.big.len() <= r {
                self.big.push(v);
            } else {
                self.big[r] = v;
            }
        }
    }

    fn save(&self, x: usize, y: usize, n: usize) -> Saved {
        let planes = std::array::from_fn(|c| {
            let sh = (c > 0) as usize;
            let mut v = Vec::with_capacity((n >> sh) * (n >> sh));
            for j in 0..n >> sh {
                v.extend_from_slice(self.w.f.planes[c].row(x >> sh, (y >> sh) + j, n >> sh));
            }
            v
        });
        let parts = (0..n / 8).flat_map(|j| self.w.f.parts[(y / 8 + j) * self.w.f.pw + x / 8..][..n / 8].iter().copied()).collect();
        Saved { planes, parts }
    }

    fn restore(&mut self, x: usize, y: usize, n: usize, s: &Saved) {
        for c in 0..3 {
            let sh = (c > 0) as usize;
            put(&mut self.w.f.planes[c], x >> sh, y >> sh, n >> sh, &s.planes[c]);
        }
        for j in 0..n / 8 {
            let o = (y / 8 + j) * self.w.f.pw + x / 8;
            self.w.f.parts[o..o + n / 8].copy_from_slice(&s.parts[j * (n / 8)..(j + 1) * (n / 8)]);
        }
        self.w.mark(x, y, n, true);
    }

    /// The best way to store this square, and what it costs. None if it could not beat `limit`.
    fn tree(&mut self, x: usize, y: usize, n: usize, limit: f64, hint: [Option<Mv>; 4]) -> (Option<Node>, f64) {
        let (pw, ph) = (self.w.dw * 4, self.w.dh * 4);
        if x >= pw || y >= ph {
            return (None, 0.0);
        }
        let lg = n.trailing_zeros();
        let fits = x + n <= pw && y + n <= ph;
        self.w.mark(x, y, n, false);
        let a = around(&self.w, x, y, lg);
        let split_cost = |e: &Self, yes: bool| {
            if n == 8 || !fits {
                return 0.0;
            }
            let mut c = Counter { chances: &e.chances, cost: 0 };
            write_split(&mut c, &a, lg, yes);
            c.cost as f64 / 256.0 * e.lambda
        };
        let mut best = None;
        let mut best_cost = limit;
        let mut hint = hint;
        if fits {
            let (b, stop) = self.leaf(x, y, n, &a, &mut hint);
            let cost = b.cost + split_cost(self, false);
            let good = cost < limit;
            // Already cheaper than most blocks of this size: smaller ones hardly ever win.
            let u = self.usual[lg as usize - 3];
            let stop = stop || (self.effort < 2 && !self.w.refs.is_empty() && u.1 >= 4.0 && cost < u.0 / u.1);
            if stop || n <= self.least {
                let s = b.saved.unwrap();
                self.restore(x, y, n, &s);
                return (good.then(|| Node::Leaf(Box::new(b.block))), cost);
            }
            if good {
                best_cost = cost;
            }
            best = Some((b, cost));
        }
        let m = n / 2;
        let mut total = split_cost(self, true);
        let mut kids = Vec::with_capacity(4);
        self.w.mark(x, y, n, false);
        for (dx, dy) in [(0, 0), (m, 0), (0, m), (m, m)] {
            let (k, c) = self.tree(x + dx, y + dy, m, best_cost - total, hint);
            total += c;
            if total >= best_cost {
                break;
            }
            kids.push(k);
        }
        if let Some((_, cost)) = best.as_ref().filter(|_| total >= best_cost) {
            let u = &mut self.usual[lg as usize - 3];
            *u = (u.0 + cost, u.1 + 1.0);
        }
        if total < best_cost && kids.len() == 4 {
            return (Some(Node::Split(kids)), total);
        }
        match best {
            Some((b, cost)) => {
                self.restore(x, y, n, &b.saved.unwrap());
                ((cost < limit).then(|| Node::Leaf(Box::new(b.block))), cost)
            }
            None => (None, f64::MAX),
        }
    }

    /// Tries the ways to store one block. Also says whether smaller blocks are not worth trying.
    fn leaf(&mut self, x: usize, y: usize, n: usize, a: &Around, hint: &mut [Option<Mv>; 4]) -> (Best, bool) {
        let mut src: [Vec<u16>; 3] = Default::default();
        for (c, s) in src.iter_mut().enumerate() {
            let sh = (c > 0) as usize;
            for j in 0..n >> sh {
                s.extend_from_slice(self.src.planes[c].row(x >> sh, (y >> sh) + j, n >> sh));
            }
        }
        let mut best = Best { block: Block::default(), cost: f64::MAX, saved: None };
        let likely = likely_modes(&self.w, x, y);
        let root = self.lambda.sqrt();
        let mut inter_cost = u32::MAX;
        let mut plain = false;
        if !self.w.refs.is_empty() {
            let list = merges(&self.w, x, y, n);
            let mut guess = vec![0u16; n * n];
            let mut order: Vec<(u32, usize)> = Vec::new();
            let mut low = u32::MAX;
            for (i, m) in list.iter().enumerate() {
                if list[..i].contains(m) {
                    continue;
                }
                inter(&self.w.refs, 0, x, y, n, m, &mut guess);
                order.push((effort_of(&src[0], &guess, n, low.saturating_add(low / 8)).saturating_add((root * (i as f64 + 1.0)) as u32), i));
                low = low.min(order[order.len() - 1].0);
            }
            order.sort_unstable();
            inter_cost = order[0].0;
            for (k, &(c, i)) in order.iter().take(self.effort.max(1) as usize).enumerate() {
                if k > 0 && c > order[0].0 + order[0].0 / 8 {
                    break;
                }
                let b = Block { merge: Some(i as u8), motion: list[i], ..Default::default() };
                let nothing = self.attempt(x, y, n, b, &src, a, &likely, &mut best, true);
                plain |= k == 0 && nothing;
            }
            if plain && best.block.skip && self.even(x, y, n, &src[0], &best) {
                return (best, true);
            }
            // Where the blocks around were cut into much smaller ones, this one nearly always is too.
            let around = [self.w.part(x as i32 - 1, y as i32), self.w.part(x as i32, y as i32 - 1)];
            if self.effort < 2 && n >= 32 && around.iter().all(|p| p.is_some_and(|p| p.size as u32 + 2 <= n.trailing_zeros())) {
                return (best, false);
            }
            let (m, near, mvd, cost) = self.search(x, y, n, &src[0], hint);
            if cost < inter_cost.saturating_add((root * 4.0) as u32) && !list[..].contains(&m) {
                inter_cost = inter_cost.min(cost);
                let b = Block { motion: m, near, mvd, ..Default::default() };
                self.attempt(x, y, n, b, &src, a, &likely, &mut best, false);
            }
        }
        if self.effort < 3 && best.cost < f64::MAX && best.block.ends.iter().flatten().all(|&e| e == 0) && self.even(x, y, n, &src[0], &best) {
            return (best, true);
        }
        // Guesses from nearby pixels.
        let key = self.w.refs.is_empty();
        if key || inter_cost as usize > n * n * 2 {
            let mut guess = vec![0u16; n * n];
            let mut order: Vec<(u32, u8)> = Vec::new();
            let m = n.min(32);
            let part: Vec<u16> = if n == 64 { (0..32).flat_map(|j| src[0][j * 64..j * 64 + 32].iter().copied()).collect() } else { Vec::new() };
            let of = if n == 64 { &part } else { &src[0] };
            let mut look = |e: &Self, mode: u8, order: &mut Vec<(u32, u8)>| {
                if order.iter().any(|o| o.1 == mode) {
                    return;
                }
                intra(&e.w, 0, x, y, m, mode as usize, &mut guess);
                let c = effort_of(of, &guess[..m * m], m, u32::MAX) * if n == 64 { 4 } else { 1 };
                order.push((c + (root * if likely.contains(&mode) { 2.0 } else { 6.0 }) as u32, mode));
            };
            // In moving pictures these rarely win, so fewer directions are tried at first.
            let few = self.effort < 2 && (!key || self.effort == 0);
            let (first, steps, wide): (&[u8], &[i32], usize) = if few { (&[0, 1, 2, 10, 18, 26, 34], &[4, 2, 1], 1) } else { (&[0, 1, 2, 6, 10, 14, 18, 22, 26, 30, 34], &[2, 1], 2) };
            for mode in likely.into_iter().chain(first.iter().copied()) {
                look(self, mode, &mut order);
            }
            for &d in steps {
                order.sort_unstable();
                for k in 0..wide {
                    let at = order[k].1 as i32;
                    if at >= 2 {
                        for q in [at - d, at + d] {
                            if (2..=34).contains(&q) {
                                look(self, q as u8, &mut order);
                            }
                        }
                    }
                }
            }
            order.sort_unstable();
            if key || order[0].0 < inter_cost.saturating_add(inter_cost / 4) {
                for &(_, mode) in order.iter().take(if !key { 1 } else { self.effort.max(1) as usize }) {
                    let b = Block { intra: true, mode, ..Default::default() };
                    self.attempt(x, y, n, b, &src, a, &likely, &mut best, false);
                }
            }
        }
        (best, false)
    }

    /// Is the fault spread evenly? If one corner is much worse, smaller blocks are worth a try.
    fn even(&self, x: usize, y: usize, n: usize, src: &[u16], best: &Best) -> bool {
        let _ = (x, y);
        let made = &best.saved.as_ref().unwrap().planes[0];
        let step = STEP[self.qp as usize] as u32;
        let limit = step * step / 256 * 64 / 5 + 128;
        for j in (0..n).step_by(8) {
            for i in (0..n).step_by(8) {
                let mut t = 0u32;
                for k in 0..8 {
                    let o = (j + k) * n + i;
                    t += src[o..o + 8].iter().zip(&made[o..o + 8]).map(|(&a, &b)| { let d = a as i32 - b as i32; (d * d) as u32 }).sum::<u32>();
                }
                if t > limit {
                    return false;
                }
            }
        }
        true
    }

    /// Stores and makes the block one way, and keeps it if it is the best so far. True if no detail was worth storing.
    #[allow(clippy::too_many_arguments)]
    fn attempt(&mut self, x: usize, y: usize, n: usize, mut b: Block, src: &[Vec<u16>; 3], a: &Around, likely: &[u8; 3], best: &mut Best, may_skip: bool) -> bool {
        let refs = self.w.refs.len();
        let mut nothing = false;
        if !b.intra {
            let mut guess: [Vec<u16>; 3] = Default::default();
            for c in 0..3 {
                let sh = (c > 0) as usize;
                let m = n >> sh;
                guess[c] = vec![0; m * m];
                inter(&self.w.refs, c, x >> sh, y >> sh, m, &b.motion, &mut guess[c]);
            }
            let bare = |e: &mut Self| {
                let mut d = 0.0;
                for c in 0..3 {
                    let sh = (c > 0) as usize;
                    put(&mut e.w.f.planes[c], x >> sh, y >> sh, n >> sh, &guess[c]);
                    d += sse(&src[c], &e.w.f.planes[c], x >> sh, y >> sh, n >> sh);
                }
                d
            };
            if may_skip {
                let d = bare(self);
                let mut s = b.clone();
                s.skip = true;
                self.consider(x, y, n, s, d, a, likely, refs, best);
            }
            let mut last = 0.0;
            for tiny in [false, true] {
                // Smaller pieces are only worth a look when this way of guessing is a close call.
                if tiny && (n == 64 || nothing || self.effort < 2 || last > best.cost * if self.effort == 2 { 1.03 } else { 1.2 }) {
                    break;
                }
                let mut d = bare(self);
                b.tiny = tiny;
                b.ends = [[0; 4]; 3];
                let (t, count) = pieces(n, tiny);
                b.levels[0] = vec![0; n * n];
                for i in 0..count {
                    d += self.detail(0, x + i % 2 * t, y + i / 2 * t, t, &src[0], (i % 2 * t, i / 2 * t, n), &mut b, i);
                }
                for c in 1..3 {
                    d += self.detail(c, x / 2, y / 2, n / 2, &src[c], (0, 0, n / 2), &mut b, 0);
                }
                let empty = b.ends.iter().flatten().all(|&e| e == 0);
                nothing |= empty && !tiny;
                if !(empty && may_skip) {
                    last = self.consider(x, y, n, b.clone(), d, a, likely, refs, best);
                }
            }
            return nothing;
        }
        let mut last = 0.0;
        for tiny in [false, true] {
            if tiny && (n == 64 || (self.effort < 3 && last > best.cost * 1.05)) {
                break;
            }
            self.w.mark(x, y, n, false);
            b.tiny = tiny;
            b.ends = [[0; 4]; 3];
            let (t, count) = pieces(n, tiny);
            b.levels[0] = vec![0; n * n];
            let mut guess = [0u16; 1024];
            let mut d = 0.0;
            for i in 0..count {
                let (dx, dy) = (i % 2 * t, i / 2 * t);
                intra(&self.w, 0, x + dx, y + dy, t, b.mode as usize, &mut guess);
                put(&mut self.w.f.planes[0], x + dx, y + dy, t, &guess);
                d += sse_part(&src[0], (dx, dy, n), &self.w.f.planes[0], x + dx, y + dy, t);
                d += self.detail(0, x + dx, y + dy, t, &src[0], (dx, dy, n), &mut b, i);
                self.w.mark(x + dx, y + dy, t, true);
            }
            d += self.colour(x / 2, y / 2, n / 2, src, &mut b);
            last = self.consider(x, y, n, b.clone(), d, a, likely, refs, best);
            if b.ends[0].iter().all(|&e| e == 0) {
                break;
            }
        }
        self.w.mark(x, y, n, false);
        false
    }

    /// Guesses and stores the colour of a block made from nearby pixels: the ordinary way, or from its brightness.
    fn colour(&mut self, x: usize, y: usize, m: usize, src: &[Vec<u16>; 3], b: &mut Block) -> f64 {
        let mut guess = [0u16; 1024];
        let mut best: Option<(f64, f64, Block, [Vec<u16>; 2])> = None;
        // The tint that fits this block best, from how its colour and brightness change together.
        let mut tint = [0i8; 2];
        if self.w.formulas {
            let l: Vec<i32> = (0..m * m).map(|i| { let (j, i) = (i / m * 2, i % m * 2); let (a, b) = (self.w.f.planes[0].row(x * 2 + i, y * 2 + j, 2), self.w.f.planes[0].row(x * 2 + i, y * 2 + j + 1, 2)); (a[0] + a[1] + b[0] + b[1]) as i32 }).collect();
            let mean = l.iter().sum::<i32>() as f64 / l.len() as f64;
            let own: f64 = l.iter().map(|&v| (v as f64 - mean).powi(2)).sum();
            if own > 0.0 {
                for c in 0..2 {
                    let both: f64 = l.iter().zip(&src[c + 1]).map(|(&v, &s)| (v as f64 - mean) * s as f64).sum();
                    tint[c] = (both / own * 32.0).round().clamp(-31.0, 31.0) as i8;
                }
            }
        }
        for t in [None, Some(tint)] {
            if t == Some([0; 2]) {
                break;
            }
            b.tint = t;
            let mut d = 0.0;
            for c in 1..3 {
                b.ends[c] = [0; 4];
                match t {
                    Some(t) => tinted(&self.w, c, x, y, m, t[c - 1], &mut guess),
                    None => intra(&self.w, c, x, y, m, b.mode as usize, &mut guess),
                }
                put(&mut self.w.f.planes[c], x, y, m, &guess);
                d += sse(&src[c], &self.w.f.planes[c], x, y, m);
                d += self.detail(c, x, y, m, &src[c], (0, 0, m), b, 0);
            }
            let mut s = Counter { chances: &self.chances, cost: 0 };
            if self.w.formulas { write_tint(&mut s, t) }
            write_colour(&mut s, b, m * 2);
            let cost = d + s.cost as f64 / 256.0 * self.lambda;
            if best.as_ref().is_none_or(|b| cost < b.0) {
                let made = std::array::from_fn(|c| (0..m).flat_map(|j| self.w.f.planes[c + 1].row(x, y + j, m).to_vec()).collect());
                best = Some((cost, d, b.clone(), made));
            }
        }
        let (_, d, kept, made) = best.unwrap();
        *b = kept;
        for c in 0..2 {
            put(&mut self.w.f.planes[c + 1], x, y, m, &made[c]);
        }
        d
    }

    #[allow(clippy::too_many_arguments)]
    fn consider(&mut self, x: usize, y: usize, n: usize, b: Block, d: f64, a: &Around, likely: &[u8; 3], refs: usize, best: &mut Best) -> f64 {
        let mut c = Counter { chances: &self.chances, cost: 0 };
        write_block(&mut c, &b, a, likely, n, refs);
        let cost = d + c.cost as f64 / 256.0 * self.lambda;
        if cost < best.cost {
            let filled = b.ends.iter().flatten().any(|&e| e > 0);
            self.w.set_parts(x, y, n, Part { motion: b.motion, intra: b.intra, skip: b.skip, filled, mode: b.mode, size: n.trailing_zeros() as u8, qp: self.qp, edge: 0 });
            *best = Best { block: b, cost, saved: Some(self.save(x, y, n)) };
        }
        cost
    }

    /// Stores what the guess missed in one piece, and adds it to the picture. Returns the change in fault.
    #[allow(clippy::too_many_arguments)]
    fn detail(&mut self, c: usize, x: usize, y: usize, n: usize, src: &[u16], at: (usize, usize, usize), b: &mut Block, i: usize) -> f64 {
        let (sx, sy, sn) = at;
        let before = sse_part(src, at, &self.w.f.planes[c], x, y, n);
        let step = STEP[self.qp as usize] as f32 / 16.0;
        if before < (step * step) as f64 * 0.3 {
            return 0.0;
        }
        let mut diff = [0f32; 1024];
        for j in 0..n {
            let made = self.w.f.planes[c].row(x, y + j, n);
            let s = &src[(sy + j) * sn + sx..][..n];
            for ((d, &a), &m) in diff[j * n..j * n + n].iter_mut().zip(s).zip(made) {
                *d = (a as i32 - m as i32) as f32;
            }
        }
        let mut co = [0f32; 1024];
        forward(&diff, n, LEAST * step, &mut co);
        let mut levels = [0i16; 1024];
        let end = self.choose(&co, n, step, (c > 0) as usize, &mut levels);
        if end == 0 {
            return 0.0;
        }
        add_detail(&mut self.w.f.planes[c], x, y, n, &levels, self.qp as usize);
        if c == 0 {
            b.levels[0][i * n * n..(i + 1) * n * n].copy_from_slice(&levels[..n * n]);
        } else {
            b.levels[c] = levels[..n * n].to_vec();
        }
        b.ends[c][i] = end as u16;
        let after = sse_part(src, at, &self.w.f.planes[c], x, y, n);
        after - before
    }

    /// Rounds each number to whichever whole number is the best bargain.
    fn choose(&self, co: &[f32], n: usize, step: f32, kind: usize, out: &mut [i16]) -> usize {
        let sz = n.trailing_zeros() as usize - 2;
        let scan = &tables().scan[sz];
        let inv = 1.0 / step;
        let least = LEAST * step;
        // Most pieces have nothing worth storing. Finding that out first saves walking through them.
        if co[..n * n].iter().fold(0f32, |m, v| m.max(v.abs())) < least {
            return 0;
        }
        let Some(top) = (0..n * n).rev().find(|&i| co[scan[i] as usize].abs() >= least) else { return 0 };
        let lambda = self.lambda / 256.0;
        let bits = |f: &dyn Fn(&mut Counter)| {
            let mut c = Counter { chances: &self.chances, cost: 0 };
            f(&mut c);
            c.cost as f64 * lambda
        };
        let mut mag = [0u8; 34 * 34];
        let mut end = 0;
        let mut gain = 0.0; // compared with storing nothing at all
        let s = n + 2;
        for i in (0..=top).rev() {
            let pos = scan[i] as usize;
            let v = co[pos];
            let q = v.abs() * inv;
            let near = neighbours(&mag, n, pos);
            let fault = |m: i32| { let d = v.abs() - m as f32 * step; (d * d - v * v) as f64 };
            let high = ((q + 0.5) as i32).min(16000);
            let sign = if v < 0.0 { -1 } else { 1 };
            let zero = if end > 0 { cost(&self.chances[some_at(kind, sz, n, pos, near)], false) as f64 * lambda } else { 0.0 };
            let (mut pick, mut least) = (0, zero);
            let mut low = high;
            while low > 0 && low >= high - 1 {
                if end > 0 {
                    let c = fault(low) + bits(&|c| write_level(c, kind, sz, n, pos, near, low, false));
                    if c < least { (pick, least) = (low, c) }
                }
                low -= 1;
            }
            // Or let everything after this one be nothing.
            let mut low = high;
            let mut fresh = (0, f64::MAX);
            if high > 0 && (end == 0 || gain > -8.0 * lambda * 256.0) {
                while low > 0 && low >= high - 1 {
                    let c = fault(low) + bits(&|c| { write_end(c, kind, sz, i + 1); write_level(c, kind, sz, n, pos, 0, low, true) });
                    if c < fresh.1 { fresh = (low, c) }
                    low -= 1;
                }
            }
            if fresh.0 > 0 && (end == 0 || fresh.1 < gain + least) {
                if end > 0 {
                    out[..n * n].fill(0);
                    mag.fill(0);
                } else if fresh.1 > 6.0 * lambda * 256.0 {
                    continue;
                }
                end = i + 1;
                gain = fresh.1;
                pick = fresh.0;
            } else if end > 0 {
                gain += least;
            }
            if pick > 0 {
                out[pos] = (pick * sign) as i16;
                mag[pos / n * s + pos % n] = pick.min(4) as u8;
            }
        }
        if gain >= 0.0 {
            out[..n * n].fill(0);
            return 0;
        }
        end
    }

    /// Finds where this block came from in the earlier pictures.
    fn search(&mut self, x: usize, y: usize, n: usize, src: &[u16], hint: &mut [Option<Mv>; 4]) -> (Motion, [u8; 2], [Mv; 2], u32) {
        let root = self.lambda.sqrt();
        let mut found: Vec<(u32, Mv, usize, u8)> = Vec::new(); // cost, movement, picture, nearer guess
        let mut buf = [0i16; 4096];
        let mut guess = vec![0u16; n * n];
        let refs = self.w.refs.clone();
        let mut rough = u32::MAX;
        for (r, rf) in refs.iter().enumerate() {
            let near = nears(&self.w, x, y, n, r);
            let p = &rf.planes[0];
            let bits = |v: Mv| (root * mv_bits(v, near[0]).min(mv_bits(v, near[1])) as f64) as u32;
            let whole = |mx: i32, my: i32, limit: u32| -> u32 {
                let (px, py) = (x as i32 + mx, y as i32 + my);
                if px < -72 || py < -72 || px > p.w as i32 + 6 || py > p.h as i32 + 6 {
                    return u32::MAX;
                }
                let c = bits(Mv { x: (mx * 4) as i16, y: (my * 4) as i16 });
                if c >= limit {
                    return u32::MAX;
                }
                sad(src, p, (py + PAD as i32) as usize * p.stride + (px + PAD as i32) as usize, n, limit - c).saturating_add(c)
            };
            let (mut at, mut best) = ((0, 0), whole(0, 0, u32::MAX));
            for v in [Some(near[0]), Some(near[1]), hint[r], self.seen[r][0]].into_iter().flatten() {
                let c = ((v.x as i32 + 2) >> 2, (v.y as i32 + 2) >> 2);
                let k = whole(c.0, c.1, best);
                if k < best { (at, best) = (c, k) }
            }
            let mut s = if n >= 32 { 8 } else { 4 };
            while s > 0 {
                let from = at;
                for d in [(0, -s), (-s, 0), (s, 0), (0, s)] {
                    let c = (from.0 + d.0, from.1 + d.1);
                    let k = whole(c.0, c.1, best);
                    if k < best { (at, best) = (c, k) }
                }
                if at == from {
                    s /= 2;
                }
            }
            hint[r] = Some(Mv { x: (at.0 * 4) as i16, y: (at.1 * 4) as i16 });
            if r > 1 && self.effort < 3 && best > rough {
                continue;
            }
            rough = rough.min(best);
            let mut at = Mv { x: (at.0 * 4) as i16, y: (at.1 * 4) as i16 };
            let mut fine = |v: Mv, limit: u32| -> u32 {
                let bits = bits(v);
                if bits >= limit {
                    return u32::MAX;
                }
                fetch(p, 0, x, y, n, n, v, &mut buf);
                for (g, &b) in guess.iter_mut().zip(&buf) {
                    *g = ((b as i32 + 8) >> 4).clamp(0, TOP) as u16;
                }
                effort_of(src, &guess, n, limit - bits).saturating_add(bits)
            };
            let mut best = fine(at, u32::MAX);
            if self.effort == 0 {
                // The faults at the whole pixels around usually make a bowl. Its lowest point is a good guess.
                let c = (at.x as i32 / 4, at.y as i32 / 4);
                let mid = whole(c.0, c.1, u32::MAX) as f64;
                let dip = |a: u32, b: u32| {
                    let (a, b) = (a as f64, b as f64);
                    let bend = a + b - 2.0 * mid;
                    if a.max(b) >= u32::MAX as f64 || bend < 1.0 { 0 } else { ((a - b) * 2.0 / bend).round().clamp(-2.0, 2.0) as i16 }
                };
                let to = Mv { x: at.x + dip(whole(c.0 - 1, c.1, u32::MAX), whole(c.0 + 1, c.1, u32::MAX)), y: at.y + dip(whole(c.0, c.1 - 1, u32::MAX), whole(c.0, c.1 + 1, u32::MAX)) };
                for v in [to, Mv { x: to.x, y: at.y }, Mv { x: at.x, y: to.y }] {
                    if v != at {
                        let k = fine(v, best);
                        if k < best { (at, best) = (v, k) }
                        if v == to && at == to {
                            break;
                        }
                    }
                }
            }
            for s in if self.effort == 0 { &[][..] } else { &[2i16, 1][..] } {
                let s = *s;
                let from = at;
                // Up, down, left and right, then the corner between the better two.
                let mut side = [0u32; 4];
                for (c, (dx, dy)) in side.iter_mut().zip([(0, -s), (0, s), (-s, 0), (s, 0)]) {
                    let v = Mv { x: from.x + dx, y: from.y + dy };
                    *c = fine(v, u32::MAX);
                    if *c < best { (at, best) = (v, *c) }
                }
                let v = Mv { x: from.x + if side[2] < side[3] { -s } else { s }, y: from.y + if side[0] < side[1] { -s } else { s } };
                let c = fine(v, best);
                if c < best { (at, best) = (v, c) }
            }
            hint[r] = Some(at);
            let nearer = (mv_bits(at, near[1]) < mv_bits(at, near[0])) as u8;
            found.push((best + (root * (r as f64 + 1.0)) as u32, at, r, nearer));
        }
        found.sort_by_key(|f| f.0);
        let one = found[0];
        let from = |e: &Self, v: Mv, r: usize, k: u8| {
            let g = nears(&e.w, x, y, n, r)[k as usize];
            Mv { x: v.x.wrapping_sub(g.x), y: v.y.wrapping_sub(g.y) }
        };
        let mut m = Motion { mv: [one.1, Mv::default()], r: [one.2 as i8, -1] };
        let mut near = [one.3, 0];
        let mut cost = one.0;
        if found.len() > 1 {
            let mut two = [one, found[1]];
            two.sort_by_key(|t| t.2);
            let mut both = Motion { mv: [two[0].1, two[1].1], r: [two[0].2 as i8, two[1].2 as i8] };
            let lists: [[Mv; 2]; 2] = std::array::from_fn(|i| nears(&self.w, x, y, n, two[i].2));
            let bits = |m: &Motion| -> u32 { (root * (0..2).map(|i| mv_bits(m.mv[i], lists[i][0]).min(mv_bits(m.mv[i], lists[i][1])) + 1).sum::<u32>() as f64) as u32 };
            let mut halves = [[0i16; 4096]; 2];
            for i in 0..2 {
                fetch(&refs[both.r[i] as usize].planes[0], 0, x, y, n, n, both.mv[i], &mut halves[i]);
            }
            let mut mix = |a: &[i16], b: &[i16], m: &Motion| {
                for ((g, &a), &b) in guess.iter_mut().zip(a).zip(b) {
                    *g = ((a as i32 + b as i32 + 16) >> 5).clamp(0, TOP) as u16;
                }
                effort_of(src, &guess, n, u32::MAX) + bits(m)
            };
            let mut c = mix(&halves[0], &halves[1], &both);
            if self.effort > 1 && c < cost + cost / 8 {
                for (i, s) in [(1, 2i16), (0, 2), (1, 1), (0, 1)] {
                    let from = both;
                    for (dx, dy) in [(0, -s), (-s, 0), (s, 0), (0, s)] {
                        let mut t = from;
                        t.mv[i].x += dx;
                        t.mv[i].y += dy;
                        fetch(&refs[t.r[i] as usize].planes[0], 0, x, y, n, n, t.mv[i], &mut buf);
                        let k = mix(&buf, &halves[1 - i], &t);
                        if k < c {
                            (both, c) = (t, k);
                            halves[i].copy_from_slice(&buf);
                        }
                    }
                }
            }
            if c < cost {
                m = both;
                cost = c;
                near = std::array::from_fn(|i| (mv_bits(m.mv[i], lists[i][1]) < mv_bits(m.mv[i], lists[i][0])) as u8);
            }
        }
        let mvd = std::array::from_fn(|i| if m.r[i] >= 0 { from(self, m.mv[i], m.r[i] as usize, near[i]) } else { Mv::default() });
        (m, near, mvd, cost)
    }

    fn write(&mut self, s: &mut Writer, node: &Node, x: usize, y: usize, n: usize) {
        let lg = n.trailing_zeros();
        let fits = x + n <= self.w.dw * 4 && y + n <= self.w.dh * 4;
        let a = around(&self.w, x, y, lg);
        if n > 8 && fits {
            write_split(s, &a, lg, matches!(node, Node::Split(_)));
        }
        match node {
            Node::Leaf(b) => {
                let likely = likely_modes(&self.w, x, y);
                write_block(s, b, &a, &likely, n, self.w.refs.len());
                self.w.mark(x, y, n, true);
            }
            Node::Split(k) => {
                let m = n / 2;
                for (k, (dx, dy)) in k.iter().zip([(0, 0), (m, 0), (0, m), (m, m)]) {
                    if let Some(k) = k {
                        self.write(s, k, x + dx, y + dy, m);
                    }
                }
            }
        }
    }
}

fn sse_part(src: &[u16], at: (usize, usize, usize), p: &Plane, x: usize, y: usize, n: usize) -> f64 {
    let (sx, sy, sn) = at;
    let mut t = 0u64;
    for j in 0..n {
        t += src[(sy + j) * sn + sx..][..n].iter().zip(p.row(x, y + j, n)).map(|(&a, &b)| { let d = a as i32 - b as i32; (d * d) as u32 }).sum::<u32>() as u64;
    }
    t as f64
}

/// Works out the best polish for a finished picture, writes it, and uses it.
fn fit(f: &mut Frame, src: &Plane, s: &mut Writer, last: &mut filter::Polish, lambda: f64, qp: usize, effort: u8) {
    use filter::*;
    f.planes[0].pad();
    let kinds = kinds(&f.planes[0], |_| true);
    let clip = clip(qp);
    let (w, h) = (src.w, src.h);
    // Big pictures have plenty of areas to learn from, so a share of them is enough.
    let every = if w * h < 700_000 { 1 } else if effort < 2 { 4 } else { 2 };
    let (bw, bh) = (w.div_ceil(BIG), h.div_ceil(BIG));
    let before: Vec<f64> = (0..bw * bh).map(|i| fault(&f.planes[0], src, i % bw * BIG, i / bw * BIG)).collect();
    // Sums for the best answer, per kind.
    let gather = |on: &[bool]| {
        let mut a = vec![[[0f64; TAPS + 1]; TAPS]; KINDS];
        let p = &f.planes[0];
        for y in (0..h).step_by(8) {
            for x in (0..w).step_by(8) {
                if (x / 8 + y / 8 * 2) % every != 0 || !on[y / BIG * bw + x / BIG] {
                    continue;
                }
                let a = &mut a[kinds[y / 8 * (w / 8) + x / 8] as usize];
                for j in (y..y + 8).step_by(1) {
                    // Every other pixel is plenty to go on.
                    for i in (x + (j & 1)..x + 8).step_by(2) {
                        let o = p.at(i, j);
                        let c = p.px[o] as i32;
                        let v: [i32; TAPS] = std::array::from_fn(|t| taps(&p.px, o, p.stride, c, t, clip));
                        let want = src.px[src.at(i, j)] as i32 - c;
                        for t in 0..TAPS {
                            for u in t..TAPS {
                                a[t][u] += (v[t] * v[u]) as f64;
                            }
                            a[t][TAPS] += (v[t] * want) as f64;
                        }
                    }
                }
            }
        }
        a
    };
    let solve = |sums: &[[[f64; TAPS + 1]; TAPS]], s: &Writer| {
        let mut out = Polish::default();
        for (k, a) in sums.iter().enumerate() {
            let mut m = *a;
            for t in 0..TAPS {
                for u in 0..t {
                    m[t][u] = m[u][t];
                }
                m[t][t] += 64.0;
            }
            let full = m;
            for t in 0..TAPS {
                let d = m[t][t];
                if d < 1e-3 {
                    continue;
                }
                for u in 0..TAPS {
                    if u != t {
                        let q = m[u][t] / d;
                        for c in t..=TAPS {
                            m[u][c] -= q * m[t][c];
                        }
                    }
                }
            }
            let v: [i32; TAPS] = std::array::from_fn(|t| (m[t][TAPS] / m[t][t].max(1e-3) * 128.0).round().clamp(-63.0, 63.0) as i32);
            let mut change = 0.0;
            for t in 0..TAPS {
                change -= 2.0 * v[t] as f64 / 128.0 * full[t][TAPS];
                for u in 0..TAPS {
                    change += v[t] as f64 * v[u] as f64 / 16384.0 * full[t][u];
                }
            }
            let mut c = Counter { chances: s.chances, cost: 0 };
            write_polish(&mut c, &v);
            // Only some of the pixels were counted, so the gain is that much more.
            if change * 2.0 * every as f64 + c.cost as f64 / 256.0 * lambda < 0.0 {
                out.0[k] = v;
            }
        }
        out
    };
    let mut on = vec![true; bw * bh];
    let mut best: Option<(f64, Polish, Vec<bool>, Plane, bool)> = None;
    for round in 0..3 {
        if round == 1 && effort < 2 {
            continue;
        }
        let old = round == 2;
        let pol = if old { *last } else { solve(&gather(&on), s) };
        if pol == Polish::default() {
            continue;
        }
        let mut made = f.planes[0].clone();
        polish(&f.planes[0], &mut made, &kinds, &pol, clip, &vec![true; bw * bh]);
        let mut total = 0.0;
        let list: Vec<bool> = (0..bw * bh).map(|i| {
            let after = fault(&made, src, i % bw * BIG, i / bw * BIG);
            let yes = after < before[i];
            total += if yes { after - before[i] } else { 0.0 } + lambda;
            yes
        }).collect();
        if !old {
            on.clone_from(&list);
            let mut c = Counter { chances: s.chances, cost: 0 };
            pol.0.iter().for_each(|v| write_polish(&mut c, v));
            total += c.cost as f64 / 256.0 * lambda;
        }
        if total < 0.0 && best.as_ref().is_none_or(|b| total < b.0) {
            best = Some((total, pol, list, made, old));
        }
    }
    s.bit(POLISH, best.is_some());
    if let Some((_, pol, list, mut made, old)) = best {
        s.bit(POLISH + 1, old);
        if !old {
            pol.0.iter().for_each(|v| write_polish(s, v));
            *last = pol;
        }
        for &yes in &list {
            s.bit(POLISH + 2, yes);
        }
        for i in (0..bw * bh).filter(|&i| !list[i]) {
            let (x, y) = (i % bw * BIG, i / bw * BIG);
            for j in y..(y + BIG).min(h) {
                let n = BIG.min(w - x);
                made.row_mut(x, j, n).copy_from_slice(f.planes[0].row(x, j, n));
            }
        }
        f.planes[0] = made;
    }
}

fn fault(a: &Plane, b: &Plane, x: usize, y: usize) -> f64 {
    let n = BIG.min(a.w - x);
    (y..(y + BIG).min(a.h)).map(|j| a.row(x, j, n).iter().zip(b.row(x, j, n)).map(|(&a, &b)| { let d = a as i32 - b as i32; (d * d) as u32 }).sum::<u32>() as f64).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn pixels(f: &Frame) -> Vec<u16> {
        f.planes.iter().flat_map(|p| (0..p.h).flat_map(move |y| p.row(0, y, p.w).to_vec())).collect()
    }

    fn random(seed: &mut u32) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed
    }

    /// A film with smooth parts, noise, moving shapes and a change of scene.
    fn film(w: usize, h: usize, n: usize, seed: u32) -> Vec<Picture> {
        let mut s = seed;
        (0..n).map(|t| {
            let mut plane = |w: usize, h: usize, c: usize| {
                (0..w * h).map(|i| {
                    let (x, y) = (i % w, i / w);
                    let box_ = x.wrapping_sub(t * 3 >> (c > 0) as usize) < w / 3 && y.wrapping_sub(t) < h / 3;
                    let v = if t >= 20 { 200 - y * 100 / h } else { 40 + x * 120 / w + c * 20 };
                    (if box_ { 230 - (x * 7 ^ y * 5) % 60 } else { v } + (random(&mut s) % if x > w / 2 { 14 } else { 2 }) as usize).min(255) as u8
                }).collect::<Vec<u8>>()
            };
            Picture { planes: [plane(w, h, 0), plane(w / 2, h / 2, 1), plane(w / 2, h / 2, 2)], deep: false }
        }).collect()
    }

    /// The player must show exactly what the encoder saw, or faults would grow from picture to picture.
    #[test]
    fn player_matches_encoder() {
        for (i, (w, h, n)) in [(64, 64, 20), (98, 58, 26), (16, 16, 5), (200, 34, 3), (130, 70, 1)].into_iter().enumerate() {
            for (qp, effort) in [(4.0, 0), (20.0, 3), (34.0, 1), (58.0, 2)] {
                let pics = film(w, h, n, 77 + i as u32);
                let coded = encode_group(&pics, w, h, Settings { qp, effort }, &AtomicBool::new(false));
                assert_eq!(coded.len(), n);
                let mut d = Decoder::new(w, h);
                let mut shown = Vec::new();
                for c in &coded {
                    d.decode(&c.data).unwrap();
                    while let Some(f) = d.next() {
                        shown.push(pixels(&f));
                    }
                }
                assert_eq!(shown.len(), n);
                for c in &coded {
                    assert!(shown[c.time] == c.made, "{w}x{h} qp {qp} effort {effort} picture {}", c.time);
                }
            }
        }
    }

    /// Old films have no formulas in them, and must go on playing. This one was made by 0.0.5.
    #[test]
    fn slow_computers_can_leave_pictures_out() {
        for effort in [0, 2] {
            let (w, h) = (96, 64);
            let pics = film(w, h, 27, 9);
            let coded = encode_group(&pics, w, h, Settings { qp: 24.0, effort }, &AtomicBool::new(false));
            // `after`: how many pictures are decoded whole first, as when a computer falls behind half way.
            let play = |top: u8, after: usize| {
                let (mut d, mut out, mut top) = (Decoder::new(w, h), Vec::new(), top);
                for (i, c) in coded.iter().enumerate() {
                    if i < after || !d.leave_out(&c.data, &mut top).unwrap() { d.decode(&c.data).unwrap() }
                    while let Some(f) = d.next() { out.push((d.time(), pixels(&f))) }
                }
                out
            };
            let all = play(255, 0);
            assert_eq!(all.len(), 27);
            for top in 1..6 {
                for after in [0, 5, 11, 14] {
                    let some = play(top, after);
                    assert!(some.len() < 27 && some.last().unwrap().0 == 26 || top == 1);
                    // The ones that are left are exactly as they should be.
                    assert!(some.iter().all(|(t, p)| all[*t as usize] == (*t, p.clone())), "{top} {after}");
                }
            }
            // With more effort, pictures lean on more others, so more of them go.
            let left = [5, 4, 3].map(|t| play(t, 0).len());
            assert!(left == [17, 9, 5] || effort == 2 && left[0] == 17 && left[1] >= 5, "{left:?}");
        }
    }
    #[test]
    fn old_films_play() {
        let old = include_bytes!("../tests/old.vav");
        let i = crate::file::Info::read(old).unwrap();
        assert_eq!((old[4], i.colour), (1, 0));
        let mut d = Decoder::new(i.w as usize, i.h as usize);
        let mut all = Vec::new();
        for g in crate::file::read_index(&old[i.index_at as usize..][..crate::file::index_size(old[i.index_at as usize..][..8].try_into().unwrap()).unwrap()]).unwrap() {
            d.reset();
            for p in crate::file::pictures(&old[g.at as usize..][..g.size as usize]) {
                d.decode(p).unwrap();
                while let Some(f) = d.next() {
                    let mut px = vec![0; i.w as usize * i.h as usize * 3 / 2];
                    f.show(i.w as usize, i.h as usize, &mut px);
                    all.extend(px);
                }
            }
        }
        assert_eq!(crate::file::crc(&all), include!("../tests/old.crc"));
    }

    /// 10-bit pictures go in and come out with 10 bits.
    #[test]
    fn deep_pictures_stay_deep() {
        let (w, h) = (64, 64);
        let plane = |n: usize, k: usize| (0..n).flat_map(|i| ((300 + i % 64 * k) as u16).to_le_bytes()).collect::<Vec<u8>>();
        let p = Picture { planes: [plane(w * h, 1), plane(w * h / 4, 0), plane(w * h / 4, 0)], deep: true };
        let coded = encode_group(std::slice::from_ref(&p), w, h, Settings { qp: 1.0, effort: 0 }, &AtomicBool::new(false));
        let mut d = Decoder::new(w, h);
        d.decode(&coded[0].data).unwrap();
        let mut out = vec![0; w * h * 3];
        d.next().unwrap().show_deep(w, h, &mut out);
        let worst = out.as_chunks::<2>().0.iter().zip(p.planes.concat().as_chunks::<2>().0).map(|(a, b)| u16::from_le_bytes(*a).abs_diff(u16::from_le_bytes(*b))).max();
        assert!(worst <= Some(2), "{worst:?}");
    }

    #[test]
    fn finer_is_closer() {
        let pics = film(96, 64, 6, 5);
        let mut last = (f64::MAX, 0);
        for qp in [50.0, 30.0, 8.0] {
            let coded = encode_group(&pics, 96, 64, Settings { qp, effort: 1 }, &AtomicBool::new(false));
            let size: usize = coded.iter().map(|c| c.data.len()).sum();
            let fault: f64 = coded.iter().map(|c| pics[c.time].planes[0].iter().zip(&c.made).map(|(&a, &b)| (a as f64 * 4.0 - b as f64).powi(2)).sum::<f64>()).sum();
            assert!(fault < last.0 && size > last.1);
            last = (fault, size);
        }
    }

    /// Damaged films may look wrong, but must never stop the player.
    #[test]
    fn damage_is_survived() {
        let (w, h) = (80, 48);
        let coded = encode_group(&film(w, h, 19, 9), w, h, Settings { qp: 24.0, effort: 0 }, &AtomicBool::new(false));
        let mut s = 12345;
        for _ in 0..1500 {
            let mut d = Decoder::new(w, h);
            for c in &coded {
                let mut data = c.data.clone();
                if random(&mut s) % 4 == 0 {
                    for _ in 0..1 + random(&mut s) % 5 {
                        let at = random(&mut s) as usize % if random(&mut s) % 3 == 0 { data.len().min(12) } else { data.len() };
                        data[at] = random(&mut s) as u8;
                    }
                    if random(&mut s) % 5 == 0 {
                        data.truncate(random(&mut s) as usize % data.len());
                    }
                }
                let _ = d.decode(&data);
                while d.next().is_some() {}
            }
        }
        // And plain nonsense.
        for _ in 0..3000 {
            let mut d = Decoder::new(w, h);
            let mut data: Vec<u8> = (0..random(&mut s) % 400).map(|_| random(&mut s) as u8).collect();
            if data.len() > 5 {
                (data[0], data[1], data[4]) = (1, data[1] & 63, 0);
            }
            let _ = d.decode(&data);
            if data.len() > 7 {
                (data[0], data[5], data[6]) = (4, 0, 0);
            }
            let _ = d.decode(&data);
        }
    }
}
