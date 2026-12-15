//! Shared helpers for the integration tests (the C tree's `tests/unit` harnesses).
#![allow(dead_code)]

use std::sync::{Mutex, MutexGuard};

static SERIAL: Mutex<()> = Mutex::new(());

/// Serialises tests that touch process-global emulator state (the guest arena, the JIT, signal handlers).
pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Fails the test unless the harness environment the C tree's `make unit` used is set.
pub fn require_no_arm_exec() {
    assert!(
        std::env::var_os("OCERZ_NO_ARM_EXEC").is_some(),
        "run with OCERZ_NO_ARM_EXEC=1 (cargo xtask unit sets it)"
    );
}
