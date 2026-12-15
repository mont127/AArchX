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

/// Port of C `jit_code_bytes` (src/jit.c:885): the arena's size, from OCERZ_JIT_CODE_KB (rounded up to a page) or
/// OCERZ_JIT_CODE_MB, 1 GB otherwise.
pub(super) fn jit_code_bytes() -> usize {
    let ul = |e: &core::ffi::CStr| {
        // SAFETY: strtoul(3) on a NUL-terminated string.
        unsafe { libc::strtoul(e.as_ptr(), core::ptr::null_mut(), 0) }
    };
    if let Some(kb) = getenv(c"OCERZ_JIT_CODE_KB") {
        let v = ul(kb);
        if v != 0 {
            // SAFETY: sysconf(3).
            let pg = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
            let bytes = ((v as usize) << 10) + pg - 1;
            return bytes - bytes % pg;
        }
    }
    let mb = getenv(c"OCERZ_JIT_CODE_MB").map_or(0, ul);
    if mb != 0 {
        (mb as usize) << 20
    } else {
        JIT_CODE_BYTES_DEFAULT as usize
    }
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

/// Port of C `sr_kbit` (src/jit.c:912): the key bit of the memory model this thread translates for.
pub(super) fn sr_kbit() -> u64 {
    if G_SR.load(Relaxed) != 0 { T_SR_KBIT.get() } else { 0 }
}

/// Port of C `jit_key_m` (src/jit.c:913).
pub(super) fn jit_key_m(rip: u64, mode32: i32, kbit: u64) -> u64 {
    (if mode32 != 0 { rip | JIT_KEY_M32 } else { rip }) | kbit
}

/// Port of C `jit_key` (src/jit.c:917): a block's cache key, its rip with its mode.
pub(super) fn jit_key(rip: u64, mode32: i32) -> u64 {
    jit_key_m(rip, mode32, sr_kbit())
}

/// Port of C `jit_key_rip` (src/jit.c:921).
pub(super) fn jit_key_rip(key: u64) -> u64 {
    key & !(JIT_KEY_M32 | JIT_KEY_PLAIN)
}

/// Port of C `jit_key_mode32` (src/jit.c:922).
pub(super) fn jit_key_mode32(key: u64) -> i32 {
    (key >> 63) as i32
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

/// Port of C `cont_promote_n` (src/jit.c:973): OCERZ_CONT_PROMOTE, the runs of a placed continuation after which
/// it is translated on its own.
pub(super) fn cont_promote_n() -> u32 {
    cached!(u32, {
        let n = getenv(c"OCERZ_CONT_PROMOTE").map_or(0, |e| {
            // SAFETY: strtoul(3) on a NUL-terminated string.
            unsafe { libc::strtoul(e.as_ptr(), core::ptr::null_mut(), 0) }
        });
        if n != 0 { n as u32 } else { CONT_PROMOTE as u32 }
    })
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

/// C `struct JitOslowMap` (src/jit.c:1000): the instructions whose out-of-line ordered arm a code range is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct JitOslowMap {
    pub lo: u32,
    pub hi: u32,
    pub idx: i32,
}

/// C `struct JitPushElide` (src/jit.c:1014): a call whose return-address push was elided, from the call at `ci` to
/// the return at `rj`, with the address it would have pushed.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct JitPushElide {
    pub ci: i32,
    pub rj: i32,
    pub ra: u64,
    pub lazy: i32,
}

/// C `struct JitPromo` (src/jit.c:1016).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct JitPromo {
    pub pi: i32,
    pub qi: i32,
    pub hreg: u8,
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
    pub oslow: *mut JitOslowMap,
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
    pub pushelide: *mut JitPushElide,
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
/// `b` valid.
pub(super) unsafe fn blk_rip(b: *const JitBlock) -> u64 {
    // SAFETY: per the contract.
    jit_key_rip(unsafe { (*b).key })
}

/// Port of C `blk_mode32` (src/jit.c:1067).
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn blk_mode32(b: *const JitBlock) -> i32 {
    // SAFETY: per the contract.
    jit_key_mode32(unsafe { (*b).key })
}

/// Port of C `blk_tkey` (src/jit.c:1069): the key a block's own edge to rip has: its mode, not the mode of
/// whichever thread looks.
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn blk_tkey(b: *const JitBlock, rip: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe { jit_key_m(rip, blk_mode32(b), (*b).key & JIT_KEY_PLAIN) }
}

/// Port of C `blk_insn_rip` (src/jit.c:1070).
///
/// # Safety
///
/// `b` valid, `i` one of its instructions.
pub(super) unsafe fn blk_insn_rip(b: *const JitBlock, i: i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let b = &*b;
        if b.insns.is_null() {
            (*b.iref.add(i as usize)).rip
        } else {
            (*b.insns.add(i as usize)).rip
        }
    }
}

/// Port of C `blk_insn_len` (src/jit.c:1071).
///
/// # Safety
///
/// `b` valid, `i` one of its instructions.
pub(super) unsafe fn blk_insn_len(b: *const JitBlock, i: i32) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let b = &*b;
        if b.insns.is_null() {
            u32::from((*b.iref.add(i as usize)).len)
        } else {
            u32::from((*b.insns.add(i as usize)).len)
        }
    }
}

/// Port of C `blk_insn_op` (src/jit.c:1072).
///
/// # Safety
///
/// `b` valid, `i` one of its instructions.
pub(super) unsafe fn blk_insn_op(b: *const JitBlock, i: i32) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let b = &*b;
        if b.insns.is_null() {
            u32::from((*b.iref.add(i as usize)).op)
        } else {
            u32::from((*b.insns.add(i as usize)).op)
        }
    }
}

/// Port of C `blk_insn_full` (src/jit.c:1073): an instruction in full, when the block kept it.
///
/// # Safety
///
/// `b` valid, `i` one of its instructions.
pub(super) unsafe fn blk_insn_full(b: *const JitBlock, i: i32) -> *const X86Insn {
    // SAFETY: per the contract.
    unsafe {
        let b = &*b;
        if !b.insns.is_null() {
            return b.insns.add(i as usize);
        }
        let k = (*b.iref.add(i as usize)).keep;
        if k != 0 {
            b.kept.add(usize::from(k) - 1)
        } else {
            core::ptr::null()
        }
    }
}

/// Port of C `blk_is_cont` (src/jit.c:1087): a placed continuation (pro_w, not lay->caller: the caller frees lay,
/// and teardown can destroy it before the copy).
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn blk_is_cont(b: *const JitBlock) -> i32 {
    // SAFETY: per the contract.
    unsafe { i32::from(!(*b).lay.is_null() && (*b).pro_w != 0) }
}

/// Port of C `blk_base` (src/jit.c:1095): where a block's offsets count from: a split block's body, a placed
/// continuation's reservation, or its code.
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn blk_base(b: *const JitBlock) -> *const u32 {
    // SAFETY: per the contract.
    unsafe {
        let r = &*b;
        if !r.hot.is_null() {
            r.hot
        } else if blk_is_cont(b) != 0 {
            (*r.lay).h
        } else {
            blk_code(r)
        }
    }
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

/// Port of C `blk_ranges` (src/jit.c:1100): the one or two runs of words a block owns.
///
/// # Safety
///
/// `b` valid; `out` has room for two.
pub(super) unsafe fn blk_ranges(b: *const JitBlock, out: *mut CodeRange) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let b = &*b;
        let c = blk_code(b);
        let out = core::slice::from_raw_parts_mut(out, 2);
        if c.is_null() {
            return 0;
        }
        let r = |lo: *const u32, hi: *const u32| CodeRange { lo, hi };
        if !b.hot.is_null() {
            out[0] = r(b.hot, b.hot.add(b.hot_w as usize));
            out[1] = r(c, c.add(b.cold_w as usize));
            return 2;
        }
        let l = b.lay;
        if l.is_null() {
            out[0] = r(c, c.add(b.code_words as usize));
            return 1;
        }
        let h = (*l).h;
        if b.pro_w != 0 {
            out[0] = r(h, h.add(b.code_words as usize));
            out[1] = r(c, c.add(usize::from(b.pro_w)));
            return 2;
        }
        out[0] = r(c, h);
        out[1] = r(h.add((*l).r as usize), c.add(b.code_words as usize));
        2
    }
}

