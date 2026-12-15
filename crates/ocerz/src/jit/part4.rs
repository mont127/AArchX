//! Lines 16561-22062 of the C file `src/jit.c`, part 4 of 6 of [`super`].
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

/// Port of C `x87_arith` (src/jit.c:16561).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_arith(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port x87_arith")
}

/// Port of C `x87_compare` (src/jit.c:16638).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_compare(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port x87_compare")
}

/// Port of C `x87_fist` (src/jit.c:16708).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_fist(
    b: *mut A64Buf,
    insn: *const X86Insn,
    courier: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port x87_fist")
}

/// Port of C `x87_fcmov_cond` (src/jit.c:16797).
pub(super) fn x87_fcmov_cond(cc: u32) -> i32 {
    todo!("port x87_fcmov_cond")
}

/// Port of C `emit_x87_one` (src/jit.c:16811).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_x87_one(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_x87_one")
}

/// Port of C `x87_run_open` (src/jit.c:17162).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_run_open(b: *mut A64Buf, idx: i32) -> i32 {
    todo!("port x87_run_open")
}

/// Port of C `emit_x87` (src/jit.c:17227).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_x87(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_x87")
}

/// Port of C `m32_inline_ok` (src/jit.c:17277).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn m32_inline_ok(insn: *const X86Insn) -> i32 {
    todo!("port m32_inline_ok")
}

/// Port of C `emit_fence` (src/jit.c:17336).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_fence(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_fence")
}

/// C `RDTSC_COMMPAGE_OFFSET` (src/jit.c:17359).
pub(super) const RDTSC_COMMPAGE_OFFSET: u64 = 0x0000000FFFFFC088u64;

/// C `RDTSC_COMMPAGE_KIND` (src/jit.c:17360).
pub(super) const RDTSC_COMMPAGE_KIND: u64 = 0x0000000FFFFFC090u64;

/// Port of C `emit_rdtsc` (src/jit.c:17361).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_rdtsc(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_rdtsc")
}

/// Port of C `emit_sidt` (src/jit.c:17412).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sidt(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_sidt")
}

/// Port of C `emit_stmxcsr` (src/jit.c:17442).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_stmxcsr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_stmxcsr")
}

/// Port of C `emit_flag_ops` (src/jit.c:17462).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_flag_ops(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_flag_ops")
}

/// Port of C `emit_movbe` (src/jit.c:17506).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_movbe(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_movbe")
}

/// Port of C `try_inline` (src/jit.c:17536).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn try_inline(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port try_inline")
}

