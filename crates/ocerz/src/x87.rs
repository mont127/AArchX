//! The x87 unit, interpreted.
//!
//! ---- registers ----
//! The eight data registers are IEEE doubles in OcerzCPU.fpr, indexed by
//! physical register; ST(i) is fpr[(ftop + i) & 7].  The real registers are
//! 80-bit extended, and so are m80 operands and the FNSAVE and FXSAVE images,
//! but a double keeps x87 arithmetic on the host's floating-point unit, and
//! rosettax87_jit, which 32-bit games ran on before, makes the same choice.
//! What a double cannot hold is a value loaded from memory as more than a
//! double: a 64-bit integer, which is not a matter of precision at all -
//! Delphi's and Free Pascal's Move() copy eight bytes at a time as fild qword /
//! fistp qword, so a rounded integer is corrupted memory (OMSI 2 died reading
//! its own form resource) - and an 80-bit value moved with fld tbyte / fstp
//! tbyte, which is how compilers copy a long double.  Each register therefore
//! also has an exact 80-bit image in fpr_xm and fpr_xe, which counts while its
//! bit in fpr_x_ok is set AND the double is still, bit for bit, the image
//! rounded to double.  FILD, FBLD, the constant loads, an m80 load and the
//! FRSTOR and FXRSTOR images fill it; FLD ST(i), FST ST(i), FXCH and FCMOVcc
//! carry it; every other write clears the bit.  Integer stores, FBSTP, the
//! 80-bit images, FXAM and the tag word read it, so an integer, a long double, a
//! denormal or a NaN payload goes through loads, stores and context switches
//! unchanged.  The second condition keeps the image safe from a writer outside
//! this file that forgets the bit.
//!
//! ftw is the abridged tag word, bit p set while physical register p holds a
//! value, as FXSAVE stores it; FNSTENV and FNSAVE expand it to the two-bit form
//! from the register contents.  Pushes, pops, FFREE and FXCH keep it, which
//! FXAM's "empty" class needs.  A push onto a full register or a read of an
//! empty one is not a stack fault: the value passes through, since a tag that
//! went wrong somewhere outside the unit must never turn data into NaNs.  TOP is
//! ftop; the TOP field of fsw is ignored and synthesized whenever fsw is read.
//!
//! ---- arithmetic ----
//! Each operation runs on the host's floating-point unit with FPCR set from the
//! control word - rounding from RC, flush-to-zero off - whatever MXCSR asked of
//! SSE, and FPSR is saved around it, so the flags it raises go to fsw only and
//! x87 arithmetic never shows in MXCSR, as on x86.  Precision control 24, which
//! Direct3D 9 sets, rounds FADD, FSUB, FMUL, FDIV and FSQRT results to a
//! 24-bit significand without narrowing the exponent; 53 and 64 both leave the
//! double.  NaNs follow the x87 rules rather than arm64's or SSE's: an invalid
//! operation with no NaN operand gives the negative default NaN, a single NaN
//! operand comes back quieted, and of two NaNs a QNaN beats an SNaN and
//! otherwise the larger significand wins, the positive one on a tie, as Rosetta
//! does.  FCHS and FABS change the sign bit of
//! anything, NaNs included.  Unmasked exceptions do not trap, C1 does not say
//! which way a result was rounded, and the instruction and operand pointers in
//! the environment images are zero.
//!
//! ---- the rest ----
//! FIST, FISTP and FISTTP store the integer indefinite (0x8000, 0x80000000 or
//! 0x8000000000000000) for a NaN or a value out of range, with IE.  FPREM and
//! FPREM1 reduce in one step when the exponents differ by less than 64, with
//! C2 clear and the low three quotient bits in C0, C3 and C1, and otherwise
//! take a partial step and set C2, as the hardware does; the partial remainder
//! is fmod against the divisor scaled by a power of two, which is exact.  FSIN,
//! FCOS, FPTAN and FSINCOS leave an operand of magnitude 2^63 or more alone and
//! set C2.  The control word's bit 6 always reads as one.  Where Rosetta and the
//! SDM part, Rosetta wins, since it is what these programs ran on: FNSTENV
//! leaves the exception masks alone, and the pad words of the environment
//! images are zero.
//!
//! ---- the translated forms ----
//! src/jit.c translates the common forms with this file as their
//! specification.  A translated instruction leaves every value, image, image
//! bit, tag, TOP and fsw bit that this file would, exception flags included -
//! it computes them rather than reading FPSR - and comes here for whatever it
//! cannot reproduce: NaNs, infinite results, tiny products and quotients,
//! rounding other than to nearest, integer stores out of range or from a valid
//! image.  tests/diff32.c compares the two bit for bit, so a change to the
//! semantics here is a change there.

use crate::cpu::{AF, CF, Cpu, OF, PF, SF, ZF};
use crate::decode::*;
use crate::interp_common::{ea as ocerz_ea, write_gpr as ocerz_write_gpr};
use crate::mem::{ld as ocerz_ld, ocerz_g2h, ocerz_st};
use core::ffi::c_int;

unsafe extern "C" {
    safe fn ilogb(x: f64) -> c_int;
    safe fn ldexp(x: f64, e: c_int) -> f64;
    safe fn scalbn(x: f64, e: c_int) -> f64;
    safe fn fmod(x: f64, y: f64) -> f64;
    fn remquo(x: f64, y: f64, quo: *mut c_int) -> f64;
    safe fn nearbyint(x: f64) -> f64;
    safe fn rint(x: f64) -> f64;
    safe fn expm1(x: f64) -> f64;
    safe fn log2(x: f64) -> f64;
    safe fn log1p(x: f64) -> f64;
    safe fn atan2(y: f64, x: f64) -> f64;
    safe fn sin(x: f64) -> f64;
    safe fn cos(x: f64) -> f64;
    safe fn tan(x: f64) -> f64;
}

const X87_IE: u32 = 0x0001;
const X87_ZE: u32 = 0x0004;
const X87_OE: u32 = 0x0008;
const X87_UE: u32 = 0x0010;
const X87_PE: u32 = 0x0020;
const X87_FLAGS: u32 = X87_IE | X87_ZE | X87_OE | X87_UE | X87_PE;
const X87_C0: u32 = 0x0100;
const X87_C1: u32 = 0x0200;
const X87_C2: u32 = 0x0400;
const X87_C3: u32 = 0x4000;
const X87_CC: u32 = X87_C0 | X87_C1 | X87_C2 | X87_C3;

const DBL_SIGN: u64 = 0x8000000000000000;
const DBL_EXP: u64 = 0x7ff0000000000000;
const DBL_FRAC: u64 = 0x000fffffffffffff;
const DBL_QUIET: u64 = 0x0008000000000000;
const X87_DEFAULT_NAN: u64 = 0xfff8000000000000;

/// The C code kept a value in a `volatile` so the compiler could not move the operation across the
/// writes of the FP control registers; this is the same barrier for an `f64`.
#[inline(always)]
fn vol(x: f64) -> f64 {
    let mut slot = x;
    // SAFETY: `slot` is a live local; the volatile accesses only pin the order of the surrounding operations.
    unsafe {
        core::ptr::write_volatile(&mut slot, x);
        core::ptr::read_volatile(&slot)
    }
}

/// The same barrier for an `f32`.
#[inline(always)]
fn vol32(x: f32) -> f32 {
    let mut slot = x;
    // SAFETY: `slot` is a live local; the volatile accesses only pin the order of the surrounding operations.
    unsafe {
        core::ptr::write_volatile(&mut slot, x);
        core::ptr::read_volatile(&slot)
    }
}

// ---- bits ----

#[inline(always)]
fn dbits(d: f64) -> u64 {
    d.to_bits()
}

#[inline(always)]
fn bitsd(u: u64) -> f64 {
    f64::from_bits(u)
}

