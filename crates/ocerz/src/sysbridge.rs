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
//! -path which image to load and handed the guest's argv whole, argv[0]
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
use crate::vm::Vm;

/// C `OCERZ_JB_MASK`.
pub const JB_MASK: u64 = 80u64;

/// C `OCERZ_JB_SAVEMASK`.
pub const JB_SAVEMASK: u64 = 84u64;

/// C `OCERZ_JB_ONSSTACK`.
pub const JB_ONSSTACK: u64 = 88u64;

/// C `OCERZ_JB_OCERZ_MAGIC`.
pub const JB_OCERZ_MAGIC: u64 = 96u64;

/// C `OCERZ_JB_OCERZ_LEVEL`.
pub const JB_OCERZ_LEVEL: u64 = 104u64;

/// C `OCERZ_JB_MAGIC`.
pub const JB_MAGIC: u64 = 0x4a4d50427a65636fu64;

/// C `OcerzCancelScope` (sysbridge.h:117).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CancelScope {
    pub rec: crate::sysbridge::PthreadHandlerRec,
    pub vm: *mut Vm,
    pub cpu: *mut Cpu,
}

const _: () = {
    assert!(core::mem::offset_of!(CancelScope, rec) == 0);
    assert!(core::mem::offset_of!(CancelScope, vm) == 24);
    assert!(core::mem::offset_of!(CancelScope, cpu) == 32);
    assert!(core::mem::size_of::<CancelScope>() == 40);
    assert!(core::mem::align_of::<CancelScope>() == 8);
};

impl Default for CancelScope {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `SB_LIB` (src/sysbridge.c:299).
const SB_LIB: &core::ffi::CStr = crate::bridge::BRIDGE_LIBSYSTEM;

/// C `SB_ARGV_MAX` (src/sysbridge.c:300).
const SB_ARGV_MAX: u64 = 256u64;

/// C `SB_ENV_MAX` (src/sysbridge.c:301).
const SB_ENV_MAX: u64 = 512u64;

/// C `JB_RBX` (src/sysbridge.c:303).
const JB_RBX: u64 = 0u64;

/// C `JB_RBP` (src/sysbridge.c:304).
const JB_RBP: u64 = 8u64;

/// C `JB_RSP` (src/sysbridge.c:305).
const JB_RSP: u64 = 16u64;

/// C `JB_R12` (src/sysbridge.c:306).
const JB_R12: u64 = 24u64;

/// C `JB_R13` (src/sysbridge.c:307).
const JB_R13: u64 = 32u64;

/// C `JB_R14` (src/sysbridge.c:308).
const JB_R14: u64 = 40u64;

/// C `JB_R15` (src/sysbridge.c:309).
const JB_R15: u64 = 48u64;

/// C `JB_RIP` (src/sysbridge.c:310).
const JB_RIP: u64 = 56u64;

/// C `JB_MXCSR` (src/sysbridge.c:311).
const JB_MXCSR: u64 = 72u64;

/// C `JB_FPCW` (src/sysbridge.c:312).
const JB_FPCW: u64 = 76u64;

/// C `JB_TSD_PTR_MUNGE` (src/sysbridge.c:313).
const JB_TSD_PTR_MUNGE: u64 = 0x38u64;

/// Port of C `sb_arg` (src/sysbridge.c:315).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_arg(cpu: *const Cpu, i: i32) -> u64 {
    todo!("port sb_arg")
}

/// Port of C `sb_ptr` (src/sysbridge.c:323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_ptr(g: u64) -> *mut c_void {
    todo!("port sb_ptr")
}

/// Port of C `sb_ret` (src/sysbridge.c:328).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_ret(vm: *mut Vm, cpu: *mut Cpu, r: i64) -> i32 {
    todo!("port sb_ret")
}

/// Port of C `sb_posix` (src/sysbridge.c:334).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_posix(vm: *mut Vm, cpu: *mut Cpu, err: i32) -> i32 {
    todo!("port sb_posix")
}

/// Port of C `sb_refuse` (src/sysbridge.c:343).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_refuse(sym: *const c_char, why: *const c_char) {
    todo!("port sb_refuse")
}

/// Port of C `sb_vector` (src/sysbridge.c:349).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_vector(gv: u64, out: *mut *mut c_char, cap: i32) -> i32 {
    todo!("port sb_vector")
}

