//! Making the picture: guesses from nearby pixels, guesses from other pictures, and the stored detail.
//! The encoder and every player run exactly this code.
use crate::frame::*;
use crate::tables::*;

pub const TOP: i32 = 1023; // 10-bit pixels

/// The picture being made, and what it can be made from.
pub struct Work {
    pub f: Frame,
    /// Which 4x4 parts are finished, so guesses use only what the player already has.
    pub done: Vec<bool>,
    pub dw: usize,
    pub dh: usize,
    pub refs: Refs,
    /// May blocks be made with formulas? Films from before 0.0.6 never ask.
    pub formulas: bool,
    pub guess: Vec<u16>,
}

impl Work {
    pub fn new(w: usize, h: usize, time: i32, refs: Refs) -> Self {
        let mut f = Frame::new(w, h);
        f.time = time;
        for (i, r) in refs.iter().enumerate() {
            f.ref_times[i] = r.time;
        }
        Work { f, done: vec![false; w / 4 * (h / 4)], dw: w / 4, dh: h / 4, refs, formulas: true, guess: vec![0; 4096] }
    }
    pub fn mark(&mut self, x: usize, y: usize, n: usize, done: bool) {
        for j in y / 4..((y + n) / 4).min(self.dh) {
            let e = ((x + n) / 4).min(self.dw);
            self.done[j * self.dw + x / 4..j * self.dw + e].fill(done);
        }
    }
    /// Is this pixel (in brightness pixels) finished?
    #[inline]
    pub fn ready(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.dw * 4 && (y as usize) < self.dh * 4 && self.done[y as usize / 4 * self.dw + x as usize / 4]
    }
    pub fn part(&self, x: i32, y: i32) -> Option<&Part> {
        self.ready(x, y).then(|| &self.f.parts[y as usize / 8 * self.f.pw + x as usize / 8])
    }
    pub fn set_parts(&mut self, x: usize, y: usize, n: usize, p: Part) {
        for j in 0..n / 8 {
            for i in 0..n / 8 {
                let mut q = p;
                q.edge = (i == 0) as u8 | ((j == 0) as u8) << 1;
                self.f.parts[(y / 8 + j) * self.f.pw + x / 8 + i] = q;
            }
        }
    }
}

/* ---- Guessing from pixels nearby ---- */

pub const FLAT: usize = 1;
pub const SMOOTH: usize = 0;

