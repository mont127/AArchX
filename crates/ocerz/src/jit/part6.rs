//! Lines 29146-33092 of the C file `src/jit.c`, part 6 of 6 of [`super`].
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

use crate::cpu::Cpu;
use crate::decode::X86Operand;
use crate::vm::Vm;

/// Port of C `ocerz_jit_pc_in_arena` (src/jit.c:29146).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_pc_in_arena(vm: *const Vm, host_pc: *const c_void) -> i32 {
    todo!("port ocerz_jit_pc_in_arena")
}

/// Port of C `fault_block` (src/jit.c:29155).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fault_block(jit: *const Jit, pc: *const u32) -> *const JitBlock {
    todo!("port fault_block")
}

/// Port of C `lazy_rsp_behind` (src/jit.c:29219).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lazy_rsp_behind(b: *const JitBlock, host_pc: *const c_void) -> i64 {
    todo!("port lazy_rsp_behind")
}

/// Port of C `guest_rsp_from_host` (src/jit.c:29242).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_rsp_from_host(b: *const JitBlock, value: u64) -> u64 {
    todo!("port guest_rsp_from_host")
}

/// Port of C `ocerz_jit_guest_gprs_at` (src/jit.c:29249).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_guest_gprs_at(
    vm: *const Vm,
    host_pc: *const c_void,
    host_x: *const u64,
    cpu: *const Cpu,
    out: [u64; 16],
) -> i32 {
    todo!("port ocerz_jit_guest_gprs_at")
}

/// Port of C `ocerz_jit_fault_recover_regs` (src/jit.c:29272).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_fault_recover_regs(vm: *const Vm, host_pc: *const c_void, host_x: *const u64, cpu: *mut Cpu) {
    todo!("port ocerz_jit_fault_recover_regs")
}

/// Port of C `ocerz_jit_fault_recover_xmm` (src/jit.c:29310).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_fault_recover_xmm(vm: *const Vm, host_pc: *const c_void, host_v: *const c_void, cpu: *mut Cpu) {
    todo!("port ocerz_jit_fault_recover_xmm")
}

/// Port of C `fault_insn_index` (src/jit.c:29337).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fault_insn_index(b: *const JitBlock, pc: *const u32) -> i32 {
    todo!("port fault_insn_index")
}

/// Port of C `fault_recipe_rhs` (src/jit.c:29361).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fault_recipe_rhs(cpu: *const Cpu, op: *const X86Operand, size: i32, out: *mut u64) -> i32 {
    todo!("port fault_recipe_rhs")
}

/// Port of C `ocerz_jit_fault_recover_flags` (src/jit.c:29377).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_fault_recover_flags(vm: *const Vm, host_pc: *const c_void, cpu: *mut Cpu) {
    todo!("port ocerz_jit_fault_recover_flags")
}

/// Port of C `retire_fault_blocks` (src/jit.c:29483).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn retire_fault_blocks(
    vm: *mut Vm,
    jit: *mut Jit,
    fb: *const JitBlock,
    block_rip: u64,
    fault_rip: u64,
    mode32: i32,
) {
    todo!("port retire_fault_blocks")
}

/// Port of C `retire_stale_copy` (src/jit.c:29502).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn retire_stale_copy(vm: *mut Vm, jit: *mut Jit, b: *const JitBlock) {
    todo!("port retire_stale_copy")
}

/// Port of C `ocerz_jit_note_commpage_fault` (src/jit.c:29512).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_note_commpage_fault(vm: *mut Vm, host_pc: *const c_void, fault_rip: u64) -> i32 {
    todo!("port ocerz_jit_note_commpage_fault")
}

/// Port of C `ocerz_jit_note_lowspec_fault` (src/jit.c:29543).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_note_lowspec_fault(
    vm: *mut Vm,
    host_pc: *const c_void,
    fault_rip: u64,
    host_addr: u64,
    kept: i32,
) -> i32 {
    todo!("port ocerz_jit_note_lowspec_fault")
}

/// Port of C `ocerz_jit_note_align_fault` (src/jit.c:29571).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_note_align_fault(vm: *mut Vm, host_pc: *const c_void, fault_rip: u64) -> i32 {
    todo!("port ocerz_jit_note_align_fault")
}

/// C `AL_ARMS_MAX` (src/jit.c:29612).
pub(super) const AL_ARMS_MAX: u64 = 16384u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:29613:8)` (jit.c:29613).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GAlArmsT {
    pub lo: *const u32,
    pub hi: *const u32,
    pub site: *const u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GAlArmsT, lo) == 0);
    assert!(core::mem::offset_of!(GAlArmsT, hi) == 8);
    assert!(core::mem::offset_of!(GAlArmsT, site) == 16);
    assert!(core::mem::size_of::<GAlArmsT>() == 24);
    assert!(core::mem::align_of::<GAlArmsT>() == 8);
};

impl Default for GAlArmsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:29613:8)[16384] g_al_arms` (src/jit.c:29613).
pub(super) static G_AL_ARMS: crate::util::RacyCell<[GAlArmsT; 16384]> =
    // SAFETY: all-zero bytes are a valid `[GAlArmsT; 16384]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned int g_al_arms_n` (src/jit.c:29614).
pub(super) static G_AL_ARMS_N: AtomicU32 = AtomicU32::new(0);

