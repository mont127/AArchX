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

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::abi::AbiSig;
use crate::apidb::ApiEntry;
use crate::apidb::ApiLibrary;
use crate::apidb::ApiShape;
use crate::cpu::Cpu;
use crate::vm::Vm;

/// C `OCERZ_BRIDGE_LIBSYSTEM`.
pub const BRIDGE_LIBSYSTEM: &core::ffi::CStr = c"/usr/lib/libSystem.B.dylib";

/// C `OCERZ_BRIDGE_COREFOUNDATION`.
pub const BRIDGE_COREFOUNDATION: &core::ffi::CStr =
    c"/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation";

/// C `OCERZ_BRIDGE_PROCESS_PATH_VAR`.
pub const BRIDGE_PROCESS_PATH_VAR: &core::ffi::CStr = c"CFProcessPath";

/// C `OcerzBridgeFrame` (bridge.h:126).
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

const _: () = {
    assert!(core::mem::offset_of!(BridgeFrame, lib) == 0);
    assert!(core::mem::offset_of!(BridgeFrame, sym) == 8);
    assert!(core::mem::offset_of!(BridgeFrame, sig) == 16);
    assert!(core::mem::offset_of!(BridgeFrame, host_fn) == 24);
    assert!(core::mem::offset_of!(BridgeFrame, depth) == 32);
    assert!(core::mem::offset_of!(BridgeFrame, level) == 40);
    assert!(core::mem::offset_of!(BridgeFrame, around) == 48);
    assert!(core::mem::size_of::<BridgeFrame>() == 56);
    assert!(core::mem::align_of::<BridgeFrame>() == 8);
};

impl Default for BridgeFrame {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): C macro BR_NONE = ( ( struct OcerzBridgeFn * ) ( uintptr_t ) 1 ) (src/bridge.c:415)

/// C `BrStructBinding` (bridge.c:417).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrStructBinding {
    pub argpos: i32,
    pub reg: i32,
    pub slot: i32,
    pub shape: *const c_char,
    pub versions: *mut *const ApiShape,
    pub nversions: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(BrStructBinding, argpos) == 0);
    assert!(core::mem::offset_of!(BrStructBinding, reg) == 4);
    assert!(core::mem::offset_of!(BrStructBinding, slot) == 8);
    assert!(core::mem::offset_of!(BrStructBinding, shape) == 16);
    assert!(core::mem::offset_of!(BrStructBinding, versions) == 24);
    assert!(core::mem::offset_of!(BrStructBinding, nversions) == 32);
    assert!(core::mem::size_of::<BrStructBinding>() == 40);
    assert!(core::mem::align_of::<BrStructBinding>() == 8);
};

impl Default for BrStructBinding {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `BrInplaceBinding` (bridge.c:426).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrInplaceBinding {
    pub reg: i32,
    pub offset: u32,
    pub sig: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(BrInplaceBinding, reg) == 0);
    assert!(core::mem::offset_of!(BrInplaceBinding, offset) == 4);
    assert!(core::mem::offset_of!(BrInplaceBinding, sig) == 8);
    assert!(core::mem::size_of::<BrInplaceBinding>() == 16);
    assert!(core::mem::align_of::<BrInplaceBinding>() == 8);
};

impl Default for BrInplaceBinding {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzBridgeFn` (bridge.c:432).
#[repr(C)]
#[derive(Debug)]
pub struct BridgeFn {
    pub lib: *const c_char,
    pub sym: *const c_char,
    pub host: *const c_char,
    pub sig: *const c_char,
    pub special: Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32>,
    pub addr: *mut c_void,
    pub parsed: AbiSig,
    pub register_only: i32,
    pub nstructs: i32,
    pub structs: [BrStructBinding; 2],
    pub ninplace: i32,
    pub inplace: [BrInplaceBinding; 4],
    pub calls: u64,
    pub waits: i32,
    pub cancels: i32,
    pub keeps_ah: AtomicU64,
    pub next: *mut BridgeFn,
}

const _: () = {
    assert!(core::mem::offset_of!(BridgeFn, lib) == 0);
    assert!(core::mem::offset_of!(BridgeFn, sym) == 8);
    assert!(core::mem::offset_of!(BridgeFn, host) == 16);
    assert!(core::mem::offset_of!(BridgeFn, sig) == 24);
    assert!(core::mem::offset_of!(BridgeFn, special) == 32);
    assert!(core::mem::offset_of!(BridgeFn, addr) == 40);
    assert!(core::mem::offset_of!(BridgeFn, parsed) == 48);
    assert!(core::mem::offset_of!(BridgeFn, register_only) == 1500);
    assert!(core::mem::offset_of!(BridgeFn, nstructs) == 1504);
    assert!(core::mem::offset_of!(BridgeFn, structs) == 1512);
    assert!(core::mem::offset_of!(BridgeFn, ninplace) == 1592);
    assert!(core::mem::offset_of!(BridgeFn, inplace) == 1600);
    assert!(core::mem::offset_of!(BridgeFn, calls) == 1664);
    assert!(core::mem::offset_of!(BridgeFn, waits) == 1672);
    assert!(core::mem::offset_of!(BridgeFn, cancels) == 1676);
    assert!(core::mem::offset_of!(BridgeFn, keeps_ah) == 1680);
    assert!(core::mem::offset_of!(BridgeFn, next) == 1688);
    assert!(core::mem::size_of::<BridgeFn>() == 1696);
    assert!(core::mem::align_of::<BridgeFn>() == 8);
};

impl Default for BridgeFn {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ocerz_bridge_fn_keeps_ah` (src/bridge.c:460).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_fn_keeps_ah(cfn: *const BridgeFn) -> i32 {
    todo!("port ocerz_bridge_fn_keeps_ah")
}

/// C `BrLib` (bridge.c:475).
#[repr(C)]
#[derive(Debug)]
pub struct BrLib {
    pub api: *const ApiLibrary,
    pub handle: AtomicU64,
    pub fns: *mut AtomicU64,
    pub next: *mut BrLib,
}

const _: () = {
    assert!(core::mem::offset_of!(BrLib, api) == 0);
    assert!(core::mem::offset_of!(BrLib, handle) == 8);
    assert!(core::mem::offset_of!(BrLib, fns) == 16);
    assert!(core::mem::offset_of!(BrLib, next) == 24);
    assert!(core::mem::size_of::<BrLib>() == 32);
    assert!(core::mem::align_of::<BrLib>() == 8);
};

impl Default for BrLib {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static _Atomic(BrLib *) g_br_libs` (src/bridge.c:482).
static G_BR_LIBS: crate::util::RacyCell</* _Atomic BrLib * */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic BrLib * */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(struct OcerzBridgeFn *) g_br_made` (src/bridge.c:483).
static G_BR_MADE: crate::util::RacyCell</* _Atomic struct OcerzBridgeFn * */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic struct OcerzBridgeFn * */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_br_libs_lock` (src/bridge.c:484).
static G_BR_LIBS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static pthread_mutex_t g_br_fn_lock` (src/bridge.c:485).
static G_BR_FN_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static pthread_mutex_t g_br_host_lock` (src/bridge.c:486).
static G_BR_HOST_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `br_exitlog` (src/bridge.c:488).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_exitlog(cpu: *const Cpu, how: *const c_char) {
    todo!("port br_exitlog")
}

/// Port of C `br_exit` (src/bridge.c:506).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_exit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_exit")
}

/// Port of C `br_exit_now` (src/bridge.c:512).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_exit_now(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_exit_now")
}

/// Port of C `br_error` (src/bridge.c:518).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_error(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_error")
}

/// Port of C `br_nothing` (src/bridge.c:533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_nothing(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_nothing")
}

/// Port of C `br_rosetta_current_translated` (src/bridge.c:540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_rosetta_current_translated(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_rosetta_current_translated")
}

/// Port of C `br_rosetta_process_translated` (src/bridge.c:545).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_rosetta_process_translated(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_rosetta_process_translated")
}

/// Port of C `br_bzero` (src/bridge.c:560).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_bzero(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_bzero")
}

/// Port of C `br_abort` (src/bridge.c:571).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_abort(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_abort")
}

/// Port of C `br_stack_chk_fail` (src/bridge.c:582).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_stack_chk_fail(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_stack_chk_fail")
}

/// Port of C `br_tlv_bootstrap` (src/bridge.c:589).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_tlv_bootstrap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_tlv_bootstrap")
}

/// Port of C `br_chkstk` (src/bridge.c:607).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_chkstk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_chkstk")
}

/// C `BR_THUNK_MAX` (src/bridge.c:620).
const BR_THUNK_MAX: u64 = 128u64;

/// C `BR_THUNK_STRIDE` (src/bridge.c:621).
const BR_THUNK_STRIDE: u64 = 16u64;

/// C `BR_THUNK_SLOT` (src/bridge.c:622).
const BR_THUNK_SLOT: u64 = 0x800u64;

/// C `BrThunk` (bridge.c:624).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrThunk {
    pub fn_: *const c_void,
    pub name: *const c_char,
    pub notation: *const c_char,
    pub sig: *mut AbiSig,
}

const _: () = {
    assert!(core::mem::offset_of!(BrThunk, fn_) == 0);
    assert!(core::mem::offset_of!(BrThunk, name) == 8);
    assert!(core::mem::offset_of!(BrThunk, notation) == 16);
    assert!(core::mem::offset_of!(BrThunk, sig) == 24);
    assert!(core::mem::size_of::<BrThunk>() == 32);
    assert!(core::mem::align_of::<BrThunk>() == 8);
};

impl Default for BrThunk {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static BrThunk[128] g_br_thunks` (src/bridge.c:631).
static G_BR_THUNKS: crate::util::RacyCell<[BrThunk; 128]> =
    // SAFETY: all-zero bytes are a valid `[BrThunk; 128]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned int) g_br_thunks_n` (src/bridge.c:632).
static G_BR_THUNKS_N: crate::util::RacyCell<AtomicU32> =
    // SAFETY: all-zero bytes are a valid `AtomicU32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(uint64_t) g_br_thunk_page` (src/bridge.c:633).
static G_BR_THUNK_PAGE: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_br_thunk_lock` (src/bridge.c:634).
static G_BR_THUNK_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `br_thunk_page_locked` (src/bridge.c:636).
fn br_thunk_page_locked() -> u64 {
    todo!("port br_thunk_page_locked")
}

/// Port of C `ocerz_bridge_native_thunk` (src/bridge.c:667).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_native_thunk(fn_: *const c_void, name: *const c_char, notation: *const c_char) -> u64 {
    todo!("port ocerz_bridge_native_thunk")
}

/// Port of C `ocerz_bridge_thunk_trap` (src/bridge.c:699).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_thunk_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_bridge_thunk_trap")
}

/// C `BR_ZONE_WORDS` (src/bridge.c:716).
const BR_ZONE_WORDS: u64 = 25u64;

/// C `BR_ZONE_VERSION_WORD` (src/bridge.c:717).
const BR_ZONE_VERSION_WORD: u64 = 13u64;

/// C `BR_ZONE_VERSION_CAP` (src/bridge.c:718).
const BR_ZONE_VERSION_CAP: u64 = 13u64;

/// C `BR_ZONE_VIEWS` (src/bridge.c:719).
const BR_ZONE_VIEWS: u64 = 32u64;

/// C `BrZoneView` (bridge.c:721).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrZoneView {
    pub view: u64,
    pub native: *mut c_void,
    pub made: [u64; 25],
}

const _: () = {
    assert!(core::mem::offset_of!(BrZoneView, view) == 0);
    assert!(core::mem::offset_of!(BrZoneView, native) == 8);
    assert!(core::mem::offset_of!(BrZoneView, made) == 16);
    assert!(core::mem::size_of::<BrZoneView>() == 216);
    assert!(core::mem::align_of::<BrZoneView>() == 8);
};

impl Default for BrZoneView {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static BrZoneView[32] g_br_views` (src/bridge.c:727).
static G_BR_VIEWS: crate::util::RacyCell<[BrZoneView; 32]> =
    // SAFETY: all-zero bytes are a valid `[BrZoneView; 32]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned int) g_br_views_n` (src/bridge.c:728).
static G_BR_VIEWS_N: crate::util::RacyCell<AtomicU32> =
    // SAFETY: all-zero bytes are a valid `AtomicU32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_br_views_lock` (src/bridge.c:729).
static G_BR_VIEWS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `br_view_find` (src/bridge.c:731).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_view_find(view: u64) -> *const BrZoneView {
    todo!("port br_view_find")
}

/// Port of C `brz_native` (src/bridge.c:740).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_native(given: *mut c_void) -> *mut c_void {
    todo!("port brz_native")
}

/// Port of C `brz_size` (src/bridge.c:746).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_size(g: *mut c_void, p: *const c_void) -> usize {
    todo!("port brz_size")
}

