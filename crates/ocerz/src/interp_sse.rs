//! The SSE through SSE4.1 interpreter tier, and the AVX forms layered on it.
//!
//! A VEX.128 instruction is the legacy SSE op with its first source taken from
//! VEX.vvvv instead of the destination, and the upper half of the destination
//! ymm zeroed - so the legacy implementations are reused with the first source
//! chosen per encoding, and the merge forms take their untouched part from vvvv
//! rather than from dst.  A VEX.256 instruction is executed twice: once on the
//! low 128-bit halves, once with the involved registers swapped for their ymm
//! upper halves and memory operands 16 bytes further on.  Ops that cross the
//! 128-bit lanes - widening and narrowing converts, broadcasts, 128-bit
//! insert/extract, mask and test - cannot be done that way and are written out
//! in full.
//!
//! The pcmpXstrY string units follow the architectural imm8 layout directly
//! (`[1:0]` element format, `[3:2]` aggregation, `[5:4]` polarity, `[6]` index/mask
//! selection) rather than enumerating the named mnemonics, and the horizontal
//! adds are summed in the pairwise order the SDM specifies.  Equal-ordered
//! aggregation compares the needle only as far as the end of the 16-byte block,
//! so a match that starts near the end counts as a partial match there - SSE4.2
//! strstr relies on it to find a needle that straddles two blocks.  ocerz used to
//! call that a mismatch, so Steam never found "%language%" in the path
//! "public\\steambootstrapper_%language%.txt", loaded no localization and
//! stopped on an assert right after logging in; sse42_test's "tail" cases pin
//! it.  The JIT does not translate VEX at all, so everything here is also the
//! only implementation those instructions have.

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
use crate::cpu::{AF, CF, OF, PF, SF, ZF};
use crate::decode::X86Insn;
use crate::decode::X86Operand;
use crate::decode::*;
use crate::flags::flag_assign;
use crate::interp::STEP_OK;
use crate::interp_common::{ea, read_op, read_op128, write_gpr, write_op, write_op128};
use crate::mem::{ld, ocerz_st as st};
use crate::types::EUNSUP;
use crate::types::Vec128;
use crate::vm::Vm;

// TODO(port): C function-like macro `OP` at src/interp_sse.c:32

/// C `vec` (interp_sse.c:34).
#[repr(C)]
#[derive(Clone, Copy)]
pub union XVec {
    pub q: Vec128,
    pub f: [f32; 4],
    pub d: [f64; 2],
    pub i8: [i8; 16],
    pub u8: [u8; 16],
    pub i16: [i16; 8],
    pub u16: [u16; 8],
    pub i32: [i32; 4],
    pub u32: [u32; 4],
    pub i64: [i64; 2],
    pub u64: [u64; 2],
}

const _: () = {
    assert!(core::mem::offset_of!(XVec, q) == 0);
    assert!(core::mem::offset_of!(XVec, f) == 0);
    assert!(core::mem::offset_of!(XVec, d) == 0);
    assert!(core::mem::offset_of!(XVec, i8) == 0);
    assert!(core::mem::offset_of!(XVec, u8) == 0);
    assert!(core::mem::offset_of!(XVec, i16) == 0);
    assert!(core::mem::offset_of!(XVec, u16) == 0);
    assert!(core::mem::offset_of!(XVec, i32) == 0);
    assert!(core::mem::offset_of!(XVec, u32) == 0);
    assert!(core::mem::offset_of!(XVec, i64) == 0);
    assert!(core::mem::offset_of!(XVec, u64) == 0);
    assert!(core::mem::size_of::<XVec>() == 16);
    assert!(core::mem::align_of::<XVec>() == 8);
};

impl Default for XVec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `vec_of` (src/interp_sse.c:48).
fn vec_of(q: Vec128) -> XVec {
    XVec { q }
}