#[inline(always)]
fn is_nan_bits(u: u64) -> bool {
    (u & DBL_EXP) == DBL_EXP && (u & DBL_FRAC) != 0
}

#[inline(always)]
fn is_snan(d: f64) -> bool {
    let u = dbits(d);
    is_nan_bits(u) && (u & DBL_QUIET) == 0
}

#[inline(always)]
fn quieted(d: f64) -> f64 {
    bitsd(dbits(d) | DBL_QUIET)
}

fn nan1(a: f64) -> f64 {
    if a.is_nan() { quieted(a) } else { bitsd(X87_DEFAULT_NAN) }
}

fn nan2(a: f64, b: f64) -> f64 {
    let an = a.is_nan();
    let bn = b.is_nan();
    if an && bn {
        let a_s = is_snan(a);
        let b_s = is_snan(b);
        if a_s != b_s {
            return quieted(if a_s { b } else { a });
        }
        let fa = dbits(a) & DBL_FRAC;
        let fb = dbits(b) & DBL_FRAC;
        if fa == fb {
            return quieted(if a.is_sign_negative() { b } else { a });
        }
        return quieted(if fb > fa { b } else { a });
    }
    if an {
        return quieted(a);
    }
    if bn {
        return quieted(b);
    }
    bitsd(X87_DEFAULT_NAN)
}

// ---- the host's floating-point environment around one operation ----

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct X87Env {
    fpcr: u64,
    fpsr: u64,
    want: u64,
}

const _: () = {
    assert!(core::mem::size_of::<X87Env>() == 24);
};

const FPCR_FIZ: u64 = 0x1;
const FPCR_RMODE: u64 = 3 << 22;
const FPCR_FZ: u64 = 1 << 24;
const FPCR_DN: u64 = 1 << 25;

#[inline(always)]
fn read_fpcr() -> u64 {
    let v: u64;
    // SAFETY: reading FPCR has no side effects.
    unsafe { core::arch::asm!("mrs {}, fpcr", out(reg) v, options(nostack, preserves_flags)) };
    v
}

#[inline(always)]
fn read_fpsr() -> u64 {
    let v: u64;
    // SAFETY: reading FPSR has no side effects.
    unsafe { core::arch::asm!("mrs {}, fpsr", out(reg) v, options(nostack, preserves_flags)) };
    v
}

#[inline(always)]
fn write_fpcr(v: u64) {
    // SAFETY: writing FPCR only changes the floating-point mode of this thread, which the caller restores.
    unsafe { core::arch::asm!("msr fpcr, {}", in(reg) v, options(nostack, preserves_flags)) };
}

#[inline(always)]
fn write_fpsr(v: u64) {
    // SAFETY: writing FPSR only changes the sticky exception flags of this thread.
    unsafe { core::arch::asm!("msr fpsr, {}", in(reg) v, options(nostack, preserves_flags)) };
}

#[inline(always)]
unsafe fn env_enter(cpu: *const Cpu) -> X87Env {
    const RMODE: [u64; 4] = [0, 2 << 22, 1 << 22, 3 << 22];
    let mut e = X87Env {
        fpcr: read_fpcr(),
        fpsr: read_fpsr(),
        want: 0,
    };
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    let fcw = unsafe { (*cpu).fcw };
    e.want = (e.fpcr & !(FPCR_RMODE | FPCR_FZ | FPCR_DN | FPCR_FIZ)) | RMODE[((fcw >> 10) & 3) as usize];
    if e.want != e.fpcr {
        write_fpcr(e.want);
    }
    write_fpsr(0);
    e
}

#[inline(always)]
unsafe fn env_leave(cpu: *mut Cpu, e: X87Env, keep: u32) {
    let f = read_fpsr();
    let mut x: u32 = 0;
    if f & 0x01 != 0 {
        x |= X87_IE;
    }
    if f & 0x02 != 0 {
        x |= X87_ZE;
    }
    if f & 0x04 != 0 {
        x |= X87_OE;
    }
    if f & 0x08 != 0 {
        x |= X87_UE;
    }
    if f & 0x10 != 0 {
        x |= X87_PE;
    }
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe { (*cpu).fsw |= (x & keep) as u16 };
    write_fpsr(e.fpsr);
    if e.want != e.fpcr {
        write_fpcr(e.fpcr);
    }
}

/// Precision control 24: round the significand only; the exponent range stays.
unsafe fn pc_round(cpu: *const Cpu, r: f64) -> f64 {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    let fcw = unsafe { (*cpu).fcw };
    if ((fcw >> 8) & 3) != 0 || r == 0.0 || !r.is_finite() {
        return r;
    }
    let e = ilogb(r);
    ldexp((ldexp(r, -e) as f32) as f64, e)
}

// ---- 80-bit images ----

/// The double nearest an 80-bit value, ties to even, computed without the FPU.
fn f80_to_dbits(mant: u64, se: u32) -> u64 {
    let mut mant = mant;
    let sign = ((se >> 15) as u64) << 63;
    let e = (se & 0x7fff) as i32;
    if e == 0x7fff {
        if (mant << 1) == 0 {
            return sign | DBL_EXP;
        }
        let f = (mant >> 11) & DBL_FRAC;
        return sign | DBL_EXP | if f != 0 { f } else { 1 };
    }
    if mant == 0 {
        return sign;
    }
    let lz = mant.leading_zeros() as i32;
    mant <<= lz;
    let mut be = (if e != 0 { e } else { 1 }) - 16383 - lz + 1023;
    if be >= 0x7ff {
        return sign | DBL_EXP;
    }
    let mut shift: i32 = 11;
    if be <= 0 {
        shift += 1 - be;
        be = 0;
    }
    let mut keep: u64;
    let rest: u64;
    if shift >= 65 {
        keep = 0;
        rest = 1;
    } else if shift == 64 {
        keep = 0;
        rest = mant;
    } else {
        keep = mant >> shift;
        rest = mant << (64 - shift);
    }
    if rest > (1u64 << 63) || (rest == (1u64 << 63) && (keep & 1) != 0) {
        keep = keep.wrapping_add(1);
    }
    let mut bits = if be != 0 {
        (((be - 1) as u64) << 52).wrapping_add(keep)
    } else {
        keep
    };
    if (bits & DBL_EXP) == DBL_EXP {
        bits = DBL_EXP;
    }
    sign | bits
}

unsafe fn int_to_f80(x: i64, mant: *mut u64, se: *mut u16) {
    // SAFETY: both pointers are writable, as the caller guarantees.
    unsafe {
        if x == 0 {
            *mant = 0;
            *se = 0;
            return;
        }
        let m: u64 = if x < 0 { 0u64.wrapping_sub(x as u64) } else { x as u64 };
        let lz = m.leading_zeros();
        *mant = m << lz;
        *se = (if x < 0 { 0x8000u32 } else { 0 } | (16383 + 63 - lz)) as u16;
    }
}

