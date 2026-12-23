//! libSystem calls a generic crossing cannot make, answered by ocerz: the
//! variadic file and IPC calls, memory mapping, non-local jumps and processes.
//!
//! ---- variadic calls whose optional argument is fixed ----
//! open, openat, their $NOCANCEL forms, open_dprotected_np,
//! openat_dprotected_np, guarded_open_np and guarded_open_dprotected_np, fcntl and fcntl$NOCANCEL, ioctl, sem_open, shm_open,
//! semctl and ulimit are declared with an ellipsis, but what follows the named
//! arguments is not a list: it is one argument, or two for sem_open, whose
//! presence and type the named arguments decide.  x86-64 passes it in the next
//! integer register, where System V puts any next argument, and Apple's arm64
//! passes every variadic argument in an eight-byte stack slot, so no signature
//! can describe the call.  Each handler reads the optional argument out of the
//! register the guest left it in, and only when the call uses it, then calls the
//! host function from C through its real variadic prototype, so the compiler
//! lays the slot out the way the host's va_arg reads it.  The mode of the open
//! family is read only with O_CREAT, and O_TMPFILE where the SDK defines it,
//! and the host is otherwise passed 0, which is what Apple's own open hands the
//! kernel; sem_open reads its mode and initial value, and shm_open its mode, on
//! the same condition.  semctl reads its union semun, as a pointer for IPC_STAT,
//! IPC_SET, GETALL and SETALL and as the raw word otherwise, and ulimit its new
//! limit for UL_SETFSIZE.
//!
//! fcntl's argument is an int for most commands and a pointer for the ones
//! Apple's libc lists as taking one - the locks, including the open file
//! description ones, F_PREALLOCATE, F_PUNCHHOLE, F_SETSIZE, the advisory reads,
//! F_LOG2PHYS, the F_GETPATH family, the code-signature commands, F_TRANSCODEKEY,
//! F_TRIM_ACTIVE_FILE, F_SPECULATIVE_READ, F_CHECK_LV and F_ATTRIBUTION_TAG -
//! and only a pointer is translated.  The word is handed on as a pointer-sized
//! slot either way: the host reads an int command's argument as the low half of
//! it, which is exactly the int the guest passed, whatever x86 left in the upper
//! half.  ioctl's argument is always a pointer-sized word, as Apple's ioctl
//! reads it, and it is translated when the request encodes a direction, IOC_IN
//! or IOC_OUT, and handed on as it is for an _IO request that carries a value or
//! nothing.
//!
//! A structure a pointer command points at crosses unconverted, so its layout
//! has to be the same on both architectures.  Every one was checked by
//! compiling offsetof and sizeof for x86_64 and arm64 and comparing: struct
//! flock, struct flocktimeout, fstore_t, struct radvisory, struct log2phys,
//! fsignatures_t, fpunchhole_t, ftrimactivefile_t, fspecread_t, fchecklv_t,
//! fattributiontag_t, struct winsize, struct termios, struct semid_ds, struct
//! ipc_perm, union semun, struct ifreq and struct ifconf are byte for byte the
//! same, and the ioctl request numbers, which encode the structure's size, agree.
//! No command is refused for its layout, because none differs.  The ones whose
//! structure carries a pointer of its own, the signature blobs, F_RDADVISEV's
//! ranges and SIOCGIFCONF's buffer, are right only where a guest address is a
//! host address, which is the identity map a position-independent guest runs in.
//! F_RDADVISEV arrived with the macOS 27 SDK, so an older SDK - the one a
//! release runner builds with - gets it defined by its number (116) instead.
//!
//! These handlers raise a bridge frame around the host call, because the host
//! dereferences guest pointers there, and a fault is reported naming the call.
//!
//! ---- memory ----
//! mmap, munmap, mprotect and madvise, and mach_vm_allocate, mach_vm_deallocate
//! and mach_vm_protect with their vm_ spellings, which are the same calls on a
//! 64-bit task, go to the entry points src/syscall.c exports for exactly this.
//! Each is the body the cache-mode syscall or Mach trap runs, so guest memory is
//! handed out of the guest arena and accounted for in 4 KB pages, a mapping or
//! protection change retires the translations made from it, a page the guest
//! makes writable after running code from it is watched the way cache mode
//! watches it, and a fixed mapping at an address outside the arena registers it
//! the same way.  Native mode runs in the identity map, so the address the guest
//! gets back is the host address as well.  What native mode adds is memory the
//! syscall path never meets: the guest's heap is the host's, so a guest that
//! protects a page it got from posix_memalign, or deallocates the thread list
//! task_threads handed it, names a range ocerz does not track, and such a range
//! goes to the host kernel after its translations are dropped.  msync, mlock,
//! munlock, minherit and mincore stay ordinary crossings: the syscall layer's own
//! handling of them is to translate the pointer and forward the call, which in
//! the identity map is the crossing itself.  mach_vm_map and mach_vm_remap, with
//! their vm_ spellings, reach the host kernel once the translations of a fixed
//! target range are dropped.
//!
//! mach_vm_region and vm_region_64 are asked about the guest's own memory, and
//! the host kernel answers about host pages: 16 KB of them, which ocerz cannot
//! always give the protection the guest set on one 4 KB page of four.  Electron
//! protects a page read-only, asks mach_vm_region whether it is, and executes an
//! int3 when the answer is anything else, which killed Discord's renderers in
//! native mode as it once did in cache mode (src/syscall.c).  So after the host
//! answers a basic-info query about the process's own task, the region,
//! protection and maximum protection are taken from ocerz's own map when that
//! map has a region holding the address asked about, or else the first region
//! above it; the host's heap lies between ocerz's mappings in the identity map,
//! and a region of it that comes first keeps the host's answer.  The host's
//! region can start lower than ocerz's and still hold the address, since the
//! kernel merges neighbours of one protection that ocerz keeps apart.
//!
//! ---- non-local jumps ----
//! setjmp and its relatives save and restore machine state, and the host's would
//! save arm64 registers where the guest meant its x86 ones, so they work on the
//! guest's cpu.  The jmp_buf is Apple's x86_64 layout as its libplatform lays it
//! out, confirmed by running the x86_64 routines under Rosetta against a filled
//! buffer and reading their code: rbx at 0, rbp at 8, the caller's rsp at 16,
//! r12 through r15 at 24 to 48, the return rip at 56, MXCSR at 72, the x87
//! control word at 76, the signal mask at 80, sigsetjmp's savemask at 84 and the
//! alternate-stack flags at 88.  rbp, rsp and rip are XORed with the pointer
//! token at gs:0x38, as Apple's are; the thread blocks native mode builds hold
//! zero there, so they are stored as they are.  setjmp and sigsetjmp with a
//! nonzero savemask also save the guest's signal mask and whether it is on its
//! alternate stack, through the same entry points sigprocmask and sigaltstack
//! use, and longjmp and siglongjmp of such a buffer put both back, the second the
//! way _sigunaltstack tells the kernel.  A jump restores the callee-saved
//! registers, rsp and rip, reinitializes the x87 unit and loads the saved control
//! word and MXCSR, which sets the host's rounding mode too, clears the direction
//! flag, and returns the value, 1 in place of 0.  Any signal the restored mask
//! unblocks is delivered on top of the state the jump arrived at.  A jump out of
//! a signal handler is an ordinary jump: the handler runs on the same cpu at the
//! same level as the code it interrupted, and the frame it leaves behind on the
//! guest stack is simply abandoned, as it is natively.
//!
//! A jump may not leave native frames behind.  Guest code a native function
//! called back, a qsort comparator, a dispatch work function or a thread's start
//! routine, runs on the same host thread above that function's frames, and a
//! longjmp from there to a setjmp taken before the call would continue the guest
//! with the native frames still underneath it, holding whatever locks and state
//! they held, and with the callback's own run loop running code it was never
//! handed.  ocerz could only make that safe by unwinding the host side to the
//! crossing the setjmp was taken outside, which would skip the native function's
//! own cleanup exactly as the guest's jump skips its frames, and a native
//! function is not written to be abandoned.  So such a jump is refused by name,
//! naming the native call whose frames it would skip, and stops with 72.  To
//! know, setjmp writes the bridge level it runs at (bridge.h) into the unused
//! tail of the buffer at 104, behind a marker at 96, and a jump compares it with
//! the level it runs at: equal is performed, a level still open further out is
//! the refusal above, and anything else is a jump to a setjmp whose call has
//! returned or that another thread took, refused as well.  A buffer without the
//! marker was filled by something other than these setjmps and is jumped to at
//! the outermost level, where no native frames can be underneath, and refused
//! inside a callback, where they can.
//!
//! ---- processes ----
//! fork and vfork are the fork syscall's body, so ocerz's fork handlers run and
//! the child keeps only the forking thread's cpu and starts without translations,
//! and vfork is a fork, as it is in cache mode.  The JIT never calls them from
//! inside a block (vdylib.h).  A fork inside a callback is performed too, though
//! a translated block's frame may lie underneath the callback on the host stack:
//! the child forgets the JIT without unmapping its code (ocerz_jit_forget) and
//! translates into a fresh arena, so the code that frame returns into is still
//! there, unchanged, and its exits come back to the child's own JIT.  It used to
//! be refused by name, and Qt apps start every QProcess that way from an AppKit
//! callback (ClipGrab running yt-dlp).  OCERZ_FORK_CALLBACK_REFUSE=1 refuses it
//! again.  The
//! child is a working native-mode process: the bridge, the callback bank and the
//! API database are memory it inherits whole, their locks are put back to their
//! initial state, and a thread it creates is given a guest personality the way
//! the parent's were.  Native mode installs ocerz's fork handlers before any guest
//! code runs, so a guest's pthread_atfork handlers, which are host handlers
//! calling back into the guest, run their prepare step before ocerz takes its
//! locks and their child step after ocerz has released them.
//!
//! execve, execv, execvp, execvP, execl, execle and execlp, and posix_spawn and
//! posix_spawnp, start the new program the way the syscalls do in cache mode,
//! through src/syscall.c: the program ocerz runs is ocerz itself, told with
//! -path which image to load and handed the guest's argv whole, `argv[0]`
//! included, and a script is started as its #! line's interpreter under ocerz
//! with the script's path after the interpreter's argument.  Its environment is
//! the guest's with OCERZ_MODE=native added, so the child comes up in native mode
//! too, and that holds for a child given no environment at all.  The execl forms
//! build argv out of their variadic arguments up to the null, execle takes the
//! environment after it, and the search forms walk PATH, or the path they are
//! given, the way Apple's libc does, trying each candidate and going on past the
//! errors it goes on past.  posix_spawn's file actions and attributes are the
//! host's own objects, since posix_spawn_file_actions_init and
//! posix_spawnattr_init are ordinary crossings; the actions are handed to the
//! host's posix_spawn as they are, and of the attributes, as in cache mode, only
//! the public flags, the default and blocked signal sets and the process group
//! are carried over, with the signals ocerz needs delivered taken out of the
//! blocked set.
//!
//! The policy for what the child is comes from cache mode unchanged: every
//! program the guest starts is started under ocerz.  A universal binary runs its
//! x86_64 slice, and a program with no x86_64 slice, arm64-only, is refused by
//! the child ocerz, which cannot read it, with status 65, exactly as a cache-mode
//! guest's is.  system and popen run the command with sh -c, where sh is
//! /bin/sh, as Apple's x86 libc does, so the shell is the x86_64 slice of the
//! system's /bin/sh running under ocerz in native mode, and a program the command
//! names is in turn started under ocerz.  system follows Apple's: SIGINT and
//! SIGQUIT are ignored in the guest's handler table while the command runs and
//! restored to the child's default if the guest had not ignored them, SIGCHLD is
//! blocked, and the status comes from wait4, 127 in the exit status when the
//! shell could not be started.  popen and pclose keep their own list of open
//! streams, each a host FILE over a pipe, or a socket pair for r+, and close
//! every other popen'd stream in the child, as Apple's do.
//!
//! ---- threads ----
//! A thread the guest creates is a host thread whose start routine is a
//! callback into the guest's, and its guest frames run on a stack ocerz makes
//! for it when it first enters guest code.  The host stack the attributes size
//! holds ocerz's own frames and the native frames of every bridged call
//! instead, and the size the guest asked for was chosen for its own frames:
//! Chromium makes one thread with a 16 KB stack, and the translator alone takes
//! 40 KB of host stack to translate a block, so that thread overflowed its
//! guard page the first time it ran a block nobody had translated.  A guest
//! asking for less than 512 KB, the size a secondary thread gets by default,
//! gets 512 KB of host stack; one that hands over stack memory of its own keeps
//! it.
//!
//! pthread_key_create and its siblings keep the guest's values in the guest
//! thread block, where an inlined gs-relative load finds them (the overrides
//! file explains why), and Darwin's reserved keys 10 to 255 live there too,
//! usable without being created, since the Swift runtime uses one that way;
//! pthread_key_init_np records a destructor for one, which runs with the
//! others when the thread ends.  dispatch_main ends the main thread in the real
//! libdispatch, which then drains the main queue from its thread pool.  Here the
//! main thread is the one the process belongs to, so the handler runs the
//! native CFRunLoopRun on it for good instead, which drains the main queue the
//! way an application's main thread does; the asynchronous main of a Swift
//! program ends there, and its exit comes from a job on that queue.  A call from
//! any other thread stops the process, as libdispatch's own check does.
//!
//! ---- 128-bit arithmetic ----
//! compiler-rt's __udivti3, __umodti3, __divti3, __modti3, __udivmodti4,
//! __clzti2 and the __fix conversions to 128-bit integers are what a compiler
//! calls for __int128 division and conversion, and no header declares them.
//! System V passes a 128-bit integer in two registers, low half first, and
//! returns one in RAX and RDX, so each is computed here from the guest's
//! registers.  Dividing by zero raises SIGFPE with FPE_INTDIV, as the real
//! routine's divide instruction does under Rosetta, and a guest with no handler
//! for it dies of it.  A conversion out of range saturates, as compiler-rt's
//! does: to the largest or smallest value by the sign, a NaN by its sign bit,
//! and to zero for an unsigned one below zero.
//!
//! ---- the floating-point environment ----
//! fenv.h's functions read and change the guest's x87 control and status words
//! and its MXCSR, which live in OcerzCPU, and x86 numbers its exception flags
//! and rounding modes differently from arm64, so none of them can be the host's
//! call: a bridged fesetround(FE_DOWNWARD) asked the host for an arm64 mode that
//! does not exist and failed, and the crossing put the host's mode back after it
//! anyway.  The handlers do what x86 libm does, as running it under Rosetta
//! shows: fegetround reads the x87 control word, fesetround sets both rounding
//! fields and hands an unknown mode back as its nonzero answer, feraiseexcept
//! sets inexact along with overflow or underflow the way the arithmetic it
//! performs does, fegetenv fills all sixteen bytes of the x86 fenv_t, and
//! feholdexcept masks every exception after saving.  The flags the guest's
//! arithmetic raised are where the host's arithmetic raised them, in FPSR,
//! since translated SSE and x87 instructions are arm64 floating-point ones, so
//! the handlers read and clear those along with the flags in OcerzCPU, which
//! ldmxcsr and the earlier handlers left there.  Arithmetic in a native call
//! raises them too, as x86 libm's own arithmetic would.  An exception the guest
//! unmasked does not trap.  _FE_DFL_ENV and _FE_DFL_DISABLE_SSE_DENORMS_ENV are
//! var records holding the x86 defaults (src/vdylib.c).

