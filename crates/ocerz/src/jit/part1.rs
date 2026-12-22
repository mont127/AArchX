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

use crate::a64emit::*;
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
pub(super) const JFF_NONE: u8 = 0;

/// C `JFF_LOGIC_RESULT` (src/jit.c).
pub(super) const JFF_LOGIC_RESULT: u8 = 1;

/// C `JFF_ADD_RESULT_SRC` (src/jit.c).
pub(super) const JFF_ADD_RESULT_SRC: u8 = 2;

/// C `JFF_ADD_INC_RESULT_SRC` (src/jit.c).
pub(super) const JFF_ADD_INC_RESULT_SRC: u8 = 3;

/// C `JFF_SUB_RESULT_SRC` (src/jit.c).
pub(super) const JFF_SUB_RESULT_SRC: u8 = 4;

/// C `JFF_CMP_OPS` (src/jit.c).
pub(super) const JFF_CMP_OPS: u8 = 5;

/// C `JFF_TEST_OPS` (src/jit.c).
pub(super) const JFF_TEST_OPS: u8 = 6;

/// C `JFF_NEG_RESULT` (src/jit.c).
pub(super) const JFF_NEG_RESULT: u8 = 7;

/// C `JFF_INC_CF0` (src/jit.c).
pub(super) const JFF_INC_CF0: u8 = 8;

/// C `JFF_DEC_CF0` (src/jit.c).
pub(super) const JFF_DEC_CF0: u8 = 9;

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
pub(super) const JIT_MAX_EDGES: usize = 8;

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
pub(super) const CONT_TAG: i32 = -5;

/// C `CONT_PROMOTE` (src/jit.c:972).
pub(super) const CONT_PROMOTE: i32 = 4096;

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
pub(super) const EDGE_XBLOCK: u8 = 0;

/// C `EDGE_SELFLOOP` (src/jit.c).
pub(super) const EDGE_SELFLOOP: i64 = 1;

/// C `EDGE_BODY` (src/jit.c).
pub(super) const EDGE_BODY: u8 = 2;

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
pub(super) const PE_MAX: i32 = 48;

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
pub(super) const TCR_SYM: i32 = 1;

/// C `TCR_COMMPAGE` (src/jit.c).
pub(super) const TCR_COMMPAGE: i32 = 2;

/// C `TCR_BUCKETS` (src/jit.c).
pub(super) const TCR_BUCKETS: i32 = 3;

/// C `TCR_LEAF` (src/jit.c).
pub(super) const TCR_LEAF: i32 = 4;

/// C `TCR_DSTUB` (src/jit.c).
pub(super) const TCR_DSTUB: i32 = 5;

/// C `TCR_BLK` (src/jit.c).
pub(super) const TCR_BLK: i32 = 6;

/// C `TCR_INSN` (src/jit.c).
pub(super) const TCR_INSN: i32 = 7;

/// C `TCR_PROF` (src/jit.c).
pub(super) const TCR_PROF: i32 = 8;

/// C `TCR_RASSLOT` (src/jit.c).
pub(super) const TCR_RASSLOT: i32 = 9;

/// C `TCR_PSC` (src/jit.c).
pub(super) const TCR_PSC: i32 = 10;

/// C `TCR_RASCELL` (src/jit.c).
pub(super) const TCR_RASCELL: i32 = 11;

/// C `TCR_IMG` (src/jit.c).
pub(super) const TCR_IMG: i32 = 12;

/// C `TCS_FLAGS_MATERIALIZE` (src/jit.c).
pub(super) const TCS_FLAGS_MATERIALIZE: u64 = 0;

/// C `TCS_RAS_PUSH` (src/jit.c).
pub(super) const TCS_RAS_PUSH: u64 = 1;

/// C `TCS_EXEC_ONE` (src/jit.c).
pub(super) const TCS_EXEC_ONE: u64 = 2;

/// C `TCS_EXEC_ONE_AT` (src/jit.c).
pub(super) const TCS_EXEC_ONE_AT: u64 = 3;

/// C `TCS_JGB_TRAP` (src/jit.c).
pub(super) const TCS_JGB_TRAP: u64 = 4;

/// C `TCS_RETIRE_COUNT` (src/jit.c).
pub(super) const TCS_RETIRE_COUNT: u64 = 5;

/// C `TCS_EXEC_RUN_AT` (src/jit.c).
pub(super) const TCS_EXEC_RUN_AT: u64 = 6;

