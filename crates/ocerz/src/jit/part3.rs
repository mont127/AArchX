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

/// Port of C `emit_sse_fp_extra` (src/jit.c:12039): rcpps, rcpss, rsqrtps and rsqrtss as the interpreter computes
/// them (in full precision), and haddps, haddpd, hsubps, hsubpd, addsubps and addsubpd with addps's NaN rule
/// (OCERZ_NO_SSE_FP_EXTRA=1 interprets them).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites` and `n_exits` the block's
/// exit list; under the JIT lock.
pub(super) unsafe fn emit_sse_fp_extra(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let op = u32::from(x.op);
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || env_set!(c"OCERZ_NO_SSE_FP_EXTRA") {
            return 0;
        }
        let rcp = op == OP_RCPPS || op == OP_RCPSS;
        let rsqrt = op == OP_RSQRTPS || op == OP_RSQRTSS;
        let scalar = op == OP_RCPSS || op == OP_RSQRTSS;
        let dbl = i32::from(op == OP_HADDPD || op == OP_HSUBPD || op == OP_ADDSUBPD);
        let dr = u32::from(d.reg);
        l0_drop_for_packed(b, dr, s);
        let mut vb = emit_sse_operand(b, insn, s, if scalar { 4 } else { 16 }, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        if rcp || rsqrt {
            a64_mov_imm64(b, JTU, 0x3f80_0000);
            let mut src = vb;
            if scalar {
                a64_fmov_v_from_x(b, 0, VX3, JTU);
                if rsqrt {
                    a64_fsqrt_s(b, 0, VX2, vb);
                    src = VX2;
                }
                a64_fdiv_s(b, 0, VX2, VX3, src);
                emit_xmm_st_lo(b, 4, VX2, dr);
            } else {
                a64_v_dup_gpr(b, 4, VX3, JTU);
                if rsqrt {
                    a64_v_fsqrt(b, 0, VX2, vb);
                    src = VX2;
                }
                let vd = xmm_dst_reg(dr, VX2);
                a64_v_fdiv(b, 0, vd, VX3, src);
                if vd == VX2 {
                    emit_xmm_st(b, VX2, dr);
                }
            }
            return 1;
        }
        let mut va = emit_xmm_in(b, dr);
        let esz = if dbl != 0 { 3 } else { 2 };
        if op == OP_ADDSUBPS || op == OP_ADDSUBPD {
            a64_v_fsub(b, dbl, VX2, va, vb);
            a64_v_fadd(b, dbl, VX3, va, vb);
            if dbl != 0 {
                a64_v_ext(b, VX3, VX3, VX3, 8);
            } else {
                a64_v_rev64_4s(b, VX3, VX3);
            }
            a64_v_trn(b, esz, 0, VX2, VX2, VX3);
        } else {
            a64_v_uzp(b, esz, 1, VX2, va, vb);
            a64_v_uzp(b, esz, 0, VX0, va, vb);
            a64_v_mov(b, VX1, VX2);
            va = VX0;
            vb = VX1;
            if op == OP_HADDPS || op == OP_HADDPD {
                a64_v_fadd(b, dbl, VX2, va, vb);
            } else {
                a64_v_fsub(b, dbl, VX2, va, vb);
            }
        }
        if !nan_is_free() {
            emit_nan_fix_packed2(b, dbl, VX2, va, vb, VX3, VX3);
        }
        emit_xmm_st(b, VX2, dr);
    }
    1
}

/// Port of C `emit_v_lanemask` (src/jit.c:12103): all ones in the lanes `bits` selects, zero in the others.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_v_lanemask(b: *mut A64Buf, vd: i32, dbl: i32, bits: u32) {
    let pick = |bit: u32, v: u64| if bits & bit != 0 { v } else { 0 };
    let (lo, hi) = if dbl != 0 {
        (pick(1, u64::MAX), pick(2, u64::MAX))
    } else {
        (
            pick(1, 0xffff_ffff) | pick(2, 0xffff_ffff << 32),
            pick(4, 0xffff_ffff) | pick(8, 0xffff_ffff << 32),
        )
    };
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, JTU, lo);
        a64_fmov_v_from_x(b, 1, vd, JTU);
        a64_mov_imm64(b, JTU, hi);
        a64_ins_gpr(b, 8, vd, 1, JTU);
    }
}

/// Port of C `emit_sse_dpp` (src/jit.c:12118): dpps and dppd as the interpreter computes them
/// (OCERZ_NO_INLINE_DPP=1 interprets them).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_dpp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_DPPD, OPK_IMM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if x.nops != 3
            || u32::from(d.kind) != OPK_XMM
            || u32::from(x.ops[2].kind) != OPK_IMM
            || env_set!(c"OCERZ_NO_INLINE_DPP")
        {
            return 0;
        }
        let dbl = i32::from(u32::from(x.op) == OP_DPPD);
        let imm = x.ops[2].imm as u32 & 0xff;
        let lanes: u32 = if dbl != 0 { 3 } else { 15 };
        let pm = (imm >> 4) & lanes;
        let rm = imm & lanes;
        let dr = u32::from(d.reg);
        l0_drop_for_packed(b, dr, s);
        let vb = emit_sse_operand(b, insn, s, 16, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let va = emit_xmm_in(b, dr);
        a64_v_fmul(b, dbl, VX2, va, vb);
        if pm != lanes {
            emit_v_lanemask(b, VX3, dbl, pm);
            a64_v_and(b, VX2, VX2, VX3);
        }
        a64_v_faddp(b, dbl, VX2, VX2, VX2);
        if dbl == 0 {
            a64_v_faddp(b, 0, VX2, VX2, VX2);
        }
        if rm != lanes {
            emit_v_lanemask(b, VX3, dbl, rm);
            a64_v_and(b, VX2, VX2, VX3);
        }
        emit_xmm_st(b, VX2, dr);
    }
    1
}

/// Port of C `emit_sse_fparith` (src/jit.c:12150): SSE add, sub, mul, div, max, min and sqrt, scalar and packed,
/// with x86's NaN results (OCERZ_INEXACT_NAN=1 takes the host's).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_fparith(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::OPK_XMM;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let Some((kind, is_dbl, packed)) = sse_fp_shape(u32::from(x.op)) else {
            return 0;
        };
        let dbl = i32::from(is_dbl);
        let esz = if is_dbl { 8 } else { 4 };
        let inexact_nan = nan_is_free();
        let dr = u32::from(d.reg);
        let sr = u32::from(s.reg);
        let dst_pinned = xmm_is_pinned(dr) != 0;
        let vb;
        if u32::from(s.kind) == OPK_XMM && xmm_is_pinned(sr) != 0 {
            vb = if packed { xmm_vreg(sr) } else { l0_src2(b, sr, dbl) };
        } else {
            if emit_sse_src(b, insn, s, if packed { 16 } else { esz }, VX1, exit_sites, n_exits) == 0 {
                return 0;
            }
            vb = VX1;
        }
        if packed {
            l0_drop_for_packed(b, dr, s);
        }
        if kind == FpOp::Sqrt {
            if inexact_nan {
                if packed {
                    let vd = xmm_dst_reg(dr, VX2);
                    a64_v_fsqrt(b, dbl, vd, vb);
                    if vd == VX2 {
                        emit_xmm_st(b, VX2, dr);
                    }
                } else {
                    let t = scalar_result_reg(b, dr, dbl);
                    a64_fsqrt_s(b, dbl, t, vb);
                    emit_xmm_st_lo(b, esz, t, dr);
                }
                return 1;
            }
            if packed {
                a64_v_fsqrt(b, dbl, VX2, vb);
                emit_nan_fix_packed2(b, dbl, VX2, vb, vb, VX3, VX0);
                emit_xmm_st(b, VX2, dr);
            } else {
                let t = scalar_result_reg(b, dr, dbl);
                let mut fb = vb;
                if t == vb {
                    emit_s_mov(b, dbl, VX3, vb);
                    fb = VX3;
                }
                a64_fsqrt_s(b, dbl, t, vb);
                let merge = t != VX2 && scalar_cvt_follows(dr, dbl) != 0;
                G_SCALAR_MERGE_NEXT.store(i32::from(merge), Relaxed);
                emit_nan_fix_scalar2(b, dbl, t, fb, fb);
                emit_xmm_st_lo(b, esz, t, dr);
            }
            return 1;
        }
        let va;
        if dst_pinned {
            va = if packed { xmm_vreg(dr) } else { l0_src2(b, dr, dbl) };
        } else {
            emit_xmm_ld(b, VX0, dr);
            va = VX0;
        }
        if kind == FpOp::Max || kind == FpOp::Min {
            if packed {
                if kind == FpOp::Max {
                    a64_v_fcmgt(b, dbl, VX2, va, vb);
                } else {
                    a64_v_fcmgt(b, dbl, VX2, vb, va);
                }
                if va == xmm_vreg(dr) && dst_pinned {
                    a64_v_bif(b, va, vb, VX2);
                } else {
                    a64_v_bsl(b, VX2, va, vb);
                    emit_xmm_st(b, VX2, dr);
                }
            } else {
                let t = scalar_result_reg(b, dr, dbl);
                a64_fcmp(b, dbl, va, vb);
                a64_fcsel(
                    b,
                    dbl,
                    t,
                    va,
                    vb,
                    if kind == FpOp::Max { A64_GT } else { A64_MI } as i32,
                );
                emit_xmm_st_lo(b, esz, t, dr);
            }
            return 1;
        }
        if inexact_nan && packed && dst_pinned {
            emit_v_fp(b, kind, dbl, va, va, vb);
            return 1;
        }
        if packed {
            emit_v_fp(b, kind, dbl, VX2, va, vb);
            emit_nan_fix_packed2(b, dbl, VX2, va, vb, VX3, VX3);
            emit_xmm_st(b, VX2, dr);
        } else if inexact_nan {
            let t = scalar_result_reg(b, dr, dbl);
            emit_s_fp(b, kind, dbl, t, va, vb);
            emit_xmm_st_lo(b, esz, t, dr);
        } else {
            let t = scalar_result_reg(b, dr, dbl);
            let (mut fa, mut fb) = (va, vb);
            if t == va || t == vb {
                emit_s_mov(b, dbl, VX3, if t == va { va } else { vb });
                if t == va {
                    fa = VX3;
                }
                if t == vb {
                    fb = VX3;
                }
            }
            emit_s_fp(b, kind, dbl, t, va, vb);
            let merge = t != VX2 && scalar_cvt_follows(dr, dbl) != 0;
            G_SCALAR_MERGE_NEXT.store(i32::from(merge), Relaxed);
            emit_nan_fix_scalar2(b, dbl, t, fa, fb);
            emit_xmm_st_lo(b, esz, t, dr);
        }
    }
    1
}

/// C `SIK_XOR` (src/jit.c).
pub(super) const SIK_XOR: i32 = 1;

/// C `SIK_AND` (src/jit.c).
pub(super) const SIK_AND: i32 = 2;

/// C `SIK_OR` (src/jit.c).
pub(super) const SIK_OR: i32 = 3;

/// C `SIK_ANDN` (src/jit.c).
pub(super) const SIK_ANDN: i32 = 4;

/// C `SIK_ADD` (src/jit.c).
pub(super) const SIK_ADD: i32 = 5;

/// C `SIK_SUB` (src/jit.c).
pub(super) const SIK_SUB: i32 = 6;

/// C `SIK_CMPEQ` (src/jit.c).
pub(super) const SIK_CMPEQ: i32 = 7;

/// C `SIK_CMPGT` (src/jit.c).
pub(super) const SIK_CMPGT: i32 = 8;

/// C `SIK_UMIN` (src/jit.c).
pub(super) const SIK_UMIN: i32 = 9;

/// C `SIK_UMAX` (src/jit.c).
pub(super) const SIK_UMAX: i32 = 10;

/// C `SIK_SMIN` (src/jit.c).
pub(super) const SIK_SMIN: i32 = 11;

/// C `SIK_SMAX` (src/jit.c).
pub(super) const SIK_SMAX: i32 = 12;

/// C `SIK_MUL` (src/jit.c).
pub(super) const SIK_MUL: i32 = 13;

/// C `SIK_UQADD` (src/jit.c).
pub(super) const SIK_UQADD: i32 = 14;

/// C `SIK_UQSUB` (src/jit.c).
pub(super) const SIK_UQSUB: i32 = 15;

/// C `SIK_SQADD` (src/jit.c).
pub(super) const SIK_SQADD: i32 = 16;

/// C `SIK_SQSUB` (src/jit.c).
pub(super) const SIK_SQSUB: i32 = 17;

/// C `SIK_AVG` (src/jit.c).
pub(super) const SIK_AVG: i32 = 18;

/// C `SIK_MADDWD` (src/jit.c).
pub(super) const SIK_MADDWD: i32 = 19;

/// C `SIK_MULHRSW` (src/jit.c).
pub(super) const SIK_MULHRSW: i32 = 20;

/// C `SIK_PACKSSDW` (src/jit.c).
pub(super) const SIK_PACKSSDW: i32 = 21;

/// C `SIK_PACKUSWB` (src/jit.c).
pub(super) const SIK_PACKUSWB: i32 = 22;

/// C `SIK_MULUDQ` (src/jit.c).
pub(super) const SIK_MULUDQ: i32 = 23;

/// C `SIK_MULHW` (src/jit.c).
pub(super) const SIK_MULHW: i32 = 24;

/// C `SIK_MULHUW` (src/jit.c).
pub(super) const SIK_MULHUW: i32 = 25;

/// C `SIK_PACKSSWB` (src/jit.c).
pub(super) const SIK_PACKSSWB: i32 = 26;

/// C `SIK_PACKUSDW` (src/jit.c).
pub(super) const SIK_PACKUSDW: i32 = 27;

/// C `SIK_MULDQ` (src/jit.c).
pub(super) const SIK_MULDQ: i32 = 28;

/// C `SIK_SADBW` (src/jit.c).
pub(super) const SIK_SADBW: i32 = 29;

/// C `SIK_MADDUBSW` (src/jit.c).
pub(super) const SIK_MADDUBSW: i32 = 30;

/// C `SIK_ABS` (src/jit.c).
pub(super) const SIK_ABS: i32 = 31;

/// C `SIK_SIGN` (src/jit.c).
pub(super) const SIK_SIGN: i32 = 32;

/// C `SIK_HADD` (src/jit.c).
pub(super) const SIK_HADD: i32 = 33;

/// C `SIK_HSUB` (src/jit.c).
pub(super) const SIK_HSUB: i32 = 34;

/// C `SIK_HADDS` (src/jit.c).
pub(super) const SIK_HADDS: i32 = 35;

/// C `SIK_HSUBS` (src/jit.c).
pub(super) const SIK_HSUBS: i32 = 36;

/// Port of C `sse_int_kind` (src/jit.c:12292): the integer or bitwise operation an op does (SIK_*, 0 none), and
/// its element size's log2 in `esz`.
///
/// # Safety
///
/// `esz` writable.
pub(super) unsafe fn sse_int_kind(op: u32, esz: *mut i32) -> i32 {
    use crate::decode::*;
    let (kind, size) = match op {
        OP_PXOR | OP_XORPS => (SIK_XOR, 0),
        OP_PAND | OP_ANDPS => (SIK_AND, 0),
        OP_POR | OP_ORPS => (SIK_OR, 0),
        OP_PANDN | OP_ANDNPS => (SIK_ANDN, 0),
        OP_PADDB => (SIK_ADD, 0),
        OP_PADDW => (SIK_ADD, 1),
        OP_PADDD => (SIK_ADD, 2),
        OP_PADDQ => (SIK_ADD, 3),
        OP_PSUBB => (SIK_SUB, 0),
        OP_PSUBW => (SIK_SUB, 1),
        OP_PSUBD => (SIK_SUB, 2),
        OP_PSUBQ => (SIK_SUB, 3),
        OP_PCMPEQB => (SIK_CMPEQ, 0),
        OP_PCMPEQW => (SIK_CMPEQ, 1),
        OP_PCMPEQD => (SIK_CMPEQ, 2),
        OP_PCMPEQQ => (SIK_CMPEQ, 3),
        OP_PCMPGTB => (SIK_CMPGT, 0),
        OP_PCMPGTW => (SIK_CMPGT, 1),
        OP_PCMPGTD => (SIK_CMPGT, 2),
        OP_PCMPGTQ => (SIK_CMPGT, 3),
        OP_PMINUB => (SIK_UMIN, 0),
        OP_PMINUW => (SIK_UMIN, 1),
        OP_PMINUD => (SIK_UMIN, 2),
        OP_PMAXUB => (SIK_UMAX, 0),
        OP_PMAXUW => (SIK_UMAX, 1),
        OP_PMAXUD => (SIK_UMAX, 2),
        OP_PMINSB => (SIK_SMIN, 0),
        OP_PMINSW => (SIK_SMIN, 1),
        OP_PMINSD => (SIK_SMIN, 2),
        OP_PMAXSB => (SIK_SMAX, 0),
        OP_PMAXSW => (SIK_SMAX, 1),
        OP_PMAXSD => (SIK_SMAX, 2),
        OP_PMULLW => (SIK_MUL, 1),
        OP_PMULLD => (SIK_MUL, 2),
        OP_PADDUSB => (SIK_UQADD, 0),
        OP_PADDUSW => (SIK_UQADD, 1),
        OP_PSUBUSB => (SIK_UQSUB, 0),
        OP_PSUBUSW => (SIK_UQSUB, 1),
        OP_PADDSB => (SIK_SQADD, 0),
        OP_PADDSW => (SIK_SQADD, 1),
        OP_PSUBSB => (SIK_SQSUB, 0),
        OP_PSUBSW => (SIK_SQSUB, 1),
        OP_PAVGB => (SIK_AVG, 0),
        OP_PAVGW => (SIK_AVG, 1),
        OP_PMADDWD => (SIK_MADDWD, 0),
        OP_PMULHRSW => (SIK_MULHRSW, 0),
        OP_PACKSSDW => (SIK_PACKSSDW, 0),
        OP_PACKUSWB => (SIK_PACKUSWB, 0),
        OP_PMULUDQ => (SIK_MULUDQ, 0),
        OP_PMULHW => (SIK_MULHW, 1),
        OP_PMULHUW => (SIK_MULHUW, 1),
        OP_PACKSSWB => (SIK_PACKSSWB, 0),
        OP_PACKUSDW => (SIK_PACKUSDW, 0),
        OP_PMULDQ => (SIK_MULDQ, 0),
        OP_PSADBW => (SIK_SADBW, 0),
        OP_PMADDUBSW => (SIK_MADDUBSW, 0),
        OP_PABSB => (SIK_ABS, 0),
        OP_PABSW => (SIK_ABS, 1),
        OP_PABSD => (SIK_ABS, 2),
        OP_PSIGNB => (SIK_SIGN, 0),
        OP_PSIGNW => (SIK_SIGN, 1),
        OP_PSIGND => (SIK_SIGN, 2),
        OP_PHADDW => (SIK_HADD, 1),
        OP_PHADDD => (SIK_HADD, 2),
        OP_PHSUBW => (SIK_HSUB, 1),
        OP_PHSUBD => (SIK_HSUB, 2),
        OP_PHADDSW => (SIK_HADDS, 1),
        OP_PHSUBSW => (SIK_HSUBS, 1),
        _ => (0, 0),
    };
    // SAFETY: per the contract.
    unsafe { *esz = size };
    kind
}

/// Port of C `sse_int_self_zero` (src/jit.c:12339): whether the operation of a register with itself is zero.
pub(super) fn sse_int_self_zero(kind: i32) -> i32 {
    i32::from(matches!(
        kind,
        SIK_XOR | SIK_ANDN | SIK_SUB | SIK_CMPGT | SIK_UQSUB | SIK_SQSUB
    ))
}

/// Port of C `emit_sse_int_op` (src/jit.c:12344): the operation `kind` on `va` and `vb` into `vd`, VX2 and VX3 as
/// scratch.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_sse_int_op(b: *mut A64Buf, kind: i32, esz: i32, vd: i32, va: i32, vb: i32) {
    // SAFETY: per the contract.
    unsafe {
        match kind {
            SIK_XOR => a64_v_eor(b, vd, va, vb),
            SIK_AND => a64_v_and(b, vd, va, vb),
            SIK_OR => a64_v_orr(b, vd, va, vb),
            SIK_ANDN => a64_v_bic(b, vd, vb, va),
            SIK_ADD => a64_v_add(b, esz, vd, va, vb),
            SIK_SUB => a64_v_sub(b, esz, vd, va, vb),
            SIK_CMPEQ => a64_v_cmeq(b, esz, vd, va, vb),
            SIK_CMPGT => a64_v_cmgt(b, esz, vd, va, vb),
            SIK_UMIN => a64_v_umin(b, esz, vd, va, vb),
            SIK_UMAX => a64_v_umax(b, esz, vd, va, vb),
            SIK_SMIN => a64_v_smin(b, esz, vd, va, vb),
            SIK_SMAX => a64_v_smax(b, esz, vd, va, vb),
            SIK_MUL => a64_v_mul(b, esz, vd, va, vb),
            SIK_UQADD => a64_v_uqadd(b, esz, vd, va, vb),
            SIK_UQSUB => a64_v_uqsub(b, esz, vd, va, vb),
            SIK_SQADD => a64_v_sqadd(b, esz, vd, va, vb),
            SIK_SQSUB => a64_v_sqsub(b, esz, vd, va, vb),
            SIK_MADDWD => {
                a64_v_smull_h(b, 0, VX2, va, vb);
                a64_v_smull_h(b, 1, VX3, va, vb);
                a64_v_addp_4s(b, vd, VX2, VX3);
            }
            SIK_MULHRSW => {
                a64_v_smull_h(b, 0, VX2, va, vb);
                a64_v_smull_h(b, 1, VX3, va, vb);
                a64_v_rshrn_s15(b, 0, vd, VX2);
                a64_v_rshrn_s15(b, 1, vd, VX3);
            }
            SIK_PACKSSDW => {
                a64_v_sqxtn_s(b, 0, VX2, va);
                a64_v_sqxtn_s(b, 1, VX2, vb);
                a64_v_mov(b, vd, VX2);
            }
            SIK_PACKUSWB => {
                a64_v_sqxtun_h(b, 0, VX2, va);
                a64_v_sqxtun_h(b, 1, VX2, vb);
                a64_v_mov(b, vd, VX2);
            }
            SIK_MULUDQ => {
                a64_v_xtn(b, 2, VX2, va);
                a64_v_xtn(b, 2, VX3, vb);
                a64_v_umull_s(b, vd, VX2, VX3);
            }
            SIK_MULHW | SIK_MULHUW => {
                if kind == SIK_MULHW {
                    a64_v_smull_h(b, 0, VX2, va, vb);
                    a64_v_smull_h(b, 1, VX3, va, vb);
                } else {
                    a64_v_umull_h(b, 0, VX2, va, vb);
                    a64_v_umull_h(b, 1, VX3, va, vb);
                }
                a64_v_uzp(b, 1, 1, vd, VX2, VX3);
            }
            SIK_PACKSSWB => {
                a64_v_sqxtn_h(b, 0, VX2, va);
                a64_v_sqxtn_h(b, 1, VX2, vb);
                a64_v_mov(b, vd, VX2);
            }
            SIK_PACKUSDW => {
                a64_v_sqxtun_s(b, 0, VX2, va);
                a64_v_sqxtun_s(b, 1, VX2, vb);
                a64_v_mov(b, vd, VX2);
            }
            SIK_MULDQ => {
                a64_v_xtn(b, 2, VX2, va);
                a64_v_xtn(b, 2, VX3, vb);
                a64_v_smull_s(b, vd, VX2, VX3);
            }
            SIK_SADBW => {
                a64_v_uabd(b, 0, VX2, va, vb);
                a64_v_uaddlp(b, 0, VX2, VX2);
                a64_v_uaddlp(b, 1, VX2, VX2);
                a64_v_uaddlp(b, 2, vd, VX2);
            }
            SIK_MADDUBSW => {
                a64_v_xtl(b, 0, 1, VX2, va);
                a64_v_xtl(b, 1, 1, VX3, vb);
                a64_v_mul(b, 1, VX2, VX2, VX3);
                a64_v_xtl2(b, 1, 1, VX3, vb);
                a64_v_xtl2(b, 0, 1, vd, va);
                a64_v_mul(b, 1, vd, vd, VX3);
                a64_v_uzp(b, 1, 1, VX3, VX2, vd);
                a64_v_uzp(b, 1, 0, VX2, VX2, vd);
                a64_v_sqadd(b, 1, vd, VX2, VX3);
            }
            SIK_ABS => a64_v_abs(b, esz, vd, vb),
            SIK_SIGN => {
                a64_v_sshr_imm(b, esz, VX2, vb, (8 << esz) - 1);
                a64_v_neg(b, esz, VX3, va);
                a64_v_bsl(b, VX2, VX3, va);
                a64_v_cmeq0(b, esz, VX3, vb);
                a64_v_bic(b, vd, VX2, VX3);
            }
            SIK_HADD => a64_v_addp(b, esz, vd, va, vb),
            SIK_HSUB | SIK_HADDS | SIK_HSUBS => {
                a64_v_uzp(b, esz, 0, VX2, va, vb);
                a64_v_uzp(b, esz, 1, VX3, va, vb);
                if kind == SIK_HSUB {
                    a64_v_sub(b, esz, vd, VX2, VX3);
                } else if kind == SIK_HADDS {
                    a64_v_sqadd(b, esz, vd, VX2, VX3);
                } else {
                    a64_v_sqsub(b, esz, vd, VX2, VX3);
                }
            }
            _ => a64_v_urhadd(b, esz, vd, va, vb),
        }
    }
}