/// The integer an 80-bit value rounds to under rc (0 nearest, 1 down, 2 up, 3
/// toward zero), or 0 when it is no finite number or rounds past 64 bits.
unsafe fn f80_to_int(mant: u64, se: u32, rc: i32, out: *mut i64, inexact: *mut i32) -> i32 {
    let neg = (se >> 15) & 1 != 0;
    let e = (se & 0x7fff) as i32;
    // SAFETY: `out` and `inexact` are writable, as the caller guarantees.
    unsafe {
        *inexact = 0;
        if e == 0x7fff {
            return 0;
        }
        if mant == 0 {
            *out = 0;
            return 1;
        }
        let shift = 16383 + 63 - (if e != 0 { e } else { 1 });
        let mut ip: u64;
        let frac: u64;
        if shift < 0 {
            return 0;
        }
        if shift == 0 {
            ip = mant;
            frac = 0;
        } else if shift < 64 {
            ip = mant >> shift;
            frac = mant << (64 - shift);
        } else {
            ip = 0;
            frac = if shift == 64 { mant } else { 1 };
        }
        *inexact = (frac != 0) as i32;
        let mut up = false;
        if frac != 0 {
            match rc {
                0 => up = frac > (1u64 << 63) || (frac == (1u64 << 63) && (ip & 1) != 0),
                1 => up = neg,
                2 => up = !neg,
                _ => {}
            }
        }
        if up {
            ip = ip.wrapping_add(1);
            if ip == 0 {
                return 0;
            }
        }
        if neg {
            if ip > (1u64 << 63) {
                return 0;
            }
            *out = 0u64.wrapping_sub(ip) as i64;
        } else {
            if ip > i64::MAX as u64 {
                return 0;
            }
            *out = ip as i64;
        }
    }
    1
}

/// FXAM's class bits for an image: C0 NaN, C2 normal, C2|C0 inf, C3 zero, C3|C2 denormal.
fn f80_class(mant: u64, se: u32) -> u32 {
    let e = se & 0x7fff;
    if e == 0 {
        return if mant != 0 { X87_C3 | X87_C2 } else { X87_C3 };
    }
    if (mant >> 63) == 0 {
        return 0;
    }
    if e == 0x7fff {
        return if (mant << 1) != 0 { X87_C0 } else { X87_C2 | X87_C0 };
    }
    X87_C2
}

// ---- the register stack ----

#[inline(always)]
unsafe fn phys(cpu: *const Cpu, i: i32) -> i32 {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    (unsafe { (*cpu).ftop } as i32 + i) & 7
}

#[inline(always)]
unsafe fn st(cpu: *const Cpu, i: i32) -> f64 {
    // SAFETY: `cpu` is valid and `phys` is in 0..8.
    unsafe { (*cpu).fpr[phys(cpu, i) as usize] }
}

#[inline(always)]
unsafe fn set_st(cpu: *mut Cpu, i: i32, v: f64) {
    // SAFETY: `cpu` is valid and `p` is in 0..8.
    unsafe {
        let p = phys(cpu, i);
        (*cpu).fpr[p as usize] = v;
        (*cpu).fpr_x_ok &= !(1u32 << p) as u8;
        (*cpu).ftw |= (1u32 << p) as u8;
    }
}

#[inline(always)]
unsafe fn image_ok(cpu: *const Cpu, p: i32) -> bool {
    // SAFETY: `cpu` is valid and `p` is in 0..8.
    unsafe {
        (((*cpu).fpr_x_ok >> p) & 1) != 0
            && dbits((*cpu).fpr[p as usize])
                == f80_to_dbits((*cpu).fpr_xm[p as usize], (*cpu).fpr_xe[p as usize] as u32)
    }
}

#[inline(always)]
unsafe fn set_phys_image(cpu: *mut Cpu, p: i32, mant: u64, se: u16) {
    // SAFETY: `cpu` is valid and `p` is in 0..8.
    unsafe {
        (*cpu).fpr[p as usize] = bitsd(f80_to_dbits(mant, se as u32));
        (*cpu).fpr_xm[p as usize] = mant;
        (*cpu).fpr_xe[p as usize] = se;
        (*cpu).fpr_x_ok |= (1u32 << p) as u8;
    }
}

#[inline(always)]
unsafe fn push_slot(cpu: *mut Cpu) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        (*cpu).ftop = ((*cpu).ftop.wrapping_sub(1)) & 7;
        (*cpu).ftw |= (1u32 << (*cpu).ftop) as u8;
        (*cpu).fpr_x_ok &= !(1u32 << (*cpu).ftop) as u8;
    }
}

#[inline(always)]
unsafe fn push_d(cpu: *mut Cpu, v: f64) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        push_slot(cpu);
        (*cpu).fpr[(*cpu).ftop as usize] = v;
    }
}

#[inline(always)]
unsafe fn push_image(cpu: *mut Cpu, mant: u64, se: u16) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        push_slot(cpu);
        set_phys_image(cpu, (*cpu).ftop as i32, mant, se);
    }
}

#[inline(always)]
unsafe fn push_i(cpu: *mut Cpu, x: i64) {
    let mut mant: u64 = 0;
    let mut se: u16 = 0;
    // SAFETY: the locals are writable; `cpu` is a valid CPU.
    unsafe {
        int_to_f80(x, &mut mant, &mut se);
        push_image(cpu, mant, se);
    }
}

#[inline(always)]
unsafe fn pop(cpu: *mut Cpu) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        (*cpu).ftw &= !(1u32 << (*cpu).ftop) as u8;
        (*cpu).ftop = ((*cpu).ftop + 1) & 7;
    }
}

unsafe fn copy_st(cpu: *mut Cpu, dst: i32, src: i32) {
    // SAFETY: `cpu` is valid and both indices are in 0..8.
    unsafe {
        let d = phys(cpu, dst);
        let s = phys(cpu, src);
        if d == s {
            return;
        }
        (*cpu).fpr[d as usize] = (*cpu).fpr[s as usize];
        (*cpu).fpr_xm[d as usize] = (*cpu).fpr_xm[s as usize];
        (*cpu).fpr_xe[d as usize] = (*cpu).fpr_xe[s as usize];
        (*cpu).fpr_x_ok = (((*cpu).fpr_x_ok as u32 & !(1u32 << d)) | ((((*cpu).fpr_x_ok >> s) as u32 & 1) << d)) as u8;
        (*cpu).ftw |= (1u32 << d) as u8;
    }
}

unsafe fn exchange(cpu: *mut Cpu, i: i32) {
    // SAFETY: `cpu` is valid and both indices are in 0..8.
    unsafe {
        let a = phys(cpu, 0);
        let b = phys(cpu, i);
        if a == b {
            return;
        }
        (*cpu).fpr.swap(a as usize, b as usize);
        (*cpu).fpr_xm.swap(a as usize, b as usize);
        (*cpu).fpr_xe.swap(a as usize, b as usize);
        let oa = ((*cpu).fpr_x_ok >> a) as u32 & 1;
        let ob = ((*cpu).fpr_x_ok >> b) as u32 & 1;
        (*cpu).fpr_x_ok = (((*cpu).fpr_x_ok as u32 & !((1u32 << a) | (1u32 << b))) | (ob << a) | (oa << b)) as u8;
        (*cpu).ftw |= ((1u32 << a) | (1u32 << b)) as u8;
    }
}

/// Port of C `ocerz_x87_fsw`.
///
/// # Safety
///
/// `cpu` points to a valid CPU.
pub unsafe fn x87_fsw(cpu: *const Cpu) -> u16 {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe { (((*cpu).fsw as u32 & !(7u32 << 11)) | (((*cpu).ftop as u32 & 7) << 11)) as u16 }
}

#[inline(always)]
unsafe fn set_cc(cpu: *mut Cpu, cc: u32) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe { (*cpu).fsw = (((*cpu).fsw as u32 & !X87_CC) | cc) as u16 };
}

/// Port of C `ocerz_x87_push`.
///
/// # Safety
///
/// `cpu` points to a valid CPU.
pub unsafe fn x87_push(cpu: *mut Cpu, v: f64) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe { push_d(cpu, v) }
}

/// Port of C `ocerz_x87_reset`.
///
/// # Safety
///
/// `cpu` points to a valid CPU.
pub unsafe fn x87_reset(cpu: *mut Cpu) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        (*cpu).fcw = 0x037f;
        (*cpu).fsw = 0;
        (*cpu).ftw = 0;
        (*cpu).ftop = 0;
    }
}

