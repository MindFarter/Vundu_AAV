//! Numbers the encoder and the players must agree on.
use std::sync::OnceLock;

/// 64 * sqrt(2) * cos(j * pi / 64), rounded.
pub const COS: [i32; 33] = [91, 90, 90, 90, 89, 88, 87, 85, 84, 82, 80, 78, 75, 73, 70, 67, 64, 61, 57, 54, 50, 47, 43, 39, 35, 30, 26, 22, 18, 13, 9, 4, 0];
/// The size of one step of detail for each quality number, in sixteenths. It doubles every 7.
pub const STEP: [i32; 64] = [16, 18, 20, 22, 24, 26, 29, 32, 35, 39, 43, 48, 53, 58, 64, 71, 78, 86, 95, 105, 116, 128, 141, 156, 172, 190, 210, 232, 256, 283, 312, 345, 380, 420, 464, 512, 565, 624, 689, 761, 840, 927, 1024, 1131, 1248, 1378, 1522, 1680, 1855, 2048, 2261, 2497, 2756, 3043, 3360, 3710, 4096, 4522, 4993, 5513, 6087, 6720, 7420, 8192];

/// Quarter-pixel movement, 8 pixels wide, for brightness.
pub const LUMA: [[i16; 8]; 4] = [[0, 0, 0, 64, 0, 0, 0, 0], [-1, 4, -10, 58, 17, -5, 1, 0], [-1, 4, -11, 40, 40, -11, 4, -1], [0, 1, -5, 17, 58, -10, 4, -1]];
/// Eighth-pixel movement, 4 pixels wide, for colour.
pub const CHROMA: [[i16; 4]; 8] = [[0, 64, 0, 0], [-2, 58, 10, -2], [-4, 54, 16, -2], [-6, 46, 28, -4], [-4, 36, 36, -4], [-4, 28, 46, -6], [-2, 16, 54, -4], [-2, 10, 58, -2]];
/// How far each slanted guess leans, in 32nds of a pixel for each row. Modes 2 to 34.
pub const ANGLE: [i32; 33] = [32, 26, 21, 17, 13, 9, 5, 2, 0, -2, -5, -9, -13, -17, -21, -26, -32, -26, -21, -17, -13, -9, -5, -2, 0, 2, 5, 9, 13, 17, 21, 26, 32];

pub struct Tables {
    /// dct[log2(n) - 2][k * n + x]
    pub dct: [Vec<i32>; 4],
    /// Diagonal order for each size: position in the block.
    pub scan: [Vec<u16>; 4],
}

pub fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let dct = std::array::from_fn(|s| {
            let n = 4usize << s;
            let mut m = vec![64; n * n];
            for k in 1..n {
                for x in 0..n {
                    let a = k * (2 * x + 1) * (32 / n) % 128;
                    let a = if a > 64 { 128 - a } else { a };
                    m[k * n + x] = if a > 32 { -COS[64 - a] } else { COS[a] };
                }
            }
            m
        });
        let scan = std::array::from_fn(|s| {
            let n = 4usize << s;
            let mut v = Vec::with_capacity(n * n);
            for d in 0..2 * n - 1 {
                for i in 0..=d {
                    let (x, y) = if d % 2 == 0 { (i, d - i) } else { (d - i, i) };
                    if x < n && y < n {
                        v.push((y * n + x) as u16);
                    }
                }
            }
            v
        });
        Tables { dct, scan }
    })
}