/// Port of C `emit_sse_bitwise` (src/jit.c:12454): the integer and bitwise SSE ops.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_bitwise(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::OPK_XMM;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let mut esz = 0;
        let kind = sse_int_kind(u32::from(x.op), &raw mut esz);
        if kind == 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        if u32::from(s.kind) == OPK_XMM && s.reg == d.reg && sse_int_self_zero(kind) != 0 {
            let vd = xmm_dst_reg(dr, VX0);
            a64_v_zero(b, vd);
            if vd == VX0 {
                emit_xmm_st(b, VX0, dr);
            }
            return 1;
        }
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let vd = xmm_dst_reg(dr, VX0);
        if vd == VX0 {
            emit_xmm_ld(b, VX0, dr);
        }
        emit_sse_int_op(b, kind, esz, vd, vd, vb);
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_sse_pblendw_palignr` (src/jit.c:12475): pblendw and the XMM palignr.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_pblendw_palignr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 3 || sse_enabled() == 0 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_XMM || x.vex != 0 {
            return 0;
        }
        let imm = x.ops[2].imm as u32 & 0xff;
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        if vd == VX0 {
            emit_xmm_ld(b, VX0, dr);
        }
        if u32::from(x.op) == crate::decode::OP_PBLENDW {
            for i in 0..8 {
                if imm & (1 << i) != 0 {
                    a64_ins_h_h(b, vd, i, vb, i);
                }
            }
        } else if imm < 16 {
            a64_v_ext(b, VX2, vb, vd, imm as i32);
            a64_v_mov(b, vd, VX2);
        } else if imm < 32 {
            a64_v_zero(b, VX3);
            a64_v_ext(b, VX2, vd, VX3, imm as i32 - 16);
            a64_v_mov(b, vd, VX2);
        } else {
            a64_v_zero(b, vd);
        }
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_sse_pshuflhw` (src/jit.c:12503): pshuflw and pshufhw.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_pshuflhw(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_IMM, OPK_MEM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 3 || u32::from(x.ops[2].kind) != OPK_IMM {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM || !matches!(u32::from(s.kind), OPK_XMM | OPK_MEM) {
            return 0;
        }
        let imm = x.ops[2].imm as u32 & 0xff;
        let base = if u32::from(x.op) == crate::decode::OP_PSHUFHW {
            4
        } else {
            0
        };
        let vs = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vs < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        let mut from = vs;
        if vs == vd {
            a64_v_mov(b, VX2, vs);
            from = VX2;
        } else {
            a64_v_mov(b, vd, vs);
        }
        for i in 0..4 {
            let sel = ((imm >> (2 * i)) & 3) as i32;
            if sel == i {
                continue;
            }
            a64_ins_h_h(b, vd, base + i, from, base + sel);
        }
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_sse_bytesh` (src/jit.c:12526): pslldq and psrldq of a pinned register.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_bytesh(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::decode::{OPK_IMM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, c) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || u32::from(c.kind) != OPK_IMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let n = c.imm as u32 & 0xff;
        let vd = xmm_vreg(dr);
        if n == 0 {
            return 1;
        }
        if n >= 16 {
            a64_v_zero(b, vd);
            return 1;
        }
        a64_v_zero(b, VX2);
        if u32::from(x.op) == crate::decode::OP_PSRLDQ {
            a64_v_ext(b, vd, vd, VX2, n as i32);
        } else {
            a64_v_ext(b, vd, VX2, vd, 16 - n as i32);
        }
    }
    1
}

/// Port of C `emit_sse_blendp` (src/jit.c:12540): blendps and blendpd.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_blendp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 3 || u32::from(x.ops[2].kind) != crate::decode::OPK_IMM {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_XMM {
            return 0;
        }
        let imm = x.ops[2].imm as u32 & 0xff;
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        if vd == VX0 {
            emit_xmm_ld(b, VX0, dr);
        }
        if u32::from(x.op) == crate::decode::OP_BLENDPD {
            for i in 0..2 {
                if imm & (1 << i) != 0 {
                    a64_ins_d_d(b, vd, i, vb, i);
                }
            }
        } else {
            for i in 0..4 {
                if imm & (1 << i) != 0 {
                    a64_ins_s_s(b, vd, i, vb, i);
                }
            }
        }
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_sse_movsdup` (src/jit.c:12561): movsldup and movshdup.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_movsdup(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 2 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_XMM {
            return 0;
        }
        let vs = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vs < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        a64_v_trn(
            b,
            2,
            i32::from(u32::from(x.op) == crate::decode::OP_MOVSHDUP),
            vd,
            vs,
            vs,
        );
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_sse_movmskp` (src/jit.c:12578): movmskps and movmskpd, of 16 or 32 bytes
/// (OCERZ_NO_VMOVMSK256=1 interprets the latter).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_movmskp(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::decode::{OP_MOVMSKPD, OPK_REG, OPK_XMM, VEX_L};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 2 || G_N_RASLIT.load(Relaxed) as u64 >= RASLIT_MAX {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let sr = u32::from(s.reg);
        if u32::from(s.kind) != OPK_XMM || xmm_is_pinned(sr) == 0 {
            return 0;
        }
        let dreg = u32::from(d.reg);
        let ds = pin_slot(dreg);
        if ds < 0 || (rsp_is_ptr() != 0 && dreg == crate::cpu::RSP) {
            return 0;
        }
        l0_flush_reg(b, sr);
        let dbl = u32::from(x.op) == OP_MOVMSKPD;
        let wide = u64::from(x.vex) & VEX_L != 0;
        if wide && env_set!(c"OCERZ_NO_VMOVMSK256") {
            return 0;
        }
        // the weight of each lane's sign bit
        let (lo, hi) = if dbl {
            (1, 2)
        } else {
            (0x0000_0002_0000_0001, 0x0000_0008_0000_0004)
        };
        push_v_literal(b, VX1, lo, hi);
        // the signs of `vn`, weighted and summed into `vd`
        let sum = |b: *mut A64Buf, vd: i32, vn: i32| {
            if dbl {
                a64_v_sshr_2d(b, vd, vn, 63);
            } else {
                a64_v_sshr_4s(b, vd, vn, 31);
            }
            a64_v_and(b, vd, vd, VX1);
            if dbl {
                a64_addp_d(b, vd, vd);
            } else {
                a64_v_addv_4s(b, vd, vd);
            }
        };
        sum(b, VX0, xmm_vreg(sr));
        if wide {
            // vmovmskps/pd ymm: the upper half's bits above the lower's
            emit_ymmh_ld(b, VX2, sr);
            sum(b, VX2, VX2);
            a64_fmov_x_from_v(b, 0, JT0, VX0);
            a64_fmov_x_from_v(b, 0, JT1, VX2);
            a64_orr_reg(b, 0, pin_hreg(ds), JT0, JT1, if dbl { 2 } else { 4 });
            return 1;
        }
        a64_fmov_x_from_v(b, 0, pin_hreg(ds), VX0);
    }
    1
}

/// Port of C `emit_sse_cmpp` (src/jit.c:12619): cmpps and cmppd.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_cmpp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 3 || u32::from(x.ops[2].kind) != crate::decode::OPK_IMM {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_XMM {
            return 0;
        }
        let dbl = i32::from(u32::from(x.op) == crate::decode::OP_CMPPD);
        let pred = x.ops[2].imm as u32 & 7;
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        if vd == VX0 {
            emit_xmm_ld(b, VX0, dr);
        }
        match pred {
            0 => a64_v_fcmeq(b, dbl, vd, vd, vb),
            1 => a64_v_fcmgt(b, dbl, vd, vb, vd),
            2 => a64_v_fcmge(b, dbl, vd, vb, vd),
            3 => {
                a64_v_fcmeq(b, dbl, VX2, vd, vd);
                a64_v_fcmeq(b, dbl, VX3, vb, vb);
                a64_v_and(b, VX2, VX2, VX3);
                a64_v_not(b, vd, VX2);
            }
            4 => {
                a64_v_fcmeq(b, dbl, vd, vd, vb);
                a64_v_not(b, vd, vd);
            }
            5 => {
                a64_v_fcmgt(b, dbl, vd, vb, vd);
                a64_v_not(b, vd, vd);
            }
            6 => {
                a64_v_fcmge(b, dbl, vd, vb, vd);
                a64_v_not(b, vd, vd);
            }
            _ => {
                a64_v_fcmeq(b, dbl, VX2, vd, vd);
                a64_v_fcmeq(b, dbl, VX3, vb, vb);
                a64_v_and(b, vd, VX2, VX3);
            }
        }
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_sse_cvtpd2dq` (src/jit.c:12652): cvtpd2dq and cvttpd2dq: a lane out of int32's range, NaN
/// included, gets the integer indefinite (OCERZ_NO_CVTPD2DQ=1 interprets them).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_cvtpd2dq(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if x.nops != 2 || u32::from(d.kind) != crate::decode::OPK_XMM || env_set!(c"OCERZ_NO_CVTPD2DQ") {
            return 0;
        }
        let vs = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vs < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        let mut src = vs;
        if u32::from(x.op) == crate::decode::OP_CVTPD2DQ {
            a64_v_frint(b, 1, 4, VX3, vs);
            src = VX3;
        }
        a64_mov_imm64(b, JTU, 0x41e0_0000_0000_0000);
        a64_v_dup_gpr(b, 8, VX2, JTU);
        a64_v_fcmgt(b, 1, VX2, VX2, src);
        a64_mov_imm64(b, JTU, 0xc1e0_0000_0020_0000);
        a64_v_dup_gpr(b, 8, VX0, JTU);
        a64_v_fcmgt(b, 1, VX0, src, VX0);
        a64_v_and(b, VX2, VX2, VX0);
        a64_v_fcvtzs_2d(b, VX0, src);
        a64_v_xtn(b, 2, VX0, VX0);
        a64_v_xtn(b, 2, VX2, VX2);
        a64_mov_imm64(b, JTU, 0x8000_0000_8000_0000);
        a64_fmov_v_from_x(b, 1, VX3, JTU);
        a64_v_bit(b, VX3, VX0, VX2);
        if vd != VX3 {
            a64_v_mov(b, vd, VX3);
        }
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_sse_cvtp` (src/jit.c:12682): the packed conversions.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_cvtp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 2 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let op = u32::from(x.op);
        let half = op == OP_CVTDQ2PD || op == OP_CVTPS2PD;
        let vs = emit_sse_src_reg(b, insn, s, if half { 8 } else { 16 }, VX1, exit_sites, n_exits);
        if vs < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        if op == OP_CVTDQ2PD {
            a64_v_xtl(b, 1, 4, VX2, vs);
            a64_v_scvtf_2d(b, vd, VX2);
        } else if op == OP_CVTPS2PD {
            a64_v_fcvtl(b, vd, vs);
        } else if op == OP_CVTPD2PS {
            a64_v_fcvtn(b, vd, vs);
        } else {
            let mut src = vs;
            if op == OP_CVTPS2DQ {
                a64_v_frint(b, 0, 4, VX3, vs);
                src = VX3;
            }
            a64_v_movi_s_lsl24(b, VX2, 0x4f);
            a64_v_fcmgt(b, 0, VX2, VX2, src);
            a64_v_fcvtzs_4s(b, VX3, src);
            a64_v_movi_s_lsl24(b, vd, 0x80);
            a64_v_bit(b, vd, VX3, VX2);
        }
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_v_literal` (src/jit.c:12711).
///
/// # Safety
///
/// As [`push_v_literal`].
pub(super) unsafe fn emit_v_literal(b: *mut A64Buf, vt: i32, lo: u64, hi: u64) {
    // SAFETY: per the contract.
    unsafe { push_v_literal(b, vt, lo, hi) };
}

/// Port of C `emit_sse_aes` (src/jit.c:12723): the AES round, key-generation and inverse-mix-columns ops on the
/// host's AES instructions.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_aes(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let op = u32::from(x.op);
        let kga = op == OP_AESKEYGENASSIST;
        if x.nops != if kga { 3 } else { 2 } {
            return 0;
        }
        if kga && (u32::from(x.ops[2].kind) != OPK_IMM || G_N_RASLIT.load(Relaxed) as u64 + 2 > RASLIT_MAX) {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        let need_d = op != OP_AESIMC && !kga;
        if vd == VX0 && need_d {
            emit_xmm_ld(b, VX0, dr);
        }
        match op {
            OP_AESENC | OP_AESENCLAST => {
                a64_v_zero(b, VX3);
                a64_aese(b, VX3, vd);
                if op == OP_AESENC {
                    a64_aesmc(b, VX3, VX3);
                }
                a64_v_eor(b, vd, VX3, vb);
            }
            OP_AESDEC | OP_AESDECLAST => {
                a64_v_zero(b, VX3);
                a64_aesd(b, VX3, vd);
                if op == OP_AESDEC {
                    a64_aesimc(b, VX3, VX3);
                }
                a64_v_eor(b, vd, VX3, vb);
            }
            OP_AESIMC => a64_aesimc(b, vd, vb),
            _ => {
                let rcon = (x.ops[2].imm & 0xff) << 32;
                a64_v_zero(b, VX2);
                a64_aese(b, VX2, vb);
                push_v_literal(b, VX3, 0x040b_0e01_0b0e_0104, 0x0c03_0609_0306_090c);
                a64_v_tbl1(b, VX2, VX2, VX3);
                push_v_literal(b, VX3, rcon, rcon);
                a64_v_eor(b, vd, VX2, VX3);
            }
        }
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_sse_pclmul` (src/jit.c:12767): pclmulqdq.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_pclmul(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 3 || u32::from(x.ops[2].kind) != crate::decode::OPK_IMM {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_XMM {
            return 0;
        }
        let imm = x.ops[2].imm as u32 & 0xff;
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let vd = xmm_dst_reg(dr, VX0);
        if vd == VX0 {
            emit_xmm_ld(b, VX0, dr);
        }
        let xh = (imm & 1) as i32;
        let yh = ((imm >> 4) & 1) as i32;
        if xh == yh {
            a64_v_pmull_d(b, xh, vd, vd, vb);
        } else {
            let (mut vx, mut vy) = (vd, vb);
            if xh != 0 {
                a64_v_dup_d(b, VX2, vd, 1);
                vx = VX2;
            }
            if yh != 0 {
                a64_v_dup_d(b, VX3, vb, 1);
                vy = VX3;
            }
            a64_v_pmull_d(b, 0, vd, vx, vy);
        }
        if vd == VX0 {
            emit_xmm_st(b, VX0, dr);
        }
    }
    1
}

/// Port of C `emit_crc32` (src/jit.c:12792): the SSE4.2 crc32 instruction.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_crc32(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::decode::{OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 2 || u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let dreg = u32::from(d.reg);
        let rsp = crate::cpu::RSP;
        let ds = pin_slot(dreg);
        if ds < 0 || (rsp_is_ptr() != 0 && dreg == rsp) {
            return 0;
        }
        let size = i32::from(s.size);
        if !matches!(size, 1 | 2 | 4 | 8) {
            return 0;
        }
        let rs = if u32::from(s.kind) == OPK_REG {
            let sreg = u32::from(s.reg);
            let ss = pin_slot(sreg);
            if s.high8 != 0 || ss < 0 || (rsp_is_ptr() != 0 && sreg == rsp) {
                return 0;
            }
            pin_hreg(ss)
        } else if u32::from(s.kind) == OPK_MEM {
            if emit_mem_load_any(b, insn, s, size, JT1) == 0 {
                return 0;
            }
            JT1
        } else {
            return 0;
        };
        let rd = pin_hreg(ds);
        a64_crc32c(b, size, rd, rd, rs);
    }
    1
}

/// Port of C `emit_sse_comis` (src/jit.c:12818): comiss, comisd, ucomiss and ucomisd, their flags into rflags
/// unless they are dead or a fused consumer compares the operands itself.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_comis(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::{AF, OF, SF};
    use crate::decode::{OP_COMISD, OP_UCOMISD, OPK_MEM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let dbl = i32::from(matches!(u32::from(x.op), OP_UCOMISD | OP_COMISD));
        let esz = if dbl != 0 { 8 } else { 4 };
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let (s_xmm, s_mem) = (u32::from(s.kind) == OPK_XMM, u32::from(s.kind) == OPK_MEM);
        let idx = G_CUR_INSN_IDX.load(Relaxed);
        let need = G_CUR_NEED.load(Relaxed);
        if need == 0 && s_xmm {
            if fpb_det_here(idx) != 0 && (*G_FPB_DET.get())[idx as usize] == 2 {
                let vb = l0_src2(b, sr, dbl);
                let va = l0_src2(b, dr, dbl);
                a64_fcmp(b, dbl, va, vb);
                fpb_site_emit(b, idx, va, vb, dbl);
            }
            return 1;
        }
        // A memory operand is loaded here whatever the flags' fate, so a fault stays this instruction's, and kept
        // in jit_fcmp_mem: a jcc, setcc or cmovcc that comis_fuse_producer pairs with it compares the pinned
        // register against that copy instead of reading the flags back out of RFLAGS.
        if need == 0 && s_mem && !env_set!(c"OCERZ_NO_COMIS_MEM_FUSE") {
            let vb = emit_sse_src_reg(b, insn, s, esz, VX1, exit_sites, n_exits);
            if vb < 0 {
                return 0;
            }
            a64_str_v(b, esz, vb, 20, FCMP_OFF);
            return 1;
        }
        if G_DEFER.load(Relaxed) != 0 {
            a64_str(b, 4, A64_ZR as i32, 20, CC_OP_OFF);
        }
        let vb = if s_xmm && xmm_is_pinned(sr) != 0 {
            l0_src2(b, sr, dbl)
        } else {
            emit_sse_src_reg(b, insn, s, esz, VX1, exit_sites, n_exits)
        };
        if vb < 0 {
            return 0;
        }
        if s_mem {
            a64_str_v(b, esz, vb, 20, FCMP_OFF);
        }
        let va = if xmm_is_pinned(dr) != 0 {
            l0_src2(b, dr, dbl)
        } else {
            VX0
        };
        if va == VX0 {
            emit_xmm_ld_lo(b, esz, VX0, dr);
        }
        a64_fcmp(b, dbl, va, vb);
        if fpb_det_here(idx) != 0 {
            fpb_site_emit(b, idx, va, vb, dbl);
        }
        a64_ldr(b, 8, JTT, 20, RF_OFF);
        a64_cset(b, JT0, A64_LT as i32);
        a64_cset(b, JT1, A64_VS as i32);
        a64_bfi(b, 1, JTT, JT0, 0, 1);
        a64_bfi(b, 1, JTT, JT1, 2, 1);
        a64_cset(b, JT0, A64_EQ as i32);
        a64_orr_reg(b, 1, JT0, JT0, JT1, 0);
        a64_bfi(b, 1, JTT, JT0, 6, 1);
        a64_mov_imm64(b, JTU, !(SF | OF | AF));
        a64_and_reg(b, 1, JTT, JTT, JTU, 0);
        a64_str(b, 8, JTT, 20, RF_OFF);
    }
    1
}

/// Port of C `emit_sse_ptest` (src/jit.c:12884): ptest and vptest: ZF when dst & src is all zero, CF when
/// src & ~dst is.  The 256-bit form folds the upper halves in, a & b and then b ^ (a & b), in two registers
/// (OCERZ_NO_VPTEST256=1 interprets it).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_ptest(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::{AF, OF, PF, SF};
    use crate::decode::{OPK_MEM, OPK_XMM, VEX_L};
    let zr = A64_ZR as i32;
    let eq = A64_EQ as i32;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let wide = u64::from(x.vex) & VEX_L != 0;
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let s_mem = u32::from(s.kind) == OPK_MEM;
        if wide {
            let src_ok = if u32::from(s.kind) == OPK_XMM {
                xmm_is_pinned(sr) != 0
            } else {
                s_mem
            };
            if env_set!(c"OCERZ_NO_VPTEST256") || xmm_is_pinned(dr) == 0 || !src_ok {
                return 0;
            }
        }
        let vb;
        if wide && s_mem {
            if emit_vex_mem_addr(b, insn, s, exit_sites, n_exits) == 0 {
                return 0;
            }
            emit_vex_mem_acc(b, VX1, 0, 0);
            emit_vex_mem_acc(b, VX3, 16, 0);
            emit_vex_mem_done(b);
            vb = VX1;
        } else {
            vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        }
        if vb < 0 {
            return 0;
        }
        if G_CUR_NEED.load(Relaxed) == 0 {
            return 1;
        }
        let va = if wide {
            xmm_vreg(dr)
        } else {
            emit_sse_src_reg(b, insn, d, 16, VX0, exit_sites, n_exits)
        };
        if va < 0 {
            return 0;
        }
        if G_DEFER.load(Relaxed) != 0 {
            a64_str(b, 4, zr, 20, CC_OP_OFF);
        }
        if wide {
            a64_v_and(b, VX2, va, vb);
            if s_mem {
                a64_v_bic(b, VX1, vb, va);
                emit_ymmh_ld(b, VX0, dr);
                a64_v_and(b, VX0, VX0, VX3);
                a64_v_eor(b, VX3, VX3, VX0);
                a64_v_orr(b, VX2, VX2, VX0);
                a64_v_orr(b, VX3, VX3, VX1);
            } else {
                a64_v_bic(b, VX3, vb, va);
                emit_ymmh_ld(b, VX0, dr);
                emit_ymmh_ld(b, VX1, sr);
                a64_v_and(b, VX0, VX0, VX1);
                a64_v_eor(b, VX1, VX1, VX0);
                a64_v_orr(b, VX2, VX2, VX0);
                a64_v_orr(b, VX3, VX3, VX1);
            }
        } else {
            a64_v_and(b, VX2, va, vb);
            a64_v_bic(b, VX3, vb, va);
        }
        a64_v_umaxv_4s(b, VX2, VX2);
        a64_v_umaxv_4s(b, VX3, VX3);
        a64_fmov_x_from_v(b, 0, JT0, VX2);
        a64_fmov_x_from_v(b, 0, JT1, VX3);
        a64_ldr(b, 8, JTT, 20, RF_OFF);
        a64_subs_imm(b, 0, zr, JT0, 0);
        a64_cset(b, JT0, eq);
        a64_subs_imm(b, 0, zr, JT1, 0);
        a64_cset(b, JT1, eq);
        a64_bfi(b, 1, JTT, JT1, 0, 1);
        a64_bfi(b, 1, JTT, JT0, 6, 1);
        a64_mov_imm64(b, JTU, !(SF | OF | AF | PF));
        a64_and_reg(b, 1, JTT, JTT, JTU, 0);
        a64_str(b, 8, JTT, 20, RF_OFF);
    }
    1
}

/// Port of C `emit_sse_cvt` (src/jit.c:12949): the scalar conversions and cvtdq2ps.  cvtsd2si and cvtss2si round
/// by MXCSR.RC, which the host FPCR's rounding mode always follows, so they are a frinti into VX0 and then
/// cvttsd2si's own conversion (OCERZ_NO_CVT_ROUND=1 interprets them).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_cvt(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let op = u32::from(x.op);
        let d_xmm = u32::from(d.kind) == OPK_XMM;
        let dr = u32::from(d.reg);
        match op {
            OP_CVTTSD2SI | OP_CVTTSS2SI | OP_CVTSD2SI | OP_CVTSS2SI => emit_cvt_to_int(b, insn, exit_sites, n_exits),
            OP_CVTSI2SD | OP_CVTSI2SS => {
                if !d_xmm {
                    return 0;
                }
                let dbl = i32::from(op == OP_CVTSI2SD);
                if s.size != 4 && s.size != 8 {
                    return 0;
                }
                let sf = i32::from(s.size == 8);
                if u32::from(s.kind) == OPK_REG {
                    if s.high8 != 0 {
                        return 0;
                    }
                    emit_gpr_rd(b, sf, JT0, u32::from(s.reg));
                } else if u32::from(s.kind) == OPK_MEM {
                    let mut skip = core::ptr::null_mut();
                    if emit_sse_mem_addr(b, insn, s, i32::from(s.size), exit_sites, n_exits, &raw mut skip) == 0 {
                        return 0;
                    }
                    emit_sse_mem_ld_gpr(b, i32::from(s.size), JT0);
                    patch_guard_skip(skip, a64_label(b));
                } else {
                    return 0;
                }
                let mut t = VX0;
                if xmm_is_pinned(dr) != 0 && l0_enabled() != 0 {
                    t = l0_alloc2(b, dr, dbl);
                    if t < 0 {
                        t = VX0;
                    }
                }
                a64_scvtf(b, sf, dbl, t, JT0);
                emit_xmm_st_lo(b, if dbl != 0 { 8 } else { 4 }, t, dr);
                1
            }
            OP_CVTSD2SS | OP_CVTSS2SD => {
                let narrow = op == OP_CVTSD2SS;
                if !d_xmm || emit_sse_src(b, insn, s, if narrow { 8 } else { 4 }, VX0, exit_sites, n_exits) == 0 {
                    return 0;
                }
                if narrow {
                    a64_fcvt_d2s(b, VX1, VX0);
                } else {
                    a64_fcvt_s2d(b, VX1, VX0);
                }
                emit_xmm_st_lo(b, if narrow { 4 } else { 8 }, VX1, dr);
                1
            }
            OP_CVTDQ2PS => {
                if !d_xmm || emit_sse_src(b, insn, s, 16, VX0, exit_sites, n_exits) == 0 {
                    return 0;
                }
                a64_v_scvtf_4s(b, VX1, VX0);
                emit_xmm_st(b, VX1, dr);
                1
            }
            _ => 0,
        }
    }
}

/// Port of C `emit_sse_movd` (src/jit.c:13071): movd between XMM, general registers and memory.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_movd(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_REG, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let (dsize, ssize) = (i32::from(d.size), i32::from(s.size));
        if dk == OPK_XMM && sk == OPK_REG {
            if s.high8 != 0 || (ssize != 4 && ssize != 8) {
                return 0;
            }
            let sf = i32::from(ssize == 8);
            emit_gpr_rd(b, sf, JT0, sr);
            a64_fmov_v_from_x(b, sf, VX0, JT0);
            emit_xmm_st(b, VX0, dr);
            return 1;
        }
        if dk == OPK_REG && sk == OPK_XMM {
            if d.high8 != 0 || (dsize != 4 && dsize != 8) {
                return 0;
            }
            emit_xmm_ld_lo(b, dsize, VX0, sr);
            a64_fmov_x_from_v(b, i32::from(dsize == 8), JT0, VX0);
            emit_gpr_wr(b, JT0, dr);
            return 1;
        }
        let mut skip = core::ptr::null_mut();
        if dk == OPK_XMM && sk == OPK_MEM {
            if ssize != 4 && ssize != 8 {
                return 0;
            }
            if emit_sse_mem_addr(b, insn, s, ssize, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_ld(b, ssize, VX0);
            patch_guard_skip(skip, a64_label(b));
            emit_xmm_st(b, VX0, dr);
            return 1;
        }
        if dk == OPK_MEM && sk == OPK_XMM {
            if dsize != 4 && dsize != 8 {
                return 0;
            }
            emit_xmm_ld_lo(b, dsize, VX0, sr);
            if emit_sse_mem_addr(b, insn, d, dsize, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_st(b, dsize, VX0);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `emit_sse_movq` (src/jit.c:13108): movq with pinned XMM registers.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_movq(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_REG, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if x.nops != 2 {
            return 0;
        }
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let pinned = |r: u32| xmm_is_pinned(r) != 0;
        if dk == OPK_XMM && sk == OPK_XMM {
            if !pinned(dr) || !pinned(sr) {
                return 0;
            }
            l0_flush_reg(b, sr);
            l0_inval(dr);
            a64_fmov_d_d(b, xmm_vreg(dr), xmm_vreg(sr));
            return 1;
        }
        if dk == OPK_XMM && sk == OPK_REG {
            if s.high8 != 0 || s.size != 8 || !pinned(dr) {
                return 0;
            }
            emit_gpr_rd(b, 1, JT0, sr);
            a64_fmov_v_from_x(b, 1, xmm_vreg(dr), JT0);
            return 1;
        }
        if dk == OPK_REG && sk == OPK_XMM {
            if d.high8 != 0 || d.size != 8 || !pinned(sr) {
                return 0;
            }
            l0_flush_reg(b, sr);
            a64_fmov_x_from_v(b, 1, JT0, xmm_vreg(sr));
            emit_gpr_wr(b, JT0, dr);
            return 1;
        }
        let mut skip = core::ptr::null_mut();
        if dk == OPK_XMM && sk == OPK_MEM {
            if !pinned(dr) {
                return 0;
            }
            l0_inval(dr);
            let vd = xmm_vreg(dr);
            if emit_plain_mem_fast(b, insn, s, 8, vd, 0, 1) != 0 {
                return 1;
            }
            if emit_sse_mem_addr(b, insn, s, 8, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_ld(b, 8, vd);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
        if dk == OPK_MEM && sk == OPK_XMM {
            if !pinned(sr) {
                return 0;
            }
            l0_flush_reg(b, sr);
            let vs = xmm_vreg(sr);
            if emit_plain_mem_fast(b, insn, d, 8, vs, 1, 1) != 0 {
                return 1;
            }
            if emit_sse_mem_addr(b, insn, d, 8, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_st(b, 8, vs);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `emit_sse_pshufd` (src/jit.c:13161): pshufd, as a dup, ext or rev where the pattern allows, else a
/// table lookup.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_pshufd(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 3 || sse_enabled() == 0 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if u32::from(d.kind) != crate::decode::OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let imm = x.ops[2].imm as u32 & 0xff;
        let vs = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vs < 0 {
            return 0;
        }
        l0_flush_reg(b, dr);
        l0_inval(dr);
        let vd = xmm_vreg(dr);
        let sel = [imm & 3, (imm >> 2) & 3, (imm >> 4) & 3, (imm >> 6) & 3];
        match sel {
            [a, c, e, f] if a == c && c == e && e == f => a64_v_dup_s(b, vd, vs, a as i32),
            [0, 1, 0, 1] => a64_v_dup_d(b, vd, vs, 0),
            [2, 3, 2, 3] => a64_v_dup_d(b, vd, vs, 1),
            [2, 3, 0, 1] => a64_v_ext(b, vd, vs, vs, 8),
            [0, 1, 2, 3] => {
                if vd != vs {
                    a64_v_mov(b, vd, vs);
                }
            }
            [1, 0, 3, 2] => a64_v_rev64_4s(b, vd, vs),
            [3, 2, 1, 0] => {
                a64_v_rev64_4s(b, VX0, vs);
                a64_v_ext(b, vd, VX0, VX0, 8);
            }
            _ => {
                if G_N_RASLIT.load(Relaxed) as u64 >= RASLIT_MAX {
                    return 0;
                }
                let (lo, hi) = shuffle_bytes(sel);
                push_v_literal(b, VX0, lo, hi);
                a64_v_tbl1(b, vd, vs, VX0);
            }
        }
    }
    1
}

/// Port of C `emit_sse_pshufb` (src/jit.c:13193): pshufb, as a table lookup of the selectors masked to 0x8f.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_pshufb(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let Some((vd, vb)) = emit_pinned_binary(b, insn, exit_sites, n_exits) else {
            return 0;
        };
        a64_emit32(b, 0x4f04_e5e0 | VX0 as u32); // movi v0.16b, #0x8f
        a64_v_and(b, VX0, vb, VX0);
        a64_v_tbl1(b, vd, vd, VX0);
    }
    1
}

/// Port of C `emit_sse_punpck` (src/jit.c:13209): the integer unpacks.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_punpck(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let Some((vd, vb)) = emit_pinned_binary(b, insn, exit_sites, n_exits) else {
            return 0;
        };
        match u32::from((*insn).op) {
            OP_PUNPCKLBW => a64_v_zip1(b, 0, vd, vd, vb),
            OP_PUNPCKLWD => a64_v_zip1(b, 1, vd, vd, vb),
            OP_PUNPCKLDQ => a64_v_zip1(b, 2, vd, vd, vb),
            OP_PUNPCKLQDQ => a64_v_zip1(b, 3, vd, vd, vb),
            OP_PUNPCKHBW => a64_v_zip2(b, 0, vd, vd, vb),
            OP_PUNPCKHWD => a64_v_zip2(b, 1, vd, vd, vb),
            OP_PUNPCKHDQ => a64_v_zip2(b, 2, vd, vd, vb),
            OP_PUNPCKHQDQ => a64_v_zip2(b, 3, vd, vd, vb),
            _ => return 0,
        }
    }
    1
}

/// Port of C `emit_sse_unpck` (src/jit.c:13232): the floating-point unpacks, movlhps and movhlps.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_unpck(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let dr = u32::from(d.reg);
        let va = emit_xmm_in(b, dr);
        let vd = xmm_dst_reg(dr, VX2);
        match u32::from(x.op) {
            OP_UNPCKLPD | OP_MOVLHPS => a64_v_zip1(b, 3, vd, va, vb),
            OP_UNPCKHPD => a64_v_zip2(b, 3, vd, va, vb),
            OP_MOVHLPS => {
                if vd != va {
                    a64_v_mov(b, vd, va);
                }
                a64_ins_d_d(b, vd, 0, vb, 1);
            }
            OP_UNPCKLPS => a64_v_zip1(b, 2, vd, va, vb),
            OP_UNPCKHPS => a64_v_zip2(b, 2, vd, va, vb),
            _ => return 0,
        }
        if vd == VX2 {
            emit_xmm_st(b, VX2, dr);
        }
    }
    1
}

/// Port of C `emit_cmps_pred` (src/jit.c:13254): a scalar comparison by predicate, all ones or zero into `vr`.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_cmps_pred(b: *mut A64Buf, dbl: i32, pred: u32, vr: i32, va: i32, vb: i32) {
    // SAFETY: per the contract.
    unsafe {
        match pred {
            0 => a64_fcmeq_s(b, dbl, vr, va, vb),
            1 => a64_fcmgt_s(b, dbl, vr, vb, va),
            2 => a64_fcmge_s(b, dbl, vr, vb, va),
            3 => {
                a64_fcmeq_s(b, dbl, vr, va, va);
                a64_fcmeq_s(b, dbl, VX3, vb, vb);
                a64_v_and(b, vr, vr, VX3);
                a64_v_not(b, vr, vr);
            }
            4 => {
                a64_fcmeq_s(b, dbl, vr, va, vb);
                a64_v_not(b, vr, vr);
            }
            5 => {
                a64_fcmgt_s(b, dbl, vr, vb, va);
                a64_v_not(b, vr, vr);
            }
            6 => {
                a64_fcmge_s(b, dbl, vr, vb, va);
                a64_v_not(b, vr, vr);
            }
            _ => {
                a64_fcmeq_s(b, dbl, vr, va, va);
                a64_fcmeq_s(b, dbl, VX3, vb, vb);
                a64_v_and(b, vr, vr, VX3);
            }
        }
    }
}

/// Port of C `emit_sse_cmps` (src/jit.c:13271): cmpss and cmpsd, the mask left in VX2 when the following blendv
/// consumes it.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_cmps(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_CMPSDX, OPK_IMM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM || x.nops < 3 || u32::from(x.ops[2].kind) != OPK_IMM {
            return 0;
        }
        let dbl = i32::from(u32::from(x.op) == OP_CMPSDX);
        let esz = if dbl != 0 { 8 } else { 4 };
        let pred = x.ops[2].imm as u32 & 7;
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let vb = if u32::from(s.kind) == OPK_XMM && xmm_is_pinned(sr) != 0 {
            l0_src2(b, sr, dbl)
        } else {
            emit_sse_src_reg(b, insn, s, esz, VX1, exit_sites, n_exits)
        };
        if vb < 0 {
            return 0;
        }
        let va = if xmm_is_pinned(dr) != 0 {
            l0_src2(b, dr, dbl)
        } else {
            VX0
        };
        if va == VX0 {
            emit_xmm_ld_lo(b, esz, VX0, dr);
        }
        emit_cmps_pred(b, dbl, pred, VX2, va, vb);
        let idx = G_CUR_INSN_IDX.load(Relaxed);
        if cmps_blendv_fusable(idx) != 0 {
            G_CMPS_MASK_IDX.store(idx, Relaxed);
            l0_inval(dr);
            return 1;
        }
        emit_xmm_st_lo(b, esz, VX2, dr);
        l0_inval(dr);
    }
    1
}

/// Port of C `emit_sse_blendv` (src/jit.c:13293): blendvps, blendvpd and pblendvb, and the scalar form fused with
/// the cmps before it.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_blendv(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_BLENDVPD, OP_BLENDVPS, OP_PBLENDVB, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let idx = G_CUR_INSN_IDX.load(Relaxed);
        let fused = G_CMPS_MASK_IDX.load(Relaxed) == idx - 1 && cmps_blendv_fusable(idx - 1) != 0;
        G_CMPS_MASK_IDX.store(-1, Relaxed);
        let op = u32::from(x.op);
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let s_xmm = u32::from(s.kind) == OPK_XMM;
        if fused {
            let dbl = i32::from(op == OP_BLENDVPD);
            // the mask's low lane, which the program may still read from xmm0
            let keep_mask = |b: *mut A64Buf| emit_ins_low(b, dbl != 0, xmm_vreg(0), VX2);
            let vd0 = l0_src2(b, dr, dbl);
            let t = l0_alloc2(b, dr, dbl);
            if t >= 0 {
                let (vs0, vsfull);
                if s_xmm && xmm_is_pinned(sr) != 0 {
                    vs0 = l0_src2(b, sr, dbl);
                    vsfull = xmm_vreg(sr);
                } else {
                    vsfull = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
                    if vsfull < 0 {
                        return 0;
                    }
                    vs0 = vsfull;
                }
                if vd0 != t {
                    emit_s_mov(b, dbl, t, vd0);
                }
                a64_v_bit(b, t, vs0, VX2);
                if dbl != 0 {
                    a64_v_sshr_2d(b, VX3, xmm_vreg(0), 63);
                } else {
                    a64_v_sshr_4s(b, VX3, xmm_vreg(0), 31);
                }
                a64_v_bit(b, xmm_vreg(dr), vsfull, VX3);
                G_L0_DIRTY.fetch_or(1 << dr, Relaxed);
                keep_mask(b);
                return 1;
            }
            keep_mask(b);
        }
        if s_xmm {
            l0_flush_reg(b, sr);
        }
        l0_flush_reg(b, dr);
        l0_flush_reg(b, 0);
        l0_inval(dr);
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        let va = emit_xmm_in(b, dr);
        let vm = if xmm_is_pinned(0) != 0 { xmm_vreg(0) } else { VX2 };
        if vm == VX2 {
            emit_xmm_ld(b, VX2, 0);
        }
        match op {
            OP_BLENDVPD => a64_v_sshr_2d(b, VX2, vm, 63),
            OP_BLENDVPS => a64_v_sshr_4s(b, VX2, vm, 31),
            OP_PBLENDVB => {
                a64_v_zero(b, VX3);
                a64_v_cmgt(b, 0, VX2, VX3, vm);
            }
            _ => return 0,
        }
        if va != VX0 {
            a64_v_bit(b, va, vb, VX2);
        } else {
            a64_v_bsl(b, VX2, vb, va);
            emit_xmm_st(b, VX2, dr);
        }
    }
    1
}

/// Port of C `emit_simd_shift_imm` (src/jit.c:13358): a vector shift by a constant (kind 0 left, 1 logical right,
/// 2 arithmetic right).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_simd_shift_imm(b: *mut A64Buf, kind: i32, esz: i32, vd: i32, vn: i32, cnt: u32) {
    let w = 8u32 << esz;
    // SAFETY: per the contract.
    unsafe {
        if cnt == 0 {
            if vd != vn {
                a64_v_mov(b, vd, vn);
            }
        } else if kind == 2 {
            a64_v_sshr_imm(b, esz, vd, vn, cnt.min(w) as i32);
        } else if cnt >= w {
            a64_v_zero(b, vd);
        } else if kind == 0 {
            a64_v_shl_imm(b, esz, vd, vn, cnt as i32);
        } else {
            a64_v_ushr_imm(b, esz, vd, vn, cnt as i32);
        }
    }
}

/// Port of C `emit_sse_shift_imm` (src/jit.c:13367): the packed shifts of a pinned register, by a constant or by a
/// count in a register or memory.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_sse_shift_imm(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::decode::{OPK_IMM, OPK_MEM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let Some((kind, esz)) = simd_shift_shape(u32::from(x.op)) else {
            return 0;
        };
        let (d, c) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let ck = u32::from(c.kind);
        if ck == OPK_IMM {
            emit_simd_shift_imm(b, kind, esz, xmm_vreg(dr), xmm_vreg(dr), c.imm as u32 & 0xff);
            return 1;
        }
        if ck == OPK_XMM {
            let cr = u32::from(c.reg);
            if xmm_is_pinned(cr) == 0 {
                return 0;
            }
            l0_flush_reg(b, cr);
            a64_fmov_x_from_v(b, 1, JT0, xmm_vreg(cr));
        } else if ck != OPK_MEM || emit_mem_load_any(b, insn, c, 8, JT0) == 0 {
            return 0;
        }
        a64_mov_imm64(b, JT1, 64);
        a64_subs_reg(b, 1, A64_ZR as i32, JT0, JT1, 0);
        a64_csel(b, 1, JT0, JT0, JT1, A64_CC as i32);
        if kind != 0 {
            a64_neg_reg(b, 1, JT0, JT0);
        }
        a64_v_dup_gpr(b, 1 << esz, VX2, JT0);
        let vd = xmm_vreg(dr);
        if kind == 2 {
            a64_v_sshl(b, esz, vd, vd, VX2);
        } else {
            a64_v_ushl(b, esz, vd, vd, VX2);
        }
    }
    1
}

/// Port of C `emit_shufp_lane` (src/jit.c:13401): shufps or shufpd of `va` and `vb` into `vd`.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_shufp_lane(b: *mut A64Buf, dbl: i32, imm: u32, vd: i32, va: i32, vb: i32) {
    // SAFETY: per the contract.
    unsafe {
        if dbl != 0 {
            let (i0, i1) = ((imm & 1) as i32, ((imm >> 1) & 1) as i32);
            if va == vb {
                if i0 == i1 {
                    a64_v_dup_d(b, vd, va, i0);
                } else if i0 == 1 {
                    a64_v_ext(b, vd, va, va, 8);
                } else if vd != va {
                    a64_v_mov(b, vd, va);
                }
                return;
            }
            match (i0, i1) {
                (0, 0) => a64_v_zip1(b, 3, vd, va, vb),
                (1, 1) => a64_v_zip2(b, 3, vd, va, vb),
                (1, 0) => a64_v_ext(b, vd, va, vb, 8),
                _ => {
                    if vd == vb {
                        a64_ins_d_d(b, vd, 0, va, 0);
                        return;
                    }
                    if vd != va {
                        a64_v_mov(b, vd, va);
                    }
                    a64_ins_d_d(b, vd, 1, vb, 1);
                }
            }
            return;
        }
        let sel = shuffle_selects(imm);
        if vd != va && vd != vb {
            a64_v_dup_s(b, vd, va, sel[0]);
        } else {
            a64_ins_s_s(b, vd, 0, va, sel[0]);
        }
        a64_ins_s_s(b, vd, 1, va, sel[1]);
        a64_ins_s_s(b, vd, 2, vb, sel[2]);
        a64_ins_s_s(b, vd, 3, vb, sel[3]);
    }
}

/// Port of C `emit_sse_shufp` (src/jit.c:13424): shufps and shufpd into a pinned register.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_shufp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_SHUFPD, OP_SHUFPS, OPK_IMM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if x.nops != 3 || u32::from(d.kind) != OPK_XMM || u32::from(x.ops[2].kind) != OPK_IMM || xmm_is_pinned(dr) == 0
        {
            return 0;
        }
        let op = u32::from(x.op);
        let imm = x.ops[2].imm as u32;
        // shufps of a register with itself: a broadcast is one dup, a change to one lane one ins.
        if op == OP_SHUFPS && u32::from(s.kind) == OPK_XMM && s.reg == d.reg {
            let v = xmm_vreg(dr);
            let sel = shuffle_selects(imm);
            let changed: Vec<usize> = (0..4).filter(|&k| sel[k] != k as i32).collect();
            if sel.iter().all(|&s| s == sel[0]) {
                a64_v_dup_s(b, v, v, sel[0]);
                return 1;
            }
            if changed.is_empty() {
                return 1;
            }
            if let [k] = changed[..] {
                a64_ins_s_s(b, v, k as i32, v, sel[k]);
                return 1;
            }
        }
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return 0;
        }
        // The two-source selections a transpose is made of, each one instruction into the destination.
        if op == OP_SHUFPS && vb != xmm_vreg(dr) {
            let vd = xmm_vreg(dr);
            match imm & 0xff {
                0x44 => {
                    a64_v_zip1(b, 3, vd, vd, vb);
                    return 1;
                }
                0xee => {
                    a64_v_zip2(b, 3, vd, vd, vb);
                    return 1;
                }
                0x88 => {
                    a64_v_uzp1(b, 2, vd, vd, vb);
                    return 1;
                }
                0xdd => {
                    a64_v_uzp2(b, 2, vd, vd, vb);
                    return 1;
                }
                0xe4 => {
                    a64_ins_d_d(b, vd, 1, vb, 1);
                    return 1;
                }
                0x4e => {
                    a64_v_ext(b, vd, vd, vb, 8);
                    return 1;
                }
                _ => {}
            }
        }
        emit_shufp_lane(b, i32::from(op == OP_SHUFPD), imm, VX2, xmm_vreg(dr), vb);
        a64_v_mov(b, xmm_vreg(dr), VX2);
    }
    1
}

/// Port of C `emit_sse_movddup` (src/jit.c:13469).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_movddup(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::OPK_XMM;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let vs = if u32::from(s.kind) == OPK_XMM && xmm_is_pinned(sr) != 0 {
            l0_src2(b, sr, 1)
        } else {
            emit_sse_src_reg(b, insn, s, 8, VX0, exit_sites, n_exits)
        };
        if vs < 0 {
            return 0;
        }
        l0_inval(dr);
        a64_v_dup_d(b, xmm_vreg(dr), vs, 0);
    }
    1
}

/// Port of C `emit_insertps_to` (src/jit.c:13479): insertps of `va` and the source into VX2.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_insertps_to(
    b: *mut A64Buf,
    insn: *const X86Insn,
    va: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_IMM, OPK_MEM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let s = &x.ops[1];
        if x.nops != 3 || u32::from(x.ops[2].kind) != OPK_IMM {
            return 0;
        }
        let imm = x.ops[2].imm as u32 & 0xff;
        let vs;
        let mut si = ((imm >> 6) & 3) as i32;
        if u32::from(s.kind) == OPK_XMM {
            let sr = u32::from(s.reg);
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
            vs = xmm_vreg(sr);
        } else if u32::from(s.kind) == OPK_MEM {
            if emit_sse_src(b, insn, s, 4, VX1, exit_sites, n_exits) == 0 {
                return 0;
            }
            vs = VX1;
            si = 0;
        } else {
            return 0;
        }
        a64_v_mov(b, VX2, va);
        a64_ins_s_s(b, VX2, ((imm >> 4) & 3) as i32, vs, si);
        for i in 0..4 {
            if imm & (1 << i) != 0 {
                a64_ins_gpr(b, 4, VX2, i, A64_ZR as i32);
            }
        }
    }
    1
}

/// Port of C `emit_sse_insertps` (src/jit.c:13501).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_insertps(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let d = &(*insn).ops[0];
        let dr = u32::from(d.reg);
        if u32::from(d.kind) != crate::decode::OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        if emit_insertps_to(b, insn, xmm_vreg(dr), exit_sites, n_exits) == 0 {
            return 0;
        }
        a64_v_mov(b, xmm_vreg(dr), VX2);
    }
    1
}

// TODO(port): C function-like macro `MMX_OFF` at src/jit.c:13506

/// Port of C `mmx_ld` (src/jit.c:13512): an MMX register or memory operand into `vt`.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn mmx_ld(
    b: *mut A64Buf,
    insn: *const X86Insn,
    s: *const X86Operand,
    size: i32,
    vt: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if u32::from((*s).kind) == crate::decode::OPK_MMX {
            a64_ldr_v(b, 8, vt, 20, mmx_off((*s).reg));
            return 1;
        }
        if emit_plain_mem_fast(b, insn, s, size, vt, 0, 1) != 0 {
            return 1;
        }
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, s, size, exit_sites, n_exits, &raw mut skip) == 0 {
            return 0;
        }
        emit_sse_mem_ld(b, size, vt);
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `mmx_st` (src/jit.c:13528): `vs` into a memory operand.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn mmx_st(
    b: *mut A64Buf,
    insn: *const X86Insn,
    d: *const X86Operand,
    size: i32,
    vs: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if emit_plain_mem_fast(b, insn, d, size, vs, 1, 1) != 0 {
            return 1;
        }
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, d, size, exit_sites, n_exits, &raw mut skip) == 0 {
            return 0;
        }
        emit_sse_mem_st(b, size, vs);
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `mmx_enter` (src/jit.c:13540): an MMX instruction marks every x87 register in use.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn mmx_enter(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        a64_movz(b, JTU, 0xff, 0);
        a64_str(b, 2, JTU, 20, core::mem::offset_of!(crate::cpu::Cpu, ftw) as u32);
    }
}

/// Port of C `mmx_mov` (src/jit.c:13545): movd and movq with an MMX register.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn mmx_mov(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_MMX, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dsize, ssize) = (i32::from(d.size), i32::from(s.size));
        let narrow = |n: i32| n == 4 || n == 8;
        let mut r = 0;
        G_VEC_INT_MOVE.store(1, Relaxed);
        if dk == OPK_MMX && sk == OPK_MMX {
            a64_ldr(b, 8, JT0, 20, mmx_off(s.reg));
            a64_str(b, 8, JT0, 20, mmx_off(d.reg));
            r = 1;
        } else if dk == OPK_MMX && sk == OPK_REG && s.high8 == 0 && narrow(ssize) {
            emit_gpr_rd(b, 1, JT0, u32::from(s.reg));
            if ssize == 4 {
                a64_mov_reg(b, 0, JT0, JT0);
            }
            a64_str(b, 8, JT0, 20, mmx_off(d.reg));
            r = 1;
        } else if dk == OPK_REG && sk == OPK_MMX && d.high8 == 0 && narrow(dsize) {
            a64_ldr(b, dsize, JT0, 20, mmx_off(s.reg));
            emit_gpr_wr(b, JT0, u32::from(d.reg));
            r = 1;
        } else if dk == OPK_MMX && sk == OPK_MEM && narrow(ssize) {
            if mmx_ld(b, insn, s, ssize, VX0, exit_sites, n_exits) != 0 {
                a64_str_v(b, 8, VX0, 20, mmx_off(d.reg));
                r = 1;
            }
        } else if dk == OPK_MEM && sk == OPK_MMX && narrow(dsize) {
            a64_ldr_v(b, dsize, VX0, 20, mmx_off(s.reg));
            r = mmx_st(b, insn, d, dsize, VX0, exit_sites, n_exits);
        }
        G_VEC_INT_MOVE.store(0, Relaxed);
        r
    }
}

/// Port of C `emit_mmx` (src/jit.c:13574): the MMX instructions (OCERZ_NO_JIT_MMX=1 interprets them).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_mmx(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    let off = cached!(bool, getenv(c"OCERZ_NO_JIT_MMX").is_some());
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if off || u32::from(x.seg) != crate::cpu::SEG_NONE || x.nops < 2 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let op = u32::from(x.op);
        if op == OP_MOVD || op == OP_MOVQX {
            if x.nops != 2 || mmx_mov(b, insn, exit_sites, n_exits) == 0 {
                return 0;
            }
            mmx_enter(b);
            return 1;
        }
        // the word of an MMX register an immediate selects
        let word = |r: u8| mmx_off(r) + 2 * (x.ops[2].imm & 3) as u32;
        if op == OP_PEXTRW {
            if x.nops != 3 || dk != OPK_REG || d.high8 != 0 || sk != OPK_MMX {
                return 0;
            }
            a64_ldr(b, 2, JT0, 20, word(s.reg));
            emit_gpr_wr(b, JT0, u32::from(d.reg));
            mmx_enter(b);
            return 1;
        }
        if op == OP_PINSRW {
            if x.nops != 3 || dk != OPK_MMX || sk != OPK_REG || s.high8 != 0 {
                return 0;
            }
            emit_gpr_rd(b, 1, JT0, u32::from(s.reg));
            a64_str(b, 2, JT0, 20, word(d.reg));
            mmx_enter(b);
            return 1;
        }
        if dk != OPK_MMX {
            return 0;
        }
        if op == OP_PSHUFLW {
            if x.nops != 3 || (sk != OPK_MMX && sk != OPK_MEM) {
                return 0;
            }
            let imm = x.ops[2].imm as u32 & 0xff;
            if sk == OPK_MMX {
                a64_ldr(b, 8, JT0, 20, mmx_off(s.reg));
            } else {
                if mmx_ld(b, insn, s, 8, VX1, exit_sites, n_exits) == 0 {
                    return 0;
                }
                a64_fmov_x_from_v(b, 1, JT0, VX1);
            }
            for i in 0..4 {
                a64_ubfx(b, 1, JT2, JT0, 16 * ((imm >> (2 * i)) & 3) as i32, 16);
                if i == 0 {
                    a64_mov_reg(b, 1, JT1, JT2);
                } else {
                    a64_bfi(b, 1, JT1, JT2, 16 * i, 16);
                }
            }
            a64_str(b, 8, JT1, 20, mmx_off(d.reg));
            mmx_enter(b);
            return 1;
        }
        let shift_imm = x.nops == 2 && sk == OPK_IMM;
        if x.nops != 2 || (!shift_imm && sk != OPK_MMX && sk != OPK_MEM) {
            return 0;
        }
        if shift_imm {
            let Some((kind, esz)) = simd_shift_shape(op) else {
                return 0;
            };
            let n = s.imm as u32 & 0xff;
            a64_ldr_v(b, 8, VX0, 20, mmx_off(d.reg));
            emit_simd_shift_imm(b, kind, esz, VX0, VX0, n);
            a64_str_v(b, 8, VX0, 20, mmx_off(d.reg));
            mmx_enter(b);
            return 1;
        }
        if !mmx_alu_op(op) {
            return 0;
        }
        if op == OP_PXOR && sk == OPK_MMX && s.reg == d.reg {
            a64_str(b, 8, 31, 20, mmx_off(d.reg));
            mmx_enter(b);
            return 1;
        }
        a64_ldr_v(b, 8, VX0, 20, mmx_off(d.reg));
        if mmx_ld(b, insn, s, 8, VX1, exit_sites, n_exits) == 0 {
            return 0;
        }
        emit_mmx_alu(b, op);
        a64_str_v(b, 8, VX0, 20, mmx_off(d.reg));
        mmx_enter(b);
    }
    1
}

/// Port of C `emit_sse` (src/jit.c:13760): an SSE or MMX instruction, inline; 0 when it has no inline form.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        if insn_has_mmx(insn) != 0 {
            return emit_mmx(b, insn, exit_sites, n_exits);
        }
        if sse_enabled() == 0 {
            return 0;
        }
        let x = &*insn;
        if u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        // a move of integer data, which vec_plain_size treats apart
        let int_move = |f: &mut dyn FnMut() -> i32| {
            G_VEC_INT_MOVE.store(1, Relaxed);
            let r = f();
            G_VEC_INT_MOVE.store(0, Relaxed);
            r
        };
        match u32::from(x.op) {
            OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU => emit_sse_mov128(b, insn, exit_sites, n_exits),
            OP_MOVSS => emit_sse_movs(b, insn, 4, exit_sites, n_exits),
            OP_MOVSDX => emit_sse_movs(b, insn, 8, exit_sites, n_exits),
            OP_MOVLPS | OP_MOVHPS => emit_sse_movlh(b, insn, exit_sites, n_exits),
            OP_ADDSS | OP_ADDSD | OP_ADDPS | OP_ADDPD | OP_SUBSS | OP_SUBSD | OP_SUBPS | OP_SUBPD | OP_MULSS
            | OP_MULSD | OP_MULPS | OP_MULPD | OP_DIVSS | OP_DIVSD | OP_DIVPS | OP_DIVPD | OP_MAXSS | OP_MAXSD
            | OP_MINSS | OP_MINSD | OP_MAXPS | OP_MAXPD | OP_MINPS | OP_MINPD | OP_SQRTSS | OP_SQRTSD | OP_SQRTPS
            | OP_SQRTPD => emit_sse_fparith(b, insn, exit_sites, n_exits),
            OP_RCPPS | OP_RCPSS | OP_RSQRTPS | OP_RSQRTSS | OP_HADDPS | OP_HADDPD | OP_HSUBPS | OP_HSUBPD
            | OP_ADDSUBPS | OP_ADDSUBPD => emit_sse_fp_extra(b, insn, exit_sites, n_exits),
            OP_DPPS | OP_DPPD => emit_sse_dpp(b, insn, exit_sites, n_exits),
            OP_PXOR | OP_XORPS | OP_PAND | OP_ANDPS | OP_POR | OP_ORPS | OP_PANDN | OP_ANDNPS | OP_PADDB | OP_PADDW
            | OP_PADDD | OP_PADDQ | OP_PSUBB | OP_PSUBW | OP_PSUBD | OP_PSUBQ | OP_PCMPEQB | OP_PCMPEQW
            | OP_PCMPEQD | OP_PCMPEQQ | OP_PCMPGTB | OP_PCMPGTW | OP_PCMPGTD | OP_PCMPGTQ | OP_PMINUB | OP_PMINUW
            | OP_PMINUD | OP_PMAXUB | OP_PMAXUW | OP_PMAXUD | OP_PMINSB | OP_PMINSW | OP_PMINSD | OP_PMAXSB
            | OP_PMAXSW | OP_PMAXSD | OP_PMULLW | OP_PMULLD | OP_PAVGB | OP_PAVGW | OP_PADDUSB | OP_PADDUSW
            | OP_PSUBUSB | OP_PSUBUSW | OP_PADDSB | OP_PADDSW | OP_PSUBSB | OP_PSUBSW | OP_PMADDWD | OP_PMULHRSW
            | OP_PACKSSDW | OP_PACKUSWB | OP_PMULUDQ | OP_PMULHW | OP_PMULHUW | OP_PACKSSWB | OP_PACKUSDW
            | OP_PMULDQ | OP_PSADBW | OP_PMADDUBSW | OP_PABSB | OP_PABSW | OP_PABSD | OP_PSIGNB | OP_PSIGNW
            | OP_PSIGND | OP_PHADDW | OP_PHADDD | OP_PHSUBW | OP_PHSUBD | OP_PHADDSW | OP_PHSUBSW => {
                emit_sse_bitwise(b, insn, exit_sites, n_exits)
            }
            OP_PBLENDW | OP_PALIGNR => emit_sse_pblendw_palignr(b, insn, exit_sites, n_exits),
            OP_PSHUFLW | OP_PSHUFHW => emit_sse_pshuflhw(b, insn, exit_sites, n_exits),
            OP_PSLLDQ | OP_PSRLDQ => emit_sse_bytesh(b, insn),
            OP_BLENDPS | OP_BLENDPD => emit_sse_blendp(b, insn, exit_sites, n_exits),
            OP_MOVSHDUP | OP_MOVSLDUP => emit_sse_movsdup(b, insn, exit_sites, n_exits),
            OP_MOVMSKPS | OP_MOVMSKPD => emit_sse_movmskp(b, insn),
            OP_CMPPS | OP_CMPPD => emit_sse_cmpp(b, insn, exit_sites, n_exits),
            OP_CVTTPS2DQ | OP_CVTPS2DQ | OP_CVTDQ2PD | OP_CVTPS2PD | OP_CVTPD2PS => {
                emit_sse_cvtp(b, insn, exit_sites, n_exits)
            }
            OP_CVTPD2DQ | OP_CVTTPD2DQ => emit_sse_cvtpd2dq(b, insn, exit_sites, n_exits),
            OP_AESENC | OP_AESENCLAST | OP_AESDEC | OP_AESDECLAST | OP_AESIMC | OP_AESKEYGENASSIST => {
                emit_sse_aes(b, insn, exit_sites, n_exits)
            }
            OP_PCLMULQDQ => emit_sse_pclmul(b, insn, exit_sites, n_exits),
            OP_UCOMISS | OP_UCOMISD | OP_COMISS | OP_COMISD => emit_sse_comis(b, insn, exit_sites, n_exits),
            OP_PTEST => {
                if env_set!(c"OCERZ_NO_INLINE_PTEST") {
                    0
                } else {
                    emit_sse_ptest(b, insn, exit_sites, n_exits)
                }
            }
            OP_CVTTSD2SI | OP_CVTTSS2SI | OP_CVTSI2SD | OP_CVTSI2SS | OP_CVTSD2SI | OP_CVTSS2SI | OP_CVTSD2SS
            | OP_CVTSS2SD | OP_CVTDQ2PS => emit_sse_cvt(b, insn, exit_sites, n_exits),
            OP_MOVQX => int_move(&mut || emit_sse_movq(b, insn, exit_sites, n_exits)),
            OP_PSHUFD => emit_sse_pshufd(b, insn, exit_sites, n_exits),
            OP_PINSRB | OP_PINSRW | OP_PINSRD | OP_PINSRQ | OP_PEXTRB | OP_PEXTRW | OP_PEXTRD | OP_PEXTRQ
            | OP_EXTRACTPS => emit_sse_pinsr_pextr(b, insn, exit_sites, n_exits),
            OP_PMOVSXBW | OP_PMOVSXBD | OP_PMOVSXBQ | OP_PMOVSXWD | OP_PMOVSXWQ | OP_PMOVSXDQ | OP_PMOVZXBW
            | OP_PMOVZXBD | OP_PMOVZXBQ | OP_PMOVZXWD | OP_PMOVZXWQ | OP_PMOVZXDQ => {
                emit_sse_pmovx(b, insn, exit_sites, n_exits)
            }
            OP_ROUNDSS | OP_ROUNDSD | OP_ROUNDPS | OP_ROUNDPD => emit_sse_round(b, insn, exit_sites, n_exits),
            OP_PSHUFB => emit_sse_pshufb(b, insn, exit_sites, n_exits),
            OP_PUNPCKLBW | OP_PUNPCKLWD | OP_PUNPCKLDQ | OP_PUNPCKLQDQ | OP_PUNPCKHBW | OP_PUNPCKHWD | OP_PUNPCKHDQ
            | OP_PUNPCKHQDQ => emit_sse_punpck(b, insn, exit_sites, n_exits),
            OP_MOVD => int_move(&mut || emit_sse_movd(b, insn, exit_sites, n_exits)),
            OP_UNPCKLPD | OP_UNPCKHPD | OP_MOVLHPS | OP_MOVHLPS | OP_UNPCKLPS | OP_UNPCKHPS => {
                emit_sse_unpck(b, insn, exit_sites, n_exits)
            }
            OP_CMPSS | OP_CMPSDX => emit_sse_cmps(b, insn, exit_sites, n_exits),
            OP_BLENDVPD | OP_BLENDVPS | OP_PBLENDVB => emit_sse_blendv(b, insn, exit_sites, n_exits),
            OP_MOVDDUP => emit_sse_movddup(b, insn, exit_sites, n_exits),
            OP_SHUFPS | OP_SHUFPD => emit_sse_shufp(b, insn, exit_sites, n_exits),
            OP_INSERTPS => emit_sse_insertps(b, insn, exit_sites, n_exits),
            OP_PSLLW | OP_PSLLD | OP_PSLLQ | OP_PSRLW | OP_PSRLD | OP_PSRLQ | OP_PSRAW | OP_PSRAD => {
                emit_sse_shift_imm(b, insn)
            }
            _ => 0,
        }
    }
}

/// Port of C `bitcount_flags_ok` (src/jit.c:13923): tzcnt and lzcnt define CF and ZF and leave the rest
/// undefined: with only those two read after, they are a deferred SUB record whose operands give them
/// (OCERZ_NO_BITCOUNT_FLAGS=1 interprets them).
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn bitcount_flags_ok(insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::{CF, ZF};
    // SAFETY: per the contract.
    let op = u32::from(unsafe { (*insn).op });
    if op != crate::decode::OP_TZCNT && op != crate::decode::OP_LZCNT {
        return 0;
    }
    if G_CUR_LIVE_AFTER.load(Relaxed) & crate::flags_live::FL_ALL & !(CF | ZF) != 0 {
        return 0;
    }
    i32::from(need & !(CF | ZF) == 0 && !env_set!(c"OCERZ_NO_BITCOUNT_FLAGS"))
}

/// Port of C `emit_bitscan` (src/jit.c:13929): bsf, bsr, tzcnt, lzcnt and popcnt.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_bitscan(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::decode::{OP_BSF, OP_BSR, OP_LZCNT, OP_POPCNT, OP_TZCNT, OPK_MEM, OPK_REG};
    let zr = A64_ZR as i32;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if G_DEFER.load(Relaxed) == 0 || x.nops != 2 || u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        if need != 0 && bitcount_flags_ok(insn, need) == 0 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if s.size != d.size {
            return 0;
        }
        let rsp = crate::cpu::RSP;
        let dreg = u32::from(d.reg);
        let ds = pin_slot(dreg);
        if ds < 0 || (rsp_is_ptr() != 0 && dreg == rsp) {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let rs = if u32::from(s.kind) == OPK_REG {
            let sreg = u32::from(s.reg);
            let ss = pin_slot(sreg);
            if s.high8 != 0 || ss < 0 || (rsp_is_ptr() != 0 && sreg == rsp) {
                return 0;
            }
            pin_hreg(ss)
        } else if u32::from(s.kind) == OPK_MEM {
            if emit_mem_load_any(b, insn, s, i32::from(d.size), JT1) == 0 {
                return 0;
            }
            JT1
        } else {
            return 0;
        };
        let rd = pin_hreg(ds);
        let op = u32::from(x.op);
        match op {
            OP_BSF | OP_BSR => {
                if op == OP_BSF {
                    a64_rbit(b, sf, JT0, rs);
                    a64_clz(b, sf, JT0, JT0);
                } else {
                    a64_clz(b, sf, JT0, rs);
                    a64_try_eor_imm(b, sf, JT0, JT0, if sf != 0 { 63 } else { 31 });
                }
                a64_subs_imm(b, sf, zr, rs, 0);
                a64_csel(b, 1, rd, rd, JT0, A64_EQ as i32);
                if G_NZCV_WANT.load(Relaxed) != 0 {
                    G_NZCV_KIND.store(crate::flags::CC_SUB, Relaxed);
                    G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
                }
                1
            }
            OP_TZCNT | OP_LZCNT => {
                if need != 0 {
                    a64_subs_imm(b, sf, zr, rs, 0);
                    a64_cset(b, JTT, A64_EQ as i32);
                }
                if op == OP_TZCNT {
                    a64_rbit(b, sf, rd, rs);
                    a64_clz(b, sf, rd, rd);
                } else {
                    a64_clz(b, sf, rd, rs);
                }
                if need != 0 {
                    a64_subs_imm(b, sf, zr, rd, 0);
                    a64_cset(b, JT0, A64_NE as i32);
                    a64_sub_reg(b, 0, JT0, JT0, JTT, 0);
                    a64_mov_reg(b, 0, JT1, JTT);
                    emit_defer_flags(
                        b,
                        crate::flags::cc_pack(crate::flags::CC_SUB, i32::from(d.size), 0),
                        JT0,
                        JT1,
                    );
                }
                1
            }
            OP_POPCNT => {
                a64_fmov_v_from_x(b, sf, VX0, rs);
                a64_v_cnt_8b(b, VX0, VX0);
                a64_addv_b_8b(b, VX0, VX0);
                a64_umov_w_b(b, rd, VX0, 0);
                1
            }
            _ => 0,
        }
    }
}

// TODO(port): C macro RFLAGS_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , rflags ) ) (src/jit.c:13936)

/// Port of C `emit_string_single` (src/jit.c:13994): one movs, stos or lods without a rep prefix, the direction
/// flag going to the interpreter out of line (OCERZ_NO_INLINE_STRING=1 interprets them all).
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_string_single(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::{RAX, RDI, REG_NONE, RSI};
    use crate::decode::{OP_LODS, OP_STOS, OPK_MEM, REP_NONE};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let size = i32::from(x.opsize);
        let op = u32::from(x.op);
        let m32 = x.mode32 != 0;
        if u32::from(x.rep) != REP_NONE
            || u32::from(x.seg) != crate::cpu::SEG_NONE
            || x.addrsize != if m32 { 4 } else { 8 }
        {
            return 0;
        }
        if size != 1 && size != 2 && size != 4 && (size != 8 || m32) {
            return 0;
        }
        if G_DEFER.load(Relaxed) == 0 || env_set!(c"OCERZ_NO_INLINE_STRING") {
            return 0;
        }
        let mut src: X86Operand = core::mem::zeroed();
        src.kind = OPK_MEM as u8;
        src.base = RSI as u8;
        src.index = REG_NONE as u8;
        src.size = size as u8;
        let mut dst = src;
        dst.base = RDI as u8;
        let start = (*b).p;
        a64_ldr(b, 4, JT0, 20, RF_OFF);
        let mut site = a64_label(b);
        a64_tbnz(b, JT0, 10, 0);
        // the guarded address of `op` in JTA
        let address = |b: *mut A64Buf, op: *const X86Operand| {
            if emit_mem_ea(b, insn, op, JTA) == 0 {
                (*b).p = start;
                return false;
            }
            emit_guarded_base(b, insn, core::ptr::null_mut(), core::ptr::null_mut());
            true
        };
        if op == OP_STOS {
            emit_gpr_rd(b, 1, JT1, RAX);
        } else {
            if !address(b, &raw const src) {
                return 0;
            }
            emit_guest_load_ordered(b, size, JT1, JTA, JTU);
        }
        if op == OP_LODS {
            if size >= 4 {
                emit_gpr_wr(b, JT1, RAX);
            } else {
                emit_gpr_rd(b, 1, JT0, RAX);
                a64_bfi(b, 1, JT0, JT1, 0, size * 8);
                emit_gpr_wr(b, JT0, RAX);
            }
        } else {
            if !address(b, &raw const dst) {
                return 0;
            }
            emit_guest_store_ordered(b, size, JT1, JTA, JTU);
        }
        let wide = i32::from(!m32);
        for (r, skipped) in [(RSI, OP_STOS), (RDI, OP_LODS)] {
            if op == skipped {
                continue;
            }
            let ps = pin_slot(r);
            if ps >= 0 {
                a64_add_imm(b, wide, pin_hreg(ps), pin_hreg(ps), size as u32);
            } else {
                emit_gpr_rd(b, 1, JT0, r);
                a64_add_imm(b, wide, JT0, JT0, size as u32);
                emit_gpr_wr(b, JT0, r);
            }
        }
        if oolslow_add(insn, &raw mut site, 1, a64_label(b)) == 0 {
            let done = a64_label(b);
            a64_b(b, 0);
            patch_any_branch(site, a64_label(b));
            emit_slowcall_keep_lanes(b, insn, exit_sites, n_exits);
            a64_patch_b(done, a64_label(b));
        }
    }
    1
}

/// Port of C `bt_cf_lazy` (src/jit.c:14004): whether a bt's CF can go into a deferred record of its own, no flag
/// but CF being read after it (OCERZ_NO_BT_LAZY_CF=1 materializes).
pub(super) fn bt_cf_lazy(need: u64) -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_BT_LAZY_CF").is_some());
    let live = G_CUR_LIVE_AFTER.load(Relaxed);
    i32::from(!off && need != 0 && live & (JIT_ARITH_FLAGS & !crate::cpu::CF) == 0)
}

/// Port of C `emit_bts_mem` (src/jit.c:14017): bts, btr and btc on memory, locked or not: the byte that holds the
/// bit set, cleared or flipped by a byte atomic in ordered mode and a load and store in plain mode, CF the bit as
/// it was (OCERZ_NO_BTS_MEM=1 interprets them).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites` and `n_exits` the block's
/// exit list; under the JIT lock.
pub(super) unsafe fn emit_bts_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_BTR, OP_BTS, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, o) = (&x.ops[0], &x.ops[1]);
        let bits = u32::from(d.size) * 8;
        if mem_native_store_ok() == 0
            || (rsp_is_ptr() != 0 && u32::from(d.index) == crate::cpu::RSP)
            || env_set!(c"OCERZ_NO_BTS_MEM")
        {
            return 0;
        }
        let imm = u32::from(o.kind) == OPK_IMM;
        let mut ro = 0;
        if u32::from(o.kind) == OPK_REG {
            let Some(r) = pinned_reg(o) else { return 0 };
            ro = r;
        } else if !imm {
            return 0;
        }
        let lazy = bt_cf_lazy(need) != 0;
        let mat = need != 0 && !lazy;
        if mat {
            emit_materialize(b);
        }
        if emit_mem_ea(b, insn, d, JTA) == 0 {
            return 0;
        }
        emit_guarded_base(b, insn, exit_sites, n_exits);
        let mut n = 0;
        if imm {
            n = o.imm as u32 & (bits - 1);
            if n >> 3 != 0 {
                a64_add_imm(b, 1, JTA, JTA, n >> 3);
            }
            a64_mov_imm64(b, JT1, 1 << (n & 7));
        } else {
            emit_bit_offset(b, o.size, ro);
            a64_asr_imm(b, 1, JT2, JT1, 3);
            a64_add_reg(b, 1, JTA, JTA, JT2, 0);
            a64_try_and_imm(b, 1, JT2, JT1, 7);
            a64_mov_imm64(b, JT1, 1);
            a64_lslv(b, 0, JT1, JT1, JT2);
        }
        let op = u32::from(x.op);
        if G_PLAIN_MEM.load(Relaxed) == 0 {
            let opc = if op == OP_BTS {
                3
            } else if op == OP_BTR {
                1
            } else {
                2
            };
            a64_ldop_al(b, 1, opc, JT1, JT0, JTA);
        } else {
            a64_ldr(b, 1, JT0, JTA, 0);
            emit_bit_change(b, op, 0, JTU, JT0);
            a64_str(b, 1, JTU, JTA, 0);
        }
        if imm {
            a64_ubfx(b, 1, JT0, JT0, (n & 7) as i32, 1);
        } else {
            a64_lsrv(b, 1, JT0, JT0, JT2);
            a64_try_and_imm(b, 1, JT0, JT0, 1);
        }
        emit_bt_cf(b, mat, lazy);
    }
    1
}

