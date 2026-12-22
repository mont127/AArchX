//! i386 imports the JIT calls straight from an import stub's block (src/jit.c emit_bridge_fastcall32), with no
//! crossing: the small libc functions Batman: Arkham Asylum's threads call millions of times a second
//! (pthread_[gs]etspecific, wcscmp, memcpy, memcmp, strlen, bzero, the clock), the CGL context calls Feral's
//! IndirectX wraps every OpenGL call in and Valve's ToGL asks before them, and OpenGL functions that take only integers, booleans and pointers.
//!
//! This file is built with -mgeneral-regs-only (Makefile): the guest's xmm registers stay pinned in vector registers
//! across the call, so nothing here may touch a SIMD register.  The libc functions called from here
//! (pthread_*specific, clock_gettime_nsec_np, __tolower) are integer code; the CGL and OpenGL leaves call OpenGL,
//! which may not be, so they are marked simd and the JIT saves xmm0-7 around them.
//!
//! Pointer arguments arrive as host addresses (guest base + guest address).  Results are what the m32 specials
//! these stand in for answer (src/m32_libsystem.c, src/m32_thread.c, src/m32_stdio.c), byte for byte.  The copies
//! are plain word loops: a copy of megabytes runs about 8 bytes a cycle, which is fine for what a game copies.

use crate::cached;
use crate::env_set;
use crate::m32::{
    M32_EX_FN, M32_GL_ARRAY, M32_GL_BIND, M32_GL_BIND_VAO, M32_GL_ELEMENT, M32_LEAF_ARG0, M32_LEAF_I32, M32_LEAF_I64,
    M32_LEAF_VOID, M32Export, M32Leaf,
};
use crate::util::cstr_bytes;
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

// The leaves run in place of a crossing, from inside translated code.  Rust cannot be told to keep a function off the
// SIMD registers, so every leaf says it uses them and the JIT saves the guest's around the call.

// SAFETY: a leaf is written once and its pointers are to immortal data and code.
unsafe impl Send for M32Leaf {}
// SAFETY: as above.
unsafe impl Sync for M32Leaf {}

extern "C" fn leaf_memmove(d: *mut u8, s: *const u8, n: u32) -> u64 {
    // SAFETY: the guest's own buffers.
    unsafe { core::ptr::copy(s, d, n as usize) };
    0
}

extern "C" fn leaf_memset(d: *mut u8, c: u32, n: u32) -> u64 {
    // SAFETY: the guest's own buffer.
    unsafe { core::ptr::write_bytes(d, c as u8, n as usize) };
    0
}

extern "C" fn leaf_bzero(d: *mut u8, n: u32) -> u64 {
    leaf_memset(d, 0, n)
}

// libc's own, vectorized: DarkPlaces spent 6% of its benchmark demo in a byte loop here.  Apple's memcmp answers the
// difference of the first bytes that differ
extern "C" fn leaf_memcmp(a: *const u8, b: *const u8, n: u32) -> u64 {
    // SAFETY: the guest's own buffers.
    unsafe { u64::from(libc::memcmp(a.cast(), b.cast(), n as usize) as u32) }
}

extern "C" fn leaf_strlen(s: *const c_char) -> u64 {
    // SAFETY: the guest's string.
    unsafe { u64::from(libc::strlen(s) as u32) }
}

// wchar_t is 4 bytes on both; FreeBSD's (and so the host's) wcscmp: the difference as unsigned ints
extern "C" fn leaf_wcscmp(mut a: *const u32, mut b: *const u32) -> u64 {
    // SAFETY: the guest's wide strings.
    unsafe {
        while *a == *b {
            if *a == 0 {
                return 0;
            }
            a = a.add(1);
            b = b.add(1);
        }
        u64::from((*a).wrapping_sub(*b))
    }
}

extern "C" fn leaf_getspecific(key: u32) -> u64 {
    // SAFETY: any key may be asked for.
    u64::from(unsafe { libc::pthread_getspecific(key.into()) } as u32)
}

