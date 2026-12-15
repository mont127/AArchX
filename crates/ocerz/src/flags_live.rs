//! The per-instruction flag def/use table behind flags_live.h.
//!
//! The table drives the JIT's decision to skip computing flags nothing reads, so
//! every entry is a claim about what an instruction may do, and the safe
//! direction is always "defines less, uses more".  DIV/IDIV leave the flags
//! architecturally UNDEFINED, but undefined is not killed: ocerz's interpreter
//! produces specific values there and the differential gate compares them, so
//! they are treated as defined.  Variable shifts and rotates by %cl, RCL/RCR
//! and variable SHLD/SHRD are MAY-define, because a count that masks to zero
//! preserves the flags while any other count writes them - a distinction that
//! cannot be made statically.  With an immediate count it can: ROL and ROR by a
//! nonzero count write CF and OF (OF with the count-1 formula for every count,
//! as x86 hardware and Rosetta do) and pass the rest through, as the
//! interpreter and emit_rot do.  Modelling them as using every
//! flag kept the flags of the add before SHA-256's rotates alive through each
//! round, which then called out to materialize them.  SSE compares define everything (they write ZF/PF/CF and clear
//! OF/SF/AF), bsf/bsr write only ZF and leave the rest, tzcnt/lzcnt write CF and
//! ZF, popcnt writes all.  Outside the compare-into-RFLAGS forms, FCMOVcc and
//! PTEST, the x87 and SSE regions are flag-neutral.
//!
//! Memory-touching instructions are fault barriers: every flag is forced live
//! across them so a guest fault handler observes the flags the hardware would
//! have left.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use std::sync::OnceLock;

use crate::cpu::{AF, CF, OF, PF, SF, ZF};
use crate::decode::*;
use crate::util::getenv;

/// C `OCERZ_FL_ALL`.
pub const FL_ALL: u64 =
    crate::cpu::CF | crate::cpu::PF | crate::cpu::AF | crate::cpu::ZF | crate::cpu::SF | crate::cpu::OF;

/// Port of C `insn_touches_memory` (src/flags_live.c:29).
fn insn_touches_memory(insn: &X86Insn) -> bool {
    match u32::from(insn.op) {
        OP_LEA | OP_PREFETCH | OP_CLFLUSH | OP_NOP => return false,
        OP_PUSH | OP_POP | OP_PUSHF | OP_POPF | OP_CALL | OP_RET | OP_LEAVE | OP_MOVS | OP_STOS | OP_LODS | OP_SCAS
        | OP_CMPS => return true,
        _ => {}
    }
    insn.ops[..usize::from(insn.nops).min(3)]
        .iter()
        .any(|o| u32::from(o.kind) == OPK_MEM)
}

/// Port of C `fault_barrier_enabled` (src/flags_live.c:49).
fn fault_barrier_enabled() -> bool {
    static EN: OnceLock<bool> = OnceLock::new();
    *EN.get_or_init(|| getenv(c"OCERZ_FAULT_FLAG_BARRIER").is_some())
}