/// C `TCS_N` (src/jit.c).
pub(super) const TCS_N: u64 = 7;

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
pub(super) const TC_RELOC_MAX: usize = 1024;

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
pub(super) const RASLIT_MAX: i32 = 96;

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
pub(super) unsafe extern "C" fn tc_img_imm(b: *mut A64Buf, rd: i32, value: u64) {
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
pub(super) const TC_DLOG_MAX: usize = 4096;

/// C `TC_DBYTES_MAX` (src/jit.c:1374).
pub(super) const TC_DBYTES_MAX: usize = 64 << 10;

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
pub(super) const COLD_EXIT_MAX: i32 = 24;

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
pub(super) unsafe extern "C" fn split_island(at: *mut u32, target: *mut u32) -> *mut u32 {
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
pub(super) const SIDE_MAX: i32 = 6;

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
pub(super) const PROBE_BIT: i32 = 10;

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
pub(super) const JMEMBASE: i32 = 17;

/// C `JMEMAUX` (src/jit.c:2193).
pub(super) const JMEMAUX: i32 = 29;

/// C `WLIM` (src/jit.c:2195).
pub(super) const WLIM: i32 = 29;

/// C `JMEMBASE2` (src/jit.c:2197).
pub(super) const JMEMBASE2: i32 = 16;

/// C `JMEMBASE3` (src/jit.c:2198).
pub(super) const JMEMBASE3: i32 = 30;

/// C `LLH_MAX` (src/jit.c:2232).
pub(super) const LLH_MAX: usize = 3;

/// C `LLH_REACH` (src/jit.c:2233).
pub(super) const LLH_REACH: u64 = 1u64 << 31u64;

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
        return JMEMBASE;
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
pub(super) const JGB: i32 = 0;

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
            a64_mov_imm64(b, JGB, crate::mem::GUEST_BASE.load(Relaxed));
        } else if G_LOWPTR.load(Relaxed) != 0 {
            a64_ldr(b, 8, JGB, 20, LOW_DELTA_OFF);
        } else if G_LOWSTACK.load(Relaxed) != 0 {
            emit_stack_delta(b);
        } else if G_M32LOW.load(Relaxed) != 0 {
            a64_mov_imm64(b, JGB, crate::mem::LOW_BASE.load(Relaxed));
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
    let h = tag.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    ((h >> 40) & (INVMAP_SLOTS - 1)) as u32
}

/// Port of C `invmap_mask` (src/jit.c:2732): the granules of [lo, hi) within a region.
pub(super) fn invmap_mask(region: u64, lo: u64, hi: u64) -> u64 {
    let rlo = region << INVMAP_RSHIFT;
    let rhi = rlo + (1 << INVMAP_RSHIFT);
    let a = lo.max(rlo);
    let b = hi.min(rhi);
    let g0 = ((a - rlo) >> INVMAP_GSHIFT) as u32;
    let g1 = ((b - 1 - rlo) >> INVMAP_GSHIFT) as u32;
    if g1.wrapping_sub(g0) >= 63 {
        !0
    } else {
        ((1u64 << (g1 - g0 + 1)) - 1) << g0
    }
}

/// Port of C `invmap_add` (src/jit.c:2742): the granules a block covers, by region.
///
/// # Safety
///
/// `jit` valid, under the JIT lock.
pub(super) unsafe fn invmap_add(jit: *mut Jit, lo: u64, hi: u64) {
    // SAFETY: per the contract.
    let j = unsafe { &mut *jit };
    let mask = INVMAP_SLOTS as u32 - 1;
    for r in lo >> INVMAP_RSHIFT..=(hi - 1) >> INVMAP_RSHIFT {
        let tag = r + 1;
        let m = invmap_mask(r, lo, hi);
        let mut i = invmap_slot(tag);
        let mut tomb = -1i32;
        let mut done = false;
        for _ in 0..INVMAP_PROBE {
            let e = &mut j.invmap[i as usize];
            if e.tag == INVMAP_TOMB as u64 {
                if tomb < 0 {
                    tomb = i as i32;
                }
                i = (i + 1) & mask;
                continue;
            }
            if e.tag == 0 {
                if tomb >= 0 {
                    i = tomb as u32;
                }
                j.invmap[i as usize].tag = tag;
            }
            let e = &mut j.invmap[i as usize];
            if e.tag == tag {
                e.bits |= m;
                done = true;
                break;
            }
            i = (i + 1) & mask;
        }
        if done {
            continue;
        }
        if tomb >= 0 {
            j.invmap[tomb as usize].tag = tag;
            j.invmap[tomb as usize].bits = m;
            continue;
        }
        j.invmap_full = 1;
    }
}

/// Port of C `invmap_clear_range` (src/jit.c:2766): whole granules of [lo, hi) no longer hold code.
///
/// # Safety
///
/// `jit` valid, under the JIT lock.
pub(super) unsafe fn invmap_clear_range(jit: *mut Jit, lo: u64, hi: u64) {
    // SAFETY: per the contract.
    let j = unsafe { &mut *jit };
    let g = 1u64 << INVMAP_GSHIFT;
    let clo = (lo + g - 1) & !(g - 1);
    let chi = hi & !(g - 1);
    if clo >= chi || j.invmap_full != 0 {
        return;
    }
    if ((chi - 1) >> INVMAP_RSHIFT) - (clo >> INVMAP_RSHIFT) >= INVMAP_MAX_SPAN {
        return;
    }
    let mask = INVMAP_SLOTS as u32 - 1;
    for r in clo >> INVMAP_RSHIFT..=(chi - 1) >> INVMAP_RSHIFT {
        let tag = r + 1;
        let m = invmap_mask(r, clo, chi);
        let mut i = invmap_slot(tag);
        for _ in 0..INVMAP_PROBE {
            let e = &mut j.invmap[i as usize];
            if e.tag == 0 {
                break;
            }
            if e.tag == tag {
                e.bits &= !m;
                if e.bits == 0 {
                    e.tag = INVMAP_TOMB as u64;
                }
                break;
            }
            i = (i + 1) & mask;
        }
    }
}

/// Port of C `invmap_may_hold` (src/jit.c:2789): whether any block may cover [lo, hi).
///
/// # Safety
///
/// `jit` valid, under the JIT lock.
pub(super) unsafe fn invmap_may_hold(jit: *const Jit, lo: u64, hi: u64) -> i32 {
    // SAFETY: per the contract.
    let j = unsafe { &*jit };
    let r0 = lo >> INVMAP_RSHIFT;
    let r1 = (hi - 1) >> INVMAP_RSHIFT;
    if env_set!(c"OCERZ_NO_INVMAP") || j.invmap_full != 0 || r1 - r0 >= INVMAP_MAX_SPAN {
        return 1;
    }
    let mask = INVMAP_SLOTS as u32 - 1;
    for r in r0..=r1 {
        let tag = r + 1;
        let m = invmap_mask(r, lo, hi);
        let mut i = invmap_slot(tag);
        for _ in 0..INVMAP_PROBE {
            let e = &j.invmap[i as usize];
            if e.tag == 0 {
                break;
            }
            if e.tag == tag {
                if e.bits & m != 0 {
                    return 1;
                }
                break;
            }
            i = (i + 1) & mask;
        }
    }
    0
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
    let t = gran4();
    let mask = GRAN4_SLOTS as usize - 1;
    let mut i = (row.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize & mask;
    for _ in 0..32 {
        if t[i].row == row || (t[i].row == 0 && t[i].count == 0) {
            t[i].row = row;
            t[i].count += d;
            return;
        }
        i = (i + 1) & mask;
    }
    G_GRAN_DEGENERATE.store(1, Relaxed);
}

/// Port of C `gran4_count` (src/jit.c:2826).
pub(super) fn gran4_count(row: u64) -> i32 {
    let t = gran4();
    let mask = GRAN4_SLOTS as usize - 1;
    let mut i = (row.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize & mask;
    for _ in 0..32 {
        if t[i].row == row {
            return t[i].count;
        }
        if t[i].row == 0 && t[i].count == 0 {
            return 0;
        }
        i = (i + 1) & mask;
    }
    1
}

/// Port of C `gran_bump` (src/jit.c:2835).
pub(super) fn gran_bump(rip: u64, d: i32) {
    let page = rip >> INVMAP_GSHIFT;
    gran4_bump(page >> 6, d);
    let t = gran();
    let mask = GRAN_SLOTS as usize - 1;
    let mut i = (page.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as usize & mask;
    for _ in 0..32 {
        if t[i].page == page || (t[i].page == 0 && t[i].count == 0) {
            t[i].page = page;
            t[i].count += d;
            return;
        }
        i = (i + 1) & mask;
    }
    G_GRAN_DEGENERATE.store(1, Relaxed);
}

/// Port of C `gran_fine_any` (src/jit.c:2849).
pub(super) fn gran_fine_any(p0: u64, p1: u64) -> i32 {
    let t = gran();
    let mask = GRAN_SLOTS as usize - 1;
    for p in p0..=p1 {
        let mut i = (p.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as usize & mask;
        for _ in 0..32 {
            if t[i].page == p {
                if t[i].count > 0 {
                    return 1;
                }
                break;
            }
            if t[i].page == 0 && t[i].count == 0 {
                break;
            }
            i = (i + 1) & mask;
        }
    }
    0
}

/// Port of C `gran_any` (src/jit.c:2860): whether any block covers a granule of [lo, hi).
pub(super) fn gran_any(lo: u64, hi: u64) -> i32 {
    if G_GRAN_DEGENERATE.load(Relaxed) != 0 {
        return 1;
    }
    let p0 = lo >> INVMAP_GSHIFT;
    let p1 = (hi - 1) >> INVMAP_GSHIFT;
    if p1 - p0 < 64 {
        return gran_fine_any(p0, p1);
    }
    for r in p0 >> 6..=p1 >> 6 {
        if gran4_count(r) <= 0 {
            continue;
        }
        let f0 = (r << 6).max(p0);
        let f1 = ((r << 6) + 63).min(p1);
        if gran_fine_any(f0, f1) != 0 {
            return 1;
        }
    }
    0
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

/// Port of C `gblk_slot` (src/jit.c:2881): a granule's list slot; -1 none (not creating), -2 no room.
pub(super) fn gblk_slot(page: u64, create: i32) -> i32 {
    let t = gblk();
    let mask = GBLK_SLOTS as usize - 1;
    let mut i = (page.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as usize & mask;
    let mut f = -1i32;
    for _ in 0..64 {
        if t[i].page == page + 1 {
            return i as i32;
        }
        if t[i].page == 0 {
            if f < 0 {
                f = i as i32;
            }
            break;
        }
        if f < 0 && t[i].n == 0 {
            f = i as i32;
        }
        i = (i + 1) & mask;
    }
    if create == 0 {
        return -1;
    }
    if f < 0 {
        return -2;
    }
    t[f as usize].page = page + 1;
    f
}

/// Port of C `gblk_note` (src/jit.c:2895): a block added to (d > 0) or taken from a granule's list.
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn gblk_note(page: u64, b: *mut JitBlock, d: i32) {
    if G_GBLK_OFF.load(Relaxed) != 0 {
        return;
    }
    let t = gblk();
    // SAFETY: the overflow list, under the JIT lock.
    let ovf = unsafe { &mut *G_GBLK_OVF.get() };
    let s = gblk_slot(page, i32::from(d > 0));
    // SAFETY: list storage is ours, under the JIT lock.
    unsafe {
        if d > 0 {
            if s >= 0 {
                let e = &mut t[s as usize];
                if e.n == e.cap {
                    let nc = if e.cap != 0 { e.cap * 2 } else { 8 };
                    let nv: *mut *mut JitBlock = libc::realloc(e.v.cast(), nc as usize * 8).cast();
                    if !nv.is_null() {
                        e.v = nv;
                        e.cap = nc;
                    }
                }
                if e.n < e.cap {
                    *e.v.add(e.n as usize) = b;
                    e.n += 1;
                    return;
                }
            }
            let novf = G_GBLK_NOVF.load(Relaxed);
            if u64::from(novf) == GBLK_OVF {
                G_GBLK_OFF.store(1, Relaxed);
                return;
            }
            ovf[novf as usize].page = page;
            ovf[novf as usize].b = b;
            G_GBLK_NOVF.store(novf + 1, Relaxed);
            return;
        }
        if s >= 0 {
            let e = &mut t[s as usize];
            for j in 0..e.n as usize {
                if *e.v.add(j) == b {
                    e.n -= 1;
                    *e.v.add(j) = *e.v.add(e.n as usize);
                    return;
                }
            }
        }
        let novf = G_GBLK_NOVF.load(Relaxed) as usize;
        for j in 0..novf {
            if ovf[j].page == page && ovf[j].b == b {
                ovf[j] = ovf[novf - 1];
                G_GBLK_NOVF.store(novf as u32 - 1, Relaxed);
                return;
            }
        }
    }
}

/// Port of C `gran_block` (src/jit.c:2923): a block's runs of instructions counted in (d > 0) or out of the
/// granule tables.
///
/// # Safety
///
/// `b` valid; under the JIT lock.
pub(super) unsafe fn gran_block(b: *mut JitBlock, d: i32) {
    // SAFETY: per the contract.
    unsafe {
        let n = (*b).n_insns;
        if n <= 0 {
            return;
        }
        if G_GBLK_OFF.load(Relaxed) < 0 {
            G_GBLK_OFF.store(i32::from(getenv(c"OCERZ_INV_SCAN").is_some()), Relaxed);
        }
        let mut lo = blk_insn_rip(b, 0);
        let mut hi = lo + u64::from(blk_insn_len(b, 0));
        for i in 1..=n {
            if i < n && blk_insn_rip(b, i) == hi {
                hi += u64::from(blk_insn_len(b, i));
                continue;
            }
            for p in lo >> INVMAP_GSHIFT..=(hi - 1) >> INVMAP_GSHIFT {
                gran_bump(p << INVMAP_GSHIFT, d);
                gblk_note(p, b, d);
            }
            if i < n {
                lo = blk_insn_rip(b, i);
                hi = lo + u64::from(blk_insn_len(b, i));
            }
        }
    }
}

/// Port of C `gran_clear_all` (src/jit.c:2937).
pub(super) fn gran_clear_all() {
    gran().iter_mut().for_each(|e| *e = GGranT { page: 0, count: 0 });
    gran4().iter_mut().for_each(|e| *e = GGran4T { row: 0, count: 0 });
    G_GRAN_DEGENERATE.store(0, Relaxed);
    for e in gblk().iter_mut() {
        // SAFETY: the list storage is ours, under the JIT lock.
        unsafe { libc::free(e.v.cast()) };
        e.page = 0;
        e.n = 0;
        e.cap = 0;
        e.v = core::ptr::null_mut();
    }
    G_GBLK_NOVF.store(0, Relaxed);
    G_GBLK_OFF.store(i32::from(getenv(c"OCERZ_INV_SCAN").is_some()), Relaxed);
}

/// Port of C `shrink_edges` (src/jit.c:2949).
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn shrink_edges(b: *mut JitBlock) {
    // SAFETY: per the contract; the edge array is the block's own allocation unless it is in a slab.
    unsafe {
        let n = if (*b).n_edges != 0 { u64::from((*b).n_edges) } else { 1 };
        if !(*b).edges.is_null() && (*b).slab == 0 && (n as usize) < JIT_MAX_EDGES {
            let p = libc::realloc((*b).edges.cast(), n as usize * size_of::<JitBlockEdges>());
            if !p.is_null() {
                (*b).edges = p.cast();
            }
        }
    }
}

/// Port of C `block_gspan` (src/jit.c:2967): the least and the end of the greatest guest address b's
/// instructions cover (a spliced callee lies anywhere).
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn block_gspan(b: *mut JitBlock) {
    let (mut lo, mut hi) = (u64::MAX, 0u64);
    // SAFETY: per the contract.
    unsafe {
        for i in 0..(*b).n_insns {
            let r = blk_insn_rip(b, i);
            let e = r + u64::from(blk_insn_len(b, i));
            lo = lo.min(r);
            hi = hi.max(e);
        }
        (*b).glo = if hi != 0 { lo } else { 0 };
        (*b).ghi = hi;
    }
}

/// Port of C `cache_insert` (src/jit.c:2979): a translated block published in the hash table, the live list, the
/// granule tables and the invalidation map, its code ranges armed against writes.
///
/// # Safety
///
/// `jit` and `b` valid, under the JIT lock.
pub(super) unsafe fn cache_insert(jit: *mut Jit, b: *mut JitBlock) {
    // SAFETY: per the contract.
    unsafe {
        shrink_edges(b);
        let j = &mut *jit;
        let h = hash_key((*b).key) as usize;
        (*b).hnext = j.buckets[h];
        atomic_ptr(&raw mut j.buckets[h]).store(b, Release);
        if j.n_live == j.cap_live {
            let nc = if j.cap_live != 0 { j.cap_live * 2 } else { 4096 };
            let nl: *mut *mut JitBlock = libc::realloc(j.live.cast(), nc * size_of::<*mut JitBlock>()).cast();
            if !nl.is_null() {
                j.live = nl;
                j.cap_live = nc;
            }
        }
        if j.n_live < j.cap_live {
            (*b).live_idx = j.n_live;
            *j.live.add(j.n_live) = b;
            j.n_live += 1;
        }
        gran_block(b, 1);
        block_gspan(b);
        let n = (*b).n_insns;
        if n > 0 {
            let mut lo = blk_insn_rip(b, 0);
            let mut hi = lo + u64::from(blk_insn_len(b, 0));
            for i in 1..=n {
                if i < n && blk_insn_rip(b, i) == hi {
                    hi += u64::from(blk_insn_len(b, i));
                    continue;
                }
                if j.code_hi == 0 {
                    j.code_lo = lo;
                    j.code_hi = hi;
                } else {
                    j.code_lo = j.code_lo.min(lo);
                    j.code_hi = j.code_hi.max(hi);
                }
                invmap_add(jit, lo, hi);
                crate::cache::ocerz_cache_arm_exec(lo, hi);
                crate::mem::ocerz_mem_arm_exec(lo, hi);
                if i < n {
                    lo = blk_insn_rip(b, i);
                    hi = lo + u64::from(blk_insn_len(b, i));
                }
            }
        }
    }
}

/// C `static int g_flush_want` (src/jit.c:3014).
pub(super) static G_FLUSH_WANT: AtomicI32 = AtomicI32::new(0);

/// Port of C `jit_table_full` (src/jit.c:3016): a JIT table is used up, so the arena is flushed at the next
/// translation.
pub(super) fn jit_table_full(what: &str) {
    static SAID: AtomicI32 = AtomicI32::new(0);
    if G_FLUSH_WANT.swap(1, Relaxed) == 0 && (SAID.fetch_add(1, Relaxed) == 0 || getenv(c"OCERZ_FLUSHLOG").is_some()) {
        diag!("ocerz: note: JIT {what} are used up; the arena is flushed at the next translation\n");
    }
}

/// Port of C `xlive_icall_dead` (src/jit.c:3038): an indirect call ends a block with its flags dead, as the
/// translator's own exit liveness has it (OCERZ_NO_XLIVE_ICALL=1 keeps them live).
///
/// # Safety
///
/// `t` valid.
pub(super) unsafe fn xlive_icall_dead(t: *const X86Insn) -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_XLIVE_ICALL").is_some());
    // SAFETY: per the contract.
    let t = unsafe { &*t };
    i32::from(
        !off && u32::from(t.op) == crate::decode::OP_CALL
            && u32::from(t.ops[0].kind) != crate::decode::OPK_IMM
            && t.mode32 == 0
            && ret_flags_live_at(t.rip) == 0,
    )
}

/// C `static int g_xlive_log` (src/jit.c:3045).
pub(super) static G_XLIVE_LOG: AtomicI32 = AtomicI32::new(-1);

/// C `XLIVE_RETDEP` (src/jit.c:3058).
pub(super) const XLIVE_RETDEP: u64 = 0x8000u64;

/// Port of C `slot_guest_target` (src/jit.c:3074): the guest function a jmp or call through a rip-relative slot
/// reaches, when the slot holds one now (in native mode only one the guest has run and the JIT has a block for).
///
/// # Safety
///
/// `o` and `out` valid.
pub(super) unsafe fn slot_guest_target(o: *const X86Operand, out: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if crate::globals::MODE.load(Relaxed) as u32 != crate::mode::MODE_NATIVE {
            return slot_read_now(o, out);
        }
        let jit = G_XLAT_JIT.load(Relaxed);
        if slot_read_now(o, out) == 0 || jit.is_null() {
            return 0;
        }
        let t = cache_lookup(jit, *out, G_XLAT_MODE32.load(Relaxed));
        i32::from(!t.is_null() && (*t).code.is_some())
    }
}

/// Port of C `slot_flow_target` (src/jit.c:3097): where a jmp through a rip-relative slot goes, for judging the
/// flags the block before it leaves: 1 guest code, 2 a host function or the bridge's trap (flags dead), 0 unknown.
///
/// # Safety
///
/// `o` and `out` valid.
pub(super) unsafe fn slot_flow_target(o: *const X86Operand, out: *mut u64) -> i32 {
    let native = crate::globals::MODE.load(Relaxed) as u32 == crate::mode::MODE_NATIVE;
    // SAFETY: per the contract.
    unsafe {
        let op = &*o;
        if native
            && u32::from(op.kind) == crate::decode::OPK_MEM
            && op.riprel != 0
            && op.size == 8
            && !env_set!(c"OCERZ_NO_SLOT_CHAIN")
        {
            let mut v = 0u64;
            if vm_read(crate::mem::ocerz_g2h(op.disp as u64) as u64, (&raw mut v).cast(), 8)
                && v == crate::dyldapi::DYLDAPI_LO + crate::dyldapi::BRIDGE_OFF
            {
                *out = v;
                return 2;
            }
        }
        if slot_read_now(o, out) == 0 {
            return 0;
        }
        if !native {
            return 1;
        }
        if crate::mem::host_in_guest_reservation(crate::mem::ocerz_g2h(*out)) != 0 {
            1
        } else {
            2
        }
    }
}

/// Port of C `slot_read_now` (src/jit.c:3124): what a rip-relative 8-byte slot holds while the block is
/// translated, when it and what it points to can be read and it is a canonical address.
///
/// # Safety
///
/// `o` and `out` valid.
pub(super) unsafe fn slot_read_now(o: *const X86Operand, out: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let op = &*o;
        if u32::from(op.kind) != crate::decode::OPK_MEM
            || op.riprel == 0
            || op.size != 8
            || env_set!(c"OCERZ_NO_SLOT_CHAIN")
        {
            return 0;
        }
        let mut v = 0u64;
        let mut probe = 0u8;
        if !vm_read(crate::mem::ocerz_g2h(op.disp as u64) as u64, (&raw mut v).cast(), 8)
            || v == 0
            || v >> 47 != 0
            || !vm_read(crate::mem::ocerz_g2h(v) as u64, &raw mut probe, 1)
        {
            return 0;
        }
        *out = v;
    }
    1
}

/// C `XLIVE_MEMO_SLOTS` (src/jit.c:3141).
pub(super) const XLIVE_MEMO_SLOTS: u64 = 8192u64;

/// C `XLIVE_MEMO_DEPS` (src/jit.c:3142).
pub(super) const XLIVE_MEMO_DEPS: u64 = 6u64;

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
    let h = (h ^ w).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^ (h >> 29)
}

/// Port of C `xlive_dep_hash` (src/jit.c:3158): a hash of the dependencies and the bytes they cover (laid end to
/// end in `bytes`).
pub(super) fn xlive_dep_hash(d: &[XliveDep], bytes: &[u8]) -> u64 {
    let mut h = 0x1319_8a2e_0370_7344u64;
    let mut at = 0usize;
    for dep in d {
        h = xlive_dep_mix(xlive_dep_mix(h, dep.pc), u64::from(dep.len));
        let (words, rest) = bytes[at..at + dep.len as usize].as_chunks::<8>();
        for w in words {
            h = xlive_dep_mix(h, u64::from_ne_bytes(*w));
        }
        for &c in rest {
            h = xlive_dep_mix(h, u64::from(c));
        }
        at += dep.len as usize;
    }
    h
}

/// C `static uint8_t[65536] g_xlive_dbuf` (src/jit.c:3176).
pub(super) static G_XLIVE_DBUF: crate::util::RacyCell<[u8; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u8; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `xlive_deps_fetch` (src/jit.c:3178): the bytes the dependencies cover, end to end in `dst`; false
/// when they do not fit or cannot be read.
pub(super) fn xlive_deps_fetch(d: &[XliveDep], dst: &mut [u8]) -> bool {
    let room = dst.len();
    let dp = dst.as_mut_ptr();
    // SAFETY: the copies stay within `dst`; a fault reading guest memory is recovered and nothing needs dropping.
    unsafe {
        decode_guarded(|| {
            let mut at = 0usize;
            for dep in d {
                let len = dep.len as usize;
                if at + len > room {
                    return false;
                }
                core::ptr::copy_nonoverlapping(crate::mem::ocerz_g2h(dep.pc).cast::<u8>(), dp.add(at), len);
                at += len;
            }
            true
        })
    }
    .unwrap_or(false)
}

/// Port of C `xlive_deps_since` (src/jit.c:3207): the guest code read since decode-log entry `start`, merged into
/// at most XLIVE_MEMO_DEPS ranges, with a hash of their bytes; XLIVE_NO_DEPS when that cannot be said.
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn xlive_deps_since(
    start: i32,
    out: &mut [XliveDep; XLIVE_MEMO_DEPS as usize],
    hash: &mut u64,
) -> u8 {
    const MAXE: i32 = 512;
    let n = G_TC_NDLOG.load(Relaxed) - start;
    if G_TC_BAD.load(Relaxed) != 0 || n <= 0 || n > MAXE {
        return XLIVE_NO_DEPS;
    }
    // SAFETY: the decode log, under the JIT lock.
    let log = unsafe { &*G_TC_DLOG.get() };
    let mut e: Vec<XliveDep> = log[start as usize..(start + n) as usize]
        .iter()
        .map(|l| XliveDep { pc: l.pc, len: l.len })
        .collect();
    e.sort_by_key(|x| x.pc);
    let mut nd = 0usize;
    for x in e {
        if nd != 0 && x.pc <= out[nd - 1].pc + u64::from(out[nd - 1].len) {
            let end = x.pc + u64::from(x.len);
            if end > out[nd - 1].pc + u64::from(out[nd - 1].len) {
                out[nd - 1].len = (end - out[nd - 1].pc) as u32;
            }
            continue;
        }
        if nd == XLIVE_MEMO_DEPS as usize {
            return XLIVE_NO_DEPS;
        }
        out[nd] = x;
        nd += 1;
    }
    // SAFETY: the scratch buffer, under the JIT lock.
    let dbuf = unsafe { &mut *G_XLIVE_DBUF.get() };
    if !xlive_deps_fetch(&out[..nd], dbuf) {
        return XLIVE_NO_DEPS;
    }
    *hash = xlive_dep_hash(&out[..nd], dbuf);
    nd as u8
}

/// Port of C `xlive_deps_replay` (src/jit.c:3237): a memo entry's dependencies logged again as if decoded now,
/// when their bytes still hash to `want`.
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn xlive_deps_replay(d: &[XliveDep], want: u64) -> bool {
    let ndlog = G_TC_NDLOG.load(Relaxed);
    let nbytes = G_TC_NBYTES.load(Relaxed) as usize;
    // SAFETY: the decode log and its byte store, under the JIT lock.
    let (log, bytes) = unsafe { (&mut *G_TC_DLOG.get(), &mut *G_TC_DBYTES.get()) };
    if ndlog as usize + d.len() > TC_DLOG_MAX
        || !xlive_deps_fetch(d, &mut bytes[nbytes..])
        || xlive_dep_hash(d, &bytes[nbytes..]) != want
    {
        return false;
    }
    let (mut nl, mut nb) = (ndlog as usize, nbytes as u32);
    for dep in d {
        log[nl].pc = dep.pc;
        log[nl].at = nb;
        log[nl].len = dep.len;
        nl += 1;
        nb += dep.len;
    }
    G_TC_NDLOG.store(nl as i32, Relaxed);
    G_TC_NBYTES.store(nb, Relaxed);
    true
}

/// Port of C `xlive_decode_entry_d` (src/jit.c:3252): the flags live on entry to the code at `rip`, found by
/// decoding it (and, up to OCERZ_XLIVE_DEPTH, its successors), memoized by address and first bytes.
pub(super) fn xlive_decode_entry_d(rip: u64, depth: i32) -> u64 {
    let maxd = cached!(i64, crate::util::env_int(c"OCERZ_XLIVE_DEPTH").unwrap_or(3));
    let memo_on = cached!(bool, getenv(c"OCERZ_NO_XLIVE_MEMO").is_none());
    let mode32 = G_XLAT_MODE32.load(Relaxed);
    let mkey = ((rip << 4) | ((depth as u64) << 1) | u64::from(mode32 != 0)) + 1;
    let mgen = JIT_RETIRE_COUNT.load(Relaxed);
    let mslot = (mkey.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 51) as usize & (XLIVE_MEMO_SLOTS as usize - 1);
    // SAFETY: the memo, under the JIT lock; no reference to it is held across the recursion below.
    let memo = unsafe { (&raw mut (*G_XLIVE_MEMO.get())[0]).add(mslot) };
    let mut head = [0u8; 16];
    let mut have_head = false;
    let dstart = G_TC_NDLOG.load(Relaxed);
    let dbar = G_TC_DBAR.load(Relaxed);
    G_TC_DBAR.store(dstart, Relaxed);
    if memo_on {
        let hp = head.as_mut_ptr();
        // SAFETY: 16 bytes into `head`; a fault is recovered.
        have_head = unsafe {
            decode_guarded(|| core::ptr::copy_nonoverlapping(crate::mem::ocerz_g2h(rip).cast::<u8>(), hp, 16))
        }
        .is_some();
        // SAFETY: under the JIT lock.
        unsafe {
            if have_head && (*memo).key == mkey && (*memo).gen_ == mgen && (*memo).head == head {
                let nd = (*memo).nd;
                let dep = (*memo).dep;
                if G_TC_REC.load(Relaxed) == 0
                    || (nd != XLIVE_NO_DEPS && xlive_deps_replay(&dep[..nd as usize], (*memo).dhash))
                {
                    G_TC_DBAR.store(dbar, Relaxed);
                    return (*memo).live;
                }
            }
        }
    }
    let no_kill = cached!(bool, getenv(c"OCERZ_NO_XLIVE_KILL").is_some());
    // SAFETY: X86Insn is plain integers.
    let mut insns: [X86Insn; JIT_MAX_BLOCK_INSNS as usize] = unsafe { core::mem::zeroed() };
    let ip = insns.as_mut_ptr();
    let mut count = 0usize;
    let np = &raw mut count;
    // SAFETY: writes stay within `insns`; the count is written through so that it survives a recovered fault;
    // nothing held across one needs dropping.
    unsafe {
        decode_guarded(|| {
            let mut pc = rip;
            let mut killed = 0u64;
            let mut n = 0usize;
            while n < JIT_MAX_BLOCK_INSNS as usize {
                if jit_decode(pc, ip.add(n), mode32) != crate::types::OK {
                    break;
                }
                let insn = ip.add(n);
                let len = (*insn).len;
                n += 1;
                np.write_volatile(n);
                if is_terminator(u32::from((*insn).op)) != 0 {
                    break;
                }
                if !no_kill {
                    let (mut def, mut used) = (0u64, 0u64);
                    crate::flags_live::flags_defuse(insn, &raw mut def, &raw mut used);
                    killed |= def;
                    if killed & crate::flags_live::FL_ALL == crate::flags_live::FL_ALL {
                        break;
                    }
                }
                pc += u64::from(len);
            }
        });
    }
    // SAFETY: `np` is `count`, written above.
    let n = unsafe { np.read_volatile() };
    if n == 0 {
        G_TC_DBAR.store(dbar, Relaxed);
        return crate::flags_live::FL_ALL;
    }
    let jit = G_XLAT_JIT.load(Relaxed);
    let mut live = crate::flags_live::FL_ALL;
    // A block whose jcc or jmp goes back to its own start: what is live there is what this block reads before
    // writing, on its way to its other successor or round again, the least fixed point from nothing
    // (OCERZ_NO_XLIVE_SELF=1 follows the edge as any other).
    let no_self = cached!(bool, getenv(c"OCERZ_NO_XLIVE_SELF").is_some());
    let mut looped = false;
    let t = &insns[n - 1];
    let top = u32::from(t.op);
    let imm0 = u32::from(t.ops[0].kind) == crate::decode::OPK_IMM;
    // SAFETY: `jit` null or the translating thread's; `t` and the operand are the block's last instruction.
    unsafe {
        if i64::from(depth) < maxd && is_terminator(top) != 0 {
            let mut slot_to = 0u64;
            let to_self = !no_self
                && (top == crate::decode::OP_JMP || top == crate::decode::OP_JCC)
                && imm0
                && t.ops[0].imm == rip;
            let next = t.rip + u64::from(t.len);
            if to_self {
                looped = true;
                live = if top == crate::decode::OP_JCC {
                    xlive_succ_live_d(jit, next, depth + 1)
                } else {
                    0
                };
            } else if (top == crate::decode::OP_JMP || top == crate::decode::OP_CALL) && imm0 {
                live = xlive_succ_live_d(jit, t.ops[0].imm, depth + 1);
            } else {
                let slot_kind = if top == crate::decode::OP_JMP && t.mode32 == 0 {
                    slot_flow_target(&raw const t.ops[0], &raw mut slot_to)
                } else {
                    0
                };
                if slot_kind != 0 {
                    live = if slot_kind == 2 {
                        0
                    } else {
                        xlive_succ_live_d(jit, slot_to, depth + 1)
                    };
                } else if jmp_reg_flags_dead(insns.as_ptr(), n as i32) != 0 || xlive_icall_dead(t) != 0 {
                    live = 0;
                } else if top == crate::decode::OP_JCC && imm0 {
                    live = xlive_succ_live_d(jit, t.ops[0].imm, depth + 1) | xlive_succ_live_d(jit, next, depth + 1);
                }
            }
        }
    }
    if is_terminator(top) != 0
        && top == crate::decode::OP_RET
        && mode32 == 0
        && ret_flags_live_at(t.rip) == 0
        && !env_set!(c"OCERZ_NO_RET_RESOLVE")
    {
        live = if env_set!(c"OCERZ_RET_FLAGS_DEAD") {
            0
        } else {
            XLIVE_RETDEP
        };
    }
    let out = live;
    let mut inn = 0u64;
    loop {
        // SAFETY: `insns` holds `n` decoded instructions.
        live = unsafe { xlive_resolve(out | inn, insns.as_ptr(), n as i32 - 1) };
        for i in (0..n).rev() {
            let (mut def, mut used) = (0u64, 0u64);
            // SAFETY: as above.
            unsafe { crate::flags_live::flags_defuse(&raw const insns[i], &raw mut def, &raw mut used) };
            live = (live & !def) | used;
        }
        if !looped || live == inn {
            break;
        }
        inn = live;
    }
    if xlive_log() {
        diag!(
            "ocerz: XLIVE rip={} depth={depth} n={n} term={top} live={}\n",
            Hx(rip),
            Hx(live)
        );
    }
    if have_head {
        // SAFETY: the memo, under the JIT lock.
        unsafe {
            (*memo).key = mkey;
            (*memo).live = live;
            (*memo).gen_ = mgen;
            (*memo).head = head;
            (*memo).nd = if G_TC_REC.load(Relaxed) != 0 {
                xlive_deps_since(dstart, &mut (*memo).dep, &mut (*memo).dhash)
            } else {
                XLIVE_NO_DEPS
            };
        }
    }
    G_TC_DBAR.store(dbar, Relaxed);
    live
}

/// Port of C `canonical_body_successor` (src/jit.c:3383): whether the code at `rip` ends in a jcc or jmp.
pub(super) fn canonical_body_successor(rip: u64) -> i32 {
    let term = decoded_terminator(rip);
    i32::from(term == crate::decode::OP_JCC || term == crate::decode::OP_JMP)
}

/// Port of C `decoded_terminator` (src/jit.c:3407): the op of the instruction ending the block at `rip`, 0 if
/// none is found.
pub(super) fn decoded_terminator(rip: u64) -> u32 {
    let mut term = 0u32;
    let tp = &raw mut term;
    decode_walk(rip, |insn| {
        if is_terminator(u32::from(insn.op)) != 0 {
            // SAFETY: `tp` is `term`, live for the whole walk.
            unsafe { tp.write_volatile(u32::from(insn.op)) };
            return false;
        }
        true
    });
    // SAFETY: as above.
    unsafe { tp.read_volatile() }
}

/// Port of C `call_body_successor` (src/jit.c:3430).
pub(super) fn call_body_successor(rip: u64) -> i32 {
    let term = decoded_terminator(rip);
    i32::from(term == crate::decode::OP_CALL || term == crate::decode::OP_RET)
}

/// Port of C `decoded_call_region_entry` (src/jit.c:3436): whether the block at `rip` leaves rsp alone (but for
/// reading it into a register) and ends in a call or ret, or in a jcc whose two successors do.
pub(super) fn decoded_call_region_entry(rip: u64) -> i32 {
    let mut compatible = 0i32;
    let cp = &raw mut compatible;
    decode_walk(rip, |insn| {
        let op = u32::from(insn.op);
        if is_terminator(op) != 0 {
            let ok = if op == crate::decode::OP_CALL || op == crate::decode::OP_RET {
                true
            } else {
                op == crate::decode::OP_JCC
                    && u32::from(insn.ops[0].kind) == crate::decode::OPK_IMM
                    && call_body_successor(insn.ops[0].imm) != 0
                    && call_body_successor(insn.rip + u64::from(insn.len)) != 0
            };
            // SAFETY: `cp` is `compatible`, live for the whole walk.
            unsafe { cp.write_volatile(i32::from(ok)) };
            return false;
        }
        let is_rsp = |r: u8| u32::from(r) != crate::cpu::REG_NONE && u32::from(r & 15) == crate::cpu::RSP;
        for (k, o) in insn.ops.iter().enumerate().take(usize::from(insn.nops)) {
            let kind = u32::from(o.kind);
            let rsp = (kind == crate::decode::OPK_REG && u32::from(o.reg & 15) == crate::cpu::RSP)
                || (kind == crate::decode::OPK_MEM && (is_rsp(o.base) || is_rsp(o.index)));
            if rsp && !(op == crate::decode::OP_MOV && k == 1 && kind == crate::decode::OPK_REG) {
                return false;
            }
        }
        true
    });
    // SAFETY: as above.
    unsafe { cp.read_volatile() }
}

/// Port of C `xlive_succ_live_d` (src/jit.c:3492): the flags live on entry to a successor.  A block of a disk image
/// being recorded takes a successor outside the image as live rather than decoding it, so that it keeps only deps
/// it can (OCERZ_NO_TCACHE_XIMG_LIVE=1 decodes it).
///
/// # Safety
///
/// `jit` null or valid; under the JIT lock.
pub(super) unsafe fn xlive_succ_live_d(jit: *mut Jit, rip: u64, depth: i32) -> u64 {
    let off = cached!(bool, getenv(c"OCERZ_NO_TCACHE_XIMG_LIVE").is_some());
    let rec = G_TC_REC.load(Relaxed) != 0;
    if !off && rec && G_TC_IMG_HI.load(Relaxed) != 0 && tc_in_img(rip) == 0 && tc_fixed(rip) == 0 {
        return crate::flags_live::FL_ALL;
    }
    // SAFETY: per the contract.
    let t = unsafe {
        if jit.is_null() {
            core::ptr::null_mut()
        } else {
            cache_lookup(jit, rip, G_XLAT_MODE32.load(Relaxed))
        }
    };
    // SAFETY: a block found in the table is live.
    unsafe {
        if !t.is_null() && (*t).code.is_some() {
            if xlive_log() {
                diag!(
                    "ocerz: XLIVE cached rip={} entry_live={} n_insns={}\n",
                    Hx(rip),
                    Hx(u64::from((*t).entry_live)),
                    (*t).n_insns
                );
            }
            if !rec {
                return u64::from((*t).entry_live);
            }
        }
    }
    xlive_decode_entry_d(rip, depth)
}

/// Port of C `xlive_succ_live` (src/jit.c:3503).
///
/// # Safety
///
/// As [`xlive_succ_live_d`].
pub(super) unsafe fn xlive_succ_live(jit: *mut Jit, rip: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe { xlive_succ_live_d(jit, rip, 0) }
}

/// Port of C `probe_wanted` (src/jit.c:3505): whether a jcc's direction should be probed.
pub(super) fn probe_wanted(jcc_rip: u64, ft_rip: u64) -> i32 {
    if flip_disabled() != 0 {
        return 0;
    }
    if G_N_PROBES.load(Relaxed) as u64 >= PROBE_MAX || i64::from(flip_state(jcc_rip)) != FLIP_NONE {
        G_TC_LEARNED.store(1, Relaxed);
        return 0;
    }
    // SAFETY: called while translating, under the JIT lock.
    if unsafe { xlive_succ_live(G_XLAT_JIT.load(Relaxed), ft_rip) } != 0 {
        return 0;
    }
    G_N_PROBES.fetch_add(1, Relaxed);
    1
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
    cached!(i32, i32::from(getenv(c"OCERZ_NO_HOST_RAS").is_none()))
}

/// Port of C `ocerz_jit_ras_wraps` (src/jit.c:3553).
pub fn jit_ras_wraps() -> i32 {
    i32::from(host_ras_enabled() == 0)
}

/// Port of C `emit_frame_sp_reset` (src/jit.c:3557).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_frame_sp_reset(b: *mut A64Buf) {
    if G_PIN_CLASS.load(Relaxed) == 3 && host_ras_enabled() != 0 {
        // SAFETY: per the contract.
        unsafe {
            a64_ldr(b, 8, 15, 20, JIT_FP_OFF);
            a64_add_imm(b, 1, 31, 15, 0);
        }
    }
}

/// C `JT0` (src/jit.c).
pub(super) const JT0: i32 = 9;

/// C `JT1` (src/jit.c).
pub(super) const JT1: i32 = 10;

/// C `JT2` (src/jit.c).
pub(super) const JT2: i32 = 11;

/// C `JTF` (src/jit.c).
pub(super) const JTF: i32 = 12;

/// C `JTT` (src/jit.c).
pub(super) const JTT: i32 = 13;

/// C `JTU` (src/jit.c).
pub(super) const JTU: i32 = 14;

/// C `JTA` (src/jit.c).
pub(super) const JTA: i32 = 15;

/// Port of C `emit_push_pinned` (src/jit.c:3566): push `rv` through the pinned guest rsp `hs`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_push_pinned(b: *mut A64Buf, hs: i32, rv: i32) {
    // SAFETY: per the contract.
    unsafe {
        if (stack_identity() != 0 || rsp_is_ptr() != 0) && rv != hs {
            a64_str_pre64(b, rv, hs, -8);
            return;
        }
        let entry = G_PUSH_ENTRY.load(Relaxed);
        let nfix = G_N_PUSH_FIX.load(Relaxed);
        if !entry.is_null() && (nfix as u64) < JIT_MAX_BLOCK_INSNS && rv != hs {
            a64_sub_imm(b, 1, hs, hs, 8);
            (*G_PUSH_FIX.get())[nfix as usize] = a64_label(b).offset_from(entry) as u32;
            G_N_PUSH_FIX.store(nfix + 1, Relaxed);
            a64_str_regoff(b, 8, rv, JGB, hs, 0);
            return;
        }
        a64_sub_imm(b, 1, JTA, hs, 8);
        a64_str_regoff(b, 8, rv, JGB, JTA, 0);
        a64_mov_reg(b, 1, hs, JTA);
    }
}

/// Port of C `low_stack_fast` (src/jit.c:3582).
pub(super) fn low_stack_fast() -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_LOW_RAS").is_some());
    i32::from(
        !off && crate::mem::LOW_BASE.load(Relaxed) != 0
            && crate::mem::GUEST_BASE.load(Relaxed) == 0
            && stack_plain_access_ok() != 0
            && rsp_is_ptr() != 0,
    )
}

/// Port of C `stack_fast` (src/jit.c:3588).
pub(super) fn stack_fast() -> i32 {
    i32::from((jgb_usable() != 0 && stack_guard_needed() == 0) || low_stack_fast() != 0)
}

/// Port of C `emit_stack_push64` (src/jit.c:3595).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_stack_push64(b: *mut A64Buf, insn: *const X86Insn, hs: i32, rv: i32) {
    let plain = stack_plain_access_ok() != 0;
    // SAFETY: per the contract.
    unsafe {
        if stack_guard_needed() == 0 || (G_LOWPTR.load(Relaxed) != 0 && plain && rv != hs) {
            emit_push_pinned(b, hs, rv);
            return;
        }
        // The Wine layout's slot is rsp - 8 plus the stack delta in x0, as push's; rsp moves once the store is done.
        if G_LOWSTACK.load(Relaxed) != 0 && plain && rv != JTA && !env_set!(c"OCERZ_NO_LOWSTACK_CALLRET") {
            a64_sub_imm(b, 1, JTA, hs, 8);
            a64_str_regoff(b, 8, rv, JTA, JGB, 0);
            a64_mov_reg(b, 1, hs, JTA);
            return;
        }
        a64_sub_imm(b, 1, JTA, hs, 8);
        let skip = emit_commpage_guard(b, insn, JTA, core::ptr::null_mut(), core::ptr::null_mut());
        G_EA_PLAIN.store(stack_plain_now(), Relaxed);
        emit_guest_store_ordered(b, 8, rv, JTA, JTU);
        if !skip.is_null() {
            a64_patch_b(skip, a64_label(b));
        }
        a64_sub_imm(b, 1, hs, hs, 8);
    }
}

