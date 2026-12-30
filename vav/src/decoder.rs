//! Turns stored pictures back into pictures.
use crate::block::*;
use crate::entropy::*;
use crate::filter;
use crate::frame::*;
use crate::syntax::*;
use std::collections::BTreeMap;
use std::rc::Rc;

pub const SLOTS: usize = 8;
pub const LEVELS: usize = 8;

/// The few bytes in front of each picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub key: bool,
    /// Formulas may be used in this picture. Films from before 0.0.6 never say so.
    pub formulas: bool,
    pub level: u8,
    pub qp: u8,
    pub time: u16,
    /// Which slot to keep this picture in, or 255.
    pub keep: u8,
    pub refs: Vec<u8>,
}

impl Header {
    pub fn write(&self) -> Vec<u8> {
        let mut v = vec![self.key as u8 | (self.refs.len() as u8) << 1 | self.level << 4 | (self.formulas as u8) << 7, self.qp];
        v.extend(self.time.to_le_bytes());
        v.push(self.keep);
        v.extend(&self.refs);
        v
    }
    pub fn read(d: &[u8]) -> Option<(Header, &[u8])> {
        let n = (*d.first()? >> 1 & 7) as usize;
        let h = Header { key: d[0] & 1 != 0, formulas: d[0] & 128 != 0, level: d[0] >> 4 & 7, qp: *d.get(1)?, time: u16::from_le_bytes([*d.get(2)?, *d.get(3)?]), keep: *d.get(4)?, refs: d.get(5..5 + n)?.to_vec() };
        let ok = n <= 4 && h.key == (n == 0) && (h.level as usize) < LEVELS && h.qp < 64 && (h.keep == 255 || (h.keep as usize) < SLOTS) && h.refs.iter().all(|&r| (r as usize) < SLOTS);
        ok.then_some((h, &d[5 + n..]))
    }
}

pub struct Decoder {
    pub w: usize,
    pub h: usize,
    slots: [Option<Rc<Frame>>; SLOTS],
    chances: Vec<Vec<Chance>>,
    polish: [filter::Polish; LEVELS],
    /// Finished pictures waiting for their turn to be shown.
    waiting: BTreeMap<i32, Rc<Frame>>,
    next: i32,
    /// Pictures that were left out, so nobody waits for them.
    gone: std::collections::BTreeSet<i32>,
}

#[derive(Debug, PartialEq)]
pub struct Damaged;

pub fn padded(v: usize) -> usize {
    v.div_ceil(8) * 8
}

pub fn fresh_chances() -> Vec<Vec<Chance>> {
    let t = &crate::learned::LEARNED;
    (0..LEVELS).map(|l| t[l.min(t.len() - 1)].iter().map(|&p| Chance::from_learned(p)).chain(std::iter::repeat_n(Chance::default(), CHANCES - OLD_CHANCES)).collect()).collect()
}

