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

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::m32::M32Export;
use crate::m32::M32Leaf;

/// Port of C `leaf_memmove` (src/m32_leaf.c:26).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn leaf_memmove(d: *mut u8, s: *const u8, n: u32) -> u64 {
    todo!("port leaf_memmove")
}

/// Port of C `leaf_memset` (src/m32_leaf.c:52).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn leaf_memset(d: *mut u8, c: u32, n: u32) -> u64 {
    todo!("port leaf_memset")
}

/// Port of C `leaf_bzero` (src/m32_leaf.c:61).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn leaf_bzero(d: *mut u8, n: u32) -> u64 {
    todo!("port leaf_bzero")
}

/// Port of C `leaf_memcmp` (src/m32_leaf.c:64).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn leaf_memcmp(a: *const u8, b: *const u8, n: u32) -> u64 {
    todo!("port leaf_memcmp")
}

/// Port of C `leaf_strlen` (src/m32_leaf.c:65).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn leaf_strlen(s: *const c_char) -> u64 {
    todo!("port leaf_strlen")
}

/// Port of C `leaf_wcscmp` (src/m32_leaf.c:67).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn leaf_wcscmp(a: *const u32, b: *const u32) -> u64 {
    todo!("port leaf_wcscmp")
}

/// Port of C `leaf_getspecific` (src/m32_leaf.c:74).
fn leaf_getspecific(key: u32) -> u64 {
    todo!("port leaf_getspecific")
}

/// Port of C `leaf_setspecific` (src/m32_leaf.c:75).
fn leaf_setspecific(key: u32, v: u32) -> u64 {
    todo!("port leaf_setspecific")
}

/// Port of C `leaf_now` (src/m32_leaf.c:80).
fn leaf_now() -> u64 {
    todo!("port leaf_now")
}

/// Port of C `leaf_tolower` (src/m32_leaf.c:81).
fn leaf_tolower(c: u32) -> u64 {
    todo!("port leaf_tolower")
}

/// C `GL_LIB` (src/m32_leaf.c:85).
const GL_LIB: &core::ffi::CStr = c"/System/Library/Frameworks/OpenGL.framework/Versions/A/OpenGL";

// TODO(port): C function-like macro `CGL_LEAF` at src/m32_leaf.c:86

/// Port of C `leaf_CGLSetCurrentContext` (src/m32_leaf.c:94).
fn leaf_cglset_current_context(ctx: u32) -> u64 {
    todo!("port leaf_CGLSetCurrentContext")
}

/// Port of C `leaf_CGLLockContext` (src/m32_leaf.c:95).
fn leaf_cgllock_context(ctx: u32) -> u64 {
    todo!("port leaf_CGLLockContext")
}

/// Port of C `leaf_CGLUnlockContext` (src/m32_leaf.c:96).
fn leaf_cglunlock_context(ctx: u32) -> u64 {
    todo!("port leaf_CGLUnlockContext")
}

/// Port of C `leaf_CGLGetCurrentContext` (src/m32_leaf.c:99).
fn leaf_cglget_current_context() -> u64 {
    todo!("port leaf_CGLGetCurrentContext")
}

/// Port of C `leaf_pthread_self` (src/m32_leaf.c:114).
fn leaf_pthread_self() -> u64 {
    todo!("port leaf_pthread_self")
}

/// Port of C `leaf_isinff` (src/m32_leaf.c:116).
fn leaf_isinff(bits: u32) -> u64 {
    todo!("port leaf_isinff")
}

/// Port of C `leaf_isnanf` (src/m32_leaf.c:117).
fn leaf_isnanf(bits: u32) -> u64 {
    todo!("port leaf_isnanf")
}

// TODO(port): initializer at src/m32_leaf.c:119
/// C `static const M32Leaf[21] g_leaves` (src/m32_leaf.c:119).
static G_LEAVES: crate::util::RacyCell<[M32Leaf; 21]> =
    // SAFETY: all-zero bytes are a valid `[M32Leaf; 21]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static M32Leaf[8192] g_gl` (src/m32_leaf.c:149).
static G_GL: crate::util::RacyCell<[M32Leaf; 8192]> =
    // SAFETY: all-zero bytes are a valid `[M32Leaf; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `gl_leaf` (src/m32_leaf.c:150).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn gl_leaf(id: u32, e: *const M32Export) -> *const M32Leaf {
    todo!("port gl_leaf")
}

/// Port of C `m32_leaf_tramp` (src/m32_leaf.c:176).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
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
    todo!("port m32_leaf_tramp")
}

/// Port of C `m32_leaf_for` (src/m32_leaf.c:197).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_leaf_for(trap: u32) -> *const M32Leaf {
    todo!("port m32_leaf_for")
}
