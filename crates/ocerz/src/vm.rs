//! The master run loop and crash containment.
//!
//! ---- suspending a guest thread ----
//! JavaScriptCore's garbage collector suspends each mutator, reads its
//! registers with thread_get_state and scans its stack.  Handed to the host
//! kernel, thread_suspend froze the ocerz thread wherever it happened to be:
//! Safari's main thread stopped inside the translator holding jit_lock and
//! every other cpu, the collector included, then blocked on that lock for good -
//! and an x86 thread_get_state on an arm64 thread fails outright anyway.  So
//! a suspend of a thread running guest code reports done only once the target
//! holds no ocerz lock: parked at a safe point, inside a raw host wait, or
//! stopped by the kernel with its pc in a translated block, where the pinned
//! host registers are its guest registers.  Anywhere else - translator, C
//! helper, interpreter - it is let go and caught a moment later.
//!
//! ---- signals ----
//! ocerz emulates the guest's signal mask itself, so the HOST thread must never
//! block asynchronous signals: wineserver suspends and APC-kicks guest threads
//! with SIGUSR1 sent to the host thread, and a host mask that blocks it leaves
//! the thread "suspended" server-side forever (Steam's CEF browser deadlocked
//! that way, 2026-09-06).  XNU starts libdispatch workqueue threads with all
//! asynchronous signals blocked, and a pthread created from one inherits that
//! mask, so the mask is cleared whenever a host thread starts running guest
//! code.  Guest sigaction() is also mirrored onto the host for plain
//! asynchronous signals, because the HOST kernel decides what SIGPIPE does to
//! the process and its default is to kill it silently: wineserver ignores
//! SIGPIPE and relies on EPIPE, and without the mirror the whole server
//! vanished the first time a client died with a reply in flight.
//!
//! The host handler only marks the signal pending on the thread's cpu, and the
//! run loops deliver it between two steps, where the guest state is all in the
//! cpu, as well as after a system call.  Until 2026-10-14 only system calls and
//! bridged calls delivered: a thread spinning in a loop got one or two of 130
//! SIGALRMs, and under Wine the SuspendThread that Mono's collector sends a busy
//! thread waited for the loop to end.  A thread in translated code reaches the
//! run loop only when its blocks exit to it, so the handler also has the JIT
//! stop the loop the thread is in (ocerz_jit_signal_stop), and the dispatch stub
//! returns to the run loop while a signal the thread does not block is pending.
//! The dynamic test loop_signal pins it; OCERZ_NO_SIGNAL_STOP=1 goes back.
//!
//! ---- faults ----
//! The fault handler is where most of the emulation's hard edges meet.  A first
//! touch of a lazily-slid shared-cache data page unpacks it and retries.  Any
//! other fault while the translator is reading guest bytes (a decode, or a
//! stored translation's dependency check) abandons that read, before anything
//! that would take the JIT lock the translator already holds.  A raw host
//! pointer the guest was handed inline (IOSurface's per-client page, mapped
//! into the task by the kernel) is aliased at its guest address and retried.
//! An alignment fault in translated code means an ordered access
//! crossed a 16-byte boundary: the one access is hot-patched into an
//! alignment-checked arm and re-executed.  A host-stack RAS overflow means the
//! CALL's shadow push hit the stack guard before anything of the CALL ran, so
//! the CALL is interpreted and the JIT frame abandoned.  A store into a page
//! armed read-only because code was translated out of it IS the
//! self-modifying-code notification: grant write, drop the stale translations,
//! retry.  A plain-form access to the emulated commpage marks the block for
//! guarded retranslation.
//!
//! None of that applies to a fault that arrives from inside a bridged call.  In
//! native mode a guest call into a system library runs the host's own arm64 code
//! on a guest thread, so a bad pointer the guest handed strcpy faults in Apple's
//! code with no guest instruction to blame: delivering it to the guest would
//! raise an access violation at whatever rip the crossing trapped from, and a
//! JIT recovery would reconstruct guest state from a host pc that was never in
//! the arena.  Neither is resumable in any case - the thread is several native
//! frames deep in code ocerz can neither continue nor unwind - so a crossing in
//! flight is looked for before anything attributes the fault, and the process
//! stops there naming the library, symbol and signature, and which side of the
//! guest boundary the fault address fell on, which is what separates a bad
//! argument from the guest from a marshalling bug in ocerz.
//!
//! It is looked for after the recoveries that resume the faulting instruction,
//! though, and that order is load-bearing rather than incidental.  A guest that
//! writes into a page it has already executed faults on the write protection
//! that guards a translation, and it makes no difference whether the store came
//! from translated code or from a bridged memcpy: the page is invalidated and
//! the faulting instruction runs again, which a native frame can do perfectly
//! well since nothing has to be reconstructed.  Checking for a crossing first
//! would turn every self-modifying guest in native mode into a crash report.
//!
//! One fault inside native code is not an error at all, and is checked before
//! everything else: the native Swift runtime calling a guest Swift class's
//! destroy function when a native release drops an object's last reference.
//! The jump into guest memory faults on the instruction fetch, and
//! ocerz_objcbridge_swift_destroy_fault recognizes the destroy function from the
//! object in x20; the handler then resumes the thread in
//! ocerz_objcbridge_swift_destroy, which runs the guest function and returns to
//! the native caller, as src/objcclass.c explains.
//!
//! What is not recognised is handed to the guest as an access violation at the
//! faulting instruction rather than killing the thread: killing it leaves every
//! lock it held taken forever, and a V8 background job died that way holding a
//! JitPage mutex with its LocalHeap still Running, after which the renderer's GC
//! safepoint waited on it until the end of time.  SIGILL/SIGTRAP/SIGSYS are
//! routed through the crash reporter too - a jump to a garbage code pointer used
//! to kill the process silently, with a macOS .ips file as the only trace.  A
//! fatal in 32-bit guest code takes the whole process down on purpose: it
//! usually lands on a WoW64 thread, and leaving the process half-alive wedges
//! the guest's parent, which waits for the child forever.  The report's first
//! line names ocerz's own load address, so a host program counter in it can be
//! handed to atos -l and read as a function in ocerz.
//!
//! ---- the unstick monitor ----
//! A guest thread parks in a blocking host wait whose wakeup was lost (waiter/
//! waker alias, kevent edge), and an EINTR shake always revived the session by
//! hand.  The monitor automates it: any cpu inside one blocking host call for
//! more than 800 ms is kicked with a host signal deliberately installed without
//! SA_RESTART.  Only waits whose callers already loop on a spurious return are
//! kicked; a cpu in a read, recvmsg, poll or fcntl lock sets block_nokick and is
//! left alone, because those never return EINTR on their own and apps rightly do
//! not expect it.  OCERZ_UNSTICK_ALL=1 kicks those too.  A native-mode ulock wait
//! (bridge.c) sets block_sigonly instead: it is kicked only once a guest signal
//! is pending for it.  Any blocked cpu with a guest signal pending for 50 ms is
//! kicked, read and recvmsg included: that is a signal that landed between the
//! guest's last check and the kernel wait (or whose host handler restarted it),
//! and the EINTR lets its handler run; a call the handler asked to restart
//! (SA_RESTART) is made again rather than returning it (syscall.c).  A SIGUSR1
//! into a thread parked in read(), as wineserver suspends one, was lost about
//! once in thirty runs of tests/dynamic/thread_signal.c.  The same no-op handler
//! doubles as a context-synchronization event, so a thread spinning in JIT code
//! observes the stop-site patches made by ocerz_jit_request_stop.
//!
//! ---- diagnostics ----
//! SIGINFO is always armed and dumps every guest thread - host tid, rip/rsp, the
//! syscall it is blocked in, and its Windows-side stack - so a hung Wine process
//! can be inspected without attaching a debugger.  Reading that stack means
//! knowing where Wine keeps things: the TEB is in pthread TSD slot 6 with
//! NtTib.Self pointing back at it (the old test read it from rsp&~0xffff, which
//! is only true near the start of a thread and mid-stack mistook a real Windows
//! thread for a host worker), and the PE caller's registers sit in the syscall
//! frame at TEB+0x378 because Wine runs unix-side code on a separate stack.  A
//! Wine that switches gs between the TSD and the TEB itself leaves slot 6 empty,
//! so the TEB ocerz saw it install is used instead.  Each cpu also records its
//! host thread's TSD base, which is how a host thread_info answer is mapped back
//! to the guest thread it describes, and the asynchronous-signal handler records
//! a signal on the cpu of the thread that received it (see syscall.c).
//! OCERZ_WINEFAULTLOG prints the faulting thread's first TSD slots next to its
//! TEB, which tells a missing TEB from a wrong gs.
//! OCERZ_PORTDUMP names the conversation behind a lost-wakeup wedge; the
//! OCERZ_BTRACE freeze latch stops every block-entry ring once a cpu has entered
//! no guest block for 5 s while others keep running, which is the only
//! instrument that can see control flow that never leaves the code arena; and
//! OCERZ_PEEK answers the first question worth asking when a guest assertion
//! fires on a constant - was this global already wrong before the guest ran.
//! Backtraces deliberately include the callee-saved registers: "a register the
//! ABI says survives a call did not" is a whole class of emulation bug.
//! OCERZ_HOSTSIG_PROBE adds each thread's real host signal mask and pending set,
//! read by a SIGPROF handler on that thread, and the last 512 host signals the
//! process received with the thread and cpu each was recorded on; that is what
//! tells a signal that was blocked or went to the wrong thread from one that
//! arrived where it should and was lost afterwards.
//!
//! `OCERZ_GUESTPROF=<usec>` starts a sampler thread with the first registered
//! cpu.  At a jittered interval around that it suspends each guest thread the
//! kernel reports running, reads its host pc, and attributes to that place the
//! CPU time the thread used since the sampler last looked at it, not a count of
//! one: a thread that sleeps a millisecond at a time wakes on the same timer
//! ticks as the sampler, and counting samples billed winedevice's SDL poller
//! 39% of a core while it used 4.7%.  A pc inside a translated block counts
//! against that block's guest rip, anything else against the cpu's current
//! guest rip with the host symbol beside it and, when the thread is inside
//! ocerz_jit_exec_one, the form of the instruction being interpreted - opcode,
//! operand kinds, operand size and immediate, or the number of a syscall.  Every OCERZ_GUESTPROF_PERIOD seconds (10 by default)
//! it prints the translator's counts for the period (blocks translated, blocks
//! live, retirements, branch flips and the time spent translating), the images
//! the CPU went to - an unnamed one, which is Windows code under Wine, bucketed
//! by its 16 MB region - the hottest rips with their image, the hottest host
//! symbols and the hottest interpreted forms, then starts counting again.  A
//! process that ends before a period does reports what was counted at exit - an
//! atexit handler covers the host main thread, and the exit syscall reports
//! first on any other thread, because it leaves with _exit - which is what shows
//! where a Wine program's half second of startup goes.  The forms are
//! what found the Wine-only gaps: Steam's webhelper interpreted pinsrw from
//! memory for 15% of its samples because the emitter had no path for a memory
//! operand in the low shadow window.  OCERZ_GUESTPROF_HOT=1 samples, in each
//! period, only the thread that used the most CPU in the one before, and says
//! which: a game's frame rate follows its main thread, and the process-wide
//! figures mix that thread with the render thread and every worker.  The
//! sampler keeps the cpu registry locked while it samples: a thread that exits
//! frees its cpu, and reading a sampled thread's rip after letting go of the
//! registry crashed R.E.P.O.'s process.
//!
//! ---- threads and fork ----
//! The thread that runs this loop is a guest CPU like any other - for a dynamic
//! binary it is where main() itself runs - so it registers in the cpu registry;
//! without that, SIGINFO reported cpus=0 for a process whose main thread was
//! wedged.  Its FPCR is set from the guest's MXCSR rounding mode before any JIT
//! SSE op runs, because a worker inherits the host default.  The host mask is
//! cleared before sigsetjmp captures it, since every fault recovery siglongjmps
//! back and restores whatever was saved.  The same jump brings back a slow-path
//! call that returns after the JIT arena was flushed under it
//! (ocerz_vm_jit_escape), carrying the call's result into the loop as if the
//! step had returned it, and both this loop and ocerz_vm_call put the thread's
//! count of translated frames back to what it was at their recovery point,
//! since a jump skips the decrements.  A fork child drops the inherited
//! MAP_JIT arena: its pages read fine but executing them raises SIGBUS.
//!
//! ---- calling into guest code ----
//! ocerz_vm_call runs guest code to completion from C: libSystem's initializer
//! and every other one, +load methods, the callbacks objc registers with dyld,
//! and main.  It runs a copy of the thread's current cpu, so a register it does
//! not place keeps the caller's value, and it is done when the guest returns to
//! the sentinel address it was handed as its return address.  The copy records
//! the host pthread, port and thread id and starts with none of the suspend
//! state of the cpu it was copied from, and the outer cpu's port is hidden until
//! the call returns, because JavaScriptCore's collector finds a thread by its
//! port and the main thread used to answer with port 0.  The copy registers in
//! the cpu registry, the host mask is cleared, and the call installs its own
//! recovery point.  On the way out it unregisters, gives the outer cpu its port
//! back, and puts back the thread's previous recovery point and previous cpu, so
//! calls nest to any depth: guest code inside a native callback can call a
//! bridged function that calls another guest callback, and each level unwinds to
//! the state the level above it left.
//!
//! While the copy runs it is the thread's current cpu, so a host signal that
//! arrives meanwhile is recorded on the copy.  The copy therefore takes the
//! outer cpu's pending signals when it starts and hands back whatever it did not
//! deliver when it ends, with its signal counts; dropping the copy used to drop
//! those signals with it.  Code that saves a whole cpu around host work that runs
//! guest code - the dyld API's dlopen paths - puts it back with
//! ocerz_cpu_restore_saved rather than a struct copy, because a copy also rolls
//! back what the host signal handler and other threads wrote in the meantime.
//! That lost a wineserver suspend: Chromium's stack sampler suspends Steam's CEF
//! browser main thread every 100 ms, a SIGUSR1 that landed during a dlopen was
//! erased, the thread never reported its context, the sampler waited in
//! NtGetContextThread for good, and the server, which still counted the main
//! thread as suspended, never woke it for its own finished I/O (2026-10-02).
//! The restore keeps the live pending set and signal counts, terminate,
//! interrupt and suspend requests and the syscall ring, with host signals
//! blocked across the copy so none lands halfway through it.
//!
//! ocerz_vm_call_abi is the same call with the whole System V placement, for
//! native code calling a guest function, as native qsort calls a guest
//! comparator.  Integer arguments go in RDI..R9, floating-point ones in the low
//! half of XMM0..XMM7 with the high half zeroed, and stacked ones in an area
//! built below the stack top, so that at entry [RSP] is the sentinel, [RSP+8] is
//! the first stacked argument, and RSP is 8 modulo 16 as it is after a caller's
//! call.  It hands back RAX, RDX, XMM0 and XMM1, since only the callee's
//! signature says which carry the result, and reports whether the guest actually
//! returned or the process began exiting under it.  With nothing stacked that
//! frame is exactly the one ocerz_vm_call has always built, which is why both
//! are thin wrappers around one core rather than two copies of it: several of
//! the steps above are there because a real program broke without them, and a
//! second copy would be one fix behind the first the next time that happens.
//! ocerz_vm_call_swift_context is the third wrapper, for the one Swift
//! convention native code reaches guest code through: a heap object's destroy
//! function takes the object in the context register, which is R13 on x86-64,
//! and nothing else (src/objcclass.c).
//!
//! OCERZ_ICAP and OCERZ_PROFILE are read once, like the knobs beside them.  An
//! initializer enters guest code once, but a callback enters it once per
//! comparison, and a sort of a few thousand elements made tens of thousands of
//! entries that each called getenv twice.
//!
//! ---- attaching a native thread ----
//! In native mode a guest function pointer is called on threads ocerz never
//! started: libdispatch's workers, the thread a native pthread_create made for a
//! guest start routine, a framework's own run loop thread.  Such a thread cannot
//! enter guest code as it stands.  A guest call runs a copy of the thread's
//! current cpu on the guest stack that cpu points at, and this thread has neither,
//! while borrowing the main thread's cpu would put two threads' frames on one
//! guest stack and hand both the same gs.  ocerz_thread_attach gives it a
//! personality of its own the first time and the same one on every call after: a
//! cpu in the state the main thread's starts in, a 2 MB guest region holding its
//! stack and its thread block, and a place in the cpu registry, so a guest
//! thread_suspend, the unstick monitor and SIGINFO see it as they see any guest
//! thread.  All of it is allocated then, so a callback made once per comparison
//! allocates nothing.
//!
//! The thread block is ocerz's own layout, not x86 libpthread's.  In native mode
//! there is no x86 libpthread in the process: the guest's pthread calls are
//! bridged to the host's, which keeps its thread state in arm64 structures, so
//! nothing will ever read a pointer cookie or a TSD slot past gs, and writing them
//! would only invent state for a library that is not there.  What is kept is what
//! the main thread already gets from dyld.c: the word at gs points back at the
//! start of the block that holds it, and the host thread id sits just below gs,
//! so ocerz's own dumps and a guest reading its thread pointer off gs find every
//! thread shaped alike.  The stack is the rest of the region, below the block, and
//! RSP starts at its top on a 16-byte boundary.
//!
//! Every attach retires plain memory mode before its cpu runs a guest instruction,
//! exactly as starting a guest thread does in cache mode, and only the first one
//! finds anything to retire.  Plain forms are correct only while one thread
//! observes guest memory, and a native thread running a guest callback is a second
//! observer the JIT was never told about; missing it crashes nothing, it leaves two
//! threads racing on guest memory through code translated for one.
//!
//! ocerz_thread_detach removes a personality attach created and nothing else; on
//! the main thread, or on a thread ocerz started itself, it does nothing at all.
//! Those cpus belong to the VM or to the worker running their loop, and are not
//! attach's to unmap or free - freeing one would pull a cpu out from under a run
//! loop still using it.  Nor does it act while guest code runs on the thread.  A
//! guest call makes the thread's current cpu its own local copy until it returns,
//! so the attached cpu is current exactly when no call is in flight; a detach that
//! finds anything else current was made from inside a callback, is refused by
//! name, and leaves the personality attached rather than freeing a cpu in use.
//!
//! Teardown at thread exit is a pthread key destructor, and it trusts only its
//! argument.  A thread's __thread storage is freed by a key dyld created when the
//! image loaded, and keys are destroyed in creation order, so by the time ocerz's
//! later key runs, this file's thread variables read back as zero from a fresh
//! block (checked with a standalone probe, 2026-09-16).  So the key's value is the
//! record: attach looks there before building a second personality for a thread
//! whose thread storage is already gone, as when a guest destructor is called back
//! during the same exit, and teardown unregisters every cpu the dying thread
//! registered, not only the attached one, because a thread that leaves through
//! pthread_exit from inside a callback leaves the call's local copy registered with
//! nothing left to unregister it.  Teardown also frees the thread's thread-local
//! variable blocks, and the table behind gs that holds them, before the region that
//! table's slot sits in is unmapped: the slot is the only record of them, so a
//! program that starts and ends threads over and over would otherwise leave a block
//! per image behind every one.
//!
//! The sentinel return address is a page of int3 bytes at 0x500000000 when that
//! address is free, and 0xdeadca11, which nothing maps, when it is not.  The page
//! is asked for with the address as a hint and never with MAP_FIXED.  MAP_FIXED
//! replaces whatever is already there without a word, and in roughly one dynamic
//! run in five the host's own allocator had already put something at that
//! address, so the fill wrote breakpoint bytes over live ocerz memory.  Most of
//! the time the damage was silent.  When it landed on the JIT's block hash
//! chains, a later lookup followed a pointer of 0xcccccccccccccccc, faulted
//! inside the translator while it held the JIT lock, and the wild-fault path left
//! with the lock still held, so the thread then waited on itself forever.  In a
//! Wine process whose low-shadow block took 0x500000000 as its base, the same
//! fill turned guest address zero into a readable page and a guest null
//! dereference into a read of 0xcc.
//!
//! The choice between the two is made once for the process, under pthread_once.
//! It used to be a lazily set static, and two native callback threads making
//! their first guest call together could each see it unset: the first mapped
//! the page and chose 0x500000000, the second found that address taken and
//! chose 0xdeadca11, and whichever wrote last decided what every call compared
//! against.  A call that had pushed the other address as its return address then
//! never saw its guest return, and ran on into int3 bytes at 0x500000000 or into
//! the unmapped 0xdeadca11, a few times in a hundred runs of dispatch_apply_f
//! under the interpreter.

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
use crate::cpu::{R8, R9, R14, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use crate::cpu::{R10, R11, R12, R13, R15};
use crate::jit::Jit;
use crate::loader::Image;
use crate::mem::ocerz_st;
use crate::mem::{addr_readable as readable, h2g, host_in_guest_space, ocerz_addr_committed as committed};
use crate::mem::{addr_readable, ld};
use crate::recover::RecoverBuf;
use crate::types::{EUNSUP, OK};
use crate::util::{atomic_i32, atomic_ptr, atomic_u64, cond_wait_ns};
use crate::util::{getenv, locked, mutex_lock, mutex_unlock};
use core::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release, SeqCst};

/// C `OCERZ_PSC_COLS`.
pub const PSC_COLS: u64 = 32u64;

/// C `OcerzVM` (vm.h:44).
#[repr(C)]
#[derive(Debug)]
pub struct Vm {
    pub psc_gen: [u64; 32],
    pub cpu: Cpu,
    pub image: Image,
    pub jit: *mut Jit,
    pub exited: i32,
    pub exit_code: i32,
    pub trace: i32,
    pub strace: i32,
    pub jit_enabled: i32,
    pub jit_plain_mem: AtomicI32,
    pub jit_ordered_required: AtomicI32,
    pub insn_count: u64,
    pub stack_lo: u64,
    pub stack_hi: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(Vm, psc_gen) == 0);
    assert!(core::mem::offset_of!(Vm, cpu) == 256);
    assert!(core::mem::offset_of!(Vm, image) == 8480);
    assert!(core::mem::offset_of!(Vm, jit) == 9560);
    assert!(core::mem::offset_of!(Vm, exited) == 9568);
    assert!(core::mem::offset_of!(Vm, exit_code) == 9572);
    assert!(core::mem::offset_of!(Vm, trace) == 9576);
    assert!(core::mem::offset_of!(Vm, strace) == 9580);
    assert!(core::mem::offset_of!(Vm, jit_enabled) == 9584);
    assert!(core::mem::offset_of!(Vm, jit_plain_mem) == 9588);
    assert!(core::mem::offset_of!(Vm, jit_ordered_required) == 9592);
    assert!(core::mem::offset_of!(Vm, insn_count) == 9600);
    assert!(core::mem::offset_of!(Vm, stack_lo) == 9608);
    assert!(core::mem::offset_of!(Vm, stack_hi) == 9616);
    assert!(core::mem::size_of::<Vm>() == 9632);
    assert!(core::mem::align_of::<Vm>() == 16);
};

