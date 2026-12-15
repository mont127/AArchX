//! m32's exports and its trap (include/ocerz/m32.h).
//!
//! Every import of a system library becomes an export with an id; its address is M32_TRAP(id).  The table is a fixed
//! array indexed by id, so the trap reads it without a lock; entries are only ever added, under g_lock.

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
use crate::m32::M32Export;
use crate::m32::M32Special;
use crate::vm::Vm;

/// C `int m32_log_imports`.
pub static M32_LOG_IMPORTS: AtomicI32 = AtomicI32::new(0);

/// Port of C `host_is_code` (src/m32_bridge.c:29).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_is_code(p: *mut c_void) -> i32 {
    todo!("port host_is_code")
}

/// C `static M32Export *[512] g_live` (src/m32_bridge.c:66).
static G_LIVE: crate::util::RacyCell<[*mut M32Export; 512]> =
    // SAFETY: all-zero bytes are a valid `[*mut M32Export; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nlive` (src/m32_bridge.c:67).
static G_NLIVE: AtomicI32 = AtomicI32::new(0);

/// C `static void *[512] g_live_seen` (src/m32_bridge.c:68).
static G_LIVE_SEEN: crate::util::RacyCell<[*mut c_void; 512]> =
    // SAFETY: all-zero bytes are a valid `[*mut c_void; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_fill_data` (src/m32_bridge.c:70).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn m32_fill_data(e: *mut M32Export) {
    todo!("port m32_fill_data")
}

/// Port of C `m32_refresh_data` (src/m32_bridge.c:89).
pub fn m32_refresh_data() {
    todo!("port m32_refresh_data")
}

/// C `static M32Export *[65520] g_exports` (src/m32_bridge.c:108).
static G_EXPORTS: crate::util::RacyCell<[*mut M32Export; 65520]> =
    // SAFETY: all-zero bytes are a valid `[*mut M32Export; 65520]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_bridge.c:109
/// C `static uint32_t g_next` (src/m32_bridge.c:109).
static G_NEXT: AtomicU32 = AtomicU32::new(0);

// TODO(port): initializer at src/m32_bridge.c:110
/// C `static pthread_mutex_t g_lock` (src/m32_bridge.c:110).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `M32_IX_CAP` (src/m32_bridge.c:115).
const M32_IX_CAP: u64 = 0x20000u64;

/// C `static uint16_t[131072] g_by_name` (src/m32_bridge.c:117).
static G_BY_NAME: crate::util::RacyCell<[u16; 131072]> =
    // SAFETY: all-zero bytes are a valid `[u16; 131072]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint16_t[131072] g_by_fn` (src/m32_bridge.c:117).
static G_BY_FN: crate::util::RacyCell<[u16; 131072]> =
    // SAFETY: all-zero bytes are a valid `[u16; 131072]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `name_hash` (src/m32_bridge.c:119).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn name_hash(s: *const c_char) -> u32 {
    todo!("port name_hash")
}

/// Port of C `fn_hash` (src/m32_bridge.c:127).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fn_hash(fn_: *const c_void) -> u32 {
    todo!("port fn_hash")
}

/// Port of C `name_slot` (src/m32_bridge.c:133).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn name_slot(name: *const c_char) -> *mut u16 {
    todo!("port name_slot")
}

/// Port of C `publish` (src/m32_bridge.c:142).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn publish(id: u32, e: *mut M32Export) {
    todo!("port publish")
}

/// C `Seen` (m32_bridge.c:156).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub next: *mut Seen,
    pub key: [c_char; 0],
}

const _: () = {
    assert!(core::mem::offset_of!(Seen, next) == 0);
    assert!(core::mem::offset_of!(Seen, key) == 8);
    assert!(core::mem::size_of::<Seen>() == 8);
    assert!(core::mem::align_of::<Seen>() == 8);
};

impl Default for Seen {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Seen * g_seen` (src/m32_bridge.c:157).
static G_SEEN: core::sync::atomic::AtomicPtr<Seen> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `m32_log_once` (src/m32_bridge.c:159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_log_once(what: *const c_char, name: *const c_char) {
    todo!("port m32_log_once")
}

/// Port of C `m32_export_hostfn` (src/m32_bridge.c:178).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_export_hostfn(fn_: *mut c_void, gnote: *const c_char, hnote: *const c_char) -> u32 {
    todo!("port m32_export_hostfn")
}

/// Port of C `m32_export_by_id` (src/m32_bridge.c:209).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_export_by_id(id: u32) -> *mut M32Export {
    todo!("port m32_export_by_id")
}

/// C `static uint32_t[65520] g_trap_slots` (src/m32_bridge.c:219).
static G_TRAP_SLOTS: crate::util::RacyCell<[u32; 65520]> =
    // SAFETY: all-zero bytes are a valid `[u32; 65520]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_trap_slot` (src/m32_bridge.c:221).
pub fn m32_trap_slot(trap: u64) -> u32 {
    todo!("port m32_trap_slot")
}

/// C `static void *(*)(void *, const char *) g_hud_lookup` (src/m32_bridge.c:250).
static G_HUD_LOOKUP: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_hud_start` (src/m32_bridge.c:252).
pub fn m32_hud_start() {
    todo!("port m32_hud_start")
}

/// Port of C `hud_wrap` (src/m32_bridge.c:265).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hud_wrap(sym: *const c_char, fn_: *mut c_void) -> *mut c_void {
    todo!("port hud_wrap")
}

/// Port of C `m32_export_special` (src/m32_bridge.c:274).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_export_special(name: *const c_char, fn_: M32Special) -> u32 {
    todo!("port m32_export_special")
}

/// Port of C `m32_refill_data` (src/m32_bridge.c:294).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_refill_data(name: *const c_char) {
    todo!("port m32_refill_data")
}

/// Port of C `m32_export` (src/m32_bridge.c:304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_export(lib: *const c_char, name: *const c_char) -> u32 {
    todo!("port m32_export")
}

/// Port of C `m32_fastcall` (src/m32_bridge.c:416).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_fastcall(vm: *mut Vm, cpu: *mut Cpu, trap: u32) -> i32 {
    todo!("port m32_fastcall")
}

/// Port of C `m32_trap` (src/m32_bridge.c:437).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port m32_trap")
}

/// Port of C `trap_dispatch` (src/m32_bridge.c:448).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn trap_dispatch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port trap_dispatch")
}