/// Port of C `emit_stack_pop64` (src/jit.c:3615).
///
/// # Safety
///
/// As [`emit_stack_push64`].
pub(super) unsafe fn emit_stack_pop64(b: *mut A64Buf, insn: *const X86Insn, hs: i32, rd: i32) {
    let plain = stack_plain_access_ok() != 0;
    // SAFETY: per the contract.
    unsafe {
        if G_LOWPTR.load(Relaxed) != 0 && plain && rd != hs {
            a64_ldr_post64(b, rd, hs, 8);
            return;
        }
        if stack_guard_needed() == 0 {
            if stack_identity() != 0 || rsp_is_ptr() != 0 {
                a64_ldr_post64(b, rd, hs, 8);
            } else {
                a64_ldr_regoff(b, 8, rd, JGB, hs, 0);
                a64_add_imm(b, 1, hs, hs, 8);
            }
            return;
        }
        if G_LOWSTACK.load(Relaxed) != 0 && plain && rd != hs && !env_set!(c"OCERZ_NO_LOWSTACK_CALLRET") {
            a64_ldr_regoff(b, 8, rd, hs, JGB, 0);
            a64_add_imm(b, 1, hs, hs, 8);
            return;
        }
        a64_mov_reg(b, 1, JTA, hs);
        let skip = emit_commpage_guard(b, insn, JTA, core::ptr::null_mut(), core::ptr::null_mut());
        G_EA_PLAIN.store(stack_plain_now(), Relaxed);
        emit_guest_load_ordered(b, 8, rd, JTA, JTU);
        if !skip.is_null() {
            a64_patch_b(skip, a64_label(b));
        }
        a64_add_imm(b, 1, hs, hs, 8);
    }
}

/// Port of C `a64_and_imm_or_mov` (src/jit.c:3642).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn a64_and_imm_or_mov(b: *mut A64Buf, sf: i32, rd: i32, rn: i32, imm: u64) {
    // SAFETY: per the contract.
    unsafe {
        if a64_try_and_imm(b, sf, rd, rn, imm) == 0 {
            a64_mov_imm64(b, JTT, imm);
            a64_and_reg(b, sf, rd, rn, JTT, 0);
        }
    }
}

/// C `JRET_GUEST` (src/jit.c:3647).
pub(super) const JRET_GUEST: i32 = 27;

/// C `JRET_HOST` (src/jit.c:3648).
pub(super) const JRET_HOST: i32 = 28;

/// Port of C `emit_pf` (src/jit.c:3650): x86 PF of the low byte of `res` into JTF.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_pf(b: *mut A64Buf, res: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_uxtb(b, JTT, res);
        a64_lsr_imm(b, 0, JTU, JTT, 4);
        a64_eor_reg(b, 0, JTT, JTT, JTU, 0);
        a64_lsr_imm(b, 0, JTU, JTT, 2);
        a64_eor_reg(b, 0, JTT, JTT, JTU, 0);
        a64_lsr_imm(b, 0, JTU, JTT, 1);
        a64_eor_reg(b, 0, JTT, JTT, JTU, 0);
        a64_mov_imm64(b, JTU, 1);
        a64_bic_reg(b, 0, JTT, JTU, JTT, 0);
        a64_lsl_imm(b, 0, JTT, JTT, 2);
        a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
    }
}

/// Port of C `emit_zf_sf` (src/jit.c:3665): ZF and SF, as `m` asks, from the host's NZCV into JTF.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_zf_sf(b: *mut A64Buf, m: u64) {
    // SAFETY: per the contract.
    unsafe {
        if m & crate::cpu::ZF != 0 {
            a64_cset(b, JTT, A64_EQ as i32);
            a64_lsl_imm(b, 0, JTT, JTT, 6);
            a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
        }
        if m & crate::cpu::SF != 0 {
            a64_cset(b, JTT, A64_MI as i32);
            a64_lsl_imm(b, 0, JTT, JTT, 7);
            a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
        }
    }
}

/// Port of C `emit_commit_flags` (src/jit.c:3679): the bits of `clear_mask` in rflags replaced by JTF's.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_commit_flags(b: *mut A64Buf, clear_mask: u64) {
    // SAFETY: per the contract.
    unsafe {
        a64_ldr(b, 8, JTT, 20, RF_OFF);
        a64_mov_imm64(b, JTU, !clear_mask);
        a64_and_reg(b, 1, JTT, JTT, JTU, 0);
        a64_orr_reg(b, 1, JTT, JTT, JTF, 0);
        a64_str(b, 8, JTT, 20, RF_OFF);
    }
}

/// C `JIT_ARITH_FLAGS` (src/jit.c:3688).
pub(super) const JIT_ARITH_FLAGS: u64 =
    crate::cpu::CF | crate::cpu::PF | crate::cpu::AF | crate::cpu::ZF | crate::cpu::SF | crate::cpu::OF;

/// Port of C `emit_defer_flags` (src/jit.c:3690): a lazy-flags record.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_defer_flags(b: *mut A64Buf, ccop: u32, src_reg: i32, dst_reg: i32) {
    const {
        assert!(
            CC_DST_OFF == CC_SRC_OFF + 8,
            "deferred flag operands must remain adjacent"
        )
    };
    // SAFETY: per the contract.
    unsafe {
        a64_stp_off(b, src_reg, dst_reg, 20, CC_SRC_OFF as i32);
        a64_mov_imm64(b, JTT, u64::from(ccop));
        a64_str(b, 4, JTT, 20, CC_OP_OFF);
    }
}

/// C `static uint16_t g_lane_used` (src/jit.c:3703).
pub(super) static G_LANE_USED: AtomicU16 = AtomicU16::new(0);

/// Port of C `materialize_guess` (src/jit.c:3712): the record most likely pending at the instruction being
/// translated (a LOGIC record of the size of the block's last and, or, xor or test), 0 when there is nothing to
/// guess (OCERZ_NO_MAT_GUESS=1 always calls out).
pub(super) fn materialize_guess() -> u32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_MAT_GUESS").is_some());
    // SAFETY: the block's decoded instructions, under the JIT lock.
    let v = unsafe { g_cur_insns_fwd() };
    let idx = G_CUR_INSN_IDX.load(Relaxed);
    if off || v.is_null() || idx < 1 || idx as u64 > JIT_MAX_BLOCK_INSNS {
        return 0;
    }
    for k in (0..idx as usize).rev() {
        // SAFETY: `k` is below the current instruction's index.
        unsafe {
            let insn = &*v.add(k);
            let (mut def, mut used) = (0u64, 0u64);
            crate::flags_live::flags_defuse(insn, &raw mut def, &raw mut used);
            if def & JIT_ARITH_FLAGS == 0 {
                continue;
            }
            let size = if insn.nops != 0 { i32::from(insn.ops[0].size) } else { 0 };
            let op = u32::from(insn.op);
            if (op == crate::decode::OP_AND
                || op == crate::decode::OP_OR
                || op == crate::decode::OP_XOR
                || op == crate::decode::OP_TEST)
                && matches!(size, 1 | 2 | 4 | 8)
            {
                return crate::flags::cc_pack(crate::flags::CC_LOGIC, size, 0);
            }
            return 0;
        }
    }
    0
}

