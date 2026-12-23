//! Giving a host thread a guest personality, checked as far as it can be checked without running any guest code.
//!
//! Everything that looks at a personality looks at it from the thread that owns it and while that thread is still alive,
//! since the personality is torn down with the thread and its guest memory may be gone by the time a joiner looks.  A
//! personality is a cpu whose vm is the VM attach was handed, whose RSP is non-zero, on a 16-byte boundary and has at
//! least 64 KB of readable and writable guest stack below it, with a store and load round trip at both ends of that span,
//! and whose gs_base is non-zero, on an 8-byte boundary and has eight readable thread-block slots behind it.  It is also
//! registered like any other guest thread, which is asserted through vm_thread_regs: the port of the host thread must
//! find a cpu, and the RSP that cpu reports must be the personality's.  That is the lookup JavaScriptCore's collector goes
//! through when it suspends a thread and reads its registers, so a personality missing from it is a thread the collector
//! cannot see.
//!
//! Asserted, in order.  Before any VM exists vm_process is null, and attaching to what it returns gives null on a thread
//! the test creates, which is the state in which the callback dispatcher still refuses.  thread_attach(null) gives null on
//! the main thread and on a created one, and leaves both without a cpu.  thread_detach on a thread that never attached,
//! twice in a row, leaves it without a cpu.  On a new thread vm_current_cpu is null before attach, attach gives a
//! personality, a second attach gives the same pointer, and vm_current_cpu gives it too; that first attach in the process
//! also retires plain memory mode, jit_plain_mem going from 1 to 0 and jit_ordered_required from 0 to 1, since a second
//! thread running guest code is a second observer of guest memory.  Eight threads released together all attach at once,
//! the way libdispatch's workers meet a callback, and are held until every one has attached so no personality can be torn
//! down and its memory handed to the next: their cpus must differ, their stack tops must be at least the 64 KB each was
//! checked to own apart, and their thread blocks at least their eight slots apart.  Detach on an attached thread leaves it
//! without a cpu and unregistered, a second detach changes nothing, and attaching again builds a personality that passes
//! every check above.  A thread detached before it ever attached still gets a working personality when it does attach.
//!
//! Exit runs last.  A thread that attaches and returns must not take the process with it, and once it has been joined its
//! port must no longer find a cpu.  Then a thousand threads attach and exit one after another, each unregistered once
//! joined, and a thread attaching after them must still get a personality and still be found by its port.  A thousand is
//! more than the 512 cpus the registry holds, so a teardown that leaked registry entries fails the last thread, and more
//! personalities of a megabyte than the 1 GB arena has room for once the loader's quarter is set aside, so a teardown that
//! never gave back its guest memory fails attach partway through.  The arena is smaller than the other harnesses' for that
//! reason alone.
//!
//! Nothing enters guest code, so a personality actually running a callback is the attach_* cases in
//! tests/run_native_tests.sh.  The map is the identity one native mode runs in, and jit_plain_mem starts at 1 because
//! that is what main sets before any guest code runs.  `harness = false`: the checks of the main thread need it.

mod common;

use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use ocerz::cpu::{Cpu, RSP};
use ocerz::mem::{addr_readable, ld, ocerz_addr_prot, ocerz_st};
use ocerz::vm::{Vm, thread_attach, thread_detach, vm_current_cpu, vm_process, vm_thread_regs};
use std::sync::{Arc, Barrier};

const ARENA: u64 = 1 << 30;
const STACK_SPAN: u64 = 0x10000;
const GUEST_PAGE: u64 = 0x1000;
const GS_SLOTS: u64 = 8;
const RACERS: usize = 8;
const CHURN: usize = 1000;
const PATTERN: u64 = 0x5a17_ac4e_d0c0_ffee;

static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());

fn vm() -> *mut Vm {
    VM.load(Relaxed)
}

fn attach(vm: *mut Vm) -> *mut Cpu {
    // SAFETY: null or the harness VM.
    unsafe { thread_attach(vm) }
}

#[derive(Clone, Copy, Default)]
struct Seen {
    cpu: usize,
    rsp: u64,
    gs: u64,
    port: u32,
    attached: bool,
}

fn own_port() -> u32 {
    // SAFETY: this thread.
    unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) }
}

/// -1 when the port finds no cpu, else whether that cpu's RSP is `rsp`.
fn registered_with_rsp(port: u32, rsp: u64) -> i32 {
    let mut gpr = [0u64; 16];
    let (mut rip, mut rflags) = (0, 0);
    // SAFETY: 16 words and two locals.
    if unsafe { vm_thread_regs(port, gpr.as_mut_ptr(), &mut rip, &mut rflags) } != 0 {
        return -1;
    }
    i32::from(gpr[RSP as usize] == rsp)
}

fn span_usable(hi: u64, span: u64, need_write: bool) -> bool {
    if hi < span {
        return false;
    }
    let mut off = 8;
    loop {
        off = off.min(span);
        let prot = ocerz_addr_prot(hi - off);
        if prot < 0 || prot & libc::PROT_READ == 0 || need_write && prot & libc::PROT_WRITE == 0 {
            return false;
        }
        if off == span {
            return true;
        }
        off += GUEST_PAGE;
    }
}

fn check_personality(at: &str, cpu: *mut Cpu) -> Seen {
    // SAFETY: the attached thread's own cpu.
    let Some(c) = (unsafe { cpu.as_ref() }) else {
        return Seen::default();
    };
    let (rsp, gs) = (c.gpr[RSP as usize], c.gs_base);
    let seen = Seen {
        cpu: cpu as usize,
        rsp,
        gs,
        port: own_port(),
        attached: true,
    };
    check!(
        c.vm == vm().cast(),
        "{at}: the personality's vm is not the VM attach was handed"
    );
    check!(
        rsp != 0,
        "{at}: the personality's RSP is zero, so it has no guest stack"
    );
    check!(rsp & 15 == 0, "{at}: RSP {rsp:#x} is not on a 16-byte boundary");
    let stack_ok = rsp != 0 && span_usable(rsp, STACK_SPAN, true);
    check!(
        stack_ok,
        "{at}: the guest stack below RSP {rsp:#x} is not all readable and writable"
    );
    if stack_ok {
        ocerz_st(rsp - 8, 8, PATTERN);
        ocerz_st(rsp - STACK_SPAN, 8, !PATTERN);
        check!(
            ld(rsp - 8, 8) == PATTERN && ld(rsp - STACK_SPAN, 8) == !PATTERN,
            "{at}: a value stored on the stack below {rsp:#x} did not read back"
        );
    }
    check!(gs != 0, "{at}: gs_base is zero, so it has no guest thread block");
    check!(gs & 7 == 0, "{at}: gs_base {gs:#x} is not on an 8-byte boundary");
    let gs_ok = gs != 0 && (0..GS_SLOTS).all(|i| addr_readable(gs + 8 * i) != 0 && addr_readable(gs + 8 * i + 7) != 0);
    check!(
        gs_ok,
        "{at}: the thread block at gs_base {gs:#x} is not readable guest memory"
    );
    let reg = registered_with_rsp(own_port(), rsp);
    check!(
        reg == 1,
        "{at}: the port's registered cpu gave {reg} (-1 none, 0 another RSP)"
    );
    seen
}

fn run_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(f).join().unwrap()
}

fn current_is_null() -> bool {
    vm_current_cpu().is_null()
}

fn test_before_vm() {
    check!(vm_process().is_null(), "vm_process before any VM was built");
    run_thread(|| {
        let cpu = attach(vm_process());
        check!(cpu.is_null(), "with no VM, attach on a new thread gave {cpu:p}");
        check!(current_is_null(), "a refused attach left the thread with a cpu");
    });
}

fn null_here(at: &'static str) {
    check!(current_is_null(), "{at}: a cpu before anything attached");
    let cpu = attach(core::ptr::null_mut());
    check!(cpu.is_null(), "{at}: thread_attach(null) gave {cpu:p}");
    check!(current_is_null(), "{at}: thread_attach(null) left a cpu");
}

fn stray_detach_here(at: &str) {
    thread_detach();
    check!(
        current_is_null(),
        "{at}: detaching a thread that never attached gave it a cpu"
    );
    thread_detach();
    check!(current_is_null(), "{at}: a second detach gave it a cpu");
}

fn test_single() {
    // SAFETY: the VM, between threads.
    let plain = || unsafe {
        (
            (*vm()).jit_plain_mem.load(Relaxed),
            (*vm()).jit_ordered_required.load(Relaxed),
        )
    };
    let before = plain();
    check!(
        before == (1, 0),
        "before the first attach {before:?}, want (1, 0), so the retire proves nothing"
    );
    let attached = run_thread(|| {
        check!(current_is_null(), "a new thread already has a cpu before attaching");
        let a = attach(vm());
        check!(!a.is_null(), "the first attach on a new thread gave null");
        if a.is_null() {
            return false;
        }
        let b = attach(vm());
        check!(a == b, "a second attach gave {b:p}, want {a:p}");
        check!(
            vm_current_cpu() == a,
            "after attach vm_current_cpu is not the personality"
        );
        check_personality("a new thread's first attach", a);
        true
    });
    let after = plain();
    check!(
        !attached || after == (0, 1),
        "after the first attach {after:?}, want (0, 1)"
    );
}

