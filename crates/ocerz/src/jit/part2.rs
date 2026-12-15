//! Lines 5568-11287 of the C file `src/jit.c`, part 2 of 6 of [`super`].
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

/// Port of C `insn_const_addr` (src/jit.c:5568).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn insn_const_addr(insn: *const X86Insn, ga: *mut u64) -> i32 {
    todo!("port insn_const_addr")
}

/// C `GUARD_ARMS_MAX` (src/jit.c:5587).
pub(super) const GUARD_ARMS_MAX: u64 = 512u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:5589:8)` (jit.c:5589).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GGarmT {
    pub site: *mut u32,
    pub back: *mut u32,
    pub reg: i32,
    pub idx: i32,
    pub kind: i32,
    pub src: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GGarmT, site) == 0);
    assert!(core::mem::offset_of!(GGarmT, back) == 8);
    assert!(core::mem::offset_of!(GGarmT, reg) == 16);
    assert!(core::mem::offset_of!(GGarmT, idx) == 20);
    assert!(core::mem::offset_of!(GGarmT, kind) == 24);
    assert!(core::mem::offset_of!(GGarmT, src) == 28);
    assert!(core::mem::size_of::<GGarmT>() == 32);
    assert!(core::mem::align_of::<GGarmT>() == 8);
};

impl Default for GGarmT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:5589:8)[512] g_garm` (src/jit.c:5589).
pub(super) static G_GARM: crate::util::RacyCell<[GGarmT; 512]> =
    // SAFETY: all-zero bytes are a valid `[GGarmT; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_garm` (src/jit.c:5590).
pub(super) static G_N_GARM: AtomicI32 = AtomicI32::new(0);

/// Port of C `low_guard_fast_ok` (src/jit.c:5596).
pub(super) fn low_guard_fast_ok() -> i32 {
    todo!("port low_guard_fast_ok")
}

/// Port of C `lowstack_delta_ok` (src/jit.c:5628).
pub(super) fn lowstack_delta_ok() -> i32 {
    todo!("port lowstack_delta_ok")
}

/// Port of C `emit_delta_of` (src/jit.c:5637).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_delta_of(b: *mut A64Buf, rd: i32, src: i32) {
    todo!("port emit_delta_of")
}

/// Port of C `emit_stack_delta_into` (src/jit.c:5644).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_stack_delta_into(b: *mut A64Buf, rd: i32) {
    todo!("port emit_stack_delta_into")
}

/// Port of C `emit_lowptr_from_guest` (src/jit.c:5655).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_lowptr_from_guest(b: *mut A64Buf) {
    todo!("port emit_lowptr_from_guest")
}

/// Port of C `emit_stack_delta` (src/jit.c:5663).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_stack_delta(b: *mut A64Buf) {
    todo!("port emit_stack_delta")
}

/// Port of C `emit_lowptr_check` (src/jit.c:5673).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_lowptr_check(b: *mut A64Buf) {
    todo!("port emit_lowptr_check")
}

/// Port of C `emit_stack_delta_check` (src/jit.c:5691).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_stack_delta_check(b: *mut A64Buf) {
    todo!("port emit_stack_delta_check")
}

/// Port of C `rsp_small_adjust` (src/jit.c:5713).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rsp_small_adjust(in_: *const X86Insn) -> i32 {
    todo!("port rsp_small_adjust")
}

/// Port of C `lowstack_disturbs` (src/jit.c:5725).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lowstack_disturbs(in_: *const X86Insn) -> i32 {
    todo!("port lowstack_disturbs")
}

/// Port of C `insn_stack_implicit` (src/jit.c:5741).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn insn_stack_implicit(in_: *const X86Insn) -> i32 {
    todo!("port insn_stack_implicit")
}

/// Port of C `insn_stack_only` (src/jit.c:5761).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn insn_stack_only(in_: *const X86Insn) -> i32 {
    todo!("port insn_stack_only")
}

/// Port of C `insn_shift_by_cl` (src/jit.c:5793).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn insn_shift_by_cl(in_: *const X86Insn) -> i32 {
    todo!("port insn_shift_by_cl")
}

/// C `static const X86Insn * g_wtab_insns` (src/jit.c:5807).
pub(super) static G_WTAB_INSNS: core::sync::atomic::AtomicPtr<X86Insn> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_wtab_n` (src/jit.c:5808).
pub(super) static G_WTAB_N: AtomicI32 = AtomicI32::new(0);

/// C `static uint16_t g_wtab_built` (src/jit.c:5809).
pub(super) static G_WTAB_BUILT: AtomicU16 = AtomicU16::new(0);

/// C `static int16_t[16][257] g_wtab_wr` (src/jit.c:5810).
pub(super) static G_WTAB_WR: crate::util::RacyCell<[[i16; 257]; 16]> =
    // SAFETY: all-zero bytes are a valid `[[i16; 257]; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int16_t[16][257] g_wtab_md` (src/jit.c:5810).
pub(super) static G_WTAB_MD: crate::util::RacyCell<[[i16; 257]; 16]> =
    // SAFETY: all-zero bytes are a valid `[[i16; 257]; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `wtab_reg` (src/jit.c:5811).
pub(super) fn wtab_reg(r: u32) -> i32 {
    todo!("port wtab_reg")
}

/// Port of C `wtab_unwritten` (src/jit.c:5834).
pub(super) fn wtab_unwritten(r: u32) -> i32 {
    todo!("port wtab_unwritten")
}

/// C `WG_HIGH` (src/jit.c:5853).
pub(super) const WG_HIGH: u64 = 2u64;

/// Port of C `wine_guard_expects_high` (src/jit.c:5854).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn wine_guard_expects_high(insn: *const X86Insn) -> i32 {
    todo!("port wine_guard_expects_high")
}

/// Port of C `wine_guard` (src/jit.c:5870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn wine_guard(b: *mut A64Buf, insn: *const X86Insn, addr_reg: i32) {
    todo!("port wine_guard")
}

/// Port of C `emit_commpage_guard` (src/jit.c:5903).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_commpage_guard(
    b: *mut A64Buf,
    insn: *const X86Insn,
    addr_reg: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> *mut u32 {
    todo!("port emit_commpage_guard")
}

/// Port of C `emit_guard_full` (src/jit.c:6019).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_guard_full(b: *mut A64Buf, addr_reg: i32) {
    todo!("port emit_guard_full")
}

/// Port of C `patch_guard_skip` (src/jit.c:6063).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn patch_guard_skip(skip: *mut u32, target: *mut u32) {
    todo!("port patch_guard_skip")
}

/// Port of C `emit_reload_mem_base` (src/jit.c:6070).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_reload_mem_base(b: *mut A64Buf) {
    todo!("port emit_reload_mem_base")
}

/// Port of C `emit_hoisted_mem_access` (src/jit.c:6111).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_hoisted_mem_access(
    b: *mut A64Buf,
    insn: *const X86Insn,
    mem: *const X86Operand,
    size: i32,
    value_reg: i32,
    store: i32,
) -> i32 {
    todo!("port emit_hoisted_mem_access")
}

/// Port of C `align_test_all` (src/jit.c:6174).
pub(super) fn align_test_all() -> i32 {
    todo!("port align_test_all")
}

/// Port of C `emit_granule_cross_test` (src/jit.c:6180).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_granule_cross_test(b: *mut A64Buf, size: i32, ra: i32, scratch: i32) {
    todo!("port emit_granule_cross_test")
}

/// Port of C `emit_guest_store_ordered` (src/jit.c:6187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_guest_store_ordered(b: *mut A64Buf, size: i32, rv: i32, ra: i32, scratch: i32) {
    todo!("port emit_guest_store_ordered")
}

