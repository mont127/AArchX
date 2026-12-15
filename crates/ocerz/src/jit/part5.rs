//! Lines 22063-29145 of the C file `src/jit.c`, part 5 of 6 of [`super`].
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
use crate::decode::X86Insn;
use crate::decode::X86Operand;
use crate::tcache::TcRecHead;

/// Port of C `veneer_make` (src/jit.c:22063).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn veneer_make(jit: *mut Jit, site: *const u32, dst: *const c_void, batching: i32) -> *mut u32 {
    todo!("port veneer_make")
}

/// Port of C `seam_on` (src/jit.c:22098).
pub(super) fn seam_on() -> i32 {
    todo!("port seam_on")
}

/// Port of C `chain_activate` (src/jit.c:22104).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn chain_activate(patch_b: *mut u32, dst: *mut c_void) {
    todo!("port chain_activate")
}

/// C `PendingChain` (jit.c:22178).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PendingChain {
    pub target_key: u64,
    pub patch_b: *mut u32,
    pub cond_site: *mut u32,
    pub ras_slot: *mut *mut c_void,
    pub src_sig: u64,
    pub src: *mut JitBlock,
    pub edge: u8,
    pub kind: u8,
    pub pin_class: u8,
    pub next: *mut PendingChain,
}

const _: () = {
    assert!(core::mem::offset_of!(PendingChain, target_key) == 0);
    assert!(core::mem::offset_of!(PendingChain, patch_b) == 8);
    assert!(core::mem::offset_of!(PendingChain, cond_site) == 16);
    assert!(core::mem::offset_of!(PendingChain, ras_slot) == 24);
    assert!(core::mem::offset_of!(PendingChain, src_sig) == 32);
    assert!(core::mem::offset_of!(PendingChain, src) == 40);
    assert!(core::mem::offset_of!(PendingChain, edge) == 48);
    assert!(core::mem::offset_of!(PendingChain, kind) == 49);
    assert!(core::mem::offset_of!(PendingChain, pin_class) == 50);
    assert!(core::mem::offset_of!(PendingChain, next) == 56);
    assert!(core::mem::size_of::<PendingChain>() == 64);
    assert!(core::mem::align_of::<PendingChain>() == 8);
};

impl Default for PendingChain {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `PEND_BITS` (src/jit.c:22190).
pub(super) const PEND_BITS: u64 = 15u64;

/// C `PEND_SIZE` (src/jit.c:22191).
pub(super) const PEND_SIZE: u64 = 1u64 << PEND_BITS;

/// C `PEND_MASK` (src/jit.c:22192).
pub(super) const PEND_MASK: u64 = PEND_SIZE - 1u64;

/// C `static PendingChain *[32768] g_pending` (src/jit.c:22193).
pub(super) static G_PENDING: crate::util::RacyCell<[*mut PendingChain; 32768]> =
    // SAFETY: all-zero bytes are a valid `[*mut PendingChain; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `POOL_REFILL` (src/jit.c:22202).
pub(super) const POOL_REFILL: u64 = 256u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:22203:48)` (jit.c:22203).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PredQuadV {
    pub pb: *mut JitBlock,
    pub e: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(PredQuadV, pb) == 0);
    assert!(core::mem::offset_of!(PredQuadV, e) == 8);
    assert!(core::mem::size_of::<PredQuadV>() == 16);
    assert!(core::mem::align_of::<PredQuadV>() == 8);
};

impl Default for PredQuadV {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `PredQuad` (jit.c:22203).
#[repr(C)]
#[derive(Clone, Copy)]
pub union PredQuad {
    pub next: *mut PredQuad,
    pub v: [PredQuadV; 4],
}

const _: () = {
    assert!(core::mem::offset_of!(PredQuad, next) == 0);
    assert!(core::mem::offset_of!(PredQuad, v) == 0);
    assert!(core::mem::size_of::<PredQuad>() == 64);
    assert!(core::mem::align_of::<PredQuad>() == 8);
};

impl Default for PredQuad {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static PendingChain * g_pend_free` (src/jit.c:22204).
pub(super) static G_PEND_FREE: core::sync::atomic::AtomicPtr<PendingChain> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static PredQuad * g_pq_free` (src/jit.c:22205).
pub(super) static G_PQ_FREE: core::sync::atomic::AtomicPtr<PredQuad> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `pend_new` (src/jit.c:22207).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pend_new() -> *mut PendingChain {
    todo!("port pend_new")
}

/// Port of C `pend_del` (src/jit.c:22223).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pend_del(e: *mut PendingChain) {
    todo!("port pend_del")
}

/// Port of C `pq_new` (src/jit.c:22229).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pq_new() -> *mut c_void {
    todo!("port pq_new")
}

/// Port of C `preds_free` (src/jit.c:22246).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn preds_free(b: *mut JitBlock) {
    todo!("port preds_free")
}

/// Port of C `pred_add` (src/jit.c:22257).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pred_add(target: *mut JitBlock, src: *mut JitBlock, e: i32) {
    todo!("port pred_add")
}

/// Port of C `pending_add` (src/jit.c:22279).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pending_add(
    target_key: u64,
    patch_b: *mut u32,
    kind: u8,
    pin_class: u8,
    cond_site: *mut u32,
    src_sig: u64,
    src: *mut JitBlock,
    edge: i32,
) {
    todo!("port pending_add")
}

/// C `RAS_SLOT_CAP` (src/jit.c:22300).
pub(super) const RAS_SLOT_CAP: u64 = 1u64 << 18u64;

/// C `static void ** g_ras_slots` (src/jit.c:22301).
pub(super) static G_RAS_SLOTS: core::sync::atomic::AtomicPtr<*mut c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static unsigned int g_ras_slot_n` (src/jit.c:22302).
pub(super) static G_RAS_SLOT_N: AtomicU32 = AtomicU32::new(0);

/// Port of C `ras_slot_alloc` (src/jit.c:22304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ras_slot_alloc() -> *mut *mut c_void {
    todo!("port ras_slot_alloc")
}

/// Port of C `pending_add_ras` (src/jit.c:22323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pending_add_ras(target_key: u64, ras_slot: *mut *mut c_void) {
    todo!("port pending_add_ras")
}

/// Port of C `body_entry_for` (src/jit.c:22341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn body_entry_for(t: *const JitBlock, src_sig: u64) -> *mut c_void {
    todo!("port body_entry_for")
}

/// Port of C `pending_drain` (src/jit.c:22348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pending_drain(key: u64, target: *mut JitBlock) {
    todo!("port pending_drain")
}

/// Port of C `emit_body_chain_tail` (src/jit.c:22381).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_body_chain_tail(
    b: *mut A64Buf,
    target_rip: u64,
    poll: i32,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> *mut u32 {
    todo!("port emit_body_chain_tail")
}

/// Port of C `emit_chain_tail` (src/jit.c:22435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_chain_tail(b: *mut A64Buf, poll: i32) -> *mut u32 {
    todo!("port emit_chain_tail")
}

/// Port of C `emit_static_chain_tail` (src/jit.c:22465).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_static_chain_tail(
    b: *mut A64Buf,
    target_rip: u64,
    poll: i32,
    body_edge: i32,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> *mut u32 {
    todo!("port emit_static_chain_tail")
}

/// Port of C `insn_may_write_gpr` (src/jit.c:22477).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn insn_may_write_gpr(in_: *const X86Insn, reg: u32) -> i32 {
    todo!("port insn_may_write_gpr")
}

/// C `LOWHOIST_N` (src/jit.c:22540).
pub(super) const LOWHOIST_N: u64 = 4096u64;

/// C `MarkSet` (jit.c:22542).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MarkSet {
    pub off: [u64; 4096],
    pub full: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(MarkSet, off) == 0);
    assert!(core::mem::offset_of!(MarkSet, full) == 32768);
    assert!(core::mem::size_of::<MarkSet>() == 32776);
    assert!(core::mem::align_of::<MarkSet>() == 8);
};