use core::cell::Cell;
use core::ffi::{CStr, c_char, c_int, c_long, c_void};
use core::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use core::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Mutex, PoisonError};

use crate::bridge::{BRIDGE_LIBSYSTEM, BridgeFrame, bridge_lower, bridge_raise};
use crate::cpu::{Cpu, R8, R9, R12, R13, R14, R15, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use crate::interp::{STEP_EXIT, STEP_OK};
use crate::mem::{GUEST_PAGE_SIZE, g2h, ld, ocerz_st};
use crate::types::{Hx, OK};
use crate::util::{cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{diag, env_set};

/// C `OCERZ_JB_MASK`: the offset of the signal mask in the guest's jmp_buf.
pub const JB_MASK: u64 = 80;
/// C `OCERZ_JB_SAVEMASK`.
pub const JB_SAVEMASK: u64 = 84;
/// C `OCERZ_JB_ONSSTACK`.
pub const JB_ONSSTACK: u64 = 88;
/// C `OCERZ_JB_OCERZ_MAGIC`.
pub const JB_OCERZ_MAGIC: u64 = 96;
/// C `OCERZ_JB_OCERZ_LEVEL`.
pub const JB_OCERZ_LEVEL: u64 = 104;
/// C `OCERZ_JB_MAGIC`.
pub const JB_MAGIC: u64 = 0x4a4d_5042_7a65_636f;

const SB_LIB: &CStr = BRIDGE_LIBSYSTEM;
const SB_ARGV_MAX: usize = 256;
const SB_ENV_MAX: usize = 512;
const SB_PATH_DEF: &[u8] = b"/usr/bin:/bin";
const SB_BSHELL: &CStr = c"/bin/sh";

/// A record of a thread's cleanup stack, as Darwin's `pthread_cleanup_push` lays it out.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PthreadHandlerRec {
    pub routine: Option<unsafe extern "C" fn(*mut c_void)>,
    pub arg: *mut c_void,
    pub next: *mut PthreadHandlerRec,
}

/// The cleanup record that stands while the host's cancel state is enabled for one call.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CancelScope {
    pub rec: PthreadHandlerRec,
    pub vm: *mut Vm,
    pub cpu: *mut Cpu,
}

unsafe extern "C" {
    static environ: *const *mut c_char;
    #[link_name = "open$NOCANCEL"]
    fn open_nocancel(path: *const c_char, flags: c_int, ...) -> c_int;
    #[link_name = "openat$NOCANCEL"]
    fn openat_nocancel(fd: c_int, path: *const c_char, flags: c_int, ...) -> c_int;
    #[link_name = "fcntl$NOCANCEL"]
    fn fcntl_nocancel(fd: c_int, cmd: c_int, ...) -> c_int;
    fn open_dprotected_np(path: *const c_char, flags: c_int, class: c_int, dpflags: c_int, ...) -> c_int;
    fn openat_dprotected_np(fd: c_int, path: *const c_char, flags: c_int, class: c_int, dpflags: c_int, ...) -> c_int;
    fn guarded_open_np(path: *const c_char, guard: *const u64, guardflags: u32, flags: c_int, ...) -> c_int;
    fn guarded_open_dprotected_np(
        path: *const c_char,
        guard: *const u64,
        guardflags: u32,
        flags: c_int,
        dpclass: c_int,
        dpflags: c_int,
        ...
    ) -> c_int;
    fn semctl(semid: c_int, semnum: c_int, cmd: c_int, ...) -> c_int;
    fn ulimit(cmd: c_int, ...) -> c_long;
    fn glob(pattern: *const c_char, flags: c_int, errfunc: *const c_void, pglob: *mut c_void) -> c_int;
    fn globfree(pglob: *mut c_void);
    fn sandbox_check(pid: libc::pid_t, operation: *const c_char, kind: c_int, ...) -> c_int;
    fn pthread_cancel(thread: libc::pthread_t) -> c_int;
    fn pthread_setcancelstate(state: c_int, old: *mut c_int) -> c_int;
    fn pthread_testcancel();
    fn pthread_exit(value: *mut c_void) -> !;
    fn pthread_attr_getstackaddr(attr: *const libc::pthread_attr_t, addr: *mut *mut c_void) -> c_int;
    fn fwide(stream: *mut libc::FILE, mode: c_int) -> c_int;
    fn mach_vm_region(
        task: u32,
        address: *mut u64,
        size: *mut u64,
        flavor: c_int,
        info: *mut c_int,
        count: *mut u32,
        object: *mut u32,
    ) -> c_int;
    fn mach_vm_map(
        task: u32,
        address: *mut u64,
        size: u64,
        mask: u64,
        flags: c_int,
        object: u32,
        offset: u64,
        copy: c_int,
        cur: c_int,
        max: c_int,
        inherit: u32,
    ) -> c_int;
    fn mach_vm_remap(
        target: u32,
        address: *mut u64,
        size: u64,
        mask: u64,
        flags: c_int,
        source_task: u32,
        source: u64,
        copy: c_int,
        cur: *mut c_int,
        max: *mut c_int,
        inherit: u32,
    ) -> c_int;
    static mach_task_self_: u32;
}

const PTHREAD_CANCEL_ENABLE: c_int = 1;
const PTHREAD_CANCEL_DISABLE: c_int = 0;
const PTHREAD_CANCEL_DEFERRED: c_int = 2;
const PTHREAD_CANCEL_ASYNCHRONOUS: c_int = 0;

/// Argument `i` of the guest's call: six registers, then the stack.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn sb_arg(cpu: *const Cpu, i: usize) -> u64 {
    const REGS: [u32; 6] = [RDI, RSI, RDX, RCX, R8, R9];
    // SAFETY: per the contract.
    unsafe {
        match REGS.get(i) {
            Some(&r) => (*cpu).gpr[r as usize],
            None => ld((*cpu).gpr[RSP as usize] + 8 * (i as u64 - 5), 8),
        }
    }
}

/// The host pointer of guest pointer `g`, null kept null.
fn sb_ptr<T>(g: u64) -> *mut T {
    if g != 0 { g2h(g).cast() } else { core::ptr::null_mut() }
}

/// The guest address of host pointer `p`.
fn sb_gaddr(p: *const c_void) -> u64 {
    // SAFETY: the address is only converted.
    if p.is_null() { 0 } else { unsafe { crate::mem::h2g(p) } }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn sb_ret(vm: *mut Vm, cpu: *mut Cpu, r: i64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        crate::bridge::bridge_return(cpu, r as u64);
        crate::bridge::bridge_settle(vm, cpu)
    }
}

fn set_errno(e: i32) {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() = e };
}

fn errno() -> i32 {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() }
}

/// # Safety
///
/// As [`sb_ret`].
unsafe fn sb_posix(vm: *mut Vm, cpu: *mut Cpu, err: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if err != 0 {
            set_errno(err);
            return sb_ret(vm, cpu, -1);
        }
        sb_ret(vm, cpu, 0)
    }
}

/// Returns the result of a call that sets errno.
///
/// # Safety
///
/// As [`sb_ret`].
unsafe fn sb_result(vm: *mut Vm, cpu: *mut Cpu, r: Result<i64, i32>) -> i32 {
    if let Err(e) = r {
        set_errno(e);
    }
    // SAFETY: per the contract.
    unsafe { sb_ret(vm, cpu, r.unwrap_or(-1)) }
}

fn sb_refuse(sym: &str, why: &str) -> ! {
    diag!("ocerz: bridge: {} {sym} {why}\n", SB_LIB.to_string_lossy());
    // SAFETY: the process stops.
    unsafe { libc::exit(crate::vdylib::BRIDGE_UNIMPL_EXIT as i32) }
}

/// A host call bracketed by the frame that names it.
fn sb_raised<T>(lib: &CStr, sym: &CStr, sig: &CStr, host: *const c_void, f: impl FnOnce() -> T) -> T {
    let mut outer = core::mem::MaybeUninit::<BridgeFrame>::zeroed();
    // SAFETY: static strings; the frame is saved and restored around the call.
    unsafe {
        bridge_raise(outer.as_mut_ptr(), lib.as_ptr(), sym.as_ptr(), sig.as_ptr(), host);
        let r = f();
        bridge_lower(outer.as_ptr());
        r
    }
}

/// The guest's NULL-terminated vector at `gv`, its strings as host pointers, at most `cap - 1` of them, ending in null.
fn sb_vector(gv: u64, cap: usize) -> Vec<*mut c_char> {
    let mut out = Vec::new();
    let mut at = gv;
    while gv != 0 && out.len() < cap - 1 {
        let p = ld(at, 8);
        if p == 0 {
            break;
        }
        out.push(g2h(p).cast());
        at += 8;
    }
    out.push(core::ptr::null_mut());
    out
}

/// The vector's pointer, null when the guest passed none.
fn sb_vector_ptr(gv: u64, v: &[*mut c_char]) -> *const *mut c_char {
    if gv != 0 { v.as_ptr() } else { core::ptr::null() }
}

// ---- open and friends ----

fn sb_open_mode(flags: c_int, raw: u64) -> u32 {
    if flags & libc::O_CREAT != 0 { raw as u32 } else { 0 }
}

/// A handler that makes one host call with its arguments read by `$body` and returns its result.
macro_rules! sys_call {
    ($($name:ident($cpu:ident) $body:block)+) => {$(
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, $cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract; the guest's arguments go to the host call they stand for.
            unsafe {
                let r: i64 = $body;
                sb_ret(vm, $cpu, r)
            }
        }
    )+};
}

sys_call! {
    sys_open(cpu) {
        let path = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let flags = sb_arg(cpu, 1) as c_int;
        let mode = sb_open_mode(flags, sb_arg(cpu, 2));
        sb_raised(SB_LIB, c"_open", c"i(pii)", libc::open as *const c_void, || libc::open(path, flags, mode)).into()
    }
    sys_open_nocancel(cpu) {
        let path = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let flags = sb_arg(cpu, 1) as c_int;
        let mode = sb_open_mode(flags, sb_arg(cpu, 2));
        let f = open_nocancel as *const c_void;
        sb_raised(SB_LIB, c"_open$NOCANCEL", c"i(pii)", f, || open_nocancel(path, flags, mode)).into()
    }
    sys_openat(cpu) {
        let fd = sb_arg(cpu, 0) as c_int;
        let path = sb_ptr::<c_char>(sb_arg(cpu, 1));
        let flags = sb_arg(cpu, 2) as c_int;
        let mode = sb_open_mode(flags, sb_arg(cpu, 3));
        let f = libc::openat as *const c_void;
        sb_raised(SB_LIB, c"_openat", c"i(ipii)", f, || libc::openat(fd, path, flags, mode)).into()
    }
    sys_openat_nocancel(cpu) {
        let fd = sb_arg(cpu, 0) as c_int;
        let path = sb_ptr::<c_char>(sb_arg(cpu, 1));
        let flags = sb_arg(cpu, 2) as c_int;
        let mode = sb_open_mode(flags, sb_arg(cpu, 3));
        let f = openat_nocancel as *const c_void;
        sb_raised(SB_LIB, c"_openat$NOCANCEL", c"i(ipii)", f, || openat_nocancel(fd, path, flags, mode)).into()
    }
    sys_open_dprotected_np(cpu) {
        let path = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let flags = sb_arg(cpu, 1) as c_int;
        let (class, dpflags) = (sb_arg(cpu, 2) as c_int, sb_arg(cpu, 3) as c_int);
        let mode = sb_open_mode(flags, sb_arg(cpu, 4));
        let f = open_dprotected_np as *const c_void;
        sb_raised(SB_LIB, c"_open_dprotected_np", c"i(piiii)", f, || {
            open_dprotected_np(path, flags, class, dpflags, mode)
        })
        .into()
    }
    sys_openat_dprotected_np(cpu) {
        let fd = sb_arg(cpu, 0) as c_int;
        let path = sb_ptr::<c_char>(sb_arg(cpu, 1));
        let flags = sb_arg(cpu, 2) as c_int;
        let (class, dpflags) = (sb_arg(cpu, 3) as c_int, sb_arg(cpu, 4) as c_int);
        let mode = sb_open_mode(flags, sb_arg(cpu, 5));
        let f = openat_dprotected_np as *const c_void;
        sb_raised(SB_LIB, c"_openat_dprotected_np", c"i(ipiiii)", f, || {
            openat_dprotected_np(fd, path, flags, class, dpflags, mode)
        })
        .into()
    }
    sys_guarded_open_np(cpu) {
        let path = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let guard = sb_ptr::<u64>(sb_arg(cpu, 1));
        let guardflags = sb_arg(cpu, 2) as u32;
        let flags = sb_arg(cpu, 3) as c_int;
        let mode = sb_open_mode(flags, sb_arg(cpu, 4));
        let f = guarded_open_np as *const c_void;
        sb_raised(SB_LIB, c"_guarded_open_np", c"i(ppuii)", f, || {
            guarded_open_np(path, guard, guardflags, flags, mode)
        })
        .into()
    }
    sys_guarded_open_dprotected_np(cpu) {
        let path = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let guard = sb_ptr::<u64>(sb_arg(cpu, 1));
        let guardflags = sb_arg(cpu, 2) as u32;
        let flags = sb_arg(cpu, 3) as c_int;
        let (class, dpflags) = (sb_arg(cpu, 4) as c_int, sb_arg(cpu, 5) as c_int);
        let mode = sb_open_mode(flags, sb_arg(cpu, 6));
        let f = guarded_open_dprotected_np as *const c_void;
        sb_raised(SB_LIB, c"_guarded_open_dprotected_np", c"i(ppuiiii)", f, || {
            guarded_open_dprotected_np(path, guard, guardflags, flags, class, dpflags, mode)
        })
        .into()
    }
}

// ---- 128-bit integer helpers ----

