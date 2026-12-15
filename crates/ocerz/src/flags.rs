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
#[inline]
pub fn mask(size: i32) -> u64 {
    if size >= 8 { !0u64 } else { (1u64 << (size * 8)) - 1 }
}

/// Port of C `ocerz_trunc` (include/ocerz/flags.h).
#[inline]
pub fn trunc(v: u64, size: i32) -> u64 {
    v & mask(size)
}

/// Port of C `ocerz_sext` (include/ocerz/flags.h).
#[inline]
pub fn sext(v: u64, size: i32) -> i64 {
    let shift = 64 - size * 8;
    (v.wrapping_shl(shift as u32) as i64).wrapping_shr(shift as u32)
}

/// Port of C `ocerz_msb` (include/ocerz/flags.h).
#[inline]
pub fn msb(v: u64, size: i32) -> i32 {
    ((v.wrapping_shr((size * 8 - 1) as u32)) & 1) as i32
}

/// Port of C `ocerz_flag_assign` (include/ocerz/flags.h).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
#[inline]
pub unsafe fn flag_assign(cpu: *mut Cpu, mask: u64, set: i32) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe {
        if set != 0 {
            (*cpu).rflags |= mask;
        } else {
            (*cpu).rflags &= !mask;
        }
    }
}

/// Port of C `ocerz_cc_pack` (include/ocerz/flags.h).
#[inline]
pub fn cc_pack(kind: u32, size: i32, aux: u32) -> u32 {
    kind | ((size as u32) << 8) | (aux << 16)
}

/// C `OCERZ_ARITH_FLAGS` (src/flags.c:16).
const ARITH_FLAGS: u64 =
    crate::cpu::CF | crate::cpu::PF | crate::cpu::AF | crate::cpu::ZF | crate::cpu::SF | crate::cpu::OF;

/// Port of C `szp_bits` (src/flags.c:18).
fn szp_bits(size: i32, res: u64) -> u64 {
    let mut f = 0;
    let res = res & mask(size);
    if res == 0 {
        f |= crate::cpu::ZF;
    }
    if msb(res, size) != 0 {
        f |= crate::cpu::SF;
    }
    if (res & 0xff).count_ones() & 1 == 0 {
        f |= crate::cpu::PF;
    }
    f
}

/// Port of C `put_arith` (src/flags.c:31).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
unsafe fn put_arith(cpu: *mut Cpu, f: u64) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { (*cpu).rflags = ((*cpu).rflags & !ARITH_FLAGS) | f };
}

/// Port of C `ocerz_flags_szp` (src/flags.c:36).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_szp(cpu: *mut Cpu, size: i32, res: u64) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe {
        (*cpu).rflags =
            ((*cpu).rflags & !(crate::cpu::PF | crate::cpu::ZF | crate::cpu::SF)) | szp_bits(size, res);
    }
}

/// Port of C `ocerz_flags_add` (src/flags.c:41).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_add(cpu: *mut Cpu, size: i32, a: u64, b: u64, cin: i32, res: u64) {
    let m = mask(size);
    let a = a & m;
    let b = b & m;
    let res = res & m;
    let mut f = szp_bits(size, res);
    if res < a || (cin != 0 && res == a) {
        f |= crate::cpu::CF;
    }
    if msb(!(a ^ b) & (a ^ res), size) != 0 {
        f |= crate::cpu::OF;
    }
    if (a ^ b ^ res) & 0x10 != 0 {
        f |= crate::cpu::AF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_sub` (src/flags.c:57).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_sub(cpu: *mut Cpu, size: i32, a: u64, b: u64, cin: i32, res: u64) {
    let m = mask(size);
    let a = a & m;
    let b = b & m;
    let res = res & m;
    let mut f = szp_bits(size, res);
    if b > a || (cin != 0 && b == a) {
        f |= crate::cpu::CF;
    }
    if msb((a ^ b) & (a ^ res), size) != 0 {
        f |= crate::cpu::OF;
    }
    if (a ^ b ^ res) & 0x10 != 0 {
        f |= crate::cpu::AF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_logic` (src/flags.c:73).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_logic(cpu: *mut Cpu, size: i32, res: u64) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, szp_bits(size, res)) };
}

