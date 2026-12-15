//! Lines 4329-8658 of the C file `src/dyld.c`, part 2 of 2 of [`super`].
//!
//! Items here are visible to the other parts through `super::*`.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cache::Cache;
use crate::vm::Vm;

/// Port of C `run_load_phase` (src/dyld.c:4329).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn run_load_phase(vm: *mut Vm, cache: *mut Cache, mh: u64, stack_top: u64, skip_mh: u64) {
    todo!("port run_load_phase")
}

/// C `RPATH_MAX` (src/dyld.c:4375).
pub(super) const RPATH_MAX: u64 = 64u64;

/// C `RpathList` (dyld.c:4377).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RpathList {
    pub entry: [[c_char; 1024]; 64],
    pub n: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(RpathList, entry) == 0);
    assert!(core::mem::offset_of!(RpathList, n) == 65536);
    assert!(core::mem::size_of::<RpathList>() == 65540);
    assert!(core::mem::align_of::<RpathList>() == 4);
};

impl Default for RpathList {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `path_dirname` (src/dyld.c:4382).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn path_dirname(in_: *const c_char, out: *mut c_char, n: usize) {
    todo!("port path_dirname")
}

/// Port of C `expand_at_prefix` (src/dyld.c:4404).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn expand_at_prefix(loader: *mut DynImage, name: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port expand_at_prefix")
}

/// Port of C `expand_rpath_entry` (src/dyld.c:4422).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn expand_rpath_entry(
    entry: *const c_char,
    loader: *mut DynImage,
    out: *mut c_char,
    n: usize,
) -> i32 {
    todo!("port expand_rpath_entry")
}

/// Port of C `collect_rpaths` (src/dyld.c:4430).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn collect_rpaths(img: *mut DynImage, inherited: *const RpathList, merged: *mut RpathList) {
    todo!("port collect_rpaths")
}

/// Port of C `rpath_supplied` (src/dyld.c:4454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rpath_supplied(cache: *mut Cache, path: *const c_char) -> i32 {
    todo!("port rpath_supplied")
}

/// Port of C `expand_install_name` (src/dyld.c:4464).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn expand_install_name(
    cache: *mut Cache,
    loader: *mut DynImage,
    name: *const c_char,
    rpaths: *const RpathList,
    out: *mut c_char,
    n: usize,
) -> i32 {
    todo!("port expand_install_name")
}

/// Port of C `dimg_note_rpath_name` (src/dyld.c:4497).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_note_rpath_name(d: *mut DynImage, name: *const c_char) {
    todo!("port dimg_note_rpath_name")
}

/// C `static DynImage *[2048] g_launch_objc` (src/dyld.c:4511).
pub(super) static G_LAUNCH_OBJC: crate::util::RacyCell<[*mut DynImage; 2048]> =
    // SAFETY: all-zero bytes are a valid `[*mut DynImage; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_launch_objc_n` (src/dyld.c:4512).
pub(super) static G_LAUNCH_OBJC_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_launch_objc_defer` (src/dyld.c:4512).
pub(super) static G_LAUNCH_OBJC_DEFER: AtomicI32 = AtomicI32::new(0);

/// Port of C `canonicalize_objc_selrefs` (src/dyld.c:4514).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn canonicalize_objc_selrefs(img: *mut DynImage) {
    todo!("port canonicalize_objc_selrefs")
}

/// C `NativeDlLoad` (dyld.c:4555).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NativeDlLoad {
    pub active: i32,
    pub host_only: i32,
    pub missing: [c_char; 1024],
    pub missing_from: [c_char; 1024],
    pub reason: [c_char; 256],
}

const _: () = {
    assert!(core::mem::offset_of!(NativeDlLoad, active) == 0);
    assert!(core::mem::offset_of!(NativeDlLoad, host_only) == 4);
    assert!(core::mem::offset_of!(NativeDlLoad, missing) == 8);
    assert!(core::mem::offset_of!(NativeDlLoad, missing_from) == 1032);
    assert!(core::mem::offset_of!(NativeDlLoad, reason) == 2056);
    assert!(core::mem::size_of::<NativeDlLoad>() == 2312);
    assert!(core::mem::align_of::<NativeDlLoad>() == 4);
};

impl Default for NativeDlLoad {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NativeDlLoad g_ndl` (src/dyld.c:4563).
pub(super) static G_NDL: crate::util::RacyCell<NativeDlLoad> =
    // SAFETY: all-zero bytes are a valid `NativeDlLoad`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t g_dimg_seq` (src/dyld.c:4564).
pub(super) static G_DIMG_SEQ: AtomicU32 = AtomicU32::new(0);

/// C `static const char *(*)(const char *) g_host_cache_real_path` (src/dyld.c:4566).
pub(super) static G_HOST_CACHE_REAL_PATH: crate::util::RacyCell<
    Option<unsafe extern "C" fn(*const c_char) -> *const c_char>,
> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*const c_char) -> *const c_char>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/dyld.c:4567
/// C `static pthread_once_t g_host_cache_real_path_once` (src/dyld.c:4567).
pub(super) static G_HOST_CACHE_REAL_PATH_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `host_cache_real_path_init` (src/dyld.c:4569).
pub(super) fn host_cache_real_path_init() {
    todo!("port host_cache_real_path_init")
}

/// Port of C `host_cache_real_path` (src/dyld.c:4575).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn host_cache_real_path(path: *const c_char) -> *const c_char {
    todo!("port host_cache_real_path")
}

/// Port of C `native_dl_reason` (src/dyld.c:4581).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_dl_reason(what: *const c_char, path: *const c_char) {
    todo!("port native_dl_reason")
}

/// Port of C `native_guest_root` (src/dyld.c:4590).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_guest_root(
    env: *const c_char,
    leaf: *const c_char,
    buf: *mut c_char,
    n: usize,
) -> *const c_char {
    todo!("port native_guest_root")
}

/// Port of C `native_guest_path` (src/dyld.c:4612).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_guest_path(name: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port native_guest_path")
}

/// Port of C `virt_slot_of` (src/dyld.c:4634).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn virt_slot_of(ctx: *mut c_void, export_name: *const c_char) -> u64 {
    todo!("port virt_slot_of")
}

/// Port of C `load_cache_image` (src/dyld.c:4657).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn load_cache_image(
    cache: *mut Cache,
    ci: i32,
    install_name: *const c_char,
    loader: *mut DynImage,
    rpaths: *const RpathList,
    half: i32,
) -> *mut DynImage {
    todo!("port load_cache_image")
}

