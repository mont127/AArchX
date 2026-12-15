//! The master run loop and crash containment.
//!
//! ---- suspending a guest thread ----
//! JavaScriptCore's garbage collector suspends each mutator, reads its
//! registers with thread_get_state and scans its stack.  Handed to the host
//! kernel, thread_suspend froze the ocerz thread wherever it happened to be:
//! Safari's main thread stopped inside the translator holding jit_lock and
//! every other cpu, the collector included, then blocked on that lock for good
//! - and an x86 thread_get_state on an arm64 thread fails outright anyway.  So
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
//! OCERZ_GUESTPROF=<usec> starts a sampler thread with the first registered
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
use crate::jit::Jit;
use crate::loader::Image;
use core::sync::atomic::Ordering::{Acquire, Relaxed, Release, SeqCst};
use crate::util::{getenv, locked, mutex_lock, mutex_unlock};
use crate::util::{atomic_i32, atomic_ptr, atomic_u64, cond_wait_ns};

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

// TODO(port): C macro OCERZ_CALL_SENTINEL = 0x00000000deadca11ull (src/vm.c:378)

// TODO(port): C function-like macro `ENV_SET` at src/vm.c:379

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
static G_BTRACE_ON: AtomicI32 = AtomicI32::new(0);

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
            diag!("ocerz: CPUREG dup #{} cpu={:p} (would have dangled)\n", DUPS.fetch_add(1, Relaxed) + 1, cpu);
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
        top[at] = GpTop { key: keys[i], cnt: cnts[i] };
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
            crate::jit::jit_prof_stats(G_GP_VM.load(Relaxed), &raw mut tr, &raw mut live, &raw mut ret, &raw mut flip)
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
            let best = (i..agg.len()).fold(i, |b, k| if agg[k].jit + agg[k].rt > agg[b].jit + agg[b].rt { k } else { b });
            agg.swap(i, best);
            let name = agg[i].img.clone().unwrap_or_else(|| format!("?{}", Hx(agg[i].lo << 24)));
            diag!("ocerz: GUESTPROF[{}]   image {:5.1}% jit {:5.1}% rt {}\n", pid, pct(agg[i].jit), pct(agg[i].rt), name);
        }
    }
    let mut host = [GpTop::default(); 64];
    let hn = gp_top(gh_key, gh_cnt, &mut host);
    let mut agg: Vec<(*const c_void, String, u64)> = Vec::new();
    for h in &host[..hn] {
        let mut di: libc::Dl_info = unsafe { core::mem::zeroed() };
        let (mut sym, mut name) = (core::ptr::null::<c_void>(), "?".to_string());
        // SAFETY: dladdr(3) of an address into a live record.
        if unsafe { libc::dladdr(h.key as *const c_void, &raw mut di) } != 0 && !di.dli_sname.is_null() {
            sym = di.dli_saddr.cast_const();
            // SAFETY: dladdr's symbol names are NUL-terminated and static.
            name = unsafe { core::ffi::CStr::from_ptr(di.dli_sname) }.to_string_lossy().into_owned();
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
            diag!("ocerz: GUESTPROF[{}]   interp {:5.1}% syscall {}\n", pid, pct(u64::from(t.cnt)), Hx(f >> 32));
            continue;
        }
        let imm = if f >> 48 & 1 != 0 { format!(" {}", Hx(f >> 40 & 0xff)) } else { String::new() };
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
            let k = if go_key[i] >> 41 & 1 != 0 { 0xfffff } else { opkey(go_key[i]) };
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
            let Some(best) = best.filter(|&b| oc[b] != 0) else { break };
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
                if k == 0xfffff { "(block entry)".to_string() } else { op_name_str((k & 0xffff) as u32) },
                if k == 0xfffff { "" } else { PLACE[(k >> 16 & 3) as usize] },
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
    let period = getenv(c"OCERZ_GUESTPROF_PERIOD").map_or(10, strtoul0).wrapping_mul(1_000_000_000);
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
            let Some((cpu_us, running)) = thread_cpu_us(port) else { continue };
            let mut slot = (port.wrapping_mul(2_654_435_761) & 255) as usize;
            while seen[slot].port != 0 && seen[slot].port != port {
                slot = (slot + 1) & 255;
            }
            let prev = if seen[slot].port != 0 { seen[slot].cpu_us } else { cpu_us };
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
            if unsafe { mach2::thread_act::thread_suspend(port) } != libc::KERN_SUCCESS {
                continue;
            }
            let pc = thread_pc(port);
            // SAFETY: the registry lock keeps the cpu alive.
            let (grip, sop) = unsafe { ((*cpus[i]).rip, (*cpus[i]).slow_op) };
            // SAFETY: resuming the thread suspended above.
            unsafe { mach2::thread_act::thread_resume(port) };
            let Some(pc) = pc else { continue };
            let pc = pc as *const c_void;
            let mut fi = crate::jit::JitFaultInfo::default();
            G_GP_SAMPLES.fetch_add(u64::from(w), Relaxed);
            // SAFETY: lookups in the VM's code arena.
            if unsafe { crate::jit::jit_pc_in_arena(vm, pc) != 0 && crate::jit::jit_fault_info(vm, pc, &raw mut fi) != 0 } {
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
    let log = getenv(c"OCERZ_TIER_LOG").map_or(0, |l| unsafe { libc::atoi(l.as_ptr()) });
    let (mut said_at, mut said_groups, mut rounds, mut empty, mut outside, mut idle) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    if let Some(dv) = getenv(c"OCERZ_TIER_DELAY") {
        // SAFETY: sleep(3).
        unsafe { libc::sleep(strtoul0(dv) as u32) };
    }
    // Or held back until a file appears: a measured before and after.
    if let Some(fv) = getenv(c"OCERZ_TIER_START_FILE") {
        // SAFETY: access(2) of a NUL-terminated path; usleep(3).
        while unsafe { libc::access(fv.as_ptr(), libc::F_OK) } != 0 {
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
                seen[slot] = Seen { port, cpu_us: 0, round: 0, busy: 1, out: 0 };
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
        || unsafe { (*vm).jit_enabled } == 0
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
    if crate::cpu::gs_is_teb_band(c.gs_base) != 0 { c.unix_gs_base } else { c.gs_base }
}

/// Port of C `ocerz_vm_guest_tsd_for_host` (src/vm.c:1080): the guest TSD of the thread whose host TSD is given.
pub fn vm_guest_tsd_for_host(host_tsd: u64) -> u64 {
    if host_tsd == 0 {
        return 0;
    }
    let cur = G_CUR_CPU.get();
    // SAFETY: the current cpu belongs to this thread.
    if !cur.is_null() && unsafe { (*cur).host_tsd } == host_tsd {
        return cpu_guest_tsd(unsafe { &*cur });
    }
    let _g = locked(&G_CPUS_LOCK);
    // SAFETY: under G_CPUS_LOCK.
    let cpus = unsafe { &*G_CPUS.get() };
    cpus[..G_CPUS_N.load(Relaxed) as usize]
        .iter()
        .find(|&&c| unsafe { (*c).host_tsd } == host_tsd)
        .map_or(0, |&c| cpu_guest_tsd(unsafe { &*c }))
}

/// Port of C `cpu_by_kport_locked` (src/vm.c:1095).  The caller holds G_CPUS_LOCK.
fn cpu_by_kport_locked(port: u32) -> *mut Cpu {
    // SAFETY: the caller holds G_CPUS_LOCK.
    let cpus = unsafe { &*G_CPUS.get() };
    cpus[..G_CPUS_N.load(Relaxed) as usize]
        .iter()
        .copied()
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
            if !ok && mach2::thread_act::thread_suspend((*t).host_kport) == libc::KERN_SUCCESS {
                (*t).susp_have_gpr = 0;
                if atomic_i32(&raw mut (*t).susp_parked).load(Acquire) != 0 {
                    mach2::thread_act::thread_resume((*t).host_kport);
                    ok = true;
                } else if susp_stop_is_safe(t) {
                    (*t).susp_host = 1;
                    ok = true;
                } else {
                    (*t).susp_have_gpr = 0;
                    mach2::thread_act::thread_resume((*t).host_kport);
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
                mach2::thread_act::thread_resume((*t).host_kport);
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
        mach2::thread_act::thread_get_state(port, mach2::thread_status::ARM_THREAD_STATE64, (&raw mut hs).cast(), &raw mut n)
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
        let kr = unsafe { mach2::thread_act::thread_suspend(port) };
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
            mach2::thread_act::thread_resume(port);
            let ts = libc::timespec { tv_sec: 0, tv_nsec: 100_000 };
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
    unsafe { mach2::thread_act::thread_resume(port) }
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
        let src = if (*t).susp_have_gpr != 0 { &(*t).susp_gpr } else { &(*t).gpr };
        core::ptr::copy_nonoverlapping(src.as_ptr(), gpr, 16);
        *rip = (*t).rip;
        *rflags = (*t).rflags;
    }
    0
}

/// Port of C `ras_clear` (src/vm.c:1325).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ras_clear(cpu: *mut Cpu) {
    todo!("port ras_clear")
}

/// Port of C `ras_clear_if` (src/vm.c:1333).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ras_clear_if(
    cpu: *mut Cpu,
    stale: Option<unsafe extern "C" fn(*const c_void, *mut c_void) -> i32>,
    arg: *mut c_void,
) {
    todo!("port ras_clear_if")
}

/// Port of C `ocerz_vm_purge_jit_ras_if` (src/vm.c:1341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_purge_jit_ras_if(
    vm: *mut Vm,
    stale: Option<unsafe extern "C" fn(*const c_void, *mut c_void) -> i32>,
    arg: *mut c_void,
) {
    todo!("port ocerz_vm_purge_jit_ras_if")
}

/// Port of C `ocerz_vm_purge_jit_refs` (src/vm.c:1354).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_purge_jit_refs(vm: *mut Vm) {
    todo!("port ocerz_vm_purge_jit_refs")
}