/// Port of C `brz_malloc` (src/bridge.c:752).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_malloc(g: *mut c_void, n: usize) -> *mut c_void {
    todo!("port brz_malloc")
}

/// Port of C `brz_calloc` (src/bridge.c:758).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_calloc(g: *mut c_void, a: usize, b: usize) -> *mut c_void {
    todo!("port brz_calloc")
}

/// Port of C `brz_valloc` (src/bridge.c:764).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_valloc(g: *mut c_void, n: usize) -> *mut c_void {
    todo!("port brz_valloc")
}

/// Port of C `brz_free` (src/bridge.c:770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_free(g: *mut c_void, p: *mut c_void) {
    todo!("port brz_free")
}

/// Port of C `brz_realloc` (src/bridge.c:776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_realloc(g: *mut c_void, p: *mut c_void, n: usize) -> *mut c_void {
    todo!("port brz_realloc")
}

/// Port of C `brz_destroy` (src/bridge.c:782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_destroy(g: *mut c_void) {
    todo!("port brz_destroy")
}

/// Port of C `brz_batch_malloc` (src/bridge.c:787).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_batch_malloc(g: *mut c_void, size: usize, results: *mut *mut c_void, n: u32) -> u32 {
    todo!("port brz_batch_malloc")
}

/// Port of C `brz_batch_free` (src/bridge.c:793).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_batch_free(g: *mut c_void, ptrs: *mut *mut c_void, n: u32) {
    todo!("port brz_batch_free")
}

/// Port of C `brz_memalign` (src/bridge.c:805).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_memalign(g: *mut c_void, align: usize, n: usize) -> *mut c_void {
    todo!("port brz_memalign")
}

/// Port of C `brz_free_definite_size` (src/bridge.c:811).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_free_definite_size(g: *mut c_void, p: *mut c_void, n: usize) {
    todo!("port brz_free_definite_size")
}

/// Port of C `brz_pressure_relief` (src/bridge.c:820).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_pressure_relief(g: *mut c_void, goal: usize) -> usize {
    todo!("port brz_pressure_relief")
}

/// Port of C `brz_claimed_address` (src/bridge.c:826).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_claimed_address(g: *mut c_void, p: *mut c_void) -> i32 {
    todo!("port brz_claimed_address")
}

/// Port of C `brz_try_free_default` (src/bridge.c:834).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_try_free_default(g: *mut c_void, p: *mut c_void) {
    todo!("port brz_try_free_default")
}

/// Port of C `brz_good_size` (src/bridge.c:843).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_good_size(g: *mut c_void, n: usize) -> usize {
    todo!("port brz_good_size")
}

/// Port of C `brz_check` (src/bridge.c:849).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_check(g: *mut c_void) -> i32 {
    todo!("port brz_check")
}

/// Port of C `brz_print` (src/bridge.c:855).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_print(g: *mut c_void, verbose: i32) {
    todo!("port brz_print")
}

/// Port of C `brz_log` (src/bridge.c:862).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_log(g: *mut c_void, address: *mut c_void) {
    todo!("port brz_log")
}

/// Port of C `brz_force_lock` (src/bridge.c:869).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_force_lock(g: *mut c_void) {
    todo!("port brz_force_lock")
}

/// Port of C `brz_force_unlock` (src/bridge.c:876).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_force_unlock(g: *mut c_void) {
    todo!("port brz_force_unlock")
}

/// Port of C `brz_statistics` (src/bridge.c:883).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_statistics(g: *mut c_void, stats: *mut libc::malloc_statistics_t) {
    todo!("port brz_statistics")
}

/// Port of C `brz_zone_locked` (src/bridge.c:888).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_zone_locked(g: *mut c_void) -> i32 {
    todo!("port brz_zone_locked")
}

/// Port of C `brz_reinit_lock` (src/bridge.c:894).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn brz_reinit_lock(g: *mut c_void) {
    todo!("port brz_reinit_lock")
}

/// C `BR_ZONE_INTROSPECT_WORD` (src/bridge.c:901).
const BR_ZONE_INTROSPECT_WORD: u64 = 12u64;

/// C `BR_ZONE_INTROSPECT_AT` (src/bridge.c:902).
const BR_ZONE_INTROSPECT_AT: u64 = 0x400u64;

/// C `BR_ZONE_INTROSPECT_WORDS` (src/bridge.c:903).
const BR_ZONE_INTROSPECT_WORDS: u64 = 17u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/bridge.c:905:14)` (bridge.c:905).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GBrIntrospectFnsT {
    pub word: i32,
    pub fn_: *const c_void,
    pub name: *const c_char,
    pub notation: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(GBrIntrospectFnsT, word) == 0);
    assert!(core::mem::offset_of!(GBrIntrospectFnsT, fn_) == 8);
    assert!(core::mem::offset_of!(GBrIntrospectFnsT, name) == 16);
    assert!(core::mem::offset_of!(GBrIntrospectFnsT, notation) == 24);
    assert!(core::mem::size_of::<GBrIntrospectFnsT>() == 32);
    assert!(core::mem::align_of::<GBrIntrospectFnsT>() == 8);
};

impl Default for GBrIntrospectFnsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/bridge.c:910
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/bridge.c:905:14)[9] g_br_introspect_fns` (src/bridge.c:910).
static G_BR_INTROSPECT_FNS: crate::util::RacyCell<[GBrIntrospectFnsT; 9]> =
    // SAFETY: all-zero bytes are a valid `[GBrIntrospectFnsT; 9]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `struct (unnamed at /Users/maitr/AArchX/src/bridge.c:922:14)` (bridge.c:922).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GBrZoneFnsT {
    pub word: i32,
    pub fn_: *const c_void,
    pub name: *const c_char,
    pub notation: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(GBrZoneFnsT, word) == 0);
    assert!(core::mem::offset_of!(GBrZoneFnsT, fn_) == 8);
    assert!(core::mem::offset_of!(GBrZoneFnsT, name) == 16);
    assert!(core::mem::offset_of!(GBrZoneFnsT, notation) == 24);
    assert!(core::mem::size_of::<GBrZoneFnsT>() == 32);
    assert!(core::mem::align_of::<GBrZoneFnsT>() == 8);
};

impl Default for GBrZoneFnsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/bridge.c:927
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/bridge.c:922:14)[14] g_br_zone_fns` (src/bridge.c:927).
static G_BR_ZONE_FNS: crate::util::RacyCell<[GBrZoneFnsT; 14]> =
    // SAFETY: all-zero bytes are a valid `[GBrZoneFnsT; 14]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `br_zone_view` (src/bridge.c:944).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_zone_view(native_zone: *mut c_void) -> u64 {
    todo!("port br_zone_view")
}

/// C `BR_ZONE_SLOTS` (src/bridge.c:992).
const BR_ZONE_SLOTS: u64 = 64u64;

/// C `static uint64_t[64] g_br_eff` (src/bridge.c:994).
static G_BR_EFF: crate::util::RacyCell<[u64; 64]> =
    // SAFETY: all-zero bytes are a valid `[u64; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_br_eff_n` (src/bridge.c:995).
