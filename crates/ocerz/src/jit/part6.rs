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
/// `vm` null or valid.
pub unsafe fn jit_pc_in_arena(vm: *const Vm, host_pc: *const c_void) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let jit = if vm.is_null() {
            core::ptr::null()
        } else {
            (*vm).jit.cast_const()
        };
        if jit.is_null() {
            return 0;
        }
        let pc = host_pc.cast::<u32>();
        i32::from(pc >= (*jit).code_base.cast_const() && pc < (*jit).code_end.cast_const())
    }
}

/// Port of C `fault_block` (src/jit.c:29155): the block whose words `pc` is in, through the split blocks' index of
/// bodies first and then the index of code.
///
/// # Safety
///
/// `jit` null or valid.
pub(super) unsafe fn fault_block(jit: *const Jit, pc: *const u32) -> *const JitBlock {
    let null = core::ptr::null();
    if jit.is_null() {
        return null;
    }
    // SAFETY: per the contract; the indexes are published with release stores and live while the JIT does.
    unsafe {
        let j = jit.cast_mut();
        if pc < (*jit).code_base.cast_const() || pc >= (*jit).code_end.cast_const() {
            return null;
        }
        let hot = atomic_ptr(&raw mut (*j).hci).load(Acquire);
        let hn = if hot.is_null() {
            0
        } else {
            core::sync::atomic::AtomicUsize::from_ptr(&raw mut (*hot).count).load(Acquire)
        };
        if hn != 0 {
            let (mut l, mut h) = (0usize, hn);
            while l < h {
                let mid = l + (h - l) / 2;
                if (*ci_block(hot, mid)).hot.cast_const() <= pc {
                    l = mid + 1;
                } else {
                    h = mid;
                }
            }
            if l != 0 {
                let s = ci_block(hot, l - 1);
                if !(*s).hot.is_null() && pc < (*s).hot.add((*s).hot_w as usize).cast_const() {
                    return s;
                }
            }
        }
        let index = atomic_ptr(&raw mut (*j).ci).load(Acquire);
        if index.is_null() {
            return null;
        }
        let n = core::sync::atomic::AtomicUsize::from_ptr(&raw mut (*index).count).load(Acquire);
        if n == 0 {
            return null;
        }
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if blk_code(&*ci_block(index, mid)) <= pc {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == 0 {
            return null;
        }
        let b = ci_block(index, lo - 1);
        let r = &*b;
        let base = blk_code(r);
        if base.is_null() {
            return null;
        }
        let l = r.lay;
        if !r.hot.is_null() {
            return if pc < base.add(r.cold_w as usize) { b } else { null };
        }
        if l.is_null() {
            return if pc < base.add(r.code_words as usize) { b } else { null };
        }
        if r.pro_w != 0 {
            return if pc < base.add(usize::from(r.pro_w)) { b } else { null };
        }
        if pc >= base.add(r.code_words as usize) {
            return null;
        }
        let lh = (*l).h.cast_const();
        if pc >= lh && pc < lh.add((*l).r as usize) {
            let c = atomic_ptr(&raw mut (*l).child).load(Acquire);
            if !c.is_null() && pc < lh.add((*c).code_words as usize) {
                return c;
            }
        }
        b
    }
}

/// Port of C `lazy_rsp_behind` (src/jit.c:29219): what rsp's register was behind guest rsp at host_pc, in a
/// spliced region that kept it behind (lazy_rsp_scan).
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn lazy_rsp_behind(b: *const JitBlock, host_pc: *const c_void) -> i64 {
    // SAFETY: per the contract.
    unsafe {
        let pe = blk_pushelide(b);
        if pe.is_empty() {
            return 0;
        }
        let k = fault_insn_index(b, host_pc.cast());
        if k <= 0 {
            return 0;
        }
        for p in pe {
            if p.lazy == 0 || k <= p.ci || k >= p.rj {
                continue;
            }
            return elide_delta(b, p, k, -8);
        }
    }
    0
}

/// Port of C `guest_rsp_from_host` (src/jit.c:29242): guest rsp from the host register of a block keeping it as a
/// pointer: guest plus guest_base, or in the Wine layout guest plus the stack delta, which the pointer itself
/// shows (low_base when it lies in the low window's host range).
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn guest_rsp_from_host(b: *const JitBlock, value: u64) -> u64 {
    let low = crate::mem::LOW_BASE.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if G_LOWPTR_PROCESS.load(Relaxed) != 0 && low != 0 && (*b).pin_class == 3 && blk_mode32(b) == 0 {
            return value.wrapping_sub(if value.wrapping_sub(low) < crate::mem::LOW_LIMIT {
                low
            } else {
                0
            });
        }
    }
    value.wrapping_sub(crate::mem::GUEST_BASE.load(Relaxed))
}

/// Port of C `ocerz_jit_guest_gprs_at` (src/jit.c:29249): the guest registers a block keeps pinned, read from the
/// host registers at host_pc (a callout's x1/x2 are its arguments then, not the guest's).
///
/// # Safety
///
/// `vm` null or valid; `host_x` the 31 host registers; `out` 16 words.
pub unsafe fn jit_guest_gprs_at(
    vm: *const Vm,
    host_pc: *const c_void,
    host_x: *const u64,
    cpu: *const Cpu,
    out: *mut u64,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let jit = if vm.is_null() {
            core::ptr::null()
        } else {
            (*vm).jit.cast_const()
        };
        let b = fault_block(jit, host_pc.cast());
        if b.is_null() || host_x.is_null() {
            return 0;
        }
        let in_callout = *host_x.add(1) == cpu as u64;
        let out = core::slice::from_raw_parts_mut(out, 16);
        for i in 0..usize::from((*b).n_pinned) {
            let hr = pin_hreg(i as i32);
            if in_callout && (hr == 1 || hr == 2) {
                continue;
            }
            out[usize::from((*b).host_holds[i])] = pinned_guest_value(b, i, *host_x.add(hr as usize));
        }
        let rsp = crate::cpu::RSP as usize;
        out[rsp] = out[rsp].wrapping_add(lazy_rsp_behind(b, host_pc) as u64);
    }
    1
}

/// Port of C `ocerz_jit_fault_recover_regs` (src/jit.c:29272): the cpu's registers from the host registers of a
/// block that faulted at host_pc: its pinned registers, rsp's lag in a spliced region, a push not yet made
/// (push_fix), and the return addresses an elided call did not push.
///
/// # Safety
///
/// `vm` null or valid; `host_x` the 31 host registers; `cpu` writable.
pub unsafe fn jit_fault_recover_regs(vm: *const Vm, host_pc: *const c_void, host_x: *const u64, cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        let jit = if vm.is_null() {
            core::ptr::null()
        } else {
            (*vm).jit.cast_const()
        };
        let b = fault_block(jit, host_pc.cast());
        if b.is_null() || host_x.is_null() || cpu.is_null() {
            return;
        }
        let r = &*b;
        let c = &mut *cpu;
        let rsp = crate::cpu::RSP as usize;
        for i in 0..usize::from(r.n_pinned) {
            c.gpr[usize::from(r.host_holds[i])] = pinned_guest_value(b, i, *host_x.add(pin_hreg(i as i32) as usize));
        }
        c.gpr[rsp] = c.gpr[rsp].wrapping_add(lazy_rsp_behind(b, host_pc) as u64);
        if r.n_push_fix != 0 && r.code.is_some() {
            let off = host_pc.cast::<u32>().offset_from(blk_base(b)) as u32;
            if core::slice::from_raw_parts(r.push_fix, usize::from(r.n_push_fix)).contains(&off) {
                c.gpr[rsp] = c.gpr[rsp].wrapping_add(8);
            }
        }
        let pe = blk_pushelide(b);
        if !pe.is_empty() {
            let k = fault_insn_index(b, host_pc.cast());
            if k > 0 {
                for p in pe {
                    if k <= p.ci || k >= p.rj {
                        continue;
                    }
                    let delta = elide_delta(b, p, k, 0);
                    let slot = c.gpr[rsp].wrapping_add(delta.wrapping_neg() as u64);
                    *crate::mem::ocerz_g2h(slot).cast::<u64>() = p.ra;
                }
            }
        }
    }
}