/// Port of C `flags_defuse` (src/flags_live.c:57): the flags `insn` defines and the flags it uses.
fn flags_defuse_local(insn: &X86Insn, fault_barrier: bool) -> (u64, u64) {
    let mut d: u64 = 0;
    let mut u: u64 = FL_ALL;
    let op = u32::from(insn.op);

    match op {
        OP_MOV | OP_MOVZX | OP_MOVSX | OP_MOVSXD | OP_LEA | OP_NOP | OP_PAUSE | OP_PREFETCH | OP_CLFLUSH
        | OP_MFENCE | OP_LFENCE | OP_SFENCE | OP_BSWAP | OP_NOT | OP_PUSH | OP_POP | OP_CALL | OP_RET | OP_LEAVE
        | OP_XCHG | OP_CBW | OP_CWD | OP_MOVS | OP_STOS | OP_LODS | OP_CLD | OP_STD | OP_CPUID | OP_RDTSC
        | OP_RDTSCP | OP_MOVSEG | OP_FXSAVE | OP_FXRSTOR | OP_LDMXCSR | OP_STMXCSR | OP_XGETBV | OP_XSAVE
        | OP_XRSTOR | OP_MOVBE | OP_PDEP | OP_PEXT | OP_MULX | OP_RORX | OP_SARX | OP_SHLX | OP_SHRX => {
            d = 0;
            u = 0;
        }
        OP_POPF => {
            d = FL_ALL;
            u = 0;
        }
        OP_LAHF => {
            d = 0;
            u = SF | ZF | AF | PF | CF;
        }
        // The JIT translates these and keeps CF in the deferred record, so the instruction that last set the flags,
        // whose record kind the next reader specializes on, must be them, not the compare before.
        OP_CLC | OP_STC => {
            d = CF;
            u = 0;
        }
        OP_CMC => {
            d = CF;
            u = CF;
        }
        OP_SAHF => {
            d = SF | ZF | AF | PF | CF;
            u = 0;
        }
        OP_ADD | OP_SUB | OP_CMP | OP_AND | OP_OR | OP_XOR | OP_TEST | OP_NEG => {
            d = FL_ALL;
            u = 0;
        }
        OP_MUL | OP_IMUL => {
            d = FL_ALL;
            u = 0;
        }
        OP_DIV | OP_IDIV => {
            d = 0;
            u = 0;
        }
        OP_ADC | OP_SBB => {
            d = FL_ALL;
            u = CF;
        }
        OP_UCOMISS | OP_UCOMISD | OP_COMISS | OP_COMISD => {
            d = FL_ALL;
            u = 0;
        }
        OP_SETCC | OP_CMOVCC => {
            d = 0;
            u = match insn.cc >> 1 {
                0 => OF,
                1 => CF,
                2 => ZF,
                3 => CF | ZF,
                4 => SF,
                5 => PF,
                6 => SF | OF,
                _ => ZF | SF | OF,
            };
        }
        OP_INC | OP_DEC => {
            d = FL_ALL & !CF;
            u = 0;
        }
        OP_SHL | OP_SHR | OP_SAR => {
            if insn.nops >= 2 && insn.ops[1].kind == OPK_IMM as u8 {
                let cnt = insn.ops[1].imm & if insn.ops[0].size == 8 { 63 } else { 31 };
                if cnt == 0 {
                    d = 0;
                    u = 0;
                } else {
                    d = FL_ALL;
                    u = 0;
                }
            } else {
                d = FL_ALL;
                u = FL_ALL;
            }
        }
        OP_ROL | OP_ROR => {
            if insn.nops >= 2 && insn.ops[1].kind == OPK_IMM as u8 {
                let rcnt = insn.ops[1].imm & if insn.ops[0].size == 8 { 63 } else { 31 };
                d = if rcnt == 0 { 0 } else { CF | OF };
                u = 0;
            } else {
                d = FL_ALL;
                u = FL_ALL;
            }
        }
        OP_RCL | OP_RCR => {
            d = FL_ALL;
            u = FL_ALL;
        }
        OP_SCAS | OP_CMPS => {
            d = FL_ALL;
            u = FL_ALL;
        }
        OP_JCC => {
            d = 0;
            u = match insn.cc >> 1 {
                0 => OF,
                1 => CF,
                2 => ZF,
                3 => CF | ZF,
                4 => SF,
                5 => PF,
                6 => SF | OF,
                _ => ZF | SF | OF,
            };
        }
        OP_JMP | OP_JRCXZ | OP_LOOP => {
            d = 0;
            u = 0;
        }
        OP_LOOPE | OP_LOOPNE => {
            d = 0;
            u = ZF;
        }
        OP_FCOMI | OP_FCOMIP | OP_FUCOMI | OP_FUCOMIP | OP_PTEST | OP_VTESTPS | OP_VTESTPD | OP_PCMPESTRM
        | OP_PCMPESTRI | OP_PCMPISTRM | OP_PCMPISTRI => {
            d = FL_ALL;
            u = 0;
        }
        OP_FCMOVCC => {
            d = 0;
            u = CF | ZF | PF;
        }
        OP_BSF | OP_BSR => {
            d = ZF;
            u = 0;
        }
        OP_TZCNT | OP_LZCNT => {
            d = CF | ZF;
            u = 0;
        }
        OP_POPCNT | OP_RDRAND => {
            d = FL_ALL;
            u = 0;
        }
        OP_ANDN | OP_BLSR | OP_BLSMSK | OP_BLSI | OP_BZHI => {
            d = CF | ZF | SF | OF;
            u = 0;
        }
        OP_BEXTR => {
            d = CF | ZF | OF;
            u = 0;
        }
        OP_BT | OP_BTS | OP_BTR | OP_BTC => {
            d = CF;
            u = 0;
        }
        OP_SHLD | OP_SHRD => {
            if insn.nops >= 3 && insn.ops[2].kind == OPK_IMM as u8 {
                let scnt = insn.ops[2].imm & if insn.ops[0].size == 8 { 63 } else { 31 };
                if scnt == 0 {
                    d = 0;
                    u = 0;
                } else {
                    d = FL_ALL;
                    u = 0;
                }
            } else {
                d = FL_ALL;
                u = FL_ALL;
            }
        }
        OP_XADD | OP_CMPXCHG => {
            d = FL_ALL;
            u = 0;
        }
        _ => {
            if (OP_X87_FIRST..OP_PUSHA).contains(&op) || insn.vex != 0 {
                d = 0;
                u = 0;
            }
        }
    }

    if fault_barrier && fault_barrier_enabled() && insn_touches_memory(insn) {
        u = FL_ALL;
    }
    (d, u)
}

/// Port of C `ocerz_flags_defuse` (src/flags_live.c:304).
///
/// # Safety
///
/// `insn` must be valid and `def`/`use_` valid for writes.
pub unsafe fn flags_defuse(insn: *const X86Insn, def: *mut u64, use_: *mut u64) {
    // SAFETY: per the contract.
    unsafe { (*def, *use_) = flags_defuse_local(&*insn, true) };
}

/// Port of C `ocerz_flags_defuse_nofault` (src/flags_live.c:309).
///
/// # Safety
///
/// `insn` must be valid and `def`/`use_` valid for writes.
pub unsafe fn flags_defuse_nofault(insn: *const X86Insn, def: *mut u64, use_: *mut u64) {
    // SAFETY: per the contract.
    unsafe { (*def, *use_) = flags_defuse_local(&*insn, false) };
}