/// Fills `out` (n x n) with a guess made from the finished pixels above and to the left.
pub fn intra(w: &Work, c: usize, x: usize, y: usize, n: usize, mode: usize, out: &mut [u16]) {
    let sh = (c > 0) as i32; // colour has half the pixels each way
    let p = &w.f.planes[c];
    // Going round the corner: line[0] is the lowest on the left, line[2n] the corner, line[4n] the furthest above.
    let mut line = [0u16; 129];
    let total = 4 * n + 1;
    let step = if c == 0 { 4 } else { 2 };
    let mut have = [false; 129];
    let (xi, yi) = (x as i32, y as i32);
    let mut any = None;
    for k in (0..2 * n).step_by(step) {
        if w.ready((xi - 1) << sh, (yi + k as i32) << sh) {
            for i in k..k + step {
                line[2 * n - 1 - i] = p.px[p.at(x - 1, y + i)];
                have[2 * n - 1 - i] = true;
            }
        }
        if w.ready((xi + k as i32) << sh, (yi - 1) << sh) {
            let o = p.at(x + k, y - 1);
            line[2 * n + 1 + k..2 * n + 1 + k + step].copy_from_slice(&p.px[o..o + step]);
            have[2 * n + 1 + k..2 * n + 1 + k + step].fill(true);
        }
    }
    if w.ready((xi - 1) << sh, (yi - 1) << sh) {
        line[2 * n] = p.px[p.at(x - 1, y - 1)];
        have[2 * n] = true;
    }
    for i in 0..total {
        if have[i] {
            any = Some(line[i]);
            break;
        }
    }
    let mut last = any.unwrap_or(512);
    for i in 0..total {
        if have[i] { last = line[i] } else { line[i] = last }
    }
    let far = |m: usize| (m as i32 - 26).abs().min((m as i32 - 10).abs());
    if c == 0 && mode != FLAT && n >= 8 && (mode == SMOOTH || far(mode) > [7, 1, 0][n.trailing_zeros() as usize - 3]) {
        let old = line;
        for i in 1..total - 1 {
            line[i] = (old[i - 1] + 2 * old[i] + old[i + 1] + 2) >> 2;
        }
    }
    let line = &line[..total];
    let left = |i: usize| line[2 * n - 1 - i] as i32;
    let above = &line[2 * n + 1..];
    match mode {
        SMOOTH => {
            let lg = n.trailing_zeros();
            let (tr, bl) = (above[n] as i32, left(n));
            for j in 0..n {
                let l = left(j);
                for (i, o) in out[j * n..j * n + n].iter_mut().enumerate() {
                    let (i, j, n) = (i as i32, j as i32, n as i32);
                    *o = (((n - 1 - i) * l + (i + 1) * tr + (n - 1 - j) * above[i as usize] as i32 + (j + 1) * bl + n) >> (lg + 1)) as u16;
                }
            }
        }
        FLAT => {
            let sum: i32 = (0..n).map(|i| left(i) + above[i] as i32).sum();
            let v = (sum + n as i32) >> (n.trailing_zeros() + 1);
            out[..n * n].fill(v as u16);
            if c == 0 && n < 32 {
                for i in 1..n {
                    out[i] = ((above[i] as i32 + 3 * v + 2) >> 2) as u16;
                    out[i * n] = ((left(i) + 3 * v + 2) >> 2) as u16;
                }
                out[0] = ((left(0) + 2 * v + above[0] as i32 + 2) >> 2) as u16;
            }
        }
        _ => {
            let upright = mode >= 18;
            let angle = ANGLE[mode - 2];
            // One straight line of pixels to lean along. main[n] is the corner.
            let mut main = [0u16; 97];
            for i in 0..=2 * n {
                main[n + i] = if upright { line[2 * n + i] } else { line[2 * n - i] };
            }
            if angle < 0 {
                let inv = (8192 + (-angle) / 2) / -angle;
                let reach = (n as i32 * -angle) >> 5;
                for k in 1..=reach as usize {
                    let i = ((k as i32 * inv + 128) >> 8) as usize;
                    let i = i.min(2 * n);
                    main[n - k] = if upright { line[2 * n - i] } else { line[2 * n + i] };
                }
            }
            for j in 0..n {
                let t = (j as i32 + 1) * angle;
                let (whole, part) = (t >> 5, t & 31);
                let o = (n as i32 + whole + 1) as usize;
                let src = &main[o..o + n + (part != 0) as usize];
                for i in 0..n {
                    let v = if part == 0 { src[i] } else { (((32 - part) * src[i] as i32 + part * src[i + 1] as i32 + 16) >> 5) as u16 };
                    if upright { out[j * n + i] = v } else { out[i * n + j] = v }
                }
            }
            if angle == 0 && c == 0 && n < 32 {
                let corner = line[2 * n] as i32;
                for i in 0..n {
                    if upright {
                        out[i * n] = (out[i * n] as i32 + ((left(i) - corner) >> 1)).clamp(0, TOP) as u16;
                    } else {
                        out[i] = (out[i] as i32 + ((above[i] as i32 - corner) >> 1)).clamp(0, TOP) as u16;
                    }
                }
            }
        }
    }
}

/* ---- Guessing from other pictures ---- */

/// Copies n x m pixels from a moved place, between pixels if needed, as numbers 16 times as fine.
pub fn fetch(p: &Plane, c: usize, x: usize, y: usize, n: usize, m: usize, mv: Mv, out: &mut [i16]) {
    // The same work for each width, so the computer can do many pixels at once.
    match n {
        4 => fetch_n::<4>(p, c, x, y, m, mv, out),
        8 => fetch_n::<8>(p, c, x, y, m, mv, out),
        16 => fetch_n::<16>(p, c, x, y, m, mv, out),
        32 => fetch_n::<32>(p, c, x, y, m, mv, out),
        _ => fetch_n::<64>(p, c, x, y, m, mv, out),
    }
}

fn fetch_n<const N: usize>(p: &Plane, c: usize, x: usize, y: usize, m: usize, mv: Mv, out: &mut [i16]) {
    let sh = if c == 0 { 2 } else { 3 };
    let mask = (1 << sh) - 1;
    let sx = (x as i32 + (mv.x as i32 >> sh)).clamp(-80, p.w as i32 + 8);
    let sy = (y as i32 + (mv.y as i32 >> sh)).clamp(-80, p.h as i32 + 8);
    let (fx, fy) = ((mv.x & mask) as usize, (mv.y & mask) as usize);
    let o = ((sy + PAD as i32) as usize) * p.stride + (sx + PAD as i32) as usize;
    let out = &mut out.as_chunks_mut::<N>().0[..m];
    if c == 0 {
        lean::<N, 8>(p, o, &LUMA[fx], &LUMA[fy], fx, fy, out);
    } else {
        lean::<N, 4>(p, o, &CHROMA[fx], &CHROMA[fy], fx, fy, out);
    }
}

