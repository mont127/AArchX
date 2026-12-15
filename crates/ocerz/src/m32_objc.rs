//! The Objective-C 1 runtime of i386 guests (include/ocerz/m32_objc.h).
//!
//! Guest classes stay the structures the guest's compiler wrote (fragile ivars, 4-byte fields); their method lists
//! are searched here.  A host class is stood for by a *proxy* old_class in the window, flagged OC_CLS_HOST.  A guest
//! class whose chain reaches a proxy is *paired* with a host class made at load (objc_allocateClassPair), holding
//! every guest method as a callback slot into the guest IMP; its instances are pairs, a host object and a guest twin
//! of the guest instance_size, aliased both ways.  objc_msgSend enters a guest IMP directly, on the caller's own
//! frame; anything that reaches a proxy or a host object is sent to the host with the arguments converted by the
//! method's two encodings (i386 from runtime/apis32's .objc32 files or the guest's own method list, host from the
//! host runtime).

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
use crate::m32_image::M32Image;
use crate::vm::Vm;

/// C `OC_ISA`.
pub const OC_ISA: u32 = 0;

/// C `OC_SUPER`.
pub const OC_SUPER: u32 = 4;

/// C `OC_NAME`.
pub const OC_NAME: u32 = 8;

/// C `OC_VERSION`.
pub const OC_VERSION: u32 = 12;

/// C `OC_INFO`.
pub const OC_INFO: u32 = 16;

/// C `OC_ISIZE`.
pub const OC_ISIZE: u32 = 20;

/// C `OC_IVARS`.
pub const OC_IVARS: u32 = 24;

/// C `OC_METHODS`.
pub const OC_METHODS: u32 = 28;

/// C `OC_CACHE`.
pub const OC_CACHE: u32 = 32;

/// C `OC_PROTOCOLS`.
pub const OC_PROTOCOLS: u32 = 36;

/// C `OC_SIZE`.
pub const OC_SIZE: u32 = 48;

/// C `OC_CLS_CLASS`.
pub const OC_CLS_CLASS: u64 = 0x1u64;

/// C `OC_CLS_META`.
pub const OC_CLS_META: u64 = 0x2u64;

/// C `OC_CLS_HOST`.
pub const OC_CLS_HOST: u64 = 0x40000000u64;

/// C `Ent` (m32_objc.c:35).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Ent {
    pub k: u64,
    pub v: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(Ent, k) == 0);
    assert!(core::mem::offset_of!(Ent, v) == 8);
    assert!(core::mem::size_of::<Ent>() == 16);
    assert!(core::mem::align_of::<Ent>() == 8);
};

impl Default for Ent {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `Map` (m32_objc.c:36).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Map {
    pub e: *mut Ent,
    pub cap: u32,
    pub n: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Map, e) == 0);
    assert!(core::mem::offset_of!(Map, cap) == 8);
    assert!(core::mem::offset_of!(Map, n) == 12);
    assert!(core::mem::size_of::<Map>() == 16);
    assert!(core::mem::align_of::<Map>() == 8);
};

impl Default for Map {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `mix` (src/m32_objc.c:38).
fn mix(k: u64) -> u64 {
    todo!("port mix")
}

/// Port of C `hash_str` (src/m32_objc.c:39).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hash_str(s: *const c_char) -> u64 {
    todo!("port hash_str")
}

/// Port of C `map_get` (src/m32_objc.c:41).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_get(m: *const Map, k: u64, v: *mut u64) -> i32 {
    todo!("port map_get")
}

/// Port of C `map_put` (src/m32_objc.c:55).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_put(m: *mut Map, k: u64, v: u64) {
    todo!("port map_put")
}

// TODO(port): initializer at src/m32_objc.c:74
/// C `static pthread_mutex_t g_lock` (src/m32_objc.c:74).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): C function-like macro `LOCK` at src/m32_objc.c:75

// TODO(port): C function-like macro `UNLOCK` at src/m32_objc.c:76

/// C `static Map g_sel_by_name` (src/m32_objc.c:80).
static G_SEL_BY_NAME: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_sel_host` (src/m32_objc.c:81).
static G_SEL_HOST: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_sel_guest` (src/m32_objc.c:82).
static G_SEL_GUEST: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `sel_intern` (src/m32_objc.c:84).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sel_intern(name: *const c_char, candidate: u32) -> u32 {
    todo!("port sel_intern")
}