extern "C" fn leaf_setspecific(key: u32, v: u32) -> u64 {
    crate::m32_thread::m32_tsd_set(key, v);
    // SAFETY: the value is not dereferenced.
    u64::from(unsafe { libc::pthread_setspecific(key.into(), v as usize as *const c_void) } as u32)
}

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock: libc::clockid_t) -> u64;
    fn __tolower(c: c_int) -> c_int;
}

extern "C" fn leaf_now() -> u64 {
    // SAFETY: a clock that always exists.
    unsafe { clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) }
}

extern "C" fn leaf_tolower(c: u32) -> u64 {
    // SAFETY: any character value.
    u64::from(unsafe { __tolower(c as c_int) } as u32)
}

// the CGL context calls Feral's IndirectX wraps every GL call in (~1M a second): m32_gl.rs's specials, as leaves
const GL_LIB: &CStr = c"/System/Library/Frameworks/OpenGL.framework/Versions/A/OpenGL";

fn gl_symbol(name: &CStr) -> usize {
    // SAFETY: C strings.
    unsafe { crate::bridge::bridge_host_symbol(GL_LIB.as_ptr(), name.as_ptr()) as usize }
}

macro_rules! cgl_leaf {
    ($fname:ident, $sym:literal) => {
        extern "C" fn $fname(ctx: u32) -> u64 {
            let f = cached!(usize, gl_symbol($sym));
            if f == 0 {
                return 10000; // kCGLBadAttribute
            }
            // SAFETY: a CGL entry point taking a context, given the guest's handle of one.
            unsafe {
                let f: unsafe extern "C" fn(*mut c_void) -> c_int = core::mem::transmute(f);
                u64::from(f(crate::m32_handle::m32_host(ctx)) as u32)
            }
        }
    };
}

cgl_leaf!(leaf_cgl_set_current_context, c"CGLSetCurrentContext");
cgl_leaf!(leaf_cgl_lock_context, c"CGLLockContext");
cgl_leaf!(leaf_cgl_unlock_context, c"CGLUnlockContext");

// CGLGetCurrentContext, which Valve's ToGL asks before its OpenGL calls (about 500,000 times a second in Left 4 Dead
// 2): its handle, kept per thread, since the handle of a host pointer never changes (m32_handle)
extern "C" fn leaf_cgl_get_current_context() -> u64 {
    thread_local! {
        static LAST: Cell<(usize, u32)> = const { Cell::new((0, 0)) };
    }
    let f = cached!(usize, gl_symbol(c"CGLGetCurrentContext"));
    // SAFETY: a CGL entry point taking nothing.
    unsafe {
        let ctx = if f == 0 {
            core::ptr::null_mut()
        } else {
            core::mem::transmute::<usize, unsafe extern "C" fn() -> *mut c_void>(f)()
        };
        let (mut last, mut handle) = LAST.get();
        if ctx as usize != last {
            handle = crate::m32_handle::m32_handle(ctx);
            last = ctx as usize;
            LAST.set((last, handle));
        }
        handle.into()
    }
}

extern "C" fn leaf_pthread_self() -> u64 {
    // SAFETY: the thread's own pointer.
    u64::from(unsafe { crate::m32_handle::m32_handle(libc::pthread_self() as *mut c_void) })
}

// the float's bits, as it sits on the guest stack
extern "C" fn leaf_isinff(bits: u32) -> u64 {
    u64::from(bits & 0x7fff_ffff == 0x7f80_0000)
}

extern "C" fn leaf_isnanf(bits: u32) -> u64 {
    u64::from(bits & 0x7fff_ffff > 0x7f80_0000)
}

fn leaf(name: &'static CStr, f: *const (), nargs: u8, ptrs: u8, ret: u32) -> M32Leaf {
    M32Leaf {
        name: name.as_ptr(),
        fn_: f.cast_mut().cast(),
        nargs,
        ptrs,
        ret: ret as u8,
        simd: 1,
        ..M32Leaf::default()
    }
}

