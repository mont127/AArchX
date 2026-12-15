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
//! ([1:0] element format, [3:2] aggregation, [5:4] polarity, [6] index/mask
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
use crate::decode::X86Insn;
use crate::decode::X86Operand;
use crate::types::Vec128;
use crate::vm::Vm;

// TODO(port): C function-like macro `OP` at src/interp_sse.c:32

/// C `vec` (interp_sse.c:34).
#[repr(C)]
#[derive(Clone, Copy)]
pub union Vec {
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
    assert!(core::mem::offset_of!(Vec, q) == 0);
    assert!(core::mem::offset_of!(Vec, f) == 0);
    assert!(core::mem::offset_of!(Vec, d) == 0);
    assert!(core::mem::offset_of!(Vec, i8) == 0);
    assert!(core::mem::offset_of!(Vec, u8) == 0);
    assert!(core::mem::offset_of!(Vec, i16) == 0);
    assert!(core::mem::offset_of!(Vec, u16) == 0);
    assert!(core::mem::offset_of!(Vec, i32) == 0);
    assert!(core::mem::offset_of!(Vec, u32) == 0);
    assert!(core::mem::offset_of!(Vec, i64) == 0);
    assert!(core::mem::offset_of!(Vec, u64) == 0);
    assert!(core::mem::size_of::<Vec>() == 16);
    assert!(core::mem::align_of::<Vec>() == 8);
};

impl Default for Vec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `vec_of` (src/interp_sse.c:48).
fn vec_of(q: Vec128) -> Vec {
    todo!("port vec_of")
}

/// Port of C `vec_read` (src/interp_sse.c:55).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vec_read(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> Vec {
    todo!("port vec_read")
}

/// Port of C `vec_write` (src/interp_sse.c:60).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vec_write(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, v: Vec) {
    todo!("port vec_write")
}

/// Port of C `src1_of` (src/interp_sse.c:65).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn src1_of(cpu: *mut Cpu, insn: *const X86Insn, d: *const X86Operand) -> Vec {
    todo!("port src1_of")
}

/// Port of C `f2bits` (src/interp_sse.c:70).
fn f2bits(f: f32) -> u32 {
    todo!("port f2bits")
}

/// Port of C `d2bits` (src/interp_sse.c:77).
fn d2bits(d: f64) -> u64 {
    todo!("port d2bits")
}

/// Port of C `sat_s8` (src/interp_sse.c:84).
fn sat_s8(v: i32) -> i8 {
    todo!("port sat_s8")
}

/// Port of C `sat_u8` (src/interp_sse.c:93).
fn sat_u8(v: i32) -> u8 {
    todo!("port sat_u8")
}

/// Port of C `sat_s16` (src/interp_sse.c:102).
fn sat_s16(v: i32) -> i16 {
    todo!("port sat_s16")
}

/// Port of C `sat_u16` (src/interp_sse.c:111).
fn sat_u16(v: i32) -> u16 {
    todo!("port sat_u16")
}

/// Port of C `minf_x86` (src/interp_sse.c:120).
fn minf_x86(a: f32, b: f32) -> f32 {
    todo!("port minf_x86")
}

/// Port of C `maxf_x86` (src/interp_sse.c:125).
fn maxf_x86(a: f32, b: f32) -> f32 {
    todo!("port maxf_x86")
}

/// Port of C `mind_x86` (src/interp_sse.c:130).
fn mind_x86(a: f64, b: f64) -> f64 {
    todo!("port mind_x86")
}

/// Port of C `maxd_x86` (src/interp_sse.c:135).
fn maxd_x86(a: f64, b: f64) -> f64 {
    todo!("port maxd_x86")
}

/// Port of C `cmp_pred_f` (src/interp_sse.c:140).
fn cmp_pred_f(a: f32, b: f32, pred: i32) -> i32 {
    todo!("port cmp_pred_f")
}

/// Port of C `cmp_pred_d` (src/interp_sse.c:163).
fn cmp_pred_d(a: f64, b: f64, pred: i32) -> i32 {
    todo!("port cmp_pred_d")
}

/// Port of C `set_comis_flags` (src/interp_sse.c:186).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_comis_flags(cpu: *mut Cpu, unord: i32, lt: i32, eq: i32) {
    todo!("port set_comis_flags")
}

/// Port of C `cvt_f2i32` (src/interp_sse.c:202).
fn cvt_f2i32(f: f32, trunc_mode: i32) -> i32 {
    todo!("port cvt_f2i32")
}

/// Port of C `cvt_f2i64` (src/interp_sse.c:209).
fn cvt_f2i64(f: f32, trunc_mode: i32) -> i64 {
    todo!("port cvt_f2i64")
}

/// Port of C `cvt_d2i32` (src/interp_sse.c:216).
fn cvt_d2i32(d: f64, trunc_mode: i32) -> i32 {
    todo!("port cvt_d2i32")
}

