//! i386 programs that load themselves (include/ocerz/m32.h).
//!
//! A UPX-packed executable has one segment, an LC_UNIXTHREAD entry, no libraries and no dylinker: the kernel
//! starts its stub, which makes raw system calls (sysenter, or int 0x80) to map the program it decompresses,
//! then reads that program's LC_LOAD_DYLINKER, opens /usr/lib/dyld, maps the i386 slice and jumps to its entry
//! with the program's mach header pushed above argc, as the kernel would have.  macOS has no i386 dyld any more,
//! and m32 is its own dyld, so the open is answered with a dyld of m32's making: a file holding one empty
//! segment and a thread state whose eip is the M32_ID_DYLD trap.  The stub maps it and jumps there, and
//! m32_dyld_entry takes the program from the mach header the stub pushed (m32_adopt_program) and starts it as
//! m32_run starts any other: its libraries, its fixups, its initializers, its entry.
//!
//! The raw calls are the few a loader stub makes, with darwin's i386 convention: the number in eax, the
//! arguments above the return address at the user stack (ecx for sysenter, which returns to edx), the result in
//! eax, and on failure the carry flag set and errno in eax.  m32_run keeps the addresses below the packed image
//! free until then, since the program unpacks there.  Kega Fusion 3.63's Mac build is packed this way.
//! OCERZ_M32_NO_SELFLOAD=1 starts such a program as any other, as before 2026-10-16.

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

/// C `static char[1024] g_path` (src/m32_selfload.c:37).
static G_PATH: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_selfload_begin` (src/m32_selfload.c:39).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_selfload_begin(path: *const c_char) {
    todo!("port m32_selfload_begin")
}

/// Port of C `put32` (src/m32_selfload.c:44).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn put32(p: *mut u8, v: u32) {
    todo!("port put32")
}

/// Port of C `dyld_fd` (src/m32_selfload.c:48).
fn dyld_fd() -> i32 {
    todo!("port dyld_fd")
}

/// Port of C `is_dyld` (src/m32_selfload.c:92).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn is_dyld(path: *const c_char) -> i32 {
    todo!("port is_dyld")
}

/// Port of C `m32_raw_syscall` (src/m32_selfload.c:98).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_raw_syscall(vm: *mut Vm, cpu: *mut Cpu, sysenter: i32) -> i32 {
    todo!("port m32_raw_syscall")
}

// TODO(port): C macro A = ( n ) m32_rd ( sp + 4 + 4 * ( n ) ) (src/m32_selfload.c:104)

/// Port of C `m32_dyld_entry` (src/m32_selfload.c:217).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_dyld_entry(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port m32_dyld_entry")
}
