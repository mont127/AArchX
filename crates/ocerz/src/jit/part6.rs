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

use crate::a64emit::*;
use crate::cpu::Cpu;
use crate::decode::{X86Insn, X86Operand};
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
            *out = trunc(o.imm, size);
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
        let kind = recipe.kind;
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
/// `vm`, `jit` and `fb` valid.
pub(super) unsafe fn retire_fault_blocks(
    vm: *mut Vm,
    jit: *mut Jit,
    fb: *const JitBlock,
    block_rip: u64,
    fault_rip: u64,
    mode32: i32,
) {
    jl_acquire(line!() as i32);
    // SAFETY: per the contract; under the JIT lock.
    unsafe {
        let b = cache_lookup(jit, block_rip, mode32);
        if !b.is_null() && (*b).code.is_some() {
            flip_retire_locked(vm, jit, b);
        }
        if fb != b.cast_const() && blk_is_cont(fb) != 0 {
            flip_retire_locked(vm, jit, fb.cast_mut());
        }
        if fault_rip != block_rip {
            let f = cache_lookup(jit, fault_rip, mode32);
            if !f.is_null() && (*f).code.is_some() {
                flip_retire_locked(vm, jit, f);
            }
        }
        jl_release();
        crate::vm::vm_purge_jit_ras(vm);
    }
}

/// Port of C `retire_stale_copy` (src/jit.c:29502): a placed copy is one of several live blocks of its rip, so a fault
/// in it may not be in the one the cache returns.
///
/// # Safety
///
/// As [`retire_fault_blocks`].
pub(super) unsafe fn retire_stale_copy(vm: *mut Vm, jit: *mut Jit, b: *const JitBlock) {
    // SAFETY: per the contract.
    unsafe {
        if blk_is_cont(b) == 0 {
            return;
        }
        jl_acquire(line!() as i32);
        flip_retire_locked(vm, jit, b.cast_mut());
        jl_release();
        crate::vm::vm_purge_jit_ras(vm);
    }
}

/// Port of C `ocerz_jit_note_commpage_fault` (src/jit.c:29512).
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_note_commpage_fault(vm: *mut Vm, host_pc: *const c_void, fault_rip: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        let b = fault_block(jit, host_pc.cast());
        if b.is_null() {
            return 0;
        }
        let fresh = cp_marked((*b).key) == 0;
        cp_mark((*b).key);
        cp_mark(blk_tkey(b, fault_rip));
        if env_set!(c"OCERZ_CP_NOINVAL") {
            return 1;
        }
        retire_after_fault(vm, jit, b, fault_rip, fresh)
    }
}

/// Port of C `ocerz_jit_note_lowspec_fault` (src/jit.c:29543): an access translated with the orr alone faulted above
/// the low window ("an orr for a guard"): the instruction is marked, or its block if it was marked already, and the
/// block retired.  `kept` says the address is one that is kept unmapped for this, where nothing else faults; otherwise
/// 0 if the block made no such access (the block a pc is found in is not always the one that owns it: a continuation
/// placed in its caller).
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_note_lowspec_fault(
    vm: *mut Vm,
    host_pc: *const c_void,
    fault_rip: u64,
    host_addr: u64,
    kept: i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        let b = fault_block(jit, host_pc.cast());
        if b.is_null() || (kept == 0 && (*b).lowspec == 0) {
            return 0;
        }
        let fresh = ls_has(fault_rip) == 0;
        if fresh {
            ls_add(fault_rip);
        } else {
            ls_add((*b).key | LS_BLK);
        }
        let faults = G_LS_FAULTS.fetch_add(1, Relaxed) + 1;
        let region = ls_region(fault_rip) as usize;
        let count = &mut (&mut *G_LS_REGION.get())[region];
        if u64::from(*count) < LS_REGION_MAX {
            *count += 1;
        }
        if env_set!(c"OCERZ_LOWSPEC_LOG") {
            diag!(
                "ocerz: LOWSPEC[{}] block {} instruction {} at host {} {} ({faults} faults, {} made)\n",
                std::process::id(),
                Hx(blk_rip(b)),
                Hx(fault_rip),
                Hx(host_addr),
                if fresh {
                    "takes the guard from now on"
                } else {
                    "again: its block takes the guards"
                },
                G_LS_MADE.load(Relaxed)
            );
        }
        if !fresh && cache_lookup_k(jit, (*b).key) != b.cast_mut() {
            retire_stale_copy(vm, jit, b);
            return 1;
        }
        retire_fault_blocks(vm, jit, b, blk_rip(b), fault_rip, blk_mode32(b));
    }
    1
}

/// Port of C `ocerz_jit_note_align_fault` (src/jit.c:29571).
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_note_align_fault(vm: *mut Vm, host_pc: *const c_void, fault_rip: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        let b = fault_block(jit, host_pc.cast());
        if b.is_null() {
            return 0;
        }
        let plain = if G_SR.load(Relaxed) != 0 {
            (*b).key & JIT_KEY_PLAIN != 0
        } else {
            (*jit).plain_mem != 0
        };
        if plain {
            return 0;
        }
        let ik = blk_tkey(b, fault_rip);
        let mut fresh = al_marked(ik) == 0;
        if fresh {
            al_mark(ik);
        } else {
            fresh = al_marked((*b).key | AL_BLK_TAG) == 0;
            al_mark((*b).key | AL_BLK_TAG);
        }
        retire_after_fault(vm, jit, b, fault_rip, fresh)
    }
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
        // SAFETY: not null, as just tested, and the caller's VM.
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

/// Port of C `ocerz_jit_hotpatch_align` (src/jit.c:29629): branches a misaligned access to an arm that handles it.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_hotpatch_align(vm: *mut Vm, host_pc: *const c_void) -> i32 {
    // SAFETY: per the contract; a pc in the arena is a readable instruction word.
    unsafe {
        let jit = jit_of(vm);
        let site = host_pc.cast::<u32>().cast_mut();
        if jit.is_null() || jit_pc_in_arena(vm, host_pc) == 0 {
            return 0;
        }
        let w = *site;
        if w & 0xfc00_0000 == 0x1400_0000 {
            return 2;
        }
        let opc = (w >> 22) & 3;
        let is_acc = w & 0x3f20_0c00 == 0x1900_0000;
        let is_lds = is_acc && opc >= 2;
        let is_ld = is_acc && opc != 0;
        let is_st = is_acc && opc == 0;
        if !is_ld && !is_st {
            return 0;
        }
        let size = 1i32 << (w >> 30);
        if size < 2 || (is_lds && size == 8) {
            return 0;
        }
        let mut imm9 = ((w >> 12) & 0x1ff) as i32;
        if imm9 & 0x100 != 0 {
            imm9 -= 0x200;
        }
        let rn = ((w >> 5) & 31) as i32;
        let rt = (w & 31) as i32;
        if rn == 31 || (rt == 31 && !is_st) {
            return 0;
        }
        let mut pair = false;
        if is_st && size == 8 && rt == JT0 && imm9 <= 247 {
            let w2 = *site.add(1);
            let want = (w & !(0x1ff << 12) & !0x1f) | ((((imm9 + 8) as u32) & 0x1ff) << 12) | JTU as u32;
            pair = w2 == want;
        }
        let mut sc = [JTF, JTT];
        let mut n = 0;
        for cand in [JTF, JTT, JTU] {
            if n < 2 && cand != rt && cand != rn && !(pair && cand == JTU) {
                sc[n] = cand;
                n += 1;
            }
        }
        let blk = fault_block(jit, site);
        let a = AlignAcc {
            w,
            size,
            rt,
            rn,
            imm9,
            is_ld,
            is_lds,
            lds_sf: i32::from(opc == 2),
            pair,
            use_dmb: !blk.is_null() && (*blk).ordered_loads != 0,
            ta: sc[0],
            s1: sc[1],
        };

        jl_acquire(line!() as i32);
        let done = place_align_arm(jit, &a, site);
        jl_release();
        if done && crate::jit::PERFSTAT.load(Relaxed) > 0 {
            PS_ALIGN_PATCHES.fetch_add(1, Relaxed);
        }
        if done && env_set!(c"OCERZ_ALPATCHLOG") {
            log_align_patch(jit, &a, site);
        }
        i32::from(done)
    }
}

/// Port of C `ocerz_jit_fault_pair` (src/jit.c:29771): whether the faulting word is a paired vector load or store.
///
/// # Safety
///
/// `host_pc` a readable instruction word.
pub unsafe fn jit_fault_pair(host_pc: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let w = unsafe { *host_pc.cast::<u32>() };
    i32::from(w & 0xffc0_0000 == 0xad40_0000 || w & 0xffc0_0000 == 0xad00_0000)
}

/// Port of C `ocerz_jit_fault_rip` (src/jit.c:29777).
///
/// # Safety
///
/// `vm` null or valid; `out_rip` writable.
pub unsafe fn jit_fault_rip(vm: *const Vm, host_pc: *const c_void, out_rip: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let b = fault_block(jit_of(vm), host_pc.cast());
        if b.is_null() || (*b).insn_off.is_null() {
            return 0;
        }
        let i = fault_insn_index(b, host_pc.cast());
        if i < 0 {
            return 0;
        }
        *out_rip = blk_insn_rip(b, i);
    }
    1
}

/// Port of C `ocerz_jit_fault_info` (src/jit.c:29791).
///
/// # Safety
///
/// `vm` null or valid; `out` null or writable.
pub unsafe fn jit_fault_info(vm: *const Vm, host_pc: *const c_void, out: *mut JitFaultInfo) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let pc = host_pc.cast::<u32>();
        let b = fault_block(jit_of(vm), pc);
        if b.is_null() || out.is_null() {
            return 0;
        }
        let mut info = JitFaultInfo {
            block_rip: blk_rip(b),
            host_word: pc.offset_from(blk_base(b)) as u32,
            insn_index: fault_insn_index(b, pc),
            ..JitFaultInfo::default()
        };
        if info.insn_index >= 0 {
            info.insn_rip = blk_insn_rip(b, info.insn_index);
        }
        info.n_pinned = (*b).n_pinned;
        info.pin_class = (*b).pin_class;
        let holds = (*b).host_holds;
        info.host_holds = holds;
        *out = info;
    }
    1
}

/// Port of C `ocerz_jit_prof_op` (src/jit.c:29814): for OCERZ_GUESTPROF, the x86 operation whose translation holds
/// host_pc, how many host words into it the pc is (63 for one of its out-of-line arms), and whether its first memory
/// operand is addressed through a register.  Answers 0 in a block's prologue and outside any block.
///
/// # Safety
///
/// `vm` null or valid; the out pointers writable.
pub unsafe fn jit_prof_op(vm: *const Vm, host_pc: *const c_void, op: *mut u32, word: *mut u32, mem: *mut u32) -> i32 {
    use crate::decode::OPK_MEM;
    // SAFETY: per the contract.
    unsafe {
        let pc = host_pc.cast::<u32>();
        let b = fault_block(jit_of(vm), pc);
        let k = if b.is_null() { -1 } else { fault_insn_index(b, pc) };
        if k < 0 || k >= (*b).n_insns {
            return 0;
        }
        let off = pc.offset_from(blk_base(b)) as u32;
        let at = *(*b).insn_off.add(k as usize);
        let end = if k + 1 < (*b).n_insns {
            *(*b).insn_off.add(k as usize + 1)
        } else {
            (*b).code_words
        };
        *op = blk_insn_op(b, k);
        *word = if off >= at && off < end { (off - at).min(62) } else { 63 };
        *mem = 0;
        let full = blk_insn_full(b, k);
        if !full.is_null() {
            let full = &*full;
            if let Some(m) = full
                .ops
                .iter()
                .take(usize::from(full.nops).min(3))
                .find(|m| u32::from(m.kind) == OPK_MEM)
            {
                use crate::cpu::{RBP, REG_NONE, RSP};
                *mem = if m.riprel != 0 || (u32::from(m.base) == REG_NONE && u32::from(m.index) == REG_NONE) {
                    1
                } else if u32::from(m.base) == RSP || u32::from(m.base) == RBP {
                    2
                } else {
                    3
                };
            }
        }
    }
    1
}

/// Port of C `ocerz_jit_code_range` (src/jit.c:29839).
///
/// # Safety
///
/// `vm` null or valid; the out pointers writable.
pub unsafe fn jit_code_range(vm: *mut Vm, lo: *mut *const u32, hi: *mut *const u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        if jit.is_null() {
            return 0;
        }
        *lo = (*jit).code_base;
        *hi = (*jit).code_cur;
    }
    1
}

/// Port of C `ocerz_jit_owner_pid` (src/jit.c:29847).
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_owner_pid(vm: *mut Vm) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        if jit.is_null() { -1 } else { (*jit).owner_pid }
    }
}

/// Port of C `ocerz_jit_forget` (src/jit.c:29852): drops the JIT in a child that cannot use its parent's.
///
/// # Safety
///
/// `vm` null or valid; no other thread in the JIT.
pub unsafe fn jit_forget(vm: *mut Vm) {
    // SAFETY: per the contract.
    unsafe {
        libc::pthread_mutex_init(JIT_LOCK.get(), core::ptr::null());
        G_XLAT_JIT.store(core::ptr::null_mut(), Relaxed);
        G_ARENA_JIT.store(core::ptr::null_mut(), Relaxed);
        G_N_RAS_CELLS.store(0, Relaxed);
        G_RAS_SLOT_N.store(0, Relaxed);
        (*G_PENDING.get()).fill(core::ptr::null_mut());
        if !vm.is_null() {
            (*vm).jit = core::ptr::null_mut();
        }
    }
}

/// Port of C `ocerz_jit_create` (src/jit.c:29864): the JIT's state and its code arena, or null when there can be none.
///
/// # Safety
///
/// `vm` valid.
pub unsafe fn jit_create(vm: *mut Vm) -> *mut Jit {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract; all of Jit's fields are valid when zero.
    unsafe {
        let jit = libc::calloc(1, size_of::<Jit>()).cast::<Jit>();
        if jit.is_null() {
            return none;
        }
        (*jit).vm = vm;
        (*jit).plain_mem = i32::from(
            (*vm).jit_ordered_required.load(Relaxed) == 0
                && ((*vm).jit_plain_mem.load(Relaxed) != 0 || getenv(c"OCERZ_PLAIN_MEM").is_some()),
        );
        for k in 0..2 {
            let size = 16usize << IND_WIDE_BITS;
            let mut p: *mut c_void = core::ptr::null_mut();
            (*jit).ind_wide[k] = if libc::posix_memalign(&raw mut p, 16384, size) == 0 {
                libc::memset(p, 0, size);
                p.cast()
            } else {
                core::ptr::null_mut()
            };
        }
        // under hardware TSO the ordered translations cost what plain ones do, and the single runner has nothing to win
        if (*jit).plain_mem != 0
            && crate::globals::MODE.load(Relaxed) == crate::mode::MODE_CACHE as i32
            && crate::mem::LOW_BASE.load(Relaxed) == 0
            && crate::m32::M32_ACTIVE.load(Relaxed) == 0
            && env_set!(c"OCERZ_SINGLE_RUNNER")
            && crate::cpu::HWTSO_ON.load(Acquire) == 0
        {
            G_SR.store(1, Relaxed);
            G_SR_VM.store(vm, Relaxed);
            G_SR_RUNNERS.store(1, Relaxed);
            T_SR_COUNTED.set(1);
            T_SR_KBIT.set(JIT_KEY_PLAIN);
            T_SR_GEN.set(0); // syncs, and acknowledges, at its first step
            libc::atexit(sr_report_atexit);
            sr_verify_start();
        }
        if crate::tcache::tcache_mode() == crate::tcache::TC_ON as i32 {
            tc_prep_init();
        }
        let bytes = jit_code_bytes();
        let p = libc::mmap(
            core::ptr::null_mut(),
            bytes,
            libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
            libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT,
            -1,
            0,
        );
        if p == libc::MAP_FAILED {
            ocerz_log!("JIT unavailable (MAP_JIT failed); using interpreter\n");
            libc::free(jit.cast());
            return none;
        }
        (*jit).owner_pid = libc::getpid();
        (*jit).code_base = p.cast();
        (*jit).code_cur = p.cast();
        G_ARENA_JIT.store(jit, Relaxed);
        let leaf_lo = crate::leaf::ocerz_leaf_lo.as_ptr();
        let leaf_bytes = crate::leaf::ocerz_leaf_hi.as_ptr() as usize - leaf_lo as usize;
        if leaf_bytes != 0 && leaf_bytes + 64 < bytes {
            crate::a64emit::jit_write_protect(false);
            core::ptr::copy_nonoverlapping(leaf_lo, p.cast::<u8>(), leaf_bytes);
            crate::a64emit::jit_write_protect(true);
            crate::a64emit::icache_invalidate(p.cast::<u32>(), leaf_bytes);
            (*jit).leaf_near = p.cast();
            (*jit).code_cur = p.cast::<u8>().add((leaf_bytes + 63) & !63).cast();
            LEAF_NEAR_HI.store(p as u64 + leaf_bytes as u64, Release);
            LEAF_NEAR_LO.store(p as u64, Release);
        }
        (*jit).code_start = (*jit).code_cur;
        (*jit).code_end = p.cast::<u8>().add(bytes).cast();
        (*jit).code_bytes = bytes;
        ocerz_log!(
            "JIT code arena {} MB reserved at [{:p},{:p})\n",
            bytes >> 20,
            p,
            (*jit).code_end
        );
        jit
    }
}

/// C `static OcerzJit * g_ps_atexit_jit` (src/jit.c:29923).
pub(super) static G_PS_ATEXIT_JIT: core::sync::atomic::AtomicPtr<Jit> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ps_report_atexit` (src/jit.c:29924).
pub(super) extern "C" fn ps_report_atexit() {
    let jit = G_PS_ATEXIT_JIT.load(Relaxed);
    if !jit.is_null() {
        // SAFETY: the JIT registered for the report is never freed without clearing it.
        unsafe { ps_report(jit) };
    }
}

/// Port of C `block_destroy` (src/jit.c:29930).
///
/// # Safety
///
/// `b` valid, unreachable and not used again.
pub(super) unsafe fn block_destroy(b: *mut JitBlock) {
    // SAFETY: per the contract; every pointer was allocated with malloc or is null.
    unsafe {
        if !(*b).lay.is_null() && (*b).pro_w == 0 {
            libc::free((*b).lay.cast());
        }
        if (*b).slab != 0 {
            preds_free(b);
            libc::free(b.cast());
            return;
        }
        libc::free((*b).insn_off.cast());
        libc::free((*b).oslow.cast());
        libc::free((*b).lanerec.cast());
        libc::free((*b).fault_flags.cast());
        libc::free((*b).push_fix.cast());
        libc::free((*b).pushelide.cast());
        libc::free((*b).insns.cast());
        libc::free((*b).iref.cast());
        libc::free((*b).kept.cast());
        libc::free((*b).edges.cast());
        libc::free((*b).prof.cast());
        preds_free(b);
        libc::free(b.cast());
    }
}

/// Port of C `block_list_destroy` (src/jit.c:29954).
///
/// # Safety
///
/// As [`block_destroy`], for every block of the chain.
pub(super) unsafe fn block_list_destroy(mut b: *mut JitBlock) {
    while !b.is_null() {
        // SAFETY: per the contract.
        unsafe {
            let next = (*b).hnext;
            block_destroy(b);
            b = next;
        }
    }
}

/// Port of C `retired_list_destroy` (src/jit.c:29963).
///
/// # Safety
///
/// As [`block_list_destroy`].
pub(super) unsafe fn retired_list_destroy(mut b: *mut JitBlock) {
    while !b.is_null() {
        // SAFETY: per the contract.
        unsafe {
            let next = (*b).retired_next;
            block_destroy(b);
            b = next;
        }
    }
}

/// Port of C `code_index_destroy` (src/jit.c:29972).
///
/// # Safety
///
/// `index` null or the newest of a chain no longer read.
pub(super) unsafe fn code_index_destroy(mut index: *mut JitCodeIndex) {
    while !index.is_null() {
        // SAFETY: per the contract.
        unsafe {
            let older = (*index).older;
            libc::free(index.cast());
            index = older;
        }
    }
}

/// Port of C `pending_clear` (src/jit.c:29981).
pub(super) fn pending_clear() {
    // SAFETY: the pending table is only touched under the JIT lock or at teardown.
    unsafe {
        for slot in (*G_PENDING.get()).iter_mut() {
            let mut e = *slot;
            while !e.is_null() {
                let next = (*e).next;
                pend_del(e);
                e = next;
            }
            *slot = core::ptr::null_mut();
        }
    }
}

/// Port of C `ocerz_jit_destroy` (src/jit.c:29994).
///
/// # Safety
///
/// `jit` null or valid, with no thread running its code; not used again.
pub unsafe fn jit_destroy(jit: *mut Jit) {
    if jit.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        if crate::jit::PERFSTAT.load(Relaxed) > 0 {
            ps_report(jit);
        }
        for i in 0..(*jit).buckets.len() {
            block_list_destroy((*jit).buckets[i]);
        }
        retired_list_destroy((*jit).retired);
        pending_clear();
        code_index_destroy((*jit).ci);
        code_index_destroy((*jit).hci);
        libc::munmap((*jit).code_base.cast(), (*jit).code_bytes);
        libc::free(jit.cast());
    }
}

/// Port of C `ocerz_jit_blocks` (src/jit.c:30011).
///
/// # Safety
///
/// `jit` null or valid.
pub unsafe fn jit_blocks(jit: *const Jit) -> u64 {
    // SAFETY: per the contract.
    if jit.is_null() {
        0
    } else {
        // SAFETY: not null, as just tested; counters read as they stand.
        unsafe { (*jit).blocks_translated }
    }
}

/// C `static uint64_t g_flip_n_retire` (src/jit.c:30016).
pub(super) static G_FLIP_N_RETIRE: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_jit_prof_stats` (src/jit.c:30017).
///
/// # Safety
///
/// `vm` null or valid; the out pointers writable.
pub unsafe fn jit_prof_stats(vm: *const Vm, translated: *mut u64, live: *mut u64, retires: *mut u64, flips: *mut u64) {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        *translated = if jit.is_null() { 0 } else { (*jit).blocks_translated };
        *live = if jit.is_null() { 0 } else { (*jit).n_live as u64 };
        *retires = JIT_RETIRE_COUNT.load(Relaxed);
        *flips = G_FLIP_N_RETIRE.load(Relaxed);
    }
}

