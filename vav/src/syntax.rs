//! What is written for each block, and in what order. Writing and reading sit side by side here:
//! change one and the other must change with it.
use crate::block::Work;
use crate::entropy::*;
use crate::filter::{Polish, TAPS};
use crate::frame::*;
use crate::tables::tables;

/* Where each kind of question keeps its chances. */
const SPLIT: usize = 0; // 3 sizes x 3
const SKIP: usize = SPLIT + 9;
const INTRA: usize = SKIP + 3;
const MERGE: usize = INTRA + 3;
const MERGE_AT: usize = MERGE + 1;
const TWO: usize = MERGE_AT + 5;
const REF: usize = TWO + 4;
const NEAR: usize = REF + 6;
const MV: usize = NEAR + 1; // 2 directions x 20
const LIKE: usize = MV + 40;
const LIKE_AT: usize = LIKE + 1;
const MODE: usize = LIKE_AT + 2;
const TINY: usize = MODE + 32;
const FILLED: usize = TINY + 4;
const QP: usize = FILLED + 4 * 2 + 4;
const LAST: usize = QP + 12; // 2 kinds x 4 sizes x 16
const LAST_BIT: usize = LAST + 128; // 2 x 11
const SOME: usize = LAST_BIT + 22; // 2 x 4 sizes x 4 places x 5
const MORE: usize = SOME + 160; // 2 x 2 places x 7 x 2
const LOTS: usize = MORE + 56; // 2 x 7
pub const POLISH: usize = LOTS + 14;
/// Films from before 0.0.6 end here.
pub const OLD_CHANCES: usize = POLISH + 3 + 6 * 9;
const TINT: usize = OLD_CHANCES; // yes or no, then 2 colours x 10
pub const CHANCES: usize = TINT + 21;

pub const MERGES: usize = 5;
pub const BIG: usize = 64;

/// One finished block: everything needed to make it.
#[derive(Clone)]
pub struct Block {
    pub skip: bool,
    pub intra: bool,
    pub mode: u8,
    pub merge: Option<u8>,
    pub motion: Motion,
    /// How strongly each colour follows the brightness, or None for an ordinary guess.
    pub tint: Option<[i8; 2]>,
    pub near: [u8; 2],
    pub mvd: [Mv; 2],
    pub tiny: bool,
    /// Stored detail: brightness (whole block, one transform after another), then each colour.
    pub levels: [Vec<i16>; 3],
    pub ends: [[u16; 4]; 3],
}

impl Default for Block {
    fn default() -> Self {
        Block { skip: false, intra: false, mode: 0, merge: None, motion: Motion::default(), tint: None, near: [0; 2], mvd: [Mv::default(); 2], tiny: false, levels: Default::default(), ends: [[0; 4]; 3] }
    }
}

/// How brightness detail is divided: size of each piece, and how many.
pub fn pieces(n: usize, tiny: bool) -> (usize, usize) {
    if n == 64 { (32, 4) } else if tiny { (n / 2, 4) } else { (n, 1) }
}

/* ---- What the blocks around say ---- */

pub struct Around {
    pub split: usize,
    pub skip: usize,
    pub intra: usize,
    pub formulas: bool,
}

pub fn around(w: &Work, x: usize, y: usize, lg: u32) -> Around {
    let (x, y) = (x as i32, y as i32);
    let mut a = Around { split: 0, skip: 0, intra: 0, formulas: w.formulas };
    for p in [w.part(x - 1, y), w.part(x, y - 1)].into_iter().flatten() {
        a.split += (p.size < lg as u8) as usize;
        a.skip += p.skip as usize;
        a.intra += p.intra as usize;
    }
    a
}

fn split_at(a: &Around, lg: u32) -> usize {
    SPLIT + (lg as usize - 4) * 3 + a.split
}

/// The three likeliest directions for a guess from nearby pixels.
pub fn likely_modes(w: &Work, x: usize, y: usize) -> [u8; 3] {
    let get = |p: Option<&Part>| p.map_or(1, |p| if p.intra { p.mode } else { 1 });
    let (a, b) = (get(w.part(x as i32 - 1, y as i32)), get(w.part(x as i32, y as i32 - 1)));
    if a == b {
        if a < 2 { [0, 1, 26] } else { [a, 2 + (a + 29) % 32, 2 + (a - 1) % 32] }
    } else {
        [a, b, if a != 0 && b != 0 { 0 } else if a != 1 && b != 1 { 1 } else { 26 }]
    }
}

