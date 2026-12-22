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

use crate::a64emit::*;
use crate::cpu::Cpu;
use crate::decode::X86Insn;
use crate::decode::X86Operand;
use crate::vm::Vm;

/// Port of C `m32_inline_ok` (src/jit.c:17277): whether a 32-bit instruction has an inline form.
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn m32_inline_ok(insn: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.addrsize != 4 {
            return 0;
        }
        if x87_inline_ok(insn) != 0 {
            return 1;
        }
        let ok = match u32::from(x.op) {
            OP_NOP | OP_PAUSE | OP_PREFETCH | OP_CLFLUSH | OP_MOV | OP_MOVZX | OP_MOVSX | OP_ADD | OP_SUB | OP_CMP
            | OP_AND | OP_OR | OP_XOR | OP_TEST | OP_ADC | OP_SBB | OP_INC | OP_DEC | OP_NOT | OP_NEG | OP_SHL
            | OP_SHR | OP_SAR | OP_ROL | OP_ROR | OP_SHLD | OP_SHRD | OP_MUL | OP_IMUL | OP_DIV | OP_IDIV | OP_CBW
            | OP_CWD | OP_CMOVCC | OP_SETCC | OP_BSWAP | OP_BSF | OP_BSR | OP_TZCNT | OP_LZCNT | OP_POPCNT | OP_LEA
            | OP_PUSH | OP_POP | OP_LEAVE | OP_PMOVMSKB | OP_XCHG | OP_XADD | OP_CMPXCHG | OP_CMPXCHGXB | OP_BT
            | OP_BTS | OP_BTR | OP_BTC => true,
            OP_MOVS | OP_STOS | OP_LODS => u32::from(x.rep) == REP_NONE,
            op => (OP_MOVUPS..=OP_PBLENDVB).contains(&op),
        };
        i32::from(ok)
    }
}

/// Port of C `emit_fence` (src/jit.c:17336).
///
/// mfence is a full barrier, for the one order translated code does not keep otherwise: a store, then a load.  lfence
/// orders earlier loads before everything after it and sfence earlier stores before later stores, which are dmb ishld
/// and dmb ishst.  An lfence beside rdtsc or rdtscp is there to keep the counter read from moving past the
/// instructions around it, which the translation's read does not do anyway (the commpage's timer is the
/// non-speculative one, or isb goes first), so it is dropped.  The x86 mach_absolute_time is lfence, rdtsc, lfence,
/// and SQLite calls it around every statement: 15.7 ns a call with two dmb ish, 12.4 without (Rosetta 8.1).
/// OCERZ_NO_LIGHT_FENCE=1 makes every fence a dmb ish again.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_fence(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::decode::{OP_MFENCE, OP_RDTSC, OP_RDTSCP, OP_SFENCE};
    let light = cached!(bool, getenv(c"OCERZ_NO_LIGHT_FENCE").is_none());
    // SAFETY: per the contract.
    unsafe {
        let op = u32::from((*insn).op);
        if !light || op == OP_MFENCE {
            a64_dmb_ish(b);
            return 1;
        }
        if op == OP_SFENCE {
            a64_dmb_ishst(b);
            return 1;
        }
        let insns = G_CUR_INSNS.load(Relaxed).cast_const();
        let idx = G_CUR_INSN_IDX.load(Relaxed);
        if !insns.is_null() && insn == insns.wrapping_add(idx as usize) {
            for k in [idx - 1, idx + 1] {
                if k >= 0 && k < G_CUR_INSNS_N.load(Relaxed) {
                    let n = u32::from((*insns.add(k as usize)).op);
                    if n == OP_RDTSC || n == OP_RDTSCP {
                        return 1;
                    }
                }
            }
        }
        a64_dmb_ishld(b);
    }
    1
}

/// The commpage's user timebase offset.
const RDTSC_COMMPAGE_OFFSET: u64 = 0x0000_000F_FFFF_C088;

/// The commpage's byte naming the timer register user space may read.
const RDTSC_COMMPAGE_KIND: usize = 0x0000_000F_FFFF_C090;

/// Port of C `emit_rdtsc` (src/jit.c:17361).
///
/// rdtsc and rdtscp give nanoseconds, as ext_rdtsc in interp_ext.c does: host mach_absolute_time scaled by its
/// timebase.  Calling out for it spilled every register; a library that reads the time around each operation
/// (SQLite's did, through the x86 mach_absolute_time) spent a sixth of its time there.  So the translation reads the
/// time the way libsyscall's mach_absolute_time does (xnu, libsyscall/wrappers/mach_absolute_time.s): the timer
/// register the commpage's user timebase byte names, plus the commpage's timebase offset, read again until it holds
/// still, which gives the same value the interpreter gets.  Where the commpage says userspace cannot read the timer,
/// or under OCERZ_NO_INLINE_RDTSC=1, it stays a call-out.
///
/// # Safety
///
/// As [`emit_fence`].
pub(super) unsafe fn emit_rdtsc(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::cpu::{RAX, RCX, RDX};
    let (kind, numer, denom) = cached!((u8, u32, u32), {
        let mut tb = mach2::mach_time::mach_timebase_info_data_t { numer: 0, denom: 0 };
        // SAFETY: mach_timebase_info(3) into a local.
        unsafe { mach2::mach_time::mach_timebase_info(&raw mut tb) };
        let kind = if getenv(c"OCERZ_NO_INLINE_RDTSC").is_some() {
            0
        } else {
            // SAFETY: the commpage is mapped in every process.
            unsafe { core::ptr::read_volatile(RDTSC_COMMPAGE_KIND as *const u8) }
        };
        (kind, tb.numer, tb.denom)
    });
    // mrs of the timer register
    let mrs: u32 = match kind {
        1 => 0xd53b_e040,
        2 => 0xd53b_e0c0,
        3 => 0xd53c_fac0,
        _ => return 0,
    };
    if numer == 0 || denom == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, JTA, RDTSC_COMMPAGE_OFFSET);
        let again = a64_label(b);
        a64_ldr(b, 8, JT0, JTA, 0);
        if kind == 1 {
            a64_emit32(b, 0xd503_3fdf); // isb
        }
        a64_emit32(b, mrs | JT1 as u32);
        a64_ldr(b, 8, JT2, JTA, 0);
        a64_subs_reg(b, 1, A64_ZR as i32, JT0, JT2, 0);
        let here = a64_label(b);
        a64_bcond(b, A64_NE as i32, again.offset_from(here) as i32);
        a64_add_reg(b, 1, JT1, JT1, JT0, 0);
        if numer != denom {
            a64_mov_imm64(b, JT2, u64::from(numer));
            a64_mul(b, 1, JT1, JT1, JT2);
            a64_mov_imm64(b, JT2, u64::from(denom));
            a64_udiv(b, 1, JT1, JT1, JT2);
        }
        a64_mov_reg(b, 0, JT2, JT1);
        emit_gpr_wr(b, JT2, RAX);
        a64_lsr_imm(b, 1, JT2, JT1, 32);
        emit_gpr_wr(b, JT2, RDX);
        if u32::from((*insn).op) == crate::decode::OP_RDTSCP {
            a64_mov_imm64(b, JT2, 0);
            emit_gpr_wr(b, JT2, RCX);
        }
    }
    1
}