/// Port of C `ocerz_jit_arm_site` (src/jit.c:29616).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_arm_site(vm: *const Vm, host_pc: *const c_void) -> *const c_void {
    todo!("port ocerz_jit_arm_site")
}

/// Port of C `ocerz_jit_hotpatch_align` (src/jit.c:29629).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_hotpatch_align(vm: *mut Vm, host_pc: *const c_void) -> i32 {
    todo!("port ocerz_jit_hotpatch_align")
}

/// Port of C `ocerz_jit_fault_pair` (src/jit.c:29771).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_fault_pair(host_pc: *const c_void) -> i32 {
    todo!("port ocerz_jit_fault_pair")
}

/// Port of C `ocerz_jit_fault_rip` (src/jit.c:29777).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_fault_rip(vm: *const Vm, host_pc: *const c_void, out_rip: *mut u64) -> i32 {
    todo!("port ocerz_jit_fault_rip")
}

/// Port of C `ocerz_jit_fault_info` (src/jit.c:29791).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_fault_info(vm: *const Vm, host_pc: *const c_void, out: *mut JitFaultInfo) -> i32 {
    todo!("port ocerz_jit_fault_info")
}

/// Port of C `ocerz_jit_prof_op` (src/jit.c:29814).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_prof_op(vm: *const Vm, host_pc: *const c_void, op: *mut u32, word: *mut u32, mem: *mut u32) -> i32 {
    todo!("port ocerz_jit_prof_op")
}

/// Port of C `ocerz_jit_code_range` (src/jit.c:29839).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_code_range(vm: *mut Vm, lo: *mut *const u32, hi: *mut *const u32) -> i32 {
    todo!("port ocerz_jit_code_range")
}

/// Port of C `ocerz_jit_owner_pid` (src/jit.c:29847).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_owner_pid(vm: *mut Vm) -> i32 {
    todo!("port ocerz_jit_owner_pid")
}

/// Port of C `ocerz_jit_forget` (src/jit.c:29852).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_forget(vm: *mut Vm) {
    todo!("port ocerz_jit_forget")
}

/// Port of C `ocerz_jit_create` (src/jit.c:29864).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_create(vm: *mut Vm) -> *mut Jit {
    todo!("port ocerz_jit_create")
}

/// C `static OcerzJit * g_ps_atexit_jit` (src/jit.c:29923).
pub(super) static G_PS_ATEXIT_JIT: core::sync::atomic::AtomicPtr<Jit> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ps_report_atexit` (src/jit.c:29924).
pub(super) fn ps_report_atexit() {
    todo!("port ps_report_atexit")
}

/// Port of C `block_destroy` (src/jit.c:29930).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn block_destroy(b: *mut JitBlock) {
    todo!("port block_destroy")
}

/// Port of C `block_list_destroy` (src/jit.c:29954).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn block_list_destroy(b: *mut JitBlock) {
    todo!("port block_list_destroy")
}

/// Port of C `retired_list_destroy` (src/jit.c:29963).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn retired_list_destroy(b: *mut JitBlock) {
    todo!("port retired_list_destroy")
}

/// Port of C `code_index_destroy` (src/jit.c:29972).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn code_index_destroy(index: *mut JitCodeIndex) {
    todo!("port code_index_destroy")
}

/// Port of C `pending_clear` (src/jit.c:29981).
pub(super) fn pending_clear() {
    todo!("port pending_clear")
}

/// Port of C `ocerz_jit_destroy` (src/jit.c:29994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_destroy(jit: *mut Jit) {
    todo!("port ocerz_jit_destroy")
}

/// Port of C `ocerz_jit_blocks` (src/jit.c:30011).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_blocks(jit: *const Jit) -> u64 {
    todo!("port ocerz_jit_blocks")
}

/// C `static uint64_t g_flip_n_retire` (src/jit.c:30016).
pub(super) static G_FLIP_N_RETIRE: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_jit_prof_stats` (src/jit.c:30017).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_prof_stats(vm: *const Vm, translated: *mut u64, live: *mut u64, retires: *mut u64, flips: *mut u64) {
    todo!("port ocerz_jit_prof_stats")
}

thread_local! {
    /// C `__thread sigjmp_buf * ocerz_jit_decode_recover`.
    pub static JIT_DECODE_RECOVER: core::cell::Cell<*mut crate::recover::RecoverBuf> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

thread_local! {
    /// C `__thread int ocerz_jit_wx_open`.
    pub static JIT_WX_OPEN: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// Port of C `stopcheck` (src/jit.c:30031).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stopcheck(b: *const JitBlock, site: *const u32, insn: u32, what: *const c_char) {
    todo!("port stopcheck")
}

/// Port of C `force_stop_sites_writable` (src/jit.c:30053).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn force_stop_sites_writable(jit: *mut Jit) -> i32 {
    todo!("port force_stop_sites_writable")
}

/// C `uint64_t ocerz_jit_retire_count`.
pub static JIT_RETIRE_COUNT: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_leaf_near_lo`.
pub static LEAF_NEAR_LO: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_leaf_near_hi`.
pub static LEAF_NEAR_HI: AtomicU64 = AtomicU64::new(0);

/// Port of C `invalidate_all_locked` (src/jit.c:30090).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn invalidate_all_locked(jit: *mut Jit) {
    todo!("port invalidate_all_locked")
}

