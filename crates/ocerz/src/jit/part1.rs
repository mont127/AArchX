//! Lines 1-5567 of the C file `src/jit.c`, part 1 of 6 of [`super`].
//!
//! Items here are visible to the other parts through `super::*`.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::a64emit::A64Buf;
use crate::cpu::Cpu;
use crate::decode::X86Insn;
use crate::decode::X86Operand;
use crate::vm::Vm;

/// C `JIT_CODE_BYTES_DEFAULT` (src/jit.c:883).
pub(super) const JIT_CODE_BYTES_DEFAULT: u64 = 1024u64 << 20u64;

/// Port of C `jit_code_bytes` (src/jit.c:885).
pub(super) fn jit_code_bytes() -> usize {
    todo!("port jit_code_bytes")
}

/// C `JIT_HASH_BITS` (src/jit.c:901).
pub(super) const JIT_HASH_BITS: u64 = 20u64;

/// C `JIT_HASH_SIZE` (src/jit.c:902).
pub(super) const JIT_HASH_SIZE: u64 = 1u64 << JIT_HASH_BITS;

/// C `JIT_HASH_MASK` (src/jit.c:903).
pub(super) const JIT_HASH_MASK: u64 = JIT_HASH_SIZE - 1u64;

/// C `JIT_MAX_BLOCK_INSNS` (src/jit.c:904).
pub(super) const JIT_MAX_BLOCK_INSNS: u64 = 256u64;

/// C `JIT_KEY_M32` (src/jit.c:906).
pub(super) const JIT_KEY_M32: u64 = 1u64 << 63u64;

/// C `JIT_KEY_PLAIN` (src/jit.c:908).
pub(super) const JIT_KEY_PLAIN: u64 = 1u64 << 61u64;

/// C `static int g_sr` (src/jit.c:910).
pub(super) static G_SR: AtomicI32 = AtomicI32::new(0);

thread_local! {
    /// C `static __thread uint64_t t_sr_kbit` (src/jit.c:911).
    pub(super) static T_SR_KBIT: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

/// Port of C `sr_kbit` (src/jit.c:912).
pub(super) fn sr_kbit() -> u64 {
    todo!("port sr_kbit")
}

/// Port of C `jit_key_m` (src/jit.c:913).
pub(super) fn jit_key_m(rip: u64, mode32: i32, kbit: u64) -> u64 {
    todo!("port jit_key_m")
}

/// Port of C `jit_key` (src/jit.c:917).
pub(super) fn jit_key(rip: u64, mode32: i32) -> u64 {
    todo!("port jit_key")
}

/// Port of C `jit_key_rip` (src/jit.c:921).
pub(super) fn jit_key_rip(key: u64) -> u64 {
    todo!("port jit_key_rip")
}

/// Port of C `jit_key_mode32` (src/jit.c:922).
pub(super) fn jit_key_mode32(key: u64) -> i32 {
    todo!("port jit_key_mode32")
}

/// C `JFF_NONE` (src/jit.c).
pub(super) const JFF_NONE: i64 = 0;

/// C `JFF_LOGIC_RESULT` (src/jit.c).
pub(super) const JFF_LOGIC_RESULT: i64 = 1;

/// C `JFF_ADD_RESULT_SRC` (src/jit.c).
pub(super) const JFF_ADD_RESULT_SRC: i64 = 2;

/// C `JFF_ADD_INC_RESULT_SRC` (src/jit.c).
pub(super) const JFF_ADD_INC_RESULT_SRC: i64 = 3;

/// C `JFF_SUB_RESULT_SRC` (src/jit.c).
pub(super) const JFF_SUB_RESULT_SRC: i64 = 4;

/// C `JFF_CMP_OPS` (src/jit.c).
pub(super) const JFF_CMP_OPS: i64 = 5;

/// C `JFF_TEST_OPS` (src/jit.c).
pub(super) const JFF_TEST_OPS: i64 = 6;

/// C `JFF_NEG_RESULT` (src/jit.c).
pub(super) const JFF_NEG_RESULT: i64 = 7;

/// C `JFF_INC_CF0` (src/jit.c).
pub(super) const JFF_INC_CF0: i64 = 8;

/// C `JFF_DEC_CF0` (src/jit.c).
pub(super) const JFF_DEC_CF0: i64 = 9;

/// C `JitFaultFlagRecipe` (jit.c:939).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitFaultFlagRecipe {
    pub kind: u8,
    pub producer: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(JitFaultFlagRecipe, kind) == 0);
    assert!(core::mem::offset_of!(JitFaultFlagRecipe, producer) == 1);
    assert!(core::mem::size_of::<JitFaultFlagRecipe>() == 2);
    assert!(core::mem::align_of::<JitFaultFlagRecipe>() == 1);
};

impl Default for JitFaultFlagRecipe {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `JitProf` (jit.c:944).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitProf {
    pub taken: u32,
    pub ft: u32,
    pub ft_site: *mut u32,
    pub tk_trip: *mut u32,
    pub windows: u8,
    pub prev: u8,
    pub rearms: u8,
    pub ft_word: u32,
    pub tk_word: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(JitProf, taken) == 0);
    assert!(core::mem::offset_of!(JitProf, ft) == 4);
    assert!(core::mem::offset_of!(JitProf, ft_site) == 8);
    assert!(core::mem::offset_of!(JitProf, tk_trip) == 16);
    assert!(core::mem::offset_of!(JitProf, windows) == 24);
    assert!(core::mem::offset_of!(JitProf, prev) == 25);
    assert!(core::mem::offset_of!(JitProf, rearms) == 26);
    assert!(core::mem::offset_of!(JitProf, ft_word) == 28);
    assert!(core::mem::offset_of!(JitProf, tk_word) == 32);
    assert!(core::mem::size_of::<JitProf>() == 40);
    assert!(core::mem::align_of::<JitProf>() == 8);
};

impl Default for JitProf {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `JIT_MAX_EDGES` (src/jit.c:952).
pub(super) const JIT_MAX_EDGES: u64 = 8u64;

/// C `JitInsnRef` (jit.c:954).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitInsnRef {
    pub rip: u64,
    pub op: u16,
    pub len: u8,
    pub flags: u8,
    pub keep: u16,
    pub pad: u16,
}

const _: () = {
    assert!(core::mem::offset_of!(JitInsnRef, rip) == 0);
    assert!(core::mem::offset_of!(JitInsnRef, op) == 8);
    assert!(core::mem::offset_of!(JitInsnRef, len) == 10);
    assert!(core::mem::offset_of!(JitInsnRef, flags) == 11);
    assert!(core::mem::offset_of!(JitInsnRef, keep) == 12);
    assert!(core::mem::offset_of!(JitInsnRef, pad) == 14);
    assert!(core::mem::size_of::<JitInsnRef>() == 16);
    assert!(core::mem::align_of::<JitInsnRef>() == 8);
};

impl Default for JitInsnRef {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `JitLaneRec` (jit.c:963).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitLaneRec {
    pub off: u32,
    pub dirty: u16,
    pub l0: [u8; 16],
    pub yc: [u8; 16],
}

const _: () = {
    assert!(core::mem::offset_of!(JitLaneRec, off) == 0);
    assert!(core::mem::offset_of!(JitLaneRec, dirty) == 4);
    assert!(core::mem::offset_of!(JitLaneRec, l0) == 6);
    assert!(core::mem::offset_of!(JitLaneRec, yc) == 22);
    assert!(core::mem::size_of::<JitLaneRec>() == 40);
    assert!(core::mem::align_of::<JitLaneRec>() == 4);
};

impl Default for JitLaneRec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `JitLayout` (jit.c:964).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitLayout {
    pub caller: *mut JitBlock,
    pub child: *mut JitBlock,
    pub h: *mut u32,
    pub r: u32,
    pub hits: u32,
    pub edge: u8,
    pub placed: u8,
    pub rip: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(JitLayout, caller) == 0);
    assert!(core::mem::offset_of!(JitLayout, child) == 8);
    assert!(core::mem::offset_of!(JitLayout, h) == 16);
    assert!(core::mem::offset_of!(JitLayout, r) == 24);
    assert!(core::mem::offset_of!(JitLayout, hits) == 28);
    assert!(core::mem::offset_of!(JitLayout, edge) == 32);
    assert!(core::mem::offset_of!(JitLayout, placed) == 33);
    assert!(core::mem::offset_of!(JitLayout, rip) == 40);
    assert!(core::mem::size_of::<JitLayout>() == 48);
    assert!(core::mem::align_of::<JitLayout>() == 8);
};

impl Default for JitLayout {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `CONT_TAG` (src/jit.c:971).
pub(super) const CONT_TAG: i64 = -5i64;

/// C `CONT_PROMOTE` (src/jit.c:972).
pub(super) const CONT_PROMOTE: u64 = 4096u64;

/// Port of C `cont_promote_n` (src/jit.c:973).
pub(super) fn cont_promote_n() -> u32 {
    todo!("port cont_promote_n")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:1010:5)` (jit.c:1010).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitBlockStopExtra {
    pub site: *mut u32,
    pub insn: u32,
    pub run: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(JitBlockStopExtra, site) == 0);
    assert!(core::mem::offset_of!(JitBlockStopExtra, insn) == 8);
    assert!(core::mem::offset_of!(JitBlockStopExtra, run) == 12);
    assert!(core::mem::size_of::<JitBlockStopExtra>() == 16);
    assert!(core::mem::align_of::<JitBlockStopExtra>() == 8);
};

impl Default for JitBlockStopExtra {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:1029:5)` (jit.c:1029).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitBlockEdges {
    pub target_rip: u64,
    pub patch_b: *mut u32,
    pub fallback_insn: u32,
    pub cond_site: *mut u32,
    pub cond_orig: u32,
    pub kind: u8,
    pub pin_class: u8,
    pub side: u8,
    pub probing: u8,
    pub jcc_rip: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(JitBlockEdges, target_rip) == 0);
    assert!(core::mem::offset_of!(JitBlockEdges, patch_b) == 8);
    assert!(core::mem::offset_of!(JitBlockEdges, fallback_insn) == 16);
    assert!(core::mem::offset_of!(JitBlockEdges, cond_site) == 24);
    assert!(core::mem::offset_of!(JitBlockEdges, cond_orig) == 32);
    assert!(core::mem::offset_of!(JitBlockEdges, kind) == 36);
    assert!(core::mem::offset_of!(JitBlockEdges, pin_class) == 37);
    assert!(core::mem::offset_of!(JitBlockEdges, side) == 38);
    assert!(core::mem::offset_of!(JitBlockEdges, probing) == 39);
    assert!(core::mem::offset_of!(JitBlockEdges, jcc_rip) == 40);
    assert!(core::mem::size_of::<JitBlockEdges>() == 48);
    assert!(core::mem::align_of::<JitBlockEdges>() == 8);
};

