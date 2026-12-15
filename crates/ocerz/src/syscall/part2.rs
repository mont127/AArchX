//! Lines 4735-9327 of the C file `src/syscall.c`, part 2 of 2 of [`super`].
//!
//! Items here are visible to the other parts through `super::*`.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cpu::Cpu;
use crate::cpu::CpuSysring;
use crate::vm::Vm;
use core::sync::atomic::Ordering;

/// Port of C `deliver_async_signals` (src/syscall.c:4735): host signals taken for the guest made pending, then
/// every pending unmasked signal delivered; the number delivered.
///
/// # Safety
///
/// `cpu` valid; `vm` null or valid.
pub(super) unsafe fn deliver_async_signals(vm: *mut Vm, cpu: *mut Cpu, taken: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let pending = atomic_u64(&raw mut (*cpu).sig_pending);
        if taken >> 1 != 0 {
            pending.fetch_or(u64::from(taken >> 1), Ordering::SeqCst);
        }
        let mut n = 0;
        while pending.load(Ordering::SeqCst) & !(*cpu).sig_mask != 0 {
            let s = (pending.load(Ordering::SeqCst) & !(*cpu).sig_mask).trailing_zeros() as i32 + 1;
            pending.fetch_and(!(1u64 << (s - 1)), Ordering::SeqCst);
            G_OCERZ_DELIVER_SRC.set(1);
            let c = &mut *cpu;
            if env_set!(c"OCERZ_ASIGLOG") {
                diag!(
                    "ocerz: ASYNCSIG[{}] cpu#{} sig={} rip={} ic={}\n",
                    libc::getpid(),
                    c.cpu_number as u32,
                    s,
                    Hx(c.rip),
                    Hx(if vm.is_null() { 0 } else { (*vm).insn_count })
                );
            }
            let i = (c.sysring_n % 24) as usize;
            c.sysring_n = c.sysring_n.wrapping_add(1);
            let e = &mut c.sysring[i];
            e.t = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
            e.num = -s;
            e.a0 = c.rip;
            e.a1 = c.sig_mask;
            e.a2 = u64::from(c.in_sighandler);
            e.ret = 0;
            e.peek = 0;
            e.peek2 = 0;
            e.peek3 = 0;
            e.peek4 = 0;
            let e: *const CpuSysring = e;
            bigring_push(cpu, e);
            if ocerz_signal_deliver(cpu, s, 0, 0, 0) != 0 {
                n += 1;
                let c = &mut *cpu;
                c.sig_delivered[s as usize] += 1;
                c.in_sighandler += 1;
                if env_set!(c"OCERZ_SIGCTXLOG") {
                    diag!(
                        "ocerz: SIGENTER[{}] cpu#{} sig={} depth={} handler-rip={} rsp={}\n",
                        libc::getpid(),
                        c.cpu_number as u32,
                        s,
                        c.in_sighandler,
                        Hx(c.rip),
                        Hx(c.gpr[crate::cpu::RSP as usize])
                    );
                }
            }
        }
        n
    }
}

/// Port of C `guest_signal_ready` (src/syscall.c:4774).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn guest_signal_ready(cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        i32::from(
            crate::vm::ocerz_peek_pending_async_sig() & async_accept((*cpu).sig_mask) != 0
                || atomic_u64(&raw mut (*cpu).sig_pending).load(Ordering::SeqCst) & !(*cpu).sig_mask != 0,
        )
    }
}

/// Port of C `ocerz_signal_before_syscall` (src/syscall.c:4780): a signal ready before a system call is
/// delivered as if it arrived just before the syscall instruction; 1 when one was.
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn signal_before_syscall(cpu: *mut Cpu, insn_rip: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if guest_signal_ready(cpu) == 0 {
            return 0;
        }
        let resume = (*cpu).rip;
        (*cpu).rip = insn_rip;
        let taken = crate::vm::take_pending_async_sig_mask(async_accept((*cpu).sig_mask));
        if deliver_async_signals((*cpu).vm, cpu, taken) != 0 {
            return 1;
        }
        (*cpu).rip = resume;
    }
    0
}

/// Port of C `sys_sigreturn` (src/syscall.c:4792): the state a handler's frame holds put back.
///
/// # Safety
///
/// `cpu` valid.
#[allow(clippy::too_many_lines)]
pub(super) unsafe fn sys_sigreturn(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    use crate::cpu::{R8, R9, R10, R11, R12, R13, R14, R15, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
    use crate::mem::{ld, ld128, ocerz_st as st};
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let uc = a[0];
        let how = a[1] as u32 as u64;
        if how == UC_SET_ALT_STACK || how == UC_RESET_ALT_STACK {
            c.sig_on_stack = u32::from(how == UC_SET_ALT_STACK) as _;
            ret_ok(cpu, 0);
            return crate::interp::STEP_OK as i32;
        }
        if uc == 0 {
            ret_err(cpu, libc::EINVAL as u64);
            return crate::interp::STEP_OK as i32;
        }
        let mc = ld(uc + 48, 8);
        if mc == 0 {
            ret_err(cpu, libc::EINVAL as u64);
            return crate::interp::STEP_OK as i32;
        }
        if c.in_sighandler != 0 {
            c.in_sighandler -= 1;
        }
        if env_set!(c"OCERZ_SIGCTXLOG") {
            diag!(
                "ocerz: SIGRET[{}] cpu#{} depth={} -> rip={} rsp={} mask={}\n",
                libc::getpid(),
                c.cpu_number as u32,
                c.in_sighandler,
                Hx(ld(mc + 144, 8)),
                Hx(ld(mc + 72, 8)),
                Hx(ld(uc + 4, 4))
            );
        }
        let mcsize = ld(uc + 40, 8);
        let full = mcsize >= MCTX_FULL_SIZE;
        let fpoff = if full { MCTX_FULL_FP_OFF } else { MCTX_FP_OFF };
        for (k, r) in [RAX, RBX, RCX, RDX, RDI, RSI, RBP, RSP, R8, R9, R10, R11, R12, R13, R14, R15].into_iter().enumerate() {
            c.gpr[r as usize] = ld(mc + 16 + 8 * k as u64, 8);
        }
        c.rip = ld(mc + 144, 8);
        c.rflags = ld(mc + 152, 8) | 0x2;
        for i in 0..16 {
            c.xmm.0[i] = ld128(mc + fpoff + FP_XMM_OFF + i as u64 * 16);
        }
        if mcsize >= MCTX_SIZE {
            for i in 0..16 {
                c.ymmh.0[i] = ld128(mc + fpoff + FP_YMMH_OFF + i as u64 * 16);
            }
            c.ymmh_all_zero = 0;
        }
        c.mxcsr = ld(mc + fpoff + FP_MXCSR_OFF, 4) as u32;
        crate::cpu::apply_mxcsr_round(c.mxcsr);
        let before = c.sig_mask;
        c.sig_mask = ld(uc + 4, 4) as u32 as u64;
        sigmask_trace(cpu, c"SIGRETURN".as_ptr(), before, (*cpu).sig_mask);
        let c = &mut *cpu;
        let cs_ = ld(mc + 160, 8) as u32;
        if cs_ != 0 {
            c.cs_sel = cs_ as u16;
            c.seg_sel[crate::decode::SREG_CS as usize] = cs_ as u16;
            c.mode32 = u8::from(ldt_is_long(cs_) == 0 && ldt_is_big(cs_) != 0);
            if c.mode32 != 0 {
                c.rip = u64::from(c.rip as u32);
            }
        }
        let restore_segbases = ld(uc + 72, 8) == UCTX_SEGBASE_COOKIE;
        if restore_segbases {
            c.fs_base = ld(uc + 64, 8);
            st(uc + 72, 8, 0);
        }
        if getenv_set(c"OCERZ_GSTRACE") {
            diag!(
                "ocerz: GS sigreturn[{}] cpu#{} gs {} rip={}{}\n",
                libc::getpid(),
                c.cpu_number as u32,
                Hx(c.gs_base),
                Hx(c.rip),
                if restore_segbases { " (restored)" } else { " (unchanged)" }
            );
        }
        c.sig_on_stack = u32::from(ld(uc, 4) as u32 != 0) as _;
    }
    crate::interp::STEP_OK as i32
}

/// C `static const uint8_t native_sigtramp_code[]` (src/syscall.c:4880): the native-mode signal trampoline:
/// calls the handler with the x86-64 convention, then sigreturn(uc, UC_FLAVOR).
pub(super) static NATIVE_SIGTRAMP_CODE: [u8; 47] = [
    0x55, 0x48, 0x89, 0xe5, 0x48, 0x83, 0xe4, 0xf0, 0x48, 0x89, 0xf8, 0x4c, 0x89, 0xc3, 0x4d, 0x89, 0xcc, 0x89, 0xd7,
    0x48, 0x89, 0xce, 0x4c, 0x89, 0xc2, 0xff, 0xd0, 0x48, 0x89, 0xdf, 0xbe, 0x1e, 0x00, 0x00, 0x00, 0x4c, 0x89, 0xe2,
    0xb8, 0xb8, 0x00, 0x00, 0x02, 0x0f, 0x05, 0x0f, 0x0b,
];

/// C `static uint64_t g_native_sigtramp` (src/syscall.c:4887).
pub(super) static G_NATIVE_SIGTRAMP: AtomicU64 = AtomicU64::new(0);

/// C `static pthread_mutex_t g_native_sigtramp_lock` (src/syscall.c:4888).
pub(super) static G_NATIVE_SIGTRAMP_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `ocerz_native_sigtramp` (src/syscall.c:4890): the guest page holding the native signal trampoline,
/// made once; 0 when it could not be.
///
/// # Safety
///
/// Maps guest memory.
pub unsafe fn native_sigtramp(_vm: *mut Vm) -> u64 {
    use crate::mem::GUEST_PAGE_SIZE as PS;
    let tramp = G_NATIVE_SIGTRAMP.load(Ordering::Acquire);
    if tramp != 0 {
        return tramp;
    }
    let _g = locked(&G_NATIVE_SIGTRAMP_LOCK);
    let mut tramp = G_NATIVE_SIGTRAMP.load(Ordering::Acquire);
    if tramp == 0 {
        let page = crate::mem::ocerz_map_anywhere(PS, libc::PROT_READ | libc::PROT_WRITE);
        if page != 0 {
            // SAFETY: the new page.
            unsafe {
                let h = crate::mem::ocerz_g2h(page).cast::<u8>();
                core::ptr::write_bytes(h, 0xcc, PS as usize);
                core::ptr::copy_nonoverlapping(NATIVE_SIGTRAMP_CODE.as_ptr(), h, NATIVE_SIGTRAMP_CODE.len());
            }
            if crate::mem::protect(page, PS, libc::PROT_READ | libc::PROT_EXEC) == crate::types::OK {
                tramp = page;
                G_NATIVE_SIGTRAMP.store(tramp, Ordering::Release);
            } else {
                crate::mem::unmap(page, PS);
            }
        }
        if tramp == 0 {
            diag!(
                "ocerz: syscall: no read-only guest page could be set up for the native signal trampoline, so no \
                 signal handler can be installed\n"
            );
        }
    }
    tramp
}

/// Port of C `native_sig_settable` (src/syscall.c:4922).
pub(super) fn native_sig_settable(sig: i32) -> i32 {
    i32::from(sig > 0 && (sig as u64) < DARWIN_NSIG && sig != libc::SIGKILL && sig != libc::SIGSTOP)
}

/// Port of C `native_sigaction` (src/syscall.c:4927); 0 or an errno.
///
/// # Safety
///
/// `nsa` null or valid; `old_handler` null or writable.
pub(super) unsafe fn native_sigaction(vm: *mut Vm, sig: i32, nsa: *const GuestSigact, oact: u64, old_handler: *mut u64) -> i32 {
    // SAFETY: per the contract; `sig` was checked settable.
    unsafe {
        let mut tramp = 0;
        if !nsa.is_null() {
            tramp = native_sigtramp(vm);
            if tramp == 0 {
                return libc::ENOMEM;
            }
        }
        let cur = &raw const (*GUEST_SIGACT.get())[sig as usize];
        if oact != 0 {
            guest_sigact_store_user(oact, cur);
        }
        if !old_handler.is_null() {
            *old_handler = (*cur).handler;
        }
        if !nsa.is_null() {
            guest_sigact_install(sig, (*nsa).handler, tramp, (*nsa).mask as u32, (*nsa).flags);
        }
    }
    0
}

/// Port of C `ocerz_guest_sigaction_user` (src/syscall.c:4942).
///
/// # Safety
///
/// `vm` valid.
pub unsafe fn guest_sigaction_user(vm: *mut Vm, _cpu: *mut Cpu, sig: i32, act: u64, oact: u64) -> i32 {
    use crate::mem::ld;
    if native_sig_settable(sig) == 0 {
        return libc::EINVAL;
    }
    let mut nsa = GuestSigact { handler: 0, tramp: 0, mask: 0, flags: 0 };
    if act != 0 {
        nsa.handler = ld(act, 8);
        nsa.mask = ld(act + 8, 4) as u32 as u64;
        nsa.flags = ld(act + 12, 4) as u32;
    }
    // SAFETY: per the contract.
    unsafe { native_sigaction(vm, sig, if act != 0 { &raw const nsa } else { core::ptr::null() }, oact, core::ptr::null_mut()) }
}

/// Port of C `ocerz_guest_signal` (src/syscall.c:4956).
///
/// # Safety
///
/// `vm` valid; `old_handler` null or writable.
pub unsafe fn guest_signal(vm: *mut Vm, _cpu: *mut Cpu, sig: i32, handler: u64, old_handler: *mut u64) -> i32 {
    if native_sig_settable(sig) == 0 {
        return libc::EINVAL;
    }
    let nsa = GuestSigact { handler, tramp: 0, mask: 0, flags: DARWIN_SA_RESTART as u32 };
    // SAFETY: per the contract.
    unsafe { native_sigaction(vm, sig, &raw const nsa, 0, old_handler) }
}

/// Port of C `ocerz_guest_sigprocmask` (src/syscall.c:4965).
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_sigprocmask(_vm: *mut Vm, cpu: *mut Cpu, how: i32, set: u64, oset: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe { guest_sigmask_apply(cpu, how, set, oset) };
    0
}

/// Port of C `ocerz_guest_sigaltstack` (src/syscall.c:4972).
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_sigaltstack(_vm: *mut Vm, cpu: *mut Cpu, ss: u64, oss: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe { guest_sigaltstack_apply(cpu, ss, oss) }
}

/// Port of C `ocerz_guest_altstack_flags` (src/syscall.c:4977).
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_altstack_flags(cpu: *const Cpu) -> u32 {
    // SAFETY: per the contract.
    unsafe { guest_altstack_flags_local(cpu) }
}

/// Port of C `ocerz_guest_set_onstack` (src/syscall.c:4982).
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_set_onstack(cpu: *mut Cpu, on: i32) {
    // SAFETY: per the contract.
    unsafe { (*cpu).sig_on_stack = u32::from(on != 0) as _ };
}

/// Port of C `native_kill_host` (src/syscall.c:4987): pthread_kill by port; 0 or an errno.
pub(super) fn native_kill_host(port: u32, sig: i32) -> i32 {
    let a = [u64::from(port), sig as u64, 0, 0, 0, 0, 0, 0];
    let mut err = 0;
    // SAFETY: the raw syscall with a scalar argument vector.
    let r = unsafe { crate::sys_raw::host_syscall(328, &a, core::ptr::null_mut(), &raw mut err) };
    if err != 0 { r as i32 } else { 0 }
}

/// Port of C `ocerz_guest_raise` (src/syscall.c:4992).
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_raise(_vm: *mut Vm, cpu: *mut Cpu, sig: i32) -> i32 {
    if sig < 0 || sig as u64 >= DARWIN_NSIG {
        return libc::EINVAL;
    }
    if sig == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        if sig == 6 {
            guest_abort_note(cpu);
        }
        if guest_selfkill_routed() != 0 && guest_self_signal(cpu, sig, 1) != GUEST_SELFSIG_HOST as i32 {
            return 0;
        }
        native_kill_host(libc::pthread_mach_thread_np(libc::pthread_self()), sig)
    }
}

/// Port of C `ocerz_guest_kill_self` (src/syscall.c:5011): kill aimed at this process.  A signal the guest
/// catches or blocks is taken as raise takes it, and one that reaches the host, ignored or left to its default
/// action, is sent to the process as the guest asked rather than to the calling thread, because only a
/// process-directed signal is seen by a kqueue EVFILT_SIGNAL, which is what a dispatch signal source watches.
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_kill_self(_vm: *mut Vm, cpu: *mut Cpu, sig: i32) -> i32 {
    if sig < 0 || sig as u64 >= DARWIN_NSIG {
        return libc::EINVAL;
    }
    if sig == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        if sig == 6 {
            guest_abort_note(cpu);
        }
        if guest_selfkill_routed() != 0 && guest_self_signal(cpu, sig, 1) != GUEST_SELFSIG_HOST as i32 {
            return 0;
        }
        if libc::kill(libc::getpid(), sig) == 0 { 0 } else { errno() }
    }
}

/// Port of C `ocerz_guest_pthread_kill` (src/syscall.c:5025).
///
/// # Safety
///
/// `cpu` valid; `thread` null or a live pthread.
pub unsafe fn guest_pthread_kill(vm: *mut Vm, cpu: *mut Cpu, thread: u64, sig: i32) -> i32 {
    if sig < 0 || sig as u64 > DARWIN_NSIG {
        return libc::EINVAL;
    }
    let target = thread as usize as libc::pthread_t;
    // SAFETY: per the contract.
    unsafe {
        if thread != 0 && libc::pthread_equal(target, libc::pthread_self()) != 0 {
            return guest_raise(vm, cpu, sig);
        }
        let port = if thread != 0 { libc::pthread_mach_thread_np(target) } else { 0 };
        let mut gpr = [0u64; 16];
        let (mut rip, mut rflags) = (0u64, 0u64);
        if port == 0 || crate::vm::vm_thread_regs(port, gpr.as_mut_ptr(), &raw mut rip, &raw mut rflags) != 0 {
            return libc::ESRCH;
        }
        if sig as u64 == DARWIN_NSIG {
            return libc::EINVAL;
        }
        if sig == 0 {
            return 0;
        }
        if sig == 6 {
            guest_abort_note(cpu);
        }
        native_kill_host(port, sig)
    }
}

/// Port of C `ocerz_guest_deliver_pending` (src/syscall.c:5047).
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_deliver_pending(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if guest_signal_ready(cpu) == 0 {
            return 0;
        }
        let taken = crate::vm::take_pending_async_sig_mask(async_accept((*cpu).sig_mask));
        i32::from(deliver_async_signals(vm, cpu, taken) > 0)
    }
}

/// Port of C `sys_sigpending` (src/syscall.c:5054).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_sigpending(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if a[0] != 0 {
            crate::mem::ocerz_st(a[0], 4, u64::from((*cpu).sig_pending as u32));
        }
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `disarm_guest_buffer` (src/syscall.c:5064): a buffer the kernel will write is taken out of the
/// write-watch, so the kernel does not fail with EFAULT on an armed page.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn disarm_guest_buffer(cpu: *mut Cpu, gaddr: u64, len: u64) {
    if gaddr == 0 || len == 0 || crate::mem::mem_armed_any() == 0 {
        return;
    }
    let mut pages = [0u64; 64];
    // SAFETY: per the contract; `pages` holds 64.
    unsafe {
        loop {
            let n = crate::mem::mem_disarm_range(gaddr, gaddr + len, pages.as_mut_ptr(), 64);
            if n <= 0 {
                break;
            }
            for p in &pages[..n as usize] {
                crate::jit::jit_invalidate_range((*cpu).vm, *p, crate::mem::HOST_PAGE_SIZE);
            }
            if env_set!(c"OCERZ_CACHEPATCHLOG") {
                diag!(
                    "ocerz: ARMBUF[{}] gaddr={} len={} pages={} rip={}\n",
                    libc::getpid(),
                    Hx(gaddr),
                    Hx(len),
                    n,
                    Hx((*cpu).rip)
                );
            }
            if n < 64 {
                break;
            }
        }
    }
}

/// Port of C `disarm_guest_iov` (src/syscall.c:5079).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn disarm_guest_iov(cpu: *mut Cpu, giov: u64, cnt: u64) {
    if giov == 0 || crate::mem::mem_armed_any() == 0 {
        return;
    }
    for k in 0..cnt.min(1024) {
        if crate::mem::addr_readable(giov + k * 16 + 15) == 0 {
            break;
        }
        // SAFETY: per the contract.
        unsafe { disarm_guest_buffer(cpu, crate::mem::ld(giov + k * 16, 8), crate::mem::ld(giov + k * 16 + 8, 8)) };
    }
}

/// Port of C `efault_disarm_retry` (src/syscall.c:5091): after an EFAULT, every armed page disarmed; 1 when
/// there was any, so the call is worth retrying.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn efault_disarm_retry(cpu: *mut Cpu, num: i32) -> i32 {
    let mut pages = [0u64; 64];
    let mut any = false;
    // SAFETY: per the contract.
    unsafe {
        loop {
            let n = crate::mem::mem_disarm_all(pages.as_mut_ptr(), 64);
            if n <= 0 {
                break;
            }
            for p in &pages[..n as usize] {
                crate::jit::jit_invalidate_range((*cpu).vm, *p, crate::mem::HOST_PAGE_SIZE);
            }
            any = true;
        }
        if any && env_set!(c"OCERZ_CACHEPATCHLOG") {
            diag!("ocerz: ARMRETRY[{}] num={} rip={}\n", libc::getpid(), num, Hx((*cpu).rip));
        }
    }
    i32::from(any)
}

/// Port of C `unstick_kickable` (src/syscall.c:5107): the blocking calls the unstick thread may interrupt.
pub(super) fn unstick_kickable(num: i32) -> i32 {
    i32::from(
        (297..=309).contains(&num) || matches!(num, 312 | 334 | 423 | 363 | 369 | 374 | 375 | 368 | 515 | 544),
    )
}

