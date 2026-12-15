//! Command-line parsing and the entry point.
//!
//! Three startup decisions are made here rather than lazily.  Some shared-cache
//! images' Objective-C categories must be visible before any class is realized,
//! because a dlopen registers them too late for classes that already exist:
//! CoreSpotlight adds encodeWithCSCoder: categories to Foundation's collection
//! classes, and without them the indexing AppKit kicks off about 20 s into a
//! session throws an unrecognized-selector NSException inside a dispatch block
//! and takes the process down.  A default list is preloaded;
//! OCERZ_PRELOAD_OBJC=@cat preloads every category-bearing image instead.
//!
//! The process also starts in the single-observer ("plain") memory model and
//! only retires it when a second observer actually appears - a thread, a
//! fork/spawn, a hostwq worker or a writable shared mapping - which the syscall
//! layer does through ocerz_jit_require_ordered().  Whether the processor keeps
//! the order for it (hardware TSO, src/cpu.c) is decided here as well, on the
//! main thread and after OCERZ_EXE_ENV, so a per-program OCERZ_NO_HW_TSO counts.
//! OCERZ_NOJIT_EXE interprets only the processes whose command line matches,
//! and since the environment inherits through Wine's exec chain that singles
//! one process out for the full-visibility interpreter while the rest stay on
//! the JIT.
//! OCERZ_STRACE_EXE turns on the syscall trace the same way, for one process of
//! Wine's tree instead of all of them, and OCERZ_EXE_ENV sets variables the same
//! way: "cs2.exe:OCERZ_NO_SUPERBLOCK=1,OCERZ_TSO_STRICT=1;other.exe:..." gives
//! each listed process its own JIT knobs before any of them is read.  A process whose loader is named wine is
//! marked as one of Wine's, which fixes the base of its memory arena (see mem.c).
//! So is one whose program carries a WINE_RESERVE segment, the range Wine's
//! preloader keeps for Windows: CrossOver starts each process through a link
//! named after the program, and for a hard link realpath keeps that name, so its
//! cmd.exe started with the ordinary layout and died reserving the low-shadow
//! base its Wine parent handed down.  OCERZ_NO_WINE_SEGMENT_DETECT=1 goes back
//! to the name alone.
//! OCERZ_STDERR_FILE appends every process's standard error to one file before
//! anything else runs: Chromium and others start their children with standard
//! error closed or pointed at nothing, and a child that dies early under ocerz
//! otherwise leaves no trace of why.
//!
//! The third decision is which universe the guest binds against.  -native and
//! -cache pick the mode outright and the last one on the command line wins;
//! with neither, OCERZ_MODE decides, which is how a child inherits the mode
//! across a spawn or an exec, so a value there that is neither native nor cache
//! is refused rather than quietly ignored.  Native mode has no static loader
//! path at all - a program that links against nothing has nothing to bridge
//! into - so a non-dynamic image is refused before the VM starts.
//!
//! The loader is handed a copy of the environment, not environ itself.  Loading
//! a guest in native mode opens the host's own frameworks, and their
//! initializers run then: CoreFoundation's calls setenv for
//! __CF_USER_TEXT_ENCODING, which reallocates environ and frees the array a
//! pointer taken earlier still names.  The guest's initial stack is built from
//! that pointer only after loading, so it read freed memory, and whether that
//! crashed depended on whether the block had been reused yet - which it was when
//! the environment happened to be the size bash passes and not the size zsh
//! passes.  The copy is taken once, owns its strings, and lives as long as the
//! process, so no framework the guest makes ocerz open can pull the guest's
//! environment out from under it.  It is also older than the CFProcessPath
//! variable bridge.c sets for the length of CoreFoundation's initializer to give
//! native CoreFoundation the guest's executable as the process path, so the
//! guest's initial stack never carries that variable, and the host environment,
//! which the guest's environ names, holds it only while that initializer runs.
//!
//! A program named by its application bundle runs the bundle's executable
//! (src/bundle.c): CFBundleExecutable from Contents/Info.plist, read as XML or
//! as a binary property list, or, when that cannot be read, the bundle's own
//! name, under Contents/MacOS.  Remote Desktop Manager's Info.plist is binary and its
//! executable is RemoteDesktopManager, so the name alone did not find it.  Steam's launch
//! options substitute the bundle for %command%, so without this a game
//! launched from Steam as "ocerz %command%" ended at once with "cannot read".
//! The guest's argv[0] becomes the executable's path, as it is for a bundle
//! started by the system.
//!
//! DYLD_INSERT_LIBRARIES names libraries for the guest, but the host's dyld
//! reads it first and loads their arm64 slices into ocerz itself.  Steam sets
//! it to its loader and overlay for every game it launches, and inside ocerz
//! they broke startup within half a second.  So ocerz started with the variable
//! set moves it to OCERZ_GUEST_DYLD_INSERT_LIBRARIES, removes it and re-executes
//! itself, which keeps the process ID Steam tracks; the clean copy puts the
//! variable back before the guest's environment is taken, so the guest sees it
//! as it was set and the loader inserts the libraries into the guest alone.
//!
//! `ocerz -aot image...` fills the translation cache with the images' code
//! without running it (src/dyld.c loads, src/jit.c translates; see "Ahead of
//! time" there), and with them the disk dylibs and bundles the program's
//! earlier launches loaded, by dlopen too (its profile's .images), or, when
//! there is no record of any, every disk dylib it loads statically;
//! -aot-deps does every static one whatever the profile says.  `ocerz
//! -aot-all` does every program that has a profile (its .path), the most
//! recently launched first, which is what a new build of ocerz, whose store
//! starts empty, wants run once.  An executable is loaded as the main image of a process, so
//! with more than one each image is done by a child of its own, one after the
//! other; a dylib or bundle named after a single executable is loaded into that
//! executable's process, and one named alone gets a process with no main image.
//! Before that, -aot reads which programs the named executables were seen to
//! execute (their profiles, src/tcache.c) and, when there are any, does the
//! named images in a child as above and then each of those programs in a child
//! of its own; the children get OCERZ_AOT_NO_EXECS=1, so nothing is done twice.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::vm::Vm;

