//! Process-wide definitions that no single module should own.
//!
//! The guest argv tail kept here for the exit diagnostics is defined in this
//! file rather than in main.c so that the unit tests, which link CORE_OBJS
//! without main.o, still resolve it.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `int ocerz_verbose`.
pub static VERBOSE: AtomicI32 = AtomicI32::new(0);

thread_local! {
    /// C `__thread int ocerz_critical_depth`.
    pub static CRITICAL_DEPTH: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// C `int ocerz_mode`.
pub static MODE: AtomicI32 = AtomicI32::new(0);

/// C `char[256] ocerz_cmdline_summary`.
pub static CMDLINE_SUMMARY: crate::util::RacyCell<[c_char; 256]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 256]`, as for the C global.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });
