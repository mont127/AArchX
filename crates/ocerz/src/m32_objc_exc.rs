//! Objective-C 1 exceptions of i386 guests (include/ocerz/m32_objc.h).
//!
//! The fragile runtime's @try is setjmp-based: objc_exception_try_enter(data) registers the frame, the compiler
//! calls _setjmp(data->buf), and objc_exception_throw longjmps to the innermost frame with the exception in
//! data->pointers[0] (struct _objc_exception_data { int buf[18]; void *pointers[4]; }).  The frames are a
//! per-thread list here; the guest's _setjmp/_longjmp are m32's own (src/m32_libsystem.c), so a throw restores
//! guest registers only.  A host NSException stopped at a crossing (src/m32_catch.m) is thrown the same way.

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

/// C `MAX_FRAMES` (src/m32_objc_exc.c:18).
const MAX_FRAMES: u64 = 256u64;

thread_local! {
    /// C `static __thread uint32_t[256] t_frames` (src/m32_objc_exc.c:19).
    static T_FRAMES: core::cell::RefCell<[u32; 256]> = const { core::cell::RefCell::new(unsafe { core::mem::zeroed() }) };
}

thread_local! {
    /// C `static __thread int t_nframes` (src/m32_objc_exc.c:20).
    static T_NFRAMES: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// C `static uint32_t g_uncaught` (src/m32_objc_exc.c:21).
static G_UNCAUGHT: AtomicU32 = AtomicU32::new(0);

// TODO(port): C function-like macro `RET` at src/m32_objc_exc.c:23

/// Port of C `sp_try_enter` (src/m32_objc_exc.c:25).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_try_enter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_try_enter")
}

/// Port of C `sp_try_exit` (src/m32_objc_exc.c:32).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_try_exit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_try_exit")
}

/// Port of C `sp_extract` (src/m32_objc_exc.c:42).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_extract(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_extract")
}

/// Port of C `kind_of` (src/m32_objc_exc.c:44).
fn kind_of(obj: u32, cls: u32) -> i32 {
    todo!("port kind_of")
}

/// Port of C `sp_match` (src/m32_objc_exc.c:51).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_match(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_match")
}

/// Port of C `m32_objc_guest_throw` (src/m32_objc_exc.c:53).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_objc_guest_throw(cpu: *mut Cpu, exc: u32) -> i32 {
    todo!("port m32_objc_guest_throw")
}

/// Port of C `sp_throw` (src/m32_objc_exc.c:81).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_throw(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_throw")
}

/// Port of C `sp_uncaught_handler` (src/m32_objc_exc.c:83).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_uncaught_handler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_uncaught_handler")
}

/// Port of C `sp_get_uncaught_handler` (src/m32_objc_exc.c:89).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_uncaught_handler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_get_uncaught_handler")
}

/// C `const M32SpecialEntry[8] m32_exc_specials`.
pub static M32_EXC_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