/// Port of C `ocerz_x87_to_f80`: an 80-bit register image of physical register `p`.
///
/// # Safety
///
/// `cpu` points to a valid CPU and `out` to ten writable bytes.
pub unsafe fn x87_to_f80(cpu: *const Cpu, p: i32, out: *mut [u8; 10]) {
    let mant: u64;
    let se: u32;
    // SAFETY: `cpu` is valid, `p` is in 0..8 and `out` is writable, as the caller guarantees.
    unsafe {
        if image_ok(cpu, p) {
            mant = (*cpu).fpr_xm[p as usize];
            se = (*cpu).fpr_xe[p as usize] as u32;
        } else {
            let u = dbits((*cpu).fpr[p as usize]);
            let sign = ((u >> 63) as u32) << 15;
            let e = ((u >> 52) & 0x7ff) as u32;
            let f = u & DBL_FRAC;
            if e == 0x7ff {
                mant = (1u64 << 63) | (f << 11);
                se = sign | 0x7fff;
            } else if e == 0 {
                if f == 0 {
                    mant = 0;
                    se = sign;
                } else {
                    let lz = f.leading_zeros();
                    mant = f << lz;
                    se = sign | (15372 - lz);
                }
            } else {
                mant = (1u64 << 63) | (f << 11);
                se = sign | (e - 1023 + 16383);
            }
        }
        let ob = out as *mut u8;
        core::ptr::copy_nonoverlapping(mant.to_ne_bytes().as_ptr(), ob, 8);
        *ob.add(8) = se as u8;
        *ob.add(9) = (se >> 8) as u8;
    }
}

/// Port of C `ocerz_x87_from_f80`: loads an 80-bit image into physical register `p`.
///
/// # Safety
///
/// `cpu` points to a valid CPU and `in_` to ten readable bytes.
pub unsafe fn x87_from_f80(cpu: *mut Cpu, p: i32, in_: *const [u8; 10]) {
    // SAFETY: `in_` is readable and `cpu` valid, as the caller guarantees.
    unsafe {
        let b = *in_;
        let mant = u64::from_ne_bytes(b[..8].try_into().unwrap());
        set_phys_image(cpu, p, mant, (b[8] as u32 | ((b[9] as u32) << 8)) as u16);
    }
}

/// Port of C `ocerz_x87_f80_dbits`.
pub fn x87_f80_dbits(mant: u64, se: u32) -> u64 {
    f80_to_dbits(mant, se)
}

// ---- memory operands ----

unsafe fn load_real(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> f64 {
    // SAFETY: all pointers are valid, as the caller guarantees.
    unsafe {
        let ea = ocerz_ea(cpu, insn, op);
        if (*op).size == 4 {
            let bits = ocerz_ld(ea, 4) as u32;
            if (bits & 0x7f800000) == 0x7f800000 && (bits & 0x007fffff) != 0 && (bits & 0x00400000) == 0 {
                (*cpu).fsw |= X87_IE as u16;
            }
            let f = f32::from_bits(bits);
            let d = f as f64;
            return if d.is_nan() { quieted(d) } else { d };
        }
        let mut bits = ocerz_ld(ea, 8);
        if is_nan_bits(bits) && (bits & DBL_QUIET) == 0 {
            (*cpu).fsw |= X87_IE as u16;
            bits |= DBL_QUIET;
        }
        bitsd(bits)
    }
}

unsafe fn load_int(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> i64 {
    // SAFETY: all pointers are valid, as the caller guarantees.
    unsafe {
        let size = (*op).size as i32;
        crate::flags::sext(ocerz_ld(ocerz_ea(cpu, insn, op), size), size)
    }
}

unsafe fn store_real(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) {
    // SAFETY: all pointers are valid, as the caller guarantees.
    unsafe {
        let ea = ocerz_ea(cpu, insn, op);
        let p = phys(cpu, 0);
        let mut v = (*cpu).fpr[p as usize];
        if (*op).size == 10 {
            let mut buf = [0u8; 10];
            x87_to_f80(cpu, p, &mut buf);
            core::ptr::copy_nonoverlapping(buf.as_ptr(), ocerz_g2h(ea) as *mut u8, 10);
            return;
        }
        if is_snan(v) {
            (*cpu).fsw |= X87_IE as u16;
            v = quieted(v);
        }
        if (*op).size == 8 {
            ocerz_st(ea, 8, dbits(v));
            return;
        }
        let e = env_enter(cpu);
        let f = vol32(vol(v) as f32);
        env_leave(cpu, e, X87_FLAGS);
        ocerz_st(ea, 4, f.to_bits() as u64);
    }
}

unsafe fn round_rc(cpu: *mut Cpu, v: f64) -> f64 {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        let e = env_enter(cpu);
        let r = vol(nearbyint(vol(v)));
        env_leave(cpu, e, 0);
        r
    }
}

/// ST(0) as an integer under rc, from its image when it has one; 0 for no finite number.
unsafe fn st0_to_int(cpu: *mut Cpu, rc: i32, out: *mut i64, inexact: *mut i32) -> i32 {
    // SAFETY: all pointers are valid, as the caller guarantees.
    unsafe {
        let p = phys(cpu, 0);
        if image_ok(cpu, p) {
            return f80_to_int(
                (*cpu).fpr_xm[p as usize],
                (*cpu).fpr_xe[p as usize] as u32,
                rc,
                out,
                inexact,
            );
        }
        let v = (*cpu).fpr[p as usize];
        *inexact = 0;
        if v.is_nan() || v.is_infinite() {
            return 0;
        }
        let r = if rc == 3 { v.trunc() } else { round_rc(cpu, v) };
        if !(r >= -9223372036854775808.0 && r < 9223372036854775808.0) {
            return 0;
        }
        *inexact = (r != v) as i32;
        *out = r as i64;
        1
    }
}

unsafe fn store_int(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, truncate: i32) {
    // SAFETY: all pointers are valid, as the caller guarantees.
    unsafe {
        let size = (*op).size as i32;
        let ea = ocerz_ea(cpu, insn, op);
        let mut x: i64 = 0;
        let mut inexact: i32 = 0;
        let rc = if truncate != 0 {
            3
        } else {
            ((*cpu).fcw >> 10) as i32 & 3
        };
        let mut ok = st0_to_int(cpu, rc, &mut x, &mut inexact) != 0;
        if ok && size < 8 {
            let lim = 1i64 << (size * 8 - 1);
            ok = x >= -lim && x < lim;
        }
        // C1 says whether an inexact store rounded away from zero
        (*cpu).fsw &= !X87_C1 as u16;
        if !ok {
            x = (1u64 << (size * 8 - 1)) as i64;
            (*cpu).fsw |= X87_IE as u16;
        } else if inexact != 0 {
            (*cpu).fsw |= X87_PE as u16;
            let mut t: i64 = 0;
            let mut ti: i32 = 0;
            if truncate == 0 && st0_to_int(cpu, 3, &mut t, &mut ti) != 0 && t != x {
                (*cpu).fsw |= X87_C1 as u16;
            }
        }
        ocerz_st(ea, size, x as u64);
    }
}

// ---- packed BCD ----

unsafe fn fbld(cpu: *mut Cpu, ea: u64) {
    let mut b = [0u8; 10];
    // SAFETY: the guest address maps ten readable bytes, as the C did; `cpu` is valid.
    unsafe {
        core::ptr::copy_nonoverlapping(ocerz_g2h(ea) as *const u8, b.as_mut_ptr(), 10);
        let mut x: i64 = 0;
        for i in (0..=8).rev() {
            x = x
                .wrapping_mul(100)
                .wrapping_add(((b[i] >> 4) as i64) * 10)
                .wrapping_add((b[i] & 15) as i64);
        }
        if b[9] & 0x80 != 0 {
            if x == 0 {
                push_image(cpu, 0, 0x8000);
            } else {
                push_i(cpu, x.wrapping_neg());
            }
        } else {
            push_i(cpu, x);
        }
    }
}

unsafe fn fbstp(cpu: *mut Cpu, ea: u64) {
    let mut x: i64 = 0;
    let mut inexact: i32 = 0;
    // SAFETY: `cpu` is valid and the guest address maps ten writable bytes, as the C did.
    unsafe {
        let neg = st(cpu, 0).is_sign_negative();
        let mut ok = st0_to_int(cpu, ((*cpu).fcw >> 10) as i32 & 3, &mut x, &mut inexact) != 0;
        let mut b = [0u8; 10];
        if ok && (x >= 1000000000000000000 || x <= -1000000000000000000) {
            ok = false;
        }
        if !ok {
            const INDEFINITE: [u8; 10] = [0, 0, 0, 0, 0, 0, 0, 0xc0, 0xff, 0xff];
            b = INDEFINITE;
            (*cpu).fsw |= X87_IE as u16;
        } else {
            if inexact != 0 {
                (*cpu).fsw |= X87_PE as u16;
            }
            let mut m: u64 = if x < 0 { x.wrapping_neg() as u64 } else { x as u64 };
            for item in b.iter_mut().take(9) {
                let lo = (m % 10) as u32;
                m /= 10;
                let hi = (m % 10) as u32;
                m /= 10;
                *item = ((hi << 4) | lo) as u8;
            }
            b[9] = if x < 0 || (x == 0 && neg) { 0x80 } else { 0 };
        }
        core::ptr::copy_nonoverlapping(b.as_ptr(), ocerz_g2h(ea) as *mut u8, 10);
        pop(cpu);
    }
}

// ---- arithmetic ----

const X87_ADD: i32 = 0;
const X87_SUB: i32 = 1;
const X87_MUL: i32 = 2;
const X87_DIV: i32 = 3;

unsafe fn binop(cpu: *mut Cpu, kind: i32, a: f64, b: f64) -> f64 {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        let e = env_enter(cpu);
        // Each arm reads its own operands: LLVM treats float arithmetic as free of side effects and would otherwise
        // compute every arm and select one, leaving the others' exceptions in FPSR.
        let r = match kind {
            X87_ADD => vol(a) + vol(b),
            X87_SUB => vol(a) - vol(b),
            X87_MUL => vol(a) * vol(b),
            _ => vol(a) / vol(b),
        };
        let r = vol(r);
        let out = pc_round(cpu, r);
        env_leave(cpu, e, X87_FLAGS);
        if out.is_nan() { nan2(a, b) } else { out }
    }
}