static G_BR_EFF_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_br_eff_seeded` (src/bridge.c:996).
static G_BR_EFF_SEEDED: AtomicI32 = AtomicI32::new(0);

/// C `static pthread_mutex_t g_br_zones_lock` (src/bridge.c:997).
static G_BR_ZONES_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `br_zone_seed_locked` (src/bridge.c:999).
fn br_zone_seed_locked() {
    todo!("port br_zone_seed_locked")
}

/// Port of C `br_zone_add` (src/bridge.c:1021).
fn br_zone_add(zone: u64) {
    todo!("port br_zone_add")
}

/// Port of C `br_zone_remove` (src/bridge.c:1032).
fn br_zone_remove(zone: u64) {
    todo!("port br_zone_remove")
}

/// Port of C `br_malloc_zone_register_tracked` (src/bridge.c:1047).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_register_tracked(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_register_tracked")
}

/// Port of C `br_malloc_zone_unregister_tracked` (src/bridge.c:1056).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_unregister_tracked(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_unregister_tracked")
}

/// Port of C `br_malloc_default_zone_tracked` (src/bridge.c:1064).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_default_zone_tracked(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_default_zone_tracked")
}

/// Port of C `br_malloc_default_purgeable_zone` (src/bridge.c:1086).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_default_purgeable_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_default_purgeable_zone")
}

/// Port of C `br_malloc_get_all_zones_tracked` (src/bridge.c:1107).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_get_all_zones_tracked(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_get_all_zones_tracked")
}

/// C `BR_ZONE_SIZE` (src/bridge.c:1150).
const BR_ZONE_SIZE: u64 = 16u64;

/// C `BR_ZONE_MALLOC` (src/bridge.c:1151).
const BR_ZONE_MALLOC: u64 = 24u64;

/// C `BR_ZONE_CALLOC` (src/bridge.c:1152).
const BR_ZONE_CALLOC: u64 = 32u64;

/// C `BR_ZONE_VALLOC` (src/bridge.c:1153).
const BR_ZONE_VALLOC: u64 = 40u64;

/// C `BR_ZONE_FREE` (src/bridge.c:1154).
const BR_ZONE_FREE: u64 = 48u64;

/// C `BR_ZONE_REALLOC` (src/bridge.c:1155).
const BR_ZONE_REALLOC: u64 = 56u64;

/// C `BR_ZONE_DESTROY` (src/bridge.c:1156).
const BR_ZONE_DESTROY: u64 = 64u64;

/// C `BR_ZONE_NAME` (src/bridge.c:1157).
const BR_ZONE_NAME: u64 = 72u64;

/// C `BR_ZONE_MEMALIGN` (src/bridge.c:1158).
const BR_ZONE_MEMALIGN: u64 = 112u64;

/// C `BR_ZONE_PRESSURE_RELIEF` (src/bridge.c:1159).
const BR_ZONE_PRESSURE_RELIEF: u64 = 128u64;

/// Port of C `br_zone_is_guest` (src/bridge.c:1161).
fn br_zone_is_guest(zone: u64) -> i32 {
    todo!("port br_zone_is_guest")
}

/// Port of C `br_zone_forward` (src/bridge.c:1169).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_zone_forward(
    vm: *mut Vm,
    cpu: *mut Cpu,
    export_name: *const c_char,
    sig: *const c_char,
    slot: u32,
    cache: *mut AtomicU64,
) -> i32 {
    todo!("port br_zone_forward")
}

/// Port of C `br_malloc_zone_malloc` (src/bridge.c:1197).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_malloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_malloc")
}

/// Port of C `br_malloc_zone_calloc` (src/bridge.c:1203).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_calloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_calloc")
}

/// Port of C `br_malloc_zone_valloc` (src/bridge.c:1209).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_valloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_valloc")
}

/// Port of C `br_malloc_zone_free` (src/bridge.c:1215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_free(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_free")
}

/// Port of C `br_malloc_zone_realloc` (src/bridge.c:1221).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_realloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_realloc")
}

/// Port of C `br_malloc_zone_memalign` (src/bridge.c:1227).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_memalign(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_memalign")
}

/// Port of C `br_malloc_type_zone_malloc` (src/bridge.c:1235).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_type_zone_malloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_type_zone_malloc")
}

/// Port of C `br_malloc_type_zone_calloc` (src/bridge.c:1241).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_type_zone_calloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_type_zone_calloc")
}

/// Port of C `br_malloc_type_zone_valloc` (src/bridge.c:1247).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_type_zone_valloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_type_zone_valloc")
}

/// Port of C `br_malloc_type_zone_free` (src/bridge.c:1253).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_type_zone_free(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_type_zone_free")
}

/// Port of C `br_malloc_type_zone_realloc` (src/bridge.c:1259).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_type_zone_realloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_type_zone_realloc")
}

/// Port of C `br_malloc_type_zone_memalign` (src/bridge.c:1266).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_type_zone_memalign(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_type_zone_memalign")
}

/// Port of C `br_malloc_zone_pressure_relief` (src/bridge.c:1273).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_pressure_relief(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_pressure_relief")
}

/// Port of C `br_malloc_zone_statistics` (src/bridge.c:1283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_statistics(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_statistics")
}

/// Port of C `br_malloc_destroy_zone` (src/bridge.c:1304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_destroy_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_destroy_zone")
}

/// Port of C `br_malloc_create_zone` (src/bridge.c:1311).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_create_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_create_zone")
}

/// Port of C `br_malloc_zone_from_ptr` (src/bridge.c:1326).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_zone_from_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_zone_from_ptr")
}

/// Port of C `br_malloc_get_zone_name` (src/bridge.c:1359).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_get_zone_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_get_zone_name")
}

/// Port of C `br_malloc_set_zone_name` (src/bridge.c:1365).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_malloc_set_zone_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_malloc_set_zone_name")
}

/// Port of C `br_return` (src/bridge.c:1381).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_return(cpu: *mut Cpu, rax: u64) {
    todo!("port br_return")
}

/// Port of C `br_settle` (src/bridge.c:1389).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_settle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_settle")
}

/// Port of C `br_dyld_stub_binder` (src/bridge.c:1399).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_stub_binder(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_stub_binder")
}

/// Port of C `ocerz_bridge_return` (src/bridge.c:1413).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_return(cpu: *mut Cpu, rax: u64) {
    todo!("port ocerz_bridge_return")
}

/// Port of C `ocerz_bridge_settle` (src/bridge.c:1418).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_settle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_bridge_settle")
}

/// Port of C `br_posix` (src/bridge.c:1423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_posix(vm: *mut Vm, cpu: *mut Cpu, err: i32) -> i32 {
    todo!("port br_posix")
}

/// Port of C `br_sigaction` (src/bridge.c:1434).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sigaction(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sigaction")
}

/// Port of C `br_signal` (src/bridge.c:1440).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_signal(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_signal")
}

/// Port of C `br_sigprocmask` (src/bridge.c:1452).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sigprocmask(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sigprocmask")
}

/// Port of C `br_pthread_sigmask` (src/bridge.c:1458).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_pthread_sigmask(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_pthread_sigmask")
}

/// Port of C `br_suspend` (src/bridge.c:1469).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_suspend(vm: *mut Vm, cpu: *mut Cpu, mask: u64) -> i32 {
    todo!("port br_suspend")
}

/// Port of C `br_ldt` (src/bridge.c:1481).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ldt(vm: *mut Vm, cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port br_ldt")
}

/// Port of C `br_i386_set_ldt` (src/bridge.c:1491).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_i386_set_ldt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_i386_set_ldt")
}

/// Port of C `br_i386_get_ldt` (src/bridge.c:1496).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_i386_get_ldt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_i386_get_ldt")
}

/// Port of C `br_sigsuspend` (src/bridge.c:1501).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sigsuspend(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sigsuspend")
}

/// Port of C `br_pause` (src/bridge.c:1507).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_pause(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_pause")
}

/// Port of C `br_sigpending` (src/bridge.c:1512).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sigpending(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sigpending")
}

/// Port of C `br_sigwait` (src/bridge.c:1521).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sigwait(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sigwait")
}

/// Port of C `br_sigaltstack` (src/bridge.c:1531).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sigaltstack(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sigaltstack")
}

/// Port of C `br_raise` (src/bridge.c:1537).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_raise(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_raise")
}

/// Port of C `br_kill` (src/bridge.c:1542).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_kill(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_kill")
}

/// Port of C `br_pthread_kill` (src/bridge.c:1554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_pthread_kill(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_pthread_kill")
}

/// C `BR_ULF_NO_ERRNO` (src/bridge.c:1567).
const BR_ULF_NO_ERRNO: u64 = 0x01000000u64;

/// C `BR_IOV_MAX` (src/bridge.c:1568).
const BR_IOV_MAX: u64 = 1024u64;

/// Port of C `br_iov_load` (src/bridge.c:1570).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_iov_load(giov: u64, cnt: i64, out: *mut libc::iovec) -> i32 {
    todo!("port br_iov_load")
}

/// Port of C `br_iov_call` (src/bridge.c:1582).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_iov_call(vm: *mut Vm, cpu: *mut Cpu, kind: i32) -> i32 {
    todo!("port br_iov_call")
}

/// Port of C `br_ulock` (src/bridge.c:1612).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ulock(vm: *mut Vm, cpu: *mut Cpu, two: i32) -> i32 {
    todo!("port br_ulock")
}

/// Port of C `br_ulock_wait` (src/bridge.c:1637).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ulock_wait(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ulock_wait")
}

/// Port of C `br_ulock_wait2` (src/bridge.c:1638).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ulock_wait2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ulock_wait2")
}

/// Port of C `br_readv` (src/bridge.c:1640).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_readv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_readv")
}

/// Port of C `br_writev` (src/bridge.c:1641).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_writev(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_writev")
}

/// Port of C `br_preadv` (src/bridge.c:1642).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_preadv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_preadv")
}

/// Port of C `br_pwritev` (src/bridge.c:1643).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_pwritev(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_pwritev")
}

/// Port of C `br_msg_call` (src/bridge.c:1645).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_msg_call(vm: *mut Vm, cpu: *mut Cpu, recv: i32) -> i32 {
    todo!("port br_msg_call")
}

/// Port of C `br_sendmsg` (src/bridge.c:1683).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sendmsg(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sendmsg")
}

/// Port of C `br_recvmsg` (src/bridge.c:1684).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_recvmsg(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_recvmsg")
}

/// Port of C `br_pthread_kill_port` (src/bridge.c:1689).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_pthread_kill_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_pthread_kill_port")
}

/// Port of C `br_nsgetexecutablepath` (src/bridge.c:1699).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_nsgetexecutablepath(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_nsgetexecutablepath")
}

/// Port of C `br_nsgetmachexecuteheader` (src/bridge.c:1719).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_nsgetmachexecuteheader(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_nsgetmachexecuteheader")
}

/// Port of C `ocerz_bridge_set_process_args` (src/bridge.c:1725).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_set_process_args(argc: i32, argv: *mut *mut c_char) {
    todo!("port ocerz_bridge_set_process_args")
}

/// C `static int g_br_cf_identified` (src/bridge.c:1733).
static G_BR_CF_IDENTIFIED: AtomicI32 = AtomicI32::new(0);

/// C `static void *(*)(const char *) g_br_host_open` (src/bridge.c:1741).
static G_BR_HOST_OPEN: crate::util::RacyCell<Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_bridge_set_host_open` (src/bridge.c:1743).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_set_host_open(open: Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>) {
    todo!("port ocerz_bridge_set_host_open")
}