/// Port of C `load_cache_guest` (src/dyld.c:4719).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn load_cache_guest(
    cache: *mut Cache,
    install_name: *const c_char,
    loader: *mut DynImage,
    rpaths: *const RpathList,
) -> *mut DynImage {
    todo!("port load_cache_guest")
}

/// C `HalfClassMap` (dyld.c:4743).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HalfClassMap {
    pub key: *mut u64,
    pub val: *mut u64,
    pub cap: u32,
    pub n: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(HalfClassMap, key) == 0);
    assert!(core::mem::offset_of!(HalfClassMap, val) == 8);
    assert!(core::mem::offset_of!(HalfClassMap, cap) == 16);
    assert!(core::mem::offset_of!(HalfClassMap, n) == 20);
    assert!(core::mem::size_of::<HalfClassMap>() == 24);
    assert!(core::mem::align_of::<HalfClassMap>() == 8);
};

impl Default for HalfClassMap {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `half_map_put` (src/dyld.c:4748).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn half_map_put(m: *mut HalfClassMap, k: u64, v: u64) {
    todo!("port half_map_put")
}

/// Port of C `half_map_get` (src/dyld.c:4762).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn half_map_get(m: *const HalfClassMap, k: u64) -> u64 {
    todo!("port half_map_get")
}

/// Port of C `half_redirect_slot` (src/dyld.c:4770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn half_redirect_slot(ctx: *mut c_void, location: u64, target: u64) {
    todo!("port half_redirect_slot")
}

/// Port of C `cacheguest_prepare_half` (src/dyld.c:4778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cacheguest_prepare_half(d: *mut DynImage) {
    todo!("port cacheguest_prepare_half")
}

/// Port of C `cacheguest_half` (src/dyld.c:4842).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cacheguest_half(cache: *mut Cache, vd: *mut DynImage) -> *mut DynImage {
    todo!("port cacheguest_half")
}

/// Port of C `is_swift_name` (src/dyld.c:4858).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn is_swift_name(name: *const c_char) -> i32 {
    todo!("port is_swift_name")
}

/// Port of C `cacheguest_answerer` (src/dyld.c:4866).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cacheguest_answerer(ci: i32) -> *mut DynImage {
    todo!("port cacheguest_answerer")
}

/// C `CacheBindCtx` (dyld.c:4892).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CacheBindCtx {
    pub answerer: *mut DynImage,
    pub image: i32,
    pub bound: u32,
    pub missed: u32,
    pub missed_got: u32,
    pub kept: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(CacheBindCtx, answerer) == 0);
    assert!(core::mem::offset_of!(CacheBindCtx, image) == 8);
    assert!(core::mem::offset_of!(CacheBindCtx, bound) == 12);
    assert!(core::mem::offset_of!(CacheBindCtx, missed) == 16);
    assert!(core::mem::offset_of!(CacheBindCtx, missed_got) == 20);
    assert!(core::mem::offset_of!(CacheBindCtx, kept) == 24);
    assert!(core::mem::size_of::<CacheBindCtx>() == 32);
    assert!(core::mem::align_of::<CacheBindCtx>() == 8);
};

impl Default for CacheBindCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cacheguest_native_stub` (src/dyld.c:4899).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cacheguest_native_stub(answerer: *const DynImage, name: *const c_char) -> i32 {
    todo!("port cacheguest_native_stub")
}

/// Port of C `cacheguest_resolve` (src/dyld.c:4907).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cacheguest_resolve(c: *mut CacheBindCtx, name: *const c_char, found: *mut i32) -> u64 {
    todo!("port cacheguest_resolve")
}

/// Port of C `cacheguest_bind_use` (src/dyld.c:4928).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cacheguest_bind_use(
    vctx: *mut c_void,
    name: *const c_char,
    location: u64,
    addend: u64,
    got: i32,
) -> i32 {
    todo!("port cacheguest_bind_use")
}

/// C `CacheLeftCtx` (dyld.c:4960).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CacheLeftCtx {
    pub image: i32,
    pub left: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(CacheLeftCtx, image) == 0);
    assert!(core::mem::offset_of!(CacheLeftCtx, left) == 4);
    assert!(core::mem::size_of::<CacheLeftCtx>() == 8);
    assert!(core::mem::align_of::<CacheLeftCtx>() == 4);
};

impl Default for CacheLeftCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cacheguest_report_left` (src/dyld.c:4965).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cacheguest_report_left(vctx: *mut c_void, location: u64, target: u64) {
    todo!("port cacheguest_report_left")
}

/// Port of C `cacheguest_bind_all` (src/dyld.c:4994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cacheguest_bind_all(cache: *mut Cache, loader: *mut DynImage) {
    todo!("port cacheguest_bind_all")
}

/// Port of C `load_disk_dylib` (src/dyld.c:5040).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn load_disk_dylib(
    cache: *mut Cache,
    install_name: *const c_char,
    loader: *mut DynImage,
    rpaths: *const RpathList,
) -> *mut DynImage {
    todo!("port load_disk_dylib")
}

/// Port of C `load_disk_deps` (src/dyld.c:5232).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn load_disk_deps(cache: *mut Cache, loader: *mut DynImage, rpaths: *const RpathList) {
    todo!("port load_disk_deps")
}

/// Port of C `dlerror_set` (src/dyld.c:5277).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dlerror_set(fmt: *const c_char, arg: *const c_char) {
    todo!("port dlerror_set")
}

/// Port of C `dlopen_load_image` (src/dyld.c:5297).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dlopen_load_image(cache: *mut Cache, install_path: *const c_char, caller: u64) -> *mut DynImage {
    todo!("port dlopen_load_image")
}

/// Port of C `strip_framework_versions` (src/dyld.c:5377).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn strip_framework_versions(in_: *const c_char, out: *mut c_char, n: usize) {
    todo!("port strip_framework_versions")
}

/// Port of C `canon_framework_textual` (src/dyld.c:5395).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn canon_framework_textual(path: *const c_char, out: *mut c_char, outsz: usize) -> i32 {
    todo!("port canon_framework_textual")
}

/// Port of C `ocerz_canon_dylib_path` (src/dyld.c:5430).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn canon_dylib_path(path: *const c_char, out: *mut c_char, outsz: usize) -> i32 {
    todo!("port ocerz_canon_dylib_path")
}

// TODO(port): initializer at src/dyld.c:5472
/// C `static pthread_mutex_t g_load_lock` (src/dyld.c:5472).
pub(super) static G_LOAD_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `cache_dlopen_hit` (src/dyld.c:5474).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cache_dlopen_hit(vm: *mut Vm, cmh: u64) -> u64 {
    todo!("port cache_dlopen_hit")
}

