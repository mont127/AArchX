//! Lines 11288-16560 of the C file `src/jit.c`, part 3 of 6 of [`super`].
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

/// Port of C `fpb_v1` (src/jit.c:11288): OCERZ_FPB_V1=1 uses the first batching scheme.
pub(super) fn fpb_v1() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_FPB_V1").is_some()))
}

/// Port of C `fpb_scan` (src/jit.c:11294): the block's floating-point batches, by the scheme in use.
///
/// # Safety
///
/// `insns` and `bat` hold `n` entries; under the JIT lock.
pub(super) unsafe fn fpb_scan(insns: *const X86Insn, n: i32, bat: *mut i8) {
    // SAFETY: per the contract.
    unsafe {
        if fpb_v1() != 0 || G_XLAT_MODE32.load(Relaxed) != 0 {
            G_FPB_EXIT_MASK.store(0, Relaxed);
            G_FPB_EXIT_BATCH.store(-1, Relaxed);
            for i in 0..n {
                (*G_FPB_STCHK.get())[i as usize] = 0;
                (*G_FPB_STLANE.get())[i as usize] = 0;
                fpb_undo_clear(i);
            }
            G_FPB_V1_ACTIVE.store(1, Relaxed);
            fpb_scan_v1(insns, n, bat);
            G_FPB_V1_ACTIVE.store(0, Relaxed);
            return;
        }
        fpb_scan_v2(insns, n, bat);
    }
}

/// Port of C `unsafe_nocheckbr` (src/jit.c:11307): OCERZ_UNSAFE_NOCHECKBR=1 drops the batches' NaN branches.
pub(super) fn unsafe_nocheckbr() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_UNSAFE_NOCHECKBR").is_some()))
}

/// Port of C `fpb_replay_prelude` (src/jit.c:11314): a batch's registers as they were before it, to replay it.
///
/// # Safety
///
/// `b` a valid emission buffer, `fb` valid, `l0` and `l0_dbl` 16 entries.
pub(super) unsafe fn fpb_replay_prelude(b: *mut A64Buf, fb: *const FpBatch, l0: *const i8, l0_dbl: *const u8) {
    // SAFETY: per the contract.
    unsafe {
        let fb = &*fb;
        for r in 0..16u32 {
            if fb.ckpt_emit & (1 << r) != 0 {
                a64_ldr_v(b, 16, xmm_vreg(r), 20, FPCKPT_OFF + r * 16);
            }
        }
        for r in 0..16u32 {
            let lane = *l0.add(r as usize);
            if fb.dirty_open & !fb.written & !fb.ckpt_emit & (1 << r) != 0 && lane >= 0 {
                emit_lane_back(b, *l0_dbl.add(r as usize), xmm_vreg(r), i32::from(lane));
            }
        }
    }
}

/// Port of C `fpb_emit_check` (src/jit.c:11326): the NaN check at the end of a batch: the maximum of its unchecked
/// values compared with itself, branching to the replay when one is a NaN.
///
/// # Safety
///
/// `b` a valid emission buffer, `fb` valid; under the JIT lock.
pub(super) unsafe fn fpb_emit_check(b: *mut A64Buf, fb: *mut FpBatch) {
    // SAFETY: per the contract.
    unsafe {
        let fb = &mut *fb;
        let (mut have_f, mut have_d) = (false, false);
        fb.fcmp_vreg = -1;
        G_FCMP_SELF_IDX.store(-1, Relaxed);
        if fb.full | fb.s0 | fb.d0 == 0 {
            fb.site = core::ptr::null_mut();
            fb.back = core::ptr::null_mut();
            return;
        }
        let fullf = fb.full & !fb.dblonly;
        let fulld = fb.full & fb.dblonly;
        let mut dcur = -1;
        if fulld != 0 {
            let top = emit_vmax_all(b, fulld, 1, VX3, true);
            a64_fmaxp_d(b, VX3, top);
            dcur = VX3;
        }
        if fullf != 0 {
            let top = emit_vmax_all(b, fullf, 0, VX0, true);
            a64_fmaxv_4s(b, VX1, top);
            have_f = true;
        }
        if fb.s0 != 0 {
            let mut cur = if have_f { VX1 } else { -1 };
            for r in 0..16u32 {
                if fb.s0 & (1 << r) == 0 {
                    continue;
                }
                let v = l0_src2(b, r, 0);
                if cur < 0 {
                    cur = v;
                } else {
                    a64_fmax_s(b, 0, VX1, cur, v);
                    cur = VX1;
                }
            }
            if cur != VX1 {
                a64_fmax_s(b, 0, VX1, cur, cur);
            }
            have_f = true;
        }
        if fb.d0 != 0 || dcur >= 0 {
            let mut cur = dcur;
            for r in 0..16u32 {
                if fb.d0 & (1 << r) == 0 {
                    continue;
                }
                let v = l0_src2(b, r, 1);
                if cur < 0 {
                    cur = v;
                } else {
                    a64_fmax_s(b, 1, VX2, cur, v);
                    cur = VX2;
                }
            }
            a64_fcmp(b, 1, cur, cur);
            G_FCMP_SELF_VREG.store(cur, Relaxed);
            G_FCMP_SELF_IDX.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
            fb.fcmp_vreg = cur as i8;
            have_d = true;
        }
        if have_d && have_f && unsafe_nocheckbr() != 0 {
            fb.site = core::ptr::null_mut();
            fb.back = a64_label(b);
            fb.gain = 0;
            return;
        }
        let force = cached!(bool, getenv(c"OCERZ_FPB_FORCEREPLAY").is_some());
        let vs = if force { A64_AL } else { A64_VS } as i32;
        // the branch to the replay, unless the checks are dropped
        let branch = |b: *mut A64Buf| {
            if unsafe_nocheckbr() != 0 {
                return core::ptr::null_mut();
            }
            let site = a64_label(b);
            a64_bcond(b, vs, 0);
            site
        };
        if have_d && have_f {
            let dnan = a64_label(b);
            a64_bcond(b, vs, 0);
            a64_fcmp(b, 0, VX1, VX1);
            fb.site = a64_label(b);
            a64_bcond(b, vs, 0);
            let skip = a64_label(b);
            a64_b(b, 0);
            a64_patch_bcond(dnan, a64_label(b));
            let tramp = a64_label(b);
            a64_b(b, 0);
            a64_patch_b(skip, a64_label(b));
            fb.back = a64_label(b);
            fb.gain = tramp.offset_from(fb.site) as i32;
        } else {
            if !have_d {
                a64_fcmp(b, 0, VX1, VX1);
            }
            fb.site = branch(b);
            fb.back = a64_label(b);
            fb.gain = 0;
        }
    }
}

/// C `static int8_t[16] g_l0` (src/jit.c:11408).
pub(super) static G_L0: crate::util::RacyCell<[i8; 16]> =
    // SAFETY: all-zero bytes are a valid `[i8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[16] g_l0_dbl` (src/jit.c:11409).
pub(super) static G_L0_DBL: crate::util::RacyCell<[u8; 16]> =
    // SAFETY: all-zero bytes are a valid `[u8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t[12] g_l0_owners` (src/jit.c:11410).
pub(super) static G_L0_OWNERS: crate::util::RacyCell<[u16; 12]> =
    // SAFETY: all-zero bytes are a valid `[u16; 12]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned int g_l0_next` (src/jit.c:11411).
pub(super) static G_L0_NEXT: AtomicU32 = AtomicU32::new(0);

/// Port of C `fpb_site_emit` (src/jit.c:11413): a branch to replay the open batch when the flags say unordered.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn fpb_site_emit(b: *mut A64Buf, end: i32, va: i32, vb: i32, dbl: i32) {
    let n = G_N_FPB_SITES.load(Relaxed);
    if n as u64 >= FPB_SITES_MAX {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let st = &mut (*G_FPB_SITES.get())[n as usize];
        st.batch = G_FPB_OPEN.load(Relaxed);
        st.end = end;
        st.site = a64_label(b);
        a64_bcond(b, A64_VS as i32, 0);
        st.back = a64_label(b);
        (st.l0, st.l0_dbl) = l0_snapshot();
        st.fcmp_a = va as i8;
        st.fcmp_b = vb as i8;
        st.fcmp_dbl = dbl as u8;
        st.keep_jt = 0;
    }
    G_N_FPB_SITES.store(n + 1, Relaxed);
}

/// Port of C `fpb_det_here` (src/jit.c:11424): whether the open batch is checked at this comparison.
pub(super) fn fpb_det_here(idx: i32) -> i32 {
    let open = G_FPB_OPEN.load(Relaxed);
    let of = G_FPB_OF.load(Relaxed);
    if open < 0 || of.is_null() || idx < 0 {
        return 0;
    }
    // SAFETY: the block's tables, under the JIT lock.
    i32::from(unsafe { (*G_FPB_DET.get())[idx as usize] != 0 && i32::from(*of.add(idx as usize)) == open })
}

/// Port of C `fpb_emit_regs_check` (src/jit.c:11428): a NaN check of the registers in `regs` with its replay site.
///
/// # Safety
///
/// `b` a valid emission buffer, `l0` and `l0_dbl` 16 entries; under the JIT lock.
pub(super) unsafe fn fpb_emit_regs_check(
    b: *mut A64Buf,
    regs: u16,
    batch: i32,
    end: i32,
    l0: *const i8,
    l0_dbl: *const u8,
) {
    let n = G_N_FPB_SITES.load(Relaxed);
    if regs == 0 || n as u64 >= FPB_SITES_MAX {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let dmask = regs & (*G_FPB.get())[batch as usize].dblonly;
        let fmask = regs & !dmask;
        let top = emit_vmax_all(b, fmask, 0, VX0, false);
        let dtop = emit_vmax_all(b, dmask, 1, VX3, false);
        if dmask != 0 {
            a64_fmaxp_d(b, VX3, dtop);
        }
        if fmask != 0 {
            a64_fmaxv_4s(b, VX1, top);
            if dmask != 0 {
                a64_fcvt_d2s(b, VX2, VX3);
                a64_fmax_s(b, 0, VX1, VX1, VX2);
            }
            a64_fcmp(b, 0, VX1, VX1);
        } else {
            a64_fcmp(b, 1, VX3, VX3);
        }
        let st = &mut (*G_FPB_SITES.get())[n as usize];
        st.batch = batch;
        st.end = end;
        st.site = a64_label(b);
        a64_bcond(b, A64_VS as i32, 0);
        st.back = a64_label(b);
        st.l0 = *l0.cast::<[i8; 16]>();
        st.l0_dbl = *l0_dbl.cast::<[u8; 16]>();
        st.fcmp_a = -1;
        st.fcmp_b = -1;
        st.fcmp_dbl = 0;
        st.keep_jt = 0;
    }
    G_N_FPB_SITES.store(n + 1, Relaxed);
}

/// Port of C `l0_enabled` (src/jit.c:11461): the scalar lane cache (OCERZ_NO_L0CACHE=1 turns it off).
pub(super) fn l0_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_L0CACHE").is_none()))
}

/// C `static uint16_t g_l0_dirty` (src/jit.c:11467).
pub(super) static G_L0_DIRTY: AtomicU16 = AtomicU16::new(0);

// TODO(port): C macro YMMH_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , ymmh ) ) (src/jit.c:11468)

/// C `static int8_t[16] g_yc` (src/jit.c:11471).
pub(super) static G_YC: crate::util::RacyCell<[i8; 16]> =
    // SAFETY: all-zero bytes are a valid `[i8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t g_yc_dirty` (src/jit.c:11472).
pub(super) static G_YC_DIRTY: AtomicU16 = AtomicU16::new(0);

