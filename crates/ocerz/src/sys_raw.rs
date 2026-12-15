//! Where Ocerz enters the arm64 kernel directly, bypassing libSystem.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// Port of C `ocerz_host_syscall` (include/ocerz/sys_raw.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn host_syscall(num: i64, a: [u64; 8], ret2: *mut u64, err: *mut i32) -> u64 {
    todo!("port ocerz_host_syscall")
}

/// Port of C `ocerz_host_mach_trap` (include/ocerz/sys_raw.h).
pub fn host_mach_trap(trap: i64, a: [u64; 8]) -> u64 {
    todo!("port ocerz_host_mach_trap")
}

/// `struct mach_timebase_info` (mach/mach_time.h).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MachTimebaseInfo {
    pub numer: u32,
    pub denom: u32,
}