/// Port of C `emit_bt` (src/jit.c:14074): bt, bts, btr and btc.
///
/// # Safety
///
/// As [`emit_bts_mem`].
pub(super) unsafe fn emit_bt(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_BT, OPK_IMM, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if G_DEFER.load(Relaxed) == 0 || x.nops != 2 || u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        if x.addrsize != 8 && !(x.addrsize == 4 && x.mode32 != 0) {
            return 0;
        }
        let (d, o) = (&x.ops[0], &x.ops[1]);
        let size = d.size;
        if size != 2 && size != 4 && size != 8 {
            return 0;
        }
        let op = u32::from(x.op);
        let (dk, ok) = (u32::from(d.kind), u32::from(o.kind));
        if op != OP_BT && dk == OPK_MEM {
            return emit_bts_mem(b, insn, need, exit_sites, n_exits);
        }
        let bits = u32::from(size) * 8;
        let bit = |v: u64| v as u32 & (bits - 1);
        // the bit offset's host register, unless it is an immediate
        let offset_reg = || {
            if ok == OPK_REG {
                pinned_reg(o)
            } else {
                (ok == OPK_IMM).then_some(-1)
            }
        };
        if op != OP_BT {
            if dk != OPK_REG {
                return 0;
            }
            let Some(rd) = pinned_reg(d) else { return 0 };
            let Some(ro) = offset_reg() else { return 0 };
            let lazy = bt_cf_lazy(need) != 0;
            if need != 0 && !lazy {
                emit_materialize(b);
            }
            let sf = i32::from(size == 8);
            if ok == OPK_IMM {
                let n = bit(o.imm);
                a64_ubfx(b, 1, JT0, rd, n as i32, 1);
                a64_mov_imm64(b, JT1, 1u64 << n);
            } else {
                a64_try_and_imm(b, 1, JT2, ro, u64::from(bits - 1));
                a64_lsrv(b, 1, JT0, rd, JT2);
                a64_try_and_imm(b, 1, JT0, JT0, 1);
                a64_mov_imm64(b, JT1, 1);
                a64_lslv(b, 1, JT1, JT1, JT2);
            }
            if size == 2 {
                a64_uxth(b, JT2, rd);
                emit_bit_change(b, op, 0, JT2, JT2);
                a64_bfi(b, 1, rd, JT2, 0, 16);
            } else {
                emit_bit_change(b, op, sf, rd, rd);
            }
            emit_bt_cf(b, need != 0 && !lazy, lazy);
            return 1;
        }
        let Some(ro) = offset_reg() else { return 0 };
        let lazy = bt_cf_lazy(need) != 0;
        let mat = need != 0 && !lazy;
        if mat {
            emit_materialize(b);
        }
        if dk == OPK_REG {
            let Some(rd) = pinned_reg(d) else { return 0 };
            if ok == OPK_IMM {
                a64_ubfx(b, 1, JT0, rd, bit(o.imm) as i32, 1);
            } else {
                a64_try_and_imm(b, 1, JT1, ro, u64::from(bits - 1));
                a64_lsrv(b, 1, JT0, rd, JT1);
                a64_try_and_imm(b, 1, JT0, JT0, 1);
            }
        } else if dk == OPK_MEM {
            if emit_mem_ea(b, insn, d, JTA) == 0 {
                return 0;
            }
            emit_guarded_base(b, insn, exit_sites, n_exits);
            if ok == OPK_IMM {
                let n = bit(o.imm);
                if n >> 3 != 0 {
                    a64_add_imm(b, 1, JTA, JTA, n >> 3);
                }
                emit_guest_load_ordered(b, 1, JT0, JTA, JTU);
                a64_ubfx(b, 1, JT0, JT0, (n & 7) as i32, 1);
            } else {
                emit_bit_offset(b, o.size, ro);
                a64_asr_imm(b, 1, JT2, JT1, 3);
                a64_add_reg(b, 1, JTA, JTA, JT2, 0);
                emit_guest_load_ordered(b, 1, JT0, JTA, JTU);
                a64_try_and_imm(b, 1, JT1, JT1, 7);
                a64_lsrv(b, 1, JT0, JT0, JT1);
                a64_try_and_imm(b, 1, JT0, JT0, 1);
            }
        } else {
            return 0;
        }
        emit_bt_cf(b, mat, lazy);
    }
    1
}

/// Port of C `emit_push_pop_mem` (src/jit.c:14178): push and pop of a memory operand.
///
/// # Safety
///
/// As [`emit_bts_mem`].
pub(super) unsafe fn emit_push_pop_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::{RSP, SEG_FS, SEG_GS, SEG_NONE};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.mode32 != 0 {
            return emit_push_pop_mem32(b, insn, exit_sites, n_exits);
        }
        // With rsp's register a host pointer the stack side needs no guard in the Wine layout either.
        if G_PIN_CLASS.load(Relaxed) != 3
            || pin_slot(RSP) < 0
            || stack_plain_access_ok() == 0
            || !(G_LOWPTR.load(Relaxed) != 0 || (jgb_usable() != 0 && stack_guard_needed() == 0))
        {
            return 0;
        }
        let m = &x.ops[0];
        if x.nops != 1 || u32::from(m.kind) != crate::decode::OPK_MEM || m.size != 8 {
            return 0;
        }
        let seg = u32::from(x.seg);
        if x.addrsize != 8 || (seg != SEG_NONE && seg != SEG_GS && seg != SEG_FS) {
            return 0;
        }
        let hs = pin_hreg(pin_slot(RSP));
        if u32::from(x.op) == crate::decode::OP_PUSH {
            if emit_mem_load_plain(b, insn, m, 8, JT1) == 0 {
                if emit_mem_ea(b, insn, m, JTA) == 0 {
                    return 0;
                }
                emit_guarded_base(b, insn, exit_sites, n_exits);
                emit_guest_load_ordered(b, 8, JT1, JTA, JTU);
            }
            emit_push_pinned(b, hs, JT1);
            return 1;
        }
        if u32::from(m.base) == RSP || u32::from(m.index) == RSP {
            return 0;
        }
        if rsp_is_ptr() != 0 {
            a64_ldr(b, 8, JT1, hs, 0);
        } else {
            a64_ldr_regoff(b, 8, JT1, JGB, hs, 0);
        }
        if emit_plain_mem_fast(b, insn, m, 8, JT1, 1, 0) == 0 {
            if emit_mem_ea(b, insn, m, JTA) == 0 {
                return 0;
            }
            emit_guarded_base(b, insn, exit_sites, n_exits);
            emit_guest_store_ordered(b, 8, JT1, JTA, JTU);
        }
        a64_add_imm(b, 1, hs, hs, 8);
    }
    1
}

/// Port of C `emit_leave` (src/jit.c:14212).
///
/// # Safety
///
/// As [`emit_bts_mem`].
pub(super) unsafe fn emit_leave(
    b: *mut A64Buf,
    insn: *const X86Insn,
    _exit_sites: *mut *mut u32,
    _n_exits: *mut i32,
) -> i32 {
    use crate::cpu::{RBP, RSP};
    // SAFETY: per the contract.
    unsafe {
        if (*insn).mode32 != 0 {
            return emit_leave32(b, insn);
        }
        let class3 = G_PIN_CLASS.load(Relaxed) == 3 && pin_slot(RSP) >= 0 && pin_slot(RBP) >= 0;
        if G_LOWPTR.load(Relaxed) != 0 && class3 && stack_plain_access_ok() != 0 {
            // rsp takes rbp's value, so its delta first, then the pop off the host pointer.
            let hs = pin_hreg(pin_slot(RSP));
            let hb = pin_hreg(pin_slot(RBP));
            emit_delta_of(b, JGB, hb);
            a64_str(b, 8, JGB, 20, LOW_DELTA_OFF);
            a64_add_reg(b, 1, hs, hb, JGB, 0);
            a64_ldr_post64(b, hb, hs, 8);
            return 1;
        }
        if !class3 || stack_plain_access_ok() == 0 || jgb_usable() == 0 || stack_guard_needed() != 0 {
            return 0;
        }
        let hs = pin_hreg(pin_slot(RSP));
        let hb = pin_hreg(pin_slot(RBP));
        if rsp_is_ptr() != 0 {
            if jgb_zero() != 0 {
                a64_mov_reg(b, 1, hs, hb);
            } else {
                a64_add_reg(b, 1, hs, hb, JGB, 0);
            }
            a64_ldr_post64(b, hb, hs, 8);
            return 1;
        }
        a64_mov_reg(b, 1, hs, hb);
        if stack_identity() != 0 {
            a64_ldr_post64(b, hb, hs, 8);
            return 1;
        }
        a64_ldr_regoff(b, 8, hb, JGB, hs, 0);
        a64_add_imm(b, 1, hs, hs, 8);
    }
    1
}

/// Port of C `emit_shiftd32` (src/jit.c:14255): shld and shrd of 32-bit code, with a count in cl or a memory
/// destination too.  Only the immediate register-pair path builds a live flag record.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_shiftd32(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::{RCX, RSP};
    use crate::decode::{OP_SHLD, OP_SHRD, OPK_IMM, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s, c) = (&x.ops[0], &x.ops[1], &x.ops[2]);
        let dmem = u32::from(d.kind) == OPK_MEM;
        if u32::from(s.kind) != OPK_REG || s.high8 != 0 || s.size != 4 || d.size != 4 {
            return 0;
        }
        if !dmem && (u32::from(d.kind) != OPK_REG || d.high8 != 0) {
            return 0;
        }
        let ptr = rsp_is_ptr() != 0;
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        if dmem
            && (u32::from(x.seg) != crate::cpu::SEG_NONE
                || mem_native_store_ok() == 0
                || (ptr && (u32::from(d.base) == RSP || u32::from(d.index) == RSP)))
        {
            return 0;
        }
        if ptr && (sreg == RSP || (!dmem && dreg == RSP)) {
            return 0;
        }
        let cl = u32::from(c.kind) == OPK_REG;
        if cl && (u32::from(c.reg) != RCX || c.high8 != 0 || c.size != 1) {
            return 0;
        }
        if !cl && u32::from(c.kind) != OPK_IMM {
            return 0;
        }
        let icnt = if cl { 0 } else { c.imm as u32 & 31 };
        let op = u32::from(x.op);
        if !dmem && !cl && pin_slot(dreg) >= 0 && pin_slot(sreg) >= 0 {
            if icnt == 0 {
                return 1;
            }
            let rd = pin_hreg(pin_slot(dreg));
            let rs = pin_hreg(pin_slot(sreg));
            let right = op == OP_SHRD;
            if need != 0 {
                a64_mov_reg(b, 0, JT0, rd);
            }
            let (hi, lo) = if right { (rs, rd) } else { (rd, rs) };
            a64_extr(b, 0, rd, hi, lo, if right { icnt } else { 32 - icnt } as i32);
            if need != 0 {
                let kind = if right {
                    crate::flags::CC_SHRD
                } else {
                    crate::flags::CC_SHLD
                };
                emit_defer_flags(b, crate::flags::cc_pack(kind, 4, icnt), JT0, rd);
            }
            return 1;
        }
        if need != 0 {
            return 0;
        }
        if !cl && icnt == 0 {
            return 1;
        }
        let mut zero = core::ptr::null_mut();
        if cl {
            emit_gpr_rd(b, 0, JT2, RCX);
            a64_try_and_imm(b, 0, JT2, JT2, 31);
            zero = a64_label(b);
            a64_cbz(b, 0, JT2, 0);
        }
        if dmem {
            if emit_mem_ea(b, insn, d, JTA) == 0 {
                return 0;
            }
            emit_guarded_base(b, insn, core::ptr::null_mut(), core::ptr::null_mut());
            emit_guest_load_ordered(b, 4, JT0, JTA, JTU);
        } else {
            emit_gpr_rd(b, 0, JT0, dreg);
        }
        emit_gpr_rd(b, 0, JT1, sreg);
        if op == OP_SHLD {
            a64_orr_reg(b, 1, JT0, JT1, JT0, 32);
            if cl {
                a64_lslv(b, 1, JT0, JT0, JT2);
            } else {
                a64_lsl_imm(b, 1, JT0, JT0, icnt as i32);
            }
            a64_lsr_imm(b, 1, JT0, JT0, 32);
        } else {
            a64_orr_reg(b, 1, JT0, JT0, JT1, 32);
            if cl {
                a64_lsrv(b, 1, JT0, JT0, JT2);
            } else {
                a64_lsr_imm(b, 1, JT0, JT0, icnt as i32);
            }
        }
        if dmem {
            emit_guest_store_ordered(b, 4, JT0, JTA, JTU);
        } else {
            a64_mov_reg(b, 0, JT0, JT0);
            emit_gpr_wr(b, JT0, dreg);
        }
        if !zero.is_null() {
            a64_patch_cbz(zero, a64_label(b));
        }
    }
    1
}

/// Port of C `emit_shiftd` (src/jit.c:14321): shld and shrd.  The 16-bit forms by an immediate of 1-16 are
/// translated too (OCERZ_NO_SHIFTD16=1 interprets them).
///
/// # Safety
///
/// As [`emit_shiftd32`].
pub(super) unsafe fn emit_shiftd(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OP_SHRD, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if G_DEFER.load(Relaxed) == 0 || x.nops != 3 {
            return 0;
        }
        let (d, s, c) = (&x.ops[0], &x.ops[1], &x.ops[2]);
        if x.mode32 != 0 && d.size == 4 {
            return emit_shiftd32(b, insn, need);
        }
        if need != 0 {
            return 0;
        }
        let no16 = cached!(bool, getenv(c"OCERZ_NO_SHIFTD16").is_some());
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        let right = u32::from(x.op) == OP_SHRD;
        let reg = |o: &X86Operand| u32::from(o.kind) == OPK_REG && o.high8 == 0;
        let imm = u32::from(c.kind) == OPK_IMM;
        let pins =
            || pin_slot(dreg) >= 0 && pin_slot(sreg) >= 0 && !(rsp_is_ptr() != 0 && (dreg == RSP || sreg == RSP));
        if !no16 && reg(d) && d.size == 2 && reg(s) && s.size == 2 && imm && pins() {
            let cnt = c.imm as u32 & 31;
            if cnt == 0 {
                return 1;
            }
            if cnt > 16 {
                return 0;
            }
            let rd = pin_hreg(pin_slot(dreg));
            let rs = pin_hreg(pin_slot(sreg));
            if right {
                a64_uxth(b, JT0, rd);
                a64_orr_reg(b, 0, JT0, JT0, rs, 16);
                a64_lsr_imm(b, 0, JT0, JT0, cnt as i32);
            } else {
                a64_uxth(b, JT0, rs);
                a64_orr_reg(b, 0, JT0, JT0, rd, 16);
                a64_lsr_imm(b, 0, JT0, JT0, 16 - cnt as i32);
            }
            a64_bfi(b, 1, rd, JT0, 0, 16);
            return 1;
        }
        if !reg(d) || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if !reg(s) || s.size != d.size || !imm {
            return 0;
        }
        if !pins() {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let bits = u32::from(d.size) * 8;
        let cnt = c.imm as u32 & if sf != 0 { 63 } else { 31 };
        if cnt == 0 {
            return 1;
        }
        let rd = pin_hreg(pin_slot(dreg));
        let rs = pin_hreg(pin_slot(sreg));
        if right {
            a64_extr(b, sf, rd, rs, rd, cnt as i32);
        } else {
            a64_extr(b, sf, rd, rd, rs, (bits - cnt) as i32);
        }
    }
    1
}

/// Port of C `emit_sse_pinsr_pextr` (src/jit.c:14364): pinsr, pextr and extractps with pinned XMM registers.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_pinsr_pextr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 3 || sse_enabled() == 0 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let op = u32::from(x.op);
        let esize: i32 = match op {
            OP_PINSRB | OP_PEXTRB => 1,
            OP_PINSRW | OP_PEXTRW => 2,
            OP_PINSRD | OP_PEXTRD | OP_EXTRACTPS => 4,
            _ => 8,
        };
        let lanes = 16 / esize;
        let idx = (x.ops[2].imm as u32 & (lanes as u32 - 1)) as i32;
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if matches!(op, OP_PINSRB | OP_PINSRW | OP_PINSRD | OP_PINSRQ) {
            if u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
                return 0;
            }
            l0_flush_reg(b, dr);
            l0_inval(dr);
            let vd = xmm_vreg(dr);
            if u32::from(s.kind) == OPK_REG {
                if s.high8 != 0 {
                    return 0;
                }
                emit_gpr_rd(b, 1, JT0, sr);
            } else if u32::from(s.kind) != OPK_MEM || emit_mem_load_any(b, insn, s, esize, JT0) == 0 {
                return 0;
            }
            a64_ins_gpr(b, esize, vd, idx, JT0);
            return 1;
        }
        if u32::from(s.kind) != OPK_XMM || xmm_is_pinned(sr) == 0 {
            return 0;
        }
        let vs = xmm_vreg(sr);
        if u32::from(d.kind) == OPK_REG {
            if d.high8 != 0 {
                return 0;
            }
            a64_umov_gpr(b, esize, JT0, vs, idx);
            emit_gpr_wr(b, JT0, dr);
            return 1;
        }
        if u32::from(d.kind) == OPK_MEM {
            a64_umov_gpr(b, esize, JT0, vs, idx);
            if emit_plain_mem_fast(b, insn, d, esize, JT0, 1, 0) != 0 {
                return 1;
            }
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, d, esize, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            a64_umov_gpr(b, esize, JT1, vs, idx);
            emit_sse_mem_st_gpr(b, esize, JT1);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `emit_sse_pmovx` (src/jit.c:14412): the sign and zero extensions.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_pmovx(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 2 || sse_enabled() == 0 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let op = u32::from(x.op);
        let sx = i32::from(matches!(
            op,
            OP_PMOVSXBW | OP_PMOVSXBD | OP_PMOVSXBQ | OP_PMOVSXWD | OP_PMOVSXWQ | OP_PMOVSXDQ
        ));
        // source element size, widening steps, source bytes
        let Some((from, steps, srcw)) = pmovx_shape(op) else {
            return 0;
        };
        let vsrc;
        if u32::from(s.kind) == OPK_XMM {
            let sr = u32::from(s.reg);
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
            vsrc = xmm_vreg(sr);
        } else if u32::from(s.kind) == OPK_MEM {
            if srcw == 2 {
                if emit_mem_load_any(b, insn, s, 2, JT0) == 0 {
                    return 0;
                }
                a64_fmov_v_from_x(b, 0, VX1, JT0);
            } else {
                let mut skip = core::ptr::null_mut();
                if emit_sse_mem_addr(b, insn, s, srcw, exit_sites, n_exits, &raw mut skip) == 0 {
                    return 0;
                }
                emit_sse_mem_ld(b, srcw, VX1);
                patch_guard_skip(skip, a64_label(b));
            }
            vsrc = VX1;
        } else {
            return 0;
        }
        let vd = xmm_vreg(dr);
        let (mut cur, mut e) = (vsrc, from);
        for _ in 0..steps {
            a64_v_xtl(b, sx, e, vd, cur);
            cur = vd;
            e *= 2;
        }
    }
    1
}

