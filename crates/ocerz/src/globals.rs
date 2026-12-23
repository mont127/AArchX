//! Process-wide definitions that no single module should own.
//!
//! The guest argv tail is kept here for the exit diagnostics.

use core::ffi::c_char;
use core::sync::atomic::AtomicI32;

pub static VERBOSE: AtomicI32 = AtomicI32::new(0);

thread_local! {
    pub static CRITICAL_DEPTH: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

pub static MODE: AtomicI32 = AtomicI32::new(0);

pub static CMDLINE_SUMMARY: crate::util::RacyCell<[c_char; 256]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 256]`.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });
