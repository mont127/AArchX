//! Zlib and bzip2 streams for i386 guests (include/ocerz/m32.h).
//!
//! A z_stream (and a bz_stream) is pointers and longs: 56 bytes on i386, 112 on the host, so the host library cannot
//! work on the guest's.  Each guest stream gets a host one, kept until its End call; before every call the guest's
//! buffer pointers and counts are copied in, and after it they, the totals, adler and msg come back.  The guest's
//! zalloc/zfree are not used (the host library allocates its own state).  The buffer-to-buffer calls (uncompress,
//! compress, crc32, adler32) need nothing of this and stay generic.
//!
//! ponytail: a fixed table of 256 live streams under one lock; grow it when a game holds more at once.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cpu::Cpu;
use crate::vm::Vm;

/// C `Stream` (m32_zlib.c:24).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Stream {
    pub g: u32,
    pub h: *mut c_void,
    pub bz: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(Stream, g) == 0);
    assert!(core::mem::offset_of!(Stream, h) == 8);
    assert!(core::mem::offset_of!(Stream, bz) == 16);
    assert!(core::mem::size_of::<Stream>() == 24);
    assert!(core::mem::align_of::<Stream>() == 8);
};

impl Default for Stream {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Stream[256] g_streams` (src/m32_zlib.c:25).
static G_STREAMS: crate::util::RacyCell<[Stream; 256]> =
    // SAFETY: all-zero bytes are a valid `[Stream; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_zlib.c:26
/// C `static pthread_mutex_t g_lock` (src/m32_zlib.c:26).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `zsym` (src/m32_zlib.c:28).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn zsym(name: *const c_char, bz: i32) -> *mut c_void {
    todo!("port zsym")
}

/// Port of C `stream_host` (src/m32_zlib.c:36).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn stream_host(g: u32, bz: i32, create: i32) -> *mut c_void {
    todo!("port stream_host")
}

/// Port of C `stream_forget` (src/m32_zlib.c:54).
fn stream_forget(g: u32) {
    todo!("port stream_forget")
}

/// Port of C `z_in` (src/m32_zlib.c:67).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn z_in(g: u32, h: *mut c_void) {
    todo!("port z_in")
}

/// Port of C `z_out` (src/m32_zlib.c:75).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn z_out(g: u32, h: *const c_void) {
    todo!("port z_out")
}

// TODO(port): C function-like macro `RET` at src/m32_zlib.c:89

/// Port of C `z_init` (src/m32_zlib.c:92).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn z_init(cpu: *mut Cpu, sym: *const c_char, nint: i32) -> i32 {
    todo!("port z_init")
}

/// Port of C `sp_inflateInit_` (src/m32_zlib.c:125).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_inflate_init_(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_inflateInit_")
}

/// Port of C `sp_inflateInit2_` (src/m32_zlib.c:126).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_inflate_init2_(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_inflateInit2_")
}

/// Port of C `sp_deflateInit_` (src/m32_zlib.c:127).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_deflate_init_(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_deflateInit_")
}

/// Port of C `sp_deflateInit2_` (src/m32_zlib.c:128).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_deflate_init2_(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_deflateInit2_")
}

/// Port of C `z_call` (src/m32_zlib.c:131).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn z_call(cpu: *mut Cpu, sym: *const c_char, with_flush: i32, ends: i32) -> i32 {
    todo!("port z_call")
}

/// Port of C `sp_inflate` (src/m32_zlib.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_inflate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_inflate")
}

/// Port of C `sp_deflate` (src/m32_zlib.c:154).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_deflate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_deflate")
}

/// Port of C `sp_inflateEnd` (src/m32_zlib.c:155).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_inflate_end(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_inflateEnd")
}

/// Port of C `sp_deflateEnd` (src/m32_zlib.c:156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_deflate_end(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_deflateEnd")
}

/// Port of C `sp_inflateReset` (src/m32_zlib.c:157).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_inflate_reset(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_inflateReset")
}

/// Port of C `sp_deflateReset` (src/m32_zlib.c:158).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_deflate_reset(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_deflateReset")
}

/// Port of C `bz_in` (src/m32_zlib.c:162).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bz_in(g: u32, h: *mut c_void) {
    todo!("port bz_in")
}

/// Port of C `bz_out` (src/m32_zlib.c:170).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bz_out(g: u32, h: *const c_void) {
    todo!("port bz_out")
}

/// Port of C `sp_bzDecompressInit` (src/m32_zlib.c:183).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bz_decompress_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_bzDecompressInit")
}

/// Port of C `bz_call` (src/m32_zlib.c:199).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bz_call(cpu: *mut Cpu, sym: *const c_char, ends: i32) -> i32 {
    todo!("port bz_call")
}

/// Port of C `sp_bzDecompress` (src/m32_zlib.c:215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bz_decompress(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_bzDecompress")
}

/// Port of C `sp_bzDecompressEnd` (src/m32_zlib.c:216).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bz_decompress_end(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_bzDecompressEnd")
}

/// C `const M32SpecialEntry[14] m32_zlib_specials`.
pub static M32_ZLIB_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