/// Port of C `ocerz_jit_fault_recover_xmm` (src/jit.c:29310): the cpu's xmm registers from the host vector
/// registers of a block that faulted: those pinned in v16-v31, and the lanes its lane record says were held in
/// v4-v15 at that point.
///
/// # Safety
///
/// `vm` null or valid; `host_v` the 32 host vector registers; `cpu` writable.
pub unsafe fn jit_fault_recover_xmm(vm: *const Vm, host_pc: *const c_void, host_v: *const c_void, cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        let jit = if vm.is_null() {
            core::ptr::null()
        } else {
            (*vm).jit.cast_const()
        };
        let b = fault_block(jit, host_pc.cast());
        if b.is_null() || host_v.is_null() || cpu.is_null() || (*b).xmm_pinned == 0 {
            return;
        }
        let r = &*b;
        let v = host_v.cast::<u8>();
        let xmm = (&raw mut (*cpu).xmm.0).cast::<u8>();
        let ymmh = (&raw mut (*cpu).ymmh.0).cast::<u8>();
        for x in 0..16usize {
            if (r.xmm_pinned >> x) & 1 != 0 {
                core::ptr::copy_nonoverlapping(v.add((16 + x) * 16), xmm.add(x * 16), 16);
            }
        }
        let off = host_pc.cast::<u32>().offset_from(blk_base(b)) as u32;
        let mut rec: Option<&JitLaneRec> = None;
        if !r.lanerec.is_null() {
            for l in core::slice::from_raw_parts(r.lanerec, r.n_lanerec.max(0) as usize) {
                if l.off > off {
                    break;
                }
                rec = Some(l);
            }
        }
        let Some(rec) = rec else { return };
        for x in 0..16usize {
            let l0 = rec.l0[x];
            if l0 != 0xff && (rec.dirty >> x) & 1 != 0 {
                let n = if l0 & 0x10 != 0 { 8 } else { 4 };
                core::ptr::copy_nonoverlapping(v.add((4 + usize::from(l0 & 15)) * 16), xmm.add(x * 16), n);
            }
            if rec.yc[x] != 0xff {
                core::ptr::copy_nonoverlapping(v.add((4 + usize::from(rec.yc[x])) * 16), ymmh.add(x * 16), 16);
            }
        }
    }
}

/// Port of C `fault_insn_index` (src/jit.c:29337): the instruction of the block a host pc is in, or -1.
///
/// # Safety
///
/// `b` null or valid.
pub(super) unsafe fn fault_insn_index(b: *const JitBlock, pc: *const u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if b.is_null() || (*b).insn_off.is_null() {
            return -1;
        }
        let r = &*b;
        let base = blk_base(b);
        if blk_is_cont(b) != 0 && !(pc >= base && pc < base.add(r.code_words as usize)) {
            return -1;
        }
        if !r.hot.is_null() && blk_has_pc(b, pc) == 0 {
            return -1;
        }
        let off = pc.offset_from(base) as u32;
        if !r.oslow.is_null() {
            for o in core::slice::from_raw_parts(r.oslow, r.n_oslow.max(0) as usize) {
                if off >= o.lo && off < o.hi {
                    return o.idx;
                }
            }
        }
        let offs = core::slice::from_raw_parts(r.insn_off, r.n_insns.max(0) as usize);
        offs.partition_point(|&o| o <= off) as i32 - 1
    }
}

/// Port of C `fault_recipe_rhs` (src/jit.c:29361): a producer's second operand's value, when it is a register or
/// an immediate of the size.
///
/// # Safety
///
/// `cpu` and `op` valid, `out` writable.
pub(super) unsafe fn fault_recipe_rhs(cpu: *const Cpu, op: *const X86Operand, size: i32, out: *mut u64) -> i32 {
    use crate::decode::{OPK_IMM, OPK_REG};
    use crate::flags::trunc;
    // SAFETY: per the contract.
    unsafe {
        let o = &*op;
        if i32::from(o.size) != size {
            return 0;
        }
        if u32::from(o.kind) == OPK_REG && o.high8 == 0 {
            *out = trunc((*cpu).gpr[usize::from(o.reg)], size);
            return 1;
        }
        if u32::from(o.kind) == OPK_IMM {
            *out = trunc(o.imm as u64, size);
            return 1;
        }
    }
    0
}

