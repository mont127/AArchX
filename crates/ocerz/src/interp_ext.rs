//! Interpreter ops that are neither core integer nor SSE: string ops, CPUID,
//! CRC-32C and the rest of the long tail.
//!
//! String ops count in rCX and step rSI/rDI at the ADDRESS size - RCX/RSI/RDI at
//! 8, ECX/ESI/EDI at 4, CX/SI/DI at 2.  The 2 case is 32-bit mode with a 0x67
//! prefix and cannot arise in long mode, where addrsize is only ever 8 or 4.  A
//! 16-bit step writes back only the low half of the register, which is why it
//! goes through the register accessor rather than a direct store.
//!
//! rep movs and rep stos run forward at the host's own memmove and fill when
//! the range is one piece of host memory: wholly on one side of the low window's
//! edge and clear of the top strip and the commpage.  Wine's msvcrt memcpy is rep
//! movsb above a few hundred bytes, and an element at a time made it twenty times
//! Rosetta's time.  A movs whose destination starts inside its source copies a
//! pattern forward, which only the loop reproduces, and a backward one, a segment
//! override or a short count keeps the loop too.  Pages holding translated code
//! are disarmed and their translations dropped first, as a syscall does before
//! the kernel writes.  rsi, rdi and rcx move only once the whole range is done,
//! so a fault inside it - a guard page Wine commits on demand - reaches the guest
//! with the instruction not yet started, and running it again does the same work.
//!
//! CRC-32C is done bitwise: correctness over speed, since the JIT does not
//! translate it and hashing loops run interpreted anyway.  CPUID reports SSE3,
//! SSSE3, CX16, SSE4.1, SSE4.2 and POPCNT, all of which are implemented in full
//! - and Steam's bootstrapper refuses to start the client on a CPU without
//! SSE4.2.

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
use crate::decode::X86Insn;
use crate::vm::Vm;

/// Port of C `ext_rcx_read` (src/interp_ext.c:40).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_rcx_read(cpu: *const Cpu, insn: *const X86Insn) -> u64 {
    todo!("port ext_rcx_read")
}

/// Port of C `ext_rcx_write` (src/interp_ext.c:49).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_rcx_write(cpu: *mut Cpu, insn: *const X86Insn, v: u64) {
    todo!("port ext_rcx_write")
}

/// Port of C `ext_ptr_read` (src/interp_ext.c:59).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_ptr_read(cpu: *const Cpu, insn: *const X86Insn, reg: u32) -> u64 {
    todo!("port ext_ptr_read")
}

/// Port of C `ext_ptr_write` (src/interp_ext.c:68).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_ptr_write(cpu: *mut Cpu, insn: *const X86Insn, reg: u32, v: u64) {
    todo!("port ext_ptr_write")
}

/// Port of C `ext_host_span` (src/interp_ext.c:79).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_host_span(g: u64, len: u64) -> *mut u8 {
    todo!("port ext_host_span")
}

/// Port of C `ext_disarm` (src/interp_ext.c:92).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_disarm(cpu: *mut Cpu, g: u64, len: u64) {
    todo!("port ext_disarm")
}

/// Port of C `ext_string_bulk` (src/interp_ext.c:106).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_string_bulk(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_string_bulk")
}

/// Port of C `ext_string` (src/interp_ext.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_string(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_string")
}

/// Port of C `ext_bit` (src/interp_ext.c:235).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_bit(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_bit")
}

/// Port of C `ext_crc32` (src/interp_ext.c:310).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_crc32(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_crc32")
}

/// Port of C `ext_scan` (src/interp_ext.c:323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_scan(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_scan")
}

/// Port of C `bmi_pdep` (src/interp_ext.c:374).
fn bmi_pdep(v: u64, mask: u64) -> u64 {
    todo!("port bmi_pdep")
}

/// Port of C `bmi_pext` (src/interp_ext.c:383).
fn bmi_pext(v: u64, mask: u64) -> u64 {
    todo!("port bmi_pext")
}

/// Port of C `ext_bmi` (src/interp_ext.c:392).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_bmi(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_bmi")
}

/// Port of C `cpuid_brand` (src/interp_ext.c:489).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cpuid_brand(leaf: u32, regs: *mut u32) {
    todo!("port cpuid_brand")
}

/// Port of C `ext_cpuid` (src/interp_ext.c:501).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_cpuid(cpu: *mut Cpu) -> i32 {
    todo!("port ext_cpuid")
}

/// Port of C `ext_rdtsc_ns` (src/interp_ext.c:542).
fn ext_rdtsc_ns() -> u64 {
    todo!("port ext_rdtsc_ns")
}

/// Port of C `ext_rdtsc` (src/interp_ext.c:554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_rdtsc(cpu: *mut Cpu, rdtscp: i32) -> i32 {
    todo!("port ext_rdtsc")
}

/// Port of C `ext_xgetbv` (src/interp_ext.c:564).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_xgetbv(cpu: *mut Cpu) -> i32 {
    todo!("port ext_xgetbv")
}

/// Port of C `ext_fxsave` (src/interp_ext.c:575).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_fxsave(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_fxsave")
}

/// Port of C `ext_fxrstor` (src/interp_ext.c:587).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_fxrstor(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_fxrstor")
}

/// Port of C `ext_xsave` (src/interp_ext.c:598).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_xsave(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_xsave")
}

/// Port of C `ext_xrstor` (src/interp_ext.c:618).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_xrstor(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_xrstor")
}

/// Port of C `ext_misc` (src/interp_ext.c:654).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ext_misc(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ext_misc")
}

/// Port of C `ocerz_interp_ext` (src/interp_ext.c:696).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn interp_ext(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ocerz_interp_ext")
}