thread_local! {
    /// C `__thread sigjmp_buf * ocerz_jit_decode_recover`.
    pub static JIT_DECODE_RECOVER: core::cell::Cell<*mut crate::recover::RecoverBuf> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

thread_local! {
    /// C `__thread int ocerz_jit_wx_open`.
    pub static JIT_WX_OPEN: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// Port of C `stopcheck` (src/jit.c:30031): OCERZ_STOPCHECK reports a stop site whose word leaves its block.
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn stopcheck(b: *const JitBlock, site: *const u32, insn: u32, what: *const c_char) {
    if !cached!(bool, getenv(c"OCERZ_STOPCHECK").is_some()) || site.is_null() {
        return;
    }
    let tgt = site.wrapping_byte_offset(branch_offset(insn) as isize);
    // SAFETY: per the contract.
    unsafe {
        let lo = if (*b).code.is_some() {
            blk_base(b)
        } else {
            core::ptr::null()
        };
        let hi = if lo.is_null() {
            lo
        } else {
            lo.add((*b).code_words as usize)
        };
        if lo.is_null() || blk_has_pc(b, tgt) == 0 {
            diag!(
                "ocerz: STOPCHECK[{}] {} rip={} site={site:p} insn={insn:08x} tgt={tgt:p} block=[{lo:p},{hi:p})\n",
                std::process::id(),
                core::ffi::CStr::from_ptr(what).to_string_lossy(),
                Hx(blk_rip(b))
            );
        }
    }
}

/// Port of C `force_stop_sites_writable` (src/jit.c:30053): every stop site rewritten to leave its block.
///
/// # Safety
///
/// `jit` valid; under the JIT lock with the arena writable.
pub(super) unsafe fn force_stop_sites_writable(jit: *mut Jit) -> i32 {
    let mut patched = 0;
    // SAFETY: per the contract.
    unsafe {
        let mut p = (*jit).stop_blocks;
        while !p.is_null() {
            let b = &*p;
            stopcheck(p, b.stop_patch, b.stop_insn, c"stop".as_ptr());
            let extra = &b.stop_extra[..usize::from(b.n_stop_extra)];
            for x in extra {
                stopcheck(p, x.site, x.insn, c"extra".as_ptr());
            }
            if env_set!(c"OCERZ_STOPLOG") {
                let cur = if b.stop_patch.is_null() { 0 } else { *b.stop_patch };
                diag!(
                    "ocerz: STOPSITE rip={} patch={:p} cur={cur:08x} stop_insn={:08x}\n",
                    Hx(blk_rip(p)),
                    b.stop_patch,
                    b.stop_insn
                );
            }
            if !b.stop_patch.is_null() && b.stop_insn != 0 && *b.stop_patch != b.stop_insn {
                word_store(b.stop_patch, b.stop_insn);
                patched = 1;
            }
            for x in extra {
                if *x.site != x.insn {
                    word_store(x.site, x.insn);
                    patched = 1;
                }
            }
            for e in edges_of(p) {
                let cs = e.cond_site;
                if !cs.is_null() && e.cond_orig != 0 && *cs != e.cond_orig && edge_is_stop(b, e) {
                    word_store(cs, e.cond_orig);
                    patched = 1;
                }
            }
            p = b.stop_next;
        }
    }
    patched
}

/// C `uint64_t ocerz_jit_retire_count`.
pub static JIT_RETIRE_COUNT: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_leaf_near_lo`.
pub static LEAF_NEAR_LO: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_leaf_near_hi`.
pub static LEAF_NEAR_HI: AtomicU64 = AtomicU64::new(0);

/// Port of C `invalidate_all_locked` (src/jit.c:30090): every translation retired.
///
/// # Safety
///
/// `jit` valid; under the JIT lock.
pub(super) unsafe fn invalidate_all_locked(jit: *mut Jit) {
    let mut patched = 0;
    JIT_RETIRE_COUNT.fetch_add(1, Release);
    // SAFETY: per the contract.
    unsafe {
        for k in 0..(*jit).n_live {
            let blk = live_block(jit, k);
            let l = (*blk).lay;
            if !l.is_null() && (*l).child == blk && (*l).placed != 0 {
                cont_unplace(l);
            }
        }
        crate::a64emit::jit_write_protect(false);
        patched |= force_stop_sites_writable(jit);
        for i in 0..G_N_RAS_CELLS.load(Relaxed) {
            cell_store(ras_cell(i), core::ptr::null_mut());
        }
        for k in 0..(*jit).n_live {
            for e in edges_of(live_block(jit, k)) {
                let at = e.patch_b;
                if !at.is_null() && e.fallback_insn != 0 && *at != e.fallback_insn {
                    word_store(at, e.fallback_insn);
                    patched = 1;
                }
                let cs = e.cond_site;
                if !cs.is_null() && e.cond_orig != 0 && *cs != e.cond_orig {
                    word_store(cs, e.cond_orig);
                    patched = 1;
                }
            }
        }
        crate::a64emit::jit_write_protect(true);
        if patched != 0 {
            icache_whole_arena(jit);
        }

        for k in 0..(*jit).n_live {
            let h = hash_key((*live_block(jit, k)).key) as usize;
            core::sync::atomic::AtomicPtr::from_ptr(&raw mut (*jit).buckets[h]).store(core::ptr::null_mut(), Release);
        }
        for k in 0..(*jit).n_live {
            let b = live_block(jit, k);
            (*b).retired_next = (*jit).retired;
            (*jit).retired = b;
        }
        (*jit).n_live = 0;
        (*jit).code_lo = 0;
        (*jit).code_hi = 0;
        core::ptr::write_bytes(&raw mut (*jit).invmap, 0, 1);
        (*jit).invmap_full = 0;
        gran_clear_all();

        pending_clear();
        let slots = G_RAS_SLOTS.load(Relaxed);
        for i in 0..G_RAS_SLOT_N.load(Relaxed) as usize {
            cell_store(slots.add(i), core::ptr::null_mut());
        }
        psc_clear_all();
    }
}

/// Port of C `ocerz_jit_invalidate_all` (src/jit.c:30147).
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_invalidate_all(vm: *mut Vm) {
    if vm.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let jit = (*vm).jit;
        if !jit.is_null() {
            jl_acquire(line!() as i32);
            invalidate_all_locked(jit);
            jl_release();
        }
        crate::vm::vm_purge_jit_ras(vm);
    }
}

/// Port of C `ranges_overlap` (src/jit.c:30161).
pub(super) fn ranges_overlap(a: u64, alen: u64, b: u64, blen: u64) -> i32 {
    if alen == 0 || blen == 0 {
        return 0;
    }
    i32::from(if a <= b { b - a < alen } else { a - b < blen })
}

/// Port of C `invmap_check_reject` (src/jit.c:30169): OCERZ_INVMAP_CHECK aborts when a range the filters passed over
/// does overlap a block.
///
/// # Safety
///
/// `jit` valid; under the JIT lock.
pub(super) unsafe fn invmap_check_reject(jit: *const Jit, addr: u64, len: u64) {
    // SAFETY: per the contract.
    unsafe {
        for k in 0..(*jit).n_live {
            let b = live_block(jit, k);
            for i in 0..(*b).n_insns {
                if ranges_overlap(addr, len, blk_insn_rip(b, i), blk_insn_len(b, i).into()) == 0 {
                    continue;
                }
                diag!(
                    "ocerz: INVMAP MISS[{}] addr={} len={} block={}\n",
                    std::process::id(),
                    Hx(addr),
                    Hx(len),
                    Hx(blk_rip(b))
                );
                libc::abort();
            }
        }
    }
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

/// Port of C `churn_note_refusal` (src/jit.c:30190): OCERZ_BLACKLOG's periodic report of the pages refused most.
pub(super) fn churn_note_refusal(_rip: u64) {
    if !cached!(bool, getenv(c"OCERZ_BLACKLOG").is_some()) {
        return;
    }
    static TOT: AtomicU64 = AtomicU64::new(0);
    let tot = TOT.fetch_add(1, Relaxed) + 1;
    if tot & 0xffff != 0 {
        return;
    }
    // SAFETY: the churn table is only touched under the JIT lock.
    let churn = unsafe { &mut *G_CHURN.get() };
    let np = churn
        .iter()
        .filter(|c| c.page != 0 && u64::from(c.hits) >= CHURN_LIMIT)
        .count();
    let mut line = format!(
        "ocerz: BLACKLOG[{}] refusals={}k blacklisted_pages={np} top:",
        std::process::id(),
        tot >> 10
    );
    for _ in 0..5 {
        let mut best = None;
        let mut bv = 0;
        for (k, c) in churn.iter().enumerate() {
            if c.refused > bv {
                bv = c.refused;
                best = Some(k);
            }
        }
        let Some(best) = best else { break };
        line += &format!(" {}={}k", Hx(churn[best].page << 16), bv >> 10);
        churn[best].refused = 0;
    }
    diag!("{line}\n");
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

/// Port of C `invsrc_note` (src/jit.c:30219): OCERZ_INVSRC counts invalidations and retirements by their caller.
pub(super) fn invsrc_note(page: u64, is_retire: i32) {
    if !cached!(bool, getenv(c"OCERZ_INVSRC").is_some()) {
        return;
    }
    let c = G_INV_CALLER.get();
    let mut i = (c.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as usize;
    // SAFETY: a debugging table; racing counts are tolerated as in C.
    let table = unsafe { &mut *G_INVSRC.get() };
    for _ in 0..256 {
        let e = &mut table[i];
        if e.caller == c || e.caller == 0 {
            e.caller = c;
            if is_retire != 0 {
                e.retires += 1;
            } else {
                e.bumps += 1;
                e.page = page << 16;
            }
            break;
        }
        i = (i + 1) & 255;
    }
    static TOT: AtomicU64 = AtomicU64::new(0);
    if is_retire != 0 {
        return;
    }
    let tot = TOT.fetch_add(1, Relaxed) + 1;
    if tot & 0x3ff != 0 {
        return;
    }
    let mut line = format!("ocerz: INVSRC[{}] bumps={tot} |", std::process::id());
    let mut used = [false; 256];
    let anchor = jit_step as *const () as u64;
    for _ in 0..6 {
        let mut best = None;
        let mut bv = 0;
        for (k, e) in table.iter().enumerate() {
            if !used[k] && e.bumps > bv {
                bv = e.bumps;
                best = Some(k);
            }
        }
        let Some(best) = best else { break };
        used[best] = true;
        let e = &table[best];
        line += &format!(
            " rel={}:b={},r={},pg={}",
            e.caller.wrapping_sub(anchor) as i64,
            e.bumps,
            e.retires,
            Hx(e.page)
        );
    }
    diag!("{line}\n");
}

/// Port of C `churn_bump` (src/jit.c:30265).
pub(super) fn churn_bump(rip: u64) {
    if G_CHURN_SUPPRESS.load(Relaxed) != 0 {
        return;
    }
    invsrc_note(rip >> 16, 0);
    let page = rip >> 16;
    let mut i = churn_slot(page);
    // SAFETY: the churn table is only touched under the JIT lock.
    let churn = unsafe { &mut *G_CHURN.get() };
    for _ in 0..8 {
        let e = &mut churn[i];
        if e.page == page {
            e.hits += 1;
            e.last_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
            if u64::from(e.hits) == CHURN_LIMIT && getenv(c"OCERZ_CHURNLOG").is_some() {
                diag!(
                    "ocerz: CHURN[{}] blacklist page={}\n",
                    std::process::id(),
                    Hx(page << 16)
                );
            }
            return;
        }
        if e.page == 0 {
            e.page = page;
            e.hits = 1;
            e.last_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
            return;
        }
        i = (i + 1) & (CHURN_SLOTS as usize - 1);
    }
}

/// Port of C `churn_blacklisted` (src/jit.c:30288): whether code of `rip`'s page is rewritten too often to translate.
pub(super) fn churn_blacklisted(rip: u64) -> i32 {
    let page = rip >> 16;
    let mut i = churn_slot(page);
    // SAFETY: the churn table is only touched under the JIT lock.
    let churn = unsafe { &mut *G_CHURN.get() };
    for _ in 0..8 {
        let e = &mut churn[i];
        if e.page == page {
            if u64::from(e.hits) < CHURN_LIMIT {
                return 0;
            }
            let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
            let quiet = now - e.last_ns > CHURN_QUIET_NS;
            if !quiet {
                e.refused += 1;
                if e.refused <= CHURN_REFUSE_MAX {
                    return 1;
                }
            }
            e.hits = CHURN_LIMIT as u32 - 1;
            e.last_ns = now;
            e.refused = 0;
            if getenv(c"OCERZ_CHURNLOG").is_some() {
                let what = if quiet { "reprieve" } else { "cost-reprieve" };
                diag!("ocerz: CHURN[{}] {what} page={}\n", std::process::id(), Hx(page << 16));
            }
            return 0;
        }
        if e.page == 0 {
            return 0;
        }
        i = (i + 1) & (CHURN_SLOTS as usize - 1);
    }
    0
}

/// Port of C `branch_word_target` (src/jit.c:30322): where the branch word `w` at `site` goes, or null.
///
/// # Safety
///
/// `site` a word of the arena.
pub(super) unsafe fn branch_word_target(site: *mut u32, w: u32) -> *mut u32 {
    // a branch chained to the word after it (seam_nop)
    if w == A64_NOP {
        return site.wrapping_add(1);
    }
    // b and bl (a chained direct call is a bl into its callee), b.cond, cbz and cbnz, and tbz and tbnz, which
    // chain_cond_short links too (a jcc on one bit): one this did not read was never cut, so the block it led to went
    // on running after it was retired
    let off = if w & 0x7c00_0000 == 0x1400_0000 {
        i64::from(((w << 6) as i32) >> 6)
    } else if w & 0xff00_0010 == 0x5400_0000 || w & 0x7e00_0000 == 0x3400_0000 {
        i64::from(((((w >> 5) & 0x7ffff) << 13) as i32) >> 13)
    } else if w & 0x7e00_0000 == 0x3600_0000 {
        i64::from(((((w >> 5) & 0x3fff) << 18) as i32) >> 18)
    } else {
        return core::ptr::null_mut();
    };
    site.wrapping_offset(off as isize)
}

/// Port of C `chain_target` (src/jit.c:30356): where the chained branch at site lands.
///
/// A target out of a branch's reach is chained through a veneer (veneer_make: a literal load and a br), and the branch
/// lands on the veneer, not on the code it goes to.  Unchaining compared the veneer's address with the retired code, so
/// a chain through a veneer was never cut and the retired block went on running from it: after a write to its guest
/// code, the old code (smc_ras, with every chain made through a veneer, fails with a stale return site without this).
/// OCERZ_NO_VENEER_UNCHAIN=1 compares the veneer's address again.
///
/// # Safety
///
/// `jit` null or valid; `site` a word of its arena.
pub(super) unsafe fn chain_target(jit: *const Jit, site: *mut u32, w: u32) -> *mut u32 {
    // SAFETY: per the contract; a veneer pool is mapped whole.
    unsafe {
        let t = branch_word_target(site, w);
        let off = cached!(bool, getenv(c"OCERZ_NO_VENEER_UNCHAIN").is_some());
        if t.is_null() || jit.is_null() || off {
            return t;
        }
        for i in 0..(*jit).veneer_n as usize {
            let p = (*jit).veneer_pool[i] as usize;
            if (t as usize) < p || t as usize >= p + VENEER_POOL_BYTES {
                continue;
            }
            if *t != (0x5800_0040 | JTA as u32) || *t.add(1) != (0xd61f_0000 | ((JTA as u32) << 5)) {
                return t;
            }
            return t.add(2).cast::<u64>().read_unaligned() as *mut u32;
        }
        t
    }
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
/// Both point to a `CodeRange`.
pub(super) unsafe fn code_range_cmp(pa: *const c_void, pb: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (a, b) = unsafe { ((*pa.cast::<CodeRange>()).lo, (*pb.cast::<CodeRange>()).lo) };
    a.cmp(&b) as i32
}

/// Port of C `hit_ranges_build` (src/jit.c:30386): the code a set of retired blocks owns, as disjoint ranges sorted by
/// address.  A block is not one range once continuations are placed (blk_ranges): a copy lies inside its caller, and
/// its caller's own words are on both sides of it.
///
/// # Safety
///
/// `hr` writable; `hits` holds `n_hits` blocks.
pub(super) unsafe fn hit_ranges_build(hr: *mut HitRanges, hits: *const *mut JitBlock, n_hits: usize) -> i32 {
    // SAFETY: per the contract; each block has at most two ranges.
    unsafe {
        (*hr).n = 0;
        (*hr).v = libc::malloc(n_hits.max(1) * 2 * size_of::<CodeRange>()).cast();
        if (*hr).v.is_null() {
            return 0;
        }
        for m in 0..n_hits {
            let n = (*hr).n;
            (*hr).n = n + blk_ranges(*hits.add(m), (*hr).v.add(n)) as usize;
        }
        libc::qsort((*hr).v.cast(), (*hr).n, size_of::<CodeRange>(), Some(code_range_order));
    }
    1
}

/// Port of C `ptr_in_ranges` (src/jit.c:30398).
///
/// # Safety
///
/// `hr` built by [`hit_ranges_build`].
pub(super) unsafe fn ptr_in_ranges(hr: *const HitRanges, p: *const u32) -> i32 {
    if p.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let (mut lo, mut hi) = (0, (*hr).n);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if (*(*hr).v.add(mid)).lo <= p {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        i32::from(lo > 0 && p < (*(*hr).v.add(lo - 1)).hi)
    }
}

/// Port of C `live_index_of` (src/jit.c:30421): where blk is in jit->live, or n_live when it is not live.
///
/// A block goes in with its index in live_idx and leaves by the last one moving into its place with its live_idx set,
/// so one whose live_idx does not point back at it is not live: it was retired, or the arena was reset under it.  The
/// whole list was searched for it then, and in a CEF process the exits of retired blocks asked for their retirement
/// again and again, each a search of over 700,000 blocks that never found it.  OCERZ_LIVE_SCAN=1 searches again.
///
/// # Safety
///
/// `jit` and `blk` valid; under the JIT lock.
pub(super) unsafe fn live_index_of(jit: *const Jit, blk: *const JitBlock) -> usize {
    // SAFETY: per the contract.
    unsafe {
        let idx = (*blk).live_idx;
        if idx < (*jit).n_live && live_block(jit, idx).cast_const() == blk {
            return idx;
        }
        if cached!(bool, getenv(c"OCERZ_LIVE_SCAN").is_some())
            && let Some(k) = (0..(*jit).n_live).find(|&k| live_block(jit, k).cast_const() == blk)
        {
            return k;
        }
        (*jit).n_live
    }
}

/// Port of C `retire_unlink_hits` (src/jit.c:30433): takes the blocks out of the live list and the hash table.
///
/// # Safety
///
/// As [`live_index_of`], `hits` holding `n_hits` blocks.
pub(super) unsafe fn retire_unlink_hits(jit: *mut Jit, hits: *mut *mut JitBlock, n_hits: usize) {
    // SAFETY: per the contract.
    unsafe {
        for m in 0..n_hits {
            let b = *hits.add(m);
            let idx = live_index_of(jit, b);
            if idx == (*jit).n_live {
                continue;
            }
            let last = live_block(jit, (*jit).n_live - 1);
            *(*jit).live.add(idx) = last;
            (*last).live_idx = idx;
            (*jit).n_live -= 1;
            let h = hash_key((*b).key) as usize;
            let mut pp = &raw mut (*jit).buckets[h];
            while !(*pp).is_null() && *pp != b {
                pp = &raw mut (**pp).hnext;
            }
            if *pp == b {
                core::sync::atomic::AtomicPtr::from_ptr(pp).store((*b).hnext, Release);
            }
            gran_block(b, -1);
            tc_noload_add((*b).key);
            (*b).retired_next = (*jit).retired;
            (*jit).retired = b;
        }
    }
}

/// C `static unsigned int g_retire_sweep` (src/jit.c:30454).
pub(super) static G_RETIRE_SWEEP: AtomicU32 = AtomicU32::new(0);

/// Port of C `ras_entry_in_hits` (src/jit.c:30455).
///
/// # Safety
///
/// `arg` points to the `HitRanges`.
pub(super) unsafe fn ras_entry_in_hits(entry: *const c_void, arg: *mut c_void) -> i32 {
    // SAFETY: per the contract.
    unsafe { ptr_in_ranges(arg.cast(), (entry as usize & !3) as *const u32) }
}

/// Port of C `psc_mix_on` (src/jit.c:30465).
pub(super) fn psc_mix_on() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_PSC_MIX").is_none()))
}

/// Port of C `psc_cols` (src/jit.c:30472): the columns a block's entries can be in, a jmp site's and a call site's.
///
/// A PSC entry for a block sits in the column its own rip selects, bits 2-6, because the indirect tail stores the rip
/// it looked up beside that block's body.  Retiring bumps those columns' generations after the blocks have left the
/// hash table, so a miss that refills from the table never tags a retired body with a current generation.  A
/// generation that wraps clears its column.
pub(super) fn psc_cols(key: u64) -> u32 {
    let mut c = 1u32 << ((key >> 2) & (PSC_N - 1));
    if psc_mix_on() != 0 {
        c |= 1 << (((key ^ (key >> 5)) >> 2) & (PSC_N - 1));
    }
    c
}

/// Port of C `psc_retire_cols` (src/jit.c:30479).
///
/// # Safety
///
/// `vm` valid; under the JIT lock.
pub(super) unsafe fn psc_retire_cols(vm: *mut Vm, cols: u32) {
    // SAFETY: per the contract; the generations and tables are read concurrently by generated code.
    unsafe {
        for k in 0..PSC_N as usize {
            if cols >> k & 1 == 0 {
                continue;
            }
            let slot = AtomicU64::from_ptr(&raw mut (*vm).psc_gen[k]);
            let g = slot.load(Relaxed).wrapping_add(1 << PSC_GEN_SHIFT);
            if g == 0 {
                for i in 0..G_N_PSC_TABLES.load(Relaxed) {
                    let ent = (*G_PSC_TABLES.load(Relaxed).add(i)).add(k);
                    AtomicU64::from_ptr(&raw mut (*ent).rip).store(PSC_EMPTY_RIP, Release);
                    cell_store(&raw mut (*ent).body, core::ptr::null_mut());
                }
            }
            slot.store(g, Release);
        }
    }
}

/// Port of C `retire_hit_blocks_locked` (src/jit.c:30494): retires the blocks, cutting every way into their code.
///
/// # Safety
///
/// `vm`, `jit` valid; `hits` holds `n_hits` live blocks and `set` their ranges; under the JIT lock.
pub(super) unsafe fn retire_hit_blocks_locked(
    vm: *mut Vm,
    jit: *mut Jit,
    hits: *mut *mut JitBlock,
    n_hits: usize,
    set: *const HitRanges,
) {
    JIT_RETIRE_COUNT.fetch_add(1, Release);
    invsrc_note(0, 1);
    // SAFETY: per the contract.
    unsafe {
        let blocks = core::slice::from_raw_parts(hits, n_hits);
        let mut any_code = false;
        for &b in blocks {
            if (*b).code.is_some() {
                any_code = true;
                churn_bump(blk_insn_rip(b, 0));
            }
        }
        if !any_code {
            retire_unlink_hits(jit, hits, n_hits);
            return;
        }
        let full_scan = cached!(bool, getenv(c"OCERZ_RETIRE_SCAN").is_some());
        crate::a64emit::jit_write_protect(false);
        for i in 0..G_N_RAS_CELLS.load(Relaxed) {
            let cell = ras_cell(i);
            let e = core::sync::atomic::AtomicPtr::from_ptr(cell).load(Relaxed);
            if !e.is_null() && ras_entry_in_hits(e, set.cast_mut().cast()) != 0 {
                cell_store(cell, core::ptr::null_mut());
            }
        }
        for &p in blocks {
            let b = &*p;
            if !b.stop_patch.is_null() && b.stop_insn != 0 && *b.stop_patch != b.stop_insn {
                force_word(b.stop_patch, b.stop_insn);
            }
            for x in &b.stop_extra[..usize::from(b.n_stop_extra)] {
                if *x.site != x.insn {
                    force_word(x.site, x.insn);
                }
            }
            for e in edges_of(p) {
                let cs = e.cond_site;
                if !cs.is_null() && e.cond_orig != 0 && *cs != e.cond_orig && edge_is_stop(b, e) {
                    force_word(cs, e.cond_orig);
                }
            }
        }
        if full_scan {
            for k in 0..(*jit).n_live {
                let sblk = live_block(jit, k);
                if (*sblk).inv_hit != 0 {
                    continue;
                }
                for e in edges_of(sblk) {
                    unchain_edge(jit, e, set);
                }
            }
        } else {
            for &t in blocks {
                for q in 0..(*t).n_preds as usize {
                    let pred = &*(*t).preds.add(q);
                    let (sblk, i) = (pred.pb, usize::from(pred.e));
                    if (*sblk).inv_hit != 0 || i >= usize::from((*sblk).n_edges) {
                        continue;
                    }
                    unchain_edge(jit, &edges_of(sblk)[i], set);
                }
                (*t).n_preds = 0;
            }
        }
        crate::a64emit::jit_write_protect(true);
        retire_unlink_hits(jit, hits, n_hits);
        for &b in blocks {
            cont_detach(jit, b);
        }
        let slots = G_RAS_SLOTS.load(Relaxed);
        for i in 0..G_RAS_SLOT_N.load(Relaxed) as usize {
            let slot = slots.add(i);
            let e = core::sync::atomic::AtomicPtr::from_ptr(slot).load(Relaxed);
            if !e.is_null() && ras_entry_in_hits(e, set.cast_mut().cast()) != 0 {
                cell_store(slot, core::ptr::null_mut());
            }
        }
        G_RETIRE_SWEEP.fetch_add(1, Relaxed);
        let cols = blocks
            .iter()
            .filter(|&&b| (*b).code.is_some())
            .fold(0, |c, &b| c | psc_cols((*b).key));
        psc_retire_cols(vm, cols);
    }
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
/// `sb` and `b` valid, the arena writable.
pub(super) unsafe fn sig_stop_sites(sb: *mut SiteBatch, b: *mut JitBlock) {
    // SAFETY: per the contract.
    unsafe {
        let b = &*b;
        if !b.stop_patch.is_null() && b.stop_insn != 0 && *b.stop_patch != b.stop_insn {
            site_batch_store(sb, b.stop_patch, b.stop_insn);
        }
        for x in &b.stop_extra[..usize::from(b.n_stop_extra)] {
            if *x.site != x.insn {
                site_batch_store(sb, x.site, x.insn);
            }
        }
    }
}

/// Port of C `ocerz_jit_signal_stop` (src/jit.c:30785).
///
/// A guest signal for a thread running translated code is delivered where that code returns to the dispatcher, and a
/// loop that stays inside its blocks never returns there.  So the host handler calls this on the interrupted thread,
/// which does to the block the thread was in what a retire does: it unchains the block's chained edges, so its next
/// jump to another block goes through the dispatch stub, and rewrites its stop sites, so a loop inside it leaves at
/// its back-edge.  The same is done to the blocks those edges led to, a few hops on, because the thread may be on its
/// way into one of them.  The dispatch stub sees the pending signal and returns to the run loop, which delivers it.
/// The thread records each block it changed and which edges it unchained, and [`jit_signal_unstop`], called from the
/// run loop, puts them back: a stop site to the word it was translated with, an edge by chaining it again.  Another
/// thread in the same blocks meanwhile takes a trip or two through its dispatcher.
///
/// The handler does not take the JIT lock.  The thread that holds it is often the one that sent the signal,
/// translating the code it runs next, and a handler that waited for it, or gave up, would leave the loop running.  So
/// the handler can race a chain install on the same word.  Every word either side writes is a whole branch that is
/// valid on its own, so the worst case is an edge chained again before this thread passes it, and the signal waits
/// for the next stop as it did before.  The restore runs under the lock.  The blocks the walk reads stay allocated: a
/// retired block moves to jit->retired and is freed only with the whole JIT, which is why the fault handlers can read
/// them too.  A handler that interrupted host code rather than a block leaves the signal to the next return to the
/// dispatcher.  So does a loop through blocks the walk does not reach, such as one that returns through the
/// return-address stack into a block the walk did not visit, because the walk follows chained edges only.
///
/// # Safety
///
/// `vm` null or valid; `cpu` null or the interrupted thread's own.
pub unsafe fn jit_signal_stop(vm: *mut Vm, cpu: *mut Cpu, host_pc: *const c_void) -> i32 {
    const MAX: usize = crate::cpu::SIG_STOP_MAX as usize;
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        if jit.is_null() || cpu.is_null() || JL_HELD.get() != 0 || jit_pc_in_arena(vm, host_pc) == 0 {
            return 0;
        }
        let mut stopped = 0;
        let first = fault_block(jit, host_pc.cast());
        if first.is_null() || (*jit).stop_requested != 0 {
            return 0;
        }
        let mut todo = [core::ptr::null_mut::<JitBlock>(); MAX];
        let mut sb = SiteBatch::default();
        let mut n_todo = 1;
        todo[0] = first.cast_mut();
        crate::a64emit::jit_write_protect(false);
        let mut k = 0;
        while k < n_todo {
            let b = todo[k];
            k += 1;
            let n = (*cpu).sig_stop_n as usize;
            let j = (0..n).find(|&j| (*cpu).sig_stop_blk[j] == b.cast()).unwrap_or(n);
            if j == n {
                if n == MAX {
                    break;
                }
                (*cpu).sig_stop_blk[n] = b.cast();
                (*cpu).sig_stop_rip[n] = blk_rip(b);
                (*cpu).sig_stop_m32[n] = blk_mode32(b) as u8;
                (*cpu).sig_stop_edges[n] = 0;
                (*cpu).sig_stop_n = n as u32 + 1;
            }
            for (e, edge) in edges_of(b).iter().enumerate().take(8) {
                let (pb, cs) = (edge.patch_b, edge.cond_site);
                for site in [pb, cs] {
                    if site.is_null() {
                        continue;
                    }
                    let t = chain_target(jit, site, *site);
                    if t.is_null() || blk_has_pc(b, t) != 0 {
                        continue;
                    }
                    let tb = fault_block(jit, t).cast_mut();
                    let seen = tb.is_null() || todo[..n_todo].contains(&tb);
                    if !seen && n_todo < MAX {
                        todo[n_todo] = tb;
                        n_todo += 1;
                    }
                }
                if !pb.is_null() && edge.fallback_insn != 0 && *pb != edge.fallback_insn {
                    site_batch_store(&raw mut sb, pb, edge.fallback_insn);
                    (*cpu).sig_stop_edges[j] |= 1 << e;
                }
                if !cs.is_null() && edge.cond_orig != 0 && *cs != edge.cond_orig {
                    site_batch_store(&raw mut sb, cs, edge.cond_orig);
                    (*cpu).sig_stop_edges[j] |= 1 << e;
                }
            }
            sig_stop_sites(&raw mut sb, b);
            stopped = 1;
        }
        crate::a64emit::jit_write_protect(true);
        site_batch_flush(&raw mut sb);
        stopped
    }
}

/// Port of C `sig_rechain` (src/jit.c:30847): chains an edge a signal stop unchained.
///
/// # Safety
///
/// `jit` and `b` valid, `e` one of its edges; under the JIT lock.
pub(super) unsafe fn sig_rechain(jit: *mut Jit, b: *mut JitBlock, e: i32) {
    // SAFETY: per the contract.
    unsafe {
        let edge = &edges_of(b)[e as usize];
        let t = cache_lookup_k(jit, blk_tkey(b, edge.target_rip));
        if t.is_null() || (*t).code.is_none() || edge.patch_b.is_null() {
            return;
        }
        let dst = edge_destination(b, edge, t);
        if dst.is_null() {
            return;
        }
        if *edge.patch_b == edge.fallback_insn {
            chain_activate(edge.patch_b, dst);
        }
        chain_cond_short(
            if edge.probing != 0 {
                core::ptr::null_mut()
            } else {
                edge.cond_site
            },
            dst,
        );
        for q in 0..(*t).n_preds as usize {
            let p = &*(*t).preds.add(q);
            if p.pb == b && i32::from(p.e) == e {
                return;
            }
        }
        pred_add(t, b, e);
    }
}

/// Port of C `sig_unstop_site` (src/jit.c:30870): one stop site back to the word it was translated with.
///
/// # Safety
///
/// As [`sig_rechain`]; `sb` valid and `site` null or a word of the arena.
pub(super) unsafe fn sig_unstop_site(
    sb: *mut SiteBatch,
    jit: *mut Jit,
    b: *mut JitBlock,
    site: *mut u32,
    stop: u32,
    run: u32,
) {
    // SAFETY: per the contract.
    unsafe {
        if site.is_null() || *site != stop {
            return;
        }
        if let Some(e) = edges_of(b).iter().position(|e| e.patch_b == site) {
            sig_rechain(jit, b, e as i32);
            return;
        }
        if run == 0 || run == stop {
            return;
        }
        crate::a64emit::jit_write_protect(false);
        site_batch_store(sb, site, run);
        crate::a64emit::jit_write_protect(true);
    }
}

/// Port of C `ocerz_jit_signal_unstop` (src/jit.c:30886).
///
/// # Safety
///
/// `vm` null or valid; `cpu` the calling thread's.
pub unsafe fn jit_signal_unstop(vm: *mut Vm, cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        if jit.is_null() {
            (*cpu).sig_stop_n = 0;
            return;
        }
        let mut sb = SiteBatch::default();
        jl_acquire(line!() as i32);
        let mut i = 0;
        while i < (*cpu).sig_stop_n as usize && (*jit).stop_requested == 0 {
            let at = i;
            i += 1;
            let b = (*cpu).sig_stop_blk[at].cast::<JitBlock>();
            if (cache_lookup_k(jit, (*b).key) != b && blk_is_cont(b) == 0)
                || (*b).live_idx >= (*jit).n_live
                || live_block(jit, (*b).live_idx) != b
            {
                continue;
            }
            sig_unstop_site(&raw mut sb, jit, b, (*b).stop_patch, (*b).stop_insn, (*b).stop_run);
            for k in 0..usize::from((*b).n_stop_extra) {
                let x = &(*b).stop_extra[k];
                let (site, insn, run) = (x.site, x.insn, x.run);
                sig_unstop_site(&raw mut sb, jit, b, site, insn, run);
            }
            for e in 0..edges_of(b).len().min(8) {
                if (*cpu).sig_stop_edges[at] >> e & 1 != 0 {
                    sig_rechain(jit, b, e as i32);
                }
            }
        }
        site_batch_flush(&raw mut sb);
        (*cpu).sig_stop_n = 0;
        jl_release();
    }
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
/// `arg` a `JitPrefault` from malloc whose ranges are mapped; taken over.
pub(super) unsafe extern "C" fn jit_prefault_main(arg: *mut c_void) -> *mut c_void {
    let pf = arg.cast::<JitPrefault>();
    // SAFETY: per the contract; the touches add zero, leaving what others write as it is.
    unsafe {
        let p = &*pf;
        for i in 0..p.nlazy {
            let addr = *p.lazy.add(i) as usize;
            if crate::cache::cache_lazy_region(addr) != 0 {
                crate::cache::cache_lazy_fault(addr);
            }
        }
        libc::free(p.lazy.cast());
        for o in (0..p.nbuckets).step_by(16384) {
            AtomicU64::from_ptr(p.buckets.add(o).cast()).fetch_add(0, Relaxed);
        }
        crate::a64emit::jit_write_protect(false);
        let mut at = p.lo;
        while at < p.hi {
            core::sync::atomic::AtomicU32::from_ptr(at.cast()).fetch_add(0, Relaxed);
            at = at.wrapping_add(16384);
        }
        crate::a64emit::jit_write_protect(true);
        libc::free(pf.cast());
    }
    core::ptr::null_mut()
}

/// C `static int g_lazy_prefaulting` (src/jit.c:31414).
pub(super) static G_LAZY_PREFAULTING: AtomicI32 = AtomicI32::new(0);

/// pthread_create(3) form of [`jit_prefault_main`].
extern "C" fn prefault_thread(arg: *mut c_void) -> *mut c_void {
    // SAFETY: the argument prefault_start passed on.
    unsafe { jit_prefault_main(arg) }
}

/// Port of C `prefault_start` (src/jit.c:31416).
///
/// # Safety
///
/// As [`jit_prefault_main`].
pub(super) unsafe fn prefault_start(pf: *mut JitPrefault) {
    // SAFETY: per the contract; pthread attributes are initialised before use.
    unsafe {
        let mut t = core::mem::zeroed();
        let mut at = core::mem::zeroed();
        libc::pthread_attr_init(&raw mut at);
        libc::pthread_attr_setdetachstate(&raw mut at, libc::PTHREAD_CREATE_DETACHED);
        if ((*pf).lo >= (*pf).hi && (*pf).nbuckets == 0 && (*pf).nlazy == 0)
            || libc::pthread_create(&raw mut t, &raw const at, prefault_thread, pf.cast()) != 0
        {
            libc::free((*pf).lazy.cast());
            libc::free(pf.cast());
        }
        libc::pthread_attr_destroy(&raw mut at);
    }
}

/// Port of C `ocerz_jit_prefault_lazy` (src/jit.c:31436): the shared cache's slid pages a program's earlier launches
/// faulted in, filled in by a thread of their own as soon as the profile is open: they need the cache and the profile
/// and not the JIT, which comes later ([`jit_prefault`]), and the guest's thread meanwhile loads the program's disk
/// dependencies and applies its fixups.
pub fn jit_prefault_lazy() {
    let nolazy = cached!(
        bool,
        getenv(c"OCERZ_NO_LAZY_PREFAULT").is_some() || getenv(c"OCERZ_NO_JIT_PREFAULT").is_some()
    );
    if nolazy || G_LAZY_PREFAULTING.load(Relaxed) != 0 {
        return;
    }
    // SAFETY: an all-zero JitPrefault is valid; prefault_start takes it over.
    unsafe {
        let pf = libc::calloc(1, size_of::<JitPrefault>()).cast::<JitPrefault>();
        if pf.is_null() {
            return;
        }
        (*pf).lazy = crate::tcache::tcache_profile_lazy(&raw mut (*pf).nlazy);
        if (*pf).lazy.is_null() {
            (*pf).nlazy = 0;
        }
        G_LAZY_PREFAULTING.store(1, Relaxed);
        prefault_start(pf);
    }
}

/// Port of C `ocerz_jit_prefault` (src/jit.c:31452): a JIT page's first touch is a page fault, 2 to 5 us on the M5 for
/// a zero-filled 16 KB of MAP_JIT memory, and a warm launch writes its code into fresh pages one after another, tclsh
/// 18 MB of them, and hashes 30k blocks into an 8 MB bucket table at random: those faults were inside the record
/// copies and the cache inserts of the guest's thread.  When the program's profile opens, a thread of its own touches
/// the bucket table and as much of the arena past code_cur as the profile's records will fill (about 700 bytes each,
/// at most 64 MB), with an atomic add of 0 to one word of each page, which leaves whatever the guest's thread writes
/// there meanwhile as it is.  OCERZ_NO_JIT_PREFAULT=1 leaves the faults where they were.  First it fills in the shared
/// cache's slid pages the program's earlier launches faulted in (.lazy beside the profile): each was a SIGSEGV, a
/// pread, a rebase and a remap on the faulting thread, 308 of them in a tclsh start.  OCERZ_NO_LAZY_PREFAULT=1 leaves
/// those to the faults.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_prefault(vm: *mut Vm, records: usize) {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        if jit.is_null() || records == 0 || getenv(c"OCERZ_NO_JIT_PREFAULT").is_some() {
            return;
        }
        let want = records.saturating_mul(700).min(64 << 20);
        let pf = libc::calloc(1, size_of::<JitPrefault>()).cast::<JitPrefault>();
        if pf.is_null() {
            return;
        }
        jl_acquire(line!() as i32);
        let lo = (((*jit).code_cur as usize + 16383) & !16383) as *mut u8;
        let end = (*jit).code_end.cast::<u8>();
        (*pf).lo = lo;
        (*pf).hi = if lo.wrapping_add(want) < end {
            lo.wrapping_add(want)
        } else {
            end
        };
        (*pf).buckets = (&raw mut (*jit).buckets).cast();
        (*pf).nbuckets = size_of_val(&(*jit).buckets);
        jl_release();
        let nolazy = cached!(bool, getenv(c"OCERZ_NO_LAZY_PREFAULT").is_some());
        (*pf).lazy = if nolazy || G_LAZY_PREFAULTING.load(Relaxed) != 0 {
            core::ptr::null_mut()
        } else {
            crate::tcache::tcache_profile_lazy(&raw mut (*pf).nlazy)
        };
        if (*pf).lazy.is_null() {
            (*pf).nlazy = 0;
        }
        prefault_start(pf);
    }
}

/// Port of C `ocerz_jit_start_ordered` (src/jit.c:31485): the program's earlier launches needed ordered memory early
/// (tcache.c, profile_ord_decide), so this one translates ordered from the start, before there is a plain block to
/// throw away; nothing is "required" yet, and the event that requires it later finds the model already in place.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn jit_start_ordered(vm: *mut Vm) {
    // the single runner starts plain and keeps both; under hardware TSO it does not run (jit_create)
    if vm.is_null()
        || G_SR.load(Relaxed) != 0
        || (env_set!(c"OCERZ_SINGLE_RUNNER") && crate::cpu::HWTSO_ON.load(Acquire) == 0)
    {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        (*vm).jit_plain_mem.store(0, Relaxed);
        let jit = (*vm).jit;
        if jit.is_null() {
            return;
        }
        jl_acquire(line!() as i32);
        if (*jit).plain_mem != 0 {
            (*jit).plain_mem = 0;
            G_PLAIN_MEM.store(0, Relaxed);
            // none yet at the profile's opening: the tables need no clearing
            if (*jit).n_live != 0 {
                invalidate_all_locked(jit);
            }
        }
        jl_release();
        crate::vm::vm_purge_jit_ras(vm);
    }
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

/// Port of C `jit_interp_block` (src/jit.c:31585): runs a block that has no code of its own.
///
/// # Safety
///
/// `vm`, `cpu` and `b` valid; on the guest thread of `cpu`.
pub(super) unsafe fn jit_interp_block(vm: *mut Vm, cpu: *mut Cpu, b: *mut JitBlock) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if cached!(bool, getenv(c"OCERZ_IBLOG").is_some()) {
            diag!("ocerz: INTERP-BLOCK rip={} n={}\n", Hx(blk_rip(b)), (*b).n_insns);
        }
        if (*b).insns.is_null() {
            return crate::types::EUNSUP;
        }
        JIT_EXEC_STATE.set(2);
        crate::flags::ocerz_flags_materialize(cpu);
        if crate::jit::PERFSTAT.load(Relaxed) > 0 {
            (*b).exec_count += 1;
        }
        for i in 0..(*b).n_insns as usize {
            let insn = (*b).insns.add(i);
            let r = jit_exec_one(vm, cpu, insn);
            if r != crate::interp::STEP_OK as i32 {
                JIT_EXEC_STATE.set(0);
                return r;
            }
            if (*cpu).rip != (*insn).rip + u64::from((*insn).len) || (*cpu).interp_once != 0 {
                break;
            }
        }
        JIT_EXEC_STATE.set(0);
        crate::interp::STEP_OK as i32
    }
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

