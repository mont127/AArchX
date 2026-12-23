//! The bridges themselves: what a virtual library's export actually does.
//!
//! A descriptor here is a name, a host symbol and a signature; src/abi.c owns
//! everything the signature then implies.  The guest arrives in the middle of a
//! System V call with the return address on the stack, the engine reads the
//! arguments that signature describes out of wherever x86-64 left them, calls
//! the real arm64 function in the host library, and puts the result back where
//! x86 code looks for it.  Which export is which host function under which
//! signature is not written here at all: it is the fn record the API database
//! (ocerz/apidb.h) carries for the export.  What is left here is turning a
//! record into a descriptor, the exports that are not a call at all, and the
//! count of crossings.  The counting happens before that split, so _exit and
//! its kind appear in the report like anything else.
//!
//! ---- a descriptor is made once, when it is first wanted ----
//! ocerz_bridge_lookup finds the export's record through ocerz_apidb_find and
//! returns the descriptor made from it, making it on the first lookup: the host
//! symbol resolved in the library the record belongs to, the signature parsed,
//! and each struct record bound to the integer register its argument arrives in,
//! or the guest stack slot past the sixth, as CFSocketCreate's seventh does,
//! and to every shape record of the name it gives.  A special record becomes a
//! descriptor holding the handler this file knows by the record's handler name,
//! from a table of name and function.  A stub, data or var record, or no record,
//! has no descriptor.  The answer, including an answer of none, is stored in an
//! atomic word per entry of a per-library table, and a descriptor is only ever
//! made under one lock with the word checked again inside it, so two threads
//! that race to look an export up receive the same pointer and nothing is made
//! twice.  Descriptors are never freed, and every string a descriptor holds
//! points into the parsed database, which is never freed either.  Making one
//! also records whether its signature fits the argument registers of both ABIs,
//! scalars only and no more of them than System V has registers for, because
//! such a crossing goes through ocerz_abi_perform_registers and builds no
//! stack block or structure buffer at all.
//!
//! ---- the signature is the declared one, not the convenient one ----
//! A signature is read off the function's declaration in the SDK, because the
//! engine acts on the distinctions that declaration makes: a 32-bit argument is
//! re-extended on the way across and a 32-bit result on the way back, so
//! writing L where the header says int is not a harmless rounding of the truth.
//! A three-class shape - void, integer, pointer - could not tell an int from a
//! long and would pass every integer on as the full 64 bits it found, survivable
//! only for as long as the guest happened to leave the upper half clean.
//!
//! ---- what is deliberately absent ----
//! Variadic functions as fn records.  Apple's arm64 ABI passes variadic
//! arguments on the stack while x86-64 passes them in registers, and a signature
//! has nowhere to say where a function's fixed arguments stop, so a variadic
//! function bridged by its signature would be quietly wrong rather than refused.
//! The database carries them as stub records, and they fall back to naming
//! themselves.  The variadic functions a format string describes are special
//! records instead, and so are the Objective-C message sends, whose signature is
//! the method's: the handler table names the functions src/objcbridge.c answers
//! them with.  So are open, fcntl, ioctl and the other functions whose ellipsis
//! stands for one fixed argument, answered by src/sysbridge.c along with the
//! memory, non-local jump and process calls a crossing cannot make.
//!
//! ---- functions that call back ----
//! qsort and bsearch take a comparator, which the guest supplies as x86 code.
//! Their signatures name that argument with class c and the comparator's own
//! signature in braces, and the engine interns the guest function to a native
//! trampoline before the call, so a record needs nothing beyond the notation.
//! While the comparator runs the thread is executing guest code again, not native
//! code, so ocerz_bridge_guest_enter clears the frame for that stretch and
//! ocerz_bridge_guest_leave restores it: a fault inside the comparator is the
//! guest's, handled the ordinary way, and a strcmp the comparator makes raises
//! and lowers a frame of its own inside it.
//!
//! ---- Audio Units the guest registers ----
//! AudioComponentRegister is special for the same reason in a larger shape: the
//! factory answers a table of guest Open, Close and Lookup functions, and Lookup
//! answers each AudioUnit selector's method.  The handler keeps the component
//! descriptions, wraps each interface the factory returns, and converts a method
//! only when Lookup asks for it, so AudioComponentFindNext, AudioComponentCount,
//! AudioComponentInstanceNew and the AudioUnit property calls reach guest code.
//!
//! ---- callbacks on threads the guest never created ----
//! libdispatch's function-pointer entry points are bridged: dispatch_async_f,
//! dispatch_sync_f and dispatch_apply_f, with the global queues, the semaphores
//! and dispatch_release that a plain C program needs around them.  They call
//! guest code on threads the guest never created.  qsort runs its comparator on
//! the thread that called qsort, a thread that already has a guest cpu to run it
//! on.  dispatch_async_f returns at once, and its work function runs later on one
//! of libdispatch's own workers, a thread with no x86 register state, no guest
//! stack and no bridge frame, after the crossing that handed the function over
//! has ended.  dispatch_apply_f spreads its iterations over those workers and the
//! calling thread together.  dispatch_sync_f normally runs its work on the
//! calling thread, an optimization the header describes rather than promises,
//! and runs it on the main thread instead when the queue is the main queue or
//! targets it.  So these exports are the proof that a native framework's own
//! threads can run guest callbacks, and their records differ from qsort's in
//! nothing but the notation: giving such a thread a guest cpu is the engine's
//! business, not this file's.  A work function held past the call that received
//! it is exactly the case for which an interned slot is never given back, and
//! because one function under one notation interns to one slot, a program that
//! submits the same work a million times uses one slot, not a million.
//! dispatch_apply_f's DISPATCH_APPLY_AUTO is a null queue, which the pointer
//! conversion passes through as null.
//!
//! ---- guest threads ----
//! pthread_create's start routine is a callback held past the call and run on a
//! thread the guest never created, which is exactly what the two sections above
//! already handle, so a guest thread needs no mechanism of its own: the native
//! pthread_create starts a host thread, that thread calls the trampoline, is given
//! a guest personality on the way in, and runs the start routine, whose result
//! comes back through pthread_join.  The mutex and condition functions are
//! forwarded as they are, which is sound only because pthread_mutex_t,
//! pthread_cond_t and the rest have the same size and alignment on x86_64 and
//! arm64 and the same initializer signatures, so a mutex a guest initialized
//! statically is a valid native mutex; that was checked with sizeof and the
//! initializer values compiled for both architectures, not assumed.
//!
//! ---- fortified string functions ----
//! An optimizing build of ordinary C calls __memcpy_chk, __strcpy_chk and the
//! rest instead of the plain functions whenever the compiler knows the size of
//! the destination, so a program that only ever wrote strcpy imports
//! ___strcpy_chk.  They are bridged exactly like their plain counterparts, with
//! the destination size as one more integer argument; the native versions do the
//! bounds check and abort on overflow.  The variadic ones, __sprintf_chk and
//! __snprintf_chk, are special records answered the way printf is.
//!
//! ---- why null has to survive the conversion ----
//! ocerz_g2h is affine: it adds a base.  Applied to a null guest pointer it
//! produces the base of the arena, which is a plausible-looking address that is
//! not null, and free(NULL), time(NULL), a getenv that misses, a strstr that
//! does not match and a memchr that runs off the end all turn on the difference.
//! The engine's conversions therefore pass zero through untouched in both
//! directions.  In native mode the base is zero and every one of those cases
//! works whether the check is there or not, which is exactly why it is written
//! down: the mode that hides the bug is the mode this file was written for.
//!
//! ---- a descriptor that does not hold up is no descriptor ----
//! A stub record, a fn whose host symbol dlsym cannot find, a special naming a
//! handler this file does not have, and a struct record whose argument the
//! signature does not place in an integer register or a stack slot, behind a
//! structure passed by value, are the same thing to the
//! caller: no descriptor, and the behaviour of naming the export and stopping.
//! A refusal is a bug report, while a crossing made through something nobody
//! could resolve would be a wrong answer, so the failures are not allowed to
//! differ.  Resolution and parsing both happen in the lookup, which runs once
//! per export, so nothing on the crossing path touches dlsym or a string.
//!
//! ---- a crossing says, for as long as it lasts, that it is happening ----
//! Every fault a guest thread took before this layer existed was the guest's,
//! because guest code was the only code such a thread ran.  A crossing ends
//! that: for the length of one call the thread is running Apple's own arm64
//! code, so a guest that hands strcpy a pointer it had no business handing it
//! faults inside libSystem, at an instruction pointer belonging to nothing the
//! translator emitted.  Nobody downstream can tell that from a translator bug
//! unless this file writes down what the thread is in the middle of, so it does:
//! a thread-local frame naming the library, the export, the signature and the
//! host address, raised immediately before the call and lowered immediately
//! after, with a depth counting nesting because a bridged function may in
//! principle re-enter and it is the innermost crossing that describes the fault.
//! The raise, the call and the lower are one small function with no other way
//! out, which is what keeps the pair honest rather than anyone remembering to
//! write the second half.  It looks the thread's frame up once and raises and
//! lowers through that address, since every thread-local lookup is a call of
//! its own on this platform.  The special exports raise nothing, _exit above all: a
//! frame raised around a function that never returns would stay raised for the
//! rest of the process.  A fault recovered by jumping out of a crossing instead
//! of returning through it is the one exit the pair cannot see, and nothing takes
//! it.  The crash handler stops the process on a fault in native code rather than
//! jumping out, and a guest fault inside a callback does not jump past the
//! crossing either: the guest call installs its own recovery point, so the
//! recovery lands inside the callback, below the saved frame, and the frame is
//! put back when the callback returns.
//!
//! The frame is read from inside a signal handler, which may not allocate and
//! may not take a lock, so it copies nothing: every string in it belongs to the
//! parsed database and the address is the descriptor's own, all of them never
//! freed and all printable from a handler exactly as they are found.
//! OCERZ_BRIDGELOG prints those same three names once per crossing, from a
//! variable read once into a static so the hot path pays a predictable branch
//! and never a getenv, followed by the guest's return address and rdi.  The
//! return address names the guest code that made the call, which is what tells
//! one caller of objc_release from another, and rdi is the first argument as a
//! raw word, most often the object or buffer the call is about.  Neither is
//! dereferenced, and no other argument is printed: the signature already says
//! what shape they were, and most of them are pointers into guest memory that a
//! log line has no business reading.  OCERZ_BRIDGELOG=2 also prints rax and rdx
//! as the crossing returns, which is how a failing call is told from the calls
//! around it when the program only reacts to the failure much later.
//!
//! ---- counting ----
//! Each descriptor carries its own crossing count, and every descriptor made is
//! linked into one list, so OCERZ_BRIDGESTAT's report at exit walks that list:
//! the crossings, how many descriptors were crossed at least once, and how many
//! fn and special records the libraries the bridge was asked about declare, then
//! the crossed exports busiest first.
//!
//! ---- leaving the process ----
//! C's exit runs the atexit handlers, flushes stdio and ends the process; _exit
//! and _Exit only end it.  In native mode a guest's atexit is the host's, so its
//! handlers are callbacks on the host's list, and the host's stdio is the guest's
//! stdio.  The exit handler therefore calls the host's exit while the guest is
//! still running: each handler runs as the callback it is, stdio is flushed by the
//! library that buffered it, and the process ends there.  Letting the VM wind down
//! first would not do, because a callback into a VM that has exited is refused,
//! and the handlers would silently never run.  exit_now is _exit's handler and
//! calls the host's _exit, running nothing and flushing nothing: stdio a guest
//! buffered and never flushed is lost, as it is on a real system, which it would
//! not be if the VM wound down through ocerz's own exit, since that ends in the
//! host's exit.
//!
//! ---- the stack probe ----
//! clang calls ___chkstk_darwin from any x86_64 function whose frame is larger
//! than a page, with the frame size in RAX and every register expected back
//! unchanged, so that each page of the new frame is touched in order and a
//! guard page is hit before anything below it.  A guest's stacks are mapped
//! whole when ocerz creates them, so there is nothing to probe: the chkstk
//! handler only returns.  Its stub, like __tlv_bootstrap's, pushes r11 before it
//! spends that register on the export id, so the handler takes r11 back off the
//! stack first and every register the guest had is the one it gets.
//!
//! ---- thread-local variables ----
//! __tlv_bootstrap is not a function any host library exports; it is the thunk
//! a guest's thread-local variable descriptors are bound to, and it has to return
//! the variable's address while preserving every register but RAX.  A trap into
//! ocerz preserves them all by construction, so it is a special export whose
//! handler, tlv_bootstrap, asks ocerz_tlv_address for this thread's copy and
//! returns that in RAX.  Its stub, unlike every other, saved the guest's r11 on
//! the stack before trapping, since clang keeps live values in r11 across a
//! thread-local access, so the handler restores r11 from there before returning.
//! It raises no bridge frame, because nothing it runs is native framework code.
//!
//! ---- signals ----
//! A guest's signal handlers are x86 code, and a native sigaction cannot be
//! handed one: the host kernel would jump into guest bytes.  So sigaction,
//! signal, sigprocmask, pthread_sigmask, sigaltstack, raise, kill and
//! pthread_kill are special exports whose handlers go to the same guest signal
//! table, masks and alternate stacks the syscall path keeps, through the entry
//! points src/syscall.c exports for exactly this, with a trampoline in guest
//! memory standing in for the _sigtramp an x86 libc would have supplied.  Those
//! entry points answer 0 or an errno, and the handlers here turn that into the
//! shape the guest's declaration promises: -1 with errno set for the POSIX calls,
//! the errno itself for pthread_sigmask and pthread_kill, SIG_ERR for signal.
//! errno is the host's own, since ___error is bridged to the host's __error.
//! kill aimed at this process is raise when the guest catches or blocks the
//! signal, so that it runs its handler on the calling thread before returning;
//! a signal the guest ignores or leaves to its default action goes to the host's
//! kill of this process, not to the calling thread as raise sends it, because a
//! dispatch signal source, a kqueue EVFILT_SIGNAL, sees only a signal sent to
//! the process, and a Swift program's DispatchSource.makeSignalSource never
//! fired.  Aimed anywhere else it is the host's kill.
//! The sigset helpers are plain crossings, since a sigset_t is the same 32 bits on
//! both sides.
//!
//! A handler runs on the state after the call that raised it, so no special
//! builds a signal frame itself.  Each finishes its call first - result in RAX,
//! return address popped - and only then asks whether anything is pending and
//! unmasked, and delivers it on top of that finished state.  Every ordinary
//! crossing asks the same question on its way out, and that is the delivery
//! policy for native mode: a signal that arrives while a thread is inside native
//! code, or one sent from another thread, reaches its handler when that thread's
//! crossing returns, the way a cache-mode thread takes it at its next syscall.
//! The question is a thread-local load and two loads and a branch, which a
//! crossing does not notice.
//!
//! ---- loading code at run time ----
//! Host dyld has never heard of an image ocerz's loader mapped, and the host's
//! dlopen would load arm64 code, so neither dlopen nor any question about the
//! guest's images can cross.  dlopen and its relatives, dlsym, dladdr, dlclose,
//! dlerror and the image-list half of the dyld API are special exports whose
//! handlers read the arguments out of the registers and hand them to the native
//! loader in src/dyld.c, which owns the answers.  What only a handler knows is
//! where the call came from: the caller's return address is the word at rsp
//! when the stub traps, so it is what RTLD_NEXT, RTLD_SELF, @loader_path and
//! @rpath are resolved against, except for dlopen_from, whose caller names
//! itself in its third argument.  A dlopen runs guest code - add-image callbacks,
//! +load methods and initializers - and it runs it on the calling thread below
//! the guest's stack pointer less the red zone, the same place a callback from
//! native code lands, so a dylib is initialized on the thread that asked for it,
//! as dyld initializes it.  A path is copied out of guest memory first, so the
//! loader never reads a string the guest could change underneath it.
//!
//! The questions about the program's own build are answered from the guest main
//! image's LC_BUILD_VERSION, and the at-least forms, whose argument is a
//! dyld_build_version_t passed by value in one register on both architectures,
//! are handed with that image's header to the host's own dyld_sdk_at_least and
//! dyld_minos_at_least, which read load commands and know the yearly version
//! sets; an x86_64 header reads the same to them.  dyld_get_active_platform
//! answers the main image's platform, which for a program ocerz runs is macOS.
//!
//! ---- the host libraries ----
//! A virtual library stands for the host library of the same install name, and
//! the bridge stands in for exactly the install names the database has a file
//! for.  libSystem is the process's default search scope, since every image in
//! ocerz already links it.  Any other library is opened the first time anything
//! asks for one of its symbols, which is while the guest is still being loaded,
//! and that open is when its initializers run: on a current macOS CoreFoundation
//! is already mapped into every process, but __CFInitialize has not run until
//! something opens it.  Initializers have side effects on the host process, so
//! the host's signal dispositions are compared across that open and any it
//! changed is named, and the guest's environment is a copy main.c took before
//! loading began, because __CFInitialize calls setenv.
//!
//! ---- the guest's identity ----
//! The process native frameworks run in is ocerz's, and they ask the process
//! who it is.  CoreFoundation takes the main bundle, the process name NSProcessInfo
//! and NSLog report and the arguments NSProcessInfo hands out from the process
//! path and the crt_externs variables, and it takes them once, in __CFInitialize.
//! Left alone those are ocerz's path and ocerz's argv, so an application's
//! NSBundle answers came from the directory ocerz sits in, its Info.plist and
//! resources were never found, and NSApplicationMain had nothing to launch.  Two
//! things change that.  ocerz_bridge_set_process_args points the host's NXArgc,
//! NXArgv and __progname, the variables _NSGetArgc, _NSGetArgv and _NSGetProgname
//! hand out, at the guest's argument count, vector and program name: dyld.c calls
//! it once with the guest's arguments before any library is loaded, and again
//! with the vectors on the guest's own stack once they are built, so that
//! *_NSGetArgv() is the very argv main receives, as it is on a real system.  And
//! the first framework opened opens CoreFoundation first, with CFProcessPath
//! naming the guest's executable, which CoreFoundation honours in a process that
//! is not restricted; the variable is taken out again, or put back as it was, the
//! moment that open returns.  CoreFoundation keeps what it read, so the bundle,
//! the name and the arguments stay the guest's, while neither the guest's
//! environment nor a child it spawns ever sees the variable: a native child that
//! inherited it would take its parent's bundle for its own.  A framework's
//! initializer can reach CoreFoundation's, so none may run first; libSystem and
//! libobjc cannot, and opening them initializes nothing of CoreFoundation's.  The
//! environment copy main.c took is older than all of this and never holds the
//! variable either.
//!
//! _NSGetArgc, _NSGetArgv, _NSGetEnviron, _NSGetProgname, getprogname and
//! setprogname then cross like any other function.  They answer the host's
//! variables, which now hold the guest's values, and those are the very
//! variables the _NXArgc, _NXArgv, _environ and ___progname data exports name,
//! so what a guest writes through one it reads back through the other; a special
//! answering from slots of its own would be a second copy that goes stale at the
//! first setenv.  Two answers cannot come from the host, because host dyld's
//! _NSGetExecutablePath names ocerz and _NSGetMachExecuteHeader ocerz's own
//! header.  Those are specials: the first copies the guest executable's real path
//! and leaves the size alone when it fits, or returns -1 with the size the path
//! needs, as dyld does, and the second returns the guest main image's header.
//!
//! With the identity in place NSApplicationMain and CFBundleGetMainBundle cross
//! as ordinary functions.  NSApplicationMain reads the guest's Info.plist, looks
//! the principal class up by name, which a guest class registered with the native
//! runtime satisfies, loads the main nib out of the guest's bundle, whose objects
//! name guest classes and reach guest outlets and actions through the native
//! runtime, and runs the application on the thread that called it, the main
//! thread, with every delegate method and action a callback into guest code.  It
//! never returns: -terminate: ends the process through the host's exit, which runs
//! the guest's atexit handlers, since they are on the host's list, and flushes the
//! host's stdio, which is the guest's.
//!
//! ---- CoreFoundation ----
//! CoreFoundation's functions are ordinary crossings resolved inside the native
//! framework through ocerz_bridge_host_symbol, never through the process-wide
//! search order.  A CFTypeRef needs no translation on the way across in either
//! direction, and that is a consequence of the address map rather than a
//! shortcut: native mode runs a position-independent guest in the identity map,
//! so the native object a CFStringCreateWithCString returns is an address the
//! guest can hold, compare and hand back, and the same object retrieved twice is
//! the same pointer.  No handle table stands between the two, because one would
//! only have to reproduce that identity at the price of a lookup on every call.
//! Boolean and UniChar results use the engine's narrow classes, since arm64
//! extends them to 32 bits where x86 leaves the upper bits of a narrow register
//! undefined.
//!
//! What does need converting is a structure of function pointers passed by
//! address: an array's or dictionary's callbacks, a timer's, observer's or
//! source's context.  CoreFoundation copies each of them when it creates the
//! object, so the bridge copies the guest's structure first, converts every
//! function-pointer word through ocerz_abi_callback_convert, and passes the
//! address of that copy in its place for the length of the call.  A word that
//! already points at native code, as every word of a copy of
//! kCFTypeArrayCallBacks does, passes through unchanged, so CoreFoundation still
//! recognises the standard callbacks by content.  A structure that is itself
//! native, &kCFTypeArrayCallBacks as the guest was bound to it, is passed as it
//! is.  Which argument holds such a structure is a struct record, and what each
//! word of each version of it is, a shape record; the version is read out of the
//! structure's first word at every crossing, and a version no shape record
//! describes names itself and stops, because guessing at the layout of a context
//! would put a guest pointer where native code will call it.  CoreFoundation's
//! structures carry a CFIndex version, but CoreGraphics' start with a 32-bit
//! unsigned int and four bytes of padding, which a structure filled field by field
//! leaves as whatever was on the stack, so a word that matches no version whole is
//! matched again on its low half.

use core::cell::UnsafeCell;
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::Ordering::{Acquire, Relaxed, Release, SeqCst};
use core::sync::atomic::{AtomicBool, AtomicI8, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize};
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use crate::abi::{AbiCall, AbiSig, AbiVaList};
use crate::abicall::ocerz_abi_call_native;
use crate::apidb::{ApiEntry, ApiKind, ApiLibrary, ApiShape};
use crate::cpu::{Cpu, FLAG_FIXED1, R8, R9, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use crate::interp::{STEP_EXIT, STEP_FATAL, STEP_OK};
use crate::mem::{g2h, ld, ocerz_map_anywhere, ocerz_st};
use crate::types::{Hx, OK};
use crate::util::{cbuf, cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{diag, env_set, ocerz_fatal, ocerz_log};

/// C `OCERZ_BRIDGE_LIBSYSTEM`.
pub const BRIDGE_LIBSYSTEM: &CStr = c"/usr/lib/libSystem.B.dylib";
/// C `OCERZ_BRIDGE_COREFOUNDATION`.
pub const BRIDGE_COREFOUNDATION: &CStr =
    c"/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation";
/// C `OCERZ_BRIDGE_PROCESS_PATH_VAR`.
pub const BRIDGE_PROCESS_PATH_VAR: &CStr = c"CFProcessPath";

const BR_COREGRAPHICS: &CStr = c"/System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics";
const BR_FOUNDATION: &CStr = c"/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation";
const BR_COREMEDIA: &CStr = c"/System/Library/Frameworks/CoreMedia.framework/Versions/A/CoreMedia";
const BR_AUDIO_TOOLBOX: &CStr = c"/System/Library/Frameworks/AudioToolbox.framework/Versions/A/AudioToolbox";
const BR_VIDEO_TOOLBOX: &CStr = c"/System/Library/Frameworks/VideoToolbox.framework/Versions/A/VideoToolbox";
const BR_SECURITY: &CStr = c"/System/Library/Frameworks/Security.framework/Versions/A/Security";
const BR_CORESERVICES: &CStr = c"/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices";
const BR_SQLITE: &CStr = c"/usr/lib/libsqlite3.dylib";
const BR_CURL: &CStr = c"/usr/lib/libcurl.4.dylib";
const BR_LIBXML2: &CStr = c"/usr/lib/libxml2.2.dylib";

/// What answers an export, ocerz's own (a `special` record) or a host function.
type Handler = unsafe fn(*mut Vm, *mut Cpu) -> i32;

/// The bridged call a thread is in.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BridgeFrame {
    pub lib: *const c_char,
    pub sym: *const c_char,
    pub sig: *const c_char,
    pub host_fn: *const c_void,
    pub depth: i32,
    pub level: u64,
    pub around: *const BridgeFrame,
}

const NO_FRAME: BridgeFrame = BridgeFrame {
    lib: core::ptr::null(),
    sym: core::ptr::null(),
    sig: core::ptr::null(),
    host_fn: core::ptr::null(),
    depth: 0,
    level: 0,
    around: core::ptr::null(),
};

thread_local! {
    static G_BR_FRAME: UnsafeCell<BridgeFrame> = const { UnsafeCell::new(NO_FRAME) };
}

/// The calling thread's bridge frame (C's `__thread` g_br_frame), which signal handlers and the crash report read
/// through a pointer.
fn br_frame() -> *mut BridgeFrame {
    G_BR_FRAME.with(UnsafeCell::get)
}

/// A structure argument to be converted: in which register or stack slot, and the shapes it may have.
struct BrStructBinding {
    reg: Option<u32>,
    slot: u64,
    shape: *const c_char,
    versions: Vec<&'static ApiShape>,
}

/// A function pointer inside a structure argument, converted where it lies.
struct BrInplaceBinding {
    reg: u32,
    offset: u32,
    sig: *const c_char,
}

const BR_WAITS_NOT: u8 = 0;
const BR_WAITS: u8 = 1;
const BR_WAITS_RESTART: u8 = 2;

/// One export's crossing.
pub struct BridgeFn {
    lib: *const c_char,
    sym: *const c_char,
    host: *const c_char,
    sig: *const c_char,
    special: Option<Handler>,
    addr: *mut c_void,
    parsed: Box<AbiSig>,
    register_only: bool,
    structs: Vec<BrStructBinding>,
    inplace: Vec<BrInplaceBinding>,
    calls: AtomicU64,
    /// `BR_WAITS_*`: the call can wait in the kernel for a signal to interrupt.
    waits: u8,
    /// And it is a cancellation point: every one of those but the $NOCANCEL forms.
    cancels: bool,
    /// 0 not asked yet, 1 runs with the guest's FPCR.AH (libm), 2 with it clear.
    keeps_ah: AtomicI8,
    next: *const BridgeFn,
}

/// A C string as text, `(null)` for a null pointer.
fn text(p: *const c_char) -> std::borrow::Cow<'static, str> {
    // SAFETY: the strings passed here are C strings that live for ever.
    unsafe { crate::util::cs(p) }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Port of C `ocerz_bridge_fn_keeps_ah` (src/bridge.c:460).
///
/// Whether a host function runs with FPCR.AH as translated code left it in native mode (cpu.rs): libm's do.  The bit
/// changes only the NaNs they return, to the ones x86's libm returns, and a loop of additions and sin calls otherwise
/// wrote FPCR twice a round and took twice as long.  Everything else, the specials included, runs with the bit clear.
/// Asked once per export, by the image its code lies in.
///
/// # Safety
///
/// `cfn` a descriptor from [`bridge_lookup`].
pub unsafe fn bridge_fn_keeps_ah(cfn: *const BridgeFn) -> i32 {
    // SAFETY: per the contract.
    let func = unsafe { &*cfn };
    let k = func.keeps_ah.load(Relaxed);
    if k != 0 {
        return i32::from(k == 1);
    }
    if func.special.is_some() || func.addr.is_null() {
        return 0;
    }
    // SAFETY: dladdr fills a local.
    let libm = getenv(c"OCERZ_NATIVE_AFP_LIBM_CLEAR").is_none()
        && unsafe {
            let mut info: libc::Dl_info = core::mem::zeroed();
            libc::dladdr(func.addr, &raw mut info) != 0
                && !info.dli_fname.is_null()
                && cstr_bytes(info.dli_fname)
                    .windows(18)
                    .any(|w| w == b"/libsystem_m.dylib")
        };
    func.keeps_ah.store(if libm { 1 } else { 2 }, Relaxed);
    i32::from(libm)
}

// ---- the frame ----

static G_BR_LEVELS: AtomicU64 = AtomicU64::new(0);

fn br_new_level() -> u64 {
    G_BR_LEVELS.fetch_add(1, Relaxed) + 1
}

/// Port of C `ocerz_bridge_in_flight` (src/bridge.c:4292).
///
/// # Safety
///
/// Read on the thread that asks, while the frame stands.
pub unsafe fn bridge_in_flight() -> *const BridgeFrame {
    let f = br_frame();
    // SAFETY: the thread's own frame.
    if unsafe { (*f).depth } > 0 {
        f
    } else {
        core::ptr::null()
    }
}

/// Port of C `ocerz_bridge_guest_enter` (src/bridge.c:4304): guest code is about to run inside a bridged call.
///
/// # Safety
///
/// `saved` writable, and alive until [`bridge_guest_leave`].
pub unsafe fn bridge_guest_enter(saved: *mut BridgeFrame) {
    let f = br_frame();
    // SAFETY: per the contract; the thread's own frame.
    unsafe {
        *saved = *f;
        *f = BridgeFrame {
            around: saved,
            level: br_new_level(),
            ..NO_FRAME
        };
    }
}

/// Port of C `ocerz_bridge_level` (src/bridge.c:4313).
pub fn bridge_level() -> u64 {
    let f = br_frame();
    // SAFETY: the thread's own frame.
    unsafe {
        if (*f).level == 0 {
            (*f).level = br_new_level();
        }
        (*f).level
    }
}

/// Port of C `ocerz_bridge_callback_frame` (src/bridge.c:4321).
///
/// # Safety
///
/// Read while the enclosing call stands.
pub unsafe fn bridge_callback_frame() -> *const BridgeFrame {
    // SAFETY: the thread's own frame.
    unsafe { (*br_frame()).around }
}

/// Port of C `ocerz_bridge_guest_leave` (src/bridge.c:4334).
///
/// # Safety
///
/// `saved` the frame [`bridge_guest_enter`] filled.
pub unsafe fn bridge_guest_leave(saved: *const BridgeFrame) {
    // SAFETY: per the contract.
    unsafe { *br_frame() = *saved };
}

/// Port of C `ocerz_bridge_raise` (src/bridge.c:4339): a host call begun: the frame names it, one deeper.
///
/// # Safety
///
/// `outer` writable; the strings and `host_fn` outlive the call.
pub unsafe fn bridge_raise(
    outer: *mut BridgeFrame,
    lib: *const c_char,
    sym: *const c_char,
    sig: *const c_char,
    host_fn: *const c_void,
) {
    let f = br_frame();
    // SAFETY: per the contract.
    unsafe {
        *outer = *f;
        (*f).lib = lib;
        (*f).sym = sym;
        (*f).sig = sig;
        (*f).host_fn = host_fn;
        (*f).depth = (*outer).depth + 1;
    }
}

/// Port of C `ocerz_bridge_lower` (src/bridge.c:4350).
///
/// # Safety
///
/// `outer` the frame bridge_raise saved.
pub unsafe fn bridge_lower(outer: *const BridgeFrame) {
    // SAFETY: per the contract.
    unsafe { *br_frame() = *outer };
}

/// Port of C `ocerz_bridge_depth_ptr` (src/bridge.c:4355).
///
/// # Safety
///
/// Read on this thread only.
pub unsafe fn bridge_depth_ptr() -> *const i32 {
    // SAFETY: the thread's own frame.
    unsafe { &raw const (*br_frame()).depth }
}

/// A host call bracketed by the frame that names it.
fn raised<T>(lib: &CStr, sym: &CStr, sig: &CStr, host_fn: *const c_void, f: impl FnOnce() -> T) -> T {
    let mut outer = NO_FRAME;
    // SAFETY: the strings are static and the saved frame outlives the call.
    unsafe { bridge_raise(&raw mut outer, lib.as_ptr(), sym.as_ptr(), sig.as_ptr(), host_fn) };
    let r = f();
    // SAFETY: the frame just saved.
    unsafe { bridge_lower(&raw const outer) };
    r
}

// ---- returning to the guest ----

/// # Safety
///
/// `cpu` this thread's.
unsafe fn arg(cpu: *const Cpu, reg: u32) -> u64 {
    // SAFETY: per the contract.
    unsafe { (*cpu).gpr[reg as usize] }
}

/// # Safety
///
/// As [`arg`].
unsafe fn set(cpu: *mut Cpu, reg: u32, v: u64) {
    // SAFETY: per the contract.
    unsafe { (*cpu).gpr[reg as usize] = v };
}

/// # Safety
///
/// `cpu` at a call.
unsafe fn br_return(cpu: *mut Cpu, rax: u64) {
    // SAFETY: per the contract.
    unsafe {
        let rsp = arg(cpu, RSP);
        (*cpu).rip = ld(rsp, 8);
        set(cpu, RSP, rsp + 8);
        set(cpu, RAX, rax);
    }
}

/// Delivers guest signals pending on the way out of a crossing.
///
/// # Safety
///
/// `vm`, `cpu` valid.
unsafe fn br_settle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if crate::vm::ocerz_peek_pending_async_sig() != 0 || (*cpu).sig_pending & !(*cpu).sig_mask != 0 {
            crate::syscall::guest_deliver_pending(vm, cpu);
        }
    }
    STEP_OK as i32
}

