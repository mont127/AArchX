//! Hardware TSO's three memory models (cpu.rs; jit, "memory ordering"), read off the arm64 a block translates to.  One
//! block stores, loads, adds locked and exchanges with memory.  Plain (one observer): no ordered access and no atomic.
//! Ordered with the order from the processor (OCERZ_PRETEND_HW_TSO, since no thread here can get it for real): no
//! acquire or release access, no barrier, but the locked add and the exchange still LSE atomics.  Ordered after a thread
//! was refused the order (jit_hwtso_lost): the hardware-ordered block is retired and the new one orders its accesses
//! again.  Each translation must also compute the same memory.

mod common;

use core::sync::atomic::Ordering::Relaxed;
use ocerz::cpu::{HWTSO_ON, RAX, RCX, RDI, RDX, RSP, hwtso_enable};
use ocerz::interp::STEP_OK;
use ocerz::jit::{jit_blocks, jit_destroy, jit_hwtso_lost, jit_require_ordered};
use ocerz::mem::{ld, ocerz_st};
use ocerz::vm::Vm;

const CODE_BASE: u64 = 0x2_0000_0000;
const A_RIP: u64 = CODE_BASE;
const DONE_RIP: u64 = CODE_BASE + 0x80;
const DATA_ADDR: u64 = CODE_BASE + 0x1000;
const STACK_TOP: u64 = CODE_BASE + 0x8000;

#[derive(Debug, Default)]
struct Forms {
    ordered: usize,
    barriers: usize,
    atomics: usize,
}

/// The words the block at A_RIP translated to since `from`.
fn forms_since(vm: &mut Vm, from: *const u32) -> Forms {
    let mut f = Forms::default();
    for (_, w, _) in common::block_words(vm, from, A_RIP) {
        f.ordered += usize::from(common::is_ordered(w));
        f.barriers += usize::from((w & 0xffff_f0ff) == 0xd503_30bf);
        // LD<op>AL and SWPAL, CASAL
        f.atomics += usize::from((w & 0x3fe0_0c00) == 0x38e0_0000 || (w & 0x3fe0_fc00) == 0x08e0_fc00);
    }
    f
}

/// Runs A once from a known state; true when it left memory and registers as x86 would.
fn run_a(vm: &mut Vm, seed: u64) -> bool {
    ocerz_st(DATA_ADDR, 8, 0);
    ocerz_st(DATA_ADDR + 8, 8, 1000);
    ocerz_st(DATA_ADDR + 16, 8, seed * 3);
    ocerz_st(DATA_ADDR + 24, 8, 77);
    let cpu = &mut vm.cpu;
    cpu.rip = A_RIP;
    cpu.gpr[RAX as usize] = seed;
    cpu.gpr[RDX as usize] = seed + 5;
    cpu.gpr[RDI as usize] = DATA_ADDR;
    cpu.gpr[RSP as usize] = STACK_TOP;
    if common::step(vm) != STEP_OK as i32 {
        return false;
    }
    let cpu = &vm.cpu;
    cpu.rip == DONE_RIP
        && ld(DATA_ADDR, 8) == seed
        && cpu.gpr[RCX as usize] == seed * 3
        && ld(DATA_ADDR + 8, 8) == 1000 + seed
        && ld(DATA_ADDR + 24, 8) == seed + 5
        && cpu.gpr[RDX as usize] == 77
}

#[test]
fn three_memory_models() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    // SAFETY: the test holds the serial guard and nothing else reads the environment yet.
    unsafe { std::env::set_var("OCERZ_PRETEND_HW_TSO", "1") };
    hwtso_enable();
    assert_ne!(
        HWTSO_ON.load(Relaxed),
        0,
        "OCERZ_PRETEND_HW_TSO did not turn hardware TSO on"
    );
    common::map_guest(CODE_BASE, 0x10000);
    // mov [rdi], rax; mov rcx, [rdi+16]; lock add [rdi+8], rax; xchg [rdi+24], rdx
    let a = [
        0x48, 0x89, 0x07, 0x48, 0x8b, 0x4f, 0x10, 0xf0, 0x48, 0x01, 0x47, 0x08, 0x48, 0x87, 0x57, 0x18,
    ];
    common::put_guest(A_RIP, &a);
    common::put_rel32(A_RIP + a.len() as u64, 0xe9, DONE_RIP);
    let mut vm = common::jit_vm(true);
    // SAFETY (all below): the VM's JIT.
    // SAFETY: the VM's own JIT.
    let blocks = |vm: &Vm| unsafe { jit_blocks(vm.jit) };

    let mark = common::code_range(&mut vm).1;
    assert!(run_a(&mut vm, 10), "plain block computed wrong");
    let f = forms_since(&mut vm, mark);
    assert!(
        f.ordered == 0 && f.barriers == 0 && f.atomics == 0,
        "plain block: {f:?}"
    );

    // SAFETY: an initialized VM.
    unsafe { jit_require_ordered(&mut *vm) };
    let mark = common::code_range(&mut vm).1;
    let before = blocks(&vm);
    assert!(run_a(&mut vm, 20), "hardware-ordered block computed wrong");
    assert_eq!(blocks(&vm), before + 1, "ordering did not translate A again");
    let f = forms_since(&mut vm, mark);
    assert!(f.ordered == 0 && f.barriers == 0, "hardware-ordered block: {f:?}");
    assert!(
        f.atomics >= 2,
        "hardware-ordered block, want the locked add and the exchange: {f:?}"
    );
    assert_ne!(
        HWTSO_ON.load(Relaxed),
        0,
        "this thread's pretended order was taken back"
    );

    // SAFETY: an initialized VM.
    unsafe { jit_hwtso_lost(&mut *vm) };
    assert_eq!(HWTSO_ON.load(Relaxed), 0, "a refused thread left hardware TSO on");
    let mark = common::code_range(&mut vm).1;
    let before = blocks(&vm);
    assert!(run_a(&mut vm, 30), "software-ordered block computed wrong");
    assert_eq!(
        blocks(&vm),
        before + 1,
        "losing the order did not retire the hardware-ordered block"
    );
    let f = forms_since(&mut vm, mark);
    assert!(
        f.ordered >= 2,
        "software-ordered block, want the store and the load: {f:?}"
    );
    assert!(
        f.atomics >= 2,
        "software-ordered block, want the locked add and the exchange: {f:?}"
    );

    // SAFETY: an initialized VM.
    unsafe { jit_hwtso_lost(&mut *vm) };
    let before = blocks(&vm);
    assert!(
        run_a(&mut vm, 40),
        "software-ordered block computed wrong the second time"
    );
    assert_eq!(
        blocks(&vm),
        before,
        "losing the order twice retired the software-ordered block"
    );
    // SAFETY: no longer run.
    unsafe { jit_destroy(vm.jit) };
}