/// Port of C `sb_open_mode` (src/sysbridge.c:359).
fn sb_open_mode(flags: i32, raw: u64) -> i32 {
    todo!("port sb_open_mode")
}

/// Port of C `ocerz_sys_open` (src/sysbridge.c:368).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_open(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_open")
}

/// Port of C `ocerz_sys_open_nocancel` (src/sysbridge.c:380).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_open_nocancel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_open_nocancel")
}

/// Port of C `ocerz_sys_openat` (src/sysbridge.c:393).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_openat(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_openat")
}

/// Port of C `ocerz_sys_openat_nocancel` (src/sysbridge.c:406).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_openat_nocancel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_openat_nocancel")
}

/// Port of C `ocerz_sys_open_dprotected_np` (src/sysbridge.c:420).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_open_dprotected_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_open_dprotected_np")
}

/// Port of C `ocerz_sys_openat_dprotected_np` (src/sysbridge.c:435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_openat_dprotected_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_openat_dprotected_np")
}

/// Port of C `ocerz_sys_guarded_open_np` (src/sysbridge.c:451).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_guarded_open_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_guarded_open_np")
}

/// Port of C `ocerz_sys_guarded_open_dprotected_np` (src/sysbridge.c:465).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_guarded_open_dprotected_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_guarded_open_dprotected_np")
}

/// Port of C `sb_arg128` (src/sysbridge.c:485).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_arg128(cpu: *const Cpu, first: i32) -> u128 {
    todo!("port sb_arg128")
}

/// Port of C `sb_ret128` (src/sysbridge.c:490).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_ret128(vm: *mut Vm, cpu: *mut Cpu, v: u128) -> i32 {
    todo!("port sb_ret128")
}

/// Port of C `sb_div128_zero` (src/sysbridge.c:496).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_div128_zero(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sb_div128_zero")
}

/// Port of C `ocerz_sys_udivti3` (src/sysbridge.c:510).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_udivti3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_udivti3")
}

/// Port of C `ocerz_sys_umodti3` (src/sysbridge.c:516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_umodti3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_umodti3")
}

/// Port of C `ocerz_sys_udivmodti4` (src/sysbridge.c:522).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_udivmodti4(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_udivmodti4")
}

/// Port of C `sb_i128_min` (src/sysbridge.c:536).
fn sb_i128_min() -> i128 {
    todo!("port sb_i128_min")
}

/// Port of C `ocerz_sys_divti3` (src/sysbridge.c:541).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_divti3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_divti3")
}

/// Port of C `ocerz_sys_modti3` (src/sysbridge.c:549).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_modti3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_modti3")
}

/// Port of C `ocerz_sys_clzti2` (src/sysbridge.c:557).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_clzti2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_clzti2")
}

/// Port of C `sb_xmm0` (src/sysbridge.c:565).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_xmm0(cpu: *const Cpu, single: i32) -> f64 {
    todo!("port sb_xmm0")
}

/// Port of C `sb_fix_signed` (src/sysbridge.c:579).
fn sb_fix_signed(d: f64) -> u128 {
    todo!("port sb_fix_signed")
}

/// Port of C `sb_fix_unsigned` (src/sysbridge.c:590).
fn sb_fix_unsigned(d: f64) -> u128 {
    todo!("port sb_fix_unsigned")
}

/// Port of C `ocerz_sys_fixdfti` (src/sysbridge.c:601).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fixdfti(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fixdfti")
}

/// Port of C `ocerz_sys_fixsfti` (src/sysbridge.c:606).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fixsfti(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fixsfti")
}

/// Port of C `ocerz_sys_fixunsdfti` (src/sysbridge.c:611).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fixunsdfti(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fixunsdfti")
}

/// Port of C `ocerz_sys_fixunssfti` (src/sysbridge.c:616).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fixunssfti(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fixunssfti")
}

/// C `SB_FE_ALL` (src/sysbridge.c:621).
const SB_FE_ALL: u64 = 0x3fu64;

/// C `SB_FE_INVALID` (src/sysbridge.c:622).
const SB_FE_INVALID: u64 = 0x01u64;

/// C `SB_FE_OVERFLOW` (src/sysbridge.c:623).
const SB_FE_OVERFLOW: u64 = 0x08u64;

/// C `SB_FE_UNDERFLOW` (src/sysbridge.c:624).
const SB_FE_UNDERFLOW: u64 = 0x10u64;

