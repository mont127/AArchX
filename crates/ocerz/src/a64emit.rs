//! arm64 instruction emitter: one function per instruction, each appending a
//! word to the buffer.  No scheduling, no register allocation and no peepholes -
//! the callers in jit.c decide what to emit; this file only knows how to spell
//! it.
//!
//! The encoders that carry real logic are the ones where arm64's encoding is not
//! a straight field packing.  A logical immediate must be a rotated run of ones
//! replicated at some element size, so the encoder finds the smallest element
//! that replicates the value and checks that the run (or its complement) does
//! not wrap.  Such a value always changes bit a power-of-two number of times
//! going round the register, so any other count is refused before the search:
//! mov_imm64 offers every 64-bit address it builds to the encoder first, almost
//! none are logical immediates, and the search was a tenth of translation time.
//! The rest is field assembly, with the aliases spelled out where the
//! architecture defines them that way (CSETM is CSINV with XZR twice, ROR is
//! EXTR with rn == rm).
//!
//! Two range limits matter to callers rather than to this file: TBZ/TBNZ carry a
//! signed imm14, which is +-32 KB and far shorter than the imm19 of B.cond, so a
//! large block can put a stub out of a tbz's reach; and the scaled immediate
//! forms of LDR/STR cover only non-negative multiples of the access size, which
//! is why the unscaled LDUR/STUR forms (signed 9-bit) are here too.  LDAPUR and
//! STLUR are the FEAT_LRCPC2 acquire-load and release-store with that same
//! unscaled offset, and they are what the JIT's ordered accesses are built from;
//! LDAPURSB, LDAPURSH and LDAPURSW are the acquire-loads that sign-extend, so an
//! ordered movsx from memory is one instruction as a plain one is.
//!
//! mov_imm64 hands a value inside [a64_reloc_lo, a64_reloc_hi) to
//! a64_reloc_imm instead of spelling it.  jit.c sets the range to the guest
//! image a translation it keeps comes from, so every address in that image the
//! translation builds goes out in one fixed shape the translation cache can
//! relocate, whichever path built it.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize, Ordering,
};

/// C `A64_EQ`.
pub const A64_EQ: u32 = 0;

/// C `A64_NE`.
pub const A64_NE: u32 = 1;

/// C `A64_CS`.
pub const A64_CS: u32 = 2;

/// C `A64_CC`.
pub const A64_CC: u32 = 3;

/// C `A64_MI`.
pub const A64_MI: u32 = 4;

/// C `A64_PL`.
pub const A64_PL: u32 = 5;

/// C `A64_VS`.
pub const A64_VS: u32 = 6;

/// C `A64_VC`.
pub const A64_VC: u32 = 7;

/// C `A64_HI`.
pub const A64_HI: u32 = 8;

/// C `A64_LS`.
pub const A64_LS: u32 = 9;

/// C `A64_GE`.
pub const A64_GE: u32 = 10;

/// C `A64_LT`.
pub const A64_LT: u32 = 11;

/// C `A64_GT`.
pub const A64_GT: u32 = 12;

/// C `A64_LE`.
pub const A64_LE: u32 = 13;

/// C `A64_AL`.
pub const A64_AL: u32 = 14;

/// C `A64_NV`.
pub const A64_NV: u32 = 15;

/// C `A64_ZR`.
pub const A64_ZR: u64 = 31u64;

/// C `A64Buf` (a64emit.h:19).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct A64Buf {
    pub start: *mut u32,
    pub p: *mut u32,
    pub end: *mut u32,
    pub overflow: i32,
    pub sink: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(A64Buf, start) == 0);
    assert!(core::mem::offset_of!(A64Buf, p) == 8);
    assert!(core::mem::offset_of!(A64Buf, end) == 16);
    assert!(core::mem::offset_of!(A64Buf, overflow) == 24);
    assert!(core::mem::offset_of!(A64Buf, sink) == 28);
    assert!(core::mem::size_of::<A64Buf>() == 32);
    assert!(core::mem::align_of::<A64Buf>() == 8);
};

