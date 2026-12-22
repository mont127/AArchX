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

use crate::a64emit::*;
use crate::decode::X86Insn;
use crate::decode::X86Operand;
use crate::tcache::TcRecHead;

/// Port of C `veneer_make` (src/jit.c:22063): an absolute jump to `dst` in the pool nearest `site`, or null when none
/// is in reach.
///
/// # Safety
///
/// `jit` valid, `site` in its arena; under the JIT lock.
pub(super) unsafe fn veneer_make(jit: *mut Jit, site: *const u32, dst: *const c_void, batching: i32) -> *mut u32 {
    // SAFETY: per the contract.
    unsafe {
        let mut best = None;
        let mut best_d = VENEER_REACH;
        for i in 0..(*jit).veneer_n as usize {
            if ((*jit).veneer_used[i] as usize + 1) * VENEER_BYTES > VENEER_POOL_BYTES {
                continue;
            }
            let d = ((*jit).veneer_pool[i] as isize - site as isize).abs();
            if d < best_d {
                best_d = d;
                best = Some(i);
            }
        }
        let Some(best) = best else { return core::ptr::null_mut() };
        let v = (*jit).veneer_pool[best]
            .cast::<u8>()
            .add((*jit).veneer_used[best] as usize * VENEER_BYTES);
        let v = v.cast::<u32>();
        if batching == 0 {
            jit_wx(0);
        }
        // ldr x15, .+8; br x15; the target
        *v = 0x5800_0040 | JTA as u32;
        *v.add(1) = 0xd61f_0000 | ((JTA as u32) << 5);
        v.add(2).cast::<u64>().write_unaligned(dst as u64);
        if batching == 0 {
            jit_wx(1);
        }
        crate::a64emit::icache_invalidate(v, VENEER_BYTES);
        (*jit).veneer_used[best] += 1;
        v
    }
}

/// Port of C `seam_on` (src/jit.c:22098).
///
/// A branch chained to the word after it is a nop (`seam_nop`): the bodies of a function's blocks follow each other in
/// a window, and the one a call returns to, or a jump goes to, is very often the next.  The return then lands on a word
/// that does nothing instead of one that branches, which is what the first tier's placed continuation has over a split
/// block and was 4% of fib.  The word stays the edge's: retiring the body after it puts the fallback branch back, as
/// for any chain (`branch_word_target` reads a nop as a branch to the next word).  OCERZ_NO_SEAM=1 keeps the branch and
/// the run-off word.
pub(super) fn seam_on() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_NO_SEAM").is_none()))
}

/// Port of C `chain_activate` (src/jit.c:22104): the branch at `patch_b` pointed at `dst`, through a veneer when it
/// is out of reach.
///
/// # Safety
///
/// `patch_b` null or a branch word of the arena, `dst` null or a code address; under the JIT lock.
pub(super) unsafe fn chain_activate(patch_b: *mut u32, mut dst: *mut c_void) {
    if patch_b.is_null() || dst.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        chaincheck(c"chain_activate".as_ptr(), dst);
        let jit = G_XLAT_JIT.load(Relaxed);
        if !jit.is_null() && (*jit).stop_requested != 0 {
            return;
        }
        if G_FLUSH_REQ.load(core::sync::atomic::Ordering::SeqCst) != 0 {
            return;
        }
        let batching = G_CHAIN_BATCHING.load(Relaxed) != 0;
        let perfstat = crate::jit::PERFSTAT.load(Relaxed) > 0;
        let next = patch_b.add(1);
        let now = *patch_b;
        if now == A64_NOP || (dst.cast::<u32>() == next && now & 0xfc00_0000 == 0x1400_0000 && seam_on() != 0) {
            // a nop is a branch to the next word: to anywhere else it is a branch again, patched below
            let nw = if dst.cast::<u32>() == next && seam_on() != 0 {
                A64_NOP
            } else {
                0x1400_0000
            };
            if batching {
                *patch_b = nw;
            } else {
                jit_wx(0);
                *patch_b = nw;
                jit_wx(1);
            }
            if nw == A64_NOP {
                if batching {
                    chain_note_patched(patch_b);
                } else {
                    crate::a64emit::icache_invalidate(patch_b, 4);
                }
                if perfstat {
                    PS_CHAIN_OK.fetch_add(1, Relaxed);
                }
                return;
            }
        }
        let mut ok;
        let mut veneered = false;
        // OCERZ_FORCE_VENEER=1 chains everything through a veneer, as only far targets are: for tests.
        let force_v = cached!(bool, getenv(c"OCERZ_FORCE_VENEER").is_some());
        if force_v && !jit.is_null() {
            let v = veneer_make(jit, patch_b, dst, i32::from(batching));
            if !v.is_null() {
                dst = v.cast();
            }
        }
        if batching {
            ok = a64_try_patch_b(patch_b, dst.cast()) != 0;
            if !ok && !jit.is_null() {
                let v = veneer_make(jit, patch_b, dst, 1);
                if !v.is_null() {
                    ok = a64_try_patch_b(patch_b, v) != 0;
                    veneered = ok;
                }
            }
            chain_note_patched(patch_b);
        } else {
            jit_wx(0);
            ok = a64_try_patch_b(patch_b, dst.cast()) != 0;
            jit_wx(1);
            if !ok && !jit.is_null() {
                let v = veneer_make(jit, patch_b, dst, 0);
                if !v.is_null() {
                    jit_wx(0);
                    ok = a64_try_patch_b(patch_b, v) != 0;
                    jit_wx(1);
                    veneered = ok;
                }
            }
            crate::a64emit::icache_invalidate(patch_b, 4);
        }
        if perfstat {
            let counter = if veneered {
                &PS_CHAIN_VENEER
            } else if ok {
                &PS_CHAIN_OK
            } else {
                &PS_CHAIN_FAR
            };
            counter.fetch_add(1, Relaxed);
        }
    }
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
pub(super) const PEND_BITS: u32 = 15;

/// C `PEND_SIZE` (src/jit.c:22191).
pub(super) const PEND_SIZE: usize = 1 << PEND_BITS;

/// C `PEND_MASK` (src/jit.c:22192).
pub(super) const PEND_MASK: usize = PEND_SIZE - 1;

/// C `static PendingChain *[32768] g_pending` (src/jit.c:22193).
pub(super) static G_PENDING: crate::util::RacyCell<[*mut PendingChain; 32768]> =
    // SAFETY: all-zero bytes are a valid `[*mut PendingChain; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `POOL_REFILL` (src/jit.c:22202).
pub(super) const POOL_REFILL: usize = 256;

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
/// A warm launch adds and drains pending entries by the tens of thousands (tclsh: 33k), and gives most of its blocks a
/// first array of predecessors, so both come from free lists the JIT lock guards, refilled 256 at a time, rather than
/// from malloc and free: an entry goes back to its list when it is drained or dropped, an array of four when it grows
/// or its block goes.
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn pend_new() -> *mut PendingChain {
    // SAFETY: per the contract.
    unsafe {
        let mut head = G_PEND_FREE.load(Relaxed);
        if head.is_null() {
            head = pool_refill::<PendingChain>(|e| &raw mut (*e).next);
            if head.is_null() {
                return head;
            }
        }
        G_PEND_FREE.store((*head).next, Relaxed);
        head
    }
}

/// Port of C `pend_del` (src/jit.c:22223).
///
/// # Safety
///
/// `e` from [`pend_new`]; under the JIT lock.
pub(super) unsafe fn pend_del(e: *mut PendingChain) {
    // SAFETY: per the contract.
    unsafe { (*e).next = G_PEND_FREE.load(Relaxed) };
    G_PEND_FREE.store(e, Relaxed);
}

/// Port of C `pq_new` (src/jit.c:22229): an array of four predecessors from its free list.
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn pq_new() -> *mut c_void {
    // SAFETY: per the contract.
    unsafe {
        let mut head = G_PQ_FREE.load(Relaxed);
        if head.is_null() {
            head = pool_refill::<PredQuad>(|q| (&raw mut (*q).next).cast());
            if head.is_null() {
                return core::ptr::null_mut();
            }
        }
        G_PQ_FREE.store((*head).next, Relaxed);
        head.cast()
    }
}

/// Port of C `preds_free` (src/jit.c:22246): a block's predecessor array back to its list or to free, by its capacity.
///
/// # Safety
///
/// `b` a live block; under the JIT lock.
pub(super) unsafe fn preds_free(b: *mut JitBlock) {
    // SAFETY: per the contract.
    unsafe {
        if (*b).cap_preds == 4 {
            let q = (*b).preds.cast::<PredQuad>();
            (*q).next = G_PQ_FREE.load(Relaxed);
            G_PQ_FREE.store(q, Relaxed);
        } else {
            libc::free((*b).preds.cast());
        }
    }
}

/// Port of C `pred_add` (src/jit.c:22257): notes that edge `e` of `src` is chained to `target`.
///
/// # Safety
///
/// Both blocks null or live; under the JIT lock.
pub(super) unsafe fn pred_add(target: *mut JitBlock, src: *mut JitBlock, e: i32) {
    const _: () = assert!(
        size_of::<PredQuad>() == 4 * size_of::<JitBlockPreds>(),
        "a quad holds four predecessors"
    );
    if target.is_null() || src.is_null() || core::ptr::eq(target, src) {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let n = (*target).n_preds as usize;
        if n != 0 {
            let last = &*(*target).preds.add(n - 1);
            if last.pb == src && i32::from(last.e) == e {
                return;
            }
        }
        if (*target).n_preds == (*target).cap_preds {
            let cap = if (*target).cap_preds != 0 {
                (*target).cap_preds * 2
            } else {
                4
            };
            let np = if cap == 4 {
                pq_new()
            } else {
                libc::malloc(cap as usize * size_of::<JitBlockPreds>())
            };
            let np = np.cast::<JitBlockPreds>();
            if np.is_null() {
                return;
            }
            if n != 0 {
                core::ptr::copy_nonoverlapping((*target).preds, np, n);
            }
            if (*target).cap_preds != 0 {
                preds_free(target);
            }
            (*target).preds = np;
            (*target).cap_preds = cap;
        }
        let slot = (*target).preds.add(n);
        (*slot).pb = src;
        (*slot).e = e as u8;
        (*target).n_preds += 1;
    }
}

/// Port of C `pending_add` (src/jit.c:22279): a branch to chain when the block for `target_key` is translated.
///
/// # Safety
///
/// Under the JIT lock.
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
    // SAFETY: per the contract.
    unsafe {
        let e = pend_new();
        if e.is_null() {
            return;
        }
        e.write(PendingChain {
            target_key,
            patch_b,
            cond_site,
            ras_slot: core::ptr::null_mut(),
            src_sig,
            src,
            edge: edge as u8,
            kind,
            pin_class,
            next: core::ptr::null_mut(),
        });
        pending_push(e);
    }
}

/// C `RAS_SLOT_CAP` (src/jit.c:22300).
pub(super) const RAS_SLOT_CAP: usize = 1 << 18;