/// Port of C `vec_read` (src/interp_sse.c:55).
///
/// # Safety
///
/// `cpu`, `insn` and `op` valid.
unsafe fn vec_read(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> XVec {
    // SAFETY: per the contract.
    vec_of(unsafe { read_op128(cpu, insn, op) })
}

/// Port of C `vec_write` (src/interp_sse.c:60).
///
/// # Safety
///
/// `cpu`, `insn` and `op` valid.
unsafe fn vec_write(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, v: XVec) {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe { write_op128(cpu, insn, op, v.q) }
}

/// Port of C `src1_of` (src/interp_sse.c:65): the first source, vvvv under VEX.
///
/// # Safety
///
/// `cpu`, `insn` and `d` valid.
unsafe fn src1_of(cpu: *mut Cpu, insn: *const X86Insn, d: *const X86Operand) -> XVec {
    // SAFETY: per the contract.
    unsafe {
        let r = if u64::from((*insn).vex) & VEX_NDS != 0 {
            (*insn).vvvv
        } else {
            (*d).reg
        };
        vec_of(*xmm(cpu, r))
    }
}

/// Port of C `f2bits` (src/interp_sse.c:70).
fn f2bits(f: f32) -> u32 {
    f.to_bits()
}

/// Port of C `d2bits` (src/interp_sse.c:77).
fn d2bits(d: f64) -> u64 {
    d.to_bits()
}

/// Port of C `sat_s8` (src/interp_sse.c:84).
fn sat_s8(v: i32) -> i8 {
    v.clamp(-128, 127) as i8
}

/// Port of C `sat_u8` (src/interp_sse.c:93).
fn sat_u8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Port of C `sat_s16` (src/interp_sse.c:102).
fn sat_s16(v: i32) -> i16 {
    v.clamp(-32768, 32767) as i16
}

/// Port of C `sat_u16` (src/interp_sse.c:111).
fn sat_u16(v: i32) -> u16 {
    v.clamp(0, 65535) as u16
}

/// Port of C `minf_x86` (src/interp_sse.c:120): the second operand unless the first is less (NaN, equal zeros).
fn minf_x86(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

/// Port of C `maxf_x86` (src/interp_sse.c:125).
fn maxf_x86(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// Port of C `mind_x86` (src/interp_sse.c:130).
fn mind_x86(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

/// Port of C `maxd_x86` (src/interp_sse.c:135).
fn maxd_x86(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

/// Port of C `cmp_pred_f` (src/interp_sse.c:140).
fn cmp_pred_f(a: f32, b: f32, pred: i32) -> i32 {
    cmp_pred(a.is_nan() || b.is_nan(), a < b, a == b, a > b, pred)
}

/// Port of C `cmp_pred_d` (src/interp_sse.c:163).
fn cmp_pred_d(a: f64, b: f64, pred: i32) -> i32 {
    cmp_pred(a.is_nan() || b.is_nan(), a < b, a == b, a > b, pred)
}

/// Port of C `set_comis_flags` (src/interp_sse.c:186).
///
/// # Safety
///
/// `cpu` valid.
unsafe fn set_comis_flags(cpu: *mut Cpu, unord: i32, lt: i32, eq: i32) {
    // SAFETY: per the contract.
    unsafe {
        flag_assign(cpu, OF, 0);
        flag_assign(cpu, SF, 0);
        flag_assign(cpu, AF, 0);
        if unord != 0 {
            flag_assign(cpu, ZF, 1);
            flag_assign(cpu, PF, 1);
            flag_assign(cpu, CF, 1);
        } else {
            flag_assign(cpu, PF, 0);
            flag_assign(cpu, ZF, eq);
            flag_assign(cpu, CF, lt);
        }
    }
}

/// Port of C `cvt_f2i32` (src/interp_sse.c:202): x86's integer indefinite out of range; the current rounding
/// mode unless truncating.
fn cvt_f2i32(f: f32, trunc_mode: i32) -> i32 {
    if f.is_nan() || f >= 2_147_483_648.0 || f < -2_147_483_648.0 {
        return i32::MIN;
    }
    if trunc_mode != 0 {
        f.trunc() as i32
    } else {
        lrintf(f) as i32
    }
}

/// Port of C `cvt_f2i64` (src/interp_sse.c:209).
fn cvt_f2i64(f: f32, trunc_mode: i32) -> i64 {
    if f.is_nan() || f >= 9_223_372_036_854_775_808.0 || f < -9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    if trunc_mode != 0 { f.trunc() as i64 } else { llrintf(f) }
}

/// Port of C `cvt_d2i32` (src/interp_sse.c:216).
fn cvt_d2i32(d: f64, trunc_mode: i32) -> i32 {
    if d.is_nan() || d >= 2_147_483_648.0 || d < -2_147_483_648.0 {
        return i32::MIN;
    }
    if trunc_mode != 0 {
        d.trunc() as i32
    } else {
        lrint(d) as i32
    }
}

/// Port of C `cvt_d2i64` (src/interp_sse.c:223).
fn cvt_d2i64(d: f64, trunc_mode: i32) -> i64 {
    if d.is_nan() || d >= 9_223_372_036_854_775_808.0 || d < -9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    if trunc_mode != 0 { d.trunc() as i64 } else { llrint(d) }
}

/// Port of C `round_imm_f` (src/interp_sse.c:230): roundps's immediate; bit 2 takes the current mode.
fn round_imm_f(f: f32, imm: i32) -> f32 {
    if imm & 4 != 0 {
        return rintf(f);
    }
    match imm & 3 {
        0 => rintf(f),
        1 => f.floor(),
        2 => f.ceil(),
        _ => f.trunc(),
    }
}

/// Port of C `round_imm_d` (src/interp_sse.c:242).
fn round_imm_d(d: f64, imm: i32) -> f64 {
    if imm & 4 != 0 {
        return rint(d);
    }
    match imm & 3 {
        0 => rint(d),
        1 => d.floor(),
        2 => d.ceil(),
        _ => d.trunc(),
    }
}

/// Port of C `do_moves` (src/interp_sse.c:254).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_moves(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let op = u32::from(i.op);
        if u64::from(i.vex) & VEX_NDS != 0 && dk == OPK_XMM {
            let src = if sk == OPK_XMM {
                *xmm(cpu, s.reg)
            } else {
                Vec128 { lo: 0, hi: 0 }
            };
            let mut r = *xmm(cpu, i.vvvv);
            match op {
                OP_MOVSS => r.lo = (r.lo & !0xffff_ffff) | u64::from(src.lo as u32),
                OP_MOVSDX => r.lo = src.lo,
                OP_MOVLPS => r.lo = ld(ea(cpu, insn, s), 8),
                OP_MOVHPS => r.hi = ld(ea(cpu, insn, s), 8),
                OP_MOVLHPS => r.hi = src.lo,
                OP_MOVHLPS => r.lo = src.hi,
                _ => return EUNSUP,
            }
            *xmm(cpu, d.reg) = r;
            return OK;
        }
        match op {
            OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU => write_op128(cpu, insn, d, read_op128(cpu, insn, s)),
            OP_MOVSS => {
                if dk == OPK_XMM && sk == OPK_XMM {
                    let v = xmm(cpu, s.reg).lo as u32;
                    let x = xmm(cpu, d.reg);
                    x.lo = (x.lo & !0xffff_ffff) | u64::from(v);
                } else if dk == OPK_XMM {
                    *xmm(cpu, d.reg) = Vec128 {
                        lo: ld(ea(cpu, insn, s), 4) & 0xffff_ffff,
                        hi: 0,
                    };
                } else {
                    st(ea(cpu, insn, d), 4, u64::from(xmm(cpu, s.reg).lo as u32));
                }
            }
            OP_MOVSDX => {
                if dk == OPK_XMM && sk == OPK_XMM {
                    xmm(cpu, d.reg).lo = xmm(cpu, s.reg).lo;
                } else if dk == OPK_XMM {
                    *xmm(cpu, d.reg) = Vec128 {
                        lo: ld(ea(cpu, insn, s), 8),
                        hi: 0,
                    };
                } else {
                    st(ea(cpu, insn, d), 8, xmm(cpu, s.reg).lo);
                }
            }
            OP_MOVD => {
                if dk == OPK_XMM {
                    let v = read_op(cpu, insn, s) as u32;
                    *xmm(cpu, d.reg) = Vec128 {
                        lo: u64::from(v),
                        hi: 0,
                    };
                } else {
                    write_op(cpu, insn, d, u64::from(xmm(cpu, s.reg).lo as u32));
                }
            }
            OP_MOVQX => {
                if dk == OPK_XMM && sk == OPK_XMM {
                    *xmm(cpu, d.reg) = Vec128 {
                        lo: xmm(cpu, s.reg).lo,
                        hi: 0,
                    };
                } else if dk == OPK_XMM && sk == OPK_MEM {
                    *xmm(cpu, d.reg) = Vec128 {
                        lo: ld(ea(cpu, insn, s), 8),
                        hi: 0,
                    };
                } else if dk == OPK_XMM {
                    *xmm(cpu, d.reg) = Vec128 {
                        lo: read_op(cpu, insn, s),
                        hi: 0,
                    };
                } else if dk == OPK_MEM {
                    st(ea(cpu, insn, d), 8, xmm(cpu, s.reg).lo);
                } else {
                    write_op(cpu, insn, d, xmm(cpu, s.reg).lo);
                }
            }
            OP_MOVLPS => {
                if dk == OPK_XMM {
                    xmm(cpu, d.reg).lo = ld(ea(cpu, insn, s), 8);
                } else {
                    st(ea(cpu, insn, d), 8, xmm(cpu, s.reg).lo);
                }
            }
            OP_MOVHPS => {
                if dk == OPK_XMM {
                    xmm(cpu, d.reg).hi = ld(ea(cpu, insn, s), 8);
                } else {
                    st(ea(cpu, insn, d), 8, xmm(cpu, s.reg).hi);
                }
            }
            OP_MOVLHPS => xmm(cpu, d.reg).hi = xmm(cpu, s.reg).lo,
            OP_MOVHLPS => xmm(cpu, d.reg).lo = xmm(cpu, s.reg).hi,
            OP_MOVMSKPS | OP_MOVMSKPD | OP_PMOVMSKB => {
                let v = vec_of(*xmm(cpu, s.reg));
                let mut m = 0u32;
                match op {
                    OP_MOVMSKPS => (0..4).for_each(|k| m |= (v.u32[k] >> 31) << k),
                    OP_MOVMSKPD => (0..2).for_each(|k| m |= ((v.u64[k] >> 63) as u32) << k),
                    _ => (0..16).for_each(|k| m |= u32::from(v.u8[k] >> 7) << k),
                }
                write_gpr(cpu, u32::from(d.reg), 4, 0, u64::from(m));
            }
            OP_MOVSHDUP | OP_MOVSLDUP => {
                let sv = vec_read(cpu, insn, s);
                let o = usize::from(op == OP_MOVSHDUP);
                let r = XVec {
                    u32: [sv.u32[o], sv.u32[o], sv.u32[2 + o], sv.u32[2 + o]],
                };
                vec_write(cpu, insn, d, r);
            }
            OP_MOVDDUP => {
                let lo = if sk == OPK_XMM {
                    xmm(cpu, s.reg).lo
                } else {
                    ld(ea(cpu, insn, s), 8)
                };
                vec_write(cpu, insn, d, XVec { u64: [lo, lo] });
            }
            _ => return EUNSUP,
        }
    }
    OK
}

/// Port of C `fixnan_d` (src/interp_sse.c:412): x86's NaN result: the first NaN operand quieted, else the
/// default NaN (negative, unlike arm64's).
fn fixnan_d(a: f64, b: f64, res: f64) -> f64 {
    if !res.is_nan() {
        return res;
    }
    let u = if a.is_nan() {
        a.to_bits() | 0x0008_0000_0000_0000
    } else if b.is_nan() {
        b.to_bits() | 0x0008_0000_0000_0000
    } else {
        0xfff8_0000_0000_0000
    };
    f64::from_bits(u)
}

/// Port of C `fixnan_f` (src/interp_sse.c:430).
fn fixnan_f(a: f32, b: f32, res: f32) -> f32 {
    if !res.is_nan() {
        return res;
    }
    let u = if a.is_nan() {
        a.to_bits() | 0x0040_0000
    } else if b.is_nan() {
        b.to_bits() | 0x0040_0000
    } else {
        0xffc0_0000
    };
    f32::from_bits(u)
}

/// Port of C `do_fp_arith` (src/interp_sse.c:448).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_fp_arith(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let a = src1_of(cpu, insn, d);
        let b = vec_read(cpu, insn, s);
        let mut r = a;
        let (af, bf, ad, bd) = (a.f, b.f, a.d, b.d);
        let mut pf =
            |n: usize, f: fn(f32, f32) -> f32| (0..n).for_each(|k| r.f[k] = fixnan_f(af[k], bf[k], f(af[k], bf[k])));
        match u32::from(i.op) {
            OP_ADDPS => pf(4, |x, y| x + y),
            OP_SUBPS => pf(4, |x, y| x - y),
            OP_MULPS => pf(4, |x, y| x * y),
            OP_DIVPS => pf(4, |x, y| x / y),
            OP_ADDSS => pf(1, |x, y| x + y),
            OP_SUBSS => pf(1, |x, y| x - y),
            OP_MULSS => pf(1, |x, y| x * y),
            OP_DIVSS => pf(1, |x, y| x / y),
            _ => {}
        }
        let mut pd =
            |n: usize, f: fn(f64, f64) -> f64| (0..n).for_each(|k| r.d[k] = fixnan_d(ad[k], bd[k], f(ad[k], bd[k])));
        match u32::from(i.op) {
            OP_ADDPD => pd(2, |x, y| x + y),
            OP_SUBPD => pd(2, |x, y| x - y),
            OP_MULPD => pd(2, |x, y| x * y),
            OP_DIVPD => pd(2, |x, y| x / y),
            OP_ADDSD => pd(1, |x, y| x + y),
            OP_SUBSD => pd(1, |x, y| x - y),
            OP_MULSD => pd(1, |x, y| x * y),
            OP_DIVSD => pd(1, |x, y| x / y),
            _ => {}
        }
        match u32::from(i.op) {
            OP_ADDPS | OP_SUBPS | OP_MULPS | OP_DIVPS | OP_ADDSS | OP_SUBSS | OP_MULSS | OP_DIVSS | OP_ADDPD
            | OP_SUBPD | OP_MULPD | OP_DIVPD | OP_ADDSD | OP_SUBSD | OP_MULSD | OP_DIVSD => {}
            OP_HADDPS | OP_HSUBPS => {
                let add = u32::from(i.op) == OP_HADDPS;
                let h = |x: f32, y: f32| if add { x + y } else { x - y };
                r.f = [
                    fixnan_f(af[0], af[1], h(af[0], af[1])),
                    fixnan_f(af[2], af[3], h(af[2], af[3])),
                    fixnan_f(bf[0], bf[1], h(bf[0], bf[1])),
                    fixnan_f(bf[2], bf[3], h(bf[2], bf[3])),
                ];
            }
            OP_HADDPD | OP_HSUBPD => {
                let add = u32::from(i.op) == OP_HADDPD;
                let h = |x: f64, y: f64| if add { x + y } else { x - y };
                r.d = [
                    fixnan_d(ad[0], ad[1], h(ad[0], ad[1])),
                    fixnan_d(bd[0], bd[1], h(bd[0], bd[1])),
                ];
            }
            OP_ADDSUBPS => {
                for k in 0..4 {
                    let v = if k & 1 == 0 { af[k] - bf[k] } else { af[k] + bf[k] };
                    r.f[k] = fixnan_f(af[k], bf[k], v);
                }
            }
            OP_ADDSUBPD => {
                r.d[0] = fixnan_d(ad[0], bd[0], ad[0] - bd[0]);
                r.d[1] = fixnan_d(ad[1], bd[1], ad[1] + bd[1]);
            }
            OP_MINPS => (0..4).for_each(|k| r.f[k] = minf_x86(af[k], bf[k])),
            OP_MAXPS => (0..4).for_each(|k| r.f[k] = maxf_x86(af[k], bf[k])),
            OP_SQRTPS => (0..4).for_each(|k| r.f[k] = fixnan_f(bf[k], bf[k], bf[k].sqrt())),
            OP_RSQRTPS => (0..4).for_each(|k| r.f[k] = 1.0 / bf[k].sqrt()),
            OP_RCPPS => (0..4).for_each(|k| r.f[k] = 1.0 / bf[k]),
            OP_MINPD => (0..2).for_each(|k| r.d[k] = mind_x86(ad[k], bd[k])),
            OP_MAXPD => (0..2).for_each(|k| r.d[k] = maxd_x86(ad[k], bd[k])),
            OP_SQRTPD => (0..2).for_each(|k| r.d[k] = fixnan_d(bd[k], bd[k], bd[k].sqrt())),
            OP_MINSS => r.f[0] = minf_x86(af[0], bf[0]),
            OP_MAXSS => r.f[0] = maxf_x86(af[0], bf[0]),
            OP_SQRTSS => r.f[0] = fixnan_f(bf[0], bf[0], bf[0].sqrt()),
            OP_RSQRTSS => r.f[0] = 1.0 / bf[0].sqrt(),
            OP_RCPSS => r.f[0] = 1.0 / bf[0],
            OP_MINSD => r.d[0] = mind_x86(ad[0], bd[0]),
            OP_MAXSD => r.d[0] = maxd_x86(ad[0], bd[0]),
            OP_SQRTSD => r.d[0] = fixnan_d(bd[0], bd[0], bd[0].sqrt()),
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_logic` (src/interp_sse.c:528).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_logic(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let a = src1_of(cpu, insn, d).q;
        let b = read_op128(cpu, insn, &i.ops[1]);
        let f: fn(u64, u64) -> u64 = match u32::from(i.op) {
            OP_ANDPS | OP_PAND => |x, y| x & y,
            OP_ANDNPS | OP_PANDN => |x, y| !x & y,
            OP_ORPS | OP_POR => |x, y| x | y,
            OP_XORPS | OP_PXOR => |x, y| x ^ y,
            _ => return EUNSUP,
        };
        *xmm(cpu, d.reg) = Vec128 {
            lo: f(a.lo, b.lo),
            hi: f(a.hi, b.hi),
        };
    }
    OK
}

/// Port of C `do_cmpfp` (src/interp_sse.c:555).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_cmpfp(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let pred = (i.ops[2].imm & if i.vex != 0 { 0x1f } else { 7 }) as i32;
        let a = src1_of(cpu, insn, d);
        let b = vec_read(cpu, insn, &i.ops[1]);
        let mut r = a;
        match u32::from(i.op) {
            OP_CMPPS => (0..4).for_each(|k| r.u32[k] = ones32(cmp_pred_f(a.f[k], b.f[k], pred))),
            OP_CMPSS => r.u32[0] = ones32(cmp_pred_f(a.f[0], b.f[0], pred)),
            OP_CMPPD => (0..2).for_each(|k| r.u64[k] = ones64(cmp_pred_d(a.d[k], b.d[k], pred))),
            OP_CMPSDX => r.u64[0] = ones64(cmp_pred_d(a.d[0], b.d[0], pred)),
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_comis` (src/interp_sse.c:585).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_comis(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let a = src1_of(cpu, insn, &i.ops[0]);
        let b = vec_read(cpu, insn, &i.ops[1]);
        let (unord, lt, eq) = if u32::from(i.op) == OP_COMISS || u32::from(i.op) == OP_UCOMISS {
            let (x, y) = (a.f[0], b.f[0]);
            (x.is_nan() || y.is_nan(), x < y, x == y)
        } else {
            let (x, y) = (a.d[0], b.d[0]);
            (x.is_nan() || y.is_nan(), x < y, x == y)
        };
        set_comis_flags(cpu, i32::from(unord), i32::from(!unord && lt), i32::from(!unord && eq));
    }
    OK
}

/// Port of C `do_pcmp` (src/interp_sse.c:605).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_pcmp(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let a = src1_of(cpu, insn, d);
        let b = vec_read(cpu, insn, &i.ops[1]);
        let mut r = XVec::default();
        match u32::from(i.op) {
            OP_PCMPEQB => (0..16).for_each(|k| r.u8[k] = if a.u8[k] == b.u8[k] { 0xff } else { 0 }),
            OP_PCMPEQW => (0..8).for_each(|k| r.u16[k] = if a.u16[k] == b.u16[k] { 0xffff } else { 0 }),
            OP_PCMPEQD => (0..4).for_each(|k| r.u32[k] = ones32(i32::from(a.u32[k] == b.u32[k]))),
            OP_PCMPEQQ => (0..2).for_each(|k| r.u64[k] = ones64(i32::from(a.u64[k] == b.u64[k]))),
            OP_PCMPGTB => (0..16).for_each(|k| r.u8[k] = if a.i8[k] > b.i8[k] { 0xff } else { 0 }),
            OP_PCMPGTW => (0..8).for_each(|k| r.u16[k] = if a.i16[k] > b.i16[k] { 0xffff } else { 0 }),
            OP_PCMPGTD => (0..4).for_each(|k| r.u32[k] = ones32(i32::from(a.i32[k] > b.i32[k]))),
            OP_PCMPGTQ => (0..2).for_each(|k| r.u64[k] = ones64(i32::from(a.i64[k] > b.i64[k]))),
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_convert` (src/interp_sse.c:628).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_convert(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let op = u32::from(i.op);
        let lo32 = |x: &Vec128, f: f32| (x.lo & !0xffff_ffff) | u64::from(f2bits(f));
        if u64::from(i.vex) & VEX_NDS != 0 && u32::from(d.kind) == OPK_XMM {
            let mut base = *xmm(cpu, i.vvvv);
            if op == OP_CVTSS2SD || op == OP_CVTSD2SS {
                let b = vec_read(cpu, insn, s);
                if op == OP_CVTSS2SD {
                    base.lo = d2bits(f64::from(b.f[0]));
                } else {
                    base.lo = lo32(&base, b.d[0] as f32);
                }
                *xmm(cpu, d.reg) = base;
                return OK;
            }
            *xmm(cpu, d.reg) = base;
        }
        match op {
            OP_CVTSI2SS => {
                let g = read_op(cpu, insn, s);
                let f = if s.size == 8 { g as i64 as f32 } else { g as i32 as f32 };
                let x = xmm(cpu, d.reg);
                x.lo = lo32(x, f);
            }
            OP_CVTSI2SD => {
                let g = read_op(cpu, insn, s);
                let dv = if s.size == 8 {
                    g as i64 as f64
                } else {
                    f64::from(g as i32)
                };
                xmm(cpu, d.reg).lo = d2bits(dv);
            }
            OP_CVTSS2SI | OP_CVTTSS2SI => {
                let b = vec_read(cpu, insn, s);
                let t = i32::from(op == OP_CVTTSS2SI);
                let v = if d.size == 8 {
                    cvt_f2i64(b.f[0], t) as u64
                } else {
                    u64::from(cvt_f2i32(b.f[0], t) as u32)
                };
                write_op(cpu, insn, d, v);
            }
            OP_CVTSD2SI | OP_CVTTSD2SI => {
                let b = vec_read(cpu, insn, s);
                let t = i32::from(op == OP_CVTTSD2SI);
                let v = if d.size == 8 {
                    cvt_d2i64(b.d[0], t) as u64
                } else {
                    u64::from(cvt_d2i32(b.d[0], t) as u32)
                };
                write_op(cpu, insn, d, v);
            }
            OP_CVTSS2SD => {
                let b = vec_read(cpu, insn, s);
                xmm(cpu, d.reg).lo = d2bits(f64::from(b.f[0]));
            }
            OP_CVTSD2SS => {
                let b = vec_read(cpu, insn, s);
                let x = xmm(cpu, d.reg);
                x.lo = lo32(x, b.d[0] as f32);
            }
            OP_CVTPS2PD => {
                let b = vec_read(cpu, insn, s);
                *xmm(cpu, d.reg) = XVec {
                    d: [f64::from(b.f[0]), f64::from(b.f[1])],
                }
                .q;
            }
            OP_CVTPD2PS => {
                let b = vec_read(cpu, insn, s);
                *xmm(cpu, d.reg) = XVec {
                    f: [b.d[0] as f32, b.d[1] as f32, 0.0, 0.0],
                }
                .q;
            }
            OP_CVTDQ2PS => {
                let b = vec_read(cpu, insn, s);
                *xmm(cpu, d.reg) = XVec {
                    f: b.i32.map(|v| v as f32),
                }
                .q;
            }
            OP_CVTPS2DQ | OP_CVTTPS2DQ => {
                let b = vec_read(cpu, insn, s);
                let t = i32::from(op == OP_CVTTPS2DQ);
                *xmm(cpu, d.reg) = XVec {
                    i32: b.f.map(|f| cvt_f2i32(f, t)),
                }
                .q;
            }
            OP_CVTDQ2PD => {
                let b = vec_read(cpu, insn, s);
                *xmm(cpu, d.reg) = XVec {
                    d: [f64::from(b.i32[0]), f64::from(b.i32[1])],
                }
                .q;
            }
            OP_CVTPD2DQ | OP_CVTTPD2DQ => {
                let b = vec_read(cpu, insn, s);
                let t = i32::from(op == OP_CVTTPD2DQ);
                *xmm(cpu, d.reg) = XVec {
                    i32: [cvt_d2i32(b.d[0], t), cvt_d2i32(b.d[1], t), 0, 0],
                }
                .q;
            }
            _ => return EUNSUP,
        }
    }
    OK
}

/// Port of C `do_int_arith` (src/interp_sse.c:747).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_int_arith(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let a = src1_of(cpu, insn, d);
        let b = vec_read(cpu, insn, &i.ops[1]);
        let mut r = a;
        let (au8, bu8, ai8, bi8) = (a.u8, b.u8, a.i8, b.i8);
        let (au16, bu16, ai16, bi16) = (a.u16, b.u16, a.i16, b.i16);
        let (au32, bu32, ai32, bi32) = (a.u32, b.u32, a.i32, b.i32);
        let (au64, bu64) = (a.u64, b.u64);
        match u32::from(i.op) {
            OP_PADDB => (0..16).for_each(|k| r.u8[k] = au8[k].wrapping_add(bu8[k])),
            OP_PADDW => (0..8).for_each(|k| r.u16[k] = au16[k].wrapping_add(bu16[k])),
            OP_PADDD => (0..4).for_each(|k| r.u32[k] = au32[k].wrapping_add(bu32[k])),
            OP_PADDQ => (0..2).for_each(|k| r.u64[k] = au64[k].wrapping_add(bu64[k])),
            OP_PSUBB => (0..16).for_each(|k| r.u8[k] = au8[k].wrapping_sub(bu8[k])),
            OP_PSUBW => (0..8).for_each(|k| r.u16[k] = au16[k].wrapping_sub(bu16[k])),
            OP_PSUBD => (0..4).for_each(|k| r.u32[k] = au32[k].wrapping_sub(bu32[k])),
            OP_PSUBQ => (0..2).for_each(|k| r.u64[k] = au64[k].wrapping_sub(bu64[k])),
            OP_PADDSB => (0..16).for_each(|k| r.i8[k] = sat_s8(i32::from(ai8[k]) + i32::from(bi8[k]))),
            OP_PADDSW => (0..8).for_each(|k| r.i16[k] = sat_s16(i32::from(ai16[k]) + i32::from(bi16[k]))),
            OP_PADDUSB => (0..16).for_each(|k| r.u8[k] = sat_u8(i32::from(au8[k]) + i32::from(bu8[k]))),
            OP_PADDUSW => (0..8).for_each(|k| r.u16[k] = sat_u16(i32::from(au16[k]) + i32::from(bu16[k]))),
            OP_PSUBSB => (0..16).for_each(|k| r.i8[k] = sat_s8(i32::from(ai8[k]) - i32::from(bi8[k]))),
            OP_PSUBSW => (0..8).for_each(|k| r.i16[k] = sat_s16(i32::from(ai16[k]) - i32::from(bi16[k]))),
            OP_PSUBUSB => (0..16).for_each(|k| r.u8[k] = sat_u8(i32::from(au8[k]) - i32::from(bu8[k]))),
            OP_PSUBUSW => (0..8).for_each(|k| r.u16[k] = sat_u16(i32::from(au16[k]) - i32::from(bu16[k]))),
            OP_PMULLW => (0..8).for_each(|k| r.u16[k] = (i32::from(ai16[k]) * i32::from(bi16[k])) as u16),
            OP_PMULLD => (0..4).for_each(|k| r.u32[k] = ai32[k].wrapping_mul(bi32[k]) as u32),
            OP_PMULHW => (0..8).for_each(|k| r.i16[k] = ((i32::from(ai16[k]) * i32::from(bi16[k])) >> 16) as i16),
            OP_PMULHUW => (0..8).for_each(|k| r.u16[k] = ((u32::from(au16[k]) * u32::from(bu16[k])) >> 16) as u16),
            OP_PMULUDQ => {
                r.u64 = [
                    u64::from(au32[0]) * u64::from(bu32[0]),
                    u64::from(au32[2]) * u64::from(bu32[2]),
                ]
            }
            OP_PMULDQ => {
                r.i64 = [
                    i64::from(ai32[0]) * i64::from(bi32[0]),
                    i64::from(ai32[2]) * i64::from(bi32[2]),
                ]
            }
            OP_PMADDWD => (0..4).for_each(|k| {
                r.i32[k] = (i32::from(ai16[2 * k]) * i32::from(bi16[2 * k]))
                    .wrapping_add(i32::from(ai16[2 * k + 1]) * i32::from(bi16[2 * k + 1]));
            }),
            OP_PAVGB => (0..16).for_each(|k| r.u8[k] = ((u32::from(au8[k]) + u32::from(bu8[k]) + 1) >> 1) as u8),
            OP_PAVGW => (0..8).for_each(|k| r.u16[k] = ((u32::from(au16[k]) + u32::from(bu16[k]) + 1) >> 1) as u16),
            OP_PMAXUB => (0..16).for_each(|k| r.u8[k] = au8[k].max(bu8[k])),
            OP_PMINUB => (0..16).for_each(|k| r.u8[k] = au8[k].min(bu8[k])),
            OP_PMAXSW => (0..8).for_each(|k| r.i16[k] = ai16[k].max(bi16[k])),
            OP_PMINSW => (0..8).for_each(|k| r.i16[k] = ai16[k].min(bi16[k])),
            OP_PMAXSB => (0..16).for_each(|k| r.i8[k] = ai8[k].max(bi8[k])),
            OP_PMINSB => (0..16).for_each(|k| r.i8[k] = ai8[k].min(bi8[k])),
            OP_PMAXUW => (0..8).for_each(|k| r.u16[k] = au16[k].max(bu16[k])),
            OP_PMINUW => (0..8).for_each(|k| r.u16[k] = au16[k].min(bu16[k])),
            OP_PMAXSD => (0..4).for_each(|k| r.i32[k] = ai32[k].max(bi32[k])),
            OP_PMINSD => (0..4).for_each(|k| r.i32[k] = ai32[k].min(bi32[k])),
            OP_PMAXUD => (0..4).for_each(|k| r.u32[k] = au32[k].max(bu32[k])),
            OP_PMINUD => (0..4).for_each(|k| r.u32[k] = au32[k].min(bu32[k])),
            OP_PSADBW => {
                let (mut lo, mut hi) = (0u32, 0u32);
                for k in 0..8 {
                    lo += u32::from(au8[k].abs_diff(bu8[k]));
                    hi += u32::from(au8[k + 8].abs_diff(bu8[k + 8]));
                }
                r = XVec::default();
                r.u16[0] = lo as u16;
                r.u16[4] = hi as u16;
            }
            OP_PABSB => (0..16).for_each(|k| r.u8[k] = bi8[k].unsigned_abs()),
            OP_PABSW => (0..8).for_each(|k| r.u16[k] = bi16[k].unsigned_abs()),
            OP_PABSD => (0..4).for_each(|k| r.u32[k] = bi32[k].unsigned_abs()),
            OP_PHADDW | OP_PHSUBW => {
                let sub = u32::from(i.op) == OP_PHSUBW;
                let h = |x: i16, y: i16| if sub { x.wrapping_sub(y) } else { x.wrapping_add(y) } as u16;
                for k in 0..4 {
                    r.u16[k] = h(ai16[2 * k], ai16[2 * k + 1]);
                    r.u16[k + 4] = h(bi16[2 * k], bi16[2 * k + 1]);
                }
            }
            OP_PHADDD | OP_PHSUBD => {
                let sub = u32::from(i.op) == OP_PHSUBD;
                let h = |x: i32, y: i32| if sub { x.wrapping_sub(y) } else { x.wrapping_add(y) } as u32;
                for k in 0..2 {
                    r.u32[k] = h(ai32[2 * k], ai32[2 * k + 1]);
                    r.u32[k + 2] = h(bi32[2 * k], bi32[2 * k + 1]);
                }
            }
            OP_PHADDSW | OP_PHSUBSW => {
                let sub = u32::from(i.op) == OP_PHSUBSW;
                let h = |x: i16, y: i16| {
                    sat_s16(if sub {
                        i32::from(x) - i32::from(y)
                    } else {
                        i32::from(x) + i32::from(y)
                    })
                };
                for k in 0..4 {
                    r.i16[k] = h(ai16[2 * k], ai16[2 * k + 1]);
                    r.i16[k + 4] = h(bi16[2 * k], bi16[2 * k + 1]);
                }
            }
            OP_PSIGNB => (0..16).for_each(|k| {
                r.i8[k] = if bi8[k] < 0 {
                    ai8[k].wrapping_neg()
                } else if bi8[k] == 0 {
                    0
                } else {
                    ai8[k]
                }
            }),
            OP_PSIGNW => (0..8).for_each(|k| {
                r.i16[k] = if bi16[k] < 0 {
                    ai16[k].wrapping_neg()
                } else if bi16[k] == 0 {
                    0
                } else {
                    ai16[k]
                }
            }),
            OP_PSIGND => (0..4).for_each(|k| {
                r.i32[k] = if bi32[k] < 0 {
                    ai32[k].wrapping_neg()
                } else if bi32[k] == 0 {
                    0
                } else {
                    ai32[k]
                }
            }),
            OP_PMADDUBSW => (0..8).for_each(|k| {
                r.i16[k] = sat_s16(
                    i32::from(au8[2 * k]) * i32::from(bi8[2 * k])
                        + i32::from(au8[2 * k + 1]) * i32::from(bi8[2 * k + 1]),
                );
            }),
            OP_PMULHRSW => {
                (0..8).for_each(|k| r.i16[k] = ((((i32::from(ai16[k]) * i32::from(bi16[k])) >> 14) + 1) >> 1) as i16)
            }
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_pack_shuffle` (src/interp_sse.c:868).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_pack_shuffle(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let a = src1_of(cpu, insn, d);
        let b = vec_read(cpu, insn, &i.ops[1]);
        let imm = i.ops[2].imm as i32;
        let mut r = XVec::default();
        match u32::from(i.op) {
            OP_PACKSSWB => (0..8).for_each(|k| {
                r.i8[k] = sat_s8(i32::from(a.i16[k]));
                r.i8[k + 8] = sat_s8(i32::from(b.i16[k]));
            }),
            OP_PACKSSDW => (0..4).for_each(|k| {
                r.i16[k] = sat_s16(a.i32[k]);
                r.i16[k + 4] = sat_s16(b.i32[k]);
            }),
            OP_PACKUSWB => (0..8).for_each(|k| {
                r.u8[k] = sat_u8(i32::from(a.i16[k]));
                r.u8[k + 8] = sat_u8(i32::from(b.i16[k]));
            }),
            OP_PACKUSDW => (0..4).for_each(|k| {
                r.u16[k] = sat_u16(a.i32[k]);
                r.u16[k + 4] = sat_u16(b.i32[k]);
            }),
            OP_PUNPCKLBW | OP_PUNPCKHBW => {
                let o = if u32::from(i.op) == OP_PUNPCKHBW { 8 } else { 0 };
                (0..8).for_each(|k| {
                    r.u8[2 * k] = a.u8[k + o];
                    r.u8[2 * k + 1] = b.u8[k + o];
                });
            }
            OP_PUNPCKLWD | OP_PUNPCKHWD => {
                let o = if u32::from(i.op) == OP_PUNPCKHWD { 4 } else { 0 };
                (0..4).for_each(|k| {
                    r.u16[2 * k] = a.u16[k + o];
                    r.u16[2 * k + 1] = b.u16[k + o];
                });
            }
            OP_PUNPCKLDQ | OP_UNPCKLPS => r.u32 = [a.u32[0], b.u32[0], a.u32[1], b.u32[1]],
            OP_PUNPCKHDQ | OP_UNPCKHPS => r.u32 = [a.u32[2], b.u32[2], a.u32[3], b.u32[3]],
            OP_PUNPCKLQDQ | OP_UNPCKLPD => r.u64 = [a.u64[0], b.u64[0]],
            OP_PUNPCKHQDQ | OP_UNPCKHPD => r.u64 = [a.u64[1], b.u64[1]],
            OP_PSHUFD => (0..4).for_each(|k| r.u32[k] = b.u32[((imm >> (2 * k)) & 3) as usize]),
            OP_PSHUFLW => {
                r.u64[1] = b.u64[1];
                (0..4).for_each(|k| r.u16[k] = b.u16[((imm >> (2 * k)) & 3) as usize]);
            }
            OP_PSHUFHW => {
                r.u64[0] = b.u64[0];
                (0..4).for_each(|k| r.u16[k + 4] = b.u16[4 + ((imm >> (2 * k)) & 3) as usize]);
            }
            OP_PSHUFB => (0..16).for_each(|k| {
                let ctl = b.u8[k];
                r.u8[k] = if ctl & 0x80 != 0 {
                    0
                } else {
                    a.u8[usize::from(ctl & 15)]
                };
            }),
            OP_PALIGNR => {
                let imm = (i.ops[2].imm & 0xff) as usize;
                let mut cat = [0u8; 32];
                cat[..16].copy_from_slice(&b.u8);
                cat[16..].copy_from_slice(&a.u8);
                (0..16).for_each(|k| r.u8[k] = cat.get(imm + k).copied().unwrap_or(0));
            }
            OP_SHUFPS => {
                let s = |v: &XVec, sh: i32| v.u32[((imm >> sh) & 3) as usize];
                r.u32 = [s(&a, 0), s(&a, 2), s(&b, 4), s(&b, 6)];
            }
            OP_SHUFPD => r.u64 = [a.u64[(imm & 1) as usize], b.u64[((imm >> 1) & 1) as usize]],
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `shift_count` (src/interp_sse.c:985): an immediate's byte, or the register's quadword capped at 256.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn shift_count(cpu: *mut Cpu, insn: *const X86Insn) -> u32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let s = &(*insn).ops[1];
        if u32::from(s.kind) == OPK_IMM {
            return (s.imm & 0xff) as u32;
        }
        let b = vec_read(cpu, insn, s);
        if b.u64[0] > 255 { 256 } else { b.u64[0] as u32 }
    }
}

/// Port of C `do_shift` (src/interp_sse.c:994).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_shift(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let a = if u64::from(i.vex) & VEX_NDD != 0 {
            vec_read(cpu, insn, &i.ops[2])
        } else {
            src1_of(cpu, insn, d)
        };
        let mut r = a;
        let c = shift_count(cpu, insn);
        match u32::from(i.op) {
            OP_PSLLW => (0..8).for_each(|k| r.u16[k] = if c < 16 { a.u16[k] << c } else { 0 }),
            OP_PSLLD => (0..4).for_each(|k| r.u32[k] = if c < 32 { a.u32[k] << c } else { 0 }),
            OP_PSLLQ => (0..2).for_each(|k| r.u64[k] = if c < 64 { a.u64[k] << c } else { 0 }),
            OP_PSRLW => (0..8).for_each(|k| r.u16[k] = if c < 16 { a.u16[k] >> c } else { 0 }),
            OP_PSRLD => (0..4).for_each(|k| r.u32[k] = if c < 32 { a.u32[k] >> c } else { 0 }),
            OP_PSRLQ => (0..2).for_each(|k| r.u64[k] = if c < 64 { a.u64[k] >> c } else { 0 }),
            OP_PSRAW => (0..8).for_each(|k| r.i16[k] = a.i16[k] >> c.min(15)),
            OP_PSRAD => (0..4).for_each(|k| r.i32[k] = a.i32[k] >> c.min(31)),
            OP_PSLLDQ => {
                let c = c as usize;
                (0..16).for_each(|k| r.u8[k] = if k >= c && c <= 16 { a.u8[k - c] } else { 0 });
            }
            OP_PSRLDQ => {
                let c = c as usize;
                (0..16).for_each(|k| r.u8[k] = if k + c < 16 && c <= 16 { a.u8[k + c] } else { 0 });
            }
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_insert_extract` (src/interp_sse.c:1050).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_insert_extract(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let imm = i.ops[2].imm as usize;
        let op = u32::from(i.op);
        let extract = |e: u64, size: i32, gsize: i32| {
            if u32::from(d.kind) == OPK_MEM {
                st(ea(cpu, insn, d), size, e);
            } else {
                write_gpr(cpu, u32::from(d.reg), gsize, 0, e);
            }
        };
        let elem = |size: i32| {
            if u32::from(s.kind) == OPK_MEM {
                ld(ea(cpu, insn, s), size)
            } else {
                read_op(cpu, insn, s)
            }
        };
        match op {
            OP_PEXTRB => extract(u64::from(vec_of(*xmm(cpu, s.reg)).u8[imm & 15]), 1, 4),
            OP_PEXTRW => extract(u64::from(vec_of(*xmm(cpu, s.reg)).u16[imm & 7]), 2, 4),
            OP_PEXTRD | OP_EXTRACTPS => extract(u64::from(vec_of(*xmm(cpu, s.reg)).u32[imm & 3]), 4, 4),
            OP_PEXTRQ => extract(vec_of(*xmm(cpu, s.reg)).u64[imm & 1], 8, 8),
            OP_PINSRB | OP_PINSRW | OP_PINSRD | OP_PINSRQ => {
                let mut v = src1_of(cpu, insn, d);
                match op {
                    OP_PINSRB => v.u8[imm & 15] = elem(1) as u8,
                    OP_PINSRW => v.u16[imm & 7] = elem(2) as u16,
                    OP_PINSRD => v.u32[imm & 3] = elem(4) as u32,
                    _ => v.u64[imm & 1] = elem(8),
                }
                *xmm(cpu, d.reg) = v.q;
            }
            OP_INSERTPS => {
                let imm = imm & 0xff;
                let (count_s, count_d, zmask) = ((imm >> 6) & 3, (imm >> 4) & 3, imm & 15);
                let sel = if u32::from(s.kind) == OPK_MEM {
                    ld(ea(cpu, insn, s), 4) as u32
                } else {
                    vec_of(*xmm(cpu, s.reg)).u32[count_s]
                };
                let mut v = src1_of(cpu, insn, d);
                v.u32[count_d] = sel;
                for k in 0..4 {
                    if zmask & (1 << k) != 0 {
                        v.u32[k] = 0;
                    }
                }
                *xmm(cpu, d.reg) = v.q;
            }
            _ => return EUNSUP,
        }
    }
    OK
}

/// Port of C `str_elem` (src/interp_sse.c:1178): a string element, and whether it is the terminating zero.
///
/// # Safety
///
/// `v` valid, `out` writable.
unsafe fn str_elem(v: *const XVec, i: i32, words: i32, sgn: i32, out: *mut i32) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = i as usize;
        *out = match (words != 0, sgn != 0) {
            (true, true) => i32::from((*v).i16[i]),
            (true, false) => i32::from((*v).u16[i]),
            (false, true) => i32::from((*v).i8[i]),
            (false, false) => i32::from((*v).u8[i]),
        };
        i32::from(*out == 0)
    }
}

/// Port of C `str_implicit_len` (src/interp_sse.c:1187).
///
/// # Safety
///
/// `v` valid.
unsafe fn str_implicit_len(v: *const XVec, n: i32, words: i32, sgn: i32) -> i32 {
    let mut e = 0;
    // SAFETY: per the contract.
    (0..n)
        .find(|&i| unsafe { str_elem(v, i, words, sgn, &raw mut e) } != 0)
        .unwrap_or(n)
}

/// Port of C `do_pcmpstr` (src/interp_sse.c:1196): pcmpestri/pcmpistri/pcmpestrm/pcmpistrm.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_pcmpstr(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    use crate::cpu::{RAX, RCX, RDX};
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let imm = (i.ops[2].imm & 0xff) as i32;
        let words = imm & 1;
        let sgn = (imm >> 1) & 1;
        let n: i32 = if words != 0 { 8 } else { 16 };
        let op = u32::from(i.op);
        let is_index = op == OP_PCMPESTRI || op == OP_PCMPISTRI;
        let is_expl = op == OP_PCMPESTRI || op == OP_PCMPESTRM;
        let a = src1_of(cpu, insn, &i.ops[0]);
        let b = vec_read(cpu, insn, &i.ops[1]);
        let (la, lb) = if is_expl {
            let va = i64::from((*cpu).gpr[RAX as usize] as i32).abs();
            let vb = i64::from((*cpu).gpr[RDX as usize] as i32).abs();
            (va.min(i64::from(n)) as i32, vb.min(i64::from(n)) as i32)
        } else {
            (str_implicit_len(&a, n, words, sgn), str_implicit_len(&b, n, words, sgn))
        };
        let el = |v: &XVec, k: i32| {
            let mut e = 0;
            str_elem(v, k, words, sgn, &raw mut e);
            e
        };
        let mut res1 = 0u32;
        let agg = (imm >> 2) & 3;
        for j in 0..n {
            let bit = match agg {
                0 => j < lb && (0..la).any(|k| el(&a, k) == el(&b, j)),
                1 => {
                    j < lb && {
                        let eb = el(&b, j);
                        (0..la - 1).step_by(2).any(|k| eb >= el(&a, k) && eb <= el(&a, k + 1))
                    }
                }
                2 => {
                    if j < la && j < lb {
                        el(&a, j) == el(&b, j)
                    } else {
                        j >= la && j >= lb
                    }
                }
                _ => {
                    let mut bit = true;
                    let mut k = 0;
                    while k < la && j + k < n {
                        if j + k >= lb || el(&a, k) != el(&b, j + k) {
                            bit = false;
                            break;
                        }
                        k += 1;
                    }
                    bit
                }
            };
            if bit {
                res1 |= 1 << j;
            }
        }
        let valid: u32 = if n == 16 { 0xffff } else { 0xff };
        let mut res2 = match (imm >> 4) & 3 {
            1 => !res1 & valid,
            3 => res1 ^ if lb >= n { valid } else { (1u32 << lb) - 1 },
            _ => res1,
        };
        res2 &= valid;
        if is_index {
            let idx = if res2 == 0 {
                n as u32
            } else if imm & 0x40 != 0 {
                31 - res2.leading_zeros()
            } else {
                res2.trailing_zeros()
            };
            (*cpu).gpr[RCX as usize] = u64::from(idx);
        } else {
            let mut m = XVec::default();
            if imm & 0x40 != 0 {
                for j in 0..n as usize {
                    if res2 & (1 << j) != 0 {
                        if words != 0 {
                            m.u16[j] = 0xffff;
                        } else {
                            m.u8[j] = 0xff;
                        }
                    }
                }
            } else {
                m.q.lo = u64::from(res2);
            }
            (*cpu).xmm.0[0] = m.q;
        }
        flag_assign(cpu, CF, i32::from(res2 != 0));
        flag_assign(cpu, ZF, i32::from(lb < n));
        flag_assign(cpu, SF, i32::from(la < n));
        flag_assign(cpu, OF, (res2 & 1) as i32);
        flag_assign(cpu, AF, 0);
        flag_assign(cpu, PF, 0);
    }
    OK
}

/// Port of C `do_sse41_misc` (src/interp_sse.c:1310): phminposuw, mpsadbw, dpps, dppd.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_sse41_misc(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let a = src1_of(cpu, insn, d);
        let b = vec_read(cpu, insn, &i.ops[1]);
        let imm = (i.ops[2].imm & 0xff) as usize;
        let mut r = XVec::default();
        match u32::from(i.op) {
            OP_PHMINPOSUW => {
                let mut best = 0;
                for k in 1..8 {
                    if b.u16[k] < b.u16[best] {
                        best = k;
                    }
                }
                r.u16[0] = b.u16[best];
                r.u16[1] = best as u16;
            }
            OP_MPSADBW => {
                let soff = (imm & 3) * 4;
                let doff = ((imm >> 2) & 1) * 4;
                for k in 0..8 {
                    let sum: u32 = (0..4)
                        .map(|m| u32::from(a.u8[doff + k + m].abs_diff(b.u8[soff + m])))
                        .sum();
                    r.u16[k] = sum as u16;
                }
            }
            OP_DPPS => {
                let mut t = [0.0f32; 4];
                for k in 0..4 {
                    if imm & (0x10 << k) != 0 {
                        t[k] = a.f[k] * b.f[k];
                    }
                }
                let sum = (t[0] + t[1]) + (t[2] + t[3]);
                for k in 0..4 {
                    r.f[k] = if imm & (1 << k) != 0 { sum } else { 0.0 };
                }
            }
            OP_DPPD => {
                let t0 = if imm & 0x10 != 0 { a.d[0] * b.d[0] } else { 0.0 };
                let t1 = if imm & 0x20 != 0 { a.d[1] * b.d[1] } else { 0.0 };
                let sum = t0 + t1;
                for k in 0..2 {
                    r.d[k] = if imm & (1 << k) != 0 { sum } else { 0.0 };
                }
            }
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_ptest_blend` (src/interp_sse.c:1368).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_ptest_blend(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let op = u32::from(i.op);
        if op == OP_PTEST {
            let a = *xmm(cpu, d.reg);
            let b = read_op128(cpu, insn, s);
            let zf = (a.lo & b.lo) == 0 && (a.hi & b.hi) == 0;
            let cf = (!a.lo & b.lo) == 0 && (!a.hi & b.hi) == 0;
            flag_assign(cpu, ZF, i32::from(zf));
            flag_assign(cpu, CF, i32::from(cf));
            flag_assign(cpu, PF, 0);
            flag_assign(cpu, AF, 0);
            flag_assign(cpu, SF, 0);
            flag_assign(cpu, OF, 0);
            return OK;
        }
        let imm = i.ops[2].imm as u32;
        let a = src1_of(cpu, insn, d);
        let b = vec_read(cpu, insn, s);
        let mreg = if u64::from(i.vex) & VEX_IS4 != 0 {
            i.ops[2].reg
        } else {
            0
        };
        let m = vec_of(*xmm(cpu, mreg));
        let mut r = a;
        match op {
            OP_PBLENDW => (0..8)
                .filter(|k| imm & 0xff & (1 << k) != 0)
                .for_each(|k| r.u16[k] = b.u16[k]),
            OP_BLENDPS => (0..4)
                .filter(|k| imm & 0x0f & (1 << k) != 0)
                .for_each(|k| r.u32[k] = b.u32[k]),
            OP_BLENDPD => (0..2)
                .filter(|k| imm & 0x03 & (1 << k) != 0)
                .for_each(|k| r.u64[k] = b.u64[k]),
            OP_PBLENDVB => (0..16).filter(|&k| m.u8[k] & 0x80 != 0).for_each(|k| r.u8[k] = b.u8[k]),
            OP_BLENDVPS => (0..4)
                .filter(|&k| m.u32[k] & 0x8000_0000 != 0)
                .for_each(|k| r.u32[k] = b.u32[k]),
            OP_BLENDVPD => (0..2)
                .filter(|&k| m.u64[k] >> 63 != 0)
                .for_each(|k| r.u64[k] = b.u64[k]),
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_pmovx` (src/interp_sse.c:1457).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_pmovx(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let op = u32::from(i.op);
        let srcw = match op {
            OP_PMOVZXBQ | OP_PMOVSXBQ => 2,
            OP_PMOVZXBD | OP_PMOVSXBD | OP_PMOVZXWQ | OP_PMOVSXWQ => 4,
            _ => 8,
        };
        let b = if u32::from(s.kind) == OPK_XMM {
            vec_of(*xmm(cpu, s.reg))
        } else {
            vec_of(Vec128 {
                lo: ld(ea(cpu, insn, s), srcw),
                hi: 0,
            })
        };
        let mut r = XVec::default();
        match op {
            OP_PMOVZXBW => (0..8).for_each(|k| r.u16[k] = u16::from(b.u8[k])),
            OP_PMOVZXBD => (0..4).for_each(|k| r.u32[k] = u32::from(b.u8[k])),
            OP_PMOVZXBQ => (0..2).for_each(|k| r.u64[k] = u64::from(b.u8[k])),
            OP_PMOVZXWD => (0..4).for_each(|k| r.u32[k] = u32::from(b.u16[k])),
            OP_PMOVZXWQ => (0..2).for_each(|k| r.u64[k] = u64::from(b.u16[k])),
            OP_PMOVZXDQ => (0..2).for_each(|k| r.u64[k] = u64::from(b.u32[k])),
            OP_PMOVSXBW => (0..8).for_each(|k| r.i16[k] = i16::from(b.i8[k])),
            OP_PMOVSXBD => (0..4).for_each(|k| r.i32[k] = i32::from(b.i8[k])),
            OP_PMOVSXBQ => (0..2).for_each(|k| r.i64[k] = i64::from(b.i8[k])),
            OP_PMOVSXWD => (0..4).for_each(|k| r.i32[k] = i32::from(b.i16[k])),
            OP_PMOVSXWQ => (0..2).for_each(|k| r.i64[k] = i64::from(b.i16[k])),
            OP_PMOVSXDQ => (0..2).for_each(|k| r.i64[k] = i64::from(b.i32[k])),
            _ => return EUNSUP,
        }
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_round` (src/interp_sse.c:1498).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_round(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let imm = (i.ops[2].imm & 0xff) as i32;
        let b = vec_read(cpu, insn, &i.ops[1]);
        let r = match u32::from(i.op) {
            OP_ROUNDPS => XVec {
                f: b.f.map(|f| round_imm_f(f, imm)),
            },
            OP_ROUNDPD => XVec {
                d: b.d.map(|v| round_imm_d(v, imm)),
            },
            OP_ROUNDSS => {
                let mut a = src1_of(cpu, insn, d);
                a.f[0] = round_imm_f(b.f[0], imm);
                a
            }
            OP_ROUNDSD => {
                let mut a = src1_of(cpu, insn, d);
                a.d[0] = round_imm_d(b.d[0], imm);
                a
            }
            _ => return EUNSUP,
        };
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// C `static const uint8_t[256] aes_sbox` (src/interp_sse.c:1533).
const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76, 0xca, 0x82, 0xc9,
    0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0, 0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f,
    0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15, 0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07,
    0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75, 0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3,
    0x29, 0xe3, 0x2f, 0x84, 0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58,
    0xcf, 0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8, 0x51, 0xa3,
    0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2, 0xcd, 0x0c, 0x13, 0xec, 0x5f,
    0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73, 0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88,
    0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb, 0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac,
    0x62, 0x91, 0x95, 0xe4, 0x79, 0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a,
    0xae, 0x08, 0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a, 0x70,
    0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e, 0xe1, 0xf8, 0x98, 0x11,
    0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf, 0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42,
    0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

/// C `static const uint8_t[256] aes_isbox` (src/interp_sse.c:1552).
const AES_ISBOX: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb, 0x7c, 0xe3, 0x39,
    0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb, 0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2,
    0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e, 0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76,
    0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25, 0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc,
    0x5d, 0x65, 0xb6, 0x92, 0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d,
    0x84, 0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06, 0xd0, 0x2c,
    0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b, 0x3a, 0x91, 0x11, 0x41, 0x4f,
    0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73, 0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85,
    0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e, 0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62,
    0x0e, 0xaa, 0x18, 0xbe, 0x1b, 0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd,
    0x5a, 0xf4, 0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f, 0x60,
    0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef, 0xa0, 0xe0, 0x3b, 0x4d,
    0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61, 0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6,
    0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

/// C `static const uint8_t[16] aes_shift_fwd` (src/interp_sse.c:1571).
const AES_SHIFT_FWD: [u8; 16] = [0, 5, 10, 15, 4, 9, 14, 3, 8, 13, 2, 7, 12, 1, 6, 11];

/// C `static const uint8_t[16] aes_shift_inv` (src/interp_sse.c:1572).
const AES_SHIFT_INV: [u8; 16] = [0, 13, 10, 7, 4, 1, 14, 11, 8, 5, 2, 15, 12, 9, 6, 3];

/// Port of C `aes_xtime` (src/interp_sse.c:1574).
fn aes_xtime(a: u8) -> u8 {
    (a << 1) ^ ((a >> 7) * 0x1b)
}

/// Port of C `aes_gmul` (src/interp_sse.c:1579).
fn aes_gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        b >>= 1;
        a = aes_xtime(a);
    }
    p
}

/// Port of C `aes_subbytes` (src/interp_sse.c:1591).
///
/// # Safety
///
/// `box_` 256 bytes.
unsafe fn aes_subbytes(s: XVec, box_: *const u8) -> XVec {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        XVec {
            u8: s.u8.map(|b| *box_.add(usize::from(b))),
        }
    }
}

/// Port of C `aes_shiftrows` (src/interp_sse.c:1599).
///
/// # Safety
///
/// `perm` 16 bytes below 16.
unsafe fn aes_shiftrows(s: XVec, perm: *const u8) -> XVec {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        XVec {
            u8: core::array::from_fn(|k| s.u8[usize::from(*perm.add(k))]),
        }
    }
}

/// Port of C `aes_mixcolumns` (src/interp_sse.c:1607).
fn aes_mixcolumns(s: XVec) -> XVec {
    aes_mix(s, [[2, 3, 1, 1], [1, 2, 3, 1], [1, 1, 2, 3], [3, 1, 1, 2]])
}

/// Port of C `aes_invmixcolumns` (src/interp_sse.c:1620).
fn aes_invmixcolumns(s: XVec) -> XVec {
    aes_mix(s, [[14, 11, 13, 9], [9, 14, 11, 13], [13, 9, 14, 11], [11, 13, 9, 14]])
}

/// Port of C `aes_subword` (src/interp_sse.c:1633).
fn aes_subword(w: u32) -> u32 {
    u32::from_le_bytes(w.to_le_bytes().map(|b| AES_SBOX[usize::from(b)]))
}

/// Port of C `aes_rotr8` (src/interp_sse.c:1641).
fn aes_rotr8(w: u32) -> u32 {
    w.rotate_right(8)
}

/// Port of C `do_aes` (src/interp_sse.c:1646).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_aes(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let a = src1_of(cpu, insn, d);
        let op = u32::from(i.op);
        let r = match op {
            OP_AESENC | OP_AESENCLAST | OP_AESDEC | OP_AESDECLAST => {
                let k = vec_read(cpu, insn, &i.ops[1]);
                let enc = op == OP_AESENC || op == OP_AESENCLAST;
                let mut t = if enc {
                    aes_subbytes(aes_shiftrows(a, AES_SHIFT_FWD.as_ptr()), AES_SBOX.as_ptr())
                } else {
                    aes_subbytes(aes_shiftrows(a, AES_SHIFT_INV.as_ptr()), AES_ISBOX.as_ptr())
                };
                if op == OP_AESENC {
                    t = aes_mixcolumns(t);
                } else if op == OP_AESDEC {
                    t = aes_invmixcolumns(t);
                }
                t.q = Vec128 {
                    lo: t.q.lo ^ k.q.lo,
                    hi: t.q.hi ^ k.q.hi,
                };
                t
            }
            OP_AESIMC => aes_invmixcolumns(vec_read(cpu, insn, &i.ops[1])),
            OP_AESKEYGENASSIST => {
                let b = vec_read(cpu, insn, &i.ops[1]);
                let rcon = (i.ops[2].imm & 0xff) as u32;
                let s1 = aes_subword(b.u32[1]);
                let s3 = aes_subword(b.u32[3]);
                XVec {
                    u32: [s1, aes_rotr8(s1) ^ rcon, s3, aes_rotr8(s3) ^ rcon],
                }
            }
            _ => return EUNSUP,
        };
        *xmm(cpu, d.reg) = r.q;
    }
    OK
}

/// Port of C `do_pclmul` (src/interp_sse.c:1696): carry-less multiply.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_pclmul(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let d = &i.ops[0];
        let a = src1_of(cpu, insn, d);
        let b = vec_read(cpu, insn, &i.ops[1]);
        let imm = i.ops[2].imm & 0xff;
        let x = if imm & 0x01 != 0 { a.u64[1] } else { a.u64[0] };
        let y = if imm & 0x10 != 0 { b.u64[1] } else { b.u64[0] };
        let (mut lo, mut hi) = (0u64, 0u64);
        for k in 0..64 {
            if (y >> k) & 1 != 0 {
                lo ^= x << k;
                if k != 0 {
                    hi ^= x >> (64 - k);
                }
            }
        }
        *xmm(cpu, d.reg) = Vec128 { lo, hi };
    }
    OK
}