#[inline(always)]
fn lean<const N: usize, const T: usize>(p: &Plane, o: usize, hx: &[i16; T], hy: &[i16; T], fx: usize, fy: usize, out: &mut [[i16; N]]) {
    let back = T / 2 - 1;
    if fy == 0 {
        for (j, row) in out.iter_mut().enumerate() {
            across(&p.px[o + j * p.stride - back..], hx, fx, row);
        }
        return;
    }
    let mut room = [[0i16; N]; 71];
    let mid = &mut room[..out.len() + T - 1];
    let o = o - back * p.stride;
    for (j, row) in mid.iter_mut().enumerate() {
        across(&p.px[o + j * p.stride - back..], hx, fx, row);
    }
    for (j, row) in out.iter_mut().enumerate() {
        let v: &[[i16; N]; T] = mid[j..j + T].try_into().unwrap();
        for i in 0..N {
            let mut sum = 32;
            for t in 0..T {
                sum += v[t][i] as i32 * hy[t] as i32;
            }
            row[i] = (sum >> 6) as i16;
        }
    }
}

#[inline(always)]
fn across<const N: usize, const T: usize>(src: &[u16], h: &[i16; T], f: usize, out: &mut [i16; N]) {
    if f == 0 {
        let s: &[u16; N] = src[T / 2 - 1..T / 2 - 1 + N].try_into().unwrap();
        for i in 0..N {
            out[i] = (s[i] << 4) as i16;
        }
        return;
    }
    let src = &src[..N + T];
    let v: [&[u16; N]; T] = std::array::from_fn(|t| src[t..t + N].try_into().unwrap());
    for i in 0..N {
        let mut sum = 2;
        for t in 0..T {
            // Pixels have 10 bits, so they fit a signed 16-bit number. Saying so makes the sums quicker.
            sum += v[t][i] as i16 as i32 * h[t] as i32;
        }
        out[i] = (sum >> 2) as i16;
    }
}

/// Where a whole-pixel movement points, or None if it falls between pixels.
fn exact(p: &Plane, c: usize, x: usize, y: usize, mv: Mv) -> Option<usize> {
    let sh = if c == 0 { 2 } else { 3 };
    if (mv.x | mv.y) & ((1 << sh) - 1) != 0 {
        return None;
    }
    let sx = (x as i32 + (mv.x as i32 >> sh)).clamp(-80, p.w as i32 + 8);
    let sy = (y as i32 + (mv.y as i32 >> sh)).clamp(-80, p.h as i32 + 8);
    Some((sy + PAD as i32) as usize * p.stride + (sx + PAD as i32) as usize)
}

/// The colour formula: this block's colour follows its brightness, `tint` eighths as strongly.
pub fn tinted(w: &Work, c: usize, x: usize, y: usize, m: usize, tint: i8, out: &mut [u16]) {
    intra(w, c, x, y, m, FLAT, out);
    if tint == 0 {
        return;
    }
    let p = &w.f.planes[0];
    let mut light = [0i32; 1024];
    let mut sum = 0;
    for j in 0..m {
        let (a, b) = (p.row(x * 2, (y + j) * 2, m * 2), p.row(x * 2, (y + j) * 2 + 1, m * 2));
        for i in 0..m {
            let v = (a[2 * i] + a[2 * i + 1] + b[2 * i] + b[2 * i + 1]) as i32;
            light[j * m + i] = v;
            sum += v;
        }
    }
    let mean = (sum + (m * m / 2) as i32) >> (2 * m.trailing_zeros());
    for (o, &l) in out[..m * m].iter_mut().zip(&light) {
        *o = (*o as i32 + ((tint as i32 * (l - mean) + 16) >> 5)).clamp(0, TOP) as u16;
    }
}