impl Default for Vm {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzGuestCall` (vm.h:84).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GuestCall {
    pub gpr: [u64; 6],
    pub xmm: [u64; 8],
    pub stack: [u64; 16],
    pub nstack: i32,
    pub rax: u64,
    pub xmm0: u64,
    pub rdx: u64,
    pub xmm1: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GuestCall, gpr) == 0);
    assert!(core::mem::offset_of!(GuestCall, xmm) == 48);
    assert!(core::mem::offset_of!(GuestCall, stack) == 112);
    assert!(core::mem::offset_of!(GuestCall, nstack) == 240);
    assert!(core::mem::offset_of!(GuestCall, rax) == 248);
    assert!(core::mem::offset_of!(GuestCall, xmm0) == 256);
    assert!(core::mem::offset_of!(GuestCall, rdx) == 264);
    assert!(core::mem::offset_of!(GuestCall, xmm1) == 272);
    assert!(core::mem::size_of::<GuestCall>() == 280);
    assert!(core::mem::align_of::<GuestCall>() == 8);
};

impl Default for GuestCall {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static OcerzVM * g_vm` (src/vm.c:381).
static G_VM: core::sync::atomic::AtomicPtr<Vm> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

thread_local! {
    /// C `static __thread OcerzCPU * g_cur_cpu` (src/vm.c:382).
    static G_CUR_CPU: core::cell::Cell<*mut Cpu> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

thread_local! {
    /// C `__thread const char * ocerz_internal_thread`.
    pub static INTERNAL_THREAD: core::cell::Cell<*const c_char> = const { core::cell::Cell::new(core::ptr::null()) };
}

/// C `OCERZ_MAX_CPUS` (src/vm.c:385).
const MAX_CPUS: u64 = 512u64;

/// C `static uint64_t g_image_slide` (src/vm.c:386).
static G_IMAGE_SLIDE: AtomicU64 = AtomicU64::new(0);

/// C `static OcerzCPU *[512] g_cpus` (src/vm.c:387).
static G_CPUS: crate::util::RacyCell<[*mut Cpu; 512]> =
    // SAFETY: all-zero bytes are a valid `[*mut Cpu; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_t[512] g_cpu_threads` (src/vm.c:388).
static G_CPU_THREADS: crate::util::RacyCell<[libc::pthread_t; 512]> =
    // SAFETY: all-zero bytes are a valid `[libc::pthread_t; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_cpus_n` (src/vm.c:389).
static G_CPUS_N: AtomicI32 = AtomicI32::new(0);

/// C `static pthread_mutex_t g_cpus_lock` (src/vm.c:390).
static G_CPUS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `uint64_t ocerz_exc_trap_rip`.
pub static EXC_TRAP_RIP: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_cxa_throw_rip`.
pub static CXA_THROW_RIP: AtomicU64 = AtomicU64::new(0);

/// C `static volatile int g_btrace_req` (src/vm.c:395).
static G_BTRACE_REQ: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/vm.c:396
/// C `static int g_btrace_on` (src/vm.c:396).
static G_BTRACE_ON: AtomicI32 = AtomicI32::new(-1);

/// C `static OcerzCPU * g_fork_surviving_cpu` (src/vm.c:397).
static G_FORK_SURVIVING_CPU: core::sync::atomic::AtomicPtr<Cpu> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_unstick_started` (src/vm.c:398).
static G_UNSTICK_STARTED: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_cpu_register` (src/vm.c:398): enters a cpu in the registry the profilers and SIGINFO walk.
///
/// # Safety
///
/// `cpu` must stay valid until `cpu_unregister`.
unsafe fn cpu_register(cpu: *mut Cpu) {
    // SAFETY: per the contract.
    let c = unsafe { &mut *cpu };
    c.slow_op = 0;
    if G_BTRACE_ON.load(Relaxed) < 0 {
        G_BTRACE_ON.store(i32::from(getenv(c"OCERZ_BTRACE").is_some()), Relaxed);
    }
    if c.btrace.is_null() && G_BTRACE_ON.load(Relaxed) > 0 {
        let n: u32 = 1 << 16;
        // SAFETY: calloc(3); the ring is freed with the cpu.
        c.btrace = unsafe { libc::calloc(n as usize, 8) }.cast();
        if !c.btrace.is_null() {
            c.btrace_n = 0;
            // SAFETY: the field is a live, aligned u32 that other threads read atomically.
            unsafe { AtomicU32::from_ptr(&raw mut c.btrace_mask) }.store(n - 1, Release);
        }
    }
    mutex_lock(&G_CPUS_LOCK);
    // SAFETY: the registry is read and written under G_CPUS_LOCK.
    let (cpus, threads) = unsafe { (&mut *G_CPUS.get(), &mut *G_CPU_THREADS.get()) };
    let n = G_CPUS_N.load(Relaxed) as usize;
    if cpus[..n].contains(&cpu) {
        static DUPS: AtomicU32 = AtomicU32::new(0);
        if getenv(c"OCERZ_CPUREG_LOG").is_some() {
            diag!(
                "ocerz: CPUREG dup #{} cpu={:p} (would have dangled)\n",
                DUPS.fetch_add(1, Relaxed) + 1,
                cpu
            );
        }
        mutex_unlock(&G_CPUS_LOCK);
        return;
    }
    if n < MAX_CPUS as usize {
        cpus[n] = cpu;
        // SAFETY: pthread_self(3).
        threads[n] = unsafe { libc::pthread_self() };
        G_CPUS_N.store(n as i32 + 1, Relaxed);
    }
    mutex_unlock(&G_CPUS_LOCK);
    // SAFETY: the cpu's VM lives for the process.
    unsafe {
        guestprof_start(c.vm);
        tier_start(c.vm);
    }
}

/// C `GP_SLOTS` (src/vm.c:434).
const GP_SLOTS: u64 = 1u64 << 16u64;

/// C `static uint64_t[65536] g_gp_key` (src/vm.c:435).
static G_GP_KEY: crate::util::RacyCell<[u64; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u64; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[65536] g_gp_cnt` (src/vm.c:436).
static G_GP_CNT: crate::util::RacyCell<[u32; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u32; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t[65536] g_gh_key` (src/vm.c:437).
static G_GH_KEY: crate::util::RacyCell<[u64; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u64; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[65536] g_gh_cnt` (src/vm.c:438).
static G_GH_CNT: crate::util::RacyCell<[u32; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u32; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_gp_samples` (src/vm.c:439).
static G_GP_SAMPLES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_gp_jit` (src/vm.c:439).
static G_GP_JIT: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t[65536] g_gf_key` (src/vm.c:440).
static G_GF_KEY: crate::util::RacyCell<[u64; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u64; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[65536] g_gf_cnt` (src/vm.c:441).
static G_GF_CNT: crate::util::RacyCell<[u32; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u32; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t[65536] g_go_key` (src/vm.c:442).
static G_GO_KEY: crate::util::RacyCell<[u64; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u64; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[65536] g_go_cnt` (src/vm.c:443).
static G_GO_CNT: crate::util::RacyCell<[u32; 65536]> =
    // SAFETY: all-zero bytes are a valid `[u32; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `gp_bump` (src/vm.c:440): adds `w` to `key`'s count in an open-addressed table.
fn gp_bump(keys: &mut [u64; GP_SLOTS as usize], cnts: &mut [u32; GP_SLOTS as usize], key: u64, w: u32) {
    let mask = GP_SLOTS as u32 - 1;
    let mut h = ((key.wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 48) as u32 & mask;
    for _ in 0..GP_SLOTS {
        let k = h as usize;
        if keys[k] == key {
            cnts[k] = cnts[k].wrapping_add(w);
            return;
        }
        if keys[k] == 0 {
            keys[k] = key;
            cnts[k] = w;
            return;
        }
        h = (h + 1) & mask;
    }
}

/// C `GpTop` (vm.c:456).
#[derive(Clone, Copy, Debug)]
pub struct GpTop {
    pub key: u64,
    pub cnt: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GpTop, key) == 0);
    assert!(core::mem::offset_of!(GpTop, cnt) == 8);
    assert!(core::mem::size_of::<GpTop>() == 16);
    assert!(core::mem::align_of::<GpTop>() == 8);
};

impl Default for GpTop {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `gp_top` (src/vm.c:458): the `top.len()` heaviest keys, heaviest first.
fn gp_top(keys: &[u64; GP_SLOTS as usize], cnts: &[u32; GP_SLOTS as usize], top: &mut [GpTop]) -> usize {
    let want = top.len();
    let mut n = 0;
    for i in 0..GP_SLOTS as usize {
        if keys[i] == 0 {
            continue;
        }
        let mut at = n.min(want);
        while at > 0 && top[at - 1].cnt < cnts[i] {
            at -= 1;
        }
        if at >= want {
            continue;
        }
        let last = if n < want { n } else { want - 1 };
        let mut k = last;
        while k > at {
            top[k] = top[k - 1];
            k -= 1;
        }
        top[at] = GpTop {
            key: keys[i],
            cnt: cnts[i],
        };
        if n < want {
            n += 1;
        }
    }
    n
}

/// C `static OcerzVM * g_gp_vm` (src/vm.c:485).
static G_GP_VM: core::sync::atomic::AtomicPtr<Vm> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static pthread_mutex_t g_gp_lock` (src/vm.c:486).
static G_GP_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static uint64_t g_gp_start` (src/vm.c:487).
static G_GP_START: AtomicU64 = AtomicU64::new(0);

/// Port of C `gp_report` (src/vm.c:488): one period of the guest profile.  The caller holds G_GP_LOCK.
fn gp_report(secs: f64) {
    // SAFETY: the profile tables are only touched under G_GP_LOCK, which the caller holds.
    let (gp_key, gp_cnt, gh_key, gh_cnt, gf_key, gf_cnt, go_key, go_cnt) = unsafe {
        (
            &mut *G_GP_KEY.get(),
            &mut *G_GP_CNT.get(),
            &mut *G_GH_KEY.get(),
            &mut *G_GH_CNT.get(),
            &mut *G_GF_KEY.get(),
            &mut *G_GF_CNT.get(),
            &mut *G_GO_KEY.get(),
            &mut *G_GO_CNT.get(),
        )
    };
    let pid = getpid();
    let samples = G_GP_SAMPLES.load(Relaxed);
    let jit = G_GP_JIT.load(Relaxed);
    let total = if samples != 0 { samples } else { 1 };
    let pct = |c: u64| 100.0 * c as f64 / total as f64;
    diag!(
        "ocerz: GUESTPROF[{}] {:.0}s cpu_ms={} translated={:.1}% runtime={:.1}%\n",
        pid,
        secs,
        samples / 1000,
        pct(jit),
        pct(samples - jit)
    );
    {
        static LAST: RacyCell<[u64; 5]> = RacyCell::new([0; 5]);
        // SAFETY: under G_GP_LOCK.
        let last = unsafe { &mut *LAST.get() };
        let (mut tr, mut live, mut ret, mut flip) = (0u64, 0u64, 0u64, 0u64);
        // SAFETY: the profiled VM lives for the process.
        unsafe {
            crate::jit::jit_prof_stats(
                G_GP_VM.load(Relaxed),
                &raw mut tr,
                &raw mut live,
                &raw mut ret,
                &raw mut flip,
            )
        };
        let ns = crate::jit::JIT_XLAT_NS.load(Relaxed);
        let rns = crate::jit::JIT_RETIRE_NS.load(Relaxed);
        diag!(
            "ocerz: GUESTPROF[{}]   jit translated={} live={} retires={} flips={} xlat_ms={} retire_ms={}\n",
            pid,
            tr.wrapping_sub(last[0]),
            live,
            ret.wrapping_sub(last[1]),
            flip.wrapping_sub(last[2]),
            ns.wrapping_sub(last[3]) / 1_000_000,
            rns.wrapping_sub(last[4]) / 1_000_000
        );
        *last = [tr, ret, flip, ns, rns];
    }
    let mut top = [GpTop::default(); 40];
    let n = gp_top(gp_key, gp_cnt, &mut top);
    for t in &top[..n] {
        let rip = t.key & !(1u64 << 63);
        let mut base = 0u64;
        // SAFETY: an address lookup in the loader's image list.
        let img = unsafe { crate::dyld::dyld_name_for_addr(rip, &raw mut base) };
        diag!(
            "ocerz: GUESTPROF[{}]   {:5.1}% {} rip={} {}+{}\n",
            pid,
            pct(u64::from(t.cnt)),
            if t.key >> 63 != 0 { "rt " } else { "jit" },
            Hx(rip),
            leaf_name(img).unwrap_or_else(|| "?".into()),
            Hx(rip.wrapping_sub(base))
        );
    }
    {
        struct Agg {
            img: Option<String>,
            lo: u64,
            jit: u64,
            rt: u64,
        }
        let mut agg: Vec<Agg> = Vec::new();
        for i in 0..GP_SLOTS as usize {
            if gp_key[i] == 0 {
                continue;
            }
            let rip = gp_key[i] & !(1u64 << 63);
            let mut base = 0u64;
            // SAFETY: as above.
            let img = leaf_name(unsafe { crate::dyld::dyld_name_for_addr(rip, &raw mut base) });
            let lo = if img.is_some() { 0 } else { rip >> 24 };
            let k = match agg.iter().position(|a| a.lo == lo && a.img == img) {
                Some(k) => k,
                None => {
                    if agg.len() == 48 {
                        continue;
                    }
                    agg.push(Agg { img, lo, jit: 0, rt: 0 });
                    agg.len() - 1
                }
            };
            if gp_key[i] >> 63 != 0 {
                agg[k].rt += u64::from(gp_cnt[i]);
            } else {
                agg[k].jit += u64::from(gp_cnt[i]);
            }
        }
        for i in 0..agg.len().min(12) {
            let best = (i..agg.len()).fold(i, |b, k| {
                if agg[k].jit + agg[k].rt > agg[b].jit + agg[b].rt {
                    k
                } else {
                    b
                }
            });
            agg.swap(i, best);
            let name = agg[i]
                .img
                .clone()
                .unwrap_or_else(|| format!("?{}", Hx(agg[i].lo << 24)));
            diag!(
                "ocerz: GUESTPROF[{}]   image {:5.1}% jit {:5.1}% rt {}\n",
                pid,
                pct(agg[i].jit),
                pct(agg[i].rt),
                name
            );
        }
    }
    let mut host = [GpTop::default(); 64];
    let hn = gp_top(gh_key, gh_cnt, &mut host);
    let mut agg: Vec<(*const c_void, String, u64)> = Vec::new();
    for h in &host[..hn] {
        // SAFETY: the C structure is plain data, for which all zero bytes are a value.
        let mut di: libc::Dl_info = unsafe { core::mem::zeroed() };
        let (mut sym, mut name) = (core::ptr::null::<c_void>(), "?".to_string());
        // SAFETY: dladdr(3) of an address into a live record.
        if unsafe { libc::dladdr(h.key as *const c_void, &raw mut di) } != 0 && !di.dli_sname.is_null() {
            sym = di.dli_saddr.cast_const();
            // SAFETY: dladdr's symbol names are NUL-terminated and static.
            name = unsafe { core::ffi::CStr::from_ptr(di.dli_sname) }
                .to_string_lossy()
                .into_owned();
        }
        match agg.iter().position(|a| a.0 == sym) {
            Some(k) => agg[k].2 += u64::from(h.cnt),
            None => agg.push((sym, name, u64::from(h.cnt))),
        }
    }
    for i in 0..agg.len().min(30) {
        let best = (i..agg.len()).fold(i, |b, k| if agg[k].2 > agg[b].2 { k } else { b });
        agg.swap(i, best);
        diag!("ocerz: GUESTPROF[{}]   host {:5.1}% {}\n", pid, pct(agg[i].2), agg[i].1);
    }
    let mut form = [GpTop::default(); 16];
    let fnn = gp_top(gf_key, gf_cnt, &mut form);
    const KC: [char; 8] = ['-', 'r', 'x', 's', 'm', 'i', 'M', '?'];
    for t in &form[..fnn] {
        let f = t.key;
        if (f & 0xffff) as u32 == crate::decode::OP_SYSCALL {
            diag!(
                "ocerz: GUESTPROF[{}]   interp {:5.1}% syscall {}\n",
                pid,
                pct(u64::from(t.cnt)),
                Hx(f >> 32)
            );
            continue;
        }
        let imm = if f >> 48 & 1 != 0 {
            format!(" {}", Hx(f >> 40 & 0xff))
        } else {
            String::new()
        };
        diag!(
            "ocerz: GUESTPROF[{}]   interp {:5.1}% {}{} {}{}{}/{}{}\n",
            pid,
            pct(u64::from(t.cnt)),
            if f >> 16 & 1 != 0 { "v" } else { "" },
            op_name_str((f & 0xffff) as u32),
            KC[(f >> 18 & 7) as usize],
            KC[(f >> 21 & 7) as usize],
            KC[(f >> 24 & 7) as usize],
            f >> 32 & 0xff,
            imm
        );
    }
    {
        // Translated time by x86 operation and operand place, then by host word within the costliest ones.
        const PLACE: [&str; 4] = ["", " [abs]", " [stack]", " [reg]"];
        let mut ok = vec![0u64; 4096];
        let mut oc = vec![0u32; 4096];
        let mut in_blocks: u64 = 0;
        let opkey = |g: u64| (g & 0xffff) | (g >> 32 & 3) << 16;
        for i in 0..GP_SLOTS as usize {
            if go_key[i] == 0 {
                continue;
            }
            in_blocks += u64::from(go_cnt[i]);
            let k = if go_key[i] >> 41 & 1 != 0 {
                0xfffff
            } else {
                opkey(go_key[i])
            };
            let mut h = (k as u32).wrapping_mul(2_654_435_761) as usize & 4095;
            while ok[h] != 0 && ok[h] != k + 1 {
                h = (h + 1) & 4095;
            }
            ok[h] = k + 1;
            oc[h] = oc[h].wrapping_add(go_cnt[i]);
        }
        let mut rank = 0;
        while rank < 26 && in_blocks != 0 {
            let mut best: Option<usize> = None;
            for h in 0..4096 {
                if ok[h] != 0 && best.is_none_or(|b| oc[h] > oc[b]) {
                    best = Some(h);
                }
            }
            let Some(best) = best.filter(|&b| oc[b] != 0) else {
                break;
            };
            let k = ok[best] - 1;
            let mut words = String::new();
            for _ in 0..5 {
                if k == 0xfffff {
                    break;
                }
                let (mut top, mut top_word, mut slot) = (0u32, 0u32, 0usize);
                for i in 0..GP_SLOTS as usize {
                    if go_key[i] != 0 && go_key[i] >> 41 & 1 == 0 && opkey(go_key[i]) == k && go_cnt[i] > top {
                        top = go_cnt[i];
                        top_word = (go_key[i] >> 16 & 0xff) as u32;
                        slot = i;
                    }
                }
                if top == 0 {
                    break;
                }
                words.push_str(&format!(" +{}:{:.1}%", top_word, pct(u64::from(top))));
                go_cnt[slot] = 0;
            }
            diag!(
                "ocerz: GUESTPROF[{}]   op {:5.1}% {}{}  words{}\n",
                pid,
                pct(u64::from(oc[best])),
                if k == 0xfffff {
                    "(block entry)".to_string()
                } else {
                    op_name_str((k & 0xffff) as u32)
                },
                if k == 0xfffff {
                    ""
                } else {
                    PLACE[(k >> 16 & 3) as usize]
                },
                words
            );
            oc[best] = 0;
            rank += 1;
        }
    }
    go_key.fill(0);
    go_cnt.fill(0);
    gf_key.fill(0);
    gf_cnt.fill(0);
    gp_key.fill(0);
    gp_cnt.fill(0);
    gh_key.fill(0);
    gh_cnt.fill(0);
    G_GP_SAMPLES.store(0, Relaxed);
    G_GP_JIT.store(0, Relaxed);
}

/// Port of C `guestprof_thread` (src/vm.c:678): the OCERZ_GUESTPROF sampler.
extern "C" fn guestprof_thread(arg: *mut c_void) -> *mut c_void {
    let vm = arg.cast::<Vm>();
    let us: u64 = getenv(c"OCERZ_GUESTPROF").map_or(1000, strtoul0) as u32 as u64;
    let us = if us < 100 { 1000 } else { us };
    let period = getenv(c"OCERZ_GUESTPROF_PERIOD")
        .map_or(10, strtoul0)
        .wrapping_mul(1_000_000_000);
    let start = G_GP_START.load(Relaxed);
    let mut next = start + period;
    #[derive(Clone, Copy, Default)]
    struct Seen {
        port: u32,
        cpu_us: u64,
        period_us: u64,
    }
    let mut seen = vec![Seen::default(); 256];
    let hot_only = getenv(c"OCERZ_GUESTPROF_HOT").is_some();
    let mut hot: u32 = 0;
    let mut pstart = start;
    let mut seed = start | 1;
    loop {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        // SAFETY: usleep(3).
        unsafe { libc::usleep((us / 2 + seed % us) as u32) };
        let mut ports = Vec::new();
        let mut cpus = Vec::new();
        mutex_lock(&G_CPUS_LOCK);
        // SAFETY: under G_CPUS_LOCK.
        unsafe {
            let n = G_CPUS_N.load(Relaxed) as usize;
            for i in 0..n {
                ports.push(libc::pthread_mach_thread_np((*G_CPU_THREADS.get())[i]));
                cpus.push((*G_CPUS.get())[i]);
            }
        }
        mutex_lock(&G_GP_LOCK);
        // SAFETY: the profile tables are only touched under G_GP_LOCK.
        let (gp_key, gp_cnt, gh_key, gh_cnt, gf_key, gf_cnt, go_key, go_cnt) = unsafe {
            (
                &mut *G_GP_KEY.get(),
                &mut *G_GP_CNT.get(),
                &mut *G_GH_KEY.get(),
                &mut *G_GH_CNT.get(),
                &mut *G_GF_KEY.get(),
                &mut *G_GF_CNT.get(),
                &mut *G_GO_KEY.get(),
                &mut *G_GO_CNT.get(),
            )
        };
        for (i, &port) in ports.iter().enumerate() {
            let Some((cpu_us, running)) = thread_cpu_us(port) else {
                continue;
            };
            let mut slot = (port.wrapping_mul(2_654_435_761) & 255) as usize;
            while seen[slot].port != 0 && seen[slot].port != port {
                slot = (slot + 1) & 255;
            }
            let prev = if seen[slot].port != 0 {
                seen[slot].cpu_us
            } else {
                cpu_us
            };
            seen[slot].port = port;
            seen[slot].cpu_us = cpu_us;
            if cpu_us > prev {
                seen[slot].period_us += cpu_us - prev;
            }
            if !running || cpu_us <= prev || (hot_only && port != hot) {
                continue;
            }
            let w = (cpu_us - prev).min(4 * us) as u32;
            // SAFETY: suspending a guest thread for the few microseconds it takes to read its pc; the cpu
            // registry is held, so its cpu cannot be freed meanwhile.
            if unsafe { crate::machx::thread_suspend(port) } != libc::KERN_SUCCESS {
                continue;
            }
            let pc = thread_pc(port);
            // SAFETY: the registry lock keeps the cpu alive.
            let (grip, sop) = unsafe { ((*cpus[i]).rip, (*cpus[i]).slow_op) };
            // SAFETY: resuming the thread suspended above.
            unsafe { crate::machx::thread_resume(port) };
            let Some(pc) = pc else { continue };
            let pc = pc as *const c_void;
            let mut fi = crate::jit::JitFaultInfo::default();
            G_GP_SAMPLES.fetch_add(u64::from(w), Relaxed);
            // SAFETY: lookups in the VM's code arena.
            if unsafe {
                crate::jit::jit_pc_in_arena(vm, pc) != 0 && crate::jit::jit_fault_info(vm, pc, &raw mut fi) != 0
            } {
                G_GP_JIT.fetch_add(u64::from(w), Relaxed);
                gp_bump(gp_key, gp_cnt, if fi.block_rip != 0 { fi.block_rip } else { 1 }, w);
                let (mut op, mut word, mut mem) = (0u32, 0u32, 0u32);
                // SAFETY: as above.
                if unsafe { crate::jit::jit_prof_op(vm, pc, &raw mut op, &raw mut word, &raw mut mem) } != 0 {
                    let key = (1u64 << 40) | (u64::from(mem) << 32) | (u64::from(word) << 16) | u64::from(op);
                    gp_bump(go_key, go_cnt, key, w);
                } else {
                    gp_bump(go_key, go_cnt, 1u64 << 41, w);
                }
            } else {
                gp_bump(gp_key, gp_cnt, (if grip != 0 { grip } else { 1 }) | (1u64 << 63), w);
                gp_bump(gh_key, gh_cnt, pc as u64, w);
                if sop & 0xffff != 0 {
                    gp_bump(gf_key, gf_cnt, sop, w);
                }
            }
        }
        mutex_unlock(&G_CPUS_LOCK);
        let now = uptime_ns();
        if now >= next {
            if hot_only {
                let mut best = 0u64;
                for s in seen.iter_mut() {
                    if s.port != 0 && s.period_us > best {
                        best = s.period_us;
                        hot = s.port;
                    }
                    s.period_us = 0;
                }
                diag!(
                    "ocerz: GUESTPROF[{}] next period samples only thread {} ({:.0}% of a core)\n",
                    getpid(),
                    Hx(u64::from(hot)),
                    100.0 * best as f64 / ((now - pstart) as f64 / 1000.0 + 1.0)
                );
            }
            gp_report((now - start) as f64 / 1e9);
            next = now + period;
            pstart = now;
        }
        mutex_unlock(&G_GP_LOCK);
    }
}

/// Port of C `guestprof_atexit` (src/vm.c:775).
extern "C" fn guestprof_atexit() {
    guestprof_final();
}

/// Port of C `ocerz_guestprof_final` (src/vm.c:779): the profile counted so far, as the process ends.
pub fn guestprof_final() {
    if G_GP_VM.load(Relaxed).is_null() {
        return;
    }
    let _g = locked(&G_GP_LOCK);
    if G_GP_SAMPLES.load(Relaxed) != 0 {
        gp_report((uptime_ns() - G_GP_START.load(Relaxed)) as f64 / 1e9);
    }
}

/// Port of C `guestprof_start` (src/vm.c:790).
///
/// # Safety
///
/// `vm` must be null or live for the process.
unsafe fn guestprof_start(vm: *mut Vm) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.load(Relaxed) || vm.is_null() || !crate::env_set!(c"OCERZ_GUESTPROF") {
        return;
    }
    STARTED.store(true, Relaxed);
    G_GP_VM.store(vm, Relaxed);
    G_GP_START.store(uptime_ns(), Relaxed);
    crate::jit::JIT_TIME_XLAT.store(1, Relaxed);
    // SAFETY: atexit(3) of a function that lives for the process; pthread_create(3) of a detached thread.
    unsafe {
        libc::atexit(guestprof_atexit);
        spawn_detached(guestprof_thread, vm.cast());
    }
}

/// C `TIER_USEC` (src/vm.c:844).
const TIER_USEC: u64 = 500u64;

/// C `TIER_SCAN` (src/vm.c:845).
const TIER_SCAN: u64 = 64u64;

/// C `TIER_PCS` (src/vm.c:846).
const TIER_PCS: u64 = 8u64;

/// C `TIER_WINDOW` (src/vm.c:847).
const TIER_WINDOW: u64 = 16u64;

/// C `TIER_IDLE_USEC` (src/vm.c:848).
const TIER_IDLE_USEC: u64 = 20000u64;

/// C `TIER_IDLE_MAX_USEC` (src/vm.c:849).
const TIER_IDLE_MAX_USEC: u64 = 250000u64;

/// C `TIER_FORK_BLOCKS` (src/vm.c:850).
const TIER_FORK_BLOCKS: u64 = 32u64;

/// Port of C `tier_sampler_main` (src/vm.c:888): the second tier's eyes (see the module documentation and the
/// JIT's "two tiers").
extern "C" fn tier_sampler_main(arg: *mut c_void) -> *mut c_void {
    let vm = arg.cast::<Vm>();
    // SAFETY: naming the calling thread; setting its own QoS class.
    unsafe {
        libc::pthread_setname_np(c"ocerz-tier".as_ptr());
        INTERNAL_THREAD.set(c"tier sampler".as_ptr());
        // With no class of its own its 2 ms sleeps took 140 ms inside a game's process: timers of such a thread
        // wait for others to fire with.
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
    }
    let base = getenv(c"OCERZ_TIER_USEC").map_or(TIER_USEC, strtoul0) as u32 as u64;
    let base = base.max(200);
    // A thread can have several cpus registered (a callback runs on one of its own): each thread is looked at
    // once a round, or the second look finds no time used since the first and calls it idle.
    #[derive(Clone, Copy, Default)]
    struct Seen {
        port: u32,
        cpu_us: u64,
        round: u32,
        busy: u8,
        out: u8,
    }
    let mut seen = vec![Seen::default(); 256];
    let mut seed = uptime_ns() | 1;
    let mut scan_at = 0u64;
    let (mut round, mut slow, mut idle_streak) = (0u32, 1u64, 0u32);
    let (mut fed, mut cold) = (0u64, 0u64);
    // SAFETY: an environment value is a NUL-terminated string.
    let log = getenv(c"OCERZ_TIER_LOG").map_or(0, |l| unsafe { libc::atoi(l.as_ptr()) });
    let (mut said_at, mut said_groups, mut rounds, mut empty, mut outside, mut idle) =
        (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    if let Some(dv) = getenv(c"OCERZ_TIER_DELAY") {
        // SAFETY: sleep(3).
        unsafe { libc::sleep(strtoul0(dv) as u32) };
    }
    // Or held back until a file appears: a measured before and after.
    if let Some(fv) = getenv(c"OCERZ_TIER_START_FILE") {
        // SAFETY: access(2) of a NUL-terminated path; usleep(3).
        while unsafe { libc::access(fv.as_ptr(), libc::F_OK) } != 0 {
            // SAFETY: usleep(3) has no preconditions.
            unsafe { libc::usleep(200_000) };
        }
    }
    loop {
        if log != 0 {
            let t = uptime_ns();
            if t - said_at >= 1_000_000_000 {
                let mut s = [0u64; 15];
                crate::jit::jit_tier_stats(s.as_mut_ptr());
                let mut tv = libc::timeval { tv_sec: 0, tv_usec: 0 };
                // SAFETY: gettimeofday(2) into a live record.
                unsafe { libc::gettimeofday(&raw mut tv, core::ptr::null_mut()) };
                if s[0] != said_groups || said_at == 0 {
                    diag!(
                        "ocerz: TIER[{}] t={}.{:03} groups={} blocks={} samples={} first_tier={} waits={} every={}us \
                         rounds={} empty={} outside={} idle={} locked={} whole={} guards={} hoists={} words={} x86={} \
                         orrs={} learned={} inexact={} marked={}\n",
                        getpid(),
                        tv.tv_sec,
                        tv.tv_usec / 1000,
                        s[0],
                        s[1],
                        s[2],
                        s[3],
                        s[4],
                        (base * slow) as u32,
                        rounds,
                        empty,
                        outside,
                        idle,
                        s[5],
                        s[6],
                        s[7],
                        s[8],
                        s[9],
                        s[10],
                        s[11],
                        s[12],
                        s[13],
                        s[14]
                    );
                }
                said_groups = s[0];
                said_at = t;
            }
        }
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        // SAFETY: plain reads of process-wide settings and the VM.
        if unsafe { ENGINE_RUN.read() }.is_some()
            || crate::m32::M32_ACTIVE.load(Relaxed) != 0
            // SAFETY: the VM is the process's, not null.
            || unsafe { (*vm).jit_enabled } == 0
        {
            return core::ptr::null_mut(); // another engine, an i386 program, the interpreter: nothing to lay out
        }
        let mut us = base * slow;
        if idle_streak != 0 {
            us = (TIER_IDLE_USEC << (idle_streak - 1).min(4)).min(TIER_IDLE_MAX_USEC);
        }
        // SAFETY: usleep(3).
        unsafe { libc::usleep((us / 2 + seed % us) as u32) };
        rounds += 1;
        let mut pcs: Vec<*const c_void> = Vec::with_capacity(TIER_PCS as usize);
        let mut nbusy = 0;
        round = round.wrapping_add(1);
        let scan = round % TIER_SCAN as u32 == 1 || idle_streak != 0;
        let now = if scan { uptime_ns() } else { 0 };
        mutex_lock(&G_CPUS_LOCK);
        let n = G_CPUS_N.load(Relaxed) as usize;
        for i in 0..n {
            if pcs.len() >= TIER_PCS as usize {
                break;
            }
            // SAFETY: under G_CPUS_LOCK, so the registered cpus stay alive.
            let (c, th) = unsafe { ((*G_CPUS.get())[i], (*G_CPU_THREADS.get())[i]) };
            // SAFETY: a cpu of the table, which outlives this call.
            if c.is_null() || unsafe { (*c).vm } != vm {
                continue;
            }
            // SAFETY: a registered thread's port.
            let port = unsafe { libc::pthread_mach_thread_np(th) };
            let mut slot = (port.wrapping_mul(2_654_435_761) & 255) as usize;
            let mut probes = 0;
            while seen[slot].port != 0 && seen[slot].port != port && probes < 256 {
                probes += 1;
                slot = (slot + 1) & 255;
            }
            if seen[slot].port != port {
                if seen[slot].port != 0 {
                    continue;
                }
                seen[slot] = Seen {
                    port,
                    cpu_us: 0,
                    round: 0,
                    busy: 1,
                    out: 0,
                };
            }
            if seen[slot].round == round {
                continue;
            }
            seen[slot].round = round;
            if scan {
                let Some((cpu_us, _)) = thread_cpu_us(port) else {
                    seen[slot].busy = 0;
                    continue;
                };
                let wall_us = if scan_at != 0 { (now - scan_at) / 1000 } else { 0 };
                seen[slot].busy = u8::from(wall_us == 0 || cpu_us.wrapping_sub(seen[slot].cpu_us) * 50 >= wall_us);
                seen[slot].cpu_us = cpu_us;
            }
            if seen[slot].busy == 0 {
                idle += 1;
                continue;
            }
            nbusy += 1;
            if seen[slot].out >= 8 && ((round ^ slot as u32) & 15) != 0 {
                continue;
            }
            // The kernel stops the thread itself to read it and lets it go: no suspend and resume around it.
            let Some(pc) = thread_pc(port) else { continue };
            let pc = pc as *const c_void;
            // SAFETY: a lookup in the VM's code arena.
            if unsafe { crate::jit::jit_pc_in_arena(vm, pc) } != 0 {
                pcs.push(pc);
                seen[slot].out = 0;
            } else {
                outside += 1;
                seen[slot].out = seen[slot].out.saturating_add(1);
            }
        }
        mutex_unlock(&G_CPUS_LOCK);
        if nbusy != 0 {
            idle_streak = 0;
        } else if idle_streak < 255 {
            idle_streak += 1;
        }
        if scan {
            scan_at = now;
        }
        if pcs.is_empty() {
            empty += 1;
        } else {
            fed += pcs.len() as u64;
            // SAFETY: pcs inside the VM's arena, sampled just now.
            cold += unsafe { crate::jit::jit_tier_feed(vm, pcs.as_ptr(), pcs.len() as i32) } as u64;
        }
        if fed >= TIER_WINDOW {
            slow = if cold * 8 >= fed {
                1
            } else if cold != 0 {
                8
            } else {
                32
            };
            fed = 0;
            cold = 0;
        }
    }
}

/// C `static int g_tier_log` (src/vm.c:997).
static G_TIER_LOG: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_tier_final` (src/vm.c:997): with OCERZ_TIER_LOG the counts are printed once more as the
/// process ends: a program of a second ends between two of the sampler's own lines.  The exit system call comes
/// here itself, since it leaves with _exit.
pub extern "C" fn tier_final() {
    if G_TIER_LOG.swap(0, Relaxed) == 0 {
        return;
    }
    let mut s = [0u64; 15];
    crate::jit::jit_tier_stats(s.as_mut_ptr());
    diag!(
        "ocerz: TIER[{}] end groups={} blocks={} samples={} first_tier={} waits={} whole={} orrs={} learned={} \
         inexact={} marked={}\n",
        getpid(),
        s[0],
        s[1],
        s[2],
        s[3],
        s[4],
        s[6],
        s[11],
        s[12],
        s[13],
        s[14]
    );
}

/// C `static int g_tier_started` (src/vm.c:1012).
static G_TIER_STARTED: AtomicI32 = AtomicI32::new(0);

/// C `int ocerz_tier_forked`.
pub static TIER_FORKED: AtomicI32 = AtomicI32::new(0);

/// Port of C `tier_start` (src/vm.c:1014).
///
/// # Safety
///
/// `vm` must be null or live for the process.
unsafe fn tier_start(vm: *mut Vm) {
    // SAFETY: plain reads of process-wide settings and the VM.
    if G_TIER_STARTED.load(Relaxed) != 0
        || TIER_FORKED.load(Relaxed) != 0
        || vm.is_null()
        // SAFETY: the VM is the process's, not null.
        || unsafe { (*vm).jit_enabled } == 0
        // SAFETY: set once, at startup.
        || unsafe { ENGINE_RUN.read() }.is_some()
        || crate::m32::M32_ACTIVE.load(Relaxed) != 0
        || crate::jit::jit_tier_on() == 0
    {
        return;
    }
    G_TIER_STARTED.store(1, Relaxed);
    if getenv(c"OCERZ_TIER_LOG").is_some() {
        static AT_EXIT: AtomicBool = AtomicBool::new(false);
        G_TIER_LOG.store(1, Relaxed);
        if !AT_EXIT.swap(true, Relaxed) {
            // SAFETY: atexit(3) of a function that lives for the process.
            unsafe { libc::atexit(tier_final) };
        }
        diag!("ocerz: TIER[{}] sampler started\n", getpid());
    }
    // SAFETY: the sampler only reads the VM, which lives for the process.
    unsafe { spawn_detached(tier_sampler_main, vm.cast()) };
}

/// Port of C `ocerz_vm_tier_forked` (src/vm.c:1037): the dispatcher calls this for every block a fork's child
/// translates (the JIT's `jit_step`): the child is given a sampler of its own once it has translated
/// TIER_FORK_BLOCKS of them, so not when all it does is exec.
///
/// # Safety
///
/// `vm` must live for the process.
pub unsafe fn vm_tier_forked(vm: *mut Vm) {
    static N: AtomicU64 = AtomicU64::new(0);
    if N.fetch_add(1, Relaxed) + 1 < TIER_FORK_BLOCKS {
        return;
    }
    N.store(0, Relaxed);
    TIER_FORKED.store(0, Relaxed);
    G_TIER_STARTED.store(0, Relaxed);
    // SAFETY: per the contract.
    unsafe { tier_start(vm) };
}

/// Port of C `ocerz_cpu_unregister` (src/vm.c:1048).
fn cpu_unregister(cpu: *mut Cpu) {
    let _g = locked(&G_CPUS_LOCK);
    // SAFETY: under G_CPUS_LOCK.
    let (cpus, threads) = unsafe { (&mut *G_CPUS.get(), &mut *G_CPU_THREADS.get()) };
    let mut i = 0;
    while i < G_CPUS_N.load(Relaxed) as usize {
        if cpus[i] == cpu {
            let last = G_CPUS_N.fetch_sub(1, Relaxed) as usize - 1;
            cpus[i] = cpus[last];
            threads[i] = threads[last];
            cpus[last] = core::ptr::null_mut();
        } else {
            i += 1;
        }
    }
}

/// C `static pthread_mutex_t g_susp_lock` (src/vm.c:1064).
static G_SUSP_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static pthread_cond_t g_susp_cv` (src/vm.c:1065).
static G_SUSP_CV: crate::util::RacyCell<libc::pthread_cond_t> =
    crate::util::RacyCell::new(libc::PTHREAD_COND_INITIALIZER);

/// Port of C `host_tsd_self` (src/vm.c:1066): the calling thread's TSD base.
fn host_tsd_self() -> u64 {
    let v: u64;
    // SAFETY: reading TPIDRRO_EL0 has no side effect.
    unsafe { core::arch::asm!("mrs {}, tpidrro_el0", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v & !7
}

/// Port of C `cpu_guest_tsd` (src/vm.c:1073).
fn cpu_guest_tsd(c: &Cpu) -> u64 {
    if crate::cpu::gs_is_teb_band(c.gs_base) != 0 {
        c.unix_gs_base
    } else {
        c.gs_base
    }
}

/// Port of C `ocerz_vm_guest_tsd_for_host` (src/vm.c:1080): the guest TSD of the thread whose host TSD is given.
pub fn vm_guest_tsd_for_host(host_tsd: u64) -> u64 {
    if host_tsd == 0 {
        return 0;
    }
    let cur = G_CUR_CPU.get();
    // SAFETY: the current cpu belongs to this thread.
    if !cur.is_null() && unsafe { (*cur).host_tsd } == host_tsd {
        // SAFETY: a cpu of the table, which outlives this call.
        return cpu_guest_tsd(unsafe { &*cur });
    }
    let _g = locked(&G_CPUS_LOCK);
    // SAFETY: under G_CPUS_LOCK.
    let cpus = unsafe { &*G_CPUS.get() };
    cpus[..G_CPUS_N.load(Relaxed) as usize]
        .iter()
        // SAFETY: a cpu of the table, which outlives this call.
        .find(|&&c| unsafe { (*c).host_tsd } == host_tsd)
        // SAFETY: a cpu of the table, which outlives this call.
        .map_or(0, |&c| cpu_guest_tsd(unsafe { &*c }))
}

/// Port of C `cpu_by_kport_locked` (src/vm.c:1095).  The caller holds G_CPUS_LOCK.
fn cpu_by_kport_locked(port: u32) -> *mut Cpu {
    // SAFETY: the caller holds G_CPUS_LOCK.
    let cpus = unsafe { &*G_CPUS.get() };
    cpus[..G_CPUS_N.load(Relaxed) as usize]
        .iter()
        .copied()
        // SAFETY: a cpu of the table, which outlives this call.
        .find(|&c| unsafe { (*c).host_kport } == port)
        .unwrap_or(core::ptr::null_mut())
}

/// Port of C `ocerz_vm_suspend_point` (src/vm.c:1103): parks the thread while a guest suspend holds it.
///
/// # Safety
///
/// `cpu` must be the calling thread's cpu.
pub unsafe fn vm_suspend_point(cpu: *mut Cpu) {
    // SAFETY: per the contract; the suspend fields are shared atomically with the suspending thread.
    unsafe {
        let count = atomic_i32(&raw mut (*cpu).suspend_count);
        if count.load(Acquire) == 0 {
            return;
        }
        mutex_lock(&G_SUSP_LOCK);
        atomic_i32(&raw mut (*cpu).susp_parked).store(1, Release);
        libc::pthread_cond_broadcast(G_SUSP_CV.get());
        while count.load(Acquire) > 0 {
            libc::pthread_cond_wait(G_SUSP_CV.get(), G_SUSP_LOCK.get());
        }
        atomic_i32(&raw mut (*cpu).susp_parked).store(0, Release);
        mutex_unlock(&G_SUSP_LOCK);
    }
}

/// Port of C `susp_stop_is_safe` (src/vm.c:1117): whether a thread stopped by the kernel holds no ocerz lock,
/// recording its guest registers when it is in translated code.  The caller holds G_CPUS_LOCK.
///
/// # Safety
///
/// `t` must be a registered cpu whose host thread is suspended.
unsafe fn susp_stop_is_safe(t: *mut Cpu) -> bool {
    // SAFETY: per the contract.
    unsafe {
        if crate::jit::jit_lock_owner_cpu() == t {
            return false;
        }
        if atomic_u64(&raw mut (*t).block_since_ns).load(Acquire) != 0 {
            return true;
        }
        let mut hs = mach2::structs::arm_thread_state64_t::new();
        let mut n = mach2::structs::arm_thread_state64_t::count();
        if mach2::thread_act::thread_get_state(
            (*t).host_kport,
            mach2::thread_status::ARM_THREAD_STATE64,
            (&raw mut hs).cast(),
            &raw mut n,
        ) != libc::KERN_SUCCESS
        {
            return false;
        }
        (*t).susp_gpr = (*t).gpr;
        let ok = match ENGINE_GPRS_AT.read() {
            Some(f) => f(t, (&raw const hs).cast(), (*t).susp_gpr.as_mut_ptr()) != 0,
            None => {
                crate::jit::jit_guest_gprs_at(
                    (*t).vm,
                    hs.__pc as *const c_void,
                    hs.__x.as_ptr(),
                    t,
                    (*t).susp_gpr.as_mut_ptr(),
                ) != 0
            }
        };
        if !ok {
            return false;
        }
        (*t).susp_have_gpr = 1;
        true
    }
}

/// Port of C `ocerz_vm_thread_suspend` (src/vm.c:1137): a guest thread_suspend of a thread running guest code
/// (see the module documentation).
///
/// # Safety
///
/// `self_` must be null or the calling thread's cpu.
pub unsafe fn vm_thread_suspend(self_: *mut Cpu, port: u32) -> i32 {
    let mut counted = false;
    if !self_.is_null() {
        // SAFETY: per the contract.
        unsafe { crate::jit::jit_guest_suspends((*self_).vm) };
    }
    loop {
        mutex_lock(&G_CPUS_LOCK);
        let t = cpu_by_kport_locked(port);
        if t.is_null() {
            mutex_unlock(&G_CPUS_LOCK);
            return -1;
        }
        // SAFETY: under G_CPUS_LOCK the cpu stays registered and alive.
        unsafe {
            if !counted {
                counted = true;
                if atomic_i32(&raw mut (*t).suspend_count).fetch_add(1, SeqCst) + 1 > 1 || t == self_ {
                    mutex_unlock(&G_CPUS_LOCK);
                    return libc::KERN_SUCCESS;
                }
            }
            let mut ok = atomic_i32(&raw mut (*t).susp_parked).load(Acquire) != 0;
            if !ok && crate::machx::thread_suspend((*t).host_kport) == libc::KERN_SUCCESS {
                (*t).susp_have_gpr = 0;
                if atomic_i32(&raw mut (*t).susp_parked).load(Acquire) != 0 {
                    crate::machx::thread_resume((*t).host_kport);
                    ok = true;
                } else if susp_stop_is_safe(t) {
                    (*t).susp_host = 1;
                    ok = true;
                } else {
                    (*t).susp_have_gpr = 0;
                    crate::machx::thread_resume((*t).host_kport);
                }
            }
            mutex_unlock(&G_CPUS_LOCK);
            if ok {
                return libc::KERN_SUCCESS;
            }
        }
        let _g = locked(&G_SUSP_LOCK);
        cond_wait_ns(&G_SUSP_CV, &G_SUSP_LOCK, 200 * 1000);
    }
}

/// Port of C `ocerz_vm_thread_resume` (src/vm.c:1185).
pub fn vm_thread_resume(port: u32) -> i32 {
    let _g = locked(&G_CPUS_LOCK);
    let t = cpu_by_kport_locked(port);
    // SAFETY: under G_CPUS_LOCK the cpu stays registered and alive.
    unsafe {
        if t.is_null() || atomic_i32(&raw mut (*t).suspend_count).load(Acquire) <= 0 {
            return -1;
        }
        if atomic_i32(&raw mut (*t).suspend_count).fetch_sub(1, SeqCst) - 1 == 0 {
            if (*t).susp_host != 0 {
                (*t).susp_host = 0;
                crate::machx::thread_resume((*t).host_kport);
            }
            (*t).susp_have_gpr = 0;
            let _s = locked(&G_SUSP_LOCK);
            libc::pthread_cond_broadcast(G_SUSP_CV.get());
        }
    }
    libc::KERN_SUCCESS
}

/// C `SUSP_NATIVE_TRIES` (src/vm.c:1208).
const SUSP_NATIVE_TRIES: u64 = 50000u64;

/// C `SUSP_FRAMES` (src/vm.c:1209).
const SUSP_FRAMES: u64 = 12u64;

/// C `static uint64_t g_malloc_lo` (src/vm.c:1211).
static G_MALLOC_LO: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_malloc_hi` (src/vm.c:1211).
static G_MALLOC_HI: AtomicU64 = AtomicU64::new(0);

/// C `static pthread_once_t g_malloc_range_once` (src/vm.c:1212).
static G_MALLOC_RANGE_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `susp_malloc_range` (src/vm.c:1211): the text of the library malloc lives in.
fn susp_malloc_range() {
    // SAFETY: the C structure is plain data, for which all zero bytes are a value.
    let mut di: libc::Dl_info = unsafe { core::mem::zeroed() };
    // SAFETY: dladdr(3) of a libSystem function; the image header it names is mapped for the process.
    unsafe {
        if libc::dladdr(libc::malloc_zone_malloc as *const c_void, &raw mut di) == 0 || di.dli_fbase.is_null() {
            return;
        }
        let mh = di.dli_fbase.cast::<crate::macho::MachHeader64>();
        let mut lc = mh.add(1).cast::<u8>();
        for _ in 0..(*mh).ncmds {
            let l = lc.cast::<crate::macho::LoadCommand>().read_unaligned();
            if l.cmd == crate::macho::LC_SEGMENT_64 {
                let sg = lc.cast::<crate::macho::SegmentCommand64>().read_unaligned();
                if crate::macho::name16(&sg.segname) == b"__TEXT" {
                    G_MALLOC_LO.store(mh as u64, Relaxed);
                    G_MALLOC_HI.store(mh as u64 + sg.vmsize, Relaxed);
                    return;
                }
            }
            lc = lc.add(l.cmdsize as usize);
        }
    }
}

/// Port of C `susp_in_allocator` (src/vm.c:1232): whether a stopped thread is inside malloc.
fn susp_in_allocator(port: u32) -> bool {
    let hi = G_MALLOC_HI.load(Relaxed);
    if hi == 0 {
        return false;
    }
    let mut hs = mach2::structs::arm_thread_state64_t::new();
    let mut n = mach2::structs::arm_thread_state64_t::count();
    // SAFETY: thread_get_state into a correctly sized record.
    if unsafe {
        mach2::thread_act::thread_get_state(
            port,
            mach2::thread_status::ARM_THREAD_STATE64,
            (&raw mut hs).cast(),
            &raw mut n,
        )
    } != libc::KERN_SUCCESS
    {
        return false;
    }
    let mut pcs = vec![hs.__pc, hs.__lr];
    let (mut fp, sp) = (hs.__fp, hs.__sp);
    for _ in 0..SUSP_FRAMES {
        if !(fp >= sp && fp - sp < (64 << 20) && fp & 7 == 0) {
            break;
        }
        // SAFETY: a frame record on the stopped thread's stack, which lies within 64 MB above its sp.
        let (next, ret) = unsafe { ((fp as *const u64).read(), ((fp + 8) as *const u64).read()) };
        pcs.push(ret);
        if next <= fp {
            break;
        }
        fp = next;
    }
    let lo = G_MALLOC_LO.load(Relaxed);
    pcs.iter().any(|&p| (lo..hi).contains(&(p & 0x0000_ffff_ffff_ffff)))
}

/// Port of C `ocerz_vm_thread_suspend_native` (src/vm.c:1259): a guest thread_suspend in native mode, retried
/// while the target holds the JIT lock or is inside the allocator.
pub fn vm_thread_suspend_native(port: u32) -> i32 {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(susp_malloc_range);
    let mut tries = 0;
    loop {
        let mut safe = true;
        mutex_lock(&G_CPUS_LOCK);
        // SAFETY: suspending a guest thread; resumed below or by the matching resume.
        let kr = unsafe { crate::machx::thread_suspend(port) };
        if kr != libc::KERN_SUCCESS {
            mutex_unlock(&G_CPUS_LOCK);
            return kr;
        }
        let t = cpu_by_kport_locked(port);
        if !t.is_null() {
            // SAFETY: under G_CPUS_LOCK the cpu stays registered and alive; its depth counters are thread-local
            // integers of the stopped thread.
            unsafe {
                (*t).susp_have_gpr = 0;
                let held = |p: *const i32| !p.is_null() && *p > 0;
                if held((*t).jit_lock_depth) || susp_in_allocator(port) {
                    safe = false;
                } else if !held((*t).bridge_depth) {
                    let mut hs = mach2::structs::arm_thread_state64_t::new();
                    let mut n = mach2::structs::arm_thread_state64_t::count();
                    (*t).susp_gpr = (*t).gpr;
                    if mach2::thread_act::thread_get_state(
                        port,
                        mach2::thread_status::ARM_THREAD_STATE64,
                        (&raw mut hs).cast(),
                        &raw mut n,
                    ) == libc::KERN_SUCCESS
                    {
                        crate::leaf::leaf_guest_args(
                            hs.__pc,
                            hs.__lr,
                            i32::from(crate::mem::LOW_BASE.load(Relaxed) != 0),
                            hs.__x.as_mut_ptr(),
                        );
                        if crate::jit::jit_guest_gprs_at(
                            (*t).vm,
                            crate::leaf::leaf_site(hs.__pc, hs.__lr) as *const c_void,
                            hs.__x.as_ptr(),
                            t,
                            (*t).susp_gpr.as_mut_ptr(),
                        ) != 0
                        {
                            (*t).susp_have_gpr = 1;
                        }
                    }
                }
            }
        }
        mutex_unlock(&G_CPUS_LOCK);
        if safe || tries >= SUSP_NATIVE_TRIES {
            return libc::KERN_SUCCESS;
        }
        // SAFETY: resuming the thread suspended above; nanosleep(2).
        unsafe {
            crate::machx::thread_resume(port);
            let ts = libc::timespec {
                tv_sec: 0,
                tv_nsec: 100_000,
            };
            libc::nanosleep(&raw const ts, core::ptr::null_mut());
        }
        tries += 1;
    }
}

/// Port of C `ocerz_vm_thread_resume_native` (src/vm.c:1302).
pub fn vm_thread_resume_native(port: u32) -> i32 {
    {
        let _g = locked(&G_CPUS_LOCK);
        let t = cpu_by_kport_locked(port);
        if !t.is_null() {
            // SAFETY: under G_CPUS_LOCK.
            unsafe { (*t).susp_have_gpr = 0 };
        }
    }
    // SAFETY: resuming a thread the guest suspended.
    unsafe { crate::machx::thread_resume(port) }
}

/// Port of C `ocerz_vm_thread_regs` (src/vm.c:1312): the guest registers of a suspended thread.
///
/// # Safety
///
/// `gpr` must be valid for 16 writes and `rip`/`rflags` for one each.
pub unsafe fn vm_thread_regs(port: u32, gpr: *mut u64, rip: *mut u64, rflags: *mut u64) -> i32 {
    let _g = locked(&G_CPUS_LOCK);
    let t = cpu_by_kport_locked(port);
    if t.is_null() {
        return -1;
    }
    // SAFETY: under G_CPUS_LOCK; the outputs per the contract.
    unsafe {
        let src = if (*t).susp_have_gpr != 0 {
            &(*t).susp_gpr
        } else {
            &(*t).gpr
        };
        core::ptr::copy_nonoverlapping(src.as_ptr(), gpr, 16);
        *rip = (*t).rip;
        *rflags = (*t).rflags;
    }
    0
}

/// Port of C `ras_clear` (src/vm.c:1325): empties a cpu's return-address stack.
///
/// # Safety
///
/// `cpu` must be valid; other threads read its stack atomically.
unsafe fn ras_clear(cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        for i in 0..256 {
            atomic_ptr(&raw mut (*cpu).ras[i].host_entry).store(core::ptr::null_mut(), Relaxed);
            atomic_u64(&raw mut (*cpu).ras[i].guest_rip).store(0, Relaxed);
        }
        crate::util::atomic_u32(&raw mut (*cpu).ras_top).store(0, Release);
    }
}

/// Port of C `ras_clear_if` (src/vm.c:1333).
///
/// # Safety
///
/// As `ras_clear`; `stale` must be sound to call with `arg`.
unsafe fn ras_clear_if(
    cpu: *mut Cpu,
    stale: unsafe extern "C" fn(*const c_void, *mut c_void) -> i32,
    arg: *mut c_void,
) {
    // SAFETY: per the contract.
    unsafe {
        for i in 0..256 {
            let slot = atomic_ptr(&raw mut (*cpu).ras[i].host_entry);
            let e = slot.load(Relaxed);
            if !e.is_null() && stale(e, arg) != 0 {
                slot.store(core::ptr::null_mut(), Release);
            }
        }
    }
}

/// Port of C `ocerz_vm_purge_jit_ras_if` (src/vm.c:1341).
///
/// # Safety
///
/// `vm` must be null or valid; `stale` must be sound to call with `arg`.
pub unsafe fn vm_purge_jit_ras_if(
    vm: *mut Vm,
    stale: unsafe extern "C" fn(*const c_void, *mut c_void) -> i32,
    arg: *mut c_void,
) {
    if vm.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe { for_each_vm_cpu(vm, |c| ras_clear_if(c, stale, arg)) };
}

/// Port of C `ocerz_vm_purge_jit_refs` (src/vm.c:1354).
///
/// # Safety
///
/// `vm` must be null or valid.
pub unsafe fn vm_purge_jit_refs(vm: *mut Vm) {
    if vm.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        vm_purge_jit_ras(vm);
        (*vm).cpu.side_blk = core::ptr::null_mut();
        let _g = locked(&G_CPUS_LOCK);
        let cpus = &*G_CPUS.get();
        for &c in &cpus[..G_CPUS_N.load(Relaxed) as usize] {
            if !c.is_null() && (*c).vm == vm {
                (*c).side_blk = core::ptr::null_mut();
            }
        }
    }
}

/// Port of C `ocerz_vm_purge_jit_ras` (src/vm.c:1367).
///
/// # Safety
///
/// `vm` must be null or valid.
pub unsafe fn vm_purge_jit_ras(vm: *mut Vm) {
    if vm.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe { for_each_vm_cpu(vm, |c| ras_clear(c)) };
}

thread_local! {
    /// C `static __thread volatile uint32_t g_pending_async_mask` (src/vm.c:1380).
    static G_PENDING_ASYNC_MASK: AtomicU32 = const { AtomicU32::new(0) };
}

/// Port of C `ocerz_peek_pending_async_sig` (src/vm.c:1382).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_peek_pending_async_sig() -> u32 {
    G_PENDING_ASYNC_MASK.with(|m| m.load(SeqCst))
}

/// Port of C `ocerz_take_pending_async_sig` (src/vm.c:1387).
pub fn take_pending_async_sig() -> u32 {
    G_PENDING_ASYNC_MASK.with(|m| m.swap(0, SeqCst))
}

/// Port of C `ocerz_take_pending_async_sig_mask` (src/vm.c:1392).
pub fn take_pending_async_sig_mask(accept: u32) -> u32 {
    G_PENDING_ASYNC_MASK.with(|m| {
        let mut old = m.load(SeqCst);
        while old & accept != 0 {
            match m.compare_exchange(old, old & !accept, SeqCst, SeqCst) {
                Ok(_) => return old & accept,
                Err(cur) => old = cur,
            }
        }
        0
    })
}

thread_local! {
    /// C `static __thread sigjmp_buf * g_sig_recover` (src/vm.c:1404).
    static G_SIG_RECOVER: core::cell::Cell<*mut crate::recover::RecoverBuf> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

thread_local! {
    /// C `static __thread int t_jit_escape_r` (src/vm.c:1406).
    static T_JIT_ESCAPE_R: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

thread_local! {
    /// C `static __thread int t_guest_loops` (src/vm.c:1411).
    static T_GUEST_LOOPS: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// C `OCERZ_UC_RESET_ALT_STACK` (src/vm.c:1418): XNU's sigreturn with this infostyle only clears the thread's
/// on-signal-stack flag (bsd/dev/arm/unix_signal.c in Apple's open-source XNU); libc's siglongjmp does the same
/// when it leaves a handler.
const UC_RESET_ALT_STACK: u64 = 0x8000_0000;

/// Port of C `callback_recovered` (src/vm.c:1427): a callback's recovery point is taken without the signal mask,
/// which spares the sigprocmask and sigaltstack calls a mask-saving sigsetjmp makes on every callback.  A jump back
/// to it comes from crash_handler, which may have run on the signal stack, or from `vm_jit_escape`; this does what
/// siglongjmp of a mask-saving buffer would have: the host mask empty, as the callback's entry left it, and the
/// thread off the signal stack unless the recovery point is on it.
fn callback_recovered(frame: *const c_void) {
    // SAFETY: setting the calling thread's mask; reading its signal stack; __sigreturn with this infostyle only
    // clears the on-stack flag.
    unsafe {
        let mut empty: libc::sigset_t = 0;
        libc::sigemptyset(&raw mut empty);
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const empty, core::ptr::null_mut());
        let mut ss: libc::stack_t = core::mem::zeroed();
        if libc::sigaltstack(core::ptr::null(), &raw mut ss) == 0
            && ss.ss_flags & libc::SS_ONSTACK != 0
            && ((frame as usize) < ss.ss_sp as usize || frame as usize >= ss.ss_sp as usize + ss.ss_size)
        {
            __sigreturn(core::ptr::null_mut(), UC_RESET_ALT_STACK as i32, 0);
        }
    }
}

/// Port of C `ocerz_vm_jit_escape` (src/vm.c:1440): a slow-path call that returns after the JIT arena was flushed
/// under it goes back to the run loop's recovery point, carrying its result.
pub fn vm_jit_escape(r: i32) -> ! {
    T_JIT_ESCAPE_R.set(r);
    // SAFETY: the run loop set this thread's recovery point before running translated code.
    unsafe { crate::recover::jump(G_SIG_RECOVER.get(), 2) }
}

/// C `OCERZ_SIG_MAX_REPEAT` (src/vm.c:1446).
const SIG_MAX_REPEAT: u64 = 16;

/// One entry of the recovery ring (C `g_recov_ring.e[]`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GRecovRingTE {
    pub kind: u8,
    pub rip: u64,
    pub icount: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GRecovRingTE, kind) == 0);
    assert!(core::mem::offset_of!(GRecovRingTE, rip) == 8);
    assert!(core::mem::offset_of!(GRecovRingTE, icount) == 16);
    assert!(core::mem::size_of::<GRecovRingTE>() == 24);
    assert!(core::mem::align_of::<GRecovRingTE>() == 8);
};

impl Default for GRecovRingTE {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// The recovery ring (C `g_recov_ring`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GRecovRingT {
    pub n: u32,
    pub e: [GRecovRingTE; 16],
}

const _: () = {
    assert!(core::mem::offset_of!(GRecovRingT, n) == 0);
    assert!(core::mem::offset_of!(GRecovRingT, e) == 8);
    assert!(core::mem::size_of::<GRecovRingT>() == 392);
    assert!(core::mem::align_of::<GRecovRingT>() == 8);
};

impl Default for GRecovRingT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

thread_local! {
    /// C `static __thread g_recov_ring` (src/vm.c:1449).  A `Cell`: a signal handler may note an entry while the
    /// thread is inside another.
    static G_RECOV_RING: core::cell::Cell<GRecovRingT> = const { core::cell::Cell::new(GRecovRingT {
        n: 0,
        e: [GRecovRingTE { kind: 0, rip: 0, icount: 0 }; 16],
    }) };
}

/// C `g_recov_names` (src/vm.c:1450).
static G_RECOV_NAMES: [&str; 8] = [
    "?",
    "ras-overflow",
    "align-interp",
    "worker-term",
    "commpage-interp",
    "sig-deliver",
    "wild-term",
    "cache-patch",
];

/// Port of C `ocerz_recov_note` (src/vm.c:1451).
pub fn recov_note(kind: i32, rip: u64) {
    let vm = G_VM.load(Relaxed);
    // SAFETY: the process VM lives for the process; its count is a plain counter.
    let icount = if vm.is_null() { 0 } else { unsafe { (*vm).insn_count } };
    G_RECOV_RING.with(|c| {
        let mut r = c.get();
        let i = (r.n & 15) as usize;
        r.n = r.n.wrapping_add(1);
        r.e[i] = GRecovRingTE {
            kind: kind as u8,
            rip,
            icount,
        };
        c.set(r);
    });
}

/// Port of C `ocerz_recov_dump` (src/vm.c:1458), to standard error, as every caller passed.
pub fn recov_dump() {
    G_RECOV_RING.with(|r| {
        let r = r.get();
        let mut s = format!("ocerz: RECOV[{}] total={}:", getpid(), r.n);
        let n = r.n.min(16);
        for i in 0..n {
            let j = (r.n.wrapping_sub(n).wrapping_add(i) & 15) as usize;
            s.push_str(&format!(
                " {}@{}/ic={}",
                G_RECOV_NAMES.get(r.e[j].kind as usize).copied().unwrap_or("?"),
                Hx(r.e[j].rip),
                Hx(r.e[j].icount)
            ));
        }
        diag!("{}\n", s);
    });
}

thread_local! {
    /// C `static __thread uint64_t g_riphist[32]` (src/vm.c:1469): the last guest rips this thread ran.  Atomics,
    /// read by signal handlers that interrupt the thread.
    static G_RIPHIST: [AtomicU64; 32] = const { [const { AtomicU64::new(0) }; 32] };
}

thread_local! {
    /// C `static __thread unsigned int g_riphist_n` (src/vm.c:1465).
    static G_RIPHIST_N: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// C `static int g_crash_stack` (src/vm.c:1466).
static G_CRASH_STACK: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/vm.c:1483
/// C `static int g_fork_keepjit` (src/vm.c:1483).
static G_FORK_KEEPJIT: AtomicI32 = AtomicI32::new(-1);

/// Port of C `fork_keepjit_default` (src/vm.c:1487): whether a fork child keeps the parent's translations (see
/// the module documentation): on by default from macOS 27, where it was tested.
fn fork_keepjit_default() -> i32 {
    let mut v = [0 as c_char; 32];
    let mut n = v.len() - 1;
    // SAFETY: sysctlbyname(3) into a live buffer; atoi(3) of the NUL-terminated answer.
    unsafe {
        i32::from(
            libc::sysctlbyname(
                c"kern.osproductversion".as_ptr(),
                v.as_mut_ptr().cast(),
                &raw mut n,
                core::ptr::null_mut(),
                0,
            ) == 0
                && libc::atoi(v.as_ptr()) >= 27,
        )
    }
}

/// Port of C `ocerz_vm_atfork_prepare` (src/vm.c:1494): takes the cpu registry for the fork and notes the
/// forking thread's cpu.  The registry stays locked until `vm_atfork_parent` or `vm_atfork_child`.
pub fn vm_atfork_prepare() {
    // SAFETY: pthread_self(3).
    let self_ = unsafe { libc::pthread_self() };
    if G_FORK_KEEPJIT.load(Relaxed) < 0 {
        let v = match getenv(c"OCERZ_FORK_KEEPJIT") {
            // SAFETY: atoi(3) of a NUL-terminated string.
            Some(e) => i32::from(unsafe { libc::atoi(e.as_ptr()) } > 0),
            None => fork_keepjit_default(),
        };
        G_FORK_KEEPJIT.store(v, Relaxed);
    }
    mutex_lock(&G_CPUS_LOCK);
    G_FORK_SURVIVING_CPU.store(core::ptr::null_mut(), Relaxed);
    // SAFETY: under G_CPUS_LOCK.
    let (cpus, threads) = unsafe { (&*G_CPUS.get(), &*G_CPU_THREADS.get()) };
    for i in 0..G_CPUS_N.load(Relaxed) as usize {
        // SAFETY: pthread_equal(3).
        if unsafe { libc::pthread_equal(threads[i], self_) } != 0 {
            G_FORK_SURVIVING_CPU.store(cpus[i], Relaxed);
            break;
        }
    }
}

/// Port of C `ocerz_vm_atfork_parent` (src/vm.c:1510).
pub fn vm_atfork_parent() {
    G_FORK_SURVIVING_CPU.store(core::ptr::null_mut(), Relaxed);
    mutex_unlock(&G_CPUS_LOCK);
}

/// Port of C `ocerz_vm_atfork_child` (src/vm.c:1516): the child's only thread is the forking one.
pub fn vm_atfork_child() {
    let survivor = G_FORK_SURVIVING_CPU.load(Relaxed);
    if G_TIER_STARTED.load(Relaxed) != 0 {
        TIER_FORKED.store(1, Relaxed);
    }
    // SAFETY: the child's only thread holds G_CPUS_LOCK since the prepare handler.
    unsafe {
        let (cpus, threads) = (&mut *G_CPUS.get(), &mut *G_CPU_THREADS.get());
        for c in cpus[..G_CPUS_N.load(Relaxed) as usize].iter_mut() {
            *c = core::ptr::null_mut();
        }
        G_CPUS_N.store(0, Relaxed);
        if !survivor.is_null() {
            cpus[0] = survivor;
            threads[0] = libc::pthread_self();
            G_CPUS_N.store(1, Relaxed);
        }
    }
    G_FORK_SURVIVING_CPU.store(core::ptr::null_mut(), Relaxed);
    G_PENDING_ASYNC_MASK.with(|m| m.store(0, SeqCst));
    if !survivor.is_null() {
        // SAFETY: the surviving cpu belongs to this thread.
        unsafe {
            (*survivor).sig_pending = 0;
            (*survivor).sig_stop_n = 0;
        }
    }
    G_RIPHIST_N.set(0);
    G_UNSTICK_STARTED.store(0, Release);
    let vm = G_VM.load(Relaxed);
    // SAFETY: the process VM lives for the process.
    if !vm.is_null() && unsafe { (*vm).jit_enabled } != 0 {
        if G_FORK_KEEPJIT.load(Relaxed) <= 0 {
            // SAFETY: the child's only thread drops the inherited arena.
            unsafe { crate::jit::jit_forget(vm) };
            if !survivor.is_null() {
                // SAFETY: as above.
                unsafe { (*survivor).interp_once = 1 };
            }
        } else {
            // SAFETY: makes this thread's MAP_JIT pages executable for it.
            unsafe { libc::pthread_jit_write_protect_np(1) };
        }
    }
    mutex_unlock(&G_CPUS_LOCK);
}

/// Port of C `ocerz_vm_riphist` (src/vm.c:1549): the last guest rips this thread ran, newest first.
///
/// # Safety
///
/// `out` must be valid for `max` writes.
pub unsafe fn vm_riphist(out: *mut u64, max: u32) -> u32 {
    let total = G_RIPHIST_N.get();
    let n = total.min(32).min(max);
    for i in 0..n {
        // SAFETY: `i < max`, per the contract.
        unsafe { *out.add(i as usize) = riphist_at(total.wrapping_sub(1).wrapping_sub(i)) };
    }
    n
}

/// C `static int g_sigtrace` (src/vm.c:1557).
static G_SIGTRACE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_winefaultlog` (src/vm.c:1558).
static G_WINEFAULTLOG: AtomicI32 = AtomicI32::new(0);

/// C `uint64_t ocerz_watch_addr`.
pub static WATCH_ADDR: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_watch_len`.
pub static WATCH_LEN: AtomicU64 = AtomicU64::new(8);

/// C `uint64_t ocerz_watch_val`.
pub static WATCH_VAL: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_watch_shadow`.
pub static WATCH_SHADOW: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_exc_trap`.
pub static EXC_TRAP: AtomicU64 = AtomicU64::new(0);

/// C `int ocerz_init_tolerant`.
pub static INIT_TOLERANT: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t ocerz_sel_trap` (src/vm.c:1568).
static OCERZ_SEL_TRAP: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t ocerz_ctx_trap` (src/vm.c:1570).
static OCERZ_CTX_TRAP: AtomicU64 = AtomicU64::new(0);

/// Port of C `ctx_trap_report` (src/vm.c:1574): OCERZ_CTX_TRAP's view of a Windows CONTEXT being restored.
fn ctx_trap_report(c: &Cpu) {
    static HITS: AtomicI32 = AtomicI32::new(0);
    if HITS.load(Relaxed) >= 12 {
        return;
    }
    HITS.fetch_add(1, Relaxed);
    let f = c.gpr[RCX as usize];
    let s = c.gpr[RSI as usize];
    let vm = G_VM.load(Relaxed);
    diag!(
        "ocerz: CTXTRAP pid={} rip={} rdi={} rsi(ctx_t)={} ctx.machine={} ctx.flags={} ctl.rip={} ctl.rsp={} \
         | f(rcx)={} f.rip={} f.rsp={} gs={} icount={}\n",
        getpid(),
        Hx(c.rip),
        Hx(c.gpr[RDI as usize]),
        Hx(s),
        Hx(ld(s, 4) as u32 as u64),
        Hx(ld(s + 4, 4) as u32 as u64),
        Hx(ld(s + 8, 8)),
        Hx(ld(s + 0x10, 8)),
        Hx(f),
        Hx(ld(f + 0x70, 8)),
        Hx(ld(f + 0x88, 8)),
        Hx(c.gs_base),
        // SAFETY: the process VM lives for the process.
        Hx(if vm.is_null() { 0 } else { unsafe { (*vm).insn_count } })
    );
}

/// C `uint64_t ocerz_bt_lo`.
pub static BT_LO: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_bt_hi`.
pub static BT_HI: AtomicU64 = AtomicU64::new(0);

/// C `static int ocerz_bt_done` (src/vm.c:1596).
static OCERZ_BT_DONE: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_bt_report` (src/vm.c:1598): OCERZ_BT_LO/HI's frame-pointer chain, once.
pub fn bt_report(c: &Cpu) {
    if OCERZ_BT_DONE.swap(1, Relaxed) != 0 {
        return;
    }
    let mut s = format!("ocerz: BTTRAP rip={} chain:", Hx(c.rip));
    let mut fp = c.gpr[RBP as usize];
    for _ in 0..18 {
        if fp < 0x3_0000_0000 {
            break;
        }
        s.push_str(&format!(" {}", Hx(ld(fp + 8, 8))));
        let nf = ld(fp, 8);
        if nf <= fp {
            break;
        }
        fp = nf;
    }
    diag!("{}\n", s);
}

/// Port of C `exc_dump_cfstr` (src/vm.c:1614): a guest CFString as text.
fn exc_dump_cfstr(out: &mut String, tag: &str, s: u64) {
    if s < 0x1_0000_0000 {
        out.push_str(&format!(" {}=<{}>", tag, Hx(s)));
        return;
    }
    let printable = |ch: u8| if (32..127).contains(&ch) { ch as char } else { '?' };
    let cstr = ld(s + 0x10, 8);
    let len = ld(s + 0x18, 8);
    if cstr >= 0x1_0000_0000 && len > 0 && len < 4096 {
        out.push_str(&format!(" {}=\"", tag));
        for i in 0..len {
            out.push(printable(ld(cstr + i, 1) as u8));
        }
        out.push('"');
    } else {
        out.push_str(&format!(" {}=inline\"", tag));
        for i in 0x10..0x140 {
            let ch = ld(s + i, 1) as u8;
            if ch == 0 {
                break;
            }
            out.push(printable(ch));
        }
        out.push('"');
    }
}

/// Port of C `ocerz_exc_report` (src/vm.c:1640): OCERZ_EXC_TRAP's view of an NSException being raised.
pub fn exc_report(c: &Cpu) {
    let exc = c.gpr[RDI as usize];
    let mut s = format!("ocerz: EXCTRAP exc={} isa={}", Hx(exc), Hx(ld(exc, 8)));
    exc_dump_cfstr(&mut s, "name", ld(exc + 8, 8));
    exc_dump_cfstr(&mut s, "reason", ld(exc + 0x10, 8));
    diag!("{}\n", s);
}

/// C `uint64_t ocerz_arg_trap`.
pub static ARG_TRAP: AtomicU64 = AtomicU64::new(0);

/// Port of C `arg_trap_report` (src/vm.c:1652): OCERZ_ARG_TRAP's view of a call's arguments.
fn arg_trap_report(c: &Cpu) {
    const A: [(&str, u32); 6] = [
        ("rdi", RDI),
        ("rsi", RSI),
        ("rdx", RDX),
        ("rcx", RCX),
        ("r8", R8),
        ("r9", R9),
    ];
    let mut s = format!("ocerz: ARGTRAP[{}] rip={}", getpid(), Hx(c.rip));
    {
        let mut rh = [0u64; 32];
        // SAFETY: a 32-entry buffer.
        let rn = unsafe { vm_riphist(rh.as_mut_ptr(), 32) };
        s.push_str(" hist:");
        for r in &rh[..rn.min(16) as usize] {
            s.push_str(&format!(" {}", Hx(*r)));
        }
    }
    let rsp = c.gpr[RSP as usize];
    if addr_readable(rsp) != 0 {
        s.push_str(&format!(" ra={}", Hx(ld(rsp, 8))));
        let mut o = 8u64;
        while o < 0x3000 {
            if addr_readable(rsp + o) == 0 {
                break;
            }
            let v = ld(rsp + o, 8);
            let codey = (0x7ff8_0000_0000..0x7ffb_0000_0000).contains(&v)
                || (0x7000_0000_0000..0x7100_0000_0000).contains(&v)
                || (0x6fff_0000_0000..0x7000_0000_0000).contains(&v)
                || (0x1_4000_0000..0x1_8000_0000).contains(&v)
                || (0x7ff0_0000_0000..0x7ff1_0000_0000).contains(&v);
            if codey {
                s.push_str(&format!(" +{}:{}", Hx(o), Hx(v)));
            }
            o += 8;
        }
    }
    for (n, r) in A {
        let v = c.gpr[r as usize];
        s.push_str(&format!(" {}={}", n, Hx(v)));
        if v != 0 && addr_readable(v) != 0 && addr_readable(v + 8) != 0 {
            s.push_str(&format!("->{{{},{}}}", Hx(ld(v, 8)), Hx(ld(v + 8, 8))));
        } else if v != 0 {
            s.push_str("->UNCOMMITTED");
        }
    }
    diag!("{}\n", s);
}

/// Port of C `sel_trap_report` (src/vm.c:1695): OCERZ_SEL_TRAP's view of an objc_msgSend.
fn sel_trap_report(c: &Cpu) {
    let recv = c.gpr[RDI as usize];
    let sel = c.gpr[RSI as usize];
    let isa = if recv != 0 {
        ld(recv, 8) & 0x0000_7fff_ffff_fff8
    } else {
        0
    };
    let mut nm = Vec::new();
    if sel != 0 {
        for i in 0..79 {
            let b = ld(sel + i, 1) as u8;
            if b == 0 {
                break;
            }
            nm.push(b);
        }
    }
    let vm = G_VM.load(Relaxed);
    diag!(
        "ocerz: SELTRAP rip={} recv={} isa={} sel={} \"{}\" gs={} icount={}\n",
        Hx(c.rip),
        Hx(recv),
        Hx(isa),
        Hx(sel),
        String::from_utf8_lossy(&nm),
        Hx(c.gs_base),
        // SAFETY: the process VM lives for the process.
        if vm.is_null() { 0 } else { unsafe { (*vm).insn_count } }
    );
    if isa != 0 && getenv(c"OCERZ_METHDUMP").is_some() {
        // SAFETY: a lookup in the guest's Objective-C runtime.
        unsafe { crate::dyldapi::dyldapi_dump_method(isa, c"allocWithZone:".as_ptr()) };
    }
}

/// Port of C `ocerz_vm_current_cpu` (src/vm.c:1719): the cpu the calling thread runs, or null.
pub fn vm_current_cpu() -> *mut Cpu {
    G_CUR_CPU.get()
}

/// Port of C `ocerz_vm_process` (src/vm.c:1724): the process's VM, or null before one runs.
pub fn vm_process() -> *mut Vm {
    G_VM.load(Relaxed)
}

/// Port of C `ocerz_current_guest_rip` (src/vm.c:1729).
pub fn current_guest_rip() -> u64 {
    cur_cpu().map_or(0, |c| c.rip)
}

/// Port of C `ocerz_current_guest_rsp` (src/vm.c:1734).
pub fn current_guest_rsp() -> u64 {
    cur_cpu().map_or(0, |c| c.gpr[RSP as usize])
}

/// Port of C `ocerz_current_guest_gpr` (src/vm.c:1739).
pub fn current_guest_gpr(i: i32) -> u64 {
    cur_cpu()
        .filter(|_| (0..16).contains(&i))
        .map_or(0, |c| c.gpr[i as usize])
}

/// Port of C `ocerz_current_dbg_ind_src` (src/vm.c:1743).
pub fn current_dbg_ind_src() -> u64 {
    cur_cpu().map_or(0, |c| c.dbg_ind_src)
}

/// Port of C `ocerz_watch_hit` (src/vm.c:1748): OCERZ_WATCH's report of a store to the watched range.
pub fn watch_hit(gaddr: u64, size: i32, lo: u64, hi: u64) {
    let vm = G_VM.load(Relaxed);
    // SAFETY: the process VM lives for the process.
    let c: Option<&Cpu> = cur_cpu().or_else(|| (!vm.is_null()).then(|| unsafe { &(*vm).cpu }));
    let g = |r: u32| c.map_or(0, |c| c.gpr[r as usize]);
    diag!(
        "ocerz: WATCH[pid={}] st [{}] size={} val={}:{} rip={} icount={} rdi={} rsi={} rax={} rbx={} r14={}\n",
        getpid(),
        Hx(gaddr),
        size,
        Hx(hi),
        Hx(lo),
        Hx(c.map_or(0, |c| c.rip)),
        // SAFETY: as above.
        if vm.is_null() { 0 } else { unsafe { (*vm).insn_count } },
        Hx(g(RDI)),
        Hx(g(RSI)),
        Hx(g(RAX)),
        Hx(g(RBX)),
        Hx(g(R14))
    );
    if let Some(c) = c.filter(|_| getenv(c"OCERZ_WATCHBT").is_some()) {
        let mut fp = c.gpr[RBP as usize];
        let mut s = format!("ocerz:   WATCHBT gs+0x18={} bt:", Hx(ld(c.gs_base + 0x18, 8)));
        for _ in 0..14 {
            if fp < 0x3_0000_0000 {
                break;
            }
            s.push_str(&format!(" {}", Hx(ld(fp + 8, 8))));
            let nf = ld(fp, 8);
            if nf <= fp {
                break;
            }
            fp = nf;
        }
        diag!("{}\n", s);
    }
}

/// Port of C `hex_into` (src/vm.c:1784): `v` as `0x..` into a buffer, async-signal-safely; the end.
fn hex_into(buf: &mut [u8], mut at: usize, v: u64) -> usize {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for &b in b"0x" {
        if at < buf.len() {
            buf[at] = b;
            at += 1;
        }
    }
    let mut started = false;
    for shift in (0..=60).rev().step_by(4) {
        let d = ((v >> shift) & 0xf) as usize;
        if d != 0 || started || shift == 0 {
            if at < buf.len() {
                buf[at] = DIGITS[d];
                at += 1;
            }
            started = true;
        }
    }
    at
}

/// Port of C `str_into` (src/vm.c:1799): a string into a buffer, async-signal-safely; the end.
fn str_into(buf: &mut [u8], mut at: usize, s: &[u8]) -> usize {
    for &b in s {
        if at < buf.len() {
            buf[at] = b;
            at += 1;
        }
    }
    at
}

/// Port of C `ocerz_host_sigmask_clear` (src/vm.c:1806): the host thread must never block asynchronous signals
/// (see the module documentation).
fn host_sigmask_clear(where_: &str) {
    let mut v = 0u32;
    // SAFETY: reading and setting the calling thread's signal mask.
    unsafe {
        let mut cur: libc::sigset_t = 0;
        if libc::pthread_sigmask(libc::SIG_BLOCK, core::ptr::null(), &raw mut cur) != 0 {
            return;
        }
        for sg in 1..32 {
            if libc::sigismember(&raw const cur, sg) == 1 {
                v |= 1 << sg;
            }
        }
        if v == 0 {
            return;
        }
        let mut empty: libc::sigset_t = 0;
        libc::sigemptyset(&raw mut empty);
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const empty, core::ptr::null_mut());
    }
    if env_set!(c"OCERZ_HOSTMASKLOG") {
        diag!(
            "ocerz: HOSTMASK-CLEARED[{}] {} had {} blocked\n",
            getpid(),
            where_,
            Hx(u64::from(v))
        );
    }
}

/// C `static int g_async_shared_only` (src/vm.c:1812).
static G_ASYNC_SHARED_ONLY: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_cpu_restore_saved` (src/vm.c:1826): a cpu put back to a saved copy, keeping what other
/// threads and signal handlers may have recorded on it meanwhile.
///
/// # Safety
///
/// `cpu` must be the calling thread's cpu and `saved` valid.
pub unsafe fn cpu_restore_saved(cpu: *mut Cpu, saved: *const Cpu) {
    // SAFETY: per the contract; asynchronous signals are blocked while the copy is made.
    unsafe {
        let mut all: libc::sigset_t = 0;
        let mut old: libc::sigset_t = 0;
        libc::sigfillset(&raw mut all);
        libc::pthread_sigmask(libc::SIG_BLOCK, &raw const all, &raw mut old);
        let c = &mut *cpu;
        let pend = atomic_u64(&raw mut c.sig_pending).load(SeqCst);
        let rcvd = c.sig_host_rcvd;
        let dlv = c.sig_delivered;
        let handback = c.nested_sig_handback;
        let (terminated, interrupt) = (c.terminated, c.interrupt);
        let (suspend_count, susp_parked) = (c.suspend_count, c.susp_parked);
        let ring_n = c.sysring_n;
        let ring = c.sysring;
        let stop_n = c.sig_stop_n;
        let (stop_m32, stop_edges, stop_blk, stop_rip) =
            (c.sig_stop_m32, c.sig_stop_edges, c.sig_stop_blk, c.sig_stop_rip);
        core::ptr::copy_nonoverlapping(saved, cpu, 1);
        let c = &mut *cpu;
        c.sig_stop_n = stop_n;
        c.sig_stop_m32 = stop_m32;
        c.sig_stop_edges = stop_edges;
        c.sig_stop_blk = stop_blk;
        c.sig_stop_rip = stop_rip;
        c.sig_pending = pend;
        c.sig_host_rcvd = rcvd;
        c.sig_delivered = dlv;
        c.nested_sig_handback = handback;
        c.terminated = terminated;
        c.interrupt = interrupt;
        c.suspend_count = suspend_count;
        c.susp_parked = susp_parked;
        c.sysring = ring;
        c.sysring_n = ring_n;
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const old, core::ptr::null_mut());
    }
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/vm.c:1856:8)` (vm.c:1856).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GHsigRingT {
    pub t: u64,
    pub tid: u64,
    pub cpu: *mut Cpu,
    pub sig: i32,
    pub pid_from: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GHsigRingT, t) == 0);
    assert!(core::mem::offset_of!(GHsigRingT, tid) == 8);
    assert!(core::mem::offset_of!(GHsigRingT, cpu) == 16);
    assert!(core::mem::offset_of!(GHsigRingT, sig) == 24);
    assert!(core::mem::offset_of!(GHsigRingT, pid_from) == 28);
    assert!(core::mem::size_of::<GHsigRingT>() == 32);
    assert!(core::mem::align_of::<GHsigRingT>() == 8);
};

impl Default for GHsigRingT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/vm.c:1856:8)[512] g_hsig_ring` (src/vm.c:1856).
static G_HSIG_RING: crate::util::RacyCell<[GHsigRingT; 512]> =
    // SAFETY: all-zero bytes are a valid `[GHsigRingT; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t g_hsig_n` (src/vm.c:1857).
static G_HSIG_N: AtomicU32 = AtomicU32::new(0);

/// C `static int g_no_signal_stop` (src/vm.c:1861).
static G_NO_SIGNAL_STOP: AtomicI32 = AtomicI32::new(0);

/// Port of C `async_sig_handler` (src/vm.c:1875): marks an asynchronous signal pending on the thread's cpu and has
/// a thread inside translated code stop its loop (see the module documentation).
extern "C" fn async_sig_handler(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    {
        let k = (G_HSIG_N.fetch_add(1, Relaxed) % 512) as usize;
        let mut tid = 0u64;
        // SAFETY: async-signal-safe calls; the ring slot is written by this handler only.
        unsafe {
            libc::pthread_threadid_np(0, &raw mut tid);
            let e = &mut (*G_HSIG_RING.get())[k];
            e.t = uptime_ns();
            e.tid = tid;
            e.cpu = G_CUR_CPU.get();
            e.sig = sig;
            e.pid_from = if si.is_null() { -1 } else { (*si).si_pid };
        }
    }
    if sig > 0 && sig < 32 {
        let c = G_CUR_CPU.get();
        let shared_only = G_ASYNC_SHARED_ONLY.load(Relaxed) != 0;
        // SAFETY: the thread's own cpu, whose signal words other threads touch atomically.
        unsafe {
            if !c.is_null() && !shared_only {
                atomic_u64(&raw mut (*c).sig_pending).fetch_or(1u64 << (sig - 1), SeqCst);
            } else {
                G_PENDING_ASYNC_MASK.with(|m| m.fetch_or(1u32 << sig, SeqCst));
            }
            if !c.is_null() {
                crate::util::atomic_u32(&raw mut (*c).sig_host_rcvd[sig as usize]).fetch_add(1, Relaxed);
            }
            // A thread inside a translated loop would not see it until the loop ended.
            if !c.is_null()
                && !shared_only
                && crate::m32::M32_ACTIVE.load(Relaxed) == 0
                && !ctx.is_null()
                && (*c).sig_mask >> (sig - 1) & 1 == 0
                && G_NO_SIGNAL_STOP.load(Relaxed) == 0
            {
                match ENGINE_ASYNC.read() {
                    Some(f) => {
                        f(ctx);
                    }
                    None => {
                        let uc = ctx.cast::<libc::ucontext_t>();
                        crate::jit::jit_signal_stop((*c).vm, c, (*(*uc).uc_mcontext).__ss.__pc as *const c_void);
                    }
                }
            }
        }
    }
}

/// Port of C `ocerz_vm_mirror_host_signal` (src/vm.c:1894): a guest sigaction of an asynchronous signal installs
/// the matching host disposition: ignored, default, or `async_sig_handler`.
pub fn vm_mirror_host_signal(sig: i32, kind: i32) {
    if sig == libc::SIGUSR1 && getenv(c"OCERZ_PORTDUMP").is_some() {
        diag!("ocerz: SIGACT[{}] guest sigaction(SIGUSR1) kind={}\n", getpid(), kind);
    }
    match sig {
        libc::SIGPIPE
        | libc::SIGHUP
        | libc::SIGINT
        | libc::SIGTERM
        | libc::SIGALRM
        | libc::SIGCHLD
        | libc::SIGWINCH
        | libc::SIGURG
        | libc::SIGIO
        | libc::SIGVTALRM
        | libc::SIGPROF
        | libc::SIGXCPU
        | libc::SIGXFSZ
        | libc::SIGTSTP
        | libc::SIGTTIN
        | libc::SIGTTOU
        | libc::SIGCONT
        | libc::SIGINFO => {}
        libc::SIGUSR1 => {
            if getenv(c"OCERZ_RIPDUMP").is_some() {
                return;
            }
        }
        libc::SIGUSR2 => {
            if getenv(c"OCERZ_PORTDUMP").is_some() {
                diag!(
                    "ocerz: PORTDUMP[{}] guest sigaction(SIGUSR2, kind={}) ignored, dump handler kept\n",
                    getpid(),
                    kind
                );
                return;
            }
        }
        _ => return,
    }
    // SAFETY: a zeroed sigaction is a valid record.
    let mut sa: libc::sigaction = unsafe { core::mem::zeroed() };
    G_ASYNC_SHARED_ONLY.store(i32::from(getenv(c"OCERZ_NO_THREAD_SIGNALS").is_some()), Relaxed);
    if kind == 1 {
        sa.sa_sigaction = libc::SIG_IGN;
    } else if kind == 2 {
        sa.sa_sigaction = async_sig_handler as *const () as usize;
        sa.sa_flags = libc::SA_SIGINFO | libc::SA_NODEFER | libc::SA_RESTART;
        if sig == libc::SIGUSR1 || sig == libc::SIGUSR2 {
            sa.sa_flags &= !libc::SA_RESTART;
        }
    } else {
        sa.sa_sigaction = libc::SIG_DFL;
    }
    // SAFETY: installing a disposition for an asynchronous signal.
    unsafe { libc::sigaction(sig, &raw const sa, core::ptr::null_mut()) };
}

/// Port of C `host_addr_is_guest_page` (src/vm.c:1932).
///
/// # Safety
///
/// None beyond the address being any value.
unsafe fn host_addr_is_guest_page(h: *const c_void) -> bool {
    // SAFETY: address arithmetic and lookups only.
    unsafe { crate::mem::host_in_guest_space(h) != 0 || crate::mem::ocerz_addr_committed(crate::mem::h2g(h)) == 1 }
}

/// Port of C `ripdump_handler` (src/vm.c:1937): OCERZ_RIPDUMP's SIGUSR1 handler, where each guest thread says
/// what it runs: its registers, rip history, guest frame chain and the bytes at the recent rips.  Written with
/// write(2) only.
extern "C" fn ripdump_handler(_sig: i32, _si: *mut libc::siginfo_t, _ctx: *mut c_void) {
    if G_BTRACE_ON.load(Relaxed) > 0 {
        G_BTRACE_REQ.store(1, Release);
    }
    {
        static LAST_FAN: AtomicU64 = AtomicU64::new(0);
        let now = uptime_ns();
        let prev = LAST_FAN.load(Relaxed);
        if now - prev > 1_000_000_000 && LAST_FAN.compare_exchange(prev, now, Relaxed, Relaxed).is_ok() {
            // SAFETY: signalling the registered threads, read without the lock as C did.
            unsafe {
                let self_ = libc::pthread_self();
                let threads = &*G_CPU_THREADS.get();
                for &t in &threads[..G_CPUS_N.load(Relaxed) as usize] {
                    if libc::pthread_equal(t, self_) == 0 {
                        libc::pthread_kill(t, libc::SIGUSR1);
                    }
                }
            }
        }
    }
    let cp = G_CUR_CPU.get();
    if cp.is_null() {
        return;
    }
    // SAFETY: the interrupted thread's own cpu.
    let c = unsafe { &*cp };
    {
        static ONCE: AtomicI32 = AtomicI32::new(0);
        if ONCE.compare_exchange(0, 1, Relaxed, Relaxed).is_ok() {
            ripdump_ports_and_pipes();
            ONCE.store(0, Relaxed);
        }
    }
    if c.last_rcv_name != 0 {
        let mut rb = SigBuf::<400>::new();
        rb.s(b"ocerz: RIPDUMP rcv-port=").x(u64::from(c.last_rcv_name));
        let mut members: *mut u32 = core::ptr::null_mut();
        let mut nmem = 0u32;
        // SAFETY: a Mach query of this task; the array is freed below.
        unsafe {
            let task = mach2::traps::mach_task_self();
            if crate::machx::mach_port_get_set_status(task, c.last_rcv_name, &raw mut members, &raw mut nmem)
                == libc::KERN_SUCCESS
            {
                rb.s(b" set-members:");
                for i in 0..nmem.min(24) as usize {
                    rb.s(b" ").x(u64::from(*members.add(i)));
                }
                if !members.is_null() {
                    mach2::vm::mach_vm_deallocate(task, members as u64, u64::from(nmem) * 4);
                }
            } else {
                rb.s(b" (not-a-set)");
            }
        }
        rb.s(b"\n").write2();
    }
    let mut b = SigBuf::<640>::new();
    b.s(b"ocerz: RIPDUMP cpu#").x(c.cpu_number as u64);
    b.s(b" slot3=").x(ld_or0(c.gs_base + 0x18));
    b.s(b" ctid=").x(ld_or0(c.gs_base.wrapping_sub(8)));
    b.s(b" rip=").x(c.rip).s(b" gs=").x(c.gs_base).s(b" hist:");
    let hn = G_RIPHIST_N.get();
    for i in 1..=12 {
        b.s(b" ").x(riphist_at(hn.wrapping_sub(i)));
    }
    b.s(b"\n").write2();
    const RN: [&[u8]; 16] = [
        b"rax", b"rcx", b"rdx", b"rbx", b"rsp", b"rbp", b"rsi", b"rdi", b"r8", b"r9", b"r10", b"r11", b"r12", b"r13",
        b"r14", b"r15",
    ];
    let mut b = SigBuf::<640>::new();
    b.s(b"ocerz:   regs");
    for (i, n) in RN.iter().enumerate() {
        b.s(b" ").s(n).s(b"=").x(c.gpr[i]);
    }
    b.s(b"\n").write2();
    {
        static MONCE: AtomicI32 = AtomicI32::new(0);
        let mbase = macdrv_base();
        if mbase != 0 && MONCE.compare_exchange(0, 1, Relaxed, Relaxed).is_ok() {
            ripdump_macdrv(mbase);
            MONCE.store(0, Relaxed);
        }
    }
    {
        let mut b = SigBuf::<640>::new();
        b.s(b"ocerz:   gbt");
        let mut fp = c.gpr[5];
        for _ in 0..24 {
            if fp == 0 || fp & 7 != 0 || addr_readable(fp) == 0 || addr_readable(fp + 15) == 0 {
                break;
            }
            let ra = ld(fp + 8, 8);
            let nfp = ld(fp, 8);
            if ra == 0 {
                break;
            }
            let wbase = macdrv_base();
            if wbase != 0 && ra == wbase + 0x1e763 && addr_readable(fp - 0x40) != 0 && addr_readable(fp - 0x39) != 0 {
                let fwd = ld(fp - 0x40, 8);
                let mut fb = SigBuf::<200>::new();
                fb.s(b"\nocerz:   FINISHED cell=").x(fp - 0x48).s(b" fwd=").x(fwd);
                if fwd != 0 && addr_readable(fwd) != 0 && addr_readable(fwd + 0x1f) != 0 {
                    fb.s(b" flags=").x(ld(fwd + 0x10, 8)).s(b" val=").x(ld(fwd + 0x18, 1));
                }
                fb.s(b" stackval=").x(ld(fp - 0x48 + 0x18, 1)).s(b"\n").write2();
            }
            b.s(b" ").x(ra);
            if nfp <= fp {
                break;
            }
            fp = nfp;
            if b.n > 640 - 40 {
                break;
            }
        }
        b.s(b"\n").write2();
    }
    for i in 0..24u32 {
        let r = riphist_at(hn.wrapping_sub(1).wrapping_sub(i));
        if r == 0 || (0..i).any(|j| riphist_at(hn.wrapping_sub(1).wrapping_sub(j)) == r) {
            continue;
        }
        let mut x = SigBuf::<160>::new();
        x.s(b"ocerz:   @").x(r);
        if addr_readable(r) == 0 || addr_readable(r + 15) == 0 {
            x.s(b" (uncommitted)\n").write2();
            continue;
        }
        x.s(b" =");
        const D: &[u8; 16] = b"0123456789abcdef";
        for k in 0..16 {
            let by = ld(r + k, 1) as usize;
            x.s(&[b' ', D[(by >> 4) & 0xf], D[by & 0xf]]);
        }
        x.s(b"\n").write2();
    }
}

/// Port of C `wild_dump` (src/vm.c:2283): the state of a thread whose rip left every mapping.
fn wild_dump() {
    let Some(c) = cur_cpu() else { return };
    crate::cpu::cpu_dump(c);
    let rsp = c.gpr[RSP as usize];
    let mut s = format!("ocerz: WILD-STACK rsp={}:", Hx(rsp));
    for i in 0..24 {
        let a = rsp + 8 * i;
        s.push_str(&format!(" {}", Hx(if addr_readable(a) != 0 { ld(a, 8) } else { 0 })));
    }
    s.push_str("\nocerz: WILD-RIPHIST:");
    let hn = G_RIPHIST_N.get();
    for i in 1..=16 {
        s.push_str(&format!(" {}", Hx(riphist_at(hn.wrapping_sub(i)))));
    }
    diag!("{}\n", s);
}

// TODO(port): initializer at src/vm.c:2319
/// C `static int g_diag_fd` (src/vm.c:2319).
static G_DIAG_FD: AtomicI32 = AtomicI32::new(-1);

/// Port of C `ocerz_diag_init` (src/vm.c:2321): the standard error ocerz started with, kept for fatal reports (see
/// the module documentation).
pub fn diag_init() {
    if G_DIAG_FD.load(Relaxed) < 0 {
        // SAFETY: fcntl(2) duplicating descriptor 2.
        G_DIAG_FD.store(unsafe { libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 64) }, Relaxed);
    }
}

/// Port of C `abort_report` (src/vm.c:2341): OCERZ_ABORT_REPORT's SIGABRT handler, naming the host frames an
/// abort came from and the guest instruction its thread was at, then aborting as before.
extern "C" fn abort_report(sig: i32, _si: *mut libc::siginfo_t, _ctx: *mut c_void) {
    let mut frames = [core::ptr::null_mut::<c_void>(); 48];
    // SAFETY: backtrace(3) into a live array; dladdr(3) lookups; re-raising with the default action.
    unsafe {
        let n = libc::backtrace(frames.as_mut_ptr(), 48);
        let cpu = vm_current_cpu();
        let mut s = format!(
            "ocerz: abort on thread {}, guest rip {}\n",
            libc::pthread_mach_thread_np(libc::pthread_self()),
            Hx(if cpu.is_null() { 0 } else { (*cpu).rip })
        );
        for &f in &frames[1..n.max(1) as usize] {
            let mut di: libc::Dl_info = core::mem::zeroed();
            if libc::dladdr(f, &raw mut di) != 0 && !di.dli_fname.is_null() {
                let base = if di.dli_saddr.is_null() {
                    di.dli_fbase
                } else {
                    di.dli_saddr
                };
                s.push_str(&format!(
                    "ocerz:   {} {}+{}\n",
                    String::from_utf8_lossy(base_name(cbytes(di.dli_fname, b""))),
                    String::from_utf8_lossy(cbytes(di.dli_sname, b"?")),
                    Hx(f as u64 - base as u64)
                ));
            } else {
                s.push_str(&format!("ocerz:   {:p}\n", f));
            }
        }
        diag_out(&s);
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

/// C `int (*)(int, siginfo_t *, void *) ocerz_engine_fault` (a replaceable hook, set once at startup).
pub static ENGINE_FAULT: crate::util::RacyCell<
    Option<unsafe extern "C" fn(i32, *mut libc::siginfo_t, *mut c_void) -> i32>,
> = crate::util::RacyCell::new(None);

/// C `int (*)(void *) ocerz_engine_async` (a replaceable hook, set once at startup).
pub static ENGINE_ASYNC: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void) -> i32>> =
    crate::util::RacyCell::new(None);

/// C `void (*)(uint64_t, uint64_t) ocerz_engine_invalidate` (a replaceable hook, set once at startup).
pub static ENGINE_INVALIDATE: crate::util::RacyCell<Option<unsafe extern "C" fn(u64, u64)>> =
    crate::util::RacyCell::new(None);

/// C `void (*)(uint32_t, uint64_t) ocerz_engine_ldt` (a replaceable hook, set once at startup).
pub static ENGINE_LDT: crate::util::RacyCell<Option<unsafe extern "C" fn(u32, u64)>> = crate::util::RacyCell::new(None);

/// C `int (*)(OcerzCPU *, const void *, uint64_t *) ocerz_engine_gprs_at` (a replaceable hook, set once at startup).
pub static ENGINE_GPRS_AT: crate::util::RacyCell<
    Option<unsafe extern "C" fn(*mut Cpu, *const c_void, *mut u64) -> i32>,
> = crate::util::RacyCell::new(None);

/// C `void (*)(uint32_t, uint32_t, uint32_t *) ocerz_engine_cpuid` (a replaceable hook, set once at startup).
pub static ENGINE_CPUID: crate::util::RacyCell<Option<unsafe extern "C" fn(u32, u32, *mut u32)>> =
    crate::util::RacyCell::new(None);

/// C `int (*)(const void *) ocerz_engine_pc_in_code` (a replaceable hook, set once at startup).
pub static ENGINE_PC_IN_CODE: crate::util::RacyCell<Option<unsafe extern "C" fn(*const c_void) -> i32>> =
    crate::util::RacyCell::new(None);

/// Port of C `crash_handler` (src/vm.c:2367): the handler of SIGSEGV, SIGBUS, SIGILL, SIGTRAP and SIGSYS.  A fault
/// of translated code is turned into the guest's own signal, or recovered from where ocerz caused it; anything else
/// is reported and ends the process.
extern "C" fn crash_handler(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    // SAFETY: the kernel's siginfo and context, valid while the handler runs; the thread's own cpu.
    unsafe { crash_handler_inner(sig, si, ctx) }
}

/// Port of C `ocerz_vm_init` (src/vm.c:3661).
///
/// # Safety
///
/// `vm` must be valid for writes.
pub unsafe fn vm_init(vm: *mut Vm) -> i32 {
    // SAFETY: per the contract; a zeroed VM is valid.
    unsafe {
        G_IMAGE_SLIDE.store(_dyld_get_image_vmaddr_slide(0) as u64, Relaxed);
        core::ptr::write_bytes(vm, 0, 1);
        (*vm).cpu.vm = vm;
        crate::cpu::cpu_reset(&raw mut (*vm).cpu);
        (*vm).jit_enabled = 1;
    }
    OK
}

/// C `static volatile int g_hostsig_probe_state` (src/vm.c:3673).
static G_HOSTSIG_PROBE_STATE: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t g_hostsig_probe_mask` (src/vm.c:3674).
static G_HOSTSIG_PROBE_MASK: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_hostsig_probe_pend` (src/vm.c:3674).
static G_HOSTSIG_PROBE_PEND: AtomicU32 = AtomicU32::new(0);

/// Port of C `hostsig_probe_handler` (src/vm.c:3676): reports the interrupted thread's host signal mask and
/// pending set.
extern "C" fn hostsig_probe_handler(_sig: i32, _si: *mut libc::siginfo_t, uc: *mut c_void) {
    let (mut m, mut p) = (0u32, 0u32);
    // SAFETY: the kernel's context; sigpending(2) into a live set.
    unsafe {
        let mut pend: libc::sigset_t = 0;
        libc::sigpending(&raw mut pend);
        let mask = &raw const (*uc.cast::<libc::ucontext_t>()).uc_sigmask;
        for sg in 1..32 {
            if libc::sigismember(mask, sg) == 1 {
                m |= 1 << sg;
            }
            if libc::sigismember(&raw const pend, sg) == 1 {
                p |= 1 << sg;
            }
        }
    }
    G_HOSTSIG_PROBE_MASK.store(m, Relaxed);
    G_HOSTSIG_PROBE_PEND.store(p, Relaxed);
    G_HOSTSIG_PROBE_STATE.store(2, Release);
}

/// Port of C `hostsig_probe` (src/vm.c:3692): OCERZ_HOSTSIG_PROBE asks a guest thread for its host signal mask
/// with a SIGPROF of its own.
fn hostsig_probe(c: &Cpu, th: libc::pthread_t) {
    // SAFETY: pthread_equal(3), pthread_self(3).
    if getenv(c"OCERZ_HOSTSIG_PROBE").is_none() || unsafe { libc::pthread_equal(th, libc::pthread_self()) } != 0 {
        return;
    }
    // SAFETY: swapping the SIGPROF disposition for the probe and putting it back.
    unsafe {
        let mut sa: libc::sigaction = core::mem::zeroed();
        let mut old: libc::sigaction = core::mem::zeroed();
        sa.sa_sigaction = hostsig_probe_handler as *const () as usize;
        sa.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
        libc::sigemptyset(&raw mut sa.sa_mask);
        if libc::sigaction(libc::SIGPROF, &raw const sa, &raw mut old) != 0 {
            return;
        }
        G_HOSTSIG_PROBE_STATE.store(1, Release);
        let ok = libc::pthread_kill(th, libc::SIGPROF) == 0;
        let mut w = 0;
        while ok && w < 200 && G_HOSTSIG_PROBE_STATE.load(Acquire) != 2 {
            libc::usleep(250);
            w += 1;
        }
        if G_HOSTSIG_PROBE_STATE.load(Acquire) == 2 {
            diag!(
                "ocerz: THREADDUMP-HOSTSIG[{}] cpu#{} host_tid={} mask={} pending={}\n",
                getpid(),
                c.cpu_number as u32,
                Hx(c.host_tid),
                Hx(u64::from(G_HOSTSIG_PROBE_MASK.load(Relaxed))),
                Hx(u64::from(G_HOSTSIG_PROBE_PEND.load(Relaxed)))
            );
        } else {
            diag!(
                "ocerz: THREADDUMP-HOSTSIG[{}] cpu#{} host_tid={} no reply (SIGPROF blocked or thread gone)\n",
                getpid(),
                c.cpu_number as u32,
                Hx(c.host_tid)
            );
        }
        G_HOSTSIG_PROBE_STATE.store(0, Release);
        libc::sigaction(libc::SIGPROF, &raw const old, core::ptr::null_mut());
    }
}

/// Port of C `threaddump_handler` (src/vm.c:3717): OCERZ_THREADDUMP's SIGQUIT handler, every guest thread's state.
extern "C" fn threaddump_handler(_sig: i32, _si: *mut libc::siginfo_t, _ctx: *mut c_void) {
    let now = uptime_ns();
    let n = G_CPUS_N.load(Relaxed) as usize;
    diag!("ocerz: THREADDUMP[{}] begin cpus={}\n", getpid(), n);
    // SAFETY: the registry is read without its lock, as C did: the dump runs when a program hangs.
    let (cpus, threads) = unsafe { (&*G_CPUS.get(), &*G_CPU_THREADS.get()) };
    for i in 0..n {
        let cp = cpus[i];
        if cp.is_null() {
            continue;
        }
        // SAFETY: a registered cpu.
        let c = unsafe { &*cp };
        let k = cpus[..n].iter().position(|&x| x == cp).unwrap_or(i);
        // SAFETY: a registered thread.
        let tport = unsafe { libc::pthread_mach_thread_np(threads[k]) };
        diag!(
            "ocerz: THREADDUMP[{}] cpu#{} host_tid={} port={} rip={} rsp={} rax={} sys={}/{} in_sig={} \
             blocked={:.1}s sigpend={} sigmask={} hostmask={} quit={}/{} usr1={}/{} handback={}\n",
            getpid(),
            c.cpu_number as u32,
            Hx(c.host_tid),
            Hx(u64::from(tport)),
            Hx(c.rip),
            Hx(c.gpr[RSP as usize]),
            Hx(c.gpr[RAX as usize]),
            c.cur_sys_class,
            c.cur_sys_num,
            c.in_sighandler,
            blocked_s(now, c.block_since_ns),
            Hx(c.sig_pending),
            Hx(c.sig_mask),
            Hx(u64::from(c.host_mask_last)),
            c.sig_host_rcvd[libc::SIGQUIT as usize],
            c.sig_delivered[libc::SIGQUIT as usize],
            c.sig_host_rcvd[libc::SIGUSR1 as usize],
            c.sig_delivered[libc::SIGUSR1 as usize],
            c.nested_sig_handback
        );
        hostsig_probe(c, threads[k]);
        let (mut fp, sp) = (c.gpr[RBP as usize], c.gpr[RSP as usize]);
        let mut s = format!(
            "ocerz: THREADDUMP[{}] cpu#{} bt: ret={}",
            getpid(),
            c.cpu_number as u32,
            Hx(if readable(sp) != 0 { ld(sp, 8) } else { 0 })
        );
        for _ in 0..24 {
            if !(fp > 0x1000 && fp & 7 == 0 && readable(fp + 8) != 0) {
                break;
            }
            s.push_str(&format!(" {}", Hx(ld(fp + 8, 8))));
            let nf = ld(fp, 8);
            if nf <= fp {
                break;
            }
            fp = nf;
        }
        diag!("{}\n", s);
        // SAFETY: a registered cpu.
        unsafe { crate::syscall::pe_stack_dump(cp, c"THREADDUMP-PE".as_ptr()) };
        let rn = c.sysring_n;
        for k in rn.saturating_sub(24)..rn {
            let e = &c.sysring[(k % 24) as usize];
            diag!(
                "ocerz: THREADDUMP-RING[{}] cpu#{} {:8.1}ms {}{}/{} a0={} a1={} a2={} ret={} peek={}/{}/{}/{}\n",
                getpid(),
                c.cpu_number as u32,
                (e.t.wrapping_sub(now) as i64) as f64 / 1e6,
                if e.num < 0 { "sig " } else { "" },
                if e.num < 0 { 0 } else { e.num >> 24 },
                if e.num < 0 { -e.num } else { e.num & 0xff_ffff },
                Hx(e.a0),
                Hx(e.a1),
                Hx(e.a2),
                Hx(e.ret),
                Hx(e.peek),
                Hx(e.peek2),
                Hx(e.peek3),
                Hx(e.peek4)
            );
        }
    }
    if getenv(c"OCERZ_HOSTSIG_PROBE").is_some() {
        let n = G_HSIG_N.load(Relaxed);
        // SAFETY: the ring is read without a lock, as C did.
        let ring = unsafe { &*G_HSIG_RING.get() };
        for k in n.saturating_sub(512)..n {
            let e = &ring[(k % 512) as usize];
            diag!(
                "ocerz: HOSTSIGRX[{}] {:10.1}ms sig={} tid={} cpu={:p} cpu#{} from={}\n",
                getpid(),
                (e.t.wrapping_sub(now) as i64) as f64 / 1e6,
                e.sig,
                Hx(e.tid),
                e.cpu,
                // SAFETY: a cpu recorded by the handler, which stays allocated.
                if e.cpu.is_null() {
                    -1
                } else {
                    // SAFETY: a cpu of the table, which outlives this call.
                    unsafe { (*e.cpu).cpu_number }
                },
                e.pid_from
            );
        }
    }
    crate::syscall::bigring_dump();
    diag!("ocerz: THREADDUMP[{}] end\n", getpid());
}

/// Port of C `portdump_handler` (src/vm.c:3773): OCERZ_PORTDUMP's SIGUSR2 handler, the guest threads' Mach state
/// and every receive right with messages waiting.
#[allow(clippy::too_many_lines)]
extern "C" fn portdump_handler(_sig: i32, _si: *mut libc::siginfo_t, _ctx: *mut c_void) {
    use crate::machx::{MACH_PORT_RECEIVE_STATUS_COUNT, MACH_PORT_TYPE_RECEIVE, MachPortStatus};
    let pid = getpid();
    let n = G_CPUS_N.load(Relaxed) as usize;
    let mut names: *mut u32 = core::ptr::null_mut();
    let mut types: *mut u32 = core::ptr::null_mut();
    let (mut ncnt, mut tcnt) = (0u32, 0u32);
    diag!("ocerz: PORTDUMP[{}] begin cpus={}\n", pid, n);
    // SAFETY: a Mach query of this task; the arrays are freed at the end.
    let task = unsafe { mach2::traps::mach_task_self() };
    let pkr =
        // SAFETY: live variables for the answers.
        unsafe { crate::machx::mach_port_names(task, &raw mut names, &raw mut ncnt, &raw mut types, &raw mut tcnt) };
    if pkr != libc::KERN_SUCCESS {
        diag!("ocerz: PORTDUMP[{}] mach_port_names failed kr={}\n", pid, pkr);
        ncnt = 0;
        names = core::ptr::null_mut();
        types = core::ptr::null_mut();
    }
    diag!("ocerz: PORTDUMP[{}] rights={}\n", pid, ncnt);
    // SAFETY: the registry is read without its lock, as C did.
    let cpus = unsafe { &*G_CPUS.get() };
    {
        let now = uptime_ns();
        for &cp in &cpus[..n] {
            if cp.is_null() {
                continue;
            }
            // SAFETY: a registered cpu.
            let c = unsafe { &*cp };
            let mut s = format!(
                "ocerz: PORTDUMP[{}] cpu#{} rip={} rax={} rdi={} blocked={:.1}s rcv_name={} usr1={}/{} sigpend={} \
                 sigmask={} hostmask={}({}) sends:",
                pid,
                c.cpu_number as u32,
                Hx(c.rip),
                Hx(c.gpr[RAX as usize]),
                Hx(c.gpr[RDI as usize]),
                blocked_s(now, c.block_since_ns),
                Hx(u64::from(c.last_rcv_name)),
                c.sig_host_rcvd[30],
                c.sig_delivered[30],
                Hx(c.sig_pending),
                Hx(c.sig_mask),
                Hx(u64::from(c.host_mask_last)),
                c.host_mask_changes
            );
            for k in 0..8.min(c.sendring_n.max(0)) {
                let j = ((c.sendring_n - 1 - k) % 8) as usize;
                s.push_str(&format!(
                    " [id={} port={} sz={}]",
                    c.sendring_id[j],
                    Hx(u64::from(c.sendring_port[j])),
                    c.sendring_sz[j]
                ));
            }
            diag!("{}\n", s);
            let (sp, mut fp) = (c.gpr[RSP as usize], c.gpr[RBP as usize]);
            let mut s = format!(
                "ocerz: PORTDUMP[{}] cpu#{} rsp={} rbp={} ret-chain:",
                pid,
                c.cpu_number as u32,
                Hx(sp),
                Hx(fp)
            );
            for _ in 0..12 {
                if readable(fp) == 0 || readable(fp + 8) == 0 {
                    break;
                }
                s.push_str(&format!(" {}", Hx(ld(fp + 8, 8))));
                let nfp = ld(fp, 8);
                if nfp <= fp {
                    break;
                }
                fp = nfp;
            }
            s.push_str(&format!(
                "\nocerz: PORTDUMP[{}] cpu#{} stackscan:",
                pid, c.cpu_number as u32
            ));
            let mut printed = 0;
            let mut o = 0u64;
            while o < 0x4000 && printed < 40 {
                if readable(sp + o) == 0 {
                    break;
                }
                let v = ld(sp + o, 8);
                if codey(v) {
                    s.push_str(&format!(" +{:x}:{}", o, Hx(v)));
                    printed += 1;
                }
                o += 8;
            }
            diag!("{}\n", s);
            let teb = if c.gs_base != 0 && readable(c.gs_base + 0x30) != 0 {
                ld(c.gs_base + 0x30, 8)
            } else {
                0
            };
            let frame = if teb != 0 && readable(teb + 0x378) != 0 {
                ld(teb + 0x378, 8)
            } else {
                0
            };
            if frame != 0 && readable(frame) != 0 && readable(frame + 0xa0) != 0 {
                let (urip, ursp) = (ld(frame + 0x70, 8), ld(frame + 0x88, 8));
                let ucs = ld(frame + 0x78, 8);
                let wtid = ld_or0(teb + 0x48);
                let mut s = format!(
                    "ocerz: PORTDUMP[{}] cpu#{} teb={} tid={:04x} cs={} pe-rip={} pe-rsp={} pe-scan:",
                    pid,
                    c.cpu_number as u32,
                    Hx(teb),
                    wtid,
                    Hx(ucs),
                    Hx(urip),
                    Hx(ursp)
                );
                let mut printed = 0;
                let mut o = 0u64;
                while o < 0x8000 && printed < 48 {
                    if readable(ursp + o) == 0 {
                        break;
                    }
                    let v = ld(ursp + o, 8);
                    if codey(v) {
                        s.push_str(&format!(" +{:x}:{}", o, Hx(v)));
                        printed += 1;
                    }
                    o += 8;
                }
                diag!("{}\n", s);
            } else {
                diag!(
                    "ocerz: PORTDUMP[{}] cpu#{} teb={} frame={} (no pe frame)\n",
                    pid,
                    c.cpu_number as u32,
                    Hx(teb),
                    Hx(frame)
                );
            }
        }
    }
    // SAFETY: reading the SIGUSR1 disposition and the calling thread's mask.
    unsafe {
        let mut cur: libc::sigaction = core::mem::zeroed();
        let mut hm: libc::sigset_t = 0;
        if libc::sigaction(libc::SIGUSR1, core::ptr::null(), &raw mut cur) == 0 {
            diag!(
                "ocerz: PORTDUMP[{}] host SIGUSR1 disposition={:p} (async_sig_handler={:p}) flags={}\n",
                pid,
                cur.sa_sigaction as *const c_void,
                async_sig_handler as *const () as *const c_void,
                Hx(cur.sa_flags as u32 as u64)
            );
        }
        if libc::pthread_sigmask(libc::SIG_BLOCK, core::ptr::null(), &raw mut hm) == 0 {
            diag!(
                "ocerz: PORTDUMP[{}] this host thread sigmask has SIGUSR1 blocked={}\n",
                pid,
                libc::sigismember(&raw const hm, libc::SIGUSR1)
            );
        }
    }
    if getenv(c"OCERZ_PORTDUMP_KICK").is_some() {
        let nb = n.min(64);
        let mut before = [0u32; 64];
        for i in 0..nb {
            if !cpus[i].is_null() {
                // SAFETY: a registered cpu.
                before[i] = unsafe { (*cpus[i]).sig_host_rcvd[30] };
            }
        }
        // SAFETY: registered cpus and their threads; pthread_kill(3), usleep(3).
        unsafe {
            let self_ = libc::pthread_self();
            let other = |c: &Cpu| {
                !c.host_pthread.is_null() && libc::pthread_equal(c.host_pthread as libc::pthread_t, self_) == 0
            };
            for &cp in &cpus[..nb] {
                if cp.is_null() || !other(&*cp) {
                    continue;
                }
                let rc = libc::pthread_kill((*cp).host_pthread as libc::pthread_t, libc::SIGUSR1);
                if rc != 0 {
                    diag!(
                        "ocerz: PORTDUMP[{}] KICK cpu#{} pthread_kill failed rc={}\n",
                        pid,
                        (*cp).cpu_number as u32,
                        rc
                    );
                }
            }
            libc::usleep(400_000);
            for (i, &cp) in cpus[..nb].iter().enumerate() {
                if cp.is_null() {
                    continue;
                }
                let c = &*cp;
                diag!(
                    "ocerz: PORTDUMP[{}] KICK cpu#{} kport={} rcvd {} -> {} delivered={}{}\n",
                    pid,
                    c.cpu_number as u32,
                    Hx(u64::from(c.host_kport)),
                    before[i],
                    c.sig_host_rcvd[30],
                    c.sig_delivered[30],
                    if c.sig_host_rcvd[30] == before[i] && other(c) {
                        "   <== NOT RECEIVED"
                    } else {
                        ""
                    }
                );
            }
        }
    }
    // SAFETY: the arrays mach_port_names returned, freed after.
    unsafe {
        for i in 0..ncnt as usize {
            if *types.add(i) & MACH_PORT_TYPE_RECEIVE == 0 {
                continue;
            }
            let name = *names.add(i);
            let mut st = MachPortStatus::default();
            let mut cnt = MACH_PORT_RECEIVE_STATUS_COUNT;
            if mach2::mach_port::mach_port_get_attributes(
                task,
                name,
                mach2::port::MACH_PORT_RECEIVE_STATUS,
                (&raw mut st).cast(),
                &raw mut cnt,
            ) != libc::KERN_SUCCESS
                || st.mps_msgcount == 0
            {
                continue;
            }
            let (mut seq, mut msize, mut mid) = (0u32, 0u32, 0i32);
            let mut tinfo = [0u8; 68];
            let mut tsz = tinfo.len() as u32;
            let pk = crate::machx::mach_port_peek(
                task,
                name,
                0,
                &raw mut seq,
                &raw mut msize,
                &raw mut mid,
                tinfo.as_mut_ptr(),
                &raw mut tsz,
            );
            diag!(
                "ocerz: PORTDUMP[{}] port={} msgs={} psets={} srights={} sorights={} peek_kr={} id={} size={}\n",
                pid,
                Hx(u64::from(name)),
                st.mps_msgcount,
                st.mps_pset,
                st.mps_srights as u32,
                st.mps_sorights,
                pk,
                Hx(u64::from(mid as u32)),
                msize
            );
        }
        mach2::vm::mach_vm_deallocate(task, names as u64, u64::from(ncnt) * 4);
        mach2::vm::mach_vm_deallocate(task, types as u64, u64::from(tcnt) * 4);
    }
}

/// Port of C `ocerz_vm_install_handlers` (src/vm.c:3910): the process's signal handlers and the diagnostic traps
/// the environment asks for; the VM becomes the process's.
///
/// # Safety
///
/// `vm` must live for the process.
pub unsafe fn vm_install_handlers(vm: *mut Vm) {
    install_kick_handler();
    G_NO_SIGNAL_STOP.store(i32::from(getenv(c"OCERZ_NO_SIGNAL_STOP").is_some()), Relaxed);
    crate::interp::CFTRAP_ON.store(i32::from(getenv(c"OCERZ_CFTRAP").is_some()), Relaxed);
    G_CRASH_STACK.store(i32::from(getenv(c"OCERZ_CRASH_STACK").is_some()), Relaxed);
    G_SIGTRACE.store(i32::from(getenv(c"OCERZ_SIGTRACE").is_some()), Relaxed);
    G_WINEFAULTLOG.store(i32::from(getenv(c"OCERZ_WINEFAULTLOG").is_some()), Relaxed);
    if let Some(v) = env_u64(c"OCERZ_WATCHLEN") {
        WATCH_LEN.store(v, Relaxed);
    }
    if let Some(v) = env_u64(c"OCERZ_WATCH") {
        WATCH_ADDR.store(v, Relaxed);
    }
    if let Some(v) = env_u64(c"OCERZ_STVAL") {
        WATCH_VAL.store(v, Relaxed);
    }
    WATCH_SHADOW.store(u64::from(getenv(c"OCERZ_SHADOWST").is_some()), Relaxed);
    if let Some(v) = env_u64(c"OCERZ_EXCTRAP") {
        EXC_TRAP.store(v, Relaxed);
    }
    if let Some(v) = env_u64(c"OCERZ_SELTRAP") {
        OCERZ_SEL_TRAP.store(v, Relaxed);
    }
    if let Some(v) = env_u64(c"OCERZ_ARGTRAP") {
        ARG_TRAP.store(v, Relaxed);
    }
    if let Some(v) = env_u64(c"OCERZ_CTXTRAP") {
        OCERZ_CTX_TRAP.store(v, Relaxed);
    }
    if let (Some(lo), Some(hi)) = (env_u64(c"OCERZ_BT_LO"), env_u64(c"OCERZ_BT_HI")) {
        BT_LO.store(lo, Relaxed);
        BT_HI.store(hi, Relaxed);
    }
    static ALT_SP: AtomicU64 = AtomicU64::new(0);
    if ALT_SP.load(Relaxed) == 0 {
        let size = (libc::SIGSTKSZ).max(0x10000);
        // SAFETY: an anonymous mapping for the signal stack, kept for the process.
        unsafe {
            let sp = libc::mmap(
                core::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            );
            if sp != libc::MAP_FAILED {
                let ss = libc::stack_t {
                    ss_sp: sp,
                    ss_size: size,
                    ss_flags: 0,
                };
                libc::sigaltstack(&raw const ss, core::ptr::null_mut());
                ALT_SP.store(sp as u64, Relaxed);
            }
        }
    }
    let install = |sig: i32, f: usize, flags: i32| {
        // SAFETY: installing a handler of this module; a zeroed sigaction is a valid record.
        unsafe {
            let mut sa: libc::sigaction = core::mem::zeroed();
            sa.sa_sigaction = f;
            sa.sa_flags = flags;
            libc::sigaction(sig, &raw const sa, core::ptr::null_mut());
        }
    };
    let crash_flags =
        libc::SA_SIGINFO | libc::SA_NODEFER | if ALT_SP.load(Relaxed) != 0 { libc::SA_ONSTACK } else { 0 };
    for sig in [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGTRAP, libc::SIGSYS] {
        install(sig, crash_handler as *const () as usize, crash_flags);
    }
    if getenv(c"OCERZ_ABORT_REPORT").is_some() {
        install(
            libc::SIGABRT,
            abort_report as *const () as usize,
            libc::SA_SIGINFO | libc::SA_RESETHAND,
        );
    }
    let async_flags = libc::SA_SIGINFO | libc::SA_NODEFER;
    install(libc::SIGQUIT, async_sig_handler as *const () as usize, async_flags);
    if getenv(c"OCERZ_RIPDUMP").is_some() {
        install(libc::SIGUSR1, ripdump_handler as *const () as usize, async_flags);
    } else {
        install(libc::SIGUSR1, async_sig_handler as *const () as usize, async_flags);
    }
    if getenv(c"OCERZ_PORTDUMP").is_some() {
        install(libc::SIGUSR2, portdump_handler as *const () as usize, async_flags);
        diag!("ocerz: PORTDUMP[{}] armed\n", getpid());
    }
    install(libc::SIGINFO, threaddump_handler as *const () as usize, async_flags);
    G_VM.store(vm, Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if (*vm).jit_enabled != 0 && (*vm).jit.is_null() {
            (*vm).jit = crate::jit::jit_create(vm);
        }
    }
}

/// Port of C `ocerz_peek_dump` (src/vm.c:4006): OCERZ_PEEK's words, with the host region each lies in.
pub fn peek_dump(tag: &str) {
    let Some(pk) = getenv(c"OCERZ_PEEK") else { return };
    let mut s = format!("ocerz: peek({}):", tag);
    let mut pk = pk.as_ptr();
    // SAFETY: strtoull(3) walking a NUL-terminated string; mach_vm_region(3) into a live record.
    unsafe {
        while *pk != 0 {
            let mut end: *mut c_char = core::ptr::null_mut();
            let a = libc::strtoull(pk, &raw mut end, 0);
            pk = end;
            if *pk == b',' as c_char {
                pk = pk.add(1);
            }
            s.push_str(&format!(" [{}]=", Hx(a)));
            if addr_readable(a) != 0 || crate::cache::ocerz_cache_region(a as usize) != 0 {
                s.push_str(&format!("{}", Hx(ld(a, 8))));
            } else {
                s.push_str("uncommitted");
            }
            let mut ra = a;
            let mut rs = 0u64;
            let mut bi: mach2::vm_region::vm_region_basic_info_data_64_t = core::mem::zeroed();
            let mut bc = mach2::vm_region::vm_region_basic_info_data_64_t::count();
            let mut ob: u32 = 0;
            let task = mach2::traps::mach_task_self();
            if mach2::vm::mach_vm_region(
                task,
                &raw mut ra,
                &raw mut rs,
                mach2::vm_region::VM_REGION_BASIC_INFO_64,
                (&raw mut bi).cast(),
                &raw mut bc,
                &raw mut ob,
            ) == libc::KERN_SUCCESS
            {
                if ob != 0 {
                    mach2::mach_port::mach_port_deallocate(task, ob);
                }
                s.push_str(&format!(
                    "{{region {}+{} {}{}{}}}",
                    Hx(ra),
                    Hx(rs),
                    if bi.protection & libc::VM_PROT_READ != 0 {
                        'r'
                    } else {
                        '-'
                    },
                    if bi.protection & libc::VM_PROT_WRITE != 0 {
                        'w'
                    } else {
                        '-'
                    },
                    if bi.protection & libc::VM_PROT_EXECUTE != 0 {
                        'x'
                    } else {
                        '-'
                    }
                ));
            }
            if end.is_null() {
                break;
            }
        }
    }
    diag!("{}\n", s);
}

/// C `static uint64_t g_call_sentinel` (src/vm.c:4042).
static G_CALL_SENTINEL: AtomicU64 = AtomicU64::new(0);

/// C `static pthread_once_t g_call_sentinel_once` (src/vm.c:4043).
static G_CALL_SENTINEL_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `call_sentinel_init` (src/vm.c:4045): a page of int3 at 0x500000000 a guest call returns into.
fn call_sentinel_init() -> u64 {
    let want = 0x5_0000_0000usize as *mut c_void;
    // SAFETY: an anonymous mapping at a hint, kept for the process.
    let s = unsafe {
        let p = libc::mmap(
            want,
            0x1000,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        );
        if p == want {
            core::ptr::write_bytes(p.cast::<u8>(), 0xcc, 0x1000);
            0x5_0000_0000
        } else {
            if p != libc::MAP_FAILED {
                libc::munmap(p, 0x1000);
            }
            CALL_SENTINEL
        }
    };
    ocerz_log!("vm: call sentinel page at {}\n", Hx(s));
    s
}

/// Port of C `ocerz_vm_call_sentinel` (src/vm.c:4060).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_vm_call_sentinel() -> u64 {
    vm_call_sentinel()
}

/// Port of C `cpu_copy_for_call` (src/vm.c:4070): a callback's cpu starts as a copy of its caller's, less two
/// rings it has no use for, which are 6 of the struct's 8 KB and made copying it most of what a callback cost.
/// Its return-address stack starts empty: a translated ret pops only what the callback's own calls pushed, finds
/// ras_top 0 below that and looks its target up, as it would after a mismatch (where the ring wraps without that
/// check, it starts zeroed instead).  Its syscall ring starts over.
///
/// # Safety
///
/// `dst` valid for writes of a cpu, `src` for reads; they do not overlap.
unsafe fn cpu_copy_for_call(dst: *mut Cpu, src: *const Cpu) {
    use core::mem::offset_of;
    const RAS0: usize = offset_of!(Cpu, ras);
    const RAS1: usize = offset_of!(Cpu, fp_ckpt);
    const RING0: usize = offset_of!(Cpu, sysring);
    const RING1: usize = offset_of!(Cpu, sysring_n);
    const _: () = assert!(RAS0 < RAS1 && RAS1 < RING0 && RING0 < RING1, "Cpu's rings moved");
    // SAFETY: per the contract; the byte ranges lie inside the struct.
    unsafe {
        let (d, s) = (dst.cast::<u8>(), src.cast::<u8>());
        core::ptr::copy_nonoverlapping(s, d, RAS0);
        core::ptr::copy_nonoverlapping(s.add(RAS1), d.add(RAS1), RING0 - RAS1);
        core::ptr::copy_nonoverlapping(s.add(RING1), d.add(RING1), size_of::<Cpu>() - RING1);
        (*dst).ras_top = 0;
        (*dst).sysring_n = 0;
        if crate::jit::jit_ras_wraps() != 0 {
            core::ptr::write_bytes(&raw mut (*dst).ras, 0, 1);
        }
    }
}

/// Port of C `vm_call_core` (src/vm.c:4086): runs the guest function `func` on the calling thread as a callback,
/// with its own copy of the caller's cpu, until it returns to the sentinel.  1 when the call did not return
/// (the process exited, or the thread was ended), 0 when it did.
///
/// # Safety
///
/// `vm` valid; `call` valid; `stack_top` a guest stack with room for the arguments.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
unsafe fn vm_call_core(
    vm: *mut Vm,
    func: u64,
    call: *mut GuestCall,
    ngpr: i32,
    nxmm: i32,
    stack_top: u64,
    context: Option<u64>,
    m32_sentinel: u32,
) -> i32 {
    const AR: [u32; 6] = [RDI, RSI, RDX, RCX, R8, R9];
    let sentinel = if m32_sentinel != 0 {
        u64::from(m32_sentinel)
    } else {
        vm_call_sentinel()
    };
    let prev_cpu = G_CUR_CPU.get();
    // SAFETY: every field of a cpu is valid zeroed; it is filled from the caller's below.
    let mut local: Box<Cpu> = Box::new(unsafe { core::mem::zeroed() });
    let lp: *mut Cpu = &raw mut *local;
    // SAFETY: per the contract; `prev_cpu` is the calling thread's cpu.
    unsafe {
        cpu_copy_for_call(
            lp,
            if prev_cpu.is_null() {
                &raw const (*vm).cpu
            } else {
                prev_cpu
            },
        );
        let l = &mut *lp;
        l.sig_pending = if prev_cpu.is_null() {
            0
        } else {
            atomic_u64(&raw mut (*prev_cpu).sig_pending).swap(0, SeqCst)
        };
        l.sig_host_rcvd = [0; 32];
        l.sig_delivered = [0; 32];
        l.terminated = 0;
        l.suspend_count = 0;
        l.susp_parked = 0;
        l.susp_host = 0;
        l.susp_have_gpr = 0;
        l.host_pthread = libc::pthread_self() as *mut c_void;
        l.host_tsd = host_tsd_self();
        l.host_kport = libc::pthread_mach_thread_np(libc::pthread_self());
        l.bridge_depth = crate::bridge::bridge_depth_ptr();
        l.jit_lock_depth = crate::jit::jit_lock_depth_ptr();
        libc::pthread_threadid_np(0, &raw mut l.host_tid);
    }
    // SAFETY: the caller's cpu.
    let prev_kport = if prev_cpu.is_null() {
        0
    } else {
        // SAFETY: a cpu of the table, which outlives this call.
        unsafe { (*prev_cpu).host_kport }
    };
    // SAFETY: per the contract.
    let c = unsafe { &mut *call };
    for i in 0..(ngpr.clamp(0, 6) as usize) {
        local.gpr[AR[i] as usize] = c.gpr[i];
    }
    for i in 0..(nxmm.clamp(0, 8) as usize) {
        local.xmm[i].lo = c.xmm[i];
        local.xmm[i].hi = 0;
    }
    if let Some(ctx) = context {
        local.gpr[R13 as usize] = ctx;
    }
    let nstack = c.nstack.clamp(0, 16) as u64;
    let sp = if m32_sentinel != 0 {
        let argbase = ((stack_top & !0xf) - 4 * nstack) & !0xf;
        let sp = argbase - 4;
        ocerz_st(sp, 4, sentinel);
        for i in 0..nstack {
            ocerz_st(argbase + 4 * i, 4, u64::from(c.stack[i as usize] as u32));
        }
        sp
    } else {
        let argbase = ((stack_top & !0xf) - 8 * nstack) & !0xf;
        let sp = argbase - 8;
        ocerz_st(sp, 8, sentinel);
        for i in 0..nstack {
            ocerz_st(argbase + 8 * i, 8, c.stack[i as usize]);
        }
        sp
    };
    local.gpr[RSP as usize] = sp;
    local.rip = func;
    G_CUR_CPU.set(lp);
    let (icap, prof) = icap_prof();
    // SAFETY: per the contract.
    let vmr = unsafe { &mut *vm };
    let mut prof_next = if prof != 0 { vmr.insn_count + prof } else { 0 };
    let (mtrace_lo, _) = mtrace_range();
    let any_diag = EXC_TRAP.load(Relaxed) != 0
        || OCERZ_SEL_TRAP.load(Relaxed) != 0
        || ARG_TRAP.load(Relaxed) != 0
        || OCERZ_CTX_TRAP.load(Relaxed) != 0
        || BT_LO.load(Relaxed) != 0
        || prof != 0
        || !riptraps().is_empty()
        || icap != 0
        || mtrace_lo != 0;
    let mut jb = RecoverBuf::default();
    let prev_recover = G_SIG_RECOVER.get();
    G_SIG_RECOVER.set(&raw mut jb);
    // The host code that called in gets its own FPCR back, without the AH bit guest code runs with (the cpu module).
    let afp_crossing = crate::cpu::AFP_CROSSING.load(Relaxed) != 0;
    let caller_fpcr = if afp_crossing { crate::cpu::fpcr_read() } else { 0 };
    let outer_loops = T_GUEST_LOOPS.get();
    let cheap = !env_set!(c"OCERZ_NO_CHEAP_CALLBACK");
    if outer_loops == 0 || !cheap {
        host_sigmask_clear("callback");
    }
    T_GUEST_LOOPS.set(outer_loops + 1);
    let jmark = crate::jit::jit_thread_mark();
    let mut jumped: i64 = 0;
    loop {
        if jumped != 0 && cheap {
            callback_recovered((&raw const jb).cast());
        }
        let mut esc_r = if jumped == 2 { T_JIT_ESCAPE_R.get() } else { 0 };
        T_JIT_ESCAPE_R.set(0);
        crate::jit::jit_thread_restore(jmark);
        G_CUR_CPU.set(lp);
        // SAFETY: `lp` is the callback's cpu, alive for this call.
        crate::cpu::apply_mxcsr_round(unsafe { (*lp).mxcsr });
        if !prev_cpu.is_null() {
            let _g = locked(&G_CPUS_LOCK);
            // SAFETY: the caller's cpu.
            unsafe { (*prev_cpu).host_kport = 0 };
        }
        // SAFETY: the callback's cpu stays valid until it is unregistered below.
        unsafe { cpu_register(lp) };
        // SAFETY: the loop's frames hold nothing that needs dropping at a point a fault may jump from; the state it
        // shares with this frame is reached through `lp` and `vm`, which outlive the call.
        jumped = unsafe {
            crate::recover::with_recovery(&raw mut jb, || {
                let l = &mut *lp;
                let vmr = &mut *vm;
                while l.rip != sentinel && vmr.exited == 0 && l.terminated == 0 {
                    vm_suspend_point(lp);
                    if l.sig_stop_n != 0 {
                        crate::jit::jit_signal_unstop(vm, lp);
                    }
                    if esc_r == 0
                        && l.interp_once == 0
                        && crate::m32::M32_ACTIVE.load(Relaxed) == 0
                        && G_NO_SIGNAL_STOP.load(Relaxed) == 0
                        && (atomic_u64(&raw mut l.sig_pending).load(Relaxed) & !l.sig_mask != 0
                            || ocerz_peek_pending_async_sig() != 0)
                    {
                        crate::syscall::guest_deliver_pending(vm, lp);
                    }
                    riphist_push(l.rip);
                    let mtrace_hit = any_diag && call_diag(vmr, l, func, prof, &mut prof_next, icap);
                    let r = if let Some(run) = ENGINE_RUN.read() {
                        run(vm, lp)
                    } else if esc_r != 0 {
                        let r = esc_r;
                        esc_r = 0;
                        if r == EUNSUP {
                            crate::interp::interp_step(vm, lp)
                        } else {
                            r
                        }
                    } else if mtrace_hit || l.interp_once != 0 {
                        let was_once = l.interp_once;
                        l.interp_once = 0;
                        let r = crate::interp::interp_step(vm, lp);
                        if was_once != 0 && getenv(c"OCERZ_CPFAULTLOG").is_some() {
                            diag!(
                                "ocerz: INTERP-ONCE done -> rip={} rax={} rcx={} rdx={} r={}\n",
                                Hx(l.rip),
                                Hx(l.gpr[RAX as usize]),
                                Hx(l.gpr[RCX as usize]),
                                Hx(l.gpr[RDX as usize]),
                                r
                            );
                        }
                        r
                    } else if vmr.jit_enabled != 0 && {
                        if vmr.jit.is_null() {
                            vmr.jit = crate::jit::jit_create(vm);
                        }
                        !vmr.jit.is_null()
                    } {
                        let r = crate::jit::jit_step(vm, lp);
                        if r == EUNSUP {
                            crate::interp::interp_step(vm, lp)
                        } else {
                            r
                        }
                    } else {
                        crate::interp::interp_step(vm, lp)
                    };
                    if r == crate::interp::STEP_EXIT as i32 {
                        break;
                    }
                    if r == crate::interp::STEP_FATAL as i32 {
                        call_fatal(vmr, l, func);
                        break;
                    }
                }
                0
            })
        };
        if jumped == 0 {
            break;
        }
    }
    // SAFETY: the callback's cpu; the caller's cpu.
    unsafe {
        if local.sig_stop_n != 0 {
            crate::jit::jit_signal_unstop(vm, lp);
        }
        cpu_unregister(lp);
        if !prev_cpu.is_null() {
            let _g = locked(&G_CPUS_LOCK);
            (*prev_cpu).host_kport = prev_kport;
        }
        T_GUEST_LOOPS.set(outer_loops);
        G_SIG_RECOVER.set(prev_recover);
        if !prev_cpu.is_null() && vmr.jit_ordered_required.load(Relaxed) != 0 {
            crate::util::atomic_u32(&raw mut (*prev_cpu).ras_top).store(0, Release);
        }
        G_CUR_CPU.set(prev_cpu);
        let left = atomic_u64(&raw mut (*lp).sig_pending).swap(0, SeqCst);
        if !prev_cpu.is_null() {
            if left != 0 {
                atomic_u64(&raw mut (*prev_cpu).sig_pending).fetch_or(left, SeqCst);
                (*prev_cpu).nested_sig_handback += 1;
            }
            for s in 1..32 {
                if local.sig_host_rcvd[s] != 0 {
                    crate::util::atomic_u32(&raw mut (*prev_cpu).sig_host_rcvd[s])
                        .fetch_add(local.sig_host_rcvd[s], Relaxed);
                }
                if local.sig_delivered[s] != 0 {
                    crate::util::atomic_u32(&raw mut (*prev_cpu).sig_delivered[s])
                        .fetch_add(local.sig_delivered[s], Relaxed);
                }
            }
        } else if left != 0 {
            G_PENDING_ASYNC_MASK.with(|m| m.fetch_or((left << 1) as u32, SeqCst));
        }
    }
    c.rax = local.gpr[RAX as usize];
    c.xmm0 = local.xmm[0].lo;
    c.rdx = local.gpr[RDX as usize];
    c.xmm1 = local.xmm[1].lo;
    if m32_sentinel != 0 {
        c.rax &= 0xffff_ffff;
        c.rdx &= 0xffff_ffff;
        c.xmm0 = local.fpr[(local.ftop & 7) as usize].to_bits();
    }
    if afp_crossing {
        crate::cpu::afp_native_restore(caller_fpcr);
    }
    i32::from(local.rip != sentinel || vmr.exited != 0)
}

/// Port of C `ocerz_vm_call32` (src/vm.c:4390): an i386 guest call with its own sentinel.
///
/// # Safety
///
/// As `vm_call_core`.
pub unsafe fn vm_call32(vm: *mut Vm, func: u32, call: *mut GuestCall, stack_top: u32, sentinel: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe { vm_call_core(vm, u64::from(func), call, 0, 0, u64::from(stack_top), None, sentinel) }
}

/// Port of C `ocerz_vm_call` (src/vm.c:4395).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_vm_call(vm: *mut Vm, func: u64, args: *const u64, nargs: i32, stack_top: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe { vm_call(vm, func, args, nargs, stack_top) }
}

/// Port of C `ocerz_vm_call_abi` (src/vm.c:4405): a guest call with the System V argument registers set.
///
/// # Safety
///
/// As `vm_call_core`.
pub unsafe fn vm_call_abi(vm: *mut Vm, func: u64, call: *mut GuestCall, stack_top: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe { vm_call_core(vm, func, call, 6, 8, stack_top, None, 0) }
}

/// Port of C `ocerz_vm_call_swift_context` (src/vm.c:4410): a Swift guest call with its context in r13.
///
/// # Safety
///
/// As `vm_call_core`.
pub unsafe fn vm_call_swift_context(vm: *mut Vm, func: u64, context: u64, stack_top: u64) -> i32 {
    // SAFETY: a zeroed call record is valid; per the contract.
    unsafe {
        let mut call: GuestCall = core::mem::zeroed();
        vm_call_core(vm, func, &raw mut call, 0, 0, stack_top, Some(context), 0)
    }
}

/// C `OCERZ_ATTACH_REGION` (src/vm.c:4417).
const ATTACH_REGION: u64 = 0x200000u64;

/// C `OCERZ_ATTACH_BLOCK` (src/vm.c:4418).
const ATTACH_BLOCK: u64 = 0x1f0000u64;

/// C `AttachedThread` (vm.c:4421).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AttachedThread {
    pub cpu: Cpu,
    pub region: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(AttachedThread, cpu) == 0);
    assert!(core::mem::offset_of!(AttachedThread, region) == 8224);
    assert!(core::mem::size_of::<AttachedThread>() == 8240);
    assert!(core::mem::align_of::<AttachedThread>() == 16);
};

impl Default for AttachedThread {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OCERZ_ATTACH_MAX` (src/vm.c:4426).
const ATTACH_MAX: u64 = 1024u64;

thread_local! {
    /// C `static __thread AttachedThread * g_attached` (src/vm.c:4428).
    static G_ATTACHED: core::cell::Cell<*mut AttachedThread> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/vm.c:4429:8)` (vm.c:4429).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GAttachStacksT {
    pub thread: libc::pthread_t,
    pub region: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GAttachStacksT, thread) == 0);
    assert!(core::mem::offset_of!(GAttachStacksT, region) == 8);
    assert!(core::mem::size_of::<GAttachStacksT>() == 16);
    assert!(core::mem::align_of::<GAttachStacksT>() == 8);
};

impl Default for GAttachStacksT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/vm.c:4429:8)[1024] g_attach_stacks` (src/vm.c:4432).
static G_ATTACH_STACKS: crate::util::RacyCell<[GAttachStacksT; 1024]> =
    // SAFETY: all-zero bytes are a valid `[GAttachStacksT; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_attach_stacks_n` (src/vm.c:4433).
static G_ATTACH_STACKS_N: AtomicI32 = AtomicI32::new(0);

/// C `static pthread_key_t g_attach_key` (src/vm.c:4434).
static G_ATTACH_KEY: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic int g_attach_key_ok` (src/vm.c:4435).
static G_ATTACH_KEY_OK: AtomicI32 = AtomicI32::new(0);

/// C `static pthread_once_t g_attach_once` (src/vm.c:4436).
static G_ATTACH_ONCE: crate::util::RacyCell<libc::pthread_once_t> = crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `attach_release` (src/vm.c:4438): a host thread's guest personality torn down.
///
/// # Safety
///
/// `at` must be an attached record of the calling thread, made by `thread_attach`.
unsafe fn attach_release(at: *mut AttachedThread) {
    // SAFETY: per the contract; the registries are changed under G_CPUS_LOCK.
    unsafe {
        let self_ = libc::pthread_self();
        {
            let _g = locked(&G_CPUS_LOCK);
            let (cpus, threads) = (&mut *G_CPUS.get(), &mut *G_CPU_THREADS.get());
            let mut i = 0;
            while i < G_CPUS_N.load(Relaxed) as usize {
                if cpus[i] == &raw mut (*at).cpu || libc::pthread_equal(threads[i], self_) != 0 {
                    let last = G_CPUS_N.fetch_sub(1, Relaxed) as usize - 1;
                    cpus[i] = cpus[last];
                    threads[i] = threads[last];
                    cpus[last] = core::ptr::null_mut();
                } else {
                    i += 1;
                }
            }
            let stacks = &mut *G_ATTACH_STACKS.get();
            let n = G_ATTACH_STACKS_N.load(Relaxed) as usize;
            if let Some(i) = stacks[..n].iter().position(|s| s.region == (*at).region) {
                stacks[i] = stacks[n - 1];
                G_ATTACH_STACKS_N.store(n as i32 - 1, Relaxed);
            }
        }
        G_ATTACHED.set(core::ptr::null_mut());
        G_CUR_CPU.set(core::ptr::null_mut());
        crate::dyld::tlv_release_thread((*at).cpu.gs_base);
        crate::mem::unmap((*at).region, ATTACH_REGION);
        libc::free((*at).cpu.btrace.cast());
        libc::free(at.cast());
    }
}

/// Port of C `attach_thread_exit` (src/vm.c:4466): the pthread key's destructor.
unsafe extern "C" fn attach_thread_exit(arg: *mut c_void) {
    if !arg.is_null() {
        // SAFETY: the key holds the exiting thread's record.
        unsafe { attach_release(arg.cast()) };
    }
}

/// Port of C `attach_key_init` (src/vm.c:4472).
fn attach_key_init() {
    let mut key: libc::pthread_key_t = 0;
    // SAFETY: pthread_key_create(3) with a destructor of this module.
    if unsafe { libc::pthread_key_create(&raw mut key, Some(attach_thread_exit)) } == 0 {
        G_ATTACH_KEY.store(key as u64, Relaxed);
        G_ATTACH_KEY_OK.store(1, Release);
    }
}

/// Port of C `attach_record` (src/vm.c:4478): the calling thread's attached record, if any.
fn attach_record() -> *mut AttachedThread {
    let at = G_ATTACHED.get();
    if !at.is_null() {
        return at;
    }
    if G_ATTACH_KEY_OK.load(Acquire) == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: a key created by attach_key_init.
    unsafe { libc::pthread_getspecific(G_ATTACH_KEY.load(Relaxed) as libc::pthread_key_t) }.cast()
}

/// Port of C `attach_cpu_number` (src/vm.c:4487): the cpu number an attached thread reports, round robin over the
/// host's cpus but the first.
fn attach_cpu_number() -> i32 {
    static SEQ: AtomicI32 = AtomicI32::new(0);
    static NCPU: AtomicI32 = AtomicI32::new(0);
    let mut n = NCPU.load(Relaxed);
    if n == 0 {
        let mut sz = size_of::<i32>();
        // SAFETY: sysctlbyname(3) into a live integer.
        if unsafe {
            libc::sysctlbyname(
                c"hw.activecpu".as_ptr(),
                (&raw mut n).cast(),
                &raw mut sz,
                core::ptr::null_mut(),
                0,
            )
        } != 0
            || n < 1
        {
            n = 1;
        }
        NCPU.store(n, Relaxed);
    }
    let idx = SEQ.fetch_add(1, Relaxed);
    1 + idx % if n > 1 { n - 1 } else { 1 }
}

/// Port of C `ocerz_thread_attach` (src/vm.c:4502): gives a host thread that calls into guest code (a native
/// callback in native mode) a guest personality of its own: a cpu, a guest stack and a thread block.
///
/// # Safety
///
/// `vm` must be null or live for the process.
pub unsafe fn thread_attach(vm: *mut Vm) -> *mut Cpu {
    let cur = G_CUR_CPU.get();
    if !cur.is_null() {
        return cur;
    }
    if vm.is_null() {
        return core::ptr::null_mut();
    }
    let at = attach_record();
    if !at.is_null() {
        G_ATTACHED.set(at);
        // SAFETY: the thread's own record.
        let cpu = unsafe { &raw mut (*at).cpu };
        G_CUR_CPU.set(cpu);
        return cpu;
    }
    let mut tid = 0u64;
    // SAFETY: the calling thread's id.
    unsafe { libc::pthread_threadid_np(0, &raw mut tid) };
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(attach_key_init);
    if G_ATTACH_KEY_OK.load(Acquire) == 0 {
        diag!(
            "ocerz: vm: cannot attach host thread {}: no pthread key could be created to tear its guest personality \
             down when it exits\n",
            Hx(tid)
        );
        return core::ptr::null_mut();
    }
    let region = crate::mem::ocerz_map_anywhere(ATTACH_REGION, libc::PROT_READ | libc::PROT_WRITE);
    if region == 0 {
        diag!(
            "ocerz: vm: cannot attach host thread {}: no room in guest memory for its {}-byte guest stack and \
             thread block\n",
            Hx(tid),
            Hx(ATTACH_REGION)
        );
        return core::ptr::null_mut();
    }
    // SAFETY: calloc(3) of a record whose fields are all valid zeroed.
    let at: *mut AttachedThread = unsafe { libc::calloc(1, size_of::<AttachedThread>()) }.cast();
    if at.is_null() {
        crate::mem::unmap(region, ATTACH_REGION);
        diag!(
            "ocerz: vm: cannot attach host thread {}: no memory for its guest cpu\n",
            Hx(tid)
        );
        return core::ptr::null_mut();
    }
    // SAFETY: the new record, owned by this thread until its key's destructor frees it.
    unsafe {
        (*at).region = region;
        let cpu = &raw mut (*at).cpu;
        (*cpu).vm = vm;
        crate::cpu::cpu_reset(cpu);
        let c = &mut *cpu;
        c.cpu_number = attach_cpu_number();
        c.cur_sys_class = -1;
        let block = region + ATTACH_BLOCK;
        let gs = block + ATTACH_GS;
        ocerz_st(gs, 8, block);
        ocerz_st(gs - 8, 8, tid);
        c.gs_base = gs;
        c.gpr[RSP as usize] = block & !0xf;
        c.host_pthread = libc::pthread_self() as *mut c_void;
        c.host_tsd = host_tsd_self();
        c.host_kport = libc::pthread_mach_thread_np(libc::pthread_self());
        c.bridge_depth = crate::bridge::bridge_depth_ptr();
        c.jit_lock_depth = crate::jit::jit_lock_depth_ptr();
        c.host_tid = tid;
        if libc::pthread_setspecific(G_ATTACH_KEY.load(Relaxed) as libc::pthread_key_t, at.cast()) != 0 {
            crate::mem::unmap(region, ATTACH_REGION);
            libc::free(at.cast());
            diag!(
                "ocerz: vm: cannot attach host thread {}: its guest personality could not be recorded for teardown\n",
                Hx(tid)
            );
            return core::ptr::null_mut();
        }
        // A thread that runs guest code is cancelled only inside a bridged call that waits (the sysbridge
        // module's cancellation points), never inside ocerz, where it could hold a lock.
        pthread_setcancelstate(0 /* PTHREAD_CANCEL_DISABLE */, core::ptr::null_mut());
        crate::jit::jit_thread_appears(vm);
        crate::jit::jit_hwtso_thread(vm);
        cpu_register(cpu);
        {
            let _g = locked(&G_CPUS_LOCK);
            let n = G_ATTACH_STACKS_N.load(Relaxed) as usize;
            if n < ATTACH_MAX as usize {
                (*G_ATTACH_STACKS.get())[n] = GAttachStacksT {
                    thread: libc::pthread_self(),
                    region,
                };
                G_ATTACH_STACKS_N.store(n as i32 + 1, Relaxed);
            }
        }
        G_ATTACHED.set(at);
        G_CUR_CPU.set(cpu);
        cpu
    }
}

/// C `static uint64_t g_main_stack_lo` (src/vm.c:4587).
static G_MAIN_STACK_LO: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_main_stack_hi` (src/vm.c:4587).
static G_MAIN_STACK_HI: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_vm_set_main_stack` (src/vm.c:4589).
pub fn vm_set_main_stack(lo: u64, hi: u64) {
    G_MAIN_STACK_LO.store(lo, Relaxed);
    G_MAIN_STACK_HI.store(hi, Relaxed);
}

/// Port of C `ocerz_vm_guest_stack` (src/vm.c:4595): the guest stack of a host thread running guest code.
///
/// # Safety
///
/// `vm` null or valid.
pub unsafe fn vm_guest_stack(vm: *mut Vm, host_pthread: *mut c_void) -> Option<(u64, u64)> {
    let thread = host_pthread as libc::pthread_t;
    let _g = locked(&G_CPUS_LOCK);
    // SAFETY: under G_CPUS_LOCK; pthread_equal(3); the VM per the contract.
    unsafe {
        let stacks = &*G_ATTACH_STACKS.get();
        for s in &stacks[..G_ATTACH_STACKS_N.load(Relaxed) as usize] {
            if libc::pthread_equal(s.thread, thread) != 0 {
                return Some((s.region, s.region + ATTACH_BLOCK));
            }
        }
        let (cpus, threads) = (&*G_CPUS.get(), &*G_CPU_THREADS.get());
        let main_hi_set = G_MAIN_STACK_HI.load(Relaxed);
        for i in 0..G_CPUS_N.load(Relaxed) as usize {
            let main_hi = if main_hi_set != 0 {
                main_hi_set
            } else if !vm.is_null() {
                (*vm).stack_hi
            } else {
                0
            };
            if !cpus[i].is_null() && main_hi != 0 && libc::pthread_equal(threads[i], thread) != 0 {
                let lo = if main_hi_set != 0 {
                    G_MAIN_STACK_LO.load(Relaxed)
                } else {
                    (*vm).stack_lo
                };
                return Some((lo, main_hi));
            }
        }
    }
    None
}

/// Port of C `ocerz_thread_detach` (src/vm.c:4619): a host thread gives its guest personality up.
pub fn thread_detach() {
    let at = attach_record();
    if at.is_null() {
        return;
    }
    let cur = G_CUR_CPU.get();
    // SAFETY: the thread's own record.
    if !cur.is_null() && cur != unsafe { &raw mut (*at).cpu } {
        let mut tid = 0u64;
        // SAFETY: the calling thread's id.
        unsafe { libc::pthread_threadid_np(0, &raw mut tid) };
        diag!(
            "ocerz: vm: ocerz_thread_detach was called on host thread {} while guest code is running on it; its guest \
             personality, cpu#{}, stays attached\n",
            Hx(tid),
            // SAFETY: as above.
            unsafe { (*at).cpu.cpu_number }
        );
        return;
    }
    // SAFETY: the key and record of this thread.
    unsafe {
        libc::pthread_setspecific(G_ATTACH_KEY.load(Relaxed) as libc::pthread_key_t, core::ptr::null());
        attach_release(at);
    }
}

/// Port of C `ocerz_kick_handler` (src/vm.c:4637): SIGEMT, sent to wake a thread from a wait.
extern "C" fn kick_handler(_sig: i32, _si: *mut libc::siginfo_t, uc: *mut c_void) {
    // SAFETY: the engine hook is set once before threads run.
    if let Some(f) = unsafe { ENGINE_ASYNC.read() }
        && !uc.is_null()
    {
        // SAFETY: the kernel's context.
        unsafe { f(uc) };
    }
}

/// Port of C `ocerz_install_kick_handler` (src/vm.c:4643).
fn install_kick_handler() {
    // SAFETY: installing a handler of this module.
    unsafe {
        let mut sa: libc::sigaction = core::mem::zeroed();
        sa.sa_sigaction = kick_handler as *const () as usize;
        sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
        libc::sigemptyset(&raw mut sa.sa_mask);
        libc::sigaction(libc::SIGEMT, &raw const sa, core::ptr::null_mut());
    }
}

/// Port of C `ocerz_unstick_thread` (src/vm.c:4653): wakes guest threads that wait too long with a signal pending,
/// reports long waits, and dumps the block traces OCERZ_BTRACE asked for.
#[allow(clippy::too_many_lines)]
extern "C" fn unstick_thread(_arg: *mut c_void) -> *mut c_void {
    let lg = getenv(c"OCERZ_UNSTICKLOG").is_some();
    let kick_all = getenv(c"OCERZ_UNSTICK_ALL").is_some();
    let b = getenv(c"OCERZ_MACDRVDUMP");
    let mut wauto = i32::from(getenv(c"OCERZ_WATCH").is_some_and(|w| w.to_bytes() == b"auto") && b.is_some());
    let wbase = b.map_or(0, strtoull0);
    let mut warned = vec![0u64; MAX_CPUS as usize];
    let bt_quiet = vec![0u32; MAX_CPUS as usize];
    let mut bt_latched = false;
    loop {
        let ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 250 * 1000 * 1000,
        };
        // SAFETY: nanosleep(2).
        unsafe { libc::nanosleep(&raw const ts, core::ptr::null_mut()) };
        if wauto == 1 {
            let slot = wbase + 0x560f0;
            if readable(slot) != 0 {
                let ctrl = ld(slot, 8);
                if ctrl != 0 && readable(ctrl + 0x10) != 0 {
                    let src = ld(ctrl + 0x10, 8);
                    if src != 0 && readable(src + 0x30) != 0 {
                        WATCH_ADDR.store(src + 0x10, Relaxed);
                        WATCH_LEN.store(0x20, Relaxed);
                        diag!("ocerz: WATCH-AUTO[{}] resolved {}\n", getpid(), Hx(src + 0x10));
                        wauto = 2;
                    }
                }
            }
        }
        let now = uptime_ns();
        let _g = locked(&G_CPUS_LOCK);
        // SAFETY: under G_CPUS_LOCK the registered cpus stay alive.
        let (cpus, threads) = unsafe { (&*G_CPUS.get(), &*G_CPU_THREADS.get()) };
        let n = G_CPUS_N.load(Relaxed) as usize;
        for i in 0..n {
            // SAFETY: as above; the fields are plain words other threads update.
            let c = unsafe { &mut *cpus[i] };
            let t0 = c.block_since_ns;
            let sigonly = c.block_sigonly;
            let signalled = c.sig_pending & !c.sig_mask != 0 && now.wrapping_sub(t0) > 50 * 1000 * 1000;
            let due = signalled
                || (sigonly == 0 && now.wrapping_sub(t0) > 800 * 1000 * 1000 && (kick_all || c.block_nokick == 0));
            if t0 != 0 && due {
                c.block_since_ns = now;
                if lg {
                    diag!(
                        "ocerz: UNSTICK[{}] kicking cpu#{} (blocked {}ms) what={} rip={}\n",
                        getpid(),
                        c.cpu_number as u32,
                        (now - t0) / 1_000_000,
                        c.block_what,
                        Hx(c.rip)
                    );
                }
                // SAFETY: a registered thread.
                unsafe { libc::pthread_kill(threads[i], libc::SIGEMT) };
            }
            let bs = c.block_started_ns;
            if bs != 0 && now > bs && now - bs > 5_000_000_000 && warned[i] != bs {
                warned[i] = bs;
                let mut s = format!(
                    "ocerz: BLOCKED[{}] cpu#{} trap={} for {}s rip={} a0={} a1={} a2={}",
                    getpid(),
                    c.cpu_number as u32,
                    c.block_what,
                    (now - bs) / 1_000_000_000,
                    Hx(c.rip),
                    Hx(c.gpr[RDI as usize]),
                    Hx(c.gpr[RSI as usize]),
                    Hx(c.gpr[RDX as usize])
                );
                if getenv(c"OCERZ_BLOCKBT").is_some() {
                    let (sp, mut fp) = (c.gpr[RSP as usize], c.gpr[5]);
                    if sp != 0 && sp & 7 == 0 && readable(sp) != 0 {
                        s.push_str(&format!(" bt={}", Hx(ld(sp, 8))));
                    }
                    for _ in 0..8 {
                        if !(fp != 0 && fp & 7 == 0 && readable(fp) != 0 && readable(fp + 8) != 0) {
                            break;
                        }
                        s.push_str(&format!(",{}", Hx(ld(fp + 8, 8))));
                        fp = ld(fp, 8);
                    }
                }
                diag!("{}\n", s);
            }
        }
        // SAFETY: as above.
        if !bt_latched && n > 0 && !unsafe { (*cpus[0]).btrace }.is_null() && G_BTRACE_REQ.load(Acquire) != 0 {
            bt_latched = true;
            for &cp in &cpus[..n] {
                // SAFETY: as above.
                unsafe { crate::util::atomic_u32(&raw mut (*cp).btrace_mask) }.store(0, Release);
            }
            let depth = getenv(c"OCERZ_BTRACE_DEPTH").map_or(400, |e| strtoul0(e) as u32);
            for (i, &cp) in cpus[..n].iter().enumerate() {
                // SAFETY: as above.
                let c = unsafe { &*cp };
                if c.btrace.is_null() {
                    continue;
                }
                let (bn, m) = (c.btrace_n, (1u32 << 16) - 1);
                let mut s = format!(
                    "ocerz: BTRACE[{}] cpu#{} tid={} quiet={} n={}\n",
                    getpid(),
                    c.cpu_number as u32,
                    Hx(ld_or0(c.gs_base + 0x18)),
                    bt_quiet[i],
                    bn
                );
                for k in 1..=depth.min(bn) {
                    // SAFETY: the ring holds 1 << 16 entries.
                    s.push_str(&format!(
                        "  {} {}\n",
                        k,
                        // SAFETY: the ring has `m` + 1 entries.
                        Hx(unsafe { *c.btrace.add((bn.wrapping_sub(k) & m) as usize) })
                    ));
                }
                diag!("{}", s);
            }
        }
    }
}