/// Port of C `semwait_kick_retry` (src/syscall.c:5116): a semaphore wait the unstick thread interrupted is
/// restarted with what is left of its timeout, unless the interruption was for the guest.
///
/// # Safety
///
/// `cpu` valid; `a` holds 8; `ret2` and `err` writable.
pub(super) unsafe fn semwait_kick_retry(cpu: *mut Cpu, num: i32, a: *mut u64, ret2: *mut u64, err: *mut i32, t0: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let a = &mut *a.cast::<[u64; 8]>();
        let mut r = libc::EINTR as u64;
        let total = (a[4] as i64).wrapping_mul(1_000_000_000) + i64::from(a[5] as i32);
        let c = cpu;
        while *err != 0
            && r == libc::EINTR as u64
            && (*c).sig_pending & !(*c).sig_mask == 0
            && crate::vm::ocerz_peek_pending_async_sig() == 0
            && atomic_i32(&raw mut (*c).suspend_count).load(Ordering::Acquire) == 0
            && (*c).interrupt == 0
            && (*(*c).vm).exited == 0
        {
            if a[3] != 0 {
                let left = total - (crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) - t0) as i64;
                if left <= 0 {
                    return libc::ETIMEDOUT as u64;
                }
                a[4] = (left / 1_000_000_000) as u64;
                a[5] = (left % 1_000_000_000) as u64;
            }
            (*c).block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
            r = crate::sys_raw::host_syscall(i64::from(num), a, ret2, err);
        }
        r
    }
}

/// Port of C `forward_with_scratch` (src/syscall.c:5136): a call whose arguments were already made host
/// pointers, forwarded with one retry after an EFAULT on an armed page; 0 or the errno.
///
/// # Safety
///
/// `cpu` valid; `a` holds 8.
pub(super) unsafe fn forward_with_scratch(cpu: *mut Cpu, num: i32, a: *mut u64, dual_ret: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let a = &*a.cast::<[u64; 8]>();
        let (mut err, mut ret2) = (0i32, 0u64);
        (*cpu).block_nokick = 1;
        (*cpu).block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let mut r = crate::sys_raw::host_syscall(i64::from(num), a, &raw mut ret2, &raw mut err);
        if err != 0 && r == libc::EFAULT as u64 && efault_disarm_retry(cpu, num) != 0 {
            r = crate::sys_raw::host_syscall(i64::from(num), a, &raw mut ret2, &raw mut err);
        }
        (*cpu).block_since_ns = 0;
        (*cpu).block_nokick = 0;
        if err != 0 {
            ret_err(cpu, r);
        } else if dual_ret != 0 {
            ret_ok2(cpu, r, ret2);
        } else {
            ret_ok(cpu, r);
        }
        if err != 0 { r as i32 } else { 0 }
    }
}

/// Port of C `sys_iov` (src/syscall.c:5158): readv/writev.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_iov(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8], num: i32) -> i32 {
    let mut scratch = iov_scratch(a[1], a[2]);
    let mut fa = [a[0], scratch.as_mut_ptr() as u64, a[2], 0, 0, 0, 0, 0];
    // SAFETY: per the contract.
    unsafe { forward_with_scratch(cpu, num, fa.as_mut_ptr(), 0) };
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_preadv_pwritev` (src/syscall.c:5175).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_preadv_pwritev(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8], num: i32) -> i32 {
    let mut scratch = iov_scratch(a[1], a[2]);
    let mut fa = [a[0], scratch.as_mut_ptr() as u64, a[2], a[3], 0, 0, 0, 0];
    // SAFETY: per the contract.
    unsafe { forward_with_scratch(cpu, num, fa.as_mut_ptr(), 0) };
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_preadv` (src/syscall.c:5190).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_preadv(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_preadv_pwritev(vm, cpu, a, 540) }
}

/// Port of C `sys_pwritev` (src/syscall.c:5191).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_pwritev(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_preadv_pwritev(vm, cpu, a, 541) }
}

/// Port of C `sys_preadv_nc` (src/syscall.c:5192).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_preadv_nc(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_preadv_pwritev(vm, cpu, a, 542) }
}

/// Port of C `sys_pwritev_nc` (src/syscall.c:5193).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_pwritev_nc(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_preadv_pwritev(vm, cpu, a, 543) }
}

/// C `GUEST_WAITERS` (src/syscall.c:5192).
pub(super) const GUEST_WAITERS: u64 = 64u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:5193:8)` (syscall.c:5193).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GGuestWaitersT {
    pub cpu: *mut Cpu,
    pub accept: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GGuestWaitersT, cpu) == 0);
    assert!(core::mem::offset_of!(GGuestWaitersT, accept) == 8);
    assert!(core::mem::size_of::<GGuestWaitersT>() == 16);
    assert!(core::mem::align_of::<GGuestWaitersT>() == 8);
};

impl Default for GGuestWaitersT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:5193:8)[64] g_guest_waiters` (src/syscall.c:5196).
pub(super) static G_GUEST_WAITERS: crate::util::RacyCell<[GGuestWaitersT; 64]> =
    // SAFETY: all-zero bytes are a valid `[GGuestWaitersT; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_guest_waiters_lock` (src/syscall.c:5197).
pub(super) static G_GUEST_WAITERS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `guest_waiter` (src/syscall.c:5199): the signals a thread waiting in sigsuspend, pause or sigwait
/// takes, recorded (0 removes it), so that a signal the process sends itself goes to one of them, as the kernel
/// gives a process-directed signal to a thread waiting for it.
///
/// # Safety
///
/// `cpu` is the caller's own.
pub(super) unsafe fn guest_waiter(cpu: *mut Cpu, accept: u64) {
    let _g = locked(&G_GUEST_WAITERS_LOCK);
    // SAFETY: the table is guarded by the lock just taken.
    let w = unsafe { &mut *G_GUEST_WAITERS.get() };
    let mut free_at = None;
    for slot in w.iter_mut() {
        if slot.cpu == cpu {
            slot.accept = accept;
            if accept == 0 {
                slot.cpu = core::ptr::null_mut();
            }
            return;
        }
        if free_at.is_none() && slot.cpu.is_null() {
            free_at = Some(slot as *mut GGuestWaitersT);
        }
    }
    if accept != 0
        && let Some(s) = free_at
    {
        // SAFETY: a slot of the guarded table.
        unsafe {
            (*s).cpu = cpu;
            (*s).accept = accept;
        }
    }
}

/// Port of C `ocerz_guest_post_to_waiter` (src/syscall.c:5222): 1 when a waiting thread took `sig`.
pub fn guest_post_to_waiter(sig: i32) -> i32 {
    if sig <= 0 || sig > 64 {
        return 0;
    }
    let bit = 1u64 << (sig - 1);
    let _g = locked(&G_GUEST_WAITERS_LOCK);
    // SAFETY: the table is guarded by the lock just taken; a recorded cpu stays live while it waits.
    unsafe {
        for slot in (*G_GUEST_WAITERS.get()).iter() {
            if !slot.cpu.is_null() && slot.accept & bit != 0 {
                atomic_u64(&raw mut (*slot.cpu).sig_pending).fetch_or(bit, Ordering::SeqCst);
                return 1;
            }
        }
    }
    0
}

/// Port of C `guest_suspend_wait` (src/syscall.c:5240): sigsuspend for native mode; the signal caught, or 0.
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn guest_suspend_wait(vm: *mut Vm, cpu: *mut Cpu, suspend: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let saved = (*cpu).sig_mask;
        guest_waiter(cpu, !suspend & 0xffff_ffff);
        (*cpu).sig_mask = suspend;
        (*cpu).block_nokick = 1;
        (*cpu).block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let caught = suspend_loop(vm, cpu, suspend);
        guest_waiter(cpu, 0);
        (*cpu).block_since_ns = 0;
        (*cpu).block_nokick = 0;
        (*cpu).sig_mask = saved;
        if caught != 0 {
            atomic_u64(&raw mut (*cpu).sig_pending).fetch_and(!(1u64 << (caught - 1)), Ordering::SeqCst);
        }
        caught
    }
}

/// Port of C `ocerz_guest_sigsuspend` (src/syscall.c:5269).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub unsafe fn guest_sigsuspend(vm: *mut Vm, cpu: *mut Cpu, mask: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe { guest_suspend_wait(vm, cpu, if mask == u64::MAX { (*cpu).sig_mask } else { u64::from(mask as u32) }) }
}

/// Port of C `ocerz_guest_deliver_now` (src/syscall.c:5274).
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_deliver_now(cpu: *mut Cpu, sig: i32) {
    G_OCERZ_DELIVER_SRC.set(1);
    // SAFETY: per the contract.
    unsafe { ocerz_signal_deliver(cpu, sig, 0, 0, 0) };
}

/// Port of C `ocerz_guest_sigpending` (src/syscall.c:5280).
///
/// # Safety
///
/// `cpu` valid.
pub unsafe fn guest_sigpending(cpu: *mut Cpu) -> u32 {
    // SAFETY: per the contract.
    unsafe { atomic_u64(&raw mut (*cpu).sig_pending).load(Ordering::SeqCst) as u32 }
}

/// Port of C `ocerz_guest_sigwait` (src/syscall.c:5285).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub unsafe fn guest_sigwait(vm: *mut Vm, cpu: *mut Cpu, want: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        guest_waiter(cpu, u64::from(want));
        (*cpu).block_nokick = 1;
        (*cpu).block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let got = sigwait_loop(vm, cpu, want);
        guest_waiter(cpu, 0);
        (*cpu).block_since_ns = 0;
        (*cpu).block_nokick = 0;
        got
    }
}

/// Port of C `sys_sigsuspend` (src/syscall.c:5311).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn sys_sigsuspend(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let saved = (*cpu).sig_mask;
        let suspend = u64::from(a[0] as u32);
        (*cpu).sig_mask = suspend;
        (*cpu).block_nokick = 1;
        (*cpu).block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let caught = suspend_loop(vm, cpu, suspend);
        (*cpu).block_since_ns = 0;
        (*cpu).block_nokick = 0;
        (*cpu).sig_mask = saved;
        ret_err(cpu, 4);
        if caught != 0 {
            atomic_u64(&raw mut (*cpu).sig_pending).fetch_and(!(1u64 << (caught - 1)), Ordering::SeqCst);
            G_OCERZ_DELIVER_SRC.set(1);
            ocerz_signal_deliver(cpu, caught, 0, 0, 0);
        }
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_sigwait` (src/syscall.c:5346).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn sys_sigwait(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let (setp, sigp) = (a[0], a[1]);
    let want = if setp != 0 { crate::mem::ld(setp, 4) as u32 } else { 0 };
    // SAFETY: per the contract.
    unsafe {
        (*cpu).block_nokick = 1;
        (*cpu).block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let got = sigwait_loop(vm, cpu, want);
        (*cpu).block_since_ns = 0;
        (*cpu).block_nokick = 0;
        if got == 0 {
            ret_err(cpu, 4);
            return crate::interp::STEP_OK as i32;
        }
        if sigp != 0 {
            crate::mem::ocerz_st(sigp, 4, got as u64);
        }
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_identity_only` (src/syscall.c:5378): a call forwarded only when guest and host addresses are
/// the same, its pointer arguments (`mask`) made host pointers.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_identity_only(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8], num: i32, mask: u8) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if crate::mem::GUEST_BASE.load(Ordering::Relaxed) != 0 {
            ret_err(cpu, libc::ENOSYS as u64);
            return crate::interp::STEP_OK as i32;
        }
        let mut fa = *a;
        for (i, v) in fa.iter_mut().enumerate() {
            if mask & (1 << i) != 0 && *v != 0 {
                *v = g2h_u64(*v);
            }
        }
        forward_with_scratch(cpu, num, fa.as_mut_ptr(), 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_connectx` (src/syscall.c:5391).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_connectx(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_identity_only(vm, cpu, a, 447, 0x00) }
}

/// Port of C `sys_sendfile` (src/syscall.c:5392).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_sendfile(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_identity_only(vm, cpu, a, 337, 0x18) }
}

/// Port of C `sys_recvmsg_x` (src/syscall.c:5393).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_recvmsg_x(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_identity_only(vm, cpu, a, 480, 0x02) }
}

/// Port of C `sys_sendmsg_x` (src/syscall.c:5394).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_sendmsg_x(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_identity_only(vm, cpu, a, 481, 0x02) }
}

/// Port of C `sys_semctl` (src/syscall.c:5396).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_semctl(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let cmd = a[2] as i32;
    let is_ptr = matches!(cmd, 1 | 2 | 6 | 9);
    let mut fa = [a[0], a[1], a[2], if is_ptr && a[3] != 0 { g2h_u64(a[3]) } else { a[3] }, 0, 0, 0, 0];
    // SAFETY: per the contract.
    unsafe { forward_with_scratch(cpu, 254, fa.as_mut_ptr(), 0) };
    crate::interp::STEP_OK as i32
}

/// C `OCERZ_SHM_ATTACH_MAX` (src/syscall.c:5411).
pub(super) const SHM_ATTACH_MAX: u64 = 64u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:5413:8)` (syscall.c:5413).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GShmAttachT {
    pub gaddr: u64,
    pub size: u64,
    pub host: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(GShmAttachT, gaddr) == 0);
    assert!(core::mem::offset_of!(GShmAttachT, size) == 8);
    assert!(core::mem::offset_of!(GShmAttachT, host) == 16);
    assert!(core::mem::size_of::<GShmAttachT>() == 24);
    assert!(core::mem::align_of::<GShmAttachT>() == 8);
};

impl Default for GShmAttachT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:5413:8)[64] g_shm_attach` (src/syscall.c:5417).
pub(super) static G_SHM_ATTACH: crate::util::RacyCell<[GShmAttachT; 64]> =
    // SAFETY: all-zero bytes are a valid `[GShmAttachT; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_shm_lock` (src/syscall.c:5418).
pub(super) static G_SHM_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `shm_slot_reserve` (src/syscall.c:5420): a free attach slot, held with size 1; -1 when none.
pub(super) fn shm_slot_reserve() -> i32 {
    let _g = locked(&G_SHM_LOCK);
    // SAFETY: the table is guarded by the lock just taken.
    let t = unsafe { &mut *G_SHM_ATTACH.get() };
    for (i, s) in t.iter_mut().enumerate() {
        if s.host.is_null() && s.size == 0 {
            s.size = 1;
            return i as i32;
        }
    }
    -1
}

/// Port of C `shm_slot_release` (src/syscall.c:5434).
pub(super) fn shm_slot_release(slot: i32) {
    let _g = locked(&G_SHM_LOCK);
    // SAFETY: the table is guarded by the lock just taken.
    let s = unsafe { &mut (*G_SHM_ATTACH.get())[slot as usize] };
    s.gaddr = 0;
    s.size = 0;
    s.host = core::ptr::null_mut();
}

/// Port of C `sys_shmat` (src/syscall.c:5443): the host segment attached, then remapped into guest memory.
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn sys_shmat(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    use crate::mem::HOST_PAGE_SIZE as HP;
    let shmid = a[0] as i32;
    let mut want = a[1];
    let flags = a[2] as i32;
    let ok = crate::interp::STEP_OK as i32;
    // SAFETY: per the contract.
    unsafe {
        let mut ds: libc::shmid_ds = core::mem::zeroed();
        if libc::shmctl(shmid, libc::IPC_STAT, &raw mut ds) != 0 {
            ret_err(cpu, errno() as u64);
            return ok;
        }
        let size = (ds.shm_segsz as u64 + HP - 1) & !(HP - 1);
        if size == 0 {
            ret_err(cpu, libc::EINVAL as u64);
            return ok;
        }
        if want != 0 {
            if flags & libc::SHM_RND != 0 {
                want &= !(HP - 1);
            }
            if want & (HP - 1) != 0 {
                ret_err(cpu, libc::EINVAL as u64);
                return ok;
            }
        }
        let slot = shm_slot_reserve();
        if slot < 0 {
            ret_err(cpu, libc::EMFILE as u64);
            return ok;
        }
        let host = libc::shmat(shmid, core::ptr::null(), flags & libc::SHM_RDONLY);
        if host as isize == -1 {
            let e = errno();
            shm_slot_release(slot);
            ret_err(cpu, e as u64);
            return ok;
        }
        let prot = if flags & libc::SHM_RDONLY != 0 { libc::PROT_READ } else { libc::PROT_READ | libc::PROT_WRITE };
        let gaddr;
        if want != 0 {
            invalidate_guest_mapping(vm, want, size);
            if crate::mem::map_claim_region(want, size, prot) != crate::types::OK {
                libc::shmdt(host);
                shm_slot_release(slot);
                ret_err(cpu, libc::ENOMEM as u64);
                return ok;
            }
            gaddr = want;
        } else {
            gaddr = crate::mem::map_donate(size);
            if gaddr == 0 {
                libc::shmdt(host);
                shm_slot_release(slot);
                ret_err(cpu, libc::ENOMEM as u64);
                return ok;
            }
            invalidate_guest_mapping(vm, gaddr, size);
        }
        let host_dst = g2h_u64(gaddr);
        let mut dst = host_dst;
        let (mut curp, mut maxp) = (0, 0);
        crate::jit::jit_require_ordered(vm);
        let task = mach2::traps::mach_task_self();
        let kr = mach2::vm::mach_vm_remap(
            task,
            &raw mut dst,
            size,
            0,
            mach2::vm_statistics::VM_FLAGS_FIXED | mach2::vm_statistics::VM_FLAGS_OVERWRITE,
            task,
            host as u64,
            0,
            &raw mut curp,
            &raw mut maxp,
            mach2::vm_inherit::VM_INHERIT_SHARE,
        );
        if kr != mach2::kern_return::KERN_SUCCESS || dst != host_dst {
            crate::mem::unmap(gaddr, size);
            libc::shmdt(host);
            shm_slot_release(slot);
            ret_err(cpu, libc::ENOMEM as u64);
            return ok;
        }
        if prot == libc::PROT_READ {
            crate::mem::protect(gaddr, size, libc::PROT_READ);
        }
        {
            let _g = locked(&G_SHM_LOCK);
            let s = &mut (*G_SHM_ATTACH.get())[slot as usize];
            s.gaddr = gaddr;
            s.size = size;
            s.host = host;
        }
        if (*vm).strace != 0 {
            diag!("ocerz: shmat id={} size={} host={:p} -> guest={}\n", shmid, Hx(size), host, Hx(gaddr));
        }
        ret_ok(cpu, gaddr);
    }
    ok
}

/// Port of C `sys_shmdt` (src/syscall.c:5531).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn sys_shmdt(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let gaddr = a[0];
    let (mut host, mut size) = (core::ptr::null_mut::<c_void>(), 0u64);
    {
        let _g = locked(&G_SHM_LOCK);
        // SAFETY: the table is guarded by the lock just taken.
        for s in unsafe { (*G_SHM_ATTACH.get()).iter_mut() } {
            if !s.host.is_null() && s.gaddr == gaddr {
                host = s.host;
                size = s.size;
                s.gaddr = 0;
                s.size = 0;
                s.host = core::ptr::null_mut();
                break;
            }
        }
    }
    // SAFETY: per the contract.
    unsafe {
        if host.is_null() {
            ret_err(cpu, libc::EINVAL as u64);
            return crate::interp::STEP_OK as i32;
        }
        invalidate_guest_mapping(vm, gaddr, size);
        crate::mem::unmap(gaddr, size);
        libc::shmdt(host);
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_readv` (src/syscall.c:5559).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_readv(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_iov(vm, cpu, a, 120) }
}

/// Port of C `sys_writev` (src/syscall.c:5564).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_writev(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_iov(vm, cpu, a, 121) }
}

/// Port of C `sys_msg` (src/syscall.c:5569): recvmsg/sendmsg with the guest's msghdr and iovecs rebuilt with
/// host pointers.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_msg(cpu: *mut Cpu, a: &[u64; 8], num: i32, is_send: i32) -> i32 {
    use crate::mem::{ld, ocerz_st as st};
    let ok = crate::interp::STEP_OK as i32;
    let gmsg = a[1];
    // SAFETY: per the contract.
    unsafe {
        if gmsg == 0 {
            ret_err(cpu, libc::EFAULT as u64);
            return ok;
        }
        let iovlen = (ld(gmsg + 24, 4) as i32).clamp(0, IOV_MAX as i32);
        let giov = ld(gmsg + 16, 8);
        let mut iovs = [OcerzIovec { iov_base: 0, iov_len: 0 }; IOV_MAX as usize];
        for (i, v) in iovs.iter_mut().enumerate().take(iovlen as usize) {
            let base = ld(giov + i as u64 * 16, 8);
            v.iov_base = if base != 0 { g2h_u64(base) } else { 0 };
            v.iov_len = ld(giov + i as u64 * 16 + 8, 8);
        }
        let gname = ld(gmsg, 8);
        let gctrl = ld(gmsg + 32, 8);
        let mut h: libc::msghdr = core::mem::zeroed();
        h.msg_name = if gname != 0 { crate::mem::ocerz_g2h(gname) } else { core::ptr::null_mut() };
        h.msg_namelen = ld(gmsg + 8, 4) as libc::socklen_t;
        h.msg_iov = iovs.as_mut_ptr().cast();
        h.msg_iovlen = iovlen;
        h.msg_control = if gctrl != 0 { crate::mem::ocerz_g2h(gctrl) } else { core::ptr::null_mut() };
        h.msg_controllen = ld(gmsg + 40, 4) as libc::socklen_t;
        h.msg_flags = ld(gmsg + 44, 4) as i32;
        let fa = [a[0], (&raw mut h) as u64, a[2], 0, 0, 0, 0, 0];
        let (mut err, mut ret2) = (0i32, 0u64);
        (*cpu).block_nokick = 1;
        (*cpu).block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let r = crate::sys_raw::host_syscall(i64::from(num), &fa, &raw mut ret2, &raw mut err);
        (*cpu).block_since_ns = 0;
        (*cpu).block_nokick = 0;
        if err != 0 {
            ret_err(cpu, r);
            return ok;
        }
        if is_send == 0 {
            st(gmsg + 8, 4, u64::from(h.msg_namelen));
            st(gmsg + 40, 4, u64::from(h.msg_controllen));
            st(gmsg + 44, 4, u64::from(h.msg_flags as u32));
        }
        if env_set!(c"OCERZ_MSGLOG") {
            let (mut cfd, mut ctype) = (-1i32, 0i32);
            if !h.msg_control.is_null() && h.msg_controllen >= 16 {
                ctype = ld(gctrl + 8, 4) as i32;
                cfd = ld(gctrl + 12, 4) as i32;
            }
            let mut data0 = 0u32;
            if iovlen > 0 && iovs[0].iov_base != 0 && r >= 4 {
                data0 = core::ptr::read_unaligned(iovs[0].iov_base as usize as *const u32);
            }
            diag!(
                "ocerz: {}[{}] cpu#{} fd={} ret={} ctrl={} cmsgtype={} cmsgfd={} data0={}\n",
                if is_send != 0 { "SENDMSG" } else { "RECVMSG" },
                libc::getpid(),
                (*cpu).cpu_number as u32,
                a[0] as i32,
                r as i64,
                h.msg_controllen,
                ctype,
                cfd,
                Hx(u64::from(data0))
            );
        }
        ret_ok(cpu, r);
    }
    ok
}

/// Port of C `sys_recvmsg` (src/syscall.c:5653).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_recvmsg(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_msg(cpu, a, 27, 0) }
}

/// Port of C `sys_sendmsg` (src/syscall.c:5659).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_sendmsg(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_msg(cpu, a, 28, 1) }
}

/// Port of C `sys_recvmsg_nocancel` (src/syscall.c:5665).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_recvmsg_nocancel(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_msg(cpu, a, 401, 0) }
}

/// Port of C `sys_sendmsg_nocancel` (src/syscall.c:5671).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_sendmsg_nocancel(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe { sys_msg(cpu, a, 402, 1) }
}

/// Port of C `sys_ioctl` (src/syscall.c:5677).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_ioctl(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let mut fa = [a[0], a[1], if a[2] != 0 { g2h_u64(a[2]) } else { 0 }, 0, 0, 0, 0, 0];
    // SAFETY: per the contract.
    unsafe { forward_with_scratch(cpu, 54, fa.as_mut_ptr(), 0) };
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_fcntl` (src/syscall.c:5686).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_fcntl(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let mut fa = [a[0], a[1], a[2], 0, 0, 0, 0, 0];
    if fcntl_ptr_cmd(a[1] as i32) != 0 && a[2] != 0 {
        fa[2] = g2h_u64(a[2]);
    }
    // SAFETY: per the contract.
    unsafe { forward_with_scratch(cpu, 92, fa.as_mut_ptr(), 0) };
    crate::interp::STEP_OK as i32
}

/// C `static const ocerz_bsd_entry bsd_table[OCERZ_BSD_MAX]` (src/syscall.c:5690): every BSD call ocerz knows,
/// its argument count, which arguments are guest pointers, whether it returns two values, and the handler of
/// one that is not simply forwarded.
#[allow(clippy::too_many_lines)]
pub(super) static BSD_TABLE: [OcerzBsdEntry; BSD_MAX as usize] = {
    let mut t = [OcerzBsdEntry::EMPTY; BSD_MAX as usize];
    t[1] = bsd("exit", 1, 0x00, 0, Some(sys_exit));
    t[2] = bsd("fork", 0, 0x00, 0, Some(sys_fork));
    t[3] = bsd("read", 3, 0x02, 0, None);
    t[4] = bsd("write", 3, 0x02, 0, None);
    t[5] = bsd("open", 3, 0x01, 0, None);
    t[6] = bsd("close", 1, 0x00, 0, None);
    t[7] = bsd("wait4", 4, 0x0a, 0, None);
    t[10] = bsd("unlink", 1, 0x01, 0, None);
    t[12] = bsd("chdir", 1, 0x01, 0, None);
    t[13] = bsd("fchdir", 1, 0x00, 0, None);
    t[15] = bsd("chmod", 3, 0x01, 0, None);
    t[16] = bsd("chown", 3, 0x01, 0, None);
    t[20] = bsd("getpid", 0, 0x00, 0, None);
    t[23] = bsd("setuid", 1, 0x00, 0, None);
    t[24] = bsd("getuid", 0, 0x00, 0, None);
    t[25] = bsd("geteuid", 0, 0x00, 0, None);
    t[26] = bsd("ptrace", 4, 0x00, 0, Some(sys_unsupported));
    t[27] = bsd("recvmsg", 3, 0x00, 0, Some(sys_recvmsg));
    t[28] = bsd("sendmsg", 3, 0x00, 0, Some(sys_sendmsg));
    t[29] = bsd("recvfrom", 6, 0x32, 0, None);
    t[30] = bsd("accept", 3, 0x06, 0, None);
    t[31] = bsd("getpeername", 3, 0x06, 0, None);
    t[32] = bsd("getsockname", 3, 0x06, 0, None);
    t[33] = bsd("access", 2, 0x01, 0, None);
    t[34] = bsd("chflags", 2, 0x01, 0, None);
    t[35] = bsd("fchflags", 2, 0x00, 0, None);
    t[36] = bsd("sync", 0, 0x00, 0, None);
    t[37] = bsd("kill", 2, 0x00, 0, None);
    t[39] = bsd("getppid", 0, 0x00, 0, None);
    t[41] = bsd("dup", 1, 0x00, 0, None);
    t[42] = bsd("pipe", 0, 0x00, 1, None);
    t[43] = bsd("getegid", 0, 0x00, 0, None);
    t[46] = bsd("sigaction", 3, 0x06, 0, Some(sys_sigaction));
    t[47] = bsd("getgid", 0, 0x00, 0, None);
    t[48] = bsd("sigprocmask", 3, 0x06, 0, Some(sys_sigprocmask));
    t[49] = bsd("getlogin", 2, 0x01, 0, None);
    t[50] = bsd("setlogin", 1, 0x01, 0, None);
    t[52] = bsd("sigpending", 1, 0x01, 0, Some(sys_sigpending));
    t[53] = bsd("sigaltstack", 2, 0x03, 0, Some(sys_sigaltstack));
    t[184] = bsd("sigreturn", 2, 0x00, 0, Some(sys_sigreturn));
    t[54] = bsd("ioctl", 3, 0x04, 0, Some(sys_ioctl));
    t[57] = bsd("symlink", 2, 0x03, 0, None);
    t[58] = bsd("readlink", 3, 0x03, 0, None);
    t[59] = bsd("execve", 3, 0x00, 0, Some(sys_execve));
    t[60] = bsd("umask", 1, 0x00, 0, None);
    t[65] = bsd("msync", 3, 0x01, 0, None);
    t[73] = bsd("munmap", 2, 0x00, 0, Some(sys_munmap));
    t[74] = bsd("mprotect", 3, 0x00, 0, Some(sys_mprotect));
    t[75] = bsd("madvise", 3, 0x00, 0, Some(sys_madvise));
    t[79] = bsd("getgroups", 2, 0x02, 0, None);
    t[80] = bsd("setgroups", 2, 0x02, 0, None);
    t[81] = bsd("getpgrp", 0, 0x00, 0, None);
    t[82] = bsd("setpgid", 2, 0x00, 0, None);
    t[89] = bsd("getdtablesize", 0, 0x00, 0, None);
    t[90] = bsd("dup2", 2, 0x00, 0, None);
    t[92] = bsd("fcntl", 3, 0x00, 0, Some(sys_fcntl));
    t[93] = bsd("select", 5, 0x1e, 0, None);
    t[95] = bsd("fsync", 1, 0x00, 0, None);
    t[96] = bsd("setpriority", 3, 0x00, 0, None);
    t[97] = bsd("socket", 3, 0x00, 0, None);
    t[98] = bsd("connect", 3, 0x02, 0, None);
    t[100] = bsd("getpriority", 2, 0x00, 0, None);
    t[104] = bsd("bind", 3, 0x02, 0, None);
    t[105] = bsd("setsockopt", 5, 0x08, 0, None);
    t[106] = bsd("listen", 2, 0x00, 0, None);
    t[116] = bsd("gettimeofday", 3, 0x07, 0, Some(sys_gettimeofday));
    t[117] = bsd("getrusage", 2, 0x02, 0, None);
    t[118] = bsd("getsockopt", 5, 0x18, 0, None);
    t[120] = bsd("readv", 3, 0x00, 0, Some(sys_readv));
    t[121] = bsd("writev", 3, 0x00, 0, Some(sys_writev));
    t[123] = bsd("fchown", 3, 0x00, 0, None);
    t[124] = bsd("fchmod", 2, 0x00, 0, None);
    t[128] = bsd("rename", 2, 0x03, 0, None);
    t[139] = bsd("futimes", 2, 0x02, 0, None);
    t[133] = bsd("sendto", 6, 0x12, 0, None);
    t[134] = bsd("shutdown", 2, 0x00, 0, None);
    t[135] = bsd("socketpair", 4, 0x08, 0, None);
    t[136] = bsd("mkdir", 2, 0x01, 0, None);
    t[137] = bsd("rmdir", 1, 0x01, 0, None);
    t[138] = bsd("utimes", 2, 0x03, 0, None);
    t[140] = bsd("adjtime", 2, 0x03, 0, None);
    t[142] = bsd("gethostuuid", 2, 0x03, 0, None);
    t[147] = bsd("setsid", 0, 0x00, 0, None);
    t[151] = bsd("getpgid", 1, 0x00, 0, None);
    t[153] = bsd("pread", 4, 0x02, 0, None);
    t[154] = bsd("pwrite", 4, 0x02, 0, None);
    t[169] = bsd("csops", 4, 0x04, 0, None);
    t[170] = bsd("csops_audittoken", 5, 0x14, 0, None);
    t[180] = bsd("kdebug_trace", 5, 0x00, 0, None);
    t[191] = bsd("pathconf", 2, 0x01, 0, None);
    t[192] = bsd("fpathconf", 2, 0x00, 0, None);
    t[194] = bsd("getrlimit", 2, 0x02, 0, None);
    t[195] = bsd("setrlimit", 2, 0x02, 0, None);
    t[197] = bsd("mmap", 6, 0x00, 0, Some(sys_mmap));
    t[199] = bsd("lseek", 3, 0x00, 0, None);
    t[200] = bsd("truncate", 2, 0x01, 0, None);
    t[201] = bsd("ftruncate", 2, 0x00, 0, None);
    t[202] = bsd("sysctl", 6, 0x1d, 0, Some(sys_sysctl));
    t[216] = bsd("open_dprotected_np", 5, 0x01, 0, None);
    t[220] = bsd("getattrlist", 5, 0x07, 0, None);
    t[228] = bsd("fgetattrlist", 5, 0x06, 0, None);
    t[229] = bsd("fsetattrlist", 5, 0x06, 0, None);
    t[230] = bsd("poll", 3, 0x01, 0, None);
    t[234] = bsd("getxattr", 6, 0x07, 0, None);
    t[466] = bsd("faccessat", 4, 0x02, 0, None);
    t[476] = bsd("getattrlistat", 6, 0x0e, 0, None);
    t[235] = bsd("fgetxattr", 6, 0x06, 0, None);
    t[236] = bsd("setxattr", 6, 0x07, 0, None);
    t[237] = bsd("fsetxattr", 6, 0x06, 0, None);
    t[238] = bsd("removexattr", 3, 0x03, 0, None);
    t[239] = bsd("fremovexattr", 3, 0x02, 0, None);
    t[240] = bsd("listxattr", 4, 0x03, 0, None);
    t[241] = bsd("flistxattr", 4, 0x02, 0, None);
    t[244] = bsd("posix_spawn", 5, 0x00, 0, Some(sys_posix_spawn));
    t[266] = bsd("shm_open", 3, 0x01, 0, None);
    t[267] = bsd("shm_unlink", 1, 0x01, 0, None);
    t[268] = bsd("sem_open", 4, 0x01, 0, None);
    t[269] = bsd("sem_close", 1, 0x00, 0, None);
    t[270] = bsd("sem_unlink", 1, 0x01, 0, None);
    t[271] = bsd("sem_wait", 1, 0x00, 0, None);
    t[272] = bsd("sem_trywait", 1, 0x00, 0, None);
    t[273] = bsd("sem_post", 1, 0x00, 0, None);
    t[274] = bsd("sysctlbyname", 6, 0x1d, 0, Some(sys_sysctlbyname));
    t[381] = bsd("__mac_syscall", 3, 0x05, 0, Some(sys_mac_syscall));
    t[483] = bsd("csrctl", 3, 0x02, 0, None);
    t[441] = bsd("guarded_open_np", 5, 0x03, 0, None);
    t[442] = bsd("guarded_close_np", 2, 0x02, 0, None);
    t[443] = bsd("guarded_kqueue_np", 2, 0x01, 0, None);
    t[444] = bsd("change_fdguard_np", 6, 0x2a, 0, None);
    t[484] = bsd("guarded_open_dprotected_np", 7, 0x03, 0, None);
    t[486] = bsd("guarded_pwrite_np", 5, 0x06, 0, None);
    t[131] = bsd("flock", 2, 0x00, 0, None);
    t[501] = bsd("necp_open", 1, 0x00, 0, None);
    t[502] = bsd("necp_client_action", 6, 0x14, 0, None);
    t[494] = bsd("persona", 5, 0x1c, 0, None);
    t[524] = bsd("setattrlistat", 6, 0x0e, 0, None);
    t[521] = bsd("abort_with_payload", 6, 0x04, 0, Some(sys_abort_payload));
    t[283] = bsd("fchmod_extended", 5, 0x10, 0, None);
    t[286] = bsd("gettid", 2, 0x03, 0, None);
    t[294] = bsd("shared_region_check_np", 1, 0x01, 0, Some(sys_shared_region_check_np));
    t[322] = bsd("iopolicysys", 2, 0x02, 0, None);
    t[327] = bsd("issetugid", 0, 0x00, 0, None);
    t[336] = bsd("proc_info", 6, 0x10, 0, None);
    t[338] = bsd("stat64", 2, 0x03, 0, None);
    t[339] = bsd("fstat64", 2, 0x02, 0, None);
    t[340] = bsd("lstat64", 2, 0x03, 0, None);
    t[341] = bsd("stat64_extended", 4, 0x0f, 0, None);
    t[342] = bsd("lstat64_extended", 4, 0x0f, 0, None);
    t[343] = bsd("fstat64_extended", 4, 0x0e, 0, None);
    t[344] = bsd("getdirentries64", 4, 0x0a, 0, None);
    t[345] = bsd("statfs64", 2, 0x03, 0, None);
    t[346] = bsd("fstatfs64", 2, 0x02, 0, None);
    t[347] = bsd("getfsstat64", 3, 0x01, 0, None);
    t[350] = bsd("audit", 2, 0x01, 0, None);
    t[351] = bsd("auditon", 3, 0x02, 0, None);
    t[353] = bsd("getauid", 1, 0x01, 0, None);
    t[357] = bsd("getaudit_addr", 2, 0x01, 0, None);
    t[358] = bsd("setaudit_addr", 2, 0x01, 0, None);
    t[359] = bsd("auditctl", 1, 0x01, 0, None);
    t[360] = bsd("bsdthread_create", 5, 0x00, 0, Some(sys_bsdthread_create));
    t[361] = bsd("bsdthread_terminate", 4, 0x00, 0, Some(sys_bsdthread_terminate));
    t[362] = bsd("kqueue", 0, 0x00, 0, None);
    t[363] = bsd("kevent", 6, 0x2a, 0, None);
    t[366] = bsd("bsdthread_register", 7, 0x00, 0, Some(sys_bsdthread_register));
    t[367] = bsd("workq_open", 0, 0x00, 0, Some(sys_workq_stub));
    t[368] = bsd("workq_kernreturn", 4, 0x00, 0, Some(sys_workq_kernreturn));
    t[372] = bsd("thread_selfid", 0, 0x00, 0, None);
    t[328] = bsd("__pthread_kill", 2, 0x00, 0, Some(sys_pthread_kill));
    t[329] = bsd("__pthread_sigmask", 3, 0x06, 0, Some(sys_sigprocmask));
    t[331] = bsd("__disable_threadsignal", 1, 0x00, 0, Some(sys_workq_stub));
    t[332] = bsd("__pthread_markcancel", 1, 0x00, 0, Some(sys_workq_stub));
    t[333] = bsd("__pthread_canceled", 1, 0x00, 0, None);
    t[334] = bsd("__semwait_signal", 6, 0x00, 0, None);
    t[374] = bsd("kevent_qos", 8, 0x00, 0, Some(sys_kevent_qos));
    t[375] = bsd("kevent_id", 6, 0x00, 0, Some(sys_kevent_id));
    t[406] = bsd("fcntl_nocancel", 3, 0x00, 0, Some(sys_fcntl));
    t[409] = bsd("connect_nocancel", 3, 0x02, 0, None);
    t[478] = bsd("bsdthread_ctl", 4, 0x00, 0, Some(sys_bsdthread_ctl));
    t[515] = bsd("ulock_wait", 4, 0x02, 0, None);
    t[516] = bsd("ulock_wake", 3, 0x02, 0, None);
    t[544] = bsd("ulock_wait2", 5, 0x02, 0, None);
    t[301] = bsd("psynch_mutexwait", 5, 0x01, 0, None);
    t[302] = bsd("psynch_mutexdrop", 5, 0x01, 0, None);
    t[303] = bsd("psynch_cvbroad", 7, 0x11, 0, None);
    t[304] = bsd("psynch_cvsignal", 7, 0x11, 0, None);
    t[305] = bsd("psynch_cvwait", 8, 0x09, 0, None);
    t[297] = bsd("psynch_rw_longrdlock", 5, 0x01, 0, None);
    t[298] = bsd("psynch_rw_yieldwrlock", 5, 0x01, 0, None);
    t[299] = bsd("psynch_rw_downgrade", 5, 0x01, 0, None);
    t[300] = bsd("psynch_rw_upgrade", 5, 0x01, 0, None);
    t[306] = bsd("psynch_rw_rdlock", 5, 0x01, 0, None);
    t[307] = bsd("psynch_rw_wrlock", 5, 0x01, 0, None);
    t[308] = bsd("psynch_rw_unlock", 5, 0x01, 0, None);
    t[309] = bsd("psynch_rw_unlock2", 5, 0x01, 0, None);
    t[310] = bsd("getsid", 1, 0x00, 0, None);
    t[312] = bsd("psynch_cvclrprepost", 7, 0x01, 0, None);
    t[313] = bsd("aio_fsync", 2, 0x02, 0, None);
    t[529] = bsd("os_fault_with_payload", 6, 0x14, 0, None);
    t[394] = bsd("pselect", 6, 0x3e, 0, None);
    t[530] = bsd("kqueue_workloop_ctl", 4, 0x04, 0, None);
    t[395] = bsd("pselect_nocancel", 6, 0x3e, 0, None);
    t[396] = bsd("read_nocancel", 3, 0x02, 0, None);
    t[397] = bsd("write_nocancel", 3, 0x02, 0, None);
    t[398] = bsd("open_nocancel", 3, 0x01, 0, None);
    t[399] = bsd("close_nocancel", 1, 0x00, 0, None);
    t[401] = bsd("recvmsg_nocancel", 3, 0x00, 0, Some(sys_recvmsg_nocancel));
    t[402] = bsd("sendmsg_nocancel", 3, 0x00, 0, Some(sys_sendmsg_nocancel));
    t[403] = bsd("recvfrom_nocancel", 6, 0x32, 0, None);
    t[404] = bsd("accept_nocancel", 3, 0x06, 0, None);
    t[407] = bsd("select_nocancel", 5, 0x1e, 0, None);
    t[413] = bsd("sendto_nocancel", 6, 0x12, 0, None);
    t[414] = bsd("pread_nocancel", 4, 0x02, 0, None);
    t[415] = bsd("pwrite_nocancel", 4, 0x02, 0, None);
    t[411] = bsd("readv_nocancel", 3, 0x00, 0, Some(sys_readv));
    t[412] = bsd("writev_nocancel", 3, 0x00, 0, Some(sys_writev));
    t[417] = bsd("poll_nocancel", 3, 0x01, 0, None);
    t[420] = bsd("sem_wait_nocancel", 1, 0x00, 0, None);
    t[423] = bsd("__semwait_signal_nocancel", 6, 0x00, 0, None);
    t[427] = bsd("fsgetpath", 4, 0x05, 0, None);
    t[428] = bsd("audit_session_self", 0, 0x00, 0, None);
    t[430] = bsd("fileport_makeport", 2, 0x02, 0, None);
    t[431] = bsd("fileport_makefd", 1, 0x00, 0, None);
    t[83] = bsd("setitimer", 3, 0x06, 0, None);
    t[86] = bsd("getitimer", 2, 0x02, 0, None);
    t[539] = bsd("task_read_for_pid", 3, 0x04, 0, None);
    t[538] = bsd("task_inspect_for_pid", 3, 0x04, 0, None);
    t[188] = bsd("stat", 2, 0x03, 0, None);
    t[189] = bsd("fstat", 2, 0x02, 0, None);
    t[190] = bsd("lstat", 2, 0x03, 0, None);
    t[157] = bsd("statfs", 2, 0x03, 0, None);
    t[158] = bsd("fstatfs", 2, 0x02, 0, None);
    t[18] = bsd("getfsstat", 3, 0x01, 0, None);
    t[196] = bsd("getdirentries", 4, 0x0a, 0, None);
    t[469] = bsd("fstatat", 4, 0x06, 0, None);
    t[9] = bsd("link", 2, 0x03, 0, None);
    t[14] = bsd("mknod", 3, 0x01, 0, None);
    t[61] = bsd("chroot", 1, 0x01, 0, None);
    t[364] = bsd("lchown", 3, 0x01, 0, None);
    t[471] = bsd("linkat", 5, 0x0a, 0, None);
    t[474] = bsd("symlinkat", 3, 0x05, 0, None);
    t[553] = bsd("mkfifoat", 3, 0x02, 0, None);
    t[554] = bsd("mknodat", 4, 0x02, 0, None);
    t[187] = bsd("fdatasync", 1, 0x00, 0, None);
    t[400] = bsd("wait4_nocancel", 4, 0x0a, 0, None);
    t[405] = bsd("msync_nocancel", 3, 0x01, 0, None);
    t[408] = bsd("fsync_nocancel", 1, 0x00, 0, None);
    t[173] = bsd("waitid", 4, 0x04, 0, None);
    t[416] = bsd("waitid_nocancel", 4, 0x04, 0, None);
    t[540] = bsd("preadv", 4, 0x00, 0, Some(sys_preadv));
    t[541] = bsd("pwritev", 4, 0x00, 0, Some(sys_pwritev));
    t[542] = bsd("preadv_nocancel", 4, 0x00, 0, Some(sys_preadv_nc));
    t[543] = bsd("pwritev_nocancel", 4, 0x00, 0, Some(sys_pwritev_nc));
    t[203] = bsd("mlock", 2, 0x01, 0, None);
    t[204] = bsd("munlock", 2, 0x01, 0, None);
    t[324] = bsd("mlockall", 1, 0x00, 0, None);
    t[325] = bsd("munlockall", 1, 0x00, 0, None);
    t[78] = bsd("mincore", 3, 0x05, 0, None);
    t[250] = bsd("minherit", 3, 0x01, 0, None);
    t[534] = bsd("memorystatus_available_memory", 2, 0x00, 0, None);
    t[126] = bsd("setreuid", 2, 0x00, 0, None);
    t[127] = bsd("setregid", 2, 0x00, 0, None);
    t[181] = bsd("setgid", 1, 0x00, 0, None);
    t[182] = bsd("setegid", 1, 0x00, 0, None);
    t[183] = bsd("seteuid", 1, 0x00, 0, None);
    t[285] = bsd("settid", 2, 0x00, 0, None);
    t[66] = bsd("vfork", 0, 0x00, 0, Some(sys_fork));
    t[148] = bsd("pipe2", 2, 0x01, 0, None);
    t[149] = bsd("dup3", 3, 0x00, 0, None);
    t[369] = bsd("kevent64", 7, 0x4a, 0, None);
    t[111] = bsd("sigsuspend", 1, 0x00, 0, Some(sys_sigsuspend));
    t[410] = bsd("sigsuspend_nocancel", 1, 0x00, 0, Some(sys_sigsuspend));
    t[330] = bsd("__sigwait", 2, 0x00, 0, Some(sys_sigwait));
    t[422] = bsd("__sigwait_nocancel", 2, 0x00, 0, Some(sys_sigwait));
    t[255] = bsd("semget", 3, 0x00, 0, None);
    t[256] = bsd("semop", 3, 0x02, 0, None);
    t[254] = bsd("semctl", 4, 0x00, 0, Some(sys_semctl));
    t[265] = bsd("shmget", 3, 0x00, 0, None);
    t[262] = bsd("shmat", 3, 0x00, 0, Some(sys_shmat));
    t[264] = bsd("shmdt", 1, 0x00, 0, Some(sys_shmdt));
    t[263] = bsd("shmctl", 3, 0x04, 0, None);
    t[259] = bsd("msgget", 2, 0x00, 0, None);
    t[258] = bsd("msgctl", 3, 0x04, 0, None);
    t[260] = bsd("msgsnd", 4, 0x02, 0, None);
    t[261] = bsd("msgrcv", 5, 0x02, 0, None);
    t[132] = bsd("mkfifo", 2, 0x01, 0, None);
    t[221] = bsd("setattrlist", 5, 0x07, 0, None);
    t[245] = bsd("ffsctl", 4, 0x04, 0, None);
    t[165] = bsd("quotactl", 4, 0x09, 0, None);
    t[447] = bsd("connectx", 7, 0x00, 0, Some(sys_connectx));
    t[448] = bsd("disconnectx", 3, 0x00, 0, None);
    t[337] = bsd("sendfile", 6, 0x00, 0, Some(sys_sendfile));
    t[480] = bsd("recvmsg_x", 4, 0x00, 0, Some(sys_recvmsg_x));
    t[481] = bsd("sendmsg_x", 4, 0x00, 0, Some(sys_sendmsg_x));
    t[461] = bsd("getattrlistbulk", 5, 0x06, 0, None);
    t[463] = bsd("openat", 4, 0x02, 0, None);
    t[464] = bsd("openat_nocancel", 4, 0x02, 0, None);
    t[470] = bsd("fstatat64", 4, 0x06, 0, None);
    t[472] = bsd("unlinkat", 3, 0x02, 0, None);
    t[473] = bsd("readlinkat", 4, 0x06, 0, None);
    t[475] = bsd("mkdirat", 3, 0x02, 0, None);
    t[500] = bsd("getentropy", 2, 0x01, 0, None);
    t[56] = bsd("revoke", 1, 0x01, 0, None);
    t[178] = bsd("kdebug_trace_string", 3, 0x04, 0, None);
    t[179] = bsd("kdebug_trace64", 5, 0x00, 0, None);
    t[186] = bsd("thread_selfcounts", 3, 0x02, 0, None);
    t[217] = bsd("fsgetpath_ext", 5, 0x05, 0, None);
    t[218] = bsd("openat_dprotected_np", 7, 0x02, 0, None);
    t[222] = bsd("getdirentriesattr", 8, 0x76, 0, None);
    t[223] = bsd("exchangedata", 3, 0x03, 0, None);
    t[226] = bsd("delete", 1, 0x01, 0, None);
    t[227] = bsd("copyfile", 4, 0x03, 0, None);
    t[242] = bsd("fsctl", 4, 0x05, 0, None);
    t[277] = bsd("open_extended", 6, 0x21, 0, None);
    t[278] = bsd("umask_extended", 2, 0x02, 0, None);
    t[279] = bsd("stat_extended", 4, 0x0f, 0, None);
    t[280] = bsd("lstat_extended", 4, 0x0f, 0, None);
    t[281] = bsd("fstat_extended", 4, 0x0e, 0, None);
    t[282] = bsd("chmod_extended", 5, 0x11, 0, None);
    t[284] = bsd("access_extended", 4, 0x05, 0, None);
    t[288] = bsd("getsgroups", 2, 0x03, 0, None);
    t[290] = bsd("getwgroups", 2, 0x03, 0, None);
    t[291] = bsd("mkfifo_extended", 5, 0x11, 0, None);
    t[292] = bsd("mkdir_extended", 5, 0x11, 0, None);
    t[314] = bsd("aio_return", 1, 0x01, 0, None);
    t[315] = bsd("aio_suspend", 3, 0x05, 0, None);
    t[316] = bsd("aio_cancel", 2, 0x02, 0, None);
    t[317] = bsd("aio_error", 1, 0x01, 0, None);
    t[318] = bsd("aio_read", 1, 0x01, 0, None);
    t[319] = bsd("aio_write", 1, 0x01, 0, None);
    t[320] = bsd("lio_listio", 4, 0x0a, 0, None);
    t[323] = bsd("process_policy", 7, 0x10, 0, None);
    t[348] = bsd("pthread_chdir", 1, 0x01, 0, None);
    t[349] = bsd("pthread_fchdir", 1, 0x00, 0, None);
    t[382] = bsd("mac_get_file", 2, 0x03, 0, None);
    t[384] = bsd("mac_get_link", 2, 0x03, 0, None);
    t[386] = bsd("mac_get_proc", 1, 0x01, 0, None);
    t[388] = bsd("mac_get_fd", 2, 0x02, 0, None);
    t[390] = bsd("mac_get_pid", 2, 0x02, 0, None);
    t[418] = bsd("msgsnd_nocancel", 4, 0x02, 0, None);
    t[419] = bsd("msgrcv_nocancel", 5, 0x02, 0, None);
    t[421] = bsd("aio_suspend_nocancel", 3, 0x05, 0, None);
    t[425] = bsd("mac_get_mount", 2, 0x03, 0, None);
    t[426] = bsd("mac_getfsstat", 5, 0x05, 0, None);
    t[429] = bsd("audit_session_join", 1, 0x00, 0, None);
    t[432] = bsd("audit_session_port", 2, 0x02, 0, None);
    t[440] = bsd("memorystatus_control", 5, 0x08, 0, None);
    t[446] = bsd("proc_rlimit_control", 3, 0x04, 0, None);
    t[450] = bsd("socket_delegate", 4, 0x00, 0, None);
    t[453] = bsd("memorystatus_get_level", 1, 0x01, 0, None);
    t[459] = bsd("coalition_info", 4, 0x0e, 0, None);
    t[460] = bsd("necp_match_policy", 3, 0x05, 0, None);
    t[462] = bsd("clonefileat", 5, 0x0a, 0, None);
    t[465] = bsd("renameat", 4, 0x0a, 0, None);
    t[467] = bsd("fchmodat", 4, 0x02, 0, None);
    t[468] = bsd("fchownat", 5, 0x02, 0, None);
    t[479] = bsd("openbyid_np", 3, 0x03, 0, None);
    t[482] = bsd("thread_selfusage", 0, 0x00, 0, None);
    t[485] = bsd("guarded_write_np", 4, 0x06, 0, None);
    t[487] = bsd("guarded_writev_np", 4, 0x06, 0, None);
    t[488] = bsd("renameatx_np", 5, 0x0a, 0, None);
    t[490] = bsd("netagent_trigger", 2, 0x01, 0, None);
    t[496] = bsd("mach_eventlink_signal", 2, 0x00, 0, None);
    t[497] = bsd("mach_eventlink_wait_until", 5, 0x00, 0, None);
    t[498] = bsd("mach_eventlink_signal_wait_until", 6, 0x00, 0, None);
    t[499] = bsd("work_interval_ctl", 4, 0x04, 0, None);
    t[517] = bsd("fclonefileat", 4, 0x04, 0, None);
    t[522] = bsd("necp_session_open", 1, 0x00, 0, None);
    t[523] = bsd("necp_session_action", 6, 0x14, 0, None);
    t[525] = bsd("net_qos_guideline", 2, 0x01, 0, None);
    t[527] = bsd("ntp_adjtime", 1, 0x01, 0, None);
    t[528] = bsd("ntp_gettime", 1, 0x01, 0, None);
    t[531] = bsd("mach_bridge_remote_time", 1, 0x00, 0, None);
    t[533] = bsd("log_data", 4, 0x04, 0, None);
    t[545] = bsd("proc_info_extended_id", 8, 0x40, 0, None);
    t[551] = bsd("freadlink", 3, 0x02, 0, None);
    t
};

/// Port of C `ocerz_sysfail_note` (src/syscall.c:6070): OCERZ_SYSFAIL's report of a failed call (1: ENOMEM and
/// EFAULT; 2: also the less routine errors).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sysfail_note(cpu: *mut Cpu, num: i32, eno: i32, orig: &[u64; 8]) {
    static FLOG: AtomicI32 = AtomicI32::new(-1);
    let mut flog = FLOG.load(Ordering::Relaxed);
    if flog < 0 {
        flog = match getenv(c"OCERZ_SYSFAIL") {
            Some(e) => match crate::util::atoi(e) {
                0 => 1,
                v => v,
            },
            None => 0,
        };
        FLOG.store(flog, Ordering::Relaxed);
    }
    if flog == 0 || eno == 0 || num == 333 {
        return;
    }
    use libc::{EAGAIN, EEXIST, EFAULT, EINPROGRESS, EINTR, EISDIR, ENOENT, ENOMEM, ENOTCONN, ESRCH, ETIMEDOUT};
    let interesting = eno == ENOMEM
        || eno == EFAULT
        || (flog >= 2 && ![EINTR, EAGAIN, ENOENT, EEXIST, EINPROGRESS, ETIMEDOUT, ENOTCONN, EISDIR, ESRCH].contains(&eno));
    if !interesting {
        return;
    }
    diag!(
        "ocerz: SYSFAIL[{}] num={}({}) errno={} a0={} a1={} a2={} a3={} rip={}\n",
        // SAFETY: getpid(2).
        unsafe { libc::getpid() },
        num,
        if num > 0 { bsd_name(num) } else { "?" },
        eno,
        Hx(orig[0]),
        Hx(orig[1]),
        Hx(orig[2]),
        Hx(orig[3]),
        // SAFETY: per the contract.
        Hx(unsafe { (*cpu).rip })
    );
}

/// Port of C `strace_bsd` (src/syscall.c:6099): the -strace line of a BSD call.
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn strace_bsd(vm: *mut Vm, e: Option<&OcerzBsdEntry>, _num: i32, orig: &[u64; 8], cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        if (*vm).strace == 0 {
            return;
        }
        let c = &*cpu;
        let name = e.and_then(|e| e.name).unwrap_or("?");
        let mut s = format!("ocerz: [t{}] syscall {}(", c.cpu_number as u32, name);
        let n = e.map_or(6, |e| usize::from(e.nargs)).min(6);
        for (i, v) in orig.iter().take(n).enumerate() {
            s.push_str(&format!("{}{}", if i != 0 { ", " } else { "" }, Hx(*v)));
        }
        let rax = c.gpr[crate::cpu::RAX as usize];
        if c.rflags & crate::cpu::CF != 0 {
            s.push_str(&format!(") = -1 {}\n", cs(errno_name(rax as i32))));
        } else if n < 3 && orig[2] != 0 {
            s.push_str(&format!(") = {} [rdx_in={}]\n", Hx(rax), Hx(orig[2])));
        } else {
            s.push_str(&format!(") = {}\n", Hx(rax)));
        }
        diag!("{}", s);
        if name == "open" || name == "access" {
            let mut p = Vec::new();
            for i in 0..127 {
                let ch = crate::mem::ld(orig[0] + i, 1) as u8;
                if ch == 0 {
                    break;
                }
                p.push(ch);
            }
            diag!("ocerz:    path[{}] = \"{}\"\n", Hx(orig[0]), String::from_utf8_lossy(&p));
        }
    }
}

/// Port of C `set_comm_field` (src/syscall.c:6129): a fixed-size name field of a proc_info reply.
///
/// # Safety
///
/// `g` is `cap` writable guest bytes; `name` a C string.
pub(super) unsafe fn set_comm_field(g: u64, cap: usize, name: *const c_char) {
    // SAFETY: per the contract.
    unsafe {
        let d = crate::mem::ocerz_g2h(g).cast::<u8>();
        let n = libc::strlen(name);
        core::ptr::write_bytes(d, 0, cap);
        core::ptr::copy_nonoverlapping(name.cast::<u8>(), d, n.min(cap));
    }
}

/// Port of C `proc_info_self_fixup` (src/syscall.c:6137): proc_info about this process answers with the guest
/// program's path and name, not ocerz's.
pub(super) fn proc_info_self_fixup(num: i32, orig: &[u64; 8]) {
    // SAFETY: the main image's path, NUL-terminated, lives as long as the process.
    let path = unsafe { crate::dyld::dyld_main_path() };
    let buf = if num == 545 { orig[6] } else { orig[4] };
    let size = u64::from((if num == 545 { orig[7] } else { orig[5] }) as u32);
    // SAFETY: getpid(2).
    if path.is_null() || orig[0] as i32 != 2 || orig[1] as i32 != unsafe { libc::getpid() } || buf == 0 {
        return;
    }
    // SAFETY: as above; `base` points into `path`.
    unsafe {
        let slash = libc::strrchr(path, b'/' as i32);
        let base = if slash.is_null() { path } else { slash.add(1) };
        match orig[2] as u32 {
            11 => {
                let n = libc::strlen(path) + 1;
                if n as u64 <= size {
                    core::ptr::copy_nonoverlapping(path.cast::<u8>(), crate::mem::ocerz_g2h(buf).cast::<u8>(), n);
                }
            }
            2 | 3 => {
                if size >= 136 {
                    set_comm_field(buf + 48, 16, base);
                    set_comm_field(buf + 64, 32, base);
                }
            }
            13 => {
                if size >= 64 {
                    set_comm_field(buf + 16, 16, base);
                }
            }
            _ => {}
        }
    }
}

/// Port of C `dispatch_bsd` (src/syscall.c:6169).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn dispatch_bsd(vm: *mut Vm, cpu: *mut Cpu, num: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe { dispatch_bsd_at(vm, cpu, num, 0) }
}

/// Port of C `dispatch_bsd_at` (src/syscall.c:6174): a BSD call, its arguments from the registers (and the
/// stack past `stack_skip`), handled by its intercept or forwarded to the host with guest pointers made host
/// ones.
///
/// # Safety
///
/// `vm` and `cpu` valid.
#[allow(clippy::too_many_lines, clippy::cognitive_complexity)]
pub(super) unsafe fn dispatch_bsd_at(vm: *mut Vm, cpu: *mut Cpu, num: i32, stack_skip: u64) -> i32 {
    use crate::cpu::{R8, R9, R10, RBP, RDI, RDX, RSI, RSP};
    use crate::mem::{addr_readable as rd, ld};
    let ok = crate::interp::STEP_OK as i32;
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let pid = libc::getpid();
        if num == 0 {
            // The number of an indirect call is its first argument, and a number carrying another class than
            // BSD's is not a BSD call.  Rosetta answers a class of its own this way (7): Apple's libd3dshared,
            // which Wine builds with the Game Porting Toolkit load, registers every region of 32-bit Windows code
            // with call 9 of it.  Stripped of its class that call is link, with the region's two ends for paths,
            // and its neighbours are unlink and chmod.  ocerz is not Rosetta and has none of these calls, so the
            // answer is the kernel's for a number it does not know.
            static SAID: [AtomicU8; 256] = [const { AtomicU8::new(0) }; 256];
            let whole = c.gpr[RDI as usize] as u32;
            let named_class = whole >> 24;
            if named_class != 0 && named_class != 2 {
                if (*vm).strace != 0 || (named_class != 7 && SAID[named_class as usize].load(Ordering::Relaxed) == 0) {
                    SAID[named_class as usize].store(1, Ordering::Relaxed);
                    diag!(
                        "ocerz: indirect system call {} has class {}, which is not BSD's{} -> ENOSYS rip={} rsi={} rdx={}\n",
                        Hx(u64::from(whole)),
                        named_class,
                        if named_class == 7 { " but Rosetta's own" } else { "" },
                        Hx(c.rip),
                        Hx(c.gpr[RSI as usize]),
                        Hx(c.gpr[RDX as usize])
                    );
                }
                ret_err(cpu, libc::ENOSYS as u64);
                return ok;
            }
            let real = (whole & 0xff_ffff) as i32;
            let r9_save = c.gpr[R9 as usize];
            c.gpr[RDI as usize] = c.gpr[RSI as usize];
            c.gpr[RSI as usize] = c.gpr[RDX as usize];
            c.gpr[RDX as usize] = c.gpr[R10 as usize];
            c.gpr[R10 as usize] = c.gpr[R8 as usize];
            c.gpr[R8 as usize] = r9_save;
            c.gpr[R9 as usize] = ld(c.gpr[RSP as usize] + stack_skip + 8, 8);
            return dispatch_bsd_at(vm, cpu, real, stack_skip + 8);
        }

        let e = if num >= 0 && (num as u64) < BSD_MAX && BSD_TABLE[num as usize].name.is_some() {
            Some(&BSD_TABLE[num as usize])
        } else {
            None
        };
        let Some(e) = e else {
            if !getenv_set(c"OCERZ_STRICT_SYSCALL") {
                static PROBED: [AtomicU8; BSD_MAX as usize] = [const { AtomicU8::new(0) }; BSD_MAX as usize];
                if num >= 0 && (num as u64) < BSD_MAX && PROBED[num as usize].swap(1, Ordering::Relaxed) == 0 {
                    diag!(
                        "ocerz: unimplemented BSD syscall num={} -> ENOSYS rip={} rdi={} rsi={} rdx={} r10={}\n",
                        num,
                        Hx(c.rip),
                        Hx(c.gpr[RDI as usize]),
                        Hx(c.gpr[RSI as usize]),
                        Hx(c.gpr[RDX as usize]),
                        Hx(c.gpr[R10 as usize])
                    );
                }
                ret_err(cpu, libc::ENOSYS as u64);
                return ok;
            }
            ocerz_fatal!(
                "unknown BSD syscall: class=2 num={} (no table entry) rip={} rdi={} rsi={} rdx={} r10={} ret={}\n",
                num,
                Hx(c.rip),
                Hx(c.gpr[RDI as usize]),
                Hx(c.gpr[RSI as usize]),
                Hx(c.gpr[RDX as usize]),
                Hx(c.gpr[R10 as usize]),
                Hx(ld(c.gpr[RSP as usize], 8))
            );
            return crate::interp::STEP_FATAL as i32;
        };
        let ename = e.name.unwrap_or("?");

        let mut a = [0u64; 8];
        a[0] = c.gpr[RDI as usize];
        a[1] = c.gpr[RSI as usize];
        a[2] = c.gpr[RDX as usize];
        a[3] = c.gpr[R10 as usize];
        a[4] = c.gpr[R8 as usize];
        a[5] = c.gpr[R9 as usize];
        if e.nargs > 6 {
            let rsp = c.gpr[RSP as usize];
            for i in 6..usize::from(e.nargs).min(8) {
                a[i] = ld(rsp + stack_skip + 8 * (i as u64 - 6 + 1), 8);
            }
        }
        let orig = a;
        {
            static FDLOG: AtomicI32 = AtomicI32::new(-1);
            let fdlog = exe_log(&FDLOG, c"OCERZ_FDOPLOG", c"OCERZ_FDOPLOG_EXE", true, false);
            if fdlog != 0 && matches!(num, 6 | 442 | 90 | 41 | 135 | 399) {
                diag!(
                    "ocerz: FD[{}] cpu#{} {} fd={} a1={} rip={}\n",
                    pid,
                    c.cpu_number as u32,
                    match num {
                        6 => "close",
                        442 => "guarded_close",
                        90 => "dup2",
                        41 => "dup",
                        135 => "socketpair",
                        _ => "close_nocancel",
                    },
                    orig[0] as i32,
                    Hx(orig[1]),
                    Hx(c.rip)
                );
            }
        }
        if crate::mem::mem_armed_any() != 0 {
            match num {
                3 | 396 | 153 | 414 | 29 | 403 => disarm_guest_buffer(cpu, orig[1], orig[2]),
                120 | 411 => disarm_guest_iov(cpu, orig[1], orig[2]),
                27 | 401 => {
                    if rd(orig[1] + 31) != 0 {
                        disarm_guest_iov(cpu, ld(orig[1] + 16, 8), u64::from(ld(orig[1] + 24, 4) as u32));
                    }
                }
                _ => {}
            }
        }
        let c = &mut *cpu;
        {
            static SCPU: AtomicI64 = AtomicI64::new(i64::MIN);
            let scpu = env_long(&SCPU, c"OCERZ_STRACE_CPU", -1);
            if i64::from(c.cpu_number as i32) == scpu {
                diag!(
                    "ocerz: SC[{}] cpu#{} bsd {}({}) a0={} a1={} a2={} rip={} gs={} gs18={} ic={}\n",
                    pid,
                    c.cpu_number as u32,
                    ename,
                    num,
                    Hx(a[0]),
                    Hx(a[1]),
                    Hx(a[2]),
                    Hx(c.rip),
                    Hx(c.gs_base),
                    Hx(if rd(c.gs_base + 0x18) != 0 { ld(c.gs_base + 0x18, 8) } else { 0 }),
                    Hx((*vm).insn_count)
                );
            }
        }
        {
            static WRLOG: AtomicI32 = AtomicI32::new(-1);
            let wrlog = exe_log(&WRLOG, c"OCERZ_MSGLOG", c"OCERZ_MSGLOG_EXE", false, false);
            if wrlog != 0 && matches!(num, 3 | 4 | 396 | 397) && a[2] == 64 && a[1] != 0 {
                let rq = ld(a[1], 4) as u32;
                let w = matches!(num, 4 | 397);
                let mut s = format!(
                    "ocerz: {}64[{}] cpu#{} fd={} req={} ic={}",
                    if w { "WR" } else { "RD" },
                    pid,
                    c.cpu_number as u32,
                    a[0] as i32,
                    Hx(u64::from(rq)),
                    Hx((*vm).insn_count)
                );
                if w && rq == 8 {
                    s.push_str(&format!(
                        " handle={} exit_code={}",
                        Hx(u64::from(ld(a[1] + 12, 4) as u32)),
                        Hx(u64::from(ld(a[1] + 16, 4) as u32))
                    ));
                }
                diag!("{}\n", s);
            }
        }
        if let Some(intercept) = e.intercept {
            let r = intercept(vm, cpu, &a);
            if r == crate::interp::STEP_FATAL as i32 {
                ocerz_fatal!("not yet supported: class=2 num={} name={}\n", num, ename);
                return crate::interp::STEP_FATAL as i32;
            }
            if r == ok && (*cpu).rflags & crate::cpu::CF != 0 {
                sysfail_note(cpu, num, (*cpu).gpr[crate::cpu::RAX as usize] as i32, &orig);
            }
            strace_bsd(vm, Some(e), num, &orig, cpu);
            return r;
        }

        for (i, v) in a.iter_mut().enumerate() {
            if e.ptr_mask & (1 << i) != 0 && *v != 0 {
                *v = g2h_u64(*v);
            }
        }
        let (mut err, mut ret2) = (0i32, 0u64);
        let ulocklog = env_set!(c"OCERZ_ULOCKLOG");
        if matches!(num, 515 | 516 | 544) && ulocklog {
            let myport = if c.gs_base != 0 { ld(c.gs_base + 0x18, 4) } else { 0 };
            let hs = mach2::mach_init::mach_thread_self();
            diag!(
                "ocerz: ULOCK[{}] cpu#{} {} op={} addr={} val={} gs18={} hostself={} {} caller={}\n",
                pid,
                c.cpu_number as u32,
                ename,
                Hx(orig[0]),
                Hx(orig[1]),
                Hx(orig[2]),
                Hx(myport),
                Hx(u64::from(hs)),
                if myport == u64::from(hs) { "MATCH" } else { "MISMATCH" },
                Hx(c.rip)
            );
        }
        if matches!(num, 363 | 369) && env_set!(c"OCERZ_KEVLOG") && orig[2] == 0 && orig[4] == 1 {
            diag!(
                "ocerz: KEVWAIT-ENTER[{}] num={} kq={}(=fd {}) nev={} timeout={} caller={}\n",
                pid,
                num,
                orig[0] as i64,
                orig[0] as i32,
                orig[4] as i64,
                Hx(orig[5]),
                Hx(c.rip)
            );
        }
        static BLOCKLOG: AtomicI32 = AtomicI32::new(-1);
        static BLOCKSEQ: AtomicU64 = AtomicU64::new(0);
        let blocklog = exe_log(&BLOCKLOG, c"OCERZ_BLOCKLOG", c"OCERZ_BLOCKLOG_EXE", false, true);
        let mut bseq = 0u64;
        let btrack =
            blocklog != 0 && matches!(num, 3 | 27 | 29 | 93 | 133 | 230 | 231 | 301 | 305 | 334 | 368 | 478 | 516);
        if btrack {
            bseq = BLOCKSEQ.fetch_add(1, Ordering::Relaxed) + 1;
            diag!(
                "ocerz: BLK-IN[{}] seq={} cpu#{} num={} a0={} a1={} a2={} rip={} ret0={} bt:{}\n",
                pid,
                bseq,
                c.cpu_number as u32,
                num,
                Hx(orig[0]),
                Hx(orig[1]),
                Hx(orig[2]),
                Hx(c.rip),
                Hx(ld(c.gpr[RSP as usize], 8)),
                fp_chain(c.gpr[RBP as usize], 8, false)
            );
        }
        static SOCKLOG: AtomicI32 = AtomicI32::new(-1);
        let socklog = exe_log(&SOCKLOG, c"OCERZ_SOCKLOG", c"OCERZ_SOCKLOG_EXE", false, false);
        let is_sock = matches!(num, 97 | 98 | 104 | 105 | 30 | 106);
        if socklog != 0 && is_sock {
            let mut ab = String::new();
            if matches!(num, 98 | 104) && a[1] != 0 && rd(a[1] + 1) != 0 {
                let fam = ld(a[1] + 1, 1) as u8;
                if fam == 2 && rd(a[1] + 7) != 0 {
                    let port = ((ld(a[1] + 2, 1) << 8) | ld(a[1] + 3, 1)) as u16;
                    let ip = ld(a[1] + 4, 4) as u32;
                    ab = format!(" AF_INET {}.{}.{}.{}:{}", ip & 0xff, (ip >> 8) & 0xff, (ip >> 16) & 0xff, (ip >> 24) & 0xff, port);
                } else if fam == 30 && rd(a[1] + 7) != 0 {
                    let port = ((ld(a[1] + 2, 1) << 8) | ld(a[1] + 3, 1)) as u16;
                    ab = format!(" AF_INET6 [..]:{port}");
                } else if fam == 1 {
                    ab = " AF_UNIX".into();
                } else {
                    ab = format!(" fam={fam}");
                }
            }
            diag!(
                "ocerz: SOCK[{}] {} fd={} a1={} a2={}{} len={}\n",
                pid,
                sock_name(num),
                a[0] as i32,
                Hx(a[1]),
                Hx(a[2]),
                ab,
                Hx(a[2])
            );
        }
        let reqlog = env_set!(c"OCERZ_REQLOG");
        let rtrack = reqlog && matches!(num, 4 | 121) && (matches!(orig[2], 8 | 16 | 64 | 80) || num == 121);
        c.block_nokick = i32::from(unstick_kickable(num) == 0);
        c.block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        c.block_what = num;
        let t0blk = c.block_since_ns;
        let mut r = crate::sys_raw::host_syscall(i64::from(num), &a, &raw mut ret2, &raw mut err);
        if err != 0 && r == libc::EFAULT as u64 && efault_disarm_retry(cpu, num) != 0 {
            r = crate::sys_raw::host_syscall(i64::from(num), &a, &raw mut ret2, &raw mut err);
        }
        if matches!(num, 334 | 423) && err != 0 && r == libc::EINTR as u64 && a[2] != 0 {
            r = semwait_kick_retry(cpu, num, a.as_mut_ptr(), &raw mut ret2, &raw mut err, t0blk);
        }
        let c = &mut *cpu;
        c.block_since_ns = 0;
        c.block_nokick = 0;
        {
            static FDLOG2: AtomicI32 = AtomicI32::new(-1);
            let fdlog2 = exe_log(&FDLOG2, c"OCERZ_FDOPLOG", c"OCERZ_FDOPLOG_EXE", true, false);
            if fdlog2 > 0 && err == 0 && num == 135 && orig[3] != 0 && rd(orig[3] + 7) != 0 {
                diag!(
                    "ocerz: FD[{}] cpu#{} socketpair -> {} {} rip={}\n",
                    pid,
                    c.cpu_number as u32,
                    ld(orig[3], 4) as i32,
                    ld(orig[3] + 4, 4) as i32,
                    Hx(c.rip)
                );
            }
            if fdlog2 > 0 && err == 0 && num == 3 && orig[2] == 16 && r == 16 && rd(orig[1] + 15) != 0 && ld(orig[1], 8) == 0 {
                diag!(
                    "ocerz: FD[{}] cpu#{} WAKEUP0 fd={} signaled={} rip={}\n",
                    pid,
                    c.cpu_number as u32,
                    orig[0] as i32,
                    Hx(ld(orig[1] + 8, 8)),
                    Hx(c.rip)
                );
            }
            if fdlog2 > 0 && err == 0 && matches!(num, 41 | 90 | 42) {
                diag!(
                    "ocerz: FD[{}] cpu#{} {} -> {} rip={}\n",
                    pid,
                    c.cpu_number as u32,
                    match num {
                        41 => "dup",
                        90 => "dup2",
                        _ => "pipe",
                    },
                    r as i32,
                    Hx(c.rip)
                );
            }
            if socklog != 0 && is_sock {
                diag!(
                    "ocerz: SOCK[{}]  -> {} ret={} err={}\n",
                    pid,
                    sock_name(num),
                    Hx(r),
                    if err != 0 { r as i32 } else { 0 }
                );
            }
        }
        sysfail_note(cpu, num, if err != 0 { r as i32 } else { 0 }, &orig);
        if err == 0 && matches!(num, 336 | 545) {
            proc_info_self_fixup(num, &orig);
        }
        {
            let robust = !env_set!(c"OCERZ_NO_ROBUST_ULOCK");
            let is_wait = matches!(num, 515 | 544);
            let unfair = orig[0] & 0xff == 2;
            let ownerdead = (err != 0 && r as i32 == 105) || (err == 0 && r as i64 == -105);
            if robust && is_wait && unfair && ownerdead && a[1] != 0 {
                let w = AtomicU32::from_ptr(a[1] as usize as *mut u32);
                let _ = w.compare_exchange(orig[2] as u32, 0, Ordering::Release, Ordering::Relaxed);
                if env_set!(c"OCERZ_ULOCKLOG") {
                    diag!(
                        "ocerz: ROBUST-ULOCK[{}] broke dead-owner lock addr={} owner={}\n",
                        pid,
                        Hx(orig[1]),
                        Hx(orig[2])
                    );
                }
                err = 0;
                r = -4i64 as u64;
            }
        }
        if env_set!(c"OCERZ_ULOCKLOG") && matches!(num, 515 | 544) {
            let sr = r as i64;
            let neg = sr < 0 && sr > -4096;
            if err != 0 || neg {
                let self_ = mach2::mach_init::mach_thread_self();
                diag!(
                    "ocerz: ULOCKW[{}] num={} op={} addr={} owner={} r={} err={} hostself={} rip={}\n",
                    pid,
                    num,
                    Hx(orig[0]),
                    Hx(orig[1]),
                    Hx(orig[2]),
                    sr,
                    err,
                    Hx(u64::from(self_)),
                    Hx(c.rip)
                );
            }
        }
        {
            if let Some(olog) = getenv(c"OCERZ_OPENLOG")
                && matches!(num, 5 | 398 | 463)
            {
                let pp = if num == 463 { a[1] } else { a[0] };
                if pp != 0 {
                    let path = cstr_bytes(pp as usize as *const c_char);
                    let ob = olog.to_bytes();
                    if ob.is_empty() || path.windows(ob.len()).any(|w| w == ob) {
                        diag!("ocerz: OPEN[{}] {} -> r={} err={}\n", pid, String::from_utf8_lossy(path), r, err);
                    }
                }
            }
            let nlog = env_set!(c"OCERZ_NETLOG");
            if nlog && num == 363 && a[1] != 0 && a[2] as i64 > 0 {
                let cl = a[1] as usize as *const u8;
                for i in 0..(a[2] as i64).min(8) as usize {
                    let k = cl.add(i * 32);
                    diag!(
                        "ocerz: KEVCH[{}] ident={} filter={} flags={}\n",
                        pid,
                        k.cast::<u64>().read_unaligned(),
                        k.add(8).cast::<i16>().read_unaligned(),
                        Hx(u64::from(k.add(10).cast::<u16>().read_unaligned()))
                    );
                }
            }
            if nlog && num == 363 && r as i64 > 0 && a[3] != 0 {
                let k = a[3] as usize as *const u8;
                diag!(
                    "ocerz: KEV[{}] n={} ident={} filter={} flags={} fflags={} data={}\n",
                    pid,
                    r,
                    k.cast::<u64>().read_unaligned(),
                    k.add(8).cast::<i16>().read_unaligned(),
                    Hx(u64::from(k.add(10).cast::<u16>().read_unaligned())),
                    Hx(u64::from(k.add(12).cast::<u32>().read_unaligned())),
                    k.add(16).cast::<i64>().read_unaligned()
                );
            }
            if nlog && matches!(num, 97 | 98 | 104 | 106 | 30 | 133 | 29 | 361 | 362 | 363 | 403 | 404 | 413) {
                diag!(
                    "ocerz: NET[{}] num={}({}) a0={} a1={} a2={} -> r={} err={}\n",
                    pid,
                    num,
                    bsd_name(num),
                    Hx(a[0]),
                    Hx(a[1]),
                    Hx(a[2]),
                    r,
                    err
                );
            }
        }
        if env_set!(c"OCERZ_SLOWBSD") {
            let el = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) - t0blk;
            if el > 1_500_000_000 {
                diag!(
                    "ocerz: SLOWBSD[{}] cpu#{} num={}({}) {}ms -> r={} err={}\n",
                    pid,
                    c.cpu_number as u32,
                    num,
                    bsd_name(num),
                    el / 1_000_000,
                    r,
                    err
                );
            }
        }
        {
            static PLOG: AtomicI64 = AtomicI64::new(i64::MIN);
            let plog = env_long(&PLOG, c"OCERZ_PREADLOG", -1);
            if plog >= 0 && matches!(num, 153 | 3) && orig[2] == plog as u64 {
                let b: Option<&[u8]> = if rd(orig[1]) != 0 {
                    Some(core::slice::from_raw_parts(crate::mem::ocerz_g2h(orig[1]).cast::<u8>(), 16))
                } else {
                    None
                };
                let byte = |i: usize| b.map_or(0, |b| b[i]);
                let text = b.map_or(String::new(), |b| {
                    let n = b.iter().position(|&x| x == 0).unwrap_or(16);
                    String::from_utf8_lossy(&b[..n]).into_owned()
                });
                diag!(
                    "ocerz: PREAD[{}] cpu#{} num={} fd={} off={} len={} -> r={} err={} bytes={:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x} {}\n",
                    pid,
                    c.cpu_number as u32,
                    num,
                    orig[0] as i32,
                    Hx(orig[3]),
                    orig[2],
                    r as i64,
                    if err != 0 { r as i32 } else { 0 },
                    byte(0),
                    byte(1),
                    byte(2),
                    byte(3),
                    byte(4),
                    byte(5),
                    byte(6),
                    byte(7),
                    text
                );
            }
            pagetrap_init();
            let (lo, hi) = (G_PAGETRAP_LO.load(Ordering::Relaxed), G_PAGETRAP_HI.load(Ordering::Relaxed));
            if hi != 0 && num == 197 && err == 0 && orig[3] & libc::MAP_FIXED as u64 == 0 && r < hi && lo < r + orig[1] {
                let d = format!(
                    " mmap-placed addr={} len={} prot={} flags={} fd={} -> {}",
                    Hx(orig[0]),
                    Hx(orig[1]),
                    Hx(orig[2]),
                    Hx(orig[3]),
                    orig[4] as i64,
                    Hx(r)
                );
                let d = to_cstring(d.as_bytes());
                pe_scan_print(cpu, c"PAGETRAP".as_ptr(), d.as_ptr());
            }
            static FDLOGN: AtomicI64 = AtomicI64::new(i64::MIN);
            let fdlog = env_long(&FDLOGN, c"OCERZ_FDLOG", -1);
            if fdlog >= 0
                && matches!(num, 3 | 4 | 153 | 154 | 189 | 339 | 199 | 95 | 6)
                && orig[0] as i64 >= fdlog
                && (orig[0] as i64) < 4096
            {
                let mut sz = -1i64;
                if matches!(num, 189 | 339) && err == 0 && rd(orig[1] + 104) != 0 {
                    sz = ld(orig[1] + 96, 8) as i64;
                }
                diag!(
                    "ocerz: FDLOG[{}] cpu#{} {} fd={} a1={} a2={} a3={} -> r={} err={}{}{}\n",
                    pid,
                    c.cpu_number as u32,
                    match num {
                        3 => "read",
                        4 => "write",
                        153 => "pread",
                        154 => "pwrite",
                        189 => "fstat",
                        339 => "fstat64",
                        199 => "lseek",
                        95 => "fsync",
                        _ => "close",
                    },
                    orig[0] as i32,
                    Hx(orig[1]),
                    Hx(orig[2]),
                    Hx(orig[3]),
                    r as i64,
                    if err != 0 { r as i32 } else { 0 },
                    if sz >= 0 { " st_size=" } else { "" },
                    if sz >= 0 { sz } else { 0 }
                );
            }
            if env_set!(c"OCERZ_KICKLOG") && err != 0 && r == 4 {
                diag!("ocerz: KICKRET[{}] cpu#{} bsd {} -> EINTR rip={}\n", pid, c.cpu_number as u32, num, Hx(c.rip));
            }
        }
        {
            static RD1N: AtomicI32 = AtomicI32::new(0);
            let rd1 = env_set!(c"OCERZ_MSGLOG");
            if rd1 && num == 3 && orig[2] == 1 && RD1N.load(Ordering::Relaxed) < 60 {
                RD1N.fetch_add(1, Ordering::Relaxed);
                diag!(
                    "ocerz: RD1[{}] cpu#{} fd={} -> r={} err={}\n",
                    pid,
                    c.cpu_number as u32,
                    orig[0] as i32,
                    r as i64,
                    if err != 0 { r as i32 } else { 0 }
                );
            }
            if rd1 && num == 3 && orig[2] == 64 && orig[1] != 0 && r == 64 {
                diag!(
                    "ocerz: RPLY[{}] cpu#{} fd={} err={} sz={} w2={} w3={}\n",
                    pid,
                    c.cpu_number as u32,
                    orig[0] as i32,
                    Hx(u64::from(ld(orig[1], 4) as u32)),
                    ld(orig[1] + 4, 4) as u32,
                    Hx(u64::from(ld(orig[1] + 8, 4) as u32)),
                    Hx(u64::from(ld(orig[1] + 12, 4) as u32))
                );
            }
        }
        if rtrack {
            diag!(
                "ocerz: REQW[{}] num={} fd={} len={} first={} -> r={} err={} rip={}\n",
                pid,
                num,
                orig[0] as i64,
                orig[2] as i64,
                Hx(if num == 4 && orig[1] != 0 { u64::from(ld(orig[1], 4) as u32) } else { 0 }),
                r as i64,
                err,
                Hx(c.rip)
            );
        }
        if btrack {
            diag!("ocerz: BLK-OUT[{}] seq={} num={} r={} err={}\n", pid, bseq, num, r as i64, err);
        }
        if env_set!(c"OCERZ_PIPELOG") {
            let isw = matches!(num, 4 | 397) && orig[2] <= 8;
            let isr = matches!(num, 3 | 396) && orig[2] <= 512;
            if isw || isr {
                let mut pst: libc::stat = core::mem::zeroed();
                if libc::fstat(orig[0] as i32, &raw mut pst) == 0 && pst.st_mode & libc::S_IFMT == libc::S_IFIFO {
                    diag!(
                        "ocerz: PIPE{}[{}] cpu#{} fd={} len={} -> r={} err={} ic={}\n",
                        if isw { "W" } else { "R" },
                        pid,
                        c.cpu_number as u32,
                        orig[0] as i64,
                        orig[2] as i64,
                        r as i64,
                        err,
                        Hx((*vm).insn_count)
                    );
                }
            } else if num == 363 && r != 0 {
                diag!(
                    "ocerz: PIPEKEV[{}] cpu#{} kq={} -> r={} err={} ic={}\n",
                    pid,
                    c.cpu_number as u32,
                    orig[0] as i64,
                    r as i64,
                    err,
                    Hx((*vm).insn_count)
                );
            }
        }
        if matches!(num, 362 | 363 | 369) && env_set!(c"OCERZ_KEVLOG") {
            kev_log(num, ename, &orig, r, err);
        }
        if err != 0 {
            ret_err(cpu, r);
        } else if e.dual_ret != 0 {
            ret_ok2(cpu, r, ret2);
        } else {
            ret_ok(cpu, r);
        }
        strace_bsd(vm, Some(e), num, &orig, cpu);
    }
    ok
}

/// Port of C `mach_trap_name` (src/syscall.c:6735).
pub(super) fn mach_trap_name(num: i32) -> Option<&'static str> {
    Some(match num {
        10 => "_kernelrpc_mach_vm_allocate_trap",
        11 => "_kernelrpc_mach_vm_purgable_control_trap",
        12 => "_kernelrpc_mach_vm_deallocate_trap",
        14 => "_kernelrpc_mach_vm_protect_trap",
        15 => "_kernelrpc_mach_vm_map_trap",
        16 => "_kernelrpc_mach_port_allocate_trap",
        18 => "_kernelrpc_mach_port_deallocate_trap",
        19 => "_kernelrpc_mach_port_mod_refs_trap",
        26 => "mach_reply_port",
        40 => "_kernelrpc_mach_port_get_attributes_trap",
        27 => "thread_self_trap",
        28 => "task_self_trap",
        29 => "host_self_trap",
        31 => "mach_msg_trap",
        33 => "semaphore_signal_trap",
        34 => "semaphore_signal_all_trap",
        36 => "semaphore_wait_trap",
        37 => "semaphore_wait_signal_trap",
        38 => "semaphore_timedwait_trap",
        43 => "mach_generate_activity_id",
        44 => "task_name_for_pid",
        45 => "task_for_pid",
        46 => "pid_for_task",
        47 => "mach_msg2_trap",
        50 => "thread_get_special_reply_port",
        76 => "_kernelrpc_mach_port_type_trap",
        77 => "_kernelrpc_mach_port_request_notification_trap",
        59 => "swtch_pri",
        60 => "swtch",
        61 => "thread_switch",
        89 => "mach_timebase_info_trap",
        90 => "mach_wait_until_trap",
        91 => "mk_timer_create_trap",
        92 => "mk_timer_destroy_trap",
        93 => "mk_timer_arm_trap",
        94 => "mk_timer_cancel_trap",
        95 => "mk_timer_arm_leeway_trap",
        _ => return None,
    })
}

/// C `OCERZ_SC_UNIVERSE_MAX` (src/syscall.c:6778).
pub(super) const SC_UNIVERSE_MAX: u64 = 16u64;

/// C `ocerz_sc_universe` (syscall.c:6780).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzScUniverse {
    pub uid_key: u64,
    pub address: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzScUniverse, uid_key) == 0);
    assert!(core::mem::offset_of!(OcerzScUniverse, address) == 8);
    assert!(core::mem::size_of::<OcerzScUniverse>() == 16);
    assert!(core::mem::align_of::<OcerzScUniverse>() == 8);
};

impl Default for OcerzScUniverse {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct ocerz_sc_universe[16] g_sc_universes` (src/syscall.c:6785).
pub(super) static G_SC_UNIVERSES: crate::util::RacyCell<[OcerzScUniverse; 16]> =
    // SAFETY: all-zero bytes are a valid `[OcerzScUniverse; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_sc_universes_lock` (src/syscall.c:6786).