/// Port of C `emit_materialize` (src/jit.c:3730): any pending lazy-flags record settled into rflags, inline when
/// it is the guessed one, else by a callout.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_materialize(b: *mut A64Buf) {
    if G_DEFER.load(Relaxed) == 0 {
        return;
    }
    let guess = materialize_guess();
    // SAFETY: per the contract.
    unsafe {
        a64_ldr(b, 4, JT0, 20, CC_OP_OFF);
        let skip = a64_label(b);
        a64_cbz(b, 0, JT0, 0);
        let mut hit_done: *mut u32 = core::ptr::null_mut();
        if guess != 0 {
            // ZF, SF and PF of the result, CF, OF and AF clear: ocerz_flags_logic.
            let size = (guess >> 8) & 0xff;
            a64_subs_imm(b, 0, A64_ZR as i32, JT0, guess);
            let miss = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
            a64_ldr(b, 8, JT1, 20, CC_DST_OFF);
            if size == 8 {
                a64_ands_reg(b, 1, A64_ZR as i32, JT1, JT1, 0);
            } else if size == 4 {
                a64_ands_reg(b, 0, A64_ZR as i32, JT1, JT1, 0);
            } else {
                a64_lsl_imm(b, 0, JT2, JT1, if size == 1 { 24 } else { 16 });
                a64_ands_reg(b, 0, A64_ZR as i32, JT2, JT2, 0);
            }
            a64_movz(b, JTF, 0, 0);
            emit_zf_sf(b, crate::cpu::ZF | crate::cpu::SF);
            emit_pf(b, JT1);
            emit_commit_flags(b, JIT_ARITH_FLAGS);
            a64_str(b, 4, A64_ZR as i32, 20, CC_OP_OFF);
            hit_done = a64_label(b);
            a64_b(b, 0);
            a64_patch_bcond(miss, a64_label(b));
        }
        emit_xmm_pin_spill_all(b);
        emit_spill_pinned_callersaved(b);
        let lanes = u32::from(G_LANE_USED.load(Relaxed));
        for v in (4..16).step_by(2) {
            if lanes & (3 << (v - 4)) != 0 {
                a64_stp_q_pre(b, v, v + 1, 31, -32);
            }
        }
        a64_mov_reg(b, 1, 0, 20);
        let f = crate::flags::ocerz_flags_materialize as unsafe extern "C" fn(*mut Cpu);
        tc_imm64(b, 16, TCR_SYM as i32, TCS_FLAGS_MATERIALIZE as u64, f as usize as u64);
        a64_blr(b, 16);
        G_CALLOUT_SEQ.fetch_add(1, Relaxed);
        for v in (4..16).step_by(2).rev() {
            if lanes & (3 << (v - 4)) != 0 {
                a64_ldp_q_post(b, v, v + 1, 31, 32);
            }
        }
        emit_fill_pinned_callersaved(b);
        emit_reload_jgb(b);
        emit_reload_mem_base(b);
        emit_xmm_pin_load_all(b);
        if !hit_done.is_null() {
            a64_patch_b(hit_done, a64_label(b));
        }
        a64_patch_cbz(skip, a64_label(b));
    }
}

/// Port of C `pin_slot` (src/jit.c:3779): the pin slot of a guest register, -1 if it is not pinned.
pub(super) fn pin_slot(greg: u32) -> i32 {
    let pin = G_PIN.load(Relaxed);
    if pin.is_null() || greg >= 16 {
        return -1;
    }
    // SAFETY: a pin map has one entry per guest register.
    i32::from(unsafe { *pin.add(greg as usize) })
}

/// Port of C `wlim_on` (src/jit.c:3794): whether x29 holds OCERZ_LOW_LIMIT through translated code (a Wine-layout
/// process); fixed for its life.
pub(super) fn wlim_on() -> i32 {
    cached!(
        i32,
        i32::from(
            crate::mem::LOW_BASE.load(Relaxed) != 0
                && low_guard_fast_ok() != 0
                && fullpin_enabled() != 0
                && !env_set!(c"OCERZ_NO_WINE_LIM")
        )
    )
}

/// Port of C `fullpin_enabled` (src/jit.c:3800).
pub(super) fn fullpin_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_FULLPIN").is_none()))
}

/// Port of C `pin_hreg` (src/jit.c:3806): the host register of a pin slot.
pub(super) fn pin_hreg(slot: i32) -> i32 {
    if slot < 8 {
        21 + slot
    } else if slot < 14 {
        3 + (slot - 8)
    } else {
        1 + (slot - 14)
    }
}

/// The host register of a pin slot, for the fault report.
pub fn jit_pin_hreg(slot: i32) -> i32 {
    pin_hreg(slot)
}

/// Port of C `body_edge_pin_class` (src/jit.c:3813).
pub(super) fn body_edge_pin_class() -> i32 {
    let class = G_PIN_CLASS.load(Relaxed);
    if class != 0 {
        class
    } else if G_N_PINNED.load(Relaxed) == 0 {
        0
    } else {
        -1
    }
}

/// Port of C `emit_gpr_rd` (src/jit.c:3820): guest register `greg` into `dst`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_gpr_rd(b: *mut A64Buf, sf: i32, dst: i32, greg: u32) {
    let s = pin_slot(greg);
    // SAFETY: per the contract.
    unsafe {
        if s >= 0 && rsp_is_ptr() != 0 && greg == crate::cpu::RSP {
            let base = crate::mem::GUEST_BASE.load(Relaxed);
            if (jgb_usable() != 0 && base != 0) || G_LOWPTR.load(Relaxed) != 0 {
                a64_sub_reg(b, 1, dst, pin_hreg(s), JGB, 0);
            } else if base == 0 {
                a64_mov_reg(b, 1, dst, pin_hreg(s));
            } else {
                a64_mov_imm64(b, dst, base);
                a64_sub_reg(b, 1, dst, pin_hreg(s), dst, 0);
            }
            if sf == 0 {
                a64_mov_reg(b, 0, dst, dst);
            }
        } else if s >= 0 {
            a64_mov_reg(b, sf, dst, pin_hreg(s));
        } else {
            a64_ldr(b, if sf != 0 { 8 } else { 4 }, dst, 20, gpr_off(greg));
        }
    }
}

/// Port of C `emit_gpr_rd_sw` (src/jit.c:3840): guest register `greg`'s low half, sign-extended, into `dst`.
///
/// # Safety
///
/// As [`emit_gpr_rd`].
pub(super) unsafe fn emit_gpr_rd_sw(b: *mut A64Buf, dst: i32, greg: u32) {
    let s = pin_slot(greg);
    // SAFETY: per the contract.
    unsafe {
        if s >= 0 {
            a64_sxtw(b, dst, pin_hreg(s));
        } else {
            a64_ldrsw(b, dst, 20, gpr_off(greg));
        }
    }
}

/// Port of C `emit_gpr_wr` (src/jit.c:3849): `src` into guest register `greg`.
///
/// # Safety
///
/// As [`emit_gpr_rd`].
pub(super) unsafe fn emit_gpr_wr(b: *mut A64Buf, src: i32, greg: u32) {
    let s = pin_slot(greg);
    // SAFETY: per the contract.
    unsafe {
        if s >= 0 && rsp_is_ptr() != 0 && greg == crate::cpu::RSP {
            let base = crate::mem::GUEST_BASE.load(Relaxed);
            if G_LOWPTR.load(Relaxed) != 0 {
                emit_delta_of(b, JGB, src);
                a64_str(b, 8, JGB, 20, LOW_DELTA_OFF);
                a64_add_reg(b, 1, pin_hreg(s), src, JGB, 0);
            } else if jgb_usable() != 0 && base != 0 {
                a64_add_reg(b, 1, pin_hreg(s), src, JGB, 0);
            } else if base == 0 {
                a64_mov_reg(b, 1, pin_hreg(s), src);
            } else {
                let tmp = if src == JTU { JTA } else { JTU };
                a64_mov_imm64(b, tmp, base);
                a64_add_reg(b, 1, pin_hreg(s), src, tmp, 0);
            }
        } else if s >= 0 {
            a64_mov_reg(b, 1, pin_hreg(s), src);
        } else {
            a64_str(b, 8, src, 20, gpr_off(greg));
        }
    }
}

/// Port of C `emit_spill_pinned` (src/jit.c:3872): every pinned register back into the CPU state.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_spill_pinned(b: *mut A64Buf) {
    for i in 0..G_N_PINNED.load(Relaxed) {
        // SAFETY: per the contract; `i` is a pin slot.
        unsafe {
            if rsp_is_ptr() != 0 && pin_hold(i) == crate::cpu::RSP {
                if G_LOWPTR.load(Relaxed) != 0 {
                    a64_ldr(b, 8, JTA, 20, LOW_DELTA_OFF);
                } else {
                    a64_mov_imm64(b, JTA, crate::mem::GUEST_BASE.load(Relaxed));
                }
                a64_sub_reg(b, 1, JTA, pin_hreg(i), JTA, 0);
                a64_str(b, 8, JTA, 20, gpr_off(crate::cpu::RSP));
            } else {
                a64_str(b, 8, pin_hreg(i), 20, gpr_off(pin_hold(i)));
            }
        }
    }
}

/// Port of C `emit_spill_pinned_callersaved` (src/jit.c:3886).
///
/// # Safety
///
/// As [`emit_spill_pinned`].
pub(super) unsafe fn emit_spill_pinned_callersaved(b: *mut A64Buf) {
    for i in 8..G_N_PINNED.load(Relaxed) {
        // SAFETY: per the contract.
        unsafe { a64_str(b, 8, pin_hreg(i), 20, gpr_off(pin_hold(i))) };
    }
}

/// Port of C `emit_fill_pinned_callersaved` (src/jit.c:3891).
///
/// # Safety
///
/// As [`emit_spill_pinned`].
pub(super) unsafe fn emit_fill_pinned_callersaved(b: *mut A64Buf) {
    for i in 8..G_N_PINNED.load(Relaxed) {
        // SAFETY: per the contract.
        unsafe { a64_ldr(b, 8, pin_hreg(i), 20, gpr_off(pin_hold(i))) };
    }
}

/// Port of C `emit_fill_pinned` (src/jit.c:3897): every pinned register from the CPU state.
///
/// # Safety
///
/// As [`emit_spill_pinned`].
pub(super) unsafe fn emit_fill_pinned(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        for i in 0..G_N_PINNED.load(Relaxed) {
            a64_ldr(b, 8, pin_hreg(i), 20, gpr_off(pin_hold(i)));
        }
        if rsp_is_ptr() != 0 && G_LOWPTR.load(Relaxed) != 0 {
            emit_lowptr_from_guest(b);
        } else if rsp_is_ptr() != 0 {
            let s = pin_slot(crate::cpu::RSP);
            assert!(s >= 0);
            a64_mov_imm64(b, JTA, crate::mem::GUEST_BASE.load(Relaxed));
            a64_add_reg(b, 1, pin_hreg(s), pin_hreg(s), JTA, 0);
        }
    }
}

/// Port of C `pin_saved_count` (src/jit.c:3911): how many pinned registers live in callee-saved host registers.
pub(super) fn pin_saved_count() -> i32 {
    G_N_PINNED.load(Relaxed).min(8)
}

/// Port of C `emit_pin_prologue` (src/jit.c:3913).
///
/// # Safety
///
/// As [`emit_spill_pinned`].
pub(super) unsafe fn emit_pin_prologue(b: *mut A64Buf) {
    let ns = pin_saved_count();
    // SAFETY: per the contract.
    unsafe {
        for d in (8..16).step_by(2) {
            a64_stp_d_pre(b, d, d + 1, 31, -16);
        }
        for i in (0..ns).step_by(2) {
            a64_stp_pre(b, 21 + i, 21 + i + 1, 31, -16);
        }
        for i in 0..G_N_PINNED.load(Relaxed) {
            a64_ldr(b, 8, pin_hreg(i), 20, gpr_off(pin_hold(i)));
        }
        if G_PIN_CLASS.load(Relaxed) == 2 {
            a64_stp_pre(b, JRET_GUEST, JRET_HOST, 31, -16);
            a64_mov_imm64(b, JRET_HOST, 0);
        }
    }
}

/// Port of C `emit_pin_epilogue_restore` (src/jit.c:3928).
///
/// # Safety
///
/// As [`emit_spill_pinned`].
pub(super) unsafe fn emit_pin_epilogue_restore(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        if G_PIN_CLASS.load(Relaxed) == 2 {
            a64_ldp_post(b, JRET_GUEST, JRET_HOST, 31, 16);
        }
        let ns = pin_saved_count();
        let last = if ns & 1 != 0 { ns - 1 } else { ns - 2 };
        let mut i = last;
        while i >= 0 {
            a64_ldp_post(b, 21 + i, 21 + i + 1, 31, 16);
            i -= 2;
        }
        for d in (8..16).step_by(2).rev() {
            a64_ldp_d_post(b, d, d + 1, 31, 16);
        }
    }
}

/// Port of C `emit_load_operand` (src/jit.c:3940): a register or immediate operand into `dst`; 0 for others.
///
/// # Safety
///
/// `b` a valid emission buffer, `op` valid; under the JIT lock.
pub(super) unsafe fn emit_load_operand(b: *mut A64Buf, op: *const X86Operand, sf: i32, dst: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let op = &*op;
        if u32::from(op.kind) == crate::decode::OPK_REG {
            if op.high8 != 0 {
                return 0;
            }
            emit_gpr_rd(b, sf, dst, u32::from(op.reg));
            return 1;
        }
        if u32::from(op.kind) == crate::decode::OPK_IMM {
            let v = if sf != 0 { op.imm } else { op.imm & 0xffff_ffff };
            a64_mov_imm64(b, dst, v);
            return 1;
        }
    }
    0
}

/// C `static const uint32_t * g_cur_insn_start` (src/jit.c:3958).
pub(super) static G_CUR_INSN_START: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `fuse_prev_mov` (src/jit.c:3960): when the previous instruction was `mov dreg, src` and its host move
/// is the last word emitted, takes that word back and answers dreg's host register, with src's in `hs_out`, so the
/// operation can use src directly; -1 otherwise (OCERZ_NO_MOVFUSE=1 always).
///
/// # Safety
///
/// `b` a valid emission buffer, `hs_out` writable, `cur` null or the instruction being translated; under the JIT
/// lock.
pub(super) unsafe fn fuse_prev_mov(b: *mut A64Buf, dreg: u32, size: i32, hs_out: *mut i32, cur: *const X86Insn) -> i32 {
    let dis = cached!(bool, getenv(c"OCERZ_NO_MOVFUSE").is_some());
    let idx = G_CUR_INSN_IDX.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        let insns = g_cur_insns_fwd();
        if dis || insns.is_null() || idx < 1 {
            return -1;
        }
        if let Some(cur) = cur.as_ref() {
            for o in cur.ops.iter().take(usize::from(cur.nops)).skip(1) {
                if u32::from(o.kind) == crate::decode::OPK_REG && o.high8 == 0 && u32::from(o.reg) == dreg {
                    return -1;
                }
            }
        }
        let start = G_CUR_INSN_START.load(Relaxed);
        if start.is_null() || (*b).p != start {
            return -1;
        }
        let p = &*insns.add(idx as usize - 1);
        if u32::from(p.op) != crate::decode::OP_MOV || p.nops != 2 {
            return -1;
        }
        let (pd, ps) = (&p.ops[0], &p.ops[1]);
        if u32::from(pd.kind) != crate::decode::OPK_REG
            || u32::from(ps.kind) != crate::decode::OPK_REG
            || pd.high8 != 0
            || ps.high8 != 0
        {
            return -1;
        }
        if u32::from(pd.reg) != dreg
            || i32::from(pd.size) != size
            || i32::from(ps.size) != size
            || (size != 4 && size != 8)
        {
            return -1;
        }
        let src = u32::from(ps.reg);
        if src == dreg || pin_slot(dreg) < 0 || pin_slot(src) < 0 {
            return -1;
        }
        if rsp_is_ptr() != 0 && (dreg == crate::cpu::RSP || src == crate::cpu::RSP) {
            return -1;
        }
        let hd = pin_hreg(pin_slot(dreg));
        let hs = pin_hreg(pin_slot(src));
        let want = (if size == 8 { 0xaa00_03e0u32 } else { 0x2a00_03e0 }) | ((hs as u32) << 16) | hd as u32;
        if (*b).p <= (*b).start.add(1) || *(*b).p.sub(1) != want {
            return -1;
        }
        (*b).p = (*b).p.sub(1);
        *hs_out = hs;
        hd
    }
}

/// Port of C `emit_arith_eager` (src/jit.c:3987): an add, sub, cmp, and, or, xor or test on a register, its flags
/// computed into rflags; 0 when this form is not handled.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_arith_eager(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::{AF, CF, OF, PF, SF, ZF};
    use crate::decode::{OP_ADD, OP_AND, OP_CMP, OP_OR, OP_SUB, OP_TEST, OP_XOR};
    // SAFETY: per the contract.
    unsafe {
        let insn = &*insn;
        let d = &insn.ops[0];
        let s = &insn.ops[1];
        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if s.size != d.size {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let dreg = u32::from(d.reg);

        a64_ldr(b, if sf != 0 { 8 } else { 4 }, JT0, 20, gpr_off(dreg));
        if emit_load_operand(b, s, sf, JT1) == 0 {
            return 0;
        }

        let op = u32::from(insn.op);
        let is_sub = op == OP_SUB || op == OP_CMP;
        let is_add = op == OP_ADD;
        let is_logic = matches!(op, OP_AND | OP_OR | OP_XOR | OP_TEST);
        let writes = matches!(op, OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR);

        match op {
            OP_ADD => a64_adds_reg(b, sf, JT2, JT0, JT1, 0),
            OP_SUB | OP_CMP => a64_subs_reg(b, sf, JT2, JT0, JT1, 0),
            OP_AND | OP_TEST => a64_ands_reg(b, sf, JT2, JT0, JT1, 0),
            OP_OR => a64_orr_reg(b, sf, JT2, JT0, JT1, 0),
            OP_XOR => a64_eor_reg(b, sf, JT2, JT0, JT1, 0),
            _ => return 0,
        }
        if need & (ZF | SF) != 0 && is_logic && op != OP_AND && op != OP_TEST {
            a64_subs_imm(b, sf, A64_ZR as i32, JT2, 0);
        }

        if writes {
            a64_str(b, 8, JT2, 20, gpr_off(dreg));
        }

        if need == 0 {
            return 1;
        }

        a64_mov_imm64(b, JTF, 0);
        emit_zf_sf(b, need);
        if need & PF != 0 {
            emit_pf(b, JT2);
        }
        if is_add || is_sub {
            if need & CF != 0 {
                a64_cset(b, JTT, if is_add { A64_CS } else { A64_CC } as i32);
                a64_lsl_imm(b, 0, JTT, JTT, 0);
                a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
            }
            if need & OF != 0 {
                a64_cset(b, JTT, A64_VS as i32);
                a64_lsl_imm(b, 0, JTT, JTT, 11);
                a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
            }
            if need & AF != 0 {
                a64_eor_reg(b, 1, JTT, JT0, JT1, 0);
                a64_eor_reg(b, 1, JTT, JTT, JT2, 0);
                a64_ubfx(b, 1, JTT, JTT, 4, 1);
                a64_lsl_imm(b, 0, JTT, JTT, 4);
                a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
            }
        }
        emit_commit_flags(b, need);
    }
    1
}