/// Port of C `ocerz_jit_invalidate_all` (src/jit.c:30147).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_invalidate_all(vm: *mut Vm) {
    todo!("port ocerz_jit_invalidate_all")
}

/// Port of C `ranges_overlap` (src/jit.c:30161).
pub(super) fn ranges_overlap(a: u64, alen: u64, b: u64, blen: u64) -> i32 {
    todo!("port ranges_overlap")
}

/// Port of C `invmap_check_reject` (src/jit.c:30169).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn invmap_check_reject(jit: *const Jit, addr: u64, len: u64) {
    todo!("port invmap_check_reject")
}

/// C `CHURN_SLOTS` (src/jit.c:30184).
pub(super) const CHURN_SLOTS: u64 = 4096u64;

/// C `CHURN_LIMIT` (src/jit.c:30185).
pub(super) const CHURN_LIMIT: u64 = 3u64;

/// C `CHURN_QUIET_NS` (src/jit.c:30186).
pub(super) const CHURN_QUIET_NS: u64 = 1500000000u64;

/// C `CHURN_REFUSE_MAX` (src/jit.c:30187).
pub(super) const CHURN_REFUSE_MAX: u64 = 4096u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:30188:8)` (jit.c:30188).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GChurnT {
    pub page: u64,
    pub hits: u32,
    pub last_ns: u64,
    pub refused: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GChurnT, page) == 0);
    assert!(core::mem::offset_of!(GChurnT, hits) == 8);
    assert!(core::mem::offset_of!(GChurnT, last_ns) == 16);
    assert!(core::mem::offset_of!(GChurnT, refused) == 24);
    assert!(core::mem::size_of::<GChurnT>() == 32);
    assert!(core::mem::align_of::<GChurnT>() == 8);
};

impl Default for GChurnT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:30188:8)[4096] g_churn` (src/jit.c:30188).
pub(super) static G_CHURN: crate::util::RacyCell<[GChurnT; 4096]> =
    // SAFETY: all-zero bytes are a valid `[GChurnT; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `churn_note_refusal` (src/jit.c:30190).
pub(super) fn churn_note_refusal(rip: u64) {
    todo!("port churn_note_refusal")
}

thread_local! {
    /// C `static __thread uint64_t g_inv_caller` (src/jit.c:30216).
    pub(super) static G_INV_CALLER: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:30217:8)` (jit.c:30217).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GInvsrcT {
    pub caller: u64,
    pub page: u64,
    pub bumps: u64,
    pub retires: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GInvsrcT, caller) == 0);
    assert!(core::mem::offset_of!(GInvsrcT, page) == 8);
    assert!(core::mem::offset_of!(GInvsrcT, bumps) == 16);
    assert!(core::mem::offset_of!(GInvsrcT, retires) == 24);
    assert!(core::mem::size_of::<GInvsrcT>() == 32);
    assert!(core::mem::align_of::<GInvsrcT>() == 8);
};

impl Default for GInvsrcT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:30217:8)[256] g_invsrc` (src/jit.c:30217).
pub(super) static G_INVSRC: crate::util::RacyCell<[GInvsrcT; 256]> =
    // SAFETY: all-zero bytes are a valid `[GInvsrcT; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `invsrc_note` (src/jit.c:30219).
pub(super) fn invsrc_note(page: u64, is_retire: i32) {
    todo!("port invsrc_note")
}

/// Port of C `churn_bump` (src/jit.c:30265).
pub(super) fn churn_bump(rip: u64) {
    todo!("port churn_bump")
}

/// Port of C `churn_blacklisted` (src/jit.c:30288).
pub(super) fn churn_blacklisted(rip: u64) -> i32 {
    todo!("port churn_blacklisted")
}

/// Port of C `branch_word_target` (src/jit.c:30322).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn branch_word_target(site: *mut u32, w: u32) -> *mut u32 {
    todo!("port branch_word_target")
}

/// Port of C `chain_target` (src/jit.c:30356).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn chain_target(jit: *const Jit, site: *mut u32, w: u32) -> *mut u32 {
    todo!("port chain_target")
}

/// C `HitRanges` (jit.c:30378).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HitRanges {
    pub v: *mut CodeRange,
    pub n: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(HitRanges, v) == 0);
    assert!(core::mem::offset_of!(HitRanges, n) == 8);
    assert!(core::mem::size_of::<HitRanges>() == 16);
    assert!(core::mem::align_of::<HitRanges>() == 8);
};

impl Default for HitRanges {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `code_range_cmp` (src/jit.c:30380).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn code_range_cmp(pa: *const c_void, pb: *const c_void) -> i32 {
    todo!("port code_range_cmp")
}

/// Port of C `hit_ranges_build` (src/jit.c:30386).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn hit_ranges_build(hr: *mut HitRanges, hits: *const *mut JitBlock, n_hits: usize) -> i32 {
    todo!("port hit_ranges_build")
}

/// Port of C `ptr_in_ranges` (src/jit.c:30398).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ptr_in_ranges(hr: *const HitRanges, p: *const u32) -> i32 {
    todo!("port ptr_in_ranges")
}

/// Port of C `live_index_of` (src/jit.c:30421).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn live_index_of(jit: *const Jit, blk: *const JitBlock) -> usize {
    todo!("port live_index_of")
}