/// Port of C `ocerz_vm_purge_jit_ras` (src/vm.c:1367).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_purge_jit_ras(vm: *mut Vm) {
    todo!("port ocerz_vm_purge_jit_ras")
}

thread_local! {
    /// C `static __thread volatile uint32_t g_pending_async_mask` (src/vm.c:1381).
    static G_PENDING_ASYNC_MASK: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// Port of C `ocerz_peek_pending_async_sig` (src/vm.c:1383).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_peek_pending_async_sig() -> u32 {
    todo!("port ocerz_peek_pending_async_sig")
}

/// Port of C `ocerz_take_pending_async_sig` (src/vm.c:1388).
pub fn take_pending_async_sig() -> u32 {
    todo!("port ocerz_take_pending_async_sig")
}

/// Port of C `ocerz_take_pending_async_sig_mask` (src/vm.c:1393).
pub fn take_pending_async_sig_mask(accept: u32) -> u32 {
    todo!("port ocerz_take_pending_async_sig_mask")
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

/// C `OCERZ_UC_RESET_ALT_STACK` (src/vm.c:1415).
const UC_RESET_ALT_STACK: u64 = 0x80000000u64;

/// Port of C `callback_recovered` (src/vm.c:1423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn callback_recovered(frame: *const c_void) {
    todo!("port callback_recovered")
}