/// C `SB_FE_INEXACT` (src/sysbridge.c:625).
const SB_FE_INEXACT: u64 = 0x20u64;

// TODO(port): C macro SB_FE_ROUND = 0xc00u (src/sysbridge.c:626)

/// C `SB_FE_MASKS` (src/sysbridge.c:627).
const SB_FE_MASKS: u64 = 0x1f80u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/sysbridge.c:629:14)` (sysbridge.c:629).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GSbFeFlagsT {
    pub x86: u32,
    pub fpsr: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GSbFeFlagsT, x86) == 0);
    assert!(core::mem::offset_of!(GSbFeFlagsT, fpsr) == 8);
    assert!(core::mem::size_of::<GSbFeFlagsT>() == 16);
    assert!(core::mem::align_of::<GSbFeFlagsT>() == 8);
};

impl Default for GSbFeFlagsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/sysbridge.c:632
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/sysbridge.c:629:14)[6] g_sb_fe_flags` (src/sysbridge.c:632).
static G_SB_FE_FLAGS: crate::util::RacyCell<[GSbFeFlagsT; 6]> =
    // SAFETY: all-zero bytes are a valid `[GSbFeFlagsT; 6]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `sb_fe_raised` (src/sysbridge.c:637).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_fe_raised(cpu: *const Cpu) -> u32 {
    todo!("port sb_fe_raised")
}

/// Port of C `sb_fe_clear` (src/sysbridge.c:647).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_fe_clear(cpu: *mut Cpu, e: u32) {
    todo!("port sb_fe_clear")
}

/// Port of C `sb_fe_raise` (src/sysbridge.c:660).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_fe_raise(cpu: *mut Cpu, e: u32) {
    todo!("port sb_fe_raise")
}

/// Port of C `sb_fe_store` (src/sysbridge.c:668).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_fe_store(cpu: *mut Cpu, env: u64) {
    todo!("port sb_fe_store")
}

/// Port of C `sb_fe_load` (src/sysbridge.c:676).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_fe_load(cpu: *mut Cpu, env: u64) {
    todo!("port sb_fe_load")
}

/// Port of C `ocerz_sys_feclearexcept` (src/sysbridge.c:685).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_feclearexcept(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_feclearexcept")
}

/// Port of C `ocerz_sys_feraiseexcept` (src/sysbridge.c:691).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_feraiseexcept(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_feraiseexcept")
}

/// Port of C `ocerz_sys_fetestexcept` (src/sysbridge.c:697).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fetestexcept(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fetestexcept")
}

/// Port of C `ocerz_sys_fegetexceptflag` (src/sysbridge.c:702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fegetexceptflag(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fegetexceptflag")
}

/// Port of C `ocerz_sys_fesetexceptflag` (src/sysbridge.c:708).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fesetexceptflag(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fesetexceptflag")
}

/// Port of C `ocerz_sys_fegetround` (src/sysbridge.c:717).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fegetround(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fegetround")
}

/// Port of C `ocerz_sys_fesetround` (src/sysbridge.c:722).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fesetround(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fesetround")
}

/// Port of C `ocerz_sys_fegetenv` (src/sysbridge.c:733).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fegetenv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fegetenv")
}

/// Port of C `ocerz_sys_fesetenv` (src/sysbridge.c:739).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fesetenv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fesetenv")
}

/// Port of C `ocerz_sys_feholdexcept` (src/sysbridge.c:745).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_feholdexcept(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_feholdexcept")
}

/// Port of C `ocerz_sys_feupdateenv` (src/sysbridge.c:754).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_feupdateenv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_feupdateenv")
}

/// Port of C `sb_fcntl_takes_pointer` (src/sysbridge.c:762).
fn sb_fcntl_takes_pointer(cmd: i32) -> i32 {
    todo!("port sb_fcntl_takes_pointer")
}

/// Port of C `sb_fcntl_arg` (src/sysbridge.c:780).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_fcntl_arg(cmd: i32, raw: u64) -> *mut c_void {
    todo!("port sb_fcntl_arg")
}

/// Port of C `ocerz_sys_fcntl` (src/sysbridge.c:785).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fcntl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fcntl")
}

/// Port of C `ocerz_sys_fcntl_nocancel` (src/sysbridge.c:797).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fcntl_nocancel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fcntl_nocancel")
}

/// Port of C `ocerz_sys_ioctl` (src/sysbridge.c:810).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_ioctl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_ioctl")
}