/// C `static JitBlock * g_tag_blk` (src/jit.c:17838).
pub(super) static G_TAG_BLK: core::sync::atomic::AtomicPtr<JitBlock> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_tag_idx` (src/jit.c:17839).
pub(super) static G_TAG_IDX: AtomicI32 = AtomicI32::new(0);

// TODO(port): C macro A64_NOP = 0xd503201fu (src/jit.c:17840)

/// Port of C `emit_prof_count` (src/jit.c:17841).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_prof_count(b: *mut A64Buf, pf: *mut JitProf, off: u32) {
    todo!("port emit_prof_count")
}

/// Port of C `emit_side_tag` (src/jit.c:17848).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_side_tag(b: *mut A64Buf, cpu_reg: i32) {
    todo!("port emit_side_tag")
}

/// Port of C `fused_jcc_cond` (src/jit.c:17862).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fused_jcc_cond(producer: *const X86Insn, jcc: *const X86Insn) -> i32 {
    todo!("port fused_jcc_cond")
}

/// Port of C `cond_short_site` (src/jit.c:17885).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cond_short_site(to_taken: *mut u32, taken_rec: i32, body_edge: i32) -> *mut u32 {
    todo!("port cond_short_site")
}

/// Port of C `side_stub_has_work` (src/jit.c:17890).
pub(super) fn side_stub_has_work(k: i32) -> i32 {
    todo!("port side_stub_has_work")
}

/// Port of C `can_fuse_cmp_test_jcc` (src/jit.c:17899).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn can_fuse_cmp_test_jcc(producer: *const X86Insn, jcc: *const X86Insn, block_rip: u64) -> i32 {
    todo!("port can_fuse_cmp_test_jcc")
}

/// Port of C `nzcv_forwards_past` (src/jit.c:17941).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn nzcv_forwards_past(insns: *const X86Insn, k: i32, j: i32, n: i32) -> i32 {
    todo!("port nzcv_forwards_past")
}

/// Port of C `side_gap_fuse_ok` (src/jit.c:17950).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn side_gap_fuse_ok(insns: *const X86Insn, i: i32, n: i32) -> i32 {
    todo!("port side_gap_fuse_ok")
}

/// Port of C `side_fuse_ok` (src/jit.c:17968).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn side_fuse_ok(insns: *const X86Insn, i: i32, n: i32) -> i32 {
    todo!("port side_fuse_ok")
}

/// Port of C `insn_writes_reg` (src/jit.c:17983).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn insn_writes_reg(in_: *const X86Insn, reg: u32) -> i32 {
    todo!("port insn_writes_reg")
}

/// Port of C `flag_neutral_ok` (src/jit.c:17989).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn flag_neutral_ok(in_: *const X86Insn) -> i32 {
    todo!("port flag_neutral_ok")
}

/// Port of C `stack_gap_load_ok` (src/jit.c:18029).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn stack_gap_load_ok(in_: *const X86Insn) -> i32 {
    todo!("port stack_gap_load_ok")
}

/// Port of C `jcc_gap_ok` (src/jit.c:18038).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn jcc_gap_ok(in_: *const X86Insn) -> i32 {
    todo!("port jcc_gap_ok")
}

/// Port of C `emit_flag_neutral` (src/jit.c:18039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_flag_neutral(b: *mut A64Buf, in_: *const X86Insn) -> i32 {
    todo!("port emit_flag_neutral")
}

/// Port of C `emit_cmp_test_jcc` (src/jit.c:18074).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cmp_test_jcc(
    b: *mut A64Buf,
    producer: *const X86Insn,
    jcc: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    jcc_label: *mut *mut u32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    gap: *const X86Insn,
    gap_label: *mut *mut u32,
) -> i32 {
    todo!("port emit_cmp_test_jcc")
}

/// Port of C `can_fuse_incdec_jcc` (src/jit.c:18527).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn can_fuse_incdec_jcc(producer: *const X86Insn, jcc: *const X86Insn) -> i32 {
    todo!("port can_fuse_incdec_jcc")
}

/// Port of C `emit_incdec_jcc_arm` (src/jit.c:18539).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_incdec_jcc_arm(
    b: *mut A64Buf,
    producer: *const X86Insn,
    target: u64,
    poll: i32,
    body_edge: i32,
    cf_reg: i32,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    recorded: *mut i32,
) -> *mut u32 {
    todo!("port emit_incdec_jcc_arm")
}

/// Port of C `emit_incdec_jcc` (src/jit.c:18567).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_incdec_jcc(
    b: *mut A64Buf,
    producer: *const X86Insn,
    jcc: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    jcc_label: *mut *mut u32,
) -> i32 {
    todo!("port emit_incdec_jcc")
}

/// Port of C `emit_arith_incdec_jcc` (src/jit.c:18666).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_arith_incdec_jcc(
    b: *mut A64Buf,
    arith: *const X86Insn,
    incdec: *const X86Insn,
    jcc: *const X86Insn,
    arith_need: u64,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    incdec_label: *mut *mut u32,
    jcc_label: *mut *mut u32,
) -> i32 {
    todo!("port emit_arith_incdec_jcc")
}

/// Port of C `emit_logic_jmp_incdec_jcc` (src/jit.c:18790).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_logic_jmp_incdec_jcc(
    b: *mut A64Buf,
    logic: *const X86Insn,
    jmp: *const X86Insn,
    logic_need: u64,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    jmp_label: *mut *mut u32,
) -> i32 {
    todo!("port emit_logic_jmp_incdec_jcc")
}

/// C `IfConvDiamond` (jit.c:18892).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IfConvDiamond {
    pub direct: [X86Insn; 3],
    pub nested: [X86Insn; 2],
    pub simple: [X86Insn; 2],
    pub complex: [X86Insn; 4],
    pub direct_is_taken: i32,
    pub simple_is_taken: i32,
    pub first_bit: i32,
    pub nested_bit: i32,
    pub exit_rip: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(IfConvDiamond, direct) == 0);
    assert!(core::mem::offset_of!(IfConvDiamond, nested) == 288);
    assert!(core::mem::offset_of!(IfConvDiamond, simple) == 480);
    assert!(core::mem::offset_of!(IfConvDiamond, complex) == 672);
    assert!(core::mem::offset_of!(IfConvDiamond, direct_is_taken) == 1056);
    assert!(core::mem::offset_of!(IfConvDiamond, simple_is_taken) == 1060);
    assert!(core::mem::offset_of!(IfConvDiamond, first_bit) == 1064);
    assert!(core::mem::offset_of!(IfConvDiamond, nested_bit) == 1068);
    assert!(core::mem::offset_of!(IfConvDiamond, exit_rip) == 1072);
    assert!(core::mem::size_of::<IfConvDiamond>() == 1080);
    assert!(core::mem::align_of::<IfConvDiamond>() == 8);
};

impl Default for IfConvDiamond {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `decode_ifconv_block` (src/jit.c:18904).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn decode_ifconv_block(rip: u64, out: *mut X86Insn, cap: i32) -> i32 {
    todo!("port decode_ifconv_block")
}

/// Port of C `ifconv_test_bit` (src/jit.c:18932).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ifconv_test_bit(test: *const X86Insn, jcc: *const X86Insn, bit: *mut i32) -> i32 {
    todo!("port ifconv_test_bit")
}

/// Port of C `ifconv_direct_latch` (src/jit.c:18953).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ifconv_direct_latch(
    p: *const X86Insn,
    loop_rip: u64,
    latch_rip: *mut u64,
    exit_rip: *mut u64,
) -> i32 {
    todo!("port ifconv_direct_latch")
}

/// Port of C `ifconv_simple_path` (src/jit.c:18988).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ifconv_simple_path(p: *const X86Insn, latch_rip: u64, acc: u32, size: u32) -> i32 {
    todo!("port ifconv_simple_path")
}

/// Port of C `ifconv_complex_path` (src/jit.c:19000).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ifconv_complex_path(p: *const X86Insn, latch_rip: u64, acc: u32, size: u32) -> i32 {
    todo!("port ifconv_complex_path")
}

/// Port of C `match_ifconv_diamond` (src/jit.c:19027).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn match_ifconv_diamond(test: *const X86Insn, jcc: *const X86Insn, m: *mut IfConvDiamond) -> i32 {
    todo!("port match_ifconv_diamond")
}

/// Port of C `emit_ifconv_diamond` (src/jit.c:19084).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_ifconv_diamond(
    b: *mut A64Buf,
    test: *const X86Insn,
    jcc: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    jcc_label: *mut *mut u32,
) -> i32 {
    todo!("port emit_ifconv_diamond")
}

/// Port of C `emit_jcc` (src/jit.c:19201).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_jcc(
    b: *mut A64Buf,
    insn: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_jcc")
}

/// Port of C `jmp_inline_enabled` (src/jit.c:19320).
pub(super) fn jmp_inline_enabled() -> i32 {
    todo!("port jmp_inline_enabled")
}

/// Port of C `emit_jmp` (src/jit.c:19328).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_jmp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_jmp")
}

/// Port of C `callret_inline_enabled` (src/jit.c:19377).
pub(super) fn callret_inline_enabled() -> i32 {
    todo!("port callret_inline_enabled")
}

/// Port of C `ras_body_only` (src/jit.c:19385).
pub(super) fn ras_body_only() -> i32 {
    todo!("port ras_body_only")
}

/// Port of C `ras_entry_for` (src/jit.c:19390).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ras_entry_for(blk: *const JitBlock) -> *mut c_void {
    todo!("port ras_entry_for")
}

/// Port of C `ocerz_ras_push` (src/jit.c:19400).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn ras_push(vm: *mut Vm, cpu: *mut Cpu, retaddr: u64) {
    todo!("port ocerz_ras_push")
}

/// C `uint64_t g_fps_frames`.
pub static G_FPS_FRAMES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_fps_start` (src/jit.c:19421).
pub(super) static G_FPS_START: AtomicU64 = AtomicU64::new(0);