/// Port of C `emit_sse_round` (src/jit.c:14455): roundss, roundsd, roundps and roundpd.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
pub(super) unsafe fn emit_sse_round(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 3 || sse_enabled() == 0 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let op = u32::from(x.op);
        let imm = x.ops[2].imm as u32;
        // the frint mode: nearest, down, up, toward zero, or MXCSR's
        let mode = if imm & 4 != 0 { 4 } else { (imm & 3) as i32 };
        let dbl = i32::from(op == OP_ROUNDSD || op == OP_ROUNDPD);
        let vd = xmm_vreg(dr);
        if op == OP_ROUNDPS || op == OP_ROUNDPD {
            let vs = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
            if vs < 0 {
                return 0;
            }
            a64_v_frint(b, dbl, mode, vd, vs);
            return 1;
        }
        let vs = emit_sse_operand(b, insn, s, if dbl != 0 { 8 } else { 4 }, exit_sites, n_exits);
        if vs < 0 {
            return 0;
        }
        a64_frint_s(b, dbl, mode, VX0, vs);
        emit_ins_low(b, dbl != 0, vd, VX0);
    }
    1
}

/// Port of C `emit_mskb_bits` (src/jit.c:14482): the weight of each byte's sign bit, loaded into `vt`.
///
/// # Safety
///
/// As [`push_v_literal`].
pub(super) unsafe fn emit_mskb_bits(b: *mut A64Buf, vt: i32) {
    // SAFETY: per the contract.
    unsafe { push_v_literal(b, vt, 0x8040_2010_0804_0201, 0x8040_2010_0804_0201) };
}

/// Port of C `emit_pmovmskb` (src/jit.c:14493).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_pmovmskb(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::decode::{OPK_REG, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if sse_enabled() == 0 || x.nops != 2 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let sr = u32::from(s.reg);
        if u32::from(s.kind) != OPK_XMM || xmm_is_pinned(sr) == 0 {
            return 0;
        }
        if G_N_RASLIT.load(Relaxed) as u64 >= RASLIT_MAX {
            return 0;
        }
        let dreg = u32::from(d.reg);
        let ds = pin_slot(dreg);
        if ds < 0 || (rsp_is_ptr() != 0 && dreg == crate::cpu::RSP) {
            return 0;
        }
        a64_v_sshr_16b(b, VX0, xmm_vreg(sr), 7);
        emit_mskb_bits(b, VX1);
        a64_v_and(b, VX0, VX0, VX1);
        for _ in 0..3 {
            a64_v_addp_16b(b, VX0, VX0, VX0);
        }
        a64_umov_w_h(b, pin_hreg(ds), VX0, 0);
    }
    1
}

/// Port of C `vex_inline_enabled` (src/jit.c:14513).
pub(super) fn vex_inline_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_INLINE_VEX").is_none()))
}

/// C `static uint16_t g_ymmh_zero` (src/jit.c:14519).
pub(super) static G_YMMH_ZERO: AtomicU16 = AtomicU16::new(0);

/// Port of C `ymmh_src` (src/jit.c:14520): a register holding ymm `xr`'s high half: its cache lane, or `vtmp`
/// after loading or zeroing it.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn ymmh_src(b: *mut A64Buf, xr: u32, vtmp: i32) -> i32 {
    let lane = yc_reg(xr);
    if lane >= 0 {
        return lane;
    }
    // SAFETY: per the contract.
    unsafe {
        if G_YMMH_ZERO.load(Relaxed) & (1 << xr) != 0 {
            a64_v_zero(b, vtmp);
        } else {
            a64_ldr_v(b, 16, vtmp, 20, YMMH_OFF + xr * 16);
        }
    }
    vtmp
}

/// Port of C `ymmh_dst` (src/jit.c:14527).
pub(super) fn ymmh_dst(xr: u32, vtmp: i32) -> i32 {
    let lane = yc_reg(xr);
    if lane >= 0 { lane } else { vtmp }
}

/// Port of C `emit_ymmh_ld` (src/jit.c:14528).
///
/// # Safety
///
/// As [`ymmh_src`].
pub(super) unsafe fn emit_ymmh_ld(b: *mut A64Buf, vd: i32, xr: u32) {
    // SAFETY: per the contract.
    unsafe {
        let v = ymmh_src(b, xr, vd);
        if v != vd {
            a64_v_mov(b, vd, v);
        }
    }
}

/// Port of C `emit_ymmh_st` (src/jit.c:14533).
///
/// # Safety
///
/// As [`ymmh_src`].
pub(super) unsafe fn emit_ymmh_st(b: *mut A64Buf, vs: i32, xr: u32) {
    G_YMMH_ZERO.fetch_and(!(1 << xr), Relaxed);
    let lane = yc_reg(xr);
    // SAFETY: per the contract.
    unsafe {
        if lane >= 0 {
            if vs != lane {
                a64_v_mov(b, lane, vs);
            }
            G_YC_DIRTY.fetch_or(1 << xr, Relaxed);
            return;
        }
        a64_str_v(b, 16, vs, 20, YMMH_OFF + xr * 16);
    }
}

/// Port of C `emit_ymmh_clear` (src/jit.c:14543): ymm `xr`'s high half zeroed, once until it is written.
///
/// # Safety
///
/// As [`ymmh_src`].
pub(super) unsafe fn emit_ymmh_clear(b: *mut A64Buf, xr: u32) {
    if G_YMMH_ZERO.load(Relaxed) & (1 << xr) != 0 {
        return;
    }
    let lane = yc_reg(xr);
    let zero = G_ZERO_VREG.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if lane >= 0 {
            a64_v_zero(b, lane);
            G_YC_DIRTY.fetch_or(1 << xr, Relaxed);
        } else if zero >= 0 {
            a64_str_v(b, 16, zero, 20, YMMH_OFF + xr * 16);
        } else {
            a64_str(b, 8, A64_ZR as i32, 20, YMMH_OFF + xr * 16);
            a64_str(b, 8, A64_ZR as i32, 20, YMMH_OFF + xr * 16 + 8);
        }
    }
    G_YMMH_ZERO.fetch_or(1 << xr, Relaxed);
}

/// C `static uint32_t * g_vex_mem_skip` (src/jit.c:14558).
pub(super) static G_VEX_MEM_SKIP: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `emit_vex_mem_addr` (src/jit.c:14559): the address of a 32-byte operand, both halves reachable.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `m` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_vex_mem_addr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, m, 16, exit_sites, n_exits, &raw mut skip) == 0 {
            return 0;
        }
        G_VEX_MEM_SKIP.store(skip, Relaxed);
        let dsp = G_SSE_MEM_DISP.load(Relaxed) as i32;
        let hi = dsp.wrapping_add(16);
        let plain = G_SSE_MEM_PLAINACC.load(Relaxed) != 0 || vec_tso_relaxed() != 0;
        if !q_offset_ok(dsp) || !q_offset_ok(hi) || (!plain && dsp != 0) {
            let ra = G_SSE_MEM_RA.load(Relaxed);
            if dsp > 0 && dsp <= 4095 {
                a64_add_imm(b, 1, JTA, ra, dsp as u32);
            } else if (-4095..0).contains(&dsp) {
                a64_sub_imm(b, 1, JTA, ra, (-dsp) as u32);
            } else {
                a64_mov_imm64(b, JTU, i64::from(dsp) as u64);
                a64_add_reg(b, 1, JTA, ra, JTU, 0);
            }
            ea_cache_reset();
            G_SSE_MEM_RA.store(JTA, Relaxed);
            G_SSE_MEM_DISP.store(0, Relaxed);
        }
    }
    1
}

/// Port of C `emit_vex_mem_acc` (src/jit.c:14577): the 16 bytes at `off` of the operand, loaded or stored.
///
/// # Safety
///
/// After [`emit_vex_mem_addr`].
pub(super) unsafe fn emit_vex_mem_acc(b: *mut A64Buf, v: i32, off: u32, store: i32) {
    let ra = G_SSE_MEM_RA.load(Relaxed);
    let disp = G_SSE_MEM_DISP.load(Relaxed).wrapping_add(off) as i32;
    let plain = G_SSE_MEM_PLAINACC.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if store != 0 {
            emit_v_st_at(b, 16, v, ra, disp, plain);
        } else {
            emit_v_ld_at(b, 16, v, ra, disp, plain);
        }
    }
}

/// Port of C `emit_vex_mem_done` (src/jit.c:14583).
///
/// # Safety
///
/// As [`emit_vex_mem_acc`].
pub(super) unsafe fn emit_vex_mem_done(b: *mut A64Buf) {
    let skip = G_VEX_MEM_SKIP.swap(core::ptr::null_mut(), Relaxed);
    // SAFETY: per the contract.
    unsafe { patch_guard_skip(skip, a64_label(b)) };
}

/// Port of C `emit_vex_ld128` (src/jit.c:14588): a 16-byte (or smaller) memory operand into `vd`.
///
/// # Safety
///
/// As [`emit_vex_mem_addr`].
pub(super) unsafe fn emit_vex_ld128(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    size: i32,
    vd: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if size == 16 && emit_plain_mem_fast(b, insn, m, 16, vd, 0, 1) != 0 {
            return 1;
        }
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, m, size, exit_sites, n_exits, &raw mut skip) == 0 {
            return 0;
        }
        emit_sse_mem_ld(b, size, vd);
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `emit_vex_lane128` (src/jit.c:14604): vinsertf128/i128, vextractf128/i128 and vperm2f128/i128.  Every
/// lane a result takes is in scratch before any destination is written, memory included (OCERZ_NO_VEX_LANE128=1
/// interprets them).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites` and `n_exits` the block's
/// exit list; under the JIT lock.
pub(super) unsafe fn emit_vex_lane128(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if x.nops != 3 || u32::from(x.ops[2].kind) != OPK_IMM || env_set!(c"OCERZ_NO_VEX_LANE128") {
            return 0;
        }
        let imm = x.ops[2].imm as u32;
        let op = u32::from(x.op);
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let pinned = |r: u32| xmm_is_pinned(r) != 0;
        if op == OP_VEXTRACTF128 || op == OP_VEXTRACTI128 {
            if sk != OPK_XMM || !pinned(sr) {
                return 0;
            }
            if dk == OPK_XMM {
                if !pinned(dr) {
                    return 0;
                }
                if imm & 1 != 0 {
                    emit_ymmh_ld(b, xmm_vreg(dr), sr);
                } else if dr != sr {
                    a64_v_mov(b, xmm_vreg(dr), xmm_vreg(sr));
                }
                emit_ymmh_clear(b, dr);
                return 1;
            }
            if dk != OPK_MEM {
                return 0;
            }
            let half = |b: *mut A64Buf| {
                if imm & 1 != 0 {
                    ymmh_src(b, sr, VX1)
                } else {
                    xmm_vreg(sr)
                }
            };
            let v = half(b);
            if emit_plain_mem_fast(b, insn, d, 16, v, 1, 1) != 0 {
                return 1;
            }
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, d, 16, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            let v = half(b);
            emit_sse_mem_st(b, 16, v);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
        let v1 = u32::from(x.vvvv);
        if dk != OPK_XMM || !pinned(dr) || !pinned(v1) {
            return 0;
        }
        if op == OP_VINSERTF128 || op == OP_VINSERTI128 {
            if !emit_vex_src128_to(b, insn, s, VX1, exit_sites, n_exits) {
                return 0;
            }
            if imm & 1 != 0 {
                if v1 != dr {
                    a64_v_mov(b, xmm_vreg(dr), xmm_vreg(v1));
                }
                emit_ymmh_st(b, VX1, dr);
            } else {
                if v1 != dr {
                    let h = ymmh_src(b, v1, VX2);
                    emit_ymmh_st(b, h, dr);
                }
                a64_v_mov(b, xmm_vreg(dr), VX1);
            }
            return 1;
        }
        if op != OP_VPERM2F128 && op != OP_VPERM2I128 {
            return 0;
        }
        if (sk == OPK_XMM && !pinned(sr)) || (sk != OPK_XMM && sk != OPK_MEM) {
            return 0;
        }
        let sel = [imm & 3, (imm >> 4) & 3];
        let zero = [imm & 0x08 != 0, imm & 0x80 != 0];
        let dst = [VX0, VX1];
        let from_mem = |k: usize| sk == OPK_MEM && !zero[k] && sel[k] >= 2;
        if from_mem(0) || from_mem(1) {
            if emit_vex_mem_addr(b, insn, s, exit_sites, n_exits) == 0 {
                return 0;
            }
            for k in 0..2 {
                if from_mem(k) {
                    emit_vex_mem_acc(b, dst[k], if sel[k] == 3 { 16 } else { 0 }, 0);
                }
            }
            emit_vex_mem_done(b);
        }
        for k in 0..2 {
            if zero[k] || (sel[k] >= 2 && sk == OPK_MEM) {
                continue;
            }
            let xr = if sel[k] >= 2 { sr } else { v1 };
            if sel[k] & 1 != 0 {
                emit_ymmh_ld(b, dst[k], xr);
            } else {
                a64_v_mov(b, dst[k], xmm_vreg(xr));
            }
        }
        if zero[0] {
            a64_v_zero(b, xmm_vreg(dr));
        } else {
            a64_v_mov(b, xmm_vreg(dr), VX0);
        }
        if zero[1] {
            emit_ymmh_clear(b, dr);
        } else {
            emit_ymmh_st(b, VX1, dr);
        }
    }
    1
}

/// Port of C `vex_src256_to` (src/jit.c:14679): a 32-byte source into `vlo` and `vhi`.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn vex_src256_to(
    b: *mut A64Buf,
    insn: *const X86Insn,
    s: *const X86Operand,
    vlo: i32,
    vhi: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let o = &*s;
        if u32::from(o.kind) == crate::decode::OPK_XMM {
            let sr = u32::from(o.reg);
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
            a64_v_mov(b, vlo, xmm_vreg(sr));
            emit_ymmh_ld(b, vhi, sr);
            return 1;
        }
        i32::from(
            u32::from(o.kind) == crate::decode::OPK_MEM && emit_vex_ld256(b, insn, s, vlo, vhi, exit_sites, n_exits),
        )
    }
}

/// Port of C `vperm_bytes` (src/jit.c:14694): the table indices of element `k`, `esz` bytes wide.
pub(super) fn vperm_bytes(_elem: u32, k: u32, esz: u32) -> u64 {
    (0..esz).fold(0, |v, j| v | u64::from(k * esz + j) << (8 * j))
}

/// Port of C `emit_permd_idx` (src/jit.c:14702): byte indices from dword indices: (k & 7) * 4 in each byte of a
/// dword, then + 0, 1, 2, 3.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock; a literal slot free.
pub(super) unsafe fn emit_permd_idx(b: *mut A64Buf, vd: i32, vsrc: i32, vt: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_v_shl_imm(b, 2, vd, vsrc, 29);
        a64_v_ushr_imm(b, 2, vd, vd, 27);
        a64_v_shl_imm(b, 2, vt, vd, 8);
        a64_v_orr(b, vd, vd, vt);
        a64_v_shl_imm(b, 2, vt, vd, 16);
        a64_v_orr(b, vd, vd, vt);
        emit_v_literal(b, vt, 0x0302_0100_0302_0100, 0x0302_0100_0302_0100);
        a64_v_add(b, 0, vd, vd, vt);
    }
}

/// Port of C `emit_vex_perm` (src/jit.c:14713): vpermq/vpermpd and vpermilps/vpermilpd with an immediate,
/// vpermd/vpermps, vpblendd and the 256-bit vcvtps2pd (OCERZ_NO_VEX_PERM=1 interprets them).
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_perm(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    let wide = l != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let op = u32::from(x.op);
        let dr = u32::from(d.reg);
        if u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 || env_set!(c"OCERZ_NO_VEX_PERM") {
            return 0;
        }
        if G_N_RASLIT.load(Relaxed) as u64 + 2 > RASLIT_MAX {
            return 0;
        }
        let nds = u64::from(x.vex) & VEX_NDS != 0;
        let has_imm = x.nops == 3 && u32::from(x.ops[2].kind) == OPK_IMM;
        let imm = x.ops[2].imm as u32;
        let v1 = u32::from(x.vvvv);
        match op {
            OP_VPERMQ | OP_VPERMPD => {
                if !wide || !has_imm || !emit_vex_src(b, insn, s, true, exit_sites, n_exits) {
                    return 0;
                }
                let q: [u64; 4] = core::array::from_fn(|i| vperm_bytes(i as u32, (imm >> (2 * i)) & 3, 8));
                emit_v_literal(b, VX2, q[0], q[1]);
                a64_v_tbl2(b, VX2, VX0, VX2);
                emit_v_literal(b, VX3, q[2], q[3]);
                a64_v_tbl2(b, VX3, VX0, VX3);
                emit_vex_result(b, dr, VX2, VX3, true);
            }
            OP_VPERMD | OP_VPERMPS => {
                if !wide || x.nops != 2 || !nds || xmm_is_pinned(v1) == 0 {
                    return 0;
                }
                if !emit_vex_src(b, insn, s, true, exit_sites, n_exits) {
                    return 0;
                }
                emit_permd_idx(b, VX2, xmm_vreg(v1), VX3);
                a64_v_tbl2(b, VX2, VX0, VX2);
                a64_v_mov(b, xmm_vreg(dr), VX2);
                emit_ymmh_ld(b, VX2, v1);
                emit_permd_idx(b, VX2, VX2, VX3);
                a64_v_tbl2(b, VX2, VX0, VX2);
                emit_ymmh_st(b, VX2, dr);
            }
            OP_VPERMILPS | OP_VPERMILPD => {
                if !has_imm || nds || !emit_vex_src(b, insn, s, wide, exit_sites, n_exits) {
                    return 0;
                }
                let (lo, hi) = if op == OP_VPERMILPS {
                    let w: [u64; 4] =
                        core::array::from_fn(|i| u64::from(vperm_bytes(i as u32, (imm >> (2 * i)) & 3, 4) as u32));
                    let lo = [w[0] | w[1] << 32, w[2] | w[3] << 32];
                    (lo, lo)
                } else {
                    (
                        [vperm_bytes(0, imm & 1, 8), vperm_bytes(1, (imm >> 1) & 1, 8)],
                        [vperm_bytes(0, (imm >> 2) & 1, 8), vperm_bytes(1, (imm >> 3) & 1, 8)],
                    )
                };
                emit_v_literal(b, VX2, lo[0], lo[1]);
                a64_v_tbl1(b, VX3, VX0, VX2);
                if wide {
                    if hi != lo {
                        emit_v_literal(b, VX2, hi[0], hi[1]);
                    }
                    a64_v_tbl1(b, VX1, VX1, VX2);
                }
                emit_vex_result(b, dr, VX3, VX1, wide);
            }
            OP_VPBLENDD => {
                if !has_imm || !nds || xmm_is_pinned(v1) == 0 {
                    return 0;
                }
                if !emit_vex_src(b, insn, s, wide, exit_sites, n_exits) {
                    return 0;
                }
                let m: [u64; 4] = core::array::from_fn(|i| {
                    let lane = |bit: usize, v: u64| if (imm >> bit) & 1 != 0 { v } else { 0 };
                    lane(2 * i, 0xffff_ffff) | lane(2 * i + 1, 0xffff_ffff << 32)
                });
                emit_v_literal(b, VX2, m[0], m[1]);
                a64_v_bsl(b, VX2, VX0, xmm_vreg(v1));
                if wide {
                    emit_v_literal(b, VX3, m[2], m[3]);
                    emit_ymmh_ld(b, VX0, v1);
                    a64_v_bsl(b, VX3, VX1, VX0);
                }
                emit_vex_result(b, dr, VX2, VX3, wide);
            }
            OP_CVTPS2PD => {
                if !wide || x.nops != 2 {
                    return 0;
                }
                let mut vs = VX0;
                if u32::from(s.kind) == OPK_XMM {
                    let sr = u32::from(s.reg);
                    if xmm_is_pinned(sr) == 0 {
                        return 0;
                    }
                    vs = xmm_vreg(sr);
                } else if emit_vex_ld128(b, insn, s, 16, VX0, exit_sites, n_exits) == 0 {
                    return 0;
                }
                a64_v_fcvtl(b, VX2, vs);
                a64_v_fcvtl2(b, VX3, vs);
                emit_vex_result(b, dr, VX2, VX3, true);
            }
            _ => return 0,
        }
    }
    1
}

/// Port of C `emit_vex_mov` (src/jit.c:14809): the VEX full moves, 16 or 32 bytes.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_mov(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_XMM, VEX_NDS};
    let wide = l != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if x.nops != 2 || u64::from(x.vex) & VEX_NDS != 0 {
            return 0;
        }
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if dk == OPK_XMM {
            if xmm_is_pinned(dr) == 0 {
                return 0;
            }
            let vd = xmm_vreg(dr);
            if sk == OPK_XMM {
                if xmm_is_pinned(sr) == 0 {
                    return 0;
                }
                if sr != dr {
                    a64_v_mov(b, vd, xmm_vreg(sr));
                    if wide {
                        let h = ymmh_src(b, sr, VX0);
                        emit_ymmh_st(b, h, dr);
                    }
                }
                if !wide {
                    emit_ymmh_clear(b, dr);
                }
                return 1;
            }
            if sk != OPK_MEM {
                return 0;
            }
            if !wide {
                if emit_vex_ld128(b, insn, s, 16, vd, exit_sites, n_exits) == 0 {
                    return 0;
                }
                emit_ymmh_clear(b, dr);
                return 1;
            }
            if emit_vex_mem_addr(b, insn, s, exit_sites, n_exits) == 0 {
                return 0;
            }
            let vh = ymmh_dst(dr, VX1);
            let dl = G_SSE_MEM_DISP.load(Relaxed) as i32;
            if (G_SSE_MEM_PLAINACC.load(Relaxed) != 0 || vec_tso_relaxed() != 0)
                && dl % 16 == 0
                && (-1024..=1008).contains(&dl)
            {
                a64_ldp_q_off(b, VX0, vh, G_SSE_MEM_RA.load(Relaxed), dl);
            } else {
                emit_vex_mem_acc(b, VX0, 0, 0);
                emit_vex_mem_acc(b, vh, 16, 0);
            }
            a64_v_mov(b, vd, VX0);
            emit_vex_mem_done(b);
            emit_ymmh_st(b, vh, dr);
            return 1;
        }
        if dk != OPK_MEM || sk != OPK_XMM || xmm_is_pinned(sr) == 0 {
            return 0;
        }
        let vs = xmm_vreg(sr);
        if !wide {
            if emit_plain_mem_fast(b, insn, d, 16, vs, 1, 1) != 0 {
                return 1;
            }
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, d, 16, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_st(b, 16, vs);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
        if emit_vex_mem_addr(b, insn, d, exit_sites, n_exits) == 0 {
            return 0;
        }
        let vh = ymmh_src(b, sr, VX1);
        emit_vex_mem_acc(b, vs, 0, 1);
        emit_vex_mem_acc(b, vh, 16, 1);
        emit_vex_mem_done(b);
    }
    1
}

/// Port of C `emit_vex_int` (src/jit.c:14863): a three-operand integer or bitwise VEX op of kind `kind`.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_int(
    b: *mut A64Buf,
    insn: *const X86Insn,
    kind: i32,
    esz: i32,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_XMM, VEX_NDS};
    let wide = l != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u64::from(x.vex) & VEX_NDS == 0 || x.nops != 2 || u32::from(d.kind) != OPK_XMM {
            return 0;
        }
        let (dr, sr, v1) = (u32::from(d.reg), u32::from(s.reg), u32::from(x.vvvv));
        if xmm_is_pinned(dr) == 0 || xmm_is_pinned(v1) == 0 {
            return 0;
        }
        let s_xmm = u32::from(s.kind) == OPK_XMM;
        if s_xmm {
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
        } else if u32::from(s.kind) != OPK_MEM {
            return 0;
        }
        let vd = xmm_vreg(dr);
        let va = xmm_vreg(v1);
        let mut vb = VX0;
        if s_xmm && sr == v1 && sse_int_self_zero(kind) != 0 {
            a64_v_zero(b, vd);
            emit_ymmh_clear(b, dr);
            return 1;
        }
        let mut vbh = VX1;
        if s_xmm {
            vb = xmm_vreg(sr);
            if wide {
                vbh = ymmh_src(b, sr, VX1);
            }
        } else if wide {
            if !emit_vex_ld256(b, insn, s, VX0, VX1, exit_sites, n_exits) {
                return 0;
            }
        } else if emit_vex_ld128(b, insn, s, 16, VX0, exit_sites, n_exits) == 0 {
            return 0;
        }
        if wide {
            let vah = ymmh_src(b, v1, VX2);
            let vdh = ymmh_dst(dr, VX2);
            emit_sse_int_op(b, kind, esz, vdh, vah, vbh);
            emit_sse_int_op(b, kind, esz, vd, va, vb);
            emit_ymmh_st(b, vdh, dr);
            return 1;
        }
        emit_sse_int_op(b, kind, esz, vd, va, vb);
        emit_ymmh_clear(b, dr);
    }
    1
}

/// Port of C `emit_vex_pmovmskb` (src/jit.c:14900): vpmovmskb, 16 or 32 bytes.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_vex_pmovmskb(b: *mut A64Buf, insn: *const X86Insn, l: i32) -> i32 {
    use crate::decode::{OPK_REG, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        if l == 0 {
            return emit_pmovmskb(b, insn);
        }
        let x = &*insn;
        if x.nops != 2 {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let sr = u32::from(s.reg);
        if u32::from(s.kind) != OPK_XMM || xmm_is_pinned(sr) == 0 {
            return 0;
        }
        if G_N_RASLIT.load(Relaxed) as u64 >= RASLIT_MAX {
            return 0;
        }
        let dreg = u32::from(d.reg);
        let ds = pin_slot(dreg);
        if ds < 0 || (rsp_is_ptr() != 0 && dreg == crate::cpu::RSP) {
            return 0;
        }
        emit_mskb_bits(b, VX1);
        emit_ymmh_ld(b, VX2, sr);
        a64_v_sshr_16b(b, VX0, xmm_vreg(sr), 7);
        a64_v_sshr_16b(b, VX2, VX2, 7);
        a64_v_and(b, VX0, VX0, VX1);
        a64_v_and(b, VX2, VX2, VX1);
        for _ in 0..3 {
            a64_v_addp_16b(b, VX0, VX0, VX0);
            a64_v_addp_16b(b, VX2, VX2, VX2);
        }
        a64_umov_w_h(b, JT0, VX0, 0);
        a64_umov_w_h(b, JT1, VX2, 0);
        a64_orr_reg(b, 0, pin_hreg(ds), JT0, JT1, 16);
    }
    1
}

/// Port of C `emit_vex_broadcast` (src/jit.c:14926): the broadcasts of 1 to 16 bytes.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_broadcast(
    b: *mut A64Buf,
    insn: *const X86Insn,
    esz: i32,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_VBROADCASTSD, OPK_MEM, OPK_XMM};
    let wide = l != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        if !wide && (esz == 16 || u32::from(x.op) == OP_VBROADCASTSD) {
            return 0;
        }
        let vd = xmm_vreg(dr);
        if u32::from(s.kind) == OPK_XMM {
            let sr = u32::from(s.reg);
            if esz == 16 || xmm_is_pinned(sr) == 0 {
                return 0;
            }
            let vs = xmm_vreg(sr);
            match esz {
                1 => a64_v_dup_b(b, vd, vs, 0),
                2 => a64_v_dup_h(b, vd, vs, 0),
                4 => a64_v_dup_s(b, vd, vs, 0),
                _ => a64_v_dup_d(b, vd, vs, 0),
            }
        } else if u32::from(s.kind) != OPK_MEM {
            return 0;
        } else if esz == 16 {
            if emit_vex_ld128(b, insn, s, 16, vd, exit_sites, n_exits) == 0 {
                return 0;
            }
        } else {
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, s, esz, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_ld_gpr(b, esz, JT0);
            patch_guard_skip(skip, a64_label(b));
            a64_v_dup_gpr(b, esz, vd, JT0);
        }
        if wide {
            emit_ymmh_st(b, vd, dr);
        } else {
            emit_ymmh_clear(b, dr);
        }
    }
    1
}

/// Port of C `emit_vex_pmovx` (src/jit.c:14956): the VEX sign and zero extensions by one step.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_pmovx(
    b: *mut A64Buf,
    insn: *const X86Insn,
    sgn: i32,
    from: i32,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_XMM};
    let wide = l != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let vd = xmm_vreg(dr);
        let mut vs = VX1;
        if u32::from(s.kind) == OPK_XMM {
            let sr = u32::from(s.reg);
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
            vs = xmm_vreg(sr);
        } else if u32::from(s.kind) != OPK_MEM
            || emit_vex_ld128(b, insn, s, if wide { 16 } else { 8 }, VX1, exit_sites, n_exits) == 0
        {
            return 0;
        }
        if wide {
            a64_v_xtl2(b, sgn, from, VX0, vs);
            a64_v_xtl(b, sgn, from, vd, vs);
            emit_ymmh_st(b, VX0, dr);
        } else {
            a64_v_xtl(b, sgn, from, vd, vs);
            emit_ymmh_clear(b, dr);
        }
    }
    1
}

/// Port of C `emit_vex_shift_imm` (src/jit.c:14979): the VEX packed shifts by a constant.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_vex_shift_imm(b: *mut A64Buf, insn: *const X86Insn, kind: i32, esz: i32, l: i32) -> i32 {
    use crate::decode::{OPK_IMM, OPK_XMM, VEX_NDD};
    let wide = l != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if u64::from(x.vex) & VEX_NDD == 0 || x.nops != 3 {
            return 0;
        }
        let (d, c, s) = (&x.ops[0], &x.ops[1], &x.ops[2]);
        if u32::from(d.kind) != OPK_XMM || u32::from(c.kind) != OPK_IMM || u32::from(s.kind) != OPK_XMM {
            return 0;
        }
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if xmm_is_pinned(dr) == 0 || xmm_is_pinned(sr) == 0 {
            return 0;
        }
        let cnt = c.imm as u32 & 0xff;
        if wide {
            emit_ymmh_ld(b, VX1, sr);
            emit_simd_shift_imm(b, kind, esz, VX1, VX1, cnt);
        }
        emit_simd_shift_imm(b, kind, esz, xmm_vreg(dr), xmm_vreg(sr), cnt);
        if wide {
            emit_ymmh_st(b, VX1, dr);
        } else {
            emit_ymmh_clear(b, dr);
        }
    }
    1
}

/// Port of C `inexact_nan_env` (src/jit.c:14996).
pub(super) fn inexact_nan_env() -> i32 {
    i32::from(inexact_env())
}

/// Port of C `emit_vex_fp_op` (src/jit.c:15002): a packed op of kind 0 add, 1 sub, 2 mul, 3 div, 4 max, 5 min,
/// else sqrt; answers whether its NaN results may need fixing (max and min do not).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_vex_fp_op(b: *mut A64Buf, kind: i32, dbl: i32, vr: i32, va: i32, vb: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        match kind {
            0 => a64_v_fadd(b, dbl, vr, va, vb),
            1 => a64_v_fsub(b, dbl, vr, va, vb),
            2 => a64_v_fmul(b, dbl, vr, va, vb),
            3 => a64_v_fdiv(b, dbl, vr, va, vb),
            4 => {
                a64_v_fcmgt(b, dbl, vr, va, vb);
                a64_v_bsl(b, vr, va, vb);
                return 0;
            }
            5 => {
                a64_v_fcmgt(b, dbl, vr, vb, va);
                a64_v_bsl(b, vr, va, vb);
                return 0;
            }
            _ => a64_v_fsqrt(b, dbl, vr, vb),
        }
    }
    1
}

/// Port of C `emit_vex_fp_lane` (src/jit.c:15014): the packed op with x86's NaN results.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_vex_fp_lane(b: *mut A64Buf, kind: i32, dbl: i32, vr: i32, va: i32, vb: i32, t1: i32) {
    // SAFETY: per the contract.
    unsafe {
        if emit_vex_fp_op(b, kind, dbl, vr, va, vb) == 0 {
            return;
        }
        let va = if kind == 6 { vb } else { va };
        if nan_is_free() {
            return;
        }
        emit_nan_fix_packed2(b, dbl, vr, va, vb, t1, t1);
    }
}

/// Port of C `emit_vex_cvtdq2ps256` (src/jit.c:15021).
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_cvtdq2ps256(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let s_xmm = u32::from(s.kind) == OPK_XMM;
        if s_xmm {
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
        } else if u32::from(s.kind) != OPK_MEM {
            return 0;
        }
        let (lo, hi);
        if s_xmm {
            lo = xmm_vreg(sr);
            hi = ymmh_src(b, sr, VX2);
        } else {
            if !emit_vex_ld256(b, insn, s, VX0, VX2, exit_sites, n_exits) {
                return 0;
            }
            (lo, hi) = (VX0, VX2);
        }
        let dh = ymmh_dst(dr, VX3);
        a64_v_scvtf_4s(b, dh, hi);
        a64_v_scvtf_4s(b, xmm_vreg(dr), lo);
        emit_ymmh_st(b, dh, dr);
    }
    1
}

/// Port of C `emit_vex_fp256` (src/jit.c:15043): a 256-bit packed floating-point op, a NaN anywhere sending it to
/// the interpreter.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_fp256(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_XMM, VEX_NDS};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let Some((kind, dbl)) = packed_fp_kind(u32::from(x.op)) else {
            return 0;
        };
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let sq = kind == 6;
        let (dr, sr, v1) = (u32::from(d.reg), u32::from(s.reg), u32::from(x.vvvv));
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        if !sq && (u64::from(x.vex) & VEX_NDS == 0 || xmm_is_pinned(v1) == 0) {
            return 0;
        }
        let s_xmm = u32::from(s.kind) == OPK_XMM;
        if s_xmm {
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
        } else if u32::from(s.kind) != OPK_MEM {
            return 0;
        }
        let (mut lb, mut sh, mut ah) = (VX0, VX2, VX1);
        if !s_xmm {
            if !emit_vex_ld256(b, insn, s, VX0, VX2, exit_sites, n_exits) {
                return 0;
            }
        } else {
            sh = ymmh_src(b, sr, VX2);
            lb = xmm_vreg(sr);
        }
        if !sq {
            ah = ymmh_src(b, v1, VX1);
        }
        let mut dh = ymmh_dst(dr, VX3);
        if dh == ah || dh == sh {
            dh = VX3;
        }
        let chk = emit_vex_fp_op(b, kind, dbl, dh, ah, sh) != 0 && !inexact_env() && crate::cpu::afp() == 0;
        emit_vex_fp_op(b, kind, dbl, VX1, if sq { lb } else { xmm_vreg(v1) }, lb);
        if !chk {
            a64_v_mov(b, xmm_vreg(dr), VX1);
            emit_ymmh_st(b, dh, dr);
            return 1;
        }
        a64_v_fcmeq(b, dbl, VX0, VX1, VX1);
        a64_v_fcmeq(b, dbl, VX2, dh, dh);
        a64_v_and(b, VX0, VX0, VX2);
        a64_v_uminv_4s(b, VX0, VX0);
        a64_fmov_x_from_v(b, 0, JT0, VX0);
        let site = a64_label(b);
        a64_cbz(b, 0, JT0, 0);
        a64_v_mov(b, xmm_vreg(dr), VX1);
        emit_ymmh_st(b, dh, dr);
        emit_slow_arm(b, insn, site, exit_sites, n_exits);
    }
    1
}

/// Port of C `emit_vex_fp128_alias` (src/jit.c:15100): a VEX op whose second source is the destination, so the
/// first cannot be moved there first.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_vex_fp128_alias(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::decode::{OPK_XMM, VEX_NDS};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let Some((op, is_dbl, packed)) = sse_fp_shape(u32::from(x.op)) else {
            return 0;
        };
        if packed && op == FpOp::Sqrt {
            return 0;
        }
        let kind = op as i32;
        let dbl = i32::from(is_dbl);
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if x.nops != 2
            || u64::from(x.vex) & VEX_NDS == 0
            || u32::from(d.kind) != OPK_XMM
            || u32::from(s.kind) != OPK_XMM
        {
            return 0;
        }
        let (dr, sr, v1) = (u32::from(d.reg), u32::from(s.reg), u32::from(x.vvvv));
        if sr != dr || v1 == dr || xmm_is_pinned(dr) == 0 || xmm_is_pinned(v1) == 0 {
            return 0;
        }
        let vd = xmm_vreg(dr);
        G_SCALAR_MERGE_NEXT.store(0, Relaxed);
        if packed {
            emit_vex_fp_lane(b, kind, dbl, VX2, xmm_vreg(v1), xmm_vreg(sr), VX3);
            a64_v_mov(b, vd, VX2);
        } else {
            let va = l0_src2(b, v1, dbl);
            let vb = l0_src2(b, dr, dbl);
            let mut t = if l0_enabled() != 0 { l0_alloc2(b, dr, dbl) } else { VX2 };
            if t < 0 {
                t = VX2;
            }
            let (mut fa, mut fb) = (va, vb);
            if t == va || t == vb {
                emit_s_mov(b, dbl, VX3, if t == va { va } else { vb });
                if t == va {
                    fa = VX3;
                }
                if t == vb {
                    fb = VX3;
                }
            }
            match op {
                FpOp::Add | FpOp::Sub | FpOp::Mul | FpOp::Div => emit_s_fp(b, op, dbl, t, va, vb),
                FpOp::Max | FpOp::Min => {
                    a64_fcmp(b, dbl, va, vb);
                    a64_fcsel(b, dbl, t, va, vb, if op == FpOp::Max { A64_GT } else { A64_MI } as i32);
                }
                FpOp::Sqrt => a64_fsqrt_s(b, dbl, t, vb),
            }
            if !nan_is_free() {
                if kind < 4 {
                    emit_nan_fix_scalar2(b, dbl, t, fa, fb);
                } else if op == FpOp::Sqrt {
                    emit_nan_fix_scalar2(b, dbl, t, fb, fb);
                }
            }
            G_FCMP_SELF_IDX.store(-1, Relaxed);
            a64_v_mov(b, vd, xmm_vreg(v1));
            emit_xmm_st_lo(b, if is_dbl { 8 } else { 4 }, t, dr);
        }
        emit_ymmh_clear(b, dr);
    }
    1
}

/// Port of C `emit_vex_cmps_alias` (src/jit.c:15159): a VEX cmpss or cmpsd whose second source is the destination.
///
/// # Safety
///
/// As [`emit_vex_fp128_alias`].
pub(super) unsafe fn emit_vex_cmps_alias(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let dr = u32::from(x.ops[0].reg);
        let v1 = u32::from(x.vvvv);
        let dbl = i32::from(u32::from(x.op) == crate::decode::OP_CMPSDX);
        let pred = x.ops[2].imm as u32 & 7;
        let va = l0_src2(b, v1, dbl);
        let vb = l0_src2(b, dr, dbl);
        emit_cmps_pred(b, dbl, pred, VX2, va, vb);
        a64_v_mov(b, xmm_vreg(dr), xmm_vreg(v1));
        emit_xmm_st_lo(b, if dbl != 0 { 8 } else { 4 }, VX2, dr);
        l0_inval(dr);
        emit_ymmh_clear(b, dr);
    }
    1
}