/// Port of C `m32_sel_guest` (src/m32_objc.c:101).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_sel_guest(host_sel: *mut c_void) -> u32 {
    todo!("port m32_sel_guest")
}

/// Port of C `sel_host_locked` (src/m32_objc.c:112).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sel_host_locked(g: u32) -> *mut c_void {
    todo!("port sel_host_locked")
}

/// Port of C `m32_sel_host` (src/m32_objc.c:123).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_sel_host(g: u32) -> *mut c_void {
    todo!("port m32_sel_host")
}

/// C `static Map g_guest_classes` (src/m32_objc.c:135).
static G_GUEST_CLASSES: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_class_by_name` (src/m32_objc.c:136).
static G_CLASS_BY_NAME: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_proxy_of` (src/m32_objc.c:137).
static G_PROXY_OF: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_host_of` (src/m32_objc.c:138).
static G_HOST_OF: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_pair_guest` (src/m32_objc.c:139).
static G_PAIR_GUEST: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_methods` (src/m32_objc.c:140).
static G_METHODS: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_cache` (src/m32_objc.c:141).
static G_CACHE: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_initialized` (src/m32_objc.c:142).
static G_INITIALIZED: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Map g_imp_types` (src/m32_objc.c:143).
static G_IMP_TYPES: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `MList` (m32_objc.c:145).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MList {
    pub next: *mut MList,
    pub list: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(MList, next) == 0);
    assert!(core::mem::offset_of!(MList, list) == 8);
    assert!(core::mem::size_of::<MList>() == 16);
    assert!(core::mem::align_of::<MList>() == 8);
};

impl Default for MList {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `rd` (src/m32_objc.c:147).
fn rd(g: u32) -> u32 {
    todo!("port rd")
}

/// Port of C `is_guest_class` (src/m32_objc.c:148).
fn is_guest_class(c: u32) -> i32 {
    todo!("port is_guest_class")
}

/// Port of C `is_proxy` (src/m32_objc.c:149).
fn is_proxy(c: u32) -> i32 {
    todo!("port is_proxy")
}

/// Port of C `is_meta` (src/m32_objc.c:150).
fn is_meta(c: u32) -> i32 {
    todo!("port is_meta")
}

/// Port of C `cname` (src/m32_objc.c:151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cname(c: u32) -> *const c_char {
    todo!("port cname")
}

/// Port of C `proxy_for` (src/m32_objc.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn proxy_for(h: *mut c_void) -> u32 {
    todo!("port proxy_for")
}

/// Port of C `class_by_name` (src/m32_objc.c:172).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn class_by_name(name: *const c_char) -> u32 {
    todo!("port class_by_name")
}

/// Port of C `m32_class_host` (src/m32_objc.c:187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_class_host(g: u32) -> *mut c_void {
    todo!("port m32_class_host")
}

/// Port of C `m32_class_guest` (src/m32_objc.c:201).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_class_guest(h: *mut c_void) -> u32 {
    todo!("port m32_class_guest")
}

/// Port of C `guest_class_of` (src/m32_objc.c:214).
fn guest_class_of(obj: u32) -> u32 {
    todo!("port guest_class_of")
}

/// Port of C `m32_objc_to_host` (src/m32_objc.c:222).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_objc_to_host(g: u32) -> *mut c_void {
    todo!("port m32_objc_to_host")
}

/// C `Reap` (m32_objc.c:253).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Reap {
    pub guest: u32,
    pub host: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(Reap, guest) == 0);
    assert!(core::mem::offset_of!(Reap, host) == 8);
    assert!(core::mem::size_of::<Reap>() == 16);
    assert!(core::mem::align_of::<Reap>() == 8);
};

impl Default for Reap {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Class g_reaper` (src/m32_objc.c:254).
static G_REAPER: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static char g_reap_key` (src/m32_objc.c:255).
static G_REAP_KEY: crate::util::RacyCell<c_char> =
    // SAFETY: all-zero bytes are a valid `c_char`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `reaper_dealloc` (src/m32_objc.c:257).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn reaper_dealloc(self_: *mut c_void, cmd: *const c_void) {
    todo!("port reaper_dealloc")
}