/// Port of C `fps_report` (src/jit.c:19423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn fps_report(arg: *mut c_void) -> *mut c_void {
    todo!("port fps_report")
}

/// Port of C `fps_watch` (src/jit.c:19442).
pub(super) fn fps_watch(rip: u64) -> i32 {
    todo!("port fps_watch")
}

/// C `static uint32_t ** g_ind_call_cont` (src/jit.c:19461).
pub(super) static G_IND_CALL_CONT: core::sync::atomic::AtomicPtr<*mut u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ind_m32` (src/jit.c:19465).
pub(super) static G_IND_M32: AtomicI32 = AtomicI32::new(0);

/// Port of C `patch_local_adr` (src/jit.c:19469).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn patch_local_adr(at: *mut u32, target: *mut u32, rd: i32) {
    todo!("port patch_local_adr")
}

/// Port of C `emit_step_epilogue_branch` (src/jit.c:19481).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_step_epilogue_branch(b: *mut A64Buf, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    todo!("port emit_step_epilogue_branch")
}

/// Port of C `emit_call_region_call` (src/jit.c:19489).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_call_region_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_call_region_call")
}

/// Port of C `emit_call_region_ret` (src/jit.c:19552).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_call_region_ret(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_call_region_ret")
}

/// Port of C `m32_ras_ok` (src/jit.c:19606).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn m32_ras_ok(insn: *const X86Insn) -> i32 {
    todo!("port m32_ras_ok")
}

/// Port of C `m32_ras_push` (src/jit.c:19614).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn m32_ras_push(b: *mut A64Buf, retaddr: u64) -> *mut u32 {
    todo!("port m32_ras_push")
}

/// Port of C `emit_call_ret32` (src/jit.c:19623).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_call_ret32(
    b: *mut A64Buf,
    insn: *const X86Insn,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_call_ret32")
}

/// Port of C `cont_place_on` (src/jit.c:19791).
pub(super) fn cont_place_on() -> i32 {
    todo!("port cont_place_on")
}

/// Port of C `cont_predecode` (src/jit.c:19798).
pub(super) fn cont_predecode(rip: u64) -> i32 {
    todo!("port cont_predecode")
}

/// C `CONT_HOT_N` (src/jit.c:19824).
pub(super) const CONT_HOT_N: u64 = 1u64 << 15u64;

/// C `static uint64_t[32768] g_cont_hot` (src/jit.c:19825).
pub(super) static G_CONT_HOT: crate::util::RacyCell<[u64; 32768]> =
    // SAFETY: all-zero bytes are a valid `[u64; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `cont_hot_has` (src/jit.c:19826).
pub(super) fn cont_hot_has(key: u64) -> i32 {
    todo!("port cont_hot_has")
}

/// Port of C `cont_hot_add` (src/jit.c:19835).
pub(super) fn cont_hot_add(key: u64) {
    todo!("port cont_hot_add")
}

/// Port of C `cont_reserve` (src/jit.c:19845).
pub(super) fn cont_reserve(retaddr: u64) -> u32 {
    todo!("port cont_reserve")
}

/// Port of C `emit_call_ret` (src/jit.c:19880).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_call_ret(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_call_ret")
}