pub(super) static G_SC_UNIVERSES_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `ocerz_sc_remember_universe` (src/syscall.c:6788): where the shared-cache universe `uid` was
/// mapped.
pub(super) fn sc_remember_universe(uid: u32, address: u64) {
    let key = u64::from(uid) + 1;
    let _g = locked(&G_SC_UNIVERSES_LOCK);
    // SAFETY: the table is guarded by the lock just taken.
    let t = unsafe { &mut *G_SC_UNIVERSES.get() };
    if let Some(u) = t.iter_mut().find(|u| u.uid_key == key) {
        u.address = address;
        return;
    }
    if let Some(u) = t.iter_mut().find(|u| u.uid_key == 0) {
        u.address = address;
        u.uid_key = key;
        return;
    }
    let u = &mut t[(uid % SC_UNIVERSE_MAX as u32) as usize];
    u.address = address;
    u.uid_key = key;
}

/// Port of C `ocerz_sc_find_universe` (src/syscall.c:6813).
pub(super) fn sc_find_universe(uid: u32) -> u64 {
    let key = u64::from(uid) + 1;
    let _g = locked(&G_SC_UNIVERSES_LOCK);
    // SAFETY: the table is guarded by the lock just taken.
    unsafe { (*G_SC_UNIVERSES.get()).iter().find(|u| u.uid_key == key).map_or(0, |u| u.address) }
}