/// Port of C `ocerz_vm_jit_escape` (src/vm.c:1434).
pub fn vm_jit_escape(r: i32) {
    todo!("port ocerz_vm_jit_escape")
}

/// C `OCERZ_SIG_MAX_REPEAT` (src/vm.c:1441).
const SIG_MAX_REPEAT: u64 = 16u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/vm.c:1444:38)` (vm.c:1444).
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

/// C `struct (unnamed at /Users/maitr/AArchX/src/vm.c:1444:17)` (vm.c:1444).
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
    /// C `static __thread struct (unnamed struct at /Users/maitr/AArchX/src/vm.c:1444:17) g_recov_ring` (src/vm.c:1444).
    static G_RECOV_RING: core::cell::RefCell<GRecovRingT> = const { core::cell::RefCell::new(unsafe { core::mem::zeroed() }) };
}

// TODO(port): initializer at src/vm.c:1445
/// C `static const char *const[8] g_recov_names` (src/vm.c:1445).
static G_RECOV_NAMES: crate::util::RacyCell<[*const c_char; 8]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_recov_note` (src/vm.c:1446).
pub fn recov_note(kind: i32, rip: u64) {
    todo!("port ocerz_recov_note")
}

/// Port of C `ocerz_recov_dump` (src/vm.c:1453).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn recov_dump(f: *mut libc::FILE) {
    todo!("port ocerz_recov_dump")
}