impl Default for JitBlockEdges {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:1043:5)` (jit.c:1043).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitBlockPreds {
    pub pb: *mut JitBlock,
    pub e: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(JitBlockPreds, pb) == 0);
    assert!(core::mem::offset_of!(JitBlockPreds, e) == 8);
    assert!(core::mem::size_of::<JitBlockPreds>() == 16);
    assert!(core::mem::align_of::<JitBlockPreds>() == 8);
};

impl Default for JitBlockPreds {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `JitBlock` (jit.c:979).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitBlock {
    pub key: u64,
    pub code: Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32>,
    pub body_code: *mut u32,
    pub body_noreload: *mut u32,
    pub hoist_sig: u64,
    pub insns: *mut X86Insn,
    pub n_insns: i32,
    pub iref: *mut JitInsnRef,
    pub kept: *mut X86Insn,
    pub n_kept: u16,
    pub hnext: *mut JitBlock,
    pub retired_next: *mut JitBlock,
    pub live_idx: usize,
    pub exec_count: u64,
    pub n_inlined: i32,
    pub n_slow: i32,
    pub insn_off: *mut u32,
    pub oslow: *mut c_void,
    pub n_oslow: i32,
    pub lanerec: *mut JitLaneRec,
    pub n_lanerec: i32,
    pub fault_flags: *mut JitFaultFlagRecipe,
    pub code_words: u32,
    pub stop_patch: *mut u32,
    pub stop_insn: u32,
    pub stop_run: u32,
    pub stop_extra: [JitBlockStopExtra; 6],
    pub n_stop_extra: u8,
    pub push_fix: *mut u32,
    pub n_push_fix: u16,
    pub pushelide: *mut c_void,
    pub n_pushelide: u16,
    pub stop_next: *mut JitBlock,
    pub host_holds: [u8; 16],
    pub guest_in_host: [i8; 16],
    pub n_pinned: u8,
    pub pin_class: u8,
    pub inv_hit: u8,
    pub pro_w: u16,
    pub cont_ctr: u32,
    pub glo: u64,
    pub ghi: u64,
    pub edges: *mut JitBlockEdges,
    pub n_edges: u8,
    pub prof: *mut JitProf,
    pub preds: *mut JitBlockPreds,
    pub n_preds: u32,
    pub cap_preds: u32,
    pub entry_live: u16,
    pub xmm_pinned: u16,
    pub ordered_loads: u8,
    pub slab: u8,
    pub lay: *mut JitLayout,
    pub epi_off: u32,
    pub epi_w: u16,
    pub epi_shared: u8,
    pub lowspec: u8,
    pub tier: u8,
    pub tier_defer: u8,
    pub ftop: i8,
    pub has_ent: u8,
    pub ent: [u16; 16],
    pub hot: *mut u32,
    pub hot_w: u32,
    pub cold_w: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(JitBlock, key) == 0);
    assert!(core::mem::offset_of!(JitBlock, code) == 8);
    assert!(core::mem::offset_of!(JitBlock, body_code) == 16);
    assert!(core::mem::offset_of!(JitBlock, body_noreload) == 24);
    assert!(core::mem::offset_of!(JitBlock, hoist_sig) == 32);
    assert!(core::mem::offset_of!(JitBlock, insns) == 40);
    assert!(core::mem::offset_of!(JitBlock, n_insns) == 48);
    assert!(core::mem::offset_of!(JitBlock, iref) == 56);
    assert!(core::mem::offset_of!(JitBlock, kept) == 64);
    assert!(core::mem::offset_of!(JitBlock, n_kept) == 72);
    assert!(core::mem::offset_of!(JitBlock, hnext) == 80);
    assert!(core::mem::offset_of!(JitBlock, retired_next) == 88);
    assert!(core::mem::offset_of!(JitBlock, live_idx) == 96);
    assert!(core::mem::offset_of!(JitBlock, exec_count) == 104);
    assert!(core::mem::offset_of!(JitBlock, n_inlined) == 112);
    assert!(core::mem::offset_of!(JitBlock, n_slow) == 116);
    assert!(core::mem::offset_of!(JitBlock, insn_off) == 120);
    assert!(core::mem::offset_of!(JitBlock, oslow) == 128);
    assert!(core::mem::offset_of!(JitBlock, n_oslow) == 136);
    assert!(core::mem::offset_of!(JitBlock, lanerec) == 144);
    assert!(core::mem::offset_of!(JitBlock, n_lanerec) == 152);
    assert!(core::mem::offset_of!(JitBlock, fault_flags) == 160);
    assert!(core::mem::offset_of!(JitBlock, code_words) == 168);
    assert!(core::mem::offset_of!(JitBlock, stop_patch) == 176);
    assert!(core::mem::offset_of!(JitBlock, stop_insn) == 184);
    assert!(core::mem::offset_of!(JitBlock, stop_run) == 188);
    assert!(core::mem::offset_of!(JitBlock, stop_extra) == 192);
    assert!(core::mem::offset_of!(JitBlock, n_stop_extra) == 288);
    assert!(core::mem::offset_of!(JitBlock, push_fix) == 296);
    assert!(core::mem::offset_of!(JitBlock, n_push_fix) == 304);
    assert!(core::mem::offset_of!(JitBlock, pushelide) == 312);
    assert!(core::mem::offset_of!(JitBlock, n_pushelide) == 320);
    assert!(core::mem::offset_of!(JitBlock, stop_next) == 328);
    assert!(core::mem::offset_of!(JitBlock, host_holds) == 336);
    assert!(core::mem::offset_of!(JitBlock, guest_in_host) == 352);
    assert!(core::mem::offset_of!(JitBlock, n_pinned) == 368);
    assert!(core::mem::offset_of!(JitBlock, pin_class) == 369);
    assert!(core::mem::offset_of!(JitBlock, inv_hit) == 370);
    assert!(core::mem::offset_of!(JitBlock, pro_w) == 372);
    assert!(core::mem::offset_of!(JitBlock, cont_ctr) == 376);
    assert!(core::mem::offset_of!(JitBlock, glo) == 384);
    assert!(core::mem::offset_of!(JitBlock, ghi) == 392);
    assert!(core::mem::offset_of!(JitBlock, edges) == 400);
    assert!(core::mem::offset_of!(JitBlock, n_edges) == 408);
    assert!(core::mem::offset_of!(JitBlock, prof) == 416);
    assert!(core::mem::offset_of!(JitBlock, preds) == 424);
    assert!(core::mem::offset_of!(JitBlock, n_preds) == 432);
    assert!(core::mem::offset_of!(JitBlock, cap_preds) == 436);
    assert!(core::mem::offset_of!(JitBlock, entry_live) == 440);
    assert!(core::mem::offset_of!(JitBlock, xmm_pinned) == 442);
    assert!(core::mem::offset_of!(JitBlock, ordered_loads) == 444);
    assert!(core::mem::offset_of!(JitBlock, slab) == 445);
    assert!(core::mem::offset_of!(JitBlock, lay) == 448);
    assert!(core::mem::offset_of!(JitBlock, epi_off) == 456);
    assert!(core::mem::offset_of!(JitBlock, epi_w) == 460);
    assert!(core::mem::offset_of!(JitBlock, epi_shared) == 462);
    assert!(core::mem::offset_of!(JitBlock, lowspec) == 463);
    assert!(core::mem::offset_of!(JitBlock, tier) == 464);
    assert!(core::mem::offset_of!(JitBlock, tier_defer) == 465);
    assert!(core::mem::offset_of!(JitBlock, ftop) == 466);
    assert!(core::mem::offset_of!(JitBlock, has_ent) == 467);
    assert!(core::mem::offset_of!(JitBlock, ent) == 468);
    assert!(core::mem::offset_of!(JitBlock, hot) == 504);
    assert!(core::mem::offset_of!(JitBlock, hot_w) == 512);
    assert!(core::mem::offset_of!(JitBlock, cold_w) == 516);
    assert!(core::mem::size_of::<JitBlock>() == 520);
    assert!(core::mem::align_of::<JitBlock>() == 8);
};

impl Default for JitBlock {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `blk_rip` (src/jit.c:1066).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_rip(b: *const JitBlock) -> u64 {
    todo!("port blk_rip")
}

/// Port of C `blk_mode32` (src/jit.c:1067).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_mode32(b: *const JitBlock) -> i32 {
    todo!("port blk_mode32")
}

/// Port of C `blk_tkey` (src/jit.c:1069).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_tkey(b: *const JitBlock, rip: u64) -> u64 {
    todo!("port blk_tkey")
}

/// Port of C `blk_insn_rip` (src/jit.c:1070).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_insn_rip(b: *const JitBlock, i: i32) -> u64 {
    todo!("port blk_insn_rip")
}

/// Port of C `blk_insn_len` (src/jit.c:1071).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_insn_len(b: *const JitBlock, i: i32) -> u32 {
    todo!("port blk_insn_len")
}

/// Port of C `blk_insn_op` (src/jit.c:1072).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_insn_op(b: *const JitBlock, i: i32) -> u32 {
    todo!("port blk_insn_op")
}

/// Port of C `blk_insn_full` (src/jit.c:1073).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_insn_full(b: *const JitBlock, i: i32) -> *const X86Insn {
    todo!("port blk_insn_full")
}

/// Port of C `blk_is_cont` (src/jit.c:1087).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_is_cont(b: *const JitBlock) -> i32 {
    todo!("port blk_is_cont")
}

/// Port of C `blk_base` (src/jit.c:1095).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_base(b: *const JitBlock) -> *const u32 {
    todo!("port blk_base")
}

/// C `CodeRange` (jit.c:1099).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CodeRange {
    pub lo: *const u32,
    pub hi: *const u32,
}

const _: () = {
    assert!(core::mem::offset_of!(CodeRange, lo) == 0);
    assert!(core::mem::offset_of!(CodeRange, hi) == 8);
    assert!(core::mem::size_of::<CodeRange>() == 16);
    assert!(core::mem::align_of::<CodeRange>() == 8);
};

impl Default for CodeRange {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `blk_ranges` (src/jit.c:1100).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_ranges(b: *const JitBlock, out: *mut CodeRange) -> i32 {
    todo!("port blk_ranges")
}

/// Port of C `blk_has_pc` (src/jit.c:1120).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_has_pc(b: *const JitBlock, p: *const u32) -> i32 {
    todo!("port blk_has_pc")
}

/// C `INVMAP_RSHIFT` (src/jit.c:1129).
pub(super) const INVMAP_RSHIFT: u64 = 22u64;

/// C `INVMAP_GSHIFT` (src/jit.c:1130).
pub(super) const INVMAP_GSHIFT: u64 = 16u64;

/// C `INVMAP_SLOTS` (src/jit.c:1131).
pub(super) const INVMAP_SLOTS: u64 = 8192u64;

/// C `INVMAP_PROBE` (src/jit.c:1132).
pub(super) const INVMAP_PROBE: u64 = 32u64;

/// C `INVMAP_MAX_SPAN` (src/jit.c:1133).
pub(super) const INVMAP_MAX_SPAN: u64 = 64u64;

/// C `InvSlot` (jit.c:1135).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InvSlot {
    pub tag: u64,
    pub bits: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(InvSlot, tag) == 0);
    assert!(core::mem::offset_of!(InvSlot, bits) == 8);
    assert!(core::mem::size_of::<InvSlot>() == 16);
    assert!(core::mem::align_of::<InvSlot>() == 8);
};

impl Default for InvSlot {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `INVMAP_TOMB` (src/jit.c:1136).
pub(super) const INVMAP_TOMB: i64 = -1i64;

/// C `JitCodeIndex` (jit.c:1138).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitCodeIndex {
    pub older: *mut JitCodeIndex,
    pub capacity: usize,
    pub count: usize,
    pub blocks: [*mut JitBlock; 0],
}

const _: () = {
    assert!(core::mem::offset_of!(JitCodeIndex, older) == 0);
    assert!(core::mem::offset_of!(JitCodeIndex, capacity) == 8);
    assert!(core::mem::offset_of!(JitCodeIndex, count) == 16);
    assert!(core::mem::offset_of!(JitCodeIndex, blocks) == 24);
    assert!(core::mem::size_of::<JitCodeIndex>() == 24);
    assert!(core::mem::align_of::<JitCodeIndex>() == 8);
};

impl Default for JitCodeIndex {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `EDGE_XBLOCK` (src/jit.c).
pub(super) const EDGE_XBLOCK: i64 = 0;

/// C `EDGE_SELFLOOP` (src/jit.c).
pub(super) const EDGE_SELFLOOP: i64 = 1;

/// C `EDGE_BODY` (src/jit.c).
pub(super) const EDGE_BODY: i64 = 2;

/// C `OcerzJit` (jit.c:1147).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Jit {
    pub owner_pid: i32,
    pub vm: *mut Vm,
    pub code_base: *mut u32,
    pub leaf_near: *const c_char,
    pub code_start: *mut u32,
    pub code_cur: *mut u32,
    pub code_end: *mut u32,
    pub code_bytes: usize,
    pub veneer_pool: [*mut u32; 16],
    pub veneer_used: [u32; 16],
    pub veneer_n: u32,
    pub veneer_next_mark: *mut u8,
    pub code_full: i32,
    pub buckets: [*mut JitBlock; 1048576],
    pub retired: *mut JitBlock,
    pub stop_blocks: *mut JitBlock,
    pub plain_mem: i32,
    pub stop_requested: i32,
    pub blocks_translated: u64,
    pub ci: *mut JitCodeIndex,
    pub hci: *mut JitCodeIndex,
    pub hot_lo: *mut u32,
    pub hot_cur: *mut u32,
    pub hot_end: *mut u32,
    pub hot_isl: *mut u32,
    pub dispatch_stub: *mut u32,
    pub dispatch_stub32: *mut u32,
    pub dispatch_stub_p: *mut u32,
    pub dispatch_stub32_p: *mut u32,
    pub live: *mut *mut JitBlock,
    pub n_live: usize,
    pub cap_live: usize,
    pub code_lo: u64,
    pub code_hi: u64,
    pub invmap: [InvSlot; 8192],
    pub invmap_full: i32,
    pub epi_share: *mut EpiShare,
    pub n_epi_share: i32,
    pub cap_epi_share: i32,
    pub ind_slow: [*mut u32; 2],
    pub ind_wide: [*mut u64; 2],
}

const _: () = {
    assert!(core::mem::offset_of!(Jit, owner_pid) == 0);
    assert!(core::mem::offset_of!(Jit, vm) == 8);
    assert!(core::mem::offset_of!(Jit, code_base) == 16);
    assert!(core::mem::offset_of!(Jit, leaf_near) == 24);
    assert!(core::mem::offset_of!(Jit, code_start) == 32);
    assert!(core::mem::offset_of!(Jit, code_cur) == 40);
    assert!(core::mem::offset_of!(Jit, code_end) == 48);
    assert!(core::mem::offset_of!(Jit, code_bytes) == 56);
    assert!(core::mem::offset_of!(Jit, veneer_pool) == 64);
    assert!(core::mem::offset_of!(Jit, veneer_used) == 192);
    assert!(core::mem::offset_of!(Jit, veneer_n) == 256);
    assert!(core::mem::offset_of!(Jit, veneer_next_mark) == 264);
    assert!(core::mem::offset_of!(Jit, code_full) == 272);
    assert!(core::mem::offset_of!(Jit, buckets) == 280);
    assert!(core::mem::offset_of!(Jit, retired) == 8388888);
    assert!(core::mem::offset_of!(Jit, stop_blocks) == 8388896);
    assert!(core::mem::offset_of!(Jit, plain_mem) == 8388904);
    assert!(core::mem::offset_of!(Jit, stop_requested) == 8388908);
    assert!(core::mem::offset_of!(Jit, blocks_translated) == 8388912);
    assert!(core::mem::offset_of!(Jit, ci) == 8388920);
    assert!(core::mem::offset_of!(Jit, hci) == 8388928);
    assert!(core::mem::offset_of!(Jit, hot_lo) == 8388936);
    assert!(core::mem::offset_of!(Jit, hot_cur) == 8388944);
    assert!(core::mem::offset_of!(Jit, hot_end) == 8388952);
    assert!(core::mem::offset_of!(Jit, hot_isl) == 8388960);
    assert!(core::mem::offset_of!(Jit, dispatch_stub) == 8388968);
    assert!(core::mem::offset_of!(Jit, dispatch_stub32) == 8388976);
    assert!(core::mem::offset_of!(Jit, dispatch_stub_p) == 8388984);
    assert!(core::mem::offset_of!(Jit, dispatch_stub32_p) == 8388992);
    assert!(core::mem::offset_of!(Jit, live) == 8389000);
    assert!(core::mem::offset_of!(Jit, n_live) == 8389008);
    assert!(core::mem::offset_of!(Jit, cap_live) == 8389016);
    assert!(core::mem::offset_of!(Jit, code_lo) == 8389024);
    assert!(core::mem::offset_of!(Jit, code_hi) == 8389032);
    assert!(core::mem::offset_of!(Jit, invmap) == 8389040);
    assert!(core::mem::offset_of!(Jit, invmap_full) == 8520112);
    assert!(core::mem::offset_of!(Jit, epi_share) == 8520120);
    assert!(core::mem::offset_of!(Jit, n_epi_share) == 8520128);
    assert!(core::mem::offset_of!(Jit, cap_epi_share) == 8520132);
    assert!(core::mem::offset_of!(Jit, ind_slow) == 8520136);
    assert!(core::mem::offset_of!(Jit, ind_wide) == 8520152);
    assert!(core::mem::size_of::<Jit>() == 8520168);
    assert!(core::mem::align_of::<Jit>() == 8);
};

impl Default for Jit {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `jit_plain_now` (src/jit.c:1187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_plain_now(jit: *const Jit) -> i32 {
    todo!("port jit_plain_now")
}

/// Port of C `jit_dstub_slot` (src/jit.c:1188).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_dstub_slot(jit: *mut Jit, mode32: i32, plain: i32) -> *mut *mut u32 {
    todo!("port jit_dstub_slot")
}

/// C `int ocerz_perfstat`.
pub static PERFSTAT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_flaglive_log` (src/jit.c:1196).
pub(super) static G_FLAGLIVE_LOG: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_lazyflags` (src/jit.c:1198).
pub(super) static G_NO_LAZYFLAGS: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_ras` (src/jit.c:1200).
pub(super) static G_NO_RAS: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_ldapr` (src/jit.c:1202).
pub(super) static G_NO_LDAPR: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_oolslow` (src/jit.c:1204).
pub(super) static G_NO_OOLSLOW: AtomicI32 = AtomicI32::new(0);

/// C `static int g_const_ea_valid` (src/jit.c:1206).
pub(super) static G_CONST_EA_VALID: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_const_ea` (src/jit.c:1207).
pub(super) static G_CONST_EA: AtomicU64 = AtomicU64::new(0);

/// C `static int g_ea_is_const` (src/jit.c:1209).
pub(super) static G_EA_IS_CONST: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_ea_const` (src/jit.c:1210).
pub(super) static G_EA_CONST: AtomicU64 = AtomicU64::new(0);

/// C `static int g_ea_w32` (src/jit.c:1211).
pub(super) static G_EA_W32: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ea_plain` (src/jit.c:1212).
pub(super) static G_EA_PLAIN: AtomicI32 = AtomicI32::new(0);

/// C `OrderedSlowPend` (jit.c:1215).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OrderedSlowPend {
    pub bne: *mut u32,
    pub back: *mut u32,
    pub size: i32,
    pub rv: i32,
    pub ra: i32,
    pub store: i32,
    pub idx: i32,
    pub vec: i32,
    pub disp: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(OrderedSlowPend, bne) == 0);
    assert!(core::mem::offset_of!(OrderedSlowPend, back) == 8);
    assert!(core::mem::offset_of!(OrderedSlowPend, size) == 16);
    assert!(core::mem::offset_of!(OrderedSlowPend, rv) == 20);
    assert!(core::mem::offset_of!(OrderedSlowPend, ra) == 24);
    assert!(core::mem::offset_of!(OrderedSlowPend, store) == 28);
    assert!(core::mem::offset_of!(OrderedSlowPend, idx) == 32);
    assert!(core::mem::offset_of!(OrderedSlowPend, vec) == 36);
    assert!(core::mem::offset_of!(OrderedSlowPend, disp) == 40);
    assert!(core::mem::size_of::<OrderedSlowPend>() == 48);
    assert!(core::mem::align_of::<OrderedSlowPend>() == 8);
};

impl Default for OrderedSlowPend {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OSLOW_MAX` (src/jit.c:1222).
pub(super) const OSLOW_MAX: u64 = 64u64;

/// C `static OrderedSlowPend[64] g_oslow` (src/jit.c:1223).
pub(super) static G_OSLOW: crate::util::RacyCell<[OrderedSlowPend; 64]> =
    // SAFETY: all-zero bytes are a valid `[OrderedSlowPend; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `NanOolPend` (jit.c:1225).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NanOolPend {
    pub site: *mut u32,
    pub back: *mut u32,
    pub dbl: u8,
    pub packed: u8,
    pub vr: u8,
    pub va: u8,
    pub vb: u8,
    pub t1: u8,
    pub cvt: u8,
    pub refcmp: u8,
    pub pre: u8,
    pub pvr: u8,
    pub pva: u8,
    pub pvb: u8,
    pub idx: i32,
    pub is_cbz: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(NanOolPend, site) == 0);
    assert!(core::mem::offset_of!(NanOolPend, back) == 8);
    assert!(core::mem::offset_of!(NanOolPend, dbl) == 16);
    assert!(core::mem::offset_of!(NanOolPend, packed) == 17);
    assert!(core::mem::offset_of!(NanOolPend, vr) == 18);
    assert!(core::mem::offset_of!(NanOolPend, va) == 19);
    assert!(core::mem::offset_of!(NanOolPend, vb) == 20);
    assert!(core::mem::offset_of!(NanOolPend, t1) == 21);
    assert!(core::mem::offset_of!(NanOolPend, cvt) == 22);
    assert!(core::mem::offset_of!(NanOolPend, refcmp) == 23);
    assert!(core::mem::offset_of!(NanOolPend, pre) == 24);
    assert!(core::mem::offset_of!(NanOolPend, pvr) == 25);
    assert!(core::mem::offset_of!(NanOolPend, pva) == 26);
    assert!(core::mem::offset_of!(NanOolPend, pvb) == 27);
    assert!(core::mem::offset_of!(NanOolPend, idx) == 28);
    assert!(core::mem::offset_of!(NanOolPend, is_cbz) == 32);
    assert!(core::mem::size_of::<NanOolPend>() == 40);
    assert!(core::mem::align_of::<NanOolPend>() == 8);
};

