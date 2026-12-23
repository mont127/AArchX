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

use ocerz::vm::Vm;

/// A zeroed VM, initialized as the C harnesses' `ocerz_vm_init`.
pub fn new_vm() -> Box<Vm> {
    // SAFETY: a zeroed VM is valid input to vm_init.
    let mut vm: Box<Vm> = unsafe { Box::new_zeroed().assume_init() };
    // SAFETY: a fresh VM.
    unsafe { ocerz::vm::vm_init(&mut *vm) };
    vm
}

/// Copies `code` to guest address `at`.
pub fn put_guest(at: u64, code: &[u8]) {
    // SAFETY: a mapped guest range.
    unsafe { core::ptr::copy_nonoverlapping(code.as_ptr(), ocerz::mem::g2h(at).cast::<u8>(), code.len()) };
}

/// Reserves the guest arena and maps [base, base + len) read/write.
pub fn map_guest(base: u64, len: u64) {
    assert_eq!(ocerz::mem::mem_init(0x1_0000_0000, 0x9_0000_0000), ocerz::types::OK, "mem_init");
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    assert_eq!(ocerz::mem::map_fixed(base, len, rw), ocerz::types::OK, "map_fixed");
}
