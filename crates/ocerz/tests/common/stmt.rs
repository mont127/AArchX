//! The harness state of the statement-style interpreter tests: one VM, reached through `cpu()`.

#![allow(dead_code)]

use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use ocerz::cpu::{AF, CF, Cpu, OF, PF, SF, ZF};
use ocerz::interp::interp_step;
use ocerz::vm::Vm;

static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());

/// Makes `vm` the harness's VM for the rest of the process.
pub fn adopt(vm: Box<Vm>) {
    VM.store(Box::into_raw(vm), Relaxed);
}

pub fn vm() -> *mut Vm {
    VM.load(Relaxed)
}

/// The VM's CPU.  Each use is a short borrow, as the C harness's `cpu()` was.
pub fn cpu() -> &'static mut Cpu {
    // SAFETY: the adopted VM lives for the process; one test thread.
    unsafe { &mut (*vm()).cpu }
}

/// One interpreter step.
pub fn interp() -> u64 {
    // SAFETY: an initialized VM and its cpu.
    unsafe { interp_step(vm(), &raw mut (*vm()).cpu) as u64 }
}

pub fn step_at(rip: u64) -> u64 {
    cpu().rip = rip;
    interp()
}

pub fn flag(f: u64) -> bool {
    cpu().rflags & f != 0
}

pub fn cf() -> bool {
    flag(CF)
}
pub fn zf() -> bool {
    flag(ZF)
}
pub fn sf() -> bool {
    flag(SF)
}
pub fn of() -> bool {
    flag(OF)
}
pub fn pf() -> bool {
    flag(PF)
}
pub fn af() -> bool {
    flag(AF)
}

#[macro_export]
macro_rules! eu {
    ($name:expr, $want:expr, $got:expr $(,)?) => {
        assert_eq!(($got) as u64, ($want) as u64, "{}", $name)
    };
}

#[macro_export]
macro_rules! ef {
    ($name:expr, $want:expr, $got:expr $(,)?) => {
        assert_eq!(($got) != Default::default(), ($want) != Default::default(), "{}", $name)
    };
}