/// Port of C `emit_arith` (src/jit.c:4057): an add, sub, cmp, and, or, xor or test on a register, its flags left as
/// the host's NZCV when a consumer wants them there, or as a lazy-flags record; 0 when this form is not handled.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_arith(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OP_ADD, OP_AND, OP_CMP, OP_OR, OP_SUB, OP_TEST, OP_XOR, OPK_IMM, OPK_REG};
    use crate::flags::{CC_ADD, CC_LOGIC, CC_SUB, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        if G_DEFER.load(Relaxed) == 0 {
            return emit_arith_eager(b, insn, need);
        }
        let x = &*insn;
        let d = &x.ops[0];
        let s = &x.ops[1];
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if s.size != d.size {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let size = i32::from(d.size);
        let dreg = u32::from(d.reg);
        let sreg = u32::from(s.reg);
        let s_is_reg = u32::from(s.kind) == OPK_REG;
        let s_is_imm = u32::from(s.kind) == OPK_IMM;
        let op = u32::from(x.op);
        let is_sub = op == OP_SUB || op == OP_CMP;
        let is_add = op == OP_ADD;
        let is_logic = matches!(op, OP_AND | OP_OR | OP_XOR | OP_TEST);
        let writes = matches!(op, OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR);
        let ptr_rsp = rsp_is_ptr() != 0;
        let width_mask = if sf != 0 { u64::MAX } else { 0xffff_ffff };
        let arith_cc = cc_pack(if is_add { CC_ADD } else { CC_SUB }, size, 0);
        let logic_cc = cc_pack(CC_LOGIC, size, 0);

        if ptr_rsp
            && dreg == RSP
            && sf != 0
            && need == 0
            && (op == OP_ADD || op == OP_SUB)
            && s_is_imm
            && s.imm <= 4095
            && pin_slot(RSP) >= 0
        {
            let hs = pin_hreg(pin_slot(RSP));
            if op == OP_ADD {
                a64_add_imm(b, 1, hs, hs, s.imm as u32);
            } else {
                a64_sub_imm(b, 1, hs, hs, s.imm as u32);
            }
            return 1;
        }

        if G_NZCV_WANT.load(Relaxed) != 0
            && pin_slot(dreg) >= 0
            && !(ptr_rsp && (dreg == RSP || (s_is_reg && sreg == RSP)))
            && (s_is_imm || (s_is_reg && s.high8 == 0 && pin_slot(sreg) >= 0))
        {
            let rd = pin_hreg(pin_slot(dreg));
            let rdst = if writes { rd } else { A64_ZR as i32 };
            let v = if s_is_imm { s.imm & width_mask } else { 0 };
            let done = |kind: u32| {
                G_NZCV_KIND.store(kind, Relaxed);
                G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
                1
            };
            if s_is_imm && (is_add || is_sub) && need == 0 && v <= 4095 {
                if is_add {
                    a64_adds_imm(b, sf, rdst, rd, v as u32);
                } else {
                    a64_subs_imm(b, sf, rdst, rd, v as u32);
                }
                return done(if is_add { CC_ADD } else { CC_SUB });
            }
            let neg = 0u64.wrapping_sub(v) & width_mask;
            if s_is_imm && (is_add || is_sub) && need == 0 && (1..=4095).contains(&neg) {
                if is_add {
                    a64_subs_imm(b, sf, rdst, rd, neg as u32);
                } else {
                    a64_adds_imm(b, sf, rdst, rd, neg as u32);
                }
                return done(if is_add { CC_ADD } else { CC_SUB });
            }
            let rm = if s_is_imm {
                a64_mov_imm64(b, JT1, v);
                JT1
            } else {
                pin_hreg(pin_slot(sreg))
            };
            if is_add || is_sub {
                if need != 0 {
                    if sf != 0 {
                        a64_stp_off(b, rd, rm, 20, CC_SRC_OFF as i32);
                    } else {
                        a64_mov_reg(b, 0, JT0, rd);
                        a64_mov_reg(b, 0, JT2, rm);
                        a64_stp_off(b, JT0, JT2, 20, CC_SRC_OFF as i32);
                    }
                    a64_mov_imm64(b, JTT, u64::from(arith_cc));
                    a64_str(b, 4, JTT, 20, CC_OP_OFF);
                }
                if is_add {
                    a64_adds_reg(b, sf, rdst, rd, rm, 0);
                } else {
                    a64_subs_reg(b, sf, rdst, rd, rm, 0);
                }
                return done(if is_add { CC_ADD } else { CC_SUB });
            }
            match op {
                OP_TEST => a64_ands_reg(b, sf, JT2, rd, rm, 0),
                OP_AND => a64_ands_reg(b, sf, rd, rd, rm, 0),
                OP_OR => {
                    a64_orr_reg(b, sf, rd, rd, rm, 0);
                    a64_ands_reg(b, sf, A64_ZR as i32, rd, rd, 0);
                }
                _ => {
                    a64_eor_reg(b, sf, rd, rd, rm, 0);
                    a64_ands_reg(b, sf, A64_ZR as i32, rd, rd, 0);
                }
            }
            if need != 0 {
                let rr = if op == OP_TEST { JT2 } else { rd };
                emit_defer_flags(b, logic_cc, rr, rr);
            }
            return done(CC_LOGIC);
        }

        if !writes && need == 0 {
            return 1;
        }

        if writes
            && need != 0
            && pin_slot(dreg) >= 0
            && (is_add || is_sub || is_logic)
            && !(ptr_rsp && (dreg == RSP || (s_is_reg && sreg == RSP)))
            && (s_is_imm || (s_is_reg && s.high8 == 0))
        {
            let rd = pin_hreg(pin_slot(dreg));
            let rm;
            if s_is_reg {
                let ss = pin_slot(sreg);
                if ss >= 0 {
                    rm = pin_hreg(ss);
                } else {
                    emit_gpr_rd(b, sf, JT1, sreg);
                    rm = JT1;
                }
            } else {
                let v = s.imm & width_mask;
                if is_logic {
                    let done = match op {
                        OP_AND => a64_try_and_imm(b, sf, rd, rd, v),
                        OP_OR => a64_try_orr_imm(b, sf, rd, rd, v),
                        _ => a64_try_eor_imm(b, sf, rd, rd, v),
                    };
                    if done != 0 {
                        emit_defer_flags(b, logic_cc, rd, rd);
                        return 1;
                    }
                } else if (is_add || is_sub) && (v <= 4095 || (v & 0xfff == 0 && (v >> 12) <= 4095)) {
                    a64_mov_imm64(b, JT1, v);
                    if sf != 0 {
                        a64_stp_off(b, rd, JT1, 20, CC_SRC_OFF as i32);
                    } else {
                        a64_mov_reg(b, 0, JT0, rd);
                        a64_stp_off(b, JT0, JT1, 20, CC_SRC_OFF as i32);
                    }
                    a64_mov_imm64(b, JTT, u64::from(arith_cc));
                    a64_str(b, 4, JTT, 20, CC_OP_OFF);
                    if v <= 4095 {
                        if is_add {
                            a64_add_imm(b, sf, rd, rd, v as u32);
                        } else {
                            a64_sub_imm(b, sf, rd, rd, v as u32);
                        }
                    } else if is_add {
                        a64_add_reg(b, sf, rd, rd, JT1, 0);
                    } else {
                        a64_sub_reg(b, sf, rd, rd, JT1, 0);
                    }
                    return 1;
                }
                a64_mov_imm64(b, JT1, v);
                rm = JT1;
            }
            if is_add || is_sub {
                if sf != 0 {
                    a64_stp_off(b, rd, rm, 20, CC_SRC_OFF as i32);
                } else {
                    a64_mov_reg(b, 0, JT0, rd);
                    a64_mov_reg(b, 0, JT2, rm);
                    a64_stp_off(b, JT0, JT2, 20, CC_SRC_OFF as i32);
                }
                a64_mov_imm64(b, JTT, u64::from(arith_cc));
                a64_str(b, 4, JTT, 20, CC_OP_OFF);
                if is_add {
                    a64_add_reg(b, sf, rd, rd, rm, 0);
                } else {
                    a64_sub_reg(b, sf, rd, rd, rm, 0);
                }
                return 1;
            }
            match op {
                OP_AND => a64_and_reg(b, sf, rd, rd, rm, 0),
                OP_OR => a64_orr_reg(b, sf, rd, rd, rm, 0),
                _ => a64_eor_reg(b, sf, rd, rd, rm, 0),
            }
            emit_defer_flags(b, logic_cc, rd, rd);
            return 1;
        }

        if writes && need == 0 {
            let rsp_d = ptr_rsp && dreg == RSP;
            let rsp_s = ptr_rsp && s_is_reg && sreg == RSP;
            // and rsp, -2^k (k up to 12) aligns rsp's register as it aligns rsp in the Wine layout, whose stack
            // delta is 0 or low_base: AVX code does it on entry to every function that spills a ymm register.
            if rsp_d
                && sf != 0
                && op == OP_AND
                && s_is_imm
                && crate::mem::LOW_BASE.load(Relaxed) != 0
                && G_PIN_CLASS.load(Relaxed) == 3
                && s.imm >= 0xffff_ffff_ffff_f000
                && (0u64.wrapping_sub(s.imm) & 0u64.wrapping_sub(s.imm).wrapping_sub(1)) == 0
                && a64_try_and_imm(b, 1, pin_hreg(pin_slot(RSP)), pin_hreg(pin_slot(RSP)), s.imm) != 0
            {
                return 1;
            }
            if rsp_d && (sf == 0 || (op != OP_ADD && op != OP_SUB) || rsp_s) {
                return 0;
            }
            let mut ds = pin_slot(dreg);
            // A register may move rsp to the other side of 12 GB: the guest value is formed and goes in through
            // emit_gpr_wr.
            if rsp_d && G_LOWPTR.load(Relaxed) != 0 && !s_is_imm {
                ds = -1;
            }
            let rd = if ds >= 0 { pin_hreg(ds) } else { JT2 };
            let mut rn = if ds >= 0 { rd } else { JT0 };
            let rm;

            if ds >= 0 && !rsp_d && (s_is_imm || (s_is_reg && s.high8 == 0)) {
                let mut hs = 0;
                if fuse_prev_mov(b, dreg, size, &raw mut hs, insn) >= 0 {
                    rn = hs;
                }
            }
            if ds < 0 {
                emit_gpr_rd(b, sf, JT0, dreg);
            }
            if s_is_reg {
                if s.high8 != 0 {
                    return 0;
                }
                let ss = pin_slot(sreg);
                if ss >= 0 && !rsp_s {
                    rm = pin_hreg(ss);
                } else {
                    emit_gpr_rd(b, sf, JT1, sreg);
                    rm = JT1;
                }
            } else if s_is_imm {
                let v = s.imm & width_mask;
                let neg = 0u64.wrapping_sub(v) & width_mask;
                let emitted = match op {
                    OP_ADD if v <= 4095 => {
                        a64_add_imm(b, sf, rd, rn, v as u32);
                        true
                    }
                    OP_ADD if neg <= 4095 => {
                        a64_sub_imm(b, sf, rd, rn, neg as u32);
                        true
                    }
                    OP_SUB if v <= 4095 => {
                        a64_sub_imm(b, sf, rd, rn, v as u32);
                        true
                    }
                    OP_SUB if neg <= 4095 => {
                        a64_add_imm(b, sf, rd, rn, neg as u32);
                        true
                    }
                    OP_AND => a64_try_and_imm(b, sf, rd, rn, v) != 0,
                    OP_OR => a64_try_orr_imm(b, sf, rd, rn, v) != 0,
                    OP_XOR => a64_try_eor_imm(b, sf, rd, rn, v) != 0,
                    _ => false,
                };
                if emitted {
                    if ds < 0 {
                        emit_gpr_wr(b, rd, dreg);
                    }
                    return 1;
                }
                a64_mov_imm64(b, JT1, v);
                rm = JT1;
            } else {
                return 0;
            }

            match op {
                OP_ADD => a64_add_reg(b, sf, rd, rn, rm, 0),
                OP_SUB => a64_sub_reg(b, sf, rd, rn, rm, 0),
                OP_AND => a64_and_reg(b, sf, rd, rn, rm, 0),
                OP_OR => a64_orr_reg(b, sf, rd, rn, rm, 0),
                OP_XOR => a64_eor_reg(b, sf, rd, rn, rm, 0),
                _ => return 0,
            }
            if ds < 0 {
                emit_gpr_wr(b, rd, dreg);
            }
            return 1;
        }

        emit_gpr_rd(b, sf, JT0, dreg);
        if emit_load_operand(b, s, sf, JT1) == 0 {
            return 0;
        }

        match op {
            OP_ADD => a64_add_reg(b, sf, JT2, JT0, JT1, 0),
            OP_SUB | OP_CMP => a64_sub_reg(b, sf, JT2, JT0, JT1, 0),
            OP_AND | OP_TEST => a64_and_reg(b, sf, JT2, JT0, JT1, 0),
            OP_OR => a64_orr_reg(b, sf, JT2, JT0, JT1, 0),
            OP_XOR => a64_eor_reg(b, sf, JT2, JT0, JT1, 0),
            _ => return 0,
        }

        if writes {
            emit_gpr_wr(b, JT2, dreg);
        }

        if need == 0 {
            return 1;
        }

        if is_add || is_sub {
            emit_defer_flags(b, arith_cc, JT0, JT1);
        } else {
            emit_defer_flags(b, logic_cc, JT2, JT2);
        }
    }
    1
}

/// Port of C `emit_cmp_test_high8` (src/jit.c:4341): cmp and test of a byte with ah, ch, dh or bh on either side:
/// the operands are taken as bytes and the result becomes a flag record (OCERZ_NO_HIGH8_ARITH=1 interprets them).
///
/// # Safety
///
/// As [`emit_arith`].
pub(super) unsafe fn emit_cmp_test_high8(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::decode::{OPK_IMM, OPK_MEM};
    use crate::flags::{CC_LOGIC, CC_SUB, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if G_DEFER.load(Relaxed) == 0 || u32::from(x.seg) != crate::cpu::SEG_NONE || env_set!(c"OCERZ_NO_HIGH8_ARITH") {
            return 0;
        }
        if need == 0 && G_NZCV_WANT.load(Relaxed) == 0 {
            return 1;
        }
        let ops = [&x.ops[0], &x.ops[1]];
        for o in ops {
            if u32::from(o.kind) == OPK_MEM && emit_mem_load_plain(b, insn, o, 1, JT2) == 0 {
                if emit_mem_ea(b, insn, o, JTA) == 0 {
                    return 0;
                }
                emit_commpage_guard(b, insn, JTA, core::ptr::null_mut(), core::ptr::null_mut());
                emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
                emit_guest_load_ordered(b, 1, JT2, JTA, JTU);
            }
        }
        for (k, o) in ops.into_iter().enumerate() {
            let r = if k != 0 { JT1 } else { JT0 };
            if u32::from(o.kind) == OPK_MEM {
                a64_mov_reg(b, 0, r, JT2);
            } else if u32::from(o.kind) == OPK_IMM {
                a64_mov_imm64(b, r, o.imm & 0xff);
            } else {
                emit_gpr_rd(b, 1, r, u32::from(o.reg));
                if o.high8 != 0 {
                    a64_ubfx(b, 0, r, r, 8, 8);
                } else {
                    a64_uxtb(b, r, r);
                }
            }
        }
        if u32::from(x.op) == crate::decode::OP_CMP {
            emit_defer_flags(b, cc_pack(CC_SUB, 1, 0), JT0, JT1);
        } else {
            a64_and_reg(b, 0, JT2, JT0, JT1, 0);
            emit_defer_flags(b, cc_pack(CC_LOGIC, 1, 0), JT2, JT2);
        }
    }
    1
}

/// Port of C `emit_cmp_test_narrow` (src/jit.c:4378): cmp and test of bytes and words, on registers, memory and
/// immediates (OCERZ_NO_INLINE_NARROW=1 interprets them).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites` and `n_exits` the block's
/// exit list; under the JIT lock.
pub(super) unsafe fn emit_cmp_test_narrow(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_IMM, OPK_MEM, OPK_REG};
    use crate::flags::{CC_LOGIC, CC_SUB, cc_pack};
    if cached!(bool, getenv(c"OCERZ_NO_INLINE_NARROW").is_some()) {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let op = u32::from(x.op);
        if op != crate::decode::OP_CMP && op != crate::decode::OP_TEST {
            return 0;
        }
        let d = &x.ops[0];
        let s = &x.ops[1];
        if d.size != 1 && d.size != 2 {
            return 0;
        }
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        let (d_mem, s_mem) = (dk == OPK_MEM, sk == OPK_MEM);
        if d_mem && s_mem {
            return 0;
        }
        let dh = dk == OPK_REG && d.high8 != 0;
        let sh8 = sk == OPK_REG && s.high8 != 0;
        if dk != OPK_REG && !d_mem {
            return 0;
        }
        if sk == OPK_REG || sk == OPK_MEM {
            if s.size != d.size {
                return 0;
            }
        } else if sk != OPK_IMM {
            return 0;
        }
        let defer = G_DEFER.load(Relaxed) != 0;
        let seg = u32::from(x.seg);
        if (d_mem || s_mem)
            && (!defer || (seg != crate::cpu::SEG_NONE && seg != crate::cpu::SEG_GS && seg != crate::cpu::SEG_FS))
        {
            return 0;
        }

        if dh || sh8 {
            return emit_cmp_test_high8(b, insn, need);
        }
        if !defer && need == 0 {
            return 1;
        }
        let want = G_NZCV_WANT.load(Relaxed) != 0;
        if (d_mem || s_mem) && need == 0 && !want {
            return 1;
        }

        let is_sub = op == crate::decode::OP_CMP;
        let size = i32::from(d.size);
        let mask: u64 = if size == 1 { 0xff } else { 0xffff };
        let sh = 32 - 8 * size;
        let ptr_rsp = rsp_is_ptr() != 0;
        let rsp = crate::cpu::RSP;

        if defer
            && !d_mem
            && !s_mem
            && pin_slot(dreg) >= 0
            && !(ptr_rsp && dreg == rsp)
            && (sk == OPK_IMM || (pin_slot(sreg) >= 0 && !(ptr_rsp && sreg == rsp)))
        {
            let rd = pin_hreg(pin_slot(dreg));
            if !is_sub && sk == OPK_IMM {
                let v = s.imm & mask;
                if want {
                    if a64_try_ands_imm(b, 1, JT2, rd, v) == 0 {
                        a64_mov_imm64(b, JT1, v);
                        a64_ands_reg(b, 1, JT2, rd, JT1, 0);
                    }
                    if need != 0 {
                        emit_defer_flags(b, cc_pack(CC_LOGIC, size, 0), JT2, JT2);
                    }
                    G_NZCV_KIND.store(CC_LOGIC, Relaxed);
                    G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
                    return 1;
                }
                if need == 0 {
                    return 1;
                }
                if a64_try_and_imm(b, 1, JT2, rd, v) == 0 {
                    a64_mov_imm64(b, JT1, v);
                    a64_and_reg(b, 1, JT2, rd, JT1, 0);
                }
                emit_defer_flags(b, cc_pack(CC_LOGIC, size, 0), JT2, JT2);
                return 1;
            }
            if need == 0 && !want {
                return 1;
            }
            emit_zext_narrow(b, size, JT0, rd);
            if sk == OPK_IMM {
                a64_mov_imm64(b, JT1, s.imm & mask);
            } else {
                emit_zext_narrow(b, size, JT1, pin_hreg(pin_slot(sreg)));
            }
            if want && is_sub {
                emit_narrow_cmp_nzcv(b, size, need);
                return 1;
            }
            emit_narrow_record(b, size, is_sub);
            return 1;
        }

        if s_mem && !emit_narrow_load(b, insn, s, size, JT1, exit_sites, n_exits) {
            return 0;
        }
        if d_mem {
            if !emit_narrow_load(b, insn, d, size, JT0, exit_sites, n_exits) {
                return 0;
            }
        } else {
            emit_gpr_rd(b, 1, JT0, dreg);
            emit_zext_narrow(b, size, JT0, JT0);
        }
        if sk == OPK_REG {
            let ss = pin_slot(sreg);
            let rs = if ss >= 0 && !(ptr_rsp && sreg == rsp) {
                pin_hreg(ss)
            } else {
                JT1
            };
            if rs == JT1 {
                emit_gpr_rd(b, 1, JT1, sreg);
            }
            emit_zext_narrow(b, size, JT1, rs);
        } else if !s_mem {
            a64_mov_imm64(b, JT1, s.imm & mask);
        }

        if defer {
            if want && is_sub {
                emit_narrow_cmp_nzcv(b, size, need);
                return 1;
            }
            emit_narrow_record(b, size, is_sub);
            return 1;
        }

        a64_lsl_imm(b, 0, JTA, JT0, sh);
        a64_lsl_imm(b, 0, JTU, JT1, sh);
        if is_sub {
            a64_subs_reg(b, 0, A64_ZR as i32, JTA, JTU, 0);
            a64_sub_reg(b, 1, JT2, JT0, JT1, 0);
        } else {
            a64_ands_reg(b, 0, A64_ZR as i32, JTA, JTU, 0);
            a64_and_reg(b, 1, JT2, JT0, JT1, 0);
        }

        a64_mov_imm64(b, JTF, 0);
        emit_zf_sf(b, need);
        if need & crate::cpu::PF != 0 {
            emit_pf(b, JT2);
        }
        if is_sub {
            emit_cf_of_af(b, need, A64_CC);
        }
        emit_commit_flags(b, need);
    }
    1
}