impl Default for NanOolPend {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `NANOOL_MAX` (src/jit.c:1235).
pub(super) const NANOOL_MAX: u64 = 64u64;

/// C `static NanOolPend[64] g_nanool` (src/jit.c:1236).
pub(super) static G_NANOOL: crate::util::RacyCell<[NanOolPend; 64]> =
    // SAFETY: all-zero bytes are a valid `[NanOolPend; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_nanool` (src/jit.c:1237).
pub(super) static G_N_NANOOL: AtomicI32 = AtomicI32::new(0);

/// C `PE_MAX` (src/jit.c:1238).
pub(super) const PE_MAX: u64 = 48u64;

/// C `static struct JitPushElide[48] g_pe_real` (src/jit.c:1239).
pub(super) static G_PE_REAL: crate::util::RacyCell<[/* struct JitPushElide */ [u8; 0]; 48]> =
    // SAFETY: all-zero bytes are a valid `[/* struct JitPushElide */ [u8; 0]; 48]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_pe_real` (src/jit.c:1240).
pub(super) static G_N_PE_REAL: AtomicI32 = AtomicI32::new(0);

/// C `static struct JitPromo[48] g_promo_real` (src/jit.c:1241).
pub(super) static G_PROMO_REAL: crate::util::RacyCell<[/* struct JitPromo */ [u8; 0]; 48]> =
    // SAFETY: all-zero bytes are a valid `[/* struct JitPromo */ [u8; 0]; 48]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_promo_real` (src/jit.c:1242).
pub(super) static G_N_PROMO_REAL: AtomicI32 = AtomicI32::new(0);

/// C `static const X86Insn * g_pe_insns` (src/jit.c:1243).
pub(super) static G_PE_INSNS: core::sync::atomic::AtomicPtr<X86Insn> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_rsp_lag` (src/jit.c:1244).
pub(super) static G_RSP_LAG: AtomicU32 = AtomicU32::new(0);

/// C `static int g_n_oslow` (src/jit.c:1245).
pub(super) static G_N_OSLOW: AtomicI32 = AtomicI32::new(0);

/// C `static int g_cur_insn_idx` (src/jit.c:1246).
pub(super) static G_CUR_INSN_IDX: AtomicI32 = AtomicI32::new(0);

/// C `static const X86Insn * g_flag_producer` (src/jit.c:1247).
pub(super) static G_FLAG_PRODUCER: core::sync::atomic::AtomicPtr<X86Insn> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_flag_producer_operands_intact` (src/jit.c:1248).
pub(super) static G_FLAG_PRODUCER_OPERANDS_INTACT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_regflags` (src/jit.c:1250).
pub(super) static G_NO_REGFLAGS: AtomicI32 = AtomicI32::new(0);

/// C `static unsigned long long g_callout_seq` (src/jit.c:1251).
pub(super) static G_CALLOUT_SEQ: AtomicU64 = AtomicU64::new(0);

// TODO(port): C function-like macro `l0_src` at src/jit.c:1253

/// C `static int g_xlat_n` (src/jit.c:1259).
pub(super) static G_XLAT_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_jcc_side_mode` (src/jit.c:1260).
pub(super) static G_JCC_SIDE_MODE: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_jcc_side_need` (src/jit.c:1261).
pub(super) static G_JCC_SIDE_NEED: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_jcc_side_fall_need` (src/jit.c:1262).
pub(super) static G_JCC_SIDE_FALL_NEED: AtomicU64 = AtomicU64::new(0);

/// C `static int g_nzcv_want` (src/jit.c:1263).
pub(super) static G_NZCV_WANT: AtomicI32 = AtomicI32::new(0);

/// C `NZCV_KIND_BT` (src/jit.c:1264).
pub(super) const NZCV_KIND_BT: u64 = 0x7fu64;

// TODO(port): initializer at src/jit.c:1265
/// C `static int g_nzcv_from` (src/jit.c:1265).
pub(super) static G_NZCV_FROM: AtomicI32 = AtomicI32::new(0);

/// C `static unsigned int g_nzcv_kind` (src/jit.c:1266).
pub(super) static G_NZCV_KIND: AtomicU32 = AtomicU32::new(0);

/// C `static int g_no_chain` (src/jit.c:1268).
pub(super) static G_NO_CHAIN: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_jcclink` (src/jit.c:1270).
pub(super) static G_NO_JCCLINK: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_xlive` (src/jit.c:1272).
pub(super) static G_NO_XLIVE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_jccfuse` (src/jit.c:1274).
pub(super) static G_NO_JCCFUSE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_addincfuse` (src/jit.c:1276).
pub(super) static G_NO_ADDINCFUSE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_fault_recipes` (src/jit.c:1278).
pub(super) static G_NO_FAULT_RECIPES: AtomicI32 = AtomicI32::new(0);

/// C `static int g_plain_mem` (src/jit.c:1280).
pub(super) static G_PLAIN_MEM: AtomicI32 = AtomicI32::new(0);

/// Port of C `hw_tso_ordered` (src/jit.c:1282).
pub(super) fn hw_tso_ordered() -> i32 {
    todo!("port hw_tso_ordered")
}

/// C `static uint64_t g_chain_target` (src/jit.c:1284).
pub(super) static G_CHAIN_TARGET: AtomicU64 = AtomicU64::new(0);

/// C `static uint32_t * g_chain_epi` (src/jit.c:1285).
pub(super) static G_CHAIN_EPI: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_chain_keeps_jgb` (src/jit.c:1286).
pub(super) static G_CHAIN_KEEPS_JGB: AtomicI32 = AtomicI32::new(0);

/// C `RasLit` (jit.c:1287).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RasLit {
    pub site: *mut u32,
    pub retaddr: u64,
    pub hi: u64,
    pub kind: i32,
    pub rt: i32,
    pub tcr: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(RasLit, site) == 0);
    assert!(core::mem::offset_of!(RasLit, retaddr) == 8);
    assert!(core::mem::offset_of!(RasLit, hi) == 16);
    assert!(core::mem::offset_of!(RasLit, kind) == 24);
    assert!(core::mem::offset_of!(RasLit, rt) == 28);
    assert!(core::mem::offset_of!(RasLit, tcr) == 32);
    assert!(core::mem::size_of::<RasLit>() == 40);
    assert!(core::mem::align_of::<RasLit>() == 8);
};

impl Default for RasLit {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TCR_SYM` (src/jit.c).
pub(super) const TCR_SYM: i64 = 1;

/// C `TCR_COMMPAGE` (src/jit.c).
pub(super) const TCR_COMMPAGE: i64 = 2;

/// C `TCR_BUCKETS` (src/jit.c).
pub(super) const TCR_BUCKETS: i64 = 3;

/// C `TCR_LEAF` (src/jit.c).
pub(super) const TCR_LEAF: i64 = 4;

/// C `TCR_DSTUB` (src/jit.c).
pub(super) const TCR_DSTUB: i64 = 5;

/// C `TCR_BLK` (src/jit.c).
pub(super) const TCR_BLK: i64 = 6;

/// C `TCR_INSN` (src/jit.c).
pub(super) const TCR_INSN: i64 = 7;

/// C `TCR_PROF` (src/jit.c).
pub(super) const TCR_PROF: i64 = 8;

/// C `TCR_RASSLOT` (src/jit.c).
pub(super) const TCR_RASSLOT: i64 = 9;

/// C `TCR_PSC` (src/jit.c).
pub(super) const TCR_PSC: i64 = 10;

/// C `TCR_RASCELL` (src/jit.c).
pub(super) const TCR_RASCELL: i64 = 11;

/// C `TCR_IMG` (src/jit.c).
pub(super) const TCR_IMG: i64 = 12;

/// C `TCS_FLAGS_MATERIALIZE` (src/jit.c).
pub(super) const TCS_FLAGS_MATERIALIZE: i64 = 0;

/// C `TCS_RAS_PUSH` (src/jit.c).
pub(super) const TCS_RAS_PUSH: i64 = 1;

/// C `TCS_EXEC_ONE` (src/jit.c).
pub(super) const TCS_EXEC_ONE: i64 = 2;

/// C `TCS_EXEC_ONE_AT` (src/jit.c).
pub(super) const TCS_EXEC_ONE_AT: i64 = 3;

/// C `TCS_JGB_TRAP` (src/jit.c).
pub(super) const TCS_JGB_TRAP: i64 = 4;

/// C `TCS_RETIRE_COUNT` (src/jit.c).
pub(super) const TCS_RETIRE_COUNT: i64 = 5;

/// C `TCS_EXEC_RUN_AT` (src/jit.c).
pub(super) const TCS_EXEC_RUN_AT: i64 = 6;

/// C `TCS_N` (src/jit.c).
pub(super) const TCS_N: i64 = 7;

/// C `TcReloc` (jit.c:1292).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcReloc {
    pub off: u32,
    pub kind: u8,
    pub form: u8,
    pub arg: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(TcReloc, off) == 0);
    assert!(core::mem::offset_of!(TcReloc, kind) == 4);
    assert!(core::mem::offset_of!(TcReloc, form) == 5);
    assert!(core::mem::offset_of!(TcReloc, arg) == 8);
    assert!(core::mem::size_of::<TcReloc>() == 16);
    assert!(core::mem::align_of::<TcReloc>() == 8);
};

impl Default for TcReloc {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TC_RELOC_MAX` (src/jit.c:1293).
pub(super) const TC_RELOC_MAX: u64 = 1024u64;

/// C `static TcReloc[1024] g_tc_rel` (src/jit.c:1294).
pub(super) static G_TC_REL: crate::util::RacyCell<[TcReloc; 1024]> =
    // SAFETY: all-zero bytes are a valid `[TcReloc; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_tc_nrel` (src/jit.c:1295).
pub(super) static G_TC_NREL: AtomicI32 = AtomicI32::new(0);

/// C `static int g_tc_on` (src/jit.c:1296).
pub(super) static G_TC_ON: AtomicI32 = AtomicI32::new(0);

/// C `static int g_tc_bad` (src/jit.c:1297).
pub(super) static G_TC_BAD: AtomicI32 = AtomicI32::new(0);

/// C `static const uint32_t * g_tc_entry` (src/jit.c:1298).
pub(super) static G_TC_ENTRY: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `RASLIT_MAX` (src/jit.c:1299).
pub(super) const RASLIT_MAX: u64 = 96u64;

/// C `static RasLit[96] g_raslit` (src/jit.c:1300).
pub(super) static G_RASLIT: crate::util::RacyCell<[RasLit; 96]> =
    // SAFETY: all-zero bytes are a valid `[RasLit; 96]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_raslit` (src/jit.c:1301).
pub(super) static G_N_RASLIT: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_tc_img_lo` (src/jit.c:1302).
pub(super) static G_TC_IMG_LO: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tc_img_hi` (src/jit.c:1302).
pub(super) static G_TC_IMG_HI: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tc_img_id` (src/jit.c:1302).
pub(super) static G_TC_IMG_ID: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tc_rlo` (src/jit.c:1303).
pub(super) static G_TC_RLO: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tc_rhi` (src/jit.c:1303).
pub(super) static G_TC_RHI: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tc_rd` (src/jit.c:1303).
pub(super) static G_TC_RD: AtomicU64 = AtomicU64::new(0);

/// Port of C `tc_rip` (src/jit.c:1304).
pub(super) fn tc_rip(v: u64) -> u64 {
    todo!("port tc_rip")
}

/// Port of C `tc_in_img` (src/jit.c:1308).
pub(super) fn tc_in_img(v: u64) -> i32 {
    todo!("port tc_in_img")
}

/// Port of C `emit_const_lit` (src/jit.c:1313).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_const_lit(b: *mut A64Buf, rd: i32, v: u64) {
    todo!("port emit_const_lit")
}

/// C `JitPscEnt` (jit.c:1328).
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub struct JitPscEnt {
    pub rip: u64,
    pub body: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(JitPscEnt, rip) == 0);
    assert!(core::mem::offset_of!(JitPscEnt, body) == 8);
    assert!(core::mem::size_of::<JitPscEnt>() == 16);
    assert!(core::mem::align_of::<JitPscEnt>() == 16);
};

impl Default for JitPscEnt {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `PSC_N` (src/jit.c:1329).
pub(super) const PSC_N: u64 = 32u64;

/// C `PSC_GEN_SHIFT` (src/jit.c:1335).
pub(super) const PSC_GEN_SHIFT: u64 = 48u64;

/// C `PSC_EMPTY_RIP` (src/jit.c:1337).
pub(super) const PSC_EMPTY_RIP: u64 = u64::MAX;

/// C `static JitPscEnt * g_psc_pool` (src/jit.c:1338).
pub(super) static G_PSC_POOL: core::sync::atomic::AtomicPtr<JitPscEnt> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_psc_used` (src/jit.c:1339).
pub(super) static G_PSC_USED: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_psc_cap` (src/jit.c:1339).
pub(super) static G_PSC_CAP: AtomicUsize = AtomicUsize::new(0);

/// C `static JitPscEnt ** g_psc_tables` (src/jit.c:1340).
pub(super) static G_PSC_TABLES: core::sync::atomic::AtomicPtr<*mut JitPscEnt> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_n_psc_tables` (src/jit.c:1341).
pub(super) static G_N_PSC_TABLES: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_cap_psc_tables` (src/jit.c:1341).
pub(super) static G_CAP_PSC_TABLES: AtomicUsize = AtomicUsize::new(0);

/// Port of C `tc_note` (src/jit.c:1342).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_note(at: *const u32, kind: i32, form: i32, arg: u64) {
    todo!("port tc_note")
}

/// Port of C `tc_imm64` (src/jit.c:1353).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_imm64(b: *mut A64Buf, rd: i32, kind: i32, arg: u64, value: u64) {
    todo!("port tc_imm64")
}

/// Port of C `tc_img_imm` (src/jit.c:1365).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_img_imm(b: *mut A64Buf, rd: i32, value: u64) {
    todo!("port tc_img_imm")
}

/// C `TC_DLOG_MAX` (src/jit.c:1373).
pub(super) const TC_DLOG_MAX: u64 = 4096u64;

/// C `TC_DBYTES_MAX` (src/jit.c:1374).
pub(super) const TC_DBYTES_MAX: u64 = 64u64 << 10u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:1375:8)` (jit.c:1375).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GTcDlogT {
    pub pc: u64,
    pub at: u32,
    pub len: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GTcDlogT, pc) == 0);
    assert!(core::mem::offset_of!(GTcDlogT, at) == 8);
    assert!(core::mem::offset_of!(GTcDlogT, len) == 12);
    assert!(core::mem::size_of::<GTcDlogT>() == 16);
    assert!(core::mem::align_of::<GTcDlogT>() == 8);
};

impl Default for GTcDlogT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:1375:8)[4096] g_tc_dlog` (src/jit.c:1375).
pub(super) static G_TC_DLOG: crate::util::RacyCell<[GTcDlogT; 4096]> =
    // SAFETY: all-zero bytes are a valid `[GTcDlogT; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[65536] g_tc_dbytes` (src/jit.c:1376).
pub(super) static G_TC_DBYTES: crate::util::RacyCell<[u8; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u8; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_tc_ndlog` (src/jit.c:1377).
pub(super) static G_TC_NDLOG: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t g_tc_nbytes` (src/jit.c:1378).
pub(super) static G_TC_NBYTES: AtomicU32 = AtomicU32::new(0);

/// C `static int g_tc_dbar` (src/jit.c:1379).
pub(super) static G_TC_DBAR: AtomicI32 = AtomicI32::new(0);

/// C `static int g_tc_rec` (src/jit.c:1380).
pub(super) static G_TC_REC: AtomicI32 = AtomicI32::new(0);

/// C `static int g_tc_learned` (src/jit.c:1381).
pub(super) static G_TC_LEARNED: AtomicI32 = AtomicI32::new(0);

/// C `static int g_trap_block` (src/jit.c:1384).
pub(super) static G_TRAP_BLOCK: AtomicI32 = AtomicI32::new(0);

/// Port of C `jit_decode` (src/jit.c:1386).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_decode(pc: u64, out: *mut X86Insn, mode32: i32) -> i32 {
    todo!("port jit_decode")
}