/// Port of C `br_identify_corefoundation` (src/bridge.c:1748).
fn br_identify_corefoundation() {
    todo!("port br_identify_corefoundation")
}

/// Port of C `br_appkit_compat` (src/bridge.c:1781).
fn br_appkit_compat() {
    todo!("port br_appkit_compat")
}

/// Port of C `br_stack_below` (src/bridge.c:1801).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_stack_below(cpu: *const Cpu) -> u64 {
    todo!("port br_stack_below")
}

/// Port of C `br_caller` (src/bridge.c:1806).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_caller(cpu: *const Cpu) -> u64 {
    todo!("port br_caller")
}

/// Port of C `br_guest_path` (src/bridge.c:1811).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_guest_path(g: u64, buf: *mut c_char, n: usize) -> *const c_char {
    todo!("port br_guest_path")
}

/// Port of C `br_answer` (src/bridge.c:1819).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_answer(vm: *mut Vm, cpu: *mut Cpu, rax: u64) -> i32 {
    todo!("port br_answer")
}

/// Port of C `br_dlopen_at` (src/bridge.c:1825).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dlopen_at(vm: *mut Vm, cpu: *mut Cpu, caller: u64) -> i32 {
    todo!("port br_dlopen_at")
}

/// Port of C `br_dlopen` (src/bridge.c:1833).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dlopen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dlopen")
}

/// Port of C `br_dlopen_from` (src/bridge.c:1838).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dlopen_from(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dlopen_from")
}

/// Port of C `br_dlopen_preflight` (src/bridge.c:1843).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dlopen_preflight(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dlopen_preflight")
}

/// Port of C `br_dlsym` (src/bridge.c:1850).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dlsym(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dlsym")
}

/// Port of C `br_dladdr` (src/bridge.c:1858).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dladdr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dladdr")
}

/// Port of C `br_dyld_unwind_sections` (src/bridge.c:1863).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_unwind_sections(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_unwind_sections")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/bridge.c:1868:8)` (bridge.c:1868).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GBrExcPortsT {
    pub task: u32,
    pub mask: u32,
    pub port: u32,
    pub behavior: i32,
    pub flavor: i32,
    pub valid: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GBrExcPortsT, task) == 0);
    assert!(core::mem::offset_of!(GBrExcPortsT, mask) == 4);
    assert!(core::mem::offset_of!(GBrExcPortsT, port) == 8);
    assert!(core::mem::offset_of!(GBrExcPortsT, behavior) == 12);
    assert!(core::mem::offset_of!(GBrExcPortsT, flavor) == 16);
    assert!(core::mem::offset_of!(GBrExcPortsT, valid) == 20);
    assert!(core::mem::size_of::<GBrExcPortsT>() == 24);
    assert!(core::mem::align_of::<GBrExcPortsT>() == 4);
};

impl Default for GBrExcPortsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/bridge.c:1868:8)[8] g_br_exc_ports` (src/bridge.c:1875).
static G_BR_EXC_PORTS: crate::util::RacyCell<[GBrExcPortsT; 8]> =
    // SAFETY: all-zero bytes are a valid `[GBrExcPortsT; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `br_task_set_exception_ports` (src/bridge.c:1877).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_task_set_exception_ports(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_task_set_exception_ports")
}

/// Port of C `br_swap_exception_ports` (src/bridge.c:1905).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_swap_exception_ports(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_swap_exception_ports")
}

/// Port of C `br_abort_report` (src/bridge.c:1913).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_abort_report(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_abort_report")
}

/// Port of C `br_susp_logging` (src/bridge.c:1920).
fn br_susp_logging() -> i32 {
    todo!("port br_susp_logging")
}

/// Port of C `br_thread_suspend` (src/bridge.c:1927).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_thread_suspend(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_thread_suspend")
}

/// Port of C `br_thread_resume` (src/bridge.c:1936).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_thread_resume(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_thread_resume")
}

/// C `BR_X86_DEBUG_STATE32` (src/bridge.c:1950).
const BR_X86_DEBUG_STATE32: u64 = 10u64;

/// C `BR_X86_DEBUG_STATE64` (src/bridge.c:1951).
const BR_X86_DEBUG_STATE64: u64 = 11u64;

/// C `BR_X86_DEBUG_STATE` (src/bridge.c:1952).
const BR_X86_DEBUG_STATE: u64 = 12u64;

/// Port of C `br_debug_state_count` (src/bridge.c:1954).
fn br_debug_state_count(flavor: u32) -> u32 {
    todo!("port br_debug_state_count")
}

/// Port of C `br_debug_state_get` (src/bridge.c:1960).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_debug_state_get(vm: *mut Vm, cpu: *mut Cpu, flavor: u32, state: u64, countp: u64) -> i32 {
    todo!("port br_debug_state_get")
}

/// Port of C `br_thread_set_state` (src/bridge.c:1978).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_thread_set_state(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_thread_set_state")
}

/// Port of C `br_thread_get_state` (src/bridge.c:1997).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_thread_get_state(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_thread_get_state")
}

/// Port of C `br_cf_calendar` (src/bridge.c:2045).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cf_calendar(
    vm: *mut Vm,
    cpu: *mut Cpu,
    name: *const c_char,
    notation: *const c_char,
    comp: c_char,
) -> i32 {
    todo!("port br_cf_calendar")
}

/// Port of C `br_cf_calendar_compose` (src/bridge.c:2088).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cf_calendar_compose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cf_calendar_compose")
}

/// Port of C `br_cf_calendar_decompose` (src/bridge.c:2093).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cf_calendar_decompose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cf_calendar_decompose")
}

/// Port of C `br_cf_calendar_add` (src/bridge.c:2098).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cf_calendar_add(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cf_calendar_add")
}

/// Port of C `br_cf_calendar_difference` (src/bridge.c:2103).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cf_calendar_difference(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cf_calendar_difference")
}

/// C `BR_SQLITE` (src/bridge.c:2114).
const BR_SQLITE: &core::ffi::CStr = c"/usr/lib/libsqlite3.dylib";

/// Port of C `br_sqlite_config_args` (src/bridge.c:2116).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sqlite_config_args(op: i32, callback: *mut *const c_char) -> *const c_char {
    todo!("port br_sqlite_config_args")
}

/// Port of C `br_sqlite_db_config_args` (src/bridge.c:2149).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sqlite_db_config_args(op: i32, callback: *mut *const c_char) -> *const c_char {
    todo!("port br_sqlite_db_config_args")
}

/// Port of C `br_op_variadic` (src/bridge.c:2164).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_op_variadic(
    vm: *mut Vm,
    cpu: *mut Cpu,
    cache: *mut AtomicU64,
    lib: *const c_char,
    name: *const c_char,
    named_notation: *const c_char,
    op_index: i32,
    classes_of: Option<unsafe extern "C" fn(i32, *mut *const c_char) -> *const c_char>,
    refused: *const c_char,
) -> i32 {
    todo!("port br_op_variadic")
}

/// Port of C `br_sqlite3_config` (src/bridge.c:2216).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sqlite3_config(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sqlite3_config")
}

/// Port of C `br_sqlite3_db_config` (src/bridge.c:2223).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_sqlite3_db_config(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_sqlite3_db_config")
}

/// C `BR_CURL` (src/bridge.c:2236).
const BR_CURL: &core::ffi::CStr = c"/usr/lib/libcurl.4.dylib";

/// Port of C `br_curl_easy_callback` (src/bridge.c:2238).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_easy_callback(op: i32) -> *const c_char {
    todo!("port br_curl_easy_callback")
}

/// Port of C `br_curl_multi_callback` (src/bridge.c:2266).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_multi_callback(op: i32) -> *const c_char {
    todo!("port br_curl_multi_callback")
}

/// Port of C `br_curl_by_range` (src/bridge.c:2276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_by_range(
    op: i32,
    callback: *mut *const c_char,
    callback_of: Option<unsafe extern "C" fn(i32) -> *const c_char>,
) -> *const c_char {
    todo!("port br_curl_by_range")
}

/// Port of C `br_curl_easy_args` (src/bridge.c:2290).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_easy_args(op: i32, callback: *mut *const c_char) -> *const c_char {
    todo!("port br_curl_easy_args")
}

/// Port of C `br_curl_multi_args` (src/bridge.c:2295).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_multi_args(op: i32, callback: *mut *const c_char) -> *const c_char {
    todo!("port br_curl_multi_args")
}

/// Port of C `br_curl_getinfo_args` (src/bridge.c:2300).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_getinfo_args(op: i32, callback: *mut *const c_char) -> *const c_char {
    todo!("port br_curl_getinfo_args")
}

/// Port of C `br_curl_share_args` (src/bridge.c:2309).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_share_args(op: i32, callback: *mut *const c_char) -> *const c_char {
    todo!("port br_curl_share_args")
}