impl Default for MarkSet {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `mark_has` (src/jit.c:22543).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mark_has(m: *mut MarkSet, key: u64) -> i32 {
    todo!("port mark_has")
}

/// Port of C `mark_add` (src/jit.c:22554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mark_add(m: *mut MarkSet, key: u64) {
    todo!("port mark_add")
}

/// C `static MarkSet g_lowhoist_marks` (src/jit.c:22565).
pub(super) static G_LOWHOIST_MARKS: crate::util::RacyCell<MarkSet> =
    // SAFETY: all-zero bytes are a valid `MarkSet`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static MarkSet g_llhwide_marks` (src/jit.c:22565).
pub(super) static G_LLHWIDE_MARKS: crate::util::RacyCell<MarkSet> =
    // SAFETY: all-zero bytes are a valid `MarkSet`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static MarkSet g_x87spec_marks` (src/jit.c:22565).
pub(super) static G_X87SPEC_MARKS: crate::util::RacyCell<MarkSet> =
    // SAFETY: all-zero bytes are a valid `MarkSet`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `lowhoist_marked` (src/jit.c:22566).
pub(super) fn lowhoist_marked(key: u64) -> i32 {
    todo!("port lowhoist_marked")
}

/// Port of C `lowhoist_mark` (src/jit.c:22567).
pub(super) fn lowhoist_mark(key: u64) {
    todo!("port lowhoist_mark")
}

/// Port of C `llh_step` (src/jit.c:22569).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn llh_step(in_: *const X86Insn, r: u32, by: *mut i64) -> i32 {
    todo!("port llh_step")
}

/// Port of C `llh_roles` (src/jit.c:22590).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn llh_roles(
    insns: *const X86Insn,
    n: i32,
    i: i32,
    m: *const X86Operand,
    firstw: *const i32,
    stepend: *const i32,
    rb: *mut i32,
    rx: *mut i32,
    steady: *mut i32,
) -> i32 {
    todo!("port llh_roles")
}

/// Port of C `select_low_hoist` (src/jit.c:22610).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn select_low_hoist(insns: *const X86Insn, n: i32, rip: u64) {
    todo!("port select_low_hoist")
}

/// Port of C `emit_llh_base` (src/jit.c:22773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_llh_base(b: *mut A64Buf, k: i32) {
    todo!("port emit_llh_base")
}

/// Port of C `emit_low_hoist_setup` (src/jit.c:22806).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_low_hoist_setup(b: *mut A64Buf, pre: i32) {
    todo!("port emit_low_hoist_setup")
}

/// Port of C `emit_low_hoist_index_check` (src/jit.c:22877).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_low_hoist_index_check(b: *mut A64Buf) {
    todo!("port emit_low_hoist_index_check")
}

/// Port of C `emit_low_hoist_bail` (src/jit.c:22896).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_low_hoist_bail(b: *mut A64Buf, rip: u64, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    todo!("port emit_low_hoist_bail")
}

/// Port of C `select_mem_base_hoist` (src/jit.c:22913).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn select_mem_base_hoist(insns: *const X86Insn, n: i32, rip: u64) -> i32 {
    todo!("port select_mem_base_hoist")
}

/// Port of C `fault_recipe_native_mov` (src/jit.c:23010).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fault_recipe_native_mov(insn: *const X86Insn) -> i32 {
    todo!("port fault_recipe_native_mov")
}

/// Port of C `fault_recipe_add_shape` (src/jit.c:23026).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fault_recipe_add_shape(insn: *const X86Insn) -> i32 {
    todo!("port fault_recipe_add_shape")
}

/// Port of C `fault_recipe_matching_inc` (src/jit.c:23040).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fault_recipe_matching_inc(add: *const X86Insn, inc: *const X86Insn) -> i32 {
    todo!("port fault_recipe_matching_inc")
}

/// C `static uint8_t[256] g_ff_exact` (src/jit.c:23070).
pub(super) static G_FF_EXACT: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_ff_dead` (src/jit.c:23070).
pub(super) static G_FF_DEAD: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ff_exact_at` (src/jit.c:23072).
pub(super) fn ff_exact_at(i: i32) -> i32 {
    todo!("port ff_exact_at")
}

/// Port of C `ff_faultable` (src/jit.c:23074).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ff_faultable(insn: *const X86Insn) -> i32 {
    todo!("port ff_faultable")
}

/// Port of C `ff_reg_any` (src/jit.c:23092).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ff_reg_any(o: *const X86Operand) -> i32 {
    todo!("port ff_reg_any")
}

/// Port of C `ff_reg` (src/jit.c:23096).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ff_reg(o: *const X86Operand) -> i32 {
    todo!("port ff_reg")
}

/// Port of C `ff_intact` (src/jit.c:23099).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ff_intact(insns: *const X86Insn, from: i32, to: i32, reg: u32) -> i32 {
    todo!("port ff_intact")
}

/// Port of C `ff_writes_flags` (src/jit.c:23111).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ff_writes_flags(insn: *const X86Insn) -> i32 {
    todo!("port ff_writes_flags")
}

/// Port of C `ff_recipe_for` (src/jit.c:23119).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ff_recipe_for(insns: *const X86Insn, j: i32, i: i32) -> u8 {
    todo!("port ff_recipe_for")
}

/// Port of C `build_fault_flag_recipes` (src/jit.c:23161).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn build_fault_flag_recipes(insns: *const X86Insn, n: i32, recipes: *mut JitFaultFlagRecipe) -> i32 {
    todo!("port build_fault_flag_recipes")
}

/// Port of C `code_index_append_locked` (src/jit.c:23203).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn code_index_append_locked(jit: *mut Jit, block: *mut JitBlock) -> i32 {
    todo!("port code_index_append_locked")
}

/// Port of C `code_index_append_to` (src/jit.c:23210).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn code_index_append_to(slot: *mut *mut JitCodeIndex, block: *mut JitBlock) -> i32 {
    todo!("port code_index_append_to")
}

/// C `OOLSLOW_MAX` (src/jit.c:23244).
pub(super) const OOLSLOW_MAX: u64 = 32u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:23245:8)` (jit.c:23245).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GOolslowT {
    pub sites: [*mut u32; 3],
    pub nsites: i32,
    pub insn: *const X86Insn,
    pub back: *mut u32,
    pub pre: u32,
    pub l0: [i8; 16],
    pub l0_dbl: [u8; 16],
    pub l0_dirty: u16,
    pub yc_dirty: u16,
}

const _: () = {
    assert!(core::mem::offset_of!(GOolslowT, sites) == 0);
    assert!(core::mem::offset_of!(GOolslowT, nsites) == 24);
    assert!(core::mem::offset_of!(GOolslowT, insn) == 32);
    assert!(core::mem::offset_of!(GOolslowT, back) == 40);
    assert!(core::mem::offset_of!(GOolslowT, pre) == 48);
    assert!(core::mem::offset_of!(GOolslowT, l0) == 52);
    assert!(core::mem::offset_of!(GOolslowT, l0_dbl) == 68);
    assert!(core::mem::offset_of!(GOolslowT, l0_dirty) == 84);
    assert!(core::mem::offset_of!(GOolslowT, yc_dirty) == 86);
    assert!(core::mem::size_of::<GOolslowT>() == 88);
    assert!(core::mem::align_of::<GOolslowT>() == 8);
};

impl Default for GOolslowT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:23245:8)[32] g_oolslow` (src/jit.c:23246).
pub(super) static G_OOLSLOW: crate::util::RacyCell<[GOolslowT; 32]> =
    // SAFETY: all-zero bytes are a valid `[GOolslowT; 32]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_oolslow` (src/jit.c:23247).
pub(super) static G_N_OOLSLOW: AtomicI32 = AtomicI32::new(0);

/// Port of C `emit_l0_flush_from` (src/jit.c:23248).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_l0_flush_from(b: *mut A64Buf, l0: *const i8, l0_dbl: *const u8, dirty: u16) {
    todo!("port emit_l0_flush_from")
}

/// Port of C `emit_l0_reload_from` (src/jit.c:23256).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_l0_reload_from(b: *mut A64Buf, l0: *const i8, l0_dbl: *const u8) {
    todo!("port emit_l0_reload_from")
}

