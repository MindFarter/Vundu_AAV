//! Two finishing touches. First the joins between blocks are smoothed, more where the picture is coarse and never
//! across a real edge. Then the picture is polished: a small correction, worked out by the encoder for each kind of area.
use crate::block::TOP;
use crate::frame::*;
use crate::tables::STEP;

/// How strongly a join needs smoothing: 0 no, 1 a little, 2 where a block was guessed from its neighbours.
fn strength(a: &Part, b: &Part) -> u8 {
    if a.intra || b.intra {
        return 2;
    }
    if a.filled || b.filled {
        return 1;
    }
    let (m, n) = (&a.motion, &b.motion);
    let far = |p: Mv, q: Mv| (p.x as i32 - q.x as i32).abs() >= 4 || (p.y as i32 - q.y as i32).abs() >= 4;
    let same = |i: usize, j: usize| m.r[i] == n.r[j] && (m.r[i] < 0 || !far(m.mv[i], n.mv[j]));
    !((same(0, 0) && same(1, 1)) || (same(0, 1) && same(1, 0))) as u8
}

/// The two limits, in 10-bit pixels: how different the sides may be, and how far a pixel may move.
fn limits(qp: usize, bs: u8) -> (i32, i32) {
    let step = STEP[qp.min(63)]; // sixteenths
    let beta = (step / 17 - 6).clamp(0, 256);
    let tc = (step * if bs == 2 { 3 } else { 2 } / 160 - 1).clamp(0, 96);
    (beta, tc)
}

