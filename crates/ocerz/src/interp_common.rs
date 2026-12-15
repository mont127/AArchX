//! Shared inline operand machinery for the interpreter translation units.
//!
//! The stack pointer is RSP in long mode and ESP in i386 mode, so in 32-bit mode
//! every update wraps at 32 bits instead of 64, and the address is SS:ESP, which
//! wraps the same way.  The mode always comes from the decoded instruction,
//! never from a test inside the emitted code.  The plain push/pop entry points
//! delegate with mode32 = 0, which is the identity, so no 64-bit behaviour
//! changes; the JIT's 32-bit POP/RET express the same rule with a UXTW-indexed
//! load at zero instruction cost.
//!
//! The absolute gs:[0x58] form is special-cased.  Wine on macOS runs 64-bit PE
//! code with gs at the Darwin TSD and mirrors the TEB fields PE code reads into
//! the wine-reserved slots, but ThreadLocalStoragePointer is the one field that
//! changes after the mirror is taken - so a thread whose snapshot preceded its
//! TLS setup reads 0 and MSVC __declspec(thread) code crashes.  Slot 6 holds the
//! TEB self pointer on wine threads and is 0 on everything else, so indirecting
//! through it yields the live field and is self-selecting.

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
use crate::decode::X86Operand;
use crate::types::Vec128;

/// Port of C `ocerz_ea` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn ea(cpu: *const Cpu, insn: *const X86Insn, op: *const X86Operand) -> u64 {
    todo!("port ocerz_ea")
}

/// Port of C `ocerz_read_gpr` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn read_gpr(cpu: *const Cpu, reg: u32, size: i32, high8: i32) -> u64 {
    todo!("port ocerz_read_gpr")
}

/// Port of C `ocerz_write_gpr` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn write_gpr(cpu: *mut Cpu, reg: u32, size: i32, high8: i32, v: u64) {
    todo!("port ocerz_write_gpr")
}

/// Port of C `ocerz_read_op` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn read_op(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> u64 {
    todo!("port ocerz_read_op")
}

/// Port of C `ocerz_write_op` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn write_op(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, v: u64) {
    todo!("port ocerz_write_op")
}

/// Port of C `ocerz_read_op128` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn read_op128(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> Vec128 {
    todo!("port ocerz_read_op128")
}

/// Port of C `ocerz_write_op128` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn write_op128(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, v: Vec128) {
    todo!("port ocerz_write_op128")
}

/// Port of C `ocerz_stack_wrap` (include/ocerz/interp_common.h).
pub fn stack_wrap(sp: u64, mode32: i32) -> u64 {
    todo!("port ocerz_stack_wrap")
}

/// Port of C `ocerz_push_mode` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn push_mode(cpu: *mut Cpu, size: i32, v: u64, mode32: i32) {
    todo!("port ocerz_push_mode")
}

/// Port of C `ocerz_pop_mode` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn pop_mode(cpu: *mut Cpu, size: i32, mode32: i32) -> u64 {
    todo!("port ocerz_pop_mode")
}

/// Port of C `ocerz_push` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn push(cpu: *mut Cpu, size: i32, v: u64) {
    todo!("port ocerz_push")
}

/// Port of C `ocerz_pop` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn pop(cpu: *mut Cpu, size: i32) -> u64 {
    todo!("port ocerz_pop")
}