/// Port of C `ocerz_flags_inc` (src/flags.c:78).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_inc(cpu: *mut Cpu, size: i32, res: u64) {
    let m = mask(size);
    let res = res & m;
    // SAFETY: caller guarantees `cpu` is valid.
    let mut f = szp_bits(size, res) | unsafe { (*cpu).rflags } & crate::cpu::CF;
    if res == 1u64.wrapping_shl((size * 8 - 1) as u32) {
        f |= crate::cpu::OF;
    }
    if res & 0xf == 0 {
        f |= crate::cpu::AF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_dec` (src/flags.c:90).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_dec(cpu: *mut Cpu, size: i32, res: u64) {
    let m = mask(size);
    let res = res & m;
    // SAFETY: caller guarantees `cpu` is valid.
    let mut f = szp_bits(size, res) | unsafe { (*cpu).rflags } & crate::cpu::CF;
    if res == (m >> 1) {
        f |= crate::cpu::OF;
    }
    if res & 0xf == 0xf {
        f |= crate::cpu::AF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_shl` (src/flags.c:102).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_shl(cpu: *mut Cpu, size: i32, val: u64, cnt: u32, res: u64) {
    let bits = size * 8;
    let val = val & mask(size);
    let res = res & mask(size);
    let mut f = szp_bits(size, res);
    let mut cf = 0;
    if cnt <= bits as u32 {
        cf = (val.wrapping_shr((bits as u32).wrapping_sub(cnt)) & 1) as i32;
    }
    if cf != 0 {
        f |= crate::cpu::CF;
    }
    if (cf ^ msb(res, size)) & 1 != 0 {
        f |= crate::cpu::OF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_shr` (src/flags.c:118).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_shr(cpu: *mut Cpu, size: i32, val: u64, cnt: u32, res: u64) {
    let bits = size * 8;
    let val = val & mask(size);
    let res = res & mask(size);
    let mut f = szp_bits(size, res);
    if cnt <= bits as u32 && (val.wrapping_shr(cnt.wrapping_sub(1)) & 1) != 0 {
        f |= crate::cpu::CF;
    }
    if msb(val, size) != 0 {
        f |= crate::cpu::OF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_shrd` (src/flags.c:131).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_shrd(cpu: *mut Cpu, size: i32, val: u64, cnt: u32, res: u64) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe {
        flags_shr(cpu, size, val, cnt, res);
        if cnt == 1 {
            flag_assign(cpu, crate::cpu::OF, msb(val ^ res, size));
        }
    }
}

/// Port of C `ocerz_flags_sar` (src/flags.c:138).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_sar(cpu: *mut Cpu, size: i32, val: u64, cnt: u32, res: u64) {
    let res = res & mask(size);
    let sval = sext(val, size);
    let mut f = szp_bits(size, res);
    let mut shift = cnt.wrapping_sub(1);
    if shift > 63 {
        shift = 63;
    }
    if (sval.wrapping_shr(shift) as u64) & 1 != 0 {
        f |= crate::cpu::CF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_mul` (src/flags.c:151).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_mul(cpu: *mut Cpu, size: i32, _lo: u64, hi: u64) {
    let mut f = 0;
    if hi & mask(size) != 0 {
        f |= crate::cpu::CF | crate::cpu::OF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_imul` (src/flags.c:160).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_imul(cpu: *mut Cpu, size: i32, lo: u64, hi: u64) {
    let m = mask(size);
    let sign = if msb(lo, size) != 0 { m } else { 0 };
    let mut f = 0;
    if (hi & m) != sign {
        f |= crate::cpu::CF | crate::cpu::OF;
    }
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, f) };
}

/// Port of C `ocerz_flags_materialize` (src/flags.c:170).
///
/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_flags_materialize(cpu: *mut Cpu) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe {
        let op = (*cpu).cc_op;
        if op == CC_NONE {
            return;
        }
        let kind = op & 0xff;
        let size = ((op >> 8) & 0xff) as i32;
        let cin = ((op >> 16) & 1) as i32;
        let s = (*cpu).cc_src;
        let d = (*cpu).cc_dst;
        let cnt = d as u32;
        match kind {
            CC_ADD => flags_add(cpu, size, s, d, cin, s.wrapping_add(d).wrapping_add(cin as u64)),
            CC_SUB => flags_sub(cpu, size, s, d, cin, s.wrapping_sub(d).wrapping_sub(cin as u64)),
            CC_LOGIC => flags_logic(cpu, size, d),
            CC_INC => {
                flag_assign(cpu, crate::cpu::CF, (s & 1) as i32);
                flags_inc(cpu, size, d);
            }
            CC_DEC => {
                flag_assign(cpu, crate::cpu::CF, (s & 1) as i32);
                flags_dec(cpu, size, d);
            }
            CC_SHL => flags_shl(cpu, size, s, cnt, s.wrapping_shl(cnt)),
            CC_SHR => flags_shr(cpu, size, s, cnt, (s & mask(size)).wrapping_shr(cnt)),
            CC_SAR => flags_sar(cpu, size, s, cnt, sext(s, size).wrapping_shr(cnt) as u64),
            CC_SHLD => flags_shl(cpu, size, s, op >> 16, d),
            CC_SHRD => flags_shrd(cpu, size, s, op >> 16, d),
            CC_MUL => flags_mul(cpu, size, s, d),
            CC_IMUL => flags_imul(cpu, size, s, d),
            _ => {}
        }
        (*cpu).cc_op = CC_NONE;
    }
}

/// Port of C `ocerz_cc_eval` (src/flags.c:224).
///
/// # Safety
///
/// `cpu` must be a valid pointer.
pub unsafe fn cc_eval(cpu: *const Cpu, cc: u32) -> i32 {
    // SAFETY: caller guarantees `cpu` is valid.
    let f = unsafe { (*cpu).rflags };
    let cf = f & crate::cpu::CF != 0;
    let zf = f & crate::cpu::ZF != 0;
    let sf = f & crate::cpu::SF != 0;
    let of = f & crate::cpu::OF != 0;
    let pf = f & crate::cpu::PF != 0;
    let mut r = match cc >> 1 {
        0 => of,
        1 => cf,
        2 => zf,
        3 => cf || zf,
        4 => sf,
        5 => pf,
        6 => sf != of,
        _ => zf || sf != of,
    };
    if cc & 1 != 0 {
        r = !r;
    }
    r as i32
}