unsafe fn arith(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    let mut rev = false;
    let mut popit = false;
    let mut intform = false;
    let kind: i32;
    // SAFETY: all pointers are valid, as the caller guarantees.
    unsafe {
        match (*insn).op as u32 {
            OP_FADD => kind = X87_ADD,
            OP_FADDP => {
                kind = X87_ADD;
                popit = true;
            }
            OP_FIADD => {
                kind = X87_ADD;
                intform = true;
            }
            OP_FSUB => kind = X87_SUB,
            OP_FSUBP => {
                kind = X87_SUB;
                popit = true;
            }
            OP_FISUB => {
                kind = X87_SUB;
                intform = true;
            }
            OP_FSUBR => {
                kind = X87_SUB;
                rev = true;
            }
            OP_FSUBRP => {
                kind = X87_SUB;
                rev = true;
                popit = true;
            }
            OP_FISUBR => {
                kind = X87_SUB;
                rev = true;
                intform = true;
            }
            OP_FMUL => kind = X87_MUL,
            OP_FMULP => {
                kind = X87_MUL;
                popit = true;
            }
            OP_FIMUL => {
                kind = X87_MUL;
                intform = true;
            }
            OP_FDIV => kind = X87_DIV,
            OP_FDIVP => {
                kind = X87_DIV;
                popit = true;
            }
            OP_FIDIV => {
                kind = X87_DIV;
                intform = true;
            }
            OP_FDIVR => {
                kind = X87_DIV;
                rev = true;
            }
            OP_FDIVRP => {
                kind = X87_DIV;
                rev = true;
                popit = true;
            }
            OP_FIDIVR => {
                kind = X87_DIV;
                rev = true;
                intform = true;
            }
            _ => return crate::types::EUNSUP,
        }

        let mut dst = 0;
        let a: f64;
        let b: f64;
        let ops = (*insn).ops.as_ptr();
        if (*insn).nops >= 1 && (*ops).kind != OPK_ST as u8 {
            a = st(cpu, 0);
            b = if intform {
                load_int(cpu, insn, ops) as f64
            } else {
                load_real(cpu, insn, ops)
            };
        } else if (*insn).nops >= 2 {
            dst = (*ops).reg as i32;
            a = st(cpu, dst);
            b = st(cpu, (*ops.add(1)).reg as i32);
        } else {
            // No operands: the old faddp-style shorthand for ST(1) op ST(0).
            dst = if popit { 1 } else { 0 };
            a = st(cpu, dst);
            b = st(cpu, if popit { 0 } else { 1 });
        }
        let r = if rev {
            binop(cpu, kind, b, a)
        } else {
            binop(cpu, kind, a, b)
        };
        set_st(cpu, dst, r);
        if popit {
            pop(cpu);
        }
    }
    STEP_OK_I
}

const STEP_OK_I: i32 = crate::interp::STEP_OK as i32;

// ---- compares ----

unsafe fn fcom(cpu: *mut Cpu, a: f64, b: f64, quiet: bool) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        if a.is_nan() || b.is_nan() {
            set_cc(cpu, X87_C0 | X87_C2 | X87_C3);
            if !quiet || is_snan(a) || is_snan(b) {
                (*cpu).fsw |= X87_IE as u16;
            }
        } else if a < b {
            set_cc(cpu, X87_C0);
        } else if a == b {
            set_cc(cpu, X87_C3);
        } else {
            set_cc(cpu, 0);
        }
    }
}

unsafe fn fcomi(cpu: *mut Cpu, a: f64, b: f64, quiet: bool) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        (*cpu).rflags &= !(OF | AF | SF | ZF | PF | CF);
        (*cpu).fsw &= !X87_C1 as u16;
        if a.is_nan() || b.is_nan() {
            (*cpu).rflags |= ZF | PF | CF;
            if !quiet || is_snan(a) || is_snan(b) {
                (*cpu).fsw |= X87_IE as u16;
            }
        } else if a < b {
            (*cpu).rflags |= CF;
        } else if a == b {
            (*cpu).rflags |= ZF;
        }
    }
}

/// The ST(i) a one-operand compare names, or ST(1) when it names none.
unsafe fn st_operand(insn: *const X86Insn) -> i32 {
    // SAFETY: `insn` is a valid instruction, as the caller guarantees.
    unsafe {
        if (*insn).nops >= 2 {
            return (*insn).ops[1].reg as i32;
        }
        if (*insn).nops == 1 && (*insn).ops[0].kind == OPK_ST as u8 {
            return (*insn).ops[0].reg as i32;
        }
    }
    1
}

