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

/// Port of C `emit_cmp_test_jcc` (src/jit.c:18074): a cmp or test and the jcc after it as one compare-and-branch,
/// `gap` (with its label in `gap_label`) a flag-neutral instruction between them.
///
/// # Safety
///
/// `b` a valid emission buffer, the instructions those being translated, the site arrays the block's; under the JIT
/// lock.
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
    use crate::decode::*;
    use crate::flags::{CC_LOGIC, CC_SUB, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        let self_rip = G_SELF_RIP.load(Relaxed);
        if can_fuse_cmp_test_jcc(producer, jcc, self_rip) == 0 || G_DEFER.load(Relaxed) == 0 {
            return 0;
        }
        let (p, j) = (&*producer, &*jcc);
        if !gap.is_null() {
            for o in &p.ops[..2] {
                if u32::from(o.kind) == OPK_REG && insn_writes_reg(gap, u32::from(o.reg)) != 0 {
                    return 0;
                }
            }
            if jcc_gap_ok(gap) == 0 {
                return 0;
            }
            // a trial emission: does the gap instruction have this form here?
            let mut tmpw = [0u32; 128];
            let start = tmpw.as_mut_ptr();
            let mut tb = A64Buf {
                start,
                p: start,
                end: start.add(tmpw.len()),
                overflow: 0,
                sink: 0,
            };
            let saved = *G_EA_CACHE.get();
            let saved_wb = *G_WB.get();
            let saved_lits = G_N_RASLIT.load(Relaxed);
            ea_cache_reset();
            let ok = emit_flag_neutral(&raw mut tb, gap) != 0 && tb.overflow == 0;
            *G_EA_CACHE.get() = saved;
            *G_WB.get() = saved_wb;
            G_N_RASLIT.store(saved_lits, Relaxed);
            if !ok {
                return 0;
            }
        }
        let pre_rec = !gap.is_null() && stack_gap_load_ok(gap) != 0;

        let (d, s) = (&p.ops[0], &p.ops[1]);
        let size = i32::from(d.size);
        let sf = i32::from(size == 8);
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        let cc = u32::from(j.cc);
        let is_cmp = u32::from(p.op) == OP_CMP;
        let taken = j.ops[0].imm;
        let mut fall = j.rip + u64::from(j.len);
        if j.mode32 != 0 {
            fall = u64::from(fall as u32);
        }
        let self_loop = taken == self_rip;
        let mut test_sf = 0;
        // the register a compare with zero branches on, and its width
        let mut cbz: Option<(i32, i32)> = None;
        let cc_is_zero_test = cc == CC_E || cc == CC_NE;
        let mut rec = FusedRec {
            cmp: is_cmp,
            ccop: 0,
            src: JT2,
            dst: JT2,
            imm: None,
            test_bit: -1,
            test_rn: -1,
            test_mask: 0,
        };
        let d_mem = u32::from(d.kind) == OPK_MEM;
        let s_mem = u32::from(s.kind) == OPK_MEM;
        let s_reg = u32::from(s.kind) == OPK_REG;
        let s_imm = u32::from(s.kind) == OPK_IMM;
        let (mut d_in_jt0, mut s_in_jt1) = (false, false);
        if d_mem || s_mem {
            let m = if d_mem { d } else { s };
            let into = if d_mem { JT0 } else { JT1 };
            if emit_mem_load_plain(b, producer, m, size, into) == 0 {
                if emit_mem_ea(b, producer, m, JTA) == 0 {
                    return 0;
                }
                let skip = emit_commpage_guard(b, producer, JTA, exit_sites, n_exits);
                emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
                emit_guest_load_ordered(b, size, into, JTA, JTU);
                patch_guard_skip(skip, a64_label(b));
            }
            if d_mem {
                d_in_jt0 = true;
            } else {
                s_in_jt1 = true;
            }
        }
        let narrow = size == 1 || size == 2;
        let mask: u64 = if size == 1 { 0xff } else { 0xffff };
        let narrow_direct = narrow
            && is_cmp
            && matches!(cc, CC_E | CC_NE | CC_B | CC_AE | CC_A | CC_BE)
            && d.high8 == 0
            && (!s_reg || s.high8 == 0);
        if narrow_direct {
            let rn = JT0;
            if !d_in_jt0 {
                emit_narrow_rd(b, size, dr, JT0);
            }
            rec.src = rn;
            let mut rm = JT1;
            if s_in_jt1 {
                a64_subs_reg(b, 0, A64_ZR as i32, rn, rm, 0);
            } else if s_reg {
                emit_narrow_rd(b, size, sr, JT1);
                a64_subs_reg(b, 0, A64_ZR as i32, rn, rm, 0);
            } else {
                let v = s.imm & mask;
                if v == 0 && cc_is_zero_test {
                    cbz = Some((rn, 0));
                    rm = A64_ZR as i32;
                } else {
                    a64_mov_imm64(b, JT1, v);
                    if v <= 4095 {
                        a64_subs_imm(b, 0, A64_ZR as i32, rn, v as u32);
                    } else {
                        a64_subs_reg(b, 0, A64_ZR as i32, rn, rm, 0);
                    }
                }
            }
            rec.dst = rm;
            rec.ccop = cc_pack(CC_SUB, size, 0);
        } else if narrow && !is_cmp && !d_mem && d.high8 == 0 && s_imm && cc_is_zero_test {
            let v = s.imm & mask;
            let ds = pin_slot(dr);
            let rn = if ds >= 0 { pin_hreg(ds) } else { JT0 };
            if ds < 0 {
                emit_gpr_rd(b, 1, JT0, dr);
            }
            if v != 0 && v & (v - 1) == 0 {
                rec.test_bit = v.trailing_zeros() as i32;
                rec.test_rn = rn;
                rec.test_mask = v;
                test_sf = 0;
            } else if a64_try_ands_imm(b, 0, JT2, rn, v) == 0 {
                a64_mov_imm64(b, JT1, v);
                a64_ands_reg(b, 0, JT2, rn, JT1, 0);
            }
            rec.ccop = cc_pack(CC_LOGIC, size, 0);
        } else if narrow && !is_cmp && !d_mem && !s_mem && s_reg && d.high8 == 0 && s.high8 == 0 && cc_is_zero_test {
            let (ds, ss) = (pin_slot(dr), pin_slot(sr));
            let ra = if ds >= 0 { pin_hreg(ds) } else { JT0 };
            let rb = if ss >= 0 { pin_hreg(ss) } else { JT1 };
            if ds < 0 {
                emit_gpr_rd(b, 1, JT0, dr);
            }
            if ss < 0 && sr != dr {
                emit_gpr_rd(b, 1, JT1, sr);
            }
            if dr == sr {
                a64_try_ands_imm(b, 0, JT2, ra, mask);
            } else {
                a64_and_reg(b, 0, JT2, ra, rb, 0);
                a64_try_ands_imm(b, 0, JT2, JT2, mask);
            }
            rec.ccop = cc_pack(CC_LOGIC, size, 0);
        } else if narrow {
            let sh = 32 - 8 * size;
            if !d_in_jt0 {
                emit_gpr_rd(b, 1, JT0, dr);
                if size == 1 {
                    a64_uxtb(b, JT0, JT0);
                } else {
                    a64_uxth(b, JT0, JT0);
                }
            }
            if s_in_jt1 {
            } else if s_reg {
                emit_gpr_rd(b, 1, JT1, sr);
                if size == 1 {
                    a64_uxtb(b, JT1, JT1);
                } else {
                    a64_uxth(b, JT1, JT1);
                }
            } else {
                a64_mov_imm64(b, JT1, s.imm & mask);
            }
            a64_lsl_imm(b, 0, JTA, JT0, sh);
            a64_lsl_imm(b, 0, JTU, JT1, sh);
            if is_cmp {
                a64_subs_reg(b, 0, A64_ZR as i32, JTA, JTU, 0);
                rec.src = JT0;
                rec.dst = JT1;
                rec.ccop = cc_pack(CC_SUB, size, 0);
            } else {
                a64_ands_reg(b, 0, JT2, JTA, JTU, 0);
                a64_lsr_imm(b, 0, JT2, JT2, sh);
                rec.ccop = cc_pack(CC_LOGIC, size, 0);
            }
        } else if is_cmp {
            let ds = if d_in_jt0 { -1 } else { val_slot(dr) };
            rec.src = if ds >= 0 { pin_hreg(ds) } else { JT0 };
            if ds < 0 && !d_in_jt0 {
                emit_gpr_rd(b, sf, JT0, dr);
            }
            let mut compared = false;
            if s_in_jt1 {
                rec.dst = JT1;
            } else if s_reg && s.high8 == 0 {
                let ss = val_slot(sr);
                rec.dst = if ss >= 0 { pin_hreg(ss) } else { JT1 };
                if ss < 0 {
                    emit_gpr_rd(b, sf, JT1, sr);
                }
            } else if s_imm {
                let mut v = s.imm;
                if sf == 0 {
                    v &= 0xffff_ffff;
                }
                if v == 0 && cc_is_zero_test {
                    cbz = Some((rec.src, sf));
                    rec.dst = A64_ZR as i32;
                } else if v <= 4095 || (v & 0xfff == 0 && v >> 12 <= 4095) {
                    if v <= 4095 {
                        a64_subs_imm(b, sf, A64_ZR as i32, rec.src, v as u32);
                    } else {
                        a64_subs_imm_sh12(b, sf, A64_ZR as i32, rec.src, (v >> 12) as u32);
                    }
                    rec.imm = Some(v);
                    rec.dst = JT1;
                    compared = true;
                } else {
                    a64_mov_imm64(b, JT1, v);
                    rec.dst = JT1;
                }
            } else {
                return 0;
            }
            if !compared && cbz.is_none() {
                a64_subs_reg(b, sf, A64_ZR as i32, rec.src, rec.dst, 0);
            }
            rec.ccop = cc_pack(CC_SUB, size, 0);
        } else {
            let ds = if d_in_jt0 { -1 } else { val_slot(dr) };
            let rn = if ds >= 0 { pin_hreg(ds) } else { JT0 };
            if ds < 0 && !d_in_jt0 {
                emit_gpr_rd(b, sf, JT0, dr);
            }
            if s_in_jt1 {
                a64_ands_reg(b, sf, JT2, rn, JT1, 0);
            } else if s_imm {
                let mut v = s.imm;
                if sf == 0 {
                    v &= 0xffff_ffff;
                }
                if v != 0 && v & (v - 1) == 0 && cc_is_zero_test {
                    rec.test_bit = v.trailing_zeros() as i32;
                    rec.test_rn = rn;
                    rec.test_mask = v;
                    test_sf = sf;
                } else if a64_try_ands_imm(b, sf, JT2, rn, v) == 0 {
                    a64_mov_imm64(b, JT1, v);
                    a64_ands_reg(b, sf, JT2, rn, JT1, 0);
                }
            } else if s_reg && s.high8 == 0 {
                let ss = val_slot(sr);
                let rm = if ss >= 0 { pin_hreg(ss) } else { JT1 };
                if ss < 0 {
                    emit_gpr_rd(b, sf, JT1, sr);
                }
                a64_ands_reg(b, sf, JT2, rn, rm, 0);
            } else {
                return 0;
            }
            rec.ccop = cc_pack(CC_LOGIC, size, 0);
        }
        if pre_rec {
            rec.emit(b);
        }
        if !gap.is_null() {
            let gl = a64_label(b);
            let ok = emit_flag_neutral(b, gap);
            assert!(ok != 0, "flag_neutral_ok admitted an unhandled shape");
            if !gap_label.is_null() {
                *gap_label = gl;
            }
        }
        *jcc_label = a64_label(b);
        let taken_cond = fused_jcc_cond(producer, jcc);
        let test_bit = rec.test_bit;
        let test_rn = rec.test_rn;
        // the branch to the taken side, `off` words away
        let branch = |b: *mut A64Buf, off: i32| {
            if test_bit >= 0 {
                if cc == CC_E {
                    a64_tbz(b, test_rn, test_bit, off);
                } else {
                    a64_tbnz(b, test_rn, test_bit, off);
                }
            } else if let Some((reg, csf)) = cbz {
                if cc == CC_E {
                    a64_cbz(b, csf, reg, off);
                } else {
                    a64_cbnz(b, csf, reg, off);
                }
            } else {
                a64_bcond(b, taken_cond, off);
            }
        };
        let jit = G_XLAT_JIT.load(Relaxed);
        let no_xlive = G_NO_XLIVE.load(Relaxed) != 0;
        let live_at = |rip: u64| no_xlive || xlive_succ_live(jit, rip) != 0;

        if G_JCC_SIDE_MODE.load(Relaxed) != 0 && !self_loop {
            let taken_live = live_at(taken);
            let need_rec = !pre_rec && (G_JCC_SIDE_NEED.load(Relaxed) != 0 || taken_live);
            let rec_after = need_rec && !taken_live;
            let nostub = cached!(bool, getenv(c"OCERZ_NO_RECSTUB").is_some());
            let scratch = |r: i32| (9..=15).contains(&r);
            let rec_stub = !nostub
                && need_rec
                && taken_live
                && G_JCC_SIDE_FALL_NEED.load(Relaxed) == 0
                && is_cmp
                && G_N_SIDE.load(Relaxed) < SIDE_MAX
                && rec.src >= 0
                && rec.dst >= 0
                && !scratch(rec.src)
                && (!scratch(rec.dst) || (rec.imm.is_some() && rec.dst == JT1));
            if need_rec && !rec_after && !rec_stub {
                rec.emit(b);
            }
            if G_N_SIDE.load(Relaxed) >= SIDE_MAX {
                return 0;
            }
            let probe = !need_rec
                && !(G_SPLIT.load(Relaxed) != 0 && G_SPLIT_PROBE.load(Relaxed) == 0)
                && probe_wanted(j.rip, j.rip + u64::from(j.len)) != 0;
            side_exit_add(a64_label(b), j, taken, probe, rec_stub.then_some(rec));
            branch(b, 0);
            if probe {
                let k = G_N_SIDE.load(Relaxed) as usize - 1;
                (&mut *G_SIDE.get())[k].ft_site = a64_label(b);
                a64_b(b, 0);
            }
            if rec_after {
                rec.emit(b);
            }
            return 1;
        }

        if !self_loop {
            let edge_class = body_edge_pin_class();
            let body_edge = i32::from(edge_class >= 0);
            let to_taken = a64_label(b);
            branch(b, 0);

            if !pre_rec && live_at(fall) {
                rec.emit_known(b, cc == CC_E);
            }
            let pb_fall =
                emit_static_chain_tail(b, fall, i32::from(fall <= self_rip), body_edge, epilogue_sites, n_epi);

            let taken_label = a64_label(b);
            if test_bit >= 0 {
                a64_patch_tbz(to_taken, taken_label);
            } else if cbz.is_some() {
                a64_patch_cbz(to_taken, taken_label);
            } else {
                a64_patch_bcond(to_taken, taken_label);
            }
            let taken_rec = !pre_rec && live_at(taken);
            if taken_rec {
                rec.emit_known(b, cc != CC_E);
            }
            let pb_taken =
                emit_static_chain_tail(b, taken, i32::from(taken <= self_rip), body_edge, epilogue_sites, n_epi);

            set_jcc_edge(0, fall, pb_fall, edge_class);
            set_jcc_edge(1, taken, pb_taken, edge_class);
            set_jcc_cond_site(1, cond_short_site(to_taken, i32::from(taken_rec), body_edge));
            G_N_JCC_EDGES.store(2, Relaxed);
            return 1;
        }

        let loop_entry = G_LOOP_ENTRY.load(Relaxed);
        if loop_entry.is_null() {
            return 0;
        }

        l0_fixed_backedge(b);
        let mut tb_ok = false;
        if test_bit >= 0 {
            let reach = loop_entry.offset_from(a64_label(b));
            tb_ok = (-(1 << 13)..(1 << 13)).contains(&reach);
            if !tb_ok && a64_try_ands_imm(b, test_sf, JT2, test_rn, rec.test_mask) == 0 {
                a64_mov_imm64(b, JT1, rec.test_mask);
                a64_ands_reg(b, test_sf, JT2, test_rn, JT1, 0);
            }
        }
        let patch = a64_label(b);
        G_STOP_PATCH.store(patch, Relaxed);
        let off = loop_entry.offset_from(patch) as i32;
        if test_bit >= 0 && !tb_ok {
            a64_bcond(b, taken_cond, off);
        } else {
            branch(b, off);
        }
        stop_flush_note();
        l0_fixed_fallthrough(b);
        fpb_emit_exit_check(b);

        if !pre_rec && live_at(fall) {
            rec.emit_known(b, cc == CC_E);
        }
        {
            let edge_class = body_edge_pin_class();
            let body_edge = i32::from(edge_class >= 0);
            let pb_fall =
                emit_static_chain_tail(b, fall, i32::from(fall <= self_rip), body_edge, epilogue_sites, n_epi);
            set_jcc_edge(0, fall, pb_fall, edge_class);
            G_N_JCC_EDGES.store(1, Relaxed);
        }

        emit_stop_target(b);
        if !pre_rec && live_at(taken) {
            rec.emit_known(b, cc != CC_E);
        }
        emit_set_rip(b, taken);
        emit_step_epilogue_branch(b, epilogue_sites, n_epi);
    }
    1
}

/// Port of C `can_fuse_incdec_jcc` (src/jit.c:18527).
///
/// # Safety
///
/// `producer` and `jcc` valid.
pub(super) unsafe fn can_fuse_incdec_jcc(producer: *const X86Insn, jcc: *const X86Insn) -> i32 {
    use crate::decode::{CC_E, CC_NE, OP_DEC, OP_INC, OP_JCC, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    let (p, j) = unsafe { (&*producer, &*jcc) };
    let cc = u32::from(j.cc);
    let op = u32::from(p.op);
    if G_NO_JCCFUSE.load(Relaxed) != 0
        || G_NO_REGFLAGS.load(Relaxed) != 0
        || G_NO_CHAIN.load(Relaxed) != 0
        || G_NO_JCCLINK.load(Relaxed) != 0
        || u32::from(j.op) != OP_JCC
        || u32::from(j.ops[0].kind) != OPK_IMM
        || (cc != CC_E && cc != CC_NE)
        || (op != OP_INC && op != OP_DEC)
    {
        return 0;
    }
    let d = &p.ops[0];
    i32::from(u32::from(d.kind) == OPK_REG && d.high8 == 0 && (d.size == 4 || d.size == 8))
}

/// Port of C `emit_incdec_jcc_arm` (src/jit.c:18539): one arm of a fused inc or dec and jcc: the flags recorded when
/// `target` reads them, then the chain tail to it.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
pub(super) unsafe fn emit_incdec_jcc_arm(
    b: *mut A64Buf,
    producer: *const X86Insn,
    target: u64,
    poll: i32,
    body_edge: i32,
    mut cf_reg: i32,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    recorded: *mut i32,
) -> *mut u32 {
    use crate::flags::{CC_DEC, CC_INC, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        let live = if G_NO_XLIVE.load(Relaxed) != 0 {
            crate::flags_live::FL_ALL
        } else {
            xlive_succ_live(G_XLAT_JIT.load(Relaxed), target)
        };
        if !recorded.is_null() {
            *recorded = i32::from(live != 0);
        }
        if live != 0 {
            let p = &*producer;
            let d = &p.ops[0];
            if cf_reg < 0 {
                emit_materialize(b);
                a64_ldr(b, 8, JTT, 20, RF_OFF);
                a64_ubfx(b, 1, JT0, JTT, 0, 1);
                cf_reg = JT0;
            }
            emit_gpr_rd(b, 1, JT1, u32::from(d.reg));
            let kind = if u32::from(p.op) == crate::decode::OP_INC {
                CC_INC
            } else {
                CC_DEC
            };
            emit_defer_flags(b, cc_pack(kind, i32::from(d.size), 0), cf_reg, JT1);
        }
        emit_static_chain_tail(b, target, poll, body_edge, epilogue_sites, n_epi)
    }
}

/// Port of C `emit_incdec_jcc` (src/jit.c:18567): an inc or dec and the je or jne after it.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
pub(super) unsafe fn emit_incdec_jcc(
    b: *mut A64Buf,
    producer: *const X86Insn,
    jcc: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    jcc_label: *mut *mut u32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if can_fuse_incdec_jcc(producer, jcc) == 0 || G_DEFER.load(Relaxed) == 0 {
            return 0;
        }
        let (p, j) = (&*producer, &*jcc);
        emit_incdec_s(b, p);

        *jcc_label = a64_label(b);
        let taken_cond = if u32::from(j.cc) == crate::decode::CC_E {
            A64_EQ
        } else {
            A64_NE
        } as i32;
        let taken = j.ops[0].imm;
        let fall = jcc_fall(j);
        let edge_class = body_edge_pin_class();
        let body_edge = i32::from(edge_class >= 0);
        let self_rip = G_SELF_RIP.load(Relaxed);
        // A block that loops on itself goes straight back to its loop entry, as emit_jcc's and emit_cmp_test_jcc's
        // do, when its head reads none of the flags the inc or dec leaves.  As a chained edge it went to the block's
        // body entry instead and ran whatever stands before the loop entry, the hoists' checks and the fixed lanes'
        // setup, every time round.  OCERZ_NO_INCDEC_LOOP=1 chains it again.
        if taken == self_rip
            && !G_LOOP_ENTRY.load(Relaxed).is_null()
            && G_NO_XLIVE.load(Relaxed) == 0
            && xlive_succ_live(G_XLAT_JIT.load(Relaxed), taken) == 0
            && !env_set!(c"OCERZ_NO_INCDEC_LOOP")
        {
            emit_loop_back(b, Some(taken_cond));
            let pb = emit_incdec_jcc_arm(
                b,
                producer,
                fall,
                i32::from(fall <= self_rip),
                body_edge,
                -1,
                epilogue_sites,
                n_epi,
                core::ptr::null_mut(),
            );
            set_jcc_edge(0, fall, pb, edge_class);
            G_N_JCC_EDGES.store(1, Relaxed);
            emit_stop_target(b);
            emit_set_rip(b, taken);
            emit_step_epilogue_branch(b, epilogue_sites, n_epi);
            return 1;
        }
        // Both arms leave the block, the taken one too when it is the block's own head: the fixed lanes go back to
        // their registers first.  The loop that calls this skips its own flush before the last two instructions of a
        // block with fixed lanes, and without this one a double carried round addsd; dec; jnz came out wrong.
        l0_flush_all(b);
        emit_incdec_both_arms(b, producer, j, fall, -1, epilogue_sites, n_epi);
    }
    1
}

/// Port of C `emit_arith_incdec_jcc` (src/jit.c:18666): an add or sub whose CF alone is read, the inc or dec after it,
/// and the je or jne.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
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
    use crate::cpu::{CF, RSP};
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let (a, i, j) = (&*arith, &*incdec, &*jcc);
        let (aop, iop) = (u32::from(a.op), u32::from(i.op));
        let cc = u32::from(j.cc);
        if G_DEFER.load(Relaxed) == 0
            || G_NO_JCCFUSE.load(Relaxed) != 0
            || G_NO_REGFLAGS.load(Relaxed) != 0
            || G_NO_CHAIN.load(Relaxed) != 0
            || G_NO_JCCLINK.load(Relaxed) != 0
            || arith_need != CF
            || (aop != OP_ADD && aop != OP_SUB)
            || (iop != OP_INC && iop != OP_DEC)
            || u32::from(j.op) != OP_JCC
            || (cc != CC_E && cc != CC_NE)
            || u32::from(j.ops[0].kind) != OPK_IMM
            || a.lock != 0
            || i.lock != 0
            || a.rip + u64::from(a.len) != i.rip
            || i.rip + u64::from(i.len) != j.rip
        {
            return 0;
        }
        let (d, s, id) = (&a.ops[0], &a.ops[1], &i.ops[0]);
        let (dr, sr, ir) = (u32::from(d.reg), u32::from(s.reg), u32::from(id.reg));
        let s_reg = u32::from(s.kind) == OPK_REG;
        if a.nops != 2
            || i.nops != 1
            || u32::from(d.kind) != OPK_REG
            || u32::from(id.kind) != OPK_REG
            || d.high8 != 0
            || id.high8 != 0
            || (d.size != 4 && d.size != 8)
            || id.size != d.size
            || ir == dr
        {
            return 0;
        }
        if rsp_is_ptr() != 0 && (dr == RSP || ir == RSP || (s_reg && sr == RSP)) {
            return 0;
        }
        if s_reg {
            if s.high8 != 0 || s.size != d.size {
                return 0;
            }
        } else if u32::from(s.kind) != OPK_IMM || s.size != d.size {
            return 0;
        }

        let sf = i32::from(d.size == 8);
        let ds = pin_slot(dr);
        let rn = if ds >= 0 { pin_hreg(ds) } else { JT2 };
        if ds < 0 {
            emit_gpr_rd(b, sf, rn, dr);
        }

        let mut emitted = false;
        let mut rm = JT1;
        if !s_reg {
            let mut v = s.imm;
            if sf == 0 {
                v &= 0xffff_ffff;
            }
            if v <= 4095 {
                if aop == OP_ADD {
                    a64_adds_imm(b, sf, rn, rn, v as u32);
                } else {
                    a64_subs_imm(b, sf, rn, rn, v as u32);
                }
                emitted = true;
            } else {
                a64_mov_imm64(b, JT1, v);
            }
        } else {
            let ss = pin_slot(sr);
            if sr == dr {
                rm = rn;
            } else if ss >= 0 {
                rm = pin_hreg(ss);
            } else {
                emit_gpr_rd(b, sf, JT1, sr);
            }
        }
        if !emitted {
            if aop == OP_ADD {
                a64_adds_reg(b, sf, rn, rn, rm, 0);
            } else {
                a64_subs_reg(b, sf, rn, rn, rm, 0);
            }
        }
        if ds < 0 {
            emit_gpr_wr(b, rn, dr);
        }
        a64_cset(b, JT0, if aop == OP_ADD { A64_CS } else { A64_CC } as i32);

        *incdec_label = a64_label(b);
        let ids = pin_slot(ir);
        let ird = if ids >= 0 { pin_hreg(ids) } else { JT2 };
        if ids < 0 {
            emit_gpr_rd(b, sf, ird, ir);
        }
        if iop == OP_INC {
            a64_adds_imm(b, sf, ird, ird, 1);
        } else {
            a64_subs_imm(b, sf, ird, ird, 1);
        }
        if ids < 0 {
            emit_gpr_wr(b, ird, ir);
        }

        *jcc_label = a64_label(b);
        l0_flush_all(b); // as emit_incdec_jcc: both arms leave the block
        emit_incdec_both_arms(b, incdec, j, jcc_fall(j), JT0, epilogue_sites, n_epi);
    }
    1
}