/// Port of C `retire_unlink_hits` (src/jit.c:30433).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn retire_unlink_hits(jit: *mut Jit, hits: *mut *mut JitBlock, n_hits: usize) {
    todo!("port retire_unlink_hits")
}

/// C `static unsigned int g_retire_sweep` (src/jit.c:30454).
pub(super) static G_RETIRE_SWEEP: AtomicU32 = AtomicU32::new(0);

/// Port of C `ras_entry_in_hits` (src/jit.c:30455).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ras_entry_in_hits(entry: *const c_void, arg: *mut c_void) -> i32 {
    todo!("port ras_entry_in_hits")
}

/// Port of C `psc_mix_on` (src/jit.c:30465).
pub(super) fn psc_mix_on() -> i32 {
    todo!("port psc_mix_on")
}

/// Port of C `psc_cols` (src/jit.c:30472).
pub(super) fn psc_cols(key: u64) -> u32 {
    todo!("port psc_cols")
}

/// Port of C `psc_retire_cols` (src/jit.c:30479).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn psc_retire_cols(vm: *mut Vm, cols: u32) {
    todo!("port psc_retire_cols")
}

/// Port of C `retire_hit_blocks_locked` (src/jit.c:30494).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn retire_hit_blocks_locked(
    vm: *mut Vm,
    jit: *mut Jit,
    hits: *mut *mut JitBlock,
    n_hits: usize,
    set: *const HitRanges,
) {
    todo!("port retire_hit_blocks_locked")
}

// TODO(port): C macro UNCHAIN_EDGE = ( sblk , i ) do { uint32_t * at = ( sblk ) -> edges [ i ] . patch_b ; uint32_t fallback = ( sblk ) -> edges [ i ] . fallback_insn ; if ( at && fallback && * at != fallback && ptr_in_ranges ( set , chain_target ( jit , at , * at ) ) ) { __atomic_store_n ( at , fallback , __ATOMIC_RELEASE ) ; sys_icache_invalidate ( at , 4 ) ; } uint32_t * cs = ( sblk ) -> edges [ i ] . cond_site ; if ( cs && ( sblk ) -> edges [ i ] . cond_orig && * cs != ( sblk ) -> edges [ i ] . cond_orig && ptr_in_ranges ( set , chain_target ( jit , cs , * cs ) ) ) { __atomic_store_n ( cs , ( sblk ) -> edges [ i ] . cond_orig , __ATOMIC_RELEASE ) ; sys_icache_invalidate ( cs , 4 ) ; } } while ( 0 ) (src/jit.c:30539)

/// Port of C `ocerz_jit_invalidate_range` (src/jit.c:30591).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_invalidate_range(vm: *mut Vm, addr: u64, len: u64) {
    todo!("port ocerz_jit_invalidate_range")
}

/// Port of C `ocerz_jit_request_stop` (src/jit.c:30718).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_request_stop(vm: *mut Vm) {
    todo!("port ocerz_jit_request_stop")
}

/// Port of C `ocerz_jit_request_stop_ex` (src/jit.c:30724).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_request_stop_ex(vm: *mut Vm, patch_sites: i32) {
    todo!("port ocerz_jit_request_stop_ex")
}

/// Port of C `sig_stop_sites` (src/jit.c:30776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sig_stop_sites(sb: *mut SiteBatch, b: *mut JitBlock) {
    todo!("port sig_stop_sites")
}

/// Port of C `ocerz_jit_signal_stop` (src/jit.c:30785).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_signal_stop(vm: *mut Vm, cpu: *mut Cpu, host_pc: *const c_void) -> i32 {
    todo!("port ocerz_jit_signal_stop")
}

/// Port of C `sig_rechain` (src/jit.c:30847).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sig_rechain(jit: *mut Jit, b: *mut JitBlock, e: i32) {
    todo!("port sig_rechain")
}

/// Port of C `sig_unstop_site` (src/jit.c:30870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sig_unstop_site(
    sb: *mut SiteBatch,
    jit: *mut Jit,
    b: *mut JitBlock,
    site: *mut u32,
    stop: u32,
    run: u32,
) {
    todo!("port sig_unstop_site")
}

/// Port of C `ocerz_jit_signal_unstop` (src/jit.c:30886).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_signal_unstop(vm: *mut Vm, cpu: *mut Cpu) {
    todo!("port ocerz_jit_signal_unstop")
}

// TODO(port): initializer at src/jit.c:30948
/// C `static pthread_mutex_t g_sr_lock` (src/jit.c:30948).
pub(super) static G_SR_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/jit.c:30949
/// C `static pthread_mutex_t g_sr_nudge_lock` (src/jit.c:30949).
pub(super) static G_SR_NUDGE_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_sr_switches` (src/jit.c:30950).
pub(super) static G_SR_SWITCHES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sr_nudges` (src/jit.c:30950).
pub(super) static G_SR_NUDGES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sr_forced` (src/jit.c:30950).
pub(super) static G_SR_FORCED: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sr_wait_ns` (src/jit.c:30950).
pub(super) static G_SR_WAIT_NS: AtomicU64 = AtomicU64::new(0);

/// Port of C `sr_set` (src/jit.c:30952).
pub(super) fn sr_set(plain: i32) {
    todo!("port sr_set")
}

