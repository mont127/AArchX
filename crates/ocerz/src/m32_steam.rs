//! The Steam bridge for i386 programs (include/ocerz/m32.h).
//!
//! A 32-bit Mac game ships Valve's i386 libsteam_api.dylib, which asks the running Steam where its client lives (Steam
//! answers the processes it launched itself, so the game starts from Steam with `ocerz -native %command%` as its
//! launch options), loads <there>/steamclient.dylib and calls CreateInterface for each interface version it was built
//! with.  Valve has shipped no i386 steamclient since 2019: the one there is x86_64 and arm64 only.  So when an i386
//! program dlopens a steamclient.dylib without an i386 slice, m32 opens the host's own (its arm64 slice) and hands
//! the program a handle whose dlsym answers the client's exports itself.  Nothing of Valve's is shipped: the game talks
//! to the user's own Steam, which still serves every interface version back to SteamClient006.
//!
//! Interfaces.  CreateInterface, and every method that returns an interface (GetISteamUser and the rest, flagged I in
//! the database), return a proxy: a guest object whose first word is a vtable of trap addresses and that is aliased
//! to the host object (m32_alias), so the generic crossing turns a proxy `this` into the host object by itself.  Each
//! slot is the host vtable's function at that index, crossed by the notations runtime/apis32/.../steam.api gives for
//! the version (tools/steamgen.sh writes it from the Steamworks headers, i386 and arm64 side by side).  Methods that
//! return a C string (S) copy it into guest memory, kept per host string; a record returned by value (R)
//! crosses between the two ABIs' ways of returning one (sp_record); a slot the database marks bad answers 0.
//! Steamworks 1.23 and later lay callback structures out with pack(4) on macOS, which i386 and arm64 share, so call
//! results land in the guest's buffer as they are; Steam_BGetCallback's CallbackMsg_t holds a pointer and is
//! converted, its payload copied into a guest buffer that stays valid until the next one.
//!
//! Breakpad's crash reporting answers nothing.  OCERZ_M32LOG=steam names the interfaces as they are handed out and the
//! bad slots as they are called; OCERZ_NO_M32_STEAM=1 leaves a steamclient.dylib to the ordinary loader, which refuses
//! one with no i386 slice.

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
use crate::vm::Vm;

/// C `STEAM_MAGIC` (src/m32_steam.c:39).
const STEAM_MAGIC: u64 = 0x5354324du64;

/// C `Slot` (m32_steam.c:41).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub name: *mut c_char,
    pub flag: c_char,
    pub bad: i32,
    pub ex: M32Export,
    pub rsize: i32,
    pub rclass: c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(Slot, name) == 0);
    assert!(core::mem::offset_of!(Slot, flag) == 8);
    assert!(core::mem::offset_of!(Slot, bad) == 12);
    assert!(core::mem::offset_of!(Slot, ex) == 16);
    assert!(core::mem::offset_of!(Slot, rsize) == 144);
    assert!(core::mem::offset_of!(Slot, rclass) == 148);
    assert!(core::mem::size_of::<Slot>() == 152);
    assert!(core::mem::align_of::<Slot>() == 8);
};

impl Default for Slot {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `Iface` (m32_steam.c:42).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Iface {
    pub version: *mut c_char,
    pub sdk: *mut c_char,
    pub slots: *mut Slot,
    pub n: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(Iface, version) == 0);
    assert!(core::mem::offset_of!(Iface, sdk) == 8);
    assert!(core::mem::offset_of!(Iface, slots) == 16);
    assert!(core::mem::offset_of!(Iface, n) == 24);
    assert!(core::mem::size_of::<Iface>() == 32);
    assert!(core::mem::align_of::<Iface>() == 8);
};

impl Default for Iface {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `Vt` (m32_steam.c:43).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Vt {
    pub iface: *const Iface,
    pub hostvt: *mut *mut c_void,
    pub gvt: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Vt, iface) == 0);
    assert!(core::mem::offset_of!(Vt, hostvt) == 8);
    assert!(core::mem::offset_of!(Vt, gvt) == 16);
    assert!(core::mem::size_of::<Vt>() == 24);
    assert!(core::mem::align_of::<Vt>() == 8);
};

impl Default for Vt {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `Proxy` (m32_steam.c:44).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Proxy {
    pub host: *mut c_void,
    pub iface: *const Iface,
    pub guest: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Proxy, host) == 0);
    assert!(core::mem::offset_of!(Proxy, iface) == 8);
    assert!(core::mem::offset_of!(Proxy, guest) == 16);
    assert!(core::mem::size_of::<Proxy>() == 24);
    assert!(core::mem::align_of::<Proxy>() == 8);
};

impl Default for Proxy {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `Flagged` (m32_steam.c:45).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Flagged {
    pub id: u32,
    pub slot: *mut Slot,
}

const _: () = {
    assert!(core::mem::offset_of!(Flagged, id) == 0);
    assert!(core::mem::offset_of!(Flagged, slot) == 8);
    assert!(core::mem::size_of::<Flagged>() == 16);
    assert!(core::mem::align_of::<Flagged>() == 8);
};

impl Default for Flagged {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_steam.c:47
/// C `static pthread_mutex_t g_lock` (src/m32_steam.c:47).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Iface * g_ifaces` (src/m32_steam.c:48).
static G_IFACES: core::sync::atomic::AtomicPtr<Iface> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_nifaces` (src/m32_steam.c:49).
static G_NIFACES: AtomicI32 = AtomicI32::new(0);

/// C `static int g_loaded` (src/m32_steam.c:49).
static G_LOADED: AtomicI32 = AtomicI32::new(0);

/// C `static Vt * g_vts` (src/m32_steam.c:50).
static G_VTS: core::sync::atomic::AtomicPtr<Vt> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_nvts` (src/m32_steam.c:51).
static G_NVTS: AtomicI32 = AtomicI32::new(0);

/// C `static Proxy * g_proxies` (src/m32_steam.c:52).
static G_PROXIES: core::sync::atomic::AtomicPtr<Proxy> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_nproxies` (src/m32_steam.c:53).
static G_NPROXIES: AtomicI32 = AtomicI32::new(0);

/// C `static Flagged * g_flagged` (src/m32_steam.c:54).
static G_FLAGGED: core::sync::atomic::AtomicPtr<Flagged> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_nflagged` (src/m32_steam.c:55).
static G_NFLAGGED: AtomicI32 = AtomicI32::new(0);

/// C `static void * g_client` (src/m32_steam.c:56).
static G_CLIENT: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_handle` (src/m32_steam.c:57).
static G_HANDLE: AtomicU32 = AtomicU32::new(0);

// TODO(port): initializer at src/m32_steam.c:58
/// C `static int g_log` (src/m32_steam.c:58).
static G_LOG: AtomicI32 = AtomicI32::new(0);

/// Port of C `steam_log` (src/m32_steam.c:60).
fn steam_log() -> i32 {
    todo!("port steam_log")
}

/// Port of C `load_db` (src/m32_steam.c:67).
fn load_db() {
    todo!("port load_db")
}

/// Port of C `find_iface` (src/m32_steam.c:124).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find_iface(version: *const c_char) -> *const Iface {
    todo!("port find_iface")
}

/// Port of C `sp_bad` (src/m32_steam.c:132).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bad(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_bad")
}

/// Port of C `last_ptr_arg` (src/m32_steam.c:146).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn last_ptr_arg(gnote: *const c_char) -> u32 {
    todo!("port last_ptr_arg")
}

/// Port of C `guest_string_locked` (src/m32_steam.c:159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_string_locked(s: *const c_char) -> u32 {
    todo!("port guest_string_locked")
}

/// Port of C `guest_string` (src/m32_steam.c:183).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_string(s: *const c_char) -> u32 {
    todo!("port guest_string")
}

/// Port of C `sp_flagged` (src/m32_steam.c:195).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_flagged(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_flagged")
}

/// Port of C `sp_record` (src/m32_steam.c:226).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_record(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_record")
}

/// Port of C `vtable_for` (src/m32_steam.c:287).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vtable_for(hostvt: *mut *mut c_void, f: *const Iface) -> u32 {
    todo!("port vtable_for")
}

/// Port of C `proxy_for` (src/m32_steam.c:321).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn proxy_for(host: *mut c_void, version: *const c_char) -> u32 {
    todo!("port proxy_for")
}

/// Port of C `sp_CreateInterface` (src/m32_steam.c:352).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_create_interface(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CreateInterface")
}

/// Port of C `sp_BGetCallback` (src/m32_steam.c:371).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bget_callback(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_BGetCallback")
}

/// Port of C `sp_nothing` (src/m32_steam.c:398).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nothing(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_nothing")
}

/// Port of C `m32_steam_dlopen` (src/m32_steam.c:405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_steam_dlopen(path: *const c_char) -> u32 {
    todo!("port m32_steam_dlopen")
}

/// Port of C `m32_steam_dlsym` (src/m32_steam.c:423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_steam_dlsym(handle: u32, sym: *const c_char) -> u32 {
    todo!("port m32_steam_dlsym")
}
