//! Shared inline operand machinery for the interpreter translation units.
//!
//! The stack pointer is RSP in long mode and ESP in i386 mode, so in 32-bit mode
//! every update wraps at 32 bits instead of 64, and the address is SS:ESP, which
//! wraps the same way.  The mode always comes from the decoded instruction,
//! never from a test inside the emitted code.  The plain push/pop entry points
//! delegate with mode32 = 0, which is the identity, so no 64-bit behaviour
//! changes; the JIT's 32-bit POP/RET express the same rule with a UXTW-indexed
//! load at zero instruction cost.
//!
//! The absolute `gs:[0x58]` form is special-cased.  Wine on macOS runs 64-bit PE
//! code with gs at the Darwin TSD and mirrors the TEB fields PE code reads into
//! the wine-reserved slots, but ThreadLocalStoragePointer is the one field that
//! changes after the mirror is taken - so a thread whose snapshot preceded its
//! TLS setup reads 0 and MSVC __declspec(thread) code crashes.  Slot 6 holds the
//! TEB self pointer on wine threads and is 0 on everything else, so indirecting
//! through it yields the live field and is self-selecting.

use crate::cpu::{Cpu, RSP, SEG_FS, SEG_GS};
use crate::decode::{OPK_IMM, OPK_MEM, OPK_REG, OPK_XMM, X86Insn, X86Operand};
use crate::flags::trunc;
use crate::mem::{ld, ld128, ocerz_st, st128};
use crate::types::Vec128;

/// C `OCERZ_REG_NONE`: the "no register" value of an operand's base/index.
pub const REG_NONE: u8 = 0xff;

/// Port of C `ocerz_ea` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// `cpu`, `insn` and `op` must be valid for reads.
#[inline(always)]
pub unsafe fn ea(cpu: *const Cpu, insn: *const X86Insn, op: *const X86Operand) -> u64 {
    // SAFETY: the caller guarantees the three pointers are valid for reads.
    let (cpu, insn, op) = unsafe { (&*cpu, &*insn, &*op) };
    let mut a: u64;
    if op.riprel != 0 {
        a = op.disp as u64;
    } else {
        a = op.disp as u64;
        if op.base != REG_NONE {
            a = a.wrapping_add(cpu.gpr[op.base as usize]);
        }
        if op.index != REG_NONE {
            a = a.wrapping_add(cpu.gpr[op.index as usize].wrapping_shl(op.scale as u32));
        }
        if insn.addrsize == 4 {
            a = a as u32 as u64;
        } else if insn.addrsize == 2 {
            a = a as u16 as u64;
        }
    }
    if insn.seg as u32 == SEG_FS {
        a = a.wrapping_add(cpu.fs_base);
    } else if insn.seg as u32 == SEG_GS {
        a = a.wrapping_add(cpu.gs_base);
        if op.disp == 0x58
            && op.base == REG_NONE
            && op.index == REG_NONE
            && op.riprel == 0
            && insn.addrsize == 8
            && (cpu.gs_base >> 32) != 0
        {
            let this = ld(cpu.gs_base.wrapping_add(0x30), 8);
            if this != 0 && this != cpu.gs_base {
                a = this.wrapping_add(0x58);
            }
        }
    }
    a
}

/// Port of C `ocerz_read_gpr` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// `cpu` must be valid for reads and `reg` below 16.
#[inline(always)]
pub unsafe fn read_gpr(cpu: *const Cpu, reg: u32, size: i32, high8: i32) -> u64 {
    // SAFETY: the caller guarantees `cpu` is valid.
    let v = unsafe { (*cpu).gpr[reg as usize] };
    if high8 != 0 {
        return (v >> 8) & 0xff;
    }
    trunc(v, size)
}

/// Port of C `ocerz_write_gpr` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// `cpu` must be valid for writes and `reg` below 16.
#[inline(always)]
pub unsafe fn write_gpr(cpu: *mut Cpu, reg: u32, size: i32, high8: i32, v: u64) {
    // SAFETY: the caller guarantees `cpu` is valid.
    let g = unsafe { &mut (*cpu).gpr[reg as usize] };
    if high8 != 0 {
        *g = (*g & !0xff00u64) | ((v & 0xff) << 8);
        return;
    }
    match size {
        1 => *g = (*g & !0xffu64) | (v & 0xff),
        2 => *g = (*g & !0xffffu64) | (v & 0xffff),
        4 => *g = v as u32 as u64,
        _ => *g = v,
    }
}