/// Port of C `ps_cmp` (src/jit.c:31612): PERFSTAT's slow operations, the most executed first.
///
/// # Safety
///
/// Both point to a `PsOpRow`.
pub(super) unsafe fn ps_cmp(a: *const c_void, bb: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (x, y) = unsafe { ((*a.cast::<PsOpRow>()).n, (*bb.cast::<PsOpRow>()).n) };
    y.cmp(&x) as i32
}

/// Port of C `ps_report` (src/jit.c:31618): OCERZ_PERFSTAT's report.
///
/// # Safety
///
/// `jit` valid.
pub(super) unsafe fn ps_report(jit: *mut Jit) {
    let pid = std::process::id();
    let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
    let mut sec = (now - PS_T0.load(Relaxed)) as f64 / 1e9;
    if sec <= 0.0 {
        sec = 1e-9;
    }
    let (mut blk_exec, mut ins_inl, mut ins_slow_static) = (0u64, 0u64, 0u64);
    let (mut nblocks, mut ncompiled, mut static_insns) = (0u64, 0u64, 0u64);
    let (mut nonempty, mut maxchain, mut probe_w) = (0u64, 0u64, 0u64);
    let mut blocks = Vec::new();
    // SAFETY: per the contract; blocks in the table stay allocated.
    unsafe {
        for i in 0..(*jit).buckets.len() {
            let mut pos = 0u64;
            let mut b = core::sync::atomic::AtomicPtr::from_ptr(&raw mut (*jit).buckets[i]).load(Acquire);
            while !b.is_null() {
                nblocks += 1;
                pos += 1;
                if (*b).code.is_some() {
                    ncompiled += 1;
                }
                static_insns += (*b).n_insns as u64;
                let e = (*b).exec_count;
                blk_exec += e;
                probe_w += pos * e;
                ins_inl += e * (*b).n_inlined as u64;
                ins_slow_static += e * (*b).n_slow as u64;
                blocks.push(b);
                b = (*b).hnext;
            }
            if pos != 0 {
                nonempty += 1;
                maxchain = maxchain.max(pos);
            }
        }
    }
    let slow = PS_SLOW_INSNS.load(Relaxed);
    let total = ins_inl + slow;
    let (st, hi, mi) = (PS_STEPS.load(Relaxed), PS_HITS.load(Relaxed), PS_MISSES.load(Relaxed));
    let ratio = |a: u64, b: u64| if b != 0 { a as f64 / b as f64 } else { 0.0 };
    diag!(
        "ocerz: PERFSTAT[{pid}] t={sec:.1}s blocks={nblocks} (compiled={ncompiled}) static_insns/blk={:.2}\n\
         ocerz: PERFSTAT[{pid}]   EXECUTED insns: total={total}  slow(exec_one)={slow} ({:.2}%)  inlined={ins_inl} \
         ({:.2}%)\n\
         ocerz: PERFSTAT[{pid}]   slow_static_est={ins_slow_static} (guard-slowcalls = {})\n\
         ocerz: PERFSTAT[{pid}]   block_execs={blk_exec} ({:.0}/s)  jit_step/cache_lookup={st} ({:.0}/s) hits={hi} \
         misses={mi}\n\
         ocerz: PERFSTAT[{pid}]   avg EXECUTED insns per block = {:.2}   insns/s = {:.0}\n\
         ocerz: PERFSTAT[{pid}]   HASH bits={JIT_HASH_BITS} buckets={JIT_HASH_SIZE} nonempty={nonempty} \
         load={:.3} maxchain={maxchain} mean_probes/lookup(exec-weighted)={:.3}\n",
        ratio(static_insns, nblocks),
        percent(slow, total),
        percent(ins_inl, total),
        slow.wrapping_sub(ins_slow_static) as i64,
        blk_exec as f64 / sec,
        st as f64 / sec,
        ratio(total, blk_exec),
        total as f64 / sec,
        nblocks as f64 / JIT_HASH_SIZE as f64,
        ratio(probe_w, blk_exec)
    );

    // SAFETY: the blocks collected above.
    let hot = top_k(
        blocks
            .iter()
            .map(|&b| unsafe { ((*b).exec_count as f64 * f64::from((*b).code_words), b) }),
        12,
    );
    for (k, &(_, b)) in hot.iter().enumerate() {
        // SAFETY: as above.
        unsafe {
            let bb = &*b;
            let per = if bb.n_insns != 0 {
                f64::from(bb.code_words) / f64::from(bb.n_insns)
            } else {
                0.0
            };
            diag!(
                "ocerz: PERFSTAT[{pid}]   HOTBLOCK #{:2} rip={} execs={} insns={} words={} w/insn={per:.1} pin={} \
                 slow={}\n",
                k + 1,
                Hx(blk_rip(b)),
                bb.exec_count,
                bb.n_insns,
                bb.code_words,
                bb.pin_class,
                bb.n_slow
            );
        }
    }

    let mut rows: Vec<(u32, u64)> = (0..crate::decode::OP_COUNT)
        .map(|i| (i, PS_OPS[i as usize].load(Relaxed)))
        .collect();
    rows.sort_by_key(|r| core::cmp::Reverse(r.1));
    let mut cum = 0;
    for (i, &(op, n)) in rows.iter().take(24).take_while(|r| r.1 != 0).enumerate() {
        cum += n;
        // SAFETY: op_name returns a static string; the shapes are NUL-terminated buffers written under the lock.
        unsafe {
            let name = core::ffi::CStr::from_ptr(crate::decode::op_name(op)).to_string_lossy();
            let shapes = &(&*PS_SHAPES.get())[op as usize];
            let text = |k: usize| core::ffi::CStr::from_ptr(shapes[k].as_ptr()).to_string_lossy();
            diag!(
                "ocerz: PERFSTAT[{pid}]   SLOWOP #{:2} {name:<12} {n:14}  {:5.2}% of slow  cum {:5.2}%  ({:.2}% of \
                 ALL)  e.g. {} | {} | {}\n",
                i + 1,
                percent(n, slow),
                percent(cum, slow),
                percent(n, total),
                text(0),
                text(1),
                text(2)
            );
        }
    }
    diag!(
        "ocerz: PERFSTAT[{pid}]   RAS misses={} (stale={}, null entry={}, empty={})  align-hotpatches={}  \
         ras_slots={}/{RAS_SLOT_CAP} call-sites-without-slot={}\n",
        PS_RAS_MISS.load(Relaxed),
        PS_RAS_STALE.load(Relaxed),
        PS_RAS_NULL.load(Relaxed),
        PS_RAS_SENTINEL.load(Relaxed),
        PS_ALIGN_PATCHES.load(Relaxed),
        G_RAS_SLOT_N.load(Relaxed),
        PS_RAS_NOSLOT.load(Relaxed)
    );
    // SAFETY: a debugging table; racing counts are tolerated as in C.
    let sites = unsafe { &*PS_RETSITE.get() };
    let mut missed: Vec<(u64, u64)> = sites.iter().filter(|s| s.n != 0).map(|s| (s.n, s.rip)).collect();
    missed.sort_by_key(|r| core::cmp::Reverse(r.0));
    for (k, &(n, rip)) in missed.iter().take(12).enumerate() {
        diag!(
            "ocerz: PERFSTAT[{pid}]   RETMISS #{} rip={} stale={n}\n",
            k + 1,
            Hx(rip)
        );
    }
    let (cok, cfar, veneer) = (
        PS_CHAIN_OK.load(Relaxed),
        PS_CHAIN_FAR.load(Relaxed),
        PS_CHAIN_VENEER.load(Relaxed),
    );
    let ctot = cok + cfar + veneer;
    if ctot != 0 {
        diag!(
            "ocerz: PERFSTAT[{pid}]   CHAIN activated={cok} veneered={veneer} out_of_range={cfar} ({:.2}% dropped)\n",
            percent(cfar, ctot)
        );
    }
    let (res, promote) = (PS_CONT_RES.load(Relaxed), PS_CONT_PROMOTE.load(Relaxed));
    if res != 0 || promote != 0 {
        let (place, waste) = (PS_CONT_PLACE.load(Relaxed), PS_CONT_WASTE.load(Relaxed));
        diag!(
            "ocerz: PERFSTAT[{pid}]   CONT promoted={promote} reserved={res} ({} words) placed={place} overflowed={} \
             skipped={} wasted_words={waste} ({:.1}/placed) detached={} replaced={}\n",
            PS_CONT_RES_WORDS.load(Relaxed),
            PS_CONT_OVER.load(Relaxed),
            PS_CONT_SKIP.load(Relaxed),
            ratio(waste, place),
            PS_CONT_DETACH.load(Relaxed),
            PS_CONT_REPLACE.load(Relaxed)
        );
    }
    // SAFETY: the names are static strings set at translation.
    let names = unsafe { &*PS_SHAPE_NAME.get() };
    for (i, shape) in PS_SHAPE.iter().enumerate() {
        let (easy, hard) = (shape[0].load(Relaxed), shape[1].load(Relaxed));
        let s = easy + hard;
        if s != 0 && !names[i].is_null() {
            // SAFETY: as above.
            let name = unsafe { core::ffi::CStr::from_ptr(names[i]).to_string_lossy() };
            diag!(
                "ocerz: PERFSTAT[{pid}]   SHAPE {name:<7} easy={easy} ({:.1}%) other={hard} ({:.1}%)\n",
                percent(easy, s),
                percent(hard, s)
            );
        }
    }
}