/// Port of C `emit_dispatch_stub` (src/jit.c:20223).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_dispatch_stub(jit: *mut Jit, mode32: i32) {
    todo!("port emit_dispatch_stub")
}

/// Port of C `emit_indirect_leave_br` (src/jit.c:20308).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_indirect_leave_br(b: *mut A64Buf, code_reg: i32) {
    todo!("port emit_indirect_leave_br")
}

/// Port of C `emit_psc_col` (src/jit.c:20333).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_psc_col(b: *mut A64Buf, rd: i32, rs: i32, call: i32) {
    todo!("port emit_psc_col")
}

/// C `static uint32_t * g_ind_call_tocont` (src/jit.c:20344).
pub(super) static G_IND_CALL_TOCONT: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t g_ind_call_ret_rip` (src/jit.c:20348).
pub(super) static G_IND_CALL_RET_RIP: AtomicU64 = AtomicU64::new(0);

/// C `static uint32_t * g_ind_call_pbret` (src/jit.c:20349).
pub(super) static G_IND_CALL_PBRET: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t *[2] g_ind_slow_new` (src/jit.c:20364).
pub(super) static G_IND_SLOW_NEW: crate::util::RacyCell<[*mut u32; 2]> =
    // SAFETY: all-zero bytes are a valid `[*mut u32; 2]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ind_share_on` (src/jit.c:20365).