/// Port of C `yc_flush_all` (src/jit.c:11473): the dirty cached ymm high halves stored.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn yc_flush_all(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe { yc_flush_from(b, G_YC_DIRTY.load(Relaxed)) };
    G_YC_DIRTY.store(0, Relaxed);
}

/// Port of C `yc_flush_from` (src/jit.c:11480).
///
/// # Safety
///
/// As [`yc_flush_all`].
pub(super) unsafe fn yc_flush_from(b: *mut A64Buf, dirty: u16) {
    let yc = yc_map();
    for r in 0..16u32 {
        let v = yc[r as usize];
        if dirty & (1 << r) != 0 && v >= 0 {
            // SAFETY: per the contract.
            unsafe { a64_str_v(b, 16, i32::from(v), 20, YMMH_OFF + r * 16) };
        }
    }
}

/// Port of C `yc_reload_all` (src/jit.c:11486).
///
/// # Safety
///
/// As [`yc_flush_all`].
pub(super) unsafe fn yc_reload_all(b: *mut A64Buf) {
    let yc = yc_map();
    for r in 0..16u32 {
        let v = yc[r as usize];
        if v >= 0 {
            // SAFETY: per the contract.
            unsafe { a64_ldr_v(b, 16, i32::from(v), 20, YMMH_OFF + r * 16) };
        }
    }
}

/// C `static struct JitLaneRec[512] g_lanerec` (src/jit.c:11492).
pub(super) static G_LANEREC: crate::util::RacyCell<[JitLaneRec; 512]> =
    // SAFETY: all-zero bytes are a valid `[JitLaneRec; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_lanerec` (src/jit.c:11493).
pub(super) static G_N_LANEREC: AtomicI32 = AtomicI32::new(0);

/// Port of C `lanerec_note` (src/jit.c:11494): where the lanes are from code offset `off` on, for fault recovery.
pub(super) fn lanerec_note(off: u32) {
    let (l0, l0_dbl) = l0_snapshot();
    let yc = yc_map();
    let mut r = JitLaneRec {
        off,
        dirty: G_L0_DIRTY.load(Relaxed),
        l0: [0xff; 16],
        yc: [0xff; 16],
    };
    for i in 0..16 {
        if l0[i] >= 0 {
            r.l0[i] = (l0[i] - 4) as u8 | if l0_dbl[i] != 0 { 0x10 } else { 0 };
        }
        if yc[i] >= 0 {
            r.yc[i] = (yc[i] - 4) as u8;
        }
    }
    // SAFETY: the translator's table, under the JIT lock.
    let recs = unsafe { &mut *G_LANEREC.get() };
    let n = G_N_LANEREC.load(Relaxed) as usize;
    if n > 0 {
        let l = &recs[n - 1];
        if l.dirty == r.dirty && l.l0 == r.l0 && l.yc == r.yc {
            return;
        }
    }
    if n < recs.len() {
        recs[n] = r;
        G_N_LANEREC.store(n as i32 + 1, Relaxed);
    }
}

/// Port of C `l0_reset` (src/jit.c:11509): nothing cached.
pub(super) fn l0_reset() {
    // SAFETY: the translator's tables, under the JIT lock.
    unsafe {
        *G_L0.get() = [-1; 16];
        *G_L0_OWNERS.get() = [0; L0_NLANES as usize];
    }
    G_L0_DIRTY.store(0, Relaxed);
}

/// Port of C `l0_defer` (src/jit.c:11515): whether a scalar result may stay in its lane (OCERZ_NO_L0_DEFER=1 no).
pub(super) fn l0_defer() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_L0_DEFER").is_none()))
}

/// Port of C `l0_flush_reg` (src/jit.c:11521): a register's cached scalar put back into it.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn l0_flush_reg(b: *mut A64Buf, r: u32) {
    let dirty = G_L0_DIRTY.load(Relaxed);
    if dirty & (1 << r) == 0 {
        return;
    }
    G_L0_DIRTY.store(dirty & !(1 << r), Relaxed);
    let (l0, l0_dbl) = l0_snapshot();
    let lane = l0[r as usize];
    if lane < 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe { emit_lane_back(b, l0_dbl[r as usize], xmm_vreg(r), i32::from(lane)) };
}

/// Port of C `l0_flush_all` (src/jit.c:11531): every cached scalar and ymm half written back.
///
/// # Safety
///
/// As [`l0_flush_reg`].
pub(super) unsafe fn l0_flush_all(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        loop {
            let dirty = G_L0_DIRTY.load(Relaxed);
            if dirty == 0 {
                break;
            }
            l0_flush_reg(b, dirty.trailing_zeros());
        }
        yc_flush_all(b);
    }
}

/// Port of C `l0_defer_take` (src/jit.c:11537): whether the scalar just computed in lane `vs` may stay there.
pub(super) fn l0_defer_take(vs: i32, xr: u32, size: i32) -> i32 {
    if G_XLAT_MODE32.load(Relaxed) != 0 {
        return 0;
    }
    let (l0, l0_dbl) = l0_snapshot();
    if !(l0_defer() != 0
        && l0_enabled() != 0
        && vs >= 4
        && vs < 4 + L0_NLANES as i32
        && i32::from(l0[xr as usize]) == vs
        && l0_dbl[xr as usize] == u8::from(size == 8))
    {
        return 0;
    }
    G_L0_DIRTY.fetch_or(1 << xr, Relaxed);
    1
}

/// Port of C `l0_inval` (src/jit.c:11547): a register's cached scalar forgotten.
pub(super) fn l0_inval(r: u32) {
    if r < 16 {
        // SAFETY: the translator's tables, under the JIT lock.
        unsafe {
            let l0 = &mut *G_L0.get();
            let lane = l0[r as usize];
            if lane >= 0 {
                (*G_L0_OWNERS.get())[lane as usize - 4] &= !(1 << r);
                l0[r as usize] = -1;
            }
        }
        G_L0_DIRTY.fetch_and(!(1 << r), Relaxed);
    }
}

/// C `static int8_t[16] g_l0_fixed_lane` (src/jit.c:11553).
pub(super) static G_L0_FIXED_LANE: crate::util::RacyCell<[i8; 16]> =
    // SAFETY: all-zero bytes are a valid `[i8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[16] g_l0_fixed_dbl` (src/jit.c:11554).
pub(super) static G_L0_FIXED_DBL: crate::util::RacyCell<[u8; 16]> =
    // SAFETY: all-zero bytes are a valid `[u8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t g_l0_fixed_dirty` (src/jit.c:11555).
pub(super) static G_L0_FIXED_DIRTY: AtomicU16 = AtomicU16::new(0);

/// Port of C `l0_fixed_map` (src/jit.c:11556): the cache set to a loop's fixed lanes.
pub(super) fn l0_fixed_map() {
    G_L0_DIRTY.store(0, Relaxed);
    let fixed_dirty = G_L0_FIXED_DIRTY.load(Relaxed);
    // SAFETY: the translator's tables, under the JIT lock.
    unsafe {
        let lanes = *G_L0_FIXED_LANE.get();
        let dbls = *G_L0_FIXED_DBL.get();
        for r in 0..16 {
            let lane = lanes[r];
            if lane < 0 {
                continue;
            }
            (*G_L0.get())[r] = lane;
            (*G_L0_DBL.get())[r] = dbls[r];
            (*G_L0_OWNERS.get())[lane as usize - 4] = 1 << r;
            G_LANE_USED.fetch_or(1 << (lane - 4), Relaxed);
            if fixed_dirty & (1 << r) != 0 {
                G_L0_DIRTY.fetch_or(1 << r, Relaxed);
            }
        }
    }
}

/// Port of C `insn_writes_xmm0` (src/jit.c:11567): whether an instruction writes its first XMM operand.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn insn_writes_xmm0(in_: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    if x.nops < 1 || u32::from(x.ops[0].kind) != OPK_XMM {
        return 0;
    }
    i32::from(!matches!(
        u32::from(x.op),
        OP_UCOMISS | OP_UCOMISD | OP_COMISS | OP_COMISD | OP_PTEST | OP_VTESTPS | OP_VTESTPD
    ))
}

/// Port of C `l0_alloc2` (src/jit.c:11578): a lane for register `r`'s scalar: its fixed one in a loop (-1 when it
/// has none), else the next in turn.
///
/// # Safety
///
/// As [`l0_flush_reg`].
pub(super) unsafe fn l0_alloc2(b: *mut A64Buf, r: u32, dbl: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if G_L0_FIXED.load(Relaxed) != 0 {
            let t = (*G_L0_FIXED_LANE.get())[r as usize];
            if t < 0 {
                l0_inval(r);
                return -1;
            }
            let cur = (*G_L0.get())[r as usize];
            if cur >= 0 && cur != t {
                (*G_L0_OWNERS.get())[cur as usize - 4] &= !(1 << r);
            }
            l0_take_lane(b, i32::from(t), r, dbl);
            return i32::from(t);
        }
        l0_inval(r);
        let next = G_L0_NEXT.fetch_add(1, Relaxed);
        let t = 4 + (next % G_L0_NLANES.load(Relaxed) as u32) as i32;
        G_LANE_USED.fetch_or(1 << (t - 4), Relaxed);
        l0_take_lane(b, t, r, dbl);
        t
    }
}

// TODO(port): C function-like macro `l0_alloc` at src/jit.c:11611

/// Port of C `l0_src2` (src/jit.c:11612): the host register holding register `r`'s low value at the width asked.
///
/// # Safety
///
/// As [`l0_flush_reg`].
pub(super) unsafe fn l0_src2(b: *mut A64Buf, r: u32, dbl: i32) -> i32 {
    let (l0, l0_dbl) = l0_snapshot();
    let lane = l0[r as usize];
    if l0_enabled() != 0 && lane >= 0 && l0_dbl[r as usize] == dbl as u8 {
        return i32::from(lane);
    }
    // SAFETY: per the contract.
    unsafe { l0_flush_reg(b, r) };
    xmm_vreg(r)
}

/// Port of C `fpb_emit_store_check` (src/jit.c:11618): the check of a value a batch is about to store.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn fpb_emit_store_check(b: *mut A64Buf, i: i32, batch: i32) {
    // SAFETY: per the contract.
    unsafe {
        let m = (*G_FPB_STCHK.get())[i as usize];
        if m == 0 {
            return;
        }
        if (*G_FPB_STLANE.get())[i as usize] != 0 {
            let r = m.trailing_zeros();
            let dbl = i32::from((*G_FPB_STDBL.get())[i as usize]);
            let v = l0_src2(b, r, dbl);
            a64_fcmp(b, dbl, v, v);
            fpb_site_emit(b, i - 1, -1, -1, dbl);
            return;
        }
        for r in 0..16 {
            if m & (1 << r) != 0 {
                l0_flush_reg(b, r);
            }
        }
        let (l0, l0_dbl) = l0_snapshot();
        fpb_emit_regs_check(b, m, batch, i - 1, l0.as_ptr(), l0_dbl.as_ptr());
    }
}

/// Port of C `fpb_emit_undo_save` (src/jit.c:11633): the memory a store in a batch is about to overwrite, loaded
/// into its undo register.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the store; under the JIT lock.
pub(super) unsafe fn fpb_emit_undo_save(
    b: *mut A64Buf,
    insn: *const X86Insn,
    i: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        let size = i32::from((*G_FPB_UNDO_SIZE.get())[i as usize]);
        let slot = (*G_FPB_UNDO.get())[i as usize];
        let vr = i32::from((*G_UNDO_VREG.get())[slot as usize - 1]);
        let dst = &raw const (*insn).ops[0];
        if emit_plain_mem_fast(b, insn, dst, size, vr, 0, 1) != 0 {
            return;
        }
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, dst, size, exit_sites, n_exits, &raw mut skip) == 0 {
            (*G_FPB_UNDO.get())[i as usize] = 0;
            return;
        }
        emit_sse_mem_ld(b, size, vr);
        patch_guard_skip(skip, a64_label(b));
    }
}

/// Port of C `fpb_emit_undo_restore` (src/jit.c:11646): the overwritten memory put back, last store first.
///
/// # Safety
///
/// `b` a valid emission buffer, `insns` the block's; under the JIT lock.
pub(super) unsafe fn fpb_emit_undo_restore(
    b: *mut A64Buf,
    insns: *const X86Insn,
    first: i32,
    end: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) {
    for m in (first..=end).rev() {
        // SAFETY: per the contract.
        unsafe {
            let slot = (*G_FPB_UNDO.get())[m as usize];
            if slot == 0 {
                continue;
            }
            let size = i32::from((*G_FPB_UNDO_SIZE.get())[m as usize]);
            let vr = i32::from((*G_UNDO_VREG.get())[slot as usize - 1]);
            let insn = insns.add(m as usize);
            let dst = &raw const (*insn).ops[0];
            if emit_plain_mem_fast(b, insn, dst, size, vr, 1, 1) != 0 {
                continue;
            }
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, dst, size, exit_sites, n_exits, &raw mut skip) == 0 {
                continue;
            }
            emit_sse_mem_st(b, size, vr);
            patch_guard_skip(skip, a64_label(b));
        }
    }
}

/// Port of C `mov128_pair_kind` (src/jit.c:11660): whether two adjacent 16-byte moves can be one ldp (1) or stp
/// (2), 0 not (OCERZ_NO_LDP_PAIR=1 never).
///
/// # Safety
///
/// `a` and `c` valid.
pub(super) unsafe fn mov128_pair_kind(a: *const X86Insn, c: *const X86Insn) -> i32 {
    use crate::decode::*;
    let dis = cached!(bool, getenv(c"OCERZ_NO_LDP_PAIR").is_some());
    // SAFETY: per the contract.
    let (a, c) = unsafe { (&*a, &*c) };
    if dis || a.op != c.op || a.vex != c.vex || a.nops != 2 || c.nops != 2 {
        return 0;
    }
    if !matches!(u32::from(a.op), OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU) {
        return 0;
    }
    if u64::from(a.vex) & (VEX_L | VEX_NDS) != 0 {
        return 0;
    }
    let plain = |x: &X86Insn| x.mode32 == 0 && u32::from(x.seg) == crate::cpu::SEG_NONE && x.addrsize == 8;
    if !plain(a) || !plain(c) {
        return 0;
    }
    let (ad, as_, cd, cs) = (&a.ops[0], &a.ops[1], &c.ops[0], &c.ops[1]);
    let is = |o: &X86Operand, k: u32| u32::from(o.kind) == k;
    let load = is(ad, OPK_XMM) && is(as_, OPK_MEM) && is(cd, OPK_XMM) && is(cs, OPK_MEM);
    let store = is(ad, OPK_MEM) && is(as_, OPK_XMM) && is(cd, OPK_MEM) && is(cs, OPK_XMM);
    if !load && !store {
        return 0;
    }
    let (am, cm) = if load { (as_, cs) } else { (ad, cd) };
    let (ar, cr) = if load { (ad.reg, cd.reg) } else { (as_.reg, cs.reg) };
    if xmm_is_pinned(u32::from(ar)) == 0 || xmm_is_pinned(u32::from(cr)) == 0 || (load && ar == cr) {
        return 0;
    }
    if am.riprel != 0 || cm.riprel != 0 || am.base != cm.base || am.index != cm.index || am.scale != cm.scale {
        return 0;
    }
    if cm.disp != am.disp.wrapping_add(16) || am.disp % 16 != 0 || am.disp < -1024 || am.disp > 1008 {
        return 0;
    }
    // SAFETY: the operands of valid instructions.
    if vec_tso_relaxed() == 0 && unsafe { mem_plain_access_ok(am) == 0 || mem_plain_access_ok(cm) == 0 } {
        return 0;
    }
    if load { 1 } else { 2 }
}

/// Port of C `emit_mov128_pair` (src/jit.c:11680): the pair of moves at `i` and `i + 1` as one.
///
/// # Safety
///
/// `b` a valid emission buffer, `a` and `c` the two instructions; under the JIT lock.
pub(super) unsafe fn emit_mov128_pair(b: *mut A64Buf, a: *const X86Insn, c: *const X86Insn, i: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let kind = mov128_pair_kind(a, c);
        if kind == 0 {
            return 0;
        }
        let iu = i as usize;
        let of = G_FPB_OF.load(Relaxed);
        if !of.is_null() && *of.add(iu) != *of.add(iu + 1) {
            return 0;
        }
        let ld = &*G_FPB_UNDO_LD.get();
        let undo = &*G_FPB_UNDO.get();
        if ld[iu] != 0 || ld[iu + 1] != 0 || undo[iu] != 0 || undo[iu + 1] != 0 || (*G_FPB_STCHK.get())[iu + 1] != 0 {
            return 0;
        }
        let (ins_a, ins_c) = (&*a, &*c);
        let load = kind == 1;
        let am = &raw const ins_a.ops[usize::from(load)];
        let ar = u32::from(ins_a.ops[usize::from(!load)].reg);
        let cr = u32::from(ins_c.ops[usize::from(!load)].reg);
        let (va, vc) = (xmm_vreg(ar), xmm_vreg(cr));
        if !load {
            l0_flush_reg(b, ar);
            l0_flush_reg(b, cr);
        }
        let (mut ra, mut disp) = (0i32, 0u32);
        if emit_mem_ea_plain_ex(b, a, am, 16, &raw mut ra, &raw mut disp, 1) == 0 {
            return 0;
        }
        let d = disp as i32;
        let pair = d % 16 == 0 && (-1024..=1008).contains(&d);
        if load {
            l0_inval(ar);
            l0_inval(cr);
            if pair {
                a64_ldp_q_off(b, va, vc, ra, d);
            } else {
                emit_v_ld_at_(b, 16, va, ra, d, 1);
                emit_v_ld_at_(b, 16, vc, ra, d + 16, 1);
            }
            if ins_a.vex != 0 {
                emit_ymmh_clear(b, ar);
                emit_ymmh_clear(b, cr);
            }
        } else if pair {
            a64_stp_q_off(b, va, vc, ra, d);
        } else {
            emit_v_st_at(b, 16, va, ra, d, 1);
            emit_v_st_at(b, 16, vc, ra, d + 16, 1);
        }
        (*G_MOV_SKIP.get())[iu + 1] = 1;
    }
    1
}

/// Port of C `fpb_emit_exit_check` (src/jit.c:11706): the check left for the block's exit.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn fpb_emit_exit_check(b: *mut A64Buf) {
    let batch = G_FPB_EXIT_BATCH.load(Relaxed);
    let mask = G_FPB_EXIT_MASK.load(Relaxed);
    if batch < 0 || mask == 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        for r in 0..16 {
            if mask & (1 << r) != 0 {
                l0_flush_reg(b, r);
            }
        }
        let before = G_N_FPB_SITES.load(Relaxed);
        let (l0, l0_dbl) = l0_snapshot();
        fpb_emit_regs_check(
            b,
            mask,
            batch,
            G_FPB_EXIT_END.load(Relaxed),
            l0.as_ptr(),
            l0_dbl.as_ptr(),
        );
        let after = G_N_FPB_SITES.load(Relaxed);
        if after > before {
            (*G_FPB_SITES.get())[after as usize - 1].keep_jt = 1;
        }
    }
    G_FPB_EXIT_MASK.store(0, Relaxed);
}

/// Port of C `l0_share` (src/jit.c:11715): `dst` now holds what `src` does, so it shares `src`'s lane.
pub(super) fn l0_share(dst: u32, src: u32) {
    l0_inval(dst);
    // SAFETY: the translator's tables, under the JIT lock.
    unsafe {
        let lane = (*G_L0.get())[src as usize];
        if l0_enabled() == 0 || lane < 0 {
            return;
        }
        (*G_L0.get())[dst as usize] = lane;
        (*G_L0_DBL.get())[dst as usize] = (*G_L0_DBL.get())[src as usize];
        (*G_L0_OWNERS.get())[lane as usize - 4] |= 1 << dst;
    }
    if G_L0_DIRTY.load(Relaxed) & (1 << src) != 0 {
        G_L0_DIRTY.fetch_or(1 << dst, Relaxed);
    }
}

/// Port of C `vex_cmps_blendv_pair` (src/jit.c:11726): a VEX cmpss/cmpsd whose mask only the following blendv
/// reads, both on pinned registers, translated together through the lane cache.
///
/// # Safety
///
/// `c` and `v` valid.
pub(super) unsafe fn vex_cmps_blendv_pair(c: *const X86Insn, v: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let (c, v) = unsafe { (&*c, &*v) };
    let (cv, vv) = (u64::from(c.vex), u64::from(v.vex));
    if cv == 0 || vv == 0 || (cv | vv) & VEX_L != 0 || c.mode32 != 0 || v.mode32 != 0 {
        return 0;
    }
    if !matches!(
        (u32::from(c.op), u32::from(v.op)),
        (OP_CMPSDX, OP_BLENDVPD) | (OP_CMPSS, OP_BLENDVPS)
    ) {
        return 0;
    }
    let xmm = |o: &X86Operand| u32::from(o.kind) == OPK_XMM;
    if cv & VEX_NDS == 0
        || c.nops != 3
        || !xmm(&c.ops[0])
        || !xmm(&c.ops[1])
        || u32::from(c.ops[2].kind) != OPK_IMM
        || c.ops[2].imm & 0x1f >= 8
    {
        return 0;
    }
    if vv & VEX_NDS == 0 || vv & VEX_IS4 == 0 || v.nops != 3 || !xmm(&v.ops[0]) || !xmm(&v.ops[1]) || !xmm(&v.ops[2]) {
        return 0;
    }
    if u32::from(c.seg) != crate::cpu::SEG_NONE || u32::from(v.seg) != crate::cpu::SEG_NONE {
        return 0;
    }
    let m = u32::from(c.ops[0].reg);
    let s1 = u32::from(v.vvvv & 15);
    let s2 = u32::from(v.ops[1].reg);
    if u32::from(v.ops[2].reg) != m || s1 == m || s2 == m {
        return 0;
    }
    let regs = [
        m,
        u32::from(c.vvvv & 15),
        u32::from(c.ops[1].reg),
        u32::from(v.ops[0].reg),
        s1,
        s2,
    ];
    if regs.iter().any(|&r| xmm_is_pinned(r) == 0) {
        return 0;
    }
    l0_enabled()
}

/// Port of C `l0_fixed_setup` (src/jit.c:11742): a self loop's most used scalar registers given fixed lanes.
///
/// # Safety
///
/// `b` a valid emission buffer, `insns` the block's `n` instructions; under the JIT lock.
pub(super) unsafe fn l0_fixed_setup(b: *mut A64Buf, insns: *const X86Insn, n: i32) -> i32 {
    use crate::decode::*;
    let mut cnt = [0i32; 16];
    let mut firstdbl = [-1i8; 16];
    // 1 first read or computed with, 2 first overwritten
    let mut wfirst = [0u8; 16];
    // SAFETY: per the contract.
    let ins = unsafe { core::slice::from_raw_parts(insns, n.max(0) as usize) };
    let mut i = 0;
    while i < ins.len() {
        let x = &ins[i];
        let k = fp_class(x);
        let (c, mut dbl) = (k.c, k.dbl);
        let op = u32::from(x.op);
        let is_xmm = |o: &X86Operand| u32::from(o.kind) == OPK_XMM;
        if x.nops >= 1 && is_xmm(&x.ops[0]) {
            let dr = usize::from(x.ops[0].reg & 15);
            if wfirst[dr] == 0 {
                let selfzero = x.vex == 0
                    && (op == OP_XORPS || op == OP_PXOR)
                    && x.nops >= 2
                    && is_xmm(&x.ops[1])
                    && x.ops[1].reg == x.ops[0].reg;
                wfirst[dr] = if c == 2 || selfzero { 2 } else { 1 };
            }
        }
        if x.nops >= 2 && is_xmm(&x.ops[1]) && wfirst[usize::from(x.ops[1].reg & 15)] == 0 {
            wfirst[usize::from(x.ops[1].reg & 15)] = 1;
        }
        let mut use_ = (c == 1 || c == 3) && k.packed == 0;
        if !use_ && x.vex == 0 && (op == OP_CVTSI2SD || op == OP_CVTSI2SS) {
            use_ = true;
            dbl = i32::from(op == OP_CVTSI2SD);
        }
        let mut count = |r: u32, dbl: i32| {
            let r = (r & 15) as usize;
            cnt[r] += 1;
            if firstdbl[r] < 0 {
                firstdbl[r] = dbl as i8;
            }
        };
        // SAFETY: two instructions of the block.
        if !use_ && i + 1 < ins.len() && unsafe { vex_cmps_blendv_pair(x, &ins[i + 1]) } != 0 {
            let pd = i32::from(op == OP_CMPSDX);
            let v = &ins[i + 1];
            for r in [
                u32::from(x.vvvv & 15),
                u32::from(x.ops[1].reg),
                u32::from(v.ops[0].reg),
                u32::from(v.vvvv & 15),
                u32::from(v.ops[1].reg),
            ] {
                count(r, pd);
            }
            i += 1;
            continue;
        }
        if use_ {
            for o in x.ops.iter().take(usize::from(x.nops).min(2)) {
                if is_xmm(o) && xmm_is_pinned(u32::from(o.reg)) != 0 {
                    count(u32::from(o.reg), dbl);
                }
            }
            let vr = u32::from(x.vvvv & 15);
            if u64::from(x.vex) & VEX_NDS != 0 && xmm_is_pinned(vr) != 0 {
                count(vr, dbl);
            }
        }
        i += 1;
    }
    let mut key = [0i32; 16];
    for r in 0..16 {
        if cnt[r] >= 2 {
            key[r] = cnt[r] + if wfirst[r] == 2 { 0 } else { 1000 };
        }
    }
    let mut lanes = 0;
    for _ in 0..G_L0_NLANES.load(Relaxed) {
        let (taken, _) = l0_fixed();
        let mut best: Option<usize> = None;
        for r in 0..16 {
            if taken[r] < 0 && key[r] > 0 && best.is_none_or(|b| key[r] > key[b]) {
                best = Some(r);
            }
        }
        let Some(best) = best else { break };
        // SAFETY: the translator's tables, under the JIT lock.
        unsafe {
            (*G_L0_FIXED_LANE.get())[best] = 4 + lanes;
            (*G_L0_FIXED_DBL.get())[best] = u8::from(firstdbl[best] > 0);
        }
        lanes += 1;
    }
    if lanes == 0 {
        return 0;
    }
    G_L0_FIXED_DIRTY.store(0, Relaxed);
    for x in ins {
        // SAFETY: a valid instruction.
        if unsafe { insn_writes_xmm0(x) } != 0 {
            G_L0_FIXED_DIRTY.fetch_or(1 << (x.ops[0].reg & 15), Relaxed);
        }
    }
    let (fixed, _) = l0_fixed();
    for r in 0..16u32 {
        if fixed[r as usize] >= 0 {
            // SAFETY: per the contract.
            unsafe { a64_v_mov(b, i32::from(fixed[r as usize]), xmm_vreg(r)) };
        }
    }
    G_L0_FIXED.store(1, Relaxed);
    l0_fixed_map();
    1
}

/// Port of C `yc_setup` (src/jit.c:11813): the ymm high halves a block uses most kept in free lanes
/// (OCERZ_NO_YMMH_CACHE=1 none).
///
/// # Safety
///
/// As [`l0_fixed_setup`].
pub(super) unsafe fn yc_setup(b: *mut A64Buf, insns: *const X86Insn, n: i32) -> i32 {
    use crate::decode::{OPK_XMM, VEX_L, VEX_NDS};
    if cached!(bool, getenv(c"OCERZ_NO_YMMH_CACHE").is_some()) {
        return 0;
    }
    let mut cnt = [0i32; 16];
    // SAFETY: per the contract.
    let ins = unsafe { core::slice::from_raw_parts(insns, n.max(0) as usize) };
    for x in ins {
        if u64::from(x.vex) & VEX_L == 0 || x.mode32 != 0 {
            continue;
        }
        for o in x.ops.iter().take(usize::from(x.nops)) {
            if u32::from(o.kind) == OPK_XMM && o.reg < 16 {
                cnt[usize::from(o.reg)] += 1;
            }
        }
        if u64::from(x.vex) & VEX_NDS != 0 {
            cnt[usize::from(x.vvvv & 15)] += 1;
        }
    }
    let mut used = G_LANE_USED.load(Relaxed);
    let (fixed, _) = l0_fixed();
    for lane in fixed {
        if lane >= 0 {
            used |= 1 << (lane - 4);
        }
    }
    let mut got = 0;
    loop {
        let yc = yc_map();
        let mut best: Option<usize> = None;
        for r in 0..16 {
            if yc[r] < 0 && cnt[r] > 0 && best.is_none_or(|b| cnt[r] > cnt[b]) {
                best = Some(r);
            }
        }
        let Some(best) = best else { break };
        let Some(lane) = (0..G_L0_NLANES.load(Relaxed)).rev().find(|&k| used & (1 << k) == 0) else {
            break;
        };
        used |= 1 << lane;
        G_LANE_USED.fetch_or(1 << lane, Relaxed);
        // SAFETY: the translator's table, under the JIT lock.
        unsafe { (*G_YC.get())[best] = (4 + lane) as i8 };
        got += 1;
    }
    if got == 0 {
        return 0;
    }
    let yc = yc_map();
    for r in 0..16u32 {
        if yc[r as usize] >= 0 {
            // SAFETY: per the contract.
            unsafe { a64_ldr_v(b, 16, i32::from(yc[r as usize]), 20, YMMH_OFF + r * 16) };
            G_YC_DIRTY.fetch_or(1 << r, Relaxed);
        }
    }
    G_L0_FIXED.store(1, Relaxed);
    1
}

/// Port of C `l0_fixed_restore` (src/jit.c:11851): the lanes put back as a loop's head expects them.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn l0_fixed_restore(b: *mut A64Buf) {
    let (fixed, fixed_dbl) = l0_fixed();
    let mut pend = 0u16;
    let (l0, l0_dbl) = l0_snapshot();
    for r in 0..16 {
        let t = fixed[r];
        let differs = if t >= 0 {
            !(l0[r] == t && l0_dbl[r] == fixed_dbl[r])
        } else {
            l0[r] >= 0
        };
        if differs {
            pend |= 1 << r;
        }
    }
    let pending = |pend: u16, r: usize| pend & (1 << r) != 0;
    while pend != 0 {
        let (l0, l0_dbl) = l0_snapshot();
        // Moving c into its fixed lane writes that lane, so c waits while another pending register still lives
        // there: movaps xmm3, xmm2 leaves xmm3 in xmm2's lane, and when xmm2 is then zeroed and a back edge
        // restores it, writing xmm2's lane first fed xmm3 the zero.
        let ready = (0..16).find(|&c| {
            let t = fixed[c];
            pending(pend, c) && !(t >= 0 && (0..16).any(|o| o != c && pending(pend, o) && l0[o] == t))
        });
        // SAFETY: per the contract.
        unsafe {
            let Some(r) = ready else {
                for c in 0..16 {
                    if pending(pend, c) {
                        l0_flush_reg(b, c as u32);
                    }
                }
                for c in 0..16 {
                    if pending(pend, c) && fixed[c] >= 0 {
                        a64_v_mov(b, i32::from(fixed[c]), xmm_vreg(c as u32));
                    }
                }
                break;
            };
            let (t, u) = (i32::from(fixed[r]), i32::from(l0[r]));
            let ru = r as u32;
            if t < 0 {
                l0_flush_reg(b, ru);
                l0_inval(ru);
            } else if u >= 0 && l0_dbl[r] == fixed_dbl[r] {
                if fixed_dbl[r] != 0 {
                    a64_fmov_d_d(b, t, u);
                } else {
                    a64_fmov_s_s(b, t, u);
                }
            } else {
                l0_flush_reg(b, ru);
                a64_v_mov(b, t, xmm_vreg(ru));
            }
            pend &= !(1 << r);
        }
    }
    l0_fixed_map();
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:11910:8)` (jit.c:11910).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GStopFlushT {
    pub fpb_mask: u16,
    pub fpb_batch: i32,
    pub fpb_end: i32,
    pub valid: i32,
}

const _: () = assert!(
    core::mem::offset_of!(crate::cpu::Cpu, ymmh) % 16 == 0
        && core::mem::offset_of!(crate::cpu::Cpu, ymmh) + 256 <= 65520,
    "ymmh must be q-addressable"
);

impl Default for GStopFlushT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:11910:8) g_stop_flush` (src/jit.c:11910).
pub(super) static G_STOP_FLUSH: crate::util::RacyCell<GStopFlushT> =
    // SAFETY: all-zero bytes are a valid `GStopFlushT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `stop_flush_note` (src/jit.c:11911): the batch exit state at a self loop's back edge, saved for its
/// stop target.
///
/// A self-loop's back edge is also its stop patch: retiring the block, or a stop request, turns the branch to the
/// loop head into one to the stop target, which stores the head's rip and leaves.  The back edge keeps the fixed
/// lanes and the cached ymm halves live, and the fall-through flushes them and runs the FP batch's NaN check before
/// leaving; the stop target is reached from the back edge, past both, so it does the same itself.
pub(super) fn stop_flush_note() {
    // SAFETY: the translator's record, under the JIT lock.
    unsafe {
        *G_STOP_FLUSH.get() = GStopFlushT {
            fpb_mask: G_FPB_EXIT_MASK.load(Relaxed),
            fpb_batch: G_FPB_EXIT_BATCH.load(Relaxed),
            fpb_end: G_FPB_EXIT_END.load(Relaxed),
            valid: 1,
        };
    }
}

/// Port of C `stop_flush_emit` (src/jit.c:11918): at a self loop's stop target, what its fall-through would have
/// flushed and checked.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn stop_flush_emit(b: *mut A64Buf) {
    // SAFETY: the translator's record, under the JIT lock.
    let note = unsafe { &mut *G_STOP_FLUSH.get() };
    if note.valid == 0 {
        return;
    }
    note.valid = 0;
    let note = *note;
    // SAFETY: per the contract.
    unsafe {
        if G_L0_FIXED.load(Relaxed) != 0 {
            l0_fixed_map();
            l0_flush_all(b);
        }
        yc_flush_from(b, 0xffff);
        if note.fpb_mask != 0 {
            let mask = G_FPB_EXIT_MASK.swap(note.fpb_mask, Relaxed);
            let batch = G_FPB_EXIT_BATCH.swap(note.fpb_batch, Relaxed);
            let end = G_FPB_EXIT_END.swap(note.fpb_end, Relaxed);
            fpb_emit_exit_check(b);
            G_FPB_EXIT_MASK.store(mask, Relaxed);
            G_FPB_EXIT_BATCH.store(batch, Relaxed);
            G_FPB_EXIT_END.store(end, Relaxed);
        }
    }
}

/// Port of C `l0_fixed_backedge` (src/jit.c:11940).
///
/// # Safety
///
/// As [`l0_fixed_restore`].
pub(super) unsafe fn l0_fixed_backedge(b: *mut A64Buf) {
    if G_L0_FIXED.load(Relaxed) != 0 {
        // SAFETY: per the contract.
        unsafe { l0_fixed_restore(b) };
    }
}