/// Port of C `sse_exec` (src/interp_sse.c:1721).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn sse_exec(_vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        match u32::from((*insn).op) {
            OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU | OP_MOVSS | OP_MOVSDX | OP_MOVD | OP_MOVQX | OP_MOVLPS
            | OP_MOVHPS | OP_MOVLHPS | OP_MOVHLPS | OP_MOVMSKPS | OP_MOVMSKPD | OP_PMOVMSKB | OP_MOVSHDUP
            | OP_MOVSLDUP | OP_MOVDDUP => do_moves(cpu, insn),
            OP_MOVNTI => {
                let i = &*insn;
                write_op(cpu, insn, &i.ops[0], read_op(cpu, insn, &i.ops[1]));
                OK
            }
            OP_ADDPS | OP_ADDPD | OP_ADDSS | OP_ADDSD | OP_HADDPS | OP_HADDPD | OP_HSUBPS | OP_HSUBPD | OP_ADDSUBPS
            | OP_ADDSUBPD | OP_SUBPS | OP_SUBPD | OP_SUBSS | OP_SUBSD | OP_MULPS | OP_MULPD | OP_MULSS | OP_MULSD
            | OP_DIVPS | OP_DIVPD | OP_DIVSS | OP_DIVSD | OP_MINPS | OP_MINPD | OP_MINSS | OP_MINSD | OP_MAXPS
            | OP_MAXPD | OP_MAXSS | OP_MAXSD | OP_SQRTPS | OP_SQRTPD | OP_SQRTSS | OP_SQRTSD | OP_RSQRTPS
            | OP_RSQRTSS | OP_RCPPS | OP_RCPSS => do_fp_arith(cpu, insn),
            OP_ANDPS | OP_ANDNPS | OP_ORPS | OP_XORPS | OP_PAND | OP_PANDN | OP_POR | OP_PXOR => do_logic(cpu, insn),
            OP_CMPPS | OP_CMPPD | OP_CMPSS | OP_CMPSDX => do_cmpfp(cpu, insn),
            OP_COMISS | OP_COMISD | OP_UCOMISS | OP_UCOMISD => do_comis(cpu, insn),
            OP_PCMPEQB | OP_PCMPEQW | OP_PCMPEQD | OP_PCMPEQQ | OP_PCMPGTB | OP_PCMPGTW | OP_PCMPGTD | OP_PCMPGTQ => {
                do_pcmp(cpu, insn)
            }
            OP_CVTSI2SS | OP_CVTSI2SD | OP_CVTSS2SI | OP_CVTSD2SI | OP_CVTTSS2SI | OP_CVTTSD2SI | OP_CVTSS2SD
            | OP_CVTSD2SS | OP_CVTPS2PD | OP_CVTPD2PS | OP_CVTDQ2PS | OP_CVTPS2DQ | OP_CVTTPS2DQ | OP_CVTDQ2PD
            | OP_CVTPD2DQ | OP_CVTTPD2DQ => do_convert(cpu, insn),
            OP_PADDB | OP_PADDW | OP_PADDD | OP_PADDQ | OP_PSUBB | OP_PSUBW | OP_PSUBD | OP_PSUBQ | OP_PADDSB
            | OP_PADDSW | OP_PADDUSB | OP_PADDUSW | OP_PSUBSB | OP_PSUBSW | OP_PSUBUSB | OP_PSUBUSW | OP_PMULLW
            | OP_PMULLD | OP_PMULHW | OP_PMULHUW | OP_PMULUDQ | OP_PMULDQ | OP_PMADDWD | OP_PAVGB | OP_PAVGW
            | OP_PMAXUB | OP_PMAXSW | OP_PMINUB | OP_PMINSW | OP_PMAXSB | OP_PMAXSD | OP_PMAXUW | OP_PMAXUD
            | OP_PMINSB | OP_PMINSD | OP_PMINUW | OP_PMINUD | OP_PSADBW | OP_PABSB | OP_PABSW | OP_PABSD
            | OP_PHADDW | OP_PHADDD | OP_PHADDSW | OP_PHSUBW | OP_PHSUBD | OP_PHSUBSW | OP_PSIGNB | OP_PSIGNW
            | OP_PSIGND | OP_PMADDUBSW | OP_PMULHRSW => do_int_arith(cpu, insn),
            OP_PACKSSWB | OP_PACKSSDW | OP_PACKUSWB | OP_PACKUSDW | OP_PUNPCKLBW | OP_PUNPCKLWD | OP_PUNPCKLDQ
            | OP_PUNPCKLQDQ | OP_PUNPCKHBW | OP_PUNPCKHWD | OP_PUNPCKHDQ | OP_PUNPCKHQDQ | OP_PSHUFD | OP_PSHUFLW
            | OP_PSHUFHW | OP_PSHUFB | OP_PALIGNR | OP_SHUFPS | OP_SHUFPD | OP_UNPCKLPS | OP_UNPCKHPS | OP_UNPCKLPD
            | OP_UNPCKHPD => do_pack_shuffle(cpu, insn),
            OP_PSLLW | OP_PSLLD | OP_PSLLQ | OP_PSRLW | OP_PSRLD | OP_PSRLQ | OP_PSRAW | OP_PSRAD | OP_PSLLDQ
            | OP_PSRLDQ => do_shift(cpu, insn),
            OP_PEXTRB | OP_PEXTRW | OP_PEXTRD | OP_PEXTRQ | OP_PINSRB | OP_PINSRW | OP_PINSRD | OP_PINSRQ
            | OP_EXTRACTPS | OP_INSERTPS => do_insert_extract(cpu, insn),
            OP_PTEST | OP_PBLENDW | OP_BLENDPS | OP_BLENDPD | OP_PBLENDVB | OP_BLENDVPS | OP_BLENDVPD => {
                do_ptest_blend(cpu, insn)
            }
            OP_PMOVZXBW | OP_PMOVZXBD | OP_PMOVZXBQ | OP_PMOVZXWD | OP_PMOVZXWQ | OP_PMOVZXDQ | OP_PMOVSXBW
            | OP_PMOVSXBD | OP_PMOVSXBQ | OP_PMOVSXWD | OP_PMOVSXWQ | OP_PMOVSXDQ => do_pmovx(cpu, insn),
            OP_ROUNDPS | OP_ROUNDPD | OP_ROUNDSS | OP_ROUNDSD => do_round(cpu, insn),
            OP_PCMPESTRM | OP_PCMPESTRI | OP_PCMPISTRM | OP_PCMPISTRI => do_pcmpstr(cpu, insn),
            OP_PHMINPOSUW | OP_MPSADBW | OP_DPPS | OP_DPPD => do_sse41_misc(cpu, insn),
            OP_AESENC | OP_AESENCLAST | OP_AESDEC | OP_AESDECLAST | OP_AESIMC | OP_AESKEYGENASSIST => do_aes(cpu, insn),
            OP_PCLMULQDQ => do_pclmul(cpu, insn),
            _ => do_avx_only(cpu, insn),
        }
    }
}