unsafe fn compare(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: all pointers are valid, as the caller guarantees.
    unsafe {
        let op = (*insn).op as u32;
        let a = st(cpu, 0);
        let mem = (*insn).nops >= 1 && (*insn).ops[0].kind != OPK_ST as u8;
        let ops = (*insn).ops.as_ptr();

        match op {
            OP_FCOM | OP_FCOMP | OP_FUCOM | OP_FUCOMP => {
                let b = if mem {
                    load_real(cpu, insn, ops)
                } else {
                    st(cpu, st_operand(insn))
                };
                fcom(cpu, a, b, op == OP_FUCOM || op == OP_FUCOMP);
                if op == OP_FCOMP || op == OP_FUCOMP {
                    pop(cpu);
                }
                STEP_OK_I
            }
            OP_FICOM | OP_FICOMP => {
                fcom(cpu, a, load_int(cpu, insn, ops) as f64, false);
                if op == OP_FICOMP {
                    pop(cpu);
                }
                STEP_OK_I
            }
            OP_FCOMPP | OP_FUCOMPP => {
                fcom(cpu, a, st(cpu, 1), op == OP_FUCOMPP);
                pop(cpu);
                pop(cpu);
                STEP_OK_I
            }
            OP_FTST => {
                fcom(cpu, a, 0.0, false);
                STEP_OK_I
            }
            OP_FCOMI | OP_FCOMIP | OP_FUCOMI | OP_FUCOMIP => {
                fcomi(cpu, a, st(cpu, st_operand(insn)), op == OP_FUCOMI || op == OP_FUCOMIP);
                if op == OP_FCOMIP || op == OP_FUCOMIP {
                    pop(cpu);
                }
                STEP_OK_I
            }
            _ => crate::types::EUNSUP,
        }
    }
}

unsafe fn fxam(cpu: *mut Cpu) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        let p = phys(cpu, 0);
        let v = (*cpu).fpr[p as usize];
        let mut cc: u32 = if v.is_sign_negative() { X87_C1 } else { 0 };
        if ((*cpu).ftw >> p) & 1 == 0 {
            cc |= X87_C3 | X87_C0;
        } else if image_ok(cpu, p) {
            cc |= f80_class((*cpu).fpr_xm[p as usize], (*cpu).fpr_xe[p as usize] as u32);
        } else if v.is_nan() {
            cc |= X87_C0;
        } else if v.is_infinite() {
            cc |= X87_C2 | X87_C0;
        } else if v == 0.0 {
            cc |= X87_C3;
        } else {
            cc |= X87_C2;
        }
        set_cc(cpu, cc);
    }
}

// ---- the transcendental and partial-remainder group ----

unsafe fn out_of_range(cpu: *mut Cpu, v: f64) -> bool {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        if v.is_finite() && v.abs() >= 9223372036854775808.0 {
            (*cpu).fsw = (((*cpu).fsw as u32 & !X87_CC) | X87_C2) as u16;
            return true;
        }
        (*cpu).fsw &= !(X87_C2 | X87_C1) as u16;
    }
    false
}

unsafe fn fprem(cpu: *mut Cpu, ieee: bool) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        let x = st(cpu, 0);
        let y = st(cpu, 1);
        let r: f64;
        let mut q: u32 = 0;
        if x.is_nan() || y.is_nan() {
            r = nan2(x, y);
            if is_snan(x) || is_snan(y) {
                (*cpu).fsw |= X87_IE as u16;
            }
        } else if x.is_infinite() || y == 0.0 {
            r = bitsd(X87_DEFAULT_NAN);
            (*cpu).fsw |= X87_IE as u16;
        } else if y.is_infinite() || x == 0.0 {
            r = x;
        } else if ilogb(x) - ilogb(y) >= 64 {
            // A partial step, as the hardware takes one: C2 says to go again.
            let r = fmod(x, ldexp(y, ilogb(x) - ilogb(y) - 32));
            set_st(cpu, 0, r);
            set_cc(cpu, X87_C2);
            return;
        } else {
            let mut quo: c_int = 0;
            let rn = remquo(x, y, &mut quo);
            let qn = if quo < 0 { quo.wrapping_neg() } else { quo } as u32;
            if ieee {
                r = rn;
                q = qn;
            } else {
                r = fmod(x, y);
                q = if r == rn { qn } else { qn.wrapping_sub(1) };
            }
        }
        set_st(cpu, 0, r);
        let mut cc: u32 = 0;
        if q & 4 != 0 {
            cc |= X87_C0;
        }
        if q & 2 != 0 {
            cc |= X87_C3;
        }
        if q & 1 != 0 {
            cc |= X87_C1;
        }
        set_cc(cpu, cc);
    }
}

unsafe fn fxtract(cpu: *mut Cpu) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        let v = st(cpu, 0);
        let ex: f64;
        let sig: f64;
        if v.is_nan() {
            ex = quieted(v);
            sig = ex;
            if is_snan(v) {
                (*cpu).fsw |= X87_IE as u16;
            }
        } else if v.is_infinite() {
            ex = f64::INFINITY;
            sig = v;
        } else if v == 0.0 {
            ex = f64::NEG_INFINITY;
            sig = v;
            (*cpu).fsw |= X87_ZE as u16;
        } else {
            let e = ilogb(v);
            ex = e as f64;
            sig = scalbn(v, -e);
        }
        set_st(cpu, 0, ex);
        push_d(cpu, sig);
    }
}

unsafe fn fscale(cpu: *mut Cpu) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        let x = st(cpu, 0);
        let n = st(cpu, 1);
        let mut r: f64;
        if x.is_nan() || n.is_nan() {
            r = nan2(x, n);
        } else if n.is_infinite() {
            if (n > 0.0 && x == 0.0) || (n < 0.0 && x.is_infinite()) {
                r = bitsd(X87_DEFAULT_NAN);
                (*cpu).fsw |= X87_IE as u16;
            } else {
                r = if n > 0.0 {
                    x * f64::INFINITY
                } else if x.is_infinite() {
                    x
                } else {
                    0.0f64.copysign(x)
                };
                if x == 0.0 {
                    r = x;
                }
            }
        } else {
            let mut t = n.trunc();
            if t > 100000.0 {
                t = 100000.0;
            }
            if t < -100000.0 {
                t = -100000.0;
            }
            let e = env_enter(cpu);
            let vr = vol(ldexp(x, t as i32));
            env_leave(cpu, e, X87_OE | X87_UE | X87_PE);
            r = vr;
        }
        set_st(cpu, 0, r);
    }
}

unsafe fn transcendental(cpu: *mut Cpu, op: i32) -> i32 {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        let x = st(cpu, 0);
        match op as u32 {
            OP_F2XM1 => {
                let e = env_enter(cpu);
                let r = vol(expm1(vol(x) * 0.69314718055994530942));
                env_leave(cpu, e, X87_UE | X87_PE);
                set_st(cpu, 0, if r.is_nan() { nan1(x) } else { r });
                STEP_OK_I
            }
            OP_FYL2X | OP_FYL2XP1 => {
                let y = st(cpu, 1);
                let e = env_enter(cpu);
                let l = if op as u32 == OP_FYL2X {
                    log2(vol(x))
                } else {
                    log1p(vol(x)) * 1.44269504088896340736
                };
                let vr = vol(vol(y) * l);
                env_leave(cpu, e, X87_IE | X87_ZE | X87_OE | X87_UE | X87_PE);
                let r = vr;
                pop(cpu);
                set_st(cpu, 0, if r.is_nan() { nan2(x, y) } else { r });
                STEP_OK_I
            }
            OP_FPATAN => {
                let y = st(cpu, 1);
                let e = env_enter(cpu);
                let r = vol(atan2(y, x));
                env_leave(cpu, e, X87_UE | X87_PE);
                pop(cpu);
                set_st(cpu, 0, if r.is_nan() { nan2(x, y) } else { r });
                STEP_OK_I
            }
            OP_FSIN | OP_FCOS | OP_FPTAN | OP_FSINCOS => {
                let op = op as u32;
                if out_of_range(cpu, x) {
                    return STEP_OK_I;
                }
                if x.is_infinite() {
                    (*cpu).fsw |= X87_IE as u16;
                }
                let e = env_enter(cpu);
                let mut s = 0.0;
                let mut c = 0.0;
                if op == OP_FSIN || op == OP_FSINCOS {
                    s = vol(sin(x));
                }
                if op == OP_FCOS || op == OP_FSINCOS {
                    c = vol(cos(x));
                }
                if op == OP_FPTAN {
                    s = vol(tan(x));
                }
                env_leave(cpu, e, X87_UE | X87_PE);
                if op == OP_FCOS {
                    set_st(cpu, 0, if c.is_nan() { nan1(x) } else { c });
                } else {
                    set_st(cpu, 0, if s.is_nan() { nan1(x) } else { s });
                    if op == OP_FPTAN {
                        push_d(cpu, 1.0);
                    } else if op == OP_FSINCOS {
                        push_d(cpu, if c.is_nan() { nan1(x) } else { c });
                    }
                }
                STEP_OK_I
            }
            _ => crate::types::EUNSUP,
        }
    }
}