/// Port of C `emit_sidt` (src/jit.c:17412).
///
/// sidt and sgdt store what ext_misc in interp_ext.c does: a limit holding the cpu number and a base of 0.  x86
/// malloc reads the cpu number that way to pick a magazine, once per allocation, and interpreting it was 4% of a
/// CoreFoundation workload.
///
/// # Safety
///
/// As [`emit_fence`].
pub(super) unsafe fn emit_sidt(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let m = &x.ops[0];
        if x.mode32 != 0
            || x.nops < 1
            || u32::from(m.kind) != crate::decode::OPK_MEM
            || u32::from(x.seg) != crate::cpu::SEG_NONE
        {
            return 0;
        }
        if mem_native_store_ok() == 0 {
            return 0;
        }
        let mut ra = 0;
        let mut disp = 0u32;
        if emit_mem_ea_plain_ex(b, insn, m, 8, &raw mut ra, &raw mut disp, 1) == 0 {
            return 0;
        }
        let plain = mem_plain_access_ok(m);
        let d = disp as i32;
        if (0..=4095).contains(&d) {
            a64_add_imm(b, 1, JT2, ra, d as u32);
        } else if (-4095..0).contains(&d) {
            a64_sub_imm(b, 1, JT2, ra, d.unsigned_abs());
        } else {
            a64_mov_imm64(b, JTU, i64::from(d) as u64);
            a64_add_reg(b, 1, JT2, ra, JTU, 0);
        }
        a64_ldr(b, 4, JT1, 20, core::mem::offset_of!(crate::cpu::Cpu, cpu_number) as u32);
        if a64_try_and_imm(b, 0, JT1, JT1, 0xfff) == 0 {
            a64_mov_imm64(b, JTU, 0xfff);
            a64_and_reg(b, 0, JT1, JT1, JTU, 0);
        }
        emit_gpr_st_at(b, 2, JT1, JT2, 0, plain);
        emit_gpr_st_at(b, 8, A64_ZR as i32, JT2, 2, plain);
    }
    1
}

/// Port of C `emit_stmxcsr` (src/jit.c:17442).
///
/// stmxcsr stores the guest's MXCSR, which lives in OcerzCPU (ldmxcsr and the interpreter keep it there; the host
/// FPCR only follows its rounding bits).  x86-64 setjmp saves it on every call, and Ruby's VM calls setjmp around
/// every block it yields to: 2M of them a second went to the interpreter one by one, 20% of a `times` loop.
///
/// # Safety
///
/// As [`emit_fence`], `exit_sites`/`n_exits` the block's.
pub(super) unsafe fn emit_stmxcsr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let o = &(*insn).ops[0];
        let mut skip = core::ptr::null_mut();
        if u32::from(o.kind) != crate::decode::OPK_MEM
            || emit_sse_mem_addr(b, insn, o, 4, exit_sites, n_exits, &raw mut skip) == 0
        {
            return 0;
        }
        a64_ldr(b, 4, JT2, 20, X87_MXCSR_OFF);
        emit_sse_mem_st_gpr(b, 4, JT2);
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `emit_flag_ops` (src/jit.c:17462).
///
/// clc, stc and cmc write CF alone.  With no other flag read after them CF is deferred as bt defers it (a sub of the
/// bit from zero borrows exactly when the bit is set), and nothing is written when CF is not read either; otherwise
/// the flags are materialized and CF set, cleared or flipped in them.  lahf and sahf move SF, ZF, AF, PF and CF
/// between AH and the materialized flags.  flags_defuse has no entry for clc, stc, cmc and sahf, so what is read
/// after them comes from `G_CUR_LIVE_AFTER`.  All five were interpreted: 15-27 ns each against Rosetta's 0.2-4.
///
/// # Safety
///
/// As [`emit_fence`].
pub(super) unsafe fn emit_flag_ops(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::cpu::{AF, CF, FLAG_FIXED1, PF, RAX, SF, ZF};
    use crate::decode::{OP_CLC, OP_CMC, OP_LAHF, OP_SAHF, OP_STC};
    // SAFETY: per the contract.
    unsafe {
        let op = u32::from((*insn).op);
        if G_DEFER.load(Relaxed) == 0 || env_set!(c"OCERZ_NO_INLINE_FLAGOPS") {
            return 0;
        }
        if op == OP_LAHF || op == OP_SAHF {
            if pin_slot(RAX) < 0 {
                return 0;
            }
            let ra = pin_hreg(pin_slot(RAX));
            emit_materialize(b);
            a64_ldr(b, 8, JT0, 20, RF_OFF);
            a64_mov_imm64(b, JT2, CF | PF | AF | ZF | SF);
            if op == OP_LAHF {
                a64_and_reg(b, 1, JT1, JT0, JT2, 0);
                a64_mov_imm64(b, JT2, FLAG_FIXED1);
                a64_orr_reg(b, 1, JT1, JT1, JT2, 0);
                a64_bfi(b, 1, ra, JT1, 8, 8);
            } else {
                a64_ubfx(b, 1, JT1, ra, 8, 8);
                a64_and_reg(b, 1, JT1, JT1, JT2, 0);
                a64_bic_reg(b, 1, JT0, JT0, JT2, 0);
                a64_orr_reg(b, 1, JT0, JT0, JT1, 0);
                a64_str(b, 8, JT0, 20, RF_OFF);
            }
            return 1;
        }
        let live = G_CUR_LIVE_AFTER.load(Relaxed);
        if live & (JIT_ARITH_FLAGS & !CF) == 0 {
            if live & CF == 0 {
                return 1;
            }
            let mut v = A64_ZR as i32;
            if op == OP_STC {
                a64_mov_imm64(b, JT0, 1);
                v = JT0;
            } else if op == OP_CMC {
                emit_cc_predicate(b, crate::decode::CC_AE);
                a64_cset(b, JT0, A64_NE as i32);
                v = JT0;
            }
            emit_defer_flags(b, crate::flags::cc_pack(crate::flags::CC_SUB, 8, 0), A64_ZR as i32, v);
            return 1;
        }
        emit_materialize(b);
        a64_ldr(b, 8, JT0, 20, RF_OFF);
        a64_mov_imm64(b, JT1, CF);
        if op == OP_STC {
            a64_orr_reg(b, 1, JT0, JT0, JT1, 0);
        } else if op == OP_CLC {
            a64_bic_reg(b, 1, JT0, JT0, JT1, 0);
        } else {
            a64_eor_reg(b, 1, JT0, JT0, JT1, 0);
        }
        a64_str(b, 8, JT0, 20, RF_OFF);
    }
    1
}