/// C `static uint64_t * g_tc_noload` (src/jit.c:1419).
pub(super) static G_TC_NOLOAD: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_tc_noload_cap` (src/jit.c:1420).
pub(super) static G_TC_NOLOAD_CAP: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_tc_noload_n` (src/jit.c:1420).
pub(super) static G_TC_NOLOAD_N: AtomicUsize = AtomicUsize::new(0);

/// Port of C `tc_noload_has` (src/jit.c:1421).
pub(super) fn tc_noload_has(key: u64) -> i32 {
    todo!("port tc_noload_has")
}

/// Port of C `tc_noload_add` (src/jit.c:1431).
pub(super) fn tc_noload_add(key: u64) {
    todo!("port tc_noload_add")
}

/// Port of C `psc_alloc` (src/jit.c:1456).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn psc_alloc() -> *mut JitPscEnt {
    todo!("port psc_alloc")
}

/// Port of C `psc_clear_all` (src/jit.c:1476).
pub(super) fn psc_clear_all() {
    todo!("port psc_clear_all")
}

/// C `static void *** g_ras_cells` (src/jit.c:1484).
pub(super) static G_RAS_CELLS: core::sync::atomic::AtomicPtr<*mut *mut c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_n_ras_cells` (src/jit.c:1485).
pub(super) static G_N_RAS_CELLS: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_cap_ras_cells` (src/jit.c:1485).
pub(super) static G_CAP_RAS_CELLS: AtomicUsize = AtomicUsize::new(0);

/// Port of C `ras_cell_register` (src/jit.c:1486).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ras_cell_register(cell: *mut *mut c_void) {
    todo!("port ras_cell_register")
}

/// C `static uint64_t g_self_rip` (src/jit.c:1497).
pub(super) static G_SELF_RIP: AtomicU64 = AtomicU64::new(0);

/// C `static uint32_t * g_body_entry` (src/jit.c:1498).
pub(super) static G_BODY_ENTRY: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_loop_entry` (src/jit.c:1499).
pub(super) static G_LOOP_ENTRY: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_stop_patch` (src/jit.c:1500).
pub(super) static G_STOP_PATCH: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `HOT_WINDOW` (src/jit.c:1540).
pub(super) const HOT_WINDOW: u64 = 1024u64;

/// C `HOT_ROOM` (src/jit.c:1541).
pub(super) const HOT_ROOM: u64 = 256u64;

/// C `HOT_REACH` (src/jit.c:1542).
pub(super) const HOT_REACH: u64 = 20u64 << 10u64;

/// C `HOT_FAR` (src/jit.c:1543).
pub(super) const HOT_FAR: u64 = 30u64 << 10u64;

/// C `TIER_WINDOW` (src/jit.c:1549).
pub(super) const TIER_WINDOW: u64 = 8192u64;

/// C `TIER_REACH` (src/jit.c:1550).
pub(super) const TIER_REACH: u64 = 768u64 << 10u64;

/// C `TIER_FAR` (src/jit.c:1551).
pub(super) const TIER_FAR: u64 = 900u64 << 10u64;

/// C `static int g_split` (src/jit.c:1552).
pub(super) static G_SPLIT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_split_fail` (src/jit.c:1552).
pub(super) static G_SPLIT_FAIL: AtomicI32 = AtomicI32::new(0);

/// C `static int g_split_ban` (src/jit.c:1552).
pub(super) static G_SPLIT_BAN: AtomicI32 = AtomicI32::new(0);

/// C `static int g_tier2` (src/jit.c:1553).
pub(super) static G_TIER2: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_tier_whole` (src/jit.c:1554).
pub(super) static G_TIER_WHOLE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_guards` (src/jit.c:1555).
pub(super) static G_TIER_GUARDS: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_hoists` (src/jit.c:1555).
pub(super) static G_TIER_HOISTS: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_words` (src/jit.c:1555).
pub(super) static G_TIER_WORDS: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_insns` (src/jit.c:1555).
pub(super) static G_TIER_INSNS: AtomicU64 = AtomicU64::new(0);

/// C `static uint32_t * g_split_pro` (src/jit.c:1557).
pub(super) static G_SPLIT_PRO: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_split_pro_w` (src/jit.c:1558).
pub(super) static G_SPLIT_PRO_W: AtomicU32 = AtomicU32::new(0);

/// C `ColdExit` (jit.c:1560).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ColdExit {
    pub site: *mut u32,
    pub intr: *mut u32,
    pub rip: u64,
    pub tag_blk: *mut c_void,
    pub tag_idx: i32,
    pub extra: i32,
    pub link: u8,
    pub stop: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(ColdExit, site) == 0);
    assert!(core::mem::offset_of!(ColdExit, intr) == 8);
    assert!(core::mem::offset_of!(ColdExit, rip) == 16);
    assert!(core::mem::offset_of!(ColdExit, tag_blk) == 24);
    assert!(core::mem::offset_of!(ColdExit, tag_idx) == 32);
    assert!(core::mem::offset_of!(ColdExit, extra) == 36);
    assert!(core::mem::offset_of!(ColdExit, link) == 40);
    assert!(core::mem::offset_of!(ColdExit, stop) == 41);
    assert!(core::mem::size_of::<ColdExit>() == 48);
    assert!(core::mem::align_of::<ColdExit>() == 8);
};

impl Default for ColdExit {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `COLD_EXIT_MAX` (src/jit.c:1568).
pub(super) const COLD_EXIT_MAX: u64 = 24u64;

/// C `static ColdExit[24] g_cold_exit` (src/jit.c:1569).
pub(super) static G_COLD_EXIT: crate::util::RacyCell<[ColdExit; 24]> =
    // SAFETY: all-zero bytes are a valid `[ColdExit; 24]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_cold_exit` (src/jit.c:1570).
pub(super) static G_N_COLD_EXIT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_split_hot` (src/jit.c:1571).
pub(super) static G_SPLIT_HOT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_split_probe` (src/jit.c:1572).
pub(super) static G_SPLIT_PROBE: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t * g_hot_stop` (src/jit.c:1573).
pub(super) static G_HOT_STOP: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_hot_body` (src/jit.c:1574).
pub(super) static G_HOT_BODY: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_isl_floor` (src/jit.c:1575).
pub(super) static G_ISL_FLOOR: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_isl_was` (src/jit.c:1575).
pub(super) static G_ISL_WAS: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_cold_at` (src/jit.c:1576).
pub(super) static G_COLD_AT: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_cold_end` (src/jit.c:1576).
pub(super) static G_COLD_END: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `split_island` (src/jit.c:1580).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn split_island(at: *mut u32, target: *mut u32) -> *mut u32 {
    todo!("port split_island")
}

/// Port of C `split_go_cold` (src/jit.c:1595).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn split_go_cold(b: *mut A64Buf) {
    todo!("port split_go_cold")
}

/// Port of C `hot_split_on` (src/jit.c:1604).
pub(super) fn hot_split_on() -> i32 {
    todo!("port hot_split_on")
}

/// Port of C `fn_fill_on` (src/jit.c:1610).
pub(super) fn fn_fill_on() -> i32 {
    todo!("port fn_fill_on")
}

/// C `static JitLayout * g_place` (src/jit.c:1616).
pub(super) static G_PLACE: core::sync::atomic::AtomicPtr<JitLayout> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_place_pro` (src/jit.c:1617).
pub(super) static G_PLACE_PRO: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_place_pro_w` (src/jit.c:1618).
pub(super) static G_PLACE_PRO_W: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t * g_cont_h` (src/jit.c:1619).
pub(super) static G_CONT_H: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_cont_r` (src/jit.c:1620).
pub(super) static G_CONT_R: AtomicU32 = AtomicU32::new(0);

/// C `static uint64_t g_cont_rip` (src/jit.c:1621).
pub(super) static G_CONT_RIP: AtomicU64 = AtomicU64::new(0);

/// C `static JitLayout * g_cont_new` (src/jit.c:1622).
pub(super) static G_CONT_NEW: core::sync::atomic::AtomicPtr<JitLayout> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_tail_gap` (src/jit.c:1623).
pub(super) static G_TAIL_GAP: AtomicU32 = AtomicU32::new(0);

/// C `SIDE_MAX` (src/jit.c:1624).
pub(super) const SIDE_MAX: u64 = 6u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:1625:8)` (jit.c:1625).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GSideT {
    pub site: *mut u32,
    pub taken: u64,
    pub idx: i32,
    pub stub: *mut u32,
    pub patch_b: *mut u32,
    pub rec: i32,
    pub rec_ccop: u32,
    pub rec_src: i32,
    pub rec_dst: i32,
    pub rec_imm_pending: i32,
    pub rec_imm: u64,
    pub jcc_rip: u64,
    pub probe: i32,
    pub ft_site: *mut u32,
    pub ft_rip: u64,
    pub fpb: i32,
    pub fpb_chk: u16,
    pub fpb_end: i32,
    pub l0: [i8; 16],
    pub l0_dbl: [u8; 16],
    pub l0_dirty: u16,
    pub yc_dirty: u16,
}

const _: () = {
    assert!(core::mem::offset_of!(GSideT, site) == 0);
    assert!(core::mem::offset_of!(GSideT, taken) == 8);
    assert!(core::mem::offset_of!(GSideT, idx) == 16);
    assert!(core::mem::offset_of!(GSideT, stub) == 24);
    assert!(core::mem::offset_of!(GSideT, patch_b) == 32);
    assert!(core::mem::offset_of!(GSideT, rec) == 40);
    assert!(core::mem::offset_of!(GSideT, rec_ccop) == 44);
    assert!(core::mem::offset_of!(GSideT, rec_src) == 48);
    assert!(core::mem::offset_of!(GSideT, rec_dst) == 52);
    assert!(core::mem::offset_of!(GSideT, rec_imm_pending) == 56);
    assert!(core::mem::offset_of!(GSideT, rec_imm) == 64);
    assert!(core::mem::offset_of!(GSideT, jcc_rip) == 72);
    assert!(core::mem::offset_of!(GSideT, probe) == 80);
    assert!(core::mem::offset_of!(GSideT, ft_site) == 88);
    assert!(core::mem::offset_of!(GSideT, ft_rip) == 96);
    assert!(core::mem::offset_of!(GSideT, fpb) == 104);
    assert!(core::mem::offset_of!(GSideT, fpb_chk) == 108);
    assert!(core::mem::offset_of!(GSideT, fpb_end) == 112);
    assert!(core::mem::offset_of!(GSideT, l0) == 116);
    assert!(core::mem::offset_of!(GSideT, l0_dbl) == 132);
    assert!(core::mem::offset_of!(GSideT, l0_dirty) == 148);
    assert!(core::mem::offset_of!(GSideT, yc_dirty) == 150);
    assert!(core::mem::size_of::<GSideT>() == 152);
    assert!(core::mem::align_of::<GSideT>() == 8);
};

impl Default for GSideT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:1625:8)[6] g_side` (src/jit.c:1629).
pub(super) static G_SIDE: crate::util::RacyCell<[GSideT; 6]> =
    // SAFETY: all-zero bytes are a valid `[GSideT; 6]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_side` (src/jit.c:1630).
pub(super) static G_N_SIDE: AtomicI32 = AtomicI32::new(0);

/// C `FLIP_N` (src/jit.c:1632).
pub(super) const FLIP_N: u64 = 4096u64;

/// C `PROBE_BIT` (src/jit.c:1633).
pub(super) const PROBE_BIT: u64 = 10u64;

/// C `WATCH_BIT` (src/jit.c:1634).
pub(super) const WATCH_BIT: u64 = 16u64;

/// C `FLIP_REARMS` (src/jit.c:1635).
pub(super) const FLIP_REARMS: u64 = 3u64;

/// C `PROBE_MAX` (src/jit.c:1636).
pub(super) const PROBE_MAX: u64 = 65536u64;

/// C `FLIP_NONE` (src/jit.c).
pub(super) const FLIP_NONE: i64 = 0;

/// C `FLIP_DECIDED_ORIG` (src/jit.c).
pub(super) const FLIP_DECIDED_ORIG: i64 = 1;

/// C `FLIP_DECIDED_INV` (src/jit.c).
pub(super) const FLIP_DECIDED_INV: i64 = 2;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:1638:8)` (jit.c:1638).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GFlipT {
    pub rip: u64,
    pub state: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(GFlipT, rip) == 0);
    assert!(core::mem::offset_of!(GFlipT, state) == 8);
    assert!(core::mem::size_of::<GFlipT>() == 16);
    assert!(core::mem::align_of::<GFlipT>() == 8);
};

impl Default for GFlipT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:1638:8)[4096] g_flip` (src/jit.c:1638).
pub(super) static G_FLIP: crate::util::RacyCell<[GFlipT; 4096]> =
    // SAFETY: all-zero bytes are a valid `[GFlipT; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_churn_suppress` (src/jit.c:1639).
pub(super) static G_CHURN_SUPPRESS: AtomicI32 = AtomicI32::new(0);

/// C `static int g_n_probes` (src/jit.c:1640).
pub(super) static G_N_PROBES: AtomicI32 = AtomicI32::new(0);

/// Port of C `flip_disabled` (src/jit.c:1641).
pub(super) fn flip_disabled() -> i32 {
    todo!("port flip_disabled")
}

/// Port of C `flip_find` (src/jit.c:1647).
pub(super) fn flip_find(rip: u64, insert: i32) -> i32 {
    todo!("port flip_find")
}

/// Port of C `flip_state` (src/jit.c:1660).
pub(super) fn flip_state(rip: u64) -> i32 {
    todo!("port flip_state")
}

/// Port of C `superblock_enabled` (src/jit.c:1665).
pub(super) fn superblock_enabled() -> i32 {
    todo!("port superblock_enabled")
}

/// Port of C `jcc_flip_wanted` (src/jit.c:1671).
pub(super) fn jcc_flip_wanted(jcc_rip: u64) -> i32 {
    todo!("port jcc_flip_wanted")
}

/// Port of C `superblock_back_enabled` (src/jit.c:1691).
pub(super) fn superblock_back_enabled() -> i32 {
    todo!("port superblock_back_enabled")
}

/// C `static uint32_t[256] g_push_fix` (src/jit.c:1697).
pub(super) static G_PUSH_FIX: crate::util::RacyCell<[u32; 256]> =
    // SAFETY: all-zero bytes are a valid `[u32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_push_fix` (src/jit.c:1698).
pub(super) static G_N_PUSH_FIX: AtomicI32 = AtomicI32::new(0);

/// C `static int32_t g_rsp_pend` (src/jit.c:1709).
pub(super) static G_RSP_PEND: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:1710
/// C `static int g_lazy_end` (src/jit.c:1710).
pub(super) static G_LAZY_END: AtomicI32 = AtomicI32::new(0);

/// C `static uint8_t[256] g_lazy_root` (src/jit.c:1711).
pub(super) static G_LAZY_ROOT: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `emit_add_simm` (src/jit.c:1712).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_add_simm(b: *mut A64Buf, rd: i32, rn: i32, v: i32) {
    todo!("port emit_add_simm")
}

/// C `CP_MARK_SIZE` (src/jit.c:1725).
pub(super) const CP_MARK_SIZE: u64 = 1u64 << 18u64;

/// C `static uint64_t[262144] g_cp_marks` (src/jit.c:1726).
pub(super) static G_CP_MARKS: crate::util::RacyCell<[u64; 262144]> =
    // SAFETY: all-zero bytes are a valid `[u64; 262144]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned int g_cp_n` (src/jit.c:1727).
pub(super) static G_CP_N: AtomicU32 = AtomicU32::new(0);

/// C `static int g_cp_guard` (src/jit.c:1728).
pub(super) static G_CP_GUARD: AtomicI32 = AtomicI32::new(0);

/// Port of C `cp_marked` (src/jit.c:1729).
pub(super) fn cp_marked(key: u64) -> i32 {
    todo!("port cp_marked")
}

/// Port of C `cp_mark` (src/jit.c:1740).
pub(super) fn cp_mark(key: u64) {
    todo!("port cp_mark")
}

/// Port of C `mem_guard_needed` (src/jit.c:1750).
pub(super) fn mem_guard_needed() -> i32 {
    todo!("port mem_guard_needed")
}

/// C `static int g_low_top` (src/jit.c:1751).
pub(super) static G_LOW_TOP: AtomicI32 = AtomicI32::new(0);

/// C `static int g_lowspec` (src/jit.c:1773).
pub(super) static G_LOWSPEC: AtomicI32 = AtomicI32::new(0);

/// C `static int g_blk_lowspec` (src/jit.c:1773).
pub(super) static G_BLK_LOWSPEC: AtomicI32 = AtomicI32::new(0);

