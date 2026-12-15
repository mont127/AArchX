//! The routines translated code calls with the guest's registers in place.
//!
//! src/leaf.s holds arm64 versions of the string and memory routines a guest
//! calls most and that do least: they read rdi, rsi and rdx from the host
//! registers full pinning keeps them in, leave the result in the one that holds
//! rax, and change nothing else the translation depends on, so src/jit.c calls
//! one from inside a stub's block without spilling anything.  The file's own
//! prose states the contract.  None of them is a C function and none may be
//! called as one; they are declared here only so their addresses can be taken.
//! ocerz_leaf_call is the exception, an ordinary function the tests use to run
//! one with three argument values and read its result; ocerz_leaf_declined
//! holds, after such a call to memmove or memset, whether the routine declined.
//!
//! ocerz_leaf_lo and ocerz_leaf_hi bound their code.  The translator does not
//! branch to it there.  src/jit.c copies those bytes, which refer to nothing
//! outside themselves, to the start of its code arena, where a block reaches a
//! routine with a direct branch and the distance between the two does not change
//! from one run to the next; ocerz_leaf_near_lo and ocerz_leaf_near_hi bound the
//! copy, and are zero until there is one.  ocerz_leaf_site answers,
//! for a host program counter and the link register that goes with it, the
//! program counter to attribute the moment to: the instruction that branched to
//! the routine when the counter lies within either pair of bounds, which the routines
//! make recoverable by never writing the link register, and the counter itself
//! otherwise.  src/vm.c uses it wherever it maps a host program counter to a
//! translated block, so a fault in a routine or a thread stopped in one is
//! reported as the stub's instruction with the guest's registers intact.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize, Ordering,
};

/// Port of C `ocerz_leaf_site` (include/ocerz/leaf.h).
pub fn leaf_site(pc: u64, lr: u64) -> u64 {
    let at = pc & 0x0000ffffffffffff;
    let lo = ocerz_leaf_lo.as_ptr() as u64;
    let hi = ocerz_leaf_hi.as_ptr() as u64;
    if (at >= lo && at < hi)
        || (at >= crate::jit::LEAF_NEAR_LO.load(Ordering::Acquire)
            && at < crate::jit::LEAF_NEAR_HI.load(Ordering::Acquire))
    {
        return (lr & 0x0000ffffffffffff).wrapping_sub(4);
    }
    pc
}

/// Port of C `ocerz_leaf_guest_args` (include/ocerz/leaf.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn leaf_guest_args(pc: u64, lr: u64, wine_layout: i32, x: *mut u64) {
    if wine_layout != 0 && leaf_site(pc, lr) != pc {
        // SAFETY: `x` points to a register copy of at least 29 words, as the caller guarantees.
        unsafe {
            *x.add(28) = *x.add(17);
            *x.add(27) = *x.add(16);
        }
    }
}

// The routines themselves are arm64 assembly (src/asm/leaf.s): they run with the guest's registers where
// translated code keeps them, so they cannot be Rust functions with a Rust ABI.
core::arch::global_asm!(include_str!("asm/leaf.s"));

unsafe extern "C" {
    /// First byte of the in-place routines.
    pub safe static ocerz_leaf_lo: [u8; 0];
    /// One past the last byte of the in-place routines.
    pub safe static ocerz_leaf_hi: [u8; 0];
    /// Calls with rdi in x0... (src/asm/leaf.s).
    pub fn ocerz_leaf_strlen();
    pub fn ocerz_leaf_strnlen();
    pub fn ocerz_leaf_strcmp();
    pub fn ocerz_leaf_strncmp();
    pub fn ocerz_leaf_memcmp();
    pub fn ocerz_leaf_strchr();
    pub fn ocerz_leaf_memchr();
    pub fn ocerz_leaf_memmove();
    pub fn ocerz_leaf_memset();
    /// Runs one routine with the guest's three argument registers, for tests and the interpreter.
    pub fn ocerz_leaf_call(routine: unsafe extern "C" fn(), rdi: u64, rsi: u64, rdx: u64) -> u64;
    /// Count of calls the routines declined and handed back to translated code.
    pub static mut ocerz_leaf_declined: u64;
}