/// Port of C `make_reaper` (src/m32_objc.c:266).
fn make_reaper() {
    todo!("port make_reaper")
}

/// Port of C `reap_with` (src/m32_objc.c:276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn reap_with(host: *mut c_void, twin: u32) {
    todo!("port reap_with")
}

/// Port of C `m32_objc_to_guest` (src/m32_objc.c:293).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_objc_to_guest(h: *mut c_void) -> u32 {
    todo!("port m32_objc_to_guest")
}

/// Port of C `list_find` (src/m32_objc.c:325).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn list_find(list: u32, sel: u32, types: *mut u32) -> u32 {
    todo!("port list_find")
}

/// Port of C `lookup` (src/m32_objc.c:340).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn lookup(c: u32, sel: u32, stop: *mut u32, types: *mut u32) -> u32 {
    todo!("port lookup")
}

/// Port of C `add_list` (src/m32_objc.c:365).
fn add_list(cls: u32, list: u32) {
    todo!("port add_list")
}

/// Port of C `fix_list_sels` (src/m32_objc.c:379).
fn fix_list_sels(list: u32) {
    todo!("port fix_list_sels")
}

/// Port of C `guest_types` (src/m32_objc.c:391).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_types(types: u32) -> *mut c_char {
    todo!("port guest_types")
}

/// Port of C `host_types_for` (src/m32_objc.c:397).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_types_for(
    host_super_or_meta: *mut c_void,
    hs: *const c_void,
    gtypes: *const c_char,
    buf: *mut c_char,
    n: usize,
) -> *const c_char {
    todo!("port host_types_for")
}

/// Port of C `add_host_methods` (src/m32_objc.c:406).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn add_host_methods(target: *mut c_void, lookup_super: *mut c_void, list: u32) {
    todo!("port add_host_methods")
}

/// Port of C `class_lists` (src/m32_objc.c:435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn class_lists(c: u32, out: *mut u32, max: i32) -> u32 {
    todo!("port class_lists")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_objc.c:449:8)` (m32_objc.c:449).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GClassImagesT {
    pub cls: *mut c_void,
    pub path: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(GClassImagesT, cls) == 0);
    assert!(core::mem::offset_of!(GClassImagesT, path) == 8);
    assert!(core::mem::size_of::<GClassImagesT>() == 16);
    assert!(core::mem::align_of::<GClassImagesT>() == 8);
};

impl Default for GClassImagesT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_objc.c:449:8)[8192] g_class_images` (src/m32_objc.c:449).
static G_CLASS_IMAGES: crate::util::RacyCell<[GClassImagesT; 8192]> =
    // SAFETY: all-zero bytes are a valid `[GClassImagesT; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nclass_images` (src/m32_objc.c:450).