/// Port of C `steplog` (src/jit.c:31748).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn steplog(cpu: *const Cpu) {
    // SAFETY: per the contract.
    let cpu = unsafe { &*cpu };
    let mut line = format!("STEP {}", Hx(cpu.rip));
    for r in &cpu.gpr[..16] {
        line += &format!(" {r:x}");
    }
    diag!("{line}\n");
}

/// Port of C `chain_edge_now` (src/jit.c:31754): chains edge `e` of `blk`, or leaves it pending.
///
/// # Safety
///
/// `jit` and `blk` valid, `e` one of its edges; under the JIT lock with the arena writable.
pub(super) unsafe fn chain_edge_now(jit: *mut Jit, blk: *mut JitBlock, e: i32) {
    // SAFETY: per the contract.
    unsafe {
        let edge = &edges_of(blk)[e as usize];
        let key = blk_tkey(blk, edge.target_rip);
        let t = cache_lookup_k(jit, key);
        if !t.is_null() && (*t).code.is_some() {
            let dst = edge_destination(blk, edge, t);
            if !dst.is_null() {
                chain_activate(edge.patch_b, dst);
                if edge.kind == EDGE_BODY {
                    chain_cond_short(edge.cond_site, dst);
                }
                pred_add(t, blk, e);
                return;
            }
        }
        pending_add(
            key,
            edge.patch_b,
            edge.kind,
            edge.pin_class,
            edge.cond_site,
            (*blk).hoist_sig,
            blk,
            e,
        );
    }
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
pub(super) extern "C" fn flip_report_atexit() {
    let jit = G_FLIP_ATEXIT_JIT.load(Relaxed);
    // SAFETY: the JIT registered for the report lives until exit.
    let (translated, live) = if jit.is_null() {
        (0, 0)
    } else {
        // SAFETY: not null, as just tested; counters read as they stand.
        unsafe { ((*jit).blocks_translated, (*jit).n_live) }
    };
    diag!(
        "ocerz: FLIPSTAT[{}] trips={} hit_ms={:.1} retires={} retire_ms={:.1} translated={translated} live={live} \
         probes={}\n",
        std::process::id(),
        G_FLIP_N_HIT.load(Relaxed),
        G_FLIP_NS_HIT.load(Relaxed) as f64 / 1e6,
        G_FLIP_N_RETIRE.load(Relaxed),
        G_FLIP_NS_RETIRE.load(Relaxed) as f64 / 1e6,
        G_N_PROBES.load(Relaxed)
    );
}

/// Port of C `flip_retire_locked` (src/jit.c:31788): retires one block, cutting every way into its code and leaving
/// the cut edges pending for the translation that replaces it.
///
/// # Safety
///
/// `vm`, `jit` and `blk` valid; under the JIT lock.
pub(super) unsafe fn flip_retire_locked(vm: *mut Vm, jit: *mut Jit, blk: *mut JitBlock) {
    // SAFETY: per the contract.
    unsafe {
        let idx = live_index_of(jit, blk);
        if idx == (*jit).n_live {
            return;
        }
        let in_blk = move |p: *const u32| blk_has_pc(blk, p) != 0;
        let mut sb = SiteBatch::default();
        let sbp = &raw mut sb;
        crate::a64emit::jit_write_protect(false);
        sig_stop_sites(sbp, blk);
        let b = &*blk;
        for e in edges_of(blk) {
            let cs = e.cond_site;
            if !cs.is_null() && e.cond_orig != 0 && *cs != e.cond_orig && edge_is_stop(b, e) {
                site_batch_store(sbp, cs, e.cond_orig);
            }
        }
        for q in 0..(*blk).n_preds as usize {
            let pred = &*(*blk).preds.add(q);
            let (sblk, i) = (pred.pb, usize::from(pred.e));
            if sblk == blk || i >= usize::from((*sblk).n_edges) {
                continue;
            }
            let e = &edges_of(sblk)[i];
            let at = e.patch_b;
            let mut cut = false;
            if !at.is_null() && e.fallback_insn != 0 && *at != e.fallback_insn && in_blk(chain_target(jit, at, *at)) {
                site_batch_store(sbp, at, e.fallback_insn);
                cut = true;
            }
            let cs = e.cond_site;
            if !cs.is_null() && e.cond_orig != 0 && *cs != e.cond_orig && in_blk(chain_target(jit, cs, *cs)) {
                site_batch_store(sbp, cs, e.cond_orig);
                cut = true;
            }
            if cut {
                pending_add(
                    blk_tkey(sblk, e.target_rip),
                    at,
                    e.kind,
                    e.pin_class,
                    if e.probing != 0 { core::ptr::null_mut() } else { cs },
                    (*sblk).hoist_sig,
                    sblk,
                    i as i32,
                );
            }
        }
        (*blk).n_preds = 0;
        for i in 0..G_N_RAS_CELLS.load(Relaxed) {
            if in_blk((*ras_cell(i)).cast()) {
                cell_store(ras_cell(i), core::ptr::null_mut());
            }
        }
        crate::a64emit::jit_write_protect(true);
        site_batch_flush(sbp);
        let h = hash_key((*blk).key) as usize;
        let mut pp = &raw mut (*jit).buckets[h];
        while !(*pp).is_null() && *pp != blk {
            pp = &raw mut (**pp).hnext;
        }
        if *pp == blk {
            core::sync::atomic::AtomicPtr::from_ptr(pp).store((*blk).hnext, Release);
        }
        let last = live_block(jit, (*jit).n_live - 1);
        *(*jit).live.add(idx) = last;
        (*last).live_idx = idx;
        (*jit).n_live -= 1;
        gran_block(blk, -1);
        tc_noload_add((*blk).key);
        (*blk).retired_next = (*jit).retired;
        (*jit).retired = blk;
        let slots = G_RAS_SLOTS.load(Relaxed);
        for i in 0..G_RAS_SLOT_N.load(Relaxed) as usize {
            if in_blk((*slots.add(i)).cast()) {
                cell_store(slots.add(i), core::ptr::null_mut());
            }
        }
        psc_retire_cols(vm, psc_cols((*blk).key));
        cont_detach(jit, blk);
    }
}

// TODO(port): C macro IN_BLK = ( p ) blk_has_pc ( blk , ( const uint32_t * ) ( p ) ) (src/jit.c:31790)

/// Port of C `cont_reuse_safe` (src/jit.c:31873).
///
/// A copy retired for something translation learned (a flipped branch, a low-hoist bail, another x87 top) is
/// translated into its reservation again, since the copy that replaces it is what every return through H wants: str's
/// continuation flips one branch a few windows in, and without this its returns paid the branch at H for the rest of
/// the run.  That reuses the old copy's words, so it is done only when nothing can still be running them: one JIT
/// thread, at its top-level dispatcher (a thread created later cannot be inside them, since H no longer leads there
/// and every chain into them was cut).  The old copy is retired, but it still names those words, so it is emptied of
/// them first: its edges (other blocks' pred lists still name it) and stop sites, and the return-address cells and
/// pending chains that point into the reservation.  OCERZ_NO_CONT_REPLACE=1 leaves H closed instead.
pub(super) fn cont_reuse_safe() -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_CONT_REPLACE").is_some());
    // SAFETY: the calling thread's own record.
    unsafe {
        let this = jit_thr();
        if off || AtomicI32::from_ptr(&raw mut (*this).frames).load(SeqCst) != 0 {
            return 0;
        }
        let alive = |t: *mut JitThr| AtomicI32::from_ptr(&raw mut (*t).dead).load(SeqCst) == 0;
        i32::from(!jit_threads().any(|t| t != this && alive(t)))
    }
}

/// Port of C `cont_replace` (src/jit.c:31886).
///
/// # Safety
///
/// `jit` and `l` valid; under the JIT lock.
pub(super) unsafe fn cont_replace(jit: *mut Jit, l: *mut JitLayout) {
    if cont_reuse_safe() == 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let o = (*l).child;
        let lo = (*l).h.add(1).cast_const();
        let hi = (*l).h.add((*l).r as usize).cast_const();
        let in_res = |p: *const u32| p >= lo && p < hi;
        (*o).n_edges = 0;
        (*o).stop_patch = core::ptr::null_mut();
        (*o).n_stop_extra = 0;
        let mut i = 0;
        while i < G_N_RAS_CELLS.load(Relaxed) {
            if in_res(ras_cell(i).cast()) {
                let n = G_N_RAS_CELLS.load(Relaxed) - 1;
                G_N_RAS_CELLS.store(n, Relaxed);
                *G_RAS_CELLS.load(Relaxed).add(i) = ras_cell(n);
            } else {
                i += 1;
            }
        }
        for head in (*G_PENDING.get()).iter_mut() {
            let mut pp: *mut *mut PendingChain = head;
            while !(*pp).is_null() {
                let e = *pp;
                if in_res((*e).patch_b) || in_res((*e).cond_site) || in_res((*e).ras_slot.cast()) {
                    *pp = (*e).next;
                    pend_del(e);
                } else {
                    pp = &raw mut (*e).next;
                }
            }
        }
        cont_place(jit, l);
        if crate::jit::PERFSTAT.load(Relaxed) > 0 && (*l).placed != 0 {
            PS_CONT_REPLACE.fetch_add(1, Relaxed);
        }
    }
}