/// Port of C `f2h` (src/interp_sse.c:1848): float to half, round to nearest even.
fn f2h(f: f32) -> u16 {
    let x = f2bits(f);
    let sign = (x >> 16) & 0x8000;
    let exp = ((x >> 23) & 0xff) as i32 - 127 + 15;
    let mut mant = x & 0x7f_ffff;
    if (x >> 23) & 0xff == 0xff {
        return (sign | 0x7c00 | if mant != 0 { 0x200 | (mant >> 13) } else { 0 }) as u16;
    }
    if exp >= 0x1f {
        return (sign | 0x7c00) as u16;
    }
    if exp <= 0 {
        if exp < -10 {
            return sign as u16;
        }
        mant |= 0x80_0000;
        let shift = (14 - exp) as u32;
        let mut hm = mant >> shift;
        let rem = mant & ((1 << shift) - 1);
        let half = 1 << (shift - 1);
        if rem > half || (rem == half && hm & 1 != 0) {
            hm += 1;
        }
        return (sign | hm) as u16;
    }
    let hm = mant >> 13;
    let rem = mant & 0x1fff;
    let mut h = sign | ((exp as u32) << 10) | hm;
    if rem > 0x1000 || (rem == 0x1000 && hm & 1 != 0) {
        h += 1;
    }
    h as u16
}

