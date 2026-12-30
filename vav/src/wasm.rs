//! The decoder for web pages: plain functions that pass numbers and places in memory.
use crate::decoder::Decoder;
use crate::file;

pub struct Player {
    d: Decoder,
    data: Vec<u8>,
    at: usize,
    out: Vec<u8>,
    deep: bool,
    /// Pictures this many levels deep are left out.
    top: u8,
}

#[no_mangle]
/// `deep`: give back 10-bit pixels, two bytes each, for HDR.
pub extern "C" fn vav_new(w: usize, h: usize, deep: bool) -> *mut Player {
    Box::into_raw(Box::new(Player { d: Decoder::new(w, h), data: Vec::new(), at: 0, out: vec![0; w * h * 3 / 2 * (1 + deep as usize)], deep, top: 255 }))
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
    p.top = 255;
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
            if p.deep { f.show_deep(p.d.w, p.d.h, &mut p.out) } else { f.show(p.d.w, p.d.h, &mut p.out) }
            return 1;
        }
        let Some(pic) = file::pictures(&p.data[p.at..]).next() else { return 0 };
        p.at += 4 + pic.len();
        let from = p.at - pic.len();
        if p.top < 255 {
            match p.d.leave_out(&p.data[from..p.at], &mut p.top) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(_) => return -1,
            }
        }
        if p.d.decode(&p.data[from..p.at]).is_err() {
            return -1;
        }
    }
}

/// For slow computers: from here to the end of the group, leave out pictures this many levels deep. It can only go lower.
///
/// # Safety
/// `p` must come from `vav_new`.
#[no_mangle]
pub unsafe extern "C" fn vav_top(p: *mut Player, top: u8) {
    (*p).top = (*p).top.min(top.max(1));
}

/// How many bytes of the group are still to come.
///
/// # Safety
/// `p` must come from `vav_new`.
#[no_mangle]
pub unsafe extern "C" fn vav_left(p: *const Player) -> usize {
    (*p).data.len() - (*p).at
}

/// Which picture of the group is in `vav_out`.
///
/// # Safety
/// `p` must come from `vav_new`.
#[no_mangle]
pub unsafe extern "C" fn vav_time(p: *const Player) -> i32 {
    (*p).d.time()
}

/// # Safety
/// `p` must come from `vav_new`.
#[no_mangle]
pub unsafe extern "C" fn vav_out(p: *const Player) -> *const u8 {
    (*p).out.as_ptr()
}
