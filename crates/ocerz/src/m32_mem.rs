//! m32's window memory (include/ocerz/m32.h).
//!
//! m32_static_alloc hands out zeroed guest memory that lives for the whole run (data import variables, pooled
//! strings, per-image tables); it grows in 1 MB chunks from the window's arena.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

// TODO(port): initializer at src/m32_mem.c:17
/// C `static pthread_mutex_t g_static_lock` (src/m32_mem.c:17).
static G_STATIC_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `Pool` (m32_mem.c:18).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Pool {
    pub next: u32,
    pub end: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Pool, next) == 0);
    assert!(core::mem::offset_of!(Pool, end) == 4);
    assert!(core::mem::size_of::<Pool>() == 8);
    assert!(core::mem::align_of::<Pool>() == 4);
};

impl Default for Pool {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Pool g_data` (src/m32_mem.c:19).
static G_DATA: crate::util::RacyCell<Pool> =
    // SAFETY: all-zero bytes are a valid `Pool`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Pool g_code` (src/m32_mem.c:19).
static G_CODE: crate::util::RacyCell<Pool> =
    // SAFETY: all-zero bytes are a valid `Pool`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_map` (src/m32_mem.c:23).
pub fn m32_map(n: u64) -> u32 {
    todo!("port m32_map")
}

/// Port of C `pool_alloc` (src/m32_mem.c:33).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pool_alloc(p: *mut Pool, size: u32, align: u32) -> u32 {
    todo!("port pool_alloc")
}

/// Port of C `m32_static_alloc` (src/m32_mem.c:56).
pub fn m32_static_alloc(size: u32, align: u32) -> u32 {
    todo!("port m32_static_alloc")
}

/// Port of C `m32_static_code` (src/m32_mem.c:60).
pub fn m32_static_code(size: u32) -> u32 {
    todo!("port m32_static_code")
}

/// C `static uint8_t[32768] g_heap_map` (src/m32_mem.c:67).
static G_HEAP_MAP: crate::util::RacyCell<[u8; 32768]> =
    // SAFETY: all-zero bytes are a valid `[u8; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `in_heap` (src/m32_mem.c:69).
fn in_heap(g: u32) -> i32 {
    todo!("port in_heap")
}

/// Port of C `heap_mark` (src/m32_mem.c:70).
fn heap_mark(g: u32, n: usize, on: i32) {
    todo!("port heap_mark")
}

/// Port of C `heap_mmap` (src/m32_mem.c:80).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn heap_mmap(n: usize) -> *mut c_void {
    todo!("port heap_mmap")
}

/// Port of C `heap_munmap` (src/m32_mem.c:88).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn heap_munmap(p: *mut c_void, n: usize) -> i32 {
    todo!("port heap_munmap")
}

/// C `ONLY_MSPACES` (src/m32_mem.c:95).
const ONLY_MSPACES: u64 = 1u64;

/// C `MSPACES` (src/m32_mem.c:96).
const MSPACES: u64 = 1u64;

/// C `USE_LOCKS` (src/m32_mem.c:97).
const USE_LOCKS: u64 = 1u64;

/// C `HAVE_MMAP` (src/m32_mem.c:98).
const HAVE_MMAP: u64 = 1u64;

/// C `HAVE_MREMAP` (src/m32_mem.c:99).
const HAVE_MREMAP: u64 = 0u64;

/// C `HAVE_MORECORE` (src/m32_mem.c:100).
const HAVE_MORECORE: u64 = 0u64;

// TODO(port): C function-like macro `MMAP` at src/m32_mem.c:101

// TODO(port): C function-like macro `DIRECT_MMAP` at src/m32_mem.c:102

// TODO(port): C function-like macro `MUNMAP` at src/m32_mem.c:103

// TODO(port): C macro DLMALLOC_EXPORT = static (src/m32_mem.c:104)

/// C `static mspace g_heap` (src/m32_mem.c:110).
static G_HEAP: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `m32_heap_init` (src/m32_mem.c:112).
pub fn m32_heap_init() -> i32 {
    todo!("port m32_heap_init")
}

/// Port of C `to_guest` (src/m32_mem.c:123).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn to_guest(p: *mut c_void) -> u32 {
    todo!("port to_guest")
}

/// Port of C `m32_malloc` (src/m32_mem.c:125).
pub fn m32_malloc(n: u32) -> u32 {
    todo!("port m32_malloc")
}

/// Port of C `m32_calloc` (src/m32_mem.c:126).
pub fn m32_calloc(n: u32, size: u32) -> u32 {
    todo!("port m32_calloc")
}

/// Port of C `m32_memalign` (src/m32_mem.c:131).
pub fn m32_memalign(align: u32, n: u32) -> u32 {
    todo!("port m32_memalign")
}

/// Port of C `m32_msize` (src/m32_mem.c:132).
pub fn m32_msize(g: u32) -> u32 {
    todo!("port m32_msize")
}

/// Port of C `m32_free` (src/m32_mem.c:134).
pub fn m32_free(g: u32) {
    todo!("port m32_free")
}

/// Port of C `m32_realloc` (src/m32_mem.c:146).
pub fn m32_realloc(g: u32, n: u32) -> u32 {
    todo!("port m32_realloc")
}

/// Port of C `m32_strdup_host` (src/m32_mem.c:162).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_strdup_host(s: *const c_char) -> u32 {
    todo!("port m32_strdup_host")
}