/// Port of C `ocerz_jit_fault_recover_flags` (src/jit.c:29377): the lazy flags of the instruction a block faulted
/// in, from the recipe its translation left (the block kept them in nzcv, not the cpu).
///
/// # Safety
///
/// `vm` null or valid; `cpu` writable.
pub unsafe fn jit_fault_recover_flags(vm: *const Vm, host_pc: *const c_void, cpu: *mut Cpu) {
    use crate::decode::{OP_ADD, OP_AND, OP_CMP, OP_DEC, OP_INC, OP_NEG, OP_OR, OP_SUB, OP_TEST, OP_XOR, OPK_REG};
    use crate::flags::{CC_ADD, CC_DEC, CC_INC, CC_LOGIC, CC_SUB, cc_pack, trunc};
    // SAFETY: per the contract.
    unsafe {
        let jit = if vm.is_null() {
            core::ptr::null()
        } else {
            (*vm).jit.cast_const()
        };
        let pc = host_pc.cast::<u32>();
        let b = fault_block(jit, pc);
        let fi = fault_insn_index(b, pc);
        if cpu.is_null() || fi < 0 || (*b).fault_flags.is_null() {
            return;
        }
        let recipe = *(*b).fault_flags.add(fi as usize);
        let kind = i64::from(recipe.kind);
        if kind == JFF_NONE || i32::from(recipe.producer) >= (*b).n_insns {
            return;
        }
        let p = blk_insn_full(b, i32::from(recipe.producer));
        if p.is_null() {
            return;
        }
        let p = &*p;
        let o0 = &p.ops[0];
        if p.nops < 1 || u32::from(o0.kind) != OPK_REG || o0.high8 != 0 || (o0.size != 4 && o0.size != 8) {
            return;
        }
        let size = i32::from(o0.size);
        let c = &mut *cpu;
        let res = trunc(c.gpr[usize::from(o0.reg)], size);
        let op = u32::from(p.op);
        let mut src = 0u64;
        let rhs = |src: &mut u64| p.nops == 2 && fault_recipe_rhs(cpu, &p.ops[1], size, src) != 0;
        let (cc_src, cc_dst, cc_op);
        match kind {
            JFF_LOGIC_RESULT => {
                if op != OP_AND && op != OP_OR && op != OP_XOR {
                    return;
                }
                (cc_src, cc_dst, cc_op) = (res, res, cc_pack(CC_LOGIC, size, 0));
            }
            JFF_ADD_RESULT_SRC => {
                if op != OP_ADD || !rhs(&mut src) {
                    return;
                }
                (cc_src, cc_dst, cc_op) = (trunc(res.wrapping_sub(src), size), src, cc_pack(CC_ADD, size, 0));
            }
            JFF_SUB_RESULT_SRC => {
                if op != OP_SUB || !rhs(&mut src) {
                    return;
                }
                (cc_src, cc_dst, cc_op) = (trunc(res.wrapping_add(src), size), src, cc_pack(CC_SUB, size, 0));
            }
            JFF_CMP_OPS => {
                if op != OP_CMP || !rhs(&mut src) {
                    return;
                }
                (cc_src, cc_dst, cc_op) = (res, src, cc_pack(CC_SUB, size, 0));
            }
            JFF_TEST_OPS => {
                if op != OP_TEST || !rhs(&mut src) {
                    return;
                }
                (cc_src, cc_dst, cc_op) = (res & src, res & src, cc_pack(CC_LOGIC, size, 0));
            }
            JFF_NEG_RESULT => {
                if op != OP_NEG {
                    return;
                }
                (cc_src, cc_dst, cc_op) = (0, trunc(res.wrapping_neg(), size), cc_pack(CC_SUB, size, 0));
            }
            JFF_INC_CF0 | JFF_DEC_CF0 => {
                let inc = kind == JFF_INC_CF0;
                if op != if inc { OP_INC } else { OP_DEC } {
                    return;
                }
                (cc_src, cc_dst, cc_op) = (0, res, cc_pack(if inc { CC_INC } else { CC_DEC }, size, 0));
            }
            JFF_ADD_INC_RESULT_SRC => {
                if op != OP_ADD || i32::from(recipe.producer) + 1 >= (*b).n_insns || !rhs(&mut src) {
                    return;
                }
                let inc = blk_insn_full(b, i32::from(recipe.producer) + 1);
                if inc.is_null() {
                    return;
                }
                let inc = &*inc;
                let i0 = &inc.ops[0];
                if u32::from(inc.op) != OP_INC
                    || inc.nops != 1
                    || u32::from(i0.kind) != OPK_REG
                    || i0.high8 != 0
                    || i0.reg != o0.reg
                    || i32::from(i0.size) != size
                {
                    return;
                }
                let add_res = trunc(res.wrapping_sub(1), size);
                let add_lhs = trunc(add_res.wrapping_sub(src), size);
                (cc_src, cc_dst, cc_op) = (u64::from(add_res < add_lhs), res, cc_pack(CC_INC, size, 0));
            }
            _ => return,
        }
        c.cc_src = cc_src;
        c.cc_dst = cc_dst;
        c.cc_op = cc_op;
    }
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

/// Port of C `ocerz_jit_arm_site` (src/jit.c:29616): the site a fault in an armed load's out-of-line code
/// stands for.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_arm_site(vm: *const Vm, host_pc: *const c_void) -> *const c_void {
    // SAFETY: per the contract.
    let jit = if vm.is_null() {
        core::ptr::null_mut()
    } else {
        unsafe { (*vm).jit }
    };
    let pc = host_pc.cast::<u32>();
    // SAFETY: as above.
    if jit.is_null() || unsafe { pc < (*jit).code_base.cast_const() || pc >= (*jit).code_end.cast_const() } {
        return host_pc;
    }
    let n = G_AL_ARMS_N.load(Acquire) as usize;
    // SAFETY: entries below the published count are complete.
    let arms = unsafe { &*G_AL_ARMS.get() };
    arms[..n]
        .iter()
        .find(|a| pc >= a.lo && pc < a.hi)
        .map_or(host_pc, |a| a.site.cast())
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

/// Port of C `ocerz_jit_invalidate_range` (src/jit.c:30591): guest code in [addr, addr+len) changed: the
/// blocks translated from it are retired.  A naked entry passes the caller's return address on (C's
/// `__builtin_return_address(0)`, kept for diagnostics), branching so the body returns straight to the caller.
///
/// # Safety
///
/// `vm` null or valid.
#[unsafe(naked)]
pub unsafe extern "C" fn jit_invalidate_range(vm: *mut Vm, addr: u64, len: u64) {
    core::arch::naked_asm!("mov x3, x30", "b {body}", body = sym jit_invalidate_range_from);
}

/// Port of C `ocerz_jit_request_stop` (src/jit.c:30718).
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_request_stop(vm: *mut Vm) {
    // SAFETY: per the contract.
    unsafe { jit_request_stop_ex(vm, 1) };
}

/// Port of C `ocerz_jit_request_stop_ex` (src/jit.c:30724): every thread in translated code made to leave it at
/// its next stop site; patch_sites 0 sets only the flag, for a process with no other guest thread to stop
/// (ocerz_vm_request_exit).
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_request_stop_ex(vm: *mut Vm, patch_sites: i32) {
    // SAFETY: per the contract; the arena is written under the JIT lock.
    unsafe {
        let jit = if vm.is_null() { core::ptr::null_mut() } else { (*vm).jit };
        if jit.is_null() {
            return;
        }
        jl_acquire(line!() as i32);
        (*jit).stop_requested = 1;
        if patch_sites == 0 {
            jl_release();
            return;
        }
        crate::a64emit::jit_write_protect(false);
        let patched = force_stop_sites_writable(jit);
        crate::a64emit::jit_write_protect(true);
        if patched != 0 {
            let base = (*jit).code_base;
            crate::a64emit::icache_invalidate(base, (*jit).code_cur.offset_from(base) as usize * 4);
        }
        jl_release();
    }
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

/// C `static pthread_mutex_t g_sr_lock` (src/jit.c:30948).
pub(super) static G_SR_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static pthread_mutex_t g_sr_nudge_lock` (src/jit.c:30949).
pub(super) static G_SR_NUDGE_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static uint64_t g_sr_switches` (src/jit.c:30950).
pub(super) static G_SR_SWITCHES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sr_nudges` (src/jit.c:30950).
pub(super) static G_SR_NUDGES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sr_forced` (src/jit.c:30950).
pub(super) static G_SR_FORCED: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sr_wait_ns` (src/jit.c:30950).
pub(super) static G_SR_WAIT_NS: AtomicU64 = AtomicU64::new(0);

/// Port of C `sr_set` (src/jit.c:30952): the process's memory model changed like a seqlock: the generation is odd
/// while it changes.
pub(super) fn sr_set(plain: i32) {
    G_SR_GEN.fetch_add(1, SeqCst);
    G_SR_PLAIN.store(plain, SeqCst);
    G_SR_GEN.fetch_add(1, SeqCst);
}

/// Port of C `sr_sync` (src/jit.c:30959): the thread takes up the process's memory model, at its dispatcher.
///
/// # Safety
///
/// `cpu` null or the thread's own.
pub(super) unsafe fn sr_sync(cpu: *mut Cpu) {
    let (g, p) = loop {
        let g = G_SR_GEN.load(SeqCst);
        let p = G_SR_PLAIN.load(SeqCst);
        if g & 1 == 0 && G_SR_GEN.load(SeqCst) == g {
            break (g, p);
        }
    };
    T_SR_KBIT.set(if p != 0 { JIT_KEY_PLAIN } else { 0 });
    T_SR_GEN.set(g);
    // SAFETY: per the contract; the thread's own record.
    unsafe {
        if !cpu.is_null() {
            (*cpu).sr_gen = g;
            atomic_u32(&raw mut (*cpu).ras_top).store(0, Release);
        }
        core::sync::atomic::fence(SeqCst);
        atomic_u64(&raw mut (*jit_thr()).sr_gen).store(g, SeqCst);
    }
}

/// Port of C `sr_nudge` (src/jit.c:30979): a thread in translated code made to leave its loop: suspended, its
/// loop's stop sites patched as a signal would, resumed.
///
/// # Safety
///
/// `t` a thread record.
pub(super) unsafe fn sr_nudge(t: *mut JitThr) {
    // SAFETY: per the contract; the cpu lives while its thread does.
    unsafe {
        let c = (*t).cpu;
        let vm = G_SR_VM.load(Relaxed);
        if c.is_null() || (*c).host_kport == 0 || vm.is_null() {
            return;
        }
        let _g = locked(&G_SR_NUDGE_LOCK);
        let port = (*c).host_kport;
        if crate::machx::thread_suspend(port) == mach2::kern_return::KERN_SUCCESS {
            if let Some(pc) = crate::machx::thread_pc(port) {
                let _ = jit_signal_stop(vm, c, pc as *const c_void);
            }
            crate::machx::thread_resume(port);
            G_SR_NUDGES.fetch_add(1, Relaxed);
        }
    }
}

/// Port of C `sr_busy` (src/jit.c:30997): another live thread in translated code that has not synced to
/// generation g.
///
/// # Safety
///
/// `t` a thread record.
pub(super) unsafe fn sr_busy(t: *const JitThr, self_: *const JitThr, g: u64) -> i32 {
    // SAFETY: per the contract; the fields are shared atomically.
    unsafe {
        let t = t.cast_mut();
        i32::from(
            t.cast_const() != self_
                && atomic_i32(&raw mut (*t).dead).load(SeqCst) == 0
                && atomic_i32(&raw mut (*t).frames).load(SeqCst) != atomic_i32(&raw mut (*t).parked).load(SeqCst)
                && atomic_u64(&raw mut (*t).sr_gen).load(SeqCst) < g,
        )
    }
}

/// Port of C `sr_nudge_all` (src/jit.c:31004).
pub(super) fn sr_nudge_all(g: u64) {
    // SAFETY: the calling thread's record; the others are never freed.
    unsafe {
        let me = jit_thr();
        for t in jit_thrs() {
            if sr_busy(t, me, g) != 0 {
                sr_nudge(t);
            }
        }
    }
}

/// Port of C `sr_wait` (src/jit.c:31013): until every other thread has synced to generation g or later, or runs
/// no translated code: nudged every 0.2 ms, and after 2 ms every loop is stopped as an arena flush does.
pub(super) fn sr_wait(g: u64) {
    let now = || crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
    // SAFETY: the calling thread's record; the others are never freed; the stop-site undo list is ours.
    unsafe {
        let me = jit_thr();
        let vm = G_SR_VM.load(Relaxed);
        let jit = if vm.is_null() { core::ptr::null_mut() } else { (*vm).jit };
        let t0 = now();
        let mut next_nudge = 0u64;
        let mut undo: *mut StopUndo = core::ptr::null_mut();
        let mut n_undo = 0usize;
        let mut forced = false;
        let mut round = 0u32;
        loop {
            let t = now();
            let nudge = t >= next_nudge;
            let mut busy = false;
            for th in jit_thrs() {
                if sr_busy(th, me, g) != 0 {
                    busy = true;
                    if nudge {
                        sr_nudge(th);
                    }
                }
            }
            if !busy {
                break;
            }
            if nudge {
                next_nudge = t + 200_000;
            }
            if t - t0 > 1_000_000_000 && round & 0xfff == 0 {
                static SAID: AtomicI32 = AtomicI32::new(0);
                if SAID.swap(1, SeqCst) == 0 {
                    for th in jit_thrs() {
                        if sr_busy(th, me, g) != 0 {
                            let c = (*th).cpu;
                            diag!(
                                "ocerz: single runner: still waiting after 1 s for cpu#{} (rip {}) to leave plain code\n",
                                if c.is_null() { 0 } else { (*c).cpu_number as u32 },
                                Hx(if c.is_null() { 0 } else { (*c).rip })
                            );
                        }
                    }
                }
            }
            if !forced && !jit.is_null() && JL_HELD.get() == 0 && t - t0 > 2_000_000 {
                jl_acquire(line!() as i32);
                undo = stop_sites_force_undoable(jit, &raw mut n_undo);
                jl_release();
                forced = true;
                G_SR_FORCED.fetch_add(1, Relaxed);
            }
            if round < 64 {
                libc::sched_yield();
            } else {
                let ts = libc::timespec {
                    tv_sec: 0,
                    tv_nsec: 20_000,
                };
                libc::nanosleep(&raw const ts, core::ptr::null_mut());
            }
            round = round.wrapping_add(1);
        }
        if forced {
            jl_acquire(line!() as i32);
            stop_sites_undo(jit, undo, n_undo);
            jl_release();
            libc::free(undo.cast());
        }
        G_SR_WAIT_NS.fetch_add(now() - t0, Relaxed);
    }
}

/// Port of C `sr_make_sticky` (src/jit.c:31065): ordered for good.
pub(super) fn sr_make_sticky() {
    let g = {
        let _l = locked(&G_SR_LOCK);
        let was_plain = G_SR_PLAIN.load(Relaxed) != 0;
        G_SR_STICKY.store(1, Relaxed);
        if was_plain {
            sr_set(0);
        }
        (was_plain, G_SR_GEN.load(SeqCst))
    };
    if g.0 {
        sr_wait(g.1);
    }
}

/// C `static uint64_t g_sr_violations` (src/jit.c:31085).
pub(super) static G_SR_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sr_samples` (src/jit.c:31085).
pub(super) static G_SR_SAMPLES: AtomicU64 = AtomicU64::new(0);

/// Port of C `sr_check_locked` (src/jit.c:31087): OCERZ_SR_VERIFY's sample: with two threads running and no switch
/// under way, every thread in translated code is looked at, and one found in a plain block is a violation.
pub(super) fn sr_check_locked() {
    let vm = G_SR_VM.load(Relaxed);
    // SAFETY: the vm and its JIT live for the process; records are never freed.
    unsafe {
        let jit = if vm.is_null() { core::ptr::null_mut() } else { (*vm).jit };
        let g = G_SR_GEN.load(SeqCst);
        if jit.is_null() || G_SR_RUNNERS.load(Relaxed) < 2 {
            return;
        }
        let running = |t: *mut JitThr| {
            atomic_i32(&raw mut (*t).dead).load(SeqCst) == 0
                && atomic_i32(&raw mut (*t).frames).load(SeqCst) != atomic_i32(&raw mut (*t).parked).load(SeqCst)
        };
        if jit_thrs().any(|t| running(t) && atomic_u64(&raw mut (*t).sr_gen).load(SeqCst) < g) {
            return;
        }
        for t in jit_thrs() {
            let c = (*t).cpu;
            if !running(t) || c.is_null() || (*c).host_kport == 0 {
                continue;
            }
            let port = (*c).host_kport;
            if crate::machx::thread_suspend(port) != mach2::kern_return::KERN_SUCCESS {
                continue;
            }
            if let Some(pc) = crate::machx::thread_pc(port) {
                let pc = pc as *const u32;
                let b = if jit_pc_in_arena(vm, pc.cast()) != 0 {
                    fault_block(jit, pc)
                } else {
                    core::ptr::null()
                };
                if !b.is_null() && (*b).key & JIT_KEY_PLAIN != 0 {
                    G_SR_VIOLATIONS.fetch_add(1, Relaxed);
                }
            }
            crate::machx::thread_resume(port);
        }
    }
    G_SR_SAMPLES.fetch_add(1, Relaxed);
}

/// Port of C `sr_verify_main` (src/jit.c:31118): OCERZ_SR_VERIFY's thread, sampling every 50 us.
///
/// # Safety
///
/// A pthread start routine.
pub(super) extern "C" fn sr_verify_main(_arg: *mut c_void) -> *mut c_void {
    loop {
        let ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 50_000,
        };
        // SAFETY: nanosleep(2).
        unsafe { libc::nanosleep(&raw const ts, core::ptr::null_mut()) };
        let _l = locked(&G_SR_LOCK);
        sr_check_locked();
    }
}

/// Port of C `sr_report` (src/jit.c:31131): OCERZ_SR_LOG's line at exit.
pub(super) fn sr_report() {
    if getenv(c"OCERZ_SR_LOG").is_some() {
        diag!(
            "ocerz: SINGLE-RUNNER[{}] switches={} nudges={} forced={} wait_ms={:.3} sticky={} plain={} samples={} violations={}\n",
            // SAFETY: getpid(2).
            unsafe { libc::getpid() },
            G_SR_SWITCHES.load(Relaxed),
            G_SR_NUDGES.load(Relaxed),
            G_SR_FORCED.load(Relaxed),
            G_SR_WAIT_NS.load(Relaxed) as f64 / 1e6,
            G_SR_STICKY.load(Relaxed),
            G_SR_PLAIN.load(Relaxed),
            G_SR_SAMPLES.load(Relaxed),
            G_SR_VIOLATIONS.load(Relaxed)
        );
    }
}

/// Port of C `sr_verify_start` (src/jit.c:31141).
pub(super) fn sr_verify_start() {
    if getenv(c"OCERZ_SR_VERIFY").is_some() {
        spawn_detached(sr_verify_main, core::ptr::null_mut());
    }
}

/// C `static uint64_t g_sr_hold_ns` (src/jit.c:31155).
pub(super) static G_SR_HOLD_NS: AtomicU64 = AtomicU64::new(u64::MAX);

// TODO(port): initializer at src/jit.c:31155
/// C `static uint64_t g_sr_flip_at` (src/jit.c:31155).
pub(super) static G_SR_FLIP_AT: AtomicU64 = AtomicU64::new(0);

/// C `static pthread_cond_t g_sr_cv` (src/jit.c:31156).
pub(super) static G_SR_CV: crate::util::RacyCell<libc::pthread_cond_t> =
    crate::util::RacyCell::new(libc::PTHREAD_COND_INITIALIZER);

/// C `static int g_sr_flipper` (src/jit.c:31157).
pub(super) static G_SR_FLIPPER: AtomicI32 = AtomicI32::new(0);

/// Port of C `sr_flipper_main` (src/jit.c:31159): the thread that makes the process plain once the one thread
/// left has run alone for the hold.
///
/// # Safety
///
/// A pthread start routine.
pub(super) extern "C" fn sr_flipper_main(_arg: *mut c_void) -> *mut c_void {
    let mut l = locked(&G_SR_LOCK);
    loop {
        let at = G_SR_FLIP_AT.load(Relaxed);
        if at == 0 {
            // SAFETY: the condition with the lock this thread holds.
            unsafe { libc::pthread_cond_wait(G_SR_CV.get(), G_SR_LOCK.get()) };
            continue;
        }
        let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        if now < at {
            let d = at - now;
            let ts = libc::timespec {
                tv_sec: (d / 1_000_000_000) as libc::time_t,
                tv_nsec: (d % 1_000_000_000) as libc::c_long,
            };
            // SAFETY: as above.
            unsafe { libc::pthread_cond_timedwait_relative_np(G_SR_CV.get(), G_SR_LOCK.get(), &raw const ts) };
            continue;
        }
        G_SR_FLIP_AT.store(0, Relaxed);
        if G_SR_RUNNERS.load(Relaxed) == 1 && G_SR_PLAIN.load(Relaxed) == 0 && G_SR_STICKY.load(Relaxed) == 0 {
            sr_set(1);
            let g = G_SR_GEN.load(SeqCst);
            drop(l);
            sr_nudge_all(g);
            l = locked(&G_SR_LOCK);
        }
    }
}

/// Port of C `sr_plain_soon_locked` (src/jit.c:31188): with g_sr_lock held, the process goes plain now, or after
/// the hold (OCERZ_SR_HOLD_US, 500 us; 0 switches at once).
pub(super) fn sr_plain_soon_locked() -> i32 {
    if G_SR_HOLD_NS.load(Relaxed) == u64::MAX {
        let us = getenv(c"OCERZ_SR_HOLD_US").map_or(500, |e| {
            // SAFETY: strtoull(3) on a NUL-terminated string.
            unsafe { libc::strtoull(e.as_ptr(), core::ptr::null_mut(), 0) }
        });
        G_SR_HOLD_NS.store(us.wrapping_mul(1000), Relaxed);
    }
    let hold = G_SR_HOLD_NS.load(Relaxed);
    if hold == 0 {
        sr_set(1);
        return 1;
    }
    if G_SR_FLIPPER.load(Relaxed) == 0 {
        if !spawn_detached(sr_flipper_main, core::ptr::null_mut()) {
            sr_set(1);
            return 1;
        }
        G_SR_FLIPPER.store(1, Relaxed);
    }
    G_SR_FLIP_AT.store(
        crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) + hold,
        Relaxed,
    );
    // SAFETY: the condition, with its lock held by the caller.
    unsafe { libc::pthread_cond_signal(G_SR_CV.get()) };
    0
}

