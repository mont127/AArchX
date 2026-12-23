//! Zlib and bzip2 streams for i386 guests (include/ocerz/m32.h).
//!
//! A z_stream (and a bz_stream) is pointers and longs: 56 bytes on i386, 112 on the host, so the host library cannot
//! work on the guest's.  Each guest stream gets a host one, kept until its End call; before every call the guest's
//! buffer pointers and counts are copied in, and after it they, the totals, adler and msg come back.  The guest's
//! zalloc/zfree are not used (the host library allocates its own state).  The buffer-to-buffer calls (uncompress,
//! compress, crc32, adler32) need nothing of this and stay generic.
//!
//! ponytail: a fixed table of 256 live streams under one lock; grow it when a game holds more at once.

use crate::cpu::Cpu;
use crate::diag;
use crate::m32::{M32SpecialEntry, m32_arg, m32_g, m32_h, m32_ok, m32_rd, m32_wr};
use crate::types::diag_write;
use crate::{m32_handlers, m32_table};
use core::ffi::{CStr, c_char, c_int, c_void};
use std::sync::{Mutex, MutexGuard, PoisonError};

const Z_OK: c_int = 0;
const Z_STREAM_ERROR: c_int = -2;
const BZ_OK: c_int = 0;
const BZ_PARAM_ERROR: c_int = -2;

/// The host's z_stream.
#[repr(C)]
struct ZStream {
    next_in: *mut u8,
    avail_in: u32,
    total_in: u64,
    next_out: *mut u8,
    avail_out: u32,
    total_out: u64,
    msg: *const c_char,
    state: *mut c_void,
    zalloc: *const c_void,
    zfree: *const c_void,
    opaque: *mut c_void,
    data_type: c_int,
    adler: u64,
    reserved: u64,
}

/// The host's bz_stream.
#[repr(C)]
struct BzStream {
    next_in: *mut u8,
    avail_in: u32,
    total_in_lo32: u32,
    total_in_hi32: u32,
    next_out: *mut u8,
    avail_out: u32,
    total_out_lo32: u32,
    total_out_hi32: u32,
    state: *mut c_void,
    bzalloc: *const c_void,
    bzfree: *const c_void,
    opaque: *mut c_void,
}

const _: () = {
    assert!(size_of::<ZStream>() == 112);
    assert!(size_of::<BzStream>() == 80);
};

#[derive(Clone, Copy, PartialEq)]
enum Host {
    Z(usize),
    Bz(usize),
}

/// The guest stream to its host one, at most 256.
static G_STREAMS: Mutex<Vec<(u32, Host)>> = Mutex::new(Vec::new());

fn streams() -> MutexGuard<'static, Vec<(u32, Host)>> {
    G_STREAMS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The host stream for the guest one at `g`, `create` making it: null if none or the table is full.
fn stream_host<T>(g: u32, create: bool, wrap: fn(usize) -> Host) -> *mut T {
    let mut s = streams();
    if let Some(&(_, h)) = s.iter().find(|e| e.0 == g) {
        let (Host::Z(p) | Host::Bz(p)) = h;
        return p as *mut T;
    }
    if !create || s.len() >= 256 {
        return core::ptr::null_mut();
    }
    // SAFETY: all zeros is a fresh stream.
    let h = Box::into_raw(Box::new(unsafe { core::mem::zeroed::<T>() }));
    s.push((g, wrap(h as usize)));
    h
}

fn stream_forget(g: u32) {
    streams().retain(|&(sg, h)| {
        if sg == g {
            // SAFETY: the box stream_host made, of this type.
            unsafe {
                match h {
                    Host::Z(p) => drop(Box::from_raw(p as *mut ZStream)),
                    Host::Bz(p) => drop(Box::from_raw(p as *mut BzStream)),
                }
            }
        }
        sg != g
    });
}

/// The library's function, `None` (logged) if missing.
///
/// # Safety
///
/// `F` its function pointer type.
unsafe fn zsym<F: Copy>(name: &CStr, bz: bool) -> Option<F> {
    let lib = if bz {
        c"/usr/lib/libbz2.1.0.dylib"
    } else {
        c"/usr/lib/libz.1.dylib"
    };
    // SAFETY: C strings.
    let f = unsafe { crate::bridge::bridge_host_symbol(lib.as_ptr(), name.as_ptr()) };
    if f.is_null() {
        diag!("ocerz: m32: no host {}\n", name.to_string_lossy());
        return None;
    }
    // SAFETY: per the contract.
    Some(unsafe { core::mem::transmute_copy(&f) })
}

fn gptr(g: u32) -> *mut u8 {
    if g != 0 { m32_h(g).cast() } else { core::ptr::null_mut() }
}

fn guest(p: *const u8) -> u32 {
    if p.is_null() { 0 } else { m32_g(p.cast_mut().cast()) }
}

