//! Mach-O image loading for the guest: pick the x86_64 slice out of a fat
//! binary, read the load commands, and lay the segments out in guest memory.
//! Reads are done at explicit offsets rather than by mapping the file, so a fat
//! slice needs no separate mapping and a truncated or malformed image fails the
//! read instead of faulting later.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OcerzImage` (loader.h:11).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub entry: u64,
    pub entry_is_unixthread: i32,
    pub mh_gaddr: u64,
    pub vmaddr_lo: u64,
    pub vmaddr_hi: u64,
    pub slide: u64,
    pub is_pie: i32,
    pub path: [c_char; 1024],
}

const _: () = {
    assert!(core::mem::offset_of!(Image, entry) == 0);
    assert!(core::mem::offset_of!(Image, entry_is_unixthread) == 8);
    assert!(core::mem::offset_of!(Image, mh_gaddr) == 16);
    assert!(core::mem::offset_of!(Image, vmaddr_lo) == 24);
    assert!(core::mem::offset_of!(Image, vmaddr_hi) == 32);
    assert!(core::mem::offset_of!(Image, slide) == 40);
    assert!(core::mem::offset_of!(Image, is_pie) == 48);
    assert!(core::mem::offset_of!(Image, path) == 52);
    assert!(core::mem::size_of::<Image>() == 1080);
    assert!(core::mem::align_of::<Image>() == 8);
};

impl Default for Image {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OCERZ_X86_THREAD_STATE64` (src/loader.c:20).
const X86_THREAD_STATE64: u64 = 4u64;

/// C `OCERZ_X86_THREAD_STATE64_RIP_INDEX` (src/loader.c:21).
const X86_THREAD_STATE64_RIP_INDEX: u64 = 16u64;

/// Port of C `swap32` (src/loader.c:23).
fn swap32(v: u32) -> u32 {
    todo!("port swap32")
}

/// Port of C `swap64` (src/loader.c:29).
fn swap64(v: u64) -> u64 {
    todo!("port swap64")
}

/// Port of C `read_exact` (src/loader.c:34).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_exact(fd: i32, buf: *mut c_void, len: usize, off: i64) -> i32 {
    todo!("port read_exact")
}

/// Port of C `select_fat_slice` (src/loader.c:49).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn select_fat_slice(fd: i32, magic: u32, slice_off: *mut u64) -> i32 {
    todo!("port select_fat_slice")
}

/// Port of C `ocerz_load_image` (src/loader.c:88).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn load_image(path: *const c_char, img: *mut Image) -> i32 {
    todo!("port ocerz_load_image")
}