/// Port of C `l0_fixed_fallthrough` (src/jit.c:11945).
///
/// # Safety
///
/// As [`l0_fixed_restore`].
pub(super) unsafe fn l0_fixed_fallthrough(b: *mut A64Buf) {
    if G_L0_FIXED.load(Relaxed) != 0 {
        // SAFETY: per the contract.
        unsafe { l0_flush_all(b) };
    }
}

/// C `static int g_cmps_mask_idx` (src/jit.c:11951).
pub(super) static G_CMPS_MASK_IDX: AtomicI32 = AtomicI32::new(-1);

/// Port of C `cmps_blendv_fusable` (src/jit.c:11952): an SSE cmpss/cmpsd into xmm0 whose mask the following blendv
/// consumes.
pub(super) fn cmps_blendv_fusable(cmps_idx: i32) -> i32 {
    use crate::decode::*;
    let insns = G_CUR_INSNS.load(Relaxed);
    if insns.is_null() || cmps_idx < 0 || cmps_idx + 1 >= G_CUR_INSNS_N.load(Relaxed) {
        return 0;
    }
    // SAFETY: two instructions of the block being translated.
    let (c, v) = unsafe { (&*insns.add(cmps_idx as usize), &*insns.add(cmps_idx as usize + 1)) };
    if c.vex != 0 || v.vex != 0 {
        return 0;
    }
    if u32::from(c.ops[0].kind) != OPK_XMM || c.ops[0].reg != 0 || c.nops < 3 {
        return 0;
    }
    if !matches!(
        (u32::from(c.op), u32::from(v.op)),
        (OP_CMPSDX, OP_BLENDVPD) | (OP_CMPSS, OP_BLENDVPS)
    ) {
        return 0;
    }
    if v.nops < 2
        || u32::from(v.ops[0].kind) != OPK_XMM
        || v.ops[0].reg == 0
        || xmm_is_pinned(u32::from(v.ops[0].reg)) == 0
        || xmm_is_pinned(0) == 0
    {
        return 0;
    }
    if u32::from(v.ops[1].kind) == OPK_XMM && v.ops[1].reg == 0 {
        return 0;
    }
    i32::from(u32::from(v.seg) == crate::cpu::SEG_NONE && l0_enabled() != 0)
}

/// Port of C `vex_lane_aware` (src/jit.c:11967): a VEX instruction whose translation works with the lane cache.
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn vex_lane_aware(insn: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*insn };
    if x.vex == 0 || u64::from(x.vex) & VEX_L != 0 || x.mode32 != 0 {
        return 0;
    }
    let op = u32::from(x.op);
    let insns = G_CUR_INSNS.load(Relaxed).cast_const();
    let n = G_CUR_INSNS_N.load(Relaxed).max(0) as usize;
    if !insns.is_null() {
        let end = insns.wrapping_add(n);
        if insn >= insns && insn < end {
            let next = insn.wrapping_add(1);
            // SAFETY: neighbours within the block.
            unsafe {
                if (op == OP_CMPSS || op == OP_CMPSDX) && next < end {
                    return vex_cmps_blendv_pair(insn, next);
                }
                if (op == OP_BLENDVPD || op == OP_BLENDVPS) && insn > insns {
                    return vex_cmps_blendv_pair(insn.sub(1), insn);
                }
            }
        }
    }
    if (OP_VFMA_FIRST..=OP_VFMA_LAST).contains(&op) {
        let kind = ((op - OP_VFMA_FIRST) >> 1) % 10;
        return i32::from(kind >= 2 && kind & 1 != 0);
    }
    i32::from(l0_scalar_op(op))
}

/// Port of C `l0_pre_insn` (src/jit.c:11994): before an instruction the lane cache does not handle, the registers
/// it reads written back and the ones it writes forgotten.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction about to be translated; under the JIT lock.
pub(super) unsafe fn l0_pre_insn(b: *mut A64Buf, insn: *const X86Insn) {
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*insn };
    let op = u32::from(x.op);
    // SAFETY: as above.
    if unsafe { vex_lane_aware(insn) } != 0 || !(x.vex != 0 || l0_aware_op(op) == 0) {
        return;
    }
    let (use_, _) = fp_usedef(x);
    let blendv = matches!(op, OP_BLENDVPD | OP_BLENDVPS | OP_PBLENDVB);
    // SAFETY: per the contract.
    unsafe {
        for o in x.ops.iter().take(usize::from(x.nops)) {
            if u32::from(o.kind) == OPK_XMM && o.reg < 16 && use_ & (1 << o.reg) != 0 {
                l0_flush_reg(b, u32::from(o.reg));
            }
        }
        if u64::from(x.vex) & VEX_NDS != 0 {
            l0_flush_reg(b, u32::from(x.vvvv & 15));
        }
        if blendv {
            l0_flush_reg(b, 0);
        }
        for (k, o) in x.ops.iter().enumerate().take(usize::from(x.nops)) {
            if u32::from(o.kind) == OPK_XMM && (k == 0 || blendv) {
                l0_inval(u32::from(o.reg));
            }
        }
        if op == OP_FXRSTOR || op == OP_SYSCALL {
            l0_flush_all(b);
            l0_reset();
        }
    }
}

/// Port of C `l0_aware_op` (src/jit.c:12013): the non-VEX ops the lane cache handles.
pub(super) fn l0_aware_op(op: u32) -> i32 {
    use crate::decode::*;
    i32::from(
        l0_scalar_op(op)
            || matches!(
                op,
                OP_BLENDVPD | OP_BLENDVPS | OP_CMPSS | OP_CMPSDX | OP_MOVAPS | OP_MOVUPS | OP_MOVDQA | OP_MOVDQU
            ),
    )
}

/// Port of C `emit_sse_fp_extra` (src/jit.c:12039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_fp_extra(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_fp_extra")
}

/// Port of C `emit_v_lanemask` (src/jit.c:12103).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_lanemask(b: *mut A64Buf, vd: i32, dbl: i32, bits: u32) {
    todo!("port emit_v_lanemask")
}

/// Port of C `emit_sse_dpp` (src/jit.c:12118).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_dpp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_dpp")
}

/// Port of C `emit_sse_fparith` (src/jit.c:12150).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_fparith(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_fparith")
}

/// C `SIK_XOR` (src/jit.c).
pub(super) const SIK_XOR: i64 = 1;

/// C `SIK_AND` (src/jit.c).
pub(super) const SIK_AND: i64 = 2;

/// C `SIK_OR` (src/jit.c).
pub(super) const SIK_OR: i64 = 3;

/// C `SIK_ANDN` (src/jit.c).
pub(super) const SIK_ANDN: i64 = 4;

/// C `SIK_ADD` (src/jit.c).
pub(super) const SIK_ADD: i64 = 5;

/// C `SIK_SUB` (src/jit.c).
pub(super) const SIK_SUB: i64 = 6;

/// C `SIK_CMPEQ` (src/jit.c).
pub(super) const SIK_CMPEQ: i64 = 7;

/// C `SIK_CMPGT` (src/jit.c).
pub(super) const SIK_CMPGT: i64 = 8;

/// C `SIK_UMIN` (src/jit.c).
pub(super) const SIK_UMIN: i64 = 9;

/// C `SIK_UMAX` (src/jit.c).
pub(super) const SIK_UMAX: i64 = 10;

/// C `SIK_SMIN` (src/jit.c).
pub(super) const SIK_SMIN: i64 = 11;

/// C `SIK_SMAX` (src/jit.c).
pub(super) const SIK_SMAX: i64 = 12;

/// C `SIK_MUL` (src/jit.c).
pub(super) const SIK_MUL: i64 = 13;

/// C `SIK_UQADD` (src/jit.c).
pub(super) const SIK_UQADD: i64 = 14;

/// C `SIK_UQSUB` (src/jit.c).
pub(super) const SIK_UQSUB: i64 = 15;

/// C `SIK_SQADD` (src/jit.c).
pub(super) const SIK_SQADD: i64 = 16;

/// C `SIK_SQSUB` (src/jit.c).
pub(super) const SIK_SQSUB: i64 = 17;

/// C `SIK_AVG` (src/jit.c).
pub(super) const SIK_AVG: i64 = 18;

/// C `SIK_MADDWD` (src/jit.c).
pub(super) const SIK_MADDWD: i64 = 19;

/// C `SIK_MULHRSW` (src/jit.c).
pub(super) const SIK_MULHRSW: i64 = 20;

/// C `SIK_PACKSSDW` (src/jit.c).
pub(super) const SIK_PACKSSDW: i64 = 21;

/// C `SIK_PACKUSWB` (src/jit.c).
pub(super) const SIK_PACKUSWB: i64 = 22;

/// C `SIK_MULUDQ` (src/jit.c).
pub(super) const SIK_MULUDQ: i64 = 23;

/// C `SIK_MULHW` (src/jit.c).
pub(super) const SIK_MULHW: i64 = 24;

/// C `SIK_MULHUW` (src/jit.c).
pub(super) const SIK_MULHUW: i64 = 25;

/// C `SIK_PACKSSWB` (src/jit.c).
pub(super) const SIK_PACKSSWB: i64 = 26;

/// C `SIK_PACKUSDW` (src/jit.c).
pub(super) const SIK_PACKUSDW: i64 = 27;

/// C `SIK_MULDQ` (src/jit.c).
pub(super) const SIK_MULDQ: i64 = 28;

/// C `SIK_SADBW` (src/jit.c).
pub(super) const SIK_SADBW: i64 = 29;

/// C `SIK_MADDUBSW` (src/jit.c).
pub(super) const SIK_MADDUBSW: i64 = 30;

/// C `SIK_ABS` (src/jit.c).
pub(super) const SIK_ABS: i64 = 31;

/// C `SIK_SIGN` (src/jit.c).
pub(super) const SIK_SIGN: i64 = 32;

/// C `SIK_HADD` (src/jit.c).
pub(super) const SIK_HADD: i64 = 33;

/// C `SIK_HSUB` (src/jit.c).
pub(super) const SIK_HSUB: i64 = 34;

/// C `SIK_HADDS` (src/jit.c).
pub(super) const SIK_HADDS: i64 = 35;

/// C `SIK_HSUBS` (src/jit.c).
pub(super) const SIK_HSUBS: i64 = 36;

/// Port of C `sse_int_kind` (src/jit.c:12292).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sse_int_kind(op: u32, esz: *mut i32) -> i32 {
    todo!("port sse_int_kind")
}

/// Port of C `sse_int_self_zero` (src/jit.c:12339).
pub(super) fn sse_int_self_zero(kind: i32) -> i32 {
    todo!("port sse_int_self_zero")
}

/// Port of C `emit_sse_int_op` (src/jit.c:12344).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_int_op(b: *mut A64Buf, kind: i32, esz: i32, vd: i32, va: i32, vb: i32) {
    todo!("port emit_sse_int_op")
}

/// Port of C `emit_sse_bitwise` (src/jit.c:12454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_bitwise(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_bitwise")
}

/// Port of C `emit_sse_pblendw_palignr` (src/jit.c:12475).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_pblendw_palignr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_pblendw_palignr")
}

/// Port of C `emit_sse_pshuflhw` (src/jit.c:12503).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_pshuflhw(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_pshuflhw")
}

/// Port of C `emit_sse_bytesh` (src/jit.c:12526).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_bytesh(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_sse_bytesh")
}

/// Port of C `emit_sse_blendp` (src/jit.c:12540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_blendp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_blendp")
}

/// Port of C `emit_sse_movsdup` (src/jit.c:12561).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_movsdup(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_movsdup")
}

/// Port of C `emit_sse_movmskp` (src/jit.c:12578).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_movmskp(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_sse_movmskp")
}

