//! The decoder for web pages: plain functions that pass numbers and places in memory.
use crate::decoder::Decoder;
use crate::file;

pub struct Player {
    d: Decoder,
    data: Vec<u8>,
    at: usize,
    out: Vec<u8>,
}

#[no_mangle]
pub extern "C" fn vav_new(w: usize, h: usize) -> *mut Player {
    Box::into_raw(Box::new(Player { d: Decoder::new(w, h), data: Vec::new(), at: 0, out: vec![0; w * h * 3 / 2] }))
}

/// Room for one group. Returns where to put it.
///
/// # Safety
/// `p` must come from `vav_new`.
#[no_mangle]
pub unsafe extern "C" fn vav_room(p: *mut Player, n: usize) -> *mut u8 {
    let p = &mut *p;
    p.d.reset();
    p.at = 0;
    p.data.clear();
    p.data.resize(n, 0);
    p.data.as_mut_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn vav_check(p: *const Player) -> u32 {
    file::crc(&(*p).data)
}

/// Makes the next picture. 1: it is in `vav_out`. 0: the group is finished. -1: it is damaged.
///
/// # Safety
/// `p` must come from `vav_new`.
#[no_mangle]
pub unsafe extern "C" fn vav_next(p: *mut Player) -> i32 {
    let p = &mut *p;
    loop {
        if let Some(f) = p.d.next() {
            f.show(p.d.w, p.d.h, &mut p.out);
            return 1;
        }
        let Some(pic) = file::pictures(&p.data[p.at..]).next() else { return 0 };
        p.at += 4 + pic.len();
        let from = p.at - pic.len();
        if p.d.decode(&p.data[from..p.at]).is_err() {
            return -1;
        }
    }
}

/// # Safety
/// `p` must come from `vav_new`.
#[no_mangle]
pub unsafe extern "C" fn vav_out(p: *const Player) -> *const u8 {
    (*p).out.as_ptr()
}