/// Port of C `emit_guest_load_ordered` (src/jit.c:6232).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_guest_load_ordered(b: *mut A64Buf, size: i32, rd: i32, ra: i32, scratch: i32) {
    todo!("port emit_guest_load_ordered")
}

/// Port of C `emit_gpr_ld_at` (src/jit.c:6282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_gpr_ld_at(b: *mut A64Buf, size: i32, rd: i32, ra: i32, disp: i32, plain: i32) {
    todo!("port emit_gpr_ld_at")
}

/// Port of C `emit_gpr_lds_at` (src/jit.c:6305).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_gpr_lds_at(b: *mut A64Buf, size: i32, sf: i32, rd: i32, ra: i32, disp: i32) {
    todo!("port emit_gpr_lds_at")
}

/// Port of C `emit_gpr_st_at` (src/jit.c:6323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_gpr_st_at(b: *mut A64Buf, size: i32, rv: i32, ra: i32, disp: i32, plain: i32) {
    todo!("port emit_gpr_st_at")
}

/// Port of C `emit_gpr_ld_regoff` (src/jit.c:6345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_gpr_ld_regoff(b: *mut A64Buf, size: i32, rd: i32, ra: i32, ri: i32, scaled: i32, plain: i32) {
    todo!("port emit_gpr_ld_regoff")
}

/// Port of C `emit_gpr_st_regoff` (src/jit.c:6352).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_gpr_st_regoff(b: *mut A64Buf, size: i32, rv: i32, ra: i32, ri: i32, scaled: i32, plain: i32) {
    todo!("port emit_gpr_st_regoff")
}

/// Port of C `emit_v_st_ordered_fast` (src/jit.c:6359).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_st_ordered_fast(b: *mut A64Buf, size: i32, vs: i32, ra: i32, disp: i32) {
    todo!("port emit_v_st_ordered_fast")
}

/// Port of C `emit_v_acc_ordered_checked` (src/jit.c:6374).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_acc_ordered_checked(b: *mut A64Buf, size: i32, vr: i32, ra: i32, disp: i32, store: i32) {
    todo!("port emit_v_acc_ordered_checked")
}

/// C `L0_NLANES` (src/jit.c:6404).
pub(super) const L0_NLANES: u64 = 12u64;

/// C `FPB_UNDO_MAX` (src/jit.c:6405).
pub(super) const FPB_UNDO_MAX: u64 = 8u64;

// TODO(port): initializer at src/jit.c:6406
/// C `static int g_l0_nlanes` (src/jit.c:6406).
pub(super) static G_L0_NLANES: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:6407
/// C `static int g_zero_vreg` (src/jit.c:6407).
pub(super) static G_ZERO_VREG: AtomicI32 = AtomicI32::new(0);

/// C `static int g_blk_ymm_write` (src/jit.c:6408).
pub(super) static G_BLK_YMM_WRITE: AtomicI32 = AtomicI32::new(0);

// TODO(port): C macro YMMH_ALL_ZERO_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , ymmh_all_zero ) ) (src/jit.c:6409)

/// C `static int8_t[8] g_undo_vreg` (src/jit.c:6410).
pub(super) static G_UNDO_VREG: crate::util::RacyCell<[i8; 8]> =
    // SAFETY: all-zero bytes are a valid `[i8; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_undo_lanes` (src/jit.c:6411).
pub(super) static G_N_UNDO_LANES: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:6412
/// C `static int g_undo_want_slot` (src/jit.c:6412).
pub(super) static G_UNDO_WANT_SLOT: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:6412
/// C `static int g_undo_want_size` (src/jit.c:6412).
pub(super) static G_UNDO_WANT_SIZE: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:6412
/// C `static int g_undo_saved` (src/jit.c:6412).
pub(super) static G_UNDO_SAVED: AtomicI32 = AtomicI32::new(0);

/// Port of C `undo_save_hook` (src/jit.c:6413).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn undo_save_hook(b: *mut A64Buf, size: i32, vd: i32) {
    todo!("port undo_save_hook")
}

/// Port of C `emit_v_ld_at` (src/jit.c:6421).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_ld_at(b: *mut A64Buf, size: i32, vd: i32, ra: i32, disp: i32, plain: i32) {
    todo!("port emit_v_ld_at")
}

/// Port of C `emit_v_ld_at_` (src/jit.c:6426).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_ld_at_(b: *mut A64Buf, size: i32, vd: i32, ra: i32, disp: i32, plain: i32) {
    todo!("port emit_v_ld_at_")
}

/// Port of C `emit_v_st_at` (src/jit.c:6448).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_st_at(b: *mut A64Buf, size: i32, vs: i32, ra: i32, disp: i32, plain: i32) {
    todo!("port emit_v_st_at")
}

/// Port of C `emit_v_ld_regoff` (src/jit.c:6464).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_ld_regoff(b: *mut A64Buf, size: i32, vd: i32, ra: i32, ri: i32, scaled: i32, plain: i32) {
    todo!("port emit_v_ld_regoff")
}

/// Port of C `emit_v_st_regoff` (src/jit.c:6471).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_st_regoff(b: *mut A64Buf, size: i32, vs: i32, ra: i32, ri: i32, scaled: i32, plain: i32) {
    todo!("port emit_v_st_regoff")
}

/// Port of C `lowstack_disp_ok` (src/jit.c:6490).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lowstack_disp_ok(insn: *const X86Insn, m: *const X86Operand, size: i32, unscaled_ok: i32) -> i32 {
    todo!("port lowstack_disp_ok")
}

/// Port of C `lowstack_disp_ea` (src/jit.c:6497).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lowstack_disp_ea(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    size: i32,
    unscaled_ok: i32,
    base: *mut i32,
) -> i32 {
    todo!("port lowstack_disp_ea")
}

/// Port of C `llh_regoff_access` (src/jit.c:6522).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn llh_regoff_access(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    size: i32,
    reg: i32,
    store: i32,
    vec: i32,
) -> i32 {
    todo!("port llh_regoff_access")
}

/// Port of C `far_disp_ok` (src/jit.c:6585).
pub(super) fn far_disp_ok(d: i64) -> i32 {
    todo!("port far_disp_ok")
}

/// Port of C `fold_far_disp_from` (src/jit.c:6591).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fold_far_disp_from(b: *mut A64Buf, rd: i32, rn: i32, d: i64) {
    todo!("port fold_far_disp_from")
}

/// Port of C `fold_far_disp` (src/jit.c:6599).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fold_far_disp(b: *mut A64Buf, r: i32, d: i64) {
    todo!("port fold_far_disp")
}

/// Port of C `emit_plain_mem_fast` (src/jit.c:6601).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_plain_mem_fast(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    size: i32,
    reg: i32,
    store: i32,
    vec: i32,
) -> i32 {
    todo!("port emit_plain_mem_fast")
}

// TODO(port): C macro ACC_AT = ( ra , d ) do { if ( vec ) { if ( store ) emit_v_st_at ( b , size , reg , ( ra ) , ( int32_t ) ( d ) , plain ) ; else emit_v_ld_at ( b , size , reg , ( ra ) , ( int32_t ) ( d ) , plain ) ; } else { if ( store ) emit_gpr_st_at ( b , size , reg , ( ra ) , ( int32_t ) ( d ) , plain ) ; else emit_gpr_ld_at ( b , size , reg , ( ra ) , ( int32_t ) ( d ) , plain ) ; } } while ( 0 ) (src/jit.c:6638)