/// Port of C `emit_sse_cmpp` (src/jit.c:12619).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_cmpp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_cmpp")
}

/// Port of C `emit_sse_cvtpd2dq` (src/jit.c:12652).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_cvtpd2dq(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_cvtpd2dq")
}

/// Port of C `emit_sse_cvtp` (src/jit.c:12682).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_cvtp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_cvtp")
}

/// Port of C `emit_v_literal` (src/jit.c:12711).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_v_literal(b: *mut A64Buf, vt: i32, lo: u64, hi: u64) {
    todo!("port emit_v_literal")
}

/// Port of C `emit_sse_aes` (src/jit.c:12722).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_aes(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_aes")
}

/// Port of C `emit_sse_pclmul` (src/jit.c:12766).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_pclmul(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_pclmul")
}

/// Port of C `emit_crc32` (src/jit.c:12789).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_crc32(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_crc32")
}

/// Port of C `emit_sse_comis` (src/jit.c:12812).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_comis(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_comis")
}

/// Port of C `emit_sse_ptest` (src/jit.c:12875).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_ptest(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_ptest")
}

/// Port of C `emit_sse_cvt` (src/jit.c:12946).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_cvt(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_cvt")
}

/// Port of C `emit_sse_movd` (src/jit.c:13062).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_movd(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_movd")
}

/// Port of C `emit_sse_movq` (src/jit.c:13100).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_movq(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_movq")
}

/// Port of C `emit_sse_pshufd` (src/jit.c:13149).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_pshufd(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_pshufd")
}

/// Port of C `emit_sse_pshufb` (src/jit.c:13187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_pshufb(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_pshufb")
}

/// Port of C `emit_sse_punpck` (src/jit.c:13202).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_punpck(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_punpck")
}

/// Port of C `emit_sse_unpck` (src/jit.c:13226).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_unpck(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_unpck")
}

/// Port of C `emit_cmps_pred` (src/jit.c:13249).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cmps_pred(b: *mut A64Buf, dbl: i32, pred: u32, vr: i32, va: i32, vb: i32) {
    todo!("port emit_cmps_pred")
}

/// Port of C `emit_sse_cmps` (src/jit.c:13265).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_cmps(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_cmps")
}

/// Port of C `emit_sse_blendv` (src/jit.c:13288).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_blendv(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_blendv")
}

/// Port of C `emit_simd_shift_imm` (src/jit.c:13352).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_simd_shift_imm(b: *mut A64Buf, kind: i32, esz: i32, vd: i32, vn: i32, cnt: u32) {
    todo!("port emit_simd_shift_imm")
}

/// Port of C `emit_sse_shift_imm` (src/jit.c:13361).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_shift_imm(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_sse_shift_imm")
}

/// Port of C `emit_shufp_lane` (src/jit.c:13398).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_shufp_lane(b: *mut A64Buf, dbl: i32, imm: u32, vd: i32, va: i32, vb: i32) {
    todo!("port emit_shufp_lane")
}

/// Port of C `emit_sse_shufp` (src/jit.c:13423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_shufp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_shufp")
}

/// Port of C `emit_sse_movddup` (src/jit.c:13464).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_movddup(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_movddup")
}

/// Port of C `emit_insertps_to` (src/jit.c:13475).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_insertps_to(
    b: *mut A64Buf,
    insn: *const X86Insn,
    va: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_insertps_to")
}

/// Port of C `emit_sse_insertps` (src/jit.c:13497).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_insertps(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_insertps")
}

// TODO(port): C function-like macro `MMX_OFF` at src/jit.c:13506

/// Port of C `mmx_ld` (src/jit.c:13507).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mmx_ld(
    b: *mut A64Buf,
    insn: *const X86Insn,
    s: *const X86Operand,
    size: i32,
    vt: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port mmx_ld")
}

/// Port of C `mmx_st` (src/jit.c:13523).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mmx_st(
    b: *mut A64Buf,
    insn: *const X86Insn,
    d: *const X86Operand,
    size: i32,
    vs: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port mmx_st")
}

/// Port of C `mmx_enter` (src/jit.c:13535).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mmx_enter(b: *mut A64Buf) {
    todo!("port mmx_enter")
}

/// Port of C `mmx_mov` (src/jit.c:13540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mmx_mov(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port mmx_mov")
}

/// Port of C `emit_mmx` (src/jit.c:13570).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mmx(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_mmx")
}

/// Port of C `emit_sse` (src/jit.c:13744).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse")
}

/// Port of C `bitcount_flags_ok` (src/jit.c:13874).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn bitcount_flags_ok(insn: *const X86Insn, need: u64) -> i32 {
    todo!("port bitcount_flags_ok")
}

/// Port of C `emit_bitscan` (src/jit.c:13880).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_bitscan(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_bitscan")
}

// TODO(port): C macro RFLAGS_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , rflags ) ) (src/jit.c:13936)

/// Port of C `emit_string_single` (src/jit.c:13947).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_string_single(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_string_single")
}

/// Port of C `bt_cf_lazy` (src/jit.c:14004).
pub(super) fn bt_cf_lazy(need: u64) -> i32 {
    todo!("port bt_cf_lazy")
}

/// Port of C `emit_bts_mem` (src/jit.c:14017).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_bts_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_bts_mem")
}

/// Port of C `emit_bt` (src/jit.c:14074).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_bt(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_bt")
}

/// Port of C `emit_push_pop_mem` (src/jit.c:14178).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_push_pop_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_push_pop_mem")
}

/// Port of C `emit_leave` (src/jit.c:14212).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_leave(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_leave")
}

/// Port of C `emit_shiftd32` (src/jit.c:14255).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_shiftd32(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_shiftd32")
}

/// Port of C `emit_shiftd` (src/jit.c:14321).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_shiftd(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_shiftd")
}

/// Port of C `emit_sse_pinsr_pextr` (src/jit.c:14364).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_pinsr_pextr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_pinsr_pextr")
}

/// Port of C `emit_sse_pmovx` (src/jit.c:14412).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_pmovx(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_pmovx")
}

/// Port of C `emit_sse_round` (src/jit.c:14455).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_sse_round(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_sse_round")
}

/// Port of C `emit_mskb_bits` (src/jit.c:14482).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_mskb_bits(b: *mut A64Buf, vt: i32) {
    todo!("port emit_mskb_bits")
}

/// Port of C `emit_pmovmskb` (src/jit.c:14493).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_pmovmskb(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_pmovmskb")
}

/// Port of C `vex_inline_enabled` (src/jit.c:14513).
pub(super) fn vex_inline_enabled() -> i32 {
    todo!("port vex_inline_enabled")
}

/// C `static uint16_t g_ymmh_zero` (src/jit.c:14519).
pub(super) static G_YMMH_ZERO: AtomicU16 = AtomicU16::new(0);

/// Port of C `ymmh_src` (src/jit.c:14520).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ymmh_src(b: *mut A64Buf, xr: u32, vtmp: i32) -> i32 {
    todo!("port ymmh_src")
}

/// Port of C `ymmh_dst` (src/jit.c:14527).
pub(super) fn ymmh_dst(xr: u32, vtmp: i32) -> i32 {
    todo!("port ymmh_dst")
}

/// Port of C `emit_ymmh_ld` (src/jit.c:14528).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_ymmh_ld(b: *mut A64Buf, vd: i32, xr: u32) {
    todo!("port emit_ymmh_ld")
}

/// Port of C `emit_ymmh_st` (src/jit.c:14533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_ymmh_st(b: *mut A64Buf, vs: i32, xr: u32) {
    todo!("port emit_ymmh_st")
}

/// Port of C `emit_ymmh_clear` (src/jit.c:14543).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_ymmh_clear(b: *mut A64Buf, xr: u32) {
    todo!("port emit_ymmh_clear")
}

/// C `static uint32_t * g_vex_mem_skip` (src/jit.c:14558).
pub(super) static G_VEX_MEM_SKIP: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `emit_vex_mem_addr` (src/jit.c:14559).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_mem_addr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_mem_addr")
}

/// Port of C `emit_vex_mem_acc` (src/jit.c:14577).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_mem_acc(b: *mut A64Buf, v: i32, off: u32, store: i32) {
    todo!("port emit_vex_mem_acc")
}

/// Port of C `emit_vex_mem_done` (src/jit.c:14583).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_mem_done(b: *mut A64Buf) {
    todo!("port emit_vex_mem_done")
}

/// Port of C `emit_vex_ld128` (src/jit.c:14588).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_ld128(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    size: i32,
    vd: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_ld128")
}

/// Port of C `emit_vex_lane128` (src/jit.c:14604).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_lane128(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_lane128")
}

/// Port of C `vex_src256_to` (src/jit.c:14679).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn vex_src256_to(
    b: *mut A64Buf,
    insn: *const X86Insn,
    s: *const X86Operand,
    vlo: i32,
    vhi: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port vex_src256_to")
}

/// Port of C `vperm_bytes` (src/jit.c:14694).
pub(super) fn vperm_bytes(elem: u32, k: u32, esz: u32) -> u64 {
    todo!("port vperm_bytes")
}

/// Port of C `emit_permd_idx` (src/jit.c:14702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_permd_idx(b: *mut A64Buf, vd: i32, vsrc: i32, vt: i32) {
    todo!("port emit_permd_idx")
}

/// Port of C `emit_vex_perm` (src/jit.c:14713).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_perm(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_perm")
}

/// Port of C `emit_vex_mov` (src/jit.c:14809).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_mov(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_mov")
}

/// Port of C `emit_vex_int` (src/jit.c:14863).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_int(
    b: *mut A64Buf,
    insn: *const X86Insn,
    kind: i32,
    esz: i32,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_int")
}

/// Port of C `emit_vex_pmovmskb` (src/jit.c:14900).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_pmovmskb(b: *mut A64Buf, insn: *const X86Insn, l: i32) -> i32 {
    todo!("port emit_vex_pmovmskb")
}

/// Port of C `emit_vex_broadcast` (src/jit.c:14926).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_broadcast(
    b: *mut A64Buf,
    insn: *const X86Insn,
    esz: i32,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_broadcast")
}

/// Port of C `emit_vex_pmovx` (src/jit.c:14956).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_pmovx(
    b: *mut A64Buf,
    insn: *const X86Insn,
    sgn: i32,
    from: i32,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_pmovx")
}

/// Port of C `emit_vex_shift_imm` (src/jit.c:14979).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_shift_imm(b: *mut A64Buf, insn: *const X86Insn, kind: i32, esz: i32, l: i32) -> i32 {
    todo!("port emit_vex_shift_imm")
}

/// Port of C `inexact_nan_env` (src/jit.c:14996).
pub(super) fn inexact_nan_env() -> i32 {
    todo!("port inexact_nan_env")
}

/// Port of C `emit_vex_fp_op` (src/jit.c:15002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_fp_op(b: *mut A64Buf, kind: i32, dbl: i32, vr: i32, va: i32, vb: i32) -> i32 {
    todo!("port emit_vex_fp_op")
}

/// Port of C `emit_vex_fp_lane` (src/jit.c:15014).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_fp_lane(b: *mut A64Buf, kind: i32, dbl: i32, vr: i32, va: i32, vb: i32, t1: i32) {
    todo!("port emit_vex_fp_lane")
}

/// Port of C `emit_vex_cvtdq2ps256` (src/jit.c:15021).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_cvtdq2ps256(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_cvtdq2ps256")
}

/// Port of C `emit_vex_fp256` (src/jit.c:15043).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_fp256(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_fp256")
}

/// Port of C `emit_vex_fp128_alias` (src/jit.c:15100).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_fp128_alias(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_vex_fp128_alias")
}