/// Port of C `sr_sync` (src/jit.c:30959).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sr_sync(cpu: *mut Cpu) {
    todo!("port sr_sync")
}

/// Port of C `sr_nudge` (src/jit.c:30979).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sr_nudge(t: *mut JitThr) {
    todo!("port sr_nudge")
}

/// Port of C `sr_busy` (src/jit.c:30997).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sr_busy(t: *const JitThr, self_: *const JitThr, g: u64) -> i32 {
    todo!("port sr_busy")
}

/// Port of C `sr_nudge_all` (src/jit.c:31004).
pub(super) fn sr_nudge_all(g: u64) {
    todo!("port sr_nudge_all")
}

/// Port of C `sr_wait` (src/jit.c:31013).
pub(super) fn sr_wait(g: u64) {
    todo!("port sr_wait")
}

/// Port of C `sr_make_sticky` (src/jit.c:31065).
pub(super) fn sr_make_sticky() {
    todo!("port sr_make_sticky")
}

/// C `static uint64_t g_sr_violations` (src/jit.c:31085).
pub(super) static G_SR_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sr_samples` (src/jit.c:31085).
pub(super) static G_SR_SAMPLES: AtomicU64 = AtomicU64::new(0);

/// Port of C `sr_check_locked` (src/jit.c:31087).
pub(super) fn sr_check_locked() {
    todo!("port sr_check_locked")
}

/// Port of C `sr_verify_main` (src/jit.c:31118).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sr_verify_main(arg: *mut c_void) -> *mut c_void {
    todo!("port sr_verify_main")
}

/// Port of C `sr_report` (src/jit.c:31131).
pub(super) fn sr_report() {
    todo!("port sr_report")
}

/// Port of C `sr_verify_start` (src/jit.c:31141).
pub(super) fn sr_verify_start() {
    todo!("port sr_verify_start")
}

// TODO(port): initializer at src/jit.c:31155
/// C `static uint64_t g_sr_hold_ns` (src/jit.c:31155).
pub(super) static G_SR_HOLD_NS: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/jit.c:31155
/// C `static uint64_t g_sr_flip_at` (src/jit.c:31155).
pub(super) static G_SR_FLIP_AT: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/jit.c:31156
/// C `static pthread_cond_t g_sr_cv` (src/jit.c:31156).
pub(super) static G_SR_CV: crate::util::RacyCell<libc::pthread_cond_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_cond_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_sr_flipper` (src/jit.c:31157).
pub(super) static G_SR_FLIPPER: AtomicI32 = AtomicI32::new(0);

/// Port of C `sr_flipper_main` (src/jit.c:31159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sr_flipper_main(arg: *mut c_void) -> *mut c_void {
    todo!("port sr_flipper_main")
}

/// Port of C `sr_plain_soon_locked` (src/jit.c:31188).
pub(super) fn sr_plain_soon_locked() -> i32 {
    todo!("port sr_plain_soon_locked")
}

/// Port of C `ocerz_jit_sr_leave` (src/jit.c:31212).
pub fn jit_sr_leave() -> i32 {
    todo!("port ocerz_jit_sr_leave")
}

/// Port of C `ocerz_jit_sr_enter` (src/jit.c:31226).
pub fn jit_sr_enter() {
    todo!("port ocerz_jit_sr_enter")
}

/// Port of C `ocerz_jit_sr_thread_start` (src/jit.c:31248).
pub fn jit_sr_thread_start() -> i32 {
    todo!("port ocerz_jit_sr_thread_start")
}

/// Port of C `ocerz_jit_sr_thread_end` (src/jit.c:31255).
pub fn jit_sr_thread_end() {
    todo!("port ocerz_jit_sr_thread_end")
}

/// Port of C `sr_uncounted` (src/jit.c:31257).
pub(super) fn sr_uncounted() {
    todo!("port sr_uncounted")
}

/// Port of C `ocerz_jit_thread_appears` (src/jit.c:31269).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_thread_appears(vm: *mut Vm) {
    todo!("port ocerz_jit_thread_appears")
}

