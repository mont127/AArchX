//! Eager RFLAGS computation: the bit-for-bit x86 flag reference the JIT's
//! deferred-record paths must agree with, and the interpreter's flag source.
//! A double shift records the original destination and the joined result,
//! with the nonzero count in the high half of cc_op rather than cc_dst. For
//! SHRD by one, OF reports a change of sign, not the original sign as for SHR.
//!
//! Where the architecture says "undefined" this file follows Rosetta, since
//! Rosetta is the golden oracle the guest tests are generated against.  MUL and
//! IMUL define CF and OF only - SF, ZF, AF and PF are architecturally undefined,
//! and Rosetta leaves all four clear regardless of the result or the flags going
//! in (probed 2026-09-03), so that is what is produced here.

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

/// C `OCERZ_CC_NONE`.
pub const CC_NONE: u32 = 0;

/// C `OCERZ_CC_ADD`.
pub const CC_ADD: u32 = 1;

/// C `OCERZ_CC_SUB`.
pub const CC_SUB: u32 = 2;

/// C `OCERZ_CC_LOGIC`.
pub const CC_LOGIC: u32 = 3;

/// C `OCERZ_CC_INC`.
pub const CC_INC: u32 = 4;

/// C `OCERZ_CC_DEC`.
pub const CC_DEC: u32 = 5;

/// C `OCERZ_CC_SHL`.
pub const CC_SHL: u32 = 6;

/// C `OCERZ_CC_SHR`.
pub const CC_SHR: u32 = 7;

/// C `OCERZ_CC_SAR`.
pub const CC_SAR: u32 = 8;

/// C `OCERZ_CC_MUL`.
pub const CC_MUL: u32 = 9;

/// C `OCERZ_CC_IMUL`.
pub const CC_IMUL: u32 = 10;

/// C `OCERZ_CC_SHLD`.
pub const CC_SHLD: u32 = 11;

/// C `OCERZ_CC_SHRD`.
pub const CC_SHRD: u32 = 12;

/// Port of C `ocerz_mask` (include/ocerz/flags.h).
pub fn mask(size: i32) -> u64 {
    todo!("port ocerz_mask")
}

/// Port of C `ocerz_trunc` (include/ocerz/flags.h).
pub fn trunc(v: u64, size: i32) -> u64 {
    todo!("port ocerz_trunc")
}

/// Port of C `ocerz_sext` (include/ocerz/flags.h).
pub fn sext(v: u64, size: i32) -> i64 {
    todo!("port ocerz_sext")
}

/// Port of C `ocerz_msb` (include/ocerz/flags.h).
pub fn msb(v: u64, size: i32) -> i32 {
    todo!("port ocerz_msb")
}

/// Port of C `ocerz_flag_assign` (include/ocerz/flags.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flag_assign(cpu: *mut Cpu, mask: u64, set: i32) {
    todo!("port ocerz_flag_assign")
}

/// Port of C `ocerz_cc_pack` (include/ocerz/flags.h).
pub fn cc_pack(kind: u32, size: i32, aux: u32) -> u32 {
    todo!("port ocerz_cc_pack")
}

/// C `OCERZ_ARITH_FLAGS` (src/flags.c:16).
const ARITH_FLAGS: u64 =
    crate::cpu::CF | crate::cpu::PF | crate::cpu::AF | crate::cpu::ZF | crate::cpu::SF | crate::cpu::OF;

/// Port of C `szp_bits` (src/flags.c:18).
fn szp_bits(size: i32, res: u64) -> u64 {
    todo!("port szp_bits")
}

/// Port of C `put_arith` (src/flags.c:31).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn put_arith(cpu: *mut Cpu, f: u64) {
    todo!("port put_arith")
}

/// Port of C `ocerz_flags_szp` (src/flags.c:36).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_szp(cpu: *mut Cpu, size: i32, res: u64) {
    todo!("port ocerz_flags_szp")
}

/// Port of C `ocerz_flags_add` (src/flags.c:41).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_add(cpu: *mut Cpu, size: i32, a: u64, b: u64, cin: i32, res: u64) {
    todo!("port ocerz_flags_add")
}

/// Port of C `ocerz_flags_sub` (src/flags.c:57).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_sub(cpu: *mut Cpu, size: i32, a: u64, b: u64, cin: i32, res: u64) {
    todo!("port ocerz_flags_sub")
}

/// Port of C `ocerz_flags_logic` (src/flags.c:73).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_logic(cpu: *mut Cpu, size: i32, res: u64) {
    todo!("port ocerz_flags_logic")
}

/// Port of C `ocerz_flags_inc` (src/flags.c:78).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_inc(cpu: *mut Cpu, size: i32, res: u64) {
    todo!("port ocerz_flags_inc")
}

/// Port of C `ocerz_flags_dec` (src/flags.c:90).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_dec(cpu: *mut Cpu, size: i32, res: u64) {
    todo!("port ocerz_flags_dec")
}

/// Port of C `ocerz_flags_shl` (src/flags.c:102).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_shl(cpu: *mut Cpu, size: i32, val: u64, cnt: u32, res: u64) {
    todo!("port ocerz_flags_shl")
}

/// Port of C `ocerz_flags_shr` (src/flags.c:118).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_shr(cpu: *mut Cpu, size: i32, val: u64, cnt: u32, res: u64) {
    todo!("port ocerz_flags_shr")
}

/// Port of C `ocerz_flags_shrd` (src/flags.c:131).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_shrd(cpu: *mut Cpu, size: i32, val: u64, cnt: u32, res: u64) {
    todo!("port ocerz_flags_shrd")
}

/// Port of C `ocerz_flags_sar` (src/flags.c:138).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_sar(cpu: *mut Cpu, size: i32, val: u64, cnt: u32, res: u64) {
    todo!("port ocerz_flags_sar")
}

/// Port of C `ocerz_flags_mul` (src/flags.c:151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_mul(cpu: *mut Cpu, size: i32, lo: u64, hi: u64) {
    todo!("port ocerz_flags_mul")
}

/// Port of C `ocerz_flags_imul` (src/flags.c:160).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_imul(cpu: *mut Cpu, size: i32, lo: u64, hi: u64) {
    todo!("port ocerz_flags_imul")
}

/// Port of C `ocerz_flags_materialize` (src/flags.c:170).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_flags_materialize(cpu: *mut Cpu) {
    todo!("port ocerz_flags_materialize")
}

/// Port of C `ocerz_cc_eval` (src/flags.c:224).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cc_eval(cpu: *const Cpu, cc: u32) -> i32 {
    todo!("port ocerz_cc_eval")
}