/* ---- Guessing movement ---- */

fn scale(mv: Mv, num: i32, den: i32) -> Mv {
    if den == 0 || num == den {
        return mv;
    }
    let f = |v: i16| ((v as i32 * num.clamp(-512, 512)) / den).clamp(-16000, 16000) as i16;
    Mv { x: f(mv.x), y: f(mv.y) }
}

fn places(x: usize, y: usize, n: usize) -> [(i32, i32); 5] {
    let (x, y, n) = (x as i32, y as i32, n as i32);
    [(x - 1, y + n - 1), (x + n - 1, y - 1), (x + n, y - 1), (x - 1, y + n), (x - 1, y - 1)]
}

/// The movement at the same place in the first earlier picture, stretched to fit.
fn before(w: &Work, x: usize, y: usize, n: usize, r: usize) -> Option<Mv> {
    let old = w.refs.first()?;
    let (cx, cy) = ((x + n / 2).min(w.dw * 4 - 1) / 8, (y + n / 2).min(w.dh * 4 - 1) / 8);
    let p = &old.parts[cy * old.pw + cx];
    let i = (0..2).find(|&i| p.motion.r[i] >= 0)?;
    if p.intra {
        return None;
    }
    let den = old.time - old.ref_times[p.motion.r[i] as usize & 3];
    (den != 0).then(|| scale(p.motion.mv[i], w.f.time - w.refs[r].time, den))
}

/// Movements worth copying outright, likeliest first.
pub fn merges(w: &Work, x: usize, y: usize, n: usize) -> [Motion; MERGES] {
    let mut out = [Motion::default(); MERGES];
    let mut k = 0;
    let mut add = |m: Motion| {
        if k < MERGES && !out[..k].contains(&m) {
            out[k] = m;
            k += 1;
        }
    };
    for (i, (px, py)) in places(x, y, n).into_iter().enumerate() {
        if let Some(p) = w.part(px, py) {
            if !p.intra && i < 5 {
                add(p.motion);
            }
        }
    }
    let two = w.refs.len() > 1;
    if let Some(a) = before(w, x, y, n, 0) {
        let b = if two { before(w, x, y, n, 1) } else { None };
        add(Motion { mv: [a, b.unwrap_or_default()], r: [0, if b.is_some() { 1 } else { -1 }] });
    }
    let zero = [Mv::default(); 2];
    if two {
        add(Motion { mv: zero, r: [0, 1] });
    }
    for r in 0..w.refs.len() as i8 {
        add(Motion { mv: zero, r: [r, -1] });
    }
    // Fill what is left with something that is allowed.
    let from = k;
    for m in out.iter_mut().skip(from) {
        *m = Motion { mv: zero, r: [0, -1] };
    }
    out
}

/// Two likely movements towards one earlier picture.
pub fn nears(w: &Work, x: usize, y: usize, n: usize, r: usize) -> [Mv; 2] {
    let mut out = [Mv::default(); 2];
    let mut k = 0;
    let mut add = |v: Mv| {
        if k == 0 || (k == 1 && out[0] != v) {
            out[k] = v;
            k += 1;
        }
    };
    let now = w.f.time;
    for (px, py) in places(x, y, n) {
        if let Some(p) = w.part(px, py) {
            if !p.intra {
                if let Some(i) = (0..2).find(|&i| p.motion.r[i] == r as i8) {
                    add(p.motion.mv[i]);
                }
            }
        }
    }
    for (px, py) in places(x, y, n) {
        if let Some(p) = w.part(px, py) {
            if !p.intra {
                if let Some(i) = (0..2).find(|&i| p.motion.r[i] >= 0) {
                    add(scale(p.motion.mv[i], now - w.refs[r].time, now - w.refs[p.motion.r[i] as usize].time));
                }
            }
        }
    }
    if let Some(v) = before(w, x, y, n, r) {
        add(v);
    }
    out
}

/* ---- Writing ---- */