/// Port of C `try_soname_in_pathlist` (src/dyld.c:5504).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn try_soname_in_pathlist(
    list: *const c_char,
    name: *const c_char,
    out: *mut c_char,
    n: usize,
) -> i32 {
    todo!("port try_soname_in_pathlist")
}

/// Port of C `resolve_bare_soname` (src/dyld.c:5526).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn resolve_bare_soname(name: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port resolve_bare_soname")
}

/// C `ROSETTA_CRYPTEX` (src/dyld.c:5544).
pub(super) const ROSETTA_CRYPTEX: &core::ffi::CStr = c"/System/Volumes/Preboot/Cryptexes/Rosetta";

/// Port of C `bare_in_caller_rpaths` (src/dyld.c:5551).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn bare_in_caller_rpaths(name: *const c_char, caller: u64, out: *mut c_char, n: usize) -> i32 {
    todo!("port bare_in_caller_rpaths")
}

/// Port of C `dlopen_expand_at` (src/dyld.c:5562).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dlopen_expand_at(p: *const c_char, caller: u64, out: *mut c_char, n: usize) -> *const c_char {
    todo!("port dlopen_expand_at")
}

/// Port of C `ocerz_dlopen_inner` (src/dyld.c:5580).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dlopen_inner(vm: *mut Vm, hostpath: *const c_char, mode: i32, caller: u64) -> u64 {
    todo!("port ocerz_dlopen_inner")
}

/// Port of C `dlopen_piggyback` (src/dyld.c:5718).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dlopen_piggyback(vm: *mut Vm, path: *const c_char) {
    todo!("port dlopen_piggyback")
}

/// Port of C `ocerz_dlopen` (src/dyld.c:5743).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dlopen(vm: *mut Vm, hostpath: *const c_char, mode: i32) -> u64 {
    todo!("port ocerz_dlopen")
}

/// Port of C `ocerz_dlopen_from` (src/dyld.c:5748).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dlopen_from(vm: *mut Vm, hostpath: *const c_char, mode: i32, caller: u64) -> u64 {
    todo!("port ocerz_dlopen_from")
}

/// Port of C `symtab_all_build` (src/dyld.c:5769).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn symtab_all_build(mh: *const u8) -> *mut SymIndex {
    todo!("port symtab_all_build")
}

// TODO(port): initializer at src/dyld.c:5826
/// C `static pthread_mutex_t g_symtab_ix_lock` (src/dyld.c:5826).
pub(super) static G_SYMTAB_IX_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `image_symtab_resolve` (src/dyld.c:5828).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn image_symtab_resolve(img: *mut DynImage, sym: *const c_char) -> u64 {
    todo!("port image_symtab_resolve")
}

/// Port of C `main_image_resolve` (src/dyld.c:5853).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn main_image_resolve(sym: *const c_char) -> u64 {
    todo!("port main_image_resolve")
}

/// Port of C `main_image_resolve_ex` (src/dyld.c:5861).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn main_image_resolve_ex(sym: *const c_char, found: *mut i32) -> u64 {
    todo!("port main_image_resolve_ex")
}

/// Port of C `dlsym_dependents` (src/dyld.c:5874).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dlsym_dependents(root: u64, sym: *const c_char) -> u64 {
    todo!("port dlsym_dependents")
}

/// Port of C `ocerz_dlsym` (src/dyld.c:5919).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dlsym(handle: u64, sym: *const c_char) -> u64 {
    todo!("port ocerz_dlsym")
}

/// Port of C `ocerz_dlclose` (src/dyld.c:5985).
pub fn dlclose(handle: u64) -> i32 {
    todo!("port ocerz_dlclose")
}

/// Port of C `ocerz_dlerror` (src/dyld.c:5991).
pub fn dlerror() -> u64 {
    todo!("port ocerz_dlerror")
}

/// C `NDL_RTLD_LOCAL` (src/dyld.c:6001).
pub(super) const NDL_RTLD_LOCAL: u64 = 0x4u64;

/// C `NDL_RTLD_NOLOAD` (src/dyld.c:6002).
pub(super) const NDL_RTLD_NOLOAD: u64 = 0x10u64;

/// C `NDL_RTLD_FIRST` (src/dyld.c:6003).
pub(super) const NDL_RTLD_FIRST: u64 = 0x100u64;

/// C `NDL_NEXT` (src/dyld.c:6004).
pub(super) const NDL_NEXT: i64 = -1i64;

/// C `NDL_DEFAULT` (src/dyld.c:6005).
pub(super) const NDL_DEFAULT: i64 = -2i64;

/// C `NDL_SELF` (src/dyld.c:6006).
pub(super) const NDL_SELF: i64 = -3i64;

/// C `NDL_MAIN_ONLY` (src/dyld.c:6007).
pub(super) const NDL_MAIN_ONLY: i64 = -5i64;

/// C `NDL_ERR_BYTES` (src/dyld.c:6008).
pub(super) const NDL_ERR_BYTES: u64 = 2048u64;

/// C `NDL_TRIED_BYTES` (src/dyld.c:6009).
pub(super) const NDL_TRIED_BYTES: u64 = 1536u64;

/// C `static _Atomic(int) g_dimgs_pub` (src/dyld.c:6013).
pub(super) static G_DIMGS_PUB: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t[5] g_native_init_args` (src/dyld.c:6014).
pub(super) static G_NATIVE_INIT_ARGS: crate::util::RacyCell<[u64; 5]> =
    // SAFETY: all-zero bytes are a valid `[u64; 5]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `native_publish` (src/dyld.c:6016).
pub(super) fn native_publish() {
    todo!("port native_publish")
}

/// Port of C `ndl_pub` (src/dyld.c:6022).
pub(super) fn ndl_pub() -> i32 {
    todo!("port ndl_pub")
}

/// C `NdlErr` (dyld.c:6027).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlErr {
    pub buf: u64,
    pub pending: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlErr, buf) == 0);
    assert!(core::mem::offset_of!(NdlErr, pending) == 8);
    assert!(core::mem::size_of::<NdlErr>() == 16);
    assert!(core::mem::align_of::<NdlErr>() == 8);
};