/// Port of C `h2f` (src/interp_sse.c:1872).
fn h2f(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1f);
    let mut mant = u32::from(h & 0x3ff);
    let x = if exp == 0x1f {
        sign | 0x7f80_0000 | (mant << 13)
    } else if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut e = -1i32;
            loop {
                e += 1;
                mant <<= 1;
                if mant & 0x400 != 0 {
                    break;
                }
            }
            sign | (((127 - 15 - e) as u32) << 23) | ((mant & 0x3ff) << 13)
        }
    } else {
        sign | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(x)
}

/// Port of C `mem_read16` (src/interp_sse.c:1887): 16 bytes at a memory operand plus `off`.
///
/// # Safety
///
/// `cpu`, `insn` and `op` valid.
unsafe fn mem_read16(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, off: i32) -> Vec128 {
    // SAFETY: per the contract.
    unsafe {
        let mut t = *op;
        t.disp += i64::from(off);
        t.size = 16;
        read_op128(cpu, insn, &t)
    }
}

/// Port of C `mem_write16` (src/interp_sse.c:1892).
///
/// # Safety
///
/// `cpu`, `insn` and `op` valid.
unsafe fn mem_write16(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, off: i32, v: Vec128) {
    // SAFETY: per the contract.
    unsafe {
        let mut t = *op;
        t.disp += i64::from(off);
        t.size = 16;
        write_op128(cpu, insn, &t, v);
    }
}