pub(super) fn ind_share_on() -> i32 {
    todo!("port ind_share_on")
}

/// C `IND_WIDE_BITS` (src/jit.c:20384).
pub(super) const IND_WIDE_BITS: u64 = 16u64;

/// Port of C `ind_wide_on` (src/jit.c:20385).
pub(super) fn ind_wide_on() -> i32 {
    todo!("port ind_wide_on")
}

/// Port of C `emit_ind_wide_slot` (src/jit.c:20391).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_ind_wide_slot(b: *mut A64Buf, rd: i32, target: i32, call: i32, table: *const u64) {
    todo!("port emit_ind_wide_slot")
}

// TODO(port): initializer at src/jit.c:20400
/// C `static int g_ind_treg` (src/jit.c:20400).
pub(super) static G_IND_TREG: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_dbg_ind_src` (src/jit.c:20403).
pub(super) static G_DBG_IND_SRC: AtomicU64 = AtomicU64::new(0);

/// Port of C `emit_indirect_tail` (src/jit.c:20405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_indirect_tail(b: *mut A64Buf, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    todo!("port emit_indirect_tail")
}

/// Port of C `emit_branch_target` (src/jit.c:20658).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_branch_target(
    b: *mut A64Buf,
    insn: *const X86Insn,
    o: *const X86Operand,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_branch_target")
}

/// Port of C `emit_indirect32` (src/jit.c:20705).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_indirect32(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_indirect32")
}

/// Port of C `emit_indirect_jmp` (src/jit.c:20774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_indirect_jmp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_indirect_jmp")
}

/// C `BRIDGE_FAST_DEPTH_MAX_K` (src/jit.c:20808).
pub(super) const BRIDGE_FAST_DEPTH_MAX_K: u64 = 16u64;

/// Port of C `bridge_fastcall_enabled` (src/jit.c:20810).
pub(super) fn bridge_fastcall_enabled() -> i32 {
    todo!("port bridge_fastcall_enabled")
}

/// Port of C `objc_fastcall_enabled` (src/jit.c:20820).
pub(super) fn objc_fastcall_enabled() -> i32 {
    todo!("port objc_fastcall_enabled")
}

// TODO(port): C macro LEAF_EPOCH_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , jit_scratch ) + 8 ) (src/jit.c:20829)

/// Port of C `leaf_inplace_enabled` (src/jit.c:20831).
pub(super) fn leaf_inplace_enabled() -> i32 {
    todo!("port leaf_inplace_enabled")
}

/// Port of C `emit_leaf_call_ret` (src/jit.c:20844).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_leaf_call_ret(
    b: *mut A64Buf,
    leaf: *const c_void,
    writes: i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
    low: *const LeafLow,
) -> *mut u32 {
    todo!("port emit_leaf_call_ret")
}

/// Port of C `leaf_regs_ok` (src/jit.c:20910).
pub(super) fn leaf_regs_ok() -> i32 {
    todo!("port leaf_regs_ok")
}

/// Port of C `leaf_layout_ok` (src/jit.c:20921).
pub(super) fn leaf_layout_ok() -> i32 {
    todo!("port leaf_layout_ok")
}

/// C `LeafLow` (jit.c:20946).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct LeafLow {
    pub ptrs: u8,
    pub len: u8,
    pub clamp: u8,
    pub result: u8,
    pub call: *const c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(LeafLow, ptrs) == 0);
    assert!(core::mem::offset_of!(LeafLow, len) == 1);
    assert!(core::mem::offset_of!(LeafLow, clamp) == 2);
    assert!(core::mem::offset_of!(LeafLow, result) == 3);
    assert!(core::mem::offset_of!(LeafLow, call) == 8);
    assert!(core::mem::size_of::<LeafLow>() == 16);
    assert!(core::mem::align_of::<LeafLow>() == 8);
};

impl Default for LeafLow {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `leaf_low_layout_ok` (src/jit.c:20954).
pub(super) fn leaf_low_layout_ok() -> i32 {
    todo!("port leaf_low_layout_ok")
}

/// Port of C `leaf_low_native_ok` (src/jit.c:20963).
pub(super) fn leaf_low_native_ok() -> i32 {
    todo!("port leaf_low_native_ok")
}

/// Port of C `leaf_low_shape` (src/jit.c:20971).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn leaf_low_shape(leaf: *const c_void, s: *mut LeafLow) -> i32 {
    todo!("port leaf_low_shape")
}

/// Port of C `leaf_low_entry` (src/jit.c:21000).
pub(super) fn leaf_low_entry(rip: u64) -> i32 {
    todo!("port leaf_low_entry")
}

/// Port of C `emit_leaf_low_args` (src/jit.c:21019).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_leaf_low_args(b: *mut A64Buf, s: *const LeafLow, fail: *mut *mut u32, n_fail: *mut i32) {
    todo!("port emit_leaf_low_args")
}

/// Port of C `emit_leaf_low_restore` (src/jit.c:21059).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_leaf_low_restore(b: *mut A64Buf, s: *const LeafLow) {
    todo!("port emit_leaf_low_restore")
}

/// Port of C `emit_leaf_low_result` (src/jit.c:21078).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_leaf_low_result(b: *mut A64Buf, s: *const LeafLow) {
    todo!("port emit_leaf_low_result")
}

/// Port of C `emit_bridge_fastcall` (src/jit.c:21090).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_bridge_fastcall(
    b: *mut A64Buf,
    insns: *const X86Insn,
    i: i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    todo!("port emit_bridge_fastcall")
}

/// Port of C `emit_trap_exit` (src/jit.c:21249).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_trap_exit(b: *mut A64Buf, trap: u64, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    todo!("port emit_trap_exit")
}

/// Port of C `emit_bridge_fastcall32` (src/jit.c:21261).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_bridge_fastcall32(
    b: *mut A64Buf,
    insns: *const X86Insn,
    i: i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    todo!("port emit_bridge_fastcall32")
}

/// Port of C `m32_fastcall_enabled` (src/jit.c:21270).
pub(super) fn m32_fastcall_enabled() -> i32 {
    todo!("port m32_fastcall_enabled")
}

/// Port of C `emit_bridge_fastcall32_body` (src/jit.c:21278).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_bridge_fastcall32_body(
    b: *mut A64Buf,
    insns: *const X86Insn,
    i: i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_bridge_fastcall32_body")
}

/// Port of C `emit_known_call` (src/jit.c:21465).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_known_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    retaddr: u64,
    to: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_known_call")
}

/// Port of C `emit_slot_call` (src/jit.c:21531).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_slot_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    retaddr: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_slot_call")
}

/// C `IND_SITE_N` (src/jit.c:21546).
pub(super) const IND_SITE_N: u64 = 65536u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:21547:8)` (jit.c:21547).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GIndSiteT {
    pub rip: u64,
    pub psc: *mut JitPscEnt,
}