/// C `static int g_sr_inherit_share` (src/jit.c:31278).
pub(super) static G_SR_INHERIT_SHARE: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_jit_note_inherit_share` (src/jit.c:31279).
pub fn jit_note_inherit_share() {
    todo!("port ocerz_jit_note_inherit_share")
}

/// Port of C `ocerz_jit_guest_suspends` (src/jit.c:31284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_guest_suspends(vm: *mut Vm) {
    todo!("port ocerz_jit_guest_suspends")
}

/// Port of C `ocerz_jit_hwtso_thread` (src/jit.c:31301).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_hwtso_thread(vm: *mut Vm) {
    todo!("port ocerz_jit_hwtso_thread")
}

/// Port of C `ocerz_jit_hwtso_lost` (src/jit.c:31308).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_hwtso_lost(vm: *mut Vm) {
    todo!("port ocerz_jit_hwtso_lost")
}

/// Port of C `ocerz_jit_fork_appears` (src/jit.c:31326).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_fork_appears(vm: *mut Vm) {
    todo!("port ocerz_jit_fork_appears")
}

/// Port of C `ocerz_jit_require_ordered` (src/jit.c:31333).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_require_ordered(vm: *mut Vm) {
    todo!("port ocerz_jit_require_ordered")
}

/// C `JitPrefault` (jit.c:31395).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitPrefault {
    pub lo: *mut u8,
    pub hi: *mut u8,
    pub buckets: *mut u8,
    pub nbuckets: usize,
    pub lazy: *mut u64,
    pub nlazy: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(JitPrefault, lo) == 0);
    assert!(core::mem::offset_of!(JitPrefault, hi) == 8);
    assert!(core::mem::offset_of!(JitPrefault, buckets) == 16);
    assert!(core::mem::offset_of!(JitPrefault, nbuckets) == 24);
    assert!(core::mem::offset_of!(JitPrefault, lazy) == 32);
    assert!(core::mem::offset_of!(JitPrefault, nlazy) == 40);
    assert!(core::mem::size_of::<JitPrefault>() == 48);
    assert!(core::mem::align_of::<JitPrefault>() == 8);
};

impl Default for JitPrefault {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `jit_prefault_main` (src/jit.c:31397).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_prefault_main(arg: *mut c_void) -> *mut c_void {
    todo!("port jit_prefault_main")
}

/// C `static int g_lazy_prefaulting` (src/jit.c:31414).
pub(super) static G_LAZY_PREFAULTING: AtomicI32 = AtomicI32::new(0);

/// Port of C `prefault_start` (src/jit.c:31416).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn prefault_start(pf: *mut JitPrefault) {
    todo!("port prefault_start")
}

/// Port of C `ocerz_jit_prefault_lazy` (src/jit.c:31436).
pub fn jit_prefault_lazy() {
    todo!("port ocerz_jit_prefault_lazy")
}

/// Port of C `ocerz_jit_prefault` (src/jit.c:31452).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_prefault(vm: *mut Vm, records: usize) {
    todo!("port ocerz_jit_prefault")
}

/// Port of C `ocerz_jit_start_ordered` (src/jit.c:31485).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_start_ordered(vm: *mut Vm) {
    todo!("port ocerz_jit_start_ordered")
}

/// C `static uint8_t * g_fork_tail_lo` (src/jit.c:31514).
pub(super) static G_FORK_TAIL_LO: core::sync::atomic::AtomicPtr<u8> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint8_t * g_fork_tail_hi` (src/jit.c:31514).
pub(super) static G_FORK_TAIL_HI: core::sync::atomic::AtomicPtr<u8> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_jit_prefork` (src/jit.c:31516).
pub fn jit_prefork() {
    todo!("port ocerz_jit_prefork")
}

/// Port of C `ocerz_jit_postfork` (src/jit.c:31536).
pub fn jit_postfork() {
    todo!("port ocerz_jit_postfork")
}

/// Port of C `fork_tail_remap` (src/jit.c:31543).
pub(super) fn fork_tail_remap() {
    todo!("port fork_tail_remap")
}

/// Port of C `ocerz_jit_postfork_child` (src/jit.c:31558).
pub fn jit_postfork_child() {
    todo!("port ocerz_jit_postfork_child")
}

/// Port of C `jit_interp_block` (src/jit.c:31585).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_interp_block(vm: *mut Vm, cpu: *mut Cpu, b: *mut JitBlock) -> i32 {
    todo!("port jit_interp_block")
}

/// C `PsOpRow` (jit.c:31610).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PsOpRow {
    pub op: u32,
    pub n: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(PsOpRow, op) == 0);
    assert!(core::mem::offset_of!(PsOpRow, n) == 8);
    assert!(core::mem::size_of::<PsOpRow>() == 16);
    assert!(core::mem::align_of::<PsOpRow>() == 8);
};

impl Default for PsOpRow {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ps_cmp` (src/jit.c:31612).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ps_cmp(a: *const c_void, bb: *const c_void) -> i32 {
    todo!("port ps_cmp")
}

/// Port of C `ps_report` (src/jit.c:31618).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ps_report(jit: *mut Jit) {
    todo!("port ps_report")
}

/// Port of C `steplog` (src/jit.c:31748).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn steplog(cpu: *const Cpu) {
    todo!("port steplog")
}

/// Port of C `chain_edge_now` (src/jit.c:31754).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn chain_edge_now(jit: *mut Jit, blk: *mut JitBlock, e: i32) {
    todo!("port chain_edge_now")
}

/// C `static uint64_t g_flip_ns_retire` (src/jit.c:31778).
pub(super) static G_FLIP_NS_RETIRE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_flip_ns_hit` (src/jit.c:31778).
pub(super) static G_FLIP_NS_HIT: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_flip_n_hit` (src/jit.c:31778).
pub(super) static G_FLIP_N_HIT: AtomicU64 = AtomicU64::new(0);

/// C `static OcerzJit * g_flip_atexit_jit` (src/jit.c:31779).
pub(super) static G_FLIP_ATEXIT_JIT: core::sync::atomic::AtomicPtr<Jit> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `flip_report_atexit` (src/jit.c:31780).
pub(super) fn flip_report_atexit() {
    todo!("port flip_report_atexit")
}

/// Port of C `flip_retire_locked` (src/jit.c:31788).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn flip_retire_locked(vm: *mut Vm, jit: *mut Jit, blk: *mut JitBlock) {
    todo!("port flip_retire_locked")
}