pub fn write_split(s: &mut impl Sink, a: &Around, lg: u32, yes: bool) {
    s.bit(split_at(a, lg), yes);
}

pub fn write_qp(s: &mut impl Sink, d: i32) {
    s.bit(QP, d != 0);
    if d != 0 {
        s.bit(QP + 1, d < 0);
        let m = d.unsigned_abs() as usize;
        for i in 1..10 {
            s.bit(QP + 1 + i, m > i);
            if m <= i {
                break;
            }
        }
    }
}

fn write_mv(s: &mut impl Sink, v: Mv) {
    for (k, v) in [v.x, v.y].into_iter().enumerate() {
        let c = MV + k * 20;
        let m = (v as i32).unsigned_abs();
        s.bit(c, m == 0);
        if m > 0 {
            let lg = 31 - m.leading_zeros();
            for i in 0..15 {
                s.bit(c + 1 + i as usize, i == lg);
                if i == lg {
                    break;
                }
            }
            if lg > 0 {
                s.bit(c + 16 + (lg > 2) as usize, m >> (lg - 1) & 1 != 0);
                s.raw(m & ((1 << (lg - 1)) - 1), lg - 1);
            }
            s.raw((v < 0) as u32, 1);
        }
    }
}

pub fn write_block(s: &mut impl Sink, b: &Block, a: &Around, likely: &[u8; 3], n: usize, refs: usize) {
    let lg = n.trailing_zeros() as usize;
    if refs > 0 {
        s.bit(SKIP + a.skip, b.skip);
        if b.skip {
            return write_merge(s, b.merge.unwrap_or(0));
        }
        s.bit(INTRA + a.intra, b.intra);
    }
    if b.intra {
        let at = likely.iter().position(|&m| m == b.mode);
        s.bit(LIKE, at.is_some());
        if let Some(i) = at {
            s.bit(LIKE_AT, i == 0);
            if i > 0 {
                s.bit(LIKE_AT + 1, i == 1);
            }
        } else {
            let v = b.mode as usize - likely.iter().filter(|&&m| m < b.mode).count();
            let mut node = 1;
            for i in (0..5).rev() {
                let bit = v >> i & 1;
                s.bit(MODE + node, bit != 0);
                node = node * 2 + bit;
            }
        }
    } else {
        s.bit(MERGE, b.merge.is_some());
        if let Some(m) = b.merge {
            write_merge(s, m);
        } else {
            let two = b.motion.r[1] >= 0;
            if refs > 1 {
                s.bit(TWO + lg - 3, two);
            }
            for i in 0..1 + two as usize {
                let r = b.motion.r[i] as usize;
                for k in 0..refs - 1 {
                    s.bit(REF + i * 3 + k, r == k);
                    if r == k {
                        break;
                    }
                }
                s.bit(NEAR, b.near[i] == 0);
                write_mv(s, b.mvd[i]);
            }
        }
    }
    if n < 64 {
        s.bit(TINY + lg - 3, b.tiny);
    }
    let (t, count) = pieces(n, b.tiny);
    let ts = t.trailing_zeros() as usize - 2;
    for i in 0..count {
        s.bit(FILLED + ts * 2 + b.intra as usize, b.ends[0][i] > 0);
        write_levels(s, &b.levels[0][i * t * t..], t, b.ends[0][i] as usize, 0);
    }
    if a.formulas && b.intra {
        write_tint(s, b.tint);
    }
    for c in 1..3 {
        s.bit(FILLED + 8 + (c - 1) * (1 + (b.ends[1][0] > 0) as usize), b.ends[c][0] > 0);
        write_levels(s, &b.levels[c], n / 2, b.ends[c][0] as usize, 1);
    }
}

/// A small number: is it nothing, which side of nothing, then a yes for each step away from it. At most 31.
fn write_small(s: &mut impl Sink, c: usize, v: i8) {
    let m = v.unsigned_abs() as usize;
    s.bit(c, m == 0);
    if m > 0 {
        s.bit(c + 1, v < 0);
        for i in 1..31 {
            s.bit(c + 1 + i.min(8), m > i);
            if m <= i {
                break;
            }
        }
    }
}