impl Default for NdlErr {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static pthread_key_t g_ndl_err_key` (src/dyld.c:6032).
pub(super) static G_NDL_ERR_KEY: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/dyld.c:6033
/// C `static pthread_once_t g_ndl_err_once` (src/dyld.c:6033).
pub(super) static G_NDL_ERR_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ndl_err_release` (src/dyld.c:6035).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_err_release(p: *mut c_void) {
    todo!("port ndl_err_release")
}

/// Port of C `ndl_err_init` (src/dyld.c:6045).
pub(super) fn ndl_err_init() {
    todo!("port ndl_err_init")
}

/// Port of C `ndl_err_self` (src/dyld.c:6050).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_err_self(make: i32) -> *mut NdlErr {
    todo!("port ndl_err_self")
}

/// Port of C `ndl_err_clear` (src/dyld.c:6069).
pub(super) fn ndl_err_clear() {
    todo!("port ndl_err_clear")
}

/// Port of C `ndl_err` (src/dyld.c:6076).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_err(fmt: *const c_char) {
    todo!("port ndl_err")
}

/// Port of C `ocerz_dyld_native_dlerror` (src/dyld.c:6093).
pub fn dyld_native_dlerror() -> u64 {
    todo!("port ocerz_dyld_native_dlerror")
}

/// C `NdlImage` (dyld.c:6102).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlImage {
    pub mh: u64,
    pub slide: i64,
    pub name: u64,
    pub d: *mut DynImage,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlImage, mh) == 0);
    assert!(core::mem::offset_of!(NdlImage, slide) == 8);
    assert!(core::mem::offset_of!(NdlImage, name) == 16);
    assert!(core::mem::offset_of!(NdlImage, d) == 24);
    assert!(core::mem::size_of::<NdlImage>() == 32);
    assert!(core::mem::align_of::<NdlImage>() == 8);
};

impl Default for NdlImage {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ocerz_dyld_image_count` (src/dyld.c:6109).
pub fn dyld_image_count() -> u32 {
    todo!("port ocerz_dyld_image_count")
}

/// Port of C `ndl_image` (src/dyld.c:6114).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_image(index: u32, out: *mut NdlImage) -> i32 {
    todo!("port ndl_image")
}

/// Port of C `ndl_covers` (src/dyld.c:6136).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_covers(mh: u64, addr: u64, len: u64, readonly: *mut i32) -> i32 {
    todo!("port ndl_covers")
}

/// C `NdlSeg` (dyld.c:6163).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlSeg {
    pub lo: u64,
    pub size: u64,
    pub last_max: u64,
    pub index: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlSeg, lo) == 0);
    assert!(core::mem::offset_of!(NdlSeg, size) == 8);
    assert!(core::mem::offset_of!(NdlSeg, last_max) == 16);
    assert!(core::mem::offset_of!(NdlSeg, index) == 24);
    assert!(core::mem::size_of::<NdlSeg>() == 32);
    assert!(core::mem::align_of::<NdlSeg>() == 8);
};

impl Default for NdlSeg {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/dyld.c:6170:8)` (dyld.c:6170).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GNdlSegsT {
    pub v: *mut NdlSeg,
    pub n: i32,
    pub cap: i32,
    pub images: u32,
    pub main_mh: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GNdlSegsT, v) == 0);
    assert!(core::mem::offset_of!(GNdlSegsT, n) == 8);
    assert!(core::mem::offset_of!(GNdlSegsT, cap) == 12);
    assert!(core::mem::offset_of!(GNdlSegsT, images) == 16);
    assert!(core::mem::offset_of!(GNdlSegsT, main_mh) == 24);
    assert!(core::mem::size_of::<GNdlSegsT>() == 32);
    assert!(core::mem::align_of::<GNdlSegsT>() == 8);
};

impl Default for GNdlSegsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/dyld.c:6170:8) g_ndl_segs` (src/dyld.c:6176).
pub(super) static G_NDL_SEGS: crate::util::RacyCell<GNdlSegsT> =
    // SAFETY: all-zero bytes are a valid `GNdlSegsT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/dyld.c:6177
/// C `static pthread_mutex_t g_ndl_segs_lock` (src/dyld.c:6177).
pub(super) static G_NDL_SEGS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ndl_seg_cmp` (src/dyld.c:6179).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_seg_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port ndl_seg_cmp")
}

/// Port of C `ndl_segs_add` (src/dyld.c:6185).
pub(super) fn ndl_segs_add(index: u32, mh: u64) -> i32 {
    todo!("port ndl_segs_add")
}

/// Port of C `ndl_segs_sync` (src/dyld.c:6216).
pub(super) fn ndl_segs_sync(n: u32) -> i32 {
    todo!("port ndl_segs_sync")
}

/// Port of C `ndl_segs_find` (src/dyld.c:6246).
pub(super) fn ndl_segs_find(addr: u64) -> u32 {
    todo!("port ndl_segs_find")
}

/// Port of C `ndl_containing` (src/dyld.c:6263).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_containing(addr: u64, out: *mut NdlImage, index_out: *mut u32) -> i32 {
    todo!("port ndl_containing")
}

/// Port of C `ocerz_dyld_image_at` (src/dyld.c:6282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_image_at(index: u32, mh: *mut u64, slide: *mut u64, name: *mut u64) -> i32 {
    todo!("port ocerz_dyld_image_at")
}

/// Port of C `ocerz_dyld_unwind_sections` (src/dyld.c:6295).
pub fn dyld_unwind_sections(addr: u64, sections: u64) -> i32 {
    todo!("port ocerz_dyld_unwind_sections")
}

/// Port of C `ocerz_dyld_image_containing` (src/dyld.c:6337).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_image_containing(addr: u64, mh: *mut u64, name: *mut u64) -> i32 {
    todo!("port ocerz_dyld_image_containing")
}

/// Port of C `ocerz_dyld_image_slide` (src/dyld.c:6348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_image_slide(mh: u64, slide: *mut u64) -> i32 {
    todo!("port ocerz_dyld_image_slide")
}

/// Port of C `ndl_dimg_for_mh` (src/dyld.c:6362).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_dimg_for_mh(mh: u64) -> *mut DynImage {
    todo!("port ndl_dimg_for_mh")
}

/// Port of C `ndl_stub_only` (src/dyld.c:6382).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_stub_only(d: *const DynImage, usym: *const c_char) -> i32 {
    todo!("port ndl_stub_only")
}

/// Port of C `ndl_lookup_in` (src/dyld.c:6391).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_lookup_in(d: *mut DynImage, usym: *const c_char, found: *mut i32) -> u64 {
    todo!("port ndl_lookup_in")
}

/// Port of C `ndl_dep_of` (src/dyld.c:6405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_dep_of(img: *mut DynImage, name: *const c_char, pub_: i32) -> *mut DynImage {
    todo!("port ndl_dep_of")
}

/// Port of C `ndl_closure` (src/dyld.c:6422).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_closure(root: *mut DynImage, queue: *mut *mut DynImage) -> i32 {
    todo!("port ndl_closure")
}

/// C `NdlDeps` (dyld.c:6454).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlDeps {
    pub gen_: u64,
    pub n: i32,
    pub v: *mut *mut DynImage,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlDeps, gen_) == 0);
    assert!(core::mem::offset_of!(NdlDeps, n) == 8);
    assert!(core::mem::offset_of!(NdlDeps, v) == 16);
    assert!(core::mem::size_of::<NdlDeps>() == 24);
    assert!(core::mem::align_of::<NdlDeps>() == 8);
};

impl Default for NdlDeps {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NdlDeps[2048] g_ndl_deps` (src/dyld.c:6460).
pub(super) static G_NDL_DEPS: crate::util::RacyCell<[NdlDeps; 2048]> =
    // SAFETY: all-zero bytes are a valid `[NdlDeps; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/dyld.c:6461