/// Port of C `ocerz_unstick_start` (src/vm.c:4759).
pub fn unstick_start() {
    if getenv(c"OCERZ_NO_UNSTICK").is_some() {
        return;
    }
    if G_UNSTICK_STARTED.compare_exchange(0, 1, AcqRel, Acquire).is_err() {
        return;
    }
    // SAFETY: the thread runs for the process.
    if !unsafe { spawn_detached(unstick_thread, core::ptr::null_mut()) } {
        G_UNSTICK_STARTED.store(0, Release);
    }
}

/// Port of C `ocerz_vm_request_exit` (src/vm.c:4782): exit stops every other guest thread: their loops leave at
/// the stop sites the JIT rewrites, and the signal below interrupts their waits.  A process whose only guest
/// thread is the one exiting has nobody to stop, and rewriting every stop site and invalidating the whole arena
/// cost a warm tclsh start 3 ms of its 87, so then only the flag is set.
///
/// # Safety
///
/// `vm` must be valid.
pub unsafe fn vm_request_exit(vm: *mut Vm, code: i32) {
    // SAFETY: per the contract; `exited` is read by other threads atomically.
    unsafe {
        (*vm).exit_code = code;
        atomic_i32(&raw mut (*vm).exited).store(1, SeqCst);
        let self_ = libc::pthread_self();
        static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let all = *ALL.get_or_init(|| getenv(c"OCERZ_EXIT_STOP_ALL").is_some());
        let others = {
            let _g = locked(&G_CPUS_LOCK);
            let threads = &*G_CPU_THREADS.get();
            threads[..G_CPUS_N.load(Relaxed) as usize]
                .iter()
                .filter(|&&t| libc::pthread_equal(t, self_) == 0)
                .count()
        };
        crate::jit::jit_request_stop_ex(vm, i32::from(others != 0 || all));
        let _g = locked(&G_CPUS_LOCK);
        let (cpus, threads) = (&*G_CPUS.get(), &*G_CPU_THREADS.get());
        let n = G_CPUS_N.load(Relaxed) as usize;
        for &c in &cpus[..n] {
            atomic_i32(&raw mut (*c).interrupt).store(1, SeqCst);
        }
        for &t in &threads[..n] {
            if libc::pthread_equal(t, self_) == 0 {
                libc::pthread_kill(t, libc::SIGEMT);
            }
        }
    }
}