/// # Safety
///
/// As [`br_return`] and [`br_settle`].
unsafe fn br_answer(vm: *mut Vm, cpu: *mut Cpu, rax: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        br_return(cpu, rax);
        br_settle(vm, cpu)
    }
}

/// Port of C `ocerz_bridge_return` (src/bridge.c:1413).
///
/// # Safety
///
/// `cpu` at a call.
pub unsafe fn bridge_return(cpu: *mut Cpu, rax: u64) {
    // SAFETY: per the contract.
    unsafe { br_return(cpu, rax) }
}

/// Port of C `ocerz_bridge_settle` (src/bridge.c:1418).
///
/// # Safety
///
/// `vm`, `cpu` valid.
pub unsafe fn bridge_settle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_settle(vm, cpu) }
}

fn set_errno(e: i32) {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() = e };
}

fn errno() -> i32 {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() }
}

/// Stops the process for an export that cannot be crossed.
fn unimplemented(msg: std::fmt::Arguments<'_>) -> ! {
    diag!("ocerz: bridge: {msg}\n");
    // SAFETY: the process stops.
    unsafe { libc::exit(crate::vdylib::BRIDGE_UNIMPL_EXIT as i32) }
}

/// The host symbol `name` of `lib`, kept in `cache`; null when the host has none.
fn cached_symbol(cache: &AtomicUsize, lib: &CStr, name: &CStr) -> *mut c_void {
    let mut f = cache.load(Acquire);
    if f == 0 {
        // SAFETY: C strings.
        f = unsafe { bridge_host_symbol(lib.as_ptr(), name.as_ptr()) } as usize;
        if f != 0 {
            cache.store(f, Release);
        }
    }
    f as *mut c_void
}

/// [`cached_symbol`], stopping the process when the host has none.
fn need_symbol(cache: &AtomicUsize, lib: &CStr, name: &CStr) -> *mut c_void {
    let f = cached_symbol(cache, lib, name);
    if f.is_null() {
        unimplemented(format_args!("_{} has no host symbol", name.to_string_lossy()));
    }
    f
}

/// A host function pointer of the type the caller names.
///
/// # Safety
///
/// `f` a function of type `F`.
unsafe fn host_fn<F: Copy>(f: *mut c_void) -> F {
    // SAFETY: per the contract.
    unsafe { core::mem::transmute_copy(&f) }
}

/// The host pointer of guest pointer `p`, null kept null.
fn opt(p: u64) -> *mut c_void {
    if p != 0 { g2h(p).cast() } else { core::ptr::null_mut() }
}

/// The guest address of host pointer `p`, null kept null.
fn gaddr(p: *const c_void) -> u64 {
    // SAFETY: the address is only converted.
    if p.is_null() { 0 } else { unsafe { crate::mem::h2g(p) } }
}

// ---- thunks: native functions the guest calls ----

const BR_THUNK_MAX: usize = 128;
const BR_THUNK_STRIDE: u64 = 16;
const BR_THUNK_SLOT: u64 = 0x800;

struct BrThunk {
    func: usize,
    name: usize,
    notation: CString,
    sig: Box<AbiSig>,
}

static G_BR_THUNKS: [OnceLock<BrThunk>; BR_THUNK_MAX] = [const { OnceLock::new() }; BR_THUNK_MAX];
static G_BR_THUNKS_N: AtomicU32 = AtomicU32::new(0);
static G_BR_THUNK_PAGE: AtomicU64 = AtomicU64::new(0);
static G_BR_THUNK_LOCK: Mutex<()> = Mutex::new(());

/// The guest page of thunks, each loading its number into r10d and jumping to the native-function trampoline.
fn br_thunk_page_locked() -> u64 {
    let have = G_BR_THUNK_PAGE.load(Acquire);
    if have != 0 {
        return have;
    }
    let tramp = crate::vdylib::vdylib_trampoline(crate::vdylib::VDYLIB_TRAMP_NATIVE_FN);
    let size = crate::mem::GUEST_PAGE_SIZE;
    let made = if tramp != 0 {
        ocerz_map_anywhere(size, libc::PROT_READ | libc::PROT_WRITE)
    } else {
        0
    };
    if made == 0 {
        return 0;
    }
    // SAFETY: a fresh guest page, not yet published.
    let buf = unsafe { core::slice::from_raw_parts_mut(g2h(made).cast::<u8>(), size as usize) };
    buf.fill(0xcc);
    for k in 0..BR_THUNK_MAX as u64 {
        let at = (k * BR_THUNK_STRIDE) as usize;
        let rel = (BR_THUNK_SLOT as i64 - (k * BR_THUNK_STRIDE + 12) as i64) as i32;
        buf[at..at + 2].copy_from_slice(&[0x41, 0xba]);
        buf[at + 2..at + 6].copy_from_slice(&(k as u32).to_le_bytes());
        buf[at + 6..at + 8].copy_from_slice(&[0xff, 0x25]);
        buf[at + 8..at + 12].copy_from_slice(&rel.to_le_bytes());
    }
    let slot = BR_THUNK_SLOT as usize;
    buf[slot..slot + 8].copy_from_slice(&tramp.to_le_bytes());
    if crate::mem::protect(made, size, libc::PROT_READ | libc::PROT_EXEC) != OK {
        crate::mem::unmap(made, size);
        return 0;
    }
    G_BR_THUNK_PAGE.store(made, Release);
    made
}

/// Port of C `ocerz_bridge_native_thunk` (src/bridge.c:667): a guest function that calls native `func` under
/// `notation`, 0 when none can be made.
///
/// # Safety
///
/// `name` null or a C string that lives for ever, `notation` null or a C string.
pub unsafe fn bridge_native_thunk(func: *const c_void, name: *const c_char, notation: *const c_char) -> u64 {
    if func.is_null() || notation.is_null() {
        return 0;
    }
    let _guard = lock(&G_BR_THUNK_LOCK);
    let n = G_BR_THUNKS_N.load(Acquire) as usize;
    let mut k = G_BR_THUNKS[..n]
        .iter()
        .position(|t| t.get().is_some_and(|t| t.func == func as usize))
        .unwrap_or(n);
    if k == n && n < BR_THUNK_MAX {
        let mut sig: Box<AbiSig> = Box::default();
        // SAFETY: per the contract.
        if unsafe { crate::abi::abi_parse(notation, &raw mut *sig) } == OK {
            let name = if name.is_null() {
                c"(native function)".as_ptr()
            } else {
                name
            };
            // SAFETY: per the contract.
            let notation = CString::new(unsafe { cstr_bytes(notation) }).unwrap_or_default();
            let _ = G_BR_THUNKS[n].set(BrThunk {
                func: func as usize,
                name: name as usize,
                notation,
                sig,
            });
            G_BR_THUNKS_N.store(n as u32 + 1, Release);
        } else {
            k = BR_THUNK_MAX;
        }
    }
    if k >= BR_THUNK_MAX {
        return 0;
    }
    let page = br_thunk_page_locked();
    if page != 0 {
        page + k as u64 * BR_THUNK_STRIDE
    } else {
        0
    }
}

/// Port of C `ocerz_bridge_thunk_trap` (src/bridge.c:699): the guest called a thunk.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn bridge_thunk_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let k = arg(cpu, 10) as u32;
        let t = if k < G_BR_THUNKS_N.load(Acquire) {
            G_BR_THUNKS[k as usize].get()
        } else {
            None
        };
        let Some(t) = t else {
            ocerz_fatal!(
                "bridge: a thunk numbered {} for a native function was called, and ocerz made no such thunk\n",
                k
            );
            return STEP_FATAL as i32;
        };
        let mut outer = NO_FRAME;
        bridge_raise(
            &raw mut outer,
            c"ocerz".as_ptr(),
            t.name as *const c_char,
            t.notation.as_ptr(),
            t.func as *const c_void,
        );
        let rc = crate::abi::abi_perform(&raw const *t.sig, t.func as *const c_void, cpu);
        bridge_lower(&raw const outer);
        if rc != STEP_OK as i32 {
            return rc;
        }
        br_settle(vm, cpu)
    }
}

// ---- malloc zones ----

/// `malloc_zone_t`, its functions as words.
#[repr(C)]
struct MallocZone {
    reserved1: *mut c_void,
    reserved2: *mut c_void,
    size: Option<unsafe extern "C" fn(*mut MallocZone, *const c_void) -> usize>,
    malloc: unsafe extern "C" fn(*mut MallocZone, usize) -> *mut c_void,
    calloc: unsafe extern "C" fn(*mut MallocZone, usize, usize) -> *mut c_void,
    valloc: unsafe extern "C" fn(*mut MallocZone, usize) -> *mut c_void,
    free: unsafe extern "C" fn(*mut MallocZone, *mut c_void),
    realloc: unsafe extern "C" fn(*mut MallocZone, *mut c_void, usize) -> *mut c_void,
    destroy: *const c_void,
    zone_name: *const c_char,
    batch_malloc: Option<unsafe extern "C" fn(*mut MallocZone, usize, *mut *mut c_void, u32) -> u32>,
    batch_free: Option<unsafe extern "C" fn(*mut MallocZone, *mut *mut c_void, u32)>,
    introspect: *const MallocIntrospection,
    version: u32,
    memalign: Option<unsafe extern "C" fn(*mut MallocZone, usize, usize) -> *mut c_void>,
    free_definite_size: Option<unsafe extern "C" fn(*mut MallocZone, *mut c_void, usize)>,
    pressure_relief: Option<unsafe extern "C" fn(*mut MallocZone, usize) -> usize>,
    claimed_address: Option<unsafe extern "C" fn(*mut MallocZone, *mut c_void) -> i32>,
    try_free_default: Option<unsafe extern "C" fn(*mut MallocZone, *mut c_void)>,
}

/// `malloc_introspection_t`.
#[repr(C)]
struct MallocIntrospection {
    enumerator: *const c_void,
    good_size: Option<unsafe extern "C" fn(*mut MallocZone, usize) -> usize>,
    check: Option<unsafe extern "C" fn(*mut MallocZone) -> i32>,
    print: Option<unsafe extern "C" fn(*mut MallocZone, i32)>,
    log: Option<unsafe extern "C" fn(*mut MallocZone, *mut c_void)>,
    force_lock: Option<unsafe extern "C" fn(*mut MallocZone)>,
    force_unlock: Option<unsafe extern "C" fn(*mut MallocZone)>,
    statistics: *const c_void,
    zone_locked: Option<unsafe extern "C" fn(*mut MallocZone) -> i32>,
    enable_discharge_checking: *const c_void,
    disable_discharge_checking: *const c_void,
    discharge: *const c_void,
    enumerate_discharged_pointers: *const c_void,
    reinit_lock: Option<unsafe extern "C" fn(*mut MallocZone)>,
}

/// `malloc_statistics_t`.
#[repr(C)]
#[derive(Default)]
struct MallocStatistics {
    blocks_in_use: u32,
    size_in_use: usize,
    max_size_in_use: usize,
    size_allocated: usize,
}

unsafe extern "C" {
    fn malloc_destroy_zone(zone: *mut MallocZone);
    fn malloc_good_size(size: usize) -> usize;
    fn malloc_zone_statistics(zone: *mut MallocZone, stats: *mut MallocStatistics);
    fn malloc_set_zone_name(zone: *mut MallocZone, name: *const c_char);
}

const BR_ZONE_WORDS: usize = 25;
const BR_ZONE_VERSION_WORD: usize = 13;
const BR_ZONE_VERSION_CAP: u32 = 13;
const BR_ZONE_VIEWS: usize = 32;
const BR_ZONE_INTROSPECT_WORD: usize = 12;
const BR_ZONE_INTROSPECT_AT: u64 = 0x400;
const BR_ZONE_INTROSPECT_WORDS: usize = 17;

/// A native zone as the guest sees it: a structure in guest memory whose functions are thunks.
struct BrZoneView {
    view: u64,
    native: usize,
    made: [u64; BR_ZONE_WORDS],
}

static G_BR_VIEWS: [OnceLock<BrZoneView>; BR_ZONE_VIEWS] = [const { OnceLock::new() }; BR_ZONE_VIEWS];
static G_BR_VIEWS_N: AtomicU32 = AtomicU32::new(0);
static G_BR_VIEWS_LOCK: Mutex<()> = Mutex::new(());

fn br_views() -> impl Iterator<Item = &'static BrZoneView> {
    G_BR_VIEWS[..G_BR_VIEWS_N.load(Acquire) as usize]
        .iter()
        .filter_map(OnceLock::get)
}

fn br_view_find(view: u64) -> Option<&'static BrZoneView> {
    if view == 0 {
        None
    } else {
        br_views().find(|v| v.view == view)
    }
}

/// The zone behind a pointer a thunk was handed.
///
/// # Safety
///
/// `given` a zone or a view.
unsafe fn brz_native(given: *mut MallocZone) -> *mut MallocZone {
    br_view_find(gaddr(given.cast())).map_or(given, |v| v.native as *mut MallocZone)
}

/// The native zone and its structure.
///
/// # Safety
///
/// As [`brz_native`].
unsafe fn brz<'a>(g: *mut MallocZone) -> (*mut MallocZone, &'a MallocZone) {
    // SAFETY: per the contract.
    unsafe {
        let z = brz_native(g);
        (z, &*z)
    }
}

/// The native zone's introspection table, when it has one.
///
/// # Safety
///
/// As [`brz_native`].
unsafe fn brz_introspect<'a>(g: *mut MallocZone) -> (*mut MallocZone, Option<&'a MallocIntrospection>) {
    // SAFETY: per the contract.
    unsafe {
        let (z, s) = brz(g);
        (z, s.introspect.as_ref())
    }
}

macro_rules! zone_fn {
    ($(fn $name:ident($g:ident $(, $a:ident: $t:ty)*) $(-> $r:ty)? $body:block)+) => {$(
        /// # Safety
        ///
        /// Called through a thunk with the arguments of the zone function it stands for.
        unsafe extern "C" fn $name($g: *mut MallocZone $(, $a: $t)*) $(-> $r)? {
            // SAFETY: per the contract.
            unsafe { $body }
        }
    )+};
}

zone_fn! {
    fn brz_size(g, p: *const c_void) -> usize { let (z, s) = brz(g); s.size.map_or(0, |f| f(z, p)) }
    fn brz_malloc(g, n: usize) -> *mut c_void { let (z, s) = brz(g); (s.malloc)(z, n) }
    fn brz_calloc(g, a: usize, b: usize) -> *mut c_void { let (z, s) = brz(g); (s.calloc)(z, a, b) }
    fn brz_valloc(g, n: usize) -> *mut c_void { let (z, s) = brz(g); (s.valloc)(z, n) }
    fn brz_free(g, p: *mut c_void) { let (z, s) = brz(g); (s.free)(z, p) }
    fn brz_realloc(g, p: *mut c_void, n: usize) -> *mut c_void { let (z, s) = brz(g); (s.realloc)(z, p, n) }
    fn brz_destroy(g) { malloc_destroy_zone(brz_native(g)) }
    fn brz_batch_malloc(g, size: usize, results: *mut *mut c_void, n: u32) -> u32 {
        let (z, s) = brz(g);
        s.batch_malloc.map_or(0, |f| f(z, size, results, n))
    }
    fn brz_batch_free(g, ptrs: *mut *mut c_void, n: u32) {
        let (z, s) = brz(g);
        if let Some(f) = s.batch_free {
            return f(z, ptrs, n);
        }
        for k in 0..n as usize {
            if !(*ptrs.add(k)).is_null() {
                (s.free)(z, *ptrs.add(k));
            }
        }
    }
    fn brz_memalign(g, align: usize, n: usize) -> *mut c_void {
        let (z, s) = brz(g);
        s.memalign.map_or(core::ptr::null_mut(), |f| f(z, align, n))
    }
    fn brz_free_definite_size(g, p: *mut c_void, n: usize) {
        let (z, s) = brz(g);
        match s.free_definite_size {
            Some(f) if s.version >= 6 => f(z, p, n),
            _ => (s.free)(z, p),
        }
    }
    fn brz_pressure_relief(g, goal: usize) -> usize {
        let (z, s) = brz(g);
        match s.pressure_relief {
            Some(f) if s.version >= 8 => f(z, goal),
            _ => 0,
        }
    }
    fn brz_claimed_address(g, p: *mut c_void) -> i32 {
        let (z, s) = brz(g);
        match s.claimed_address {
            Some(f) if s.version >= 10 => f(z, p),
            _ => i32::from(s.size.is_some_and(|f| f(z, p) != 0)),
        }
    }
    fn brz_try_free_default(g, p: *mut c_void) {
        let (z, s) = brz(g);
        match s.try_free_default {
            Some(f) if s.version >= 13 => f(z, p),
            _ => libc::free(p),
        }
    }
    fn brz_good_size(g, n: usize) -> usize {
        match brz_introspect(g) {
            (z, Some(i)) if i.good_size.is_some() => i.good_size.map_or(0, |f| f(z, n)),
            _ => malloc_good_size(n),
        }
    }
    fn brz_check(g) -> i32 {
        let (z, i) = brz_introspect(g);
        i.and_then(|i| i.check).map_or(1, |f| f(z))
    }
    fn brz_print(g, verbose: i32) {
        let (z, i) = brz_introspect(g);
        if let Some(f) = i.and_then(|i| i.print) {
            f(z, verbose);
        }
    }
    fn brz_log(g, address: *mut c_void) {
        let (z, i) = brz_introspect(g);
        if let Some(f) = i.and_then(|i| i.log) {
            f(z, address);
        }
    }
    fn brz_force_lock(g) {
        let (z, i) = brz_introspect(g);
        if let Some(f) = i.and_then(|i| i.force_lock) {
            f(z);
        }
    }
    fn brz_force_unlock(g) {
        let (z, i) = brz_introspect(g);
        if let Some(f) = i.and_then(|i| i.force_unlock) {
            f(z);
        }
    }
    fn brz_statistics(g, stats: *mut MallocStatistics) { malloc_zone_statistics(brz_native(g), stats) }
    fn brz_zone_locked(g) -> i32 {
        let (z, i) = brz_introspect(g);
        i.and_then(|i| i.zone_locked).map_or(0, |f| f(z))
    }
    fn brz_reinit_lock(g) {
        let (z, s) = brz(g);
        if s.version >= 9
            && let Some(f) = s.introspect.as_ref().and_then(|i| i.reinit_lock) {
                f(z);
            }
    }
}

/// The introspection functions: (word, function, name, notation).
fn br_introspect_fns() -> [(usize, *const c_void, &'static CStr, &'static CStr); 9] {
    [
        (1, brz_good_size as *const c_void, c"(zone good_size)", c"L(pL)"),
        (2, brz_check as *const c_void, c"(zone check)", c"i(p)"),
        (3, brz_print as *const c_void, c"(zone print)", c"v(pi)"),
        (4, brz_log as *const c_void, c"(zone log)", c"v(pp)"),
        (5, brz_force_lock as *const c_void, c"(zone force_lock)", c"v(p)"),
        (6, brz_force_unlock as *const c_void, c"(zone force_unlock)", c"v(p)"),
        (7, brz_statistics as *const c_void, c"(zone statistics)", c"v(pp)"),
        (8, brz_zone_locked as *const c_void, c"(zone zone_locked)", c"i(p)"),
        (13, brz_reinit_lock as *const c_void, c"(zone reinit_lock)", c"v(p)"),
    ]
}

/// The zone functions: (word, function, name, notation).
fn br_zone_fns() -> [(usize, *const c_void, &'static CStr, &'static CStr); 14] {
    [
        (2, brz_size as *const c_void, c"(zone size)", c"L(pp)"),
        (3, brz_malloc as *const c_void, c"(zone malloc)", c"p(pL)"),
        (4, brz_calloc as *const c_void, c"(zone calloc)", c"p(pLL)"),
        (5, brz_valloc as *const c_void, c"(zone valloc)", c"p(pL)"),
        (6, brz_free as *const c_void, c"(zone free)", c"v(pp)"),
        (7, brz_realloc as *const c_void, c"(zone realloc)", c"p(ppL)"),
        (8, brz_destroy as *const c_void, c"(zone destroy)", c"v(p)"),
        (
            10,
            brz_batch_malloc as *const c_void,
            c"(zone batch_malloc)",
            c"u(pLpu)",
        ),
        (11, brz_batch_free as *const c_void, c"(zone batch_free)", c"v(ppu)"),
        (14, brz_memalign as *const c_void, c"(zone memalign)", c"p(pLL)"),
        (
            15,
            brz_free_definite_size as *const c_void,
            c"(zone free_definite_size)",
            c"v(ppL)",
        ),
        (
            16,
            brz_pressure_relief as *const c_void,
            c"(zone pressure_relief)",
            c"L(pL)",
        ),
        (
            17,
            brz_claimed_address as *const c_void,
            c"(zone claimed_address)",
            c"i(pp)",
        ),
        (
            18,
            brz_try_free_default as *const c_void,
            c"(zone try_free_default)",
            c"v(pp)",
        ),
    ]
}

/// The thunks of `fns` into `words`; false when one cannot be made.
fn br_zone_thunks(fns: &[(usize, *const c_void, &'static CStr, &'static CStr)], words: &mut [u64]) -> bool {
    fns.iter().all(|&(word, f, name, notation)| {
        // SAFETY: static strings.
        words[word] = unsafe { bridge_native_thunk(f, name.as_ptr(), notation.as_ptr()) };
        words[word] != 0
    })
}

/// The guest view of native zone `z`, made the first time; 0 when none can be made.
fn br_zone_view(z: *mut c_void) -> u64 {
    if z.is_null() {
        return 0;
    }
    let z = z.cast::<MallocZone>();
    let _guard = lock(&G_BR_VIEWS_LOCK);
    if let Some(v) = br_views().find(|v| v.native == z as usize) {
        return v.view;
    }
    let n = G_BR_VIEWS_N.load(Acquire) as usize;
    if n >= BR_ZONE_VIEWS {
        return 0;
    }
    let size = crate::mem::GUEST_PAGE_SIZE;
    let page = ocerz_map_anywhere(size, libc::PROT_READ | libc::PROT_WRITE);
    if page == 0 {
        return 0;
    }
    let mut made = [0u64; BR_ZONE_WORDS];
    let mut introspect = [0u64; BR_ZONE_INTROSPECT_WORDS];
    if !br_zone_thunks(&br_zone_fns(), &mut made) || !br_zone_thunks(&br_introspect_fns(), &mut introspect) {
        crate::mem::unmap(page, size);
        return 0;
    }
    // SAFETY: a native zone.
    let (version, zone_name) = unsafe { ((*z).version.min(BR_ZONE_VERSION_CAP), (*z).zone_name) };
    made[BR_ZONE_INTROSPECT_WORD] = page + BR_ZONE_INTROSPECT_AT;
    for (w, &f) in introspect.iter().enumerate() {
        ocerz_st(page + BR_ZONE_INTROSPECT_AT + 8 * w as u64, 8, f);
    }
    made[9] = gaddr(zone_name.cast());
    made[BR_ZONE_VERSION_WORD] = version.into();
    for (w, &f) in made.iter().enumerate() {
        ocerz_st(page + 8 * w as u64, 8, f);
    }
    let _ = G_BR_VIEWS[n].set(BrZoneView {
        view: page,
        native: z as usize,
        made,
    });
    G_BR_VIEWS_N.store(n as u32 + 1, Release);
    page
}

const BR_ZONE_SLOTS: usize = 64;

/// The zones the guest is told of, seeded with the host's.
struct Zones {
    zones: Vec<u64>,
    seeded: bool,
}

static G_BR_ZONES: Mutex<Zones> = Mutex::new(Zones {
    zones: Vec::new(),
    seeded: false,
});

type GetAllZones = unsafe extern "C" fn(u32, *const c_void, u64, u64) -> i32;

