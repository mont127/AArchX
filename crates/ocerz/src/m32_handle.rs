//! m32's pointer rule (include/ocerz/m32.h).
//!
//! The guest never holds a host address.  A host pointer inside the window is the guest address it already is; a
//! host object with a guest twin (a guest ObjC object, a guest CFConstantString, a guest block) is that twin; any
//! other host pointer gets an 8-byte handle cell in [M32_HANDLE_LO, M32_HANDLE_HI): word 0 is an isa word the
//! Objective-C layer fills (0 until then), word 1 the cell's index.  Reading through a handle therefore sees a sane
//! isa and nothing else of the host object.
//!
//! ponytail: one global lock and handles that are never freed; the per-minute log line counts them, and per-object
//! lifetime (associated-object dealloc hooks) comes in if the count grows per frame.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `Map` (m32_handle.c:20).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Map {
    pub key: *mut u64,
    pub val: *mut u32,
    pub cap: u32,
    pub n: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Map, key) == 0);
    assert!(core::mem::offset_of!(Map, val) == 8);
    assert!(core::mem::offset_of!(Map, cap) == 16);
    assert!(core::mem::offset_of!(Map, n) == 20);
    assert!(core::mem::size_of::<Map>() == 24);
    assert!(core::mem::align_of::<Map>() == 8);
};

impl Default for Map {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_handle.c:22
/// C `static pthread_mutex_t g_lock` (src/m32_handle.c:22).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void ** g_host` (src/m32_handle.c:23).
static G_HOST: core::sync::atomic::AtomicPtr<*mut c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_ncells` (src/m32_handle.c:24).
static G_NCELLS: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_cap` (src/m32_handle.c:24).
static G_CAP: AtomicU32 = AtomicU32::new(0);

/// C `static Map g_by_host` (src/m32_handle.c:25).
static G_BY_HOST: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_alias` (src/m32_handle.c:26).
static G_ALIAS: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_alias_rev` (src/m32_handle.c:27).
static G_ALIAS_REV: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void ** g_alias_host` (src/m32_handle.c:28).
static G_ALIAS_HOST: core::sync::atomic::AtomicPtr<*mut c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_nalias` (src/m32_handle.c:29).
static G_NALIAS: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_alias_cap` (src/m32_handle.c:29).
static G_ALIAS_CAP: AtomicU32 = AtomicU32::new(0);

/// C `static volatile int g_have_alias` (src/m32_handle.c:30).
static G_HAVE_ALIAS: AtomicI32 = AtomicI32::new(0);

/// Port of C `mix` (src/m32_handle.c:32).
fn mix(k: u64) -> u32 {
    todo!("port mix")
}

/// Port of C `map_get` (src/m32_handle.c:34).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_get(m: *const Map, k: u64, v: *mut u32) -> i32 {
    todo!("port map_get")
}

/// Port of C `map_put` (src/m32_handle.c:48).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_put(m: *mut Map, k: u64, v: u32) {
    todo!("port map_put")
}

/// Port of C `map_del` (src/m32_handle.c:72).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_del(m: *mut Map, k: u64) {
    todo!("port map_del")
}

/// Port of C `m32_is_handle` (src/m32_handle.c:94).
pub fn m32_is_handle(g: u32) -> i32 {
    todo!("port m32_is_handle")
}

/// Port of C `m32_host` (src/m32_handle.c:99).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_host(g: u32) -> *mut c_void {
    todo!("port m32_host")
}

/// Port of C `m32_handle` (src/m32_handle.c:119).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_handle(host: *mut c_void) -> u32 {
    todo!("port m32_handle")
}

/// Port of C `m32_handle_twin_lookup` (src/m32_handle.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_handle_twin_lookup(host: *mut c_void) -> u32 {
    todo!("port m32_handle_twin_lookup")
}

/// C `static uint32_t * g_alias_free` (src/m32_handle.c:165).
static G_ALIAS_FREE: core::sync::atomic::AtomicPtr<u32> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_nfree` (src/m32_handle.c:166).
static G_NFREE: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_free_cap` (src/m32_handle.c:166).
static G_FREE_CAP: AtomicU32 = AtomicU32::new(0);

/// Port of C `m32_alias` (src/m32_handle.c:168).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_alias(g: u32, host: *mut c_void) {
    todo!("port m32_alias")
}

/// Port of C `m32_unalias` (src/m32_handle.c:191).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_unalias(g: u32, host: *mut c_void) {
    todo!("port m32_unalias")
}

/// Port of C `m32_handle_count` (src/m32_handle.c:208).
pub fn m32_handle_count() -> u32 {
    todo!("port m32_handle_count")
}

/// Port of C `m32_cstring` (src/m32_handle.c:214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_cstring(host: *const c_char) -> u32 {
    todo!("port m32_cstring")
}