/// C `static pthread_mutex_t g_ndl_deps_lock` (src/dyld.c:6461).
pub(super) static G_NDL_DEPS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ndl_search_deps` (src/dyld.c:6463).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_search_deps(root: *mut DynImage, usym: *const c_char, found: *mut i32) -> u64 {
    todo!("port ndl_search_deps")
}

/// C `NDL_MEMO_SLOTS` (src/dyld.c:6506).
pub(super) const NDL_MEMO_SLOTS: u64 = 1u64 << 14u64;

/// C `NdlMemo` (dyld.c:6507).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlMemo {
    pub handle: u64,
    pub gen_: u64,
    pub name: *mut c_char,
    pub val: u64,
    pub found: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlMemo, handle) == 0);
    assert!(core::mem::offset_of!(NdlMemo, gen_) == 8);
    assert!(core::mem::offset_of!(NdlMemo, name) == 16);
    assert!(core::mem::offset_of!(NdlMemo, val) == 24);
    assert!(core::mem::offset_of!(NdlMemo, found) == 32);
    assert!(core::mem::size_of::<NdlMemo>() == 40);
    assert!(core::mem::align_of::<NdlMemo>() == 8);
};

impl Default for NdlMemo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NdlMemo[16384] g_ndl_memo` (src/dyld.c:6515).
pub(super) static G_NDL_MEMO: crate::util::RacyCell<[NdlMemo; 16384]> =
    // SAFETY: all-zero bytes are a valid `[NdlMemo; 16384]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/dyld.c:6516
