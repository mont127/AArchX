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

use crate::cpu::Cpu;

pub const CC_NONE: u32 = 0;

pub const CC_ADD: u32 = 1;

pub const CC_SUB: u32 = 2;

pub const CC_LOGIC: u32 = 3;

pub const CC_INC: u32 = 4;

pub const CC_DEC: u32 = 5;

pub const CC_SHL: u32 = 6;

pub const CC_SHR: u32 = 7;

pub const CC_SAR: u32 = 8;

pub const CC_MUL: u32 = 9;

pub const CC_IMUL: u32 = 10;

pub const CC_SHLD: u32 = 11;

pub const CC_SHRD: u32 = 12;

#[inline]
pub fn mask(size: i32) -> u64 {
    if size >= 8 { !0u64 } else { (1u64 << (size * 8)) - 1 }
}

#[inline]
pub fn trunc(v: u64, size: i32) -> u64 {
    v & mask(size)
}

#[inline]
pub fn sext(v: u64, size: i32) -> i64 {
    let shift = 64 - size * 8;
    (v.wrapping_shl(shift as u32) as i64).wrapping_shr(shift as u32)
}

#[inline]
pub fn msb(v: u64, size: i32) -> i32 {
    ((v.wrapping_shr((size * 8 - 1) as u32)) & 1) as i32
}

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

#[inline]
pub fn cc_pack(kind: u32, size: i32, aux: u32) -> u32 {
    kind | ((size as u32) << 8) | (aux << 16)
}

const ARITH_FLAGS: u64 =
    crate::cpu::CF | crate::cpu::PF | crate::cpu::AF | crate::cpu::ZF | crate::cpu::SF | crate::cpu::OF;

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

/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
unsafe fn put_arith(cpu: *mut Cpu, f: u64) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { (*cpu).rflags = ((*cpu).rflags & !ARITH_FLAGS) | f };
}

/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_szp(cpu: *mut Cpu, size: i32, res: u64) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe {
        (*cpu).rflags = ((*cpu).rflags & !(crate::cpu::PF | crate::cpu::ZF | crate::cpu::SF)) | szp_bits(size, res);
    }
}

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

/// # Safety
///
/// `cpu` must be a valid, exclusively accessible pointer.
pub unsafe fn flags_logic(cpu: *mut Cpu, size: i32, res: u64) {
    // SAFETY: caller guarantees `cpu` is valid.
    unsafe { put_arith(cpu, szp_bits(size, res)) };
}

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