/// The guess for one plane of a block, from one or two earlier pictures.
pub fn inter(refs: &Refs, c: usize, x: usize, y: usize, n: usize, m: &Motion, out: &mut [u16]) {
    // Whole-pixel movements, such as none at all, are common and need no sums.
    let from = |i: usize| {
        let p = &refs[m.r[i] as usize].planes[c];
        exact(p, c, x, y, m.mv[i]).map(|o| (p, o))
    };
    if m.r[1] < 0 {
        if let Some((p, o)) = from(0) {
            for (j, row) in out[..n * n].chunks_exact_mut(n).enumerate() {
                row.copy_from_slice(&p.px[o + j * p.stride..][..n]);
            }
            return;
        }
    } else if let (Some((p, o)), Some((q, k))) = (from(0), from(1)) {
        for (j, row) in out[..n * n].chunks_exact_mut(n).enumerate() {
            for ((o, &a), &b) in row.iter_mut().zip(&p.px[o + j * p.stride..][..n]).zip(&q.px[k + j * q.stride..][..n]) {
                *o = (a + b + 1) >> 1;
            }
        }
        return;
    }
    match n {
        ..=8 => between::<64>(refs, c, x, y, n, m, out),
        16 => between::<256>(refs, c, x, y, n, m, out),
        32 => between::<1024>(refs, c, x, y, n, m, out),
        _ => between::<4096>(refs, c, x, y, n, m, out),
    }
}

/// The same for movements that fall between pixels. `S` is n x n or a little more: wiping more room than that clean takes time.
fn between<const S: usize>(refs: &Refs, c: usize, x: usize, y: usize, n: usize, m: &Motion, out: &mut [u16]) {
    let mut a = [0i16; S];
    fetch(&refs[m.r[0] as usize].planes[c], c, x, y, n, n, m.mv[0], &mut a);
    if m.r[1] >= 0 {
        let mut b = [0i16; S];
        fetch(&refs[m.r[1] as usize].planes[c], c, x, y, n, n, m.mv[1], &mut b);
        for ((o, &a), &b) in out[..n * n].iter_mut().zip(&a).zip(&b) {
            // What does not fit 16 bits is far above the brightest or below the darkest, so nothing is lost by stopping there.
            *o = (a.saturating_add(b).saturating_add(16) >> 5).clamp(0, TOP as i16) as u16;
        }
    } else {
        for (o, &a) in out[..n * n].iter_mut().zip(&a) {
            *o = (a.saturating_add(8) >> 4).clamp(0, TOP as i16) as u16;
        }
    }
}

/* ---- Stored detail ---- */

/// Turns stored numbers back into detail and adds it to the guess already in the picture.
/// `levels` is in reading order (row by row); only the first `reach` rows and columns are used.
pub fn add_detail(p: &mut Plane, x: usize, y: usize, n: usize, levels: &[i16], qp: usize) {
    match n {
        4 => detail::<4, 16>(p, x, y, levels, qp),
        8 => detail::<8, 64>(p, x, y, levels, qp),
        16 => detail::<16, 256>(p, x, y, levels, qp),
        _ => detail::<32, 1024>(p, x, y, levels, qp),
    }
}

/// `S` is N x N.
fn detail<const N: usize, const S: usize>(p: &mut Plane, x: usize, y: usize, levels: &[i16], qp: usize) {
    let n = N;
    let levels = &levels[..S];
    let lg = n.trailing_zeros();
    let m = &tables().dct[lg as usize - 2];
    let step = STEP[qp];
    let (mut mx, mut my) = (0, 0);
    for j in 0..n {
        for i in 0..n {
            if levels[j * n + i] != 0 {
                mx = mx.max(i + 1);
                my = j + 1;
            }
        }
    }
    let mut tmp = [0i32; S];
    for k in 0..my {
        let mut row = [0i32; N];
        for i in 0..mx {
            row[i] = (levels[k * n + i] as i32 * step).clamp(-(1 << 19), (1 << 19) - 1);
        }
        for j in 0..n {
            let h = m[k * n + j];
            for (t, &c) in tmp[j * n..j * n + mx].iter_mut().zip(&row) {
                *t = t.wrapping_add(c * h);
            }
        }
    }
    let shift = 9 + lg;
    for j in 0..n {
        let mut acc = [1i32 << (shift - 1); N];
        for i in 0..mx {
            let c = tmp[j * n + i].wrapping_add(64) >> 7;
            let h: &[i32; N] = m[i * n..i * n + n].try_into().unwrap();
            for j in 0..N {
                acc[j] = acc[j].wrapping_add(c.wrapping_mul(h[j]));
            }
        }
        for (o, &a) in p.row_mut(x, y + j, n).iter_mut().zip(acc.iter()) {
            *o = (*o as i32 + (a >> shift)).clamp(0, TOP) as u16;
        }
    }
}

pub fn put(p: &mut Plane, x: usize, y: usize, n: usize, src: &[u16]) {
    for j in 0..n {
        p.row_mut(x, y + j, n).copy_from_slice(&src[j * n..j * n + n]);
    }
}