/// Port of C `ocerz_host_region_is_device` (src/syscall.c:6829): whether host memory at `addr` is readable
/// shared or device memory (IOKit and the GPU's tags).
///
/// # Safety
///
/// `prot_out` null or writable.
pub unsafe fn host_region_is_device(addr: u64, prot_out: *mut i32) -> i32 {
    use mach2::vm_region::{VM_REGION_SUBMAP_INFO_COUNT_64, vm_region_submap_info_64};
    let (mut a, mut sz, mut depth) = (addr, 0u64, 0u32);
    // SAFETY: as in `region_basic`; per the contract for `prot_out`.
    unsafe {
        let mut info: vm_region_submap_info_64 = core::mem::zeroed();
        let mut cnt = VM_REGION_SUBMAP_INFO_COUNT_64;
        if mach2::vm::mach_vm_region_recurse(
            mach2::traps::mach_task_self(),
            &raw mut a,
            &raw mut sz,
            &raw mut depth,
            (&raw mut info).cast(),
            &raw mut cnt,
        ) != mach2::kern_return::KERN_SUCCESS
        {
            return 0;
        }
        if a > addr || addr - a >= sz {
            return 0;
        }
        if !prot_out.is_null() {
            *prot_out = info.protection;
        }
        let shared = matches!(info.share_mode, SM_SHARED | SM_TRUESHARED | SM_SHARED_ALIASED);
        let device = info.user_tag == mach2::vm_statistics::VM_MEMORY_IOKIT || info.user_tag == 81 || info.user_tag == 70;
        i32::from((shared || device) && info.protection & mach2::vm_prot::VM_PROT_READ != 0)
    }
}