/// Port of C `emit_incdec_eager` (src/jit.c:4544): inc or dec of a 32- or 64-bit register, flags into rflags.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_incdec_eager(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let d = &x.ops[0];
        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let dreg = u32::from(d.reg);
        let is_inc = u32::from(x.op) == crate::decode::OP_INC;
        let need = need & JIT_ARITH_FLAGS & !crate::cpu::CF;

        a64_ldr(b, if sf != 0 { 8 } else { 4 }, JT0, 20, gpr_off(dreg));
        if is_inc {
            a64_adds_imm(b, sf, JT2, JT0, 1);
        } else {
            a64_subs_imm(b, sf, JT2, JT0, 1);
        }
        a64_str(b, 8, JT2, 20, gpr_off(dreg));

        if need == 0 {
            return 1;
        }

        a64_mov_imm64(b, JTF, 0);
        emit_zf_sf(b, need);
        if need & crate::cpu::PF != 0 {
            emit_pf(b, JT2);
        }

        if need & crate::cpu::OF != 0 {
            let of_const = if is_inc {
                1u64 << (i32::from(d.size) * 8 - 1)
            } else {
                crate::flags::mask(i32::from(d.size)) >> 1
            };
            a64_mov_imm64(b, JTU, of_const);
            a64_subs_reg(b, 1, A64_ZR as i32, JT2, JTU, 0);
            a64_cset(b, JTT, A64_EQ as i32);
            a64_lsl_imm(b, 0, JTT, JTT, 11);
            a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
        }

        if need & crate::cpu::AF != 0 {
            a64_ubfx(b, 1, JTT, JT2, 0, 4);
            a64_subs_imm(b, 1, A64_ZR as i32, JTT, if is_inc { 0 } else { 0xf });
            a64_cset(b, JTT, A64_EQ as i32);
            a64_lsl_imm(b, 0, JTT, JTT, 4);
            a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
        }

        emit_commit_flags(b, need);
    }
    1
}

// TODO(port): initializer at src/jit.c:4599
/// C `static uint64_t g_cur_live_after` (src/jit.c:4599).
pub(super) static G_CUR_LIVE_AFTER: AtomicU64 = AtomicU64::new(crate::flags_live::FL_ALL);

/// Port of C `incdec_cf_live` (src/jit.c:4600): whether CF is live after the instruction being emitted: inc and
/// dec leave it alone, and rebuild the old one only if a later instruction reads it.
pub(super) fn incdec_cf_live() -> i32 {
    i32::from(G_CUR_LIVE_AFTER.load(Relaxed) & crate::cpu::CF != 0)
}

/// Port of C `emit_incdec_narrow` (src/jit.c:4604): inc or dec of a pinned byte or word register.
///
/// # Safety
///
/// As [`emit_incdec_eager`].
pub(super) unsafe fn emit_incdec_narrow(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::flags::{CC_DEC, CC_INC, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let d = &x.ops[0];
        if G_DEFER.load(Relaxed) == 0
            || u32::from(d.kind) != crate::decode::OPK_REG
            || d.high8 != 0
            || (d.size != 1 && d.size != 2)
        {
            return 0;
        }
        let dreg = u32::from(d.reg);
        if pin_slot(dreg) < 0 || (rsp_is_ptr() != 0 && dreg == crate::cpu::RSP) {
            return 0;
        }
        let rd = pin_hreg(pin_slot(dreg));
        let size = i32::from(d.size);
        let is_inc = u32::from(x.op) == crate::decode::OP_INC;
        let need = need & JIT_ARITH_FLAGS & !crate::cpu::CF;
        if need != 0 {
            emit_incdec_kept_cf(b, JTU);
        }
        emit_zext_narrow(b, size, JT0, rd);
        if is_inc {
            a64_add_imm(b, 0, JT2, JT0, 1);
        } else {
            a64_sub_imm(b, 0, JT2, JT0, 1);
        }
        a64_bfi(b, 1, rd, JT2, 0, size * 8);
        if need != 0 {
            emit_zext_narrow(b, size, JT2, JT2);
            emit_defer_flags(b, cc_pack(if is_inc { CC_INC } else { CC_DEC }, size, 0), JTU, JT2);
        }
    }
    1
}

/// Port of C `emit_incdec` (src/jit.c:4631).
///
/// # Safety
///
/// As [`emit_incdec_eager`].
pub(super) unsafe fn emit_incdec(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::flags::{CC_DEC, CC_INC, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let d = &x.ops[0];
        if u32::from(d.kind) == crate::decode::OPK_REG && (d.size == 1 || d.size == 2) {
            return emit_incdec_narrow(b, insn, need);
        }
        if G_DEFER.load(Relaxed) == 0 {
            return emit_incdec_eager(b, insn, need);
        }
        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let dreg = u32::from(d.reg);
        let is_inc = u32::from(x.op) == crate::decode::OP_INC;
        let need = need & JIT_ARITH_FLAGS & !crate::cpu::CF;

        if need == 0 {
            let ds = pin_slot(dreg);
            if ds >= 0 {
                let rd = pin_hreg(ds);
                if is_inc {
                    a64_add_imm(b, sf, rd, rd, 1);
                } else {
                    a64_sub_imm(b, sf, rd, rd, 1);
                }
                return 1;
            }
        }

        emit_gpr_rd(b, sf, JT0, dreg);
        if is_inc {
            a64_add_imm(b, sf, JT2, JT0, 1);
        } else {
            a64_sub_imm(b, sf, JT2, JT0, 1);
        }
        emit_gpr_wr(b, JT2, dreg);

        if need == 0 {
            return 1;
        }

        emit_incdec_kept_cf(b, JT0);
        emit_gpr_rd(b, 1, JT1, dreg);
        emit_defer_flags(
            b,
            cc_pack(if is_inc { CC_INC } else { CC_DEC }, i32::from(d.size), 0),
            JT0,
            JT1,
        );
    }
    1
}

/// Port of C `emit_mov_logic_pair` (src/jit.c:4679): `mov r, s` and an and, or or xor of r with flags dead, as one
/// three-operand instruction.
///
/// # Safety
///
/// `b` a valid emission buffer, `mov` and `logic` consecutive instructions, `logic_label` null or writable; under
/// the JIT lock.
pub(super) unsafe fn emit_mov_logic_pair(
    b: *mut A64Buf,
    mov: *const X86Insn,
    logic: *const X86Insn,
    logic_need: u64,
    logic_label: *mut *mut u32,
) -> i32 {
    use crate::decode::{OP_AND, OP_MOV, OP_OR, OP_XOR, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let (mov, logic) = (&*mov, &*logic);
        let lop = u32::from(logic.op);
        if mov.lock != 0
            || logic.lock != 0
            || logic_need != 0
            || u32::from(mov.op) != OP_MOV
            || (lop != OP_AND && lop != OP_OR && lop != OP_XOR)
            || mov.nops != 2
            || logic.nops != 2
            || mov.rip + u64::from(mov.len) != logic.rip
        {
            return 0;
        }

        let (md, ms) = (&mov.ops[0], &mov.ops[1]);
        let (ld, ls) = (&logic.ops[0], &logic.ops[1]);
        if u32::from(md.kind) != OPK_REG
            || u32::from(ms.kind) != OPK_REG
            || u32::from(ld.kind) != OPK_REG
            || md.high8 != 0
            || ms.high8 != 0
            || ld.high8 != 0
            || (md.size != 4 && md.size != 8)
            || ms.size != md.size
            || ld.size != md.size
            || ld.reg != md.reg
            || ls.size != md.size
        {
            return 0;
        }
        let lsk = u32::from(ls.kind);
        if lsk == OPK_REG {
            if ls.high8 != 0 {
                return 0;
            }
        } else if lsk != OPK_IMM {
            return 0;
        }

        let sf = i32::from(md.size == 8);
        let (mdreg, msreg, lsreg) = (u32::from(md.reg), u32::from(ms.reg), u32::from(ls.reg));
        let ds = val_slot(mdreg);
        let ss = val_slot(msreg);
        let rd = if ds >= 0 { pin_hreg(ds) } else { JT2 };
        let rn = if ss >= 0 { pin_hreg(ss) } else { JT0 };
        if ss < 0 {
            emit_gpr_rd(b, sf, JT0, msreg);
        }

        if !logic_label.is_null() {
            *logic_label = a64_label(b);
        }

        let mut rm = JT1;
        if lsk == OPK_IMM {
            let v = if sf != 0 { ls.imm } else { ls.imm & 0xffff_ffff };
            let emitted = match lop {
                OP_AND => a64_try_and_imm(b, sf, rd, rn, v),
                OP_OR => a64_try_orr_imm(b, sf, rd, rn, v),
                _ => a64_try_eor_imm(b, sf, rd, rn, v),
            };
            if emitted != 0 {
                if ds < 0 {
                    emit_gpr_wr(b, rd, mdreg);
                }
                return 1;
            }
            a64_mov_imm64(b, JT1, v);
        } else if lsreg == mdreg || lsreg == msreg {
            rm = rn;
        } else {
            let ls_slot = val_slot(lsreg);
            if ls_slot >= 0 {
                rm = pin_hreg(ls_slot);
            } else {
                emit_gpr_rd(b, sf, JT1, lsreg);
            }
        }

        match lop {
            OP_AND => a64_and_reg(b, sf, rd, rn, rm, 0),
            OP_OR => a64_orr_reg(b, sf, rd, rn, rm, 0),
            _ => a64_eor_reg(b, sf, rd, rn, rm, 0),
        }
        if ds < 0 {
            emit_gpr_wr(b, rd, mdreg);
        }
    }
    1
}

/// Port of C `emit_add_inc_pair` (src/jit.c:4758): an add whose only live flag is the CF the following inc keeps,
/// and that inc, as one sequence.
///
/// # Safety
///
/// `b` a valid emission buffer, `add` and `inc` consecutive instructions, `inc_label` null or writable; under the
/// JIT lock.
pub(super) unsafe fn emit_add_inc_pair(
    b: *mut A64Buf,
    add: *const X86Insn,
    inc: *const X86Insn,
    add_need: u64,
    inc_need: u64,
    inc_label: *mut *mut u32,
) -> i32 {
    use crate::decode::{OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let (add, inc) = (&*add, &*inc);
        if G_DEFER.load(Relaxed) == 0
            || G_NO_ADDINCFUSE.load(Relaxed) != 0
            || G_NO_LAZYFLAGS.load(Relaxed) != 0
            || add.lock != 0
            || inc.lock != 0
        {
            return 0;
        }
        if u32::from(add.op) != crate::decode::OP_ADD
            || u32::from(inc.op) != crate::decode::OP_INC
            || add.nops != 2
            || inc.nops != 1
            || add.rip + u64::from(add.len) != inc.rip
        {
            return 0;
        }

        let (d, s, id) = (&add.ops[0], &add.ops[1], &inc.ops[0]);
        if u32::from(d.kind) != OPK_REG
            || u32::from(id.kind) != OPK_REG
            || d.high8 != 0
            || id.high8 != 0
            || (d.size != 4 && d.size != 8)
            || id.reg != d.reg
            || id.size != d.size
        {
            return 0;
        }
        let sk = u32::from(s.kind);
        if sk == OPK_REG {
            if s.high8 != 0 || s.size != d.size {
                return 0;
            }
        } else if sk != OPK_IMM || s.size != d.size {
            return 0;
        }

        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        if add_need != crate::cpu::CF || inc_need == 0 {
            return 0;
        }
        if val_slot(dreg) != pin_slot(dreg) || (sk == OPK_REG && val_slot(sreg) != pin_slot(sreg)) {
            return 0;
        }

        let sf = i32::from(d.size == 8);
        let ds = pin_slot(dreg);
        let rd = if ds >= 0 { pin_hreg(ds) } else { JT2 };
        if ds < 0 {
            emit_gpr_rd(b, sf, rd, dreg);
        }
        let mut emitted = false;
        let mut rm = JT1;
        if sk == OPK_IMM {
            let v = if sf != 0 { s.imm } else { s.imm & 0xffff_ffff };
            if v <= 4095 {
                a64_adds_imm(b, sf, rd, rd, v as u32);
                emitted = true;
            } else {
                a64_mov_imm64(b, JT1, v);
            }
        } else {
            let ss = pin_slot(sreg);
            if sreg == dreg {
                rm = rd;
            } else if ss >= 0 {
                rm = pin_hreg(ss);
            } else {
                emit_gpr_rd(b, sf, JT1, sreg);
            }
        }
        if !emitted {
            a64_adds_reg(b, sf, rd, rd, rm, 0);
        }
        a64_cset(b, JT0, A64_CS as i32);
        if !inc_label.is_null() {
            *inc_label = a64_label(b);
        }
        a64_add_imm(b, sf, rd, rd, 1);
        if ds < 0 {
            emit_gpr_wr(b, rd, dreg);
        }
        emit_defer_flags(
            b,
            crate::flags::cc_pack(crate::flags::CC_INC, i32::from(d.size), 0),
            JT0,
            rd,
        );
    }
    1
}

/// Port of C `emit_zero_count_write` (src/jit.c:4830): a 32-bit shift or rotate by a count that masks to 0 still
/// writes its register, clearing the upper half.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_zero_count_write(b: *mut A64Buf, insn: *const X86Insn) {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let d = &x.ops[0];
        if u32::from(d.kind) != crate::decode::OPK_REG || d.size != 4 || x.mode32 != 0 {
            return;
        }
        let dreg = u32::from(d.reg);
        let ds = pin_slot(dreg);
        if ds >= 0 && !(rsp_is_ptr() != 0 && dreg == crate::cpu::RSP) {
            a64_mov_reg(b, 0, pin_hreg(ds), pin_hreg(ds));
            return;
        }
        emit_gpr_rd(b, 0, JT0, dreg);
        emit_gpr_wr(b, JT0, dreg);
    }
}

/// Port of C `emit_shift_eager` (src/jit.c:4844): shl, shr or sar of a register by an immediate, flags into rflags.
///
/// # Safety
///
/// As [`emit_zero_count_write`].
pub(super) unsafe fn emit_shift_eager(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::{CF, OF, PF, SF, ZF};
    use crate::decode::{OP_SAR, OP_SHL, OP_SHR};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if u32::from(s.kind) != crate::decode::OPK_IMM {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let bits = i32::from(d.size) * 8;
        let dreg = u32::from(d.reg);
        let cnt = (s.imm & if sf != 0 { 63 } else { 31 }) as i32;
        if cnt == 0 {
            if sf == 0 && x.mode32 == 0 {
                a64_ldr(b, 4, JT0, 20, gpr_off(dreg));
                a64_str(b, 8, JT0, 20, gpr_off(dreg));
            }
            return 1;
        }

        let op = u32::from(x.op);
        a64_ldr(b, if sf != 0 { 8 } else { 4 }, JT0, 20, gpr_off(dreg));

        match op {
            OP_SHL => a64_lsl_imm(b, sf, JT2, JT0, cnt),
            OP_SHR => a64_lsr_imm(b, sf, JT2, JT0, cnt),
            OP_SAR => a64_asr_imm(b, sf, JT2, JT0, cnt),
            _ => return 0,
        }
        a64_str(b, 8, JT2, 20, gpr_off(dreg));

        let mut emit = need;
        if op == OP_SHL && need & OF != 0 {
            emit |= CF | SF;
        }

        if emit == 0 {
            return 1;
        }

        if emit & (ZF | SF) != 0 {
            a64_subs_imm(b, sf, A64_ZR as i32, JT2, 0);
        }
        a64_mov_imm64(b, JTF, 0);
        emit_zf_sf(b, emit);
        if emit & PF != 0 {
            emit_pf(b, JT2);
        }

        if op == OP_SHL {
            if emit & CF != 0 {
                let cf_bit = bits - cnt;
                if cf_bit >= 0 && cf_bit < bits {
                    a64_ubfx(b, sf, JTT, JT0, cf_bit, 1);
                    a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
                }
            }
            if emit & OF != 0 {
                a64_ubfx(b, 1, JTT, JTF, 0, 1);
                a64_ubfx(b, 1, JTU, JTF, 7, 1);
                a64_eor_reg(b, 1, JTT, JTT, JTU, 0);
                a64_lsl_imm(b, 0, JTT, JTT, 11);
                a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
            }
        } else if op == OP_SHR {
            if emit & CF != 0 {
                a64_ubfx(b, sf, JTT, JT0, cnt - 1, 1);
                a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
            }
            if emit & OF != 0 {
                a64_ubfx(b, sf, JTT, JT0, bits - 1, 1);
                a64_lsl_imm(b, 0, JTT, JTT, 11);
                a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
            }
        } else if emit & CF != 0 {
            let shift = (cnt - 1).min(63);
            if sf != 0 {
                a64_asr_imm(b, 1, JTT, JT0, shift);
            } else {
                a64_sxtw(b, JTT, JT0);
                a64_asr_imm(b, 1, JTT, JTT, shift);
            }
            a64_ubfx(b, 1, JTT, JTT, 0, 1);
            a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
        }
        emit_commit_flags(b, emit);
    }
    1
}

/// Port of C `emit_shift_mem_imm` (src/jit.c:4942): a shift of memory by an immediate with its flags dead, as a
/// load, the shift and a store (OCERZ_NO_SHIFT_MEM_IMM=1 interprets it).
///
/// # Safety
///
/// As [`emit_zero_count_write`].
pub(super) unsafe fn emit_shift_mem_imm(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::decode::{OP_SAR, OP_SHL, OP_SHR};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if need != 0
            || x.nops != 2
            || u32::from(d.kind) != crate::decode::OPK_MEM
            || u32::from(s.kind) != crate::decode::OPK_IMM
            || x.lock != 0
        {
            return 0;
        }
        let op = u32::from(x.op);
        if op != OP_SHL && op != OP_SHR && op != OP_SAR {
            return 0;
        }
        let size = i32::from(d.size);
        if !matches!(size, 1 | 2 | 4 | 8) {
            return 0;
        }
        if env_set!(c"OCERZ_NO_SHIFT_MEM_IMM")
            || u32::from(x.seg) != crate::cpu::SEG_NONE
            || mem_native_store_ok() == 0
            || (x.addrsize != 8 && !(x.addrsize == 4 && x.mode32 != 0))
        {
            return 0;
        }
        if rsp_is_ptr() != 0 && (u32::from(d.base) == crate::cpu::RSP || u32::from(d.index) == crate::cpu::RSP) {
            return 0;
        }
        let cnt = (s.imm as u32 & if size == 8 { 63 } else { 31 }) as i32;
        if cnt == 0 {
            return 1;
        }
        let sf = i32::from(size == 8);
        if emit_mem_ea(b, insn, d, JTA) == 0 {
            return 0;
        }
        emit_commpage_guard(b, insn, JTA, core::ptr::null_mut(), core::ptr::null_mut());
        emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
        emit_guest_load_ordered(b, size, JT0, JTA, JTU);
        match op {
            OP_SHL => a64_lsl_imm(b, sf, JT0, JT0, cnt),
            OP_SHR => a64_lsr_imm(b, sf, JT0, JT0, cnt),
            _ => {
                if size == 1 {
                    a64_sxtb(b, 0, JT0, JT0);
                } else if size == 2 {
                    a64_sxth(b, 0, JT0, JT0);
                }
                a64_asr_imm(b, sf, JT0, JT0, cnt);
            }
        }
        emit_guest_store_ordered(b, size, JT0, JTA, JTU);
    }
    1
}