/// The zones, seeded.
fn br_zones() -> MutexGuard<'static, Zones> {
    let mut z = lock(&G_BR_ZONES);
    if z.seeded {
        return z;
    }
    z.seeded = true;
    // SAFETY: C strings; the symbol has this type.
    unsafe {
        let f = bridge_host_symbol(BRIDGE_LIBSYSTEM.as_ptr(), c"malloc_get_all_zones".as_ptr());
        if f.is_null() {
            return z;
        }
        let f: GetAllZones = host_fn(f);
        let mut addrs = 0u64;
        let mut count = 0u32;
        if f(
            mach_task_self_,
            core::ptr::null(),
            (&raw mut addrs) as u64,
            (&raw mut count) as u64,
        ) != 0
            || addrs == 0
        {
            return z;
        }
        for k in 0..count as usize {
            if z.zones.len() >= BR_ZONE_SLOTS {
                break;
            }
            let view = br_zone_view(*(addrs as *const u64).add(k) as *mut c_void);
            if view != 0 {
                z.zones.push(view);
            }
        }
    }
    z
}

fn br_zone_add(zone: u64) {
    if zone == 0 {
        return;
    }
    let mut z = br_zones();
    if z.zones.len() < BR_ZONE_SLOTS {
        z.zones.push(zone);
    }
}

fn br_zone_remove(zone: u64) {
    if zone == 0 {
        return;
    }
    let mut z = br_zones();
    if let Some(k) = z.zones.iter().position(|&v| v == zone) {
        z.zones.swap_remove(k);
    }
}

/// # Safety
///
/// The handlers' contract: `vm`, `cpu` at the call.
unsafe fn br_malloc_zone_register_tracked(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let zone = arg(cpu, RDI);
        ocerz_log!(
            "bridge: malloc zone register takes zone {}, tracked for guest queries\n",
            Hx(zone)
        );
        br_zone_add(zone);
        br_answer(vm, cpu, 0)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_zone_unregister_tracked(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let zone = arg(cpu, RDI);
        ocerz_log!("bridge: malloc zone unregister takes zone {}\n", Hx(zone));
        br_zone_remove(zone);
        br_answer(vm, cpu, 0)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_default_zone_tracked(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    let first = br_zones().zones.first().copied();
    // SAFETY: per the contract; malloc_default_zone takes nothing and answers a zone.
    unsafe {
        if let Some(first) = first.filter(|&f| f != 0) {
            return br_answer(vm, cpu, first);
        }
        let f = cached_symbol(&CACHE, BRIDGE_LIBSYSTEM, c"malloc_default_zone");
        if f.is_null() {
            return br_answer(vm, cpu, 0);
        }
        let f: unsafe extern "C" fn() -> *mut c_void = host_fn(f);
        br_answer(vm, cpu, br_zone_view(f()))
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_default_purgeable_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract; the symbol takes nothing and answers a zone.
    unsafe {
        let f = cached_symbol(&CACHE, BRIDGE_LIBSYSTEM, c"malloc_default_purgeable_zone");
        if f.is_null() {
            return br_answer(vm, cpu, 0);
        }
        let g: unsafe extern "C" fn() -> *mut c_void = host_fn(f);
        let r = raised(BRIDGE_LIBSYSTEM, c"_malloc_default_purgeable_zone", c"p()", f, || g());
        let view = br_zone_view(r);
        let known = br_zones().zones.contains(&view);
        if !known {
            br_zone_add(view);
        }
        br_answer(vm, cpu, view)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_get_all_zones_tracked(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    const KERN_FAILURE_: u64 = 5;
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract; the guest's pointers are handed to the host as they are, as native mode maps them.
    unsafe {
        let reader = arg(cpu, RSI);
        let mut native_reader = core::ptr::null_mut();
        if reader != 0 {
            native_reader = crate::abi::abi_callback_intern(reader, c"i(uLLp)".as_ptr());
            if native_reader.is_null() {
                return br_answer(vm, cpu, KERN_FAILURE_);
            }
        }
        let f = cached_symbol(&CACHE, BRIDGE_LIBSYSTEM, c"malloc_get_all_zones");
        if f.is_null() {
            return br_answer(vm, cpu, KERN_FAILURE_);
        }
        let task = arg(cpu, RDI);
        let addresses = arg(cpu, RDX);
        let countp = arg(cpu, RCX);
        let f: GetAllZones = host_fn(f);
        let kr = f(task as u32, native_reader, addresses, countp);
        let answer = u64::from(kr as u32);
        if kr != 0 || addresses == 0 || countp == 0 {
            return br_answer(vm, cpu, answer);
        }
        let eff = br_zones().zones.clone();
        if eff.is_empty() {
            return br_answer(vm, cpu, answer);
        }
        let n = eff.len() as u64;
        // the guest keeps the array, as it keeps the host's
        let out = eff.leak().as_ptr() as u64;
        ocerz_st(addresses, 8, out);
        ocerz_st(countp, 4, n);
        br_answer(vm, cpu, answer)
    }
}

const BR_ZONE_SIZE: u64 = 16;
const BR_ZONE_MALLOC: u64 = 24;
const BR_ZONE_CALLOC: u64 = 32;
const BR_ZONE_VALLOC: u64 = 40;
const BR_ZONE_FREE: u64 = 48;
const BR_ZONE_REALLOC: u64 = 56;
const BR_ZONE_DESTROY: u64 = 64;
const BR_ZONE_NAME: u64 = 72;
const BR_ZONE_MEMALIGN: u64 = 112;
const BR_ZONE_PRESSURE_RELIEF: u64 = 128;

/// Whether `zone` is one of the guest's own, whose functions are guest code.
fn br_zone_is_guest(zone: u64) -> bool {
    if zone == 0 {
        return false;
    }
    let f = ld(zone + BR_ZONE_MALLOC, 8);
    f != 0 && crate::abi::abi_is_guest_code(f) != 0
}

/// A zone call: a guest zone's goes to the guest's function, a view's or a host zone's to the host's.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_zone_forward(
    vm: *mut Vm,
    cpu: *mut Cpu,
    export: &CStr,
    sig: &CStr,
    slot: u64,
    cache: &AtomicUsize,
) -> i32 {
    // SAFETY: per the contract; the host's zone calls take up to four words.
    unsafe {
        let zone = arg(cpu, RDI);
        let view = br_view_find(zone);
        let target = if zone != 0 { ld(zone + slot, 8) } else { 0 };
        let guests = match view {
            Some(v) => target != v.made[(slot / 8) as usize],
            None => br_zone_is_guest(zone),
        };
        if guests {
            if target == 0 {
                return br_answer(vm, cpu, 0);
            }
            (*cpu).rip = target;
            return STEP_OK as i32;
        }
        // the export without its underscore
        let name = CStr::from_bytes_with_nul(&export.to_bytes_with_nul()[1..]).unwrap_or(export);
        let f = cached_symbol(cache, BRIDGE_LIBSYSTEM, name);
        if f.is_null() {
            return br_answer(vm, cpu, 0);
        }
        let g: unsafe extern "C" fn(u64, u64, u64, u64) -> u64 = host_fn(f);
        let z = view.map_or(zone, |v| v.native as u64);
        let (a, b, c) = (arg(cpu, RSI), arg(cpu, RDX), arg(cpu, RCX));
        let r = raised(BRIDGE_LIBSYSTEM, export, sig, f, || g(z, a, b, c));
        br_answer(vm, cpu, r)
    }
}

/// The handlers that are [`br_zone_forward`] of one export.  The typed calls carry a malloc_type_id_t after the untyped
/// arguments: a view passes it on to the host's typed call, and a guest zone gets its untyped slot, which ignores the
/// extra register.
macro_rules! zone_handlers {
    ($($name:ident: $export:literal, $sig:literal, $slot:expr;)+) => {$(
        /// # Safety
        ///
        /// The handlers' contract.
        unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            static CACHE: AtomicUsize = AtomicUsize::new(0);
            // SAFETY: per the contract.
            unsafe { br_zone_forward(vm, cpu, $export, $sig, $slot, &CACHE) }
        }
    )+};
}

zone_handlers! {
    br_malloc_zone_malloc: c"_malloc_zone_malloc", c"p(pL)", BR_ZONE_MALLOC;
    br_malloc_zone_calloc: c"_malloc_zone_calloc", c"p(pLL)", BR_ZONE_CALLOC;
    br_malloc_zone_valloc: c"_malloc_zone_valloc", c"p(pL)", BR_ZONE_VALLOC;
    br_malloc_zone_free: c"_malloc_zone_free", c"v(pp)", BR_ZONE_FREE;
    br_malloc_zone_realloc: c"_malloc_zone_realloc", c"p(ppL)", BR_ZONE_REALLOC;
    br_malloc_zone_memalign: c"_malloc_zone_memalign", c"p(pLL)", BR_ZONE_MEMALIGN;
    br_malloc_type_zone_malloc: c"_malloc_type_zone_malloc", c"p(pLL)", BR_ZONE_MALLOC;
    br_malloc_type_zone_calloc: c"_malloc_type_zone_calloc", c"p(pLLL)", BR_ZONE_CALLOC;
    br_malloc_type_zone_valloc: c"_malloc_type_zone_valloc", c"p(pLL)", BR_ZONE_VALLOC;
    br_malloc_type_zone_free: c"_malloc_type_zone_free", c"v(ppL)", BR_ZONE_FREE;
    br_malloc_type_zone_realloc: c"_malloc_type_zone_realloc", c"p(ppLL)", BR_ZONE_REALLOC;
    br_malloc_type_zone_memalign: c"_malloc_type_zone_memalign", c"p(pLLL)", BR_ZONE_MEMALIGN;
    br_malloc_zone_pressure_relief: c"_malloc_zone_pressure_relief", c"L(pL)", BR_ZONE_PRESSURE_RELIEF;
}

/// malloc_zone_statistics fills a malloc_statistics_t, a count and three sizes laid out alike on both sides: a view
/// answers its host zone's numbers, a null zone every host zone's, and a zone of the guest's own nothing ocerz counts.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_zone_statistics(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (zone, out) = (arg(cpu, RDI), arg(cpu, RSI));
        let view = br_view_find(zone);
        let mut st = MallocStatistics::default();
        if zone == 0 || view.is_some() {
            let z = view.map_or(core::ptr::null_mut(), |v| v.native as *mut MallocZone);
            raised(
                BRIDGE_LIBSYSTEM,
                c"_malloc_zone_statistics",
                c"v(pp)",
                malloc_zone_statistics as *const c_void,
                || {
                    malloc_zone_statistics(z, &raw mut st);
                },
            );
        }
        if out != 0 {
            ocerz_st(out, 8, st.blocks_in_use.into());
            ocerz_st(out + 8, 8, st.size_in_use as u64);
            ocerz_st(out + 16, 8, st.max_size_in_use as u64);
            ocerz_st(out + 24, 8, st.size_allocated as u64);
        }
        br_answer(vm, cpu, 0)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_destroy_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        br_zone_remove(arg(cpu, RDI));
        br_zone_forward(vm, cpu, c"_malloc_destroy_zone", c"v(p)", BR_ZONE_DESTROY, &CACHE)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_create_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        let f = cached_symbol(&CACHE, BRIDGE_LIBSYSTEM, c"malloc_create_zone");
        if f.is_null() {
            return br_answer(vm, cpu, 0);
        }
        let g: unsafe extern "C" fn(u64, u32) -> *mut c_void = host_fn(f);
        let (size, flags) = (arg(cpu, RDI), arg(cpu, RSI) as u32);
        let zone = raised(BRIDGE_LIBSYSTEM, c"_malloc_create_zone", c"p(Lu)", f, || g(size, flags));
        let view = br_zone_view(zone);
        br_zone_add(view);
        br_answer(vm, cpu, view)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_zone_from_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        let ptr = arg(cpu, RDI);
        let f = cached_symbol(&CACHE, BRIDGE_LIBSYSTEM, c"malloc_zone_from_ptr");
        let mut zone = core::ptr::null_mut();
        if !f.is_null() {
            let g: unsafe extern "C" fn(*const c_void) -> *mut c_void = host_fn(f);
            zone = raised(BRIDGE_LIBSYSTEM, c"_malloc_zone_from_ptr", c"p(p)", f, || g(opt(ptr)));
        }
        if !zone.is_null() {
            return br_answer(vm, cpu, br_zone_view(zone));
        }
        let eff = br_zones().zones.clone();
        for z in eff {
            if br_view_find(z).is_some() || !br_zone_is_guest(z) {
                continue;
            }
            let size_fn = ld(z + BR_ZONE_SIZE, 8);
            if size_fn == 0 {
                continue;
            }
            let args = [z, ptr];
            if crate::vm::vm_call(vm, size_fn, args.as_ptr(), 2, (arg(cpu, RSP) - 256) & !0xf) != 0 {
                return br_answer(vm, cpu, z);
            }
        }
        br_answer(vm, cpu, 0)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_get_zone_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let zone = arg(cpu, RDI);
        br_answer(vm, cpu, if zone != 0 { ld(zone + BR_ZONE_NAME, 8) } else { 0 })
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_malloc_set_zone_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let zone = arg(cpu, RDI);
        let name = arg(cpu, RSI);
        let view = br_view_find(zone);
        if view.is_some() || br_zone_is_guest(zone) {
            let copy = if name != 0 {
                libc::strdup(g2h(name).cast())
            } else {
                core::ptr::null_mut()
            };
            ocerz_st(zone + BR_ZONE_NAME, 8, gaddr(copy.cast()));
            if let Some(v) = view {
                malloc_set_zone_name(v.native as *mut MallocZone, copy);
            }
            return br_answer(vm, cpu, 0);
        }
        malloc_set_zone_name(g2h(zone).cast(), opt(name).cast_const().cast());
        br_answer(vm, cpu, 0)
    }
}

unsafe extern "C" {
    static mach_task_self_: u32;
}

// ---- ending the process ----

/// OCERZ_EXITLOG: where an exit came from.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn br_exitlog(cpu: *const Cpu, how: &str) {
    if getenv(c"OCERZ_EXITLOG").is_none() {
        return;
    }
    // SAFETY: per the contract.
    let (rsp, mut fp, code) = unsafe { (arg(cpu, RSP), arg(cpu, RBP), arg(cpu, RDI) as i32) };
    // SAFETY: the summary is a C string.
    let summary = String::from_utf8_lossy(cbuf(unsafe { &*crate::globals::CMDLINE_SUMMARY.get() }));
    // SAFETY: getpid(2).
    let pid = unsafe { libc::getpid() };
    let mut line = format!(
        "ocerz: EXITLOG[{pid} \"{summary}\"] {how} code={code} from={} ret-chain:",
        Hx(ld(rsp, 8))
    );
    let mut d = 0;
    while d < 8 && fp > 0x10000 && fp < crate::mem::TOP_HI {
        line += &format!(" {}", Hx(ld(fp + 8, 8)));
        let nf = ld(fp, 8);
        if nf <= fp {
            break;
        }
        fp = nf;
        d += 1;
    }
    diag!("{line}\n");
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_exit(_vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        br_exitlog(cpu, "exit");
        libc::exit((arg(cpu, RDI) & 0xff) as i32)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_exit_now(_vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        br_exitlog(cpu, "_exit");
        libc::_exit((arg(cpu, RDI) & 0xff) as i32)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_error(_vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let gs = (*cpu).gs_base;
        let at = if gs != 0 {
            gs + crate::dyld::ERRNO_SLOT
        } else {
            gaddr(libc::__error().cast())
        };
        br_return(cpu, at);
    }
    STEP_OK as i32
}

/// A call answered with 0 and not made: an export no header declares, whose arguments ocerz cannot know, and whose
/// effect a program can do without.  The overrides name each one and say why.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_nothing(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_answer(vm, cpu, 0) }
}

/// libRosetta's two questions about translation (tools/sdkgen/overrides).  The native library would answer them for the
/// arm64 process ocerz is.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_rosetta_current_translated(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_answer(vm, cpu, 1) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_rosetta_process_translated(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static NATIVE: OnceLock<usize> = OnceLock::new();
    // SAFETY: per the contract; rosetta_is_process_translated takes a pid and answers a bool.
    unsafe {
        let pid = arg(cpu, RDI) as libc::pid_t;
        if pid == libc::getpid() {
            return br_answer(vm, cpu, 1);
        }
        let f = *NATIVE.get_or_init(|| {
            let lib = libc::dlopen(
                c"/usr/lib/libRosetta.dylib".as_ptr(),
                libc::RTLD_LAZY | libc::RTLD_LOCAL,
            );
            if lib.is_null() {
                0
            } else {
                libc::dlsym(lib, c"rosetta_is_process_translated".as_ptr()) as usize
            }
        });
        let translated = f != 0 && {
            let f: unsafe extern "C" fn(libc::pid_t) -> bool = host_fn(f as *mut c_void);
            f(pid)
        };
        br_answer(vm, cpu, translated.into())
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_bzero(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; the guest's buffer.
    unsafe {
        let dst = arg(cpu, RDI);
        let n = arg(cpu, RSI) as usize;
        raised(BRIDGE_LIBSYSTEM, c"___bzero", c"p(pL)", bzero as *const c_void, || {
            if dst != 0 {
                bzero(g2h(dst).cast(), n);
            }
        });
        br_answer(vm, cpu, dst)
    }
}

/// Ends the process at once.  A request for the VM to exit waits for the other threads, and a thread that aborted inside
/// Boehm's stop-the-world (Mono's crash handler) left them suspended: the game froze with its audio thread looping.
fn die_134(msg: &str) -> ! {
    diag!("ocerz: bridge: {msg}\n");
    // SAFETY: flush and stop.
    unsafe {
        libc::fflush(core::ptr::null_mut());
        libc::_exit(134)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_abort(_vm: *mut Vm, _cpu: *mut Cpu) -> i32 {
    die_134("the guest called abort")
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_stack_chk_fail(_vm: *mut Vm, _cpu: *mut Cpu) -> i32 {
    die_134("the guest overran a stack guard (__stack_chk_fail)")
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_abort_report(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let fmt = arg(cpu, RDI);
        let shown = if fmt != 0 {
            crate::util::cs(g2h(fmt).cast())
        } else {
            "(no message)".into()
        };
        diag!("ocerz: bridge: the guest called abort_report_np: {shown}\n");
        br_abort(vm, cpu)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_tlv_bootstrap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let desc = arg(cpu, RDI);
        let addr = crate::dyld::tlv_address(cpu, desc);
        if addr == 0 {
            diag!(
                "ocerz: bridge: thread-local variable descriptor {} could not be resolved\n",
                Hx(desc)
            );
            crate::vm::vm_request_exit(vm, 134);
            return STEP_EXIT as i32;
        }
        // the stub pushed r11
        let rsp = arg(cpu, RSP);
        set(cpu, 11, ld(rsp, 8));
        (*cpu).rip = ld(rsp + 8, 8);
        set(cpu, RSP, rsp + 16);
        set(cpu, RAX, addr);
    }
    STEP_OK as i32
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_chkstk(_vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let rsp = arg(cpu, RSP);
        set(cpu, 11, ld(rsp, 8));
        (*cpu).rip = ld(rsp + 8, 8);
        set(cpu, RSP, rsp + 16);
    }
    STEP_OK as i32
}

/// dyld_stub_binder (ocerz_dyld_lazy_bind): the helper's two pushes come off the stack and the call goes on to the
/// function just bound, every register as the caller left it.  An import nothing defines even now ends the program with
/// its name, where dyld would abort on the same call.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_dyld_stub_binder(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let rsp = arg(cpu, RSP);
        let mut target = 0;
        let mut name = [0 as c_char; 512];
        if crate::dyld::dyld_lazy_bind(
            ld(rsp, 8),
            ld(rsp + 8, 8),
            &raw mut target,
            name.as_mut_ptr(),
            name.len(),
        ) == 0
        {
            diag!(
                "ocerz: native: lazy import {} has no definition in any loaded image\n",
                String::from_utf8_lossy(cbuf(&name))
            );
            crate::vm::vm_request_exit(vm, 71);
            return STEP_EXIT as i32;
        }
        set(cpu, RSP, rsp + 16);
        (*cpu).rip = target;
        br_settle(vm, cpu)
    }
}

// ---- signals ----

/// Returns 0, or -1 with errno `err`.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_posix(vm: *mut Vm, cpu: *mut Cpu, err: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if err != 0 {
            set_errno(err);
            br_return(cpu, u64::MAX);
        } else {
            br_return(cpu, 0);
        }
        br_settle(vm, cpu)
    }
}

/// Returns `err` itself, as the pthread calls do.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_pthread_result(vm: *mut Vm, cpu: *mut Cpu, err: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_answer(vm, cpu, u64::from(err as u32)) }
}

/// # Safety
///
/// The handlers' contract, for each of the following.
unsafe fn br_sigaction(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let err = crate::syscall::guest_sigaction_user(vm, cpu, arg(cpu, RDI) as i32, arg(cpu, RSI), arg(cpu, RDX));
        br_posix(vm, cpu, err)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_signal(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut old = 0;
        let err = crate::syscall::guest_signal(vm, cpu, arg(cpu, RDI) as i32, arg(cpu, RSI), &raw mut old);
        if err != 0 {
            set_errno(err);
            old = u64::MAX;
        }
        br_answer(vm, cpu, old)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_sigprocmask(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let err = crate::syscall::guest_sigprocmask(vm, cpu, arg(cpu, RDI) as i32, arg(cpu, RSI), arg(cpu, RDX));
        br_posix(vm, cpu, err)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_pthread_sigmask(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let err = crate::syscall::guest_sigprocmask(vm, cpu, arg(cpu, RDI) as i32, arg(cpu, RSI), arg(cpu, RDX));
        br_pthread_result(vm, cpu, err)
    }
}

/// sigsuspend and pause wait as the guest's own mask says, through ocerz's signal state, then answer -1 with EINTR and
/// deliver the signal that ended the wait, so its handler runs before the call returns to its caller.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_suspend(vm: *mut Vm, cpu: *mut Cpu, mask: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let caught = crate::syscall::guest_sigsuspend(vm, cpu, mask);
        set_errno(libc::EINTR);
        br_return(cpu, u64::MAX);
        if caught != 0 {
            crate::syscall::guest_deliver_now(cpu, caught);
        }
        br_settle(vm, cpu)
    }
}