pub fn write_tint(s: &mut impl Sink, tint: Option<[i8; 2]>) {
    s.bit(TINT, tint.is_some());
    if let Some(t) = tint {
        write_small(s, TINT + 1, t[0]);
        write_small(s, TINT + 11, t[1]);
    }
}

/// What the colour detail costs, for choosing between two ways to guess colour.
pub fn write_colour(s: &mut impl Sink, b: &Block, n: usize) {
    for c in 1..3 {
        s.bit(FILLED + 8 + (c - 1) * (1 + (b.ends[1][0] > 0) as usize), b.ends[c][0] > 0);
        write_levels(s, &b.levels[c], n / 2, b.ends[c][0] as usize, 1);
    }
}

fn write_merge(s: &mut impl Sink, m: u8) {
    for i in 0..MERGES - 1 {
        s.bit(MERGE_AT + i, m as usize == i);
        if m as usize == i {
            break;
        }
    }
}

/// Which chances to use for a number, from the ones already known to its right and below.
#[inline]
pub fn neighbours(mag: &[u8], n: usize, pos: usize) -> usize {
    // `mag` has 2 spare columns and rows, so there is always something there to read.
    let (x, y) = (pos % n, pos / n);
    let s = n + 2;
    let o = y * s + x;
    mag[o + 1] as usize + mag[o + 2] as usize + mag[o + s] as usize + mag[o + 2 * s] as usize + mag[o + s + 1] as usize
}

#[inline]
pub fn some_at(kind: usize, sz: usize, n: usize, pos: usize, around: usize) -> usize {
    let d = pos % n + pos / n;
    let zone = if d == 0 { 0 } else if d < 3 { 1 } else if d < 8 { 2 } else { 3 };
    SOME + (kind * 16 + sz * 4 + zone) * 5 + around.div_ceil(2).min(4)
}

#[inline]
pub fn more_at(kind: usize, pos: usize, around: usize) -> usize {
    MORE + (kind * 2 + (pos == 0) as usize) * 14 + (around.div_ceil(2).min(6)) * 2
}

/// The cost of one number, given what is around it. `last` numbers are known not to be zero.
#[inline]
pub fn write_level(s: &mut impl Sink, kind: usize, sz: usize, n: usize, pos: usize, around: usize, v: i32, last: bool) {
    let m = v.unsigned_abs();
    if !last {
        s.bit(some_at(kind, sz, n, pos, around), m > 0);
    }
    if m == 0 {
        return;
    }
    let c = more_at(kind, pos, around);
    s.bit(c, m > 1);
    if m > 1 {
        s.bit(c + 1, m > 2);
        if m > 2 {
            let c = LOTS + kind * 7 + around.div_ceil(2).min(6);
            let rest = m - 3;
            for i in 0..12 {
                s.bit(c, rest > i);
                if rest <= i {
                    break;
                }
            }
            if rest >= 12 {
                let g = rest - 11;
                let lg = 31 - g.leading_zeros();
                s.raw((1 << lg) - 1, lg);
                s.raw(0, 1);
                s.raw(g & ((1 << lg) - 1), lg);
            }
        }
    }
    s.raw((v < 0) as u32, 1);
}

pub fn write_end(s: &mut impl Sink, kind: usize, sz: usize, end: usize) {
    let lg = 31 - (end as u32).leading_zeros();
    let mut node = 1;
    for i in (0..4).rev() {
        let bit = lg as usize >> i & 1;
        s.bit(LAST + (kind * 4 + sz) * 16 + node, bit != 0);
        node = node * 2 + bit;
    }
    if lg > 0 {
        s.bit(LAST_BIT + kind * 11 + lg as usize, end >> (lg - 1) & 1 != 0);
        s.raw(end as u32 & ((1 << (lg - 1)) - 1), lg - 1);
    }
}

pub fn write_levels(s: &mut impl Sink, levels: &[i16], n: usize, end: usize, kind: usize) {
    if end == 0 {
        return;
    }
    let sz = n.trailing_zeros() as usize - 2;
    write_end(s, kind, sz, end);
    let scan = &tables().scan[sz];
    let mut mag = [0u8; 34 * 34];
    for i in (0..end).rev() {
        let pos = scan[i] as usize;
        let v = levels[pos] as i32;
        write_level(s, kind, sz, n, pos, neighbours(&mag, n, pos), v, i + 1 == end);
        mag[pos / n * (n + 2) + pos % n] = v.unsigned_abs().min(4) as u8;
    }
}