thread_local! {
    /// C `static __thread uint64_t[32] g_riphist` (src/vm.c:1464).
    static G_RIPHIST: core::cell::RefCell<[u64; 32]> = const { core::cell::RefCell::new(unsafe { core::mem::zeroed() }) };
}

thread_local! {
    /// C `static __thread unsigned int g_riphist_n` (src/vm.c:1465).
    static G_RIPHIST_N: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// C `static int g_crash_stack` (src/vm.c:1466).
static G_CRASH_STACK: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/vm.c:1483
/// C `static int g_fork_keepjit` (src/vm.c:1483).
static G_FORK_KEEPJIT: AtomicI32 = AtomicI32::new(0);

/// Port of C `fork_keepjit_default` (src/vm.c:1485).
fn fork_keepjit_default() -> i32 {
    todo!("port fork_keepjit_default")
}

/// Port of C `ocerz_vm_atfork_prepare` (src/vm.c:1492).
pub fn vm_atfork_prepare() {
    todo!("port ocerz_vm_atfork_prepare")
}

/// Port of C `ocerz_vm_atfork_parent` (src/vm.c:1510).
pub fn vm_atfork_parent() {
    todo!("port ocerz_vm_atfork_parent")
}

/// Port of C `ocerz_vm_atfork_child` (src/vm.c:1516).
pub fn vm_atfork_child() {
    todo!("port ocerz_vm_atfork_child")
}

/// Port of C `ocerz_vm_riphist` (src/vm.c:1548).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_riphist(out: *mut u64, max: u32) -> u32 {
    todo!("port ocerz_vm_riphist")
}

/// C `static int g_sigtrace` (src/vm.c:1557).
static G_SIGTRACE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_winefaultlog` (src/vm.c:1558).
static G_WINEFAULTLOG: AtomicI32 = AtomicI32::new(0);

/// C `uint64_t ocerz_watch_addr`.
pub static WATCH_ADDR: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_watch_len`.
pub static WATCH_LEN: AtomicU64 = AtomicU64::new(0);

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

/// Port of C `ctx_trap_report` (src/vm.c:1572).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ctx_trap_report(c: *const Cpu) {
    todo!("port ctx_trap_report")
}

/// C `uint64_t ocerz_bt_lo`.
pub static BT_LO: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_bt_hi`.
pub static BT_HI: AtomicU64 = AtomicU64::new(0);

/// C `static int ocerz_bt_done` (src/vm.c:1596).
static OCERZ_BT_DONE: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_bt_report` (src/vm.c:1598).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bt_report(c: *const Cpu) {
    todo!("port ocerz_bt_report")
}

/// Port of C `exc_dump_cfstr` (src/vm.c:1614).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn exc_dump_cfstr(tag: *const c_char, s: u64) {
    todo!("port exc_dump_cfstr")
}

/// Port of C `ocerz_exc_report` (src/vm.c:1640).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn exc_report(c: *const Cpu) {
    todo!("port ocerz_exc_report")
}

/// C `uint64_t ocerz_arg_trap`.
pub static ARG_TRAP: AtomicU64 = AtomicU64::new(0);

/// Port of C `arg_trap_report` (src/vm.c:1652).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn arg_trap_report(c: *const Cpu) {
    todo!("port arg_trap_report")
}

/// Port of C `sel_trap_report` (src/vm.c:1692).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sel_trap_report(c: *const Cpu) {
    todo!("port sel_trap_report")
}

/// Port of C `ocerz_vm_current_cpu` (src/vm.c:1715).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_current_cpu() -> *mut Cpu {
    todo!("port ocerz_vm_current_cpu")
}