const _: () = {
    assert!(core::mem::offset_of!(GIndSiteT, rip) == 0);
    assert!(core::mem::offset_of!(GIndSiteT, psc) == 8);
    assert!(core::mem::size_of::<GIndSiteT>() == 16);
    assert!(core::mem::align_of::<GIndSiteT>() == 8);
};

impl Default for GIndSiteT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:21547:8)[65536] g_ind_site` (src/jit.c:21547).
pub(super) static G_IND_SITE: crate::util::RacyCell<[GIndSiteT; 65536]> =
    // SAFETY: all-zero bytes are a valid `[GIndSiteT; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ind_site_slot` (src/jit.c:21548).
pub(super) fn ind_site_slot(rip: u64) -> usize {
    todo!("port ind_site_slot")
}

/// Port of C `ind_site_note` (src/jit.c:21552).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ind_site_note(rip: u64, psc: *mut JitPscEnt) {
    todo!("port ind_site_note")
}

/// Port of C `ind_site_find` (src/jit.c:21561).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ind_site_find(rip: u64) -> *mut JitPscEnt {
    todo!("port ind_site_find")
}

/// Port of C `emit_mono_call` (src/jit.c:21586).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mono_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    retaddr: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_mono_call")
}

/// Port of C `emit_indirect_call` (src/jit.c:21612).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_indirect_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    todo!("port emit_indirect_call")
}

/// Port of C `emit_slowcall` (src/jit.c:21725).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_slowcall(b: *mut A64Buf, insn: *const X86Insn, exit_sites: *mut *mut u32, n_exits: *mut i32) {
    todo!("port emit_slowcall")
}

/// C `int ocerz_jitstat`.
pub static JITSTAT: AtomicI32 = AtomicI32::new(0);

/// C `static _Atomic(unsigned long long) js_steps` (src/jit.c:21810).
pub(super) static JS_STEPS: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_hits` (src/jit.c:21810).
pub(super) static JS_HITS: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_misses` (src/jit.c:21810).
pub(super) static JS_MISSES: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_xlat` (src/jit.c:21811).
pub(super) static JS_XLAT: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_xlat_ok` (src/jit.c:21811).
pub(super) static JS_XLAT_OK: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_xlat_fail` (src/jit.c:21811).
pub(super) static JS_XLAT_FAIL: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_fail_decode0` (src/jit.c:21812).
pub(super) static JS_FAIL_DECODE0: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_fail_overflow` (src/jit.c:21812).
pub(super) static JS_FAIL_OVERFLOW: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_fail_alloc` (src/jit.c:21812).
pub(super) static JS_FAIL_ALLOC: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) js_decoded_insns` (src/jit.c:21813).
pub(super) static JS_DECODED_INSNS: crate::util::RacyCell</* _Atomic unsigned long long */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic unsigned long long */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t js_t0` (src/jit.c:21814).
pub(super) static JS_T0: AtomicU64 = AtomicU64::new(0);

/// C `JS_FTAB` (src/jit.c:21816).
pub(super) const JS_FTAB: u64 = 1u64 << 20u64;

/// C `JsFail` (jit.c:21817).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JsFail {
    pub rip: u64,
    pub n: u64,
    pub bytes: [u8; 8],
    pub reason: u32,
    pub nins: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(JsFail, rip) == 0);
    assert!(core::mem::offset_of!(JsFail, n) == 8);
    assert!(core::mem::offset_of!(JsFail, bytes) == 16);
    assert!(core::mem::offset_of!(JsFail, reason) == 24);
    assert!(core::mem::offset_of!(JsFail, nins) == 28);
    assert!(core::mem::size_of::<JsFail>() == 32);
    assert!(core::mem::align_of::<JsFail>() == 8);
};

impl Default for JsFail {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static JsFail[1048576] js_ftab` (src/jit.c:21819).
pub(super) static JS_FTAB_VAR: crate::util::RacyCell<[JsFail; 1048576]> =
    // SAFETY: all-zero bytes are a valid `[JsFail; 1048576]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned int js_ftab_used` (src/jit.c:21820).
pub(super) static JS_FTAB_USED: AtomicU32 = AtomicU32::new(0);

/// C `static unsigned int js_ftab_full` (src/jit.c:21820).
pub(super) static JS_FTAB_FULL: AtomicU32 = AtomicU32::new(0);

/// C `JSR_DECODE0` (src/jit.c).
pub(super) const JSR_DECODE0: i64 = 1;

/// C `JSR_OVERFLOW` (src/jit.c).
pub(super) const JSR_OVERFLOW: i64 = 2;

/// C `JSR_ALLOC` (src/jit.c).
pub(super) const JSR_ALLOC: i64 = 3;

/// Port of C `js_note_fail` (src/jit.c:21824).
pub(super) fn js_note_fail(rip: u64, reason: u32, nins: i32) {
    todo!("port js_note_fail")
}

/// Port of C `js_cmp` (src/jit.c:21850).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn js_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port js_cmp")
}