/// Port of C `ocerz_jit_sr_leave` (src/jit.c:31212): the thread stops running guest code (a system call): the last
/// but one to stop makes the process plain soon.  Whether it was counted, to enter again after.
pub fn jit_sr_leave() -> i32 {
    if G_SR.load(Relaxed) == 0 || T_SR_COUNTED.get() == 0 {
        return 0;
    }
    T_SR_COUNTED.set(0);
    let (flip, g) = {
        let _l = locked(&G_SR_LOCK);
        let n = G_SR_RUNNERS.fetch_sub(1, Relaxed) - 1;
        let flip =
            n == 1 && G_SR_PLAIN.load(Relaxed) == 0 && G_SR_STICKY.load(Relaxed) == 0 && sr_plain_soon_locked() != 0;
        (flip, G_SR_GEN.load(SeqCst))
    };
    if flip {
        sr_nudge_all(g);
    }
    1
}

/// Port of C `ocerz_jit_sr_enter` (src/jit.c:31226): the thread runs guest code again: a second runner makes the
/// process ordered and waits until every other thread has synced.
pub fn jit_sr_enter() {
    if G_SR.load(Relaxed) == 0 || T_SR_COUNTED.get() != 0 {
        return;
    }
    T_SR_COUNTED.set(1);
    let (plain, g) = {
        let _l = locked(&G_SR_LOCK);
        let n = G_SR_RUNNERS.fetch_add(1, Relaxed) + 1;
        if n >= 2 {
            // a hold under way ends: still ordered
            G_SR_FLIP_AT.store(0, Relaxed);
        }
        if n >= 2 && G_SR_PLAIN.load(Relaxed) != 0 {
            sr_set(0);
            G_SR_SWITCHES.fetch_add(1, Relaxed);
        } else if n == 1 && G_SR_PLAIN.load(Relaxed) == 0 && G_SR_STICKY.load(Relaxed) == 0 {
            // alone, as a fork's child starts
            sr_set(1);
        }
        (G_SR_PLAIN.load(Relaxed), G_SR_GEN.load(SeqCst))
    };
    if plain == 0 {
        sr_wait(g);
    }
}