/// # Safety
///
/// `cpu` at the call.
unsafe fn sb_arg128(cpu: *const Cpu, first: usize) -> u128 {
    // SAFETY: per the contract.
    unsafe { u128::from(sb_arg(cpu, first)) | u128::from(sb_arg(cpu, first + 1)) << 64 }
}

/// # Safety
///
/// As [`sb_ret`].
unsafe fn sb_ret128(vm: *mut Vm, cpu: *mut Cpu, v: u128) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        (*cpu).gpr[RDX as usize] = (v >> 64) as u64;
        sb_ret(vm, cpu, v as u64 as i64)
    }
}

/// A 128-bit division by zero raises SIGFPE in the guest, as the instruction would.
///
/// # Safety
///
/// As [`sb_ret`].
unsafe fn sb_div128_zero(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    const OCERZ_SIGFPE: i32 = 8;
    const OCERZ_FPE_INTDIV: i32 = 7;
    // SAFETY: per the contract.
    unsafe {
        let at = ld((*cpu).gpr[RSP as usize], 8);
        (*cpu).gpr[RSP as usize] += 8;
        (*cpu).rip = at;
        if crate::syscall::ocerz_signal_deliver(cpu, OCERZ_SIGFPE, at, OCERZ_FPE_INTDIV, 0) != 0 {
            return crate::bridge::bridge_settle(vm, cpu);
        }
        diag!("ocerz: guest divided a 128-bit integer by zero, near rip={}\n", Hx(at));
        libc::fflush(core::ptr::null_mut());
        libc::signal(libc::SIGFPE, libc::SIG_DFL);
        libc::raise(libc::SIGFPE);
        libc::abort()
    }
}

/// The 128-bit division handlers.
macro_rules! sys_div {
    ($($name:ident: |$a:ident, $b:ident| $value:expr;)+) => {$(
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe {
                let ($a, $b) = (sb_arg128(cpu, 0), sb_arg128(cpu, 2));
                if $b == 0 {
                    return sb_div128_zero(vm, cpu);
                }
                sb_ret128(vm, cpu, $value)
            }
        }
    )+};
}

sys_div! {
    sys_udivti3: |a, b| a / b;
    sys_umodti3: |a, b| a % b;
    sys_divti3: |a, b| (a as i128).wrapping_div(b as i128) as u128;
    sys_modti3: |a, b| (a as i128).wrapping_rem(b as i128) as u128;
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_udivmodti4(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (a, b) = (sb_arg128(cpu, 0), sb_arg128(cpu, 2));
        let rem = sb_arg(cpu, 4);
        if b == 0 {
            return sb_div128_zero(vm, cpu);
        }
        if rem != 0 {
            let r = a % b;
            ocerz_st(rem, 8, r as u64);
            ocerz_st(rem + 8, 8, (r >> 64) as u64);
        }
        sb_ret128(vm, cpu, a / b)
    }
}

sys_call! {
    sys_clzti2(cpu) { i64::from(sb_arg128(cpu, 0).leading_zeros()) }
}

/// xmm0 as a double, or as the float in its low half.
///
/// # Safety
///
/// `cpu` valid.
unsafe fn sb_xmm0(cpu: *const Cpu, single: bool) -> f64 {
    // SAFETY: per the contract.
    let lo = unsafe { (*cpu).xmm.0[0].lo };
    if single {
        f64::from(f32::from_bits(lo as u32))
    } else {
        f64::from_bits(lo)
    }
}

fn sb_fix_signed(d: f64) -> u128 {
    // a NaN saturates by its sign; `as` saturates the rest
    if d.is_nan() {
        return if d.is_sign_negative() {
            i128::MIN as u128
        } else {
            i128::MAX as u128
        };
    }
    (d as i128) as u128
}

fn sb_fix_unsigned(d: f64) -> u128 {
    if d.is_nan() {
        return if d.is_sign_negative() { 0 } else { u128::MAX };
    }
    d as u128
}

macro_rules! sys_fix {
    ($($name:ident: $single:expr, $f:ident;)+) => {$(
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe { sb_ret128(vm, cpu, $f(sb_xmm0(cpu, $single))) }
        }
    )+};
}

sys_fix! {
    sys_fixdfti: false, sb_fix_signed;
    sys_fixsfti: true, sb_fix_signed;
    sys_fixunsdfti: false, sb_fix_unsigned;
    sys_fixunssfti: true, sb_fix_unsigned;
}

// ---- the floating-point environment ----

const SB_FE_ALL: u32 = 0x3f;
const SB_FE_OVERFLOW: u32 = 0x08;
const SB_FE_UNDERFLOW: u32 = 0x10;
const SB_FE_INEXACT: u32 = 0x20;
const SB_FE_ROUND: u32 = 0xc00;
const SB_FE_MASKS: u32 = 0x1f80;

/// (x86 exception flag, FPSR bit).
const SB_FE_FLAGS: [(u32, u64); 6] = [
    (0x01, 1 << 0),
    (0x04, 1 << 1),
    (0x08, 1 << 2),
    (0x10, 1 << 3),
    (0x20, 1 << 4),
    (0x02, 1 << 7),
];

fn fpsr_read() -> u64 {
    let v: u64;
    // SAFETY: reading FPSR has no effect.
    unsafe { core::arch::asm!("mrs {}, fpsr", out(reg) v, options(nostack)) };
    v
}

fn fpsr_write(v: u64) {
    // SAFETY: only the cumulative exception flags change.
    unsafe { core::arch::asm!("msr fpsr, {}", in(reg) v, options(nostack)) };
}

/// The guest's raised exceptions: what its control words record and what the host's FPSR has accumulated.
///
/// # Safety
///
/// `cpu` valid.
unsafe fn sb_fe_raised(cpu: *const Cpu) -> u32 {
    let fpsr = fpsr_read();
    // SAFETY: per the contract.
    let mut f = unsafe { ((*cpu).mxcsr | u32::from((*cpu).fsw)) & SB_FE_ALL };
    for (x86, host) in SB_FE_FLAGS {
        if fpsr & host != 0 {
            f |= x86;
        }
    }
    f
}

/// # Safety
///
/// `cpu` valid.
unsafe fn sb_fe_clear(cpu: *mut Cpu, e: u32) {
    let fpsr = fpsr_read();
    let e = e & SB_FE_ALL;
    let keep = SB_FE_FLAGS
        .iter()
        .filter(|&&(x86, _)| e & x86 != 0)
        .fold(fpsr, |k, &(_, host)| k & !host);
    if keep != fpsr {
        fpsr_write(keep);
    }
    // SAFETY: per the contract.
    unsafe {
        (*cpu).mxcsr &= !e;
        (*cpu).fsw &= !e as u16;
    }
}

/// # Safety
///
/// `cpu` valid.
unsafe fn sb_fe_raise(cpu: *mut Cpu, e: u32) {
    let mut e = e & SB_FE_ALL;
    if e & (SB_FE_OVERFLOW | SB_FE_UNDERFLOW) != 0 {
        e |= SB_FE_INEXACT;
    }
    // SAFETY: per the contract.
    unsafe { (*cpu).mxcsr |= e };
}

/// # Safety
///
/// `cpu` valid, `env` a guest fenv_t.
unsafe fn sb_fe_store(cpu: *const Cpu, env: u64) {
    // SAFETY: per the contract.
    unsafe {
        ocerz_st(env, 2, (*cpu).fcw.into());
        let sw = (u32::from((*cpu).fsw) & !(7 << 11)) | u32::from((*cpu).ftop & 7) << 11;
        ocerz_st(env + 2, 2, sw.into());
        ocerz_st(env + 4, 4, ((*cpu).mxcsr | sb_fe_raised(cpu)).into());
        ocerz_st(env + 8, 8, 0);
    }
}

/// # Safety
///
/// As [`sb_fe_store`].
unsafe fn sb_fe_load(cpu: *mut Cpu, env: u64) {
    // SAFETY: per the contract.
    unsafe {
        sb_fe_clear(cpu, SB_FE_ALL);
        (*cpu).fcw = ld(env, 2) as u16;
        (*cpu).fsw = (ld(env + 2, 2) & !(7 << 11)) as u16;
        (*cpu).mxcsr = ld(env + 4, 4) as u32;
        crate::cpu::apply_mxcsr_round((*cpu).mxcsr);
    }
}

sys_call! {
    sys_feclearexcept(cpu) {
        sb_fe_clear(cpu, sb_arg(cpu, 0) as u32);
        0
    }
    sys_feraiseexcept(cpu) {
        sb_fe_raise(cpu, sb_arg(cpu, 0) as u32);
        0
    }
    sys_fetestexcept(cpu) { i64::from(sb_fe_raised(cpu) & sb_arg(cpu, 0) as u32) }
    sys_fegetexceptflag(cpu) {
        ocerz_st(sb_arg(cpu, 0), 2, u64::from(sb_fe_raised(cpu) & sb_arg(cpu, 1) as u32));
        0
    }
    sys_fesetexceptflag(cpu) {
        let e = sb_arg(cpu, 1) as u32 & SB_FE_ALL;
        let want = ld(sb_arg(cpu, 0), 2) as u32 & e;
        sb_fe_clear(cpu, e);
        (*cpu).mxcsr |= want;
        0
    }
    sys_fegetround(cpu) { i64::from(u32::from((*cpu).fcw) & SB_FE_ROUND) }
    sys_fesetround(cpu) {
        let mode = sb_arg(cpu, 0) as u32;
        if mode & !SB_FE_ROUND != 0 {
            i64::from(mode as i32)
        } else {
            (*cpu).fcw = ((u32::from((*cpu).fcw) & !SB_FE_ROUND) | mode) as u16;
            (*cpu).mxcsr = ((*cpu).mxcsr & !(3 << 13)) | mode << 3;
            crate::cpu::apply_mxcsr_round((*cpu).mxcsr);
            0
        }
    }
    sys_fegetenv(cpu) {
        sb_fe_store(cpu, sb_arg(cpu, 0));
        0
    }
    sys_fesetenv(cpu) {
        sb_fe_load(cpu, sb_arg(cpu, 0));
        0
    }
    sys_feholdexcept(cpu) {
        sb_fe_store(cpu, sb_arg(cpu, 0));
        sb_fe_clear(cpu, SB_FE_ALL);
        (*cpu).fcw |= SB_FE_ALL as u16;
        (*cpu).mxcsr |= SB_FE_MASKS;
        0
    }
    sys_feupdateenv(cpu) {
        let raised = sb_fe_raised(cpu);
        sb_fe_load(cpu, sb_arg(cpu, 0));
        (*cpu).mxcsr |= raised;
        0
    }
}

// ---- fcntl, ioctl and the System V calls ----

/// Whether the third argument of fcntl `cmd` is a pointer.
fn sb_fcntl_takes_pointer(cmd: c_int) -> bool {
    matches!(
        cmd,
        7..=10
            | 42..=44
            | 49
            | 50
            | 52
            | 59
            | 61
            | 65
            | 66
            | 71
            | 72
            | 75
            | 78
            | 83
            | 90..=93
            | 97..=105
            | 111
            | 113
            | 116
    )
}

fn sb_fcntl_arg(cmd: c_int, raw: u64) -> u64 {
    if sb_fcntl_takes_pointer(cmd) {
        sb_ptr::<c_void>(raw) as u64
    } else {
        raw
    }
}

sys_call! {
    sys_fcntl(cpu) {
        let fd = sb_arg(cpu, 0) as c_int;
        let cmd = sb_arg(cpu, 1) as c_int;
        let arg = sb_fcntl_arg(cmd, sb_arg(cpu, 2));
        let f = libc::fcntl as *const c_void;
        sb_raised(SB_LIB, c"_fcntl", c"i(iip)", f, || libc::fcntl(fd, cmd, arg)).into()
    }
    sys_fcntl_nocancel(cpu) {
        let fd = sb_arg(cpu, 0) as c_int;
        let cmd = sb_arg(cpu, 1) as c_int;
        let arg = sb_fcntl_arg(cmd, sb_arg(cpu, 2));
        let f = fcntl_nocancel as *const c_void;
        sb_raised(SB_LIB, c"_fcntl$NOCANCEL", c"i(iip)", f, || fcntl_nocancel(fd, cmd, arg)).into()
    }
    sys_ioctl(cpu) {
        const IOC_IN_OUT: u64 = 0xc000_0000;
        let fd = sb_arg(cpu, 0) as c_int;
        let request = sb_arg(cpu, 1);
        let raw = sb_arg(cpu, 2);
        let arg = if request & IOC_IN_OUT != 0 { sb_ptr::<c_void>(raw) as u64 } else { raw };
        let f = libc::ioctl as *const c_void;
        sb_raised(SB_LIB, c"_ioctl", c"i(iLp)", f, || libc::ioctl(fd, request as libc::c_ulong, arg)).into()
    }
    sys_sem_open(cpu) {
        let name = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let oflag = sb_arg(cpu, 1) as c_int;
        let (mode, value) = (sb_arg(cpu, 2) as c_int, sb_arg(cpu, 3) as u32);
        let f = libc::sem_open as *const c_void;
        let r = sb_raised(SB_LIB, c"_sem_open", c"p(piiu)", f, || {
            if oflag & libc::O_CREAT != 0 { libc::sem_open(name, oflag, mode, value) } else { libc::sem_open(name, oflag) }
        });
        r as i64
    }
    sys_shm_open(cpu) {
        let name = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let oflag = sb_arg(cpu, 1) as c_int;
        let mode = sb_arg(cpu, 2) as c_int;
        let f = libc::shm_open as *const c_void;
        sb_raised(SB_LIB, c"_shm_open", c"i(pii)", f, || {
            if oflag & libc::O_CREAT != 0 { libc::shm_open(name, oflag, mode) } else { libc::shm_open(name, oflag) }
        })
        .into()
    }
    sys_semctl(cpu) {
        let (semid, semnum, cmd) = (sb_arg(cpu, 0) as c_int, sb_arg(cpu, 1) as c_int, sb_arg(cpu, 2) as c_int);
        let raw = sb_arg(cpu, 3);
        // union semun: a pointer for these commands
        let pointer = matches!(cmd, libc::IPC_STAT | libc::IPC_SET | libc::GETALL | libc::SETALL);
        let u = if pointer { sb_ptr::<c_void>(raw) as u64 } else { raw };
        let f = semctl as *const c_void;
        sb_raised(SB_LIB, c"_semctl", c"i(iiip)", f, || semctl(semid, semnum, cmd, u)).into()
    }
    sys_ulimit(cpu) {
        const UL_SETFSIZE: c_int = 2;
        let cmd = sb_arg(cpu, 0) as c_int;
        let limit = sb_arg(cpu, 1) as c_long;
        let f = ulimit as *const c_void;
        sb_raised(SB_LIB, c"_ulimit", c"l(il)", f, || {
            if cmd == UL_SETFSIZE { ulimit(cmd, limit) } else { ulimit(cmd) }
        })
    }
}