/// Port of C `vm_fatal_where` (src/vm.c:4807): the guest frames of a fatal stop, by image.
fn vm_fatal_where(cpu: &Cpu) {
    let mut at = vec![cpu.rip];
    let mut fp = cpu.gpr[RBP as usize];
    while at.len() < 13 && fp >= 0x3_0000_0000 {
        at.push(ld(fp + 8, 8));
        let nf = ld(fp, 8);
        if nf <= fp {
            break;
        }
        fp = nf;
    }
    let mut s = String::from("ocerz: where:");
    for &a in &at {
        let mut base = 0u64;
        // SAFETY: a lookup in the guest's image list; the name is NUL-terminated.
        let name = unsafe { crate::dyld::dyld_name_for_addr(a, &raw mut base) };
        if name.is_null() {
            s.push_str(" ?");
        } else {
            // SAFETY: as above.
            let n = unsafe { cbytes(name, b"") };
            s.push_str(&format!(" {}+{}", String::from_utf8_lossy(base_name(n)), Hx(a - base)));
        }
    }
    diag!("{}\n", s);
}

/// C `int (*)(OcerzVM *, OcerzCPU *) ocerz_engine_run` (a replaceable hook, set once at startup).
pub static ENGINE_RUN: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32>> =
    crate::util::RacyCell::new(None);

