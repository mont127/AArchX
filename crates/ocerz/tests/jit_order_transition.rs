//! The plain-to-ordered JIT retire on the first shared mapping: a process runs in the single-observer memory model until
//! a second observer appears, and this pins that the transition actually retires the plain-model code.

mod common;

use core::sync::atomic::Ordering::Relaxed;
use ocerz::cpu::{RAX, RDI, RSP};
use ocerz::interp::STEP_OK;
use ocerz::jit::{jit_blocks, jit_destroy, jit_invalidate_range, jit_require_ordered};
use ocerz::mem::{ld, unmap};
use ocerz::types::OK;
use ocerz::vm::Vm;

const CODE_BASE: u64 = 0x2_0000_0000;
const A_RIP: u64 = CODE_BASE;
const B_RIP: u64 = CODE_BASE + 0x40;
const DONE_RIP: u64 = CODE_BASE + 0x80;
const DATA_ADDR: u64 = CODE_BASE + 0x1000;
const STACK_TOP: u64 = CODE_BASE + 0x8000;
const STORE: [u8; 3] = [0x48, 0x89, 0x07];

fn emit(addend: u8) {
    common::put_guest(A_RIP, &STORE);
    common::put_rel32(A_RIP + 3, 0xe8, B_RIP);
    common::put_guest(B_RIP, &[0x48, 0x83, 0xc0, addend]);
    common::put_rel32(B_RIP + 4, 0xe9, DONE_RIP);
}

fn step_at(vm: &mut Vm, rip: u64, value: u64) -> bool {
    vm.cpu.rip = rip;
    vm.cpu.gpr[RAX as usize] = value;
    vm.cpu.gpr[RDI as usize] = DATA_ADDR;
    vm.cpu.gpr[RSP as usize] = STACK_TOP;
    common::step(vm) == STEP_OK as i32
}

fn blocks(vm: &Vm) -> u64 {
    // SAFETY: the VM's JIT.
    unsafe { jit_blocks(vm.jit) }
}

fn rax(vm: &Vm) -> u64 {
    vm.cpu.gpr[RAX as usize]
}

fn invalidate(vm: &mut Vm, addr: u64, len: u64) {
    // SAFETY: the VM's JIT.
    unsafe { jit_invalidate_range(vm, addr, len) };
}

fn require_ordered(vm: &mut Vm) {
    // SAFETY: the VM's JIT.
    unsafe { jit_require_ordered(vm) };
}