/// Port of C `emit_slowcall_keep_lanes` (src/jit.c:23264).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_slowcall_keep_lanes(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) {
    todo!("port emit_slowcall_keep_lanes")
}

/// Port of C `oolslow_add` (src/jit.c:23271).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn oolslow_add(insn: *const X86Insn, sites: *mut *mut u32, nsites: i32, back: *mut u32) -> i32 {
    todo!("port oolslow_add")
}

/// Port of C `patch_any_branch` (src/jit.c:23287).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn patch_any_branch(site: *mut u32, target: *mut u32) {
    todo!("port patch_any_branch")
}

/// Port of C `emit_oolslow_arms` (src/jit.c:23295).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_oolslow_arms(b: *mut A64Buf, exit_sites: *mut *mut u32, n_exits: *mut i32) {
    todo!("port emit_oolslow_arms")
}

/// Port of C `x87_frag_exact` (src/jit.c:23330).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_frag_exact(
    b: *mut A64Buf,
    op: i32,
    run: i32,
    idx: i32,
    r0: i32,
    r1: i32,
    pe: *mut *mut u32,
    np: *mut i32,
    ok: *mut *mut u32,
    nok: *mut i32,
) {
    todo!("port x87_frag_exact")
}

/// Port of C `x87_emit_frag` (src/jit.c:23367).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_emit_frag(b: *mut A64Buf, f: i32) {
    todo!("port x87_emit_frag")
}

/// Port of C `emit_x87_arms` (src/jit.c:23461).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_x87_arms(
    b: *mut A64Buf,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    todo!("port emit_x87_arms")
}

/// Port of C `emit_misaligned_pieces_st` (src/jit.c:23533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_misaligned_pieces_st(
    b: *mut A64Buf,
    psize: i32,
    n: i32,
    rv: i32,
    ra: i32,
    disp: i32,
    s1: i32,
) {
    todo!("port emit_misaligned_pieces_st")
}

/// Port of C `emit_misaligned_arm` (src/jit.c:23541).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_misaligned_arm(b: *mut A64Buf, o: *const OrderedSlowPend) {
    todo!("port emit_misaligned_arm")
}

/// Port of C `emit_guard_arms` (src/jit.c:23597).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_guard_arms(b: *mut A64Buf, entry: *const u32) {
    todo!("port emit_guard_arms")
}

/// Port of C `emit_ordered_slow_arms` (src/jit.c:23656).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_ordered_slow_arms(b: *mut A64Buf, blk: *mut JitBlock, entry: *const u32) {
    todo!("port emit_ordered_slow_arms")
}