/// C `static pthread_mutex_t g_ndl_memo_lock` (src/dyld.c:6516).
pub(super) static G_NDL_MEMO_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ndl_memo_hash` (src/dyld.c:6518).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_memo_hash(handle: u64, s: *const c_char) -> u32 {
    todo!("port ndl_memo_hash")
}

/// Port of C `ndl_memo_get` (src/dyld.c:6526).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_memo_get(handle: u64, usym: *const c_char, gen_: u64, v: *mut u64, found: *mut i32) -> i32 {
    todo!("port ndl_memo_get")
}

/// Port of C `ndl_memo_put` (src/dyld.c:6546).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_memo_put(handle: u64, usym: *const c_char, gen_: u64, v: u64, found: i32) {
    todo!("port ndl_memo_put")
}

/// Port of C `ndl_search_from` (src/dyld.c:6573).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_search_from(start: u32, own: u32, usym: *const c_char, found: *mut i32) -> u64 {
    todo!("port ndl_search_from")
}

/// Port of C `ocerz_dyld_native_image_export` (src/dyld.c:6588).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_image_export(install_name: *const c_char, usym: *const c_char) -> u64 {
    todo!("port ocerz_dyld_native_image_export")
}

/// Port of C `ndl_handle_text` (src/dyld.c:6596).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_handle_text(handle: u64, out: *mut c_char, n: usize) {
    todo!("port ndl_handle_text")
}

/// Port of C `ocerz_dyld_native_dlsym` (src/dyld.c:6614).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_dlsym(handle: u64, name: *const c_char, caller: u64) -> u64 {
    todo!("port ocerz_dyld_native_dlsym")
}

/// Port of C `native_dlsym_inner` (src/dyld.c:6626).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_dlsym_inner(handle: u64, name: *const c_char, caller: u64) -> u64 {
    todo!("port native_dlsym_inner")
}

/// Port of C `ocerz_dyld_native_dlclose` (src/dyld.c:6696).
pub fn dyld_native_dlclose(handle: u64) -> i32 {
    todo!("port ocerz_dyld_native_dlclose")
}

/// C `NdlSym` (dyld.c:6705).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlSym {
    pub addr: u64,
    pub name: *mut c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlSym, addr) == 0);
    assert!(core::mem::offset_of!(NdlSym, name) == 8);
    assert!(core::mem::size_of::<NdlSym>() == 16);
    assert!(core::mem::align_of::<NdlSym>() == 8);
};

impl Default for NdlSym {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `NdlSyms` (dyld.c:6710).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlSyms {
    pub v: *mut NdlSym,
    pub n: i32,
    pub cap: i32,
    pub lo: u64,
    pub hi: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlSyms, v) == 0);
    assert!(core::mem::offset_of!(NdlSyms, n) == 8);
    assert!(core::mem::offset_of!(NdlSyms, cap) == 12);
    assert!(core::mem::offset_of!(NdlSyms, lo) == 16);
    assert!(core::mem::offset_of!(NdlSyms, hi) == 24);
    assert!(core::mem::size_of::<NdlSyms>() == 32);
    assert!(core::mem::align_of::<NdlSyms>() == 8);
};

impl Default for NdlSyms {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static _Atomic(NdlSyms *)[2048] g_ndl_syms` (src/dyld.c:6718).
pub(super) static G_NDL_SYMS: crate::util::RacyCell<[/* _Atomic NdlSyms * */ AtomicU64; 2048]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic NdlSyms * */ AtomicU64; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/dyld.c:6719
/// C `static pthread_mutex_t g_ndl_syms_lock` (src/dyld.c:6719).
pub(super) static G_NDL_SYMS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ndl_syms_add` (src/dyld.c:6721).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_syms_add(ctx: *mut c_void, name: *const c_char, value: u64, flags: u64) -> i32 {
    todo!("port ndl_syms_add")
}

/// Port of C `ndl_sym_cmp` (src/dyld.c:6743).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_sym_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port ndl_sym_cmp")
}

/// Port of C `ndl_syms_of` (src/dyld.c:6749).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_syms_of(d: *mut DynImage) -> *mut NdlSyms {
    todo!("port ndl_syms_of")
}

/// Port of C `ndl_trie_nearest` (src/dyld.c:6774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_trie_nearest(d: *mut DynImage, addr: u64, sname: *mut u64, saddr: *mut u64) -> i32 {
    todo!("port ndl_trie_nearest")
}

/// C `NdlNearSym` (dyld.c:6793).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlNearSym {
    pub addr: u64,
    pub strx: u32,
    pub order: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlNearSym, addr) == 0);
    assert!(core::mem::offset_of!(NdlNearSym, strx) == 8);
    assert!(core::mem::offset_of!(NdlNearSym, order) == 12);
    assert!(core::mem::size_of::<NdlNearSym>() == 16);
    assert!(core::mem::align_of::<NdlNearSym>() == 8);
};

impl Default for NdlNearSym {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `NdlNear` (dyld.c:6801).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlNear {
    pub v: *mut NdlNearSym,
    pub n: u32,
    pub strtab: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlNear, v) == 0);
    assert!(core::mem::offset_of!(NdlNear, n) == 8);
    assert!(core::mem::offset_of!(NdlNear, strtab) == 16);
    assert!(core::mem::size_of::<NdlNear>() == 24);
    assert!(core::mem::align_of::<NdlNear>() == 8);
};

impl Default for NdlNear {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static _Atomic(NdlNear *)[2049] g_ndl_near` (src/dyld.c:6807).
pub(super) static G_NDL_NEAR: crate::util::RacyCell<[/* _Atomic NdlNear * */ AtomicU64; 2049]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic NdlNear * */ AtomicU64; 2049]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/dyld.c:6808
/// C `static pthread_mutex_t g_ndl_near_lock` (src/dyld.c:6808).
pub(super) static G_NDL_NEAR_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ndl_near_cmp` (src/dyld.c:6810).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_near_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port ndl_near_cmp")
}

/// Port of C `ndl_near_build` (src/dyld.c:6818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_near_build(mh: u64, slide: i64) -> *mut NdlNear {
    todo!("port ndl_near_build")
}

/// Port of C `ndl_symtab_nearest` (src/dyld.c:6876).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_symtab_nearest(
    index: u32,
    mh: u64,
    slide: i64,
    addr: u64,
    sname: *mut u64,
    saddr: *mut u64,
) -> i32 {
    todo!("port ndl_symtab_nearest")
}

/// Port of C `ndl_host_dladdr` (src/dyld.c:6905).
pub(super) fn ndl_host_dladdr(addr: u64, info: u64) -> i32 {
    todo!("port ndl_host_dladdr")
}

/// Port of C `ocerz_dyld_native_dladdr` (src/dyld.c:6918).
pub fn dyld_native_dladdr(addr: u64, info: u64) -> i32 {
    todo!("port ocerz_dyld_native_dladdr")
}

/// C `NDL_NONE` (src/dyld.c).
pub(super) const NDL_NONE: i64 = 0;

/// C `NDL_MAIN` (src/dyld.c).
pub(super) const NDL_MAIN: i64 = 1;

/// C `NDL_LOADED` (src/dyld.c).
pub(super) const NDL_LOADED: i64 = 2;

/// C `NDL_VIRTUAL` (src/dyld.c).
pub(super) const NDL_VIRTUAL: i64 = 3;

/// C `NDL_FILE` (src/dyld.c).
pub(super) const NDL_FILE: i64 = 4;

/// C `NDL_NATIVE_ONLY` (src/dyld.c).
pub(super) const NDL_NATIVE_ONLY: i64 = 5;

/// C `NDL_BAD_FILE` (src/dyld.c).
pub(super) const NDL_BAD_FILE: i64 = 6;

/// C `NdlTarget` (dyld.c:6947).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlTarget {
    pub kind: u64,
    pub img: *mut DynImage,
    pub buf: *mut u8,
    pub len: usize,
    pub path: [c_char; 1024],
    pub why: [c_char; 1152],
    pub tried: [c_char; 1536],
    pub tried_len: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlTarget, kind) == 0);
    assert!(core::mem::offset_of!(NdlTarget, img) == 8);
    assert!(core::mem::offset_of!(NdlTarget, buf) == 16);
    assert!(core::mem::offset_of!(NdlTarget, len) == 24);
    assert!(core::mem::offset_of!(NdlTarget, path) == 32);
    assert!(core::mem::offset_of!(NdlTarget, why) == 1056);
    assert!(core::mem::offset_of!(NdlTarget, tried) == 2208);
    assert!(core::mem::offset_of!(NdlTarget, tried_len) == 3744);
    assert!(core::mem::size_of::<NdlTarget>() == 3752);
    assert!(core::mem::align_of::<NdlTarget>() == 8);
};

impl Default for NdlTarget {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ndl_tried` (src/dyld.c:6958).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_tried(t: *mut NdlTarget, cand: *const c_char) {
    todo!("port ndl_tried")
}

/// Port of C `ndl_is_main_path` (src/dyld.c:6966).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_is_main_path(p: *const c_char) -> i32 {
    todo!("port ndl_is_main_path")
}

/// Port of C `ndl_known` (src/dyld.c:6973).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_known(p: *const c_char, t: *mut NdlTarget) -> i32 {
    todo!("port ndl_known")
}

/// Port of C `ndl_try` (src/dyld.c:6995).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_try(cand: *const c_char, t: *mut NdlTarget) -> i32 {
    todo!("port ndl_try")
}

/// Port of C `ndl_try_dirs` (src/dyld.c:7066).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_try_dirs(list: *const c_char, leaf: *const c_char, t: *mut NdlTarget) -> i32 {
    todo!("port ndl_try_dirs")
}

/// Port of C `ndl_rpaths` (src/dyld.c:7082).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_rpaths(caller: *mut DynImage) -> *mut RpathList {
    todo!("port ndl_rpaths")
}

/// Port of C `ndl_resolve` (src/dyld.c:7100).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_resolve(p: *const c_char, caller: *mut DynImage, t: *mut NdlTarget) -> i32 {
    todo!("port ndl_resolve")
}

/// Port of C `rpaths_append` (src/dyld.c:7140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rpaths_append(dst: *mut RpathList, src: *const RpathList) {
    todo!("port rpaths_append")
}