/// C `static void ** g_ras_slots` (src/jit.c:22301).
pub(super) static G_RAS_SLOTS: core::sync::atomic::AtomicPtr<*mut c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static unsigned int g_ras_slot_n` (src/jit.c:22302).
pub(super) static G_RAS_SLOT_N: AtomicU32 = AtomicU32::new(0);

/// Port of C `ras_slot_alloc` (src/jit.c:22304): a word of the return-address slots, or null when they are all used.
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn ras_slot_alloc() -> *mut *mut c_void {
    let mut slots = G_RAS_SLOTS.load(Relaxed);
    if slots.is_null() {
        // SAFETY: a fresh anonymous mapping.
        let p = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                RAS_SLOT_CAP * size_of::<*mut c_void>(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_ANON | libc::MAP_PRIVATE,
                -1,
                0,
            )
        };
        if p == libc::MAP_FAILED {
            return core::ptr::null_mut();
        }
        slots = p.cast();
        G_RAS_SLOTS.store(slots, Relaxed);
    }
    let n = G_RAS_SLOT_N.load(Relaxed);
    if n as usize >= RAS_SLOT_CAP {
        PS_RAS_NOSLOT.fetch_add(1, Relaxed);
        jit_table_full("return-address slots");
        return core::ptr::null_mut();
    }
    G_RAS_SLOT_N.store(n + 1, Relaxed);
    // SAFETY: inside the mapping.
    unsafe {
        let s = slots.add(n as usize);
        *s = core::ptr::null_mut();
        s
    }
}

/// Port of C `pending_add_ras` (src/jit.c:22323): a return-address slot to fill when the block for `target_key` is
/// translated.
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn pending_add_ras(target_key: u64, ras_slot: *mut *mut c_void) {
    // SAFETY: per the contract.
    unsafe {
        let e = pend_new();
        if e.is_null() {
            return;
        }
        e.write(PendingChain {
            target_key,
            patch_b: core::ptr::null_mut(),
            cond_site: core::ptr::null_mut(),
            ras_slot,
            src_sig: 0,
            src: core::ptr::null_mut(),
            edge: 0,
            kind: EDGE_XBLOCK,
            pin_class: 0,
            next: core::ptr::null_mut(),
        });
        pending_push(e);
    }
}

/// Port of C `body_entry_for` (src/jit.c:22341): the entry a chained edge takes into `t`: past the reloads when both
/// blocks hoisted the same.
///
/// # Safety
///
/// `t` a live block.
pub(super) unsafe fn body_entry_for(t: *const JitBlock, src_sig: u64) -> *mut c_void {
    let dis = cached!(bool, getenv(c"OCERZ_NO_HOIST_HANDOFF").is_some());
    // SAFETY: per the contract.
    let t = unsafe { &*t };
    if !dis && src_sig != 0 && t.hoist_sig == src_sig && !t.body_noreload.is_null() && (src_sig >> 24) & 0xff == 0 {
        return t.body_noreload.cast();
    }
    t.body_code.cast()
}

/// Port of C `pending_drain` (src/jit.c:22348): chains what was waiting for `key` to `target`.
///
/// # Safety
///
/// `target` the live block for `key`; under the JIT lock.
pub(super) unsafe fn pending_drain(key: u64, target: *mut JitBlock) {
    let h = hash_key(key) as usize & PEND_MASK;
    // SAFETY: per the contract.
    unsafe {
        let mut pp: *mut *mut PendingChain = &raw mut (&mut *G_PENDING.get())[h];
        while !(*pp).is_null() {
            let e = *pp;
            if (*e).target_key != key {
                pp = &raw mut (*e).next;
                continue;
            }
            if !(*e).ras_slot.is_null() {
                let entry = ras_entry_for(target);
                chaincheck(c"ras_slot".as_ptr(), entry);
                core::sync::atomic::AtomicPtr::from_ptr((*e).ras_slot)
                    .store(entry, core::sync::atomic::Ordering::Release);
            } else if (*e).kind == EDGE_BODY {
                let compatible = if (*e).pin_class != 0 {
                    (*target).pin_class == (*e).pin_class
                } else {
                    (*target).pin_class == 0 && (*target).n_pinned == 0
                };
                if compatible && !(*target).body_code.is_null() {
                    let dst = body_entry_for(target, (*e).src_sig);
                    chain_activate((*e).patch_b, dst);
                    chain_cond_short((*e).cond_site, dst);
                    pred_add(target, (*e).src, i32::from((*e).edge));
                }
            } else {
                let code = (*target).code.map_or(core::ptr::null_mut(), |f| f as *mut c_void);
                chain_activate((*e).patch_b, code);
                pred_add(target, (*e).src, i32::from((*e).edge));
            }
            *pp = (*e).next;
            pend_del(e);
        }
    }
}

/// Port of C `emit_body_chain_tail` (src/jit.c:22381): a static edge to another block's body, chained by patching the
/// branch it returns; until then it leaves through the epilogue with the target in RIP.
///
/// # Safety
///
/// `b` a valid emission buffer in the block being translated, `epilogue_sites` the block's; under the JIT lock.
pub(super) unsafe fn emit_body_chain_tail(
    b: *mut A64Buf,
    target_rip: u64,
    poll: i32,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> *mut u32 {
    let poll = poll != 0;
    let patch_stop = poll && G_STOP_PATCH.load(Relaxed).is_null();
    let extra_stop = poll && !patch_stop && G_N_STOP_EXTRA.load(Relaxed) < 6;
    // SAFETY: per the contract.
    unsafe {
        let mut intr = core::ptr::null_mut();
        if xmm_global_enabled() == 0 {
            emit_xmm_pin_spill_all(b);
        }
        if poll && !patch_stop && !extra_stop {
            a64_ldr(b, 4, JT1, 20, INT_OFF);
            intr = a64_label(b);
            a64_cbnz(b, 0, JT1, 0);
        }
        let patch_b = a64_label(b);
        a64_b(b, 0);
        let gap = G_TAIL_GAP.swap(0, Relaxed);
        for _ in 1..gap {
            a64_emit32(b, 0xd420_0000);
        }
        let n_cold = G_N_COLD_EXIT.load(Relaxed);
        if G_SPLIT_HOT.load(Relaxed) != 0 && G_PIN_CLASS.load(Relaxed) == 3 && n_cold < COLD_EXIT_MAX {
            let c = &mut (&mut *G_COLD_EXIT.get())[n_cold as usize];
            *c = core::mem::zeroed();
            G_N_COLD_EXIT.store(n_cold + 1, Relaxed);
            c.site = patch_b;
            c.intr = intr;
            c.rip = target_rip;
            c.tag_blk = G_TAG_BLK.load(Relaxed).cast();
            c.tag_idx = G_TAG_IDX.load(Relaxed);
            c.stop = if patch_stop {
                1
            } else if extra_stop {
                2
            } else {
                0
            };
            if patch_stop {
                G_STOP_PATCH.store(patch_b, Relaxed);
            } else if extra_stop {
                c.extra = G_N_STOP_EXTRA.load(Relaxed);
                stop_extra_add(patch_b, core::ptr::null_mut());
            }
            return patch_b;
        }
        let fallback = a64_label(b);
        a64_patch_b(patch_b, fallback);
        if !intr.is_null() {
            a64_patch_cbz(intr, fallback);
        }
        if patch_stop {
            G_STOP_PATCH.store(patch_b, Relaxed);
            G_STOP_TARGET.store(fallback, Relaxed);
        } else if extra_stop {
            stop_extra_add(patch_b, fallback);
        }

        if G_PIN_CLASS.load(Relaxed) == 2 {
            a64_add_imm(b, 1, 31, 29, 0);
        }

        emit_side_tag(b, 20);
        a64_mov_imm64(b, JT0, target_rip);
        a64_str(b, 8, JT0, 20, RIP_OFF);
        let status = if G_TAG_BLK.load(Relaxed).is_null() {
            crate::interp::STEP_OK
        } else {
            crate::interp::STEP_PROFILE
        };
        a64_mov_imm64(b, 0, u64::from(status));
        *epilogue_sites.add(*n_epi as usize) = a64_label(b);
        a64_b(b, 0);
        *n_epi += 1;
        patch_b
    }
}

/// Port of C `emit_chain_tail` (src/jit.c:22435): a static edge to another block's entry, out of this one's frame.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_chain_tail(b: *mut A64Buf, poll: i32) -> *mut u32 {
    let poll = poll != 0;
    // SAFETY: per the contract.
    unsafe {
        let mut intr = core::ptr::null_mut();
        if poll {
            a64_ldr(b, 4, JT1, 20, INT_OFF);
        }
        emit_xmm_pin_spill_all(b);
        emit_spill_pinned(b);
        a64_mov_reg(b, 1, 0, 19);
        a64_mov_reg(b, 1, 1, 20);
        emit_frame_sp_reset(b);
        emit_pin_epilogue_restore(b);
        a64_ldp_post(b, 19, 20, 31, 16);
        a64_ldp_post(b, 29, 30, 31, 16);
        if poll {
            intr = a64_label(b);
            a64_cbnz(b, 0, JT1, 0);
        }
        let patch_b = a64_label(b);
        a64_b(b, 0);
        let fallback = a64_label(b);
        a64_patch_b(patch_b, fallback);
        if poll {
            a64_patch_cbz(intr, fallback);
        }
        emit_side_tag(b, 1);
        a64_mov_imm64(b, 0, u64::from(crate::interp::STEP_OK));
        a64_ret(b);
        patch_b
    }
}

/// Port of C `emit_static_chain_tail` (src/jit.c:22465).
///
/// # Safety
///
/// As [`emit_body_chain_tail`].
pub(super) unsafe fn emit_static_chain_tail(
    b: *mut A64Buf,
    target_rip: u64,
    poll: i32,
    body_edge: i32,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> *mut u32 {
    // SAFETY: per the contract.
    unsafe {
        if body_edge != 0 {
            return emit_body_chain_tail(b, target_rip, poll, epilogue_sites, n_epi);
        }
        emit_set_rip(b, target_rip);
        emit_chain_tail(b, poll)
    }
}

/// Port of C `insn_may_write_gpr` (src/jit.c:22477): whether an instruction may write guest register `reg`.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn insn_may_write_gpr(in_: *const X86Insn, reg: u32) -> i32 {
    use crate::cpu::{RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    let reg = reg & 15;
    let operands = &x.ops[..usize::from(x.nops).min(x.ops.len())];
    let is = |o: &X86Operand| u32::from(o.kind) == OPK_REG && u32::from(o.reg & 15) == reg;
    let among = |regs: &[u32]| regs.contains(&reg);
    let implicit = match u32::from(x.op) {
        OP_CMP | OP_TEST | OP_BT | OP_JMP | OP_JCC | OP_JRCXZ | OP_NOP | OP_PREFETCH | OP_CLFLUSH | OP_UCOMISS
        | OP_UCOMISD | OP_COMISS | OP_COMISD | OP_PTEST => return 0,
        OP_PUSH | OP_POP | OP_CALL | OP_RET | OP_PUSHF | OP_POPF | OP_LEAVE => among(&[RSP, RBP]),
        OP_DIV | OP_IDIV | OP_MUL | OP_CBW | OP_CWD => among(&[RAX, RDX]),
        OP_IMUL => x.nops == 1 && among(&[RAX, RDX]),
        OP_CPUID => among(&[RAX, RBX, RCX, RDX]),
        OP_RDTSC | OP_RDTSCP | OP_XGETBV => among(&[RAX, RDX, RCX]),
        OP_MOVS | OP_STOS | OP_LODS | OP_SCAS | OP_CMPS => among(&[RSI, RDI, RCX, RAX]),
        OP_SYSCALL | OP_SYSENTER | OP_INT | OP_INT3 => return 1,
        OP_XCHG | OP_XADD => return i32::from(operands.iter().any(is)),
        OP_CMPXCHG | OP_CMPXCHGXB => among(&[RAX, RDX, RBX, RCX]),
        _ => false,
    };
    i32::from(implicit || operands.first().is_some_and(is))
}

/// C `LOWHOIST_N` (src/jit.c:22540).
pub(super) const LOWHOIST_N: usize = 4096;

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

/// Port of C `mark_has` (src/jit.c:22543): whether `key` is marked to translate without an assumption that failed it
/// (every key once the set is full).
///
/// # Safety
///
/// `m` valid.
pub(super) unsafe fn mark_has(m: *mut MarkSet, key: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if (*m).full != 0 {
            return 1;
        }
        for slot in mark_probe(m, key) {
            let v = slot.load(Relaxed);
            if v == key {
                return 1;
            }
            if v == 0 {
                return 0;
            }
        }
    }
    0
}

/// Port of C `mark_add` (src/jit.c:22554).
///
/// # Safety
///
/// `m` valid.
pub(super) unsafe fn mark_add(m: *mut MarkSet, key: u64) {
    // SAFETY: per the contract.
    unsafe {
        for slot in mark_probe(m, key) {
            let v = slot.load(Relaxed);
            if v == key || (v == 0 && slot.compare_exchange(0, key, Relaxed, Relaxed).is_ok()) {
                return;
            }
        }
        (*m).full = 1;
    }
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
    // SAFETY: the set is only accessed atomically.
    unsafe { mark_has(G_LOWHOIST_MARKS.get(), key) }
}

/// Port of C `lowhoist_mark` (src/jit.c:22567).
pub(super) fn lowhoist_mark(key: u64) {
    // SAFETY: the set is only accessed atomically.
    unsafe { mark_add(G_LOWHOIST_MARKS.get(), key) };
}

/// Port of C `llh_step` (src/jit.c:22569): add, sub, inc or dec of the 64-bit register r by a constant: how far it
/// steps.
///
/// # Safety
///
/// `in_` and `by` valid.
pub(super) unsafe fn llh_step(in_: *const X86Insn, r: u32, by: *mut i64) -> i32 {
    use crate::decode::{OP_ADD, OP_DEC, OP_INC, OP_SUB, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*in_;
        let d = &x.ops[0];
        if x.nops < 1 || u32::from(d.kind) != OPK_REG || u32::from(d.reg) != r || d.size != 8 || d.high8 != 0 {
            return 0;
        }
        match u32::from(x.op) {
            OP_INC => {
                *by = 1;
                i32::from(x.nops == 1)
            }
            OP_DEC => {
                *by = -1;
                i32::from(x.nops == 1)
            }
            op @ (OP_ADD | OP_SUB) => {
                if x.nops != 2 || u32::from(x.ops[1].kind) != OPK_IMM {
                    return 0;
                }
                let imm = x.ops[1].imm as i64;
                *by = if op == OP_ADD { imm } else { imm.wrapping_neg() };
                i32::from(*by > -(1 << 20) && *by < (1 << 20))
            }
            _ => 0,
        }
    }
}

/// Port of C `llh_roles` (src/jit.c:22590): the registers a memory operand the hoist may cover is based on (*rb) and
/// indexed by (*rx, or -1), swapped when the scale is 1 and only the index is left alone.  An operand reads a
/// register's value from before its own instruction, so one on a base that instruction writes still counts when the
/// instruction is a plain load: mov rax, \[rax+8\].
///
/// # Safety
///
/// `insns` holds `n` instructions, `m` an operand of the `i`th, `firstw` and `stepend` sixteen entries.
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
    use crate::cpu::{REG_NONE, RSP, SEG_NONE};
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x_in = &*insns.add(i as usize);
        let mem = &*m;
        let op = u32::from(x_in.op);
        let (base, index) = (u32::from(mem.base), u32::from(mem.index));
        if u32::from(mem.kind) != OPK_MEM
            || mem.riprel != 0
            || base > 15
            || (index > 15 && index != REG_NONE)
            || u32::from(x_in.seg) != SEG_NONE
            || x_in.addrsize != 8
            || mem.size > 64
            || mem.disp < -4095
            || mem.disp > 4095
            || matches!(op, OP_LEA | OP_NOP | OP_PREFETCH | OP_CLFLUSH)
        {
            return 0;
        }
        let firstw = |r: i32| *firstw.add(r as usize);
        let mut b = base as i32;
        let mut x = if index == REG_NONE { -1 } else { index as i32 };
        if x >= 0 && mem.scale & 3 == 0 && firstw(b) != n && firstw(x) == n {
            core::mem::swap(&mut b, &mut x);
        }
        let load = matches!(op, OP_MOV | OP_MOVZX | OP_MOVSX | OP_MOVSXD) && core::ptr::eq(mem, &x_in.ops[1]);
        let not_load = i32::from(!load);
        if b as u32 == RSP || pin_slot(b as u32) < 0 || i > firstw(b) - not_load {
            return 0;
        }
        if x >= 0 && (x as u32 == RSP || pin_slot(x as u32) < 0) {
            return 0;
        }
        *rb = b;
        *rx = x;
        // the index has only been stepped by constants so far
        *steady = i32::from(x >= 0 && i <= *stepend.add(x as usize) - not_load);
    }
    1
}

/// Port of C `select_low_hoist` (src/jit.c:22610): the block's hoist: its bases, index and covered operands; `G_LLH_N`
/// stays 0 when nothing pays.
///
/// # Safety
///
/// `insns` holds the block's `n` instructions; under the JIT lock.
pub(super) unsafe fn select_low_hoist(insns: *const X86Insn, n: i32, rip: u64) {
    use crate::decode::{OP_JCC, OP_JMP, OPK_IMM};
    G_LLH_N.store(0, Relaxed);
    G_LLH_LIVE.store(0, Relaxed);
    G_LLH_WIDE.store(0, Relaxed);
    G_LLH_INDEX.store(-1, Relaxed);
    if crate::mem::LOW_BASE.load(Relaxed) == 0
        || crate::mem::GUEST_BASE.load(Relaxed) != 0
        || G_XLAT_MODE32.load(Relaxed) != 0
        || G_PIN_CLASS.load(Relaxed) != 3
        || G_NO_CHAIN.load(Relaxed) != 0
        || low_guard_fast_ok() == 0
        || G_MEM_HOIST_GREG.load(Relaxed) >= 0
        || n < 2
        || n as u64 > JIT_MAX_BLOCK_INSNS
        || env_set!(c"OCERZ_NO_LOW_HOIST")
    {
        return;
    }
    // A routine answered in place keeps rdi and rsi in the hoist's registers meanwhile.
    if leaf_low_entry(rip) != 0 {
        return;
    }
    // A block that gave the hoist up translates without it: a learned variant, as the alignment marks make.
    let key = jit_key(rip, 0);
    if lowhoist_marked(key) != 0 {
        G_TC_LEARNED.store(1, Relaxed);
        return;
    }
    // SAFETY: the set is only accessed atomically.
    let mut wide = unsafe { mark_has(G_LLHWIDE_MARKS.get(), key) } != 0 || env_set!(c"OCERZ_LOW_HOIST_WIDE");
    // SAFETY: per the contract.
    unsafe {
        let t = &*insns.add(n as usize - 1);
        let top = u32::from(t.op);
        let loops = (top == OP_JCC || top == OP_JMP)
            && t.nops == 1
            && u32::from(t.ops[0].kind) == OPK_IMM
            && t.ops[0].imm == rip;
        // With x29 holding 12 GB (wlim_on) the wide form has nowhere to keep its index reach, so leaves indexed
        // operands to the guard.
        let mut no_ix = env_set!(c"OCERZ_NO_LOW_HOIST_INDEX") || (wide && wlim_on() != 0);
        let no_loose = env_set!(c"OCERZ_NO_LOW_HOIST_LOOSE");
        let cpu = G_XLAT_CPU.load(Relaxed);
        let low_limit = crate::mem::LOW_LIMIT >> 32;
        let greg = &mut *G_LLH_GREG.get();
        let llh_lo = &mut *G_LLH_LO.get();
        let llh_hi = &mut *G_LLH_HI.get();
        let llh_ix = &mut *G_LLH_IX.get();
        let pre = &mut *G_LLH_PRE.get();
        let quick_of = &mut *G_LLH_QUICK.get();
        let (spans, slot_of) = loop {
            // firstw: the first instruction to write a register; stepend: the first to write it other than by a
            // constant step
            let mut firstw = [n; 16];
            let mut stepend = [n; 16];
            for r in 0..16u32 {
                for i in (0..n).rev() {
                    let mut by = 0;
                    if insn_may_write_gpr(insns.add(i as usize), r) == 0 {
                        continue;
                    }
                    firstw[r as usize] = i;
                    if llh_step(insns.add(i as usize), r, &raw mut by) == 0 {
                        stepend[r as usize] = i;
                    }
                }
            }
            let (spans, bx, bs) = low_hoist_spans(insns, n, &firstw, &stepend, no_ix, no_loose);
            // What a base must carry to pay.  Settled before a loop, a base costs the loop nothing, so one operand
            // will do if the block has two, or if the base is one the short check takes.  Settled each time round,
            // that check is the price of one operand and the long one of two.  The wide form's costs twice that again.
            let total: i32 = spans.cnt.iter().sum();
            let quick: [bool; 16] = core::array::from_fn(|r| !cpu.is_null() && (&(*cpu).gpr)[r] >> 33 == 0);
            let mut slot_of = [-1i32; 16];
            let mut n_llh = 0;
            let mut index = -1;
            while n_llh < LLH_MAX {
                let mut best: Option<usize> = None;
                for r in 0..16 {
                    let settled = loops && firstw[r] == n;
                    let least = if wide {
                        if settled { 2 } else { 6 }
                    } else if settled {
                        if total >= 2 || quick[r] { 1 } else { 2 }
                    } else if quick[r] {
                        2
                    } else {
                        3
                    };
                    if slot_of[r] < 0 && spans.cnt[r] >= least && best.is_none_or(|b| spans.cnt[r] > spans.cnt[b]) {
                        best = Some(r);
                    }
                }
                let Some(best) = best else { break };
                slot_of[best] = n_llh as i32;
                greg[n_llh] = best as i32;
                llh_lo[n_llh] = spans.lo[best];
                llh_hi[n_llh] = if spans.hi[best] > 0 { spans.hi[best] } else { 1 };
                llh_ix[n_llh] = spans.ix[best];
                pre[n_llh] = u8::from(loops && firstw[best] == n);
                quick_of[n_llh] = u8::from(quick[best]);
                if spans.ix[best] & 1 != 0 {
                    index = bx;
                    G_LLH_SCALE.store(bs, Relaxed);
                }
                n_llh += 1;
            }
            G_LLH_N.store(n_llh as i32, Relaxed);
            G_LLH_INDEX.store(index, Relaxed);
            // The registers hold what the block is about to be entered with.  If the narrow form's checks would fail
            // on that, start in the wide one instead of translating twice to find out.
            let mut fits = true;
            if !wide && !cpu.is_null() {
                for k in 0..n_llh {
                    let v = (&(*cpu).gpr)[greg[k] as usize];
                    let reach = if llh_ix[k] != 0 { LLH_REACH } else { 0 };
                    let end = v.wrapping_add(llh_hi[k] as u64).wrapping_add(reach);
                    if (v.wrapping_add(llh_lo[k] as u64) as i64) < 0 || (v | end) >> 32 >= low_limit {
                        fits = false;
                    }
                    if llh_ix[k] & 1 != 0 && (&(*cpu).gpr)[index as usize] >> (31 - G_LLH_SCALE.load(Relaxed)) != 0 {
                        fits = false;
                    }
                }
            }
            if fits {
                break (spans, slot_of);
            }
            // again with the wide form's thresholds (and without indexes where x29 is taken)
            wide = true;
            if wlim_on() != 0 {
                no_ix = true;
            }
        };
        G_LLH_WIDE.store(i32::from(wide), Relaxed);
        let n_llh = G_LLH_N.load(Relaxed) as usize;
        if n_llh == 0 {
            return;
        }
        // The wide form's reach below the bases is one value for them all, so they are settled together.
        if wide && pre[..n_llh].contains(&0) {
            pre.fill(0);
        }
        G_LLH_INSNS.store(insns.cast_mut(), Relaxed);
        G_LLH_NINSN.store(n, Relaxed);
        let cov = &mut *G_LLH_COV.get();
        let loose = &mut *G_LLH_LOOSE.get();
        for i in 0..n as usize {
            cov[i] = 0;
            loose[i] = spans.lse[i];
            for k in 0..usize::from((*insns.add(i)).nops).min(3) {
                let role = spans.role[i][k];
                if role != 0 && slot_of[usize::from(role) - 1] >= 0 {
                    cov[i] |= ((slot_of[usize::from(role) - 1] + 1) << (2 * k)) as u8;
                }
            }
        }
        if wide {
            G_TC_LEARNED.store(1, Relaxed);
        }
        if env_set!(c"OCERZ_LOW_HOIST_LOG") {
            diag!(
                "ocerz: LOWHOIST take {} bases={n_llh} index={}{}{}\n",
                Hx(rip),
                G_LLH_INDEX.load(Relaxed),
                if loops { " loop" } else { "" },
                if wide { " wide" } else { "" }
            );
        }
    }
}

/// Port of C `emit_llh_base` (src/jit.c:22773): JMEMBASEn from its base, without touching the flags: the base with
/// `low_base` set, or in the wide form plus `low_base` when its span starts below 12 GB.
///
/// # Safety
///
/// `b` a valid emission buffer, `k < G_LLH_N`; under the JIT lock.
pub(super) unsafe fn emit_llh_base(b: *mut A64Buf, k: i32) {
    let k = k as usize;
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        let hb = pin_hreg(pin_slot((&*G_LLH_GREG.get())[k] as u32));
        let hr = LLH_HREG[k];
        if G_LLH_WIDE.load(Relaxed) == 0 {
            a64_try_orr_imm(b, 1, hr, hb, low_base);
            return;
        }
        let lo = (&*G_LLH_LO.get())[k];
        if lo < 0 {
            a64_mov_imm64(b, hr, lo.wrapping_neg() as u64);
            a64_sub_reg(b, 1, hr, hb, hr, 0);
            a64_lsr_imm(b, 1, hr, hr, 32);
        } else {
            a64_lsr_imm(b, 1, hr, hb, 32);
        }
        a64_sub_imm(b, 1, hr, hr, (crate::mem::LOW_LIMIT >> 32) as u32);
        a64_asr_imm(b, 1, hr, hr, 63);
        a64_try_and_imm(b, 1, hr, hr, low_base);
        a64_add_reg(b, 1, hr, hr, hb, 0);
    }
}

/// Port of C `emit_low_hoist_setup` (src/jit.c:22799).
///
/// The checks for the bases settled before the loop (pre) or each time round.  Per base B with span \[lo, hi), all
/// without touching the flags, which a block may be entered with live in NZCV: B + lo must not go below zero, and the
/// span's end, 2 GB further on when the index reaches there, must be below 12 GB.  (B | end) >> 32 below 3 says both,
/// and catches the end wrapping.  A base that was below 8 GB when the block was translated is only asked to be there
/// again, which puts every span the hoist takes below 12 GB.  The wide form asks instead that the end be on the same
/// side of 12 GB as the start, and below the top strip in a block marked for it, and leaves in JMEMAUX the least
/// distance from a span's start down to its side's floor, 1 GB at most: the index may reach that far below.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_low_hoist_setup(b: *mut A64Buf, pre: i32) {
    let n = G_LLH_N.load(Relaxed) as usize;
    let wide = G_LLH_WIDE.load(Relaxed) != 0;
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    let limit32 = (crate::mem::LOW_LIMIT >> 32) as u32;
    // SAFETY: per the contract.
    unsafe {
        let greg = *G_LLH_GREG.get();
        let los = *G_LLH_LO.get();
        let his = *G_LLH_HI.get();
        let ixs = *G_LLH_IX.get();
        let pres = *G_LLH_PRE.get();
        let quick = *G_LLH_QUICK.get();
        let mut zero = wide && ixs[..n].iter().any(|&ix| ix != 0);
        for k in 0..n {
            if i32::from(pres[k]) != pre {
                continue;
            }
            let hb = pin_hreg(pin_slot(greg[k] as u32));
            let hr = LLH_HREG[k];
            let mut t = hb;
            let reach = if ixs[k] != 0 { LLH_REACH } else { 0 };
            if zero {
                a64_movz(b, JMEMAUX, 0x4000, 1);
                zero = false;
            }
            if los[k] < 0 {
                t = JTT;
                a64_mov_imm64(b, JTT, los[k].wrapping_neg() as u64);
                a64_sub_reg(b, 1, JTT, hb, JTT, 0);
                llh_note_tb(a64_label(b));
                a64_tbnz(b, JTT, 63, 0);
            }
            if !wide && quick[k] != 0 {
                a64_lsr_imm(b, 1, JTU, hb, 33);
                llh_note_cb(a64_label(b));
                a64_cbnz(b, 1, JTU, 0);
                emit_llh_base(b, k as i32);
                continue;
            }
            if !wide {
                if reach != 0 || his[k] > 4095 {
                    a64_mov_imm64(b, JTU, (his[k] as u64).wrapping_add(reach));
                    a64_add_reg(b, 1, JTU, hb, JTU, 0);
                } else {
                    a64_add_imm(b, 1, JTU, hb, his[k] as u32);
                }
                a64_orr_reg(b, 1, JTU, JTU, hb, 0);
                a64_lsr_imm(b, 1, JTU, JTU, 32);
                a64_sub_imm(b, 1, JTU, JTU, limit32);
                llh_note_tb(a64_label(b));
                a64_tbz(b, JTU, 63, 0);
                emit_llh_base(b, k as i32);
                continue;
            }
            a64_lsr_imm(b, 1, JTU, t, 32);
            a64_sub_imm(b, 1, JTU, JTU, limit32);
            a64_asr_imm(b, 1, hr, JTU, 63);
            a64_try_and_imm(b, 1, hr, hr, low_base);
            a64_add_reg(b, 1, hr, hr, hb, 0);
            a64_mov_imm64(b, JTA, ((his[k] - los[k] - 1) as u64).wrapping_add(reach));
            a64_add_reg(b, 1, JTA, t, JTA, 0);
            a64_lsr_imm(b, 1, JT0, JTA, 32);
            a64_sub_imm(b, 1, JT0, JT0, limit32);
            a64_eor_reg(b, 1, JT0, JT0, JTU, 0);
            llh_note_tb(a64_label(b));
            a64_tbnz(b, JT0, 63, 0);
            // The top strip is told apart only in blocks marked for it, as emit_commpage_guard has it.
            if G_LOW_TOP.load(Relaxed) != 0 {
                a64_lsr_imm(b, 1, JT0, JTA, 25);
                a64_add_imm(b, 1, JT0, JT0, 1);
                a64_lsr_imm(b, 1, JT0, JT0, 22);
                llh_note_cb(a64_label(b));
                a64_cbnz(b, 1, JT0, 0);
            }
            if ixs[k] == 0 {
                continue;
            }
            a64_mov_imm64(b, JTA, crate::mem::LOW_LIMIT);
            a64_asr_imm(b, 1, JT0, JTU, 63);
            a64_bic_reg(b, 1, JTA, JTA, JT0, 0);
            a64_sub_reg(b, 1, JTA, t, JTA, 0);
            a64_sub_reg(b, 1, JTA, JTA, JMEMAUX, 0);
            a64_asr_imm(b, 1, JT0, JTA, 63);
            a64_and_reg(b, 1, JTA, JTA, JT0, 0);
            a64_add_reg(b, 1, JMEMAUX, JMEMAUX, JTA, 0);
        }
    }
    if pre != 0 {
        G_LLH_LIVE.store(1, Relaxed);
    }
}

/// Port of C `emit_low_hoist_index_check` (src/jit.c:22868): each time round: the index, scaled, is below 2 GB, or in
/// the wide form within \[-JMEMAUX, 2 GB - JMEMAUX).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_low_hoist_index_check(b: *mut A64Buf) {
    let index = G_LLH_INDEX.load(Relaxed);
    if index < 0 {
        return;
    }
    let hx = pin_hreg(pin_slot(index as u32));
    let scale = G_LLH_SCALE.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if G_LLH_WIDE.load(Relaxed) != 0 {
            a64_add_reg(b, 1, JTT, JMEMAUX, hx, scale);
            a64_lsr_imm(b, 1, JTT, JTT, 31);
        } else {
            a64_lsr_imm(b, 1, JTT, hx, 31 - scale);
        }
        llh_note_cb(a64_label(b));
        a64_cbnz(b, 1, JTT, 0);
    }
}

/// Port of C `emit_low_hoist_bail` (src/jit.c:22883): out of line: leave before the block's first instruction, with
/// `side_idx` -2 asking C to retire it, or -4 from the hoist's narrow form, which asks for the wide one.  It returns
/// `OCERZ_STEP_PROFILE`, as a probe's side exit does: `STEP_OK` goes to the in-arena dispatcher, which would enter the
/// same block again without C ever seeing `side_blk`.
///
/// # Safety
///
/// `b` a valid emission buffer, the epilogue sites the block's; under the JIT lock.
pub(super) unsafe fn emit_low_hoist_bail(b: *mut A64Buf, rip: u64, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    let n_tb = G_N_LLH_BAIL_TB.swap(0, Relaxed) as usize;
    let n_cb = G_N_LLH_BAIL_CB.swap(0, Relaxed) as usize;
    if n_tb == 0 && n_cb == 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        for &site in &(&*G_LLH_BAIL_TB.get())[..n_tb] {
            a64_patch_tbz(site, a64_label(b));
        }
        for &site in &(&*G_LLH_BAIL_CB.get())[..n_cb] {
            a64_patch_cbz(site, a64_label(b));
        }
        tc_imm64(b, JT0, TCR_BLK, 0, G_CUR_BLK.load(Relaxed) as u64);
        a64_str(b, 8, JT0, 20, SIDE_BLK_OFF);
        a64_movn(b, JT0, if G_LLH_WIDE.load(Relaxed) != 0 { 1 } else { 3 }, 0);
        a64_str(b, 4, JT0, 20, SIDE_IDX_OFF);
        emit_set_rip(b, rip);
        a64_mov_imm64(b, 0, u64::from(crate::interp::STEP_PROFILE));
        *epi_sites.add(*n_epi as usize) = a64_label(b);
        *n_epi += 1;
        a64_b(b, 0);
    }
}

/// Port of C `select_mem_base_hoist` (src/jit.c:22913): the up to three registers a looping block uses most as memory
/// bases without writing them, to be rebased once.  Returns the first, -1 for none.
///
/// # Safety
///
/// `insns` holds the block's `n` instructions; under the JIT lock.
pub(super) unsafe fn select_mem_base_hoist(insns: *const X86Insn, n: i32, rip: u64) -> i32 {
    use crate::decode::{OP_JCC, OP_JMP, OPK_IMM};
    G_MEM_HOIST_AUX_DISP.store(0, Relaxed);
    G_MEM_HOIST_AUX_INDEX.store(-1, Relaxed);
    if cached!(bool, getenv(c"OCERZ_NO_HOIST").is_some()) {
        return -1;
    }
    if G_NO_CHAIN.load(Relaxed) != 0 || mem_guard_needed() != 0 || mem_native_store_ok() == 0 || n < 2 {
        return -1;
    }
    let guest_base = crate::mem::GUEST_BASE.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        let term = &*insns.add(n as usize - 1);
        let top = u32::from(term.op);
        let self_loop =
            (top == OP_JCC || top == OP_JMP) && u32::from(term.ops[0].kind) == OPK_IMM && term.ops[0].imm == rip;
        let hoist_all = cached!(bool, getenv(c"OCERZ_NO_HOIST_ALL").is_none());
        if !self_loop && (!hoist_all || guest_base == 0) {
            return -1;
        }
        let mc = cached!(i32, getenv(c"OCERZ_HOIST_MIN").map_or(2, crate::util::atoi));
        let min_count = if self_loop { 1 } else { mc };

        let (count, aux) = hoist_counts(insns, n);
        let (mut best, mut bestn) = (-1i32, 0);
        let (mut second, mut secondn) = (-1i32, 0);
        let (mut third, mut thirdn) = (-1i32, 0);
        for r in 0..16u32 {
            let c = count[r as usize];
            if c <= 0 || c <= thirdn {
                continue;
            }
            if rsp_is_ptr() != 0 && r == crate::cpu::RSP {
                continue;
            }
            if (0..n).any(|i| insn_may_write_gpr(insns.add(i as usize), r) != 0) {
                continue;
            }
            let r = r as i32;
            if c > bestn {
                (third, thirdn) = (second, secondn);
                (second, secondn) = (best, bestn);
                (best, bestn) = (r, c);
            } else if c > secondn {
                (third, thirdn) = (second, secondn);
                (second, secondn) = (r, c);
            } else {
                (third, thirdn) = (r, c);
            }
        }
        if env_set!(c"OCERZ_HOISTLOG") && best < 0 {
            diag!(
                "HOIST rip={} no candidate (self_loop={} n={n})\n",
                Hx(rip),
                i32::from(self_loop)
            );
        }
        if best < 0 || bestn < min_count {
            return -1;
        }
        if secondn < min_count {
            second = -1;
        }
        if thirdn < min_count {
            third = -1;
        }
        if cached!(bool, getenv(c"OCERZ_NO_HOIST2").is_some()) {
            (second, third) = (-1, -1);
        }
        if cached!(bool, getenv(c"OCERZ_NO_HOIST3").is_some()) || G_PIN_CLASS.load(Relaxed) != 3 {
            third = -1;
        }
        G_MEM_HOIST_AUX_DISP.store(aux[best as usize], Relaxed);
        G_MEM_HOIST_GREG2.store(second, Relaxed);
        G_MEM_HOIST_GREG3.store(third, Relaxed);
        G_MEM_HOIST_AUX_INDEX.store(-1, Relaxed);
        if let Some((bi, bs)) = hoist_aux_index(insns, n, best) {
            G_MEM_HOIST_AUX_INDEX.store(bi, Relaxed);
            G_MEM_HOIST_AUX_SCALE.store(bs, Relaxed);
            G_MEM_HOIST_AUX_DISP.store(0, Relaxed);
        }
        if env_set!(c"OCERZ_HOISTLOG") {
            diag!(
                "HOIST rip={} base={best}(n={bestn}) aux={} second={second}(n={secondn}) third={third}(n={thirdn})\n",
                Hx(rip),
                aux[best as usize]
            );
        }
        best
    }
}

/// Port of C `fault_recipe_native_mov` (src/jit.c:23010).
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn fault_recipe_native_mov(insn: *const X86Insn) -> i32 {
    use crate::decode::{OP_MOV, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    let x = unsafe { &*insn };
    if G_DEFER.load(Relaxed) == 0
        || mem_guard_needed() != 0
        || u32::from(x.op) != OP_MOV
        || x.nops != 2
        || u32::from(x.seg) != crate::cpu::SEG_NONE
        || x.addrsize == 4
    {
        return 0;
    }
    let (d, s) = (&x.ops[0], &x.ops[1]);
    if u32::from(d.kind) == OPK_MEM && u32::from(s.kind) == OPK_REG {
        return i32::from(s.high8 == 0 && (s.size == 4 || s.size == 8) && mem_native_store_ok() != 0);
    }
    if u32::from(d.kind) == OPK_REG && u32::from(s.kind) == OPK_MEM {
        return i32::from(d.high8 == 0 && (d.size == 4 || d.size == 8));
    }
    0
}

/// Port of C `fault_recipe_add_shape` (src/jit.c:23026).
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn fault_recipe_add_shape(insn: *const X86Insn) -> i32 {
    use crate::decode::{OP_ADD, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    let x = unsafe { &*insn };
    if u32::from(x.op) != OP_ADD || x.lock != 0 || x.nops != 2 {
        return 0;
    }
    let (d, s) = (&x.ops[0], &x.ops[1]);
    if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) || s.size != d.size {
        return 0;
    }
    if u32::from(s.kind) == OPK_IMM {
        return 1;
    }
    i32::from(u32::from(s.kind) == OPK_REG && s.high8 == 0 && s.reg != d.reg)
}

/// Port of C `fault_recipe_matching_inc` (src/jit.c:23040).
///
/// # Safety
///
/// `add` and `inc` valid.
pub(super) unsafe fn fault_recipe_matching_inc(add: *const X86Insn, inc: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    let (a, i) = unsafe { (&*add, &*inc) };
    let d = &a.ops[0];
    let o = &i.ops[0];
    i32::from(
        u32::from(i.op) == crate::decode::OP_INC
            && i.lock == 0
            && i.nops == 1
            && u32::from(o.kind) == crate::decode::OPK_REG
            && o.high8 == 0
            && o.reg == d.reg
            && o.size == d.size,
    )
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
///
/// The flags a fault leaves.  A block does not keep the guest's flags current across every instruction that can fault
/// (that is `OCERZ_FAULT_FLAG_BARRIER`, and costs a record at every producer): a producer whose reader was answered
/// some other way, a dec whose jz became a cbz on its register, leaves none.  A handler that mends the fault and
/// returns runs the rest in a new block, whose jz reads the flags the fault left: with a store between such a dec and
/// its jz, the branch went the wrong way.  So every instruction that touches memory gets a recipe when the registers
/// can still say what the last instruction to write the flags left: a logic operation's or a neg's result, a test's or
/// a cmp's operands, an add's or a sub's result and second operand, an inc's or a dec's result when the carry it keeps
/// is a logic operation's.  The registers must not have been written since.  rsp counts only as what an add or a sub
/// of a constant moved, a function's own frame: the handler has the guest's rsp exactly by then, whatever the block's
/// register held.  `G_FF_EXACT` says, for each instruction, that a fault at it leaves the right flags: it has a recipe,
/// or nothing in the block wrote them before it.  `G_FF_DEAD` says that nothing reads the flags from that instruction
/// on before the block has written them all again, so that what a fault leaves in them cannot matter to the code that
/// runs after it (a guest's own handler still sees stale ones there, as it always has without the barrier).
pub(super) fn ff_exact_at(i: i32) -> i32 {
    // SAFETY: the translator's tables, under the JIT lock.
    unsafe { i32::from((&*G_FF_EXACT.get())[i as usize] != 0 || (&*G_FF_DEAD.get())[i as usize] != 0) }
}

/// Port of C `ff_faultable` (src/jit.c:23074).
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn ff_faultable(insn: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*insn };
    match u32::from(x.op) {
        OP_LEA | OP_PREFETCH | OP_CLFLUSH | OP_NOP => 0,
        OP_PUSH | OP_POP | OP_PUSHF | OP_POPF | OP_CALL | OP_RET | OP_LEAVE | OP_MOVS | OP_STOS | OP_LODS | OP_SCAS
        | OP_CMPS => 1,
        _ => i32::from(
            x.ops
                .iter()
                .take(usize::from(x.nops))
                .any(|o| u32::from(o.kind) == OPK_MEM),
        ),
    }
}

/// Port of C `ff_reg_any` (src/jit.c:23092).
///
/// # Safety
///
/// `o` valid.
pub(super) unsafe fn ff_reg_any(o: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    let o = unsafe { &*o };
    i32::from(
        u32::from(o.kind) == crate::decode::OPK_REG && o.high8 == 0 && (o.size == 4 || o.size == 8) && o.reg <= 15,
    )
}

/// Port of C `ff_reg` (src/jit.c:23096).
///
/// # Safety
///
/// `o` valid.
pub(super) unsafe fn ff_reg(o: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    unsafe { i32::from(ff_reg_any(o) != 0 && u32::from((*o).reg) != crate::cpu::RSP) }
}

/// Port of C `ff_intact` (src/jit.c:23099): nothing after `insns[from]` and before `insns[to]` writes the register.
///
/// # Safety
///
/// `insns` holds `to` instructions.
pub(super) unsafe fn ff_intact(insns: *const X86Insn, from: i32, to: i32, reg: u32) -> i32 {
    // SAFETY: per the contract.
    i32::from((from + 1..to).all(|k| unsafe { insn_may_write_gpr(insns.add(k as usize), reg) } == 0))
}

/// Port of C `ff_writes_flags` (src/jit.c:23111): whether the instruction may write the flags.  The table behind
/// `ocerz_flags_defuse` errs towards "defines less, uses more", which is the safe side for liveness and the wrong one
/// here: an instruction it does not know, or one that may or may not write them (a shift by cl), is given no
/// definition and every use, and counts as a writer whose flags no register can give back.
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn ff_writes_flags(insn: *const X86Insn) -> i32 {
    let (mut def, mut uses) = (0, 0);
    // SAFETY: per the contract.
    unsafe { crate::flags_live::flags_defuse_nofault(insn, &raw mut def, &raw mut uses) };
    i32::from(def & JIT_ARITH_FLAGS != 0 || uses & JIT_ARITH_FLAGS == JIT_ARITH_FLAGS)
}

/// Port of C `ff_recipe_for` (src/jit.c:23119): how the flags `insns[j]` left are rebuilt at a fault of `insns[i]`, or
/// `JFF_NONE`.
///
/// # Safety
///
/// `insns` holds more than `i` instructions, `j < i`.
pub(super) unsafe fn ff_recipe_for(insns: *const X86Insn, j: i32, i: i32) -> u8 {
    use crate::cpu::RSP;
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let p = &*insns.add(j as usize);
        if p.lock != 0 || p.nops < 1 {
            return JFF_NONE;
        }
        let d = &p.ops[0];
        let s = (p.nops > 1).then(|| &p.ops[1]);
        let op = u32::from(p.op);
        let two = p.nops == 2;
        let dr = u32::from(d.reg);
        if (op == OP_ADD || op == OP_SUB)
            && two
            && ff_reg_any(d) != 0
            && dr == RSP
            && d.size == 8
            && s.is_some_and(|s| u32::from(s.kind) == OPK_IMM && s.size == d.size)
            && ff_intact(insns, j, i, RSP) != 0
        {
            return if op == OP_ADD {
                JFF_ADD_RESULT_SRC
            } else {
                JFF_SUB_RESULT_SRC
            };
        }
        if ff_reg(d) == 0 || ff_intact(insns, j, i, dr) == 0 {
            return JFF_NONE;
        }
        let rhs = s.is_some_and(|s| {
            s.size == d.size
                && (u32::from(s.kind) == OPK_IMM || (ff_reg(s) != 0 && ff_intact(insns, j, i, u32::from(s.reg)) != 0))
        });
        match op {
            OP_AND | OP_OR | OP_XOR => {
                if two {
                    JFF_LOGIC_RESULT
                } else {
                    JFF_NONE
                }
            }
            OP_TEST => {
                if two && rhs {
                    JFF_TEST_OPS
                } else {
                    JFF_NONE
                }
            }
            OP_CMP => {
                if two && rhs {
                    JFF_CMP_OPS
                } else {
                    JFF_NONE
                }
            }
            OP_ADD | OP_SUB => {
                let same = s.is_some_and(|s| u32::from(s.kind) == OPK_REG && s.reg == d.reg);
                if !two || !rhs || same {
                    JFF_NONE
                } else if op == OP_ADD {
                    JFF_ADD_RESULT_SRC
                } else {
                    JFF_SUB_RESULT_SRC
                }
            }
            OP_NEG => {
                if p.nops == 1 {
                    JFF_NEG_RESULT
                } else {
                    JFF_NONE
                }
            }
            OP_INC | OP_DEC => {
                if p.nops != 1 {
                    return JFF_NONE;
                }
                for m in (0..j).rev() {
                    if ff_writes_flags(insns.add(m as usize)) != 0 {
                        let w = u32::from((*insns.add(m as usize)).op);
                        if w != OP_AND && w != OP_OR && w != OP_XOR && w != OP_TEST {
                            return JFF_NONE;
                        }
                        return if op == OP_INC { JFF_INC_CF0 } else { JFF_DEC_CF0 };
                    }
                }
                JFF_NONE
            }
            _ => JFF_NONE,
        }
    }
}

/// Port of C `build_fault_flag_recipes` (src/jit.c:23161): the recipes of a block's faultable instructions; returns how
/// many there are.
///
/// # Safety
///
/// `insns` and `recipes` hold `n` entries; under the JIT lock.
pub(super) unsafe fn build_fault_flag_recipes(insns: *const X86Insn, n: i32, recipes: *mut JitFaultFlagRecipe) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        core::ptr::write_bytes(recipes, 0, n as usize);
        let exact = &mut *G_FF_EXACT.get();
        let dead = &mut *G_FF_DEAD.get();
        exact.fill(0);
        dead.fill(0);
        let upto = (n as usize).min(MAX_INSNS);
        let mut live = JIT_ARITH_FLAGS; // whatever follows the block may read them
        for i in (0..upto).rev() {
            let (mut def, mut uses) = (0, 0);
            crate::flags_live::flags_defuse_nofault(insns.add(i), &raw mut def, &raw mut uses);
            live = (uses & JIT_ARITH_FLAGS) | (live & !def);
            dead[i] = u8::from(live & JIT_ARITH_FLAGS == 0);
        }
        if G_NO_FAULT_RECIPES.load(Relaxed) != 0 {
            return 0;
        }
        let mut found = 0;
        let mut last = -1i32;
        for i in 0..upto as i32 {
            let here = insns.add(i as usize);
            let mut r = JitFaultFlagRecipe {
                kind: JFF_NONE,
                producer: 0,
            };
            if last < 0 {
                exact[i as usize] = 1;
            } else if ff_faultable(here) != 0 {
                if fault_recipe_native_mov(here) != 0
                    && i >= 2
                    && last == i - 1
                    && fault_recipe_add_shape(here.sub(2)) != 0
                    && fault_recipe_matching_inc(here.sub(2), here.sub(1)) != 0
                {
                    r.kind = JFF_ADD_INC_RESULT_SRC;
                    r.producer = (i - 2) as u8;
                } else {
                    r.kind = ff_recipe_for(insns, last, i);
                    r.producer = last as u8;
                }
                if r.kind != JFF_NONE {
                    *recipes.add(i as usize) = r;
                    found += 1;
                    exact[i as usize] = 1;
                }
            }
            if ff_writes_flags(here) != 0 {
                last = i;
            }
        }
        found
    }
}

/// Port of C `code_index_append_locked` (src/jit.c:23203): puts a block in the code-address indexes.
///
/// # Safety
///
/// `jit` and `block` valid; under the JIT lock.
pub(super) unsafe fn code_index_append_locked(jit: *mut Jit, block: *mut JitBlock) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if !(*block).hot.is_null() && code_index_append_to(&raw mut (*jit).hci, block) == 0 {
            return 0;
        }
        code_index_append_to(&raw mut (*jit).ci, block)
    }
}

/// Port of C `code_index_append_to` (src/jit.c:23210): appends to an index readers walk without a lock: a full one is
/// copied into one twice the size, the old kept for readers still in it.
///
/// # Safety
///
/// `slot` and `block` valid; under the JIT lock.
pub(super) unsafe fn code_index_append_to(slot: *mut *mut JitCodeIndex, block: *mut JitBlock) -> i32 {
    use core::sync::atomic::{AtomicPtr, Ordering::Release};
    // SAFETY: per the contract; `count` and the slot are read by other threads atomically.
    unsafe {
        let slot = AtomicPtr::from_ptr(slot);
        let index = slot.load(Relaxed);
        let count = if index.is_null() {
            0
        } else {
            AtomicUsize::from_ptr(&raw mut (*index).count).load(Relaxed)
        };
        let blocks = |i: *mut JitCodeIndex| (&raw mut (*i).blocks).cast::<*mut JitBlock>();

        if index.is_null() || count == (*index).capacity {
            let capacity = if index.is_null() {
                4096
            } else {
                (*index).capacity.wrapping_mul(2)
            };
            if (!index.is_null() && capacity < (*index).capacity)
                || capacity > (usize::MAX - size_of::<JitCodeIndex>()) / size_of::<*mut JitBlock>()
            {
                return 0;
            }
            let next =
                libc::malloc(size_of::<JitCodeIndex>() + capacity * size_of::<*mut JitBlock>()).cast::<JitCodeIndex>();
            if next.is_null() {
                return 0;
            }
            (*next).older = index;
            (*next).capacity = capacity;
            (*next).count = 0;
            if count != 0 {
                core::ptr::copy_nonoverlapping(blocks(index), blocks(next), count);
            }
            *blocks(next).add(count) = block;
            AtomicUsize::from_ptr(&raw mut (*next).count).store(count + 1, Release);
            slot.store(next, Release);
            return 1;
        }

        *blocks(index).add(count) = block;
        AtomicUsize::from_ptr(&raw mut (*index).count).store(count + 1, Release);
    }
    1
}

/// C `OOLSLOW_MAX` (src/jit.c:23244).
pub(super) const OOLSLOW_MAX: i32 = 32;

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

/// Port of C `emit_l0_flush_from` (src/jit.c:23248): the lanes a saved state holds dirty, back to their registers.
///
/// # Safety
///
/// `b` a valid emission buffer, `l0` and `l0_dbl` sixteen entries; under the JIT lock.
pub(super) unsafe fn emit_l0_flush_from(b: *mut A64Buf, l0: *const i8, l0_dbl: *const u8, dirty: u16) {
    for r in 0..16u32 {
        // SAFETY: per the contract.
        unsafe {
            let lane = i32::from(*l0.add(r as usize));
            if dirty & (1 << r) == 0 || lane < 0 {
                continue;
            }
            emit_ins_low(b, *l0_dbl.add(r as usize) != 0, xmm_vreg(r), lane);
        }
    }
}

/// Port of C `emit_l0_reload_from` (src/jit.c:23256).
///
/// # Safety
///
/// As [`emit_l0_flush_from`].
pub(super) unsafe fn emit_l0_reload_from(b: *mut A64Buf, l0: *const i8, l0_dbl: *const u8) {
    for r in 0..16u32 {
        // SAFETY: per the contract.
        unsafe {
            let lane = i32::from(*l0.add(r as usize));
            if lane >= 0 {
                emit_s_mov(b, i32::from(*l0_dbl.add(r as usize)), lane, xmm_vreg(r));
            }
        }
    }
}

/// Port of C `emit_slowcall_keep_lanes` (src/jit.c:23264): a slow call in the middle of code that keeps its lanes.
///
/// # Safety
///
/// As [`emit_slowcall`].
pub(super) unsafe fn emit_slowcall_keep_lanes(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) {
    let dirty = G_L0_DIRTY.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        emit_slowcall(b, insn, exit_sites, n_exits);
        emit_l0_reload_from(b, G_L0.get().cast(), G_L0_DBL.get().cast());
    }
    G_L0_DIRTY.store(dirty, Relaxed);
}

/// Port of C `oolslow_add` (src/jit.c:23271): keeps a slow call for the end of the block, reached from `sites` and
/// returning to `back`; 0 when it has to be emitted in place.
///
/// # Safety
///
/// `sites` holds `nsites` branches of the block being translated; under the JIT lock.
pub(super) unsafe fn oolslow_add(insn: *const X86Insn, sites: *mut *mut u32, nsites: i32, back: *mut u32) -> i32 {
    let n = G_N_OOLSLOW.load(Relaxed);
    if n >= OOLSLOW_MAX || nsites > 3 || G_LAZY_END.load(Relaxed) >= 0 {
        return 0;
    }
    ea_cache_reset();
    // SAFETY: per the contract.
    unsafe {
        let arm = &mut (&mut *G_OOLSLOW.get())[n as usize];
        for i in 0..nsites as usize {
            arm.sites[i] = *sites.add(i);
        }
        arm.nsites = nsites;
        arm.insn = insn;
        arm.back = back;
        arm.pre = G_OOLSLOW_PRE.swap(0, Relaxed);
        arm.l0 = *G_L0.get();
        arm.l0_dbl = *G_L0_DBL.get();
        arm.l0_dirty = G_L0_DIRTY.load(Relaxed);
        arm.yc_dirty = G_YC_DIRTY.load(Relaxed);
    }
    G_N_OOLSLOW.store(n + 1, Relaxed);
    1
}

/// Port of C `patch_any_branch` (src/jit.c:23287): points a cbz, tbz, b.cond or b at `target`.
///
/// # Safety
///
/// `site` a branch word, `target` in the same buffer.
pub(super) unsafe fn patch_any_branch(site: *mut u32, target: *mut u32) {
    // SAFETY: per the contract.
    unsafe {
        let w = *site;
        if w & 0x7e00_0000 == 0x3400_0000 {
            a64_patch_cbz(site, target);
        } else if w & 0x7e00_0000 == 0x3600_0000 {
            a64_patch_tbz(site, target);
        } else if w & 0xff00_0010 == 0x5400_0000 {
            a64_patch_bcond(site, target);
        } else {
            a64_patch_b(site, target);
        }
    }
}

/// Port of C `emit_oolslow_arms` (src/jit.c:23295): the block's deferred slow calls.
///
/// # Safety
///
/// As [`emit_slowcall`].
pub(super) unsafe fn emit_oolslow_arms(b: *mut A64Buf, exit_sites: *mut *mut u32, n_exits: *mut i32) {
    static NWARN: AtomicI32 = AtomicI32::new(0);
    let entry = G_PUSH_ENTRY.load(Relaxed);
    for k in 0..G_N_OOLSLOW.load(Relaxed) as usize {
        // SAFETY: per the contract.
        unsafe {
            let arm = (&*G_OOLSLOW.get())[k];
            let sites = &arm.sites[..arm.nsites as usize];
            let inside = |p: *mut u32| p >= entry && p < (*b).p;
            if !(inside(arm.back) && sites.iter().all(|&s| inside(s))) {
                if (*b).overflow == 0 && NWARN.fetch_add(1, Relaxed) < 40 {
                    let mut tb = [0 as c_char; 128];
                    if !arm.insn.is_null() {
                        crate::decode::format_insn(arm.insn, tb.as_mut_ptr(), tb.len());
                    }
                    let off = |p: *mut u32| (p as isize - entry as isize) / 4;
                    diag!(
                        "ocerz: warning: dropping stale oolslow arm (site/back outside the current block) block={} \
                         insn={} back={:+} site0={:+} end={} nsites={} {}\n",
                        Hx(G_SELF_RIP.load(Relaxed)),
                        Hx(if arm.insn.is_null() { 0 } else { (*arm.insn).rip }),
                        off(arm.back),
                        if arm.nsites != 0 { off(arm.sites[0]) } else { 0 },
                        off((*b).p),
                        arm.nsites,
                        core::ffi::CStr::from_ptr(tb.as_ptr()).to_string_lossy()
                    );
                }
                continue;
            }
            let lbl = a64_label(b);
            for &s in sites {
                patch_any_branch(s, lbl);
            }
            if arm.pre != 0 {
                a64_emit32(b, arm.pre);
            }
            emit_l0_flush_from(b, arm.l0.as_ptr(), arm.l0_dbl.as_ptr(), arm.l0_dirty);
            yc_flush_from(b, arm.yc_dirty);
            emit_slowcall(b, arm.insn, exit_sites, n_exits);
            emit_l0_reload_from(b, arm.l0.as_ptr(), arm.l0_dbl.as_ptr());
            emit_b_to(b, arm.back);
        }
    }
    G_N_OOLSLOW.store(0, Relaxed);
}

/// Port of C `x87_frag_exact` (src/jit.c:23330): the exactness test for VX2 = VX0 op VX1: falls through when exact, or
/// branches to `pe[]` or `ok[]`.
///
/// # Safety
///
/// `b` a valid emission buffer, `pe` and `ok` with room for the sites; under the JIT lock.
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
    // SAFETY: per the contract.
    unsafe {
        let inexact = |b: *mut A64Buf| {
            *pe.add(*np as usize) = a64_label(b);
            *np += 1;
            a64_bcond(b, A64_NE as i32, 0);
        };
        match op {
            XK_ADD | XK_SUB => {
                if op == XK_ADD {
                    a64_fsub_s(b, 1, VX3, VX2, r0);
                } else {
                    a64_fsub_s(b, 1, VX3, r0, VX2);
                }
                a64_fcmp(b, 1, VX3, r1);
                inexact(b);
                if op == XK_ADD {
                    a64_fsub_s(b, 1, VX3, VX2, r1);
                } else {
                    a64_fadd_s(b, 1, VX3, VX2, r1);
                }
                a64_fcmp(b, 1, VX3, r0);
            }
            XK_MUL => {
                a64_fmadd_s(b, 1, 0, 1, VX3, r0, r1, VX2);
                a64_fcmp_zero(b, 1, VX3);
            }
            _ => {
                if op == XK_SQRT {
                    a64_fcmp_zero(b, 1, r0);
                    *ok.add(*nok as usize) = a64_label(b);
                    *nok += 1;
                    a64_bcond(b, A64_EQ as i32, 0);
                }
                a64_fmov_x_from_v(b, 1, JTT, r0);
                a64_ubfx(b, 1, JTT, JTT, 52, 11);
                a64_subs_imm(b, 0, A64_ZR as i32, JTT, if op == XK_SQRT { 54 } else { 63 });
                x87_slow_at(b, A64_CC as i32, run, idx);
                if op == XK_SQRT {
                    a64_fmadd_s(b, 1, 1, 0, VX3, VX2, VX2, r0);
                } else {
                    a64_fmadd_s(b, 1, 1, 0, VX3, VX2, r1, r0);
                }
                a64_fcmp_zero(b, 1, VX3);
            }
        }
        inexact(b);
    }
}

/// Port of C `x87_emit_frag` (src/jit.c:23367): the out-of-line tail of fragment `f`.
///
/// # Safety
///
/// `b` a valid emission buffer holding the fragment's sites; under the JIT lock.
pub(super) unsafe fn x87_emit_frag(b: *mut A64Buf, f: i32) {
    // SAFETY: per the contract.
    unsafe {
        let frag = (&*G_X87_FRAG.get())[f as usize];
        let (run, idx, op) = (i32::from(frag.run), i32::from(frag.idx), i32::from(frag.op));
        let (r0, r1) = (i32::from(frag.r0), i32::from(frag.r1));
        let back = frag.back;
        let mut pe = [core::ptr::null_mut::<u32>(); 4];
        let mut ok = [core::ptr::null_mut::<u32>(); 4];
        let (mut np, mut nok) = (0, 0);
        a64_patch_bcond(frag.site, a64_label(b));
        match i32::from(frag.kind) {
            XF_PE => {
                let (pep, okp) = (pe.as_mut_ptr(), ok.as_mut_ptr());
                x87_frag_exact(b, op, run, idx, r0, r1, pep, &raw mut np, okp, &raw mut nok);
                for &s in &ok[..nok as usize] {
                    a64_patch_bcond(s, a64_label(b));
                }
                emit_b_to(b, back);
                for &s in &pe[..np as usize] {
                    a64_patch_bcond(s, a64_label(b));
                }
                // stored here: the instruction's own store may find nothing inline changed X87S
                emit_x87_set_pe(b);
            }
            XF_PC24 => {
                a64_ubfx(b, 1, JTT, JT0, 52, 11);
                let mut zero = core::ptr::null_mut();
                if op != XK_MUL && op != XK_DIV {
                    a64_lsl_imm(b, 1, JTU, JT0, 1);
                    zero = a64_label(b);
                    a64_cbz(b, 1, JTU, 0);
                }
                a64_sub_imm(b, 0, JTU, JTT, 1);
                a64_subs_imm(b, 0, A64_ZR as i32, JTU, 0x7fd - 1);
                x87_slow_at(b, A64_HI as i32, run, idx);
                a64_try_ands_imm(b, 1, A64_ZR as i32, X87S, XS_PE);
                let known = a64_label(b);
                a64_bcond(b, A64_NE as i32, 0);
                a64_try_and_imm(b, 1, JTU, JT0, 0x1fff_ffff);
                let cut = a64_label(b);
                a64_cbnz(b, 1, JTU, 0);
                let (pep, okp) = (pe.as_mut_ptr(), ok.as_mut_ptr());
                x87_frag_exact(b, op, run, idx, r0, r1, pep, &raw mut np, okp, &raw mut nok);
                let exact = a64_label(b);
                a64_b(b, 0);
                a64_patch_cbz(cut, a64_label(b));
                for &s in &pe[..np as usize] {
                    a64_patch_bcond(s, a64_label(b));
                }
                emit_x87_set_pe(b);
                a64_patch_bcond(known, a64_label(b));
                a64_patch_b(exact, a64_label(b));
                for &s in &ok[..nok as usize] {
                    a64_patch_bcond(s, a64_label(b));
                }
                a64_ubfx(b, 1, JTT, JT0, 29, 1);
                a64_add_reg(b, 1, JT0, JT0, JTT, 0);
                a64_try_orr_imm(b, 1, JTT, A64_ZR as i32, 0x0fff_ffff);
                a64_add_reg(b, 1, JT0, JT0, JTT, 0);
                a64_try_and_imm(b, 1, JT0, JT0, !0x1fff_ffff);
                a64_fmov_v_from_x(b, 1, VX2, JT0);
                if !zero.is_null() {
                    a64_patch_cbz(zero, a64_label(b));
                }
            }
            XF_ZERO => {
                a64_lsl_imm(b, 1, JTT, JT0, 1);
                a64_subs_imm(b, 1, A64_ZR as i32, JTT, 0);
                x87_slow_at(b, A64_NE as i32, run, idx);
                a64_fcmp_zero(b, 1, r0);
                let here = a64_label(b);
                a64_bcond(b, A64_EQ as i32, back.offset_from(here) as i32);
                if op == XK_MUL {
                    a64_fcmp_zero(b, 1, r1);
                } else {
                    a64_fmov_x_from_v(b, 1, JTT, r1);
                    a64_lsl_imm(b, 1, JTT, JTT, 1);
                    a64_movz(b, JTU, 0xffe0, 3);
                    a64_subs_reg(b, 1, A64_ZR as i32, JTT, JTU, 0);
                }
                x87_slow_at(b, A64_NE as i32, run, idx);
            }
            XF_TOP0 => a64_str(b, 2, JT0, 20, X87_TOP0_OFF),
            kind => {
                if kind == XF_ST32 {
                    a64_fcmp(b, 1, VX0, VX0);
                    x87_slow_at(b, A64_VS as i32, run, idx);
                    a64_fmov_x_from_v(b, 0, JTT, VX1);
                    a64_ubfx(b, 0, JTT, JTT, 23, 8);
                    a64_sub_imm(b, 0, JTT, JTT, 2);
                    a64_subs_imm(b, 0, A64_ZR as i32, JTT, 0xfe - 2);
                    x87_slow_at(b, A64_HI as i32, run, idx);
                }
                a64_try_orr_imm(b, 1, X87S, X87S, XS_PE);
                x87_st(b);
            }
        }
        emit_b_to(b, back);
    }
}

/// Port of C `emit_x87_arms` (src/jit.c:23461): each run that can leave its fast path gets one call into the
/// interpreter for the rest of the run, entered with the index of the first instruction to run.
///
/// # Safety
///
/// As [`emit_slowcall`], the epilogue sites the block's.
pub(super) unsafe fn emit_x87_arms(
    b: *mut A64Buf,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        for f in 0..G_N_X87_FRAG.load(Relaxed) {
            x87_emit_frag(b, f);
        }
        let save_idx = G_CUR_INSN_IDX.load(Relaxed);
        let insns = G_CUR_INSNS.load(Relaxed).cast_const();
        for r in 0..G_N_X87_RUN.load(Relaxed) {
            let run = (&*G_X87_RUN.get())[r as usize];
            let sites = &(&*G_X87_SITE.get())[..G_N_X87_SITE.load(Relaxed) as usize];
            let mut to_common = [core::ptr::null_mut::<u32>(); MAX_INSNS];
            let mut nc = 0;
            for k in run.first..=run.last {
                let mut entry: *mut u32 = core::ptr::null_mut();
                for site in sites {
                    if i32::from(site.run) != r || site.idx != k {
                        continue;
                    }
                    if entry.is_null() {
                        entry = a64_label(b);
                        a64_movz(b, JT0, k as u16, 0);
                        a64_str(b, 8, JT0, 20, JIT_SCRATCH_OFF);
                        to_common[nc] = a64_label(b);
                        nc += 1;
                        a64_b(b, 0);
                    }
                    a64_patch_bcond(site.site, entry);
                }
            }
            if nc == 0 {
                continue;
            }
            for &site in &to_common[..nc] {
                a64_patch_b(site, a64_label(b));
            }
            G_CUR_INSN_IDX.store(i32::from(run.first), Relaxed);
            emit_l0_flush_from(b, run.l0.as_ptr(), run.l0_dbl.as_ptr(), run.l0_dirty);
            yc_flush_from(b, run.yc_dirty);
            G_SLOW_RUN_LAST.store(i32::from(run.last), Relaxed);
            emit_slowcall(b, insns.add(run.first as usize), exit_sites, n_exits);
            G_SLOW_RUN_LAST.store(-1, Relaxed);
            if run.top_end >= 0 {
                // The block was entered with a TOP other than the one it was translated for: leave after the run with
                // side_idx -3, and C retranslates the block without the known TOP.
                a64_ldr(b, 1, JT0, 20, X87_CTL_OFF + 5);
                a64_subs_imm(b, 0, A64_ZR as i32, JT0, run.top_end as u32);
                let same = a64_label(b);
                a64_bcond(b, A64_EQ as i32, 0);
                tc_imm64(b, JT0, TCR_BLK, 0, G_CUR_BLK.load(Relaxed) as u64);
                a64_str(b, 8, JT0, 20, SIDE_BLK_OFF);
                a64_movn(b, JT0, 2, 0);
                a64_str(b, 4, JT0, 20, SIDE_IDX_OFF);
                emit_set_rip(b, x87_run_next(insns, run.last));
                a64_mov_imm64(b, 0, u64::from(crate::interp::STEP_PROFILE));
                *epi_sites.add(*n_epi as usize) = a64_label(b);
                *n_epi += 1;
                a64_b(b, 0);
                a64_patch_bcond(same, a64_label(b));
            }
            emit_l0_reload_from(b, run.l0.as_ptr(), run.l0_dbl.as_ptr());
            for p in 0..8 {
                if !run.back.is_null() && run.lv_end >> p & 1 != 0 && run.lmap[p] >= 0 {
                    a64_ldr_v(b, 8, i32::from(run.lmap[p]), 20, X87_FPR_OFF + 8 * p as u32);
                }
            }
            if !run.back.is_null() {
                emit_b_to(b, run.back);
            } else {
                emit_set_rip(b, x87_run_next(insns, run.last));
                emit_step_epilogue_branch(b, epi_sites, n_epi);
            }
        }
        G_CUR_INSN_IDX.store(save_idx, Relaxed);
    }
    x87_reset();
}

/// Port of C `emit_misaligned_pieces_st` (src/jit.c:23533): a release store of `rv` in `n` pieces.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_misaligned_pieces_st(
    b: *mut A64Buf,
    psize: i32,
    n: i32,
    rv: i32,
    ra: i32,
    disp: i32,
    s1: i32,
) {
    // SAFETY: per the contract.
    unsafe {
        a64_stlur(b, psize, rv, ra, disp);
        for i in 1..n {
            a64_lsr_imm(b, 1, s1, rv, i * psize * 8);
            a64_stlur(b, psize, s1, ra, disp + i * psize);
        }
    }
}

/// Port of C `emit_misaligned_arm` (src/jit.c:23541): an ordered access that faulted on alignment, done plain (a load,
/// with a barrier) or in aligned release pieces (a store).
///
/// # Safety
///
/// `b` a valid emission buffer, `o` valid; under the JIT lock.
pub(super) unsafe fn emit_misaligned_arm(b: *mut A64Buf, o: *const OrderedSlowPend) {
    // SAFETY: per the contract.
    unsafe {
        let o = &*o;
        let (s1, s2) = misaligned_scratch(o);
        let size = o.size;
        if o.store == 0 {
            if o.vec != 0 {
                a64_ldr_v(b, size, o.rv, o.ra, o.disp as u32);
            } else {
                a64_ldr(b, size, o.rv, o.ra, 0);
            }
            a64_dmb_ishld(b);
            return;
        }
        if o.vec != 0 && G_BLK_ORDERED_LOADS.load(Relaxed) != 0 {
            a64_dmb_ish(b);
            a64_str_v(b, size, o.rv, o.ra, o.disp as u32);
            return;
        }
        if o.vec == 0 {
            if size == 8 {
                a64_try_ands_imm(b, 1, A64_ZR as i32, o.ra, 3);
                let to_bytes = a64_label(b);
                a64_bcond(b, A64_NE as i32, 0);
                emit_misaligned_pieces_st(b, 4, 2, o.rv, o.ra, o.disp, s1);
                let to_done = a64_label(b);
                a64_b(b, 0);
                a64_patch_bcond(to_bytes, a64_label(b));
                emit_misaligned_pieces_st(b, 1, 8, o.rv, o.ra, o.disp, s1);
                a64_patch_b(to_done, a64_label(b));
            } else {
                emit_misaligned_pieces_st(b, 1, size, o.rv, o.ra, o.disp, s1);
            }
            return;
        }
        let nh = if size == 16 { 2 } else { 1 };
        let hs = if size == 4 { 4 } else { 8 };
        a64_fmov_x_from_v(b, i32::from(size != 4), s1, o.rv);
        if nh == 2 {
            a64_umov_gpr(b, 8, s2, o.rv, 1);
        }
        let mut to_done = [core::ptr::null_mut::<u32>(); 2];
        for level in 0..3 {
            let psize = 4 >> level;
            let mut to_next = core::ptr::null_mut();
            if level < 2 {
                a64_try_ands_imm(b, 1, A64_ZR as i32, o.ra, (psize - 1) as u64);
                to_next = a64_label(b);
                a64_bcond(b, A64_NE as i32, 0);
            }
            for h in 0..nh {
                let r = if h != 0 { s2 } else { s1 };
                for i in 0..hs / psize {
                    if i != 0 {
                        a64_lsr_imm(b, 1, r, r, psize * 8);
                    }
                    a64_stlur(b, psize, r, o.ra, o.disp + h * 8 + i * psize);
                }
            }
            if level < 2 {
                to_done[level] = a64_label(b);
                a64_b(b, 0);
                a64_patch_bcond(to_next, a64_label(b));
            }
        }
        a64_patch_b(to_done[0], a64_label(b));
        a64_patch_b(to_done[1], a64_label(b));
    }
}

/// Port of C `emit_guard_arms` (src/jit.c:23597): the out-of-line arms of the block's memory guards.
///
/// # Safety
///
/// `b` a valid emission buffer in the block that starts at `entry`; under the JIT lock.
pub(super) unsafe fn emit_guard_arms(b: *mut A64Buf, entry: *const u32) {
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        // The hoist's operands whose own index was out of range: the whole address, translated, then back.
        for k in 0..G_N_LARM.load(Relaxed) as usize {
            let a = (&*G_LARM.get())[k];
            let lo = a64_label(b);
            let r = a.reg;
            a64_patch_cbz(a.site, lo);
            a64_add_reg(
                b,
                1,
                r,
                pin_hreg(pin_slot(u32::from(a.base))),
                pin_hreg(pin_slot(u32::from(a.other))),
                i32::from(a.scale),
            );
            if a.disp > 0 {
                a64_add_imm(b, 1, r, r, a.disp as u32);
            } else if a.disp < 0 {
                a64_sub_imm(b, 1, r, r, a.disp.unsigned_abs());
            }
            emit_guard_full(b, r);
            if a.acc_size != 0 {
                let (size, reg) = (i32::from(a.acc_size), i32::from(a.acc_reg));
                if a.acc_store != 0 {
                    emit_gpr_st_at(b, size, reg, r, 0, 1);
                } else {
                    emit_gpr_ld_at(b, size, reg, r, 0, 1);
                }
            }
            emit_b_to(b, a.back);
            fpbmap_note(b, lo, entry, a.idx);
        }
        G_N_LARM.store(0, Relaxed);
        for k in 0..G_N_GARM.load(Relaxed) as usize {
            let a = (&*G_GARM.get())[k];
            let lo = a64_label(b);
            let r = a.reg;
            if a.kind == WA_AH {
                // FPCR.AH found clear at the body entry: set it (emit_ah_check).
                a64_patch_tbz(a.site, lo);
                a64_try_orr_imm(b, 1, r, r, 2);
                a64_emit32(b, 0xd51b_4400 | r as u32); // msr fpcr
                a64_emit32(b, 0xd503_3fdf); // isb
            } else if a.kind == WG_HIGH {
                // Expected at or above 12 GB, found below it: low_base.
                a64_patch_bcond(a.site, lo);
                a64_try_orr_imm(b, 1, r, r, low_base);
            } else if a.kind == WB_HIGH || a.kind == WB_LOW {
                // wine_base_ea's base found on the other side: plus low_base below 12 GB, itself above.
                a64_patch_bcond(a.site, lo);
                if a.kind == WB_HIGH {
                    a64_try_orr_imm(b, 1, r, a.src, low_base);
                } else {
                    a64_mov_reg(b, 1, r, a.src);
                }
            } else {
                a64_patch_cbz(a.site, lo);
                emit_guard_full(b, r);
            }
            emit_b_to(b, a.back);
            fpbmap_note(b, lo, entry, a.idx);
        }
    }
    G_N_GARM.store(0, Relaxed);
}

/// Port of C `emit_ordered_slow_arms` (src/jit.c:23656): the misaligned arms of the block's ordered accesses, and the
/// map from each arm's words to its instruction.
///
/// # Safety
///
/// `b` a valid emission buffer in `blk`, which starts at `entry`; under the JIT lock.
pub(super) unsafe fn emit_ordered_slow_arms(b: *mut A64Buf, blk: *mut JitBlock, entry: *const u32) {
    let n_oslow = G_N_OSLOW.load(Relaxed);
    let n_fpb = G_N_FPBMAP.load(Relaxed);
    if n_oslow <= 0 && n_fpb <= 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let map = libc::malloc((n_oslow + n_fpb) as usize * size_of::<JitOslowMap>()).cast::<JitOslowMap>();
        (*blk).oslow = map;
        (*blk).n_oslow = 0;
        if !map.is_null() {
            core::ptr::copy_nonoverlapping(G_FPBMAP.get().cast::<JitOslowMap>(), map, n_fpb as usize);
            (*blk).n_oslow = n_fpb;
        }
        G_N_FPBMAP.store(0, Relaxed);
        for i in 0..n_oslow as usize {
            let o = (&*G_OSLOW.get())[i];
            let lo = a64_label(b);
            a64_patch_bcond(o.bne, lo);
            let (s0, s1) = misaligned_scratch(&o);
            a64_stp_pre(b, s0, s1, 31, -16);
            emit_misaligned_arm(b, &o);
            a64_ldp_post(b, s0, s1, 31, 16);
            emit_b_to(b, o.back);
            if !map.is_null() {
                let m = map.add((*blk).n_oslow as usize);
                (*m).lo = lo.cast_const().offset_from(entry) as u32;
                (*m).hi = a64_label(b).cast_const().offset_from(entry) as u32;
                (*m).idx = o.idx;
                (*blk).n_oslow += 1;
            }
        }
    }
    G_N_OSLOW.store(0, Relaxed);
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
pub(super) const DEP_SCAN: i32 = 12;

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
    i32::from(cached!(bool, getenv(c"OCERZ_NO_DEP_WIDE").is_none()))
}

/// Port of C `dep_tls_plain` (src/jit.c:23750).
pub(super) fn dep_tls_plain() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_NO_TLS_PLAIN").is_none()))
}

/// Port of C `dep_gpr` (src/jit.c:23756).
///
/// # Safety
///
/// `o` valid.
pub(super) unsafe fn dep_gpr(o: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    let o = unsafe { &*o };
    i32::from(u32::from(o.kind) == crate::decode::OPK_REG && o.reg & !15 == 0)
}

/// Port of C `dep_load_dest` (src/jit.c:23757): the register a plain-able load fills, -1 when the instruction is not
/// one.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn dep_load_dest(in_: *const X86Insn) -> i32 {
    use crate::cpu::{RSP, SEG_GS, SEG_NONE};
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*in_;
        match u32::from(x.op) {
            OP_MOV | OP_MOVZX | OP_MOVSX | OP_MOVSXD => {}
            OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR => {
                if dep_wide() == 0 {
                    return -1;
                }
            }
            _ => return -1,
        }
        if x.nops != 2 || x.mode32 != 0 || x.addrsize != 8 || x.lock != 0 || x.rep != 0 {
            return -1;
        }
        let seg = u32::from(x.seg);
        if seg != SEG_NONE && !(seg == SEG_GS && dep_wide() != 0 && dep_tls_plain() != 0) {
            return -1;
        }
        let (d, m) = (&x.ops[0], &x.ops[1]);
        if dep_gpr(d) == 0 || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return -1;
        }
        if u32::from(m.kind) != OPK_MEM || u32::from(d.reg & 15) == RSP {
            return -1;
        }
        i32::from(d.reg & 15)
    }
}

/// Port of C `dep_consumer_mem` (src/jit.c:23776): the operand an instruction loads, before any other access of its
/// own, as an acquire; null when it has none.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn dep_consumer_mem(in_: *const X86Insn) -> *const X86Operand {
    use crate::cpu::{RSP, SEG_NONE};
    use crate::decode::*;
    let none = core::ptr::null();
    // SAFETY: per the contract.
    unsafe {
        let x = &*in_;
        if x.mode32 != 0 || u32::from(x.seg) != SEG_NONE || x.addrsize != 8 || x.lock != 0 || x.rep != 0 {
            return none;
        }
        let (a, b) = (&x.ops[0], &x.ops[1]);
        let (a_gpr, b_gpr) = (dep_gpr(a) != 0, dep_gpr(b) != 0);
        let a_mem = u32::from(a.kind) == OPK_MEM;
        let b_mem = u32::from(b.kind) == OPK_MEM;
        let a_rsp = u32::from(a.reg & 15) == RSP;
        let wide = dep_wide() != 0;
        match u32::from(x.op) {
            OP_MOV | OP_MOVZX | OP_MOVSX | OP_MOVSXD => {
                if x.nops != 2 || !a_gpr || !b_mem || a_rsp {
                    return none;
                }
                if !wide && (a.high8 != 0 || (a.size != 4 && a.size != 8)) {
                    return none;
                }
                b
            }
            OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR => {
                if !wide || x.nops != 2 || !a_gpr || !b_mem || a_rsp {
                    return none;
                }
                b
            }
            OP_CMP | OP_TEST => {
                if !wide || x.nops != 2 {
                    return none;
                }
                if a_gpr && b_mem {
                    return b;
                }
                if a_mem && (b_gpr || u32::from(b.kind) == OPK_IMM) {
                    return a;
                }
                none
            }
            OP_CALL | OP_JMP => {
                if !wide || x.nops < 1 || !a_mem {
                    return none;
                }
                a
            }
            _ => none,
        }
    }
}

/// Port of C `dep_addr_from` (src/jit.c:23803): whether the address of `a` is computed from a register in the set `t`
/// and its load is not one left plain.
///
/// # Safety
///
/// `a` valid.
pub(super) unsafe fn dep_addr_from(a: *const X86Operand, t: u32) -> i32 {
    use crate::cpu::{REG_NONE, RSP};
    // SAFETY: per the contract.
    unsafe {
        let o = &*a;
        let (base, index) = (u32::from(o.base), u32::from(o.index));
        if o.riprel != 0 || (base != REG_NONE && base & 15 == RSP) || rbp_local(a) != 0 {
            return 0;
        }
        if dep_wide() == 0 && base == REG_NONE {
            return 0;
        }
        i32::from((base != REG_NONE && t >> (base & 15) & 1 != 0) || (index != REG_NONE && t >> (index & 15) & 1 != 0))
    }
}

/// Port of C `dep_reg_step` (src/jit.c:23818): one instruction between the load and the load it addresses, which may
/// only compute in registers: `*t` is the set of registers whose value is computed from what was loaded, and the run
/// ends (0) at anything else or when the set empties.  A register stays in the set only through an operation that
/// translated code really computes from it, so one that leaves a constant whatever its input takes it out: a mov of an
/// immediate, xor r, r, and r, 0.
///
/// # Safety
///
/// `in_` and `t` valid.
pub(super) unsafe fn dep_reg_step(in_: *const X86Insn, t: *mut u32) -> i32 {
    use crate::cpu::REG_NONE;
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*in_;
        let op = u32::from(x.op);
        match op {
            OP_MOV | OP_MOVZX | OP_MOVSX | OP_MOVSXD | OP_LEA | OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR | OP_CMP
            | OP_TEST | OP_INC | OP_DEC | OP_NEG | OP_NOT | OP_SHL | OP_SHR | OP_SAR | OP_IMUL => {}
            _ => return 0,
        }
        if op == OP_IMUL && x.nops < 2 {
            return 0;
        }
        if x.nops < 1 || dep_gpr(&x.ops[0]) == 0 || x.lock != 0 || x.rep != 0 {
            return 0;
        }
        let mut src = 0u32;
        for o in x.ops.iter().take(usize::from(x.nops)).skip(1) {
            if dep_gpr(o) != 0 {
                src |= 1 << (o.reg & 15);
            } else if u32::from(o.kind) == OPK_MEM && op == OP_LEA {
                if u32::from(o.base) != REG_NONE {
                    src |= 1 << (o.base & 15);
                }
                if u32::from(o.index) != REG_NONE {
                    src |= 1 << (o.index & 15);
                }
            } else if u32::from(o.kind) != OPK_IMM {
                return 0;
            }
        }
        let d = 1u32 << (x.ops[0].reg & 15);
        if dep_wide() == 0 {
            return i32::from(op == OP_CMP || op == OP_TEST || *t & d == 0);
        }
        let whole = x.ops[0].size >= 4;
        let from = *t & src != 0;
        let mut konst = false;
        let o1 = (x.nops > 1).then(|| &x.ops[1]);
        let imm_is = |v: u64| o1.is_some_and(|o| u32::from(o.kind) == OPK_IMM && o.imm == v);
        match op {
            OP_CMP | OP_TEST => return 1,
            OP_MOV | OP_MOVZX | OP_MOVSX | OP_MOVSXD | OP_LEA => {
                if whole && !from {
                    *t &= !d;
                }
            }
            OP_IMUL => {
                konst = x.nops == 3 && u32::from(x.ops[2].kind) == OPK_IMM && x.ops[2].imm == 0;
                if whole && (konst || (x.nops == 3 && !from)) {
                    *t &= !d;
                }
            }
            OP_XOR | OP_SUB => {
                konst = o1.is_some_and(|o| dep_gpr(o) != 0 && o.reg == x.ops[0].reg && o.high8 == x.ops[0].high8);
                if whole && konst {
                    *t &= !d;
                }
            }
            OP_AND => {
                konst = imm_is(0);
                if whole && konst {
                    *t &= !d;
                }
            }
            OP_OR => {
                konst = imm_is(u64::MAX);
                if whole && konst {
                    *t &= !d;
                }
            }
            _ => {}
        }
        if from && !konst {
            *t |= d;
        }
        i32::from(*t != 0)
    }
}

/// Port of C `dep_store_release` (src/jit.c:23886).
///
/// A store between the load and the load it addresses keeps the rule sound when the store is a release, as every
/// scalar store is in ordered memory but those through rsp: the release orders the plain load before it, as x86 has a
/// load before a later store.  A plain store, through rsp or of a vector, could pass the plain load, so it ends the run
/// as before.  An interpreter's op that pops its operand stack loads the stack pointer, stores it back moved and then
/// loads through it.  OCERZ_NO_DEP_STORE=1 ends the run at any store.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn dep_store_release(in_: *const X86Insn) -> i32 {
    use crate::cpu::{REG_NONE, RSP, SEG_NONE};
    use crate::decode::{OP_MOV, OPK_IMM, OPK_MEM, OPK_REG};
    if cached!(bool, getenv(c"OCERZ_NO_DEP_STORE").is_some()) {
        return 0;
    }
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    if u32::from(x.op) != OP_MOV
        || x.nops != 2
        || x.lock != 0
        || x.rep != 0
        || x.mode32 != 0
        || u32::from(x.seg) != SEG_NONE
        || x.addrsize != 8
    {
        return 0;
    }
    let (d, v) = (&x.ops[0], &x.ops[1]);
    if u32::from(d.kind) != OPK_MEM || !matches!(d.size, 1 | 2 | 4 | 8) {
        return 0;
    }
    let vk = u32::from(v.kind);
    if vk != OPK_REG && vk != OPK_IMM {
        return 0;
    }
    if vk == OPK_REG && v.reg & !15 != 0 {
        return 0;
    }
    let (base, index) = (u32::from(d.base), u32::from(d.index));
    if index != REG_NONE && index & 15 == RSP {
        return 0;
    }
    i32::from(d.riprel != 0 || (base != REG_NONE && base & 15 != RSP))
}

/// Port of C `dep_plain_mark` (src/jit.c:23907).
///
/// In ordered memory, every scalar load is an acquire (ldapr), so that no later access passes it, as x86 requires.
/// The acquire itself is cheap; what it costs is what the processor does ahead of time for a plain load and not for it
/// (a store and a load of one slot take 4 cycles plain and 7 to 8 ordered, a load that returns the same value again 1
/// and 3, on an M5), and an interpreter's dispatch is such loads: Wine's JScript ran 16% faster with every load plain.
/// But arm64 already orders a load before any later load whose address is computed from what it loaded.  So a load
/// whose next memory access is such a load can be a plain ldr: that next load cannot pass it, and is itself an
/// acquire, or plain by the same rule, so nothing later passes either.  The last load of every chain stays an acquire.
/// p = next\[p\], obj->a->b and a vtable's function pointer are such chains.
///
/// The address may be computed from the loaded value through register arithmetic ([`dep_reg_step`] follows which
/// registers carry it: an index scaled by lea, a sign extension, an add of a table's base), and the next access may be
/// any scalar load of the integer forms: a mov, an and, or, xor, add, sub, cmp or test with a memory source, or the
/// target of an indirect call or jump.  Each of those is an acquire in translated code and in the interpreter, which a
/// vector load, a load through rsp and a frame local are not.  A release store may come between
/// ([`dep_store_release`]).  The load itself may be a mov or an arithmetic instruction with a memory source, whose
/// result carries what it loaded.
///
/// A load through gs is plain as well: gs addresses the thread's own block, the pthread TSD on macOS and the TEB in
/// Windows code, as rsp addresses its own stack, and Windows code reads the TEB constantly (OCERZ_NO_TLS_PLAIN=1
/// orders them).
///
/// OCERZ_NO_DEP_PLAIN=1 turns all of it off, OCERZ_NO_DEP_WIDE=1 keeps the first form of the rule (a mov whose
/// register the next mov addresses through, unchanged), and OCERZ_DEP_PLAIN_LOG=1 names each load made plain, and the
/// load that orders it, as it is translated.  The rule stands on that second load being an acquire, which is the
/// emitters' business and not this analysis's, so OCERZ_DEP_PLAIN_CHECK=1 looks for one in the code each block was
/// given and reports a plain load that has none after it ([`dep_plain_check`]; tests/run_dynamic_tests.sh runs it).
///
/// # Safety
///
/// `insns` holds the block's `n` instructions; under the JIT lock.
pub(super) unsafe fn dep_plain_mark(insns: *const X86Insn, n: i32) {
    let off = cached!(bool, getenv(c"OCERZ_NO_DEP_PLAIN").is_some());
    let log = cached!(bool, getenv(c"OCERZ_DEP_PLAIN_LOG").is_some());
    // SAFETY: per the contract.
    unsafe {
        let plain = &mut *G_DEP_PLAIN.get();
        let by = &mut *G_DEP_BY.get();
        let slow = &mut *G_DEP_SLOW.get();
        let at = &mut *G_DEP_AT.get();
        for i in 0..n as usize {
            plain[i] = 0;
            by[i] = -1;
            slow[i] = 0;
            at[i] = core::ptr::null();
        }
        if off || G_PLAIN_MEM.load(Relaxed) != 0 || hw_tso_ordered() != 0 {
            return;
        }
        let scan = if dep_wide() != 0 { DEP_SCAN } else { 8 };
        for i in 0..n {
            let x = &*insns.add(i as usize);
            let r = dep_load_dest(x);
            if r < 0 {
                continue;
            }
            if u32::from(x.seg) != crate::cpu::SEG_NONE {
                plain[i as usize] = 1;
                if log {
                    diag!("ocerz: DEP_PLAIN {} tls\n", Hx(x.rip));
                }
                continue;
            }
            let mut t = 1u32 << r;
            let mut j = i + 1;
            while j < n && j <= i + scan {
                let m = insns.add(j as usize);
                let a = dep_consumer_mem(m);
                if !a.is_null() {
                    plain[i as usize] = dep_addr_from(a, t) as u8;
                    if plain[i as usize] != 0 {
                        by[i as usize] = j as i16;
                        if log {
                            diag!("ocerz: DEP_PLAIN {} by {}\n", Hx(x.rip), Hx((*m).rip));
                        }
                    }
                    break;
                }
                if dep_store_release(m) == 0 && dep_reg_step(m, &raw mut t) == 0 {
                    break;
                }
                j += 1;
            }
        }
    }
}

/// Port of C `a64_is_acquire_load` (src/jit.c:23939): ldapr, ldapur and ldapurs, or ldar.
pub(super) fn a64_is_acquire_load(w: u32) -> i32 {
    i32::from(
        w & 0x3fff_fc00 == 0x38bf_c000
            || (w & 0x3f20_0c00 == 0x1900_0000 && (w >> 22) & 3 != 0)
            || w & 0x3fff_fc00 == 0x08df_fc00,
    )
}

/// Port of C `dep_plain_check` (src/jit.c:23954): OCERZ_DEP_PLAIN_CHECK=1, after a block's instructions are
/// translated: every load [`dep_plain_mark`] left plain for a later one must have an acquire load in the code from its
/// own translation to the end of that later instruction's, unless the later one went to the interpreter, whose loads
/// are acquires, or is plain by the rule itself and so checked in its turn.  `G_DEP_AT` holds where each instruction's
/// translation starts, null for one translated with the instruction before it.
///
/// # Safety
///
/// `insns` holds the block's `n` instructions and `end` is the end of their code; under the JIT lock.
pub(super) unsafe fn dep_plain_check(insns: *const X86Insn, n: i32, end: *const u32) {
    // SAFETY: per the contract.
    unsafe {
        let at = &mut *G_DEP_AT.get();
        let plain = &*G_DEP_PLAIN.get();
        let by = &*G_DEP_BY.get();
        let slow = &*G_DEP_SLOW.get();
        let n = n as usize;
        at[n] = end;
        for h in 0..n {
            let j = by[h];
            if plain[h] == 0 || j < 0 {
                continue;
            }
            let j = j as usize;
            if slow[j] != 0 || plain[j] != 0 {
                continue;
            }
            let mut hs = h;
            let mut je = j + 1;
            while hs > 0 && at[hs].is_null() {
                hs -= 1;
            }
            while je < n && at[je].is_null() {
                je += 1;
            }
            let mut w = at[hs];
            let mut found = false;
            while !w.is_null() && w < at[je] && !found {
                found = a64_is_acquire_load(*w) != 0;
                w = w.add(1);
            }
            if found {
                continue;
            }
            let mut hb = [0 as c_char; 96];
            let mut cb = [0 as c_char; 96];
            let (hi, ci) = (insns.add(h), insns.add(j));
            crate::decode::format_insn(hi, hb.as_mut_ptr(), hb.len());
            crate::decode::format_insn(ci, cb.as_mut_ptr(), cb.len());
            diag!(
                "ocerz: DEP_PLAIN_CHECK {} {} is plain and {} {} is no acquire\n",
                Hx((*hi).rip),
                core::ffi::CStr::from_ptr(hb.as_ptr()).to_string_lossy(),
                Hx((*ci).rip),
                core::ffi::CStr::from_ptr(cb.as_ptr()).to_string_lossy()
            );
        }
    }
}

/// C `STACK_RUN_MAX` (src/jit.c:24036).
pub(super) const STACK_RUN_MAX: usize = 16;

/// Port of C `stack_pair_reg` (src/jit.c:24037).
///
/// A run of pushes, or of pops, of 64-bit registers: every access is relative to rsp as it was before the run, as stp,
/// ldp and single stores or loads at offsets, and rsp moves once, after them.  Each push or pop on its own moves rsp
/// with a pre- or post-indexed access, and each of those waits for the last one's write-back, so fib's four pushes and
/// four pops a call made a chain of eight; grouped, its calls take a third less time.
/// - rsp moves only after the accesses, so a fault restarts the run at its first instruction with nothing but loaded
///   registers changed, and loading those again gives the same values;
/// - a pop run stops before a register it already loads, since an ldp with equal destinations is unpredictable and the
///   later pop has to win;
/// - a push run is at most 16 deep, so its stores stay inside the 128-byte red zone below rsp until rsp covers them;
/// - the call-frame forms and the push/pop renames keep their instructions.
///
/// A push run may take one mov of rsp into a register, the push rbp / mov rbp, rsp / push prologue; the register is
/// written after the stores, from rsp less the pushes before the mov, and the run ends before a push of it.  In the
/// Wine layout the accesses go through rsp plus the stack delta.  OCERZ_NO_STACK_RUN=1 goes back to pairs in the Wine
/// layout only, and OCERZ_NO_STACK_PAIR=1 turns both off.
///
/// Both runs pair from the top, the rsp the push run started from, because that is the end an epilogue's pops share
/// with its prologue's pushes: the pops finish at the first register pushed, while where they start depends on whether
/// an alignment slot is popped or added away.  So a pop run of odd length loads its first register alone and pairs the
/// rest.  Pairing pops from rsp up, as they were, left fib's ldp of rbx and r14 straddling the stur of rbx and half the
/// stp of r14 and rbp: no single store covers that load, so it cannot be forwarded, and every return waited for both
/// stores to reach the cache before rbx came back.  That wait was the whole critical path of the call kernel:
/// fibn(42)-fibn(38) takes 12% less time on an M4 Pro (0.60 to 0.53 s on a busy machine, 0.57 to 0.51 on a quiet one),
/// where shaving the three rsp and rbp adjusts or the return path's null check off the same frame measured nothing.
/// Pairing the pushes from the bottom instead fixed fib's shape by 9% rather than 13% and made the frame that pops one
/// slot fewer than it pushed straddle instead.  An 8-byte load out of a 16-byte store forwards late as well (fib with
/// its pops split into single loads took 11% longer), so matching the pairs matters more than how many accesses there
/// are.  OCERZ_NO_STACK_RUN_MIRROR=1 pairs pop runs from rsp again.
///
/// A frame that ends in leave reads its slots another way: leave loads rbp alone, and the pops before it stop below
/// rbp's slot, or gcc's mov rbx, \[rbp-16\] restores read the slots one by one.  Paired from the top, push rbp / mov
/// rbp, rsp / push r14 / push rbx put rbp in the upper half of r14's stp, so leave read half a store and the ldp of
/// rbx and r14 straddled that stp and rbx's stur.  So when the code from a push rbp / mov rbp, rsp run to the first
/// ret, decoded straight on for at most 128 instructions, holds a leave, rbp is stored alone, and so is every
/// caller-saved register (the alignment push of rax that an add rsp, 8 skips), and the rest pair from the top between
/// them.  The pops need nothing new: one that stops before a leave pairs from the top of what it pops, which is where
/// the pushes after rbp's paired from.  A recursive fib with gcc's epilogues took 22% less time (lea rsp, \[rbp-16\];
/// pop; pop; leave) and 21% less (two mov restores; leave), going from 1.18 and 1.20 times Rosetta to 0.92 and 0.88.
/// A frame that pops rbp keeps its pairs: rbp alone there moves rbx into r14's pair, and that fib took 6% longer, so on
/// the critical path a 16-byte forward costs more than an 8-byte one.  The scan added nothing measurable to
/// translating 3,000 blocks of the shared cache.  OCERZ_NO_STACK_RUN_LEAVE=1 pairs these frames as any other.
///
/// Returns the host register of a 64-bit push or pop (`op`) of a pinned register, -1 otherwise.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn stack_pair_reg(in_: *const X86Insn, op: i32) -> i32 {
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    let o = &x.ops[0];
    if i32::from(x.op) != op
        || x.mode32 != 0
        || x.opsize != 8
        || u32::from(x.seg) != crate::cpu::SEG_NONE
        || x.nops != 1
    {
        return -1;
    }
    if u32::from(o.kind) != crate::decode::OPK_REG
        || o.high8 != 0
        || o.size != 8
        || u32::from(o.reg & 15) == crate::cpu::RSP
    {
        return -1;
    }
    let s = pin_slot(u32::from(o.reg));
    if s < 0 { -1 } else { pin_hreg(s) }
}

/// Port of C `stack_run_rsp_mov` (src/jit.c:24045): the host register a mov of rsp writes, -1 when it is not one.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn stack_run_rsp_mov(in_: *const X86Insn) -> i32 {
    use crate::cpu::{RSP, SEG_NONE};
    use crate::decode::{OP_MOV, OPK_REG};
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    let (d, s) = (&x.ops[0], &x.ops[1]);
    if u32::from(x.op) != OP_MOV || x.mode32 != 0 || x.opsize != 8 || u32::from(x.seg) != SEG_NONE || x.nops != 2 {
        return -1;
    }
    if u32::from(d.kind) != OPK_REG || d.high8 != 0 || d.size != 8 || u32::from(d.reg & 15) == RSP {
        return -1;
    }
    if u32::from(s.kind) != OPK_REG || s.high8 != 0 || s.size != 8 || u32::from(s.reg & 15) != RSP {
        return -1;
    }
    let ds = pin_slot(u32::from(d.reg));
    if ds < 0 { -1 } else { pin_hreg(ds) }
}

/// Port of C `frame_leaves` (src/jit.c:24054): whether the code from `rip` reaches a leave before a ret.
pub(super) fn frame_leaves(rip: u64) -> i32 {
    // set outside the guarded closure: a fault part way keeps what was found
    let leaves = AtomicI32::new(0);
    // SAFETY: a fault while decoding comes back here; the closure holds nothing to unwind.
    unsafe {
        decode_guarded(|| {
            let mut insn = X86Insn::default();
            let mut pc = rip;
            for _ in 0..128 {
                if jit_decode(pc, &raw mut insn, 0) != crate::types::OK || u32::from(insn.op) == crate::decode::OP_RET {
                    break;
                }
                if u32::from(insn.op) == crate::decode::OP_LEAVE {
                    leaves.store(1, Relaxed);
                    break;
                }
                pc += u64::from(insn.len);
            }
        });
    }
    leaves.load(Relaxed)
}

/// Port of C `stack_run_alone` (src/jit.c:24076): a register a frame with a leave stores alone.
pub(super) fn stack_run_alone(g: i32) -> i32 {
    use crate::cpu::{R8, R11, RAX, RBP, RCX, RDX};
    let g = g as u32;
    i32::from(g == RBP || g == RAX || g == RCX || g == RDX || (R8..=R11).contains(&g))
}

/// Port of C `emit_stack_run` (src/jit.c:24081): the run of pushes or pops starting at instruction `i`; returns how
/// many it covers, 0 when there is no run.
///
/// # Safety
///
/// `b` a valid emission buffer, `insns` the block's `n` instructions; under the JIT lock.
pub(super) unsafe fn emit_stack_run(b: *mut A64Buf, insns: *const X86Insn, i: i32, n: i32) -> i32 {
    use crate::cpu::{RBP, RSP};
    use crate::decode::{OP_POP, OP_PUSH};
    let runs = cached!(bool, getenv(c"OCERZ_NO_STACK_RUN").is_none());
    if stack_plain_access_ok() == 0 || env_set!(c"OCERZ_NO_STACK_PAIR") {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let op = u32::from((*insns.add(i as usize)).op);
        if op != OP_PUSH && op != OP_POP {
            return 0;
        }
        let push = op == OP_PUSH;
        let Some(direct) = stack_run_direct(runs) else { return 0 };
        if push && mem_native_store_ok() == 0 {
            return 0;
        }
        let max = if runs { STACK_RUN_MAX } else { 2 };
        let mut regs = [0i32; STACK_RUN_MAX];
        let mut gregs = [0i32; STACK_RUN_MAX];
        let mut k = 0;
        let mut last = i;
        // where the mov of rsp sits in the run: after how many pushes, into which register, which instruction
        let (mut mov_at, mut mov_hd, mut mov_idx) = (None, -1, -1);
        let mut j = i;
        while j < n && k < max {
            if (j > i && (&*G_MOV_SKIP.get())[j as usize] != 0)
                || (&*G_IC_KIND.get())[j as usize] != 0
                || (&*G_PROMO_REG.get())[j as usize] != 0
            {
                break;
            }
            let at = insns.add(j as usize);
            if push && runs && k > 0 && mov_at.is_none() {
                let hd = stack_run_rsp_mov(at);
                if hd >= 0 {
                    mov_at = Some(k as i32);
                    mov_hd = hd;
                    mov_idx = j;
                    j += 1;
                    continue;
                }
            }
            let r = stack_pair_reg(at, op as i32);
            if r < 0 || r == mov_hd || (!push && regs[..k].contains(&r)) {
                break;
            }
            gregs[k] = i32::from((*at).ops[0].reg & 15);
            regs[k] = r;
            k += 1;
            last = j;
            j += 1;
        }
        if mov_idx > last {
            mov_at = None;
        }
        if k < 2 {
            return 0;
        }
        let nomirror = cached!(bool, getenv(c"OCERZ_NO_STACK_RUN_MIRROR").is_some());
        let noleave = cached!(bool, getenv(c"OCERZ_NO_STACK_RUN_LEAVE").is_some());
        let end = &*insns.add(last as usize);
        let seg = !noleave
            && push
            && mov_at == Some(1)
            && gregs[0] == RBP as i32
            && mov_hd == regs[0]
            && frame_leaves(end.rip + u64::from(end.len)) != 0;
        let mut alone = [false; STACK_RUN_MAX];
        // lo[j]: j and j + 1 are one pair
        let mut lo = [false; STACK_RUN_MAX];
        if seg {
            for j in 0..k {
                alone[j] = stack_run_alone(gregs[j]) != 0;
            }
        }
        if push || nomirror {
            let mut j = 0;
            while j + 1 < k {
                if !alone[j] && !alone[j + 1] {
                    lo[j] = true;
                    j += 1;
                }
                j += 1;
            }
        } else {
            let mut j = k as i32 - 1;
            while j > 0 {
                lo[j as usize - 1] = true;
                j -= 2;
            }
        }
        let hs = pin_hreg(pin_slot(RSP));
        let count = k as i32;
        if G_LAZY_END.load(Relaxed) >= 0 {
            let at = G_RSP_PEND.load(Relaxed);
            let mut j = 0;
            while j < k {
                let ji = j as i32;
                if push {
                    if lo[j] {
                        a64_stp_off(b, regs[j + 1], regs[j], hs, at - 8 * (ji + 2));
                    } else {
                        a64_stur(b, 8, regs[j], hs, at - 8 * (ji + 1));
                    }
                } else if lo[j] {
                    a64_ldp_off(b, regs[j], regs[j + 1], hs, at + 8 * ji);
                } else {
                    a64_ldur(b, 8, regs[j], hs, at + 8 * ji);
                }
                j += 1 + usize::from(lo[j]);
            }
            if let Some(mov_at) = mov_at {
                emit_add_simm(b, mov_hd, hs, at - 8 * mov_at);
                if jgb_zero() == 0 {
                    a64_sub_reg(b, 1, mov_hd, mov_hd, JGB, 0);
                }
            }
            G_RSP_PEND.fetch_add(if push { -8 * count } else { 8 * count }, Relaxed);
            mov_skip_range(i, last);
            return count;
        }
        let mut base = hs;
        if !direct {
            a64_add_reg(b, 1, JTA, hs, JGB, 0);
            base = JTA;
        }
        let mut j = 0;
        while j < k {
            let ji = j as i32;
            if push {
                if lo[j] {
                    a64_stp_off(b, regs[j + 1], regs[j], base, -8 * (ji + 2));
                } else {
                    a64_stur(b, 8, regs[j], base, -8 * (ji + 1));
                }
            } else if lo[j] {
                a64_ldp_off(b, regs[j], regs[j + 1], base, 8 * ji);
            } else {
                a64_ldr(b, 8, regs[j], base, 8 * ji as u32);
            }
            j += 1 + usize::from(lo[j]);
        }
        if push {
            if let Some(mov_at) = mov_at {
                a64_sub_imm(b, 1, mov_hd, hs, 8 * mov_at as u32);
                if direct && jgb_zero() == 0 {
                    a64_sub_reg(b, 1, mov_hd, mov_hd, JGB, 0);
                }
            }
            a64_sub_imm(b, 1, hs, hs, 8 * count as u32);
        } else {
            a64_add_imm(b, 1, hs, hs, 8 * count as u32);
        }
        mov_skip_range(i, last);
        count
    }
}

/// Port of C `emit_add_rsp_pops` (src/jit.c:24196): add rsp, N right before a run of pops, as an epilogue drops its
/// locals and restores the registers it saved: the pops load N bytes above rsp, paired as a run of pops pairs them
/// (from the top), and rsp moves once, after them, by N plus the pops.  That was an add, the loads and a second add,
/// each load waiting for the first add.  A fault in a load restarts at the add with only loaded registers changed.
/// Only when nothing reads the add's flags, and only where [`emit_stack_run`] itself would pair the pops.
/// OCERZ_NO_EPI_FOLD=1 turns it off.
///
/// # Safety
///
/// As [`emit_stack_run`].
pub(super) unsafe fn emit_add_rsp_pops(b: *mut A64Buf, insns: *const X86Insn, i: i32, n: i32) -> i32 {
    use crate::cpu::{RSP, SEG_NONE};
    use crate::decode::{OP_ADD, OP_POP, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let a = &*insns.add(i as usize);
        let (d, v) = (&a.ops[0], &a.ops[1]);
        if u32::from(a.op) != OP_ADD || a.mode32 != 0 || a.opsize != 8 || u32::from(a.seg) != SEG_NONE || a.nops != 2 {
            return 0;
        }
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || d.size != 8 || u32::from(d.reg) != RSP {
            return 0;
        }
        if u32::from(v.kind) != OPK_IMM {
            return 0;
        }
        let imm = v.imm as i64;
        if imm <= 0 || imm > 240 || imm & 7 != 0 {
            return 0;
        }
        if env_set!(c"OCERZ_NO_EPI_FOLD") || getenv(c"OCERZ_NO_STACK_RUN").is_some() || env_set!(c"OCERZ_NO_STACK_PAIR")
        {
            return 0;
        }
        if stack_plain_access_ok() == 0
            || G_LAZY_END.load(Relaxed) >= 0
            || G_RSP_LAG.load(Relaxed) != 0
            || (&*G_IC_KIND.get())[i as usize] != 0
            || (&*G_PROMO_REG.get())[i as usize] != 0
        {
            return 0;
        }
        let Some(direct) = stack_run_direct(true) else { return 0 };
        let mut regs = [0i32; STACK_RUN_MAX];
        let mut k = 0;
        let mut last = i;
        let mut j = i + 1;
        while j < n && k < STACK_RUN_MAX {
            if stack_run_taken(j) {
                break;
            }
            let r = stack_pair_reg(insns.add(j as usize), OP_POP as i32);
            if r < 0 || regs[..k].contains(&r) {
                break;
            }
            regs[k] = r;
            k += 1;
            last = j;
            j += 1;
        }
        if k < 1 {
            return 0;
        }
        let mut lo = [false; STACK_RUN_MAX];
        if getenv(c"OCERZ_NO_STACK_RUN_MIRROR").is_some() {
            let mut j = 0;
            while j + 1 < k {
                lo[j] = true;
                j += 2;
            }
        } else {
            let mut j = k as i32 - 1;
            while j > 0 {
                lo[j as usize - 1] = true;
                j -= 2;
            }
        }
        let hs = pin_hreg(pin_slot(RSP));
        let mut base = hs;
        if !direct {
            a64_add_reg(b, 1, JTA, hs, JGB, 0);
            base = JTA;
        }
        let mut j = 0;
        while j < k {
            let off = imm as i32 + 8 * j as i32;
            if lo[j] {
                a64_ldp_off(b, regs[j], regs[j + 1], base, off);
            } else {
                a64_ldr(b, 8, regs[j], base, off as u32);
            }
            j += 1 + usize::from(lo[j]);
        }
        a64_add_imm(b, 1, hs, hs, (imm + 8 * k as i64) as u32);
        mov_skip_range(i, last);
    }
    1
}

/// Port of C `low_splice_ok` (src/jit.c:24245).
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn low_splice_ok(insn: *const X86Insn) -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_LOW_SPLICE").is_some());
    // SAFETY: per the contract.
    let mode32 = unsafe { (*insn).mode32 };
    i32::from(
        !off && mode32 == 0
            && G_PIN_CLASS.load(Relaxed) == 3
            && pin_slot(crate::cpu::RSP) >= 0
            && rsp_is_ptr() != 0
            && mem_native_store_ok() != 0,
    )
}

/// Port of C `rsp_run_member` (src/jit.c:24252).
///
/// # Safety
///
/// `insns` holds `n` instructions.
pub(super) unsafe fn rsp_run_member(insns: *const X86Insn, j: i32, n: i32, fast3: i32) -> i32 {
    if j >= n {
        return 0;
    }
    // SAFETY: per the contract.
    let pop = unsafe { u32::from((*insns.add(j as usize)).op) } == crate::decode::OP_POP;
    // SAFETY: the translator's tables, under the JIT lock.
    let (promo, ic) = unsafe { ((&*G_PROMO_REG.get())[j as usize], (&*G_IC_KIND.get())[j as usize]) };
    i32::from((promo != 0 && pop) || (ic == 3 && fast3 != 0))
}

/// Port of C `lazy_rsp_mov` (src/jit.c:24259): a mov of rsp into a 64-bit register.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn lazy_rsp_mov(in_: *const X86Insn) -> i32 {
    use crate::cpu::{RSP, SEG_NONE};
    use crate::decode::{OP_MOV, OPK_REG};
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    let (d, s) = (&x.ops[0], &x.ops[1]);
    i32::from(
        u32::from(x.op) == OP_MOV
            && x.mode32 == 0
            && x.nops == 2
            && u32::from(x.seg) == SEG_NONE
            && u32::from(d.kind) == OPK_REG
            && d.high8 == 0
            && d.size == 8
            && u32::from(d.reg) != RSP
            && u32::from(s.kind) == OPK_REG
            && s.high8 == 0
            && s.size == 8
            && u32::from(s.reg) == RSP,
    )
}

/// Port of C `lazy_names_rsp` (src/jit.c:24266).
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn lazy_names_rsp(in_: *const X86Insn) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    i32::from(x.ops.iter().take(usize::from(x.nops)).any(|o| {
        (u32::from(o.kind) == OPK_REG && u32::from(o.reg) == RSP)
            || (u32::from(o.kind) == OPK_MEM && (u32::from(o.base) == RSP || u32::from(o.index) == RSP))
    }))
}

/// Port of C `lazy_rsp_scan` (src/jit.c:24282): a spliced call region whose rsp can stay behind: its accesses are the
/// region's own pushes and pops, every other rsp read is a mov of it into a 64-bit register, nested calls are spliced
/// with their pushes elided too, and the deepest offset fits an unscaled access.  A region inside one that stays behind
/// rides on it.  OCERZ_NO_LAZY_RSP=1 moves rsp at every step again.
///
/// # Safety
///
/// `insns` holds the block's `n` instructions; under the JIT lock.
pub(super) unsafe fn lazy_rsp_scan(insns: *const X86Insn, n: i32) {
    use crate::cpu::{RSP, SEG_NONE};
    use crate::decode::{OP_POP, OP_PUSH, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let root = &mut *G_LAZY_ROOT.get();
        root[..n as usize].fill(0);
        if env_set!(c"OCERZ_NO_LAZY_RSP") || stack_inline_enabled() == 0 {
            return;
        }
        let kinds = &*G_IC_KIND.get();
        let elided = &*G_IC_PUSHELIDE.get();
        let pair_rj = &*G_IC_PAIR_RJ.get();
        let mut ci = 0;
        while ci < n {
            let c = ci as usize;
            if kinds[c] != 1 || elided[c] == 0 || (*insns.add(c)).mode32 != 0 {
                ci += 1;
                continue;
            }
            let rj = pair_rj[c];
            if rj <= ci || rj >= n {
                ci += 1;
                continue;
            }
            let (mut pend, mut lo, mut ok) = (-8, -8, true);
            let mut m = ci + 1;
            while m < rj && ok {
                let at = insns.add(m as usize);
                let x = &*at;
                let kind = kinds[m as usize];
                let op = u32::from(x.op);
                if kind == 1 {
                    if elided[m as usize] == 0 {
                        ok = false;
                    }
                    pend -= 8;
                } else if kind == 3 {
                    pend += 8;
                } else if kind != 0 {
                    ok = false;
                } else if op == OP_PUSH || op == OP_POP {
                    let o = &x.ops[0];
                    if x.nops != 1 || x.opsize != 8 || u32::from(x.seg) != SEG_NONE || x.mode32 != 0 {
                        ok = false;
                    } else if u32::from(o.kind) == OPK_REG {
                        if o.high8 != 0 || o.size != 8 || u32::from(o.reg) == RSP {
                            ok = false;
                        }
                    } else if op != OP_PUSH || u32::from(o.kind) != OPK_IMM || o.size != 8 {
                        ok = false;
                    }
                    pend += if op == OP_PUSH { -8 } else { 8 };
                } else if lazy_rsp_mov(at) == 0 && lazy_names_rsp(at) != 0 {
                    ok = false;
                }
                lo = lo.min(pend);
                m += 1;
            }
            if ok && lo >= -240 {
                root[c] = 1;
                ci = rj;
            }
            ci += 1;
        }
    }
}

/// Port of C `lazy_rsp_start_ok` (src/jit.c:24309): rsp's register is a host pointer the accesses use as it is, and
/// every elided call inside can be recorded.
pub(super) fn lazy_rsp_start_ok(ci: i32) -> i32 {
    // SAFETY: the translator's tables, under the JIT lock.
    let (root, kinds, pair_rj) = unsafe { (&*G_LAZY_ROOT.get(), &*G_IC_KIND.get(), &*G_IC_PAIR_RJ.get()) };
    if root[ci as usize] == 0 || G_LAZY_END.load(Relaxed) >= 0 || G_RSP_LAG.load(Relaxed) != 0 {
        return 0;
    }
    if rsp_is_ptr() == 0 || (G_LOWSTACK.load(Relaxed) != 0 && G_LOWPTR.load(Relaxed) == 0) || mem_native_store_ok() == 0
    {
        return 0;
    }
    let calls = (ci..=pair_rj[ci as usize]).filter(|&m| kinds[m as usize] == 1).count() as i32;
    i32::from(G_N_PE_REAL.load(Relaxed) + calls <= PE_MAX)
}

/// Port of C `inline_calls_off` (src/jit.c:24317).
pub(super) fn inline_calls_off() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_NO_INLINE_CALL").is_some()))
}

/// Port of C `splice_callee` (src/jit.c:24323): appends the straight-line callee at `target` (and the callees it calls,
/// two deep) to `scratch`, marking the calls and returns; 0, with nothing added, when it is not one that can be
/// spliced.
///
/// # Safety
///
/// `scratch` holds `JIT_MAX_BLOCK_INSNS` instructions, `*vn` of them used; under the JIT lock, the decode guarded.
pub(super) unsafe fn splice_callee(
    target: u64,
    ret_rip: u64,
    self_rip: u64,
    scratch: *mut X86Insn,
    vn: *mut i32,
    depth: i32,
) -> i32 {
    use crate::decode::*;
    if inline_calls_off() != 0 || target == self_rip || depth > 2 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let start = *vn;
        let mut pc = target;
        for _ in 0..24 {
            if *vn + 2 >= JIT_MAX_BLOCK_INSNS as i32 {
                break;
            }
            let at = scratch.add(*vn as usize);
            if jit_decode(pc, at, 0) != crate::types::OK {
                break;
            }
            let x = &*at;
            let op = u32::from(x.op);
            if op == OP_RET {
                if x.nops != 0 {
                    break;
                }
                (&mut *G_IC_KIND.get())[*vn as usize] = 2;
                (&mut *G_IC_EXPECT.get())[*vn as usize] = ret_rip;
                *vn += 1;
                return 1;
            }
            let next = pc + u64::from(x.len);
            if op == OP_CALL && u32::from(x.ops[0].kind) == OPK_IMM && x.mode32 == 0 {
                let here = *vn as usize;
                (&mut *G_IC_KIND.get())[here] = 1;
                *vn += 1;
                if splice_callee(x.ops[0].imm, next, self_rip, scratch, vn, depth + 1) == 0 {
                    (&mut *G_IC_KIND.get())[here] = 0;
                    break;
                }
                pc = next;
                continue;
            }
            if is_terminator(op) != 0
                || matches!(op, OP_JCC | OP_SYSCALL | OP_FXSAVE | OP_FXRSTOR | OP_XSAVE | OP_XRSTOR)
            {
                break;
            }
            *vn += 1;
            pc = next;
        }
        for k in start..*vn {
            (&mut *G_IC_KIND.get())[k as usize] = 0;
        }
        *vn = start;
    }
    0
}

/// Port of C `ret_flags_live` (src/jit.c:24370).
pub(super) fn ret_flags_live() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_RET_FLAGS_LIVE").is_some()))
}

/// Port of C `ret_flags_live_at` (src/jit.c:24376): OCERZ_RETFL_LO/HI limit it to a range of rets, for bisection.
pub(super) fn ret_flags_live_at(rip: u64) -> i32 {
    let range = cached!(Option<(u64, u64)>, {
        let parse = |name| {
            // SAFETY: getenv's string is NUL-terminated.
            getenv(name).map(|v| unsafe { libc::strtoull(v.as_ptr(), core::ptr::null_mut(), 0) })
        };
        parse(c"OCERZ_RETFL_LO").zip(parse(c"OCERZ_RETFL_HI"))
    });
    match range {
        Some((lo, hi)) => i32::from(rip >= lo && rip < hi),
        None => ret_flags_live(),
    }
}

/// Port of C `jmp_reg_flags_dead` (src/jit.c:24403).
///
/// Flags at a jump-table jmp: movsxd rax, \[table+idx*4\]; add rax, table; jmp rax.  The add's flags come from working
/// out the target, so nothing at any of its targets can mean them, and SQLite's VM switch stored the add's record
/// before every opcode it dispatched.  Only that shape: a target worked out some other way may come with flags it
/// reads.  `objc_msgSend` ends in xor r11, r10; jmp r11 (the cached IMP is kept xored with the class), and what it
/// jumps to reads them: with them dead, Hearts of Iron IV's first forwarded message took the struct-return path and
/// treated its selector as the receiver.  Flags from a compare or test before such a jmp, or from any writer of some
/// other register, stay live, as they may be an answer.  OCERZ_NO_JMPREG_FLAGS_DEAD=1 keeps them all live.
///
/// # Safety
///
/// `insns` holds `n >= 1` instructions.
pub(super) unsafe fn jmp_reg_flags_dead(insns: *const X86Insn, n: i32) -> i32 {
    use crate::decode::{OP_ADD, OP_JMP, OP_MOVSXD, OPK_MEM, OPK_REG};
    let off = cached!(bool, getenv(c"OCERZ_NO_JMPREG_FLAGS_DEAD").is_some());
    // SAFETY: per the contract.
    unsafe {
        let t = &*insns.add(n as usize - 1);
        let to = &t.ops[0];
        if off || u32::from(t.op) != OP_JMP || u32::from(to.kind) != OPK_REG || to.high8 != 0 || t.mode32 != 0 {
            return 0;
        }
        let reg = u32::from(to.reg);
        for k in (0..n - 1).rev() {
            let at = insns.add(k as usize);
            let (mut def, mut uses) = (0, 0);
            crate::flags_live::flags_defuse(at, &raw mut def, &raw mut uses);
            if def & JIT_ARITH_FLAGS == 0 {
                continue;
            }
            if u32::from((*at).op) != OP_ADD
                || def & JIT_ARITH_FLAGS != JIT_ARITH_FLAGS
                || (*at).ops[0].size != 8
                || insn_writes_reg(at, reg) == 0
            {
                return 0;
            }
            for j in (0..k).rev() {
                let prev = insns.add(j as usize);
                if insn_writes_reg(prev, reg) != 0 {
                    return i32::from(u32::from((*prev).op) == OP_MOVSXD && u32::from((*prev).ops[1].kind) == OPK_MEM);
                }
            }
            return 0;
        }
    }
    0
}

/// Port of C `ret_flag_producer` (src/jit.c:24427): whether an instruction that writes the flags may be returning an
/// answer in them ([`ret_seam_live`]).
pub(super) fn ret_flag_producer(op: u32) -> i32 {
    use crate::decode::*;
    i32::from(matches!(
        op,
        OP_CMP | OP_TEST | OP_BT | OP_BTS | OP_BTR | OP_BTC | OP_CMPXCHG
    ))
}

/// Port of C `xlive_resolve` (src/jit.c:24444): settles `XLIVE_RETDEP` in liveness reaching the instruction at `upto`:
/// the last flag writer before it decides, as at a ret.  With no writer before it the mark stays, for the block before
/// to settle.
///
/// # Safety
///
/// `insns` holds `upto` instructions.
pub(super) unsafe fn xlive_resolve(live: u64, insns: *const X86Insn, upto: i32) -> u64 {
    if live & XLIVE_RETDEP == 0 {
        return live;
    }
    // SAFETY: per the contract.
    match unsafe { last_flag_writer(insns, upto) } {
        Some(op) => {
            (live & !XLIVE_RETDEP)
                | if ret_flag_producer(op) != 0 {
                    crate::flags_live::FL_ALL
                } else {
                    0
                }
        }
        None => live,
    }
}

/// Port of C `ret_seam_live` (src/jit.c:24457): the flags a ret hands its caller.
///
/// # Safety
///
/// `insns` holds `n` instructions.
pub(super) unsafe fn ret_seam_live(insns: *const X86Insn, n: i32) -> u64 {
    // SAFETY: per the contract.
    match unsafe { last_flag_writer(insns, n - 1) } {
        Some(op) if ret_flag_producer(op) == 0 => 0,
        _ => crate::flags_live::FL_ALL,
    }
}

/// Port of C `compact_block` (src/jit.c:24478): once translated, a block keeps only the instructions its slow paths and
/// fault recipes need, and a short reference for each of the rest.
///
/// # Safety
///
/// `blk` the block just translated; under the JIT lock.
pub(super) unsafe fn compact_block(blk: *mut JitBlock) {
    // SAFETY: per the contract.
    unsafe {
        let n = (*blk).n_insns;
        let keep = G_KEEP.load(Relaxed);
        if (*blk).code.is_none()
            || (*blk).insns.is_null()
            || G_NO_COMPACT.load(Relaxed) != 0
            || G_CUR_BLK.load(Relaxed) != blk
            || G_KEEP_N.load(Relaxed) != n
            || keep.is_null()
            || env_set!(c"OCERZ_NO_COMPACT")
        {
            return;
        }
        let n = n as usize;
        let keep = core::slice::from_raw_parts_mut(keep, n);
        if !(*blk).fault_flags.is_null() {
            for i in 0..n {
                let r = &*(*blk).fault_flags.add(i);
                if r.kind == JFF_NONE {
                    continue;
                }
                let p = usize::from(r.producer);
                if p < n {
                    keep[p] = 1;
                }
                if r.kind == JFF_ADD_INC_RESULT_SRC && p + 1 < n {
                    keep[p + 1] = 1;
                }
            }
        }
        let nk = keep.iter().filter(|&&k| k != 0).count();
        if nk > 65535 {
            return;
        }
        let refs = libc::malloc(n * size_of::<JitInsnRef>()).cast::<JitInsnRef>();
        let kept = if nk != 0 {
            libc::malloc(nk * size_of::<X86Insn>()).cast::<X86Insn>()
        } else {
            core::ptr::null_mut()
        };
        if refs.is_null() || (nk != 0 && kept.is_null()) {
            libc::free(refs.cast());
            libc::free(kept.cast());
            return;
        }
        let mut k = 0;
        for i in 0..n {
            let x = (*blk).insns.add(i);
            let r = refs.add(i);
            r.write(core::mem::zeroed());
            (*r).rip = (*x).rip;
            (*r).op = (*x).op;
            (*r).len = (*x).len;
            if keep[i] != 0 {
                kept.add(k).write(*x);
                k += 1;
                (*r).keep = k as u16;
            }
        }
        (*blk).iref = refs;
        (*blk).kept = kept;
        (*blk).n_kept = nk as u16;
        libc::free((*blk).insns.cast());
        (*blk).insns = core::ptr::null_mut();
    }
    G_PE_INSNS.store(core::ptr::null_mut(), Relaxed);
    G_CUR_INSNS.store(core::ptr::null_mut(), Relaxed);
    G_CUR_INSNS_N.store(0, Relaxed);
    G_CUR_BLK.store(core::ptr::null_mut(), Relaxed);
}

/// C `static uint32_t g_tc_pool_off` (src/jit.c:24510).
pub(super) static G_TC_POOL_OFF: AtomicU32 = AtomicU32::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_ok` (src/jit.c:24511).
pub(super) static G_TC_N_OK: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_bad` (src/jit.c:24511).
pub(super) static G_TC_N_BAD: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_pcrel` (src/jit.c:24511).
pub(super) static G_TC_N_PCREL: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_mism` (src/jit.c:24511).
pub(super) static G_TC_N_MISM: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_const` (src/jit.c:24511).
pub(super) static G_TC_N_CONST: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_full` (src/jit.c:24511).
pub(super) static G_TC_N_FULL: AtomicU64 = AtomicU64::new(0);

/// C `static int g_tc_log` (src/jit.c:24512).
pub(super) static G_TC_LOG: AtomicI32 = AtomicI32::new(-1);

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
pub(super) static G_TC_N_AHEAD: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_epis` (src/jit.c:24769).
pub(super) static G_TC_N_EPIS: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_words` (src/jit.c:24769).
pub(super) static G_TC_N_WORDS: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_prep` (src/jit.c:24769).
pub(super) static G_TC_N_PREP: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_pristine` (src/jit.c:24769).
pub(super) static G_TC_N_PRISTINE: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_inst` (src/jit.c:24769).
pub(super) static G_TC_N_INST: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_load` (src/jit.c:24770).
pub(super) static G_TC_N_LOAD: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_put` (src/jit.c:24770).
pub(super) static G_TC_N_PUT: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_stale` (src/jit.c:24770).
pub(super) static G_TC_N_STALE: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_rej` (src/jit.c:24770).
pub(super) static G_TC_N_REJ: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_vok` (src/jit.c:24770).
pub(super) static G_TC_N_VOK: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_vvar` (src/jit.c:24770).
pub(super) static G_TC_N_VVAR: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_vbad` (src/jit.c:24770).
pub(super) static G_TC_N_VBAD: AtomicU64 = AtomicU64::new(0);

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
pub(super) static G_TC_N_IFIND: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_iwarm` (src/jit.c:24772).
pub(super) static G_TC_N_IWARM: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_iahead` (src/jit.c:24772).
pub(super) static G_TC_N_IAHEAD: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_iload` (src/jit.c:24772).
pub(super) static G_TC_N_ILOAD: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_iput` (src/jit.c:24772).
pub(super) static G_TC_N_IPUT: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_ivok` (src/jit.c:24772).
pub(super) static G_TC_N_IVOK: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_ivvar` (src/jit.c:24772).
pub(super) static G_TC_N_IVVAR: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long)[7] g_tc_n_ibad` (src/jit.c:24772).
pub(super) static G_TC_N_IBAD: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