// i386 z_stream: next_in 0, avail_in 4, total_in 8, next_out 12, avail_out 16, total_out 20, msg 24, state 28,
// zalloc 32, zfree 36, opaque 40, data_type 44, adler 48, reserved 52
fn z_in(g: u32, h: &mut ZStream) {
    h.next_in = gptr(m32_rd(g));
    h.avail_in = m32_rd(g + 4);
    h.next_out = gptr(m32_rd(g + 12));
    h.avail_out = m32_rd(g + 16);
}

fn z_out(g: u32, h: &ZStream) {
    m32_wr(g, guest(h.next_in));
    m32_wr(g + 4, h.avail_in);
    m32_wr(g + 8, h.total_in as u32);
    m32_wr(g + 12, guest(h.next_out));
    m32_wr(g + 16, h.avail_out);
    m32_wr(g + 20, h.total_out as u32);
    // SAFETY: zlib's message string.
    let msg = if h.msg.is_null() {
        0
    } else {
        // SAFETY: zlib's message is a static string.
        unsafe { crate::m32_handle::m32_cstring(h.msg) }
    };
    m32_wr(g + 24, msg);
    m32_wr(g + 28, g); // state: non-NULL, as zlib's own checks in guest code expect
    m32_wr(g + 44, h.data_type as u32);
    m32_wr(g + 48, h.adler as u32);
}

/// inflateInit_(strm, version, size) / inflateInit2_(strm, windowBits, version, size) and the deflate ones, `nint` ints
/// between the stream and the version.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn z_init(cpu: *mut Cpu, sym: &CStr, nint: i32) -> i32 {
    type Init0 = unsafe extern "C" fn(*mut ZStream, *const c_char, c_int) -> c_int;
    type Init1 = unsafe extern "C" fn(*mut ZStream, c_int, *const c_char, c_int) -> c_int;
    // deflateInit2_(strm, level, method, windowBits, memLevel, strategy, version, size)
    type Init5 = unsafe extern "C" fn(*mut ZStream, c_int, c_int, c_int, c_int, c_int, *const c_char, c_int) -> c_int;
    // SAFETY: per the contract.
    unsafe {
        let g = m32_arg(cpu, 0);
        let h: *mut ZStream = if g != 0 {
            stream_host(g, true, Host::Z)
        } else {
            core::ptr::null_mut()
        };
        if h.is_null() {
            return m32_ok(cpu, Z_STREAM_ERROR as u32);
        }
        h.write(core::mem::zeroed());
        z_in(g, &mut *h);
        let int = |i: i32| m32_arg(cpu, 1 + i) as c_int;
        let version: *const c_char = m32_h(m32_arg(cpu, 1 + nint)).cast();
        let size = size_of::<ZStream>() as c_int;
        let r = match nint {
            0 => zsym::<Init0>(sym, false).map(|f| f(h, version, size)),
            1 => zsym::<Init1>(sym, false).map(|f| f(h, int(0), version, size)),
            _ => zsym::<Init5>(sym, false).map(|f| f(h, int(0), int(1), int(2), int(3), int(4), version, size)),
        }
        .unwrap_or(Z_STREAM_ERROR);
        if r == Z_OK {
            z_out(g, &*h);
        } else {
            stream_forget(g);
        }
        m32_ok(cpu, r as u32)
    }
}

/// inflate(strm, flush), deflate(strm, flush), and the one-argument End/Reset calls.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn z_call(cpu: *mut Cpu, sym: &CStr, with_flush: bool, ends: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let g = m32_arg(cpu, 0);
        let h: *mut ZStream = if g != 0 {
            stream_host(g, false, Host::Z)
        } else {
            core::ptr::null_mut()
        };
        if h.is_null() {
            return m32_ok(cpu, Z_STREAM_ERROR as u32);
        }
        z_in(g, &mut *h);
        let r = if with_flush {
            let flush = m32_arg(cpu, 1) as c_int;
            zsym::<unsafe extern "C" fn(*mut ZStream, c_int) -> c_int>(sym, false).map(|f| f(h, flush))
        } else {
            zsym::<unsafe extern "C" fn(*mut ZStream) -> c_int>(sym, false).map(|f| f(h))
        }
        .unwrap_or(Z_STREAM_ERROR);
        z_out(g, &*h);
        if ends {
            m32_wr(g + 28, 0);
            stream_forget(g);
        }
        m32_ok(cpu, r as u32)
    }
}

// i386 bz_stream: next_in 0, avail_in 4, total_in_lo32 8, total_in_hi32 12, next_out 16, avail_out 20,
// total_out_lo32 24, total_out_hi32 28, state 32, bzalloc 36, bzfree 40, opaque 44
fn bz_in(g: u32, h: &mut BzStream) {
    h.next_in = gptr(m32_rd(g));
    h.avail_in = m32_rd(g + 4);
    h.next_out = gptr(m32_rd(g + 16));
    h.avail_out = m32_rd(g + 20);
}

