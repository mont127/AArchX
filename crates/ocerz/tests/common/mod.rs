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
    assert_eq!(
        ocerz::mem::mem_init(0x1_0000_0000, 0x9_0000_0000),
        ocerz::types::OK,
        "mem_init"
    );
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    assert_eq!(ocerz::mem::map_fixed(base, len, rw), ocerz::types::OK, "map_fixed");
}

/// A reset CPU, as `ocerz_cpu_reset` of a local.
pub fn new_cpu() -> Box<ocerz::cpu::Cpu> {
    // SAFETY: a zeroed CPU is valid input to cpu_reset.
    let mut cpu: Box<ocerz::cpu::Cpu> = unsafe { Box::new_zeroed().assume_init() };
    // SAFETY: a fresh CPU.
    unsafe { ocerz::cpu::cpu_reset(&mut *cpu) };
    cpu
}

/// Runs the JIT for one step of `cpu` in `vm`.
pub fn step(vm: &mut Vm) -> i32 {
    let cpu = &raw mut vm.cpu;
    // SAFETY: an initialized VM with a JIT, and its cpu.
    unsafe { ocerz::jit::jit_step(vm, cpu) }
}

/// The VM with its handlers installed, the JIT made.
pub fn jit_vm(plain: bool) -> Box<Vm> {
    let mut vm = new_vm();
    if plain {
        vm.jit_plain_mem.store(1, std::sync::atomic::Ordering::Relaxed);
    }
    // SAFETY: an initialized VM.
    unsafe { ocerz::vm::vm_install_handlers(&mut *vm) };
    assert!(!vm.jit.is_null(), "jit unavailable");
    vm
}

/// The first and last+1 words of the JIT's arena.
pub fn code_range(vm: &mut Vm) -> (*const u32, *const u32) {
    let (mut lo, mut hi) = (core::ptr::null(), core::ptr::null());
    // SAFETY: a VM with a JIT.
    assert_ne!(
        // SAFETY: the VM's own JIT.
        unsafe { ocerz::jit::jit_code_range(vm, &mut lo, &mut hi) },
        0,
        "no code range"
    );
    (lo, hi)
}

/// The fault record of each arena word from `from` on that belongs to the block at `rip`, with the word.
pub fn block_words(vm: &mut Vm, from: *const u32, rip: u64) -> Vec<(*const u32, u32, ocerz::jit::JitFaultInfo)> {
    let (_, hi) = code_range(vm);
    let mut out = Vec::new();
    let mut pc = from;
    while pc < hi {
        // SAFETY: a record of integers, valid zeroed; a pc in the arena, readable.
        unsafe {
            let mut fi: ocerz::jit::JitFaultInfo = core::mem::zeroed();
            if ocerz::jit::jit_fault_info(vm, pc.cast(), &mut fi) != 0 && fi.block_rip == rip {
                out.push((pc, *pc, fi));
            }
            pc = pc.add(1);
        }
    }
    out
}

/// A jmp/call rel32 at `at` to `target`.
pub fn put_rel32(at: u64, opcode: u8, target: u64) {
    let rel = (target as i64 - (at as i64 + 5)) as i32;
    let mut b = vec![opcode];
    b.extend_from_slice(&rel.to_le_bytes());
    put_guest(at, &b);
}

/// Acquire/release accesses: LDAPUR/STLUR and their sign-extending forms, LDAR/STLR, LDAPR.
pub fn is_ordered(w: u32) -> bool {
    (w & 0x3f20_0c00) == 0x1900_0000 || (w & 0x3fbf_fc00) == 0x089f_fc00 || (w & 0x3fff_fc00) == 0x38bf_c000
}

static FAILS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CHECKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Records a check, from any thread, and goes on, as the C harnesses' CHECK.
#[macro_export]
macro_rules! check {
    ($c:expr) => {
        $crate::common::record($c, || format!("{}:{}: {}", file!(), line!(), stringify!($c)))
    };
    ($c:expr, $($msg:tt)+) => {
        $crate::common::record($c, || format!("{}:{}: {}", file!(), line!(), format!($($msg)+)))
    };
}

pub fn record(ok: bool, msg: impl FnOnce() -> String) -> bool {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if !ok {
        let m = msg();
        eprintln!("FAIL {m}");
        FAILS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(m);
    }
    ok
}

/// Fails if any check did.
pub fn report(name: &str) {
    let fails = FAILS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let checks = CHECKS.load(std::sync::atomic::Ordering::Relaxed);
    println!("{name}: {checks} checks, {} failed", fails.len());
    assert!(fails.is_empty(), "{name}: {} checks failed", fails.len());
}

/// The number of failed checks so far.
pub fn failed() -> usize {
    FAILS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
}

/// (checks, failed) so far.
pub fn counts() -> (usize, usize) {
    (CHECKS.load(std::sync::atomic::Ordering::Relaxed), failed())
}

/// Adds the counts a forked child reported; its failures were printed there.
pub fn add_counts(checks: usize, failures: usize) {
    CHECKS.fetch_add(checks, std::sync::atomic::Ordering::Relaxed);
    let mut f = FAILS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f.extend((0..failures).map(|_| "a check failed in a child".to_string()));
}