fn test_racers() {
    let go = Arc::new(Barrier::new(RACERS));
    let attached = Arc::new(Barrier::new(RACERS + 1));
    let release = Arc::new(Barrier::new(RACERS + 1));
    let (tx, rx) = std::sync::mpsc::channel();
    let threads: Vec<_> = (0..RACERS)
        .map(|i| {
            let (go, attached, release, tx) = (go.clone(), attached.clone(), release.clone(), tx.clone());
            std::thread::spawn(move || {
                go.wait();
                let cpu = attach(vm());
                check!(!cpu.is_null(), "a thread attaching alongside others got null");
                let mut seen = Seen::default();
                if !cpu.is_null() {
                    check!(
                        attach(vm()) == cpu && vm_current_cpu() == cpu,
                        "a thread that attached alongside others does not get its personality back"
                    );
                    seen = check_personality("a thread attaching alongside others", cpu);
                }
                tx.send((i, seen)).unwrap();
                attached.wait();
                release.wait();
            })
        })
        .collect();
    attached.wait();
    let mut seen = [Seen::default(); RACERS];
    for (i, s) in rx.try_iter() {
        seen[i] = s;
    }
    for i in 0..RACERS {
        for j in i + 1..RACERS {
            let (a, b) = (seen[i], seen[j]);
            if !a.attached || !b.attached {
                continue;
            }
            check!(a.cpu != b.cpu, "threads {i} and {j}, both alive, share a cpu");
            check!(
                a.rsp.abs_diff(b.rsp) >= STACK_SPAN,
                "threads {i} and {j}: stacks {:#x} {:#x}",
                a.rsp,
                b.rsp
            );
            check!(
                a.gs.abs_diff(b.gs) >= 8 * GS_SLOTS,
                "threads {i} and {j}: thread blocks overlap"
            );
        }
    }
    release.wait();
    threads.into_iter().for_each(|t| t.join().unwrap());
}

fn test_detach() {
    run_thread(|| {
        let port = own_port();
        let a = attach(vm());
        check!(!a.is_null(), "attach before detach gave null");
        if a.is_null() {
            return;
        }
        check_personality("before detach", a);
        thread_detach();
        check!(current_is_null(), "after detach there is still a cpu");
        check!(
            registered_with_rsp(port, 0) < 0,
            "after detach the port {port:#x} still finds a cpu"
        );
        thread_detach();
        check!(current_is_null(), "a second detach gave the thread a cpu");
        let b = attach(vm());
        check!(!b.is_null(), "attaching again after detach gave null");
        if b.is_null() {
            return;
        }
        check!(vm_current_cpu() == b, "after attaching again vm_current_cpu differs");
        check!(
            attach(vm()) == b,
            "a second attach after re-attaching did not give it back"
        );
        check_personality("attached again after detach", b);
        thread_detach();
        check!(current_is_null(), "detaching the second personality left a cpu");
    });
    run_thread(|| {
        stray_detach_here("a created thread detached before it attached");
        let cpu = attach(vm());
        check!(!cpu.is_null(), "attach after a stray detach gave null");
        check!(
            cpu.is_null() || vm_current_cpu() == cpu,
            "attach after a stray detach: vm_current_cpu differs"
        );
        check_personality("attach after a stray detach", cpu);
    });
}

fn exit_thread() -> (u32, bool) {
    (own_port(), !attach(vm()).is_null())
}

fn test_exit() {
    let (port, attached) = run_thread(exit_thread);
    check!(attached, "attach on a thread about to exit gave null");
    check!(
        !attached || registered_with_rsp(port, 0) < 0,
        "a joined thread's port {port:#x} still finds a cpu"
    );

    let (mut refused, mut first_refused, mut lingering) = (0, None, 0);
    for i in 0..CHURN {
        let (port, attached) = run_thread(exit_thread);
        if !attached {
            first_refused.get_or_insert(i);
            refused += 1;
        } else if registered_with_rsp(port, 0) >= 0 {
            lingering += 1;
        }
    }
    check!(
        refused == 0,
        "{refused} of {CHURN} exiting threads got null, the first at {first_refused:?}"
    );
    check!(
        lingering == 0,
        "{lingering} of {CHURN} joined threads were still registered"
    );
    run_thread(|| {
        let cpu = attach(vm());
        check!(!cpu.is_null(), "after {CHURN} threads exited, attach gave null");
        if !cpu.is_null() {
            check_personality("a thread attaching after a thousand exited", cpu);
        }
    });
}

fn main() {
    common::require_no_arm_exec();
    test_before_vm();
    assert_eq!(
        ocerz::mem::mem_init_identity(ARENA),
        ocerz::types::OK,
        "identity mem init"
    );
    let vm_box = common::new_vm();
    vm_box.jit_plain_mem.store(1, Relaxed);
    VM.store(Box::into_raw(vm_box), Relaxed);

    null_here("the test's main thread");
    run_thread(|| null_here("a thread the test created"));
    stray_detach_here("the test's main thread, which never attached");
    run_thread(|| stray_detach_here("a created thread that never attached"));
    test_single();
    test_racers();
    test_detach();
    test_exit();
    common::report("attach");
}