/// Port of C `emit_logic_jmp_incdec_jcc` (src/jit.c:18790): a logic op, a jmp, and the inc or dec and jcc it lands on.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
pub(super) unsafe fn emit_logic_jmp_incdec_jcc(
    b: *mut A64Buf,
    logic: *const X86Insn,
    jmp: *const X86Insn,
    logic_need: u64,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    jmp_label: *mut *mut u32,
) -> i32 {
    use crate::decode::*;
    if G_XLAT_MODE32.load(Relaxed) != 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let (lg, jp) = (&*logic, &*jmp);
        let lop = u32::from(lg.op);
        if G_DEFER.load(Relaxed) == 0
            || G_NO_JCCFUSE.load(Relaxed) != 0
            || G_NO_REGFLAGS.load(Relaxed) != 0
            || G_NO_CHAIN.load(Relaxed) != 0
            || G_NO_JCCLINK.load(Relaxed) != 0
            || G_PIN_CLASS.load(Relaxed) != 1
            || logic_need != crate::cpu::CF
            || (lop != OP_AND && lop != OP_OR && lop != OP_XOR)
            || lg.lock != 0
            || u32::from(jp.op) != OP_JMP
            || u32::from(jp.ops[0].kind) != OPK_IMM
            || lg.rip + u64::from(lg.len) != jp.rip
        {
            return 0;
        }

        let mut target = [X86Insn::default(); 2];
        if decode_block_prefix(jp.ops[0].imm, target.as_mut_ptr(), 2) != 2
            || can_fuse_incdec_jcc(&target[0], &target[1]) == 0
        {
            return 0;
        }

        let (ld, ls) = (&lg.ops[0], &lg.ops[1]);
        if lg.nops != 2
            || u32::from(ld.kind) != OPK_REG
            || ld.high8 != 0
            || (ld.size != 4 && ld.size != 8)
            || ls.size != ld.size
        {
            return 0;
        }
        if u32::from(ls.kind) == OPK_REG {
            if ls.high8 != 0 {
                return 0;
            }
        } else if u32::from(ls.kind) != OPK_IMM {
            return 0;
        }

        if emit_arith(b, logic, 0) == 0 {
            return 0;
        }
        *jmp_label = a64_label(b);

        let (incdec, jcc) = (&target[0], &target[1]);
        emit_incdec_s(b, incdec);
        let fall = jcc.rip + u64::from(jcc.len);
        l0_flush_all(b);
        emit_incdec_both_arms(b, incdec, jcc, fall, A64_ZR as i32, epilogue_sites, n_epi);
    }
    1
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

/// Port of C `decode_ifconv_block` (src/jit.c:18904): a whole block of at most `cap` instructions at `rip`; 0 when it
/// is longer or cannot be read.
///
/// # Safety
///
/// `out` holds `cap` instructions; under the JIT lock.
pub(super) unsafe fn decode_ifconv_block(rip: u64, out: *mut X86Insn, cap: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let n = decode_block_prefix(rip, out, cap);
        let terminated = n > 0 && is_terminator(u32::from((*out.add(n as usize - 1)).op)) != 0;
        if terminated { n } else { 0 }
    }
}

/// Port of C `ifconv_test_bit` (src/jit.c:18932): a test of one register bit and the je or jne after it.
///
/// # Safety
///
/// `test`, `jcc` and `bit` valid.
pub(super) unsafe fn ifconv_test_bit(test: *const X86Insn, jcc: *const X86Insn, bit: *mut i32) -> i32 {
    use crate::decode::{CC_E, CC_NE, OP_JCC, OP_TEST, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    let (t, j) = unsafe { (&*test, &*jcc) };
    let cc = u32::from(j.cc);
    if u32::from(t.op) != OP_TEST
        || t.lock != 0
        || t.nops != 2
        || u32::from(j.op) != OP_JCC
        || u32::from(j.ops[0].kind) != OPK_IMM
        || (cc != CC_E && cc != CC_NE)
        || t.rip + u64::from(t.len) != j.rip
    {
        return 0;
    }
    let (d, s) = (&t.ops[0], &t.ops[1]);
    if u32::from(d.kind) != OPK_REG
        || d.high8 != 0
        || (d.size != 4 && d.size != 8)
        || u32::from(s.kind) != OPK_IMM
        || s.size != d.size
    {
        return 0;
    }
    let mask = s.imm & if d.size == 8 { u64::MAX } else { 0xffff_ffff };
    if !mask.is_power_of_two() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe { *bit = mask.trailing_zeros() as i32 };
    1
}

/// Port of C `ifconv_direct_latch` (src/jit.c:18953): an add or sub of a constant, an inc or dec, and the branch back
/// to the loop.
///
/// # Safety
///
/// `p` holds three instructions; `latch_rip` and `exit_rip` valid.
pub(super) unsafe fn ifconv_direct_latch(
    p: *const X86Insn,
    loop_rip: u64,
    latch_rip: *mut u64,
    exit_rip: *mut u64,
) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let [arith, latch, jcc] = unsafe { *p.cast::<[X86Insn; 3]>() };
    let (ad, als, ld) = (&arith.ops[0], &arith.ops[1], &latch.ops[0]);
    let (aop, lop, cc) = (u32::from(arith.op), u32::from(latch.op), u32::from(jcc.cc));
    if (aop != OP_ADD && aop != OP_SUB)
        || arith.lock != 0
        || arith.nops != 2
        || u32::from(ad.kind) != OPK_REG
        || ad.high8 != 0
        || (ad.size != 4 && ad.size != 8)
        || u32::from(als.kind) != OPK_IMM
        || als.size != ad.size
        || (lop != OP_INC && lop != OP_DEC)
        || latch.lock != 0
        || latch.nops != 1
        || u32::from(ld.kind) != OPK_REG
        || ld.high8 != 0
        || (ld.size != 4 && ld.size != 8)
        || u32::from(jcc.op) != OP_JCC
        || u32::from(jcc.ops[0].kind) != OPK_IMM
        || (cc != CC_E && cc != CC_NE)
        || arith.rip + u64::from(arith.len) != latch.rip
        || latch.rip + u64::from(latch.len) != jcc.rip
    {
        return 0;
    }
    let taken = jcc.ops[0].imm;
    let fall = jcc.rip + u64::from(jcc.len);
    let taken_self = taken == loop_rip;
    if taken_self == (fall == loop_rip) {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        *latch_rip = latch.rip;
        *exit_rip = if taken_self { fall } else { taken };
    }
    1
}

/// Port of C `ifconv_simple_path` (src/jit.c:18988): an inc or dec of the accumulator, then the latch.
///
/// # Safety
///
/// `p` holds two instructions.
pub(super) unsafe fn ifconv_simple_path(p: *const X86Insn, latch_rip: u64, acc: u32, size: u32) -> i32 {
    use crate::decode::{OP_DEC, OP_INC, OPK_REG};
    // SAFETY: per the contract.
    let [step, jmp] = unsafe { *p.cast::<[X86Insn; 2]>() };
    let d = &step.ops[0];
    let op = u32::from(step.op);
    i32::from(
        (op == OP_INC || op == OP_DEC)
            && step.lock == 0
            && step.nops == 1
            && u32::from(d.kind) == OPK_REG
            && d.high8 == 0
            && u32::from(d.reg) == acc
            && u32::from(d.size) == size
            && is_jmp_to(&jmp, latch_rip),
    )
}

/// Port of C `ifconv_complex_path` (src/jit.c:19000): a mov, a shr and a xor into the accumulator, then the latch.
///
/// # Safety
///
/// `p` holds four instructions.
pub(super) unsafe fn ifconv_complex_path(p: *const X86Insn, latch_rip: u64, acc: u32, size: u32) -> i32 {
    use crate::decode::{OP_MOV, OP_SHR, OP_XOR, OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    let [mov, shr, xor, jmp] = unsafe { *p.cast::<[X86Insn; 4]>() };
    let (md, ms) = (&mov.ops[0], &mov.ops[1]);
    let (sd, ss) = (&shr.ops[0], &shr.ops[1]);
    let (xd, xs) = (&xor.ops[0], &xor.ops[1]);
    let reg = |o: &X86Operand| u32::from(o.kind) == OPK_REG && o.high8 == 0;
    let sized = |o: &X86Operand| u32::from(o.size) == size;
    let ok = u32::from(mov.op) == OP_MOV
        && mov.lock == 0
        && mov.nops == 2
        && reg(md)
        && reg(ms)
        && u32::from(md.reg) != acc
        && sized(md)
        && sized(ms)
        && u32::from(shr.op) == OP_SHR
        && shr.lock == 0
        && shr.nops == 2
        && reg(sd)
        && sd.reg == md.reg
        && sized(sd)
        && u32::from(ss.kind) == OPK_IMM
        && u32::from(xor.op) == OP_XOR
        && xor.lock == 0
        && xor.nops == 2
        && reg(xd)
        && reg(xs)
        && u32::from(xd.reg) == acc
        && sized(xd)
        && xs.reg == md.reg
        && sized(xs)
        && is_jmp_to(&jmp, latch_rip);
    i32::from(ok)
}

/// Port of C `match_ifconv_diamond` (src/jit.c:19027): the two-level bit test of a CRC-like loop, as one straight line.
///
/// # Safety
///
/// `test` and `jcc` valid, `m` writable; under the JIT lock.
pub(super) unsafe fn match_ifconv_diamond(test: *const X86Insn, jcc: *const X86Insn, m: *mut IfConvDiamond) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        core::ptr::write_bytes(m, 0, 1);
        let m = &mut *m;
        if G_DEFER.load(Relaxed) == 0
            || G_NO_JCCFUSE.load(Relaxed) != 0
            || G_NO_REGFLAGS.load(Relaxed) != 0
            || G_NO_CHAIN.load(Relaxed) != 0
            || G_NO_JCCLINK.load(Relaxed) != 0
            || G_PIN_CLASS.load(Relaxed) != 1
            || G_LOOP_ENTRY.load(Relaxed).is_null()
            || ifconv_test_bit(test, jcc, &raw mut m.first_bit) == 0
        {
            return 0;
        }
        let (t, j) = (&*test, &*jcc);
        let self_rip = G_SELF_RIP.load(Relaxed);
        let first_succ = [j.rip + u64::from(j.len), j.ops[0].imm];
        for direct_taken in 0..2 {
            let direct_rip = first_succ[direct_taken];
            let nested_rip = first_succ[1 - direct_taken];
            let mut latch_rip = 0;
            let mut exit_rip = 0;
            if decode_ifconv_block(direct_rip, m.direct.as_mut_ptr(), 3) != 3
                || ifconv_direct_latch(m.direct.as_ptr(), self_rip, &raw mut latch_rip, &raw mut exit_rip) == 0
                || decode_ifconv_block(nested_rip, m.nested.as_mut_ptr(), 2) != 2
                || ifconv_test_bit(&m.nested[0], &m.nested[1], &raw mut m.nested_bit) == 0
            {
                continue;
            }

            let acc = m.direct[0].ops[0];
            let (ar, asize) = (u32::from(acc.reg), u32::from(acc.size));
            let nested_succ = [m.nested[1].rip + u64::from(m.nested[1].len), m.nested[1].ops[0].imm];
            for simple_taken in 0..2 {
                let simple_rip = nested_succ[simple_taken];
                let complex_rip = nested_succ[1 - simple_taken];
                if decode_ifconv_block(simple_rip, m.simple.as_mut_ptr(), 2) != 2
                    || ifconv_simple_path(m.simple.as_ptr(), latch_rip, ar, asize) == 0
                    || decode_ifconv_block(complex_rip, m.complex.as_mut_ptr(), 4) != 4
                    || ifconv_complex_path(m.complex.as_ptr(), latch_rip, ar, asize) == 0
                {
                    continue;
                }

                let regs = [
                    t.ops[0].reg,
                    m.nested[0].ops[0].reg,
                    acc.reg,
                    m.complex[0].ops[0].reg,
                    m.complex[0].ops[1].reg,
                    m.direct[1].ops[0].reg,
                ];
                if regs.iter().any(|&r| val_slot(u32::from(r)) < 0) {
                    continue;
                }

                m.direct_is_taken = direct_taken as i32;
                m.simple_is_taken = simple_taken as i32;
                m.exit_rip = exit_rip;
                return 1;
            }
        }
    }
    0
}

/// Port of C `emit_ifconv_diamond` (src/jit.c:19084): the matched diamond, its branches as conditional selects.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
pub(super) unsafe fn emit_ifconv_diamond(
    b: *mut A64Buf,
    test: *const X86Insn,
    jcc: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
    jcc_label: *mut *mut u32,
) -> i32 {
    use crate::decode::{CC_E, CC_NE, OP_ADD, OP_INC};
    use crate::flags::{CC_DEC, CC_INC, cc_pack};
    if G_XLAT_MODE32.load(Relaxed) != 0 {
        return 0;
    }
    // SAFETY: per the contract; an all-zero IfConvDiamond is valid.
    unsafe {
        let mut m: IfConvDiamond = core::mem::zeroed();
        if match_ifconv_diamond(test, jcc, &raw mut m) == 0 {
            return 0;
        }
        let (t, j) = (&*test, &*jcc);
        let [arith, latch, latch_jcc] = m.direct;
        let simple = m.simple[0];
        let acc = &arith.ops[0];
        let tmp = &m.complex[0].ops[0];
        let src = &m.complex[0].ops[1];
        let ld = &latch.ops[0];
        let sf = i32::from(acc.size == 8);
        let hreg = |o: &X86Operand| pin_hreg(pin_slot(u32::from(o.reg)));
        let (acc_hr, tmp_hr, src_hr, latch_hr) = (hreg(acc), hreg(tmp), hreg(src), hreg(ld));
        let adds = u32::from(arith.op) == OP_ADD;

        a64_ubfx(b, 1, JT0, hreg(&t.ops[0]), m.first_bit, 1);
        *jcc_label = a64_label(b);
        a64_ubfx(b, 1, JT1, hreg(&m.nested[0].ops[0]), m.nested_bit, 1);

        let imm = arith.ops[1].imm & if sf != 0 { u64::MAX } else { 0xffff_ffff };
        if imm <= 4095 {
            if adds {
                a64_adds_imm(b, sf, JT2, acc_hr, imm as u32);
            } else {
                a64_subs_imm(b, sf, JT2, acc_hr, imm as u32);
            }
        } else {
            a64_mov_imm64(b, JTT, imm);
            if adds {
                a64_adds_reg(b, sf, JT2, acc_hr, JTT, 0);
            } else {
                a64_subs_reg(b, sf, JT2, acc_hr, JTT, 0);
            }
        }
        a64_cset(b, JTF, if adds { A64_CS } else { A64_CC } as i32);

        if u32::from(simple.op) == OP_INC {
            a64_add_imm(b, sf, JTT, acc_hr, 1);
        } else {
            a64_sub_imm(b, sf, JTT, acc_hr, 1);
        }

        let shift = m.complex[1].ops[1].imm as u32 & if sf != 0 { 63 } else { 31 };
        a64_lsr_imm(b, sf, JTU, src_hr, shift as i32);
        a64_eor_reg(b, sf, JTA, acc_hr, JTU, 0);

        let pick = |nonzero: bool| if nonzero { A64_NE } else { A64_EQ } as i32;
        let simple_on_nonzero = (u32::from(m.nested[1].cc) == CC_NE) == (m.simple_is_taken != 0);
        let simple_cond = pick(simple_on_nonzero);
        a64_subs_imm(b, 1, A64_ZR as i32, JT1, 0);
        a64_csel(b, sf, JTA, JTT, JTA, simple_cond);
        a64_csel(b, sf, JTU, tmp_hr, JTU, simple_cond);

        let direct_on_nonzero = (u32::from(j.cc) == CC_NE) == (m.direct_is_taken != 0);
        let direct_cond = pick(direct_on_nonzero);
        a64_subs_imm(b, 1, A64_ZR as i32, JT0, 0);
        a64_csel(b, sf, acc_hr, JT2, JTA, direct_cond);
        a64_csel(b, sf, tmp_hr, tmp_hr, JTU, direct_cond);
        a64_csel(b, 1, JT0, JTF, A64_ZR as i32, direct_cond);

        let lsf = i32::from(ld.size == 8);
        let inc = u32::from(latch.op) == OP_INC;
        if inc {
            a64_adds_imm(b, lsf, latch_hr, latch_hr, 1);
        } else {
            a64_subs_imm(b, lsf, latch_hr, latch_hr, 1);
        }

        let self_rip = G_SELF_RIP.load(Relaxed);
        let latch_taken = latch_jcc.ops[0].imm;
        let taken_cond = if u32::from(latch_jcc.cc) == CC_E {
            A64_EQ
        } else {
            A64_NE
        } as i32;
        let self_cond = if latch_taken == self_rip {
            taken_cond
        } else {
            a64_inv(taken_cond)
        };
        emit_loop_back(b, Some(self_cond));

        let edge_class = body_edge_pin_class();
        let body_edge = i32::from(edge_class >= 0);
        let pb_exit = emit_incdec_jcc_arm(
            b,
            &latch,
            m.exit_rip,
            i32::from(m.exit_rip <= self_rip),
            body_edge,
            JT0,
            epilogue_sites,
            n_epi,
            core::ptr::null_mut(),
        );

        emit_stop_target(b);
        emit_gpr_rd(b, 1, JT1, u32::from(ld.reg));
        emit_defer_flags(
            b,
            cc_pack(if inc { CC_INC } else { CC_DEC }, i32::from(ld.size), 0),
            JT0,
            JT1,
        );
        a64_mov_imm64(b, JT2, self_rip);
        a64_str(b, 8, JT2, 20, RIP_OFF);
        emit_materialize(b);
        emit_step_epilogue_branch(b, epilogue_sites, n_epi);

        set_jcc_edge(0, m.exit_rip, pb_exit, edge_class);
        G_N_JCC_EDGES.store(1, Relaxed);
    }
    1
}

/// Port of C `emit_jcc` (src/jit.c:19201): a jcc ending the block.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
pub(super) unsafe fn emit_jcc(
    b: *mut A64Buf,
    insn: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if u32::from(x.op) != crate::decode::OP_JCC {
            return 0;
        }
        let cc = u32::from(x.cc);
        let taken = x.ops[0].imm;
        let fall = jcc_fall(x);
        let self_rip = G_SELF_RIP.load(Relaxed);
        let no_chain = G_NO_CHAIN.load(Relaxed) != 0;

        let self_loop = !no_chain && !G_LOOP_ENTRY.load(Relaxed).is_null() && taken == self_rip;
        let two_way = !self_loop && !no_chain && G_NO_JCCLINK.load(Relaxed) == 0;
        G_CC_WANT_CBZ.store(i32::from(two_way), Relaxed);
        emit_cc_predicate_ex(b, cc, i32::from(two_way || self_loop));
        G_CC_WANT_CBZ.store(0, Relaxed);
        let direct = if two_way || self_loop {
            G_CC_DIRECT.load(Relaxed)
        } else {
            -1
        };
        if self_loop && direct >= 0 {
            emit_loop_back(b, Some(direct));
            let edge_class = body_edge_pin_class();
            let body_edge = i32::from(edge_class >= 0);
            let pb_fall =
                emit_static_chain_tail(b, fall, i32::from(fall <= self_rip), body_edge, epilogue_sites, n_epi);
            set_jcc_edge(0, fall, pb_fall, edge_class);
            G_N_JCC_EDGES.store(1, Relaxed);
            emit_stop_target(b);
            emit_set_rip(b, taken);
            emit_materialize(b);
            emit_step_epilogue_branch(b, epilogue_sites, n_epi);
            return 1;
        }
        if !two_way {
            a64_mov_imm64(b, JT1, fall);
            a64_mov_imm64(b, JT2, taken);
            a64_csel(b, 1, JT0, JT2, JT1, A64_NE as i32);
            a64_str(b, 8, JT0, 20, RIP_OFF);
        }

        if self_loop {
            a64_mov_imm64(b, JT1, self_rip);
            a64_subs_reg(b, 1, A64_ZR as i32, JT0, JT1, 0);
            emit_loop_back(b, Some(A64_EQ as i32));
            let edge_class = body_edge_pin_class();
            let body_edge = i32::from(edge_class >= 0);
            let pb_fall =
                emit_static_chain_tail(b, fall, i32::from(fall <= self_rip), body_edge, epilogue_sites, n_epi);
            set_jcc_edge(0, fall, pb_fall, edge_class);
            G_N_JCC_EDGES.store(1, Relaxed);
            emit_stop_target(b);
            emit_step_epilogue_branch(b, epilogue_sites, n_epi);
            return 1;
        }

        if two_way {
            let edge_class = body_edge_pin_class();
            let body_edge = i32::from(edge_class >= 0);
            let to_taken = a64_label(b);
            let cbz_reg = G_CC_CBZ_REG.load(Relaxed);
            if cbz_reg >= 0 {
                let csf = G_CC_CBZ_SF.load(Relaxed);
                if G_CC_CBZ_NZ.load(Relaxed) != 0 {
                    a64_cbnz(b, csf, cbz_reg, 0);
                } else {
                    a64_cbz(b, csf, cbz_reg, 0);
                }
            } else {
                a64_bcond(b, if direct >= 0 { direct } else { A64_NE as i32 }, 0);
            }

            let pb_fall =
                emit_static_chain_tail(b, fall, i32::from(fall <= self_rip), body_edge, epilogue_sites, n_epi);

            let ltaken = a64_label(b);
            if *to_taken & 0x7e00_0000 == 0x3400_0000 {
                a64_patch_cbz(to_taken, ltaken);
            } else {
                a64_patch_bcond(to_taken, ltaken);
            }
            let pb_taken =
                emit_static_chain_tail(b, taken, i32::from(taken <= self_rip), body_edge, epilogue_sites, n_epi);
            set_jcc_edge(0, fall, pb_fall, edge_class);
            set_jcc_edge(1, taken, pb_taken, edge_class);
            set_jcc_cond_site(1, cond_short_site(to_taken, 0, body_edge));
            G_N_JCC_EDGES.store(2, Relaxed);
            return 1;
        }

        emit_step_epilogue_branch(b, epilogue_sites, n_epi);
    }
    1
}

/// Port of C `jmp_inline_enabled` (src/jit.c:19320).
pub(super) fn jmp_inline_enabled() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_NO_INLINE_JMP").is_none()))
}

/// Port of C `emit_jmp` (src/jit.c:19328): a direct jmp ending the block.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
pub(super) unsafe fn emit_jmp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if u32::from(x.op) != crate::decode::OP_JMP || jmp_inline_enabled() == 0 {
            return 0;
        }
        if u32::from(x.ops[0].kind) != crate::decode::OPK_IMM {
            return 0;
        }
        let target = x.ops[0].imm;
        let self_rip = G_SELF_RIP.load(Relaxed);
        let no_chain = G_NO_CHAIN.load(Relaxed) != 0;

        if !no_chain && !G_LOOP_ENTRY.load(Relaxed).is_null() && target == self_rip {
            emit_loop_back(b, None);
            emit_stop_target(b);
            emit_set_rip(b, target);
            emit_step_epilogue_branch(b, epilogue_sites, n_epi);
            return 1;
        }

        if !no_chain {
            let edge_class = body_edge_pin_class();
            let body_edge = i32::from(edge_class >= 0);
            let pb = emit_static_chain_tail(
                b,
                target,
                i32::from(target <= self_rip),
                body_edge,
                epilogue_sites,
                n_epi,
            );
            set_jcc_edge(0, target, pb, edge_class);
            G_N_JCC_EDGES.store(1, Relaxed);
            return 1;
        }

        emit_set_rip(b, target);
        emit_step_epilogue_branch(b, epilogue_sites, n_epi);
    }
    1
}

/// Port of C `callret_inline_enabled` (src/jit.c:19377).
pub(super) fn callret_inline_enabled() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_NO_INLINE_CALLRET").is_none()))
}

/// Port of C `ras_body_only` (src/jit.c:19385): whether the shadow stack holds body entries only.
pub(super) fn ras_body_only() -> i32 {
    i32::from(
        fullpin_enabled() != 0
            && G_NO_REGFLAGS.load(Relaxed) == 0
            && stack_plain_access_ok() != 0
            && stack_fast() != 0
            && G_NO_CHAIN.load(Relaxed) == 0
            && G_NO_RAS.load(Relaxed) == 0,
    )
}

/// Port of C `ras_entry_for` (src/jit.c:19390): the host address a return to `blk` goes to, bit 0 set for a body
/// entry among plain ones.
///
/// # Safety
///
/// `blk` null or a live block.
pub(super) unsafe fn ras_entry_for(blk: *const JitBlock) -> *mut c_void {
    // SAFETY: per the contract.
    unsafe {
        if blk.is_null() || (*blk).code.is_none() {
            return core::ptr::null_mut();
        }
        let blk = &*blk;
        let body = blk.pin_class == 3 && !blk.body_code.is_null();
        if ras_body_only() != 0 {
            return if body {
                blk.body_code.cast()
            } else {
                core::ptr::null_mut()
            };
        }
        if body {
            return (blk.body_code as usize | 1) as *mut c_void;
        }
        blk.code.map_or(core::ptr::null_mut(), |f| f as *mut c_void)
    }
}

/// Port of C `ocerz_ras_push` (src/jit.c:19400): pushes the shadow entry for a call returning to `retaddr`.
///
/// # Safety
///
/// `vm` and `cpu` valid; under the JIT lock.
pub unsafe extern "C" fn ras_push(vm: *mut Vm, cpu: *mut Cpu, retaddr: u64) {
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let t = c.ras_top;
        let size = crate::cpu::RAS_SIZE as u32;
        let slot = if ras_body_only() != 0 {
            (t & (size - 1)) as usize
        } else if t >= size {
            return;
        } else {
            t as usize
        };
        let blk = cache_lookup((*vm).jit, retaddr, c.mode32 as i32);
        c.ras[slot].guest_rip = retaddr;
        c.ras[slot].host_entry = ras_entry_for(blk);
        c.ras_top = t + 1;
    }
}

/// C `uint64_t g_fps_frames`.
pub static G_FPS_FRAMES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_fps_start` (src/jit.c:19421).
pub(super) static G_FPS_START: AtomicU64 = AtomicU64::new(0);

/// Port of C `fps_report` (src/jit.c:19423): prints the frame rate once a second (OCERZ_FPS).
///
pub(super) extern "C" fn fps_report(arg: *mut c_void) -> *mut c_void {
    use crate::util::clock_gettime_nsec_np;
    let mut last = G_FPS_FRAMES.load(Relaxed);
    let mut t0 = clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
    let start = t0;
    loop {
        // SAFETY: usleep(3).
        unsafe { libc::usleep(1_000_000) };
        let now = G_FPS_FRAMES.load(Relaxed);
        let t1 = clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        if now != last {
            diag!(
                "ocerz: FPS[{}] {:.1} t={:.1}\n",
                std::process::id(),
                (now - last) as f64 * 1e9 / (t1 - t0) as f64,
                (t1 - start) as f64 / 1e9
            );
        }
        last = now;
        t0 = t1;
    }
}

/// Port of C `fps_watch` (src/jit.c:19442): whether `rip` is the guest's frame flush, under OCERZ_FPS.
pub(super) fn fps_watch(rip: u64) -> i32 {
    let target = cached!(u64, {
        if getenv(c"OCERZ_FPS").is_none() {
            0
        } else {
            // in native mode the name resolves to its virtual stub
            // SAFETY: a NUL-terminated name; the thread routine takes no argument.
            unsafe {
                let target = crate::dyld::dyld_resolve_guest_sym(c"_CGLFlushDrawable".as_ptr());
                let mut t = core::mem::zeroed();
                if target != 0
                    && libc::pthread_create(&mut t, core::ptr::null(), fps_report, core::ptr::null_mut()) == 0
                {
                    libc::pthread_detach(t);
                    target
                } else {
                    0
                }
            }
        }
    });
    i32::from(target != 0 && rip == target)
}

/// C `static uint32_t ** g_ind_call_cont` (src/jit.c:19461).
pub(super) static G_IND_CALL_CONT: core::sync::atomic::AtomicPtr<*mut u32> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ind_m32` (src/jit.c:19465).
pub(super) static G_IND_M32: AtomicI32 = AtomicI32::new(0);

/// Port of C `patch_local_adr` (src/jit.c:19469): the adr at `at` made to take `target`.
///
/// # Safety
///
/// `at` writable and in the same code buffer as `target`.
pub(super) unsafe fn patch_local_adr(at: *mut u32, target: *mut u32, rd: i32) {
    let off = (target as isize).wrapping_sub(at as isize);
    if !(-(1 << 20)..(1 << 20)).contains(&off) {
        A64_RANGE_BAD.store(1, Relaxed);
        return;
    }
    let imm = (off as u64 & 0x1f_ffff) as u32;
    // SAFETY: per the contract.
    unsafe { *at = 0x1000_0000 | ((imm & 3) << 29) | (((imm >> 2) & 0x7_ffff) << 5) | (rd & 31) as u32 };
}