/// Port of C `emit_vex_cmps_alias` (src/jit.c:15159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_cmps_alias(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_vex_cmps_alias")
}

/// Port of C `emit_blend_mask` (src/jit.c:15173).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_blend_mask(b: *mut A64Buf, op: u32, vd: i32, vm: i32, vz: i32) {
    todo!("port emit_blend_mask")
}

/// Port of C `emit_vex_blendv` (src/jit.c:15179).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_blendv(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_blendv")
}

/// Port of C `emit_vex_cmps_fused` (src/jit.c:15213).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_cmps_fused(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_vex_cmps_fused")
}

/// Port of C `emit_vex_blendv_fused` (src/jit.c:15222).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_blendv_fused(
    b: *mut A64Buf,
    insn: *const X86Insn,
    c: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_blendv_fused")
}

/// Port of C `bmi_src` (src/jit.c:15263).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn bmi_src(b: *mut A64Buf, insn: *const X86Insn, o: *const X86Operand, size: i32, tmp: i32) -> i32 {
    todo!("port bmi_src")
}

/// Port of C `emit_bmi` (src/jit.c:15272).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_bmi(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    todo!("port emit_bmi")
}

/// Port of C `emit_vex_shufp` (src/jit.c:15359).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_shufp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_shufp")
}

/// Port of C `emit_vex_insertps` (src/jit.c:15390).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_insertps(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_insertps")
}

/// Port of C `emit_vex_movddup256` (src/jit.c:15400).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_movddup256(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_movddup256")
}

/// Port of C `emit_vex_fma` (src/jit.c:15423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_fma(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_fma")
}

/// Port of C `vex_sse128_ok` (src/jit.c:15516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn vex_sse128_ok(insn: *const X86Insn, l: i32) -> i32 {
    todo!("port vex_sse128_ok")
}

/// Port of C `emit_vex_sse128` (src/jit.c:15554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex_sse128(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex_sse128")
}

/// Port of C `emit_vex` (src/jit.c:15578).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_vex(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_vex")
}

/// Port of C `rmw_src_to` (src/jit.c:15675).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rmw_src_to(b: *mut A64Buf, s: *const X86Operand, size: i32, into: i32, out: *mut i32) -> i32 {
    todo!("port rmw_src_to")
}

/// Port of C `rmw_write_reg` (src/jit.c:15691).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rmw_write_reg(b: *mut A64Buf, d: *const X86Operand, size: i32, val: i32) {
    todo!("port rmw_write_reg")
}

/// Port of C `emit_rmw_mem` (src/jit.c:15698).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_rmw_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_rmw_mem")
}

/// Port of C `emit_xchg_reg32` (src/jit.c:15887).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_xchg_reg32(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    todo!("port emit_xchg_reg32")
}

/// Port of C `emit_cmpxchg8b` (src/jit.c:15914).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cmpxchg8b(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_cmpxchg8b")
}

/// Port of C `emit_cmpxchg16b` (src/jit.c:15981).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn emit_cmpxchg16b(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port emit_cmpxchg16b")
}

// TODO(port): C macro X87_CTL_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , fcw ) ) (src/jit.c:16045)

// TODO(port): C macro X87_FPR_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , fpr ) ) (src/jit.c:16046)

// TODO(port): C macro X87_XM_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , fpr_xm ) ) (src/jit.c:16047)

// TODO(port): C macro X87_XE_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , fpr_xe ) ) (src/jit.c:16048)

// TODO(port): C macro X87_MXCSR_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , mxcsr ) ) (src/jit.c:16049)

// TODO(port): C macro X87_TOP0_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , jit_x87_top0 ) ) (src/jit.c:16050)

// TODO(port): C macro JIT_SCRATCH_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , jit_scratch ) ) (src/jit.c:16051)

/// C `XS_XOK` (src/jit.c:16065).
pub(super) const XS_XOK: u64 = 48u64;

/// C `XS_PC` (src/jit.c:16066).
pub(super) const XS_PC: u64 = 0x300u64;

/// C `XS_PE` (src/jit.c:16067).
pub(super) const XS_PE: u64 = 1u64 << 21u64;

/// C `XS_C1` (src/jit.c:16068).
pub(super) const XS_C1: u64 = 1u64 << 25u64;

/// C `XS_C3` (src/jit.c:16069).
pub(super) const XS_C3: u64 = 1u64 << 30u64;

/// C `X87S` (src/jit.c).
pub(super) const X87S: i64 = 10;

/// C `X87P` (src/jit.c).
pub(super) const X87P: i64 = 11;

/// C `X87Q` (src/jit.c).
pub(super) const X87Q: i64 = 12;

/// C `X87R_OK` (src/jit.c).
pub(super) const X87R_OK: i64 = 1;

/// C `X87R_FCW` (src/jit.c).
pub(super) const X87R_FCW: i64 = 2;

/// C `X87R_MXCSR` (src/jit.c).
pub(super) const X87R_MXCSR: i64 = 4;

/// C `X87R_END` (src/jit.c).
pub(super) const X87R_END: i64 = 8;

/// C `X87R_RC` (src/jit.c).
pub(super) const X87R_RC: i64 = 16;

/// C `XF_PE` (src/jit.c).
pub(super) const XF_PE: i64 = 0;

/// C `XF_PC24` (src/jit.c).
pub(super) const XF_PC24: i64 = 1;

/// C `XF_ZERO` (src/jit.c).
pub(super) const XF_ZERO: i64 = 2;

/// C `XF_ST32` (src/jit.c).
pub(super) const XF_ST32: i64 = 3;

/// C `XF_SETPE` (src/jit.c).
pub(super) const XF_SETPE: i64 = 4;

/// C `XF_TOP0` (src/jit.c).
pub(super) const XF_TOP0: i64 = 5;

/// C `XK_ADD` (src/jit.c).
pub(super) const XK_ADD: i64 = 0;

/// C `XK_SUB` (src/jit.c).
pub(super) const XK_SUB: i64 = 1;

/// C `XK_MUL` (src/jit.c).
pub(super) const XK_MUL: i64 = 2;

/// C `XK_DIV` (src/jit.c).
pub(super) const XK_DIV: i64 = 3;

/// C `XK_SQRT` (src/jit.c).
pub(super) const XK_SQRT: i64 = 4;

/// C `X87_RUN_MAX` (src/jit.c:16075).
pub(super) const X87_RUN_MAX: u64 = 64u64;

/// C `X87_SITE_MAX` (src/jit.c:16076).
pub(super) const X87_SITE_MAX: u64 = 2048u64;

/// C `X87_FRAG_MAX` (src/jit.c:16077).
pub(super) const X87_FRAG_MAX: u64 = 512u64;

/// C `X87Run` (jit.c:16078).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct X87Run {
    pub first: i16,
    pub last: i16,
    pub back: *mut u32,
    pub lv_end: u8,
    pub lmap: [i8; 8],
    pub top_end: i8,
    pub l0: [i8; 16],
    pub l0_dbl: [u8; 16],
    pub l0_dirty: u16,
    pub yc_dirty: u16,
}

const _: () = {
    assert!(core::mem::offset_of!(X87Run, first) == 0);
    assert!(core::mem::offset_of!(X87Run, last) == 2);
    assert!(core::mem::offset_of!(X87Run, back) == 8);
    assert!(core::mem::offset_of!(X87Run, lv_end) == 16);
    assert!(core::mem::offset_of!(X87Run, lmap) == 17);
    assert!(core::mem::offset_of!(X87Run, top_end) == 25);
    assert!(core::mem::offset_of!(X87Run, l0) == 26);
    assert!(core::mem::offset_of!(X87Run, l0_dbl) == 42);
    assert!(core::mem::offset_of!(X87Run, l0_dirty) == 58);
    assert!(core::mem::offset_of!(X87Run, yc_dirty) == 60);
    assert!(core::mem::size_of::<X87Run>() == 64);
    assert!(core::mem::align_of::<X87Run>() == 8);
};

impl Default for X87Run {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static X87Run[64] g_x87_run` (src/jit.c:16088).
pub(super) static G_X87_RUN: crate::util::RacyCell<[X87Run; 64]> =
    // SAFETY: all-zero bytes are a valid `[X87Run; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_x87_run` (src/jit.c:16089).
pub(super) static G_N_X87_RUN: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_cur` (src/jit.c:16089).
pub(super) static G_X87_CUR: AtomicI32 = AtomicI32::new(-1);

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:16090:8)` (jit.c:16090).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Gx87SiteT {
    pub site: *mut u32,
    pub run: i16,
    pub idx: i16,
}

const _: () = {
    assert!(core::mem::offset_of!(Gx87SiteT, site) == 0);
    assert!(core::mem::offset_of!(Gx87SiteT, run) == 8);
    assert!(core::mem::offset_of!(Gx87SiteT, idx) == 10);
    assert!(core::mem::size_of::<Gx87SiteT>() == 16);
    assert!(core::mem::align_of::<Gx87SiteT>() == 8);
};

impl Default for Gx87SiteT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:16090:8)[2048] g_x87_site` (src/jit.c:16090).
pub(super) static G_X87_SITE: crate::util::RacyCell<[Gx87SiteT; 2048]> =
    // SAFETY: all-zero bytes are a valid `[Gx87SiteT; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_x87_site` (src/jit.c:16091).
pub(super) static G_N_X87_SITE: AtomicI32 = AtomicI32::new(0);

/// C `struct (unnamed at /Users/maitr/AArchX/src/jit.c:16092:8)` (jit.c:16092).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Gx87FragT {
    pub site: *mut u32,
    pub back: *mut u32,
    pub kind: u8,
    pub op: u8,
    pub r0: u8,
    pub r1: u8,
    pub run: i16,
    pub idx: i16,
}

const _: () = {
    assert!(core::mem::offset_of!(Gx87FragT, site) == 0);
    assert!(core::mem::offset_of!(Gx87FragT, back) == 8);
    assert!(core::mem::offset_of!(Gx87FragT, kind) == 16);
    assert!(core::mem::offset_of!(Gx87FragT, op) == 17);
    assert!(core::mem::offset_of!(Gx87FragT, r0) == 18);
    assert!(core::mem::offset_of!(Gx87FragT, r1) == 19);
    assert!(core::mem::offset_of!(Gx87FragT, run) == 20);
    assert!(core::mem::offset_of!(Gx87FragT, idx) == 22);
    assert!(core::mem::size_of::<Gx87FragT>() == 24);
    assert!(core::mem::align_of::<Gx87FragT>() == 8);
};