/// Port of C `ocerz_jit_sr_thread_start` (src/jit.c:31248).
pub fn jit_sr_thread_start() -> i32 {
    if G_SR.load(Relaxed) == 0 || T_SR_COUNTED.get() != 0 {
        return 0;
    }
    jit_sr_enter();
    1
}

/// Port of C `ocerz_jit_sr_thread_end` (src/jit.c:31255).
pub fn jit_sr_thread_end() {
    let _ = jit_sr_leave();
}

/// Port of C `sr_uncounted` (src/jit.c:31257): a thread ran translated code without being counted, which nothing
/// should do: ordered for good.
pub(super) fn sr_uncounted() {
    static SAID: AtomicI32 = AtomicI32::new(0);
    if SAID.swap(1, SeqCst) == 0 {
        diag!("ocerz: single runner: a thread ran translated code without being counted; ordered from here\n");
    }
    T_SR_COUNTED.set(1);
    {
        let _l = locked(&G_SR_LOCK);
        G_SR_RUNNERS.fetch_add(1, Relaxed);
    }
    sr_make_sticky();
}

/// Port of C `ocerz_jit_thread_appears` (src/jit.c:31269): a second guest thread: ordered memory from here, unless
/// the single runner manages it.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_thread_appears(vm: *mut Vm) {
    // SAFETY: per the contract.
    unsafe {
        if G_SR.load(Relaxed) != 0 && !vm.is_null() && !(*vm).jit.is_null() {
            return;
        }
        jit_require_ordered(vm);
    }
}