/// C `static uint8_t[256] g_ic_kind` (src/jit.c:23689).
pub(super) static G_IC_KIND: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t[256] g_ic_expect` (src/jit.c:23690).
pub(super) static G_IC_EXPECT: crate::util::RacyCell<[u64; 256]> =
    // SAFETY: all-zero bytes are a valid `[u64; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_ic_pushelide` (src/jit.c:23691).
pub(super) static G_IC_PUSHELIDE: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int32_t[256] g_ic_pair_rj` (src/jit.c:23692).
pub(super) static G_IC_PAIR_RJ: crate::util::RacyCell<[i32; 256]> =
    // SAFETY: all-zero bytes are a valid `[i32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_promo_reg` (src/jit.c:23693).
pub(super) static G_PROMO_REG: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int32_t[256] g_promo_mate` (src/jit.c:23694).
pub(super) static G_PROMO_MATE: crate::util::RacyCell<[i32; 256]> =
    // SAFETY: all-zero bytes are a valid `[i32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int32_t[256] g_promo_push_of` (src/jit.c:23695).
pub(super) static G_PROMO_PUSH_OF: crate::util::RacyCell<[i32; 256]> =
    // SAFETY: all-zero bytes are a valid `[i32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned long long[256] g_promo_seq` (src/jit.c:23696).
pub(super) static G_PROMO_SEQ: crate::util::RacyCell<[u64; 256]> =
    // SAFETY: all-zero bytes are a valid `[u64; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `DEP_SCAN` (src/jit.c).
pub(super) const DEP_SCAN: i64 = 12;

/// C `static uint8_t[256] g_dep_plain` (src/jit.c:23738).
pub(super) static G_DEP_PLAIN: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int16_t[256] g_dep_by` (src/jit.c:23741).
pub(super) static G_DEP_BY: crate::util::RacyCell<[i16; 256]> =
    // SAFETY: all-zero bytes are a valid `[i16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static const uint32_t *[257] g_dep_at` (src/jit.c:23742).
pub(super) static G_DEP_AT: crate::util::RacyCell<[*const u32; 257]> =
    // SAFETY: all-zero bytes are a valid `[*const u32; 257]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_dep_slow` (src/jit.c:23743).
pub(super) static G_DEP_SLOW: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `dep_wide` (src/jit.c:23744).
pub(super) fn dep_wide() -> i32 {
    todo!("port dep_wide")
}

/// Port of C `dep_tls_plain` (src/jit.c:23750).
pub(super) fn dep_tls_plain() -> i32 {
    todo!("port dep_tls_plain")
}

/// Port of C `dep_gpr` (src/jit.c:23756).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_gpr(o: *const X86Operand) -> i32 {
    todo!("port dep_gpr")
}

/// Port of C `dep_load_dest` (src/jit.c:23757).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_load_dest(in_: *const X86Insn) -> i32 {
    todo!("port dep_load_dest")
}

/// Port of C `dep_consumer_mem` (src/jit.c:23776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_consumer_mem(in_: *const X86Insn) -> *const X86Operand {
    todo!("port dep_consumer_mem")
}

/// Port of C `dep_addr_from` (src/jit.c:23803).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_addr_from(a: *const X86Operand, t: u32) -> i32 {
    todo!("port dep_addr_from")
}

/// Port of C `dep_reg_step` (src/jit.c:23818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_reg_step(in_: *const X86Insn, t: *mut u32) -> i32 {
    todo!("port dep_reg_step")
}

/// Port of C `dep_store_release` (src/jit.c:23886).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_store_release(in_: *const X86Insn) -> i32 {
    todo!("port dep_store_release")
}

/// Port of C `dep_plain_mark` (src/jit.c:23907).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_plain_mark(insns: *const X86Insn, n: i32) {
    todo!("port dep_plain_mark")
}

/// Port of C `a64_is_acquire_load` (src/jit.c:23939).
pub(super) fn a64_is_acquire_load(w: u32) -> i32 {
    todo!("port a64_is_acquire_load")
}

/// Port of C `dep_plain_check` (src/jit.c:23954).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_plain_check(insns: *const X86Insn, n: i32, end: *const u32) {
    todo!("port dep_plain_check")
}

/// C `STACK_RUN_MAX` (src/jit.c:24036).
pub(super) const STACK_RUN_MAX: u64 = 16u64;

/// Port of C `stack_pair_reg` (src/jit.c:24037).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stack_pair_reg(in_: *const X86Insn, op: i32) -> i32 {
    todo!("port stack_pair_reg")
}

/// Port of C `stack_run_rsp_mov` (src/jit.c:24045).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stack_run_rsp_mov(in_: *const X86Insn) -> i32 {
    todo!("port stack_run_rsp_mov")
}

/// Port of C `frame_leaves` (src/jit.c:24054).
pub(super) fn frame_leaves(rip: u64) -> i32 {
    todo!("port frame_leaves")
}

/// Port of C `stack_run_alone` (src/jit.c:24076).
pub(super) fn stack_run_alone(g: i32) -> i32 {
    todo!("port stack_run_alone")
}

/// Port of C `emit_stack_run` (src/jit.c:24081).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_stack_run(b: *mut A64Buf, insns: *const X86Insn, i: i32, n: i32) -> i32 {
    todo!("port emit_stack_run")
}

/// Port of C `emit_add_rsp_pops` (src/jit.c:24196).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_add_rsp_pops(b: *mut A64Buf, insns: *const X86Insn, i: i32, n: i32) -> i32 {
    todo!("port emit_add_rsp_pops")
}

/// Port of C `low_splice_ok` (src/jit.c:24245).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn low_splice_ok(insn: *const X86Insn) -> i32 {
    todo!("port low_splice_ok")
}

/// Port of C `rsp_run_member` (src/jit.c:24252).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rsp_run_member(insns: *const X86Insn, j: i32, n: i32, fast3: i32) -> i32 {
    todo!("port rsp_run_member")
}

/// Port of C `lazy_rsp_mov` (src/jit.c:24259).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lazy_rsp_mov(in_: *const X86Insn) -> i32 {
    todo!("port lazy_rsp_mov")
}

/// Port of C `lazy_names_rsp` (src/jit.c:24266).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lazy_names_rsp(in_: *const X86Insn) -> i32 {
    todo!("port lazy_names_rsp")
}

/// Port of C `lazy_rsp_scan` (src/jit.c:24282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lazy_rsp_scan(insns: *const X86Insn, n: i32) {
    todo!("port lazy_rsp_scan")
}

/// Port of C `lazy_rsp_start_ok` (src/jit.c:24309).
pub(super) fn lazy_rsp_start_ok(ci: i32) -> i32 {
    todo!("port lazy_rsp_start_ok")
}

/// Port of C `inline_calls_off` (src/jit.c:24317).
pub(super) fn inline_calls_off() -> i32 {
    todo!("port inline_calls_off")
}

/// Port of C `splice_callee` (src/jit.c:24323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn splice_callee(
    target: u64,
    ret_rip: u64,
    self_rip: u64,
    scratch: *mut X86Insn,
    vn: *mut i32,
    depth: i32,
) -> i32 {
    todo!("port splice_callee")
}

/// Port of C `ret_flags_live` (src/jit.c:24370).
pub(super) fn ret_flags_live() -> i32 {
    todo!("port ret_flags_live")
}

/// Port of C `ret_flags_live_at` (src/jit.c:24376).
pub(super) fn ret_flags_live_at(rip: u64) -> i32 {
    todo!("port ret_flags_live_at")
}

/// Port of C `jmp_reg_flags_dead` (src/jit.c:24403).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jmp_reg_flags_dead(insns: *const X86Insn, n: i32) -> i32 {
    todo!("port jmp_reg_flags_dead")
}

/// Port of C `ret_flag_producer` (src/jit.c:24427).
pub(super) fn ret_flag_producer(op: u32) -> i32 {
    todo!("port ret_flag_producer")
}

/// Port of C `xlive_resolve` (src/jit.c:24444).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlive_resolve(live: u64, insns: *const X86Insn, upto: i32) -> u64 {
    todo!("port xlive_resolve")
}

/// Port of C `ret_seam_live` (src/jit.c:24457).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ret_seam_live(insns: *const X86Insn, n: i32) -> u64 {
    todo!("port ret_seam_live")
}

/// Port of C `compact_block` (src/jit.c:24478).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn compact_block(blk: *mut JitBlock) {
    todo!("port compact_block")
}

/// C `static uint32_t g_tc_pool_off` (src/jit.c:24510).
pub(super) static G_TC_POOL_OFF: AtomicU32 = AtomicU32::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_ok` (src/jit.c:24511).
pub(super) static G_TC_N_OK: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_bad` (src/jit.c:24511).
pub(super) static G_TC_N_BAD: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_pcrel` (src/jit.c:24511).
pub(super) static G_TC_N_PCREL: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_mism` (src/jit.c:24511).
pub(super) static G_TC_N_MISM: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_const` (src/jit.c:24511).
pub(super) static G_TC_N_CONST: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_full` (src/jit.c:24511).
pub(super) static G_TC_N_FULL: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/jit.c:24512
/// C `static int g_tc_log` (src/jit.c:24512).
pub(super) static G_TC_LOG: AtomicI32 = AtomicI32::new(0);

/// C `static FILE * g_tc_lf` (src/jit.c:24513).
pub(super) static G_TC_LF: core::sync::atomic::AtomicPtr<libc::FILE> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `tc_value` (src/jit.c:24515).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_value(jit: *const Jit, blk: *const JitBlock, kind: i32, arg: u64, ok: *mut i32) -> u64 {
    todo!("port tc_value")
}

/// Port of C `tc_imm_read` (src/jit.c:24568).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_imm_read(w: *const u32) -> u64 {
    todo!("port tc_imm_read")
}

/// Port of C `tc_imm_shape` (src/jit.c:24576).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_imm_shape(w: *const u32) -> i32 {
    todo!("port tc_imm_shape")
}

/// Port of C `tc_imm_write` (src/jit.c:24586).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_imm_write(w: *mut u32, v: u64) {
    todo!("port tc_imm_write")
}

/// Port of C `tc_ras_fill` (src/jit.c:24592).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_ras_fill(jit: *mut Jit, cell: *mut *mut c_void, retaddr: u64, mode32: i32) {
    todo!("port tc_ras_fill")
}

/// C `static uint64_t[1024] g_tc_val` (src/jit.c:24603).
pub(super) static G_TC_VAL: crate::util::RacyCell<[u64; 1024]> =
    // SAFETY: all-zero bytes are a valid `[u64; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `tc_bind` (src/jit.c:24605).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_bind(
    jit: *mut Jit,
    blk: *mut JitBlock,
    code: *mut u32,
    rel: *const TcReloc,
    nrel: i32,
    fresh: i32,
    limit: u32,
) -> i32 {
    todo!("port tc_bind")
}

/// Port of C `tc_pcrel_target` (src/jit.c:24650).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_pcrel_target(w: *const u32) -> *const u32 {
    todo!("port tc_pcrel_target")
}

/// Port of C `tc_is_reloc_word` (src/jit.c:24670).
pub(super) fn tc_is_reloc_word(w: u32) -> i32 {
    todo!("port tc_is_reloc_word")
}

/// Port of C `tc_insn_at` (src/jit.c:24680).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_insn_at(blk: *const JitBlock, w: u32) -> i32 {
    todo!("port tc_insn_at")
}

/// Port of C `tc_report` (src/jit.c:24689).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_report(blk: *const JitBlock, what: *const c_char, w: u32, v: u32, x: u64) {
    todo!("port tc_report")
}

/// Port of C `tc_host_const` (src/jit.c:24702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_host_const(jit: *const Jit, blk: *const JitBlock, x: u64) -> i32 {
    todo!("port tc_host_const")
}

/// Port of C `tc_scan` (src/jit.c:24732).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_scan(jit: *const Jit, blk: *const JitBlock, code: *const u32, words: u32) -> i32 {
    todo!("port tc_scan")
}

/// C `static _Atomic(unsigned long long) g_tc_n_ahead` (src/jit.c:24769).
pub(super) static G_TC_N_AHEAD: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_epis` (src/jit.c:24769).
pub(super) static G_TC_N_EPIS: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_words` (src/jit.c:24769).
pub(super) static G_TC_N_WORDS: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_prep` (src/jit.c:24769).
pub(super) static G_TC_N_PREP: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_pristine` (src/jit.c:24769).
pub(super) static G_TC_N_PRISTINE: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_inst` (src/jit.c:24769).
pub(super) static G_TC_N_INST: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_load` (src/jit.c:24770).
pub(super) static G_TC_N_LOAD: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_put` (src/jit.c:24770).
pub(super) static G_TC_N_PUT: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_stale` (src/jit.c:24770).
pub(super) static G_TC_N_STALE: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_rej` (src/jit.c:24770).
pub(super) static G_TC_N_REJ: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_vok` (src/jit.c:24770).
pub(super) static G_TC_N_VOK: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_vvar` (src/jit.c:24770).
pub(super) static G_TC_N_VVAR: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_vbad` (src/jit.c:24770).
pub(super) static G_TC_N_VBAD: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `TCI_EDGE` (src/jit.c).
pub(super) const TCI_EDGE: i64 = 1;

/// C `TCI_INSN` (src/jit.c).
pub(super) const TCI_INSN: i64 = 2;

/// C `TCI_DEP` (src/jit.c).
pub(super) const TCI_DEP: i64 = 3;

/// C `TCI_RAS` (src/jit.c).
pub(super) const TCI_RAS: i64 = 4;

/// C `TCI_ELIDE` (src/jit.c).
pub(super) const TCI_ELIDE: i64 = 5;

/// C `TCI_CODE` (src/jit.c).
pub(super) const TCI_CODE: i64 = 6;

/// C `TCI_N` (src/jit.c).
pub(super) const TCI_N: i64 = 7;

/// C `static _Atomic(unsigned long long) g_tc_n_ifind` (src/jit.c:24772).
pub(super) static G_TC_N_IFIND: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_iwarm` (src/jit.c:24772).
pub(super) static G_TC_N_IWARM: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_iahead` (src/jit.c:24772).
pub(super) static G_TC_N_IAHEAD: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_iload` (src/jit.c:24772).
pub(super) static G_TC_N_ILOAD: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_iput` (src/jit.c:24772).
pub(super) static G_TC_N_IPUT: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_ivok` (src/jit.c:24772).
pub(super) static G_TC_N_IVOK: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_ivvar` (src/jit.c:24772).
pub(super) static G_TC_N_IVVAR: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long)[7] g_tc_n_ibad` (src/jit.c:24772).
pub(super) static G_TC_N_IBAD: crate::util::RacyCell<[/* _Atomic unsigned long long */ AtomicU64; 7]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic unsigned long long */ AtomicU64; 7]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_sfind` (src/jit.c:24773).
pub(super) static G_TC_N_SFIND: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) g_tc_n_sload` (src/jit.c:24773).
pub(super) static G_TC_N_SLOAD: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `tc_branch_op` (src/jit.c:24777).
pub(super) fn tc_branch_op(op: u32) -> i32 {
    todo!("port tc_branch_op")
}

/// Port of C `tc_img_addr_ok` (src/jit.c:24783).
pub(super) fn tc_img_addr_ok(a: u64) -> i32 {
    todo!("port tc_img_addr_ok")
}

/// Port of C `tc_insn_img_ok` (src/jit.c:24788).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_insn_img_ok(in_: *const X86Insn) -> i32 {
    todo!("port tc_insn_img_ok")
}

/// Port of C `tc_insn_shift` (src/jit.c:24802).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_insn_shift(in_: *mut X86Insn) {
    todo!("port tc_insn_shift")
}

/// Port of C `tc_img_const` (src/jit.c:24814).
pub(super) fn tc_img_const(v: u64) -> i32 {
    todo!("port tc_img_const")
}

/// Port of C `tc_img_why` (src/jit.c:24822).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_img_why(blk: *const JitBlock, code: *const u32, words: u32) -> i32 {
    todo!("port tc_img_why")
}

/// Port of C `tc_summary` (src/jit.c:24871).
pub(super) fn tc_summary() {
    todo!("port tc_summary")
}

/// Port of C `ocerz_jit_tcache_final` (src/jit.c:24900).
pub fn jit_tcache_final() {
    todo!("port ocerz_jit_tcache_final")
}

/// Port of C `tc_roundtrip` (src/jit.c:24907).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_roundtrip(jit: *mut Jit, blk: *mut JitBlock, entry: *mut u32) -> *mut u32 {
    todo!("port tc_roundtrip")
}

// TODO(port): C macro TC_RB = ( p ) ( ( p ) ? ( p ) + d : NULL ) (src/jit.c:24959)

/// C `TC_BATCH_MAX` (src/jit.c:24986).
pub(super) const TC_BATCH_MAX: u64 = 256u64;

/// C `TCB_SLOTS` (src/jit.c:24987).
pub(super) const TCB_SLOTS: u64 = 512u64;

/// C `static JitBlock *[256] g_tcb_blk` (src/jit.c:24988).
pub(super) static G_TCB_BLK: crate::util::RacyCell<[*mut JitBlock; 256]> =
    // SAFETY: all-zero bytes are a valid `[*mut JitBlock; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t[512] g_tcb_ix` (src/jit.c:24989).
pub(super) static G_TCB_IX: crate::util::RacyCell<[u16; 512]> =
    // SAFETY: all-zero bytes are a valid `[u16; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_tcb_n` (src/jit.c:24990).
pub(super) static G_TCB_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_tcb_on` (src/jit.c:24990).
pub(super) static G_TCB_ON: AtomicI32 = AtomicI32::new(0);

/// Port of C `tcb_add` (src/jit.c:24992).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tcb_add(blk: *mut JitBlock) {
    todo!("port tcb_add")
}

/// Port of C `tcb_clear` (src/jit.c:25001).
pub(super) fn tcb_clear() {
    todo!("port tcb_clear")
}

/// Port of C `tcb_find` (src/jit.c:25007).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tcb_find(key: u64) -> *mut JitBlock {
    todo!("port tcb_find")
}