/// C `static const X86Insn * g_cur_insns` (src/jit.c:1775).
pub(super) static G_CUR_INSNS: core::sync::atomic::AtomicPtr<X86Insn> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_cur_insns_n` (src/jit.c:1776).
pub(super) static G_CUR_INSNS_N: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_ls_made` (src/jit.c:1777).
pub(super) static G_LS_MADE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_ls_faults` (src/jit.c:1777).
pub(super) static G_LS_FAULTS: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_ls_inexact` (src/jit.c:1777).
pub(super) static G_LS_INEXACT: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_ls_marked` (src/jit.c:1777).
pub(super) static G_LS_MARKED: AtomicU64 = AtomicU64::new(0);

/// C `LS_N` (src/jit.c:1778).
pub(super) const LS_N: u64 = 1u64 << 18u64;

/// C `LS_BLK` (src/jit.c:1779).
pub(super) const LS_BLK: u64 = 1u64 << 62u64;

/// C `static uint64_t[262144] g_ls_marks` (src/jit.c:1780).
pub(super) static G_LS_MARKS: crate::util::RacyCell<[u64; 262144]> =
    // SAFETY: all-zero bytes are a valid `[u64; 262144]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ls_full` (src/jit.c:1781).
pub(super) static G_LS_FULL: AtomicI32 = AtomicI32::new(0);

/// C `LS_REGION_MAX` (src/jit.c:1787).
pub(super) const LS_REGION_MAX: u64 = 8192u64;

/// C `static uint16_t[4096] g_ls_region` (src/jit.c:1788).
pub(super) static G_LS_REGION: crate::util::RacyCell<[u16; 4096]> =
    // SAFETY: all-zero bytes are a valid `[u16; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ls_region` (src/jit.c:1789).
pub(super) fn ls_region(rip: u64) -> u32 {
    todo!("port ls_region")
}

/// Port of C `lowspec_code` (src/jit.c:1790).
pub(super) fn lowspec_code(rip: u64) -> i32 {
    todo!("port lowspec_code")
}

/// Port of C `ls_has` (src/jit.c:1796).
pub(super) fn ls_has(key: u64) -> i32 {
    todo!("port ls_has")
}

/// Port of C `ls_add` (src/jit.c:1807).
pub(super) fn ls_add(key: u64) {
    todo!("port ls_add")
}

/// Port of C `lowspec_insn` (src/jit.c:1818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lowspec_insn(insn: *const X86Insn) -> i32 {
    todo!("port lowspec_insn")
}

/// C `static int g_lowstack` (src/jit.c:1836).
pub(super) static G_LOWSTACK: AtomicI32 = AtomicI32::new(0);

/// C `static int g_lowstack_from` (src/jit.c:1836).
pub(super) static G_LOWSTACK_FROM: AtomicI32 = AtomicI32::new(0);

/// C `static int g_lowstack_check` (src/jit.c:1836).
pub(super) static G_LOWSTACK_CHECK: AtomicI32 = AtomicI32::new(0);

/// C `static int g_m32low` (src/jit.c:1836).
pub(super) static G_M32LOW: AtomicI32 = AtomicI32::new(0);

/// C `static int g_lowptr` (src/jit.c:1850).
pub(super) static G_LOWPTR: AtomicI32 = AtomicI32::new(0);

/// C `static int g_lowptr_process` (src/jit.c:1851).
pub(super) static G_LOWPTR_PROCESS: AtomicI32 = AtomicI32::new(0);

// TODO(port): C macro LOW_DELTA_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , low_stack_delta ) ) (src/jit.c:1852)

/// Port of C `lowptr_on` (src/jit.c:1856).
pub(super) fn lowptr_on() -> i32 {
    todo!("port lowptr_on")
}

/// Port of C `stack_plain_ok` (src/jit.c:1864).
pub(super) fn stack_plain_ok() -> i32 {
    todo!("port stack_plain_ok")
}

/// C `AL_MARK_SIZE` (src/jit.c:1870).
pub(super) const AL_MARK_SIZE: u64 = 1u64 << 18u64;

/// C `static uint64_t[262144] g_al_marks` (src/jit.c:1871).
pub(super) static G_AL_MARKS: crate::util::RacyCell<[u64; 262144]> =
    // SAFETY: all-zero bytes are a valid `[u64; 262144]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/jit.c:1872
/// C `static pthread_mutex_t jit_lock` (src/jit.c:1872).
pub(super) static JIT_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/jit.c:1874
/// C `static int g_jl_log` (src/jit.c:1874).
pub(super) static G_JL_LOG: AtomicI32 = AtomicI32::new(0);

/// C `static unsigned long long g_jl_acq` (src/jit.c:1875).
pub(super) static G_JL_ACQ: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long g_jl_waits` (src/jit.c:1875).
pub(super) static G_JL_WAITS: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long g_jl_xlat_null` (src/jit.c:1875).
pub(super) static G_JL_XLAT_NULL: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_jl_owner` (src/jit.c:1876).
pub(super) static G_JL_OWNER: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_jl_since` (src/jit.c:1876).
pub(super) static G_JL_SINCE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_jl_rip` (src/jit.c:1876).
pub(super) static G_JL_RIP: AtomicU64 = AtomicU64::new(0);

/// C `static int g_jl_phase` (src/jit.c:1877).
pub(super) static G_JL_PHASE: AtomicI32 = AtomicI32::new(0);

thread_local! {
    /// C `static __thread int jl_held` (src/jit.c:1878).
    pub(super) static JL_HELD: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// C `static OcerzCPU *volatile g_jl_owner_cpu` (src/jit.c:1879).
pub(super) static G_JL_OWNER_CPU: core::sync::atomic::AtomicPtr<Cpu> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_jit_lock_held_self` (src/jit.c:1881).
pub fn jit_lock_held_self() -> i32 {
    todo!("port ocerz_jit_lock_held_self")
}

/// Port of C `ocerz_jit_lock_depth_ptr` (src/jit.c:1886).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_lock_depth_ptr() -> *const i32 {
    todo!("port ocerz_jit_lock_depth_ptr")
}

/// Port of C `ocerz_jit_lock_owner_cpu` (src/jit.c:1891).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_lock_owner_cpu() -> *mut Cpu {
    todo!("port ocerz_jit_lock_owner_cpu")
}

/// Port of C `jl_recursive_warn` (src/jit.c:1898).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jl_recursive_warn(where_: *const c_char) {
    todo!("port jl_recursive_warn")
}

/// Port of C `jl_tid` (src/jit.c:1912).
pub(super) fn jl_tid() -> u64 {
    todo!("port jl_tid")
}

/// Port of C `jl_dump` (src/jit.c:1919).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jl_dump(tag: *const c_char, wait_ns: u64) {
    todo!("port jl_dump")
}

/// C `static int g_jl_waiting` (src/jit.c:1958).
pub(super) static G_JL_WAITING: AtomicI32 = AtomicI32::new(0);

/// Port of C `jl_wait` (src/jit.c:1960).
pub(super) fn jl_wait() {
    todo!("port jl_wait")
}

/// Port of C `jl_acquire` (src/jit.c:1986).
pub(super) fn jl_acquire(site: i32) {
    todo!("port jl_acquire")
}

/// Port of C `jl_try_acquire` (src/jit.c:2006).
pub(super) fn jl_try_acquire() -> i32 {
    todo!("port jl_try_acquire")
}

/// Port of C `jl_release` (src/jit.c:2017).
pub(super) fn jl_release() {
    todo!("port jl_release")
}

// TODO(port): initializer at src/jit.c:2029
/// C `static int g_xlp_log` (src/jit.c:2029).
pub(super) static G_XLP_LOG: AtomicI32 = AtomicI32::new(0);

/// C `XLP_SIZE` (src/jit.c:2030).
pub(super) const XLP_SIZE: u64 = 1u64 << 17u64;

/// C `static uint64_t[131072] g_xlp` (src/jit.c:2031).
pub(super) static G_XLP: crate::util::RacyCell<[u64; 131072]> =
    // SAFETY: all-zero bytes are a valid `[u64; 131072]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `xlatpage_note` (src/jit.c:2033).
pub(super) fn xlatpage_note(rip: u64) {
    todo!("port xlatpage_note")
}

/// Port of C `jl_lock_step` (src/jit.c:2055).
pub(super) fn jl_lock_step(rip: u64) {
    todo!("port jl_lock_step")
}

/// Port of C `jl_unlock_step` (src/jit.c:2074).
pub(super) fn jl_unlock_step() {
    todo!("port jl_unlock_step")
}

/// C `static int g_align_guard` (src/jit.c:2088).
pub(super) static G_ALIGN_GUARD: AtomicI32 = AtomicI32::new(0);

/// Port of C `vec_tso_relaxed` (src/jit.c:2089).
pub(super) fn vec_tso_relaxed() -> i32 {
    todo!("port vec_tso_relaxed")
}

/// C `static int g_vec_int_move` (src/jit.c:2095).
pub(super) static G_VEC_INT_MOVE: AtomicI32 = AtomicI32::new(0);

/// Port of C `vec_plain_size` (src/jit.c:2096).
pub(super) fn vec_plain_size(size: i32) -> i32 {
    todo!("port vec_plain_size")
}

/// C `static unsigned long long ps_align_patches` (src/jit.c:2104).
pub(super) static PS_ALIGN_PATCHES: AtomicU64 = AtomicU64::new(0);

/// C `static int g_blk_ordered_loads` (src/jit.c:2105).
pub(super) static G_BLK_ORDERED_LOADS: AtomicI32 = AtomicI32::new(0);

/// C `static int g_al_all` (src/jit.c:2106).
pub(super) static G_AL_ALL: AtomicI32 = AtomicI32::new(0);

/// C `static int g_al_n` (src/jit.c:2106).
pub(super) static G_AL_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_align_blk` (src/jit.c:2106).
pub(super) static G_ALIGN_BLK: AtomicI32 = AtomicI32::new(0);

/// C `static int g_align_any` (src/jit.c:2106).
pub(super) static G_ALIGN_ANY: AtomicI32 = AtomicI32::new(0);

/// C `AL_BLK_TAG` (src/jit.c:2107).
pub(super) const AL_BLK_TAG: u64 = 1u64 << 62u64;

/// Port of C `al_marked` (src/jit.c:2108).
pub(super) fn al_marked(key: u64) -> i32 {
    todo!("port al_marked")
}

/// Port of C `al_mark` (src/jit.c:2120).
pub(super) fn al_mark(key: u64) {
    todo!("port al_mark")
}

/// Port of C `stack_plain_access_ok` (src/jit.c:2131).
pub(super) fn stack_plain_access_ok() -> i32 {
    todo!("port stack_plain_access_ok")
}

/// C `static const X86Operand * g_dep_plain_op` (src/jit.c:2133).
pub(super) static G_DEP_PLAIN_OP: core::sync::atomic::AtomicPtr<X86Operand> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `rbp_local` (src/jit.c:2145).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rbp_local(m: *const X86Operand) -> i32 {
    todo!("port rbp_local")
}

/// Port of C `mem_plain_access_ok` (src/jit.c:2152).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mem_plain_access_ok(m: *const X86Operand) -> i32 {
    todo!("port mem_plain_access_ok")
}

/// Port of C `mem_fast_forms_ok` (src/jit.c:2159).
pub(super) fn mem_fast_forms_ok() -> i32 {
    todo!("port mem_fast_forms_ok")
}

/// Port of C `stack_guard_needed` (src/jit.c:2160).
pub(super) fn stack_guard_needed() -> i32 {
    todo!("port stack_guard_needed")
}

/// Port of C `stack_plain_now` (src/jit.c:2161).
pub(super) fn stack_plain_now() -> i32 {
    todo!("port stack_plain_now")
}

/// C `static const uint32_t * g_push_entry` (src/jit.c:2162).
pub(super) static G_PUSH_ENTRY: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2163:8)` (jit.c:2163).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GStopExtraT {
    pub site: *mut u32,
    pub target: *mut u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GStopExtraT, site) == 0);
    assert!(core::mem::offset_of!(GStopExtraT, target) == 8);
    assert!(core::mem::size_of::<GStopExtraT>() == 16);
    assert!(core::mem::align_of::<GStopExtraT>() == 8);
};

impl Default for GStopExtraT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2163:8)[6] g_stop_extra` (src/jit.c:2163).
pub(super) static G_STOP_EXTRA: crate::util::RacyCell<[GStopExtraT; 6]> =
    // SAFETY: all-zero bytes are a valid `[GStopExtraT; 6]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_stop_extra` (src/jit.c:2164).
pub(super) static G_N_STOP_EXTRA: AtomicI32 = AtomicI32::new(0);

/// Port of C `stop_extra_add` (src/jit.c:2165).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stop_extra_add(site: *mut u32, target: *mut u32) {
    todo!("port stop_extra_add")
}

/// C `static uint32_t * g_stop_target` (src/jit.c:2169).
pub(super) static G_STOP_TARGET: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `stop_retarget` (src/jit.c:2171).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stop_retarget(insn: u32, site: *const u32, target: *const u32) -> u32 {
    todo!("port stop_retarget")
}

// TODO(port): initializer at src/jit.c:2185
/// C `static int g_mem_hoist_greg` (src/jit.c:2185).
pub(super) static G_MEM_HOIST_GREG: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ea_lowhoisted` (src/jit.c:2186).
pub(super) static G_EA_LOWHOISTED: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ea_lowhoisted_reg` (src/jit.c:2186).
pub(super) static G_EA_LOWHOISTED_REG: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ea_target` (src/jit.c:2188).
pub(super) static G_EA_TARGET: AtomicI32 = AtomicI32::new(0);

/// C `static int g_mem_hoist_aux_disp` (src/jit.c:2189).
pub(super) static G_MEM_HOIST_AUX_DISP: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2190
/// C `static int g_mem_hoist_aux_index` (src/jit.c:2190).
pub(super) static G_MEM_HOIST_AUX_INDEX: AtomicI32 = AtomicI32::new(0);

/// C `static int g_mem_hoist_aux_scale` (src/jit.c:2191).
pub(super) static G_MEM_HOIST_AUX_SCALE: AtomicI32 = AtomicI32::new(0);

/// C `JMEMBASE` (src/jit.c:2192).
pub(super) const JMEMBASE: u64 = 17u64;

/// C `JMEMAUX` (src/jit.c:2193).
pub(super) const JMEMAUX: u64 = 29u64;

/// C `WLIM` (src/jit.c:2195).
pub(super) const WLIM: u64 = 29u64;

/// C `JMEMBASE2` (src/jit.c:2197).
pub(super) const JMEMBASE2: u64 = 16u64;

/// C `JMEMBASE3` (src/jit.c:2198).
pub(super) const JMEMBASE3: u64 = 30u64;

/// C `LLH_MAX` (src/jit.c:2232).
pub(super) const LLH_MAX: u64 = 3u64;

/// C `LLH_REACH` (src/jit.c:2233).
pub(super) const LLH_REACH: u64 = 1u64 << 31u64;

// TODO(port): initializer at src/jit.c:2234
/// C `static const int[3] g_llh_hreg` (src/jit.c:2234).
pub(super) static G_LLH_HREG: crate::util::RacyCell<[i32; 3]> =
    // SAFETY: all-zero bytes are a valid `[i32; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_llh_n` (src/jit.c:2235).
pub(super) static G_LLH_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_llh_live` (src/jit.c:2235).
pub(super) static G_LLH_LIVE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_llh_wide` (src/jit.c:2235).
pub(super) static G_LLH_WIDE: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2235
/// C `static int g_llh_index` (src/jit.c:2235).
pub(super) static G_LLH_INDEX: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2235
/// C `static int g_llh_scale` (src/jit.c:2235).
pub(super) static G_LLH_SCALE: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2235
/// C `static int g_llh_ninsn` (src/jit.c:2235).
pub(super) static G_LLH_NINSN: AtomicI32 = AtomicI32::new(0);

/// C `static const OcerzCPU * g_xlat_cpu` (src/jit.c:2236).
pub(super) static G_XLAT_CPU: core::sync::atomic::AtomicPtr<Cpu> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static const X86Insn * g_llh_insns` (src/jit.c:2237).
pub(super) static G_LLH_INSNS: core::sync::atomic::AtomicPtr<X86Insn> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int[3] g_llh_greg` (src/jit.c:2238).
pub(super) static G_LLH_GREG: crate::util::RacyCell<[i32; 3]> =
    // SAFETY: all-zero bytes are a valid `[i32; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int64_t[3] g_llh_lo` (src/jit.c:2239).