/// Port of C `ocerz_vm_process` (src/vm.c:1720).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_process() -> *mut Vm {
    todo!("port ocerz_vm_process")
}

/// Port of C `ocerz_current_guest_rip` (src/vm.c:1725).
pub fn current_guest_rip() -> u64 {
    todo!("port ocerz_current_guest_rip")
}

/// Port of C `ocerz_current_guest_rsp` (src/vm.c:1730).
pub fn current_guest_rsp() -> u64 {
    todo!("port ocerz_current_guest_rsp")
}

/// Port of C `ocerz_current_guest_gpr` (src/vm.c:1735).
pub fn current_guest_gpr(i: i32) -> u64 {
    todo!("port ocerz_current_guest_gpr")
}

/// Port of C `ocerz_current_dbg_ind_src` (src/vm.c:1739).
pub fn current_dbg_ind_src() -> u64 {
    todo!("port ocerz_current_dbg_ind_src")
}

/// Port of C `ocerz_watch_hit` (src/vm.c:1744).
pub fn watch_hit(gaddr: u64, size: i32, lo: u64, hi: u64) {
    todo!("port ocerz_watch_hit")
}

/// Port of C `hex_into` (src/vm.c:1773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hex_into(p: *mut c_char, v: u64) -> *mut c_char {
    todo!("port hex_into")
}

/// Port of C `str_into` (src/vm.c:1789).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn str_into(p: *mut c_char, s: *const c_char) -> *mut c_char {
    todo!("port str_into")
}

/// Port of C `ocerz_host_sigmask_clear` (src/vm.c:1796).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_sigmask_clear(where_: *const c_char) {
    todo!("port ocerz_host_sigmask_clear")
}

/// C `static int g_async_shared_only` (src/vm.c:1812).
static G_ASYNC_SHARED_ONLY: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_cpu_restore_saved` (src/vm.c:1814).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cpu_restore_saved(cpu: *mut Cpu, saved: *const Cpu) {
    todo!("port ocerz_cpu_restore_saved")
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

/// Port of C `async_sig_handler` (src/vm.c:1863).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn async_sig_handler(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    todo!("port async_sig_handler")
}

/// Port of C `ocerz_vm_mirror_host_signal` (src/vm.c:1895).
pub fn vm_mirror_host_signal(sig: i32, kind: i32) {
    todo!("port ocerz_vm_mirror_host_signal")
}

/// Port of C `host_addr_is_guest_page` (src/vm.c:1934).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_addr_is_guest_page(h: *const c_void) -> i32 {
    todo!("port host_addr_is_guest_page")
}

/// Port of C `ripdump_handler` (src/vm.c:1939).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ripdump_handler(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    todo!("port ripdump_handler")
}

/// Port of C `wild_dump` (src/vm.c:2301).
fn wild_dump() {
    todo!("port wild_dump")
}

// TODO(port): initializer at src/vm.c:2319
/// C `static int g_diag_fd` (src/vm.c:2319).
static G_DIAG_FD: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_diag_init` (src/vm.c:2321).
pub fn diag_init() {
    todo!("port ocerz_diag_init")
}

/// Port of C `diag_stream` (src/vm.c:2329).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn diag_stream() -> *mut libc::FILE {
    todo!("port diag_stream")
}

/// Port of C `abort_report` (src/vm.c:2340).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abort_report(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    todo!("port abort_report")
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

/// Port of C `crash_handler` (src/vm.c:2371).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn crash_handler(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    todo!("port crash_handler")
}

/// Port of C `ocerz_vm_init` (src/vm.c:3661).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_init(vm: *mut Vm) -> i32 {
    todo!("port ocerz_vm_init")
}

/// C `static volatile int g_hostsig_probe_state` (src/vm.c:3673).
static G_HOSTSIG_PROBE_STATE: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t g_hostsig_probe_mask` (src/vm.c:3674).
static G_HOSTSIG_PROBE_MASK: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_hostsig_probe_pend` (src/vm.c:3674).
static G_HOSTSIG_PROBE_PEND: AtomicU32 = AtomicU32::new(0);