/// Port of C `blk_chain_edges` (src/jit.c:25017).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_chain_edges(jit: *mut Jit, blk: *mut JitBlock) {
    todo!("port blk_chain_edges")
}

/// Port of C `blk_chain_install` (src/jit.c:25050).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_chain_install(jit: *mut Jit, blk: *mut JitBlock) {
    todo!("port blk_chain_install")
}

/// C `TcRec` (jit.c:25060).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcRec {
    pub h: TcRecHead,
    pub dep_hash: u64,
    pub hoist_sig: u64,
    pub code_words: u32,
    pub entry_mod: u32,
    pub n_insns: u32,
    pub n_kept: u32,
    pub n_rel: u32,
    pub n_dep: u32,
    pub n_oslow: u32,
    pub n_lanerec: u32,
    pub n_push_fix: u32,
    pub n_pushelide: u32,
    pub body_code: u32,
    pub body_noreload: u32,
    pub stop_patch: u32,
    pub stop_insn: u32,
    pub n_inlined: i32,
    pub n_slow: i32,
    pub entry_live: u16,
    pub xmm_pinned: u16,
    pub n_edges: u8,
    pub n_stop_extra: u8,
    pub n_pinned: u8,
    pub pin_class: u8,
    pub ordered_loads: u8,
    pub flags: u8,
    pub cache_tag: [u8; 6],
    pub host_holds: [u8; 16],
    pub guest_in_host: [i8; 16],
    pub img_id: u64,
    pub img_lo: u64,
    pub img_hi: u64,
    pub epi_off: u32,
    pub epi_w: u32,
    pub epi_key: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(TcRec, h) == 0);
    assert!(core::mem::offset_of!(TcRec, dep_hash) == 24);
    assert!(core::mem::offset_of!(TcRec, hoist_sig) == 32);
    assert!(core::mem::offset_of!(TcRec, code_words) == 40);
    assert!(core::mem::offset_of!(TcRec, entry_mod) == 44);
    assert!(core::mem::offset_of!(TcRec, n_insns) == 48);
    assert!(core::mem::offset_of!(TcRec, n_kept) == 52);
    assert!(core::mem::offset_of!(TcRec, n_rel) == 56);
    assert!(core::mem::offset_of!(TcRec, n_dep) == 60);
    assert!(core::mem::offset_of!(TcRec, n_oslow) == 64);
    assert!(core::mem::offset_of!(TcRec, n_lanerec) == 68);
    assert!(core::mem::offset_of!(TcRec, n_push_fix) == 72);
    assert!(core::mem::offset_of!(TcRec, n_pushelide) == 76);
    assert!(core::mem::offset_of!(TcRec, body_code) == 80);
    assert!(core::mem::offset_of!(TcRec, body_noreload) == 84);
    assert!(core::mem::offset_of!(TcRec, stop_patch) == 88);
    assert!(core::mem::offset_of!(TcRec, stop_insn) == 92);
    assert!(core::mem::offset_of!(TcRec, n_inlined) == 96);
    assert!(core::mem::offset_of!(TcRec, n_slow) == 100);
    assert!(core::mem::offset_of!(TcRec, entry_live) == 104);
    assert!(core::mem::offset_of!(TcRec, xmm_pinned) == 106);
    assert!(core::mem::offset_of!(TcRec, n_edges) == 108);
    assert!(core::mem::offset_of!(TcRec, n_stop_extra) == 109);
    assert!(core::mem::offset_of!(TcRec, n_pinned) == 110);
    assert!(core::mem::offset_of!(TcRec, pin_class) == 111);
    assert!(core::mem::offset_of!(TcRec, ordered_loads) == 112);
    assert!(core::mem::offset_of!(TcRec, flags) == 113);
    assert!(core::mem::offset_of!(TcRec, cache_tag) == 114);
    assert!(core::mem::offset_of!(TcRec, host_holds) == 120);
    assert!(core::mem::offset_of!(TcRec, guest_in_host) == 136);
    assert!(core::mem::offset_of!(TcRec, img_id) == 152);
    assert!(core::mem::offset_of!(TcRec, img_lo) == 160);
    assert!(core::mem::offset_of!(TcRec, img_hi) == 168);
    assert!(core::mem::offset_of!(TcRec, epi_off) == 176);
    assert!(core::mem::offset_of!(TcRec, epi_w) == 180);
    assert!(core::mem::offset_of!(TcRec, epi_key) == 184);
    assert!(core::mem::size_of::<TcRec>() == 192);
    assert!(core::mem::align_of::<TcRec>() == 8);
};