pub(super) static G_LLH_LO: crate::util::RacyCell<[i64; 3]> =
    // SAFETY: all-zero bytes are a valid `[i64; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int64_t[3] g_llh_hi` (src/jit.c:2239).
pub(super) static G_LLH_HI: crate::util::RacyCell<[i64; 3]> =
    // SAFETY: all-zero bytes are a valid `[i64; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[3] g_llh_ix` (src/jit.c:2240).
pub(super) static G_LLH_IX: crate::util::RacyCell<[u8; 3]> =
    // SAFETY: all-zero bytes are a valid `[u8; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[3] g_llh_pre` (src/jit.c:2240).
pub(super) static G_LLH_PRE: crate::util::RacyCell<[u8; 3]> =
    // SAFETY: all-zero bytes are a valid `[u8; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[3] g_llh_quick` (src/jit.c:2240).
pub(super) static G_LLH_QUICK: crate::util::RacyCell<[u8; 3]> =
    // SAFETY: all-zero bytes are a valid `[u8; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_llh_cov` (src/jit.c:2241).
pub(super) static G_LLH_COV: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_llh_loose` (src/jit.c:2242).
pub(super) static G_LLH_LOOSE: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `LLH_ARMS_MAX` (src/jit.c:2243).
pub(super) const LLH_ARMS_MAX: u64 = 64u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2244:8)` (jit.c:2244).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GLarmT {
    pub site: *mut u32,
    pub back: *mut u32,
    pub reg: i32,
    pub idx: i32,
    pub base: u8,
    pub other: u8,
    pub scale: u8,
    pub disp: i32,
    pub acc_size: i8,
    pub acc_reg: i8,
    pub acc_store: i8,
}

const _: () = {
    assert!(core::mem::offset_of!(GLarmT, site) == 0);
    assert!(core::mem::offset_of!(GLarmT, back) == 8);
    assert!(core::mem::offset_of!(GLarmT, reg) == 16);
    assert!(core::mem::offset_of!(GLarmT, idx) == 20);
    assert!(core::mem::offset_of!(GLarmT, base) == 24);
    assert!(core::mem::offset_of!(GLarmT, other) == 25);
    assert!(core::mem::offset_of!(GLarmT, scale) == 26);
    assert!(core::mem::offset_of!(GLarmT, disp) == 28);
    assert!(core::mem::offset_of!(GLarmT, acc_size) == 32);
    assert!(core::mem::offset_of!(GLarmT, acc_reg) == 33);
    assert!(core::mem::offset_of!(GLarmT, acc_store) == 34);
    assert!(core::mem::size_of::<GLarmT>() == 40);
    assert!(core::mem::align_of::<GLarmT>() == 8);
};

impl Default for GLarmT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2244:8)[64] g_larm` (src/jit.c:2250).
pub(super) static G_LARM: crate::util::RacyCell<[GLarmT; 64]> =
    // SAFETY: all-zero bytes are a valid `[GLarmT; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_larm` (src/jit.c:2251).
pub(super) static G_N_LARM: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t *[9] g_llh_bail_tb` (src/jit.c:2252).
pub(super) static G_LLH_BAIL_TB: crate::util::RacyCell<[*mut u32; 9]> =
    // SAFETY: all-zero bytes are a valid `[*mut u32; 9]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t *[7] g_llh_bail_cb` (src/jit.c:2252).
pub(super) static G_LLH_BAIL_CB: crate::util::RacyCell<[*mut u32; 7]> =
    // SAFETY: all-zero bytes are a valid `[*mut u32; 7]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_llh_bail_tb` (src/jit.c:2253).
pub(super) static G_N_LLH_BAIL_TB: AtomicI32 = AtomicI32::new(0);

/// C `static int g_n_llh_bail_cb` (src/jit.c:2253).
pub(super) static G_N_LLH_BAIL_CB: AtomicI32 = AtomicI32::new(0);

/// Port of C `llh_slot_ex` (src/jit.c:2255).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn llh_slot_ex(insn: *const X86Insn, op: *const X86Operand, loose: *mut i32) -> i32 {
    todo!("port llh_slot_ex")
}

/// Port of C `llh_slot` (src/jit.c:2267).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn llh_slot(insn: *const X86Insn, op: *const X86Operand) -> i32 {
    todo!("port llh_slot")
}

/// Port of C `llh_uses` (src/jit.c:2272).
pub(super) fn llh_uses(hreg: i32) -> i32 {
    todo!("port llh_uses")
}

/// Port of C `low_hoist_reg` (src/jit.c:2278).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn low_hoist_reg(insn: *const X86Insn, op: *const X86Operand) -> i32 {
    todo!("port low_hoist_reg")
}

/// Port of C `llh_other` (src/jit.c:2284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn llh_other(op: *const X86Operand, k: i32) -> u32 {
    todo!("port llh_other")
}

// TODO(port): initializer at src/jit.c:2290
/// C `static int g_mem_hoist_greg2` (src/jit.c:2290).
pub(super) static G_MEM_HOIST_GREG2: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2291
/// C `static int g_mem_hoist_greg3` (src/jit.c:2291).
pub(super) static G_MEM_HOIST_GREG3: AtomicI32 = AtomicI32::new(0);

/// Port of C `hoist_signature` (src/jit.c:2293).
pub(super) fn hoist_signature() -> u64 {
    todo!("port hoist_signature")
}

/// Port of C `hoist_reg_for` (src/jit.c:2305).
pub(super) fn hoist_reg_for(base: u32) -> i32 {
    todo!("port hoist_reg_for")
}

/// Port of C `mem_hoist_view` (src/jit.c:2316).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mem_hoist_view(m: *const X86Operand, tmp: *mut X86Operand) -> *const X86Operand {
    todo!("port mem_hoist_view")
}

/// C `JGB` (src/jit.c:2323).
pub(super) const JGB: u64 = 0u64;

/// Port of C `jgb_usable` (src/jit.c:2324).
pub(super) fn jgb_usable() -> i32 {
    todo!("port jgb_usable")
}

/// Port of C `jgb_zero` (src/jit.c:2326).
pub(super) fn jgb_zero() -> i32 {
    todo!("port jgb_zero")
}

/// Port of C `stack_identity` (src/jit.c:2327).
pub(super) fn stack_identity() -> i32 {
    todo!("port stack_identity")
}

/// Port of C `ocerz_jgb_trap` (src/jit.c:2336).
pub fn jgb_trap(rip: u64, x0: u64) {
    todo!("port ocerz_jgb_trap")
}

/// Port of C `emit_reload_jgb` (src/jit.c:2342).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_reload_jgb(b: *mut A64Buf) {
    todo!("port emit_reload_jgb")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2355:8)` (jit.c:2355).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GJccEdgeT {
    pub target_rip: u64,
    pub patch_b: *mut u32,
    pub cond_site: *mut u32,
    pub kind: u8,
    pub pin_class: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(GJccEdgeT, target_rip) == 0);
    assert!(core::mem::offset_of!(GJccEdgeT, patch_b) == 8);
    assert!(core::mem::offset_of!(GJccEdgeT, cond_site) == 16);
    assert!(core::mem::offset_of!(GJccEdgeT, kind) == 24);
    assert!(core::mem::offset_of!(GJccEdgeT, pin_class) == 25);
    assert!(core::mem::size_of::<GJccEdgeT>() == 32);
    assert!(core::mem::align_of::<GJccEdgeT>() == 8);
};

impl Default for GJccEdgeT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2355:8)[2] g_jcc_edge` (src/jit.c:2361).
pub(super) static G_JCC_EDGE: crate::util::RacyCell<[GJccEdgeT; 2]> =
    // SAFETY: all-zero bytes are a valid `[GJccEdgeT; 2]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_jcc_edges` (src/jit.c:2362).
pub(super) static G_N_JCC_EDGES: AtomicI32 = AtomicI32::new(0);

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2364:8)` (jit.c:2364).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GCallEdgeT {
    pub target_rip: u64,
    pub patch_b: *mut u32,
    pub kind: u8,
    pub pin_class: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(GCallEdgeT, target_rip) == 0);
    assert!(core::mem::offset_of!(GCallEdgeT, patch_b) == 8);
    assert!(core::mem::offset_of!(GCallEdgeT, kind) == 16);
    assert!(core::mem::offset_of!(GCallEdgeT, pin_class) == 17);
    assert!(core::mem::size_of::<GCallEdgeT>() == 24);
    assert!(core::mem::align_of::<GCallEdgeT>() == 8);
};

impl Default for GCallEdgeT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2364:8)[2] g_call_edge` (src/jit.c:2369).
pub(super) static G_CALL_EDGE: crate::util::RacyCell<[GCallEdgeT; 2]> =
    // SAFETY: all-zero bytes are a valid `[GCallEdgeT; 2]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_call_edges` (src/jit.c:2370).
pub(super) static G_N_CALL_EDGES: AtomicI32 = AtomicI32::new(0);

/// C `static OcerzJit * g_xlat_jit` (src/jit.c:2372).
pub(super) static G_XLAT_JIT: core::sync::atomic::AtomicPtr<Jit> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static OcerzJit * g_arena_jit` (src/jit.c:2373).
pub(super) static G_ARENA_JIT: core::sync::atomic::AtomicPtr<Jit> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_xlat_mode32` (src/jit.c:2374).
pub(super) static G_XLAT_MODE32: AtomicI32 = AtomicI32::new(0);

/// Port of C `g_xlat_mode32_fwd` (src/jit.c:2375).
pub(super) fn g_xlat_mode32_fwd() -> i32 {
    todo!("port g_xlat_mode32_fwd")
}

/// C `static uint64_t g_xlat_kbit` (src/jit.c:2376).
pub(super) static G_XLAT_KBIT: AtomicU64 = AtomicU64::new(0);

/// C `static int8_t * g_pin` (src/jit.c:2378).
pub(super) static G_PIN: core::sync::atomic::AtomicPtr<i8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint8_t * g_pin_hold` (src/jit.c:2379).
pub(super) static G_PIN_HOLD: core::sync::atomic::AtomicPtr<u8> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_n_pinned` (src/jit.c:2380).
pub(super) static G_N_PINNED: AtomicI32 = AtomicI32::new(0);

/// C `static int g_pin_class` (src/jit.c:2381).
pub(super) static G_PIN_CLASS: AtomicI32 = AtomicI32::new(0);

/// Port of C `rsp_ptr3` (src/jit.c:2382).
pub(super) fn rsp_ptr3() -> i32 {
    todo!("port rsp_ptr3")
}

/// Port of C `rsp_is_ptr` (src/jit.c:2389).
pub(super) fn rsp_is_ptr() -> i32 {
    todo!("port rsp_is_ptr")
}

/// Port of C `g_pin_class_fwd` (src/jit.c:2394).
pub fn g_pin_class_fwd() -> i32 {
    todo!("port g_pin_class_fwd")
}

/// Port of C `val_slot` (src/jit.c:2402).
pub(super) fn val_slot(reg: u32) -> i32 {
    todo!("port val_slot")
}

/// C `int ocerz_jit_time_xlat`.
pub static JIT_TIME_XLAT: AtomicI32 = AtomicI32::new(0);

/// C `uint64_t ocerz_jit_xlat_ns`.
pub static JIT_XLAT_NS: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_jit_retire_ns`.
pub static JIT_RETIRE_NS: AtomicU64 = AtomicU64::new(0);

/// C `static int g_defer` (src/jit.c:2412).
pub(super) static G_DEFER: AtomicI32 = AtomicI32::new(0);

/// C `static int16_t[256] g_mov_sink_at` (src/jit.c:2413).
pub(super) static G_MOV_SINK_AT: crate::util::RacyCell<[i16; 256]> =
    // SAFETY: all-zero bytes are a valid `[i16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_mov_skip` (src/jit.c:2414).
pub(super) static G_MOV_SKIP: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long)[560] ps_ops` (src/jit.c:2415).
pub(super) static PS_OPS: crate::util::RacyCell<[/* _Atomic unsigned long long */ AtomicU64; 560]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic unsigned long long */ AtomicU64; 560]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static char[560][3][96] ps_shapes` (src/jit.c:2416).
pub(super) static PS_SHAPES: crate::util::RacyCell<[[[c_char; 96]; 3]; 560]> =
    // SAFETY: all-zero bytes are a valid `[[[c_char; 96]; 3]; 560]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ps_note_shape` (src/jit.c:2417).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ps_note_shape(insn: *const X86Insn) {
    todo!("port ps_note_shape")
}

/// C `static _Atomic(unsigned long long) ps_slow_insns` (src/jit.c:2428).
pub(super) static PS_SLOW_INSNS: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) ps_steps` (src/jit.c:2429).
pub(super) static PS_STEPS: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) ps_hits` (src/jit.c:2429).
pub(super) static PS_HITS: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) ps_misses` (src/jit.c:2429).
pub(super) static PS_MISSES: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long)[9][2] ps_shape` (src/jit.c:2431).
pub(super) static PS_SHAPE: crate::util::RacyCell<[[/* _Atomic unsigned long long */ AtomicU64; 2]; 9]> =
    // SAFETY: all-zero bytes are a valid `[[/* _Atomic unsigned long long */ AtomicU64; 2]; 9]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/jit.c:2432
/// C `static const char *[9] ps_shape_name` (src/jit.c:2432).
pub(super) static PS_SHAPE_NAME: crate::util::RacyCell<[*const c_char; 9]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 9]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) ps_chain_ok` (src/jit.c:2435).
pub(super) static PS_CHAIN_OK: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) ps_chain_far` (src/jit.c:2435).
pub(super) static PS_CHAIN_FAR: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned long long ps_ras_miss` (src/jit.c:2436).
pub(super) static PS_RAS_MISS: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_ras_stale` (src/jit.c:2436).
pub(super) static PS_RAS_STALE: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_ras_null` (src/jit.c:2436).
pub(super) static PS_RAS_NULL: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_ras_sentinel` (src/jit.c:2436).
pub(super) static PS_RAS_SENTINEL: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_ras_noslot` (src/jit.c:2436).
pub(super) static PS_RAS_NOSLOT: AtomicU64 = AtomicU64::new(0);

/// C `PS_RETSITE_N` (src/jit.c:2437).
pub(super) const PS_RETSITE_N: u64 = 65536u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2438:8)` (jit.c:2438).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PsRetsiteT {
    pub rip: u64,
    pub n: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(PsRetsiteT, rip) == 0);
    assert!(core::mem::offset_of!(PsRetsiteT, n) == 8);
    assert!(core::mem::size_of::<PsRetsiteT>() == 16);
    assert!(core::mem::align_of::<PsRetsiteT>() == 8);
};