/// Port of C `ocerz_sys_sem_open` (src/sysbridge.c:823).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sem_open(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sem_open")
}

/// Port of C `ocerz_sys_shm_open` (src/sysbridge.c:835).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_shm_open(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_shm_open")
}

/// Port of C `ocerz_sys_semctl` (src/sysbridge.c:846).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_semctl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_semctl")
}

/// Port of C `ocerz_sys_ulimit` (src/sysbridge.c:865).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_ulimit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_ulimit")
}

/// Port of C `ocerz_sys_mmap` (src/sysbridge.c:875).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_mmap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_mmap")
}

/// Port of C `ocerz_sys_munmap` (src/sysbridge.c:887).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_munmap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_munmap")
}

/// Port of C `ocerz_sys_mprotect` (src/sysbridge.c:892).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_mprotect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_mprotect")
}

/// Port of C `ocerz_sys_madvise` (src/sysbridge.c:898).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_madvise(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_madvise")
}

/// Port of C `ocerz_sys_vm_allocate` (src/sysbridge.c:904).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_vm_allocate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_vm_allocate")
}

/// Port of C `ocerz_sys_vm_deallocate` (src/sysbridge.c:910).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_vm_deallocate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_vm_deallocate")
}

/// Port of C `ocerz_sys_vm_protect` (src/sysbridge.c:916).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_vm_protect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_vm_protect")
}

/// Port of C `sb_jmp_token` (src/sysbridge.c:923).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_jmp_token(cpu: *const Cpu) -> u64 {
    todo!("port sb_jmp_token")
}

/// Port of C `sb_jmp_save` (src/sysbridge.c:929).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_jmp_save(vm: *mut Vm, cpu: *mut Cpu, env: u64, save_mask: i32) {
    todo!("port sb_jmp_save")
}

/// Port of C `sb_jmp_check` (src/sysbridge.c:951).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_jmp_check(env: u64, sym: *const c_char) {
    todo!("port sb_jmp_check")
}

/// Port of C `sb_jmp` (src/sysbridge.c:978).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_jmp(vm: *mut Vm, cpu: *mut Cpu, env: u64, val: u32, restore_mask: i32, sym: *const c_char) -> i32 {
    todo!("port sb_jmp")
}

/// Port of C `ocerz_sys_setjmp` (src/sysbridge.c:1006).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_setjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_setjmp")
}

/// Port of C `ocerz_sys__setjmp` (src/sysbridge.c:1012).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_u_setjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys__setjmp")
}

/// Port of C `ocerz_sys_sigsetjmp` (src/sysbridge.c:1018).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sigsetjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sigsetjmp")
}

/// Port of C `ocerz_sys_longjmp` (src/sysbridge.c:1027).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_longjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_longjmp")
}

/// Port of C `ocerz_sys__longjmp` (src/sysbridge.c:1032).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_u_longjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys__longjmp")
}

/// Port of C `ocerz_sys_siglongjmp` (src/sysbridge.c:1037).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_siglongjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_siglongjmp")
}

/// Port of C `sb_translated_frame_below` (src/sysbridge.c:1044).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_translated_frame_below(vm: *mut Vm) -> i32 {
    todo!("port sb_translated_frame_below")
}

/// Port of C `ocerz_sys_syscall` (src/sysbridge.c:1068).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_syscall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_syscall")
}

/// Port of C `ocerz_sys_fork` (src/sysbridge.c:1080).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_fork(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_fork")
}

/// Port of C `sb_exec` (src/sysbridge.c:1102).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_exec(
    vm: *mut Vm,
    cpu: *mut Cpu,
    path: *const c_char,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> i32 {
    todo!("port sb_exec")
}

/// Port of C `sb_path_search` (src/sysbridge.c:1110).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_path_search(
    name: *const c_char,
    search: *const c_char,
    argv: *const *mut c_char,
    try_: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const *mut c_char) -> i32>,
    ctx: *mut c_void,
) -> i32 {
    todo!("port sb_path_search")
}

/// C `SbExecCtx` (sysbridge.c:1197).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SbExecCtx {
    pub vm: *mut Vm,
    pub cpu: *mut Cpu,
    pub envp: *const *mut c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(SbExecCtx, vm) == 0);
    assert!(core::mem::offset_of!(SbExecCtx, cpu) == 8);
    assert!(core::mem::offset_of!(SbExecCtx, envp) == 16);
    assert!(core::mem::size_of::<SbExecCtx>() == 24);
    assert!(core::mem::align_of::<SbExecCtx>() == 8);
};