/// Port of C `cvt_d2i64` (src/interp_sse.c:223).
fn cvt_d2i64(d: f64, trunc_mode: i32) -> i64 {
    todo!("port cvt_d2i64")
}

/// Port of C `round_imm_f` (src/interp_sse.c:230).
fn round_imm_f(f: f32, imm: i32) -> f32 {
    todo!("port round_imm_f")
}

/// Port of C `round_imm_d` (src/interp_sse.c:242).
fn round_imm_d(d: f64, imm: i32) -> f64 {
    todo!("port round_imm_d")
}

/// Port of C `do_moves` (src/interp_sse.c:254).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_moves(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_moves")
}

/// Port of C `fixnan_d` (src/interp_sse.c:412).
fn fixnan_d(a: f64, b: f64, res: f64) -> f64 {
    todo!("port fixnan_d")
}

/// Port of C `fixnan_f` (src/interp_sse.c:430).
fn fixnan_f(a: f32, b: f32, res: f32) -> f32 {
    todo!("port fixnan_f")
}

/// Port of C `do_fp_arith` (src/interp_sse.c:448).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_fp_arith(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_fp_arith")
}

/// Port of C `do_logic` (src/interp_sse.c:528).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_logic(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_logic")
}

/// Port of C `do_cmpfp` (src/interp_sse.c:555).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_cmpfp(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_cmpfp")
}

/// Port of C `do_comis` (src/interp_sse.c:585).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_comis(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_comis")
}

/// Port of C `do_pcmp` (src/interp_sse.c:605).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_pcmp(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_pcmp")
}

/// Port of C `do_convert` (src/interp_sse.c:628).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_convert(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_convert")
}

/// Port of C `do_int_arith` (src/interp_sse.c:747).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_int_arith(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_int_arith")
}

/// Port of C `do_pack_shuffle` (src/interp_sse.c:868).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_pack_shuffle(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_pack_shuffle")
}

/// Port of C `shift_count` (src/interp_sse.c:985).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn shift_count(cpu: *mut Cpu, insn: *const X86Insn) -> u32 {
    todo!("port shift_count")
}

/// Port of C `do_shift` (src/interp_sse.c:994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_shift(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_shift")
}

/// Port of C `do_insert_extract` (src/interp_sse.c:1050).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_insert_extract(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_insert_extract")
}

/// Port of C `str_elem` (src/interp_sse.c:1178).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn str_elem(v: *const Vec, i: i32, words: i32, sgn: i32, out: *mut i32) -> i32 {
    todo!("port str_elem")
}

/// Port of C `str_implicit_len` (src/interp_sse.c:1187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn str_implicit_len(v: *const Vec, n: i32, words: i32, sgn: i32) -> i32 {
    todo!("port str_implicit_len")
}

/// Port of C `do_pcmpstr` (src/interp_sse.c:1196).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_pcmpstr(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_pcmpstr")
}

/// Port of C `do_sse41_misc` (src/interp_sse.c:1310).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_sse41_misc(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_sse41_misc")
}

/// Port of C `do_ptest_blend` (src/interp_sse.c:1368).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_ptest_blend(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_ptest_blend")
}

/// Port of C `do_pmovx` (src/interp_sse.c:1457).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_pmovx(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_pmovx")
}

/// Port of C `do_round` (src/interp_sse.c:1498).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_round(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_round")
}

// TODO(port): initializer at src/interp_sse.c:1533
/// C `static const uint8_t[256] aes_sbox` (src/interp_sse.c:1533).
static AES_SBOX: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/interp_sse.c:1552
/// C `static const uint8_t[256] aes_isbox` (src/interp_sse.c:1552).
static AES_ISBOX: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/interp_sse.c:1571
/// C `static const uint8_t[16] aes_shift_fwd` (src/interp_sse.c:1571).
static AES_SHIFT_FWD: crate::util::RacyCell<[u8; 16]> =
    // SAFETY: all-zero bytes are a valid `[u8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/interp_sse.c:1572
/// C `static const uint8_t[16] aes_shift_inv` (src/interp_sse.c:1572).
static AES_SHIFT_INV: crate::util::RacyCell<[u8; 16]> =
    // SAFETY: all-zero bytes are a valid `[u8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `aes_xtime` (src/interp_sse.c:1574).
fn aes_xtime(a: u8) -> u8 {
    todo!("port aes_xtime")
}

/// Port of C `aes_gmul` (src/interp_sse.c:1579).
fn aes_gmul(a: u8, b: u8) -> u8 {
    todo!("port aes_gmul")
}

/// Port of C `aes_subbytes` (src/interp_sse.c:1591).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn aes_subbytes(s: Vec, box_: *const u8) -> Vec {
    todo!("port aes_subbytes")
}