/// Port of C `host_region_entry` (src/syscall.c:6848): the host map entry at or above `a`; 0 when none.
///
/// # Safety
///
/// The out-parameters writable.
pub(super) unsafe fn host_region_entry(a: u64, start: *mut u64, end: *mut u64, obj: *mut u32, prot: *mut i32) -> i32 {
    use mach2::vm_region::{VM_REGION_SUBMAP_SHORT_INFO_COUNT_64, vm_region_submap_short_info_64};
    let (mut addr, mut size, mut depth) = (a, 0u64, 0u32);
    // SAFETY: as in `region_basic`; per the contract.
    unsafe {
        let mut info: vm_region_submap_short_info_64 = core::mem::zeroed();
        let mut cnt = VM_REGION_SUBMAP_SHORT_INFO_COUNT_64;
        if mach2::vm::mach_vm_region_recurse(
            mach2::traps::mach_task_self(),
            &raw mut addr,
            &raw mut size,
            &raw mut depth,
            (&raw mut info).cast(),
            &raw mut cnt,
        ) != mach2::kern_return::KERN_SUCCESS
            || size == 0
        {
            return 0;
        }
        *start = addr;
        *end = addr + size;
        *obj = info.object_id;
        *prot = info.protection;
    }
    1
}

/// C `ALIAS_REG_MAX` (src/syscall.c).
pub(super) const ALIAS_REG_MAX: i64 = 4096;

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:6868:8)` (syscall.c:6868).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GAliasRegT {
    pub lo: u64,
    pub hi: u64,
    pub obj: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GAliasRegT, lo) == 0);
    assert!(core::mem::offset_of!(GAliasRegT, hi) == 8);
    assert!(core::mem::offset_of!(GAliasRegT, obj) == 16);
    assert!(core::mem::size_of::<GAliasRegT>() == 24);
    assert!(core::mem::align_of::<GAliasRegT>() == 8);
};

impl Default for GAliasRegT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:6868:8)[4096] g_alias_reg` (src/syscall.c:6868).
pub(super) static G_ALIAS_REG: crate::util::RacyCell<[GAliasRegT; 4096]> =
    // SAFETY: all-zero bytes are a valid `[GAliasRegT; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t g_alias_reg_n` (src/syscall.c:6869).