/// Port of C `ocerz_vm_run_cpu` (src/vm.c:4836): runs a guest thread's cpu until the thread or the process ends.
///
/// # Safety
///
/// `vm` and `cpu` valid for the thread's life.
pub unsafe fn vm_run_cpu(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        crate::jit::jit_hwtso_thread(vm); // before any guest code, interpreted too (the cpu module)
        let counted = cpu != &raw mut (*vm).cpu && crate::jit::jit_sr_thread_start() != 0; // main runs from jit_create
        let rc = vm_run_cpu_inner(vm, cpu);
        if counted {
            crate::jit::jit_sr_thread_end();
        }
        rc
    }
}

/// Port of C `ocerz_test_async_stop` (src/vm.c:5000): OCERZ_TEST_ASYNC_STOP_ICOUNT's thread, which ends the
/// process from outside once the guest has run that many instructions.
extern "C" fn test_async_stop(p: *mut c_void) -> *mut c_void {
    let vm = p.cast::<Vm>();
    let thresh = env_u64(c"OCERZ_TEST_ASYNC_STOP_ICOUNT").unwrap_or(500_000);
    // SAFETY: the process VM; its counters are read as C read them.
    unsafe {
        while atomic_i32(&raw mut (*vm).exited).load(Relaxed) == 0
            && atomic_u64(&raw mut (*vm).insn_count).load(Relaxed) < thresh
        {
            libc::sched_yield();
        }
        vm_request_exit(vm, 0);
    }
    core::ptr::null_mut()
}

