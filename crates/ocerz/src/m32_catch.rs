//! Calling host code from m32 with Objective-C exceptions caught (was src/m32_catch.m).

use core::ffi::{c_char, c_void};

/// Calls `f` through `ocerz_abi_call_native`, catching an Objective-C exception it raises.
///
/// Answers 0, or 1 with the retained exception stored through `exception`.
///
/// # Safety
///
/// The arguments follow `ocerz_abi_call_native`'s contract; `exception` is valid for a write.
pub unsafe fn m32_call_native_catching(
    f: *const c_void,
    x: *const u64,
    v: *const u64,
    stack: *const u64,
    stackbytes: u64,
    x8: *mut c_void,
    out_x: *mut u64,
    out_v: *mut u64,
    exception: *mut *mut c_void,
) -> i32 {
    todo!("port m32_call_native_catching")
}

/// "name: reason" of a host exception into `buf`, for `OCERZ_M32LOG=throws`.
///
/// # Safety
///
/// `exception` is an Objective-C object; `buf` is valid for `size` bytes.
pub unsafe fn m32_describe_exception(exception: *mut c_void, buf: *mut c_char, size: u64) {
    todo!("port m32_describe_exception")
}