pub(super) static G_ALIAS_REG_N: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_alias_reg_next` (src/syscall.c:6869).
pub(super) static G_ALIAS_REG_NEXT: AtomicU32 = AtomicU32::new(0);

/// C `static pthread_mutex_t g_alias_reg_lock` (src/syscall.c:6870).
pub(super) static G_ALIAS_REG_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `alias_reg_add` (src/syscall.c:6872): a guest range aliased to host memory object `obj`, replacing
/// the ranges it covers (the oldest slot reused when full).
pub(super) fn alias_reg_add(lo: u64, hi: u64, obj: u32) {
    let _g = locked(&G_ALIAS_REG_LOCK);
    // SAFETY: the table is guarded by the lock just taken.
    let t = unsafe { &mut *G_ALIAS_REG.get() };
    let mut n = G_ALIAS_REG_N.load(Ordering::Relaxed);
    let mut i = 0;
    while i < n {
        if t[i as usize].lo >= lo && t[i as usize].hi <= hi {
            n -= 1;
            t[i as usize] = t[n as usize];
        } else {
            i += 1;
        }
    }
    let k = if (n as i64) < ALIAS_REG_MAX {
        n += 1;
        n - 1
    } else {
        G_ALIAS_REG_NEXT.fetch_add(1, Ordering::Relaxed) % ALIAS_REG_MAX as u32
    };
    G_ALIAS_REG_N.store(n, Ordering::Relaxed);
    t[k as usize] = GAliasRegT { lo, hi, obj };
}

/// Port of C `alias_reg_find` (src/syscall.c:6887).
pub(super) fn alias_reg_find(g: u64, obj: u32, any_obj: i32) -> i32 {
    let _g = locked(&G_ALIAS_REG_LOCK);
    let n = G_ALIAS_REG_N.load(Ordering::Relaxed) as usize;
    // SAFETY: the table is guarded by the lock just taken.
    let t = unsafe { &(&*G_ALIAS_REG.get())[..n] };
    i32::from(t.iter().any(|r| g >= r.lo && g < r.hi && (any_obj != 0 || (obj != 0 && r.obj == obj))))
}

/// C `alias_walk` (syscall.c:6897).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AliasWalk {
    pub hs: u64,
    pub he: u64,
    pub rlo: u64,
    pub rhi: u64,
    pub hobj: u32,
    pub robj: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(AliasWalk, hs) == 0);
    assert!(core::mem::offset_of!(AliasWalk, he) == 8);
    assert!(core::mem::offset_of!(AliasWalk, rlo) == 16);
    assert!(core::mem::offset_of!(AliasWalk, rhi) == 24);
    assert!(core::mem::offset_of!(AliasWalk, hobj) == 32);
    assert!(core::mem::offset_of!(AliasWalk, robj) == 36);
    assert!(core::mem::size_of::<AliasWalk>() == 40);
    assert!(core::mem::align_of::<AliasWalk>() == 8);
};

impl Default for AliasWalk {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `alias_reg_entry` (src/syscall.c:6899): the recorded alias holding `g` (of object `obj`, or any
/// when 0) into `w`.
///
/// # Safety
///
/// `w` writable.
pub(super) unsafe fn alias_reg_entry(g: u64, obj: u32, w: *mut AliasWalk) -> i32 {
    let _g = locked(&G_ALIAS_REG_LOCK);
    let n = G_ALIAS_REG_N.load(Ordering::Relaxed) as usize;
    // SAFETY: the table is guarded by the lock just taken; per the contract.
    unsafe {
        let t = &(&*G_ALIAS_REG.get())[..n];
        if let Some(r) = t.iter().find(|r| g >= r.lo && g < r.hi && (obj == 0 || r.obj == obj)) {
            (*w).rlo = r.lo;
            (*w).rhi = r.hi;
            (*w).robj = r.obj;
            return 1;
        }
    }
    0
}

/// Port of C `alias_page_ours_in` (src/syscall.c:6913): whether guest page `hpage` is an alias ocerz made of the
/// host memory now there, `w` caching the last entries looked at.
///
/// # Safety
///
/// `w` valid.
pub(super) unsafe fn alias_page_ours_in(hpage: u64, w: *mut AliasWalk) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let h = g2h_u64(hpage);
        if (hpage < (*w).rlo || hpage >= (*w).rhi) && alias_reg_entry(hpage, 0, w) == 0 {
            return 0;
        }
        if h < (*w).hs || h >= (*w).he {
            match host_entry(h) {
                Some((start, end, obj, _)) if start <= h => {
                    (*w).hs = start;
                    (*w).he = end;
                    (*w).hobj = obj;
                }
                _ => return 0,
            }
        }
        i32::from((*w).hobj != 0 && ((*w).robj == (*w).hobj || alias_reg_entry(hpage, (*w).hobj, w) != 0))
    }
}

/// Port of C `alias_page_ours` (src/syscall.c:6931).
pub(super) fn alias_page_ours(hpage: u64) -> i32 {
    let mut w = AliasWalk { hs: 0, he: 0, rlo: 0, rhi: 0, hobj: 0, robj: 0 };
    // SAFETY: a local walk record.
    unsafe { alias_page_ours_in(hpage, &raw mut w) }
}

/// Port of C `alias_page_taken` (src/syscall.c:6937): whether host page `hpage` holds guest memory that is not
/// an alias of ocerz's.
///
/// # Safety
///
/// `w` valid.
pub(super) unsafe fn alias_page_taken(hpage: u64, w: *mut AliasWalk) -> i32 {
    let mut p = hpage;
    while p < hpage + crate::mem::HOST_PAGE_SIZE {
        if crate::mem::ocerz_addr_prot(p) > 0 {
            // SAFETY: per the contract.
            return i32::from(unsafe { alias_page_ours_in(hpage, w) } == 0);
        }
        p += crate::mem::GUEST_PAGE_SIZE;
    }
    0
}

/// Port of C `alias_refresh_if_stale` (src/syscall.c:6947): an alias whose host memory object has been
/// replaced since it was made is made again.
///
/// # Safety
///
/// `vm` valid.
pub(super) unsafe fn alias_refresh_if_stale(vm: *mut Vm, pointer: u64) -> i32 {
    let off = env_set!(c"OCERZ_NO_ALIAS_REFRESH");
    let delta = g2h_u64(0);
    if off || delta == 0 || alias_reg_find(pointer, 0, 1) == 0 {
        return 0;
    }
    let Some((hs, he, hobj, hprot)) = host_entry(pointer) else { return 0 };
    if hs > pointer || hprot & mach2::vm_prot::VM_PROT_READ == 0 {
        return 0;
    }
    let win = 0x1000_0000u64;
    let mut a = if pointer - hs > win { pointer - win } else { hs };
    let end = if he - pointer > win { pointer + win } else { he };
    let mut i = 0;
    while i < 64 && a < end {
        let Some((ss, se, sobj, _)) = host_entry(a + delta) else { break };
        if se <= delta {
            break;
        }
        if ss <= a + delta && sobj != hobj && alias_reg_find(a, sobj, 0) != 0 {
            if env_set!(c"OCERZ_MIGTRACE") {
                diag!(
                    "ocerz: ALIAS-STALE[{}] pointer={} at {} alias shows object {}, host {}\n",
                    // SAFETY: getpid(2).
                    unsafe { libc::getpid() },
                    Hx(pointer),
                    Hx(a),
                    Hx(u64::from(sobj)),
                    Hx(u64::from(hobj))
                );
            }
            // SAFETY: per the contract.
            return unsafe { alias_raw_region_local(vm, pointer, 1) };
        }
        a = if ss > a + delta { ss - delta } else { se - delta };
        i += 1;
    }
    0
}

/// Port of C `ocerz_alias_raw_region` (src/syscall.c:6980).
///
/// # Safety
///
/// `vm` valid.
pub unsafe fn alias_raw_region(vm: *mut Vm, pointer: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe { alias_raw_region_local(vm, pointer, 0) }
}

/// Port of C `alias_raw_region` (src/syscall.c:6985): host memory the kernel placed in the low guest range
/// (an IOKit or shared-cache pointer) aliased at its own address in guest memory, so the guest can read it
/// there; 0 when it can, -1 otherwise.
///
/// # Safety
///
/// `vm` valid.
#[allow(clippy::too_many_lines)]
pub(super) unsafe fn alias_raw_region_local(vm: *mut Vm, pointer: u64, refresh: i32) -> i32 {
    use crate::mem::{HOST_PAGE_SIZE as HP, LOW_LIMIT, addr_readable as rd};
    if pointer == 0 {
        return -1;
    }
    let (kr, mut raddr, mut rsize, info) = region_basic(pointer);
    if kr != mach2::kern_return::KERN_SUCCESS || raddr > pointer || pointer - raddr >= rsize || rsize == 0 {
        return -1;
    }
    if g2h_u64(raddr) == raddr {
        return 0;
    }
    if raddr >= LOW_LIMIT || rsize > LOW_LIMIT - raddr {
        return -1;
    }
    // SAFETY: getpid(2).
    let pid = unsafe { libc::getpid() };
    if !env_set!(c"OCERZ_NO_ALIAS_CLIP") {
        let mut lo = pointer & !(HP - 1);
        let mut hi = lo + HP;
        let (rlo, rhi) = (raddr, raddr + rsize);
        let win = 0x1000_0000u64;
        let mut w = AliasWalk { hs: 0, he: 0, rlo: 0, rhi: 0, hobj: 0, robj: 0 };
        // SAFETY: a local walk record.
        unsafe {
            if alias_page_taken(lo, &raw mut w) != 0 {
                if env_set!(c"OCERZ_MIGTRACE") {
                    diag!("ocerz: ALIASCLIP[{}] pointer={} page taken readable={}\n", pid, Hx(pointer), rd(pointer));
                }
                return if rd(pointer) != 0 { 0 } else { -1 };
            }
            while lo > rlo && pointer - (lo - HP) <= win && alias_page_taken(lo - HP, &raw mut w) == 0 {
                lo -= HP;
            }
            while hi < rhi && hi + HP - pointer <= win && alias_page_taken(hi, &raw mut w) == 0 {
                hi += HP;
            }
        }
        if env_set!(c"OCERZ_MIGTRACE") {
            diag!(
                "ocerz: ALIASCLIP[{}] pointer={} region={}+{} -> {}..{}\n",
                pid,
                Hx(pointer),
                Hx(rlo),
                Hx(rhi - rlo),
                Hx(lo.max(rlo)),
                Hx(hi.min(rhi))
            );
        }
        raddr = lo.max(rlo);
        rsize = hi.min(rhi) - raddr;
    }
    let guest = raddr;
    let host_dst = g2h_u64(guest);
    if refresh == 0 && rd(guest) != 0 && rd(guest + rsize - 1) != 0 {
        return 0;
    }
    // SAFETY: per the contract; the alias replaces guest memory at a fixed place the kernel's region occupies.
    unsafe {
        invalidate_guest_mapping(vm, guest, rsize);
        let prot = info.protection & (libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC);
        if crate::mem::map_fixed(guest, rsize, prot) != crate::types::OK {
            return -1;
        }
        let mut dst = host_dst;
        let (mut curp, mut maxp) = (0, 0);
        crate::jit::jit_require_ordered(vm);
        let task = mach2::traps::mach_task_self();
        let kr = mach2::vm::mach_vm_remap(
            task,
            &raw mut dst,
            rsize,
            0,
            mach2::vm_statistics::VM_FLAGS_FIXED | mach2::vm_statistics::VM_FLAGS_OVERWRITE,
            task,
            raddr,
            0,
            &raw mut curp,
            &raw mut maxp,
            mach2::vm_inherit::VM_INHERIT_DEFAULT,
        );
        if kr != mach2::kern_return::KERN_SUCCESS || dst != host_dst {
            crate::mem::unmap(guest, rsize);
            return -1;
        }
        if let Some((ns, _, nobj, _)) = host_entry(host_dst)
            && ns <= host_dst
            && nobj != 0
        {
            alias_reg_add(guest, guest + rsize, nobj);
        }
        crate::mem::low_fill_host_holes();
        if env_set!(c"OCERZ_MIGTRACE") {
            diag!(
                "ocerz: SCALIAS pointer={} raw={} size={} shadow={} prot={}/{}\n",
                Hx(pointer),
                Hx(raddr),
                Hx(rsize),
                Hx(host_dst),
                curp,
                maxp
            );
        }
    }
    0
}

/// Port of C `ocerz_alias_raw_contiguous` (src/syscall.c:7058): every region contiguous with the one at
/// `pointer`, up to 64 MB, aliased.
///
/// # Safety
///
/// `vm` valid.
pub(super) unsafe fn alias_raw_contiguous(vm: *mut Vm, pointer: u64) -> i32 {
    let (kr, first, first_size, _) = region_basic(pointer);
    if kr != mach2::kern_return::KERN_SUCCESS || first > pointer || pointer - first >= first_size {
        return -1;
    }
    let mut pos = first;
    let limit = pos + 0x400_0000;
    let mut i = 0;
    while i < 4096 && pos < limit {
        let (kr, region, size, _) = region_basic(pos);
        if kr != mach2::kern_return::KERN_SUCCESS || region != pos || size == 0 || size > limit - pos {
            break;
        }
        // SAFETY: per the contract.
        if unsafe { alias_raw_region(vm, pos) } != 0 {
            return -1;
        }
        pos += size;
        i += 1;
    }
    if crate::mem::addr_readable(pointer) != 0 { 0 } else { -1 }
}

/// Port of C `mig_vm_refuse_taken` (src/syscall.c:7097): a mach_vm_allocate/map reply placing memory over
/// guest memory in the low range is turned into KERN_NO_SPACE, the host memory given back.
pub(super) fn mig_vm_refuse_taken(reply_buf: u64, size: u64) {
    use crate::mem::{GUEST_PAGE_SIZE as GP, LOW_LIMIT, ld, ocerz_st as st};
    let off = env_set!(c"OCERZ_NO_VMMAP_TAKEN");
    let haddr = ld(reply_buf + 0x24, 8);
    if off || crate::mem::LOW_BASE.load(Ordering::Relaxed) == 0 || size == 0 || haddr >= LOW_LIMIT || size > LOW_LIMIT - haddr {
        return;
    }
    let mut p = haddr & !(GP - 1);
    while p < haddr + size {
        if crate::mem::ocerz_addr_committed(p) == 1 {
            // SAFETY: the kernel's own allocation for this reply, which the guest never sees.
            unsafe { mach2::vm::mach_vm_deallocate(mach2::traps::mach_task_self(), haddr, size) };
            st(reply_buf + 0x20, 4, mach2::kern_return::KERN_NO_SPACE as u64);
            st(reply_buf + 0x24, 8, 0);
            return;
        }
        p += GP;
    }
}

/// Port of C `host_range_shared` (src/syscall.c:7115): whether a host range about to be moved into the guest
/// can be seen by anyone else.  Moving it used to switch the whole process to ordered memory, on the grounds
/// that a mach VM reply may hand over memory shared with another process.  Most do not: libsystem_trace maps a
/// private 256 KB buffer (tag VM_MEMORY_GENEALOGY) and a read-only copy-on-write table that way, in nearly every
/// program that logs, so a single-threaded SQLite run went ordered for them and took 0.62 s where plain takes
/// 0.45 (Rosetta 0.30).  A region that is private (or aliased only within this task), empty, or copy-on-write
/// without write permission has no other observer, nor has a hole; anything else still asks for ordered memory,
/// as does a range that cannot be inspected.  OCERZ_NO_REMAP_PLAIN=1 asks for it on every relocation again.
pub(super) fn host_range_shared(mut addr: u64, size: u64) -> i32 {
    if env_set!(c"OCERZ_NO_REMAP_PLAIN") {
        return 1;
    }
    let end = addr + size;
    while addr < end {
        let (kr, a, sz, ei) = region_extended(addr);
        if kr != mach2::kern_return::KERN_SUCCESS || sz == 0 {
            return 1;
        }
        if a >= end {
            break;
        }
        let mut private = matches!(ei.share_mode, SM_PRIVATE | SM_PRIVATE_ALIASED | SM_EMPTY);
        if !private && ei.share_mode == SM_COW {
            let (kr, b, _, bi) = region_basic(a);
            if kr != mach2::kern_return::KERN_SUCCESS {
                return 1;
            }
            private = b == a && bi.max_protection & mach2::vm_prot::VM_PROT_WRITE == 0;
        }
        if !private {
            return 1;
        }
        addr = a + sz;
    }
    0
}

/// Port of C `mig_vm_reply_relocate` (src/syscall.c:7165): memory a MIG VM reply placed outside guest memory
/// moved into it (or claimed in place), the reply's address rewritten.
///
/// # Safety
///
/// `vm` valid; `reply_buf` the guest's reply.
#[allow(clippy::too_many_lines)]
pub(super) unsafe fn mig_vm_reply_relocate(vm: *mut Vm, reply_buf: u64, preserve_address: i32, requested_size: u64, alignment: u64) {
    use crate::mem::{LOW_LIMIT, TOP_LO, ld, ocerz_st as st};
    let haddr = ld(reply_buf + 0x24, 8);
    let (alo, ahi) = (crate::mem::ARENA_LO.load(Ordering::Relaxed), crate::mem::ARENA_HI.load(Ordering::Relaxed));
    if haddr == 0 || (haddr >= alo && haddr < ahi) {
        return;
    }
    if crate::cache::ocerz_cache_region(haddr as usize) != 0 {
        return;
    }
    let low_base = crate::mem::LOW_BASE.load(Ordering::Relaxed) != 0;
    let identity = g2h_u64(haddr) == haddr;
    if low_base && haddr >= LOW_LIMIT && haddr < TOP_LO && identity && crate::mem::ocerz_addr_committed(haddr) == 1 {
        return;
    }
    if preserve_address != 0 && identity {
        return;
    }
    let (kr, raddr, rsize, info) = region_basic(haddr);
    if kr != mach2::kern_return::KERN_SUCCESS || raddr > haddr {
        return;
    }
    let mut rend = raddr + rsize;
    let mut nregions = 1;
    if requested_size == 0 {
        for _ in 0..4096 {
            let (kr, na, ns, _) = region_basic(rend);
            if kr != mach2::kern_return::KERN_SUCCESS || na != rend {
                break;
            }
            rend += ns;
            nregions += 1;
        }
    }
    let size = if requested_size != 0 { (requested_size + 0x3fff) & !0x3fff } else { rend - haddr };
    if size == 0 || size > u64::MAX - haddr {
        return;
    }
    if getenv_set(c"OCERZ_MACHMSG") {
        diag!(
            "ocerz: MIGRELOC id={} haddr={} raddr={} first_rsize={} coalesced_size={} nregions={} prot={}\n",
            ld(reply_buf + 0x14, 4) as u32,
            Hx(haddr),
            Hx(raddr),
            Hx(rsize),
            Hx(size),
            nregions,
            info.protection
        );
    }
    let mut keep_address = preserve_address != 0 || (low_base && haddr < LOW_LIMIT && size <= LOW_LIMIT - haddr);
    let mut gaddr = 0u64;
    // SAFETY: per the contract.
    unsafe {
        if keep_address {
            gaddr = haddr;
            invalidate_guest_mapping(vm, gaddr, size);
            if crate::mem::map_claim_region(gaddr, size, libc::PROT_READ | libc::PROT_WRITE) != crate::types::OK {
                if preserve_address != 0 {
                    return;
                }
                keep_address = false;
            }
        }
        if !keep_address {
            gaddr = if alignment != 0 {
                crate::mem::map_anywhere_aligned(size, libc::PROT_READ | libc::PROT_WRITE, alignment)
            } else {
                crate::mem::map_donate(size)
            };
            if gaddr == 0 {
                return;
            }
            invalidate_guest_mapping(vm, gaddr, size);
        }
        let host_dst = g2h_u64(gaddr);
        let mut dst = host_dst;
        let (mut curp, mut maxp) = (0, 0);
        if host_range_shared(haddr, size) != 0 {
            crate::jit::jit_require_ordered(vm);
        }
        let task = mach2::traps::mach_task_self();
        let kr = mach2::vm::mach_vm_remap(
            task,
            &raw mut dst,
            size,
            0,
            mach2::vm_statistics::VM_FLAGS_FIXED | mach2::vm_statistics::VM_FLAGS_OVERWRITE,
            task,
            haddr,
            0,
            &raw mut curp,
            &raw mut maxp,
            mach2::vm_inherit::VM_INHERIT_DEFAULT,
        );
        if kr != mach2::kern_return::KERN_SUCCESS || dst != host_dst {
            crate::mem::unmap(gaddr, size);
            return;
        }
        if env_set!(c"OCERZ_MIGTRACE") {
            let id = ld(reply_buf + 0x14, 4) as u32;
            diag!(
                "ocerz: MIGMOVE id={} host={} size={} guest={} host_dst={} prot={}/{}\n",
                id,
                Hx(haddr),
                Hx(size),
                Hx(gaddr),
                Hx(host_dst),
                curp,
                maxp
            );
            let scan_size = size.min(0x20_0000);
            let mut found = 0;
            let mut off = 0u64;
            while off + 8 <= scan_size && found < 32 {
                let value = ld(gaddr + off, 8);
                if value >= haddr && value < haddr + size {
                    diag!("ocerz: MIGSELF id={} off={} value={} delta={}\n", id, Hx(off), Hx(value), Hx(value - haddr));
                    found += 1;
                }
                off += 8;
            }
        }
        if !keep_address {
            mach2::vm::mach_vm_deallocate(task, haddr, size);
        }
        st(reply_buf + 0x24, 8, gaddr);
        if (*vm).strace != 0 {
            diag!("ocerz: mig_vm relocate host={} size={} -> guest={}\n", Hx(haddr), Hx(size), Hx(gaddr));
        }
    }
}

/// Port of C `ocerz_reply_relocate_ool` (src/syscall.c:7306): out-of-line memory of a complex reply that the
/// kernel placed in host memory copied into guest memory, the descriptor rewritten.
pub(super) fn reply_relocate_ool(reply_buf: u64, recv_size: u32, trap: i32) {
    use crate::mem::{ld, ocerz_st as st};
    let bits = ld(reply_buf, 4) as u32;
    if bits & 0x8000_0000 == 0 {
        return;
    }
    let mut sz = ld(reply_buf + 4, 4) as u32;
    if recv_size != 0 && recv_size < sz {
        sz = recv_size;
    }
    let sz = u64::from(sz);
    let dcnt = ld(reply_buf + 0x18, 4) as u32;
    if dcnt == 0 || dcnt > 4096 {
        return;
    }
    let rlog = getenv_set(c"OCERZ_MACHMSG");
    let ooltrace = getenv_set(c"OCERZ_OOLTRACE");
    let reply_id = ld(reply_buf + 0x14, 4) as u32;
    // SAFETY: getpid(2).
    let pid = unsafe { libc::getpid() };
    let mut off = 0x1cu64;
    for _ in 0..dcnt {
        if off + 12 > sz {
            break;
        }
        let type_ = ld(reply_buf + off + 11, 1) as u8;
        match type_ {
            0 => {
                off += 12;
                continue;
            }
            4 => {
                off += 16;
                continue;
            }
            1..=3 => {
                if off + 16 > sz {
                    break;
                }
                let ool_addr = ld(reply_buf + off, 8);
                let ool_n = ld(reply_buf + off + 12, 4) as u32;
                let mut raw_descriptor = [0u8; 16];
                // SAFETY: the descriptor's 16 bytes in the guest's reply.
                unsafe {
                    core::ptr::copy_nonoverlapping(crate::mem::ocerz_g2h(reply_buf + off).cast::<u8>(), raw_descriptor.as_mut_ptr(), 16);
                }
                let bytes = if type_ == 2 { u64::from(ool_n) * 4 } else { u64::from(ool_n) };
                // SAFETY: a lookup of the address only.
                let host_owned = ool_addr != 0
                    && unsafe { crate::mem::host_in_guest_reservation(ool_addr as usize as *const c_void) } == 0
                    && crate::cache::ocerz_cache_region(ool_addr as usize) == 0;
                if rlog {
                    diag!(
                        "ocerz: REPLY-OOL(t{})[{}] type={} ool_addr={} bytes={} host={}\n",
                        trap,
                        pid,
                        type_,
                        Hx(ool_addr),
                        Hx(bytes),
                        i32::from(host_owned)
                    );
                }
                if host_owned && bytes != 0 {
                    let gb = if bytes <= OOL_COPY_MAX {
                        crate::mem::ocerz_map_anywhere((bytes + 0x3fff) & !0x3fff, libc::PROT_READ | libc::PROT_WRITE)
                    } else {
                        0
                    };
                    if gb != 0 {
                        // SAFETY: the kernel's out-of-line region of `bytes`, copied into the new guest memory.
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                ool_addr as usize as *const u8,
                                crate::mem::ocerz_g2h(gb).cast::<u8>(),
                                bytes as usize,
                            );
                        }
                        st(reply_buf + off, 8, gb);
                        if ooltrace {
                            diag!(
                                "ocerz: OOLTRACE-COPY(t{})[{}] id={} type={} gb={}..{} bytes={}\n",
                                trap,
                                pid,
                                reply_id,
                                type_,
                                Hx(gb),
                                Hx(gb + bytes),
                                Hx(bytes)
                            );
                        }
                    } else {
                        st(reply_buf + off, 8, 0);
                        st(reply_buf + off + 12, 4, 0);
                    }
                    // SAFETY: the descriptor as received, and the region the kernel mapped for it.
                    unsafe { release_received_ool(raw_descriptor.as_ptr().cast(), type_, ool_addr, bytes, i32::from(gb != 0)) };
                }
                off += 16;
                continue;
            }
            _ => {}
        }
        if ooltrace {
            diag!(
                "ocerz: OOLTRACE-BREAK(t{})[{}] id={} off={} type={} (remaining desc left raw)\n",
                trap,
                pid,
                reply_id,
                Hx(off),
                ld(reply_buf + off + 11, 1) as u8
            );
        }
        break;
    }
}

/// Port of C `ocerz_reply_alias_iokit` (src/syscall.c:7378): pointers an IOKit reply (ids 2900-2999) carries
/// into host memory in the low range aliased in guest memory, so the guest can follow them.
///
/// # Safety
///
/// `vm` valid.
pub(super) unsafe fn reply_alias_iokit(vm: *mut Vm, reply_buf: u64, recv_size: u32) {
    use crate::mem::{HOST_PAGE_SIZE as HP, LOW_LIMIT, ld};
    if crate::mem::LOW_BASE.load(Ordering::Relaxed) == 0 || reply_buf == 0 {
        return;
    }
    let reply_id = ld(reply_buf + 0x14, 4) as u32;
    if !(2900..=2999).contains(&reply_id) {
        return;
    }
    let mut sz = u64::from(ld(reply_buf + 4, 4) as u32);
    if recv_size != 0 && sz > u64::from(recv_size) {
        sz = u64::from(recv_size);
    }
    sz = sz.min(0x200);
    let alog = getenv_set(c"OCERZ_MACHLEAK");
    // SAFETY: getpid(2).
    let pid = unsafe { libc::getpid() };
    let mut tries = 0;
    let mut off = 0x20u64;
    while off + 8 <= sz && tries < 8 {
        let v = ld(reply_buf + off, 8);
        if v < 0x100_0000 || v >= LOW_LIMIT {
            off += 4;
            continue;
        }
        if v & 0xfff != 0 {
            let inner = !env_set!(c"OCERZ_NO_IOKIT_INNER_PTR");
            let mut dprot = 0;
            // SAFETY: a local out-parameter.
            if !inner || v & 7 != 0 || unsafe { host_region_is_device(v, &raw mut dprot) } == 0 {
                off += 4;
                continue;
            }
            let sp = crate::mem::ocerz_addr_prot(v);
            if sp > 0 && alias_page_ours(v & !(HP - 1)) == 0 {
                if env_set!(c"OCERZ_MIGTRACE") {
                    diag!(
                        "ocerz: IOKIT-COLLIDE[{}] id={} off={} pointer={}: the guest has its own memory there\n",
                        pid,
                        reply_id,
                        Hx(off),
                        Hx(v)
                    );
                }
                off += 4;
                continue;
            }
        }
        let slot_prot = crate::mem::ocerz_addr_prot(v);
        if alog {
            let (raw_kr, raw, raw_size, raw_info) = region_basic(v);
            diag!(
                "ocerz: IOKIT-CANDIDATE[{}] id={} off={} addr={} slot_prot={} raw_kr={} raw={}+{} raw_prot={}\n",
                pid,
                reply_id,
                Hx(off),
                Hx(v),
                slot_prot,
                raw_kr,
                Hx(raw),
                Hx(raw_size),
                if raw_kr == mach2::kern_return::KERN_SUCCESS { raw_info.protection } else { -1 }
            );
        }
        if slot_prot >= 0 && slot_prot & libc::PROT_READ != 0 {
            // SAFETY: per the contract.
            unsafe { alias_refresh_if_stale(vm, v) };
            off += 4;
            continue;
        }
        tries += 1;
        // SAFETY: per the contract.
        let rc = unsafe { alias_raw_region(vm, v) };
        if alog {
            diag!("ocerz: IOKIT-ALIAS[{}] id={} off={} addr={} rc={}\n", pid, reply_id, Hx(off), Hx(v), rc);
        }
        off += 4;
    }
}

/// Port of C `ocerz_vmmsg_trace` (src/syscall.c:7447): OCERZ_VMMSG's dump of a mach VM request or reply.
///
/// # Safety
///
/// `phase` a C string.
pub(super) unsafe fn vmmsg_trace(phase: *const c_char, msg: u64, size_limit: u32) {
    use crate::mem::ld;
    if !getenv_set(c"OCERZ_VMMSG") || msg == 0 {
        return;
    }
    let id = ld(msg + 0x14, 4) as u32;
    let vm_ids = ((4800..=4826).contains(&id) || (4900..=4926).contains(&id)) && !matches!(id, 4815 | 4816 | 4915 | 4916);
    if !vm_ids && !(10050..=10054).contains(&id) && !(10150..=10154).contains(&id) {
        return;
    }
    let mut size = ld(msg + 4, 4) as u32;
    if size == 0 && (10050..=10054).contains(&id) {
        size = 0x90;
    }
    if size_limit != 0 && size > size_limit {
        size = size_limit;
    }
    let size = u64::from(size.min(0x90));
    // SAFETY: per the contract.
    let mut s = format!(
        "ocerz: VMMSG-{}[{}] id={} bits={} size={}",
        unsafe { cs(phase) },
        // SAFETY: getpid(2).
        unsafe { libc::getpid() },
        id,
        Hx(ld(msg, 4)),
        Hx(size)
    );
    let mut off = 0x18;
    while off + 8 <= size {
        s.push_str(&format!(" +{}={}", Hx(off), Hx(ld(msg + off, 8))));
        off += 8;
    }
    diag!("{}\n", s);
}

/// Port of C `thread_act_emulate` (src/syscall.c:7478): thread_get_state (3603), thread_suspend (3605) and
/// thread_resume (3606) on a guest thread, answered by ocerz with the guest's registers; 1 when answered.
///
/// # Safety
///
/// `cpu` valid; `buf` the guest's message buffer of `rcv_size`.
pub(super) unsafe fn thread_act_emulate(cpu: *mut Cpu, buf: u64, id: u32, rcv_size: u32) -> i32 {
    use crate::cpu::{RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
    use crate::mem::{ld, ocerz_st as st};
    let off = getenv_set(c"OCERZ_NO_THREADACT");
    let need = if id == 3603 { 40 + 44 * 4 + 8 } else { 36 + 8 };
    if off || rcv_size < need {
        return 0;
    }
    let port = ld(buf + 8, 4) as u32;
    let reply_port = ld(buf + 12, 4) as u32;
    let mut stv = [0u32; 44];
    let mut cnt = 0u32;
    let kr: i32;
    // SAFETY: per the contract.
    unsafe {
        if id == 3605 {
            kr = crate::vm::vm_thread_suspend(cpu, port);
        } else if id == 3606 {
            kr = crate::vm::vm_thread_resume(port);
        } else {
            let flavor = ld(buf + 32, 4) as u32;
            let want = ld(buf + 36, 4) as u32;
            let mut g = [0u64; 16];
            let (mut rip, mut rfl) = (0u64, 0u64);
            if (flavor != 4 && flavor != 7) || crate::vm::vm_thread_regs(port, g.as_mut_ptr(), &raw mut rip, &raw mut rfl) < 0 {
                return 0;
            }
            let s: [u64; 21] = [
                g[RAX as usize],
                g[RBX as usize],
                g[RCX as usize],
                g[RDX as usize],
                g[RDI as usize],
                g[RSI as usize],
                g[RBP as usize],
                g[RSP as usize],
                g[8],
                g[9],
                g[10],
                g[11],
                g[12],
                g[13],
                g[14],
                g[15],
                rip,
                rfl | crate::cpu::FLAG_FIXED1,
                0x2b,
                0,
                0,
            ];
            let mut at = 0usize;
            if flavor == 7 {
                stv[0] = 4;
                stv[1] = 42;
                at = 2;
            }
            for (k, v) in s.iter().enumerate() {
                stv[at + 2 * k] = *v as u32;
                stv[at + 2 * k + 1] = (*v >> 32) as u32;
            }
            cnt = at as u32 + 42;
            kr = if want < cnt { mach2::kern_return::KERN_INVALID_ARGUMENT } else { mach2::kern_return::KERN_SUCCESS };
        }
        if kr < 0 {
            return 0;
        }
        let size = u64::from(if id == 3603 && kr == mach2::kern_return::KERN_SUCCESS { 40 + cnt * 4 } else { 36 });
        st(buf, 4, 0x1200);
        st(buf + 4, 4, size);
        st(buf + 8, 4, 0);
        st(buf + 12, 4, u64::from(reply_port));
        st(buf + 16, 4, 0);
        st(buf + 20, 4, u64::from(id + 100));
        st(buf + 24, 8, 0x0000_0001_0000_0000);
        st(buf + 32, 4, u64::from(kr as u32));
        if size > 36 {
            st(buf + 36, 4, u64::from(cnt));
            for i in 0..cnt as u64 {
                st(buf + 40 + 4 * i, 4, u64::from(stv[i as usize]));
            }
        }
        st(buf + size, 4, 0);
        st(buf + size + 4, 4, 8);
        mach_ret(cpu, MACH_KERN_SUCCESS);
    }
    1
}

/// Port of C `guest_vm_allocate_apply` (src/syscall.c:7535): vm_allocate in the guest's own task.
///
/// # Safety
///
/// `vm` valid.
pub(super) unsafe fn guest_vm_allocate_apply(vm: *mut Vm, addrp: u64, size: u64, flags: u64) -> i32 {
    use crate::mem::{map_claim_fixed, map_claim_region, mem_register_range};
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    let ok = crate::types::OK;
    // SAFETY: per the contract.
    unsafe {
        if flags & 1 == 0 {
            let want = if addrp != 0 { crate::mem::ld(addrp, 8) } else { 0 };
            memtrace(c"vm_alloc".as_ptr(), want, size, 0, flags as i32);
            invalidate_guest_mapping(vm, want, size);
            if want == 0
                || (map_claim_fixed(want, size, rw) != ok
                    && map_claim_region(want, size, rw) != ok
                    && (mem_register_range(want, want + size) != ok || map_claim_region(want, size, rw) != ok))
            {
                if (*vm).strace != 0 {
                    diag!(
                        "ocerz: mach_vm_allocate FIXED denied want={} size={} flags={}\n",
                        Hx(want),
                        Hx(size),
                        Hx(flags)
                    );
                }
                return MACH_KERN_NO_SPACE as i32;
            }
            return MACH_KERN_SUCCESS as i32;
        }
        let gaddr = crate::mem::ocerz_map_anywhere(size, rw);
        if gaddr == 0 {
            return MACH_KERN_NO_SPACE as i32;
        }
        invalidate_guest_mapping(vm, gaddr, size);
        if addrp != 0 {
            crate::mem::ocerz_st(addrp, 8, gaddr);
        }
    }
    MACH_KERN_SUCCESS as i32
}

/// Port of C `guest_vm_deallocate_apply` (src/syscall.c:7564).
///
/// # Safety
///
/// `vm` valid.
pub(super) unsafe fn guest_vm_deallocate_apply(vm: *mut Vm, addr: u64, size: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        memtrace(c"vm_dealloc".as_ptr(), addr, size, 0, 0);
        invalidate_guest_mapping(vm, addr, size);
    }
    crate::mem::unmap(addr, size);
    MACH_KERN_SUCCESS as i32
}

/// Port of C `guest_vm_protect_apply` (src/syscall.c:7572).
///
/// # Safety
///
/// `vm` valid.
pub(super) unsafe fn guest_vm_protect_apply(vm: *mut Vm, addr: u64, size: u64, prot: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        memtrace(c"vm_protect".as_ptr(), addr, size, prot, 0);
        invalidate_guest_mapping(vm, addr, size);
    }
    crate::mem::protect(addr, size, prot);
    MACH_KERN_SUCCESS as i32
}

/// Port of C `ocerz_guest_vm_allocate` (src/syscall.c:7580).
///
/// # Safety
///
/// `vm` valid; `addrp` a guest address of 8 writable bytes.
pub unsafe fn guest_vm_allocate(vm: *mut Vm, _cpu: *mut Cpu, task: u64, addrp: u64, size: u64, flags: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if task != u64::from(mach2::traps::mach_task_self()) {
            return mach2::vm::mach_vm_allocate(task as u32, crate::mem::ocerz_g2h(addrp).cast(), size, flags);
        }
        guest_vm_allocate_apply(vm, addrp, size, u64::from(flags as u32))
    }
}

/// Port of C `ocerz_guest_vm_deallocate` (src/syscall.c:7589).
///
/// # Safety
///
/// `vm` valid.
pub unsafe fn guest_vm_deallocate(vm: *mut Vm, _cpu: *mut Cpu, task: u64, addr: u64, size: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let me = mach2::traps::mach_task_self();
        if task != u64::from(me) {
            return mach2::vm::mach_vm_deallocate(task as u32, addr, size);
        }
        if crate::mem::mem_overlaps(addr, size) == 0 {
            invalidate_guest_mapping(vm, addr, size);
            return mach2::vm::mach_vm_deallocate(me, g2h_u64(addr), size);
        }
        guest_vm_deallocate_apply(vm, addr, size)
    }
}

/// Port of C `ocerz_guest_vm_protect` (src/syscall.c:7602).
///
/// # Safety
///
/// `vm` valid.
pub unsafe fn guest_vm_protect(vm: *mut Vm, _cpu: *mut Cpu, task: u64, addr: u64, size: u64, set_maximum: i32, prot: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let me = mach2::traps::mach_task_self();
        if task != u64::from(me) {
            return mach2::vm::mach_vm_protect(task as u32, addr, size, set_maximum, prot);
        }
        if crate::mem::mem_overlaps(addr, size) == 0 {
            invalidate_guest_mapping(vm, addr, size);
            return mach2::vm::mach_vm_protect(me, g2h_u64(addr), size, set_maximum, prot);
        }
        guest_vm_protect_apply(vm, addr, size, prot)
    }
}

/// Port of C `dispatch_mach` (src/syscall.c:7615).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dispatch_mach(vm: *mut Vm, cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port dispatch_mach")
}

/// C `OCERZ_LDT_MAX` (src/syscall.c:8673).
pub(super) const LDT_MAX: u64 = 8192u64;

/// C `ocerz_ldt_entry` (syscall.c:8674).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzLdtEntry {
    pub base: u64,
    pub limit: u32,
    pub access: u8,
    pub big: u8,
    pub is_long: u8,
    pub gran: u8,
    pub present: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzLdtEntry, base) == 0);
    assert!(core::mem::offset_of!(OcerzLdtEntry, limit) == 8);
    assert!(core::mem::offset_of!(OcerzLdtEntry, access) == 12);
    assert!(core::mem::offset_of!(OcerzLdtEntry, big) == 13);
    assert!(core::mem::offset_of!(OcerzLdtEntry, is_long) == 14);
    assert!(core::mem::offset_of!(OcerzLdtEntry, gran) == 15);
    assert!(core::mem::offset_of!(OcerzLdtEntry, present) == 16);
    assert!(core::mem::size_of::<OcerzLdtEntry>() == 24);
    assert!(core::mem::align_of::<OcerzLdtEntry>() == 8);
};

impl Default for OcerzLdtEntry {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct ocerz_ldt_entry[8192] g_ldt` (src/syscall.c:8683).
pub(super) static G_LDT: crate::util::RacyCell<[OcerzLdtEntry; 8192]> =
    // SAFETY: all-zero bytes are a valid `[OcerzLdtEntry; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/syscall.c:8685