/// Port of C `read256` (src/interp_sse.c:1897).
///
/// # Safety
///
/// `cpu`, `insn` and `op` valid; `lo` and `hi` writable.
unsafe fn read256(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, lo: *mut XVec, hi: *mut XVec) {
    // SAFETY: per the contract.
    unsafe {
        if u32::from((*op).kind) == OPK_XMM {
            let r = usize::from((*op).reg);
            *lo = vec_of((*cpu).xmm.0[r]);
            *hi = vec_of((*cpu).ymmh.0[r]);
        } else {
            *lo = vec_of(mem_read16(cpu, insn, op, 0));
            *hi = vec_of(mem_read16(cpu, insn, op, 16));
        }
    }
}

/// Port of C `write_ymm` (src/interp_sse.c:1902).
///
/// # Safety
///
/// `cpu` valid.
unsafe fn write_ymm(cpu: *mut Cpu, reg: i32, lo: XVec, hi: XVec) {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let c = &mut *cpu;
        c.xmm.0[reg as usize] = lo.q;
        c.ymmh.0[reg as usize] = hi.q;
        c.ymmh_all_zero = 0;
    }
}

/// Port of C `write_xmm_zero_hi` (src/interp_sse.c:1903).
///
/// # Safety
///
/// `cpu` valid.
unsafe fn write_xmm_zero_hi(cpu: *mut Cpu, reg: i32, v: XVec) {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let c = &mut *cpu;
        c.xmm.0[reg as usize] = v.q;
        c.ymmh.0[reg as usize] = Vec128 { lo: 0, hi: 0 };
    }
}

/// C `w256` (interp_sse.c:1905).
#[repr(C)]
#[derive(Clone, Copy)]
pub union W256 {
    pub u8: [u8; 32],
    pub u32: [u32; 8],
    pub i32: [i32; 8],
    pub u64: [u64; 4],
    pub i64: [i64; 4],
}

const _: () = {
    assert!(core::mem::offset_of!(W256, u8) == 0);
    assert!(core::mem::offset_of!(W256, u32) == 0);
    assert!(core::mem::offset_of!(W256, i32) == 0);
    assert!(core::mem::offset_of!(W256, u64) == 0);
    assert!(core::mem::offset_of!(W256, i64) == 0);
    assert!(core::mem::size_of::<W256>() == 32);
    assert!(core::mem::align_of::<W256>() == 8);
};

impl Default for W256 {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `reg256` (src/interp_sse.c:1913).
///
/// # Safety
///
/// `cpu` valid.
unsafe fn reg256(cpu: *const Cpu, reg: i32) -> W256 {
    // SAFETY: per the contract.
    unsafe { w256_of((*cpu).xmm.0[reg as usize], (*cpu).ymmh.0[reg as usize]) }
}

/// Port of C `src256` (src/interp_sse.c:1921): a register's 256 bits, or 128 or 256 from memory.
///
/// # Safety
///
/// `cpu`, `insn` and `op` valid.
unsafe fn src256(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, l: i32) -> W256 {
    // SAFETY: per the contract.
    unsafe {
        if u32::from((*op).kind) == OPK_XMM {
            return reg256(cpu, i32::from((*op).reg));
        }
        let lo = mem_read16(cpu, insn, op, 0);
        let hi = if l != 0 {
            mem_read16(cpu, insn, op, 16)
        } else {
            Vec128 { lo: 0, hi: 0 }
        };
        w256_of(lo, hi)
    }
}

/// Port of C `put256` (src/interp_sse.c:1934): the low half, and the high one under VEX.L (else zeroed).
///
/// # Safety
///
/// `cpu` and `w` valid.
unsafe fn put256(cpu: *mut Cpu, reg: i32, l: i32, w: *const W256) {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let q = (*w).u64;
        let c = &mut *cpu;
        c.xmm.0[reg as usize] = Vec128 { lo: q[0], hi: q[1] };
        if l != 0 {
            c.ymmh.0[reg as usize] = Vec128 { lo: q[2], hi: q[3] };
            c.ymmh_all_zero = 0;
        } else {
            c.ymmh.0[reg as usize] = Vec128 { lo: 0, hi: 0 };
        }
    }
}

/// Port of C `do_avx_only` (src/interp_sse.c:1944): the AVX and AVX2 forms with no SSE counterpart.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_avx_only(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    use crate::cpu::{SEG_FS, SEG_GS};
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let (dr, sr, vv) = (i32::from(d.reg), usize::from(s.reg), i32::from(i.vvvv));
        let l = i32::from(u64::from(i.vex) & VEX_L != 0);
        let op = u32::from(i.op);
        let c = &mut *cpu;
        let mut r = XVec::default();
        let put = |cpu: *mut Cpu, lo: XVec, hi: XVec| {
            if l != 0 {
                write_ymm(cpu, dr, lo, hi);
            } else {
                write_xmm_zero_hi(cpu, dr, lo);
            }
        };
        match op {
            OP_VBROADCASTSS => {
                let v = if u32::from(s.kind) == OPK_XMM {
                    c.xmm.0[sr].lo as u32
                } else {
                    ld(ea(cpu, insn, s), 4) as u32
                };
                r.u32 = [v; 4];
                put(cpu, r, r);
            }
            OP_VBROADCASTSD => {
                let v = if u32::from(s.kind) == OPK_XMM {
                    c.xmm.0[sr].lo
                } else {
                    ld(ea(cpu, insn, s), 8)
                };
                r.u64 = [v; 2];
                put(cpu, r, r);
            }
            OP_VBROADCASTF128 | OP_VBROADCASTI128 => {
                r = vec_of(mem_read16(cpu, insn, s, 0));
                write_ymm(cpu, dr, r, r);
            }
            OP_VPERMILPS | OP_VPERMILPD => {
                let pd = op == OP_VPERMILPD;
                let immform = u32::from(i.ops[2].kind) == OPK_IMM;
                let (dlo, dhi, clo, chi) = if immform {
                    let (a, b) = read256p(cpu, insn, s);
                    (a, b, XVec::default(), XVec::default())
                } else {
                    let (a, b) = read256p(cpu, insn, s);
                    (vec_of(c.xmm.0[vv as usize]), vec_of(c.ymmh.0[vv as usize]), a, b)
                };
                let imm = if immform { i.ops[2].imm as u32 } else { 0 };
                let mut out = [XVec::default(); 2];
                for lane in 0..if l != 0 { 2 } else { 1 } {
                    let (dd, cc) = if lane != 0 { (dhi, chi) } else { (dlo, clo) };
                    let mut rr = XVec::default();
                    if pd {
                        for k in 0..2 {
                            let sel = if immform {
                                (imm >> (lane * 2 + k)) & 1
                            } else {
                                ((cc.u64[k] >> 1) & 1) as u32
                            };
                            rr.d[k] = dd.d[sel as usize];
                        }
                    } else {
                        for k in 0..4 {
                            let sel = if immform { (imm >> (2 * k)) & 3 } else { cc.u32[k] & 3 };
                            rr.f[k] = dd.f[sel as usize];
                        }
                    }
                    out[lane] = rr;
                }
                put(cpu, out[0], out[1]);
            }
            OP_VTESTPS | OP_VTESTPD => {
                let (alo, ahi) = (vec_of(c.xmm.0[dr as usize]), vec_of(c.ymmh.0[dr as usize]));
                let (blo, bhi) = read256p(cpu, insn, s);
                let m: u64 = if op == OP_VTESTPS {
                    0x8000_0000_8000_0000
                } else {
                    0x8000_0000_0000_0000
                };
                let mut and_ = ((alo.u64[0] & blo.u64[0]) | (alo.u64[1] & blo.u64[1])) & m;
                let mut andn = ((!alo.u64[0] & blo.u64[0]) | (!alo.u64[1] & blo.u64[1])) & m;
                if l != 0 {
                    and_ |= ((ahi.u64[0] & bhi.u64[0]) | (ahi.u64[1] & bhi.u64[1])) & m;
                    andn |= ((!ahi.u64[0] & bhi.u64[0]) | (!ahi.u64[1] & bhi.u64[1])) & m;
                }
                flag_assign(cpu, ZF, i32::from(and_ == 0));
                flag_assign(cpu, CF, i32::from(andn == 0));
                flag_assign(cpu, PF, 0);
                flag_assign(cpu, AF, 0);
                flag_assign(cpu, SF, 0);
                flag_assign(cpu, OF, 0);
            }
            OP_VCVTPH2PS => {
                let b = if u32::from(s.kind) == OPK_XMM {
                    vec_of(c.xmm.0[sr])
                } else {
                    let a = ea(cpu, insn, s);
                    vec_of(Vec128 {
                        lo: ld(a, 8),
                        hi: if l != 0 { ld(ea(cpu, insn, s) + 8, 8) } else { 0 },
                    })
                };
                let lo = XVec {
                    f: core::array::from_fn(|k| h2f(b.u16[k])),
                };
                let hi = XVec {
                    f: core::array::from_fn(|k| h2f(b.u16[4 + k])),
                };
                put(cpu, lo, hi);
            }
            OP_VCVTPS2PH => {
                let (alo, ahi) = (vec_of(c.xmm.0[sr]), vec_of(c.ymmh.0[sr]));
                (0..4).for_each(|k| r.u16[k] = f2h(alo.f[k]));
                if l != 0 {
                    (0..4).for_each(|k| r.u16[4 + k] = f2h(ahi.f[k]));
                }
                if u32::from(d.kind) == OPK_XMM {
                    write_xmm_zero_hi(cpu, dr, r);
                } else {
                    st(ea(cpu, insn, d), 8, r.q.lo);
                    if l != 0 {
                        st(ea(cpu, insn, d) + 8, 8, r.q.hi);
                    }
                }
            }
            OP_VINSERTF128 | OP_VINSERTI128 => {
                let (mut blo, mut bhi) = (vec_of(c.xmm.0[vv as usize]), vec_of(c.ymmh.0[vv as usize]));
                let ins = vec_of(if u32::from(s.kind) == OPK_XMM {
                    c.xmm.0[sr]
                } else {
                    mem_read16(cpu, insn, s, 0)
                });
                if i.ops[2].imm & 1 != 0 {
                    bhi = ins;
                } else {
                    blo = ins;
                }
                write_ymm(cpu, dr, blo, bhi);
            }
            OP_VEXTRACTF128 | OP_VEXTRACTI128 => {
                let v = vec_of(if i.ops[2].imm & 1 != 0 {
                    c.ymmh.0[sr]
                } else {
                    c.xmm.0[sr]
                });
                if u32::from(d.kind) == OPK_XMM {
                    write_xmm_zero_hi(cpu, dr, v);
                } else {
                    mem_write16(cpu, insn, d, 0, v.q);
                }
            }
            OP_VPERM2F128 | OP_VPERM2I128 => {
                let (s1lo, s1hi) = (vec_of(c.xmm.0[vv as usize]), vec_of(c.ymmh.0[vv as usize]));
                let (s2lo, s2hi) = read256p(cpu, insn, s);
                let imm = i.ops[2].imm as u32;
                let pick = [s1lo, s1hi, s2lo, s2hi];
                let mut lo = pick[(imm & 3) as usize];
                let mut hi = pick[((imm >> 4) & 3) as usize];
                if imm & 0x08 != 0 {
                    lo = XVec::default();
                }
                if imm & 0x80 != 0 {
                    hi = XVec::default();
                }
                write_ymm(cpu, dr, lo, hi);
            }
            OP_VPBROADCASTB | OP_VPBROADCASTW | OP_VPBROADCASTD | OP_VPBROADCASTQ => {
                let esz: usize = match op {
                    OP_VPBROADCASTB => 1,
                    OP_VPBROADCASTW => 2,
                    OP_VPBROADCASTD => 4,
                    _ => 8,
                };
                let v = if u32::from(s.kind) == OPK_XMM {
                    c.xmm.0[sr].lo
                } else {
                    ld(ea(cpu, insn, s), esz as i32)
                };
                let vb = v.to_le_bytes();
                let w = W256 {
                    u8: core::array::from_fn(|k| vb[k % esz]),
                };
                put256(cpu, dr, l, &w);
            }
            OP_VPBLENDD => {
                let mut a = reg256(cpu, vv);
                let b = src256(cpu, insn, s, l);
                for k in 0..8 {
                    if (i.ops[2].imm >> k) & 1 != 0 {
                        a.u32[k] = b.u32[k];
                    }
                }
                put256(cpu, dr, l, &a);
            }
            OP_VPERMD | OP_VPERMPS => {
                let ix = reg256(cpu, vv);
                let t = src256(cpu, insn, s, 1);
                let w = W256 {
                    u32: core::array::from_fn(|k| t.u32[(ix.u32[k] & 7) as usize]),
                };
                put256(cpu, dr, 1, &w);
            }
            OP_VPERMQ | OP_VPERMPD => {
                let t = src256(cpu, insn, s, 1);
                let w = W256 {
                    u64: core::array::from_fn(|k| t.u64[((i.ops[2].imm >> (2 * k)) & 3) as usize]),
                };
                put256(cpu, dr, 1, &w);
            }
            OP_VPSLLVD | OP_VPSRLVD | OP_VPSRAVD => {
                let mut a = reg256(cpu, vv);
                let cc = src256(cpu, insn, s, l);
                for k in 0..8 {
                    let n = cc.u32[k];
                    if op == OP_VPSRAVD {
                        a.i32[k] >>= n.min(31);
                    } else {
                        a.u32[k] = if n > 31 {
                            0
                        } else if op == OP_VPSLLVD {
                            a.u32[k] << n
                        } else {
                            a.u32[k] >> n
                        };
                    }
                }
                put256(cpu, dr, l, &a);
            }
            OP_VPSLLVQ | OP_VPSRLVQ => {
                let mut a = reg256(cpu, vv);
                let cc = src256(cpu, insn, s, l);
                for k in 0..4 {
                    let n = cc.u64[k];
                    a.u64[k] = if n > 63 {
                        0
                    } else if op == OP_VPSLLVQ {
                        a.u64[k] << n
                    } else {
                        a.u64[k] >> n
                    };
                }
                put256(cpu, dr, l, &a);
            }
            OP_VPMASKMOVD | OP_VPMASKMOVQ | OP_VMASKMOVPS | OP_VMASKMOVPD => {
                let esz: usize = if op == OP_VPMASKMOVQ || op == OP_VMASKMOVPD {
                    8
                } else {
                    4
                };
                let n = if l != 0 { 32 } else { 16 } / esz;
                let m = reg256(cpu, vv);
                let on = |k: usize| {
                    if esz == 8 {
                        m.u64[k] >> 63 != 0
                    } else {
                        m.u32[k] >> 31 != 0
                    }
                };
                if u32::from(d.kind) == OPK_MEM {
                    let w = reg256(cpu, i32::from(s.reg));
                    let a = ea(cpu, insn, d);
                    for k in (0..n).filter(|&k| on(k)) {
                        st(
                            a + (k * esz) as u64,
                            esz as i32,
                            if esz == 8 { w.u64[k] } else { u64::from(w.u32[k]) },
                        );
                    }
                    return OK;
                }
                let a = ea(cpu, insn, s);
                let mut w = W256 { u64: [0; 4] };
                for k in (0..n).filter(|&k| on(k)) {
                    if esz == 8 {
                        w.u64[k] = ld(a + (k * 8) as u64, 8);
                    } else {
                        w.u32[k] = ld(a + (k * 4) as u64, 4) as u32;
                    }
                }
                put256(cpu, dr, l, &w);
            }
            OP_VPGATHERDD | OP_VPGATHERDQ | OP_VPGATHERQD | OP_VPGATHERQQ | OP_VGATHERDPS | OP_VGATHERDPD
            | OP_VGATHERQPS | OP_VGATHERQPD => {
                let k = if op >= OP_VGATHERDPS {
                    op - OP_VGATHERDPS
                } else {
                    op - OP_VPGATHERDD
                };
                let q = k & 1 != 0;
                let qidx = (k >> 1) & 1 != 0;
                let esz: usize = if q { 8 } else { 4 };
                let n: usize = if q || qidx {
                    if l != 0 { 4 } else { 2 }
                } else if l != 0 {
                    8
                } else {
                    4
                };
                let mut w = reg256(cpu, dr);
                let m = reg256(cpu, vv);
                let ix = reg256(cpu, i32::from(s.index));
                let seg = match u32::from(i.seg) {
                    SEG_FS => c.fs_base,
                    SEG_GS => c.gs_base,
                    _ => 0,
                };
                let base = (s.disp as u64).wrapping_add(if u32::from(s.base) != crate::cpu::REG_NONE {
                    c.gpr[usize::from(s.base)]
                } else {
                    0
                });
                for e in 0..n {
                    if !(if q { m.u64[e] >> 63 != 0 } else { m.u32[e] >> 31 != 0 }) {
                        continue;
                    }
                    let idx = if qidx { ix.i64[e] } else { i64::from(ix.i32[e]) };
                    let mut a = base.wrapping_add((idx as u64) << s.scale);
                    if i.addrsize == 4 {
                        a = u64::from(a as u32);
                    }
                    let v = ld(a.wrapping_add(seg), esz as i32);
                    if q {
                        w.u64[e] = v;
                    } else {
                        w.u32[e] = v as u32;
                    }
                }
                w.u8[n * esz..].fill(0);
                put256(cpu, dr, 1, &w);
                put256(cpu, vv, 1, &W256 { u64: [0; 4] });
            }
            OP_VZEROUPPER => {
                c.ymmh.0 = [Vec128 { lo: 0, hi: 0 }; 16];
                c.ymmh_all_zero = 1;
            }
            OP_VZEROALL => {
                c.ymmh.0 = [Vec128 { lo: 0, hi: 0 }; 16];
                c.xmm.0 = [Vec128 { lo: 0, hi: 0 }; 16];
                c.ymmh_all_zero = 1;
            }
            _ => return EUNSUP,
        }
    }
    OK
}