// TODO(port): C macro ACC_REGOFF = ( ra , ri , sc ) do { if ( vec ) { if ( store ) emit_v_st_regoff ( b , size , reg , ( ra ) , ( ri ) , ( sc ) , plain ) ; else emit_v_ld_regoff ( b , size , reg , ( ra ) , ( ri ) , ( sc ) , plain ) ; } else { if ( store ) emit_gpr_st_regoff ( b , size , reg , ( ra ) , ( ri ) , ( sc ) , plain ) ; else emit_gpr_ld_regoff ( b , size , reg , ( ra ) , ( ri ) , ( sc ) , plain ) ; } } while ( 0 ) (src/jit.c:6640)

/// Port of C `g_cur_insns_fwd` (src/jit.c:6736).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn g_cur_insns_fwd() -> *const X86Insn {
    todo!("port g_cur_insns_fwd")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:6738:8)` (jit.c:6738).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GEaCacheT {
    pub valid: i32,
    pub base: u32,
    pub index: u32,
    pub scale: i32,
    pub seq: u64,
    pub after: *const u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GEaCacheT, valid) == 0);
    assert!(core::mem::offset_of!(GEaCacheT, base) == 4);
    assert!(core::mem::offset_of!(GEaCacheT, index) == 8);
    assert!(core::mem::offset_of!(GEaCacheT, scale) == 12);
    assert!(core::mem::offset_of!(GEaCacheT, seq) == 16);
    assert!(core::mem::offset_of!(GEaCacheT, after) == 24);
    assert!(core::mem::size_of::<GEaCacheT>() == 32);
    assert!(core::mem::align_of::<GEaCacheT>() == 8);
};

impl Default for GEaCacheT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:6738:8) g_ea_cache` (src/jit.c:6742).
pub(super) static G_EA_CACHE: crate::util::RacyCell<GEaCacheT> =
    // SAFETY: all-zero bytes are a valid `GEaCacheT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/jit.c:6743
/// C `static int g_cur_fpb` (src/jit.c:6743).
pub(super) static G_CUR_FPB: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:6744
/// C `static int g_fcmp_self_vreg` (src/jit.c:6744).
pub(super) static G_FCMP_SELF_VREG: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:6745
/// C `static int g_fcmp_self_idx` (src/jit.c:6745).
pub(super) static G_FCMP_SELF_IDX: AtomicI32 = AtomicI32::new(0);

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:6747:8)` (jit.c:6747).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GWbT {
    pub valid: i32,
    pub idx: i32,
    pub spec: i32,
    pub reg: i32,
    pub base: u32,
    pub min: i32,
    pub seq: u64,
    pub start: *const u32,
    pub after: *const u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GWbT, valid) == 0);
    assert!(core::mem::offset_of!(GWbT, idx) == 4);
    assert!(core::mem::offset_of!(GWbT, spec) == 8);
    assert!(core::mem::offset_of!(GWbT, reg) == 12);
    assert!(core::mem::offset_of!(GWbT, base) == 16);
    assert!(core::mem::offset_of!(GWbT, min) == 20);
    assert!(core::mem::offset_of!(GWbT, seq) == 24);
    assert!(core::mem::offset_of!(GWbT, start) == 32);
    assert!(core::mem::offset_of!(GWbT, after) == 40);
    assert!(core::mem::size_of::<GWbT>() == 48);
    assert!(core::mem::align_of::<GWbT>() == 8);
};

impl Default for GWbT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:6747:8) g_wb` (src/jit.c:6747).
pub(super) static G_WB: crate::util::RacyCell<GWbT> =
    // SAFETY: all-zero bytes are a valid `GWbT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_wb_x16` (src/jit.c:6758).
pub(super) static G_WB_X16: AtomicI32 = AtomicI32::new(0);

/// Port of C `wb_reg` (src/jit.c:6759).
pub(super) fn wb_reg() -> i32 {
    todo!("port wb_reg")
}

/// Port of C `ea_cache_reset` (src/jit.c:6760).
pub(super) fn ea_cache_reset() {
    todo!("port ea_cache_reset")
}

/// Port of C `a64_word_may_write_reg` (src/jit.c:6761).
pub(super) fn a64_word_may_write_reg(w: u32, r: u32) -> i32 {
    todo!("port a64_word_may_write_reg")
}

/// Port of C `a64_word_may_write_x15` (src/jit.c:6768).
pub(super) fn a64_word_may_write_x15(w: u32) -> i32 {
    todo!("port a64_word_may_write_x15")
}

/// Port of C `ea_cache_usable` (src/jit.c:6769).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ea_cache_usable(b: *const A64Buf) -> i32 {
    todo!("port ea_cache_usable")
}

/// Port of C `ea_cache_reusable` (src/jit.c:6780).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ea_cache_reusable(b: *const A64Buf, op: *const X86Operand) -> i32 {
    todo!("port ea_cache_reusable")
}

/// Port of C `ea_cache_has_base` (src/jit.c:6786).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ea_cache_has_base(b: *const A64Buf, op: *const X86Operand) -> i32 {
    todo!("port ea_cache_has_base")
}

/// Port of C `ea_cache_set_full` (src/jit.c:6791).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ea_cache_set_full(b: *const A64Buf, base: u32, index: u32, scale: i32) {
    todo!("port ea_cache_set_full")
}

/// Port of C `ea_cache_set` (src/jit.c:6796).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ea_cache_set(b: *const A64Buf, op: *const X86Operand) {
    todo!("port ea_cache_set")
}

/// Port of C `ea_cache_step` (src/jit.c:6797).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ea_cache_step(in_: *const X86Insn, prev: *const X86Insn) {
    todo!("port ea_cache_step")
}

/// C `WB_HIGH` (src/jit.c:6831).
pub(super) const WB_HIGH: u64 = 3u64;

/// C `WB_LOW` (src/jit.c:6832).
pub(super) const WB_LOW: u64 = 4u64;

/// C `WA_AH` (src/jit.c:6833).
pub(super) const WA_AH: u64 = 5u64;

/// Port of C `insn_is_afp_fp` (src/jit.c:6844).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn insn_is_afp_fp(in_: *const X86Insn) -> i32 {
    todo!("port insn_is_afp_fp")
}

/// Port of C `blk_wants_ah` (src/jit.c:6863).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn blk_wants_ah(insns: *const X86Insn, n: i32) -> i32 {
    todo!("port blk_wants_ah")
}

/// Port of C `emit_ah_check` (src/jit.c:6870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_ah_check(b: *mut A64Buf) {
    todo!("port emit_ah_check")
}

/// Port of C `wine_base_min_disp` (src/jit.c:6896).
pub(super) fn wine_base_min_disp(greg: u32, from: i32) -> i32 {
    todo!("port wine_base_min_disp")
}

/// Port of C `wine_base_expects_high` (src/jit.c:6902).
pub(super) fn wine_base_expects_high(greg: u32) -> i32 {
    todo!("port wine_base_expects_high")
}

/// Port of C `wine_base_ea` (src/jit.c:6908).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn wine_base_ea(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    unscaled_ok: i32,
    disp_out: *mut i32,
    reg_out: *mut i32,
) -> i32 {
    todo!("port wine_base_ea")
}

/// Port of C `emit_mem_ea_plain` (src/jit.c:6993).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mem_ea_plain(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    ra_out: *mut i32,
    disp_out: *mut u32,
) -> i32 {
    todo!("port emit_mem_ea_plain")
}