/// Port of C `ndl_load_file` (src/dyld.c:7146).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_load_file(t: *mut NdlTarget, chain: *const RpathList) -> *mut DynImage {
    todo!("port ndl_load_file")
}

/// Port of C `ndl_rollback` (src/dyld.c:7193).
pub(super) fn ndl_rollback(before: i32) {
    todo!("port ndl_rollback")
}

/// C `static uint64_t * g_ndl_add_funcs` (src/dyld.c:7207).
pub(super) static G_NDL_ADD_FUNCS: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ndl_add_n` (src/dyld.c:7208).
pub(super) static G_NDL_ADD_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ndl_add_cap` (src/dyld.c:7208).
pub(super) static G_NDL_ADD_CAP: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t * g_ndl_remove_funcs` (src/dyld.c:7209).
pub(super) static G_NDL_REMOVE_FUNCS: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ndl_remove_n` (src/dyld.c:7210).
pub(super) static G_NDL_REMOVE_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ndl_remove_cap` (src/dyld.c:7210).
pub(super) static G_NDL_REMOVE_CAP: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t * g_ndl_objc_funcs` (src/dyld.c:7211).
pub(super) static G_NDL_OBJC_FUNCS: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ndl_objc_n` (src/dyld.c:7212).
pub(super) static G_NDL_OBJC_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ndl_objc_cap` (src/dyld.c:7212).
pub(super) static G_NDL_OBJC_CAP: AtomicI32 = AtomicI32::new(0);

/// Port of C `ndl_append_func` (src/dyld.c:7214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_append_func(arr: *mut *mut u64, n: *mut i32, cap: *mut i32, fn_: u64) -> i32 {
    todo!("port ndl_append_func")
}

/// Port of C `ndl_call_add` (src/dyld.c:7228).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_call_add(vm: *mut Vm, fn_: u64, mh: u64, slide: i64, stack_top: u64) {
    todo!("port ndl_call_add")
}

/// Port of C `ocerz_dyld_native_add_image_func` (src/dyld.c:7235).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_add_image_func(vm: *mut Vm, func: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_dyld_native_add_image_func")
}

/// Port of C `ocerz_dyld_native_objc_load_func` (src/dyld.c:7250).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_objc_load_func(vm: *mut Vm, func: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_dyld_native_objc_load_func")
}

// TODO(port): initializer at src/dyld.c:7281
/// C `static const char *const[21] g_section_kinds` (src/dyld.c:7281).
pub(super) static G_SECTION_KINDS: crate::util::RacyCell<[*const c_char; 21]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 21]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_dyld_section_by_kind` (src/dyld.c:7289).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_section_by_kind(mh: u64, kind: u64, size: *mut u64) -> u64 {
    todo!("port ocerz_dyld_section_by_kind")
}

/// C `static uint64_t * g_ndl_objc2_funcs` (src/dyld.c:7320).
pub(super) static G_NDL_OBJC2_FUNCS: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ndl_objc2_n` (src/dyld.c:7321).
pub(super) static G_NDL_OBJC2_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ndl_objc2_cap` (src/dyld.c:7321).
pub(super) static G_NDL_OBJC2_CAP: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_dyld_native_objc_load_func2` (src/dyld.c:7323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_objc_load_func2(vm: *mut Vm, func: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_dyld_native_objc_load_func2")
}

/// Port of C `ocerz_dyld_native_remove_image_func` (src/dyld.c:7341).
pub fn dyld_native_remove_image_func(func: u64) -> i32 {
    todo!("port ocerz_dyld_native_remove_image_func")
}

/// Port of C `ndl_seq_cmp` (src/dyld.c:7351).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_seq_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port ndl_seq_cmp")
}

/// Port of C `ndl_fail_load` (src/dyld.c:7357).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_fail_load(path: *const c_char, mode: i32, top: *mut DynImage, miss_before: i32) {
    todo!("port ndl_fail_load")
}

/// Port of C `ndl_dlopen_locked` (src/dyld.c:7374).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_dlopen_locked(
    vm: *mut Vm,
    path: *const c_char,
    mode: i32,
    caller: u64,
    stack_top: u64,
) -> u64 {
    todo!("port ndl_dlopen_locked")
}

/// Port of C `ocerz_dyld_native_dlopen` (src/dyld.c:7491).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_dlopen(vm: *mut Vm, path: *const c_char, mode: i32, caller: u64, stack_top: u64) -> u64 {
    todo!("port ocerz_dyld_native_dlopen")
}

/// Port of C `lazy_load_record` (src/dyld.c:7512).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lazy_load_record(d: *const DynImage, flag: u64, size: *mut u32) -> *const u8 {
    todo!("port lazy_load_record")
}

/// Port of C `ocerz_dyld_native_lazy_load` (src/dyld.c:7551).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_lazy_load(vm: *mut Vm, flag: u64, mh: u64, caller: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_dyld_native_lazy_load")
}

/// Port of C `ocerz_dyld_native_dlopen_preflight` (src/dyld.c:7612).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_dlopen_preflight(path: *const c_char, caller: u64) -> i32 {
    todo!("port ocerz_dyld_native_dlopen_preflight")
}

/// Port of C `ocerz_dyld_native_names_library` (src/dyld.c:7640).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_names_library(path: *const c_char) -> i32 {
    todo!("port ocerz_dyld_native_names_library")
}

/// C `NdlBuildVersion` (dyld.c:7654).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlBuildVersion {
    pub platform: u32,
    pub version: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlBuildVersion, platform) == 0);
    assert!(core::mem::offset_of!(NdlBuildVersion, version) == 4);
    assert!(core::mem::size_of::<NdlBuildVersion>() == 8);
    assert!(core::mem::align_of::<NdlBuildVersion>() == 4);
};

impl Default for NdlBuildVersion {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `NdlHostDyld` (dyld.c:7659).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlHostDyld {
    pub immutable: Option<unsafe extern "C" fn(*const c_void, usize) -> bool>,
    pub sdk_at_least: Option<unsafe extern "C" fn(*const c_void, NdlBuildVersion) -> bool>,
    pub minos_at_least: Option<unsafe extern "C" fn(*const c_void, NdlBuildVersion) -> bool>,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlHostDyld, immutable) == 0);
    assert!(core::mem::offset_of!(NdlHostDyld, sdk_at_least) == 8);
    assert!(core::mem::offset_of!(NdlHostDyld, minos_at_least) == 16);
    assert!(core::mem::size_of::<NdlHostDyld>() == 24);
    assert!(core::mem::align_of::<NdlHostDyld>() == 8);
};