static G_NCLASS_IMAGES: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/m32_objc.c:451
/// C `static pthread_mutex_t g_class_image_lock` (src/m32_objc.c:451).
static G_CLASS_IMAGE_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static objc_hook_getImageName g_prev_image_name` (src/m32_objc.c:452).
static G_PREV_IMAGE_NAME: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> bool>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> bool>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `class_image_name` (src/m32_objc.c:454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn class_image_name(cls: *mut c_void, out: *mut *const c_char) -> bool {
    todo!("port class_image_name")
}

/// Port of C `remember_image` (src/m32_objc.c:469).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn remember_image(hc: *mut c_void, g: u32) {
    todo!("port remember_image")
}

/// Port of C `guest_ivar` (src/m32_objc.c:498).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_ivar(cls: u32, key: *const c_char, type_: *mut *const c_char, exact: i32) -> u32 {
    todo!("port guest_ivar")
}

/// Port of C `kvc_super` (src/m32_objc.c:516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn kvc_super(self_: *mut c_void, cmd: *const c_void, a: *mut c_void, b: *mut c_void, set: i32) -> *mut c_void {
    todo!("port kvc_super")
}

/// Port of C `kvc_number` (src/m32_objc.c:524).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn kvc_number(type_: *const c_char, at: u32) -> *mut c_void {
    todo!("port kvc_number")
}

/// Port of C `kvc_get` (src/m32_objc.c:546).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn kvc_get(self_: *mut c_void, cmd: *const c_void, key: *mut c_void) -> *mut c_void {
    todo!("port kvc_get")
}

/// Port of C `kvc_set` (src/m32_objc.c:560).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn kvc_set(self_: *mut c_void, cmd: *const c_void, value: *mut c_void, key: *mut c_void) {
    todo!("port kvc_set")
}

/// C `static void (*)(id, SEL) g_establish` (src/m32_objc.c:599).
static G_ESTABLISH: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void, *const c_void)>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, *const c_void)>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `outlet_establish` (src/m32_objc.c:601).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn outlet_establish(self_: *mut c_void, cmd: *const c_void) {
    todo!("port outlet_establish")
}

/// Port of C `hook_outlets` (src/m32_objc.c:629).
fn hook_outlets() {
    todo!("port hook_outlets")
}

/// Port of C `ensure_pair` (src/m32_objc.c:640).
fn ensure_pair(g: u32) {
    todo!("port ensure_pair")
}

/// C `Loads` (m32_objc.c:701).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Loads {
    pub next: *mut Loads,
    pub img: *mut M32Image,
    pub nc: i32,
    pub ncat: i32,
    pub v: [u32; 0],
}

const _: () = {
    assert!(core::mem::offset_of!(Loads, next) == 0);
    assert!(core::mem::offset_of!(Loads, img) == 8);
    assert!(core::mem::offset_of!(Loads, nc) == 16);
    assert!(core::mem::offset_of!(Loads, ncat) == 20);
    assert!(core::mem::offset_of!(Loads, v) == 24);
    assert!(core::mem::size_of::<Loads>() == 24);
    assert!(core::mem::align_of::<Loads>() == 8);
};

impl Default for Loads {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Loads * g_loads` (src/m32_objc.c:702).
static G_LOADS: core::sync::atomic::AtomicPtr<Loads> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `register_protocol` (src/m32_objc.c:711).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn register_protocol(base: u32, made: *mut *mut c_void, n: u32, i: u32, depth: i32) {
    todo!("port register_protocol")
}

/// Port of C `host_protocols` (src/m32_objc.c:733).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_protocols(img: *mut M32Image, slide: u32) {
    todo!("port host_protocols")
}

/// Port of C `m32_objc_load` (src/m32_objc.c:756).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_objc_load(img: *mut M32Image) {
    todo!("port m32_objc_load")
}

/// Port of C `m32_objc_run_loads` (src/m32_objc.c:847).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_objc_run_loads(img: *mut M32Image) {
    todo!("port m32_objc_run_loads")
}

/// Port of C `initialize` (src/m32_objc.c:884).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn initialize(vm: *mut Vm, cls: u32) {
    todo!("port initialize")
}

/// C `SendKey` (m32_objc.c:907).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SendKey {
    pub genc: *mut c_char,
    pub henc: *mut c_char,
    pub e: *mut M32Export,
}

const _: () = {
    assert!(core::mem::offset_of!(SendKey, genc) == 0);
    assert!(core::mem::offset_of!(SendKey, henc) == 8);
    assert!(core::mem::offset_of!(SendKey, e) == 16);
    assert!(core::mem::size_of::<SendKey>() == 24);
    assert!(core::mem::align_of::<SendKey>() == 8);
};

impl Default for SendKey {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Map g_sends` (src/m32_objc.c:908).
static G_SENDS: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void *[256] g_chose_hidpi` (src/m32_objc.c:918).
static G_CHOSE_HIDPI: crate::util::RacyCell<[*mut c_void; 256]> =
    // SAFETY: all-zero bytes are a valid `[*mut c_void; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nchose_hidpi` (src/m32_objc.c:919).
static G_NCHOSE_HIDPI: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/m32_objc.c:920
/// C `static pthread_mutex_t g_hidpi_lock` (src/m32_objc.c:920).
static G_HIDPI_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `chose_hidpi` (src/m32_objc.c:921).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn chose_hidpi(view: *mut c_void, note: i32) -> i32 {
    todo!("port chose_hidpi")
}

/// Port of C `legacy_drawable` (src/m32_objc.c:933).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn legacy_drawable(view: *mut c_void) {
    todo!("port legacy_drawable")
}