impl Default for SbExecCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `sb_try_exec` (src/sysbridge.c:1203).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_try_exec(ctx: *mut c_void, path: *const c_char, argv: *const *mut c_char) -> i32 {
    todo!("port sb_try_exec")
}

/// Port of C `sb_exec_search` (src/sysbridge.c:1209).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_exec_search(
    vm: *mut Vm,
    cpu: *mut Cpu,
    name: *const c_char,
    search: *const c_char,
    argv: *const *mut c_char,
) -> i32 {
    todo!("port sb_exec_search")
}

/// Port of C `ocerz_sys_execve` (src/sysbridge.c:1216).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_execve(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_execve")
}

/// Port of C `ocerz_sys_execv` (src/sysbridge.c:1226).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_execv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_execv")
}

/// Port of C `ocerz_sys_execvp` (src/sysbridge.c:1234).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_execvp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_execvp")
}

/// Port of C `ocerz_sys_execvP` (src/sysbridge.c:1241).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_execv_p(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_execvP")
}

/// Port of C `sb_list_argv` (src/sysbridge.c:1250).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_list_argv(cpu: *const Cpu, first: i32, out: *mut *mut c_char, cap: i32, after: *mut i32) -> i32 {
    todo!("port sb_list_argv")
}

/// Port of C `ocerz_sys_execl` (src/sysbridge.c:1265).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_execl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_execl")
}

/// Port of C `ocerz_sys_execle` (src/sysbridge.c:1274).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_execle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_execle")
}

/// Port of C `ocerz_sys_execlp` (src/sysbridge.c:1286).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_execlp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_execlp")
}

/// C `SbSpawnCtx` (sysbridge.c:1295).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SbSpawnCtx {
    pub vm: *mut Vm,
    pub cpu: *mut Cpu,
    pub pid: i32,
    pub fa: *const *mut c_void,
    pub attr: *const *mut c_void,
    pub envp: *const *mut c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(SbSpawnCtx, vm) == 0);
    assert!(core::mem::offset_of!(SbSpawnCtx, cpu) == 8);
    assert!(core::mem::offset_of!(SbSpawnCtx, pid) == 16);
    assert!(core::mem::offset_of!(SbSpawnCtx, fa) == 24);
    assert!(core::mem::offset_of!(SbSpawnCtx, attr) == 32);
    assert!(core::mem::offset_of!(SbSpawnCtx, envp) == 40);
    assert!(core::mem::size_of::<SbSpawnCtx>() == 48);
    assert!(core::mem::align_of::<SbSpawnCtx>() == 8);
};

impl Default for SbSpawnCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `sb_try_spawn` (src/sysbridge.c:1304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_try_spawn(ctx: *mut c_void, path: *const c_char, argv: *const *mut c_char) -> i32 {
    todo!("port sb_try_spawn")
}

/// Port of C `sb_spawn` (src/sysbridge.c:1310).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_spawn(vm: *mut Vm, cpu: *mut Cpu, search: i32) -> i32 {
    todo!("port sb_spawn")
}

/// Port of C `ocerz_sys_posix_spawn` (src/sysbridge.c:1325).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_posix_spawn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_posix_spawn")
}

/// Port of C `ocerz_sys_posix_spawnp` (src/sysbridge.c:1330).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_posix_spawnp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_posix_spawnp")
}

// TODO(port): initializer at src/sysbridge.c:1335
/// C `static pthread_mutex_t g_sb_system_lock` (src/sysbridge.c:1335).
static G_SB_SYSTEM_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_sb_system_count` (src/sysbridge.c:1336).
static G_SB_SYSTEM_COUNT: AtomicI32 = AtomicI32::new(0);

/// C `static uint8_t[16] g_sb_intact` (src/sysbridge.c:1337).
static G_SB_INTACT: crate::util::RacyCell<[u8; 16]> =
    // SAFETY: all-zero bytes are a valid `[u8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[16] g_sb_quitact` (src/sysbridge.c:1337).
static G_SB_QUITACT: crate::util::RacyCell<[u8; 16]> =
    // SAFETY: all-zero bytes are a valid `[u8; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `sb_ignore` (src/sysbridge.c:1339).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_ignore(
    vm: *mut Vm,
    cpu: *mut Cpu,
    sig: i32,
    scratch: u64,
    saved: *mut u8,
    defaults: *mut libc::sigset_t,
    flags: *mut i16,
) {
    todo!("port sb_ignore")
}

/// Port of C `sb_restore` (src/sysbridge.c:1354).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_restore(vm: *mut Vm, cpu: *mut Cpu, sig: i32, scratch: u64, saved: *const u8) {
    todo!("port sb_restore")
}

/// Port of C `ocerz_sys_system` (src/sysbridge.c:1360).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_system(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_system")
}

