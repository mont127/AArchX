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
/// Enters the arm64 kernel with `svc #0x80`; the carry flag is stored to `*err` and x1 to `*ret2` when non-null.
///
/// # Safety
///
/// Pointer arguments follow the C function's contract: `ret2` and `err` are null or valid for writes, and the
/// system call `num` with arguments `a` must be sound to make.
#[inline(always)]
pub unsafe fn host_syscall(num: i64, a: &[u64; 8], ret2: *mut u64, err: *mut i32) -> u64 {
    let mut r0: u64 = a[0];
    let mut r1: u64 = a[1];
    let carry: u64;
    // SAFETY: the caller guarantees the system call is sound; the asm only touches the named registers and memory.
    unsafe {
        core::arch::asm!(
            "svc #0x80",
            "cset {c}, cs",
            c = out(reg) carry,
            inout("x0") r0,
            inout("x1") r1,
            in("x2") a[2],
            in("x3") a[3],
            in("x4") a[4],
            in("x5") a[5],
            in("x6") a[6],
            in("x7") a[7],
            in("x16") num,
            options(nostack),
        );
        if !ret2.is_null() {
            *ret2 = r1;
        }
        if !err.is_null() {
            *err = carry as i32;
        }
    }
    r0
}

/// Port of C `ocerz_host_mach_trap` (include/ocerz/sys_raw.h).
#[inline(always)]
pub fn host_mach_trap(trap: i64, a: &[u64; 8]) -> u64 {
    // SAFETY: null out-pointers are allowed; Mach traps are made by the callers that know their arguments.
    unsafe { host_syscall(-trap, a, core::ptr::null_mut(), core::ptr::null_mut()) }
}

/// `struct mach_timebase_info` (mach/mach_time.h).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MachTimebaseInfo {
    pub numer: u32,
    pub denom: u32,
}