#[test]
fn first_shared_mapping_retires_plain_code() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    common::map_guest(CODE_BASE, 0x10000);
    emit(1);
    let mut vm = common::jit_vm(true);
    let vm = &mut *vm;

    assert!(step_at(vm, A_RIP, 10), "plain A did not return STEP_OK");
    assert_eq!(vm.cpu.rip, B_RIP, "plain A rip");
    assert!(step_at(vm, B_RIP, 10), "plain B did not return STEP_OK");
    assert!(
        vm.cpu.rip == DONE_RIP && rax(vm) == 11,
        "plain B result rip={:#x} rax={:#x}",
        vm.cpu.rip,
        rax(vm)
    );
    assert_eq!(blocks(vm), 2, "plain generation blocks");

    assert!(step_at(vm, A_RIP, 20), "cached plain A did not return STEP_OK");
    assert!(
        vm.cpu.rip == B_RIP || vm.cpu.rip == DONE_RIP,
        "cached plain result rip={:#x}",
        vm.cpu.rip
    );
    assert_eq!(ld(DATA_ADDR, 8), 20, "plain store value");

    let one = std::ptr::dangling_mut::<core::ffi::c_void>();
    vm.cpu.ras_top = 1;
    vm.cpu.ras[0].guest_rip = A_RIP;
    vm.cpu.ras[0].host_entry = one;
    require_ordered(vm);
    assert!(
        vm.jit_ordered_required.load(Relaxed) != 0 && vm.jit_plain_mem.load(Relaxed) == 0,
        "ordered state was not sticky"
    );
    assert_eq!(vm.cpu.ras_top, 0, "transition retained ras_top");
    assert_eq!(blocks(vm), 2, "transition changed translation count");

    assert!(step_at(vm, A_RIP, 30), "ordered A did not return STEP_OK");
    assert_eq!(vm.cpu.rip, B_RIP, "ordered A rip");
    assert_eq!(blocks(vm), 3, "ordered A blocks");
    assert!(step_at(vm, B_RIP, 30), "ordered B did not return STEP_OK");
    assert!(
        vm.cpu.rip == DONE_RIP && rax(vm) == 31,
        "ordered B result rip={:#x} rax={:#x}",
        vm.cpu.rip,
        rax(vm)
    );
    assert_eq!(blocks(vm), 4, "ordered B blocks");

    require_ordered(vm);
    assert!(step_at(vm, A_RIP, 40), "idempotent ordered A did not return STEP_OK");
    assert!(
        vm.cpu.rip == B_RIP || vm.cpu.rip == DONE_RIP,
        "idempotent A result rip={:#x}",
        vm.cpu.rip
    );
    if vm.cpu.rip == B_RIP {
        assert!(step_at(vm, B_RIP, 40), "cached ordered B did not return STEP_OK");
    }
    assert!(
        vm.cpu.rip == DONE_RIP && rax(vm) == 41,
        "idempotent ordered result rax={:#x}",
        rax(vm)
    );
    assert_eq!(blocks(vm), 4, "idempotent transition retired ordered cache");
    assert_eq!(ld(DATA_ADDR, 8), 40, "ordered store value");

    vm.cpu.ras_top = 1;
    vm.cpu.ras[0].guest_rip = A_RIP;
    vm.cpu.ras[0].host_entry = one;
    invalidate(vm, DATA_ADDR, 8);
    assert_eq!(vm.cpu.ras_top, 1, "non-code invalidation purged ras_top");
    assert!(step_at(vm, B_RIP, 60), "non-code invalidation lost cached B");
    assert_eq!(rax(vm), 61, "non-code invalidation result");
    assert_eq!(blocks(vm), 4, "non-code invalidation retired cache");

    let from = common::code_range(vm).0;
    let b_code = common::block_words(vm, from, B_RIP)
        .last()
        .expect("translated B not found in the arena")
        .0;
    vm.cpu.ras_top = 2;
    vm.cpu.ras[0].guest_rip = B_RIP;
    vm.cpu.ras[0].host_entry = b_code.cast_mut().cast();
    vm.cpu.ras[1].guest_rip = A_RIP;
    vm.cpu.ras[1].host_entry = one;
    invalidate(vm, B_RIP + 1, 1);
    assert!(
        vm.cpu.ras[0].host_entry.is_null(),
        "code invalidation kept a return entry into B"
    );
    assert_eq!(
        vm.cpu.ras[1].host_entry, one,
        "code invalidation dropped a return entry that does not point into B"
    );

    assert_eq!(unmap(CODE_BASE, 0x10000), OK, "executable mapping unmap failed");
    invalidate(vm, CODE_BASE, 0x10000);
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    assert_eq!(
        ocerz::mem::map_fixed(CODE_BASE, 0x10000, rw),
        OK,
        "executable address reuse failed"
    );
    emit(7);

    assert!(step_at(vm, A_RIP, 50), "reused A did not return STEP_OK");
    assert_eq!(vm.cpu.rip, B_RIP, "reused A rip");
    assert!(step_at(vm, B_RIP, 50), "reused B did not return STEP_OK");
    assert!(
        vm.cpu.rip == DONE_RIP && rax(vm) == 57,
        "reused code result rax={:#x}",
        rax(vm)
    );
    assert_eq!(blocks(vm), 6, "reused code did not translate again");
    // SAFETY: no longer run.
    unsafe { jit_destroy(vm.jit) };
}