fn luma(px: &mut [u16], o: usize, across: usize, along: usize, beta: i32, tc: i32) {
    let g = |px: &[u16], k: usize, i: isize| px[(o + k * along).wrapping_add_signed(i * across as isize)] as i32;
    let bend = |px: &[u16], k: usize| ((g(px, k, -3) - 2 * g(px, k, -2) + g(px, k, -1)).abs(), (g(px, k, 2) - 2 * g(px, k, 1) + g(px, k, 0)).abs());
    let (p0, q0) = bend(px, 0);
    let (p3, q3) = bend(px, 3);
    if p0 + q0 + p3 + q3 >= beta {
        return;
    }
    let calm = |px: &[u16], k: usize, d: i32| {
        2 * d < beta >> 2 && (g(px, k, -4) - g(px, k, -1)).abs() + (g(px, k, 0) - g(px, k, 3)).abs() < beta >> 3 && (g(px, k, -1) - g(px, k, 0)).abs() < (5 * tc + 1) >> 1
    };
    let strong = calm(px, 0, p0 + q0) && calm(px, 3, p3 + q3);
    let side = (beta + (beta >> 1)) >> 3;
    let (dp, dq) = (p0 + p3 < side, q0 + q3 < side);
    for k in 0..4 {
        let v: [i32; 8] = std::array::from_fn(|i| g(px, k, i as isize - 4));
        let [p3, p2, p1, p0, q0, q1, q2, q3] = v;
        let mut set = |i: isize, x: i32| px[(o + k * along).wrapping_add_signed(i * across as isize)] = x.clamp(0, TOP) as u16;
        if strong {
            let c = |x: i32, old: i32| x.clamp(old - 2 * tc, old + 2 * tc);
            set(-1, c((p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3, p0));
            set(-2, c((p2 + p1 + p0 + q0 + 2) >> 2, p1));
            set(-3, c((2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3, p2));
            set(0, c((p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3, q0));
            set(1, c((p0 + q0 + q1 + q2 + 2) >> 2, q1));
            set(2, c((p0 + q0 + q1 + 3 * q2 + 2 * q3 + 4) >> 3, q2));
        } else {
            let d = (9 * (q0 - p0) - 3 * (q1 - p1) + 8) >> 4;
            if d.abs() < 10 * tc {
                let d = d.clamp(-tc, tc);
                set(-1, p0 + d);
                set(0, q0 - d);
                if dp {
                    set(-2, p1 + ((((p2 + p0 + 1) >> 1) - p1 + d) >> 1).clamp(-(tc >> 1), tc >> 1));
                }
                if dq {
                    set(1, q1 + ((((q2 + q0 + 1) >> 1) - q1 - d) >> 1).clamp(-(tc >> 1), tc >> 1));
                }
            }
        }
    }
}

fn colour(px: &mut [u16], o: usize, across: usize, along: usize, tc: i32) {
    for k in 0..4 {
        let o = o + k * along;
        let [p1, p0, q0, q1] = [px[o - 2 * across], px[o - across], px[o], px[o + across]].map(|v| v as i32);
        let d = ((((q0 - p0) * 4) + p1 - q1 + 4) >> 3).clamp(-tc, tc);
        px[o - across] = (p0 + d).clamp(0, TOP) as u16;
        px[o] = (q0 - d).clamp(0, TOP) as u16;
    }
}

pub fn smooth(f: &mut Frame) {
    let (pw, ph) = (f.pw, f.planes[0].h / 8);
    for down in [false, true] {
        for y in 0..ph {
            for x in 0..pw {
                if (if down { y } else { x }) == 0 {
                    continue;
                }
                let b = f.parts[y * pw + x];
                if b.edge & (1 + down as u8) == 0 {
                    continue;
                }
                let a = f.parts[if down { (y - 1) * pw + x } else { y * pw + x - 1 }];
                let bs = strength(&a, &b);
                if bs == 0 {
                    continue;
                }
                let (beta, tc) = limits((a.qp as usize + b.qp as usize).div_ceil(2), bs);
                if tc == 0 {
                    continue;
                }
                let p = &mut f.planes[0];
                let s = p.stride;
                let o = p.at(x * 8, y * 8);
                let (across, along) = if down { (s, 1) } else { (1, s) };
                luma(&mut p.px, o, across, along, beta, tc);
                luma(&mut p.px, o + 4 * along, across, along, beta, tc);
                if bs == 2 && (if down { y } else { x }) % 2 == 0 {
                    for p in &mut f.planes[1..] {
                        let s = p.stride;
                        let o = p.at(x * 4, y * 4);
                        let (across, along) = if down { (s, 1) } else { (1, s) };
                        colour(&mut p.px, o, across, along, tc);
                    }
                }
            }
        }
    }
}

/* ---- Polish ---- */

pub const TAPS: usize = 6;
/// Five amounts of detail, times three directions.
pub const KINDS: usize = 15;
const REACH: [(isize, isize); TAPS] = [(1, 0), (0, 1), (2, 0), (0, 2), (1, 1), (-1, 1)];

/// For each kind of area, how much to borrow from the pixels around, in 128ths.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Polish(pub [[i32; TAPS]; KINDS]);

/// Pixels further off than this are across an edge, so they count no more than this.
pub fn clip(qp: usize) -> i32 {
    (STEP[qp] / 10).max(4)
}

#[inline]
pub fn taps(px: &[u16], o: usize, stride: usize, c: i32, t: usize, clip: i32) -> i32 {
    let d = REACH[t].1 * stride as isize + REACH[t].0;
    let (a, b) = (px[o.wrapping_add_signed(d)] as i32, px[o.wrapping_add_signed(-d)] as i32);
    (a - c).clamp(-clip, clip) + (b - c).clamp(-clip, clip)
}

/// Sorts each 8x8 area by how much detail it has, and which way it runs. Only in the 64x64 blocks that are on. The picture must be padded.
pub fn kinds(p: &Plane, on: impl Fn(usize) -> bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(p.w / 8 * (p.h / 8));
    for y in (0..p.h).step_by(8) {
        for x in (0..p.w).step_by(8) {
            if !on(y / 64 * p.w.div_ceil(64) + x / 64) {
                out.push(0);
                continue;
            }
            let (mut across, mut down) = (0i32, 0i32);
            for j in (0..8).step_by(2) {
                let o = p.at(x, y + j);
                let (row, up, under) = (&p.px[o - 1..o + 9], &p.px[o - p.stride..o - p.stride + 8], &p.px[o + p.stride..o + p.stride + 8]);
                for i in 0..8 {
                    let c = 2 * row[i + 1] as i32;
                    across += (c - row[i] as i32 - row[i + 2] as i32).abs();
                    down += (c - up[i] as i32 - under[i] as i32).abs();
                }
            }
            let busy = match across + down { 0..=63 => 0, 64..=191 => 1, 192..=575 => 2, 576..=1727 => 3, _ => 4 };
            let way = if across > 2 * down { 1 } else if down > 2 * across { 2 } else { 0 };
            out.push(busy * 3 + way);
        }
    }
    out
}

/// Polishes the 64x64 blocks that are on. `from` must be padded.
pub fn polish(from: &Plane, to: &mut Plane, kinds: &[u8], pol: &Polish, clip: i32, on: &[bool]) {
    let s = from.stride;
    let bw = from.w.div_ceil(64);
    let near = clip as i16;
    for y in (0..from.h).step_by(8) {
        for x in (0..from.w).step_by(8) {
            let v = &pol.0[kinds[y / 8 * (from.w / 8) + x / 8] as usize];
            if !on[y / 64 * bw + x / 64] || v.iter().all(|&v| v == 0) {
                continue;
            }
            for j in 0..8 {
                let o = from.at(x, y + j);
                let c: &[u16; 8] = from.px[o..o + 8].try_into().unwrap();
                let mut acc = [64i32; 8];
                for t in 0..TAPS {
                    if v[t] == 0 {
                        continue;
                    }
                    let d = REACH[t].1 * s as isize + REACH[t].0;
                    let (oa, ob) = (o.wrapping_add_signed(d), o.wrapping_add_signed(-d));
                    let a: &[u16; 8] = from.px[oa..oa + 8].try_into().unwrap();
                    let b: &[u16; 8] = from.px[ob..ob + 8].try_into().unwrap();
                    for i in 0..8 {
                        // These fit 16 bits, and saying so makes the sums quicker.
                        let m = c[i] as i16;
                        acc[i] += v[t] as i16 as i32 * ((a[i] as i16 - m).clamp(-near, near) + (b[i] as i16 - m).clamp(-near, near)) as i32;
                    }
                }
                let out: &mut [u16; 8] = (&mut to.px[o..o + 8]).try_into().unwrap();
                for i in 0..8 {
                    out[i] = (c[i] as i32 + (acc[i] >> 7)).clamp(0, TOP) as u16;
                }
            }
        }
    }
}
