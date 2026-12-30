//! Pictures, and what the player remembers about each 8x8 part of one.
use std::rc::Rc;

/// Extra pixels around each picture, copied from its edge, so movement can reach outside.
pub const PAD: usize = 96;

#[derive(Clone, Default)]
pub struct Plane {
    pub w: usize,
    pub h: usize,
    pub stride: usize,
    pub px: Vec<u16>,
}

impl Plane {
    pub fn new(w: usize, h: usize) -> Self {
        let stride = w + 2 * PAD;
        Plane { w, h, stride, px: vec![512; stride * (h + 2 * PAD)] }
    }
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> usize {
        (y + PAD) * self.stride + PAD + x
    }
    #[inline]
    pub fn row(&self, x: usize, y: usize, n: usize) -> &[u16] {
        let o = self.at(x, y);
        &self.px[o..o + n]
    }
    #[inline]
    pub fn row_mut(&mut self, x: usize, y: usize, n: usize) -> &mut [u16] {
        let o = self.at(x, y);
        &mut self.px[o..o + n]
    }
    pub fn pad(&mut self) {
        for y in 0..self.h {
            let o = self.at(0, y);
            let (l, r) = (self.px[o], self.px[o + self.w - 1]);
            self.px[o - PAD..o].fill(l);
            self.px[o + self.w..o + self.w + PAD].fill(r);
        }
        let s = self.stride;
        let (first, last) = (PAD * s, (PAD + self.h - 1) * s);
        for y in 0..PAD {
            self.px.copy_within(first..first + s, y * s);
            self.px.copy_within(last..last + s, (PAD + self.h + y) * s);
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Mv {
    pub x: i16,
    pub y: i16,
}

/// Where a block is copied from. `r` holds places in the frame's list of earlier pictures, or -1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Motion {
    pub mv: [Mv; 2],
    pub r: [i8; 2],
}

impl Default for Motion {
    fn default() -> Self {
        Motion { mv: [Mv::default(); 2], r: [-1, -1] }
    }
}

/// What is known about one 8x8 part.
#[derive(Clone, Copy, Default)]
pub struct Part {
    pub motion: Motion,
    pub intra: bool,
    pub skip: bool,
    pub filled: bool, // has stored detail
    pub mode: u8,
    pub size: u8, // log2
    pub qp: u8,
    pub edge: u8, // bit 0: a block starts at its left, bit 1: at its top
}

pub struct Frame {
    pub planes: [Plane; 3],
    pub parts: Vec<Part>,
    pub pw: usize,
    pub time: i32,
    /// The times of the pictures this one was made from, for guessing movement later.
    pub ref_times: [i32; 4],
}

impl Frame {
    pub fn new(w: usize, h: usize) -> Self {
        Frame { planes: [Plane::new(w, h), Plane::new(w / 2, h / 2), Plane::new(w / 2, h / 2)], parts: vec![Part::default(); w / 8 * (h / 8)], pw: w / 8, time: 0, ref_times: [0; 4] }
    }
}

pub type Refs = Vec<Rc<Frame>>;

/// A fixed pattern that hides the steps between shades when 10-bit pixels become 8-bit.
const SPREAD: [[u16; 4]; 2] = [[0, 2, 0, 2], [3, 1, 3, 1]];

impl Frame {
    /// Writes the picture with all its 10 bits, two bytes a pixel, the lower one first. For HDR.
    pub fn show_deep(&self, w: usize, h: usize, out: &mut [u8]) {
        let mut out = out.as_chunks_mut::<2>().0.iter_mut();
        for (c, p) in self.planes.iter().enumerate() {
            let sh = (c > 0) as usize;
            for y in 0..h >> sh {
                for (&v, o) in p.row(0, y, w >> sh).iter().zip(&mut out) {
                    *o = v.to_le_bytes();
                }
            }
        }
    }
    /// Writes the picture as 8-bit 4:2:0, w x h, without the padding.
    pub fn show(&self, w: usize, h: usize, out: &mut [u8]) {
        let mut out = out;
        for (c, p) in self.planes.iter().enumerate() {
            let sh = (c > 0) as usize;
            let (w, h) = (w >> sh, h >> sh);
            let (now, rest) = out.split_at_mut(w * h);
            for (y, row) in now.chunks_exact_mut(w).enumerate() {
                let add: [u16; 16] = std::array::from_fn(|i| SPREAD[y % 2][i % 4]);
                let (many, rest) = row.as_chunks_mut::<16>();
                let (from, last) = p.row(0, y, w).as_chunks::<16>();
                for (o, s) in many.iter_mut().zip(from) {
                    for i in 0..16 {
                        o[i] = ((s[i] + add[i]) >> 2).min(255) as u8;
                    }
                }
                for ((o, s), a) in rest.iter_mut().zip(last).zip(add) {
                    *o = ((s + a) >> 2).min(255) as u8;
                }
            }
            out = rest;
        }
    }
}