/// Port of C `emit_mem_ea_plain_ex` (src/jit.c:6998).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mem_ea_plain_ex(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    ra_out: *mut i32,
    disp_out: *mut u32,
    unscaled_ok: i32,
) -> i32 {
    todo!("port emit_mem_ea_plain_ex")
}

/// Port of C `emit_mem_load_plain` (src/jit.c:7120).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mem_load_plain(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    rd: i32,
) -> i32 {
    todo!("port emit_mem_load_plain")
}

/// Port of C `emit_mov_mem` (src/jit.c:7164).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mov_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_mov_mem")
}

/// Port of C `emit_movx` (src/jit.c:7278).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_movx(
    b: *mut A64Buf,
    insn: *const X86Insn,
    is_signed: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_movx")
}

/// Port of C `stack_inline_enabled` (src/jit.c:7355).
pub(super) fn stack_inline_enabled() -> i32 {
    todo!("port stack_inline_enabled")
}

/// Port of C `m32_stack_low` (src/jit.c:7363).
pub(super) fn m32_stack_low() -> i32 {
    todo!("port m32_stack_low")
}

/// Port of C `m32_lowreg_ok` (src/jit.c:7375).
pub(super) fn m32_lowreg_ok() -> i32 {
    todo!("port m32_lowreg_ok")
}

/// Port of C `m32_stack_base_ok` (src/jit.c:7381).
pub(super) fn m32_stack_base_ok() -> i32 {
    todo!("port m32_stack_base_ok")
}

/// Port of C `m32_stack_st` (src/jit.c:7390).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn m32_stack_st(b: *mut A64Buf, rv: i32, wa: i32) {
    todo!("port m32_stack_st")
}

/// Port of C `m32_stack_ld` (src/jit.c:7401).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn m32_stack_ld(b: *mut A64Buf, rd: i32, wa: i32) {
    todo!("port m32_stack_ld")
}

/// Port of C `m32_stack_ok` (src/jit.c:7412).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn m32_stack_ok(insn: *const X86Insn) -> i32 {
    todo!("port m32_stack_ok")
}

/// Port of C `emit_push_pop32` (src/jit.c:7417).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_push_pop32(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_push_pop32")
}

/// Port of C `emit_push_pop_mem32` (src/jit.c:7468).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_push_pop_mem32(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_push_pop_mem32")
}

/// Port of C `emit_leave32` (src/jit.c:7495).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_leave32(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_leave32")
}

/// Port of C `emit_push_pop` (src/jit.c:7508).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_push_pop(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_push_pop")
}

/// Port of C `emit_movsxd` (src/jit.c:7718).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_movsxd(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_movsxd")
}

/// Port of C `emit_arith_mem_eager` (src/jit.c:7767).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_arith_mem_eager(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_arith_mem_eager")
}

/// Port of C `emit_arith_mem` (src/jit.c:7838).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_arith_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_arith_mem")
}

/// Port of C `emit_lea` (src/jit.c:7958).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_lea(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_lea")
}

/// Port of C `emit_cc_predicate_rflags` (src/jit.c:8070).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cc_predicate_rflags(b: *mut A64Buf, cc: u32) {
    todo!("port emit_cc_predicate_rflags")
}

/// Port of C `cc_after_subs` (src/jit.c:8096).
pub(super) fn cc_after_subs(cc: u32) -> i32 {
    todo!("port cc_after_subs")
}

/// Port of C `cc_after_ands` (src/jit.c:8102).
pub(super) fn cc_after_ands(cc: u32) -> i32 {
    todo!("port cc_after_ands")
}

/// Port of C `producer_record_kind` (src/jit.c:8116).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn producer_record_kind(p: *const X86Insn, size: *mut i32) -> u32 {
    todo!("port producer_record_kind")
}

/// C `static uint64_t g_cur_need` (src/jit.c:8137).
pub(super) static G_CUR_NEED: AtomicU64 = AtomicU64::new(0);

/// Port of C `cc_consumer_inline_ok` (src/jit.c:8140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cc_consumer_inline_ok(c: *const X86Insn) -> i32 {
    todo!("port cc_consumer_inline_ok")
}

/// Port of C `comis_fuse_producer` (src/jit.c:8175).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn comis_fuse_producer(insns: *const X86Insn, ci: i32) -> i32 {
    todo!("port comis_fuse_producer")
}

/// Port of C `ptest_fuse_producer` (src/jit.c:8214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ptest_fuse_producer(insns: *const X86Insn, ci: i32) -> i32 {
    todo!("port ptest_fuse_producer")
}

/// Port of C `value_cond_fuse_producer` (src/jit.c:8247).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn value_cond_fuse_producer(insns: *const X86Insn, ci: i32) -> i32 {
    todo!("port value_cond_fuse_producer")
}

/// Port of C `mem_plain_ok` (src/jit.c:8292).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mem_plain_ok(insn: *const X86Insn, op: *const X86Operand) -> i32 {
    todo!("port mem_plain_ok")
}

/// Port of C `mem_inline_ok` (src/jit.c:8310).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mem_inline_ok(insn: *const X86Insn, op: *const X86Operand) -> i32 {
    todo!("port mem_inline_ok")
}

/// Port of C `rmw_nzcv_ok` (src/jit.c:8322).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rmw_nzcv_ok(p: *const X86Insn, m: *const X86Operand) -> i32 {
    todo!("port rmw_nzcv_ok")
}

/// C `NZCV_GAP_MAX` (src/jit.c:8332).
pub(super) const NZCV_GAP_MAX: u64 = 8u64;

/// Port of C `nzcv_gap_max` (src/jit.c:8333).
pub(super) fn nzcv_gap_max() -> i32 {
    todo!("port nzcv_gap_max")
}

/// Port of C `nzcv_producer_candidate` (src/jit.c:8339).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_producer_candidate(p: *const X86Insn) -> i32 {
    todo!("port nzcv_producer_candidate")
}

/// Port of C `nzcv_gap_load` (src/jit.c:8363).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_gap_load(in_: *const X86Insn) -> i32 {
    todo!("port nzcv_gap_load")
}

/// Port of C `nzcv_jcc_gap_on` (src/jit.c:8388).
pub(super) fn nzcv_jcc_gap_on() -> i32 {
    todo!("port nzcv_jcc_gap_on")
}

/// Port of C `nzcv_gap_shape` (src/jit.c:8395).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_gap_shape(in_: *const X86Insn) -> i32 {
    todo!("port nzcv_gap_shape")
}

/// Port of C `nzcv_gap_ok` (src/jit.c:8414).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_gap_ok(insns: *const X86Insn, m: i32, k: i32) -> i32 {
    todo!("port nzcv_gap_ok")
}

/// Port of C `nzcv_regen_producer` (src/jit.c:8441).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_regen_producer(p: *const X86Insn) -> i32 {
    todo!("port nzcv_regen_producer")
}

/// Port of C `nzcv_window_has_load` (src/jit.c:8450).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_window_has_load(insns: *const X86Insn, k: i32, ci: i32) -> i32 {
    todo!("port nzcv_window_has_load")
}

/// Port of C `nzcv_fuse_producer` (src/jit.c:8456).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_fuse_producer(insns: *const X86Insn, ci: i32) -> i32 {
    todo!("port nzcv_fuse_producer")
}

/// C `static int16_t[256] g_nzcv_prod` (src/jit.c:8485).
pub(super) static G_NZCV_PROD: crate::util::RacyCell<[i16; 256]> =
    // SAFETY: all-zero bytes are a valid `[i16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static const X86Insn * g_nzcv_prod_of` (src/jit.c:8486).