/// Port of C `emit_movbe` (src/jit.c:17506): a load or a store with its bytes reversed (rev; rev and a shift for 16
/// bits, whose register keeps its upper bits).  It was interpreted: 13 ns against Rosetta's 0.23.
///
/// # Safety
///
/// As [`emit_stmxcsr`].
pub(super) unsafe fn emit_movbe(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.mode32 != 0 || x.nops != 2 || env_set!(c"OCERZ_NO_INLINE_MOVBE") {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let size = i32::from(d.size);
        if !matches!(size, 2 | 4 | 8) {
            return 0;
        }
        // rv = the value of `rs` with its bytes reversed
        let rev = |b: *mut A64Buf, rv: i32, rs: i32| {
            a64_rev(b, i32::from(size == 8), rv, rs);
            if size == 2 {
                a64_lsr_imm(b, 0, rv, rv, 16);
            }
        };
        if u32::from(d.kind) == OPK_REG && u32::from(s.kind) == OPK_MEM {
            let Some(rd) = pinned_reg(d) else { return 0 };
            if emit_mem_load_any(b, insn, s, size, JT0) == 0 {
                return 0;
            }
            if size == 2 {
                rev(b, JT0, JT0);
                a64_bfi(b, 1, rd, JT0, 0, 16);
            } else {
                rev(b, rd, JT0);
            }
            return 1;
        }
        if u32::from(d.kind) != OPK_MEM || u32::from(s.kind) != OPK_REG {
            return 0;
        }
        let Some(rs) = pinned_reg(s) else { return 0 };
        rev(b, JT0, rs);
        if emit_plain_mem_fast(b, insn, d, size, JT0, 1, 0) != 0 {
            return 1;
        }
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(b, insn, d, size, exit_sites, n_exits, &raw mut skip) == 0 {
            return 0;
        }
        rev(b, JT1, rs);
        emit_sse_mem_st_gpr(b, size, JT1);
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `try_inline` (src/jit.c:17536): an instruction's inline translation; 0 when it has none.
///
/// # Safety
///
/// As [`emit_stmxcsr`].
pub(super) unsafe fn try_inline(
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
        if insn_has_mmx(x) != 0 {
            return emit_mmx(b, insn, exit_sites, n_exits);
        }
        if x.vex != 0 {
            return emit_vex(b, insn, exit_sites, n_exits);
        }
        if x.mode32 != 0 && m32_inline_ok(insn) == 0 {
            return 0;
        }
        let op = u32::from(x.op);
        if op > OP_X87_FIRST && op < OP_SSE_FIRST {
            return emit_x87(b, insn, need, exit_sites, n_exits);
        }
        match op {
            OP_CLC | OP_STC | OP_CMC | OP_LAHF | OP_SAHF => return emit_flag_ops(b, insn),
            OP_MOVBE => return emit_movbe(b, insn, exit_sites, n_exits),
            OP_NOP | OP_PAUSE | OP_PREFETCH | OP_CLFLUSH => return 1,
            OP_RDTSC | OP_RDTSCP => return emit_rdtsc(b, insn),
            OP_MFENCE | OP_LFENCE | OP_SFENCE => return emit_fence(b, insn),
            OP_SIDT | OP_SGDT => return emit_sidt(b, insn),
            OP_STMXCSR if getenv(c"OCERZ_NO_INLINE_STMXCSR").is_none() => {
                return emit_stmxcsr(b, insn, exit_sites, n_exits);
            }
            _ => {}
        }
        if op == OP_XOR || op == OP_CWD {
            let insns = G_CUR_INSNS.load(Relaxed).cast_const();
            let idx = G_CUR_INSN_IDX.load(Relaxed);
            if !insns.is_null()
                && insn == insns.wrapping_add(idx as usize)
                && rdx_prep_skippable(insns, idx, G_CUR_INSNS_N.load(Relaxed), need) != 0
            {
                G_DIV_PREV_SKIPPED.store(1, Relaxed);
                return 1;
            }
        }
        G_DIV_PREV_SKIPPED.store(0, Relaxed);

        let mem0 = u32::from(x.ops[0].kind) == OPK_MEM;
        let mem1 = u32::from(x.ops[1].kind) == OPK_MEM;
        match op {
            OP_MOV => {
                if let Some(r) = emit_mov_reg_forms(b, insn) {
                    return r;
                }
                if mem0 || mem1 {
                    return emit_mov_mem(b, insn, exit_sites, n_exits);
                }
                0
            }
            OP_ADD | OP_SUB | OP_CMP | OP_AND | OP_OR | OP_XOR | OP_TEST => {
                if emit_cmp_test_narrow(b, insn, need, exit_sites, n_exits) != 0 {
                    return 1;
                }
                if emit_arith_narrow(b, insn, need) != 0 {
                    return 1;
                }
                if mem0 {
                    return emit_rmw_mem(b, insn, need, exit_sites, n_exits);
                }
                if mem1 {
                    return emit_arith_mem(b, insn, need, exit_sites, n_exits);
                }
                emit_arith(b, insn, need)
            }
            OP_INC | OP_DEC => {
                if mem0 {
                    return emit_rmw_mem(b, insn, need, exit_sites, n_exits);
                }
                emit_incdec(b, insn, need)
            }
            OP_XCHG => {
                if x.mode32 != 0 && u32::from(x.ops[0].kind) == OPK_REG && u32::from(x.ops[1].kind) == OPK_REG {
                    return emit_xchg_reg32(b, insn);
                }
                emit_rmw_mem(b, insn, need, exit_sites, n_exits)
            }
            OP_XADD | OP_CMPXCHG => emit_rmw_mem(b, insn, need, exit_sites, n_exits),
            OP_CMPXCHGXB => {
                if x.opsize == 16 {
                    return emit_cmpxchg16b(b, insn, exit_sites, n_exits);
                }
                emit_cmpxchg8b(b, insn, exit_sites, n_exits)
            }
            OP_SHL | OP_SHR | OP_SAR => {
                if u32::from(x.ops[1].kind) == OPK_REG {
                    return emit_shift_cl(b, insn, need);
                }
                emit_shift(b, insn, need)
            }
            OP_ROL | OP_ROR => emit_rot(b, insn, need),
            OP_NOT | OP_NEG => {
                if mem0 {
                    return emit_rmw_mem(b, insn, need, exit_sites, n_exits);
                }
                emit_not_neg(b, insn, need)
            }
            OP_ADC | OP_SBB => {
                if mem0 {
                    return emit_rmw_mem(b, insn, need, exit_sites, n_exits);
                }
                emit_adc_sbb(b, insn, need)
            }
            OP_MOVS | OP_STOS | OP_LODS => emit_string_single(b, insn, exit_sites, n_exits),
            OP_CBW | OP_CWD => emit_cbw_cwd(b, insn),
            OP_DIV | OP_IDIV => emit_div(b, insn, exit_sites, n_exits),
            OP_CMOVCC => {
                if env_set!(c"OCERZ_NO_INLINE_CMOV") {
                    return 0;
                }
                emit_cmov(b, insn, exit_sites, n_exits)
            }
            OP_SETCC => {
                if env_set!(c"OCERZ_NO_INLINE_SETCC") {
                    return 0;
                }
                emit_setcc(b, insn)
            }
            OP_BSWAP => emit_bswap(b, insn),
            OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU | OP_MOVSS | OP_MOVSDX | OP_MOVLPS | OP_MOVHPS | OP_ADDSS
            | OP_ADDSD | OP_ADDPS | OP_ADDPD | OP_SUBSS | OP_SUBSD | OP_SUBPS | OP_SUBPD | OP_MULSS | OP_MULSD
            | OP_MULPS | OP_MULPD | OP_DIVSS | OP_DIVSD | OP_DIVPS | OP_DIVPD | OP_MAXSS | OP_MAXSD | OP_MINSS
            | OP_MINSD | OP_MAXPS | OP_MAXPD | OP_MINPS | OP_MINPD | OP_SQRTSS | OP_SQRTSD | OP_SQRTPS | OP_SQRTPD
            | OP_PXOR | OP_XORPS | OP_PAND | OP_ANDPS | OP_POR | OP_ORPS | OP_PANDN | OP_ANDNPS | OP_PADDB
            | OP_PADDW | OP_PADDD | OP_PADDQ | OP_PSUBB | OP_PSUBW | OP_PSUBD | OP_PSUBQ | OP_PCMPEQB | OP_PCMPEQW
            | OP_PCMPEQD | OP_PCMPEQQ | OP_PCMPGTB | OP_PCMPGTW | OP_PCMPGTD | OP_PCMPGTQ | OP_PMINUB | OP_PMINUW
            | OP_PMINUD | OP_PMAXUB | OP_PMAXUW | OP_PMAXUD | OP_PMINSB | OP_PMINSW | OP_PMINSD | OP_PMAXSB
            | OP_PMAXSW | OP_PMAXSD | OP_PMULLW | OP_PMULLD | OP_PAVGB | OP_PAVGW | OP_PADDUSB | OP_PADDUSW
            | OP_PSUBUSB | OP_PSUBUSW | OP_PADDSB | OP_PADDSW | OP_PSUBSB | OP_PSUBSW | OP_PMADDWD | OP_PMULHRSW
            | OP_PACKSSDW | OP_PACKUSWB | OP_PMULUDQ | OP_PBLENDW | OP_PALIGNR | OP_PMULHW | OP_PMULHUW
            | OP_PACKSSWB | OP_PACKUSDW | OP_PMULDQ | OP_PSADBW | OP_PMADDUBSW | OP_PABSB | OP_PABSW | OP_PABSD
            | OP_PSIGNB | OP_PSIGNW | OP_PSIGND | OP_PHADDW | OP_PHADDD | OP_PHSUBW | OP_PHSUBD | OP_PHADDSW
            | OP_PHSUBSW | OP_PSHUFLW | OP_PSHUFHW | OP_PSLLDQ | OP_PSRLDQ | OP_BLENDPS | OP_BLENDPD | OP_MOVSHDUP
            | OP_MOVSLDUP | OP_MOVMSKPS | OP_MOVMSKPD | OP_CMPPS | OP_CMPPD | OP_CVTTPS2DQ | OP_CVTPS2DQ
            | OP_CVTDQ2PD | OP_CVTPS2PD | OP_CVTPD2PS | OP_CVTPD2DQ | OP_CVTTPD2DQ | OP_AESENC | OP_AESENCLAST
            | OP_AESDEC | OP_AESDECLAST | OP_AESIMC | OP_AESKEYGENASSIST | OP_PCLMULQDQ | OP_UCOMISS | OP_UCOMISD
            | OP_COMISS | OP_COMISD | OP_PTEST | OP_CVTTSD2SI | OP_CVTTSS2SI | OP_CVTSI2SD | OP_CVTSI2SS
            | OP_CVTSD2SI | OP_CVTSS2SI | OP_CVTSD2SS | OP_CVTSS2SD | OP_CVTDQ2PS | OP_MOVD | OP_MOVQX | OP_PSHUFD
            | OP_PINSRB | OP_PINSRW | OP_PINSRD | OP_PINSRQ | OP_DPPS | OP_DPPD | OP_EXTRACTPS | OP_RCPPS
            | OP_RCPSS | OP_RSQRTPS | OP_RSQRTSS | OP_HADDPS | OP_HADDPD | OP_HSUBPS | OP_HSUBPD | OP_ADDSUBPS
            | OP_ADDSUBPD | OP_PEXTRB | OP_PEXTRW | OP_PEXTRD | OP_PEXTRQ | OP_PMOVSXBW | OP_PMOVSXBD | OP_PMOVSXBQ
            | OP_PMOVSXWD | OP_PMOVSXWQ | OP_PMOVSXDQ | OP_PMOVZXBW | OP_PMOVZXBD | OP_PMOVZXBQ | OP_PMOVZXWD
            | OP_PMOVZXWQ | OP_PMOVZXDQ | OP_ROUNDSS | OP_ROUNDSD | OP_ROUNDPS | OP_ROUNDPD | OP_PSHUFB
            | OP_PUNPCKLBW | OP_PUNPCKLWD | OP_PUNPCKLDQ | OP_PUNPCKLQDQ | OP_PUNPCKHBW | OP_PUNPCKHWD
            | OP_PUNPCKHDQ | OP_PUNPCKHQDQ | OP_UNPCKLPD | OP_UNPCKHPD | OP_MOVLHPS | OP_MOVHLPS | OP_UNPCKLPS
            | OP_UNPCKHPS | OP_CMPSS | OP_CMPSDX | OP_BLENDVPD | OP_BLENDVPS | OP_PBLENDVB | OP_MOVDDUP | OP_SHUFPS
            | OP_SHUFPD | OP_INSERTPS | OP_PSLLW | OP_PSLLD | OP_PSLLQ | OP_PSRLW | OP_PSRLD | OP_PSRLQ | OP_PSRAW
            | OP_PSRAD => emit_sse(b, insn, exit_sites, n_exits),
            OP_MOVNTI => emit_mov_mem(b, insn, exit_sites, n_exits),
            OP_CRC32 => emit_crc32(b, insn),
            OP_MUL => emit_mul_wide(b, insn, need, 0),
            OP_IMUL => {
                if x.nops == 1 {
                    return emit_mul_wide(b, insn, need, 1);
                }
                if mem0 {
                    return 0;
                }
                let mem_src = (x.nops > 1 && mem1) || (x.nops > 2 && u32::from(x.ops[2].kind) == OPK_MEM);
                if mem_src && env_set!(c"OCERZ_NO_IMUL_MEM") {
                    return 0;
                }
                emit_imul(b, insn, need)
            }
            OP_LEA => emit_lea(b, insn),
            OP_BSF | OP_BSR | OP_TZCNT | OP_LZCNT | OP_POPCNT => emit_bitscan(b, insn, need),
            OP_PMOVMSKB => emit_pmovmskb(b, insn),
            OP_BT | OP_BTS | OP_BTR | OP_BTC => emit_bt(b, insn, need, exit_sites, n_exits),
            OP_LEAVE => emit_leave(b, insn, exit_sites, n_exits),
            OP_SHLD | OP_SHRD => emit_shiftd(b, insn, need),
            OP_PUSH | OP_POP => {
                if x.nops == 1 && mem0 {
                    return emit_push_pop_mem(b, insn, exit_sites, n_exits);
                }
                emit_push_pop(b, insn, exit_sites, n_exits)
            }
            OP_MOVZX | OP_MOVSX => emit_movx(b, insn, i32::from(op == OP_MOVSX), exit_sites, n_exits),
            OP_MOVSXD => emit_movsxd(b, insn, exit_sites, n_exits),
            _ => 0,
        }
    }
}

/// C `static JitBlock * g_tag_blk` (src/jit.c:17838).
pub(super) static G_TAG_BLK: core::sync::atomic::AtomicPtr<JitBlock> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_tag_idx` (src/jit.c:17839).
pub(super) static G_TAG_IDX: AtomicI32 = AtomicI32::new(0);

// TODO(port): C macro A64_NOP = 0xd503201fu (src/jit.c:17840)

/// Port of C `emit_prof_count` (src/jit.c:17841): one more in the block's profile counter at `off`.
///
/// # Safety
///
/// `b` a valid emission buffer, `pf` inside the current block's profile; under the JIT lock.
pub(super) unsafe fn emit_prof_count(b: *mut A64Buf, pf: *mut JitProf, off: u32) {
    // SAFETY: per the contract.
    unsafe {
        let base = (*G_CUR_BLK.load(Relaxed)).prof;
        tc_imm64(b, JT1, TCR_PROF, (pf as usize - base as usize) as u64, pf as u64);
        a64_ldr(b, 4, JT2, JT1, off);
        a64_add_imm(b, 0, JT2, JT2, 1);
        a64_str(b, 4, JT2, JT1, off);
    }
}

/// Port of C `emit_side_tag` (src/jit.c:17848): notes in the cpu which block and side exit is leaving.
///
/// # Safety
///
/// As [`emit_prof_count`].
pub(super) unsafe fn emit_side_tag(b: *mut A64Buf, cpu_reg: i32) {
    let blk = G_TAG_BLK.load(Relaxed);
    if blk.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        tc_imm64(b, JT0, TCR_BLK, 0, blk as u64);
        a64_str(b, 8, JT0, cpu_reg, SIDE_BLK_OFF);
        a64_mov_imm64(b, JT0, G_TAG_IDX.load(Relaxed) as u64);
        a64_str(b, 4, JT0, cpu_reg, SIDE_IDX_OFF);
    }
}

/// Port of C `fused_jcc_cond` (src/jit.c:17862): the arm64 condition a jcc fused with `producer` branches on, -1 when
/// there is none.
///
/// # Safety
///
/// `producer` and `jcc` valid.
pub(super) unsafe fn fused_jcc_cond(producer: *const X86Insn, jcc: *const X86Insn) -> i32 {
    use crate::decode::{CC_E, CC_NE, OP_TEST};
    // SAFETY: per the contract.
    let (p, j) = unsafe { (&*producer, &*jcc) };
    let cc = u32::from(j.cc);
    const NONE: i32 = -1;
    const EQ: i32 = A64_EQ as i32;
    const NE: i32 = A64_NE as i32;
    const MI: i32 = A64_MI as i32;
    const PL: i32 = A64_PL as i32;
    const LT: i32 = A64_LT as i32;
    const GE: i32 = A64_GE as i32;
    const LE: i32 = A64_LE as i32;
    const GT: i32 = A64_GT as i32;
    // after ands, as after test, C and V are clear: be/a are e/ne, l/ge/le/g read N and Z alone
    if u32::from(p.op) == OP_TEST {
        const TEST_COND: [i32; 16] = [
            NONE, NONE, NONE, NONE, EQ, NE, EQ, NE, MI, PL, NONE, NONE, LT, GE, LE, GT,
        ];
        if cc != CC_E && cc != CC_NE && env_set!(c"OCERZ_NO_TEST_CC") {
            return -1;
        }
        return TEST_COND.get(cc as usize).copied().unwrap_or(NONE);
    }
    const CMP_COND: [i32; 16] = [
        A64_VS as i32,
        A64_VC as i32,
        A64_CC as i32,
        A64_CS as i32,
        EQ,
        NE,
        A64_LS as i32,
        A64_HI as i32,
        MI,
        PL,
        NONE,
        NONE,
        LT,
        GE,
        LE,
        GT,
    ];
    CMP_COND.get(cc as usize).copied().unwrap_or(NONE)
}

/// Port of C `cond_short_site` (src/jit.c:17885).
///
/// # Safety
///
/// None beyond the pointers being passed through.
pub(super) unsafe fn cond_short_site(to_taken: *mut u32, taken_rec: i32, body_edge: i32) -> *mut u32 {
    if taken_rec != 0 || body_edge == 0 || G_L0_DIRTY.load(Relaxed) != 0 {
        core::ptr::null_mut()
    } else {
        to_taken
    }
}

/// Port of C `side_stub_has_work` (src/jit.c:17890).
pub(super) fn side_stub_has_work(k: i32) -> i32 {
    // SAFETY: the side table is only touched under the JIT lock.
    let side = unsafe { &(&*G_SIDE.get())[k as usize] };
    let work = side.rec != 0
        || (side.fpb >= 0 && side.fpb_chk != 0)
        || (0..16).any(|r| side.l0_dirty & (1 << r) != 0 && side.l0[r] >= 0);
    i32::from(work)
}

/// Port of C `can_fuse_cmp_test_jcc` (src/jit.c:17899).
///
/// # Safety
///
/// `producer` and `jcc` valid; under the JIT lock.
pub(super) unsafe fn can_fuse_cmp_test_jcc(producer: *const X86Insn, jcc: *const X86Insn, block_rip: u64) -> i32 {
    use crate::decode::{OP_CMP, OP_JCC, OP_TEST, OPK_IMM, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let (p, j) = (&*producer, &*jcc);
        if G_NO_JCCFUSE.load(Relaxed) != 0
            || G_NO_REGFLAGS.load(Relaxed) != 0
            || G_NO_CHAIN.load(Relaxed) != 0
            || u32::from(j.op) != OP_JCC
            || u32::from(j.ops[0].kind) != OPK_IMM
            || (j.ops[0].imm != block_rip && G_NO_JCCLINK.load(Relaxed) != 0)
            || fused_jcc_cond(producer, jcc) < 0
        {
            return 0;
        }
        if j.ops[0].imm == block_rip
            && (G_NO_XLIVE.load(Relaxed) != 0 || xlive_succ_live(G_XLAT_JIT.load(Relaxed), block_rip) != 0)
        {
            return 0;
        }
        if u32::from(p.op) != OP_CMP && u32::from(p.op) != OP_TEST {
            return 0;
        }
        let (d, s) = (&p.ops[0], &p.ops[1]);
        if s.size != d.size || !matches!(d.size, 1 | 2 | 4 | 8) {
            return 0;
        }
        let d_mem = u32::from(d.kind) == OPK_MEM;
        let s_mem = u32::from(s.kind) == OPK_MEM;
        if d_mem && s_mem {
            return 0;
        }
        if (d_mem || s_mem) && u32::from(p.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        if !d_mem && (u32::from(d.kind) != OPK_REG || d.high8 != 0) {
            return 0;
        }
        if u32::from(s.kind) == OPK_REG {
            return i32::from(s.high8 == 0);
        }
        i32::from(u32::from(s.kind) == OPK_IMM || s_mem)
    }
}

/// Port of C `nzcv_forwards_past` (src/jit.c:17941): whether a consumer after the jcc at j takes producer k's NZCV
/// through it (`nzcv_gap_ok`): then k and that jcc are not fused into one compare-and-exit, which may test a register
/// (cbz, tbz) and leaves no forwarding state, but emitted as a compare whose NZCV the jcc and the consumer both branch
/// on.
///
/// # Safety
///
/// `insns` holds `n` instructions.
pub(super) unsafe fn nzcv_forwards_past(insns: *const X86Insn, k: i32, j: i32, n: i32) -> i32 {
    if nzcv_jcc_gap_on() == 0 {
        return 0;
    }
    let mut c = j + 1;
    while c < n && c <= j + NZCV_GAP_MAX + 1 {
        // SAFETY: per the contract.
        if unsafe { nzcv_producer_of(insns, c) } == k {
            return 1;
        }
        c += 1;
    }
    0
}

/// Port of C `side_gap_fuse_ok` (src/jit.c:17950): a compare and jcc with one flag-neutral instruction between them.
///
/// # Safety
///
/// `insns` holds `n` instructions; under the JIT lock.
pub(super) unsafe fn side_gap_fuse_ok(insns: *const X86Insn, i: i32, n: i32) -> i32 {
    use crate::decode::OPK_REG;
    if side_fuse_off() || i < 0 || i + 2 >= n - 1 {
        return 0;
    }
    // SAFETY: per the contract; i, i + 1 and i + 2 are in range.
    unsafe {
        if G_NO_JCCFUSE.load(Relaxed) != 0 || !side_fuse_pair_ok(insns, i, 2) {
            return 0;
        }
        let p = &*insns.add(i as usize);
        let gap = insns.add(i as usize + 1);
        if jcc_gap_ok(gap) == 0 {
            return 0;
        }
        for o in &p.ops[..2] {
            if u32::from(o.kind) == OPK_REG && insn_writes_reg(gap, u32::from(o.reg)) != 0 {
                return 0;
            }
        }
        i32::from(nzcv_forwards_past(insns, i, i + 2, n) == 0)
    }
}

/// Port of C `side_fuse_ok` (src/jit.c:17968): a compare and the jcc right after it.
///
/// # Safety
///
/// As [`side_gap_fuse_ok`].
pub(super) unsafe fn side_fuse_ok(insns: *const X86Insn, i: i32, n: i32) -> i32 {
    if side_fuse_off() || i + 1 >= n - 1 {
        return 0;
    }
    // SAFETY: per the contract; i and i + 1 are in range.
    unsafe { i32::from(side_fuse_pair_ok(insns, i, 1) && nzcv_forwards_past(insns, i, i + 1, n) == 0) }
}

/// Port of C `insn_writes_reg` (src/jit.c:17983).
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn insn_writes_reg(in_: *const X86Insn, reg: u32) -> i32 {
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    if x.nops == 0 {
        return 0;
    }
    let d = &x.ops[0];
    i32::from(u32::from(d.kind) == crate::decode::OPK_REG && u32::from(d.reg & 15) == reg & 15)
}

/// Port of C `flag_neutral_ok` (src/jit.c:17989): whether an instruction can sit between a compare and its fused jcc:
/// a lea or mov that emits no flags.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn flag_neutral_ok(in_: *const X86Insn) -> i32 {
    use crate::cpu::{REG_NONE, RSP, SEG_NONE};
    use crate::decode::{OP_LEA, OP_MOV, OPK_IMM, OPK_MEM, OPK_REG};
    if G_PIN_CLASS.load(Relaxed) != 3 {
        return 0;
    }
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    let d = &x.ops[0];
    let wide_reg = u32::from(d.kind) == OPK_REG && d.high8 == 0 && (d.size == 4 || d.size == 8);
    let dr = u32::from(d.reg);
    let op = u32::from(x.op);
    if op == OP_LEA {
        // A lea with a 32-bit address in 64-bit code (lea edi, [ebx-8], which MSVC writes in 7-Zip's LZMA decoder
        // between the sub and its cmovs) is emit_lea's same add or sub on w registers, flag-free too.
        // OCERZ_NO_LEA32_GAP=1 keeps it out.
        let no32 = cached!(bool, getenv(c"OCERZ_NO_LEA32_GAP").is_some());
        let asz_ok = x.addrsize == 8 || (x.addrsize == 4 && x.mode32 == 0 && !no32);
        let m = &x.ops[1];
        let (base, index) = (u32::from(m.base), u32::from(m.index));
        if !wide_reg {
            return 0;
        }
        if u32::from(m.kind) != OPK_MEM || m.riprel != 0 || !asz_ok || u32::from(x.seg) != SEG_NONE {
            return 0;
        }
        if base == REG_NONE || pin_slot(base) < 0 {
            return 0;
        }
        let has_idx = index != REG_NONE;
        if has_idx && pin_slot(index) < 0 {
            return 0;
        }
        if rsp_is_ptr() != 0 && (dr == RSP || base == RSP || index == RSP) {
            return 0;
        }
        if pin_slot(dr) < 0 {
            return 0;
        }
        if (-4095..=4095).contains(&m.disp) {
            return 1;
        }
        return i32::from(has_idx && m.disp == 0);
    }
    if op == OP_MOV {
        let s = &x.ops[1];
        let sr = u32::from(s.reg);
        if !wide_reg {
            return 0;
        }
        if pin_slot(dr) < 0 || (rsp_is_ptr() != 0 && dr == RSP) {
            return 0;
        }
        if u32::from(s.kind) == OPK_REG {
            return i32::from(
                s.high8 == 0 && s.size == d.size && pin_slot(sr) >= 0 && !(rsp_is_ptr() != 0 && sr == RSP),
            );
        }
        return i32::from(u32::from(s.kind) == OPK_IMM);
    }
    0
}

/// Port of C `stack_gap_load_ok` (src/jit.c:18029): a load of a stack slot into a pinned register, which the Wine
/// layout emits as a plain load off rsp + x0 (`lowstack_disp_ea`): flag-free and touching only JTA, so it may sit
/// between a compare and its fused jcc.  It can fault, so `emit_cmp_test_jcc` writes the compare's flags out before
/// it.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn stack_gap_load_ok(in_: *const X86Insn) -> i32 {
    use crate::decode::{OP_MOV, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*in_;
        if u32::from(x.op) != OP_MOV || x.nops != 2 || env_set!(c"OCERZ_NO_STACK_GAP") {
            return 0;
        }
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let dr = u32::from(d.reg);
        if pin_slot(dr) < 0 || dr == crate::cpu::RSP {
            return 0;
        }
        if u32::from(s.kind) != OPK_MEM || s.size != d.size || mem_plain_access_ok(s) == 0 {
            return 0;
        }
        lowstack_disp_ok(in_, s, i32::from(d.size), 1)
    }
}

/// Port of C `jcc_gap_ok` (src/jit.c:18038).
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn jcc_gap_ok(in_: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe { i32::from(flag_neutral_ok(in_) != 0 || stack_gap_load_ok(in_) != 0) }
}

/// Port of C `emit_flag_neutral` (src/jit.c:18039): the instruction [`jcc_gap_ok`] admitted.
///
/// # Safety
///
/// `b` a valid emission buffer, `in_` valid; under the JIT lock.
pub(super) unsafe fn emit_flag_neutral(b: *mut A64Buf, in_: *const X86Insn) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OP_LEA, OP_MOV, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*in_;
        match u32::from(x.op) {
            OP_LEA => emit_lea(b, in_),
            OP_MOV => {
                let (d, s) = (&x.ops[0], &x.ops[1]);
                let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
                let size = i32::from(d.size);
                let sf = i32::from(size == 8);
                if stack_gap_load_ok(in_) != 0 {
                    let mut sbase = 0;
                    if lowstack_disp_ea(b, in_, s, size, 1, &raw mut sbase) == 0 {
                        return 0;
                    }
                    emit_gpr_ld_at(b, size, pin_hreg(pin_slot(dr)), sbase, s.disp as i32, 1);
                    return 1;
                }
                if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (size != 4 && size != 8) {
                    return 0;
                }
                if u32::from(s.kind) == OPK_REG {
                    if s.high8 != 0 || s.size != d.size {
                        return 0;
                    }
                    let (ds, ss) = (pin_slot(dr), pin_slot(sr));
                    if ds < 0 || ss < 0 || (rsp_is_ptr() != 0 && (dr == RSP || sr == RSP)) {
                        return 0;
                    }
                    if ds != ss || size == 4 {
                        a64_mov_reg(b, sf, pin_hreg(ds), pin_hreg(ss));
                    }
                    return 1;
                }
                if u32::from(s.kind) == OPK_IMM {
                    let ds = pin_slot(dr);
                    if ds < 0 || (rsp_is_ptr() != 0 && dr == RSP) {
                        return 0;
                    }
                    let mut v = s.imm;
                    if size == 4 {
                        v &= 0xffff_ffff;
                    }
                    a64_mov_imm64(b, pin_hreg(ds), v);
                    return 1;
                }
                0
            }
            _ => 0,
        }
    }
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
pub(super) static G_IND_TREG: AtomicI32 = AtomicI32::new(JT1);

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
pub static JITSTAT: AtomicI32 = AtomicI32::new(-1);

/// C `static _Atomic(unsigned long long) js_steps` (src/jit.c:21810).
pub(super) static JS_STEPS: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_hits` (src/jit.c:21810).
pub(super) static JS_HITS: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_misses` (src/jit.c:21810).
pub(super) static JS_MISSES: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_xlat` (src/jit.c:21811).
pub(super) static JS_XLAT: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_xlat_ok` (src/jit.c:21811).
pub(super) static JS_XLAT_OK: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_xlat_fail` (src/jit.c:21811).
pub(super) static JS_XLAT_FAIL: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_fail_decode0` (src/jit.c:21812).
pub(super) static JS_FAIL_DECODE0: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_fail_overflow` (src/jit.c:21812).
pub(super) static JS_FAIL_OVERFLOW: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_fail_alloc` (src/jit.c:21812).
pub(super) static JS_FAIL_ALLOC: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(unsigned long long) js_decoded_insns` (src/jit.c:21813).
pub(super) static JS_DECODED_INSNS: AtomicU64 = AtomicU64::new(0);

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

/// A mov with no memory operand, or a byte move into or out of a high byte; `None` leaves it to the memory forms.
///
/// # Safety
///
/// As [`emit_fence`].
unsafe fn emit_mov_reg_forms(b: *mut A64Buf, insn: *const X86Insn) -> Option<i32> {
    use crate::cpu::{RSP, SEG_NONE};
    use crate::decode::{OPK_IMM, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let guest_base = crate::mem::GUEST_BASE.load(Relaxed);
        if dk == OPK_REG && d.size == 1 && (d.high8 != 0 || (sk == OPK_REG && s.high8 != 0)) {
            // a byte move into or out of ah, ch, dh or bh: bits 8-15 by ubfx and bfi
            if env_set!(c"OCERZ_NO_HIGH8_ARITH") || (rsp_is_ptr() != 0 && dr == RSP) {
                return Some(0);
            }
            if sk == OPK_MEM {
                if u32::from(x.seg) != SEG_NONE {
                    return Some(0);
                }
                if emit_mem_load_plain(b, insn, s, 1, JT1) == 0 {
                    if emit_mem_ea(b, insn, s, JTA) == 0 {
                        return Some(0);
                    }
                    emit_commpage_guard(b, insn, JTA, core::ptr::null_mut(), core::ptr::null_mut());
                    emit_add_const(b, JTA, guest_base.wrapping_sub(ea_fold()));
                    emit_guest_load_ordered(b, 1, JT1, JTA, JTU);
                }
            } else if sk == OPK_IMM {
                a64_mov_imm64(b, JT1, s.imm & 0xff);
            } else if sk == OPK_REG && s.size == 1 {
                emit_gpr_rd(b, 1, JT1, sr);
                if s.high8 != 0 {
                    a64_ubfx(b, 0, JT1, JT1, 8, 8);
                }
            } else {
                return Some(0);
            }
            emit_gpr_rd(b, 1, JT0, dr);
            a64_bfi(b, 1, JT0, JT1, if d.high8 != 0 { 8 } else { 0 }, 8);
            emit_gpr_wr(b, JT0, dr);
            return Some(1);
        }
        if dk == OPK_REG && d.high8 != 0 {
            return Some(0);
        }
        if dk == OPK_REG && (d.size == 4 || d.size == 8) {
            if sk == OPK_REG && s.high8 == 0 && s.size == d.size {
                let sz4 = d.size == 4;
                let sf = i32::from(!sz4);
                let ds = pin_slot(dr);
                let ss = pin_slot(sr);
                let host_rsp = rsp_is_ptr() != 0 && (dr == RSP || sr == RSP);
                if host_rsp && !sz4 && dr == sr {
                    return Some(1);
                }
                if rsp_is_ptr() != 0 && !sz4 && sr == RSP && dr != RSP && ds >= 0 && ss >= 0 {
                    if (jgb_usable() != 0 && guest_base != 0) || G_LOWPTR.load(Relaxed) != 0 {
                        a64_sub_reg(b, 1, pin_hreg(ds), pin_hreg(ss), JGB, 0);
                    } else if guest_base == 0 {
                        a64_mov_reg(b, 1, pin_hreg(ds), pin_hreg(ss));
                    } else {
                        a64_mov_imm64(b, pin_hreg(ds), guest_base);
                        a64_sub_reg(b, 1, pin_hreg(ds), pin_hreg(ss), pin_hreg(ds), 0);
                    }
                    return Some(1);
                }
                if ds >= 0 && ss >= 0 && !host_rsp {
                    if ds != ss || sz4 {
                        a64_mov_reg(b, sf, pin_hreg(ds), pin_hreg(ss));
                    }
                    return Some(1);
                }
                emit_gpr_rd(b, sf, JT0, sr);
                emit_gpr_wr(b, JT0, dr);
                return Some(1);
            }
            if sk == OPK_IMM {
                let mut v = s.imm;
                if d.size == 4 {
                    v &= 0xffff_ffff;
                }
                let ds = pin_slot(dr);
                if ds >= 0 && !(rsp_is_ptr() != 0 && dr == RSP) {
                    a64_mov_imm64(b, pin_hreg(ds), v);
                } else {
                    a64_mov_imm64(b, JT0, v);
                    emit_gpr_wr(b, JT0, dr);
                }
                return Some(1);
            }
        }
        if dk == OPK_REG && (d.size == 1 || d.size == 2) && pin_slot(dr) >= 0 && !(rsp_is_ptr() != 0 && dr == RSP) {
            let rd = pin_hreg(pin_slot(dr));
            let width = i32::from(d.size) * 8;
            if sk == OPK_REG
                && s.high8 == 0
                && s.size == d.size
                && pin_slot(sr) >= 0
                && !(rsp_is_ptr() != 0 && sr == RSP)
            {
                if sr != dr {
                    a64_bfi(b, 1, rd, pin_hreg(pin_slot(sr)), 0, width);
                }
                return Some(1);
            }
            if sk == OPK_IMM {
                a64_mov_imm64(b, JT0, s.imm & ((1u64 << width) - 1));
                a64_bfi(b, 1, rd, JT0, 0, width);
                return Some(1);
            }
        }
    }
    None
}

/// The no-operation instruction.
pub(super) const A64_NOP: u32 = 0xd503_201f;

/// Whether OCERZ_NO_SIDEFUSE leaves side-exit fusion on, and the cmp or test at `i` with the jcc `gap` after it can be
/// one side exit.
///
/// # Safety
///
/// `insns` holds `i + gap + 1` instructions; under the JIT lock.
unsafe fn side_fuse_pair_ok(insns: *const X86Insn, i: i32, gap: i32) -> bool {
    use crate::decode::{OP_CMP, OP_JCC, OP_TEST, OPK_IMM};
    // SAFETY: per the contract.
    unsafe {
        let p = insns.add(i as usize);
        let j = insns.add((i + gap) as usize);
        let op = u32::from((*p).op);
        let self_rip = G_SELF_RIP.load(Relaxed);
        u32::from((*j).op) == OP_JCC
            && (op == OP_CMP || op == OP_TEST)
            && G_DEFER.load(Relaxed) != 0
            && u32::from((*j).ops[0].kind) == OPK_IMM
            && (*j).ops[0].imm != self_rip
            && can_fuse_cmp_test_jcc(p, j, self_rip) != 0
            && (*p).addrsize == 8
    }
}

/// Whether side-exit fusion is off: 32-bit code, or OCERZ_NO_SIDEFUSE.
fn side_fuse_off() -> bool {
    G_XLAT_MODE32.load(Relaxed) != 0 || cached!(bool, getenv(c"OCERZ_NO_SIDEFUSE").is_some())
}