// TODO(port): C macro IN_RES = ( p ) ( ( const uint32_t * ) ( p ) >= lo && ( const uint32_t * ) ( p ) < hi ) (src/jit.c:31892)

/// Port of C `flip_retire_block` (src/jit.c:31915): retires a block so that it is translated again.
///
/// # Safety
///
/// `vm`, `jit` and `blk` valid; the JIT lock not held.
pub(super) unsafe fn flip_retire_block(vm: *mut Vm, jit: *mut Jit, blk: *mut JitBlock) {
    let now = || crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
    let t0 = now();
    G_FLIP_N_RETIRE.fetch_add(1, Relaxed);
    jl_acquire(line!() as i32);
    // SAFETY: per the contract.
    unsafe {
        let live = (*blk).code.is_some();
        let l = if blk_is_cont(blk) != 0 && (*(*blk).lay).child == blk && (*(*blk).lay).placed != 0 {
            (*blk).lay
        } else {
            core::ptr::null_mut()
        };
        if live {
            flip_retire_locked(vm, jit, blk);
        }
        if !l.is_null() && (*l).placed == 0 {
            cont_replace(jit, l);
        }
        jl_release();
        if live {
            crate::vm::vm_purge_jit_ras(vm);
        }
        G_FLIP_NS_RETIRE.fetch_add(now() - t0, Relaxed);
        if live && crate::jit::JIT_TIME_XLAT.load(Relaxed) != 0 {
            JIT_RETIRE_NS.fetch_add(now() - t0, Relaxed);
        }
    }
}

/// Port of C `cont_promote` (src/jit.c:31936): a caller's call returned through its bl+4 CONT_PROMOTE times: its key is
/// marked hot and it is retired, so the next translation of it reserves room after the bl and has the continuation
/// placed there at once.
///
/// # Safety
///
/// As [`flip_retire_block`].
pub(super) unsafe fn cont_promote(vm: *mut Vm, jit: *mut Jit, blk: *mut JitBlock) {
    // SAFETY: per the contract.
    unsafe {
        if cont_hot_has((*blk).key) != 0 {
            return;
        }
        cont_hot_add((*blk).key);
        if crate::jit::PERFSTAT.load(Relaxed) > 0 {
            PS_CONT_PROMOTE.fetch_add(1, Relaxed);
        }
        flip_retire_block(vm, jit, blk);
    }
}

/// Port of C `flip_decide_locked` (src/jit.c:31946): settles which way a probed branch goes.
///
/// # Safety
///
/// `blk` live, `e` a probing edge of it; under the JIT lock.
pub(super) unsafe fn flip_decide_locked(blk: *mut JitBlock, e: i32, tk: i32, ft: i32, logit: i32) -> i32 {
    // SAFETY: per the contract; the flip table is only touched under the JIT lock.
    unsafe {
        let edge = (*blk).edges.cast::<JitBlockEdges>().add(e as usize);
        let jcc_rip = (*edge).jcc_rip;
        let mut flip = probe_verdict(tk, ft);
        let i = flip_find(jcc_rip, 1);
        if i < 0 {
            flip = false;
        } else {
            let entry = &mut (&mut *G_FLIP.get())[i as usize];
            if i64::from(entry.state) != FLIP_NONE {
                flip = i64::from(entry.state) == FLIP_DECIDED_INV;
            } else {
                entry.state = if flip { FLIP_DECIDED_INV } else { FLIP_DECIDED_ORIG } as u8;
            }
        }
        if logit != 0 {
            diag!(
                "ocerz: FLIP[{}] blk={} jcc={} taken={tk} fall={ft} -> {}\n",
                std::process::id(),
                Hx(blk_rip(blk)),
                Hx(jcc_rip),
                if flip { "invert" } else { "keep" }
            );
        }
        (*edge).probing = 0;
        if !flip {
            // A loop's first phase can differ from the rest (an array initialised one way, then settled), and every
            // window can fall in it.  So a kept branch goes on counting its taken side, tripping at 2^WATCH_BIT, when
            // flip_side_hit probes it again from scratch, FLIP_REARMS times at most.
            let pf = (*blk).prof.add(usize::from((*edge).side) - 1);
            let norearm = cached!(bool, getenv(c"OCERZ_NO_FLIP_REARM").is_some());
            let watch = !norearm && u64::from((*pf).rearms) < FLIP_REARMS;
            (*pf).ft_word = *(*pf).ft_site;
            (*pf).tk_word = *(*pf).tk_trip;
            let tk_word = if watch {
                ((*pf).tk_word & !((1u32 << 31) | (0x1f << 19))) | ((WATCH_BIT as u32) << 19)
            } else {
                A64_NOP
            };
            if watch {
                (*pf).taken = 0;
                (*edge).probing = 2;
            }
            probe_rewrite((*pf).ft_site, A64_NOP, (*pf).tk_trip, tk_word);
        }
        i32::from(flip)
    }
}

/// Port of C `flip_side_hit` (src/jit.c:31982): what a block's side exit asked the dispatcher to do.
///
/// # Safety
///
/// `vm`, `jit` and the thread's own `cpu` valid; the JIT lock not held.
pub(super) unsafe fn flip_side_hit(vm: *mut Vm, jit: *mut Jit, cpu: *mut Cpu) {
    let pid = std::process::id();
    // SAFETY: per the contract.
    unsafe {
        let blk = (*cpu).side_blk.cast::<JitBlock>();
        let k = (*cpu).side_idx;
        (*cpu).side_blk = core::ptr::null_mut();
        if blk.is_null() {
            return;
        }
        if k == -2 || k == -4 {
            if env_set!(c"OCERZ_LOW_HOIST_LOG") {
                diag!(
                    "ocerz: LOWHOIST {} {}\n",
                    if k == -4 { "widen" } else { "bail" },
                    Hx(blk_rip(blk))
                );
            }
            if k == -4 {
                mark_add(G_LLHWIDE_MARKS.get(), (*blk).key);
            } else {
                lowhoist_mark((*blk).key);
            }
            flip_retire_block(vm, jit, blk);
            return;
        }
        if k == CONT_TAG {
            cont_promote(vm, jit, blk);
            return;
        }
        if k == -3 {
            if getenv(c"OCERZ_FLIPLOG").is_some() {
                diag!(
                    "ocerz: FLIP[{pid}] blk={} entered with another x87 TOP -> translate without it\n",
                    Hx(blk_rip(blk))
                );
            }
            mark_add(G_X87SPEC_MARKS.get(), (*blk).key);
            flip_retire_block(vm, jit, blk);
            return;
        }
        if (*blk).prof.is_null() || !(0..SIDE_MAX).contains(&k) {
            return;
        }
        let Some(e) = edges_of(blk).iter().position(|e| i32::from(e.side) == k + 1) else {
            return;
        };
        let edge = (*blk).edges.cast::<JitBlockEdges>().add(e);
        if (*edge).probing == 0 {
            return;
        }
        let fliplog = cached!(bool, {
            let on = getenv(c"OCERZ_FLIPLOG").is_some();
            if on {
                G_FLIP_ATEXIT_JIT.store(jit, Relaxed);
                libc::atexit(flip_report_atexit);
            }
            on
        });
        if (*edge).probing == 2 {
            let wp = (*blk).prof.add(k as usize);
            jl_acquire(line!() as i32);
            if !block_is_live(jit, blk) || (*edge).probing != 2 {
                jl_release();
                return;
            }
            let fi = flip_find((*edge).jcc_rip, 0);
            if fi >= 0 {
                (&mut *G_FLIP.get())[fi as usize].state = FLIP_NONE as u8;
            }
            (*wp).taken = 0;
            (*wp).ft = 0;
            (*wp).windows = 0;
            (*wp).rearms += 1;
            probe_rewrite((*wp).ft_site, (*wp).ft_word, (*wp).tk_trip, (*wp).tk_word);
            (*edge).probing = 1;
            jl_release();
            if fliplog {
                diag!(
                    "ocerz: FLIP[{pid}] blk={} jcc={} kept side hot again -> probe ({})\n",
                    Hx(blk_rip(blk)),
                    Hx((*edge).jcc_rip),
                    (*wp).rearms
                );
            }
            return;
        }
        let now = || crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let t0 = now();
        G_FLIP_N_HIT.fetch_add(1, Relaxed);
        let pf = (*blk).prof.add(k as usize);
        let (tk, ft) = ((*pf).taken as i32, (*pf).ft as i32);
        let verdict = u8::from(probe_verdict(tk, ft));
        jl_acquire(line!() as i32);
        if !block_is_live(jit, blk) {
            jl_release();
            return;
        }
        if (*pf).windows == 0 || ((*pf).prev != verdict && (*pf).windows < 3) {
            (*pf).prev = verdict;
            (*pf).windows += 1;
            (*pf).taken = 0;
            (*pf).ft = 0;
            jl_release();
            return;
        }
        let flip = flip_decide_locked(blk, e as i32, tk, ft, i32::from(fliplog)) != 0;
        // A kept branch leaves its probe behind: a nop where its fall-through counted, on every pass.  Once no edge of
        // the block still probes, or watches through its stub (a body edge with a short chain jumps past the stub, so
        // its watch never trips), the block is retired and translated again, without probes for decided branches.  The
        // branchy loop of bench br: 2.436G instructions to 2.137G, 6% fewer cycles.  OCERZ_NO_FLIP_KEEP_RETIRE=1
        // leaves the nops.
        let mut keep_retire = false;
        if !flip {
            chain_edge_now(jit, blk, e as i32);
            keep_retire = !cached!(bool, getenv(c"OCERZ_NO_FLIP_KEEP_RETIRE").is_some())
                && !edges_of(blk)
                    .iter()
                    .any(|x| x.probing == 1 || (x.probing == 2 && !(!x.cond_site.is_null() && x.kind == EDGE_BODY)));
        }
        jl_release();
        G_FLIP_NS_HIT.fetch_add(now() - t0, Relaxed);
        let noretire = cached!(bool, getenv(c"OCERZ_FLIP_NORETIRE").is_some());
        if (flip || keep_retire) && !noretire {
            flip_retire_block(vm, jit, blk);
        }
    }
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

/// Port of C `trip_report` (src/jit.c:32090): OCERZ_TRIPSTAT's thread.
///
/// # Safety
///
/// Runs for the life of the process.
pub(super) unsafe fn trip_report(arg: *mut c_void) -> *mut c_void {
    let _ = arg;
    let mut last = 0;
    loop {
        // SAFETY: usleep(3) has no preconditions.
        unsafe { libc::usleep(10_000_000) };
        let now = G_TRIP_COUNT.load(Relaxed);
        let pid = std::process::id();
        diag!("ocerz: TRIPSTAT[{pid}] trips/s={:.0}\n", (now - last) as f64 / 10.0);
        last = now;
        // SAFETY: a debugging table; racing counts are tolerated as in C.
        let table = unsafe { &mut *G_TRIP_TAB.get() };
        let mut rows: Vec<(u64, u64)> = table.iter().filter(|t| t.n != 0).map(|t| (t.n, t.rip)).collect();
        let sampled: u64 = rows.iter().map(|r| r.0).sum();
        rows.sort_by_key(|r| core::cmp::Reverse(r.0));
        for &(n, rip) in rows.iter().take(20) {
            let jit = G_TRIP_JIT.load(Relaxed);
            // SAFETY: the registered JIT lives as long as the process; its blocks stay allocated.
            let tb = unsafe {
                if jit.is_null() {
                    None
                } else {
                    cache_lookup(jit, rip, 0).as_ref()
                }
            };
            diag!(
                "ocerz: TRIPSTAT[{pid}]   {} {:.1}% blk={} code={} body={} pin_class={} n_pinned={} insns={} preds={} \
                 execs={}\n",
                Hx(rip),
                100.0 * n as f64 / sampled.max(1) as f64,
                i32::from(tb.is_some()),
                i32::from(tb.is_some_and(|b| b.code.is_some())),
                i32::from(tb.is_some_and(|b| !b.body_code.is_null())),
                tb.map_or(-1, |b| i32::from(b.pin_class)),
                tb.map_or(-1, |b| i32::from(b.n_pinned)),
                tb.map_or(-1, |b| b.n_insns),
                tb.map_or(0, |b| b.n_preds),
                tb.map_or(0, |b| b.exec_count)
            );
        }
        table.fill(GTripTabT { rip: 0, n: 0 });
    }
}

/// Port of C `trip_note` (src/jit.c:32130): OCERZ_TRIPSTAT samples where the dispatcher is entered from.
pub(super) fn trip_note(rip: u64) {
    let on = cached!(bool, {
        getenv(c"OCERZ_TRIPSTAT").is_some() && {
            // SAFETY: the thread takes no argument and is detached once made.
            unsafe {
                let mut t = core::mem::zeroed();
                let made = libc::pthread_create(&raw mut t, core::ptr::null(), trip_thread, core::ptr::null_mut()) == 0;
                if made {
                    libc::pthread_detach(t);
                }
                made
            }
        }
    });
    if !on {
        return;
    }
    let c = G_TRIP_COUNT.fetch_add(1, Relaxed) + 1;
    if c & 63 != 0 {
        return;
    }
    let slots = TRIP_SLOTS as usize;
    let mut h = (rip.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as usize & (slots - 1);
    // SAFETY: a debugging table; racing counts are tolerated as in C.
    let table = unsafe { &mut *G_TRIP_TAB.get() };
    for _ in 0..8 {
        if table[h].rip == rip || table[h].n == 0 {
            table[h].rip = rip;
            table[h].n += 1;
            return;
        }
        h = (h + 1) & (slots - 1);
    }
}

/// Port of C `code_index_reset_locked` (src/jit.c:32158).
///
/// # Safety
///
/// `jit` valid; under the JIT lock.
pub(super) unsafe fn code_index_reset_locked(jit: *mut Jit) {
    // SAFETY: per the contract; readers take the index with an acquire load.
    unsafe {
        let ci = atomic_ptr(&raw mut (*jit).ci);
        ci.store(code_index_new((*jit).ci), Release);
        if !(*jit).hci.is_null() {
            atomic_ptr(&raw mut (*jit).hci).store(code_index_new((*jit).hci), Release);
        }
        (*jit).hot_lo = core::ptr::null_mut();
        (*jit).hot_cur = core::ptr::null_mut();
        (*jit).hot_end = core::ptr::null_mut();
        (*jit).hot_isl = core::ptr::null_mut();
    }
}

/// Port of C `jit_arena_reset_locked` (src/jit.c:32181): every block retired and the arena filled from its start again.
///
/// # Safety
///
/// `jit` valid; under the JIT lock with no thread inside translated code.
pub(super) unsafe fn jit_arena_reset_locked(jit: *mut Jit) {
    G_AL_ARMS_N.store(0, Release);
    JIT_RETIRE_COUNT.fetch_add(1, Release);
    // SAFETY: per the contract.
    unsafe {
        for k in 0..(*jit).n_live {
            let b = live_block(jit, k);
            let h = hash_key((*b).key) as usize;
            core::sync::atomic::AtomicPtr::from_ptr(&raw mut (*jit).buckets[h]).store(core::ptr::null_mut(), Release);
            (*b).retired_next = (*jit).retired;
            (*jit).retired = b;
        }
        (*jit).n_live = 0;
        (*jit).code_lo = 0;
        (*jit).code_hi = 0;
        core::ptr::write_bytes(&raw mut (*jit).invmap, 0, 1);
        (*jit).invmap_full = 0;
        gran_clear_all();
        pending_clear();
        G_CHAIN_NDEFER.store(0, Relaxed);
        G_FLUSH_WANT.store(0, Relaxed);
        G_N_RAS_CELLS.store(0, Relaxed);
        G_RAS_SLOT_N.store(0, Relaxed);
        G_N_PSC_TABLES.store(0, Relaxed);
        G_PSC_USED.store(0, Relaxed);
        (*jit).stop_blocks = core::ptr::null_mut();
        (*jit).dispatch_stub = core::ptr::null_mut();
        (*jit).dispatch_stub32 = core::ptr::null_mut();
        (*jit).dispatch_stub_p = core::ptr::null_mut();
        (*jit).dispatch_stub32_p = core::ptr::null_mut();
        (*jit).veneer_n = 0;
        (*jit).veneer_next_mark = core::ptr::null_mut();
        (*jit).veneer_pool = [core::ptr::null_mut(); 16];
        (*jit).veneer_used = [0; 16];
        code_index_reset_locked(jit);
        epi_share_reset(jit);
        (*jit).ind_slow = [core::ptr::null_mut(); 2];
        for k in 0..2 {
            if !(*jit).ind_wide[k].is_null() {
                libc::memset((*jit).ind_wide[k].cast(), 0, 16usize << IND_WIDE_BITS);
            }
        }
        (*jit).code_cur = (*jit).code_start;
        (*jit).code_full = 0;
    }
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

/// Port of C `stop_sites_sync` (src/jit.c:32225): the rewritten words made visible to instruction fetch.
///
/// # Safety
///
/// `u` holds `n` records of words in the arena.
pub(super) unsafe fn stop_sites_sync(u: *const StopUndo, n: usize) {
    // SAFETY: per the contract; cache maintenance on mapped addresses has no other effect.
    unsafe {
        for i in 0..n {
            core::arch::asm!("dc cvau, {0}", in(reg) (*u.add(i)).site, options(nostack));
        }
        core::arch::asm!("dsb ish", options(nostack));
        for i in 0..n {
            core::arch::asm!("ic ivau, {0}", in(reg) (*u.add(i)).site, options(nostack));
        }
        core::arch::asm!("dsb ish", "isb", options(nostack));
    }
}

/// Port of C `stop_sites_force_undoable` (src/jit.c:32235): every stop site forced, recording what was there.  Returns
/// a malloc'd array of `n_out` records.
///
/// # Safety
///
/// `jit` valid; under the JIT lock; `n_out` writable.
pub(super) unsafe fn stop_sites_force_undoable(jit: *mut Jit, n_out: *mut usize) -> *mut StopUndo {
    let (mut n, mut cap) = (0usize, 0usize);
    let mut u: *mut StopUndo = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        let mut set = |at: *mut u32, insn: u32| {
            if at.is_null() || insn == 0 || *at == insn {
                return;
            }
            if n == cap {
                cap = if cap != 0 { cap * 2 } else { 256 };
                u = libc::realloc(u.cast(), cap * size_of::<StopUndo>()).cast();
                if u.is_null() {
                    libc::abort();
                }
            }
            u.add(n).write(StopUndo {
                site: at,
                was: *at,
                now: insn,
            });
            n += 1;
            word_store(at, insn);
        };
        crate::a64emit::jit_write_protect(false);
        let mut p = (*jit).stop_blocks;
        while !p.is_null() {
            let b = &*p;
            set(b.stop_patch, b.stop_insn);
            for x in &b.stop_extra[..usize::from(b.n_stop_extra)] {
                set(x.site, x.insn);
            }
            for e in edges_of(p) {
                if edge_is_stop(b, e) {
                    set(e.cond_site, e.cond_orig);
                }
            }
            p = b.stop_next;
        }
        crate::a64emit::jit_write_protect(true);
        stop_sites_sync(u, n);
        *n_out = n;
    }
    u
}

// TODO(port): C macro STOP_SET = ( at , insn ) do { uint32_t * s_ = ( at ) , w_ = ( insn ) ; if ( s_ && w_ && * s_ != w_ ) { if ( n == cap ) { cap = cap ? cap * 2 : 256 ; StopUndo * nu = ( StopUndo * ) realloc ( u , cap * sizeof * u ) ; if ( ! nu ) abort ( ) ; u = nu ; } u [ n ++ ] = ( StopUndo ) { s_ , * s_ , w_ } ; __atomic_store_n ( s_ , w_ , __ATOMIC_RELEASE ) ; } } while ( 0 ) (src/jit.c:32239)

/// Port of C `stop_sites_undo` (src/jit.c:32267).
///
/// # Safety
///
/// As [`stop_sites_sync`]; under the JIT lock.
pub(super) unsafe fn stop_sites_undo(jit: *mut Jit, u: *mut StopUndo, n: usize) {
    let _ = jit;
    if n == 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        crate::a64emit::jit_write_protect(false);
        for i in (0..n).rev() {
            let r = *u.add(i);
            if *r.site == r.now {
                word_store(r.site, r.was);
            }
        }
        crate::a64emit::jit_write_protect(true);
        stop_sites_sync(u, n);
    }
}

/// Port of C `jit_space_low` (src/jit.c:32280).
///
/// # Safety
///
/// `jit` valid.
pub(super) unsafe fn jit_space_low(jit: *const Jit) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let total = (*jit).code_end as usize - (*jit).code_start as usize;
        let margin = (total / 8).min(8 << 20);
        i32::from((*jit).code_end as usize - ((*jit).code_cur as usize) < margin)
    }
}