/// Port of C `emit_blend_mask` (src/jit.c:15173): each element of the mask register spread from its sign bit.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_blend_mask(b: *mut A64Buf, op: u32, vd: i32, vm: i32, vz: i32) {
    // SAFETY: per the contract.
    unsafe {
        if op == crate::decode::OP_BLENDVPD {
            a64_v_sshr_2d(b, vd, vm, 63);
        } else if op == crate::decode::OP_BLENDVPS {
            a64_v_sshr_4s(b, vd, vm, 31);
        } else {
            a64_v_zero(b, vz);
            a64_v_cmgt(b, 0, vd, vz, vm);
        }
    }
}

/// Port of C `emit_vex_blendv` (src/jit.c:15179): vblendvps, vblendvpd and vpblendvb.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_blendv(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_XMM, VEX_IS4};
    let wide = l != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s, m) = (&x.ops[0], &x.ops[1], &x.ops[2]);
        if x.nops != 3
            || u64::from(x.vex) & VEX_IS4 == 0
            || u32::from(d.kind) != OPK_XMM
            || u32::from(m.kind) != OPK_XMM
        {
            return 0;
        }
        let (dr, sr, mr, v1) = (u32::from(d.reg), u32::from(s.reg), u32::from(m.reg), u32::from(x.vvvv));
        if xmm_is_pinned(dr) == 0 || xmm_is_pinned(mr) == 0 || xmm_is_pinned(v1) == 0 {
            return 0;
        }
        let s_xmm = u32::from(s.kind) == OPK_XMM;
        if s_xmm {
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
        } else if u32::from(s.kind) != OPK_MEM {
            return 0;
        }
        let (vv, vm, vd) = (xmm_vreg(v1), xmm_vreg(mr), xmm_vreg(dr));
        let mut vs = VX0;
        if s_xmm {
            vs = xmm_vreg(sr);
            if wide {
                emit_ymmh_ld(b, VX1, sr);
            }
        } else if wide {
            if !emit_vex_ld256(b, insn, s, VX0, VX1, exit_sites, n_exits) {
                return 0;
            }
        } else if emit_vex_ld128(b, insn, s, 16, VX0, exit_sites, n_exits) == 0 {
            return 0;
        }
        let op = u32::from(x.op);
        emit_blend_mask(b, op, VX2, vm, VX3);
        a64_v_bsl(b, VX2, vs, vv);
        if wide {
            emit_ymmh_ld(b, VX3, mr);
            emit_blend_mask(b, op, VX3, VX3, VX0);
            emit_ymmh_ld(b, VX0, v1);
            a64_v_bsl(b, VX3, VX1, VX0);
            a64_v_mov(b, vd, VX2);
            emit_ymmh_st(b, VX3, dr);
            return 1;
        }
        a64_v_mov(b, vd, VX2);
        emit_ymmh_clear(b, dr);
    }
    1
}

/// Port of C `emit_vex_cmps_fused` (src/jit.c:15213): the compare half of a fused cmps and blendv: the mask left in
/// VX2.
///
/// # Safety
///
/// As [`emit_vex_fp128_alias`].
pub(super) unsafe fn emit_vex_cmps_fused(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let dbl = i32::from(u32::from(x.op) == crate::decode::OP_CMPSDX);
        let va = l0_src2(b, u32::from(x.vvvv & 15), dbl);
        let vb = l0_src2(b, u32::from(x.ops[1].reg), dbl);
        emit_cmps_pred(b, dbl, x.ops[2].imm as u32 & 7, VX2, va, vb);
        G_CMPS_MASK_IDX.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
        l0_inval(u32::from(x.ops[0].reg));
    }
    1
}

/// Port of C `emit_vex_blendv_fused` (src/jit.c:15222): the blendv half, taking the mask from VX2.
///
/// # Safety
///
/// As [`emit_vex_lane128`]; `c` the compare before `insn`.
pub(super) unsafe fn emit_vex_blendv_fused(
    b: *mut A64Buf,
    insn: *const X86Insn,
    c: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (x, cx) = (&*insn, &*c);
        let dbl = i32::from(u32::from(x.op) == crate::decode::OP_BLENDVPD);
        let m = u32::from(cx.ops[0].reg);
        let cv = u32::from(cx.vvvv & 15);
        let d = u32::from(x.ops[0].reg);
        let s1 = u32::from(x.vvvv & 15);
        let s2 = u32::from(x.ops[1].reg);
        let have = G_CMPS_MASK_IDX.load(Relaxed) == G_CUR_INSN_IDX.load(Relaxed) - 1;
        G_CMPS_MASK_IDX.store(-1, Relaxed);
        if !have {
            for r in [s1, s2, d, m] {
                l0_flush_reg(b, r);
            }
            l0_inval(d);
            return emit_vex_blendv(b, insn, 0, exit_sites, n_exits);
        }
        let mask_to = |b: *mut A64Buf, r: u32| {
            if r != cv {
                a64_v_mov(b, xmm_vreg(r), xmm_vreg(cv));
            }
            emit_ins_low(b, dbl != 0, xmm_vreg(r), VX2);
        };
        if m != d {
            mask_to(b, m);
            emit_ymmh_clear(b, m);
        }
        let vd_old = l0_src2(b, d, dbl);
        let t = l0_alloc2(b, d, dbl);
        if t < 0 {
            l0_flush_reg(b, s1);
            l0_flush_reg(b, s2);
            if m == d {
                mask_to(b, d);
            }
            return emit_vex_blendv(b, insn, 0, exit_sites, n_exits);
        }
        let v1 = if s1 == d { vd_old } else { l0_src2(b, s1, dbl) };
        let v2 = if s2 == d { vd_old } else { l0_src2(b, s2, dbl) };
        if v2 == t {
            a64_v_bif(b, t, v1, VX2);
        } else {
            if v1 != t {
                emit_s_mov(b, dbl, t, v1);
            }
            a64_v_bit(b, t, v2, VX2);
        }
        if dbl != 0 {
            a64_v_sshr_2d(b, VX3, xmm_vreg(cv), 63);
        } else {
            a64_v_sshr_4s(b, VX3, xmm_vreg(cv), 31);
        }
        a64_v_bsl(b, VX3, xmm_vreg(s2), xmm_vreg(s1));
        a64_v_mov(b, xmm_vreg(d), VX3);
        G_L0_DIRTY.fetch_or(1 << d, Relaxed);
        emit_ymmh_clear(b, d);
    }
    1
}

/// Port of C `bmi_src` (src/jit.c:15263): a BMI source's host register (`tmp` for memory), -1 when it has no
/// inline form.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `o` the instruction being translated; under the JIT lock.
pub(super) unsafe fn bmi_src(b: *mut A64Buf, insn: *const X86Insn, o: *const X86Operand, size: i32, tmp: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let op = &*o;
        if u32::from(op.kind) == crate::decode::OPK_REG {
            if i32::from(op.size) != size {
                return -1;
            }
            return pinned_reg(op).unwrap_or(-1);
        }
        if u32::from(op.kind) == crate::decode::OPK_MEM && emit_mem_load_any(b, insn, o, size, tmp) != 0 {
            return tmp;
        }
    }
    -1
}

/// Port of C `emit_bmi` (src/jit.c:15272): the BMI1 and BMI2 integer ops.
///
/// # Safety
///
/// As [`bmi_src`].
pub(super) unsafe fn emit_bmi(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::RDX;
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.mode32 != 0 || u32::from(x.seg) != crate::cpu::SEG_NONE || x.nops < 2 {
            return 0;
        }
        let d = &x.ops[0];
        let size = i32::from(d.size);
        let sf = i32::from(size == 8);
        if (size != 4 && size != 8) || u32::from(d.kind) != OPK_REG {
            return 0;
        }
        let Some(rd) = pinned_reg(d) else { return 0 };
        let bits = size as u32 * 8;
        let op = u32::from(x.op);
        let src = |b: *mut A64Buf, i: usize, tmp: i32| bmi_src(b, insn, &x.ops[i], size, tmp);
        match op {
            OP_RORX => {
                if x.nops != 3 || u32::from(x.ops[2].kind) != OPK_IMM {
                    return 0;
                }
                let rs = src(b, 1, JT0);
                if rs < 0 {
                    return 0;
                }
                let c = x.ops[2].imm as u32 & (bits - 1);
                if c == 0 {
                    a64_mov_reg(b, sf, rd, rs);
                } else {
                    a64_extr(b, sf, rd, rs, rs, c as i32);
                }
                1
            }
            OP_SHLX | OP_SHRX | OP_SARX => {
                if x.nops != 3 {
                    return 0;
                }
                let rs = src(b, 1, JT0);
                let rc = src(b, 2, JT1);
                if rs < 0 || rc < 0 {
                    return 0;
                }
                if op == OP_SHLX {
                    a64_lslv(b, sf, rd, rs, rc);
                } else if op == OP_SHRX {
                    a64_lsrv(b, sf, rd, rs, rc);
                } else {
                    a64_asrv(b, sf, rd, rs, rc);
                }
                1
            }
            OP_ANDN => {
                if x.nops != 3 || (need != 0 && G_DEFER.load(Relaxed) == 0) {
                    return 0;
                }
                let r1 = src(b, 1, JT0);
                let r2 = src(b, 2, JT1);
                if r1 < 0 || r2 < 0 {
                    return 0;
                }
                a64_bic_reg(b, sf, rd, r2, r1, 0);
                if need != 0 {
                    emit_defer_flags(b, crate::flags::cc_pack(crate::flags::CC_LOGIC, size, 0), rd, rd);
                }
                1
            }
            OP_BLSR | OP_BLSMSK | OP_BLSI => {
                if need != 0 {
                    return 0;
                }
                let rs = src(b, 1, JT0);
                if rs < 0 {
                    return 0;
                }
                if op == OP_BLSI {
                    a64_neg_reg(b, sf, JT1, rs);
                } else {
                    a64_sub_imm(b, sf, JT1, rs, 1);
                }
                if op == OP_BLSMSK {
                    a64_eor_reg(b, sf, rd, rs, JT1, 0);
                } else {
                    a64_and_reg(b, sf, rd, rs, JT1, 0);
                }
                1
            }
            OP_BZHI => {
                if need != 0 || x.nops != 3 {
                    return 0;
                }
                let rs = src(b, 1, JT0);
                let rc = src(b, 2, JT1);
                if rs < 0 || rc < 0 {
                    return 0;
                }
                a64_try_and_imm(b, 1, JT2, rc, 0xff);
                a64_mov_imm64(b, JT1, u64::MAX);
                a64_lslv(b, sf, JT1, JT1, JT2);
                a64_bic_reg(b, sf, JT1, rs, JT1, 0);
                a64_subs_imm(b, 1, A64_ZR as i32, JT2, bits);
                a64_csel(b, sf, rd, rs, JT1, A64_CS as i32);
                1
            }
            OP_MULX => {
                if x.nops != 3 || pin_slot(RDX) < 0 {
                    return 0;
                }
                let lo = &x.ops[1];
                if u32::from(lo.kind) != OPK_REG {
                    return 0;
                }
                let Some(rlo) = pinned_reg(lo) else { return 0 };
                let rs = src(b, 2, JT0);
                if rs < 0 {
                    return 0;
                }
                let rdx = pin_hreg(pin_slot(RDX));
                if sf != 0 {
                    a64_umulh(b, JT1, rdx, rs);
                    a64_mul(b, 1, JT2, rdx, rs);
                    a64_mov_reg(b, 1, rlo, JT2);
                    a64_mov_reg(b, 1, rd, JT1);
                } else {
                    a64_mov_reg(b, 0, JT1, rdx);
                    a64_mov_reg(b, 0, JT2, rs);
                    a64_mul(b, 1, JT2, JT1, JT2);
                    a64_mov_reg(b, 0, rlo, JT2);
                    a64_lsr_imm(b, 1, rd, JT2, 32);
                }
                1
            }
            _ => 0,
        }
    }
}

/// Port of C `emit_vex_shufp` (src/jit.c:15359): vshufps and vshufpd.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_shufp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_IMM, OPK_MEM, OPK_XMM, VEX_NDS};
    let wide = l != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dbl = i32::from(u32::from(x.op) == crate::decode::OP_SHUFPD);
        if x.nops != 3
            || u64::from(x.vex) & VEX_NDS == 0
            || u32::from(d.kind) != OPK_XMM
            || u32::from(x.ops[2].kind) != OPK_IMM
        {
            return 0;
        }
        let (dr, sr, v1) = (u32::from(d.reg), u32::from(s.reg), u32::from(x.vvvv));
        if xmm_is_pinned(dr) == 0 || xmm_is_pinned(v1) == 0 {
            return 0;
        }
        let s_xmm = u32::from(s.kind) == OPK_XMM;
        if s_xmm {
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
        } else if u32::from(s.kind) != OPK_MEM {
            return 0;
        }
        let imm = x.ops[2].imm as u32;
        let mut vb = VX0;
        if s_xmm {
            vb = xmm_vreg(sr);
            if wide {
                emit_ymmh_ld(b, VX3, sr);
            }
        } else if wide {
            if !emit_vex_ld256(b, insn, s, VX0, VX3, exit_sites, n_exits) {
                return 0;
            }
        } else if emit_vex_ld128(b, insn, s, 16, VX0, exit_sites, n_exits) == 0 {
            return 0;
        }
        if wide {
            emit_ymmh_ld(b, VX1, v1);
            emit_shufp_lane(b, dbl, if dbl != 0 { imm >> 2 } else { imm }, VX2, VX1, VX3);
            emit_ymmh_st(b, VX2, dr);
        }
        emit_shufp_lane(b, dbl, imm, VX2, xmm_vreg(v1), vb);
        a64_v_mov(b, xmm_vreg(dr), VX2);
        if !wide {
            emit_ymmh_clear(b, dr);
        }
    }
    1
}

/// Port of C `emit_vex_insertps` (src/jit.c:15390).
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_insertps(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let d = &x.ops[0];
        let (dr, v1) = (u32::from(d.reg), u32::from(x.vvvv));
        if u64::from(x.vex) & crate::decode::VEX_NDS == 0
            || u32::from(d.kind) != crate::decode::OPK_XMM
            || xmm_is_pinned(dr) == 0
            || xmm_is_pinned(v1) == 0
        {
            return 0;
        }
        if emit_insertps_to(b, insn, xmm_vreg(v1), exit_sites, n_exits) == 0 {
            return 0;
        }
        a64_v_mov(b, xmm_vreg(dr), VX2);
        emit_ymmh_clear(b, dr);
    }
    1
}

/// Port of C `emit_vex_movddup256` (src/jit.c:15400).
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_movddup256(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 {
            return 0;
        }
        let mut vs = VX0;
        if u32::from(s.kind) == OPK_XMM {
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
            emit_ymmh_ld(b, VX1, sr);
            vs = xmm_vreg(sr);
        } else if u32::from(s.kind) != OPK_MEM || !emit_vex_ld256(b, insn, s, VX0, VX1, exit_sites, n_exits) {
            return 0;
        }
        a64_v_dup_d(b, VX1, VX1, 0);
        a64_v_dup_d(b, xmm_vreg(dr), vs, 0);
        emit_ymmh_st(b, VX1, dr);
    }
    1
}

/// Port of C `emit_vex_fma` (src/jit.c:15423): the FMA3 instructions, scalar and packed, a NaN result going to the
/// interpreter.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_fma(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_VFMA_FIRST, OPK_MEM, OPK_XMM, VEX_L};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let idx = (u32::from(x.op) - OP_VFMA_FIRST) as i32;
        let pd = idx & 1;
        let kind = (idx >> 1) % 10;
        let order = (idx >> 1) / 10;
        if kind < 2 {
            return 0;
        }
        let scalar = kind & 1 != 0;
        let negmul = i32::from(kind >= 6);
        let negadd = i32::from(kind == 4 || kind == 5 || kind >= 8);
        let wide = !scalar && u64::from(x.vex) & VEX_L != 0;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dr, sr, v1) = (u32::from(d.reg), u32::from(s.reg), u32::from(x.vvvv));
        if x.nops != 2 || u32::from(d.kind) != OPK_XMM || xmm_is_pinned(dr) == 0 || xmm_is_pinned(v1) == 0 {
            return 0;
        }
        let mem = u32::from(s.kind) == OPK_MEM;
        if u32::from(s.kind) == OPK_XMM {
            if xmm_is_pinned(sr) == 0 {
                return 0;
            }
        } else if !mem {
            return 0;
        }
        if mem && wide {
            if !emit_vex_ld256(b, insn, s, VX0, VX3, exit_sites, n_exits) {
                return 0;
            }
        } else if mem {
            let size = if !scalar {
                16
            } else if pd != 0 {
                8
            } else {
                4
            };
            if emit_vex_ld128(b, insn, s, size, VX0, exit_sites, n_exits) == 0 {
                return 0;
            }
        }
        // (multiplier, multiplier, addend) of the three operands in the instruction's order
        let arrange = |o1: i32, o2: i32, o3: i32| {
            let a = if order == 0 { o1 } else { o2 };
            let m = if order == 1 { o1 } else { o3 };
            let c = match order {
                0 => o2,
                1 => o3,
                _ => o1,
            };
            (a, m, c)
        };
        let inexact = inexact_env() || G_FPB_FAST.load(Relaxed) != 0;
        if scalar {
            let s1 = l0_src2(b, dr, pd);
            let s2 = l0_src2(b, v1, pd);
            let s3 = if mem { VX0 } else { l0_src2(b, sr, pd) };
            let (sa, sm, sc) = arrange(s1, s2, s3);
            l0_flush_reg(b, dr);
            let mut t = if l0_enabled() != 0 { l0_alloc2(b, dr, pd) } else { VX1 };
            if t < 0 {
                t = VX1;
            }
            a64_fmadd_s(b, pd, negmul, negadd, t, sa, sm, sc);
            let size = if pd != 0 { 8 } else { 4 };
            if inexact {
                emit_xmm_st_lo(b, size, t, dr);
                emit_ymmh_clear(b, dr);
                return 1;
            }
            a64_fcmp(b, pd, t, t);
            let site = a64_label(b);
            a64_bcond(b, A64_VS as i32, 0);
            let dirty_before = G_L0_DIRTY.load(Relaxed);
            emit_xmm_st_lo(b, size, t, dr);
            emit_ymmh_clear(b, dr);
            // the slow arm sees the lanes as they were before the result was stored
            let dirty_after = G_L0_DIRTY.swap(dirty_before, Relaxed);
            emit_slow_arm(b, insn, site, exit_sites, n_exits);
            G_L0_DIRTY.store(dirty_after, Relaxed);
            return 1;
        }
        let o1 = xmm_vreg(dr);
        let (a, m, c) = arrange(o1, xmm_vreg(v1), if mem { VX0 } else { xmm_vreg(sr) });
        let (mut ch, mut r, mut t) = (VX3, VX1, VX2);
        if wide {
            if !mem {
                emit_ymmh_ld(b, VX3, sr);
            }
            emit_ymmh_ld(b, VX1, dr);
            emit_ymmh_ld(b, VX2, v1);
            let ah = if order == 0 { VX1 } else { VX2 };
            let mh = if order == 1 { VX1 } else { VX3 };
            ch = match order {
                0 => VX2,
                1 => VX3,
                _ => VX1,
            };
            if negadd != 0 {
                a64_v_fneg(b, pd, ch, ch);
            }
            if negmul != 0 {
                a64_v_fmls(b, pd, ch, ah, mh);
            } else {
                a64_v_fmla(b, pd, ch, ah, mh);
            }
            r = if ch == VX1 { VX2 } else { VX1 };
            t = if ch == VX3 { VX2 } else { VX3 };
        }
        if negadd != 0 {
            a64_v_fneg(b, pd, r, c);
        } else {
            a64_v_mov(b, r, c);
        }
        if negmul != 0 {
            a64_v_fmls(b, pd, r, a, m);
        } else {
            a64_v_fmla(b, pd, r, a, m);
        }
        if !wide && inexact {
            a64_v_mov(b, o1, r);
            emit_ymmh_clear(b, dr);
            return 1;
        }
        a64_v_fcmeq(b, pd, t, r, r);
        if wide {
            a64_v_fcmeq(b, pd, VX0, ch, ch);
            a64_v_and(b, t, t, VX0);
        }
        a64_v_uminv_4s(b, t, t);
        a64_fmov_x_from_v(b, 0, JT0, t);
        let site = a64_label(b);
        a64_cbz(b, 0, JT0, 0);
        a64_v_mov(b, o1, r);
        if wide {
            emit_ymmh_st(b, ch, dr);
        } else {
            emit_ymmh_clear(b, dr);
        }
        emit_slow_arm(b, insn, site, exit_sites, n_exits);
    }
    1
}

/// Port of C `vex_sse128_ok` (src/jit.c:15516): whether a VEX.128 instruction can be translated as its SSE form
/// with the upper half cleared.
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn vex_sse128_ok(insn: *const X86Insn, l: i32) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*insn };
    let ok = match u32::from(x.op) {
        OP_MOVSS | OP_MOVSDX | OP_ADDSS | OP_ADDSD | OP_SUBSS | OP_SUBSD | OP_MULSS | OP_MULSD | OP_DIVSS
        | OP_DIVSD | OP_MAXSS | OP_MAXSD | OP_MINSS | OP_MINSD | OP_SQRTSS | OP_SQRTSD | OP_ROUNDSS | OP_ROUNDSD
        | OP_UCOMISS | OP_UCOMISD | OP_COMISS | OP_COMISD | OP_CVTTSD2SI | OP_CVTTSS2SI | OP_CVTSI2SD | OP_CVTSI2SS
        | OP_CVTSD2SI | OP_CVTSS2SI | OP_CVTSD2SS | OP_CVTSS2SD | OP_RCPSS | OP_RSQRTSS => true,
        OP_CMPSS | OP_CMPSDX => x.nops >= 3 && u32::from(x.ops[2].kind) == OPK_IMM && x.ops[2].imm & 0x1f < 8,
        OP_MOVLPS | OP_MOVHPS | OP_ADDPS | OP_ADDPD | OP_SUBPS | OP_SUBPD | OP_MULPS | OP_MULPD | OP_DIVPS
        | OP_DIVPD | OP_MAXPS | OP_MAXPD | OP_MINPS | OP_MINPD | OP_SQRTPS | OP_SQRTPD | OP_CVTDQ2PS | OP_CVTPD2DQ
        | OP_CVTTPD2DQ | OP_RCPPS | OP_RSQRTPS | OP_HADDPS | OP_HADDPD | OP_HSUBPS | OP_HSUBPD | OP_ADDSUBPS
        | OP_ADDSUBPD | OP_EXTRACTPS | OP_DPPS | OP_DPPD | OP_CVTPS2PD | OP_MOVD | OP_MOVQX | OP_PSHUFD | OP_PSHUFB
        | OP_MOVDDUP | OP_PINSRB | OP_PINSRW | OP_PINSRD | OP_PINSRQ | OP_PEXTRB | OP_PEXTRW | OP_PEXTRD
        | OP_PEXTRQ | OP_PMOVSXBD | OP_PMOVSXBQ | OP_PMOVSXWQ | OP_PMOVZXBD | OP_PMOVZXBQ | OP_PMOVZXWQ
        | OP_ROUNDPS | OP_ROUNDPD | OP_PUNPCKLBW | OP_PUNPCKLWD | OP_PUNPCKLDQ | OP_PUNPCKLQDQ | OP_PUNPCKHBW
        | OP_PUNPCKHWD | OP_PUNPCKHDQ | OP_PUNPCKHQDQ | OP_UNPCKLPD | OP_UNPCKHPD | OP_UNPCKLPS | OP_UNPCKHPS
        | OP_MOVLHPS | OP_MOVHLPS => l == 0,
        _ => false,
    };
    i32::from(ok)
}

/// Port of C `emit_vex_sse128` (src/jit.c:15554): a VEX.128 instruction as its SSE form, the first source moved to
/// the destination first where it differs.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex_sse128(
    b: *mut A64Buf,
    insn: *const X86Insn,
    l: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        if vex_sse128_ok(insn, l) == 0 {
            return 0;
        }
        let x = &*insn;
        let d = &x.ops[0];
        let op = u32::from(x.op);
        let dr = u32::from(d.reg);
        let wx = u32::from(d.kind) == OPK_XMM && !matches!(op, OP_UCOMISS | OP_UCOMISD | OP_COMISS | OP_COMISD);
        if wx && xmm_is_pinned(dr) == 0 {
            return 0;
        }
        if u64::from(x.vex) & VEX_NDS != 0 {
            let v1 = u32::from(x.vvvv);
            if !wx || xmm_is_pinned(v1) == 0 {
                return 0;
            }
            if v1 != dr {
                let aliases = x
                    .ops
                    .iter()
                    .take(usize::from(x.nops))
                    .skip(1)
                    .any(|o| u32::from(o.kind) == OPK_XMM && u32::from(o.reg) == dr);
                if aliases {
                    return if op == OP_CMPSS || op == OP_CMPSDX {
                        emit_vex_cmps_alias(b, insn)
                    } else {
                        emit_vex_fp128_alias(b, insn)
                    };
                }
                if vex_lane_aware(insn) != 0 {
                    l0_inval(dr);
                }
                a64_v_mov(b, xmm_vreg(dr), xmm_vreg(v1));
                if vex_lane_aware(insn) != 0 {
                    l0_share(dr, v1);
                }
            }
        }
        if emit_sse(b, insn, exit_sites, n_exits) == 0 {
            return 0;
        }
        if wx {
            emit_ymmh_clear(b, dr);
        }
    }
    1
}

/// Port of C `emit_vex` (src/jit.c:15578): a VEX instruction, inline; 0 when it has no inline form.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
pub(super) unsafe fn emit_vex(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if vex_inline_enabled() == 0 || sse_enabled() == 0 || x.mode32 != 0 || u32::from(x.seg) != crate::cpu::SEG_NONE
        {
            return 0;
        }
        let op = u32::from(x.op);
        let insns = G_CUR_INSNS.load(Relaxed).cast_const();
        if !insns.is_null() {
            let end = insns.wrapping_add(G_CUR_INSNS_N.load(Relaxed).max(0) as usize);
            if insn >= insns && insn < end {
                if (op == OP_CMPSS || op == OP_CMPSDX)
                    && insn.wrapping_add(1) < end
                    && vex_cmps_blendv_pair(insn, insn.add(1)) != 0
                {
                    return emit_vex_cmps_fused(b, insn);
                }
                if (op == OP_BLENDVPD || op == OP_BLENDVPS)
                    && insn > insns
                    && vex_cmps_blendv_pair(insn.sub(1), insn) != 0
                {
                    return emit_vex_blendv_fused(b, insn, insn.sub(1), exit_sites, n_exits);
                }
            }
        }
        let l = i32::from(u64::from(x.vex) & VEX_L != 0);
        if (OP_VFMA_FIRST..=OP_VFMA_LAST).contains(&op) {
            return emit_vex_fma(b, insn, exit_sites, n_exits);
        }
        let mut esz = 0;
        let kind = sse_int_kind(op, &raw mut esz);
        if kind >= SIK_MADDWD {
            return 0;
        }
        if kind != 0 {
            return emit_vex_int(b, insn, kind, esz, l, exit_sites, n_exits);
        }
        let broadcast = |b: *mut A64Buf, size: i32| emit_vex_broadcast(b, insn, size, l, exit_sites, n_exits);
        let pmovx = |b: *mut A64Buf, sgn: i32, from: i32| emit_vex_pmovx(b, insn, sgn, from, l, exit_sites, n_exits);
        let sse128 = |b: *mut A64Buf| emit_vex_sse128(b, insn, l, exit_sites, n_exits);
        match op {
            OP_ADDPS | OP_ADDPD | OP_SUBPS | OP_SUBPD | OP_MULPS | OP_MULPD | OP_DIVPS | OP_DIVPD | OP_MAXPS
            | OP_MAXPD | OP_MINPS | OP_MINPD | OP_SQRTPS | OP_SQRTPD => {
                if l != 0 {
                    emit_vex_fp256(b, insn, exit_sites, n_exits)
                } else {
                    sse128(b)
                }
            }
            OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU => emit_vex_mov(b, insn, l, exit_sites, n_exits),
            OP_PMOVMSKB => emit_vex_pmovmskb(b, insn, l),
            OP_VPBROADCASTB => broadcast(b, 1),
            OP_VPBROADCASTW => broadcast(b, 2),
            OP_VPBROADCASTD | OP_VBROADCASTSS => broadcast(b, 4),
            OP_VPBROADCASTQ | OP_VBROADCASTSD => broadcast(b, 8),
            OP_VBROADCASTI128 | OP_VBROADCASTF128 => broadcast(b, 16),
            OP_VINSERTF128 | OP_VINSERTI128 | OP_VEXTRACTF128 | OP_VEXTRACTI128 | OP_VPERM2F128 | OP_VPERM2I128 => {
                emit_vex_lane128(b, insn, exit_sites, n_exits)
            }
            OP_VPERMQ | OP_VPERMPD | OP_VPERMD | OP_VPERMPS | OP_VPERMILPS | OP_VPERMILPD | OP_VPBLENDD => {
                emit_vex_perm(b, insn, l, exit_sites, n_exits)
            }
            OP_CVTPS2PD => {
                if l != 0 {
                    emit_vex_perm(b, insn, l, exit_sites, n_exits)
                } else {
                    sse128(b)
                }
            }
            OP_CVTDQ2PS => {
                if l != 0 {
                    emit_vex_cvtdq2ps256(b, insn, exit_sites, n_exits)
                } else {
                    sse128(b)
                }
            }
            OP_VZEROUPPER => {
                emit_vzeroupper(b);
                1
            }
            OP_PMOVSXBW => pmovx(b, 1, 1),
            OP_PMOVSXWD => pmovx(b, 1, 2),
            OP_PMOVSXDQ => pmovx(b, 1, 4),
            OP_PMOVZXBW => pmovx(b, 0, 1),
            OP_PMOVZXWD => pmovx(b, 0, 2),
            OP_PMOVZXDQ => pmovx(b, 0, 4),
            OP_PSLLW | OP_PSLLD | OP_PSLLQ | OP_PSRLW | OP_PSRLD | OP_PSRLQ | OP_PSRAW | OP_PSRAD => {
                let Some((kind, esz)) = simd_shift_shape(op) else {
                    return 0;
                };
                emit_vex_shift_imm(b, insn, kind, esz, l)
            }
            OP_SHUFPS | OP_SHUFPD => emit_vex_shufp(b, insn, l, exit_sites, n_exits),
            OP_BLENDVPD | OP_BLENDVPS | OP_PBLENDVB => emit_vex_blendv(b, insn, l, exit_sites, n_exits),
            OP_RORX | OP_SHLX | OP_SHRX | OP_SARX | OP_ANDN | OP_BLSR | OP_BLSMSK | OP_BLSI | OP_BZHI | OP_MULX => {
                emit_bmi(b, insn, G_CUR_NEED.load(Relaxed))
            }
            OP_INSERTPS => {
                if l != 0 {
                    0
                } else {
                    emit_vex_insertps(b, insn, exit_sites, n_exits)
                }
            }
            OP_PTEST => emit_sse_ptest(b, insn, exit_sites, n_exits),
            OP_MOVMSKPS | OP_MOVMSKPD => emit_sse_movmskp(b, insn),
            OP_MOVDDUP => {
                if l != 0 {
                    emit_vex_movddup256(b, insn, exit_sites, n_exits)
                } else {
                    sse128(b)
                }
            }
            _ => sse128(b),
        }
    }
}

/// Port of C `rmw_src_to` (src/jit.c:15675): a read-modify-write's source operand in a register: `*out` is `into`
/// or the pinned host register itself.
///
/// # Safety
///
/// `b` a valid emission buffer, `s` an operand, `out` writable; under the JIT lock.
pub(super) unsafe fn rmw_src_to(b: *mut A64Buf, s: *const X86Operand, size: i32, into: i32, out: *mut i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let op = &*s;
        if u32::from(op.kind) == crate::decode::OPK_IMM {
            let mut v = crate::flags::sext(op.imm as u64, i32::from(op.size)) as u64;
            if size < 8 {
                v &= (1u64 << (size * 8)) - 1;
            }
            a64_mov_imm64(b, into, v);
            *out = into;
            return 1;
        }
        if u32::from(op.kind) != crate::decode::OPK_REG {
            return 0;
        }
        let Some(r) = pinned_reg(op) else { return 0 };
        if size == 1 {
            a64_uxtb(b, into, r);
            *out = into;
        } else if size == 2 {
            a64_uxth(b, into, r);
            *out = into;
        } else {
            *out = r;
        }
    }
    1
}

/// Port of C `rmw_write_reg` (src/jit.c:15691).
///
/// # Safety
///
/// `b` a valid emission buffer, `d` a pinned register operand; under the JIT lock.
pub(super) unsafe fn rmw_write_reg(b: *mut A64Buf, d: *const X86Operand, size: i32, val: i32) {
    // SAFETY: per the contract.
    unsafe {
        let rd = pin_hreg(pin_slot(u32::from((*d).reg)));
        if size == 8 {
            a64_mov_reg(b, 1, rd, val);
        } else if size == 4 {
            a64_mov_reg(b, 0, rd, val);
        } else {
            a64_bfi(b, 1, rd, val, 0, size * 8);
        }
    }
}