impl Decoder {
    /// Width and height as shown. Inside, both are rounded up to a multiple of 8.
    pub fn new(w: usize, h: usize) -> Self {
        Decoder { w, h, slots: Default::default(), chances: fresh_chances(), polish: Default::default(), waiting: BTreeMap::new(), next: 0, gone: Default::default() }
    }
    /// What it has learned, for making the list new files start from.
    pub fn learned(&self) -> &[Vec<Chance>] {
        &self.chances
    }
    /// Forget everything, ready for a new group of pictures.
    pub fn reset(&mut self) {
        *self = Decoder::new(self.w, self.h);
    }
    /// Leaves out a picture that is `top` levels deep or more, for computers that are too slow. True if it was left out.
    /// Each level learns from its own pictures. So once some are left out, that level has to stay out until the next group.
    pub fn leave_out(&mut self, data: &[u8], top: &mut u8) -> Result<bool, Damaged> {
        let (h, _) = Header::read(data).ok_or(Damaged)?;
        if h.level < *top && h.refs.iter().all(|&r| self.slots[r as usize].is_some()) {
            return Ok(false);
        }
        *top = h.level.min(*top);
        if h.keep != 255 {
            self.slots[h.keep as usize] = None;
        }
        if self.gone.len() < 64 {
            self.gone.insert(h.time as i32);
        }
        Ok(true)
    }
    pub fn decode(&mut self, data: &[u8]) -> Result<(), Damaged> {
        let (h, body) = Header::read(data).ok_or(Damaged)?;
        if h.key {
            self.chances = fresh_chances();
            self.polish = Default::default();
        }
        let refs = h.refs.iter().map(|&r| self.slots[r as usize].clone()).collect::<Option<Refs>>().ok_or(Damaged)?;
        let (w, ht) = (padded(self.w), padded(self.h));
        let mut work = Work::new(w, ht, h.time as i32, refs);
        work.formulas = h.formulas;
        let mut input = Input { r: Reader::new(body), c: &mut self.chances[h.level as usize], mag: [0; 34 * 34] };
        let mut b = Block::default();
        let mut qp = h.qp as i32;
        for y in (0..ht).step_by(BIG) {
            for x in (0..w).step_by(BIG) {
                qp = (qp + input.qp()).clamp(0, 63);
                tree(&mut input, &mut work, x, y, BIG, qp as u8, &mut b);
                if input.r.ran_out() {
                    return Err(Damaged);
                }
            }
        }
        let last = &mut self.polish[h.level as usize];
        let on = input.polish(last, w.div_ceil(BIG) * ht.div_ceil(BIG));
        let mut f = work.f;
        filter::smooth(&mut f);
        if let Some(on) = on {
            f.planes[0].pad();
            let mut made = f.planes[0].clone();
            filter::polish(&f.planes[0], &mut made, &filter::kinds(&f.planes[0], |i| on[i]), last, filter::clip(h.qp as usize), &on);
            f.planes[0] = made;
        }
        if h.keep != 255 {
            f.planes.iter_mut().for_each(Plane::pad);
        }
        let f = Rc::new(f);
        if h.keep != 255 {
            self.slots[h.keep as usize] = Some(f.clone());
        }
        if self.waiting.len() < 64 {
            self.waiting.insert(h.time as i32, f);
        }
        Ok(())
    }
    /// The next picture in showing order, once it is ready.
    pub fn next(&mut self) -> Option<Rc<Frame>> {
        while self.gone.remove(&self.next) {
            self.next += 1;
        }
        let f = self.waiting.remove(&self.next)?;
        self.next += 1;
        Some(f)
    }
    /// Which picture of the group the last one from `next` was.
    pub fn time(&self) -> i32 {
        self.next - 1
    }
}

fn tree(i: &mut Input, w: &mut Work, x: usize, y: usize, n: usize, qp: u8, b: &mut Block) {
    let (pw, ph) = (w.dw * 4, w.dh * 4);
    if x >= pw || y >= ph {
        return;
    }
    let lg = n.trailing_zeros();
    let split = n > 8 && (x + n > pw || y + n > ph || i.split(&around(w, x, y, lg), lg));
    if split {
        let m = n / 2;
        for (dx, dy) in [(0, 0), (m, 0), (0, m), (m, m)] {
            tree(i, w, x + dx, y + dy, m, qp, b);
        }
    } else {
        i.block(w, x, y, n, b);
        make(w, x, y, n, b, qp);
    }
}

/// Makes one block of the picture. The encoder uses this too.
pub fn make(w: &mut Work, x: usize, y: usize, n: usize, b: &Block, qp: u8) {
    // Kept from block to block: wiping it clean each time takes longer than the small blocks themselves.
    let mut guess = std::mem::take(&mut w.guess);
    let filled = b.ends.iter().flatten().any(|&e| e > 0);
    w.set_parts(x, y, n, Part { motion: b.motion, intra: b.intra, skip: b.skip, filled, mode: b.mode, size: n.trailing_zeros() as u8, qp, edge: 0 });
    let (t, count) = pieces(n, b.tiny);
    if !b.intra {
        for c in 0..3 {
            let sh = (c > 0) as usize;
            inter(&w.refs, c, x >> sh, y >> sh, n >> sh, &b.motion, &mut guess);
            put(&mut w.f.planes[c], x >> sh, y >> sh, n >> sh, &guess);
        }
    }
    for i in 0..count {
        let (px, py) = (x + i % 2 * t, y + i / 2 * t);
        if b.intra {
            intra(w, 0, px, py, t, b.mode as usize, &mut guess);
            put(&mut w.f.planes[0], px, py, t, &guess);
        }
        if b.ends[0][i] > 0 {
            add_detail(&mut w.f.planes[0], px, py, t, &b.levels[0][i * t * t..], qp as usize);
        }
        w.mark(px, py, t, true);
    }
    for c in 1..3 {
        let (cx, cy, m) = (x / 2, y / 2, n / 2);
        if b.intra {
            // Colour must not see this block's own brightness as finished neighbours: it only looks outside it.
            match b.tint {
                Some(t) => tinted(w, c, cx, cy, m, t[c - 1], &mut guess),
                None => intra(w, c, cx, cy, m, b.mode as usize, &mut guess),
            }
            put(&mut w.f.planes[c], cx, cy, m, &guess);
        }
        if b.ends[c][0] > 0 {
            add_detail(&mut w.f.planes[c], cx, cy, m, &b.levels[c], qp as usize);
        }
    }
    w.guess = guess;
}