/// Port of C `aes_shiftrows` (src/interp_sse.c:1599).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn aes_shiftrows(s: Vec, perm: *const u8) -> Vec {
    todo!("port aes_shiftrows")
}

/// Port of C `aes_mixcolumns` (src/interp_sse.c:1607).
fn aes_mixcolumns(s: Vec) -> Vec {
    todo!("port aes_mixcolumns")
}

/// Port of C `aes_invmixcolumns` (src/interp_sse.c:1620).
fn aes_invmixcolumns(s: Vec) -> Vec {
    todo!("port aes_invmixcolumns")
}

/// Port of C `aes_subword` (src/interp_sse.c:1633).
fn aes_subword(w: u32) -> u32 {
    todo!("port aes_subword")
}

/// Port of C `aes_rotr8` (src/interp_sse.c:1641).
fn aes_rotr8(w: u32) -> u32 {
    todo!("port aes_rotr8")
}

/// Port of C `do_aes` (src/interp_sse.c:1646).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_aes(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_aes")
}

/// Port of C `do_pclmul` (src/interp_sse.c:1696).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_pclmul(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_pclmul")
}

/// Port of C `sse_exec` (src/interp_sse.c:1721).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sse_exec(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port sse_exec")
}

/// Port of C `f2h` (src/interp_sse.c:1848).
fn f2h(f: f32) -> u16 {
    todo!("port f2h")
}

/// Port of C `h2f` (src/interp_sse.c:1872).
fn h2f(h: u16) -> f32 {
    todo!("port h2f")
}

/// Port of C `mem_read16` (src/interp_sse.c:1887).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mem_read16(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, off: i32) -> Vec128 {
    todo!("port mem_read16")
}

/// Port of C `mem_write16` (src/interp_sse.c:1892).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mem_write16(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, off: i32, v: Vec128) {
    todo!("port mem_write16")
}

/// Port of C `read256` (src/interp_sse.c:1897).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read256(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, lo: *mut Vec, hi: *mut Vec) {
    todo!("port read256")
}

/// Port of C `write_ymm` (src/interp_sse.c:1902).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn write_ymm(cpu: *mut Cpu, reg: i32, lo: Vec, hi: Vec) {
    todo!("port write_ymm")
}

/// Port of C `write_xmm_zero_hi` (src/interp_sse.c:1903).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn write_xmm_zero_hi(cpu: *mut Cpu, reg: i32, v: Vec) {
    todo!("port write_xmm_zero_hi")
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
/// Pointer arguments follow the C function's contract.
unsafe fn reg256(cpu: *const Cpu, reg: i32) -> W256 {
    todo!("port reg256")
}

/// Port of C `src256` (src/interp_sse.c:1921).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn src256(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, l: i32) -> W256 {
    todo!("port src256")
}

/// Port of C `put256` (src/interp_sse.c:1934).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn put256(cpu: *mut Cpu, reg: i32, l: i32, w: *const W256) {
    todo!("port put256")
}

/// Port of C `do_avx_only` (src/interp_sse.c:1944).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_avx_only(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_avx_only")
}

/// Port of C `do_avx256_cross` (src/interp_sse.c:2156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_avx256_cross(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_avx256_cross")
}

/// Port of C `fma_elem_d` (src/interp_sse.c:2237).
fn fma_elem_d(a: f64, b: f64, c: f64, negmul: i32, negadd: i32) -> f64 {
    todo!("port fma_elem_d")
}

/// Port of C `fma_elem_f` (src/interp_sse.c:2246).
fn fma_elem_f(a: f32, b: f32, c: f32, negmul: i32, negadd: i32) -> f32 {
    todo!("port fma_elem_f")
}

/// Port of C `do_fma` (src/interp_sse.c:2255).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn do_fma(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port do_fma")
}

/// Port of C `vex_lig` (src/interp_sse.c:2299).
fn vex_lig(op: i32) -> i32 {
    todo!("port vex_lig")
}

/// Port of C `vex_writes_xmm_dst` (src/interp_sse.c:2317).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vex_writes_xmm_dst(insn: *const X86Insn) -> i32 {
    todo!("port vex_writes_xmm_dst")
}

/// Port of C `vex_is_shift` (src/interp_sse.c:2329).
fn vex_is_shift(op: i32) -> i32 {
    todo!("port vex_is_shift")
}

/// Port of C `mmx_packs_halves` (src/interp_sse.c:2341).
fn mmx_packs_halves(op: i32) -> i32 {
    todo!("port mmx_packs_halves")
}

/// Port of C `mmx_read` (src/interp_sse.c:2353).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mmx_read(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> u64 {
    todo!("port mmx_read")
}

/// Port of C `mmx_exec` (src/interp_sse.c:2362).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mmx_exec(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port mmx_exec")
}

/// Port of C `ocerz_interp_sse` (src/interp_sse.c:2470).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn interp_sse(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ocerz_interp_sse")
}
