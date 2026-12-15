//! IOKit's registry calls that name a plane, a class or a path with an io_name_t or io_string_t (include/ocerz/m32.h).
//!
//! Those are char arrays, which the i386 database cannot describe: it marked the calls unsupported-type, and they
//! answered 0 - success - writing nothing.  Wine's Mac driver finds a display's GPU by climbing from its registry entry
//! to the IOPCIDevice above it with IORegistryEntryGetParentEntry until the call fails at the root, and given success and
//! no parent it climbed forever (explorer.exe /desktop at 100% CPU).  The arrays are the guest's own bytes either way,
//! and an io_object_t is a 32-bit Mach port name on both sides, so each call is made as it stands with its names and its
//! out-words in guest memory.  Only the CFTypeRefs cross: a key or an allocator in, a property or a path out.  The
//! notification calls, whose callbacks would need the guest's, are not here.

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

// TODO(port): C function-like macro `RET` at src/m32_iokit.c:20

// TODO(port): C function-like macro `A` at src/m32_iokit.c:21

// TODO(port): C function-like macro `G` at src/m32_iokit.c:22

/// C `PARENT` (src/m32_iokit.c).
const PARENT: i64 = 0;

/// C `CHILD` (src/m32_iokit.c).
const CHILD: i64 = 1;

/// C `PARENT_ITER` (src/m32_iokit.c).
const PARENT_ITER: i64 = 2;

/// C `CHILD_ITER` (src/m32_iokit.c).
const CHILD_ITER: i64 = 3;

/// C `NAME_IN_PLANE` (src/m32_iokit.c).
const NAME_IN_PLANE: i64 = 4;

/// C `LOCATION` (src/m32_iokit.c).
const LOCATION: i64 = 5;

/// C `PATH` (src/m32_iokit.c).
const PATH: i64 = 6;

/// C `CREATE_ITER` (src/m32_iokit.c).
const CREATE_ITER: i64 = 7;

/// C `REGISTRY_ITER` (src/m32_iokit.c).
const REGISTRY_ITER: i64 = 8;

/// C `NAME` (src/m32_iokit.c).
const NAME: i64 = 9;

/// C `CLASS` (src/m32_iokit.c).
const CLASS: i64 = 10;

/// C `IN_PLANE` (src/m32_iokit.c).
const IN_PLANE: i64 = 11;

/// C `CONFORMS` (src/m32_iokit.c).
const CONFORMS: i64 = 12;

/// C `FROM_PATH` (src/m32_iokit.c).
const FROM_PATH: i64 = 13;

/// C `COPY_PATH` (src/m32_iokit.c).
const COPY_PATH: i64 = 14;

/// C `SEARCH` (src/m32_iokit.c).
const SEARCH: i64 = 15;

/// C `NFN` (src/m32_iokit.c).
const NFN: i64 = 16;

// TODO(port): initializer at src/m32_iokit.c:34
/// C `static const char *const[16] g_names` (src/m32_iokit.c:34).
static G_NAMES: crate::util::RacyCell<[*const c_char; 16]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void *[16] g_fn` (src/m32_iokit.c:41).
static G_FN: crate::util::RacyCell<[*mut c_void; 16]> =
    // SAFETY: all-zero bytes are a valid `[*mut c_void; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_iokit.c:42
/// C `static pthread_once_t g_once` (src/m32_iokit.c:42).
static G_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `load` (src/m32_iokit.c:44).
fn load() {
    todo!("port load")
}

/// Port of C `fn` (src/m32_iokit.c:51).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fn_(which: i32) -> *mut c_void {
    todo!("port fn")
}

/// C `KERN_FAILURE_` (src/m32_iokit.c:57).
const KERN_FAILURE_: u64 = 5u64;

// TODO(port): C function-like macro `CALL` at src/m32_iokit.c:58

/// Port of C `sp_parent` (src/m32_iokit.c:61).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_parent(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_parent")
}

/// Port of C `sp_child` (src/m32_iokit.c:62).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_child(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_child")
}

/// Port of C `sp_parent_iter` (src/m32_iokit.c:63).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_parent_iter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_parent_iter")
}

/// Port of C `sp_child_iter` (src/m32_iokit.c:64).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_child_iter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_child_iter")
}

/// Port of C `sp_name_in_plane` (src/m32_iokit.c:65).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_name_in_plane(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_name_in_plane")
}

/// Port of C `sp_location` (src/m32_iokit.c:66).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_location(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_location")
}

/// Port of C `sp_path` (src/m32_iokit.c:67).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_path(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_path")
}

/// Port of C `sp_create_iter` (src/m32_iokit.c:69).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_create_iter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_create_iter")
}

/// Port of C `sp_registry_iter` (src/m32_iokit.c:70).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_registry_iter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_registry_iter")
}

/// Port of C `sp_name` (src/m32_iokit.c:72).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_name")
}

/// Port of C `sp_class` (src/m32_iokit.c:73).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_class")
}

/// Port of C `sp_in_plane` (src/m32_iokit.c:76).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_in_plane(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_in_plane")
}

/// Port of C `sp_conforms` (src/m32_iokit.c:81).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_conforms(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_conforms")
}

/// Port of C `sp_from_path` (src/m32_iokit.c:88).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_from_path(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_from_path")
}

/// Port of C `sp_copy_path` (src/m32_iokit.c:94).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_copy_path(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_copy_path")
}

/// Port of C `sp_search` (src/m32_iokit.c:101).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_search(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_search")
}

/// C `const M32SpecialEntry[17] m32_iokit_specials`.
pub static M32_IOKIT_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