/// C `static int g_ldt_next` (src/syscall.c:8685).
pub(super) static G_LDT_NEXT: AtomicI32 = AtomicI32::new(0);

/// C `static pthread_mutex_t g_ldt_lock` (src/syscall.c:8686).
pub(super) static G_LDT_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static volatile int g_ldt_installed` (src/syscall.c:8687).
pub(super) static G_LDT_INSTALLED: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_ldt_base` (src/syscall.c:8689).
pub fn ldt_base(sel: u32) -> u64 {
    todo!("port ocerz_ldt_base")
}

/// Port of C `ocerz_ldt_is_big` (src/syscall.c:8697).
pub fn ldt_is_big(sel: u32) -> i32 {
    todo!("port ocerz_ldt_is_big")
}

/// Port of C `ocerz_ldt_installed` (src/syscall.c:8705).
pub fn ldt_installed() -> i32 {
    todo!("port ocerz_ldt_installed")
}

/// Port of C `ocerz_ldt_is_long` (src/syscall.c:8710).
pub fn ldt_is_long(sel: u32) -> i32 {
    todo!("port ocerz_ldt_is_long")
}

/// Port of C `ocerz_ldt_install` (src/syscall.c:8718).
pub fn ldt_install(sel: u32, base: u64, limit: u32, access: u8, big: i32, is_long: i32, gran: i32) {
    todo!("port ocerz_ldt_install")
}

/// Port of C `ocerz_ldt_unpack` (src/syscall.c:8741).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ldt_unpack(d: u64, e: *mut OcerzLdtEntry) {
    todo!("port ocerz_ldt_unpack")
}

/// Port of C `ocerz_ldt_pack` (src/syscall.c:8753).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ldt_pack(e: *const OcerzLdtEntry) -> u64 {
    todo!("port ocerz_ldt_pack")
}

/// Port of C `ocerz_ldt_call` (src/syscall.c:8771).
pub fn ldt_call(num: i32, start: i32, descs: u64, count: i32) -> i64 {
    todo!("port ocerz_ldt_call")
}

/// Port of C `dispatch_machdep_ldt` (src/syscall.c:8821).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dispatch_machdep_ldt(cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port dispatch_machdep_ldt")
}

/// Port of C `dispatch_machdep` (src/syscall.c:8832).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dispatch_machdep(vm: *mut Vm, cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port dispatch_machdep")
}

/// Port of C `pe_scan_print` (src/syscall.c:8903).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pe_scan_print(cpu: *mut Cpu, tag: *const c_char, detail: *const c_char) {
    todo!("port pe_scan_print")
}

/// Port of C `writetrap_check` (src/syscall.c:8920).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn writetrap_check(cpu: *mut Cpu, num: i32) {
    todo!("port writetrap_check")
}

/// Port of C `pagetrap_init` (src/syscall.c:8961).
pub(super) fn pagetrap_init() {
    todo!("port pagetrap_init")
}

/// Port of C `pagetrap_check` (src/syscall.c:8973).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pagetrap_check(cpu: *mut Cpu, num: i32) {
    todo!("port pagetrap_check")
}

/// Port of C `peekguard` (src/syscall.c:8994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn peekguard(cpu: *mut Cpu, class: i32, num: i32, when: *const c_char) {
    todo!("port peekguard")
}

/// Port of C `ocerz_bigring_init` (src/syscall.c:9020).
pub fn bigring_init() {
    todo!("port ocerz_bigring_init")
}

/// Port of C `ocerz_bigring_dump` (src/syscall.c:9031).
pub fn bigring_dump() {
    todo!("port ocerz_bigring_dump")
}

/// Port of C `ocerz_bigring_push` (src/syscall.c:9048).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn bigring_push(cpu: *mut Cpu, e: *const CpuSysring) {
    todo!("port ocerz_bigring_push")
}

/// Port of C `sysring_enter` (src/syscall.c:9057).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sysring_enter(cpu: *mut Cpu, class: i32, num: i32) -> u32 {
    todo!("port sysring_enter")
}

/// Port of C `sysring_exit` (src/syscall.c:9071).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sysring_exit(cpu: *mut Cpu, at: u32, class: i32, num: i32) {
    todo!("port sysring_exit")
}

/// Port of C `restartable_bsd` (src/syscall.c:9108).
pub(super) fn restartable_bsd(num: i32) -> i32 {
    todo!("port restartable_bsd")
}

/// Port of C `ocerz_signals_restart` (src/syscall.c:9121).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn signals_restart(cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_signals_restart")
}

/// Port of C `ocerz_guest_syscall` (src/syscall.c:9141).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_syscall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_guest_syscall")
}

/// Port of C `ocerz_handle_syscall` (src/syscall.c:9152).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_handle_syscall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_handle_syscall")
}

/// The guest iovec array at `giov` copied with host base pointers, at most IOV_MAX of them.
fn iov_scratch(giov: u64, cnt: u64) -> [OcerzIovec; IOV_MAX as usize] {
    let mut scratch = [OcerzIovec { iov_base: 0, iov_len: 0 }; IOV_MAX as usize];
    let cnt = cnt.min(IOV_MAX) as usize;
    if cnt != 0 {
        // SAFETY: the guest's iovec array, as C read it.
        unsafe { core::ptr::copy_nonoverlapping(crate::mem::ocerz_g2h(giov).cast::<OcerzIovec>(), scratch.as_mut_ptr(), cnt) };
    }
    for v in &mut scratch[..cnt] {
        if v.iov_base != 0 {
            v.iov_base = g2h_u64(v.iov_base);
        }
    }
    scratch
}

/// Sleeps 2 ms, the period of the signal-wait loops.
fn wait_tick() {
    let ts = libc::timespec { tv_sec: 0, tv_nsec: 2_000_000 };
    // SAFETY: nanosleep(2).
    unsafe { libc::nanosleep(&raw const ts, core::ptr::null_mut()) };
}

/// Waits until a signal outside `suspend` is pending for `cpu` (host signals taken for it on the way), or the
/// guest is ending; that signal, cleared from pending when `clear`, or 0.
///
/// # Safety
///
/// `vm` and `cpu` valid.
unsafe fn suspend_loop(vm: *mut Vm, cpu: *mut Cpu, suspend: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let pending = atomic_u64(&raw mut (*cpu).sig_pending);
        loop {
            pending.fetch_or(u64::from(crate::vm::take_pending_async_sig_mask(async_accept(suspend)) >> 1), Ordering::SeqCst);
            let ready = pending.load(Ordering::SeqCst) & !suspend;
            if ready != 0 {
                return ready.trailing_zeros() as i32 + 1;
            }
            if atomic_i32(&raw mut (*vm).exited).load(Ordering::Acquire) != 0 || (*cpu).interrupt != 0 {
                return 0;
            }
            wait_tick();
        }
    }
}

/// Waits until a signal in `want` is pending (host signals for it taken on the way), and takes it; 0 when the
/// guest is ending first.
///
/// # Safety
///
/// `vm` and `cpu` valid.
unsafe fn sigwait_loop(vm: *mut Vm, cpu: *mut Cpu, want: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let pending = atomic_u64(&raw mut (*cpu).sig_pending);
        loop {
            pending.fetch_or(u64::from(crate::vm::take_pending_async_sig_mask(want << 1) >> 1), Ordering::SeqCst);
            let hit = pending.load(Ordering::SeqCst) as u32 & want;
            if hit != 0 {
                let got = hit.trailing_zeros() as i32 + 1;
                pending.fetch_and(!(1u64 << (got - 1)), Ordering::SeqCst);
                return got;
            }
            if atomic_i32(&raw mut (*vm).exited).load(Ordering::Acquire) != 0 || (*cpu).interrupt != 0 {
                return 0;
            }
            wait_tick();
        }
    }
}

/// A table entry of the BSD system calls.
const fn bsd(name: &'static str, nargs: u8, ptr_mask: u8, dual_ret: u8, intercept: Option<SysHandler>) -> OcerzBsdEntry {
    OcerzBsdEntry { name: Some(name), nargs, ptr_mask, dual_ret, intercept }
}

/// The name of BSD call `num`, or "?".
fn bsd_name(num: i32) -> &'static str {
    if num >= 0 && (num as u64) < BSD_MAX {
        BSD_TABLE[num as usize].name.unwrap_or("?")
    } else {
        "?"
    }
}

/// Whether the command-line summary holds `fx`.
fn summary_has(fx: &[u8]) -> bool {
    // SAFETY: the summary is written once at start-up.
    let s = cbuf(unsafe { &*crate::globals::CMDLINE_SUMMARY.get() });
    s.windows(fx.len()).any(|w| w == fx)
}

/// A log switch `name` narrowed by `exe` (an OCERZ_*_EXE variable) to the process whose command line holds its
/// value, as the C dispatcher's statics computed it.  With `retry`, an empty summary gives -1, computed again on
/// the next call; without, `exe` alone turns the switch on when `always` is set.
fn exe_log(cell: &AtomicI32, name: &core::ffi::CStr, exe: &core::ffi::CStr, retry: bool, always: bool) -> i32 {
    let v = cell.load(Ordering::Relaxed);
    if v >= 0 {
        return v;
    }
    let mut v = i32::from(getenv(name).is_some());
    if let Some(fx) = getenv(exe).filter(|f| !f.is_empty())
        && (v != 0 || always)
    {
        // SAFETY: as in `summary_has`.
        let empty = cbuf(unsafe { &*crate::globals::CMDLINE_SUMMARY.get() }).is_empty();
        v = if retry && empty { -1 } else { i32::from(summary_has(fx.to_bytes())) };
    }
    if v >= 0 {
        cell.store(v, Ordering::Relaxed);
    }
    v
}

/// An environment variable read once as a number (strtol base 0), or `default` when unset.
fn env_long(cell: &AtomicI64, name: &core::ffi::CStr, default: i64) -> i64 {
    const UNREAD: i64 = i64::MIN;
    let v = cell.load(Ordering::Relaxed);
    if v != UNREAD {
        return v;
    }
    let v = getenv(name).map_or(default, |e| crate::util::strtol0(e));
    cell.store(v, Ordering::Relaxed);
    v
}

/// The name of socket call `num` in SOCK lines.
fn sock_name(num: i32) -> &'static str {
    match num {
        97 => "socket",
        98 => "connect",
        104 => "bind",
        105 => "setsockopt",
        30 => "accept",
        _ => "listen",
    }
}

/// OCERZ_KEVLOG's report of a kevent call, from `dispatch_bsd_at` (src/syscall.c:6661).
fn kev_log(num: i32, ename: &str, orig: &[u64; 8], r: u64, err: i32) {
    use crate::mem::ld;
    static KEV_DUMPED: AtomicBool = AtomicBool::new(false);
    static KEV_POLL_SEEN: AtomicI32 = AtomicI32::new(0);
    // SAFETY: getpid(2).
    let pid = unsafe { libc::getpid() };
    if !KEV_DUMPED.swap(true, Ordering::Relaxed) {
        crate::dyld::dyld_dump_images();
    }
    let mut rh = [0u64; 8];
    // SAFETY: `rh` holds 8.
    let rn = unsafe { crate::vm::vm_riphist(rh.as_mut_ptr(), 8) };
    let (mut ts0, mut ts1) = (-1i64, -1i64);
    if num != 362 && orig[5] != 0 {
        ts0 = ld(orig[5], 8) as i64;
        ts1 = ld(orig[5] + 8, 8) as i64;
    }
    if num != 362 && orig[2] == 0 && orig[4] > 0 {
        KEV_POLL_SEEN.fetch_add(1, Ordering::Relaxed);
    }
    if KEV_POLL_SEEN.load(Ordering::Relaxed) == 400 && num != 362 {
        let mut rh32 = [0u64; 32];
        // SAFETY: `rh32` holds 32.
        let rn32 = unsafe { crate::vm::vm_riphist(rh32.as_mut_ptr(), 32) };
        let mut s = format!("ocerz: KEVSTACK[{}] kq={} late-poll frames:", pid, orig[0] as i64);
        for v in &rh32[..rn32 as usize] {
            s.push_str(&format!(" {}", Hx(*v)));
        }
        diag!("{}\n", s);
    }
    diag!(
        "ocerz: KEV[{}] {} kq={} nchanges={} nevents={} timeout={}.{:09} ret={} err={} caller={}\n",
        pid,
        ename,
        orig[0] as i64,
        orig[2] as i64,
        orig[4] as i64,
        ts0,
        ts1,
        r as i64,
        err,
        Hx(if rn != 0 { rh[0] } else { 0 })
    );
    if num != 362 && orig[1] != 0 && orig[2] != 0 {
        for i in 0..orig[2].min(4) {
            let ke = orig[1] + i * 32;
            diag!(
                "ocerz:   change ident={} filter={} flags={} fflags={}\n",
                Hx(ld(ke, 8)),
                ld(ke + 8, 2) as i16,
                Hx(ld(ke + 10, 2)),
                Hx(ld(ke + 12, 4))
            );
        }
    }
    if num != 362 && orig[3] != 0 && err == 0 && r as i64 > 0 {
        for i in 0..(r as i64).min(2) as u64 {
            let ke = orig[3] + i * 32;
            diag!(
                "ocerz:   EVENT ident={} filter={} flags={} fflags={} data={} udata={}\n",
                Hx(ld(ke, 8)),
                ld(ke + 8, 2) as i16,
                Hx(ld(ke + 10, 2)),
                Hx(ld(ke + 12, 4)),
                Hx(ld(ke + 16, 8)),
                Hx(ld(ke + 24, 8))
            );
        }
        for i in 0..r {
            let ke = orig[3] + i * 32;
            let kfl = ld(ke + 10, 2) as u16;
            let kfilt = ld(ke + 8, 2) as i16;
            if kfl & 0x8000 == 0 || kfilt != -1 {
                continue;
            }
            let kfd = ld(ke, 8) as i32;
            // SAFETY: fcntl(2), ioctl(2) and fstat(2) on a descriptor number, with local out-parameters.
            unsafe {
                let fl = libc::fcntl(kfd, libc::F_GETFL);
                let mut qn: i32 = -1;
                let _ = libc::ioctl(kfd, libc::FIONREAD, &raw mut qn);
                let mut kst: libc::stat = core::mem::zeroed();
                let st_ok = libc::fstat(kfd, &raw mut kst);
                diag!(
                    "ocerz: KEVGUARD[{}] EOF ident={} udata={} data={} getfl={} qread={} mode={} ino={}\n",
                    pid,
                    kfd,
                    Hx(ld(ke + 24, 8)),
                    Hx(ld(ke + 16, 8)),
                    Hx(fl as u32 as u64),
                    qn,
                    Hx(if st_ok == 0 { u64::from(kst.st_mode) } else { 0 }),
                    if st_ok == 0 { kst.st_ino } else { 0 }
                );
            }
        }
    }
}

/// C share modes of `vm_region` (mach/vm_region.h).
const SM_COW: u8 = 1;

const SM_PRIVATE: u8 = 2;

const SM_EMPTY: u8 = 3;

const SM_SHARED: u8 = 4;

const SM_TRUESHARED: u8 = 5;

const SM_PRIVATE_ALIASED: u8 = 6;

const SM_SHARED_ALIASED: u8 = 7;

/// mach_vm_region(VM_REGION_BASIC_INFO_64) at `addr`, the object port it returns released: the result, the
/// region's start and size, and its information.
pub(super) fn region_basic(addr: u64) -> (i32, u64, u64, mach2::vm_region::vm_region_basic_info_64) {
    use mach2::vm_region::{VM_REGION_BASIC_INFO_64, VM_REGION_BASIC_INFO_COUNT_64, vm_region_basic_info_64};
    let (mut a, mut sz) = (addr, 0u64);
    // SAFETY: all-zero is a valid record; mach_vm_region(3) fills it, and its count says how much room it has.
    unsafe {
        let mut info: vm_region_basic_info_64 = core::mem::zeroed();
        let mut cnt = VM_REGION_BASIC_INFO_COUNT_64;
        let mut obj: u32 = 0;
        let task = mach2::traps::mach_task_self();
        let kr = mach2::vm::mach_vm_region(
            task,
            &raw mut a,
            &raw mut sz,
            VM_REGION_BASIC_INFO_64,
            (&raw mut info).cast(),
            &raw mut cnt,
            &raw mut obj,
        );
        if obj != 0 {
            mach2::mach_port::mach_port_deallocate(task, obj);
        }
        (kr, a, sz, info)
    }
}

/// mach_vm_region(VM_REGION_EXTENDED_INFO) at `addr`, its object port released.
fn region_extended(addr: u64) -> (i32, u64, u64, mach2::vm_region::vm_region_extended_info) {
    use mach2::vm_region::{VM_REGION_EXTENDED_INFO, VM_REGION_EXTENDED_INFO_COUNT, vm_region_extended_info};
    let (mut a, mut sz) = (addr, 0u64);
    // SAFETY: as in `region_basic`.
    unsafe {
        let mut info: vm_region_extended_info = core::mem::zeroed();
        let mut cnt = VM_REGION_EXTENDED_INFO_COUNT;
        let mut obj: u32 = 0;
        let task = mach2::traps::mach_task_self();
        let kr = mach2::vm::mach_vm_region(
            task,
            &raw mut a,
            &raw mut sz,
            VM_REGION_EXTENDED_INFO,
            (&raw mut info).cast(),
            &raw mut cnt,
            &raw mut obj,
        );
        if obj != 0 {
            mach2::mach_port::mach_port_deallocate(task, obj);
        }
        (kr, a, sz, info)
    }
}

/// `host_region_entry` as a value: start, end, object and protection.
fn host_entry(a: u64) -> Option<(u64, u64, u32, i32)> {
    let (mut s, mut e, mut o, mut p) = (0u64, 0u64, 0u32, 0i32);
    // SAFETY: local out-parameters.
    (unsafe { host_region_entry(a, &raw mut s, &raw mut e, &raw mut o, &raw mut p) } != 0).then_some((s, e, o, p))
}