// TODO(port): C macro IN_BLK = ( p ) blk_has_pc ( blk , ( const uint32_t * ) ( p ) ) (src/jit.c:31790)

/// Port of C `cont_reuse_safe` (src/jit.c:31873).
pub(super) fn cont_reuse_safe() -> i32 {
    todo!("port cont_reuse_safe")
}

/// Port of C `cont_replace` (src/jit.c:31886).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cont_replace(jit: *mut Jit, l: *mut JitLayout) {
    todo!("port cont_replace")
}

// TODO(port): C macro IN_RES = ( p ) ( ( const uint32_t * ) ( p ) >= lo && ( const uint32_t * ) ( p ) < hi ) (src/jit.c:31892)

/// Port of C `flip_retire_block` (src/jit.c:31915).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn flip_retire_block(vm: *mut Vm, jit: *mut Jit, blk: *mut JitBlock) {
    todo!("port flip_retire_block")
}

/// Port of C `cont_promote` (src/jit.c:31936).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cont_promote(vm: *mut Vm, jit: *mut Jit, blk: *mut JitBlock) {
    todo!("port cont_promote")
}

/// Port of C `flip_decide_locked` (src/jit.c:31946).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn flip_decide_locked(blk: *mut JitBlock, e: i32, tk: i32, ft: i32, logit: i32) -> i32 {
    todo!("port flip_decide_locked")
}

/// Port of C `flip_side_hit` (src/jit.c:31982).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn flip_side_hit(vm: *mut Vm, jit: *mut Jit, cpu: *mut Cpu) {
    todo!("port flip_side_hit")
}

/// C `TRIP_SLOTS` (src/jit.c:32085).
pub(super) const TRIP_SLOTS: u64 = 4096u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:32086:8)` (jit.c:32086).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GTripTabT {
    pub rip: u64,
    pub n: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GTripTabT, rip) == 0);
    assert!(core::mem::offset_of!(GTripTabT, n) == 8);
    assert!(core::mem::size_of::<GTripTabT>() == 16);
    assert!(core::mem::align_of::<GTripTabT>() == 8);
};

impl Default for GTripTabT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:32086:8)[4096] g_trip_tab` (src/jit.c:32086).
pub(super) static G_TRIP_TAB: crate::util::RacyCell<[GTripTabT; 4096]> =
    // SAFETY: all-zero bytes are a valid `[GTripTabT; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_trip_count` (src/jit.c:32087).
pub(super) static G_TRIP_COUNT: AtomicU64 = AtomicU64::new(0);

/// C `static OcerzJit * g_trip_jit` (src/jit.c:32088).
pub(super) static G_TRIP_JIT: core::sync::atomic::AtomicPtr<Jit> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `trip_report` (src/jit.c:32090).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn trip_report(arg: *mut c_void) -> *mut c_void {
    todo!("port trip_report")
}

/// Port of C `trip_note` (src/jit.c:32130).
pub(super) fn trip_note(rip: u64) {
    todo!("port trip_note")
}

/// Port of C `code_index_reset_locked` (src/jit.c:32158).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn code_index_reset_locked(jit: *mut Jit) {
    todo!("port code_index_reset_locked")
}

/// Port of C `jit_arena_reset_locked` (src/jit.c:32181).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_arena_reset_locked(jit: *mut Jit) {
    todo!("port jit_arena_reset_locked")
}

/// C `StopUndo` (jit.c:32223).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct StopUndo {
    pub site: *mut u32,
    pub was: u32,
    pub now: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(StopUndo, site) == 0);
    assert!(core::mem::offset_of!(StopUndo, was) == 8);
    assert!(core::mem::offset_of!(StopUndo, now) == 12);
    assert!(core::mem::size_of::<StopUndo>() == 16);
    assert!(core::mem::align_of::<StopUndo>() == 8);
};

impl Default for StopUndo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `stop_sites_sync` (src/jit.c:32225).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stop_sites_sync(u: *const StopUndo, n: usize) {
    todo!("port stop_sites_sync")
}

/// Port of C `stop_sites_force_undoable` (src/jit.c:32235).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stop_sites_force_undoable(jit: *mut Jit, n_out: *mut usize) -> *mut StopUndo {
    todo!("port stop_sites_force_undoable")
}

// TODO(port): C macro STOP_SET = ( at , insn ) do { uint32_t * s_ = ( at ) , w_ = ( insn ) ; if ( s_ && w_ && * s_ != w_ ) { if ( n == cap ) { cap = cap ? cap * 2 : 256 ; StopUndo * nu = ( StopUndo * ) realloc ( u , cap * sizeof * u ) ; if ( ! nu ) abort ( ) ; u = nu ; } u [ n ++ ] = ( StopUndo ) { s_ , * s_ , w_ } ; __atomic_store_n ( s_ , w_ , __ATOMIC_RELEASE ) ; } } while ( 0 ) (src/jit.c:32239)

/// Port of C `stop_sites_undo` (src/jit.c:32267).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stop_sites_undo(jit: *mut Jit, u: *mut StopUndo, n: usize) {
    todo!("port stop_sites_undo")
}

/// Port of C `jit_space_low` (src/jit.c:32280).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_space_low(jit: *const Jit) -> i32 {
    todo!("port jit_space_low")
}