/// Port of C `shift_cf_nzcv` (src/jit.c:4981): CF for the consumer that asked for it (g_nzcv_want) from a shift by
/// `cnt` of the value in `src`: the last bit the shift will move out, tested before it does, in bt's NZCV.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn shift_cf_nzcv(b: *mut A64Buf, sf: i32, src: i32, op: u32, cnt: u32, bits: i32) {
    if G_NZCV_WANT.load(Relaxed) == 0 {
        return;
    }
    let bit = if op == crate::decode::OP_SHL {
        bits as u32 - cnt
    } else {
        cnt - 1
    };
    // SAFETY: per the contract.
    unsafe {
        if a64_try_ands_imm(b, sf, A64_ZR as i32, src, 1u64 << bit) == 0 {
            a64_lsr_imm(b, sf, JTU, src, bit as i32);
            a64_try_ands_imm(b, sf, A64_ZR as i32, JTU, 1);
        }
    }
    G_NZCV_KIND.store(NZCV_KIND_BT as u32, Relaxed);
    G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
}

/// Port of C `emit_shift` (src/jit.c:4993): shl, shr or sar by an immediate.
///
/// # Safety
///
/// As [`emit_zero_count_write`].
pub(super) unsafe fn emit_shift(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::decode::{OP_SAR, OP_SHL, OP_SHR, OPK_IMM, OPK_MEM, OPK_REG};
    use crate::flags::cc_pack;
    // SAFETY: per the contract.
    unsafe {
        if G_DEFER.load(Relaxed) == 0 {
            return emit_shift_eager(b, insn, need);
        }
        let x = &*insn;
        if u32::from(x.ops[0].kind) == OPK_MEM {
            return emit_shift_mem_imm(b, insn, need);
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let op = u32::from(x.op);
        let shift = op == OP_SHL || op == OP_SHR || op == OP_SAR;
        let dreg = u32::from(d.reg);
        if u32::from(d.kind) == OPK_REG
            && d.high8 == 0
            && (d.size == 1 || d.size == 2)
            && u32::from(s.kind) == OPK_IMM
            && pin_slot(dreg) >= 0
            && !(rsp_is_ptr() != 0 && dreg == crate::cpu::RSP)
            && shift
        {
            let ncnt = (s.imm & 31) as i32;
            if ncnt == 0 {
                return 1;
            }
            let rd = pin_hreg(pin_slot(dreg));
            let size = i32::from(d.size);
            if op != OP_SAR {
                emit_zext_narrow(b, size, JT0, rd);
            } else if size == 1 {
                a64_sxtb(b, 0, JT0, rd);
            } else {
                a64_sxth(b, 0, JT0, rd);
            }
            match op {
                OP_SHL => a64_lsl_imm(b, 0, JT2, JT0, ncnt),
                OP_SHR => a64_lsr_imm(b, 0, JT2, JT0, ncnt),
                _ => a64_asr_imm(b, 0, JT2, JT0, ncnt),
            }
            a64_bfi(b, 1, rd, JT2, 0, size * 8);
            if need != 0 {
                if op == OP_SAR {
                    emit_zext_narrow(b, size, JT0, JT0);
                }
                a64_mov_imm64(b, JT1, ncnt as u64);
                emit_defer_flags(b, cc_pack(shift_cc_kind(op), size, 0), JT0, JT1);
            }
            return 1;
        }
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if u32::from(s.kind) != OPK_IMM {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let bits = i32::from(d.size) * 8;
        let cnt = (s.imm & if sf != 0 { 63 } else { 31 }) as i32;
        if cnt == 0 {
            emit_zero_count_write(b, insn);
            return 1;
        }

        if need == 0 {
            let ds = pin_slot(dreg);
            if ds >= 0 {
                let rd = pin_hreg(ds);
                let mut rn = rd;
                if shift {
                    let mut hs = 0;
                    let idx = G_CUR_INSN_IDX.load(Relaxed);
                    if fuse_prev_mov(b, dreg, i32::from(d.size), &raw mut hs, insn) >= 0 {
                        rn = hs;
                    } else if !g_cur_insns_fwd().is_null() && idx >= 0 {
                        let at = (*G_MOV_SINK_AT.get())[idx as usize];
                        if at >= 0 {
                            let mov = &*g_cur_insns_fwd().add(at as usize);
                            rn = pin_hreg(pin_slot(u32::from(mov.ops[1].reg)));
                        }
                    }
                    shift_cf_nzcv(b, sf, rn, op, cnt as u32, bits);
                }
                match op {
                    OP_SHL => a64_lsl_imm(b, sf, rd, rn, cnt),
                    OP_SHR => a64_lsr_imm(b, sf, rd, rn, cnt),
                    OP_SAR => a64_asr_imm(b, sf, rd, rn, cnt),
                    _ => return 0,
                }
                return 1;
            }
        }
        emit_gpr_rd(b, sf, JT0, dreg);
        if shift {
            shift_cf_nzcv(b, sf, JT0, op, cnt as u32, bits);
        }

        match op {
            OP_SHL => a64_lsl_imm(b, sf, JT2, JT0, cnt),
            OP_SHR => a64_lsr_imm(b, sf, JT2, JT0, cnt),
            OP_SAR => a64_asr_imm(b, sf, JT2, JT0, cnt),
            _ => return 0,
        }
        emit_gpr_wr(b, JT2, dreg);

        if need == 0 {
            return 1;
        }

        a64_mov_imm64(b, JT1, cnt as u64);
        emit_defer_flags(b, cc_pack(shift_cc_kind(op), i32::from(d.size), 0), JT0, JT1);
    }
    1
}

/// C `static int g_no_inline_imul` (src/jit.c:5079).
pub(super) static G_NO_INLINE_IMUL: AtomicI32 = AtomicI32::new(-1);

/// Port of C `imul_inline_enabled` (src/jit.c:5081).
pub(super) fn imul_inline_enabled() -> i32 {
    cached!(i32, i32::from(!env_set!(c"OCERZ_NO_INLINE_IMUL")))
}

/// Port of C `emit_imul_src` (src/jit.c:5090): an imul source, sign-extended to 64 bits, into `dst`.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `op` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_imul_src(b: *mut A64Buf, insn: *const X86Insn, op: *const X86Operand, dst: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let o = &*op;
        let kind = u32::from(o.kind);
        let size = i32::from(o.size);
        if kind == crate::decode::OPK_MEM {
            if size != 4 && size != 8 {
                return 0;
            }
            if emit_mem_load_any(b, insn, op, size, dst) == 0 {
                return 0;
            }
            if size == 4 {
                a64_sxtw(b, dst, dst);
            }
            return 1;
        }
        if kind == crate::decode::OPK_REG {
            if o.high8 != 0 {
                return 0;
            }
            if size == 8 {
                emit_gpr_rd(b, 1, dst, u32::from(o.reg));
            } else if size == 4 {
                emit_gpr_rd_sw(b, dst, u32::from(o.reg));
            } else {
                return 0;
            }
            return 1;
        }
        if kind == crate::decode::OPK_IMM {
            a64_mov_imm64(b, dst, crate::flags::sext(o.imm, size) as u64);
            return 1;
        }
    }
    0
}

/// Port of C `emit_mul_wide` (src/jit.c:5119): one-operand mul and imul of 32 or 64 bits with rax and rdx pinned.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_mul_wide(b: *mut A64Buf, insn: *const X86Insn, need: u64, is_signed: i32) -> i32 {
    use crate::cpu::{RAX, RDX};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let o = &x.ops[0];
        let size = i32::from(o.size);
        if x.nops != 1 || (size != 4 && size != 8) {
            return 0;
        }
        if G_PIN_CLASS.load(Relaxed) != 3 || pin_slot(RAX) < 0 || pin_slot(RDX) < 0 {
            return 0;
        }
        if G_DEFER.load(Relaxed) == 0 {
            return 0;
        }
        let sf = size == 8;
        let hax = pin_hreg(pin_slot(RAX));
        let hdx = pin_hreg(pin_slot(RDX));
        let src = if u32::from(o.kind) == crate::decode::OPK_REG {
            if o.high8 != 0 || val_slot(u32::from(o.reg)) < 0 {
                return 0;
            }
            pin_hreg(pin_slot(u32::from(o.reg)))
        } else if u32::from(o.kind) == crate::decode::OPK_MEM {
            if emit_mem_load_any(b, insn, o, size, JT1) == 0 {
                return 0;
            }
            JT1
        } else {
            return 0;
        };
        if sf {
            if is_signed != 0 {
                a64_smulh(b, JT2, hax, src);
            } else {
                a64_umulh(b, JT2, hax, src);
            }
            a64_mul(b, 1, hax, hax, src);
            a64_mov_reg(b, 1, hdx, JT2);
        } else {
            a64_mov_reg(b, 0, JT0, hax);
            a64_mov_reg(b, 0, JT1, src);
            if is_signed != 0 {
                a64_sxtw(b, JT0, JT0);
                a64_sxtw(b, JT1, JT1);
            }
            a64_mul(b, 1, JT2, JT0, JT1);
            a64_mov_reg(b, 0, hax, JT2);
            a64_lsr_imm(b, 1, hdx, JT2, 32);
        }
        if need != 0 {
            let kind = if is_signed != 0 {
                crate::flags::CC_IMUL
            } else {
                crate::flags::CC_MUL
            };
            emit_defer_flags(b, crate::flags::cc_pack(kind, size, 0), hax, hdx);
        }
    }
    1
}

/// Port of C `emit_imul` (src/jit.c:5152): two- and three-operand imul of 32 or 64 bits.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_imul(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::{CF, OF, RSP};
    use crate::decode::{OPK_IMM, OPK_MEM, OPK_REG};
    if imul_inline_enabled() == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if u32::from(x.op) != crate::decode::OP_IMUL || x.nops < 2 || x.nops > 3 {
            return 0;
        }

        let d = &x.ops[0];
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let dreg = u32::from(d.reg);

        let s1 = if x.nops == 3 { &x.ops[1] } else { &x.ops[0] };
        let s2 = if x.nops == 3 { &x.ops[2] } else { &x.ops[1] };

        if u32::from(s1.kind) != OPK_IMM && s1.size != d.size {
            return 0;
        }
        if u32::from(s2.kind) != OPK_IMM && s2.size != d.size {
            return 0;
        }
        let is_rsp = |o: &X86Operand| u32::from(o.kind) == OPK_REG && u32::from(o.reg) == RSP;
        if rsp_is_ptr() != 0 && (dreg == RSP || is_rsp(s1) || is_rsp(s2)) {
            return 0;
        }

        if need == 0 {
            let ds = pin_slot(dreg);
            if ds >= 0 {
                let mut src = [0i32; 2];
                let ops = [s1, s2];
                let mut fused_hs = -1;
                if u32::from(s1.kind) == OPK_REG
                    && s1.high8 == 0
                    && u32::from(s1.reg) == dreg
                    && (u32::from(s2.kind) == OPK_IMM || (u32::from(s2.kind) == OPK_REG && s2.high8 == 0))
                {
                    fuse_prev_mov(b, dreg, i32::from(d.size), &raw mut fused_hs, insn);
                }
                let first_mem = u32::from(ops[1].kind) == OPK_MEM;
                for k in 0..2 {
                    let i = if first_mem { 1 - k } else { k };
                    if i == 0 && fused_hs >= 0 {
                        src[0] = fused_hs;
                        continue;
                    }
                    let o = ops[i];
                    let tmp = if i != 0 { JT1 } else { JT0 };
                    let kind = u32::from(o.kind);
                    if kind == OPK_REG {
                        if o.high8 != 0 {
                            return 0;
                        }
                        let ps = pin_slot(u32::from(o.reg));
                        if ps >= 0 {
                            src[i] = pin_hreg(ps);
                            continue;
                        }
                        emit_gpr_rd(b, sf, tmp, u32::from(o.reg));
                    } else if kind == OPK_IMM {
                        a64_mov_imm64(b, tmp, if sf != 0 { o.imm } else { o.imm & 0xffff_ffff });
                    } else if kind != OPK_MEM || emit_mem_load_any(b, insn, o, i32::from(d.size), tmp) == 0 {
                        return 0;
                    }
                    src[i] = tmp;
                }
                a64_mul(b, sf, pin_hreg(ds), src[0], src[1]);
                return 1;
            }
        }

        a64_str(b, 4, A64_ZR as i32, 20, CC_OP_OFF);
        let s2_mem = u32::from(s2.kind) == OPK_MEM;
        if s2_mem && emit_imul_src(b, insn, s2, JT1) == 0 {
            return 0;
        }
        if emit_imul_src(b, insn, s1, JT0) == 0 {
            return 0;
        }
        if !s2_mem && emit_imul_src(b, insn, s2, JT1) == 0 {
            return 0;
        }

        a64_mul(b, 1, JT2, JT0, JT1);
        if sf != 0 && need & (CF | OF) != 0 {
            a64_smulh(b, JTA, JT0, JT1);
        }

        if sf != 0 {
            emit_gpr_wr(b, JT2, dreg);
        } else {
            a64_mov_reg(b, 0, JTT, JT2);
            emit_gpr_wr(b, JTT, dreg);
        }

        if need == 0 {
            return 1;
        }

        a64_mov_imm64(b, JTF, 0);
        if need & (CF | OF) != 0 {
            if sf != 0 {
                a64_asr_imm(b, 1, JTU, JT2, 63);
                a64_subs_reg(b, 1, A64_ZR as i32, JTA, JTU, 0);
            } else {
                a64_sxtw(b, JTU, JT2);
                a64_subs_reg(b, 1, A64_ZR as i32, JT2, JTU, 0);
            }
            a64_cset(b, JTT, A64_NE as i32);
            if need & CF != 0 {
                a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
            }
            if need & OF != 0 {
                a64_lsl_imm(b, 0, JTU, JTT, 11);
                a64_orr_reg(b, 1, JTF, JTF, JTU, 0);
            }
        }
        emit_commit_flags(b, need);
    }
    1
}

/// Port of C `mem_native_store_ok` (src/jit.c:5264): whether stores may be native (no memory watch is set).
pub(super) fn mem_native_store_ok() -> i32 {
    i32::from(crate::vm::WATCH_ADDR.load(Relaxed) == 0 && crate::vm::WATCH_VAL.load(Relaxed) == 0)
}

/// Port of C `ea_fold` (src/jit.c:5269): what is added to guest addresses as they are formed (the guest base,
/// except in the Wine layout where the guard adds it).
pub(super) fn ea_fold() -> u64 {
    if crate::mem::LOW_BASE.load(Relaxed) != 0 {
        0
    } else {
        crate::mem::GUEST_BASE.load(Relaxed)
    }
}

/// Port of C `emit_add_const` (src/jit.c:5274).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_add_const(b: *mut A64Buf, reg: i32, c: u64) {
    if c != 0 {
        // SAFETY: per the contract.
        unsafe {
            a64_mov_imm64(b, JTU, c);
            a64_add_reg(b, 1, reg, reg, JTU, 0);
        }
    }
}

/// Port of C `m32_addr_src` (src/jit.c:5282): the host register holding a 32-bit address register.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn m32_addr_src(b: *mut A64Buf, greg: u32, scratch: i32) -> i32 {
    let s = pin_slot(greg);
    if s >= 0 {
        return pin_hreg(s);
    }
    // SAFETY: per the contract.
    unsafe { emit_gpr_rd(b, 0, scratch, greg) };
    scratch
}

/// Port of C `emit_mem_ea32` (src/jit.c:5291): the address of a 32-bit code operand into `addr_reg`; 0 when it
/// cannot be formed here.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `op` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_mem_ea32(b: *mut A64Buf, _insn: *const X86Insn, op: *const X86Operand, addr_reg: i32) -> i32 {
    let fold = ea_fold();
    // SAFETY: per the contract.
    unsafe {
        let op = &*op;
        let (base, index) = (u32::from(op.base), u32::from(op.index));
        let has_b = base != crate::cpu::REG_NONE;
        let mut has_i = index != crate::cpu::REG_NONE;
        let sc = i32::from(op.scale & 3);
        let disp = op.disp;
        let d32 = disp as u32;

        if rsp_is_ptr() != 0 && ((has_b && base == crate::cpu::RSP) || (has_i && index == crate::cpu::RSP)) {
            return 0;
        }

        if !has_b && !has_i {
            a64_mov_imm64(b, addr_reg, u64::from(d32).wrapping_add(fold));
            return 1;
        }

        let mut fold_reg = -1;
        if fold != 0 {
            if jgb_usable() != 0 && fold == crate::mem::GUEST_BASE.load(Relaxed) {
                fold_reg = JGB;
            } else {
                a64_mov_imm64(b, JTU, fold);
                fold_reg = JTU;
            }
        }

        if fold_reg >= 0 && d32 == 0 && has_b != has_i {
            let g = if has_b { base } else { index };
            let r = m32_addr_src(b, g, addr_reg);
            a64_add_ext_uxtw(b, addr_reg, fold_reg, r, if has_b { 0 } else { sc });
            return 1;
        }

        let rb = if has_b { m32_addr_src(b, base, JT0) } else { -1 };
        let ri = if has_i {
            m32_addr_src(b, index, if rb == JT0 { JTT } else { JT0 })
        } else {
            -1
        };
        let t = addr_reg;
        let mut have = false;

        if has_b && has_i && disp == 0 {
            a64_add_reg(b, 0, t, rb, ri, sc);
            have = true;
            has_i = false;
        } else if has_b && (-4095..=4095).contains(&disp) {
            if disp > 0 {
                a64_add_imm(b, 0, t, rb, disp as u32);
            } else if disp < 0 {
                a64_sub_imm(b, 0, t, rb, (-disp) as u32);
            } else {
                a64_mov_reg(b, 0, t, rb);
            }
            have = true;
        } else {
            if d32 != 0 {
                a64_mov_imm64(b, t, u64::from(d32));
                have = true;
            }
            if has_b {
                if have {
                    a64_add_reg(b, 0, t, t, rb, 0);
                } else {
                    a64_mov_reg(b, 0, t, rb);
                    have = true;
                }
            }
        }
        if has_i {
            if have {
                a64_add_reg(b, 0, t, t, ri, sc);
            } else {
                a64_lsl_imm(b, 0, t, ri, sc);
            }
        }
        if fold_reg >= 0 {
            a64_add_reg(b, 1, addr_reg, fold_reg, t, 0);
        }
    }
    1
}