/// Ends an exit with `STEP_OK` through the epilogue.
///
/// # Safety
///
/// `b` a valid emission buffer, `epi_sites` with room for one more.
pub(super) unsafe fn emit_step_epilogue_branch(b: *mut A64Buf, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, 0, u64::from(crate::interp::STEP_OK));
        *epi_sites.add(*n_epi as usize) = a64_label(b);
        a64_b(b, 0);
        *n_epi += 1;
    }
}

/// Port of C `emit_call_region_call` (src/jit.c:19489): a call in a pin-class-2 block, to the callee's body and back.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
pub(super) unsafe fn emit_call_region_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if G_PIN_CLASS.load(Relaxed) != 2
            || G_NO_CHAIN.load(Relaxed) != 0
            || G_BODY_ENTRY.load(Relaxed).is_null()
            || u32::from(x.ops[0].kind) != crate::decode::OPK_IMM
            || mem_native_store_ok() == 0
        {
            return 0;
        }

        let retaddr = x.rip + u64::from(x.len);
        let target = x.ops[0].imm;
        let rs = pin_slot(crate::cpu::RSP);
        assert!(rs >= 0);
        let rsp = pin_hreg(rs);

        a64_mov_imm64(b, JRET_GUEST, retaddr);
        let mut skip = core::ptr::null_mut();
        if stack_plain_access_ok() != 0 && stack_guard_needed() == 0 {
            a64_str_pre64(b, JRET_GUEST, rsp, -8);
        } else {
            a64_sub_imm(b, 1, JTA, rsp, 8);
            skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
            G_EA_PLAIN.store(stack_plain_now(), Relaxed);
            emit_guest_store_ordered(b, 8, JRET_GUEST, JTA, JTU);
            a64_sub_imm(b, 1, rsp, rsp, 8);
        }
        patch_guard_skip(skip, a64_label(b));

        emit_xmm_pin_spill_all(b);
        let adr = a64_label(b);
        a64_emit32(b, 0x1000_0000 | JRET_HOST as u32);
        let callee_patch = a64_label(b);
        a64_b(b, 0);

        let host_cont = a64_label(b);
        patch_local_adr(adr, host_cont, JRET_HOST);
        emit_xmm_pin_load_all(b);
        let return_patch = emit_body_chain_tail(b, retaddr, 0, epi_sites, n_epi);

        let callee_fallback = a64_label(b);
        a64_patch_b(callee_patch, callee_fallback);

        if target <= G_SELF_RIP.load(Relaxed) {
            assert!(G_STOP_PATCH.load(Relaxed).is_null());
            G_STOP_PATCH.store(callee_patch, Relaxed);
            G_STOP_TARGET.store(callee_fallback, Relaxed);
        }
        a64_add_imm(b, 1, 31, 29, 0);
        emit_set_rip(b, target);
        emit_step_epilogue_branch(b, epi_sites, n_epi);

        set_call_edge(0, target, callee_patch);
        set_call_edge(1, retaddr, return_patch);
        G_N_CALL_EDGES.store(2, Relaxed);
    }
    1
}

/// Port of C `emit_call_region_ret` (src/jit.c:19552): the ret matching [`emit_call_region_call`].
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
pub(super) unsafe fn emit_call_region_ret(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if G_PIN_CLASS.load(Relaxed) != 2
            || G_NO_CHAIN.load(Relaxed) != 0
            || G_BODY_ENTRY.load(Relaxed).is_null()
            || (*insn).nops != 0
        {
            return 0;
        }

        let rs = pin_slot(crate::cpu::RSP);
        assert!(rs >= 0);
        let rsp = pin_hreg(rs);
        let mut skip = core::ptr::null_mut();
        if stack_plain_access_ok() != 0 && stack_guard_needed() == 0 {
            a64_ldr_post64(b, JT1, rsp, 8);
        } else {
            skip = emit_commpage_guard(b, insn, rsp, exit_sites, n_exits);
            G_EA_PLAIN.store(stack_plain_now(), Relaxed);
            emit_guest_load_ordered(b, 8, JT1, rsp, JTU);
            a64_add_imm(b, 1, rsp, rsp, 8);
        }

        let check = a64_label(b);
        let no_cache = a64_label(b);
        a64_cbz(b, 1, JRET_HOST, 0);
        a64_subs_reg(b, 1, A64_ZR as i32, JRET_GUEST, JT1, 0);
        let mismatch = a64_label(b);
        a64_bcond(b, A64_NE as i32, 0);
        emit_xmm_pin_spill_all(b);
        a64_br(b, JRET_HOST);

        let fallback = a64_label(b);
        a64_patch_cbz(no_cache, fallback);
        a64_patch_bcond(mismatch, fallback);
        a64_add_imm(b, 1, 31, 29, 0);
        a64_str(b, 8, JT1, 20, RIP_OFF);
        emit_step_epilogue_branch(b, epi_sites, n_epi);

        let slow = a64_label(b);
        a64_ldr(b, 8, JT1, 20, RIP_OFF);
        let to_check = a64_label(b);
        a64_b(b, 0);
        a64_patch_b(to_check, check);
        patch_guard_skip(skip, slow);
    }
    1
}

/// Port of C `m32_ras_ok` (src/jit.c:19606).
///
/// A 32-bit call and its ret through the host shadow stack, as 64-bit ones go: the call pushes {return address tagged
/// `JIT_KEY_M32`, host continuation} and bl's (or, indirect, blr's) into the callee's body, and the ret compares the
/// address it popped with the shadow's and returns with a real ret, which the return predictor has seen coming.  The
/// tag keeps a 64-bit ret from taking a 32-bit entry and the reverse.  A mismatch, a stale entry or an empty shadow
/// takes the per-site cache as before.  OCERZ_NO_M32_RAS=1 turns it off.
///
/// # Safety
///
/// `insn` valid; under the JIT lock.
pub(super) unsafe fn m32_ras_ok(insn: *const X86Insn) -> i32 {
    let no_blret = cached!(bool, getenv(c"OCERZ_NO_BLRET").is_some());
    // SAFETY: per the contract.
    let stack_ok = || unsafe { m32_stack_ok(insn) } != 0;
    i32::from(
        G_PIN_CLASS.load(Relaxed) == 3
            && fullpin_enabled() != 0
            && G_NO_REGFLAGS.load(Relaxed) == 0
            && G_NO_CHAIN.load(Relaxed) == 0
            && G_NO_RAS.load(Relaxed) == 0
            && host_ras_enabled() != 0
            && !no_blret
            && !env_set!(c"OCERZ_NO_M32_RAS")
            && stack_ok(),
    )
}

/// Port of C `m32_ras_push` (src/jit.c:19614): pushes the shadow pair for a 32-bit call returning to `retaddr`; the
/// adr it returns is patched to the continuation.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn m32_ras_push(b: *mut A64Buf, retaddr: u64) -> *mut u32 {
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, JT2, retaddr | JIT_KEY_M32);
        let adr_site = a64_label(b);
        a64_emit32(b, 0x1000_0000 | JT0 as u32);
        a64_stp_pre(b, JT2, JT0, 31, -16);
        adr_site
    }
}

/// Port of C `emit_call_ret32` (src/jit.c:19623): a 32-bit call or ret.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, the site arrays the block's; under the JIT
/// lock.
pub(super) unsafe fn emit_call_ret32(
    b: *mut A64Buf,
    insn: *const X86Insn,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    use crate::decode::{OP_CALL, OP_RET, OPK_IMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let size = if x.opsize != 0 { i32::from(x.opsize) } else { 4 };
        if size != 4 || m32_stack_ok(insn) == 0 {
            return 0;
        }
        let hs = pin_hreg(pin_slot(crate::cpu::RSP));
        let op = u32::from(x.op);
        let no_chain = G_NO_CHAIN.load(Relaxed) != 0;

        if op == OP_CALL {
            if u32::from(x.ops[0].kind) != OPK_IMM || mem_native_store_ok() == 0 {
                return 0;
            }
            let retaddr = u64::from((x.rip + u64::from(x.len)) as u32);
            let target = x.ops[0].imm;
            let push_ret = |b: *mut A64Buf| {
                a64_mov_imm64(b, JT1, retaddr);
                a64_sub_imm(b, 0, JTA, hs, 4);
                m32_stack_st(b, JT1, JTA);
                a64_mov_reg(b, 0, hs, JTA);
            };

            // call $+5 is how 32-bit code reads eip; its pop never meets a ret.
            if target != retaddr && m32_ras_ok(insn) != 0 {
                let adr_site = m32_ras_push(b, retaddr);
                push_ret(b);
                let (pb_callee, _) = emit_bl_and_cont(b, adr_site);
                let pb_ret = emit_body_chain_tail(b, retaddr, 0, epi_sites, n_epi);
                emit_callee_fallback(b, pb_callee, target, epi_sites, n_epi);
                set_call_jcc_edges(target, pb_callee, retaddr, pb_ret);
                return 1;
            }

            push_ret(b);
            if no_chain {
                emit_set_rip(b, target);
                emit_step_epilogue_branch(b, epi_sites, n_epi);
                return 1;
            }
            let edge_class = body_edge_pin_class();
            let body_edge = i32::from(edge_class >= 0);
            let poll = i32::from(target <= G_SELF_RIP.load(Relaxed));
            let pb = emit_static_chain_tail(b, target, poll, body_edge, epi_sites, n_epi);
            set_jcc_edge(0, target, pb, edge_class);
            G_N_JCC_EDGES.store(1, Relaxed);
            return 1;
        }

        if op == OP_RET {
            let mut pop = 4u32;
            if x.nops == 1 {
                if u32::from(x.ops[0].kind) != OPK_IMM {
                    return 0;
                }
                pop += (x.ops[0].imm & 0xffff) as u32;
            }
            if pop > 4095 {
                return 0;
            }
            m32_stack_ld(b, JT1, hs);
            a64_add_imm(b, 0, hs, hs, pop);
            // The return address goes through the same per-site cache and hash probe an indirect jump does, keyed as a
            // 32-bit block, instead of out to the dispatcher on every return; first the host shadow, when the call that
            // pushed it went through m32_ras_push.
            if !no_chain && !env_set!(c"OCERZ_NO_M32_RET_TAIL") {
                a64_try_orr_imm(b, 1, JT1, JT1, JIT_KEY_M32);
                if m32_ras_ok(insn) != 0 {
                    a64_ldp_post(b, JTF, 30, 31, 16);
                    a64_subs_reg(b, 1, A64_ZR as i32, JTF, JT1, 0);
                    let stale = a64_label(b);
                    a64_bcond(b, A64_NE as i32, 0);
                    let null = a64_label(b);
                    a64_cbz(b, 1, 30, 0);
                    emit_xmm_spill_unless_global(b);
                    a64_ret(b);
                    a64_patch_bcond(stale, a64_label(b));
                    a64_patch_cbz(null, a64_label(b));
                    emit_ras_sentinel_restore(b);
                    emit_xmm_spill_unless_global(b);
                }
                G_IND_M32.store(1, Relaxed);
                emit_ret_tail(b, epi_sites, n_epi);
                return 1;
            }
            a64_str(b, 8, JT1, 20, RIP_OFF);
            emit_step_epilogue_branch(b, epi_sites, n_epi);
            return 1;
        }
    }
    0
}

/// Port of C `cont_place_on` (src/jit.c:19791).
///
/// Continuation placement.  A direct call that is not spliced ends its block in `bl callee`, and the callee's ret
/// lands on the word after it, H, which was the continuation edge's branch to the return-address block: a taken branch
/// on every return.  A caller starts out counting those returns instead: H decrements a counter in its JitBlock
/// (flag-free, in scratch registers) and goes on to the edge's branch; after `CONT_PROMOTE` returns it leaves tagged
/// for the dispatcher, which marks its key hot and retires it (`cont_promote`).  The next translation of a hot caller
/// leaves a reservation after H, and translate fills it at once with a copy of the return-address block whose body
/// starts at H (its prologue, for the dispatcher, goes at `code_cur` and ends in a branch to H).  Until the copy is
/// complete H holds the edge's branch, chained or not; then the edge is taken out of service (`patch_b` NULL, its
/// pending entry dropped) and H becomes a nop, one store.  Retiring the copy puts the edge's fallback back in H and
/// chains or pends the edge again, before anything can reuse the copy's words (`cont_detach`).  A copy that does not
/// fit, or cannot be translated as a body (stop requested, not pin class 3), leaves H as it was.  The host RAS still
/// holds bl+4 = H, so the return predictor is unaffected.
///
/// Reserving and placing at every call cost a python3 start with the cache off 12%: 11.6k reservations (13 MB of
/// arena) for 2.3k more translations and 500 overflows, and counting through the dispatcher cost as much; promotion
/// places 17 there, and 2 in fibn, 1 in xbench str, which are the ones that pay.  The reservation is sized from the
/// block already translated at the return address, else from a decode that follows superblock legs as translate's
/// does: 192 words and 12 per instruction, at most 768, which fits 98% of the continuations of a perl and a python3
/// run with 139 words spare.  Neither the caller nor the copy is placed when the translation cache would keep it.  A
/// call inside a copy reserves nothing.  OCERZ_NO_CONT_PLACE=1 turns it all off, OCERZ_CONT_PROMOTE=n promotes after
/// n returns (1: at once, as the tests do), OCERZ_CONT_WORDS=n fixes the size and OCERZ_CONTLOG=1 logs each copy.
pub(super) fn cont_place_on() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_NO_CONT_PLACE").is_none()))
}

/// Port of C `cont_predecode` (src/jit.c:19798): the instructions of the block at `rip`, following superblock legs.
pub(super) fn cont_predecode(rip: u64) -> i32 {
    // counted outside the guarded closure: a fault part way keeps what was decoded
    let n = AtomicI32::new(0);
    // SAFETY: a fault while decoding comes back here; the closure holds nothing to unwind.
    unsafe {
        decode_guarded(|| {
            let mut insn = X86Insn::default();
            let mut pc = rip;
            let mut legs = 0;
            while n.load(Relaxed) < 96 {
                if jit_decode(pc, &raw mut insn, 0) != crate::types::OK {
                    break;
                }
                n.fetch_add(1, Relaxed);
                let next = pc + u64::from(insn.len);
                if is_terminator(u32::from(insn.op)) != 0 {
                    let t = insn.ops[0].imm;
                    let forward = t > next || (superblock_back_enabled() != 0 && t != rip && t < pc);
                    let leg = u32::from(insn.op) == crate::decode::OP_JCC
                        && u32::from(insn.ops[0].kind) == crate::decode::OPK_IMM
                        && superblock_enabled() != 0
                        && forward;
                    if !leg {
                        break;
                    }
                    legs += 1;
                    if legs > SIDE_MAX {
                        break;
                    }
                }
                pc = next;
            }
        });
    }
    n.load(Relaxed)
}

/// C `CONT_HOT_N` (src/jit.c:19824).
pub(super) const CONT_HOT_N: usize = 1 << 15;

/// C `static uint64_t[32768] g_cont_hot` (src/jit.c:19825).
pub(super) static G_CONT_HOT: crate::util::RacyCell<[u64; 32768]> =
    // SAFETY: all-zero bytes are a valid `[u64; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `cont_hot_has` (src/jit.c:19826).
pub(super) fn cont_hot_has(key: u64) -> i32 {
    for slot in cont_hot_probe(key) {
        let v = slot.load(Relaxed);
        if v == key {
            return 1;
        }
        if v == 0 {
            return 0;
        }
    }
    0
}

/// Port of C `cont_hot_add` (src/jit.c:19835).
pub(super) fn cont_hot_add(key: u64) {
    for slot in cont_hot_probe(key) {
        let v = slot.load(Relaxed);
        if v == key || (v == 0 && slot.compare_exchange(0, key, Relaxed, Relaxed).is_ok()) {
            return;
        }
    }
}

/// Port of C `cont_reserve` (src/jit.c:19845): 0: neither; 1: count the returns (the caller is not hot yet); else the
/// reservation's words.
pub(super) fn cont_reserve(retaddr: u64) -> u32 {
    let jit = G_XLAT_JIT.load(Relaxed);
    let blk = G_CUR_BLK.load(Relaxed);
    let mode = crate::tcache::tcache_mode();
    // SAFETY: the jit and the block being translated are live under the JIT lock.
    unsafe {
        if cont_place_on() == 0
            || !G_PLACE.load(Relaxed).is_null()
            || G_SPLIT.load(Relaxed) != 0
            || G_XLAT_MODE32.load(Relaxed) != 0
            || jit.is_null()
            || (*jit).stop_requested != 0
            || blk.is_null()
            || xmm_global_enabled() == 0
            || retaddr == G_SELF_RIP.load(Relaxed)
            || (mode == crate::tcache::TC_ROUNDTRIP as i32 && tc_usable(jit) != 0)
        {
            return 0;
        }
        if mode != crate::tcache::TC_OFF as i32 && tc_usable(jit) != 0 {
            let saved = (
                G_TC_IMG_LO.load(Relaxed),
                G_TC_IMG_HI.load(Relaxed),
                G_TC_IMG_ID.load(Relaxed),
            );
            let keep = tc_keepable(retaddr, 0);
            G_TC_IMG_LO.store(saved.0, Relaxed);
            G_TC_IMG_HI.store(saved.1, Relaxed);
            G_TC_IMG_ID.store(saved.2, Relaxed);
            if G_TC_ON.load(Relaxed) != 0 || keep != 0 {
                return 0;
            }
        }
        if cont_hot_has((*blk).key) == 0 {
            return 1;
        }
        let fixed = cached!(
            i32,
            getenv(c"OCERZ_CONT_WORDS").map_or(0, |e| crate::util::strtol0(e) as i32)
        );
        let s = cache_lookup(jit, retaddr, 0);
        if fixed > 1 {
            return fixed as u32;
        }
        let w = match s.as_ref() {
            Some(s) if s.code.is_some() && !s.body_code.is_null() && s.pin_class == 3 => {
                // a placed copy cannot share the epilogue its model shares (epi_share)
                let body = if !s.hot.is_null() {
                    s.hot_w + s.cold_w
                } else {
                    s.code_words - s.body_code.cast_const().offset_from(blk_base(s)) as u32
                };
                body + 24
                    + if s.epi_shared != 0 {
                        u32::from(s.epi_w).wrapping_sub(1)
                    } else {
                        0
                    }
            }
            _ => {
                let n = cont_predecode(retaddr);
                if n == 0 {
                    return 0;
                }
                192 + 12 * n as u32
            }
        };
        w.clamp(64, 768)
    }
}

/// Port of C `emit_call_ret` (src/jit.c:19880): a direct call or a ret, inline.
///
/// # Safety
///
/// As [`emit_call_ret32`].
pub(super) unsafe fn emit_call_ret(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OP_CALL, OP_RET, OPK_IMM};
    let gbase = crate::mem::GUEST_BASE.load(Relaxed);

    if callret_inline_enabled() == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        if x.mode32 != 0 {
            return emit_call_ret32(b, insn, epi_sites, n_epi);
        }
        let op = u32::from(x.op);
        if op == OP_CALL && emit_call_region_call(b, insn, exit_sites, n_exits, epi_sites, n_epi) != 0 {
            return 1;
        }
        if op == OP_RET && emit_call_region_ret(b, insn, exit_sites, n_exits, epi_sites, n_epi) != 0 {
            return 1;
        }

        let pin3 = G_PIN_CLASS.load(Relaxed) == 3;
        let fast_stack = pin3 && pin_slot(RSP) >= 0 && stack_plain_access_ok() != 0 && stack_fast() != 0;
        if op == OP_CALL {
            if u32::from(x.ops[0].kind) != OPK_IMM || mem_native_store_ok() == 0 {
                return 0;
            }

            let retaddr = x.rip + u64::from(x.len);
            let target = x.ops[0].imm;

            G_CHAIN_TARGET.store(target, Relaxed);

            emit_const_lit(b, JT1, retaddr);

            let fast3 = fast_stack && G_NO_CHAIN.load(Relaxed) == 0;
            let no_blret = cached!(bool, getenv(c"OCERZ_NO_BLRET").is_some());
            if fast3 && ras_body_only() != 0 && G_NO_RAS.load(Relaxed) == 0 && !no_blret {
                emit_call_blret(b, insn, target, retaddr, epi_sites, n_epi);
                return 1;
            }
            if fast3 {
                let hs = pin_hreg(pin_slot(RSP));
                emit_stack_push64(b, insn, hs, JT1);
            } else {
                emit_gpr_rd(b, 1, JT0, RSP);
                a64_sub_imm(b, 1, JTA, JT0, 8);
                emit_add_const(b, JTA, ea_fold());

                let skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
                emit_add_const(b, JTA, gbase.wrapping_sub(ea_fold()));

                G_EA_PLAIN.store(stack_plain_now(), Relaxed);
                emit_guest_store_ordered(b, 8, JT1, JTA, JTU);
                a64_sub_imm(b, 1, JT0, JT0, 8);
                emit_gpr_wr(b, JT0, RSP);

                emit_set_rip(b, target);
                patch_guard_skip(skip, a64_label(b));
            }

            if G_NO_RAS.load(Relaxed) == 0 {
                emit_call_ras_push(b, retaddr, fast3);
            }
        } else if op == OP_RET {
            if x.nops != 0 {
                return 0;
            }

            let fast3 = fast_stack;
            if fast3 {
                let hs = pin_hreg(pin_slot(RSP));
                emit_stack_pop64(b, insn, hs, JT1);
                if ras_body_only() == 0 {
                    a64_str(b, 8, JT1, 20, RIP_OFF);
                }
            } else {
                emit_gpr_rd(b, 1, JT0, RSP);
                a64_mov_reg(b, 1, JTA, JT0);
                emit_add_const(b, JTA, ea_fold());

                let skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
                emit_add_const(b, JTA, gbase.wrapping_sub(ea_fold()));
                G_EA_PLAIN.store(stack_plain_now(), Relaxed);
                emit_guest_load_ordered(b, 8, JT1, JTA, JTU);

                a64_add_imm(b, 1, JT0, JT0, 8);
                emit_gpr_wr(b, JT0, RSP);
                a64_str(b, 8, JT1, 20, RIP_OFF);
                patch_guard_skip(skip, a64_label(b));
            }

            if G_NO_RAS.load(Relaxed) == 0 && emit_ret_ras(b, insn, fast3, epi_sites, n_epi) {
                return 1;
            }
        } else {
            return 0;
        }

        if op == OP_CALL
            && pin3
            && pin_slot(RSP) >= 0
            && stack_plain_access_ok() != 0
            && jgb_usable() != 0
            && stack_guard_needed() == 0
            && G_NO_CHAIN.load(Relaxed) == 0
        {
            G_CHAIN_KEEPS_JGB.store(1, Relaxed);
        } else {
            a64_mov_imm64(b, 0, u64::from(crate::interp::STEP_OK));
        }
        let epi = a64_label(b);
        *epi_sites.add(*n_epi as usize) = epi;

        G_CHAIN_EPI.store(epi, Relaxed);
        a64_b(b, 0);
        *n_epi += 1;
    }
    1
}

/// Port of C `emit_dispatch_stub` (src/jit.c:20223): the hash probe `ocerz_jit_step` starts translated code through,
/// one per guest mode and hardware-ordering state.
///
/// # Safety
///
/// `jit` valid; under the JIT lock with the arena writable.
pub(super) unsafe fn emit_dispatch_stub(jit: *mut Jit, mode32: i32) {
    use crate::cpu::Cpu;
    // SAFETY: per the contract.
    unsafe {
        veneer_pool_check(jit);
        let start = (*jit).code_cur;
        let mut buf = A64Buf {
            start,
            p: start,
            end: (*jit).code_end,
            overflow: 0,
            sink: 0,
        };
        let b = &raw mut buf;
        let entry = start;
        let mut to_ret = [core::ptr::null_mut::<u32>(); 12];
        let mut nr = 0;
        let mut ret_here = |site: *mut u32| {
            to_ret[nr] = site;
            nr += 1;
        };
        let m32 = crate::m32::M32_ACTIVE.load(Relaxed) != 0;
        a64_ldr(b, 4, JT0, 1, INT_OFF);
        ret_here(a64_label(b));
        a64_cbnz(b, 0, JT0, 0);
        a64_ldr(b, 4, JT0, 1, core::mem::offset_of!(Cpu, terminated) as u32);
        ret_here(a64_label(b));
        a64_cbnz(b, 0, JT0, 0);
        a64_ldr(b, 4, JT0, 0, core::mem::offset_of!(Vm, exited) as u32);
        ret_here(a64_label(b));
        a64_cbnz(b, 0, JT0, 0);
        if !m32 && getenv(c"OCERZ_NO_SIGNAL_STOP").is_none() {
            // a signal this thread does not block goes back to the run loop, which delivers it
            a64_ldr(b, 8, JT0, 1, core::mem::offset_of!(Cpu, sig_pending) as u32);
            a64_ldr(b, 8, JTU, 1, core::mem::offset_of!(Cpu, sig_mask) as u32);
            a64_bic_reg(b, 1, JT0, JT0, JTU, 0);
            ret_here(a64_label(b));
            a64_cbnz(b, 1, JT0, 0);
        }
        let plain = T_SR_KBIT.get() != 0;
        if G_SR.load(Relaxed) != 0 {
            // a thread whose mode is out of date takes the run loop to its dispatcher
            a64_mov_imm64(b, JTU, core::mem::offset_of!(Cpu, sr_gen) as u64);
            a64_add_reg(b, 1, JTU, 1, JTU, 0);
            a64_ldr(b, 8, JT0, JTU, 0);
            a64_mov_imm64(b, JTU, G_SR_GEN.as_ptr() as u64);
            a64_ldr(b, 8, JTU, JTU, 0);
            a64_sub_reg(b, 1, JT0, JT0, JTU, 0);
            ret_here(a64_label(b));
            a64_cbnz(b, 1, JT0, 0);
        }
        a64_ldr(b, 8, JT1, 1, RIP_OFF);
        if !(mode32 != 0 && m32 && getenv(c"OCERZ_NO_M32_TRAP_BLOCKS").is_none()) {
            // m32: a trap's block is looked up too
            a64_mov_imm64(b, JTU, crate::dyldapi::DYLDAPI_LO);
            a64_sub_reg(b, 1, JTT, JT1, JTU, 0);
            a64_mov_imm64(b, JTU, crate::dyldapi::DYLDAPI_HI - crate::dyldapi::DYLDAPI_LO);
            a64_subs_reg(b, 1, A64_ZR as i32, JTT, JTU, 0);
            ret_here(a64_label(b));
            a64_bcond(b, A64_CC as i32, 0);
        }
        if mode32 != 0 {
            let ok = a64_try_orr_imm(b, 1, JT1, JT1, JIT_KEY_M32);
            assert!(ok != 0, "JIT_KEY_M32 must encode as a logical immediate");
        }
        if plain {
            let ok = a64_try_orr_imm(b, 1, JT1, JT1, JIT_KEY_PLAIN);
            assert!(ok != 0, "JIT_KEY_PLAIN must encode as a logical immediate");
        }
        emit_key_hash(b);
        a64_mov_imm64(b, JTA, (&raw const (*jit).buckets) as u64);
        a64_ldr_regoff(b, 8, JTF, JTA, JTT, 1);
        for _ in 0..6 {
            ret_here(a64_label(b));
            a64_cbz(b, 1, JTF, 0);
            a64_ldr(b, 8, JTU, JTF, BLK_KEY_OFF);
            a64_sub_reg(b, 1, JTU, JTU, JT1, 0);
            let nxt = a64_label(b);
            a64_cbnz(b, 1, JTU, 0);
            a64_ldr(b, 8, JT0, JTF, BLK_CODE_OFF);
            let nocode = a64_label(b);
            a64_cbz(b, 1, JT0, 0);
            a64_br(b, JT0);
            let cont = a64_label(b);
            a64_patch_cbz(nxt, cont);
            a64_patch_cbz(nocode, cont);
            a64_ldr(b, 8, JTF, JTF, BLK_HNEXT_OFF);
        }
        let retl = a64_label(b);
        for &site in &to_ret[..nr] {
            if *site & 0xff00_0010 == 0x5400_0000 {
                a64_patch_bcond(site, retl);
            } else {
                a64_patch_cbz(site, retl);
            }
        }
        a64_mov_imm64(b, 0, u64::from(crate::interp::STEP_OK));
        a64_ret(b);
        if buf.overflow == 0 {
            *jit_dstub_slot(jit, mode32, i32::from(plain)) = entry;
            (*jit).code_cur = buf.p;
            crate::a64emit::icache_invalidate(entry, buf.p as usize - entry as usize);
        }
    }
}