pub(super) static G_NZCV_PROD_OF: core::sync::atomic::AtomicPtr<X86Insn> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `nzcv_prod_fill` (src/jit.c:8487).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_prod_fill(insns: *const X86Insn, n: i32) {
    todo!("port nzcv_prod_fill")
}

/// Port of C `nzcv_producer_of` (src/jit.c:8494).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_producer_of(insns: *const X86Insn, ci: i32) -> i32 {
    todo!("port nzcv_producer_of")
}

/// C `static int16_t[256] g_nzcv_regen` (src/jit.c:8508).
pub(super) static G_NZCV_REGEN: crate::util::RacyCell<[i16; 256]> =
    // SAFETY: all-zero bytes are a valid `[i16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_nzcv_regs_ok` (src/jit.c:8515).
pub(super) static G_NZCV_REGS_OK: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `nzcv_regs_fill` (src/jit.c:8516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_regs_fill(insns: *const X86Insn, n: i32) {
    todo!("port nzcv_regs_fill")
}

/// Port of C `nzcv_regen_scan` (src/jit.c:8540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_regen_scan(insns: *const X86Insn, n: i32) {
    todo!("port nzcv_regen_scan")
}

/// Port of C `a64_word_keeps_nzcv` (src/jit.c:8563).
pub(super) fn a64_word_keeps_nzcv(w: u32) -> i32 {
    todo!("port a64_word_keeps_nzcv")
}

/// Port of C `a64_words_keep_nzcv` (src/jit.c:8590).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn a64_words_keep_nzcv(lo: *const u32, hi: *const u32) -> i32 {
    todo!("port a64_words_keep_nzcv")
}

/// Port of C `nzcv_regen_from_regs` (src/jit.c:8617).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_regen_from_regs(p: *const X86Insn) -> i32 {
    todo!("port nzcv_regen_from_regs")
}

/// Port of C `nzcv_regen_emit` (src/jit.c:8624).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_regen_emit(b: *mut A64Buf, p: *const X86Insn, k: i32) {
    todo!("port nzcv_regen_emit")
}

/// Port of C `nzcv_regen_recipes` (src/jit.c:8652).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_regen_recipes(
    insns: *const X86Insn,
    k: i32,
    ci: i32,
    recipes: *mut JitFaultFlagRecipe,
    n_recipes: *mut i32,
) -> i32 {
    todo!("port nzcv_regen_recipes")
}

/// Port of C `nzcv_fuse_producer_core` (src/jit.c:8672).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_fuse_producer_core(insns: *const X86Insn, ci: i32) -> i32 {
    todo!("port nzcv_fuse_producer_core")
}

/// Port of C `cc_after_adds` (src/jit.c:8808).
pub(super) fn cc_after_adds(cc: u32) -> i32 {
    todo!("port cc_after_adds")
}

// TODO(port): initializer at src/jit.c:8815
/// C `static int g_cc_direct` (src/jit.c:8815).
pub(super) static G_CC_DIRECT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_cc_want_cbz` (src/jit.c:8816).
pub(super) static G_CC_WANT_CBZ: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:8817
/// C `static int g_cc_cbz_reg` (src/jit.c:8817).
pub(super) static G_CC_CBZ_REG: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:8817
/// C `static int g_cc_cbz_sf` (src/jit.c:8817).
pub(super) static G_CC_CBZ_SF: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:8817
/// C `static int g_cc_cbz_nz` (src/jit.c:8817).
pub(super) static G_CC_CBZ_NZ: AtomicI32 = AtomicI32::new(0);

/// Port of C `emit_cc_predicate` (src/jit.c:8819).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cc_predicate(b: *mut A64Buf, cc: u32) {
    todo!("port emit_cc_predicate")
}

/// Port of C `nzcv_dc_for` (src/jit.c:8823).
pub(super) fn nzcv_dc_for(kind: u32, cc: u32) -> i32 {
    todo!("port nzcv_dc_for")
}

/// Port of C `emit_cc_predicate_ex` (src/jit.c:8830).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cc_predicate_ex(b: *mut A64Buf, cc: u32, want_direct: i32) {
    todo!("port emit_cc_predicate_ex")
}

/// Port of C `emit_adc_sbb_narrow` (src/jit.c:9146).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_adc_sbb_narrow(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_adc_sbb_narrow")
}

/// Port of C `emit_adc_sbb` (src/jit.c:9184).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_adc_sbb(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_adc_sbb")
}

/// Port of C `narrow_logic_nzcv` (src/jit.c:9268).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn narrow_logic_nzcv(b: *mut A64Buf, op: u32, res: i32, bits: i32) {
    todo!("port narrow_logic_nzcv")
}

/// Port of C `emit_arith_narrow` (src/jit.c:9276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_arith_narrow(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_arith_narrow")
}

/// Port of C `emit_cbw_cwd` (src/jit.c:9406).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cbw_cwd(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_cbw_cwd")
}

/// C `static int g_div_prev_skipped` (src/jit.c:9441).
pub(super) static G_DIV_PREV_SKIPPED: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t g_oolslow_pre` (src/jit.c:9442).
pub(super) static G_OOLSLOW_PRE: AtomicU32 = AtomicU32::new(0);

/// Port of C `rdx_prep_skippable` (src/jit.c:9443).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rdx_prep_skippable(insns: *const X86Insn, i: i32, n: i32, need: u64) -> i32 {
    todo!("port rdx_prep_skippable")
}

/// Port of C `emit_div` (src/jit.c:9468).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_div(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_div")
}

/// Port of C `emit_not_neg` (src/jit.c:9595).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_not_neg(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_not_neg")
}

/// Port of C `emit_shift_count` (src/jit.c:9641).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_shift_count(
    b: *mut A64Buf,
    insn: *const X86Insn,
    sf: i32,
    dst: i32,
    const_cnt: *mut u32,
) -> i32 {
    todo!("port emit_shift_count")
}

/// Port of C `emit_rot` (src/jit.c:9664).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_rot(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_rot")
}

/// Port of C `emit_shift_cl` (src/jit.c:9750).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_shift_cl(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_shift_cl")
}

/// Port of C `emit_cmov` (src/jit.c:9820).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cmov(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_cmov")
}

/// Port of C `setcc_zx_partner` (src/jit.c:9870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn setcc_zx_partner(insn: *const X86Insn) -> i32 {
    todo!("port setcc_zx_partner")
}

/// Port of C `emit_setcc` (src/jit.c:9886).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_setcc(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_setcc")
}

/// Port of C `emit_bswap` (src/jit.c:9937).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_bswap(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_bswap")
}

// TODO(port): C macro XMM_BASE_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , xmm ) ) (src/jit.c:9956)

/// C `VX0` (src/jit.c).
pub(super) const VX0: i64 = 0;

/// C `VX1` (src/jit.c).
pub(super) const VX1: i64 = 1;

/// C `VX2` (src/jit.c).
pub(super) const VX2: i64 = 2;

/// C `VX3` (src/jit.c).
pub(super) const VX3: i64 = 3;

/// C `static uint16_t g_xmm_pinned` (src/jit.c:9959).
pub(super) static G_XMM_PINNED: AtomicU16 = AtomicU16::new(0);

/// Port of C `xmm_pinning_enabled` (src/jit.c:9960).
pub(super) fn xmm_pinning_enabled() -> i32 {
    todo!("port xmm_pinning_enabled")
}

/// Port of C `xmm_global_enabled` (src/jit.c:9966).
pub(super) fn xmm_global_enabled() -> i32 {
    todo!("port xmm_global_enabled")
}