/// Port of C `emit_rmw_mem` (src/jit.c:15698): read-modify-write on memory, atomic when x86 makes it so.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites`/`n_exits` the block's; under
/// the JIT lock.
pub(super) unsafe fn emit_rmw_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::{RAX, RSP, SEG_FS, SEG_GS, SEG_NONE};
    use crate::decode::*;
    use crate::flags::{CC_ADD, CC_DEC, CC_INC, CC_LOGIC, CC_SUB, cc_pack};
    let dis = cached!(bool, getenv(c"OCERZ_NO_INLINE_RMW").is_some());
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if dis || G_DEFER.load(Relaxed) == 0 || (x.addrsize != 8 && !(x.addrsize == 4 && x.mode32 != 0)) {
            return 0;
        }
        let seg = u32::from(x.seg);
        if seg != SEG_NONE && seg != SEG_GS && seg != SEG_FS {
            return 0;
        }
        let op = u32::from(x.op);
        let is_reg = |o: &X86Operand| u32::from(o.kind) == OPK_REG;
        let plain_reg = |o: &X86Operand| is_reg(o) && o.high8 == 0 && pin_slot(u32::from(o.reg)) >= 0;
        let m: &X86Operand;
        let mut s: Option<&X86Operand> = None;
        let mut r: Option<&X86Operand> = None;
        if op == OP_XCHG {
            if x.nops != 2 {
                return 0;
            }
            let reg;
            if u32::from(x.ops[0].kind) == OPK_MEM {
                (m, reg) = (&x.ops[0], &x.ops[1]);
            } else if u32::from(x.ops[1].kind) == OPK_MEM {
                (m, reg) = (&x.ops[1], &x.ops[0]);
            } else {
                return 0;
            }
            if !plain_reg(reg) || reg.size != m.size {
                return 0;
            }
            (s, r) = (Some(reg), Some(reg));
        } else {
            if x.nops < 1 || u32::from(x.ops[0].kind) != OPK_MEM {
                return 0;
            }
            m = &x.ops[0];
            if x.nops == 2 {
                let src = &x.ops[1];
                if src.size != m.size {
                    return 0;
                }
                s = Some(src);
                if op == OP_XADD {
                    if !plain_reg(src) {
                        return 0;
                    }
                    r = Some(src);
                }
            } else if !matches!(op, OP_INC | OP_DEC | OP_NEG | OP_NOT) {
                return 0;
            }
        }
        let size = i32::from(m.size);
        if !matches!(size, 1 | 2 | 4 | 8) {
            return 0;
        }
        if rsp_is_ptr() != 0
            && (u32::from(m.index) == RSP
                || r.is_some_and(|r| u32::from(r.reg) == RSP)
                || s.is_some_and(|s| is_reg(s) && u32::from(s.reg) == RSP))
        {
            return 0;
        }
        let cmpxchg = op == OP_CMPXCHG;
        if cmpxchg
            && (pin_slot(RAX) < 0 || !s.is_some_and(|s| is_reg(s) && s.high8 == 0 && val_slot(u32::from(s.reg)) >= 0))
        {
            return 0;
        }
        // adc and sbb into memory with their flags dead: the carry in, then the load, the sum and the store.  i386
        // code adds 64-bit values to memory as add then adc (DarkPlaces' texture averaging, 11% of its benchmark
        // demo), and every adc went to the slow path one instruction at a time.  With their flags live, or locked,
        // they still do.
        let carry_op = op == OP_ADC || op == OP_SBB;
        if carry_op {
            let src_ok = s.is_some_and(|s| (is_reg(s) && s.high8 == 0) || u32::from(s.kind) == OPK_IMM);
            if need != 0 || x.lock != 0 || !src_ok || env_set!(c"OCERZ_NO_ADC_MEM") {
                return 0;
            }
        }
        if mem_native_store_ok() == 0 {
            return 0;
        }
        let atomic = matches!(op, OP_XCHG | OP_XADD | OP_CMPXCHG) || x.lock != 0;
        let is_cmp = op == OP_CMP || op == OP_TEST;
        let plain_mem = G_PLAIN_MEM.load(Relaxed) != 0;
        if !plain_mem && atomic && op == OP_NEG {
            return 0;
        }
        let sf = i32::from(size == 8);
        let ordered = !plain_mem;

        let incdec_cf = (op == OP_INC || op == OP_DEC) && need != 0 && incdec_cf_live() != 0;
        if incdec_cf || carry_op {
            // CF in, first: the predicate may call out
            emit_cc_predicate(b, CC_B);
            a64_cset(b, JT1, A64_NE as i32);
            a64_str(b, 8, JT1, 20, JIT_SCRATCH_OFF);
        }
        let mut ra = 0;
        let mut disp = 0u32;
        let plainacc = mem_plain_access_ok(m);
        if seg != SEG_NONE || emit_mem_ea_plain(b, insn, m, size, &raw mut ra, &raw mut disp) == 0 {
            if emit_mem_ea(b, insn, m, JTA) == 0 {
                return 0;
            }
            emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
            emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
            ra = JTA;
            disp = 0;
        } else if (plainacc == 0 || (ordered && atomic)) && disp != 0 {
            let sd = disp as i32;
            if sd > 0 && sd <= 4095 {
                a64_add_imm(b, 1, JTA, ra, sd as u32);
            } else if sd < 0 && sd >= -4095 {
                a64_sub_imm(b, 1, JTA, ra, sd.unsigned_abs());
            } else {
                a64_mov_imm64(b, JTU, i64::from(sd) as u64);
                a64_add_reg(b, 1, JTA, ra, JTU, 0);
            }
            ra = JTA;
            disp = 0;
        }
        // the source register; -1 where the op has none
        let mut rs = -1;
        if let Some(src) = s {
            if cmpxchg {
                rs = pin_hreg(pin_slot(u32::from(src.reg)));
                if size == 1 {
                    a64_uxtb(b, JT1, rs);
                    rs = JT1;
                } else if size == 2 {
                    a64_uxth(b, JT1, rs);
                    rs = JT1;
                }
            } else if rmw_src_to(b, src, size, JT1, &raw mut rs) == 0 {
                return 0;
            }
        }
        let hax = if pin_slot(RAX) >= 0 {
            pin_hreg(pin_slot(RAX))
        } else {
            -1
        };
        let zext = |b: *mut A64Buf, rd: i32, rn: i32| {
            if size == 1 {
                a64_uxtb(b, rd, rn);
            } else if size == 2 {
                a64_uxth(b, rd, rn);
            }
        };

        let mut align_bne = core::ptr::null_mut();
        if ordered && atomic {
            if size > 1 {
                a64_try_ands_imm(b, 1, A64_ZR as i32, ra, (size - 1) as u64);
                align_bne = a64_label(b);
                a64_bcond(b, A64_NE as i32, 0);
            }
            match op {
                OP_ADD | OP_XADD => a64_ldop_al(b, size, 0, rs, JT0, ra),
                OP_SUB => {
                    a64_neg_reg(b, sf, JT2, rs);
                    zext(b, JT2, JT2);
                    a64_ldop_al(b, size, 0, JT2, JT0, ra);
                }
                OP_OR => a64_ldop_al(b, size, 3, rs, JT0, ra),
                OP_XOR => a64_ldop_al(b, size, 2, rs, JT0, ra),
                OP_AND => {
                    a64_mvn_reg(b, sf, JT2, rs);
                    a64_ldop_al(b, size, 1, JT2, JT0, ra);
                }
                OP_INC => {
                    a64_mov_imm64(b, JT2, 1);
                    a64_ldop_al(b, size, 0, JT2, JT0, ra);
                }
                OP_DEC => {
                    a64_mov_imm64(b, JT2, u64::MAX >> (64 - size * 8));
                    a64_ldop_al(b, size, 0, JT2, JT0, ra);
                }
                OP_NOT => {
                    a64_mov_imm64(b, JT2, u64::MAX);
                    a64_ldop_al(b, size, 2, JT2, JT0, ra);
                }
                OP_XCHG => a64_swpal(b, size, rs, JT0, ra),
                OP_CMPXCHG => {
                    if size == 8 {
                        a64_mov_reg(b, 1, JT0, hax);
                    } else if size == 4 {
                        a64_mov_reg(b, 0, JT0, hax);
                    } else if size == 2 {
                        a64_uxth(b, JT0, hax);
                    } else {
                        a64_uxtb(b, JT0, hax);
                    }
                    a64_casal(b, size, JT0, rs, ra);
                }
                _ => return 0,
            }
        } else {
            emit_gpr_ld_at(b, size, JT0, ra, disp as i32, plainacc);
        }

        match op {
            OP_ADD | OP_XADD => a64_add_reg(b, sf, JT2, JT0, rs, 0),
            OP_SUB => a64_sub_reg(b, sf, JT2, JT0, rs, 0),
            OP_ADC | OP_SBB => {
                a64_ldr(b, 8, JTU, 20, JIT_SCRATCH_OFF);
                if op == OP_ADC {
                    a64_add_reg(b, sf, JT2, JT0, rs, 0);
                    a64_add_reg(b, sf, JT2, JT2, JTU, 0);
                } else {
                    a64_sub_reg(b, sf, JT2, JT0, rs, 0);
                    a64_sub_reg(b, sf, JT2, JT2, JTU, 0);
                }
            }
            OP_AND => a64_and_reg(b, sf, JT2, JT0, rs, 0),
            OP_TEST => {
                if need != 0 {
                    a64_and_reg(b, sf, JT2, JT0, rs, 0);
                }
            }
            OP_OR => a64_orr_reg(b, sf, JT2, JT0, rs, 0),
            OP_XOR => a64_eor_reg(b, sf, JT2, JT0, rs, 0),
            OP_INC => a64_add_imm(b, sf, JT2, JT0, 1),
            OP_DEC => a64_sub_imm(b, sf, JT2, JT0, 1),
            OP_NEG => a64_neg_reg(b, sf, JT2, JT0),
            OP_NOT => a64_mvn_reg(b, sf, JT2, JT0),
            OP_XCHG => a64_mov_reg(b, 1, JT2, rs),
            OP_CMPXCHG => {
                let mut acc = JTU;
                if size == 8 {
                    acc = hax;
                } else if size == 4 {
                    a64_mov_reg(b, 0, JTU, hax);
                } else if size == 2 {
                    a64_uxth(b, JTU, hax);
                } else {
                    a64_uxtb(b, JTU, hax);
                }
                a64_subs_reg(b, sf, A64_ZR as i32, JT0, acc, 0);
                a64_csel(b, 1, JT2, rs, JT0, A64_EQ as i32);
                if need != 0 {
                    emit_defer_flags(b, cc_pack(CC_SUB, size, 0), JT0, acc);
                }
                if size == 8 {
                    a64_csel(b, 1, hax, hax, JT0, A64_EQ as i32);
                } else if size == 4 {
                    a64_csel(b, 1, hax, acc, JT0, A64_EQ as i32);
                } else {
                    a64_csel(b, 1, JT1, acc, JT0, A64_EQ as i32);
                    a64_bfi(b, 1, hax, JT1, 0, size * 8);
                }
            }
            OP_CMP => {}
            _ => return 0,
        }
        if op != OP_CMP && (op != OP_TEST || need != 0) {
            if size < 4 {
                zext(b, JT2, JT2);
            } else if size == 4 && matches!(op, OP_NEG | OP_NOT | OP_SUB | OP_ADD | OP_XADD | OP_INC | OP_DEC) {
                a64_mov_reg(b, 0, JT2, JT2);
            }
        }

        if !is_cmp && !(ordered && atomic) {
            emit_gpr_st_at(b, size, JT2, ra, disp as i32, plainacc);
        }
        if need != 0 && !cmpxchg {
            match op {
                OP_ADD | OP_XADD | OP_SUB | OP_CMP => {
                    let cc = cc_pack(if op == OP_ADD || op == OP_XADD { CC_ADD } else { CC_SUB }, size, 0);
                    if rs == JT1 {
                        emit_defer_flags(b, cc, JT0, JT1);
                    } else if size == 8 {
                        emit_defer_flags(b, cc, JT0, rs);
                    } else {
                        a64_mov_reg(b, 0, JT1, rs);
                        emit_defer_flags(b, cc, JT0, JT1);
                    }
                }
                OP_AND | OP_OR | OP_XOR | OP_TEST => emit_defer_flags(b, cc_pack(CC_LOGIC, size, 0), JT2, JT2),
                OP_INC | OP_DEC => {
                    if incdec_cf {
                        a64_ldr(b, 8, JT1, 20, JIT_SCRATCH_OFF);
                    } else {
                        a64_mov_imm64(b, JT1, 0);
                    }
                    let kind = if op == OP_INC { CC_INC } else { CC_DEC };
                    emit_defer_flags(b, cc_pack(kind, size, 0), JT1, JT2);
                }
                OP_NEG => {
                    a64_mov_imm64(b, JT1, 0);
                    emit_defer_flags(b, cc_pack(CC_SUB, size, 0), JT1, JT0);
                }
                _ => {}
            }
        }
        if op == OP_XCHG || op == OP_XADD {
            if let Some(r) = r {
                rmw_write_reg(b, r, size, JT0);
            }
        }
        if G_NZCV_WANT.load(Relaxed) != 0 && is_cmp && size >= 4 {
            if op == OP_CMP {
                a64_subs_reg(b, sf, A64_ZR as i32, JT0, rs, 0);
            } else {
                a64_ands_reg(b, sf, A64_ZR as i32, JT0, rs, 0);
            }
            G_NZCV_KIND.store(if op == OP_CMP { CC_SUB } else { CC_LOGIC }, Relaxed);
            G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
        }
        if !align_bne.is_null() {
            emit_align_arm(b, insn, align_bne, exit_sites, n_exits);
        }
    }
    1
}

/// Port of C `emit_xchg_reg32` (src/jit.c:15887): xchg between registers.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_xchg_reg32(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let ins = &*insn;
        let (x, y) = (&ins.ops[0], &ins.ops[1]);
        let size = i32::from(x.size);
        let (xr, yr) = (u32::from(x.reg), u32::from(y.reg));
        if ins.nops != 2
            || u32::from(y.kind) != crate::decode::OPK_REG
            || i32::from(y.size) != size
            || val_slot(xr) < 0
            || val_slot(yr) < 0
        {
            return 0;
        }
        let (rx, ry) = (pin_hreg(pin_slot(xr)), pin_hreg(pin_slot(yr)));
        if size == 4 {
            if rx == ry {
                a64_mov_reg(b, 0, rx, rx);
                return 1;
            }
            a64_mov_reg(b, 0, JT0, rx);
            a64_mov_reg(b, 0, rx, ry);
            a64_mov_reg(b, 0, ry, JT0);
            return 1;
        }
        if size != 1 && size != 2 {
            return 0;
        }
        let lx = if x.high8 != 0 { 8 } else { 0 };
        let ly = if y.high8 != 0 { 8 } else { 0 };
        let w = size * 8;
        a64_ubfx(b, 1, JT0, rx, lx, w);
        a64_ubfx(b, 1, JT1, ry, ly, w);
        a64_bfi(b, 1, rx, JT1, lx, w);
        a64_bfi(b, 1, ry, JT0, ly, w);
    }
    1
}

/// Port of C `emit_cmpxchg8b` (src/jit.c:15914).
///
/// # Safety
///
/// As [`emit_rmw_mem`].
pub(super) unsafe fn emit_cmpxchg8b(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let m = &x.ops[0];
        if x.mode32 == 0
            || x.opsize != 8
            || x.nops != 1
            || u32::from(m.kind) != crate::decode::OPK_MEM
            || x.addrsize != 4
        {
            return 0;
        }
        if G_DEFER.load(Relaxed) == 0 || mem_native_store_ok() == 0 {
            return 0;
        }
        let Some([hax, hdx, hbx, hcx]) = abcd_regs() else {
            return 0;
        };
        emit_materialize(b);
        if emit_mem_ea(b, insn, m, JTA) == 0 {
            return 0;
        }
        emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
        emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
        a64_mov_reg(b, 0, JT2, hax);
        a64_bfi(b, 1, JT2, hdx, 32, 32);
        a64_mov_reg(b, 0, JT1, hbx);
        a64_bfi(b, 1, JT1, hcx, 32, 32);
        let mut align_bne = core::ptr::null_mut();
        if G_PLAIN_MEM.load(Relaxed) == 0 {
            a64_try_ands_imm(b, 1, A64_ZR as i32, JTA, 7);
            align_bne = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
            a64_mov_reg(b, 1, JT0, JT2);
            a64_casal(b, 8, JT0, JT1, JTA);
        } else {
            let plainacc = mem_plain_access_ok(m);
            emit_gpr_ld_at(b, 8, JT0, JTA, 0, plainacc);
            a64_subs_reg(b, 1, A64_ZR as i32, JT0, JT2, 0);
            a64_csel(b, 1, JT1, JT1, JT0, A64_EQ as i32);
            emit_gpr_st_at(b, 8, JT1, JTA, 0, plainacc);
        }
        a64_subs_reg(b, 1, A64_ZR as i32, JT0, JT2, 0);
        a64_mov_reg(b, 0, JTT, JT0);
        a64_csel(b, 1, hax, hax, JTT, A64_EQ as i32);
        a64_lsr_imm(b, 1, JTT, JT0, 32);
        a64_csel(b, 1, hdx, hdx, JTT, A64_EQ as i32);
        emit_store_zf_eq(b);
        if !align_bne.is_null() {
            emit_align_arm(b, insn, align_bne, exit_sites, n_exits);
        }
    }
    1
}

/// Port of C `emit_cmpxchg16b` (src/jit.c:15981).
///
/// RDX:RAX against the 16 bytes at m, RCX:RBX stored on a match, ZF saying which, RDX:RAX taking the old value on a
/// mismatch.  Ordered, a caspal of x10:x11 against x14:x15 (CASP wants even-numbered pairs, and x15 is JTA, so the
/// address moves to JT0 first); plain, a load pair, the compare and a store pair of whichever value stays, which x86
/// writes back on a mismatch too.  An operand not 16-byte aligned leaves for the slow path in both, as the
/// interpreter's own 128-bit compare-exchange is what it gets.  It used to be interpreted always: 15 ns against
/// Rosetta's 3, and allocators' lock-free lists take one per operation.  ZF is all it writes, so with no flag read
/// after it nothing is written, and with ZF the only one (a retry loop's jne) it is deferred as a logic result that
/// is zero on a match; otherwise the flags are materialized and ZF stored into them.  What is read after comes from
/// `G_CUR_LIVE_AFTER`: flags_defuse has no entry for cmpxchg8b/16b, so their need is always 0.
///
/// # Safety
///
/// As [`emit_rmw_mem`].
pub(super) unsafe fn emit_cmpxchg16b(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::{RSP, SEG_FS, SEG_GS, SEG_NONE, ZF};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let m = &x.ops[0];
        if x.mode32 != 0
            || x.opsize != 16
            || x.nops != 1
            || u32::from(m.kind) != crate::decode::OPK_MEM
            || x.addrsize != 8
        {
            return 0;
        }
        let seg = u32::from(x.seg);
        if seg != SEG_NONE && seg != SEG_GS && seg != SEG_FS {
            return 0;
        }
        if G_DEFER.load(Relaxed) == 0 || mem_native_store_ok() == 0 || env_set!(c"OCERZ_NO_CMPXCHG16B") {
            return 0;
        }
        let Some([hax, hdx, hbx, hcx]) = abcd_regs() else {
            return 0;
        };
        if rsp_is_ptr() != 0 && u32::from(m.index) == RSP {
            return 0;
        }
        let zf = ZF as u64;
        let live = G_CUR_LIVE_AFTER.load(Relaxed);
        let zf_lazy = !env_set!(c"OCERZ_NO_CAS16_LAZY_ZF") && live & (JIT_ARITH_FLAGS & !zf) == 0;
        if !zf_lazy {
            emit_materialize(b);
        }
        if emit_mem_ea(b, insn, m, JTA) == 0 {
            return 0;
        }
        emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
        emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
        a64_try_ands_imm(b, 1, A64_ZR as i32, JTA, 15);
        let align_bne = a64_label(b);
        a64_bcond(b, A64_NE as i32, 0);
        if G_PLAIN_MEM.load(Relaxed) == 0 {
            a64_mov_reg(b, 1, JT0, JTA);
            a64_mov_reg(b, 1, JT1, hax);
            a64_mov_reg(b, 1, JT2, hdx);
            a64_mov_reg(b, 1, JTU, hbx);
            a64_mov_reg(b, 1, JTA, hcx);
            a64_caspal(b, JT1, JTU, JT0);
            a64_subs_reg(b, 1, A64_ZR as i32, JT1, hax, 0);
            a64_ccmp_reg(b, 1, JT2, hdx, 0, A64_EQ as i32);
        } else {
            a64_ldp_off(b, JT1, JT2, JTA, 0);
            a64_subs_reg(b, 1, A64_ZR as i32, JT1, hax, 0);
            a64_ccmp_reg(b, 1, JT2, hdx, 0, A64_EQ as i32);
            a64_csel(b, 1, JT0, hbx, JT1, A64_EQ as i32);
            a64_csel(b, 1, JTU, hcx, JT2, A64_EQ as i32);
            a64_stp_off(b, JT0, JTU, JTA, 0);
        }
        a64_csel(b, 1, hax, hax, JT1, A64_EQ as i32);
        a64_csel(b, 1, hdx, hdx, JT2, A64_EQ as i32);
        if zf_lazy && live & zf != 0 {
            a64_cset(b, JTT, A64_NE as i32);
            emit_defer_flags(b, crate::flags::cc_pack(crate::flags::CC_LOGIC, 8, 0), JTT, JTT);
        } else if !zf_lazy {
            emit_store_zf_eq(b);
        }
        emit_align_arm(b, insn, align_bne, exit_sites, n_exits);
    }
    1
}

/// C `XS_XOK` (src/jit.c:16065).
pub(super) const XS_XOK: i32 = 48;

/// C `XS_PC` (src/jit.c:16066).
pub(super) const XS_PC: u64 = 0x300u64;

/// C `XS_PE` (src/jit.c:16067).
pub(super) const XS_PE: u64 = 1u64 << 21u64;

/// C `XS_C1` (src/jit.c:16068).
pub(super) const XS_C1: u64 = 1u64 << 25u64;

/// C `XS_C3` (src/jit.c:16069).
pub(super) const XS_C3: u64 = 1u64 << 30u64;

/// C `X87S` (src/jit.c).
pub(super) const X87S: i32 = 10;

/// C `X87P` (src/jit.c).
pub(super) const X87P: i32 = 11;

/// C `X87Q` (src/jit.c).
pub(super) const X87Q: i32 = 12;

/// C `X87R_OK` (src/jit.c).
pub(super) const X87R_OK: i32 = 1;

/// C `X87R_FCW` (src/jit.c).
pub(super) const X87R_FCW: i32 = 2;

/// C `X87R_MXCSR` (src/jit.c).
pub(super) const X87R_MXCSR: i32 = 4;

/// C `X87R_END` (src/jit.c).
pub(super) const X87R_END: i32 = 8;

/// C `X87R_RC` (src/jit.c).
pub(super) const X87R_RC: i32 = 16;

/// C `XF_PE` (src/jit.c).
pub(super) const XF_PE: i32 = 0;

/// C `XF_PC24` (src/jit.c).
pub(super) const XF_PC24: i32 = 1;

/// C `XF_ZERO` (src/jit.c).
pub(super) const XF_ZERO: i32 = 2;

/// C `XF_ST32` (src/jit.c).
pub(super) const XF_ST32: i32 = 3;

/// C `XF_SETPE` (src/jit.c).
pub(super) const XF_SETPE: i32 = 4;

/// C `XF_TOP0` (src/jit.c).
pub(super) const XF_TOP0: i32 = 5;

/// C `XK_ADD` (src/jit.c).
pub(super) const XK_ADD: i32 = 0;

/// C `XK_SUB` (src/jit.c).
pub(super) const XK_SUB: i32 = 1;

/// C `XK_MUL` (src/jit.c).
pub(super) const XK_MUL: i32 = 2;

/// C `XK_DIV` (src/jit.c).
pub(super) const XK_DIV: i32 = 3;

/// C `XK_SQRT` (src/jit.c).
pub(super) const XK_SQRT: i32 = 4;

/// C `X87_RUN_MAX` (src/jit.c:16075).
pub(super) const X87_RUN_MAX: i32 = 64;

/// C `X87_SITE_MAX` (src/jit.c:16076).
pub(super) const X87_SITE_MAX: i32 = 2048;

/// C `X87_FRAG_MAX` (src/jit.c:16077).
pub(super) const X87_FRAG_MAX: i32 = 512;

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
    G_X87_LIVE.store(0, Relaxed);
    G_X87_DELTA.store(0, Relaxed);
    G_N_X87_RUN.store(0, Relaxed);
    G_X87_CUR.store(-1, Relaxed);
    G_N_X87_SITE.store(0, Relaxed);
    G_N_X87_FRAG.store(0, Relaxed);
    G_X87_FRAG_OPEN.store(0, Relaxed);
    G_X87_NZCV.store(-1, Relaxed);
}

/// Port of C `x87_mem_ok` (src/jit.c:16132): a memory operand of one of the sizes `s1`, `s2` or `s3` (0: none).
///
/// # Safety
///
/// `in_` and `o` valid.
pub(super) unsafe fn x87_mem_ok(in_: *const X86Insn, o: *const X86Operand, s1: i32, s2: i32, s3: i32) -> i32 {
    // SAFETY: per the contract.
    let (x, o) = unsafe { (&*in_, &*o) };
    if u32::from(o.kind) != crate::decode::OPK_MEM || u32::from(x.seg) != crate::cpu::SEG_NONE {
        return 0;
    }
    if x.addrsize != if x.mode32 != 0 { 4 } else { 8 } {
        return 0;
    }
    let size = i32::from(o.size);
    i32::from(size == s1 || size == s2 || size == s3)
}

/// Port of C `x87_run_flags` (src/jit.c:16140): what a translated instruction needs from its run: 0 when it is not
/// translated.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn x87_run_flags(in_: *const X86Insn) -> i32 {
    use crate::decode::*;
    let off = cached!(bool, getenv(c"OCERZ_NO_JIT_X87").is_some());
    // SAFETY: per the contract.
    unsafe {
        let x = &*in_;
        if off || x.vex != 0 {
            return 0;
        }
        let o = &x.ops[0];
        let st1 = x.nops == 1 && u32::from(o.kind) == OPK_ST;
        let st2 = x.nops == 2 && u32::from(o.kind) == OPK_ST && u32::from(x.ops[1].kind) == OPK_ST;
        let m1 = x.nops == 1;
        let arith = X87R_OK | X87R_FCW | X87R_MXCSR;
        let mem = |s1: i32, s2: i32, s3: i32| m1 && x87_mem_ok(in_, o, s1, s2, s3) != 0;
        let when = |ok: bool, flags: i32| if ok { flags } else { 0 };
        match u32::from(x.op) {
            OP_FLD => when(st1 || mem(4, 8, 0), X87R_OK),
            OP_FST | OP_FSTP => {
                if st1 || mem(8, 0, 0) {
                    X87R_OK
                } else {
                    when(mem(4, 0, 0), arith)
                }
            }
            OP_FILD => {
                if mem(2, 4, 0) {
                    X87R_OK
                } else {
                    when(mem(8, 0, 0), X87R_OK | X87R_MXCSR)
                }
            }
            // fist(p) reads RC as it converts, so a run of them needs no round-to-nearest guard
            OP_FIST | OP_FISTP => when(
                mem(2, 4, 8),
                X87R_OK
                    | if env_set!(c"OCERZ_NO_FIST_RC") {
                        X87R_FCW
                    } else {
                        X87R_RC
                    },
            ),
            OP_FISTTP => when(mem(2, 4, 8), X87R_OK),
            OP_FLDZ | OP_FLD1 | OP_FLDPI | OP_FLDL2E | OP_FLDL2T | OP_FLDLG2 | OP_FLDLN2 | OP_FCHS | OP_FABS
            | OP_FNCLEX | OP_FWAIT | OP_FINCSTP | OP_FDECSTP | OP_FCOMPP | OP_FUCOMPP | OP_FTST => {
                when(x.nops == 0, X87R_OK)
            }
            OP_FADD | OP_FSUB | OP_FSUBR | OP_FMUL | OP_FDIV | OP_FDIVR => when(st2 || mem(4, 8, 0), arith),
            OP_FADDP | OP_FSUBP | OP_FSUBRP | OP_FMULP | OP_FDIVP | OP_FDIVRP => when(st2, arith),
            OP_FIADD | OP_FISUB | OP_FISUBR | OP_FIMUL | OP_FIDIV | OP_FIDIVR => when(mem(2, 4, 0), arith),
            OP_FSQRT => when(x.nops == 0, arith),
            OP_FRNDINT => when(x.nops == 0, X87R_OK | X87R_FCW),
            OP_FXCH | OP_FFREE | OP_FFREEP | OP_FUCOM | OP_FUCOMP => when(st1, X87R_OK),
            OP_FCOM | OP_FCOMP => when(st1 || mem(4, 8, 0), X87R_OK),
            OP_FICOM | OP_FICOMP => when(mem(2, 4, 0), X87R_OK),
            OP_FCOMI | OP_FCOMIP | OP_FUCOMI | OP_FUCOMIP | OP_FCMOVCC => when(st2 && o.reg == 0, X87R_OK),
            OP_FNSTSW => {
                if m1 && u32::from(o.kind) == OPK_REG {
                    when(
                        u32::from(o.reg) == crate::cpu::RAX && o.size == 2 && o.high8 == 0,
                        X87R_OK,
                    )
                } else {
                    when(mem(2, 0, 0), X87R_OK)
                }
            }
            OP_FNSTCW => when(mem(2, 0, 0), X87R_OK),
            OP_FLDCW => when(mem(2, 0, 0), X87R_OK | X87R_END),
            OP_FNINIT => when(x.nops == 0, X87R_OK | X87R_END),
            _ => 0,
        }
    }
}

/// Port of C `x87_inline_ok` (src/jit.c:16207).
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn x87_inline_ok(insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe { i32::from(x87_run_flags(insn) != 0) }
}

/// Port of C `x87_slow_at` (src/jit.c:16213): a branch to the interpreter for the rest of the run, from instruction
/// idx on.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock, with room in the site table.
pub(super) unsafe fn x87_slow_at(b: *mut A64Buf, cond: i32, run: i32, idx: i32) {
    let n = G_N_X87_SITE.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        (&mut *G_X87_SITE.get())[n as usize] = Gx87SiteT {
            site: a64_label(b),
            run: run as i16,
            idx: idx as i16,
        };
        a64_bcond(b, cond, 0);
    }
    G_N_X87_SITE.store(n + 1, Relaxed);
}

/// Port of C `x87_slow_if` (src/jit.c:16221).
///
/// # Safety
///
/// As [`x87_slow_at`].
pub(super) unsafe fn x87_slow_if(b: *mut A64Buf, cond: i32) {
    // SAFETY: per the contract.
    unsafe { x87_slow_at(b, cond, G_X87_CUR.load(Relaxed), G_CUR_INSN_IDX.load(Relaxed)) }
}

/// Port of C `x87_frag_if` (src/jit.c:16226): a branch to an out-of-line tail that comes back at the next
/// [`x87_frag_land`].
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock, with room in the fragment table.
pub(super) unsafe fn x87_frag_if(b: *mut A64Buf, cond: i32, kind: i32, op: i32) {
    let f = G_N_X87_FRAG.load(Relaxed);
    G_N_X87_FRAG.store(f + 1, Relaxed);
    // SAFETY: per the contract.
    unsafe {
        (&mut *G_X87_FRAG.get())[f as usize] = Gx87FragT {
            site: a64_label(b),
            back: core::ptr::null_mut(),
            kind: kind as u8,
            op: op as u8,
            r0: G_X87_FR0.load(Relaxed) as u8,
            r1: G_X87_FR1.load(Relaxed) as u8,
            run: G_X87_CUR.load(Relaxed) as i16,
            idx: G_CUR_INSN_IDX.load(Relaxed) as i16,
        };
        a64_bcond(b, cond, 0);
    }
}

/// Port of C `x87_frag_land` (src/jit.c:16239).
///
/// # Safety
///
/// As [`x87_frag_if`].
pub(super) unsafe fn x87_frag_land(b: *mut A64Buf) {
    let n = G_N_X87_FRAG.load(Relaxed);
    for f in G_X87_FRAG_OPEN.load(Relaxed)..n {
        // SAFETY: per the contract.
        unsafe { (&mut *G_X87_FRAG.get())[f as usize].back = a64_label(b) };
    }
    G_X87_FRAG_OPEN.store(n, Relaxed);
}

/// Port of C `x87_ld` (src/jit.c:16253).
///
/// Inside a run X87S already holds the control word: [`x87_run_open`] loaded it and every instruction that changes it
/// stores it back, so there is nothing to load, except after [`x87_reload`]'s callers.  OCERZ_X87_CHECK=1 traps where
/// the register and memory disagree.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn x87_ld(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        if G_X87_LIVE.load(Relaxed) == 0 {
            a64_ldr(b, 8, X87S, 20, X87_CTL_OFF);
            return;
        }
        if cached!(bool, env_set!(c"OCERZ_X87_CHECK")) {
            a64_ldr(b, 8, X87P, 20, X87_CTL_OFF);
            a64_subs_reg(b, 1, A64_ZR as i32, X87P, X87S, 0);
            a64_bcond(b, A64_EQ as i32, 2);
            a64_emit32(b, 0xd420_0000 | (0x87 << 5));
            x87_top(b, X87P);
            a64_lsl_imm(b, 1, X87P, X87P, 40);
            a64_eor_reg(b, 1, X87P, X87P, X87S, 0);
            a64_try_ands_imm(b, 1, A64_ZR as i32, X87P, 7 << 40);
            a64_bcond(b, A64_EQ as i32, 2);
            a64_emit32(b, 0xd420_0000 | (0x88 << 5));
        }
    }
}

/// C `static const uint32_t * g_x87_st_mark` (src/jit.c:16279).
pub(super) static G_X87_ST_MARK: core::sync::atomic::AtomicPtr<u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `x87_st` (src/jit.c:16280): X87S back to memory, unless no word since memory last matched it (the run's
/// load, a reload, the last store) may have written it: a run of arithmetic on registers whose tags it already knows
/// changes nothing there.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_st(b: *mut A64Buf) {
    let off = cached!(bool, env_set!(c"OCERZ_NO_X87_ST_ELIDE"));
    let mark = G_X87_ST_MARK.load(Relaxed).cast_const();
    // SAFETY: per the contract; the mark is at or before the emission pointer in the same buffer.
    unsafe {
        let p = (*b).p.cast_const();
        if !off && G_X87_LIVE.load(Relaxed) != 0 && !mark.is_null() && mark <= p {
            let mut w = mark;
            while w < p && a64_word_may_write_reg(*w, X87S as u32) == 0 {
                w = w.add(1);
            }
            if w == p {
                return;
            }
        }
        a64_str(b, 8, X87S, 20, X87_CTL_OFF);
        G_X87_ST_MARK.store((*b).p, Relaxed);
    }
}

/// Port of C `x87_reload` (src/jit.c:16294): after a shared emitter that may use X87S's register as scratch (flag
/// predicates, GPR writes).
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_reload(b: *mut A64Buf) {
    if G_X87_LIVE.load(Relaxed) != 0 {
        // SAFETY: per the contract.
        unsafe {
            a64_ldr(b, 8, X87S, 20, X87_CTL_OFF);
            G_X87_ST_MARK.store((*b).p, Relaxed);
        }
    }
}

/// Port of C `x87_top_at` (src/jit.c:16301): the physical number of ST(k).
///
/// Inside a run TOP is the run's first TOP plus pushes and pops counted here (`G_X87_DELTA`), so it comes from a
/// halfword the run stored once and not from X87S: every tag and image bit an instruction sets lands in X87S, and the
/// next instruction's addresses would wait for them.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_top_at(b: *mut A64Buf, rd: i32, mut k: i32) {
    // SAFETY: per the contract.
    unsafe {
        if x87_known() {
            let p = (G_X87_SPEC.load(Relaxed) + G_X87_DELTA.load(Relaxed) + k) & 7;
            a64_movz(b, rd, p as u16, 0);
            return;
        }
        if G_X87_LIVE.load(Relaxed) != 0 {
            a64_ldr(b, 2, rd, 20, X87_TOP0_OFF);
            k += G_X87_DELTA.load(Relaxed);
        } else {
            a64_ubfx(b, 1, rd, X87S, 40, 3);
        }
        if k & 7 != 0 {
            a64_add_imm(b, 0, rd, rd, (k & 7) as u32);
            a64_try_and_imm(b, 0, rd, rd, 7);
        }
    }
}

/// Port of C `x87_top` (src/jit.c:16318).
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_top(b: *mut A64Buf, rd: i32) {
    // SAFETY: per the contract.
    unsafe { x87_top_at(b, rd, 0) }
}

/// Port of C `x87_phys` (src/jit.c:16319).
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_phys(b: *mut A64Buf, rd: i32, i: i32) {
    // SAFETY: per the contract.
    unsafe { x87_top_at(b, rd, i) }
}

/// Port of C `x87_newtop` (src/jit.c:16320).
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_newtop(b: *mut A64Buf, rd: i32) {
    // SAFETY: per the contract.
    unsafe { x87_top_at(b, rd, -1) }
}

/// Port of C `x87_slot` (src/jit.c:16321).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn x87_slot(b: *mut A64Buf, rd: i32, rp: i32) {
    // SAFETY: per the contract.
    unsafe { a64_add_reg(b, 1, rd, 20, rp, 3) }
}

/// Port of C `x87_lane_of` (src/jit.c:16322).
pub(super) fn x87_lane_of(rel: i32) -> i32 {
    if G_X87_LANES_ON.load(Relaxed) == 0 || !x87_known() {
        return -1;
    }
    // SAFETY: the lane map is only touched under the JIT lock.
    i32::from(unsafe { (&*G_X87_LANE.get())[(rel & 7) as usize] })
}

/// Port of C `x87_lane_get` (src/jit.c:16328): ST(rel) as a register: its lane, loaded from fpr[] the first time;
/// -1 without lanes.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_lane_get(b: *mut A64Buf, rel: i32) -> i32 {
    let l = x87_lane_of(rel);
    if l < 0 {
        return -1;
    }
    let p = rel & 7;
    if G_X87_LV.load(Relaxed) >> p & 1 == 0 {
        // SAFETY: per the contract.
        unsafe { a64_ldr_v(b, 8, l, 20, x87_fpr_at(p)) };
        G_X87_LV.fetch_or(1 << p, Relaxed);
    }
    l
}

/// Port of C `x87_lane_put` (src/jit.c:16340): the value in `v` has just been stored to ST(rel)'s slot: its lane
/// takes it too.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_lane_put(b: *mut A64Buf, rel: i32, v: i32) {
    let l = x87_lane_of(rel);
    if l < 0 {
        return;
    }
    if l != v {
        // SAFETY: per the contract.
        unsafe { a64_fmov_d_d(b, l, v) };
    }
    G_X87_LV.fetch_or(1 << (rel & 7), Relaxed);
}

/// Port of C `x87_lane_read` (src/jit.c:16348): ST(rel) into `vd`: a move from its lane, or a load from the slot at
/// `addr`.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_lane_read(b: *mut A64Buf, vd: i32, rel: i32, addr: i32) {
    // SAFETY: per the contract.
    unsafe {
        let l = x87_lane_get(b, rel);
        if l >= 0 {
            a64_fmov_d_d(b, vd, l);
        } else {
            a64_ldr_v(b, 8, vd, addr, X87_FPR_OFF);
        }
    }
}

/// Port of C `x87_bit` (src/jit.c:16354): `1 << rp` in `rd`.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn x87_bit(b: *mut A64Buf, rd: i32, rp: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_movz(b, rd, 1, 0);
        a64_lslv(b, 0, rd, rd, rp);
    }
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

/// Port of C `x87_rel` (src/jit.c:16365): ST(i)'s index into what the run knows: its physical number in a run with a
/// known TOP, else its offset from the run's first TOP.
pub(super) fn x87_rel(i: i32) -> i32 {
    let spec = if x87_known() { G_X87_SPEC.load(Relaxed) } else { 0 };
    (spec + G_X87_DELTA.load(Relaxed) + i) & 7
}

/// C `static int g_x87_kcarry` (src/jit.c:16366).
pub(super) static G_X87_KCARRY: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_spec_cut` (src/jit.c:16367).
pub(super) static G_X87_SPEC_CUT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_x87_fcmov_static` (src/jit.c:16367).
pub(super) static G_X87_FCMOV_STATIC: AtomicI32 = AtomicI32::new(0);

/// Port of C `x87_know_reset` (src/jit.c:16368).
///
/// What a run knows of each register's tag and image bit, by its offset from the run's first TOP, and whether C1 is
/// known clear.  An update that would change nothing is not emitted.  X87S is one serial chain, and its length per
/// iteration is what an x87 loop runs at, so a register that an earlier instruction of the run already tagged and
/// cleared costs nothing when it is written again.
pub(super) fn x87_know_reset() {
    for rel in 0..8 {
        x87_set_tagk(rel, 0);
        x87_set_xokk(rel, 0);
    }
    G_X87_C1K.store(0, Relaxed);
}

/// Port of C `x87_clear_c1` (src/jit.c:16374).
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_clear_c1(b: *mut A64Buf) {
    let live = G_X87_LIVE.load(Relaxed);
    if live != 0 && G_X87_C1K.load(Relaxed) != 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe { a64_try_and_imm(b, 1, X87S, X87S, !XS_C1) };
    G_X87_C1K.store(live as i8, Relaxed);
}

/// Port of C `x87_tag` (src/jit.c:16381): physical register rp, ST(rel) of the run, written: tagged, its image bit
/// set or cleared; rt a scratch.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_tag(b: *mut A64Buf, rp: i32, rt: i32, rel: i32, image: i32) {
    let want: i8 = if image != 0 { 1 } else { 2 };
    let live = G_X87_LIVE.load(Relaxed) != 0;
    let tag = !live || x87_tagk(rel) != 1;
    let xok = !live || x87_xokk(rel) != want;
    // SAFETY: per the contract.
    unsafe {
        if x87_known() {
            // a known physical register: the bits are constants
            if tag {
                a64_try_orr_imm(b, 1, X87S, X87S, 1 << (32 + rel));
            }
            if xok && image != 0 {
                a64_try_orr_imm(b, 1, X87S, X87S, 1 << (XS_XOK + rel));
            }
            if xok && image == 0 {
                a64_try_and_imm(b, 1, X87S, X87S, !(1u64 << (XS_XOK + rel)));
            }
            x87_set_tagk(rel, 1);
            x87_set_xokk(rel, want);
            return;
        }
        if tag || xok {
            x87_bit(b, rt, rp);
        }
        if tag {
            a64_orr_reg(b, 1, X87S, X87S, rt, 32);
        }
        if xok && image != 0 {
            a64_orr_reg(b, 1, X87S, X87S, rt, XS_XOK);
        }
        if xok && image == 0 {
            a64_bic_reg(b, 1, X87S, X87S, rt, XS_XOK);
        }
    }
    if live {
        x87_set_tagk(rel, 1);
        x87_set_xokk(rel, want);
    }
}

/// Port of C `x87_pop` (src/jit.c:16404).
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_pop(b: *mut A64Buf) {
    let rel = x87_rel(0);
    let live = G_X87_LIVE.load(Relaxed) != 0;
    // SAFETY: per the contract.
    unsafe {
        if x87_known() {
            if x87_tagk(rel) != 2 {
                a64_try_and_imm(b, 1, X87S, X87S, !(1u64 << (32 + rel)));
            }
        } else if !live || x87_tagk(rel) != 2 {
            x87_top(b, JT0);
            x87_bit(b, JTT, JT0);
            a64_bic_reg(b, 1, X87S, X87S, JTT, 32);
        }
        if live {
            x87_set_tagk(rel, 2);
        }
        x87_phys(b, JT0, 1);
        a64_bfi(b, 1, X87S, JT0, 40, 8);
    }
    G_X87_DELTA.fetch_add(1, Relaxed);
}

/// Port of C `x87_copy` (src/jit.c:16424): value, image and image bit of physical rs into physical rd, rd tagged.
///
/// The image's bytes move only while its bit says it is valid; a register whose bit is clear never has its image
/// read, and arithmetic clears it.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_copy(b: *mut A64Buf, rd: i32, rs: i32, rdrel: i32, rsrel: i32) {
    let live = G_X87_LIVE.load(Relaxed) != 0;
    let sx = if live { x87_xokk(rsrel) } else { 0 };
    // SAFETY: per the contract.
    unsafe {
        x87_slot(b, X87Q, rs);
        x87_slot(b, JTT, rd);
        let ls = x87_lane_get(b, rsrel);
        let v = if ls >= 0 { ls } else { VX0 };
        if ls < 0 {
            a64_ldr_v(b, 8, VX0, X87Q, X87_FPR_OFF);
        }
        a64_str_v(b, 8, v, JTT, X87_FPR_OFF);
        x87_lane_put(b, rdrel, v);
        if sx == 2 {
            x87_tag(b, rd, JTU, rdrel, 0);
            return;
        }
        if sx == 1 {
            x87_copy_image(b, rd, rs);
            x87_tag(b, rd, JTU, rdrel, 1);
            return;
        }
        a64_lsrv(b, 1, JTU, X87S, rs);
        a64_ubfx(b, 1, JTU, JTU, XS_XOK, 1);
        let noimg = a64_label(b);
        a64_cbz(b, 0, JTU, 0);
        x87_copy_image(b, rd, rs);
        a64_movz(b, JTU, 1, 0);
        a64_patch_cbz(noimg, a64_label(b));
        a64_lslv(b, 0, JTU, JTU, rd);
        x87_bit(b, JTT, rd);
        a64_bic_reg(b, 1, X87S, X87S, JTT, XS_XOK);
        a64_orr_reg(b, 1, X87S, X87S, JTU, XS_XOK);
        if !live || x87_tagk(rdrel) != 1 {
            a64_orr_reg(b, 1, X87S, X87S, JTT, 32);
        }
    }
    if live {
        x87_set_tagk(rdrel, 1);
        x87_set_xokk(rdrel, 0);
    }
}