/// A sigset_t the guest passed, 0 for null.
fn sigset_at(set: u64) -> u32 {
    if set != 0 { ld(set, 4) as u32 } else { 0 }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_sigsuspend(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_suspend(vm, cpu, sigset_at(arg(cpu, RDI)).into()) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_pause(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_suspend(vm, cpu, u64::MAX) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_sigpending(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let set = arg(cpu, RDI);
        if set != 0 {
            ocerz_st(set, 4, crate::syscall::guest_sigpending(cpu).into());
        }
        br_answer(vm, cpu, 0)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_sigwait(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (set, sigp) = (arg(cpu, RDI), arg(cpu, RSI));
        let got = crate::syscall::guest_sigwait(vm, cpu, sigset_at(set));
        if got != 0 && sigp != 0 {
            ocerz_st(sigp, 4, u64::from(got as u32));
        }
        br_answer(vm, cpu, if got != 0 { 0 } else { libc::EINTR as u64 })
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_sigaltstack(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let err = crate::syscall::guest_sigaltstack(vm, cpu, arg(cpu, RDI), arg(cpu, RSI));
        br_posix(vm, cpu, err)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_raise(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let err = crate::syscall::guest_raise(vm, cpu, arg(cpu, RDI) as i32);
        br_posix(vm, cpu, err)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_kill(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let pid = arg(cpu, RDI) as i32;
        let sig = arg(cpu, RSI) as i32;
        if pid == libc::getpid() && sig != 0 {
            if crate::syscall::guest_post_to_waiter(sig) != 0 {
                return br_posix(vm, cpu, 0);
            }
            let err = crate::syscall::guest_kill_self(vm, cpu, sig);
            return br_posix(vm, cpu, err);
        }
        let err = if libc::kill(pid, sig) == 0 { 0 } else { errno() };
        br_posix(vm, cpu, err)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_pthread_kill(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let err = crate::syscall::guest_pthread_kill(vm, cpu, arg(cpu, RDI), arg(cpu, RSI) as i32);
        br_pthread_result(vm, cpu, err)
    }
}

/// __pthread_kill names its thread by Mach port, wineserver's way of signalling its clients' threads: cache mode's
/// system call path routes the caller's own thread through the guest's signal state and sends any other a host signal.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_pthread_kill_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut err = 0;
        let r = crate::syscall::guest_thread_port_kill(vm, cpu, arg(cpu, RDI), arg(cpu, RSI) as i32, &raw mut err);
        if r != 0 {
            set_errno(err);
        }
        br_answer(vm, cpu, if r != 0 { u64::MAX } else { 0 })
    }
}

/// i386_set_ldt and i386_get_ldt keep the table cache mode's machdep calls do: Wine's ntdll.so sets up its 32-bit code
/// and data segments with them.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_ldt(vm: *mut Vm, cpu: *mut Cpu, num: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let r = crate::syscall::ldt_call(num, arg(cpu, RDI) as i32, arg(cpu, RSI), arg(cpu, RDX) as i32);
        if r < 0 {
            set_errno(-r as i32);
        }
        br_answer(vm, cpu, if r < 0 { u64::MAX } else { u64::from(r as u32) })
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_i386_set_ldt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_ldt(vm, cpu, 5) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_i386_get_ldt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_ldt(vm, cpu, 6) }
}

// ---- waits and vectors ----

const BR_ULF_NO_ERRNO: u32 = 0x0100_0000;
const BR_IOV_MAX: i64 = 1024;

unsafe extern "C" {
    fn __ulock_wait(operation: u32, addr: *mut c_void, value: u64, timeout_us: u32) -> i32;
    fn __ulock_wait2(operation: u32, addr: *mut c_void, value: u64, timeout_ns: u64, value2: u64) -> i32;
    safe fn clock_gettime_nsec_np(clock_id: libc::clockid_t) -> u64;
    fn bzero(s: *mut c_void, n: usize);
}

/// The atomic view of a word of the cpu other threads read.
///
/// # Safety
///
/// `p` a valid, aligned word of a live cpu.
unsafe fn shared<'a>(p: *mut u64) -> &'a AtomicU64 {
    // SAFETY: per the contract.
    unsafe { AtomicU64::from_ptr(p) }
}

/// Marks the thread as blocked where the unstick monitor (vm.rs) may kick it once a guest signal is pending.
///
/// # Safety
///
/// `cpu` this thread's.
unsafe fn block_begin(cpu: *mut Cpu) {
    crate::vm::unstick_start();
    // SAFETY: per the contract.
    unsafe {
        (*cpu).block_sigonly = 1;
        shared(&raw mut (*cpu).block_since_ns).store(clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW), SeqCst);
    }
}

/// # Safety
///
/// As [`block_begin`].
unsafe fn block_end(cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe {
        shared(&raw mut (*cpu).block_since_ns).store(0, SeqCst);
        (*cpu).block_sigonly = 0;
    }
}

/// Whether a signal the thread's mask lets through is pending.
///
/// # Safety
///
/// `cpu` this thread's.
unsafe fn signal_waiting(cpu: *mut Cpu) -> bool {
    // SAFETY: per the contract.
    unsafe { shared(&raw mut (*cpu).sig_pending).load(SeqCst) & !(*cpu).sig_mask != 0 }
}

/// A guest signal is delivered when the guest next leaves a crossing, so one that lands after Wine's msync last looked at
/// its word and before the ulock wait reaches the kernel is held until the wait ends, and an APC that would have set the
/// word never runs: a service's first RPC reply waited forever and services.exe gave up on it.  The wait is marked
/// kickable-if-signalled, the unstick monitor interrupts it once a guest signal is pending, and the EINTR it returns lets
/// the handler run before msync waits again.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_ulock(vm: *mut Vm, cpu: *mut Cpu, two: bool) -> i32 {
    // SAFETY: per the contract; the guest's word.
    unsafe {
        let op = arg(cpu, RDI) as u32;
        let addr = opt(arg(cpu, RSI));
        let (value, timeout) = (arg(cpu, RDX), arg(cpu, RCX));
        let (r, e);
        block_begin(cpu);
        if signal_waiting(cpu) {
            r = if op & BR_ULF_NO_ERRNO != 0 { -libc::EINTR } else { -1 };
            e = libc::EINTR;
        } else {
            r = if two {
                __ulock_wait2(op, addr, value, timeout, arg(cpu, R8))
            } else {
                __ulock_wait(op, addr, value, timeout as u32)
            };
            e = if r >= 0 {
                0
            } else if op & BR_ULF_NO_ERRNO != 0 {
                -r
            } else {
                errno()
            };
        }
        block_end(cpu);
        if e != 0 && op & BR_ULF_NO_ERRNO == 0 {
            set_errno(e);
        }
        br_answer(vm, cpu, i64::from(r) as u64)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ulock_wait(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_ulock(vm, cpu, false) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ulock_wait2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_ulock(vm, cpu, true) }
}

/// The guest's array of `cnt` iovecs with each base translated.
///
/// readv, writev, preadv, pwritev, sendmsg and recvmsg take arrays of guest pointers: in a Wine process a base below the
/// low limit names memory the host reaches only through the shadow, and Wine's server requests are gathered from the
/// Windows side's buffers, so the kernel failed them with EFAULT and Wine reported an access violation.  The array and
/// the msghdr are copied with each pointer translated; the two layouts are the same on both sides.
fn br_iov_load(giov: u64, cnt: i64) -> Result<Vec<libc::iovec>, i32> {
    if !(0..=BR_IOV_MAX).contains(&cnt) {
        return Err(libc::EINVAL);
    }
    Ok((0..cnt as u64)
        .map(|i| libc::iovec {
            iov_base: opt(ld(giov + i * 16, 8)),
            iov_len: ld(giov + i * 16 + 8, 8) as usize,
        })
        .collect())
}

/// Returns a transfer's count, or -1 with errno.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_transfer(vm: *mut Vm, cpu: *mut Cpu, r: Result<isize, i32>) -> i32 {
    if let Err(e) = r {
        set_errno(e);
    }
    // SAFETY: per the contract.
    unsafe { br_answer(vm, cpu, r.map_or(u64::MAX, |n| n as u64)) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_iov_call(vm: *mut Vm, cpu: *mut Cpu, kind: u8) -> i32 {
    // SAFETY: per the contract; the vector holds the guest's buffers.
    unsafe {
        let fd = arg(cpu, RDI) as i32;
        let cnt = i64::from(arg(cpu, RDX) as i32);
        let off = arg(cpu, RCX) as i64;
        let v = if cnt > 0 {
            br_iov_load(arg(cpu, RSI), cnt)
        } else {
            Err(libc::EINVAL)
        };
        let r = v.and_then(|v| {
            let n = cnt as i32;
            let r = match kind {
                0 => libc::readv(fd, v.as_ptr(), n),
                1 => libc::writev(fd, v.as_ptr(), n),
                2 => libc::preadv(fd, v.as_ptr(), n, off),
                _ => libc::pwritev(fd, v.as_ptr(), n, off),
            };
            if r < 0 { Err(errno()) } else { Ok(r) }
        });
        br_transfer(vm, cpu, r)
    }
}

macro_rules! kind_handlers {
    ($f:ident: $($name:ident = $kind:expr),+) => {$(
        /// # Safety
        ///
        /// The handlers' contract.
        unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe { $f(vm, cpu, $kind) }
        }
    )+};
}

kind_handlers!(br_iov_call: br_readv = 0, br_writev = 1, br_preadv = 2, br_pwritev = 3);

/// # Safety
///
/// The handlers' contract.
unsafe fn br_msg_call(vm: *mut Vm, cpu: *mut Cpu, recv: bool) -> i32 {
    // SAFETY: per the contract; the guest's msghdr and buffers.
    unsafe {
        let (fd, flags) = (arg(cpu, RDI) as i32, arg(cpu, RDX) as i32);
        let gm = arg(cpu, RSI);
        if gm == 0 {
            return br_transfer(vm, cpu, Err(libc::EFAULT));
        }
        let (name, giov, control) = (ld(gm, 8), ld(gm + 16, 8), ld(gm + 32, 8));
        let cnt = i64::from(ld(gm + 24, 4) as i32);
        let mut m: libc::msghdr = core::mem::zeroed();
        m.msg_name = opt(name);
        m.msg_namelen = ld(gm + 8, 4) as libc::socklen_t;
        m.msg_iovlen = cnt as i32;
        m.msg_control = opt(control);
        m.msg_controllen = ld(gm + 40, 4) as libc::socklen_t;
        m.msg_flags = ld(gm + 44, 4) as i32;
        let v = match cnt {
            0 => Ok(Vec::new()),
            1.. => br_iov_load(giov, cnt),
            _ => Err(libc::EINVAL),
        };
        let r = v.and_then(|mut v| {
            m.msg_iov = if v.is_empty() {
                core::ptr::null_mut()
            } else {
                v.as_mut_ptr()
            };
            let r = if recv {
                libc::recvmsg(fd, &raw mut m, flags)
            } else {
                libc::sendmsg(fd, &raw const m, flags)
            };
            if r < 0 {
                return Err(errno());
            }
            if recv {
                ocerz_st(gm + 8, 4, m.msg_namelen.into());
                ocerz_st(gm + 40, 4, m.msg_controllen.into());
                ocerz_st(gm + 44, 4, u64::from(m.msg_flags as u32));
            }
            Ok(r)
        });
        br_transfer(vm, cpu, r)
    }
}

kind_handlers!(br_msg_call: br_sendmsg = false, br_recvmsg = true);

// ---- the program and its identity ----

/// # Safety
///
/// The handlers' contract.
unsafe fn br_nsgetexecutablepath(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; the guest's buffer holds what its size says.
    unsafe {
        let path = crate::dyld::dyld_main_path();
        let buf = arg(cpu, RDI);
        let size_at = arg(cpu, RSI);
        if path.is_null() || size_at == 0 {
            return br_answer(vm, cpu, u64::from(u32::MAX));
        }
        let path = cstr_bytes(path);
        let need = path.len() as u32 + 1;
        if (ld(size_at, 4) as u32) < need {
            ocerz_st(size_at, 4, need.into());
            br_return(cpu, u64::from(u32::MAX));
        } else {
            let dst = g2h(buf).cast::<u8>();
            core::ptr::copy(path.as_ptr(), dst, path.len());
            *dst.add(path.len()) = 0;
            br_return(cpu, 0);
        }
        br_settle(vm, cpu)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_nsgetmachexecuteheader(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_answer(vm, cpu, crate::dyld::MAIN_MH.load(Relaxed)) }
}

/// Port of C `ocerz_bridge_set_process_args` (src/bridge.c:1725): the host's argument vector becomes the guest's.
///
/// # Safety
///
/// `argv` `argc` C strings that live for ever.
pub unsafe fn bridge_set_process_args(argc: i32, argv: *mut *mut c_char) {
    unsafe extern "C" {
        fn _NSGetArgc() -> *mut i32;
        fn _NSGetArgv() -> *mut *mut *mut c_char;
        fn setprogname(name: *const c_char);
    }
    // SAFETY: per the contract.
    unsafe {
        *_NSGetArgc() = argc;
        *_NSGetArgv() = argv;
        if argc > 0 && !argv.is_null() && !(*argv).is_null() {
            setprogname(*argv);
        }
    }
}

static G_BR_CF_IDENTIFIED: AtomicBool = AtomicBool::new(false);

/// A program that embeds ocerz may decide which library answers for a macOS install name: MacShack, which runs these
/// games on iOS, maps each to its own shim or to the iOS framework of the same name.  NULL from the hook falls back to
/// dlopen of the name itself, and with no hook nothing changes.
static G_BR_HOST_OPEN: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_bridge_set_host_open` (src/bridge.c:1743).
///
/// # Safety
///
/// `open` callable for the life of the process.
pub unsafe fn bridge_set_host_open(open: Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>) {
    G_BR_HOST_OPEN.store(open.map_or(core::ptr::null_mut(), |f| f as *mut ()), Release);
}

/// Initializes CoreFoundation with the guest's process path, before anything else opens it.
fn br_identify_corefoundation() {
    // SAFETY: C strings; the environment is changed before guest threads that read it start.
    unsafe {
        let path = crate::dyld::dyld_main_path();
        if path.is_null() || G_BR_CF_IDENTIFIED.swap(true, Relaxed) {
            return;
        }
        let var = BRIDGE_PROCESS_PATH_VAR.as_ptr();
        let saved = getenv(BRIDGE_PROCESS_PATH_VAR).map(CStr::to_owned);
        libc::setenv(var, path, 1);
        let name = BRIDGE_COREFOUNDATION.as_ptr();
        let mut h = libc::dlopen(name, libc::RTLD_LAZY | libc::RTLD_LOCAL | libc::RTLD_NOLOAD);
        if h.is_null() {
            h = libc::dlopen(name, libc::RTLD_LAZY | libc::RTLD_LOCAL);
        }
        match saved {
            Some(s) => libc::setenv(var, s.as_ptr(), 1),
            None => libc::unsetenv(var),
        };
        if !h.is_null() {
            ocerz_log!(
                "bridge: CoreFoundation initialized with the process path {}\n",
                crate::util::cs(path)
            );
        } else {
            ocerz_log!(
                "bridge: CoreFoundation will not open to take the guest's identity: {}\n",
                crate::util::cs(libc::dlerror())
            );
        }
    }
}

/// AppKit keys its behavior to the SDK the process was linked with, and in native mode that process is ocerz, linked with
/// a current SDK.  So AppKit layer-backs every view, as it never did for the older SDKs Intel games were built with, and
/// traps on "nil return from -makeBackingLayer" when a view that never expected to be layer-backed returns nil (Unity's
/// PlayerWindowView under OpenGL).  NSViewFixupNilFromMakeBackingLayer is AppKit's own switch for that case: it gives
/// such a view a default layer instead.  Registered once, as a registration-domain default, when AppKit first opens.
fn br_appkit_compat() {
    // objc_msgSend takes its arguments in registers: exact prototypes, never variadic
    type Send0 = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    type Send1 = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void) -> *mut c_void;
    type Send2 = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, *const c_void) -> *mut c_void;
    // SAFETY: the symbols have these types and the messages these signatures.
    unsafe {
        let sym = |n: &CStr| libc::dlsym(libc::RTLD_DEFAULT, n.as_ptr());
        let (get_class, sel_name, send, cfstr, yes) = (
            sym(c"objc_getClass"),
            sym(c"sel_registerName"),
            sym(c"objc_msgSend"),
            sym(c"CFStringCreateWithCString"),
            sym(c"kCFBooleanTrue"),
        );
        if get_class.is_null() || sel_name.is_null() || send.is_null() || cfstr.is_null() || yes.is_null() {
            return;
        }
        let get_class: unsafe extern "C" fn(*const c_char) -> *mut c_void = host_fn(get_class);
        let sel: unsafe extern "C" fn(*const c_char) -> *mut c_void = host_fn(sel_name);
        let cfstr: unsafe extern "C" fn(*const c_void, *const c_char, u32) -> *const c_void = host_fn(cfstr);
        let send0: Send0 = host_fn(send);
        let send1: Send1 = host_fn(send);
        let send2: Send2 = host_fn(send);
        let defaults = send0(
            get_class(c"NSUserDefaults".as_ptr()),
            sel(c"standardUserDefaults".as_ptr()),
        );
        // kCFStringEncodingUTF8
        let key = cfstr(
            core::ptr::null(),
            c"NSViewFixupNilFromMakeBackingLayer".as_ptr(),
            0x0800_0100,
        );
        let dict = send2(
            get_class(c"NSDictionary".as_ptr()),
            sel(c"dictionaryWithObject:forKey:".as_ptr()),
            *yes.cast::<*const c_void>(),
            key,
        );
        if !defaults.is_null() && !dict.is_null() {
            send1(defaults, sel(c"registerDefaults:".as_ptr()), dict);
        }
    }
}

// ---- dyld ----

/// Room below the guest's stack pointer for a call into guest code.
///
/// # Safety
///
/// `cpu` at a call.
unsafe fn br_stack_below(cpu: *const Cpu) -> u64 {
    // SAFETY: per the contract.
    unsafe { (arg(cpu, RSP) - 128) & !15 }
}

/// # Safety
///
/// `cpu` at a call.
unsafe fn br_caller(cpu: *const Cpu) -> u64 {
    // SAFETY: per the contract.
    ld(unsafe { arg(cpu, RSP) }, 8)
}

/// A copy of the guest path at `g`, `None` for null.
fn br_guest_path(g: u64) -> Option<CString> {
    if g == 0 {
        return None;
    }
    // SAFETY: a guest C string.
    let s = unsafe { cstr_bytes(g2h(g).cast()) };
    CString::new(&s[..s.len().min(4095)]).ok()
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_dlopen_at(vm: *mut Vm, cpu: *mut Cpu, caller: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let path = br_guest_path(arg(cpu, RDI));
        let p = path.as_deref().map_or(core::ptr::null(), CStr::as_ptr);
        let h = crate::dyld::dyld_native_dlopen(vm, p, arg(cpu, RSI) as i32, caller, br_stack_below(cpu));
        br_answer(vm, cpu, h)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_dlopen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_dlopen_at(vm, cpu, br_caller(cpu)) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_dlopen_from(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_dlopen_at(vm, cpu, arg(cpu, RDX)) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_dlopen_preflight(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let path = br_guest_path(arg(cpu, RDI));
        let p = path.as_deref().map_or(core::ptr::null(), CStr::as_ptr);
        let r = crate::dyld::dyld_native_dlopen_preflight(p, br_caller(cpu));
        br_answer(vm, cpu, r as u64)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_dlsym(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let name = arg(cpu, RSI);
        let p = if name != 0 {
            g2h(name).cast::<c_char>().cast_const()
        } else {
            core::ptr::null()
        };
        let r = crate::dyld::dyld_native_dlsym(arg(cpu, RDI), p, br_caller(cpu));
        br_answer(vm, cpu, r)
    }
}

/// A dyld query answered from its arguments.
macro_rules! answer_handlers {
    ($($name:ident($cpu:ident) => $value:expr;)+) => {$(
        /// # Safety
        ///
        /// The handlers' contract.
        unsafe fn $name(vm: *mut Vm, $cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe {
                let value: u64 = $value;
                br_answer(vm, $cpu, value)
            }
        }
    )+};
}

/// The header, slide and name of image `index`.
///
/// # Safety
///
/// None beyond the dyld lock it takes.
unsafe fn image_at(index: u64) -> (u64, u64, u64) {
    let (mut mh, mut slide, mut name) = (0, 0, 0);
    // SAFETY: locals.
    unsafe { crate::dyld::dyld_image_at(index as u32, &raw mut mh, &raw mut slide, &raw mut name) };
    (mh, slide, name)
}

/// The header and name of the image holding `addr`, and whether one does.
///
/// # Safety
///
/// As [`image_at`].
unsafe fn containing(addr: u64) -> (u64, u64, i32) {
    let (mut mh, mut name) = (0, 0);
    // SAFETY: locals.
    let found = unsafe { crate::dyld::dyld_image_containing(addr, &raw mut mh, &raw mut name) };
    (mh, name, found)
}

/// The `field`-th of the platform, minimum version and SDK of the image at `mh`.
///
/// # Safety
///
/// `mh` a header.
unsafe fn build_field(mh: u64, field: usize) -> u64 {
    let mut v = [0u32; 3];
    // SAFETY: locals.
    unsafe { crate::dyld::dyld_build_version(mh, &raw mut v[0], &raw mut v[1], &raw mut v[2]) };
    v[field].into()
}

fn main_mh() -> u64 {
    crate::dyld::MAIN_MH.load(Relaxed)
}

/// The platform of the main executable, macOS when it names none.
///
/// # Safety
///
/// None.
unsafe fn active_platform() -> u64 {
    // SAFETY: per the contract.
    let p = unsafe { build_field(main_mh(), 0) };
    // PLATFORM_MACOS
    if p != 0 { p } else { 1 }
}

answer_handlers! {
    br_dladdr(cpu) => crate::dyld::dyld_native_dladdr(arg(cpu, RDI), arg(cpu, RSI)) as u64;
    br_dyld_unwind_sections(cpu) => crate::dyld::dyld_unwind_sections(arg(cpu, RDI), arg(cpu, RSI)) as u64;
    br_dlclose(cpu) => u64::from(crate::dyld::dyld_native_dlclose(arg(cpu, RDI)) as u32);
    br_dlerror(_cpu) => crate::dyld::dyld_native_dlerror();
    br_dyld_image_count(_cpu) => crate::dyld::dyld_image_count() as u64;
    br_dyld_image_header(cpu) => image_at(arg(cpu, RDI)).0;
    br_dyld_image_name(cpu) => image_at(arg(cpu, RDI)).2;
    br_dyld_image_vmaddr_slide(cpu) => image_at(arg(cpu, RDI)).1;
    br_dyld_prog_image_header(_cpu) => main_mh();
    br_dyld_image_header_containing(cpu) => containing(arg(cpu, RDI)).0;
    br_dyld_image_path_containing(cpu) => containing(arg(cpu, RDI)).1;
    br_dyld_image_containing(cpu) => containing(arg(cpu, RDI)).2 as u64;
    br_dyld_program_sdk_version(_cpu) => build_field(main_mh(), 2);
    br_dyld_program_min_os_version(_cpu) => build_field(main_mh(), 1);
    br_dyld_sdk_version(cpu) => build_field(arg(cpu, RDI), 2);
    br_dyld_min_os_version(cpu) => build_field(arg(cpu, RDI), 1);
    br_dyld_active_platform(_cpu) => active_platform();
    br_dyld_program_sdk_at_least(cpu) => crate::dyld::dyld_version_at_least(main_mh(), arg(cpu, RDI), 1) as u64;
    br_dyld_program_minos_at_least(cpu) => crate::dyld::dyld_version_at_least(main_mh(), arg(cpu, RDI), 0) as u64;
    br_dyld_sdk_at_least(cpu) => crate::dyld::dyld_version_at_least(arg(cpu, RDI), arg(cpu, RSI), 1) as u64;
    br_dyld_minos_at_least(cpu) => crate::dyld::dyld_version_at_least(arg(cpu, RDI), arg(cpu, RSI), 0) as u64;
    br_dyld_is_memory_immutable(cpu) => crate::dyld::dyld_is_memory_immutable(arg(cpu, RDI), arg(cpu, RSI)) as u64;
    br_dyld_cache_some_image_overridden(_cpu) => 0;
    br_dyld_cache_contains_path(cpu) => {
        let path = br_guest_path(arg(cpu, RDI));
        crate::dyld::dyld_native_names_library(path.as_deref().map_or(core::ptr::null(), CStr::as_ptr)) as u64
    };
    // _get_cpu_capabilities, which libsystem_platform's x86_64 code answers from the 32-bit capability word of the
    // commpage at +0x20: the commpage ocerz gives the guest (mem.rs), whose bits describe the x86 processor ocerz
    // translates for, not the host's.  libcorecrypto picks its AES and SHA routines by it (cacheguest.rs).
    br_cpu_capabilities(_cpu) => ld(crate::mem::COMMPAGE_LO + 0x20, 4);
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_dyld_image_slide(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut slide = 0;
        crate::dyld::dyld_image_slide(arg(cpu, RDI), &raw mut slide);
        br_answer(vm, cpu, slide)
    }
}

/// _dyld_get_image_uuid answers the LC_UUID of the image whose header it is given, read from that header as dyld reads
/// it; host dyld has never heard of the images ocerz loads (D3DMetal asks for its own).
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_dyld_image_uuid(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (mh, out) = (arg(cpu, RDI), arg(cpu, RSI));
        let found = copy_image_uuid(mh, out);
        br_answer(vm, cpu, found.into())
    }
}

fn copy_image_uuid(mh: u64, out: u64) -> bool {
    let readable = |a| crate::mem::addr_readable(a) != 0;
    if mh == 0 || out == 0 || !readable(mh) || !readable(mh + 31) {
        return false;
    }
    let header = match ld(mh, 4) as u32 {
        0xfeed_facf => 32,
        0xfeed_face => 28,
        _ => return false,
    };
    let mut lc = mh + header;
    let ncmds = ld(mh + 16, 4);
    let mut room = ld(mh + 20, 4);
    for _ in 0..ncmds {
        if room < 8 || !readable(lc + 7) {
            break;
        }
        let (cmd, size) = (ld(lc, 4) as u32, ld(lc + 4, 4));
        if size < 8 || size > room {
            break;
        }
        if cmd == crate::macho::LC_UUID && size >= 24 {
            for b in 0..16 {
                ocerz_st(out + b, 1, ld(lc + 8 + b, 1));
            }
            return true;
        }
        lc += size;
        room -= size;
    }
    false
}

/// The handlers that register a guest function with the loader.
macro_rules! register_handlers {
    ($($name:ident => $f:path;)+) => {$(
        /// # Safety
        ///
        /// The handlers' contract.
        unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe {
                $f(vm, arg(cpu, RDI), br_stack_below(cpu));
                br_answer(vm, cpu, 0)
            }
        }
    )+};
}

register_handlers! {
    br_dyld_register_add_image => crate::dyld::dyld_native_add_image_func;
    br_objc_add_load_image_func => crate::dyld::dyld_native_objc_load_func;
    br_objc_add_load_image_func2 => crate::dyld::dyld_native_objc_load_func2;
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_dyld_register_remove_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        crate::dyld::dyld_native_remove_image_func(arg(cpu, RDI));
        br_answer(vm, cpu, 0)
    }
}

/// _dyld_get_shared_cache_range(&length): native mode gives the guest no shared cache of its own, so the answer is none,
/// an empty range at 0; the images of the x86_64 cache it may run as guest libraries (cacheguest.rs) are ordinary images
/// to it, whose sections its Swift runtime reads like any other's.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_dyld_shared_cache_range(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if arg(cpu, RDI) != 0 {
            ocerz_st(arg(cpu, RDI), 8, 0);
        }
        br_answer(vm, cpu, 0)
    }
}

/// _dyld_lookup_section_info(header, handle, kind) answers a 16-byte structure, the section's address and size, in RAX
/// and RDX; the handle is the one objc_addLoadImageFunc2's function was given, which ocerz makes the header.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_dyld_lookup_section_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut size = 0;
        let addr = crate::dyld::dyld_section_by_kind(arg(cpu, RDI), arg(cpu, RDX), &raw mut size);
        set(cpu, RDX, size);
        br_answer(vm, cpu, addr)
    }
}

/// _dyld_lazy_load(flag, mh) loads the library an image of the x86_64 cache links lazily and sets the pointers its record
/// lists (dyld.rs); for any other caller there is nothing to read the pointers' table with yet.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_dyld_lazy_load(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (flag, mh) = (arg(cpu, RDI), arg(cpu, RSI));
        if crate::dyld::dyld_native_lazy_load(vm, flag, mh, br_caller(cpu), br_stack_below(cpu)) == 0 {
            unimplemented(format_args!(
                "_dyld_lazy_load({}, {}): a library linked lazily by an image outside the x86_64 cache is not loaded \
                 yet",
                Hx(flag),
                Hx(mh)
            ));
        }
        br_answer(vm, cpu, 0)
    }
}

/// getsegbyname and getsectbyname answer from the main executable's own load commands (Feral's launcher reads its __TEXT
/// and __DATA segments); the result is a guest pointer into them, as dyld returns.
///
/// # Safety
///
/// `seg` and `sect` C strings.
unsafe fn br_main_segment_or_section(seg: *const c_char, sect: Option<*const c_char>) -> u64 {
    let mh = main_mh();
    if mh == 0 {
        return 0;
    }
    // as strncmp(name, want, 16) == 0
    let same = |name: &[u8], want: &[u8]| {
        let want = &want[..want.len().min(16)];
        name.starts_with(want) && (want.len() == 16 || name[want.len()] == 0)
    };
    // SAFETY: per the contract; the main image's header and load commands.
    unsafe {
        let seg = cstr_bytes(seg);
        let h = g2h(mh).cast::<u8>().cast_const();
        let word = |p: *const u8| p.cast::<u32>().read_unaligned();
        let mut lc = h.add(32);
        for _ in 0..word(h.add(16)) {
            let (cmd, size) = (word(lc), word(lc.add(4)));
            if cmd == crate::macho::LC_SEGMENT_64 && same(core::slice::from_raw_parts(lc.add(8), 16), seg) {
                let Some(sect) = sect else {
                    return mh + lc.offset_from(h) as u64;
                };
                let sect = cstr_bytes(sect);
                for j in 0..word(lc.add(64)) as usize {
                    let sc = lc.add(72 + 80 * j);
                    if same(core::slice::from_raw_parts(sc, 16), sect) {
                        return mh + sc.offset_from(h) as u64;
                    }
                }
            }
            if size < 8 {
                break;
            }
            lc = lc.add(size as usize);
        }
    }
    0
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_getsegbyname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let seg = arg(cpu, RDI);
        let r = if seg != 0 {
            br_main_segment_or_section(g2h(seg).cast(), None)
        } else {
            0
        };
        br_answer(vm, cpu, r)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_getsectbyname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (seg, sect) = (arg(cpu, RDI), arg(cpu, RSI));
        let r = if seg != 0 && sect != 0 {
            br_main_segment_or_section(g2h(seg).cast(), Some(g2h(sect).cast()))
        } else {
            0
        };
        br_answer(vm, cpu, r)
    }
}

/// The service's IOCFPlugInInterface is a table of arm64 functions, so it is refused as for a service with no plug-in:
/// kIOReturnUnsupported, and NULL in *theInterface.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_io_create_plugin_interface(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let out = arg(cpu, RCX);
        if out != 0 {
            ocerz_st(out, 8, 0);
        }
        br_answer(vm, cpu, 0xe000_02c7)
    }
}

// ---- exception ports and threads ----

#[derive(Clone, Copy)]
struct ExcPort {
    task: u32,
    mask: u32,
    port: u32,
    behavior: i32,
    flavor: i32,
    valid: bool,
}

static G_BR_EXC_PORTS: Mutex<[ExcPort; 8]> = Mutex::new(
    [ExcPort {
        task: 0,
        mask: 0,
        port: 0,
        behavior: 0,
        flavor: 0,
        valid: false,
    }; 8],
);

/// # Safety
///
/// The handlers' contract.
unsafe fn br_task_set_exception_ports(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (task, mask, port) = (arg(cpu, RDI) as u32, arg(cpu, RSI) as u32, arg(cpu, RDX) as u32);
        let (behavior, flavor) = (arg(cpu, RCX) as i32, arg(cpu, R8) as i32);
        ocerz_log!(
            "bridge: task_set_exception_ports task={} mask={:#x} port={} behavior={} flavor={} recorded, faults stay with translated code\n",
            task,
            mask,
            port,
            behavior,
            flavor
        );
        let mut ports = lock(&G_BR_EXC_PORTS);
        let slot = ports
            .iter()
            .rposition(|p| p.valid && p.task == task)
            .or_else(|| ports.iter().position(|p| !p.valid))
            .unwrap_or(0);
        ports[slot] = ExcPort {
            task,
            mask,
            port,
            behavior,
            flavor,
            valid: true,
        };
        drop(ports);
        br_answer(vm, cpu, 0)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_swap_exception_ports(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let count_at = ld(arg(cpu, RSP) + 8, 8);
        if count_at != 0 {
            ocerz_st(count_at, 4, 0);
        }
        br_task_set_exception_ports(vm, cpu)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_thread_suspend(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let port = arg(cpu, RDI) as u32;
        let kr = crate::vm::vm_thread_suspend_native(port);
        if env_set!(c"OCERZ_SUSPLOG") {
            diag!(
                "ocerz: SUSPLOG[{}] suspend port={port:#x} answer={kr}\n",
                libc::getpid()
            );
        }
        br_answer(vm, cpu, u64::from(kr as u32))
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_thread_resume(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let port = arg(cpu, RDI) as u32;
        let kr = crate::vm::vm_thread_resume_native(port);
        if env_set!(c"OCERZ_SUSPLOG") {
            diag!("ocerz: SUSPLOG[{}] resume port={port:#x} answer={kr}\n", libc::getpid());
        }
        br_answer(vm, cpu, u64::from(kr as u32))
    }
}

/// The x86 debug-register flavors: 32-bit, 64-bit, and the one that carries a {flavor, count} header ahead of either.
/// Translated code has no hardware breakpoints, so every guest thread's debug registers are zero; Wine's macOS wineserver
/// asks for them on every context request with debug registers, for threads of other processes too, and checks the
/// header.
const BR_X86_DEBUG_STATE32: u32 = 10;
const BR_X86_DEBUG_STATE64: u32 = 11;
const BR_X86_DEBUG_STATE: u32 = 12;
const KERN_SUCCESS: u64 = 0;
const KERN_INVALID_ARGUMENT: u64 = 4;
const KERN_FAILURE: u64 = 5;

fn br_debug_state_count(flavor: u32) -> u64 {
    match flavor {
        BR_X86_DEBUG_STATE32 => 8,
        BR_X86_DEBUG_STATE64 => 16,
        BR_X86_DEBUG_STATE => 18,
        _ => 0,
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_debug_state_get(vm: *mut Vm, cpu: *mut Cpu, flavor: u32, state: u64, countp: u64) -> i32 {
    let need = br_debug_state_count(flavor);
    // SAFETY: per the contract.
    unsafe {
        if state == 0 || countp == 0 || (ld(countp, 4) as u32) < need as u32 {
            return br_answer(vm, cpu, KERN_INVALID_ARGUMENT);
        }
        for k in 0..need {
            ocerz_st(state + 4 * k, 4, 0);
        }
        if flavor == BR_X86_DEBUG_STATE {
            ocerz_st(state, 4, BR_X86_DEBUG_STATE64.into());
            ocerz_st(state + 4, 4, 16);
        }
        ocerz_st(countp, 4, need);
        br_answer(vm, cpu, KERN_SUCCESS)
    }
}

/// Setting them is accepted while every register stays zero, which is what a context restore or a debugger clearing its
/// breakpoints writes; a breakpoint ocerz cannot raise is refused rather than dropped.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_thread_set_state(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let flavor = arg(cpu, RSI) as u32;
        let state = arg(cpu, RDX);
        let count = u64::from(arg(cpu, RCX) as u32);
        let need = br_debug_state_count(flavor);
        if need == 0 {
            unimplemented(format_args!(
                "_thread_set_state takes flavor {flavor}, which has no x86 register mapping here"
            ));
        }
        if state == 0 || count < need {
            return br_answer(vm, cpu, KERN_INVALID_ARGUMENT);
        }
        let first = if flavor == BR_X86_DEBUG_STATE { 2 } else { 0 };
        if (first..need).any(|k| ld(state + 4 * k, 4) != 0) {
            return br_answer(vm, cpu, KERN_INVALID_ARGUMENT);
        }
        br_answer(vm, cpu, KERN_SUCCESS)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_thread_get_state(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let port = arg(cpu, RDI) as u32;
        let flavor = arg(cpu, RSI) as u32;
        let state = arg(cpu, RDX);
        let countp = arg(cpu, RCX);
        if br_debug_state_count(flavor) != 0 {
            return br_debug_state_get(vm, cpu, flavor, state, countp);
        }
        // x86_FLOAT_STATE64: Mono asks for it beside the registers when it suspends a thread for its GC, which scans only
        // the integer registers.  A suspended thread's xmm live in pinned host registers with no accessor here, so the
        // answer is the default x87 and SSE state: control 0x37f, MXCSR 0x1f80, the rest zero.  A caller that restored a
        // thread's FP state from it would lose its xmm; none has been seen.
        if flavor == 5 {
            if state == 0 || countp == 0 || (ld(countp, 4) as u32) < 131 {
                return br_answer(vm, cpu, KERN_INVALID_ARGUMENT);
            }
            for k in (0..524).step_by(4) {
                ocerz_st(state + k, 4, 0);
            }
            ocerz_st(state + 8, 2, 0x37f);
            ocerz_st(state + 32, 4, 0x1f80);
            ocerz_st(state + 36, 4, 0xffbf);
            ocerz_st(countp, 4, 131);
            return br_answer(vm, cpu, KERN_SUCCESS);
        }
        if flavor != 4 {
            unimplemented(format_args!(
                "_thread_get_state takes flavor {flavor}, which has no x86 register mapping here"
            ));
        }
        if state == 0 || countp == 0 {
            return br_answer(vm, cpu, KERN_FAILURE);
        }
        let mut g = [0u64; 16];
        let (mut rip, mut rfl) = (0, 0);
        if crate::vm::vm_thread_regs(port, g.as_mut_ptr(), &raw mut rip, &raw mut rfl) < 0 {
            return br_answer(vm, cpu, KERN_INVALID_ARGUMENT);
        }
        if (ld(countp, 4) as u32) < 42 {
            return br_answer(vm, cpu, KERN_INVALID_ARGUMENT);
        }
        let r = |i: u32| g[i as usize];
        let s = [
            r(RAX),
            r(RBX),
            r(RCX),
            r(RDX),
            r(RDI),
            r(RSI),
            r(RBP),
            r(RSP),
            g[8],
            g[9],
            g[10],
            g[11],
            g[12],
            g[13],
            g[14],
            g[15],
            rip,
            rfl | FLAG_FIXED1,
            0x2b,
            0,
            0,
        ];
        for (k, &v) in s.iter().enumerate() {
            ocerz_st(state + 8 * k as u64, 8, v);
        }
        ocerz_st(countp, 4, 42);
        br_answer(vm, cpu, KERN_SUCCESS)
    }
}

// ---- variadic functions ----

/// The crossing of a function whose variadic arguments go on the host's stack: the named arguments from `named`, then
/// `slots`.
///
/// # Safety
///
/// `func` a function of that shape, `call` filled from `named`, `cpu` at the call.
unsafe fn call_variadic(
    vm: *mut Vm,
    cpu: *mut Cpu,
    lib: &CStr,
    name: &CStr,
    notation: &CStr,
    named: &AbiSig,
    func: *mut c_void,
    call: &mut AbiCall,
    slots: &[u64],
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        raised(lib, name, notation, func, || {
            ocerz_abi_call_native(
                func,
                call.x.as_ptr(),
                call.v.as_ptr(),
                slots.as_ptr(),
                8 * slots.len() as u64,
                core::ptr::null_mut(),
                call.rx.as_mut_ptr(),
                call.rv.as_mut_ptr(),
            );
        });
        crate::abi::abi_write_result(named, cpu, call);
        br_settle(vm, cpu)
    }
}

/// The named arguments of a variadic call, and the cursor past them.
struct Named {
    sig: Box<AbiSig>,
    call: Box<AbiCall>,
    va: AbiVaList,
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn read_named(notation: &CStr, cpu: *const Cpu) -> Option<Named> {
    let mut n = Named {
        sig: Box::default(),
        call: Box::default(),
        va: AbiVaList::default(),
    };
    // SAFETY: per the contract.
    unsafe {
        let ok = crate::abi::abi_parse(notation.as_ptr(), &raw mut *n.sig) == OK
            && crate::abi::abi_read_guest(&raw const *n.sig, cpu, &raw mut *n.call) == OK
            && crate::abi::abi_va_start(&raw const *n.sig, cpu, &raw mut n.va) == OK;
        ok.then_some(n)
    }
}

/// The next variadic argument of class `cls`, 0 when there is none.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn va_next(va: &mut AbiVaList, cpu: *const Cpu, cls: u8) -> u64 {
    let mut w = 0;
    // SAFETY: per the contract.
    unsafe { crate::abi::abi_va_arg(va, cpu, cls as c_char, &raw mut w) };
    w
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_cf_calendar(vm: *mut Vm, cpu: *mut Cpu, which: usize, comp: u8) -> i32 {
    const CALLS: [(&CStr, &CStr); 4] = [
        (c"CFCalendarComposeAbsoluteTime", c"B(ppp)"),
        (c"CFCalendarDecomposeAbsoluteTime", c"B(pdp)"),
        (c"CFCalendarAddComponents", c"B(ppLp)"),
        (c"CFCalendarGetComponentDifference", c"B(pddLp)"),
    ];
    static CACHE: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
    let (name, notation) = CALLS[which];
    // SAFETY: per the contract.
    unsafe {
        let f = need_symbol(&CACHE[which], BRIDGE_COREFOUNDATION, name);
        let Some(mut n) = read_named(notation, cpu).filter(|n| n.call.nx >= 1) else {
            return br_answer(vm, cpu, 0);
        };
        let desc = n.call.x[n.call.nx as usize - 1] as *const c_char;
        let len = cstr_bytes(desc).len();
        let mut slots = [0u64; 32];
        if len > slots.len() {
            unimplemented(format_args!(
                "_{} was given {len} components, more than ocerz carries",
                name.to_string_lossy()
            ));
        }
        for slot in &mut slots[..len] {
            let w = va_next(&mut n.va, cpu, comp);
            *slot = if comp == b'p' {
                opt(w) as u64
            } else {
                i64::from(w as i32) as u64
            };
        }
        call_variadic(
            vm,
            cpu,
            BRIDGE_COREFOUNDATION,
            name,
            notation,
            &n.sig,
            f,
            &mut n.call,
            &slots[..len],
        )
    }
}

kind_handlers!(br_cf_calendar_at: br_cf_calendar_compose = 0, br_cf_calendar_decompose = 1, br_cf_calendar_add = 2,
    br_cf_calendar_difference = 3);

/// # Safety
///
/// The handlers' contract.
unsafe fn br_cf_calendar_at(vm: *mut Vm, cpu: *mut Cpu, which: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe { br_cf_calendar(vm, cpu, which, b"ipip"[which]) }
}

/// What an op of a variadic setter takes: the classes of its arguments (`c` a function that crosses as a native
/// trampoline) and that function's prototype; `None` for an op that does not cross.
type OpArgs = Option<(&'static str, Option<&'static CStr>)>;

/// sqlite3_config takes the arguments its op names, as sqlite3.h lists them: none, integers, 64-bit integers, pointers,
/// or a log callback and its context.  Each op's classes are read from the guest in order and handed to the host on
/// arm64's stack, where its variadic arguments go.  The ops that install a table of functions, the allocator, mutex and
/// page-cache methods, are refused by name.
fn br_sqlite_config_args(op: i32) -> OpArgs {
    Some(match op {
        1 | 2 | 3 | 14 | 15 => ("", None),
        6..=8 => ("pii", None),
        9 | 17 | 20 | 23 | 26 | 27 | 28 => ("i", None),
        13 => ("ii", None),
        16 => ("cp", Some(c"v(pip)")),
        21 => ("cp", Some(c"v(pppi)")),
        22 => ("ll", None),
        24 | 30 => ("p", None),
        25 => ("u", None),
        29 => ("l", None),
        4 | 5 | 10 | 11 | 18 | 19 => return None,
        _ => ("", None),
    })
}

fn br_sqlite_db_config_args(op: i32) -> OpArgs {
    Some(match op {
        1000 => ("p", None),
        1001 => ("pii", None),
        1002..=1023 => ("ip", None),
        _ => ("", None),
    })
}

/// libcurl's setters take one argument after the option, and the option's number says its type by the range it is in
/// (curl.h, CURLOPTTYPE_*): a long below 10000; an object, string, list or callback-data pointer below 20000; a function
/// below 30000; a curl_off_t below 40000; a struct curl_blob pointer below 50000.  A function crosses as a native
/// trampoline with the prototype curl.h gives that option's callback; an option whose callback is not listed here is
/// refused.  curl_easy_getinfo's one argument is always a pointer to the answer.  Hearts of Iron IV's libPDXSDK.dylib
/// sets up its transfers with them.
fn br_curl_easy_callback(op: i32) -> Option<&'static CStr> {
    Some(match op {
        20011 | 20012 | 20079 | 20196 => c"L(pLLp)", // WRITE, READ, HEADER, INTERLEAVE: curl_write_callback
        20056 => c"i(pdddd)",                        // PROGRESS
        20094 => c"i(pipLp)",                        // DEBUG
        20108 => c"i(ppp)",                          // SSL_CTX
        20130 => c"i(pip)",                          // IOCTL
        20148 => c"i(pii)",                          // SOCKOPT
        20163 => c"i(pip)",                          // OPENSOCKET
        20167 => c"i(pli)",                          // SEEK
        20184 => c"i(pppip)",                        // SSH_KEY
        20198 => c"l(ppi)",                          // CHUNK_BGN
        20199 => c"l(p)",                            // CHUNK_END
        20200 => c"i(ppp)",                          // FNMATCH
        20208 => c"i(pi)",                           // CLOSESOCKET
        20219 => c"i(pllll)",                        // XFERINFO
        20272 => c"i(ppp)",                          // RESOLVER_START
        20283 => c"i(pp)",                           // TRAILER
        20301 => c"i(ppp)",                          // HSTSREAD
        20303 => c"i(pppp)",                         // HSTSWRITE
        20312 => c"i(pppii)",                        // PREREQ
        20316 => c"i(pipL)",                         // SSH_HOSTKEY
        _ => return None,
    })
}

fn br_curl_multi_callback(op: i32) -> Option<&'static CStr> {
    Some(match op {
        20001 => c"i(piipp)", // SOCKETFUNCTION
        20004 => c"i(plp)",   // TIMERFUNCTION
        20014 => c"i(ppLpp)", // PUSHFUNCTION
        _ => return None,
    })
}

fn br_curl_by_range(op: i32, callback_of: fn(i32) -> Option<&'static CStr>) -> OpArgs {
    match op {
        ..0 => None,
        0..10000 | 30000..40000 => Some(("l", None)),
        10000..20000 | 40000..50000 => Some(("p", None)),
        20000..30000 => callback_of(op).map(|c| ("c", Some(c))),
        _ => None,
    }
}

fn br_curl_easy_args(op: i32) -> OpArgs {
    br_curl_by_range(op, br_curl_easy_callback)
}

fn br_curl_multi_args(op: i32) -> OpArgs {
    br_curl_by_range(op, br_curl_multi_callback)
}

fn br_curl_getinfo_args(_op: i32) -> OpArgs {
    Some(("p", None))
}

/// CURLSHOPT_SHARE and _UNSHARE take a curl_lock_data, _LOCKFUNC and _UNLOCKFUNC the lock functions, _USERDATA a
/// pointer.
fn br_curl_share_args(op: i32) -> OpArgs {
    Some(match op {
        1 | 2 => ("i", None),
        3 => ("c", Some(c"v(piip)")),
        4 => ("c", Some(c"v(pip)")),
        5 => ("p", None),
        _ => return None,
    })
}

/// A variadic function whose named argument `op_index` says what follows it, by `args_of`; an op it answers `None` for
/// is refused with what `refused` says.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_op_variadic(
    vm: *mut Vm,
    cpu: *mut Cpu,
    cache: &AtomicUsize,
    lib: &CStr,
    name: &CStr,
    notation: &CStr,
    op_index: usize,
    args_of: fn(i32) -> OpArgs,
    refused: &str,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let f = need_symbol(cache, lib, name);
        let Some(mut n) = read_named(notation, cpu) else {
            return br_answer(vm, cpu, 1);
        };
        let shown = name.to_string_lossy();
        let op = n.call.x[op_index] as i32;
        let Some((classes, callback)) = args_of(op) else {
            unimplemented(format_args!(
                "{} _{shown} op {op} {refused}, which does not cross",
                lib.to_string_lossy()
            ));
        };
        let mut slots = [0u64; 4];
        let mut used = 0;
        for c in classes.bytes() {
            let mut w = va_next(&mut n.va, cpu, if c == b'c' { b'p' } else { c });
            if let (b'c', Some(callback)) = (c, callback)
                && w != 0
                && crate::abi::abi_callback_convert(w, callback.as_ptr(), &raw mut w) != OK
            {
                unimplemented(format_args!("_{shown} op {op} could not bind guest function {}", Hx(w)));
            }
            slots[used] = match c {
                b'p' | b'c' => opt(w) as u64,
                b'i' => i64::from(w as i32) as u64,
                b'u' => u64::from(w as u32),
                _ => w,
            };
            used += 1;
        }
        call_variadic(vm, cpu, lib, name, notation, &n.sig, f, &mut n.call, &slots[..used])
    }
}

macro_rules! op_handlers {
    ($($fname:ident: $lib:expr, $name:literal, $notation:literal, $op:literal, $args:path, $refused:literal;)+) => {$(
        /// # Safety
        ///
        /// The handlers' contract.
        unsafe fn $fname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            static CACHE: AtomicUsize = AtomicUsize::new(0);
            // SAFETY: per the contract.
            unsafe { br_op_variadic(vm, cpu, &CACHE, $lib, $name, $notation, $op, $args, $refused) }
        }
    )+};
}

const NOT_KNOWN: &str = "";

op_handlers! {
    br_sqlite3_config: BR_SQLITE, c"sqlite3_config", c"i(i)", 0, br_sqlite_config_args, "installs a table of functions";
    br_sqlite3_db_config: BR_SQLITE, c"sqlite3_db_config", c"i(pi)", 1, br_sqlite_db_config_args,
        "installs a table of functions";
    br_curl_easy_setopt: BR_CURL, c"curl_easy_setopt", c"i(pi)", 1, br_curl_easy_args,
        "is not an option this bridge knows the argument of";
    br_curl_easy_getinfo: BR_CURL, c"curl_easy_getinfo", c"i(pi)", 1, br_curl_getinfo_args, "";
    br_curl_multi_setopt: BR_CURL, c"curl_multi_setopt", c"i(pi)", 1, br_curl_multi_args,
        "is not an option this bridge knows the argument of";
    br_curl_share_setopt: BR_CURL, c"curl_share_setopt", c"i(pi)", 1, br_curl_share_args,
        "is not an option this bridge knows the argument of";
}

// ---- structures of callbacks ----

/// Binds the guest functions among `words` of the structure at `at`, those `notations` name, into `out`.
///
/// # Safety
///
/// `at` a structure of that many words.
unsafe fn bind_words(name: &CStr, at: u64, notations: &[Option<&CStr>], out: &mut [u64]) {
    for (w, notation) in notations.iter().enumerate() {
        let mut v = ld(at + 8 * w as u64, 8);
        if let Some(notation) = notation {
            // SAFETY: a C string and a local.
            if v != 0
                && crate::abi::abi_is_guest_code(v) != 0
                // SAFETY: a NUL-terminated notation and a live variable.
                && unsafe { crate::abi::abi_callback_convert(v, notation.as_ptr(), &raw mut v) } != OK
            {
                unimplemented(format_args!(
                    "_{} could not bind guest function {} in word {w} of its callbacks",
                    name.to_string_lossy(),
                    Hx(ld(at + 8 * w as u64, 8))
                ));
            }
        }
        out[w] = v;
    }
}

/// Crosses `func` under `notation` as it stands.
///
/// # Safety
///
/// The handlers' contract; `func` a function of `notation`.
unsafe fn br_perform(vm: *mut Vm, cpu: *mut Cpu, lib: &CStr, name: &CStr, notation: &CStr, func: *mut c_void) -> i32 {
    let mut sig: Box<AbiSig> = Box::default();
    // SAFETY: per the contract.
    unsafe {
        if crate::abi::abi_parse(notation.as_ptr(), &raw mut *sig) != OK {
            unimplemented(format_args!(
                "_{} has a notation ocerz cannot parse",
                name.to_string_lossy()
            ));
        }
        let rc = raised(lib, name, notation, func, || {
            crate::abi::abi_perform(&raw const *sig, func, cpu)
        });
        if rc != STEP_OK as i32 {
            return rc;
        }
        br_settle(vm, cpu)
    }
}

/// A constructor whose callback structure no shape can describe, having no version word or arriving where no struct
/// record looks: a copy of the guest's structure on this stack, each function word bound to a callback, goes to the host
/// in its place, which the constructor copies in turn.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_struct_cross(
    vm: *mut Vm,
    cpu: *mut Cpu,
    lib: &CStr,
    cache: &AtomicUsize,
    name: &CStr,
    notation: &CStr,
    reg: u32,
    words: &[Option<&CStr>],
) -> i32 {
    // SAFETY: per the contract; the copy outlives the call.
    unsafe {
        let f = need_symbol(cache, lib, name);
        let mut copy = [0u64; 8];
        let at = arg(cpu, reg);
        if at != 0 {
            bind_words(name, at, words, &mut copy);
            set(cpu, reg, gaddr(copy.as_ptr().cast()));
        }
        br_perform(vm, cpu, lib, name, notation, f)
    }
}

macro_rules! struct_handlers {
    ($($fname:ident: $lib:expr, $name:literal, $notation:literal, $reg:expr, $words:expr;)+) => {$(
        /// # Safety
        ///
        /// The handlers' contract.
        unsafe fn $fname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            static CACHE: AtomicUsize = AtomicUsize::new(0);
            // SAFETY: per the contract.
            unsafe { br_struct_cross(vm, cpu, $lib, &CACHE, $name, $notation, $reg, &$words) }
        }
    )+};
}

struct_handlers! {
    br_cg_data_consumer_create: BR_COREGRAPHICS, c"CGDataConsumerCreate", c"p(pp)", RSI,
        [Some(c"L(ppL)"), Some(c"v(p)")];
    br_cg_pattern_create: BR_COREGRAPHICS, c"CGPatternCreate", c"p(p{{dd}{dd}}{dddddd}ddiBp)", RCX,
        [None, Some(c"v(pp)"), Some(c"v(p)")];
    br_vt_decompression_session_create: BR_VIDEO_TOOLBOX, c"VTDecompressionSessionCreate", c"i(pppppp)", R8,
        [Some(c"v(ppiup{liul}{liul})"), None];
}

// NSCreateMapTable and NSCreateHashTable take their callback structures by value, which System V passes in memory above
// the return address and Apple's arm64 as a pointer to a copy, so the compiler makes the host's call from copies of the
// guest's words, each guest function bound to a callback as br_struct_cross binds one.  A word that is host code already,
// read out of Foundation's NSObjectMapKeyCallBacks and the like, goes as it is, and so does a map key's notAKeyMarker,
// which is data.  VLC's interface creates its tables this way.

#[repr(C)]
#[derive(Clone, Copy)]
struct MapKeyCallBacks([u64; 6]);

#[repr(C)]
#[derive(Clone, Copy)]
struct MapValueCallBacks([u64; 3]);

#[repr(C)]
#[derive(Clone, Copy)]
struct HashCallBacks([u64; 5]);

const BR_MAP_KEY_WORDS: [Option<&CStr>; 6] = [
    Some(c"L(pp)"),
    Some(c"b(ppp)"),
    Some(c"v(pp)"),
    Some(c"v(pp)"),
    Some(c"p(pp)"),
    None,
];
const BR_MAP_VALUE_WORDS: [Option<&CStr>; 3] = [Some(c"v(pp)"), Some(c"v(pp)"), Some(c"p(pp)")];
const BR_HASH_WORDS: [Option<&CStr>; 5] = [
    Some(c"L(pp)"),
    Some(c"b(ppp)"),
    Some(c"v(pp)"),
    Some(c"v(pp)"),
    Some(c"p(pp)"),
];

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ns_create_map_table_at(vm: *mut Vm, cpu: *mut Cpu, zoned: usize) -> i32 {
    static CACHE: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
    let name = [c"NSCreateMapTable", c"NSCreateMapTableWithZone"][zoned];
    // SAFETY: per the contract; the functions have these types.
    unsafe {
        let f = need_symbol(&CACHE[zoned], BR_FOUNDATION, name);
        let mut k = MapKeyCallBacks([0; 6]);
        let mut v = MapValueCallBacks([0; 3]);
        let sp = arg(cpu, RSP);
        bind_words(name, sp + 8, &BR_MAP_KEY_WORDS, &mut k.0);
        bind_words(
            name,
            sp + 8 + size_of::<MapKeyCallBacks>() as u64,
            &BR_MAP_VALUE_WORDS,
            &mut v.0,
        );
        let (capacity, zone) = (arg(cpu, RDI), arg(cpu, RSI));
        let t = raised(BR_FOUNDATION, name, c"p({LbvvpP}{vvp}Lp)", f, || {
            if zoned != 0 {
                type F = unsafe extern "C" fn(MapKeyCallBacks, MapValueCallBacks, u64, *mut c_void) -> *mut c_void;
                host_fn::<F>(f)(k, v, capacity, opt(zone))
            } else {
                type F = unsafe extern "C" fn(MapKeyCallBacks, MapValueCallBacks, u64) -> *mut c_void;
                host_fn::<F>(f)(k, v, capacity)
            }
        });
        br_answer(vm, cpu, gaddr(t))
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ns_create_hash_table_at(vm: *mut Vm, cpu: *mut Cpu, zoned: usize) -> i32 {
    static CACHE: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
    let name = [c"NSCreateHashTable", c"NSCreateHashTableWithZone"][zoned];
    // SAFETY: per the contract; the functions have these types.
    unsafe {
        let f = need_symbol(&CACHE[zoned], BR_FOUNDATION, name);
        let mut c = HashCallBacks([0; 5]);
        bind_words(name, arg(cpu, RSP) + 8, &BR_HASH_WORDS, &mut c.0);
        let (capacity, zone) = (arg(cpu, RDI), arg(cpu, RSI));
        let t = raised(BR_FOUNDATION, name, c"p({Lbvvp}Lp)", f, || {
            if zoned != 0 {
                type F = unsafe extern "C" fn(HashCallBacks, u64, *mut c_void) -> *mut c_void;
                host_fn::<F>(f)(c, capacity, opt(zone))
            } else {
                type F = unsafe extern "C" fn(HashCallBacks, u64) -> *mut c_void;
                host_fn::<F>(f)(c, capacity)
            }
        });
        br_answer(vm, cpu, gaddr(t))
    }
}

kind_handlers!(br_ns_create_map_table_at: br_ns_create_map_table = 0, br_ns_create_map_table_with_zone = 1);
kind_handlers!(br_ns_create_hash_table_at: br_ns_create_hash_table = 0, br_ns_create_hash_table_with_zone = 1);

/// CoreMedia's CMBlockBufferCustomBlockSource is under pack(4) on both architectures: a 32-bit version, then
/// AllocateBlock at offset 4 and FreeBlock at 12, so its function pointers are at no word boundary a shape names.  The
/// copy keeps that layout and binds the two by offset.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_block_source_cross(
    vm: *mut Vm,
    cpu: *mut Cpu,
    cache: &AtomicUsize,
    name: &CStr,
    notation: &CStr,
    reg: u32,
) -> i32 {
    const BYTES: usize = 28;
    // SAFETY: per the contract; the copy outlives the call.
    unsafe {
        let f = need_symbol(cache, BR_COREMEDIA, name);
        let mut copy = [0u64; 4];
        let at = arg(cpu, reg);
        if at != 0 {
            let bytes = core::slice::from_raw_parts_mut(copy.as_mut_ptr().cast::<u8>(), 32);
            core::ptr::copy_nonoverlapping(g2h(at).cast::<u8>(), bytes.as_mut_ptr(), BYTES);
            for (off, field) in [(4, c"p(pL)"), (12, c"v(ppL)")] {
                let mut w = [0; 8];
                w.copy_from_slice(&bytes[off..off + 8]);
                let mut v = u64::from_le_bytes(w);
                if v != 0
                    && crate::abi::abi_is_guest_code(v) != 0
                    && crate::abi::abi_callback_convert(v, field.as_ptr(), &raw mut v) != OK
                {
                    unimplemented(format_args!(
                        "_{} could not bind a guest function of its custom block source",
                        name.to_string_lossy()
                    ));
                }
                bytes[off..off + 8].copy_from_slice(&v.to_le_bytes());
            }
            set(cpu, reg, gaddr(copy.as_ptr().cast()));
        }
        br_perform(vm, cpu, BR_COREMEDIA, name, notation, f)
    }
}

macro_rules! block_source_handlers {
    ($($fname:ident: $name:literal, $notation:literal, $reg:expr;)+) => {$(
        /// # Safety
        ///
        /// The handlers' contract.
        unsafe fn $fname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            static CACHE: AtomicUsize = AtomicUsize::new(0);
            // SAFETY: per the contract.
            unsafe { br_block_source_cross(vm, cpu, &CACHE, $name, $notation, $reg) }
        }
    )+};
}

block_source_handlers! {
    br_cm_block_buffer_create_with_memory_block: c"CMBlockBufferCreateWithMemoryBlock", c"i(ppLppLLup)", R8;
    br_cm_block_buffer_append_memory_block: c"CMBlockBufferAppendMemoryBlock", c"i(ppLppLLu)", R8;
    br_cm_block_buffer_create_contiguous: c"CMBlockBufferCreateContiguous", c"i(ppppLLup)", RCX;
}

// ---- audio units ----

const BR_AU_SET_RENDER_CALLBACK: u32 = 23;
const BR_AU_HOST_CALLBACKS: u32 = 27;
const BR_AU_MIDI_OUTPUT_CALLBACK: u32 = 48;
const BR_AU_INPUT_SAMPLES_IN_OUTPUT: u32 = 49;
const BR_AU_SET_INPUT_CALLBACK: u32 = 2005;
const BR_AU_INSTANCE_SLOTS: usize = 128;
const BR_AU_COMPONENT_SLOTS: usize = 32;
const BR_AU_INTERFACE_SLOTS: usize = 64;

#[derive(Clone, Copy)]
struct AuInstance {
    used: bool,
    instance: usize,
    this: usize,
    sequence: u64,
}

#[derive(Clone, Copy)]
struct AuComponent {
    used: bool,
    desc: [u32; 5],
    factory: usize,
}

#[derive(Clone, Copy)]
struct AuInterface {
    used: bool,
    converted: bool,
    component: usize,
    instances: i32,
    /// Handed out by the factory and not yet opened.
    pending: i32,
    this: usize,
    open: usize,
    close: usize,
    lookup: usize,
    guest_open: u64,
    guest_close: u64,
    guest_lookup: u64,
}

const NO_INSTANCE: AuInstance = AuInstance {
    used: false,
    instance: 0,
    this: 0,
    sequence: 0,
};
const NO_COMPONENT: AuComponent = AuComponent {
    used: false,
    desc: [0; 5],
    factory: 0,
};
const NO_INTERFACE: AuInterface = AuInterface {
    used: false,
    converted: false,
    component: 0,
    instances: 0,
    pending: 0,
    this: 0,
    open: 0,
    close: 0,
    lookup: 0,
    guest_open: 0,
    guest_close: 0,
    guest_lookup: 0,
};

struct AudioUnits {
    instances: [AuInstance; BR_AU_INSTANCE_SLOTS],
    sequence: u64,
    components: [AuComponent; BR_AU_COMPONENT_SLOTS],
    interfaces: [AuInterface; BR_AU_INTERFACE_SLOTS],
}

static G_BR_AU: Mutex<AudioUnits> = Mutex::new(AudioUnits {
    instances: [NO_INSTANCE; BR_AU_INSTANCE_SLOTS],
    sequence: 0,
    components: [NO_COMPONENT; BR_AU_COMPONENT_SLOTS],
    interfaces: [NO_INTERFACE; BR_AU_INTERFACE_SLOTS],
});

impl AudioUnits {
    fn add_instance(&mut self, host: usize, this: usize) {
        if host == 0 {
            return;
        }
        let k = self
            .instances
            .iter()
            .position(|i| i.used && i.instance == host)
            .or_else(|| self.instances.iter().position(|i| !i.used));
        if let Some(k) = k {
            self.sequence += 1;
            self.instances[k] = AuInstance {
                used: true,
                instance: host,
                this,
                sequence: self.sequence,
            };
        }
    }

    fn remove_instance(&mut self, host: usize) {
        for i in self.instances.iter_mut().filter(|i| i.used && i.instance == host) {
            *i = NO_INSTANCE;
        }
    }

    fn remove_latest_instance(&mut self, this: usize) {
        let latest = self
            .instances
            .iter_mut()
            .filter(|i| i.used && i.this == this)
            .max_by_key(|i| i.sequence);
        if let Some(i) = latest {
            *i = NO_INSTANCE;
        }
    }

    fn interface_of(&self, this: usize) -> Option<usize> {
        self.interfaces.iter().position(|i| i.used && i.this == this)
    }

    /// Releases slot `k`, the plugin's functions put back.  Only while the interface is known to be alive.
    ///
    /// # Safety
    ///
    /// The slot's interface is alive.
    unsafe fn release(&mut self, k: usize) {
        let iface = self.interfaces[k];
        // SAFETY: per the contract.
        unsafe {
            if iface.this != 0 && au_interface_ours(k, iface.this as *const u64) {
                let words = iface.this as *mut u64;
                *words = iface.guest_open;
                *words.add(1) = iface.guest_close;
                *words.add(2) = iface.guest_lookup;
            }
        }
        self.interfaces[k] = NO_INTERFACE;
    }
}

fn au_open_address() -> u64 {
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32 = br_au_open;
    f as usize as u64
}

fn au_close_address() -> u64 {
    let f: unsafe extern "C" fn(*mut c_void) -> i32 = br_au_close;
    f as usize as u64
}

/// The words of an interface still hold what slot `k` wrote there.
///
/// # Safety
///
/// `words` an interface of three words.
unsafe fn au_interface_ours(k: usize, words: *const u64) -> bool {
    // SAFETY: per the contract.
    unsafe {
        *words == au_open_address()
            && *words.add(1) == au_close_address()
            && *words.add(2) == BR_AU_LOOKUPS[k] as usize as u64
    }
}

/// The native code for guest function `guest_fn` under `notation`, null when there is none.
fn br_au_callback(guest_fn: u64, notation: &CStr) -> *mut c_void {
    if guest_fn == 0 {
        return core::ptr::null_mut();
    }
    let mut slot = 0;
    // SAFETY: a C string and a local.
    if unsafe { crate::abi::abi_callback_convert(guest_fn, notation.as_ptr(), &raw mut slot) } != OK || slot == 0 {
        diag!(
            "ocerz: bridge: AudioComponentRegister: no callback slot is left for {}\n",
            notation.to_string_lossy()
        );
        return core::ptr::null_mut();
    }
    g2h(slot).cast()
}

fn br_au_method_sig(selector: i16) -> Option<&'static CStr> {
    Some(match selector {
        1 | 2 => c"i(p)",
        3 | 4 => c"i(puuupp)",
        5 => c"i(puuupu)",
        6 => c"i(puuup)",
        7 => c"i(puuufu)",
        9 => c"i(puu)",
        14 => c"i(pppuup)",
        20 => c"i(pppup)",
        _ => return None,
    })
}

unsafe extern "C" fn br_au_iface_lookup<const N: usize>(selector: i16) -> *mut c_void {
    let lookup = {
        let au = lock(&G_BR_AU);
        if au.interfaces[N].used {
            au.interfaces[N].lookup
        } else {
            0
        }
    };
    if lookup == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: the plugin's lookup, bound as `p(h)`.
    let returned = unsafe { host_fn::<unsafe extern "C" fn(i16) -> *mut c_void>(lookup as *mut c_void)(selector) };
    let guest_fn = gaddr(returned);
    match br_au_method_sig(selector) {
        Some(sig) if guest_fn != 0 => br_au_callback(guest_fn, sig),
        _ => core::ptr::null_mut(),
    }
}

macro_rules! au_lookups {
    ($($n:literal)*) => { [$(br_au_iface_lookup::<$n> as unsafe extern "C" fn(i16) -> *mut c_void),*] };
}

const BR_AU_LOOKUPS: [unsafe extern "C" fn(i16) -> *mut c_void; BR_AU_INTERFACE_SLOTS] = au_lookups!(
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31
    32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
);

// The life of an interface slot.  The factory hands the plugin's interface to the host with its three functions replaced
// by native ones, and the slot keeps the plugin's own beside the callbacks made from them.  Two kinds of plugin exist: one
// keeps a single interface for every instance, another allocates one per instance and frees it in Close, which is what
// Apple's own AUPlugInDispatch does.  So:
// - a slot is released, and the plugin's functions put back, when its last instance closes, BEFORE the plugin's Close
//   runs: afterwards the memory may no longer be the interface.  Writing them back after it corrupted the heap of a
//   plugin of the second kind.
// - an interface the factory has returned and the host has not opened yet counts as pending, and a slot with one pending
//   is not released: the host is about to call the native functions in it.
// - a slot is found again by address, and an address can come back as another interface, after an Open that failed
//   (nothing closes that one) or a free and a malloc.  The slot is the same interface only while the three words still
//   hold the native functions this slot put there; otherwise it is taken as new, where it used to keep the first
//   interface's callbacks for the second.
// - when every slot is taken, one with no instance and nothing pending is given up without a write to memory that may be
//   gone.
unsafe extern "C" fn br_au_open(this: *mut c_void, instance: *mut c_void) -> i32 {
    let (slot, open) = {
        let mut au = lock(&G_BR_AU);
        let slot = au.interface_of(this as usize);
        let mut open = 0;
        if let Some(k) = slot {
            open = au.interfaces[k].open;
            if au.interfaces[k].pending > 0 {
                au.interfaces[k].pending -= 1;
            }
            if open != 0 {
                au.interfaces[k].instances += 1;
                au.add_instance(instance as usize, this as usize);
            }
        }
        (slot, open)
    };
    if open == 0 {
        return -1;
    }
    // SAFETY: the plugin's Open, bound as `i(pp)`.
    let st = unsafe {
        host_fn::<unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>(open as *mut c_void)(this, instance)
    };
    if st != 0 {
        let mut au = lock(&G_BR_AU);
        au.remove_instance(instance as usize);
        if let Some(k) = slot {
            let i = &mut au.interfaces[k];
            if i.used && i.this == this as usize && i.instances > 0 {
                i.instances -= 1;
            }
        }
    }
    st
}

unsafe extern "C" fn br_au_close(this: *mut c_void) -> i32 {
    let mut close = 0;
    {
        let mut au = lock(&G_BR_AU);
        if let Some(k) = au.interface_of(this as usize) {
            close = au.interfaces[k].close;
            au.remove_latest_instance(this as usize);
            if au.interfaces[k].instances > 0 {
                au.interfaces[k].instances -= 1;
            }
            if au.interfaces[k].instances == 0 && au.interfaces[k].pending == 0 {
                // SAFETY: the host is closing it, so it is alive.
                unsafe { au.release(k) };
            }
        }
    }
    if close == 0 {
        return -1;
    }
    // SAFETY: the plugin's Close, bound as `i(p)`.
    unsafe { host_fn::<unsafe extern "C" fn(*mut c_void) -> i32>(close as *mut c_void)(this) }
}

unsafe extern "C" fn br_au_factory(desc: *const c_void) -> *mut c_void {
    let none = core::ptr::null_mut();
    // SAFETY: an AudioComponentDescription, five words.
    let wanted = unsafe { *desc.cast::<[u32; 5]>() };
    let found = {
        let au = lock(&G_BR_AU);
        // The description is the host's own, which is not always the one registered: AudioToolbox drops the
        // IsV3AudioUnit and CanLoadInProcess flags from it.  The record holds the host's once the registration has
        // returned; until then, and for whatever else the host may change, type, subtype and manufacturer decide.
        au.components
            .iter()
            .position(|c| c.used && c.desc == wanted)
            .or_else(|| au.components.iter().rposition(|c| c.used && c.desc[..3] == wanted[..3]))
            .map(|k| (k, au.components[k].factory))
    };
    let Some((index, factory)) = found.filter(|&(_, f)| f != 0) else {
        return none;
    };
    // SAFETY: the plugin's factory, bound as `p(p)`.
    let interface =
        unsafe { host_fn::<unsafe extern "C" fn(*const c_void) -> *mut c_void>(factory as *mut c_void)(desc) };
    if interface.is_null() {
        return none;
    }
    let mut au = lock(&G_BR_AU);
    let words = interface.cast::<u64>();
    let mut slot = au.interface_of(interface as usize);
    // SAFETY: the interface the factory just returned.
    unsafe {
        if let Some(k) = slot
            && !au_interface_ours(k, words)
        {
            au.interfaces[k] = NO_INTERFACE; // another interface at that address
        }
        slot = slot.or_else(|| au.interfaces.iter().position(|i| !i.used));
        if slot.is_none() {
            slot = au.interfaces.iter().position(|i| i.instances == 0 && i.pending == 0);
            if let Some(k) = slot {
                au.interfaces[k] = NO_INTERFACE;
            }
        }
        let Some(k) = slot else {
            drop(au);
            diag!("ocerz: bridge: AudioComponentRegister: no plugin interface slot is left\n");
            return none;
        };
        let mut iface = au.interfaces[k];
        if !iface.converted {
            if *words == au_open_address() {
                // native functions and no slot that knows whose: its slot was given up while it was still alive
                drop(au);
                diag!("ocerz: bridge: AudioComponentRegister: a plugin interface outlived its slot\n");
                return none;
            }
            iface.guest_open = *words;
            iface.guest_close = *words.add(1);
            iface.guest_lookup = *words.add(2);
            iface.open = br_au_callback(*words, c"i(pp)") as usize;
            iface.close = br_au_callback(*words.add(1), c"i(p)") as usize;
            iface.lookup = br_au_callback(*words.add(2), c"p(h)") as usize;
            iface.converted = true;
        }
        iface.used = true;
        iface.component = index;
        iface.this = interface as usize;
        iface.pending += 1;
        au.interfaces[k] = iface;
        *words = au_open_address();
        *words.add(1) = au_close_address();
        *words.add(2) = BR_AU_LOOKUPS[k] as usize as u64;
    }
    interface
}

/// AudioUnitSetProperty takes its value as bytes, and for two properties the bytes are an AURenderCallbackStruct, the
/// function an output unit's I/O thread calls for every buffer and its refCon.  Passed as they came, CoreAudio called
/// Wine's winecoreaudio.so render callback as arm64 code; the function goes through the callback bank under the
/// AURenderCallback signature, and the unit gets a copy of the structure holding the slot.  The properties whose bytes
/// hold other callbacks are refused.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_audio_unit_set_property(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    type Set = unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const c_void, u32) -> i32;
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        let f = need_symbol(&CACHE, BR_AUDIO_TOOLBOX, c"AudioUnitSetProperty");
        let (unit, data) = (arg(cpu, RDI), arg(cpu, R8));
        let (id, scope) = (arg(cpu, RSI) as u32, arg(cpu, RDX) as u32);
        let (element, size) = (arg(cpu, RCX) as u32, arg(cpu, R9) as u32);
        let host_unit = opt(unit);
        let mut bytes = opt(data).cast_const();
        let cb: [u64; 2];
        let callback = id == BR_AU_SET_RENDER_CALLBACK || id == BR_AU_SET_INPUT_CALLBACK;
        let guests = host_unit as usize != 0
            && lock(&G_BR_AU)
                .instances
                .iter()
                .any(|i| i.used && i.instance == host_unit as usize);
        if callback && data != 0 && size >= 16 && !guests {
            let mut proc = 0;
            if crate::abi::abi_callback_convert(ld(data, 8), c"i(pppuup)".as_ptr(), &raw mut proc) != OK {
                unimplemented(format_args!(
                    "_AudioUnitSetProperty: no callback slot is left for property {id}"
                ));
            }
            cb = [opt(proc) as u64, ld(data + 8, 8)];
            bytes = cb.as_ptr().cast();
        } else if matches!(
            id,
            BR_AU_HOST_CALLBACKS | BR_AU_MIDI_OUTPUT_CALLBACK | BR_AU_INPUT_SAMPLES_IN_OUTPUT
        ) {
            unimplemented(format_args!(
                "_AudioUnitSetProperty: property {id} holds callbacks ocerz does not convert"
            ));
        }
        let g: Set = host_fn(f);
        let st = raised(BR_AUDIO_TOOLBOX, c"_AudioUnitSetProperty", c"i(puuupu)", f, || {
            g(host_unit, id, scope, element, bytes, size)
        });
        br_answer(vm, cpu, i64::from(st) as u64)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_audio_component_register(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    type Register = unsafe extern "C" fn(*const c_void, *mut c_void, u32, *const c_void) -> *mut c_void;
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    static DESCRIBE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        let f = need_symbol(&CACHE, BR_AUDIO_TOOLBOX, c"AudioComponentRegister");
        let (guest_desc, guest_name) = (arg(cpu, RDI), arg(cpu, RSI));
        let version = arg(cpu, RDX) as u32;
        let guest_factory = arg(cpu, RCX);
        if guest_desc == 0 {
            return br_answer(vm, cpu, 0);
        }
        let desc = g2h(guest_desc).cast::<[u32; 5]>().read_unaligned();
        let component = {
            let mut au = lock(&G_BR_AU);
            let mut slot = 0;
            au.components
                .iter()
                .position(|c| !c.used)
                .filter(|_| {
                    guest_factory != 0
                        && crate::abi::abi_is_guest_code(guest_factory) != 0
                        && crate::abi::abi_callback_convert(guest_factory, c"p(p)".as_ptr(), &raw mut slot) == OK
                        && slot != 0
                })
                .inspect(|&k| {
                    au.components[k] = AuComponent {
                        used: true,
                        desc,
                        factory: opt(slot) as usize,
                    }
                })
        };
        let Some(k) = component else {
            diag!("ocerz: bridge: _AudioComponentRegister: no guest component slot or factory is left\n");
            return br_answer(vm, cpu, 0);
        };
        let name = opt(guest_name);
        let g: Register = host_fn(f);
        let mut hosts = [0u32; 5];
        let mut described = false;
        let factory: unsafe extern "C" fn(*const c_void) -> *mut c_void = br_au_factory;
        let registered = raised(BR_AUDIO_TOOLBOX, c"_AudioComponentRegister", c"p(pPup)", f, || {
            let registered = g(desc.as_ptr().cast(), name, version, factory as *const c_void);
            if !registered.is_null() {
                let d = cached_symbol(&DESCRIBE, BR_AUDIO_TOOLBOX, c"AudioComponentGetDescription");
                if !d.is_null() {
                    let d: unsafe extern "C" fn(*mut c_void, *mut u32) -> i32 = host_fn(d);
                    described = d(registered, hosts.as_mut_ptr()) == 0;
                }
            }
            registered
        });
        {
            let mut au = lock(&G_BR_AU);
            if registered.is_null() {
                au.components[k] = NO_COMPONENT;
            } else if described {
                au.components[k].desc = hosts; // what the factory will be asked for
            }
        }
        br_answer(vm, cpu, gaddr(registered))
    }
}

// ---- Security ----

fn br_security_symbol(cache: &AtomicUsize, name: &CStr) -> *mut c_void {
    need_symbol(cache, BR_SECURITY, name)
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ssl_ciphers_out(vm: *mut Vm, cpu: *mut Cpu, cache: &AtomicUsize, name: &CStr) -> i32 {
    type Get = unsafe extern "C" fn(*mut c_void, *mut u16, *mut usize) -> i32;
    // SAFETY: per the contract.
    unsafe {
        let f = br_security_symbol(cache, name);
        let g: Get = host_fn(f);
        let (ctx, ciphers, nump) = (arg(cpu, RDI), arg(cpu, RSI), arg(cpu, RDX));
        let cap = if nump != 0 { ld(nump, 8) as usize } else { 0 };
        let mut n = cap;
        let mut buf = vec![0u16; if ciphers != 0 { cap.min(1 << 16) } else { 0 }];
        let out = if ciphers != 0 {
            buf.as_mut_ptr()
        } else {
            core::ptr::null_mut()
        };
        let count = if nump != 0 { &raw mut n } else { core::ptr::null_mut() };
        let st = raised(BR_SECURITY, name, c"i(ppp)", f, || g(opt(ctx), out, count));
        for (k, &c) in buf.iter().take(n).enumerate() {
            ocerz_st(ciphers + 4 * k as u64, 4, c.into());
        }
        if nump != 0 {
            ocerz_st(nump, 8, n as u64);
        }
        br_answer(vm, cpu, i64::from(st) as u64)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ssl_get_supported_ciphers(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe { br_ssl_ciphers_out(vm, cpu, &CACHE, c"SSLGetSupportedCiphers") }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ssl_get_enabled_ciphers(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe { br_ssl_ciphers_out(vm, cpu, &CACHE, c"SSLGetEnabledCiphers") }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ssl_set_enabled_ciphers(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    type SetC = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> i32;
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        let f = br_security_symbol(&CACHE, c"SSLSetEnabledCiphers");
        let g: SetC = host_fn(f);
        let (ctx, ciphers) = (arg(cpu, RDI), arg(cpu, RSI));
        let n = arg(cpu, RDX) as usize;
        let buf: Vec<u16> = if ciphers != 0 {
            (0..n.min(1 << 16))
                .map(|k| ld(ciphers + 4 * k as u64, 4) as u16)
                .collect()
        } else {
            Vec::new()
        };
        let list = if ciphers != 0 { buf.as_ptr() } else { core::ptr::null() };
        let st = raised(BR_SECURITY, c"SSLSetEnabledCiphers", c"i(ppL)", f, || {
            g(opt(ctx), list, n)
        });
        br_answer(vm, cpu, i64::from(st) as u64)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ssl_get_negotiated_cipher(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    type Get = unsafe extern "C" fn(*mut c_void, *mut u16) -> i32;
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        let f = br_security_symbol(&CACHE, c"SSLGetNegotiatedCipher");
        let g: Get = host_fn(f);
        let (ctx, out) = (arg(cpu, RDI), arg(cpu, RSI));
        let mut v = 0u16;
        let p = if out != 0 { &raw mut v } else { core::ptr::null_mut() };
        let st = raised(BR_SECURITY, c"SSLGetNegotiatedCipher", c"i(pp)", f, || g(opt(ctx), p));
        if out != 0 {
            ocerz_st(out, 4, v.into());
        }
        br_answer(vm, cpu, i64::from(st) as u64)
    }
}

// ---- CoreFoundation, libxml2 and LaunchServices ----

/// CFUUIDGetConstantUUIDWithBytes and CFUUIDCreateWithBytes: an allocator and sixteen bytes, each its own argument,
/// UInt8 as CFUUID.h declares them: Apple's arm64 ABI packs stack arguments at their own size, so bytes 7-15 (on the
/// stack) came out wrong when passed as unsigned.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_cfuuid_bytes(vm: *mut Vm, cpu: *mut Cpu, cache: &AtomicUsize, name: &CStr) -> i32 {
    type Uuid = unsafe extern "C" fn(
        *const c_void,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
    ) -> *const c_void;
    // SAFETY: per the contract.
    unsafe {
        let f = need_symbol(cache, BRIDGE_COREFOUNDATION, name);
        let mut named: Box<AbiSig> = Box::default();
        let mut va = AbiVaList::default();
        // "p" alone has no argument list and never parsed
        if crate::abi::abi_parse(c"p(p)".as_ptr(), &raw mut *named) != OK
            || crate::abi::abi_va_start(&raw const *named, cpu, &raw mut va) != OK
        {
            return br_answer(vm, cpu, 0);
        }
        let alloc = opt(arg(cpu, RDI)).cast_const();
        let mut b = [0u8; 16];
        for x in &mut b {
            let mut v = 0;
            if crate::abi::abi_va_arg(&raw mut va, cpu, b'u' as c_char, &raw mut v) != OK {
                return br_answer(vm, cpu, 0);
            }
            *x = v as u8;
        }
        let g: Uuid = host_fn(f);
        let r = g(
            alloc, b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15],
        );
        br_answer(vm, cpu, gaddr(r))
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_cfuuid_constant(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe { br_cfuuid_bytes(vm, cpu, &CACHE, c"CFUUIDGetConstantUUIDWithBytes") }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_cfuuid_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe { br_cfuuid_bytes(vm, cpu, &CACHE, c"CFUUIDCreateWithBytes") }
}

/// xmlCreatePushParserCtxt and htmlCreatePushParserCtxt take a SAX handler, a structure of callbacks the program builds,
/// three of them variadic, which no shape describes.  Most callers pass none and let libxml2 build the document, and
/// those cross here.  With a handler the call is refused by name, as the stub refused every call: handed on as it stands,
/// native code would call the program's x86 functions.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_xml_push_ctxt(vm: *mut Vm, cpu: *mut Cpu, cache: &AtomicUsize, name: &CStr, html: bool) -> i32 {
    type Html = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, i32, *const c_void, i32) -> *mut c_void;
    type Xml = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, i32, *const c_void) -> *mut c_void;
    // SAFETY: per the contract.
    unsafe {
        let f = need_symbol(cache, BR_LIBXML2, name);
        let (user, chunk, file) = (opt(arg(cpu, RSI)), opt(arg(cpu, RDX)), opt(arg(cpu, R8)));
        let size = arg(cpu, RCX) as i32;
        if arg(cpu, RDI) != 0 {
            unimplemented(format_args!(
                "{} _{} was given a SAX handler of the program's own, whose callbacks native code would call as x86; \
                 not implemented",
                BR_LIBXML2.to_string_lossy(),
                name.to_string_lossy()
            ));
        }
        let none = core::ptr::null_mut();
        let r = if html {
            let encoding = arg(cpu, R9) as i32;
            raised(BR_LIBXML2, name, c"p(pppipi)", f, || {
                host_fn::<Html>(f)(none, user, chunk, size, file, encoding)
            })
        } else {
            raised(BR_LIBXML2, name, c"p(pppip)", f, || {
                host_fn::<Xml>(f)(none, user, chunk, size, file)
            })
        };
        br_answer(vm, cpu, gaddr(r))
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_xml_create_push_parser_ctxt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe { br_xml_push_ctxt(vm, cpu, &CACHE, c"xmlCreatePushParserCtxt", false) }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_html_create_push_parser_ctxt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe { br_xml_push_ctxt(vm, cpu, &CACHE, c"htmlCreatePushParserCtxt", true) }
}

/// Whether the program at `path`, or the program of the application there, has x86 code and no arm64 code in it.
fn br_intel_only(path: &[u8]) -> bool {
    use std::io::Read;
    use std::os::unix::ffi::OsStrExt;
    let exe = crate::bundle::bundle_executable(path, libc::PATH_MAX as usize);
    let path = exe.as_deref().unwrap_or(path);
    let Ok(mut file) = std::fs::File::open(std::ffi::OsStr::from_bytes(path)) else {
        return false;
    };
    let mut h = [0u8; 4096];
    let Ok(n) = file.read(&mut h) else { return false };
    if n < 8 {
        return false;
    }
    let be = |at: usize| u32::from_be_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]]);
    let magic = be(0);
    let is_x86 = |cpu: u32| cpu == 7 || cpu == 0x0100_0007;
    let is_arm = |cpu: u32| cpu == 0x0100_000c;
    let (mut x86, mut arm) = (false, false);
    if magic == 0xcafe_babe || magic == 0xcafe_babf {
        let step = if magic == 0xcafe_babe { 20 } else { 32 };
        let mut k = 0;
        while k < be(4) as usize && 8 + (k + 1) * step <= n {
            let cpu = be(8 + k * step);
            x86 |= is_x86(cpu);
            arm |= is_arm(cpu);
            k += 1;
        }
    } else if magic == 0xcffa_edfe || magic == 0xcefa_edfe {
        let cpu = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
        x86 = is_x86(cpu);
        arm = is_arm(cpu);
    }
    x86 && !arm
}

/// Stops the program when the URL names an Intel-only program in the file system; any other URL comes back.
///
/// # Safety
///
/// `url` 0 or a CFURL.
unsafe fn br_ls_check(sym: &str, url: u64) {
    type Get = unsafe extern "C" fn(*const c_void, u8, *mut u8, isize) -> u8;
    static REP: AtomicUsize = AtomicUsize::new(0);
    if url == 0 {
        return;
    }
    let mut path = [0u8; libc::PATH_MAX as usize];
    // SAFETY: per the contract.
    unsafe {
        let get: Get = host_fn(need_symbol(
            &REP,
            BRIDGE_COREFOUNDATION,
            c"CFURLGetFileSystemRepresentation",
        ));
        if get(opt(url), 1, path.as_mut_ptr(), path.len() as isize) == 0 {
            return;
        }
    }
    let path = path.split(|&c| c == 0).next().unwrap_or(&[]);
    if br_intel_only(path) {
        unimplemented(format_args!(
            "{} _{sym} would start {}, an Intel program, outside ocerz; not implemented",
            BR_CORESERVICES.to_string_lossy(),
            String::from_utf8_lossy(path)
        ));
    }
}

/// LSOpenCFURLRef and LSOpenFromURLSpec ask LaunchServices to open something: a web page in the browser, a document in
/// its application, an application.  Every LSOpen export was a stub, because a guest must not start an Intel program
/// outside ocerz, where nothing translates it.  But what a program opens this way is seldom a program: it is the page it
/// signs in on, its help, a folder in the Finder, and those start none of the guest's code.  So these two cross, and are
/// refused by name only when what they would start is a program, or an application whose program is, with x86 code and no
/// arm64 code in it; that one LaunchServices would hand to Rosetta or to nothing.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_ls_open(vm: *mut Vm, cpu: *mut Cpu, cache: &AtomicUsize, name: &CStr) -> i32 {
    type Open = unsafe extern "C" fn(*const c_void, *mut c_void) -> i32;
    // SAFETY: per the contract.
    unsafe {
        let f = need_symbol(cache, BR_CORESERVICES, name);
        let g: Open = host_fn(f);
        let (what, out) = (opt(arg(cpu, RDI)), opt(arg(cpu, RSI)));
        let st = raised(BR_CORESERVICES, name, c"i(pp)", f, || g(what, out));
        br_answer(vm, cpu, i64::from(st) as u64)
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_ls_open_cfurl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        br_ls_check("LSOpenCFURLRef", arg(cpu, RDI));
        br_ls_open(vm, cpu, &CACHE, c"LSOpenCFURLRef")
    }
}

/// LSLaunchURLSpec: the application to open with, or none, then the array of items; the same on both sides.
///
/// # Safety
///
/// The handlers' contract.
unsafe fn br_ls_open_from_url_spec(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    type Count = unsafe extern "C" fn(*const c_void) -> isize;
    type At = unsafe extern "C" fn(*const c_void, isize) -> *const c_void;
    static CACHE: AtomicUsize = AtomicUsize::new(0);
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    static AT: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: per the contract.
    unsafe {
        let spec = arg(cpu, RDI);
        let app = if spec != 0 { ld(spec, 8) } else { 0 };
        let items = if spec != 0 { ld(spec + 8, 8) } else { 0 };
        if app != 0 {
            br_ls_check("LSOpenFromURLSpec", app);
        } else if items != 0 {
            let count: Count = host_fn(need_symbol(&COUNT, BRIDGE_COREFOUNDATION, c"CFArrayGetCount"));
            let at: At = host_fn(need_symbol(&AT, BRIDGE_COREFOUNDATION, c"CFArrayGetValueAtIndex"));
            let array = opt(items);
            for k in 0..count(array) {
                br_ls_check("LSOpenFromURLSpec", gaddr(at(array, k)));
            }
        }
        br_ls_open(vm, cpu, &CACHE, c"LSOpenFromURLSpec")
    }
}

/// # Safety
///
/// The handlers' contract.
unsafe fn br_availability_version_check(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; sysctlbyname(3) into a local.
    unsafe {
        let want = arg(cpu, RDI) as u32;
        let mut buf = [0u8; 32];
        let mut len = buf.len();
        let mut have = 0;
        if libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buf.as_mut_ptr().cast(),
            &raw mut len,
            core::ptr::null_mut(),
            0,
        ) == 0
            && len > 0
            && len < buf.len()
        {
            let text = String::from_utf8_lossy(buf.split(|&c| c == 0).next().unwrap_or(&[])).into_owned();
            let mut parts = text.trim().split('.').map(|p| p.parse::<u32>().unwrap_or(0));
            let major = parts.next().unwrap_or(0).min(0xffff);
            let minor = parts.next().unwrap_or(0).min(0xff);
            let patch = parts.next().unwrap_or(0).min(0xff);
            have = major << 16 | minor << 8 | patch;
        }
        br_answer(vm, cpu, (have >= want).into())
    }
}

// ---- the handler table ----

/// The handler a `special` record names.
fn br_handler(name: &[u8]) -> Option<Handler> {
    let f: Handler = match name {
        b"nothing" => br_nothing,
        b"rosetta_current_translated" => br_rosetta_current_translated,
        b"rosetta_process_translated" => br_rosetta_process_translated,
        b"exit" => br_exit,
        b"exit_now" => br_exit_now,
        b"abort" => br_abort,
        b"error" => br_error,
        b"bzero" => br_bzero,
        b"tlv_bootstrap" => br_tlv_bootstrap,
        b"dyld_stub_binder" => br_dyld_stub_binder,
        b"stack_chk_fail" => br_stack_chk_fail,
        b"chkstk" => br_chkstk,
        b"sigaction" => br_sigaction,
        b"signal" => br_signal,
        b"sigprocmask" => br_sigprocmask,
        b"pthread_sigmask" => br_pthread_sigmask,
        b"i386_set_ldt" => br_i386_set_ldt,
        b"i386_get_ldt" => br_i386_get_ldt,
        b"sigsuspend" => br_sigsuspend,
        b"pause" => br_pause,
        b"sigpending" => br_sigpending,
        b"sigwait" => br_sigwait,
        b"sigaltstack" => br_sigaltstack,
        b"raise" => br_raise,
        b"kill" => br_kill,
        b"pthread_kill" => br_pthread_kill,
        b"pthread_kill_port" => br_pthread_kill_port,
        b"ulock_wait" => br_ulock_wait,
        b"ulock_wait2" => br_ulock_wait2,
        b"malloc_zone_statistics" => br_malloc_zone_statistics,
        b"audio_unit_set_property" => br_audio_unit_set_property,
        b"audio_component_register" => br_audio_component_register,
        b"readv" => br_readv,
        b"writev" => br_writev,
        b"preadv" => br_preadv,
        b"pwritev" => br_pwritev,
        b"sendmsg" => br_sendmsg,
        b"recvmsg" => br_recvmsg,
        b"NSGetExecutablePath" => br_nsgetexecutablepath,
        b"NSGetMachExecuteHeader" => br_nsgetmachexecuteheader,
        b"dlopen" => br_dlopen,
        b"dlopen_from" => br_dlopen_from,
        b"dlopen_preflight" => br_dlopen_preflight,
        b"dlsym" => br_dlsym,
        b"dladdr" => br_dladdr,
        b"dyld_unwind_sections" => br_dyld_unwind_sections,
        b"task_set_exception_ports" => br_task_set_exception_ports,
        b"swap_exception_ports" => br_swap_exception_ports,
        b"abort_report" => br_abort_report,
        b"mach_vm_map" => crate::sysbridge::sys_mach_vm_map,
        b"mach_vm_region" => crate::sysbridge::sys_mach_vm_region,
        b"vm_region_64" => crate::sysbridge::sys_vm_region_64,
        b"mach_vm_remap" => crate::sysbridge::sys_mach_vm_remap,
        b"pthread_get_stackaddr_np" => crate::sysbridge::sys_pthread_get_stackaddr_np,
        b"pthread_get_stacksize_np" => crate::sysbridge::sys_pthread_get_stacksize_np,
        b"getpagesize" => crate::sysbridge::sys_getpagesize,
        b"sysconf" => crate::sysbridge::sys_sysconf,
        b"host_page_size" => crate::sysbridge::sys_host_page_size,
        b"sysctl" => crate::sysbridge::sys_sysctl,
        b"sysctlbyname" => crate::sysbridge::sys_sysctlbyname,
        b"sysctlnametomib" => crate::sysbridge::sys_sysctlnametomib,
        b"uname" => crate::sysbridge::sys_uname,
        b"sandbox_check" => crate::sysbridge::sys_sandbox_check,
        b"sandbox_init" => crate::sysbridge::sys_sandbox_init,
        b"sandbox_init_with_parameters" => crate::sysbridge::sys_sandbox_init_with_parameters,
        b"sandbox_apply" => crate::sysbridge::sys_sandbox_apply,
        b"sandbox_ms" => crate::sysbridge::sys_sandbox_ms,
        b"malloc_zone_register" => br_malloc_zone_register_tracked,
        b"malloc_zone_unregister" => br_malloc_zone_unregister_tracked,
        b"malloc_default_zone" => br_malloc_default_zone_tracked,
        b"malloc_default_purgeable_zone" => br_malloc_default_purgeable_zone,
        b"malloc_zone_malloc" => br_malloc_zone_malloc,
        b"malloc_zone_calloc" => br_malloc_zone_calloc,
        b"malloc_zone_valloc" => br_malloc_zone_valloc,
        b"malloc_zone_free" => br_malloc_zone_free,
        b"malloc_zone_realloc" => br_malloc_zone_realloc,
        b"malloc_zone_memalign" => br_malloc_zone_memalign,
        b"malloc_zone_pressure_relief" => br_malloc_zone_pressure_relief,
        b"malloc_type_zone_malloc" => br_malloc_type_zone_malloc,
        b"malloc_type_zone_calloc" => br_malloc_type_zone_calloc,
        b"malloc_type_zone_valloc" => br_malloc_type_zone_valloc,
        b"malloc_type_zone_free" => br_malloc_type_zone_free,
        b"malloc_type_zone_realloc" => br_malloc_type_zone_realloc,
        b"malloc_type_zone_memalign" => br_malloc_type_zone_memalign,
        b"malloc_destroy_zone" => br_malloc_destroy_zone,
        b"malloc_create_zone" => br_malloc_create_zone,
        b"malloc_zone_from_ptr" => br_malloc_zone_from_ptr,
        b"malloc_get_zone_name" => br_malloc_get_zone_name,
        b"malloc_set_zone_name" => br_malloc_set_zone_name,
        b"malloc_get_all_zones" => br_malloc_get_all_zones_tracked,
        b"thread_get_state" => br_thread_get_state,
        b"thread_set_state" => br_thread_set_state,
        b"thread_suspend" => br_thread_suspend,
        b"thread_resume" => br_thread_resume,
        b"cfuuid_constant" => br_cfuuid_constant,
        b"cfuuid_create" => br_cfuuid_create,
        b"ls_open_cfurl" => br_ls_open_cfurl,
        b"ls_open_from_url_spec" => br_ls_open_from_url_spec,
        b"xml_create_push_parser_ctxt" => br_xml_create_push_parser_ctxt,
        b"html_create_push_parser_ctxt" => br_html_create_push_parser_ctxt,
        b"ssl_get_supported_ciphers" => br_ssl_get_supported_ciphers,
        b"cf_calendar_compose" => br_cf_calendar_compose,
        b"cf_calendar_decompose" => br_cf_calendar_decompose,
        b"cf_calendar_add" => br_cf_calendar_add,
        b"cf_calendar_difference" => br_cf_calendar_difference,
        b"ssl_get_enabled_ciphers" => br_ssl_get_enabled_ciphers,
        b"ssl_set_enabled_ciphers" => br_ssl_set_enabled_ciphers,
        b"ssl_get_negotiated_cipher" => br_ssl_get_negotiated_cipher,
        b"availability_version_check" => br_availability_version_check,
        b"dlclose" => br_dlclose,
        b"dlerror" => br_dlerror,
        b"dyld_image_count" => br_dyld_image_count,
        b"dyld_image_uuid" => br_dyld_image_uuid,
        b"dyld_image_header" => br_dyld_image_header,
        b"dyld_image_name" => br_dyld_image_name,
        b"dyld_image_vmaddr_slide" => br_dyld_image_vmaddr_slide,
        b"dyld_image_slide" => br_dyld_image_slide,
        b"dyld_register_add_image" => br_dyld_register_add_image,
        b"dyld_register_remove_image" => br_dyld_register_remove_image,
        b"dyld_image_header_containing" => br_dyld_image_header_containing,
        b"dyld_image_path_containing" => br_dyld_image_path_containing,
        b"dyld_image_containing" => br_dyld_image_containing,
        b"getsegbyname" => br_getsegbyname,
        b"getsectbyname" => br_getsectbyname,
        b"io_create_plugin_interface" => br_io_create_plugin_interface,
        b"dyld_prog_image_header" => br_dyld_prog_image_header,
        b"dyld_program_sdk_version" => br_dyld_program_sdk_version,
        b"dyld_program_min_os_version" => br_dyld_program_min_os_version,
        b"dyld_sdk_version" => br_dyld_sdk_version,
        b"dyld_min_os_version" => br_dyld_min_os_version,
        b"dyld_active_platform" => br_dyld_active_platform,
        b"dyld_program_sdk_at_least" => br_dyld_program_sdk_at_least,
        b"dyld_program_minos_at_least" => br_dyld_program_minos_at_least,
        b"dyld_sdk_at_least" => br_dyld_sdk_at_least,
        b"dyld_minos_at_least" => br_dyld_minos_at_least,
        b"dyld_is_memory_immutable" => br_dyld_is_memory_immutable,
        b"dyld_cache_some_image_overridden" => br_dyld_cache_some_image_overridden,
        b"dyld_cache_contains_path" => br_dyld_cache_contains_path,
        b"objc_msgSend" => crate::objcbridge::objc_msg_send,
        b"objc_msgSendSuper" => crate::objcbridge::objc_msg_send_super,
        b"objc_msgSendSuper2" => crate::objcbridge::objc_msg_send_super2,
        b"objc_msgSend_stret" => crate::objcbridge::objc_msg_send_stret,
        b"objc_msgSendSuper_stret" => crate::objcbridge::objc_msg_send_super_stret,
        b"objc_msgSendSuper2_stret" => crate::objcbridge::objc_msg_send_super2_stret,
        b"objc_msgSend_fpret" => crate::objcbridge::objc_msg_send_fpret,
        b"objc_msgSend_fp2ret" => crate::objcbridge::objc_msg_send_fp2ret,
        b"objc_msgSend_fixup" => crate::objcbridge::objc_msg_send_fixup,
        b"objc_msgSend_stret_fixup" => crate::objcbridge::objc_msg_send_stret_fixup,
        b"objc_msgSendSuper2_fixup" => crate::objcbridge::objc_msg_send_super2_fixup,
        b"objc_msgSendSuper2_stret_fixup" => crate::objcbridge::objc_msg_send_super2_stret_fixup,
        b"objc_setUncaughtExceptionHandler" => crate::objcbridge::objc_set_uncaught_exception_handler,
        b"objc_allocateClassPair" => crate::objcbridge::objc_allocate_class_pair,
        b"class_addMethod" => crate::objcbridge::objc_class_add_method,
        b"method_setImplementation" => crate::objcbridge::objc_method_set_implementation,
        b"class_replaceMethod" => crate::objcbridge::objc_class_replace_method,
        b"objc_setExceptionPreprocessor" => crate::objcbridge::objc_set_exception_preprocessor,
        b"objc_exception_throw" => crate::objcbridge::objc_exception_throw,
        b"imp_implementationWithBlock" => crate::objcbridge::objc_imp_implementation_with_block,
        b"imp_getBlock" => crate::objcbridge::objc_imp_get_block,
        b"imp_removeBlock" => crate::objcbridge::objc_imp_remove_block,
        b"NSGetUncaughtExceptionHandler" => crate::objcbridge::objc_nsget_uncaught_exception_handler,
        b"cg_data_consumer_create" => br_cg_data_consumer_create,
        b"cg_pattern_create" => br_cg_pattern_create,
        b"ns_create_map_table" => br_ns_create_map_table,
        b"ns_create_map_table_with_zone" => br_ns_create_map_table_with_zone,
        b"ns_create_hash_table" => br_ns_create_hash_table,
        b"ns_create_hash_table_with_zone" => br_ns_create_hash_table_with_zone,
        b"vt_decompression_session_create" => br_vt_decompression_session_create,
        b"sqlite3_config" => br_sqlite3_config,
        b"sqlite3_db_config" => br_sqlite3_db_config,
        b"curl_easy_setopt" => br_curl_easy_setopt,
        b"curl_easy_getinfo" => br_curl_easy_getinfo,
        b"curl_multi_setopt" => br_curl_multi_setopt,
        b"curl_share_setopt" => br_curl_share_setopt,
        b"cm_block_buffer_create_with_memory_block" => br_cm_block_buffer_create_with_memory_block,
        b"cm_block_buffer_append_memory_block" => br_cm_block_buffer_append_memory_block,
        b"cm_block_buffer_create_contiguous" => br_cm_block_buffer_create_contiguous,
        b"dictionary_of_variable_bindings" => crate::objcbridge::objc_dictionary_of_variable_bindings,
        b"objc_exception_rethrow" => crate::objcbridge::objc_exception_rethrow,
        b"objc_begin_catch" => crate::objcbridge::objc_begin_catch,
        b"objc_end_catch" => crate::objcbridge::objc_end_catch,
        b"objc_terminate" => crate::objcbridge::objc_terminate,
        b"objc_personality_v0" => crate::objcbridge::objc_personality_v0,
        b"objc_realizeClassFromSwift" => crate::objcbridge::objc_realize_class_from_swift,
        b"objc_opt_self" => crate::objcbridge::objc_opt_self,
        b"objc_opt_class" => crate::objcbridge::objc_opt_class,
        b"objc_alloc" => crate::objcbridge::objc_alloc,
        b"objc_alloc_init" => crate::objcbridge::objc_alloc_init,
        b"objc_allocWithZone" => crate::objcbridge::objc_alloc_with_zone,
        b"objc_release" => crate::objcbridge::objc_release,
        b"objc_readClassPair" => crate::objcbridge::objc_read_class_pair,
        b"objc_getClass" => crate::objcbridge::objc_get_class,
        b"objc_lookUpClass" => crate::objcbridge::objc_look_up_class,
        b"objc_getRequiredClass" => crate::objcbridge::objc_get_required_class,
        b"objc_getMetaClass" => crate::objcbridge::objc_get_meta_class,
        b"NSClassFromString" => crate::objcbridge::objc_nsclass_from_string,
        b"class_setSuperclass" => crate::objcbridge::objc_class_set_superclass,
        b"objc_addLoadImageFunc" => br_objc_add_load_image_func,
        b"objc_addLoadImageFunc2" => br_objc_add_load_image_func2,
        b"dyld_lookup_section_info" => br_dyld_lookup_section_info,
        b"dyld_lazy_load" => br_dyld_lazy_load,
        b"dyld_shared_cache_range" => br_dyld_shared_cache_range,
        b"cpu_capabilities" => br_cpu_capabilities,
        b"objc_setHook_getClass" => crate::objcbridge::objc_set_hook_get_class,
        b"objc_setHook_getImageName" => crate::objcbridge::objc_set_hook_get_image_name,
        b"objc_setHook_lazyClassNamer" => crate::objcbridge::objc_set_hook_lazy_class_namer,
        b"method_getImplementation" => crate::objcbridge::objc_method_get_implementation,
        b"class_getMethodImplementation" => crate::objcbridge::objc_class_get_method_implementation,
        b"NSLog" => crate::objcbridge::fmt_nslog,
        b"printf" => crate::objcbridge::fmt_printf,
        b"fprintf" => crate::objcbridge::fmt_fprintf,
        b"sprintf" => crate::objcbridge::fmt_sprintf,
        b"snprintf" => crate::objcbridge::fmt_snprintf,
        b"snprintf_l" => crate::objcbridge::fmt_snprintf_l,
        b"asprintf" => crate::objcbridge::fmt_asprintf,
        b"asprintf_l" => crate::objcbridge::fmt_asprintf_l,
        b"dprintf" => crate::objcbridge::fmt_dprintf,
        b"swprintf" => crate::objcbridge::fmt_swprintf,
        b"wprintf" => crate::objcbridge::fmt_wprintf,
        b"fwprintf" => crate::objcbridge::fmt_fwprintf,
        b"vswprintf" => crate::objcbridge::fmt_vswprintf,
        b"vwprintf" => crate::objcbridge::fmt_vwprintf,
        b"vfwprintf" => crate::objcbridge::fmt_vfwprintf,
        b"syslog" => crate::objcbridge::fmt_syslog,
        b"vsyslog" => crate::objcbridge::fmt_vsyslog,
        b"asl_log" => crate::objcbridge::fmt_asl_log,
        b"asl_vlog" => crate::objcbridge::fmt_asl_vlog,
        b"warn" => crate::objcbridge::fmt_warn,
        b"warnx" => crate::objcbridge::fmt_warnx,
        b"vwarn" => crate::objcbridge::fmt_vwarn,
        b"vwarnx" => crate::objcbridge::fmt_vwarnx,
        b"warnc" => crate::objcbridge::fmt_warnc,
        b"vwarnc" => crate::objcbridge::fmt_vwarnc,
        b"err" => crate::objcbridge::fmt_err,
        b"errx" => crate::objcbridge::fmt_errx,
        b"errc" => crate::objcbridge::fmt_errc,
        b"verr" => crate::objcbridge::fmt_verr,
        b"verrx" => crate::objcbridge::fmt_verrx,
        b"verrc" => crate::objcbridge::fmt_verrc,
        b"NSLogv" => crate::objcbridge::fmt_nslogv,
        b"CFStringCreateWithFormatAndArguments" => crate::objcbridge::fmt_cfstring_create_with_format_and_arguments,
        b"CFStringAppendFormatAndArguments" => crate::objcbridge::fmt_cfstring_append_format_and_arguments,
        b"sprintf_chk" => crate::objcbridge::fmt_sprintf_chk,
        b"snprintf_chk" => crate::objcbridge::fmt_snprintf_chk,
        b"vprintf" => crate::objcbridge::fmt_vprintf,
        b"vfprintf" => crate::objcbridge::fmt_vfprintf,
        b"vsprintf" => crate::objcbridge::fmt_vsprintf,
        b"vsnprintf" => crate::objcbridge::fmt_vsnprintf,
        b"vsnprintf_l" => crate::objcbridge::fmt_vsnprintf_l,
        b"vasprintf" => crate::objcbridge::fmt_vasprintf,
        b"vasprintf_l" => crate::objcbridge::fmt_vasprintf_l,
        b"vdprintf" => crate::objcbridge::fmt_vdprintf,
        b"vsprintf_chk" => crate::objcbridge::fmt_vsprintf_chk,
        b"vsnprintf_chk" => crate::objcbridge::fmt_vsnprintf_chk,
        b"sscanf" => crate::objcbridge::fmt_sscanf,
        b"sscanf_l" => crate::objcbridge::fmt_sscanf_l,
        b"scanf" => crate::objcbridge::fmt_scanf,
        b"fscanf" => crate::objcbridge::fmt_fscanf,
        b"vsscanf" => crate::objcbridge::fmt_vsscanf,
        b"vsscanf_l" => crate::objcbridge::fmt_vsscanf_l,
        b"vscanf" => crate::objcbridge::fmt_vscanf,
        b"vfscanf" => crate::objcbridge::fmt_vfscanf,
        b"CFStringCreateWithFormat" => crate::objcbridge::fmt_cfstring_create_with_format,
        b"CFStringAppendFormat" => crate::objcbridge::fmt_cfstring_append_format,
        b"open" => crate::sysbridge::sys_open,
        b"open_nocancel" => crate::sysbridge::sys_open_nocancel,
        b"openat" => crate::sysbridge::sys_openat,
        b"openat_nocancel" => crate::sysbridge::sys_openat_nocancel,
        b"open_dprotected_np" => crate::sysbridge::sys_open_dprotected_np,
        b"openat_dprotected_np" => crate::sysbridge::sys_openat_dprotected_np,
        b"guarded_open_np" => crate::sysbridge::sys_guarded_open_np,
        b"udivti3" => crate::sysbridge::sys_udivti3,
        b"umodti3" => crate::sysbridge::sys_umodti3,
        b"udivmodti4" => crate::sysbridge::sys_udivmodti4,
        b"divti3" => crate::sysbridge::sys_divti3,
        b"modti3" => crate::sysbridge::sys_modti3,
        b"clzti2" => crate::sysbridge::sys_clzti2,
        b"fixdfti" => crate::sysbridge::sys_fixdfti,
        b"fixsfti" => crate::sysbridge::sys_fixsfti,
        b"fixunsdfti" => crate::sysbridge::sys_fixunsdfti,
        b"fixunssfti" => crate::sysbridge::sys_fixunssfti,
        b"feclearexcept" => crate::sysbridge::sys_feclearexcept,
        b"feraiseexcept" => crate::sysbridge::sys_feraiseexcept,
        b"fetestexcept" => crate::sysbridge::sys_fetestexcept,
        b"fegetexceptflag" => crate::sysbridge::sys_fegetexceptflag,
        b"fesetexceptflag" => crate::sysbridge::sys_fesetexceptflag,
        b"fegetround" => crate::sysbridge::sys_fegetround,
        b"fesetround" => crate::sysbridge::sys_fesetround,
        b"fegetenv" => crate::sysbridge::sys_fegetenv,
        b"fesetenv" => crate::sysbridge::sys_fesetenv,
        b"feholdexcept" => crate::sysbridge::sys_feholdexcept,
        b"feupdateenv" => crate::sysbridge::sys_feupdateenv,
        b"guarded_open_dprotected_np" => crate::sysbridge::sys_guarded_open_dprotected_np,
        b"fcntl" => crate::sysbridge::sys_fcntl,
        b"fcntl_nocancel" => crate::sysbridge::sys_fcntl_nocancel,
        b"ioctl" => crate::sysbridge::sys_ioctl,
        b"sem_open" => crate::sysbridge::sys_sem_open,
        b"shm_open" => crate::sysbridge::sys_shm_open,
        b"semctl" => crate::sysbridge::sys_semctl,
        b"ulimit" => crate::sysbridge::sys_ulimit,
        b"mmap" => crate::sysbridge::sys_mmap,
        b"munmap" => crate::sysbridge::sys_munmap,
        b"mprotect" => crate::sysbridge::sys_mprotect,
        b"madvise" => crate::sysbridge::sys_madvise,
        b"vm_allocate" => crate::sysbridge::sys_vm_allocate,
        b"vm_deallocate" => crate::sysbridge::sys_vm_deallocate,
        b"vm_protect" => crate::sysbridge::sys_vm_protect,
        b"setjmp" => crate::sysbridge::sys_setjmp,
        b"_setjmp" => crate::sysbridge::sys_u_setjmp,
        b"sigsetjmp" => crate::sysbridge::sys_sigsetjmp,
        b"longjmp" => crate::sysbridge::sys_longjmp,
        b"_longjmp" => crate::sysbridge::sys_u_longjmp,
        b"siglongjmp" => crate::sysbridge::sys_siglongjmp,
        b"syscall" => crate::sysbridge::sys_syscall,
        b"fork" => crate::sysbridge::sys_fork,
        b"execve" => crate::sysbridge::sys_execve,
        b"execv" => crate::sysbridge::sys_execv,
        b"execvp" => crate::sysbridge::sys_execvp,
        b"execvP" => crate::sysbridge::sys_execv_p,
        b"execl" => crate::sysbridge::sys_execl,
        b"execle" => crate::sysbridge::sys_execle,
        b"execlp" => crate::sysbridge::sys_execlp,
        b"posix_spawn" => crate::sysbridge::sys_posix_spawn,
        b"posix_spawnp" => crate::sysbridge::sys_posix_spawnp,
        b"system" => crate::sysbridge::sys_system,
        b"popen" => crate::sysbridge::sys_popen,
        b"pclose" => crate::sysbridge::sys_pclose,
        b"pthread_key_create" => crate::sysbridge::sys_pthread_key_create,
        b"pthread_key_delete" => crate::sysbridge::sys_pthread_key_delete,
        b"pthread_key_init_np" => crate::sysbridge::sys_pthread_key_init_np,
        b"dispatch_main" => crate::sysbridge::sys_dispatch_main,
        b"glob" => crate::sysbridge::sys_glob,
        b"globfree" => crate::sysbridge::sys_globfree,
        b"pthread_setspecific" => crate::sysbridge::sys_pthread_setspecific,
        b"pthread_getspecific" => crate::sysbridge::sys_pthread_getspecific,
        b"pthread_create" => crate::sysbridge::sys_pthread_create,
        b"pthread_exit" => crate::sysbridge::sys_pthread_exit,
        b"pthread_testcancel" => crate::sysbridge::sys_pthread_testcancel,
        b"pthread_cancel" => crate::sysbridge::sys_pthread_cancel,
        b"pthread_setcancelstate" => crate::sysbridge::sys_pthread_setcancelstate,
        b"pthread_setcanceltype" => crate::sysbridge::sys_pthread_setcanceltype,
        b"Block_copy" => crate::blocks::block_special_copy,
        b"Block_object_assign" => crate::blocks::block_special_object_assign,
        _ => return None,
    };
    Some(f)
}

// ---- the host libraries and their exports ----

/// One synthesized library's crossings.
struct BrLib {
    api: &'static ApiLibrary,
    handle: AtomicUsize,
    fns: Box<[AtomicPtr<BridgeFn>]>,
    next: *const BrLib,
}

static G_BR_LIBS: AtomicPtr<BrLib> = AtomicPtr::new(core::ptr::null_mut());
static G_BR_MADE: AtomicPtr<BridgeFn> = AtomicPtr::new(core::ptr::null_mut());
static G_BR_LIBS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);
static G_BR_FN_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);
static G_BR_HOST_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Runs `f` under `m`.
fn locked_by<T>(m: &crate::util::RacyCell<libc::pthread_mutex_t>, f: impl FnOnce() -> T) -> T {
    // SAFETY: a static initialised mutex, unlocked by the same thread.
    unsafe {
        libc::pthread_mutex_lock(m.get());
        let r = f();
        libc::pthread_mutex_unlock(m.get());
        r
    }
}

/// Port of C `ocerz_bridge_postfork_child` (src/bridge.c:4326).
pub fn bridge_postfork_child() {
    // SAFETY: the child has one thread.
    unsafe {
        *G_BR_LIBS_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER;
        *G_BR_FN_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER;
        *G_BR_HOST_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER;
    }
}

fn br_libs() -> impl Iterator<Item = &'static BrLib> {
    // SAFETY: published libraries are never freed.
    let first = unsafe { G_BR_LIBS.load(Acquire).as_ref() };
    // SAFETY: the same.
    core::iter::successors(first, |l| unsafe { l.next.as_ref() })
}

/// # Safety
///
/// `api` a parsed library.
unsafe fn entries(api: &ApiLibrary) -> &'static [ApiEntry] {
    if api.nentries <= 0 {
        return &[];
    }
    // SAFETY: per the contract.
    unsafe { core::slice::from_raw_parts(api.entries, api.nentries as usize) }
}

fn br_lib(api: &'static ApiLibrary) -> &'static BrLib {
    let find = || br_libs().find(|l| core::ptr::eq(l.api, api));
    if let Some(l) = find() {
        return l;
    }
    locked_by(&G_BR_LIBS_LOCK, || {
        find().unwrap_or_else(|| {
            let n = (api.nentries.max(0) as usize).max(1);
            let lib = Box::into_raw(Box::new(BrLib {
                api,
                handle: AtomicUsize::new(0),
                fns: (0..n).map(|_| AtomicPtr::new(core::ptr::null_mut())).collect(),
                next: G_BR_LIBS.load(Relaxed),
            }));
            G_BR_LIBS.store(lib, Release);
            // SAFETY: just published, never freed.
            unsafe { &*lib }
        })
    })
}

const NSIG: i32 = 32;

/// Says which host signal dispositions opening a library changed.
fn br_note_stolen_signals(before: &[libc::sigaction], install_name: &str) {
    for (sig, old) in before.iter().enumerate().skip(1) {
        // SAFETY: a local structure.
        unsafe {
            let mut now: libc::sigaction = core::mem::zeroed();
            if libc::sigaction(sig as i32, core::ptr::null(), &raw mut now) != 0 {
                continue;
            }
            if now.sa_sigaction != old.sa_sigaction || now.sa_flags != old.sa_flags {
                diag!("ocerz: bridge: opening {install_name} changed the host disposition of signal {sig}\n");
            }
        }
    }
}

/// Opens the host library for `install_name`.  With the host lock.
///
/// # Safety
///
/// `install_name` a C string.
unsafe fn br_open(install_name: *const c_char) -> usize {
    // SAFETY: per the contract.
    unsafe {
        let name = cstr_bytes(install_name);
        if name == BRIDGE_LIBSYSTEM.to_bytes() {
            return libc::RTLD_DEFAULT as usize;
        }
        let contains = |part: &[u8]| name.windows(part.len()).any(|w| w == part);
        let before: Vec<libc::sigaction> = (0..NSIG)
            .map(|sig| {
                let mut a: libc::sigaction = core::mem::zeroed();
                if sig > 0 {
                    libc::sigaction(sig, core::ptr::null(), &raw mut a);
                }
                a
            })
            .collect();
        if contains(b".framework/") {
            br_identify_corefoundation();
        }
        let hook = G_BR_HOST_OPEN.load(Acquire);
        let mut h = if hook.is_null() {
            core::ptr::null_mut()
        } else {
            host_fn::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(hook.cast())(install_name)
        };
        if h.is_null() {
            h = libc::dlopen(install_name, libc::RTLD_LAZY | libc::RTLD_LOCAL | libc::RTLD_NOLOAD);
        }
        if h.is_null() {
            h = libc::dlopen(install_name, libc::RTLD_LAZY | libc::RTLD_LOCAL);
        }
        if h.is_null() {
            ocerz_log!(
                "bridge: host library {} will not open: {}\n",
                String::from_utf8_lossy(name),
                crate::util::cs(libc::dlerror())
            );
            return 0;
        }
        br_note_stolen_signals(&before, &String::from_utf8_lossy(name));
        if contains(b"/AppKit.framework/") {
            br_appkit_compat();
        }
        h as usize
    }
}

/// Port of C `ocerz_bridge_host_library` (src/bridge.c:4040): the host's library behind a synthesized one.
///
/// # Safety
///
/// `install_name` null or a C string.
pub unsafe fn bridge_host_library(install_name: *const c_char) -> *mut c_void {
    // SAFETY: per the contract; a parsed library lives for ever.
    let Some(api) = (unsafe { crate::apidb::apidb_library(install_name).as_ref() }) else {
        return core::ptr::null_mut();
    };
    let lib = br_lib(api);
    let mut h = lib.handle.load(Acquire);
    if h == 0 {
        h = locked_by(&G_BR_HOST_LOCK, || {
            let mut h = lib.handle.load(Acquire);
            if h == 0 {
                // SAFETY: per the contract.
                h = unsafe { br_open(install_name) };
                lib.handle.store(h, Release);
            }
            h
        });
    }
    h as *mut c_void
}

/// A program that embeds ocerz may answer a symbol itself, ahead of the library.  Rebinding the embedder's own imports
/// changes nothing here, since a bridged call reaches the host only through this lookup.
static G_BR_HOST_SYM: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_bridge_set_host_symbol` (src/bridge.c:4089).
///
/// # Safety
///
/// `sym` callable for the life of the process.
pub unsafe fn bridge_set_host_symbol(sym: Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>) {
    G_BR_HOST_SYM.store(sym.map_or(core::ptr::null_mut(), |f| f as *mut ()), Release);
}

/// Port of C `ocerz_bridge_host_symbol` (src/bridge.c:4094).
///
/// # Safety
///
/// Both null or C strings.
pub unsafe fn bridge_host_symbol(install_name: *const c_char, host_sym: *const c_char) -> *mut c_void {
    if host_sym.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: per the contract.
    unsafe {
        let hook = G_BR_HOST_SYM.load(Acquire);
        if !hook.is_null() {
            let own = host_fn::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(hook.cast())(host_sym);
            if !own.is_null() {
                return own;
            }
        }
        let h = bridge_host_library(install_name);
        let found = if h.is_null() { h } else { libc::dlsym(h, host_sym) };
        if found.is_null() && !h.is_null() {
            br_own_symbol(cstr_bytes(host_sym))
        } else {
            found
        }
    }
}

/// The host functions the databases name that ocerz provides itself (complexdiv.rs).  C found them with dlsym, which
/// searches the executable; a Rust executable exports none of its symbols.
fn br_own_symbol(name: &[u8]) -> *mut c_void {
    match name {
        b"__divdc3" => crate::complexdiv::__divdc3 as *mut c_void,
        b"__divsc3" => crate::complexdiv::__divsc3 as *mut c_void,
        _ => core::ptr::null_mut(),
    }
}

/// The guest stack slot System V passes argument argpos in, counted from the first above the return address, or `None`
/// when it has a register or a structure passed by value comes before it.
fn br_stack_slot(sig: &AbiSig, argpos: i32) -> Option<u64> {
    if argpos < 0 || argpos >= sig.nargs || sig.arg[argpos as usize] as u8 != b'p' || sig.ret as u8 == b'{' {
        return None;
    }
    let (mut ints, mut fps, mut slot) = (0, 0, 0);
    for i in 0..=argpos as usize {
        let c = sig.arg[i] as u8;
        if c == b'{' || c == b'D' {
            return None;
        }
        let spilled = if c == b'f' || c == b'd' {
            fps += 1;
            fps > 8
        } else {
            ints += 1;
            ints > 6
        };
        if i == argpos as usize {
            return spilled.then_some(slot);
        }
        slot += u64::from(spilled);
    }
    None
}

fn br_int_register(sig: &AbiSig, argpos: i32) -> Option<u32> {
    const REGS: [u32; 6] = [RDI, RSI, RDX, RCX, R8, R9];
    if argpos < 0 || argpos >= sig.nargs || sig.arg[argpos as usize] as u8 != b'p' || sig.ret as u8 == b'{' {
        return None;
    }
    let mut n = 0;
    for &c in &sig.arg[..argpos as usize] {
        let c = c as u8;
        if c == b'{' {
            return None;
        }
        if c != b'f' && c != b'd' {
            n += 1;
        }
    }
    REGS.get(n).copied()
}

/// # Safety
///
/// `e` an fn record of `api`.
unsafe fn br_bind_structs(api: &'static ApiLibrary, e: &ApiEntry, func: &mut BridgeFn) -> bool {
    let shapes: &'static [ApiShape] = if api.nshapes > 0 {
        // SAFETY: a parsed library's shapes live for ever.
        unsafe { core::slice::from_raw_parts(api.shapes, api.nshapes as usize) }
    } else {
        &[]
    };
    for a in e.structs.iter().take(e.nstructs.max(0) as usize) {
        let reg = br_int_register(&func.parsed, a.argpos);
        let slot = if reg.is_none() {
            br_stack_slot(&func.parsed, a.argpos)
        } else {
            None
        };
        if reg.is_none() && slot.is_none() {
            ocerz_log!(
                "bridge: {} converts a {} in argument {}, which its signature {} does not place in a register or a \
                 stack slot\n",
                text(func.sym),
                text(a.shape),
                a.argpos,
                text(func.sig)
            );
            return false;
        }
        // SAFETY: C strings of the library.
        let versions: Vec<&'static ApiShape> = shapes
            .iter()
            .filter(|s| unsafe { cstr_bytes(s.name) == cstr_bytes(a.shape) })
            .collect();
        if versions.is_empty() {
            ocerz_log!(
                "bridge: {} converts a {}, which {} describes in no version\n",
                text(func.sym),
                text(a.shape),
                text(api.path)
            );
            return false;
        }
        func.structs.push(BrStructBinding {
            reg,
            slot: slot.unwrap_or(0),
            shape: a.shape,
            versions,
        });
    }
    true
}

fn br_bind_inplace(e: &ApiEntry, func: &mut BridgeFn) -> bool {
    for a in e.inplace.iter().take(e.ninplace.max(0) as usize) {
        let Some(reg) = br_int_register(&func.parsed, a.argpos) else {
            ocerz_log!(
                "bridge: {} converts a function in argument {} in place, which its signature {} does not place in a \
                 register\n",
                text(func.sym),
                a.argpos,
                text(func.sig)
            );
            return false;
        };
        func.inplace.push(BrInplaceBinding {
            reg,
            offset: a.offset,
            sig: a.sig,
        });
    }
    true
}

/// The host calls that can wait in the kernel until a signal interrupts them, by name before any $ variant.  XNU
/// restarts the first kind when the handler asked for SA_RESTART; the others return EINTR (poll, select, kevent, the
/// sleeps) or a spurious wakeup (pthread_cond_wait) whatever it asked.
fn br_waits(host: &[u8]) -> u8 {
    const RESTART: [&str; 18] = [
        "read", "write", "readv", "writev", "pread", "pwrite", "recv", "recvfrom", "recvmsg", "send", "sendto",
        "sendmsg", "accept", "wait", "waitpid", "wait3", "wait4", "",
    ];
    const WAITS: [&str; 18] = [
        "poll",
        "select",
        "pselect",
        "kevent",
        "kevent64",
        "nanosleep",
        "usleep",
        "sleep",
        "pause",
        "sigsuspend",
        "sem_wait",
        "connect",
        "flock",
        "fcntl",
        "msgrcv",
        "msgsnd",
        "pthread_cond_wait",
        "pthread_cond_timedwait",
    ];
    let base = host.split(|&c| c == b'$').next().unwrap_or(host);
    if base.is_empty() {
        BR_WAITS_NOT
    } else if RESTART.iter().any(|w| w.as_bytes() == base) {
        BR_WAITS_RESTART
    } else if WAITS.iter().any(|w| w.as_bytes() == base) {
        BR_WAITS
    } else {
        BR_WAITS_NOT
    }
}

/// The crossing of entry `e`, or null when it cannot be made.  With the fn lock.
///
/// # Safety
///
/// `e` an fn or special record of `api`.
unsafe fn br_make(api: &'static ApiLibrary, e: &ApiEntry) -> *mut BridgeFn {
    let none = core::ptr::null_mut();
    let mut func = BridgeFn {
        lib: api.install_name,
        sym: e.export_name,
        host: core::ptr::null(),
        sig: core::ptr::null(),
        special: None,
        addr: core::ptr::null_mut(),
        parsed: Box::default(),
        register_only: false,
        structs: Vec::new(),
        inplace: Vec::new(),
        calls: AtomicU64::new(0),
        waits: BR_WAITS_NOT,
        cancels: false,
        keeps_ah: AtomicI8::new(0),
        next: core::ptr::null(),
    };
    // SAFETY: the record's strings are C strings of the library.
    unsafe {
        if e.kind == ApiKind::Special {
            func.special = br_handler(cstr_bytes(e.handler));
            if func.special.is_none() {
                ocerz_log!(
                    "bridge: {} asks for the handler {}, which ocerz does not have\n",
                    text(func.sym),
                    text(e.handler)
                );
                return none;
            }
        } else {
            func.host = e.host;
            func.sig = e.sig;
            func.addr = bridge_host_symbol(api.install_name, e.host);
            if func.addr.is_null() {
                ocerz_log!(
                    "bridge: {} wants host {}, which does not resolve\n",
                    text(func.sym),
                    text(func.host)
                );
                return none;
            }
            if crate::abi::abi_parse(func.sig, &raw mut *func.parsed) != OK {
                ocerz_log!(
                    "bridge: {} is declared {}, which the abi engine will not take\n",
                    text(func.sym),
                    if func.sig.is_null() {
                        "(nothing)".into()
                    } else {
                        text(func.sig)
                    }
                );
                return none;
            }
            if !br_bind_structs(api, e, &mut func) || !br_bind_inplace(e, &mut func) {
                return none;
            }
            func.register_only = crate::abi::abi_register_only(&raw const *func.parsed) != 0;
            func.waits = br_waits(cstr_bytes(func.host));
            let nocancel = |s: *const c_char| cstr_bytes(s).windows(9).any(|w| w == b"$NOCANCEL");
            func.cancels = func.waits != BR_WAITS_NOT && !nocancel(func.sym) && !nocancel(func.host);
        }
    }
    func.next = G_BR_MADE.load(Relaxed);
    let made = Box::into_raw(Box::new(func));
    G_BR_MADE.store(made, Release);
    made
}

/// The "cannot be made" answer in a library's table.
fn br_none() -> *mut BridgeFn {
    core::ptr::without_provenance_mut(1)
}

/// Port of C `ocerz_bridge_lookup` (src/bridge.c:4262): the crossing of export `sym` of `lib`, or null.
///
/// # Safety
///
/// Both null or C strings.
pub unsafe fn bridge_lookup(lib: *const c_char, sym: *const c_char) -> *const BridgeFn {
    let none = core::ptr::null();
    if lib.is_null() || sym.is_null() {
        return none;
    }
    // SAFETY: per the contract; libraries and their records live for ever.
    unsafe {
        let Some(api) = crate::apidb::apidb_library(lib).as_ref() else {
            return none;
        };
        let e = crate::apidb::apidb_find(api, sym);
        let Some(e) = e.as_ref() else { return none };
        if e.kind != ApiKind::Fn && e.kind != ApiKind::Special {
            return none;
        }
        let bl = br_lib(api);
        let k = core::ptr::from_ref(e).offset_from(entries(api).as_ptr()) as usize;
        let slot = &bl.fns[k];
        let mut func = slot.load(Acquire);
        if func.is_null() {
            func = locked_by(&G_BR_FN_LOCK, || {
                let mut func = slot.load(Acquire);
                if func.is_null() {
                    func = br_make(api, e);
                    if func.is_null() {
                        func = br_none();
                    }
                    slot.store(func, Release);
                }
                func
            });
        }
        if func == br_none() { none } else { func }
    }
}

// ---- making the crossing ----

/// OCERZ_BRIDGELOG: 0 off, 1 calls, 2 calls and returns.
fn br_logging() -> i32 {
    static LEVEL: OnceLock<i32> = OnceLock::new();
    *LEVEL.get_or_init(|| {
        getenv(c"OCERZ_BRIDGELOG").map_or(0, |e| {
            // SAFETY: a C string.
            if unsafe { libc::atoi(e.as_ptr()) } >= 2 { 2 } else { 1 }
        })
    })
}

/// Points each shaped structure argument at a copy whose functions are bound to callbacks.
///
/// # Safety
///
/// `cpu` at the call; `copies` outlive it.
unsafe fn br_convert_structs(func: &BridgeFn, cpu: *mut Cpu, copies: &mut [[u64; 16]; 2]) {
    for (b, copy) in func.structs.iter().zip(copies) {
        // SAFETY: per the contract; the guest's structure.
        unsafe {
            let at = if b.reg.is_none() {
                arg(cpu, RSP) + 8 + 8 * b.slot
            } else {
                0
            };
            let gptr = b.reg.map_or_else(|| ld(at, 8), |r| arg(cpu, r));
            if gptr == 0 || crate::abi::abi_is_guest_code(gptr) == 0 {
                continue;
            }
            let version = ld(gptr, 8);
            let shape = b
                .versions
                .iter()
                .find(|s| s.version == version)
                .or_else(|| b.versions.iter().find(|s| s.version == u64::from(version as u32)));
            let Some(shape) = shape else {
                unimplemented(format_args!(
                    "{} was handed a {} of version {version}, which ocerz cannot convert",
                    text(func.sym),
                    text(b.shape)
                ));
            };
            for w in 0..shape.words as usize {
                let mut v = ld(gptr + 8 * w as u64, 8);
                if !shape.word[w].is_null() && crate::abi::abi_callback_convert(v, shape.word[w], &raw mut v) != OK {
                    unimplemented(format_args!(
                        "{} could not bind guest function {} in word {w} of its {}",
                        text(func.sym),
                        Hx(ld(gptr + 8 * w as u64, 8)),
                        text(shape.name)
                    ));
                }
                copy[w] = v;
            }
            let p = gaddr(copy.as_ptr().cast());
            match b.reg {
                None => ocerz_st(at, 8, p),
                Some(r) => set(cpu, r, p),
            }
        }
    }
}

/// A function word converted in place for the length of a call.
struct Swap {
    at: u64,
    guest: u64,
    native: u64,
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn br_convert_inplace(func: &BridgeFn, cpu: *mut Cpu) -> Vec<Swap> {
    let mut swaps = Vec::new();
    for b in &func.inplace {
        // SAFETY: per the contract; the guest's structure.
        unsafe {
            let base = arg(cpu, b.reg);
            if base == 0 {
                continue;
            }
            let at = base + u64::from(b.offset);
            let guest = ld(at, 8);
            let mut native = guest;
            if guest == 0 || crate::abi::abi_is_guest_code(guest) == 0 {
                continue;
            }
            if crate::abi::abi_callback_convert(guest, b.sig, &raw mut native) != OK {
                unimplemented(format_args!(
                    "{} could not bind guest function {}, {} bytes into its argument",
                    text(func.sym),
                    Hx(guest),
                    b.offset
                ));
            }
            ocerz_st(at, 8, native);
            swaps.push(Swap { at, guest, native });
        }
    }
    swaps
}

/// # Safety
///
/// `cpu` at the call of `func`.
#[inline(never)]
unsafe fn br_cross_structs(func: &BridgeFn, cpu: *mut Cpu) -> i32 {
    let mut outer = NO_FRAME;
    let mut copies = [[0u64; 16]; 2];
    // SAFETY: per the contract.
    unsafe {
        bridge_raise(&raw mut outer, func.lib, func.sym, func.sig, func.addr);
        br_convert_structs(func, cpu, &mut copies);
        let swaps = br_convert_inplace(func, cpu);
        let rc = crate::abi::abi_perform(&raw const *func.parsed, func.addr, cpu);
        for s in swaps {
            if ld(s.at, 8) == s.native {
                ocerz_st(s.at, 8, s.guest);
            }
        }
        bridge_lower(&raw const outer);
        rc
    }
}

/// # Safety
///
/// As [`br_cross_structs`].
unsafe fn br_cross(func: &BridgeFn, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; the thread's own frame.
    unsafe {
        if !func.structs.is_empty() || !func.inplace.is_empty() {
            return br_cross_structs(func, cpu);
        }
        let frame = br_frame();
        let outer = *frame;
        (*frame).lib = func.lib;
        (*frame).sym = func.sym;
        (*frame).sig = func.sig;
        (*frame).host_fn = func.addr;
        (*frame).depth = outer.depth + 1;
        let rc = if func.register_only {
            crate::abi::abi_perform_registers(&raw const *func.parsed, func.addr, cpu)
        } else {
            crate::abi::abi_perform(&raw const *func.parsed, func.addr, cpu)
        };
        *frame = outer;
        rc
    }
}

/// A call that can wait in the kernel, as native mode's ulock wait is ([`br_ulock`]): a guest signal that lands after
/// the guest's last crossing and before the wait reaches the kernel is only marked pending, and its handler would wait
/// for the call to end, as would one whose host handler restarted the wait.  The wait is marked kickable once a guest
/// signal is pending, the unstick monitor (vm.rs) interrupts it, and br_settle runs the handler.  A read or the like
/// that comes back EINTR, when every pending handler asked for SA_RESTART, is made again instead: the guest goes back
/// onto the bridge trap with its arguments and return address, where the handler's sigreturn lands, as the cache-mode
/// syscall goes back onto its syscall instruction.
///
/// # Safety
///
/// As [`br_cross_structs`].
unsafe fn br_cross_waiting(func: &BridgeFn, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (gpr, rip) = ((*cpu).gpr, (*cpu).rip);
        block_begin(cpu);
        let (rc, restart);
        if func.waits == BR_WAITS_RESTART && signal_waiting(cpu) && crate::syscall::signals_restart(cpu) != 0 {
            rc = STEP_OK as i32; // the handler first, then the call
            restart = true;
        } else {
            // The one place a guest thread can be cancelled: the host's state is enabled for this call alone.
            let mut scope = core::mem::MaybeUninit::<crate::sysbridge::CancelScope>::zeroed();
            let cancel = func.cancels && crate::sysbridge::sys_cancel_enabled() != 0;
            if cancel {
                crate::sysbridge::sys_cancel_open((*cpu).vm, cpu, scope.as_mut_ptr());
            }
            rc = br_cross(func, cpu);
            if cancel {
                let e = errno();
                crate::sysbridge::sys_cancel_close(scope.as_mut_ptr());
                set_errno(e);
            }
            restart = rc == STEP_OK as i32
                && func.waits == BR_WAITS_RESTART
                && arg(cpu, RAX) as i32 == -1
                && errno() == libc::EINTR
                && crate::syscall::signals_restart(cpu) != 0;
        }
        block_end(cpu);
        if restart {
            (*cpu).gpr = gpr;
            (*cpu).rip = rip;
        }
        rc
    }
}

/// An argument as text when it points at a printable C string (a path, a name), else "", read with vm_read_overwrite so
/// a non-pointer cannot fault.
fn br_trace_str(a: u64) -> String {
    unsafe extern "C" {
        fn vm_read_overwrite(task: u32, address: usize, size: usize, data: usize, outsize: *mut usize) -> i32;
    }
    let mut raw = [0u8; 300];
    let mut got = 0;
    // SAFETY: the kernel checks the address and writes into `raw`.
    let read = a >= 0x10000
        && unsafe {
            vm_read_overwrite(
                mach_task_self_,
                g2h(a) as usize,
                raw.len(),
                raw.as_mut_ptr() as usize,
                &raw mut got,
            ) == 0
        };
    if !read {
        return String::new();
    }
    let n = raw[..got].iter().take_while(|&&c| (0x20..0x7f).contains(&c)).count();
    if n >= 2 && n < got && raw[n] == 0 {
        format!(" \"{}\"", String::from_utf8_lossy(&raw[..n]))
    } else {
        String::new()
    }
}

/// OCERZ_BRIDGELOG_MATCH="CFBundle|stat" traces only the calls whose name contains one of the words, with the first
/// three arguments (the first two also as text when they point at a C string), the result and the caller: a trace of a
/// few APIs without slowing a game to a crawl.  OCERZ_TRACE_CHAIN adds the guest frame-pointer chain.
fn br_trace_wanted(sym: &[u8]) -> bool {
    static WORDS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    let words = WORDS.get_or_init(|| {
        getenv(c"OCERZ_BRIDGELOG_MATCH").map_or(Vec::new(), |m| {
            let m = &m.to_bytes()[..m.to_bytes().len().min(255)];
            m.split(|&c| c == b'|')
                .filter(|w| !w.is_empty())
                .take(16)
                .map(<[u8]>::to_vec)
                .collect()
        })
    });
    words.iter().any(|w| sym.windows(w.len()).any(|s| s == w))
}

/// Port of C `ocerz_bridge_invoke` (src/bridge.c:4572): answers the guest's call with `func`.
///
/// # Safety
///
/// `vm`, `cpu` at the call, `func` null or from [`bridge_lookup`].
pub unsafe fn bridge_invoke(vm: *mut Vm, cpu: *mut Cpu, func: *const BridgeFn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let Some(func) = func.as_ref() else {
            return STEP_FATAL as i32;
        };
        func.calls.fetch_add(1, Relaxed);
        let logging = br_logging();
        if logging != 0 {
            diag!(
                "ocerz: BRIDGELOG[{}] {} {} {} from {} rdi={}\n",
                libc::getpid(),
                text(func.lib),
                text(func.sym),
                if func.sig.is_null() {
                    "(nothing)".into()
                } else {
                    text(func.sig)
                },
                Hx(ld(arg(cpu, RSP), 8)),
                Hx(arg(cpu, RDI))
            );
        }
        let traced = br_trace_wanted(cstr_bytes(func.sym));
        let (a0, a1, a2) = (arg(cpu, RDI), arg(cpu, RSI), arg(cpu, RDX));
        let caller = if traced { ld(arg(cpu, RSP), 8) } else { 0 };
        let mut fp = arg(cpu, RBP);
        let shown = traced.then(|| (br_trace_str(a0), br_trace_str(a1)));

        let mut rc = match func.special {
            Some(f) => f(vm, cpu),
            None if func.waits != BR_WAITS_NOT => br_cross_waiting(func, cpu),
            None => br_cross(func, cpu),
        };
        if rc == STEP_OK as i32 && func.special.is_none() {
            rc = br_settle(vm, cpu);
        }
        if logging == 2 {
            diag!(
                "ocerz: BRIDGERET[{}] {} rax={} rdx={} rc={rc}\n",
                libc::getpid(),
                text(func.sym),
                Hx(arg(cpu, RAX)),
                Hx(arg(cpu, RDX))
            );
        }
        if let Some((ts0, ts1)) = shown {
            diag!(
                "ocerz: TRACE {}({}{ts0}, {}{ts1}, {}) -> {} from {}\n",
                text(func.sym),
                Hx(a0),
                Hx(a1),
                Hx(a2),
                Hx(arg(cpu, RAX)),
                Hx(caller)
            );
            if env_set!(c"OCERZ_TRACE_CHAIN") {
                let (lo, hi) = (crate::mem::ARENA_LO.load(Relaxed), crate::mem::ARENA_HI.load(Relaxed));
                let mut line = String::from("ocerz:   chain:");
                let mut d = 0;
                while d < 12 && fp >= lo && fp < hi {
                    line += &format!(" {}", Hx(ld(fp + 8, 8)));
                    fp = ld(fp, 8);
                    d += 1;
                }
                diag!("{line}\n");
            }
        }
        rc
    }
}

/// Port of C `ocerz_bridge_report` (src/bridge.c:4622): OCERZ_BRIDGESTAT's table.
pub fn bridge_report() {
    // SAFETY: published descriptors are never freed.
    let first = unsafe { G_BR_MADE.load(Acquire).as_ref() };
    // SAFETY: the same.
    let made = core::iter::successors(first, |f| unsafe { f.next.as_ref() });
    let declared: usize = br_libs()
        // SAFETY: a parsed library.
        .map(|l| {
            // SAFETY: the table of a library in the static list.
            unsafe { entries(l.api) }
                .iter()
                .filter(|e| matches!(e.kind, ApiKind::Fn | ApiKind::Special))
                .count()
        })
        .sum();
    let mut rows: Vec<(u64, &BridgeFn)> = made.map(|f| (f.calls.load(Relaxed), f)).collect();
    rows.sort_by_key(|r| core::cmp::Reverse(r.0));
    let total: u64 = rows.iter().map(|r| r.0).sum();
    let used = rows.iter().filter(|r| r.0 != 0).count();
    // SAFETY: getpid(2).
    let pid = unsafe { libc::getpid() };
    diag!("ocerz: BRIDGESTAT[{pid}] crossings={total} over {used} of {declared} bridged export(s)\n");
    let (mut in_block, mut trapped) = (0, 0);
    // SAFETY: locals.
    unsafe { crate::vdylib::vdylib_ways(&raw mut in_block, &raw mut trapped) };
    diag!(
        "ocerz: BRIDGESTAT[{pid}] stubs entered from inside a translated block: {in_block}, by the trap: {trapped}\n"
    );
    for (i, (calls, f)) in rows.iter().take(used).enumerate() {
        diag!(
            "ocerz: BRIDGESTAT[{pid}]   #{:2} {:<26} {calls:14}  {:6.2}%\n",
            i + 1,
            text(f.sym),
            if total != 0 {
                100.0 * *calls as f64 / total as f64
            } else {
                0.0
            }
        );
    }
}