/// Port of C `emit_indirect_leave_br` (src/jit.c:20308): out of this block's frame and into another's entry.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_indirect_leave_br(b: *mut A64Buf, code_reg: i32) {
    // SAFETY: per the contract.
    unsafe {
        emit_xmm_pin_spill_all(b);
        emit_spill_pinned(b);
        a64_mov_reg(b, 1, 0, 19);
        a64_mov_reg(b, 1, 1, 20);
        emit_frame_sp_reset(b);
        emit_pin_epilogue_restore(b);
        a64_ldp_post(b, 19, 20, 31, 16);
        a64_ldp_post(b, 29, 30, 31, 16);
        a64_br(b, code_reg);
    }
}

/// Port of C `emit_psc_col` (src/jit.c:20333): a target's PSC column in the emitted code (`psc_cols` has both kinds):
/// bits 2..6 of the target, or at an indirect call bits 2..6 of target ^ target >> 5.  A function's entry is 16-byte
/// aligned, so bits 2..6 alone put the ops a dispatch loop calls through one site in 8 columns, where they evicted
/// each other: a Perl-shaped loop of 11 ops missed 62% of its calls (24% mixed) and spent 42% of its time in the miss
/// path.  A jmp's targets, a switch's cases, spread over bits 2..6 already, and mixing cost the xbench vm switch 13%.
/// OCERZ_NO_PSC_MIX=1 indexes calls by bits 2..6 too.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_psc_col(b: *mut A64Buf, rd: i32, rs: i32, call: i32) {
    // SAFETY: per the contract.
    unsafe {
        if call == 0 || psc_mix_on() == 0 {
            a64_ubfx(b, 1, rd, rs, 2, 5);
            return;
        }
        let r = (rs & 31) as u32;
        a64_emit32(b, 0xca40_0000 | (r << 16) | (5 << 10) | (r << 5) | (rd & 31) as u32);
        a64_ubfx(b, 1, rd, rd, 2, 5);
    }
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
///
/// The slow path of an indirect transfer, shared.  A ret, an indirect jmp and an indirect call each look their target
/// up in the site's own cache first, a dozen words.  What followed a miss was ninety more in every one of them: the
/// probe of the block table, the cache's refill, the way out to a block of another pinning class and the way out to
/// the dispatcher.  A ret is in every function, so in a program of twenty thousand small functions those words were
/// more than half of all the code emitted, 32 MB for 1.5 MB of x86, and the processor waited at each function's first
/// instruction for code that no cache held: 2.4 times Rosetta's time, where a tight loop takes less than Rosetta's.
/// The first block that needs them keeps them, ending in an epilogue of their own so that they refer to nothing of
/// that block's, and later blocks within a branch of it emit `b` to that copy with the target in JT1, the site's
/// cache entry in JT2 and, for a call, where its blr is in x16.  As with the epilogues (`epi_share`), the copy lives
/// until a flush, which forgets it.  A copy in the shared words is not a stop site, so it reads the interrupt word
/// before it goes on.  Blocks kept in the translation cache and 32-bit ones keep their own.  OCERZ_NO_IND_SHARE=1 goes
/// back.
pub(super) fn ind_share_on() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_NO_IND_SHARE").is_none()))
}

/// C `IND_WIDE_BITS` (src/jit.c:20384).
pub(super) const IND_WIDE_BITS: i32 = 16;

/// Port of C `ind_wide_on` (src/jit.c:20385).
///
/// A site's cache has 32 entries, and a site with more targets than that, a loop calling one method on every object
/// of a scene, misses it nearly every time; the probe behind it reads a bucket of an 8 MB table and then the block,
/// two lines no cache holds, and the indirect branch cannot resolve until both arrive.  Before that probe the shared
/// words now read one entry of a table of 65536 that every site of the kind shares, 1 MB that stays in the
/// second-level cache, and write it when the probe finds a block.  An entry is a site's entry exactly, target ^ column
/// tag and the block's body, so a retire that bumps the column forgets it here too; its index has the target's column
/// in its low five bits, so two targets that meet in a slot share a tag and cannot be taken for each other, and above
/// them bits 7 to 17 of the target folded with bits 16 to 26, which tells apart functions megabytes apart.  The pair
/// is read and written with ldp and stp at a 16-byte boundary, as a site's is.  A flush clears both tables.  Twenty
/// thousand functions called through one pointer table: 2.46 times Rosetta's time before.  OCERZ_NO_IND_WIDE=1 goes
/// back.
pub(super) fn ind_wide_on() -> i32 {
    i32::from(cached!(bool, getenv(c"OCERZ_NO_IND_WIDE").is_none()))
}

/// Port of C `emit_ind_wide_slot` (src/jit.c:20391): the address of `target`'s entry of the wide table, in `rd`.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_ind_wide_slot(b: *mut A64Buf, rd: i32, target: i32, call: i32, table: *const u64) {
    // SAFETY: per the contract.
    unsafe {
        emit_psc_col(b, JTT, target, call);
        let r = (target & 31) as u32;
        a64_emit32(b, 0xca40_0000 | (r << 16) | (9 << 10) | (r << 5) | JTU as u32);
        a64_ubfx(b, 1, JTU, JTU, 7, IND_WIDE_BITS - 5);
        a64_orr_reg(b, 1, JTT, JTT, JTU, 5);
        a64_mov_imm64(b, rd, table as u64);
        a64_add_reg(b, 1, rd, rd, JTT, 4);
    }
}

// TODO(port): initializer at src/jit.c:20400
/// C `static int g_ind_treg` (src/jit.c:20400).
pub(super) static G_IND_TREG: AtomicI32 = AtomicI32::new(JT1);

/// C `static uint64_t g_dbg_ind_src` (src/jit.c:20403).
pub(super) static G_DBG_IND_SRC: AtomicU64 = AtomicU64::new(0);

/// Port of C `emit_indirect_tail` (src/jit.c:20405): the end of a ret, indirect jmp or indirect call, the target in
/// `G_IND_TREG`: the site's cache, then the block table.
///
/// # Safety
///
/// `b` a valid emission buffer in the block being translated, `epi_sites` the block's; under the JIT lock.
pub(super) unsafe fn emit_indirect_tail(b: *mut A64Buf, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    use crate::cpu::Cpu;
    let src = G_DBG_IND_SRC.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if cached!(bool, getenv(c"OCERZ_WILDLOG").is_some()) && src != 0 {
            a64_mov_imm64(b, JTU, src);
            a64_str(b, 8, JTU, 20, core::mem::offset_of!(Cpu, dbg_ind_src) as u32);
        }
        let mut to_blr = core::ptr::null_mut();
        let mut psc = core::ptr::null_mut();
        let treg = G_IND_TREG.swap(JT1, Relaxed);
        let m32 = G_IND_M32.swap(0, Relaxed) != 0;
        let pin_class = G_PIN_CLASS.load(Relaxed);
        if pin_class == 3 && G_N_RASLIT.load(Relaxed) < RASLIT_MAX && !env_set!(c"OCERZ_NO_PSC") {
            psc = psc_alloc();
        }
        let call_cont = G_IND_CALL_CONT.load(Relaxed);
        if !psc.is_null() && !call_cont.is_null() && !m32 && G_TIER2.load(Relaxed) == 0 && src != 0 {
            ind_site_note(src, psc);
        }
        if !psc.is_null() {
            let Some(blr) = emit_psc_path(b, psc, treg, m32, epi_sites, n_epi) else {
                return;
            };
            to_blr = blr;
        }
        let kbit = G_XLAT_KBIT.load(Relaxed) != 0;
        if treg != JT1 {
            a64_mov_reg(b, 1, JT1, treg);
        }
        if m32 {
            a64_try_and_imm(b, 1, JTU, JT1, !JIT_KEY_M32);
            a64_str(b, 8, JTU, 20, RIP_OFF);
        } else {
            a64_str(b, 8, JT1, 20, RIP_OFF);
        }
        if kbit {
            // a single runner's plain block looks for plain blocks
            a64_try_orr_imm(b, 1, JT1, JT1, JIT_KEY_PLAIN);
        }
        emit_key_hash(b);
        let buckets = (&raw const (*G_XLAT_JIT.load(Relaxed)).buckets) as u64;
        tc_imm64(b, JTA, TCR_BUCKETS, 0, buckets);
        a64_ldr_regoff(b, 8, JTF, JTA, JTT, 1);
        let lp = a64_label(b);
        let to_nofind = a64_label(b);
        a64_cbz(b, 1, JTF, 0);
        a64_ldr(b, 8, JTU, JTF, BLK_KEY_OFF);
        a64_sub_reg(b, 1, JTU, JTU, JT1, 0);
        let found = a64_label(b);
        a64_cbz(b, 1, JTU, 0);
        a64_ldr(b, 8, JTF, JTF, BLK_HNEXT_OFF);
        emit_b_to(b, lp);
        a64_patch_cbz(found, a64_label(b));
        if pin_class == 1 || pin_class == 3 {
            a64_ldr(b, 1, JTU, JTF, BLK_PIN_CLASS_OFF);
            a64_sub_imm(b, 0, JTU, JTU, pin_class as u32);
            let to_full = a64_label(b);
            a64_cbnz(b, 0, JTU, 0);
            let nobody;
            if !psc.is_null() {
                a64_ldr(b, 8, JTA, JTF, BLK_BODY_OFF);
                nobody = a64_label(b);
                a64_cbz(b, 1, JTA, 0);
                a64_eor_reg(b, 1, JT0, JT1, JT0, 0);
                if kbit {
                    // the site's tag is of the bare target
                    a64_try_eor_imm(b, 1, JT0, JT0, JIT_KEY_PLAIN);
                }
                a64_stp_off(b, JT0, JTA, JT2, 0);
                a64_mov_reg(b, 1, JT0, JTA);
            } else {
                a64_ldr(b, 8, JT0, JTF, BLK_BODY_OFF);
                nobody = a64_label(b);
                a64_cbz(b, 1, JT0, 0);
            }
            let mut intr = core::ptr::null_mut();
            let stop_site_ok = G_N_STOP_EXTRA.load(Relaxed) < 6;
            if !stop_site_ok {
                a64_ldr(b, 4, JTU, 20, INT_OFF);
                intr = a64_label(b);
                a64_cbnz(b, 0, JTU, 0);
            }
            if xmm_global_enabled() == 0 {
                emit_xmm_pin_spill_all(b);
            }
            let br_site = a64_label(b);
            if !to_blr.is_null() {
                emit_b_to(b, to_blr);
            } else if !call_cont.is_null() {
                to_blr = a64_label(b);
                a64_blr(b, JT0);
                *call_cont = a64_label(b);
                G_IND_CALL_TOCONT.store(a64_label(b), Relaxed);
                a64_b(b, 0);
            } else {
                a64_br(b, JT0);
            }
            let stop_lbl = a64_label(b);
            a64_patch_cbz(nobody, stop_lbl);
            if !intr.is_null() {
                a64_patch_cbz(intr, stop_lbl);
            }
            if stop_site_ok && (to_blr.is_null() || br_site != to_blr) {
                stop_extra_add(br_site, stop_lbl);
            }
            let to_epi = a64_label(b);
            a64_b(b, 0);
            a64_patch_cbz(to_full, a64_label(b));
            a64_ldr(b, 8, JT0, JTF, BLK_CODE_OFF);
            let nocode = a64_label(b);
            a64_cbz(b, 1, JT0, 0);
            emit_indirect_leave_br(b, JT0);
            a64_patch_cbz(nocode, a64_label(b));
            a64_patch_b(to_epi, a64_label(b));
        } else {
            a64_ldr(b, 8, JT0, JTF, BLK_CODE_OFF);
            let nocode = a64_label(b);
            a64_cbz(b, 1, JT0, 0);
            emit_indirect_leave_br(b, JT0);
            a64_patch_cbz(nocode, a64_label(b));
        }
        a64_patch_cbz(to_nofind, a64_label(b));
        emit_step_epilogue_branch(b, epi_sites, n_epi);
    }
}

/// Port of C `emit_branch_target` (src/jit.c:20658): an indirect transfer's target into `G_IND_TREG`.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `o` the instruction being translated, the site arrays the block's; under
/// the JIT lock.
pub(super) unsafe fn emit_branch_target(
    b: *mut A64Buf,
    insn: *const X86Insn,
    o: *const X86Operand,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OP_CALL, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let op = &*o;
        G_IND_TREG.store(JT1, Relaxed);
        if u32::from(op.kind) == OPK_REG {
            let r = u32::from(op.reg);
            if op.high8 != 0 || op.size != 8 {
                return 0;
            }
            if rsp_is_ptr() != 0 && r == RSP {
                return 0;
            }
            if pin_slot(r) >= 0 && r != RSP && !env_set!(c"OCERZ_NO_IND_TREG") {
                G_IND_TREG.store(pin_hreg(pin_slot(r)), Relaxed);
                return 1;
            }
            emit_gpr_rd(b, 1, JT1, r);
            return 1;
        }
        if u32::from(op.kind) == OPK_MEM {
            if op.size != 8 {
                return 0;
            }
            if emit_plain_mem_fast(b, insn, o, 8, JT1, 0, 0) != 0 {
                return 1;
            }
            // A call's target operand is formed and guarded here, before its return address is pushed, so a constant
            // address (call [rip+slot], a Windows import) takes the constant's guard as any other operand does: none
            // above 12 GB, an orr folded into the address below it.  OCERZ_NO_CALL_SLOT_FOLD=1 guards it at run time.
            let target = u32::from((*insn).op) == OP_CALL && !env_set!(c"OCERZ_NO_CALL_SLOT_FOLD");
            G_EA_TARGET.store(i32::from(target), Relaxed);
            if emit_mem_ea(b, insn, o, JTA) == 0 {
                G_EA_TARGET.store(0, Relaxed);
                return 0;
            }
            emit_target_load(b, insn, 8, exit_sites, n_exits);
            return 1;
        }
    }
    0
}

/// Port of C `emit_indirect32` (src/jit.c:20705): a 32-bit indirect call or jump: the target, a register or a dword
/// in memory, is zero-extended into JT1 and keyed as a 32-bit block, a call pushes its return address as
/// [`emit_call_ret32`] does, and both leave through the per-site cache and hash probe.  32-bit Windows code calls
/// every import as call dword \[IAT\], so each of those went out to the dispatcher before.  The target is read before
/// anything moves, so a fault there leaves the instruction unstarted.
///
/// # Safety
///
/// As [`emit_branch_target`].
pub(super) unsafe fn emit_indirect32(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    use crate::decode::{OP_CALL, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let o = &x.ops[0];
        if u32::from(x.seg) != crate::cpu::SEG_NONE
            || G_NO_CHAIN.load(Relaxed) != 0
            || o.size != 4
            || env_set!(c"OCERZ_NO_INLINE_INDIRECT")
            || env_set!(c"OCERZ_NO_M32_RET_TAIL")
        {
            return 0;
        }
        let is_call = u32::from(x.op) == OP_CALL;
        if is_call && (m32_stack_ok(insn) == 0 || mem_native_store_ok() == 0) {
            return 0;
        }
        if u32::from(o.kind) == OPK_REG {
            let s = pin_slot(u32::from(o.reg));
            if o.high8 != 0 || s < 0 {
                return 0;
            }
            a64_mov_reg(b, 0, JT1, pin_hreg(s));
        } else if u32::from(o.kind) == OPK_MEM {
            if emit_mem_ea(b, insn, o, JTA) == 0 {
                return 0;
            }
            emit_target_load(b, insn, 4, exit_sites, n_exits);
        } else {
            return 0;
        }
        let retaddr = u64::from((x.rip + u64::from(x.len)) as u32);
        let mut adr_site = core::ptr::null_mut();
        if is_call {
            let hs = pin_hreg(pin_slot(crate::cpu::RSP));
            if m32_ras_ok(insn) != 0 {
                adr_site = m32_ras_push(b, retaddr);
            }
            a64_mov_imm64(b, JT0, retaddr);
            a64_sub_imm(b, 0, JTA, hs, 4);
            m32_stack_st(b, JT0, JTA);
            a64_mov_reg(b, 0, hs, JTA);
        }
        a64_try_orr_imm(b, 1, JT1, JT1, JIT_KEY_M32);
        G_IND_TREG.store(JT1, Relaxed);
        G_IND_M32.store(1, Relaxed);
        if adr_site.is_null() {
            emit_indirect_tail(b, epi_sites, n_epi);
            return 1;
        }
        let mut cont = core::ptr::null_mut::<u32>();
        G_IND_CALL_CONT.store(&raw mut cont, Relaxed);
        G_IND_CALL_TOCONT.store(core::ptr::null_mut(), Relaxed);
        emit_indirect_tail(b, epi_sites, n_epi);
        let to_cont = G_IND_CALL_TOCONT.load(Relaxed);
        G_IND_CALL_CONT.store(core::ptr::null_mut(), Relaxed);
        assert!(
            !cont.is_null() && !to_cont.is_null(),
            "32-bit indirect call: no continuation site"
        );
        patch_local_adr(adr_site, cont, JT0);
        a64_patch_b(to_cont, a64_label(b));
        let pb_ret = emit_body_chain_tail(b, retaddr, 0, epi_sites, n_epi);
        set_return_edge(retaddr, pb_ret);
    }
    1
}

/// Port of C `emit_indirect_jmp` (src/jit.c:20774).
///
/// A jump through a rip-relative slot, a Mach-O stub's jmp *GOT or an import thunk, goes where the slot pointed when
/// the block was translated nearly every time, since such a slot is bound once.  The target it loads is compared with
/// that value, and when they agree the block chains straight to it; only a slot that has changed since goes through
/// the per-site cache and hash probe, as every such jump did before.  The comparison leaves the flags alone.
/// OCERZ_NO_SLOT_CHAIN=1 turns it off.
///
/// # Safety
///
/// As [`emit_branch_target`].
pub(super) unsafe fn emit_indirect_jmp(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if u32::from(x.op) != crate::decode::OP_JMP || u32::from(x.ops[0].kind) == crate::decode::OPK_IMM {
            return 0;
        }
        if x.mode32 != 0 {
            return emit_indirect32(b, insn, exit_sites, n_exits, epi_sites, n_epi);
        }
        if env_set!(c"OCERZ_NO_INLINE_INDIRECT") {
            return 0;
        }
        if u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        if env_set!(c"OCERZ_EXP_MAT_IND") {
            emit_materialize(b);
        }
        if emit_branch_target(b, insn, &x.ops[0], exit_sites, n_exits) == 0 {
            return 0;
        }
        let mut slot_to = 0;
        if G_NO_CHAIN.load(Relaxed) == 0
            && G_IND_TREG.load(Relaxed) == JT1
            && slot_guest_target(&x.ops[0], &raw mut slot_to) != 0
        {
            emit_const_lit(b, JT2, slot_to);
            a64_eor_reg(b, 1, JT2, JT2, JT1, 0);
            let moved = a64_label(b);
            a64_cbnz(b, 1, JT2, 0);
            let edge_class = body_edge_pin_class();
            let body_edge = i32::from(edge_class >= 0);
            let poll = i32::from(slot_to <= G_SELF_RIP.load(Relaxed));
            let pb = emit_static_chain_tail(b, slot_to, poll, body_edge, epi_sites, n_epi);
            set_jcc_edge(0, slot_to, pb, edge_class);
            G_N_JCC_EDGES.store(1, Relaxed);
            a64_patch_cbz(moved, a64_label(b));
        }
        emit_indirect_tail(b, epi_sites, n_epi);
    }
    1
}

/// C `BRIDGE_FAST_DEPTH_MAX_K` (src/jit.c:20808).
pub(super) const BRIDGE_FAST_DEPTH_MAX_K: u32 = 16;

/// Port of C `bridge_fastcall_enabled` (src/jit.c:20810).
pub(super) fn bridge_fastcall_enabled() -> i32 {
    i32::from(cached!(
        bool,
        crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32
            && getenv(c"OCERZ_NO_BRIDGE_FASTCALL").is_none()
    ))
}

/// Port of C `objc_fastcall_enabled` (src/jit.c:20820): `objc_msgSend`'s stub calls `ocerz_objc_fastcall`
/// (src/objcbridge.c); OCERZ_NO_OBJC_FASTCALL=1 keeps it on `ocerz_vdylib_fastcall`, and so do the logs that count or
/// print every crossing.
pub(super) fn objc_fastcall_enabled() -> i32 {
    i32::from(cached!(
        bool,
        getenv(c"OCERZ_NO_OBJC_FASTCALL").is_none()
            && getenv(c"OCERZ_BRIDGESTAT").is_none()
            && getenv(c"OCERZ_BRIDGELOG").is_none()
            && getenv(c"OCERZ_BRIDGELOG_MATCH").is_none()
            && getenv(c"OCERZ_OBJCLOG").is_none()
    ))
}

// TODO(port): C macro LEAF_EPOCH_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , jit_scratch ) + 8 ) (src/jit.c:20829)

/// Port of C `leaf_inplace_enabled` (src/jit.c:20831).
pub(super) fn leaf_inplace_enabled() -> i32 {
    i32::from(cached!(
        bool,
        getenv(c"OCERZ_NO_LEAF_INPLACE").is_none()
            && getenv(c"OCERZ_BRIDGESTAT").is_none()
            && getenv(c"OCERZ_BRIDGELOG").is_none()
    ))
}

/// Port of C `emit_leaf_call_ret` (src/jit.c:20844): calls a leaf routine where the guest called its stub and returns
/// to the guest's caller; the branch it returns is taken when the routine declined.
///
/// # Safety
///
/// `b` a valid emission buffer, `leaf` inside the leaf routines, `low` null or valid, the epilogue sites the block's;
/// under the JIT lock.
pub(super) unsafe fn emit_leaf_call_ret(
    b: *mut A64Buf,
    leaf: *const c_void,
    writes: i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
    low: *const LeafLow,
) -> *mut u32 {
    let retire_count = crate::jit::JIT_RETIRE_COUNT.as_ptr() as u64;
    // SAFETY: per the contract.
    unsafe {
        if writes != 0 {
            tc_imm64(b, JT0, TCR_SYM, TCS_RETIRE_COUNT, retire_count);
            a64_ldr(b, 8, JT0, JT0, 0);
            a64_str(b, 8, JT0, 20, LEAF_EPOCH_OFF);
        }
        let mut low_fail = [core::ptr::null_mut::<u32>(); 4];
        let mut n_low_fail = 0;
        if !low.is_null() {
            emit_leaf_low_args(b, low, low_fail.as_mut_ptr(), &raw mut n_low_fail);
        }
        let lo = crate::leaf::ocerz_leaf_lo.as_ptr();
        let leaf_off = leaf as isize - lo as isize;
        let jit = G_XLAT_JIT.load(Relaxed);
        let leaf_at = if !jit.is_null() && !(*jit).leaf_near.is_null() {
            (*jit).leaf_near.wrapping_offset(leaf_off).cast::<u8>()
        } else {
            leaf.cast::<u8>()
        };
        let leaf_words = (leaf_at as isize - (*b).p as isize) / 4;
        // the Wine layout's x16 holds the guest's rsi meanwhile
        let call_reg = if !low.is_null() { 30 } else { 16 };
        if G_TC_ON.load(Relaxed) != 0 {
            tc_imm64(b, call_reg, TCR_LEAF, leaf_off as u64, leaf_at as u64);
            a64_blr(b, call_reg);
        } else if leaf_words > -(1 << 25) && leaf_words < (1 << 25) {
            a64_emit32(b, 0x9400_0000 | (leaf_words as u32 & 0x03ff_ffff));
        } else {
            a64_mov_imm64(b, call_reg, leaf_at as u64);
            a64_blr(b, call_reg);
        }
        G_CALLOUT_SEQ.fetch_add(1, Relaxed);
        if !low.is_null() {
            for &site in &low_fail[..n_low_fail as usize] {
                a64_patch_bcond(site, a64_label(b));
            }
            emit_leaf_low_restore(b, low);
        }
        let declined = a64_label(b);
        a64_cbnz(b, 1, JT0, 0);
        if !low.is_null() {
            emit_leaf_low_result(b, low);
        }
        emit_reload_mem_base(b);
        let rsp = pin_hreg(pin_slot(crate::cpu::RSP));
        if !low.is_null() && G_LOWPTR.load(Relaxed) == 0 {
            // The Wine layout's return address is at rsp plus the stack delta in x0, as pop's.
            a64_ldr_regoff(b, 8, JT1, rsp, JGB, 0);
            a64_add_imm(b, 1, rsp, rsp, 8);
        } else {
            a64_ldr_post64(b, JT1, rsp, 8);
        }
        let mut retired = core::ptr::null_mut();
        if writes != 0 {
            a64_ldr(b, 8, JT2, 20, LEAF_EPOCH_OFF);
            tc_imm64(b, JT0, TCR_SYM, TCS_RETIRE_COUNT, retire_count);
            a64_ldr(b, 8, JT0, JT0, 0);
            a64_subs_reg(b, 1, A64_ZR as i32, JT0, JT2, 0);
            retired = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
        }
        a64_ldp_post(b, JTF, 30, 31, 16);
        a64_subs_reg(b, 1, A64_ZR as i32, JTF, JT1, 0);
        let miss_ne = a64_label(b);
        a64_bcond(b, A64_NE as i32, 0);
        let miss_z = a64_label(b);
        a64_cbz(b, 1, 30, 0);
        emit_xmm_spill_unless_global(b);
        a64_ret(b);
        let miss = a64_label(b);
        a64_patch_bcond(miss_ne, miss);
        a64_patch_cbz(miss_z, miss);
        if !retired.is_null() {
            a64_patch_bcond(retired, miss);
        }
        a64_str(b, 8, JT1, 20, RIP_OFF);
        emit_step_epilogue_branch(b, epi_sites, n_epi);
        declined
    }
}

/// Port of C `leaf_regs_ok` (src/jit.c:20910): whether the pins are the ones a leaf routine's registers are.
pub(super) fn leaf_regs_ok() -> i32 {
    use crate::cpu::{RAX, RDI, RDX, RSI, RSP};
    let no_blret = cached!(bool, getenv(c"OCERZ_NO_BLRET").is_some());
    let pinned_in = |greg: u32, hreg: i32| pin_slot(greg) >= 0 && pin_hreg(pin_slot(greg)) == hreg;
    i32::from(
        G_PIN_CLASS.load(Relaxed) == 3
            && pin_slot(RSP) >= 0
            && stack_plain_access_ok() != 0
            && ras_body_only() != 0
            && host_ras_enabled() != 0
            && !no_blret
            && G_XLAT_MODE32.load(Relaxed) == 0
            && leaf_inplace_enabled() != 0
            && crate::mem::GUEST_BASE.load(Relaxed) == 0
            && pinned_in(RAX, 21)
            && pinned_in(RDI, 28)
            && pinned_in(RSI, 27)
            && pinned_in(RDX, 23),
    )
}