// ---- memory ----

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_mmap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut out = 0;
        let e = crate::syscall::guest_mmap(
            vm,
            cpu,
            sb_arg(cpu, 0),
            sb_arg(cpu, 1),
            sb_arg(cpu, 2) as i32,
            sb_arg(cpu, 3) as i32,
            sb_arg(cpu, 4) as i32,
            sb_arg(cpu, 5),
            &raw mut out,
        );
        sb_result(vm, cpu, if e != 0 { Err(e) } else { Ok(out as i64) })
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_munmap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let e = crate::syscall::guest_munmap(vm, cpu, sb_arg(cpu, 0), sb_arg(cpu, 1));
        sb_posix(vm, cpu, e)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_mprotect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let e = crate::syscall::guest_mprotect(vm, cpu, sb_arg(cpu, 0), sb_arg(cpu, 1), sb_arg(cpu, 2) as i32);
        sb_posix(vm, cpu, e)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_madvise(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let e = crate::syscall::guest_madvise(vm, cpu, sb_arg(cpu, 0), sb_arg(cpu, 1), sb_arg(cpu, 2) as i32);
        sb_posix(vm, cpu, e)
    }
}

sys_call! {
    sys_vm_allocate(cpu) {
        let task = u64::from(sb_arg(cpu, 0) as u32);
        let (addrp, size, flags) = (sb_arg(cpu, 1), sb_arg(cpu, 2), sb_arg(cpu, 3) as i32);
        i64::from(crate::syscall::guest_vm_allocate((*cpu).vm, cpu, task, addrp, size, flags))
    }
    sys_vm_deallocate(cpu) {
        let task = u64::from(sb_arg(cpu, 0) as u32);
        i64::from(crate::syscall::guest_vm_deallocate((*cpu).vm, cpu, task, sb_arg(cpu, 1), sb_arg(cpu, 2)))
    }
    sys_vm_protect(cpu) {
        let task = u64::from(sb_arg(cpu, 0) as u32);
        let (addr, size) = (sb_arg(cpu, 1), sb_arg(cpu, 2));
        let (maximum, prot) = (sb_arg(cpu, 3) as i32, sb_arg(cpu, 4) as i32);
        i64::from(crate::syscall::guest_vm_protect((*cpu).vm, cpu, task, addr, size, maximum, prot))
    }
}

// ---- setjmp and longjmp ----

const JB_RBX: u64 = 0;
const JB_RBP: u64 = 8;
const JB_RSP: u64 = 16;
const JB_R12: u64 = 24;
const JB_R13: u64 = 32;
const JB_R14: u64 = 40;
const JB_R15: u64 = 48;
const JB_RIP: u64 = 56;
const JB_MXCSR: u64 = 72;
const JB_FPCW: u64 = 76;
const JB_TSD_PTR_MUNGE: u64 = 0x38;

/// The guest's pointer-mangling token.
///
/// # Safety
///
/// `cpu` valid.
unsafe fn sb_jmp_token(cpu: *const Cpu) -> u64 {
    // SAFETY: per the contract.
    let gs = unsafe { (*cpu).gs_base };
    let slot = gs + JB_TSD_PTR_MUNGE;
    if gs != 0 && crate::mem::addr_readable(slot) != 0 {
        ld(slot, 8)
    } else {
        0
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call, `env` the guest's jmp_buf.
unsafe fn sb_jmp_save(vm: *mut Vm, cpu: *mut Cpu, env: u64, save_mask: bool) {
    // SAFETY: per the contract.
    unsafe {
        let g = |r: u32| (*cpu).gpr[r as usize];
        let rsp = g(RSP);
        let tok = sb_jmp_token(cpu);
        ocerz_st(env + JB_RBX, 8, g(RBX));
        ocerz_st(env + JB_RBP, 8, g(RBP) ^ tok);
        ocerz_st(env + JB_RSP, 8, (rsp + 8) ^ tok);
        ocerz_st(env + JB_R12, 8, g(R12));
        ocerz_st(env + JB_R13, 8, g(R13));
        ocerz_st(env + JB_R14, 8, g(R14));
        ocerz_st(env + JB_R15, 8, g(R15));
        ocerz_st(env + JB_RIP, 8, ld(rsp, 8) ^ tok);
        ocerz_st(env + JB_MXCSR, 4, (*cpu).mxcsr.into());
        ocerz_st(env + JB_FPCW, 2, (*cpu).fcw.into());
        if save_mask {
            crate::syscall::guest_sigprocmask(vm, cpu, libc::SIG_BLOCK, 0, env + JB_MASK);
            ocerz_st(env + JB_ONSSTACK, 4, crate::syscall::guest_altstack_flags(cpu).into());
        }
        ocerz_st(env + JB_OCERZ_MAGIC, 8, JB_MAGIC);
        ocerz_st(env + JB_OCERZ_LEVEL, 8, crate::bridge::bridge_level());
    }
}

/// Refuses a longjmp that would skip native frames.
///
/// # Safety
///
/// `env` the guest's jmp_buf.
unsafe fn sb_jmp_check(env: u64, sym: &str) {
    // SAFETY: the thread's own frames.
    unsafe {
        let cb = crate::bridge::bridge_callback_frame().as_ref();
        let call = cb
            .filter(|f| !f.sym.is_null())
            .map_or("native code".into(), |f| crate::util::cs(f.sym));
        if ld(env + JB_OCERZ_MAGIC, 8) != JB_MAGIC {
            if cb.is_none() {
                return;
            }
            sb_refuse(
                sym,
                &format!(
                    "was handed a jmp_buf no setjmp of ocerz's filled, inside a callback {call} made, so it cannot tell \
                     whether the jump would skip {call}'s native frames; refused"
                ),
            );
        }
        let want = ld(env + JB_OCERZ_LEVEL, 8);
        if want == crate::bridge::bridge_level() {
            return;
        }
        let mut f = cb;
        while let Some(frame) = f {
            if frame.level == want {
                sb_refuse(
                    sym,
                    &format!(
                        "from inside a callback {call} made, to a setjmp taken outside that call, would skip the native \
                         frames of {call}; refused"
                    ),
                );
            }
            f = frame.around.as_ref();
        }
        sb_refuse(
            sym,
            "to a setjmp whose call has returned, or that another thread took; refused",
        );
    }
}

/// # Safety
///
/// As [`sb_jmp_save`].
unsafe fn sb_jmp(vm: *mut Vm, cpu: *mut Cpu, env: u64, val: u32, restore_mask: bool, sym: &str) -> i32 {
    const SS_ONSTACK: u64 = 1;
    // SAFETY: per the contract.
    unsafe {
        sb_jmp_check(env, sym);
        if restore_mask {
            crate::syscall::guest_sigprocmask(vm, cpu, libc::SIG_SETMASK, env + JB_MASK, 0);
            crate::syscall::guest_set_onstack(cpu, i32::from(ld(env + JB_ONSSTACK, 4) & SS_ONSTACK != 0));
        }
        let tok = sb_jmp_token(cpu);
        let gpr = &mut (*cpu).gpr;
        gpr[RBX as usize] = ld(env + JB_RBX, 8);
        gpr[RBP as usize] = ld(env + JB_RBP, 8) ^ tok;
        gpr[R12 as usize] = ld(env + JB_R12, 8);
        gpr[R13 as usize] = ld(env + JB_R13, 8);
        gpr[R14 as usize] = ld(env + JB_R14, 8);
        gpr[R15 as usize] = ld(env + JB_R15, 8);
        (*cpu).rip = ld(env + JB_RIP, 8) ^ tok;
        gpr[RSP as usize] = ld(env + JB_RSP, 8) ^ tok;
        (*cpu).fsw = 0;
        (*cpu).ftw = 0;
        (*cpu).ftop = 0;
        (*cpu).fcw = ld(env + JB_FPCW, 2) as u16;
        (*cpu).mxcsr = ld(env + JB_MXCSR, 4) as u32;
        crate::cpu::apply_mxcsr_round((*cpu).mxcsr);
        (*cpu).rflags &= !crate::cpu::DF;
        gpr[RAX as usize] = if val != 0 { val.into() } else { 1 };
        crate::bridge::bridge_settle(vm, cpu)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_setjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        sb_jmp_save(vm, cpu, sb_arg(cpu, 0), true);
        sb_ret(vm, cpu, 0)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_u_setjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        sb_jmp_save(vm, cpu, sb_arg(cpu, 0), false);
        sb_ret(vm, cpu, 0)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_sigsetjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let env = sb_arg(cpu, 0);
        let savemask = sb_arg(cpu, 1) as u32;
        ocerz_st(env + JB_SAVEMASK, 4, savemask.into());
        sb_jmp_save(vm, cpu, env, savemask != 0);
        sb_ret(vm, cpu, 0)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_longjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { sb_jmp(vm, cpu, sb_arg(cpu, 0), sb_arg(cpu, 1) as u32, true, "_longjmp") }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_u_longjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { sb_jmp(vm, cpu, sb_arg(cpu, 0), sb_arg(cpu, 1) as u32, false, "__longjmp") }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_siglongjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let env = sb_arg(cpu, 0);
        let restore = ld(env + JB_SAVEMASK, 4) != 0;
        sb_jmp(vm, cpu, env, sb_arg(cpu, 1) as u32, restore, "_siglongjmp")
    }
}

// ---- system calls, fork and exec ----

/// Whether a translated (or engine) frame lies below this one on the thread's stack.
///
/// # Safety
///
/// `vm` valid.
unsafe fn sb_translated_frame_below(vm: *mut Vm) -> bool {
    // SAFETY: the walk stays within the thread's own stack.
    unsafe {
        let me = libc::pthread_self();
        let top = libc::pthread_get_stackaddr_np(me) as usize;
        let bottom = top - libc::pthread_get_stacksize_np(me);
        let mut fp: usize;
        core::arch::asm!("mov {}, x29", out(reg) fp, options(nomem, nostack));
        let hook = *crate::vm::ENGINE_PC_IN_CODE.get();
        let mut depth = 0;
        while depth < 65536 && fp >= bottom && fp + 16 <= top && fp & 7 == 0 {
            let record = fp as *const usize;
            let pc = *record.add(1) as *const c_void;
            if crate::jit::jit_pc_in_arena(vm, pc) != 0 || hook.is_some_and(|h| h(pc) != 0) {
                return true;
            }
            if *record <= fp {
                break;
            }
            fp = *record;
            depth += 1;
        }
    }
    false
}

/// syscall and __syscall.  The native ones would make the system call on the host's terms: an x86 structure handed to the
/// arm64 kernel, a mapping ocerz never hears of, a signal mask that is not the guest's.  ocerz's own system call layer
/// answers instead, as it answers the syscall instruction in cache mode, and the carry flag it leaves becomes the -1 and
/// errno the C function returns.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_syscall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let rc = crate::syscall::guest_syscall(vm, cpu);
        if rc != STEP_OK as i32 {
            return rc;
        }
        let rax = (*cpu).gpr[RAX as usize];
        let r = if (*cpu).rflags & crate::cpu::CF != 0 {
            Err(rax as i32)
        } else {
            Ok(rax as i64)
        };
        sb_result(vm, cpu, r)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_fork(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let cb = crate::bridge::bridge_callback_frame().as_ref();
        if let Some(cb) = cb
            && env_set!(c"OCERZ_FORK_CALLBACK_REFUSE")
            && sb_translated_frame_below(vm)
        {
            let by = if cb.sym.is_null() {
                "native code".into()
            } else {
                crate::util::cs(cb.sym)
            };
            sb_refuse(
                "_fork",
                &format!(
                    "was called inside a callback {by} made from translated code, and the child would return into a \
                         translation it does not inherit; refused"
                ),
            );
        }
        let mut pid = 0;
        let e = crate::syscall::guest_fork(vm, cpu, &raw mut pid);
        sb_result(vm, cpu, if e != 0 { Err(e) } else { Ok(pid.into()) })
    }
}

/// Starts `path` with `argv`; an errno when it does not.
type SbTry<'a> = dyn FnMut(*const c_char, *const *mut c_char) -> i32 + 'a;

/// execvp's search for `name` along `search`, `attempt` making each try.
///
/// # Safety
///
/// `name` null or a C string, `argv` null or a NULL-terminated vector.
unsafe fn sb_path_search(
    name: *const c_char,
    search: Option<&[u8]>,
    argv: *const *mut c_char,
    attempt: &mut SbTry,
) -> i32 {
    if name.is_null() {
        return libc::EFAULT;
    }
    // SAFETY: per the contract.
    let leaf = unsafe { cstr_bytes(name) };
    let single = leaf.contains(&b'/');
    if !single && leaf.is_empty() {
        return libc::ENOENT;
    }
    let search = search.unwrap_or(SB_PATH_DEF);
    let dirs: Vec<&[u8]> = if single {
        vec![b""]
    } else {
        search.split(|&c| c == b':').collect()
    };
    let mut eacces = false;
    for dir in dirs {
        let mut buf = Vec::new();
        let tried = if single {
            name
        } else {
            let dir: &[u8] = if dir.is_empty() { b"." } else { dir };
            if dir.len() + leaf.len() + 2 > libc::PATH_MAX as usize {
                continue;
            }
            buf.extend_from_slice(dir);
            buf.push(b'/');
            buf.extend_from_slice(leaf);
            buf.push(0);
            buf.as_ptr().cast()
        };
        let err = attempt(tried, argv);
        match err {
            0 | libc::E2BIG | libc::ENOMEM | libc::ETXTBSY => return err,
            libc::ELOOP | libc::ENAMETOOLONG | libc::ENOENT | libc::ENOTDIR => {}
            libc::ENOEXEC => {
                // a script without a #! line: the shell runs it
                let mut memp = vec![c"sh".as_ptr().cast_mut(), tried.cast_mut()];
                // SAFETY: a NULL-terminated vector.
                unsafe {
                    let mut k = 1;
                    while !argv.is_null() && !(*argv).is_null() && !(*argv.add(k)).is_null() {
                        memp.push(*argv.add(k));
                        k += 1;
                    }
                }
                memp.push(core::ptr::null_mut());
                return attempt(SB_BSHELL.as_ptr(), memp.as_ptr());
            }
            _ => {
                // SAFETY: a C string and a local.
                let there = unsafe {
                    let mut sb: libc::stat = core::mem::zeroed();
                    libc::stat(tried, &raw mut sb) == 0
                };
                if there {
                    if err != libc::EACCES {
                        return err;
                    }
                    eacces = true;
                }
            }
        }
    }
    if eacces { libc::EACCES } else { libc::ENOENT }
}

/// The guest's PATH, as the host's environment holds it.
fn sb_path_var() -> Option<&'static [u8]> {
    getenv(c"PATH").map(CStr::to_bytes)
}

