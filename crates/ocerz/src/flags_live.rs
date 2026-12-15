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

use crate::decode::X86Insn;

/// C `OCERZ_FL_ALL`.
pub const FL_ALL: u64 =
    crate::cpu::CF | crate::cpu::PF | crate::cpu::AF | crate::cpu::ZF | crate::cpu::SF | crate::cpu::OF;

/// Port of C `insn_touches_memory` (src/flags_live.c:29).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn insn_touches_memory(insn: *const X86Insn) -> i32 {
    todo!("port insn_touches_memory")
}

/// Port of C `fault_barrier_enabled` (src/flags_live.c:49).
fn fault_barrier_enabled() -> i32 {
    todo!("port fault_barrier_enabled")
}

/// Port of C `flags_defuse` (src/flags_live.c:57).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn flags_defuse_local(insn: *const X86Insn, def: *mut u64, use_: *mut u64, fault_barrier: i32) {
    todo!("port flags_defuse")
}

/// Port of C `ocerz_flags_defuse` (src/flags_live.c:304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_defuse(insn: *const X86Insn, def: *mut u64, use_: *mut u64) {
    todo!("port ocerz_flags_defuse")
}

/// Port of C `ocerz_flags_defuse_nofault` (src/flags_live.c:309).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn flags_defuse_nofault(insn: *const X86Insn, def: *mut u64, use_: *mut u64) {
    todo!("port ocerz_flags_defuse_nofault")
}