impl Default for TcRec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TcDep` (jit.c:25074).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcDep {
    pub lo: u64,
    pub hi: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(TcDep, lo) == 0);
    assert!(core::mem::offset_of!(TcDep, hi) == 8);
    assert!(core::mem::size_of::<TcDep>() == 16);
    assert!(core::mem::align_of::<TcDep>() == 8);
};

impl Default for TcDep {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TcStop` (jit.c:25075).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcStop {
    pub off: u32,
    pub insn: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(TcStop, off) == 0);
    assert!(core::mem::offset_of!(TcStop, insn) == 4);
    assert!(core::mem::size_of::<TcStop>() == 8);
    assert!(core::mem::align_of::<TcStop>() == 4);
};

impl Default for TcStop {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TcEdge` (jit.c:25076).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcEdge {
    pub target_rip: u64,
    pub jcc_rip: u64,
    pub patch_b: u32,
    pub fallback_insn: u32,
    pub cond_site: u32,
    pub cond_orig: u32,
    pub kind: u8,
    pub pin_class: u8,
    pub side: u8,
    pub probing: u8,
    pub pad: [u8; 4],
}

const _: () = {
    assert!(core::mem::offset_of!(TcEdge, target_rip) == 0);
    assert!(core::mem::offset_of!(TcEdge, jcc_rip) == 8);
    assert!(core::mem::offset_of!(TcEdge, patch_b) == 16);
    assert!(core::mem::offset_of!(TcEdge, fallback_insn) == 20);
    assert!(core::mem::offset_of!(TcEdge, cond_site) == 24);
    assert!(core::mem::offset_of!(TcEdge, cond_orig) == 28);
    assert!(core::mem::offset_of!(TcEdge, kind) == 32);
    assert!(core::mem::offset_of!(TcEdge, pin_class) == 33);
    assert!(core::mem::offset_of!(TcEdge, side) == 34);
    assert!(core::mem::offset_of!(TcEdge, probing) == 35);
    assert!(core::mem::offset_of!(TcEdge, pad) == 36);
    assert!(core::mem::size_of::<TcEdge>() == 40);
    assert!(core::mem::align_of::<TcEdge>() == 8);
};

impl Default for TcEdge {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TcProf` (jit.c:25081).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcProf {
    pub ft_site: u32,
    pub tk_trip: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(TcProf, ft_site) == 0);
    assert!(core::mem::offset_of!(TcProf, tk_trip) == 4);
    assert!(core::mem::size_of::<TcProf>() == 8);
    assert!(core::mem::align_of::<TcProf>() == 4);
};

impl Default for TcProf {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TCF_COMPACT` (src/jit.c).
pub(super) const TCF_COMPACT: i64 = 1;

/// C `TCF_FAULTF` (src/jit.c).
pub(super) const TCF_FAULTF: i64 = 2;

/// C `TCF_PROF` (src/jit.c).
pub(super) const TCF_PROF: i64 = 4;

/// C `TCF_LEARNED` (src/jit.c).
pub(super) const TCF_LEARNED: i64 = 8;

/// C `TCF_PRISTINE` (src/jit.c).
pub(super) const TCF_PRISTINE: i64 = 16;

/// C `TCF_LOWSPEC` (src/jit.c).
pub(super) const TCF_LOWSPEC: i64 = 32;

/// C `TC_NONE` (src/jit.c:25083).
pub(super) const TC_NONE: u64 = (u32::MAX as u64);

/// C `TC_OUT_MAX` (src/jit.c:25084).
pub(super) const TC_OUT_MAX: u64 = 256u64 << 10u64;

/// C `TC_HASH_SEED` (src/jit.c:25085).
pub(super) const TC_HASH_SEED: u64 = 0x243f6a8885a308d3u64;

/// C `TcView` (jit.c:25088).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcView {
    pub r: *const TcRec,
    pub code: *const u32,
    pub rel: *const TcReloc,
    pub dep: *const TcDep,
    pub insn_off: *const u32,
    pub iref: *const JitInsnRef,
    pub insns: *const X86Insn,
    pub ff: *const JitFaultFlagRecipe,
    pub oslow: *const c_void,
    pub lanerec: *const JitLaneRec,
    pub push_fix: *const u32,
    pub pushelide: *const c_void,
    pub stop: *const TcStop,
    pub edge: *const TcEdge,
    pub prof: *const TcProf,
}

const _: () = {
    assert!(core::mem::offset_of!(TcView, r) == 0);
    assert!(core::mem::offset_of!(TcView, code) == 8);
    assert!(core::mem::offset_of!(TcView, rel) == 16);
    assert!(core::mem::offset_of!(TcView, dep) == 24);
    assert!(core::mem::offset_of!(TcView, insn_off) == 32);
    assert!(core::mem::offset_of!(TcView, iref) == 40);
    assert!(core::mem::offset_of!(TcView, insns) == 48);
    assert!(core::mem::offset_of!(TcView, ff) == 56);
    assert!(core::mem::offset_of!(TcView, oslow) == 64);
    assert!(core::mem::offset_of!(TcView, lanerec) == 72);
    assert!(core::mem::offset_of!(TcView, push_fix) == 80);
    assert!(core::mem::offset_of!(TcView, pushelide) == 88);
    assert!(core::mem::offset_of!(TcView, stop) == 96);
    assert!(core::mem::offset_of!(TcView, edge) == 104);
    assert!(core::mem::offset_of!(TcView, prof) == 112);
    assert!(core::mem::size_of::<TcView>() == 120);
    assert!(core::mem::align_of::<TcView>() == 8);
};

impl Default for TcView {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static uint64_t g_tc_key` (src/jit.c:25106).
pub(super) static G_TC_KEY: AtomicU64 = AtomicU64::new(0);

/// C `static TcDep[4096] g_tc_mdep` (src/jit.c:25107).
pub(super) static G_TC_MDEP: crate::util::RacyCell<[TcDep; 4096]> =
    // SAFETY: all-zero bytes are a valid `[TcDep; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[65536] g_tc_mbytes` (src/jit.c:25108).
pub(super) static G_TC_MBYTES: crate::util::RacyCell<[u8; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u8; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t * g_tc_out` (src/jit.c:25109).
pub(super) static G_TC_OUT: core::sync::atomic::AtomicPtr<u8> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_tc_opos` (src/jit.c:25110).
pub(super) static G_TC_OPOS: AtomicUsize = AtomicUsize::new(0);

/// Port of C `tc_log_init` (src/jit.c:25112).
pub(super) fn tc_log_init() {
    todo!("port tc_log_init")
}

/// Port of C `tc_usable` (src/jit.c:25124).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_usable(jit: *const Jit) -> i32 {
    todo!("port tc_usable")
}

/// Port of C `tc_fixed` (src/jit.c:25130).
pub(super) fn tc_fixed(a: u64) -> i32 {
    todo!("port tc_fixed")
}

/// Port of C `tc_image_of` (src/jit.c:25135).
pub(super) fn tc_image_of(rip: u64) -> i32 {
    todo!("port tc_image_of")
}

/// Port of C `tc_keepable` (src/jit.c:25157).
pub(super) fn tc_keepable(rip: u64, mode32: i32) -> i32 {
    todo!("port tc_keepable")
}

/// C `static int g_tc_from_profile` (src/jit.c:25166).
pub(super) static G_TC_FROM_PROFILE: AtomicI32 = AtomicI32::new(0);

/// Port of C `tc_prof_note` (src/jit.c:25180).
pub(super) fn tc_prof_note(rip: u64) {
    todo!("port tc_prof_note")
}

/// Port of C `tc_mix` (src/jit.c:25192).
pub(super) fn tc_mix(h: u64, w: u64) -> u64 {
    todo!("port tc_mix")
}

/// C `TC_HWTSO_SALT` (src/jit.c:25205).
pub(super) const TC_HWTSO_SALT: u64 = 0x48775453784f5244u64;

/// Port of C `tc_key` (src/jit.c:25206).
pub(super) fn tc_key(rip: u64, mode32: i32) -> u64 {
    todo!("port tc_key")
}

/// Port of C `tc_key_rip` (src/jit.c:25219).
pub(super) fn tc_key_rip(key: u64) -> u64 {
    todo!("port tc_key_rip")
}

/// Port of C `tc_hash_range` (src/jit.c:25224).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_hash_range(h: u64, lo: u64, p: *const u8, n: u64) -> u64 {
    todo!("port tc_hash_range")
}