/// C `static int g_sr_inherit_share` (src/jit.c:31278).
pub(super) static G_SR_INHERIT_SHARE: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_jit_note_inherit_share` (src/jit.c:31279): memory the guest asked to be inherited shared
/// (minherit), which a fork then shares with its child.
pub fn jit_note_inherit_share() {
    G_SR_INHERIT_SHARE.store(1, SeqCst);
}

/// Port of C `ocerz_jit_guest_suspends` (src/jit.c:31284): a thread the guest suspends stops wherever it is, maybe
/// in a plain block, where it could neither answer a switch nor be let go into plain code next to the others: the
/// first suspension makes the process ordered for good, while its target still runs and answers.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_guest_suspends(vm: *mut Vm) {
    // SAFETY: per the contract.
    unsafe {
        if G_SR.load(Relaxed) != 0 && !vm.is_null() && !(*vm).jit.is_null() && G_SR_STICKY.load(Relaxed) == 0 {
            jit_require_ordered(vm);
        }
    }
}

/// Port of C `ocerz_jit_hwtso_thread` (src/jit.c:31301): hardware TSO for the calling thread, asked once before it
/// runs guest code; a refusal gives the order up for the process (ocerz_jit_hwtso_lost).
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_hwtso_thread(vm: *mut Vm) {
    // SAFETY: per the contract; the thread's own record.
    unsafe {
        (*jit_thr()).tso_checked = 1;
        if crate::cpu::hwtso_thread() == 0 {
            jit_hwtso_lost(vm);
        }
    }
}

/// Port of C `ocerz_jit_hwtso_lost` (src/jit.c:31308): a refusal while the process relies on the order gives it
/// up: every ordered block, made for the order, is retired, under the JIT lock and before the flag drops, so no
/// translation made after sees it set.  For good: a process never gets the order back.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_hwtso_lost(vm: *mut Vm) {
    jl_acquire(line!() as i32);
    // SAFETY: per the contract; the JIT lock is held.
    let was = unsafe {
        let jit = if vm.is_null() { core::ptr::null_mut() } else { (*vm).jit };
        let was = crate::cpu::HWTSO_ON.load(Acquire);
        if was != 0 {
            if !jit.is_null() && (*jit).plain_mem == 0 {
                invalidate_all_locked(jit);
            }
            crate::cpu::hwtso_off();
        }
        was
    };
    jl_release();
    if was == 0 {
        return;
    }
    if !vm.is_null() {
        // SAFETY: per the contract.
        unsafe { crate::vm::vm_purge_jit_ras(vm) };
    }
    ocerz_log!("hardware TSO: given up (a thread was refused it); ordered code orders in software from here\n");
}

/// Port of C `ocerz_jit_fork_appears` (src/jit.c:31326): a fork shares no memory with its child but a writable
/// shared mapping, which made the process ordered when it was made, and memory the guest asked to be inherited
/// shared, which the single runner notes.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_fork_appears(vm: *mut Vm) {
    // SAFETY: per the contract.
    unsafe {
        if G_SR.load(Relaxed) != 0 && !vm.is_null() && !(*vm).jit.is_null() && G_SR_INHERIT_SHARE.load(SeqCst) == 0 {
            return;
        }
        jit_require_ordered(vm);
    }
}

/// Port of C `ocerz_jit_require_ordered` (src/jit.c:31333): the process needs x86's memory order from here (a
/// second thread, shared memory, a fork): plain blocks are retired and every translation after is ordered.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_require_ordered(vm: *mut Vm) {
    if vm.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let v = &*vm;
        if env_set!(c"OCERZ_ORDERLOG") && v.jit_ordered_required.load(Relaxed) == 0 {
            orderlog_report();
        }
        if G_SR.load(Relaxed) != 0 && !v.jit.is_null() {
            v.jit_ordered_required.store(1, Relaxed);
            v.jit_plain_mem.store(0, Relaxed);
            sr_make_sticky();
            return;
        }
        if v.jit_ordered_required.load(Relaxed) == 0 {
            crate::tcache::tcache_note_ordered();
        }
        v.jit_ordered_required.store(1, Relaxed);
        v.jit_plain_mem.store(0, Relaxed);
        let jit = v.jit;
        if jit.is_null() {
            crate::vm::vm_purge_jit_ras(vm);
            return;
        }
        jl_acquire(line!() as i32);
        if (*jit).plain_mem != 0 {
            (*jit).plain_mem = 0;
            G_PLAIN_MEM.store(0, Relaxed);
            invalidate_all_locked(jit);
        }
        jl_release();
        crate::vm::vm_purge_jit_ras(vm);
    }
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

/// Port of C `ocerz_jit_prefork` (src/jit.c:31516): the JIT lock held across the fork; the arena's unused tail
/// is not copied into the child (it maps its own).
pub fn jit_prefork() {
    jl_acquire(line!() as i32);
    let jit = G_ARENA_JIT.load(Acquire);
    G_FORK_TAIL_LO.store(core::ptr::null_mut(), Relaxed);
    G_FORK_TAIL_HI.store(core::ptr::null_mut(), Relaxed);
    if env_set!(c"OCERZ_NO_FORK_TAIL") || jit.is_null() {
        return;
    }
    // SAFETY: the arena's bounds, under the JIT lock; minherit(2) on our own mapping.
    unsafe {
        let pg = libc::sysconf(libc::_SC_PAGESIZE) as usize;
        let base = (*jit).code_base.cast::<u8>();
        let hi = (*jit).code_end.cast::<u8>();
        let lo = (((*jit).code_cur as usize + pg - 1) & !(pg - 1)) as *mut u8;
        if lo > base && libc::minherit(base.cast(), lo as usize - base as usize, libc::VM_INHERIT_COPY) != 0 {
            return;
        }
        if lo < hi && libc::minherit(lo.cast(), hi as usize - lo as usize, libc::VM_INHERIT_NONE) == 0 {
            G_FORK_TAIL_LO.store(lo, Relaxed);
            G_FORK_TAIL_HI.store(hi, Relaxed);
        }
    }
}

/// Port of C `ocerz_jit_postfork` (src/jit.c:31536): in the parent.
pub fn jit_postfork() {
    let lo = G_FORK_TAIL_LO.load(Relaxed);
    if !lo.is_null() {
        let hi = G_FORK_TAIL_HI.load(Relaxed);
        // SAFETY: minherit(2) on our own mapping.
        unsafe { libc::minherit(lo.cast(), hi as usize - lo as usize, libc::VM_INHERIT_COPY) };
    }
    jl_release();
}

/// Port of C `fork_tail_remap` (src/jit.c:31543): the child's own arena tail; without one the arena ends where
/// it was used.
pub(super) fn fork_tail_remap() {
    let jit = G_ARENA_JIT.load(Acquire);
    let lo = G_FORK_TAIL_LO.swap(core::ptr::null_mut(), Relaxed);
    let hi = G_FORK_TAIL_HI.swap(core::ptr::null_mut(), Relaxed);
    if jit.is_null() || lo.is_null() {
        return;
    }
    let len = hi as usize - lo as usize;
    // SAFETY: the tail the parent did not pass down, mapped again in the single-threaded child.
    unsafe {
        let p = libc::mmap(
            lo.cast(),
            len,
            libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
            libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT,
            -1,
            0,
        );
        if p != lo.cast() {
            if p != libc::MAP_FAILED {
                libc::munmap(p, len);
            }
            (*jit).code_end = lo.cast();
        }
    }
}

/// Port of C `ocerz_jit_postfork_child` (src/jit.c:31558): every other thread is gone in the child.
pub fn jit_postfork_child() {
    let me = T_JIT_THR.get();
    for t in jit_thrs() {
        if t != me {
            // SAFETY: thread records live for the process; their fields are accessed atomically.
            unsafe {
                atomic_i32(&raw mut (*t).frames).store(0, Relaxed);
                atomic_i32(&raw mut (*t).parked).store(0, Relaxed);
                atomic_i32(&raw mut (*t).dead).store(1, Relaxed);
            }
        }
    }
    G_FLUSH_REQ.store(0, SeqCst);
    G_CHAIN_NDEFER.store(0, Relaxed);
    if !me.is_null() {
        // SAFETY: our own record.
        unsafe { (*me).tso_checked = 0 };
    }
    if G_SR.load(Relaxed) != 0 {
        // SAFETY: the forking thread is the only one, in its system call.
        unsafe {
            libc::pthread_mutex_init(G_SR_LOCK.get(), core::ptr::null());
            libc::pthread_mutex_init(G_SR_NUDGE_LOCK.get(), core::ptr::null());
            libc::pthread_cond_init(G_SR_CV.get(), core::ptr::null());
        }
        G_SR_RUNNERS.store(0, Relaxed);
        G_SR_FLIPPER.store(0, Relaxed);
        G_SR_FLIP_AT.store(0, Relaxed);
    }
    G_FLUSH_MARK.store(u64::MAX, Relaxed);
    G_FLUSH_RETRY_NS.store(0, Relaxed);
    G_TCI_STARTED.store(1, Relaxed);
    fork_tail_remap();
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
pub fn jit_tier_stats(out: *mut u64) {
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

/// The block index's i-th block (C's flexible array member).
///
/// # Safety
///
/// `idx` valid with more than `i` blocks.
unsafe fn ci_block(idx: *const JitCodeIndex, i: usize) -> *const JitBlock {
    // SAFETY: per the contract.
    unsafe { *(&raw const (*idx).blocks).cast::<*mut JitBlock>().add(i) }
}

/// The rsp change the pushes, pops, calls and returns of an elided call's region make before instruction `k`.
///
/// # Safety
///
/// `b` valid; `p` one of its push elisions.
unsafe fn elide_delta(b: *const JitBlock, p: &JitPushElide, k: i32, start: i64) -> i64 {
    use crate::decode::{OP_CALL, OP_POP, OP_PUSH, OP_RET};
    let mut d = start;
    for m in p.ci + 1..k {
        // SAFETY: per the contract.
        let op2 = unsafe { blk_insn_op(b, m) };
        if op2 == OP_PUSH || op2 == OP_CALL {
            d -= 8;
        } else if op2 == OP_POP || op2 == OP_RET {
            d += 8;
        }
    }
    d
}

/// The block's push elisions.
///
/// # Safety
///
/// `b` valid.
unsafe fn blk_pushelide<'a>(b: *const JitBlock) -> &'a [JitPushElide] {
    // SAFETY: per the contract.
    unsafe {
        let r = &*b;
        if r.pushelide.is_null() || r.n_pushelide == 0 || (r.insns.is_null() && r.iref.is_null()) {
            return &[];
        }
        core::slice::from_raw_parts(r.pushelide, usize::from(r.n_pushelide))
    }
}

/// A pinned register's host value as the guest's: rsp kept as a pointer converted.
///
/// # Safety
///
/// `b` valid.
unsafe fn pinned_guest_value(b: *const JitBlock, i: usize, value: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let r = &*b;
        if (r.pin_class == 2 || (r.pin_class == 3 && r.n_insns > 0 && blk_mode32(b) == 0 && rsp_ptr3() != 0))
            && u32::from(r.host_holds[i]) == crate::cpu::RSP
        {
            return guest_rsp_from_host(b, value);
        }
    }
    value
}

/// The thread records, newest first.
fn jit_thrs() -> impl Iterator<Item = *mut JitThr> {
    let mut t = G_JIT_THR.load(Acquire);
    core::iter::from_fn(move || {
        if t.is_null() {
            return None;
        }
        let cur = t;
        // SAFETY: records are never freed.
        t = unsafe { (*t).next };
        Some(cur)
    })
}

/// A detached thread running `f`.
fn spawn_detached(f: extern "C" fn(*mut c_void) -> *mut c_void, arg: *mut c_void) -> bool {
    let mut t: libc::pthread_t = 0;
    // SAFETY: pthread_create(3) and pthread_detach(3) of the thread made.
    unsafe {
        if libc::pthread_create(&raw mut t, core::ptr::null(), f, arg) != 0 {
            return false;
        }
        libc::pthread_detach(t);
    }
    true
}

/// OCERZ_ORDERLOG's report of the first switch to ordered memory: when, and from where.
fn orderlog_report() {
    // SAFETY: proc_pidinfo(3) of this process into a local of the size given; gettimeofday(2).
    let ms = unsafe {
        let mut bi: libc::proc_bsdinfo = core::mem::zeroed();
        let sz = size_of::<libc::proc_bsdinfo>() as i32;
        let mut now: libc::timeval = core::mem::zeroed();
        libc::gettimeofday(&raw mut now, core::ptr::null_mut());
        if libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDTBSDINFO, 0, (&raw mut bi).cast(), sz) == sz {
            (now.tv_sec - bi.pbi_start_tvsec as i64) as f64 * 1e3
                + (i64::from(now.tv_usec) - bi.pbi_start_tvusec as i64) as f64 / 1e3
        } else {
            -1.0
        }
    };
    let mut bt = [core::ptr::null_mut::<c_void>(); 3];
    // SAFETY: backtrace(3) into `bt`.
    let n = unsafe { backtrace_raw(bt.as_mut_ptr(), 3) };
    let caller = if n > 2 { bt[2] } else { core::ptr::null_mut() };
    diag!(
        "ocerz: ORDERED memory required from here (caller {:p}, {:.1} ms into the process)\n",
        caller,
        ms
    );
    crate::util::backtrace_stderr(8);
}

unsafe extern "C" {
    #[link_name = "backtrace"]
    fn backtrace_raw(buf: *mut *mut c_void, size: i32) -> i32;
}

/// The body of jit_invalidate_range, with the caller's return address.
///
/// # Safety
///
/// `vm` null or valid.
unsafe extern "C" fn jit_invalidate_range_from(vm: *mut Vm, mut addr: u64, mut len: u64, caller: u64) {
    if G_CACHE_TEXT_TOUCHED.load(Relaxed) == 0 && crate::cache::cache_text(addr, addr.wrapping_add(len), 0) != 0 {
        G_CACHE_TEXT_TOUCHED.store(1, Release);
    }
    G_INV_CALLER.set(caller);
    // SAFETY: the hook is set once at startup.
    if let Some(f) = unsafe { *crate::vm::ENGINE_INVALIDATE.get() }
        && len != 0
    {
        // SAFETY: the engine's own hook.
        unsafe { f(addr, len) };
    }
    // SAFETY: per the contract.
    if vm.is_null() || len == 0 || unsafe { (*vm).jit.is_null() } {
        return;
    }
    // SAFETY: per the contract; the JIT's tables under its lock.
    unsafe {
        let jit = (*vm).jit;
        let mut invalidated = 0;
        let t0 = if JIT_TIME_XLAT.load(Relaxed) != 0 {
            crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW)
        } else {
            0
        };
        jl_acquire(line!() as i32);
        let (code_lo, code_hi) = ((*jit).code_lo, (*jit).code_hi);
        if code_hi == 0 || ranges_overlap(addr, len, code_lo, code_hi - code_lo) == 0 {
            if env_set!(c"OCERZ_INVMAP_CHECK") {
                invmap_check_reject(jit, addr, len);
            }
            jl_release();
            return;
        }
        if addr < code_lo {
            len -= code_lo - addr;
            addr = code_lo;
        }
        if addr + len > code_hi {
            len = code_hi - addr;
        }
        let (mut xlo, mut xlen) = (addr, len);
        let g = 1u64 << INVMAP_GSHIFT;
        let alo = addr & !(g - 1);
        let ahi = (addr + len + g - 1) & !(g - 1);
        addr = alo;
        len = ahi - alo;
        if env_set!(c"OCERZ_INV_GRANULE") {
            xlo = addr;
            xlen = len;
        }
        let mut hits: Vec<*mut JitBlock> = Vec::new();
        let mut hr = HitRanges {
            v: core::ptr::null_mut(),
            n: 0,
        };
        {
            static IVN: AtomicU64 = AtomicU64::new(0);
            if env_set!(c"OCERZ_INVLOG") {
                let n = IVN.fetch_add(1, Relaxed) + 1;
                if n & 0xfff == 0 {
                    diag!(
                        "ocerz: INVQ[{}] n={} addr={} len={} nlive={}\n",
                        libc::getpid(),
                        n,
                        Hx(addr),
                        Hx(len),
                        (*jit).n_live
                    );
                }
            }
        }
        if invmap_may_hold(jit, addr, addr + len) == 0 || gran_any(addr, addr + len) == 0 {
            if env_set!(c"OCERZ_INVMAP_CHECK") {
                invmap_check_reject(jit, addr, len);
            }
            jl_release();
            return;
        }
        let noprec = env_set!(c"OCERZ_INV_ALL");
        let g0 = addr >> INVMAP_GSHIFT;
        let g1 = (addr + len) >> INVMAP_GSHIFT;
        let listed = G_GBLK_OFF.load(Relaxed) == 0 && g1 - g0 <= 256;
        let n_cand = if listed { 0 } else { (*jit).n_live };
        let gblk = &*G_GBLK.get();
        let ovf = &*G_GBLK_OVF.get();
        let novf = G_GBLK_NOVF.load(Relaxed) as usize;
        let (mut gp, mut gj, mut go) = (g0, 0u32, 0usize);
        let mut k = 0usize;
        loop {
            let b: *mut JitBlock;
            if listed {
                let mut gs = -1;
                while gp < g1 && {
                    gs = gblk_slot(gp, 0);
                    gs < 0 || gj >= gblk[gs as usize].n
                } {
                    gp += 1;
                    gj = 0;
                }
                if gp < g1 {
                    b = *gblk[gs as usize].v.add(gj as usize);
                    gj += 1;
                } else {
                    while go < novf && (ovf[go].page < g0 || ovf[go].page >= g1) {
                        go += 1;
                    }
                    if go >= novf {
                        break;
                    }
                    b = ovf[go].b;
                    go += 1;
                }
                if (*b).inv_hit != 0 {
                    k += 1;
                    continue;
                }
            } else {
                if k >= n_cand {
                    break;
                }
                b = *(*jit).live.add(k);
                (*b).inv_hit = 0;
            }
            k += 1;
            if (*b).n_insns <= 0 {
                continue;
            }
            if (*b).ghi == 0 {
                block_gspan(b);
            }
            if ranges_overlap(xlo, xlen, (*b).glo, (*b).ghi - (*b).glo) == 0 {
                continue;
            }
            for i in 0..(*b).n_insns {
                if ranges_overlap(xlo, xlen, blk_insn_rip(b, i), u64::from(blk_insn_len(b, i))) != 0 {
                    (*b).inv_hit = 1;
                    hits.push(b);
                    break;
                }
            }
        }
        if !hits.is_empty() {
            invalidated = 1;
            if noprec || hit_ranges_build(&raw mut hr, hits.as_ptr(), hits.len()) == 0 {
                invalidated = 2;
                invalidate_all_locked(jit);
            } else {
                retire_hit_blocks_locked(vm, jit, hits.as_mut_ptr(), hits.len(), &raw const hr);
            }
        }
        let mut gg = addr;
        while gg < addr + len {
            if gran_any(gg, gg + g) == 0 {
                invmap_clear_range(jit, gg, gg + g);
            }
            gg += g;
        }
        jl_release();
        if invalidated == 1 && G_RETIRE_SWEEP.load(Relaxed) & 255 != 0 {
            crate::vm::vm_purge_jit_ras_if(vm, ras_entry_in_hits_c, (&raw mut hr).cast());
        } else if invalidated != 0 {
            crate::vm::vm_purge_jit_ras(vm);
        }
        libc::free(hr.v.cast());
        if invalidated != 0 && t0 != 0 {
            JIT_RETIRE_NS.fetch_add(crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) - t0, Relaxed);
        }
    }
}

/// ras_entry_in_hits with the C ABI the purge takes.
unsafe extern "C" fn ras_entry_in_hits_c(entry: *const c_void, arg: *mut c_void) -> i32 {
    // SAFETY: as ras_entry_in_hits.
    unsafe { ras_entry_in_hits(entry, arg) }
}
