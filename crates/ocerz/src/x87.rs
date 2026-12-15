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

/// C `X87_IE` (src/x87.c:83).
const X87_IE: u64 = 0x0001u64;

/// C `X87_ZE` (src/x87.c:84).
const X87_ZE: u64 = 0x0004u64;

/// C `X87_OE` (src/x87.c:85).
const X87_OE: u64 = 0x0008u64;

/// C `X87_UE` (src/x87.c:86).
const X87_UE: u64 = 0x0010u64;

/// C `X87_PE` (src/x87.c:87).
const X87_PE: u64 = 0x0020u64;

/// C `X87_FLAGS` (src/x87.c:88).
const X87_FLAGS: u64 = X87_IE | X87_ZE | X87_OE | X87_UE | X87_PE;

/// C `X87_C0` (src/x87.c:89).
const X87_C0: u64 = 0x0100u64;

/// C `X87_C1` (src/x87.c:90).
const X87_C1: u64 = 0x0200u64;

/// C `X87_C2` (src/x87.c:91).
const X87_C2: u64 = 0x0400u64;

/// C `X87_C3` (src/x87.c:92).
const X87_C3: u64 = 0x4000u64;

/// C `X87_CC` (src/x87.c:93).
const X87_CC: u64 = X87_C0 | X87_C1 | X87_C2 | X87_C3;

/// C `DBL_SIGN` (src/x87.c:95).
const DBL_SIGN: u64 = 0x8000000000000000u64;

// TODO(port): C macro DBL_EXP = 0x7ff0000000000000ull (src/x87.c:96)

// TODO(port): C macro DBL_FRAC = 0x000fffffffffffffull (src/x87.c:97)

/// C `DBL_QUIET` (src/x87.c:98).
const DBL_QUIET: u64 = 0x0008000000000000u64;

// TODO(port): C macro X87_DEFAULT_NAN = 0xfff8000000000000ull (src/x87.c:99)

/// Port of C `dbits` (src/x87.c:103).
fn dbits(d: f64) -> u64 {
    todo!("port dbits")
}

/// Port of C `bitsd` (src/x87.c:110).
fn bitsd(u: u64) -> f64 {
    todo!("port bitsd")
}

/// Port of C `is_nan_bits` (src/x87.c:117).
fn is_nan_bits(u: u64) -> i32 {
    todo!("port is_nan_bits")
}

/// Port of C `is_snan` (src/x87.c:122).
fn is_snan(d: f64) -> i32 {
    todo!("port is_snan")
}

/// Port of C `quieted` (src/x87.c:128).
fn quieted(d: f64) -> f64 {
    todo!("port quieted")
}

/// Port of C `nan1` (src/x87.c:133).
fn nan1(a: f64) -> f64 {
    todo!("port nan1")
}

/// Port of C `nan2` (src/x87.c:138).
fn nan2(a: f64, b: f64) -> f64 {
    todo!("port nan2")
}

/// C `X87Env` (x87.c:159).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct X87Env {
    pub fpcr: u64,
    pub fpsr: u64,
    pub want: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(X87Env, fpcr) == 0);
    assert!(core::mem::offset_of!(X87Env, fpsr) == 8);
    assert!(core::mem::offset_of!(X87Env, want) == 16);
    assert!(core::mem::size_of::<X87Env>() == 24);
    assert!(core::mem::align_of::<X87Env>() == 8);
};

impl Default for X87Env {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `FPCR_FIZ` (src/x87.c:163).
const FPCR_FIZ: u64 = 0x1u64;

/// C `FPCR_RMODE` (src/x87.c:164).
const FPCR_RMODE: u64 = 3u64 << 22u64;

/// C `FPCR_FZ` (src/x87.c:165).
const FPCR_FZ: u64 = 1u64 << 24u64;

/// C `FPCR_DN` (src/x87.c:166).
const FPCR_DN: u64 = 1u64 << 25u64;

/// Port of C `env_enter` (src/x87.c:168).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn env_enter(cpu: *const Cpu) -> X87Env {
    todo!("port env_enter")
}

/// Port of C `env_leave` (src/x87.c:181).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn env_leave(cpu: *mut Cpu, e: X87Env, keep: u32) {
    todo!("port env_leave")
}

/// Port of C `pc_round` (src/x87.c:197).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pc_round(cpu: *const Cpu, r: f64) -> f64 {
    todo!("port pc_round")
}

