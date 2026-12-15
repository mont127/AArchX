//! Builds the initial process stack the way XNU's exec path lays it out: the
//! strings at the top, then the apple[] array, envp, argv and argc below them,
//! with the whole thing 16-byte aligned at entry.  Guest crt0 code and dyld both
//! read this layout positionally, so the order and the alignment are the
//! contract, not an implementation detail.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::loader::Image;
use crate::vm::Vm;

/// C `OCERZ_GUEST_STACK_SIZE` (src/stack.c:15).
const GUEST_STACK_SIZE: u64 = 8u64 << 20u64;

/// C `OCERZ_STACK_TOP_PAD` (src/stack.c:16).
const STACK_TOP_PAD: u64 = 16u64;

/// Port of C `align_down16` (src/stack.c:18).
fn align_down16(v: u64) -> u64 {
    todo!("port align_down16")
}

/// Port of C `push_string` (src/stack.c:23).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn push_string(top: *mut u64, s: *const c_char) -> u64 {
    todo!("port push_string")
}

/// Port of C `ocerz_setup_stack` (src/stack.c:32).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn setup_stack(
    vm: *mut Vm,
    img: *const Image,
    argc: i32,
    argv: *mut *mut c_char,
    envp: *mut *mut c_char,
) -> i32 {
    todo!("port ocerz_setup_stack")
}