/// Port of C `leaf_layout_ok` (src/jit.c:20921).
pub(super) fn leaf_layout_ok() -> i32 {
    i32::from(jgb_usable() != 0 && stack_guard_needed() == 0 && leaf_regs_ok() != 0)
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
///
/// The in-place routines in the Wine layout.  A guest pointer is the host address there from 12 GB up to the top
/// strip, and `low_base` further on below 12 GB, so the block hands a routine its pointers translated.  It first
/// checks that each range the routine may touch lies on one side of 12 GB and, above it, below the top strip;
/// otherwise the routine is not called.  Meanwhile the guest's rdi waits in x17 and its rsi in x16, which only the
/// hoist uses, and `select_low_hoist` leaves these blocks alone; both go back before anything else runs, called or
/// not; the routine is called through x30, which the call overwrites anyway.
///
/// A range is known only for a routine given a length.  strlen is asked as strnlen up to 12 GB or the top strip, and
/// is declined when it gets there, as a string running on across would be; strnlen's bound is cut the same way.
/// strcmp and strchr scan with no bound at all and keep their translation.  memchr's answer, a host pointer, is turned
/// back into the guest's; memmove and memset answer their first argument as the guest gave it.  The return address is
/// popped through the stack delta in x0, so this needs that delta (`lowstack_delta_ok`).  OCERZ_NO_LEAF_LOW=1 turns it
/// off.
pub(super) fn leaf_low_layout_ok() -> i32 {
    i32::from(leaf_low_ok(false))
}

/// Port of C `leaf_low_native_ok` (src/jit.c:20963): native mode's stubs in the same layout (`emit_bridge_fastcall`):
/// the pointers are the same two kinds there.
pub(super) fn leaf_low_native_ok() -> i32 {
    i32::from(leaf_low_ok(true))
}

/// Port of C `leaf_low_shape` (src/jit.c:20971): which arguments of `leaf` are pointers, and what it answers; 0 for a
/// routine the Wine layout cannot call.
///
/// # Safety
///
/// `s` writable.
pub(super) unsafe fn leaf_low_shape(leaf: *const c_void, s: *mut LeafLow) -> i32 {
    use crate::leaf::*;
    let is = |f: unsafe extern "C" fn()| leaf == f as *const c_void;
    let mut shape = LeafLow {
        ptrs: 0,
        len: 0,
        clamp: 0,
        result: 0,
        call: leaf,
    };
    let found = if is(ocerz_leaf_memmove) || is(ocerz_leaf_memset) {
        (shape.ptrs, shape.len, shape.result) = (if is(ocerz_leaf_memmove) { 3 } else { 1 }, 1, 1);
        true
    } else if is(ocerz_leaf_memcmp) || is(ocerz_leaf_strncmp) {
        (shape.ptrs, shape.len) = (3, 1);
        true
    } else if is(ocerz_leaf_memchr) {
        (shape.ptrs, shape.len, shape.result) = (1, 1, 2);
        true
    } else if is(ocerz_leaf_strnlen) {
        (shape.ptrs, shape.clamp) = (1, 2);
        true
    } else if is(ocerz_leaf_strlen) {
        (shape.ptrs, shape.clamp) = (1, 1);
        shape.call = ocerz_leaf_strnlen as unsafe extern "C" fn() as *const c_void;
        true
    } else {
        false
    };
    // SAFETY: per the contract.
    unsafe { s.write(shape) };
    i32::from(found)
}

/// Port of C `leaf_low_entry` (src/jit.c:21000): whether the block at `rip` starts a routine [`leaf_low_shape`] takes,
/// so the hoist must keep off x17 and x29.
pub(super) fn leaf_low_entry(rip: u64) -> i32 {
    if crate::mem::LOW_BASE.load(Relaxed) == 0
        || crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32
        || leaf_inplace_enabled() == 0
        || env_set!(c"OCERZ_NO_LEAF_LOW")
    {
        return 0;
    }
    let mut writes = 0;
    let mut s = LeafLow {
        ptrs: 0,
        len: 0,
        clamp: 0,
        result: 0,
        call: core::ptr::null(),
    };
    // SAFETY: both out-pointers are locals.
    unsafe {
        let leaf = crate::dyldapi::dyldapi_leaf_entry(rip, &raw mut writes);
        i32::from(!leaf.is_null() && leaf_low_shape(leaf, &raw mut s) != 0)
    }
}

/// Port of C `emit_leaf_low_args` (src/jit.c:21019): before the call: rdi and rsi saved (x17, x16), x9 set to
/// declined, and each pointer checked and translated.  A check that fails branches to after the call (*fail), where
/// the registers go back and x9 sends the block on to the translation.  x10 holds 12 GB, x11 the top strip, x12
/// `low_base`; for each pointer x13 is where its range ends, x14 the end of its side, x15 what it is moved by.
///
/// # Safety
///
/// `b` a valid emission buffer, `s` valid, `fail` with room for four sites.
pub(super) unsafe fn emit_leaf_low_args(b: *mut A64Buf, s: *const LeafLow, fail: *mut *mut u32, n_fail: *mut i32) {
    // SAFETY: per the contract.
    unsafe {
        let s = &*s;
        let mut fails = |b: *mut A64Buf, cond: u32| {
            *fail.add(*n_fail as usize) = a64_label(b);
            *n_fail += 1;
            a64_bcond(b, cond as i32, 0);
        };
        a64_mov_reg(b, 1, JMEMBASE, LEAF_RDI);
        a64_mov_reg(b, 1, JMEMBASE2, LEAF_RSI);
        a64_movz(b, JT0, 1, 0);
        a64_movz(b, JT1, (crate::mem::LOW_LIMIT >> 32) as u16, 2);
        a64_mov_imm64(b, JT2, crate::mem::TOP_LO);
        a64_mov_imm64(b, JTF, crate::mem::LOW_BASE.load(Relaxed));
        for k in 0..2 {
            if s.ptrs >> k & 1 == 0 {
                continue;
            }
            let hp = if k != 0 { LEAF_RSI } else { LEAF_RDI };
            if s.len != 0 {
                a64_adds_reg(b, 1, JTT, hp, LEAF_RDX, 0);
                fails(b, A64_CS);
            }
            a64_subs_reg(b, 1, A64_ZR as i32, hp, JT1, 0);
            a64_csel(b, 1, JTU, JT1, JT2, A64_CC as i32);
            a64_csel(b, 1, JTA, JTF, A64_ZR as i32, A64_CC as i32);
            if s.len != 0 {
                a64_subs_reg(b, 1, A64_ZR as i32, JTT, JTU, 0);
                fails(b, A64_HI);
            } else {
                // The bound goes in rsi: the distance to the side's end, none at all from the top strip on.
                a64_subs_reg(b, 1, LEAF_RSI, JTU, hp, 0);
                fails(b, A64_LS);
                if s.clamp == 2 {
                    a64_subs_reg(b, 1, A64_ZR as i32, LEAF_RSI, JMEMBASE2, 0);
                    a64_csel(b, 1, LEAF_RSI, LEAF_RSI, JMEMBASE2, A64_CC as i32);
                }
            }
            a64_add_reg(b, 1, hp, hp, JTA, 0);
        }
    }
}

/// Port of C `emit_leaf_low_restore` (src/jit.c:21059): after the call, on either path: a strnlen that stopped at the
/// bound the block set rather than the guest's declines, then the guest's rdi and rsi go back, with how far rdi was
/// moved kept in x10 for memchr's answer.
///
/// # Safety
///
/// `b` a valid emission buffer, `s` valid.
pub(super) unsafe fn emit_leaf_low_restore(b: *mut A64Buf, s: *const LeafLow) {
    // SAFETY: per the contract.
    unsafe {
        let s = &*s;
        if s.clamp != 0 {
            a64_subs_reg(b, 1, A64_ZR as i32, LEAF_RAX, LEAF_RSI, 0);
            a64_cset(b, JT1, A64_EQ as i32);
            if s.clamp == 2 {
                a64_subs_reg(b, 1, A64_ZR as i32, LEAF_RSI, JMEMBASE2, 0);
                a64_cset(b, JT2, A64_CC as i32);
                a64_and_reg(b, 1, JT1, JT1, JT2, 0);
            }
            a64_orr_reg(b, 1, JT0, JT0, JT1, 0);
        }
        if s.result == 2 {
            a64_sub_reg(b, 1, JT1, LEAF_RDI, JMEMBASE, 0);
        }
        a64_mov_reg(b, 1, LEAF_RDI, JMEMBASE);
        a64_mov_reg(b, 1, LEAF_RSI, JMEMBASE2);
    }
}

/// Port of C `emit_leaf_low_result` (src/jit.c:21078): the answer, once the routine has given one.
///
/// # Safety
///
/// `b` a valid emission buffer, `s` valid.
pub(super) unsafe fn emit_leaf_low_result(b: *mut A64Buf, s: *const LeafLow) {
    // SAFETY: per the contract.
    unsafe {
        if (*s).result == 1 {
            a64_mov_reg(b, 1, LEAF_RAX, LEAF_RDI);
        } else if (*s).result == 2 {
            let none = a64_label(b);
            a64_cbz(b, 1, LEAF_RAX, 0);
            a64_sub_reg(b, 1, LEAF_RAX, LEAF_RAX, JT1, 0);
            a64_patch_cbz(none, a64_label(b));
        }
    }
}

/// Port of C `emit_bridge_fastcall` (src/jit.c:21090): a native-mode import stub's jump made a call from inside the
/// block, in place for a leaf.
///
/// # Safety
///
/// `b` a valid emission buffer, `insns` the block's with `i` in range, the epilogue sites the block's; under the JIT
/// lock.
pub(super) unsafe fn emit_bridge_fastcall(
    b: *mut A64Buf,
    insns: *const X86Insn,
    i: i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    use crate::cpu::R11;
    use crate::decode::{OP_JMP, OP_MOV, OPK_IMM, OPK_MEM, OPK_REG};
    if bridge_fastcall_enabled() == 0 || G_XLAT_MODE32.load(Relaxed) != 0 || i < 1 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let insn = insns.add(i as usize);
        let x = &*insn;
        if u32::from(x.op) != OP_JMP || x.nops != 1 || u32::from(x.seg) != crate::cpu::SEG_NONE {
            return;
        }
        let o = &x.ops[0];
        if u32::from(o.kind) != OPK_MEM || o.riprel == 0 || o.size != 8 {
            return;
        }
        let mv = &*insns.add(i as usize - 1);
        if u32::from(mv.op) != OP_MOV
            || mv.nops != 2
            || u32::from(mv.seg) != crate::cpu::SEG_NONE
            || u32::from(mv.ops[0].kind) != OPK_REG
            || u32::from(mv.ops[0].reg) != R11
            || mv.ops[0].size != 4
            || mv.ops[0].high8 != 0
            || u32::from(mv.ops[1].kind) != OPK_IMM
        {
            return;
        }
        let trap = crate::dyldapi::DYLDAPI_LO + crate::dyldapi::BRIDGE_OFF;
        let slot = o.disp as u64;
        if crate::mem::addr_readable(slot) == 0
            || crate::mem::addr_readable(slot + 7) == 0
            || crate::mem::ld(slot, 8) != trap
        {
            return;
        }
        let id = u64::from(mv.ops[1].imm as u32);
        if crate::vdylib::vdylib_export_name(id, core::ptr::null_mut(), core::ptr::null_mut()) == 0
            || crate::vdylib::vdylib_trap_only(id) != 0
        {
            return;
        }
        let mut xin = 0xffffu16;
        let mut xout = 0xffffu16;
        if xmm_global_enabled() == 0 || crate::vdylib::vdylib_xmm_contract(id, &raw mut xin, &raw mut xout) == 0 {
            (xin, xout) = (0xffff, 0xffff);
        }
        let no_blret = cached!(bool, getenv(c"OCERZ_NO_BLRET").is_some());
        let low_off = cached!(bool, getenv(c"OCERZ_NO_LOW_BRIDGE_FASTCALL").is_some());
        let fast3 = G_PIN_CLASS.load(Relaxed) == 3
            && pin_slot(crate::cpu::RSP) >= 0
            && stack_plain_access_ok() != 0
            && if stack_guard_needed() != 0 {
                !low_off && low_stack_fast() != 0
            } else {
                jgb_usable() != 0
            };
        if !fast3 || ras_body_only() == 0 || host_ras_enabled() == 0 || no_blret {
            return;
        }

        let mut leaf_limit = 0u64;
        let mut leaf = if leaf_layout_ok() != 0 {
            crate::vdylib::vdylib_leaf(id, &raw mut leaf_limit)
        } else {
            core::ptr::null()
        };
        let mut leaf_low = LeafLow {
            ptrs: 0,
            len: 0,
            clamp: 0,
            result: 0,
            call: core::ptr::null(),
        };
        let mut leaf_lowp: *const LeafLow = core::ptr::null();
        if leaf.is_null()
            && leaf_low_native_ok() != 0
            && G_LLH_N.load(Relaxed) == 0
            && G_MEM_HOIST_GREG.load(Relaxed) < 0
        {
            let named = crate::vdylib::vdylib_leaf(id, &raw mut leaf_limit);
            if !named.is_null() && leaf_low_shape(named, &raw mut leaf_low) != 0 {
                leaf = named;
                leaf_lowp = &raw const leaf_low;
            } else {
                leaf_limit = 0;
            }
        }
        let host_slot = crate::mem::g2h(slot) as u64;
        // the slot read again at run time: the branch to take when it no longer holds the trap
        let slot_check = |b: *mut A64Buf| {
            a64_mov_imm64(b, JT1, host_slot);
            a64_ldr(b, 8, JT1, JT1, 0);
            a64_mov_imm64(b, JT2, trap);
            a64_subs_reg(b, 1, A64_ZR as i32, JT1, JT2, 0);
            let moved = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
            moved
        };

        l0_flush_all(b);
        if !leaf.is_null() {
            let mut leaf_sym = core::ptr::null();
            if crate::globals::VERBOSE.load(Relaxed) >= 1
                && crate::vdylib::vdylib_export_name(id, core::ptr::null_mut(), &raw mut leaf_sym) != 0
            {
                ocerz_log!(
                    "jit: {} is answered in place at {:#x} by {:p} from {:p}\n",
                    core::ffi::CStr::from_ptr(leaf_sym).to_string_lossy(),
                    x.rip,
                    leaf,
                    (*b).p
                );
            }
            // the branches out of the in-place call, each with whether it is a cbz/cbnz
            let mut leaf_out = [(core::ptr::null_mut::<u32>(), false); 3];
            let mut n_leaf_out = 0;
            leaf_out[n_leaf_out] = (slot_check(b), false);
            n_leaf_out += 1;
            if leaf_limit != 0 {
                a64_mov_imm64(b, JT0, leaf_limit);
                a64_subs_reg(b, 1, A64_ZR as i32, 23, JT0, 0);
                leaf_out[n_leaf_out] = (a64_label(b), false);
                n_leaf_out += 1;
                a64_bcond(b, A64_HI as i32, 0);
            }
            let call = if leaf_lowp.is_null() { leaf } else { leaf_low.call };
            let declined = emit_leaf_call_ret(b, call, i32::from(leaf_limit != 0), epi_sites, n_epi, leaf_lowp);
            leaf_out[n_leaf_out] = (declined, true);
            n_leaf_out += 1;
            for &(site, is_cbz) in &leaf_out[..n_leaf_out] {
                if is_cbz {
                    a64_patch_cbz(site, a64_label(b));
                } else {
                    a64_patch_bcond(site, a64_label(b));
                }
            }
            if !leaf_lowp.is_null() {
                ea_cache_reset();
            }
        }
        let to_plain = slot_check(b);
        let to_deep = emit_depth_check(b);

        G_YMMH_ZERO.store(0, Relaxed);
        emit_xmm_pinned_io(b, 16, xin, false);
        emit_spill_pinned(b);
        a64_mov_reg(b, 1, 0, 19);
        a64_mov_reg(b, 1, 1, 20);
        G_TC_BAD.store(1, Relaxed);
        let objc = objc_fastcall_enabled() != 0 && crate::vdylib::vdylib_is_handler(id, c"objc_msgSend".as_ptr()) != 0;
        let target = if objc {
            crate::objcbridge::objc_fastcall as unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32
        } else {
            crate::vdylib::vdylib_fastcall as unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32
        };
        a64_mov_imm64(b, 16, target as usize as u64);
        a64_blr(b, 16);
        G_CALLOUT_SEQ.fetch_add(1, Relaxed);
        emit_fastcall_return(b, 16, xout, false, epi_sites, n_epi);

        let plain = a64_label(b);
        a64_patch_bcond(to_plain, plain);
        a64_patch_bcond(to_deep, plain);
    }
}

/// Port of C `emit_trap_exit` (src/jit.c:21249): a trap's block (`G_TRAP_BLOCK`) whose call cannot be made from inside
/// it hands the trap to the run loop as before: rip at the trap and `OCERZ_EUNSUP`, which leaves the dispatch stub (it
/// would find this very block again) for the run loop, whose interpreter step dispatches the trap.  Its `jmp [slot]`
/// would come back here too.
///
/// # Safety
///
/// As [`emit_bridge_fastcall`].
pub(super) unsafe fn emit_trap_exit(b: *mut A64Buf, trap: u64, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, JT1, trap);
        a64_str(b, 8, JT1, 20, RIP_OFF);
        a64_mov_imm64(b, 0, i64::from(crate::types::EUNSUP) as u64);
        *epi_sites.add(*n_epi as usize) = a64_label(b);
        a64_b(b, 0);
        *n_epi += 1;
    }
}

/// Port of C `emit_bridge_fastcall32` (src/jit.c:21261): the i386 form of [`emit_bridge_fastcall`], for m32 programs.
///
/// # Safety
///
/// As [`emit_bridge_fastcall`].
pub(super) unsafe fn emit_bridge_fastcall32(
    b: *mut A64Buf,
    insns: *const X86Insn,
    i: i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        if emit_bridge_fastcall32_body(b, insns, i, epi_sites, n_epi) == 0 && G_TRAP_BLOCK.load(Relaxed) != 0 {
            emit_trap_exit(b, (*insns.add(i as usize)).rip, epi_sites, n_epi);
        }
    }
}

/// Port of C `m32_fastcall_enabled` (src/jit.c:21270): m32 crosses into arm64 frameworks in either mode (it has no x86
/// shared cache to use), so its fast calls do not wait for -native as the `x86_64` bridge's do: started without it, a
/// 32-bit program made every call through the run loop.
pub(super) fn m32_fastcall_enabled() -> i32 {
    i32::from(cached!(
        bool,
        getenv(c"OCERZ_NO_BRIDGE_FASTCALL").is_none() && getenv(c"OCERZ_NO_M32_FASTCALL").is_none()
    ))
}

/// Port of C `emit_bridge_fastcall32_body` (src/jit.c:21278).
///
/// An m32 import stub is a lone `jmp dword [slot]` whose slot holds the export's own trap address (src/m32_dyld.c).
/// When it does as the block is translated, the jump becomes a call to `m32_fastcall` from inside the block, followed
/// by the ret through the shadow stack that the export's own code would have ended with, as in 64-bit code; the slot
/// is compared again at run time, and the host stack's depth too.  Only xmm0-7 are spilled and filled, the registers
/// i386 code can name.  Batman: Arkham Asylum's render thread made about 30,000 such calls a frame (OpenGL, CGL, the
/// clock), each one through the run loop and the trap lookup before.  OCERZ_NO_M32_FASTCALL=1 turns it off, and
/// OCERZ_NO_M32_LEAF=1 the in-place leaves.
///
/// # Safety
///
/// As [`emit_bridge_fastcall`].
pub(super) unsafe fn emit_bridge_fastcall32_body(
    b: *mut A64Buf,
    insns: *const X86Insn,
    i: i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    use crate::cpu::{RAX, RDX, REG_NONE, RSP};
    use crate::decode::{OP_JMP, OPK_MEM};
    // SAFETY: per the contract.
    unsafe {
        let insn = insns.add(i as usize);
        let x = &*insn;
        if m32_fastcall_enabled() == 0 || G_XLAT_MODE32.load(Relaxed) == 0 || crate::m32::M32_ACTIVE.load(Relaxed) == 0
        {
            return 0;
        }
        if u32::from(x.op) != OP_JMP || x.nops != 1 || u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        let o = &x.ops[0];
        if u32::from(o.kind) != OPK_MEM
            || o.riprel != 0
            || o.size != 4
            || u32::from(o.base) != REG_NONE
            || u32::from(o.index) != REG_NONE
        {
            return 0;
        }
        let slot = u64::from(o.disp as u32);
        if crate::mem::addr_readable(slot) == 0 || crate::mem::addr_readable(slot + 3) == 0 {
            return 0;
        }
        let trap = crate::mem::ld(slot, 4) as u32;
        let lo = crate::dyldapi::DYLDAPI_LO;
        if u64::from(trap) < lo + crate::m32::M32_ID_FIRST || u64::from(trap) >= lo + crate::m32::M32_ID_LIMIT {
            return 0;
        }
        let no_blret = cached!(bool, getenv(c"OCERZ_NO_BLRET").is_some());
        let fast3 = G_PIN_CLASS.load(Relaxed) == 3
            && pin_slot(RSP) >= 0
            && stack_plain_access_ok() != 0
            && jgb_usable() != 0
            && stack_guard_needed() == 0;
        if !fast3 || ras_body_only() == 0 || host_ras_enabled() == 0 || no_blret {
            return 0;
        }

        l0_flush_all(b);
        a64_mov_imm64(b, JT1, slot + crate::mem::GUEST_BASE.load(Relaxed));
        a64_ldr(b, 4, JT1, JT1, 0);
        a64_mov_imm64(b, JT2, u64::from(trap));
        a64_subs_reg(b, 0, A64_ZR as i32, JT1, JT2, 0);
        let to_plain = a64_label(b);
        a64_bcond(b, A64_NE as i32, 0);

        let leaf = if env_set!(c"OCERZ_NO_M32_LEAF") {
            core::ptr::null()
        } else {
            crate::m32_leaf::m32_leaf_for(trap)
        };
        if !leaf.is_null()
            && (*leaf).nargs <= if (*leaf).tramp != 0 { 7 } else { 8 }
            && pin_slot(RAX) >= 0
            && pin_slot(RDX) >= 0
        {
            emit_m32_leaf(b, leaf, epi_sites, n_epi);
            a64_patch_bcond(to_plain, a64_label(b));
            if G_TRAP_BLOCK.load(Relaxed) != 0 {
                emit_trap_exit(b, x.rip, epi_sites, n_epi);
            }
            return 1;
        }
        let to_deep = emit_depth_check(b);

        G_YMMH_ZERO.store(0, Relaxed);
        emit_xmm_pinned_io(b, 8, 0xff, false);
        emit_spill_pinned(b);
        a64_mov_reg(b, 1, 0, 19);
        a64_mov_reg(b, 1, 1, 20);
        a64_mov_imm64(b, 2, u64::from(trap));
        G_TC_BAD.store(1, Relaxed);
        let call = crate::m32_bridge::m32_fastcall as unsafe extern "C" fn(*mut Vm, *mut Cpu, u32) -> i32;
        a64_mov_imm64(b, 16, call as usize as u64);
        a64_blr(b, 16);
        G_CALLOUT_SEQ.fetch_add(1, Relaxed);
        emit_fastcall_return(b, 8, 0xff, true, epi_sites, n_epi);

        let plain = a64_label(b);
        a64_patch_bcond(to_plain, plain);
        a64_patch_bcond(to_deep, plain);
        if G_TRAP_BLOCK.load(Relaxed) != 0 {
            emit_trap_exit(b, x.rip, epi_sites, n_epi);
        }
    }
    1
}

/// Port of C `emit_known_call` (src/jit.c:21465).
///
/// A call through a rip-relative slot, a Windows import, call `[__imp_x]`, goes where the slot pointed when the block
/// was translated nearly every time, as a jump through one does ([`emit_indirect_jmp`]).  The target it loads is
/// compared with that value, and when they agree the call is the direct one [`emit_call_ret`] makes: the shadow pair,
/// the push, a bl the callee's body is chained to, and the return landing on the word after it.  Only a slot that has
/// moved since pays for the per-site cache and hash probe, in the cold part of a split block, and returns to the same
/// continuation.  It was 22 instructions with a blr before, and the return landed on a branch to the code after the
/// probe.  The comparison leaves the flags alone.  OCERZ_NO_SLOT_CALL=1 turns it off.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, the epilogue sites the block's; under the JIT
/// lock.
pub(super) unsafe fn emit_known_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    retaddr: u64,
    to: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let hs = pin_hreg(pin_slot(crate::cpu::RSP));
        emit_const_lit(b, JT2, to);
        a64_eor_reg(b, 1, JT2, JT2, G_IND_TREG.load(Relaxed), 0);
        let moved = a64_label(b);
        a64_cbnz(b, 1, JT2, 0);

        G_CHAIN_TARGET.store(to, Relaxed);
        // the shadow pair (guest address in `reg`, the adr of the continuation) and the guest's push
        let push_pair = |b: *mut A64Buf, reg: i32| {
            emit_const_lit(b, reg, retaddr);
            let adr_site = a64_label(b);
            a64_emit32(b, 0x1000_0000 | JT0 as u32);
            a64_stp_pre(b, reg, JT0, 31, -16);
            emit_stack_push64(b, insn, hs, reg);
            adr_site
        };
        let adr_site = push_pair(b, JT1);
        let (pb_callee, cont) = emit_bl_and_cont(b, adr_site);
        G_TAIL_GAP.store(0, Relaxed);
        let pb_ret = emit_body_chain_tail(b, retaddr, 0, epi_sites, n_epi);
        let n_cold = G_N_COLD_EXIT.load(Relaxed);
        if G_SPLIT_HOT.load(Relaxed) != 0 && n_cold < COLD_EXIT_MAX {
            let exit = &mut (&mut *G_COLD_EXIT.get())[n_cold as usize];
            *exit = core::mem::zeroed();
            exit.site = pb_callee;
            exit.rip = to;
            exit.link = 1;
            G_N_COLD_EXIT.store(n_cold + 1, Relaxed);
        } else {
            emit_callee_fallback(b, pb_callee, to, epi_sites, n_epi);
        }
        G_CHAIN_TARGET.store(0, Relaxed);

        split_go_cold(b);
        a64_patch_cbz(moved, a64_label(b));
        let adr_ind = push_pair(b, JT2);
        let mut cont_ind = core::ptr::null_mut::<u32>();
        G_IND_CALL_CONT.store(&raw mut cont_ind, Relaxed);
        G_IND_CALL_TOCONT.store(core::ptr::null_mut(), Relaxed);
        emit_indirect_tail(b, epi_sites, n_epi);
        let to_cont = G_IND_CALL_TOCONT.load(Relaxed);
        G_IND_CALL_CONT.store(core::ptr::null_mut(), Relaxed);
        assert!(
            !cont_ind.is_null() && !to_cont.is_null(),
            "slot call: no continuation site"
        );
        patch_local_adr(adr_ind, cont_ind, JT0);
        a64_patch_b(to_cont, cont);

        set_call_jcc_edges(to, pb_callee, retaddr, pb_ret);
    }
    1
}

/// Port of C `emit_slot_call` (src/jit.c:21531).
///
/// # Safety
///
/// As [`emit_known_call`].
pub(super) unsafe fn emit_slot_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    retaddr: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    let mut to = 0;
    // SAFETY: per the contract.
    unsafe {
        if env_set!(c"OCERZ_NO_SLOT_CALL")
            || host_ras_enabled() == 0
            || G_IND_TREG.load(Relaxed) != JT1
            || slot_guest_target(&(*insn).ops[0], &raw mut to) == 0
        {
            return 0;
        }
        emit_known_call(b, insn, retaddr, to, epi_sites, n_epi)
    }
}

/// C `IND_SITE_N` (src/jit.c:21546).
pub(super) const IND_SITE_N: usize = 65536;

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
///
/// The per-site cache of every indirect call site, by the site's rip, so that a hot function's second translation can
/// ask where the first one's calls went.  Entries are written when the first tier allocates a call site's cache and
/// read under the JIT lock; a site seen again replaces its entry.
pub(super) fn ind_site_slot(rip: u64) -> usize {
    (rip.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) as usize & (IND_SITE_N - 1)
}

