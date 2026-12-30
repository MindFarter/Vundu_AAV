//! How a .vav file is laid out. See docs/FORMAT.md.
//!
//! header (64 bytes) | sound (Ogg Opus) | groups of pictures | index | details (title, cover, subtitles)

pub const HEAD: usize = 64;
/// Goes up when old players could no longer play new files. Players must go on playing the lower numbers.
/// 2: colour from brightness, HDR, more sound tracks (Vundu_AAV 0.0.6).
pub const VERSION: u8 = 2;

/// What the colours mean.
pub const PLAIN: u8 = 0; // BT.709
pub const HDR_PQ: u8 = 1; // BT.2020 with the PQ curve, as in HDR10
pub const HDR_HLG: u8 = 2; // BT.2020 with the HLG curve, as from many phones and broadcasts

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Info {
    pub w: u16,
    pub h: u16,
    /// PLAIN, HDR_PQ or HDR_HLG.
    pub colour: u8,
    /// Pictures a second, as a fraction.
    pub rate: (u32, u32),
    pub pictures: u32,
    pub index_at: u64,
    pub sound_at: u64,
    pub sound_size: u64,
    /// Title, cover, subtitles and so on. 0 and 0 for none. Players from 0.0.1 ignore these two.
    pub details_at: u64,
    pub details_size: u32,
}

/// One group of pictures. The first needs no other, so playing can start at any group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    pub first: u32,
    pub count: u32,
    pub at: u64,
    pub size: u32,
    pub check: u32,
}

pub fn crc(d: &[u8]) -> u32 {
    static T: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = T.get_or_init(|| std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 != 0 { 0xedb8_8320 ^ c >> 1 } else { c >> 1 })));
    !d.iter().fold(!0, |c, &b| t[((c ^ b as u32) & 255) as usize] ^ c >> 8)
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn u64_at(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}

impl Info {
    pub fn write(&self) -> [u8; HEAD] {
        let mut v = Vec::with_capacity(HEAD);
        v.extend(b"VAV1");
        v.extend([VERSION, self.colour]);
        v.extend((HEAD as u16).to_le_bytes());
        v.extend(self.w.to_le_bytes());
        v.extend(self.h.to_le_bytes());
        v.extend(self.rate.0.to_le_bytes());
        v.extend(self.rate.1.to_le_bytes());
        v.extend(self.pictures.to_le_bytes());
        v.extend(self.index_at.to_le_bytes());
        v.extend(self.sound_at.to_le_bytes());
        v.extend(self.sound_size.to_le_bytes());
        v.extend(self.details_at.to_le_bytes());
        v.extend(self.details_size.to_le_bytes());
        v.resize(HEAD - 4, 0);
        v.extend(crc(&v).to_le_bytes());
        v.try_into().unwrap()
    }
    pub fn read(d: &[u8]) -> Result<Info, &'static str> {
        if d.len() < HEAD || &d[..4] != b"VAV1" {
            return Err("This is not a .vav file.");
        }
        if crc(&d[..HEAD - 4]) != u32_at(d, HEAD - 4) {
            return Err("The start of this file is damaged.");
        }
        if d[4] > VERSION {
            return Err("This file needs a newer AAV Player.");
        }
        let i = Info {
            w: u16::from_le_bytes([d[8], d[9]]),
            h: u16::from_le_bytes([d[10], d[11]]),
            colour: d[5],
            rate: (u32_at(d, 12), u32_at(d, 16)),
            pictures: u32_at(d, 20),
            index_at: u64_at(d, 24),
            sound_at: u64_at(d, 32),
            sound_size: u64_at(d, 40),
            details_at: u64_at(d, 48),
            details_size: u32_at(d, 56),
        };
        let ok = (16..=8192).contains(&i.w) && (16..=8192).contains(&i.h) && i.w % 2 == 0 && i.h % 2 == 0 && i.rate.0 > 0 && i.rate.1 > 0 && i.rate.0 as u64 <= i.rate.1 as u64 * 240 && i.colour <= HDR_HLG;
        if ok && i.index_at > 0 { Ok(i) } else { Err("This file was not finished.") }
    }
}

