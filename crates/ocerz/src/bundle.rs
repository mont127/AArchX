//! Application bundles (include/ocerz/bundle.h): a bundle's executable and the strings of its Info.plist, which is
//! XML or a binary property list.  main.c runs the executable of a bundle it is given; ocerz -report (report.c)
//! names the bundle's identifier and versions.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// Port of C `bplist_be` (src/bundle.c:15).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bplist_be(p: *const u8, size: u32) -> u64 {
    todo!("port bplist_be")
}

/// C `Bplist` (bundle.c:23).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Bplist {
    pub buf: *const u8,
    pub len: usize,
    pub off_size: u32,
    pub ref_size: u32,
    pub nobj: u64,
    pub table: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(Bplist, buf) == 0);
    assert!(core::mem::offset_of!(Bplist, len) == 8);
    assert!(core::mem::offset_of!(Bplist, off_size) == 16);
    assert!(core::mem::offset_of!(Bplist, ref_size) == 20);
    assert!(core::mem::offset_of!(Bplist, nobj) == 24);
    assert!(core::mem::offset_of!(Bplist, table) == 32);
    assert!(core::mem::size_of::<Bplist>() == 40);
    assert!(core::mem::align_of::<Bplist>() == 8);
};

impl Default for Bplist {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `bplist_object` (src/bundle.c:31).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bplist_object(b: *const Bplist, i: u64) -> usize {
    todo!("port bplist_object")
}

/// Port of C `bplist_count` (src/bundle.c:44).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bplist_count(b: *const Bplist, pos: *mut usize, count: *mut u64) -> i32 {
    todo!("port bplist_count")
}

/// Port of C `bplist_ascii` (src/bundle.c:63).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bplist_ascii(b: *const Bplist, pos: usize, out: *mut c_char, n: usize) -> i32 {
    todo!("port bplist_ascii")
}

/// Port of C `bplist_string` (src/bundle.c:84).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bplist_string(buf: *const u8, len: usize, key: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port bplist_string")
}

/// Port of C `ocerz_bundle_plist` (src/bundle.c:109).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bundle_plist(dir: *const c_char, key: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port ocerz_bundle_plist")
}

/// Port of C `ocerz_bundle_executable` (src/bundle.c:132).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bundle_executable(dir: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port ocerz_bundle_executable")
}