/// Port of C `xmm_vreg` (src/jit.c:9972).
pub(super) fn xmm_vreg(xr: u32) -> i32 {
    todo!("port xmm_vreg")
}

/// Port of C `xmm_is_pinned` (src/jit.c:9973).
pub(super) fn xmm_is_pinned(xr: u32) -> i32 {
    todo!("port xmm_is_pinned")
}

/// Port of C `emit_xmm_pin_load_all` (src/jit.c:9975).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_xmm_pin_load_all(b: *mut A64Buf) {
    todo!("port emit_xmm_pin_load_all")
}

/// Port of C `emit_xmm_pin_spill_all` (src/jit.c:9982).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_xmm_pin_spill_all(b: *mut A64Buf) {
    todo!("port emit_xmm_pin_spill_all")
}

/// Port of C `emit_xmm_ld` (src/jit.c:9990).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_xmm_ld(b: *mut A64Buf, vd: i32, xr: u32) {
    todo!("port emit_xmm_ld")
}

/// Port of C `emit_xmm_st` (src/jit.c:9996).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_xmm_st(b: *mut A64Buf, vs: i32, xr: u32) {
    todo!("port emit_xmm_st")
}

/// Port of C `emit_xmm_ld_lo` (src/jit.c:10001).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_xmm_ld_lo(b: *mut A64Buf, size: i32, vd: i32, xr: u32) {
    todo!("port emit_xmm_ld_lo")
}

/// Port of C `emit_xmm_st_lo` (src/jit.c:10010).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_xmm_st_lo(b: *mut A64Buf, size: i32, vs: i32, xr: u32) {
    todo!("port emit_xmm_st_lo")
}

// TODO(port): initializer at src/jit.c:10021
/// C `static int g_sse_mem_ra` (src/jit.c:10021).
pub(super) static G_SSE_MEM_RA: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t g_sse_mem_disp` (src/jit.c:10022).
pub(super) static G_SSE_MEM_DISP: AtomicU32 = AtomicU32::new(0);

/// C `static int g_sse_mem_plain` (src/jit.c:10023).
pub(super) static G_SSE_MEM_PLAIN: AtomicI32 = AtomicI32::new(0);

/// C `static int g_sse_mem_plainacc` (src/jit.c:10024).
pub(super) static G_SSE_MEM_PLAINACC: AtomicI32 = AtomicI32::new(0);

/// Port of C `emit_sse_mem_addr` (src/jit.c:10025).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_mem_addr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    o: *const X86Operand,
    size: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    skip_out: *mut *mut u32,
) -> i32 {
    todo!("port emit_sse_mem_addr")
}

/// Port of C `emit_sse_mem_ld_gpr` (src/jit.c:10042).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_mem_ld_gpr(b: *mut A64Buf, size: i32, rd: i32) {
    todo!("port emit_sse_mem_ld_gpr")
}

/// Port of C `emit_sse_mem_ld` (src/jit.c:10047).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_mem_ld(b: *mut A64Buf, size: i32, vd: i32) {
    todo!("port emit_sse_mem_ld")
}

/// Port of C `emit_sse_mem_st` (src/jit.c:10051).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_mem_st(b: *mut A64Buf, size: i32, vs: i32) {
    todo!("port emit_sse_mem_st")
}

/// Port of C `emit_sse_mem_st_gpr` (src/jit.c:10055).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_mem_st_gpr(b: *mut A64Buf, size: i32, rv: i32) {
    todo!("port emit_sse_mem_st_gpr")
}

/// Port of C `emit_mem_load_any` (src/jit.c:10060).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mem_load_any(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    rd: i32,
) -> i32 {
    todo!("port emit_mem_load_any")
}

/// Port of C `emit_sse_src` (src/jit.c:10070).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_src(
    b: *mut A64Buf,
    insn: *const X86Insn,
    o: *const X86Operand,
    size: i32,
    vd: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_src")
}

/// Port of C `emit_sse_src_reg` (src/jit.c:10088).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_src_reg(
    b: *mut A64Buf,
    insn: *const X86Insn,
    o: *const X86Operand,
    size: i32,
    vtmp: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_src_reg")
}

/// Port of C `xmm_dst_reg` (src/jit.c:10099).
pub(super) fn xmm_dst_reg(xr: u32, vtmp: i32) -> i32 {
    todo!("port xmm_dst_reg")
}

/// Port of C `sse_enabled` (src/jit.c:10104).
pub(super) fn sse_enabled() -> i32 {
    todo!("port sse_enabled")
}

/// Port of C `emit_sse_mov128` (src/jit.c:10111).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_mov128(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_mov128")
}

/// Port of C `emit_sse_movlh` (src/jit.c:10150).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_movlh(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_movlh")
}

/// Port of C `emit_sse_movs` (src/jit.c:10181).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_movs(
    b: *mut A64Buf,
    insn: *const X86Insn,
    size: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_movs")
}

/// Port of C `emit_nan_cold_scalar` (src/jit.c:10219).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_nan_cold_scalar(b: *mut A64Buf, dbl: i32, vr: i32, va: i32, vb: i32) {
    todo!("port emit_nan_cold_scalar")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:10243:8)` (jit.c:10243).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GScpendT {
    pub valid: i32,
    pub idx: i32,
    pub dbl: i32,
    pub vr: i32,
    pub va: i32,
    pub vb: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GScpendT, valid) == 0);
    assert!(core::mem::offset_of!(GScpendT, idx) == 4);
    assert!(core::mem::offset_of!(GScpendT, dbl) == 8);
    assert!(core::mem::offset_of!(GScpendT, vr) == 12);
    assert!(core::mem::offset_of!(GScpendT, va) == 16);
    assert!(core::mem::offset_of!(GScpendT, vb) == 20);
    assert!(core::mem::size_of::<GScpendT>() == 24);
    assert!(core::mem::align_of::<GScpendT>() == 4);
};