/// Port of C `ind_site_note` (src/jit.c:21552).
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn ind_site_note(rip: u64, psc: *mut JitPscEnt) {
    // SAFETY: per the contract.
    let table = unsafe { &mut *G_IND_SITE.get() };
    let mut i = ind_site_slot(rip);
    for _ in 0..8 {
        if table[i].rip == 0 || table[i].rip == rip {
            break;
        }
        i = (i + 1) & (IND_SITE_N - 1);
    }
    table[i].rip = rip;
    table[i].psc = psc;
}

/// Port of C `ind_site_find` (src/jit.c:21561).
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn ind_site_find(rip: u64) -> *mut JitPscEnt {
    // SAFETY: per the contract.
    let table = unsafe { &*G_IND_SITE.get() };
    let mut i = ind_site_slot(rip);
    for _ in 0..8 {
        if table[i].rip == rip {
            return table[i].psc;
        }
        if table[i].rip == 0 {
            break;
        }
        i = (i + 1) & (IND_SITE_N - 1);
    }
    core::ptr::null_mut()
}

/// Port of C `emit_mono_call` (src/jit.c:21586).
///
/// A call through a register or a table, call [rax+0x18] as a virtual method is called, whose site has only ever
/// reached one function.  Its first translation's per-site cache says so: an entry's rip word is the target with its
/// column's retire generation above bit 48 (and the key's flag bits higher still), filled in the column the target
/// hashes to, so every entry that is filled and in its own column names a target, retired or not.  When all of them
/// name the same one and the JIT has a block for it, the second translation compares the loaded target with it and
/// makes the direct call [`emit_known_call`] makes, the per-site cache taking any other target, out of the hot code.
/// A site whose cache holds two targets keeps the cache.  OCERZ_NO_MONO_CALL=1 turns it off.
///
/// # Safety
///
/// As [`emit_known_call`].
pub(super) unsafe fn emit_mono_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    retaddr: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    let jit = G_XLAT_JIT.load(Relaxed);
    // SAFETY: per the contract; a site's PSC_N entries are only read atomically here.
    unsafe {
        if G_TIER2.load(Relaxed) == 0 || env_set!(c"OCERZ_NO_MONO_CALL") || host_ras_enabled() == 0 || jit.is_null() {
            return 0;
        }
        let t = ind_site_find((*insn).rip);
        if t.is_null() {
            return 0;
        }
        let mut to = 0u64;
        for k in 0..PSC_N {
            let e = t.add(k as usize);
            let r = AtomicU64::from_ptr(&raw mut (*e).rip).load(Relaxed);
            let body = AtomicU64::from_ptr((&raw mut (*e).body).cast()).load(Relaxed);
            if r == PSC_EMPTY_RIP || body == 0 {
                continue;
            }
            let a = r & ((1 << PSC_GEN_SHIFT) - 1);
            let mixed = if psc_mix_on() != 0 { a ^ (a >> 5) } else { a };
            if (mixed >> 2) & (PSC_N - 1) != k || a == 0 {
                continue;
            }
            if to != 0 && a != to {
                return 0;
            }
            to = a;
        }
        let c = if to != 0 {
            cache_lookup(jit, to, 0)
        } else {
            core::ptr::null_mut()
        };
        if c.is_null() || (*c).code.is_none() {
            return 0;
        }
        emit_known_call(b, insn, retaddr, to, epi_sites, n_epi)
    }
}

/// Port of C `emit_indirect_call` (src/jit.c:21612): a call through a register or memory.
///
/// # Safety
///
/// As [`emit_branch_target`].
pub(super) unsafe fn emit_indirect_call(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> i32 {
    use crate::cpu::RSP;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        G_DBG_IND_SRC.store(x.rip, Relaxed);
        if u32::from(x.op) != crate::decode::OP_CALL || u32::from(x.ops[0].kind) == crate::decode::OPK_IMM {
            return 0;
        }
        if x.mode32 != 0 {
            return emit_indirect32(b, insn, exit_sites, n_exits, epi_sites, n_epi);
        }
        if env_set!(c"OCERZ_NO_INLINE_INDIRECT") {
            return 0;
        }
        if u32::from(x.seg) != crate::cpu::SEG_NONE || mem_native_store_ok() == 0 {
            return 0;
        }
        if env_set!(c"OCERZ_EXP_MAT_IND") {
            emit_materialize(b);
        }
        if emit_branch_target(b, insn, &x.ops[0], exit_sites, n_exits) == 0 {
            return 0;
        }
        let retaddr = x.rip + u64::from(x.len);
        let no_blret = cached!(bool, getenv(c"OCERZ_NO_BLRET").is_some());
        let fast3 = G_PIN_CLASS.load(Relaxed) == 3
            && pin_slot(RSP) >= 0
            && stack_plain_access_ok() != 0
            && stack_fast() != 0
            && G_NO_CHAIN.load(Relaxed) == 0
            && G_NO_RAS.load(Relaxed) == 0
            && ras_body_only() != 0
            && !no_blret;
        if fast3 {
            if emit_slot_call(b, insn, retaddr, epi_sites, n_epi) == 0
                && emit_mono_call(b, insn, retaddr, epi_sites, n_epi) == 0
            {
                emit_indirect_call_fast(b, insn, retaddr, epi_sites, n_epi);
            }
            return 1;
        }
        a64_mov_imm64(b, JT2, retaddr);
        emit_gpr_rd(b, 1, JT0, RSP);
        a64_sub_imm(b, 1, JTA, JT0, 8);
        emit_add_const(b, JTA, ea_fold());
        let skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
        emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
        G_EA_PLAIN.store(stack_plain_now(), Relaxed);
        emit_guest_store_ordered(b, 8, JT2, JTA, JTU);
        a64_sub_imm(b, 1, JT0, JT0, 8);
        emit_gpr_wr(b, JT0, RSP);
        patch_guard_skip(skip, a64_label(b));
        if G_NO_RAS.load(Relaxed) == 0 {
            emit_indirect_call_ras_push(b, retaddr);
        }
        emit_indirect_tail(b, epi_sites, n_epi);
    }
    1
}

/// Port of C `emit_slowcall` (src/jit.c:21725): an instruction handed to the interpreter from translated code: the
/// guest state written back, the call, and everything reloaded.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites`/`n_exits` the block's; under the
/// JIT lock.
pub(super) unsafe fn emit_slowcall(b: *mut A64Buf, insn: *const X86Insn, exit_sites: *mut *mut u32, n_exits: *mut i32) {
    use crate::decode::{OP_CALL, OP_POP, OP_PUSH, OP_RET};
    let lazy_end = G_LAZY_END.load(Relaxed);
    let mut lazy_pend = if lazy_end >= 0 { G_RSP_PEND.load(Relaxed) } else { 0 };
    let rs = pin_slot(crate::cpu::RSP);
    let lazy_hs = if rs >= 0 { pin_hreg(rs) } else { -1 };
    let pe_insns = G_PE_INSNS.load(Relaxed).cast_const();
    let cur = G_CUR_INSN_IDX.load(Relaxed);
    // SAFETY: per the contract; the block's instructions and elision tables are live.
    unsafe {
        // the change RSP's pushes and pops between instructions `from` and the current one make
        let rsp_delta = |from: i32| {
            let mut delta = 0i64;
            for m in from + 1..cur {
                let op = u32::from((*pe_insns.add(m as usize)).op);
                if op == OP_PUSH || op == OP_CALL {
                    delta -= 8;
                } else if op == OP_POP || op == OP_RET {
                    delta += 8;
                }
            }
            delta
        };
        if lazy_pend != 0 && lazy_hs >= 0 {
            emit_add_simm(b, lazy_hs, lazy_hs, lazy_pend);
        }

        if !pe_insns.is_null() && G_N_PE_REAL.load(Relaxed) != 0 && rs >= 0 {
            let hsp = pin_hreg(rs);
            for p in &(&*G_PE_REAL.get())[..G_N_PE_REAL.load(Relaxed) as usize] {
                if cur <= p.ci || cur >= p.rj {
                    continue;
                }
                let delta = rsp_delta(p.ci);
                a64_mov_imm64(b, JT1, p.ra);
                a64_str(b, 8, JT1, hsp, (-delta) as u32);
            }
        }

        l0_flush_all(b);
        emit_materialize(b);
        G_YMMH_ZERO.store(0, Relaxed);
        emit_xmm_pin_spill_all(b);
        emit_spill_pinned(b);
        a64_mov_reg(b, 1, 0, 19);
        a64_mov_reg(b, 1, 1, 20);
        {
            let blk = G_CUR_BLK.load(Relaxed);
            let base = if blk.is_null() {
                core::ptr::null()
            } else {
                (*blk).insns.cast_const()
            };
            let idx = if !base.is_null() && insn >= base && insn < base.wrapping_add((*blk).n_insns as usize) {
                insn.offset_from(base)
            } else {
                -1
            };
            let keep = G_KEEP.load(Relaxed);
            let keep_n = G_KEEP_N.load(Relaxed) as isize;
            let run_last = G_SLOW_RUN_LAST.load(Relaxed) as isize;
            let kept = idx >= 0 && !keep.is_null() && idx < keep_n;
            if kept && run_last >= idx && run_last < keep_n {
                for k in idx..=run_last {
                    *keep.offset(k) = 1;
                }
                tc_imm64(b, 2, TCR_BLK, 0, blk as u64);
                a64_ldr(b, 8, 3, 20, JIT_SCRATCH_OFF);
                a64_mov_imm64(b, 4, run_last as u64);
                let f = jit_exec_run_at as unsafe extern "C" fn(*mut Vm, *mut Cpu, *const JitBlock, u64, u64) -> i32;
                tc_imm64(b, 16, TCR_SYM, TCS_EXEC_RUN_AT, f as usize as u64);
            } else if kept {
                *keep.offset(idx) = 1;
                tc_imm64(b, 2, TCR_BLK, 0, blk as u64);
                a64_mov_imm64(b, 3, idx as u64);
                let f = jit_exec_one_at as unsafe extern "C" fn(*mut Vm, *mut Cpu, *const JitBlock, u64) -> i32;
                tc_imm64(b, 16, TCR_SYM, TCS_EXEC_ONE_AT, f as usize as u64);
            } else {
                G_NO_COMPACT.store(1, Relaxed);
                if idx >= 0 {
                    tc_imm64(b, 2, TCR_INSN, idx as u64, insn as u64);
                } else {
                    G_TC_BAD.store(1, Relaxed);
                    a64_mov_imm64(b, 2, insn as u64);
                }
                let f = crate::jit::jit_exec_one as unsafe extern "C" fn(*mut Vm, *mut Cpu, *const X86Insn) -> i32;
                tc_imm64(b, 16, TCR_SYM, TCS_EXEC_ONE, f as usize as u64);
            }
        }
        a64_blr(b, 16);
        G_CALLOUT_SEQ.fetch_add(1, Relaxed);
        emit_fill_pinned(b);
        emit_xmm_pin_load_all(b);
        yc_reload_all(b);
        *exit_sites.add(*n_exits as usize) = a64_label(b);
        a64_cbnz(b, 0, 0, 0);
        *n_exits += 1;
        emit_reload_jgb(b);
        emit_reload_mem_base(b);
        if !pe_insns.is_null() && G_N_PROMO_REAL.load(Relaxed) != 0 && rs >= 0 {
            let hsp = pin_hreg(rs);
            for p in &(&*G_PROMO_REAL.get())[..G_N_PROMO_REAL.load(Relaxed) as usize] {
                if cur <= p.pi || cur >= p.qi {
                    continue;
                }
                let delta = rsp_delta(p.pi);
                a64_ldr(b, 8, i32::from(p.hreg), hsp, (-delta) as u32);
            }
        }
        if lazy_end >= 0 && lazy_hs >= 0 {
            let x = &*insn;
            let op = u32::from(x.op);
            let wide = x.opsize == 8 && x.mode32 == 0;
            if op == OP_PUSH && wide {
                lazy_pend -= 8;
            } else if op == OP_POP && wide {
                lazy_pend += 8;
            }
            G_RSP_PEND.store(lazy_pend, Relaxed);
            if lazy_pend != 0 {
                emit_add_simm(b, lazy_hs, lazy_hs, -lazy_pend);
            }
        }
    }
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
pub(super) const JS_FTAB: usize = 1 << 20;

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
pub(super) const JSR_DECODE0: u32 = 1;

/// C `JSR_OVERFLOW` (src/jit.c).
pub(super) const JSR_OVERFLOW: u32 = 2;

/// C `JSR_ALLOC` (src/jit.c).
pub(super) const JSR_ALLOC: u32 = 3;

/// Port of C `js_note_fail` (src/jit.c:21824): counts a failed translation of `rip`.
pub(super) fn js_note_fail(rip: u64, reason: u32, nins: i32) {
    let mut x = rip;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 29;
    let h = x as usize & (JS_FTAB - 1);
    // SAFETY: the diagnostics' table.
    let tab = unsafe { js_ftab() };
    for i in 0..8 {
        let k = (h + i) & (JS_FTAB - 1);
        if tab[k].n != 0 && tab[k].rip == rip {
            tab[k].n += 1;
            return;
        }
        if tab[k].n == 0 {
            tab[k].rip = rip;
            tab[k].n = 1;
            tab[k].reason = reason;
            tab[k].nins = nins;
            let code = crate::mem::g2h(rip).cast::<[u8; 8]>();
            // SAFETY: a fault reading the guest's bytes comes back here; the closure holds nothing to unwind.
            if let Some(bytes) = unsafe { decode_guarded(|| code.read_unaligned()) } {
                tab[k].bytes = bytes;
            }
            JS_FTAB_USED.fetch_add(1, Relaxed);
            return;
        }
    }
    JS_FTAB_FULL.fetch_add(1, Relaxed);
}

/// Port of C `js_cmp` (src/jit.c:21850): orders failures by count, most first.
///
/// # Safety
///
/// `a` and `b` are `JsFail`s.
pub(super) unsafe fn js_cmp(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (x, y) = unsafe { ((*a.cast::<JsFail>()).n, (*b.cast::<JsFail>()).n) };
    match x.cmp(&y) {
        core::cmp::Ordering::Less => 1,
        core::cmp::Ordering::Greater => -1,
        core::cmp::Ordering::Equal => 0,
    }
}

/// Port of C `js_report` (src/jit.c:21857): the OCERZ_JITSTAT report.
///
/// # Safety
///
/// `jit` valid, `tag` a NUL-terminated string.
pub(super) unsafe fn js_report(jit: *mut Jit, tag: *const c_char, with_ftab: i32) {
    let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
    let sec = now.wrapping_sub(JS_T0.load(Relaxed)) as f64 / 1e9;
    let st = JS_STEPS.load(Relaxed);
    let hi = JS_HITS.load(Relaxed);
    let mi = JS_MISSES.load(Relaxed);
    let pid = std::process::id();
    // SAFETY: per the contract.
    unsafe {
        let used = (*jit).code_cur as usize - (*jit).code_base as usize;
        let tag = core::ffi::CStr::from_ptr(tag).to_string_lossy();
        let code_bytes = (*jit).code_bytes;
        let left = ((*jit).code_end as usize - (*jit).code_cur as usize) / 4;
        diag!(
            "ocerz: JITSTAT[{pid}] {tag} t={sec:.1}s steps={st} hits={hi} ({:.4}%) misses={mi} ({:.0} lock/s)\n\
             ocerz: JITSTAT[{pid}]   translate: calls={} ok={} fail={} (decode0={} overflow={} alloc={})\n\
             ocerz: JITSTAT[{pid}]   decoded_insns_on_miss={}  code_used={used}/{code_bytes} bytes ({:.1}%) \
             EXHAUSTED={}  failtab_used={} full={}\n",
            if st != 0 { 100.0 * hi as f64 / st as f64 } else { 0.0 },
            if sec > 0.0 { mi as f64 / sec } else { 0.0 },
            JS_XLAT.load(Relaxed),
            JS_XLAT_OK.load(Relaxed),
            JS_XLAT_FAIL.load(Relaxed),
            JS_FAIL_DECODE0.load(Relaxed),
            JS_FAIL_OVERFLOW.load(Relaxed),
            JS_FAIL_ALLOC.load(Relaxed),
            JS_DECODED_INSNS.load(Relaxed),
            100.0 * used as f64 / code_bytes as f64,
            i32::from(left < 4096),
            JS_FTAB_USED.load(Relaxed),
            JS_FTAB_FULL.load(Relaxed)
        );

        if with_ftab == 0 {
            return;
        }

        let mut snap: Vec<JsFail> = js_ftab().iter().filter(|f| f.n != 0).copied().collect();
        snap.sort_by_key(|f| core::cmp::Reverse(f.n));
        for (i, f) in snap.iter().take(25).enumerate() {
            let y = f.bytes;
            diag!(
                "ocerz: JITSTAT[{pid}]   FAILRIP #{i:2} {:>18} retries={:<10} reason={} nins={} bytes={:02x} {:02x} \
                 {:02x} {:02x} {:02x} {:02x} {:02x} {:02x}\n",
                Hx(f.rip),
                f.n,
                match f.reason {
                    JSR_DECODE0 => "decode-fail",
                    JSR_OVERFLOW => "code-overflow",
                    _ => "alloc-fail",
                },
                f.nins,
                y[0],
                y[1],
                y[2],
                y[3],
                y[4],
                y[5],
                y[6],
                y[7]
            );
        }
    }
}

/// C `CHAIN_BATCH_MAX` (src/jit.c:21893).
pub(super) const CHAIN_BATCH_MAX: usize = 64;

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

/// Port of C `jit_wx` (src/jit.c:21904): write access to the arena for this thread, unless a run of loads holds it
/// open (`G_WX_HOLD`, `tc_load_ahead`): each switch costs about as much as a record's parse, and a load made three.
pub(super) fn jit_wx(protect: i32) {
    if G_WX_HOLD.load(Relaxed) == 0 {
        crate::a64emit::jit_write_protect(protect != 0);
    }
}

/// Port of C `chain_batch_begin` (src/jit.c:21910).
pub(super) fn chain_batch_begin() {
    G_CHAIN_NPATCHED.store(0, Relaxed);
    G_CHAIN_BATCHING.store(1, Relaxed);
    jit_wx(0);
}

/// Port of C `chain_sites_sync` (src/jit.c:21927).
///
/// The words a chain install patched, made visible to instruction fetch with one barrier pair for all of them, as
/// `stop_sites_sync` does, where a `sys_icache_invalidate` per word paid the barriers once for each: on Apple silicon a
/// call over one word costs about what it costs over a whole block.  The install still finishes, under `jit_lock`,
/// before translate returns, except for the older blocks a loaded record's arrival patches, whose words wait for the
/// next sequence (see "kept translations", Loading).  OCERZ_NO_CHAIN_SYNC_BATCH=1 calls `sys_icache_invalidate` for
/// each word.
///
/// # Safety
///
/// `sites` holds `n` addresses in the code arena.
pub(super) unsafe fn chain_sites_sync(sites: *const *mut u32, n: i32) {
    // SAFETY: per the contract.
    unsafe {
        let sites = core::slice::from_raw_parts(sites, n.max(0) as usize);
        sync_lines(|| sites.iter().map(|&s| s as usize));
    }
}

/// Port of C `chain_sites_flush` (src/jit.c:21937).
///
/// # Safety
///
/// As [`chain_sites_sync`].
pub(super) unsafe fn chain_sites_flush(sites: *const *mut u32, n: i32) {
    // SAFETY: per the contract.
    unsafe {
        if env_set!(c"OCERZ_NO_CHAIN_SYNC_BATCH") {
            for i in 0..n {
                crate::a64emit::icache_invalidate(*sites.add(i as usize), 4);
            }
        } else if n != 0 {
            chain_sites_sync(sites, n);
        }
    }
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
/// The same batching for the stop, unstop and retire paths, which patch a run of words outside a chain install.  The
/// signal handler cannot use `G_CHAIN_PATCHED`, which belongs to whoever holds `jit_lock`, so each caller keeps its
/// own on the stack and flushes it before it returns.
///
/// # Safety
///
/// `sb` valid, its sites in the code arena.
pub(super) unsafe fn site_batch_flush(sb: *mut SiteBatch) {
    // SAFETY: per the contract.
    unsafe {
        chain_sites_flush((*sb).site.as_ptr(), (*sb).n);
        (*sb).n = 0;
    }
}

/// Port of C `site_batch_store` (src/jit.c:21961).
///
/// # Safety
///
/// As [`site_batch_flush`], `site` writable.
pub(super) unsafe fn site_batch_store(sb: *mut SiteBatch, site: *mut u32, w: u32) {
    // SAFETY: per the contract; the word is patched under running code.
    unsafe {
        AtomicU32::from_ptr(site).store(w, core::sync::atomic::Ordering::Release);
        if (*sb).n == CHAIN_BATCH_MAX as i32 {
            site_batch_flush(sb);
        }
        (*sb).site[(*sb).n as usize] = site;
        (*sb).n += 1;
    }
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
    jit_wx(1);
    // SAFETY: the batch's tables are only touched under the JIT lock.
    unsafe {
        let patched = &mut *G_CHAIN_PATCHED.get();
        let defer = &*G_CHAIN_DEFER.get();
        let mut n = G_CHAIN_NPATCHED.load(Relaxed) as usize;
        let mut nd = G_CHAIN_NDEFER.load(Relaxed) as usize;
        while nd != 0 && n < CHAIN_BATCH_MAX {
            nd -= 1;
            patched[n] = defer[nd];
            n += 1;
        }
        G_CHAIN_NDEFER.store(nd as i32, Relaxed);
        chain_sites_flush(patched.as_ptr(), n as i32);
    }
    G_CHAIN_NPATCHED.store(0, Relaxed);
    G_CHAIN_BATCHING.store(0, Relaxed);
}

/// Port of C `chain_defer_flush` (src/jit.c:21983).
pub(super) fn chain_defer_flush() {
    // SAFETY: the deferred sites are words in the code arena, touched under the JIT lock.
    unsafe { chain_sites_flush((*G_CHAIN_DEFER.get()).as_ptr(), G_CHAIN_NDEFER.load(Relaxed)) };
    G_CHAIN_NDEFER.store(0, Relaxed);
}

/// Port of C `chain_sync_with_defer` (src/jit.c:21989): the new code and the deferred sites made visible with one
/// barrier pair.
///
/// # Safety
///
/// `code` is `bytes` bytes of the code arena; under the JIT lock.
pub(super) unsafe fn chain_sync_with_defer(code: *const u32, bytes: usize) {
    let lo = code as usize & !63;
    let hi = code as usize + bytes;
    let nd = G_CHAIN_NDEFER.load(Relaxed) as usize;
    // SAFETY: per the contract.
    unsafe {
        let defer = &(&*G_CHAIN_DEFER.get())[..nd];
        sync_lines(|| (lo..hi).step_by(64).chain(defer.iter().map(|&s| s as usize)));
    }
    G_CHAIN_NDEFER.store(0, Relaxed);
}

/// Port of C `chain_cond_short` (src/jit.c:22005): a block's conditional branch retargeted straight to `dst` when it
/// reaches.
///
/// # Safety
///
/// `cond_site` null or a branch word in the arena, `dst` null or a code address; under the JIT lock.
pub(super) unsafe fn chain_cond_short(cond_site: *mut u32, dst: *mut c_void) {
    if cond_site.is_null() || dst.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        chaincheck(c"chain_cond_short".as_ptr(), dst);
        let jit = G_XLAT_JIT.load(Relaxed);
        if !jit.is_null() && (*jit).stop_requested != 0 {
            return;
        }
        if G_FLUSH_REQ.load(core::sync::atomic::Ordering::SeqCst) != 0 {
            return;
        }
        let w = *cond_site;
        let off = dst.cast::<u32>().offset_from(cond_site);
        let nw = if w & 0xff00_0010 == 0x5400_0000 || w & 0x7e00_0000 == 0x3400_0000 {
            if !(-(1 << 18)..(1 << 18)).contains(&off) {
                return;
            }
            (w & !(0x7ffff << 5)) | ((off as u32 & 0x7ffff) << 5)
        } else if w & 0x7e00_0000 == 0x3600_0000 {
            if !(-(1 << 13)..(1 << 13)).contains(&off) {
                return;
            }
            (w & !(0x3fff << 5)) | ((off as u32 & 0x3fff) << 5)
        } else {
            return;
        };
        if G_CHAIN_BATCHING.load(Relaxed) != 0 {
            *cond_site = nw;
            G_CHAIN_COND.store(1, Relaxed);
            let n = G_CHAIN_NPATCHED.load(Relaxed);
            if (n as usize) < CHAIN_BATCH_MAX {
                (&mut *G_CHAIN_PATCHED.get())[n as usize] = cond_site;
                G_CHAIN_NPATCHED.store(n + 1, Relaxed);
            } else {
                crate::a64emit::icache_invalidate(cond_site, 4);
            }
        } else {
            jit_wx(0);
            *cond_site = nw;
            jit_wx(1);
            crate::a64emit::icache_invalidate(cond_site, 4);
        }
    }
}

/// Port of C `chaincheck` (src/jit.c:22033): under OCERZ_CHAINCHECK, reports a chain target outside the arena.
///
/// # Safety
///
/// `what` a NUL-terminated string.
pub(super) unsafe fn chaincheck(what: *const c_char, dst: *const c_void) {
    let en = cached!(bool, getenv(c"OCERZ_CHAINCHECK").is_some());
    let jit = G_XLAT_JIT.load(Relaxed);
    if !en || dst.is_null() || jit.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let (base, cur) = ((*jit).code_base, (*jit).code_cur);
        if dst.cast::<u32>() < base.cast_const() || dst.cast::<u32>() >= cur.cast_const() {
            diag!(
                "ocerz: CHAINCHECK[{}] {} target {:p} OUTSIDE arena [{:p},{:p})\n",
                std::process::id(),
                core::ffi::CStr::from_ptr(what).to_string_lossy(),
                dst,
                base,
                cur
            );
        }
    }
}

/// C `VENEER_WINDOW_BYTES` (src/jit.c:22042).
pub(super) const VENEER_WINDOW_BYTES: usize = 64 << 20;

/// C `VENEER_POOL_BYTES` (src/jit.c:22043).
pub(super) const VENEER_POOL_BYTES: usize = 256 << 10;

/// C `VENEER_BYTES` (src/jit.c:22044).
pub(super) const VENEER_BYTES: usize = 16;

// TODO(port): C macro VENEER_REACH = ( ( ptrdiff_t ) ( 120u << 20 ) ) (src/jit.c:22045)

/// C `ALIGN_ARM_BYTES` (src/jit.c:22046).
pub(super) const ALIGN_ARM_BYTES: u64 = 512u64;