static G_LEAVES: std::sync::LazyLock<[M32Leaf; 21]> = std::sync::LazyLock::new(|| {
    let memmove = leaf_memmove as *const ();
    let bzero = leaf_bzero as *const ();
    let now = leaf_now as *const ();
    [
        leaf(c"_pthread_self", leaf_pthread_self as *const (), 0, 0, M32_LEAF_I32),
        leaf(c"___isinff", leaf_isinff as *const (), 1, 0, M32_LEAF_I32),
        leaf(c"___isnanf", leaf_isnanf as *const (), 1, 0, M32_LEAF_I32),
        leaf(
            c"_CGLSetCurrentContext",
            leaf_cgl_set_current_context as *const (),
            1,
            0,
            M32_LEAF_I32,
        ),
        leaf(
            c"_CGLLockContext",
            leaf_cgl_lock_context as *const (),
            1,
            0,
            M32_LEAF_I32,
        ),
        leaf(
            c"_CGLUnlockContext",
            leaf_cgl_unlock_context as *const (),
            1,
            0,
            M32_LEAF_I32,
        ),
        leaf(
            c"_CGLGetCurrentContext",
            leaf_cgl_get_current_context as *const (),
            0,
            0,
            M32_LEAF_I32,
        ),
        leaf(c"_memcpy", memmove, 3, 3, M32_LEAF_ARG0),
        leaf(c"_memmove", memmove, 3, 3, M32_LEAF_ARG0),
        leaf(c"_memset", leaf_memset as *const (), 3, 1, M32_LEAF_ARG0),
        leaf(c"___bzero", bzero, 2, 1, M32_LEAF_VOID),
        leaf(c"_bzero", bzero, 2, 1, M32_LEAF_VOID),
        leaf(c"_memcmp", leaf_memcmp as *const (), 3, 3, M32_LEAF_I32),
        leaf(c"_strlen", leaf_strlen as *const (), 1, 1, M32_LEAF_I32),
        leaf(c"_wcscmp", leaf_wcscmp as *const (), 2, 3, M32_LEAF_I32),
        leaf(
            c"_pthread_getspecific",
            leaf_getspecific as *const (),
            1,
            0,
            M32_LEAF_I32,
        ),
        leaf(
            c"_pthread_setspecific",
            leaf_setspecific as *const (),
            2,
            0,
            M32_LEAF_I32,
        ),
        leaf(c"_mach_absolute_time", now, 0, 0, M32_LEAF_I64),
        leaf(c"_UpTime", now, 0, 0, M32_LEAF_I64),
        leaf(c"___tolower", leaf_tolower as *const (), 1, 0, M32_LEAF_I32),
        // the JIT emits the barrier itself
        M32Leaf {
            simd: 0,
            ..leaf(c"_OSMemoryBarrier", core::ptr::null(), 0, 0, M32_LEAF_VOID)
        },
    ]
});

/* any GL function whose guest and host notations agree and that takes 32-bit integers, booleans and pointers and
returns an integer or nothing (glEnable, glBindTexture, glVertexAttribPointer, glDrawRangeElementsBaseVertex,
glProgramLocalParameters4fvEXT...), through m32_leaf_tramp: it clears FPCR.AH, which translated code runs with, for
the call (host_fp), as m32_trap does for every crossing.  Called straight, Apple's GL engine ran with it and
Nexuiz's benchmark demo faulted in gleRunVertexSubmitImmediate.  Floats, 64-bit values and anything with a special
keep the crossing. */
static G_GL: [OnceLock<M32Leaf>; 8192] = [const { OnceLock::new() }; 8192];