/// Port of C `cmp_dlog` (src/jit.c:25240).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cmp_dlog(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_dlog")
}

/// Port of C `tc_deps_build` (src/jit.c:25248).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_deps_build(ndep: *mut u32, hash: *mut u64) -> i32 {
    todo!("port tc_deps_build")
}

/// C `static int g_cache_text_touched` (src/jit.c:25300).
pub(super) static G_CACHE_TEXT_TOUCHED: AtomicI32 = AtomicI32::new(0);

/// Port of C `tc_cache_tag` (src/jit.c:25302).
pub(super) fn tc_cache_tag() -> u64 {
    todo!("port tc_cache_tag")
}

/// Port of C `tc_pristine_on` (src/jit.c:25315).
pub(super) fn tc_pristine_on() -> i32 {
    todo!("port tc_pristine_on")
}

/// Port of C `tc_rec_pristine` (src/jit.c:25322).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_rec_pristine(r: *const TcRec) -> i32 {
    todo!("port tc_rec_pristine")
}

/// Port of C `tc_deps_check` (src/jit.c:25329).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_deps_check(d: *const TcDep, n: u32, want: u64) -> i32 {
    todo!("port tc_deps_check")
}

/// Port of C `tc_out` (src/jit.c:25354).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_out(p: *const c_void, n: usize) -> i32 {
    todo!("port tc_out")
}

/// Port of C `tc_off` (src/jit.c:25366).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_off(blk: *const JitBlock, p: *const u32) -> u32 {
    todo!("port tc_off")
}

/// Port of C `stop_sites_running` (src/jit.c:25374).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stop_sites_running(b: *const JitBlock) -> i32 {
    todo!("port stop_sites_running")
}

/// C `EPI_MAX_WORDS` (src/jit.c:25398).
pub(super) const EPI_MAX_WORDS: u64 = 256u64;

/// C `EPI_MAX_REL` (src/jit.c:25399).
pub(super) const EPI_MAX_REL: u64 = 4u64;

/// C `EpiShare` (jit.c:25400).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct EpiShare {
    pub key: u64,
    pub addr: *mut u32,
    pub n: u32,
    pub nrel: u32,
    pub norm: *mut u32,
    pub rel: [TcReloc; 4],
}

const _: () = {
    assert!(core::mem::offset_of!(EpiShare, key) == 0);
    assert!(core::mem::offset_of!(EpiShare, addr) == 8);
    assert!(core::mem::offset_of!(EpiShare, n) == 16);
    assert!(core::mem::offset_of!(EpiShare, nrel) == 20);
    assert!(core::mem::offset_of!(EpiShare, norm) == 24);
    assert!(core::mem::offset_of!(EpiShare, rel) == 32);
    assert!(core::mem::size_of::<EpiShare>() == 96);
    assert!(core::mem::align_of::<EpiShare>() == 8);
};

impl Default for EpiShare {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `epi_share_on` (src/jit.c:25408).
pub(super) fn epi_share_on() -> i32 {
    todo!("port epi_share_on")
}

/// Port of C `epi_norm` (src/jit.c:25416).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn epi_norm(
    w: *const u32,
    n: u32,
    rel: *const TcReloc,
    nrel: i32,
    base: u32,
    out: *mut u32,
    orel: *mut TcReloc,
    onrel: *mut u32,
) -> u64 {
    todo!("port epi_norm")
}

/// Port of C `epi_rel_same` (src/jit.c:25446).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn epi_rel_same(a: *const TcReloc, b: *const TcReloc, n: u32) -> i32 {
    todo!("port epi_rel_same")
}

/// Port of C `epi_share_find` (src/jit.c:25455).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn epi_share_find(
    jit: *const Jit,
    key: u64,
    norm: *const u32,
    n: u32,
    orel: *const TcReloc,
    nrel: u32,
    site: *const u32,
) -> *const EpiShare {
    todo!("port epi_share_find")
}

/// Port of C `epi_share_add` (src/jit.c:25469).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn epi_share_add(
    jit: *mut Jit,
    key: u64,
    addr: *mut u32,
    norm: *const u32,
    n: u32,
    orel: *const TcReloc,
    nrel: u32,
) {
    todo!("port epi_share_add")
}

/// Port of C `epi_share_reset` (src/jit.c:25495).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn epi_share_reset(jit: *mut Jit) {
    todo!("port epi_share_reset")
}

/// C `static uint32_t[256] g_epi_save` (src/jit.c:25502).
pub(super) static G_EPI_SAVE: crate::util::RacyCell<[u32; 256]> =
    // SAFETY: all-zero bytes are a valid `[u32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_epi_key` (src/jit.c:25503).
pub(super) static G_EPI_KEY: AtomicU64 = AtomicU64::new(0);

/// Port of C `epi_share_find_key` (src/jit.c:25506).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn epi_share_find_key(jit: *const Jit, key: u64, n: u32, site: *const u32) -> *const EpiShare {
    todo!("port epi_share_find_key")
}

/// Port of C `tc_put` (src/jit.c:25517).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_put(jit: *mut Jit, blk: *mut JitBlock) {
    todo!("port tc_put")
}

// TODO(port): C macro TC_TAKE = ( dst , type , count ) do { size_t nb_ = ( size_t ) ( count ) * sizeof ( type ) ; if ( p > end || ( size_t ) ( end - p ) < nb_ ) return 0 ; ( dst ) = ( const type * ) ( const void * ) p ; p += ( nb_ + 7 ) & ~ ( size_t ) 7 ; } while ( 0 ) (src/jit.c:25647)

/// Port of C `tc_parse` (src/jit.c:25654).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_parse(h: *const TcRecHead, v: *mut TcView) -> i32 {
    todo!("port tc_parse")
}

/// Port of C `tc_free_blk` (src/jit.c:25716).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_free_blk(b: *mut JitBlock) {
    todo!("port tc_free_blk")
}

// TODO(port): C function-like macro `TC_R16` at src/jit.c:25738

/// Port of C `tc_carve` (src/jit.c:25740).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_carve(at: *mut *mut u8, src: *const c_void, n: usize) -> *mut c_void {
    todo!("port tc_carve")
}

/// Port of C `tc_dup` (src/jit.c:25753).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_dup(p: *const c_void, n: usize, fail: *mut i32) -> *mut c_void {
    todo!("port tc_dup")
}