/// Port of C `emit_mem_ea` (src/jit.c:5358): the address of a memory operand into `addr_reg`, folded with
/// [`ea_fold`], noting in the g_ea globals what is known about it; 0 when it cannot be formed here.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `op` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_mem_ea(b: *mut A64Buf, insn: *const X86Insn, op: *const X86Operand, addr_reg: i32) -> i32 {
    use crate::cpu::{Cpu, REG_NONE, RSP, SEG_FS, SEG_GS, SEG_NONE};
    G_CONST_EA_VALID.store(0, Relaxed);
    G_EA_IS_CONST.store(0, Relaxed);
    G_EA_W32.store(0, Relaxed);
    G_EA_LOWHOISTED.store(0, Relaxed);
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    let lowhoisted = |reg: i32| {
        G_EA_LOWHOISTED.store(1, Relaxed);
        G_EA_LOWHOISTED_REG.store(reg, Relaxed);
    };
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let o = &*op;
        let seg = u32::from(x.seg);
        let mode32 = x.mode32 != 0;
        // esp-relative operands of 32-bit code are stack accesses too, plain as their push and pop already are.
        // A load dep_plain_mark left plain is plain in every layout, and through gs.
        let dep = G_DEP_PLAIN_OP.load(Relaxed);
        let plain = (low_base != 0
            && seg == SEG_NONE
            && mem_plain_access_ok(op) != 0
            && (!mode32 || !env_set!(c"OCERZ_NO_M32_STACK_PLAIN")))
            || (!dep.is_null() && core::ptr::eq(op, dep));
        G_EA_PLAIN.store(i32::from(plain), Relaxed);
        let fold = ea_fold();
        if seg != SEG_NONE {
            let no_seg = cached!(bool, getenv(c"OCERZ_NO_INLINE_SEG").is_some());
            let no_low_seg = cached!(bool, getenv(c"OCERZ_NO_LOW_SEG").is_some());
            if no_seg || o.riprel != 0 || (x.addrsize == 4 && !mode32) || (low_base != 0 && no_low_seg) {
                return 0;
            }
        }
        if o.riprel != 0 {
            let ga = (o.disp as u64).wrapping_add(fold);
            let is_const = seg == SEG_NONE;
            G_EA_IS_CONST.store(i32::from(is_const), Relaxed);
            G_EA_CONST.store(ga, Relaxed);
            // Below 12 GB in the Wine layout the host address is a constant too: the guard's orr is folded into
            // the mov, and the guard takes it as translated.
            if is_const
                && low_base != 0
                && fold == 0
                && ga < crate::mem::LOW_LIMIT
                && low_guard_fast_ok() != 0
                && (insn_stack_implicit(insn) == 0 || G_EA_TARGET.load(Relaxed) != 0)
                && !env_set!(c"OCERZ_NO_RIP_LOWFOLD")
            {
                emit_const_lit(b, addr_reg, ga | low_base);
                lowhoisted(addr_reg);
                return 1;
            }
            // an address in a DLL takes three instructions to build: one load from the block's literal pool
            emit_const_lit(b, addr_reg, ga);
            return 1;
        }
        let (base, index) = (u32::from(o.base), u32::from(o.index));
        let has_index = index != REG_NONE;
        let sc = i32::from(o.scale & 3);
        let fs_off = core::mem::offset_of!(Cpu, fs_base) as u32;
        let gs_off = core::mem::offset_of!(Cpu, gs_base) as u32;
        if x.addrsize == 4 {
            if !mode32 || emit_mem_ea32(b, insn, op, addr_reg) == 0 {
                return 0;
            }
            if seg == SEG_FS || seg == SEG_GS {
                a64_ldr(b, 8, JT0, 20, if seg == SEG_FS { fs_off } else { gs_off });
                a64_add_reg(b, 1, addr_reg, addr_reg, JT0, 0);
            } else if seg == SEG_NONE && fold == 0 {
                G_EA_W32.store(1, Relaxed);
                if base == REG_NONE && !has_index {
                    G_EA_IS_CONST.store(1, Relaxed);
                    G_EA_CONST.store(u64::from(o.disp as u32), Relaxed);
                }
            }
            return 1;
        }
        if x.addrsize != 8 {
            return 0;
        }
        let mut loose = 0;
        let ls = llh_slot_ex(insn, op, &raw mut loose);
        let n_larm = G_N_LARM.load(Relaxed);
        if ls >= 0 && loose != 0 && (n_larm as u64) < LLH_ARMS_MAX {
            // The operand's own index check, then the address off the hoisted base.  Out of range, the arm forms
            // and translates the whole address and comes back past the displacement.
            let other = llh_other(op, ls);
            let hx = pin_hreg(pin_slot(other));
            if G_LLH_WIDE.load(Relaxed) != 0 {
                a64_add_reg(b, 1, JTT, JMEMAUX, hx, sc);
                a64_lsr_imm(b, 1, JTT, JTT, 31);
            } else {
                a64_lsr_imm(b, 1, JTT, hx, 31 - sc);
            }
            let arm = &mut (*G_LARM.get())[n_larm as usize];
            arm.site = a64_label(b);
            a64_cbnz(b, 1, JTT, 0);
            a64_add_reg(b, 1, addr_reg, LLH_HREG[ls as usize], hx, sc);
            if o.disp != 0 {
                emit_add_disp(b, addr_reg, addr_reg, o.disp);
            }
            arm.back = a64_label(b);
            arm.reg = addr_reg;
            arm.idx = G_CUR_INSN_IDX.load(Relaxed);
            arm.base = (*G_LLH_GREG.get())[ls as usize] as u8;
            arm.other = other as u8;
            arm.scale = sc as u8;
            arm.disp = o.disp as i32;
            arm.acc_size = 0;
            G_N_LARM.store(n_larm + 1, Relaxed);
            lowhoisted(addr_reg);
            return 1;
        }
        if ls >= 0 && loose == 0 {
            let mut from = LLH_HREG[ls as usize];
            if has_index {
                if addr_reg != JTA || ea_cache_reusable(b, op) == 0 {
                    a64_add_reg(b, 1, addr_reg, from, pin_hreg(pin_slot(llh_other(op, ls))), sc);
                    if addr_reg == JTA {
                        ea_cache_set(b, op);
                    }
                }
                from = addr_reg;
            }
            emit_add_disp(b, addr_reg, from, o.disp);
            lowhoisted(addr_reg);
            return 1;
        }
        let ptr_rsp = rsp_is_ptr() != 0;
        let mut initial = (o.disp as u64).wrapping_add(fold);
        if ptr_rsp && base == RSP && pin_slot(RSP) >= 0 {
            initial = o.disp as u64;
        }
        if jgb_usable() != 0
            && fold == crate::mem::GUEST_BASE.load(Relaxed)
            && seg == SEG_NONE
            && !(ptr_rsp && (base == RSP || index == RSP))
            && (-4095..=4095).contains(&o.disp)
            && (base == REG_NONE || pin_slot(base) >= 0)
            && (!has_index || pin_slot(index) >= 0)
        {
            let mut have = false;
            if base != REG_NONE {
                a64_add_reg(b, 1, addr_reg, JGB, pin_hreg(pin_slot(base)), 0);
                have = true;
            }
            if has_index {
                a64_add_reg(
                    b,
                    1,
                    addr_reg,
                    if have { addr_reg } else { JGB },
                    pin_hreg(pin_slot(index)),
                    sc,
                );
                have = true;
            }
            if !have {
                a64_mov_reg(b, 1, addr_reg, JGB);
            }
            if o.disp != 0 {
                emit_add_disp(b, addr_reg, addr_reg, o.disp);
            }
            return 1;
        }
        // Under g_lowptr rsp's register is a host pointer, which with a small displacement stays one, on the same
        // stack, and the guard takes it as such; with an index or a segment base added it could be anything (code
        // reaches p as rsp + (p - rsp)), so the base is rsp's value then.
        let base_val = G_LOWPTR.load(Relaxed) != 0 && base == RSP && (has_index || seg != SEG_NONE);
        let mut index_done = false;
        let sinitial = initial as i64;
        if base != REG_NONE && pin_slot(base) >= 0 && !base_val && (-4095..=4095).contains(&sinitial) {
            let hb = pin_hreg(pin_slot(base));
            let xs = if has_index { pin_slot(index) } else { -1 };
            if sinitial == 0 && xs >= 0 && !(ptr_rsp && index == RSP) {
                a64_add_reg(b, 1, addr_reg, hb, pin_hreg(xs), sc);
                index_done = true;
            } else if sinitial == 0 {
                a64_mov_reg(b, 1, addr_reg, hb);
            } else {
                emit_add_disp(b, addr_reg, hb, sinitial);
            }
        } else {
            a64_mov_imm64(b, addr_reg, initial);
            if base != REG_NONE {
                let s = if base_val { -1 } else { pin_slot(base) };
                if s >= 0 {
                    a64_add_reg(b, 1, addr_reg, addr_reg, pin_hreg(s), 0);
                } else {
                    emit_gpr_rd(b, 1, JT0, base);
                    a64_add_reg(b, 1, addr_reg, addr_reg, JT0, 0);
                }
            }
        }
        if has_index && !index_done {
            let s = pin_slot(index);
            if s >= 0 && !(ptr_rsp && index == RSP) {
                a64_add_reg(b, 1, addr_reg, addr_reg, pin_hreg(s), sc);
            } else {
                emit_gpr_rd(b, 1, JT0, index);
                a64_add_reg(b, 1, addr_reg, addr_reg, JT0, sc);
            }
        }
        if seg == SEG_FS {
            a64_ldr(b, 8, JT0, 20, fs_off);
            a64_add_reg(b, 1, addr_reg, addr_reg, JT0, 0);
        } else if seg == SEG_GS {
            a64_ldr(b, 8, JT0, 20, gs_off);
            a64_add_reg(b, 1, addr_reg, addr_reg, JT0, 0);
            let teb = o.disp == 0x58 && base == REG_NONE && !has_index && x.addrsize == 8 && fold == 0;
            if teb && low_base != 0 {
                a64_lsr_imm(b, 1, JTU, JT0, 32);
                let low_gs = a64_label(b);
                a64_cbz(b, 1, JTU, 0);
                a64_add_imm(b, 1, JT0, JT0, 0x30);
                emit_commpage_guard(b, insn, JT0, core::ptr::null_mut(), core::ptr::null_mut());
                emit_add_const(b, JT0, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
                a64_ldr(b, 8, JTT, JT0, 0);
                let no_self = a64_label(b);
                a64_cbz(b, 1, JTT, 0);
                a64_add_imm(b, 1, addr_reg, JTT, 0x58);
                a64_patch_cbz(low_gs, a64_label(b));
                a64_patch_cbz(no_self, a64_label(b));
            } else if teb {
                a64_lsr_imm(b, 1, JTU, JT0, 32);
                a64_cbz(b, 1, JTU, 5);
                a64_sub_imm(b, 1, JTT, addr_reg, 0x28);
                a64_ldr(b, 8, JTT, JTT, 0);
                a64_cbz(b, 1, JTT, 2);
                a64_add_imm(b, 1, addr_reg, JTT, 0x58);
            }
        }
    }
    1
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
pub(super) const LLH_HREG: [i32; 3] = [JMEMBASE, JMEMBASE2, JMEMBASE3];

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

/// The granule tables (under the JIT lock).
fn gran() -> &'static mut [GGranT; 65536] {
    // SAFETY: only touched under the JIT lock.
    unsafe { &mut *G_GRAN.get() }
}

/// The coarse granule table (under the JIT lock).
fn gran4() -> &'static mut [GGran4T; 16384] {
    // SAFETY: only touched under the JIT lock.
    unsafe { &mut *G_GRAN4.get() }
}

/// The per-granule block lists (under the JIT lock).
fn gblk() -> &'static mut [GGblkT; 65536] {
    // SAFETY: only touched under the JIT lock.
    unsafe { &mut *G_GBLK.get() }
}

/// Reads `n` bytes at host address `from` through the kernel, so an unmapped one is an error rather than a fault.
fn vm_read(from: u64, to: *mut u8, n: u64) -> bool {
    let mut got: mach2::vm_types::mach_vm_size_t = 0;
    // SAFETY: mach_vm_read_overwrite(3) into a live buffer of `n` bytes.
    let kr =
        unsafe { mach2::vm::mach_vm_read_overwrite(mach2::traps::mach_task_self(), from, n, to as u64, &raw mut got) };
    kr == mach2::kern_return::KERN_SUCCESS && got == n
}

/// C `XLIVE_NO_DEPS` (src/jit.c:3143): a memo entry whose dependencies could not be recorded.
pub(super) const XLIVE_NO_DEPS: u8 = 0xff;

/// Runs `f` with this thread's decode recovery point set, so a fault reading guest code inside it answers None
/// instead of killing the process (C: sigsetjmp on ocerz_jit_decode_recover).
///
/// # Safety
///
/// Nothing `f` holds across a possible fault may need dropping.
pub(super) unsafe fn decode_guarded<R>(f: impl FnOnce() -> R) -> Option<R> {
    let mut fb = crate::recover::RecoverBuf::default();
    let fbp = &raw mut fb;
    let prev = JIT_DECODE_RECOVER.get();
    let mut out: Option<R> = None;
    let o = &raw mut out;
    // SAFETY: `fb` and `out` outlive the call; a fault inside `f` resumes at the recovery point.
    unsafe {
        crate::recover::with_recovery(fbp, || {
            JIT_DECODE_RECOVER.set(fbp);
            o.write(Some(f()));
            0
        });
    }
    JIT_DECODE_RECOVER.set(prev);
    out
}

/// Whether OCERZ_XLIVELOG asks for the flag-liveness predictions to be reported.
fn xlive_log() -> bool {
    let mut v = G_XLIVE_LOG.load(Relaxed);
    if v < 0 {
        v = i32::from(getenv(c"OCERZ_XLIVELOG").is_some());
        G_XLIVE_LOG.store(v, Relaxed);
    }
    v != 0
}

/// Runs `f` on the instructions from `rip` in the thread's mode, up to the block limit, until it answers false or
/// one does not decode; a fault reading guest code ends the walk.
fn decode_walk(rip: u64, mut f: impl FnMut(&X86Insn) -> bool) {
    let mode32 = G_XLAT_MODE32.load(Relaxed);
    // SAFETY: nothing held across a possible fault needs dropping.
    unsafe {
        decode_guarded(|| {
            let mut insn: X86Insn = core::mem::zeroed();
            let mut pc = rip;
            for _ in 0..JIT_MAX_BLOCK_INSNS {
                if jit_decode(pc, &raw mut insn, mode32) != crate::types::OK || !f(&insn) {
                    break;
                }
                pc += u64::from(insn.len);
            }
        });
    }
}

/// The guest register pinned in slot `i` of the block being translated.
///
/// # Safety
///
/// `i` below G_N_PINNED; under the JIT lock.
unsafe fn pin_hold(i: i32) -> u32 {
    // SAFETY: per the contract.
    u32::from(unsafe { *G_PIN_HOLD.load(Relaxed).add(i as usize) })
}

/// `uxtb` or `uxth` of `rn` into `rd`, by operand size 1 or 2.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_zext_narrow(b: *mut A64Buf, size: i32, rd: i32, rn: i32) {
    // SAFETY: per the contract.
    unsafe {
        if size == 1 {
            a64_uxtb(b, rd, rn);
        } else {
            a64_uxth(b, rd, rn);
        }
    }
}

/// The host flags of a byte or word cmp left in NZCV for its consumer, with a record when they are needed later.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_narrow_cmp_nzcv(b: *mut A64Buf, size: i32, need: u64) {
    // SAFETY: per the contract.
    unsafe {
        a64_subs_reg(b, 0, A64_ZR as i32, JT0, JT1, 0);
        if need != 0 {
            emit_defer_flags(b, crate::flags::cc_pack(crate::flags::CC_SUB, size, 0), JT0, JT1);
        }
    }
    G_NZCV_KIND.store(crate::flags::CC_SUB, Relaxed);
    G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
}

/// The record of a byte or word cmp (of JT0 and JT1) or test (their and).
///
/// # Safety
///
/// As [`emit_narrow_cmp_nzcv`].
unsafe fn emit_narrow_record(b: *mut A64Buf, size: i32, is_sub: bool) {
    // SAFETY: per the contract.
    unsafe {
        if is_sub {
            emit_defer_flags(b, crate::flags::cc_pack(crate::flags::CC_SUB, size, 0), JT0, JT1);
        } else {
            a64_and_reg(b, 1, JT2, JT0, JT1, 0);
            emit_defer_flags(b, crate::flags::cc_pack(crate::flags::CC_LOGIC, size, 0), JT2, JT2);
        }
    }
}

/// The CF, OF and AF of JT0 op JT1 = JT2 that `need` asks for, from NZCV and the values, into JTF (`cf_cond` is
/// the host condition that means x86 CF).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_cf_of_af(b: *mut A64Buf, need: u64, cf_cond: u32) {
    // SAFETY: per the contract.
    unsafe {
        if need & crate::cpu::CF != 0 {
            a64_cset(b, JTT, cf_cond as i32);
            a64_lsl_imm(b, 0, JTT, JTT, 0);
            a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
        }
        if need & crate::cpu::OF != 0 {
            a64_cset(b, JTT, A64_VS as i32);
            a64_lsl_imm(b, 0, JTT, JTT, 11);
            a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
        }
        if need & crate::cpu::AF != 0 {
            a64_eor_reg(b, 1, JTT, JT0, JT1, 0);
            a64_eor_reg(b, 1, JTT, JTT, JT2, 0);
            a64_ubfx(b, 1, JTT, JTT, 4, 1);
            a64_lsl_imm(b, 0, JTT, JTT, 4);
            a64_orr_reg(b, 1, JTF, JTF, JTT, 0);
        }
    }
}

/// A guarded, ordered load of the memory operand `op` into `rd`, plain where that is allowed; false when its
/// address cannot be formed.
///
/// # Safety
///
/// As [`emit_cmp_test_narrow`].
unsafe fn emit_narrow_load(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    rd: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> bool {
    // SAFETY: per the contract.
    unsafe {
        if emit_mem_load_plain(b, insn, op, size, rd) != 0 {
            return true;
        }
        if emit_mem_ea(b, insn, op, JTA) == 0 {
            return false;
        }
        let skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
        emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
        emit_guest_load_ordered(b, size, rd, JTA, JTU);
        patch_guard_skip(skip, a64_label(b));
    }
    true
}

/// The CF an inc or dec leaves alone, into `rd` for its flag record (0 when nothing reads it).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_incdec_kept_cf(b: *mut A64Buf, rd: i32) {
    // SAFETY: per the contract.
    unsafe {
        if incdec_cf_live() != 0 {
            emit_cc_predicate(b, crate::decode::CC_B);
            a64_cset(b, rd, A64_NE as i32);
        } else {
            a64_mov_imm64(b, rd, 0);
        }
    }
}

/// The CC kind of the record an shl, shr or sar leaves.
pub(super) fn shift_cc_kind(op: u32) -> u32 {
    if op == crate::decode::OP_SHL {
        crate::flags::CC_SHL
    } else if op == crate::decode::OP_SHR {
        crate::flags::CC_SHR
    } else {
        crate::flags::CC_SAR
    }
}

/// `rd = rn + disp` for a displacement an add or sub immediate holds, moving when it is zero and the registers
/// differ.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_add_disp(b: *mut A64Buf, rd: i32, rn: i32, disp: i64) {
    // SAFETY: per the contract.
    unsafe {
        if disp > 0 {
            a64_add_imm(b, 1, rd, rn, disp as u32);
        } else if disp < 0 {
            a64_sub_imm(b, 1, rd, rn, disp.wrapping_neg() as u32);
        } else if rd != rn {
            a64_mov_reg(b, 1, rd, rn);
        }
    }
}