/// C `SbPopen` (sysbridge.c:1418).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SbPopen {
    pub next: *mut SbPopen,
    pub fp: *mut libc::FILE,
    pub pid: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(SbPopen, next) == 0);
    assert!(core::mem::offset_of!(SbPopen, fp) == 8);
    assert!(core::mem::offset_of!(SbPopen, pid) == 16);
    assert!(core::mem::size_of::<SbPopen>() == 24);
    assert!(core::mem::align_of::<SbPopen>() == 8);
};

impl Default for SbPopen {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static SbPopen * g_sb_popen` (src/sysbridge.c:1424).
static G_SB_POPEN: core::sync::atomic::AtomicPtr<SbPopen> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

// TODO(port): initializer at src/sysbridge.c:1425
/// C `static pthread_mutex_t g_sb_popen_lock` (src/sysbridge.c:1425).
static G_SB_POPEN_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `sb_popen` (src/sysbridge.c:1427).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_popen(vm: *mut Vm, cpu: *mut Cpu, command: *const c_char, type_: *const c_char) -> *mut libc::FILE {
    todo!("port sb_popen")
}

/// Port of C `ocerz_sys_popen` (src/sysbridge.c:1524).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_popen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_popen")
}

/// Port of C `ocerz_sys_pclose` (src/sysbridge.c:1530).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pclose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pclose")
}

/// C `SB_KEY_FIRST` (src/sysbridge.c:1557).
const SB_KEY_FIRST: u64 = 256u64;

/// C `SB_KEY_END` (src/sysbridge.c:1558).
const SB_KEY_END: u64 = 768u64;

/// C `SB_KEY_ROUNDS` (src/sysbridge.c:1559).
const SB_KEY_ROUNDS: u64 = 4u64;

/// C `SB_RESERVED_FIRST` (src/sysbridge.c:1560).
const SB_RESERVED_FIRST: u64 = 10u64;

/// C `SbKey` (sysbridge.c:1562).
#[repr(C)]
#[derive(Debug)]
pub struct SbKey {
    pub used: AtomicI32,
    pub destructor: AtomicU64,
}

const _: () = {
    assert!(core::mem::offset_of!(SbKey, used) == 0);
    assert!(core::mem::offset_of!(SbKey, destructor) == 8);
    assert!(core::mem::size_of::<SbKey>() == 16);
    assert!(core::mem::align_of::<SbKey>() == 8);
};

impl Default for SbKey {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static SbKey[512] g_sb_keys` (src/sysbridge.c:1567).
static G_SB_KEYS: crate::util::RacyCell<[SbKey; 512]> =
    // SAFETY: all-zero bytes are a valid `[SbKey; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static SbKey[256] g_sb_reserved` (src/sysbridge.c:1568).
static G_SB_RESERVED: crate::util::RacyCell<[SbKey; 256]> =
    // SAFETY: all-zero bytes are a valid `[SbKey; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned int g_sb_key_next` (src/sysbridge.c:1569).
static G_SB_KEY_NEXT: AtomicU32 = AtomicU32::new(0);

// TODO(port): initializer at src/sysbridge.c:1570
/// C `static pthread_mutex_t g_sb_key_lock` (src/sysbridge.c:1570).
static G_SB_KEY_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `sb_key` (src/sysbridge.c:1572).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_key(key: u64) -> *mut SbKey {
    todo!("port sb_key")
}

/// Port of C `ocerz_sys_pthread_key_create` (src/sysbridge.c:1582).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_key_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_key_create")
}

/// Port of C `ocerz_sys_pthread_key_init_np` (src/sysbridge.c:1606).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_key_init_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_key_init_np")
}

/// Port of C `ocerz_sys_pthread_key_delete` (src/sysbridge.c:1616).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_key_delete(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_key_delete")
}

/// Port of C `ocerz_sys_pthread_setspecific` (src/sysbridge.c:1627).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_setspecific(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_setspecific")
}