impl Default for GScpendT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:10243:8) g_scpend` (src/jit.c:10243).
pub(super) static G_SCPEND: crate::util::RacyCell<GScpendT> =
    // SAFETY: all-zero bytes are a valid `GScpendT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_scalar_merge_next` (src/jit.c:10244).
pub(super) static G_SCALAR_MERGE_NEXT: AtomicI32 = AtomicI32::new(0);

/// Port of C `scalar_cvt_follows` (src/jit.c:10245).
pub(super) fn scalar_cvt_follows(xreg: u32, dbl: i32) -> i32 {
    todo!("port scalar_cvt_follows")
}

/// Port of C `emit_nan_fix_scalar2` (src/jit.c:10258).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_nan_fix_scalar2(b: *mut A64Buf, dbl: i32, vr: i32, va: i32, vb: i32) {
    todo!("port emit_nan_fix_scalar2")
}

/// Port of C `scalar_pend_flush` (src/jit.c:10282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn scalar_pend_flush(b: *mut A64Buf) {
    todo!("port scalar_pend_flush")
}

/// C `static int g_pk_consts_needed` (src/jit.c:10289).
pub(super) static G_PK_CONSTS_NEEDED: AtomicI32 = AtomicI32::new(0);

/// Port of C `emit_pk_consts_load` (src/jit.c:10290).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_pk_consts_load(b: *mut A64Buf) {
    todo!("port emit_pk_consts_load")
}

/// Port of C `emit_nan_cold_packed` (src/jit.c:10299).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_nan_cold_packed(b: *mut A64Buf, dbl: i32, vr: i32, va: i32, vb: i32, t1: i32) {
    todo!("port emit_nan_cold_packed")
}

/// Port of C `emit_nan_fix_packed2` (src/jit.c:10336).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_nan_fix_packed2(b: *mut A64Buf, dbl: i32, vr: i32, va: i32, vb: i32, t1: i32, t2: i32) {
    todo!("port emit_nan_fix_packed2")
}

/// Port of C `emit_nan_ool_arms` (src/jit.c:10356).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_nan_ool_arms(b: *mut A64Buf, blk: *mut JitBlock, entry: *const u32) {
    todo!("port emit_nan_ool_arms")
}

/// C `FPB_MAX` (src/jit.c:10389).
pub(super) const FPB_MAX: u64 = 32u64;

/// C `FpBatch` (jit.c:10390).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FpBatch {
    pub first: i32,
    pub last: i32,
    pub ckpt: u16,
    pub ckpt_emit: u16,
    pub written: u16,
    pub dirty_open: u16,
    pub full: u16,
    pub s0: u16,
    pub d0: u16,
    pub dblonly: u16,
    pub gain: i32,
    pub site: *mut u32,
    pub back: *mut u32,
    pub l0: [i8; 16],
    pub l0_dbl: [u8; 16],
    pub fcmp_vreg: i8,
    pub end: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(FpBatch, first) == 0);
    assert!(core::mem::offset_of!(FpBatch, last) == 4);
    assert!(core::mem::offset_of!(FpBatch, ckpt) == 8);
    assert!(core::mem::offset_of!(FpBatch, ckpt_emit) == 10);
    assert!(core::mem::offset_of!(FpBatch, written) == 12);
    assert!(core::mem::offset_of!(FpBatch, dirty_open) == 14);
    assert!(core::mem::offset_of!(FpBatch, full) == 16);
    assert!(core::mem::offset_of!(FpBatch, s0) == 18);
    assert!(core::mem::offset_of!(FpBatch, d0) == 20);
    assert!(core::mem::offset_of!(FpBatch, dblonly) == 22);
    assert!(core::mem::offset_of!(FpBatch, gain) == 24);
    assert!(core::mem::offset_of!(FpBatch, site) == 32);
    assert!(core::mem::offset_of!(FpBatch, back) == 40);
    assert!(core::mem::offset_of!(FpBatch, l0) == 48);
    assert!(core::mem::offset_of!(FpBatch, l0_dbl) == 64);
    assert!(core::mem::offset_of!(FpBatch, fcmp_vreg) == 80);
    assert!(core::mem::offset_of!(FpBatch, end) == 84);
    assert!(core::mem::size_of::<FpBatch>() == 88);
    assert!(core::mem::align_of::<FpBatch>() == 8);
};

impl Default for FpBatch {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static FpBatch[32] g_fpb` (src/jit.c:10402).
pub(super) static G_FPB: crate::util::RacyCell<[FpBatch; 32]> =
    // SAFETY: all-zero bytes are a valid `[FpBatch; 32]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_fpb` (src/jit.c:10403).
pub(super) static G_N_FPB: AtomicI32 = AtomicI32::new(0);

/// C `FPB_SITES_MAX` (src/jit.c:10405).
pub(super) const FPB_SITES_MAX: u64 = 128u64;

/// C `FpbSite` (jit.c:10406).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FpbSite {
    pub batch: i32,
    pub end: i32,
    pub site: *mut u32,
    pub back: *mut u32,
    pub l0: [i8; 16],
    pub l0_dbl: [u8; 16],
    pub fcmp_a: i8,
    pub fcmp_b: i8,
    pub fcmp_dbl: u8,
    pub keep_jt: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(FpbSite, batch) == 0);
    assert!(core::mem::offset_of!(FpbSite, end) == 4);
    assert!(core::mem::offset_of!(FpbSite, site) == 8);
    assert!(core::mem::offset_of!(FpbSite, back) == 16);
    assert!(core::mem::offset_of!(FpbSite, l0) == 24);
    assert!(core::mem::offset_of!(FpbSite, l0_dbl) == 40);
    assert!(core::mem::offset_of!(FpbSite, fcmp_a) == 56);
    assert!(core::mem::offset_of!(FpbSite, fcmp_b) == 57);
    assert!(core::mem::offset_of!(FpbSite, fcmp_dbl) == 58);
    assert!(core::mem::offset_of!(FpbSite, keep_jt) == 59);
    assert!(core::mem::size_of::<FpbSite>() == 64);
    assert!(core::mem::align_of::<FpbSite>() == 8);
};