/// Port of C `js_report` (src/jit.c:21857).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn js_report(jit: *mut Jit, tag: *const c_char, with_ftab: i32) {
    todo!("port js_report")
}

/// C `CHAIN_BATCH_MAX` (src/jit.c:21893).
pub(super) const CHAIN_BATCH_MAX: u64 = 64u64;

/// C `static uint32_t *[64] g_chain_patched` (src/jit.c:21894).
pub(super) static G_CHAIN_PATCHED: crate::util::RacyCell<[*mut u32; 64]> =
    // SAFETY: all-zero bytes are a valid `[*mut u32; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_chain_npatched` (src/jit.c:21895).
pub(super) static G_CHAIN_NPATCHED: AtomicI32 = AtomicI32::new(0);

/// C `static int g_chain_batching` (src/jit.c:21896).
pub(super) static G_CHAIN_BATCHING: AtomicI32 = AtomicI32::new(0);

/// C `static int g_wx_hold` (src/jit.c:21903).
pub(super) static G_WX_HOLD: AtomicI32 = AtomicI32::new(0);

/// Port of C `jit_wx` (src/jit.c:21904).
pub(super) fn jit_wx(protect: i32) {
    todo!("port jit_wx")
}

/// Port of C `chain_batch_begin` (src/jit.c:21910).
pub(super) fn chain_batch_begin() {
    todo!("port chain_batch_begin")
}