/// The details are some JSON, then a cover picture (JPEG, PNG or WebP), then a CRC-32 of it all.
pub fn write_details(json: &str, cover: &[u8]) -> Vec<u8> {
    let mut v = b"VDET".to_vec();
    v.extend((json.len() as u32).to_le_bytes());
    v.extend(json.as_bytes());
    v.extend(cover);
    v.extend(crc(&v).to_le_bytes());
    v
}

pub fn read_details(d: &[u8]) -> Option<(&str, &[u8])> {
    let body = d.get(..d.len().checked_sub(4)?)?;
    let n = u32_at(body.get(..8)?, 4) as usize;
    if &body[..4] != b"VDET" || crc(body) != u32_at(d, body.len()) {
        return None;
    }
    Some((std::str::from_utf8(body.get(8..8usize.checked_add(n)?)?).ok()?, &body[8 + n..]))
}

/// How long the index is, from its first 8 bytes.
pub fn index_size(d: &[u8; 8]) -> Option<usize> {
    (&d[..4] == b"VIDX").then(|| u32_at(d, 4) as usize * 24 + 12).filter(|&n| n < 1 << 28)
}

pub fn write_index(g: &[Group]) -> Vec<u8> {
    let mut v = b"VIDX".to_vec();
    v.extend((g.len() as u32).to_le_bytes());
    for g in g {
        v.extend(g.first.to_le_bytes());
        v.extend(g.count.to_le_bytes());
        v.extend(g.at.to_le_bytes());
        v.extend(g.size.to_le_bytes());
        v.extend(g.check.to_le_bytes());
    }
    v.extend(crc(&v).to_le_bytes());
    v
}

pub fn read_index(d: &[u8]) -> Result<Vec<Group>, &'static str> {
    const BAD: &str = "The list of pictures in this file is damaged.";
    if d.len() < 12 || &d[..4] != b"VIDX" || crc(&d[..d.len() - 4]) != u32_at(d, d.len() - 4) || (d.len() - 12) / 24 != u32_at(d, 4) as usize {
        return Err(BAD);
    }
    Ok(d[8..d.len() - 4].chunks_exact(24).map(|g| Group { first: u32_at(g, 0), count: u32_at(g, 4), at: u64_at(g, 8), size: u32_at(g, 16), check: u32_at(g, 20) }).collect())
}

/// A group is each picture's size, then its bytes, in the order they must be decoded.
pub fn pictures(mut d: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let n = u32_at(d.get(..4)?, 0) as usize;
        let p = d.get(4..4usize.checked_add(n)?)?;
        d = &d[4 + n..];
        Some(p)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_comes_back() {
        let i = Info { w: 1920, h: 1080, colour: HDR_PQ, rate: (24000, 1001), pictures: 172_800, index_at: 5_000_000_000, sound_at: 64, sound_size: 90_000_000, details_at: 5_000_900_000, details_size: 1234 };
        let d = i.write();
        assert_eq!(Info::read(&d), Ok(i));
        for k in 0..HEAD {
            let mut bad = d;
            bad[k] ^= 1;
            assert!(Info::read(&bad).is_err());
        }
        assert!(Info::read(&d[..63]).is_err());
        let g = vec![Group { first: 0, count: 129, at: 1 << 40, size: 77, check: 5 }, Group { first: 129, count: 3, at: 9, size: 8, check: 7 }];
        let v = write_index(&g);
        assert_eq!(read_index(&v), Ok(g));
        assert!(read_index(&v[..v.len() - 1]).is_err() && read_index(b"VIDX").is_err());
        assert_eq!(pictures(&[2, 0, 0, 0, 8, 9, 255, 255, 255, 255, 1]).collect::<Vec<_>>(), vec![&[8u8, 9][..]]);
        assert_eq!(index_size(v[..8].try_into().unwrap()), Some(v.len()));
        let mut e = write_details("{\"title\":\"é\"}", b"cover");
        assert_eq!(read_details(&e), Some(("{\"title\":\"é\"}", &b"cover"[..])));
        assert_eq!(read_details(&e[..7]), None);
        e[4] = 255;
        assert_eq!(read_details(&e), None);
        assert_eq!(crc(b"123456789"), 0xcbf4_3926);
    }
}