/// Port of C `ocerz_test_async_stop_ms` (src/vm.c:5012): OCERZ_TEST_ASYNC_STOP_MS's thread.
extern "C" fn test_async_stop_ms(p: *mut c_void) -> *mut c_void {
    let vm = p.cast::<Vm>();
    // SAFETY: strtol(3) of a NUL-terminated string.
    let ms = getenv(c"OCERZ_TEST_ASYNC_STOP_MS")
        .map_or(200, |m| unsafe { libc::strtol(m.as_ptr(), core::ptr::null_mut(), 0) }
            as i64)
        .max(0);
    std::thread::sleep(std::time::Duration::from_millis(ms as u64));
    // SAFETY: the process VM.
    unsafe { vm_request_exit(vm, 0) };
    core::ptr::null_mut()
}

/// Port of C `ocerz_vm_run` (src/vm.c:5029): runs the guest's main thread; its exit code.
///
/// # Safety
///
/// `vm` must live for the process.
pub unsafe fn vm_run(vm: *mut Vm) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        vm_install_handlers(vm);
        if getenv(c"OCERZ_TEST_ASYNC_STOP_ICOUNT").is_some() {
            spawn_detached(test_async_stop, vm.cast());
        } else if getenv(c"OCERZ_TEST_ASYNC_STOP_MS").is_some() {
            spawn_detached(test_async_stop_ms, vm.cast());
        }
        let rc = vm_run_cpu(vm, &raw mut (*vm).cpu);
        ocerz_log!(
            "guest exited with code {} after {} instructions\n",
            (*vm).exit_code,
            (*vm).insn_count
        );
        if !(*vm).jit.is_null() {
            ocerz_log!("jit translated {} blocks\n", crate::jit::jit_blocks((*vm).jit));
        }
        rc
    }
}

/// `clock_gettime_nsec_np(CLOCK_UPTIME_RAW)`.
fn uptime_ns() -> u64 {
    crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW)
}

fn getpid() -> i32 {
    // SAFETY: getpid(2).
    unsafe { libc::getpid() }
}

/// C `strtoul(s, NULL, 0)`.
fn strtoul0(s: &core::ffi::CStr) -> u64 {
    // SAFETY: a NUL-terminated string.
    unsafe { libc::strtoull(s.as_ptr(), core::ptr::null_mut(), 0) }
}

/// The user and system time a thread has used, in microseconds, and whether it is running; `None` when the
/// kernel does not answer.
fn thread_cpu_us(port: u32) -> Option<(u64, bool)> {
    // SAFETY: the C structure is plain data, for which all zero bytes are a value.
    let mut bi: libc::thread_basic_info = unsafe { core::mem::zeroed() };
    let mut bc = libc::THREAD_BASIC_INFO_COUNT;
    // SAFETY: thread_info(THREAD_BASIC_INFO) into a correctly sized record.
    let kr = unsafe { libc::thread_info(port, libc::THREAD_BASIC_INFO as u32, (&raw mut bi).cast(), &raw mut bc) };
    if kr != libc::KERN_SUCCESS {
        return None;
    }
    let us = (bi.user_time.seconds as u64 + bi.system_time.seconds as u64) * 1_000_000
        + (bi.user_time.microseconds as u64 + bi.system_time.microseconds as u64);
    Some((us, bi.run_state == libc::TH_STATE_RUNNING))
}

/// The pc of a thread as the kernel reports it, or `None`.
fn thread_pc(port: u32) -> Option<u64> {
    let mut st = mach2::structs::arm_thread_state64_t::new();
    let mut sc = mach2::structs::arm_thread_state64_t::count();
    // SAFETY: thread_get_state(ARM_THREAD_STATE64) into a correctly sized record.
    let kr = unsafe {
        mach2::thread_act::thread_get_state(
            port,
            mach2::thread_status::ARM_THREAD_STATE64,
            (&raw mut st).cast(),
            &raw mut sc,
        )
    };
    (kr == libc::KERN_SUCCESS).then_some(st.__pc)
}

/// The name of a guest image without its directory, as the profile prints it.
fn leaf_name(img: *const c_char) -> Option<String> {
    if img.is_null() {
        return None;
    }
    // SAFETY: image names are NUL-terminated strings that live as long as the image.
    let b = unsafe { core::ffi::CStr::from_ptr(img) }.to_bytes();
    Some(String::from_utf8_lossy(b.iter().rposition(|&c| c == b'/').map_or(b, |i| &b[i + 1..])).into_owned())
}

fn op_name_str(op: u32) -> String {
    // SAFETY: op_name returns a static NUL-terminated name.
    unsafe { core::ffi::CStr::from_ptr(crate::decode::op_name(op)) }
        .to_string_lossy()
        .into_owned()
}

/// Starts a detached host thread running `f(arg)`; false when the thread could not be made.
///
/// # Safety
///
/// `f` must be sound to run with `arg` on a new thread.
pub(crate) unsafe fn spawn_detached(f: extern "C" fn(*mut c_void) -> *mut c_void, arg: *mut c_void) -> bool {
    let mut t: libc::pthread_t = 0;
    // SAFETY: per the contract.
    unsafe {
        if libc::pthread_create(&raw mut t, core::ptr::null(), f, arg) != 0 {
            return false;
        }
        libc::pthread_detach(t);
    }
    true
}

/// Every cpu of `vm`: the VM's own, the calling thread's, and the registered ones, with G_CPUS_LOCK held while
/// `f` runs on the registered ones.
///
/// # Safety
///
/// `vm` must be valid.
unsafe fn for_each_vm_cpu(vm: *mut Vm, mut f: impl FnMut(*mut Cpu)) {
    // SAFETY: per the contract; the registry is walked under its lock.
    unsafe {
        f(&raw mut (*vm).cpu);
        let cur = G_CUR_CPU.get();
        if !cur.is_null() && (*cur).vm == vm {
            f(cur);
        }
        let _g = locked(&G_CPUS_LOCK);
        let cpus = &*G_CPUS.get();
        for &c in &cpus[..G_CPUS_N.load(Relaxed) as usize] {
            if !c.is_null() && (*c).vm == vm {
                f(c);
            }
        }
    }
}

unsafe extern "C" {
    fn __sigreturn(uctx: *mut c_void, infostyle: i32, token: usize) -> i32;
}

/// Entry `i & 31` of the calling thread's rip history.
fn riphist_at(i: u32) -> u64 {
    G_RIPHIST.with(|h| h[(i & 31) as usize].load(Relaxed))
}

/// Records a rip in the calling thread's history (C `g_riphist[g_riphist_n++ & 31] = rip`).
pub(crate) fn riphist_push(rip: u64) {
    let n = G_RIPHIST_N.get();
    G_RIPHIST.with(|h| h[(n & 31) as usize].store(rip, Relaxed));
    G_RIPHIST_N.set(n.wrapping_add(1));
}

/// The calling thread's cpu, when it has one.
fn cur_cpu<'a>() -> Option<&'a Cpu> {
    let c = G_CUR_CPU.get();
    // SAFETY: a thread's current cpu stays valid while it runs guest code.
    (!c.is_null()).then(|| unsafe { &*c })
}

/// A line built without allocating, for signal handlers (C's `char b[N]; p = str_into(p, ..)`).
struct SigBuf<const N: usize> {
    b: [u8; N],
    n: usize,
}

impl<const N: usize> SigBuf<N> {
    const fn new() -> Self {
        Self { b: [0; N], n: 0 }
    }

    fn s(&mut self, s: &[u8]) -> &mut Self {
        self.n = str_into(&mut self.b, self.n, s);
        self
    }

    fn x(&mut self, v: u64) -> &mut Self {
        self.n = hex_into(&mut self.b, self.n, v);
        self
    }

    fn write2(&self) {
        // SAFETY: write(2) of the buffer's filled part.
        unsafe { libc::write(2, self.b.as_ptr().cast(), self.n) };
    }
}

/// `ld(a, 8)` when `a` is readable, else 0.
fn ld_or0(a: u64) -> u64 {
    if addr_readable(a) != 0 { ld(a, 8) } else { 0 }
}

/// Port of the Mach part of C `ripdump_handler` (src/vm.c:1960): every port set and its members' queue lengths,
/// and every pipe with bytes waiting.
fn ripdump_ports_and_pipes() {
    use crate::machx::{
        MACH_PORT_RECEIVE_STATUS_COUNT, MACH_PORT_TYPE_PORT_SET, MachPortStatus, mach_port_get_set_status,
        mach_port_names,
    };
    // SAFETY: Mach queries of this task; the arrays they return are freed with mach_vm_deallocate.
    unsafe {
        let task = mach2::traps::mach_task_self();
        let mut names: *mut u32 = core::ptr::null_mut();
        let mut types: *mut u32 = core::ptr::null_mut();
        let (mut nn, mut nt) = (0u32, 0u32);
        if mach_port_names(task, &raw mut names, &raw mut nn, &raw mut types, &raw mut nt) == libc::KERN_SUCCESS {
            for i in 0..nn as usize {
                if *types.add(i) & MACH_PORT_TYPE_PORT_SET == 0 {
                    continue;
                }
                let name = *names.add(i);
                let mut rb = SigBuf::<512>::new();
                rb.s(b"ocerz: PORTSET ").x(u64::from(name)).s(b" ->");
                let mut mem: *mut u32 = core::ptr::null_mut();
                let mut nm = 0u32;
                if mach_port_get_set_status(task, name, &raw mut mem, &raw mut nm) == libc::KERN_SUCCESS {
                    for j in 0..nm.min(32) as usize {
                        let m = *mem.add(j);
                        rb.s(b" ").x(u64::from(m));
                        let mut pst = MachPortStatus::default();
                        let mut pn = MACH_PORT_RECEIVE_STATUS_COUNT;
                        if mach2::mach_port::mach_port_get_attributes(
                            task,
                            m,
                            mach2::port::MACH_PORT_RECEIVE_STATUS,
                            (&raw mut pst).cast(),
                            &raw mut pn,
                        ) == libc::KERN_SUCCESS
                            && pst.mps_msgcount != 0
                        {
                            rb.s(b":n=").x(u64::from(pst.mps_msgcount));
                        }
                    }
                    if !mem.is_null() {
                        mach2::vm::mach_vm_deallocate(task, mem as u64, u64::from(nm) * 4);
                    }
                }
                rb.s(b"\n").write2();
            }
            mach2::vm::mach_vm_deallocate(task, names as u64, u64::from(nn) * 4);
            mach2::vm::mach_vm_deallocate(task, types as u64, u64::from(nt) * 4);
        }
        for fd in 0..96 {
            let mut st: libc::stat = core::mem::zeroed();
            let mut nread: i32 = 0;
            if libc::fstat(fd, &raw mut st) != 0 || st.st_mode & libc::S_IFMT != libc::S_IFIFO {
                continue;
            }
            if libc::ioctl(fd, libc::FIONREAD, &raw mut nread) != 0 || nread == 0 {
                continue;
            }
            SigBuf::<96>::new()
                .s(b"ocerz: PIPE fd=")
                .x(fd as u64)
                .s(b" nread=")
                .x(nread as u64)
                .s(b"\n")
                .write2();
        }
    }
}

/// OCERZ_MACDRVDUMP's base, read once.
fn macdrv_base() -> u64 {
    static BASE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *BASE.get_or_init(|| getenv(c"OCERZ_MACDRVDUMP").map_or(0, strtoull0))
}

/// `strtoull(s, NULL, 0)`.
fn strtoull0(s: &core::ffi::CStr) -> u64 {
    // SAFETY: strtoull(3) of a NUL-terminated string.
    unsafe { libc::strtoull(s.as_ptr(), core::ptr::null_mut(), 0) }
}