/// # Safety
///
/// As [`sys_execve`]'s arguments.
unsafe fn sb_exec(
    vm: *mut Vm,
    cpu: *mut Cpu,
    path: *const c_char,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> i32 {
    // SAFETY: per the contract.
    unsafe { crate::syscall::guest_execve(vm, cpu, path, argv, envp) }
}

/// # Safety
///
/// As [`sb_exec`]; `name` and `argv` as [`sb_path_search`].
unsafe fn sb_exec_search(
    vm: *mut Vm,
    cpu: *mut Cpu,
    name: *const c_char,
    search: Option<&[u8]>,
    argv: *const *mut c_char,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let err = sb_path_search(name, search, argv, &mut |p, a| sb_exec(vm, cpu, p, a, environ));
        sb_posix(vm, cpu, err)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_execve(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (gargv, genv) = (sb_arg(cpu, 1), sb_arg(cpu, 2));
        let argv = sb_vector(gargv, SB_ARGV_MAX);
        let envp = sb_vector(genv, SB_ENV_MAX);
        let e = sb_exec(
            vm,
            cpu,
            sb_ptr(sb_arg(cpu, 0)),
            sb_vector_ptr(gargv, &argv),
            sb_vector_ptr(genv, &envp),
        );
        sb_posix(vm, cpu, e)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_execv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let gargv = sb_arg(cpu, 1);
        let argv = sb_vector(gargv, SB_ARGV_MAX);
        let e = sb_exec(vm, cpu, sb_ptr(sb_arg(cpu, 0)), sb_vector_ptr(gargv, &argv), environ);
        sb_posix(vm, cpu, e)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_execvp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let argv = sb_vector(sb_arg(cpu, 1), SB_ARGV_MAX);
        sb_exec_search(vm, cpu, sb_ptr(sb_arg(cpu, 0)), sb_path_var(), argv.as_ptr())
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_execv_p(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let argv = sb_vector(sb_arg(cpu, 2), SB_ARGV_MAX);
        let search = sb_ptr::<c_char>(sb_arg(cpu, 1));
        let search = if search.is_null() {
            SB_PATH_DEF
        } else {
            cstr_bytes(search)
        };
        sb_exec_search(vm, cpu, sb_ptr(sb_arg(cpu, 0)), Some(search), argv.as_ptr())
    }
}

/// The arguments from `first` up to the null, and the index after it.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn sb_list_argv(cpu: *const Cpu, first: usize) -> Result<(Vec<*mut c_char>, usize), i32> {
    let mut out = Vec::new();
    let mut i = first;
    // SAFETY: per the contract.
    unsafe {
        loop {
            let p = sb_arg(cpu, i);
            i += 1;
            if p == 0 {
                break;
            }
            if out.len() >= SB_ARGV_MAX - 1 {
                return Err(libc::E2BIG);
            }
            out.push(g2h(p).cast());
        }
    }
    out.push(core::ptr::null_mut());
    Ok((out, i))
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_execl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let e = match sb_list_argv(cpu, 1) {
            Ok((argv, _)) => sb_exec(vm, cpu, sb_ptr(sb_arg(cpu, 0)), argv.as_ptr(), environ),
            Err(e) => e,
        };
        sb_posix(vm, cpu, e)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_execle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let e = match sb_list_argv(cpu, 1) {
            Ok((argv, after)) => {
                let genv = sb_arg(cpu, after);
                let envp = sb_vector(genv, SB_ENV_MAX);
                sb_exec(
                    vm,
                    cpu,
                    sb_ptr(sb_arg(cpu, 0)),
                    argv.as_ptr(),
                    sb_vector_ptr(genv, &envp),
                )
            }
            Err(e) => e,
        };
        sb_posix(vm, cpu, e)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_execlp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        match sb_list_argv(cpu, 1) {
            Ok((argv, _)) => sb_exec_search(vm, cpu, sb_ptr(sb_arg(cpu, 0)), sb_path_var(), argv.as_ptr()),
            Err(e) => sb_posix(vm, cpu, e),
        }
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn sb_spawn(vm: *mut Vm, cpu: *mut Cpu, search: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (gpid, gargv, genv) = (sb_arg(cpu, 0), sb_arg(cpu, 4), sb_arg(cpu, 5));
        let argv = sb_vector(gargv, SB_ARGV_MAX);
        let envp = sb_vector(genv, SB_ENV_MAX);
        let (fa, attr) = (
            sb_ptr::<*mut c_void>(sb_arg(cpu, 2)),
            sb_ptr::<*mut c_void>(sb_arg(cpu, 3)),
        );
        let path = sb_ptr::<c_char>(sb_arg(cpu, 1));
        let argv = sb_vector_ptr(gargv, &argv);
        let envp = sb_vector_ptr(genv, &envp);
        let mut pid = 0;
        let mut attempt = |p: *const c_char, a: *const *mut c_char| {
            crate::syscall::guest_posix_spawn(vm, cpu, &raw mut pid, p, fa, attr, a, envp)
        };
        let e = if search {
            sb_path_search(path, sb_path_var(), argv, &mut attempt)
        } else {
            attempt(path, argv)
        };
        if e == 0 && gpid != 0 {
            ocerz_st(gpid, 4, u64::from(pid as u32));
        }
        sb_ret(vm, cpu, e.into())
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_posix_spawn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { sb_spawn(vm, cpu, false) }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_posix_spawnp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { sb_spawn(vm, cpu, true) }
}

/// system(3) calls in progress, and the dispositions they replaced.
struct SystemState {
    count: u32,
    intact: [u8; 16],
    quitact: [u8; 16],
}

static G_SB_SYSTEM: Mutex<SystemState> = Mutex::new(SystemState {
    count: 0,
    intact: [0; 16],
    quitact: [0; 16],
});

/// Ignores `sig` for the guest, keeping what it had in `saved`.
///
/// # Safety
///
/// `scratch` 32 writable guest bytes.
unsafe fn sb_ignore(
    vm: *mut Vm,
    cpu: *mut Cpu,
    sig: c_int,
    scratch: u64,
    saved: &mut [u8; 16],
    defaults: &mut libc::sigset_t,
    flags: &mut libc::c_short,
) {
    let (act, oact) = (scratch, scratch + 16);
    // SAFETY: per the contract.
    unsafe {
        ocerz_st(act, 8, libc::SIG_IGN as u64);
        ocerz_st(act + 8, 4, 0);
        ocerz_st(act + 12, 4, 0);
        crate::syscall::guest_sigaction_user(vm, cpu, sig, act, oact);
        core::ptr::copy_nonoverlapping(g2h(oact).cast::<u8>(), saved.as_mut_ptr(), 16);
        if ld(oact, 8) != libc::SIG_IGN as u64 {
            libc::sigaddset(defaults, sig);
            *flags |= libc::POSIX_SPAWN_SETSIGDEF as libc::c_short;
        }
    }
}

/// # Safety
///
/// As [`sb_ignore`].
unsafe fn sb_restore(vm: *mut Vm, cpu: *mut Cpu, sig: c_int, scratch: u64, saved: &[u8; 16]) {
    // SAFETY: per the contract.
    unsafe {
        core::ptr::copy_nonoverlapping(saved.as_ptr(), g2h(scratch).cast::<u8>(), 16);
        crate::syscall::guest_sigaction_user(vm, cpu, sig, scratch, 0);
    }
}

fn sb_exit_code(code: c_int) -> c_int {
    code << 8
}

/// Waits for `pid`, the wait status or -1.
fn sb_wait(pid: libc::pid_t) -> c_int {
    let mut pstat = 0;
    loop {
        // SAFETY: a local status.
        let w = unsafe { libc::wait4(pid, &raw mut pstat, 0, core::ptr::null_mut()) };
        if w != -1 {
            return pstat;
        }
        if errno() != libc::EINTR {
            return -1;
        }
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_system(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; the scratch area lies below the guest's red zone.
    unsafe {
        let gcmd = sb_arg(cpu, 0);
        if gcmd == 0 {
            let has = libc::access(SB_BSHELL.as_ptr(), libc::F_OK) != -1;
            return sb_ret(vm, cpu, has.into());
        }
        let scratch = ((*cpu).gpr[RSP as usize] - 128 - 64) & !0xf;
        let (set, oset) = (scratch + 32, scratch + 48);
        let mut defaults: libc::sigset_t = core::mem::zeroed();
        libc::sigemptyset(&raw mut defaults);
        let mut flags = libc::POSIX_SPAWN_SETSIGMASK as libc::c_short;
        {
            let mut st = G_SB_SYSTEM.lock().unwrap_or_else(PoisonError::into_inner);
            let first = st.count == 0;
            st.count += 1;
            if first {
                sb_ignore(
                    vm,
                    cpu,
                    libc::SIGINT,
                    scratch,
                    &mut st.intact,
                    &mut defaults,
                    &mut flags,
                );
                sb_ignore(
                    vm,
                    cpu,
                    libc::SIGQUIT,
                    scratch,
                    &mut st.quitact,
                    &mut defaults,
                    &mut flags,
                );
            }
        }
        ocerz_st(set, 4, 1 << (libc::SIGCHLD - 1));
        crate::syscall::guest_sigprocmask(vm, cpu, libc::SIG_BLOCK, set, oset);
        let old = ld(oset, 4) as libc::sigset_t;

        let mut attr: libc::posix_spawnattr_t = core::mem::zeroed();
        libc::posix_spawnattr_init(&raw mut attr);
        libc::posix_spawnattr_setsigmask(&raw mut attr, &raw const old);
        if flags & libc::POSIX_SPAWN_SETSIGDEF as libc::c_short != 0 {
            libc::posix_spawnattr_setsigdefault(&raw mut attr, &raw const defaults);
        }
        libc::posix_spawnattr_setflags(&raw mut attr, flags);
        let argv = [
            c"sh".as_ptr().cast_mut(),
            c"-c".as_ptr().cast_mut(),
            g2h(gcmd).cast(),
            core::ptr::null_mut(),
        ];
        let mut pid = 0;
        let err = crate::syscall::guest_posix_spawn(
            vm,
            cpu,
            &raw mut pid,
            SB_BSHELL.as_ptr(),
            core::ptr::null(),
            (&raw const attr).cast(),
            argv.as_ptr(),
            environ,
        );
        libc::posix_spawnattr_destroy(&raw mut attr);

        let pstat = match err {
            0 => sb_wait(pid),
            libc::ENOMEM | libc::EAGAIN => -1,
            _ => sb_exit_code(127),
        };
        let saved_errno = errno();
        {
            let mut st = G_SB_SYSTEM.lock().unwrap_or_else(PoisonError::into_inner);
            st.count -= 1;
            if st.count == 0 {
                sb_restore(vm, cpu, libc::SIGINT, scratch, &st.intact);
                sb_restore(vm, cpu, libc::SIGQUIT, scratch, &st.quitact);
            }
        }
        crate::syscall::guest_sigprocmask(vm, cpu, libc::SIG_SETMASK, oset, 0);
        set_errno(saved_errno);
        sb_ret(vm, cpu, pstat.into())
    }
}

/// The streams popen made and their children: (FILE, pid).
static G_SB_POPEN: Mutex<Vec<(usize, libc::pid_t)>> = Mutex::new(Vec::new());

fn popen_list() -> std::sync::MutexGuard<'static, Vec<(usize, libc::pid_t)>> {
    G_SB_POPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// popen(3) with the child started by the guest's posix_spawn.
///
/// # Safety
///
/// `command` and `kind` null or C strings.
unsafe fn sb_popen(
    vm: *mut Vm,
    cpu: *mut Cpu,
    command: *const c_char,
    kind: *const c_char,
) -> Result<*mut libc::FILE, i32> {
    if kind.is_null() {
        return Err(libc::EINVAL);
    }
    // SAFETY: per the contract.
    let kind = unsafe { cstr_bytes(kind) };
    let twoway = kind.contains(&b'+');
    let mode: &CStr = if twoway {
        c"r+"
    } else {
        match kind {
            b"r" => c"r",
            b"w" => c"w",
            _ => return Err(libc::EINVAL),
        }
    };
    let reads = mode.to_bytes()[0] == b'r';
    let mut pdes = [0; 2];
    // SAFETY: descriptors this function makes and hands on or closes.
    unsafe {
        let made = if twoway {
            libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, pdes.as_mut_ptr())
        } else {
            libc::pipe(pdes.as_mut_ptr())
        };
        if made < 0 {
            return Err(errno());
        }
        let (mine, other) = if reads { (pdes[0], pdes[1]) } else { (pdes[1], pdes[0]) };
        let iop = libc::fdopen(mine, mode.as_ptr());
        if iop.is_null() {
            let e = errno();
            libc::close(pdes[0]);
            libc::close(pdes[1]);
            return Err(e);
        }
        let mut fa: libc::posix_spawn_file_actions_t = core::mem::zeroed();
        let err = libc::posix_spawn_file_actions_init(&raw mut fa);
        if err != 0 {
            libc::fclose(iop);
            libc::close(other);
            return Err(err);
        }
        let dup2 = |fa: &mut libc::posix_spawn_file_actions_t, from, to| {
            libc::posix_spawn_file_actions_adddup2(fa, from, to);
        };
        let close = |fa: &mut libc::posix_spawn_file_actions_t, fd| {
            libc::posix_spawn_file_actions_addclose(fa, fd);
        };
        if reads {
            if pdes[1] != libc::STDOUT_FILENO {
                dup2(&mut fa, pdes[1], libc::STDOUT_FILENO);
                close(&mut fa, pdes[1]);
                if twoway {
                    dup2(&mut fa, libc::STDOUT_FILENO, libc::STDIN_FILENO);
                }
            } else if twoway && pdes[1] != libc::STDIN_FILENO {
                dup2(&mut fa, pdes[1], libc::STDIN_FILENO);
            }
            close(&mut fa, pdes[0]);
        } else {
            if pdes[0] != libc::STDIN_FILENO {
                dup2(&mut fa, pdes[0], libc::STDIN_FILENO);
                close(&mut fa, pdes[0]);
            }
            close(&mut fa, pdes[1]);
        }
        for &(fp, _) in popen_list().iter() {
            close(&mut fa, libc::fileno(fp as *mut libc::FILE));
        }

        let argv = [
            c"sh".as_ptr().cast_mut(),
            c"-c".as_ptr().cast_mut(),
            command.cast_mut(),
            core::ptr::null_mut(),
        ];
        let mut pid = 0;
        let err = crate::syscall::guest_posix_spawn(
            vm,
            cpu,
            &raw mut pid,
            SB_BSHELL.as_ptr(),
            (&raw const fa).cast(),
            core::ptr::null(),
            argv.as_ptr(),
            environ,
        );
        libc::posix_spawn_file_actions_destroy(&raw mut fa);
        if err == libc::ENOMEM || err == libc::EAGAIN {
            libc::fclose(iop);
            libc::close(other);
            return Err(err);
        }
        if err != 0 {
            pid = -1;
        }
        libc::close(other);
        popen_list().push((iop as usize, pid));
        fwide(iop, -1);
        Ok(iop)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_popen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let r = sb_popen(vm, cpu, sb_ptr(sb_arg(cpu, 0)), sb_ptr(sb_arg(cpu, 1)));
        if let Err(e) = r {
            set_errno(e);
        }
        sb_ret(vm, cpu, r.map_or(0, |f| sb_gaddr(f.cast()) as i64))
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_pclose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; only streams popen made are closed.
    unsafe {
        let iop = sb_ptr::<libc::FILE>(sb_arg(cpu, 0));
        let found = {
            let mut list = popen_list();
            list.iter()
                .position(|&(fp, _)| fp == iop as usize)
                .map(|k| list.remove(k))
        };
        let Some((_, pid)) = found else {
            return sb_ret(vm, cpu, -1);
        };
        libc::fclose(iop);
        let status = if pid < 0 { sb_exit_code(127) } else { sb_wait(pid) };
        sb_ret(vm, cpu, status.into())
    }
}

// ---- thread-specific data ----

const SB_KEY_FIRST: u64 = 256;
const SB_KEY_END: u64 = 768;
const SB_KEY_ROUNDS: u32 = 4;
const SB_RESERVED_FIRST: u64 = 10;

struct SbKey {
    used: AtomicBool,
    destructor: AtomicU64,
}

impl SbKey {
    #[allow(clippy::declare_interior_mutable_const)] // each use starts a slot of its own
    const NEW: SbKey = SbKey {
        used: AtomicBool::new(false),
        destructor: AtomicU64::new(0),
    };
}

static G_SB_KEYS: [SbKey; (SB_KEY_END - SB_KEY_FIRST) as usize] =
    [const { SbKey::NEW }; (SB_KEY_END - SB_KEY_FIRST) as usize];
static G_SB_RESERVED: [SbKey; SB_KEY_FIRST as usize] = [const { SbKey::NEW }; SB_KEY_FIRST as usize];
static G_SB_KEY_NEXT: Mutex<usize> = Mutex::new(0);

/// The record of `key`: a reserved one, or one pthread_key_create handed out.
fn sb_key(key: u64) -> Option<&'static SbKey> {
    if (SB_RESERVED_FIRST..SB_KEY_FIRST).contains(&key) {
        return Some(&G_SB_RESERVED[key as usize]);
    }
    if !(SB_KEY_FIRST..SB_KEY_END).contains(&key) {
        return None;
    }
    Some(&G_SB_KEYS[(key - SB_KEY_FIRST) as usize]).filter(|k| k.used.load(Acquire))
}

sys_call! {
    sys_pthread_key_create(cpu) {
        let (out, destructor) = (sb_arg(cpu, 0), sb_arg(cpu, 1));
        let got = {
            let mut next = G_SB_KEY_NEXT.lock().unwrap_or_else(PoisonError::into_inner);
            let n = G_SB_KEYS.len();
            let got = (0..n).map(|i| (*next + i) % n).find(|&at| !G_SB_KEYS[at].used.load(Acquire));
            if let Some(at) = got {
                G_SB_KEYS[at].destructor.store(destructor, Relaxed);
                G_SB_KEYS[at].used.store(true, Release);
                *next = at + 1;
            }
            got
        };
        match got {
            None => i64::from(libc::EAGAIN),
            Some(got) => {
                let key = SB_KEY_FIRST + got as u64;
                if (*cpu).gs_base != 0 {
                    ocerz_st((*cpu).gs_base + 8 * key, 8, 0);
                }
                ocerz_st(out, 8, key);
                0
            }
        }
    }
    sys_pthread_key_init_np(cpu) {
        let (key, destructor) = (u64::from(sb_arg(cpu, 0) as u32), sb_arg(cpu, 1));
        if !(SB_RESERVED_FIRST..SB_KEY_FIRST).contains(&key) {
            i64::from(libc::EINVAL)
        } else {
            G_SB_RESERVED[key as usize].destructor.store(destructor, Relaxed);
            G_SB_RESERVED[key as usize].used.store(true, Release);
            0
        }
    }
    sys_pthread_key_delete(cpu) {
        let which = sb_arg(cpu, 0);
        match if which >= SB_KEY_FIRST { sb_key(which) } else { None } {
            None => i64::from(libc::EINVAL),
            Some(k) => {
                k.used.store(false, Release);
                k.destructor.store(0, Relaxed);
                0
            }
        }
    }
    sys_pthread_setspecific(cpu) {
        let key = sb_arg(cpu, 0);
        if sb_key(key).is_none() || (*cpu).gs_base == 0 {
            i64::from(libc::EINVAL)
        } else {
            ocerz_st((*cpu).gs_base + 8 * key, 8, sb_arg(cpu, 1));
            0
        }
    }
    sys_pthread_getspecific(cpu) {
        let key = sb_arg(cpu, 0);
        let v = if sb_key(key).is_some() && (*cpu).gs_base != 0 { ld((*cpu).gs_base + 8 * key, 8) } else { 0 };
        v as i64
    }
}

/// Calls guest function `f` with one argument below the guest's stack.
///
/// # Safety
///
/// `vm`, `cpu` this thread's.
unsafe fn sb_call1(vm: *mut Vm, cpu: *mut Cpu, f: u64, value: u64) {
    let args = [value];
    // SAFETY: per the contract.
    unsafe { crate::vm::vm_call(vm, f, args.as_ptr(), 1, ((*cpu).gpr[RSP as usize] - 256) & !0xf) };
}

/// Runs the guest's thread-specific data destructors at thread exit.
///
/// # Safety
///
/// `vm`, `cpu` null or this thread's.
unsafe fn sb_key_destructors(vm: *mut Vm, cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        if env_set!(c"OCERZ_NO_TSD_DTORS") || vm.is_null() || cpu.is_null() || (*cpu).gs_base == 0 {
            return;
        }
        for _ in 0..SB_KEY_ROUNDS {
            let mut ran = false;
            let mut key = SB_RESERVED_FIRST;
            while key < SB_KEY_END && (*vm).exited == 0 {
                let this = key;
                key += 1;
                let reserved = this < SB_KEY_FIRST;
                let k = if reserved {
                    &G_SB_RESERVED[this as usize]
                } else {
                    &G_SB_KEYS[(this - SB_KEY_FIRST) as usize]
                };
                let used = k.used.load(Acquire);
                if reserved && !used {
                    continue;
                }
                let destructor = if used { k.destructor.load(Relaxed) } else { 0 };
                let slot = (*cpu).gs_base + 8 * this;
                let value = ld(slot, 8);
                if value == 0 {
                    continue;
                }
                ocerz_st(slot, 8, 0);
                if destructor == 0 {
                    continue;
                }
                sb_call1(vm, cpu, destructor, value);
                ran = true;
            }
            if !ran {
                break;
            }
        }
    }
}

// ---- threads ----

struct SbThreadStart {
    entry: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
}

extern "C" fn sb_thread_main(p: *mut c_void) -> *mut c_void {
    // SAFETY: the box sys_pthread_create made for this thread.
    let start = unsafe { Box::from_raw(p.cast::<SbThreadStart>()) };
    let SbThreadStart { entry, arg } = *start;
    // until a call that waits; see sys_cancel_open
    // SAFETY: the thread's own state.
    unsafe { pthread_setcancelstate(PTHREAD_CANCEL_DISABLE, core::ptr::null_mut()) };
    let result = entry(arg);
    let mut cpu = crate::vm::vm_current_cpu();
    // SAFETY: this thread's cpu.
    unsafe {
        if cpu.is_null() {
            cpu = crate::vm::thread_attach(crate::vm::vm_process());
        }
        if !cpu.is_null() {
            sb_key_destructors((*cpu).vm, cpu);
        }
    }
    result
}

/// The thread runs ocerz's translator and the guest on one stack, and translation alone can outgrow a small guest-sized
/// one (a Unity worker overflowed its guard page mid-translation).  Unless the guest brought its own stack memory, the
/// host thread gets at least this much, which costs address space only.
const SB_MIN_STACK: usize = 4 << 20;

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_pthread_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; the guest's attributes are a pthread_attr_t.
    unsafe {
        let (out, attr, routine, arg) = (sb_arg(cpu, 0), sb_arg(cpu, 1), sb_arg(cpu, 2), sb_arg(cpu, 3));
        let entry = if routine != 0 {
            crate::abi::abi_callback_intern(routine, c"p(p)".as_ptr())
        } else {
            core::ptr::null_mut()
        };
        if entry.is_null() {
            return sb_ret(vm, cpu, if routine != 0 { libc::EAGAIN } else { libc::EINVAL }.into());
        }
        let start = Box::into_raw(Box::new(SbThreadStart {
            entry: core::mem::transmute::<*mut c_void, extern "C" fn(*mut c_void) -> *mut c_void>(entry),
            arg: sb_ptr(arg),
        }));
        let given = sb_ptr::<libc::pthread_attr_t>(attr);
        let mut a: libc::pthread_attr_t = core::mem::zeroed();
        if given.is_null() {
            libc::pthread_attr_init(&raw mut a);
        } else {
            a = core::ptr::read(given);
        }
        let mut own_stack = core::ptr::null_mut();
        let mut size = 0;
        pthread_attr_getstackaddr(&raw const a, &raw mut own_stack);
        libc::pthread_attr_getstacksize(&raw const a, &raw mut size);
        if own_stack.is_null() && size < SB_MIN_STACK {
            libc::pthread_attr_setstacksize(&raw mut a, SB_MIN_STACK);
        }
        let mut made: libc::pthread_t = 0;
        let f = libc::pthread_create as *const c_void;
        let rc = sb_raised(SB_LIB, c"_pthread_create", c"i(ppc{p(p)}p)", f, || {
            libc::pthread_create(&raw mut made, &raw const a, sb_thread_main, start.cast())
        });
        if given.is_null() {
            libc::pthread_attr_destroy(&raw mut a);
        }
        if rc != 0 {
            drop(Box::from_raw(start));
        } else if out != 0 {
            ocerz_st(out, 8, made as u64);
        }
        sb_ret(vm, cpu, rc.into())
    }
}

/// The head of the calling thread's cleanup stack, `__cleanup_stack`, after the signature word of Darwin's pthread_t.
fn cleanup_stack() -> *mut *mut PthreadHandlerRec {
    // SAFETY: pthread_self is the thread's own structure.
    unsafe { (libc::pthread_self() as *mut u8).add(8).cast() }
}

/// Runs the guest's cleanup handlers from `head`, innermost first, taking each off the list.
///
/// # Safety
///
/// `head` a list of records, `vm`, `cpu` this thread's.
unsafe fn sb_run_cleanups(vm: *mut Vm, cpu: *mut Cpu, head: *mut *mut PthreadHandlerRec) {
    // SAFETY: per the contract.
    unsafe {
        while !(*head).is_null() && (*vm).exited == 0 {
            let rec = *head as u64;
            let (routine, value) = (ld(rec, 8), ld(rec + 8, 8));
            if crate::abi::abi_is_guest_code(routine) == 0 {
                break;
            }
            *head = ld(rec + 16, 8) as *mut PthreadHandlerRec;
            sb_call1(vm, cpu, routine, value);
        }
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_pthread_exit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let value = sb_ptr::<c_void>(sb_arg(cpu, 0));
        // The guest's pthread_cleanup_push is a macro that links its handler onto pthread_self()->__cleanup_stack, and
        // pthread_self is the host's, so the host's pthread_exit would call those x86 routines as arm64 code (Mono's
        // Boehm GC_thread_exit_proc when a Unity game quits).  They run as guest code first, innermost first, as Darwin
        // runs them before the key destructors.
        sb_run_cleanups(vm, cpu, cleanup_stack());
        sb_key_destructors(vm, cpu);
        pthread_exit(value)
    }
}

// Thread cancellation.  A guest thread is a host thread, and the host's cancellation is what cancels it: the kernel that
// wakes a thread out of read or a condition wait for a cancel is the host's.  What kept pthread_cancel a stub is where
// the host acts on one.  It acts at a cancellation point, and ocerz makes those for itself, reading a file or taking a
// lock inside the translator, where a thread that died would take the lock with it; and it then runs the thread's cleanup
// handlers, which the guest's pthread_cleanup_push links onto the host's own list as x86 routines.
//
// So the host's cancel state stays disabled on every thread that runs guest code (ocerz_thread_attach, the thread's first
// instruction and main), and the guest's own state and type are kept here, per thread, by the handlers of
// pthread_setcancelstate and pthread_setcanceltype.  A bridged call that waits in the kernel (bridge.rs,
// br_cross_waiting) is where a guest thread is at a cancellation point and nowhere inside ocerz: if the guest's state
// allows it, sys_cancel_open enables the host's for the length of that call, with a cleanup record of ocerz's own on top
// of the thread's list.  The host does the rest.  A cancel made while the thread ran guest code is only pending in the
// host's library, which pthread_testcancel acts on as the scope opens; one made while the thread waits reaches the
// kernel, which ends the wait.  Either way the host runs ocerz's record first, and sb_cancel_unwind runs the guest's
// handlers beneath it as the guest code they are, innermost first, then the guest's key destructors, and takes them off
// the list before the host reads on.  The thread's guest personality goes with the host thread, as it does when it
// returns.
//
// An asynchronous cancel type is kept and answered and acted on as a deferred one, which POSIX allows: the request may be
// acted on at any time.  The calls that wait through a handler of their own (sigsuspend, sigwait, pause) are not
// cancellation points here.
thread_local! {
    static T_CANCEL_OFF: Cell<bool> = const { Cell::new(false) };
    static T_CANCEL_ASYNC: Cell<bool> = const { Cell::new(false) };
}

/// Port of C `ocerz_sys_cancel_enabled` (src/sysbridge.c:1630).
pub fn sys_cancel_enabled() -> i32 {
    i32::from(!T_CANCEL_OFF.get())
}

unsafe extern "C" fn sb_cancel_unwind(arg: *mut c_void) {
    // SAFETY: the record sys_cancel_open made, on the thread being cancelled.
    unsafe {
        let s = arg.cast::<CancelScope>();
        let (vm, cpu) = ((*s).vm, (*s).cpu);
        let mut saved = core::mem::MaybeUninit::<BridgeFrame>::zeroed();
        crate::bridge::bridge_guest_enter(saved.as_mut_ptr());
        let fpcr = crate::abi::abi_round_swap(crate::abi::abi_round_of_mxcsr((*cpu).mxcsr));
        sb_run_cleanups(vm, cpu, &raw mut (*s).rec.next);
        sb_key_destructors(vm, cpu);
        crate::abi::abi_round_swap(fpcr & crate::abi::ABI_ROUND_MASK);
        crate::bridge::bridge_guest_leave(saved.as_ptr());
    }
}

/// Port of C `ocerz_sys_cancel_open` (src/sysbridge.c:1661).
///
/// # Safety
///
/// `s` writable and alive until [`sys_cancel_close`].
pub unsafe fn sys_cancel_open(vm: *mut Vm, cpu: *mut Cpu, s: *mut CancelScope) {
    let head = cleanup_stack();
    // SAFETY: per the contract.
    unsafe {
        s.write(CancelScope {
            rec: PthreadHandlerRec {
                routine: Some(sb_cancel_unwind),
                arg: s.cast(),
                next: *head,
            },
            vm,
            cpu,
        });
        *head = &raw mut (*s).rec;
        pthread_setcancelstate(PTHREAD_CANCEL_ENABLE, core::ptr::null_mut());
        pthread_testcancel();
    }
}

/// Port of C `ocerz_sys_cancel_close` (src/sysbridge.c:1674).
///
/// # Safety
///
/// `s` the scope [`sys_cancel_open`] filled.
pub unsafe fn sys_cancel_close(s: *mut CancelScope) {
    // SAFETY: per the contract.
    unsafe {
        pthread_setcancelstate(PTHREAD_CANCEL_DISABLE, core::ptr::null_mut());
        *cleanup_stack() = (*s).rec.next;
    }
}

sys_call! {
    sys_pthread_cancel(cpu) {
        let thread = sb_arg(cpu, 0) as libc::pthread_t;
        i64::from(if thread != 0 { pthread_cancel(thread) } else { libc::ESRCH })
    }
    sys_pthread_setcancelstate(cpu) {
        let state = sb_arg(cpu, 0) as c_int;
        let old = sb_arg(cpu, 1);
        if state != PTHREAD_CANCEL_ENABLE && state != PTHREAD_CANCEL_DISABLE {
            i64::from(libc::EINVAL)
        } else {
            if old != 0 {
                let was = if T_CANCEL_OFF.get() { PTHREAD_CANCEL_DISABLE } else { PTHREAD_CANCEL_ENABLE };
                ocerz_st(old, 4, was as u64);
            }
            T_CANCEL_OFF.set(state == PTHREAD_CANCEL_DISABLE);
            0
        }
    }
    sys_pthread_setcanceltype(cpu) {
        let kind = sb_arg(cpu, 0) as c_int;
        let old = sb_arg(cpu, 1);
        if kind != PTHREAD_CANCEL_DEFERRED && kind != PTHREAD_CANCEL_ASYNCHRONOUS {
            i64::from(libc::EINVAL)
        } else {
            if old != 0 {
                let was = if T_CANCEL_ASYNC.get() { PTHREAD_CANCEL_ASYNCHRONOUS } else { PTHREAD_CANCEL_DEFERRED };
                ocerz_st(old, 4, was as u64);
            }
            T_CANCEL_ASYNC.set(kind == PTHREAD_CANCEL_ASYNCHRONOUS);
            0
        }
    }
}

/// A cancellation point with nothing to wait for: the scope opens, which acts on a pending cancel, and closes.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_pthread_testcancel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if sys_cancel_enabled() != 0 {
            let mut scope = core::mem::MaybeUninit::<CancelScope>::uninit();
            sys_cancel_open(vm, cpu, scope.as_mut_ptr());
            sys_cancel_close(scope.as_mut_ptr());
        }
        sb_ret(vm, cpu, 0)
    }
}