/// Port of C `br_curl_easy_setopt` (src/bridge.c:2321).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_easy_setopt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_curl_easy_setopt")
}

/// Port of C `br_curl_easy_getinfo` (src/bridge.c:2328).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_easy_getinfo(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_curl_easy_getinfo")
}

/// Port of C `br_curl_multi_setopt` (src/bridge.c:2334).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_multi_setopt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_curl_multi_setopt")
}

/// Port of C `br_curl_share_setopt` (src/bridge.c:2341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_curl_share_setopt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_curl_share_setopt")
}

/// C `BR_COREGRAPHICS` (src/bridge.c:2348).
const BR_COREGRAPHICS: &core::ffi::CStr = c"/System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics";

/// Port of C `br_struct_cross` (src/bridge.c:2354).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_struct_cross(
    vm: *mut Vm,
    cpu: *mut Cpu,
    lib: *const c_char,
    cache: *mut AtomicU64,
    name: *const c_char,
    notation: *const c_char,
    reg: i32,
    words: *const *const c_char,
    nwords: i32,
) -> i32 {
    todo!("port br_struct_cross")
}

/// Port of C `br_cg_data_consumer_create` (src/bridge.c:2394).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cg_data_consumer_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cg_data_consumer_create")
}

/// Port of C `br_cg_pattern_create` (src/bridge.c:2401).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cg_pattern_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cg_pattern_create")
}

/// C `BR_FOUNDATION` (src/bridge.c:2409).
const BR_FOUNDATION: &core::ffi::CStr = c"/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation";

/// C `BrMapKeyCallBacks` (bridge.c:2419).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrMapKeyCallBacks {
    pub w: [u64; 6],
}

const _: () = {
    assert!(core::mem::offset_of!(BrMapKeyCallBacks, w) == 0);
    assert!(core::mem::size_of::<BrMapKeyCallBacks>() == 48);
    assert!(core::mem::align_of::<BrMapKeyCallBacks>() == 8);
};

impl Default for BrMapKeyCallBacks {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `BrMapValueCallBacks` (bridge.c:2420).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrMapValueCallBacks {
    pub w: [u64; 3],
}

const _: () = {
    assert!(core::mem::offset_of!(BrMapValueCallBacks, w) == 0);
    assert!(core::mem::size_of::<BrMapValueCallBacks>() == 24);
    assert!(core::mem::align_of::<BrMapValueCallBacks>() == 8);
};

impl Default for BrMapValueCallBacks {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `BrHashCallBacks` (bridge.c:2421).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrHashCallBacks {
    pub w: [u64; 5],
}

const _: () = {
    assert!(core::mem::offset_of!(BrHashCallBacks, w) == 0);
    assert!(core::mem::size_of::<BrHashCallBacks>() == 40);
    assert!(core::mem::align_of::<BrHashCallBacks>() == 8);
};

impl Default for BrHashCallBacks {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `br_ns_table_words` (src/bridge.c:2423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ns_table_words(name: *const c_char, at: u64, words: *const *const c_char, n: i32, out: *mut u64) {
    todo!("port br_ns_table_words")
}

/// Port of C `br_foundation_fn` (src/bridge.c:2436).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_foundation_fn(cache: *mut AtomicU64, name: *const c_char) -> *mut c_void {
    todo!("port br_foundation_fn")
}

// TODO(port): initializer at src/bridge.c:2450
/// C `static const char *const[6] br_map_key_words` (src/bridge.c:2450).
static BR_MAP_KEY_WORDS: crate::util::RacyCell<[*const c_char; 6]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 6]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/bridge.c:2451
/// C `static const char *const[3] br_map_value_words` (src/bridge.c:2451).
static BR_MAP_VALUE_WORDS: crate::util::RacyCell<[*const c_char; 3]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/bridge.c:2452
/// C `static const char *const[5] br_hash_words` (src/bridge.c:2452).
static BR_HASH_WORDS: crate::util::RacyCell<[*const c_char; 5]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 5]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `br_ns_create_map_table_at` (src/bridge.c:2454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ns_create_map_table_at(vm: *mut Vm, cpu: *mut Cpu, zoned: i32) -> i32 {
    todo!("port br_ns_create_map_table_at")
}

/// Port of C `br_ns_create_hash_table_at` (src/bridge.c:2474).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ns_create_hash_table_at(vm: *mut Vm, cpu: *mut Cpu, zoned: i32) -> i32 {
    todo!("port br_ns_create_hash_table_at")
}

/// Port of C `br_ns_create_map_table` (src/bridge.c:2490).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ns_create_map_table(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ns_create_map_table")
}

/// Port of C `br_ns_create_map_table_with_zone` (src/bridge.c:2491).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ns_create_map_table_with_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ns_create_map_table_with_zone")
}

/// Port of C `br_ns_create_hash_table` (src/bridge.c:2492).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ns_create_hash_table(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ns_create_hash_table")
}

/// Port of C `br_ns_create_hash_table_with_zone` (src/bridge.c:2493).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ns_create_hash_table_with_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ns_create_hash_table_with_zone")
}

/// C `BR_COREMEDIA` (src/bridge.c:2499).
const BR_COREMEDIA: &core::ffi::CStr = c"/System/Library/Frameworks/CoreMedia.framework/Versions/A/CoreMedia";

/// C `BR_BLOCK_SOURCE_BYTES` (src/bridge.c:2500).
const BR_BLOCK_SOURCE_BYTES: u64 = 28u64;

/// Port of C `br_block_source_cross` (src/bridge.c:2502).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_block_source_cross(
    vm: *mut Vm,
    cpu: *mut Cpu,
    cache: *mut AtomicU64,
    name: *const c_char,
    notation: *const c_char,
    reg: i32,
) -> i32 {
    todo!("port br_block_source_cross")
}

/// Port of C `br_cm_block_buffer_create_with_memory_block` (src/bridge.c:2548).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cm_block_buffer_create_with_memory_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cm_block_buffer_create_with_memory_block")
}

/// Port of C `br_cm_block_buffer_append_memory_block` (src/bridge.c:2554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cm_block_buffer_append_memory_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cm_block_buffer_append_memory_block")
}

/// Port of C `br_cm_block_buffer_create_contiguous` (src/bridge.c:2560).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cm_block_buffer_create_contiguous(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cm_block_buffer_create_contiguous")
}

/// C `BR_AUDIO_TOOLBOX` (src/bridge.c:2566).
const BR_AUDIO_TOOLBOX: &core::ffi::CStr = c"/System/Library/Frameworks/AudioToolbox.framework/Versions/A/AudioToolbox";

/// C `BR_AU_SET_RENDER_CALLBACK` (src/bridge.c:2567).
const BR_AU_SET_RENDER_CALLBACK: u64 = 23u64;

/// C `BR_AU_HOST_CALLBACKS` (src/bridge.c:2568).
const BR_AU_HOST_CALLBACKS: u64 = 27u64;

/// C `BR_AU_MIDI_OUTPUT_CALLBACK` (src/bridge.c:2569).
const BR_AU_MIDI_OUTPUT_CALLBACK: u64 = 48u64;

/// C `BR_AU_INPUT_SAMPLES_IN_OUTPUT` (src/bridge.c:2570).
const BR_AU_INPUT_SAMPLES_IN_OUTPUT: u64 = 49u64;

/// C `BR_AU_SET_INPUT_CALLBACK` (src/bridge.c:2571).
const BR_AU_SET_INPUT_CALLBACK: u64 = 2005u64;

/// C `BR_AU_INSTANCE_SLOTS` (src/bridge.c:2573).
const BR_AU_INSTANCE_SLOTS: u64 = 128u64;

/// C `BrAuInstance` (bridge.c:2574).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrAuInstance {
    pub used: i32,
    pub instance: *mut c_void,
    pub self_: *mut c_void,
    pub sequence: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(BrAuInstance, used) == 0);
    assert!(core::mem::offset_of!(BrAuInstance, instance) == 8);
    assert!(core::mem::offset_of!(BrAuInstance, self_) == 16);
    assert!(core::mem::offset_of!(BrAuInstance, sequence) == 24);
    assert!(core::mem::size_of::<BrAuInstance>() == 32);
    assert!(core::mem::align_of::<BrAuInstance>() == 8);
};