/// Port of C `f80_to_dbits` (src/x87.c:208).
fn f80_to_dbits(mant: u64, se: u32) -> u64 {
    todo!("port f80_to_dbits")
}

/// Port of C `int_to_f80` (src/x87.c:249).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn int_to_f80(x: i64, mant: *mut u64, se: *mut u16) {
    todo!("port int_to_f80")
}

/// Port of C `f80_to_int` (src/x87.c:266).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn f80_to_int(mant: u64, se: u32, rc: i32, out: *mut i64, inexact: *mut i32) -> i32 {
    todo!("port f80_to_int")
}

/// Port of C `f80_class` (src/x87.c:315).
fn f80_class(mant: u64, se: u32) -> u32 {
    todo!("port f80_class")
}

/// Port of C `phys` (src/x87.c:329).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn phys(cpu: *const Cpu, i: i32) -> i32 {
    todo!("port phys")
}

/// Port of C `st` (src/x87.c:334).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn st(cpu: *const Cpu, i: i32) -> f64 {
    todo!("port st")
}

/// Port of C `set_st` (src/x87.c:339).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_st(cpu: *mut Cpu, i: i32, v: f64) {
    todo!("port set_st")
}

/// Port of C `image_ok` (src/x87.c:347).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn image_ok(cpu: *const Cpu, p: i32) -> i32 {
    todo!("port image_ok")
}

/// Port of C `set_phys_image` (src/x87.c:352).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_phys_image(cpu: *mut Cpu, p: i32, mant: u64, se: u16) {
    todo!("port set_phys_image")
}

/// Port of C `push_slot` (src/x87.c:360).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn push_slot(cpu: *mut Cpu) {
    todo!("port push_slot")
}

/// Port of C `push_d` (src/x87.c:367).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn push_d(cpu: *mut Cpu, v: f64) {
    todo!("port push_d")
}

/// Port of C `push_image` (src/x87.c:373).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn push_image(cpu: *mut Cpu, mant: u64, se: u16) {
    todo!("port push_image")
}

/// Port of C `push_i` (src/x87.c:379).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn push_i(cpu: *mut Cpu, x: i64) {
    todo!("port push_i")
}

/// Port of C `pop` (src/x87.c:387).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pop(cpu: *mut Cpu) {
    todo!("port pop")
}

/// Port of C `copy_st` (src/x87.c:393).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn copy_st(cpu: *mut Cpu, dst: i32, src: i32) {
    todo!("port copy_st")
}

/// Port of C `exchange` (src/x87.c:405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn exchange(cpu: *mut Cpu, i: i32) {
    todo!("port exchange")
}

/// Port of C `ocerz_x87_fsw` (src/x87.c:424).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn x87_fsw(cpu: *const Cpu) -> u16 {
    todo!("port ocerz_x87_fsw")
}

/// Port of C `set_cc` (src/x87.c:429).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_cc(cpu: *mut Cpu, cc: u32) {
    todo!("port set_cc")
}

/// Port of C `ocerz_x87_push` (src/x87.c:434).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn x87_push(cpu: *mut Cpu, v: f64) {
    todo!("port ocerz_x87_push")
}

/// Port of C `ocerz_x87_reset` (src/x87.c:439).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn x87_reset(cpu: *mut Cpu) {
    todo!("port ocerz_x87_reset")
}

/// Port of C `ocerz_x87_to_f80` (src/x87.c:447).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn x87_to_f80(cpu: *const Cpu, p: i32, out: [u8; 10]) {
    todo!("port ocerz_x87_to_f80")
}

/// Port of C `ocerz_x87_from_f80` (src/x87.c:481).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn x87_from_f80(cpu: *mut Cpu, p: i32, in_: [u8; 10]) {
    todo!("port ocerz_x87_from_f80")
}

/// Port of C `ocerz_x87_f80_dbits` (src/x87.c:488).
pub fn x87_f80_dbits(mant: u64, se: u32) -> u64 {
    todo!("port ocerz_x87_f80_dbits")
}

/// Port of C `load_real` (src/x87.c:495).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn load_real(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> f64 {
    todo!("port load_real")
}

/// Port of C `load_int` (src/x87.c:515).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn load_int(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> i64 {
    todo!("port load_int")
}

/// Port of C `store_real` (src/x87.c:520).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn store_real(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) {
    todo!("port store_real")
}

/// Port of C `round_rc` (src/x87.c:548).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn round_rc(cpu: *mut Cpu, v: f64) -> f64 {
    todo!("port round_rc")
}