/// Port of C `ocerz_sys_pthread_getspecific` (src/sysbridge.c:1636).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_getspecific(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_getspecific")
}

/// Port of C `sb_key_destructors` (src/sysbridge.c:1643).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_key_destructors(vm: *mut Vm, cpu: *mut Cpu) {
    todo!("port sb_key_destructors")
}

/// C `SbThreadStart` (sysbridge.c:1673).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SbThreadStart {
    pub entry: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub arg: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(SbThreadStart, entry) == 0);
    assert!(core::mem::offset_of!(SbThreadStart, arg) == 8);
    assert!(core::mem::size_of::<SbThreadStart>() == 16);
    assert!(core::mem::align_of::<SbThreadStart>() == 8);
};

impl Default for SbThreadStart {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `sb_thread_main` (src/sysbridge.c:1678).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_thread_main(p: *mut c_void) -> *mut c_void {
    todo!("port sb_thread_main")
}

/// Port of C `ocerz_sys_pthread_create` (src/sysbridge.c:1692).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_create")
}

/// Port of C `ocerz_sys_pthread_exit` (src/sysbridge.c:1737).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_exit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_exit")
}

thread_local! {
    /// C `static __thread uint8_t t_cancel_off` (src/sysbridge.c:1784).
    static T_CANCEL_OFF: core::cell::Cell<u8> = const { core::cell::Cell::new(0) };
}

thread_local! {
    /// C `static __thread uint8_t t_cancel_async` (src/sysbridge.c:1784).
    static T_CANCEL_ASYNC: core::cell::Cell<u8> = const { core::cell::Cell::new(0) };
}

/// Port of C `ocerz_sys_cancel_enabled` (src/sysbridge.c:1786).
pub fn sys_cancel_enabled() -> i32 {
    todo!("port ocerz_sys_cancel_enabled")
}

/// Port of C `sb_cancel_unwind` (src/sysbridge.c:1791).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_cancel_unwind(arg: *mut c_void) {
    todo!("port sb_cancel_unwind")
}

/// Port of C `ocerz_sys_cancel_open` (src/sysbridge.c:1813).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_cancel_open(vm: *mut Vm, cpu: *mut Cpu, s: *mut CancelScope) {
    todo!("port ocerz_sys_cancel_open")
}

/// Port of C `ocerz_sys_cancel_close` (src/sysbridge.c:1826).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_cancel_close(s: *mut CancelScope) {
    todo!("port ocerz_sys_cancel_close")
}

/// Port of C `ocerz_sys_pthread_cancel` (src/sysbridge.c:1832).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_cancel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_cancel")
}

/// Port of C `ocerz_sys_pthread_setcancelstate` (src/sysbridge.c:1838).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_setcancelstate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_setcancelstate")
}

/// Port of C `ocerz_sys_pthread_setcanceltype` (src/sysbridge.c:1850).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_setcanceltype(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_setcanceltype")
}

/// Port of C `ocerz_sys_pthread_testcancel` (src/sysbridge.c:1863).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_testcancel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_testcancel")
}

/// Port of C `ocerz_sys_glob` (src/sysbridge.c:1873).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_glob(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_glob")
}

/// Port of C `ocerz_sys_globfree` (src/sysbridge.c:1889).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_globfree(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_globfree")
}

/// Port of C `ocerz_sys_dispatch_main` (src/sysbridge.c:1898).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_dispatch_main(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_dispatch_main")
}

/// Port of C `sb_vm_region` (src/sysbridge.c:1916).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_vm_region(vm: *mut Vm, cpu: *mut Cpu, export: *const c_char) -> i32 {
    todo!("port sb_vm_region")
}

/// Port of C `ocerz_sys_mach_vm_region` (src/sysbridge.c:1942).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_mach_vm_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_mach_vm_region")
}

/// Port of C `ocerz_sys_vm_region_64` (src/sysbridge.c:1947).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_vm_region_64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_vm_region_64")
}

/// C `SB_USER_VA_END` (src/sysbridge.c:1958).
const SB_USER_VA_END: u64 = 0x0000800000000000u64;

/// Port of C `sb_anywhere_floor` (src/sysbridge.c:1965).
fn sb_anywhere_floor(target: u32, flags: i32, addr: u64) -> u64 {
    todo!("port sb_anywhere_floor")
}