/// Port of C `is_kind` (src/m32_objc.c:938).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn is_kind(cls: *mut c_void, name: *const c_char) -> i32 {
    todo!("port is_kind")
}

/// C `MainSend` (m32_objc.c:947).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MainSend {
    pub fn_: *mut c_void,
    pub self_: *mut c_void,
    pub sel: *const c_void,
    pub arg: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(MainSend, fn_) == 0);
    assert!(core::mem::offset_of!(MainSend, self_) == 8);
    assert!(core::mem::offset_of!(MainSend, sel) == 16);
    assert!(core::mem::offset_of!(MainSend, arg) == 24);
    assert!(core::mem::size_of::<MainSend>() == 32);
    assert!(core::mem::align_of::<MainSend>() == 8);
};

impl Default for MainSend {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `main_send_run` (src/m32_objc.c:948).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn main_send_run(p: *mut c_void) {
    todo!("port main_send_run")
}

/// Port of C `main_call` (src/m32_objc.c:955).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn main_call(fn_: *mut c_void, self_: *mut c_void, sel: *const c_void, arg: *mut c_void) {
    todo!("port main_call")
}

/// Port of C `main_send` (src/m32_objc.c:963).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn main_send(self_: *mut c_void, sel: *const c_void, arg: *mut c_void) {
    todo!("port main_send")
}

/// Port of C `main_send_super` (src/m32_objc.c:964).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn main_send_super(sup: *mut c_void, sel: *const c_void, arg: *mut c_void) {
    todo!("port main_send_super")
}

/// Port of C `on_main` (src/m32_objc.c:965).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn on_main(cls: *mut c_void) -> i32 {
    todo!("port on_main")
}

/// Port of C `tag_message` (src/m32_objc.c:978).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn tag_message(sel: *const c_char) -> i32 {
    todo!("port tag_message")
}

/// Port of C `send_export` (src/m32_objc.c:986).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn send_export(
    sel: *const c_char,
    genc: *const c_char,
    henc: *const c_char,
    super_: i32,
    main: i32,
) -> *mut M32Export {
    todo!("port send_export")
}

/// Port of C `guess_guest` (src/m32_objc.c:1024).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guess_guest(henc: *const c_char, buf: *mut c_char, n: usize) -> *const c_char {
    todo!("port guess_guest")
}

/// Port of C `ret_nil` (src/m32_objc.c:1033).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ret_nil(cpu: *mut Cpu, stret_pop: i32) -> i32 {
    todo!("port ret_nil")
}

/// C `FastEnum` (m32_objc.c:1041).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FastEnum {
    pub guest: u32,
    pub items: u32,
    pub items_cap: u32,
    pub mutations: u32,
    pub host: [u64; 8],
}

const _: () = {
    assert!(core::mem::offset_of!(FastEnum, guest) == 0);
    assert!(core::mem::offset_of!(FastEnum, items) == 4);
    assert!(core::mem::offset_of!(FastEnum, items_cap) == 8);
    assert!(core::mem::offset_of!(FastEnum, mutations) == 12);
    assert!(core::mem::offset_of!(FastEnum, host) == 16);
    assert!(core::mem::size_of::<FastEnum>() == 80);
    assert!(core::mem::align_of::<FastEnum>() == 8);
};

impl Default for FastEnum {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static FastEnum[64] g_fe` (src/m32_objc.c:1042).
static G_FE: crate::util::RacyCell<[FastEnum; 64]> =
    // SAFETY: all-zero bytes are a valid `[FastEnum; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `fast_enumeration` (src/m32_objc.c:1044).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fast_enumeration(cpu: *mut Cpu, hself: *mut c_void, super_cls: *mut c_void, hs: *const c_void) -> i32 {
    todo!("port fast_enumeration")
}

/// Port of C `send_variadic` (src/m32_objc.c:1091).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn send_variadic(
    vm: *mut Vm,
    cpu: *mut Cpu,
    hself: *mut c_void,
    super_cls: *mut c_void,
    hs: *const c_void,
    name: *const c_char,
    e: *mut M32Export,
    format: i32,
) -> i32 {
    todo!("port send_variadic")
}

/// Port of C `send_va_list` (src/m32_objc.c:1144).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn send_va_list(
    vm: *mut Vm,
    cpu: *mut Cpu,
    hself: *mut c_void,
    super_cls: *mut c_void,
    hs: *const c_void,
    name: *const c_char,
    e: *mut M32Export,
) -> i32 {
    todo!("port send_va_list")
}