/// Port of C `hostsig_probe_handler` (src/vm.c:3676).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hostsig_probe_handler(sig: i32, si: *mut libc::siginfo_t, uc_: *mut c_void) {
    todo!("port hostsig_probe_handler")
}

/// Port of C `hostsig_probe` (src/vm.c:3692).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hostsig_probe(c: *mut Cpu, th: libc::pthread_t) {
    todo!("port hostsig_probe")
}

/// Port of C `threaddump_handler` (src/vm.c:3717).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn threaddump_handler(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    todo!("port threaddump_handler")
}

/// Port of C `portdump_handler` (src/vm.c:3773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn portdump_handler(sig: i32, si: *mut libc::siginfo_t, ctx: *mut c_void) {
    todo!("port portdump_handler")
}

/// Port of C `ocerz_vm_install_handlers` (src/vm.c:3910).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_install_handlers(vm: *mut Vm) {
    todo!("port ocerz_vm_install_handlers")
}

/// Port of C `ocerz_peek_dump` (src/vm.c:4006).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn peek_dump(tag: *const c_char) {
    todo!("port ocerz_peek_dump")
}

/// C `static uint64_t g_call_sentinel` (src/vm.c:4042).
static G_CALL_SENTINEL: AtomicU64 = AtomicU64::new(0);

/// C `static pthread_once_t g_call_sentinel_once` (src/vm.c:4043).
static G_CALL_SENTINEL_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `call_sentinel_init` (src/vm.c:4045).
fn call_sentinel_init() {
    todo!("port call_sentinel_init")
}

/// Port of C `ocerz_vm_call_sentinel` (src/vm.c:4060).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_vm_call_sentinel() -> u64 {
    todo!("port ocerz_vm_call_sentinel")
}

/// Port of C `cpu_copy_for_call` (src/vm.c:4070).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cpu_copy_for_call(dst: *mut Cpu, src: *const Cpu) {
    todo!("port cpu_copy_for_call")
}

/// Port of C `vm_call_core` (src/vm.c:4086).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vm_call_core(
    vm: *mut Vm,
    func: u64,
    call: *mut GuestCall,
    ngpr: i32,
    nxmm: i32,
    stack_top: u64,
    context: *const u64,
    m32_sentinel: u32,
) -> i32 {
    todo!("port vm_call_core")
}

/// Port of C `ocerz_vm_call32` (src/vm.c:4390).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_call32(vm: *mut Vm, func: u32, call: *mut GuestCall, stack_top: u32, sentinel: u32) -> i32 {
    todo!("port ocerz_vm_call32")
}

/// Port of C `ocerz_vm_call` (src/vm.c:4395).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_vm_call(vm: *mut Vm, func: u64, args: *const u64, nargs: i32, stack_top: u64) -> u64 {
    todo!("port ocerz_vm_call")
}

/// Port of C `ocerz_vm_call_abi` (src/vm.c:4405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_call_abi(vm: *mut Vm, func: u64, call: *mut GuestCall, stack_top: u64) -> i32 {
    todo!("port ocerz_vm_call_abi")
}

/// Port of C `ocerz_vm_call_swift_context` (src/vm.c:4410).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_call_swift_context(vm: *mut Vm, func: u64, context: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_vm_call_swift_context")
}

/// C `OCERZ_ATTACH_REGION` (src/vm.c:4417).
const ATTACH_REGION: u64 = 0x200000u64;

/// C `OCERZ_ATTACH_BLOCK` (src/vm.c:4418).
const ATTACH_BLOCK: u64 = 0x1f0000u64;

// TODO(port): C macro OCERZ_ATTACH_GS = 0xe0ull (src/vm.c:4419)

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