impl Default for Gx87FragT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/jit.c:16092:8)[512] g_x87_frag` (src/jit.c:16092).
pub(super) static G_X87_FRAG: crate::util::RacyCell<[Gx87FragT; 512]> =
    // SAFETY: all-zero bytes are a valid `[Gx87FragT; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_x87_fr0` (src/jit.c:16093).
pub(super) static G_X87_FR0: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_fr1` (src/jit.c:16093).
pub(super) static G_X87_FR1: AtomicI32 = AtomicI32::new(1);

/// C `static int g_n_x87_frag` (src/jit.c:16094).
pub(super) static G_N_X87_FRAG: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_frag_open` (src/jit.c:16094).
pub(super) static G_X87_FRAG_OPEN: AtomicI32 = AtomicI32::new(0);

/// C `static int g_slow_run_last` (src/jit.c:16095).
pub(super) static G_SLOW_RUN_LAST: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_x87_nzcv` (src/jit.c:16096).
pub(super) static G_X87_NZCV: AtomicI32 = AtomicI32::new(-1);

// TODO(port): initializer at src/jit.c:16096
/// C `static int g_x87_nzcv_live` (src/jit.c:16096).
pub(super) static G_X87_NZCV_LIVE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_live` (src/jit.c:16097).
pub(super) static G_X87_LIVE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_delta` (src/jit.c:16097).
pub(super) static G_X87_DELTA: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_rc_near` (src/jit.c:16098).
pub(super) static G_X87_RC_NEAR: AtomicI32 = AtomicI32::new(0);

/// C `static int g_xlat_ftop` (src/jit.c:16105).
pub(super) static G_XLAT_FTOP: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_x87_btop` (src/jit.c:16105).
pub(super) static G_X87_BTOP: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_x87_spec` (src/jit.c:16105).
pub(super) static G_X87_SPEC: AtomicI32 = AtomicI32::new(-1);

/// C `static int8_t[8] g_x87_lane` (src/jit.c:16116).
pub(super) static G_X87_LANE: crate::util::RacyCell<[i8; 8]> =
    // SAFETY: all-zero bytes are a valid `[i8; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_x87_lanes_on` (src/jit.c:16117).
pub(super) static G_X87_LANES_ON: AtomicI32 = AtomicI32::new(0);

/// C `static uint8_t g_x87_lv` (src/jit.c:16118).
pub(super) static G_X87_LV: AtomicU8 = AtomicU8::new(0);

/// Port of C `x87_reset` (src/jit.c:16120).
pub(super) fn x87_reset() {
    todo!("port x87_reset")
}

/// Port of C `x87_mem_ok` (src/jit.c:16132).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_mem_ok(in_: *const X86Insn, o: *const X86Operand, s1: i32, s2: i32, s3: i32) -> i32 {
    todo!("port x87_mem_ok")
}

/// Port of C `x87_run_flags` (src/jit.c:16140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_run_flags(in_: *const X86Insn) -> i32 {
    todo!("port x87_run_flags")
}

/// Port of C `x87_inline_ok` (src/jit.c:16207).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_inline_ok(insn: *const X86Insn) -> i32 {
    todo!("port x87_inline_ok")
}

/// Port of C `x87_slow_at` (src/jit.c:16213).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_slow_at(b: *mut A64Buf, cond: i32, run: i32, idx: i32) {
    todo!("port x87_slow_at")
}

/// Port of C `x87_slow_if` (src/jit.c:16221).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_slow_if(b: *mut A64Buf, cond: i32) {
    todo!("port x87_slow_if")
}

/// Port of C `x87_frag_if` (src/jit.c:16226).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_frag_if(b: *mut A64Buf, cond: i32, kind: i32, op: i32) {
    todo!("port x87_frag_if")
}

/// Port of C `x87_frag_land` (src/jit.c:16239).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_frag_land(b: *mut A64Buf) {
    todo!("port x87_frag_land")
}

/// Port of C `x87_ld` (src/jit.c:16253).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_ld(b: *mut A64Buf) {
    todo!("port x87_ld")
}

/// C `static const uint32_t * g_x87_st_mark` (src/jit.c:16279).
pub(super) static G_X87_ST_MARK: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `x87_st` (src/jit.c:16280).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_st(b: *mut A64Buf) {
    todo!("port x87_st")
}

/// Port of C `x87_reload` (src/jit.c:16294).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_reload(b: *mut A64Buf) {
    todo!("port x87_reload")
}

/// Port of C `x87_top_at` (src/jit.c:16301).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_top_at(b: *mut A64Buf, rd: i32, k: i32) {
    todo!("port x87_top_at")
}

/// Port of C `x87_top` (src/jit.c:16318).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_top(b: *mut A64Buf, rd: i32) {
    todo!("port x87_top")
}

/// Port of C `x87_phys` (src/jit.c:16319).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_phys(b: *mut A64Buf, rd: i32, i: i32) {
    todo!("port x87_phys")
}

/// Port of C `x87_newtop` (src/jit.c:16320).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_newtop(b: *mut A64Buf, rd: i32) {
    todo!("port x87_newtop")
}

/// Port of C `x87_slot` (src/jit.c:16321).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_slot(b: *mut A64Buf, rd: i32, rp: i32) {
    todo!("port x87_slot")
}

/// Port of C `x87_lane_of` (src/jit.c:16322).
pub(super) fn x87_lane_of(rel: i32) -> i32 {
    todo!("port x87_lane_of")
}

/// Port of C `x87_lane_get` (src/jit.c:16328).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_lane_get(b: *mut A64Buf, rel: i32) -> i32 {
    todo!("port x87_lane_get")
}

/// Port of C `x87_lane_put` (src/jit.c:16340).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_lane_put(b: *mut A64Buf, rel: i32, v: i32) {
    todo!("port x87_lane_put")
}

/// Port of C `x87_lane_read` (src/jit.c:16348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_lane_read(b: *mut A64Buf, vd: i32, rel: i32, addr: i32) {
    todo!("port x87_lane_read")
}

/// Port of C `x87_bit` (src/jit.c:16354).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_bit(b: *mut A64Buf, rd: i32, rp: i32) {
    todo!("port x87_bit")
}

/// C `static int8_t[8] g_x87_tagk` (src/jit.c:16363).
pub(super) static G_X87_TAGK: crate::util::RacyCell<[i8; 8]> =
    // SAFETY: all-zero bytes are a valid `[i8; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int8_t[8] g_x87_xokk` (src/jit.c:16363).
pub(super) static G_X87_XOKK: crate::util::RacyCell<[i8; 8]> =
    // SAFETY: all-zero bytes are a valid `[i8; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int8_t g_x87_c1k` (src/jit.c:16363).
pub(super) static G_X87_C1K: AtomicI8 = AtomicI8::new(0);

/// Port of C `x87_rel` (src/jit.c:16365).
pub(super) fn x87_rel(i: i32) -> i32 {
    todo!("port x87_rel")
}

/// C `static int g_x87_kcarry` (src/jit.c:16366).
pub(super) static G_X87_KCARRY: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_spec_cut` (src/jit.c:16367).
pub(super) static G_X87_SPEC_CUT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_fcmov_static` (src/jit.c:16367).
pub(super) static G_X87_FCMOV_STATIC: AtomicI32 = AtomicI32::new(0);

/// Port of C `x87_know_reset` (src/jit.c:16368).
pub(super) fn x87_know_reset() {
    todo!("port x87_know_reset")
}

/// Port of C `x87_clear_c1` (src/jit.c:16374).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_clear_c1(b: *mut A64Buf) {
    todo!("port x87_clear_c1")
}

/// Port of C `x87_tag` (src/jit.c:16381).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_tag(b: *mut A64Buf, rp: i32, rt: i32, rel: i32, image: i32) {
    todo!("port x87_tag")
}

/// Port of C `x87_pop` (src/jit.c:16404).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_pop(b: *mut A64Buf) {
    todo!("port x87_pop")
}

/// Port of C `x87_copy` (src/jit.c:16424).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_copy(b: *mut A64Buf, rd: i32, rs: i32, rdrel: i32, rsrel: i32) {
    todo!("port x87_copy")
}

/// Port of C `x87_push` (src/jit.c:16471).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_push(b: *mut A64Buf, vv: i32, image: i32, rm: i32, rs: i32) {
    todo!("port x87_push")
}

/// Port of C `x87_int_image` (src/jit.c:16492).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_int_image(b: *mut A64Buf, rv: i32, rm: i32, rs: i32, rt: i32) {
    todo!("port x87_int_image")
}

/// Port of C `x87_ld_int` (src/jit.c:16505).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_ld_int(
    b: *mut A64Buf,
    insn: *const X86Insn,
    rd: i32,
    sext: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port x87_ld_int")
}

/// Port of C `x87_ld_real` (src/jit.c:16516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_ld_real(
    b: *mut A64Buf,
    insn: *const X86Insn,
    vd: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port x87_ld_real")
}

/// Port of C `x87_st_mem` (src/jit.c:16526).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_st_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    vec: i32,
    reg: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    todo!("port x87_st_mem")
}

/// Port of C `x87_result` (src/jit.c:16542).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x87_result(b: *mut A64Buf, kind: i32) {
    todo!("port x87_result")
}

/// C `FPCKPT_OFF` (src/jit.c:10525): where a batch checkpoints the XMM registers it may have to replay from.
pub(super) const FPCKPT_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, fp_ckpt) as u32;

/// Moves the low 4 or 8 bytes of `vs` into those of `vd`.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_lane_back(b: *mut A64Buf, dbl: u8, vd: i32, vs: i32) {
    // SAFETY: per the contract.
    unsafe {
        if dbl != 0 {
            a64_ins_d_d(b, vd, 0, vs, 0);
        } else {
            a64_ins_s_s(b, vd, 0, vs, 0);
        }
    }
}

/// The vector maximum of the registers in `mask` (into `acc_reg` once there are two), -1 for an empty mask; each is
/// flushed from the lane cache first when `flush`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_vmax_all(b: *mut A64Buf, mask: u16, dbl: i32, acc_reg: i32, flush: bool) -> i32 {
    let (mut first, mut acc) = (-1, -1);
    for r in 0..16u32 {
        if mask & (1 << r) == 0 {
            continue;
        }
        // SAFETY: per the contract.
        unsafe {
            if flush {
                l0_flush_reg(b, r);
            }
            let v = xmm_vreg(r);
            if first < 0 {
                first = v;
            } else {
                a64_v_fmax(b, dbl, acc_reg, if acc < 0 { first } else { acc }, v);
                acc = acc_reg;
            }
        }
    }
    if acc >= 0 { acc } else { first }
}

/// A copy of the lane cache's mapping.
fn l0_snapshot() -> ([i8; 16], [u8; 16]) {
    // SAFETY: the translator's tables, under the JIT lock.
    unsafe { (*G_L0.get(), *G_L0_DBL.get()) }
}

/// C `YMMH_OFF` (src/jit.c:11470).
pub(super) const YMMH_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, ymmh) as u32;

/// The vector register caching each ymm high half, -1 for none.
fn yc_map() -> [i8; 16] {
    // SAFETY: the translator's table, under the JIT lock.
    unsafe { *G_YC.get() }
}

/// Gives lane `t` to register `r`, flushing and forgetting whatever else it held.
///
/// # Safety
///
/// As [`l0_flush_reg`].
unsafe fn l0_take_lane(b: *mut A64Buf, t: i32, r: u32, dbl: i32) {
    // SAFETY: per the contract.
    unsafe {
        let own = (*G_L0_OWNERS.get())[t as usize - 4];
        for i in 0..16u32 {
            if own & (1 << i) != 0 && i != r {
                l0_flush_reg(b, i);
                (*G_L0.get())[i as usize] = -1;
            }
        }
        (*G_L0_OWNERS.get())[t as usize - 4] = 1 << r;
        (*G_L0.get())[r as usize] = t as i8;
        (*G_L0_DBL.get())[r as usize] = dbl as u8;
    }
}

/// The fixed lanes of a loop: register to vector register, and the width each holds.
fn l0_fixed() -> ([i8; 16], [u8; 16]) {
    // SAFETY: the translator's tables, under the JIT lock.
    unsafe { (*G_L0_FIXED_LANE.get(), *G_L0_FIXED_DBL.get()) }
}

/// Whether an op is one the lane cache translates itself, VEX or not.
fn l0_scalar_op(op: u32) -> bool {
    use crate::decode::*;
    matches!(
        op,
        OP_ADDSS
            | OP_ADDSD
            | OP_SUBSS
            | OP_SUBSD
            | OP_MULSS
            | OP_MULSD
            | OP_DIVSS
            | OP_DIVSD
            | OP_SQRTSS
            | OP_SQRTSD
            | OP_MINSS
            | OP_MINSD
            | OP_MAXSS
            | OP_MAXSD
            | OP_COMISS
            | OP_COMISD
            | OP_UCOMISS
            | OP_UCOMISD
            | OP_CVTTSS2SI
            | OP_CVTTSD2SI
            | OP_MOVSS
            | OP_MOVSDX
            | OP_MOVDDUP
    )
}