/// C `static _Atomic(unsigned long long) g_tc_n_sfind` (src/jit.c:24773).
pub(super) static G_TC_N_SFIND: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) g_tc_n_sload` (src/jit.c:24773).
pub(super) static G_TC_N_SLOAD: AtomicU64 = AtomicU64::new(0);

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

/// C `static int g_tc_slab` (src/jit.c:25800).
pub(super) static G_TC_SLAB: AtomicI32 = AtomicI32::new(-1);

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

/// C `static int g_tc_prep_on` (src/jit.c:25911).
pub(super) static G_TC_PREP_ON: AtomicI32 = AtomicI32::new(-1);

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

/// C `VENEER_REACH`: how far a veneer pool may be from the branch that uses it.
const VENEER_REACH: isize = 120 << 20;

/// Notes a patched word for the chain batch's one flush, or flushes it now.
///
/// # Safety
///
/// `site` in the code arena; under the JIT lock.
unsafe fn chain_note_patched(site: *mut u32) {
    let n = G_CHAIN_NPATCHED.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if (n as usize) < CHAIN_BATCH_MAX {
            (&mut *G_CHAIN_PATCHED.get())[n as usize] = site;
            G_CHAIN_NPATCHED.store(n + 1, Relaxed);
        } else {
            crate::a64emit::icache_invalidate(site, 4);
        }
    }
}

/// `POOL_REFILL` new items chained into a free list, or null.
///
/// # Safety
///
/// `next` gives a valid pointer to an item's link.
unsafe fn pool_refill<T>(next: impl Fn(*mut T) -> *mut *mut T) -> *mut T {
    // SAFETY: per the contract; the items are never freed, only recycled.
    unsafe {
        let v = libc::malloc(POOL_REFILL * size_of::<T>()).cast::<T>();
        if v.is_null() {
            return v;
        }
        for i in 0..POOL_REFILL - 1 {
            *next(v.add(i)) = v.add(i + 1);
        }
        *next(v.add(POOL_REFILL - 1)) = core::ptr::null_mut();
        v
    }
}

/// Puts `e` in the pending bucket of its key.
///
/// # Safety
///
/// `e` from [`pend_new`] with `target_key` set; under the JIT lock.
unsafe fn pending_push(e: *mut PendingChain) {
    // SAFETY: per the contract.
    unsafe {
        let h = hash_key((*e).target_key) as usize & PEND_MASK;
        let bucket = &mut (&mut *G_PENDING.get())[h];
        (*e).next = *bucket;
        *bucket = e;
    }
}

/// The slots of a [`MarkSet`] `key` may be in.
///
/// # Safety
///
/// `m` valid for as long as the iterator.
unsafe fn mark_probe(m: *mut MarkSet, key: u64) -> impl Iterator<Item = &'static AtomicU64> {
    let first = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as usize & (LOWHOIST_N - 1);
    (0..LOWHOIST_N).map(move |k| {
        // SAFETY: per the contract; the table is only ever accessed atomically.
        unsafe { AtomicU64::from_ptr((&raw mut (*m).off).cast::<u64>().add((first + k) & (LOWHOIST_N - 1))) }
    })
}

/// Where the block's operands lie relative to each base the hoist may take.
struct LowSpans {
    cnt: [i32; 16],
    lo: [i64; 16],
    hi: [i64; 16],
    /// Bit 0: covered through the shared index; bit 1: by an index the operand checks itself.
    ix: [u8; 16],
    /// Per instruction and operand, the base register + 1.
    role: [[u8; 3]; JIT_MAX_BLOCK_INSNS as usize],
    /// Per instruction, the operands whose index is theirs to check.
    lse: [u8; JIT_MAX_BLOCK_INSNS as usize],
}

/// The hoist's two passes: the index and scale most operands share, which the block checks itself when three do; then
/// the spans, with that index's steps so far added in.  Every other indexed operand is left to check its own.
/// Returns (the spans, the shared index, its scale).
///
/// # Safety
///
/// `insns` holds `n <= JIT_MAX_BLOCK_INSNS` instructions.
unsafe fn low_hoist_spans(
    insns: *const X86Insn,
    n: i32,
    firstw: &[i32; 16],
    stepend: &[i32; 16],
    no_ix: bool,
    no_loose: bool,
) -> (Box<LowSpans>, i32, i32) {
    let mut s = Box::new(LowSpans {
        cnt: [0; 16],
        lo: [0; 16],
        hi: [0; 16],
        ix: [0; 16],
        role: [[0; 3]; JIT_MAX_BLOCK_INSNS as usize],
        lse: [0; JIT_MAX_BLOCK_INSNS as usize],
    });
    let mut ixn = [[0i32; 4]; 16];
    let mut bx = -1i32;
    let mut bs = 0i32;
    for pass in [false, true] {
        let mut stepped = 0i64;
        for i in 0..n {
            // SAFETY: per the contract.
            let x = unsafe { &*insns.add(i as usize) };
            for k in 0..usize::from(x.nops).min(3) {
                let m = &x.ops[k];
                let (mut rb, mut rx, mut steady) = (0, 0, 0);
                // SAFETY: per the contract.
                let covered = unsafe {
                    llh_roles(
                        insns,
                        n,
                        i,
                        m,
                        firstw.as_ptr(),
                        stepend.as_ptr(),
                        &raw mut rb,
                        &raw mut rx,
                        &raw mut steady,
                    )
                } != 0;
                if !covered || (rx >= 0 && no_ix) {
                    continue;
                }
                let scale = i32::from(m.scale & 3);
                if !pass {
                    if rx >= 0 && steady != 0 {
                        ixn[rx as usize][scale as usize] += 1;
                    }
                    continue;
                }
                let tight = rx >= 0 && steady != 0 && rx == bx && scale == bs;
                if rx >= 0 && !tight && no_loose {
                    continue;
                }
                let at = m.disp + if tight { stepped * (1 << bs) } else { 0 };
                let sz = if m.size != 0 { i64::from(m.size) } else { 64 };
                if at < -(1i64 << 30) || at > (1i64 << 30) {
                    continue;
                }
                let r = rb as usize;
                s.cnt[r] += 1;
                if rx >= 0 {
                    s.ix[r] |= if tight { 1 } else { 2 };
                }
                s.lo[r] = s.lo[r].min(at);
                s.hi[r] = s.hi[r].max(at + sz);
                s.role[i as usize][k] = rb as u8 + 1;
                if rx >= 0 && !tight {
                    s.lse[i as usize] |= 1 << k;
                }
            }
            let mut by = 0;
            // SAFETY: per the contract.
            if pass && bx >= 0 && unsafe { llh_step(x, bx as u32, &raw mut by) } != 0 {
                stepped += by;
            }
        }
        if !pass {
            // Two operands on the index already pay for its check each time round: two instructions, against two each
            // where they check it themselves.  7-Zip's LZ copy loop (mov [r14+rdx], bl; movzx ebx, [rdi+rdx];
            // inc rdx; jne) runs rdx up from below zero, so those per-operand checks failed on every access and each
            // one formed its address out of line; checked by the block, the first failure translates it in the wide
            // form, which takes an index of either sign.  OCERZ_LOW_HOIST_SHARE=<n> asks n operands (3 before).
            let share = cached!(i32, {
                getenv(c"OCERZ_LOW_HOIST_SHARE").map_or(2, |e| crate::util::atoi(e).max(1))
            });
            for x in 0..16 {
                for sc in 0..4 {
                    let best = if bx < 0 { 0 } else { ixn[bx as usize][bs as usize] };
                    if ixn[x][sc] > best {
                        bx = x as i32;
                        bs = sc as i32;
                    }
                }
            }
            if bx >= 0 && ixn[bx as usize][bs as usize] < share {
                bx = -1;
            }
        }
    }
    (s, bx, bs)
}

/// A bail branch that is a tbz or tbnz, noted for [`emit_low_hoist_bail`].
///
/// # Safety
///
/// Under the JIT lock.
unsafe fn llh_note_tb(site: *mut u32) {
    let n = G_N_LLH_BAIL_TB.load(Relaxed);
    // SAFETY: per the contract.
    unsafe { (&mut *G_LLH_BAIL_TB.get())[n as usize] = site };
    G_N_LLH_BAIL_TB.store(n + 1, Relaxed);
}

/// A bail branch that is a cbz or cbnz, noted for [`emit_low_hoist_bail`].
///
/// # Safety
///
/// Under the JIT lock.
unsafe fn llh_note_cb(site: *mut u32) {
    let n = G_N_LLH_BAIL_CB.load(Relaxed);
    // SAFETY: per the contract.
    unsafe { (&mut *G_LLH_BAIL_CB.get())[n as usize] = site };
    G_N_LLH_BAIL_CB.store(n + 1, Relaxed);
}

/// How often each register is a memory operand's base (or, unscaled, its index), and a displacement each base is used
/// with.
///
/// # Safety
///
/// `insns` holds `n` instructions.
unsafe fn hoist_counts(insns: *const X86Insn, n: i32) -> ([i32; 16], [i32; 16]) {
    use crate::cpu::{REG_NONE, RSP, SEG_NONE};
    let mut count = [0i32; 16];
    let mut aux = [0i32; 16];
    for i in 0..n {
        // SAFETY: per the contract.
        let x = unsafe { &*insns.add(i as usize) };
        if u32::from(x.seg) != SEG_NONE || x.addrsize != 8 {
            continue;
        }
        for mem in x.ops.iter().take(usize::from(x.nops)) {
            let (base, index) = (u32::from(mem.base), u32::from(mem.index));
            if u32::from(mem.kind) != crate::decode::OPK_MEM || mem.riprel != 0 || base == REG_NONE {
                continue;
            }
            if pin_slot(base) < 0 {
                continue;
            }
            let bb = (base & 15) as usize;
            count[bb] += 1;
            if index != REG_NONE
                && mem.scale & 3 == 0
                && pin_slot(index) >= 0
                && !(rsp_is_ptr() != 0 && (index == RSP || base == RSP))
            {
                count[(index & 15) as usize] += 1;
            }
            if G_PIN_CLASS.load(Relaxed) != 2
                && index != REG_NONE
                && mem.disp != 0
                && (-4095..=4095).contains(&mem.disp)
                && aux[bb] == 0
            {
                aux[bb] = mem.disp as i32;
            }
        }
    }
    (count, aux)
}

/// The index and scale the block uses most with base `best`, when two operands share it and it is not written before
/// its last use.
///
/// # Safety
///
/// `insns` holds `n` instructions.
unsafe fn hoist_aux_index(insns: *const X86Insn, n: i32, best: i32) -> Option<(i32, i32)> {
    use crate::cpu::{REG_NONE, RSP, SEG_NONE};
    let mut icnt = [[0i32; 4]; 16];
    let mut ilast = [[0i32; 4]; 16];
    for i in 0..n {
        // SAFETY: per the contract.
        let x = unsafe { &*insns.add(i as usize) };
        if u32::from(x.seg) != SEG_NONE || x.addrsize != 8 {
            continue;
        }
        for mem in x.ops.iter().take(usize::from(x.nops)) {
            let index = u32::from(mem.index);
            if u32::from(mem.kind) != crate::decode::OPK_MEM || mem.riprel != 0 || i32::from(mem.base) != best {
                continue;
            }
            if index == REG_NONE || pin_slot(index) < 0 {
                continue;
            }
            if rsp_is_ptr() != 0 && index == RSP {
                continue;
            }
            let (r, sc) = ((index & 15) as usize, usize::from(mem.scale & 3));
            icnt[r][sc] += 1;
            ilast[r][sc] = i;
        }
    }
    let (mut bi, mut bs, mut bc) = (-1, 0, 0);
    for r in 0..16 {
        for sc in 0..4 {
            if icnt[r][sc] > bc {
                bc = icnt[r][sc];
                bi = r as i32;
                bs = sc as i32;
            }
        }
    }
    if bi < 0 || bc < 2 || bi == best {
        return None;
    }
    let last = ilast[bi as usize][bs as usize];
    // SAFETY: per the contract.
    let written = (0..last).any(|i| unsafe { insn_may_write_gpr(insns.add(i as usize), bi as u32) } != 0);
    (!written).then_some((bi, bs))
}

/// `JIT_MAX_BLOCK_INSNS` as an index bound.
const MAX_INSNS: usize = JIT_MAX_BLOCK_INSNS as usize;

/// X87S gets PE and is stored: the tail's own store, as the instruction's may find nothing inline changed X87S.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_x87_set_pe(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        a64_try_orr_imm(b, 1, X87S, X87S, XS_PE);
        a64_str(b, 8, X87S, 20, X87_CTL_OFF);
    }
}

/// The guest address after a run's last instruction.
///
/// # Safety
///
/// `insns` holds more than `last` instructions.
unsafe fn x87_run_next(insns: *const X86Insn, last: i16) -> u64 {
    // SAFETY: per the contract.
    let li = unsafe { &*insns.add(last as usize) };
    (li.rip + u64::from(li.len)) & if li.mode32 != 0 { 0xffff_ffff } else { u64::MAX }
}

/// The two of JTF, JTT and JTU that hold neither the value nor the address of a misaligned access.
fn misaligned_scratch(o: &OrderedSlowPend) -> (i32, i32) {
    let mut free = [JTF, JTT, JTU].into_iter().filter(|&c| c != o.rv && c != o.ra);
    (free.next().unwrap_or(JTF), free.next().unwrap_or(JTT))
}

/// Notes that the arm from `lo` to here belongs to instruction `idx`.
///
/// # Safety
///
/// `lo` and `entry` in `b`'s buffer; under the JIT lock.
unsafe fn fpbmap_note(b: *mut A64Buf, lo: *const u32, entry: *const u32, idx: i32) {
    let n = G_N_FPBMAP.load(Relaxed);
    if n >= JIT_MAX_BLOCK_INSNS as i32 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let m = &mut (&mut *G_FPBMAP.get())[n as usize];
        m.lo = lo.offset_from(entry) as u32;
        m.hi = a64_label(b).cast_const().offset_from(entry) as u32;
        m.idx = idx;
    }
    G_N_FPBMAP.store(n + 1, Relaxed);
}

/// Whether the accesses of a run of pushes and pops can go through the stack as it is: `Some(direct)`, `direct` when
/// rsp's register needs no stack delta added.
fn stack_run_direct(runs: bool) -> Option<bool> {
    if G_LOWSTACK.load(Relaxed) != 0 {
        return Some(G_LOWPTR.load(Relaxed) != 0);
    }
    if !runs
        || G_PIN_CLASS.load(Relaxed) != 3
        || pin_slot(crate::cpu::RSP) < 0
        || jgb_usable() == 0
        || stack_guard_needed() != 0
    {
        return None;
    }
    Some(stack_identity() != 0 || rsp_is_ptr() != 0)
}

/// Marks instructions `from + 1 ..= to` as emitted with the one at `from`.
fn mov_skip_range(from: i32, to: i32) {
    // SAFETY: the translator's tables, under the JIT lock.
    let skip = unsafe { &mut *G_MOV_SKIP.get() };
    for m in from + 1..=to {
        skip[m as usize] = 1;
    }
}

/// Whether instruction `j` is already spoken for: emitted elsewhere, a call-region form, or a renamed push or pop.
fn stack_run_taken(j: i32) -> bool {
    let j = j as usize;
    // SAFETY: the translator's tables, under the JIT lock.
    unsafe { (&*G_MOV_SKIP.get())[j] != 0 || (&*G_IC_KIND.get())[j] != 0 || (&*G_PROMO_REG.get())[j] != 0 }
}

/// The last instruction before `upto` that writes the flags.
///
/// # Safety
///
/// `insns` holds `upto` instructions.
unsafe fn last_flag_writer(insns: *const X86Insn, upto: i32) -> Option<u32> {
    (0..upto).rev().find_map(|k| {
        let (mut def, mut uses) = (0, 0);
        // SAFETY: per the contract.
        unsafe {
            let at = insns.add(k as usize);
            crate::flags_live::flags_defuse(at, &raw mut def, &raw mut uses);
            (def & JIT_ARITH_FLAGS != 0).then(|| u32::from((*at).op))
        }
    })
}