/// Port of C `objects_send` (src/m32_objc.c:1189).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn objects_send(vm: *mut Vm, cpu: *mut Cpu, m: *mut c_void, e: *mut M32Export) -> i32 {
    todo!("port objects_send")
}

/// Port of C `system_font` (src/m32_objc.c:1233).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn system_font(cpu: *mut Cpu, hself: *mut c_void, name: *const c_char) -> i32 {
    todo!("port system_font")
}

/// C `SF_FAST_ENUM` (src/m32_objc.c).
const SF_FAST_ENUM: i64 = 1;

/// C `SF_VA_LIST` (src/m32_objc.c).
const SF_VA_LIST: i64 = 2;

/// C `SF_FORMAT` (src/m32_objc.c).
const SF_FORMAT: i64 = 4;

/// C `SF_COUNT` (src/m32_objc.c).
const SF_COUNT: i64 = 8;

/// C `SF_HIDPI` (src/m32_objc.c).
const SF_HIDPI: i64 = 16;

/// C `SF_GL_VIEW` (src/m32_objc.c).
const SF_GL_VIEW: i64 = 32;

/// C `SF_MAIN` (src/m32_objc.c).
const SF_MAIN: i64 = 64;

/// C `static Map g_sel_flags` (src/m32_objc.c:1270).
static G_SEL_FLAGS: crate::util::RacyCell<Map> =
    // SAFETY: all-zero bytes are a valid `Map`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `name_flags` (src/m32_objc.c:1272).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn name_flags(name: *const c_char) -> u32 {
    todo!("port name_flags")
}

/// Port of C `send_sel` (src/m32_objc.c:1283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn send_sel(gsel: u32, flags: *mut u32) -> *const c_void {
    todo!("port send_sel")
}

/// Port of C `rects_being_drawn` (src/m32_objc.c:1302).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rects_being_drawn(
    cpu: *mut Cpu,
    hself: *mut c_void,
    super_cls: *mut c_void,
    hs: *const c_void,
    name: *const c_char,
) -> i32 {
    todo!("port rects_being_drawn")
}

/// Port of C `bitmap_planes` (src/m32_objc.c:1348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bitmap_planes(
    cpu: *mut Cpu,
    hself: *mut c_void,
    super_cls: *mut c_void,
    hs: *const c_void,
    name: *const c_char,
) -> i32 {
    todo!("port bitmap_planes")
}

// TODO(port): C macro ARG = ( i ) rd ( esp + 12 + 4 * ( i ) ) (src/m32_objc.c:1355)

/// Port of C `function_sort` (src/m32_objc.c:1412).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn function_sort(
    cpu: *mut Cpu,
    hself: *mut c_void,
    super_cls: *mut c_void,
    hs: *const c_void,
    name: *const c_char,
) -> i32 {
    todo!("port function_sort")
}

/// Port of C `host_send` (src/m32_objc.c:1435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_send(
    vm: *mut Vm,
    cpu: *mut Cpu,
    hself: *mut c_void,
    super_cls: *mut c_void,
    gsel: u32,
    gtypes: u32,
    is_super: i32,
) -> i32 {
    todo!("port host_send")
}

/// Port of C `send` (src/m32_objc.c:1502).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn send(vm: *mut Vm, cpu: *mut Cpu, self_at: i32) -> i32 {
    todo!("port send")
}

/// Port of C `sp_msgSend` (src/m32_objc.c:1591).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_msg_send(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_msgSend")
}

/// Port of C `sp_msgSend_stret` (src/m32_objc.c:1592).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_msg_send_stret(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_msgSend_stret")
}

/// Port of C `send_super` (src/m32_objc.c:1595).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn send_super(vm: *mut Vm, cpu: *mut Cpu, sup_at: i32) -> i32 {
    todo!("port send_super")
}

/// Port of C `sp_msgSendSuper` (src/m32_objc.c:1616).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_msg_send_super(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_msgSendSuper")
}

/// Port of C `sp_msgSendSuper_stret` (src/m32_objc.c:1617).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_msg_send_super_stret(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_msgSendSuper_stret")
}