impl Default for BrAuInstance {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static BrAuInstance[128] br_au_instances` (src/bridge.c:2580).
static BR_AU_INSTANCES: crate::util::RacyCell<[BrAuInstance; 128]> =
    // SAFETY: all-zero bytes are a valid `[BrAuInstance; 128]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t br_au_instance_sequence` (src/bridge.c:2581).
static BR_AU_INSTANCE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// C `static pthread_mutex_t br_au_lock` (src/bridge.c:2582).
static BR_AU_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `br_au_instance_add_locked` (src/bridge.c:2584).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_instance_add_locked(host: *mut c_void, self_: *mut c_void) {
    todo!("port br_au_instance_add_locked")
}

/// Port of C `br_au_instance_remove_locked` (src/bridge.c:2606).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_instance_remove_locked(host: *mut c_void) {
    todo!("port br_au_instance_remove_locked")
}

/// Port of C `br_au_instance_remove_latest_locked` (src/bridge.c:2617).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_instance_remove_latest_locked(self_: *mut c_void) {
    todo!("port br_au_instance_remove_latest_locked")
}

/// Port of C `br_au_instance_is_guest` (src/bridge.c:2632).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_instance_is_guest(host: *mut c_void) -> i32 {
    todo!("port br_au_instance_is_guest")
}

/// Port of C `br_audio_unit_set_property` (src/bridge.c:2654).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_audio_unit_set_property(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_audio_unit_set_property")
}

/// C `BR_AU_COMPONENT_SLOTS` (src/bridge.c:2695).
const BR_AU_COMPONENT_SLOTS: u64 = 32u64;

/// C `BR_AU_INTERFACE_SLOTS` (src/bridge.c:2696).
const BR_AU_INTERFACE_SLOTS: u64 = 64u64;

/// C `BrAuComponent` (bridge.c:2698).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrAuComponent {
    pub used: i32,
    pub desc: [u32; 5],
    pub factory: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(BrAuComponent, used) == 0);
    assert!(core::mem::offset_of!(BrAuComponent, desc) == 4);
    assert!(core::mem::offset_of!(BrAuComponent, factory) == 24);
    assert!(core::mem::size_of::<BrAuComponent>() == 32);
    assert!(core::mem::align_of::<BrAuComponent>() == 8);
};

impl Default for BrAuComponent {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `BrAuInterface` (bridge.c:2704).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrAuInterface {
    pub used: i32,
    pub converted: i32,
    pub component: i32,
    pub instances: i32,
    pub pending: i32,
    pub self_: *mut c_void,
    pub open: *mut c_void,
    pub close: *mut c_void,
    pub lookup: *mut c_void,
    pub guest_open: u64,
    pub guest_close: u64,
    pub guest_lookup: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(BrAuInterface, used) == 0);
    assert!(core::mem::offset_of!(BrAuInterface, converted) == 4);
    assert!(core::mem::offset_of!(BrAuInterface, component) == 8);
    assert!(core::mem::offset_of!(BrAuInterface, instances) == 12);
    assert!(core::mem::offset_of!(BrAuInterface, pending) == 16);
    assert!(core::mem::offset_of!(BrAuInterface, self_) == 24);
    assert!(core::mem::offset_of!(BrAuInterface, open) == 32);
    assert!(core::mem::offset_of!(BrAuInterface, close) == 40);
    assert!(core::mem::offset_of!(BrAuInterface, lookup) == 48);
    assert!(core::mem::offset_of!(BrAuInterface, guest_open) == 56);
    assert!(core::mem::offset_of!(BrAuInterface, guest_close) == 64);
    assert!(core::mem::offset_of!(BrAuInterface, guest_lookup) == 72);
    assert!(core::mem::size_of::<BrAuInterface>() == 80);
    assert!(core::mem::align_of::<BrAuInterface>() == 8);
};

impl Default for BrAuInterface {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static BrAuComponent[32] br_au_components` (src/bridge.c:2719).
static BR_AU_COMPONENTS: crate::util::RacyCell<[BrAuComponent; 32]> =
    // SAFETY: all-zero bytes are a valid `[BrAuComponent; 32]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BrAuInterface[64] br_au_interfaces` (src/bridge.c:2720).
static BR_AU_INTERFACES: crate::util::RacyCell<[BrAuInterface; 64]> =
    // SAFETY: all-zero bytes are a valid `[BrAuInterface; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `br_au_callback` (src/bridge.c:2722).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_callback(guest_fn: u64, notation: *const c_char) -> *mut c_void {
    todo!("port br_au_callback")
}

/// Port of C `br_au_method_sig` (src/bridge.c:2734).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_method_sig(selector: i32) -> *const c_char {
    todo!("port br_au_method_sig")
}

/// Port of C `br_au_iface_lookup_call` (src/bridge.c:2751).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_call(index: i32, selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_call")
}

// TODO(port): C function-like macro `BR_AU_IFACE_LOOKUP_FN` at src/bridge.c:2768

/// Port of C `br_au_iface_lookup_0` (src/bridge.c:2770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_0(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_0")
}

/// Port of C `br_au_iface_lookup_1` (src/bridge.c:2770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_1(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_1")
}

/// Port of C `br_au_iface_lookup_2` (src/bridge.c:2770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_2(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_2")
}

/// Port of C `br_au_iface_lookup_3` (src/bridge.c:2770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_3(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_3")
}

/// Port of C `br_au_iface_lookup_4` (src/bridge.c:2771).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_4(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_4")
}

/// Port of C `br_au_iface_lookup_5` (src/bridge.c:2771).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_5(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_5")
}

/// Port of C `br_au_iface_lookup_6` (src/bridge.c:2771).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_6(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_6")
}

/// Port of C `br_au_iface_lookup_7` (src/bridge.c:2771).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_7(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_7")
}

/// Port of C `br_au_iface_lookup_8` (src/bridge.c:2772).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_8(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_8")
}

/// Port of C `br_au_iface_lookup_9` (src/bridge.c:2772).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_9(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_9")
}

/// Port of C `br_au_iface_lookup_10` (src/bridge.c:2772).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_10(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_10")
}

/// Port of C `br_au_iface_lookup_11` (src/bridge.c:2772).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_11(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_11")
}

/// Port of C `br_au_iface_lookup_12` (src/bridge.c:2773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_12(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_12")
}

/// Port of C `br_au_iface_lookup_13` (src/bridge.c:2773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_13(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_13")
}

/// Port of C `br_au_iface_lookup_14` (src/bridge.c:2773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_14(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_14")
}

/// Port of C `br_au_iface_lookup_15` (src/bridge.c:2773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_15(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_15")
}

/// Port of C `br_au_iface_lookup_16` (src/bridge.c:2774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_16(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_16")
}

/// Port of C `br_au_iface_lookup_17` (src/bridge.c:2774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_17(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_17")
}

/// Port of C `br_au_iface_lookup_18` (src/bridge.c:2774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_18(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_18")
}

/// Port of C `br_au_iface_lookup_19` (src/bridge.c:2774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_19(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_19")
}

/// Port of C `br_au_iface_lookup_20` (src/bridge.c:2775).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_20(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_20")
}

/// Port of C `br_au_iface_lookup_21` (src/bridge.c:2775).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_21(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_21")
}

/// Port of C `br_au_iface_lookup_22` (src/bridge.c:2775).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_22(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_22")
}

/// Port of C `br_au_iface_lookup_23` (src/bridge.c:2775).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_23(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_23")
}

/// Port of C `br_au_iface_lookup_24` (src/bridge.c:2776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_24(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_24")
}

/// Port of C `br_au_iface_lookup_25` (src/bridge.c:2776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_25(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_25")
}

/// Port of C `br_au_iface_lookup_26` (src/bridge.c:2776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_26(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_26")
}

/// Port of C `br_au_iface_lookup_27` (src/bridge.c:2776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_27(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_27")
}

/// Port of C `br_au_iface_lookup_28` (src/bridge.c:2777).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_28(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_28")
}

/// Port of C `br_au_iface_lookup_29` (src/bridge.c:2777).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_29(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_29")
}

/// Port of C `br_au_iface_lookup_30` (src/bridge.c:2777).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_30(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_30")
}

/// Port of C `br_au_iface_lookup_31` (src/bridge.c:2777).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_31(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_31")
}

/// Port of C `br_au_iface_lookup_32` (src/bridge.c:2778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_32(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_32")
}

/// Port of C `br_au_iface_lookup_33` (src/bridge.c:2778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_33(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_33")
}

/// Port of C `br_au_iface_lookup_34` (src/bridge.c:2778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_34(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_34")
}

/// Port of C `br_au_iface_lookup_35` (src/bridge.c:2778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_35(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_35")
}

/// Port of C `br_au_iface_lookup_36` (src/bridge.c:2779).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_36(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_36")
}

/// Port of C `br_au_iface_lookup_37` (src/bridge.c:2779).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_37(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_37")
}

/// Port of C `br_au_iface_lookup_38` (src/bridge.c:2779).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_38(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_38")
}

/// Port of C `br_au_iface_lookup_39` (src/bridge.c:2779).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_39(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_39")
}

/// Port of C `br_au_iface_lookup_40` (src/bridge.c:2780).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_40(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_40")
}

/// Port of C `br_au_iface_lookup_41` (src/bridge.c:2780).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_41(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_41")
}

/// Port of C `br_au_iface_lookup_42` (src/bridge.c:2780).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_42(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_42")
}

/// Port of C `br_au_iface_lookup_43` (src/bridge.c:2780).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_43(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_43")
}

/// Port of C `br_au_iface_lookup_44` (src/bridge.c:2781).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_44(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_44")
}

/// Port of C `br_au_iface_lookup_45` (src/bridge.c:2781).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_45(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_45")
}

/// Port of C `br_au_iface_lookup_46` (src/bridge.c:2781).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_46(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_46")
}

/// Port of C `br_au_iface_lookup_47` (src/bridge.c:2781).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_47(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_47")
}

/// Port of C `br_au_iface_lookup_48` (src/bridge.c:2782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_48(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_48")
}

/// Port of C `br_au_iface_lookup_49` (src/bridge.c:2782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_49(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_49")
}

/// Port of C `br_au_iface_lookup_50` (src/bridge.c:2782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_50(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_50")
}

/// Port of C `br_au_iface_lookup_51` (src/bridge.c:2782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_51(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_51")
}

/// Port of C `br_au_iface_lookup_52` (src/bridge.c:2783).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_52(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_52")
}

/// Port of C `br_au_iface_lookup_53` (src/bridge.c:2783).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_53(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_53")
}

/// Port of C `br_au_iface_lookup_54` (src/bridge.c:2783).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_54(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_54")
}

/// Port of C `br_au_iface_lookup_55` (src/bridge.c:2783).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_55(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_55")
}

/// Port of C `br_au_iface_lookup_56` (src/bridge.c:2784).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_56(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_56")
}

/// Port of C `br_au_iface_lookup_57` (src/bridge.c:2784).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_57(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_57")
}

/// Port of C `br_au_iface_lookup_58` (src/bridge.c:2784).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_58(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_58")
}

/// Port of C `br_au_iface_lookup_59` (src/bridge.c:2784).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_59(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_59")
}

/// Port of C `br_au_iface_lookup_60` (src/bridge.c:2785).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_60(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_60")
}

/// Port of C `br_au_iface_lookup_61` (src/bridge.c:2785).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_61(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_61")
}

/// Port of C `br_au_iface_lookup_62` (src/bridge.c:2785).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_62(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_62")
}

/// Port of C `br_au_iface_lookup_63` (src/bridge.c:2785).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_iface_lookup_63(selector: i16) -> *mut c_void {
    todo!("port br_au_iface_lookup_63")
}