impl Default for FpbSite {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static FpbSite[128] g_fpb_sites` (src/jit.c:10412).
pub(super) static G_FPB_SITES: crate::util::RacyCell<[FpbSite; 128]> =
    // SAFETY: all-zero bytes are a valid `[FpbSite; 128]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_fpb_sites` (src/jit.c:10413).
pub(super) static G_N_FPB_SITES: AtomicI32 = AtomicI32::new(0);

/// C `static uint8_t[256] g_fpb_member` (src/jit.c:10414).
pub(super) static G_FPB_MEMBER: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_det` (src/jit.c:10415).
pub(super) static G_FPB_DET: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t[256] g_fpb_sidechk` (src/jit.c:10416).
pub(super) static G_FPB_SIDECHK: crate::util::RacyCell<[u16; 256]> =
    // SAFETY: all-zero bytes are a valid `[u16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t[256] g_fpb_mrd` (src/jit.c:10417).
pub(super) static G_FPB_MRD: crate::util::RacyCell<[u16; 256]> =
    // SAFETY: all-zero bytes are a valid `[u16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t[256] g_fpb_mwr` (src/jit.c:10417).
pub(super) static G_FPB_MWR: crate::util::RacyCell<[u16; 256]> =
    // SAFETY: all-zero bytes are a valid `[u16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `mov_sink_gap_ok` (src/jit.c:10419).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mov_sink_gap_ok(in_: *const X86Insn, dreg: u32, sreg: u32) -> i32 {
    todo!("port mov_sink_gap_ok")
}

/// Port of C `mov_sink_scan` (src/jit.c:10456).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mov_sink_scan(insns: *const X86Insn, n: i32, fl_need: *const u64) {
    todo!("port mov_sink_scan")
}

/// C `static uint8_t[256] g_fpb_mmem` (src/jit.c:10484).
pub(super) static G_FPB_MMEM: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_marith` (src/jit.c:10484).
pub(super) static G_FPB_MARITH: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/jit.c:10485
/// C `static int g_fpb_open` (src/jit.c:10485).
pub(super) static G_FPB_OPEN: AtomicI32 = AtomicI32::new(0);

/// C `static const int8_t * g_fpb_of` (src/jit.c:10486).
pub(super) static G_FPB_OF: core::sync::atomic::AtomicPtr<i8> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `mem_may_alias` (src/jit.c:10488).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mem_may_alias(
    ia: *const X86Insn,
    a: *const X86Operand,
    ib: *const X86Insn,
    b: *const X86Operand,
) -> i32 {
    todo!("port mem_may_alias")
}

/// C `RK_END` (src/jit.c).
pub(super) const RK_END: i64 = 0;

/// C `RK_DET` (src/jit.c).
pub(super) const RK_DET: i64 = 1;

/// C `RK_STORE` (src/jit.c).
pub(super) const RK_STORE: i64 = 2;

/// C `RK_LOAD` (src/jit.c).
pub(super) const RK_LOAD: i64 = 3;

/// C `RK_MOVE` (src/jit.c).
pub(super) const RK_MOVE: i64 = 4;

/// C `RK_LMOVE` (src/jit.c).
pub(super) const RK_LMOVE: i64 = 5;

/// C `RK_UNPCKH` (src/jit.c).
pub(super) const RK_UNPCKH: i64 = 6;

/// C `RK_UNPCKL` (src/jit.c).
pub(super) const RK_UNPCKL: i64 = 7;

/// Port of C `fpb_region_class` (src/jit.c:10500).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb_region_class(in_: *const X86Insn) -> i32 {
    todo!("port fpb_region_class")
}

/// C `static int g_fpb_fast` (src/jit.c:10528).
pub(super) static G_FPB_FAST: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:10529
/// C `static int g_fpb_disabled` (src/jit.c:10529).
pub(super) static G_FPB_DISABLED: AtomicI32 = AtomicI32::new(0);

/// C `static struct JitOslowMap[256] g_fpbmap` (src/jit.c:10530).
pub(super) static G_FPBMAP: crate::util::RacyCell<[/* struct JitOslowMap */ [u8; 0]; 256]> =
    // SAFETY: all-zero bytes are a valid `[/* struct JitOslowMap */ [u8; 0]; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_fpbmap` (src/jit.c:10531).
pub(super) static G_N_FPBMAP: AtomicI32 = AtomicI32::new(0);

// TODO(port): C macro FPCKPT_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , fp_ckpt ) ) (src/jit.c:10532)

/// C `static int g_fpb_v1_active` (src/jit.c:10536).
pub(super) static G_FPB_V1_ACTIVE: AtomicI32 = AtomicI32::new(0);

/// Port of C `fpb_class` (src/jit.c:10537).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb_class(
    in_: *const X86Insn,
    packed: *mut i32,
    dbl: *mut i32,
    from_mem: *mut i32,
    sqrt_like: *mut i32,
) -> i32 {
    todo!("port fpb_class")
}

/// Port of C `fpb_scan_v1` (src/jit.c:10579).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb_scan_v1(insns: *const X86Insn, n: i32, bat: *mut i8) {
    todo!("port fpb_scan_v1")
}

/// C `K2_END` (src/jit.c).
pub(super) const K2_END: i64 = 0;

/// C `K2_ARITH` (src/jit.c).
pub(super) const K2_ARITH: i64 = 1;

/// C `K2_MOVE` (src/jit.c).
pub(super) const K2_MOVE: i64 = 2;

/// C `K2_LMOVE` (src/jit.c).
pub(super) const K2_LMOVE: i64 = 3;

/// C `K2_STORE` (src/jit.c).
pub(super) const K2_STORE: i64 = 4;

/// C `K2_ZERO` (src/jit.c).
pub(super) const K2_ZERO: i64 = 5;

/// C `K2_UNPCKH` (src/jit.c).
pub(super) const K2_UNPCKH: i64 = 6;

/// C `K2_UNPCKL` (src/jit.c).
pub(super) const K2_UNPCKL: i64 = 7;

/// C `K2_DUP` (src/jit.c).
pub(super) const K2_DUP: i64 = 8;

/// C `K2_DET` (src/jit.c).
pub(super) const K2_DET: i64 = 9;

/// C `K2_SHUF` (src/jit.c).
pub(super) const K2_SHUF: i64 = 10;

/// Port of C `fpb2_kind` (src/jit.c:10787).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb2_kind(
    in_: *const X86Insn,
    packed: *mut i32,
    dbl: *mut i32,
    from_mem: *mut i32,
    sq: *mut i32,
    lane_only: *mut i32,
) -> i32 {
    todo!("port fpb2_kind")
}

/// Port of C `fpb2_usedef` (src/jit.c:10837).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb2_usedef(in_: *const X86Insn, use_: *mut u16, kill: *mut u16) {
    todo!("port fpb2_usedef")
}

/// Port of C `fpb2_gpr_after_ok` (src/jit.c:10874).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb2_gpr_after_ok(in_: *const X86Insn, gprs: u16) -> i32 {
    todo!("port fpb2_gpr_after_ok")
}

/// C `static uint16_t[256] g_fpb_live` (src/jit.c:10887).
pub(super) static G_FPB_LIVE: crate::util::RacyCell<[u16; 256]> =
    // SAFETY: all-zero bytes are a valid `[u16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t[256] g_fpb_stchk` (src/jit.c:10888).
pub(super) static G_FPB_STCHK: crate::util::RacyCell<[u16; 256]> =
    // SAFETY: all-zero bytes are a valid `[u16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_stlane` (src/jit.c:10889).
pub(super) static G_FPB_STLANE: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_stdbl` (src/jit.c:10889).
pub(super) static G_FPB_STDBL: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_undo` (src/jit.c:10890).
pub(super) static G_FPB_UNDO: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_undo_size` (src/jit.c:10890).
pub(super) static G_FPB_UNDO_SIZE: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_undo_done` (src/jit.c:10890).
pub(super) static G_FPB_UNDO_DONE: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_mstore` (src/jit.c:10891).
pub(super) static G_FPB_MSTORE: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_undo_ld` (src/jit.c:10892).
pub(super) static G_FPB_UNDO_LD: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_undo_ldsz` (src/jit.c:10892).
pub(super) static G_FPB_UNDO_LDSZ: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int16_t[256] g_fpb_undo_ldst` (src/jit.c:10893).
pub(super) static G_FPB_UNDO_LDST: crate::util::RacyCell<[i16; 256]> =
    // SAFETY: all-zero bytes are a valid `[i16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int16_t[256] g_fpb_undo_from` (src/jit.c:10893).
pub(super) static G_FPB_UNDO_FROM: crate::util::RacyCell<[i16; 256]> =
    // SAFETY: all-zero bytes are a valid `[i16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `fpb_undo_clear` (src/jit.c:10894).
pub(super) fn fpb_undo_clear(i: i32) {
    todo!("port fpb_undo_clear")
}

/// Port of C `mem_same` (src/jit.c:10899).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mem_same(a: *const X86Operand, b: *const X86Operand) -> i32 {
    todo!("port mem_same")
}

/// C `static uint16_t g_fpb_exit_mask` (src/jit.c:10904).
pub(super) static G_FPB_EXIT_MASK: AtomicU16 = AtomicU16::new(0);

// TODO(port): initializer at src/jit.c:10905
/// C `static int g_fpb_exit_batch` (src/jit.c:10905).
pub(super) static G_FPB_EXIT_BATCH: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:10905
/// C `static int g_fpb_exit_end` (src/jit.c:10905).
pub(super) static G_FPB_EXIT_END: AtomicI32 = AtomicI32::new(0);

/// Port of C `fpb2_membits` (src/jit.c:10906).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb2_membits(m: *const X86Operand) -> u16 {
    todo!("port fpb2_membits")
}

/// C `static int g_l0_fixed` (src/jit.c:10913).
pub(super) static G_L0_FIXED: AtomicI32 = AtomicI32::new(0);

/// Port of C `lane_reserve` (src/jit.c:10914).
pub(super) fn lane_reserve() -> i32 {
    todo!("port lane_reserve")
}

/// Port of C `fpb_undo_lane` (src/jit.c:10926).
pub(super) fn fpb_undo_lane(slot: i32) -> i32 {
    todo!("port fpb_undo_lane")
}

/// Port of C `fpb2_undo_ok` (src/jit.c:10936).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb2_undo_ok(in_: *const X86Insn, m: *const X86Operand, size: i32) -> i32 {
    todo!("port fpb2_undo_ok")
}

/// Port of C `fpb_scan_v2` (src/jit.c:10948).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fpb_scan_v2(insns: *const X86Insn, n: i32, bat: *mut i8) {
    todo!("port fpb_scan_v2")
}