/// C `static _Atomic(int) g_attach_key_ok` (src/vm.c:4435).
static G_ATTACH_KEY_OK: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_once_t g_attach_once` (src/vm.c:4436).
static G_ATTACH_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `attach_release` (src/vm.c:4438).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn attach_release(at: *mut AttachedThread) {
    todo!("port attach_release")
}

/// Port of C `attach_thread_exit` (src/vm.c:4466).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn attach_thread_exit(arg: *mut c_void) {
    todo!("port attach_thread_exit")
}

/// Port of C `attach_key_init` (src/vm.c:4472).
fn attach_key_init() {
    todo!("port attach_key_init")
}

/// Port of C `attach_record` (src/vm.c:4478).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn attach_record() -> *mut AttachedThread {
    todo!("port attach_record")
}

/// Port of C `attach_cpu_number` (src/vm.c:4487).
fn attach_cpu_number() -> i32 {
    todo!("port attach_cpu_number")
}

/// Port of C `ocerz_thread_attach` (src/vm.c:4502).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn thread_attach(vm: *mut Vm) -> *mut Cpu {
    todo!("port ocerz_thread_attach")
}

/// C `static uint64_t g_main_stack_lo` (src/vm.c:4587).
static G_MAIN_STACK_LO: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_main_stack_hi` (src/vm.c:4587).
static G_MAIN_STACK_HI: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_vm_set_main_stack` (src/vm.c:4589).
pub fn vm_set_main_stack(lo: u64, hi: u64) {
    todo!("port ocerz_vm_set_main_stack")
}

/// Port of C `ocerz_vm_guest_stack` (src/vm.c:4595).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_guest_stack(vm: *mut Vm, host_pthread: *mut c_void, lo: *mut u64, hi: *mut u64) -> i32 {
    todo!("port ocerz_vm_guest_stack")
}

/// Port of C `ocerz_thread_detach` (src/vm.c:4619).
pub fn thread_detach() {
    todo!("port ocerz_thread_detach")
}

/// Port of C `ocerz_kick_handler` (src/vm.c:4637).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn kick_handler(sig: i32, si: *mut libc::siginfo_t, uc: *mut c_void) {
    todo!("port ocerz_kick_handler")
}

/// Port of C `ocerz_install_kick_handler` (src/vm.c:4643).
fn install_kick_handler() {
    todo!("port ocerz_install_kick_handler")
}

/// Port of C `ocerz_unstick_thread` (src/vm.c:4653).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn unstick_thread(arg: *mut c_void) -> *mut c_void {
    todo!("port ocerz_unstick_thread")
}

/// Port of C `ocerz_unstick_start` (src/vm.c:4759).
pub fn unstick_start() {
    todo!("port ocerz_unstick_start")
}

/// Port of C `ocerz_vm_request_exit` (src/vm.c:4782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_request_exit(vm: *mut Vm, code: i32) {
    todo!("port ocerz_vm_request_exit")
}

/// Port of C `vm_fatal_where` (src/vm.c:4807).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vm_fatal_where(cpu: *const Cpu) {
    todo!("port vm_fatal_where")
}

/// C `int (*)(OcerzVM *, OcerzCPU *) ocerz_engine_run` (a replaceable hook, set once at startup).
pub static ENGINE_RUN: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32>> =
    crate::util::RacyCell::new(None);

/// Port of C `ocerz_vm_run_cpu` (src/vm.c:4836).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_run_cpu(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_vm_run_cpu")
}

/// Port of C `vm_run_cpu` (src/vm.c:4845).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vm_run_cpu_local(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port vm_run_cpu")
}

/// Port of C `ocerz_test_async_stop` (src/vm.c:5000).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn test_async_stop(p: *mut c_void) -> *mut c_void {
    todo!("port ocerz_test_async_stop")
}

/// Port of C `ocerz_test_async_stop_ms` (src/vm.c:5012).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn test_async_stop_ms(p: *mut c_void) -> *mut c_void {
    todo!("port ocerz_test_async_stop_ms")
}

/// Port of C `ocerz_vm_run` (src/vm.c:5029).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vm_run(vm: *mut Vm) -> i32 {
    todo!("port ocerz_vm_run")
}

/// `clock_gettime_nsec_np(CLOCK_UPTIME_RAW)`.
fn uptime_ns() -> u64 {
    // SAFETY: no arguments to get wrong.
    unsafe { crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) }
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
    unsafe { core::ffi::CStr::from_ptr(crate::decode::op_name(op)) }.to_string_lossy().into_owned()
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