/// Port of C `chain_sites_sync` (src/jit.c:21927).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn chain_sites_sync(sites: *const *mut u32, n: i32) {
    todo!("port chain_sites_sync")
}

/// Port of C `chain_sites_flush` (src/jit.c:21937).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn chain_sites_flush(sites: *const *mut u32, n: i32) {
    todo!("port chain_sites_flush")
}

/// C `SiteBatch` (jit.c:21953).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SiteBatch {
    pub site: [*mut u32; 64],
    pub n: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(SiteBatch, site) == 0);
    assert!(core::mem::offset_of!(SiteBatch, n) == 512);
    assert!(core::mem::size_of::<SiteBatch>() == 520);
    assert!(core::mem::align_of::<SiteBatch>() == 8);
};

impl Default for SiteBatch {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `site_batch_flush` (src/jit.c:21955).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn site_batch_flush(sb: *mut SiteBatch) {
    todo!("port site_batch_flush")
}

/// Port of C `site_batch_store` (src/jit.c:21961).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn site_batch_store(sb: *mut SiteBatch, site: *mut u32, w: u32) {
    todo!("port site_batch_store")
}

/// C `static uint32_t *[64] g_chain_defer` (src/jit.c:21969).
pub(super) static G_CHAIN_DEFER: crate::util::RacyCell<[*mut u32; 64]> =
    // SAFETY: all-zero bytes are a valid `[*mut u32; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_chain_ndefer` (src/jit.c:21970).
pub(super) static G_CHAIN_NDEFER: AtomicI32 = AtomicI32::new(0);

/// C `static int g_chain_cond` (src/jit.c:21971).
pub(super) static G_CHAIN_COND: AtomicI32 = AtomicI32::new(0);

/// Port of C `chain_batch_end` (src/jit.c:21973).
pub(super) fn chain_batch_end() {
    todo!("port chain_batch_end")
}

/// Port of C `chain_defer_flush` (src/jit.c:21983).
pub(super) fn chain_defer_flush() {
    todo!("port chain_defer_flush")
}

/// Port of C `chain_sync_with_defer` (src/jit.c:21989).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn chain_sync_with_defer(code: *const u32, bytes: usize) {
    todo!("port chain_sync_with_defer")
}

/// Port of C `chain_cond_short` (src/jit.c:22005).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn chain_cond_short(cond_site: *mut u32, dst: *mut c_void) {
    todo!("port chain_cond_short")
}

/// Port of C `chaincheck` (src/jit.c:22033).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn chaincheck(what: *const c_char, dst: *const c_void) {
    todo!("port chaincheck")
}

/// C `VENEER_WINDOW_BYTES` (src/jit.c:22042).
pub(super) const VENEER_WINDOW_BYTES: u64 = 64u64 << 20u64;

/// C `VENEER_POOL_BYTES` (src/jit.c:22043).
pub(super) const VENEER_POOL_BYTES: u64 = 256u64 << 10u64;

/// C `VENEER_BYTES` (src/jit.c:22044).
pub(super) const VENEER_BYTES: u64 = 16u64;

// TODO(port): C macro VENEER_REACH = ( ( ptrdiff_t ) ( 120u << 20 ) ) (src/jit.c:22045)

/// C `ALIGN_ARM_BYTES` (src/jit.c:22046).
pub(super) const ALIGN_ARM_BYTES: u64 = 512u64;

/// Port of C `veneer_pool_check` (src/jit.c:22048).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn veneer_pool_check(jit: *mut Jit) {
    todo!("port veneer_pool_check")
}
