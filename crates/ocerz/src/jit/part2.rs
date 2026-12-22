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

use crate::a64emit::*;
use crate::a64emit::{A64_RELOC_HI, A64_RELOC_LO};
use crate::decode::X86Insn;
use crate::decode::X86Operand;

/// Port of C `insn_const_addr` (src/jit.c:5568): the constant guest address of an instruction's memory operand.
///
/// # Safety
///
/// `insn` null or valid, `ga` writable.
pub(super) unsafe fn insn_const_addr(insn: *const X86Insn, ga: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let Some(insn) = insn.as_ref() else { return 0 };
        if u32::from(insn.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        for o in insn.ops.iter().take(usize::from(insn.nops)) {
            if u32::from(o.kind) != crate::decode::OPK_MEM {
                continue;
            }
            if o.riprel != 0
                || (insn.addrsize == 8
                    && u32::from(o.base) == crate::cpu::REG_NONE
                    && u32::from(o.index) == crate::cpu::REG_NONE)
            {
                *ga = o.disp as u64;
                return 1;
            }
            return 0;
        }
    }
    0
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

const _: () = assert!(
    core::mem::offset_of!(crate::cpu::Cpu, xmm) % 16 == 0,
    "xmm must be 16-aligned for scaled q loads"
);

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

/// Port of C `low_guard_fast_ok` (src/jit.c:5596): whether low_base can be or'ed in as a logical immediate
/// (OCERZ_NO_FAST_LOW_GUARD=1 says no).
pub(super) fn low_guard_fast_ok() -> i32 {
    static OK: AtomicI32 = AtomicI32::new(-1);
    let mut ok = OK.load(Relaxed);
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    if ok < 0 && low_base != 0 {
        ok = 0;
        if getenv(c"OCERZ_NO_FAST_LOW_GUARD").is_none() && low_base & ((1u64 << 34) - 1) == 0 {
            let mut w = [0u32; 2];
            let start = w.as_mut_ptr();
            // SAFETY: two words of room in `w`.
            unsafe {
                let mut t = A64Buf {
                    start,
                    p: start,
                    end: start.add(2),
                    overflow: 0,
                    sink: 0,
                };
                ok = a64_try_orr_imm(&raw mut t, 1, 1, 1, low_base);
            }
        }
        OK.store(ok, Relaxed);
    }
    i32::from(ok > 0)
}

/// Port of C `lowstack_delta_ok` (src/jit.c:5628): whether this block may keep the Wine layout's stack delta in x0.
///
/// Every guest address below 12 GB is the host's with low_base or'ed in, and every one between 12 GB and the top
/// strip is the host's own, and a thread's stack sits wholly on one side: so while rsp is below 12 GB every stack
/// slot is rsp + low_base, and otherwise rsp itself.  x0, the guest-base register of the other layouts, holds that
/// delta here, and a push, a pop, a call, a ret or an rsp-relative operand adds it where the fast guard spent a
/// shift, a compare, a branch and an orr.  The delta is computed without the flags, which may be live: (rsp >> 32)
/// - 3 is negative below 12 GB, its sign spread over the word masks low_base.  It is computed when a body is
/// entered from the dispatcher, after every call-out (which clobbers x0) and before a chain, and before the next
/// instruction once an instruction other than push, pop, call or ret has written rsp.
/// OCERZ_NO_LOW_STACK_DELTA=1 keeps the guard on stack slots; OCERZ_LOWSTACK_CHECK=1 checks x0 before every
/// instruction and traps on a stale one.
pub(super) fn lowstack_delta_ok() -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_LOW_STACK_DELTA").is_some());
    i32::from(
        !off && crate::mem::LOW_BASE.load(Relaxed) != 0
            && crate::mem::GUEST_BASE.load(Relaxed) == 0
            && G_PIN_CLASS.load(Relaxed) == 3
            && G_XLAT_MODE32.load(Relaxed) == 0
            && pin_slot(crate::cpu::RSP) >= 0
            && rsp_is_ptr() != 0
            && low_guard_fast_ok() != 0,
    )
}

/// Port of C `emit_delta_of` (src/jit.c:5637): rd = the stack delta of the guest address in src (low_base below
/// 12 GB, 0 otherwise), flag-free.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_delta_of(b: *mut A64Buf, rd: i32, src: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_lsr_imm(b, 1, rd, src, 32);
        a64_sub_imm(b, 1, rd, rd, (crate::mem::LOW_LIMIT >> 32) as u32);
        a64_asr_imm(b, 1, rd, rd, 63);
        a64_try_and_imm(b, 1, rd, rd, crate::mem::LOW_BASE.load(Relaxed));
    }
}

/// Port of C `emit_stack_delta_into` (src/jit.c:5644).
///
/// # Safety
///
/// `b` a valid emission buffer; rsp pinned.
pub(super) unsafe fn emit_stack_delta_into(b: *mut A64Buf, rd: i32) {
    // SAFETY: per the contract.
    unsafe { emit_delta_of(b, rd, pin_hreg(pin_slot(crate::cpu::RSP))) };
}

/// Port of C `emit_lowptr_from_guest` (src/jit.c:5655): rsp's register holds the guest value (filled from the cpu
/// after a call-out): the cpu's copy takes its delta, and it becomes the host pointer.  The delta goes through JTA,
/// not x0, which still holds what the call-out returned.
///
/// # Safety
///
/// As [`emit_stack_delta_into`].
pub(super) unsafe fn emit_lowptr_from_guest(b: *mut A64Buf) {
    let hs = pin_hreg(pin_slot(crate::cpu::RSP));
    // SAFETY: per the contract.
    unsafe {
        emit_delta_of(b, JTA, hs);
        a64_str(b, 8, JTA, 20, LOW_DELTA_OFF);
        a64_add_reg(b, 1, hs, hs, JTA, 0);
    }
}

/// Port of C `emit_stack_delta` (src/jit.c:5663).
///
/// # Safety
///
/// As [`emit_stack_delta_into`].
pub(super) unsafe fn emit_stack_delta(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe { emit_stack_delta_into(b, JGB) };
}

/// Port of C `emit_lowptr_check` (src/jit.c:5673): OCERZ_LOWSTACK_CHECK=1 with rsp's register a host pointer: x0,
/// the cpu's copy and the delta the pointer implies must agree before every instruction; a trap otherwise.
///
/// # Safety
///
/// As [`emit_stack_delta_into`].
pub(super) unsafe fn emit_lowptr_check(b: *mut A64Buf) {
    let hs = pin_hreg(pin_slot(crate::cpu::RSP));
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, JTU, crate::mem::LOW_BASE.load(Relaxed));
        a64_sub_reg(b, 1, JTT, hs, JTU, 0);
        a64_lsr_imm(b, 1, JTT, JTT, 32);
        a64_sub_imm(b, 1, JTT, JTT, (crate::mem::LOW_LIMIT >> 32) as u32);
        a64_asr_imm(b, 1, JTT, JTT, 63);
        a64_and_reg(b, 1, JTT, JTT, JTU, 0);
        a64_eor_reg(b, 1, JTT, JTT, JGB, 0);
        a64_ldr(b, 8, JTU, 20, LOW_DELTA_OFF);
        a64_eor_reg(b, 1, JTU, JTU, JGB, 0);
        a64_orr_reg(b, 1, JTT, JTT, JTU, 0);
        let ok = a64_label(b);
        a64_cbz(b, 1, JTT, 0);
        a64_emit32(b, 0xd420_0000 | (0x5d1 << 5));
        a64_patch_cbz(ok, a64_label(b));
    }
}

/// Port of C `emit_stack_delta_check` (src/jit.c:5691).
///
/// # Safety
///
/// As [`emit_stack_delta_into`].
pub(super) unsafe fn emit_stack_delta_check(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        emit_stack_delta_into(b, JTT);
        a64_eor_reg(b, 1, JTT, JTT, JGB, 0);
        let ok = a64_label(b);
        a64_cbz(b, 1, JTT, 0);
        a64_emit32(b, 0xd420_0000 | (0x5d0 << 5));
        a64_patch_cbz(ok, a64_label(b));
    }
}

/// Port of C `rsp_small_adjust` (src/jit.c:5713): a frame's add or sub rsp, imm (and lea rsp, [rsp + disp]) under
/// 64 KB cannot carry a valid stack across 12 GB, since no guest mapping straddles it.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn rsp_small_adjust(in_: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    let (d, s) = (&x.ops[0], &x.ops[1]);
    if x.nops != 2
        || u32::from(d.kind) != crate::decode::OPK_REG
        || u32::from(d.reg & 15) != crate::cpu::RSP
        || d.size != 8
    {
        return 0;
    }
    let op = u32::from(x.op);
    if op == crate::decode::OP_ADD || op == crate::decode::OP_SUB {
        let imm = s.imm as i64;
        return i32::from(u32::from(s.kind) == crate::decode::OPK_IMM && imm > -65536 && imm < 65536);
    }
    if op == crate::decode::OP_LEA {
        return i32::from(
            u32::from(s.kind) == crate::decode::OPK_MEM
                && s.riprel == 0
                && u32::from(s.base) == crate::cpu::RSP
                && u32::from(s.index) == crate::cpu::REG_NONE
                && s.disp > -65536
                && s.disp < 65536,
        );
    }
    0
}

/// Port of C `lowstack_disturbs` (src/jit.c:5725): whether an instruction can move rsp to the other side of 12 GB,
/// so that the stack delta must be recomputed after it.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn lowstack_disturbs(in_: *const X86Insn) -> i32 {
    use crate::decode::{OP_ADD, OP_CALL, OP_LEA, OP_POP, OP_PUSH, OP_RET, OP_SUB};
    // SAFETY: per the contract.
    unsafe {
        let x = &*in_;
        match u32::from(x.op) {
            OP_PUSH | OP_CALL | OP_RET => 0,
            OP_ADD | OP_SUB | OP_LEA => {
                if rsp_small_adjust(in_) != 0 && !env_set!(c"OCERZ_LOWSTACK_ADJ_RECOMPUTE") {
                    return 0;
                }
                insn_may_write_gpr(in_, crate::cpu::RSP)
            }
            OP_POP => i32::from(
                x.nops > 0
                    && u32::from(x.ops[0].kind) == crate::decode::OPK_REG
                    && u32::from(x.ops[0].reg & 15) == crate::cpu::RSP,
            ),
            _ => insn_may_write_gpr(in_, crate::cpu::RSP),
        }
    }
}

/// Port of C `insn_stack_implicit` (src/jit.c:5741): whether an instruction reaches the stack without naming it as
/// an operand.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn insn_stack_implicit(in_: *const X86Insn) -> i32 {
    use crate::decode::{OP_CALL, OP_LEAVE, OP_POP, OP_POPF, OP_PUSH, OP_PUSHF, OP_RET};
    // SAFETY: per the contract.
    let op = u32::from(unsafe { (*in_).op });
    i32::from(matches!(
        op,
        OP_PUSH | OP_POP | OP_CALL | OP_RET | OP_LEAVE | OP_PUSHF | OP_POPF
    ))
}

/// Port of C `insn_stack_only` (src/jit.c:5761): whether every guest access an instruction makes is a stack slot:
/// the implicit ones, and explicit operands based on rsp with no index and a displacement under a megabyte.  The
/// string instructions, which reach memory through other registers, are never stack-only.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn insn_stack_only(in_: *const X86Insn) -> i32 {
    use crate::decode::{OP_CMPS, OP_LODS, OP_MOVS, OP_SCAS, OP_STOS};
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    if u32::from(x.seg) != crate::cpu::SEG_NONE || x.mode32 != 0 || x.addrsize != 8 {
        return 0;
    }
    if matches!(u32::from(x.op), OP_MOVS | OP_STOS | OP_LODS | OP_SCAS | OP_CMPS) {
        return 0;
    }
    // SAFETY: as above.
    let implicit = unsafe { insn_stack_implicit(in_) } != 0;
    let mut mem = false;
    for o in x.ops.iter().take(usize::from(x.nops)) {
        if u32::from(o.kind) != crate::decode::OPK_MEM {
            continue;
        }
        if o.riprel != 0
            || u32::from(o.base & 15) != crate::cpu::RSP
            || u32::from(o.base) == crate::cpu::REG_NONE
            || u32::from(o.index) != crate::cpu::REG_NONE
            || o.disp >= (1 << 20)
            || o.disp <= -(1 << 20)
        {
            return 0;
        }
        mem = true;
    }
    i32::from(implicit || mem)
}

/// Port of C `insn_shift_by_cl` (src/jit.c:5793): shl, shr, sar, rol or ror whose count is not an immediate.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn insn_shift_by_cl(in_: *const X86Insn) -> i32 {
    use crate::decode::{OP_ROL, OP_ROR, OP_SAR, OP_SHL, OP_SHR};
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    if !matches!(u32::from(x.op), OP_SHL | OP_SHR | OP_SAR | OP_ROL | OP_ROR) {
        return 0;
    }
    i32::from(!(x.nops >= 2 && u32::from(x.ops[1].kind) == crate::decode::OPK_IMM))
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

/// Port of C `wtab_reg` (src/jit.c:5811): the Wine guards' view of a block's writes, a guest register at a time,
/// built in one backward pass the first time the block asks about the register: from instruction k on, the first
/// that may write it (g_wtab_wr, n when none does) and wine_base_min_disp's answer (g_wtab_md).
pub(super) fn wtab_reg(r: u32) -> i32 {
    let n = G_CUR_INSNS_N.load(Relaxed);
    let insns = G_CUR_INSNS.load(Relaxed);
    if insns.is_null() || r > 15 || n < 0 || n as u64 > JIT_MAX_BLOCK_INSNS {
        return 0;
    }
    if G_WTAB_INSNS.load(Relaxed) != insns || G_WTAB_N.load(Relaxed) != n {
        G_WTAB_INSNS.store(insns, Relaxed);
        G_WTAB_N.store(n, Relaxed);
        G_WTAB_BUILT.store(0, Relaxed);
    }
    if G_WTAB_BUILT.load(Relaxed) & (1 << r) != 0 {
        return 1;
    }
    // SAFETY: the tables, under the JIT lock.
    let (wrt, mdt) = unsafe { (&mut (*G_WTAB_WR.get())[r as usize], &mut (*G_WTAB_MD.get())[r as usize]) };
    let mut wr = n as i16;
    let mut md = 0i16;
    wrt[n as usize] = wr;
    mdt[n as usize] = md;
    for k in (0..n as usize).rev() {
        // SAFETY: the block's `n` decoded instructions.
        let x = unsafe { &*insns.add(k) };
        // SAFETY: as above.
        if unsafe { insn_may_write_gpr(x, r) } != 0 {
            wr = k as i16;
            md = 0;
        }
        for m in x.ops.iter().take(usize::from(x.nops)) {
            if u32::from(m.kind) == crate::decode::OPK_MEM
                && m.riprel == 0
                && u32::from(m.base) == r
                && u32::from(m.index) == crate::cpu::REG_NONE
                && m.disp < i64::from(md)
                && m.disp >= -256
            {
                md = m.disp as i16;
            }
        }
        wrt[k] = wr;
        mdt[k] = md;
    }
    G_WTAB_BUILT.fetch_or(1 << r, Relaxed);
    1
}

/// Port of C `wtab_unwritten` (src/jit.c:5834): no instruction of the block before the current one may write r.
pub(super) fn wtab_unwritten(r: u32) -> i32 {
    if wtab_reg(r) == 0 {
        return 0;
    }
    // SAFETY: the tables, under the JIT lock; wtab_reg built r's.
    let first = unsafe { (*G_WTAB_WR.get())[r as usize][0] };
    i32::from(i32::from(first) >= G_CUR_INSN_IDX.load(Relaxed))
}

/// C `WG_HIGH` (src/jit.c:5853).
pub(super) const WG_HIGH: i32 = 2;

/// Port of C `wine_guard_expects_high` (src/jit.c:5854): whether the address was at or above 12 GB when the block
/// was translated, its registers not yet written by it.
///
/// # Safety
///
/// `insn` null or valid; under the JIT lock.
pub(super) unsafe fn wine_guard_expects_high(insn: *const X86Insn) -> i32 {
    let cpu = G_XLAT_CPU.load(Relaxed);
    let insns = G_CUR_INSNS.load(Relaxed);
    let idx = G_CUR_INSN_IDX.load(Relaxed);
    if insn.is_null() || cpu.is_null() || insns.is_null() || idx < 0 {
        return 0;
    }
    // SAFETY: `idx` is within the block being translated.
    unsafe {
        if !core::ptr::eq(insns.add(idx as usize), insn) {
            return 0;
        }
        let x = &*insn;
        let Some(m) = x
            .ops
            .iter()
            .take(usize::from(x.nops))
            .find(|o| u32::from(o.kind) == crate::decode::OPK_MEM)
        else {
            return 0;
        };
        let (base, index) = (u32::from(m.base), u32::from(m.index));
        let none = crate::cpu::REG_NONE;
        if m.riprel != 0 || (base > 15 && base != none) || (index > 15 && index != none) {
            return 0;
        }
        if base != none && wtab_unwritten(base) == 0 {
            return 0;
        }
        if index != none && wtab_unwritten(index) == 0 {
            return 0;
        }
        let mut v = m.disp as u64;
        if base != none {
            v = v.wrapping_add((*cpu).gpr[base as usize]);
        }
        if index != none {
            v = v.wrapping_add((*cpu).gpr[index as usize] << (m.scale & 3));
        }
        i32::from(v >= crate::mem::LOW_LIMIT)
    }
}

/// Port of C `wine_guard` (src/jit.c:5870): the Wine layout's guard on an address in a register.  Below 12 GB the
/// address takes low_base, at or above it it is the host's own.  With 12 GB kept in x29 (wlim_on), the compare is
/// one instruction, and the side the address is expected on goes straight through; an address expected above gets
/// an out-of-line arm that does the orr when that is wrong.  OCERZ_NO_WINE_LIM=1 turns it off.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` null or the instruction being translated; under the JIT lock.
pub(super) unsafe fn wine_guard(b: *mut A64Buf, insn: *const X86Insn, addr_reg: i32) {
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if env_set!(c"OCERZ_WLIM_CHECK") {
            a64_mov_imm64(b, JTT, crate::mem::LOW_LIMIT);
            a64_subs_reg(b, 1, A64_ZR as i32, JTT, WLIM, 0);
            let ok = a64_label(b);
            a64_bcond(b, A64_EQ as i32, 0);
            a64_emit32(b, 0xd420_0000 | (0x77 << 5));
            a64_patch_bcond(ok, a64_label(b));
        }
        if lowspec_insn(insn) != 0 && a64_try_orr_imm(b, 1, addr_reg, addr_reg, low_base) != 0 {
            G_BLK_LOWSPEC.store(1, Relaxed);
            G_LS_MADE.fetch_add(1, Relaxed);
            return;
        }
        a64_subs_reg(b, 1, A64_ZR as i32, addr_reg, WLIM, 0);
        if G_TIER2.load(Relaxed) != 0 {
            G_TIER_GUARDS.fetch_add(1, Relaxed);
        }
        let n = G_N_GARM.load(Relaxed);
        if wine_guard_expects_high(insn) != 0 && (n as u64) < GUARD_ARMS_MAX {
            let arm = &mut (*G_GARM.get())[n as usize];
            arm.site = a64_label(b);
            a64_bcond(b, A64_CC as i32, 0);
            arm.back = a64_label(b);
            arm.reg = addr_reg;
            arm.idx = G_CUR_INSN_IDX.load(Relaxed);
            arm.kind = WG_HIGH;
            G_N_GARM.store(n + 1, Relaxed);
            return;
        }
        let high = a64_label(b);
        a64_bcond(b, A64_CS as i32, 0);
        a64_try_orr_imm(b, 1, addr_reg, addr_reg, low_base);
        a64_patch_bcond(high, a64_label(b));
    }
}

/// Port of C `emit_commpage_guard` (src/jit.c:5903): turns the guest address in `addr_reg` into the host one where
/// it is not simply folded (the commpage, the Wine layout's windows).  Always answers null: there is no skip to
/// patch.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` null or the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_commpage_guard(
    b: *mut A64Buf,
    insn: *const X86Insn,
    addr_reg: i32,
    _exit_sites: *mut *mut u32,
    _n_exits: *mut i32,
) -> *mut u32 {
    let none = core::ptr::null_mut();
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    let commpage = !crate::mem::COMMPAGE.load(Relaxed).is_null();
    // SAFETY: per the contract.
    unsafe {
        if G_EA_LOWHOISTED.load(Relaxed) != 0 && addr_reg == G_EA_LOWHOISTED_REG.load(Relaxed) {
            G_EA_LOWHOISTED.store(0, Relaxed);
            if G_EA_IS_CONST.load(Relaxed) != 0 {
                set_const_ea(G_EA_CONST.load(Relaxed));
            }
            G_EA_IS_CONST.store(0, Relaxed);
            return none;
        }
        // With rsp's register a host pointer an address may be either, and the ordinary guard is right for both.
        if G_LOWSTACK.load(Relaxed) != 0 && G_LOWPTR.load(Relaxed) == 0 && !insn.is_null() && insn_stack_only(insn) != 0
        {
            G_EA_IS_CONST.store(0, Relaxed);
            a64_add_reg(b, 1, addr_reg, addr_reg, JGB, 0);
            return none;
        }
        // A rip-relative address in the Wine layout is known when the block is translated, so is its side of
        // 12 GB: below it the translation is one orr, between it and the top strip there is none.  Only an address
        // emit_mem_ea has just formed counts, and never for an instruction that also reaches the stack
        // implicitly, whose slot would take the constant's answer.
        if G_EA_IS_CONST.load(Relaxed) != 0
            && low_base != 0
            && ea_fold() == 0
            && low_guard_fast_ok() != 0
            && !insn.is_null()
            && (insn_stack_implicit(insn) == 0 || G_EA_TARGET.load(Relaxed) != 0)
        {
            let ga = G_EA_CONST.load(Relaxed);
            G_EA_IS_CONST.store(0, Relaxed);
            if ga < crate::mem::LOW_LIMIT {
                a64_try_orr_imm(b, 1, addr_reg, addr_reg, low_base);
                set_const_ea(ga);
                return none;
            }
            if ga < crate::mem::TOP_LO
                && !(commpage && (crate::mem::COMMPAGE_LO..crate::mem::COMMPAGE_HI).contains(&ga))
            {
                set_const_ea(ga);
                return none;
            }
        }
        G_EA_IS_CONST.store(0, Relaxed);
        // A 32-bit address is below 4 GB, so in the Wine layout it is in the low window whatever it is, and its
        // translation is the orr alone.  An address emit_mem_ea built is already zero-extended; any other is
        // zero-extended first, which is the 32-bit wrap besides.
        if !insn.is_null()
            && (*insn).mode32 != 0
            && (*insn).addrsize == 4
            && u32::from((*insn).seg) == crate::cpu::SEG_NONE
            && low_base != 0
            && ea_fold() == 0
            && low_guard_fast_ok() != 0
            && !env_set!(c"OCERZ_NO_M32_ORR")
        {
            if G_EA_W32.load(Relaxed) == 0 {
                a64_mov_reg(b, 0, addr_reg, addr_reg);
            }
            G_EA_W32.store(0, Relaxed);
            a64_try_orr_imm(b, 1, addr_reg, addr_reg, low_base);
            return none;
        }
        G_EA_W32.store(0, Relaxed);
        if !commpage && low_base == 0 {
            return none;
        }
        let mut ga = 0u64;
        if low_base == 0 && insn_const_addr(insn, &raw mut ga) != 0 {
            if (crate::mem::COMMPAGE_LO..crate::mem::COMMPAGE_HI).contains(&ga) {
                emit_commpage_rebase(b, addr_reg);
                return none;
            }
            set_const_ea(ga);
            return none;
        }
        if low_base != 0 && ea_fold() == 0 && low_guard_fast_ok() != 0 {
            let low_top = G_LOW_TOP.load(Relaxed) != 0;
            if !low_top && G_PIN_CLASS.load(Relaxed) == 3 && wlim_on() != 0 {
                wine_guard(b, insn, addr_reg);
                return none;
            }
            a64_lsr_imm(b, 1, JTT, addr_reg, 32);
            a64_subs_imm(b, 1, A64_ZR as i32, JTT, (crate::mem::LOW_LIMIT >> 32) as u32);
            let high = a64_label(b);
            a64_bcond(b, A64_CS as i32, 0);
            a64_try_orr_imm(b, 1, addr_reg, addr_reg, low_base);
            if !low_top {
                a64_patch_bcond(high, a64_label(b));
                return none;
            }
            let done_low = a64_label(b);
            a64_b(b, 0);
            a64_patch_bcond(high, a64_label(b));
            a64_lsr_imm(b, 1, JTT, addr_reg, 25);
            a64_add_imm(b, 1, JTT, JTT, 1);
            a64_lsr_imm(b, 1, JTT, JTT, 22);
            if top_strip_arm(b, addr_reg, done_low) {
                return none;
            }
            let identity = a64_label(b);
            a64_cbz(b, 1, JTT, 0);
            emit_guard_full(b, addr_reg);
            let done_full = a64_label(b);
            a64_b(b, 0);
            a64_patch_cbz(identity, a64_label(b));
            a64_patch_b(done_low, a64_label(b));
            a64_patch_b(done_full, a64_label(b));
            return none;
        }
        emit_guard_full(b, addr_reg);
    }
    none
}

/// Port of C `emit_guard_full` (src/jit.c:6019): the address translated by testing every range.
///
/// # Safety
///
/// As [`emit_commpage_guard`].
pub(super) unsafe fn emit_guard_full(b: *mut A64Buf, addr_reg: i32) {
    use crate::mem::{COMMPAGE_HI, COMMPAGE_LO, LOW_LIMIT, TOP_LO};
    let fold = ea_fold();
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    let zr = A64_ZR as i32;
    // SAFETY: per the contract.
    unsafe {
        let mut to_native = core::ptr::null_mut();
        if low_base != 0 {
            a64_mov_imm64(b, JTU, LOW_LIMIT.wrapping_add(fold));
            a64_sub_reg(b, 1, JTT, addr_reg, JTU, 0);
            a64_mov_imm64(b, JTU, TOP_LO - LOW_LIMIT);
            a64_subs_reg(b, 1, zr, JTT, JTU, 0);
            to_native = a64_label(b);
            a64_bcond(b, A64_CC as i32, 0);
        }
        let mut done_cp = core::ptr::null_mut();
        if !crate::mem::COMMPAGE.load(Relaxed).is_null() {
            a64_mov_imm64(b, JTU, COMMPAGE_LO.wrapping_add(fold));
            a64_sub_reg(b, 1, JTT, addr_reg, JTU, 0);
            a64_mov_imm64(b, JTU, COMMPAGE_HI - COMMPAGE_LO);
            a64_subs_reg(b, 1, zr, JTT, JTU, 0);
            let not_cp = a64_label(b);
            a64_bcond(b, A64_CS as i32, 0);
            emit_commpage_rebase(b, addr_reg);
            done_cp = a64_label(b);
            a64_b(b, 0);
            a64_patch_bcond(not_cp, a64_label(b));
        }
        if low_base != 0 {
            let guest_base = crate::mem::GUEST_BASE.load(Relaxed);
            a64_mov_imm64(b, JTU, TOP_LO.wrapping_add(fold));
            a64_subs_reg(b, 1, zr, addr_reg, JTU, 0);
            let is_low = a64_label(b);
            a64_bcond(b, A64_CC as i32, 0);
            let top = crate::mem::TOP_BASE.load(Relaxed);
            a64_mov_imm64(b, JTU, top.wrapping_sub(TOP_LO).wrapping_sub(guest_base));
            a64_add_reg(b, 1, addr_reg, addr_reg, JTU, 0);
            let done_top = a64_label(b);
            a64_b(b, 0);
            a64_patch_bcond(is_low, a64_label(b));
            a64_mov_imm64(b, JTU, low_base.wrapping_sub(guest_base));
            a64_add_reg(b, 1, addr_reg, addr_reg, JTU, 0);
            a64_patch_b(done_top, a64_label(b));
        }
        if !done_cp.is_null() {
            a64_patch_b(done_cp, a64_label(b));
        }
        if !to_native.is_null() {
            a64_patch_bcond(to_native, a64_label(b));
        }
    }
}

/// Port of C `patch_guard_skip` (src/jit.c:6063).
///
/// # Safety
///
/// `skip` null or a branch in the buffer `target` is in.
pub(super) unsafe fn patch_guard_skip(skip: *mut u32, target: *mut u32) {
    if !skip.is_null() {
        // SAFETY: per the contract.
        unsafe { a64_patch_b(skip, target) };
    }
}

/// Port of C `emit_reload_mem_base` (src/jit.c:6070): the hoisted base registers loaded again after a call-out.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_reload_mem_base(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        if G_LLH_LIVE.load(Relaxed) != 0 {
            for k in 0..G_LLH_N.load(Relaxed) {
                emit_llh_base(b, k);
            }
        }
        let greg = G_MEM_HOIST_GREG.load(Relaxed);
        if greg < 0 {
            return;
        }
        emit_hoist_base(b, JMEMBASE, greg);
        let aux = G_MEM_HOIST_AUX_INDEX.load(Relaxed);
        let disp = G_MEM_HOIST_AUX_DISP.load(Relaxed);
        if aux >= 0 {
            let scale = G_MEM_HOIST_AUX_SCALE.load(Relaxed);
            a64_add_reg(b, 1, JMEMAUX, JMEMBASE, pin_hreg(pin_slot(aux as u32)), scale);
        } else if disp > 0 {
            a64_add_imm(b, 1, JMEMAUX, JMEMBASE, disp as u32);
        } else if disp < 0 {
            a64_sub_imm(b, 1, JMEMAUX, JMEMBASE, (-disp) as u32);
        }
        for (rd, g) in [(JMEMBASE2, &G_MEM_HOIST_GREG2), (JMEMBASE3, &G_MEM_HOIST_GREG3)] {
            let greg = g.load(Relaxed);
            if greg >= 0 {
                emit_hoist_base(b, rd, greg);
            }
        }
    }
}

/// Port of C `emit_hoisted_mem_access` (src/jit.c:6111): a load or store off a hoisted base register; 0 when the
/// operand is not one of those.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `mem` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_hoisted_mem_access(
    b: *mut A64Buf,
    insn: *const X86Insn,
    mem: *const X86Operand,
    size: i32,
    value_reg: i32,
    store: i32,
) -> i32 {
    use crate::cpu::{REG_NONE, RSP};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let m = &*mem;
        if G_MEM_HOIST_GREG.load(Relaxed) < 0
            || u32::from(x.seg) != crate::cpu::SEG_NONE
            || x.addrsize != 8
            || m.riprel != 0
            || u32::from(m.base) == REG_NONE
        {
            return 0;
        }
        let plain = mem_plain_access_ok(mem);
        let mut mview: X86Operand = core::mem::zeroed();
        let mem = mem_hoist_view(mem, &raw mut mview);
        let m = &*mem;
        let (base_reg, index) = (u32::from(m.base), u32::from(m.index));
        if rsp_is_ptr() != 0 && (base_reg == RSP || index == RSP) {
            return 0;
        }
        let hbase = hoist_reg_for(base_reg);
        if hbase < 0 {
            return 0;
        }

        let access = |ra: i32, disp: i32, plain: i32| {
            if store != 0 {
                emit_gpr_st_at(b, size, value_reg, ra, disp, plain);
            } else {
                emit_gpr_ld_at(b, size, value_reg, ra, disp, plain);
            }
        };
        let disp = m.disp;
        let scaled_fits = disp >= 0 && disp <= 4095 * i64::from(size) && disp & i64::from(size - 1) == 0;
        if index == REG_NONE {
            if !scaled_fits {
                return 0;
            }
            access(hbase, disp as i32, plain);
            return 1;
        }

        let is = pin_slot(index);
        let want_scale = match size {
            8 => 3,
            4 => 2,
            2 => 1,
            _ => 0,
        };
        if is < 0 || m.scale & 3 != want_scale || !(-4095..=4095).contains(&disp) {
            return 0;
        }
        if plain == 0 {
            let (mut ra, mut d) = (0i32, 0u32);
            if emit_mem_ea_plain_ex(b, insn, mem, size, &raw mut ra, &raw mut d, 1) != 0 {
                access(ra, d as i32, 0);
                return 1;
            }
        }
        let mut base = hbase;
        let aux_index = G_MEM_HOIST_AUX_INDEX.load(Relaxed);
        let aux_disp = i64::from(G_MEM_HOIST_AUX_DISP.load(Relaxed));
        if hbase == JMEMBASE
            && aux_index >= 0
            && index == aux_index as u32
            && i32::from(m.scale & 3) == G_MEM_HOIST_AUX_SCALE.load(Relaxed)
        {
            if !scaled_fits {
                return 0;
            }
            access(JMEMAUX, disp as i32, plain);
            return 1;
        }
        if disp != 0 && disp == aux_disp && aux_index < 0 && hbase == JMEMBASE {
            base = JMEMAUX;
        } else if disp != 0 {
            if disp > 0 {
                a64_add_imm(b, 1, JTA, hbase, disp as u32);
            } else {
                a64_sub_imm(b, 1, JTA, hbase, (-disp) as u32);
            }
            base = JTA;
        }
        if store != 0 {
            emit_gpr_st_regoff(b, size, value_reg, base, pin_hreg(is), 1, plain);
        } else {
            emit_gpr_ld_regoff(b, size, value_reg, base, pin_hreg(is), 1, plain);
        }
    }
    1
}

/// Port of C `align_test_all` (src/jit.c:6174).
pub(super) fn align_test_all() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_ALIGN_TEST_ALL").is_some()))
}

/// Port of C `emit_granule_cross_test` (src/jit.c:6180): NE when an access of `size` at `ra` crosses a 16-byte
/// granule.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_granule_cross_test(b: *mut A64Buf, size: i32, ra: i32, scratch: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_add_imm(b, 1, scratch, ra, (size - 1) as u32);
        a64_eor_reg(b, 1, scratch, scratch, ra, 0);
        a64_try_ands_imm(b, 1, A64_ZR as i32, scratch, 16);
    }
}

/// Port of C `emit_guest_store_ordered` (src/jit.c:6187): a store with x86's ordering.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_guest_store_ordered(b: *mut A64Buf, size: i32, rv: i32, ra: i32, scratch: i32) {
    // SAFETY: per the contract.
    unsafe {
        if access_plain() {
            a64_str(b, size, rv, ra, 0);
            return;
        }
        if size == 1 {
            a64_stlr(b, 1, rv, ra);
            return;
        }
        if take_const_ea_aligned(size) {
            a64_stlr(b, size, rv, ra);
            return;
        }
        if G_ALIGN_GUARD.load(Relaxed) == 0 && align_test_all() == 0 {
            a64_stlur(b, size, rv, ra, 0);
            return;
        }
        emit_granule_cross_test(b, size, ra, scratch);
        if oslow_room() {
            let bne = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
            a64_stlr(b, size, rv, ra);
            push_oslow(b, bne, size, rv, ra, 1, 0);
            return;
        }
        let to_aligned = a64_label(b);
        a64_bcond(b, A64_EQ as i32, 0);
        a64_dmb_ish(b);
        a64_str(b, size, rv, ra, 0);
        let to_done = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(to_aligned, a64_label(b));
        a64_stlr(b, size, rv, ra);
        a64_patch_b(to_done, a64_label(b));
    }
}

/// Port of C `emit_guest_load_ordered` (src/jit.c:6232): a load with x86's ordering.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_guest_load_ordered(b: *mut A64Buf, size: i32, rd: i32, ra: i32, scratch: i32) {
    // SAFETY: per the contract.
    unsafe {
        if access_plain() {
            a64_ldr(b, size, rd, ra, 0);
            return;
        }
        G_BLK_ORDERED_LOADS.store(1, Relaxed);
        if size == 1 {
            emit_acquire_load(b, 1, rd, ra);
            return;
        }
        if take_const_ea_aligned(size) {
            emit_acquire_load(b, size, rd, ra);
            return;
        }
        if G_ALIGN_GUARD.load(Relaxed) == 0 && G_NO_LDAPR.load(Relaxed) == 0 && align_test_all() == 0 {
            a64_ldapur(b, size, rd, ra, 0);
            return;
        }
        emit_granule_cross_test(b, size, ra, scratch);
        if oslow_room() {
            let bne = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
            emit_acquire_load(b, size, rd, ra);
            push_oslow(b, bne, size, rd, ra, 0, 0);
            return;
        }
        let to_aligned = a64_label(b);
        a64_bcond(b, A64_EQ as i32, 0);
        a64_ldr(b, size, rd, ra, 0);
        a64_dmb_ish(b);
        let to_done = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(to_aligned, a64_label(b));
        emit_acquire_load(b, size, rd, ra);
        a64_patch_b(to_done, a64_label(b));
    }
}

/// Port of C `emit_gpr_ld_at` (src/jit.c:6282): a load at `ra + disp`, ordered unless `plain`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_gpr_ld_at(b: *mut A64Buf, size: i32, rd: i32, ra: i32, disp: i32, plain: i32) {
    let scaled = disp_scaled_ok(disp, size);
    let near = (-256..=255).contains(&disp);
    // SAFETY: per the contract.
    unsafe {
        if plain == 0 {
            G_BLK_ORDERED_LOADS.store(1, Relaxed);
        }
        if plain != 0 {
            if scaled {
                a64_ldr(b, size, rd, ra, disp as u32);
            } else if near {
                a64_ldur(b, size, rd, ra, disp);
            } else {
                emit_far_addr(b, JTA, ra, disp);
                a64_ldr(b, size, rd, JTA, 0);
            }
            return;
        }
        if G_ALIGN_GUARD.load(Relaxed) == 0 || size == 1 {
            if near {
                a64_ldapur(b, size, rd, ra, disp);
                return;
            }
            if scaled && disp <= 4095 {
                a64_add_imm(b, 1, JTA, ra, disp as u32);
            } else {
                emit_far_addr(b, JTA, ra, disp);
            }
            a64_ldapur(b, size, rd, JTA, 0);
            return;
        }
        if disp == 0 {
            emit_guest_load_ordered(b, size, rd, ra, JTU);
            return;
        }
        emit_disp_addr(b, JTA, ra, disp);
        emit_guest_load_ordered(b, size, rd, JTA, JTU);
    }
}

/// Port of C `emit_gpr_lds_at` (src/jit.c:6305): an ordered sign-extending load.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_gpr_lds_at(b: *mut A64Buf, size: i32, sf: i32, rd: i32, ra: i32, disp: i32) {
    // SAFETY: per the contract.
    unsafe {
        if G_NO_LDAPR.load(Relaxed) != 0 || (G_ALIGN_GUARD.load(Relaxed) != 0 && size != 1) {
            emit_gpr_ld_at(b, size, JT1, ra, disp, 0);
            if size == 1 {
                a64_sxtb(b, sf, rd, JT1);
            } else if size == 2 {
                a64_sxth(b, sf, rd, JT1);
            } else {
                a64_sxtw(b, rd, JT1);
            }
            return;
        }
        G_BLK_ORDERED_LOADS.store(1, Relaxed);
        let (mut ra, mut disp) = (ra, disp);
        if !(-256..=255).contains(&disp) {
            if disp > 0 && disp <= 4095 {
                a64_add_imm(b, 1, JTA, ra, disp as u32);
            } else {
                emit_far_addr(b, JTA, ra, disp);
            }
            ra = JTA;
            disp = 0;
        }
        a64_ldapurs(b, size, sf, rd, ra, disp);
    }
}

/// Port of C `emit_gpr_st_at` (src/jit.c:6323): a store at `ra + disp`, ordered unless `plain`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_gpr_st_at(b: *mut A64Buf, size: i32, rv: i32, ra: i32, disp: i32, plain: i32) {
    let scaled = disp_scaled_ok(disp, size);
    let near = (-256..=255).contains(&disp);
    // SAFETY: per the contract.
    unsafe {
        if plain != 0 {
            if scaled {
                a64_str(b, size, rv, ra, disp as u32);
            } else if near {
                a64_stur(b, size, rv, ra, disp);
            } else {
                emit_far_addr(b, JTA, ra, disp);
                a64_str(b, size, rv, JTA, 0);
            }
            return;
        }
        if G_ALIGN_GUARD.load(Relaxed) == 0 || size == 1 {
            if near {
                a64_stlur(b, size, rv, ra, disp);
                return;
            }
            if scaled && disp <= 4095 {
                a64_add_imm(b, 1, JTA, ra, disp as u32);
            } else {
                emit_far_addr(b, JTA, ra, disp);
            }
            a64_stlur(b, size, rv, JTA, 0);
            return;
        }
        if disp == 0 {
            emit_guest_store_ordered(b, size, rv, ra, JTU);
            return;
        }
        emit_disp_addr(b, JTA, ra, disp);
        emit_guest_store_ordered(b, size, rv, JTA, JTU);
    }
}

/// Port of C `emit_gpr_ld_regoff` (src/jit.c:6345).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_gpr_ld_regoff(b: *mut A64Buf, size: i32, rd: i32, ra: i32, ri: i32, scaled: i32, plain: i32) {
    // SAFETY: per the contract.
    unsafe {
        if plain != 0 {
            a64_ldr_regoff(b, size, rd, ra, ri, scaled);
            return;
        }
        a64_add_reg(b, 1, JTA, ra, ri, size_shift(size, scaled));
        emit_gpr_ld_at(b, size, rd, JTA, 0, 0);
    }
}

/// Port of C `emit_gpr_st_regoff` (src/jit.c:6352).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_gpr_st_regoff(b: *mut A64Buf, size: i32, rv: i32, ra: i32, ri: i32, scaled: i32, plain: i32) {
    // SAFETY: per the contract.
    unsafe {
        if plain != 0 {
            a64_str_regoff(b, size, rv, ra, ri, scaled);
            return;
        }
        a64_add_reg(b, 1, JTA, ra, ri, size_shift(size, scaled));
        emit_gpr_st_at(b, size, rv, JTA, 0, 0);
    }
}

/// Port of C `emit_v_st_ordered_fast` (src/jit.c:6359): an ordered vector store through general registers.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_v_st_ordered_fast(b: *mut A64Buf, size: i32, vs: i32, ra: i32, disp: i32) {
    // SAFETY: per the contract.
    unsafe {
        if size == 16 {
            a64_fmov_x_from_v(b, 1, JT0, vs);
            a64_umov_gpr(b, 8, JTU, vs, 1);
            a64_stlur(b, 8, JT0, ra, disp);
            a64_stlur(b, 8, JTU, ra, disp + 8);
        } else if size == 8 {
            a64_fmov_x_from_v(b, 1, JT0, vs);
            a64_stlur(b, 8, JT0, ra, disp);
        } else {
            a64_fmov_x_from_v(b, 0, JT0, vs);
            a64_stlur(b, 4, JT0, ra, disp);
        }
    }
}

/// Port of C `emit_v_acc_ordered_checked` (src/jit.c:6374): an ordered vector store with its alignment checked.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_v_acc_ordered_checked(b: *mut A64Buf, size: i32, vr: i32, ra: i32, disp: i32, _store: i32) {
    // SAFETY: per the contract.
    unsafe {
        let mut ra = ra;
        if disp != 0 {
            emit_disp_addr(b, JTA, ra, disp);
            ra = JTA;
        }
        if size == 16 {
            a64_try_ands_imm(b, 1, A64_ZR as i32, ra, 7);
        } else {
            emit_granule_cross_test(b, size, ra, JTU);
        }
        if oslow_room() {
            let bne = a64_label(b);
            a64_bcond(b, A64_NE as i32, 0);
            emit_v_st_ordered_fast(b, size, vr, ra, 0);
            push_oslow(b, bne, size, vr, ra, 1, 1);
            return;
        }
        let to_aligned = a64_label(b);
        a64_bcond(b, A64_EQ as i32, 0);
        a64_dmb_ish(b);
        a64_str_v(b, size, vr, ra, 0);
        let to_done = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(to_aligned, a64_label(b));
        emit_v_st_ordered_fast(b, size, vr, ra, 0);
        a64_patch_b(to_done, a64_label(b));
    }
}

/// C `L0_NLANES` (src/jit.c:6404).
pub(super) const L0_NLANES: u64 = 12u64;

/// C `FPB_UNDO_MAX` (src/jit.c:6405).
pub(super) const FPB_UNDO_MAX: u64 = 8u64;

// TODO(port): initializer at src/jit.c:6406
/// C `static int g_l0_nlanes` (src/jit.c:6406).
pub(super) static G_L0_NLANES: AtomicI32 = AtomicI32::new(L0_NLANES as i32);

/// C `static int g_zero_vreg` (src/jit.c:6407).
pub(super) static G_ZERO_VREG: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_blk_ymm_write` (src/jit.c:6408).
pub(super) static G_BLK_YMM_WRITE: AtomicI32 = AtomicI32::new(0);

// TODO(port): C macro YMMH_ALL_ZERO_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , ymmh_all_zero ) ) (src/jit.c:6409)

/// C `static int8_t[8] g_undo_vreg` (src/jit.c:6410).
pub(super) static G_UNDO_VREG: crate::util::RacyCell<[i8; 8]> =
    // SAFETY: all-zero bytes are a valid `[i8; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_undo_lanes` (src/jit.c:6411).
pub(super) static G_N_UNDO_LANES: AtomicI32 = AtomicI32::new(0);

/// C `static int g_undo_want_slot` (src/jit.c:6412).
pub(super) static G_UNDO_WANT_SLOT: AtomicI32 = AtomicI32::new(-1);

// TODO(port): initializer at src/jit.c:6412
/// C `static int g_undo_want_size` (src/jit.c:6412).
pub(super) static G_UNDO_WANT_SIZE: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:6412
/// C `static int g_undo_saved` (src/jit.c:6412).
pub(super) static G_UNDO_SAVED: AtomicI32 = AtomicI32::new(0);

/// Port of C `undo_save_hook` (src/jit.c:6413): the lane about to be written saved first, when a floating-point
/// batch wants to be able to undo it.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn undo_save_hook(b: *mut A64Buf, size: i32, vd: i32) {
    let slot = G_UNDO_WANT_SLOT.load(Relaxed);
    if slot < 0 || size != G_UNDO_WANT_SIZE.load(Relaxed) {
        return;
    }
    // SAFETY: per the contract.
    unsafe { a64_v_mov(b, i32::from((*G_UNDO_VREG.get())[slot as usize]), vd) };
    G_UNDO_WANT_SLOT.store(-1, Relaxed);
    G_UNDO_SAVED.store(1, Relaxed);
}

/// Port of C `emit_v_ld_at` (src/jit.c:6421): a vector load at `ra + disp`, ordered unless `plain`, the lane saved
/// for undo where a batch asks.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_v_ld_at(b: *mut A64Buf, size: i32, vd: i32, ra: i32, disp: i32, plain: i32) {
    // SAFETY: per the contract.
    unsafe {
        emit_v_ld_at_(b, size, vd, ra, disp, plain);
        undo_save_hook(b, size, vd);
    }
}

/// Port of C `emit_v_ld_at_` (src/jit.c:6426).
///
/// # Safety
///
/// As [`emit_v_ld_at`].
pub(super) unsafe fn emit_v_ld_at_(b: *mut A64Buf, size: i32, vd: i32, ra: i32, disp: i32, plain: i32) {
    let scaled = disp_scaled_ok(disp, size);
    let near = (-256..=255).contains(&disp);
    let plain = plain != 0 || vec_plain_size(size) != 0;
    // SAFETY: per the contract.
    unsafe {
        if !plain {
            G_BLK_ORDERED_LOADS.store(1, Relaxed);
        }
        if plain {
            if scaled {
                a64_ldr_v(b, size, vd, ra, disp as u32);
            } else if near {
                a64_ldur_v(b, size, vd, ra, disp);
            } else {
                emit_far_addr(b, JTA, ra, disp);
                a64_ldr_v(b, size, vd, JTA, 0);
            }
            return;
        }
        if near {
            if scaled {
                a64_ldr_v(b, size, vd, ra, disp as u32);
            } else {
                a64_ldur_v(b, size, vd, ra, disp);
            }
            a64_ldapur(b, 1, JTU, ra, disp);
        } else {
            emit_disp_addr(b, JTA, ra, disp);
            a64_ldr_v(b, size, vd, JTA, 0);
            a64_ldapur(b, 1, JTU, JTA, 0);
        }
    }
}

/// Port of C `emit_v_st_at` (src/jit.c:6448): a vector store at `ra + disp`, ordered unless `plain`.
///
/// # Safety
///
/// As [`emit_v_ld_at`].
pub(super) unsafe fn emit_v_st_at(b: *mut A64Buf, size: i32, vs: i32, ra: i32, disp: i32, plain: i32) {
    let scaled = disp_scaled_ok(disp, size);
    let near = (-256..=255).contains(&disp);
    let plain = plain != 0 || vec_plain_size(size) != 0;
    // SAFETY: per the contract.
    unsafe {
        if plain {
            if scaled {
                a64_str_v(b, size, vs, ra, disp as u32);
            } else if near {
                a64_stur_v(b, size, vs, ra, disp);
            } else {
                emit_far_addr(b, JTA, ra, disp);
                a64_str_v(b, size, vs, JTA, 0);
            }
            return;
        }
        if G_ALIGN_GUARD.load(Relaxed) != 0 {
            emit_v_acc_ordered_checked(b, size, vs, ra, disp, 1);
            return;
        }
        let (mut ra, mut disp) = (ra, disp);
        if !(disp >= -256 && i64::from(disp) + if size == 16 { 8 } else { 0 } <= 255) {
            emit_far_addr(b, JTA, ra, disp);
            ra = JTA;
            disp = 0;
        }
        emit_v_st_ordered_fast(b, size, vs, ra, disp);
    }
}

/// Port of C `emit_v_ld_regoff` (src/jit.c:6464).
///
/// # Safety
///
/// As [`emit_v_ld_at`].
pub(super) unsafe fn emit_v_ld_regoff(b: *mut A64Buf, size: i32, vd: i32, ra: i32, ri: i32, scaled: i32, plain: i32) {
    // SAFETY: per the contract.
    unsafe {
        if plain != 0 || vec_plain_size(size) != 0 {
            a64_ldr_v_regoff(b, size, vd, ra, ri, scaled);
            undo_save_hook(b, size, vd);
            return;
        }
        a64_add_reg(b, 1, JTA, ra, ri, vec_size_shift(size, scaled));
        emit_v_ld_at(b, size, vd, JTA, 0, 0);
    }
}

/// Port of C `emit_v_st_regoff` (src/jit.c:6471).
///
/// # Safety
///
/// As [`emit_v_ld_at`].
pub(super) unsafe fn emit_v_st_regoff(b: *mut A64Buf, size: i32, vs: i32, ra: i32, ri: i32, scaled: i32, plain: i32) {
    // SAFETY: per the contract.
    unsafe {
        if plain != 0 || vec_plain_size(size) != 0 {
            a64_str_v_regoff(b, size, vs, ra, ri, scaled);
            return;
        }
        a64_add_reg(b, 1, JTA, ra, ri, vec_size_shift(size, scaled));
        emit_v_st_at(b, size, vs, JTA, 0, 0);
    }
}

/// Port of C `lowstack_disp_ok` (src/jit.c:6490): an [rsp + disp] operand in the Wine layout, whose host address is
/// rsp plus the stack delta in x0 (OCERZ_NO_LOWSTACK_EA=1 turns it off).
///
/// # Safety
///
/// `insn` and `m` valid.
pub(super) unsafe fn lowstack_disp_ok(insn: *const X86Insn, m: *const X86Operand, size: i32, unscaled_ok: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let o = &*m;
        if G_LOWSTACK.load(Relaxed) == 0
            || u32::from(o.base) != crate::cpu::RSP
            || u32::from(o.index) != crate::cpu::REG_NONE
            || o.riprel != 0
        {
            return 0;
        }
        if insn_stack_only(insn) == 0 || env_set!(c"OCERZ_NO_LOWSTACK_EA") {
            return 0;
        }
        i32::from(disp64_scaled(o.disp, size) || (unscaled_ok != 0 && disp64_near(o.disp)))
    }
}

/// Port of C `lowstack_disp_ea` (src/jit.c:6497): the base register for such an operand.  JTA takes rsp + x0 once,
/// and the access carries the displacement, so the slots a block touches between two moves of rsp share one add.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn`, `m` and `base` valid; under the JIT lock.
pub(super) unsafe fn lowstack_disp_ea(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    size: i32,
    unscaled_ok: i32,
    base: *mut i32,
) -> i32 {
    let rsp = crate::cpu::RSP;
    // SAFETY: per the contract.
    unsafe {
        if lowstack_disp_ok(insn, m, size, unscaled_ok) == 0 {
            return 0;
        }
        if G_LOWPTR.load(Relaxed) != 0 {
            *base = pin_hreg(pin_slot(rsp));
            return 1;
        }
        if ea_cache_has_base(b, m) == 0 {
            a64_add_reg(b, 1, JTA, pin_hreg(pin_slot(rsp)), JGB, 0);
        }
        ea_cache_set_full(b, rsp, crate::cpu::REG_NONE, 0);
        *base = JTA;
    }
    1
}

/// Port of C `llh_regoff_access` (src/jit.c:6522): an indexed operand the Wine layout's hoist covers, made as one
/// access off the hoisted base.  With no displacement and a matching scale that is a register-offset load or store,
/// so in `i = next[i]` each load waits on the one before and on nothing else.  An operand that checks its own index
/// branches to its arm when it is out of range (OCERZ_NO_LOW_HOIST_REGOFF=1 turns it off).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `m` the instruction being translated; under the JIT lock.
pub(super) unsafe fn llh_regoff_access(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    size: i32,
    reg: i32,
    store: i32,
    vec: i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut loose = 0;
        let ls = llh_slot_ex(insn, m, &raw mut loose);
        let o = &*m;
        if ls < 0
            || u32::from(o.index) == crate::cpu::REG_NONE
            || vec != 0
            || mem_plain_access_ok(m) == 0
            || (loose != 0 && G_N_LARM.load(Relaxed) as u64 >= LLH_ARMS_MAX)
            || env_set!(c"OCERZ_NO_LOW_HOIST_REGOFF")
        {
            return 0;
        }
        let sc = i32::from(o.scale & 3);
        let regoff = o.disp == 0 && (sc == 0 || sc == size_shift(size, 1));
        let fits = disp64_scaled(o.disp, size) || disp64_near(o.disp);
        if !regoff && !fits {
            return 0;
        }
        if store != 0 && (reg == JTT || reg == JTU || reg == JTA) {
            return 0;
        }
        let hx = pin_hreg(pin_slot(llh_other(m, ls)));
        let hb = LLH_HREG[ls as usize];
        if loose != 0 {
            emit_larm_check(b, hx, sc);
        }
        if regoff {
            if store != 0 {
                emit_gpr_st_regoff(b, size, reg, hb, hx, i32::from(sc != 0), 1);
            } else {
                emit_gpr_ld_regoff(b, size, reg, hb, hx, i32::from(sc != 0), 1);
            }
        } else {
            if loose != 0 || ea_cache_reusable(b, m) == 0 {
                a64_add_reg(b, 1, JTA, hb, hx, sc);
                if loose == 0 {
                    ea_cache_set(b, m);
                }
            }
            if store != 0 {
                emit_gpr_st_at(b, size, reg, JTA, o.disp as i32, 1);
            } else {
                emit_gpr_ld_at(b, size, reg, JTA, o.disp as i32, 1);
            }
        }
        if loose != 0 {
            finish_larm(b, JTA, o, ls, (size, reg, store));
            ea_cache_reset();
        }
    }
    1
}

/// Port of C `far_disp_ok` (src/jit.c:6585): a displacement the access cannot encode but one or two adds can (up to
/// 16 MB); OCERZ_NO_FAR_DISP=1 sends them to the guard.
pub(super) fn far_disp_ok(d: i64) -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_FAR_DISP").is_some());
    i32::from(!off && d > -(1 << 24) && d < (1 << 24))
}

/// Port of C `fold_far_disp_from` (src/jit.c:6591): `rd = rn + d` with one or two add or sub immediates.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn fold_far_disp_from(b: *mut A64Buf, rd: i32, rn: i32, d: i64) {
    let a = d.unsigned_abs() as u32;
    let (hi, lo) = (a >> 12, a & 0xfff);
    // sub / add (immediate), 64-bit
    let op: u32 = if d < 0 { 0xd100_0000 } else { 0x9100_0000 };
    let mut rn = rn;
    // SAFETY: per the contract.
    unsafe {
        if hi != 0 {
            a64_emit32(b, op | (1 << 22) | (hi << 10) | ((rn as u32) << 5) | rd as u32);
            rn = rd;
        }
        if lo != 0 {
            a64_emit32(b, op | (lo << 10) | ((rn as u32) << 5) | rd as u32);
        } else if hi == 0 && rd != rn {
            a64_mov_reg(b, 1, rd, rn);
        }
    }
}

/// Port of C `fold_far_disp` (src/jit.c:6599).
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn fold_far_disp(b: *mut A64Buf, r: i32, d: i64) {
    // SAFETY: per the contract.
    unsafe { fold_far_disp_from(b, r, r, d) };
}

/// Port of C `emit_plain_mem_fast` (src/jit.c:6601): a load or store in the shortest form the operand allows,
/// without the commpage guard (a fault there retires the block); 0 when only the guarded path will do
/// (OCERZ_NO_PLAINFAST=1 always).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `m` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_plain_mem_fast(
    b: *mut A64Buf,
    insn: *const X86Insn,
    m: *const X86Operand,
    size: i32,
    reg: i32,
    store: i32,
    vec: i32,
) -> i32 {
    use crate::cpu::{REG_NONE, RSP};
    if cached!(bool, getenv(c"OCERZ_NO_PLAINFAST").is_some()) {
        return 0;
    }
    let acc = FastAccess {
        size,
        reg,
        store: store != 0,
        vec: vec != 0,
    };
    // SAFETY: per the contract.
    unsafe {
        let disp = (*m).disp;
        let lhr = low_hoist_reg(insn, m);
        if lhr >= 0 && !env_set!(c"OCERZ_NO_HOIST_DISP") {
            acc.at(b, lhr, disp, mem_plain_access_ok(m));
            return 1;
        }
        if llh_regoff_access(b, insn, m, size, reg, store, vec) != 0 {
            return 1;
        }
        let mut sbase = 0;
        if lowstack_disp_ea(b, insn, m, size, 1, &raw mut sbase) != 0 {
            acc.at(b, sbase, disp, mem_plain_access_ok(m));
            return 1;
        }
        let (mut wd, mut wbr) = (0i32, 0i32);
        if wine_base_ea(b, insn, m, size, 1, &raw mut wd, &raw mut wbr) != 0 {
            acc.at(b, wbr, i64::from(wd), mem_plain_access_ok(m));
            return 1;
        }
        if mem_fast_forms_ok() == 0 {
            return 0;
        }
        let x = &*insn;
        if u32::from(x.seg) != crate::cpu::SEG_NONE || x.addrsize != 8 || (*m).riprel != 0 {
            return 0;
        }
        if u32::from((*m).base) == REG_NONE || pin_slot(u32::from((*m).base)) < 0 {
            return 0;
        }
        if rsp_is_ptr() != 0 && u32::from((*m).index) == RSP {
            return 0;
        }
        let plain = mem_plain_access_ok(m);
        let mut mview: X86Operand = core::mem::zeroed();
        let m = mem_hoist_view(m, &raw mut mview);
        let o = &*m;
        let (base, index, disp) = (u32::from(o.base), u32::from(o.index), o.disp);
        let hb = pin_hreg(pin_slot(base));
        let hreg = hoist_reg_for(base);
        let hoisted = hreg >= 0;
        let scaled = disp64_scaled(disp, size);
        let unscaled = !scaled && disp64_near(disp);
        if rsp_is_ptr() != 0 && base == RSP {
            if index != REG_NONE || (!scaled && !unscaled) {
                return 0;
            }
            acc.at(b, pin_hreg(pin_slot(RSP)), disp, plain);
            return 1;
        }
        // JTA = the base's host address, once.
        let host_base = |b: *mut A64Buf| {
            if ea_cache_has_base(b, m) == 0 {
                a64_add_reg(b, 1, JTA, JGB, hb, 0);
            }
        };
        if index != REG_NONE {
            if pin_slot(index) < 0 {
                return 0;
            }
            let hi = pin_hreg(pin_slot(index));
            let sc = i32::from(o.scale & 3);
            let want = match size {
                16 => 4,
                _ => size_shift(size, 1),
            };
            let aux_index = G_MEM_HOIST_AUX_INDEX.load(Relaxed);
            let aux_disp = i64::from(G_MEM_HOIST_AUX_DISP.load(Relaxed));
            if hoisted
                && hreg == JMEMBASE
                && aux_index >= 0
                && index == aux_index as u32
                && sc == G_MEM_HOIST_AUX_SCALE.load(Relaxed)
                && scaled
            {
                acc.at(b, JMEMAUX, disp, plain);
                return 1;
            }
            if (disp == 0 || (hoisted && hreg == JMEMBASE && aux_index < 0 && disp == aux_disp && disp != 0))
                && (sc == 0 || sc == want)
            {
                let mut ra = JTA;
                if hoisted {
                    ra = if disp != 0 { JMEMAUX } else { hreg };
                } else if ea_cache_reusable(b, m) != 0 {
                    acc.at(b, JTA, 0, plain);
                    return 1;
                } else {
                    host_base(b);
                    ea_cache_set_full(b, base, REG_NONE, 0);
                }
                acc.regoff(b, ra, hi, sc != 0, plain);
                return 1;
            }
            if disp == 0 && sc != 0 && !hoisted {
                if ea_cache_reusable(b, m) != 0 {
                    acc.at(b, JTA, 0, plain);
                    return 1;
                }
                if ea_cache_has_base(b, m) != 0 {
                    a64_add_reg(b, 1, JTA, JTA, hi, sc);
                } else if plain != 0 {
                    a64_add_reg(b, 1, JTA, hb, hi, sc);
                    ea_cache_reset();
                    acc.regoff(b, JGB, JTA, false, plain);
                    return 1;
                } else {
                    a64_add_reg(b, 1, JTA, JGB, hb, 0);
                    a64_add_reg(b, 1, JTA, JTA, hi, sc);
                }
                ea_cache_set(b, m);
                acc.at(b, JTA, 0, plain);
                return 1;
            }
            if !scaled && !unscaled && far_disp_ok(disp) == 0 {
                return 0;
            }
            if ea_cache_reusable(b, m) == 0 {
                if hoisted {
                    a64_add_reg(b, 1, JTA, hreg, hi, sc);
                } else if ea_cache_has_base(b, m) != 0 {
                    a64_add_reg(b, 1, JTA, JTA, hi, sc);
                } else {
                    a64_add_reg(b, 1, JTA, JGB, hb, 0);
                    a64_add_reg(b, 1, JTA, JTA, hi, sc);
                }
            }
            if !scaled && !unscaled {
                fold_far_disp(b, JTA, disp);
                ea_cache_reset();
                acc.at(b, JTA, 0, plain);
                return 1;
            }
            ea_cache_set(b, m);
            acc.at(b, JTA, disp, plain);
            return 1;
        }
        if !scaled && !unscaled {
            // a displacement no access encodes ([rbp-0x140] in a big frame): folded into JTA, then the access at 0
            if far_disp_ok(disp) == 0 {
                return 0;
            }
            let src = if hoisted { hreg } else { JTA };
            if !hoisted {
                host_base(b);
            }
            fold_far_disp_from(b, JTA, src, disp);
            ea_cache_reset();
            acc.at(b, JTA, 0, plain);
            return 1;
        }
        let mut ra = JTA;
        if hoisted {
            ra = hreg;
        } else {
            host_base(b);
            ea_cache_set_full(b, base, REG_NONE, 0);
        }
        acc.at(b, ra, disp, plain);
    }
    1
}

// TODO(port): C macro ACC_AT = ( ra , d ) do { if ( vec ) { if ( store ) emit_v_st_at ( b , size , reg , ( ra ) , ( int32_t ) ( d ) , plain ) ; else emit_v_ld_at ( b , size , reg , ( ra ) , ( int32_t ) ( d ) , plain ) ; } else { if ( store ) emit_gpr_st_at ( b , size , reg , ( ra ) , ( int32_t ) ( d ) , plain ) ; else emit_gpr_ld_at ( b , size , reg , ( ra ) , ( int32_t ) ( d ) , plain ) ; } } while ( 0 ) (src/jit.c:6638)

// TODO(port): C macro ACC_REGOFF = ( ra , ri , sc ) do { if ( vec ) { if ( store ) emit_v_st_regoff ( b , size , reg , ( ra ) , ( ri ) , ( sc ) , plain ) ; else emit_v_ld_regoff ( b , size , reg , ( ra ) , ( ri ) , ( sc ) , plain ) ; } else { if ( store ) emit_gpr_st_regoff ( b , size , reg , ( ra ) , ( ri ) , ( sc ) , plain ) ; else emit_gpr_ld_regoff ( b , size , reg , ( ra ) , ( ri ) , ( sc ) , plain ) ; } } while ( 0 ) (src/jit.c:6640)

/// Port of C `g_cur_insns_fwd` (src/jit.c:6736): the instructions of the block being translated.
///
/// # Safety
///
/// Under the JIT lock.
pub unsafe fn g_cur_insns_fwd() -> *const X86Insn {
    G_CUR_INSNS.load(Relaxed)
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

/// C `static int g_cur_fpb` (src/jit.c:6743).
pub(super) static G_CUR_FPB: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_fcmp_self_vreg` (src/jit.c:6744).
pub(super) static G_FCMP_SELF_VREG: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_fcmp_self_idx` (src/jit.c:6745).
pub(super) static G_FCMP_SELF_IDX: AtomicI32 = AtomicI32::new(-1);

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

/// Port of C `wb_reg` (src/jit.c:6759): the register wine_base_ea settles a base into: x16 when the block gives it
/// to nothing else, so that rip-relative operands, which load their address into JTA, leave the settled base alone
/// (OCERZ_NO_WB_X16=1 keeps JTA).
pub(super) fn wb_reg() -> i32 {
    if G_WB_X16.load(Relaxed) != 0 { JMEMBASE2 } else { JTA }
}

/// Port of C `ea_cache_reset` (src/jit.c:6760).
pub(super) fn ea_cache_reset() {
    // SAFETY: the translator's caches, under the JIT lock.
    unsafe {
        (*G_EA_CACHE.get()).valid = 0;
        (*G_WB.get()).valid = 0;
    }
}

/// Port of C `a64_word_may_write_reg` (src/jit.c:6761): whether the instruction word `w` may write register `r`
/// (as destination, as a load pair's second, or as an exclusive's).
pub(super) fn a64_word_may_write_reg(w: u32, r: u32) -> i32 {
    let second = (w >> 10) & 0x1f == r;
    i32::from(
        w & 0x1f == r
            || (w & 0x3a00_0000 == 0x2800_0000 && w & 0x0040_0000 != 0 && second)
            || (w & 0x3f00_0000 == 0x0800_0000 && second),
    )
}

/// Port of C `a64_word_may_write_x15` (src/jit.c:6768).
pub(super) fn a64_word_may_write_x15(w: u32) -> i32 {
    a64_word_may_write_reg(w, 15)
}

/// Port of C `ea_cache_usable` (src/jit.c:6769): the address in JTA is still there (OCERZ_NO_EACACHE=1 never).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn ea_cache_usable(b: *const A64Buf) -> i32 {
    let dis = cached!(bool, getenv(c"OCERZ_NO_EACACHE").is_some());
    // SAFETY: per the contract; the words between `after` and `p` are ones already emitted.
    unsafe {
        let c = &*G_EA_CACHE.get();
        if dis || c.valid == 0 || G_CUR_INSNS.load(Relaxed).is_null() {
            return 0;
        }
        if c.seq != G_CALLOUT_SEQ.load(Relaxed) {
            return 0;
        }
        let p = (*b).p.cast_const();
        if c.after.is_null() || c.after > p {
            return 0;
        }
        let mut w = c.after;
        while w < p {
            if a64_word_may_write_x15(*w) != 0 {
                return 0;
            }
            w = w.add(1);
        }
    }
    1
}

/// Port of C `ea_cache_reusable` (src/jit.c:6780): JTA holds the address of this operand's base and index.
///
/// # Safety
///
/// As [`ea_cache_usable`]; `op` valid.
pub(super) unsafe fn ea_cache_reusable(b: *const A64Buf, op: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if ea_cache_usable(b) == 0 {
            return 0;
        }
        let (c, o) = (&*G_EA_CACHE.get(), &*op);
        i32::from(c.base == u32::from(o.base) && c.index == u32::from(o.index) && c.scale == i32::from(o.scale & 3))
    }
}

/// Port of C `ea_cache_has_base` (src/jit.c:6786): JTA holds the address of this operand's base alone.
///
/// # Safety
///
/// As [`ea_cache_reusable`].
pub(super) unsafe fn ea_cache_has_base(b: *const A64Buf, op: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if ea_cache_usable(b) == 0 {
            return 0;
        }
        let (c, o) = (&*G_EA_CACHE.get(), &*op);
        let none = crate::cpu::REG_NONE;
        i32::from(c.base == u32::from(o.base) && u32::from(o.base) != none && c.index == none)
    }
}

/// Port of C `ea_cache_set_full` (src/jit.c:6791).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn ea_cache_set_full(b: *const A64Buf, base: u32, index: u32, scale: i32) {
    // SAFETY: per the contract.
    unsafe {
        *G_EA_CACHE.get() = GEaCacheT {
            valid: 1,
            base,
            index,
            scale: scale & 3,
            seq: G_CALLOUT_SEQ.load(Relaxed),
            after: (*b).p,
        };
    }
}

/// Port of C `ea_cache_set` (src/jit.c:6796).
///
/// # Safety
///
/// As [`ea_cache_set_full`]; `op` valid.
pub(super) unsafe fn ea_cache_set(b: *const A64Buf, op: *const X86Operand) {
    // SAFETY: per the contract.
    unsafe {
        let o = &*op;
        ea_cache_set_full(b, u32::from(o.base), u32::from(o.index), i32::from(o.scale & 3));
    }
}

/// Port of C `ea_cache_step` (src/jit.c:6797): the cached addresses dropped when the instruction (or the one fused
/// before it) writes a register they were formed from.
///
/// # Safety
///
/// `in_` valid, `prev` null or valid; under the JIT lock.
pub(super) unsafe fn ea_cache_step(in_: *const X86Insn, prev: *const X86Insn) {
    let none = crate::cpu::REG_NONE;
    // SAFETY: per the contract.
    unsafe {
        let writes = |r: u32| insn_may_write_gpr(in_, r) != 0 || (!prev.is_null() && insn_may_write_gpr(prev, r) != 0);
        let wb = &mut *G_WB.get();
        if wb.valid != 0 && writes(wb.base) {
            wb.valid = 0;
        }
        let c = &mut *G_EA_CACHE.get();
        if c.valid == 0 {
            return;
        }
        if (c.base != none && writes(c.base)) || (c.index != none && writes(c.index)) {
            c.valid = 0;
        }
    }
}

/// C `WB_HIGH` (src/jit.c:6831).
pub(super) const WB_HIGH: i32 = 3;

/// C `WB_LOW` (src/jit.c:6832).
pub(super) const WB_LOW: i32 = 4;

/// C `WA_AH` (src/jit.c:6833).
pub(super) const WA_AH: i32 = 5;

/// Port of C `insn_is_afp_fp` (src/jit.c:6844): SSE arithmetic whose NaN results need FPCR.AH when emitted bare.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn insn_is_afp_fp(in_: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let op = u32::from(unsafe { (*in_).op });
    i32::from(
        matches!(
            op,
            OP_ADDSS
                | OP_SUBSS
                | OP_MULSS
                | OP_DIVSS
                | OP_MAXSS
                | OP_MINSS
                | OP_SQRTSS
                | OP_ADDSD
                | OP_SUBSD
                | OP_MULSD
                | OP_DIVSD
                | OP_MAXSD
                | OP_MINSD
                | OP_SQRTSD
                | OP_ADDPS
                | OP_SUBPS
                | OP_MULPS
                | OP_DIVPS
                | OP_MAXPS
                | OP_MINPS
                | OP_SQRTPS
                | OP_ADDPD
                | OP_SUBPD
                | OP_MULPD
                | OP_DIVPD
                | OP_MAXPD
                | OP_MINPD
                | OP_SQRTPD
                | OP_RCPSS
                | OP_RCPPS
                | OP_RSQRTSS
                | OP_RSQRTPS
                | OP_HADDPS
                | OP_HADDPD
                | OP_HSUBPS
                | OP_HSUBPD
                | OP_ADDSUBPS
                | OP_ADDSUBPD
        ) || (OP_VFMA_FIRST..=OP_VFMA_LAST).contains(&op),
    )
}

/// Port of C `blk_wants_ah` (src/jit.c:6863).
///
/// # Safety
///
/// `insns` holds `n` instructions.
pub(super) unsafe fn blk_wants_ah(insns: *const X86Insn, n: i32) -> i32 {
    // SAFETY: per the contract.
    i32::from((0..n as usize).any(|i| unsafe { insn_is_afp_fp(insns.add(i)) } != 0))
}

/// Port of C `emit_ah_check` (src/jit.c:6870): a block whose SSE arithmetic is emitted bare reads FPCR at its body
/// entry and sets AH in an arm when it finds it clear (the native bridge leaves it clear).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_ah_check(b: *mut A64Buf) {
    let t = JT0 as u32;
    // SAFETY: per the contract.
    unsafe {
        a64_emit32(b, 0xd53b_4400 | t); // mrs x9, fpcr
        let n = G_N_GARM.load(Relaxed);
        if (n as u64) < GUARD_ARMS_MAX {
            let arm = &mut (*G_GARM.get())[n as usize];
            arm.site = a64_label(b);
            a64_emit32(b, 0x3608_0000 | t); // tbz w9, #1, arm
            arm.back = a64_label(b);
            arm.reg = JT0;
            arm.src = JT0;
            arm.idx = 0;
            arm.kind = WA_AH;
            G_N_GARM.store(n + 1, Relaxed);
            return;
        }
        a64_emit32(b, 0x3708_0000 | (4 << 5) | t); // tbnz w9, #1, +16
        a64_try_orr_imm(b, 1, JT0, JT0, 2);
        a64_emit32(b, 0xd51b_4400 | t); // msr fpcr, x9
        a64_emit32(b, 0xd503_3fdf); // isb
    }
}

/// Port of C `wine_base_min_disp` (src/jit.c:6896): the least negative displacement (down to -256) off greg from
/// instruction `from` until the block writes greg, or 0.  The side is decided by the base plus that: a
/// one-past-the-end pointer of an array ending at 12 GB, walked backwards, is above 12 GB while every element it
/// reaches is below.
pub(super) fn wine_base_min_disp(greg: u32, from: i32) -> i32 {
    if from < 0 || from >= G_CUR_INSNS_N.load(Relaxed) || wtab_reg(greg) == 0 {
        return 0;
    }
    // SAFETY: the tables, under the JIT lock; wtab_reg built greg's.
    i32::from(unsafe { (*G_WTAB_MD.get())[greg as usize][from as usize] })
}

/// Port of C `wine_base_expects_high` (src/jit.c:6902): 1 or 0 for the side greg was on at translation, -1 when the
/// block has written it since.
pub(super) fn wine_base_expects_high(greg: u32) -> i32 {
    let cpu = G_XLAT_CPU.load(Relaxed);
    if cpu.is_null() || G_CUR_INSNS.load(Relaxed).is_null() || G_CUR_INSN_IDX.load(Relaxed) < 0 || greg > 15 {
        return -1;
    }
    if wtab_unwritten(greg) == 0 {
        return -1;
    }
    // SAFETY: the translating thread's CPU state.
    i32::from(unsafe { (*cpu).gpr[greg as usize] } >= crate::mem::LOW_LIMIT)
}

/// Port of C `wine_base_ea` (src/jit.c:6908): the Wine layout's guard settled on a base register instead of on each
/// address.  An operand base+disp, no index, is guarded by the side of 12 GB its base is on: the base's host address
/// goes to JTA and the access carries the displacement, and a later operand on the same base, while the block has
/// written neither and called nothing out, is that access alone (OCERZ_NO_WINE_BASE=1 turns it off).  A base the
/// block has not written yet has the side it was on at translation laid out inline and the other in an arm; one it
/// has written is an orr, the compare and a csel.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` null or the instruction being translated, `op` valid, the outputs writable;
/// under the JIT lock.
pub(super) unsafe fn wine_base_ea(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    unscaled_ok: i32,
    disp_out: *mut i32,
    reg_out: *mut i32,
) -> i32 {
    use crate::cpu::{REG_NONE, RSP};
    let dis = cached!(bool, getenv(c"OCERZ_NO_WINE_BASE").is_some());
    let insns = G_CUR_INSNS.load(Relaxed);
    if dis
        || wlim_on() == 0
        || G_LOW_TOP.load(Relaxed) != 0
        || G_ALIGN_GUARD.load(Relaxed) != 0
        || G_PIN_CLASS.load(Relaxed) != 3
        || insns.is_null()
        || insn.is_null()
    {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let o = &*op;
        let x = &*insn;
        if u32::from(o.kind) != crate::decode::OPK_MEM
            || o.riprel != 0
            || u32::from(x.seg) != crate::cpu::SEG_NONE
            || x.addrsize != 8
        {
            return 0;
        }
        let base = u32::from(o.base);
        if base == REG_NONE || base > 15 || u32::from(o.index) != REG_NONE || base == RSP {
            return 0;
        }
        if val_slot(base) < 0 {
            return 0;
        }
        let d = o.disp;
        let simm9 = disp64_near(d);
        let scaled = size > 0 && disp64_scaled(d, size);
        let plain = mem_plain_access_ok(op) != 0;
        // A caller that takes only a scaled offset (unscaled_ok 0) gets one; otherwise one access must encode it.
        let fits = if unscaled_ok == 0 {
            scaled
        } else if plain {
            scaled || simm9
        } else {
            simm9
        };
        if !fits {
            return 0;
        }
        let hb = pin_hreg(val_slot(base));
        let wr = wb_reg();
        let idx = G_CUR_INSN_IDX.load(Relaxed);
        // Reused only for the instruction being translated, in the same buffer, with nothing since that writes the
        // settled register or calls, and no instruction from the settling one on that writes the base: fused
        // instructions are translated together, so this does not rely on ea_cache_step seeing each one.
        let cur = idx >= 0 && core::ptr::eq(insns.add(idx as usize), insn);
        let wb = *G_WB.get();
        let start = (*b).start.cast_const();
        let p = (*b).p.cast_const();
        let seq = G_CALLOUT_SEQ.load(Relaxed);
        let mut reuse = cur
            && wb.valid != 0
            && wb.base == base
            && wb.reg == wr
            && wb.seq == seq
            && wb.start == start
            && !wb.after.is_null()
            && wb.after <= p
            && wb.idx <= idx
            && d >= i64::from(wb.min);
        if reuse {
            reuse = words_keep_reg(wb.after, p, wr);
        }
        if reuse && (wtab_reg(base) == 0 || i32::from((*G_WTAB_WR.get())[base as usize][wb.idx as usize]) < idx) {
            reuse = false;
        }
        if reuse && wb.spec != 0 && lowspec_insn(insn) == 0 {
            reuse = false;
        }
        let low_base = crate::mem::LOW_BASE.load(Relaxed);
        // What was just settled into `wr`.
        let settle = |min: i32, spec: i32| {
            if wr == JTA {
                (*G_EA_CACHE.get()).valid = 0;
            }
            *G_WB.get() = GWbT {
                valid: i32::from(cur),
                idx,
                spec,
                reg: wr,
                base,
                min,
                seq,
                start,
                after: (*b).p,
            };
        };
        if !reuse && lowspec_insn(insn) != 0 && a64_try_orr_imm(b, 1, wr, hb, low_base) != 0 {
            G_BLK_LOWSPEC.store(1, Relaxed);
            G_LS_MADE.fetch_add(1, Relaxed);
            settle(i32::MIN, 1);
        } else if !reuse {
            if env_set!(c"OCERZ_WLIM_CHECK") {
                a64_mov_imm64(b, JTT, crate::mem::LOW_LIMIT);
                a64_subs_reg(b, 1, A64_ZR as i32, JTT, WLIM, 0);
                let ok = a64_label(b);
                a64_bcond(b, A64_EQ as i32, 0);
                a64_emit32(b, 0xd420_0000 | (0x77 << 5));
                a64_patch_bcond(ok, a64_label(b));
            }
            let mut high = wine_base_expects_high(base);
            let mut mn = if cur { wine_base_min_disp(base, idx) } else { 0 };
            if d < i64::from(mn) {
                mn = d as i32;
            }
            let mut side = hb;
            if mn < 0 {
                a64_sub_imm(b, 1, JTT, hb, mn.wrapping_neg() as u32);
                side = JTT;
            }
            let cpu = G_XLAT_CPU.load(Relaxed);
            if high >= 0
                && !cpu.is_null()
                && (*cpu).gpr[base as usize].wrapping_add(i64::from(mn) as u64) < crate::mem::LOW_LIMIT
            {
                high = 0;
            }
            let n = G_N_GARM.load(Relaxed);
            if high >= 0 && (n as u64) < GUARD_ARMS_MAX {
                if high != 0 {
                    a64_mov_reg(b, 1, wr, hb);
                } else {
                    a64_try_orr_imm(b, 1, wr, hb, low_base);
                }
                a64_subs_reg(b, 1, A64_ZR as i32, side, WLIM, 0);
                let arm = &mut (*G_GARM.get())[n as usize];
                arm.site = a64_label(b);
                a64_bcond(b, if high != 0 { A64_CC } else { A64_CS } as i32, 0);
                arm.back = a64_label(b);
                arm.reg = wr;
                arm.src = hb;
                arm.idx = idx;
                arm.kind = if high != 0 { WB_HIGH } else { WB_LOW };
                G_N_GARM.store(n + 1, Relaxed);
            } else {
                a64_try_orr_imm(b, 1, wr, hb, low_base);
                a64_subs_reg(b, 1, A64_ZR as i32, side, WLIM, 0);
                a64_csel(b, 1, wr, hb, wr, A64_CS as i32);
            }
            settle(mn, 0);
        }
        *disp_out = d as i32;
        *reg_out = wr;
    }
    1
}

/// Port of C `emit_mem_ea_plain` (src/jit.c:6993).
///
/// # Safety
///
/// As [`emit_mem_ea_plain_ex`].
pub(super) unsafe fn emit_mem_ea_plain(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    ra_out: *mut i32,
    disp_out: *mut u32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe { emit_mem_ea_plain_ex(b, insn, op, size, ra_out, disp_out, 0) }
}

/// Port of C `emit_mem_ea_plain_ex` (src/jit.c:6998): an operand's address as a base register and an offset one
/// load or store encodes, without the commpage guard; 0 when only the guarded path will do.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `op` the instruction being translated, the outputs writable; under the
/// JIT lock.
pub(super) unsafe fn emit_mem_ea_plain_ex(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    ra_out: *mut i32,
    disp_out: *mut u32,
    unscaled_ok: i32,
) -> i32 {
    use crate::cpu::{REG_NONE, RSP};
    let answer = |ra: i32, disp: i64| {
        // SAFETY: the caller's outputs.
        unsafe {
            *ra_out = ra;
            *disp_out = disp as u32;
        }
        1
    };
    // An address left in JTA that no operand may take over.
    let loose_jta = || {
        ea_cache_reset();
        answer(JTA, 0)
    };
    let encodable = |d: i64| disp64_scaled(d, size) || (unscaled_ok != 0 && disp64_near(d));
    // SAFETY: per the contract.
    unsafe {
        let mut sbase = 0;
        if lowstack_disp_ea(b, insn, op, size, unscaled_ok, &raw mut sbase) != 0 {
            return answer(sbase, (*op).disp);
        }
        if !env_set!(c"OCERZ_NO_HOIST_DISP") {
            let d = (*op).disp;
            let lhr = low_hoist_reg(insn, op);
            let ls = if lhr < 0 { llh_slot(insn, op) } else { -1 };
            if lhr >= 0 && encodable(d) {
                return answer(lhr, d);
            }
            // An indexed operand of the loop hoist: JTA = base + index << scale, which the next one on the pair
            // takes over.
            if ls >= 0 && encodable(d) {
                if ea_cache_reusable(b, op) == 0 {
                    let hi = pin_hreg(pin_slot(llh_other(op, ls)));
                    a64_add_reg(b, 1, JTA, LLH_HREG[ls as usize], hi, i32::from((*op).scale & 3));
                }
                ea_cache_set(b, op);
                return answer(JTA, d);
            }
        }
        let (mut wd, mut wbr) = (0i32, 0i32);
        if wine_base_ea(b, insn, op, size, unscaled_ok, &raw mut wd, &raw mut wbr) != 0 {
            return answer(wbr, i64::from(wd));
        }
        if mem_fast_forms_ok() == 0 {
            return 0;
        }
        let x = &*insn;
        if u32::from(x.seg) != crate::cpu::SEG_NONE || x.addrsize != 8 {
            return 0;
        }
        let ptr_rsp = rsp_is_ptr() != 0;
        if ptr_rsp && u32::from((*op).index) == RSP {
            return 0;
        }
        if ptr_rsp && u32::from((*op).base) == RSP {
            if u32::from((*op).index) != REG_NONE || (*op).riprel != 0 || pin_slot(RSP) < 0 {
                return 0;
            }
            let sd = (*op).disp;
            if !encodable(sd) {
                return 0;
            }
            return answer(pin_hreg(pin_slot(RSP)), sd);
        }
        let guest_base = crate::mem::GUEST_BASE.load(Relaxed);
        if (*op).riprel != 0 {
            emit_rip_const(b, ((*op).disp as u64).wrapping_add(guest_base));
            return loose_jta();
        }
        if u32::from((*op).base) != REG_NONE && pin_slot(u32::from((*op).base)) < 0 {
            return 0;
        }
        if u32::from((*op).index) != REG_NONE && pin_slot(u32::from((*op).index)) < 0 {
            return 0;
        }
        let mut mview: X86Operand = core::mem::zeroed();
        let op = mem_hoist_view(op, &raw mut mview);
        let o = &*op;
        let (base, index) = (u32::from(o.base), u32::from(o.index));
        let sc = i32::from(o.scale & 3);
        let disp = o.disp;
        let fits = encodable(disp);
        let mut have = false;
        let hreg = if base != REG_NONE { hoist_reg_for(base) } else { -1 };
        if fits && (base != REG_NONE || index != REG_NONE) && ea_cache_reusable(b, op) != 0 {
            return answer(JTA, disp);
        }
        let aux_index = G_MEM_HOIST_AUX_INDEX.load(Relaxed);
        if hreg == JMEMBASE
            && aux_index >= 0
            && index != REG_NONE
            && index == aux_index as u32
            && sc == G_MEM_HOIST_AUX_SCALE.load(Relaxed)
        {
            if fits {
                return answer(JMEMAUX, disp);
            }
            emit_disp64_addr(b, JTA, JMEMAUX, disp);
            return loose_jta();
        }
        // The address is in JTA: the displacement goes in the access, or is folded in.
        let finish = |b: *mut A64Buf| {
            if fits {
                return answer(JTA, disp);
            }
            emit_disp64_addr(b, JTA, JTA, disp);
            loose_jta()
        };
        if hreg >= 0 {
            if index == REG_NONE {
                if fits {
                    return answer(hreg, disp);
                }
                emit_disp64_addr(b, JTA, hreg, disp);
                return loose_jta();
            }
            a64_add_reg(b, 1, JTA, hreg, pin_hreg(pin_slot(index)), sc);
            have = true;
        } else if base != REG_NONE {
            if index != REG_NONE && ea_cache_has_base(b, op) != 0 {
                a64_add_reg(b, 1, JTA, JTA, pin_hreg(pin_slot(index)), sc);
                ea_cache_set(b, op);
                return finish(b);
            }
            if ea_cache_has_base(b, op) == 0 {
                a64_add_reg(b, 1, JTA, JGB, pin_hreg(pin_slot(base)), 0);
            }
            ea_cache_set_full(b, base, REG_NONE, 0);
            have = true;
        }
        if index != REG_NONE && !(have && hreg >= 0) {
            a64_add_reg(b, 1, JTA, if have { JTA } else { JGB }, pin_hreg(pin_slot(index)), sc);
            have = true;
        }
        if !have {
            if fits {
                return answer(JGB, disp);
            }
            a64_mov_imm64(b, JTA, (disp as u64).wrapping_add(guest_base));
            return loose_jta();
        }
        ea_cache_set(b, op);
        finish(b)
    }
}

/// Port of C `emit_mem_load_plain` (src/jit.c:7120): a load of `size` bytes of `op` into `rd` without the commpage
/// guard; 0 when only the guarded path will do.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `op` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_mem_load_plain(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    rd: i32,
) -> i32 {
    use crate::cpu::{REG_NONE, RSP};
    // SAFETY: per the contract.
    unsafe {
        let plain = mem_plain_access_ok(op);
        let mut mview: X86Operand = core::mem::zeroed();
        let op = mem_hoist_view(op, &raw mut mview);
        let o = &*op;
        let x = &*insn;
        let (base, index) = (u32::from(o.base), u32::from(o.index));
        let aux_disp_ok = o.disp != 0
            && G_PIN_CLASS.load(Relaxed) != 2
            && G_MEM_HOIST_AUX_INDEX.load(Relaxed) < 0
            && o.disp == i64::from(G_MEM_HOIST_AUX_DISP.load(Relaxed))
            && base != REG_NONE
            && hoist_reg_for(base) == JMEMBASE;
        if mem_fast_forms_ok() != 0
            && u32::from(x.seg) == crate::cpu::SEG_NONE
            && x.addrsize == 8
            && o.riprel == 0
            && base != REG_NONE
            && index != REG_NONE
            && (o.disp == 0 || aux_disp_ok)
            && pin_slot(base) >= 0
            && pin_slot(index) >= 0
            && !(rsp_is_ptr() != 0 && (base == RSP || index == RSP))
        {
            let sc = i32::from(o.scale & 3);
            let want = size_shift(size, 1);
            let hi = pin_hreg(pin_slot(index));
            if aux_disp_ok {
                if sc == 0 || sc == want {
                    emit_gpr_ld_regoff(b, size, rd, JMEMAUX, hi, i32::from(sc != 0), plain);
                    return 1;
                }
            } else {
                if sc == 0 || sc == want {
                    let mut hb = hoist_reg_for(base);
                    if hb < 0 {
                        hb = JTA;
                        if ea_cache_has_base(b, op) == 0 {
                            a64_add_reg(b, 1, JTA, JGB, pin_hreg(pin_slot(base)), 0);
                        }
                        ea_cache_set_full(b, base, REG_NONE, 0);
                    }
                    emit_gpr_ld_regoff(b, size, rd, hb, hi, i32::from(sc != 0), plain);
                    return 1;
                }
                let nogea = cached!(bool, getenv(c"OCERZ_NO_GEAFORM").is_some());
                if !nogea
                    && plain != 0
                    && hoist_reg_for(base) < 0
                    && ea_cache_has_base(b, op) == 0
                    && ea_cache_reusable(b, op) == 0
                {
                    a64_add_reg(b, 1, JTA, pin_hreg(pin_slot(base)), hi, sc);
                    ea_cache_reset();
                    a64_ldr_regoff(b, size, rd, JGB, JTA, 0);
                    return 1;
                }
            }
        }
        let (mut ra, mut disp) = (0i32, 0u32);
        if emit_mem_ea_plain_ex(b, insn, op, size, &raw mut ra, &raw mut disp, 1) == 0 {
            return 0;
        }
        emit_gpr_ld_at(b, size, rd, ra, disp as i32, plain);
    }
    1
}

/// Port of C `emit_mov_mem` (src/jit.c:7164): mov to or from memory.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites` and `n_exits` the block's
/// exit list; under the JIT lock.
pub(super) unsafe fn emit_mov_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OPK_IMM, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dsize, ssize) = (i32::from(d.size), i32::from(s.size));
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));

        if dk == OPK_MEM && sk == OPK_IMM {
            let size = dsize;
            if !matches!(size, 1 | 2 | 4 | 8) {
                return 0;
            }
            if mem_native_store_ok() == 0 {
                return 0;
            }
            let mut v = crate::flags::sext(s.imm, ssize) as u64;
            if size < 8 {
                v &= (1u64 << (size * 8)) - 1;
            }
            let mut rv = A64_ZR as i32;
            if v != 0 {
                a64_mov_imm64(b, JT1, v);
                rv = JT1;
            }
            if emit_hoisted_mem_access(b, insn, d, size, rv, 1) != 0 {
                return 1;
            }
            if emit_plain_mem_fast(b, insn, d, size, rv, 1, 0) != 0 {
                return 1;
            }
            if emit_mem_ea(b, insn, d, JTA) == 0 {
                return 0;
            }
            let skip = emit_guarded_base(b, insn, exit_sites, n_exits);
            emit_guest_store_ordered(b, size, rv, JTA, JTU);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
        // A store of ah, ch, dh or bh takes bits 8-15 of the register into a scratch one after the address is
        // formed and checked, then stores the byte (OCERZ_NO_HIGH8_STORE=1 interprets it).
        if dk == OPK_MEM && sk == OPK_REG && s.high8 != 0 && ssize == 1 && !env_set!(c"OCERZ_NO_HIGH8_STORE") {
            if mem_native_store_ok() == 0 {
                return 0;
            }
            if emit_mem_ea(b, insn, d, JTA) == 0 {
                return 0;
            }
            let skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
            let ss = pin_slot(sreg);
            if ss >= 0 {
                a64_ubfx(b, 0, JT1, pin_hreg(ss), 8, 8);
            } else {
                emit_gpr_rd(b, 0, JT1, sreg);
                a64_ubfx(b, 0, JT1, JT1, 8, 8);
            }
            emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
            emit_guest_store_ordered(b, 1, JT1, JTA, JTU);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
        if dk == OPK_MEM && sk == OPK_REG {
            if s.high8 != 0 || !matches!(ssize, 1 | 2 | 4 | 8) {
                return 0;
            }
            if mem_native_store_ok() == 0 {
                return 0;
            }
            let ss = val_slot(sreg);
            let rv = if ss >= 0 { pin_hreg(ss) } else { JT1 };
            if ss >= 0 && emit_hoisted_mem_access(b, insn, d, ssize, rv, 1) != 0 {
                return 1;
            }
            if ss >= 0 && emit_plain_mem_fast(b, insn, d, ssize, rv, 1, 0) != 0 {
                return 1;
            }
            if emit_mem_ea(b, insn, d, JTA) == 0 {
                return 0;
            }
            let skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
            if ss < 0 {
                emit_gpr_rd(b, i32::from(ssize == 8), JT1, sreg);
            }
            emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
            emit_guest_store_ordered(b, ssize, rv, JTA, JTU);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
        if dk == OPK_REG && sk == OPK_MEM && (dsize == 1 || dsize == 2) && d.high8 == 0 {
            let ds = pin_slot(dreg);
            if ds < 0 || (rsp_is_ptr() != 0 && dreg == RSP) {
                return 0;
            }
            if emit_mem_load_plain(b, insn, s, dsize, JT1) == 0 {
                if emit_mem_ea(b, insn, s, JTA) == 0 {
                    return 0;
                }
                let skip = emit_guarded_base(b, insn, exit_sites, n_exits);
                emit_guest_load_ordered(b, dsize, JT1, JTA, JTU);
                patch_guard_skip(skip, a64_label(b));
            }
            a64_bfi(b, 1, pin_hreg(ds), JT1, 0, dsize * 8);
            return 1;
        }
        if dk == OPK_REG && sk == OPK_MEM {
            if d.high8 != 0 || (dsize != 4 && dsize != 8) {
                return 0;
            }
            let mut ds = pin_slot(dreg);
            // A value loaded into rsp goes in through emit_gpr_wr when its register is not the plain guest value.
            if rsp_is_ptr() != 0 && dreg == RSP && jgb_zero() == 0 {
                ds = -1;
            }
            let rd = if ds >= 0 { pin_hreg(ds) } else { JT1 };
            if emit_hoisted_mem_access(b, insn, s, dsize, rd, 0) != 0 {
                return 1;
            }
            if ds >= 0 && emit_plain_mem_fast(b, insn, s, dsize, rd, 0, 0) != 0 {
                return 1;
            }
            if emit_mem_ea(b, insn, s, JTA) == 0 {
                return 0;
            }
            let skip = emit_guarded_base(b, insn, exit_sites, n_exits);
            emit_guest_load_ordered(b, dsize, rd, JTA, JTU);
            if ds < 0 {
                emit_gpr_wr(b, JT1, dreg);
            }
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `emit_movx` (src/jit.c:7278): movzx and movsx of a byte or word (OCERZ_NO_INLINE_SUBWORD=1
/// interprets them).
///
/// # Safety
///
/// As [`emit_mov_mem`].
pub(super) unsafe fn emit_movx(
    b: *mut A64Buf,
    insn: *const X86Insn,
    is_signed: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OPK_MEM, OPK_REG};
    if cached!(bool, getenv(c"OCERZ_NO_INLINE_SUBWORD").is_some()) {
        return 0;
    }
    let is_signed = is_signed != 0;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if s.size != 1 && s.size != 2 {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let size = i32::from(s.size);
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        if u32::from(s.kind) == OPK_REG {
            if s.high8 != 0 {
                if env_set!(c"OCERZ_NO_HIGH8_ARITH") {
                    return 0;
                }
                emit_gpr_rd(b, 1, JT1, sreg);
                if is_signed {
                    a64_sbfx(b, sf, JT1, JT1, 8, 8);
                } else {
                    a64_ubfx(b, sf, JT1, JT1, 8, 8);
                }
                emit_gpr_wr(b, JT1, dreg);
                return 1;
            }
            if pin_slot(dreg) >= 0 && pin_slot(sreg) >= 0 && !(rsp_is_ptr() != 0 && (dreg == RSP || sreg == RSP)) {
                let rd = pin_hreg(pin_slot(dreg));
                let rs = pin_hreg(pin_slot(sreg));
                emit_extend(b, is_signed, size, sf, rd, rs);
                return 1;
            }
            emit_gpr_rd(b, 1, JT1, sreg);
            emit_extend(b, is_signed, size, sf, JT1, JT1);
            emit_gpr_wr(b, JT1, dreg);
            return 1;
        }
        if u32::from(s.kind) == OPK_MEM {
            let mut ds = pin_slot(dreg);
            if rsp_is_ptr() != 0 && dreg == RSP {
                ds = -1;
            }
            if ds >= 0 {
                let (mut ra, mut disp) = (0i32, 0u32);
                if !is_signed && emit_mem_load_plain(b, insn, s, size, pin_hreg(ds)) != 0 {
                    return 1;
                }
                if is_signed && emit_mem_ea_plain(b, insn, s, size, &raw mut ra, &raw mut disp) != 0 {
                    if mem_plain_access_ok(s) == 0 {
                        emit_gpr_lds_at(b, size, sf, pin_hreg(ds), ra, disp as i32);
                    } else if size == 1 {
                        a64_ldrsb(b, sf, pin_hreg(ds), ra, disp);
                    } else {
                        a64_ldrsh(b, sf, pin_hreg(ds), ra, disp);
                    }
                    return 1;
                }
            }
            if emit_mem_ea(b, insn, s, JTA) == 0 {
                return 0;
            }
            let skip = emit_guarded_base(b, insn, exit_sites, n_exits);
            // A pinned destination takes the load, or the extension, itself: the address is already in JTA.
            let rd = if ds >= 0 { pin_hreg(ds) } else { JT1 };
            emit_guest_load_ordered(b, size, if is_signed { JT1 } else { rd }, JTA, JTU);
            if is_signed {
                emit_extend(b, true, size, sf, rd, JT1);
            }
            if ds < 0 {
                emit_gpr_wr(b, JT1, dreg);
            }
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `stack_inline_enabled` (src/jit.c:7355).
pub(super) fn stack_inline_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_INLINE_STACK").is_none()))
}

/// Port of C `m32_stack_low` (src/jit.c:7363).
pub(super) fn m32_stack_low() -> i32 {
    i32::from(crate::mem::LOW_BASE.load(Relaxed) != 0 && low_guard_fast_ok() != 0)
}

/// Port of C `m32_lowreg_ok` (src/jit.c:7375): in the Wine layout x0 carries nothing a 32-bit block needs, so it
/// keeps low_base there and a 32-bit stack slot is one register-offset access (OCERZ_NO_M32_LOWREG=1 goes back to
/// the orr).
pub(super) fn m32_lowreg_ok() -> i32 {
    i32::from(
        G_XLAT_MODE32.load(Relaxed) != 0
            && crate::mem::LOW_BASE.load(Relaxed) != 0
            && crate::mem::GUEST_BASE.load(Relaxed) == 0
            && jgb_usable() == 0
            && low_guard_fast_ok() != 0
            && !env_set!(c"OCERZ_NO_M32_LOWREG"),
    )
}

/// Port of C `m32_stack_base_ok` (src/jit.c:7381).
pub(super) fn m32_stack_base_ok() -> i32 {
    if stack_inline_enabled() == 0
        || G_PIN_CLASS.load(Relaxed) == 2
        || pin_slot(crate::cpu::RSP) < 0
        || stack_plain_access_ok() == 0
    {
        return 0;
    }
    if m32_stack_low() != 0 {
        return 1;
    }
    i32::from(jgb_usable() != 0 && mem_guard_needed() == 0 && stack_guard_needed() == 0)
}

/// Port of C `m32_stack_st` (src/jit.c:7390): a store to the 32-bit stack slot at `wa`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn m32_stack_st(b: *mut A64Buf, rv: i32, wa: i32) {
    // SAFETY: per the contract.
    unsafe {
        if m32_stack_low() == 0 || G_M32LOW.load(Relaxed) != 0 {
            a64_str_regoff_uxtw(b, 4, rv, JGB, wa);
            return;
        }
        a64_mov_reg(b, 0, JTU, wa);
        a64_try_orr_imm(b, 1, JTU, JTU, crate::mem::LOW_BASE.load(Relaxed));
        a64_str(b, 4, rv, JTU, 0);
    }
}

/// Port of C `m32_stack_ld` (src/jit.c:7401): a load from the 32-bit stack slot at `wa`.
///
/// # Safety
///
/// As [`m32_stack_st`].
pub(super) unsafe fn m32_stack_ld(b: *mut A64Buf, rd: i32, wa: i32) {
    // SAFETY: per the contract.
    unsafe {
        if m32_stack_low() == 0 || G_M32LOW.load(Relaxed) != 0 {
            a64_ldr_regoff_uxtw(b, 4, rd, JGB, wa);
            return;
        }
        a64_mov_reg(b, 0, JTU, wa);
        a64_try_orr_imm(b, 1, JTU, JTU, crate::mem::LOW_BASE.load(Relaxed));
        a64_ldr(b, 4, rd, JTU, 0);
    }
}

/// Port of C `m32_stack_ok` (src/jit.c:7412).
///
/// # Safety
///
/// `insn` valid.
pub(super) unsafe fn m32_stack_ok(insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    let seg = u32::from(unsafe { (*insn).seg });
    i32::from(seg == crate::cpu::SEG_NONE && m32_stack_base_ok() != 0)
}

/// Port of C `emit_push_pop32` (src/jit.c:7417): push and pop of 32-bit code.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_push_pop32(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::decode::{OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let o = &x.ops[0];
        if m32_opsize(x) != 4 || m32_stack_ok(insn) == 0 {
            return 0;
        }
        let hs = pin_hreg(pin_slot(crate::cpu::RSP));
        let (kind, reg) = (u32::from(o.kind), u32::from(o.reg));

        if u32::from(x.op) == crate::decode::OP_PUSH {
            if mem_native_store_ok() == 0 {
                return 0;
            }
            let rv = if kind == OPK_REG {
                if o.high8 != 0 || o.size != 4 {
                    return 0;
                }
                let vs = pin_slot(reg);
                if vs >= 0 {
                    pin_hreg(vs)
                } else {
                    emit_gpr_rd(b, 0, JT1, reg);
                    JT1
                }
            } else if kind == OPK_IMM {
                a64_mov_imm64(b, JT1, u64::from(o.imm as u32));
                JT1
            } else {
                return 0;
            };
            a64_sub_imm(b, 0, JTA, hs, 4);
            m32_stack_st(b, rv, JTA);
            a64_mov_reg(b, 0, hs, JTA);
            return 1;
        }

        if u32::from(x.op) == crate::decode::OP_POP {
            if kind != OPK_REG || o.high8 != 0 || o.size != 4 {
                return 0;
            }
            if reg == crate::cpu::RSP {
                m32_stack_ld(b, hs, hs);
                return 1;
            }
            let ds = pin_slot(reg);
            let rd = if ds >= 0 { pin_hreg(ds) } else { JT1 };
            m32_stack_ld(b, rd, hs);
            a64_add_imm(b, 0, hs, hs, 4);
            if ds < 0 {
                emit_gpr_wr(b, JT1, reg);
            }
            return 1;
        }
    }
    0
}

/// Port of C `emit_push_pop_mem32` (src/jit.c:7468): push and pop of a memory operand in 32-bit code.
///
/// # Safety
///
/// As [`emit_mov_mem`].
pub(super) unsafe fn emit_push_pop_mem32(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    let rsp = crate::cpu::RSP;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let m = &x.ops[0];
        if m32_opsize(x) != 4 || m.size != 4 {
            return 0;
        }
        if m32_stack_base_ok() == 0 || mem_native_store_ok() == 0 {
            return 0;
        }
        let op = u32::from(x.op);
        if op == crate::decode::OP_POP && (u32::from(m.base) == rsp || u32::from(m.index) == rsp) {
            return 0;
        }
        let hs = pin_hreg(pin_slot(rsp));
        if emit_mem_ea(b, insn, m, JTA) == 0 {
            return 0;
        }
        emit_guarded_base(b, insn, exit_sites, n_exits);
        if op == crate::decode::OP_PUSH {
            emit_guest_load_ordered(b, 4, JT1, JTA, JTU);
            a64_sub_imm(b, 0, JTA, hs, 4);
            m32_stack_st(b, JT1, JTA);
            a64_mov_reg(b, 0, hs, JTA);
        } else {
            m32_stack_ld(b, JT1, hs);
            emit_guest_store_ordered(b, 4, JT1, JTA, JTU);
            a64_add_imm(b, 0, hs, hs, 4);
        }
    }
    1
}

/// Port of C `emit_leave32` (src/jit.c:7495).
///
/// # Safety
///
/// As [`emit_push_pop32`].
pub(super) unsafe fn emit_leave32(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::cpu::{RBP, RSP};
    // SAFETY: per the contract.
    unsafe {
        if m32_opsize(&*insn) != 4 {
            return 0;
        }
        if m32_stack_ok(insn) == 0 || pin_slot(RBP) < 0 {
            return 0;
        }
        let hs = pin_hreg(pin_slot(RSP));
        let hb = pin_hreg(pin_slot(RBP));
        a64_mov_reg(b, 0, hs, hb);
        m32_stack_ld(b, hb, hs);
        a64_add_imm(b, 0, hs, hs, 4);
    }
    1
}

/// Port of C `emit_push_pop` (src/jit.c:7508): push and pop of registers and immediates.
///
/// # Safety
///
/// As [`emit_mov_mem`].
pub(super) unsafe fn emit_push_pop(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if x.mode32 != 0 {
            return emit_push_pop32(b, insn);
        }
        if stack_inline_enabled() == 0 {
            return 0;
        }
        if x.opsize != 8 || u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        match u32::from(x.op) {
            crate::decode::OP_PUSH => emit_push64_insn(b, insn, exit_sites, n_exits),
            crate::decode::OP_POP => emit_pop64_insn(b, insn, exit_sites, n_exits),
            _ => 0,
        }
    }
}

/// Port of C `emit_movsxd` (src/jit.c:7712): movsxd of a 32-bit register or memory operand.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `exit_sites` and `n_exits` the block's
/// exit list; under the JIT lock.
pub(super) unsafe fn emit_movsxd(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::RSP;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);

        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || d.size != 8 {
            return 0;
        }
        if s.size != 4 {
            return 0;
        }

        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        let mut ds = pin_slot(dreg);
        if rsp_is_ptr() != 0 && dreg == RSP {
            ds = -1;
        }
        if u32::from(s.kind) == crate::decode::OPK_REG {
            if s.high8 != 0 {
                return 0;
            }
            let ss = pin_slot(sreg);
            if ds >= 0 && ss >= 0 && !(rsp_is_ptr() != 0 && sreg == RSP) {
                a64_sxtw(b, pin_hreg(ds), pin_hreg(ss));
                return 1;
            }
            emit_gpr_rd(b, 0, JT0, sreg);
            a64_sxtw(b, JT0, JT0);
            emit_gpr_wr(b, JT0, dreg);
            return 1;
        }
        if u32::from(s.kind) == crate::decode::OPK_MEM {
            let (mut ra, mut disp) = (0i32, 0u32);
            if ds >= 0 && emit_mem_ea_plain(b, insn, s, 4, &raw mut ra, &raw mut disp) != 0 {
                if mem_plain_access_ok(s) != 0 {
                    a64_ldrsw(b, pin_hreg(ds), ra, disp);
                } else {
                    emit_gpr_lds_at(b, 4, 1, pin_hreg(ds), ra, disp as i32);
                }
                return 1;
            }
            if emit_mem_ea(b, insn, s, JTA) == 0 {
                return 0;
            }
            let skip = emit_guarded_base(b, insn, exit_sites, n_exits);
            emit_guest_load_ordered(b, 4, JT1, JTA, JTU);
            if ds >= 0 {
                a64_sxtw(b, pin_hreg(ds), JT1);
            } else {
                a64_sxtw(b, JT1, JT1);
                emit_gpr_wr(b, JT1, dreg);
            }
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `emit_arith_mem_eager` (src/jit.c:7767): an ALU op of a register with a memory source, flags into
/// rflags.
///
/// # Safety
///
/// As [`emit_movsxd`].
pub(super) unsafe fn emit_arith_mem_eager(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_ADD, OP_AND, OP_CMP, OP_OR, OP_SUB, OP_TEST, OP_XOR};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if u32::from(s.kind) != crate::decode::OPK_MEM || s.size != d.size {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let width = if sf != 0 { 8 } else { 4 };
        let dreg = u32::from(d.reg);

        if emit_mem_ea(b, insn, s, JTA) == 0 {
            return 0;
        }
        let skip = emit_guarded_base(b, insn, exit_sites, n_exits);
        emit_guest_load_ordered(b, width, JT1, JTA, JTU);
        a64_ldr(b, width, JT0, 20, gpr_off(dreg));

        let op = u32::from(x.op);
        let is_sub = op == OP_SUB || op == OP_CMP;
        let is_add = op == OP_ADD;
        let is_logic = matches!(op, OP_AND | OP_OR | OP_XOR | OP_TEST);
        let writes = matches!(op, OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR);

        if !emit_alu_flags(b, op, sf) {
            return 0;
        }
        if is_logic && op != OP_AND && op != OP_TEST {
            a64_subs_imm(b, sf, A64_ZR as i32, JT2, 0);
        }

        if writes {
            a64_str(b, 8, JT2, 20, gpr_off(dreg));
        }

        if need != 0 {
            a64_mov_imm64(b, JTF, 0);
            emit_zf_sf(b, need);
            if need & crate::cpu::PF != 0 {
                emit_pf(b, JT2);
            }
            if is_add || is_sub {
                emit_cf_of_af(b, need, if is_add { A64_CS } else { A64_CC });
            }
            emit_commit_flags(b, need);
        }
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `emit_arith_mem` (src/jit.c:7838): an ALU op of a register with a memory source.  The source goes to
/// JT1 through the guard where it needs one, and the operation is done on the pinned register
/// (OCERZ_NO_ARITH_MEM_ANY=1 keeps the fast path to identity forms).
///
/// # Safety
///
/// As [`emit_movsxd`].
pub(super) unsafe fn emit_arith_mem(
    b: *mut A64Buf,
    insn: *const X86Insn,
    need: u64,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OP_ADD, OP_AND, OP_CMP, OP_OR, OP_SUB, OP_TEST, OP_XOR};
    use crate::flags::{CC_ADD, CC_LOGIC, CC_SUB, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        if G_DEFER.load(Relaxed) == 0 {
            return emit_arith_mem_eager(b, insn, need, exit_sites, n_exits);
        }
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if u32::from(s.kind) != crate::decode::OPK_MEM || s.size != d.size {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let width = if sf != 0 { 8 } else { 4 };
        let size = i32::from(d.size);
        let dreg = u32::from(d.reg);

        let op = u32::from(x.op);
        let is_sub = op == OP_SUB || op == OP_CMP;
        let is_add = op == OP_ADD;
        let is_logic = matches!(op, OP_AND | OP_OR | OP_XOR | OP_TEST);
        let writes = matches!(op, OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR);
        let arith_cc = cc_pack(if is_add { CC_ADD } else { CC_SUB }, size, 0);
        let logic_cc = cc_pack(CC_LOGIC, size, 0);

        if pin_slot(dreg) >= 0
            && !(rsp_is_ptr() != 0 && dreg == crate::cpu::RSP)
            && (if env_set!(c"OCERZ_NO_ARITH_MEM_ANY") {
                emit_mem_load_plain(b, insn, s, width, JT1)
            } else {
                emit_mem_load_any(b, insn, s, width, JT1)
            }) != 0
        {
            let rd = pin_hreg(pin_slot(dreg));
            // The record of an add or sub, its left operand widened through JT0 for 32 bits.
            let record = |b: *mut A64Buf| {
                if sf != 0 {
                    a64_stp_off(b, rd, JT1, 20, CC_SRC_OFF as i32);
                } else {
                    a64_mov_reg(b, 0, JT0, rd);
                    a64_stp_off(b, JT0, JT1, 20, CC_SRC_OFF as i32);
                }
                a64_mov_imm64(b, JTT, u64::from(arith_cc));
                a64_str(b, 4, JTT, 20, CC_OP_OFF);
            };
            if G_NZCV_WANT.load(Relaxed) != 0 {
                let kind = if is_add || is_sub {
                    if need != 0 {
                        record(b);
                    }
                    let rdst = if writes { rd } else { A64_ZR as i32 };
                    if is_add {
                        a64_adds_reg(b, sf, rdst, rd, JT1, 0);
                        CC_ADD
                    } else {
                        a64_subs_reg(b, sf, rdst, rd, JT1, 0);
                        CC_SUB
                    }
                } else {
                    match op {
                        OP_TEST => a64_ands_reg(b, sf, JT2, rd, JT1, 0),
                        OP_AND => a64_ands_reg(b, sf, rd, rd, JT1, 0),
                        OP_OR => {
                            a64_orr_reg(b, sf, rd, rd, JT1, 0);
                            a64_ands_reg(b, sf, A64_ZR as i32, rd, rd, 0);
                        }
                        _ => {
                            a64_eor_reg(b, sf, rd, rd, JT1, 0);
                            a64_ands_reg(b, sf, A64_ZR as i32, rd, rd, 0);
                        }
                    }
                    if need != 0 {
                        let rr = if op == OP_TEST { JT2 } else { rd };
                        emit_defer_flags(b, logic_cc, rr, rr);
                    }
                    CC_LOGIC
                };
                G_NZCV_KIND.store(kind, Relaxed);
                G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
                return 1;
            }
            if !writes {
                if need == 0 {
                    return 1;
                }
                if is_sub {
                    emit_defer_flags(b, cc_pack(CC_SUB, size, 0), rd, JT1);
                    return 1;
                }
                a64_and_reg(b, sf, JT2, rd, JT1, 0);
                emit_defer_flags(b, logic_cc, JT2, JT2);
                return 1;
            }
            if need != 0 && (is_add || is_sub) {
                record(b);
            }
            match op {
                OP_ADD => a64_add_reg(b, sf, rd, rd, JT1, 0),
                OP_SUB => a64_sub_reg(b, sf, rd, rd, JT1, 0),
                OP_AND => a64_and_reg(b, sf, rd, rd, JT1, 0),
                OP_OR => a64_orr_reg(b, sf, rd, rd, JT1, 0),
                _ => a64_eor_reg(b, sf, rd, rd, JT1, 0),
            }
            if need != 0 && is_logic {
                emit_defer_flags(b, logic_cc, rd, rd);
            }
            return 1;
        }

        if emit_mem_ea(b, insn, s, JTA) == 0 {
            return 0;
        }
        let skip = emit_guarded_base(b, insn, exit_sites, n_exits);

        emit_guest_load_ordered(b, width, JT1, JTA, JTU);
        emit_gpr_rd(b, sf, JT0, dreg);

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

        if need != 0 {
            if is_add || is_sub {
                emit_defer_flags(b, arith_cc, JT0, JT1);
            } else {
                emit_defer_flags(b, logic_cc, JT2, JT2);
            }
        }

        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `emit_lea` (src/jit.c:7958): lea, in the fewest instructions its operand allows.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_lea(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::cpu::{REG_NONE, RSP};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if u32::from(s.kind) != crate::decode::OPK_MEM {
            return 0;
        }

        let (dreg, base, index) = (u32::from(d.reg), u32::from(s.base), u32::from(s.index));
        let sc = i32::from(s.scale & 3);
        let disp = s.disp;
        let riprel = s.riprel != 0;
        let ds = pin_slot(dreg);
        let bs = if base != REG_NONE { pin_slot(base) } else { -1 };
        let is = if index != REG_NONE { pin_slot(index) } else { -1 };
        let ptr_rsp = rsp_is_ptr() != 0;
        let near = (-4095..=4095).contains(&disp);
        // lea off rsp, its register a host pointer (guest rsp plus guest_base, or in the Wine layout plus the
        // stack delta, either in x0): into rsp itself it moves the pointer, which a small step keeps on its side;
        // into another register it is the guest value, the pointer less x0.
        if ptr_rsp
            && (G_LOWPTR.load(Relaxed) != 0 || jgb_usable() != 0)
            && base == RSP
            && index == REG_NONE
            && !riprel
            && x.addrsize == 8
            && d.size == 8
            && ds >= 0
            && bs >= 0
            && near
            && u32::from(x.seg) == crate::cpu::SEG_NONE
        {
            let hs = pin_hreg(bs);
            let rd = pin_hreg(ds);
            let mut from = hs;
            if dreg != RSP && jgb_zero() == 0 {
                a64_sub_reg(b, 1, rd, hs, JGB, 0);
                from = rd;
            }
            emit_add_disp(b, rd, from, disp);
            return 1;
        }
        let host_rsp_operand = ptr_rsp && (dreg == RSP || base == RSP || index == RSP);
        if ds >= 0 && !riprel && bs >= 0 && !host_rsp_operand {
            let sf = i32::from(x.addrsize == 8 && d.size == 8);
            let rd = pin_hreg(ds);
            if index == REG_NONE && near {
                if disp >= 0 {
                    a64_add_imm(b, sf, rd, pin_hreg(bs), disp as u32);
                } else {
                    a64_sub_imm(b, sf, rd, pin_hreg(bs), (-disp) as u32);
                }
                return 1;
            }
            if is >= 0 && near {
                a64_add_reg(b, sf, rd, pin_hreg(bs), pin_hreg(is), sc);
                if disp > 0 {
                    a64_add_imm(b, sf, rd, rd, disp as u32);
                } else if disp < 0 {
                    a64_sub_imm(b, sf, rd, rd, (-disp) as u32);
                }
                return 1;
            }
        }
        let wide_ok = ds >= 0 && !riprel && !host_rsp_operand && x.addrsize == 8;
        let sf = i32::from(d.size == 8);
        if wide_ok && disp == 0 && bs >= 0 && is >= 0 {
            a64_add_reg(b, sf, pin_hreg(ds), pin_hreg(bs), pin_hreg(is), sc);
            return 1;
        }
        // A displacement too wide for an add's immediate: built in a scratch register and added into the
        // destination's own register.
        if wide_ok && bs >= 0 && (index == REG_NONE || is >= 0) {
            a64_mov_imm64(b, JT2, disp as u64);
            if is >= 0 {
                a64_add_reg(b, 1, JT2, JT2, pin_hreg(is), sc);
            }
            a64_add_reg(b, sf, pin_hreg(ds), pin_hreg(bs), JT2, 0);
            return 1;
        }
        if wide_ok && base == REG_NONE && is >= 0 && near {
            let rd = pin_hreg(ds);
            let mut from = pin_hreg(is);
            if sc != 0 {
                a64_lsl_imm(b, sf, rd, from, sc);
                from = rd;
            }
            if disp > 0 {
                a64_add_imm(b, sf, rd, from, disp as u32);
            } else if disp < 0 {
                a64_sub_imm(b, sf, rd, from, (-disp) as u32);
            } else if sc == 0 {
                a64_mov_reg(b, sf, rd, from);
            }
            return 1;
        }

        // The address of a rip-relative operand is a constant: one load from the literal pool into the
        // destination's own register.
        if riprel && ds >= 0 && d.size == 8 && !host_rsp_operand && !env_set!(c"OCERZ_NO_LEA_LIT") {
            emit_const_lit(b, pin_hreg(ds), disp as u64);
            return 1;
        }
        a64_mov_imm64(b, JT2, disp as u64);
        if !riprel {
            if base != REG_NONE {
                emit_gpr_rd(b, 1, JT0, base);
                a64_add_reg(b, 1, JT2, JT2, JT0, 0);
            }
            if index != REG_NONE {
                emit_gpr_rd(b, 1, JT0, index);
                a64_add_reg(b, 1, JT2, JT2, JT0, sc);
            }
            if x.addrsize == 4 {
                a64_mov_reg(b, 0, JT2, JT2);
            }
        }
        if d.size == 4 {
            a64_mov_reg(b, 0, JT2, JT2);
        }
        emit_gpr_wr(b, JT2, dreg);
    }
    1
}

/// Port of C `emit_cc_predicate_rflags` (src/jit.c:8070): JTF = whether condition `cc` holds in the rflags the CPU
/// state holds.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_cc_predicate_rflags(b: *mut A64Buf, cc: u32) {
    // SAFETY: per the contract.
    unsafe {
        a64_ldr(b, 8, JT0, 20, RF_OFF);
        a64_ubfx(b, 1, JT1, JT0, 0, 1);
        a64_ubfx(b, 1, JTA, JT0, 6, 1);
        a64_ubfx(b, 1, JTT, JT0, 7, 1);
        a64_ubfx(b, 1, JTU, JT0, 11, 1);
        match cc >> 1 {
            0 => a64_mov_reg(b, 1, JTF, JTU),
            1 => a64_mov_reg(b, 1, JTF, JT1),
            2 => a64_mov_reg(b, 1, JTF, JTA),
            3 => a64_orr_reg(b, 1, JTF, JT1, JTA, 0),
            4 => a64_mov_reg(b, 1, JTF, JTT),
            5 => a64_ubfx(b, 1, JTF, JT0, 2, 1),
            6 => a64_eor_reg(b, 1, JTF, JTT, JTU, 0),
            _ => {
                a64_eor_reg(b, 1, JTF, JTT, JTU, 0);
                a64_orr_reg(b, 1, JTF, JTF, JTA, 0);
            }
        }
        if cc & 1 != 0 {
            a64_mov_imm64(b, JTU, 1);
            a64_eor_reg(b, 1, JTF, JTF, JTU, 0);
        }
    }
}

/// Port of C `cc_after_subs` (src/jit.c:8096): the host condition that means x86 condition `cc` after a host SUBS of
/// the same operands, -1 when there is none.
pub(super) fn cc_after_subs(cc: u32) -> i32 {
    const T: [i32; 16] = [
        A64_VS as i32,
        A64_VC as i32,
        A64_CC as i32,
        A64_CS as i32,
        A64_EQ as i32,
        A64_NE as i32,
        A64_LS as i32,
        A64_HI as i32,
        A64_MI as i32,
        A64_PL as i32,
        -1,
        -1,
        A64_LT as i32,
        A64_GE as i32,
        A64_LE as i32,
        A64_GT as i32,
    ];
    T.get(cc as usize).copied().unwrap_or(-1)
}

/// Port of C `cc_after_ands` (src/jit.c:8102): the host condition that means x86 condition `cc` after a host ANDS.
pub(super) fn cc_after_ands(cc: u32) -> i32 {
    use crate::decode::*;
    let c = match cc {
        CC_O | CC_B => A64_NV,
        CC_NO | CC_AE => A64_AL,
        CC_E | CC_BE => A64_EQ,
        CC_NE | CC_A => A64_NE,
        CC_S | CC_L => A64_MI,
        CC_NS | CC_GE => A64_PL,
        CC_LE => A64_LE,
        CC_G => A64_GT,
        _ => return -1,
    };
    c as i32
}

/// Port of C `producer_record_kind` (src/jit.c:8116): the flag record a producer leaves, its size in `size`; 0 for
/// none.
///
/// # Safety
///
/// `p` null or valid, `size` writable.
pub(super) unsafe fn producer_record_kind(p: *const X86Insn, size: *mut i32) -> u32 {
    use crate::decode::*;
    use crate::flags::*;
    // SAFETY: per the contract.
    unsafe {
        let Some(p) = p.as_ref() else { return 0 };
        let op = u32::from(p.op);
        let kind = match op {
            OP_CMP | OP_SUB => CC_SUB,
            OP_TEST | OP_AND | OP_OR | OP_XOR => CC_LOGIC,
            OP_ADD => CC_ADD,
            OP_INC => CC_INC,
            OP_DEC => CC_DEC,
            OP_SHL | OP_SHR | OP_SAR
                if u32::from(p.ops[1].kind) == OPK_IMM
                    && u32::from(p.ops[0].kind) == OPK_REG
                    && (p.ops[0].size == 4 || p.ops[0].size == 8) =>
            {
                shift_cc_kind(op)
            }
            _ => return 0,
        };
        *size = i32::from(p.ops[0].size);
        kind
    }
}

/// C `static uint64_t g_cur_need` (src/jit.c:8137).
pub(super) static G_CUR_NEED: AtomicU64 = AtomicU64::new(0);

/// Port of C `cc_consumer_inline_ok` (src/jit.c:8140): whether a jcc, setcc, cmovcc, adc or sbb has an inline form.
///
/// # Safety
///
/// `c` valid.
pub(super) unsafe fn cc_consumer_inline_ok(c: *const X86Insn) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*c };
    let d = &x.ops[0];
    let op = u32::from(x.op);
    // SAFETY: as above.
    if x.mode32 != 0 && op != OP_JCC && unsafe { m32_inline_ok(c) } == 0 {
        return 0;
    }
    let is_rsp = |o: &X86Operand| u32::from(o.kind) == OPK_REG && u32::from(o.reg) == RSP;
    let wide = |o: &X86Operand| u32::from(o.kind) == OPK_REG && o.high8 == 0 && (o.size == 4 || o.size == 8);
    let same_reg = |o: &X86Operand| o.high8 == 0 && o.size == d.size;
    let ok = match op {
        OP_JCC => true,
        OP_SETCC => {
            !cached!(bool, getenv(c"OCERZ_NO_INLINE_SETCC").is_some())
                && u32::from(d.kind) == OPK_REG
                && d.high8 == 0
                && d.size == 1
                && !(rsp_is_ptr() != 0 && u32::from(d.reg) == RSP)
        }
        OP_CMOVCC => {
            let sr = &x.ops[1];
            !cached!(bool, getenv(c"OCERZ_NO_INLINE_CMOV").is_some())
                && wide(d)
                && !(rsp_is_ptr() != 0 && (u32::from(d.reg) == RSP || is_rsp(sr)))
                && if u32::from(sr.kind) == OPK_REG {
                    same_reg(sr)
                } else {
                    u32::from(sr.kind) == OPK_MEM && (x.addrsize == 8 || x.mode32 != 0)
                }
        }
        OP_ADC | OP_SBB => {
            let sr = &x.ops[1];
            G_DEFER.load(Relaxed) != 0
                && wide(d)
                && !(rsp_is_ptr() != 0 && u32::from(d.reg) == RSP)
                && if u32::from(sr.kind) == OPK_REG {
                    same_reg(sr)
                } else {
                    u32::from(sr.kind) == OPK_IMM
                }
        }
        _ => false,
    };
    i32::from(ok)
}

/// Port of C `comis_fuse_producer` (src/jit.c:8175): the comis a jcc, setcc or cmovcc can test the result of
/// directly, -1 for none.
///
/// # Safety
///
/// `insns` holds more than `ci` instructions; under the JIT lock.
pub(super) unsafe fn comis_fuse_producer(insns: *const X86Insn, ci: i32) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let c = insns.add(ci as usize);
        if cc_consumer_inline_ok(c) == 0 {
            return -1;
        }
        if !matches!(
            u32::from((*c).cc),
            CC_A | CC_AE | CC_B | CC_BE | CC_P | CC_NP | CC_E | CC_NE
        ) {
            return -1;
        }
        let pi = last_flag_writer(insns, ci);
        if pi < 0 {
            return -1;
        }
        let p = &*insns.add(pi as usize);
        if !matches!(u32::from(p.op), OP_UCOMISD | OP_UCOMISS | OP_COMISD | OP_COMISS) {
            return -1;
        }
        if u32::from(p.ops[0].kind) != OPK_XMM || xmm_is_pinned(u32::from(p.ops[0].reg)) == 0 {
            return -1;
        }
        let smem = u32::from(p.ops[1].kind) == OPK_MEM && !env_set!(c"OCERZ_NO_COMIS_MEM_FUSE");
        if !smem && (u32::from(p.ops[1].kind) != OPK_XMM || xmm_is_pinned(u32::from(p.ops[1].reg)) == 0) {
            return -1;
        }
        let other = (!smem).then_some(p.ops[1].reg);
        if xmm_window_clear(insns, pi, ci, p.ops[0].reg, other) {
            pi
        } else {
            -1
        }
    }
}

/// Port of C `ptest_fuse_producer` (src/jit.c:8214): a jcc, setcc or cmovcc on ZF or CF after a ptest of two pinned
/// registers, neither written in between, tests the registers itself (OCERZ_NO_PTEST_FUSE=1 keeps them apart).
///
/// # Safety
///
/// As [`comis_fuse_producer`].
pub(super) unsafe fn ptest_fuse_producer(insns: *const X86Insn, ci: i32) -> i32 {
    use crate::decode::*;
    if env_set!(c"OCERZ_NO_PTEST_FUSE") || env_set!(c"OCERZ_NO_INLINE_PTEST") {
        return -1;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = insns.add(ci as usize);
        if cc_consumer_inline_ok(c) == 0 {
            return -1;
        }
        if !matches!(u32::from((*c).cc), CC_E | CC_NE | CC_B | CC_AE | CC_BE | CC_A) {
            return -1;
        }
        let pi = last_flag_writer(insns, ci);
        if pi < 0 {
            return -1;
        }
        let p = &*insns.add(pi as usize);
        if u32::from(p.op) != OP_PTEST
            || p.nops != 2
            || u64::from(p.vex) & VEX_L != 0
            || u32::from(p.ops[0].kind) != OPK_XMM
            || u32::from(p.ops[1].kind) != OPK_XMM
            || xmm_is_pinned(u32::from(p.ops[0].reg)) == 0
            || xmm_is_pinned(u32::from(p.ops[1].reg)) == 0
        {
            return -1;
        }
        if xmm_window_clear(insns, pi, ci, p.ops[0].reg, Some(p.ops[1].reg)) {
            pi
        } else {
            -1
        }
    }
}

/// Port of C `value_cond_fuse_producer` (src/jit.c:8247): the producer whose result register a zero or sign
/// condition can test directly, -1 for none (OCERZ_NO_VALCC=1; OCERZ_VALCC_ONLY restricts it to one op).
///
/// # Safety
///
/// As [`comis_fuse_producer`].
pub(super) unsafe fn value_cond_fuse_producer(insns: *const X86Insn, ci: i32) -> i32 {
    use crate::decode::*;
    if cached!(bool, getenv(c"OCERZ_NO_VALCC").is_some()) {
        return -1;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = insns.add(ci as usize);
        if cc_consumer_inline_ok(c) == 0 {
            return -1;
        }
        if !matches!(u32::from((*c).cc), CC_E | CC_NE | CC_S | CC_NS) {
            return -1;
        }
        let pi = last_flag_writer(insns, ci);
        if pi < 0 {
            return -1;
        }
        let p = &*insns.add(pi as usize);
        let only = cached!(i64, crate::util::env_int(c"OCERZ_VALCC_ONLY").unwrap_or(-1));
        if only >= 0 && i64::from(p.op) != only {
            return -1;
        }
        match u32::from(p.op) {
            OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR | OP_INC | OP_DEC | OP_NEG => {}
            OP_SHL | OP_SHR | OP_SAR => {
                let mask = if p.ops[0].size == 8 { 63 } else { 31 };
                if p.nops < 2 || u32::from(p.ops[1].kind) != OPK_IMM || p.ops[1].imm & mask == 0 {
                    return -1;
                }
            }
            _ => return -1,
        }
        let d = &p.ops[0];
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return -1;
        }
        let dreg = u32::from(d.reg);
        if pin_slot(dreg) < 0 {
            return -1;
        }
        if rsp_is_ptr() != 0 && dreg == crate::cpu::RSP {
            return -1;
        }
        for k in pi + 1..ci {
            let m = insns.add(k as usize);
            if insn_may_write_gpr(m, dreg) != 0 || reads_all_flags(m) {
                return -1;
            }
        }
        pi
    }
}

/// Port of C `mem_plain_ok` (src/jit.c:8292): whether an operand has an identity form.
///
/// # Safety
///
/// `insn` and `op` valid.
pub(super) unsafe fn mem_plain_ok(insn: *const X86Insn, op: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    let (x, o) = unsafe { (&*insn, &*op) };
    i32::from(mem_fast_forms_ok() != 0 && mem_shape_inline(x, o) && (o.riprel != 0 || mem_regs_pinned(o)))
}

/// Port of C `mem_inline_ok` (src/jit.c:8310): a flag producer's memory operand whose emitter reaches it inline and
/// sets NZCV after: identity forms, or in the Wine layout any operand without a segment (OCERZ_NO_LOW_NZCV_MEM=1).
///
/// # Safety
///
/// `insn` and `op` valid.
pub(super) unsafe fn mem_inline_ok(insn: *const X86Insn, op: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    if unsafe { mem_plain_ok(insn, op) } != 0 {
        return 1;
    }
    if crate::mem::LOW_BASE.load(Relaxed) == 0 || G_PIN_CLASS.load(Relaxed) != 3 || env_set!(c"OCERZ_NO_LOW_NZCV_MEM") {
        return 0;
    }
    // SAFETY: per the contract.
    let (x, o) = unsafe { (&*insn, &*op) };
    i32::from(mem_shape_inline(x, o) && (o.riprel != 0 || mem_regs_pinned(o)))
}

/// Port of C `rmw_nzcv_ok` (src/jit.c:8322): a cmp or test whose first operand is memory, as emit_rmw_mem emits it
/// inline with NZCV set.
///
/// # Safety
///
/// `p` and `m` valid.
pub(super) unsafe fn rmw_nzcv_ok(p: *const X86Insn, m: *const X86Operand) -> i32 {
    if env_set!(c"OCERZ_NO_INLINE_RMW") || env_set!(c"OCERZ_NO_NZCV_MEMDST") {
        return 0;
    }
    // SAFETY: per the contract.
    let (p, m) = unsafe { (&*p, &*m) };
    if u32::from(p.seg) != crate::cpu::SEG_NONE || p.addrsize != 8 || p.lock != 0 || mem_native_store_ok() == 0 {
        return 0;
    }
    i32::from(!(rsp_is_ptr() != 0 && u32::from(m.index) == crate::cpu::RSP))
}

/// C `NZCV_GAP_MAX` (src/jit.c:8331).
pub(super) const NZCV_GAP_MAX: i32 = 8;

/// Port of C `nzcv_gap_max` (src/jit.c:8333): how many instructions may sit between a producer and its consumer
/// (OCERZ_NZCV_GAP).
pub(super) fn nzcv_gap_max() -> i32 {
    cached!(
        i32,
        crate::util::env_int(c"OCERZ_NZCV_GAP").map_or(NZCV_GAP_MAX, |v| v.clamp(0, i64::from(NZCV_GAP_MAX)) as i32)
    )
}

/// Port of C `nzcv_producer_candidate` (src/jit.c:8339).
///
/// # Safety
///
/// `p` valid.
pub(super) unsafe fn nzcv_producer_candidate(p: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let p = unsafe { &*p };
    i32::from(match u32::from(p.op) {
        OP_CMP | OP_SUB | OP_ADD | OP_TEST | OP_AND | OP_OR | OP_XOR | OP_BSF | OP_BSR | OP_BT | OP_BTS | OP_BTR
        | OP_BTC => true,
        OP_SHL | OP_SHR | OP_SAR => {
            p.nops == 2 && u32::from(p.ops[1].kind) == OPK_IMM && !env_set!(c"OCERZ_NO_SHIFT_CF_NZCV")
        }
        _ => false,
    })
}

/// Port of C `nzcv_gap_load` (src/jit.c:8363): a load into a pinned register, flag-free in x86 terms, which may sit
/// in the window too; its translation may clobber NZCV, which is then built again after it
/// (OCERZ_NO_NZCV_GAP_LOAD=1 ends the window at a load).
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn nzcv_gap_load(in_: *const X86Insn) -> i32 {
    use crate::decode::*;
    let off = cached!(bool, getenv(c"OCERZ_NO_NZCV_GAP_LOAD").is_some());
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    if off
        || x.nops != 2
        || x.mode32 != 0
        || u32::from(x.seg) != crate::cpu::SEG_NONE
        || x.addrsize != 8
        || G_PIN_CLASS.load(Relaxed) != 3
    {
        return 0;
    }
    let (d, m) = (&x.ops[0], &x.ops[1]);
    if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) || val_slot(u32::from(d.reg)) < 0 {
        return 0;
    }
    if u32::from(m.kind) != OPK_MEM {
        return 0;
    }
    i32::from(match u32::from(x.op) {
        OP_MOV => m.size == d.size,
        OP_MOVZX | OP_MOVSX => m.size == 1 || m.size == 2,
        OP_MOVSXD => m.size == 4 && d.size == 8,
        _ => false,
    })
}

/// Port of C `nzcv_jcc_gap_on` (src/jit.c:8388): a side exit reading the producer's flags may sit in the window too
/// (OCERZ_NO_NZCV_JCC_GAP=1 ends it there).
pub(super) fn nzcv_jcc_gap_on() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_NZCV_JCC_GAP").is_none()))
}

/// Port of C `nzcv_gap_shape` (src/jit.c:8395): whether an instruction may sit between a producer and a consumer,
/// by its form.
///
/// # Safety
///
/// `in_` valid; under the JIT lock.
pub(super) unsafe fn nzcv_gap_shape(in_: *const X86Insn) -> i32 {
    use crate::decode::*;
    if nzcv_gap_max() == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    let (d, sr) = (&x.ops[0], &x.ops[1]);
    let op = u32::from(x.op);
    let class3 = G_PIN_CLASS.load(Relaxed) == 3;
    if op == OP_JCC {
        return i32::from(nzcv_jcc_gap_on() != 0 && u32::from(d.kind) == OPK_IMM && x.mode32 == 0 && class3);
    }
    if op == OP_CMOVCC {
        return i32::from(
            u32::from(d.kind) == OPK_REG
                && d.high8 == 0
                && (d.size == 4 || d.size == 8)
                && u32::from(sr.kind) == OPK_REG
                && sr.high8 == 0
                && sr.size == d.size
                && val_slot(u32::from(d.reg)) >= 0
                && val_slot(u32::from(sr.reg)) >= 0
                && class3,
        );
    }
    if op == OP_SETCC {
        return i32::from(u32::from(d.kind) == OPK_REG && d.high8 == 0 && d.size == 1 && class3);
    }
    // SAFETY: per the contract.
    unsafe { i32::from(nzcv_gap_load(in_) != 0 || flag_neutral_ok(in_) != 0) }
}

/// Port of C `nzcv_gap_ok` (src/jit.c:8414): whether instruction `m` may sit in the window of producer `k`.
///
/// # Safety
///
/// `insns` holds more than `m` instructions; under the JIT lock.
pub(super) unsafe fn nzcv_gap_ok(insns: *const X86Insn, m: i32, k: i32) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let in_ = insns.add(m as usize);
        let op = u32::from((*in_).op);
        if op == OP_JCC {
            // no FP batch can be open: one checks its NaNs at a side exit, with a compare
            for j in 0..m {
                let (mut pk, mut dbl, mut fm, mut sq) = (0, 0, 0, 0);
                if fpb_class(
                    insns.add(j as usize),
                    &raw mut pk,
                    &raw mut dbl,
                    &raw mut fm,
                    &raw mut sq,
                ) > 0
                {
                    return 0;
                }
            }
        }
        if op == OP_CMOVCC || op == OP_SETCC || op == OP_JCC {
            if nzcv_gap_shape(in_) == 0 {
                return 0;
            }
            if nzcv_fuse_producer(insns, m) != k {
                return 0;
            }
            let kind = nzcv_kind_of(u32::from((*insns.add(k as usize)).op));
            let dc = nzcv_dc_for(kind, u32::from((*in_).cc));
            return i32::from(dc >= 0 && dc != A64_AL as i32 && dc != A64_NV as i32);
        }
        i32::from(nzcv_gap_load(in_) != 0 || flag_neutral_ok(in_) != 0)
    }
}

/// Port of C `nzcv_regen_producer` (src/jit.c:8441): a producer whose NZCV can be built again after a load.
///
/// # Safety
///
/// `p` valid.
pub(super) unsafe fn nzcv_regen_producer(p: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let p = unsafe { &*p };
    if p.nops != 2 || u32::from(p.seg) != crate::cpu::SEG_NONE || p.mode32 != 0 {
        return 0;
    }
    if !matches!(u32::from(p.op), OP_CMP | OP_SUB | OP_ADD) {
        return 0;
    }
    let (d, r) = (&p.ops[0], &p.ops[1]);
    if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
        return 0;
    }
    if u32::from(r.kind) == OPK_REG {
        return i32::from(r.high8 == 0 && r.size == d.size);
    }
    i32::from(u32::from(r.kind) == OPK_IMM)
}

/// Port of C `nzcv_window_has_load` (src/jit.c:8450).
///
/// # Safety
///
/// As [`nzcv_gap_ok`].
pub(super) unsafe fn nzcv_window_has_load(insns: *const X86Insn, k: i32, ci: i32) -> i32 {
    // SAFETY: per the contract.
    i32::from((k + 1..ci).any(|m| unsafe { nzcv_gap_load(insns.add(m as usize)) } != 0))
}

/// Port of C `nzcv_fuse_producer` (src/jit.c:8456): the producer whose NZCV the consumer at `ci` takes, -1 for
/// none.
///
/// # Safety
///
/// As [`nzcv_gap_ok`].
pub(super) unsafe fn nzcv_fuse_producer(insns: *const X86Insn, ci: i32) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    unsafe {
        let k = nzcv_fuse_producer_core(insns, ci);
        if k >= 0 && nzcv_window_has_load(insns, k, ci) != 0 {
            if nzcv_regen_producer(insns.add(k as usize)) == 0 {
                return -1;
            }
            // A jcc, setcc or cmov testing ZF or SF after an add or sub may test the result's register instead
            // (value_cond_fuse_producer), and the liveness pass then drops its flag use, so the producer writes
            // no record to build NZCV again from: such a consumer takes that path.
            let op = u32::from((*insns.add(ci as usize)).op);
            if (op == OP_JCC || op == OP_SETCC || op == OP_CMOVCC) && value_cond_fuse_producer(insns, ci) >= 0 {
                return -1;
            }
        }
        k
    }
}

/// C `static int16_t[256] g_nzcv_prod` (src/jit.c:8485).
pub(super) static G_NZCV_PROD: crate::util::RacyCell<[i16; 256]> =
    // SAFETY: all-zero bytes are a valid `[i16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static const X86Insn * g_nzcv_prod_of` (src/jit.c:8486).
pub(super) static G_NZCV_PROD_OF: core::sync::atomic::AtomicPtr<X86Insn> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `nzcv_prod_fill` (src/jit.c:8487): [`nzcv_fuse_producer`] of every instruction of the block, worked
/// out once before its liveness pass.
///
/// # Safety
///
/// `insns` holds `n` instructions; under the JIT lock.
pub(super) unsafe fn nzcv_prod_fill(insns: *const X86Insn, n: i32) {
    G_NZCV_PROD_OF.store(core::ptr::null_mut(), Relaxed);
    for j in 0..n {
        // SAFETY: per the contract; `j` is below the block limit.
        unsafe { (*G_NZCV_PROD.get())[j as usize] = nzcv_fuse_producer(insns, j) as i16 };
    }
    G_NZCV_PROD_OF.store(insns.cast_mut(), Relaxed);
}

/// Port of C `nzcv_producer_of` (src/jit.c:8494): the table's answer for the block being translated, else asked
/// (OCERZ_NZCV_PROD_CHECK=1 asks again at every read and stops on a difference).
///
/// # Safety
///
/// As [`nzcv_gap_ok`].
pub(super) unsafe fn nzcv_producer_of(insns: *const X86Insn, ci: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if insns != G_NZCV_PROD_OF.load(Relaxed).cast_const() {
            return nzcv_fuse_producer(insns, ci);
        }
        let have = i32::from((*G_NZCV_PROD.get())[ci as usize]);
        if env_set!(c"OCERZ_NZCV_PROD_CHECK") {
            let k = nzcv_fuse_producer(insns, ci);
            if k != have {
                diag!(
                    "ocerz: NZCV-PROD rip={} insn {ci}: table {have}, asked again {k}\n",
                    Hx((*insns.add(ci as usize)).rip)
                );
                libc::abort();
            }
        }
        have
    }
}

/// C `static int16_t[256] g_nzcv_regen` (src/jit.c:8508).
pub(super) static G_NZCV_REGEN: crate::util::RacyCell<[i16; 256]> =
    // SAFETY: all-zero bytes are a valid `[i16; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_nzcv_regs_ok` (src/jit.c:8515).
pub(super) static G_NZCV_REGS_OK: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `nzcv_regs_fill` (src/jit.c:8516): whether each producer's registers still hold its operands at every
/// consumer it hands NZCV to.
///
/// # Safety
///
/// As [`nzcv_prod_fill`].
pub(super) unsafe fn nzcv_regs_fill(insns: *const X86Insn, n: i32) {
    use crate::decode::{OP_ADD, OPK_REG};
    let mut last = [-1i16; JIT_MAX_BLOCK_INSNS as usize];
    // SAFETY: per the contract.
    unsafe {
        for ci in 1..n {
            let k = nzcv_producer_of(insns, ci);
            if k >= 0 && k < ci {
                last[k as usize] = ci as i16;
            }
        }
        let regs_ok = &mut *G_NZCV_REGS_OK.get();
        for k in 0..n as usize {
            regs_ok[k] = 0;
            let p = &*insns.add(k);
            if last[k] < 0 || p.nops != 2 || u32::from(p.ops[0].kind) != OPK_REG {
                continue;
            }
            let (a, r) = (&p.ops[0], &p.ops[1]);
            let r_reg = u32::from(r.kind) == OPK_REG;
            // add of a register to itself: the result no longer gives its operand back
            if u32::from(p.op) == OP_ADD && r_reg && r.reg == a.reg {
                continue;
            }
            let written = (k + 1..last[k] as usize).any(|m| {
                let m = insns.add(m);
                insn_writes_reg(m, u32::from(a.reg)) != 0 || (r_reg && insn_writes_reg(m, u32::from(r.reg)) != 0)
            });
            regs_ok[k] = u8::from(!written);
        }
    }
}

/// Port of C `nzcv_regen_scan` (src/jit.c:8540): which loads sit in a window a consumer takes NZCV through, and
/// from which producer.
///
/// # Safety
///
/// As [`nzcv_prod_fill`].
pub(super) unsafe fn nzcv_regen_scan(insns: *const X86Insn, n: i32) {
    use crate::decode::{OP_ADC, OP_CMOVCC, OP_JCC, OP_SBB, OP_SETCC};
    // SAFETY: per the contract.
    unsafe {
        let regen = &mut *G_NZCV_REGEN.get();
        regen[..n as usize].fill(-1);
        for ci in 1..n {
            if !matches!(
                u32::from((*insns.add(ci as usize)).op),
                OP_SETCC | OP_CMOVCC | OP_ADC | OP_SBB | OP_JCC
            ) {
                continue;
            }
            let k = nzcv_producer_of(insns, ci);
            if k < 0 {
                continue;
            }
            for m in k + 1..ci {
                if nzcv_gap_load(insns.add(m as usize)) != 0 {
                    regen[m as usize] = k as i16;
                }
            }
        }
    }
}

/// Port of C `a64_word_keeps_nzcv` (src/jit.c:8563): an allow-list of the instruction words that leave NZCV alone:
/// loads and stores, moves, bitfield and address arithmetic, register arithmetic, conditional selects and
/// multiplies that set no flags.  Anything else counts as a clobber.
pub(super) fn a64_word_keeps_nzcv(w: u32) -> i32 {
    let keeps = if w & 0x0a00_0000 == 0x0800_0000 {
        true // loads and stores
    } else if w & 0x1c00_0000 == 0x1000_0000 {
        // data processing, immediate
        if w & 0x1f00_0000 == 0x1100_0000 {
            w & 0x2000_0000 == 0 // add/sub immediate: S is bit 29
        } else if w & 0x1f80_0000 == 0x1200_0000 {
            w & 0x6000_0000 != 0x6000_0000 // logical immediate: ANDS is opc 11
        } else {
            w & 0x1f80_0000 != 0x1180_0000 // adr/adrp, move wide, bitfield, extract (not tag ops)
        }
    } else if w & 0x0e00_0000 == 0x0a00_0000 {
        // data processing, register
        let c = (w >> 21) & 0xff; // bits 28:21
        if c & 0xf8 == 0x50 {
            w & 0x6000_0000 != 0x6000_0000 // logical shifted: ANDS/BICS are opc 11
        } else if c & 0xf8 == 0x58 || c == 0xd0 {
            w & 0x2000_0000 == 0 // add/sub shifted or extended, adc/sbc: S is bit 29
        } else {
            // conditional select, data processing 1/2/3 source; not ccmp/ccmn, setf, rmif and the rest
            c == 0xd4 || c == 0xd6 || c & 0xf8 == 0xd8
        }
    } else {
        false
    };
    i32::from(keeps)
}

/// Port of C `a64_words_keep_nzcv` (src/jit.c:8590): whether the words from `lo` to `hi` leave NZCV alone
/// (OCERZ_NO_NZCV_KEEP_SCAN=1 always says no).
///
/// # Safety
///
/// The words are emitted ones.
pub(super) unsafe fn a64_words_keep_nzcv(lo: *const u32, hi: *const u32) -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_NZCV_KEEP_SCAN").is_some());
    if off || lo.is_null() || hi < lo {
        return 0;
    }
    let mut w = lo;
    while w < hi {
        // SAFETY: per the contract.
        unsafe {
            if a64_word_keeps_nzcv(*w) == 0 {
                return 0;
            }
            w = w.add(1);
        }
    }
    1
}

/// Port of C `nzcv_regen_from_regs` (src/jit.c:8617): whether NZCV is built again from the producer's registers
/// rather than its record (OCERZ_NO_NZCV_REGS_REGEN=1 goes back to the record).  rsp's register may be a host
/// pointer, or lag behind (lazy rsp): its record stays.
///
/// # Safety
///
/// `p` valid.
pub(super) unsafe fn nzcv_regen_from_regs(p: *const X86Insn) -> i32 {
    let on = cached!(bool, getenv(c"OCERZ_NO_NZCV_REGS_REGEN").is_none());
    // SAFETY: per the contract.
    let p = unsafe { &*p };
    let rsp = crate::cpu::RSP;
    i32::from(
        on && u32::from(p.ops[0].reg) != rsp
            && (u32::from(p.ops[1].kind) != crate::decode::OPK_REG || u32::from(p.ops[1].reg) != rsp),
    )
}

/// Port of C `nzcv_regen_emit` (src/jit.c:8624): NZCV built again after a gap load that clobbered it: from the
/// producer's registers when nothing in the window writes them (a sub's or add's first operand comes back from its
/// result), else from its record.
///
/// # Safety
///
/// `b` a valid emission buffer, `p` the producer at index `k`; under the JIT lock.
pub(super) unsafe fn nzcv_regen_emit(b: *mut A64Buf, p: *const X86Insn, k: i32) {
    use crate::decode::{OP_ADD, OP_SUB};
    let zr = A64_ZR as i32;
    // SAFETY: per the contract.
    unsafe {
        let x = &*p;
        let sf = i32::from(x.ops[0].size == 8);
        let op = u32::from(x.op);
        if nzcv_regen_from_regs(p) == 0 || (*G_NZCV_REGS_OK.get())[k as usize] == 0 {
            a64_ldp_off(b, JT0, JT1, 20, CC_SRC_OFF as i32);
        } else {
            emit_gpr_rd(b, 1, JT0, u32::from(x.ops[0].reg));
            if u32::from(x.ops[1].kind) == crate::decode::OPK_REG {
                emit_gpr_rd(b, 1, JT1, u32::from(x.ops[1].reg));
            } else {
                let v = crate::flags::sext(x.ops[1].imm, i32::from(x.ops[1].size)) as u64;
                a64_mov_imm64(b, JT1, if sf != 0 { v } else { u64::from(v as u32) });
            }
            if op == OP_SUB {
                a64_add_reg(b, sf, JT0, JT0, JT1, 0);
            } else if op == OP_ADD {
                a64_sub_reg(b, sf, JT0, JT0, JT1, 0);
            }
        }
        if op == OP_ADD {
            a64_adds_reg(b, sf, zr, JT0, JT1, 0);
        } else {
            a64_subs_reg(b, sf, zr, JT0, JT1, 0);
        }
    }
}

/// Port of C `nzcv_regen_recipes` (src/jit.c:8652): whether the consumer at `ci` may take producer `k`'s NZCV
/// across the loads in between with no record behind it: the registers rebuild it, and a fault at each of those
/// loads gets the recipe that rebuilds the record from them, which this assigns.
///
/// # Safety
///
/// `insns` holds more than `ci` instructions, `recipes` one entry each, `n_recipes` writable; under the JIT lock.
pub(super) unsafe fn nzcv_regen_recipes(
    insns: *const X86Insn,
    k: i32,
    ci: i32,
    recipes: *mut JitFaultFlagRecipe,
    n_recipes: *mut i32,
) -> i32 {
    use crate::decode::{OP_CMP, OP_SUB, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let p = &*insns.add(k as usize);
        let r = &p.ops[1];
        if nzcv_regen_from_regs(p) == 0
            || (*G_NZCV_REGS_OK.get())[k as usize] == 0
            || G_NO_FAULT_RECIPES.load(Relaxed) != 0
            || r.size != p.ops[0].size
            || (u32::from(r.kind) == OPK_REG && r.high8 != 0)
        {
            return 0; // fault_recipe_rhs takes an operand of the producer's size only
        }
        let kind = match u32::from(p.op) {
            OP_CMP => JFF_CMP_OPS,
            OP_SUB => JFF_SUB_RESULT_SRC,
            _ => JFF_ADD_RESULT_SRC,
        } as u8;
        let gap_load = |m: i32| nzcv_gap_load(insns.add(m as usize)) != 0;
        for m in k + 1..ci {
            let rc = &*recipes.add(m as usize);
            if gap_load(m) && i64::from(rc.kind) != JFF_NONE && (rc.kind != kind || rc.producer != k as u8) {
                return 0;
            }
        }
        for m in k + 1..ci {
            let rc = &mut *recipes.add(m as usize);
            if gap_load(m) && i64::from(rc.kind) == JFF_NONE {
                rc.kind = kind;
                rc.producer = k as u8;
                *n_recipes += 1;
            }
        }
    }
    1
}

/// Port of C `nzcv_fuse_producer_core` (src/jit.c:8672): the producer whose host flags the consumer at `ci` can
/// take, by the forms of both and of what sits between them; -1 for none (OCERZ_NO_NZCVFWD=1 always).
///
/// # Safety
///
/// `insns` holds more than `ci` instructions; under the JIT lock.
pub(super) unsafe fn nzcv_fuse_producer_core(insns: *const X86Insn, ci: i32) -> i32 {
    use crate::decode::*;
    let dis = cached!(bool, getenv(c"OCERZ_NO_NZCVFWD").is_some());
    if dis || ci < 1 || G_DEFER.load(Relaxed) == 0 || G_NO_REGFLAGS.load(Relaxed) != 0 {
        return -1;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = &*insns.add(ci as usize);
        if cc_consumer_inline_ok(c) == 0 {
            return -1;
        }
        let cop = u32::from(c.op);
        let cc = match cop {
            OP_SETCC | OP_CMOVCC | OP_JCC => u32::from(c.cc),
            OP_ADC | OP_SBB => CC_B,
            _ => return -1,
        };
        let mut k = ci - 1;
        while k >= 0
            && ci - 1 - k < nzcv_gap_max()
            && nzcv_producer_candidate(insns.add(k as usize)) == 0
            && nzcv_gap_shape(insns.add(k as usize)) != 0
        {
            k -= 1;
        }
        if k < 0 || nzcv_producer_candidate(insns.add(k as usize)) == 0 {
            return -1;
        }
        let p = &*insns.add(k as usize);
        // A setcc or cmovcc reads the forwarded NZCV, never the producer's registers, so a sibling consumer in the
        // gap may write one of them (cmp [rcx],eax ; setg al ; setl dl).  A jcc can re-derive its condition from
        // them, so it keeps the rule.
        let reads_nzcv_only = matches!(cop, OP_SETCC | OP_CMOVCC | OP_ADC | OP_SBB);
        for m in k + 1..ci {
            if nzcv_gap_ok(insns, m, k) == 0 {
                return -1;
            }
            let mi = insns.add(m as usize);
            if reads_nzcv_only
                && matches!(u32::from((*mi).op), OP_SETCC | OP_CMOVCC)
                && !env_set!(c"OCERZ_NO_NZCV_SIBLING")
            {
                continue;
            }
            let writes = |r: u8| u32::from(r) != crate::cpu::REG_NONE && insn_writes_reg(mi, u32::from(r)) != 0;
            for po in p.ops.iter().take(usize::from(p.nops)) {
                let kind = u32::from(po.kind);
                if kind == OPK_REG && insn_writes_reg(mi, u32::from(po.reg)) != 0 {
                    return -1;
                }
                if kind == OPK_MEM && (writes(po.base) || writes(po.index)) {
                    return -1;
                }
            }
        }
        if fuse_forms_ok(p, c, cc) { k } else { -1 }
    }
}

/// Port of C `cc_after_adds` (src/jit.c:8808): the host condition that means `cc` after a host ADDS, -1 for none.
pub(super) fn cc_after_adds(cc: u32) -> i32 {
    const T: [i32; 16] = [
        A64_VS as i32,
        A64_VC as i32,
        A64_CS as i32,
        A64_CC as i32,
        A64_EQ as i32,
        A64_NE as i32,
        -1,
        -1,
        A64_MI as i32,
        A64_PL as i32,
        -1,
        -1,
        A64_LT as i32,
        A64_GE as i32,
        A64_LE as i32,
        A64_GT as i32,
    ];
    T.get(cc as usize).copied().unwrap_or(-1)
}

/// C `static int g_cc_direct` (src/jit.c:8815).
pub(super) static G_CC_DIRECT: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_cc_want_cbz` (src/jit.c:8816).
pub(super) static G_CC_WANT_CBZ: AtomicI32 = AtomicI32::new(0);

/// C `static int g_cc_cbz_reg` (src/jit.c:8817).
pub(super) static G_CC_CBZ_REG: AtomicI32 = AtomicI32::new(-1);

// TODO(port): initializer at src/jit.c:8817
/// C `static int g_cc_cbz_sf` (src/jit.c:8817).
pub(super) static G_CC_CBZ_SF: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/jit.c:8817
/// C `static int g_cc_cbz_nz` (src/jit.c:8817).
pub(super) static G_CC_CBZ_NZ: AtomicI32 = AtomicI32::new(0);

/// Port of C `emit_cc_predicate` (src/jit.c:8819): NZCV set to NE when condition `cc` holds.
///
/// # Safety
///
/// As [`emit_cc_predicate_ex`].
pub(super) unsafe fn emit_cc_predicate(b: *mut A64Buf, cc: u32) {
    // SAFETY: per the contract.
    unsafe { emit_cc_predicate_ex(b, cc, 0) };
}

/// Port of C `nzcv_dc_for` (src/jit.c:8823): the host condition that means `cc` on NZCV of the given kind, -1 for
/// none.
pub(super) fn nzcv_dc_for(kind: u32, cc: u32) -> i32 {
    use crate::decode::{CC_AE, CC_B};
    if kind == crate::flags::CC_SUB {
        cc_after_subs(cc)
    } else if kind == crate::flags::CC_ADD {
        cc_after_adds(cc)
    } else if u64::from(kind) == NZCV_KIND_BT {
        match cc {
            CC_B => A64_NE as i32,
            CC_AE => A64_EQ as i32,
            _ => -1,
        }
    } else {
        cc_after_ands(cc)
    }
}

/// Port of C `emit_cc_predicate_ex` (src/jit.c:8830): NZCV set to NE when condition `cc` holds, or with
/// `want_direct` the host condition left in g_cc_direct where the flags can answer it: from the forwarded NZCV, a
/// fused producer's result, a fused comis or ptest, the pending record read inline, or rflags.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_cc_predicate_ex(b: *mut A64Buf, cc: u32, want_direct: i32) {
    use crate::decode::*;
    use crate::flags::{CC_ADD, CC_DEC, CC_INC, CC_LOGIC, CC_SAR, CC_SHL, CC_SHR, CC_SUB};
    G_CC_DIRECT.store(-1, Relaxed);
    G_CC_CBZ_REG.store(-1, Relaxed);
    let zr = A64_ZR as i32;
    let (eq, ne, mi, pl) = (A64_EQ as i32, A64_NE as i32, A64_MI as i32, A64_PL as i32);
    let mut producer = G_FLAG_PRODUCER.load(Relaxed).cast_const();
    // SAFETY: per the contract.
    unsafe {
        if env_set!(c"OCERZ_CCLOG") {
            let mut tb = [0 as c_char; 96];
            let mut text = std::borrow::Cow::Borrowed("(none)");
            if !producer.is_null() {
                crate::decode::format_insn(producer, tb.as_mut_ptr(), tb.len());
                text = String::from_utf8_lossy(cbuf(&tb));
            }
            diag!("ocerz: CCPRED cc={cc} producer={text}\n");
        }
        let insns = G_CUR_INSNS.load(Relaxed).cast_const();
        let idx = G_CUR_INSN_IDX.load(Relaxed);
        let from = G_NZCV_FROM.load(Relaxed);
        if from >= 0 && !insns.is_null() && from < idx && nzcv_producer_of(insns, idx) == from {
            let c = &*insns.add(idx as usize);
            let want_cc = if matches!(u32::from(c.op), OP_ADC | OP_SBB) {
                CC_B
            } else {
                u32::from(c.cc)
            };
            if want_cc == cc {
                let dc = nzcv_dc_for(G_NZCV_KIND.load(Relaxed), cc);
                if dc == A64_AL as i32 || dc == A64_NV as i32 {
                    a64_mov_imm64(b, JTF, u64::from(dc == A64_AL as i32));
                    emit_test_jtf(b);
                    return;
                }
                if dc >= 0 {
                    emit_direct_cc(b, dc, want_direct);
                    return;
                }
            }
        }
        let defer = G_DEFER.load(Relaxed) != 0;
        let consumer = current_consumer(cc);
        if defer && G_NO_REGFLAGS.load(Relaxed) == 0 && !consumer.is_null() {
            let pi = value_cond_fuse_producer(insns, idx);
            if pi >= 0 {
                let d = &(*insns.add(pi as usize)).ops[0];
                let rd = pin_hreg(pin_slot(u32::from(d.reg)));
                if want_direct != 0 && G_CC_WANT_CBZ.load(Relaxed) != 0 && (cc == CC_E || cc == CC_NE) {
                    G_CC_CBZ_REG.store(rd, Relaxed);
                    G_CC_CBZ_SF.store(i32::from(d.size == 8), Relaxed);
                    G_CC_CBZ_NZ.store(i32::from(cc == CC_NE), Relaxed);
                    G_CC_DIRECT.store(if cc == CC_E { eq } else { ne }, Relaxed);
                    return;
                }
                a64_subs_imm(b, i32::from(d.size == 8), zr, rd, 0);
                let dc = match cc {
                    CC_E => eq,
                    CC_NE => ne,
                    CC_S => mi,
                    _ => pl,
                };
                emit_direct_cc(b, dc, want_direct);
                return;
            }
        }
        let (c_sub, c_and, c_add) = (cc_after_subs(cc), cc_after_ands(cc), cc_after_adds(cc));
        let mut psize = 0;
        let pkind = producer_record_kind(producer, &raw mut psize);
        let wide = psize == 4 || psize == 8;
        let sf = i32::from(psize == 8);
        if defer
            && matches!(pkind, CC_SHL | CC_SHR | CC_SAR)
            && matches!(cc, CC_E | CC_NE | CC_S | CC_NS)
            && !producer.is_null()
        {
            let cnt = ((*producer).ops[1].imm & if psize == 8 { 63 } else { 31 }) as i32;
            let to_rf = emit_record_check(b);
            a64_ldr(b, 8, JT1, 20, CC_SRC_OFF);
            if pkind == CC_SHL {
                a64_lsl_imm(b, sf, JT1, JT1, cnt);
            } else if pkind == CC_SHR {
                a64_lsr_imm(b, sf, JT1, JT1, cnt);
            } else {
                a64_asr_imm(b, sf, JT1, JT1, cnt);
            }
            a64_ands_reg(b, sf, zr, JT1, JT1, 0);
            let dc = match cc {
                CC_E => eq,
                CC_NE => ne,
                CC_S => mi,
                _ => pl,
            };
            a64_cset(b, JTF, dc);
            emit_rflags_arm(b, to_rf, cc);
            return;
        }
        // After inc or dec, ZF, SF and OF are those of the result's own add or sub of 1, so the record's result is
        // turned back into the operand and that is redone: every condition but the carry and parity ones.
        if defer
            && (pkind == CC_INC || pkind == CC_DEC)
            && wide
            && !matches!(cc, CC_P | CC_NP | CC_B | CC_AE | CC_BE | CC_A)
        {
            let dc = if pkind == CC_DEC { c_sub } else { c_add };
            if dc >= 0 && dc != A64_AL as i32 && dc != A64_NV as i32 {
                let to_rf = emit_record_check(b);
                a64_ldr(b, 8, JTA, 20, CC_DST_OFF);
                if pkind == CC_DEC {
                    a64_add_imm(b, sf, JTA, JTA, 1);
                    a64_subs_imm(b, sf, zr, JTA, 1);
                } else {
                    a64_sub_imm(b, sf, JTA, JTA, 1);
                    a64_adds_imm(b, sf, zr, JTA, 1);
                }
                a64_cset(b, JTF, dc);
                emit_rflags_arm(b, to_rf, cc);
                return;
            }
        }
        if defer && pkind == CC_ADD && c_add >= 0 && wide {
            let to_rf = emit_record_check(b);
            a64_ldr(b, 8, JT1, 20, CC_SRC_OFF);
            a64_ldr(b, 8, JTA, 20, CC_DST_OFF);
            a64_adds_reg(b, sf, zr, JT1, JTA, 0);
            a64_cset(b, JTF, c_add);
            emit_rflags_arm(b, to_rf, cc);
            return;
        }
        if !consumer.is_null() && sse_enabled() != 0 && comis_fuse_producer(insns, idx) >= 0 {
            let pidx = comis_fuse_producer(insns, idx);
            producer = insns.add(pidx as usize);
            G_FLAG_PRODUCER.store(producer.cast_mut(), Relaxed);
            let p = &*producer;
            let dbl = i32::from(matches!(u32::from(p.op), OP_UCOMISD | OP_COMISD));
            let va = l0_src2(b, u32::from(p.ops[0].reg), dbl);
            let vb = if u32::from(p.ops[1].kind) == OPK_MEM {
                a64_ldr_v(b, if dbl != 0 { 8 } else { 4 }, 3, 20, FCMP_MEM_OFF);
                3
            } else {
                l0_src2(b, u32::from(p.ops[1].reg), dbl)
            };
            a64_fcmp(b, dbl, va, vb);
            if fpb_det_here(pidx) != 0 {
                fpb_site_emit(b, pidx, va, vb, dbl);
            }
            if want_direct != 0 {
                let dc = match cc {
                    CC_A => A64_GT as i32,
                    CC_AE => A64_GE as i32,
                    CC_B => A64_LT as i32,
                    CC_BE => A64_LE as i32,
                    CC_P => A64_VS as i32,
                    CC_NP => A64_VC as i32,
                    _ => -1,
                };
                if dc >= 0 {
                    G_CC_DIRECT.store(dc, Relaxed);
                    return;
                }
            }
            match cc {
                CC_A => a64_cset(b, JTF, A64_GT as i32),
                CC_AE => a64_cset(b, JTF, A64_GE as i32),
                CC_B => a64_cset(b, JTF, A64_LT as i32),
                CC_BE => a64_cset(b, JTF, A64_LE as i32),
                CC_P => a64_cset(b, JTF, A64_VS as i32),
                CC_NP => a64_cset(b, JTF, A64_VC as i32),
                CC_E => {
                    a64_cset(b, JTF, eq);
                    a64_cset(b, JTU, A64_VS as i32);
                    a64_orr_reg(b, 1, JTF, JTF, JTU, 0);
                }
                _ => {
                    a64_cset(b, JTF, ne);
                    a64_cset(b, JTU, A64_VC as i32);
                    a64_and_reg(b, 1, JTF, JTF, JTU, 0);
                }
            }
            emit_test_jtf(b);
            return;
        }
        if !consumer.is_null() && sse_enabled() != 0 && ptest_fuse_producer(insns, idx) >= 0 {
            let p = &*insns.add(ptest_fuse_producer(insns, idx) as usize);
            let (rd, rs) = (u32::from(p.ops[0].reg), u32::from(p.ops[1].reg));
            l0_flush_reg(b, rd);
            l0_flush_reg(b, rs);
            let zf = cc != CC_B && cc != CC_AE;
            let cf = cc != CC_E && cc != CC_NE;
            if zf {
                a64_v_and(b, 2, xmm_vreg(rd), xmm_vreg(rs));
                a64_v_umaxv_4s(b, 2, 2);
                a64_fmov_x_from_v(b, 0, JT0, 2);
            }
            if cf {
                a64_v_bic(b, 3, xmm_vreg(rs), xmm_vreg(rd));
                a64_v_umaxv_4s(b, 3, 3);
                a64_fmov_x_from_v(b, 0, JT1, 3);
            }
            // Z ends up set when the x86 flag (ZF, CF, or either) is
            if zf && cf {
                a64_subs_imm(b, 0, zr, JT0, 0);
                a64_ccmp_imm(b, 0, JT1, 0, 4, ne);
            } else {
                a64_subs_imm(b, 0, zr, if zf { JT0 } else { JT1 }, 0);
            }
            let dc = if matches!(cc, CC_E | CC_B | CC_BE) { eq } else { ne };
            emit_direct_cc(b, dc, want_direct);
            return;
        }
        if !producer.is_null()
            && matches!(
                u32::from((*producer).op),
                OP_UCOMISD | OP_UCOMISS | OP_COMISD | OP_COMISS | OP_PTEST
            )
        {
            emit_cc_predicate_rflags(b, cc);
            emit_test_jtf(b);
            return;
        }
        if defer
            && pkind != 0
            && cc != CC_P
            && cc != CC_NP
            && matches!(psize, 1 | 2 | 4 | 8)
            && ((pkind == CC_SUB && c_sub >= 0) || (pkind == CC_LOGIC && c_and >= 0))
        {
            let to_rf = emit_record_check(b);
            a64_ldr(b, 8, JT1, 20, CC_SRC_OFF);
            a64_ldr(b, 8, JTA, 20, CC_DST_OFF);
            let sh = if psize < 4 { 32 - 8 * psize } else { 0 };
            if pkind == CC_SUB {
                if wide {
                    a64_subs_reg(b, sf, zr, JT1, JTA, 0);
                } else {
                    a64_lsl_imm(b, 0, JT1, JT1, sh);
                    a64_lsl_imm(b, 0, JTA, JTA, sh);
                    a64_subs_reg(b, 0, zr, JT1, JTA, 0);
                }
                a64_cset(b, JTF, c_sub);
            } else {
                if wide {
                    a64_ands_reg(b, sf, zr, JTA, JTA, 0);
                } else {
                    a64_lsl_imm(b, 0, JTA, JTA, sh);
                    a64_ands_reg(b, 0, zr, JTA, JTA, 0);
                }
                emit_cset_ands(b, c_and);
            }
            emit_rflags_arm(b, to_rf, cc);
            return;
        }
        if defer && c_sub >= 0 && c_and >= 0 && cc != CC_P && cc != CC_NP {
            emit_cc_any_record(b, cc, c_sub, c_and);
            return;
        }
        emit_materialize(b);
        emit_cc_predicate_rflags(b, cc);
        emit_test_jtf(b);
    }
}

/// Port of C `emit_adc_sbb_narrow` (src/jit.c:9146): adc and sbb on an 8- or 16-bit register, from a register or an
/// immediate (OCERZ_NO_ADC_NARROW=1 interprets them).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_adc_sbb_narrow(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::decode::{CC_B, OPK_IMM, OPK_REG};
    use crate::flags::{CC_ADD, CC_SUB, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let size = i32::from(d.size);
        let bits = size * 8;
        let dh = d.high8 != 0;
        let s_reg = u32::from(s.kind) == OPK_REG;
        let sh = s_reg && s.high8 != 0;
        if env_set!(c"OCERZ_NO_ADC_NARROW") {
            return 0;
        }
        if s_reg {
            if i32::from(s.size) != size {
                return 0;
            }
        } else if u32::from(s.kind) != OPK_IMM {
            return 0;
        }
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        let rsp = crate::cpu::RSP;
        if rsp_is_ptr() != 0 && (dreg == rsp || (s_reg && sreg == rsp)) {
            return 0;
        }
        let is_sbb = u32::from(x.op) == crate::decode::OP_SBB;
        emit_cc_predicate(b, CC_B);
        a64_cset(b, JTU, A64_NE as i32);
        emit_gpr_rd(b, 1, JT0, dreg);
        if dh {
            a64_ubfx(b, 0, JTT, JT0, 8, 8);
        } else {
            emit_zext_narrow(b, size, JTT, JT0);
        }
        if s_reg {
            emit_gpr_rd(b, 1, JT1, sreg);
            if sh {
                a64_ubfx(b, 0, JT1, JT1, 8, 8);
            } else {
                emit_zext_narrow(b, size, JT1, JT1);
            }
        } else {
            a64_mov_imm64(b, JT1, s.imm & if size == 1 { 0xff } else { 0xffff });
        }
        if is_sbb {
            a64_sub_reg(b, 0, JT2, JTT, JT1, 0);
            a64_sub_reg(b, 0, JT2, JT2, JTU, 0);
        } else {
            a64_add_reg(b, 0, JT2, JTT, JT1, 0);
            a64_add_reg(b, 0, JT2, JT2, JTU, 0);
        }
        a64_bfi(b, 1, JT0, JT2, if dh { 8 } else { 0 }, bits);
        emit_gpr_wr(b, JT0, dreg);
        if need != 0 {
            let kind = if is_sbb { CC_SUB } else { CC_ADD };
            a64_mov_imm64(b, JT0, u64::from(cc_pack(kind, size, 0)));
            a64_mov_imm64(b, JTA, u64::from(cc_pack(kind, size, 1)));
            a64_subs_imm(b, 1, A64_ZR as i32, JTU, 0);
            a64_csel(b, 1, JT0, JTA, JT0, A64_NE as i32);
            a64_stp_off(b, JTT, JT1, 20, CC_SRC_OFF as i32);
            a64_str(b, 4, JT0, 20, CC_OP_OFF);
        }
    }
    1
}

/// Port of C `emit_adc_sbb` (src/jit.c:9184): adc and sbb of a register from a register, immediate or memory.
///
/// # Safety
///
/// As [`emit_adc_sbb_narrow`].
pub(super) unsafe fn emit_adc_sbb(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::decode::{CC_B, OPK_IMM, OPK_MEM, OPK_REG};
    use crate::flags::{CC_ADD, CC_SUB, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if G_DEFER.load(Relaxed) == 0 {
            return 0;
        }
        let dk = u32::from(d.kind);
        if dk == OPK_REG && (d.size == 1 || d.size == 2) {
            return emit_adc_sbb_narrow(b, insn, need);
        }
        if dk != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        if rsp_is_ptr() != 0 && dreg == crate::cpu::RSP {
            return 0;
        }
        let sk = u32::from(s.kind);
        match sk {
            OPK_REG if s.high8 == 0 && s.size == d.size => {}
            OPK_MEM if s.size == d.size && u32::from(x.seg) == crate::cpu::SEG_NONE => {}
            OPK_IMM => {}
            _ => return 0,
        }
        let sf = i32::from(d.size == 8);
        let size = i32::from(d.size);
        let mask = if sf != 0 { u64::MAX } else { 0xffff_ffff };
        let is_sbb = u32::from(x.op) == crate::decode::OP_SBB;
        let scratch = core::mem::offset_of!(crate::cpu::Cpu, jit_scratch) as u32;
        let imm = || crate::flags::sext(s.imm, i32::from(s.size)) as u64 & mask;
        // A memory source is loaded first, so a fault leaves nothing done, and kept in jit_scratch across the CF
        // computation, which may call out.
        let s_mem = sk == OPK_MEM;
        if s_mem {
            let loaded = if x.mode32 != 0 {
                emit_mem_load_any(b, insn, s, size, JT1)
            } else {
                emit_mem_load_plain(b, insn, s, size, JT1)
            };
            if loaded == 0 {
                return 0;
            }
            a64_str(b, 8, JT1, 20, scratch);
        }
        if need == 0
            && pin_slot(dreg) >= 0
            && (sk == OPK_IMM || s_mem || (pin_slot(sreg) >= 0 && !(rsp_is_ptr() != 0 && sreg == crate::cpu::RSP)))
        {
            let rd = pin_hreg(pin_slot(dreg));
            emit_cc_predicate_ex(b, CC_B, 1);
            let direct = G_CC_DIRECT.load(Relaxed);
            if direct >= 0 && sk == OPK_IMM && !env_set!(c"OCERZ_NO_ADC_CINC") {
                // With CF a condition on NZCV, sbb r, imm is r - (imm + 1) plus one where CF is clear and
                // adc r, imm is r + imm plus one where it is set: a csinc after at most one add or sub.
                let v = imm();
                let mut k = if is_sbb { v.wrapping_add(1) & mask } else { v };
                let nk = 0u64.wrapping_sub(k) & mask;
                let mut sub = is_sbb;
                if k != 0 && nk < k {
                    k = nk;
                    sub = !sub;
                }
                if k != 0 && k <= 4095 {
                    if sub {
                        a64_sub_imm(b, sf, rd, rd, k as u32);
                    } else {
                        a64_add_imm(b, sf, rd, rd, k as u32);
                    }
                } else if k != 0 {
                    a64_mov_imm64(b, JT1, k);
                    emit_add_or_sub(b, sub, sf, rd, rd, JT1);
                }
                a64_csinc(b, sf, rd, rd, rd, if is_sbb { direct } else { direct ^ 1 });
                return 1;
            }
            a64_cset(b, JTT, if direct >= 0 { direct } else { A64_NE as i32 });
            if sk == OPK_REG || s_mem {
                let mut rs = JT1;
                if s_mem {
                    a64_ldr(b, 8, JT1, 20, scratch);
                } else {
                    rs = pin_hreg(pin_slot(sreg));
                }
                emit_add_or_sub(b, is_sbb, sf, rd, rd, rs);
            } else {
                let v = imm();
                if v <= 4095 {
                    if is_sbb {
                        a64_sub_imm(b, sf, rd, rd, v as u32);
                    } else {
                        a64_add_imm(b, sf, rd, rd, v as u32);
                    }
                } else {
                    a64_mov_imm64(b, JT1, v);
                    emit_add_or_sub(b, is_sbb, sf, rd, rd, JT1);
                }
            }
            emit_add_or_sub(b, is_sbb, sf, rd, rd, JTT);
            return 1;
        }
        emit_cc_predicate(b, CC_B);
        a64_cset(b, JTT, A64_NE as i32);
        emit_gpr_rd(b, sf, JT0, dreg);
        if sk == OPK_REG {
            emit_gpr_rd(b, sf, JT1, sreg);
        } else if s_mem {
            a64_ldr(b, 8, JT1, 20, scratch);
        } else {
            a64_mov_imm64(b, JT1, imm());
        }
        emit_add_or_sub(b, is_sbb, sf, JT2, JT0, JT1);
        emit_add_or_sub(b, is_sbb, sf, JT2, JT2, JTT);
        emit_gpr_wr(b, JT2, dreg);
        if need != 0 {
            let kind = if is_sbb { CC_SUB } else { CC_ADD };
            a64_mov_imm64(b, JTU, u64::from(cc_pack(kind, size, 0)));
            a64_mov_imm64(b, JTA, u64::from(cc_pack(kind, size, 1)));
            a64_subs_imm(b, 1, A64_ZR as i32, JTT, 0);
            a64_csel(b, 1, JTU, JTA, JTU, A64_NE as i32);
            const { assert!(CC_DST_OFF == CC_SRC_OFF + 8, "cc layout") };
            a64_stp_off(b, JT0, JT1, 20, CC_SRC_OFF as i32);
            a64_str(b, 4, JTU, 20, CC_OP_OFF);
        }
    }
    1
}

/// Port of C `narrow_logic_nzcv` (src/jit.c:9268): NZCV for the consumer that asked for it from an and, or or xor
/// into a byte or word register, whose result's low bits are in `res`: an adds of the result shifted to the top of
/// a 32-bit register sets N and Z and clears C and V, as ands does for a wide one.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn narrow_logic_nzcv(b: *mut A64Buf, op: u32, res: i32, bits: i32) {
    use crate::decode::{OP_AND, OP_OR, OP_XOR};
    if G_NZCV_WANT.load(Relaxed) == 0 || !matches!(op, OP_AND | OP_OR | OP_XOR) {
        return;
    }
    // SAFETY: per the contract.
    unsafe { a64_adds_reg(b, 0, A64_ZR as i32, A64_ZR as i32, res, 32 - bits) };
    G_NZCV_KIND.store(crate::flags::CC_LOGIC, Relaxed);
    G_NZCV_FROM.store(G_CUR_INSN_IDX.load(Relaxed), Relaxed);
}

/// Port of C `emit_arith_narrow` (src/jit.c:9276): add, sub, and, or and xor into a byte or word register, ah, ch,
/// dh and bh included (OCERZ_NO_HIGH8_ARITH=1 interprets those).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_arith_narrow(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OP_ADD, OP_AND, OP_OR, OP_SUB, OP_XOR, OPK_IMM, OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if G_DEFER.load(Relaxed) == 0 {
            return 0;
        }
        if u32::from(d.kind) != OPK_REG || (d.size != 1 && d.size != 2) {
            return 0;
        }
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        let ptr_rsp = rsp_is_ptr() != 0;
        if ptr_rsp && dreg == RSP {
            return 0;
        }
        // ah, ch, dh and bh take the general path at the end: the byte is bits 8-15 of the register, read with
        // ubfx and put back with bfi.
        let sk = u32::from(s.kind);
        let s_reg = sk == OPK_REG;
        let dh = d.high8 != 0;
        let sh = s_reg && s.high8 != 0;
        if (dh || sh) && env_set!(c"OCERZ_NO_HIGH8_ARITH") {
            return 0;
        }
        let mut s_mem = false;
        if s_reg {
            if s.size != d.size {
                return 0;
            }
        } else if sk == OPK_MEM {
            if s.size != d.size || u32::from(x.seg) != crate::cpu::SEG_NONE {
                return 0;
            }
            s_mem = true;
        } else if sk != OPK_IMM {
            return 0;
        }
        let op = u32::from(x.op);
        if !matches!(op, OP_ADD | OP_SUB | OP_AND | OP_OR | OP_XOR) {
            return 0;
        }
        let size = i32::from(d.size);
        let bits = size * 8;
        let mask: u64 = if size == 1 { 0xff } else { 0xffff };
        if s_mem && !dh {
            let ds = pin_slot(dreg);
            if ds < 0 {
                return 0;
            }
            if !emit_narrow_src(b, insn, s, size) {
                return 0;
            }
            let rd = pin_hreg(ds);
            if need == 0 {
                emit_alu32(b, op, JT2, rd, JT1);
                a64_bfi(b, 1, rd, JT2, 0, bits);
                narrow_logic_nzcv(b, op, JT2, bits);
                return 1;
            }
            emit_zext_narrow(b, size, JTT, rd);
            emit_alu32(b, op, JT2, JTT, JT1);
            a64_bfi(b, 1, rd, JT2, 0, bits);
            emit_narrow_alu_record(b, op, size);
            narrow_logic_nzcv(b, op, JT2, bits);
            return 1;
        }
        if need == 0 && !dh && !sh && pin_slot(dreg) >= 0 && !(ptr_rsp && dreg == RSP) {
            let rd = pin_hreg(pin_slot(dreg));
            let rm;
            if s_reg {
                let ss = pin_slot(sreg);
                if ss >= 0 && !(ptr_rsp && sreg == RSP) {
                    rm = pin_hreg(ss);
                } else {
                    emit_gpr_rd(b, 1, JT1, sreg);
                    rm = JT1;
                }
            } else {
                let v = s.imm & mask;
                if v <= 4095 && (op == OP_ADD || op == OP_SUB) {
                    if op == OP_ADD {
                        a64_add_imm(b, 0, JT2, rd, v as u32);
                    } else {
                        a64_sub_imm(b, 0, JT2, rd, v as u32);
                    }
                    a64_bfi(b, 1, rd, JT2, 0, bits);
                    return 1;
                }
                a64_mov_imm64(b, JT1, v);
                rm = JT1;
            }
            emit_alu32(b, op, JT2, rd, rm);
            a64_bfi(b, 1, rd, JT2, 0, bits);
            narrow_logic_nzcv(b, op, JT2, bits);
            return 1;
        }
        if s_mem && !emit_narrow_src(b, insn, s, size) {
            return 0;
        }
        emit_gpr_rd(b, 1, JT0, dreg);
        if dh {
            a64_ubfx(b, 0, JTT, JT0, 8, 8);
        } else {
            emit_zext_narrow(b, size, JTT, JT0);
        }
        if s_reg {
            emit_gpr_rd(b, 1, JT1, sreg);
            if sh {
                a64_ubfx(b, 0, JT1, JT1, 8, 8);
            } else {
                emit_zext_narrow(b, size, JT1, JT1);
            }
        } else if !s_mem {
            a64_mov_imm64(b, JT1, s.imm & mask);
        }
        emit_alu32(b, op, JT2, JTT, JT1);
        a64_bfi(b, 1, JT0, JT2, if dh { 8 } else { 0 }, bits);
        emit_gpr_wr(b, JT0, dreg);
        if need != 0 || ((dh || sh) && G_NZCV_WANT.load(Relaxed) != 0) {
            emit_narrow_alu_record(b, op, size);
        }
        if !dh && !sh {
            narrow_logic_nzcv(b, op, JT2, bits);
        }
    }
    1
}

/// Port of C `emit_cbw_cwd` (src/jit.c:9406): cbw/cwde/cdqe and cwd/cdq/cqo.
///
/// # Safety
///
/// As [`emit_arith_narrow`].
pub(super) unsafe fn emit_cbw_cwd(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::cpu::{RAX, RDX};
    if G_PIN_CLASS.load(Relaxed) == 2 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        if u32::from(x.op) == crate::decode::OP_CBW {
            emit_gpr_rd(b, 1, JT0, RAX);
            if x.opsize == 2 {
                a64_sxtb(b, 0, JT1, JT0);
                a64_bfi(b, 1, JT0, JT1, 0, 16);
            } else if x.opsize == 4 {
                a64_sxth(b, 0, JT0, JT0);
            } else {
                a64_sxtw(b, JT0, JT0);
            }
            emit_gpr_wr(b, JT0, RAX);
            return 1;
        }
        if x.opsize != 2 && pin_slot(RAX) >= 0 && pin_slot(RDX) >= 0 && G_PIN_CLASS.load(Relaxed) == 3 {
            let hax = pin_hreg(pin_slot(RAX));
            let hdx = pin_hreg(pin_slot(RDX));
            if x.opsize == 4 {
                a64_asr_imm(b, 0, hdx, hax, 31);
            } else {
                a64_asr_imm(b, 1, hdx, hax, 63);
            }
            return 1;
        }
        emit_gpr_rd(b, 1, JT0, RAX);
        if x.opsize == 2 {
            emit_gpr_rd(b, 1, JT1, RDX);
            a64_sbfx(b, 1, JT0, JT0, 15, 1);
            a64_bfi(b, 1, JT1, JT0, 0, 16);
            emit_gpr_wr(b, JT1, RDX);
        } else if x.opsize == 4 {
            a64_asr_imm(b, 0, JT0, JT0, 31);
            emit_gpr_wr(b, JT0, RDX);
        } else {
            a64_asr_imm(b, 1, JT0, JT0, 63);
            emit_gpr_wr(b, JT0, RDX);
        }
    }
    1
}

/// C `static int g_div_prev_skipped` (src/jit.c:9441).
pub(super) static G_DIV_PREV_SKIPPED: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t g_oolslow_pre` (src/jit.c:9442).
pub(super) static G_OOLSLOW_PRE: AtomicU32 = AtomicU32::new(0);

/// Port of C `rdx_prep_skippable` (src/jit.c:9443): whether the edx setup at `i` may be skipped for the div or idiv
/// after it, which then divides by its low half alone (OCERZ_NO_RDXSKIP=1 keeps it).
///
/// # Safety
///
/// `insns` null or holding `n` instructions; under the JIT lock.
pub(super) unsafe fn rdx_prep_skippable(insns: *const X86Insn, i: i32, n: i32, need: u64) -> i32 {
    use crate::cpu::{RAX, RDX};
    use crate::decode::{OP_CWD, OP_DIV, OP_IDIV};
    let dis = cached!(bool, getenv(c"OCERZ_NO_RDXSKIP").is_some());
    if dis || insns.is_null() || i + 1 >= n || need != 0 || G_PIN_CLASS.load(Relaxed) != 3 {
        return 0;
    }
    if pin_slot(RAX) < 0 || pin_slot(RDX) < 0 {
        return 0;
    }
    // SAFETY: per the contract.
    let (p, d) = unsafe { (&*insns.add(i as usize), &*insns.add(i as usize + 1)) };
    if u32::from(d.seg) != crate::cpu::SEG_NONE || d.nops < 1 {
        return 0;
    }
    let o = &d.ops[0];
    if u32::from(o.kind) != crate::decode::OPK_REG
        || o.high8 != 0
        || (o.size != 4 && o.size != 8)
        || pin_slot(u32::from(o.reg)) < 0
    {
        return 0;
    }
    if env_set!(c"OCERZ_NO_INLINE_DIV") {
        return 0;
    }
    match u32::from(d.op) {
        OP_DIV => i32::from(zeroes_rdx(p) && p.ops[1].size == p.ops[0].size),
        OP_IDIV => i32::from(u32::from(p.op) == OP_CWD && p.opsize == o.size),
        _ => 0,
    }
}

/// Port of C `emit_div` (src/jit.c:9468): div and idiv of 32 or 64 bits, inline, going to the interpreter for what
/// would fault.  A 32-bit div whose edx is not known to be zero divides edx:eax as one 64-bit number
/// (OCERZ_NO_DIV_WIDE=1 goes back to the test of edx).
///
/// # Safety
///
/// As [`emit_arith_narrow`], `exit_sites` and `n_exits` the block's exit list.
pub(super) unsafe fn emit_div(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::{RAX, RDX};
    use crate::decode::{OP_CWD, OP_IDIV, OPK_MEM, OPK_REG};
    let zr = A64_ZR as i32;
    let (eq, ne) = (A64_EQ as i32, A64_NE as i32);
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let o = &x.ops[0];
        if o.size != 4 && o.size != 8 {
            return 0;
        }
        if G_PIN_CLASS.load(Relaxed) == 2 {
            return 0;
        }
        if u32::from(x.seg) != crate::cpu::SEG_NONE {
            return 0;
        }
        let sf = i32::from(o.size == 8);
        let is_idiv = u32::from(x.op) == OP_IDIV;
        let (mut rdx_zero, mut rdx_sext) = (false, false);
        let insns = G_CUR_INSNS.load(Relaxed);
        let idx = G_CUR_INSN_IDX.load(Relaxed);
        if !insns.is_null() && idx >= 1 {
            let pv = &*insns.add(idx as usize - 1);
            if zeroes_rdx(pv) {
                rdx_zero = true;
            }
            if u32::from(pv.op) == OP_CWD && pv.opsize == o.size {
                rdx_sext = true;
            }
        }
        let prep_skipped = G_DIV_PREV_SKIPPED.swap(0, Relaxed) != 0;
        let mut pre_word = 0u32;
        if prep_skipped && pin_slot(RDX) >= 0 && pin_slot(RAX) >= 0 {
            let hdx0 = pin_hreg(pin_slot(RDX)) as u32;
            let hax0 = pin_hreg(pin_slot(RAX)) as u32;
            pre_word = if rdx_zero {
                0xaa1f_03e0 | hdx0
            } else {
                (if sf != 0 { 0x9340_fc00 } else { 0x1300_7c00 }) | (hax0 << 5) | hdx0
            };
        }
        let fast = |x: u32| pin_slot(x) >= 0;
        let class3 = G_PIN_CLASS.load(Relaxed) == 3 && fast(RAX) && fast(RDX);
        let mut hdv = JT2;
        if u32::from(o.kind) == OPK_MEM {
            if emit_mem_ea(b, insn, o, JTA) == 0 {
                return 0;
            }
            let skip = emit_guarded_base(b, insn, exit_sites, n_exits);
            emit_guest_load_ordered(b, i32::from(o.size), JT2, JTA, JTU);
            patch_guard_skip(skip, a64_label(b));
        } else if u32::from(o.kind) == OPK_REG {
            if o.high8 != 0 {
                return 0;
            }
            if val_slot(u32::from(o.reg)) >= 0 && class3 {
                hdv = pin_hreg(pin_slot(u32::from(o.reg)));
            } else {
                emit_gpr_rd(b, sf, JT2, u32::from(o.reg));
            }
        } else {
            return 0;
        }
        if class3 {
            let hax = pin_hreg(pin_slot(RAX));
            let hdx = pin_hreg(pin_slot(RDX));
            let mut sites = [core::ptr::null_mut::<u32>(); 4];
            let mut ns = 0;
            sites[ns] = a64_label(b);
            ns += 1;
            a64_cbz(b, sf, hdv, 0);
            let wide = !is_idiv && sf == 0 && !rdx_zero && !env_set!(c"OCERZ_NO_DIV_WIDE");
            if wide {
                a64_mov_reg(b, 0, JT0, hax);
                a64_orr_reg(b, 1, JT0, JT0, hdx, 32);
                a64_mov_reg(b, 0, JT1, hdv);
                a64_udiv(b, 1, JTT, JT0, JT1);
                a64_lsr_imm(b, 1, JTU, JTT, 32);
                sites[ns] = a64_label(b);
                ns += 1;
                a64_cbnz(b, 1, JTU, 0);
                a64_msub(b, 1, JT0, JTT, JT1, JT0);
                a64_mov_reg(b, 0, hdx, JT0);
            } else if !is_idiv {
                if !rdx_zero {
                    sites[ns] = a64_label(b);
                    ns += 1;
                    a64_cbnz(b, sf, hdx, 0);
                }
                a64_udiv(b, sf, JTT, hax, hdv);
            } else {
                if !rdx_sext {
                    a64_asr_imm(b, sf, JTT, hax, if sf != 0 { 63 } else { 31 });
                    a64_subs_reg(b, sf, zr, hdx, JTT, 0);
                    sites[ns] = a64_label(b);
                    ns += 1;
                    a64_bcond(b, ne, 0);
                }
                // the compare with -1: cmn hdv, #1 in place of the word just emitted
                a64_subs_imm(b, sf, zr, hdv, 0);
                (*b).p = (*b).p.sub(1);
                a64_emit32(
                    b,
                    (if sf != 0 { 0xb100_041f } else { 0x3100_041f }) | ((hdv as u32) << 5),
                );
                let not_m1 = a64_label(b);
                a64_bcond(b, ne, 0);
                a64_try_eor_imm(
                    b,
                    sf,
                    JTT,
                    hax,
                    if sf != 0 { 0x8000_0000_0000_0000 } else { 0x8000_0000 },
                );
                sites[ns] = a64_label(b);
                ns += 1;
                a64_cbz(b, sf, JTT, 0);
                a64_patch_bcond(not_m1, a64_label(b));
                a64_sdiv(b, sf, JTT, hax, hdv);
            }
            if !wide {
                a64_msub(b, sf, hdx, JTT, hdv, hax);
            }
            a64_mov_reg(b, sf, hax, JTT);
            G_OOLSLOW_PRE.store(pre_word, Relaxed);
            if oolslow_add(insn, sites.as_mut_ptr(), ns as i32, a64_label(b)) != 0 {
                return 1;
            }
            G_OOLSLOW_PRE.store(0, Relaxed);
            emit_div_slow(b, insn, &sites[..ns], pre_word, exit_sites, n_exits);
            return 1;
        }
        emit_gpr_rd(b, sf, JT0, RAX);
        emit_gpr_rd(b, sf, JT1, RDX);
        let mut sites = [core::ptr::null_mut::<u32>(); 3];
        let mut ns = 0;
        a64_subs_imm(b, sf, zr, JT2, 0);
        sites[ns] = a64_label(b);
        ns += 1;
        a64_bcond(b, eq, 0);
        if is_idiv {
            a64_asr_imm(b, sf, JTT, JT0, if sf != 0 { 63 } else { 31 });
            a64_subs_reg(b, sf, zr, JT1, JTT, 0);
        } else {
            a64_subs_imm(b, sf, zr, JT1, 0);
        }
        sites[ns] = a64_label(b);
        ns += 1;
        a64_bcond(b, ne, 0);
        if is_idiv {
            a64_mov_imm64(b, JTT, if sf != 0 { 0x8000_0000_0000_0000 } else { 0x8000_0000 });
            a64_subs_reg(b, sf, zr, JT0, JTT, 0);
            let not_min = a64_label(b);
            a64_bcond(b, ne, 0);
            a64_mov_imm64(b, JTT, if sf != 0 { u64::MAX } else { 0xffff_ffff });
            a64_subs_reg(b, sf, zr, JT2, JTT, 0);
            sites[ns] = a64_label(b);
            ns += 1;
            a64_bcond(b, eq, 0);
            a64_patch_bcond(not_min, a64_label(b));
            a64_sdiv(b, sf, JTT, JT0, JT2);
        } else {
            a64_udiv(b, sf, JTT, JT0, JT2);
        }
        a64_msub(b, sf, JTU, JTT, JT2, JT0);
        emit_gpr_wr(b, JTT, RAX);
        emit_gpr_wr(b, JTU, RDX);
        emit_div_slow(b, insn, &sites[..ns], 0, exit_sites, n_exits);
    }
    1
}

/// Port of C `emit_not_neg` (src/jit.c:9595).
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_not_neg(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::decode::{OP_NOT, OPK_REG};
    use crate::flags::{CC_SUB, cc_pack};
    let zr = A64_ZR as i32;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let d = &x.ops[0];
        let dreg = u32::from(d.reg);
        let is_not = u32::from(x.op) == OP_NOT;
        let size = i32::from(d.size);
        let ptr_rsp = rsp_is_ptr() != 0 && dreg == crate::cpu::RSP;
        let is_reg = u32::from(d.kind) == OPK_REG && d.high8 == 0;
        if is_reg && (size == 1 || size == 2) && G_DEFER.load(Relaxed) != 0 && pin_slot(dreg) >= 0 && !ptr_rsp {
            let rd = pin_hreg(pin_slot(dreg));
            if is_not {
                a64_try_eor_imm(b, 1, rd, rd, if size == 1 { 0xff } else { 0xffff });
                return 1;
            }
            emit_zext_narrow(b, size, JT0, rd);
            a64_neg_reg(b, 0, JT2, JT0);
            a64_bfi(b, 1, rd, JT2, 0, size * 8);
            if need != 0 {
                a64_mov_imm64(b, JT1, 0);
                emit_defer_flags(b, cc_pack(CC_SUB, size, 0), JT1, JT0);
            }
            return 1;
        }
        if !is_reg || (size != 4 && size != 8) {
            return 0;
        }
        let sf = i32::from(size == 8);
        let ds = pin_slot(dreg);
        if is_not {
            if ds >= 0 && !ptr_rsp {
                a64_orn_reg(b, sf, pin_hreg(ds), zr, pin_hreg(ds), 0);
                return 1;
            }
            emit_gpr_rd(b, sf, JT0, dreg);
            a64_orn_reg(b, sf, JT2, zr, JT0, 0);
            emit_gpr_wr(b, JT2, dreg);
            return 1;
        }
        if G_DEFER.load(Relaxed) == 0 && need != 0 {
            return 0;
        }
        emit_gpr_rd(b, sf, JT0, dreg);
        a64_sub_reg(b, sf, JT2, zr, JT0, 0);
        emit_gpr_wr(b, JT2, dreg);
        if need != 0 {
            a64_mov_imm64(b, JT1, 0);
            emit_defer_flags(b, cc_pack(CC_SUB, size, 0), JT1, JT0);
        }
    }
    1
}

/// Port of C `emit_shift_count` (src/jit.c:9641): a shift count from an immediate (into `const_cnt`) or from cl
/// (masked into `dst`, `const_cnt` all ones); 0 for other sources.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated, `const_cnt` writable; under the JIT lock.
pub(super) unsafe fn emit_shift_count(
    b: *mut A64Buf,
    insn: *const X86Insn,
    sf: i32,
    dst: i32,
    const_cnt: *mut u32,
) -> i32 {
    use crate::cpu::RCX;
    // SAFETY: per the contract.
    unsafe {
        let s = &(*insn).ops[1];
        let mask: u32 = if sf != 0 { 63 } else { 31 };
        if u32::from(s.kind) == crate::decode::OPK_IMM {
            *const_cnt = s.imm as u32 & mask;
            return 1;
        }
        if u32::from(s.kind) == crate::decode::OPK_REG && u32::from(s.reg) == RCX && s.high8 == 0 && s.size == 1 {
            if pin_slot(RCX) >= 0 {
                a64_try_and_imm(b, 1, dst, pin_hreg(pin_slot(RCX)), u64::from(mask));
            } else {
                emit_gpr_rd(b, 1, dst, RCX);
                a64_mov_imm64(b, JTU, u64::from(mask));
                a64_and_reg(b, 1, dst, dst, JTU, 0);
            }
            *const_cnt = u32::MAX;
            return 1;
        }
    }
    0
}

/// Port of C `emit_rot` (src/jit.c:9664): rol and ror.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_rot(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::decode::{OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let d = &x.ops[0];
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 2 && d.size != 4 && d.size != 8) {
            return 0;
        }
        let dreg = u32::from(d.reg);
        if rsp_is_ptr() != 0 && dreg == crate::cpu::RSP {
            return 0;
        }
        let imm_count = u32::from(x.ops[1].kind) == OPK_IMM;
        if x.mode32 != 0 && !imm_count {
            return 0;
        }
        if d.size == 2 && !imm_count {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let bits = i32::from(d.size) * 8;
        let is_rol = u32::from(x.op) == crate::decode::OP_ROL;
        let mut cnt = 0u32;
        if emit_shift_count(b, insn, sf, JT1, &raw mut cnt) == 0 {
            return 0;
        }
        let variable = cnt == u32::MAX;
        if !variable && cnt == 0 {
            emit_zero_count_write(b, insn);
            return 1;
        }
        if need != 0 && variable {
            return 0;
        }
        let ds = pin_slot(dreg);
        let rd = if ds >= 0 { pin_hreg(ds) } else { JT2 };
        if bits == 16 {
            // rol ax, 8 is how compilers swap a 16-bit value's bytes.  The low half is doubled into 32 bits,
            // shifted right, and its low 16 bits put back, leaving the register above them alone as x86 does.
            let r = if is_rol { (16 - cnt % 16) % 16 } else { cnt % 16 };
            if ds < 0 {
                emit_gpr_rd(b, 1, JT2, dreg);
            }
            a64_uxth(b, JTU, rd);
            a64_orr_reg(b, 0, JTU, JTU, JTU, 16);
            if r != 0 {
                a64_lsr_imm(b, 0, JTU, JTU, r as i32);
            }
            a64_bfi(b, 1, rd, JTU, 0, 16);
            if ds < 0 {
                emit_gpr_wr(b, rd, dreg);
            }
        } else {
            if ds < 0 {
                emit_gpr_rd(b, sf, JT0, dreg);
            }
            let rn = if ds >= 0 { rd } else { JT0 };
            if variable {
                if is_rol {
                    a64_mov_imm64(b, JTU, bits as u64);
                    a64_sub_reg(b, 1, JT1, JTU, JT1, 0);
                }
                a64_rorv(b, sf, rd, rn, JT1);
            } else {
                let ub = bits as u32;
                let r = if is_rol { (ub - cnt % ub) % ub } else { cnt % ub };
                if r == 0 {
                    a64_mov_reg(b, sf, rd, rn);
                } else {
                    a64_extr(b, sf, rd, rn, rn, r as i32);
                }
            }
            if ds < 0 {
                emit_gpr_wr(b, rd, dreg);
            }
        }
        if need == 0 {
            return 1;
        }
        emit_materialize(b);
        a64_ldr(b, 8, JTT, 20, RF_OFF);
        a64_ubfx(b, 1, JT1, rd, if is_rol { 0 } else { bits - 1 }, 1);
        a64_mov_imm64(b, JTU, !crate::cpu::CF & !crate::cpu::OF);
        a64_and_reg(b, 1, JTT, JTT, JTU, 0);
        a64_orr_reg(b, 1, JTT, JTT, JT1, 0);
        a64_ubfx(b, 1, JTU, rd, if is_rol { bits - 1 } else { bits - 2 }, 1);
        a64_eor_reg(b, 1, JTU, JTU, JT1, 0);
        a64_lsl_imm(b, 1, JTU, JTU, 11);
        a64_orr_reg(b, 1, JTT, JTT, JTU, 0);
        a64_str(b, 8, JTT, 20, RF_OFF);
    }
    1
}

/// Port of C `emit_shift_cl` (src/jit.c:9750): shl, shr and sar by cl.  With its flags read, a masked count of 0
/// leaves them as they were (OCERZ_NO_SHIFT_CL_FLAGS=1 interprets those).
///
/// # Safety
///
/// As [`emit_rot`].
pub(super) unsafe fn emit_shift_cl(b: *mut A64Buf, insn: *const X86Insn, need: u64) -> i32 {
    use crate::cpu::{RCX, RSP};
    use crate::decode::{OP_SAR, OP_SHL, OP_SHR, OPK_REG};
    use crate::flags::{CC_SAR, CC_SHL, CC_SHR, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        if !(u32::from(s.kind) == OPK_REG && u32::from(s.reg) == RCX && s.high8 == 0 && s.size == 1) {
            return 0;
        }
        let dreg = u32::from(d.reg);
        if rsp_is_ptr() != 0 && dreg == RSP {
            return 0;
        }
        if need != 0 && (G_DEFER.load(Relaxed) == 0 || env_set!(c"OCERZ_NO_SHIFT_CL_FLAGS")) {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let mut cnt = 0u32;
        // With the flags dead the count needs no mask: lslv, lsrv and asrv take it modulo the width, as x86 does.
        // In 32-bit code a count of 0 leaves the register alone, so the masked count is tested first.
        let mut rc = JT1;
        if need == 0 && x.mode32 == 0 && pin_slot(RCX) >= 0 {
            rc = pin_hreg(pin_slot(RCX));
        } else if emit_shift_count(b, insn, sf, JT1, &raw mut cnt) == 0 {
            return 0;
        }
        let mut zero32 = core::ptr::null_mut();
        if x.mode32 != 0 {
            zero32 = a64_label(b);
            a64_cbz(b, 0, JT1, 0);
        }
        let ds = pin_slot(dreg);
        let rd = if ds >= 0 { pin_hreg(ds) } else { JT2 };
        if ds < 0 {
            emit_gpr_rd(b, sf, JT0, dreg);
        } else if need != 0 {
            a64_mov_reg(b, sf, JT0, rd);
        }
        let rn = if ds >= 0 { rd } else { JT0 };
        let kind = match u32::from(x.op) {
            OP_SHL => {
                a64_lslv(b, sf, rd, rn, rc);
                CC_SHL
            }
            OP_SHR => {
                a64_lsrv(b, sf, rd, rn, rc);
                CC_SHR
            }
            OP_SAR => {
                a64_asrv(b, sf, rd, rn, rc);
                CC_SAR
            }
            _ => return 0,
        };
        if ds < 0 {
            emit_gpr_wr(b, rd, dreg);
        }
        if need != 0 {
            let zero = a64_label(b);
            a64_cbz(b, 0, JT1, 0);
            emit_defer_flags(b, cc_pack(kind, i32::from(d.size), 0), JT0, JT1);
            a64_patch_cbz(zero, a64_label(b));
        }
        if !zero32.is_null() {
            a64_patch_cbz(zero32, a64_label(b));
        }
    }
    1
}

/// Port of C `emit_cmov` (src/jit.c:9820).
///
/// # Safety
///
/// As [`emit_rot`], `exit_sites` and `n_exits` the block's exit list.
pub(super) unsafe fn emit_cmov(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OPK_MEM, OPK_REG};
    let ne = A64_NE as i32;
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let (dreg, sreg) = (u32::from(d.reg), u32::from(s.reg));
        let s_reg = u32::from(s.kind) == OPK_REG;
        if rsp_is_ptr() != 0 && (dreg == RSP || (s_reg && sreg == RSP)) {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        if s_reg {
            if s.high8 != 0 || s.size != d.size {
                return 0;
            }
        } else if u32::from(s.kind) != OPK_MEM {
            return 0;
        }
        if s_reg && pin_slot(dreg) >= 0 && pin_slot(sreg) >= 0 {
            emit_cc_predicate_ex(b, u32::from(x.cc), 1);
            let cond = direct_cond();
            let rd = pin_hreg(pin_slot(dreg));
            let rs = pin_hreg(pin_slot(sreg));
            if cond == A64_AL as i32 {
                a64_mov_reg(b, sf, rd, rs);
            } else if cond == A64_NV as i32 {
                if sf == 0 {
                    a64_mov_reg(b, 0, rd, rd);
                }
            } else {
                a64_csel(b, sf, rd, rs, rd, cond);
            }
            return 1;
        }
        emit_cc_predicate(b, u32::from(x.cc));
        a64_cset(b, JTF, ne);
        if s_reg {
            emit_gpr_rd(b, sf, JT2, sreg);
        } else {
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, s, i32::from(d.size), exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_ld_gpr(b, i32::from(d.size), JT2);
            patch_guard_skip(skip, a64_label(b));
        }
        a64_subs_imm(b, 1, A64_ZR as i32, JTF, 0);
        emit_gpr_rd(b, sf, JT0, dreg);
        a64_csel(b, sf, JT0, JT2, JT0, ne);
        if sf == 0 {
            a64_mov_reg(b, 0, JT0, JT0);
        }
        emit_gpr_wr(b, JT0, dreg);
    }
    1
}

/// Port of C `setcc_zx_partner` (src/jit.c:9870): the movzx a few instructions on that widens a setcc's register,
/// with nothing between that reads or writes it, touches memory or can leave the block, so the setcc writes the
/// whole register and the movzx is skipped; -1 for none (OCERZ_NO_SETCC_ZX=1).
///
/// # Safety
///
/// `insn` valid; under the JIT lock.
pub(super) unsafe fn setcc_zx_partner(insn: *const X86Insn) -> i32 {
    use crate::decode::{OP_MOVZX, OP_SETCC, OPK_REG};
    let insns = G_CUR_INSNS.load(Relaxed);
    let idx = G_CUR_INSN_IDX.load(Relaxed);
    if insns.is_null() || idx < 0 || env_set!(c"OCERZ_NO_SETCC_ZX") {
        return -1;
    }
    // SAFETY: per the contract.
    unsafe {
        let r = u32::from((*insn).ops[0].reg & 15);
        let mut k = idx + 1;
        while k < G_CUR_INSNS_N.load(Relaxed) && k <= idx + 4 {
            let t = &*insns.add(k as usize);
            let (a, c) = (&t.ops[0], &t.ops[1]);
            let (areg, creg) = (u32::from(a.reg & 15), u32::from(c.reg & 15));
            if u32::from(t.op) == OP_MOVZX
                && t.nops == 2
                && u32::from(a.kind) == OPK_REG
                && u32::from(c.kind) == OPK_REG
                && (a.size == 4 || a.size == 8)
                && c.size == 1
                && c.high8 == 0
                && areg == r
                && creg == r
            {
                return if (*G_MOV_SKIP.get())[k as usize] != 0 { -1 } else { k };
            }
            let other_setcc = u32::from(t.op) == OP_SETCC && u32::from(a.kind) == OPK_REG && a.high8 == 0 && areg != r;
            if !other_setcc && mov_sink_gap_ok(t, r, r) == 0 {
                return -1;
            }
            k += 1;
        }
    }
    -1
}

/// Port of C `emit_setcc` (src/jit.c:9886).
///
/// # Safety
///
/// As [`emit_rot`].
pub(super) unsafe fn emit_setcc(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    use crate::cpu::{SEG_FS, SEG_GS, SEG_NONE};
    use crate::decode::{OPK_MEM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let d = &x.ops[0];
        let seg = u32::from(x.seg);
        let mode32 = x.mode32 != 0;
        if u32::from(d.kind) == OPK_MEM
            && d.size == 1
            && (x.addrsize == 8 || (x.addrsize == 4 && mode32))
            && G_DEFER.load(Relaxed) != 0
            && (seg == SEG_NONE || seg == SEG_GS || seg == SEG_FS)
        {
            if mode32 && mem_native_store_ok() == 0 {
                return 0;
            }
            emit_cc_predicate_ex(b, u32::from(x.cc), 1);
            a64_cset(b, JT2, direct_cond());
            if !mode32 && mem_native_store_ok() != 0 && emit_plain_mem_fast(b, insn, d, 1, JT2, 1, 0) != 0 {
                return 1;
            }
            if emit_mem_ea(b, insn, d, JTA) == 0 {
                return 0;
            }
            emit_guarded_base(b, insn, core::ptr::null_mut(), core::ptr::null_mut());
            emit_guest_store_ordered(b, 1, JT2, JTA, JTU);
            return 1;
        }
        if u32::from(d.kind) != OPK_REG || d.size != 1 {
            return 0;
        }
        let dreg = u32::from(d.reg);
        if rsp_is_ptr() != 0 && dreg == crate::cpu::RSP {
            return 0;
        }
        // The setcc's bit put into bits 8-15 or 0-7 of the register.
        let put = |lsb: i32| {
            if pin_slot(dreg) >= 0 {
                a64_bfi(b, 1, pin_hreg(pin_slot(dreg)), JT2, lsb, 8);
                return;
            }
            emit_gpr_rd(b, 1, JT0, dreg);
            a64_bfi(b, 1, JT0, JT2, lsb, 8);
            emit_gpr_wr(b, JT0, dreg);
        };
        if d.high8 != 0 {
            // bits 8-15 of the register, as the high-byte arithmetic does
            if env_set!(c"OCERZ_NO_HIGH8_ARITH") {
                return 0;
            }
            emit_cc_predicate_ex(b, u32::from(x.cc), 1);
            a64_cset(b, JT2, direct_cond());
            put(8);
            return 1;
        }
        emit_cc_predicate_ex(b, u32::from(x.cc), 1);
        let zx = if pin_slot(dreg) >= 0 {
            setcc_zx_partner(insn)
        } else {
            -1
        };
        if zx >= 0 {
            a64_cset(b, pin_hreg(pin_slot(dreg)), direct_cond());
            (*G_MOV_SKIP.get())[zx as usize] = 1;
            return 1;
        }
        a64_cset(b, JT2, direct_cond());
        put(0);
    }
    1
}

/// Port of C `emit_bswap` (src/jit.c:9937).
///
/// # Safety
///
/// As [`emit_rot`].
pub(super) unsafe fn emit_bswap(b: *mut A64Buf, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let d = &(*insn).ops[0];
        if u32::from(d.kind) != crate::decode::OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
            return 0;
        }
        let dreg = u32::from(d.reg);
        if rsp_is_ptr() != 0 && dreg == crate::cpu::RSP {
            return 0;
        }
        let sf = i32::from(d.size == 8);
        let ds = pin_slot(dreg);
        if ds >= 0 {
            a64_rev(b, sf, pin_hreg(ds), pin_hreg(ds));
            return 1;
        }
        emit_gpr_rd(b, sf, JT0, dreg);
        a64_rev(b, sf, JT2, JT0);
        emit_gpr_wr(b, JT2, dreg);
    }
    1
}

// TODO(port): C macro XMM_BASE_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , xmm ) ) (src/jit.c:9956)

/// C `enum { VX0, VX1, VX2, VX3 }` (src/jit.c:9954): the scratch vector registers.
pub(super) const VX0: i32 = 0;

/// C `VX1`.
pub(super) const VX1: i32 = 1;

/// C `VX2`.
pub(super) const VX2: i32 = 2;

/// C `VX3`.
pub(super) const VX3: i32 = 3;

/// C `static uint16_t g_xmm_pinned` (src/jit.c:9959).
pub(super) static G_XMM_PINNED: AtomicU16 = AtomicU16::new(0);

/// Port of C `xmm_pinning_enabled` (src/jit.c:9960).
pub(super) fn xmm_pinning_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_XMM_PIN").is_none()))
}

/// Port of C `xmm_global_enabled` (src/jit.c:9966).
pub(super) fn xmm_global_enabled() -> i32 {
    cached!(
        i32,
        i32::from(getenv(c"OCERZ_NO_XMM_GLOBAL").is_none() && getenv(c"OCERZ_NO_FULLPIN").is_none())
    )
}

/// Port of C `xmm_vreg` (src/jit.c:9972): the host vector register of a pinned XMM register.
pub(super) fn xmm_vreg(xr: u32) -> i32 {
    16 + xr as i32
}

/// Port of C `xmm_is_pinned` (src/jit.c:9973).
pub(super) fn xmm_is_pinned(xr: u32) -> i32 {
    i32::from((G_XMM_PINNED.load(Relaxed) >> xr) & 1)
}

/// Port of C `emit_xmm_pin_load_all` (src/jit.c:9975).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_xmm_pin_load_all(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        for r in 0..16 {
            if xmm_is_pinned(r) != 0 {
                a64_ldr_v(b, 16, xmm_vreg(r), 20, XMM_BASE_OFF + r * 16);
            }
        }
        emit_pk_consts_load(b);
    }
}

/// Port of C `emit_xmm_pin_spill_all` (src/jit.c:9982).
///
/// # Safety
///
/// As [`emit_xmm_pin_load_all`].
pub(super) unsafe fn emit_xmm_pin_spill_all(b: *mut A64Buf) {
    for r in 0..16 {
        if xmm_is_pinned(r) != 0 {
            // SAFETY: per the contract.
            unsafe { a64_str_v(b, 16, xmm_vreg(r), 20, XMM_BASE_OFF + r * 16) };
        }
    }
}

/// Port of C `emit_xmm_ld` (src/jit.c:9990): XMM register `xr` into `vd`.
///
/// # Safety
///
/// As [`emit_xmm_pin_load_all`].
pub(super) unsafe fn emit_xmm_ld(b: *mut A64Buf, vd: i32, xr: u32) {
    // SAFETY: per the contract.
    unsafe {
        l0_flush_reg(b, xr);
        if xmm_is_pinned(xr) != 0 {
            if vd != xmm_vreg(xr) {
                a64_v_mov(b, vd, xmm_vreg(xr));
            }
            return;
        }
        a64_ldr_v(b, 16, vd, 20, XMM_BASE_OFF + xr * 16);
    }
}

/// Port of C `emit_xmm_st` (src/jit.c:9996): `vs` into XMM register `xr`.
///
/// # Safety
///
/// As [`emit_xmm_pin_load_all`].
pub(super) unsafe fn emit_xmm_st(b: *mut A64Buf, vs: i32, xr: u32) {
    // SAFETY: per the contract.
    unsafe {
        if xmm_is_pinned(xr) != 0 {
            if vs != xmm_vreg(xr) {
                a64_v_mov(b, xmm_vreg(xr), vs);
            }
            return;
        }
        a64_str_v(b, 16, vs, 20, XMM_BASE_OFF + xr * 16);
    }
}

/// Port of C `emit_xmm_ld_lo` (src/jit.c:10001): the low 4 or 8 bytes of XMM register `xr` into `vd`.
///
/// # Safety
///
/// As [`emit_xmm_pin_load_all`].
pub(super) unsafe fn emit_xmm_ld_lo(b: *mut A64Buf, size: i32, vd: i32, xr: u32) {
    // SAFETY: per the contract.
    unsafe {
        l0_flush_reg(b, xr);
        if xmm_is_pinned(xr) != 0 {
            if size == 8 {
                a64_fmov_d_d(b, vd, xmm_vreg(xr));
            } else {
                a64_fmov_s_s(b, vd, xmm_vreg(xr));
            }
            return;
        }
        a64_ldr_v(b, size, vd, 20, XMM_BASE_OFF + xr * 16);
    }
}

/// Port of C `emit_xmm_st_lo` (src/jit.c:10010): `vs` into the low 4 or 8 bytes of XMM register `xr`.
///
/// # Safety
///
/// As [`emit_xmm_pin_load_all`].
pub(super) unsafe fn emit_xmm_st_lo(b: *mut A64Buf, size: i32, vs: i32, xr: u32) {
    // SAFETY: per the contract.
    unsafe {
        if xmm_is_pinned(xr) != 0 {
            if l0_defer_take(vs, xr, size) != 0 {
                return;
            }
            if size == 8 {
                a64_ins_d_d(b, xmm_vreg(xr), 0, vs, 0);
            } else {
                a64_ins_s_s(b, xmm_vreg(xr), 0, vs, 0);
            }
            return;
        }
        a64_str_v(b, size, vs, 20, XMM_BASE_OFF + xr * 16);
    }
}

// TODO(port): initializer at src/jit.c:10021
/// C `static int g_sse_mem_ra` (src/jit.c:10021).
pub(super) static G_SSE_MEM_RA: AtomicI32 = AtomicI32::new(JTA);

/// C `static uint32_t g_sse_mem_disp` (src/jit.c:10022).
pub(super) static G_SSE_MEM_DISP: AtomicU32 = AtomicU32::new(0);

/// C `static int g_sse_mem_plain` (src/jit.c:10023).
pub(super) static G_SSE_MEM_PLAIN: AtomicI32 = AtomicI32::new(0);

/// C `static int g_sse_mem_plainacc` (src/jit.c:10024).
pub(super) static G_SSE_MEM_PLAINACC: AtomicI32 = AtomicI32::new(0);

/// Port of C `emit_sse_mem_addr` (src/jit.c:10025): the address of an SSE memory operand, noted in the g_sse_mem
/// globals for the access that follows; `skip_out` gets the branch to patch after it.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `o` the instruction being translated, `skip_out` writable; under the JIT
/// lock.
pub(super) unsafe fn emit_sse_mem_addr(
    b: *mut A64Buf,
    insn: *const X86Insn,
    o: *const X86Operand,
    size: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
    skip_out: *mut *mut u32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        G_SSE_MEM_PLAINACC.store(mem_plain_access_ok(o), Relaxed);
        let (mut ra, mut disp) = (0i32, 0u32);
        if emit_mem_ea_plain_ex(b, insn, o, size, &raw mut ra, &raw mut disp, 1) != 0 {
            G_SSE_MEM_RA.store(ra, Relaxed);
            G_SSE_MEM_DISP.store(disp, Relaxed);
            G_SSE_MEM_PLAIN.store(1, Relaxed);
            *skip_out = core::ptr::null_mut();
            return 1;
        }
        G_SSE_MEM_PLAIN.store(0, Relaxed);
        G_SSE_MEM_RA.store(JTA, Relaxed);
        G_SSE_MEM_DISP.store(0, Relaxed);
        if emit_mem_ea(b, insn, o, JTA) == 0 {
            return 0;
        }
        *skip_out = emit_guarded_base(b, insn, exit_sites, n_exits);
    }
    1
}

/// Port of C `emit_sse_mem_ld_gpr` (src/jit.c:10042).
///
/// # Safety
///
/// After [`emit_sse_mem_addr`].
pub(super) unsafe fn emit_sse_mem_ld_gpr(b: *mut A64Buf, size: i32, rd: i32) {
    let (ra, disp, plain) = sse_mem();
    // SAFETY: per the contract.
    unsafe {
        if G_SSE_MEM_PLAIN.load(Relaxed) != 0 {
            emit_gpr_ld_at(b, size, rd, ra, disp, plain);
        } else {
            emit_guest_load_ordered(b, size, rd, JTA, JTU);
        }
    }
}

/// Port of C `emit_sse_mem_ld` (src/jit.c:10047).
///
/// # Safety
///
/// As [`emit_sse_mem_ld_gpr`].
pub(super) unsafe fn emit_sse_mem_ld(b: *mut A64Buf, size: i32, vd: i32) {
    let (ra, disp, plain) = sse_mem();
    // SAFETY: per the contract.
    unsafe { emit_v_ld_at(b, size, vd, ra, disp, plain) };
}

/// Port of C `emit_sse_mem_st` (src/jit.c:10051).
///
/// # Safety
///
/// As [`emit_sse_mem_ld_gpr`].
pub(super) unsafe fn emit_sse_mem_st(b: *mut A64Buf, size: i32, vs: i32) {
    let (ra, disp, plain) = sse_mem();
    // SAFETY: per the contract.
    unsafe { emit_v_st_at(b, size, vs, ra, disp, plain) };
}

/// Port of C `emit_sse_mem_st_gpr` (src/jit.c:10055).
///
/// # Safety
///
/// As [`emit_sse_mem_ld_gpr`].
pub(super) unsafe fn emit_sse_mem_st_gpr(b: *mut A64Buf, size: i32, rv: i32) {
    let (ra, disp, plain) = sse_mem();
    // SAFETY: per the contract.
    unsafe {
        if G_SSE_MEM_PLAIN.load(Relaxed) != 0 {
            emit_gpr_st_at(b, size, rv, ra, disp, plain);
        } else {
            emit_guest_store_ordered(b, size, rv, JTA, JTU);
        }
    }
}

/// Port of C `emit_mem_load_any` (src/jit.c:10060): a load of `size` bytes of `op` into `rd`, plain where it can be.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `op` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_mem_load_any(
    b: *mut A64Buf,
    insn: *const X86Insn,
    op: *const X86Operand,
    size: i32,
    rd: i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if emit_mem_load_plain(b, insn, op, size, rd) != 0 {
            return 1;
        }
        let mut skip = core::ptr::null_mut();
        if emit_sse_mem_addr(
            b,
            insn,
            op,
            size,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            &raw mut skip,
        ) == 0
        {
            return 0;
        }
        emit_sse_mem_ld_gpr(b, size, rd);
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// Port of C `emit_sse_src` (src/jit.c:10070): an XMM register or memory source into `vd`.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` and `o` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_sse_src(
    b: *mut A64Buf,
    insn: *const X86Insn,
    o: *const X86Operand,
    size: i32,
    vd: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let kind = u32::from((*o).kind);
        if kind == crate::decode::OPK_XMM {
            emit_xmm_ld(b, vd, u32::from((*o).reg));
            return 1;
        }
        if kind == crate::decode::OPK_MEM {
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, o, size, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_ld(b, size, vd);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `emit_sse_src_reg` (src/jit.c:10088): the host vector register holding a source: the pinned one, or
/// `vtmp` after loading it; -1 when it cannot be.
///
/// # Safety
///
/// As [`emit_sse_src`].
pub(super) unsafe fn emit_sse_src_reg(
    b: *mut A64Buf,
    insn: *const X86Insn,
    o: *const X86Operand,
    size: i32,
    vtmp: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let reg = u32::from((*o).reg);
        if u32::from((*o).kind) == crate::decode::OPK_XMM && xmm_is_pinned(reg) != 0 {
            l0_flush_reg(b, reg);
            return xmm_vreg(reg);
        }
        if emit_sse_src(b, insn, o, size, vtmp, exit_sites, n_exits) == 0 {
            return -1;
        }
    }
    vtmp
}

/// Port of C `xmm_dst_reg` (src/jit.c:10099).
pub(super) fn xmm_dst_reg(xr: u32, vtmp: i32) -> i32 {
    if xmm_is_pinned(xr) != 0 { xmm_vreg(xr) } else { vtmp }
}

/// Port of C `sse_enabled` (src/jit.c:10104).
pub(super) fn sse_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_INLINE_SSE").is_none()))
}

/// Port of C `emit_sse_mov128` (src/jit.c:10111): a 16-byte XMM move.
///
/// # Safety
///
/// As [`emit_sse_src`].
pub(super) unsafe fn emit_sse_mov128(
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
        let (dk, sk) = (u32::from(d.kind), u32::from(s.kind));
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if dk == OPK_XMM && sk == OPK_XMM {
            if dr != sr {
                if xmm_is_pinned(dr) != 0 && xmm_is_pinned(sr) != 0 {
                    l0_inval(dr);
                    a64_v_mov(b, xmm_vreg(dr), xmm_vreg(sr));
                } else {
                    l0_flush_reg(b, sr);
                    emit_xmm_ld(b, VX0, sr);
                    emit_xmm_st(b, VX0, dr);
                }
                l0_share(dr, sr);
            }
            return 1;
        }
        if dk == OPK_XMM && sk == OPK_MEM {
            let mut skip = core::ptr::null_mut();
            l0_inval(dr);
            let vd = xmm_dst_reg(dr, VX0);
            if vd != VX0 && emit_plain_mem_fast(b, insn, s, 16, vd, 0, 1) != 0 {
                return 1;
            }
            if emit_sse_mem_addr(b, insn, s, 16, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_ld(b, 16, vd);
            patch_guard_skip(skip, a64_label(b));
            if vd == VX0 {
                emit_xmm_st(b, VX0, dr);
            }
            return 1;
        }
        if dk == OPK_MEM && sk == OPK_XMM {
            l0_flush_reg(b, sr);
            let vs = xmm_dst_reg(sr, VX0);
            if vs != VX0 && emit_plain_mem_fast(b, insn, d, 16, vs, 1, 1) != 0 {
                return 1;
            }
            if vs == VX0 {
                emit_xmm_ld(b, VX0, sr);
            }
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, d, 16, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_st(b, 16, vs);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `emit_sse_movlh` (src/jit.c:10150): movlps and movhps to and from memory.
///
/// # Safety
///
/// As [`emit_sse_src`].
pub(super) unsafe fn emit_sse_movlh(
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
        let hi = i32::from(u32::from(x.op) == crate::decode::OP_MOVHPS);
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if u32::from(d.kind) == OPK_XMM && u32::from(s.kind) == OPK_MEM {
            if xmm_is_pinned(dr) == 0 {
                return 0;
            }
            let mut skip = core::ptr::null_mut();
            l0_inval(dr);
            if emit_sse_mem_addr(b, insn, s, 8, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_ld(b, 8, VX0);
            patch_guard_skip(skip, a64_label(b));
            a64_ins_d_d(b, xmm_vreg(dr), hi, VX0, 0);
            return 1;
        }
        if u32::from(d.kind) == OPK_MEM && u32::from(s.kind) == OPK_XMM {
            let vs = if hi == 0 && xmm_is_pinned(sr) != 0 {
                l0_src2(b, sr, 1)
            } else {
                VX0
            };
            if vs == VX0 {
                if xmm_is_pinned(sr) != 0 {
                    a64_v_dup_d(b, VX0, xmm_vreg(sr), hi);
                } else {
                    emit_xmm_ld(b, VX0, sr);
                    if hi != 0 {
                        a64_v_dup_d(b, VX0, VX0, 1);
                    }
                }
            }
            let mut skip = core::ptr::null_mut();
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

/// Port of C `emit_sse_movs` (src/jit.c:10181): movss and movsd.
///
/// # Safety
///
/// As [`emit_sse_src`].
pub(super) unsafe fn emit_sse_movs(
    b: *mut A64Buf,
    insn: *const X86Insn,
    size: i32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> i32 {
    use crate::decode::{OPK_MEM, OPK_XMM};
    // SAFETY: per the contract.
    unsafe {
        let x = &*insn;
        let (d, s) = (&x.ops[0], &x.ops[1]);
        let dbl = size == 8;
        let (dr, sr) = (u32::from(d.reg), u32::from(s.reg));
        if u32::from(d.kind) == OPK_XMM && u32::from(s.kind) == OPK_XMM {
            if xmm_is_pinned(sr) != 0 && xmm_is_pinned(dr) != 0 {
                let vs = l0_src2(b, sr, i32::from(dbl));
                emit_ins_low(b, dbl, xmm_vreg(dr), vs);
                l0_share(dr, sr);
                return 1;
            }
            emit_xmm_ld_lo(b, size, VX0, sr);
            emit_xmm_st_lo(b, size, VX0, dr);
            l0_inval(dr);
            return 1;
        }
        if u32::from(d.kind) == OPK_XMM && u32::from(s.kind) == OPK_MEM {
            let mut skip = core::ptr::null_mut();
            l0_inval(dr);
            let vd = xmm_dst_reg(dr, VX0);
            if emit_sse_mem_addr(b, insn, s, size, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_ld(b, size, vd);
            patch_guard_skip(skip, a64_label(b));
            if vd == VX0 {
                emit_xmm_st(b, VX0, dr);
            }
            return 1;
        }
        if u32::from(d.kind) == OPK_MEM && u32::from(s.kind) == OPK_XMM {
            let vs = if xmm_is_pinned(sr) != 0 {
                l0_src2(b, sr, i32::from(dbl))
            } else {
                VX0
            };
            if vs == VX0 {
                emit_xmm_ld_lo(b, size, VX0, sr);
            }
            let mut skip = core::ptr::null_mut();
            if emit_sse_mem_addr(b, insn, d, size, exit_sites, n_exits, &raw mut skip) == 0 {
                return 0;
            }
            emit_sse_mem_st(b, size, vs);
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }
    }
    0
}

/// Port of C `emit_nan_cold_scalar` (src/jit.c:10219): x86's NaN result of a scalar op into `vr`: the first NaN
/// operand quieted, else the default NaN.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_nan_cold_scalar(b: *mut A64Buf, dbl: i32, vr: i32, va: i32, vb: i32) {
    let (quiet, dflt) = nan_bits(dbl);
    let vc = A64_VC as i32;
    // SAFETY: per the contract.
    unsafe {
        a64_fcmp(b, dbl, va, va);
        let a_ok = a64_label(b);
        a64_bcond(b, vc, 0);
        a64_fmov_x_from_v(b, dbl, JT0, va);
        let use_a = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(a_ok, a64_label(b));
        a64_fcmp(b, dbl, vb, vb);
        let b_ok = a64_label(b);
        a64_bcond(b, vc, 0);
        a64_fmov_x_from_v(b, dbl, JT0, vb);
        let use_b = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(b_ok, a64_label(b));
        a64_mov_imm64(b, JT0, dflt);
        a64_fmov_v_from_x(b, dbl, vr, JT0);
        let done = a64_label(b);
        a64_b(b, 0);
        a64_patch_b(use_a, a64_label(b));
        a64_patch_b(use_b, a64_label(b));
        a64_mov_imm64(b, JT1, quiet);
        a64_orr_reg(b, dbl, JT0, JT0, JT1, 0);
        a64_fmov_v_from_x(b, dbl, vr, JT0);
        a64_patch_b(done, a64_label(b));
    }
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

/// Port of C `scalar_cvt_follows` (src/jit.c:10245): whether the next instruction truncates `xreg` to an integer,
/// so that its NaN fix can be done with the conversion's.
pub(super) fn scalar_cvt_follows(xreg: u32, dbl: i32) -> i32 {
    use crate::decode::{OP_CVTTSD2SI, OPK_REG, OPK_XMM};
    let insns = G_CUR_INSNS.load(Relaxed);
    let idx = G_CUR_INSN_IDX.load(Relaxed);
    if dbl == 0 || insns.is_null() || idx < 0 || idx + 1 >= G_CUR_INSNS_N.load(Relaxed) {
        return 0;
    }
    if G_N_NANOOL.load(Relaxed) as u64 + 2 > NANOOL_MAX || unsafe_nocheckbr() != 0 {
        return 0;
    }
    // SAFETY: both instructions are in the block being translated.
    let (cur, c) = unsafe { (&*insns.add(idx as usize), &*insns.add(idx as usize + 1)) };
    if c.vex != 0 || cur.vex != 0 {
        return 0;
    }
    if u32::from(c.op) != OP_CVTTSD2SI || c.nops != 2 {
        return 0;
    }
    let (d, sr) = (&c.ops[0], &c.ops[1]);
    if u32::from(sr.kind) != OPK_XMM || u32::from(sr.reg) != xreg || xmm_is_pinned(xreg) == 0 {
        return 0;
    }
    if u32::from(d.kind) != OPK_REG || d.high8 != 0 || (d.size != 4 && d.size != 8) {
        return 0;
    }
    i32::from(!(rsp_is_ptr() != 0 && u32::from(d.reg) == crate::cpu::RSP))
}

/// Port of C `emit_nan_fix_scalar2` (src/jit.c:10258): after a scalar op `va op vb` into `vr`, a NaN result made
/// x86's, out of line where there is room; leaves the flags of `fcmp vr, vr` for a following comparison.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
pub(super) unsafe fn emit_nan_fix_scalar2(b: *mut A64Buf, dbl: i32, vr: i32, va: i32, vb: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_fcmp(b, dbl, vr, vr);
        G_FCMP_SELF_VREG.store(vr, Relaxed);
        G_FCMP_SELF_IDX.store(G_CUR_INSN_IDX.load(Relaxed) + 1, Relaxed);
        if G_SCALAR_MERGE_NEXT.load(Relaxed) != 0 {
            G_SCALAR_MERGE_NEXT.store(0, Relaxed);
            *G_SCPEND.get() = GScpendT {
                valid: 1,
                idx: G_CUR_INSN_IDX.load(Relaxed),
                dbl,
                vr,
                va,
                vb,
            };
            return;
        }
        if push_nanool(b, A64_VS as i32, dbl, false, (vr, va, vb, 0), true) {
            return;
        }
        let ok = a64_label(b);
        a64_bcond(b, A64_VC as i32, 0);
        emit_nan_cold_scalar(b, dbl, vr, va, vb);
        a64_fcmp(b, dbl, vr, vr);
        a64_patch_bcond(ok, a64_label(b));
    }
}

/// Port of C `scalar_pend_flush` (src/jit.c:10282): the scalar NaN fix held back for a merge, emitted now.
///
/// # Safety
///
/// As [`emit_nan_fix_scalar2`].
pub(super) unsafe fn scalar_pend_flush(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe {
        let p = &mut *G_SCPEND.get();
        if p.valid == 0 {
            return;
        }
        p.valid = 0;
        let p = *p;
        G_SCALAR_MERGE_NEXT.store(0, Relaxed);
        emit_nan_fix_scalar2(b, p.dbl, p.vr, p.va, p.vb);
    }
}

/// C `static int g_pk_consts_needed` (src/jit.c:10289).
pub(super) static G_PK_CONSTS_NEEDED: AtomicI32 = AtomicI32::new(0);

/// Port of C `emit_pk_consts_load` (src/jit.c:10290).  The C function returns at once: the NaN constants are no
/// longer kept in v4-v7, so this emits nothing.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_pk_consts_load(_b: *mut A64Buf) {}

/// Port of C `emit_nan_cold_packed` (src/jit.c:10299): x86's NaN results of a packed op, a lane at a time through
/// the host stack.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_nan_cold_packed(b: *mut A64Buf, dbl: i32, vr: i32, va: i32, vb: i32, t1: i32) {
    let (quiet, dflt) = nan_bits(dbl);
    let vc = A64_VC as i32;
    let lanes: u32 = if dbl != 0 { 2 } else { 4 };
    let esz: i32 = if dbl != 0 { 8 } else { 4 };
    // SAFETY: per the contract.
    unsafe {
        a64_sub_imm(b, 1, 31, 31, 48);
        a64_str_v(b, 16, va, 31, 0);
        a64_str_v(b, 16, vb, 31, 16);
        a64_str_v(b, 16, vr, 31, 32);
        for l in 0..lanes {
            let (oa, ob, or) = (l * esz as u32, 16 + l * esz as u32, 32 + l * esz as u32);
            a64_ldr_v(b, esz, t1, 31, or);
            a64_fcmp(b, dbl, t1, t1);
            let lane_ok = a64_label(b);
            a64_bcond(b, vc, 0);
            a64_ldr_v(b, esz, t1, 31, oa);
            a64_fcmp(b, dbl, t1, t1);
            let a_ok = a64_label(b);
            a64_bcond(b, vc, 0);
            a64_ldr(b, esz, JT0, 31, oa);
            a64_mov_imm64(b, JT1, quiet);
            a64_orr_reg(b, dbl, JT0, JT0, JT1, 0);
            let w1 = a64_label(b);
            a64_b(b, 0);
            a64_patch_bcond(a_ok, a64_label(b));
            a64_ldr_v(b, esz, t1, 31, ob);
            a64_fcmp(b, dbl, t1, t1);
            let b_ok = a64_label(b);
            a64_bcond(b, vc, 0);
            a64_ldr(b, esz, JT0, 31, ob);
            a64_mov_imm64(b, JT1, quiet);
            a64_orr_reg(b, dbl, JT0, JT0, JT1, 0);
            let w2 = a64_label(b);
            a64_b(b, 0);
            a64_patch_bcond(b_ok, a64_label(b));
            a64_mov_imm64(b, JT0, dflt);
            a64_patch_b(w1, a64_label(b));
            a64_patch_b(w2, a64_label(b));
            a64_str(b, esz, JT0, 31, or);
            a64_patch_bcond(lane_ok, a64_label(b));
        }
        a64_ldr_v(b, 16, vr, 31, 32);
        a64_add_imm(b, 1, 31, 31, 48);
    }
}

/// Port of C `emit_nan_fix_packed2` (src/jit.c:10336): after a packed op, any NaN lane sends it to the cold arm.
///
/// # Safety
///
/// As [`emit_nan_fix_scalar2`].
pub(super) unsafe fn emit_nan_fix_packed2(b: *mut A64Buf, dbl: i32, vr: i32, va: i32, vb: i32, t1: i32, _t2: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_v_fcmeq(b, dbl, t1, vr, vr);
        a64_v_xtn(b, if dbl != 0 { 2 } else { 1 }, t1, t1);
        a64_fmov_x_from_v(b, 1, JT0, t1);
        a64_cmn_imm(b, 1, JT0, 1);
        if push_nanool(b, A64_NE as i32, dbl, true, (vr, va, vb, t1), false) {
            return;
        }
        let ok = a64_label(b);
        a64_bcond(b, A64_EQ as i32, 0);
        emit_nan_cold_packed(b, dbl, vr, va, vb, t1);
        a64_patch_bcond(ok, a64_label(b));
    }
}

/// Port of C `emit_nan_ool_arms` (src/jit.c:10356): the block's out-of-line NaN arms, after its body.
///
/// # Safety
///
/// `b` a valid emission buffer holding the recorded branch sites; under the JIT lock.
pub(super) unsafe fn emit_nan_ool_arms(b: *mut A64Buf, _blk: *mut JitBlock, _entry: *const u32) {
    for i in 0..G_N_NANOOL.load(Relaxed) {
        // SAFETY: per the contract.
        unsafe {
            let o = (*G_NANOOL.get())[i as usize];
            let dbl = i32::from(o.dbl);
            let (vr, va, vb) = (i32::from(o.vr), i32::from(o.va), i32::from(o.vb));
            let lo = a64_label(b);
            if o.is_cbz != 0 {
                a64_patch_cbz(o.site, lo);
            } else {
                a64_patch_bcond(o.site, lo);
            }
            if o.pre != 0 {
                let pvr = i32::from(o.pvr);
                a64_fcmp(b, dbl, pvr, pvr);
                let sk = a64_label(b);
                a64_bcond(b, A64_VC as i32, 0);
                emit_nan_cold_scalar(b, dbl, pvr, i32::from(o.pva), i32::from(o.pvb));
                a64_patch_bcond(sk, a64_label(b));
            }
            if o.cvt == 1 {
                a64_movz(b, vr, 0x8000, 3);
            } else if o.cvt == 2 {
                a64_fcvtzs(b, 1, dbl, JT0, va);
                a64_cmp_ext_sxtw(b, JT0, JT0);
                a64_movz(b, JTU, 0x8000, 1);
                a64_csel(b, 0, vr, JTU, JT0, A64_NE as i32);
                a64_fcmp(b, dbl, va, va);
                a64_csel(b, 0, vr, JTU, vr, A64_VS as i32);
            } else if o.packed != 0 {
                emit_nan_cold_packed(b, dbl, vr, va, vb, i32::from(o.t1));
            } else {
                emit_nan_cold_scalar(b, dbl, vr, va, vb);
                if o.refcmp != 0 {
                    a64_fcmp(b, dbl, vr, vr);
                }
            }
            let here = a64_label(b);
            a64_b(b, o.back.offset_from(here) as i32);
        }
    }
    G_N_NANOOL.store(0, Relaxed);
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

/// Port of C `mov_sink_gap_ok` (src/jit.c:10419): whether an instruction may sit between a `mov dreg, sreg` and the
/// shift of dreg that takes sreg instead.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn mov_sink_gap_ok(in_: *const X86Insn, dreg: u32, sreg: u32) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    let op = u32::from(x.op);
    if !matches!(
        op,
        OP_MOV
            | OP_MOVZX
            | OP_MOVSX
            | OP_LEA
            | OP_ADD
            | OP_SUB
            | OP_AND
            | OP_OR
            | OP_XOR
            | OP_CMP
            | OP_TEST
            | OP_INC
            | OP_DEC
            | OP_NEG
            | OP_NOT
            | OP_SHL
            | OP_SHR
            | OP_SAR
            | OP_ADDSS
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
            | OP_ADDPS
            | OP_ADDPD
            | OP_SUBPS
            | OP_SUBPD
            | OP_MULPS
            | OP_MULPD
            | OP_DIVPS
            | OP_DIVPD
            | OP_CVTTSS2SI
            | OP_CVTTSD2SI
            | OP_UCOMISS
            | OP_UCOMISD
            | OP_COMISS
            | OP_COMISD
            | OP_MOVAPS
            | OP_MOVUPS
            | OP_MOVDQA
            | OP_MOVDQU
            | OP_MOVSS
            | OP_MOVSDX
            | OP_UNPCKHPD
            | OP_UNPCKLPD
    ) {
        return 0;
    }
    if u32::from(x.seg) != crate::cpu::SEG_NONE {
        return 0;
    }
    for (k, o) in x.ops.iter().enumerate().take(usize::from(x.nops)) {
        let kind = u32::from(o.kind);
        if kind == OPK_MEM {
            if op != OP_LEA {
                return 0;
            }
            if u32::from(o.base) == dreg || u32::from(o.index) == dreg {
                return 0;
            }
            continue;
        }
        if kind != OPK_REG {
            continue;
        }
        let r = u32::from(o.reg & 15);
        if r == dreg & 15 || (k == 0 && r == sreg & 15) {
            return 0;
        }
    }
    i32::from(!(matches!(op, OP_SHL | OP_SHR | OP_SAR) && u32::from(x.ops[1].kind) != OPK_IMM))
}

/// Port of C `mov_sink_scan` (src/jit.c:10456): the movs a later shift can absorb, into g_mov_sink_at and
/// g_mov_skip (OCERZ_NO_MOVFUSE=1 or OCERZ_NO_MOVSINK=1 none).
///
/// # Safety
///
/// `insns` and `fl_need` hold `n` entries; under the JIT lock.
pub(super) unsafe fn mov_sink_scan(insns: *const X86Insn, n: i32, fl_need: *const u64) {
    use crate::decode::{OP_MOV, OP_SAR, OP_SHL, OP_SHR, OPK_IMM, OPK_REG};
    // SAFETY: the translator's tables, under the JIT lock.
    let (sink_at, skip) = unsafe { (&mut *G_MOV_SINK_AT.get(), &mut *G_MOV_SKIP.get()) };
    for i in 0..n as usize {
        sink_at[i] = -1;
        skip[i] = 0;
    }
    let dis = cached!(
        bool,
        getenv(c"OCERZ_NO_MOVFUSE").is_some() || getenv(c"OCERZ_NO_MOVSINK").is_some()
    );
    if dis || G_DEFER.load(Relaxed) == 0 {
        return;
    }
    let n = n as usize;
    for i in 0..n.saturating_sub(1) {
        // SAFETY: per the contract.
        let m = unsafe { &*insns.add(i) };
        if u32::from(m.op) != OP_MOV || m.nops != 2 {
            continue;
        }
        let (md, ms) = (&m.ops[0], &m.ops[1]);
        if u32::from(md.kind) != OPK_REG || u32::from(ms.kind) != OPK_REG || md.high8 != 0 || ms.high8 != 0 {
            continue;
        }
        if (md.size != 4 && md.size != 8) || ms.size != md.size || md.reg == ms.reg {
            continue;
        }
        let (dreg, sreg) = (u32::from(md.reg), u32::from(ms.reg));
        if pin_slot(dreg) < 0 || pin_slot(sreg) < 0 {
            continue;
        }
        let rsp = crate::cpu::RSP;
        if rsp_is_ptr() != 0 && (dreg == rsp || sreg == rsp) {
            continue;
        }
        let mut j = i + 2;
        while j < n && j <= i + 5 {
            // SAFETY: per the contract.
            unsafe {
                let t = &*insns.add(j);
                if mov_sink_gap_ok(insns.add(j - 1), dreg, sreg) == 0 {
                    break;
                }
                let mask = if md.size == 8 { 63 } else { 31 };
                if matches!(u32::from(t.op), OP_SHL | OP_SHR | OP_SAR)
                    && u32::from(t.ops[0].kind) == OPK_REG
                    && t.ops[0].high8 == 0
                    && t.ops[0].reg == md.reg
                    && t.ops[0].size == md.size
                    && u32::from(t.ops[1].kind) == OPK_IMM
                    && *fl_need.add(j) == 0
                    && t.ops[1].imm & mask != 0
                {
                    sink_at[j] = i as i16;
                    skip[i] = 1;
                    break;
                }
                if mov_sink_gap_ok(t, dreg, sreg) == 0 {
                    break;
                }
            }
            j += 1;
        }
    }
}

/// C `static uint8_t[256] g_fpb_mmem` (src/jit.c:10484).
pub(super) static G_FPB_MMEM: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[256] g_fpb_marith` (src/jit.c:10484).
pub(super) static G_FPB_MARITH: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_fpb_open` (src/jit.c:10485).
pub(super) static G_FPB_OPEN: AtomicI32 = AtomicI32::new(-1);

/// C `static const int8_t * g_fpb_of` (src/jit.c:10486).
pub(super) static G_FPB_OF: core::sync::atomic::AtomicPtr<i8> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `mem_may_alias` (src/jit.c:10488): whether two 16-byte accesses may overlap.
///
/// # Safety
///
/// All pointers valid.
pub(super) unsafe fn mem_may_alias(
    ia: *const X86Insn,
    a: *const X86Operand,
    ib: *const X86Insn,
    b: *const X86Operand,
) -> i32 {
    // SAFETY: per the contract.
    let (ia, a, ib, b) = unsafe { (&*ia, &*a, &*ib, &*b) };
    let near = |x: i64, y: i64| x < y.wrapping_add(16) && y < x.wrapping_add(16);
    if a.riprel != 0 && b.riprel != 0 {
        let end = |i: &X86Insn, o: &X86Operand| ((i.rip + u64::from(i.len)) as i64).wrapping_add(o.disp);
        return i32::from(near(end(ia, a), end(ib, b)));
    }
    if a.riprel != 0 || b.riprel != 0 {
        return 1;
    }
    if a.base != b.base || a.index != b.index || a.scale != b.scale {
        return 1;
    }
    i32::from(near(a.disp, b.disp))
}

/// C `RK_END` (src/jit.c).
pub(super) const RK_END: i32 = 0;

/// C `RK_DET` (src/jit.c).
pub(super) const RK_DET: i32 = 1;

/// C `RK_STORE` (src/jit.c).
pub(super) const RK_STORE: i32 = 2;

/// C `RK_LOAD` (src/jit.c).
pub(super) const RK_LOAD: i32 = 3;

/// C `RK_MOVE` (src/jit.c).
pub(super) const RK_MOVE: i32 = 4;

/// C `RK_LMOVE` (src/jit.c).
pub(super) const RK_LMOVE: i32 = 5;

/// C `RK_UNPCKH` (src/jit.c).
pub(super) const RK_UNPCKH: i32 = 6;

/// C `RK_UNPCKL` (src/jit.c).
pub(super) const RK_UNPCKL: i32 = 7;

/// Port of C `fpb_region_class` (src/jit.c:10500): how an instruction after a floating-point batch may extend its
/// deferred region (RK_END when it may not).
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn fpb_region_class(in_: *const X86Insn) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    if x.vex != 0 || u32::from(x.seg) != crate::cpu::SEG_NONE || x.nops < 2 {
        return RK_END;
    }
    let (d, sr) = (&x.ops[0], &x.ops[1]);
    let dx = u32::from(d.kind) == OPK_XMM && xmm_is_pinned(u32::from(d.reg)) != 0;
    let sx = u32::from(sr.kind) == OPK_XMM && xmm_is_pinned(u32::from(sr.reg)) != 0;
    let dm = u32::from(d.kind) == OPK_MEM && x.addrsize == 8;
    let sm = u32::from(sr.kind) == OPK_MEM && (sr.riprel != 0 || x.addrsize == 8);
    let pick = |cond: bool, kind: i32| if cond { kind } else { RK_END };
    let load_store = || if dm && sx { RK_STORE } else { pick(dx && sm, RK_LOAD) };
    match u32::from(x.op) {
        OP_UCOMISD | OP_COMISD => pick(dx && sx, RK_DET),
        OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU => {
            if dx && sx {
                RK_MOVE
            } else {
                load_store()
            }
        }
        OP_MOVSDX => {
            if dx && sx {
                RK_LMOVE
            } else {
                load_store()
            }
        }
        OP_MOVLPS | OP_MOVHPS => pick(dm && sx, RK_STORE),
        OP_UNPCKHPD => pick(dx && sx && d.reg == sr.reg, RK_UNPCKH),
        OP_UNPCKLPD => pick(dx && sx && d.reg == sr.reg, RK_UNPCKL),
        _ => RK_END,
    }
}

/// C `static int g_fpb_fast` (src/jit.c:10528).
pub(super) static G_FPB_FAST: AtomicI32 = AtomicI32::new(0);

/// C `static int g_fpb_disabled` (src/jit.c:10529).
pub(super) static G_FPB_DISABLED: AtomicI32 = AtomicI32::new(-1);

/// C `static struct JitOslowMap[256] g_fpbmap` (src/jit.c:10530).
pub(super) static G_FPBMAP: crate::util::RacyCell<[/* struct JitOslowMap */ [u8; 0]; 256]> =
    // SAFETY: all-zero bytes are a valid `[/* struct JitOslowMap */ [u8; 0]; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_fpbmap` (src/jit.c:10531).
pub(super) static G_N_FPBMAP: AtomicI32 = AtomicI32::new(0);

// TODO(port): C macro FPCKPT_OFF = ( ( uint32_t ) offsetof ( OcerzCPU , fp_ckpt ) ) (src/jit.c:10532)

/// C `static int g_fpb_v1_active` (src/jit.c:10536).
pub(super) static G_FPB_V1_ACTIVE: AtomicI32 = AtomicI32::new(0);

/// Port of C `fpb_class` (src/jit.c:10537): whether an instruction can be part of a floating-point batch: 1
/// arithmetic, 2 a full move, 3 a scalar move, 0 not.
///
/// # Safety
///
/// All pointers valid.
pub(super) unsafe fn fpb_class(
    in_: *const X86Insn,
    packed: *mut i32,
    dbl: *mut i32,
    from_mem: *mut i32,
    sqrt_like: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let k = fp_class(&*in_);
        *packed = k.packed;
        *dbl = k.dbl;
        *from_mem = k.from_mem;
        *sqrt_like = k.sq;
        k.c
    }
}

/// Port of C `fpb_scan_v1` (src/jit.c:10579): the first floating-point batching scheme: runs of SSE arithmetic
/// whose NaN checks are done once at the end, with the registers checkpointed first, and then extended over moves,
/// stores and comparisons while the unchecked values do not escape.  `bat` gets each instruction's batch, -1 for
/// none.
///
/// # Safety
///
/// `insns` and `bat` hold `n` entries; under the JIT lock.
pub(super) unsafe fn fpb_scan_v1(insns: *const X86Insn, n: i32, bat: *mut i8) {
    use crate::decode::{OP_JCC, OPK_IMM, OPK_XMM};
    G_N_FPB.store(0, Relaxed);
    G_N_FPB_SITES.store(0, Relaxed);
    let n = n.max(0) as usize;
    // SAFETY: per the contract; the tables are the translator's, under the JIT lock.
    let (ins, bat, member, det, sidechk, mrd, mwr, mmem, marith, fpbs) = unsafe {
        (
            core::slice::from_raw_parts(insns, n),
            core::slice::from_raw_parts_mut(bat, n),
            &mut *G_FPB_MEMBER.get(),
            &mut *G_FPB_DET.get(),
            &mut *G_FPB_SIDECHK.get(),
            &mut *G_FPB_MRD.get(),
            &mut *G_FPB_MWR.get(),
            &mut *G_FPB_MMEM.get(),
            &mut *G_FPB_MARITH.get(),
            &mut *G_FPB.get(),
        )
    };
    bat.fill(-1);
    member[..n].fill(0);
    det[..n].fill(0);
    sidechk[..n].fill(0);
    let mut planned_sites = 0u64;
    let mut disabled = G_FPB_DISABLED.load(Relaxed);
    if disabled < 0 {
        disabled = i32::from(getenv(c"OCERZ_NO_FPBATCH").is_some());
        G_FPB_DISABLED.store(disabled, Relaxed);
    }
    if disabled != 0 || sse_enabled() == 0 || xmm_global_enabled() == 0 {
        return;
    }
    let mut i = 0;
    while i < n {
        if fp_class(&ins[i]).c == 0 {
            i += 1;
            continue;
        }
        let nfpb = G_N_FPB.load(Relaxed);
        let mut j = i;
        let (mut written, mut ckpt, mut full, mut s0, mut d0) = (0u16, 0u16, 0u16, 0u16, 0u16);
        let (mut gain, mut n_arith) = (0i32, 0);
        let mut flow = FpFlow::new();
        while j < n {
            let k = fp_class(&ins[j]);
            if k.c == 0 {
                break;
            }
            let c = k.c;
            let (d, sr) = (&ins[j].ops[0], &ins[j].ops[1]);
            let dr = u32::from(d.reg);
            let dru = dr as usize;
            let dbit = 1u16 << dr;
            let s_xmm = u32::from(sr.kind) == OPK_XMM;
            let srr = u32::from(sr.reg);
            let sbit: u16 = if s_xmm { 1 << srr } else { 0 };
            let mm = is_minmax(ins[j].op);
            if c == 1 && s_xmm && srr != dr && flow.n_edges < 64 && !mm {
                flow.link(srr, dr, j as i32, k.packed != 0, k.dbl != 0, (full, s0, d0));
            }
            if c == 1 {
                flow.taint_dbl[dru] = k.dbl as u8;
            }
            flow.lastw[dru] = j as i32;
            if c != 1 || mm || (k.sq != 0 && !(s_xmm && srr == dr)) {
                flow.lastbreak[dru] = j as i32;
            }
            let mut reads = sbit;
            if c == 1 || c == 3 {
                reads |= dbit;
            }
            if c == 3 && k.from_mem != 0 {
                reads &= !dbit;
            }
            ckpt |= reads & !written;
            mrd[j] = reads;
            mwr[j] = dbit;
            mmem[j] = k.from_mem as u8;
            marith[j] = u8::from(c == 1);
            let (st_full, st_s0, st_d0) = (full & sbit != 0, s0 & sbit != 0, d0 & sbit != 0);
            if c == 1 {
                if k.packed != 0 {
                    full |= dbit;
                    s0 &= !dbit;
                    d0 &= !dbit;
                } else if k.dbl != 0 {
                    d0 |= dbit;
                    s0 &= !dbit;
                } else {
                    s0 |= dbit;
                    d0 &= !dbit;
                }
                if !mm {
                    gain += if k.packed != 0 { 6 } else { 2 };
                    n_arith += 1;
                }
            } else if c == 2 {
                if k.from_mem != 0 {
                    full &= !dbit;
                    s0 &= !dbit;
                    d0 &= !dbit;
                } else {
                    full = (full & !dbit) | if st_full { dbit } else { 0 };
                    s0 = (s0 & !dbit) | if st_s0 { dbit } else { 0 };
                    d0 = (d0 & !dbit) | if st_d0 { dbit } else { 0 };
                }
            } else if k.from_mem != 0 {
                full &= !dbit;
                s0 &= !dbit;
                d0 &= !dbit;
            } else {
                if st_full {
                    full |= dbit;
                }
                if k.dbl != 0 {
                    if st_d0 || st_full {
                        d0 |= dbit;
                    }
                    s0 &= !dbit;
                } else {
                    if st_s0 || st_full {
                        s0 |= dbit;
                    }
                    d0 &= !dbit;
                }
            }
            written |= dbit;
            j += 1;
        }
        // the batch ends at its last arithmetic instruction
        let mut last = j as i32 - 1;
        while last >= i as i32 && fp_class(&ins[last as usize]).c != 1 {
            last -= 1;
        }
        let ckpt_raw = ckpt;
        ckpt &= written;
        if !cached!(bool, getenv(c"OCERZ_NO_FPB_ABSORB").is_some()) {
            for e in &flow.edges[..flow.n_edges] {
                if !flow.absorbs(e, last) {
                    continue;
                }
                let bit = !(1u16 << e.s);
                match e.cls {
                    0 => full &= bit,
                    1 => s0 &= bit,
                    _ => d0 &= bit,
                }
            }
        }
        let nregs = (full | s0 | d0).count_ones() as i32;
        let cost = ckpt.count_ones() as i32 + 3 + nregs;
        if n_arith >= 1 && gain > cost && (nfpb as u64) < FPB_MAX && last >= i as i32 && (full | s0 | d0) != 0 {
            let last = last as usize;
            let fb = &mut fpbs[nfpb as usize];
            fb.first = i as i32;
            fb.last = last as i32;
            fb.ckpt = ckpt;
            fb.ckpt_emit = ckpt;
            fb.written = written;
            fb.dirty_open = 0;
            fb.dblonly = 0;
            fb.full = full;
            fb.s0 = s0;
            fb.d0 = d0;
            fb.gain = gain - cost;
            fb.site = core::ptr::null_mut();
            fb.back = core::ptr::null_mut();
            fb.end = last as i32;
            for k in i..=last {
                bat[k] = nfpb as i8;
                member[k] = 1;
            }
            let dbl_only = s0 == 0 && (0..16).all(|r| full & (1 << r) == 0 || flow.taint_dbl[r] != 0);
            let nodefer = cached!(bool, getenv(c"OCERZ_NO_FPB_DEFER").is_some());
            if dbl_only && !nodefer && G_XLAT_MODE32.load(Relaxed) == 0 {
                // which unchecked value each lane of each register holds (0 none)
                let mut vid = [[0u8; 2]; 16];
                for r in 0..16 {
                    if full & (1 << r) != 0 {
                        vid[r] = [1 + 2 * r as u8, 2 + 2 * r as u8];
                    } else if d0 & (1 << r) != 0 {
                        vid[r][0] = 1 + 2 * r as u8;
                    }
                }
                let live_mask = |vid: &[[u8; 2]; 16]| {
                    (0..16)
                        .filter(|&r| vid[r][0] != 0 || vid[r][1] != 0)
                        .fold(0u16, |m, r| m | 1 << r)
                };
                let (mut rck, mut rwr) = (ckpt_raw, written);
                let mut jj = last + 1;
                let mut cnt = 0;
                let mut left = true;
                let mut det_jcc: i32 = -1;
                while jj < n && cnt < 24 && planned_sites < FPB_SITES_MAX - 2 {
                    let x = &ins[jj];
                    // SAFETY: a valid instruction.
                    let rk = unsafe { fpb_region_class(x) };
                    if rk == RK_END {
                        if u32::from(x.op) != OP_JCC || jj as i32 != det_jcc {
                            break;
                        }
                        let m = live_mask(&vid);
                        sidechk[jj] = m;
                        if m != 0 {
                            planned_sites += 1;
                        }
                        det_jcc = -1;
                        mrd[jj] = 0;
                        mwr[jj] = 0;
                        jj += 1;
                        cnt += 1;
                        continue;
                    }
                    let xr = |o: &X86Operand| {
                        if u32::from(o.kind) == OPK_XMM {
                            u32::from(o.reg)
                        } else {
                            16
                        }
                    };
                    let (dr, sr) = (xr(&x.ops[0]), xr(&x.ops[1]));
                    let bit = |r: u32| 1u32.checked_shl(r).unwrap_or(0) as u16;
                    let (mut reads, mut writes) = (0u16, 0u16);
                    if rk == RK_STORE {
                        let (mut fa, mut conflict, mut shift) = (None, false, false);
                        for k in fb.first as usize..=last {
                            if marith[k] != 0 {
                                fa = Some(k);
                                break;
                            }
                        }
                        for k in fb.first as usize..=last {
                            // SAFETY: both instructions are in the block.
                            if mmem[k] != 0 && unsafe { mem_may_alias(&ins[k], &ins[k].ops[1], x, &x.ops[0]) } != 0 {
                                if marith[k] != 0 || fa.is_none_or(|fa| k >= fa) {
                                    conflict = true;
                                } else {
                                    shift = true;
                                }
                            }
                        }
                        let Some(fa) = fa.filter(|_| !conflict) else { break };
                        if shift {
                            fb.first = fa as i32;
                            rck = 0;
                            rwr = 0;
                            for k in fa..jj {
                                rck |= mrd[k] & !rwr;
                                rwr |= mwr[k];
                            }
                        }
                    }
                    if rk == RK_DET {
                        let mut k = jj + 1;
                        while k < n {
                            // SAFETY: a valid instruction.
                            let rk2 = unsafe { fpb_region_class(&ins[k]) };
                            if rk2 == RK_END || rk2 == RK_DET {
                                break;
                            }
                            k += 1;
                        }
                        let fused = k + 1 < n
                            && u32::from(ins[k].op) == OP_JCC
                            && u32::from(ins[k].ops[0].kind) == OPK_IMM
                            && ins[k].ops[0].imm > ins[k].rip
                            && ins[k].ops[0].imm != ins[0].rip
                            // SAFETY: the block's instructions.
                            && unsafe { comis_fuse_producer(insns, k as i32) } == jj as i32;
                        let lane0 = |r: u32| vid.get(r as usize).map_or(0, |v| v[0]);
                        let (ida, idb) = (lane0(dr), lane0(sr));
                        for v in &mut vid {
                            for l in v {
                                if *l != 0 && (*l == ida || *l == idb) {
                                    *l = 0;
                                }
                            }
                        }
                        det[jj] = if fused { 1 } else { 2 };
                        planned_sites += 1;
                        det_jcc = if fused { k as i32 } else { -1 };
                        reads = bit(dr) | bit(sr);
                    } else {
                        let (d, s) = (dr as usize & 15, sr as usize & 15);
                        match rk {
                            RK_STORE => reads = bit(sr),
                            RK_LOAD => {
                                writes = bit(dr);
                                vid[d] = [0, 0];
                            }
                            RK_MOVE => {
                                reads = bit(sr);
                                writes = bit(dr);
                                vid[d] = vid[s];
                            }
                            RK_LMOVE => {
                                reads = bit(sr) | bit(dr);
                                writes = bit(dr);
                                vid[d][0] = vid[s][0];
                            }
                            RK_UNPCKH => {
                                reads = bit(dr);
                                writes = bit(dr);
                                vid[d][0] = vid[d][1];
                            }
                            RK_UNPCKL => {
                                reads = bit(dr);
                                writes = bit(dr);
                                vid[d][1] = vid[d][0];
                            }
                            _ => {}
                        }
                    }
                    rck |= reads & !rwr;
                    rwr |= writes;
                    mrd[jj] = reads;
                    mwr[jj] = writes;
                    jj += 1;
                    cnt += 1;
                    let m = live_mask(&vid);
                    if m == 0 && (det_jcc < 0 || rk != RK_DET) {
                        left = false;
                        break;
                    }
                }
                if jj - 1 > last {
                    fb.end = jj as i32 - 1;
                    fb.ckpt = rck & rwr;
                    fb.written = rwr;
                    fb.full = if left { live_mask(&vid) } else { 0 };
                    fb.s0 = 0;
                    fb.d0 = 0;
                    for k in last + 1..jj {
                        bat[k] = nfpb as i8;
                    }
                    for k in i..fb.first as usize {
                        bat[k] = -1;
                        member[k] = 0;
                    }
                }
            }
            let end = fb.end;
            G_N_FPB.store(nfpb + 1, Relaxed);
            if end > last as i32 {
                j = end as usize + 1;
            }
        }
        i = j;
    }
}

/// C `K2_END` (src/jit.c).
pub(super) const K2_END: i32 = 0;

/// C `K2_ARITH` (src/jit.c).
pub(super) const K2_ARITH: i32 = 1;

/// C `K2_MOVE` (src/jit.c).
pub(super) const K2_MOVE: i32 = 2;

/// C `K2_LMOVE` (src/jit.c).
pub(super) const K2_LMOVE: i32 = 3;

/// C `K2_STORE` (src/jit.c).
pub(super) const K2_STORE: i32 = 4;

/// C `K2_ZERO` (src/jit.c).
pub(super) const K2_ZERO: i32 = 5;

/// C `K2_UNPCKH` (src/jit.c).
pub(super) const K2_UNPCKH: i32 = 6;

/// C `K2_UNPCKL` (src/jit.c).
pub(super) const K2_UNPCKL: i32 = 7;

/// C `K2_DUP` (src/jit.c).
pub(super) const K2_DUP: i32 = 8;

/// C `K2_DET` (src/jit.c).
pub(super) const K2_DET: i32 = 9;

/// C `K2_SHUF` (src/jit.c).
pub(super) const K2_SHUF: i32 = 10;

/// Port of C `fpb2_kind` (src/jit.c:10787): how an instruction takes part in the second batching scheme.
///
/// # Safety
///
/// All pointers valid.
pub(super) unsafe fn fpb2_kind(
    in_: *const X86Insn,
    packed: *mut i32,
    dbl: *mut i32,
    from_mem: *mut i32,
    sq: *mut i32,
    lane_only: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let k = fp_kind2(&*in_);
        *packed = k.packed;
        *dbl = k.dbl;
        *from_mem = k.from_mem;
        *sq = k.sq;
        *lane_only = k.lane_only;
        k.c
    }
}

/// Port of C `fpb2_usedef` (src/jit.c:10837): the XMM registers an instruction reads and those it wholly
/// overwrites.
///
/// # Safety
///
/// All pointers valid.
pub(super) unsafe fn fpb2_usedef(in_: *const X86Insn, use_: *mut u16, kill: *mut u16) {
    // SAFETY: per the contract.
    unsafe {
        let (u, k) = fp_usedef(&*in_);
        *use_ = u;
        *kill = k;
    }
}

/// Port of C `fpb2_gpr_after_ok` (src/jit.c:10874): whether an instruction after a batch in a self loop leaves the
/// batch's address registers alone.
///
/// # Safety
///
/// `in_` valid.
pub(super) unsafe fn fpb2_gpr_after_ok(in_: *const X86Insn, gprs: u16) -> i32 {
    use crate::decode::*;
    // SAFETY: per the contract.
    let x = unsafe { &*in_ };
    match u32::from(x.op) {
        op @ (OP_JCC | OP_JMP | OP_NOP | OP_CMP | OP_TEST) => {
            i32::from(x.nops == 0 || u32::from(x.ops[0].kind) != OPK_MEM || op == OP_CMP || op == OP_TEST)
        }
        OP_ADD | OP_SUB | OP_INC | OP_DEC | OP_AND | OP_OR | OP_XOR | OP_LEA | OP_MOV | OP_SHL | OP_SHR | OP_SAR
        | OP_NEG | OP_NOT | OP_MOVZX | OP_MOVSX | OP_CMOVCC | OP_SETCC => {
            i32::from(x.nops >= 1 && u32::from(x.ops[0].kind) == OPK_REG && gprs & (1 << (x.ops[0].reg & 15)) == 0)
        }
        _ => 0,
    }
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
    let i = i as usize;
    // SAFETY: the translator's tables, under the JIT lock.
    unsafe {
        (*G_FPB_UNDO.get())[i] = 0;
        (*G_FPB_UNDO_SIZE.get())[i] = 0;
        (*G_FPB_UNDO_DONE.get())[i] = 0;
        (*G_FPB_UNDO_LD.get())[i] = 0;
        (*G_FPB_UNDO_LDSZ.get())[i] = 0;
        (*G_FPB_UNDO_LDST.get())[i] = -1;
        (*G_FPB_UNDO_FROM.get())[i] = -1;
    }
}

/// Port of C `mem_same` (src/jit.c:10899): whether two operands name the same address.
///
/// # Safety
///
/// Both valid.
pub(super) unsafe fn mem_same(a: *const X86Operand, b: *const X86Operand) -> i32 {
    // SAFETY: per the contract.
    let (a, b) = unsafe { (&*a, &*b) };
    i32::from(
        a.riprel == 0
            && b.riprel == 0
            && a.base == b.base
            && a.index == b.index
            && a.scale == b.scale
            && a.disp == b.disp,
    )
}

/// C `static uint16_t g_fpb_exit_mask` (src/jit.c:10904).
pub(super) static G_FPB_EXIT_MASK: AtomicU16 = AtomicU16::new(0);

/// C `static int g_fpb_exit_batch` (src/jit.c:10905).
pub(super) static G_FPB_EXIT_BATCH: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_fpb_exit_end` (src/jit.c:10905).
pub(super) static G_FPB_EXIT_END: AtomicI32 = AtomicI32::new(-1);

/// Port of C `fpb2_membits` (src/jit.c:10906): the general registers an address uses.
///
/// # Safety
///
/// `m` valid.
pub(super) unsafe fn fpb2_membits(m: *const X86Operand) -> u16 {
    // SAFETY: per the contract.
    let m = unsafe { &*m };
    let mut g = 0u16;
    for r in [m.base, m.index] {
        if u32::from(r) != crate::cpu::REG_NONE {
            g |= 1 << (r & 15);
        }
    }
    g
}

/// C `static int g_l0_fixed` (src/jit.c:10913).
pub(super) static G_L0_FIXED: AtomicI32 = AtomicI32::new(0);

/// Port of C `lane_reserve` (src/jit.c:10914): a low-lane vector register set aside for the block, -1 for none.
pub(super) fn lane_reserve() -> i32 {
    let used = G_LANE_USED.load(Relaxed);
    let Some(lane) = (0..L0_NLANES as i32).rev().find(|&k| used & (1 << k) == 0) else {
        return -1;
    };
    if G_L0_FIXED.load(Relaxed) == 0 {
        let n = G_L0_NLANES.load(Relaxed);
        if lane != n - 1 || n <= 4 {
            return -1;
        }
        G_L0_NLANES.store(n - 1, Relaxed);
    }
    G_LANE_USED.fetch_or(1 << lane, Relaxed);
    4 + lane
}

/// Port of C `fpb_undo_lane` (src/jit.c:10926): the vector register that saves the `slot`th undone store.
pub(super) fn fpb_undo_lane(slot: i32) -> i32 {
    // SAFETY: the translator's table, under the JIT lock.
    let vregs = unsafe { &mut *G_UNDO_VREG.get() };
    loop {
        let n = G_N_UNDO_LANES.load(Relaxed);
        if slot < n {
            return i32::from(vregs[slot as usize]);
        }
        if n as u64 >= FPB_UNDO_MAX {
            return -1;
        }
        let v = lane_reserve();
        if v < 0 {
            return -1;
        }
        vregs[n as usize] = v as i8;
        G_N_UNDO_LANES.store(n + 1, Relaxed);
    }
}

/// Port of C `fpb2_undo_ok` (src/jit.c:10936): whether a store inside a batch can be undone (OCERZ_FPB_NOUNDO=1
/// never).
///
/// # Safety
///
/// Both valid.
pub(super) unsafe fn fpb2_undo_ok(in_: *const X86Insn, m: *const X86Operand, size: i32) -> i32 {
    use crate::cpu::{REG_NONE, RSP};
    let dis = cached!(bool, getenv(c"OCERZ_FPB_NOUNDO").is_some());
    if dis || vec_tso_relaxed() == 0 || mem_fast_forms_ok() == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    let (x, m) = unsafe { (&*in_, &*m) };
    if u32::from(x.seg) != crate::cpu::SEG_NONE || x.addrsize != 8 || m.riprel != 0 {
        return 0;
    }
    let (base, index) = (u32::from(m.base), u32::from(m.index));
    if base == REG_NONE || pin_slot(base) < 0 {
        return 0;
    }
    if index != REG_NONE && pin_slot(index) < 0 {
        return 0;
    }
    if rsp_is_ptr() != 0 && (base == RSP || index == RSP) {
        return 0;
    }
    i32::from(disp64_scaled(m.disp, size) || disp64_near(m.disp))
}

/// Port of C `fpb_scan_v2` (src/jit.c:10948): the second floating-point batching scheme: batches that may hold
/// stores (checked or undone) and fused comparisons, checking only the registers that are still live and unchecked
/// at their end.
///
/// # Safety
///
/// `insns` and `bat` hold `n` entries; under the JIT lock.
pub(super) unsafe fn fpb_scan_v2(insns: *const X86Insn, n: i32, bat: *mut i8) {
    use crate::decode::{OP_JCC, OP_JMP, OP_MOVHPS, OP_VFMA_FIRST, OP_VFMA_LAST, OPK_IMM, OPK_XMM, VEX_NDS};
    G_N_FPB.store(0, Relaxed);
    G_N_FPB_SITES.store(0, Relaxed);
    G_FPB_EXIT_MASK.store(0, Relaxed);
    G_FPB_EXIT_BATCH.store(-1, Relaxed);
    G_FPB_EXIT_END.store(-1, Relaxed);
    let n = n.max(0) as usize;
    // SAFETY: per the contract; the tables are the translator's, under the JIT lock.
    let (ins, bat, mut t, fpbs) = unsafe {
        (
            core::slice::from_raw_parts(insns, n),
            core::slice::from_raw_parts_mut(bat, n),
            Fpb2Tables {
                member: &mut *G_FPB_MEMBER.get(),
                det: &mut *G_FPB_DET.get(),
                sidechk: &mut *G_FPB_SIDECHK.get(),
                mrd: &mut *G_FPB_MRD.get(),
                mwr: &mut *G_FPB_MWR.get(),
                mmem: &mut *G_FPB_MMEM.get(),
                marith: &mut *G_FPB_MARITH.get(),
                mstore: &mut *G_FPB_MSTORE.get(),
                stchk: &mut *G_FPB_STCHK.get(),
                stlane: &mut *G_FPB_STLANE.get(),
                stdbl: &mut *G_FPB_STDBL.get(),
                live: &mut *G_FPB_LIVE.get(),
                undo: &mut *G_FPB_UNDO.get(),
                undo_size: &mut *G_FPB_UNDO_SIZE.get(),
                undo_ld: &mut *G_FPB_UNDO_LD.get(),
                undo_ldsz: &mut *G_FPB_UNDO_LDSZ.get(),
                undo_ldst: &mut *G_FPB_UNDO_LDST.get(),
                undo_from: &mut *G_FPB_UNDO_FROM.get(),
            },
            &mut *G_FPB.get(),
        )
    };
    bat.fill(-1);
    for i in 0..n {
        t.member[i] = 0;
        t.det[i] = 0;
        t.sidechk[i] = 0;
        t.stchk[i] = 0;
        t.stlane[i] = 0;
        t.stdbl[i] = 0;
        t.live[i] = 0xffff;
        fpb_undo_clear(i as i32);
    }
    let mut disabled = G_FPB_DISABLED.load(Relaxed);
    if disabled < 0 {
        disabled = i32::from(getenv(c"OCERZ_NO_FPBATCH").is_some());
        G_FPB_DISABLED.store(disabled, Relaxed);
    }
    if disabled != 0 || sse_enabled() == 0 || xmm_global_enabled() == 0 || n == 0 {
        return;
    }
    let tail = &ins[n - 1];
    let selfloop = matches!(u32::from(tail.op), OP_JCC | OP_JMP)
        && tail.nops == 1
        && u32::from(tail.ops[0].kind) == OPK_IMM
        && tail.ops[0].imm == ins[0].rip;
    let mut uses = [0u16; JIT_MAX_BLOCK_INSNS as usize];
    let mut kills = [0u16; JIT_MAX_BLOCK_INSNS as usize];
    let mut wr = [0u16; JIT_MAX_BLOCK_INSNS as usize];
    for i in 0..n {
        (uses[i], kills[i]) = fp_usedef(&ins[i]);
        let d = &ins[i].ops[0];
        wr[i] = if ins[i].nops > 0 && u32::from(d.kind) == OPK_XMM && d.reg < 16 {
            1 << d.reg
        } else {
            0
        };
        if u32::from(ins[i].op) == OP_JCC && !(selfloop && i == n - 1) {
            uses[i] = 0xffff;
        }
    }
    let mut live_in0 = 0u16;
    for _ in 0..4 {
        let mut cur = if selfloop { live_in0 } else { 0xffff };
        for i in (0..n).rev() {
            t.live[i] = cur;
            cur = uses[i] | (cur & !kills[i]);
        }
        if !selfloop || cur == live_in0 {
            break;
        }
        live_in0 = cur;
    }
    let mut planned_sites = 0i64;
    let sites_max = FPB_SITES_MAX as i64;
    let mut i = 0usize;
    while i < n {
        let k0 = fp_kind2(&ins[i]).c;
        if k0 != K2_ARITH && k0 != K2_MOVE && k0 != K2_LMOVE {
            i += 1;
            continue;
        }
        let nfpb = G_N_FPB.load(Relaxed);
        let mut j = i;
        let (mut written, mut ckpt, mut full, mut s0, mut d0) = (0u16, 0u16, 0u16, 0u16, 0u16);
        let (mut gprs, mut everf) = (0u16, 0u16);
        let (mut gain, mut n_arith, mut cost_extra, mut sites) = (0i32, 0, 0i32, 0i64);
        let mut flow = FpFlow::new();
        let mut loads = [0usize; 64];
        let mut loadsz = [0i32; 64];
        let mut nload = 0;
        let mut stores = [0usize; 64];
        let mut nstore = 0;
        let mut nundo = 0i32;
        let mut st_at = [0usize; 16];
        let mut st_cls = [0i32; 16];
        let mut nst = 0;
        let mut det_j: Option<usize> = None;
        let mut n_fma = 0;
        while j < n {
            let x = &ins[j];
            let k2 = fp_kind2(x);
            let k = k2.c;
            if fpb2_debug_stop(ins[0].rip, j) {
                break;
            }
            if let Some(dj) = det_j {
                if u32::from(x.op) == OP_JCC
                    && j + 1 < n
                    && u32::from(x.ops[0].kind) == OPK_IMM
                    && x.ops[0].imm != ins[0].rip
                    // SAFETY: the block's instructions.
                    && unsafe { comis_fuse_producer(insns, j as i32) } == dj as i32
                {
                    t.det[dj] = 1;
                    t.sidechk[j] = full | s0 | d0;
                    t.mrd[j] = 0;
                    t.mwr[j] = 0;
                    t.mmem[j] = 0;
                    t.marith[j] = 0;
                    sites += 2;
                    det_j = None;
                    j += 1;
                    continue;
                }
                j = dj;
                break;
            }
            if k == K2_END {
                break;
            }
            if planned_sites + sites + 4 >= sites_max {
                break;
            }
            let (d, sr) = (&x.ops[0], &x.ops[1]);
            let xr = |o: &X86Operand| {
                if u32::from(o.kind) == OPK_XMM {
                    u32::from(o.reg)
                } else {
                    16
                }
            };
            let (dr, srr) = (xr(d), xr(sr));
            let bit = |r: u32| if r < 16 { 1u16 << r } else { 0 };
            let (sbit, dbit) = (bit(srr), bit(dr));
            let (mut reads, mut writes) = (0u16, 0u16);
            let mut is_mem = false;
            let dbl = k2.dbl != 0;
            let from_mem = k2.from_mem != 0;
            let lane_only = k2.lane_only != 0;
            if k == K2_STORE {
                // SAFETY: both instructions are in the block.
                let conflict = loads[..nload]
                    .iter()
                    .any(|&l| unsafe { mem_may_alias(&ins[l], &ins[l].ops[1], x, &x.ops[0]) } != 0);
                let usz = if lane_only {
                    if dbl { 8 } else { 4 }
                } else if u32::from(x.op) == OP_MOVHPS {
                    8
                } else {
                    16
                };
                if conflict {
                    if nundo as u64 >= FPB_UNDO_MAX
                        || nstore >= 64
                        // SAFETY: the instruction and its destination.
                        || unsafe { fpb2_undo_ok(x, d, usz) } == 0
                        || fpb_undo_lane(nundo) < 0
                    {
                        break;
                    }
                    nundo += 1;
                    t.undo[j] = nundo as u8;
                    t.undo_size[j] = usz as u8;
                    // an earlier load of the same address, untouched since, already holds the old value
                    let reuse = (0..nload).rev().find(|&q| {
                        let l = loads[q];
                        if loadsz[q] < usz
                            || u32::from(ins[l].seg) != crate::cpu::SEG_NONE
                            || ins[l].addrsize != 8
                            || t.undo_ld[l] != 0
                        {
                            return false;
                        }
                        // SAFETY: operands of the block's instructions.
                        unsafe {
                            mem_same(&ins[l].ops[1], d) != 0
                                && !stores[..nstore].iter().any(|&s| {
                                    s > l && mem_may_alias(&ins[l], &ins[l].ops[1], &ins[s], &ins[s].ops[0]) != 0
                                })
                        }
                    });
                    if let Some(q) = reuse {
                        let l = loads[q];
                        t.undo_ld[l] = nundo as u8;
                        t.undo_ldsz[l] = loadsz[q] as u8;
                        t.undo_ldst[l] = j as i16;
                        t.undo_from[j] = l as i16;
                        cost_extra += 1;
                    } else {
                        cost_extra += 2;
                    }
                }
                if nstore < 64 {
                    stores[nstore] = j;
                    nstore += 1;
                }
                // SAFETY: the destination operand.
                gprs |= unsafe { fpb2_membits(d) };
                reads = sbit;
                if (full | s0 | d0) & sbit != 0 {
                    if nst < 16 {
                        st_at[nst] = j;
                        st_cls[nst] = if lane_only {
                            if dbl { 3 } else { 2 }
                        } else if full & sbit != 0 {
                            1
                        } else if d0 & sbit != 0 {
                            3
                        } else {
                            2
                        };
                        nst += 1;
                    }
                    t.stchk[j] = sbit;
                    if lane_only {
                        t.stlane[j] = 1;
                        t.stdbl[j] = dbl as u8;
                        cost_extra += 2;
                    } else {
                        cost_extra += 3;
                        full &= !sbit;
                    }
                    d0 &= !sbit;
                    s0 &= !sbit;
                    sites += 1;
                }
            } else if k == K2_DET {
                if j + 1 >= n {
                    break;
                }
                reads = sbit | dbit;
                det_j = Some(j);
            } else {
                if u32::from(sr.kind) == crate::decode::OPK_MEM {
                    if nload >= 64 {
                        break;
                    }
                    loadsz[nload] = match k {
                        K2_MOVE | K2_SHUF => 16,
                        K2_LMOVE => {
                            if dbl {
                                8
                            } else {
                                4
                            }
                        }
                        K2_DUP => 8,
                        K2_ARITH => {
                            if k2.packed != 0 {
                                16
                            } else if dbl {
                                8
                            } else {
                                4
                            }
                        }
                        _ => 0,
                    };
                    loads[nload] = j;
                    nload += 1;
                    // SAFETY: the source operand.
                    gprs |= unsafe { fpb2_membits(sr) };
                    is_mem = true;
                }
                let dru = (dr & 15) as usize;
                // clears or sets the destination in all three value masks
                let clear = |full: &mut u16, s0: &mut u16, d0: &mut u16| {
                    *full &= !dbit;
                    *s0 &= !dbit;
                    *d0 &= !dbit;
                };
                let carry = |m: u16, from: u16| (m & !dbit) | if from != 0 { dbit } else { 0 };
                match k {
                    K2_ARITH => {
                        let mm = is_minmax(x.op);
                        let op = u32::from(x.op);
                        let fma = (OP_VFMA_FIRST..=OP_VFMA_LAST).contains(&op);
                        n_fma += i32::from(fma);
                        let has_nds = u64::from(x.vex) & VEX_NDS != 0;
                        let nds = has_nds && !fma;
                        let vr = if has_nds { u32::from(x.vvvv & 15) } else { dr };
                        let vbit = 1u16 << (vr & 15);
                        for sx in [srr, if has_nds { vr } else { 16 }] {
                            if sx >= 16 || sx == dr || mm || flow.n_edges >= 64 {
                                continue;
                            }
                            flow.link(sx, dr, j as i32, k2.packed != 0, dbl, (full, s0, d0));
                        }
                        flow.taint_dbl[dru] = dbl as u8;
                        if !dbl {
                            everf |= dbit;
                        } else {
                            everf &= !dbit;
                        }
                        if mm || (k2.sq != 0 && srr != dr) {
                            flow.lastbreak[dru] = j as i32;
                        }
                        reads = sbit | vbit | if fma { dbit } else { 0 };
                        writes = dbit;
                        if k2.packed != 0 {
                            full |= dbit;
                            s0 &= !dbit;
                            d0 &= !dbit;
                        } else {
                            if nds {
                                full = carry(full, full & vbit);
                            }
                            if dbl {
                                d0 |= dbit;
                                s0 &= !dbit;
                            } else {
                                s0 |= dbit;
                                d0 &= !dbit;
                            }
                        }
                        if !mm {
                            gain += if k2.packed != 0 { 6 } else { 2 };
                            n_arith += 1;
                        }
                    }
                    K2_MOVE => {
                        reads = sbit;
                        writes = dbit;
                        flow.lastbreak[dru] = j as i32;
                        if from_mem {
                            clear(&mut full, &mut s0, &mut d0);
                            everf &= !dbit;
                        } else {
                            everf = carry(everf, everf & sbit);
                            full = carry(full, full & sbit);
                            s0 = carry(s0, s0 & sbit);
                            d0 = carry(d0, d0 & sbit);
                            flow.taint_dbl[dru] = flow.taint_dbl[(srr & 15) as usize];
                        }
                    }
                    K2_LMOVE => {
                        reads = sbit | if from_mem { 0 } else { dbit };
                        writes = dbit;
                        flow.lastbreak[dru] = j as i32;
                        if !dbl || everf & sbit != 0 {
                            everf |= dbit;
                        }
                        if from_mem {
                            clear(&mut full, &mut s0, &mut d0);
                            if dbl {
                                everf &= !dbit;
                            }
                        } else {
                            if full & sbit != 0 {
                                full |= dbit;
                            }
                            if dbl {
                                d0 = carry(d0, (d0 | full) & sbit);
                                s0 &= !dbit;
                            } else {
                                s0 = carry(s0, (s0 | full) & sbit);
                                d0 &= !dbit;
                            }
                            flow.taint_dbl[dru] = dbl as u8;
                        }
                    }
                    K2_ZERO => {
                        writes = dbit;
                        flow.lastbreak[dru] = j as i32;
                        clear(&mut full, &mut s0, &mut d0);
                        everf &= !dbit;
                    }
                    K2_UNPCKH => {
                        reads = sbit | dbit;
                        writes = dbit;
                        flow.lastbreak[dru] = j as i32;
                        if full & (sbit | dbit) != 0 {
                            full |= dbit;
                            d0 &= !dbit;
                            s0 &= !dbit;
                        } else {
                            clear(&mut full, &mut s0, &mut d0);
                        }
                    }
                    K2_UNPCKL => {
                        reads = sbit | dbit;
                        writes = dbit;
                        flow.lastbreak[dru] = j as i32;
                        if (full | d0 | s0) & sbit != 0 {
                            full |= dbit;
                            d0 &= !dbit;
                            s0 &= !dbit;
                        }
                    }
                    K2_DUP => {
                        reads = sbit;
                        writes = dbit;
                        flow.lastbreak[dru] = j as i32;
                        everf = carry(everf, if from_mem { 0 } else { everf & sbit });
                        if !from_mem && (full | d0 | s0) & sbit != 0 {
                            full |= dbit;
                            d0 &= !dbit;
                            s0 &= !dbit;
                        } else {
                            clear(&mut full, &mut s0, &mut d0);
                        }
                    }
                    K2_SHUF => {
                        let vb2 = if u64::from(x.vex) & VEX_NDS != 0 {
                            1u16 << (x.vvvv & 15)
                        } else {
                            dbit
                        };
                        reads = sbit | vb2;
                        writes = dbit;
                        flow.lastbreak[dru] = j as i32;
                        let srcs2 = sbit | vb2;
                        everf = carry(everf, everf & srcs2);
                        if (full | d0 | s0) & srcs2 != 0 {
                            full |= dbit;
                            d0 &= !dbit;
                            s0 &= !dbit;
                        } else {
                            clear(&mut full, &mut s0, &mut d0);
                        }
                    }
                    _ => {}
                }
                if dr < 16 {
                    flow.lastw[dru] = j as i32;
                }
            }
            ckpt |= reads & !written;
            written |= writes;
            t.mrd[j] = reads;
            t.mwr[j] = writes;
            t.mmem[j] = u8::from(is_mem);
            t.marith[j] = u8::from(k == K2_ARITH);
            t.mstore[j] = u8::from(k == K2_STORE);
            j += 1;
        }
        if let Some(dj) = det_j {
            j = dj;
        }
        let mut end = j as i64 - 1;
        // trailing stores are left out of the batch
        while end > i as i64 && t.mstore[end as usize] != 0 {
            let e = end as usize;
            if t.undo[e] != 0 {
                cost_extra -= t.drop_undo(e);
                nundo -= 1;
            }
            if t.stchk[e] != 0 {
                let sb = t.stchk[e];
                cost_extra -= if t.stlane[e] != 0 { 2 } else { 3 };
                sites -= 1;
                t.stchk[e] = 0;
                t.stlane[e] = 0;
                if let Some(q) = (0..nst).find(|&q| st_at[q] == e) {
                    match st_cls[q] {
                        1 => full |= sb,
                        3 => d0 |= sb,
                        _ => s0 |= sb,
                    }
                    nst = q;
                }
            }
            end -= 1;
        }
        if end < i as i64 || n_arith < 1 {
            t.unmark(i..j.min(n));
            i = if j > i { j } else { i + 1 };
            continue;
        }
        let end = end as usize;
        t.unmark(end + 1..j);
        ckpt &= written;
        let tainted = full | s0 | d0;
        let live = t.live[end];
        let mut wr_after = 0u16;
        let mut exit_ok = selfloop;
        for m in end + 1..n {
            wr_after |= wr[m];
            // SAFETY: a valid instruction.
            if exit_ok && unsafe { fpb2_gpr_after_ok(&ins[m], gprs) } == 0 {
                exit_ok = false;
            }
        }
        let mut tt = tainted & live;
        let rest = tainted & !tt & !wr_after;
        let mut exitchk = 0u16;
        if exit_ok {
            exitchk = rest;
        } else {
            tt |= rest;
        }
        let (mut tf, mut ts, mut td) = (full & tt, s0 & tt, d0 & tt);
        for q in 0..nst {
            let sj = st_at[q];
            if sj > end {
                break;
            }
            let sb = t.stchk[sj];
            if (sj + 1..=end).any(|m| t.mwr[m] & sb != 0) {
                continue;
            }
            if sj == end && (tt | exitchk) == 0 {
                if t.undo[sj] != 0 {
                    cost_extra -= t.drop_undo(sj);
                    nundo -= 1;
                }
                continue;
            }
            cost_extra -= if t.stlane[sj] != 0 { 2 } else { 3 };
            sites -= 1;
            t.stchk[sj] = 0;
            t.stlane[sj] = 0;
            match st_cls[q] {
                1 => tf |= sb,
                3 => td |= sb,
                _ => ts |= sb,
            }
            tt |= sb;
        }
        if crate::cpu::afp() != 0 && n_fma == 0 {
            t.unmark(i..end + 1);
            tt = 0;
            tf = 0;
            ts = 0;
            td = 0;
            exitchk = 0;
            ckpt = 0;
            sites = 0;
            cost_extra = 0;
            nundo = 0;
        }
        let mut u = tt | exitchk;
        let mut changed = true;
        while changed {
            changed = false;
            for e in &flow.edges[..flow.n_edges] {
                if e.s == e.d || e.t > end as i32 {
                    continue;
                }
                if flow.lastbreak[usize::from(e.d)] > e.t || flow.lastw[usize::from(e.s)] > e.t {
                    continue;
                }
                if u & (1 << e.d) == 0 {
                    continue;
                }
                let sbit = 1u16 << e.s;
                if e.cls == 0 {
                    if tf & sbit != 0 {
                        tf &= !sbit;
                        changed = true;
                    }
                } else if e.cls == 1 {
                    if ts & sbit != 0 && tf & sbit == 0 {
                        ts &= !sbit;
                        changed = true;
                    }
                } else if td & sbit != 0 && tf & sbit == 0 {
                    td &= !sbit;
                    changed = true;
                }
                if exitchk & sbit != 0 && (e.cls == 0 || full & sbit == 0) {
                    exitchk &= !sbit;
                    changed = true;
                }
                u = tf | ts | td | exitchk;
            }
        }
        let nregs = (tf | ts | td).count_ones() as i32;
        let cost = ckpt.count_ones() as i32 + if nregs != 0 { 3 + nregs } else { 0 } + cost_extra;
        if gain > cost && (nfpb as u64) < FPB_MAX && planned_sites + sites + 2 < sites_max {
            let fb = &mut fpbs[nfpb as usize];
            fb.first = i as i32;
            fb.last = end as i32;
            fb.end = end as i32;
            fb.ckpt = ckpt;
            fb.ckpt_emit = ckpt;
            fb.written = written;
            fb.dirty_open = 0;
            fb.full = tf;
            fb.s0 = ts;
            fb.d0 = td;
            fb.gain = gain - cost;
            fb.dblonly = written & !everf;
            fb.site = core::ptr::null_mut();
            fb.back = core::ptr::null_mut();
            for q in i..=end {
                bat[q] = nfpb as i8;
                t.member[q] = t.marith[q];
            }
            if env_set!(c"OCERZ_FPB_DBGPRINT") {
                diag!(
                    "FPB rip={} batch {nfpb} [{i}..{end}] ckpt={ckpt:04x} written={written:04x} Tf={tf:04x} Ts={ts:04x} Td={td:04x} exit={exitchk:04x} tainted={tainted:04x} live={live:04x} undo={nundo}\n",
                    Hx(ins[0].rip)
                );
            }
            if exitchk != 0 {
                G_FPB_EXIT_MASK.store(exitchk, Relaxed);
                G_FPB_EXIT_BATCH.store(nfpb, Relaxed);
                G_FPB_EXIT_END.store(end as i32, Relaxed);
                sites += 1;
            }
            planned_sites += sites + 1;
            G_N_FPB.store(nfpb + 1, Relaxed);
        } else {
            t.unmark(i..end + 1);
        }
        i = end + 1;
    }
}

/// A garm (out-of-line guard arm) entry for the top strip's three-range guard, branching at `site`; false when the
/// table is full.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn top_strip_arm(b: *mut A64Buf, addr_reg: i32, done_low: *mut u32) -> bool {
    let n = G_N_GARM.load(Relaxed);
    if n as u64 >= GUARD_ARMS_MAX {
        return false;
    }
    // SAFETY: per the contract.
    unsafe {
        let arm = &mut (*G_GARM.get())[n as usize];
        arm.site = a64_label(b);
        a64_cbnz(b, 1, JTT, 0);
        arm.back = a64_label(b);
        arm.reg = addr_reg;
        arm.idx = G_CUR_INSN_IDX.load(Relaxed);
        arm.kind = 0;
        G_N_GARM.store(n + 1, Relaxed);
        a64_patch_b(done_low, a64_label(b));
    }
    true
}

/// Records the constant guest address the next ordered access is at.
fn set_const_ea(ga: u64) {
    G_CONST_EA.store(ga, Relaxed);
    G_CONST_EA_VALID.store(1, Relaxed);
}

/// Adds the commpage's host delta to the guest address in `addr_reg`.
///
/// # Safety
///
/// As [`emit_commpage_guard`].
unsafe fn emit_commpage_rebase(b: *mut A64Buf, addr_reg: i32) {
    let delta = (crate::mem::COMMPAGE.load(Relaxed) as u64)
        .wrapping_sub(crate::mem::COMMPAGE_LO)
        .wrapping_sub(crate::mem::GUEST_BASE.load(Relaxed));
    // SAFETY: per the contract.
    unsafe {
        tc_imm64(b, JTU, TCR_COMMPAGE as i32, 0, delta);
        a64_add_reg(b, 1, addr_reg, addr_reg, JTU, 0);
    }
}

/// `rd` = the host address of the pinned guest register `greg`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_hoist_base(b: *mut A64Buf, rd: i32, greg: i32) {
    let bs = pin_slot(greg as u32);
    assert!(bs >= 0);
    // SAFETY: per the contract.
    unsafe {
        if jgb_usable() != 0 {
            a64_add_reg(b, 1, rd, JGB, pin_hreg(bs), 0);
        } else {
            a64_mov_imm64(b, rd, crate::mem::GUEST_BASE.load(Relaxed));
            a64_add_reg(b, 1, rd, rd, pin_hreg(bs), 0);
        }
    }
}

/// Whether ordered accesses may be plain here: the block or operand is exempt, or the hardware orders them.
fn access_plain() -> bool {
    G_PLAIN_MEM.load(Relaxed) != 0 || G_EA_PLAIN.load(Relaxed) != 0 || hw_tso_ordered() != 0
}

/// The known alignment of a constant address about to be accessed, which is consumed.
fn take_const_ea_aligned(size: i32) -> bool {
    if G_CONST_EA_VALID.load(Relaxed) == 0 {
        return false;
    }
    G_CONST_EA_VALID.store(0, Relaxed);
    G_CONST_EA.load(Relaxed) & (size - 1) as u64 == 0
}

/// Whether there is room to move an unaligned access's slow path out of line.
fn oslow_room() -> bool {
    G_NO_OOLSLOW.load(Relaxed) == 0 && (G_N_OSLOW.load(Relaxed) as u64) < OSLOW_MAX
}

/// Records an out-of-line slow path branching from `bne` and returning to the current position.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock; [`oslow_room`].
unsafe fn push_oslow(b: *mut A64Buf, bne: *mut u32, size: i32, rv: i32, ra: i32, store: i32, vec: i32) {
    let n = G_N_OSLOW.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        (*G_OSLOW.get())[n as usize] = OrderedSlowPend {
            bne,
            back: a64_label(b),
            size,
            rv,
            ra,
            store,
            idx: G_CUR_INSN_IDX.load(Relaxed),
            vec,
            disp: 0,
        };
    }
    G_N_OSLOW.store(n + 1, Relaxed);
    ea_cache_reset();
}

/// An acquiring load, LDAPR unless it is turned off.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_acquire_load(b: *mut A64Buf, size: i32, rd: i32, ra: i32) {
    // SAFETY: per the contract.
    unsafe {
        if G_NO_LDAPR.load(Relaxed) != 0 {
            a64_ldar(b, size, rd, ra);
        } else {
            a64_ldapr(b, size, rd, ra);
        }
    }
}

/// `rd = ra + disp` through JTU when `disp` does not fit an add or sub immediate.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_disp_addr(b: *mut A64Buf, rd: i32, ra: i32, disp: i32) {
    // SAFETY: per the contract.
    unsafe {
        if disp > 0 && disp <= 4095 {
            a64_add_imm(b, 1, rd, ra, disp as u32);
        } else if disp < 0 && disp >= -4095 {
            a64_sub_imm(b, 1, rd, ra, (-disp) as u32);
        } else {
            emit_far_addr(b, rd, ra, disp);
        }
    }
}

/// `rd = ra + disp` with `disp` materialized in JTU.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_far_addr(b: *mut A64Buf, rd: i32, ra: i32, disp: i32) {
    // SAFETY: per the contract.
    unsafe {
        a64_mov_imm64(b, JTU, i64::from(disp) as u64);
        a64_add_reg(b, 1, rd, ra, JTU, 0);
    }
}

/// Whether `disp` fits a scaled unsigned load or store offset of `size`.
fn disp_scaled_ok(disp: i32, size: i32) -> bool {
    disp >= 0 && disp % size == 0 && disp / size <= 4095
}

/// The shift of a register offset scaled by an access size.
fn size_shift(size: i32, scaled: i32) -> i32 {
    if scaled == 0 {
        return 0;
    }
    match size {
        8 => 3,
        4 => 2,
        2 => 1,
        _ => 0,
    }
}

/// The shift of a vector register offset scaled by an access size.
fn vec_size_shift(size: i32, scaled: i32) -> i32 {
    if scaled == 0 {
        return 0;
    }
    match size {
        16 => 4,
        8 => 3,
        _ => 2,
    }
}

/// Whether `d` is encodable as a scaled unsigned offset of `size`.
fn disp64_scaled(d: i64, size: i32) -> bool {
    d >= 0 && d % i64::from(size) == 0 && d / i64::from(size) <= 4095
}

/// Whether `d` is encodable as a signed 9-bit offset.
fn disp64_near(d: i64) -> bool {
    (-256..=255).contains(&d)
}

/// The index check of a hoisted-base access that checks its own index: a branch to its arm, out of range.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock; an arm free.
unsafe fn emit_larm_check(b: *mut A64Buf, hx: i32, sc: i32) {
    let n = G_N_LARM.load(Relaxed) as usize;
    // SAFETY: per the contract.
    unsafe {
        if G_LLH_WIDE.load(Relaxed) != 0 {
            a64_add_reg(b, 1, JTT, JMEMAUX, hx, sc);
            a64_lsr_imm(b, 1, JTT, JTT, 31);
        } else {
            a64_lsr_imm(b, 1, JTT, hx, 31 - sc);
        }
        (*G_LARM.get())[n].site = a64_label(b);
        a64_cbnz(b, 1, JTT, 0);
    }
}

/// Completes the arm [`emit_larm_check`] opened: where it returns to and what it has to do.
///
/// # Safety
///
/// As [`emit_larm_check`], after it.
unsafe fn finish_larm(b: *mut A64Buf, addr: i32, m: &X86Operand, ls: i32, acc: (i32, i32, i32)) {
    let n = G_N_LARM.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        let arm = &mut (*G_LARM.get())[n as usize];
        arm.back = a64_label(b);
        arm.reg = addr;
        arm.idx = G_CUR_INSN_IDX.load(Relaxed);
        arm.base = (*G_LLH_GREG.get())[ls as usize] as u8;
        arm.other = llh_other(m, ls) as u8;
        arm.scale = m.scale & 3;
        arm.disp = m.disp as i32;
        arm.acc_size = acc.0 as i8;
        arm.acc_reg = acc.1 as i8;
        arm.acc_store = acc.2 as i8;
    }
    G_N_LARM.store(n + 1, Relaxed);
}

/// What a fast memory access moves: the size, the data register and the direction, on a vector or general register.
#[derive(Clone, Copy)]
struct FastAccess {
    size: i32,
    reg: i32,
    store: bool,
    vec: bool,
}

impl FastAccess {
    /// The access at `ra + disp`.
    ///
    /// # Safety
    ///
    /// `b` a valid emission buffer; under the JIT lock.
    unsafe fn at(self, b: *mut A64Buf, ra: i32, disp: i64, plain: i32) {
        let Self { size, reg, store, vec } = self;
        let disp = disp as i32;
        // SAFETY: per the contract.
        unsafe {
            match (vec, store) {
                (true, true) => emit_v_st_at(b, size, reg, ra, disp, plain),
                (true, false) => emit_v_ld_at(b, size, reg, ra, disp, plain),
                (false, true) => emit_gpr_st_at(b, size, reg, ra, disp, plain),
                (false, false) => emit_gpr_ld_at(b, size, reg, ra, disp, plain),
            }
        }
    }

    /// The access at `ra + ri`, the index scaled by the size when `scaled`.
    ///
    /// # Safety
    ///
    /// As [`Self::at`].
    unsafe fn regoff(self, b: *mut A64Buf, ra: i32, ri: i32, scaled: bool, plain: i32) {
        let Self { size, reg, store, vec } = self;
        let sc = i32::from(scaled);
        // SAFETY: per the contract.
        unsafe {
            match (vec, store) {
                (true, true) => emit_v_st_regoff(b, size, reg, ra, ri, sc, plain),
                (true, false) => emit_v_ld_regoff(b, size, reg, ra, ri, sc, plain),
                (false, true) => emit_gpr_st_regoff(b, size, reg, ra, ri, sc, plain),
                (false, false) => emit_gpr_ld_regoff(b, size, reg, ra, ri, sc, plain),
            }
        }
    }
}

/// Whether instruction words from `from` up to `to` leave `reg` alone and call nothing out.
///
/// # Safety
///
/// The words are emitted ones.
unsafe fn words_keep_reg(from: *const u32, to: *const u32, reg: i32) -> bool {
    let mut w = from;
    while w < to {
        // SAFETY: per the contract.
        let word = unsafe { *w };
        if a64_word_may_write_reg(word, reg as u32) != 0
            || word & 0xfc00_0000 == 0x9400_0000
            || word & 0xffff_fc1f == 0xd63f_0000
        {
            return false;
        }
        // SAFETY: below `to`.
        w = unsafe { w.add(1) };
    }
    true
}

/// `rd = rn + disp` for a 64-bit displacement: an add or sub immediate, or through JTU.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_disp64_addr(b: *mut A64Buf, rd: i32, rn: i32, disp: i64) {
    // SAFETY: per the contract.
    unsafe {
        if disp > 0 && disp <= 4095 {
            a64_add_imm(b, 1, rd, rn, disp as u32);
        } else if disp < 0 && disp >= -4095 {
            a64_sub_imm(b, 1, rd, rn, (-disp) as u32);
        } else {
            a64_mov_imm64(b, JTU, disp as u64);
            a64_add_reg(b, 1, rd, rn, JTU, 0);
        }
    }
}

/// The constant host address `c` of a rip-relative operand into JTA, from the block's literal pool when it takes
/// more than two instructions to build (OCERZ_NO_RIPLIT=1 always builds it).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_rip_const(b: *mut A64Buf, c: u64) {
    let nolit = cached!(bool, getenv(c"OCERZ_NO_RIPLIT").is_some());
    let lo = A64_RELOC_LO.load(Relaxed);
    let img = c.wrapping_sub(lo) < A64_RELOC_HI.load(Relaxed).wrapping_sub(lo);
    let n = G_N_RASLIT.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if !nolit && (n as u64) < RASLIT_MAX && (img || (c >> 32 != 0 && (c >> 16) & 0xffff != 0)) {
            let lit = &mut (*G_RASLIT.get())[n as usize];
            lit.site = a64_label(b);
            lit.retaddr = c;
            lit.kind = 1;
            lit.tcr = if img { TCR_IMG as i32 } else { 0 };
            lit.rt = JTA;
            G_N_RASLIT.store(n + 1, Relaxed);
            a64_emit32(b, 0x5800_0000 | JTA as u32);
        } else {
            a64_mov_imm64(b, JTA, c);
        }
    }
}

/// The end of a guarded access's address: the commpage guard and the guest base, for an address in JTA; answers the
/// skip to patch after the access.
///
/// # Safety
///
/// `b` a valid emission buffer, `insn` the instruction being translated; under the JIT lock.
pub(super) unsafe fn emit_guarded_base(
    b: *mut A64Buf,
    insn: *const X86Insn,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) -> *mut u32 {
    // SAFETY: per the contract.
    unsafe {
        let skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
        emit_add_const(b, JTA, crate::mem::GUEST_BASE.load(Relaxed).wrapping_sub(ea_fold()));
        skip
    }
}

/// A sign or zero extension of a byte or word from `rn` into `rd`.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_extend(b: *mut A64Buf, is_signed: bool, size: i32, sf: i32, rd: i32, rn: i32) {
    // SAFETY: per the contract.
    unsafe {
        match (is_signed, size) {
            (true, 1) => a64_sxtb(b, sf, rd, rn),
            (true, _) => a64_sxth(b, sf, rd, rn),
            (false, 1) => a64_uxtb(b, rd, rn),
            (false, _) => a64_uxth(b, rd, rn),
        }
    }
}

/// The operand size of a 32-bit stack instruction.
fn m32_opsize(x: &X86Insn) -> u8 {
    if x.opsize != 0 { x.opsize } else { 4 }
}

/// The push half of [`emit_push_pop`].
///
/// # Safety
///
/// As [`emit_mov_mem`].
unsafe fn emit_push64_insn(b: *mut A64Buf, insn: *const X86Insn, exit_sites: *mut *mut u32, n_exits: *mut i32) -> i32 {
    use crate::cpu::RSP;
    use crate::decode::{OPK_IMM, OPK_REG};
    // SAFETY: per the contract.
    unsafe {
        let o = &(*insn).ops[0];
        let (kind, reg) = (u32::from(o.kind), u32::from(o.reg));
        if mem_native_store_ok() == 0 {
            return 0;
        }
        if kind == OPK_REG {
            if o.high8 != 0 || o.size != 8 {
                return 0;
            }
        } else if kind != OPK_IMM || o.size != 8 {
            return 0;
        }
        let is_reg = kind == OPK_REG;
        let plain = stack_plain_access_ok() != 0;

        if G_LAZY_END.load(Relaxed) >= 0 {
            let hs = pin_hreg(pin_slot(RSP));
            let mut rv = JT1;
            if is_reg && pin_slot(reg) >= 0 {
                rv = pin_hreg(pin_slot(reg));
            } else if is_reg {
                emit_gpr_rd(b, 1, JT1, reg);
            } else {
                a64_mov_imm64(b, JT1, o.imm);
            }
            let pend = G_RSP_PEND.load(Relaxed) - 8;
            a64_stur(b, 8, rv, hs, pend);
            G_RSP_PEND.store(pend, Relaxed);
            return 1;
        }
        if G_LOWSTACK.load(Relaxed) != 0 && plain {
            // The slot is rsp - 8 plus the stack delta; rsp moves only once the store is done.
            let hs = pin_hreg(pin_slot(RSP));
            let mut rv = JT1;
            if is_reg {
                let vs = pin_slot(reg);
                if vs >= 0 && reg != RSP {
                    rv = pin_hreg(vs);
                } else {
                    emit_gpr_rd(b, 1, JT1, reg);
                }
            } else {
                a64_mov_imm64(b, JT1, o.imm);
            }
            if G_LOWPTR.load(Relaxed) != 0 {
                a64_str_pre64(b, rv, hs, -8);
                return 1;
            }
            a64_sub_imm(b, 1, JTA, hs, 8);
            a64_str_regoff(b, 8, rv, JTA, JGB, 0);
            a64_mov_reg(b, 1, hs, JTA);
            return 1;
        }
        let class = G_PIN_CLASS.load(Relaxed);
        if class == 3 && pin_slot(RSP) >= 0 && plain && jgb_usable() != 0 && stack_guard_needed() == 0 {
            let hs = pin_hreg(pin_slot(RSP));
            let mut rv = JT1;
            if is_reg {
                let vs = pin_slot(reg);
                if vs >= 0 && !(rsp_is_ptr() != 0 && reg == RSP) {
                    rv = pin_hreg(vs);
                } else {
                    emit_gpr_rd(b, 1, JT1, reg);
                }
            } else {
                a64_mov_imm64(b, JT1, o.imm);
            }
            emit_push_pinned(b, hs, rv);
            return 1;
        }
        if class == 2 {
            let rs = pin_slot(RSP);
            let mut rv = JT1;
            assert!(rs >= 0);
            if is_reg && reg != RSP {
                let vs = pin_slot(reg);
                if vs >= 0 {
                    rv = pin_hreg(vs);
                } else {
                    emit_gpr_rd(b, 1, JT1, reg);
                }
            } else if is_reg {
                emit_gpr_rd(b, 1, JT1, reg);
            } else {
                a64_mov_imm64(b, JT1, o.imm);
            }
            let mut skip = core::ptr::null_mut();
            if plain && stack_guard_needed() == 0 {
                a64_str_pre64(b, rv, pin_hreg(rs), -8);
            } else {
                a64_sub_imm(b, 1, JTA, pin_hreg(rs), 8);
                skip = emit_commpage_guard(b, insn, JTA, exit_sites, n_exits);
                G_EA_PLAIN.store(stack_plain_now(), Relaxed);
                emit_guest_store_ordered(b, 8, rv, JTA, JTU);
                a64_sub_imm(b, 1, pin_hreg(rs), pin_hreg(rs), 8);
            }
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }

        if is_reg {
            emit_gpr_rd(b, 1, JT1, reg);
        } else {
            a64_mov_imm64(b, JT1, o.imm);
        }

        emit_gpr_rd(b, 1, JT0, RSP);
        a64_sub_imm(b, 1, JTA, JT0, 8);
        emit_add_const(b, JTA, ea_fold());

        let skip = emit_guarded_base(b, insn, exit_sites, n_exits);

        G_EA_PLAIN.store(stack_plain_now(), Relaxed);
        emit_guest_store_ordered(b, 8, JT1, JTA, JTU);
        a64_sub_imm(b, 1, JT0, JT0, 8);
        emit_gpr_wr(b, JT0, RSP);
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// The pop half of [`emit_push_pop`].
///
/// # Safety
///
/// As [`emit_mov_mem`].
unsafe fn emit_pop64_insn(b: *mut A64Buf, insn: *const X86Insn, exit_sites: *mut *mut u32, n_exits: *mut i32) -> i32 {
    use crate::cpu::RSP;
    // SAFETY: per the contract.
    unsafe {
        let o = &(*insn).ops[0];
        let reg = u32::from(o.reg);
        if u32::from(o.kind) != crate::decode::OPK_REG || o.high8 != 0 || o.size != 8 {
            return 0;
        }
        let plain = stack_plain_access_ok() != 0;
        if G_LAZY_END.load(Relaxed) >= 0 && reg != RSP {
            let hs = pin_hreg(pin_slot(RSP));
            let ds = pin_slot(reg);
            let rd = if ds >= 0 { pin_hreg(ds) } else { JT1 };
            let pend = G_RSP_PEND.load(Relaxed);
            a64_ldur(b, 8, rd, hs, pend);
            if ds < 0 {
                emit_gpr_wr(b, JT1, reg);
            }
            G_RSP_PEND.store(pend + 8, Relaxed);
            return 1;
        }

        if G_LOWSTACK.load(Relaxed) != 0 && plain && reg != RSP {
            let hs = pin_hreg(pin_slot(RSP));
            let ds = pin_slot(reg);
            let rd = if ds >= 0 { pin_hreg(ds) } else { JT1 };
            if G_LOWPTR.load(Relaxed) != 0 {
                a64_ldr_post64(b, rd, hs, 8);
            } else {
                a64_ldr_regoff(b, 8, rd, hs, JGB, 0);
                a64_add_imm(b, 1, hs, hs, 8);
            }
            if ds < 0 {
                emit_gpr_wr(b, JT1, reg);
            }
            return 1;
        }
        let class = G_PIN_CLASS.load(Relaxed);
        if class == 3
            && pin_slot(RSP) >= 0
            && plain
            && jgb_usable() != 0
            && stack_guard_needed() == 0
            && reg != RSP
            && pin_slot(reg) >= 0
        {
            let hs = pin_hreg(pin_slot(RSP));
            if stack_identity() != 0 || rsp_is_ptr() != 0 {
                a64_ldr_post64(b, pin_hreg(pin_slot(reg)), hs, 8);
                return 1;
            }
            a64_ldr_regoff(b, 8, pin_hreg(pin_slot(reg)), JGB, hs, 0);
            a64_add_imm(b, 1, hs, hs, 8);
            return 1;
        }
        if class == 2 {
            let rs = pin_slot(RSP);
            let ds = if reg == RSP { -1 } else { pin_slot(reg) };
            let rd = if ds >= 0 { pin_hreg(ds) } else { JT1 };
            assert!(rs >= 0);
            let mut skip = core::ptr::null_mut();
            if plain && stack_guard_needed() == 0 {
                a64_ldr_post64(b, rd, pin_hreg(rs), 8);
            } else {
                skip = emit_commpage_guard(b, insn, pin_hreg(rs), exit_sites, n_exits);
                G_EA_PLAIN.store(stack_plain_now(), Relaxed);
                emit_guest_load_ordered(b, 8, rd, pin_hreg(rs), JTU);
                a64_add_imm(b, 1, pin_hreg(rs), pin_hreg(rs), 8);
            }
            if ds < 0 {
                emit_gpr_wr(b, JT1, reg);
            }
            patch_guard_skip(skip, a64_label(b));
            return 1;
        }

        emit_gpr_rd(b, 1, JT0, RSP);
        a64_mov_reg(b, 1, JTA, JT0);
        emit_add_const(b, JTA, ea_fold());

        let skip = emit_guarded_base(b, insn, exit_sites, n_exits);
        G_EA_PLAIN.store(stack_plain_now(), Relaxed);
        emit_guest_load_ordered(b, 8, JT1, JTA, JTU);

        a64_add_imm(b, 1, JT0, JT0, 8);
        emit_gpr_wr(b, JT0, RSP);
        emit_gpr_wr(b, JT1, reg);
        patch_guard_skip(skip, a64_label(b));
    }
    1
}

/// The host op of an add, sub, cmp, and, or, xor or test of JT0 and JT1 into JT2, setting the host flags; false for
/// another op.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_alu_flags(b: *mut A64Buf, op: u32, sf: i32) -> bool {
    use crate::decode::{OP_ADD, OP_AND, OP_CMP, OP_OR, OP_SUB, OP_TEST, OP_XOR};
    // SAFETY: per the contract.
    unsafe {
        match op {
            OP_ADD => a64_adds_reg(b, sf, JT2, JT0, JT1, 0),
            OP_SUB | OP_CMP => a64_subs_reg(b, sf, JT2, JT0, JT1, 0),
            OP_AND | OP_TEST => a64_ands_reg(b, sf, JT2, JT0, JT1, 0),
            OP_OR => a64_orr_reg(b, sf, JT2, JT0, JT1, 0),
            OP_XOR => a64_eor_reg(b, sf, JT2, JT0, JT1, 0),
            _ => return false,
        }
    }
    true
}

/// The index of the last instruction before `ci` that writes an arithmetic flag, -1 for none.
///
/// # Safety
///
/// `insns` holds more than `ci` instructions.
unsafe fn last_flag_writer(insns: *const X86Insn, ci: i32) -> i32 {
    for k in (0..ci).rev() {
        let (mut def, mut used) = (0u64, 0u64);
        // SAFETY: per the contract.
        unsafe { crate::flags_live::flags_defuse(insns.add(k as usize), &raw mut def, &raw mut used) };
        if def & JIT_ARITH_FLAGS != 0 {
            return k;
        }
    }
    -1
}

/// Whether an instruction between a fused producer and consumer reads every arithmetic flag without setting one.
///
/// # Safety
///
/// `m` valid.
unsafe fn reads_all_flags(m: *const X86Insn) -> bool {
    let (mut def, mut used) = (0u64, 0u64);
    // SAFETY: per the contract.
    unsafe { crate::flags_live::flags_defuse_nofault(m, &raw mut def, &raw mut used) };
    def & JIT_ARITH_FLAGS == 0 && used & JIT_ARITH_FLAGS == JIT_ARITH_FLAGS
}

/// The instructions between `pi` and `ci` leave the XMM registers `a` and `b` alone and none reads every flag.
///
/// # Safety
///
/// `insns` holds more than `ci` instructions.
unsafe fn xmm_window_clear(insns: *const X86Insn, pi: i32, ci: i32, a: u8, b: Option<u8>) -> bool {
    for k in pi + 1..ci {
        // SAFETY: per the contract.
        unsafe {
            let m = &*insns.add(k as usize);
            if m.nops > 0
                && u32::from(m.ops[0].kind) == crate::decode::OPK_XMM
                && (m.ops[0].reg == a || Some(m.ops[0].reg) == b)
            {
                return false;
            }
            if reads_all_flags(m) {
                return false;
            }
        }
    }
    true
}

/// Whether an operand's address registers are pinned (or absent).
fn mem_regs_pinned(op: &X86Operand) -> bool {
    let none = crate::cpu::REG_NONE;
    let ok = |r: u32| r == none || pin_slot(r) >= 0;
    ok(u32::from(op.base)) && ok(u32::from(op.index))
}

/// Whether a segment-less 64-bit memory operand can be reached without going through the CPU state for rsp.
fn mem_shape_inline(insn: &X86Insn, op: &X86Operand) -> bool {
    let rsp = crate::cpu::RSP;
    u32::from(insn.seg) == crate::cpu::SEG_NONE
        && insn.addrsize == 8
        && !(rsp_is_ptr() != 0 && (u32::from(op.base) == rsp || u32::from(op.index) == rsp))
}

/// The NZCV kind a producer op leaves for [`nzcv_dc_for`].
fn nzcv_kind_of(op: u32) -> u32 {
    use crate::decode::*;
    match op {
        OP_CMP | OP_SUB | OP_BSF | OP_BSR => crate::flags::CC_SUB,
        OP_ADD => crate::flags::CC_ADD,
        OP_BT | OP_BTS | OP_BTR | OP_BTC | OP_SHL | OP_SHR | OP_SAR => NZCV_KIND_BT as u32,
        _ => crate::flags::CC_LOGIC,
    }
}

/// Turns the 0 or 1 in JTF into NZCV's NE.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_test_jtf(b: *mut A64Buf) {
    // SAFETY: per the contract.
    unsafe { a64_subs_imm(b, 1, A64_ZR as i32, JTF, 0) };
}

/// The consumer asked for the condition itself, or it is materialized from `dc`.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_direct_cc(b: *mut A64Buf, dc: i32, want_direct: i32) {
    if want_direct != 0 {
        G_CC_DIRECT.store(dc, Relaxed);
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        a64_cset(b, JTF, dc);
        emit_test_jtf(b);
    }
}

/// The start of a predicate that reads the pending record inline: a branch to the rflags path when there is none.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_record_check(b: *mut A64Buf) -> *mut u32 {
    // SAFETY: per the contract.
    unsafe {
        a64_ldr(b, 4, JT0, 20, CC_OP_OFF);
        let to_rf = a64_label(b);
        a64_cbz(b, 0, JT0, 0);
        to_rf
    }
}

/// The end of such a predicate: the rflags path at `to_rf`, then both joined into NZCV.
///
/// # Safety
///
/// As [`emit_record_check`], `to_rf` its answer.
unsafe fn emit_rflags_arm(b: *mut A64Buf, to_rf: *mut u32, cc: u32) {
    // SAFETY: per the contract.
    unsafe {
        let ready = a64_label(b);
        a64_b(b, 0);
        a64_patch_cbz(to_rf, a64_label(b));
        emit_cc_predicate_rflags(b, cc);
        a64_patch_b(ready, a64_label(b));
        emit_test_jtf(b);
    }
}

/// JTF = what an and's host condition `c_and` says, after the flags it reads are set.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_cset_ands(b: *mut A64Buf, c_and: i32) {
    // SAFETY: per the contract.
    unsafe {
        if c_and == A64_AL as i32 {
            a64_mov_imm64(b, JTF, 1);
        } else if c_and == A64_NV as i32 {
            a64_mov_imm64(b, JTF, 0);
        } else {
            a64_cset(b, JTF, c_and);
        }
    }
}

/// The instruction being translated when it is a jcc, setcc or cmovcc testing `cc`, else null.
fn current_consumer(cc: u32) -> *const X86Insn {
    use crate::decode::{OP_CMOVCC, OP_JCC, OP_SETCC};
    let insns = G_CUR_INSNS.load(Relaxed);
    let idx = G_CUR_INSN_IDX.load(Relaxed);
    if insns.is_null() || idx < 0 {
        return core::ptr::null();
    }
    // SAFETY: the instruction being translated.
    let c = unsafe { &*insns.add(idx as usize) };
    if matches!(u32::from(c.op), OP_JCC | OP_SETCC | OP_CMOVCC) && u32::from(c.cc) == cc {
        c
    } else {
        core::ptr::null()
    }
}

/// The predicate when the producer is not known: the pending record is examined at run time, a sub or logic one
/// answered inline, anything else materialized.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_cc_any_record(b: *mut A64Buf, cc: u32, c_sub: i32, c_and: i32) {
    use crate::decode::{CC_AE, CC_B};
    use crate::flags::{CC_DEC, CC_INC, CC_LOGIC, CC_SUB};
    let zr = A64_ZR as i32;
    let (eq, ne) = (A64_EQ as i32, A64_NE as i32);
    let mut to_generic = [core::ptr::null_mut::<u32>(); 3];
    let mut done = [core::ptr::null_mut::<u32>(); 3];
    // SAFETY: per the contract.
    unsafe {
        a64_ldr(b, 4, JT0, 20, CC_OP_OFF);
        to_generic[0] = a64_label(b);
        a64_cbz(b, 0, JT0, 0);
        a64_ldr(b, 8, JT1, 20, CC_SRC_OFF);
        a64_ldr(b, 8, JTA, 20, CC_DST_OFF);
        a64_ubfx(b, 0, JTT, JT0, 8, 8);
        a64_ubfx(b, 0, JTU, JT0, 0, 8);
        a64_ubfx(b, 0, JTF, JT0, 16, 1);
        to_generic[1] = a64_label(b);
        a64_cbnz(b, 0, JTF, 0);
        a64_subs_imm(b, 0, zr, JTU, CC_SUB);
        let not_sub = a64_label(b);
        a64_bcond(b, ne, 0);
        a64_subs_imm(b, 0, zr, JTT, 8);
        let s8 = a64_label(b);
        a64_bcond(b, eq, 0);
        a64_subs_imm(b, 0, zr, JTT, 4);
        let s4 = a64_label(b);
        a64_bcond(b, eq, 0);
        a64_mov_imm64(b, JTF, 32);
        a64_lsl_imm(b, 0, JTT, JTT, 3);
        a64_sub_reg(b, 0, JTF, JTF, JTT, 0);
        a64_lslv(b, 0, JT1, JT1, JTF);
        a64_lslv(b, 0, JTA, JTA, JTF);
        a64_subs_reg(b, 0, zr, JT1, JTA, 0);
        done[0] = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(s4, a64_label(b));
        a64_subs_reg(b, 0, zr, JT1, JTA, 0);
        done[1] = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(s8, a64_label(b));
        a64_subs_reg(b, 1, zr, JT1, JTA, 0);
        done[2] = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(not_sub, a64_label(b));
        // After inc or dec, CF is the one before it, which the record keeps in its source.
        let mut incdec_pred = core::ptr::null_mut();
        if cc == CC_B || cc == CC_AE {
            a64_sub_imm(b, 0, JTF, JTU, CC_INC);
            a64_subs_imm(b, 0, zr, JTF, CC_DEC - CC_INC);
            let not_incdec = a64_label(b);
            a64_bcond(b, A64_HI as i32, 0);
            a64_try_and_imm(b, 0, JTF, JT1, 1);
            if cc == CC_AE {
                a64_try_eor_imm(b, 0, JTF, JTF, 1);
            }
            incdec_pred = a64_label(b);
            a64_b(b, 0);
            a64_patch_bcond(not_incdec, a64_label(b));
        }
        a64_subs_imm(b, 0, zr, JTU, CC_LOGIC);
        to_generic[2] = a64_label(b);
        a64_bcond(b, ne, 0);
        a64_subs_imm(b, 0, zr, JTT, 8);
        let l8 = a64_label(b);
        a64_bcond(b, eq, 0);
        a64_mov_imm64(b, JTF, 32);
        a64_lsl_imm(b, 0, JTT, JTT, 3);
        a64_sub_reg(b, 0, JTF, JTF, JTT, 0);
        a64_lslv(b, 0, JTA, JTA, JTF);
        a64_ands_reg(b, 0, zr, JTA, JTA, 0);
        emit_cset_ands(b, c_and);
        let lg_done = a64_label(b);
        a64_b(b, 0);
        a64_patch_bcond(l8, a64_label(b));
        a64_ands_reg(b, 1, zr, JTA, JTA, 0);
        emit_cset_ands(b, c_and);
        a64_patch_b(lg_done, a64_label(b));
        let lg_pred = a64_label(b);
        a64_b(b, 0);
        for site in done {
            a64_patch_b(site, a64_label(b));
        }
        a64_cset(b, JTF, c_sub);
        let sub_pred = a64_label(b);
        a64_b(b, 0);
        for site in to_generic {
            if *site & 0xff00_0010 == 0x5400_0000 {
                a64_patch_bcond(site, a64_label(b));
            } else {
                a64_patch_cbz(site, a64_label(b));
            }
        }
        emit_materialize(b);
        emit_cc_predicate_rflags(b, cc);
        a64_patch_b(lg_pred, a64_label(b));
        a64_patch_b(sub_pred, a64_label(b));
        if !incdec_pred.is_null() {
            a64_patch_b(incdec_pred, a64_label(b));
        }
        emit_test_jtf(b);
    }
}

/// `rd` += or -= `rn`.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_add_or_sub(b: *mut A64Buf, is_sub: bool, sf: i32, rd: i32, rn: i32, rm: i32) {
    // SAFETY: per the contract.
    unsafe {
        if is_sub {
            a64_sub_reg(b, sf, rd, rn, rm, 0);
        } else {
            a64_add_reg(b, sf, rd, rn, rm, 0);
        }
    }
}

/// The 32-bit host op of an add, sub, and, or or xor.
///
/// # Safety
///
/// `b` a valid emission buffer.
unsafe fn emit_alu32(b: *mut A64Buf, op: u32, rd: i32, rn: i32, rm: i32) {
    use crate::decode::{OP_ADD, OP_AND, OP_OR, OP_SUB};
    // SAFETY: per the contract.
    unsafe {
        match op {
            OP_ADD => a64_add_reg(b, 0, rd, rn, rm, 0),
            OP_SUB => a64_sub_reg(b, 0, rd, rn, rm, 0),
            OP_AND => a64_and_reg(b, 0, rd, rn, rm, 0),
            OP_OR => a64_orr_reg(b, 0, rd, rn, rm, 0),
            _ => a64_eor_reg(b, 0, rd, rn, rm, 0),
        }
    }
}

/// The record of a byte or word ALU op of JTT and JT1 into JT2.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_narrow_alu_record(b: *mut A64Buf, op: u32, size: i32) {
    use crate::decode::{OP_ADD, OP_SUB};
    use crate::flags::{CC_ADD, CC_LOGIC, CC_SUB, cc_pack};
    // SAFETY: per the contract.
    unsafe {
        if op == OP_ADD {
            emit_defer_flags(b, cc_pack(CC_ADD, size, 0), JTT, JT1);
        } else if op == OP_SUB {
            emit_defer_flags(b, cc_pack(CC_SUB, size, 0), JTT, JT1);
        } else {
            emit_zext_narrow(b, size, JT2, JT2);
            emit_defer_flags(b, cc_pack(CC_LOGIC, size, 0), JT2, JT2);
        }
    }
}

/// A byte or word memory source into JT1, through the commpage guard where no plain form exists.
///
/// # Safety
///
/// As [`emit_arith_narrow`].
unsafe fn emit_narrow_src(b: *mut A64Buf, insn: *const X86Insn, s: *const X86Operand, size: i32) -> bool {
    // SAFETY: per the contract.
    unsafe {
        if emit_mem_load_plain(b, insn, s, size, JT1) != 0 {
            return true;
        }
        if emit_mem_ea(b, insn, s, JTA) == 0 {
            return false;
        }
        emit_guarded_base(b, insn, core::ptr::null_mut(), core::ptr::null_mut());
        emit_guest_load_ordered(b, size, JT1, JTA, JTU);
    }
    true
}

/// Whether an instruction is `xor edx, edx` (or `xor rdx, rdx`).
fn zeroes_rdx(p: &X86Insn) -> bool {
    use crate::cpu::RDX;
    let (a, c) = (&p.ops[0], &p.ops[1]);
    let reg = crate::decode::OPK_REG;
    u32::from(p.op) == crate::decode::OP_XOR
        && p.nops == 2
        && u32::from(a.kind) == reg
        && u32::from(c.kind) == reg
        && u32::from(a.reg) == RDX
        && u32::from(c.reg) == RDX
        && a.high8 == 0
        && (a.size == 4 || a.size == 8)
}

/// The interpreter's arm for a div whose guard branches in `sites` fail, laid out here; `done` jumps over it.
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn emit_div_slow(
    b: *mut A64Buf,
    insn: *const X86Insn,
    sites: &[*mut u32],
    pre_word: u32,
    exit_sites: *mut *mut u32,
    n_exits: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        let done = a64_label(b);
        a64_b(b, 0);
        let slow = a64_label(b);
        for &site in sites {
            patch_any_branch(site, slow);
        }
        if pre_word != 0 {
            a64_emit32(b, pre_word);
        }
        emit_slowcall(b, insn, exit_sites, n_exits);
        a64_patch_b(done, a64_label(b));
    }
}

/// The host condition emit_cc_predicate_ex left, NE when it materialized it.
fn direct_cond() -> i32 {
    let direct = G_CC_DIRECT.load(Relaxed);
    if direct >= 0 { direct } else { A64_NE as i32 }
}

/// C `XMM_BASE_OFF` (src/jit.c:9953).
pub(super) const XMM_BASE_OFF: u32 = core::mem::offset_of!(crate::cpu::Cpu, xmm) as u32;

/// The base register, offset and ordering of the access [`emit_sse_mem_addr`] formed.
fn sse_mem() -> (i32, i32, i32) {
    (
        G_SSE_MEM_RA.load(Relaxed),
        G_SSE_MEM_DISP.load(Relaxed) as i32,
        G_SSE_MEM_PLAINACC.load(Relaxed),
    )
}

/// Inserts the low lane of `vs` into the low lane of `vd`, 4 or 8 bytes.
///
/// # Safety
///
/// `b` a valid emission buffer.
pub(super) unsafe fn emit_ins_low(b: *mut A64Buf, dbl: bool, vd: i32, vs: i32) {
    // SAFETY: per the contract.
    unsafe {
        if dbl {
            a64_ins_d_d(b, vd, 0, vs, 0);
        } else {
            a64_ins_s_s(b, vd, 0, vs, 0);
        }
    }
}

/// x86's quiet bit and default NaN at a width.
fn nan_bits(dbl: i32) -> (u64, u64) {
    if dbl != 0 {
        (0x0008_0000_0000_0000, 0xfff8_0000_0000_0000)
    } else {
        (0x0040_0000, 0xffc0_0000)
    }
}

/// Records an out-of-line NaN arm branching from here on `cond` (false when the table is full).
///
/// # Safety
///
/// `b` a valid emission buffer; under the JIT lock.
unsafe fn push_nanool(
    b: *mut A64Buf,
    cond: i32,
    dbl: i32,
    packed: bool,
    regs: (i32, i32, i32, i32),
    refcmp: bool,
) -> bool {
    let n = G_N_NANOOL.load(Relaxed);
    if n as u64 >= NANOOL_MAX {
        return false;
    }
    let (vr, va, vb, t1) = regs;
    // SAFETY: per the contract.
    unsafe {
        let o = &mut (*G_NANOOL.get())[n as usize];
        o.site = a64_label(b);
        a64_bcond(b, cond, 0);
        o.back = a64_label(b);
        o.dbl = dbl as u8;
        o.packed = u8::from(packed);
        o.vr = vr as u8;
        o.va = va as u8;
        o.vb = vb as u8;
        o.t1 = t1 as u8;
        o.cvt = 0;
        o.refcmp = u8::from(refcmp);
        o.pre = 0;
        o.idx = G_CUR_INSN_IDX.load(Relaxed);
        o.is_cbz = 0;
    }
    G_N_NANOOL.store(n + 1, Relaxed);
    true
}

/// What [`fpb_class`] answers about an instruction: its class and the facts that come with it.
#[derive(Clone, Copy, Default)]
pub(super) struct FpClass {
    pub(super) c: i32,
    pub(super) packed: i32,
    pub(super) dbl: i32,
    pub(super) from_mem: i32,
    pub(super) sq: i32,
}

/// [`fpb_class`] on references.
pub(super) fn fp_class(x: &X86Insn) -> FpClass {
    use crate::decode::*;
    let mut r = FpClass::default();
    if u32::from(x.seg) != crate::cpu::SEG_NONE || x.nops < 2 {
        return r;
    }
    let vex = u64::from(x.vex);
    if vex != 0 && G_FPB_V1_ACTIVE.load(Relaxed) != 0 {
        return r;
    }
    let nds = vex & VEX_NDS != 0;
    if vex != 0
        && (vex & VEX_L != 0 || x.mode32 != 0 || x.nops != 2 || (nds && xmm_is_pinned(u32::from(x.vvvv & 15)) == 0))
    {
        return r;
    }
    let (d, sr) = (&x.ops[0], &x.ops[1]);
    if u32::from(d.kind) != OPK_XMM || xmm_is_pinned(u32::from(d.reg)) == 0 {
        return r;
    }
    if u32::from(sr.kind) == OPK_MEM {
        if sr.riprel == 0 && x.addrsize != 8 {
            return r;
        }
        r.from_mem = 1;
    } else if u32::from(sr.kind) != OPK_XMM || xmm_is_pinned(u32::from(sr.reg)) == 0 {
        return r;
    }
    let op = u32::from(x.op);
    if (OP_VFMA_FIRST..=OP_VFMA_LAST).contains(&op) {
        let idx = (op - OP_VFMA_FIRST) as i32;
        let kind = (idx >> 1) % 10;
        if kind < 2 || !nds {
            return r;
        }
        r.dbl = idx & 1;
        r.packed = i32::from(kind & 1 == 0);
        r.c = 1;
        return r;
    }
    let plain_move = |c: i32| if nds { 0 } else { c };
    // (class, packed, dbl, sqrt)
    let (c, packed, dbl, sq) = match op {
        OP_ADDSS | OP_SUBSS | OP_MULSS | OP_DIVSS | OP_MAXSS | OP_MINSS => (1, 0, 0, 0),
        OP_ADDSD | OP_SUBSD | OP_MULSD | OP_DIVSD | OP_MAXSD | OP_MINSD => (1, 0, 1, 0),
        OP_ADDPS | OP_SUBPS | OP_MULPS | OP_DIVPS | OP_MAXPS | OP_MINPS => (1, 1, 0, 0),
        OP_ADDPD | OP_SUBPD | OP_MULPD | OP_DIVPD | OP_MAXPD | OP_MINPD => (1, 1, 1, 0),
        OP_SQRTSS => (1, 0, 0, 1),
        OP_SQRTSD => (1, 0, 1, 1),
        OP_SQRTPS => (1, 1, 0, 1),
        OP_SQRTPD => (1, 1, 1, 1),
        OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU => (plain_move(2), 0, 0, 0),
        OP_MOVSS => (plain_move(3), 0, 0, 0),
        OP_MOVSDX => (plain_move(3), 0, 1, 0),
        _ => (0, 0, 0, 0),
    };
    r.c = c;
    r.packed = packed;
    r.dbl = dbl;
    r.sq = sq;
    r
}

/// Whether an op is one of x86's min or max, whose result for a NaN is the second operand, so it keeps no NaN check.
fn is_minmax(op: u16) -> bool {
    use crate::decode::*;
    matches!(
        u32::from(op),
        OP_MAXSS | OP_MINSS | OP_MAXSD | OP_MINSD | OP_MAXPS | OP_MINPS | OP_MAXPD | OP_MINPD
    )
}

/// A source whose NaN check instruction `t`'s result check can stand in for: register `s`, of value class `cls`,
/// read by `t` into `d`.
#[derive(Clone, Copy, Default)]
struct FpEdge {
    s: u8,
    d: u8,
    cls: u8,
    t: i32,
}

/// The edges a batch has collected, and per register the last write and the last instruction that broke the chain
/// of NaN propagation.
struct FpFlow {
    edges: [FpEdge; 64],
    n_edges: usize,
    lastw: [i32; 16],
    lastbreak: [i32; 16],
    taint_dbl: [u8; 16],
}

impl FpFlow {
    fn new() -> Self {
        Self {
            edges: [FpEdge::default(); 64],
            n_edges: 0,
            lastw: [-1; 16],
            lastbreak: [-1; 16],
            taint_dbl: [0; 16],
        }
    }

    fn push(&mut self, s: u32, d: u32, cls: u8, t: i32) {
        if self.n_edges < 64 {
            self.edges[self.n_edges] = FpEdge {
                s: s as u8,
                d: d as u8,
                cls,
                t,
            };
            self.n_edges += 1;
        }
    }

    /// The edges from `sx` to `dr` at `t`, given which registers hold unchecked packed, single and double values.
    fn link(&mut self, sx: u32, dr: u32, t: i32, packed: bool, dbl: bool, masks: (u16, u16, u16)) {
        let (full, s0, d0) = masks;
        let bit = 1u16 << sx;
        if packed && full & bit != 0 && self.taint_dbl[sx as usize] == u8::from(dbl) {
            self.push(sx, dr, 0, t);
        }
        if !dbl && s0 & bit != 0 {
            self.push(sx, dr, 1, t);
        }
        if dbl && d0 & bit != 0 {
            self.push(sx, dr, 2, t);
        }
    }

    /// Whether edge `e`'s source is checked through its destination, for a batch ending at `last`.
    fn absorbs(&self, e: &FpEdge, last: i32) -> bool {
        e.t <= last && self.lastbreak[usize::from(e.d)] <= e.t && self.lastw[usize::from(e.s)] <= e.t
    }
}

/// [`fpb2_kind`] on references: the class (K2_*) and its facts.
#[derive(Clone, Copy, Default)]
struct FpKind2 {
    c: i32,
    packed: i32,
    dbl: i32,
    from_mem: i32,
    sq: i32,
    lane_only: i32,
}

/// See [`FpKind2`].
fn fp_kind2(x: &X86Insn) -> FpKind2 {
    use crate::decode::*;
    let base = fp_class(x);
    let mut r = FpKind2 {
        c: K2_END,
        packed: base.packed,
        dbl: base.dbl,
        from_mem: base.from_mem,
        sq: base.sq,
        lane_only: 0,
    };
    match base.c {
        1 => r.c = K2_ARITH,
        2 => r.c = K2_MOVE,
        3 => r.c = K2_LMOVE,
        _ => {}
    }
    if base.c != 0 || u32::from(x.seg) != crate::cpu::SEG_NONE || x.nops < 2 {
        return r;
    }
    let (d, s) = (&x.ops[0], &x.ops[1]);
    let dx = u32::from(d.kind) == OPK_XMM && xmm_is_pinned(u32::from(d.reg)) != 0;
    let sx = u32::from(s.kind) == OPK_XMM && xmm_is_pinned(u32::from(s.reg)) != 0;
    let dm = u32::from(d.kind) == OPK_MEM && x.addrsize == 8;
    let sm = u32::from(s.kind) == OPK_MEM && (s.riprel != 0 || x.addrsize == 8);
    let vex = u64::from(x.vex);
    let op = u32::from(x.op);
    let nds = vex & VEX_NDS != 0;
    let pick = |cond: bool, kind: i32| if cond { kind } else { K2_END };
    if op == OP_SHUFPD
        && x.nops == 3
        && u32::from(x.ops[2].kind) == OPK_IMM
        && dx
        && (sx || sm)
        && vex & VEX_L == 0
        && x.mode32 == 0
        && (!nds || xmm_is_pinned(u32::from(x.vvvv & 15)) != 0)
    {
        r.dbl = 1;
        r.from_mem = i32::from(sm);
        r.c = K2_SHUF;
        return r;
    }
    let same = d.reg == s.reg;
    let lane_store = |r: &mut FpKind2, ok: bool| {
        r.lane_only = 1;
        r.c = pick(ok, K2_STORE);
    };
    if vex != 0 {
        if vex & VEX_L != 0 || x.mode32 != 0 || x.nops != 2 {
            return r;
        }
        match op {
            OP_MOVDDUP => {
                r.dbl = 1;
                r.from_mem = i32::from(sm);
                r.c = pick(!nds && dx && (sx || sm), K2_DUP);
            }
            OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU => r.c = pick(!nds && dm && sx, K2_STORE),
            OP_MOVSDX => {
                r.dbl = 1;
                lane_store(&mut r, !nds && dm && sx);
            }
            OP_MOVSS => lane_store(&mut r, !nds && dm && sx),
            OP_XORPS | OP_PXOR => r.c = pick(nds && dx && sx && same && (x.vvvv & 15) == d.reg, K2_ZERO),
            OP_UCOMISD | OP_COMISD | OP_UCOMISS | OP_COMISS => r.c = pick(!nds && dx && sx, K2_DET),
            _ => {}
        }
        return r;
    }
    match op {
        OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU => r.c = pick(dm && sx, K2_STORE),
        OP_MOVSDX | OP_MOVLPS => {
            r.dbl = 1;
            lane_store(&mut r, dm && sx);
        }
        OP_MOVSS => lane_store(&mut r, dm && sx),
        OP_MOVHPS => r.c = pick(dm && sx, K2_STORE),
        OP_XORPS | OP_PXOR => r.c = pick(dx && sx && same, K2_ZERO),
        OP_UNPCKHPD => r.c = pick(dx && sx, K2_UNPCKH),
        OP_UNPCKLPD => r.c = pick(dx && sx, K2_UNPCKL),
        OP_MOVDDUP => {
            r.dbl = 1;
            r.from_mem = i32::from(sm);
            r.c = pick(dx && (sx || sm), K2_DUP);
        }
        OP_UCOMISD | OP_COMISD | OP_UCOMISS | OP_COMISS => r.c = pick(dx && sx, K2_DET),
        _ => {}
    }
    r
}

/// [`fpb2_usedef`] on references: (use, kill).
pub(super) fn fp_usedef(x: &X86Insn) -> (u16, u16) {
    use crate::decode::*;
    let mut u = 0u16;
    let mut k = 0u16;
    for o in x.ops.iter().take(usize::from(x.nops)) {
        if u32::from(o.kind) == OPK_XMM && o.reg < 16 {
            u |= 1 << o.reg;
        }
    }
    let d = &x.ops[0];
    let s = (x.nops > 1).then(|| &x.ops[1]);
    let dx = x.nops > 0 && u32::from(d.kind) == OPK_XMM && d.reg < 16;
    let vex = u64::from(x.vex);
    let op = u32::from(x.op);
    let s_kind = |kind: u32| s.is_some_and(|s| u32::from(s.kind) == kind);
    let s_same = s_kind(OPK_XMM) && s.is_some_and(|s| s.reg == d.reg);
    if vex != 0 {
        let nds = vex & VEX_NDS != 0;
        if nds {
            u |= 1 << (x.vvvv & 15);
        }
        let lk = vex & VEX_L == 0
            && x.mode32 == 0
            && x.nops == 2
            && dx
            && match op {
                OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU => !nds,
                OP_MOVSS | OP_MOVSDX => !nds && s_kind(OPK_MEM),
                OP_XORPS | OP_PXOR => nds && s_same && (x.vvvv & 15) == d.reg,
                _ => false,
            };
        if lk {
            k = 1 << d.reg;
            u &= !k;
            if op == OP_XORPS || op == OP_PXOR {
                u = 0;
            }
        }
        return (u, k);
    }
    let overwrites = match op {
        OP_MOVUPS | OP_MOVAPS | OP_MOVDQA | OP_MOVDQU | OP_MOVDDUP => dx,
        OP_MOVSS | OP_MOVSDX => dx && s_kind(OPK_MEM),
        OP_XORPS | OP_PXOR if dx && s_same => {
            return (0, 1 << d.reg);
        }
        _ => false,
    };
    if overwrites {
        k = 1 << d.reg;
        u &= !k;
    }
    (u, k)
}

/// The per-instruction tables of the second batching scheme.
struct Fpb2Tables<'a> {
    member: &'a mut [u8; 256],
    det: &'a mut [u8; 256],
    sidechk: &'a mut [u16; 256],
    mrd: &'a mut [u16; 256],
    mwr: &'a mut [u16; 256],
    mmem: &'a mut [u8; 256],
    marith: &'a mut [u8; 256],
    mstore: &'a mut [u8; 256],
    stchk: &'a mut [u16; 256],
    stlane: &'a mut [u8; 256],
    stdbl: &'a mut [u8; 256],
    live: &'a mut [u16; 256],
    undo: &'a mut [u8; 256],
    undo_size: &'a mut [u8; 256],
    undo_ld: &'a mut [u8; 256],
    undo_ldsz: &'a mut [u8; 256],
    undo_ldst: &'a mut [i16; 256],
    undo_from: &'a mut [i16; 256],
}

impl Fpb2Tables<'_> {
    /// Drops the checks and undo marks of the instructions in `range`.
    fn unmark(&mut self, range: core::ops::Range<usize>) {
        for q in range {
            self.stchk[q] = 0;
            self.stlane[q] = 0;
            self.det[q] = 0;
            self.sidechk[q] = 0;
            fpb_undo_clear(q as i32);
        }
    }

    /// Gives up the undo of the store at `at`, answering what it had added to the batch's cost.
    fn drop_undo(&mut self, at: usize) -> i32 {
        let from = self.undo_from[at];
        if from >= 0 {
            fpb_undo_clear(i32::from(from));
        }
        fpb_undo_clear(at as i32);
        if from >= 0 { 1 } else { 2 }
    }
}

/// The OCERZ_FPB_DBG* variables: the block and instruction to stop batching at.
fn fpb2_debug_stop(block_rip: u64, j: usize) -> bool {
    static DBG: std::sync::OnceLock<(u64, i64, u64, u64)> = std::sync::OnceLock::new();
    let &(rip, max, lo, hi) = DBG.get_or_init(|| {
        // SAFETY: strtoull reads the NUL-terminated strings getenv returned.
        let num = |name: &core::ffi::CStr| {
            getenv(name).map(|v| unsafe { libc::strtoull(v.as_ptr(), core::ptr::null_mut(), 0) })
        };
        (
            num(c"OCERZ_FPB_DBGRIP").unwrap_or(0),
            getenv(c"OCERZ_FPB_DBGMAX").map_or(100_000, crate::util::strtol0),
            num(c"OCERZ_FPB_DBGLO").unwrap_or(0),
            num(c"OCERZ_FPB_DBGHI").unwrap_or(0),
        )
    });
    if hi == 0 || block_rip < lo || block_rip > hi {
        return false;
    }
    let lim = if rip != 0 && rip == block_rip { max } else { -1 };
    j as i64 > lim
}

/// Whether the producer `p` and the consumer `c` testing `cc` have forms whose emitters pass NZCV along.
///
/// # Safety
///
/// Under the JIT lock.
unsafe fn fuse_forms_ok(p: &X86Insn, c: &X86Insn, cc: u32) -> bool {
    use crate::decode::*;
    let pop = u32::from(p.op);
    let cop = u32::from(c.op);
    let two = p.nops == 2 && u32::from(p.seg) == crate::cpu::SEG_NONE;
    let rsp = crate::cpu::RSP;
    let ptr_rsp = |r: u8| rsp_is_ptr() != 0 && u32::from(r) == rsp;
    // A register the emitters can use directly: pinned, and not rsp kept as a host pointer.
    let pinned = |o: &X86Operand| pin_slot(u32::from(o.reg)) >= 0 && !ptr_rsp(o.reg);
    let kind = |o: &X86Operand| u32::from(o.kind);
    let (d, sr) = (&p.ops[0], &p.ops[1]);
    let wide = d.size == 4 || d.size == 8;
    // SAFETY: the producer and its operands.
    let mem_ok = |o: &X86Operand| unsafe { mem_inline_ok(p, o) != 0 };
    if pop == OP_BSF || pop == OP_BSR {
        if !matches!(cc, CC_E | CC_NE) || !two {
            return false;
        }
        if kind(d) != OPK_REG || d.high8 != 0 || !wide || pin_slot(u32::from(d.reg)) < 0 {
            return false;
        }
        let src_ok = if kind(sr) == OPK_REG {
            sr.high8 == 0 && pin_slot(u32::from(sr.reg)) >= 0 && sr.size == d.size
        } else {
            // SAFETY: the producer and its source.
            kind(sr) == OPK_MEM && unsafe { mem_plain_ok(p, sr) } != 0 && sr.size == d.size
        };
        return src_ok && G_PIN_CLASS.load(Relaxed) != 2;
    }
    if matches!(pop, OP_BT | OP_BTS | OP_BTR | OP_BTC) {
        if !matches!(cc, CC_B | CC_AE) || !two || p.addrsize != 8 {
            return false;
        }
        if d.size != 2 && !wide {
            return false;
        }
        let base_ok = if kind(d) == OPK_REG {
            d.high8 == 0 && pinned(d)
        } else {
            kind(d) == OPK_MEM && pop == OP_BT
        };
        let offset_ok = if kind(sr) == OPK_REG {
            sr.high8 == 0 && pinned(sr)
        } else {
            kind(sr) == OPK_IMM
        };
        return base_ok && offset_ok;
    }
    if matches!(pop, OP_SHL | OP_SHR | OP_SAR) {
        // A shift of a register by a constant leaves in CF the last bit it shifted out, which emit_shift tests in
        // the value before shifting it, as bt's bit: the kind is bt's, and so are the conditions.  A zero or sign
        // test after the shift tests the result's register.  OCERZ_NO_SHIFT_CF_NZCV=1.
        let mask = if d.size == 8 { 63 } else { 31 };
        return matches!(cc, CC_B | CC_AE)
            && two
            && kind(d) == OPK_REG
            && d.high8 == 0
            && wide
            && pinned(d)
            && kind(sr) == OPK_IMM
            && sr.imm & mask != 0;
    }
    let answered = match pop {
        OP_CMP | OP_SUB => cc_after_subs(cc) >= 0,
        OP_ADD => cc_after_adds(cc) >= 0,
        OP_TEST | OP_AND | OP_OR | OP_XOR => cc_after_ands(cc) >= 0,
        _ => false,
    };
    if !answered || !two {
        return false;
    }
    if d.size == 1 || d.size == 2 {
        if sr.size != d.size || sr.high8 != 0 {
            return false;
        }
        match kind(d) {
            OPK_REG => {
                if d.high8 != 0 || !pinned(d) {
                    return false;
                }
            }
            OPK_MEM => {
                if pop != OP_CMP || !mem_ok(d) || kind(sr) == OPK_MEM {
                    return false;
                }
            }
            _ => return false,
        }
        return match pop {
            OP_TEST => kind(sr) == OPK_IMM && matches!(cc, CC_E | CC_NE),
            OP_CMP => {
                let src_ok = match kind(sr) {
                    OPK_REG => pinned(sr),
                    OPK_MEM => mem_ok(sr),
                    k => k == OPK_IMM,
                };
                src_ok && matches!(cc, CC_E | CC_NE | CC_B | CC_AE | CC_A | CC_BE)
            }
            // and, or and xor into a byte or word register, from a register or an immediate: emit_arith_narrow
            // sets N and Z from the result, C and V clear, so every condition a wide one answers is answered.
            OP_AND | OP_OR | OP_XOR => {
                kind(d) == OPK_REG
                    && !env_set!(c"OCERZ_NO_NARROW_LOGIC_NZCV")
                    && if kind(sr) == OPK_REG {
                        pinned(sr)
                    } else {
                        kind(sr) == OPK_IMM
                    }
            }
            _ => false,
        };
    }
    if kind(d) == OPK_MEM
        && (pop == OP_CMP || pop == OP_TEST)
        && matches!(cop, OP_SETCC | OP_CMOVCC | OP_ADC | OP_SBB)
        && wide
        && sr.size == d.size
    {
        // SAFETY: the producer and its operand.
        if unsafe { rmw_nzcv_ok(p, d) } == 0 {
            return false;
        }
        return if kind(sr) == OPK_REG {
            sr.high8 == 0 && pinned(sr)
        } else {
            kind(sr) == OPK_IMM
        };
    }
    if kind(d) != OPK_REG || d.high8 != 0 || !pinned(d) || !wide || sr.size != d.size {
        return false;
    }
    match kind(sr) {
        OPK_REG => sr.high8 == 0 && pinned(sr),
        OPK_MEM => mem_ok(sr),
        k => k == OPK_IMM,
    }
}