// ---- environment images ----

unsafe fn tag_of(cpu: *const Cpu, p: i32) -> u32 {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        if ((*cpu).ftw >> p) & 1 == 0 {
            return 3;
        }
        if image_ok(cpu, p) {
            let c = f80_class((*cpu).fpr_xm[p as usize], (*cpu).fpr_xe[p as usize] as u32);
            return if c == X87_C3 {
                1
            } else if c == X87_C2 {
                0
            } else {
                2
            };
        }
        let v = (*cpu).fpr[p as usize];
        if v == 0.0 {
            return 1;
        }
        if !v.is_finite() {
            return 2;
        }
    }
    0
}

unsafe fn full_tags(cpu: *const Cpu) -> u16 {
    let mut t: u16 = 0;
    for p in 0..8 {
        // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
        t |= (unsafe { tag_of(cpu, p) } << (2 * p)) as u16;
    }
    t
}

unsafe fn store_env(cpu: *mut Cpu, ea: u64, image16: bool) {
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        if image16 {
            ocerz_st(ea, 2, (*cpu).fcw as u64);
            ocerz_st(ea + 2, 2, x87_fsw(cpu) as u64);
            ocerz_st(ea + 4, 2, full_tags(cpu) as u64);
            let mut i = 6;
            while i < 14 {
                ocerz_st(ea + i, 2, 0);
                i += 2;
            }
            return;
        }
        ocerz_st(ea, 4, (*cpu).fcw as u64);
        ocerz_st(ea + 4, 4, x87_fsw(cpu) as u64);
        ocerz_st(ea + 8, 4, full_tags(cpu) as u64);
        ocerz_st(ea + 12, 4, 0);
        ocerz_st(ea + 16, 4, 0);
        ocerz_st(ea + 20, 4, 0);
        ocerz_st(ea + 24, 4, 0);
    }
}

unsafe fn load_env(cpu: *mut Cpu, ea: u64, image16: bool) {
    let step: u64 = if image16 { 2 } else { 4 };
    // SAFETY: `cpu` is a valid CPU, as the caller guarantees.
    unsafe {
        (*cpu).fcw = (ocerz_ld(ea, 2) | 0x40) as u16;
        let sw = ocerz_ld(ea + step, 2) as u16;
        let tw = ocerz_ld(ea + 2 * step, 2) as u16;
        (*cpu).fsw = sw;
        (*cpu).ftop = ((sw >> 11) & 7) as u8;
        let mut abridged: u8 = 0;
        for p in 0..8 {
            if ((tw >> (2 * p)) & 3) != 3 {
                abridged |= (1u32 << p) as u8;
            }
        }
        (*cpu).ftw = abridged;
    }
}

/// Port of C `ocerz_x87_fxsave`.
///
/// # Safety
///
/// `cpu` points to a valid CPU and `ea` maps a writable FXSAVE image.
pub unsafe fn x87_fxsave(cpu: *const Cpu, ea: u64) {
    // SAFETY: `cpu` is valid and the guest address maps the image, as the caller guarantees.
    unsafe {
        ocerz_st(ea, 2, (*cpu).fcw as u64);
        ocerz_st(ea + 2, 2, x87_fsw(cpu) as u64);
        ocerz_st(ea + 4, 1, (*cpu).ftw as u64);
        ocerz_st(ea + 5, 1, 0);
        ocerz_st(ea + 6, 2, 0);
        ocerz_st(ea + 8, 8, 0);
        ocerz_st(ea + 16, 8, 0);
        for i in 0..8 {
            let mut buf = [0u8; 16];
            x87_to_f80(cpu, phys(cpu, i), buf.as_mut_ptr() as *mut [u8; 10]);
            core::ptr::copy_nonoverlapping(buf.as_ptr(), ocerz_g2h(ea + 32 + i as u64 * 16) as *mut u8, 16);
        }
    }
}

/// Port of C `ocerz_x87_fxrstor`.
///
/// # Safety
///
/// `cpu` points to a valid CPU and `ea` maps a readable FXSAVE image.
pub unsafe fn x87_fxrstor(cpu: *mut Cpu, ea: u64) {
    // SAFETY: `cpu` is valid and the guest address maps the image, as the caller guarantees.
    unsafe {
        (*cpu).fcw = (ocerz_ld(ea, 2) | 0x40) as u16;
        (*cpu).fsw = ocerz_ld(ea + 2, 2) as u16;
        (*cpu).ftop = (((*cpu).fsw >> 11) & 7) as u8;
        (*cpu).ftw = ocerz_ld(ea + 4, 1) as u8;
        for i in 0..8 {
            let mut buf = [0u8; 10];
            core::ptr::copy_nonoverlapping(ocerz_g2h(ea + 32 + i as u64 * 16) as *const u8, buf.as_mut_ptr(), 10);
            x87_from_f80(cpu, phys(cpu, i), &buf);
        }
    }
}

unsafe fn fnsave(cpu: *mut Cpu, ea: u64, image16: bool) {
    // SAFETY: `cpu` is valid and the guest address maps the image, as the caller guarantees.
    unsafe {
        store_env(cpu, ea, image16);
        let regs = ea + if image16 { 14 } else { 28 };
        for i in 0..8 {
            let mut buf = [0u8; 10];
            x87_to_f80(cpu, phys(cpu, i), &mut buf);
            core::ptr::copy_nonoverlapping(buf.as_ptr(), ocerz_g2h(regs + i as u64 * 10) as *mut u8, 10);
        }
        x87_reset(cpu);
    }
}

unsafe fn frstor(cpu: *mut Cpu, ea: u64, image16: bool) {
    // SAFETY: `cpu` is valid and the guest address maps the image, as the caller guarantees.
    unsafe {
        load_env(cpu, ea, image16);
        let regs = ea + if image16 { 14 } else { 28 };
        for i in 0..8 {
            let mut buf = [0u8; 10];
            core::ptr::copy_nonoverlapping(ocerz_g2h(regs + i as u64 * 10) as *const u8, buf.as_mut_ptr(), 10);
            x87_from_f80(cpu, phys(cpu, i), &buf);
        }
    }
}

// ---- dispatch ----