// TODO(port): C function-like macro `RET` at src/m32_objc.c:1621

/// Port of C `str_arg` (src/m32_objc.c:1622).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn str_arg(cpu: *mut Cpu, n: i32) -> *const c_char {
    todo!("port str_arg")
}

/// Port of C `sp_objc_getClass` (src/m32_objc.c:1624).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_get_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_getClass")
}

/// Port of C `sp_objc_getMetaClass` (src/m32_objc.c:1625).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_get_meta_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_getMetaClass")
}

/// Port of C `sp_class_getName` (src/m32_objc.c:1626).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_class_get_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_class_getName")
}

/// Port of C `sp_object_getClass` (src/m32_objc.c:1627).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_object_get_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_object_getClass")
}

/// Port of C `sp_object_getClassName` (src/m32_objc.c:1636).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_object_get_class_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_object_getClassName")
}

/// Port of C `sp_class_getSuperclass` (src/m32_objc.c:1643).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_class_get_superclass(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_class_getSuperclass")
}

/// Port of C `sp_sel_registerName` (src/m32_objc.c:1644).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sel_register_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sel_registerName")
}

/// Port of C `sp_sel_getName` (src/m32_objc.c:1645).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sel_get_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sel_getName")
}

/// Port of C `sp_class_respondsToSelector` (src/m32_objc.c:1646).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_class_responds_to_selector(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_class_respondsToSelector")
}

/// Port of C `sp_class_getInstanceMethod` (src/m32_objc.c:1656).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_class_get_instance_method(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_class_getInstanceMethod")
}

/// Port of C `sp_class_getClassMethod` (src/m32_objc.c:1675).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_class_get_class_method(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_class_getClassMethod")
}

/// Port of C `hostfn_export` (src/m32_objc.c:1682).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hostfn_export(fn_: *mut c_void, genc: *const c_char, henc: *const c_char) -> u32 {
    todo!("port hostfn_export")
}

/// Port of C `method_imp` (src/m32_objc.c:1691).
fn method_imp(m: u32) -> u32 {
    todo!("port method_imp")
}

/// Port of C `method_set` (src/m32_objc.c:1703).
fn method_set(m: u32, imp: u32) -> u32 {
    todo!("port method_set")
}

/// Port of C `sp_method_getImplementation` (src/m32_objc.c:1726).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_method_get_implementation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_method_getImplementation")
}

/// Port of C `sp_method_setImplementation` (src/m32_objc.c:1727).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_method_set_implementation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_method_setImplementation")
}

/// Port of C `sp_method_exchangeImplementations` (src/m32_objc.c:1734).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_method_exchange_implementations(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_method_exchangeImplementations")
}

/// Port of C `sp_method_getTypeEncoding` (src/m32_objc.c:1748).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_method_get_type_encoding(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_method_getTypeEncoding")
}

/// Port of C `sp_method_getName` (src/m32_objc.c:1755).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_method_get_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_method_getName")
}

/// Port of C `sp_NSClassFromString` (src/m32_objc.c:1761).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsclass_from_string(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSClassFromString")
}

/// Port of C `sp_NSStringFromClass` (src/m32_objc.c:1771).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsstring_from_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSStringFromClass")
}

/// Port of C `sp_NSSelectorFromString` (src/m32_objc.c:1779).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsselector_from_string(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSSelectorFromString")
}

/// Port of C `sp_NSStringFromSelector` (src/m32_objc.c:1789).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsstring_from_selector(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSStringFromSelector")
}

/// Port of C `sp_objc_sync` (src/m32_objc.c:1796).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_sync(vm: *mut Vm, cpu: *mut Cpu, enter: i32) -> i32 {
    todo!("port sp_objc_sync")
}

/// Port of C `sp_objc_sync_enter` (src/m32_objc.c:1801).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_sync_enter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_sync_enter")
}

/// Port of C `sp_objc_sync_exit` (src/m32_objc.c:1802).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_sync_exit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_sync_exit")
}

/// Port of C `sp_objc_assign` (src/m32_objc.c:1806).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_assign(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_assign")
}

/// Port of C `sp_objc_assign_ivar` (src/m32_objc.c:1813).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_assign_ivar(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_assign_ivar")
}