impl Default for PsRetsiteT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2438:8)[65536] ps_retsite` (src/jit.c:2438).
pub(super) static PS_RETSITE: crate::util::RacyCell<[PsRetsiteT; 65536]> =
    // SAFETY: all-zero bytes are a valid `[PsRetsiteT; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ps_retsite_counter` (src/jit.c:2439).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ps_retsite_counter(rip: u64) -> *mut u64 {
    todo!("port ps_retsite_counter")
}

/// C `static unsigned long long ps_chain_veneer` (src/jit.c:2448).
pub(super) static PS_CHAIN_VENEER: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_res` (src/jit.c:2449).
pub(super) static PS_CONT_RES: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_res_words` (src/jit.c:2449).
pub(super) static PS_CONT_RES_WORDS: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_place` (src/jit.c:2449).
pub(super) static PS_CONT_PLACE: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_waste` (src/jit.c:2449).
pub(super) static PS_CONT_WASTE: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_over` (src/jit.c:2449).
pub(super) static PS_CONT_OVER: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_skip` (src/jit.c:2450).
pub(super) static PS_CONT_SKIP: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_detach` (src/jit.c:2450).
pub(super) static PS_CONT_DETACH: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_replace` (src/jit.c:2450).
pub(super) static PS_CONT_REPLACE: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long ps_cont_promote` (src/jit.c:2450).
pub(super) static PS_CONT_PROMOTE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t ps_t0` (src/jit.c:2451).
pub(super) static PS_T0: AtomicU64 = AtomicU64::new(0);

/// Port of C `jit_trace_one` (src/jit.c:2453).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_trace_one(insn: *const X86Insn) {
    todo!("port jit_trace_one")
}

/// Port of C `jit_perfstat_one` (src/jit.c:2460).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_perfstat_one(insn: *const X86Insn) {
    todo!("port jit_perfstat_one")
}

/// C `JitThr` (jit.c:2497).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitThr {
    pub frames: i32,
    pub parked: i32,
    pub dead: i32,
    pub tso_checked: i32,
    pub sr_gen: u64,
    pub cpu: *mut Cpu,
    pub next: *mut JitThr,
}

const _: () = {
    assert!(core::mem::offset_of!(JitThr, frames) == 0);
    assert!(core::mem::offset_of!(JitThr, parked) == 4);
    assert!(core::mem::offset_of!(JitThr, dead) == 8);
    assert!(core::mem::offset_of!(JitThr, tso_checked) == 12);
    assert!(core::mem::offset_of!(JitThr, sr_gen) == 16);
    assert!(core::mem::offset_of!(JitThr, cpu) == 24);
    assert!(core::mem::offset_of!(JitThr, next) == 32);
    assert!(core::mem::size_of::<JitThr>() == 40);
    assert!(core::mem::align_of::<JitThr>() == 8);
};

impl Default for JitThr {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static JitThr * g_jit_thr` (src/jit.c:2504).
pub(super) static G_JIT_THR: core::sync::atomic::AtomicPtr<JitThr> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

thread_local! {
    /// C `static __thread JitThr * t_jit_thr` (src/jit.c:2505).
    pub(super) static T_JIT_THR: core::cell::Cell<*mut JitThr> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

/// C `static pthread_key_t g_jit_thr_key` (src/jit.c:2506).
pub(super) static G_JIT_THR_KEY: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/jit.c:2507
/// C `static pthread_once_t g_jit_thr_once` (src/jit.c:2507).
pub(super) static G_JIT_THR_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_flush_gen` (src/jit.c:2508).
pub(super) static G_FLUSH_GEN: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/jit.c:2509
/// C `static int g_sr_plain` (src/jit.c:2509).
pub(super) static G_SR_PLAIN: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2509
/// C `static int g_sr_sticky` (src/jit.c:2509).
pub(super) static G_SR_STICKY: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2509
/// C `static int g_sr_runners` (src/jit.c:2509).
pub(super) static G_SR_RUNNERS: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2510
/// C `static uint64_t g_sr_gen` (src/jit.c:2510).
pub(super) static G_SR_GEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// C `static __thread int t_sr_counted` (src/jit.c:2511).
    pub(super) static T_SR_COUNTED: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

thread_local! {
    /// C `static __thread uint64_t t_sr_gen` (src/jit.c:2512).
    pub(super) static T_SR_GEN: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

/// C `static struct OcerzVM * g_sr_vm` (src/jit.c:2513).
pub(super) static G_SR_VM: core::sync::atomic::AtomicPtr<Vm> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_flush_req` (src/jit.c:2516).
pub(super) static G_FLUSH_REQ: AtomicI32 = AtomicI32::new(0);

thread_local! {
    /// C `static __thread int t_xlat_overflow` (src/jit.c:2517).
    pub(super) static T_XLAT_OVERFLOW: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

// TODO(port): initializer at src/jit.c:2518
/// C `static uint64_t g_flush_mark` (src/jit.c:2518).
pub(super) static G_FLUSH_MARK: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_flush_retry_ns` (src/jit.c:2519).
pub(super) static G_FLUSH_RETRY_NS: AtomicU64 = AtomicU64::new(0);

/// Port of C `jit_thr_release` (src/jit.c:2520).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_thr_release(p: *mut c_void) {
    todo!("port jit_thr_release")
}

/// Port of C `jit_thr_key_init` (src/jit.c:2527).
pub(super) fn jit_thr_key_init() {
    todo!("port jit_thr_key_init")
}

/// Port of C `jit_thr` (src/jit.c:2528).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_thr() -> *mut JitThr {
    todo!("port jit_thr")
}

/// Port of C `ocerz_jit_thread_mark` (src/jit.c:2552).
pub fn jit_thread_mark() -> u64 {
    todo!("port ocerz_jit_thread_mark")
}

/// Port of C `ocerz_jit_thread_restore` (src/jit.c:2558).
pub fn jit_thread_restore(mark: u64) {
    todo!("port ocerz_jit_thread_restore")
}

thread_local! {
    /// C `__thread int ocerz_jit_exec_state`.
    pub static JIT_EXEC_STATE: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// Port of C `jit_exec_one_parked` (src/jit.c:2567).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_exec_one_parked(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn, ret: *const c_void) -> i32 {
    todo!("port jit_exec_one_parked")
}

/// Port of C `ocerz_jit_exec_one` (src/jit.c:2584).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_exec_one(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port ocerz_jit_exec_one")
}

/// Port of C `jit_exec_one` (src/jit.c:2589).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_exec_one_local(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port jit_exec_one")
}

/// Port of C `ocerz_jit_exec_one_at` (src/jit.c:2625).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_exec_one_at(vm: *mut Vm, cpu: *mut Cpu, b: *const JitBlock, idx: u64) -> i32 {
    todo!("port ocerz_jit_exec_one_at")
}

/// Port of C `ocerz_jit_exec_run_at` (src/jit.c:2632).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_exec_run_at(vm: *mut Vm, cpu: *mut Cpu, b: *const JitBlock, idx: u64, last: u64) -> i32 {
    todo!("port ocerz_jit_exec_run_at")
}

/// C `static JitBlock * g_cur_blk` (src/jit.c:2642).
pub(super) static G_CUR_BLK: core::sync::atomic::AtomicPtr<JitBlock> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint8_t * g_keep` (src/jit.c:2643).
pub(super) static G_KEEP: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_keep_cap` (src/jit.c:2644).
pub(super) static G_KEEP_CAP: AtomicI32 = AtomicI32::new(0);

/// C `static int g_keep_n` (src/jit.c:2644).
pub(super) static G_KEEP_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_no_compact` (src/jit.c:2644).
pub(super) static G_NO_COMPACT: AtomicI32 = AtomicI32::new(0);

/// Port of C `is_terminator` (src/jit.c:2646).
pub(super) fn is_terminator(op: u32) -> i32 {
    todo!("port is_terminator")
}

/// Port of C `term_may_switch_mode` (src/jit.c:2674).
pub(super) fn term_may_switch_mode(op: u32) -> i32 {
    todo!("port term_may_switch_mode")
}

// TODO(port): C function-like macro `ENV_ON` at src/jit.c:2680

/// Port of C `hash_key` (src/jit.c:2684).
pub(super) fn hash_key(key: u64) -> u32 {
    todo!("port hash_key")
}

/// Port of C `cache_lookup_k` (src/jit.c:2692).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cache_lookup_k(jit: *mut Jit, key: u64) -> *mut JitBlock {
    todo!("port cache_lookup_k")
}

/// Port of C `cache_lookup` (src/jit.c:2700).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cache_lookup(jit: *mut Jit, rip: u64, mode32: i32) -> *mut JitBlock {
    todo!("port cache_lookup")
}

/// Port of C `invmap_slot` (src/jit.c:2726).
pub(super) fn invmap_slot(tag: u64) -> u32 {
    todo!("port invmap_slot")
}

/// Port of C `invmap_mask` (src/jit.c:2732).
pub(super) fn invmap_mask(region: u64, lo: u64, hi: u64) -> u64 {
    todo!("port invmap_mask")
}

/// Port of C `invmap_add` (src/jit.c:2742).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn invmap_add(jit: *mut Jit, lo: u64, hi: u64) {
    todo!("port invmap_add")
}

/// Port of C `invmap_clear_range` (src/jit.c:2766).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn invmap_clear_range(jit: *mut Jit, lo: u64, hi: u64) {
    todo!("port invmap_clear_range")
}

/// Port of C `invmap_may_hold` (src/jit.c:2789).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn invmap_may_hold(jit: *const Jit, lo: u64, hi: u64) -> i32 {
    todo!("port invmap_may_hold")
}

/// C `GRAN_SLOTS` (src/jit.c:2809).
pub(super) const GRAN_SLOTS: u64 = 65536u64;

/// C `GRAN4_SLOTS` (src/jit.c:2810).
pub(super) const GRAN4_SLOTS: u64 = 16384u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2811:8)` (jit.c:2811).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GGranT {
    pub page: u64,
    pub count: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GGranT, page) == 0);
    assert!(core::mem::offset_of!(GGranT, count) == 8);
    assert!(core::mem::size_of::<GGranT>() == 16);
    assert!(core::mem::align_of::<GGranT>() == 8);
};

impl Default for GGranT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2811:8)[65536] g_gran` (src/jit.c:2811).
pub(super) static G_GRAN: crate::util::RacyCell<[GGranT; 65536]> =
    // SAFETY: all-zero bytes are a valid `[GGranT; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2812:8)` (jit.c:2812).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GGran4T {
    pub row: u64,
    pub count: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GGran4T, row) == 0);
    assert!(core::mem::offset_of!(GGran4T, count) == 8);
    assert!(core::mem::size_of::<GGran4T>() == 16);
    assert!(core::mem::align_of::<GGran4T>() == 8);
};

impl Default for GGran4T {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2812:8)[16384] g_gran4` (src/jit.c:2812).
pub(super) static G_GRAN4: crate::util::RacyCell<[GGran4T; 16384]> =
    // SAFETY: all-zero bytes are a valid `[GGran4T; 16384]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_gran_degenerate` (src/jit.c:2813).
pub(super) static G_GRAN_DEGENERATE: AtomicI32 = AtomicI32::new(0);

/// Port of C `gran4_bump` (src/jit.c:2814).
pub(super) fn gran4_bump(row: u64, d: i32) {
    todo!("port gran4_bump")
}

/// Port of C `gran4_count` (src/jit.c:2826).
pub(super) fn gran4_count(row: u64) -> i32 {
    todo!("port gran4_count")
}

/// Port of C `gran_bump` (src/jit.c:2835).
pub(super) fn gran_bump(rip: u64, d: i32) {
    todo!("port gran_bump")
}

/// Port of C `gran_fine_any` (src/jit.c:2849).
pub(super) fn gran_fine_any(p0: u64, p1: u64) -> i32 {
    todo!("port gran_fine_any")
}

/// Port of C `gran_any` (src/jit.c:2860).
pub(super) fn gran_any(lo: u64, hi: u64) -> i32 {
    todo!("port gran_any")
}

/// C `GBLK_SLOTS` (src/jit.c:2875).
pub(super) const GBLK_SLOTS: u64 = 65536u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2876:8)` (jit.c:2876).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GGblkT {
    pub page: u64,
    pub n: u32,
    pub cap: u32,
    pub v: *mut *mut JitBlock,
}

const _: () = {
    assert!(core::mem::offset_of!(GGblkT, page) == 0);
    assert!(core::mem::offset_of!(GGblkT, n) == 8);
    assert!(core::mem::offset_of!(GGblkT, cap) == 12);
    assert!(core::mem::offset_of!(GGblkT, v) == 16);
    assert!(core::mem::size_of::<GGblkT>() == 24);
    assert!(core::mem::align_of::<GGblkT>() == 8);
};

impl Default for GGblkT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2876:8)[65536] g_gblk` (src/jit.c:2876).
pub(super) static G_GBLK: crate::util::RacyCell<[GGblkT; 65536]> =
    // SAFETY: all-zero bytes are a valid `[GGblkT; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/jit.c:2877
/// C `static int g_gblk_off` (src/jit.c:2877).
pub(super) static G_GBLK_OFF: AtomicI32 = AtomicI32::new(0);

/// C `GBLK_OVF` (src/jit.c:2878).
pub(super) const GBLK_OVF: u64 = 4096u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:2879:8)` (jit.c:2879).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GGblkOvfT {
    pub page: u64,
    pub b: *mut JitBlock,
}

const _: () = {
    assert!(core::mem::offset_of!(GGblkOvfT, page) == 0);
    assert!(core::mem::offset_of!(GGblkOvfT, b) == 8);
    assert!(core::mem::size_of::<GGblkOvfT>() == 16);
    assert!(core::mem::align_of::<GGblkOvfT>() == 8);
};

impl Default for GGblkOvfT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:2879:8)[4096] g_gblk_ovf` (src/jit.c:2879).
pub(super) static G_GBLK_OVF: crate::util::RacyCell<[GGblkOvfT; 4096]> =
    // SAFETY: all-zero bytes are a valid `[GGblkOvfT; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t g_gblk_novf` (src/jit.c:2880).
pub(super) static G_GBLK_NOVF: AtomicU32 = AtomicU32::new(0);

/// Port of C `gblk_slot` (src/jit.c:2881).
pub(super) fn gblk_slot(page: u64, create: i32) -> i32 {
    todo!("port gblk_slot")
}

/// Port of C `gblk_note` (src/jit.c:2895).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn gblk_note(page: u64, b: *mut JitBlock, d: i32) {
    todo!("port gblk_note")
}

/// Port of C `gran_block` (src/jit.c:2923).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn gran_block(b: *mut JitBlock, d: i32) {
    todo!("port gran_block")
}

/// Port of C `gran_clear_all` (src/jit.c:2937).
pub(super) fn gran_clear_all() {
    todo!("port gran_clear_all")
}

/// Port of C `shrink_edges` (src/jit.c:2949).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn shrink_edges(b: *mut JitBlock) {
    todo!("port shrink_edges")
}

/// Port of C `block_gspan` (src/jit.c:2967).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn block_gspan(b: *mut JitBlock) {
    todo!("port block_gspan")
}

/// Port of C `cache_insert` (src/jit.c:2979).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cache_insert(jit: *mut Jit, b: *mut JitBlock) {
    todo!("port cache_insert")
}

/// C `static int g_flush_want` (src/jit.c:3014).
pub(super) static G_FLUSH_WANT: AtomicI32 = AtomicI32::new(0);

/// Port of C `jit_table_full` (src/jit.c:3016).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_table_full(what: *const c_char) {
    todo!("port jit_table_full")
}

/// Port of C `xlive_icall_dead` (src/jit.c:3038).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlive_icall_dead(t: *const X86Insn) -> i32 {
    todo!("port xlive_icall_dead")
}

// TODO(port): initializer at src/jit.c:3045
/// C `static int g_xlive_log` (src/jit.c:3045).
pub(super) static G_XLIVE_LOG: AtomicI32 = AtomicI32::new(0);

/// C `XLIVE_RETDEP` (src/jit.c:3058).
pub(super) const XLIVE_RETDEP: u64 = 0x8000u64;

/// Port of C `slot_guest_target` (src/jit.c:3074).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn slot_guest_target(o: *const X86Operand, out: *mut u64) -> i32 {
    todo!("port slot_guest_target")
}

/// Port of C `slot_flow_target` (src/jit.c:3097).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn slot_flow_target(o: *const X86Operand, out: *mut u64) -> i32 {
    todo!("port slot_flow_target")
}

/// Port of C `slot_read_now` (src/jit.c:3124).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn slot_read_now(o: *const X86Operand, out: *mut u64) -> i32 {
    todo!("port slot_read_now")
}

/// C `XLIVE_MEMO_SLOTS` (src/jit.c:3141).
pub(super) const XLIVE_MEMO_SLOTS: u64 = 8192u64;

/// C `XLIVE_MEMO_DEPS` (src/jit.c:3142).
pub(super) const XLIVE_MEMO_DEPS: u64 = 6u64;

// TODO(port): C macro XLIVE_NO_DEPS = 0xff (src/jit.c:3143)

/// C `XliveDep` (jit.c:3144).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct XliveDep {
    pub pc: u64,
    pub len: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(XliveDep, pc) == 0);
    assert!(core::mem::offset_of!(XliveDep, len) == 8);
    assert!(core::mem::size_of::<XliveDep>() == 16);
    assert!(core::mem::align_of::<XliveDep>() == 8);
};

impl Default for XliveDep {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:3145:8)` (jit.c:3145).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GXliveMemoT {
    pub key: u64,
    pub live: u64,
    pub gen_: u64,
    pub dhash: u64,
    pub head: [u8; 16],
    pub nd: u8,
    pub dep: [XliveDep; 6],
}

const _: () = {
    assert!(core::mem::offset_of!(GXliveMemoT, key) == 0);
    assert!(core::mem::offset_of!(GXliveMemoT, live) == 8);
    assert!(core::mem::offset_of!(GXliveMemoT, gen_) == 16);
    assert!(core::mem::offset_of!(GXliveMemoT, dhash) == 24);
    assert!(core::mem::offset_of!(GXliveMemoT, head) == 32);
    assert!(core::mem::offset_of!(GXliveMemoT, nd) == 48);
    assert!(core::mem::offset_of!(GXliveMemoT, dep) == 56);
    assert!(core::mem::size_of::<GXliveMemoT>() == 152);
    assert!(core::mem::align_of::<GXliveMemoT>() == 8);
};

impl Default for GXliveMemoT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:3145:8)[8192] g_xlive_memo` (src/jit.c:3150).
pub(super) static G_XLIVE_MEMO: crate::util::RacyCell<[GXliveMemoT; 8192]> =
    // SAFETY: all-zero bytes are a valid `[GXliveMemoT; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `xlive_dep_mix` (src/jit.c:3152).
