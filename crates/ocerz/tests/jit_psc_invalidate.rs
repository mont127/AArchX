//! Invalidating a block that an indirect branch's per-site cache points at.
//!
//! The fragment jumps through a register to a target block, which fills the jump site's direct-mapped {rip, body} cache
//! entry.  The target is then invalidated, and the next entry must not reach the retired body: a code pointer cached at
//! the branch site is exactly the kind of thing an invalidation can leave dangling.  The jump is a page away from its
//! target, so the invalidation leaves the jump's block, and its cache, in place (on one page with it, the jump's block
//! was retired too and its cache never read), and at an offset whose call-site column (psc_cols) is not its jmp-site
//! one, so a retire that bumped only the call site's fails it.

mod common;

use ocerz::cpu::{RAX, RSP};
use ocerz::interp::STEP_OK;
use ocerz::jit::{jit_destroy, jit_invalidate_range, jit_step};
use ocerz::vm::{Vm, vm_install_handlers};

const CODE_BASE: u64 = 0x2_4000_0000;
const SOURCE_RIP: u64 = CODE_BASE + 0x4000;
const TARGET_RIP: u64 = CODE_BASE + 0x100;
const DONE_RIP: u64 = CODE_BASE + 0x80;
const STACK_TOP: u64 = CODE_BASE + 0x8000;

fn emit_source() {
    let mut code = vec![0x48, 0xb9];
    code.extend_from_slice(&TARGET_RIP.to_le_bytes());
    code.extend_from_slice(&[0xff, 0xe1]);
    common::put_guest(SOURCE_RIP, &code);
}

fn emit_target(addend: u8) {
    let mut code = vec![0x48, 0x83, 0xc0, addend, 0xe9];
    let rel = (DONE_RIP as i64 - (TARGET_RIP as i64 + 9)) as i32;
    code.extend_from_slice(&rel.to_le_bytes());
    common::put_guest(TARGET_RIP, &code);
}

fn run(vm: &mut Vm, rip: u64, value: u64) -> bool {
    vm.cpu.rip = rip;
    vm.cpu.gpr[RAX as usize] = value;
    vm.cpu.gpr[RSP as usize] = STACK_TOP;
    let cpu = &raw mut vm.cpu;
    // SAFETY: a VM with a JIT, and its cpu.
    unsafe { jit_step(vm, cpu) == STEP_OK as i32 && vm.cpu.rip == DONE_RIP }
}

#[test]
fn retired_body_is_not_reached() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    common::map_guest(CODE_BASE, 0x10000);
    emit_source();
    emit_target(1);

    let mut vm = common::new_vm();
    vm.jit_plain_mem.store(1, std::sync::atomic::Ordering::Relaxed);
    // SAFETY: an initialized VM.
    unsafe { vm_install_handlers(&mut *vm) };
    assert!(!vm.jit.is_null());

    let rax = |vm: &Vm| vm.cpu.gpr[RAX as usize];
    assert!(
        run(&mut vm, TARGET_RIP, 0)
            && run(&mut vm, SOURCE_RIP, 10)
            && rax(&vm) == 11
            && run(&mut vm, SOURCE_RIP, 20)
            && rax(&vm) == 21,
        "initial fill failed"
    );

    // SAFETY: the VM's JIT.
    unsafe { jit_invalidate_range(&mut *vm, TARGET_RIP, 9) };
    emit_target(7);
    assert!(
        run(&mut vm, TARGET_RIP, 0) && run(&mut vm, SOURCE_RIP, 30) && rax(&vm) == 37,
        "stale body after invalidation"
    );
    // SAFETY: the VM's JIT, no longer run.
    unsafe { jit_destroy(vm.jit) };
}