/// Port of C `do_avx256_cross` (src/interp_sse.c:2156): 256-bit forms whose lanes cross the halves.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_avx256_cross(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let dr = i32::from(d.reg);
        let op = u32::from(i.op);
        let mut r = XVec::default();
        match op {
            OP_CVTPD2PS | OP_CVTPD2DQ | OP_CVTTPD2DQ => {
                let (lo, hi) = read256p(cpu, insn, s);
                let v = [lo.d[0], lo.d[1], hi.d[0], hi.d[1]];
                for k in 0..4 {
                    if op == OP_CVTPD2PS {
                        r.f[k] = v[k] as f32;
                    } else {
                        r.i32[k] = cvt_d2i32(v[k], i32::from(op == OP_CVTTPD2DQ));
                    }
                }
                write_xmm_zero_hi(cpu, dr, r);
            }
            OP_CVTPS2PD | OP_CVTDQ2PD => {
                let b = vec_of(if u32::from(s.kind) == OPK_XMM {
                    *xmm(cpu, s.reg)
                } else {
                    mem_read16(cpu, insn, s, 0)
                });
                let cv = |k: usize| {
                    if op == OP_CVTPS2PD {
                        f64::from(b.f[k])
                    } else {
                        f64::from(b.i32[k])
                    }
                };
                write_ymm(cpu, dr, XVec { d: [cv(0), cv(1)] }, XVec { d: [cv(2), cv(3)] });
            }
            OP_MOVMSKPS | OP_MOVMSKPD | OP_PMOVMSKB => {
                let a = vec_of(*xmm(cpu, s.reg));
                let b = vec_of((*cpu).ymmh.0[usize::from(s.reg)]);
                let mut m = 0u64;
                match op {
                    OP_MOVMSKPS => (0..4).for_each(|k| {
                        m |= u64::from(a.u32[k] >> 31) << k;
                        m |= u64::from(b.u32[k] >> 31) << (4 + k);
                    }),
                    OP_MOVMSKPD => (0..2).for_each(|k| {
                        m |= (a.u64[k] >> 63) << k;
                        m |= (b.u64[k] >> 63) << (2 + k);
                    }),
                    _ => (0..16).for_each(|k| {
                        m |= u64::from(a.u8[k] >> 7) << k;
                        m |= u64::from(b.u8[k] >> 7) << (16 + k);
                    }),
                }
                write_op(cpu, insn, d, m);
            }
            OP_PTEST => {
                let (alo, ahi) = (vec_of(*xmm(cpu, d.reg)), vec_of((*cpu).ymmh.0[usize::from(d.reg)]));
                let (blo, bhi) = read256p(cpu, insn, s);
                let zf = ((alo.u64[0] & blo.u64[0])
                    | (alo.u64[1] & blo.u64[1])
                    | (ahi.u64[0] & bhi.u64[0])
                    | (ahi.u64[1] & bhi.u64[1]))
                    == 0;
                let cf = ((!alo.u64[0] & blo.u64[0])
                    | (!alo.u64[1] & blo.u64[1])
                    | (!ahi.u64[0] & bhi.u64[0])
                    | (!ahi.u64[1] & bhi.u64[1]))
                    == 0;
                flag_assign(cpu, ZF, i32::from(zf));
                flag_assign(cpu, CF, i32::from(cf));
                flag_assign(cpu, PF, 0);
                flag_assign(cpu, AF, 0);
                flag_assign(cpu, SF, 0);
                flag_assign(cpu, OF, 0);
            }
            OP_PMOVZXBW | OP_PMOVZXBD | OP_PMOVZXBQ | OP_PMOVZXWD | OP_PMOVZXWQ | OP_PMOVZXDQ | OP_PMOVSXBW
            | OP_PMOVSXBD | OP_PMOVSXBQ | OP_PMOVSXWD | OP_PMOVSXWQ | OP_PMOVSXDQ => {
                let (inw, out, sgn): (usize, usize, bool) = match op {
                    OP_PMOVZXBW => (1, 2, false),
                    OP_PMOVSXBW => (1, 2, true),
                    OP_PMOVZXBD => (1, 4, false),
                    OP_PMOVSXBD => (1, 4, true),
                    OP_PMOVZXBQ => (1, 8, false),
                    OP_PMOVSXBQ => (1, 8, true),
                    OP_PMOVZXWD => (2, 4, false),
                    OP_PMOVSXWD => (2, 4, true),
                    OP_PMOVZXWQ => (2, 8, false),
                    OP_PMOVSXWQ => (2, 8, true),
                    _ => (4, 8, op == OP_PMOVSXDQ),
                };
                let n = 32 / out;
                let srcbytes = (n * inw) as i32;
                let b = if u32::from(s.kind) == OPK_XMM {
                    vec_of(*xmm(cpu, s.reg))
                } else {
                    let lo = ld(ea(cpu, insn, s), srcbytes.min(8));
                    let hi = if srcbytes > 8 {
                        ld(ea(cpu, insn, s) + 8, srcbytes - 8)
                    } else {
                        0
                    };
                    vec_of(Vec128 { lo, hi })
                };
                let mut outb = [0u8; 32];
                for k in 0..n {
                    let v: i64 = match (inw, sgn) {
                        (1, true) => i64::from(b.i8[k]),
                        (1, false) => i64::from(b.u8[k]),
                        (2, true) => i64::from(b.i16[k]),
                        (2, false) => i64::from(b.u16[k]),
                        (_, true) => i64::from(b.i32[k]),
                        (_, false) => i64::from(b.u32[k]),
                    };
                    outb[k * out..(k + 1) * out].copy_from_slice(&v.to_le_bytes()[..out]);
                }
                let lo = XVec {
                    u8: outb[..16].try_into().unwrap_or_default(),
                };
                let hi = XVec {
                    u8: outb[16..].try_into().unwrap_or_default(),
                };
                write_ymm(cpu, dr, lo, hi);
            }
            _ => return EUNSUP,
        }
    }
    OK
}

/// Port of C `fma_elem_d` (src/interp_sse.c:2237): fused, with x86's NaN propagation.
fn fma_elem_d(a: f64, b: f64, c: f64, negmul: i32, negadd: i32) -> f64 {
    if a.is_nan() || b.is_nan() || c.is_nan() {
        let n = if a.is_nan() {
            a
        } else if b.is_nan() {
            b
        } else {
            c
        };
        return fixnan_d(n, n, n);
    }
    let x = if negmul != 0 { -a } else { a };
    let z = if negadd != 0 { -c } else { c };
    fixnan_d(0.0, 0.0, x.mul_add(b, z))
}

/// Port of C `fma_elem_f` (src/interp_sse.c:2246).
fn fma_elem_f(a: f32, b: f32, c: f32, negmul: i32, negadd: i32) -> f32 {
    if a.is_nan() || b.is_nan() || c.is_nan() {
        let n = if a.is_nan() {
            a
        } else if b.is_nan() {
            b
        } else {
            c
        };
        return fixnan_f(n, n, n);
    }
    let x = if negmul != 0 { -a } else { a };
    let z = if negadd != 0 { -c } else { c };
    fixnan_f(0.0, 0.0, x.mul_add(b, z))
}

/// Port of C `do_fma` (src/interp_sse.c:2255): the 60 FMA3 forms, from their index: pd, the kind (madd, msub,
/// nmadd, ..., addsub, subadd, scalars) and the operand order (132, 213, 231).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn do_fma(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let idx = u32::from(i.op) - OP_VFMA_FIRST;
        let pd = idx & 1 != 0;
        let kind = (idx >> 1) % 10;
        let order = (idx >> 1) / 10;
        let scalar = kind >= 3 && kind & 1 != 0;
        let l = i32::from(!scalar && u64::from(i.vex) & VEX_L != 0);
        let n = if scalar {
            1
        } else {
            (if l != 0 { 4 } else { 2 }) * if pd { 1 } else { 2 }
        };
        let o1 = reg256(cpu, i32::from(d.reg));
        let o2 = reg256(cpu, i32::from(i.vvvv));
        let o3 = if scalar && u32::from(s.kind) == OPK_MEM {
            W256 {
                u64: [ld(ea(cpu, insn, s), if pd { 8 } else { 4 }), 0, 0, 0],
            }
        } else {
            src256(cpu, insn, s, l)
        };
        let a = if order == 0 { o1 } else { o2 };
        let b = if order == 1 { o1 } else { o3 };
        let c = match order {
            0 => o2,
            1 => o3,
            _ => o1,
        };
        let negmul = i32::from(kind >= 6);
        let mut r = o1;
        for k in 0..n {
            let negadd = i32::from(match kind {
                0 => k & 1 == 0,
                1 => k & 1 != 0,
                _ => kind == 4 || kind == 5 || kind >= 8,
            });
            if pd {
                let v = fma_elem_d(
                    f64::from_bits(a.u64[k]),
                    f64::from_bits(b.u64[k]),
                    f64::from_bits(c.u64[k]),
                    negmul,
                    negadd,
                );
                r.u64[k] = v.to_bits();
            } else {
                let v = fma_elem_f(
                    f32::from_bits(a.u32[k]),
                    f32::from_bits(b.u32[k]),
                    f32::from_bits(c.u32[k]),
                    negmul,
                    negadd,
                );
                r.u32[k] = v.to_bits();
            }
        }
        put256(cpu, i32::from(d.reg), l, &r);
    }
    OK
}

/// Port of C `vex_lig` (src/interp_sse.c:2299): the scalar forms, which ignore VEX.L.
fn vex_lig(op: i32) -> i32 {
    i32::from(matches!(
        op as u32,
        OP_ADDSS
            | OP_ADDSD
            | OP_SUBSS
            | OP_SUBSD
            | OP_MULSS
            | OP_MULSD
            | OP_DIVSS
            | OP_DIVSD
            | OP_MINSS
            | OP_MINSD
            | OP_MAXSS
            | OP_MAXSD
            | OP_SQRTSS
            | OP_SQRTSD
            | OP_RSQRTSS
            | OP_RCPSS
            | OP_CMPSS
            | OP_CMPSDX
            | OP_ROUNDSS
            | OP_ROUNDSD
            | OP_COMISS
            | OP_COMISD
            | OP_UCOMISS
            | OP_UCOMISD
            | OP_CVTSI2SS
            | OP_CVTSI2SD
            | OP_CVTSS2SI
            | OP_CVTSD2SI
            | OP_CVTTSS2SI
            | OP_CVTTSD2SI
            | OP_CVTSS2SD
            | OP_CVTSD2SS
            | OP_MOVSS
            | OP_MOVSDX
    ))
}