impl Default for A64Buf {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C function-like macro `A64_INV(cc)`: the inverse condition code.
#[inline(always)]
pub const fn a64_inv(cc: i32) -> i32 {
    cc ^ 1
}

/// C `uint64_t a64_reloc_lo`.
pub static A64_RELOC_LO: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t a64_reloc_hi`.
pub static A64_RELOC_HI: AtomicU64 = AtomicU64::new(0);

/// C `void (*)(A64Buf *, int, uint64_t) a64_reloc_imm` (a replaceable hook, set once at startup).
pub static A64_RELOC_IMM: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut A64Buf, i32, u64)>> =
    crate::util::RacyCell::new(None);

/// Port of C `a64_emit32` (src/a64emit.c:40).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_emit32(b: *mut A64Buf, w: u32) {
    // SAFETY: `b` points to a valid A64Buf; `p` stays below `end` when it is written.
    unsafe {
        if (*b).p >= (*b).end {
            (*b).overflow = 1;
            return;
        }
        *(*b).p = w;
        (*b).p = (*b).p.add(1);
    }
}

/// Port of C `a64_label` (src/a64emit.c:49).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_label(b: *mut A64Buf) -> *mut u32 {
    // SAFETY: `b` points to a valid A64Buf.
    unsafe {
        if (*b).p >= (*b).end {
            return core::ptr::addr_of_mut!((*b).sink);
        }
        (*b).p
    }
}

/// Port of C `a64_movz` (src/a64emit.c:57).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_movz(b: *mut A64Buf, rd: i32, imm: u16, hw: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xd2800000u32 | (((hw & 3) as u32) << 21) | ((imm as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_movk` (src/a64emit.c:62).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_movk(b: *mut A64Buf, rd: i32, imm: u16, hw: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xf2800000u32 | (((hw & 3) as u32) << 21) | ((imm as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_movn` (src/a64emit.c:67).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_movn(b: *mut A64Buf, rd: i32, imm: u16, hw: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x92800000u32 | (((hw & 3) as u32) << 21) | ((imm as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `low_mask` (src/a64emit.c:72).
fn low_mask(bits: u32) -> u64 {
    if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 }
}

/// Port of C `ror_element` (src/a64emit.c:77).
fn ror_element(v: u64, rot: u32, bits: u32) -> u64 {
    let mask = low_mask(bits);
    let rot = rot & (bits - 1);
    if rot == 0 {
        return v & mask;
    }
    ((v >> rot) | (v << (bits - rot))) & mask
}

/// Port of C `logical_imm_fields` (src/a64emit.c:86).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn logical_imm_fields(sf: i32, imm: u64, fields: *mut u32) -> i32 {
    let width: u32 = if sf != 0 { 64 } else { 32 };
    let width_mask = low_mask(width);
    let imm = imm & width_mask;
    if imm == 0 || imm == width_mask {
        return 0;
    }
    let rot1 = ((imm >> 1) | (imm << (width - 1))) & width_mask;
    let transitions = (imm ^ rot1).count_ones();
    if transitions & transitions.wrapping_sub(1) != 0 {
        return 0;
    }

    let mut esize = width;
    let mut e = 2u32;
    while e < width {
        let emask = low_mask(e);
        let element = imm & emask;
        let mut replicated = element;
        let mut shift = e;
        while shift < width {
            replicated |= replicated << shift;
            shift <<= 1;
        }
        if (replicated & width_mask) == imm {
            esize = e;
            break;
        }
        e <<= 1;
    }
    let emask = low_mask(esize);
    let element = imm & emask;
    let ones = element.count_ones();
    if ones == 0 || ones == esize {
        return 0;
    }
    let rot: u32;
    let v = element;
    let lowbit = v & (!v).wrapping_add(1);
    {
        let t = v.wrapping_add(lowbit) & emask;
        if t & t.wrapping_sub(1) == 0 {
            let sbit = v.trailing_zeros();
            rot = (esize - sbit) % esize;
        } else {
            let nv = !v & emask;
            let nlow = nv & (!nv).wrapping_add(1);
            let nt = nv.wrapping_add(nlow) & emask;
            if nt & nt.wrapping_sub(1) != 0 {
                return 0;
            }
            let sp = nv.trailing_zeros();
            let k = nv.count_ones();
            rot = (esize - (sp + k)) % esize;
        }
    }
    let run = low_mask(ones);
    if ror_element(run, rot, esize) != element {
        return 0;
    }
    let n: u32 = if esize == 64 { 1 } else { 0 };
    let imms: u32 = ((!(esize * 2 - 1)) & 0x3f) | (ones - 1);
    // SAFETY: `fields` points to a writable u32, as the caller guarantees.
    unsafe {
        *fields = (n << 22) | ((rot & 0x3f) << 16) | (imms << 10);
    }
    1
}

/// Port of C `try_logic_imm` (src/a64emit.c:140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn try_logic_imm(b: *mut A64Buf, base: u32, sf: i32, rd: i32, rn: i32, imm: u64) -> i32 {
    let mut fields: u32 = 0;
    // SAFETY: `fields` is a local; `b` is a valid emission buffer.
    unsafe {
        if logical_imm_fields(sf, imm, &mut fields) == 0 {
            return 0;
        }
        a64_emit32(
            b,
            base | (((sf != 0) as u32) << 31) | fields | (((rn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
    1
}

/// Port of C `a64_try_and_imm` (src/a64emit.c:151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_try_and_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm: u64) -> i32 {
    // SAFETY: `b` is a valid emission buffer.
    unsafe { try_logic_imm(b, 0x12000000u32, sf, rd, rn, imm) }
}

/// Port of C `a64_try_ands_imm` (src/a64emit.c:156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_try_ands_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm: u64) -> i32 {
    // SAFETY: `b` is a valid emission buffer.
    unsafe { try_logic_imm(b, 0x72000000u32, sf, rd, rn, imm) }
}

/// Port of C `a64_try_orr_imm` (src/a64emit.c:161).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_try_orr_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm: u64) -> i32 {
    // SAFETY: `b` is a valid emission buffer.
    unsafe { try_logic_imm(b, 0x32000000u32, sf, rd, rn, imm) }
}

/// Port of C `a64_try_eor_imm` (src/a64emit.c:166).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_try_eor_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm: u64) -> i32 {
    // SAFETY: `b` is a valid emission buffer.
    unsafe { try_logic_imm(b, 0x52000000u32, sf, rd, rn, imm) }
}

/// Port of C `a64_mov_imm64` (src/a64emit.c:171).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_mov_imm64(b: *mut A64Buf, rd: i32, v: u64) {
    // SAFETY: `b` is a valid emission buffer; the relocation hook is set before any address in its range is built.
    unsafe {
        let lo = A64_RELOC_LO.load(Ordering::Relaxed);
        let hi = A64_RELOC_HI.load(Ordering::Relaxed);
        if v.wrapping_sub(lo) < hi.wrapping_sub(lo) {
            if let Some(f) = *A64_RELOC_IMM.get() {
                f(b, rd, v);
            }
            return;
        }
        let lane: [u16; 4] = [v as u16, (v >> 16) as u16, (v >> 32) as u16, (v >> 48) as u16];
        let mut zero = 0;
        let mut ones = 0;
        for l in lane {
            if l == 0x0000 {
                zero += 1;
            }
            if l == 0xffff {
                ones += 1;
            }
        }
        let mut wide_count = 4 - if zero > ones { zero } else { ones };
        if wide_count == 0 {
            wide_count = 1;
        }
        if wide_count > 1 && a64_try_orr_imm(b, 1, rd, A64_ZR as i32, v) != 0 {
            return;
        }
        if ones > zero {
            let mut seeded = false;
            for (i, &l) in lane.iter().enumerate() {
                if l != 0xffff {
                    if !seeded {
                        a64_movn(b, rd, !l, i as i32);
                        seeded = true;
                    } else {
                        a64_movk(b, rd, l, i as i32);
                    }
                }
            }
            if !seeded {
                a64_movn(b, rd, 0, 0);
            }
            return;
        }
        let mut seeded = false;
        for (i, &l) in lane.iter().enumerate() {
            if l != 0x0000 {
                if !seeded {
                    a64_movz(b, rd, l, i as i32);
                    seeded = true;
                } else {
                    a64_movk(b, rd, l, i as i32);
                }
            }
        }
        if !seeded {
            a64_movz(b, rd, 0, 0);
        }
    }
}

/// Port of C `a64_mov_reg` (src/a64emit.c:223).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_mov_reg(b: *mut A64Buf, sf: i32, rd: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_orr_reg(b, sf, rd, A64_ZR as i32, rm, 0);
    }
}

/// Port of C `ldst_size_bits` (src/a64emit.c:228).
fn ldst_size_bits(size: i32) -> u32 {
    match size {
        1 => 0,
        2 => 1,
        4 => 2,
        _ => 3,
    }
}

/// Port of C `a64_ldr` (src/a64emit.c:238).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldr(b: *mut A64Buf, size: i32, rt: i32, rn: i32, off: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        let imm12: u32 = off / (size as u32);
        a64_emit32(
            b,
            0x39400000u32 | (sz << 30) | (imm12 << 10) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_str` (src/a64emit.c:245).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_str(b: *mut A64Buf, size: i32, rt: i32, rn: i32, off: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        let imm12: u32 = off / (size as u32);
        a64_emit32(
            b,
            0x39000000u32 | (sz << 30) | (imm12 << 10) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldr_post64` (src/a64emit.c:252).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldr_post64(b: *mut A64Buf, rt: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xf8400400u32 | (((imm as u32) & 0x1ffu32) << 12) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_str_pre64` (src/a64emit.c:258).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_str_pre64(b: *mut A64Buf, rt: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xf8000c00u32 | (((imm as u32) & 0x1ffu32) << 12) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldr_regoff` (src/a64emit.c:264).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldr_regoff(b: *mut A64Buf, size: i32, rt: i32, rn: i32, rm: i32, scaled: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = if size == 8 {
            3u32
        } else if size == 4 {
            2u32
        } else if size == 2 {
            1u32
        } else {
            0u32
        };
        a64_emit32(
            b,
            0x38606800u32
                | (sz << 30)
                | (((rm & 31) as u32) << 16)
                | (((scaled != 0) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldr_regoff_uxtw` (src/a64emit.c:273).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldr_regoff_uxtw(b: *mut A64Buf, size: i32, rt: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = if size == 8 {
            3u32
        } else if size == 4 {
            2u32
        } else if size == 2 {
            1u32
        } else {
            0u32
        };
        a64_emit32(
            b,
            0x38604800u32 | (sz << 30) | (((rm & 31) as u32) << 16) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_str_regoff_uxtw` (src/a64emit.c:281).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_str_regoff_uxtw(b: *mut A64Buf, size: i32, rt: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = if size == 8 {
            3u32
        } else if size == 4 {
            2u32
        } else if size == 2 {
            1u32
        } else {
            0u32
        };
        a64_emit32(
            b,
            0x38204800u32 | (sz << 30) | (((rm & 31) as u32) << 16) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_str_regoff` (src/a64emit.c:289).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_str_regoff(b: *mut A64Buf, size: i32, rt: i32, rn: i32, rm: i32, scaled: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = if size == 8 {
            3u32
        } else if size == 4 {
            2u32
        } else if size == 2 {
            1u32
        } else {
            0u32
        };
        a64_emit32(
            b,
            0x38206800u32
                | (sz << 30)
                | (((rm & 31) as u32) << 16)
                | (((scaled != 0) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldar` (src/a64emit.c:298).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldar(b: *mut A64Buf, size: i32, rt: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        a64_emit32(
            b,
            0x08dffc00u32 | (sz << 30) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_stlr` (src/a64emit.c:304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stlr(b: *mut A64Buf, size: i32, rt: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        a64_emit32(
            b,
            0x089ffc00u32 | (sz << 30) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldapr` (src/a64emit.c:310).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldapr(b: *mut A64Buf, size: i32, rt: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        a64_emit32(
            b,
            0x38bfc000u32 | (sz << 30) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_dmb_ish` (src/a64emit.c:316).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_dmb_ish(b: *mut A64Buf) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0xd5033bbfu32);
    }
}

/// Port of C `a64_ldrsb` (src/a64emit.c:321).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldrsb(b: *mut A64Buf, sf: i32, rt: i32, rn: i32, off: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let opc: u32 = if sf != 0 { 2u32 } else { 3u32 };
        a64_emit32(
            b,
            0x39000000u32 | (opc << 22) | (off << 10) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldrsh` (src/a64emit.c:327).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldrsh(b: *mut A64Buf, sf: i32, rt: i32, rn: i32, off: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let opc: u32 = if sf != 0 { 2u32 } else { 3u32 };
        a64_emit32(
            b,
            0x79000000u32 | (opc << 22) | ((off / 2) << 10) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldrsw` (src/a64emit.c:333).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldrsw(b: *mut A64Buf, rt: i32, rn: i32, off: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xb9800000u32 | ((off / 4) << 10) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `addsub_imm` (src/a64emit.c:338).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn addsub_imm(b: *mut A64Buf, base: u32, sf: i32, rd: i32, rn: i32, imm12: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            base | ((sf as u32) << 31) | ((imm12 & 0xfff) << 10) | (((rn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_add_imm` (src/a64emit.c:343).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_add_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm12: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        addsub_imm(b, 0x11000000u32, sf, rd, rn, imm12);
    }
}

/// Port of C `a64_sub_imm` (src/a64emit.c:344).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sub_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm12: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        addsub_imm(b, 0x51000000u32, sf, rd, rn, imm12);
    }
}

/// Port of C `a64_adds_imm` (src/a64emit.c:345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_adds_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm12: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        addsub_imm(b, 0x31000000u32, sf, rd, rn, imm12);
    }
}

/// Port of C `a64_subs_imm` (src/a64emit.c:346).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_subs_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm12: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        addsub_imm(b, 0x71000000u32, sf, rd, rn, imm12);
    }
}

/// Port of C `addsub_reg` (src/a64emit.c:348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn addsub_reg(b: *mut A64Buf, base: u32, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            base | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((lsl & 63) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_add_reg` (src/a64emit.c:353).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_add_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        addsub_reg(b, 0x0b000000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_adds_reg` (src/a64emit.c:354).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_adds_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        addsub_reg(b, 0x2b000000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_sub_reg` (src/a64emit.c:355).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sub_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        addsub_reg(b, 0x4b000000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_subs_reg` (src/a64emit.c:356).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_subs_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        addsub_reg(b, 0x6b000000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_add_ext_uxtw` (src/a64emit.c:358).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_add_ext_uxtw(b: *mut A64Buf, rd: i32, rn: i32, rm: i32, shift: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x8b200000u32
                | (((rm & 31) as u32) << 16)
                | (2u32 << 13)
                | (((shift & 7) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_adcs_reg` (src/a64emit.c:365).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_adcs_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x3a000000u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_sbcs_reg` (src/a64emit.c:370).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sbcs_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x7a000000u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `logic_reg` (src/a64emit.c:375).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn logic_reg(b: *mut A64Buf, base: u32, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            base | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((lsl & 63) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_and_reg` (src/a64emit.c:380).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_and_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        logic_reg(b, 0x0a000000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_ands_reg` (src/a64emit.c:381).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ands_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        logic_reg(b, 0x6a000000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_orr_reg` (src/a64emit.c:382).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_orr_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        logic_reg(b, 0x2a000000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_orn_reg` (src/a64emit.c:383).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_orn_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        logic_reg(b, 0x2a200000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_eor_reg` (src/a64emit.c:384).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_eor_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        logic_reg(b, 0x4a000000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `a64_bic_reg` (src/a64emit.c:385).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_bic_reg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsl: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        logic_reg(b, 0x0a200000u32, sf, rd, rn, rm, lsl);
    }
}

/// Port of C `datap2` (src/a64emit.c:387).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn datap2(b: *mut A64Buf, op: u32, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1ac00000u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (op << 10)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_lslv` (src/a64emit.c:392).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_lslv(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        datap2(b, 0x8, sf, rd, rn, rm);
    }
}

/// Port of C `a64_lsrv` (src/a64emit.c:393).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_lsrv(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        datap2(b, 0x9, sf, rd, rn, rm);
    }
}

/// Port of C `a64_asrv` (src/a64emit.c:394).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_asrv(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        datap2(b, 0xa, sf, rd, rn, rm);
    }
}

/// Port of C `a64_rorv` (src/a64emit.c:395).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_rorv(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        datap2(b, 0xb, sf, rd, rn, rm);
    }
}

/// Port of C `a64_udiv` (src/a64emit.c:396).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_udiv(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        datap2(b, 0x2, sf, rd, rn, rm);
    }
}

/// Port of C `a64_sdiv` (src/a64emit.c:397).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sdiv(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        datap2(b, 0x3, sf, rd, rn, rm);
    }
}

/// Port of C `a64_msub` (src/a64emit.c:398).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_msub(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, ra: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1b008000u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((ra & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_extr` (src/a64emit.c:404).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_extr(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, lsb: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let n: u32 = if sf != 0 { 1u32 } else { 0u32 };
        a64_emit32(
            b,
            0x13800000u32
                | ((sf as u32) << 31)
                | (n << 22)
                | (((rm & 31) as u32) << 16)
                | (((lsb & 63) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `bfm` (src/a64emit.c:411).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bfm(b: *mut A64Buf, opc: u32, sf: i32, rd: i32, rn: i32, immr: i32, imms: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let n: u32 = if sf != 0 { 1u32 } else { 0u32 };
        a64_emit32(
            b,
            0x13000000u32
                | (opc << 29)
                | ((sf as u32) << 31)
                | (n << 22)
                | (((immr & 63) as u32) << 16)
                | (((imms & 63) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_ubfm` (src/a64emit.c:417).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ubfm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, immr: i32, imms: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        bfm(b, 2, sf, rd, rn, immr, imms);
    }
}

/// Port of C `a64_sbfm` (src/a64emit.c:418).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sbfm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, immr: i32, imms: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        bfm(b, 0, sf, rd, rn, immr, imms);
    }
}

/// Port of C `a64_bfm` (src/a64emit.c:419).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_bfm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, immr: i32, imms: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        bfm(b, 1, sf, rd, rn, immr, imms);
    }
}

/// Port of C `a64_ubfx` (src/a64emit.c:421).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ubfx(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, lsb: i32, width: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_ubfm(b, sf, rd, rn, lsb, (lsb + width) - 1);
    }
}

/// Port of C `a64_sbfx` (src/a64emit.c:422).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sbfx(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, lsb: i32, width: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_sbfm(b, sf, rd, rn, lsb, (lsb + width) - 1);
    }
}

/// Port of C `a64_bfi` (src/a64emit.c:424).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_bfi(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, lsb: i32, width: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let bits: i32 = if sf != 0 { 64 } else { 32 };
        a64_bfm(b, sf, rd, rn, (bits - lsb) & (bits - 1), width - 1);
    }
}

/// Port of C `a64_lsl_imm` (src/a64emit.c:430).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_lsl_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let bits: i32 = if sf != 0 { 64 } else { 32 };
        a64_ubfm(b, sf, rd, rn, (bits - sh) & (bits - 1), (bits - 1) - sh);
    }
}

/// Port of C `a64_lsr_imm` (src/a64emit.c:436).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_lsr_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let bits: i32 = if sf != 0 { 64 } else { 32 };
        a64_ubfm(b, sf, rd, rn, sh, bits - 1);
    }
}

/// Port of C `a64_asr_imm` (src/a64emit.c:442).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_asr_imm(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let bits: i32 = if sf != 0 { 64 } else { 32 };
        a64_sbfm(b, sf, rd, rn, sh, bits - 1);
    }
}

/// Port of C `a64_uxtb` (src/a64emit.c:448).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_uxtb(b: *mut A64Buf, rd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_ubfm(b, 0, rd, rn, 0, 7);
    }
}

/// Port of C `a64_uxth` (src/a64emit.c:449).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_uxth(b: *mut A64Buf, rd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_ubfm(b, 0, rd, rn, 0, 15);
    }
}

/// Port of C `a64_sxtb` (src/a64emit.c:450).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sxtb(b: *mut A64Buf, sf: i32, rd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_sbfm(b, sf, rd, rn, 0, 7);
    }
}

/// Port of C `a64_sxth` (src/a64emit.c:451).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sxth(b: *mut A64Buf, sf: i32, rd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_sbfm(b, sf, rd, rn, 0, 15);
    }
}

/// Port of C `a64_sxtw` (src/a64emit.c:452).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_sxtw(b: *mut A64Buf, rd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_sbfm(b, 1, rd, rn, 0, 31);
    }
}

/// Port of C `a64_cset` (src/a64emit.c:454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_cset(b: *mut A64Buf, rd: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let inv: i32 = a64_inv(cond);
        a64_emit32(b, 0x1a9f07e0u32 | (((inv & 15) as u32) << 12) | ((rd & 31) as u32));
    }
}

/// Port of C `a64_csetm` (src/a64emit.c:460).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_csetm(b: *mut A64Buf, rd: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let inv: i32 = a64_inv(cond);
        a64_emit32(b, 0xda9f03e0u32 | (((inv & 15) as u32) << 12) | ((rd & 31) as u32));
    }
}

/// Port of C `a64_csel` (src/a64emit.c:466).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_csel(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1a800000u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((cond & 15) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_csinc` (src/a64emit.c:471).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_csinc(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1a800400u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((cond & 15) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_csneg` (src/a64emit.c:476).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_csneg(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x5a800400u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((cond & 15) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_mul` (src/a64emit.c:481).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_mul(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1b007c00u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_umulh` (src/a64emit.c:486).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_umulh(b: *mut A64Buf, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x9bc07c00u32 | (((rm & 31) as u32) << 16) | (((rn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_smulh` (src/a64emit.c:491).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_smulh(b: *mut A64Buf, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x9b407c00u32 | (((rm & 31) as u32) << 16) | (((rn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_rev` (src/a64emit.c:496).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_rev(b: *mut A64Buf, sf: i32, rd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let base: u32 = if sf != 0 { 0xdac00c00u32 } else { 0x5ac00800u32 };
        a64_emit32(b, base | (((rn & 31) as u32) << 5) | ((rd & 31) as u32));
    }
}

/// C `int a64_range_bad`.
pub static A64_RANGE_BAD: AtomicI32 = AtomicI32::new(0);

/// C `uint32_t *(*)(uint32_t *, uint32_t *) a64_tbz_island` (a replaceable hook, set once at startup).
pub static A64_TBZ_ISLAND: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut u32, *mut u32) -> *mut u32>> =
    crate::util::RacyCell::new(None);

/// Port of C `range19` (src/a64emit.c:512).
fn range19(off: isize) {
    if !(-(1isize << 18)..=(1isize << 18) - 1).contains(&off) {
        A64_RANGE_BAD.store(1, Ordering::Relaxed);
    }
}

/// Port of C `range14` (src/a64emit.c:517).
fn range14(off: isize) {
    if !(-(1isize << 13)..=(1isize << 13) - 1).contains(&off) {
        A64_RANGE_BAD.store(1, Ordering::Relaxed);
    }
}

/// Port of C `a64_b` (src/a64emit.c:523).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_b(b: *mut A64Buf, off_words: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x14000000u32 | ((off_words as u32) & 0x03ffffffu32));
    }
}

/// Port of C `a64_bcond` (src/a64emit.c:528).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_bcond(b: *mut A64Buf, cond: i32, off_words: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        range19(off_words as isize);
        a64_emit32(
            b,
            0x54000000u32 | (((off_words as u32) & 0x7ffff) << 5) | ((cond & 15) as u32),
        );
    }
}

/// Port of C `a64_cbz` (src/a64emit.c:534).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_cbz(b: *mut A64Buf, sf: i32, rt: i32, off_words: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        range19(off_words as isize);
        a64_emit32(
            b,
            0x34000000u32 | ((sf as u32) << 31) | (((off_words as u32) & 0x7ffff) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_cbnz` (src/a64emit.c:540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_cbnz(b: *mut A64Buf, sf: i32, rt: i32, off_words: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        range19(off_words as isize);
        a64_emit32(
            b,
            0x35000000u32 | ((sf as u32) << 31) | (((off_words as u32) & 0x7ffff) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_tbz` (src/a64emit.c:546).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_tbz(b: *mut A64Buf, rt: i32, bit: i32, off_words: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        range14(off_words as isize);
        a64_emit32(
            b,
            0x36000000u32
                | (((bit & 0x20) as u32) << 26)
                | (((bit & 31) as u32) << 19)
                | (((off_words as u32) & 0x3fff) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_tbnz` (src/a64emit.c:555).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_tbnz(b: *mut A64Buf, rt: i32, bit: i32, off_words: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        range14(off_words as isize);
        a64_emit32(
            b,
            0x37000000u32
                | (((bit & 0x20) as u32) << 26)
                | (((bit & 31) as u32) << 19)
                | (((off_words as u32) & 0x3fff) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_patch_b` (src/a64emit.c:564).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_patch_b(at: *mut u32, target: *mut u32) {
    // SAFETY: `at` points to a writable instruction word; `target` is only used for its address.
    unsafe {
        let off = target.offset_from(at) as i32;
        *at = (*at & 0xfc000000u32) | ((off as u32) & 0x03ffffffu32);
    }
}

/// Port of C `a64_try_patch_b` (src/a64emit.c:570).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_try_patch_b(at: *mut u32, target: *mut u32) -> i32 {
    // SAFETY: `at` points to a writable instruction word; `target` is only used for its address.
    unsafe {
        let off = target.offset_from(at);
        if !(-(1isize << 25)..=(1isize << 25) - 1).contains(&off) {
            return 0;
        }
        *at = (*at & 0xfc000000u32) | (((off as i32) as u32) & 0x03ffffffu32);
    }
    1
}

/// Port of C `a64_patch_bcond` (src/a64emit.c:580).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_patch_bcond(at: *mut u32, target: *mut u32) {
    // SAFETY: `at` points to a writable instruction word; `target` is only used for its address.
    unsafe {
        let off = target.offset_from(at) as i32;
        range19(target.offset_from(at));
        *at = (*at & 0xff00001fu32) | (((off as u32) & 0x7ffff) << 5);
    }
}

/// Port of C `a64_patch_cbz` (src/a64emit.c:587).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_patch_cbz(at: *mut u32, target: *mut u32) {
    // SAFETY: `at` points to a writable instruction word; `target` is only used for its address.
    unsafe {
        let off = target.offset_from(at) as i32;
        range19(target.offset_from(at));
        *at = (*at & 0xff00001fu32) | (((off as u32) & 0x7ffff) << 5);
    }
}

/// Port of C `a64_patch_tbz` (src/a64emit.c:594).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_patch_tbz(at: *mut u32, target: *mut u32) {
    // SAFETY: `at` points to a writable instruction word; `target` is only used for its address.
    unsafe {
        let mut target = target;
        let far = target.offset_from(at);
        if !(-(1isize << 13)..=(1isize << 13) - 1).contains(&far) {
            if let Some(f) = *A64_TBZ_ISLAND.get() {
                let island = f(at, target);
                if !island.is_null() {
                    target = island;
                }
            }
        }
        let off = target.offset_from(at) as i32;
        range14(target.offset_from(at));
        *at = (*at & 0xfff8001fu32) | (((off as u32) & 0x3fff) << 5);
    }
}

/// Port of C `a64_try_patch_tbz` (src/a64emit.c:607).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_try_patch_tbz(at: *mut u32, target: *mut u32) -> i32 {
    // SAFETY: `at` points to a writable instruction word; `target` is only used for its address.
    unsafe {
        let mut target = target;
        let mut off = target.offset_from(at);
        if !(-(1isize << 13)..=(1isize << 13) - 1).contains(&off) {
            if let Some(f) = *A64_TBZ_ISLAND.get() {
                let island = f(at, target);
                if !island.is_null() {
                    target = island;
                    off = target.offset_from(at);
                }
            }
        }
        if !(-(1isize << 13)..=(1isize << 13) - 1).contains(&off) {
            return 0;
        }
        *at = (*at & 0xfff8001fu32) | ((((off as i32) as u32) & 0x3fff) << 5);
    }
    1
}

/// Port of C `a64_ret` (src/a64emit.c:623).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ret(b: *mut A64Buf) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0xd65f03c0u32);
    }
}

/// Port of C `a64_br` (src/a64emit.c:628).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_br(b: *mut A64Buf, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0xd61f0000u32 | (((rn & 31) as u32) << 5));
    }
}

/// Port of C `a64_blr` (src/a64emit.c:633).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_blr(b: *mut A64Buf, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0xd63f0000u32 | (((rn & 31) as u32) << 5));
    }
}

/// Port of C `ldstp_imm7` (src/a64emit.c:638).
fn ldstp_imm7(imm: i32) -> u32 {
    ((imm / 8) & 0x7f) as u32
}

/// Port of C `a64_stp_pre` (src/a64emit.c:643).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stp_pre(b: *mut A64Buf, rt: i32, rt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xa9800000u32
                | (ldstp_imm7(imm) << 15)
                | (((rt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldp_post` (src/a64emit.c:648).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldp_post(b: *mut A64Buf, rt: i32, rt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xa8c00000u32
                | (ldstp_imm7(imm) << 15)
                | (((rt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_stp_off` (src/a64emit.c:653).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stp_off(b: *mut A64Buf, rt: i32, rt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xa9000000u32
                | (ldstp_imm7(imm) << 15)
                | (((rt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldp_off` (src/a64emit.c:658).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldp_off(b: *mut A64Buf, rt: i32, rt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xa9400000u32
                | (ldstp_imm7(imm) << 15)
                | (((rt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_stp_d_pre` (src/a64emit.c:662).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stp_d_pre(b: *mut A64Buf, dt: i32, dt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x6d800000u32
                | (ldstp_imm7(imm) << 15)
                | (((dt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((dt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldp_d_post` (src/a64emit.c:666).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldp_d_post(b: *mut A64Buf, dt: i32, dt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x6cc00000u32
                | (ldstp_imm7(imm) << 15)
                | (((dt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((dt & 31) as u32),
        );
    }
}

/// Port of C `a64_stp_q_pre` (src/a64emit.c:670).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stp_q_pre(b: *mut A64Buf, qt: i32, qt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xad800000u32
                | ((((imm / 16) & 0x7f) as u32) << 15)
                | (((qt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((qt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldp_q_post` (src/a64emit.c:674).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldp_q_post(b: *mut A64Buf, qt: i32, qt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xacc00000u32
                | ((((imm / 16) & 0x7f) as u32) << 15)
                | (((qt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((qt & 31) as u32),
        );
    }
}

/// Port of C `a64_stp_q_off` (src/a64emit.c:678).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stp_q_off(b: *mut A64Buf, qt: i32, qt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xad000000u32
                | ((((imm / 16) & 0x7f) as u32) << 15)
                | (((qt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((qt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldp_q_off` (src/a64emit.c:682).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldp_q_off(b: *mut A64Buf, qt: i32, qt2: i32, rn: i32, imm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xad400000u32
                | ((((imm / 16) & 0x7f) as u32) << 15)
                | (((qt2 & 31) as u32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((qt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldr_v` (src/a64emit.c:687).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldr_v(b: *mut A64Buf, size: i32, vt: i32, rn: i32, off: u32) {
    let (base, scale): (u32, u32) = if size == 16 {
        (0x3dc00000u32, 16)
    } else if size == 8 {
        (0xfd400000u32, 8)
    } else {
        (0xbd400000u32, 4)
    };
    // SAFETY: `b` is a valid emission buffer.
    unsafe {
        a64_emit32(
            b,
            base | ((off / scale) << 10) | (((rn & 31) as u32) << 5) | ((vt & 31) as u32),
        );
    }
}

/// Port of C `a64_str_v` (src/a64emit.c:695).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_str_v(b: *mut A64Buf, size: i32, vt: i32, rn: i32, off: u32) {
    let (base, scale): (u32, u32) = if size == 16 {
        (0x3d800000u32, 16)
    } else if size == 8 {
        (0xfd000000u32, 8)
    } else {
        (0xbd000000u32, 4)
    };
    // SAFETY: `b` is a valid emission buffer.
    unsafe {
        a64_emit32(
            b,
            base | ((off / scale) << 10) | (((rn & 31) as u32) << 5) | ((vt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldur` (src/a64emit.c:703).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldur(b: *mut A64Buf, size: i32, rt: i32, rn: i32, simm9: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        a64_emit32(
            b,
            0x38400000u32
                | (sz << 30)
                | (((simm9 as u32) & 0x1ffu32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_stur` (src/a64emit.c:708).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stur(b: *mut A64Buf, size: i32, rt: i32, rn: i32, simm9: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        a64_emit32(
            b,
            0x38000000u32
                | (sz << 30)
                | (((simm9 as u32) & 0x1ffu32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldur_v` (src/a64emit.c:713).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldur_v(b: *mut A64Buf, size: i32, vt: i32, rn: i32, simm9: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let base: u32 = if size == 16 {
            0x3cc00000u32
        } else if size == 8 {
            0xfc400000u32
        } else {
            0xbc400000u32
        };
        a64_emit32(
            b,
            base | (((simm9 as u32) & 0x1ffu32) << 12) | (((rn & 31) as u32) << 5) | ((vt & 31) as u32),
        );
    }
}

/// Port of C `a64_stur_v` (src/a64emit.c:718).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stur_v(b: *mut A64Buf, size: i32, vt: i32, rn: i32, simm9: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let base: u32 = if size == 16 {
            0x3c800000u32
        } else if size == 8 {
            0xfc000000u32
        } else {
            0xbc000000u32
        };
        a64_emit32(
            b,
            base | (((simm9 as u32) & 0x1ffu32) << 12) | (((rn & 31) as u32) << 5) | ((vt & 31) as u32),
        );
    }
}

/// Port of C `fp2` (src/a64emit.c:723).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fp2(b: *mut A64Buf, opc: u32, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1e200800u32
                | ((dbl as u32) << 22)
                | (((vm & 31) as u32) << 16)
                | (opc << 12)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_fadd_s` (src/a64emit.c:728).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fadd_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        fp2(b, 0x2, dbl, vd, vn, vm);
    }
}

/// Port of C `a64_fsub_s` (src/a64emit.c:729).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fsub_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        fp2(b, 0x3, dbl, vd, vn, vm);
    }
}

/// Port of C `a64_fmul_s` (src/a64emit.c:730).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmul_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        fp2(b, 0x0, dbl, vd, vn, vm);
    }
}

/// Port of C `a64_fdiv_s` (src/a64emit.c:731).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fdiv_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        fp2(b, 0x1, dbl, vd, vn, vm);
    }
}

/// Port of C `a64_fmax_s` (src/a64emit.c:732).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmax_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        fp2(b, 0x4, dbl, vd, vn, vm);
    }
}

/// Port of C `a64_fmin_s` (src/a64emit.c:733).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmin_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        fp2(b, 0x5, dbl, vd, vn, vm);
    }
}

/// Port of C `a64_fsqrt_s` (src/a64emit.c:734).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fsqrt_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1e21c000u32 | ((dbl as u32) << 22) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_fmov_d_d` (src/a64emit.c:738).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmov_d_d(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x1e604000u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_fmov_s_s` (src/a64emit.c:739).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmov_s_s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x1e204000u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_fcmp` (src/a64emit.c:740).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcmp(b: *mut A64Buf, dbl: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1e202000u32 | ((dbl as u32) << 22) | (((vm & 31) as u32) << 16) | (((vn & 31) as u32) << 5),
        );
    }
}

/// Port of C `a64_fcvt_d2s` (src/a64emit.c:744).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcvt_d2s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x1e624000u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_fcvt_s2d` (src/a64emit.c:745).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcvt_s2d(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x1e22c000u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_fcvtzs` (src/a64emit.c:746).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcvtzs(b: *mut A64Buf, sf: i32, dbl: i32, rd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1e380000u32 | ((sf as u32) << 31) | ((dbl as u32) << 22) | (((vn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_fcvtns` (src/a64emit.c:750).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcvtns(b: *mut A64Buf, sf: i32, dbl: i32, rd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1e200000u32 | ((sf as u32) << 31) | ((dbl as u32) << 22) | (((vn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_fcvtps` (src/a64emit.c:754).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcvtps(b: *mut A64Buf, sf: i32, dbl: i32, rd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1e280000u32 | ((sf as u32) << 31) | ((dbl as u32) << 22) | (((vn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_fcvtms` (src/a64emit.c:758).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcvtms(b: *mut A64Buf, sf: i32, dbl: i32, rd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1e300000u32 | ((sf as u32) << 31) | ((dbl as u32) << 22) | (((vn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_fcmp_zero` (src/a64emit.c:762).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcmp_zero(b: *mut A64Buf, dbl: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x1e202008u32 | ((dbl as u32) << 22) | (((vn & 31) as u32) << 5));
    }
}

/// Port of C `a64_scvtf` (src/a64emit.c:766).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_scvtf(b: *mut A64Buf, sf: i32, dbl: i32, vd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x1e220000u32 | ((sf as u32) << 31) | ((dbl as u32) << 22) | (((rn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_fmov_x_from_v` (src/a64emit.c:770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmov_x_from_v(b: *mut A64Buf, sf: i32, rd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if sf != 0 { 0x9e660000u32 } else { 0x1e260000u32 }) | (((vn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_fmov_v_from_x` (src/a64emit.c:774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmov_v_from_x(b: *mut A64Buf, sf: i32, vd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if sf != 0 { 0x9e670000u32 } else { 0x1e270000u32 }) | (((rn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `v3` (src/a64emit.c:778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn v3(b: *mut A64Buf, base: u32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            base | (((vm & 31) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_fadd` (src/a64emit.c:782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fadd(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x4e60d400u32 } else { 0x4e20d400u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_fmaxv_4s` (src/a64emit.c:783).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmaxv_4s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x6e30f800u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_fmaxp_d` (src/a64emit.c:784).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmaxp_d(b: *mut A64Buf, dd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x7e70f800u32 | (((vn & 31) as u32) << 5) | ((dd & 31) as u32));
    }
}

/// Port of C `a64_v_fsub` (src/a64emit.c:785).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fsub(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x4ee0d400u32 } else { 0x4ea0d400u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_fmul` (src/a64emit.c:786).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fmul(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x6e60dc00u32 } else { 0x6e20dc00u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_fdiv` (src/a64emit.c:787).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fdiv(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x6e60fc00u32 } else { 0x6e20fc00u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_fmax` (src/a64emit.c:788).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fmax(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x4e60f400u32 } else { 0x4e20f400u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_fmin` (src/a64emit.c:789).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fmin(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x4ee0f400u32 } else { 0x4ea0f400u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_fsqrt` (src/a64emit.c:790).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fsqrt(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x6ee1f800u32 } else { 0x6ea1f800u32 }, vd, vn, 0);
    }
}

/// Port of C `a64_v_and` (src/a64emit.c:791).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_and(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e201c00u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_orr` (src/a64emit.c:792).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_orr(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4ea01c00u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_eor` (src/a64emit.c:793).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_eor(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e201c00u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_bic` (src/a64emit.c:794).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_bic(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e601c00u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_mov` (src/a64emit.c:795).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_mov(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4ea01c00u32, vd, vn, vn);
    }
}

/// Port of C `a64_v_add` (src/a64emit.c:796).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_add(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e208400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_sub` (src/a64emit.c:797).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sub(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e208400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_zero` (src/a64emit.c:798).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_zero(b: *mut A64Buf, vd: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x6f00e400u32 | ((vd & 31) as u32));
    }
}

/// Port of C `a64_ins_d_x` (src/a64emit.c:799).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ins_d_x(b: *mut A64Buf, vd: i32, idx: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e081c00u32 | (((idx & 1) as u32) << 20) | (((rn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_umov_x_d` (src/a64emit.c:800).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_umov_x_d(b: *mut A64Buf, rd: i32, vn: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e083c00u32 | (((idx & 1) as u32) << 20) | (((vn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_ins_d_d` (src/a64emit.c:801).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ins_d_d(b: *mut A64Buf, vd: i32, i1: i32, vn: i32, i2: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x6e080400u32
                | (((i1 & 1) as u32) << 20)
                | (((i2 & 1) as u32) << 14)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_ins_s_s` (src/a64emit.c:802).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ins_s_s(b: *mut A64Buf, vd: i32, i1: i32, vn: i32, i2: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x6e040400u32
                | (((i1 & 3) as u32) << 19)
                | (((i2 & 3) as u32) << 13)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_fcvtl` (src/a64emit.c:803).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fcvtl(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x0e617800u32, vd, vn, 0);
    }
}

/// Port of C `a64_v_fcvtn` (src/a64emit.c:804).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fcvtn(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x0e616800u32, vd, vn, 0);
    }
}

/// Port of C `a64_v_scvtf_4s` (src/a64emit.c:805).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_scvtf_4s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e21d800u32, vd, vn, 0);
    }
}

/// Port of C `a64_v_fcvtzs_4s` (src/a64emit.c:806).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fcvtzs_4s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4ea1b800u32, vd, vn, 0);
    }
}

/// Port of C `a64_v_fcvtzs_2d` (src/a64emit.c:807).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fcvtzs_2d(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4ee1b800u32, vd, vn, 0);
    }
}

/// Port of C `a64_v_faddp` (src/a64emit.c:808).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_faddp(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x6e60d400u32 } else { 0x6e20d400u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_tbl2` (src/a64emit.c:810).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_tbl2(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e002000u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_fcvtl2` (src/a64emit.c:811).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fcvtl2(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e617800u32, vd, vn, 0);
    }
}

/// Port of C `a64_v_cmeq` (src/a64emit.c:812).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_cmeq(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e208c00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_cmgt` (src/a64emit.c:813).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_cmgt(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e203400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_dup_d` (src/a64emit.c:814).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_dup_d(b: *mut A64Buf, vd: i32, vn: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e080400u32 | (((idx & 1) as u32) << 20) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_dup_s` (src/a64emit.c:815).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_dup_s(b: *mut A64Buf, vd: i32, vn: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e040400u32 | (((idx & 3) as u32) << 19) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_zip1` (src/a64emit.c:816).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_zip1(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e003800u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_zip2` (src/a64emit.c:817).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_zip2(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e007800u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_uzp1` (src/a64emit.c:818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_uzp1(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e001800u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_uzp2` (src/a64emit.c:819).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_uzp2(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e005800u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_bsl` (src/a64emit.c:820).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_bsl(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e601c00u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_sshr_2d` (src/a64emit.c:821).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sshr_2d(b: *mut A64Buf, vd: i32, vn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4f400400u32 | (((128 - sh) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_sshr_4s` (src/a64emit.c:822).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sshr_4s(b: *mut A64Buf, vd: i32, vn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4f200400u32 | (((64 - sh) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_fcmeq` (src/a64emit.c:823).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fcmeq(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x4e60e400u32 } else { 0x4e20e400u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_uminv_4s` (src/a64emit.c:824).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_uminv_4s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x6eb1a800u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_v_umaxv_4s` (src/a64emit.c:825).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_umaxv_4s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x6eb0a800u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_v_bit` (src/a64emit.c:826).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_bit(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6ea01c00u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_bif` (src/a64emit.c:827).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_bif(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6ee01c00u32, vd, vn, vm);
    }
}

/// Port of C `a64_fcmeq_s` (src/a64emit.c:828).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcmeq_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if dbl != 0 { 0x5e60e400u32 } else { 0x5e20e400u32 })
                | (((vm & 31) as u32) << 16)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_fcmgt_s` (src/a64emit.c:829).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcmgt_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if dbl != 0 { 0x7ee0e400u32 } else { 0x7ea0e400u32 })
                | (((vm & 31) as u32) << 16)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_fcmge_s` (src/a64emit.c:830).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcmge_s(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if dbl != 0 { 0x7e60e400u32 } else { 0x7e20e400u32 })
                | (((vm & 31) as u32) << 16)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_fcmge` (src/a64emit.c:831).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fcmge(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x6e60e400u32 } else { 0x6e20e400u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_not` (src/a64emit.c:832).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_not(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x6e205800u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_v_fcmgt` (src/a64emit.c:833).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fcmgt(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x6ee0e400u32 } else { 0x6ea0e400u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_fcsel` (src/a64emit.c:834).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fcsel(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if dbl != 0 { 0x1e600c00u32 } else { 0x1e200c00u32 })
                | (((vm & 31) as u32) << 16)
                | (((cond & 15) as u32) << 12)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_smull_h` (src/a64emit.c:835).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_smull_h(b: *mut A64Buf, hi: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if hi != 0 { 0x4e60c000u32 } else { 0x0e60c000u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_umull_s` (src/a64emit.c:836).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_umull_s(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x2ea0c000u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_addp_4s` (src/a64emit.c:837).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_addp_4s(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4ea0bc00u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_sqxtn_s` (src/a64emit.c:838).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sqxtn_s(b: *mut A64Buf, hi: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if hi != 0 { 0x4e614800u32 } else { 0x0e614800u32 }, vd, vn, 0);
    }
}

/// Port of C `a64_v_sqxtun_h` (src/a64emit.c:839).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sqxtun_h(b: *mut A64Buf, hi: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if hi != 0 { 0x6e212800u32 } else { 0x2e212800u32 }, vd, vn, 0);
    }
}

/// Port of C `a64_v_rshrn_s15` (src/a64emit.c:840).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_rshrn_s15(b: *mut A64Buf, hi: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if hi != 0 { 0x4f118c00u32 } else { 0x0f118c00u32 }, vd, vn, 0);
    }
}

/// Port of C `a64_ins_h_h` (src/a64emit.c:841).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ins_h_h(b: *mut A64Buf, vd: i32, i1: i32, vn: i32, i2: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x6e020400u32
                | (((i1 & 7) as u32) << 18)
                | (((i2 & 7) as u32) << 12)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_xtn` (src/a64emit.c:842).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_xtn(b: *mut A64Buf, esz: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x0e212800u32 | ((esz as u32) << 22) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_cmp_ext_sxtw` (src/a64emit.c:843).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_cmp_ext_sxtw(b: *mut A64Buf, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0xeb20c01fu32 | (((rm & 31) as u32) << 16) | (((rn & 31) as u32) << 5),
        );
    }
}

/// Port of C `a64_subs_imm_sh12` (src/a64emit.c:844).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_subs_imm_sh12(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm12: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x71400000u32
                | ((sf as u32) << 31)
                | ((imm12 & 0xfffu32) << 10)
                | (((rn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_cmn_imm` (src/a64emit.c:845).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_cmn_imm(b: *mut A64Buf, sf: i32, rn: i32, imm12: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x3100001fu32 | ((sf as u32) << 31) | (((imm12 & 0xfff) as u32) << 10) | (((rn & 31) as u32) << 5),
        );
    }
}

/// Port of C `a64_ccmn_imm` (src/a64emit.c:846).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ccmn_imm(b: *mut A64Buf, sf: i32, rn: i32, imm5: i32, nzcv: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x3a400800u32
                | ((sf as u32) << 31)
                | (((imm5 & 31) as u32) << 16)
                | (((cond & 15) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((nzcv & 15) as u32),
        );
    }
}

/// Port of C `a64_ccmp_imm` (src/a64emit.c:851).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ccmp_imm(b: *mut A64Buf, sf: i32, rn: i32, imm5: i32, nzcv: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x7a400800u32
                | ((sf as u32) << 31)
                | (((imm5 & 31) as u32) << 16)
                | (((cond & 15) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((nzcv & 15) as u32),
        );
    }
}

/// Port of C `a64_ccmp_reg` (src/a64emit.c:856).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ccmp_reg(b: *mut A64Buf, sf: i32, rn: i32, rm: i32, nzcv: i32, cond: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x7a400000u32
                | ((sf as u32) << 31)
                | (((rm & 31) as u32) << 16)
                | (((cond & 15) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((nzcv & 15) as u32),
        );
    }
}

/// Port of C `a64_ldr_v_regoff` (src/a64emit.c:861).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldr_v_regoff(b: *mut A64Buf, size: i32, vt: i32, rn: i32, rm: i32, scaled: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let base: u32 = if size == 16 {
            0x3ce06800u32
        } else if size == 8 {
            0xfc606800u32
        } else {
            0xbc606800u32
        };
        a64_emit32(
            b,
            base | (((rm & 31) as u32) << 16)
                | (((scaled != 0) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((vt & 31) as u32),
        );
    }
}

/// Port of C `a64_str_v_regoff` (src/a64emit.c:866).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_str_v_regoff(b: *mut A64Buf, size: i32, vt: i32, rn: i32, rm: i32, scaled: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let base: u32 = if size == 16 {
            0x3ca06800u32
        } else if size == 8 {
            0xfc206800u32
        } else {
            0xbc206800u32
        };
        a64_emit32(
            b,
            base | (((rm & 31) as u32) << 16)
                | (((scaled != 0) as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((vt & 31) as u32),
        );
    }
}

/// Port of C `a64_rbit` (src/a64emit.c:872).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_rbit(b: *mut A64Buf, sf: i32, rd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if sf != 0 { 0xdac00000u32 } else { 0x5ac00000u32 }) | (((rn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_clz` (src/a64emit.c:874).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_clz(b: *mut A64Buf, sf: i32, rd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if sf != 0 { 0xdac01000u32 } else { 0x5ac01000u32 }) | (((rn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_sshr_16b` (src/a64emit.c:876).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sshr_16b(b: *mut A64Buf, vd: i32, vn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4f000400u32 | (((16 - sh) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_addp_16b` (src/a64emit.c:878).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_addp_16b(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e20bc00u32 | (((vm & 31) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_umov_w_h` (src/a64emit.c:880).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_umov_w_h(b: *mut A64Buf, rd: i32, vn: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x0e023c00u32 | ((idx as u32) << 18) | (((vn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_umov_w_b` (src/a64emit.c:882).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_umov_w_b(b: *mut A64Buf, rd: i32, vn: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x0e013c00u32 | ((idx as u32) << 17) | (((vn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_cnt_8b` (src/a64emit.c:884).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_cnt_8b(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x0e205800u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_addv_b_8b` (src/a64emit.c:886).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_addv_b_8b(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x0e31b800u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `lse_size_bits` (src/a64emit.c:889).
fn lse_size_bits(size: i32) -> u32 {
    match size {
        8 => 3,
        4 => 2,
        2 => 1,
        _ => 0,
    }
}

/// Port of C `a64_ldop_al` (src/a64emit.c:890).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldop_al(b: *mut A64Buf, size: i32, opc: i32, rs: i32, rt: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x38e00000u32
                | (lse_size_bits(size) << 30)
                | (((rs & 31) as u32) << 16)
                | ((opc as u32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_swpal` (src/a64emit.c:892).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_swpal(b: *mut A64Buf, size: i32, rs: i32, rt: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x38e08000u32
                | (lse_size_bits(size) << 30)
                | (((rs & 31) as u32) << 16)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_casal` (src/a64emit.c:894).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_casal(b: *mut A64Buf, size: i32, rs: i32, rt: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x08e0fc00u32
                | (lse_size_bits(size) << 30)
                | (((rs & 31) as u32) << 16)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_caspal` (src/a64emit.c:897).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_caspal(b: *mut A64Buf, rs: i32, rt: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4860fc00u32 | (((rs & 31) as u32) << 16) | (((rn & 31) as u32) << 5) | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_neg_reg` (src/a64emit.c:899).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_neg_reg(b: *mut A64Buf, sf: i32, rd: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if sf != 0 { 0xcb0003e0u32 } else { 0x4b0003e0u32 }) | (((rm & 31) as u32) << 16) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_mvn_reg` (src/a64emit.c:901).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_mvn_reg(b: *mut A64Buf, sf: i32, rd: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if sf != 0 { 0xaa2003e0u32 } else { 0x2a2003e0u32 }) | (((rm & 31) as u32) << 16) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_tbl1` (src/a64emit.c:904).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_tbl1(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e000000u32 | (((vm & 31) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_ext` (src/a64emit.c:906).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_ext(b: *mut A64Buf, vd: i32, vn: i32, vm: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x6e000000u32
                | (((vm & 31) as u32) << 16)
                | (((idx & 15) as u32) << 11)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_rev64_4s` (src/a64emit.c:908).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_rev64_4s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0x4ea00800u32 | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_ins_gpr` (src/a64emit.c:911).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ins_gpr(b: *mut A64Buf, esize: i32, vd: i32, idx: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let imm5: u32 = if esize == 1 {
            ((idx as u32) << 1) | 1u32
        } else if esize == 2 {
            ((idx as u32) << 2) | 2u32
        } else if esize == 4 {
            ((idx as u32) << 3) | 4u32
        } else {
            ((idx as u32) << 4) | 8u32
        };
        a64_emit32(
            b,
            0x4e001c00u32 | (imm5 << 16) | (((rn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_umov_gpr` (src/a64emit.c:917).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_umov_gpr(b: *mut A64Buf, esize: i32, rd: i32, vn: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let imm5: u32 = if esize == 1 {
            ((idx as u32) << 1) | 1u32
        } else if esize == 2 {
            ((idx as u32) << 2) | 2u32
        } else if esize == 4 {
            ((idx as u32) << 3) | 4u32
        } else {
            ((idx as u32) << 4) | 8u32
        };
        a64_emit32(
            b,
            (if esize == 8 { 0x4e003c00u32 } else { 0x0e003c00u32 })
                | (imm5 << 16)
                | (((vn & 31) as u32) << 5)
                | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_xtl` (src/a64emit.c:923).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_xtl(b: *mut A64Buf, is_signed: i32, from: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let immh: u32 = if from == 1 {
            0x08u32
        } else if from == 2 {
            0x10u32
        } else {
            0x20u32
        };
        a64_emit32(
            b,
            (if is_signed != 0 { 0x0f00a400u32 } else { 0x2f00a400u32 })
                | (immh << 16)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_xtl2` (src/a64emit.c:928).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_xtl2(b: *mut A64Buf, is_signed: i32, from: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let immh: u32 = if from == 1 {
            0x08u32
        } else if from == 2 {
            0x10u32
        } else {
            0x20u32
        };
        a64_emit32(
            b,
            (if is_signed != 0 { 0x4f00a400u32 } else { 0x6f00a400u32 })
                | (immh << 16)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_umin` (src/a64emit.c:933).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_umin(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e206c00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_umax` (src/a64emit.c:934).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_umax(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e206400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_smin` (src/a64emit.c:935).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_smin(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e206c00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_smax` (src/a64emit.c:936).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_smax(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e206400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_mul` (src/a64emit.c:937).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_mul(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e209c00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_uqadd` (src/a64emit.c:938).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_uqadd(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e200c00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_uqsub` (src/a64emit.c:939).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_uqsub(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e202c00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_sqadd` (src/a64emit.c:940).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sqadd(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e200c00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_sqsub` (src/a64emit.c:941).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sqsub(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e202c00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_urhadd` (src/a64emit.c:942).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_urhadd(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e201400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_dup_b` (src/a64emit.c:943).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_dup_b(b: *mut A64Buf, vd: i32, vn: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e010400u32 | (((idx & 15) as u32) << 17) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_dup_h` (src/a64emit.c:944).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_dup_h(b: *mut A64Buf, vd: i32, vn: i32, idx: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e020400u32 | (((idx & 7) as u32) << 18) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_dup_gpr` (src/a64emit.c:945).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_dup_gpr(b: *mut A64Buf, esize: i32, vd: i32, rn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4e000c00u32 | ((esize as u32) << 16) | (((rn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_shl_imm` (src/a64emit.c:946).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_shl_imm(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4f005400u32 | ((((8 << esz) + sh) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_ushr_imm` (src/a64emit.c:948).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_ushr_imm(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x6f000400u32 | ((((16 << esz) - sh) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_sshr_imm` (src/a64emit.c:950).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sshr_imm(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, sh: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4f000400u32 | ((((16 << esz) - sh) as u32) << 16) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_fmadd_s` (src/a64emit.c:952).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_fmadd_s(b: *mut A64Buf, dbl: i32, neg_mul: i32, neg_add: i32, vd: i32, vn: i32, vm: i32, va: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let base: u32 = (if dbl != 0 { 0x1f400000u32 } else { 0x1f000000u32 })
            | (if neg_add != 0 { 0x00200000u32 } else { 0 })
            | (if (neg_mul ^ neg_add) != 0 { 0x00008000u32 } else { 0 });
        a64_emit32(
            b,
            base | (((vm & 31) as u32) << 16)
                | (((va & 31) as u32) << 10)
                | (((vn & 31) as u32) << 5)
                | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_fneg` (src/a64emit.c:957).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fneg(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            (if dbl != 0 { 0x6ee0f800u32 } else { 0x6ea0f800u32 }) | (((vn & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_fmla` (src/a64emit.c:958).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fmla(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x4e60cc00u32 } else { 0x4e20cc00u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_fmls` (src/a64emit.c:959).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_fmls(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if dbl != 0 { 0x4ee0cc00u32 } else { 0x4ea0cc00u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_frint_s` (src/a64emit.c:960).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_frint_s(b: *mut A64Buf, dbl: i32, mode: i32, vd: i32, vn: i32) {
    const OPC: [u32; 5] = [0x1e244000, 0x1e254000, 0x1e24c000, 0x1e25c000, 0x1e27c000];
    let base: u32 = OPC[mode as usize] | if dbl != 0 { 0x00400000u32 } else { 0 };
    // SAFETY: `b` is a valid emission buffer.
    unsafe {
        a64_emit32(b, base | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_v_frint` (src/a64emit.c:966).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_frint(b: *mut A64Buf, dbl: i32, mode: i32, vd: i32, vn: i32) {
    const OPC: [u32; 5] = [0x4e218800, 0x4e219800, 0x4ea18800, 0x4ea19800, 0x6ea19800];
    let base: u32 = OPC[mode as usize] | if dbl != 0 { 0x00400000u32 } else { 0 };
    // SAFETY: `b` is a valid emission buffer.
    unsafe {
        a64_emit32(b, base | (((vn & 31) as u32) << 5) | ((vd & 31) as u32));
    }
}

/// Port of C `a64_ldapur` (src/a64emit.c:973).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldapur(b: *mut A64Buf, size: i32, rt: i32, rn: i32, simm9: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        a64_emit32(
            b,
            0x19400000u32
                | (sz << 30)
                | (((simm9 as u32) & 0x1ffu32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_ldapurs` (src/a64emit.c:978).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_ldapurs(b: *mut A64Buf, size: i32, sf: i32, rt: i32, rn: i32, simm9: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        let opc: u32 = if size == 4 || sf != 0 { 2u32 } else { 3u32 };
        a64_emit32(
            b,
            0x19000000u32
                | (sz << 30)
                | (opc << 22)
                | (((simm9 as u32) & 0x1ffu32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_stlur` (src/a64emit.c:984).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_stlur(b: *mut A64Buf, size: i32, rt: i32, rn: i32, simm9: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let sz: u32 = ldst_size_bits(size);
        a64_emit32(
            b,
            0x19000000u32
                | (sz << 30)
                | (((simm9 as u32) & 0x1ffu32) << 12)
                | (((rn & 31) as u32) << 5)
                | ((rt & 31) as u32),
        );
    }
}

/// Port of C `a64_dmb_ishld` (src/a64emit.c:990).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_dmb_ishld(b: *mut A64Buf) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0xd50339bfu32);
    }
}

/// Port of C `a64_dmb_ishst` (src/a64emit.c:991).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_dmb_ishst(b: *mut A64Buf) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(b, 0xd5033abfu32);
    }
}

/// Port of C `a64_v_sshl` (src/a64emit.c:992).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sshl(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e204400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_ushl` (src/a64emit.c:993).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_ushl(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e204400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_umull_h` (src/a64emit.c:994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_umull_h(b: *mut A64Buf, hi: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if hi != 0 { 0x6e60c000u32 } else { 0x2e60c000u32 }, vd, vn, vm);
    }
}

/// Port of C `a64_v_smull_s` (src/a64emit.c:995).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_smull_s(b: *mut A64Buf, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x0ea0c000u32, vd, vn, vm);
    }
}

/// Port of C `a64_v_uzp` (src/a64emit.c:996).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_uzp(b: *mut A64Buf, esz: i32, two: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(
            b,
            (if two != 0 { 0x4e005800u32 } else { 0x4e001800u32 }) | ((esz as u32) << 22),
            vd,
            vn,
            vm,
        );
    }
}

/// Port of C `a64_v_trn` (src/a64emit.c:997).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_trn(b: *mut A64Buf, esz: i32, two: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(
            b,
            (if two != 0 { 0x4e006800u32 } else { 0x4e002800u32 }) | ((esz as u32) << 22),
            vd,
            vn,
            vm,
        );
    }
}

/// Port of C `a64_v_sqxtn_h` (src/a64emit.c:998).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sqxtn_h(b: *mut A64Buf, hi: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if hi != 0 { 0x4e214800u32 } else { 0x0e214800u32 }, vd, vn, 0);
    }
}

/// Port of C `a64_v_sqxtun_s` (src/a64emit.c:999).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_sqxtun_s(b: *mut A64Buf, hi: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if hi != 0 { 0x6e612800u32 } else { 0x2e612800u32 }, vd, vn, 0);
    }
}

/// Port of C `a64_v_uabd` (src/a64emit.c:1000).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_uabd(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e207400u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_uaddlp` (src/a64emit.c:1001).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_uaddlp(b: *mut A64Buf, esz: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e202800u32 | ((esz as u32) << 22), vd, vn, 0);
    }
}

/// Port of C `a64_v_abs` (src/a64emit.c:1002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_abs(b: *mut A64Buf, esz: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e20b800u32 | ((esz as u32) << 22), vd, vn, 0);
    }
}

/// Port of C `a64_v_neg` (src/a64emit.c:1003).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_neg(b: *mut A64Buf, esz: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x6e20b800u32 | ((esz as u32) << 22), vd, vn, 0);
    }
}

/// Port of C `a64_v_cmeq0` (src/a64emit.c:1004).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_cmeq0(b: *mut A64Buf, esz: i32, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e209800u32 | ((esz as u32) << 22), vd, vn, 0);
    }
}

/// Port of C `a64_v_addp` (src/a64emit.c:1005).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_addp(b: *mut A64Buf, esz: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e20bc00u32 | ((esz as u32) << 22), vd, vn, vm);
    }
}

/// Port of C `a64_v_movi_s_lsl24` (src/a64emit.c:1006).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_movi_s_lsl24(b: *mut A64Buf, vd: i32, imm8: u32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        a64_emit32(
            b,
            0x4f006400u32 | ((((imm8 >> 5) & 7) as u32) << 16) | (((imm8 & 31) as u32) << 5) | ((vd & 31) as u32),
        );
    }
}

/// Port of C `a64_v_scvtf_2d` (src/a64emit.c:1010).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_scvtf_2d(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e61d800u32, vd, vn, 0);
    }
}

/// Port of C `a64_v_addv_4s` (src/a64emit.c:1011).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_addv_4s(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4eb1b800u32, vd, vn, 0);
    }
}

/// Port of C `a64_addp_d` (src/a64emit.c:1012).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_addp_d(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x5ef1b800u32, vd, vn, 0);
    }
}

/// Port of C `a64_crc32c` (src/a64emit.c:1013).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_crc32c(b: *mut A64Buf, size: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        let base: u32 = if size == 1 {
            0x1ac05000u32
        } else if size == 2 {
            0x1ac05400u32
        } else if size == 4 {
            0x1ac05800u32
        } else {
            0x9ac05c00u32
        };
        a64_emit32(
            b,
            base | (((rm & 31) as u32) << 16) | (((rn & 31) as u32) << 5) | ((rd & 31) as u32),
        );
    }
}

/// Port of C `a64_aese` (src/a64emit.c:1018).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_aese(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e284800u32, vd, vn, 0);
    }
}

/// Port of C `a64_aesd` (src/a64emit.c:1019).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_aesd(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e285800u32, vd, vn, 0);
    }
}

/// Port of C `a64_aesmc` (src/a64emit.c:1020).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_aesmc(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e286800u32, vd, vn, 0);
    }
}

/// Port of C `a64_aesimc` (src/a64emit.c:1021).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_aesimc(b: *mut A64Buf, vd: i32, vn: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, 0x4e287800u32, vd, vn, 0);
    }
}

/// Port of C `a64_v_pmull_d` (src/a64emit.c:1022).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn a64_v_pmull_d(b: *mut A64Buf, hi: i32, vd: i32, vn: i32, vm: i32) {
    // SAFETY: `b` is a valid emission buffer, as the caller of this encoder guarantees.
    unsafe {
        v3(b, if hi != 0 { 0x4ee0e000u32 } else { 0x0ee0e000u32 }, vd, vn, vm);
    }
}

unsafe extern "C" {
    /// `sys_icache_invalidate(3)`.
    fn sys_icache_invalidate(start: *mut core::ffi::c_void, len: usize);
}

/// The instruction cache made to see words just written at `start` (C `sys_icache_invalidate`).
///
/// # Safety
///
/// `start..start + len` mapped.
pub unsafe fn icache_invalidate<T>(start: *const T, len: usize) {
    // SAFETY: per the contract.
    unsafe { sys_icache_invalidate(start.cast_mut().cast(), len) };
}

/// Writes to MAP_JIT memory allowed (false) or not (true) on the calling thread (C `pthread_jit_write_protect_np`).
pub fn jit_write_protect(on: bool) {
    // SAFETY: pthread_jit_write_protect_np(3) changes only the calling thread's view.
    unsafe { libc::pthread_jit_write_protect_np(i32::from(on)) };
}