/// Port of C `blk_has_pc` (src/jit.c:1120).
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn blk_has_pc(b: *const JitBlock, p: *const u32) -> i32 {
    let mut r = [CodeRange {
        lo: core::ptr::null(),
        hi: core::ptr::null(),
    }; 2];
    // SAFETY: per the contract; `r` has room for two.
    let n = unsafe { blk_ranges(b, r.as_mut_ptr()) };
    i32::from(r[..n as usize].iter().any(|r| p >= r.lo && p < r.hi))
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

/// Port of C `jit_plain_now` (src/jit.c:1187): the memory model a translation made now follows: the thread's under
/// the single runner, else the process's.
///
/// # Safety
///
/// `jit` valid.
pub(super) unsafe fn jit_plain_now(jit: *const Jit) -> i32 {
    if G_SR.load(Relaxed) != 0 {
        i32::from(T_SR_KBIT.get() != 0)
    } else {
        // SAFETY: per the contract.
        unsafe { (*jit).plain_mem }
    }
}

/// Port of C `jit_dstub_slot` (src/jit.c:1188).
///
/// # Safety
///
/// `jit` valid.
pub(super) unsafe fn jit_dstub_slot(jit: *mut Jit, mode32: i32, plain: i32) -> *mut *mut u32 {
    // SAFETY: per the contract.
    unsafe {
        match (plain != 0, mode32 != 0) {
            (true, true) => &raw mut (*jit).dispatch_stub32_p,
            (true, false) => &raw mut (*jit).dispatch_stub_p,
            (false, true) => &raw mut (*jit).dispatch_stub32,
            (false, false) => &raw mut (*jit).dispatch_stub,
        }
    }
}

/// C `int ocerz_perfstat`.
pub static PERFSTAT: AtomicI32 = AtomicI32::new(-1);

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
pub(super) static G_PE_REAL: crate::util::RacyCell<[JitPushElide; 48]> =
    // SAFETY: all-zero bytes are a valid `[JitPushElide; 48]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_pe_real` (src/jit.c:1240).
pub(super) static G_N_PE_REAL: AtomicI32 = AtomicI32::new(0);

/// C `static struct JitPromo[48] g_promo_real` (src/jit.c:1241).
pub(super) static G_PROMO_REAL: crate::util::RacyCell<[JitPromo; 48]> =
    // SAFETY: all-zero bytes are a valid `[JitPromo; 48]`, as for the C static.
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

/// C `static int g_nzcv_from` (src/jit.c:1265).
pub(super) static G_NZCV_FROM: AtomicI32 = AtomicI32::new(-1);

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

/// Port of C `hw_tso_ordered` (src/jit.c:1282): the ordered model's loads and stores are ordered by the processor
/// (hardware TSO, see "memory ordering").
pub(super) fn hw_tso_ordered() -> i32 {
    i32::from(G_PLAIN_MEM.load(Relaxed) == 0 && crate::cpu::HWTSO_ON.load(Relaxed) != 0)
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
    let (lo, hi) = (G_TC_RLO.load(Relaxed), G_TC_RHI.load(Relaxed));
    if v.wrapping_sub(lo) < hi.wrapping_sub(lo) {
        v.wrapping_add(G_TC_RD.load(Relaxed))
    } else {
        v
    }
}

/// Port of C `tc_in_img` (src/jit.c:1308).
pub(super) fn tc_in_img(v: u64) -> i32 {
    let (lo, hi) = (G_TC_IMG_LO.load(Relaxed), G_TC_IMG_HI.load(Relaxed));
    i32::from(v.wrapping_sub(lo) < hi.wrapping_sub(lo))
}

/// Port of C `emit_const_lit` (src/jit.c:1313): a 64-bit constant that takes three or four instructions to build
/// is one load from the block's literal pool.
///
/// # Safety
///
/// `b` a valid emission buffer; called under the JIT lock.
pub(super) unsafe fn emit_const_lit(b: *mut A64Buf, rd: i32, v: u64) {
    use crate::a64emit::{A64_RELOC_HI, A64_RELOC_LO, a64_emit32, a64_label, a64_mov_imm64};
    let parts = (0..4).filter(|k| (v >> (16 * k)) & 0xffff != 0).count();
    let off = env_set!(c"OCERZ_NO_CONST_LIT");
    let (lo, hi) = (A64_RELOC_LO.load(Relaxed), A64_RELOC_HI.load(Relaxed));
    let img = v.wrapping_sub(lo) < hi.wrapping_sub(lo);
    let n = G_N_RASLIT.load(Relaxed);
    // SAFETY: per the contract; the literal table is the translation's, under the lock.
    unsafe {
        if (parts < 3 && !img) || n as usize >= RASLIT_MAX as usize || off {
            a64_mov_imm64(b, rd, v);
            return;
        }
        let l = &mut (&mut *G_RASLIT.get())[n as usize];
        l.site = a64_label(b);
        l.retaddr = v;
        l.kind = 1;
        l.tcr = if img { TCR_IMG as i32 } else { 0 };
        l.rt = rd;
        G_N_RASLIT.store(n + 1, Relaxed);
        a64_emit32(b, 0x5800_0000 | (rd & 31) as u32);
    }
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

/// Port of C `tc_note` (src/jit.c:1342): a word the translation cache must relocate when it loads the block.
///
/// # Safety
///
/// `at` within the block being translated; called under the JIT lock.
pub(super) unsafe fn tc_note(at: *const u32, kind: i32, form: i32, arg: u64) {
    let entry = G_TC_ENTRY.load(Relaxed);
    if G_TC_ON.load(Relaxed) == 0 || entry.is_null() {
        return;
    }
    let n = G_TC_NREL.load(Relaxed);
    if n as usize >= TC_RELOC_MAX as usize {
        G_TC_BAD.store(1, Relaxed);
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let r = &mut (&mut *G_TC_REL.get())[n as usize];
        r.off = at.offset_from(entry) as u32;
        r.kind = kind as u8;
        r.form = form as u8;
        r.arg = arg;
    }
    G_TC_NREL.store(n + 1, Relaxed);
}

/// Port of C `tc_imm64` (src/jit.c:1353).
///
/// # Safety
///
/// `b` a valid emission buffer; called under the JIT lock.
pub(super) unsafe fn tc_imm64(b: *mut A64Buf, rd: i32, kind: i32, arg: u64, value: u64) {
    // SAFETY: per the contract.
    unsafe {
        if G_TC_ON.load(Relaxed) == 0 {
            crate::a64emit::a64_mov_imm64(b, rd, value);
            return;
        }
        tc_note((*b).p, kind, 0, arg);
        emit_imm64_wide(b, rd, value);
    }
}

/// Port of C `tc_img_imm` (src/jit.c:1365).
///
/// # Safety
///
/// `b` a valid emission buffer; called under the JIT lock.
pub(super) unsafe fn tc_img_imm(b: *mut A64Buf, rd: i32, value: u64) {
    // SAFETY: per the contract.
    unsafe {
        tc_note(
            (*b).p,
            TCR_IMG as i32,
            0,
            value.wrapping_sub(crate::a64emit::A64_RELOC_LO.load(Relaxed)),
        );
        emit_imm64_wide(b, rd, value);
    }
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

/// Port of C `jit_decode` (src/jit.c:1386): an instruction decoded for translation, its bytes recorded for the
/// translation cache.  In 32-bit mode the dyld API page decodes as the m32 trap's `jmp [slot]`.
///
/// # Safety
///
/// `out` writable; `pc` guest code; called under the JIT lock.
pub(super) unsafe fn jit_decode(pc: u64, out: *mut X86Insn, mode32: i32) -> i32 {
    use crate::dyldapi::{DYLDAPI_HI, DYLDAPI_LO};
    // SAFETY: per the contract.
    unsafe {
        if mode32 != 0 && pc.wrapping_sub(DYLDAPI_LO) < DYLDAPI_HI - DYLDAPI_LO {
            let slot = if crate::m32::M32_ACTIVE.load(Relaxed) != 0 {
                crate::m32_bridge::m32_trap_slot(pc)
            } else {
                0
            };
            if slot == 0 {
                return crate::types::EUNSUP;
            }
            let s = slot.to_le_bytes();
            let stub = [0xff, 0x25, s[0], s[1], s[2], s[3]];
            // nothing in guest memory to cache it by
            G_TC_BAD.store(1, Relaxed);
            return crate::decode::decode_mode(stub.as_ptr(), stub.len(), pc, out, 1);
        }
        let code = crate::mem::ocerz_g2h(pc).cast::<u8>().cast_const();
        let rc = crate::decode::decode_mode(code, 15, pc, out, mode32);
        if rc == crate::types::OK && G_TC_REC.load(Relaxed) != 0 {
            let len = u32::from((*out).len);
            let dlog = &mut *G_TC_DLOG.get();
            let bytes = &mut *G_TC_DBYTES.get();
            let ndlog = G_TC_NDLOG.load(Relaxed);
            let nbytes = G_TC_NBYTES.load(Relaxed);
            let last = ndlog - 1;
            let src = core::slice::from_raw_parts(code, len as usize);
            if last >= G_TC_DBAR.load(Relaxed)
                && dlog[last as usize].pc + u64::from(dlog[last as usize].len) == pc
                && dlog[last as usize].at + dlog[last as usize].len == nbytes
                && nbytes + len <= TC_DBYTES_MAX as u32
            {
                bytes[nbytes as usize..(nbytes + len) as usize].copy_from_slice(src);
                dlog[last as usize].len += len;
                G_TC_NBYTES.store(nbytes + len, Relaxed);
            } else if (ndlog as usize) < TC_DLOG_MAX as usize && nbytes + len <= TC_DBYTES_MAX as u32 {
                dlog[ndlog as usize] = GTcDlogT { pc, at: nbytes, len };
                bytes[nbytes as usize..(nbytes + len) as usize].copy_from_slice(src);
                G_TC_NDLOG.store(ndlog + 1, Relaxed);
                G_TC_NBYTES.store(nbytes + len, Relaxed);
            } else {
                G_TC_BAD.store(1, Relaxed);
            }
        }
        rc
    }
}

/// C `static uint64_t * g_tc_noload` (src/jit.c:1419).
pub(super) static G_TC_NOLOAD: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_tc_noload_cap` (src/jit.c:1420).
pub(super) static G_TC_NOLOAD_CAP: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_tc_noload_n` (src/jit.c:1420).
pub(super) static G_TC_NOLOAD_N: AtomicUsize = AtomicUsize::new(0);

/// Port of C `tc_noload_has` (src/jit.c:1421): a key the translation cache must not load (its record was found
/// stale this run).
pub(super) fn tc_noload_has(key: u64) -> i32 {
    if G_TC_NOLOAD_N.load(Relaxed) == 0 {
        return 0;
    }
    let cap = G_TC_NOLOAD_CAP.load(Relaxed);
    let t = G_TC_NOLOAD.load(Relaxed);
    let mut i = noload_slot(key, cap);
    // SAFETY: the table holds `cap` words, under the JIT lock.
    unsafe {
        while *t.add(i) != 0 {
            if *t.add(i) == key {
                return 1;
            }
            i = (i + 1) & (cap - 1);
        }
    }
    0
}

/// Port of C `tc_noload_add` (src/jit.c:1431).
pub(super) fn tc_noload_add(key: u64) {
    if key == 0 || crate::tcache::tcache_mode() != crate::tcache::TC_ON as i32 || tc_noload_has(key) != 0 {
        return;
    }
    let n = G_TC_NOLOAD_N.load(Relaxed);
    let mut cap = G_TC_NOLOAD_CAP.load(Relaxed);
    // SAFETY: the table holds `cap` words, under the JIT lock; the new one is calloc'd.
    unsafe {
        if 2 * (n + 1) > cap {
            let ncap = if cap != 0 { cap * 2 } else { 4096 };
            let nv: *mut u64 = libc::calloc(ncap, 8).cast();
            if nv.is_null() {
                return;
            }
            let old = G_TC_NOLOAD.load(Relaxed);
            for k in 0..cap {
                let v = *old.add(k);
                if v == 0 {
                    continue;
                }
                let mut i = noload_slot(v, ncap);
                while *nv.add(i) != 0 {
                    i = (i + 1) & (ncap - 1);
                }
                *nv.add(i) = v;
            }
            libc::free(old.cast());
            G_TC_NOLOAD.store(nv, Relaxed);
            G_TC_NOLOAD_CAP.store(ncap, Relaxed);
            cap = ncap;
        }
        let t = G_TC_NOLOAD.load(Relaxed);
        let mut i = noload_slot(key, cap);
        while *t.add(i) != 0 {
            i = (i + 1) & (cap - 1);
        }
        *t.add(i) = key;
    }
    G_TC_NOLOAD_N.store(n + 1, Relaxed);
}

/// Port of C `psc_alloc` (src/jit.c:1456): a site's table of PSC_N predicted targets, from 4 MB pools.
///
/// # Safety
///
/// Called under the JIT lock.
pub(super) unsafe fn psc_alloc() -> *mut JitPscEnt {
    let n = PSC_N as usize;
    // SAFETY: per the contract; the pool is mmap'd and the table list realloc'd.
    unsafe {
        if G_PSC_USED.load(Relaxed) + n > G_PSC_CAP.load(Relaxed) {
            let bytes = 1usize << 22;
            let p = libc::mmap(
                core::ptr::null_mut(),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_ANON | libc::MAP_PRIVATE,
                -1,
                0,
            );
            if p == libc::MAP_FAILED {
                return core::ptr::null_mut();
            }
            G_PSC_POOL.store(p.cast(), Relaxed);
            G_PSC_USED.store(0, Relaxed);
            G_PSC_CAP.store(bytes / size_of::<JitPscEnt>(), Relaxed);
        }
        let used = G_PSC_USED.load(Relaxed);
        let t = G_PSC_POOL.load(Relaxed).add(used);
        G_PSC_USED.store(used + n, Relaxed);
        for k in 0..n {
            (*t.add(k)).rip = PSC_EMPTY_RIP;
        }
        let (nt, cap) = (G_N_PSC_TABLES.load(Relaxed), G_CAP_PSC_TABLES.load(Relaxed));
        if nt == cap {
            let ncap = if cap != 0 { cap * 2 } else { 1024 };
            let nv: *mut *mut JitPscEnt =
                libc::realloc(G_PSC_TABLES.load(Relaxed).cast(), ncap * size_of::<usize>()).cast();
            if !nv.is_null() {
                G_PSC_TABLES.store(nv, Relaxed);
                G_CAP_PSC_TABLES.store(ncap, Relaxed);
            }
        }
        if nt < G_CAP_PSC_TABLES.load(Relaxed) {
            *G_PSC_TABLES.load(Relaxed).add(nt) = t;
            G_N_PSC_TABLES.store(nt + 1, Relaxed);
        }
        t
    }
}

/// Port of C `psc_clear_all` (src/jit.c:1476).
pub(super) fn psc_clear_all() {
    let tables = G_PSC_TABLES.load(Relaxed);
    for i in 0..G_N_PSC_TABLES.load(Relaxed) {
        for k in 0..PSC_N as usize {
            // SAFETY: each table holds PSC_N entries; other threads read them atomically.
            unsafe {
                let e = (*tables.add(i)).add(k);
                atomic_u64(&raw mut (*e).rip).store(PSC_EMPTY_RIP, Release);
                atomic_ptr(&raw mut (*e).body).store(core::ptr::null_mut(), Release);
            }
        }
    }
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
/// Called under the JIT lock.
pub(super) unsafe fn ras_cell_register(cell: *mut *mut c_void) {
    let (n, cap) = (G_N_RAS_CELLS.load(Relaxed), G_CAP_RAS_CELLS.load(Relaxed));
    // SAFETY: per the contract.
    unsafe {
        if n == cap {
            let ncap = if cap != 0 { cap * 2 } else { 1024 };
            let nv: *mut *mut *mut c_void =
                libc::realloc(G_RAS_CELLS.load(Relaxed).cast(), ncap * size_of::<usize>()).cast();
            if nv.is_null() {
                return;
            }
            G_RAS_CELLS.store(nv, Relaxed);
            G_CAP_RAS_CELLS.store(ncap, Relaxed);
        }
        *G_RAS_CELLS.load(Relaxed).add(n) = cell;
    }
    G_N_RAS_CELLS.store(n + 1, Relaxed);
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

/// Port of C `split_island` (src/jit.c:1580): a test-bit branch of the body that cannot reach its target among
/// the cold words goes to a word at the top of its window that can (a64_tbz_island).  The body is complete by
/// then: its branches are aimed while the tail is emitted, and the islands come down towards it.
///
/// # Safety
///
/// Called under the JIT lock while a split block is emitted.
pub(super) unsafe fn split_island(at: *mut u32, target: *mut u32) -> *mut u32 {
    let (floor, stop, body) = (
        G_ISL_FLOOR.load(Relaxed),
        G_HOT_STOP.load(Relaxed),
        G_HOT_BODY.load(Relaxed),
    );
    let null = core::ptr::null_mut();
    if G_SPLIT.load(Relaxed) == 0
        || G_SPLIT_HOT.load(Relaxed) != 0
        || stop.is_null()
        || floor.is_null()
        || floor.wrapping_sub(1) < stop
        || at < body
        || at >= stop
    {
        return null;
    }
    let island = floor.wrapping_sub(1);
    // SAFETY: both are in the window being filled.
    let (near, far) = unsafe { (island.offset_from(at), target.offset_from(island)) };
    if near > (1 << 13) - 1 || far < -(1 << 25) || far > (1 << 25) - 1 {
        return null;
    }
    // SAFETY: the island is a word of the window, writable while translating.
    unsafe { *island = 0x1400_0000 | (far as u32 & 0x03ff_ffff) };
    G_ISL_FLOOR.store(island, Relaxed);
    island
}

/// Port of C `split_go_cold` (src/jit.c:1595): the rest of what is emitted for this block is cold.  A terminal
/// instruction calls it after its last hot word.
///
/// # Safety
///
/// `b` the buffer being emitted; called under the JIT lock.
pub(super) unsafe fn split_go_cold(b: *mut A64Buf) {
    if G_SPLIT_HOT.load(Relaxed) == 0 {
        return;
    }
    G_SPLIT_HOT.store(0, Relaxed);
    // SAFETY: per the contract.
    unsafe {
        G_HOT_STOP.store((*b).p, Relaxed);
        let at = G_COLD_AT.load(Relaxed);
        (*b).start = at;
        (*b).p = at;
        (*b).end = G_COLD_END.load(Relaxed);
    }
}

/// Port of C `hot_split_on` (src/jit.c:1604): OCERZ_SPLIT>=1.
pub(super) fn hot_split_on() -> i32 {
    cached!(
        i32,
        i32::from(getenv(c"OCERZ_SPLIT").is_some_and(|e| crate::util::atoi(e) >= 1))
    )
}

/// Port of C `fn_fill_on` (src/jit.c:1610): OCERZ_SPLIT>=2.
pub(super) fn fn_fill_on() -> i32 {
    cached!(
        i32,
        i32::from(getenv(c"OCERZ_SPLIT").is_some_and(|e| crate::util::atoi(e) >= 2))
    )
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
    i32::from(env_set!(c"OCERZ_NO_FLIP"))
}

/// Port of C `flip_find` (src/jit.c:1647): a conditional branch's slot in the flip table, made when `insert`.
pub(super) fn flip_find(rip: u64, insert: i32) -> i32 {
    // SAFETY: the table is the JIT's, under its lock.
    let t = unsafe { &mut *G_FLIP.get() };
    let n = FLIP_N as usize;
    let mut h = (rip.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as usize & (n - 1);
    for _ in 0..64 {
        if t[h].rip == rip {
            return h as i32;
        }
        if t[h].rip == 0 {
            if insert == 0 {
                return -1;
            }
            t[h] = GFlipT {
                rip,
                state: FLIP_NONE as u8,
            };
            return h as i32;
        }
        h = (h + 1) & (n - 1);
    }
    -1
}

/// Port of C `flip_state` (src/jit.c:1660).
pub(super) fn flip_state(rip: u64) -> i32 {
    let i = flip_find(rip, 0);
    if i < 0 {
        return FLIP_NONE as i32;
    }
    // SAFETY: the table is the JIT's, under its lock.
    i32::from(unsafe { (&*G_FLIP.get())[i as usize].state })
}

/// Port of C `superblock_enabled` (src/jit.c:1665).
pub(super) fn superblock_enabled() -> i32 {
    i32::from(!env_set!(c"OCERZ_NO_SUPERBLOCK"))
}

/// Port of C `jcc_flip_wanted` (src/jit.c:1671): OCERZ_FLIP_JCC lists branches to translate inverted; otherwise
/// the probe's verdict.
pub(super) fn jcc_flip_wanted(jcc_rip: u64) -> i32 {
    static RIPS: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    let rips = RIPS.get_or_init(|| {
        let mut v = Vec::new();
        if let Some(e) = getenv(c"OCERZ_FLIP_JCC") {
            let mut p = e.as_ptr();
            // SAFETY: strtoull(3) walking the NUL-terminated value.
            unsafe {
                while *p != 0 && v.len() < 32 {
                    let mut end: *mut c_char = core::ptr::null_mut();
                    let x = libc::strtoull(p, &raw mut end, 0);
                    if end.cast_const() == p {
                        break;
                    }
                    v.push(x);
                    p = if *end == b',' as c_char { end.add(1) } else { end };
                }
            }
        }
        v
    });
    if rips.contains(&jcc_rip) {
        return 1;
    }
    i32::from(flip_state(jcc_rip) == FLIP_DECIDED_INV as i32)
}

/// Port of C `superblock_back_enabled` (src/jit.c:1691).
pub(super) fn superblock_back_enabled() -> i32 {
    i32::from(!env_set!(c"OCERZ_NO_SB_BACK"))
}

/// C `static uint32_t[256] g_push_fix` (src/jit.c:1697).
pub(super) static G_PUSH_FIX: crate::util::RacyCell<[u32; 256]> =
    // SAFETY: all-zero bytes are a valid `[u32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_push_fix` (src/jit.c:1698).
pub(super) static G_N_PUSH_FIX: AtomicI32 = AtomicI32::new(0);

/// C `static int32_t g_rsp_pend` (src/jit.c:1709).
pub(super) static G_RSP_PEND: AtomicI32 = AtomicI32::new(0);

/// C `static int g_lazy_end` (src/jit.c:1710).
pub(super) static G_LAZY_END: AtomicI32 = AtomicI32::new(-1);

/// C `static uint8_t[256] g_lazy_root` (src/jit.c:1711).
pub(super) static G_LAZY_ROOT: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `emit_add_simm` (src/jit.c:1712).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_add_simm(b: *mut A64Buf, rd: i32, rn: i32, v: i32) {
    // SAFETY: per the contract.
    unsafe {
        if v >= 0 {
            crate::a64emit::a64_add_imm(b, 1, rd, rn, v as u32);
        } else {
            crate::a64emit::a64_sub_imm(b, 1, rd, rn, v.unsigned_abs());
        }
    }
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

/// Port of C `cp_marked` (src/jit.c:1729): a block marked as touching the commpage.  A set that holds nothing is
/// not read: each lookup would touch a random word of its 2 MB table.
pub(super) fn cp_marked(key: u64) -> i32 {
    if key == 0 || G_CP_N.load(Relaxed) == 0 {
        return 0;
    }
    // SAFETY: marks are written under the JIT lock; a racing read sees a key or zero, as in C.
    i32::from(mark_has(unsafe { &*G_CP_MARKS.get() }, key))
}

/// Port of C `cp_mark` (src/jit.c:1740).
pub(super) fn cp_mark(key: u64) {
    if key == 0 {
        return;
    }
    // SAFETY: written under the JIT lock.
    if mark_put(unsafe { &mut *G_CP_MARKS.get() }, key) == Some(true) {
        G_CP_N.fetch_add(1, Relaxed);
    }
}

/// Port of C `mem_guard_needed` (src/jit.c:1750).
pub(super) fn mem_guard_needed() -> i32 {
    i32::from(crate::mem::LOW_BASE.load(Relaxed) != 0 || G_CP_GUARD.load(Relaxed) != 0)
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

/// Port of C `ls_region` (src/jit.c:1789): the 16 MB of code `rip` is in, hashed into g_ls_region.
pub(super) fn ls_region(rip: u64) -> u32 {
    ((rip >> 24).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as u32
}

/// Port of C `lowspec_code` (src/jit.c:1790): code that may be given the orr alone for its guards (see "an orr
/// for a guard").
pub(super) fn lowspec_code(rip: u64) -> i32 {
    if rip >= crate::mem::LOW_LIMIT && rip & crate::mem::LOW_BASE.load(Relaxed) == 0 {
        return 0;
    }
    // SAFETY: the counts are bumped under the JIT lock; a racing read is a hint.
    i32::from(u64::from(unsafe { (&*G_LS_REGION.get())[ls_region(rip) as usize] }) < LS_REGION_MAX)
}

/// Port of C `ls_has` (src/jit.c:1796).
pub(super) fn ls_has(key: u64) -> i32 {
    if G_LS_FULL.load(Relaxed) != 0 {
        return 1;
    }
    let t = ls_words();
    let mut i = mark_slot(key);
    for _ in 0..t.len() {
        let v = t[i].load(Relaxed);
        if v == key {
            return 1;
        }
        if v == 0 {
            return 0;
        }
        i = (i + 1) & (t.len() - 1);
    }
    0
}

/// Port of C `ls_add` (src/jit.c:1807).
pub(super) fn ls_add(key: u64) {
    let t = ls_words();
    let mut i = mark_slot(key);
    for _ in 0..t.len() / 2 {
        let v = t[i].load(Relaxed);
        if v == key {
            return;
        }
        if v == 0 && t[i].compare_exchange(0, key, Relaxed, Relaxed).is_ok() {
            return;
        }
        i = (i + 1) & (t.len() - 1);
    }
    G_LS_FULL.store(1, Relaxed);
}

/// Port of C `lowspec_insn` (src/jit.c:1818): an access of the instruction being translated may take the orr
/// alone.
///
/// # Safety
///
/// `insn` null or an instruction of the block being translated; called under the JIT lock.
pub(super) unsafe fn lowspec_insn(insn: *const X86Insn) -> i32 {
    let cur = G_CUR_INSNS.load(Relaxed).cast_const();
    if G_LOWSPEC.load(Relaxed) == 0 || insn.is_null() || cur.is_null() || insn < cur {
        return 0;
    }
    // SAFETY: both point into the block's instruction array.
    let k = unsafe { insn.offset_from(cur) };
    if k >= G_CUR_INSNS_N.load(Relaxed) as isize || k >= JIT_MAX_BLOCK_INSNS as isize {
        return 0;
    }
    // a fault at it must leave the right flags (build_fault_flag_recipes): the rest of the block runs from them
    if ff_exact_at(k as i32) == 0 {
        G_LS_INEXACT.fetch_add(1, Relaxed);
        return 0;
    }
    // SAFETY: per the contract.
    if ls_has(unsafe { (*insn).rip }) != 0 {
        G_LS_MARKED.fetch_add(1, Relaxed);
        G_TC_LEARNED.store(1, Relaxed);
        return 0;
    }
    1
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

/// C `LOW_DELTA_OFF` (src/jit.c:1852): the offset of the cpu's `low_stack_delta`, which translated code addresses off x20.
pub(super) const LOW_DELTA_OFF: u32 = core::mem::offset_of!(Cpu, low_stack_delta) as u32;

/// Port of C `lowptr_on` (src/jit.c:1856): the Wine layout keeps rsp as a host pointer, unless
/// OCERZ_NO_LOW_STACK_PTR.
pub(super) fn lowptr_on() -> i32 {
    i32::from(!env_set!(c"OCERZ_NO_LOW_STACK_PTR"))
}

/// Port of C `stack_plain_ok` (src/jit.c:1864): stack accesses stay plain in ordered code, unless
/// OCERZ_TSO_STRICT.
pub(super) fn stack_plain_ok() -> i32 {
    i32::from(!env_set!(c"OCERZ_TSO_STRICT"))
}

/// C `AL_MARK_SIZE` (src/jit.c:1870).
pub(super) const AL_MARK_SIZE: u64 = 1u64 << 18u64;

/// C `static uint64_t[262144] g_al_marks` (src/jit.c:1871).
pub(super) static G_AL_MARKS: crate::util::RacyCell<[u64; 262144]> =
    // SAFETY: all-zero bytes are a valid `[u64; 262144]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t jit_lock` (src/jit.c:1872).
pub(super) static JIT_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static int g_jl_log` (src/jit.c:1874).
pub(super) static G_JL_LOG: AtomicI32 = AtomicI32::new(-1);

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
    JL_HELD.get()
}

/// Port of C `ocerz_jit_lock_depth_ptr` (src/jit.c:1886): the calling thread's critical depth, for the signal
/// handlers.
///
/// # Safety
///
/// The pointer is the calling thread's and lives as long as it.
pub unsafe fn jit_lock_depth_ptr() -> *const i32 {
    crate::globals::CRITICAL_DEPTH.with(|c| c.as_ptr().cast_const())
}

/// Port of C `ocerz_jit_lock_owner_cpu` (src/jit.c:1891).
///
/// # Safety
///
/// The cpu may have gone by the time it is used.
pub unsafe fn jit_lock_owner_cpu() -> *mut Cpu {
    G_JL_OWNER_CPU.load(Relaxed)
}

/// Port of C `jl_recursive_warn` (src/jit.c:1898).
///
/// # Safety
///
/// `where_` a C string.
pub(super) unsafe fn jl_recursive_warn(where_: *const c_char) {
    static ONCE: AtomicI32 = AtomicI32::new(0);
    if ONCE.fetch_add(1, Relaxed) > 4 {
        return;
    }
    // SAFETY: per the contract; getpid(2).
    unsafe {
        diag!(
            "ocerz: JITLOCK-RECURSIVE[{}] at {} tid={} depth={} phase={} rip={}\n",
            libc::getpid(),
            crate::util::cs(where_),
            jl_tid(),
            JL_HELD.get(),
            G_JL_PHASE.load(Relaxed),
            Hx(G_JL_RIP.load(Relaxed))
        );
    }
    crate::util::backtrace_stderr(24);
}

/// Port of C `jl_tid` (src/jit.c:1912).
pub(super) fn jl_tid() -> u64 {
    let mut t = 0u64;
    // SAFETY: pthread_threadid_np(3) of the calling thread into a local.
    unsafe { libc::pthread_threadid_np(0, &raw mut t) };
    t
}

/// Port of C `jl_dump` (src/jit.c:1919): OCERZ_JITLOCKLOG's report of a long wait for the JIT lock.
///
/// # Safety
///
/// `tag` a C string.
pub(super) unsafe fn jl_dump(tag: *const c_char, wait_ns: u64) {
    let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
    let since = G_JL_SINCE.load(Relaxed);
    // SAFETY: the mutex's first words, read for the report as C does.
    let w = unsafe { core::slice::from_raw_parts(JIT_LOCK.get().cast::<u32>(), 6) };
    // SAFETY: getpid(2); `tag` per the contract.
    let pid = unsafe { libc::getpid() };
    diag!(
        "ocerz: JITLOCK-{}[{}] tid={} wait_ms={:.1} owner={} held_ms={:.1} phase={} rip={} acq={} waits={} xlat_null={} mtx={:08x} {:08x} {:08x} {:08x} {:08x} {:08x}\n",
        // SAFETY: per the contract.
        unsafe { crate::util::cs(tag) },
        pid,
        jl_tid(),
        wait_ns as f64 / 1e6,
        G_JL_OWNER.load(Relaxed),
        if since != 0 {
            now.wrapping_sub(since) as f64 / 1e6
        } else {
            0.0
        },
        G_JL_PHASE.load(Relaxed),
        Hx(G_JL_RIP.load(Relaxed)),
        G_JL_ACQ.load(Relaxed),
        G_JL_WAITS.load(Relaxed),
        G_JL_XLAT_NULL.load(Relaxed),
        w[0],
        w[1],
        w[2],
        w[3],
        w[4],
        w[5]
    );
    let oc = G_JL_OWNER_CPU.load(Relaxed);
    // SAFETY: the owner's cpu stays allocated while its thread lives, as C assumes.
    let kport = if oc.is_null() { 0 } else { unsafe { (*oc).host_kport } };
    if kport != 0 {
        // SAFETY: all-zero bytes are a valid thread_basic_info.
        let mut bi: libc::thread_basic_info = unsafe { core::mem::zeroed() };
        let mut bn = libc::THREAD_BASIC_INFO_COUNT;
        // SAFETY: thread_info(2) into a local of the size given.
        let kr = unsafe { libc::thread_info(kport, libc::THREAD_BASIC_INFO as u32, (&raw mut bi).cast(), &raw mut bn) };
        if kr == mach2::kern_return::KERN_SUCCESS {
            diag!(
                "ocerz: JITLOCK-OWNER-STATE[{}] run_state={}({}) suspend_count={} flags={} cpu_usage={} sleep_time={}\n",
                pid,
                bi.run_state,
                run_state_name(bi.run_state),
                bi.suspend_count,
                Hx(bi.flags as u64),
                bi.cpu_usage,
                bi.sleep_time
            );
        } else {
            diag!(
                "ocerz: JITLOCK-OWNER-STATE[{}] thread_info failed kport={}\n",
                pid,
                Hx(u64::from(kport))
            );
        }
    }
}

/// C `static int g_jl_waiting` (src/jit.c:1958).
pub(super) static G_JL_WAITING: AtomicI32 = AtomicI32::new(0);

/// Port of C `jl_wait` (src/jit.c:1960): the JIT lock taken after the first try failed, yielding, then sleeping
/// 0.2 ms and later 2 ms between tries.
pub(super) fn jl_wait() {
    G_JL_WAITING.fetch_add(1, Relaxed);
    let log = jl_log();
    let t0 = if log {
        crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW)
    } else {
        0
    };
    if log {
        G_JL_WAITS.fetch_add(1, Relaxed);
    }
    let mut s = 0u64;
    loop {
        // SAFETY: sched_yield(2), nanosleep(2), pthread_mutex_trylock(3) on the static lock.
        unsafe {
            if s < 64 {
                libc::sched_yield();
            } else {
                let ts = libc::timespec {
                    tv_sec: 0,
                    tv_nsec: if s < 512 { 200_000 } else { 2_000_000 },
                };
                libc::nanosleep(&raw const ts, core::ptr::null_mut());
            }
            if libc::pthread_mutex_trylock(JIT_LOCK.get()) == 0 {
                break;
            }
        }
        if log {
            let w = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) - t0;
            if w > 3_000_000_000 && s % 2000 == 0 {
                // SAFETY: a C string literal.
                unsafe { jl_dump(c"WAIT".as_ptr(), w) };
            }
        }
        s += 1;
    }
    G_JL_WAITING.fetch_sub(1, Relaxed);
}

/// Port of C `jl_acquire` (src/jit.c:1986): the JIT lock, which guards the arena, the block cache and every
/// translation's state.  `site` is the caller's line, for OCERZ_JITLOCKLOG.
pub(super) fn jl_acquire(site: i32) {
    jl_take(site, 0, c"jl_acquire");
}

/// Port of C `jl_try_acquire` (src/jit.c:2006): the JIT lock if it is free, else 0 with nothing taken (the tcache
/// installer).
pub(super) fn jl_try_acquire() -> i32 {
    crate::globals::CRITICAL_DEPTH.with(|d| d.set(d.get() + 1));
    // SAFETY: pthread_mutex_trylock(3) on the static lock.
    if unsafe { libc::pthread_mutex_trylock(JIT_LOCK.get()) } != 0 {
        crate::globals::CRITICAL_DEPTH.with(|d| d.set(d.get() - 1));
        return 0;
    }
    JL_HELD.set(JL_HELD.get() + 1);
    1
}

/// Port of C `jl_release` (src/jit.c:2017).
pub(super) fn jl_release() {
    if jl_log() {
        G_JL_PHASE.store(0, Relaxed);
        G_JL_OWNER.store(0, Relaxed);
        G_JL_SINCE.store(0, Relaxed);
    }
    jl_give();
}

/// C `static int g_xlp_log` (src/jit.c:2029).
pub(super) static G_XLP_LOG: AtomicI32 = AtomicI32::new(-1);

/// C `XLP_SIZE` (src/jit.c:2030).
pub(super) const XLP_SIZE: u64 = 1u64 << 17u64;

/// C `static uint64_t[131072] g_xlp` (src/jit.c:2031).
pub(super) static G_XLP: crate::util::RacyCell<[u64; 131072]> =
    // SAFETY: all-zero bytes are a valid `[u64; 131072]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `xlatpage_note` (src/jit.c:2033): OCERZ_XLATPAGES prints each guest page code is first translated
/// from.
pub(super) fn xlatpage_note(rip: u64) {
    if !env_set!(c"OCERZ_XLATPAGES") {
        return;
    }
    let page = rip & !0xfff;
    if page == 0 {
        return;
    }
    // SAFETY: the table is the JIT's, under its lock.
    let t = unsafe { &mut *G_XLP.get() };
    let n = XLP_SIZE as usize;
    let mut i = (page.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 47) as usize & (n - 1);
    for _ in 0..8 {
        if t[i] == page {
            return;
        }
        if t[i] == 0 {
            t[i] = page;
            // SAFETY: getpid(2).
            diag!("ocerz: XLATPAGE[{}] {}\n", unsafe { libc::getpid() }, Hx(page));
            return;
        }
        i = (i + 1) & (n - 1);
    }
}

/// Port of C `jl_lock_step` (src/jit.c:2055): the JIT lock for a translation of `rip`.
pub(super) fn jl_lock_step(rip: u64) {
    jl_take(1, rip, c"jl_lock_step");
}

/// Port of C `jl_unlock_step` (src/jit.c:2074).
pub(super) fn jl_unlock_step() {
    let log = jl_log();
    if log {
        G_JL_PHASE.store(3, Relaxed);
    }
    jl_give();
    if log {
        G_JL_PHASE.store(0, Relaxed);
        G_JL_OWNER.store(0, Relaxed);
        G_JL_SINCE.store(0, Relaxed);
    }
}

/// C `static int g_align_guard` (src/jit.c:2088).
pub(super) static G_ALIGN_GUARD: AtomicI32 = AtomicI32::new(0);

/// Port of C `vec_tso_relaxed` (src/jit.c:2089): vector accesses stay plain in ordered code, unless
/// OCERZ_TSO_VECTOR.
pub(super) fn vec_tso_relaxed() -> i32 {
    i32::from(!env_set!(c"OCERZ_TSO_VECTOR"))
}

/// C `static int g_vec_int_move` (src/jit.c:2095).
pub(super) static G_VEC_INT_MOVE: AtomicI32 = AtomicI32::new(0);

/// Port of C `vec_plain_size` (src/jit.c:2096): a vector access of `size` bytes stays plain (OCERZ_TSO_NARROW
/// orders movd and movq at 1, every access of 8 bytes or fewer at 2).
pub(super) fn vec_plain_size(size: i32) -> i32 {
    if hw_tso_ordered() != 0 {
        return 1;
    }
    let mode = cached!(i32, getenv(c"OCERZ_TSO_NARROW").map_or(0, crate::util::atoi));
    if vec_tso_relaxed() == 0 || size > 8 || mode == 0 {
        return vec_tso_relaxed();
    }
    i32::from(mode == 1 && G_VEC_INT_MOVE.load(Relaxed) == 0)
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

/// Port of C `al_marked` (src/jit.c:2108): an instruction (or, with AL_BLK_TAG, a block) whose ordered accesses
/// have faulted for alignment.
pub(super) fn al_marked(key: u64) -> i32 {
    if G_AL_ALL.load(Relaxed) != 0 {
        return 1;
    }
    if key == 0 || G_AL_N.load(Relaxed) == 0 {
        return 0;
    }
    // SAFETY: marks are written under the JIT lock; a racing read sees a key or zero.
    i32::from(mark_has(unsafe { &*G_AL_MARKS.get() }, key))
}

/// Port of C `al_mark` (src/jit.c:2120).
pub(super) fn al_mark(key: u64) {
    if G_AL_ALL.load(Relaxed) != 0 || key == 0 {
        return;
    }
    // SAFETY: written under the JIT lock.
    match mark_put(unsafe { &mut *G_AL_MARKS.get() }, key) {
        Some(true) => {
            G_AL_N.fetch_add(1, Relaxed);
        }
        Some(false) => {}
        None => G_AL_ALL.store(1, Relaxed),
    }
}

/// Port of C `stack_plain_access_ok` (src/jit.c:2131).
pub(super) fn stack_plain_access_ok() -> i32 {
    i32::from(G_PLAIN_MEM.load(Relaxed) != 0 || hw_tso_ordered() != 0 || stack_plain_ok() != 0)
}

/// C `static const X86Operand * g_dep_plain_op` (src/jit.c:2133).
pub(super) static G_DEP_PLAIN_OP: core::sync::atomic::AtomicPtr<X86Operand> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `rbp_local` (src/jit.c:2145): a frame-pointer local, `[rbp - N]` without an index, which ordered code
/// leaves plain as it does the stack (OCERZ_NO_RBP_PLAIN orders them; a Wine process always does).
///
/// # Safety
///
/// `m` valid.
pub(super) unsafe fn rbp_local(m: *const X86Operand) -> i32 {
    let on = cached!(
        bool,
        !env_set!(c"OCERZ_NO_RBP_PLAIN") && crate::mem::WINE_PROCESS.load(Relaxed) == 0
    );
    // SAFETY: per the contract.
    let m = unsafe { &*m };
    i32::from(on && u32::from(m.base) == crate::cpu::RBP && u32::from(m.index) == crate::cpu::REG_NONE && m.disp < 0)
}

/// Port of C `mem_plain_access_ok` (src/jit.c:2152): an access ordered code may leave plain.
///
/// # Safety
///
/// `m` valid.
pub(super) unsafe fn mem_plain_access_ok(m: *const X86Operand) -> i32 {
    if G_PLAIN_MEM.load(Relaxed) != 0 || hw_tso_ordered() != 0 {
        return 1;
    }
    if !m.is_null() && m == G_DEP_PLAIN_OP.load(Relaxed).cast_const() {
        return 1;
    }
    // SAFETY: per the contract.
    unsafe {
        i32::from(
            stack_plain_ok() != 0 && (u32::from((*m).base) == crate::cpu::RSP || rbp_local(m) != 0) && (*m).riprel == 0,
        )
    }
}

/// Port of C `mem_fast_forms_ok` (src/jit.c:2159).
pub(super) fn mem_fast_forms_ok() -> i32 {
    i32::from(jgb_usable() != 0 && mem_guard_needed() == 0)
}

/// Port of C `stack_guard_needed` (src/jit.c:2160).
pub(super) fn stack_guard_needed() -> i32 {
    i32::from(crate::mem::LOW_BASE.load(Relaxed) != 0)
}

/// Port of C `stack_plain_now` (src/jit.c:2161).
pub(super) fn stack_plain_now() -> i32 {
    i32::from(crate::mem::LOW_BASE.load(Relaxed) != 0 && stack_plain_ok() != 0)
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

/// Port of C `stop_extra_add` (src/jit.c:2165): another branch the block's stop patches.
///
/// # Safety
///
/// Called under the JIT lock while translating.
pub(super) unsafe fn stop_extra_add(site: *mut u32, target: *mut u32) {
    let n = G_N_STOP_EXTRA.load(Relaxed);
    if n < 6 {
        // SAFETY: per the contract.
        unsafe { (&mut *G_STOP_EXTRA.get())[n as usize] = GStopExtraT { site, target } };
        G_N_STOP_EXTRA.store(n + 1, Relaxed);
    }
}

/// C `static uint32_t * g_stop_target` (src/jit.c:2169).
pub(super) static G_STOP_TARGET: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `stop_retarget` (src/jit.c:2171): the branch word `insn` at `site` aimed at `target` instead, in its
/// own form (b, b.cond, cbz/cbnz, tbz/tbnz); anything else becomes a b.
///
/// # Safety
///
/// `site` and `target` in the arena.
pub(super) unsafe fn stop_retarget(insn: u32, site: *const u32, target: *const u32) -> u32 {
    // SAFETY: per the contract.
    let off = unsafe { target.offset_from(site) } as i32 as u32;
    if insn & 0xfc00_0000 == 0x1400_0000 {
        return 0x1400_0000 | (off & 0x03ff_ffff);
    }
    if insn & 0xff00_0010 == 0x5400_0000 {
        return (insn & 0xff00_001f) | ((off & 0x7ffff) << 5);
    }
    if insn & 0x7e00_0000 == 0x3400_0000 {
        return (insn & 0xff00_001f) | ((off & 0x7ffff) << 5);
    }
    if insn & 0x7e00_0000 == 0x3600_0000 {
        return (insn & 0xfff8_001f) | ((off & 0x3fff) << 5);
    }
    0x1400_0000 | (off & 0x03ff_ffff)
}

/// C `static int g_mem_hoist_greg` (src/jit.c:2185).
pub(super) static G_MEM_HOIST_GREG: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_ea_lowhoisted` (src/jit.c:2186).
pub(super) static G_EA_LOWHOISTED: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ea_lowhoisted_reg` (src/jit.c:2186).
pub(super) static G_EA_LOWHOISTED_REG: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ea_target` (src/jit.c:2188).
pub(super) static G_EA_TARGET: AtomicI32 = AtomicI32::new(0);

/// C `static int g_mem_hoist_aux_disp` (src/jit.c:2189).
pub(super) static G_MEM_HOIST_AUX_DISP: AtomicI32 = AtomicI32::new(0);

/// C `static int g_mem_hoist_aux_index` (src/jit.c:2190).
pub(super) static G_MEM_HOIST_AUX_INDEX: AtomicI32 = AtomicI32::new(-1);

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

/// C `static int g_llh_index` (src/jit.c:2235).
pub(super) static G_LLH_INDEX: AtomicI32 = AtomicI32::new(-1);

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

/// Port of C `llh_slot_ex` (src/jit.c:2255): the hoist's slot for an operand it covers, or -1; `loose` says the
/// operand checks its own index.
///
/// # Safety
///
/// `insn` and `op` valid, `loose` writable; called under the JIT lock while translating.
pub(super) unsafe fn llh_slot_ex(insn: *const X86Insn, op: *const X86Operand, loose: *mut i32) -> i32 {
    if G_LLH_N.load(Relaxed) == 0 {
        return -1;
    }
    let isz = size_of::<X86Insn>();
    let osz = size_of::<X86Operand>();
    let i = (insn as usize).wrapping_sub(G_LLH_INSNS.load(Relaxed) as usize);
    // SAFETY: per the contract.
    let k = (op as usize).wrapping_sub(unsafe { (&raw const (*insn).ops) } as usize);
    // SAFETY: per the contract.
    let ops_size = unsafe { size_of_val(&(*insn).ops) };
    if i >= G_LLH_NINSN.load(Relaxed) as usize * isz || i % isz != 0 || k >= ops_size || k % osz != 0 {
        return -1;
    }
    let (i, k) = (i / isz, k / osz);
    // SAFETY: the coverage tables are the translation's; `loose` per the contract.
    unsafe {
        *loose = i32::from((&*G_LLH_LOOSE.get())[i] >> k & 1);
        i32::from((&*G_LLH_COV.get())[i] >> (2 * k) & 3) - 1
    }
}

/// Port of C `llh_slot` (src/jit.c:2267): the slot of an operand the block's own checks cover entirely, or -1.
///
/// # Safety
///
/// As for llh_slot_ex.
pub(super) unsafe fn llh_slot(insn: *const X86Insn, op: *const X86Operand) -> i32 {
    let mut loose = 0;
    // SAFETY: per the contract.
    let k = unsafe { llh_slot_ex(insn, op, &raw mut loose) };
    if loose != 0 { -1 } else { k }
}

/// Port of C `llh_uses` (src/jit.c:2272).
pub(super) fn llh_uses(hreg: i32) -> i32 {
    let n = G_LLH_N.load(Relaxed) as usize;
    i32::from(LLH_HREG[..n.min(3)].contains(&hreg))
}

/// Port of C `low_hoist_reg` (src/jit.c:2278): the register an unindexed covered operand is addressed off, or -1.
///
/// # Safety
///
/// As for llh_slot_ex.
pub(super) unsafe fn low_hoist_reg(insn: *const X86Insn, op: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    let k = unsafe {
        if u32::from((*op).index) == crate::cpu::REG_NONE {
            llh_slot(insn, op)
        } else {
            -1
        }
    };
    if k >= 0 { LLH_HREG[k as usize] } else { -1 }
}

/// Port of C `llh_other` (src/jit.c:2284): the other register of an indexed operand in slot k: its index, or its
/// base when the two swapped roles.
///
/// # Safety
///
/// `op` valid; `k` a slot.
pub(super) unsafe fn llh_other(op: *const X86Operand, k: i32) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let greg = (&*G_LLH_GREG.get())[k as usize];
        if i32::from((*op).base) == greg {
            u32::from((*op).index)
        } else {
            u32::from((*op).base)
        }
    }
}

/// C `static int g_mem_hoist_greg2` (src/jit.c:2290).
pub(super) static G_MEM_HOIST_GREG2: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_mem_hoist_greg3` (src/jit.c:2291).
pub(super) static G_MEM_HOIST_GREG3: AtomicI32 = AtomicI32::new(-1);

/// Port of C `hoist_signature` (src/jit.c:2293): the hoist this block's body expects, published so a chained
/// predecessor with the same one enters past the reload.  The scale counts only beside an index.
pub(super) fn hoist_signature() -> u64 {
    let g1 = G_MEM_HOIST_GREG.load(Relaxed);
    if g1 < 0 {
        return 0;
    }
    let ai = G_MEM_HOIST_AUX_INDEX.load(Relaxed);
    let scale = if ai >= 0 {
        (G_MEM_HOIST_AUX_SCALE.load(Relaxed) & 3) as u64
    } else {
        0
    };
    1 | ((g1 & 0xff) as u64) << 8
        | (((G_MEM_HOIST_GREG2.load(Relaxed) + 1) & 0xff) as u64) << 16
        | (((G_MEM_HOIST_GREG3.load(Relaxed) + 1) & 0xff) as u64) << 24
        | (((ai + 1) & 0xff) as u64) << 32
        | scale << 40
        | u64::from((G_MEM_HOIST_AUX_DISP.load(Relaxed) + 0x8000) as u32 & 0xffff) << 44
}

/// Port of C `hoist_reg_for` (src/jit.c:2305): the host register a base is hoisted into, or that holds it as an
/// address in identity mode, or -1.
pub(super) fn hoist_reg_for(base: u32) -> i32 {
    let b = base as i32;
    if G_MEM_HOIST_GREG.load(Relaxed) >= 0 && b == G_MEM_HOIST_GREG.load(Relaxed) {
        return JMEMBASE as i32;
    }
    if G_MEM_HOIST_GREG2.load(Relaxed) >= 0 && b == G_MEM_HOIST_GREG2.load(Relaxed) {
        return JMEMBASE2 as i32;
    }
    if G_MEM_HOIST_GREG3.load(Relaxed) >= 0 && b == G_MEM_HOIST_GREG3.load(Relaxed) {
        return JMEMBASE3 as i32;
    }
    if crate::mem::GUEST_BASE.load(Relaxed) == 0
        && pin_slot(base) >= 0
        && !(g_pin_class_fwd() == 2 && base == crate::cpu::RSP)
        && !env_set!(c"OCERZ_NO_IDBASE")
    {
        return pin_hreg(pin_slot(base));
    }
    -1
}

/// Port of C `mem_hoist_view` (src/jit.c:2316): an indexed operand of scale 1 with its base and index swapped
/// when it is the index that is hoisted.
///
/// # Safety
///
/// `m` valid, `tmp` writable.
pub(super) unsafe fn mem_hoist_view(m: *const X86Operand, tmp: *mut X86Operand) -> *const X86Operand {
    use crate::cpu::REG_NONE;
    // SAFETY: per the contract.
    unsafe {
        let r = &*m;
        if r.riprel != 0 || u32::from(r.base) == REG_NONE || u32::from(r.index) == REG_NONE || r.scale & 3 != 0 {
            return m;
        }
        if hoist_reg_for(u32::from(r.base)) >= 0 || hoist_reg_for(u32::from(r.index)) < 0 {
            return m;
        }
        *tmp = *r;
        (*tmp).base = r.index;
        (*tmp).index = r.base;
        tmp
    }
}

/// C `JGB` (src/jit.c:2323).
pub(super) const JGB: u64 = 0u64;

/// Port of C `jgb_usable` (src/jit.c:2324): JGB (x0) holds guest_base, which only the Wine layout uses otherwise.
pub(super) fn jgb_usable() -> i32 {
    i32::from(crate::mem::LOW_BASE.load(Relaxed) == 0)
}

/// Port of C `jgb_zero` (src/jit.c:2326): JGB is usable and holds zero (identity mode): adding or subtracting it
/// is a mov at most.
pub(super) fn jgb_zero() -> i32 {
    i32::from(jgb_usable() != 0 && crate::mem::GUEST_BASE.load(Relaxed) == 0)
}

/// Port of C `stack_identity` (src/jit.c:2327).
pub(super) fn stack_identity() -> i32 {
    i32::from(
        !env_set!(c"OCERZ_NO_STACK_IDX")
            && crate::mem::GUEST_BASE.load(Relaxed) == 0
            && crate::mem::LOW_BASE.load(Relaxed) == 0,
    )
}

/// Port of C `ocerz_jgb_trap` (src/jit.c:2336): a debug build's check that a body was entered with JGB wrong.
pub extern "C" fn jgb_trap(rip: u64, x0: u64) {
    diag!(
        "ocerz: JGB TRAP entering body of block {} with x0={} (gbase={})\n",
        Hx(rip),
        Hx(x0),
        Hx(crate::mem::GUEST_BASE.load(Relaxed))
    );
    std::process::abort();
}

/// Port of C `emit_reload_jgb` (src/jit.c:2342): JGB set again: guest_base, or in the Wine layout the stack delta.
///
/// # Safety
///
/// `b` a valid emission buffer; called under the JIT lock while translating.
pub(super) unsafe fn emit_reload_jgb(b: *mut A64Buf) {
    use crate::a64emit::{a64_ldr, a64_mov_imm64};
    // SAFETY: per the contract.
    unsafe {
        if jgb_usable() != 0 {
            a64_mov_imm64(b, JGB as i32, crate::mem::GUEST_BASE.load(Relaxed));
        } else if G_LOWPTR.load(Relaxed) != 0 {
            a64_ldr(b, 8, JGB as i32, 20, LOW_DELTA_OFF);
        } else if G_LOWSTACK.load(Relaxed) != 0 {
            emit_stack_delta(b);
        } else if G_M32LOW.load(Relaxed) != 0 {
            a64_mov_imm64(b, JGB as i32, crate::mem::LOW_BASE.load(Relaxed));
        }
    }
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
    G_XLAT_MODE32.load(Relaxed)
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

/// Port of C `rsp_ptr3` (src/jit.c:2382): pin class 3 keeps rsp as a host pointer, unless OCERZ_RSP_VALUE.
pub(super) fn rsp_ptr3() -> i32 {
    i32::from(!env_set!(c"OCERZ_RSP_VALUE"))
}

/// Port of C `rsp_is_ptr` (src/jit.c:2389).
pub(super) fn rsp_is_ptr() -> i32 {
    let pc = G_PIN_CLASS.load(Relaxed);
    i32::from(pc == 2 || (pc == 3 && g_xlat_mode32_fwd() == 0 && rsp_ptr3() != 0))
}

/// Port of C `g_pin_class_fwd` (src/jit.c:2394).
pub fn g_pin_class_fwd() -> i32 {
    G_PIN_CLASS.load(Relaxed)
}

/// Port of C `val_slot` (src/jit.c:2402): the pinned slot a guest register's 64-bit value can be read from, or -1
/// when its register holds something else: rsp's holds rsp plus guest_base in offset mode and plus the stack
/// delta in the Wine layout (g_lowptr), and is read through emit_gpr_rd, which takes that off.
pub(super) fn val_slot(reg: u32) -> i32 {
    if reg == crate::cpu::RSP
        && rsp_is_ptr() != 0
        && (G_LOWPTR.load(Relaxed) != 0
            || (crate::mem::LOW_BASE.load(Relaxed) == 0 && crate::mem::GUEST_BASE.load(Relaxed) != 0))
    {
        return -1;
    }
    pin_slot(reg)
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
pub(super) static PS_OPS: [AtomicU64; 560] = [const { AtomicU64::new(0) }; 560];

/// C `static char[560][3][96] ps_shapes` (src/jit.c:2416).
pub(super) static PS_SHAPES: crate::util::RacyCell<[[[c_char; 96]; 3]; 560]> =
    // SAFETY: all-zero bytes are a valid `[[[c_char; 96]; 3]; 560]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ps_note_shape` (src/jit.c:2417): OCERZ_PERFSTAT keeps up to three forms of each operation it saw
/// interpreted.
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn ps_note_shape(insn: *const X86Insn) {
    // SAFETY: per the contract.
    let o = usize::from(unsafe { (*insn).op });
    if o >= crate::decode::OP_COUNT as usize {
        return;
    }
    let mut buf = [0 as c_char; 96];
    // SAFETY: per the contract; `buf` is writable for its size.
    unsafe { crate::decode::format_insn(insn, buf.as_mut_ptr(), buf.len()) };
    // SAFETY: the shapes are the profile's, racy as in C.
    let shapes = unsafe { &mut (&mut *PS_SHAPES.get())[o] };
    for s in shapes.iter_mut() {
        if s[0] == 0 {
            *s = buf;
            s[95] = 0;
            return;
        }
        if cbuf(s) == cbuf(&buf) {
            return;
        }
    }
}

/// C `static _Atomic(unsigned long long) ps_slow_insns` (src/jit.c:2428).
pub(super) static PS_SLOW_INSNS: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) ps_steps` (src/jit.c:2429).
pub(super) static PS_STEPS: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) ps_hits` (src/jit.c:2429).
pub(super) static PS_HITS: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) ps_misses` (src/jit.c:2429).
pub(super) static PS_MISSES: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long)[9][2] ps_shape` (src/jit.c:2431).
pub(super) static PS_SHAPE: [[AtomicU64; 2]; 9] = [const { [const { AtomicU64::new(0) }; 2] }; 9];

// TODO(port): initializer at src/jit.c:2432
/// C `static const char *[9] ps_shape_name` (src/jit.c:2432).
pub(super) static PS_SHAPE_NAME: crate::util::RacyCell<[*const c_char; 9]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 9]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned long long) ps_chain_ok` (src/jit.c:2435).
pub(super) static PS_CHAIN_OK: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) ps_chain_far` (src/jit.c:2435).
pub(super) static PS_CHAIN_FAR: AtomicU64 = AtomicU64::new(0);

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
/// The counter is the profile's, racy as in C.
pub(super) unsafe fn ps_retsite_counter(rip: u64) -> *mut u64 {
    // SAFETY: per the contract.
    let t = unsafe { &mut *PS_RETSITE.get() };
    let n = PS_RETSITE_N as usize;
    let mut i = (rip.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as usize & (n - 1);
    for _ in 0..64 {
        if t[i].rip == rip {
            return &raw mut t[i].n;
        }
        if t[i].rip == 0 {
            t[i].rip = rip;
            return &raw mut t[i].n;
        }
        i = (i + 1) & (n - 1);
    }
    &raw mut t[0].n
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

/// Port of C `jit_trace_one` (src/jit.c:2453): OCERZ_TRACE's line for an interpreted instruction.
///
/// # Safety
///
/// `insn` valid.
#[cold]
#[inline(never)]
pub(super) unsafe fn jit_trace_one(insn: *const X86Insn) {
    let mut buf = [0 as c_char; 128];
    // SAFETY: per the contract.
    unsafe {
        crate::decode::format_insn(insn, buf.as_mut_ptr(), buf.len());
        diag!("ocerz: {}: {}\n", Hx((*insn).rip), String::from_utf8_lossy(cbuf(&buf)));
    }
}

/// Port of C `jit_perfstat_one` (src/jit.c:2460): OCERZ_PERFSTAT's counts of the instructions blocks hand to the
/// interpreter, by operation and by form.
///
/// # Safety
///
/// `insn` valid.
#[cold]
#[inline(never)]
pub(super) unsafe fn jit_perfstat_one(insn: *const X86Insn) {
    use crate::cpu::SEG_NONE;
    use crate::decode::{OP_CALL, OP_JMP, OP_MOVSXD, OP_POP, OP_PUSH, OP_RET, OP_TEST};
    use crate::decode::{OPK_IMM, OPK_REG};
    PS_SLOW_INSNS.fetch_add(1, Relaxed);
    // SAFETY: per the contract.
    let i = unsafe { &*insn };
    let o = u32::from(i.op);
    if o < crate::decode::OP_COUNT {
        let n = PS_OPS[o as usize].fetch_add(1, Relaxed) + 1;
        if n & 0xff == 1 {
            // SAFETY: per the contract.
            unsafe { ps_note_shape(insn) };
        }
    }
    let bump = |k: usize, fast: bool| {
        PS_SHAPE[k][usize::from(!fast)].fetch_add(1, Relaxed);
    };
    let k0 = u32::from(i.ops[0].kind);
    if o == OP_PUSH || o == OP_POP {
        let fast = i.opsize == 8
            && u32::from(i.seg) == SEG_NONE
            && (if k0 == OPK_REG {
                i.ops[0].high8 == 0
            } else {
                k0 == OPK_IMM
            });
        bump(if o == OP_PUSH { 0 } else { 1 }, fast);
    } else if o == OP_TEST || o == OP_MOVSXD {
        let s = i.ops[0].size;
        bump(
            if o == OP_TEST { 2 } else { 3 },
            (s == 4 || s == 8) && k0 == OPK_REG && i.ops[0].high8 == 0,
        );
    } else if o == OP_CALL {
        bump(4, k0 == OPK_IMM);
    } else if o == OP_RET {
        bump(5, i.nops == 0);
    } else if o == OP_JMP {
        let direct = k0 == OPK_IMM;
        bump(6, direct);
        if !direct {
            let isreg = k0 == OPK_REG;
            bump(7, isreg);
            if !isreg {
                bump(8, u32::from(i.seg) == SEG_NONE && i.addrsize != 4);
            }
        }
    }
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

/// C `static pthread_once_t g_jit_thr_once` (src/jit.c:2507).
pub(super) static G_JIT_THR_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// C `static uint64_t g_flush_gen` (src/jit.c:2508).
pub(super) static G_FLUSH_GEN: AtomicU64 = AtomicU64::new(0);

/// C `static int g_sr_plain` (src/jit.c:2509).
pub(super) static G_SR_PLAIN: AtomicI32 = AtomicI32::new(1);

// TODO(port): initializer at src/jit.c:2509
/// C `static int g_sr_sticky` (src/jit.c:2509).
pub(super) static G_SR_STICKY: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:2509
/// C `static int g_sr_runners` (src/jit.c:2509).
pub(super) static G_SR_RUNNERS: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_sr_gen` (src/jit.c:2510).
pub(super) static G_SR_GEN: AtomicU64 = AtomicU64::new(2);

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

/// C `static uint64_t g_flush_mark` (src/jit.c:2518).
pub(super) static G_FLUSH_MARK: AtomicU64 = AtomicU64::new(u64::MAX);

/// C `static uint64_t g_flush_retry_ns` (src/jit.c:2519).
pub(super) static G_FLUSH_RETRY_NS: AtomicU64 = AtomicU64::new(0);

/// Port of C `jit_thr_release` (src/jit.c:2520): a thread's record given up when it ends, for another to take.
///
/// # Safety
///
/// `p` a JitThr.
pub(super) unsafe extern "C" fn jit_thr_release(p: *mut c_void) {
    let t = p.cast::<JitThr>();
    // SAFETY: per the contract; records are never freed.
    unsafe {
        atomic_i32(&raw mut (*t).frames).store(0, SeqCst);
        atomic_i32(&raw mut (*t).parked).store(0, SeqCst);
        atomic_i32(&raw mut (*t).dead).store(1, SeqCst);
    }
}

/// Port of C `jit_thr_key_init` (src/jit.c:2527).
pub(super) extern "C" fn jit_thr_key_init() {
    let mut k: libc::pthread_key_t = 0;
    // SAFETY: pthread_key_create(3) with a destructor that takes the record.
    unsafe { libc::pthread_key_create(&raw mut k, Some(jit_thr_release)) };
    G_JIT_THR_KEY.store(k as u64, Relaxed);
}

/// Port of C `jit_thr` (src/jit.c:2528): the calling thread's record (frames it runs translated code in, frames
/// parked in a system call, the single runner's generation), a dead thread's taken over or a new one.
///
/// # Safety
///
/// The record lives for the process.
pub(super) unsafe fn jit_thr() -> *mut JitThr {
    let t = T_JIT_THR.get();
    if !t.is_null() {
        return t;
    }
    let mut t = G_JIT_THR.load(Acquire);
    // SAFETY: records are never freed; their fields are shared atomically.
    unsafe {
        while !t.is_null() {
            if atomic_i32(&raw mut (*t).dead)
                .compare_exchange(1, 0, SeqCst, Relaxed)
                .is_ok()
            {
                // a dead thread's, taken over: this thread has not asked
                (*t).tso_checked = 0;
                break;
            }
            t = (*t).next;
        }
        if t.is_null() {
            t = libc::calloc(1, size_of::<JitThr>()).cast();
            if t.is_null() {
                std::process::abort();
            }
            let mut h = G_JIT_THR.load(Relaxed);
            loop {
                (*t).next = h;
                match G_JIT_THR.compare_exchange(h, t, Release, Relaxed) {
                    Ok(_) => break,
                    Err(cur) => h = cur,
                }
            }
        }
        libc::pthread_once(G_JIT_THR_ONCE.get(), Some(jit_thr_key_init));
        libc::pthread_setspecific(G_JIT_THR_KEY.load(Relaxed) as libc::pthread_key_t, t.cast());
    }
    T_JIT_THR.set(t);
    t
}

/// Port of C `ocerz_jit_thread_mark` (src/jit.c:2552): the thread's frame and parked counts, to put back after a
/// recovery that left frames behind.
pub fn jit_thread_mark() -> u64 {
    // SAFETY: the thread's own record.
    unsafe {
        let t = jit_thr();
        u64::from(atomic_i32(&raw mut (*t).frames).load(Relaxed) as u32) << 32
            | u64::from(atomic_i32(&raw mut (*t).parked).load(Relaxed) as u32)
    }
}

/// Port of C `ocerz_jit_thread_restore` (src/jit.c:2558).
pub fn jit_thread_restore(mark: u64) {
    // SAFETY: the thread's own record.
    unsafe {
        let t = jit_thr();
        atomic_i32(&raw mut (*t).parked).store(mark as u32 as i32, SeqCst);
        atomic_i32(&raw mut (*t).frames).store((mark >> 32) as i32, SeqCst);
    }
}

thread_local! {
    /// C `__thread int ocerz_jit_exec_state`.
    pub static JIT_EXEC_STATE: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// Port of C `jit_exec_one_parked` (src/jit.c:2567): an interpreted instruction of translated code; a system call
/// made from a block is parked (jit_flush and the single runner do not wait for it), and the block is left if the
/// arena was flushed or the memory model switched meanwhile.
///
/// # Safety
///
/// `vm`, `cpu` and `insn` valid; `ret` the caller's return address.
#[inline(never)]
pub(super) unsafe fn jit_exec_one_parked(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn, ret: *const c_void) -> i32 {
    use crate::decode::{OP_INT, OP_SYSCALL};
    // SAFETY: per the contract.
    unsafe {
        let op = u32::from((*insn).op);
        if (op != OP_SYSCALL && op != OP_INT) || jit_pc_in_arena(vm, ret) == 0 {
            return jit_exec_one_local(vm, cpu, insn);
        }
        let t = jit_thr();
        let parked = atomic_i32(&raw mut (*t).parked);
        parked.fetch_add(1, SeqCst);
        let fgen = G_FLUSH_GEN.load(SeqCst);
        let r = jit_exec_one_local(vm, cpu, insn);
        parked.fetch_sub(1, SeqCst);
        if G_FLUSH_REQ.load(SeqCst) != 0
            || G_FLUSH_GEN.load(SeqCst) != fgen
            || (G_SR.load(Relaxed) != 0 && G_SR_GEN.load(SeqCst) != T_SR_GEN.get())
        {
            crate::vm::vm_jit_escape(r);
        }
        r
    }
}

/// Port of C `ocerz_jit_exec_one` (src/jit.c:2584): the interpreter call translated code makes for an instruction
/// it does not encode, with its return address (a trampoline, since Rust has no return_address).
///
/// # Safety
///
/// Called from translated code with x0 = vm, x1 = cpu, x2 = insn.
#[unsafe(naked)]
pub unsafe extern "C" fn jit_exec_one(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    core::arch::naked_asm!("mov x3, x30", "b {f}", f = sym exec_one_ret);
}

/// Port of C `jit_exec_one` (src/jit.c:2589): one instruction through the interpreter, as translated code asks.
/// A 64-bit fork (syscall 2) goes back to the dispatcher, which makes it.
///
/// # Safety
///
/// `vm`, `cpu` and `insn` valid.
pub(super) unsafe fn jit_exec_one_local(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    use crate::decode::{OP_SYSCALL, OPK_IMM};
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        let c = &mut *cpu;
        if u32::from(i.op) == OP_SYSCALL && i.mode32 == 0 && c.gpr[crate::cpu::RAX as usize] == (2 << 24) | 2 {
            c.cur_rip = i.rip;
            c.rip = i.rip;
            return crate::types::EUNSUP;
        }
        if PERFSTAT.load(Relaxed) > 0 {
            jit_perfstat_one(insn);
        }
        (*vm).insn_count += 1;
        c.cur_rip = i.rip;
        let next = i.rip.wrapping_add(u64::from(i.len));
        c.rip = next & if i.mode32 != 0 { 0xffff_ffff } else { !0 };
        if (*vm).trace != 0 {
            jit_trace_one(insn);
        }
        let prev = JIT_EXEC_STATE.get();
        if prev == 0 {
            JIT_EXEC_STATE.set(1);
        }
        let prev_op = c.slow_op;
        let mut form = u64::from(i.op)
            | u64::from(i.vex & 3) << 16
            | u64::from(i.ops[0].kind & 7) << 18
            | u64::from(i.ops[1].kind & 7) << 21
            | u64::from(i.ops[2].kind & 7) << 24
            | u64::from(i.opsize) << 32;
        for k in 0..usize::from(i.nops).min(3) {
            if u32::from(i.ops[k].kind) == OPK_IMM {
                form |= (i.ops[k].imm as u64 & 0xff) << 40 | 1 << 48;
            }
        }
        if u32::from(i.op) == OP_SYSCALL {
            form = u64::from(i.op) | u64::from(c.gpr[crate::cpu::RAX as usize] as u32) << 32;
        }
        c.slow_op = form;
        let r = crate::interp::interp_exec(vm, cpu, insn);
        let c = &mut *cpu;
        c.slow_op = prev_op;
        c.rip &= if c.mode32 != 0 { 0xffff_ffff } else { !0 };
        JIT_EXEC_STATE.set(prev);
        r
    }
}

/// Port of C `ocerz_jit_exec_one_at` (src/jit.c:2625): instruction `idx` of a block through the interpreter, with
/// the caller's return address (a trampoline).
///
/// # Safety
///
/// Called from translated code with x0 = vm, x1 = cpu, x2 = block, x3 = idx.
#[unsafe(naked)]
pub(super) unsafe extern "C" fn jit_exec_one_at(vm: *mut Vm, cpu: *mut Cpu, b: *const JitBlock, idx: u64) -> i32 {
    core::arch::naked_asm!("mov x4, x30", "b {f}", f = sym exec_one_at_ret);
}

/// Port of C `ocerz_jit_exec_run_at` (src/jit.c:2632): the interpreter side of an x87 run: instructions idx..last,
/// stopping at the first that does not step.
///
/// # Safety
///
/// `vm`, `cpu` and `b` valid; `idx..=last` instructions of the block.
#[inline(never)]
pub(super) unsafe extern "C" fn jit_exec_run_at(
    vm: *mut Vm,
    cpu: *mut Cpu,
    b: *const JitBlock,
    idx: u64,
    last: u64,
) -> i32 {
    let mut idx = idx;
    loop {
        // SAFETY: per the contract.
        let r = unsafe { jit_exec_one_local(vm, cpu, blk_insn_full(b, idx as i32)) };
        if r != crate::interp::STEP_OK as i32 || idx >= last {
            return r;
        }
        idx += 1;
    }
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

/// Port of C `is_terminator` (src/jit.c:2646): an operation that ends a block.
pub(super) fn is_terminator(op: u32) -> i32 {
    use crate::decode::*;
    i32::from(matches!(
        op,
        OP_JMP
            | OP_JCC
            | OP_JRCXZ
            | OP_LOOP
            | OP_LOOPE
            | OP_LOOPNE
            | OP_CALL
            | OP_RET
            | OP_IRET
            | OP_JMPF
            | OP_CALLF
            | OP_RETF
            | OP_SYSCALL
            | OP_SYSENTER
            | OP_INT3
            | OP_INT
            | OP_UD2
            | OP_HLT
    ))
}

/// Port of C `term_may_switch_mode` (src/jit.c:2674).
pub(super) fn term_may_switch_mode(op: u32) -> i32 {
    use crate::decode::{OP_CALLF, OP_IRET, OP_JMPF, OP_RETF};
    i32::from(matches!(op, OP_IRET | OP_JMPF | OP_CALLF | OP_RETF))
}

// TODO(port): C function-like macro `ENV_ON` at src/jit.c:2680

/// Port of C `hash_key` (src/jit.c:2684).
pub(super) fn hash_key(key: u64) -> u32 {
    let mut k = key;
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
    k ^= k >> 29;
    (k & JIT_HASH_MASK as u64) as u32
}

/// Port of C `cache_lookup_k` (src/jit.c:2692).
///
/// # Safety
///
/// `jit` valid.
pub(super) unsafe fn cache_lookup_k(jit: *mut Jit, key: u64) -> *mut JitBlock {
    // SAFETY: per the contract; buckets are published with release stores and blocks are not freed under a reader.
    unsafe {
        let mut b = atomic_ptr(&raw mut (*jit).buckets[hash_key(key) as usize]).load(Acquire);
        while !b.is_null() {
            if (*b).key == key {
                return b;
            }
            b = (*b).hnext;
        }
    }
    core::ptr::null_mut()
}

/// Port of C `cache_lookup` (src/jit.c:2700): the block for `rip` in the thread's mode; OCERZ_WILDLOG reports a
/// miss on an address no code is at.
///
/// # Safety
///
/// `jit` valid.
pub(super) unsafe fn cache_lookup(jit: *mut Jit, rip: u64, mode32: i32) -> *mut JitBlock {
    // SAFETY: per the contract.
    let b = unsafe { cache_lookup_k(jit, jit_key(rip, mode32)) };
    if !b.is_null() {
        return b;
    }
    if env_set!(c"OCERZ_WILDLOG") && (rip >= 0x8000_0000_0000 || rip < 0x10000) {
        const RN: [&str; 16] = [
            "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
            "r15",
        ];
        let mut h = [0u64; 8];
        // SAFETY: `h` holds 8.
        let n = unsafe { crate::vm::vm_riphist(h.as_mut_ptr(), 8) };
        // SAFETY: getpid(2).
        let pid = unsafe { libc::getpid() };
        let mut s = format!(
            "ocerz: WILD-LOOKUP[{}] target={} ind_src={} riphist:",
            pid,
            Hx(rip),
            Hx(crate::vm::current_dbg_ind_src())
        );
        for v in &h[..n as usize] {
            s.push_str(&format!(" {}", Hx(*v)));
        }
        s.push_str(&format!("\n  WILD-GPR[{pid}]"));
        for (g, name) in RN.iter().enumerate() {
            s.push_str(&format!(" {}={}", name, Hx(crate::vm::current_guest_gpr(g as i32))));
        }
        diag!("{}\n", s);
    }
    core::ptr::null_mut()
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

/// C `static int g_gblk_off` (src/jit.c:2877).
pub(super) static G_GBLK_OFF: AtomicI32 = AtomicI32::new(-1);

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

/// C `static int g_xlive_log` (src/jit.c:3045).
pub(super) static G_XLIVE_LOG: AtomicI32 = AtomicI32::new(-1);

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

/// C `RF_OFF` (src/jit.c:3521): the offset of the cpu's `rflags`, which translated code addresses off x20.
pub(super) const RF_OFF: u32 = core::mem::offset_of!(Cpu, rflags) as u32;

/// C `RIP_OFF` (src/jit.c:3522): the offset of the cpu's `rip`, which translated code addresses off x20.
pub(super) const RIP_OFF: u32 = core::mem::offset_of!(Cpu, rip) as u32;

/// C `SIDE_BLK_OFF` (src/jit.c:3523): the offset of the cpu's `side_blk`, which translated code addresses off x20.
pub(super) const SIDE_BLK_OFF: u32 = core::mem::offset_of!(Cpu, side_blk) as u32;

/// C `SIDE_IDX_OFF` (src/jit.c:3524): the offset of the cpu's `side_idx`, which translated code addresses off x20.
pub(super) const SIDE_IDX_OFF: u32 = core::mem::offset_of!(Cpu, side_idx) as u32;

/// C `INT_OFF` (src/jit.c:3526): the offset of the cpu's `interrupt`, which translated code addresses off x20.
pub(super) const INT_OFF: u32 = core::mem::offset_of!(Cpu, interrupt) as u32;

/// C `GPR_OFF` (src/jit.c:3527): the offset of guest register `r` in the cpu (gpr is its first field).
pub(super) const fn gpr_off(r: u32) -> u32 {
    r * 8
}

/// C `CC_SRC_OFF` (src/jit.c:3529): the offset of the cpu's `cc_src`, which translated code addresses off x20.
pub(super) const CC_SRC_OFF: u32 = core::mem::offset_of!(Cpu, cc_src) as u32;

/// C `CC_DST_OFF` (src/jit.c:3530): the offset of the cpu's `cc_dst`, which translated code addresses off x20.
pub(super) const CC_DST_OFF: u32 = core::mem::offset_of!(Cpu, cc_dst) as u32;

/// C `CC_OP_OFF` (src/jit.c:3531): the offset of the cpu's `cc_op`, which translated code addresses off x20.
pub(super) const CC_OP_OFF: u32 = core::mem::offset_of!(Cpu, cc_op) as u32;

/// C `RAS_TOP_OFF` (src/jit.c:3533): the offset of the cpu's `ras_top`, which translated code addresses off x20.
pub(super) const RAS_TOP_OFF: u32 = core::mem::offset_of!(Cpu, ras_top) as u32;

/// C `FCMP_MEM_OFF` (src/jit.c:3534): the offset of the cpu's `jit_fcmp_mem`, which translated code addresses off x20.
pub(super) const FCMP_MEM_OFF: u32 = core::mem::offset_of!(Cpu, jit_fcmp_mem) as u32;

/// C `RAS_OFF` (src/jit.c:3535): the offset of the cpu's `ras`, which translated code addresses off x20.
pub(super) const RAS_OFF: u32 = core::mem::offset_of!(Cpu, ras) as u32;

/// C `JIT_FP_OFF` (src/jit.c:3536): the offset of the cpu's `jit_fp`, which translated code addresses off x20.
pub(super) const JIT_FP_OFF: u32 = core::mem::offset_of!(Cpu, jit_fp) as u32;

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

/// C `static int g_no_inline_imul` (src/jit.c:5079).
pub(super) static G_NO_INLINE_IMUL: AtomicI32 = AtomicI32::new(-1);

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

/// A block's entry as a code address (C casts `b->code` to `const uint32_t *`).
pub(super) fn blk_code(b: &JitBlock) -> *const u32 {
    b.code.map_or(core::ptr::null(), |f| f as *const u32)
}

/// The four-instruction movz/movk form of a 64-bit constant, which a relocation can rewrite.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_imm64_wide(b: *mut A64Buf, rd: i32, value: u64) {
    use crate::a64emit::{a64_movk, a64_movz};
    // SAFETY: per the contract.
    unsafe {
        a64_movz(b, rd, value as u16, 0);
        a64_movk(b, rd, (value >> 16) as u16, 1);
        a64_movk(b, rd, (value >> 32) as u16, 2);
        a64_movk(b, rd, (value >> 48) as u16, 3);
    }
}

/// The open-addressing slot a key hashes to in a table of `cap` (a power of two).
fn noload_slot(key: u64, cap: usize) -> usize {
    (key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 20) as usize & (cap - 1)
}

/// The slot a key hashes to in a 2^18-entry mark set.
fn mark_slot(key: u64) -> usize {
    (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 46) as usize & ((1 << 18) - 1)
}

/// Whether `key` is in an open-addressed mark set of 2^18 words.
fn mark_has(t: &[u64; 262_144], key: u64) -> bool {
    let mut i = mark_slot(key);
    for _ in 0..t.len() {
        let v = t[i];
        if v == key {
            return true;
        }
        if v == 0 {
            return false;
        }
        i = (i + 1) & (t.len() - 1);
    }
    false
}

/// `key` put in an open-addressed mark set: Some(true) when it was added, Some(false) when it was there, None
/// when the set is full.
fn mark_put(t: &mut [u64; 262_144], key: u64) -> Option<bool> {
    let mut i = mark_slot(key);
    for _ in 0..t.len() {
        let v = t[i];
        if v == key {
            return Some(false);
        }
        if v == 0 {
            t[i] = key;
            return Some(true);
        }
        i = (i + 1) & (t.len() - 1);
    }
    None
}

/// The lowspec mark set's words, read and written atomically: the fault handler adds to it.
fn ls_words() -> &'static [AtomicU64] {
    // SAFETY: `AtomicU64` has the layout of `u64`, and every access to the set goes through these atomics.
    unsafe { core::slice::from_raw_parts(G_LS_MARKS.get().cast::<AtomicU64>(), LS_N as usize) }
}

/// The name C's run-state switch gives a thread_basic_info run state.
fn run_state_name(s: i32) -> &'static str {
    match s {
        1 => "RUNNING",
        2 => "STOPPED",
        3 => "WAITING",
        4 => "UNINTERRUPTIBLE",
        5 => "HALTED",
        _ => "?",
    }
}

/// OCERZ_JITLOCKLOG: the JIT lock's waits and holders are counted and long waits reported.
fn jl_log() -> bool {
    env_set!(c"OCERZ_JITLOCKLOG")
}

/// The JIT lock taken, for jl_acquire and jl_lock_step.
fn jl_take(phase: i32, rip: u64, warn: &core::ffi::CStr) {
    crate::globals::CRITICAL_DEPTH.with(|d| d.set(d.get() + 1));
    if JL_HELD.get() != 0 {
        // SAFETY: a C string.
        unsafe { jl_recursive_warn(warn.as_ptr()) };
    }
    // SAFETY: pthread_mutex_trylock(3) on the static lock.
    if unsafe { libc::pthread_mutex_trylock(JIT_LOCK.get()) } != 0 {
        jl_wait();
    }
    if jl_log() {
        G_JL_ACQ.fetch_add(1, Relaxed);
        G_JL_OWNER.store(jl_tid(), Relaxed);
        G_JL_SINCE.store(crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW), Relaxed);
        G_JL_RIP.store(rip, Relaxed);
        G_JL_PHASE.store(phase, Relaxed);
    }
    JL_HELD.set(JL_HELD.get() + 1);
}

/// The JIT lock given back, for jl_release and jl_unlock_step.
fn jl_give() {
    JL_HELD.set(JL_HELD.get() - 1);
    // SAFETY: the lock is held by this thread.
    unsafe { libc::pthread_mutex_unlock(JIT_LOCK.get()) };
    crate::globals::CRITICAL_DEPTH.with(|d| d.set(d.get() - 1));
}

/// C `g_llh_hreg` (src/jit.c:2234): the host register each slot of the Wine layout's hoist holds its base in.
pub(super) const LLH_HREG: [i32; 3] = [JMEMBASE as i32, JMEMBASE2 as i32, JMEMBASE3 as i32];

/// jit_exec_one's body, given its caller's return address.
unsafe extern "C" fn exec_one_ret(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn, ret: *const c_void) -> i32 {
    // SAFETY: per jit_exec_one's contract.
    unsafe { jit_exec_one_parked(vm, cpu, insn, ret) }
}

/// jit_exec_one_at's body, given its caller's return address.
unsafe extern "C" fn exec_one_at_ret(
    vm: *mut Vm,
    cpu: *mut Cpu,
    b: *const JitBlock,
    idx: u64,
    ret: *const c_void,
) -> i32 {
    // SAFETY: per jit_exec_one_at's contract.
    unsafe { jit_exec_one_parked(vm, cpu, blk_insn_full(b, idx as i32), ret) }
}