fn bz_out(g: u32, h: &BzStream) {
    m32_wr(g, guest(h.next_in));
    m32_wr(g + 4, h.avail_in);
    m32_wr(g + 8, h.total_in_lo32);
    m32_wr(g + 12, h.total_in_hi32);
    m32_wr(g + 16, guest(h.next_out));
    m32_wr(g + 20, h.avail_out);
    m32_wr(g + 24, h.total_out_lo32);
    m32_wr(g + 28, h.total_out_hi32);
    m32_wr(g + 32, if h.state.is_null() { 0 } else { g });
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn bz_call(cpu: *mut Cpu, sym: &CStr, ends: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let g = m32_arg(cpu, 0);
        let h: *mut BzStream = if g != 0 {
            stream_host(g, false, Host::Bz)
        } else {
            core::ptr::null_mut()
        };
        let f = zsym::<unsafe extern "C" fn(*mut BzStream) -> c_int>(sym, true);
        let Some(f) = f.filter(|_| !h.is_null()) else {
            return m32_ok(cpu, BZ_PARAM_ERROR as u32);
        };
        bz_in(g, &mut *h);
        let r = f(h);
        bz_out(g, &*h);
        if ends {
            m32_wr(g + 32, 0);
            stream_forget(g);
        }
        m32_ok(cpu, r as u32)
    }
}

m32_handlers! {
    fn sp_inflate_init(_vm, cpu) {
        z_init(cpu, c"inflateInit_", 0)
    }
    fn sp_inflate_init2(_vm, cpu) {
        z_init(cpu, c"inflateInit2_", 1)
    }
    fn sp_deflate_init(_vm, cpu) {
        z_init(cpu, c"deflateInit_", 1)
    }
    fn sp_deflate_init2(_vm, cpu) {
        z_init(cpu, c"deflateInit2_", 5)
    }
    fn sp_inflate(_vm, cpu) {
        z_call(cpu, c"inflate", true, false)
    }
    fn sp_deflate(_vm, cpu) {
        z_call(cpu, c"deflate", true, false)
    }
    fn sp_inflate_end(_vm, cpu) {
        z_call(cpu, c"inflateEnd", false, true)
    }
    fn sp_deflate_end(_vm, cpu) {
        z_call(cpu, c"deflateEnd", false, true)
    }
    fn sp_inflate_reset(_vm, cpu) {
        z_call(cpu, c"inflateReset", false, false)
    }
    fn sp_deflate_reset(_vm, cpu) {
        z_call(cpu, c"deflateReset", false, false)
    }

    // BZ2_bzDecompressInit(strm, verbosity, small)
    fn sp_bz_decompress_init(_vm, cpu) {
        let g = m32_arg(cpu, 0);
        let h: *mut BzStream = if g != 0 { stream_host(g, true, Host::Bz) } else { core::ptr::null_mut() };
        type Init = unsafe extern "C" fn(*mut BzStream, c_int, c_int) -> c_int;
        let f = zsym::<Init>(c"BZ2_bzDecompressInit", true);
        let Some(f) = f.filter(|_| !h.is_null()) else { return m32_ok(cpu, BZ_PARAM_ERROR as u32) };
        h.write(core::mem::zeroed());
        bz_in(g, &mut *h);
        let r = f(h, m32_arg(cpu, 1) as c_int, m32_arg(cpu, 2) as c_int);
        if r == BZ_OK {
            bz_out(g, &*h);
        } else {
            stream_forget(g);
        }
        m32_ok(cpu, r as u32)
    }
    fn sp_bz_decompress(_vm, cpu) {
        bz_call(cpu, c"BZ2_bzDecompress", false)
    }
    fn sp_bz_decompress_end(_vm, cpu) {
        bz_call(cpu, c"BZ2_bzDecompressEnd", true)
    }
}

/// C `const M32SpecialEntry[] m32_zlib_specials`.
pub static M32_ZLIB_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_inflateInit_" => sp_inflate_init, c"_inflateInit2_" => sp_inflate_init2, c"_inflate" => sp_inflate,
    c"_inflateEnd" => sp_inflate_end, c"_inflateReset" => sp_inflate_reset,
    c"_deflateInit_" => sp_deflate_init, c"_deflateInit2_" => sp_deflate_init2, c"_deflate" => sp_deflate,
    c"_deflateEnd" => sp_deflate_end, c"_deflateReset" => sp_deflate_reset,
    c"_BZ2_bzDecompressInit" => sp_bz_decompress_init, c"_BZ2_bzDecompress" => sp_bz_decompress,
    c"_BZ2_bzDecompressEnd" => sp_bz_decompress_end,
};