/// Port of C `tc_reloc_begin` (src/jit.c:25765).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_reloc_begin(v: *const TcView, rip: u64) -> i32 {
    todo!("port tc_reloc_begin")
}

/// Port of C `tc_load` (src/jit.c:25780).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_load(jit: *mut Jit, h: *const TcRecHead, rip: u64, mode32: i32) -> *mut JitBlock {
    todo!("port tc_load")
}

// TODO(port): initializer at src/jit.c:25800
/// C `static int g_tc_slab` (src/jit.c:25800).
pub(super) static G_TC_SLAB: AtomicI32 = AtomicI32::new(0);

/// Port of C `tc_build_blk` (src/jit.c:25802).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_build_blk(vp: *const TcView, rip: u64, mode32: i32) -> *mut JitBlock {
    todo!("port tc_build_blk")
}

/// C `TcPrep` (jit.c:25885).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcPrep {
    pub v: TcView,
    pub blk: *mut JitBlock,
}

const _: () = {
    assert!(core::mem::offset_of!(TcPrep, v) == 0);
    assert!(core::mem::offset_of!(TcPrep, blk) == 120);
    assert!(core::mem::size_of::<TcPrep>() == 128);
    assert!(core::mem::align_of::<TcPrep>() == 8);
};

impl Default for TcPrep {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `tc_prep` (src/jit.c:25890).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_prep(h: *const TcRecHead, key: u64) -> *mut c_void {
    todo!("port tc_prep")
}

/// Port of C `tc_unprep` (src/jit.c:25902).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_unprep(pp: *mut c_void) {
    todo!("port tc_unprep")
}

// TODO(port): initializer at src/jit.c:25911
/// C `static int g_tc_prep_on` (src/jit.c:25911).
pub(super) static G_TC_PREP_ON: AtomicI32 = AtomicI32::new(0);

/// Port of C `tc_prep_init` (src/jit.c:25913).
pub(super) fn tc_prep_init() {
    todo!("port tc_prep_init")
}

/// Port of C `tc_load_rec` (src/jit.c:25927).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_load_rec(jit: *mut Jit, vp: *const TcView, rip: u64, mode32: i32) -> *mut JitBlock {
    todo!("port tc_load_rec")
}

/// Port of C `tc_load_prepped` (src/jit.c:25937).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_load_prepped(jit: *mut Jit, h: *const TcRecHead, p: *mut TcPrep, rip: u64) -> *mut JitBlock {
    todo!("port tc_load_prepped")
}

/// Port of C `tc_load_built` (src/jit.c:25955).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_load_built(
    jit: *mut Jit,
    vp: *const TcView,
    rip: u64,
    mode32: i32,
    blk: *mut JitBlock,
) -> *mut JitBlock {
    todo!("port tc_load_built")
}

// TODO(port): C macro TC_AT = ( o ) ( ( o ) == TC_NONE ? NULL : c + ( o ) ) (src/jit.c:26034)

/// Port of C `tc_batch_end` (src/jit.c:26139).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_batch_end(jit: *mut Jit) {
    todo!("port tc_batch_end")
}

/// Port of C `tc_image_rec_rip` (src/jit.c:26187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_image_rec_rip(h: *const TcRecHead, p: *const TcPrep) -> u64 {
    todo!("port tc_image_rec_rip")
}

/// C `TcAheadSave` (jit.c:26201).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcAheadSave {
    pub pm: i32,
    pub pwo: i32,
    pub pk: u64,
    pub plo: u64,
    pub phi: u64,
    pub pid: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(TcAheadSave, pm) == 0);
    assert!(core::mem::offset_of!(TcAheadSave, pwo) == 4);
    assert!(core::mem::offset_of!(TcAheadSave, pk) == 8);
    assert!(core::mem::offset_of!(TcAheadSave, plo) == 16);
    assert!(core::mem::offset_of!(TcAheadSave, phi) == 24);
    assert!(core::mem::offset_of!(TcAheadSave, pid) == 32);
    assert!(core::mem::size_of::<TcAheadSave>() == 40);
    assert!(core::mem::align_of::<TcAheadSave>() == 8);
};

impl Default for TcAheadSave {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `tc_wx_hold_on` (src/jit.c:26206).
pub(super) fn tc_wx_hold_on() -> i32 {
    todo!("port tc_wx_hold_on")
}

/// Port of C `tc_ahead_begin` (src/jit.c:26214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_ahead_begin(sv: *mut TcAheadSave) {
    todo!("port tc_ahead_begin")
}

/// Port of C `tc_ahead_one` (src/jit.c:26237).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_ahead_one(jit: *mut Jit, rec: *mut TcRecHead, key: u64, prep: *mut c_void) -> i32 {
    todo!("port tc_ahead_one")
}

/// Port of C `tc_ahead_end` (src/jit.c:26265).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_ahead_end(jit: *mut Jit, sv: *const TcAheadSave) {
    todo!("port tc_ahead_end")
}

/// Port of C `tc_load_ahead` (src/jit.c:26293).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_load_ahead(jit: *mut Jit) {
    todo!("port tc_load_ahead")
}

/// C `TCI_BATCH` (src/jit.c:26332).
pub(super) const TCI_BATCH: u64 = 32u64;

/// C `TCI_IDLE_NS` (src/jit.c:26333).
pub(super) const TCI_IDLE_NS: u64 = 3000000000u64;

/// C `TCI_MIN` (src/jit.c:26334).
pub(super) const TCI_MIN: u64 = 12000u64;

/// C `TCI_DEFER` (src/jit.c:26335).
pub(super) const TCI_DEFER: u64 = 4096u64;

/// C `static int g_tci_started` (src/jit.c:26337).
pub(super) static G_TCI_STARTED: AtomicI32 = AtomicI32::new(0);

/// Port of C `tc_installer_on` (src/jit.c:26339).
pub(super) fn tc_installer_on() -> i32 {
    todo!("port tc_installer_on")
}

/// Port of C `tc_installer_main` (src/jit.c:26349).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_installer_main(arg: *mut c_void) -> *mut c_void {
    todo!("port tc_installer_main")
}

/// Port of C `tc_installer_start` (src/jit.c:26431).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_installer_start(jit: *mut Jit) {
    todo!("port tc_installer_start")
}

/// Port of C `tc_verify` (src/jit.c:26447).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_verify(jit: *mut Jit, blk: *mut JitBlock, h: *const TcRecHead) {
    todo!("port tc_verify")
}

/// Port of C `tc_insns_differ` (src/jit.c:26457).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_insns_differ(blk: *const JitBlock, v: *const TcView) -> i32 {
    todo!("port tc_insns_differ")
}

/// Port of C `tc_verify_rec` (src/jit.c:26476).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_verify_rec(jit: *mut Jit, blk: *mut JitBlock, vp: *const TcView) {
    todo!("port tc_verify_rec")
}

/// Port of C `pending_drop` (src/jit.c:26590).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pending_drop(key: u64, src: *const JitBlock, edge: i32) {
    todo!("port pending_drop")
}

/// Port of C `cont_publish` (src/jit.c:26605).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cont_publish(blk: *mut JitBlock) {
    todo!("port cont_publish")
}

/// Port of C `cont_unplace` (src/jit.c:26620).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cont_unplace(l: *mut JitLayout) {
    todo!("port cont_unplace")
}

/// Port of C `cont_detach` (src/jit.c:26632).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cont_detach(jit: *mut Jit, blk: *mut JitBlock) {
    todo!("port cont_detach")
}

/// Port of C `cont_place` (src/jit.c:26644).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cont_place(jit: *mut Jit, l: *mut JitLayout) {
    todo!("port cont_place")
}

/// Port of C `translate` (src/jit.c:26668).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn translate(jit: *mut Jit, rip: u64, mode32: i32) -> *mut JitBlock {
    todo!("port translate")
}

/// Port of C `translate_one` (src/jit.c:26679).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn translate_one(jit: *mut Jit, rip: u64, mode32: i32) -> *mut JitBlock {
    todo!("port translate_one")
}