/// Port of C `ocerz_read_op` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments must be valid for reads.
#[inline(always)]
pub unsafe fn read_op(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> u64 {
    // SAFETY: the caller guarantees the pointers are valid.
    let o = unsafe { &*op };
    match o.kind as u32 {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        OPK_REG => unsafe { read_gpr(cpu, o.reg as u32, o.size as i32, o.high8 as i32) },
        OPK_IMM => trunc(o.imm, o.size as i32),
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        OPK_MEM => ld(unsafe { ea(cpu, insn, op) }, o.size as i32),
        _ => 0,
    }
}

/// Port of C `ocerz_write_op` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments must be valid.
#[inline(always)]
pub unsafe fn write_op(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, v: u64) {
    // SAFETY: the caller guarantees the pointers are valid.
    let o = unsafe { &*op };
    if o.kind as u32 == OPK_REG {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        unsafe { write_gpr(cpu, o.reg as u32, o.size as i32, o.high8 as i32, v) };
    } else {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        ocerz_st(unsafe { ea(cpu, insn, op) }, o.size as i32, v);
    }
}

/// Port of C `ocerz_read_op128` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments must be valid for reads.
#[inline(always)]
pub unsafe fn read_op128(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand) -> Vec128 {
    // SAFETY: the caller guarantees the pointers are valid.
    let o = unsafe { &*op };
    if o.kind as u32 == OPK_XMM {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        return unsafe { (*cpu).xmm.0[o.reg as usize] };
    }
    if o.size == 16 {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        return ld128(unsafe { ea(cpu, insn, op) });
    }
    Vec128 {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        lo: ld(unsafe { ea(cpu, insn, op) }, o.size as i32),
        hi: 0,
    }
}

/// Port of C `ocerz_write_op128` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// Pointer arguments must be valid.
#[inline(always)]
pub unsafe fn write_op128(cpu: *mut Cpu, insn: *const X86Insn, op: *const X86Operand, v: Vec128) {
    // SAFETY: the caller guarantees the pointers are valid.
    let o = unsafe { &*op };
    if o.kind as u32 == OPK_XMM {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        unsafe { (*cpu).xmm.0[o.reg as usize] = v };
        return;
    }
    if o.size == 16 {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        st128(unsafe { ea(cpu, insn, op) }, v);
    } else {
        // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
        ocerz_st(unsafe { ea(cpu, insn, op) }, o.size as i32, v.lo);
    }
}

/// Port of C `ocerz_stack_wrap` (include/ocerz/interp_common.h).
#[inline(always)]
pub fn stack_wrap(sp: u64, mode32: i32) -> u64 {
    if mode32 != 0 { sp as u32 as u64 } else { sp }
}

/// Port of C `ocerz_push_mode` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// `cpu` must be valid for reads and writes.
#[inline(always)]
pub unsafe fn push_mode(cpu: *mut Cpu, size: i32, v: u64, mode32: i32) {
    // SAFETY: the caller guarantees `cpu` is valid.
    let sp = stack_wrap(unsafe { (*cpu).gpr[RSP as usize] }.wrapping_sub(size as u64), mode32);
    ocerz_st(sp, size, v);
    // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
    unsafe { (*cpu).gpr[RSP as usize] = sp };
}

/// Port of C `ocerz_pop_mode` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// `cpu` must be valid for reads and writes.
#[inline(always)]
pub unsafe fn pop_mode(cpu: *mut Cpu, size: i32, mode32: i32) -> u64 {
    // SAFETY: the caller guarantees `cpu` is valid.
    let rsp = unsafe { (*cpu).gpr[RSP as usize] };
    let v = ld(stack_wrap(rsp, mode32), size);
    // SAFETY: per the contract, `cpu`, `insn` and the operand are the ones being executed.
    unsafe { (*cpu).gpr[RSP as usize] = stack_wrap(rsp.wrapping_add(size as u64), mode32) };
    v
}

/// Port of C `ocerz_push` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// `cpu` must be valid for reads and writes.
#[inline(always)]
pub unsafe fn push(cpu: *mut Cpu, size: i32, v: u64) {
    // SAFETY: forwarded contract.
    unsafe { push_mode(cpu, size, v, 0) }
}

/// Port of C `ocerz_pop` (include/ocerz/interp_common.h).
///
/// # Safety
///
/// `cpu` must be valid for reads and writes.
#[inline(always)]
pub unsafe fn pop(cpu: *mut Cpu, size: i32) -> u64 {
    // SAFETY: forwarded contract.
    unsafe { pop_mode(cpu, size, 0) }
}
