//! A terminal interpreter callout must leave without reloading or re-spilling pinned state: once the syscall returns
//! STEP_EXIT, the pre-call spill is authoritative and anything written after it would overwrite the real guest state.
//!
//! `harness = false`: exit on any thread but the main one ends the process.

mod common;

use ocerz::cpu::{CF, FLAG_FIXED1, IF_, OF, PF, R11, RAX, RBX, RCX, RDI, RSP, ZF};
use ocerz::interp::STEP_EXIT;
use ocerz::jit::jit_destroy;
use ocerz::types::Vec128;
use ocerz::vm::Vm;

const CODE_BASE: u64 = 0x2_0000_0000;
const CODE_END: u64 = CODE_BASE + 10;
const STACK_TOP: u64 = CODE_BASE + 0x8000;
const INITIAL_FLAGS: u64 = FLAG_FIXED1 | CF | PF | ZF | IF_ | OF;

fn prepare_cpu(vm: &mut Vm, exit_code: i32) {
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(&mut vm.cpu) };
    let cpu = &mut vm.cpu;
    for i in 0..16 {
        cpu.gpr[i] = 0x1111_0000_0000_0000 + i as u64 * 0x0101_0101_0101_0101;
    }
    cpu.rip = CODE_BASE;
    cpu.rflags = INITIAL_FLAGS;
    cpu.gpr[RAX as usize] = (2 << 24) | 1;
    cpu.gpr[RBX as usize] = 0x1122_3344_5566_7780;
    cpu.gpr[RSP as usize] = STACK_TOP;
    cpu.gpr[RDI as usize] = exit_code as u64;
    cpu.gpr[RCX as usize] = 0xcccc_cccc_cccc_cccc;
    cpu.gpr[R11 as usize] = 0xbbbb_bbbb_bbbb_bbbb;
    cpu.xmm.0[0] = Vec128 { lo: 1, hi: 2 };
    cpu.xmm.0[1] = Vec128 { lo: 3, hi: 4 };
    cpu.xmm.0[15] = Vec128 {
        lo: 0x1515_1515_1515_1515,
        hi: 0xf0f0_f0f0_f0f0_f0f0,
    };
}

fn check_result(vm: &Vm, rc: i32, exit_code: i32) {
    let cpu = &vm.cpu;
    let gpr = |r: u32| cpu.gpr[r as usize];
    assert_eq!(rc, STEP_EXIT as i32, "step rc");
    assert_eq!(vm.exited, 1, "vm.exited");
    assert_eq!(vm.exit_code, exit_code, "exit_code");
    assert_eq!(cpu.rip, CODE_END, "rip");
    assert_eq!(cpu.cur_rip, CODE_BASE + 8, "cur_rip");
    assert_eq!(gpr(RCX), CODE_END, "rcx");
    assert_eq!(gpr(R11), INITIAL_FLAGS & 0x3c_7fd7, "r11");
    assert_eq!(gpr(RBX), 0x1122_3344_5566_7787, "rbx");
    assert_eq!(gpr(RSP), STACK_TOP, "rsp");
    let xmm = |i: usize| (cpu.xmm.0[i].lo, cpu.xmm.0[i].hi);
    assert_eq!(xmm(0), (4, 6), "xmm0");
    assert_eq!(xmm(1), (3, 4), "xmm1 changed");
    assert_eq!(
        xmm(15),
        (0x1515_1515_1515_1515, 0xf0f0_f0f0_f0f0_f0f0),
        "untouched xmm15 changed"
    );
}

fn main() {
    common::require_no_arm_exec();
    for name in [
        "OCERZ_NO_FULLPIN",
        "OCERZ_NO_REGFLAGS",
        "OCERZ_NO_XMM_PIN",
        "OCERZ_NO_XMM_GLOBAL",
    ] {
        // SAFETY: the test holds the serial guard and nothing else reads the environment yet.
        unsafe { std::env::remove_var(name) };
    }
    common::map_guest(CODE_BASE, 0x10000);
    common::put_guest(CODE_BASE, &[0x48, 0x8d, 0x5b, 0x07, 0x66, 0x0f, 0xd4, 0xc1, 0x0f, 0x05]);
    let mut vm = common::jit_vm(false);

    prepare_cpu(&mut vm, 42);
    let rc = common::step(&mut vm);
    check_result(&vm, rc, 42);

    let from = common::code_range(&mut vm).0;
    let words = common::block_words(&mut vm, from, CODE_BASE);
    let info = words.first().expect("compiled block not found in JIT code index").2;
    assert_eq!(info.pin_class, 3, "pin_class");
    assert_eq!(info.n_pinned, 16, "n_pinned");

    for i in 0..256 {
        vm.exited = 0;
        vm.exit_code = 0;
        prepare_cpu(&mut vm, i & 0xff);
        let rc = common::step(&mut vm);
        assert!(
            rc == STEP_EXIT as i32 && vm.exited != 0 && vm.exit_code == i && vm.cpu.rip == CODE_END,
            "cached terminal iteration {i}: rc={rc} exited={} code={} rip={:#x}",
            vm.exited,
            vm.exit_code,
            vm.cpu.rip
        );
    }
    // SAFETY: the VM's JIT, no longer run.
    unsafe { jit_destroy(vm.jit) };
    println!("jit_exit: OK");
}