/// Port of C `veneer_pool_check` (src/jit.c:22048): reserves the next veneer pool when the arena has grown past its
/// window.
///
/// # Safety
///
/// `jit` valid; under the JIT lock.
pub(super) unsafe fn veneer_pool_check(jit: *mut Jit) {
    // SAFETY: per the contract.
    unsafe {
        if (*jit).veneer_next_mark.is_null() {
            (*jit).veneer_next_mark = (*jit).code_base.cast();
        }
        while (*jit).veneer_n < 16 && (*jit).code_cur.cast::<u8>() >= (*jit).veneer_next_mark {
            if ((*jit).code_end as usize - (*jit).code_cur as usize) < VENEER_POOL_BYTES + 65536 {
                return;
            }
            let n = (*jit).veneer_n as usize;
            (*jit).veneer_pool[n] = (*jit).code_cur;
            (*jit).veneer_used[n] = 0;
            (*jit).veneer_n += 1;
            (*jit).code_cur = (*jit).code_cur.cast::<u8>().add(VENEER_POOL_BYTES).cast();
            (*jit).veneer_next_mark = (*jit).veneer_next_mark.wrapping_add(VENEER_WINDOW_BYTES);
        }
    }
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

/// What a fused compare or test leaves to be recorded as the deferred flags.
#[derive(Clone, Copy)]
pub(super) struct FusedRec {
    cmp: bool,
    ccop: u32,
    src: i32,
    dst: i32,
    /// The compare's immediate, not yet in JT1.
    imm: Option<u64>,
    /// The bit a single-bit test branches on, -1 for none.
    test_bit: i32,
    test_rn: i32,
    test_mask: u64,
}

impl FusedRec {
    /// Records the flags as the deferred ones.
    ///
    /// # Safety
    ///
    /// `b` a valid emission buffer; under the JIT lock.
    unsafe fn emit(&self, b: *mut A64Buf) {
        // SAFETY: per the contract.
        unsafe {
            if self.cmp {
                if let Some(imm) = self.imm {
                    a64_mov_imm64(b, JT1, imm);
                }
                emit_defer_flags(b, self.ccop, self.src, self.dst);
            } else {
                if self.test_bit >= 0 {
                    a64_mov_imm64(b, JT2, self.test_mask);
                    a64_and_reg(b, 1, JT2, self.test_rn, JT2, 0);
                }
                emit_defer_flags(b, self.ccop, JT2, JT2);
            }
        }
    }

    /// As [`FusedRec::emit`] where the branch already tells whether the tested bit is set.
    ///
    /// # Safety
    ///
    /// As [`FusedRec::emit`].
    unsafe fn emit_known(&self, b: *mut A64Buf, set: bool) {
        // SAFETY: per the contract.
        unsafe {
            if self.cmp {
                if let Some(imm) = self.imm {
                    a64_mov_imm64(b, JT1, imm);
                }
                emit_defer_flags(b, self.ccop, self.src, self.dst);
            } else {
                if self.test_bit >= 0 {
                    a64_mov_imm64(b, JT2, if set { self.test_mask } else { 0 });
                }
                emit_defer_flags(b, self.ccop, JT2, JT2);
            }
        }
    }
}

/// Records edge `k` of the block's jcc: a static chain tail at `patch_b` to `target`.
///
/// # Safety
///
/// Under the JIT lock.
pub(super) unsafe fn set_jcc_edge(k: usize, target: u64, patch_b: *mut u32, edge_class: i32) {
    let body = edge_class >= 0;
    // SAFETY: per the contract.
    let e = unsafe { &mut (&mut *G_JCC_EDGE.get())[k] };
    e.target_rip = target;
    e.patch_b = patch_b;
    e.cond_site = core::ptr::null_mut();
    e.kind = if body { EDGE_BODY } else { EDGE_XBLOCK };
    e.pin_class = if body { edge_class as u8 } else { 0 };
}

/// Sets the conditional site that edge `k` may be retargeted through.
///
/// # Safety
///
/// Under the JIT lock.
unsafe fn set_jcc_cond_site(k: usize, site: *mut u32) {
    // SAFETY: per the contract.
    unsafe { (&mut *G_JCC_EDGE.get())[k].cond_site = site };
}

/// Branches back to the block's loop entry on `cond` (None: always), flushing what a stop leaves through.
///
/// # Safety
///
/// `b` a valid emission buffer inside the block being translated; under the JIT lock.
unsafe fn emit_loop_back(b: *mut A64Buf, cond: Option<i32>) {
    // SAFETY: per the contract.
    unsafe {
        l0_fixed_backedge(b);
        let patch = a64_label(b);
        G_STOP_PATCH.store(patch, Relaxed);
        let off = G_LOOP_ENTRY.load(Relaxed).offset_from(patch) as i32;
        match cond {
            Some(cond) => a64_bcond(b, cond, off),
            None => a64_b(b, off),
        }
        stop_flush_note();
        l0_fixed_fallthrough(b);
        fpb_emit_exit_check(b);
    }
}

/// Where a stopped loop lands: the flushes it noted.
///
/// # Safety
///
/// As [`emit_loop_back`].
unsafe fn emit_stop_target(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        G_STOP_TARGET.store(a64_label(b), Relaxed);
        stop_flush_emit(b);
    }
}

/// `value` into the guest's RIP.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_set_rip(b: *mut A64Buf, value: u64) {
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, JT0, value);
        a64_str(b, 8, JT0, 20, RIP_OFF);
    }
}

/// The arm64 register holding the low `size` (1 or 2) bytes of `greg`, zero-extended into `into`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_narrow_rd(b: *mut A64Buf, size: i32, greg: u32, into: i32) {
    // SAFETY: per the contract.
    unsafe {
        let slot = pin_slot(greg);
        let from = if slot >= 0 {
            pin_hreg(slot)
        } else {
            emit_gpr_rd(b, 1, into, greg);
            into
        };
        if size == 1 {
            a64_uxtb(b, into, from);
        } else {
            a64_uxth(b, into, from);
        }
    }
}

/// The block's next side exit, on the branch about to be emitted.
///
/// # Safety
///
/// Under the JIT lock, `G_N_SIDE` below `SIDE_MAX`.
pub(super) unsafe fn side_exit_add(site: *mut u32, jcc: &X86Insn, taken: u64, probe: bool, rec: Option<FusedRec>) {
    let k = G_N_SIDE.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        let s = &mut (&mut *G_SIDE.get())[k as usize];
        s.site = site;
        s.taken = taken;
        s.idx = -1;
        s.stub = core::ptr::null_mut();
        s.patch_b = core::ptr::null_mut();
        s.rec = i32::from(rec.is_some());
        s.fpb = -1;
        s.fpb_chk = 0;
        s.l0_dirty = G_L0_DIRTY.load(Relaxed);
        s.yc_dirty = G_YC_DIRTY.load(Relaxed);
        s.l0 = *G_L0.get();
        s.l0_dbl = *G_L0_DBL.get();
        s.jcc_rip = jcc.rip;
        s.ft_rip = jcc.rip + u64::from(jcc.len);
        s.ft_site = core::ptr::null_mut();
        s.probe = i32::from(probe);
        if let Some(rec) = rec {
            s.rec_ccop = rec.ccop;
            s.rec_src = rec.src;
            s.rec_dst = rec.dst;
            s.rec_imm_pending = i32::from(rec.imm.is_some());
            s.rec_imm = rec.imm.unwrap_or(0);
        }
    }
    G_N_SIDE.store(k + 1, Relaxed);
}

/// Both arms of a fused inc/dec and jcc, each a chain tail: the branch, the fallthrough, then the taken side.
///
/// # Safety
///
/// As [`emit_cmp_test_jcc`].
unsafe fn emit_incdec_both_arms(
    b: *mut A64Buf,
    incdec: *const X86Insn,
    jcc: &X86Insn,
    fall: u64,
    cf_reg: i32,
    epilogue_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    let taken = jcc.ops[0].imm;
    let taken_cond = if u32::from(jcc.cc) == crate::decode::CC_E {
        A64_EQ
    } else {
        A64_NE
    } as i32;
    let edge_class = body_edge_pin_class();
    let body_edge = i32::from(edge_class >= 0);
    let self_rip = G_SELF_RIP.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        let to_taken = a64_label(b);
        a64_bcond(b, taken_cond, 0);
        let pb_fall = emit_incdec_jcc_arm(
            b,
            incdec,
            fall,
            i32::from(fall <= self_rip),
            body_edge,
            cf_reg,
            epilogue_sites,
            n_epi,
            core::ptr::null_mut(),
        );
        let taken_label = a64_label(b);
        a64_patch_bcond(to_taken, taken_label);
        let mut taken_rec = 0;
        let pb_taken = emit_incdec_jcc_arm(
            b,
            incdec,
            taken,
            i32::from(taken <= self_rip),
            body_edge,
            cf_reg,
            epilogue_sites,
            n_epi,
            &raw mut taken_rec,
        );
        set_jcc_edge(0, fall, pb_fall, edge_class);
        set_jcc_edge(1, taken, pb_taken, edge_class);
        set_jcc_cond_site(1, cond_short_site(to_taken, taken_rec, body_edge));
        G_N_JCC_EDGES.store(2, Relaxed);
    }
}

/// An inc or dec of a guest register, setting the host flags.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` a register inc or dec; under the JIT lock.
unsafe fn emit_incdec_s(b: *mut A64Buf, insn: &X86Insn) {
    let d = &insn.ops[0];
    let sf = i32::from(d.size == 8);
    let dr = u32::from(d.reg);
    let ds = val_slot(dr);
    let rd = if ds >= 0 { pin_hreg(ds) } else { JT2 };
    let inc = u32::from(insn.op) == crate::decode::OP_INC;
    // SAFETY: per the contract.
    unsafe {
        let from = if ds >= 0 {
            rd
        } else {
            emit_gpr_rd(b, sf, JT0, dr);
            JT0
        };
        if inc {
            a64_adds_imm(b, sf, rd, from, 1);
        } else {
            a64_subs_imm(b, sf, rd, from, 1);
        }
        if ds < 0 {
            emit_gpr_wr(b, rd, dr);
        }
    }
}

/// The guest address after a jcc.
fn jcc_fall(j: &X86Insn) -> u64 {
    let fall = j.rip + u64::from(j.len);
    if j.mode32 != 0 { u64::from(fall as u32) } else { fall }
}

/// Decodes up to `cap` instructions from `rip`, stopping after a terminator or before one that does not decode;
/// 0 when the guest code cannot be read.
///
/// # Safety
///
/// `out` holds `cap` instructions.
unsafe fn decode_block_prefix(rip: u64, out: *mut X86Insn, cap: i32) -> i32 {
    let mode32 = G_XLAT_MODE32.load(Relaxed);
    // SAFETY: a fault while decoding comes back here; the closure holds nothing to unwind.
    unsafe {
        decode_guarded(|| {
            let mut n = 0;
            let mut pc = rip;
            while n < cap {
                let insn = out.add(n as usize);
                if jit_decode(pc, insn, mode32) != crate::types::OK {
                    break;
                }
                pc += u64::from((*insn).len);
                n += 1;
                if is_terminator(u32::from((*insn).op)) != 0 {
                    break;
                }
            }
            n
        })
        .unwrap_or(0)
    }
}

/// Whether `insn` is a jmp to `to`.
fn is_jmp_to(insn: &X86Insn, to: u64) -> bool {
    u32::from(insn.op) == crate::decode::OP_JMP
        && u32::from(insn.ops[0].kind) == crate::decode::OPK_IMM
        && insn.ops[0].imm == to
}

/// Records call edge `k` of the block.
///
/// # Safety
///
/// Under the JIT lock.
unsafe fn set_call_edge(k: usize, target: u64, patch_b: *mut u32) {
    // SAFETY: per the contract.
    let e = unsafe { &mut (&mut *G_CALL_EDGE.get())[k] };
    e.target_rip = target;
    e.patch_b = patch_b;
    e.kind = EDGE_BODY;
    e.pin_class = 2;
}

/// The `bl` instruction from `at` to `to`.
pub(super) fn bl_insn(at: *const u32, to: *const u32) -> u32 {
    0x9400_0000 | (((to as isize - at as isize) / 4) as u32 & 0x03ff_ffff)
}

/// `bl callee`, not yet taken out of the block: returns (the branch's site, the continuation edge's site).
///
/// # Safety
///
/// As [`emit_call_ret32`].
unsafe fn emit_bl_and_cont(b: *mut A64Buf, adr_site: *mut u32) -> (*mut u32, *mut u32) {
    // SAFETY: per the contract.
    unsafe {
        let pb_callee = a64_label(b);
        a64_emit32(b, 0x9400_0000);
        let cont = a64_label(b);
        patch_local_adr(adr_site, cont, JT0);
        (pb_callee, cont)
    }
}

/// The callee's side of a `bl` while it is not chained: to the dispatcher with its address in RIP.
///
/// # Safety
///
/// As [`emit_call_ret32`].
unsafe fn emit_callee_fallback(
    b: *mut A64Buf,
    pb_callee: *mut u32,
    target: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        let callee_fb = a64_label(b);
        *pb_callee = bl_insn(pb_callee, callee_fb);
        emit_set_rip(b, target);
        emit_step_epilogue_branch(b, epi_sites, n_epi);
    }
}

/// The two edges of a call: the callee through the `bl`, and the return address.
///
/// # Safety
///
/// Under the JIT lock.
unsafe fn set_call_jcc_edges(target: u64, pb_callee: *mut u32, retaddr: u64, pb_ret: *mut u32) {
    // SAFETY: per the contract.
    let edges = unsafe { &mut *G_JCC_EDGE.get() };
    for (e, (rip, patch_b)) in edges.iter_mut().zip([(target, pb_callee), (retaddr, pb_ret)]) {
        e.target_rip = rip;
        e.patch_b = patch_b;
        e.cond_site = core::ptr::null_mut();
        e.kind = EDGE_BODY;
        e.pin_class = 3;
    }
    G_N_JCC_EDGES.store(2, Relaxed);
}

/// Exits to the indirect tail with the target in JT1.
///
/// # Safety
///
/// As [`emit_call_ret32`].
unsafe fn emit_ret_tail(b: *mut A64Buf, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    G_IND_TREG.store(JT1, Relaxed);
    // SAFETY: per the contract.
    unsafe { emit_indirect_tail(b, epi_sites, n_epi) };
}

/// After a `ldp` that popped the host shadow and did not match: the sentinel pair sits on the frame's saved
/// registers, so it is put back.  `jtf` is 0 when the popped guest address is the sentinel.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_ras_sentinel_restore(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        if a64_try_eor_imm(b, 1, JTF, JTF, RAS_SENTINEL) == 0 {
            a64_mov_imm64(b, JTU, RAS_SENTINEL);
            a64_eor_reg(b, 1, JTF, JTF, JTU, 0);
        }
        let keep = a64_label(b);
        a64_cbnz(b, 1, JTF, 0);
        a64_sub_imm(b, 1, 31, 31, 16);
        a64_patch_cbz(keep, a64_label(b));
    }
}

/// Spills the pinned xmm registers where translated code does not keep them everywhere.
///
/// # Safety
///
/// As [`emit_call_ret32`].
unsafe fn emit_xmm_spill_unless_global(b: *mut A64Buf) {
    if xmm_global_enabled() == 0 {
        // SAFETY: per the contract.
        unsafe { emit_xmm_pin_spill_all(b) };
    }
}

/// The hot call sites' table, as atomics.
fn cont_hot_slot(i: usize) -> &'static AtomicU64 {
    // SAFETY: the table is only ever accessed atomically.
    unsafe { AtomicU64::from_ptr(G_CONT_HOT.get().cast::<u64>().add(i)) }
}

/// The table slots `key` may be in.
fn cont_hot_probe(key: u64) -> impl Iterator<Item = &'static AtomicU64> {
    let first = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 49) as usize;
    (0..64).map(move |k| cont_hot_slot((first + k) & (CONT_HOT_N - 1)))
}

/// One more in a perfstat counter from translated code.
///
/// # Safety
///
/// `b` a valid emission buffer, `counter` living for as long as the translation.
unsafe fn emit_count(b: *mut A64Buf, counter: *const u64) {
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, JTA, counter as u64);
        a64_ldr(b, 8, JTU, JTA, 0);
        a64_add_imm(b, 1, JTU, JTU, 1);
        a64_str(b, 8, JTU, JTA, 0);
    }
}

/// `JT0 &= ~1`: the shadow entry without its body tag.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_untag(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        if a64_try_and_imm(b, 1, JT0, JT0, !1) == 0 {
            a64_mov_imm64(b, JTU, 1);
            a64_bic_reg(b, 1, JT0, JT0, JTU, 0);
        }
    }
}

/// The `bl`/`ret` form of a 64-bit call in a full-pin block: the shadow pair pushed, the return address's block
/// reached through the host's return predictor.
///
/// # Safety
///
/// As [`emit_call_ret32`], `insn` a direct call.
unsafe fn emit_call_blret(
    b: *mut A64Buf,
    insn: *const X86Insn,
    target: u64,
    retaddr: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        let hs = pin_hreg(pin_slot(crate::cpu::RSP));
        let adr_site;
        if host_ras_enabled() != 0 {
            adr_site = a64_label(b);
            a64_emit32(b, 0x1000_0000 | JT0 as u32);
            a64_stp_pre(b, JT1, JT0, 31, -16);
            emit_stack_push64(b, insn, hs, JT1);
        } else {
            emit_stack_push64(b, insn, hs, JT1);
            a64_ldr(b, 4, JT2, 20, RAS_TOP_OFF);
            adr_site = a64_label(b);
            a64_emit32(b, 0x1000_0000 | JT0 as u32);
            a64_and_imm_or_mov(b, 0, JTF, JT2, crate::cpu::RAS_SIZE - 1);
            a64_add_reg(b, 1, JTA, 20, JTF, 4);
            if RAS_OFF <= 504 {
                a64_stp_off(b, JT1, JT0, JTA, RAS_OFF as i32);
            } else {
                a64_str(b, 8, JT1, JTA, RAS_OFF);
                a64_str(b, 8, JT0, JTA, RAS_OFF + 8);
            }
            a64_add_imm(b, 0, JT2, JT2, 1);
            a64_str(b, 4, JT2, 20, RAS_TOP_OFF);
        }
        let (pb_callee, cont) = emit_bl_and_cont(b, adr_site);
        let mut res = cont_reserve(retaddr);
        let mut trip = core::ptr::null_mut();
        if res == 1 {
            let blk = G_CUR_BLK.load(Relaxed);
            let ctr = &raw mut (*blk).cont_ctr;
            tc_imm64(
                b,
                JT1,
                TCR_BLK,
                core::mem::offset_of!(JitBlock, cont_ctr) as u64,
                ctr as u64,
            );
            a64_ldr(b, 4, JT2, JT1, 0);
            a64_sub_imm(b, 0, JT2, JT2, 1);
            a64_str(b, 4, JT2, JT1, 0);
            trip = a64_label(b);
            a64_cbz(b, 0, JT2, 0);
            res = 0;
        }
        G_TAIL_GAP.store(res, Relaxed);
        let pb_ret = emit_body_chain_tail(b, retaddr, 0, epi_sites, n_epi);
        if !trip.is_null() {
            a64_patch_cbz(trip, a64_label(b));
            G_TAG_BLK.store(G_CUR_BLK.load(Relaxed), Relaxed);
            G_TAG_IDX.store(CONT_TAG, Relaxed);
            emit_side_tag(b, 20);
            G_TAG_BLK.store(core::ptr::null_mut(), Relaxed);
            emit_set_rip(b, retaddr);
            a64_mov_imm64(b, 0, u64::from(crate::interp::STEP_PROFILE));
            *epi_sites.add(*n_epi as usize) = a64_label(b);
            a64_b(b, 0);
            *n_epi += 1;
        }
        if res != 0 && pb_ret == cont && (*b).overflow == 0 {
            G_CONT_H.store(cont, Relaxed);
            G_CONT_R.store(res, Relaxed);
            G_CONT_RIP.store(retaddr, Relaxed);
        }
        let n_cold = G_N_COLD_EXIT.load(Relaxed);
        if G_SPLIT_HOT.load(Relaxed) != 0 && trip.is_null() && n_cold < COLD_EXIT_MAX {
            let exit = &mut (&mut *G_COLD_EXIT.get())[n_cold as usize];
            *exit = core::mem::zeroed();
            exit.site = pb_callee;
            exit.rip = target;
            exit.link = 1;
            G_N_COLD_EXIT.store(n_cold + 1, Relaxed);
        } else {
            emit_callee_fallback(b, pb_callee, target, epi_sites, n_epi);
        }
        G_CHAIN_TARGET.store(0, Relaxed);
        set_call_jcc_edges(target, pb_callee, retaddr, pb_ret);
    }
}

/// The guest-side shadow push after a call whose `bl`/`ret` form was not taken.
///
/// # Safety
///
/// As [`emit_call_ret32`].
unsafe fn emit_call_ras_push(b: *mut A64Buf, retaddr: u64, fast3: bool) {
    // SAFETY: per the contract.
    unsafe {
        let mode32 = G_XLAT_MODE32.load(Relaxed);
        let mut slot: *mut *mut c_void = core::ptr::null_mut();
        let n_lit = G_N_RASLIT.load(Relaxed);
        let lit = fast3 && n_lit < RASLIT_MAX;
        if !lit {
            slot = ras_slot_alloc();
        }
        if !slot.is_null() || lit {
            if !slot.is_null() {
                let rb = cache_lookup(G_XLAT_JIT.load(Relaxed), retaddr, mode32);
                if !rb.is_null() && (*rb).code.is_some() {
                    *slot = ras_entry_for(rb);
                } else {
                    pending_add_ras(jit_key(retaddr, mode32), slot);
                }
            }
            a64_ldr(b, 4, JT2, 20, RAS_TOP_OFF);
            a64_subs_imm(b, 0, A64_ZR as i32, JT2, crate::cpu::RAS_SIZE as u32);
            let full = a64_label(b);
            a64_bcond(b, A64_CS as i32, 0);
            if !fast3 {
                a64_mov_imm64(b, JT1, retaddr);
            }
            if lit {
                let r = &mut (&mut *G_RASLIT.get())[n_lit as usize];
                r.site = a64_label(b);
                r.retaddr = retaddr;
                r.kind = 0;
                r.rt = JT0;
                G_N_RASLIT.store(n_lit + 1, Relaxed);
                a64_emit32(b, 0x5800_0000 | JT0 as u32);
            } else {
                tc_imm64(b, JTA, TCR_RASSLOT, retaddr, slot as u64);
                a64_ldr(b, 8, JT0, JTA, 0);
            }
            a64_add_reg(b, 1, JTA, 20, JT2, 4);
            a64_str(b, 8, JT1, JTA, RAS_OFF);
            a64_str(b, 8, JT0, JTA, RAS_OFF + 8);
            a64_add_imm(b, 0, JT2, JT2, 1);
            a64_str(b, 4, JT2, 20, RAS_TOP_OFF);
            a64_patch_bcond(full, a64_label(b));
        } else {
            emit_xmm_pin_spill_all(b);
            emit_spill_pinned_callersaved(b);
            a64_mov_reg(b, 1, 0, 19);
            a64_mov_reg(b, 1, 1, 20);
            a64_mov_imm64(b, 2, retaddr);
            let push = ras_push as unsafe extern "C" fn(*mut Vm, *mut Cpu, u64);
            tc_imm64(b, 16, TCR_SYM, TCS_RAS_PUSH, push as usize as u64);
            a64_blr(b, 16);
            emit_fill_pinned_callersaved(b);
            emit_reload_jgb(b);
            emit_xmm_pin_load_all(b);
        }
    }
}

/// The guest-side shadow check of a 64-bit ret: `true` when it ends the block itself.
///
/// # Safety
///
/// As [`emit_call_ret32`], `insn` a ret whose target is in JT1.
unsafe fn emit_ret_ras(
    b: *mut A64Buf,
    insn: *const X86Insn,
    fast3: bool,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> bool {
    // SAFETY: per the contract.
    unsafe {
        let pin3 = G_PIN_CLASS.load(Relaxed) == 3;
        let body_only = fast3 && ras_body_only() != 0;
        let mut ras_empty = core::ptr::null_mut();
        let mut stale = [core::ptr::null_mut::<u32>(); 3];
        let mut nst = 0;
        let hostras = body_only && host_ras_enabled() != 0;
        if !hostras {
            a64_ldr(b, 4, JT2, 20, RAS_TOP_OFF);
        }
        if hostras {
        } else if body_only {
            a64_sub_imm(b, 0, JT2, JT2, 1);
            a64_and_imm_or_mov(b, 0, JTU, JT2, crate::cpu::RAS_SIZE - 1);
            a64_add_reg(b, 1, JTA, 20, JTU, 4);
        } else {
            ras_empty = a64_label(b);
            a64_cbz(b, 0, JT2, 0);
            a64_sub_imm(b, 0, JT2, JT2, 1);
            a64_add_reg(b, 1, JTA, 20, JT2, 4);
        }
        let no_blret = cached!(bool, getenv(c"OCERZ_NO_BLRET").is_some());
        let use_ret = pin3 && body_only && !no_blret;
        let host_reg = if use_ret { 30 } else { JT0 };
        if hostras {
            a64_ldp_post(b, JTF, host_reg, 31, 16);
        } else if RAS_OFF <= 504 {
            a64_ldp_off(b, JTF, host_reg, JTA, RAS_OFF as i32);
        } else {
            a64_ldr(b, 8, JTF, JTA, RAS_OFF);
            a64_ldr(b, 8, host_reg, JTA, RAS_OFF + 8);
        }
        a64_subs_reg(b, 1, A64_ZR as i32, JTF, JT1, 0);
        stale[nst] = a64_label(b);
        a64_bcond(b, A64_NE as i32, 0);
        nst += 1;
        if !hostras || env_set!(c"OCERZ_RET_NULL_TEST") {
            stale[nst] = a64_label(b);
            a64_cbz(b, 1, host_reg, 0);
            nst += 1;
        }

        if !hostras {
            a64_str(b, 4, JT2, 20, RAS_TOP_OFF);
        }

        if pin3 && body_only {
            emit_xmm_spill_unless_global(b);
            if use_ret {
                a64_ret(b);
            } else {
                a64_br(b, JT0);
            }
            split_go_cold(b);
        } else if pin3 {
            let not_body = a64_label(b);
            a64_tbz(b, JT0, 0, 0);
            emit_untag(b);
            emit_xmm_spill_unless_global(b);
            a64_br(b, JT0);
            a64_patch_tbz(not_body, a64_label(b));
            emit_untag(b);
        } else {
            stale[nst] = a64_label(b);
            a64_tbnz(b, JT0, 0, 0);
            nst += 1;
        }
        if !(pin3 && body_only) {
            emit_xmm_pin_spill_all(b);
            emit_spill_pinned(b);
            a64_mov_reg(b, 1, 0, 19);
            a64_mov_reg(b, 1, 1, 20);
            emit_frame_sp_reset(b);
            emit_pin_epilogue_restore(b);
            a64_ldp_post(b, 19, 20, 31, 16);
            a64_ldp_post(b, 29, 30, 31, 16);
            a64_br(b, JT0);
        }

        let perfstat = crate::jit::PERFSTAT.load(Relaxed) > 0;
        let mut null_pop = core::ptr::null_mut();
        if perfstat {
            null_pop = a64_label(b);
            emit_count(b, PS_RAS_NULL.as_ptr());
        }
        let miss_pop = a64_label(b);
        if !hostras {
            a64_str(b, 4, JT2, 20, RAS_TOP_OFF);
        }
        if body_only {
            a64_str(b, 8, JT1, 20, RIP_OFF);
        }
        if perfstat {
            G_TC_BAD.store(1, Relaxed);
            emit_count(b, PS_RAS_STALE.as_ptr());
            emit_count(b, ps_retsite_counter((*insn).rip));
            a64_mov_imm64(b, JTU, if hostras { RAS_SENTINEL } else { 0 });
            a64_subs_reg(b, 1, A64_ZR as i32, JTF, JTU, 0);
            let nz = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
            emit_count(b, PS_RAS_SENTINEL.as_ptr());
            a64_patch_bcond(nz, a64_label(b));
        }
        let mut skip_rip = core::ptr::null_mut();
        if body_only {
            skip_rip = a64_label(b);
            a64_b(b, 0);
        }
        let miss = a64_label(b);
        if !ras_empty.is_null() {
            a64_patch_cbz(ras_empty, miss);
        }
        if body_only {
            a64_str(b, 8, JT1, 20, RIP_OFF);
            a64_patch_b(skip_rip, a64_label(b));
        }
        if perfstat {
            G_TC_BAD.store(1, Relaxed);
            emit_count(b, PS_RAS_MISS.as_ptr());
        }
        for &site in &stale[..nst] {
            let w = *site;
            if w & 0x7f00_0000 == 0x3600_0000 || w & 0x7f00_0000 == 0x3700_0000 {
                a64_patch_tbz(site, miss_pop);
            } else if w & 0xff00_0010 == 0x5400_0000 {
                a64_patch_bcond(site, miss_pop);
            } else {
                a64_patch_cbz(site, if null_pop.is_null() { miss_pop } else { null_pop });
            }
        }
        if hostras {
            emit_ras_sentinel_restore(b);
            emit_xmm_spill_unless_global(b);
            G_IND_CALL_CONT.store(core::ptr::null_mut(), Relaxed);
            emit_ret_tail(b, epi_sites, n_epi);
            return true;
        }
    }
    false
}

/// The block table probe's hash of the key in JT1, into JTT.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_key_hash(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        a64_lsr_imm(b, 1, JTT, JT1, 33);
        a64_eor_reg(b, 1, JTT, JTT, JT1, 0);
        a64_mov_imm64(b, JTU, 0xff51_afd7_ed55_8ccd);
        a64_mul(b, 1, JTT, JTT, JTU);
        a64_lsr_imm(b, 1, JTU, JTT, 29);
        a64_eor_reg(b, 1, JTT, JTT, JTU, 0);
        a64_mov_imm64(b, JTU, JIT_HASH_MASK);
        a64_and_reg(b, 1, JTT, JTT, JTU, 0);
    }
}