pub(super) fn xlive_dep_mix(h: u64, w: u64) -> u64 {
    todo!("port xlive_dep_mix")
}

/// Port of C `xlive_dep_hash` (src/jit.c:3158).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlive_dep_hash(d: *const XliveDep, nd: i32, bytes: *const u8) -> u64 {
    todo!("port xlive_dep_hash")
}

/// C `static uint8_t[65536] g_xlive_dbuf` (src/jit.c:3176).
pub(super) static G_XLIVE_DBUF: crate::util::RacyCell<[u8; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u8; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `xlive_deps_fetch` (src/jit.c:3178).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlive_deps_fetch(d: *const XliveDep, nd: i32, dst: *mut u8, room: u32) -> i32 {
    todo!("port xlive_deps_fetch")
}

/// Port of C `cmp_xdep` (src/jit.c:3201).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cmp_xdep(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_xdep")
}

/// Port of C `xlive_deps_since` (src/jit.c:3207).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlive_deps_since(start: i32, out: *mut XliveDep, hash: *mut u64) -> u8 {
    todo!("port xlive_deps_since")
}

/// Port of C `xlive_deps_replay` (src/jit.c:3237).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlive_deps_replay(d: *const XliveDep, nd: i32, want: u64) -> i32 {
    todo!("port xlive_deps_replay")
}

/// Port of C `xlive_decode_entry_d` (src/jit.c:3252).
pub(super) fn xlive_decode_entry_d(rip: u64, depth: i32) -> u64 {
    todo!("port xlive_decode_entry_d")
}

/// Port of C `canonical_body_successor` (src/jit.c:3383).
pub(super) fn canonical_body_successor(rip: u64) -> i32 {
    todo!("port canonical_body_successor")
}

/// Port of C `decoded_terminator` (src/jit.c:3407).
pub(super) fn decoded_terminator(rip: u64) -> u32 {
    todo!("port decoded_terminator")
}

/// Port of C `call_body_successor` (src/jit.c:3430).
pub(super) fn call_body_successor(rip: u64) -> i32 {
    todo!("port call_body_successor")
}

/// Port of C `decoded_call_region_entry` (src/jit.c:3436).
pub(super) fn decoded_call_region_entry(rip: u64) -> i32 {
    todo!("port decoded_call_region_entry")
}

/// Port of C `xlive_succ_live_d` (src/jit.c:3492).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlive_succ_live_d(jit: *mut Jit, rip: u64, depth: i32) -> u64 {
    todo!("port xlive_succ_live_d")
}

/// Port of C `xlive_succ_live` (src/jit.c:3503).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlive_succ_live(jit: *mut Jit, rip: u64) -> u64 {
    todo!("port xlive_succ_live")
}

/// Port of C `probe_wanted` (src/jit.c:3505).
pub(super) fn probe_wanted(jcc_rip: u64, ft_rip: u64) -> i32 {
    todo!("port probe_wanted")
}

// TODO(port): C macro RF_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , rflags ) ) (src/jit.c:3521)

// TODO(port): C macro RIP_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , rip ) ) (src/jit.c:3522)

// TODO(port): C macro SIDE_BLK_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , side_blk ) ) (src/jit.c:3523)

// TODO(port): C macro SIDE_IDX_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , side_idx ) ) (src/jit.c:3524)

// TODO(port): C macro INT_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , interrupt ) ) (src/jit.c:3526)

// TODO(port): C function-like macro `GPR_OFF` at src/jit.c:3527

// TODO(port): C macro CC_SRC_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , cc_src ) ) (src/jit.c:3529)

// TODO(port): C macro CC_DST_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , cc_dst ) ) (src/jit.c:3530)

// TODO(port): C macro CC_OP_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , cc_op ) ) (src/jit.c:3531)

// TODO(port): C macro RAS_TOP_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , ras_top ) ) (src/jit.c:3533)

// TODO(port): C macro FCMP_MEM_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , jit_fcmp_mem ) ) (src/jit.c:3534)

// TODO(port): C macro RAS_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , ras ) ) (src/jit.c:3535)

// TODO(port): C macro JIT_FP_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , jit_fp ) ) (src/jit.c:3536)

/// C `RAS_SENTINEL` (src/jit.c:3546).
pub(super) const RAS_SENTINEL: u64 = 0x8000000000000000u64;

/// Port of C `host_ras_enabled` (src/jit.c:3547).
pub(super) fn host_ras_enabled() -> i32 {
    todo!("port host_ras_enabled")
}

/// Port of C `ocerz_jit_ras_wraps` (src/jit.c:3553).
pub fn jit_ras_wraps() -> i32 {
    todo!("port ocerz_jit_ras_wraps")
}

/// Port of C `emit_frame_sp_reset` (src/jit.c:3557).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_frame_sp_reset(b: *mut A64Buf) {
    todo!("port emit_frame_sp_reset")
}

/// C `JT0` (src/jit.c).
pub(super) const JT0: i64 = 9;

/// C `JT1` (src/jit.c).
pub(super) const JT1: i64 = 10;

/// C `JT2` (src/jit.c).
pub(super) const JT2: i64 = 11;

/// C `JTF` (src/jit.c).
pub(super) const JTF: i64 = 12;

/// C `JTT` (src/jit.c).
pub(super) const JTT: i64 = 13;

/// C `JTU` (src/jit.c).
pub(super) const JTU: i64 = 14;

/// C `JTA` (src/jit.c).
pub(super) const JTA: i64 = 15;

/// Port of C `emit_push_pinned` (src/jit.c:3566).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_push_pinned(b: *mut A64Buf, hs: i32, rv: i32) {
    todo!("port emit_push_pinned")
}

/// Port of C `low_stack_fast` (src/jit.c:3582).
pub(super) fn low_stack_fast() -> i32 {
    todo!("port low_stack_fast")
}

/// Port of C `stack_fast` (src/jit.c:3588).
pub(super) fn stack_fast() -> i32 {
    todo!("port stack_fast")
}

/// Port of C `emit_stack_push64` (src/jit.c:3595).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_stack_push64(b: *mut A64Buf, insn: *const X86Insn, hs: i32, rv: i32) {
    todo!("port emit_stack_push64")
}

/// Port of C `emit_stack_pop64` (src/jit.c:3615).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_stack_pop64(b: *mut A64Buf, insn: *const X86Insn, hs: i32, rd: i32) {
    todo!("port emit_stack_pop64")
}

/// Port of C `a64_and_imm_or_mov` (src/jit.c:3642).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn a64_and_imm_or_mov(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm: u64) {
    todo!("port a64_and_imm_or_mov")
}

/// C `JRET_GUEST` (src/jit.c:3647).
pub(super) const JRET_GUEST: u64 = 27u64;

/// C `JRET_HOST` (src/jit.c:3648).
pub(super) const JRET_HOST: u64 = 28u64;

/// Port of C `emit_pf` (src/jit.c:3650).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_pf(b: *mut A64Buf, res: i32) {
    todo!("port emit_pf")
}

/// Port of C `emit_zf_sf` (src/jit.c:3665).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_zf_sf(b: *mut A64Buf, m: u64) {
    todo!("port emit_zf_sf")
}

/// Port of C `emit_commit_flags` (src/jit.c:3679).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_commit_flags(b: *mut A64Buf, clear_mask: u64) {
    todo!("port emit_commit_flags")
}

/// C `JIT_ARITH_FLAGS` (src/jit.c:3688).
pub(super) const JIT_ARITH_FLAGS: u64 =
    crate::cpu::CF | crate::cpu::PF | crate::cpu::AF | crate::cpu::ZF | crate::cpu::SF | crate::cpu::OF;

/// Port of C `emit_defer_flags` (src/jit.c:3690).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_defer_flags(b: *mut A64Buf, ccop: u32, src_reg: i32, dst_reg: i32) {
    todo!("port emit_defer_flags")
}

/// C `static uint16_t g_lane_used` (src/jit.c:3703).
pub(super) static G_LANE_USED: AtomicU16 = AtomicU16::new(0);

/// Port of C `materialize_guess` (src/jit.c:3712).
pub(super) fn materialize_guess() -> u32 {
    todo!("port materialize_guess")
}

/// Port of C `emit_materialize` (src/jit.c:3730).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_materialize(b: *mut A64Buf) {
    todo!("port emit_materialize")
}

/// Port of C `pin_slot` (src/jit.c:3779).
pub(super) fn pin_slot(greg: u32) -> i32 {
    todo!("port pin_slot")
}

/// Port of C `wlim_on` (src/jit.c:3794).
pub(super) fn wlim_on() -> i32 {
    todo!("port wlim_on")
}

/// Port of C `fullpin_enabled` (src/jit.c:3800).
pub(super) fn fullpin_enabled() -> i32 {
    todo!("port fullpin_enabled")
}

/// Port of C `pin_hreg` (src/jit.c:3806).
pub(super) fn pin_hreg(slot: i32) -> i32 {
    todo!("port pin_hreg")
}

/// Port of C `body_edge_pin_class` (src/jit.c:3813).
pub(super) fn body_edge_pin_class() -> i32 {
    todo!("port body_edge_pin_class")
}

/// Port of C `emit_gpr_rd` (src/jit.c:3820).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_gpr_rd(b: *mut A64Buf, sf: i32, dst: i32, greg: u32) {
    todo!("port emit_gpr_rd")
}

/// Port of C `emit_gpr_rd_sw` (src/jit.c:3840).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_gpr_rd_sw(b: *mut A64Buf, dst: i32, greg: u32) {
    todo!("port emit_gpr_rd_sw")
}

/// Port of C `emit_gpr_wr` (src/jit.c:3849).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_gpr_wr(b: *mut A64Buf, src: i32, greg: u32) {
    todo!("port emit_gpr_wr")
}

/// Port of C `emit_spill_pinned` (src/jit.c:3872).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_spill_pinned(b: *mut A64Buf) {
    todo!("port emit_spill_pinned")
}

/// Port of C `emit_spill_pinned_callersaved` (src/jit.c:3886).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_spill_pinned_callersaved(b: *mut A64Buf) {
    todo!("port emit_spill_pinned_callersaved")
}

/// Port of C `emit_fill_pinned_callersaved` (src/jit.c:3891).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_fill_pinned_callersaved(b: *mut A64Buf) {
    todo!("port emit_fill_pinned_callersaved")
}

/// Port of C `emit_fill_pinned` (src/jit.c:3897).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_fill_pinned(b: *mut A64Buf) {
    todo!("port emit_fill_pinned")
}

/// Port of C `pin_saved_count` (src/jit.c:3911).
pub(super) fn pin_saved_count() -> i32 {
    todo!("port pin_saved_count")
}

/// Port of C `emit_pin_prologue` (src/jit.c:3913).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_pin_prologue(b: *mut A64Buf) {
    todo!("port emit_pin_prologue")
}

/// Port of C `emit_pin_epilogue_restore` (src/jit.c:3928).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_pin_epilogue_restore(b: *mut A64Buf) {
    todo!("port emit_pin_epilogue_restore")
}

/// Port of C `emit_load_operand` (src/jit.c:3940).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_load_operand(b: *mut A64Buf, op: *const X86Operand, sf: i32, dst: i32) -> i32 {
    todo!("port emit_load_operand")
}

/// C `static const uint32_t * g_cur_insn_start` (src/jit.c:3958).
pub(super) static G_CUR_INSN_START: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `fuse_prev_mov` (src/jit.c:3960).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fuse_prev_mov(b: *mut A64Buf, dreg: u32, size: i32, hs_out: *mut i32, cur: *const X86Insn) -> i32 {
    todo!("port fuse_prev_mov")
}

/// Port of C `emit_arith_eager` (src/jit.c:3987).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_arith_eager(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_arith_eager")
}

/// Port of C `emit_arith` (src/jit.c:4057).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_arith(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_arith")
}

/// Port of C `emit_cmp_test_high8` (src/jit.c:4341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cmp_test_high8(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_cmp_test_high8")
}

/// Port of C `emit_cmp_test_narrow` (src/jit.c:4378).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cmp_test_narrow(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_cmp_test_narrow")
}

/// Port of C `emit_incdec_eager` (src/jit.c:4544).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_incdec_eager(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_incdec_eager")
}

// TODO(port): initializer at src/jit.c:4599
/// C `static uint64_t g_cur_live_after` (src/jit.c:4599).
pub(super) static G_CUR_LIVE_AFTER: AtomicU64 = AtomicU64::new(0);

/// Port of C `incdec_cf_live` (src/jit.c:4600).
pub(super) fn incdec_cf_live() -> i32 {
    todo!("port incdec_cf_live")
}

/// Port of C `emit_incdec_narrow` (src/jit.c:4604).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_incdec_narrow(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_incdec_narrow")
}

/// Port of C `emit_incdec` (src/jit.c:4631).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_incdec(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_incdec")
}

/// Port of C `emit_mov_logic_pair` (src/jit.c:4679).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mov_logic_pair(
    b: *mut A64Buf,
    mov: *const X86Insn,
    logic: *const X86Insn,
    logic_need: u64,
    logic_label: *mut *mut u32,
) -> i32 {
    todo!("port emit_mov_logic_pair")
}

/// Port of C `emit_add_inc_pair` (src/jit.c:4758).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_add_inc_pair(
    b: *mut A64Buf,
    add: *const X86Insn,
    inc: *const X86Insn,
    add_need: u64,
    inc_need: u64,
    inc_label: *mut *mut u32,
) -> i32 {
    todo!("port emit_add_inc_pair")
}

/// Port of C `emit_zero_count_write` (src/jit.c:4830).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_zero_count_write(b: *mut A64Buf, insn: *const X86Insn) {
    todo!("port emit_zero_count_write")
}

/// Port of C `emit_shift_eager` (src/jit.c:4844).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_shift_eager(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_shift_eager")
}

/// Port of C `emit_shift_mem_imm` (src/jit.c:4942).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_shift_mem_imm(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_shift_mem_imm")
}

/// Port of C `shift_cf_nzcv` (src/jit.c:4981).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn shift_cf_nzcv(b: *mut A64Buf, sf: i32, src: i32, op: u32, cnt: u32, bits: i32) {
    todo!("port shift_cf_nzcv")
}

/// Port of C `emit_shift` (src/jit.c:4993).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_shift(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_shift")
}

// TODO(port): initializer at src/jit.c:5079
/// C `static int g_no_inline_imul` (src/jit.c:5079).
pub(super) static G_NO_INLINE_IMUL: AtomicI32 = AtomicI32::new(0);

/// Port of C `imul_inline_enabled` (src/jit.c:5081).
pub(super) fn imul_inline_enabled() -> i32 {
    todo!("port imul_inline_enabled")
}

/// Port of C `emit_imul_src` (src/jit.c:5090).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_imul_src(b: *mut A64Buf, insn: *const X86Insn, op: *const X86Operand, dst: i32) -> i32 {
    todo!("port emit_imul_src")
}

/// Port of C `emit_mul_wide` (src/jit.c:5119).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mul_wide(b: *mut A64Buf, insn: *const X86Insn, need: u64, is_signed: i32) -> i32 {
    todo!("port emit_mul_wide")
}

/// Port of C `emit_imul` (src/jit.c:5152).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_imul(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_imul")
}

/// Port of C `mem_native_store_ok` (src/jit.c:5264).
pub(super) fn mem_native_store_ok() -> i32 {
    todo!("port mem_native_store_ok")
}

/// Port of C `ea_fold` (src/jit.c:5269).
pub(super) fn ea_fold() -> u64 {
    todo!("port ea_fold")
}

/// Port of C `emit_add_const` (src/jit.c:5274).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_add_const(b: *mut A64Buf, reg: i32, c: u64) {
    todo!("port emit_add_const")
}

/// Port of C `m32_addr_src` (src/jit.c:5282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn m32_addr_src(b: *mut A64Buf, greg: u32, scratch: i32) -> i32 {
    todo!("port m32_addr_src")
}

/// Port of C `emit_mem_ea32` (src/jit.c:5291).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mem_ea32(b: *mut A64Buf, insn: *const X86Insn, op: *const X86Operand, addr_reg: i32) -> i32 {
    todo!("port emit_mem_ea32")
}

/// Port of C `emit_mem_ea` (src/jit.c:5358).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mem_ea(b: *mut A64Buf, insn: *const X86Insn, op: *const X86Operand, addr_reg: i32) -> i32 {
    todo!("port emit_mem_ea")
}