// TODO(port): initializer at src/bridge.c:2787
/// C `static void *(*const[64])(int16_t) br_au_iface_lookups` (src/bridge.c:2787).
static BR_AU_IFACE_LOOKUPS: crate::util::RacyCell<[Option<unsafe extern "C" fn(i16) -> *mut c_void>; 64]> =
    // SAFETY: all-zero bytes are a valid `[Option<unsafe extern "C" fn(i16) -> *mut c_void>; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `br_au_open` (src/bridge.c:2823).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_open(self_: *mut c_void, instance: *mut c_void) -> i32 {
    todo!("port br_au_open")
}

/// Port of C `br_au_interface_ours_locked` (src/bridge.c:2857).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_interface_ours_locked(slot: i32, interface: *const c_void) -> i32 {
    todo!("port br_au_interface_ours_locked")
}

/// Port of C `br_au_interface_release_locked` (src/bridge.c:2865).
fn br_au_interface_release_locked(slot: i32) {
    todo!("port br_au_interface_release_locked")
}

/// Port of C `br_au_close` (src/bridge.c:2877).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_close(self_: *mut c_void) -> i32 {
    todo!("port br_au_close")
}

/// Port of C `br_au_factory` (src/bridge.c:2896).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_au_factory(desc: *const c_void) -> *mut c_void {
    todo!("port br_au_factory")
}

/// Port of C `br_audio_component_register` (src/bridge.c:2976).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_audio_component_register(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_audio_component_register")
}

/// Port of C `br_vt_decompression_session_create` (src/bridge.c:3037).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_vt_decompression_session_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_vt_decompression_session_create")
}

/// C `BR_SECURITY` (src/bridge.c:3045).
const BR_SECURITY: &core::ffi::CStr = c"/System/Library/Frameworks/Security.framework/Versions/A/Security";

/// Port of C `br_security_symbol` (src/bridge.c:3047).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_security_symbol(name: *const c_char) -> *mut c_void {
    todo!("port br_security_symbol")
}

/// Port of C `br_ssl_ciphers_out` (src/bridge.c:3057).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ssl_ciphers_out(vm: *mut Vm, cpu: *mut Cpu, name: *const c_char) -> i32 {
    todo!("port br_ssl_ciphers_out")
}

/// Port of C `br_ssl_get_supported_ciphers` (src/bridge.c:3077).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ssl_get_supported_ciphers(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ssl_get_supported_ciphers")
}

/// Port of C `br_ssl_get_enabled_ciphers` (src/bridge.c:3082).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ssl_get_enabled_ciphers(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ssl_get_enabled_ciphers")
}

/// Port of C `br_ssl_set_enabled_ciphers` (src/bridge.c:3087).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ssl_set_enabled_ciphers(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ssl_set_enabled_ciphers")
}

/// Port of C `br_ssl_get_negotiated_cipher` (src/bridge.c:3106).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ssl_get_negotiated_cipher(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ssl_get_negotiated_cipher")
}

/// Port of C `br_cfuuid_bytes` (src/bridge.c:3127).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cfuuid_bytes(vm: *mut Vm, cpu: *mut Cpu, cache: *mut AtomicU64, sym: *const c_char) -> i32 {
    todo!("port br_cfuuid_bytes")
}

/// Port of C `br_cfuuid_constant` (src/bridge.c:3157).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cfuuid_constant(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cfuuid_constant")
}

/// Port of C `br_cfuuid_create` (src/bridge.c:3162).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cfuuid_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cfuuid_create")
}

/// C `BR_LIBXML2` (src/bridge.c:3174).
const BR_LIBXML2: &core::ffi::CStr = c"/usr/lib/libxml2.2.dylib";

/// Port of C `br_xml_push_ctxt` (src/bridge.c:3175).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_xml_push_ctxt(vm: *mut Vm, cpu: *mut Cpu, cache: *mut AtomicU64, sym: *const c_char, html: i32) -> i32 {
    todo!("port br_xml_push_ctxt")
}

/// Port of C `br_xml_create_push_parser_ctxt` (src/bridge.c:3208).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_xml_create_push_parser_ctxt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_xml_create_push_parser_ctxt")
}

/// Port of C `br_html_create_push_parser_ctxt` (src/bridge.c:3213).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_html_create_push_parser_ctxt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_html_create_push_parser_ctxt")
}

/// C `BR_CORESERVICES` (src/bridge.c:3227).
const BR_CORESERVICES: &core::ffi::CStr = c"/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices";

/// Port of C `br_be32` (src/bridge.c:3228).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_be32(p: *const u8) -> u32 {
    todo!("port br_be32")
}

/// Port of C `br_intel_only` (src/bridge.c:3232).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_intel_only(path: *const c_char) -> i32 {
    todo!("port br_intel_only")
}

/// Port of C `br_cf_symbol` (src/bridge.c:3262).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cf_symbol(cache: *mut AtomicU64, sym: *const c_char) -> *mut c_void {
    todo!("port br_cf_symbol")
}

/// Port of C `br_ls_check` (src/bridge.c:3276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ls_check(sym: *const c_char, url: u64) {
    todo!("port br_ls_check")
}

/// Port of C `br_ls_open` (src/bridge.c:3290).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ls_open(vm: *mut Vm, cpu: *mut Cpu, cache: *mut AtomicU64, sym: *const c_char) -> i32 {
    todo!("port br_ls_open")
}

/// Port of C `br_ls_open_cfurl` (src/bridge.c:3308).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ls_open_cfurl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ls_open_cfurl")
}

/// Port of C `br_ls_open_from_url_spec` (src/bridge.c:3315).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_ls_open_from_url_spec(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_ls_open_from_url_spec")
}

/// Port of C `br_availability_version_check` (src/bridge.c:3332).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_availability_version_check(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_availability_version_check")
}

/// Port of C `br_dlclose` (src/bridge.c:3352).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dlclose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dlclose")
}

/// Port of C `br_dlerror` (src/bridge.c:3357).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dlerror(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dlerror")
}

/// Port of C `br_dyld_image_count` (src/bridge.c:3362).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_count(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_count")
}

/// Port of C `br_dyld_image_header` (src/bridge.c:3367).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_header(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_header")
}

/// Port of C `br_dyld_image_name` (src/bridge.c:3374).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_name")
}

/// Port of C `br_dyld_image_vmaddr_slide` (src/bridge.c:3381).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_vmaddr_slide(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_vmaddr_slide")
}

/// Port of C `br_dyld_image_slide` (src/bridge.c:3388).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_slide(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_slide")
}

/// Port of C `br_dyld_image_uuid` (src/bridge.c:3398).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_uuid(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_uuid")
}

/// Port of C `br_dyld_register_add_image` (src/bridge.c:3423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_register_add_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_register_add_image")
}

/// Port of C `br_objc_add_load_image_func` (src/bridge.c:3429).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_objc_add_load_image_func(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_objc_add_load_image_func")
}

/// Port of C `br_objc_add_load_image_func2` (src/bridge.c:3435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_objc_add_load_image_func2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_objc_add_load_image_func2")
}

/// Port of C `br_cpu_capabilities` (src/bridge.c:3444).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cpu_capabilities(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_cpu_capabilities")
}

/// Port of C `br_dyld_shared_cache_range` (src/bridge.c:3452).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_shared_cache_range(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_shared_cache_range")
}

/// Port of C `br_dyld_lookup_section_info` (src/bridge.c:3461).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_lookup_section_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_lookup_section_info")
}

/// Port of C `br_dyld_lazy_load` (src/bridge.c:3471).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_lazy_load(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_lazy_load")
}

/// Port of C `br_dyld_register_remove_image` (src/bridge.c:3482).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_register_remove_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_register_remove_image")
}

/// Port of C `br_dyld_image_header_containing` (src/bridge.c:3488).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_header_containing(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_header_containing")
}

/// Port of C `br_dyld_image_path_containing` (src/bridge.c:3495).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_path_containing(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_path_containing")
}

/// Port of C `br_dyld_image_containing` (src/bridge.c:3502).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_image_containing(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_image_containing")
}

/// Port of C `br_dyld_prog_image_header` (src/bridge.c:3507).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_prog_image_header(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_prog_image_header")
}

/// Port of C `br_main_segment_or_section` (src/bridge.c:3516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_main_segment_or_section(seg: *const c_char, sect: *const c_char) -> u64 {
    todo!("port br_main_segment_or_section")
}

/// Port of C `br_getsegbyname` (src/bridge.c:3545).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_getsegbyname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_getsegbyname")
}

/// Port of C `br_io_create_plugin_interface` (src/bridge.c:3554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_io_create_plugin_interface(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_io_create_plugin_interface")
}

/// Port of C `br_getsectbyname` (src/bridge.c:3562).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_getsectbyname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_getsectbyname")
}

/// Port of C `br_dyld_build_field` (src/bridge.c:3569).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_build_field(vm: *mut Vm, cpu: *mut Cpu, mh: u64, field: i32) -> i32 {
    todo!("port br_dyld_build_field")
}

/// Port of C `br_dyld_program_sdk_version` (src/bridge.c:3576).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_program_sdk_version(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_program_sdk_version")
}

/// Port of C `br_dyld_program_min_os_version` (src/bridge.c:3581).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_program_min_os_version(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_program_min_os_version")
}

/// Port of C `br_dyld_sdk_version` (src/bridge.c:3586).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_sdk_version(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_sdk_version")
}

/// Port of C `br_dyld_min_os_version` (src/bridge.c:3591).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_min_os_version(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_min_os_version")
}

/// Port of C `br_dyld_active_platform` (src/bridge.c:3596).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_active_platform(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_active_platform")
}

/// Port of C `br_dyld_program_sdk_at_least` (src/bridge.c:3603).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_program_sdk_at_least(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_program_sdk_at_least")
}

/// Port of C `br_dyld_program_minos_at_least` (src/bridge.c:3608).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_program_minos_at_least(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_program_minos_at_least")
}

/// Port of C `br_dyld_sdk_at_least` (src/bridge.c:3613).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_sdk_at_least(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_sdk_at_least")
}

/// Port of C `br_dyld_minos_at_least` (src/bridge.c:3618).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_minos_at_least(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_minos_at_least")
}