/// A branch back to `to`, emitted earlier in the same buffer.
///
/// # Safety
///
/// `b` a valid emission buffer holding `to`.
pub(super) unsafe fn emit_b_to(b: *mut A64Buf, to: *const u32) {
    // SAFETY: per the contract.
    unsafe {
        let here = a64_label(b);
        a64_b(b, to.offset_from(here) as i32);
    }
}

/// An `adr rd` of `to`, emitted earlier or later in the same buffer.
///
/// # Safety
///
/// As [`emit_b_to`].
unsafe fn emit_adr_to(b: *mut A64Buf, to: *const u32, rd: i32) {
    // SAFETY: per the contract.
    unsafe {
        let here = a64_label(b);
        a64_emit32(
            b,
            0x1000_0000 | ((to.offset_from(here) as u32 & 0x7_ffff) << 5) | rd as u32,
        );
    }
}

/// `JitBlock`'s field offsets as scaled load immediates.
const BLK_KEY_OFF: u32 = core::mem::offset_of!(JitBlock, key) as u32;

const BLK_CODE_OFF: u32 = core::mem::offset_of!(JitBlock, code) as u32;

const BLK_HNEXT_OFF: u32 = core::mem::offset_of!(JitBlock, hnext) as u32;

const BLK_PIN_CLASS_OFF: u32 = core::mem::offset_of!(JitBlock, pin_class) as u32;

const BLK_BODY_OFF: u32 = core::mem::offset_of!(JitBlock, body_code) as u32;

/// The words an indirect transfer's miss goes to when the block can share them: emitted here when `shared` is out of
/// reach, else a branch to the copy.
///
/// # Safety
///
/// As [`emit_indirect_tail`], inside its per-site cache path.
unsafe fn emit_ind_slow_shared(b: *mut A64Buf, treg: i32, call: i32, to_blr: *mut u32, shared: *mut u32, near: bool) {
    // SAFETY: per the contract.
    unsafe {
        let jit = G_XLAT_JIT.load(Relaxed);
        if treg != JT1 {
            a64_mov_reg(b, 1, JT1, treg);
        }
        if call != 0 {
            emit_adr_to(b, to_blr, 16);
        }
        if near {
            emit_b_to(b, shared);
            return;
        }
        (&mut *G_IND_SLOW_NEW.get())[call as usize] = a64_label(b);
        emit_psc_col(b, JT0, JT1, call);
        a64_add_reg(b, 1, JT0, 19, JT0, 3);
        a64_ldar(b, 8, JT0, JT0);
        a64_str(b, 8, JT1, 20, RIP_OFF);
        let mut wide_miss = [core::ptr::null_mut::<u32>(); 2];
        let wide = if ind_wide_on() != 0 {
            (*jit).ind_wide[call as usize]
        } else {
            core::ptr::null_mut()
        };
        if !wide.is_null() {
            emit_ind_wide_slot(b, JTA, JT1, call, wide);
            a64_ldp_off(b, JTU, JTF, JTA, 0);
            a64_eor_reg(b, 1, JTT, JT1, JT0, 0);
            a64_subs_reg(b, 1, A64_ZR as i32, JTU, JTT, 0);
            wide_miss[0] = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
            wide_miss[1] = a64_label(b);
            a64_cbz(b, 1, JTF, 0);
            a64_ldr(b, 4, JTU, 20, INT_OFF);
            let stopped = a64_label(b);
            a64_cbnz(b, 0, JTU, 0);
            a64_stp_off(b, JTT, JTF, JT2, 0);
            a64_mov_reg(b, 1, JT0, JTF);
            a64_br(b, if call != 0 { 16 } else { JT0 });
            a64_patch_bcond(wide_miss[0], a64_label(b));
            a64_patch_cbz(wide_miss[1], a64_label(b));
            wide_miss[0] = stopped;
        }
        emit_key_hash(b);
        a64_mov_imm64(b, JTA, (&raw const (*jit).buckets) as u64);
        a64_ldr_regoff(b, 8, JTF, JTA, JTT, 1);
        let mut fail = [core::ptr::null_mut::<u32>(); 5];
        let mut n_fail = 0;
        let mut failed = |site: *mut u32| {
            fail[n_fail] = site;
            n_fail += 1;
        };
        let probe = a64_label(b);
        failed(a64_label(b));
        a64_cbz(b, 1, JTF, 0);
        a64_ldr(b, 8, JTU, JTF, BLK_KEY_OFF);
        a64_sub_reg(b, 1, JTU, JTU, JT1, 0);
        let hit = a64_label(b);
        a64_cbz(b, 1, JTU, 0);
        a64_ldr(b, 8, JTF, JTF, BLK_HNEXT_OFF);
        emit_b_to(b, probe);
        a64_patch_cbz(hit, a64_label(b));
        a64_ldr(b, 1, JTU, JTF, BLK_PIN_CLASS_OFF);
        a64_sub_imm(b, 0, JTU, JTU, 3);
        let other = a64_label(b);
        a64_cbnz(b, 0, JTU, 0);
        a64_ldr(b, 8, JTA, JTF, BLK_BODY_OFF);
        failed(a64_label(b));
        a64_cbz(b, 1, JTA, 0);
        a64_ldr(b, 4, JTU, 20, INT_OFF);
        failed(a64_label(b));
        a64_cbnz(b, 0, JTU, 0);
        a64_eor_reg(b, 1, JT0, JT1, JT0, 0);
        a64_stp_off(b, JT0, JTA, JT2, 0);
        if !wide.is_null() {
            emit_ind_wide_slot(b, JTU, JT1, call, wide);
            a64_stp_off(b, JT0, JTA, JTU, 0);
        }
        a64_mov_reg(b, 1, JT0, JTA);
        a64_br(b, if call != 0 { 16 } else { JT0 });
        a64_patch_cbz(other, a64_label(b));
        a64_ldr(b, 8, JT0, JTF, BLK_CODE_OFF);
        failed(a64_label(b));
        a64_cbz(b, 1, JT0, 0);
        emit_indirect_leave_br(b, JT0);
        for &site in &fail[..n_fail] {
            a64_patch_cbz(site, a64_label(b));
        }
        if !wide_miss[0].is_null() {
            a64_patch_cbz(wide_miss[0], a64_label(b));
        }
        a64_mov_imm64(b, 0, u64::from(crate::interp::STEP_OK));
        emit_xmm_pin_spill_all(b);
        emit_spill_pinned(b);
        emit_frame_sp_reset(b);
        emit_pin_epilogue_restore(b);
        a64_ldp_post(b, 19, 20, 31, 16);
        a64_ldp_post(b, 29, 30, 31, 16);
        a64_ret(b);
    }
}

/// The per-site cache of an indirect transfer: its words, its hit, and its miss up to the probe behind it.  `None`
/// when the miss left through the shared words; else where an indirect call's blr is (null when there is none).
///
/// # Safety
///
/// As [`emit_indirect_tail`].
unsafe fn emit_psc_path(
    b: *mut A64Buf,
    psc: *mut JitPscEnt,
    treg: i32,
    m32: bool,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) -> Option<*mut u32> {
    // SAFETY: per the contract.
    unsafe {
        let call_cont = G_IND_CALL_CONT.load(Relaxed);
        let call = i32::from(!call_cont.is_null());
        let mut to_blr = core::ptr::null_mut();
        let n_lit = G_N_RASLIT.load(Relaxed);
        let lit = &mut (&mut *G_RASLIT.get())[n_lit as usize];
        lit.site = a64_label(b);
        lit.retaddr = psc as u64;
        lit.kind = 1;
        lit.tcr = TCR_PSC;
        lit.rt = JT2;
        G_N_RASLIT.store(n_lit + 1, Relaxed);
        a64_emit32(b, 0x5800_0000 | JT2 as u32);
        emit_psc_col(b, JTT, treg, call);
        a64_add_reg(b, 1, JT2, JT2, JTT, 4);
        a64_ldr_regoff(b, 8, JTT, 19, JTT, 1);
        a64_ldp_off(b, JTU, JT0, JT2, 0);
        a64_eor_reg(b, 1, JTT, JTT, treg, 0);
        a64_subs_reg(b, 1, A64_ZR as i32, JTU, JTT, 0);
        let psc_miss = a64_label(b);
        a64_bcond(b, A64_NE as i32, 0);
        let mut intr = core::ptr::null_mut();
        let stop_site_ok = G_N_STOP_EXTRA.load(Relaxed) < 6;
        if !stop_site_ok {
            a64_ldr(b, 4, JTU, 20, INT_OFF);
            intr = a64_label(b);
            a64_cbnz(b, 0, JTU, 0);
        }
        let br_site = a64_label(b);
        if call != 0 {
            to_blr = a64_label(b);
            a64_blr(b, JT0);
            *call_cont = a64_label(b);
            let ret_rip = G_IND_CALL_RET_RIP.load(Relaxed);
            if ret_rip != 0 && G_SPLIT_HOT.load(Relaxed) != 0 && !env_set!(c"OCERZ_NO_IND_RET_SEAM") {
                let pbret = emit_body_chain_tail(b, ret_rip, 0, epi_sites, n_epi);
                G_IND_CALL_PBRET.store(pbret, Relaxed);
                G_IND_CALL_TOCONT.store(core::ptr::null_mut(), Relaxed);
                split_go_cold(b);
            } else {
                G_IND_CALL_TOCONT.store(a64_label(b), Relaxed);
                a64_b(b, 0);
            }
        } else {
            a64_br(b, JT0);
        }
        let stop_lbl = a64_label(b);
        if !intr.is_null() {
            a64_patch_cbz(intr, stop_lbl);
        }
        if stop_site_ok {
            stop_extra_add(br_site, stop_lbl);
        }
        if m32 {
            a64_try_and_imm(b, 1, JTU, treg, !JIT_KEY_M32);
            a64_str(b, 8, JTU, 20, RIP_OFF);
        } else {
            a64_str(b, 8, treg, 20, RIP_OFF);
        }
        emit_step_epilogue_branch(b, epi_sites, n_epi);
        a64_patch_bcond(psc_miss, a64_label(b));
        let jit = G_XLAT_JIT.load(Relaxed);
        if G_PIN_CLASS.load(Relaxed) == 3
            && !m32
            && G_XLAT_KBIT.load(Relaxed) == 0
            && G_TC_ON.load(Relaxed) == 0
            && xmm_global_enabled() != 0
            && ind_share_on() != 0
            && (call == 0 || !to_blr.is_null())
            && !(G_DBG_IND_SRC.load(Relaxed) != 0 && env_set!(c"OCERZ_WILDLOG"))
        {
            let shared = (*jit).ind_slow[call as usize];
            let reach = if shared.is_null() {
                0
            } else {
                (shared as isize - (*b).p as isize) / 4
            };
            let near = !shared.is_null() && reach > -(1 << 24) && reach < (1 << 24);
            if near || G_PLACE_PRO.load(Relaxed).is_null() {
                emit_ind_slow_shared(b, treg, call, to_blr, shared, near);
                return None;
            }
        }
        emit_psc_col(b, JT0, treg, call);
        a64_add_reg(b, 1, JT0, 19, JT0, 3);
        a64_ldar(b, 8, JT0, JT0);
        Some(to_blr)
    }
}

/// The guest qword or dword at JTA's guest address into JT1, after `emit_mem_ea`: guarded, rebased and loaded in
/// order.
///
/// # Safety
///
/// As [`emit_branch_target`].
unsafe fn emit_target_load(
    b: *mut A64Buf,
    insn: *const X86Insn,
    size: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        let skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
        G_EA_TARGET.store(0, Relaxed);
        emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
        emit_guest_load_ordered(b, size, JT1, JTA, JTU);
        patch_guard_skip(skip, a64_label(b));
    }
}

/// The one edge of an indirect call: its return address, in a full-pin body.
///
/// # Safety
///
/// Under the JIT lock.
unsafe fn set_return_edge(retaddr: u64, pb_ret: *mut u32) {
    // SAFETY: per the contract.
    unsafe { set_jcc_edge(0, retaddr, pb_ret, 3) };
    G_N_JCC_EDGES.store(1, Relaxed);
}

/// Where a leaf that writes keeps the retire count it saw before its call.
const LEAF_EPOCH_OFF: u32 = JIT_SCRATCH_OFF + 8;

/// Whether the Wine layout's in-place leaves can run in this mode (`native`: the bridge's mode).
fn leaf_low_ok(native: bool) -> bool {
    let off = cached!(bool, getenv(c"OCERZ_NO_LEAF_LOW").is_some());
    !off && crate::mem::LOW_BASE.load(Relaxed) != 0
        && (crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32) == native
        && G_LOWSTACK.load(Relaxed) != 0
        && low_guard_fast_ok() != 0
        && leaf_regs_ok() != 0
}

/// The host registers of the guest's rdi, rsi, rdx and rax in the leaf pin layout.
const LEAF_RDI: i32 = 28;

const LEAF_RSI: i32 = 27;

const LEAF_RDX: i32 = 23;

const LEAF_RAX: i32 = 21;

/// `JT0` = how deep the host stack is below where the dispatcher entered, branched over when past the fast calls'
/// limit: returns the branch.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_depth_check(b: *mut A64Buf) -> *mut u32 {
    // SAFETY: per the contract.
    unsafe {
        a64_ldr(b, 8, JT0, 20, JIT_FP_OFF);
        a64_add_imm(b, 1, JTT, 31, 0);
        a64_sub_reg(b, 1, JT0, JT0, JTT, 0);
        a64_subs_imm_sh12(b, 1, A64_ZR as i32, JT0, BRIDGE_FAST_DEPTH_MAX_K);
        let to_deep = a64_label(b);
        a64_bcond(b, A64_HI as i32, 0);
        to_deep
    }
}

/// Stores (or with `load`, reloads) the pinned xmm registers among the first `n` that `mask` names.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_xmm_pinned_io(b: *mut A64Buf, n: u32, mask: u16, load: bool) {
    for r in 0..n {
        if xmm_is_pinned(r) != 0 && mask >> r & 1 != 0 {
            // SAFETY: per the contract.
            unsafe {
                if load {
                    a64_ldr_v(b, 16, xmm_vreg(r), 20, XMM_BASE_OFF + r * 16);
                } else {
                    a64_str_v(b, 16, xmm_vreg(r), 20, XMM_BASE_OFF + r * 16);
                }
            }
        }
    }
}

/// `ldp` the host shadow pair and `ret` to it when its guest address is `guest`; returns the two branches a mismatch
/// takes.
///
/// # Safety
///
/// As [`emit_xmm_pinned_io`].
unsafe fn emit_shadow_ret(b: *mut A64Buf, guest: i32) -> (*mut u32, *mut u32) {
    // SAFETY: per the contract.
    unsafe {
        a64_ldp_post(b, JTF, 30, 31, 16);
        a64_subs_reg(b, 1, A64_ZR as i32, JTF, guest, 0);
        let miss_ne = a64_label(b);
        a64_bcond(b, A64_NE as i32, 0);
        let miss_z = a64_label(b);
        a64_cbz(b, 1, 30, 0);
        emit_xmm_spill_unless_global(b);
        a64_ret(b);
        (miss_ne, miss_z)
    }
}

/// The guest state back after a fast call that leaves to the run loop with the status in JT0.
///
/// # Safety
///
/// As [`emit_xmm_pinned_io`], the epilogue sites the block's.
unsafe fn emit_fastcall_leave(b: *mut A64Buf, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    // SAFETY: per the contract.
    unsafe {
        emit_xmm_pin_load_all(b);
        yc_reload_all(b);
        emit_reload_jgb(b);
        emit_reload_mem_base(b);
        a64_sub_imm(b, 0, 0, JT0, 1);
        *epi_sites.add(*n_epi as usize) = a64_label(b);
        a64_b(b, 0);
        *n_epi += 1;
    }
}

/// The part of a fast call after the callee returned 0: the guest state back, then the ret through the shadow stack.
/// `key32` tags the popped address as a 32-bit block's.
///
/// # Safety
///
/// As [`emit_fastcall_leave`].
unsafe fn emit_fastcall_return(
    b: *mut A64Buf,
    xmm_n: u32,
    xout: u16,
    key32: bool,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        a64_mov_reg(b, 0, JT0, 0);
        emit_fill_pinned(b);
        let to_leave = a64_label(b);
        a64_cbnz(b, 0, JT0, 0);
        emit_xmm_pinned_io(b, xmm_n, xout, true);
        emit_pk_consts_load(b);
        yc_reload_all(b);
        emit_reload_jgb(b);
        emit_reload_mem_base(b);

        a64_ldr(b, 8, JT1, 20, RIP_OFF);
        if key32 {
            a64_try_orr_imm(b, 1, JT1, JT1, JIT_KEY_M32);
        }
        let (miss_ne, miss_z) = emit_shadow_ret(b, JT1);
        let miss = a64_label(b);
        a64_patch_bcond(miss_ne, miss);
        a64_patch_cbz(miss_z, miss);
        emit_step_epilogue_branch(b, epi_sites, n_epi);

        a64_patch_cbz(to_leave, a64_label(b));
        emit_fastcall_leave(b, epi_sites, n_epi);
    }
}

/// A leaf (src/m32_leaf.c) is called straight from here: its cdecl arguments off the guest stack into x0-x7 (x0, the
/// guest base until the call, takes argument 0 last), the result into eax (edx:eax), the return address popped, and
/// the ret through the shadow stack.  The guest's registers are pinned in x21-x28, which the call keeps; x1-x8 hold
/// r8-r15, which i386 code cannot name.
///
/// # Safety
///
/// As [`emit_bridge_fastcall`], `leaf` live for as long as the translation.
unsafe fn emit_m32_leaf(b: *mut A64Buf, leaf: *const crate::m32::M32Leaf, epi_sites: *mut *mut u32, n_epi: *mut i32) {
    use crate::cpu::{RAX, RDX, RSP};
    use crate::m32::{M32_LEAF_ARG0, M32_LEAF_I32, M32_LEAF_I64};
    // SAFETY: per the contract.
    unsafe {
        let l = &*leaf;
        let hs = pin_hreg(pin_slot(RSP));
        let hax = pin_hreg(pin_slot(RAX));
        let hdx = pin_hreg(pin_slot(RDX));
        const ARG: [i32; 8] = [JT0, 1, 2, 3, 4, 5, 6, 7];
        const TARG: [i32; 7] = [1, 2, 3, 4, 5, 6, 7];
        let tramp = l.tramp != 0;
        for k in 0..usize::from(l.nargs) {
            let r = if tramp { TARG[k] } else { ARG[k] };
            a64_add_imm(b, 0, JTA, hs, 4 + 4 * k as u32);
            a64_ldr_regoff_uxtw(b, 4, r, JGB, JTA);
            if !tramp && l.ptrs >> k & 1 != 0 {
                a64_add_reg(b, 1, r, JGB, r, 0);
            }
        }
        if l.fn_.is_null() {
            a64_dmb_ish(b);
        } else {
            if l.simd != 0 {
                emit_xmm_pinned_io(b, 8, 0xff, false);
            }
            if tramp {
                a64_mov_imm64(b, 0, leaf as u64);
            } else if l.nargs != 0 {
                a64_mov_reg(b, 1, 0, JT0);
            }
            G_TC_BAD.store(1, Relaxed);
            let target = if tramp {
                crate::m32_leaf::m32_leaf_tramp as unsafe extern "C" fn(_, u64, u64, u64, u64, u64, u64, u64) -> u64
                    as usize as u64
            } else {
                l.fn_ as u64
            };
            a64_mov_imm64(b, 16, target);
            a64_blr(b, 16);
            G_CALLOUT_SEQ.fetch_add(1, Relaxed);
            a64_mov_reg(b, 1, JT0, 0);
            if l.simd != 0 {
                emit_xmm_pinned_io(b, 8, 0xff, true);
                emit_pk_consts_load(b);
            }
            emit_reload_jgb(b);
            emit_reload_mem_base(b);
            yc_reload_all(b);
            let ret = u32::from(l.ret);
            if ret == M32_LEAF_I32 {
                a64_mov_reg(b, 0, hax, JT0);
            } else if ret == M32_LEAF_I64 {
                a64_mov_reg(b, 0, hax, JT0);
                a64_lsr_imm(b, 1, hdx, JT0, 32);
            } else if ret == M32_LEAF_ARG0 {
                a64_add_imm(b, 0, JTA, hs, 4);
                a64_ldr_regoff_uxtw(b, 4, hax, JGB, JTA);
            }
        }
        a64_ldr_regoff_uxtw(b, 4, JT1, JGB, hs);
        a64_add_imm(b, 0, hs, hs, 4);
        a64_mov_reg(b, 1, JT2, JT1);
        a64_try_orr_imm(b, 1, JT2, JT2, JIT_KEY_M32);
        let (miss_ne, miss_z) = emit_shadow_ret(b, JT2);
        let miss = a64_label(b);
        a64_patch_bcond(miss_ne, miss);
        a64_patch_cbz(miss_z, miss);
        a64_str(b, 8, JT1, 20, RIP_OFF);
        emit_step_epilogue_branch(b, epi_sites, n_epi);
    }
}

/// The indirect call of a full-pin block: the shadow pair and the push, then the indirect tail with a `blr`.
///
/// # Safety
///
/// As [`emit_known_call`], the target in `G_IND_TREG`.
unsafe fn emit_indirect_call_fast(
    b: *mut A64Buf,
    insn: *const X86Insn,
    retaddr: u64,
    epi_sites: *mut *mut u32,
    n_epi: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        let hs = pin_hreg(pin_slot(crate::cpu::RSP));
        emit_const_lit(b, JT2, retaddr);
        let adr_site;
        if host_ras_enabled() != 0 {
            adr_site = a64_label(b);
            a64_emit32(b, 0x1000_0000 | JT0 as u32);
            a64_stp_pre(b, JT2, JT0, 31, -16);
            emit_stack_push64(b, insn, hs, JT2);
        } else {
            emit_stack_push64(b, insn, hs, JT2);
            a64_ldr(b, 4, JTF, 20, RAS_TOP_OFF);
            adr_site = a64_label(b);
            a64_emit32(b, 0x1000_0000 | JT0 as u32);
            a64_and_imm_or_mov(b, 0, JTU, JTF, crate::cpu::RAS_SIZE - 1);
            a64_add_reg(b, 1, JTA, 20, JTU, 4);
            if RAS_OFF <= 504 {
                a64_stp_off(b, JT2, JT0, JTA, RAS_OFF as i32);
            } else {
                a64_str(b, 8, JT2, JTA, RAS_OFF);
                a64_str(b, 8, JT0, JTA, RAS_OFF + 8);
            }
            a64_add_imm(b, 0, JTF, JTF, 1);
            a64_str(b, 4, JTF, 20, RAS_TOP_OFF);
        }
        let mut cont = core::ptr::null_mut::<u32>();
        G_IND_CALL_CONT.store(&raw mut cont, Relaxed);
        G_IND_CALL_TOCONT.store(core::ptr::null_mut(), Relaxed);
        G_IND_CALL_RET_RIP.store(retaddr, Relaxed);
        G_IND_CALL_PBRET.store(core::ptr::null_mut(), Relaxed);
        emit_indirect_tail(b, epi_sites, n_epi);
        G_IND_CALL_RET_RIP.store(0, Relaxed);
        let to_cont = G_IND_CALL_TOCONT.load(Relaxed);
        G_IND_CALL_CONT.store(core::ptr::null_mut(), Relaxed);
        let mut pb_ret = G_IND_CALL_PBRET.load(Relaxed);
        assert!(
            !cont.is_null() && (!to_cont.is_null() || !pb_ret.is_null()),
            "indirect call: no continuation site"
        );
        patch_local_adr(adr_site, cont, JT0);
        if !to_cont.is_null() {
            a64_patch_b(to_cont, a64_label(b));
            pb_ret = emit_body_chain_tail(b, retaddr, 0, epi_sites, n_epi);
        }
        set_return_edge(retaddr, pb_ret);
    }
}

/// The interpreter's shadow push of an indirect call outside the full-pin form.
///
/// # Safety
///
/// As [`emit_known_call`].
unsafe fn emit_indirect_call_ras_push(b: *mut A64Buf, retaddr: u64) {
    // SAFETY: per the contract.
    unsafe {
        let rslot = ras_slot_alloc();
        if rslot.is_null() {
            return;
        }
        let mode32 = G_XLAT_MODE32.load(Relaxed);
        let rb = cache_lookup(G_XLAT_JIT.load(Relaxed), retaddr, mode32);
        if !rb.is_null() && (*rb).code.is_some() {
            *rslot = ras_entry_for(rb);
        } else {
            pending_add_ras(jit_key(retaddr, mode32), rslot);
        }
        a64_ldr(b, 4, JT2, 20, RAS_TOP_OFF);
        a64_subs_imm(b, 0, A64_ZR as i32, JT2, crate::cpu::RAS_SIZE as u32);
        let full = a64_label(b);
        a64_bcond(b, A64_CS as i32, 0);
        a64_mov_imm64(b, JTF, retaddr);
        tc_imm64(b, JTA, TCR_RASSLOT, retaddr, rslot as u64);
        a64_ldr(b, 8, JT0, JTA, 0);
        a64_lsl_imm(b, 1, JTA, JT2, 4);
        a64_add_reg(b, 1, JTA, JTA, 20, 0);
        a64_str(b, 8, JTF, JTA, RAS_OFF);
        a64_str(b, 8, JT0, JTA, RAS_OFF + 8);
        a64_add_imm(b, 0, JT2, JT2, 1);
        a64_str(b, 4, JT2, 20, RAS_TOP_OFF);
        a64_patch_bcond(full, a64_label(b));
    }
}

/// The failed-translation table (OCERZ_JITSTAT).
///
/// # Safety
///
/// As the C static: written without a lock by the diagnostics, which tolerate a torn row.
unsafe fn js_ftab() -> &'static mut [JsFail] {
    // SAFETY: per the contract.
    unsafe { &mut *JS_FTAB_VAR.get() }
}

/// `dc cvau` of the line holding `p`.
///
/// # Safety
///
/// `p` mapped.
unsafe fn dc_cvau(p: usize) {
    // SAFETY: per the contract.
    unsafe { core::arch::asm!("dc cvau, {0}", in(reg) p, options(nostack)) };
}

/// `ic ivau` of the line holding `p`.
///
/// # Safety
///
/// `p` mapped.
unsafe fn ic_ivau(p: usize) {
    // SAFETY: per the contract.
    unsafe { core::arch::asm!("ic ivau, {0}", in(reg) p, options(nostack)) };
}

/// The data cache clean of the words written, then the instruction cache's invalidation.
///
/// # Safety
///
/// Every address `lines` gives is mapped.
pub(super) unsafe fn sync_lines<I: Iterator<Item = usize>>(lines: impl Fn() -> I) {
    // SAFETY: per the contract; barriers have no operands.
    unsafe {
        lines().for_each(|a| dc_cvau(a));
        core::arch::asm!("dsb ish", options(nostack));
        lines().for_each(|a| ic_ivau(a));
        core::arch::asm!("dsb ish", "isb", options(nostack));
    }
}