/// Port of C `x87_push` (src/jit.c:16471): a push whose value is in `vv`; with an image, its significand and
/// sign/exponent are in `rm` and `rs`.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_push(b: *mut A64Buf, vv: i32, image: i32, rm: i32, rs: i32) {
    // SAFETY: per the contract.
    unsafe {
        x87_newtop(b, X87P);
        if x87_known() && image == 0 {
            a64_str_v(b, 8, vv, 20, x87_fpr_at(x87_rel(-1)));
        } else {
            x87_slot(b, X87Q, X87P);
            a64_str_v(b, 8, vv, X87Q, X87_FPR_OFF);
        }
        x87_lane_put(b, x87_rel(-1), vv);
        if image != 0 {
            a64_str(b, 8, rm, X87Q, X87_XM_OFF);
            a64_add_reg(b, 1, X87Q, 20, X87P, 1);
            a64_str(b, 2, rs, X87Q, X87_XE_OFF);
        }
        x87_tag(b, X87P, JT0, x87_rel(-1), image);
        a64_bfi(b, 1, X87S, X87P, 40, 8);
        G_X87_DELTA.fetch_sub(1, Relaxed);
        x87_st(b);
    }
}

/// Port of C `x87_int_image` (src/jit.c:16492): `int_to_f80` of the integer in `rv`: significand to `rm`, sign and
/// exponent to `rs`.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn x87_int_image(b: *mut A64Buf, rv: i32, rm: i32, rs: i32, rt: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_subs_imm(b, 1, A64_ZR as i32, rv, 0);
        a64_csneg(b, 1, rm, rv, rv, A64_GE as i32);
        a64_clz(b, 1, rs, rm);
        a64_lslv(b, 1, rm, rm, rs);
        a64_movz(b, rt, 16383 + 63, 0);
        a64_sub_reg(b, 0, rs, rt, rs, 0);
        a64_try_orr_imm(b, 0, rt, rs, 0x8000);
        a64_csel(b, 0, rs, rt, rs, A64_LT as i32);
        a64_csel(b, 0, rs, rs, A64_ZR as i32, A64_NE as i32);
    }
}

/// Port of C `x87_ld_int` (src/jit.c:16505).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites`/`n_exits` the block's; under
/// the JIT lock.
pub(super) unsafe fn x87_ld_int(
    b: *mut A64Buf,
    insn: *const X86Insn,
    rd: i32,
    sext: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let o = &(*insn).ops[0];
        let size = i32::from(o.size);
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, o, size, exit_sites, n_exits, &raw mut skip) == 0 {
            return 0;
        }
        emit_sse_mem_ld_gpr(b, size, rd);
        patch_guard_skip(skip, a64_label(b));
        if sext != 0 && size == 2 {
            a64_sxth(b, 1, rd, rd);
        } else if sext != 0 && size == 4 {
            a64_sxtw(b, rd, rd);
        }
    }
    1
}

/// Port of C `x87_ld_real` (src/jit.c:16516).
///
/// # Safety
///
/// As [`x87_ld_int`].
pub(super) unsafe fn x87_ld_real(
    b: *mut A64Buf,
    insn: *const X86Insn,
    vd: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let o = &(*insn).ops[0];
        let size = i32::from(o.size);
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, o, size, exit_sites, n_exits, &raw mut skip) == 0 {
            return 0;
        }
        emit_sse_mem_ld(b, size, vd);
        patch_guard_skip(skip, a64_label(b));
        if size == 4 {
            a64_fcvt_s2d(b, vd, vd);
        }
    }
    1
}

/// Port of C `x87_st_mem` (src/jit.c:16526).
///
/// # Safety
///
/// As [`x87_ld_int`].
pub(super) unsafe fn x87_st_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    vec: i32,
    reg: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let o = &(*insn).ops[0];
        let size = i32::from(o.size);
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, o, size, exit_sites, n_exits, &raw mut skip) == 0 {
            return 0;
        }
        if vec != 0 {
            emit_sse_mem_st(b, size, reg);
        } else {
            emit_sse_mem_st_gpr(b, size, reg);
        }
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `x87_result` (src/jit.c:16542).
///
/// VX2 holds the result of VX0 op VX1 (or the square root of VX0), its bits in JT0 afterwards.  Results the fast path
/// cannot flag exactly go to the interpreter; precision control 24 and a clear PE leave through tails.
///
/// # Safety
///
/// As [`x87_frag_if`].
pub(super) unsafe fn x87_result(b: *mut A64Buf, kind: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_fmov_x_from_v(b, 1, JT0, VX2);
        a64_ubfx(b, 1, JTT, JT0, 52, 11);
        if kind == XK_MUL || kind == XK_DIV {
            a64_sub_imm(b, 0, JTT, JTT, 54);
            a64_subs_imm(b, 0, A64_ZR as i32, JTT, 0x7fe - 54);
            x87_frag_if(b, A64_HI as i32, XF_ZERO, kind);
        } else {
            a64_subs_imm(b, 0, A64_ZR as i32, JTT, 0x7ff);
            x87_slow_if(b, A64_EQ as i32);
        }
        a64_try_ands_imm(b, 1, A64_ZR as i32, X87S, XS_PC);
        x87_frag_if(b, A64_EQ as i32, XF_PC24, kind);
        a64_try_ands_imm(b, 1, A64_ZR as i32, X87S, XS_PE);
        x87_frag_if(b, A64_EQ as i32, XF_PE, kind);
        x87_frag_land(b);
    }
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

/// OCERZ_INEXACT_NAN=1: host NaN results are good enough.
fn inexact_env() -> bool {
    cached!(bool, getenv(c"OCERZ_INEXACT_NAN").is_some())
}

/// Whether NaN results need no fixing here: asked for, a batch checks them, or FPCR.AH gives x86's.
fn nan_is_free() -> bool {
    inexact_env() || G_FPB_FAST.load(Relaxed) != 0 || crate::cpu::afp() != 0
}

/// The register of a pinned XMM source, else the source loaded into VX1; -1 when it cannot be.
///
/// # Safety
///
/// As [`emit_sse_fparith`].
unsafe fn emit_sse_operand(
    b: *mut A64Buf,
    insn: *const X86Insn,
    s: &X86Operand,
    size: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    let reg = u32::from(s.reg);
    if u32::from(s.kind) == crate::decode::OPK_XMM && xmm_is_pinned(reg) != 0 {
        return xmm_vreg(reg);
    }
    // SAFETY: per the contract.
    if unsafe { emit_sse_src(b, insn, s, size, VX1, exit_sites, n_exits) } == 0 {
        return -1;
    }
    VX1
}

/// XMM register `r` in its pinned register, else loaded into VX0.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_xmm_in(b: *mut A64Buf, r: u32) -> i32 {
    if xmm_is_pinned(r) != 0 {
        return xmm_vreg(r);
    }
    // SAFETY: per the contract.
    unsafe { emit_xmm_ld(b, VX0, r) };
    VX0
}

/// The lane cache dropped for a packed op reading `s` and writing `d`.
///
/// # Safety
///
/// As [`emit_xmm_in`].
unsafe fn l0_drop_for_packed(b: *mut A64Buf, d: u32, s: &X86Operand) {
    // SAFETY: per the contract.
    unsafe {
        l0_flush_reg(b, d);
        if u32::from(s.kind) == crate::decode::OPK_XMM {
            l0_flush_reg(b, u32::from(s.reg));
        }
    }
    l0_inval(d);
}

/// The arithmetic of an SSE floating-point op.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FpOp {
    Add,
    Sub,
    Mul,
    Div,
    Max,
    Min,
    Sqrt,
}

/// An SSE floating-point op as (what it does, double, packed).
fn sse_fp_shape(op: u32) -> Option<(FpOp, bool, bool)> {
    use crate::decode::*;
    Some(match op {
        OP_ADDSS => (FpOp::Add, false, false),
        OP_ADDSD => (FpOp::Add, true, false),
        OP_ADDPS => (FpOp::Add, false, true),
        OP_ADDPD => (FpOp::Add, true, true),
        OP_SUBSS => (FpOp::Sub, false, false),
        OP_SUBSD => (FpOp::Sub, true, false),
        OP_SUBPS => (FpOp::Sub, false, true),
        OP_SUBPD => (FpOp::Sub, true, true),
        OP_MULSS => (FpOp::Mul, false, false),
        OP_MULSD => (FpOp::Mul, true, false),
        OP_MULPS => (FpOp::Mul, false, true),
        OP_MULPD => (FpOp::Mul, true, true),
        OP_DIVSS => (FpOp::Div, false, false),
        OP_DIVSD => (FpOp::Div, true, false),
        OP_DIVPS => (FpOp::Div, false, true),
        OP_DIVPD => (FpOp::Div, true, true),
        OP_MAXSS => (FpOp::Max, false, false),
        OP_MAXSD => (FpOp::Max, true, false),
        OP_MAXPS => (FpOp::Max, false, true),
        OP_MAXPD => (FpOp::Max, true, true),
        OP_MINSS => (FpOp::Min, false, false),
        OP_MINSD => (FpOp::Min, true, false),
        OP_MINPS => (FpOp::Min, false, true),
        OP_MINPD => (FpOp::Min, true, true),
        OP_SQRTSS => (FpOp::Sqrt, false, false),
        OP_SQRTSD => (FpOp::Sqrt, true, false),
        OP_SQRTPS => (FpOp::Sqrt, false, true),
        OP_SQRTPD => (FpOp::Sqrt, true, true),
        _ => return None,
    })
}

/// A packed add, sub, mul or div.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_v_fp(b: *mut A64Buf, op: FpOp, dbl: i32, vd: i32, va: i32, vb: i32) {
    // SAFETY: per the contract.
    unsafe {
        match op {
            FpOp::Add => a64_v_fadd(b, dbl, vd, va, vb),
            FpOp::Sub => a64_v_fsub(b, dbl, vd, va, vb),
            FpOp::Mul => a64_v_fmul(b, dbl, vd, va, vb),
            FpOp::Div => a64_v_fdiv(b, dbl, vd, va, vb),
            _ => {}
        }
    }
}

/// A scalar add, sub, mul or div.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_s_fp(b: *mut A64Buf, op: FpOp, dbl: i32, vd: i32, va: i32, vb: i32) {
    // SAFETY: per the contract.
    unsafe {
        match op {
            FpOp::Add => a64_fadd_s(b, dbl, vd, va, vb),
            FpOp::Sub => a64_fsub_s(b, dbl, vd, va, vb),
            FpOp::Mul => a64_fmul_s(b, dbl, vd, va, vb),
            FpOp::Div => a64_fdiv_s(b, dbl, vd, va, vb),
            _ => {}
        }
    }
}

/// A scalar register move at either width.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_s_mov(b: *mut A64Buf, dbl: i32, vd: i32, vn: i32) {
    // SAFETY: per the contract.
    unsafe {
        if dbl != 0 {
            a64_fmov_d_d(b, vd, vn);
        } else {
            a64_fmov_s_s(b, vd, vn);
        }
    }
}

/// The register a scalar result for XMM `r` is computed in: a lane when the cache takes it, else VX2.
///
/// # Safety
///
/// As [`emit_xmm_in`].
unsafe fn scalar_result_reg(b: *mut A64Buf, r: u32, dbl: i32) -> i32 {
    if xmm_is_pinned(r) != 0 && l0_enabled() != 0 {
        // SAFETY: per the contract.
        let t = unsafe { l0_alloc2(b, r, dbl) };
        if t >= 0 {
            return t;
        }
    }
    VX2
}

/// Records a vector literal load of `lo` and `hi` into `vt`, resolved with the block's literal pool.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock; a literal slot free.
unsafe fn push_v_literal(b: *mut A64Buf, vt: i32, lo: u64, hi: u64) {
    let n = G_N_RASLIT.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        let lit = &mut (*G_RASLIT.get())[n as usize];
        lit.site = a64_label(b);
        lit.retaddr = lo;
        lit.hi = hi;
        lit.kind = 2;
        lit.rt = vt;
        G_N_RASLIT.store(n + 1, Relaxed);
        a64_emit32(b, 0x9c00_0000 | vt as u32);
    }
}

/// C `FCMP_MEM_OFF` (src/jit.c): where comis keeps a memory operand for the consumer fused with it.
const FCMP_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, jit_fcmp_mem) as u32;

/// cvt(t)sd2si and cvt(t)ss2si into a general register.
///
/// # Safety
///
/// As [`emit_sse_cvt`].
unsafe fn emit_cvt_to_int(b: *mut A64Buf, insn: *const X86Insn, exit_sites: *mut *mut u32, n_exits: *mut i32) -> i32 {
    use crate::decode::{OP_CVTSD2SI, OP_CVTSS2SI, OP_CVTTSD2SI, OPK_REG, OPK_XMM};
    let ne = A64_NE as i32;
    let vs_ = A64_VS as i32;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let op = u32::from(x.op);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let dreg = u32::from(d.reg);
        if rsp_is_ptr() != 0 && dreg == crate::cpu::RSP {
            return 0;
        }
        let round = op == OP_CVTSD2SI || op == OP_CVTSS2SI;
        if round && env_set!(c"OCERZ_NO_CVT_ROUND") {
            return 0;
        }
        let dbl = i32::from(op == OP_CVTTSD2SI || op == OP_CVTSD2SI);
        let sr = u32::from(s.reg);
        let mut vs = if !round && u32::from(s.kind) == OPK_XMM && xmm_is_pinned(sr) != 0 {
            l0_src2(b, sr, dbl)
        } else {
            emit_sse_src_reg(b, insn, s, if dbl != 0 { 8 } else { 4 }, VX0, exit_sites, n_exits)
        };
        if vs < 0 {
            return 0;
        }
        let ds = pin_slot(dreg);
        let rd = if ds >= 0 { pin_hreg(ds) } else { JT0 };
        let idx = G_CUR_INSN_IDX.load(Relaxed);
        let size64 = d.size == 8;
        let can_reuse = |vs: i32| {
            !round && dbl != 0 && G_FCMP_SELF_IDX.load(Relaxed) == idx && G_FCMP_SELF_VREG.load(Relaxed) == vs
        };
        let mut reuse = can_reuse(vs);
        let pend_note = *G_SCPEND.get();
        let mut pend = pend_note.valid != 0 && pend_note.idx == idx - 1;
        if pend && (!reuse || G_N_NANOOL.load(Relaxed) as u64 + 1 > NANOOL_MAX || unsafe_nocheckbr() != 0) {
            scalar_pend_flush(b);
            pend = false;
            reuse = can_reuse(vs);
        }
        if round {
            a64_frint_s(b, dbl, 4, VX0, vs);
            vs = VX0;
        }
        if G_N_NANOOL.load(Relaxed) as u64 + 1 <= NANOOL_MAX {
            a64_fcvtzs(b, i32::from(size64), dbl, rd, vs);
            if !reuse {
                a64_fcmp(b, dbl, vs, vs);
            }
            G_FCMP_SELF_IDX.store(-1, Relaxed);
            a64_ccmn_imm(b, i32::from(size64), rd, 1, 1, A64_VC as i32);
            if unsafe_nocheckbr() == 0 {
                let n = G_N_NANOOL.load(Relaxed);
                let o = &mut (*G_NANOOL.get())[n as usize];
                o.site = a64_label(b);
                a64_bcond(b, vs_, 0);
                o.back = a64_label(b);
                o.dbl = dbl as u8;
                o.packed = 0;
                o.vr = rd as u8;
                o.va = vs as u8;
                o.vb = 0;
                o.t1 = 0;
                o.cvt = if size64 { 1 } else { 2 };
                o.refcmp = 0;
                o.pre = u8::from(pend);
                if pend {
                    let p = &mut *G_SCPEND.get();
                    o.pvr = p.vr as u8;
                    o.pva = p.va as u8;
                    o.pvb = p.vb as u8;
                    p.valid = 0;
                }
                o.idx = idx;
                o.is_cbz = 0;
                G_N_NANOOL.store(n + 1, Relaxed);
            }
        } else if size64 {
            a64_fcvtzs(b, 1, dbl, rd, vs);
            a64_cmn_imm(b, 1, rd, 1);
            a64_movz(b, JTU, 0x8000, 3);
            a64_csel(b, 1, rd, JTU, rd, vs_);
            a64_fcmp(b, dbl, vs, vs);
            a64_csel(b, 1, rd, JTU, rd, vs_);
        } else {
            a64_fcvtzs(b, 1, dbl, JT0, vs);
            a64_cmp_ext_sxtw(b, JT0, JT0);
            a64_movz(b, JTU, 0x8000, 1);
            a64_csel(b, 0, rd, JTU, JT0, ne);
            a64_fcmp(b, dbl, vs, vs);
            a64_csel(b, 0, rd, JTU, rd, vs_);
        }
        if ds < 0 {
            emit_gpr_wr(b, JT0, dreg);
        }
    }
    1
}

/// The byte selectors of a 4-lane shuffle of the 32-bit lanes `sel`, as a tbl index vector.
fn shuffle_bytes(sel: [u32; 4]) -> (u64, u64) {
    let (mut lo, mut hi) = (0u64, 0u64);
    for i in 0..4 {
        for k in 0..4 {
            let byte = u64::from(sel[i] * 4 + k as u32);
            let pos = i * 4 + k;
            if pos < 8 {
                lo |= byte << (8 * pos);
            } else {
                hi |= byte << (8 * (pos - 8));
            }
        }
    }
    (lo, hi)
}

/// The pinned XMM destination of a two-operand op and its source register, the lane cache dropped; None when this
/// form is not handled.
///
/// # Safety
///
/// As [`emit_sse_fp_extra`].
unsafe fn emit_pinned_binary(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> Option<(i32, i32)> {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.nops != 2 || sse_enabled() == 0 {
            return None;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dr = u32::from(d.reg);
        if u32::from(d.kind) != crate::decode::OPK_XMM || xmm_is_pinned(dr) == 0 {
            return None;
        }
        let vb = emit_sse_src_reg(b, insn, s, 16, VX1, exit_sites, n_exits);
        if vb < 0 {
            return None;
        }
        l0_flush_reg(b, dr);
        l0_inval(dr);
        Some((xmm_vreg(dr), vb))
    }
}

/// A packed shift op as (kind, log2 of the element size).
fn simd_shift_shape(op: u32) -> Option<(i32, i32)> {
    use crate::decode::*;
    Some(match op {
        OP_PSLLW => (0, 1),
        OP_PSLLD => (0, 2),
        OP_PSLLQ => (0, 3),
        OP_PSRLW => (1, 1),
        OP_PSRLD => (1, 2),
        OP_PSRLQ => (1, 3),
        OP_PSRAW => (2, 1),
        OP_PSRAD => (2, 2),
        _ => return None,
    })
}

/// The four lane selectors of a shuffle immediate.
fn shuffle_selects(imm: u32) -> [i32; 4] {
    [
        (imm & 3) as i32,
        ((imm >> 2) & 3) as i32,
        ((imm >> 4) & 3) as i32,
        ((imm >> 6) & 3) as i32,
    ]
}

/// C `MMX_OFF(r)` (src/jit.c:13511): where the CPU state keeps MMX register `r`.
fn mmx_off(r: u8) -> u32 {
    core::mem::offset_of!(crate::cpu::Cpu, mmx) as u32 + 8 * u32::from(r)
}

/// Whether an MMX op on two registers (or memory) has an inline form.
fn mmx_alu_op(op: u32) -> bool {
    use crate::decode::*;
    matches!(
        op,
        OP_PADDB
            | OP_PADDW
            | OP_PADDD
            | OP_PADDQ
            | OP_PSUBB
            | OP_PSUBW
            | OP_PSUBD
            | OP_PSUBQ
            | OP_PADDSB
            | OP_PADDSW
            | OP_PADDUSB
            | OP_PADDUSW
            | OP_PSUBSB
            | OP_PSUBSW
            | OP_PSUBUSB
            | OP_PSUBUSW
            | OP_PMULLW
            | OP_PMULHW
            | OP_PMULHUW
            | OP_PAND
            | OP_POR
            | OP_PXOR
            | OP_PANDN
            | OP_PCMPEQB
            | OP_PCMPEQW
            | OP_PCMPEQD
            | OP_PCMPGTB
            | OP_PCMPGTW
            | OP_PCMPGTD
            | OP_PUNPCKLBW
            | OP_PUNPCKLWD
            | OP_PUNPCKLDQ
            | OP_PUNPCKHBW
            | OP_PUNPCKHWD
            | OP_PUNPCKHDQ
            | OP_PACKUSWB
            | OP_PACKSSWB
            | OP_PACKSSDW
            | OP_PSADBW
            | OP_PAVGB
            | OP_PAVGW
            | OP_PMINUB
            | OP_PMAXUB
            | OP_PMINSW
            | OP_PMAXSW
    )
}

/// The op of [`mmx_alu_op`] on VX0 and VX1 into VX0.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_mmx_alu(b: *mut A64Buf, op: u32) {
    use crate::decode::*;
    let (d, a, c) = (VX0, VX0, VX1);
    // SAFETY: per the contract.
    unsafe {
        match op {
            OP_PADDB => a64_v_add(b, 0, d, a, c),
            OP_PADDW => a64_v_add(b, 1, d, a, c),
            OP_PADDD => a64_v_add(b, 2, d, a, c),
            OP_PADDQ => a64_v_add(b, 3, d, a, c),
            OP_PSUBB => a64_v_sub(b, 0, d, a, c),
            OP_PSUBW => a64_v_sub(b, 1, d, a, c),
            OP_PSUBD => a64_v_sub(b, 2, d, a, c),
            OP_PSUBQ => a64_v_sub(b, 3, d, a, c),
            OP_PADDSB => a64_v_sqadd(b, 0, d, a, c),
            OP_PADDSW => a64_v_sqadd(b, 1, d, a, c),
            OP_PADDUSB => a64_v_uqadd(b, 0, d, a, c),
            OP_PADDUSW => a64_v_uqadd(b, 1, d, a, c),
            OP_PSUBSB => a64_v_sqsub(b, 0, d, a, c),
            OP_PSUBSW => a64_v_sqsub(b, 1, d, a, c),
            OP_PSUBUSB => a64_v_uqsub(b, 0, d, a, c),
            OP_PSUBUSW => a64_v_uqsub(b, 1, d, a, c),
            OP_PMULLW => a64_v_mul(b, 1, d, a, c),
            OP_PMULHW | OP_PMULHUW => {
                if op == OP_PMULHW {
                    a64_v_smull_h(b, 0, d, a, c);
                } else {
                    a64_v_umull_h(b, 0, d, a, c);
                }
                a64_v_uzp(b, 1, 1, d, d, d);
            }
            OP_PAND => a64_v_and(b, d, a, c),
            OP_POR => a64_v_orr(b, d, a, c),
            OP_PXOR => a64_v_eor(b, d, a, c),
            OP_PANDN => a64_v_bic(b, d, c, a),
            OP_PCMPEQB => a64_v_cmeq(b, 0, d, a, c),
            OP_PCMPEQW => a64_v_cmeq(b, 1, d, a, c),
            OP_PCMPEQD => a64_v_cmeq(b, 2, d, a, c),
            OP_PCMPGTB => a64_v_cmgt(b, 0, d, a, c),
            OP_PCMPGTW => a64_v_cmgt(b, 1, d, a, c),
            OP_PCMPGTD => a64_v_cmgt(b, 2, d, a, c),
            OP_PUNPCKLBW => a64_v_zip1(b, 0, d, a, c),
            OP_PUNPCKLWD => a64_v_zip1(b, 1, d, a, c),
            OP_PUNPCKLDQ => a64_v_zip1(b, 2, d, a, c),
            OP_PUNPCKHBW | OP_PUNPCKHWD | OP_PUNPCKHDQ => {
                let esz = if op == OP_PUNPCKHBW {
                    0
                } else if op == OP_PUNPCKHWD {
                    1
                } else {
                    2
                };
                a64_v_zip1(b, esz, d, a, c);
                a64_v_dup_d(b, d, d, 1);
            }
            OP_PACKUSWB => {
                a64_v_zip1(b, 3, d, a, c);
                a64_v_sqxtun_h(b, 0, d, d);
            }
            OP_PACKSSWB => {
                a64_v_zip1(b, 3, d, a, c);
                a64_v_sqxtn_h(b, 0, d, d);
            }
            OP_PACKSSDW => {
                a64_v_zip1(b, 3, d, a, c);
                a64_v_sqxtn_s(b, 0, d, d);
            }
            OP_PSADBW => {
                a64_v_uabd(b, 0, d, a, c);
                a64_v_uaddlp(b, 0, d, d);
                a64_v_uaddlp(b, 1, d, d);
                a64_v_uaddlp(b, 2, d, d);
            }
            OP_PAVGB => a64_v_urhadd(b, 0, d, a, c),
            OP_PAVGW => a64_v_urhadd(b, 1, d, a, c),
            OP_PMINUB => a64_v_umin(b, 0, d, a, c),
            OP_PMAXUB => a64_v_umax(b, 0, d, a, c),
            OP_PMINSW => a64_v_smin(b, 1, d, a, c),
            OP_PMAXSW => a64_v_smax(b, 1, d, a, c),
            _ => {}
        }
    }
}

/// The CF a bt left in JT0, put where the flags after it are read from.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_bt_cf(b: *mut A64Buf, mat: bool, lazy: bool) {
    // SAFETY: per the contract.
    unsafe {
        if mat {
            a64_ldr(b, 8, JT1, 20, RF_OFF);
            a64_bfi(b, 1, JT1, JT0, 0, 1);
            a64_str(b, 8, JT1, 20, RF_OFF);
        } else if lazy {
            emit_defer_flags(b, crate::flags::cc_pack(crate::flags::CC_SUB, 8, 0), A64_ZR as i32, JT0);
        }
        if G_NZCV_WANT.load(Relaxed) != 0 {
            a64_subs_imm(b, 1, A64_ZR as i32, JT0, 0);
            G_NZCV_KIND.store(NZCV_KIND_BT as u32, Relaxed);
            G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
        }
    }
}

/// A pinned general register a bit instruction can use (not rsp kept as a host pointer).
pub(super) fn pinned_reg(o: &X86Operand) -> Option<i32> {
    let r = u32::from(o.reg);
    if o.high8 != 0 || pin_slot(r) < 0 || (rsp_is_ptr() != 0 && r == crate::cpu::RSP) {
        return None;
    }
    Some(pin_hreg(pin_slot(r)))
}

/// The register `ro`, sign-extended by its size, into JT1.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_bit_offset(b: *mut A64Buf, size: u8, ro: i32) {
    // SAFETY: per the contract.
    unsafe {
        if size == 2 {
            a64_sxth(b, 1, JT1, ro);
        } else if size == 4 {
            a64_sxtw(b, JT1, ro);
        } else {
            a64_mov_reg(b, 1, JT1, ro);
        }
    }
}

/// bts, btr or btc of JT1 into `rn`, giving `rd`.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_bit_change(b: *mut A64Buf, op: u32, sf: i32, rd: i32, rn: i32) {
    // SAFETY: per the contract.
    unsafe {
        if op == crate::decode::OP_BTS {
            a64_orr_reg(b, sf, rd, rn, JT1, 0);
        } else if op == crate::decode::OP_BTR {
            a64_bic_reg(b, sf, rd, rn, JT1, 0);
        } else {
            a64_eor_reg(b, sf, rd, rn, JT1, 0);
        }
    }
}

/// A pmovsx or pmovzx as (source element bytes, widening steps, source operand bytes).
fn pmovx_shape(op: u32) -> Option<(i32, i32, i32)> {
    use crate::decode::*;
    Some(match op {
        OP_PMOVSXBW | OP_PMOVZXBW => (1, 1, 8),
        OP_PMOVSXBD | OP_PMOVZXBD => (1, 2, 4),
        OP_PMOVSXBQ | OP_PMOVZXBQ => (1, 3, 2),
        OP_PMOVSXWD | OP_PMOVZXWD => (2, 1, 8),
        OP_PMOVSXWQ | OP_PMOVZXWQ => (2, 2, 4),
        OP_PMOVSXDQ | OP_PMOVZXDQ => (4, 1, 8),
        _ => return None,
    })
}

/// The vector register caching ymm `xr`'s high half, -1 for none.
fn yc_reg(xr: u32) -> i32 {
    i32::from(yc_map()[xr as usize])
}

/// Whether `d` is an offset a 16-byte load or store encodes.
fn q_offset_ok(d: i32) -> bool {
    (d >= 0 && d & 15 == 0 && d / 16 <= 4095) || (-256..=255).contains(&d)
}

/// A memory operand of 32 bytes: its two halves into `lo` and `hi`.
///
/// # Safety
///
/// As [`emit_vex_mem_addr`].
unsafe fn emit_vex_ld256(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    lo: i32,
    hi: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> bool {
    // SAFETY: per the contract.
    unsafe {
        if emit_vex_mem_addr(b, insn, m, exit_sites, n_exits) == 0 {
            return false;
        }
        emit_vex_mem_acc(b, lo, 0, 0);
        emit_vex_mem_acc(b, hi, 16, 0);
        emit_vex_mem_done(b);
    }
    true
}

/// A 16-byte source into `vt`: a pinned register moved there, or memory.
///
/// # Safety
///
/// As [`emit_vex_mem_addr`].
unsafe fn emit_vex_src128_to(
    b: *mut A64Buf,
    insn: *const X86Insn,
    s: &X86Operand,
    vt: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> bool {
    // SAFETY: per the contract.
    unsafe {
        if u32::from(s.kind) == crate::decode::OPK_XMM {
            let sr = u32::from(s.reg);
            if xmm_is_pinned(sr) == 0 {
                return false;
            }
            a64_v_mov(b, vt, xmm_vreg(sr));
            return true;
        }
        emit_vex_ld128(b, insn, s, 16, vt, exit_sites, n_exits) != 0
    }
}

/// The xmm destination's low half from `lo`, and its high half from `hi` (256-bit) or zeroed.
///
/// # Safety
///
/// As [`emit_vex_lane128`].
unsafe fn emit_vex_result(b: *mut A64Buf, dr: u32, lo: i32, hi: i32, wide: bool) {
    // SAFETY: per the contract.
    unsafe {
        a64_v_mov(b, xmm_vreg(dr), lo);
        if wide {
            emit_ymmh_st(b, hi, dr);
        } else {
            emit_ymmh_clear(b, dr);
        }
    }
}

/// The source of a VEX permute or blend: VX0 (and VX1 when 256-bit).
///
/// # Safety
///
/// As [`emit_vex_lane128`].
unsafe fn emit_vex_src(
    b: *mut A64Buf,
    insn: *const X86Insn,
    s: &X86Operand,
    wide: bool,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> bool {
    // SAFETY: per the contract.
    unsafe {
        if wide {
            vex_src256_to(b, insn, s, VX0, VX1, exit_sites, n_exits) != 0
        } else {
            emit_vex_src128_to(b, insn, s, VX0, exit_sites, n_exits)
        }
    }
}

/// The arm an out-of-line fault or NaN branch at `site` goes to: the interpreter's, here unless the block keeps it
/// for later.
///
/// # Safety
///
/// `b` a valid emission buffer, `site` a branch in it; under the JIT lock.
unsafe fn emit_slow_arm(
    b: *mut A64Buf,
    insn: *const X86Insn,
    mut site: *mut u32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        if oolslow_add(insn, &raw mut site, 1, a64_label(b)) == 0 {
            let done = a64_label(b);
            a64_b(b, 0);
            patch_any_branch(site, a64_label(b));
            emit_slowcall_keep_lanes(b, insn, exit_sites, n_exits);
            a64_patch_b(done, a64_label(b));
        }
    }
}

/// A packed floating-point op as (kind, double), for the kinds of [`emit_vex_fp_op`].
fn packed_fp_kind(op: u32) -> Option<(i32, i32)> {
    match sse_fp_shape(op) {
        Some((k, dbl, true)) => Some((k as i32, i32::from(dbl))),
        _ => None,
    }
}

/// C `YMMH_ALL_ZERO_OFF` (src/jit.c): the CPU's note that every ymm high half is zero.
const YMMH_ALL_ZERO: u32 = core::mem::offset_of!(crate::cpu::Cpu, ymmh_all_zero) as u32;

/// vzeroupper: every high half zeroed, skipped at run time when they already are and the block writes none
/// (OCERZ_NO_YMMH_FLAG=1 always stores).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_vzeroupper(b: *mut A64Buf) {
    let noflag = cached!(bool, getenv(c"OCERZ_NO_YMMH_FLAG").is_some());
    // SAFETY: per the contract.
    unsafe {
        let mut skip = core::ptr::null_mut();
        if !noflag && G_BLK_YMM_WRITE.load(Relaxed) == 0 {
            a64_ldr(b, 4, JT0, 20, YMMH_ALL_ZERO);
            skip = a64_label(b);
            a64_cbnz(b, 0, JT0, 0);
        }
        let zero = G_ZERO_VREG.load(Relaxed);
        let vz = if zero >= 0 { zero } else { VX0 };
        if vz == VX0 {
            a64_v_zero(b, VX0);
        }
        let yc = yc_map();
        for r in 0..16u32 {
            let lane = i32::from(yc[r as usize]);
            if lane >= 0 {
                a64_v_zero(b, lane);
                G_YC_DIRTY.fetch_or(1 << r, Relaxed);
            } else {
                a64_str_v(b, 16, vz, 20, YMMH_OFF + r * 16);
            }
        }
        if !skip.is_null() {
            a64_mov_imm64(b, JT0, 1);
            a64_str(b, 4, JT0, 20, YMMH_ALL_ZERO);
            a64_patch_cbz(skip, a64_label(b));
        }
    }
    G_YMMH_ZERO.store(0xffff, Relaxed);
}

/// C `offsetof(OcerzCPU, jit_scratch)`.
pub(super) const JIT_SCRATCH_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, jit_scratch) as u32;

/// The arm a misaligned atomic goes to: the interpreter's, here unless the block keeps it for later.
///
/// # Safety
///
/// As [`emit_slow_arm`].
unsafe fn emit_align_arm(
    b: *mut A64Buf,
    insn: *const X86Insn,
    mut site: *mut u32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        if oolslow_add(insn, &raw mut site, 1, a64_label(b)) == 0 {
            let done = a64_label(b);
            a64_b(b, 0);
            patch_any_branch(site, a64_label(b));
            emit_slowcall(b, insn, exit_sites, n_exits);
            a64_patch_b(done, a64_label(b));
        }
    }
}

/// The pinned host registers of RAX, RDX, RBX and RCX, when all four are pinned.
fn abcd_regs() -> Option<[i32; 4]> {
    use crate::cpu::{RAX, RBX, RCX, RDX};
    let slots = [pin_slot(RAX), pin_slot(RDX), pin_slot(RBX), pin_slot(RCX)];
    slots.iter().all(|&s| s >= 0).then(|| slots.map(pin_hreg))
}

/// ZF from EQ stored into rflags, through JTT and JTU.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_store_zf_eq(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        a64_cset(b, JTT, A64_EQ as i32);
        a64_ldr(b, 8, JTU, 20, RF_OFF);
        a64_bfi(b, 1, JTU, JTT, 6, 1);
        a64_str(b, 8, JTU, 20, RF_OFF);
    }
}

/// C `offsetof(OcerzCPU, fcw)`.
pub(super) const X87_CTL_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, fcw) as u32;

/// C `offsetof(OcerzCPU, fpr)`.
pub(super) const X87_FPR_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, fpr) as u32;

/// C `offsetof(OcerzCPU, fpr_xm)`.
pub(super) const X87_XM_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, fpr_xm) as u32;

/// C `offsetof(OcerzCPU, fpr_xe)`.
pub(super) const X87_XE_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, fpr_xe) as u32;

/// C `offsetof(OcerzCPU, mxcsr)`.
pub(super) const X87_MXCSR_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, mxcsr) as u32;

/// C `offsetof(OcerzCPU, jit_x87_top0)`.
pub(super) const X87_TOP0_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, jit_x87_top0) as u32;

/// The offset of fpr[p].
const fn x87_fpr_at(p: i32) -> u32 {
    X87_FPR_OFF + 8 * p as u32
}

/// Whether the open run knows the TOP it was opened with.
fn x87_known() -> bool {
    G_X87_LIVE.load(Relaxed) != 0 && G_X87_SPEC.load(Relaxed) >= 0
}

/// What the run knows of the tag of the register at `rel`: 0 unknown, 1 set, 2 clear.
fn x87_tagk(rel: i32) -> i8 {
    // SAFETY: only touched under the JIT lock.
    unsafe { (&*G_X87_TAGK.get())[rel as usize] }
}

/// What the run knows of the image bit of the register at `rel`: 0 unknown, 1 set, 2 clear.
fn x87_xokk(rel: i32) -> i8 {
    // SAFETY: only touched under the JIT lock.
    unsafe { (&*G_X87_XOKK.get())[rel as usize] }
}

/// Notes the tag of the register at `rel`.
fn x87_set_tagk(rel: i32, v: i8) {
    // SAFETY: only touched under the JIT lock.
    unsafe { (&mut *G_X87_TAGK.get())[rel as usize] = v };
}

/// Notes the image bit of the register at `rel`.
fn x87_set_xokk(rel: i32, v: i8) {
    // SAFETY: only touched under the JIT lock.
    unsafe { (&mut *G_X87_XOKK.get())[rel as usize] = v };
}

/// The image bytes of physical rs copied to physical rd; X87Q holds rs's slot and JTT rd's.
///
/// # Safety
///
/// As [`x87_ld`].
unsafe fn x87_copy_image(b: *mut A64Buf, rd: i32, rs: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_ldr_v(b, 8, VX1, X87Q, X87_XM_OFF);
        a64_str_v(b, 8, VX1, JTT, X87_XM_OFF);
        a64_add_reg(b, 1, X87Q, 20, rs, 1);
        a64_add_reg(b, 1, JTT, 20, rd, 1);
        a64_ldr(b, 2, JTU, X87Q, X87_XE_OFF);
        a64_str(b, 2, JTU, JTT, X87_XE_OFF);
    }
}