impl Default for NdlHostDyld {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NdlHostDyld g_ndl_host` (src/dyld.c:7665).
pub(super) static G_NDL_HOST: crate::util::RacyCell<NdlHostDyld> =
    // SAFETY: all-zero bytes are a valid `NdlHostDyld`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/dyld.c:7666
/// C `static pthread_once_t g_ndl_host_once` (src/dyld.c:7666).
pub(super) static G_NDL_HOST_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ndl_host_init` (src/dyld.c:7668).
pub(super) fn ndl_host_init() {
    todo!("port ndl_host_init")
}

/// Port of C `ndl_host` (src/dyld.c:7676).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_host() -> *const NdlHostDyld {
    todo!("port ndl_host")
}

/// Port of C `ocerz_dyld_is_memory_immutable` (src/dyld.c:7682).
pub fn dyld_is_memory_immutable(addr: u64, len: u64) -> i32 {
    todo!("port ocerz_dyld_is_memory_immutable")
}

/// Port of C `ndl_is_image` (src/dyld.c:7697).
pub(super) fn ndl_is_image(mh: u64) -> i32 {
    todo!("port ndl_is_image")
}

/// Port of C `ocerz_dyld_build_version` (src/dyld.c:7703).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_build_version(mh: u64, platform: *mut u32, minos: *mut u32, sdk: *mut u32) -> i32 {
    todo!("port ocerz_dyld_build_version")
}

/// Port of C `ocerz_dyld_version_at_least` (src/dyld.c:7730).
pub fn dyld_version_at_least(mh: u64, version: u64, sdk: i32) -> i32 {
    todo!("port ocerz_dyld_version_at_least")
}

/// Port of C `native_image_minos` (src/dyld.c:7744).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_image_minos(mh: *const u8) -> u32 {
    todo!("port native_image_minos")
}

/// Port of C `progvars_point_at` (src/dyld.c:7767).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn progvars_point_at(
    fr: *const DynFrame,
    argc_at: u64,
    argv_at: u64,
    environ_at: u64,
    progname_at: u64,
) {
    todo!("port progvars_point_at")
}

/// Port of C `native_exit_through_libsystem` (src/dyld.c:7776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_exit_through_libsystem(fr: *const DynFrame) {
    todo!("port native_exit_through_libsystem")
}

/// Port of C `load_inserted_libraries` (src/dyld.c:7797).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn load_inserted_libraries(vm: *mut Vm) {
    todo!("port load_inserted_libraries")
}

/// Port of C `wine_preload_skip_pinned` (src/dyld.c:7818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn wine_preload_skip_pinned(img: *mut DynImage) {
    todo!("port wine_preload_skip_pinned")
}

/// C `static char ** g_aot_paths` (src/dyld.c:7852).
pub(super) static G_AOT_PATHS: core::sync::atomic::AtomicPtr<*mut c_char> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_aot_n` (src/dyld.c:7853).
pub(super) static G_AOT_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_aot_deps` (src/dyld.c:7853).
pub(super) static G_AOT_DEPS: AtomicI32 = AtomicI32::new(0);

/// C `AotVec` (dyld.c:7855).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AotVec {
    pub v: *mut u64,
    pub n: usize,
    pub cap: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(AotVec, v) == 0);
    assert!(core::mem::offset_of!(AotVec, n) == 8);
    assert!(core::mem::offset_of!(AotVec, cap) == 16);
    assert!(core::mem::size_of::<AotVec>() == 24);
    assert!(core::mem::align_of::<AotVec>() == 8);
};

impl Default for AotVec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `aot_push` (src/dyld.c:7857).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_push(a: *mut AotVec, x: u64) {
    todo!("port aot_push")
}

/// Port of C `aot_export` (src/dyld.c:7870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_export(ctx: *mut c_void, name: *const c_char, value: u64, flags: u64) -> i32 {
    todo!("port aot_export")
}

/// Port of C `aot_fileoff_addr` (src/dyld.c:7878).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_fileoff_addr(d: *const DynImage, off: u64) -> u64 {
    todo!("port aot_fileoff_addr")
}

/// Port of C `aot_image` (src/dyld.c:7892).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_image(d: *const DynImage, seed: *mut AotVec, rng: *mut AotVec) {
    todo!("port aot_image")
}

/// Port of C `aot_cache_code` (src/dyld.c:7958).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_cache_code(mhaddr: u64, rng: *mut AotVec) {
    todo!("port aot_cache_code")
}

/// Port of C `cmp_u64` (src/dyld.c:7974).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cmp_u64(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_u64")
}

/// Port of C `cmp_prof` (src/dyld.c:7980).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cmp_prof(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_prof")
}

/// Port of C `aot_below` (src/dyld.c:7986).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_below(v: *const u64, n: usize, stride: usize, a: u64) -> usize {
    todo!("port aot_below")
}

/// Port of C `aot_profile` (src/dyld.c:8002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_profile(cache: *mut Cache, pseed: *mut AotVec, dropped: *mut usize) -> usize {
    todo!("port aot_profile")
}

/// Port of C `aot_seen` (src/dyld.c:8039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_seen(seen: *mut *const DynImage, n: *mut i32, d: *const DynImage) -> i32 {
    todo!("port aot_seen")
}

/// Port of C `aot_run` (src/dyld.c:8049).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_run(vm: *mut Vm, cache: *mut Cache, first: i32) -> i32 {
    todo!("port aot_run")
}

/// Port of C `ocerz_dyld_filetype` (src/dyld.c:8118).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_filetype(path: *const c_char) -> i32 {
    todo!("port ocerz_dyld_filetype")
}

/// Port of C `ocerz_dyld_aot` (src/dyld.c:8128).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_aot(vm: *mut Vm, n: i32, paths: *mut *mut c_char, deps: i32, envp: *mut *mut c_char) -> i32 {
    todo!("port ocerz_dyld_aot")
}

/// Port of C `ocerz_dyld_run` (src/dyld.c:8156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_run(
    vm: *mut Vm,
    path: *const c_char,
    argc: i32,
    argv: *mut *mut c_char,
    envp: *mut *mut c_char,
) -> i32 {
    todo!("port ocerz_dyld_run")
}

/// Port of C `ocerz_dyld_lazy_bind` (src/dyld.c:8604).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_lazy_bind(image_private: u64, offset: u64, target: *mut u64, name: *mut c_char, n: usize) -> i32 {
    todo!("port ocerz_dyld_lazy_bind")
}