/// The polish for one kind of area.
pub fn write_polish(s: &mut impl Sink, v: &[i32; TAPS]) {
    for (t, &v) in v.iter().enumerate() {
        let c = POLISH + 3 + t * 9;
        let m = v.unsigned_abs();
        s.bit(c, m == 0);
        if m > 0 {
            let lg = 31 - m.leading_zeros();
            for i in 0..5 {
                s.bit(c + 1 + i, i as u32 == lg);
                if i as u32 == lg {
                    break;
                }
            }
            s.raw(m & ((1 << lg) - 1), lg);
            s.bit(c + 7, v < 0);
        }
    }
}

/* ---- Reading ---- */

pub struct Input<'a> {
    pub r: Reader<'a>,
    pub c: &'a mut [Chance],
    /// Room for `levels`.
    pub mag: [u8; 34 * 34],
}

impl Input<'_> {
    #[inline]
    fn bit(&mut self, c: usize) -> bool {
        self.r.bit(&mut self.c[c])
    }
    pub fn split(&mut self, a: &Around, lg: u32) -> bool {
        self.bit(split_at(a, lg))
    }
    pub fn qp(&mut self) -> i32 {
        if !self.bit(QP) {
            return 0;
        }
        let minus = self.bit(QP + 1);
        let mut m = 1;
        while m < 10 && self.bit(QP + 1 + m) {
            m += 1;
        }
        if minus { -(m as i32) } else { m as i32 }
    }
    /// Reads how to polish the picture, if it is polished.
    pub fn polish(&mut self, last: &mut Polish, blocks: usize) -> Option<Vec<bool>> {
        if !self.bit(POLISH) {
            return None;
        }
        if !self.bit(POLISH + 1) {
            for v in last.0.iter_mut() {
                for (t, v) in v.iter_mut().enumerate() {
                    let c = POLISH + 3 + t * 9;
                    *v = 0;
                    if !self.bit(c) {
                        let lg = (0..5).find(|&i| self.bit(c + 1 + i)).unwrap_or(5) as u32;
                        *v = (1 << lg | self.r.raw(lg)) as i32;
                        if self.bit(c + 7) {
                            *v = -*v;
                        }
                    }
                }
            }
        }
        Some((0..blocks).map(|_| self.bit(POLISH + 2)).collect())
    }
    fn mv(&mut self) -> Mv {
        let mut out = [0i16; 2];
        for (k, o) in out.iter_mut().enumerate() {
            let c = MV + k * 20;
            if !self.bit(c) {
                let mut lg = 0;
                while lg < 14 && !self.bit(c + 1 + lg as usize) {
                    lg += 1;
                }
                let mut m = 1i32 << lg;
                if lg > 0 {
                    m |= (self.bit(c + 16 + (lg > 2) as usize) as i32) << (lg - 1);
                    m |= self.r.raw(lg - 1) as i32;
                }
                *o = if self.r.raw(1) != 0 { -m } else { m } as i16;
            }
        }
        Mv { x: out[0], y: out[1] }
    }
    fn small(&mut self, c: usize) -> i8 {
        if self.bit(c) {
            return 0;
        }
        let minus = self.bit(c + 1);
        let mut m = 1;
        while m < 31 && self.bit(c + 1 + m.min(8)) {
            m += 1;
        }
        if minus { -(m as i8) } else { m as i8 }
    }
    fn merge(&mut self) -> usize {
        (0..MERGES - 1).find(|&i| self.bit(MERGE_AT + i)).unwrap_or(MERGES - 1)
    }
    pub fn block(&mut self, w: &Work, x: usize, y: usize, n: usize, b: &mut Block) {
        let lg = n.trailing_zeros() as usize;
        let a = around(w, x, y, lg as u32);
        let refs = w.refs.len();
        b.skip = false;
        b.intra = true;
        b.tiny = false;
        b.ends = [[0; 4]; 3];
        b.motion = Motion::default();
        b.tint = None;
        if refs > 0 {
            if self.bit(SKIP + a.skip) {
                b.skip = true;
                b.intra = false;
                b.motion = merges(w, x, y, n)[self.merge()];
                return;
            }
            b.intra = self.bit(INTRA + a.intra);
        }
        if b.intra {
            let mut l = likely_modes(w, x, y);
            b.mode = if self.bit(LIKE) {
                l[if self.bit(LIKE_AT) { 0 } else if self.bit(LIKE_AT + 1) { 1 } else { 2 }]
            } else {
                let mut node = 1;
                for _ in 0..5 {
                    node = node * 2 + self.bit(MODE + node) as usize;
                }
                let mut v = (node - 32) as u8;
                l.sort_unstable();
                for m in l {
                    v += (v >= m) as u8;
                }
                v
            };
        } else if self.bit(MERGE) {
            b.motion = merges(w, x, y, n)[self.merge()];
        } else {
            let two = refs > 1 && self.bit(TWO + lg - 3);
            for i in 0..1 + two as usize {
                let r = (0..refs - 1).find(|&k| self.bit(REF + i * 3 + k)).unwrap_or(refs - 1);
                let near = nears(w, x, y, n, r)[!self.bit(NEAR) as usize];
                let d = self.mv();
                b.motion.r[i] = r as i8;
                b.motion.mv[i] = Mv { x: near.x.wrapping_add(d.x), y: near.y.wrapping_add(d.y) };
            }
        }
        if n < 64 {
            b.tiny = self.bit(TINY + lg - 3);
        }
        let (t, count) = pieces(n, b.tiny);
        let ts = t.trailing_zeros() as usize - 2;
        b.levels[0].clear();
        b.levels[0].resize(n * n, 0);
        for i in 0..count {
            if self.bit(FILLED + ts * 2 + b.intra as usize) {
                b.ends[0][i] = self.levels(&mut b.levels[0][i * t * t..], t, 0);
            }
        }
        if w.formulas && b.intra && self.bit(TINT) {
            b.tint = Some([self.small(TINT + 1), self.small(TINT + 11)]);
        }
        for c in 1..3 {
            if self.bit(FILLED + 8 + (c - 1) * (1 + (b.ends[1][0] > 0) as usize)) {
                b.levels[c].clear();
                b.levels[c].resize(n * n / 4, 0);
                b.ends[c][0] = self.levels(&mut b.levels[c], n / 2, 1);
            }
        }
    }
    fn levels(&mut self, out: &mut [i16], n: usize, kind: usize) -> u16 {
        let sz = n.trailing_zeros() as usize - 2;
        let mut lg = 0;
        let mut node = 1;
        for _ in 0..4 {
            let bit = self.bit(LAST + (kind * 4 + sz) * 16 + node) as usize;
            lg = lg * 2 + bit;
            node = node * 2 + bit;
        }
        let lg = lg.min(10);
        let mut end = 1usize << lg;
        if lg > 0 {
            end |= (self.bit(LAST_BIT + kind * 11 + lg) as usize) << (lg - 1);
            end |= self.r.raw(lg as u32 - 1) as usize;
        }
        let end = end.min(n * n);
        let scan = &tables().scan[sz];
        self.mag[..(n + 2) * (n + 2)].fill(0);
        for i in (0..end).rev() {
            let pos = scan[i] as usize;
            let near = neighbours(&self.mag, n, pos);
            if i + 1 != end && !self.bit(some_at(kind, sz, n, pos, near)) {
                continue;
            }
            let c = more_at(kind, pos, near);
            let mut m = 1u32;
            if self.bit(c) {
                m = 2;
                if self.bit(c + 1) {
                    m = 3;
                    let c = LOTS + kind * 7 + near.div_ceil(2).min(6);
                    while m < 15 && self.bit(c) {
                        m += 1;
                    }
                    if m == 15 {
                        let mut g = 0;
                        while g < 14 && self.r.raw(1) != 0 {
                            g += 1;
                        }
                        m += (1 << g | self.r.raw(g)) - 1;
                    }
                }
            }
            self.mag[pos / n * (n + 2) + pos % n] = m.min(4) as u8;
            let v = m.min(32767) as i32;
            out[pos] = if self.r.raw(1) != 0 { -v } else { v } as i16;
        }
        end as u16
    }
}