/// Port of C `br_dyld_is_memory_immutable` (src/bridge.c:3623).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_is_memory_immutable(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_is_memory_immutable")
}

/// Port of C `br_dyld_cache_some_image_overridden` (src/bridge.c:3628).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_cache_some_image_overridden(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_cache_some_image_overridden")
}

/// Port of C `br_dyld_cache_contains_path` (src/bridge.c:3633).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_dyld_cache_contains_path(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port br_dyld_cache_contains_path")
}

/// C `BrHandler` (bridge.c:3640).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrHandler {
    pub name: *const c_char,
    pub fn_: Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32>,
}

const _: () = {
    assert!(core::mem::offset_of!(BrHandler, name) == 0);
    assert!(core::mem::offset_of!(BrHandler, fn_) == 8);
    assert!(core::mem::size_of::<BrHandler>() == 16);
    assert!(core::mem::align_of::<BrHandler>() == 8);
};

impl Default for BrHandler {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/bridge.c:3645
/// C `static const BrHandler[343] g_br_handlers` (src/bridge.c:3645).
static G_BR_HANDLERS: crate::util::RacyCell<[BrHandler; 343]> =
    // SAFETY: all-zero bytes are a valid `[BrHandler; 343]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `br_handler` (src/bridge.c:3991).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_handler(name: *const c_char) -> Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32> {
    todo!("port br_handler")
}

/// Port of C `br_lib` (src/bridge.c:3999).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_lib(api: *const ApiLibrary) -> *mut BrLib {
    todo!("port br_lib")
}

/// Port of C `br_note_stolen_signals` (src/bridge.c:4028).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_note_stolen_signals(before: *const libc::sigaction, install_name: *const c_char) {
    todo!("port br_note_stolen_signals")
}

/// Port of C `ocerz_bridge_host_library` (src/bridge.c:4040).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_host_library(install_name: *const c_char) -> *mut c_void {
    todo!("port ocerz_bridge_host_library")
}

/// C `static void *(*)(const char *) g_br_host_sym` (src/bridge.c:4087).
static G_BR_HOST_SYM: crate::util::RacyCell<Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_bridge_set_host_symbol` (src/bridge.c:4089).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_set_host_symbol(sym: Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>) {
    todo!("port ocerz_bridge_set_host_symbol")
}

/// Port of C `ocerz_bridge_host_symbol` (src/bridge.c:4094).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_host_symbol(install_name: *const c_char, host_sym: *const c_char) -> *mut c_void {
    todo!("port ocerz_bridge_host_symbol")
}

/// Port of C `br_stack_slot` (src/bridge.c:4108).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_stack_slot(sig: *const AbiSig, argpos: i32) -> i32 {
    todo!("port br_stack_slot")
}

/// Port of C `br_int_register` (src/bridge.c:4125).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_int_register(sig: *const AbiSig, argpos: i32) -> i32 {
    todo!("port br_int_register")
}

/// Port of C `br_bind_structs` (src/bridge.c:4140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_bind_structs(api: *const ApiLibrary, e: *const ApiEntry, fn_: *mut BridgeFn) -> i32 {
    todo!("port br_bind_structs")
}

/// Port of C `br_bind_inplace` (src/bridge.c:4177).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_bind_inplace(e: *const ApiEntry, fn_: *mut BridgeFn) -> i32 {
    todo!("port br_bind_inplace")
}

/// C `BR_WAITS_NOT` (src/bridge.c).
const BR_WAITS_NOT: i64 = 0;

/// C `BR_WAITS` (src/bridge.c).
const BR_WAITS: i64 = 1;

/// C `BR_WAITS_RESTART` (src/bridge.c).
const BR_WAITS_RESTART: i64 = 2;

/// Port of C `br_waits` (src/bridge.c:4198).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_waits(host: *const c_char) -> i32 {
    todo!("port br_waits")
}

/// Port of C `br_make` (src/bridge.c:4216).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_make(api: *const ApiLibrary, e: *const ApiEntry) -> *mut BridgeFn {
    todo!("port br_make")
}

/// Port of C `ocerz_bridge_lookup` (src/bridge.c:4262).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_lookup(lib: *const c_char, sym: *const c_char) -> *const BridgeFn {
    todo!("port ocerz_bridge_lookup")
}

thread_local! {
    /// C `static __thread struct OcerzBridgeFrame g_br_frame` (src/bridge.c:4290).
    static G_BR_FRAME: core::cell::UnsafeCell<BridgeFrame> =
        // SAFETY: all-zero bytes are a valid `BridgeFrame` (null pointers, zero depth and level).
        const { core::cell::UnsafeCell::new(unsafe { core::mem::zeroed() }) };
}

/// Port of C `ocerz_bridge_in_flight` (src/bridge.c:4292): the host call the thread is in, if any.
///
/// # Safety
///
/// The frame is the calling thread's.
pub unsafe fn bridge_in_flight() -> *const BridgeFrame {
    let f = br_frame();
    // SAFETY: the thread's own frame.
    if unsafe { (*f).depth } > 0 {
        f
    } else {
        core::ptr::null()
    }
}

/// C `static _Atomic(uint64_t) g_br_levels` (src/bridge.c:4297).
static G_BR_LEVELS: AtomicU64 = AtomicU64::new(0);

/// Port of C `br_new_level` (src/bridge.c:4299).
fn br_new_level() -> u64 {
    G_BR_LEVELS.fetch_add(1, Relaxed) + 1
}

/// Port of C `ocerz_bridge_guest_enter` (src/bridge.c:4304): guest code entered from a host call (a callback): the
/// frame saved and a fresh one of a new level begun, around the saved one.
///
/// # Safety
///
/// `saved` writable and kept until bridge_guest_leave.
pub unsafe fn bridge_guest_enter(saved: *mut BridgeFrame) {
    let f = br_frame();
    // SAFETY: per the contract; the thread's own frame.
    unsafe {
        *saved = *f;
        *f = BridgeFrame {
            around: saved,
            level: br_new_level(),
            ..core::mem::zeroed()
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
/// The frame is the calling thread's.
pub unsafe fn bridge_callback_frame() -> *const BridgeFrame {
    // SAFETY: the thread's own frame.
    unsafe { (*br_frame()).around }
}

/// Port of C `ocerz_bridge_postfork_child` (src/bridge.c:4326): the bridge's locks made fresh in a fork's child.
pub fn bridge_postfork_child() {
    // SAFETY: only the forking thread runs in the child.
    unsafe {
        *G_BR_LIBS_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER;
        *G_BR_FN_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER;
        *G_BR_HOST_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER;
    }
}

/// Port of C `ocerz_bridge_guest_leave` (src/bridge.c:4334).
///
/// # Safety
///
/// `saved` the frame bridge_guest_enter saved.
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
/// The pointer is the calling thread's and lives as long as it.
pub unsafe fn bridge_depth_ptr() -> *const i32 {
    // SAFETY: the thread's own frame.
    unsafe { &raw const (*br_frame()).depth }
}

/// Port of C `br_logging` (src/bridge.c:4360).
fn br_logging() -> i32 {
    todo!("port br_logging")
}

/// Port of C `br_convert_structs` (src/bridge.c:4370).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_convert_structs(fn_: *const BridgeFn, cpu: *mut Cpu, copies: *mut [u64; 16]) {
    todo!("port br_convert_structs")
}

/// C `BrInplaceSwap` (bridge.c:4408).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BrInplaceSwap {
    pub at: u64,
    pub guest: u64,
    pub native: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(BrInplaceSwap, at) == 0);
    assert!(core::mem::offset_of!(BrInplaceSwap, guest) == 8);
    assert!(core::mem::offset_of!(BrInplaceSwap, native) == 16);
    assert!(core::mem::size_of::<BrInplaceSwap>() == 24);
    assert!(core::mem::align_of::<BrInplaceSwap>() == 8);
};

impl Default for BrInplaceSwap {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `br_convert_inplace` (src/bridge.c:4414).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_convert_inplace(fn_: *const BridgeFn, cpu: *mut Cpu, swaps: *mut BrInplaceSwap) -> i32 {
    todo!("port br_convert_inplace")
}

/// Port of C `br_cross_structs` (src/bridge.c:4442).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cross_structs(fn_: *const BridgeFn, cpu: *mut Cpu) -> i32 {
    todo!("port br_cross_structs")
}

/// Port of C `br_trace_str` (src/bridge.c:4462).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_trace_str(a: u64, out: *mut c_char) -> *const c_char {
    todo!("port br_trace_str")
}

/// C `BR_TRACE_WORDS` (src/bridge.c:4482).
const BR_TRACE_WORDS: u64 = 16u64;

/// Port of C `br_trace_wanted` (src/bridge.c:4483).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_trace_wanted(sym: *const c_char) -> i32 {
    todo!("port br_trace_wanted")
}

// TODO(port): C function-like macro `ENV_TRACE_CHAIN` at src/bridge.c:4509

/// Port of C `br_cross` (src/bridge.c:4511).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cross(fn_: *const BridgeFn, cpu: *mut Cpu) -> i32 {
    todo!("port br_cross")
}

/// Port of C `br_cross_waiting` (src/bridge.c:4536).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_cross_waiting(fn_: *const BridgeFn, cpu: *mut Cpu) -> i32 {
    todo!("port br_cross_waiting")
}

/// Port of C `ocerz_bridge_invoke` (src/bridge.c:4572).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn bridge_invoke(vm: *mut Vm, cpu: *mut Cpu, fn_: *const BridgeFn) -> i32 {
    todo!("port ocerz_bridge_invoke")
}

/// Port of C `br_row_cmp` (src/bridge.c:4615).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn br_row_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port br_row_cmp")
}

/// Port of C `ocerz_bridge_report` (src/bridge.c:4622).
pub fn bridge_report() {
    todo!("port ocerz_bridge_report")
}

/// The calling thread's bridge frame (C's `__thread` g_br_frame), which signal handlers and the crash report read
/// through a pointer.
fn br_frame() -> *mut BridgeFrame {
    G_BR_FRAME.with(core::cell::UnsafeCell::get)
}