/// Port of C `sb_vm_map_low` (src/sysbridge.c:1972).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_vm_map_low(
    vm: *mut Vm,
    addr: u64,
    size: u64,
    flags: i32,
    object: u32,
    offset: u64,
    copy: i32,
    cur: i32,
    max: i32,
    inherit: u32,
) -> i32 {
    todo!("port sb_vm_map_low")
}

/// Port of C `sb_vm_map_claim` (src/sysbridge.c:2004).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_vm_map_claim(vm: *mut Vm, addr: u64, size: u64, flags: i32) -> i32 {
    todo!("port sb_vm_map_claim")
}

/// Port of C `ocerz_sys_mach_vm_map` (src/sysbridge.c:2021).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_mach_vm_map(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_mach_vm_map")
}

/// Port of C `ocerz_sys_mach_vm_remap` (src/sysbridge.c:2056).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_mach_vm_remap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_mach_vm_remap")
}

/// Port of C `ocerz_sys_pthread_get_stackaddr_np` (src/sysbridge.c:2084).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_get_stackaddr_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_get_stackaddr_np")
}

/// Port of C `ocerz_sys_pthread_get_stacksize_np` (src/sysbridge.c:2093).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_pthread_get_stacksize_np(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_pthread_get_stacksize_np")
}

/// Port of C `ocerz_sys_getpagesize` (src/sysbridge.c:2102).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_getpagesize(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_getpagesize")
}

/// Port of C `ocerz_sys_sysconf` (src/sysbridge.c:2107).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sysconf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sysconf")
}

/// Port of C `ocerz_sys_host_page_size` (src/sysbridge.c:2119).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_host_page_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_host_page_size")
}

/// Port of C `sb_sysctl_page_size` (src/sysbridge.c:2127).
fn sb_sysctl_page_size(is_page_size: i32, oldp: u64, oldlenp: u64, r: i32) {
    todo!("port sb_sysctl_page_size")
}

/// Port of C `sb_sysctl_x86` (src/sysbridge.c:2138).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_sysctl_x86(
    vm: *mut Vm,
    cpu: *mut Cpu,
    name: *const c_char,
    oldp: u64,
    oldlenp: u64,
    step: *mut i32,
) -> i32 {
    todo!("port sb_sysctl_x86")
}

/// Port of C `ocerz_sys_sysctl` (src/sysbridge.c:2167).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sysctl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sysctl")
}

/// Port of C `ocerz_sys_sysctlbyname` (src/sysbridge.c:2184).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sysctlbyname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sysctlbyname")
}

/// Port of C `ocerz_sys_sysctlnametomib` (src/sysbridge.c:2201).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sysctlnametomib(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sysctlnametomib")
}

/// Port of C `ocerz_sys_uname` (src/sysbridge.c:2225).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_uname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_uname")
}

// TODO(port): C macro SB_SANDBOX_FILTER_MASK = 0x3fffffff (src/sysbridge.c:2237)

/// Port of C `ocerz_sys_sandbox_check` (src/sysbridge.c:2241).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sandbox_check(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sandbox_check")
}

/// C `SB_SANDBOX_LIB` (src/sysbridge.c:2254).
const SB_SANDBOX_LIB: &core::ffi::CStr = c"/usr/lib/libsandbox.1.dylib";

/// Port of C `sb_sandbox_sym` (src/sysbridge.c:2256).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sb_sandbox_sym(lib: *const c_char, name: *const c_char) -> *mut c_void {
    todo!("port sb_sandbox_sym")
}

/// Port of C `ocerz_sys_sandbox_init` (src/sysbridge.c:2262).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sandbox_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sandbox_init")
}

/// Port of C `ocerz_sys_sandbox_init_with_parameters` (src/sysbridge.c:2276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sandbox_init_with_parameters(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sandbox_init_with_parameters")
}

/// Port of C `ocerz_sys_sandbox_ms` (src/sysbridge.c:2291).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sandbox_ms(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sandbox_ms")
}

/// Port of C `ocerz_sys_sandbox_apply` (src/sysbridge.c:2305).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sys_sandbox_apply(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_sys_sandbox_apply")
}

/// `struct __darwin_pthread_handler_rec`: one entry of a thread's cancellation cleanup stack.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PthreadHandlerRec {
    pub routine: Option<unsafe extern "C" fn(*mut c_void)>,
    pub arg: *mut c_void,
    pub next: *mut PthreadHandlerRec,
}