/// Port of C `vex_writes_xmm_dst` (src/interp_sse.c:2317).
///
/// # Safety
///
/// `insn` valid.
unsafe fn vex_writes_xmm_dst(insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        if u32::from(i.ops[0].kind) != OPK_XMM {
            return 0;
        }
        i32::from(!matches!(
            u32::from(i.op),
            OP_COMISS | OP_COMISD | OP_UCOMISS | OP_UCOMISD | OP_PTEST | OP_VTESTPS | OP_VTESTPD
        ))
    }
}

/// Port of C `vex_is_shift` (src/interp_sse.c:2329).
fn vex_is_shift(op: i32) -> i32 {
    i32::from(matches!(
        op as u32,
        OP_PSLLW | OP_PSLLD | OP_PSLLQ | OP_PSRLW | OP_PSRLD | OP_PSRLQ | OP_PSRAW | OP_PSRAD | OP_PSLLDQ | OP_PSRLDQ
    ))
}

/// Port of C `mmx_packs_halves` (src/interp_sse.c:2341): the ops whose 128-bit result takes a half from each
/// source.
fn mmx_packs_halves(op: i32) -> i32 {
    i32::from(matches!(
        op as u32,
        OP_PACKSSWB
            | OP_PACKSSDW
            | OP_PACKUSWB
            | OP_PHADDW
            | OP_PHADDD
            | OP_PHADDSW
            | OP_PHSUBW
            | OP_PHSUBD
            | OP_PHSUBSW
    ))
}

/// Port of C `mmx_read` (src/interp_sse.c:2353).
///
/// # Safety
///
/// `cpu`, `insn` and `op` valid.
unsafe fn mmx_read(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        match u32::from((*op).kind) {
            OPK_MMX => (*cpu).mmx[usize::from((*op).reg)],
            OPK_XMM => xmm(cpu, (*op).reg).lo,
            _ => read_op(cpu, insn, op),
        }
    }
}

/// Port of C `mmx_exec` (src/interp_sse.c:2362): MMX forms, most run as their SSE form on the low half of xmm0
/// and xmm1, which are put back after.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn mmx_exec(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; every view of the union is plain data.
    unsafe {
        let i = &*insn;
        let (d, s) = (&i.ops[0], &i.ops[1]);
        let c = &mut *cpu;
        let dr = usize::from(d.reg);
        let op = u32::from(i.op);
        match op {
            OP_MOVD | OP_MOVQX => {
                let v = mmx_read(cpu, insn, s);
                match u32::from(d.kind) {
                    OPK_MMX => c.mmx[dr] = v,
                    OPK_XMM => c.xmm.0[dr] = Vec128 { lo: v, hi: 0 },
                    _ => write_op(cpu, insn, d, v),
                }
            }
            OP_PINSRW => {
                let sh = 16 * (i.ops[2].imm & 3);
                let w = mmx_read(cpu, insn, s) & 0xffff;
                c.mmx[dr] = (c.mmx[dr] & !(0xffff << sh)) | (w << sh);
            }
            OP_PEXTRW => {
                let v = (c.mmx[usize::from(s.reg)] >> (16 * (i.ops[2].imm & 3))) & 0xffff;
                write_gpr(cpu, u32::from(d.reg), 4, 0, v);
            }
            OP_PMOVMSKB => {
                let v = c.mmx[usize::from(s.reg)];
                let m = (0..8).fold(0u64, |m, k| m | (((v >> (8 * k + 7)) & 1) << k));
                write_gpr(cpu, u32::from(d.reg), 4, 0, m);
            }
            OP_CVTPI2PS => {
                let v = mmx_read(cpu, insn, s);
                let mut r = vec_of(c.xmm.0[dr]);
                r.f[0] = v as i32 as f32;
                r.f[1] = (v >> 32) as i32 as f32;
                c.xmm.0[dr] = r.q;
            }
            OP_CVTPI2PD => {
                let v = mmx_read(cpu, insn, s);
                c.xmm.0[dr] = XVec {
                    d: [f64::from(v as i32), f64::from((v >> 32) as i32)],
                }
                .q;
            }
            OP_CVTPS2PI | OP_CVTTPS2PI => {
                let b = vec_read(cpu, insn, s);
                let t = i32::from(op == OP_CVTTPS2PI);
                c.mmx[dr] = u64::from(cvt_f2i32(b.f[0], t) as u32) | (u64::from(cvt_f2i32(b.f[1], t) as u32) << 32);
            }
            OP_CVTPD2PI | OP_CVTTPD2PI => {
                let b = vec_read(cpu, insn, s);
                let t = i32::from(op == OP_CVTTPD2PI);
                c.mmx[dr] = u64::from(cvt_d2i32(b.d[0], t) as u32) | (u64::from(cvt_d2i32(b.d[1], t) as u32) << 32);
            }
            _ => {
                if u32::from(d.kind) != OPK_MMX {
                    return EUNSUP;
                }
                let has_src = u32::from(s.kind) == OPK_MMX || u32::from(s.kind) == OPK_MEM;
                let mut a = Vec128 { lo: c.mmx[dr], hi: 0 };
                let mut bv = Vec128 {
                    lo: if has_src { mmx_read(cpu, insn, s) } else { 0 },
                    hi: 0,
                };
                let mut t = *i;
                match op {
                    OP_PUNPCKHBW | OP_PUNPCKHWD | OP_PUNPCKHDQ => {
                        t.op = match op {
                            OP_PUNPCKHBW => OP_PUNPCKLBW,
                            OP_PUNPCKHWD => OP_PUNPCKLWD,
                            _ => OP_PUNPCKLDQ,
                        } as u16;
                        a.lo >>= 32;
                        bv.lo >>= 32;
                    }
                    OP_PSHUFB => bv.lo &= 0x8787_8787_8787_8787,
                    OP_PALIGNR => {
                        bv.hi = a.lo;
                        a.lo = 0;
                    }
                    _ => {}
                }
                t.ops[0].kind = OPK_XMM as u8;
                t.ops[0].reg = 0;
                t.ops[0].size = 16;
                if has_src {
                    t.ops[1] = t.ops[0];
                    t.ops[1].reg = 1;
                }
                let c = &mut *cpu;
                let (keep0, keep1) = (c.xmm.0[0], c.xmm.0[1]);
                c.xmm.0[0] = a;
                c.xmm.0[1] = bv;
                let rc = sse_exec(vm, cpu, &t);
                let c = &mut *cpu;
                let r = c.xmm.0[0];
                c.xmm.0[0] = keep0;
                c.xmm.0[1] = keep1;
                if rc != OK {
                    return rc;
                }
                c.mmx[dr] = if mmx_packs_halves(op as i32) != 0 {
                    (r.lo & 0xffff_ffff) | ((r.hi & 0xffff_ffff) << 32)
                } else {
                    r.lo
                };
            }
        }
        if insn_has_mmx(insn) != 0 {
            (*cpu).ftop = 0;
            (*cpu).ftw = 0xff;
        }
    }
    OK
}

/// Port of C `ocerz_interp_sse` (src/interp_sse.c:2470): legacy SSE and MMX, and VEX forms: AVX-only ones,
/// FMA, 128-bit forms (the upper half zeroed), cross-lane 256-bit ones, and the rest as two 128-bit halves.
///
/// # Safety
///
/// `cpu` and `insn` valid.
pub unsafe fn interp_sse(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        let op = u32::from(i.op);
        if i.vex == 0 {
            if insn_has_mmx(insn) != 0 || op == OP_CVTPI2PS || op == OP_CVTPI2PD {
                return mmx_exec(vm, cpu, insn);
            }
            return sse_exec(vm, cpu, insn);
        }
        match op {
            OP_VBROADCASTSS | OP_VBROADCASTSD | OP_VBROADCASTF128 | OP_VPERMILPS | OP_VPERMILPD | OP_VTESTPS
            | OP_VTESTPD | OP_VCVTPH2PS | OP_VCVTPS2PH | OP_VINSERTF128 | OP_VEXTRACTF128 | OP_VPERM2F128
            | OP_VZEROUPPER | OP_VZEROALL | OP_VPBROADCASTB | OP_VPBROADCASTW | OP_VPBROADCASTD | OP_VPBROADCASTQ
            | OP_VBROADCASTI128 | OP_VINSERTI128 | OP_VEXTRACTI128 | OP_VPERM2I128 | OP_VPBLENDD | OP_VPERMD
            | OP_VPERMPS | OP_VPERMQ | OP_VPERMPD | OP_VPSLLVD | OP_VPSLLVQ | OP_VPSRLVD | OP_VPSRLVQ | OP_VPSRAVD
            | OP_VPMASKMOVD | OP_VPMASKMOVQ | OP_VMASKMOVPS | OP_VMASKMOVPD | OP_VPGATHERDD | OP_VPGATHERDQ
            | OP_VPGATHERQD | OP_VPGATHERQQ | OP_VGATHERDPS | OP_VGATHERDPD | OP_VGATHERQPS | OP_VGATHERQPD => {
                return do_avx_only(cpu, insn);
            }
            _ => {}
        }
        if (OP_VFMA_FIRST..=OP_VFMA_LAST).contains(&op) {
            return do_fma(cpu, insn);
        }
        if u64::from(i.vex) & VEX_L == 0 || vex_lig(op as i32) != 0 {
            let rc = sse_exec(vm, cpu, insn);
            if rc != OK {
                return rc;
            }
            if vex_writes_xmm_dst(insn) != 0 {
                (*cpu).ymmh.0[usize::from(i.ops[0].reg)] = Vec128 { lo: 0, hi: 0 };
            }
            return OK;
        }
        match op {
            OP_CVTPD2PS | OP_CVTPD2DQ | OP_CVTTPD2DQ | OP_CVTPS2PD | OP_CVTDQ2PD | OP_MOVMSKPS | OP_MOVMSKPD
            | OP_PMOVMSKB | OP_PTEST | OP_PMOVZXBW | OP_PMOVZXBD | OP_PMOVZXBQ | OP_PMOVZXWD | OP_PMOVZXWQ
            | OP_PMOVZXDQ | OP_PMOVSXBW | OP_PMOVSXBD | OP_PMOVSXBQ | OP_PMOVSXWD | OP_PMOVSXWQ | OP_PMOVSXDQ => {
                return do_avx256_cross(cpu, insn);
            }
            _ => {}
        }
        let rc = sse_exec(vm, cpu, insn);
        if rc != OK {
            return rc;
        }
        let mut hi = *i;
        let mut regs: [usize; 5] = [0; 5];
        let mut nregs = 0;
        let shift = vex_is_shift(op as i32) != 0;
        let mut add = |r: usize, regs: &mut [usize; 5], nregs: &mut usize| {
            if !regs[..*nregs].contains(&r) {
                regs[*nregs] = r;
                *nregs += 1;
            }
        };
        for k in 0..usize::from(i.nops) {
            if shift && k == 1 {
                continue;
            }
            match u32::from(i.ops[k].kind) {
                OPK_XMM => add(usize::from(i.ops[k].reg), &mut regs, &mut nregs),
                OPK_MEM => hi.ops[k].disp += 16,
                _ => {}
            }
        }
        if u64::from(i.vex) & VEX_NDS != 0 {
            add(usize::from(i.vvvv), &mut regs, &mut nregs);
        }
        let imm = i.ops[2].imm;
        match op {
            OP_BLENDPS => hi.ops[2].imm = (imm >> 4) & 0xf,
            OP_BLENDPD | OP_SHUFPD => hi.ops[2].imm = (imm >> 2) & 0x3,
            OP_MPSADBW => hi.ops[2].imm = (imm >> 3) & 0x7,
            _ => {}
        }
        let swap = |cpu: *mut Cpu| {
            let c = &mut *cpu;
            for &r in &regs[..nregs] {
                core::mem::swap(&mut c.xmm.0[r], &mut c.ymmh.0[r]);
            }
        };
        swap(cpu);
        let rc = sse_exec(vm, cpu, &hi);
        swap(cpu);
        (*cpu).ymmh_all_zero = 0;
        rc
    }
}

const OK: i32 = STEP_OK as i32;

unsafe extern "C" {
    safe fn rintf(x: f32) -> f32;
    safe fn rint(x: f64) -> f64;
    safe fn lrintf(x: f32) -> libc::c_long;
    safe fn lrint(x: f64) -> libc::c_long;
    safe fn llrintf(x: f32) -> libc::c_longlong;
    safe fn llrint(x: f64) -> libc::c_longlong;
}

/// The cpu's xmm register `r`.
///
/// # Safety
///
/// `cpu` valid, and no other reference to the register live.
unsafe fn xmm<'a>(cpu: *mut Cpu, r: u8) -> &'a mut Vec128 {
    // SAFETY: per the contract.
    unsafe { &mut (*cpu).xmm.0[usize::from(r)] }
}

/// The 16 predicates of cmpps/vcmpps.
fn cmp_pred(unord: bool, lt: bool, eq: bool, gt: bool, pred: i32) -> i32 {
    i32::from(match pred & 15 {
        0 => !unord && eq,
        1 => !unord && lt,
        2 => !unord && (lt || eq),
        3 => unord,
        4 => unord || !eq,
        5 => unord || !lt,
        6 => unord || !(lt || eq),
        7 => !unord,
        8 => unord || eq,
        9 => unord || lt,
        10 => unord || lt || eq,
        11 => false,
        12 => !unord && !eq,
        13 => !unord && (gt || eq),
        14 => !unord && gt,
        _ => true,
    })
}

/// All ones or zero, as wide as the lane.
fn ones32(c: i32) -> u32 {
    if c != 0 { u32::MAX } else { 0 }
}

/// All ones or zero, 64 bits.
fn ones64(c: i32) -> u64 {
    if c != 0 { u64::MAX } else { 0 }
}

/// The four bytes of each column mixed by the matrix's rows (`m[row][col]`).
fn aes_mix(s: XVec, m: [[u8; 4]; 4]) -> XVec {
    // SAFETY: every view of the union is plain data.
    let s = unsafe { s.u8 };
    XVec {
        u8: core::array::from_fn(|k| {
            let (c, row) = (k / 4, k % 4);
            (0..4).fold(0, |acc, j| acc ^ aes_gmul(s[c * 4 + j], m[row][j]))
        }),
    }
}

/// [`read256`] as a pair.
///
/// # Safety
///
/// As read256.
unsafe fn read256p(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> (XVec, XVec) {
    let (mut lo, mut hi) = (XVec::default(), XVec::default());
    // SAFETY: per the contract.
    unsafe { read256(cpu, insn, op, &raw mut lo, &raw mut hi) };
    (lo, hi)
}

/// A 256-bit register from its halves.
fn w256_of(lo: Vec128, hi: Vec128) -> W256 {
    W256 {
        u64: [lo.lo, lo.hi, hi.lo, hi.hi],
    }
}