/// C `static unsigned long long g_flush_n` (src/jit.c:32287).
pub(super) static G_FLUSH_N: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long long g_flush_fail` (src/jit.c:32287).
pub(super) static G_FLUSH_FAIL: AtomicU64 = AtomicU64::new(0);

/// Port of C `jit_flush` (src/jit.c:32289): empties the arena once every thread has left translated code.
///
/// # Safety
///
/// `vm` and `jit` valid; the JIT lock not held, the caller in no translated frame but parked ones.
pub(super) unsafe fn jit_flush(vm: *mut Vm, jit: *mut Jit) -> i32 {
    if cached!(bool, getenv(c"OCERZ_NO_JIT_FLUSH").is_some()) {
        return 0;
    }
    let now = || crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
    let t0 = now();
    if t0 < G_FLUSH_RETRY_NS.load(Relaxed) || G_FLUSH_REQ.compare_exchange(0, 1, SeqCst, SeqCst).is_err() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let this = jit_thr();
        if thr_busy(this) {
            G_FLUSH_REQ.store(0, SeqCst);
            return 0;
        }
        G_FLUSH_GEN.fetch_add(1, SeqCst);
        jl_acquire(line!() as i32);
        let full = (*jit).code_full != 0 || jit_space_low(jit) != 0 || G_FLUSH_WANT.load(Relaxed) != 0;
        if full && (*jit).blocks_translated == G_FLUSH_MARK.load(Relaxed) {
            jl_release();
            flush_done();
            return 0;
        }
        let mut n_undo = 0;
        let undo = if full {
            stop_sites_force_undoable(jit, &raw mut n_undo)
        } else {
            core::ptr::null_mut()
        };
        jl_release();
        if !full {
            flush_done();
            return 1;
        }
        let mut ok = true;
        let deadline = t0 + 500_000_000;
        let log = cached!(bool, getenv(c"OCERZ_FLUSHLOG").is_some());
        let mut next_report = t0 + 50_000_000;
        while ok {
            if !jit_threads().any(|t| t != this && thr_busy(t)) {
                break;
            }
            if log && now() > next_report {
                next_report += 50_000_000;
                flush_report_waiting(this);
            }
            if now() > deadline {
                ok = false;
                G_FLUSH_FAIL.fetch_add(1, Relaxed);
                G_FLUSH_RETRY_NS.store(t0 + 2_000_000_000, Relaxed);
                break;
            }
            let ts = libc::timespec {
                tv_sec: 0,
                tv_nsec: 20000,
            };
            libc::nanosleep(&raw const ts, core::ptr::null_mut());
        }
        jl_acquire(line!() as i32);
        if !ok {
            stop_sites_undo(jit, undo, n_undo);
        }
        libc::free(undo.cast());
        jl_release();
        if ok {
            jl_acquire(line!() as i32);
            jit_arena_reset_locked(jit);
            G_FLUSH_MARK.store((*jit).blocks_translated, Relaxed);
            jl_release();
            crate::vm::vm_purge_jit_refs(vm);
            G_FLUSH_N.fetch_add(1, Relaxed);
        }
        let (n, fail) = (G_FLUSH_N.load(Relaxed), G_FLUSH_FAIL.load(Relaxed));
        if log || (!ok && fail == 1) || (ok && n == 1) {
            diag!(
                "ocerz: JIT arena {} (flush #{n}, {fail} failed, {} us)\n",
                if ok {
                    "flushed"
                } else {
                    "flush gave up waiting for threads to leave translated code"
                },
                (now() - t0) / 1000
            );
        }
        flush_done();
        i32::from(ok)
    }
}

/// C `FN_SPAN` (src/jit.c:32387).
pub(super) const FN_SPAN: u64 = 4096u64;

/// C `FN_BLOCKS` (src/jit.c:32388).
pub(super) const FN_BLOCKS: u64 = 24u64;

/// Port of C `fn_exits` (src/jit.c:32391): the places a translated block goes on to inside its own function: the
/// targets of its exits, except the function a final call enters, and the instruction that call returns to.
///
/// # Safety
///
/// `b` null or valid; `seen` holds 96 entries with `ns` used, `todo` FN_BLOCKS with `nt` used.
pub(super) unsafe fn fn_exits(
    b: *const JitBlock,
    lo: u64,
    hi: u64,
    seen: *mut u64,
    ns: *mut i32,
    todo: *mut u64,
    nt: *mut i32,
) {
    // SAFETY: per the contract.
    unsafe {
        if b.is_null() || (*b).n_insns <= 0 {
            return;
        }
        let last = (*b).n_insns - 1;
        let calls = blk_insn_op(b, last) == crate::decode::OP_CALL;
        let after = blk_insn_rip(b, last) + u64::from(blk_insn_len(b, last));
        let mut want = [0u64; 10];
        let mut nw = 0;
        for e in edges_of(b) {
            if nw >= 8 {
                break;
            }
            if !calls || e.side != 0 || e.target_rip == after {
                want[nw] = e.target_rip;
                nw += 1;
            }
        }
        if calls {
            want[nw] = after;
            nw += 1;
        }
        for &a in &want[..nw] {
            let dup = a < lo || a >= hi || (0..*ns as usize).any(|s| *seen.add(s) == a);
            if dup || *ns >= 96 || *nt >= FN_BLOCKS as i32 {
                continue;
            }
            *seen.add(*ns as usize) = a;
            *ns += 1;
            *todo.add(*nt as usize) = a;
            *nt += 1;
        }
    }
}

/// Port of C `fn_fill` (src/jit.c:32417).
///
/// A split block's neighbours in the window are whatever was translated next, which is the callee and its callees, not
/// the rest of its own function.  When a block is translated because it is about to run ([`jit_step`]), the rest of its
/// function is translated with it: the blocks its exits lead to within FN_SPAN bytes above it and the one its final
/// call returns to, lowest address first, then theirs, FN_BLOCKS at most, never the function a call enters.  Only
/// blocks that will be entered are made: the not-taken side of a branch is already part of the block that holds the
/// branch.  They are translated with no thread's registers to go by, as a placed continuation is.  OCERZ_SPLIT=2 turns
/// it on with the split.
///
/// # Safety
///
/// `jit` valid, `first` null or a block of it; under the JIT lock.
pub(super) unsafe fn fn_fill(jit: *mut Jit, first: *const JitBlock) {
    const N: usize = FN_BLOCKS as usize;
    // SAFETY: per the contract.
    unsafe {
        if fn_fill_on() == 0
            || first.is_null()
            || (*first).hot.is_null()
            || (*first).n_insns <= 0
            || (*jit).stop_requested != 0
            || !G_PLACE.load(Relaxed).is_null()
        {
            return;
        }
        let base = blk_rip(first);
        let (lo, hi) = (base, base + FN_SPAN);
        let mut seen = [0u64; 96];
        let mut todo = [0u64; N];
        let mut next = [0u64; N];
        let (mut ns, mut nt, mut made) = (1i32, 0i32, 0usize);
        seen[0] = base;
        fn_exits(
            first,
            lo,
            hi,
            seen.as_mut_ptr(),
            &raw mut ns,
            todo.as_mut_ptr(),
            &raw mut nt,
        );
        let pm = G_PLAIN_MEM.load(Relaxed);
        while nt != 0 && made < N && (*jit).stop_requested == 0 && jit_space_low(jit) == 0 {
            todo[..nt as usize].sort_unstable();
            let mut nn = 0i32;
            for &at in &todo[..nt as usize] {
                if made >= N {
                    break;
                }
                let mut b = cache_lookup(jit, at, 0);
                if b.is_null() && crate::mem::addr_readable(at) != 0 && crate::mem::addr_readable(at + 14) != 0 {
                    let plain = jit_plain_now(jit) != 0 || crate::dyldapi::dyldapi_memfn(at) != 0;
                    G_PLAIN_MEM.store(i32::from(plain), Relaxed);
                    G_XLAT_CPU.store(core::ptr::null_mut(), Relaxed);
                    G_XLAT_FTOP.store(-1, Relaxed);
                    b = translate(jit, at, 0);
                    made += 1;
                }
                fn_exits(
                    b,
                    lo,
                    hi,
                    seen.as_mut_ptr(),
                    &raw mut ns,
                    next.as_mut_ptr(),
                    &raw mut nn,
                );
            }
            todo[..nn as usize].copy_from_slice(&next[..nn as usize]);
            nt = nn;
        }
        G_PLAIN_MEM.store(pm, Relaxed);
    }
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

/// Port of C `ocerz_jit_tier_on` (src/jit.c:32512): on unless OCERZ_TIER=0.  OCERZ_SPLIT alone asks for the first
/// tier's own split, which the second replaces, so it also turns this off unless OCERZ_TIER says otherwise.
pub fn jit_tier_on() -> i32 {
    cached!(i32, {
        match getenv(c"OCERZ_TIER") {
            Some(e) => i32::from(crate::util::atoi(e) >= 1),
            None => i32::from(getenv(c"OCERZ_SPLIT").is_none()),
        }
    })
}

/// Port of C `tier_stress` (src/jit.c:32520): OCERZ_TIER=2, for tests: every block is also laid out again the second
/// time the dispatcher enters it, whatever a sample says, so a program of a second runs second-tier code nearly
/// throughout.
pub(super) fn tier_stress() -> i32 {
    cached!(
        i32,
        i32::from(getenv(c"OCERZ_TIER").is_some_and(|e| crate::util::atoi(e) >= 2))
    )
}

/// Port of C `tier_live` (src/jit.c:32527).
///
/// # Safety
///
/// `jit` valid, `b` null or a block of it; under the JIT lock.
pub(super) unsafe fn tier_live(jit: *const Jit, b: *const JitBlock) -> i32 {
    // SAFETY: per the contract.
    unsafe { i32::from(!b.is_null() && (*b).code.is_some() && block_is_live(jit, b)) }
}

/// Port of C `tier_take` (src/jit.c:32533): `c` joins the group as a block of the function that began at `grp[from]`, if
/// it is one a second translation is for.
///
/// # Safety
///
/// As [`tier_live`]; `grp` holds TIER_GROUP entries with `n` used.
pub(super) unsafe fn tier_take(
    jit: *const Jit,
    grp: *mut *mut JitBlock,
    n: *mut i32,
    from: i32,
    c: *mut JitBlock,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let first = *grp.add(from as usize);
        if !tier_wants(jit, c)
            || *n >= TIER_GROUP as i32
            || *n - from >= TIER_FN as i32
            || ((*c).key ^ (**grp).key) & JIT_KEY_PLAIN != 0
        {
            return 0;
        }
        if blk_rip(c).abs_diff(blk_rip(first)) > TIER_SPAN {
            return 0;
        }
        if (0..*n as usize).any(|i| *grp.add(i) == c) {
            return 0;
        }
        *grp.add(*n as usize) = c;
        *n += 1;
    }
    1
}

/// Port of C `tier_drop_covered` (src/jit.c:32559).
///
/// A block of the function whose first instruction another member also holds, past its own first, is that member's
/// fall-through laid out on its own: the first tier made it when something entered there, and the member's superblock
/// runs the same code inline.  When no member branches to it, nothing in the new layout enters it, so it is not laid out
/// again and stays as it is, still live for whatever outside the function might enter it; laid out, it was a call
/// sequence or more of hot words nothing ran.  The function's first block always stays.  OCERZ_TIER_KEEP_COVERED=1 lays
/// such blocks out too.
///
/// # Safety
///
/// `grp` holds `n` live blocks.
pub(super) unsafe fn tier_drop_covered(grp: *mut *mut JitBlock, n: *mut i32, from: i32) {
    if env_set!(c"OCERZ_TIER_KEEP_COVERED") {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let from = from as usize;
        let mut m = from + 1;
        for i in from + 1..*n as usize {
            let c = *grp.add(i);
            let a = blk_rip(c);
            let (mut covered, mut entered) = (false, false);
            for o in from..*n as usize {
                if entered {
                    break;
                }
                let b = *grp.add(o);
                if b == c {
                    continue;
                }
                covered = covered || (1..(*b).n_insns).any(|k| blk_insn_rip(b, k) == a);
                entered = edges_of(b).iter().any(|e| e.target_rip == a);
            }
            if !covered || entered {
                *grp.add(m) = c;
                m += 1;
            }
        }
        *n = m as i32;
    }
}

/// Port of C `tier_function` (src/jit.c:32584): the blocks of one function, from the one at `grp[from]` on: what it
/// reaches and what reaches it, but for calls.
///
/// # Safety
///
/// As [`tier_take`].
pub(super) unsafe fn tier_function(jit: *const Jit, grp: *mut *mut JitBlock, n: *mut i32, from: i32) {
    // SAFETY: per the contract.
    unsafe {
        let mut i = from;
        while i < *n {
            let b = *grp.add(i as usize);
            i += 1;
            for (e, edge) in edges_of(b).iter().enumerate() {
                if tier_edge_calls(b, e as i32) == 0 {
                    tier_take(
                        jit,
                        grp,
                        n,
                        from,
                        cache_lookup_k(jit.cast_mut(), blk_tkey(b, edge.target_rip)),
                    );
                }
            }
            for q in 0..(*b).n_preds as usize {
                let pred = &*(*b).preds.add(q);
                let p = pred.pb;
                if tier_live(jit, p) != 0 && tier_edge_calls(p, i32::from(pred.e)) == 0 {
                    tier_take(jit, grp, n, from, p);
                }
            }
        }
        tier_drop_covered(grp, n, from);
        let rest = core::slice::from_raw_parts_mut(grp.add(from as usize), (*n - from) as usize);
        rest.sort_by_key(|&b| blk_rip(b));
    }
}

/// Port of C `tier_edge_calls` (src/jit.c:32607): whether edge `e` of b is the call its last instruction makes: where
/// it goes is another function.
///
/// # Safety
///
/// `b` valid.
pub(super) unsafe fn tier_edge_calls(b: *const JitBlock, e: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let last = (*b).n_insns - 1;
        if last < 0 || e >= i32::from((*b).n_edges) || blk_insn_op(b, last) != crate::decode::OP_CALL {
            return 0;
        }
        let edge = &edges_of(b)[e as usize];
        i32::from(edge.side == 0 && edge.target_rip != blk_insn_rip(b, last) + u64::from(blk_insn_len(b, last)))
    }
}

/// Port of C `tier_promote` (src/jit.c:32615): lays the function of `x` and what it calls out again as split blocks.
///
/// # Safety
///
/// `vm`, `jit` valid and `x` live; under the JIT lock.
pub(super) unsafe fn tier_promote(vm: *mut Vm, jit: *mut Jit, x: *mut JitBlock) -> i32 {
    const MAX: usize = TIER_GROUP as usize;
    // The registers a second translation is given; only written under the JIT lock.
    // SAFETY: the C structure is plain data, for which all zero bytes are a value.
    static SEEN_CPU: crate::util::RacyCell<Cpu> = crate::util::RacyCell::new(unsafe { core::mem::zeroed() });
    // SAFETY: per the contract.
    unsafe {
        let mut grp: TierGroup = [core::ptr::null_mut(); MAX];
        let Some(n) = tier_group(jit, x, &mut grp) else {
            return 0;
        };
        let n = n as usize;
        let mut rips = [0u64; MAX];
        let mut tops = [0i8; MAX];
        let mut has = [0u8; MAX];
        let mut ents = [[0u16; 16]; MAX];
        for i in 0..n {
            let b = &*grp[i];
            rips[i] = blk_rip(grp[i]);
            tops[i] = b.ftop;
            has[i] = b.has_ent;
            ents[i] = b.ent;
        }
        let x_rip = blk_rip(x);
        for &b in &grp[..n] {
            flip_retire_locked(vm, jit, b);
        }
        let pm = G_PLAIN_MEM.load(Relaxed);
        let mut made = 0u64;
        G_TIER2.store(1, Relaxed);
        for i in 0..n {
            if (*jit).stop_requested != 0 || jit_space_low(jit) != 0 {
                break;
            }
            if crate::mem::addr_readable(rips[i]) == 0 || crate::mem::addr_readable(rips[i] + 14) == 0 {
                continue;
            }
            // two blocks of one address, a placed continuation and the block itself, are both retired above and laid
            // out once: the second translation only replaced the first in the cache and left its words in the window
            if rips[..i].contains(&rips[i]) {
                continue;
            }
            let plain = jit_plain_now(jit) != 0 || crate::dyldapi::dyldapi_memfn(rips[i]) != 0;
            G_PLAIN_MEM.store(i32::from(plain), Relaxed);
            let seen = SEEN_CPU.get();
            for r in 0..16 {
                (*seen).gpr[r] = u64::from(ents[i][r]) << 20;
            }
            G_XLAT_CPU.store(if has[i] != 0 { seen } else { core::ptr::null_mut() }, Relaxed);
            G_XLAT_FTOP.store(i32::from(tops[i]), Relaxed);
            if !translate(jit, rips[i], 0).is_null() {
                made += 1;
            }
        }
        G_TIER2.store(0, Relaxed);
        G_XLAT_CPU.store(core::ptr::null_mut(), Relaxed);
        G_XLAT_FTOP.store(-1, Relaxed);
        G_PLAIN_MEM.store(pm, Relaxed);
        G_TIER_GROUPS.fetch_add(1, Relaxed);
        G_TIER_BLOCKS.fetch_add(made, Relaxed);
        let log = cached!(i32, getenv(c"OCERZ_TIER_LOG").map_or(0, crate::util::atoi));
        if log >= 2 {
            diag!(
                "ocerz: TIER[{}] {}: {n} blocks from {} laid out again, {made} made ({} groups, {} blocks, {} samples, \
                 {} in the first tier, {} waits)\n",
                std::process::id(),
                Hx(x_rip),
                Hx(rips[0]),
                G_TIER_GROUPS.load(Relaxed),
                G_TIER_BLOCKS.load(Relaxed),
                G_TIER_FED.load(Relaxed),
                G_TIER_COLD.load(Relaxed),
                G_TIER_WAITED.load(Relaxed)
            );
        }
    }
    1
}

/// Port of C `ocerz_jit_tier_stats` (src/jit.c:32709): groups laid out, blocks made, samples, samples in the first
/// tier, promotions that waited for a probe, rounds the JIT lock was not to be had, blocks that stayed whole; then the
/// tier's guards, hoists, words and instructions, and the low-window guard counts.  `out` holds 15.
pub fn jit_tier_stats(out: *mut u64) {
    let counts = [
        &G_TIER_GROUPS,
        &G_TIER_BLOCKS,
        &G_TIER_FED,
        &G_TIER_COLD,
        &G_TIER_WAITED,
        &G_TIER_BUSY,
        &G_TIER_WHOLE,
        &G_TIER_GUARDS,
        &G_TIER_HOISTS,
        &G_TIER_WORDS,
        &G_TIER_INSNS,
        &G_LS_MADE,
        &G_LS_FAULTS,
        &G_LS_INEXACT,
        &G_LS_MARKED,
    ];
    for (i, c) in counts.iter().enumerate() {
        // SAFETY: the callers pass an array of 15.
        unsafe { *out.add(i) = c.load(Relaxed) };
    }
}

/// Port of C `ocerz_jit_tier_feed` (src/jit.c:32729): where n busy guest threads were just now.  Returns how many of
/// those places were first-tier code.
///
/// # Safety
///
/// `vm` null or valid; `pcs` holds `n` host addresses.
pub unsafe fn jit_tier_feed(vm: *mut Vm, pcs: *const *const c_void, n: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let jit = jit_of(vm);
        if jit.is_null() || n <= 0 || G_SR.load(Relaxed) != 0 {
            return 0;
        }
        if G_JL_WAITING.load(Relaxed) != 0 || G_FLUSH_REQ.load(SeqCst) != 0 || jl_try_acquire() == 0 {
            G_TIER_BUSY.fetch_add(1, Relaxed);
            return 0;
        }
        let (mut cold, mut did) = (0, 0);
        for i in 0..n as usize {
            if G_JL_WAITING.load(Relaxed) != 0 {
                break;
            }
            let at = fault_block(jit, (*pcs.add(i)).cast());
            G_TIER_FED.fetch_add(1, Relaxed);
            if at.is_null() {
                continue;
            }
            let x = cache_lookup_k(jit, (*at).key);
            if !tier_wants(jit, x) {
                continue;
            }
            cold += 1;
            G_TIER_COLD.fetch_add(1, Relaxed);
            if (*jit).stop_requested != 0 || jit_space_low(jit) != 0 || G_FLUSH_WANT.load(Relaxed) != 0 {
                continue;
            }
            did += tier_promote(vm, jit, x);
        }
        jl_release();
        if did != 0 {
            crate::vm::vm_purge_jit_ras(vm);
        }
        cold
    }
}

/// Port of C `aot_in` (src/jit.c:32760): whether `a` is inside one of the ranges.
///
/// # Safety
///
/// `rng` holds `nrng` ranges.
pub(super) unsafe fn aot_in(rng: *mut [u64; 2], nrng: i32, a: u64) -> i32 {
    // SAFETY: per the contract.
    i32::from((0..nrng as usize).any(|i| unsafe {
        let [lo, hi] = *rng.add(i);
        a.wrapping_sub(lo) < hi.wrapping_sub(lo)
    }))
}

/// Port of C `aot_walk` (src/jit.c:32768): translates every block reached from the seeds and keeps it.
///
/// # Safety
///
/// `vm`, `jit` valid; the arrays hold the counts given; `st` writable.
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
    use crate::tcache::{TC_PROF_ORDERED, TC_PROF_PLAIN, TC_PROF_RIP};
    let mut work: Vec<u64> = Vec::with_capacity(1 << 16);
    let mut seen = std::collections::HashSet::new();
    // SAFETY: per the contract.
    unsafe {
        let model = if (*jit).plain_mem != 0 {
            TC_PROF_PLAIN
        } else {
            TC_PROF_ORDERED
        };
        let (mut k, mut kp) = (0, 0);
        loop {
            let mut walk = true;
            let rip = if let Some(rip) = work.pop() {
                rip
            } else if k < nseed {
                k += 1;
                *seed.add(k - 1)
            } else if kp < npseed {
                walk = false;
                let p = *pseed.add(kp);
                kp += 1;
                if p & model != 0 { p & TC_PROF_RIP } else { 0 }
            } else {
                break;
            };
            if rip == 0 || (walk && aot_in(rng, nrng, rip) == 0) || !seen.insert(rip) {
                continue;
            }
            if seen.len() & 4095 == 0 && crate::tcache::tcache_room() == 0 {
                (*st).full = 1;
                break;
            }
            if jit_space_low(jit) != 0 {
                jit_flush(vm, jit);
            }
            let mut b = cache_lookup(jit, rip, 0);
            let mut ni = 0;
            let mut kept = false;
            let plain = jit_plain_now(jit) != 0 || crate::dyldapi::dyldapi_memfn(rip) != 0;
            G_PLAIN_MEM.store(i32::from(plain), Relaxed);
            if b.is_null() && tc_keepable(rip, 0) != 0 && crate::tcache::tcache_has(tc_key(rip, 0)) != 0 {
                kept = true;
                (*st).present += 1;
                if walk {
                    ni = aot_kept_len(rip);
                }
            } else if b.is_null() {
                jl_lock_step(rip);
                G_XLAT_FTOP.store(0, Relaxed);
                G_XLAT_CPU.store(core::ptr::null_mut(), Relaxed);
                b = translate(jit, rip, 0);
                G_XLAT_FTOP.store(-1, Relaxed);
                jl_unlock_step();
            }
            if !kept && (b.is_null() || (*b).n_insns <= 0) {
                (*st).failed += 1;
                continue;
            }
            (*st).blocks += 1;
            if !walk {
                (*st).profiled += 1;
                continue;
            }
            if !kept {
                ni = (*b).n_insns;
            }
            aot_successors(b, kept, rip, ni, &mut work);
        }
    }
    0
}

/// Port of C `ocerz_jit_aot` (src/jit.c:32891): translates a program ahead of its run into the translation cache.
///
/// # Safety
///
/// `vm` valid; the arrays hold the counts given; `st` writable.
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
    // SAFETY: per the contract; JitAotStats is plain numbers.
    unsafe {
        let jit = (*vm).jit;
        core::ptr::write_bytes(st, 0, 1);
        if jit.is_null()
            || tc_usable(jit) == 0
            || crate::tcache::tcache_mode() != crate::tcache::TC_ON as i32
            || crate::tcache::tcache_room() == 0
        {
            return -1;
        }
        let now = || crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let t0 = now();
        let saved0 = G_TC_N_PUT.load(Relaxed);
        let ordered = npseed == 0 || (0..npseed).any(|i| *pseed.add(i) & crate::tcache::TC_PROF_ORDERED != 0);
        let mut rc = aot_walk(vm, jit, seed, nseed, rng, nrng, pseed, npseed, st);
        if rc == 0 && (*st).full == 0 && (*jit).plain_mem != 0 && ordered {
            (*st).models = 2;
            jit_require_ordered(vm);
            rc = aot_walk(vm, jit, seed, nseed, rng, nrng, pseed, npseed, st);
        }
        (*st).saved = G_TC_N_PUT.load(Relaxed) - saved0;
        (*st).ms = (now() - t0) / 1_000_000;
        crate::tcache::tcache_flush();
        rc
    }
}

/// Port of C `ocerz_jit_step` (src/jit.c:32915): runs the block at the thread's rip, translating it first if need be.
///
/// # Safety
///
/// `vm` with a JIT and the calling thread's `cpu`.
pub unsafe fn jit_step(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    use crate::interp::{STEP_FATAL, STEP_OK};
    const UNSUP: i32 = crate::types::EUNSUP;
    // SAFETY: per the contract.
    unsafe {
        let jit = (*vm).jit;
        G_TRIP_JIT.store(jit, Relaxed);
        trip_note((*cpu).rip);
        use crate::dyldapi::{DYLDAPI_HI, DYLDAPI_LO};
        if (*cpu).rip.wrapping_sub(DYLDAPI_LO) < DYLDAPI_HI - DYLDAPI_LO
            && !((*cpu).mode32 != 0
                && crate::m32::M32_ACTIVE.load(Relaxed) != 0
                && crate::m32_bridge::m32_trap_slot((*cpu).rip) != 0)
        {
            return UNSUP;
        }
        if cached!(bool, getenv(c"OCERZ_STEPLOG").is_some()) {
            steplog(cpu);
        }
        if !(*cpu).side_blk.is_null() {
            flip_side_hit(vm, jit, cpu);
        }
        if JITSTAT.load(Relaxed) < 0 {
            step_init(jit);
        }
        if JITSTAT.load(Relaxed) > 0 {
            JS_STEPS.fetch_add(1, Relaxed);
        }
        if crate::jit::PERFSTAT.load(Relaxed) > 0 {
            let s = PS_STEPS.fetch_add(1, Relaxed) + 1;
            if s & 0xfffff == 0 {
                static PS_NEXT: AtomicU64 = AtomicU64::new(0);
                let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
                let due = PS_NEXT.load(Relaxed);
                if now >= due
                    && PS_NEXT
                        .compare_exchange(due, now + 15_000_000_000, Relaxed, Relaxed)
                        .is_ok()
                {
                    ps_report(jit);
                }
            }
        }

        if G_FLUSH_REQ.load(SeqCst) != 0 {
            return UNSUP;
        }
        let t = jit_thr();
        if (*t).tso_checked == 0 {
            jit_hwtso_thread(vm);
        }
        if G_SR.load(Relaxed) != 0 {
            if T_SR_COUNTED.get() == 0 {
                sr_uncounted();
            }
            let g = G_SR_GEN.load(SeqCst);
            // a cpu made afresh (a workqueue's, a call's) has its own copy
            if T_SR_GEN.get() != g || (*cpu).sr_gen != g {
                sr_sync(cpu);
            }
        }
        let gen_before = G_FLUSH_GEN.load(SeqCst);
        let mut b = cache_lookup(jit, (*cpu).rip, i32::from((*cpu).mode32));
        if !b.is_null() && tier_stress() != 0 {
            b = step_stress(vm, jit, cpu, b);
        }
        if b.is_null() && (jit_space_low(jit) != 0 || G_FLUSH_WANT.load(Relaxed) != 0) && jit_flush(vm, jit) != 0 {
            return STEP_OK as i32;
        }
        if b.is_null() {
            b = step_translate(vm, jit, cpu);
        } else {
            if G_CHAIN_NDEFER.load(Relaxed) != 0 && JL_HELD.get() == 0 {
                jl_acquire(line!() as i32);
                chain_defer_flush();
                jl_release();
            }
            if JITSTAT.load(Relaxed) > 0 {
                JS_HITS.fetch_add(1, Relaxed);
            }
            if crate::jit::PERFSTAT.load(Relaxed) > 0 {
                PS_HITS.fetch_add(1, Relaxed);
            }
        }

        if b.is_null() {
            return UNSUP;
        }
        let Some(code) = (*b).code else {
            if T_XLAT_OVERFLOW.get() != 0 {
                T_XLAT_OVERFLOW.set(0);
                if jit_flush(vm, jit) != 0 {
                    return STEP_OK as i32;
                }
            }
            return jit_interp_block(vm, cpu, b);
        };
        if cached!(bool, getenv(c"OCERZ_CODECHECK").is_some()) && !step_codecheck(jit, b, (*cpu).rip) {
            return STEP_FATAL as i32;
        }
        let frames = AtomicI32::from_ptr(&raw mut (*t).frames);
        let base = frames.load(Relaxed);
        (*t).cpu = cpu;
        frames.store(base + 1, SeqCst);
        if G_FLUSH_REQ.load(SeqCst) != 0
            || G_FLUSH_GEN.load(SeqCst) != gen_before
            || (G_SR.load(Relaxed) != 0 && G_SR_GEN.load(SeqCst) != T_SR_GEN.get())
        {
            frames.store(base, SeqCst);
            return if G_FLUSH_REQ.load(SeqCst) != 0 {
                UNSUP
            } else {
                STEP_OK as i32
            };
        }
        let r = code(vm, cpu);
        frames.store(base, SeqCst);
        r
    }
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

/// The JIT of `vm`, or null.
///
/// # Safety
///
/// `vm` null or valid.
unsafe fn jit_of(vm: *const Vm) -> *mut Jit {
    // SAFETY: per the contract.
    if vm.is_null() {
        core::ptr::null_mut()
    } else {
        // SAFETY: not null, as just tested, and the caller's VM.
        unsafe { (*vm).jit }
    }
}

/// A fault that the block's translation is to blame for: the block and what it covers retired, so the next translation
/// has learnt from it.
///
/// # Safety
///
/// `vm`, `jit` and `b` valid.
unsafe fn retire_after_fault(vm: *mut Vm, jit: *mut Jit, b: *const JitBlock, fault_rip: u64, fresh: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let block_rip = blk_rip(b);
        if !fresh && cache_lookup_k(jit, (*b).key) != b.cast_mut() && !env_set!(c"OCERZ_REFAULT_INVAL") {
            retire_stale_copy(vm, jit, b);
            return 1;
        }
        if fresh && !env_set!(c"OCERZ_FAULT_INV_RANGE") {
            retire_fault_blocks(vm, jit, b, block_rip, fault_rip, blk_mode32(b));
            return 1;
        }
        let prev = G_CHURN_SUPPRESS.load(Relaxed);
        if fresh {
            G_CHURN_SUPPRESS.store(1, Relaxed);
        }
        jit_invalidate_range(vm, block_rip, 1);
        if fault_rip != block_rip {
            jit_invalidate_range(vm, fault_rip, 1);
        }
        G_CHURN_SUPPRESS.store(prev, Relaxed);
    }
    1
}

/// The access a single-copy atomic load or store makes: its parts decoded for the alignment patch.
#[derive(Clone, Copy)]
struct AlignAcc {
    w: u32,
    size: i32,
    rt: i32,
    rn: i32,
    imm9: i32,
    is_ld: bool,
    is_lds: bool,
    lds_sf: i32,
    pair: bool,
    use_dmb: bool,
    ta: i32,
    s1: i32,
}

/// The arm of the alignment hot patch: the ordered access where the address is aligned, barriers or byte pieces where
/// it is not, and the branch back.
///
/// # Safety
///
/// `b` a valid emission buffer in the writable arena; `site` the access.
unsafe fn emit_align_arm(b: *mut A64Buf, a: &AlignAcc, site: *mut u32) -> bool {
    let AlignAcc {
        size,
        rt,
        rn,
        imm9,
        is_ld,
        is_lds,
        lds_sf,
        pair,
        use_dmb,
        ta,
        s1,
        ..
    } = *a;
    // SAFETY: per the contract.
    unsafe {
        a64_stp_pre(b, ta, s1, 31, -16);
        if imm9 > 0 {
            a64_add_imm(b, 1, ta, rn, imm9 as u32);
        } else if imm9 < 0 {
            a64_sub_imm(b, 1, ta, rn, (-imm9) as u32);
        } else {
            a64_mov_reg(b, 1, ta, rn);
        }
        let bne;
        if pair {
            a64_try_and_imm(b, 1, s1, ta, 7);
            bne = a64_label(b);
            a64_cbnz(b, 1, s1, 0);
        } else {
            a64_add_imm(b, 1, s1, ta, (size - 1) as u32);
            a64_eor_reg(b, 1, s1, s1, ta, 0);
            bne = a64_label(b);
            a64_tbnz(b, s1, 4, 0);
        }
        if is_lds {
            a64_ldapurs(b, size, lds_sf, rt, ta, 0);
        } else if is_ld {
            a64_ldapur(b, size, rt, ta, 0);
        } else {
            a64_stlur(b, size, rt, ta, 0);
            if pair {
                a64_stlur(b, 8, JTU, ta, 8);
            }
        }
        a64_ldp_post(b, ta, s1, 31, 16);
        let back1 = a64_label(b);
        a64_b(b, 0);
        if pair {
            a64_patch_cbz(bne, a64_label(b));
        } else {
            a64_patch_tbz(bne, a64_label(b));
        }
        if is_ld {
            if !is_lds {
                a64_ldr(b, size, rt, ta, 0);
            } else if size == 2 {
                a64_ldrsh(b, lds_sf, rt, ta, 0);
            } else {
                a64_ldrsw(b, rt, ta, 0);
            }
            a64_dmb_ishld(b);
        } else if use_dmb {
            a64_dmb_ish(b);
            a64_str(b, size, rt, ta, 0);
            if pair {
                a64_str(b, 8, JTU, ta, 8);
            }
        } else if size == 8 {
            let tob0 = a64_label(b);
            a64_tbnz(b, ta, 0, 0);
            let tob1 = a64_label(b);
            a64_tbnz(b, ta, 1, 0);
            emit_misaligned_pieces_st(b, 4, 2, rt, ta, 0, s1);
            if pair {
                emit_misaligned_pieces_st(b, 4, 2, JTU, ta, 8, s1);
            }
            let tod = a64_label(b);
            a64_b(b, 0);
            a64_patch_tbz(tob0, a64_label(b));
            a64_patch_tbz(tob1, a64_label(b));
            emit_misaligned_pieces_st(b, 1, 8, rt, ta, 0, s1);
            if pair {
                emit_misaligned_pieces_st(b, 1, 8, JTU, ta, 8, s1);
            }
            a64_patch_b(tod, a64_label(b));
        } else {
            emit_misaligned_pieces_st(b, 1, size, rt, ta, 0, s1);
        }
        a64_ldp_post(b, ta, s1, 31, 16);
        let back2 = a64_label(b);
        a64_b(b, 0);
        let back = site.add(if pair { 2 } else { 1 });
        (*b).overflow == 0 && a64_try_patch_b(back1, back) != 0 && a64_try_patch_b(back2, back) != 0
    }
}

/// Emits the arm for `a` into free arena room or a veneer pool and branches the access to it; true when done.
///
/// # Safety
///
/// Under the JIT lock; `site` the access, inside the arena.
unsafe fn place_align_arm(jit: *mut Jit, a: &AlignAcc, site: *mut u32) -> bool {
    // SAFETY: per the contract.
    unsafe {
        if ((*jit).code_end as usize - (*jit).code_cur as usize) <= 128 {
            return false;
        }
        crate::a64emit::jit_write_protect(false);
        veneer_pool_check(jit);
        let mut pool = None;
        let mut start = (*jit).code_cur;
        let mut lim = (*jit).code_end;
        let reach = start as isize - site as isize;
        if !(-VENEER_REACH..=VENEER_REACH).contains(&reach) {
            let mut best_d = VENEER_REACH;
            for i in 0..(*jit).veneer_n as usize {
                if (*jit).veneer_used[i] as usize * VENEER_BYTES + ALIGN_ARM_BYTES as usize > VENEER_POOL_BYTES {
                    continue;
                }
                let d = ((*jit).veneer_pool[i] as isize - site as isize).abs();
                if d < best_d {
                    best_d = d;
                    pool = Some(i);
                }
            }
            if let Some(i) = pool {
                start = (*jit).veneer_pool[i]
                    .cast::<u8>()
                    .add((*jit).veneer_used[i] as usize * VENEER_BYTES)
                    .cast();
                lim = start.add(ALIGN_ARM_BYTES as usize / 4);
            }
        }
        let mut b = A64Buf {
            start,
            p: start,
            end: lim,
            overflow: 0,
            sink: 0,
        };
        let arm = b.p;
        let mut done = false;
        if emit_align_arm(&raw mut b, a, site) {
            let saved = *site;
            *site = 0x1400_0000;
            if a64_try_patch_b(site, arm) != 0 {
                let bytes = b.p as usize - arm as usize;
                if let Some(i) = pool {
                    (*jit).veneer_used[i] += bytes.div_ceil(VENEER_BYTES) as u32;
                } else {
                    (*jit).code_cur = b.p;
                }
                crate::a64emit::icache_invalidate(arm, bytes);
                crate::a64emit::icache_invalidate(site, 4);
                done = true;
                let at = G_AL_ARMS_N.load(Relaxed);
                if u64::from(at) < AL_ARMS_MAX {
                    let e = &mut (&mut *G_AL_ARMS.get())[at as usize];
                    e.lo = arm;
                    e.hi = b.p;
                    e.site = site;
                    G_AL_ARMS_N.store(at + 1, Release);
                }
            } else {
                *site = saved;
            }
        }
        crate::a64emit::jit_write_protect(true);
        done
    }
}

/// OCERZ_ALPATCHLOG: the patch and the words of its arm.
///
/// # Safety
///
/// `site` just patched with the branch to its arm.
unsafe fn log_align_patch(jit: *const Jit, a: &AlignAcc, site: *const u32) {
    let rel = |word: u32| (((word << 6) as i32) >> 6) as isize;
    // SAFETY: the arm's words are inside the arena.
    unsafe {
        let arm = site.wrapping_offset(rel(*site));
        let mut line = format!(
            "ocerz: ALPATCH site={site:p} w={:08x} size={} rt={} rn={} imm={} pair={} dmb={} ta={} s1={} arm={arm:p} \
             arm:",
            a.w,
            a.size,
            a.rt,
            a.rn,
            a.imm9,
            i32::from(a.pair),
            i32::from(a.use_dmb),
            a.ta,
            a.s1
        );
        for i in 0..40 {
            let p = arm.wrapping_add(i);
            if p >= (*jit).code_cur.cast_const() {
                break;
            }
            let v = *p;
            line += &format!(" {v:08x}");
            if v & 0xfc00_0000 == 0x1400_0000 {
                line += &format!("(->{:p})", p.wrapping_offset(rel(v)));
            }
        }
        diag!("{line}\n");
    }
}

/// atexit(3) form of [`sr_report`].
extern "C" fn sr_report_atexit() {
    sr_report();
}

/// How far the branch `insn` goes, in bytes.
fn branch_offset(insn: u32) -> i64 {
    if insn & 0xfc00_0000 == 0x1400_0000 {
        i64::from(((insn << 6) as i32) >> 6) * 4
    } else if insn & 0xff00_0010 == 0x5400_0000 || insn & 0x7e00_0000 == 0x3400_0000 {
        i64::from(((insn << 8) as i32) >> 13) * 4
    } else if insn & 0x7e00_0000 == 0x3600_0000 {
        i64::from(((insn << 13) as i32) >> 18) * 4
    } else {
        0
    }
}

/// A code word rewritten while other threads may run it.
///
/// # Safety
///
/// `at` a word of the writable arena.
unsafe fn word_store(at: *mut u32, w: u32) {
    // SAFETY: per the contract.
    unsafe { core::sync::atomic::AtomicU32::from_ptr(at).store(w, Release) };
}

/// A pointer cell the generated code reads, rewritten.
///
/// # Safety
///
/// `at` a live cell.
unsafe fn cell_store(at: *mut *mut c_void, v: *mut c_void) {
    // SAFETY: per the contract.
    unsafe { core::sync::atomic::AtomicPtr::from_ptr(at).store(v, Release) };
}

/// Whether edge `e`'s exit is one of the block's stop sites.
fn edge_is_stop(b: &JitBlock, e: &JitBlockEdges) -> bool {
    e.patch_b == b.stop_patch
        || b.stop_extra[..usize::from(b.n_stop_extra)]
            .iter()
            .any(|x| e.patch_b == x.site)
}

/// The edges of `b`.
///
/// # Safety
///
/// `b` valid; its edges live as long as it does.
unsafe fn edges_of<'a>(b: *const JitBlock) -> &'a [JitBlockEdges] {
    // SAFETY: per the contract.
    unsafe {
        if (*b).n_edges == 0 {
            &[]
        } else {
            core::slice::from_raw_parts((*b).edges, usize::from((*b).n_edges))
        }
    }
}

/// The arena's written part made visible to instruction fetch.
///
/// # Safety
///
/// `jit` valid.
unsafe fn icache_whole_arena(jit: *const Jit) {
    // SAFETY: per the contract.
    unsafe {
        let used = (*jit).code_cur as usize - (*jit).code_base as usize;
        crate::a64emit::icache_invalidate((*jit).code_base, used);
    }
}

/// The blocks in the live list.
///
/// # Safety
///
/// `jit` valid; under the JIT lock.
unsafe fn live_block(jit: *const Jit, k: usize) -> *mut JitBlock {
    // SAFETY: per the contract, `k` below n_live.
    unsafe { *(*jit).live.add(k) }
}

/// The `i`th return-address cell the arena's literal pools hold.
///
/// # Safety
///
/// `i` below G_N_RAS_CELLS.
unsafe fn ras_cell(i: usize) -> *mut *mut c_void {
    // SAFETY: per the contract.
    unsafe { *G_RAS_CELLS.load(Relaxed).add(i) }
}

/// The first of the eight churn slots `page` may be in.
fn churn_slot(page: u64) -> usize {
    (page.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as usize & (CHURN_SLOTS as usize - 1)
}

/// qsort(3) form of [`code_range_cmp`].
unsafe extern "C" fn code_range_order(pa: *const c_void, pb: *const c_void) -> i32 {
    // SAFETY: qsort passes elements of the array.
    unsafe { code_range_cmp(pa, pb) }
}

/// The form of [`ras_entry_in_hits`] the vm's purge takes.
unsafe extern "C" fn ras_entry_stale(entry: *const c_void, arg: *mut c_void) -> i32 {
    // SAFETY: the purge passes the ranges it was given.
    unsafe { ras_entry_in_hits(entry, arg) }
}

/// A stop site of `b` rewritten so that a thread inside it leaves.
///
/// # Safety
///
/// `site` in the writable arena.
unsafe fn force_word(site: *mut u32, w: u32) {
    // SAFETY: per the contract.
    unsafe {
        word_store(site, w);
        crate::a64emit::icache_invalidate(site, 4);
    }
}

/// Cuts edge `e`'s chains into the retired code.
///
/// # Safety
///
/// As [`retire_hit_blocks_locked`].
unsafe fn unchain_edge(jit: *const Jit, e: &JitBlockEdges, set: *const HitRanges) {
    // SAFETY: per the contract.
    unsafe {
        let at = e.patch_b;
        if !at.is_null()
            && e.fallback_insn != 0
            && *at != e.fallback_insn
            && ptr_in_ranges(set, chain_target(jit, at, *at)) != 0
        {
            force_word(at, e.fallback_insn);
        }
        let cs = e.cond_site;
        if !cs.is_null()
            && e.cond_orig != 0
            && *cs != e.cond_orig
            && ptr_in_ranges(set, chain_target(jit, cs, *cs)) != 0
        {
            force_word(cs, e.cond_orig);
        }
    }
}

/// Where edge `e` of `b` may branch straight into `t`, or null.
///
/// # Safety
///
/// Both blocks valid; `t` translated.
unsafe fn edge_destination(b: *const JitBlock, e: &JitBlockEdges, t: *const JitBlock) -> *mut c_void {
    // SAFETY: per the contract.
    unsafe {
        if e.kind != EDGE_BODY {
            return (*t).code.map_or(core::ptr::null_mut(), |f| f as usize as *mut c_void);
        }
        let compatible = if e.pin_class != 0 {
            (*t).pin_class == e.pin_class
        } else {
            (*t).pin_class == 0 && (*t).n_pinned == 0
        };
        if compatible && !(*t).body_code.is_null() {
            body_entry_for(t, (*b).hoist_sig)
        } else {
            core::ptr::null_mut()
        }
    }
}

/// The `k` largest of `(weight, value)`, largest first; ties keep the earlier one first.
fn top_k<T: Copy>(items: impl Iterator<Item = (f64, T)>, k: usize) -> Vec<(f64, T)> {
    let mut top: Vec<(f64, T)> = Vec::with_capacity(k + 1);
    for (w, v) in items {
        if w > 0.0
            && let Some(at) = (0..k).find(|&j| top.get(j).is_none_or(|t| w > t.0))
        {
            top.insert(at, (w, v));
            top.truncate(k);
        }
    }
    top
}

/// `a` as a percentage of `b`.
fn percent(a: u64, b: u64) -> f64 {
    if b != 0 { 100.0 * a as f64 / b as f64 } else { 0.0 }
}

/// Whether thread `t` may be inside translated code (not parked in a call-out).
///
/// # Safety
///
/// `t` a registered thread's record.
unsafe fn thr_busy(t: *const JitThr) -> bool {
    // SAFETY: per the contract; the counts are read while their thread changes them.
    unsafe {
        let frames = AtomicI32::from_ptr((&raw const (*t).frames).cast_mut());
        let parked = AtomicI32::from_ptr((&raw const (*t).parked).cast_mut());
        frames.load(SeqCst) != parked.load(SeqCst)
    }
}

/// The registered JIT threads.
fn jit_threads() -> impl Iterator<Item = *mut JitThr> {
    let mut t = G_JIT_THR.load(Acquire);
    core::iter::from_fn(move || {
        if t.is_null() {
            return None;
        }
        let this = t;
        // SAFETY: records are never freed once published.
        t = unsafe { (*t).next };
        Some(this)
    })
}

/// Whether the probe's counts say to invert the branch.
fn probe_verdict(tk: i32, ft: i32) -> bool {
    tk >= 2 * ft && tk >= (1 << (PROBE_BIT - 1))
}

/// A probe's site rewritten.
///
/// # Safety
///
/// Both sites in the arena.
unsafe fn probe_rewrite(ft_site: *mut u32, ft: u32, tk_trip: *mut u32, tk: u32) {
    // SAFETY: per the contract.
    unsafe {
        crate::a64emit::jit_write_protect(false);
        word_store(ft_site, ft);
        word_store(tk_trip, tk);
        crate::a64emit::jit_write_protect(true);
        crate::a64emit::icache_invalidate(ft_site, 4);
        crate::a64emit::icache_invalidate(tk_trip, 4);
    }
}

/// Whether `blk` is still the live block it was.
///
/// # Safety
///
/// `jit` and `blk` valid; under the JIT lock.
unsafe fn block_is_live(jit: *const Jit, blk: *const JitBlock) -> bool {
    // SAFETY: per the contract.
    unsafe { (*blk).live_idx < (*jit).n_live && live_block(jit, (*blk).live_idx).cast_const() == blk }
}

/// pthread_create(3) form of [`trip_report`].
extern "C" fn trip_thread(arg: *mut c_void) -> *mut c_void {
    // SAFETY: a detached thread of the process.
    unsafe { trip_report(arg) }
}

/// A fresh, empty code index that keeps `old` readable behind it.
///
/// # Safety
///
/// `old` null or a live index.
unsafe fn code_index_new(old: *mut JitCodeIndex) -> *mut JitCodeIndex {
    // SAFETY: the header is written before the index is published.
    unsafe {
        let next = libc::malloc(size_of::<JitCodeIndex>() + 4096 * size_of::<*mut JitBlock>()).cast::<JitCodeIndex>();
        if next.is_null() {
            libc::abort();
        }
        (*next).older = old;
        (*next).capacity = 4096;
        (*next).count = 0;
        next
    }
}

/// Lets the flush go: the generation moved and the request dropped.
fn flush_done() {
    G_FLUSH_GEN.fetch_add(1, SeqCst);
    G_FLUSH_REQ.store(0, SeqCst);
}

/// OCERZ_FLUSHLOG: the threads a flush is still waiting for.
///
/// # Safety
///
/// Each record's cpu is live while the thread is inside translated code.
unsafe fn flush_report_waiting(this: *mut JitThr) {
    for t in jit_threads() {
        // SAFETY: per the contract.
        unsafe {
            if t == this || !thr_busy(t) {
                continue;
            }
            let cpu = (*t).cpu;
            diag!(
                "ocerz: JIT flush waiting on cpu#{} frames={} parked={} last block {}\n",
                if cpu.is_null() { 0 } else { (*cpu).cpu_number },
                (*t).frames,
                (*t).parked,
                Hx(if cpu.is_null() { 0 } else { (*cpu).rip })
            );
        }
    }
}

/// The blocks of one promotion.
type TierGroup = [*mut JitBlock; TIER_GROUP as usize];

/// Whether a second translation is for `c`.
///
/// # Safety
///
/// As [`tier_live`].
unsafe fn tier_wants(jit: *const Jit, c: *const JitBlock) -> bool {
    // SAFETY: per the contract.
    unsafe { tier_live(jit, c) != 0 && (*c).tier == 0 && blk_mode32(c) == 0 && (*c).pin_class == 3 && (*c).n_insns > 0 }
}

/// The group a sample in `x` lays out, or nothing while a block of it still counts a branch.
///
/// # Safety
///
/// `jit` valid, `x` live; under the JIT lock.
unsafe fn tier_group(jit: *mut Jit, x: *mut JitBlock, grp: &mut TierGroup) -> Option<i32> {
    const MAX: i32 = TIER_GROUP as i32;
    let mut n = 1i32;
    let g = grp.as_mut_ptr();
    // SAFETY: per the contract.
    unsafe {
        grp[0] = x;
        tier_function(jit, g, &raw mut n, 0);
        for i in 0..n as usize {
            for e in edges_of(*g.add(i)) {
                if e.probing == 1 && u64::from((*x).tier_defer) < TIER_WAITS {
                    (*x).tier_defer += 1;
                    G_TIER_WAITED.fetch_add(1, Relaxed);
                    return None;
                }
            }
        }
        // The functions it calls come after it, then theirs, while there is room: a caller and what it calls are then
        // on the same pages, where laid out as they were sampled each would be wherever its turn came.  A callee still
        // counting a branch is left for its own turn.  OCERZ_TIER_CALLS=0 lays out the one function.
        let calls = cached!(i32, getenv(c"OCERZ_TIER_CALLS").map_or(1, crate::util::atoi));
        let mut i = 0;
        while calls != 0 && i < n && n < MAX {
            let b = *g.add(i as usize);
            i += 1;
            for (e, edge) in edges_of(b).iter().enumerate() {
                if n >= MAX {
                    break;
                }
                if tier_edge_calls(b, e as i32) == 0 {
                    continue;
                }
                let c = cache_lookup_k(jit, blk_tkey(b, edge.target_rip));
                let probing = !c.is_null() && edges_of(c).iter().any(|x| x.probing == 1);
                if probing || !tier_wants(jit, c) || ((*c).key ^ (*x).key) & JIT_KEY_PLAIN != 0 {
                    continue;
                }
                if (0..n as usize).any(|k| *g.add(k) == c) {
                    continue;
                }
                let at = n;
                *g.add(n as usize) = c;
                n += 1;
                tier_function(jit, g, &raw mut n, at);
            }
        }
    }
    Some(n)
}

/// Where the walk goes on from a block or a kept record at `rip`.
///
/// # Safety
///
/// `b` the block at `rip` when it was not kept; `rip`'s code readable as far as it decodes.
unsafe fn aot_successors(b: *const JitBlock, kept: bool, rip: u64, ni: i32, work: &mut Vec<u64>) {
    use crate::decode::*;
    let mut x = X86Insn::default();
    let decode = |at: u64, x: &mut X86Insn| {
        // SAFETY: per the contract.
        unsafe { decode_mode(crate::mem::g2h(at).cast(), 15, at, x, 0) == crate::types::OK }
    };
    let mut at0 = 0u64;
    for i in 0..ni {
        let (at, op, len);
        if kept {
            at = rip + at0;
            if !decode(at, &mut x) {
                break;
            }
            op = u32::from(x.op);
            len = u64::from(x.len);
            at0 += len;
        } else {
            // SAFETY: per the contract.
            unsafe {
                at = blk_insn_rip(b, i);
                op = blk_insn_op(b, i);
                len = u64::from(blk_insn_len(b, i));
            }
        }
        if op == OP_CALL || op == OP_JCC {
            work.push(at + len);
        }
        if matches!(
            op,
            OP_JCC | OP_JMP | OP_CALL | OP_LOOP | OP_LOOPE | OP_LOOPNE | OP_JRCXZ
        ) && decode(at, &mut x)
            && x.nops >= 1
            && u32::from(x.ops[0].kind) == OPK_IMM
        {
            work.push(x.ops[0].imm);
        }
        let leaves = matches!(
            op,
            OP_JMP | OP_RET | OP_UD2 | OP_HLT | OP_INT3 | OP_JMPF | OP_RETF | OP_IRET | OP_CALL | OP_JCC
        );
        if i == ni - 1 && !leaves {
            work.push(at + len);
        }
    }
}

/// The instructions a kept record at `rip` covers, up to the one that ends a block.
fn aot_kept_len(rip: u64) -> i32 {
    let mut x = X86Insn::default();
    let mut pc = rip;
    let mut n = 0;
    while n < JIT_MAX_BLOCK_INSNS as i32 {
        // SAFETY: the code of a block the program ran before.
        let ok = unsafe {
            crate::decode::decode_mode(crate::mem::g2h(pc).cast(), 15, pc, &raw mut x, 0) == crate::types::OK
        };
        n += 1;
        if !ok || is_terminator(u32::from(x.op)) != 0 {
            break;
        }
        pc += u64::from(x.len);
    }
    n
}

/// The first dispatch: reads the switches and starts the statistics.
///
/// # Safety
///
/// `jit` valid.
unsafe fn step_init(jit: *mut Jit) {
    jl_acquire(line!() as i32);
    if JITSTAT.load(Relaxed) < 0 {
        let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        JS_T0.store(now, Relaxed);
        PS_T0.store(now, Relaxed);
        let set = |name: &core::ffi::CStr| i32::from(getenv(name).is_some());
        crate::jit::PERFSTAT.store(set(c"OCERZ_PERFSTAT"), Relaxed);
        JITSTAT.store(set(c"OCERZ_JITSTAT"), Relaxed);
        if crate::jit::PERFSTAT.load(Relaxed) > 0 {
            G_PS_ATEXIT_JIT.store(jit, Relaxed);
            // SAFETY: registers a handler with no arguments.
            unsafe { libc::atexit(ps_report_atexit) };
        }
        G_FLAGLIVE_LOG.store(set(c"OCERZ_FLAGLIVE"), Relaxed);
        G_NO_LAZYFLAGS.store(set(c"OCERZ_NO_LAZYFLAGS"), Relaxed);
        G_NO_RAS.store(set(c"OCERZ_NO_RAS"), Relaxed);
        G_NO_LDAPR.store(set(c"OCERZ_NO_LDAPR"), Relaxed);
        G_NO_OOLSLOW.store(set(c"OCERZ_NO_OOLSLOW"), Relaxed);
        G_NO_REGFLAGS.store(set(c"OCERZ_NO_REGFLAGS"), Relaxed);
        G_NO_CHAIN.store(set(c"OCERZ_NO_CHAIN"), Relaxed);
        G_NO_JCCLINK.store(set(c"OCERZ_NO_JCCLINK"), Relaxed);
        G_NO_XLIVE.store(set(c"OCERZ_NO_XLIVE"), Relaxed);
        G_NO_JCCFUSE.store(set(c"OCERZ_NO_JCCFUSE"), Relaxed);
        G_NO_ADDINCFUSE.store(set(c"OCERZ_NO_ADDINCFUSE"), Relaxed);
        G_NO_FAULT_RECIPES.store(set(c"OCERZ_NO_FAULT_RECIPES"), Relaxed);
        // SAFETY: per the contract.
        G_PLAIN_MEM.store(unsafe { jit_plain_now(jit) }, Relaxed);
    }
    jl_release();
}

/// Lays a block out again the second time the dispatcher enters it (OCERZ_TIER=2); returns the block at rip now.
///
/// # Safety
///
/// `vm`, `jit`, `cpu` valid; `b` the block at rip; the JIT lock not held.
unsafe fn step_stress(vm: *mut Vm, jit: *mut Jit, cpu: *mut Cpu, b: *mut JitBlock) -> *mut JitBlock {
    // SAFETY: per the contract.
    unsafe {
        if (*b).tier != 0 || (*cpu).mode32 != 0 || (*b).pin_class != 3 || (*b).code.is_none() || G_SR.load(Relaxed) != 0
        {
            return b;
        }
        (*b).tier_defer = (*b).tier_defer.wrapping_add(1);
        if (*b).tier_defer != 2 {
            return b;
        }
        let (rip, mode32) = ((*cpu).rip, i32::from((*cpu).mode32));
        let mut did = 0;
        jl_lock_step(rip);
        let x = cache_lookup(jit, rip, mode32);
        if !x.is_null()
            && (*x).tier == 0
            && tier_live(jit, x) != 0
            && (*x).pin_class == 3
            && (*x).n_insns > 0
            && (*jit).stop_requested == 0
            && jit_space_low(jit) == 0
        {
            (*x).tier_defer = TIER_WAITS as u8;
            did = tier_promote(vm, jit, x);
        }
        jl_unlock_step();
        if did != 0 {
            crate::vm::vm_purge_jit_ras(vm);
        }
        cache_lookup(jit, rip, mode32)
    }
}

/// OCERZ_JITSTAT's periodic reports, from a miss.
///
/// # Safety
///
/// `jit` valid; under the JIT lock.
unsafe fn step_miss_report(jit: *mut Jit) {
    static NEXT_S: AtomicU64 = AtomicU64::new(0);
    static NEXT_F: AtomicU64 = AtomicU64::new(0);
    let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
    // SAFETY: per the contract.
    unsafe {
        if now >= NEXT_F.load(Relaxed) {
            NEXT_F.store(now + 60_000_000_000, Relaxed);
            NEXT_S.store(now + 10_000_000_000, Relaxed);
            js_report(jit, c"FULL".as_ptr(), 1);
        } else if now >= NEXT_S.load(Relaxed) {
            NEXT_S.store(now + 10_000_000_000, Relaxed);
            js_report(jit, c"tick".as_ptr(), 0);
        }
    }
}

/// The block at rip translated, under the JIT lock.
///
/// # Safety
///
/// `vm`, `jit`, `cpu` valid; the JIT lock not held.
unsafe fn step_translate(vm: *mut Vm, jit: *mut Jit, cpu: *mut Cpu) -> *mut JitBlock {
    // SAFETY: per the contract.
    unsafe {
        let (rip, mode32) = ((*cpu).rip, i32::from((*cpu).mode32));
        jl_lock_step(rip);
        G_JL_OWNER_CPU.store(cpu, Relaxed);
        if crate::jit::PERFSTAT.load(Relaxed) > 0 {
            PS_MISSES.fetch_add(1, Relaxed);
        }
        let jitstat = JITSTAT.load(Relaxed) > 0;
        if jitstat && (JS_MISSES.fetch_add(1, Relaxed) + 1) & 0x3ff == 0 {
            step_miss_report(jit);
        }
        let mut b = cache_lookup(jit, rip, mode32);
        if b.is_null() {
            if jitstat {
                JS_XLAT.fetch_add(1, Relaxed);
            }
            let plain = jit_plain_now(jit) != 0 || (mode32 == 0 && crate::dyldapi::dyldapi_memfn(rip) != 0);
            G_PLAIN_MEM.store(i32::from(plain), Relaxed);
            if G_JL_LOG.load(Relaxed) > 0 {
                G_JL_PHASE.store(2, Relaxed);
            }
            G_XLAT_FTOP.store(i32::from((*cpu).ftop & 7), Relaxed);
            G_XLAT_CPU.store(cpu, Relaxed);
            b = translate(jit, rip, mode32);
            if crate::vm::TIER_FORKED.load(Relaxed) != 0 {
                crate::vm::vm_tier_forked(vm);
            }
            G_XLAT_FTOP.store(-1, Relaxed);
            G_XLAT_CPU.store(core::ptr::null_mut(), Relaxed);
            if !b.is_null() && mode32 == 0 {
                fn_fill(jit, b);
            }
            if !b.is_null() {
                xlatpage_note(rip);
            }
            if G_JL_LOG.load(Relaxed) > 0 && b.is_null() {
                G_JL_XLAT_NULL.fetch_add(1, Relaxed);
            }
        }
        G_JL_OWNER_CPU.store(core::ptr::null_mut(), Relaxed);
        jl_unlock_step();
        b
    }
}

/// OCERZ_CODECHECK: whether the block's code is inside the arena, reporting it when not.
///
/// # Safety
///
/// `jit` valid, `b` a block with code.
unsafe fn step_codecheck(jit: *const Jit, b: *const JitBlock, rip: u64) -> bool {
    // SAFETY: per the contract.
    unsafe {
        let r = &*b;
        let code = r.code.map_or(core::ptr::null(), |f| f as usize as *const u32);
        if code >= (*jit).code_base.cast_const() && code < (*jit).code_cur.cast_const() {
            return true;
        }
        let pid = std::process::id();
        diag!(
            "ocerz: CODECHECK[{pid}] blk={b:p} rip={} code={code:p} OUTSIDE arena [{:p},{:p}) n_insns={} pin_class={} \
             n_pinned={} body={:p} noreload={:p} hoist_sig={} key_field={} code_words={}\n",
            Hx(rip),
            (*jit).code_base,
            (*jit).code_cur,
            r.n_insns,
            r.pin_class,
            r.n_pinned,
            r.body_code,
            r.body_noreload,
            Hx(r.hoist_sig),
            Hx(r.key),
            r.code_words
        );
        let mut line = format!("ocerz: CODECHECK[{pid}] blk words:");
        for i in 0..24 {
            line += &format!(" {:x}", *b.cast::<u64>().add(i));
        }
        diag!("{line}\n");
        false
    }
}