/// Port of C `x87_arith` (src/jit.c:16560).
///
/// # Safety
///
/// As [`x87_ld_int`], inside an open run.
pub(super) unsafe fn x87_arith(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        // (kind, reversed, pop, integer source)
        let (kind, rev, popit, intform) = match u32::from(x.op) {
            OP_FADD => (XK_ADD, false, false, false),
            OP_FADDP => (XK_ADD, false, true, false),
            OP_FIADD => (XK_ADD, false, false, true),
            OP_FSUB => (XK_SUB, false, false, false),
            OP_FSUBP => (XK_SUB, false, true, false),
            OP_FISUB => (XK_SUB, false, false, true),
            OP_FSUBR => (XK_SUB, true, false, false),
            OP_FSUBRP => (XK_SUB, true, true, false),
            OP_FISUBR => (XK_SUB, true, false, true),
            OP_FMUL => (XK_MUL, false, false, false),
            OP_FMULP => (XK_MUL, false, true, false),
            OP_FIMUL => (XK_MUL, false, false, true),
            OP_FDIV => (XK_DIV, false, false, false),
            OP_FDIVP => (XK_DIV, false, true, false),
            OP_FIDIV => (XK_DIV, false, false, true),
            OP_FDIVR => (XK_DIV, true, false, false),
            OP_FDIVRP => (XK_DIV, true, true, false),
            OP_FIDIVR => (XK_DIV, true, false, true),
            _ => return 0,
        };
        let o = &x.ops[0];
        let mem = u32::from(o.kind) != OPK_ST;
        let mut va = if rev { VX1 } else { VX0 };
        let mut vb = if rev { VX0 } else { VX1 };
        if mem && intform {
            if x87_ld_int(b, insn, X87Q, 1, exit_sites, n_exits) == 0 {
                return 0;
            }
            a64_scvtf(b, 1, 1, vb, X87Q);
        } else if mem && x87_ld_real(b, insn, vb, exit_sites, n_exits) == 0 {
            return 0;
        }
        x87_ld(b);
        let dst = if mem { 0 } else { i32::from(o.reg) };
        let drel = x87_rel(dst);
        // with a known TOP the registers' slots are constant offsets from x20
        let known = x87_known();
        if !known {
            x87_phys(b, X87P, dst);
            x87_slot(b, X87Q, X87P);
        }
        let la = x87_lane_get(b, drel);
        if la >= 0 {
            va = la;
        } else if known {
            a64_ldr_v(b, 8, va, 20, x87_fpr_at(drel));
        } else {
            a64_ldr_v(b, 8, va, X87Q, X87_FPR_OFF);
        }
        if !mem {
            let src = i32::from(x.ops[1].reg);
            let brel = x87_rel(src);
            let lb = x87_lane_get(b, brel);
            if lb >= 0 {
                vb = lb;
            } else if known {
                a64_ldr_v(b, 8, vb, 20, x87_fpr_at(brel));
            } else {
                x87_phys(b, JT0, src);
                x87_slot(b, JT0, JT0);
                a64_ldr_v(b, 8, vb, JT0, X87_FPR_OFF);
            }
        }
        let (r0, r1) = if rev { (vb, va) } else { (va, vb) };
        match kind {
            XK_ADD => a64_fadd_s(b, 1, VX2, r0, r1),
            XK_SUB => a64_fsub_s(b, 1, VX2, r0, r1),
            XK_MUL => a64_fmul_s(b, 1, VX2, r0, r1),
            _ => a64_fdiv_s(b, 1, VX2, r0, r1),
        }
        G_X87_FR0.store(r0, Relaxed);
        G_X87_FR1.store(r1, Relaxed);
        x87_result(b, kind);
        G_X87_FR0.store(VX0, Relaxed);
        G_X87_FR1.store(VX1, Relaxed);
        if known {
            a64_str_v(b, 8, VX2, 20, x87_fpr_at(drel));
        } else {
            a64_str_v(b, 8, VX2, X87Q, X87_FPR_OFF);
        }
        x87_lane_put(b, drel, VX2);
        x87_tag(b, X87P, JT0, x87_rel(dst), 0);
        if popit {
            x87_pop(b);
        }
        x87_st(b);
    }
    1
}

/// Port of C `x87_compare` (src/jit.c:16642).
///
/// # Safety
///
/// As [`x87_arith`].
pub(super) unsafe fn x87_compare(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let op = u32::from(x.op);
        let o = &x.ops[0];
        let mem = x.nops == 1 && u32::from(o.kind) == OPK_MEM;
        let fcomi = matches!(op, OP_FCOMI | OP_FCOMIP | OP_FUCOMI | OP_FUCOMIP);
        let pops = match op {
            OP_FCOMPP | OP_FUCOMPP => 2,
            OP_FCOMP | OP_FUCOMP | OP_FICOMP | OP_FCOMIP | OP_FUCOMIP => 1,
            _ => 0,
        };
        if mem && (op == OP_FICOM || op == OP_FICOMP) {
            if x87_ld_int(b, insn, X87Q, 1, exit_sites, n_exits) == 0 {
                return 0;
            }
            a64_scvtf(b, 1, 1, VX1, X87Q);
        } else if mem && x87_ld_real(b, insn, VX1, exit_sites, n_exits) == 0 {
            return 0;
        }
        x87_ld(b);
        let mut c0 = x87_lane_get(b, x87_rel(0));
        if c0 < 0 {
            c0 = VX0;
            x87_top(b, X87P);
            x87_slot(b, X87Q, X87P);
            a64_ldr_v(b, 8, VX0, X87Q, X87_FPR_OFF);
        }
        if op == OP_FTST {
            a64_fcmp_zero(b, 1, c0);
        } else {
            let mut c1 = VX1;
            if !mem {
                let i = match x.nops {
                    2 => i32::from(x.ops[1].reg),
                    1 => i32::from(o.reg),
                    _ => 1,
                };
                c1 = x87_lane_get(b, x87_rel(i));
                if c1 < 0 {
                    c1 = VX1;
                    x87_phys(b, JT0, i);
                    x87_slot(b, JT0, JT0);
                    a64_ldr_v(b, 8, VX1, JT0, X87_FPR_OFF);
                }
            }
            a64_fcmp(b, 1, c0, c1);
        }
        x87_slow_if(b, A64_VS as i32);
        if fcomi {
            if need != 0 {
                a64_cset(b, JTT, A64_MI as i32);
                a64_cset(b, JTU, A64_EQ as i32);
                if G_DEFER.load(Relaxed) != 0 {
                    a64_str(b, 4, A64_ZR as i32, 20, CC_OP_OFF);
                }
                a64_ldr(b, 8, JT0, 20, RF_OFF);
                a64_mov_imm64(b, X87Q, !JIT_ARITH_FLAGS);
                a64_and_reg(b, 1, JT0, JT0, X87Q, 0);
                a64_orr_reg(b, 1, JT0, JT0, JTT, 0);
                a64_orr_reg(b, 1, JT0, JT0, JTU, 6);
                a64_str(b, 8, JT0, 20, RF_OFF);
            }
            x87_clear_c1(b);
            G_X87_NZCV.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
        } else {
            a64_cset(b, JTT, A64_MI as i32);
            a64_cset(b, JTU, A64_EQ as i32);
            a64_try_and_imm(b, 1, X87S, X87S, !(7u64 << 24));
            a64_try_and_imm(b, 1, X87S, X87S, !XS_C3);
            G_X87_C1K.store(G_X87_LIVE.load(Relaxed) as i8, Relaxed);
            a64_orr_reg(b, 1, X87S, X87S, JTT, 24);
            a64_orr_reg(b, 1, X87S, X87S, JTU, 30);
        }
        for _ in 0..pops {
            x87_pop(b);
        }
        x87_st(b);
    }
    1
}

/// X87Q = the value in VX0 converted to an integer in the rounding mode of RC, bits 10-11 of the control word in
/// X87S: nearest, down, up, chop.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn x87_cvt_rc(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        let hi = a64_label(b);
        a64_tbnz(b, X87S, 11, 0);
        let dn = a64_label(b);
        a64_tbnz(b, X87S, 10, 0);
        a64_fcvtns(b, 1, 1, X87Q, VX0);
        let j1 = a64_label(b);
        a64_b(b, 0);
        a64_patch_tbz(dn, a64_label(b));
        a64_fcvtms(b, 1, 1, X87Q, VX0);
        let j2 = a64_label(b);
        a64_b(b, 0);
        a64_patch_tbz(hi, a64_label(b));
        let ch = a64_label(b);
        a64_tbnz(b, X87S, 10, 0);
        a64_fcvtps(b, 1, 1, X87Q, VX0);
        let j3 = a64_label(b);
        a64_b(b, 0);
        a64_patch_tbz(ch, a64_label(b));
        a64_fcvtzs(b, 1, 1, X87Q, VX0);
        a64_patch_b(j1, a64_label(b));
        a64_patch_b(j2, a64_label(b));
        a64_patch_b(j3, a64_label(b));
    }
}

/// Port of C `x87_fist` (src/jit.c:16731): FIST, FISTP and FISTTP; a courier FISTP stores the integer the preceding
/// FILD qword imaged.
///
/// # Safety
///
/// As [`x87_arith`].
pub(super) unsafe fn x87_fist(
    b: *mut A64Buf,
    insn: *const X86Insn,
    courier: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_FIST, OP_FISTTP};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let op = u32::from(x.op);
        let size = x.ops[0].size;
        let popit = op != OP_FIST;
        let mut c1_set = false;
        x87_ld(b);
        x87_top(b, X87P);
        if courier != 0 || op == OP_FISTTP {
            c1_set = !(G_X87_LIVE.load(Relaxed) != 0 && G_X87_C1K.load(Relaxed) != 0);
            x87_clear_c1(b);
        }
        if courier != 0 {
            x87_slot(b, X87Q, X87P);
            a64_ldr(b, 8, JTT, X87Q, X87_XM_OFF);
            a64_add_reg(b, 1, X87Q, 20, X87P, 1);
            a64_ldr(b, 2, JTU, X87Q, X87_XE_OFF);
            a64_try_and_imm(b, 0, JT0, JTU, 0x7fff);
            a64_movz(b, X87Q, 16383 + 63, 0);
            a64_sub_reg(b, 0, JT0, X87Q, JT0, 0);
            a64_lsrv(b, 1, JTT, JTT, JT0);
            a64_try_ands_imm(b, 0, A64_ZR as i32, JTU, 0x8000);
            a64_csneg(b, 1, X87Q, JTT, JTT, A64_EQ as i32);
        } else {
            if G_X87_LIVE.load(Relaxed) == 0 || x87_xokk(x87_rel(0)) != 2 {
                a64_lsrv(b, 1, JTT, X87S, X87P);
                a64_try_ands_imm(b, 1, A64_ZR as i32, JTT, 1 << XS_XOK);
                x87_slow_if(b, A64_NE as i32);
            }
            x87_slot(b, X87Q, X87P);
            x87_lane_read(b, VX0, x87_rel(0), X87Q);
            a64_fcmp(b, 1, VX0, VX0);
            x87_slow_if(b, A64_VS as i32);
            if op == OP_FISTTP {
                a64_fcvtzs(b, 1, 1, X87Q, VX0);
            } else if G_X87_RC_NEAR.load(Relaxed) != 0 {
                a64_fcvtns(b, 1, 1, X87Q, VX0);
            } else {
                x87_cvt_rc(b);
            }
            if size == 8 {
                a64_adds_imm(b, 1, A64_ZR as i32, X87Q, 1);
                x87_slow_if(b, A64_VS as i32);
                a64_subs_imm(b, 1, A64_ZR as i32, X87Q, 1);
                x87_slow_if(b, A64_VS as i32);
            } else {
                if size == 2 {
                    a64_sxth(b, 1, JTT, X87Q);
                } else {
                    a64_sxtw(b, JTT, X87Q);
                }
                a64_subs_reg(b, 1, A64_ZR as i32, JTT, X87Q, 0);
                x87_slow_if(b, A64_NE as i32);
            }
            // C1: the result differs from the truncated value, so it rounded away from zero
            if op != OP_FISTTP {
                a64_fcvtzs(b, 1, 1, JTT, VX0);
                a64_subs_reg(b, 1, A64_ZR as i32, X87Q, JTT, 0);
                a64_cset(b, JTU, A64_NE as i32);
                a64_bfi(b, 1, X87S, JTU, 25, 1);
                G_X87_C1K.store(0, Relaxed);
                c1_set = true;
            }
            a64_scvtf(b, 1, 1, VX1, X87Q);
            a64_fcmp(b, 1, VX1, VX0);
            x87_frag_if(b, A64_NE as i32, XF_SETPE, 0);
            x87_frag_land(b);
        }
        if x87_st_mem(b, insn, 0, X87Q, exit_sites, n_exits) == 0 {
            return 0;
        }
        if popit {
            x87_pop(b);
            x87_st(b);
        } else if c1_set {
            x87_st(b);
        }
    }
    1
}

/// Port of C `x87_fcmov_cond` (src/jit.c:16834): an fcmovcc condition after an ordered fcmp: `A64_AL` moves always,
/// `A64_NV` never.
pub(super) fn x87_fcmov_cond(cc: u32) -> i32 {
    use crate::decode::*;
    (match cc {
        CC_B => A64_MI,
        CC_AE => A64_CS,
        CC_E => A64_EQ,
        CC_NE => A64_NE,
        CC_BE => A64_LS,
        CC_A => A64_HI,
        CC_P => A64_NV,
        _ => A64_AL,
    }) as i32
}

/// The images of the two registers of an fxch, and their image bits and tags, exchanged.  X87P and JT0 hold their
/// physical numbers, `ra` and `rc` what the run calls them.
///
/// # Safety
///
/// As [`x87_ld`].
unsafe fn x87_fxch_images(b: *mut A64Buf, ra: i32, rc: i32) {
    // The images' bytes swap only when one of the two is valid, and the bits flip only when they differ: decided here
    // when the run knows both, at run time otherwise.
    let live = G_X87_LIVE.load(Relaxed) != 0;
    let xa = if live { x87_xokk(ra) } else { 0 };
    let xc = if live { x87_xokk(rc) } else { 0 };
    let known = xa != 0 && xc != 0;
    let any_img = xa == 1 || xc == 1;
    // SAFETY: per the contract.
    unsafe {
        let mut noimg = core::ptr::null_mut();
        if !known {
            a64_lsrv(b, 1, X87Q, X87S, X87P);
            a64_lsrv(b, 1, JTT, X87S, JT0);
            a64_orr_reg(b, 1, X87Q, X87Q, JTT, 0);
            noimg = a64_label(b);
            a64_tbz(b, X87Q, XS_XOK, 0);
        }
        if !known || any_img {
            x87_slot(b, X87Q, X87P);
            x87_slot(b, JTT, JT0);
            a64_ldr_v(b, 8, VX2, X87Q, X87_XM_OFF);
            a64_ldr_v(b, 8, VX3, JTT, X87_XM_OFF);
            a64_str_v(b, 8, VX3, X87Q, X87_XM_OFF);
            a64_str_v(b, 8, VX2, JTT, X87_XM_OFF);
            a64_add_reg(b, 1, X87Q, 20, X87P, 1);
            a64_add_reg(b, 1, JTT, 20, JT0, 1);
            a64_ldr(b, 2, JTU, X87Q, X87_XE_OFF);
            a64_ldr(b, 2, X87P, JTT, X87_XE_OFF);
            a64_str(b, 2, X87P, X87Q, X87_XE_OFF);
            a64_str(b, 2, JTU, JTT, X87_XE_OFF);
            x87_top(b, X87P);
        }
        if !noimg.is_null() {
            a64_patch_tbz(noimg, a64_label(b));
        }
        if !known {
            a64_lsrv(b, 1, JTU, X87S, X87P);
            a64_lsrv(b, 1, JTT, X87S, JT0);
            a64_eor_reg(b, 1, JTU, JTU, JTT, 0);
            a64_ubfx(b, 1, JTU, JTU, XS_XOK, 1);
            a64_lslv(b, 0, JTT, JTU, X87P);
            a64_lslv(b, 0, JTU, JTU, JT0);
            a64_orr_reg(b, 0, JTU, JTU, JTT, 0);
            a64_eor_reg(b, 1, X87S, X87S, JTU, XS_XOK);
        } else if xa != xc {
            x87_bit(b, JTT, X87P);
            x87_bit(b, JTU, JT0);
            a64_orr_reg(b, 0, JTU, JTU, JTT, 0);
            a64_eor_reg(b, 1, X87S, X87S, JTU, XS_XOK);
        }
        if !live || x87_tagk(ra) != 1 {
            x87_bit(b, JTT, X87P);
            a64_orr_reg(b, 1, X87S, X87S, JTT, 32);
        }
        if !live || x87_tagk(rc) != 1 {
            x87_bit(b, JTU, JT0);
            a64_orr_reg(b, 1, X87S, X87S, JTU, 32);
        }
    }
    if live {
        x87_set_xokk(ra, xc);
        x87_set_xokk(rc, xa);
        x87_set_tagk(ra, 1);
        x87_set_tagk(rc, 1);
    }
}

/// fxch ST(i), i not 0.
///
/// # Safety
///
/// As [`x87_ld`].
unsafe fn x87_fxch(b: *mut A64Buf, i: i32) {
    // SAFETY: per the contract.
    unsafe {
        x87_top(b, X87P);
        x87_phys(b, JT0, i);
        x87_slot(b, X87Q, X87P);
        x87_slot(b, JTT, JT0);
        let xl0 = x87_lane_get(b, x87_rel(0));
        let xl1 = x87_lane_get(b, x87_rel(i));
        if xl0 >= 0 && xl1 >= 0 {
            // the two lanes trade roles; memory takes both values
            a64_str_v(b, 8, xl1, X87Q, X87_FPR_OFF);
            a64_str_v(b, 8, xl0, JTT, X87_FPR_OFF);
            let lanes = &mut *G_X87_LANE.get();
            lanes[x87_rel(0) as usize] = xl1 as i8;
            lanes[x87_rel(i) as usize] = xl0 as i8;
        } else {
            a64_ldr_v(b, 8, VX0, X87Q, X87_FPR_OFF);
            a64_ldr_v(b, 8, VX1, JTT, X87_FPR_OFF);
            a64_str_v(b, 8, VX1, X87Q, X87_FPR_OFF);
            a64_str_v(b, 8, VX0, JTT, X87_FPR_OFF);
        }
        x87_fxch_images(b, x87_rel(0), x87_rel(i));
    }
}

/// fcmovcc ST(0), ST(i).
///
/// # Safety
///
/// As [`x87_ld`], `insn` the instruction being translated.
unsafe fn x87_fcmov(b: *mut A64Buf, insn: *const X86Insn) {
    // SAFETY: per the contract.
    unsafe {
        let i = i32::from((*insn).ops[1].reg);
        let cc = u32::from((*insn).cc);
        if i == 0 {
            return;
        }
        let mut skip = core::ptr::null_mut();
        x87_lane_get(b, x87_rel(0));
        x87_lane_get(b, x87_rel(i));
        let nzcv_live = G_X87_NZCV_LIVE.load(Relaxed) != 0;
        if nzcv_live {
            let cond = x87_fcmov_cond(cc);
            // Never or always moving is what the fast compare's ordered result makes of the condition; the run's slow
            // path, which the unordered case takes, may decide otherwise, so ST(0) is not known after it.
            if cond == A64_NV as i32 {
                if G_X87_LIVE.load(Relaxed) != 0 {
                    x87_set_tagk(x87_rel(0), 0);
                    x87_set_xokk(x87_rel(0), 0);
                }
                return;
            }
            if cond == A64_AL as i32 {
                G_X87_FCMOV_STATIC.store(1, Relaxed);
            } else {
                skip = a64_label(b);
                a64_bcond(b, a64_inv(cond), 0);
            }
        } else {
            emit_cc_predicate(b, cc);
            a64_cset(b, X87Q, A64_NE as i32);
            x87_reload(b);
            skip = a64_label(b);
            a64_cbz(b, 0, X87Q, 0);
        }
        x87_ld(b);
        x87_top(b, X87P);
        x87_phys(b, JT0, i);
        let tk = *G_X87_TAGK.get();
        let xk = *G_X87_XOKK.get();
        x87_copy(b, X87P, JT0, x87_rel(0), x87_rel(i));
        if !skip.is_null() {
            // only what holds whether or not the move happened is still known
            for k in 0..8 {
                if tk[k as usize] != x87_tagk(k) {
                    x87_set_tagk(k, 0);
                }
                if xk[k as usize] != x87_xokk(k) {
                    x87_set_xokk(k, 0);
                }
            }
        }
        x87_st(b);
        if !skip.is_null() {
            if nzcv_live {
                a64_patch_bcond(skip, a64_label(b));
            } else {
                a64_patch_cbz(skip, a64_label(b));
            }
        }
        if G_X87_FCMOV_STATIC.load(Relaxed) != 0 && G_X87_LIVE.load(Relaxed) != 0 {
            x87_set_tagk(x87_rel(0), 0);
            x87_set_xokk(x87_rel(0), 0);
        }
        G_X87_FCMOV_STATIC.store(0, Relaxed);
    }
}

/// Port of C `emit_x87_one` (src/jit.c:16848): one x87 instruction inside its run.
///
/// # Safety
///
/// As [`x87_arith`].
pub(super) unsafe fn emit_x87_one(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::RAX;
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let o = &x.ops[0];
        let op = u32::from(x.op);
        let st = x.nops >= 1 && u32::from(o.kind) == OPK_ST;
        let reg = i32::from(o.reg);
        match op {
            OP_FLD => {
                if st {
                    x87_ld(b);
                    if reg == 7 {
                        x87_newtop(b, X87P);
                        x87_tag(b, X87P, JT0, x87_rel(-1), 0);
                    } else {
                        x87_phys(b, JT0, reg);
                        x87_newtop(b, X87P);
                        x87_copy(b, X87P, JT0, x87_rel(-1), x87_rel(reg));
                    }
                    a64_bfi(b, 1, X87S, X87P, 40, 8);
                    G_X87_DELTA.fetch_sub(1, Relaxed);
                    x87_st(b);
                    return 1;
                }
                if x87_ld_real(b, insn, VX0, exit_sites, n_exits) == 0 {
                    return 0;
                }
                a64_fcmp(b, 1, VX0, VX0);
                x87_slow_if(b, A64_VS as i32);
                x87_ld(b);
                x87_push(b, VX0, 0, 0, 0);
                1
            }
            OP_FST | OP_FSTP => {
                x87_ld(b);
                if st {
                    if reg != 0 {
                        x87_phys(b, X87P, reg);
                        x87_top(b, JT0);
                        x87_copy(b, X87P, JT0, x87_rel(reg), x87_rel(0));
                    }
                    if op == OP_FSTP {
                        x87_pop(b);
                    }
                    if reg != 0 || op == OP_FSTP {
                        x87_st(b);
                    }
                    return 1;
                }
                x87_top(b, X87P);
                x87_slot(b, X87Q, X87P);
                x87_lane_read(b, VX0, x87_rel(0), X87Q);
                if o.size == 4 {
                    a64_fcvt_d2s(b, VX1, VX0);
                    a64_fcvt_s2d(b, VX2, VX1);
                    a64_fcmp(b, 1, VX2, VX0);
                    x87_frag_if(b, A64_NE as i32, XF_ST32, 0);
                    x87_frag_land(b);
                    if x87_st_mem(b, insn, 1, VX1, exit_sites, n_exits) == 0 {
                        return 0;
                    }
                } else {
                    a64_fcmp(b, 1, VX0, VX0);
                    x87_slow_if(b, A64_VS as i32);
                    if x87_st_mem(b, insn, 1, VX0, exit_sites, n_exits) == 0 {
                        return 0;
                    }
                }
                if op == OP_FSTP {
                    x87_pop(b);
                    x87_st(b);
                }
                1
            }
            OP_FILD => {
                if x87_ld_int(b, insn, X87Q, 1, exit_sites, n_exits) == 0 {
                    return 0;
                }
                a64_scvtf(b, 1, 1, VX0, X87Q);
                x87_int_image(b, X87Q, JTT, JTU, JT0);
                x87_ld(b);
                x87_push(b, VX0, 1, JTT, JTU);
                1
            }
            OP_FIST | OP_FISTP | OP_FISTTP => {
                let i = G_CUR_INSN_IDX.load(Relaxed);
                let cur = G_X87_CUR.load(Relaxed) as usize;
                let mut courier = op == OP_FISTP && o.size == 8 && i > i32::from((&*G_X87_RUN.get())[cur].first);
                if courier {
                    let prev = &*G_CUR_INSNS.load(Relaxed).add(i as usize - 1);
                    courier = u32::from(prev.op) == OP_FILD && prev.ops[0].size == 8;
                }
                x87_fist(b, insn, i32::from(courier), exit_sites, n_exits)
            }
            OP_FLDZ | OP_FLD1 | OP_FLDPI | OP_FLDL2E | OP_FLDL2T | OP_FLDLG2 | OP_FLDLN2 => {
                let (mant, se): (u64, u32) = match op {
                    OP_FLDZ => (0, 0),
                    OP_FLD1 => (1 << 63, 0x3fff),
                    OP_FLDPI => (0xc90f_daa2_2168_c235, 0x4000),
                    OP_FLDL2E => (0xb8aa_3b29_5c17_f0bc, 0x3fff),
                    OP_FLDL2T => (0xd49a_784b_cd1b_8afe, 0x4000),
                    OP_FLDLG2 => (0x9a20_9a84_fbcf_f799, 0x3ffd),
                    _ => (0xb172_17f7_d1cf_79ac, 0x3ffe),
                };
                a64_mov_imm64(b, JTT, crate::x87::x87_f80_dbits(mant, se));
                a64_fmov_v_from_x(b, 1, VX0, JTT);
                a64_mov_imm64(b, JTT, mant);
                a64_movz(b, JTU, se as u16, 0);
                x87_ld(b);
                x87_push(b, VX0, 1, JTT, JTU);
                1
            }
            OP_FADD | OP_FADDP | OP_FIADD | OP_FSUB | OP_FSUBP | OP_FISUB | OP_FSUBR | OP_FSUBRP | OP_FISUBR
            | OP_FMUL | OP_FMULP | OP_FIMUL | OP_FDIV | OP_FDIVP | OP_FIDIV | OP_FDIVR | OP_FDIVRP | OP_FIDIVR => {
                x87_arith(b, insn, exit_sites, n_exits)
            }
            OP_FSQRT | OP_FRNDINT => {
                x87_ld(b);
                x87_top(b, X87P);
                x87_slot(b, X87Q, X87P);
                x87_lane_read(b, VX0, x87_rel(0), X87Q);
                if op == OP_FSQRT {
                    a64_fsqrt_s(b, 1, VX2, VX0);
                    x87_result(b, XK_SQRT);
                } else {
                    a64_frint_s(b, 1, 0, VX2, VX0);
                    a64_fcmp(b, 1, VX2, VX0);
                    x87_slow_if(b, A64_VS as i32);
                    x87_frag_if(b, A64_NE as i32, XF_SETPE, 0);
                    x87_frag_land(b);
                }
                a64_str_v(b, 8, VX2, X87Q, X87_FPR_OFF);
                x87_lane_put(b, x87_rel(0), VX2);
                x87_tag(b, X87P, JT0, x87_rel(0), 0);
                x87_st(b);
                1
            }
            OP_FCHS | OP_FABS => {
                x87_ld(b);
                x87_top(b, X87P);
                x87_slot(b, X87Q, X87P);
                a64_ldr(b, 8, JTT, X87Q, X87_FPR_OFF);
                if op == OP_FCHS {
                    a64_try_eor_imm(b, 1, JTT, JTT, 1 << 63);
                } else {
                    a64_try_and_imm(b, 1, JTT, JTT, !(1u64 << 63));
                }
                a64_str(b, 8, JTT, X87Q, X87_FPR_OFF);
                if x87_lane_of(x87_rel(0)) >= 0 {
                    a64_fmov_v_from_x(b, 1, VX0, JTT);
                    x87_lane_put(b, x87_rel(0), VX0);
                }
                x87_tag(b, X87P, JT0, x87_rel(0), 0);
                x87_clear_c1(b);
                x87_st(b);
                1
            }
            OP_FXCH => {
                x87_ld(b);
                if reg != 0 {
                    x87_fxch(b, reg);
                }
                x87_clear_c1(b);
                x87_st(b);
                1
            }
            OP_FCOM | OP_FCOMP | OP_FCOMPP | OP_FUCOM | OP_FUCOMP | OP_FUCOMPP | OP_FICOM | OP_FICOMP | OP_FTST
            | OP_FCOMI | OP_FCOMIP | OP_FUCOMI | OP_FUCOMIP => x87_compare(b, insn, need, exit_sites, n_exits),
            OP_FCMOVCC => {
                x87_fcmov(b, insn);
                1
            }
            OP_FNSTSW => {
                x87_ld(b);
                a64_ubfx(b, 1, X87Q, X87S, 16, 16);
                x87_top(b, JTT);
                a64_bfi(b, 0, X87Q, JTT, 11, 3);
                if u32::from(o.kind) == OPK_MEM {
                    return x87_st_mem(b, insn, 0, X87Q, exit_sites, n_exits);
                }
                let s = pin_slot(RAX);
                if s >= 0 {
                    a64_bfi(b, 1, pin_hreg(s), X87Q, 0, 16);
                } else {
                    emit_gpr_rd(b, 1, JT0, RAX);
                    a64_bfi(b, 1, JT0, X87Q, 0, 16);
                    emit_gpr_wr(b, JT0, RAX);
                    x87_reload(b);
                }
                1
            }
            OP_FNSTCW => {
                x87_ld(b);
                x87_st_mem(b, insn, 0, X87S, exit_sites, n_exits)
            }
            OP_FLDCW => {
                if x87_ld_int(b, insn, X87Q, 0, exit_sites, n_exits) == 0 {
                    return 0;
                }
                a64_try_orr_imm(b, 0, X87Q, X87Q, 0x40);
                x87_ld(b);
                a64_bfi(b, 1, X87S, X87Q, 0, 16);
                x87_st(b);
                1
            }
            OP_FNINIT => {
                x87_ld(b);
                a64_try_and_imm(b, 1, X87S, X87S, 0xffff_0000_0000_0000);
                a64_movz(b, X87Q, 0x037f, 0);
                a64_orr_reg(b, 1, X87S, X87S, X87Q, 0);
                x87_st(b);
                // TOP is 0 and every register empty; the image bits stay, whatever the run knew of them
                x87_know_reset();
                if x87_known() {
                    G_X87_DELTA.store(-G_X87_SPEC.load(Relaxed), Relaxed);
                    for rel in 0..8 {
                        x87_set_tagk(rel, 2);
                    }
                }
                1
            }
            OP_FNCLEX => {
                x87_ld(b);
                a64_try_and_imm(b, 1, X87S, X87S, !(0xffu64 << 16));
                a64_try_and_imm(b, 1, X87S, X87S, !(1u64 << 31));
                x87_st(b);
                1
            }
            OP_FWAIT => 1,
            OP_FFREE | OP_FFREEP => {
                x87_ld(b);
                x87_phys(b, X87P, reg);
                if G_X87_LIVE.load(Relaxed) == 0 || x87_tagk(x87_rel(reg)) != 2 {
                    x87_bit(b, JT0, X87P);
                    a64_bic_reg(b, 1, X87S, X87S, JT0, 32);
                }
                if G_X87_LIVE.load(Relaxed) != 0 {
                    x87_set_tagk(x87_rel(reg), 2);
                }
                if op == OP_FFREEP {
                    x87_pop(b);
                }
                x87_st(b);
                1
            }
            OP_FINCSTP | OP_FDECSTP => {
                x87_ld(b);
                if op == OP_FINCSTP {
                    x87_phys(b, X87P, 1);
                } else {
                    x87_newtop(b, X87P);
                }
                a64_bfi(b, 1, X87S, X87P, 40, 8);
                G_X87_DELTA.fetch_add(if op == OP_FINCSTP { 1 } else { -1 }, Relaxed);
                x87_clear_c1(b);
                x87_st(b);
                1
            }
            _ => 0,
        }
    }
}

/// Port of C `x87_run_open` (src/jit.c:17180): opens the run that starts at the current instruction: its extent, its
/// guard.
///
/// # Safety
///
/// As [`x87_ld`].
pub(super) unsafe fn x87_run_open(b: *mut A64Buf, idx: i32) -> i32 {
    if G_N_X87_RUN.load(Relaxed) >= X87_RUN_MAX
        || G_N_X87_SITE.load(Relaxed) + 2 > X87_SITE_MAX
        || G_N_X87_FRAG.load(Relaxed) + 1 > X87_FRAG_MAX
    {
        return 0;
    }
    let blk = G_CUR_BLK.load(Relaxed);
    let insns = G_CUR_INSNS.load(Relaxed);
    // SAFETY: per the contract; the block being translated and its instructions are live.
    unsafe {
        if blk.is_null() || (*blk).insns != insns || G_KEEP.load(Relaxed).is_null() || idx >= G_KEEP_N.load(Relaxed) {
            return 0;
        }
        let mut last = idx;
        let mut need = 0;
        for j in idx..G_CUR_INSNS_N.load(Relaxed) {
            let f = x87_run_flags(insns.add(j as usize));
            if f == 0 {
                break;
            }
            need |= f;
            last = j;
            if f & X87R_END != 0 {
                break;
            }
        }
        if (*G_SCPEND.get()).valid != 0 {
            scalar_pend_flush(b);
        }
        let n = G_N_X87_RUN.load(Relaxed);
        let r = &mut (&mut *G_X87_RUN.get())[n as usize];
        r.first = idx as i16;
        r.last = last as i16;
        r.back = core::ptr::null_mut();
        r.l0 = *G_L0.get();
        r.l0_dbl = *G_L0_DBL.get();
        r.l0_dirty = G_L0_DIRTY.load(Relaxed);
        r.yc_dirty = G_YC_DIRTY.load(Relaxed);
        G_X87_CUR.store(n, Relaxed);
        G_N_X87_RUN.store(n + 1, Relaxed);
        G_X87_FRAG_OPEN.store(G_N_X87_FRAG.load(Relaxed), Relaxed);
        if need & X87R_MXCSR != 0 {
            a64_ldr(b, 4, JT0, 20, X87_MXCSR_OFF);
            a64_try_ands_imm(b, 0, A64_ZR as i32, JT0, 0x6000);
            x87_slow_if(b, A64_NE as i32);
        }
        let nolive = cached!(bool, env_set!(c"OCERZ_NO_X87_LIVE"));
        G_X87_LIVE.store(0, Relaxed);
        G_X87_DELTA.store(0, Relaxed);
        G_X87_SPEC.store(-1, Relaxed);
        if nolive {
            G_X87_LV.store(0, Relaxed);
        }
        let btop = G_X87_BTOP.load(Relaxed);
        if !nolive && btop >= 0 && !env_set!(c"OCERZ_NO_X87_TOPSPEC") {
            a64_ldr(b, 8, X87S, 20, X87_CTL_OFF);
            a64_ubfx(b, 1, JT0, X87S, 40, 3);
            a64_subs_imm(b, 0, A64_ZR as i32, JT0, btop as u32);
            x87_slow_if(b, A64_NE as i32);
            G_X87_SPEC.store(btop, Relaxed);
            G_X87_LIVE.store(1, Relaxed);
        } else if !nolive {
            G_X87_LV.store(0, Relaxed);
            a64_ldr(b, 8, X87S, 20, X87_CTL_OFF);
            a64_ubfx(b, 1, JT0, X87S, 40, 3);
            a64_ldr(b, 2, JTT, 20, X87_TOP0_OFF);
            a64_subs_reg(b, 0, A64_ZR as i32, JT0, JTT, 0);
            x87_frag_if(b, A64_NE as i32, XF_TOP0, 0);
            x87_frag_land(b);
            G_X87_LIVE.store(1, Relaxed);
        }
        let carry =
            G_X87_SPEC.load(Relaxed) >= 0 && G_X87_KCARRY.load(Relaxed) != 0 && !env_set!(c"OCERZ_NO_X87_KCARRY");
        if !carry {
            x87_know_reset();
        }
        G_X87_C1K.store(0, Relaxed);
        G_X87_RC_NEAR.store(i32::from(need & X87R_FCW != 0), Relaxed);
        let live = G_X87_LIVE.load(Relaxed) != 0;
        if need & X87R_FCW != 0 {
            if !live {
                a64_ldr(b, 2, JT0, 20, X87_CTL_OFF);
            }
            a64_try_ands_imm(b, 0, A64_ZR as i32, if live { X87S } else { JT0 }, 0xc00);
            x87_slow_if(b, A64_NE as i32);
        }
        G_X87_ST_MARK.store(if live { (*b).p } else { core::ptr::null_mut() }, Relaxed);
    }
    1
}

/// Port of C `emit_x87` (src/jit.c:17280): an x87 instruction, inline, opening and closing the run around it; 0 when
/// it has no inline form.
///
/// # Safety
///
/// As [`x87_ld_int`].
pub(super) unsafe fn emit_x87(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    let idx = G_CUR_INSN_IDX.load(Relaxed);
    let insns = G_CUR_INSNS.load(Relaxed).cast_const();
    // SAFETY: per the contract.
    unsafe {
        if x87_inline_ok(insn) == 0
            || insns.is_null()
            || idx < 0
            || idx >= G_CUR_INSNS_N.load(Relaxed)
            || insn != insns.add(idx as usize)
        {
            return 0;
        }
        let cur = G_X87_CUR.load(Relaxed);
        let inside = cur >= 0 && {
            let r = &(&*G_X87_RUN.get())[cur as usize];
            idx >= i32::from(r.first) && idx <= i32::from(r.last)
        };
        if !inside {
            G_X87_CUR.store(-1, Relaxed);
            G_X87_LIVE.store(0, Relaxed);
            if x87_run_open(b, idx) == 0 {
                return 0;
            }
        }
        let run = G_X87_CUR.load(Relaxed) as usize;
        let first = i32::from((&*G_X87_RUN.get())[run].first);
        G_X87_NZCV_LIVE.store(i32::from(G_X87_NZCV.load(Relaxed) == idx - 1 && idx > first), Relaxed);
        G_X87_NZCV.store(-1, Relaxed);
        let ok = G_N_X87_SITE.load(Relaxed) + 16 <= X87_SITE_MAX
            && G_N_X87_FRAG.load(Relaxed) + 4 <= X87_FRAG_MAX
            && emit_x87_one(b, insn, need, exit_sites, n_exits) != 0;
        x87_frag_land(b);
        // An out-of-line tail lands here, and the run's exits at its end, past code that may have set the address
        // caches.
        ea_cache_reset();
        let r = &mut (&mut *G_X87_RUN.get())[run];
        if !ok {
            emit_slowcall(b, insn, exit_sites, n_exits);
            r.last = idx as i16;
            G_X87_LV.store(0, Relaxed);
            G_X87_SPEC_CUT.store(1, Relaxed);
        }
        if idx == i32::from(r.last) {
            let known = x87_known();
            let delta = G_X87_DELTA.load(Relaxed);
            let top = (G_X87_SPEC.load(Relaxed) + delta) & 7;
            let live = G_X87_LIVE.load(Relaxed) != 0;
            r.top_end = if known { top as i8 } else { -1 };
            G_X87_KCARRY.store(i32::from(known && G_X87_SPEC_CUT.load(Relaxed) == 0), Relaxed);
            G_X87_SPEC_CUT.store(0, Relaxed);
            r.lv_end = G_X87_LV.load(Relaxed);
            r.lmap = *G_X87_LANE.get();
            if known {
                G_X87_BTOP.store(top, Relaxed);
                a64_movz(b, JT0, top as u16, 0);
                a64_str(b, 2, JT0, 20, X87_TOP0_OFF);
            } else if live && delta & 7 != 0 {
                a64_ldr(b, 2, JT0, 20, X87_TOP0_OFF);
                a64_add_imm(b, 0, JT0, JT0, (delta & 7) as u32);
                a64_try_and_imm(b, 0, JT0, JT0, 7);
                a64_str(b, 2, JT0, 20, X87_TOP0_OFF);
            }
            if G_X87_SPEC.load(Relaxed) < 0 {
                G_X87_BTOP.store(-1, Relaxed);
            }
            G_X87_SPEC.store(-1, Relaxed);
            r.back = a64_label(b);
            G_X87_CUR.store(-1, Relaxed);
            G_X87_LIVE.store(0, Relaxed);
        }
    }
    1
}