/// Port of C `sp_objc_read_weak` (src/m32_objc.c:1820).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_read_weak(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_read_weak")
}

/// Port of C `sp_objc_memmove_collectable` (src/m32_objc.c:1821).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_memmove_collectable(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_memmove_collectable")
}

/// Port of C `sp_objc_getProperty` (src/m32_objc.c:1830).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_get_property(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_getProperty")
}

/// Port of C `sp_objc_setProperty` (src/m32_objc.c:1831).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_objc_set_property(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_objc_setProperty")
}

/// Port of C `sp_enumerationMutation` (src/m32_objc.c:1844).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_enumeration_mutation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_enumerationMutation")
}

/// Port of C `ns_logv` (src/m32_objc.c:1854).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ns_logv(cpu: *mut Cpu, ap: u32) -> i32 {
    todo!("port ns_logv")
}

/// Port of C `sp_NSLog` (src/m32_objc.c:1867).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nslog(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSLog")
}

/// Port of C `sp_NSLogv` (src/m32_objc.c:1868).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nslogv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSLogv")
}

/// C `HostMapKeyCallBacks` (m32_objc.c:1875).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostMapKeyCallBacks {
    pub w: [u64; 6],
}

const _: () = {
    assert!(core::mem::offset_of!(HostMapKeyCallBacks, w) == 0);
    assert!(core::mem::size_of::<HostMapKeyCallBacks>() == 48);
    assert!(core::mem::align_of::<HostMapKeyCallBacks>() == 8);
};

impl Default for HostMapKeyCallBacks {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `HostMapValueCallBacks` (m32_objc.c:1876).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostMapValueCallBacks {
    pub w: [u64; 3],
}

const _: () = {
    assert!(core::mem::offset_of!(HostMapValueCallBacks, w) == 0);
    assert!(core::mem::size_of::<HostMapValueCallBacks>() == 24);
    assert!(core::mem::align_of::<HostMapValueCallBacks>() == 8);
};

impl Default for HostMapValueCallBacks {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `HostHashCallBacks` (m32_objc.c:1877).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostHashCallBacks {
    pub w: [u64; 5],
}

const _: () = {
    assert!(core::mem::offset_of!(HostHashCallBacks, w) == 0);
    assert!(core::mem::size_of::<HostHashCallBacks>() == 40);
    assert!(core::mem::align_of::<HostHashCallBacks>() == 8);
};

impl Default for HostHashCallBacks {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `table_fn` (src/m32_objc.c:1879).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn table_fn(word: u32, guest: *const c_char, host: *const c_char) -> u64 {
    todo!("port table_fn")
}

// TODO(port): initializer at src/m32_objc.c:1888
/// C `static const char *const[5][2] g_key_sigs` (src/m32_objc.c:1888).
static G_KEY_SIGS: crate::util::RacyCell<[[*const c_char; 2]; 5]> =
    // SAFETY: all-zero bytes are a valid `[[*const c_char; 2]; 5]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `map_table` (src/m32_objc.c:1891).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_table(vm: *mut Vm, cpu: *mut Cpu, zoned: i32) -> i32 {
    todo!("port map_table")
}

/// Port of C `hash_table` (src/m32_objc.c:1910).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hash_table(vm: *mut Vm, cpu: *mut Cpu, zoned: i32) -> i32 {
    todo!("port hash_table")
}

/// Port of C `sp_NSCreateMapTable` (src/m32_objc.c:1925).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nscreate_map_table(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSCreateMapTable")
}

/// Port of C `sp_NSCreateMapTableWithZone` (src/m32_objc.c:1926).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nscreate_map_table_with_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSCreateMapTableWithZone")
}

/// Port of C `sp_NSCreateHashTable` (src/m32_objc.c:1927).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nscreate_hash_table(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSCreateHashTable")
}

/// Port of C `sp_NSCreateHashTableWithZone` (src/m32_objc.c:1928).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nscreate_hash_table_with_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSCreateHashTableWithZone")
}

/// Port of C `sp_NSApplicationMain` (src/m32_objc.c:1933).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsapplication_main(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSApplicationMain")
}

/// C `const M32SpecialEntry[48] m32_objc_specials`.
pub static M32_OBJC_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