// ---- glob and dispatch_main ----

sys_call! {
    sys_glob(cpu) {
        const GLOB_ALTDIRFUNC: c_int = 64;
        let flags = sb_arg(cpu, 1) as c_int;
        let errfunc = sb_arg(cpu, 2);
        let mut slot = 0;
        if flags & GLOB_ALTDIRFUNC != 0 {
            sb_refuse("_glob", "was given GLOB_ALTDIRFUNC, whose directory functions in glob_t are x86 code");
        }
        if errfunc != 0
            && (crate::abi::abi_callback_convert(errfunc, c"i(pi)".as_ptr(), &raw mut slot) != OK || slot == 0)
        {
            sb_refuse("_glob", "could not bind its error function to a callback");
        }
        let pattern = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let pglob = sb_ptr::<c_void>(sb_arg(cpu, 3));
        let efn = sb_ptr::<c_void>(slot);
        let f = glob as *const c_void;
        sb_raised(SB_LIB, c"_glob", c"i(pic{i(pi)}p)", f, || glob(pattern, flags, efn, pglob)).into()
    }
    sys_globfree(cpu) {
        let pglob = sb_ptr::<c_void>(sb_arg(cpu, 0));
        sb_raised(SB_LIB, c"_globfree", c"v(p)", globfree as *const c_void, || globfree(pglob));
        0
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_dispatch_main(vm: *mut Vm, _cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; CFRunLoopRun takes nothing.
    unsafe {
        if libc::pthread_main_np() == 0 {
            diag!("ocerz: bridge: dispatch_main() must be called on the main thread\n");
            crate::vm::vm_request_exit(vm, 134);
            return STEP_EXIT as i32;
        }
        let run =
            crate::bridge::bridge_host_symbol(crate::bridge::BRIDGE_COREFOUNDATION.as_ptr(), c"CFRunLoopRun".as_ptr());
        if run.is_null() {
            diag!("ocerz: bridge: dispatch_main needs the native CFRunLoopRun, which could not be found\n");
            libc::exit(crate::vdylib::BRIDGE_UNIMPL_EXIT as i32);
        }
        let run_fn: unsafe extern "C" fn() = core::mem::transmute(run);
        sb_raised(SB_LIB, c"_dispatch_main", c"v()", run, || -> i32 {
            loop {
                run_fn();
            }
        })
    }
}

// ---- Mach virtual memory ----

const KERN_SUCCESS: c_int = 0;
const KERN_INVALID_ARGUMENT: c_int = 4;
const KERN_NO_SPACE: c_int = 3;
const VM_FLAGS_FIXED: c_int = 0;
const VM_FLAGS_ANYWHERE: c_int = 1;
const VM_FLAGS_OVERWRITE: c_int = 0x4000;
const VM_PROT_READ: c_int = 1;
const VM_PROT_WRITE: c_int = 2;
const VM_PROT_EXECUTE: c_int = 4;

fn task_self() -> u32 {
    // SAFETY: the task's own port, set before main.
    unsafe { mach_task_self_ }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn sb_vm_region(vm: *mut Vm, cpu: *mut Cpu, export: &CStr) -> i32 {
    const VM_REGION_BASIC_INFO_64: c_int = 9;
    const VM_REGION_BASIC_INFO: c_int = 10;
    // SAFETY: per the contract; the guest's pointers go to the kernel.
    unsafe {
        let task = sb_arg(cpu, 0) as u32;
        let (addrp, sizep, info) = (sb_arg(cpu, 1), sb_arg(cpu, 2), sb_arg(cpu, 4));
        let flavor = sb_arg(cpu, 3) as c_int;
        let query = if addrp != 0 { ld(addrp, 8) } else { 0 };
        let count = sb_ptr::<u32>(sb_arg(cpu, 5));
        let object = sb_ptr::<u32>(sb_arg(cpu, 6));
        let f = mach_vm_region as *const c_void;
        let kr = sb_raised(SB_LIB, export, c"i(uppippp)", f, || {
            mach_vm_region(task, sb_ptr(addrp), sb_ptr(sizep), flavor, sb_ptr(info), count, object)
        });
        if kr == KERN_SUCCESS
            && task == task_self()
            && addrp != 0
            && sizep != 0
            && info != 0
            && (flavor == VM_REGION_BASIC_INFO_64 || flavor == VM_REGION_BASIC_INFO)
        {
            let (mut ga, mut gsz) = (query, 0);
            let (mut prot, mut maxprot) = (0, 0);
            crate::mem::guest_vm_region(&raw mut ga, &raw mut gsz, &raw mut prot, &raw mut maxprot);
            if (prot != 0 || maxprot != 0) && ((ga <= query && query - ga < gsz) || ga <= ld(addrp, 8)) {
                ocerz_st(addrp, 8, ga);
                ocerz_st(sizep, 8, gsz);
                ocerz_st(info, 4, prot.into());
                ocerz_st(info + 4, 4, maxprot.into());
            }
        }
        sb_ret(vm, cpu, kr.into())
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_mach_vm_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { sb_vm_region(vm, cpu, c"_mach_vm_region") }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_vm_region_64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { sb_vm_region(vm, cpu, c"_vm_region_64") }
}

// A fixed mach_vm_map below the low limit in a Wine process names the guest's shadow, not the host's address: Wine probes
// free space with FIXED and no OVERWRITE before it maps there, which the host answered for its own memory, and msync maps
// the wineserver's shared memory object.  The range is checked and claimed in ocerz's tables, and an object is mapped over
// the claimed shadow pages.
const SB_USER_VA_END: u64 = 0x0000_8000_0000_0000;

fn low_base() -> bool {
    crate::mem::LOW_BASE.load(Relaxed) != 0
}

/// With a low shadow, guest code reads every address below 12 GB through the shadow, so a host mapping the kernel placed
/// there would be one page to the caller and another to the code that uses it: MacNdCheese's wineserver keeps msync's wait
/// words in such pages and its wakes were lost.  An anywhere map the guest asks for searches from 12 GB up.
fn sb_anywhere_floor(target: u32, flags: c_int, addr: u64) -> u64 {
    if low_base() && target == task_self() && flags & VM_FLAGS_ANYWHERE != 0 && addr < crate::mem::LOW_LIMIT {
        return crate::mem::LOW_LIMIT;
    }
    addr
}

/// The arguments of mach_vm_map after the address.
struct VmMapArgs {
    size: u64,
    mask: u64,
    flags: c_int,
    object: u32,
    offset: u64,
    copy: c_int,
    cur: c_int,
    max: c_int,
    inherit: u32,
}

/// # Safety
///
/// `vm` valid.
unsafe fn sb_vm_map_low(vm: *mut Vm, addr: u64, a: &VmMapArgs) -> c_int {
    let size = a.size;
    if size == 0 || addr & (crate::mem::HOST_PAGE_SIZE - 1) != 0 {
        return KERN_INVALID_ARGUMENT;
    }
    if size > crate::mem::LOW_LIMIT - addr {
        return KERN_NO_SPACE;
    }
    if a.flags & VM_FLAGS_OVERWRITE == 0 && crate::mem::mem_range_in_use(addr, size) != 0 {
        return KERN_NO_SPACE;
    }
    if crate::mem::mem_pinned(addr, size) != 0 {
        return KERN_NO_SPACE;
    }
    // SAFETY: per the contract.
    unsafe { crate::jit::jit_invalidate_range(vm, addr, size) };
    let mut prot = 0;
    for (mach, posix) in [
        (VM_PROT_READ, libc::PROT_READ),
        (VM_PROT_WRITE, libc::PROT_WRITE),
        (VM_PROT_EXECUTE, libc::PROT_EXEC),
    ] {
        if a.cur & mach != 0 {
            prot |= posix;
        }
    }
    let map_prot = if a.object == 0 {
        prot
    } else {
        libc::PROT_READ | libc::PROT_WRITE
    };
    if crate::mem::map_fixed(addr, size, map_prot) != OK {
        return KERN_NO_SPACE;
    }
    if a.object == 0 {
        return KERN_SUCCESS;
    }
    let mut host = g2h(addr) as u64;
    // SAFETY: over pages just claimed.
    let kr = unsafe {
        mach_vm_map(
            task_self(),
            &raw mut host,
            size,
            0,
            VM_FLAGS_FIXED | VM_FLAGS_OVERWRITE,
            a.object,
            a.offset,
            a.copy,
            a.cur & !VM_PROT_EXECUTE,
            a.max,
            a.inherit,
        )
    };
    if kr != KERN_SUCCESS {
        crate::mem::unmap(addr, size);
    }
    kr
}

/// An anonymous fixed map above the low window is guest memory, as a fixed mmap is: cache mode claims it in ocerz's map
/// (syscall.rs) and so does this.  Sent to the host instead, it was a mapping ocerz did not know, and Wine's
/// anon_mmap_tryfixed - this map, then mmap(MAP_FIXED) over it - found its own reservation in the way, so Chromium's
/// 16 GB PartitionAlloc pools failed.
///
/// # Safety
///
/// `vm` valid.
unsafe fn sb_vm_map_claim(vm: *mut Vm, addr: u64, size: u64, flags: c_int) -> c_int {
    use crate::mem::{map_claim_fixed, map_claim_region, map_fixed, mem_register_range};
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    let ok = if flags & VM_FLAGS_OVERWRITE != 0 {
        map_fixed(addr, size, rw) == OK
            || (mem_register_range(addr, addr + size) == OK && map_fixed(addr, size, rw) == OK)
    } else {
        map_claim_fixed(addr, size, rw) == OK
            || map_claim_region(addr, size, rw) == OK
            || (mem_register_range(addr, addr + size) == OK && map_claim_region(addr, size, rw) == OK)
    };
    if !ok {
        return KERN_NO_SPACE;
    }
    // SAFETY: per the contract.
    unsafe { crate::jit::jit_invalidate_range(vm, addr, size) };
    KERN_SUCCESS
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_mach_vm_map(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; the guest's arguments are mach_vm_map's.
    unsafe {
        let target = sb_arg(cpu, 0) as u32;
        let addrp = sb_arg(cpu, 1);
        let a = VmMapArgs {
            size: sb_arg(cpu, 2),
            mask: sb_arg(cpu, 3),
            flags: sb_arg(cpu, 4) as c_int,
            object: sb_arg(cpu, 5) as u32,
            offset: sb_arg(cpu, 6),
            copy: sb_arg(cpu, 7) as c_int,
            cur: sb_arg(cpu, 8) as c_int,
            max: sb_arg(cpu, 9) as c_int,
            inherit: sb_arg(cpu, 10) as u32,
        };
        let fixed = a.flags & VM_FLAGS_ANYWHERE == 0;
        let mut addr = if addrp != 0 { ld(addrp, 8) } else { 0 };
        // An anywhere hint above user space cannot be met, and only an uninitialized variable passes one: MacNdCheese's
        // wineserver maps its msync pages from a stack slot x86 libsystem frames would have overwritten under Rosetta
        // and that native mode leaves holding old strings, so the hint is dropped.
        if !fixed && addr >= SB_USER_VA_END {
            addr = 0;
        }
        addr = sb_anywhere_floor(target, a.flags, addr);
        let own = target == task_self();
        if own && low_base() && fixed && addr < crate::mem::LOW_LIMIT {
            return sb_ret(vm, cpu, sb_vm_map_low(vm, addr, &a).into());
        }
        if own && fixed && a.size != 0 && a.object == 0 && addr >= crate::mem::LOW_LIMIT {
            return sb_ret(vm, cpu, sb_vm_map_claim(vm, addr, a.size, a.flags).into());
        }
        if own && fixed && a.size != 0 {
            crate::jit::jit_invalidate_range(vm, addr, a.size);
        }
        let f = mach_vm_map as *const c_void;
        let kr = sb_raised(SB_LIB, c"_mach_vm_map", c"i(upLLiuLiiiu)", f, || {
            mach_vm_map(
                target,
                &raw mut addr,
                a.size,
                a.mask,
                a.flags,
                a.object,
                a.offset,
                a.copy,
                a.cur & !VM_PROT_EXECUTE,
                a.max,
                a.inherit,
            )
        });
        if kr == KERN_SUCCESS && addrp != 0 {
            ocerz_st(addrp, 8, addr);
        }
        sb_ret(vm, cpu, kr.into())
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_mach_vm_remap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let target = sb_arg(cpu, 0) as u32;
        let (addrp, curp, maxp) = (sb_arg(cpu, 1), sb_arg(cpu, 8), sb_arg(cpu, 9));
        let (size, mask) = (sb_arg(cpu, 2), sb_arg(cpu, 3));
        let flags = sb_arg(cpu, 4) as c_int;
        let (source_task, source) = (sb_arg(cpu, 5) as u32, sb_arg(cpu, 6));
        let (copy, inherit) = (sb_arg(cpu, 7) as c_int, sb_arg(cpu, 10) as u32);
        let mut addr = if addrp != 0 { ld(addrp, 8) } else { 0 };
        let (mut cur, mut max) = (0, 0);
        addr = sb_anywhere_floor(target, flags, addr);
        if target == task_self() && flags & VM_FLAGS_ANYWHERE == 0 && size != 0 {
            crate::jit::jit_invalidate_range(vm, addr, size);
        }
        let f = mach_vm_remap as *const c_void;
        let kr = sb_raised(SB_LIB, c"_mach_vm_remap", c"i(upLLiuLippu)", f, || {
            mach_vm_remap(
                target,
                &raw mut addr,
                size,
                mask,
                flags,
                source_task,
                source,
                copy,
                &raw mut cur,
                &raw mut max,
                inherit,
            )
        });
        if kr == KERN_SUCCESS {
            if addrp != 0 {
                ocerz_st(addrp, 8, addr);
            }
            if curp != 0 {
                ocerz_st(curp, 4, u64::from(cur as u32));
            }
            if maxp != 0 {
                ocerz_st(maxp, 4, u64::from(max as u32));
            }
        }
        sb_ret(vm, cpu, kr.into())
    }
}

/// The guest stack of `thread`, when it is one ocerz runs.
///
/// # Safety
///
/// `vm` valid.
unsafe fn guest_stack(vm: *mut Vm, thread: *mut c_void) -> Option<(u64, u64)> {
    // SAFETY: per the contract.
    unsafe { crate::vm::vm_guest_stack(vm, thread) }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_pthread_get_stackaddr_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let thread = sb_ptr::<c_void>(sb_arg(cpu, 0));
        let at = match guest_stack(vm, thread) {
            Some((_, hi)) => hi,
            None => sb_gaddr(libc::pthread_get_stackaddr_np(thread as libc::pthread_t)),
        };
        sb_ret(vm, cpu, at as i64)
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_pthread_get_stacksize_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let thread = sb_ptr::<c_void>(sb_arg(cpu, 0));
        let size = match guest_stack(vm, thread) {
            Some((lo, hi)) => hi - lo,
            None => libc::pthread_get_stacksize_np(thread as libc::pthread_t) as u64,
        };
        sb_ret(vm, cpu, size as i64)
    }
}

// ---- the machine ----

const SC_PAGESIZE: c_int = 29;

sys_call! {
    sys_getpagesize(_cpu) { GUEST_PAGE_SIZE as i64 }
    sys_sysconf(cpu) {
        let name = sb_arg(cpu, 0) as c_int;
        if name == SC_PAGESIZE {
            GUEST_PAGE_SIZE as i64
        } else {
            sb_raised(SB_LIB, c"_sysconf", c"l(i)", libc::sysconf as *const c_void, || libc::sysconf(name))
        }
    }
    sys_host_page_size(cpu) {
        let out = sb_arg(cpu, 1);
        if out != 0 {
            ocerz_st(out, 8, GUEST_PAGE_SIZE);
        }
        KERN_SUCCESS.into()
    }
}

fn sb_sysctl_page_size(is_page_size: bool, oldp: u64, oldlenp: u64, r: c_int) {
    if !is_page_size || r != 0 || oldp == 0 || oldlenp == 0 {
        return;
    }
    let len = ld(oldlenp, 8);
    if len == 4 || len == 8 {
        ocerz_st(oldp, len as i32, GUEST_PAGE_SIZE);
    }
}

/// Answers `name` from the values an x86 process is told (syscall.rs), in the way the kernel lets one be read; `None`
/// when it has none.
///
/// # Safety
///
/// `name` null or a C string; `vm`, `cpu` at the call.
unsafe fn sb_sysctl_x86(vm: *mut Vm, cpu: *mut Cpu, name: *const c_char, oldp: u64, oldlenp: u64) -> Option<i32> {
    let mut s = core::ptr::null();
    let (mut v, mut width) = (0, 0);
    // SAFETY: per the contract.
    unsafe {
        if name.is_null() || crate::syscall::sysctl_x86_value(name, &raw mut s, &raw mut v, &raw mut width) == 0 {
            return None;
        }
        let need = if s.is_null() {
            u64::from(width)
        } else {
            cstr_bytes(s).len() as u64 + 1
        };
        if oldp != 0 {
            let cap = if oldlenp != 0 { ld(oldlenp, 8) } else { need };
            if cap < need {
                if oldlenp != 0 {
                    ocerz_st(oldlenp, 8, need);
                }
                set_errno(libc::ENOMEM);
                return Some(sb_ret(vm, cpu, -1));
            }
            if s.is_null() {
                ocerz_st(oldp, need as i32, v);
            } else {
                core::ptr::copy(s.cast::<u8>(), g2h(oldp).cast::<u8>(), need as usize);
            }
        }
        if oldlenp != 0 {
            ocerz_st(oldlenp, 8, need);
        }
        Some(sb_ret(vm, cpu, 0))
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_sysctl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    const CTL_HW: i32 = 6;
    const HW_PAGESIZE: i32 = 7;
    // SAFETY: per the contract.
    unsafe {
        let mib = sb_ptr::<c_int>(sb_arg(cpu, 0));
        let n = sb_arg(cpu, 1) as u32;
        let (oldp, oldlenp) = (sb_arg(cpu, 2), sb_arg(cpu, 3));
        let page = !mib.is_null() && n == 2 && *mib == CTL_HW && *mib.add(1) == HW_PAGESIZE;
        if !mib.is_null() && !page && sb_arg(cpu, 4) == 0 {
            let name = crate::syscall::sysctl_x86_name(mib, n);
            if let Some(step) = sb_sysctl_x86(vm, cpu, name, oldp, oldlenp) {
                return step;
            }
        }
        let (newp, newlen) = (sb_ptr::<c_void>(sb_arg(cpu, 4)), sb_arg(cpu, 5) as usize);
        let f = libc::sysctl as *const c_void;
        let r = sb_raised(SB_LIB, c"_sysctl", c"i(pupppL)", f, || {
            libc::sysctl(mib, n, sb_ptr(oldp), sb_ptr(oldlenp), newp, newlen)
        });
        sb_sysctl_page_size(page, oldp, oldlenp, r);
        sb_ret(vm, cpu, r.into())
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_sysctlbyname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let name = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let (oldp, oldlenp) = (sb_arg(cpu, 1), sb_arg(cpu, 2));
        let page = !name.is_null() && matches!(cstr_bytes(name), b"hw.pagesize" | b"hw.pagesize32" | b"vm.pagesize");
        if !page
            && sb_arg(cpu, 3) == 0
            && let Some(step) = sb_sysctl_x86(vm, cpu, name, oldp, oldlenp)
        {
            return step;
        }
        let (newp, newlen) = (sb_ptr::<c_void>(sb_arg(cpu, 3)), sb_arg(cpu, 4) as usize);
        let f = libc::sysctlbyname as *const c_void;
        let r = sb_raised(SB_LIB, c"_sysctlbyname", c"i(ppppL)", f, || {
            libc::sysctlbyname(name, sb_ptr(oldp), sb_ptr(oldlenp), newp, newlen)
        });
        sb_sysctl_page_size(page, oldp, oldlenp, r);
        sb_ret(vm, cpu, r.into())
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_sysctlnametomib(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let name = sb_ptr::<c_char>(sb_arg(cpu, 0));
        let mibp = sb_ptr::<c_int>(sb_arg(cpu, 1));
        let sizep = sb_ptr::<usize>(sb_arg(cpu, 2));
        let mut mib = [0; 2];
        if !name.is_null()
            && !mibp.is_null()
            && !sizep.is_null()
            && crate::syscall::sysctl_x86_mib(name, mib.as_mut_ptr()) != 0
        {
            if *sizep < 2 {
                return sb_result(vm, cpu, Err(libc::ENOMEM));
            }
            *mibp = mib[0];
            *mibp.add(1) = mib[1];
            *sizep = 2;
            return sb_ret(vm, cpu, 0);
        }
        let f = libc::sysctlnametomib as *const c_void;
        let r = sb_raised(SB_LIB, c"_sysctlnametomib", c"i(ppp)", f, || {
            libc::sysctlnametomib(name, mibp, sizep)
        });
        sb_ret(vm, cpu, r.into())
    }
}

/// The machine an x86 process is told it runs on; the rest is the host's, struct utsname being the same on both.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn sys_uname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let u = sb_ptr::<libc::utsname>(sb_arg(cpu, 0));
        let r = sb_raised(SB_LIB, c"_uname", c"i(p)", libc::uname as *const c_void, || {
            libc::uname(u)
        });
        if r == 0 {
            crate::util::cbuf_set(&mut (*u).machine, b"x86_64");
        }
        sb_ret(vm, cpu, r.into())
    }
}

// ---- the sandbox ----

const SB_SANDBOX_LIB: &CStr = c"/usr/lib/libsandbox.1.dylib";

sys_call! {
    sys_sandbox_check(cpu) {
        const SB_SANDBOX_FILTER_MASK: c_int = 0x3fff_ffff;
        let pid = sb_arg(cpu, 0) as libc::pid_t;
        let operation = sb_ptr::<c_char>(sb_arg(cpu, 1));
        let kind = sb_arg(cpu, 2) as c_int;
        let filtered = sb_ptr::<c_void>(sb_arg(cpu, 3));
        let f = sandbox_check as *const c_void;
        sb_raised(SB_LIB, c"_sandbox_check", c"i(ipi)", f, || {
            if kind & SB_SANDBOX_FILTER_MASK != 0 {
                sandbox_check(pid, operation, kind, filtered)
            } else {
                sandbox_check(pid, operation, kind)
            }
        })
        .into()
    }
}

/// The host's `name`, from `lib` or from whatever is loaded; 0 when it has none.
fn sb_sandbox_sym(lib: Option<&CStr>, name: &CStr) -> *mut c_void {
    // SAFETY: C strings.
    unsafe {
        let h = lib.map_or(libc::RTLD_DEFAULT, |l| libc::dlopen(l.as_ptr(), libc::RTLD_LAZY));
        if h.is_null() { h } else { libc::dlsym(h, name.as_ptr()) }
    }
}

/// The sandbox entry points: the databases are read before the guest closes itself in.
macro_rules! sys_sandbox {
    ($($fname:ident($cpu:ident, $lib:expr, $sym:literal, $export:literal, $sig:literal,
        $shown:expr) -> ($($t:ty),*) ($($a:expr),*);)+) => {$(
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $fname(vm: *mut Vm, $cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract; the symbol has this type.
            unsafe {
                let host = sb_sandbox_sym($lib, $sym);
                crate::apidb::apidb_preload();
                let mut r = -1;
                sb_raised($shown, $export, $sig, host, || {
                    if !host.is_null() {
                        let f: unsafe extern "C" fn($($t),*) -> c_int = core::mem::transmute(host);
                        r = f($($a),*);
                    }
                });
                sb_ret(vm, $cpu, r.into())
            }
        }
    )+};
}

sys_sandbox! {
    sys_sandbox_init(cpu, None, c"sandbox_init", c"_sandbox_init", c"i(pLp)", SB_LIB)
        -> (*const c_char, u64, *mut *mut c_char)
        (sb_ptr(sb_arg(cpu, 0)), sb_arg(cpu, 1), sb_ptr(sb_arg(cpu, 2)));
    sys_sandbox_init_with_parameters(cpu, None, c"sandbox_init_with_parameters", c"_sandbox_init_with_parameters",
        c"i(pLpp)", SB_LIB) -> (*const c_char, u64, *const *const c_char, *mut *mut c_char)
        (sb_ptr(sb_arg(cpu, 0)), sb_arg(cpu, 1), sb_ptr(sb_arg(cpu, 2)), sb_ptr(sb_arg(cpu, 3)));
    sys_sandbox_ms(cpu, None, c"__sandbox_ms", c"___sandbox_ms", c"i(pip)", SB_LIB)
        -> (*const c_char, c_int, *mut c_void)
        (sb_ptr(sb_arg(cpu, 0)), sb_arg(cpu, 1) as c_int, sb_ptr(sb_arg(cpu, 2)));
    sys_sandbox_apply(cpu, Some(SB_SANDBOX_LIB), c"sandbox_apply", c"_sandbox_apply", c"i(p)", SB_SANDBOX_LIB)
        -> (*mut c_void)
        (sb_ptr(sb_arg(cpu, 0)));
}
