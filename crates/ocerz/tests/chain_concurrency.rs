//! Patching a chained block tail while another thread runs it: the race the chaining protocol has to be safe against.

mod common;

use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::SeqCst};
use ocerz::cpu::{Cpu, RSP};
use ocerz::interp::STEP_OK;
use ocerz::jit::jit_step;
use ocerz::vm::Vm;

const CODE_BASE: u64 = 0x2_0000_0000;
const A_RIP: u64 = CODE_BASE;
const B_RIP: u64 = CODE_BASE + 0x40;
const DONE_RIP: u64 = CODE_BASE + 0x80;
const STACK_TOP: u64 = CODE_BASE + 0x8000;

static SPINNER_READY: AtomicBool = AtomicBool::new(false);
static STOP_SPIN: AtomicBool = AtomicBool::new(false);
static SAW_DONE: AtomicU64 = AtomicU64::new(0);
static SAW_B: AtomicU64 = AtomicU64::new(0);
static BAD_RIP: AtomicBool = AtomicBool::new(false);
static BAD_RC: AtomicI32 = AtomicI32::new(0);

#[derive(Clone, Copy)]
struct Shared(*mut Vm);
// SAFETY: the JIT is run from several threads, each with its own CPU, as for guest threads.
unsafe impl Send for Shared {}

/// One step from `rip` on a freshly reset `cpu`.
fn step_from(vm: Shared, cpu: &mut Cpu, rip: u64) -> i32 {
    // SAFETY: a CPU of this thread's; the VM has a JIT.
    unsafe {
        ocerz::cpu::cpu_reset(cpu);
        cpu.rip = rip;
        cpu.gpr[RSP as usize] = STACK_TOP;
        jit_step(vm.0, cpu)
    }
}

fn spinner(vm: Shared) {
    let mut cpu = common::new_cpu();
    let mut iters = 0u64;
    SPINNER_READY.store(true, SeqCst);
    loop {
        let rc = step_from(vm, &mut cpu, A_RIP);
        if rc != STEP_OK as i32 {
            BAD_RC.store(rc, SeqCst);
        }
        if cpu.rip == DONE_RIP {
            SAW_DONE.fetch_add(1, SeqCst);
        } else if cpu.rip == B_RIP {
            SAW_B.fetch_add(1, SeqCst);
        } else {
            BAD_RIP.store(true, SeqCst);
        }
        iters += 1;
        if STOP_SPIN.load(SeqCst) && iters > 200_000 || iters > 80_000_000 {
            break;
        }
    }
}

#[test]
fn patching_under_a_running_thread() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    common::map_guest(CODE_BASE, 0x10000);
    common::put_rel32(A_RIP, 0xe8, B_RIP);
    common::put_rel32(B_RIP, 0xe9, DONE_RIP);
    let mut vm = common::new_vm();
    vm.jit_enabled = 1;
    // SAFETY: an initialized VM.
    unsafe { ocerz::vm::vm_install_handlers(&mut *vm) };
    assert!(!vm.jit.is_null(), "jit not created");
    let shared = Shared(&mut *vm);

    let mut cpu = common::new_cpu();
    assert_eq!(step_from(shared, &mut cpu, A_RIP), STEP_OK as i32, "warm S");
    assert_eq!(cpu.rip, B_RIP, "warm S unchained rip");

    let spin = std::thread::spawn(move || {
        let shared = shared;
        spinner(shared)
    });
    while !SPINNER_READY.load(SeqCst) {
        std::hint::spin_loop();
    }
    for i in 0..2_000_000u64 {
        std::hint::black_box(i);
    }
    assert_eq!(step_from(shared, &mut cpu, B_RIP), STEP_OK as i32, "compile T");
    assert_eq!(cpu.rip, DONE_RIP, "T rip");
    for i in 0..20_000_000u64 {
        std::hint::black_box(i);
    }
    STOP_SPIN.store(true, SeqCst);
    spin.join().unwrap();

    let (done, b) = (SAW_DONE.load(SeqCst), SAW_B.load(SeqCst));
    assert_eq!(BAD_RC.load(SeqCst), 0, "spinner saw a non-STEP_OK step");
    assert!(
        !BAD_RIP.load(SeqCst),
        "spinner saw a rip outside {{B,DONE}} -- torn/garbage patch"
    );
    assert!(
        done > 0,
        "chain never observed by the spinning thread (saw_done={done} saw_b={b}) -- icache publish missing?"
    );
}
