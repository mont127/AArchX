//! Frame-pointer locals in ordered code (rbp_local), read off the arm64 three blocks translate to once the process has
//! gone ordered.  A stores to [rbp-8] and loads [rbp-16], a frame's locals: no acquire or release access.  B loads
//! [rbp+16], which a frame pointer reaches only for the caller's arguments and a pointer in rbp for any field: ordered.
//! C loads [rbp+rbx-24], an index: ordered.  Each block must also compute what x86 would.

mod common;

use ocerz::cpu::{R8, RAX, RBP, RBX, RCX, RDX, RSP};
use ocerz::interp::STEP_OK;
use ocerz::jit::{JitFaultInfo, jit_code_range, jit_destroy, jit_fault_info, jit_require_ordered, jit_step};
use ocerz::mem::{ld, ocerz_st};
use ocerz::vm::{Vm, vm_install_handlers};

const CODE_BASE: u64 = 0x2_0000_0000;
const A_RIP: u64 = CODE_BASE;
const B_RIP: u64 = CODE_BASE + 0x20;
const C_RIP: u64 = CODE_BASE + 0x40;
const DONE_RIP: u64 = CODE_BASE + 0x80;
const FRAME: u64 = CODE_BASE + 0x7f00;
const STACK_TOP: u64 = CODE_BASE + 0x7e00;

/// Acquire/release accesses: LDAPUR/STLUR and their sign-extending forms, LDAR/STLR, LDAPR.
fn is_ordered(w: u32) -> bool {
    (w & 0x3f20_0c00) == 0x1900_0000 || (w & 0x3fbf_fc00) == 0x089f_fc00 || (w & 0x3fff_fc00) == 0x38bf_c000
}

fn code_range(vm: &mut Vm) -> (*const u32, *const u32) {
    let (mut lo, mut hi) = (core::ptr::null(), core::ptr::null());
    // SAFETY: a VM with a JIT.
    assert_ne!(unsafe { jit_code_range(vm, &mut lo, &mut hi) }, 0, "no code range");
    (lo, hi)
}

/// The ordered accesses among the words the block at `rip` translated to since `from`.
fn ordered_since(vm: &mut Vm, from: *const u32, rip: u64) -> usize {
    let (_, hi) = code_range(vm);
    let mut n = 0;
    let mut pc = from;
    while pc < hi {
        // SAFETY: a record of integers, valid zeroed.
        let mut fi: JitFaultInfo = unsafe { core::mem::zeroed() };
        // SAFETY: a pc in the arena, readable.
        unsafe {
            if jit_fault_info(vm, pc.cast(), &mut fi) != 0 && fi.block_rip == rip && is_ordered(*pc) {
                n += 1;
            }
            pc = pc.add(1);
        }
    }
    n
}

fn put_block(rip: u64, code: &[u8]) {
    common::put_guest(rip, code);
    let jmp_at = rip + code.len() as u64;
    let rel = (DONE_RIP as i64 - (jmp_at as i64 + 5)) as i32;
    let mut jmp = vec![0xe9];
    jmp.extend_from_slice(&rel.to_le_bytes());
    common::put_guest(jmp_at, &jmp);
}

fn run(vm: &mut Vm, rip: u64) -> bool {
    ocerz_st(FRAME - 8, 8, 0);
    ocerz_st(FRAME - 16, 8, 0x1616);
    ocerz_st(FRAME + 16, 8, 0x2020);
    ocerz_st(FRAME + 8, 8, 0x2424);
    vm.cpu.rip = rip;
    vm.cpu.gpr[RAX as usize] = 0x4242;
    vm.cpu.gpr[RBX as usize] = 32;
    vm.cpu.gpr[RBP as usize] = FRAME;
    vm.cpu.gpr[RSP as usize] = STACK_TOP;
    let cpu = &raw mut vm.cpu;
    // SAFETY: a VM with a JIT, and its cpu.
    unsafe { jit_step(vm, cpu) == STEP_OK as i32 && vm.cpu.rip == DONE_RIP }
}

#[test]
fn frame_locals_stay_plain() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    common::map_guest(CODE_BASE, 0x10000);
    put_block(A_RIP, &[0x48, 0x89, 0x45, 0xf8, 0x48, 0x8b, 0x4d, 0xf0]); // mov [rbp-8], rax; mov rcx, [rbp-16]
    put_block(B_RIP, &[0x48, 0x8b, 0x55, 0x10]); // mov rdx, [rbp+16]
    put_block(C_RIP, &[0x4c, 0x8b, 0x44, 0x1d, 0xe8]); // mov r8, [rbp+rbx-24]

    let mut vm = common::new_vm();
    vm.jit_plain_mem.store(1, std::sync::atomic::Ordering::Relaxed);
    // SAFETY: an initialized VM.
    unsafe { vm_install_handlers(&mut *vm) };
    assert!(!vm.jit.is_null(), "jit unavailable");
    // SAFETY: as above.
    unsafe { jit_require_ordered(&mut *vm) };

    let gpr = |vm: &Vm, r: u32| vm.cpu.gpr[r as usize];
    let mark = code_range(&mut vm).1;
    assert!(run(&mut vm, A_RIP), "block A did not run to its end");
    assert!(ld(FRAME - 8, 8) == 0x4242 && gpr(&vm, RCX) == 0x1616, "block A computed wrong");
    assert_eq!(ordered_since(&mut vm, mark, A_RIP), 0, "block A, a frame's locals, has ordered accesses");

    let mark = code_range(&mut vm).1;
    assert!(run(&mut vm, B_RIP) && gpr(&vm, RDX) == 0x2020, "block B computed wrong");
    assert!(ordered_since(&mut vm, mark, B_RIP) >= 1, "block B, [rbp+16], has no ordered access");

    let mark = code_range(&mut vm).1;
    assert!(run(&mut vm, C_RIP) && gpr(&vm, R8) == 0x2424, "block C computed wrong");
    assert!(ordered_since(&mut vm, mark, C_RIP) >= 1, "block C, [rbp+rbx-24], has no ordered access");
    // SAFETY: the VM's JIT, no longer run.
    unsafe { jit_destroy(vm.jit) };
}