/// # Safety
///
/// `e` a published export.
unsafe fn gl_leaf(id: u32, e: &M32Export) -> Option<&'static M32Leaf> {
    let cell = G_GL.get(id as usize)?;
    if e.kind != M32_EX_FN as i32 || e.special.is_some() || e.host_fn.is_null() {
        return None;
    }
    if e.gnote.is_null() || e.hnote.is_null() {
        return None;
    }
    // SAFETY: an export's strings.
    let (name, gnote, hnote) = unsafe { (cstr_bytes(e.name), cstr_bytes(e.gnote), cstr_bytes(e.hnote)) };
    if !name.starts_with(b"_gl") || gnote != hnote {
        return None;
    }
    let [ret @ (b'v' | b'i' | b'u'), b'(', args @ ..] = gnote else {
        return None;
    };
    let (mut k, mut ptrs, mut bytes) = (0u8, 0u8, 0u8);
    let mut closed = false;
    for &c in args {
        if c == b')' {
            closed = true;
            break;
        }
        if k == 7 {
            return None;
        }
        match c {
            b'p' => ptrs |= 1 << k,
            b'B' => bytes |= 1 << k,
            b'i' | b'u' => {}
            _ => return None,
        }
        k += 1;
    }
    if !closed {
        return None;
    }
    Some(cell.get_or_init(|| M32Leaf {
        name: e.name,
        fn_: e.host_fn,
        nargs: k,
        ptrs,
        ret: if *ret == b'v' { M32_LEAF_VOID } else { M32_LEAF_I32 } as u8,
        simd: 1,
        tramp: 1,
        bytes,
        host_fp: 1,
        gl: e.gl_ptr as u8,
    }))
}

type F7 = unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, u64) -> u64;

/// Port of C `m32_leaf_tramp` (src/m32_leaf.c:176): calls a GL function with its pointer arguments translated.
///
/// # Safety
///
/// `l` one of [`m32_leaf_for`]'s GL leaves, the arguments the guest's.
pub unsafe extern "C" fn m32_leaf_tramp(
    l: *const M32Leaf,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let l = &*l;
        let mut a = [a0, a1, a2, a3, a4, a5, a6];
        let gl = u32::from(l.gl);
        let buffer_offsets = gl == M32_GL_ARRAY || gl == M32_GL_ELEMENT;
        for (k, v) in a.iter_mut().enumerate().take(usize::from(l.nargs)) {
            if l.ptrs >> k & 1 != 0 {
                *v = if buffer_offsets {
                    crate::m32_gl::m32_gl_ptr(gl as i32, *v as u32)
                } else {
                    crate::m32_handle::m32_host(*v as u32) as u64
                };
            } else if l.bytes >> k & 1 != 0 {
                *v &= 0xff;
            }
        }
        if gl == M32_GL_BIND || gl == M32_GL_BIND_VAO {
            crate::m32_gl::m32_gl_bound(gl as i32, a[0] as u32, a[1] as u32);
        }
        let f: F7 = core::mem::transmute(l.fn_);
        if l.host_fp == 0 {
            return f(a[0], a[1], a[2], a[3], a[4], a[5], a[6]);
        }
        let fpcr = crate::cpu::afp_host();
        let r = f(a[0], a[1], a[2], a[3], a[4], a[5], a[6]);
        crate::cpu::afp_restore(fpcr);
        r
    }
}

/// Port of C `m32_leaf_for` (src/m32_leaf.c:196): the leaf that answers a trap, or null.
///
/// # Safety
///
/// None beyond the call.
pub unsafe fn m32_leaf_for(trap: u32) -> *const M32Leaf {
    let id = trap.wrapping_sub(crate::dyldapi::DYLDAPI_LO as u32);
    // SAFETY: published exports are immortal.
    unsafe {
        let e = crate::m32_bridge::m32_export_by_id(id);
        if e.is_null() || (*e).name.is_null() {
            return core::ptr::null();
        }
        let name = cstr_bytes((*e).name);
        if let Some(l) = G_LEAVES.iter().find(|l| cstr_bytes(l.name) == name) {
            return l;
        }
        if env_set!(c"OCERZ_NO_M32_GL_LEAF") {
            return core::ptr::null();
        }
        gl_leaf(id, &*e).map_or(core::ptr::null(), core::ptr::from_ref)
    }
}