/// Port of C `st0_to_int` (src/x87.c:557).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn st0_to_int(cpu: *mut Cpu, rc: i32, out: *mut i64, inexact: *mut i32) -> i32 {
    todo!("port st0_to_int")
}

/// Port of C `store_int` (src/x87.c:574).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn store_int(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, truncate: i32) {
    todo!("port store_int")
}

/// Port of C `fbld` (src/x87.c:602).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fbld(cpu: *mut Cpu, ea: u64) {
    todo!("port fbld")
}

/// Port of C `fbstp` (src/x87.c:619).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fbstp(cpu: *mut Cpu, ea: u64) {
    todo!("port fbstp")
}

/// C `X87_ADD` (src/x87.c).
const X87_ADD: i64 = 0;

/// C `X87_SUB` (src/x87.c).
const X87_SUB: i64 = 1;

/// C `X87_MUL` (src/x87.c).
const X87_MUL: i64 = 2;

/// C `X87_DIV` (src/x87.c).
const X87_DIV: i64 = 3;

/// Port of C `binop` (src/x87.c:652).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn binop(cpu: *mut Cpu, kind: i32, a: f64, b: f64) -> f64 {
    todo!("port binop")
}

/// Port of C `arith` (src/x87.c:668).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn arith(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port arith")
}

/// Port of C `fcom` (src/x87.c:717).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fcom(cpu: *mut Cpu, a: f64, b: f64, quiet: i32) {
    todo!("port fcom")
}

/// Port of C `fcomi` (src/x87.c:732).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fcomi(cpu: *mut Cpu, a: f64, b: f64, quiet: i32) {
    todo!("port fcomi")
}

/// Port of C `st_operand` (src/x87.c:748).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn st_operand(insn: *const X86Insn) -> i32 {
    todo!("port st_operand")
}

/// Port of C `compare` (src/x87.c:757).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn compare(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port compare")
}

/// Port of C `fxam` (src/x87.c:795).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fxam(cpu: *mut Cpu) {
    todo!("port fxam")
}

/// Port of C `out_of_range` (src/x87.c:817).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn out_of_range(cpu: *mut Cpu, v: f64) -> i32 {
    todo!("port out_of_range")
}

/// Port of C `fprem` (src/x87.c:827).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fprem(cpu: *mut Cpu, ieee: i32) {
    todo!("port fprem")
}

/// Port of C `fxtract` (src/x87.c:866).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fxtract(cpu: *mut Cpu) {
    todo!("port fxtract")
}

/// Port of C `fscale` (src/x87.c:889).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fscale(cpu: *mut Cpu) {
    todo!("port fscale")
}

/// Port of C `transcendental` (src/x87.c:917).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn transcendental(cpu: *mut Cpu, op: i32) -> i32 {
    todo!("port transcendental")
}

/// Port of C `tag_of` (src/x87.c:984).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn tag_of(cpu: *const Cpu, p: i32) -> u32 {
    todo!("port tag_of")
}

/// Port of C `full_tags` (src/x87.c:1000).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn full_tags(cpu: *const Cpu) -> u16 {
    todo!("port full_tags")
}

/// Port of C `store_env` (src/x87.c:1008).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn store_env(cpu: *mut Cpu, ea: u64, image16: i32) {
    todo!("port store_env")
}

/// Port of C `load_env` (src/x87.c:1027).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn load_env(cpu: *mut Cpu, ea: u64, image16: i32) {
    todo!("port load_env")
}

/// Port of C `ocerz_x87_fxsave` (src/x87.c:1042).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn x87_fxsave(cpu: *const Cpu, ea: u64) {
    todo!("port ocerz_x87_fxsave")
}

/// Port of C `ocerz_x87_fxrstor` (src/x87.c:1058).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn x87_fxrstor(cpu: *mut Cpu, ea: u64) {
    todo!("port ocerz_x87_fxrstor")
}

/// Port of C `fnsave` (src/x87.c:1071).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fnsave(cpu: *mut Cpu, ea: u64, image16: i32) {
    todo!("port fnsave")
}

/// Port of C `frstor` (src/x87.c:1083).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn frstor(cpu: *mut Cpu, ea: u64, image16: i32) {
    todo!("port frstor")
}

/// Port of C `ocerz_x87_exec` (src/x87.c:1096).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn x87_exec(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ocerz_x87_exec")
}