/// Port of the OCERZ_MACDRVDUMP part of C `ripdump_handler` (src/vm.c:2065): Wine's winemac.drv event queue, by
/// the offsets of one build of it.
fn ripdump_macdrv(mbase: u64) {
    let mut mb = SigBuf::<512>::new();
    mb.s(b"ocerz: MACDRV token=").x(ld_or0(mbase + 0x560f8)).s(b" ctrl=");
    let slot = mbase + 0x560f0;
    let ctrl = ld_or0(slot);
    mb.x(ctrl);
    if ctrl != 0 && addr_readable(ctrl) != 0 && addr_readable(ctrl + 0x1f) != 0 {
        let src = ld(ctrl + 8, 8);
        let arr = ld(ctrl + 0x10, 8);
        let mnq = ld(ctrl + 0x18, 8);
        mb.s(b" src=").x(src).s(b" arr=").x(arr).s(b" q=").x(mnq);
        if src != 0 && addr_readable(src) != 0 && addr_readable(src + 0x5f) != 0 {
            mb.s(b" src.info=")
                .x(ld(src + 8, 8))
                .s(b" src.sig58=")
                .x(ld(src + 0x58, 8));
        }
        if arr != 0 && addr_readable(arr) != 0 && addr_readable(arr + 0x2f) != 0 {
            mb.s(b" arrw:");
            for k in 0..6 {
                mb.s(b" ").x(ld(arr + 8 * k, 8));
            }
            let st = ld(arr + 0x10, 8);
            if st != 0 && addr_readable(st) != 0 && addr_readable(st + 0x2f) != 0 {
                mb.s(b" deque:");
                for k in 0..6 {
                    mb.s(b" ").x(ld(st + 8 * k, 8));
                }
                for k in 0..4 {
                    let obj = ld(st + 8 * k, 8);
                    if obj != 0 && addr_readable(obj) != 0 && addr_readable(obj + 0x17) != 0 {
                        mb.s(b" inv").x(k).s(b"=").x(ld(obj + 0x10, 8));
                    }
                }
                let w3 = ld(arr + 0x18, 8);
                let w4 = ld(arr + 0x20, 8);
                let cnt = w4 >> 32;
                let head = w3 & 0xffff_ffff;
                let cap = w3 >> 32;
                mb.s(b" COUNT=").x(cnt).s(b" head=").x(head).s(b" cap=").x(cap);
                if cap != 0 && addr_readable(st) != 0 {
                    mb.s(b" elems:");
                    for e in 0..cnt.min(6) {
                        let idx = (head + e) % cap;
                        let el = ld(st + 8 * idx, 8);
                        mb.s(b" ").x(el);
                        if el != 0 && addr_readable(el + 0x17) != 0 {
                            mb.s(b"/inv=").x(ld(el + 0x10, 8));
                        }
                    }
                }
            }
        }
    }
    mb.s(b"\n").write2();
    if getenv(c"OCERZ_UNFREEZE").is_some() && ctrl != 0 && addr_readable(ctrl + 8) != 0 {
        let fsrc = ld(ctrl + 8, 8);
        if fsrc != 0 && addr_readable(fsrc + 0x58) != 0 {
            ocerz_st(fsrc + 0x58, 8, 0x123_4567_89ab);
            SigBuf::<64>::new().s(b"ocerz: UNFREEZE signal word forced\n").write2();
        }
    }
    let (inv1, inv2) = (mbase + 0x11a50, mbase + 0x1e770);
    let ctrl_isa = {
        let c0 = ld_or0(slot);
        if c0 != 0 && addr_readable(c0) != 0 {
            ld(c0, 8)
        } else {
            0
        }
    };
    const RANGES: [(u64, u64); 2] = [(0x1_0000_0000, 0x1_4000_0000), (0x70_4000_0000, 0x70_7000_0000)];
    for (lo, hi) in RANGES {
        for page in (lo..hi).step_by(0x1000) {
            if addr_readable(page) == 0 {
                continue;
            }
            for off in (0..0x1000).step_by(16) {
                let a = page + off;
                let w = ld(a, 8);
                if ctrl_isa != 0 && w == ctrl_isa && off == 0 {
                    SigBuf::<80>::new().s(b"ocerz: CTRLOBJ ").x(a).s(b"\n").write2();
                }
                if w != inv1 && w != inv2 {
                    continue;
                }
                let blk = a - 0x10;
                let isa = ld(blk, 8);
                let fl = ld(blk + 8, 8);
                let mut hb = SigBuf::<300>::new();
                hb.s(b"ocerz: WRAPBLK ").x(blk);
                hb.s(if w == inv1 { b" kind=wrapper" } else { b" kind=thunk" });
                hb.s(b" isa=").x(isa).s(b" fl=").x(fl).s(b" caps:");
                for k in 0..5 {
                    hb.s(b" ").x(ld_or0(blk + 0x20 + 8 * k));
                }
                hb.s(b"\n").write2();
                if w == inv1 && fl as u32 == 0xc300_0002 {
                    for (lo2, hi2) in RANGES {
                        for p2 in (lo2..hi2).step_by(0x1000) {
                            if addr_readable(p2) == 0 {
                                continue;
                            }
                            for o2 in (0..0x1000).step_by(8) {
                                if ld(p2 + o2, 8) != blk {
                                    continue;
                                }
                                SigBuf::<100>::new()
                                    .s(b"ocerz: WRAPREF holder=")
                                    .x(p2 + o2)
                                    .s(b"\n")
                                    .write2();
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Port of C `diag_stream` (src/vm.c:2329): the descriptor fatal reports go to.
fn diag_fd() -> i32 {
    let fd = G_DIAG_FD.load(Relaxed);
    if fd >= 0 { fd } else { 2 }
}

/// Writes a fatal report line to `diag_fd`.
fn diag_out(s: &str) {
    // SAFETY: write(2) of a live buffer.
    unsafe { libc::write(diag_fd(), s.as_ptr().cast(), s.len()) };
}

/// The file name part of a path.
fn base_name(p: &[u8]) -> &[u8] {
    p.rsplit(|&b| b == b'/').next().unwrap_or(p)
}

/// A C string as bytes, or `or` when null.
///
/// # Safety
///
/// `p` must be null or NUL-terminated.
unsafe fn cbytes(p: *const c_char, or: &[u8]) -> &[u8] {
    // SAFETY: per the contract.
    if p.is_null() {
        or
    } else {
        // SAFETY: a NUL-terminated string, not null.
        unsafe { core::ffi::CStr::from_ptr(p) }.to_bytes()
    }
}

thread_local! {
    /// C `static __thread volatile int depth` of `crash_handler`.
    static CRASH_DEPTH: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
    /// C `static __thread uint64_t last_alias_page` of `crash_handler`.
    static LAST_ALIAS_PAGE: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
    /// C `static __thread uint64_t retry_addr` of `crash_handler`.
    static RETRY_ADDR: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
    /// C `static __thread int retry_n` of `crash_handler`.
    static RETRY_N: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// The register state of a signal context.
///
/// # Safety
///
/// `ctx` must be the context the kernel passed to a handler still running.
unsafe fn mctx<'a>(ctx: *mut c_void) -> &'a mut libc::__darwin_mcontext64 {
    // SAFETY: per the contract.
    unsafe { &mut *(*ctx.cast::<libc::ucontext_t>()).uc_mcontext }
}

/// Port of C `siglongjmp(*g_sig_recover, 1)` from `crash_handler`: the handler's return resumes at the run loop's
/// recovery point, which sigreturn leaves with the mask and signal stack of before the fault.
///
/// # Safety
///
/// `ctx` as for `mctx`; the thread's recovery point must be set.
unsafe fn crash_resume(ctx: *mut c_void) {
    CRASH_DEPTH.set(0);
    // SAFETY: per the contract.
    unsafe { crate::recover::resume_context(ctx.cast(), &*G_SIG_RECOVER.get(), 1) };
}

/// The guest state of the faulting thread rebuilt from translated code at `hpc`.
///
/// # Safety
///
/// `fvm` and `cpu` valid, `hpc` inside the VM's arena, `x` 29 registers and `v` 32 vector registers.
unsafe fn jit_recover_state(fvm: *mut Vm, hpc: *const c_void, x: *const u64, v: *const u128, cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        crate::jit::jit_fault_recover_regs(fvm, hpc, x, cpu);
        crate::jit::jit_fault_recover_xmm(fvm, hpc, v.cast(), cpu);
        crate::jit::jit_fault_recover_flags(fvm, hpc, cpu);
    }
}

/// A guest fault was fixed and the faulting instruction should run once in the interpreter: records it and
/// resumes at the recovery point.
///
/// # Safety
///
/// As `crash_resume`; `c` is the thread's cpu.
unsafe fn crash_retry_interp(ctx: *mut c_void, c: *mut Cpu, rip: u64, note: i32) {
    // SAFETY: per the contract.
    unsafe {
        (*c).rip = rip;
        (*c).sig_repeat = 0;
        (*c).interp_once = 1;
        recov_note(note, rip);
        crash_resume(ctx);
    }
}

/// The body of `crash_handler`.
///
/// # Safety
///
/// Called only from `crash_handler`.
#[allow(clippy::too_many_lines)]
unsafe fn crash_handler_inner(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    // SAFETY: the handler's arguments are valid for its duration.
    unsafe {
        if let Some(f) = ENGINE_FAULT.read()
            && f(sig, si, ctx) != 0
        {
            return;
        }
        let si_addr = (*si).si_addr;
        let segv = sig == libc::SIGSEGV || sig == libc::SIGBUS;
        let mut align_fault = false;
        if segv {
            let lesr = if ctx.is_null() {
                0
            } else {
                u64::from(mctx(ctx).__es.__esr)
            };
            align_fault = sig == libc::SIGBUS && lesr & 0x3f == 0x21;
            if !align_fault && crate::cache::cache_lazy_fault(si_addr as usize) != 0 {
                return;
            }
        }
        let dr = crate::jit::JIT_DECODE_RECOVER.get();
        if !dr.is_null() {
            if crate::jit::JIT_WX_OPEN.get() != 0 {
                libc::pthread_jit_write_protect_np(0);
            }
            crate::recover::resume_context(ctx.cast(), &*dr, 1);
            return;
        }
        let internal = INTERNAL_THREAD.get();
        if !internal.is_null() && segv {
            // ocerz's own thread: no guest to hand it to, and ended quietly it would keep the JIT lock it may
            // hold, and every guest thread would wait for it forever.
            let mut b = SigBuf::<320>::new();
            b.s(b"ocerz: internal error: fault on ocerz's ")
                .s(cbytes(internal, b""));
            b.s(b" thread at host pc ")
                .x(if ctx.is_null() { 0 } else { mctx(ctx).__ss.__pc });
            b.s(b" addr ").x(si_addr as u64).s(b"\n").write2();
            libc::signal(sig, libc::SIG_DFL); // the instruction faults again, and the process ends with the system's report
            return;
        }
        let native = crate::globals::MODE.load(Relaxed) as u32 == crate::mode::MODE_NATIVE;
        if segv && !ctx.is_null() && native {
            let m = mctx(ctx);
            let spc = m.__ss.__pc;
            if si_addr as u64 == spc && crate::objcclass::objcbridge_swift_destroy_fault(spc, m.__ss.__x[20]) != 0 {
                m.__ss.__x[0] = m.__ss.__x[20];
                m.__ss.__x[1] = spc;
                m.__ss.__pc = crate::objcclass::objcbridge_swift_destroy as *const () as usize as u64;
                return;
            }
        }
        let gvm = G_VM.load(Relaxed);
        if segv && !align_fault && !gvm.is_null() && host_in_guest_space(si_addr) != 0 {
            let ga = h2g(si_addr);
            let page = ga & !0x3fff;
            if ga < crate::mem::LOW_LIMIT && page != LAST_ALIAS_PAGE.get() && readable(ga) == 0 {
                let mut hprot = 0;
                if crate::syscall::host_region_is_device(ga, &raw mut hprot) != 0 {
                    LAST_ALIAS_PAGE.set(page);
                    if crate::syscall::alias_raw_region(gvm, ga) == 0 && readable(ga) != 0 {
                        if G_SIGTRACE.load(Relaxed) != 0 {
                            SigBuf::<120>::new()
                                .s(b"ocerz: RAWALIAS-ON-FAULT gaddr=")
                                .x(ga)
                                .s(b"\n")
                                .write2();
                        }
                        return;
                    }
                }
            }
        }
        let cur = G_CUR_CPU.get();
        let have_recover = !G_SIG_RECOVER.get().is_null();
        let depth = CRASH_DEPTH.get();

        if segv && depth == 0 && !cur.is_null() && have_recover && !ctx.is_null() {
            let m = mctx(ctx);
            let hpc = m.__ss.__pc as *const u32;
            let fvm = (*cur).vm;
            if !fvm.is_null()
                && crate::jit::jit_pc_in_arena(fvm, hpc.cast()) != 0
                && *hpc & 0xffff_83e0 == 0xa9bf_03e0
                && (si_addr as u64).wrapping_sub(m.__ss.__sp - 16) < 32
            {
                CRASH_DEPTH.set(1);
                jit_recover_state(fvm, hpc.cast(), m.__ss.__x.as_ptr(), m.__ns.__v.as_ptr(), cur);
                crate::flags::ocerz_flags_materialize(cur);
                let mut jrip = 0;
                if crate::jit::jit_fault_rip(fvm, hpc.cast(), &raw mut jrip) != 0 {
                    if env_set!(c"OCERZ_RASLOG") {
                        diag!(
                            "ocerz: host RAS overflow[{}] at rip={} sp={}: CALL via interpreter\n",
                            getpid(),
                            Hx(jrip),
                            Hx(m.__ss.__sp)
                        );
                    }
                    crash_retry_interp(ctx, cur, jrip, 1);
                    return;
                }
                CRASH_DEPTH.set(0);
            }
        }

        if align_fault && CRASH_DEPTH.get() == 0 && !ctx.is_null() {
            let hpc = mctx(ctx).__ss.__pc as *const c_void;
            let pvm = if cur.is_null() { gvm } else { (*cur).vm };
            if !pvm.is_null() && crate::jit::jit_pc_in_arena(pvm, hpc) != 0 {
                let hp = crate::jit::jit_hotpatch_align(pvm, hpc);
                if hp != 0 {
                    if env_set!(c"OCERZ_ALFAULTLOG") {
                        diag!("ocerz: ALFAULT hotpatch={} hpc={:p} addr={:p}\n", hp, hpc, si_addr);
                    }
                    return;
                }
            }
        }
        if align_fault && CRASH_DEPTH.get() == 0 && !cur.is_null() && have_recover && !ctx.is_null() {
            let m = mctx(ctx);
            let hpc = m.__ss.__pc as *const c_void;
            let fvm = (*cur).vm;
            if !fvm.is_null() && crate::jit::jit_pc_in_arena(fvm, hpc) != 0 {
                CRASH_DEPTH.set(1);
                jit_recover_state(fvm, hpc, m.__ss.__x.as_ptr(), m.__ns.__v.as_ptr(), cur);
                crate::flags::ocerz_flags_materialize(cur);
                let mut jrip = 0;
                if crate::jit::jit_fault_rip(fvm, hpc, &raw mut jrip) != 0
                    && crate::jit::jit_note_align_fault(fvm, hpc, jrip) != 0
                {
                    if env_set!(c"OCERZ_ALFAULTLOG") {
                        diag!("ocerz: ALFAULT[{}] rip={} addr={:p}\n", getpid(), Hx(jrip), si_addr);
                    }
                    crash_retry_interp(ctx, cur, jrip, 2);
                    return;
                }
                CRASH_DEPTH.set(0);
            }
        }

        if segv && !align_fault && CRASH_DEPTH.get() == 0 && !cur.is_null() && have_recover && !ctx.is_null() {
            let m = mctx(ctx);
            let esr = u64::from(m.__es.__esr);
            let ec = ((esr >> 26) & 0x3f) as u32;
            let mut armed_hit = 0;
            let sa = si_addr as u64;
            if ec != 0x20 && ec != 0x21 && esr & (1 << 6) != 0 && {
                crate::cache::cache_write_fault(si_addr as usize) != 0
                    || (host_addr_is_guest_page(si_addr)
                        && {
                            armed_hit = crate::mem::ocerz_mem_exec_write_fault(h2g(si_addr));
                            armed_hit != 0
                        }
                        && (armed_hit != 2 || {
                            let n = if RETRY_ADDR.get() == sa {
                                RETRY_N.set(RETRY_N.get() + 1);
                                RETRY_N.get()
                            } else {
                                RETRY_N.set(1);
                                RETRY_ADDR.set(sa);
                                1
                            };
                            n <= 4
                        }))
            } {
                if armed_hit != 2 {
                    RETRY_N.set(0);
                }
                let fvm = (*cur).vm;
                let hpc = m.__ss.__pc as *const c_void;
                let page = h2g(si_addr) & !(crate::mem::HOST_PAGE_SIZE - 1);
                let mut jrip = 0;
                let in_jit = !fvm.is_null()
                    && crate::jit::jit_pc_in_arena(fvm, hpc) != 0
                    && crate::jit::jit_fault_rip(fvm, hpc, &raw mut jrip) != 0;
                if in_jit {
                    CRASH_DEPTH.set(1);
                    jit_recover_state(fvm, hpc, m.__ss.__x.as_ptr(), m.__ns.__v.as_ptr(), cur);
                    crate::flags::ocerz_flags_materialize(cur);
                }
                if armed_hit != 2 {
                    crate::jit::jit_invalidate_range(fvm, page, crate::mem::HOST_PAGE_SIZE);
                }
                if env_set!(c"OCERZ_CACHEPATCHLOG") {
                    diag!(
                        "ocerz: CACHEPATCH[{}] rip={} addr={:p} injit={}\n",
                        getpid(),
                        Hx(jrip),
                        si_addr,
                        i32::from(in_jit)
                    );
                }
                if in_jit {
                    (*cur).rip = jrip;
                    (*cur).sig_repeat = 0;
                    recov_note(7, jrip);
                    crash_resume(ctx);
                }
                return;
            }
        }

        if segv
            && !align_fault
            && CRASH_DEPTH.get() == 0
            && !ctx.is_null()
            && !(!cur.is_null() && have_recover)
            && !gvm.is_null()
            && host_addr_is_guest_page(si_addr)
        {
            let esr = u64::from(mctx(ctx).__es.__esr);
            let ec = ((esr >> 26) & 0x3f) as u32;
            if ec != 0x20 && ec != 0x21 && esr & (1 << 6) != 0 {
                let ga = h2g(si_addr);
                let h = crate::mem::ocerz_mem_exec_write_fault(ga);
                if h == 1 {
                    crate::jit::jit_invalidate_range(
                        gvm,
                        ga & !(crate::mem::HOST_PAGE_SIZE - 1),
                        crate::mem::HOST_PAGE_SIZE,
                    );
                }
                if h != 0 {
                    return;
                }
            }
        }

        if segv && !ctx.is_null() && !native {
            let m = mctx(ctx);
            let (lpc, llr) = (m.__ss.__pc, m.__ss.__lr);
            if crate::leaf::leaf_site(lpc, llr) != lpc {
                m.__ss.__x[9] = 1;
                m.__ss.__pc = llr & 0x0000_ffff_ffff_ffff;
                return;
            }
        }

        if segv {
            let bf = crate::bridge::bridge_in_flight();
            if !bf.is_null() {
                bridge_fault(sig, si_addr, ctx, &*bf, cur, native);
                return;
            }
        }

        if CRASH_DEPTH.get() == 0
            && !cur.is_null()
            && have_recover
            && host_in_guest_space(si_addr) != 0
            && guest_fault(sig, si_addr, ctx, cur, gvm)
        {
            return;
        }

        if !cur.is_null() && have_recover && CRASH_DEPTH.get() == 0 && host_in_guest_space(si_addr) == 0 {
            wild_fault(si_addr, ctx, cur);
            return;
        }

        if CRASH_DEPTH.get() > 0 && host_in_guest_space(si_addr) != 0 {
            let fg = h2g(si_addr);
            if committed(fg) == 0 && crate::mem::commit_fault_page(fg) != 0 {
                return;
            }
        }
        let d = CRASH_DEPTH.get();
        CRASH_DEPTH.set(d + 1);
        if d != 0 {
            let in_g = host_in_guest_space(si_addr) != 0;
            let mut b = SigBuf::<640>::new();
            b.s(b"ocerz: nested fault inside crash handler host_addr=")
                .x(si_addr as u64);
            if !ctx.is_null() {
                b.s(b" host_pc=").x(mctx(ctx).__ss.__pc);
            }
            b.s(b" gaddr=").x(if in_g { h2g(si_addr) } else { 0 });
            b.s(b" comm=")
                .x((if in_g { committed(h2g(si_addr)) } else { -2 }) as i64 as u64);
            b.s(b" prot=").x((if in_g {
                crate::mem::ocerz_addr_prot(h2g(si_addr))
            } else {
                -2
            }) as i64 as u64);
            b.s(b" slide=").x(G_IMAGE_SLIDE.load(Relaxed)).s(b"\n").write2();
            libc::_exit(139);
        }
        fatal_report(sig, si, ctx, cur, gvm);
        libc::_exit(139);
    }
}

/// The OCERZ_WINEFAULTLOG lines of a guest fault delivered on a Wine thread.
fn winefault_log(
    sig: i32,
    c: &Cpu,
    gs: u64,
    gaddr: u64,
    fault_rip: u64,
    fault_rsp: u64,
    fault_dreg: i32,
    fault_dumpval: u64,
) {
    let teb_committed = gs <= u64::MAX - 16 && readable(gs + 8) != 0 && readable(gs + 16) != 0;
    let stack_base = if teb_committed { ld(gs + 8, 8) } else { 0 };
    let stack_limit = if teb_committed { ld(gs + 16, 8) } else { 0 };
    let low_base = crate::mem::LOW_BASE.load(Relaxed);
    let mut w = SigBuf::<512>::new();
    w.s(b"ocerz: WINEFAULT[")
        .x(getpid() as u64)
        .s(b"] host_sig=")
        .x(sig as u64);
    w.s(b" addr=")
        .x(gaddr)
        .s(b" rip=")
        .x(fault_rip)
        .s(b" gs=")
        .x(gs)
        .s(b" rsp=")
        .x(fault_rsp);
    w.s(b" TEB+8.StackBase=")
        .x(stack_base)
        .s(b" TEB+16.StackLimit=")
        .x(stack_limit);
    w.s(b" teb_committed=")
        .x(u64::from(teb_committed))
        .s(b" low_base=")
        .x(low_base);
    // SAFETY: address arithmetic only.
    w.s(b" h2g(rsp)=")
        .x(unsafe { h2g(fault_rsp as *const c_void) })
        .s(b"\n")
        .write2();
    {
        let mut t = SigBuf::<1024>::new();
        t.s(b"ocerz: WINEFAULT-TSD cpu#")
            .x(c.cpu_number as u64)
            .s(b" host_tid=");
        let mut htid = 0u64;
        // SAFETY: the calling thread's id; reads through the kernel, which fail instead of faulting.
        unsafe {
            libc::pthread_threadid_np(0, &raw mut htid);
            t.x(htid);
            for k in 0..24u64 {
                let mut v = 0u64;
                let mut got = 0u64;
                if mach2::vm::mach_vm_read_overwrite(
                    mach2::traps::mach_task_self(),
                    crate::mem::ocerz_g2h(gs + 8 * k) as u64,
                    8,
                    (&raw mut v) as u64,
                    &raw mut got,
                ) != libc::KERN_SUCCESS
                {
                    break;
                }
                t.s(b" ").x(v);
            }
        }
        t.s(b"\n").write2();
    }
    if (0..16).contains(&fault_dreg) {
        let base = (fault_dumpval & !0xf) - 0x40;
        let mut q = SigBuf::<4096>::new();
        q.s(b"ocerz: FAULTDUMP reg=")
            .x(fault_dreg as u64)
            .s(b" val=")
            .x(fault_dumpval)
            .s(b"\n");
        for o in (0..0x140).step_by(0x10) {
            q.s(b"  ").x(base + o).s(b":");
            for k in [0, 8] {
                q.s(b" ");
                if readable(base + o + k) != 0 && readable(base + o + k + 7) != 0 {
                    q.x(ld(base + o + k, 8));
                } else {
                    q.s(b"????????");
                }
            }
            q.s(b"\n");
        }
        q.write2();
    }
    {
        let mut q = SigBuf::<2048>::new();
        q.s(b"ocerz: WINEFAULT-SCAN rsp=").x(fault_rsp).s(b":");
        let mut printed = 0;
        let mut o = 0u64;
        while o < 0x3000 && printed < 40 && q.n < 2048 - 48 {
            if readable(fault_rsp + o) == 0 {
                break;
            }
            let v = ld(fault_rsp + o, 8);
            if (0x6fff_0000_0000..0x7ffc_0000_0000).contains(&v) || (0x1_0000_0000..0x2_0000_0000).contains(&v) {
                q.s(b" +").x(o).s(b":").x(v);
                printed += 1;
            }
            o += 8;
        }
        q.s(b"\n").write2();
    }
}

/// The OCERZ_SIGTRACE lines of a guest fault.
fn sigtrace_log(c: &Cpu, delivered: bool, gaddr: u64, fault_rip: u64, gs: u64, code: i32) {
    let vm = G_VM.load(Relaxed);
    let mut t = SigBuf::<256>::new();
    t.s(if delivered { b"ocerz: SIG[" } else { b"ocerz: SIGNH[" })
        .x(getpid() as u64);
    t.s(b"] deliver addr=")
        .x(gaddr)
        .s(b" rip=")
        .x(fault_rip)
        .s(b" gs=")
        .x(gs);
    t.s(if gaddr == gs.wrapping_sub(8) { b" [==gs-8]" } else { b"" });
    t.s(b" comm(addr)=")
        .x(committed(gaddr) as i64 as u64)
        .s(b" comm(gs)=")
        .x(committed(gs) as i64 as u64);
    t.s(b" ->tramp=").x(if delivered { c.rip } else { 0 });
    // SAFETY: the process VM lives for the process.
    t.s(b" icount=")
        // SAFETY: not null, as just tested; a count read as it stands.
        .x(if vm.is_null() { 0 } else { unsafe { (*vm).insn_count } })
        .s(b"\n")
        .write2();
    {
        let mut w = SigBuf::<640>::new();
        let mut ib = 0u64;
        // SAFETY: a lookup in the guest's image list.
        let name = unsafe { crate::dyld::dyld_name_for_addr(gaddr, &raw mut ib) };
        // SAFETY: a NUL-terminated image name or null.
        w.s(b"ocerz:   addr-image=")
            .s(unsafe { cbytes(name, b"<none>") })
            .s(b" bt:");
        let mut fp = c.gpr[RBP as usize];
        for _ in 0..12 {
            if !(fp > 0x1000 && readable(fp + 8) != 0 && w.n < 560) {
                break;
            }
            w.s(b" ").x(ld(fp + 8, 8));
            let nf = if readable(fp) != 0 { ld(fp, 8) } else { 0 };
            if nf <= fp {
                break;
            }
            fp = nf;
        }
        w.s(b"\n").write2();
    }
    const D: &[u8; 16] = b"0123456789abcdef";
    if fault_rip != 0 {
        let mut x = SigBuf::<200>::new();
        x.s(b"ocerz:   insn@").x(fault_rip).s(b" =");
        for i in -3i64..12 {
            let b = ld(fault_rip.wrapping_add(i as u64), 1) as usize;
            x.s(&[b' ', D[(b >> 4) & 0xf], D[b & 0xf]]);
        }
        x.s(b"\n").write2();
    } else {
        let mut x = SigBuf::<512>::new();
        x.s(b"ocerz:   rip0 hist:");
        let hn = G_RIPHIST_N.get();
        for i in 2..=24 {
            x.s(b" ").x(riphist_at(hn.wrapping_sub(i)));
        }
        x.s(b"\n").write2();
    }
    {
        const NM: [&[u8]; 16] = [
            b"rax", b"rcx", b"rdx", b"rbx", b"rsp", b"rbp", b"rsi", b"rdi", b"r8", b"r9", b"r10", b"r11", b"r12",
            b"r13", b"r14", b"r15",
        ];
        let mut g = SigBuf::<256>::new();
        g.s(b"ocerz:   gpr");
        for (i, n) in NM.iter().enumerate() {
            g.s(b" ").s(n).s(b"=").x(c.gpr[i]);
        }
        g.s(b"\n").write2();
    }
    for (r, n) in [(RSI, b"rsi"), (R12, b"r12"), (R11, b"r11")] {
        let b = c.gpr[r as usize];
        let mut m = SigBuf::<256>::new();
        m.s(b"ocerz:   mem[").s(n).s(b"=").x(b).s(b"]:");
        for q in 0..8u64 {
            let a = b.wrapping_add(q * 8);
            m.s(b" ");
            if readable(a) != 0 {
                m.x(ld(a, 8));
            } else {
                m.s(b"<unc>");
            }
        }
        m.s(b"\n").write2();
    }
    if code == 1 {
        let mut cb = SigBuf::<400>::new();
        cb.s(b"ocerz:   commitmap ");
        let pg = gaddr & !0xfff;
        let scanlo = pg.wrapping_sub(0x10000);
        cb.x(scanlo).s(b"..: ");
        for i in 0..36u64 {
            let a = scanlo.wrapping_add(i * 0x1000);
            let cm = committed(a);
            cb.s(&[
                if a == pg { b'[' } else { b' ' },
                match cm {
                    1 => b'C',
                    0 => b'.',
                    _ => b'?',
                },
                if a == pg { b']' } else { b' ' },
            ]);
        }
        cb.s(b"\n").write2();
    }
}

/// A fault on a guest address while the thread runs guest code: turned into the guest's SIGSEGV, retried in the
/// interpreter where ocerz's translation caused it, or the worker ended.  Whether the handler is done.
///
/// # Safety
///
/// The handler's arguments; `cur` the thread's cpu with its recovery point set.
#[allow(clippy::too_many_lines)]
unsafe fn guest_fault(sig: i32, si_addr: *mut c_void, ctx: *mut c_void, cur: *mut Cpu, gvm: *mut Vm) -> bool {
    // SAFETY: per the contract.
    unsafe {
        CRASH_DEPTH.set(1);
        let m = if ctx.is_null() { None } else { Some(mctx(ctx)) };
        let mut hpc: *const c_void = m.as_ref().map_or(core::ptr::null(), |m| {
            crate::leaf::leaf_site(m.__ss.__pc, m.__ss.__lr) as *const c_void
        });
        let fvm = (*cur).vm;
        if !hpc.is_null() && !fvm.is_null() {
            hpc = crate::jit::jit_arm_site(fvm, hpc);
        }
        let in_jit = !hpc.is_null() && !fvm.is_null() && crate::jit::jit_pc_in_arena(fvm, hpc) != 0;
        if in_jit && let Some(m) = m.as_ref() {
            let mut hx = m.__ss.__x;
            crate::leaf::leaf_guest_args(
                m.__ss.__pc,
                m.__ss.__lr,
                i32::from(crate::mem::LOW_BASE.load(Relaxed) != 0),
                hx.as_mut_ptr(),
            );
            jit_recover_state(fvm, hpc, hx.as_ptr(), m.__ns.__v.as_ptr(), cur);
        }
        crate::flags::ocerz_flags_materialize(cur);
        let mut fault_rip = (*cur).cur_rip;
        let mut rip_exact = true;
        if in_jit {
            let mut jrip = 0;
            if crate::jit::jit_fault_rip(fvm, hpc, &raw mut jrip) != 0 {
                fault_rip = jrip;
            } else {
                rip_exact = false;
            }
        }
        // An access translated with the orr alone (the JIT's "an orr for a guard") met an address above the low
        // window that lacks its bit: what faulted is that address plus the window's base.  The instruction is
        // marked, its block retired, and it runs once in the interpreter, which forms the address in full; if the
        // address is bad in its own right, that is where the guest's fault is then taken.
        let low_base = crate::mem::LOW_BASE.load(Relaxed);
        let guest_base = crate::mem::GUEST_BASE.load(Relaxed);
        if in_jit && rip_exact && crate::mem::LOW_SPEC_OK.load(Relaxed) != 0 && guest_base == 0 {
            let ha = si_addr as u64;
            // In what is kept unmapped for this (mem_init_low_shadow) nothing else can fault; anywhere else above
            // the window it counts only in a block that has such an access.
            let kept = ha.wrapping_sub(low_base + crate::mem::LOW_LIMIT) < low_base.wrapping_sub(crate::mem::LOW_LIMIT)
                || ha.wrapping_sub(0x6000_0000_0000 + low_base) < (64 << 30);
            if ha & low_base != 0
                && ha - low_base >= crate::mem::LOW_LIMIT
                && ha < crate::mem::TOP_LO
                && crate::jit::jit_note_lowspec_fault(fvm, hpc, fault_rip, ha, i32::from(kept)) != 0
            {
                crash_retry_interp(ctx, cur, fault_rip, 4);
                return true;
            }
        }
        let c = &mut *cur;
        let gs = c.gs_base;
        let gaddr = h2g(si_addr);
        let code = if committed(gaddr) == 1 { 2 } else { 1 };
        let esr = m.as_ref().map_or(0, |m| u64::from(m.__es.__esr));
        let ec = ((esr >> 26) & 0x3f) as u32;
        let is_fetch = ec == 0x20 || ec == 0x21;
        let is_write = !is_fetch && esr & (1 << 6) != 0;
        let mut err = 0x4u32;
        if code == 2 {
            err |= 0x1;
        }
        if is_write {
            err |= 0x2;
        }
        if is_fetch {
            err |= 0x10;
        }
        if gaddr != c.sig_last_fault {
            c.sig_last_fault = gaddr;
            c.sig_repeat = 0;
        }
        // A fault at one address again and again is a loop only under Wine, whose foreign workers fault on a
        // dispatcher state they cannot repair.  Any other program with a handler is entitled to fault there as
        // often as it likes: a garbage collector's write barrier or a safepoint poll protects a page, takes the
        // fault, unprotects it and goes on, and a Mac delivers every one of them.
        c.sig_repeat += 1;
        let looping = c.sig_repeat as u64 > SIG_MAX_REPEAT && crate::mem::WINE_PROCESS.load(Relaxed) != 0;
        let mut no_wine_teb = c.sig_altstack_sp == 0;
        if !no_wine_teb {
            let sb = c.gpr[RSP as usize] & !0xffff;
            if readable(sb) != 0 && committed(ld(sb, 8)) != 1 {
                no_wine_teb = true;
            }
        }
        if looping && no_wine_teb {
            let mut w = SigBuf::<200>::new();
            w.s(b"ocerz: gs0x320 WORKER-TERMINATE pid=")
                .x(getpid() as u64)
                .s(b" gaddr=")
                .x(gaddr);
            w.s(b" gs=")
                .x(gs)
                .s(b" icount=")
                .x(if gvm.is_null() { 0 } else { (*gvm).insn_count });
            w.s(b"\n").write2();
            c.terminated = 1;
            recov_note(3, c.rip);
            crash_resume(ctx);
            return true;
        }
        {
            static REWIND_OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if rip_exact && !*REWIND_OFF.get_or_init(|| getenv(c"OCERZ_NO_RIP_REWIND").is_some()) {
                c.rip = fault_rip;
            }
        }
        if env_set!(c"OCERZ_FAULTLOG") {
            let (mut rb, mut rs) = (0u64, 0u64);
            let hp = crate::mem::host_region_prot(gaddr, &raw mut rb, &raw mut rs);
            let mut f = SigBuf::<384>::new();
            f.s(b"ocerz: FAULT-MAP addr=")
                .x(gaddr)
                .s(b" owned=")
                .x(committed(gaddr) as i64 as u64);
            f.s(b" slot_prot=").x(crate::mem::ocerz_addr_prot(gaddr) as i64 as u64);
            f.s(b" host_prot=").x(u64::from(hp)).s(b" region=").x(rb).s(b"+").x(rs);
            f.s(b" rip=").x(c.rip).s(b" hpc=").x(hpc as u64);
            f.s(b" hinsn=").x(if hpc.is_null() {
                0
            } else {
                u64::from(*hpc.cast::<u32>())
            });
            f.s(b" esr=").x(esr).s(b" host_addr=").x(si_addr as u64);
            f.s(b" pinned=")
                .x(crate::mem::pinned_page(gaddr) as u64)
                .s(b" pid=")
                .x(getpid() as u64)
                .s(b"\n");
            f.write2();
            if in_jit && let Some(m) = m.as_ref() {
                let mut ji: crate::jit::JitFaultInfo = core::mem::zeroed();
                if crate::jit::jit_fault_info(fvm, hpc, &raw mut ji) != 0 {
                    let mut j = SigBuf::<640>::new();
                    j.s(b"ocerz: JITFAULT block=")
                        .x(ji.block_rip)
                        .s(b" insn=")
                        .x(ji.insn_rip);
                    j.s(b" idx=")
                        .x(u64::from(ji.insn_index as u32))
                        .s(b" hoff=")
                        .x(u64::from(ji.host_word));
                    j.s(b" class=")
                        .x(u64::from(ji.pin_class))
                        .s(b" pins=")
                        .x(u64::from(ji.n_pinned));
                    for i in 0..(ji.n_pinned as usize).min(ji.host_holds.len()) {
                        // the first eight are x21-x28; C numbered the rest the same way and read past the registers
                        let hr = crate::jit::jit_pin_hreg(i as i32) as usize;
                        j.s(b" x").x(hr as u64).s(b"/g").x(u64::from(ji.host_holds[i]));
                        j.s(b"=").x(m.__ss.__x[hr]);
                    }
                    j.s(b"\n").write2();
                }
            }
        }
        let commpage = !crate::mem::COMMPAGE.load(Relaxed).is_null();
        if in_jit
            && rip_exact
            && guest_base == 0
            && ((commpage && (crate::mem::COMMPAGE_LO..crate::mem::COMMPAGE_HI).contains(&gaddr))
                || (low_base != 0
                    && (crate::mem::TOP_LO..crate::mem::COMMPAGE_HI).contains(&gaddr)
                    && si_addr as u64 == gaddr))
            && crate::jit::jit_note_commpage_fault(fvm, hpc, fault_rip) != 0
        {
            if env_set!(c"OCERZ_CPFAULTLOG") {
                diag!("ocerz: CPFAULT rip={} gaddr={}\n", Hx(fault_rip), Hx(gaddr));
                crate::cpu::cpu_dump(c);
            }
            crash_retry_interp(ctx, cur, fault_rip, 4);
            return true;
        }
        if in_jit && rip_exact && crate::jit::jit_fault_pair(hpc) != 0 {
            crash_retry_interp(ctx, cur, fault_rip, 8);
            return true;
        }
        let fault_rsp = c.gpr[RSP as usize];
        static FAULT_DREG: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
        let fault_dreg = *FAULT_DREG.get_or_init(|| getenv(c"OCERZ_FAULTDUMP").map_or(-1, |e| libc::atoi(e.as_ptr())));
        let fault_dumpval = if (0..16).contains(&fault_dreg) {
            c.gpr[fault_dreg as usize]
        } else {
            0
        };
        let delivered = !looping && crate::syscall::ocerz_signal_deliver(cur, libc::SIGSEGV, gaddr, code, err) != 0;
        if G_WINEFAULTLOG.load(Relaxed) != 0 && delivered && c.sig_altstack_sp != 0 {
            winefault_log(sig, c, gs, gaddr, fault_rip, fault_rsp, fault_dreg, fault_dumpval);
        }
        if G_SIGTRACE.load(Relaxed) != 0 {
            sigtrace_log(c, delivered, gaddr, fault_rip, gs, code);
        }
        CRASH_DEPTH.set(0);
        if delivered {
            recov_note(5, fault_rip);
            crash_resume(ctx);
            return true;
        }
        false
    }
}

/// A fault outside guest space while the thread runs guest code: on a Wine thread an access violation for the
/// guest, otherwise a worker that went wild, which is ended.
///
/// # Safety
///
/// As `guest_fault`.
#[allow(clippy::too_many_lines)]
unsafe fn wild_fault(si_addr: *mut c_void, ctx: *mut c_void, cur: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cur;
        let mut wine_teb = 0u64;
        {
            let gs = c.gs_base;
            if gs != 0 && readable(gs + 0x30) != 0 {
                let t = ld(gs + 0x30, 8);
                if t != 0 && readable(t + 0x30) != 0 && ld(t + 0x30, 8) == t {
                    wine_teb = t;
                }
            }
        }
        let m = if ctx.is_null() { None } else { Some(mctx(ctx)) };
        if wine_teb != 0 {
            let hpc: *const c_void = m.as_ref().map_or(core::ptr::null(), |m| m.__ss.__pc as *const c_void);
            let fvm = c.vm;
            let mut jrip = 0;
            let arena = !hpc.is_null() && !fvm.is_null() && crate::jit::jit_pc_in_arena(fvm, hpc) != 0;
            let in_jit = arena && crate::jit::jit_fault_rip(fvm, hpc, &raw mut jrip) != 0;
            CRASH_DEPTH.set(1);
            if in_jit && let Some(m) = m.as_ref() {
                jit_recover_state(fvm, hpc, m.__ss.__x.as_ptr(), m.__ns.__v.as_ptr(), cur);
                c.rip = jrip;
            } else {
                c.rip = c.cur_rip;
            }
            crate::flags::ocerz_flags_materialize(cur);
            let wesr = m.as_ref().map_or(0, |m| u64::from(m.__es.__esr));
            let wec = ((wesr >> 26) & 0x3f) as u32;
            let wfetch = wec == 0x20 || wec == 0x21;
            let wwrite = !wfetch && wesr & (1 << 6) != 0;
            let werr = 0x4 | if wwrite { 0x2 } else { 0 } | if wfetch { 0x10 } else { 0 };
            let wgaddr = h2g(si_addr);
            {
                let mut a = SigBuf::<400>::new();
                a.s(b"ocerz: WILD-FAULT-AV pid=").x(getpid() as u64);
                a.s(b" wtid=").x(ld_or0(wine_teb + 0x48)).s(b" addr=").x(si_addr as u64);
                a.s(b" rip=")
                    .x(c.rip)
                    .s(b" injit=")
                    .x(u64::from(in_jit))
                    .s(b" hpc=")
                    .x(hpc as u64);
                a.s(b" arena=").x(u64::from(arena));
                let mut fi: crate::jit::JitFaultInfo = core::mem::zeroed();
                if arena && crate::jit::jit_fault_info(fvm, hpc, &raw mut fi) != 0 {
                    a.s(b" blk=").x(fi.block_rip).s(b" insn=").x(fi.insn_rip);
                    a.s(b" hinsn=").x(u64::from(*hpc.cast::<u32>()));
                }
                a.s(b"\n").write2();
            }
            if getenv(c"OCERZ_WILDDUMP").is_some() {
                wild_dump();
            }
            if crate::syscall::ocerz_signal_deliver(cur, libc::SIGSEGV, wgaddr, 1, werr) != 0 {
                recov_note(5, c.rip);
                crash_resume(ctx);
                return;
            }
            CRASH_DEPTH.set(0);
        }
        {
            static WILD_LOGS: AtomicU32 = AtomicU32::new(0);
            if WILD_LOGS.fetch_add(1, Relaxed) < 32 {
                let mut t = SigBuf::<512>::new();
                t.s(b"ocerz: WILD-WORKER-TERMINATE pid=")
                    .x(getpid() as u64)
                    .s(b" cpu=")
                    .x(c.cpu_number as u64);
                {
                    let gs = c.gs_base;
                    let mut teb = 0;
                    let mut wtid = 0;
                    if gs != 0 && readable(gs + 0x30) != 0 {
                        teb = ld(gs + 0x30, 8);
                    }
                    if teb != 0 && readable(teb + 0x48) != 0 && ld(teb + 0x30, 8) == teb {
                        wtid = ld(teb + 0x48, 8);
                    }
                    t.s(b" teb=").x(teb).s(b" wtid=").x(wtid);
                }
                t.s(b" addr=")
                    .x(si_addr as u64)
                    .s(b" host_pc=")
                    .x(m.as_ref().map_or(0, |m| m.__ss.__pc));
                t.s(b" rip=")
                    .x(c.rip)
                    .s(b" cur_rip=")
                    .x(c.cur_rip)
                    .s(b" rsp=")
                    .x(c.gpr[RSP as usize]);
                t.s(b" gs=").x(c.gs_base);
                if let Some(m) = m.as_ref() {
                    let pc = m.__ss.__pc as *const c_void;
                    let mut wji: crate::jit::JitFaultInfo = core::mem::zeroed();
                    if !c.vm.is_null()
                        && crate::jit::jit_pc_in_arena(c.vm, pc) != 0
                        && crate::jit::jit_fault_info(c.vm, pc, &raw mut wji) != 0
                    {
                        t.s(b" jit-block=").x(wji.block_rip).s(b" insn=").x(wji.insn_rip);
                        t.s(b" hoff=")
                            .x(u64::from(wji.host_word))
                            .s(b" hinsn=")
                            .x(u64::from(*pc.cast::<u32>()));
                        t.s(b" esr=").x(u64::from(m.__es.__esr));
                    }
                }
                t.s(b"\n").write2();
                // OCERZ_WILDDUMP=1: the host frames too, walked by frame pointer, each read through the kernel so a
                // bad one ends the walk instead of faulting again (the fault is in host code, which the guest
                // report's walk cannot follow).
                if let Some(m) = m.as_ref()
                    && getenv(c"OCERZ_WILDDUMP").is_some()
                {
                    let mut t = SigBuf::<512>::new();
                    t.s(b"ocerz: WILD-HOST-BT ").x(m.__ss.__pc).s(b" ").x(m.__ss.__lr);
                    let mut fp = m.__ss.__fp;
                    for _ in 0..24 {
                        if fp == 0 || fp & 7 != 0 {
                            break;
                        }
                        let mut fr = [0u64; 2];
                        let mut got = 0u64;
                        if mach2::vm::mach_vm_read_overwrite(
                            mach2::traps::mach_task_self(),
                            fp,
                            16,
                            fr.as_mut_ptr() as u64,
                            &raw mut got,
                        ) != libc::KERN_SUCCESS
                            || got != 16
                            || fr[1] == 0
                        {
                            break;
                        }
                        t.s(b" ").x(fr[1]);
                        fp = fr[0];
                    }
                    t.s(b"\n").write2();
                }
            }
        }
        if getenv(c"OCERZ_WILDDUMP").is_some() {
            wild_dump();
        }
        c.terminated = 1;
        recov_note(6, c.rip);
        crash_resume(ctx);
    }
}

/// A fault inside a bridged call: native code cannot be resumed or unwound, so this reports what crossing it was
/// and ends the process, unless native code jumped into guest code, which runs as a callback instead (the abi
/// module).
///
/// # Safety
///
/// The handler's arguments; `bf` the thread's bridge frame.
unsafe fn bridge_fault(
    sig: i32,
    si_addr: *mut c_void,
    ctx: *mut c_void,
    bf: &crate::bridge::BridgeFrame,
    cur: *mut Cpu,
    native: bool,
) {
    // SAFETY: per the contract.
    unsafe {
        let m = if ctx.is_null() { None } else { Some(mctx(ctx)) };
        let mut to = 0u64;
        if native
            && let Some(m) = m.as_ref()
            && !si_addr.is_null()
            && m.__ss.__pc == si_addr as u64
            && host_in_guest_space(si_addr) != 0
            && crate::abi::abi_bounce_from_fault(h2g(si_addr), &raw mut to) != 0
        {
            mctx(ctx).__ss.__pc = to;
            return;
        }
        static REPORTING: AtomicI32 = AtomicI32::new(0);
        if REPORTING.fetch_add(1, Relaxed) != 0 {
            libc::_exit(139);
        }
        let bpc = m.as_ref().map_or(0, |m| m.__ss.__pc);
        let bsym = String::from_utf8_lossy(cbytes(bf.sym, b"?")).into_owned();
        let cur_rip = if cur.is_null() { 0 } else { (*cur).cur_rip };
        let mut s = format!(
            "ocerz: BRIDGE-FAULT[{}] {} inside a bridged call, not in guest code\n",
            getpid(),
            if sig == libc::SIGBUS { "SIGBUS" } else { "SIGSEGV" }
        );
        s.push_str(&format!(
            "ocerz:   call={}:{} sig='{}' host_fn={:p} depth={}\n",
            String::from_utf8_lossy(cbytes(bf.lib, b"?")),
            bsym,
            String::from_utf8_lossy(cbytes(bf.sig, b"?")),
            bf.host_fn,
            bf.depth
        ));
        s.push_str(&format!(
            "ocerz:   fault_addr={:p} host_pc={} guest_rip={}\n",
            si_addr,
            Hx(bpc),
            Hx(cur_rip)
        ));
        {
            let rip = cur_rip;
            let (mut rbase, mut fbase) = (0u64, 0u64);
            let rname = if rip != 0 {
                crate::dyld::dyld_name_for_addr(rip, &raw mut rbase)
            } else {
                core::ptr::null()
            };
            let fga = if host_in_guest_space(si_addr) != 0 {
                h2g(si_addr)
            } else {
                0
            };
            let fname = if fga != 0 {
                crate::dyld::dyld_name_for_addr(fga, &raw mut fbase)
            } else {
                core::ptr::null()
            };
            if !rname.is_null() {
                s.push_str(&format!(
                    "ocerz:   guest_rip is {}+{}\n",
                    String::from_utf8_lossy(cbytes(rname, b"")),
                    Hx(rip - rbase)
                ));
            }
            if !fname.is_null() {
                s.push_str(&format!(
                    "ocerz:   fault_addr is {}+{}\n",
                    String::from_utf8_lossy(cbytes(fname, b"")),
                    Hx(fga - fbase)
                ));
            }
            if let Some(m) = m.as_ref() {
                let mut di: libc::Dl_info = core::mem::zeroed();
                let lr = m.__ss.__lr;
                if libc::dladdr(lr as *const c_void, &raw mut di) != 0 && !di.dli_sname.is_null() {
                    s.push_str(&format!(
                        "ocerz:   host_lr={} {} in {}\n",
                        Hx(lr),
                        String::from_utf8_lossy(cbytes(di.dli_sname, b"")),
                        String::from_utf8_lossy(cbytes(di.dli_fname, b"?"))
                    ));
                } else {
                    s.push_str(&format!("ocerz:   host_lr={}\n", Hx(lr)));
                }
            }
        }
        if bpc != 0 && bpc == si_addr as u64 && host_in_guest_space(si_addr) != 0 {
            s.push_str(&format!(
                "ocerz:   cause: native code jumped to {}, which is guest memory: it was handed an x86 function \
                 pointer no crossing converted\n",
                Hx(h2g(si_addr))
            ));
        } else if host_in_guest_space(si_addr) != 0 {
            s.push_str(&format!(
                "ocerz:   cause: the fault address is in guest space, so the guest passed a bad pointer to {} (guest \
                 addr {})\nocerz:   note: in the identity map native mode uses that test is one upper bound, so it \
                 is strong evidence and not proof\n",
                bsym,
                Hx(h2g(si_addr))
            ));
        } else {
            s.push_str(
                "ocerz:   cause: the fault address is outside guest space, so ocerz marshalled this crossing wrong; \
                 the guest's arguments are not implicated\n",
            );
        }
        s.push_str("ocerz:   a native frame cannot be resumed or unwound, so the process stops here\n");
        diag_out(&s);
        libc::_exit(139);
    }
}

/// A word of host memory read through the kernel, which fails instead of faulting.
fn kread(addr: u64, out: &mut [u8]) -> u64 {
    let mut got = 0u64;
    // SAFETY: mach_vm_read_overwrite(3) into a live buffer of the given size.
    let kr = unsafe {
        mach2::vm::mach_vm_read_overwrite(
            mach2::traps::mach_task_self(),
            addr,
            out.len() as u64,
            out.as_mut_ptr() as u64,
            &raw mut got,
        )
    };
    if kr == libc::KERN_SUCCESS { got } else { 0 }
}

unsafe extern "C" {
    fn _dyld_get_image_header(index: u32) -> *const c_void;
}

/// The end of `crash_handler`: a fault nothing recovers from, reported in full.
///
/// # Safety
///
/// The handler's arguments; `cur` null or the thread's cpu.
#[allow(clippy::too_many_lines)]
unsafe fn fatal_report(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void, cur: *mut Cpu, gvm: *mut Vm) {
    // SAFETY: per the contract.
    unsafe {
        let si_addr = (*si).si_addr;
        let mut p = SigBuf::<640>::new();
        p.s(b"ocerz: guest crash[").x(u64::from(getpid() as u32)).s(b"] cpu#");
        p.x(if cur.is_null() {
            0xffff
        } else {
            (*cur).cpu_number as u64
        })
        .s(b" ");
        p.s(match sig {
            libc::SIGBUS => b"SIGBUS",
            libc::SIGILL => b"SIGILL",
            libc::SIGTRAP => b"SIGTRAP",
            libc::SIGSYS => b"SIGSYS",
            _ => b"SIGSEGV",
        });
        p.s(b" host_addr=").x(si_addr as u64);
        if !ctx.is_null() {
            let m = mctx(ctx);
            let hpc = m.__ss.__pc;
            p.s(b" host_pc=")
                .x(hpc)
                .s(b" host_insn=")
                .x(u64::from(*(hpc as *const u32)));
            p.s(b" host_lr=")
                .x(m.__ss.__lr)
                .s(b" slide=")
                .x(G_IMAGE_SLIDE.load(Relaxed));
            p.s(b" ocerz_base=").x(_dyld_get_image_header(0) as u64);
            p.write2();
            p = SigBuf::new();
            {
                let mut ibase = 0u64;
                let iname = crate::dyld::dyld_name_for_addr(hpc, &raw mut ibase);
                if !iname.is_null() {
                    p.s(b"\n  host_pc is guest code: ")
                        .s(cbytes(iname, b""))
                        .s(b"+")
                        .x(hpc - ibase);
                }
                let mut di: libc::Dl_info = core::mem::zeroed();
                let lr = m.__ss.__lr;
                if libc::dladdr(lr as *const c_void, &raw mut di) != 0 && !di.dli_fname.is_null() {
                    p.s(b"\n  host_lr is in ")
                        .s(cbytes(di.dli_fname, b""))
                        .s(b" ")
                        .s(cbytes(di.dli_sname, b"?"));
                }
                p.write2();
                p = SigBuf::new();
            }
            p.s(b"\n  host-x:");
            for i in 0..29 {
                p.s(if i % 8 == 0 { b"\n    " } else { b" " }).x(m.__ss.__x[i]);
            }
            p.s(b" fp=")
                .x(m.__ss.__fp)
                .s(b" lr=")
                .x(m.__ss.__lr)
                .s(b" sp=")
                .x(m.__ss.__sp);
            p.write2();
            p = SigBuf::new();
            if sig == libc::SIGILL {
                sigill_report(m.__ss.__pc, gvm);
            }
            p.s(b"  host-stack:");
            {
                let mut w = [0u8; 96];
                let got = kread(m.__ss.__sp, &mut w);
                for i in 0..((got / 8) as usize).min(12) {
                    p.s(b" ")
                        .x(u64::from_ne_bytes(w[i * 8..i * 8 + 8].try_into().unwrap_or([0; 8])));
                }
            }
            p.s(b"\n").write2();
            p = SigBuf::new();
            p.s(b" host_bt=");
            let mut fp = m.__ss.__fp;
            for _ in 0..8 {
                if !(fp != 0 && fp & 7 == 0 && readable(fp) != 0 && readable(fp + 8) != 0) {
                    break;
                }
                let ret = *((fp + 8) as *const u64);
                if ret == 0 {
                    break;
                }
                p.x(ret).s(b",");
                fp = *(fp as *const u64);
            }
        }
        let c: *const Cpu = if !cur.is_null() {
            cur
        } else if !gvm.is_null() {
            &raw const (*gvm).cpu
        } else {
            core::ptr::null()
        };
        if !c.is_null() {
            let c = &*c;
            p.s(b" guest_rip=").x(c.rip).s(b" guest_addr=").x(h2g(si_addr));
            p.s(b" icount=").x(if gvm.is_null() { 0 } else { (*gvm).insn_count });
            p.s(b" cur_rip=")
                .x(c.cur_rip)
                .s(b" interp_once=")
                .x(c.interp_once as u64);
            p.s(b" exec_state=").x(crate::jit::JIT_EXEC_STATE.get() as u64);
        }
        p.s(b"\n").write2();
        if !c.is_null() {
            guest_crash_report(sig, si, &*c);
        }
    }
}

/// The SIGILL part of the fatal report: where in the JIT arena the host pc is and which branches lead to it.
///
/// # Safety
///
/// `gvm` null or the process VM.
unsafe fn sigill_report(pc0: u64, gvm: *mut Vm) {
    // SAFETY: per the contract; the arena range is mapped while the VM lives.
    unsafe {
        let (mut cb, mut ce) = (core::ptr::null::<u32>(), core::ptr::null::<u32>());
        if gvm.is_null() || crate::jit::jit_code_range(gvm, &raw mut cb, &raw mut ce) == 0 {
            return;
        }
        let mut p = SigBuf::<640>::new();
        p.s(b"  jit-owner=").x(u64::from(crate::jit::jit_owner_pid(gvm) as u32));
        p.s(b" self=")
            .x(u64::from(getpid() as u32))
            .s(b" arena=[")
            .x(cb as u64)
            .s(b",")
            .x(ce as u64);
        p.s(b") base-word=").x(u64::from(*cb)).s(b"\n  branch-sites->pc:");
        let mut found = 0;
        let mut w = cb;
        while w < ce && found < 8 {
            let v = *w;
            let mut off = 0i64;
            let mut is = false;
            if v & 0x7c00_0000 == 0x1400_0000 {
                off = i64::from(((v << 6) as i32) >> 6) * 4;
                is = true;
            } else if v & 0xff00_0010 == 0x5400_0000 || v & 0x7e00_0000 == 0x3400_0000 {
                off = i64::from((((v >> 5) << 13) as i32) >> 13) * 4;
                is = true;
            }
            if is && (w as u64).wrapping_add(off as u64) == pc0 {
                p.s(b" ").x(w as u64).s(b"/w=").x(u64::from(v));
                found += 1;
            }
            w = w.add(1);
        }
        if found == 0 {
            p.s(b" none");
        }
        p.s(b"\n").write2();
        let mut p = SigBuf::<640>::new();
        let mut fi: crate::jit::JitFaultInfo = core::mem::zeroed();
        if crate::jit::jit_fault_info(gvm, pc0 as *const c_void, &raw mut fi) != 0 {
            p.s(b"  owner-block: rip=")
                .x(fi.block_rip)
                .s(b" word=")
                .x(u64::from(fi.host_word));
            p.s(b" insn=")
                .x(fi.insn_index as i64 as u64)
                .s(b" pin=")
                .x(u64::from(fi.pin_class))
                .s(b"\n");
        } else {
            p.s(b"  owner-block: none\n");
        }
        p.write2();
        let mut words = [0u8; 256];
        if kread(pc0.wrapping_sub(0x80), &mut words) == 256 {
            let mut p = SigBuf::<640>::new();
            p.s(b"  mem@pc-80:");
            for i in 0..64 {
                let v = u32::from_ne_bytes(words[i * 4..i * 4 + 4].try_into().unwrap_or([0; 4]));
                p.s(if i == 32 { b" |" } else { b" " }).x(u64::from(v));
                if i == 47 {
                    p.s(b"\n   ").write2();
                    p = SigBuf::new();
                }
            }
            p.s(b"\n").write2();
        }
    }
}

/// The guest part of the fatal report.
///
/// # Safety
///
/// `si` the handler's siginfo.
#[allow(clippy::too_many_lines)]
unsafe fn guest_crash_report(sig: i32, si: *mut libc::siginfo_t, c: &Cpu) {
    // SAFETY: per the contract.
    let (si_addr, si_code) = unsafe { ((*si).si_addr, (*si).si_code) };
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut p = SigBuf::<640>::new();
    p.s(b"  regs:");
    for (n, r) in [
        (&b"rax"[..], RAX),
        (b"rcx", RCX),
        (b"rdx", RDX),
        (b"rbx", RBX),
        (b"rsi", RSI),
        (b"rdi", RDI),
        (b"rbp", RBP),
        (b"r8", R8),
    ] {
        p.s(b" ").s(n).s(b"=").x(c.gpr[r as usize]);
    }
    p.s(b"\n").write2();
    let mut p = SigBuf::<640>::new();
    p.s(b"  gs_base=")
        .x(c.gs_base)
        .s(b" fs_base=")
        .x(c.fs_base)
        .s(b" insn@rip-24=");
    for i in -24i64..16 {
        let b = ld(c.rip.wrapping_add(i as u64), 1) as usize;
        p.s(b" ");
        if i == 0 {
            p.s(b"[");
        }
        p.s(&[D[(b >> 4) & 0xf], D[b & 0xf]]);
    }
    p.s(b"\n").write2();
    let mut p = SigBuf::<640>::new();
    p.s(b"  r12=").x(c.gpr[R12 as usize]).s(b" r13=").x(c.gpr[R13 as usize]);
    p.s(b" r14=").x(c.gpr[R14 as usize]).s(b" r15=").x(c.gpr[R15 as usize]);
    p.s(b" [r15+0x18]=")
        .x(ld_or0(c.gpr[R15 as usize] + 0x18))
        .s(b"\n")
        .write2();
    let mut p = SigBuf::<640>::new();
    p.s(b"  blockhist:");
    let hn = G_RIPHIST_N.get();
    for i in 1..=16 {
        p.s(b" ").x(riphist_at(hn.wrapping_sub(i)));
    }
    p.s(b"\n").write2();
    // SAFETY: address arithmetic and lookups only.
    unsafe {
        let fg = h2g(si_addr);
        let comm = committed(fg);
        let mut p = SigBuf::<640>::new();
        p.s(match comm {
            1 => b"  fault-page: COMMITTED",
            0 => b"  fault-page: UNCOMMITTED",
            _ => b"  fault-page: outside-arena",
        });
        if sig == libc::SIGBUS {
            p.s(match si_code {
                1 => b" si_code=ADRALN",
                2 => b" si_code=ADRERR",
                3 => b" si_code=OBJERR",
                _ => b" si_code=?",
            });
        }
        let (mut rbase, mut rsize) = (0u64, 0u64);
        let hp = crate::mem::host_region_prot(fg, &raw mut rbase, &raw mut rsize);
        p.s(b" host_prot=")
            .x(u64::from(hp))
            .s(b" region=[")
            .x(rbase)
            .s(b",")
            .x(rbase + rsize)
            .s(b")\n")
            .write2();
        let (mut ripbase, mut ripsize) = (0u64, 0u64);
        let riphp = crate::mem::host_region_prot(c.rip, &raw mut ripbase, &raw mut ripsize);
        let mut p = SigBuf::<640>::new();
        p.s(b"  rip-region=[")
            .x(ripbase)
            .s(b",")
            .x(ripbase + ripsize)
            .s(b") prot=")
            .x(u64::from(riphp))
            .s(b"\n");
        p.write2();
    }
    let mut fp = c.gpr[RBP as usize];
    let mut p = SigBuf::<640>::new();
    p.s(b"  rbp-chain:");
    for _ in 0..9 {
        if fp < 0x3_0000_0000 || readable(fp) == 0 || readable(fp + 8) == 0 {
            break;
        }
        p.s(b" ").x(ld(fp + 8, 8));
        let nf = ld(fp, 8);
        if nf <= fp {
            break;
        }
        fp = nf;
    }
    p.s(b"\n").write2();
    if let Some(pk) = getenv(c"OCERZ_PEEK") {
        let mut p = SigBuf::<640>::new();
        p.s(b"  peek:");
        let mut pk = pk.as_ptr();
        // SAFETY: strtoull(3) walking a NUL-terminated string.
        unsafe {
            while *pk != 0 {
                let mut end: *mut c_char = core::ptr::null_mut();
                let a = libc::strtoull(pk, &raw mut end, 0);
                pk = end;
                if *pk == b',' as c_char {
                    pk = pk.add(1);
                }
                p.s(b" [").x(a).s(b"]=");
                if readable(a) != 0 {
                    p.x(ld(a, 8));
                } else {
                    p.s(b"uncommitted");
                }
                if end.is_null() {
                    break;
                }
            }
        }
        p.s(b"\n").write2();
    }
    if let Some(sd) = getenv(c"OCERZ_STRDUMP") {
        let a = strtoull0(sd);
        let mut p = SigBuf::<640>::new();
        p.s(b"  strdump@").x(a).s(b"=");
        for i in 0..200 {
            if p.n >= 250 {
                break;
            }
            let b = ld(a + i, 1) as u8;
            p.s(&[if (32..127).contains(&b) { b } else { b'.' }]);
        }
        p.s(b"\n").write2();
    }
    let sp = c.gpr[RSP as usize];
    let mut frames = [0u64; 14];
    let mut shown = 0;
    let mut p = SigBuf::<640>::new();
    p.s(b"  bt:");
    let mut a = sp;
    while a < sp + 0x400 && shown < 14 {
        if readable(a) == 0 {
            break;
        }
        let v = ld(a, 8);
        if (0x7ff8_0200_0000..0x7ff8_1800_0000).contains(&v) {
            p.s(b" ").x(v);
            frames[shown] = v;
            shown += 1;
        }
        a += 8;
    }
    p.s(b"\n").write2();
    for &f in &frames[..shown] {
        let mut fb = 0u64;
        // SAFETY: a lookup in the guest's image list.
        let name = unsafe { crate::dyld::dyld_name_for_addr(f, &raw mut fb) };
        if name.is_null() {
            continue;
        }
        let mut p = SigBuf::<640>::new();
        // SAFETY: a NUL-terminated image name.
        p.s(b"    frame ")
            .x(f)
            .s(b" ")
            .s(unsafe { cbytes(name, b"") })
            .s(b"+")
            .x(f - fb)
            .s(b"\n")
            .write2();
    }
    if G_CRASH_STACK.load(Relaxed) != 0 {
        let mut p = SigBuf::<640>::new();
        p.s(b"  regs2:");
        for (n, r) in [
            (&b"r9"[..], R9),
            (b"r10", R10),
            (b"r11", R11),
            (b"r12", R12),
            (b"r13", R13),
            (b"r14", R14),
            (b"r15", R15),
            (b"rsp", RSP),
        ] {
            p.s(b" ").s(n).s(b"=").x(c.gpr[r as usize]);
        }
        p.s(b"\n").write2();
        let rbp = c.gpr[RBP as usize];
        for row in 0..14u64 {
            let base = rbp.wrapping_sub(0x80).wrapping_add(row * 0x10);
            let mut p = SigBuf::<640>::new();
            p.s(b"  [rbp").s(if base >= rbp { b"+" } else { b"-" });
            p.x(base.abs_diff(rbp)).s(b"]:");
            for col in 0..2 {
                p.s(b" ").x(ld(base + col * 8, 8));
            }
            p.s(b"\n").write2();
        }
        let a = c.gpr[R14 as usize];
        if a >= 0x1_0000_0000 {
            for row in 0..8u64 {
                let mut p = SigBuf::<640>::new();
                p.s(b"  *r14+").x(row * 0x20).s(b":");
                for col in 0..4 {
                    p.s(b" ").x(ld(a + (row * 4 + col) * 8, 8));
                }
                p.s(b"\n").write2();
            }
        }
    }
}

/// Seconds since `since`, or 0 when it is 0.
fn blocked_s(now: u64, since: u64) -> f64 {
    if since != 0 { (now - since) as f64 / 1e9 } else { 0.0 }
}

/// Whether a word looks like a code address (the dumps' stack scans).
fn codey(v: u64) -> bool {
    (0x6fff_0000_0000..0x7ffc_0000_0000).contains(&v) || (0x1_0000_0000..0x2_0000_0000).contains(&v)
}

/// C `OCERZ_CALL_SENTINEL` (src/vm.c:378): the return address a guest call starts with when no page at
/// 0x500000000 could be had.
pub const CALL_SENTINEL: u64 = 0x0000_0000_dead_ca11;

/// C `OCERZ_ATTACH_GS` (src/vm.c:4419).
const ATTACH_GS: u64 = 0xe0;

/// `strtoull(s, NULL, 0)` of an optional variable.
fn env_u64(name: &core::ffi::CStr) -> Option<u64> {
    getenv(name).map(strtoull0)
}

/// Port of C `ocerz_vm_call_sentinel` (src/vm.c:4060).
pub fn vm_call_sentinel() -> u64 {
    static S: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let s = *S.get_or_init(call_sentinel_init);
    G_CALL_SENTINEL.store(s, Relaxed);
    s
}

/// OCERZ_ICAP and OCERZ_PROFILE, read once.
fn icap_prof() -> (u64, u64) {
    static V: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        (
            env_u64(c"OCERZ_ICAP").unwrap_or(0),
            env_u64(c"OCERZ_PROFILE").unwrap_or(0),
        )
    })
}

/// OCERZ_RIPLOG's addresses, read once.
fn riptraps() -> &'static [u64] {
    static V: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let mut v = Vec::new();
        if let Some(rs) = getenv(c"OCERZ_RIPLOG") {
            let mut p = rs.as_ptr();
            // SAFETY: strtoull(3) walking a NUL-terminated string.
            unsafe {
                while *p != 0 && v.len() < 16 {
                    let mut end: *mut c_char = core::ptr::null_mut();
                    v.push(libc::strtoull(p, &raw mut end, 0));
                    p = end;
                    while *p == b',' as c_char || *p == b' ' as c_char {
                        p = p.add(1);
                    }
                }
            }
        }
        v
    })
}

/// OCERZ_TRACE_MAIN_LO/HI, read once.
fn mtrace_range() -> (u64, u64) {
    static V: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    *V.get_or_init(
        || match (env_u64(c"OCERZ_TRACE_MAIN_LO"), env_u64(c"OCERZ_TRACE_MAIN_HI")) {
            (Some(lo), Some(hi)) => (lo, hi),
            _ => (0, 0),
        },
    )
}

/// The diagnostic traps of a guest call's loop, run before each step; whether OCERZ_TRACE_MAIN wants the step
/// interpreted.
fn call_diag(vm: &Vm, local: &Cpu, func: u64, prof: u64, prof_next: &mut u64, icap: u64) -> bool {
    static RIPTRAP_HIT: [AtomicU32; 16] = [const { AtomicU32::new(0) }; 16];
    let exc = EXC_TRAP.load(Relaxed);
    if exc != 0 && local.rip == exc {
        exc_report(local);
    }
    let arg = ARG_TRAP.load(Relaxed);
    if arg != 0 && local.rip == arg {
        arg_trap_report(local);
    }
    let sel = OCERZ_SEL_TRAP.load(Relaxed);
    if sel != 0 && local.rip == sel {
        sel_trap_report(local);
    }
    let ctx = OCERZ_CTX_TRAP.load(Relaxed);
    if ctx != 0 && local.rip == ctx {
        ctx_trap_report(local);
    }
    let bt_lo = BT_LO.load(Relaxed);
    if bt_lo != 0 && local.rip >= bt_lo && local.rip < BT_HI.load(Relaxed) {
        bt_report(local);
    }
    if prof != 0 && vm.insn_count >= *prof_next {
        *prof_next = vm.insn_count + prof;
        diag!("ocerz: PROFILE icount={} rip={}\n", vm.insn_count, Hx(local.rip));
    }
    for (t, &r) in riptraps().iter().enumerate() {
        if local.rip == r && RIPTRAP_HIT[t].load(Relaxed) < 40 {
            let hit = RIPTRAP_HIT[t].fetch_add(1, Relaxed) + 1;
            diag!(
                "ocerz: RIPLOG hit {} (#{}) icount={} rdi={} rsi={} rdx={} rbx={} r14={}\n",
                Hx(r),
                hit,
                vm.insn_count,
                Hx(local.gpr[RDI as usize]),
                Hx(local.gpr[RSI as usize]),
                Hx(local.gpr[RDX as usize]),
                Hx(local.gpr[RBX as usize]),
                Hx(local.gpr[R14 as usize])
            );
        }
    }
    if icap != 0 && vm.insn_count > icap {
        crate::cpu::cpu_dump(local);
        let mut fp = local.gpr[RBP as usize];
        let mut s = String::from("ocerz: rbp-chain:");
        for _ in 0..200 {
            if fp < 0x3_0000_0000 {
                break;
            }
            s.push_str(&format!(" {}", Hx(ld(fp + 8, 8))));
            let nf = ld(fp, 8);
            if nf <= fp {
                break;
            }
            fp = nf;
        }
        diag!("{}\n", s);
        diag!("ocerz: ICAP hit at {} instructions, func={}\n", vm.insn_count, Hx(func));
        // SAFETY: _exit(2).
        unsafe { libc::_exit(126) };
    }
    let (mlo, mhi) = mtrace_range();
    if mlo != 0 && local.rip >= mlo && local.rip < mhi {
        let g = |r: u32| Hx(local.gpr[r as usize]);
        diag!(
            "MT {} rax={} rdi={} rsi={} rsp={} [rsp]={} rbx={} rbp={} r12={} r13={} r14={} r15={}\n",
            Hx(local.rip),
            g(RAX),
            g(RDI),
            g(RSI),
            g(RSP),
            Hx(ld(local.gpr[RSP as usize], 8)),
            g(RBX),
            g(RBP),
            g(R12),
            g(R13),
            g(R14),
            g(R15)
        );
        return true;
    }
    false
}

/// The report of a guest call that ended in a fatal step: the frames, the cpu, and the end of the process unless
/// initializers are tolerated (OCERZ_INITTOL), where the call is abandoned.
fn call_fatal(vm: &Vm, local: &Cpu, func: u64) {
    static FORCETOL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if INIT_TOLERANT.load(Relaxed) != 0 || *FORCETOL.get_or_init(|| getenv(c"OCERZ_INITTOL").is_some()) {
        diag!(
            "ocerz: init-skip: initializer {} faulted at rip={} (skipped, process continues)\n",
            Hx(func),
            Hx(local.rip)
        );
        return;
    }
    let mut frames = Vec::new();
    let mut s = format!("ocerz: initabort-bt rip={}", Hx(local.rip));
    let mut fp = local.gpr[RBP as usize];
    for _ in 0..24 {
        if fp < 0x10000 {
            break;
        }
        let ra = if readable(fp + 8) != 0 { ld(fp + 8, 8) } else { 0 };
        s.push_str(&format!(" {}", Hx(ra)));
        frames.push(ra);
        let nf = if readable(fp) != 0 { ld(fp, 8) } else { 0 };
        if nf <= fp {
            break;
        }
        fp = nf;
    }
    diag!("{}\n", s);
    let name_at = |a: u64| {
        let mut b = 0u64;
        // SAFETY: a lookup in the guest's image list; the name is NUL-terminated.
        let n = unsafe { crate::dyld::dyld_name_for_addr(a, &raw mut b) };
        // SAFETY: not null, and an image's own symbol name.
        (!n.is_null()).then(|| (String::from_utf8_lossy(unsafe { cbytes(n, b"") }).into_owned(), b))
    };
    if let Some((n, b)) = name_at(local.rip) {
        diag!("    frame {} {}+{}\n", Hx(local.rip), n, Hx(local.rip - b));
    }
    for &f in &frames {
        if let Some((n, b)) = name_at(f) {
            diag!("    frame {} {}+{}\n", Hx(f), n, Hx(f - b));
        }
    }
    crate::cpu::cpu_dump(local);
    peek_dump("fatal");
    ocerz_fatal!(
        "initializer call to {} aborted after {} instructions\n",
        Hx(func),
        vm.insn_count
    );
    // SAFETY: _exit(2).
    unsafe { libc::_exit(125) };
}

/// Port of C `ocerz_vm_call` (src/vm.c:4395): a guest call with up to six integer arguments; its rax.
///
/// # Safety
///
/// As `vm_call_core`; `args` valid for `nargs` reads.
pub unsafe fn vm_call(vm: *mut Vm, func: u64, args: *const u64, nargs: i32, stack_top: u64) -> u64 {
    // SAFETY: a zeroed call record is valid; per the contract.
    unsafe {
        let mut call: GuestCall = core::mem::zeroed();
        for i in 0..nargs.clamp(0, 6) as usize {
            call.gpr[i] = *args.add(i);
        }
        call.nstack = 0;
        vm_call_core(vm, func, &raw mut call, nargs, 0, stack_top, None, 0);
        call.rax
    }
}

/// OCERZ_TRACE_LO/HI's trace lines for one step.
fn trace_step(cpu: &Cpu) {
    static PEEK: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let peek = *PEEK.get_or_init(|| {
        // SAFETY: strtol(3) of a NUL-terminated string.
        getenv(c"OCERZ_TRACE_PEEK").map_or(-1, |e| unsafe { libc::strtol(e.as_ptr(), core::ptr::null_mut(), 0) }
            as i64)
    });
    let g = |r: u32| cpu.gpr[r as usize];
    if peek >= 0 {
        let (r13, rbp, rsp) = (g(R13), g(RBP), g(RSP));
        let p = peek as u64;
        diag!(
            "WP [rsp]={} [rsp+8]={} [rsp+16]={} r13[{}]={} r13[{}]={} [rbp+8]={} rbx={}\n",
            Hx(ld_or0(rsp)),
            Hx(ld_or0(rsp + 8)),
            Hx(ld_or0(rsp + 16)),
            Hx(p),
            Hx(ld_or0(r13.wrapping_add(p))),
            Hx(p + 8),
            Hx(ld_or0(r13.wrapping_add(p) + 8)),
            Hx(ld_or0(rbp + 8)),
            Hx(g(RBX))
        );
    }
    diag!(
        "WT {} rax={} rcx={} rdi={} rsi={} r8={} r12={} rsp={} rbp={} r13={} r15={}\n",
        Hx(cpu.rip),
        Hx(g(RAX)),
        Hx(g(RCX)),
        Hx(g(RDI)),
        Hx(g(RSI)),
        Hx(g(R8)),
        Hx(g(R12)),
        Hx(g(RSP)),
        Hx(g(RBP)),
        Hx(g(R13)),
        Hx(g(R15))
    );
}

/// The report of a guest thread that ended in a fatal step.
fn run_fatal(vm: &Vm, cpu: &Cpu) {
    crate::cpu::cpu_dump(cpu);
    let mut fp = cpu.gpr[RBP as usize];
    let mut s = String::from("ocerz: rbp-chain:");
    for _ in 0..40 {
        if fp < 0x3_0000_0000 {
            break;
        }
        s.push_str(&format!(" {}", Hx(ld(fp + 8, 8))));
        let nf = ld(fp, 8);
        if nf <= fp {
            break;
        }
        fp = nf;
    }
    diag!("{}\n", s);
    vm_fatal_where(cpu);
    diag!("ocerz: {} instructions executed\n", vm.insn_count);
}

/// Port of C `vm_run_cpu` (src/vm.c:4845).
///
/// # Safety
///
/// As `vm_run_cpu`.
#[allow(clippy::too_many_lines)]
unsafe fn vm_run_cpu_inner(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static TRACE: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    let (trace_lo, trace_hi) = *TRACE.get_or_init(|| {
        (
            env_u64(c"OCERZ_TRACE_LO").unwrap_or(0),
            env_u64(c"OCERZ_TRACE_HI").unwrap_or(0),
        )
    });
    let mut jb = RecoverBuf::default();
    let prev_cpu = G_CUR_CPU.get();
    let prev_recover = G_SIG_RECOVER.get();
    G_SIG_RECOVER.set(&raw mut jb);
    // SAFETY: per the contract.
    unsafe {
        cpu_register(cpu);
        libc::pthread_threadid_np(0, &raw mut (*cpu).host_tid);
        (*cpu).cur_sys_class = -1;
    }
    host_sigmask_clear("run_cpu");
    let outer_loops = T_GUEST_LOOPS.get();
    T_GUEST_LOOPS.set(outer_loops + 1);
    let jmark = crate::jit::jit_thread_mark();
    let mut jumped: i64 = 0;
    let mut fatal = false;
    loop {
        let mut esc_r = match jumped {
            0 => 0,
            2 => T_JIT_ESCAPE_R.get(),
            _ => {
                if env_set!(c"OCERZ_CPUREG_LOG") {
                    static RECOV: AtomicU32 = AtomicU32::new(0);
                    diag!(
                        "ocerz: CPUREG recovery #{} (old code would leak a dangling entry here)\n",
                        RECOV.fetch_add(1, Relaxed) + 1
                    );
                }
                0
            }
        };
        T_JIT_ESCAPE_R.set(0);
        crate::jit::jit_thread_restore(jmark);
        G_CUR_CPU.set(cpu);
        // SAFETY: per the contract.
        unsafe {
            let c = &mut *cpu;
            c.host_pthread = libc::pthread_self() as *mut c_void;
            c.host_tsd = host_tsd_self();
            c.host_kport = libc::pthread_mach_thread_np(libc::pthread_self());
            c.bridge_depth = crate::bridge::bridge_depth_ptr();
            c.jit_lock_depth = crate::jit::jit_lock_depth_ptr();
            crate::cpu::apply_mxcsr_round(c.mxcsr);
        }
        let fatal_ref = &mut fatal;
        // SAFETY: the loop's frames hold nothing that needs dropping at a point a fault may jump from; the state it
        // shares with this frame is reached through `cpu` and `vm`, which outlive the loop.
        jumped = unsafe {
            crate::recover::with_recovery(&raw mut jb, || {
                let c = &mut *cpu;
                let vmr = &mut *vm;
                let step_r = |r: i32, fatal: &mut bool| -> bool {
                    if r == crate::interp::STEP_EXIT as i32 {
                        return true;
                    }
                    if r == crate::interp::STEP_FATAL as i32 {
                        *fatal = true;
                        return true;
                    }
                    false
                };
                while vmr.exited == 0 && c.terminated == 0 && c.interrupt == 0 {
                    vm_suspend_point(cpu);
                    if c.sig_stop_n != 0 {
                        crate::jit::jit_signal_unstop(vm, cpu);
                    }
                    // Between two steps the guest state is all in cpu, so a pending signal is delivered here, not
                    // only after a system call.
                    if esc_r == 0
                        && c.interp_once == 0
                        && crate::m32::M32_ACTIVE.load(Relaxed) == 0
                        && G_NO_SIGNAL_STOP.load(Relaxed) == 0
                        && (atomic_u64(&raw mut c.sig_pending).load(Relaxed) & !c.sig_mask != 0
                            || ocerz_peek_pending_async_sig() != 0)
                    {
                        crate::syscall::guest_deliver_pending(vm, cpu);
                    }
                    riphist_push(c.rip);
                    let exc = EXC_TRAP.load(Relaxed);
                    if exc != 0 && c.rip == exc {
                        exc_report(c);
                    }
                    let arg = ARG_TRAP.load(Relaxed);
                    if arg != 0 && c.rip == arg {
                        arg_trap_report(c);
                    }
                    let sel = OCERZ_SEL_TRAP.load(Relaxed);
                    if sel != 0 && c.rip == sel {
                        sel_trap_report(c);
                    }
                    let ctx = OCERZ_CTX_TRAP.load(Relaxed);
                    if ctx != 0 && c.rip == ctx {
                        ctx_trap_report(c);
                    }
                    let bt_lo = BT_LO.load(Relaxed);
                    if bt_lo != 0 && c.rip >= bt_lo && c.rip < BT_HI.load(Relaxed) {
                        bt_report(c);
                    }
                    if trace_lo != 0 && c.rip >= trace_lo && c.rip < trace_hi {
                        trace_step(c);
                        let r = crate::interp::interp_step(vm, cpu);
                        if step_r(r, fatal_ref) {
                            break;
                        }
                        continue;
                    }
                    let r = if let Some(run) = ENGINE_RUN.read() {
                        run(vm, cpu)
                    } else if esc_r != 0 {
                        let r = esc_r;
                        esc_r = 0;
                        if r == EUNSUP {
                            crate::interp::interp_step(vm, cpu)
                        } else {
                            r
                        }
                    } else if c.interp_once != 0 {
                        c.interp_once = 0;
                        crate::interp::interp_step(vm, cpu)
                    } else if vmr.jit_enabled != 0 && {
                        if vmr.jit.is_null() {
                            vmr.jit = crate::jit::jit_create(vm);
                        }
                        !vmr.jit.is_null()
                    } {
                        let r = crate::jit::jit_step(vm, cpu);
                        if r == EUNSUP {
                            crate::interp::interp_step(vm, cpu)
                        } else {
                            r
                        }
                    } else {
                        crate::interp::interp_step(vm, cpu)
                    };
                    if step_r(r, fatal_ref) {
                        break;
                    }
                }
                0
            })
        };
        if jumped == 0 {
            break;
        }
    }
    // SAFETY: per the contract.
    unsafe {
        if fatal {
            run_fatal(&*vm, &*cpu);
            if (*cpu).mode32 != 0 {
                libc::exit(125);
            }
            T_GUEST_LOOPS.set(outer_loops);
            G_SIG_RECOVER.set(prev_recover);
            G_CUR_CPU.set(prev_cpu);
            cpu_unregister(cpu);
            return 125;
        }
        if (*cpu).sig_stop_n != 0 {
            crate::jit::jit_signal_unstop(vm, cpu);
        }
        T_GUEST_LOOPS.set(outer_loops);
        G_SIG_RECOVER.set(prev_recover);
        G_CUR_CPU.set(prev_cpu);
        cpu_unregister(cpu);
        (*vm).exit_code
    }
}

unsafe extern "C" {
    fn _dyld_get_image_vmaddr_slide(index: u32) -> isize;
    fn pthread_setcancelstate(state: i32, oldstate: *mut i32) -> i32;
}