/// Port of C `ocerz_x87_exec`.
///
/// # Safety
///
/// `cpu` and `insn` point to a valid CPU and decoded instruction.
pub unsafe fn x87_exec(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: all pointers are valid, as the caller guarantees.
    unsafe {
        let op = (*insn).op as u32;
        let o: *const X86Operand = (*insn).ops.as_ptr();

        match op {
            OP_FLD => {
                if (*o).kind == OPK_ST as u8 {
                    let src = (*o).reg as i32;
                    push_slot(cpu);
                    copy_st(cpu, 0, src + 1);
                } else if (*o).size == 10 {
                    let mut buf = [0u8; 10];
                    core::ptr::copy_nonoverlapping(
                        ocerz_g2h(ocerz_ea(cpu, insn, o)) as *const u8,
                        buf.as_mut_ptr(),
                        10,
                    );
                    push_slot(cpu);
                    x87_from_f80(cpu, (*cpu).ftop as i32, &buf);
                } else {
                    let v = load_real(cpu, insn, o);
                    push_d(cpu, v);
                }
                STEP_OK_I
            }
            OP_FILD => {
                let v = load_int(cpu, insn, o);
                push_i(cpu, v);
                STEP_OK_I
            }
            OP_FST | OP_FSTP => {
                if (*o).kind == OPK_ST as u8 {
                    copy_st(cpu, (*o).reg as i32, 0);
                } else {
                    store_real(cpu, insn, o);
                }
                if op == OP_FSTP {
                    pop(cpu);
                }
                STEP_OK_I
            }
            OP_FIST => {
                store_int(cpu, insn, o, 0);
                STEP_OK_I
            }
            OP_FISTP => {
                store_int(cpu, insn, o, 0);
                pop(cpu);
                STEP_OK_I
            }
            OP_FISTTP => {
                store_int(cpu, insn, o, 1);
                pop(cpu);
                STEP_OK_I
            }
            OP_FBLD => {
                fbld(cpu, ocerz_ea(cpu, insn, o));
                STEP_OK_I
            }
            OP_FBSTP => {
                fbstp(cpu, ocerz_ea(cpu, insn, o));
                STEP_OK_I
            }

            OP_FLDCW => {
                (*cpu).fcw = (ocerz_ld(ocerz_ea(cpu, insn, o), 2) | 0x40) as u16;
                STEP_OK_I
            }
            OP_FNSTCW => {
                ocerz_st(ocerz_ea(cpu, insn, o), 2, (*cpu).fcw as u64);
                STEP_OK_I
            }
            OP_FNSTSW => {
                if (*insn).nops > 0 && (*o).kind == OPK_REG as u8 {
                    ocerz_write_gpr(cpu, (*o).reg as u32, 2, 0, x87_fsw(cpu) as u64);
                } else {
                    ocerz_st(ocerz_ea(cpu, insn, o), 2, x87_fsw(cpu) as u64);
                }
                STEP_OK_I
            }
            OP_FNSTENV => {
                store_env(cpu, ocerz_ea(cpu, insn, o), (*insn).opsize == 14);
                STEP_OK_I
            }
            OP_FLDENV => {
                load_env(cpu, ocerz_ea(cpu, insn, o), (*insn).opsize == 14);
                STEP_OK_I
            }
            OP_FNSAVE => {
                fnsave(cpu, ocerz_ea(cpu, insn, o), (*insn).opsize == 94);
                STEP_OK_I
            }
            OP_FRSTOR => {
                frstor(cpu, ocerz_ea(cpu, insn, o), (*insn).opsize == 94);
                STEP_OK_I
            }

            OP_FXCH => {
                exchange(
                    cpu,
                    if (*insn).nops > 0 && (*o).kind == OPK_ST as u8 {
                        (*o).reg as i32
                    } else {
                        1
                    },
                );
                (*cpu).fsw &= !X87_C1 as u16;
                STEP_OK_I
            }
            OP_FCHS => {
                set_st(cpu, 0, bitsd(dbits(st(cpu, 0)) ^ DBL_SIGN));
                (*cpu).fsw &= !X87_C1 as u16;
                STEP_OK_I
            }
            OP_FABS => {
                set_st(cpu, 0, bitsd(dbits(st(cpu, 0)) & !DBL_SIGN));
                (*cpu).fsw &= !X87_C1 as u16;
                STEP_OK_I
            }
            OP_FSQRT => {
                let x = st(cpu, 0);
                let e = env_enter(cpu);
                let vx = vol(x);
                let r = pc_round(cpu, vol(vx.sqrt()));
                env_leave(cpu, e, X87_FLAGS);
                set_st(cpu, 0, if r.is_nan() { nan1(x) } else { r });
                STEP_OK_I
            }
            OP_FRNDINT => {
                let x = st(cpu, 0);
                let e = env_enter(cpu);
                let vx = vol(x);
                let r = vol(rint(vx));
                env_leave(cpu, e, X87_IE | X87_PE);
                set_st(cpu, 0, if r.is_nan() { nan1(x) } else { r });
                STEP_OK_I
            }

            OP_FLDZ => {
                push_i(cpu, 0);
                STEP_OK_I
            }
            OP_FLD1 => {
                push_i(cpu, 1);
                STEP_OK_I
            }
            OP_FLDPI => {
                push_image(cpu, 0xc90fdaa22168c235, 0x4000);
                STEP_OK_I
            }
            OP_FLDL2E => {
                push_image(cpu, 0xb8aa3b295c17f0bc, 0x3fff);
                STEP_OK_I
            }
            OP_FLDL2T => {
                push_image(cpu, 0xd49a784bcd1b8afe, 0x4000);
                STEP_OK_I
            }
            OP_FLDLG2 => {
                push_image(cpu, 0x9a209a84fbcff799, 0x3ffd);
                STEP_OK_I
            }
            OP_FLDLN2 => {
                push_image(cpu, 0xb17217f7d1cf79ac, 0x3ffe);
                STEP_OK_I
            }

            OP_F2XM1 | OP_FYL2X | OP_FYL2XP1 | OP_FPATAN | OP_FSIN | OP_FCOS | OP_FPTAN | OP_FSINCOS => {
                transcendental(cpu, op as i32)
            }
            OP_FPREM => {
                fprem(cpu, false);
                STEP_OK_I
            }
            OP_FPREM1 => {
                fprem(cpu, true);
                STEP_OK_I
            }
            OP_FSCALE => {
                fscale(cpu);
                STEP_OK_I
            }
            OP_FXTRACT => {
                fxtract(cpu);
                STEP_OK_I
            }
            OP_FXAM => {
                fxam(cpu);
                STEP_OK_I
            }

            OP_FCMOVCC => {
                if crate::flags::cc_eval(cpu, (*insn).cc as u32) != 0 {
                    copy_st(cpu, 0, st_operand(insn));
                }
                STEP_OK_I
            }

            OP_FNINIT => {
                x87_reset(cpu);
                STEP_OK_I
            }
            OP_FNCLEX => {
                (*cpu).fsw &= !0x80ffu16;
                STEP_OK_I
            }
            OP_FFREE => {
                (*cpu).ftw &= !(1u32 << phys(cpu, (*o).reg as i32)) as u8;
                STEP_OK_I
            }
            OP_FFREEP => {
                (*cpu).ftw &= !(1u32 << phys(cpu, (*o).reg as i32)) as u8;
                pop(cpu);
                STEP_OK_I
            }
            OP_FINCSTP => {
                (*cpu).ftop = ((*cpu).ftop + 1) & 7;
                (*cpu).fsw &= !X87_C1 as u16;
                STEP_OK_I
            }
            OP_FDECSTP => {
                (*cpu).ftop = ((*cpu).ftop.wrapping_sub(1)) & 7;
                (*cpu).fsw &= !X87_C1 as u16;
                STEP_OK_I
            }
            OP_FWAIT => STEP_OK_I,

            OP_FADD | OP_FADDP | OP_FIADD | OP_FSUB | OP_FSUBP | OP_FISUB | OP_FSUBR | OP_FSUBRP | OP_FISUBR
            | OP_FMUL | OP_FMULP | OP_FIMUL | OP_FDIV | OP_FDIVP | OP_FIDIV | OP_FDIVR | OP_FDIVRP | OP_FIDIVR => {
                arith(cpu, insn)
            }

            OP_FCOM | OP_FCOMP | OP_FCOMPP | OP_FUCOM | OP_FUCOMP | OP_FUCOMPP | OP_FICOM | OP_FICOMP | OP_FTST
            | OP_FCOMI | OP_FCOMIP | OP_FUCOMI | OP_FUCOMIP => compare(cpu, insn),

            _ => crate::types::EUNSUP,
        }
    }
}