/// Port of C `env_snapshot` (src/main.c:126).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn env_snapshot(env: *mut *mut c_char) -> *mut *mut c_char {
    todo!("port env_snapshot")
}

/// Port of C `aot_spawn` (src/main.c:144).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn aot_spawn(self_: *const c_char, deps: i32, n: i32, images: *mut *mut c_char) -> i32 {
    todo!("port aot_spawn")
}

/// Port of C `aot_execs` (src/main.c:160).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn aot_execs(n: i32, images: *mut *mut c_char, out: *mut *mut c_char, cap: i32) -> i32 {
    todo!("port aot_execs")
}

/// Port of C `aot_all` (src/main.c:188).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn aot_all(self_: *const c_char) -> i32 {
    todo!("port aot_all")
}

/// Port of C `aot_main` (src/main.c:217).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn aot_main(vm: *mut Vm, n: i32, images: *mut *mut c_char, deps: i32, self_: *const c_char) -> i32 {
    todo!("port aot_main")
}

/// Port of C `usage` (src/main.c:250).
fn usage() {
    todo!("port usage")
}

/// Port of C `x86_header` (src/main.c:261).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x86_header(
    path: *const c_char,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> *const crate::macho::MachHeader64 {
    todo!("port x86_header")
}

/// Port of C `has_wine_reserve` (src/main.c:290).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn has_wine_reserve(path: *const c_char) -> i32 {
    todo!("port has_wine_reserve")
}

/// Port of C `image_low_vmaddr` (src/main.c:311).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn image_low_vmaddr(path: *const c_char) -> u64 {
    todo!("port image_low_vmaddr")
}

/// Port of C `is_wine_loader` (src/main.c:332).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn is_wine_loader(path: *const c_char) -> i32 {
    todo!("port is_wine_loader")
}

/// Port of C `apply_wine_defaults` (src/main.c:344).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn apply_wine_defaults(path: *const c_char) {
    todo!("port apply_wine_defaults")
}

/// C `MOCK_KEYCHAIN_ARGS` (src/main.c:359).
const MOCK_KEYCHAIN_ARGS: u64 = 512u64;

/// Port of C `mock_keychain_argv` (src/main.c:361).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mock_keychain_argv(path: *const c_char, argc: *mut i32, argv: *mut *mut c_char) -> *mut *mut c_char {
    todo!("port mock_keychain_argv")
}

/// Port of C `has_x86_64` (src/main.c:383).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn has_x86_64(path: *const c_char) -> i32 {
    todo!("port has_x86_64")
}

/// Port of C `run_launch_script` (src/main.c:416).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn run_launch_script(path: *const c_char, argv: *mut *mut c_char, first: i32) -> i32 {
    todo!("port run_launch_script")
}

/// Port of C `reexec_without_host_insertion` (src/main.c:474).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn reexec_without_host_insertion(argv: *mut *mut c_char) {
    todo!("port reexec_without_host_insertion")
}

/// Port of C `restore_guest_insertion` (src/main.c:491).
fn restore_guest_insertion() {
    todo!("port restore_guest_insertion")
}

// TODO(port): initializer at src/main.c:512
/// C `static int g_objc_fork_ok` (src/main.c:512).
static G_OBJC_FORK_OK: AtomicI32 = AtomicI32::new(0);

/// Port of C `main` (src/main.c:514).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn main(argc: i32, argv: *mut *mut c_char) -> i32 {
    todo!("port main")
}