/// C `static unsigned long long g_flush_n` (src/jit.c:32287).
pub(super) static G_FLUSH_N: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long g_flush_fail` (src/jit.c:32287).
pub(super) static G_FLUSH_FAIL: AtomicU64 = AtomicU64::new(0);

/// Port of C `jit_flush` (src/jit.c:32289).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jit_flush(vm: *mut Vm, jit: *mut Jit) -> i32 {
    todo!("port jit_flush")
}

/// C `FN_SPAN` (src/jit.c:32387).
pub(super) const FN_SPAN: u64 = 4096u64;

/// C `FN_BLOCKS` (src/jit.c:32388).
pub(super) const FN_BLOCKS: u64 = 24u64;

/// Port of C `fn_exits` (src/jit.c:32391).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fn_exits(
    b: *const JitBlock,
    lo: u64,
    hi: u64,
    seen: *mut u64,
    ns: *mut i32,
    todo: *mut u64,
    nt: *mut i32,
) {
    todo!("port fn_exits")
}

/// Port of C `fn_fill` (src/jit.c:32417).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fn_fill(jit: *mut Jit, first: *const JitBlock) {
    todo!("port fn_fill")
}

/// C `TIER_GROUP` (src/jit.c:32504).
pub(super) const TIER_GROUP: u64 = 64u64;

/// C `TIER_FN` (src/jit.c:32505).
pub(super) const TIER_FN: u64 = 32u64;

/// C `TIER_SPAN` (src/jit.c:32506).
pub(super) const TIER_SPAN: u64 = 4096u64;

/// C `TIER_WAITS` (src/jit.c:32507).
pub(super) const TIER_WAITS: u64 = 3u64;

/// C `static uint64_t g_tier_fed` (src/jit.c:32509).
pub(super) static G_TIER_FED: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_cold` (src/jit.c:32509).
pub(super) static G_TIER_COLD: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_groups` (src/jit.c:32509).
pub(super) static G_TIER_GROUPS: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_blocks` (src/jit.c:32509).
pub(super) static G_TIER_BLOCKS: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_waited` (src/jit.c:32509).
pub(super) static G_TIER_WAITED: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_tier_busy` (src/jit.c:32509).
pub(super) static G_TIER_BUSY: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_jit_tier_on` (src/jit.c:32512).
pub fn jit_tier_on() -> i32 {
    todo!("port ocerz_jit_tier_on")
}

/// Port of C `tier_stress` (src/jit.c:32520).
pub(super) fn tier_stress() -> i32 {
    todo!("port tier_stress")
}

/// Port of C `tier_live` (src/jit.c:32527).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tier_live(jit: *const Jit, b: *const JitBlock) -> i32 {
    todo!("port tier_live")
}

/// Port of C `tier_take` (src/jit.c:32533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tier_take(
    jit: *const Jit,
    grp: *mut *mut JitBlock,
    n: *mut i32,
    from: i32,
    c: *mut JitBlock,
) -> i32 {
    todo!("port tier_take")
}

/// Port of C `tier_drop_covered` (src/jit.c:32559).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tier_drop_covered(grp: *mut *mut JitBlock, n: *mut i32, from: i32) {
    todo!("port tier_drop_covered")
}

/// Port of C `tier_function` (src/jit.c:32584).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tier_function(jit: *const Jit, grp: *mut *mut JitBlock, n: *mut i32, from: i32) {
    todo!("port tier_function")
}

/// Port of C `tier_edge_calls` (src/jit.c:32607).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tier_edge_calls(b: *const JitBlock, e: i32) -> i32 {
    todo!("port tier_edge_calls")
}

/// Port of C `tier_promote` (src/jit.c:32615).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tier_promote(vm: *mut Vm, jit: *mut Jit, x: *mut JitBlock) -> i32 {
    todo!("port tier_promote")
}

/// Port of C `ocerz_jit_tier_stats` (src/jit.c:32709).
pub fn jit_tier_stats(out: [u64; 15]) {
    todo!("port ocerz_jit_tier_stats")
}

/// Port of C `ocerz_jit_tier_feed` (src/jit.c:32729).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_tier_feed(vm: *mut Vm, pcs: *const *const c_void, n: i32) -> i32 {
    todo!("port ocerz_jit_tier_feed")
}

/// Port of C `aot_in` (src/jit.c:32760).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_in(rng: *mut [u64; 2], nrng: i32, a: u64) -> i32 {
    todo!("port aot_in")
}

/// Port of C `aot_walk` (src/jit.c:32768).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_walk(
    vm: *mut Vm,
    jit: *mut Jit,
    seed: *const u64,
    nseed: usize,
    rng: *mut [u64; 2],
    nrng: i32,
    pseed: *const u64,
    npseed: usize,
    st: *mut JitAotStats,
) -> i32 {
    todo!("port aot_walk")
}

/// Port of C `ocerz_jit_aot` (src/jit.c:32891).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_aot(
    vm: *mut Vm,
    seed: *const u64,
    nseed: usize,
    rng: *mut [u64; 2],
    nrng: i32,
    pseed: *const u64,
    npseed: usize,
    st: *mut JitAotStats,
) -> i32 {
    todo!("port ocerz_jit_aot")
}

/// Port of C `ocerz_jit_step` (src/jit.c:32915).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn jit_step(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_jit_step")
}
