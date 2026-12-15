//! Maps the x86_64 dyld shared cache and resolves symbols out of it.
//!
//! ---- where the cache is ----
//! macOS 27 keeps the x86_64 cache in the Rosetta cryptex,
//! /System/Volumes/Preboot/Cryptexes/Rosetta/System/Library/dyld, and macOS 26
//! keeps it in the OS cryptex, /System/Volumes/Preboot/Cryptexes/OS/System/
//! Library/dyld.  The Rosetta location is tried first and the OS one only when
//! the Rosetta one holds no cache, so a macOS 27 machine maps exactly what it
//! did before and a macOS 26 machine runs cache mode at all; looking only in the
//! Rosetta cryptex had made every dynamic program on macOS 26 stop with "cannot
//! map shared cache".  The main file and its .NN subcaches always come from the
//! same directory, and ocerz_cache_dir names the one in use.
//!
//! ---- lazy rebasing ----
//! The v2 slide info stores every pointer as offset|delta-chain bits, so the
//! DATA and DATA_CONST regions - about 500 MB - need unpacking even at slide 0.
//! Doing that eagerly touched and copy-on-wrote every page at process start,
//! ~200 ms of it.  Instead those regions are mapped PROT_NONE and each 16 KB
//! host page is unpacked on its first touch, from the SIGSEGV handler, then
//! given its final protection.  A page is unpacked into a private scratch
//! mapping and installed atomically: unpacking in place after an mprotect(RW)
//! let every other thread read the raw pointer chains mid-unpack, and
//! libswiftCore in steam.exe dereferenced one of those half-baked pointers.
//! Kept PROT_NONE until the remap, a concurrent reader simply faults, waits for
//! the page to finish and retries against it.  A page this thread already
//! retried once is not a lazy-unpack fault, so an alignment or protection fault
//! on an unpacked page still reaches the real handler.  The lock covers only the
//! per-page state: a page is marked in flight under it and rebuilt outside it,
//! so threads touching different pages unpack them in parallel, and a thread
//! waiting on the lock or on an in-flight page yields and then sleeps rather
//! than spinning.  Fork takes that lock like the other emulator locks, once no
//! page is in flight, or the child inherits one nobody releases.
//!
//! ---- patched pages ----
//! Some engines make a libsystem page writable to patch it in place, so every
//! subcache mapping is recorded (which also tells an address in the cache apart
//! from a wild one) along with write-watch state for the pages a guest has
//! mprotect'ed writable.  A lazily-slid page must be unpacked before such an
//! mprotect, because once it is accessible the fault that would have rebased it
//! never comes.  PROT_EXEC is always dropped: guest code is never executed by
//! the host.  When code has been translated out of a patched page, write is
//! taken back off it so the next patch faults instead of going unseen.
//!
//! ---- symbol resolution ----
//! Every import not satisfied by its own declared dependency falls back to a
//! walk of all ~3000 cache images, and Wine's loaders resolve the same libsystem
//! symbols for every module they map, so the answers are memoized - the cache's
//! export tries do not change at runtime.
//!
//! Two-level namespace resolution looks up a symbol in the SPECIFIC dylib the
//! binary named, following re-exports, rather than taking the flat walk: a
//! binary that links /usr/lib/libcrypto.46.dylib (LibreSSL 3.3.6) must bind
//! OpenSSL_version there even though the cache also carries libcrypto.44 (2.8.3)
//! exporting the same name, and the flat walk bound it to whichever image came
//! first, so openssl reported the wrong version.  The path-to-header lookup goes
//! through the index below because resolving every import of a dependency would
//! otherwise rescan all ~3600 images.  A dylib lookup follows LC_REEXPORT_DYLIB as well as re-exports
//! in the trie, because an umbrella such as libSystem answers for its members
//! only through those load commands.
//!
//! All of that runs on an index built once per process: install path to image
//! and header to image in open-addressed tables, and per image, filled on first
//! use, its export trie and its linked images in ordinal order with their kind.
//! The path memo it replaced was 512 direct-mapped slots, so under Wine, which
//! resolves thousands of OpenGL and AppKit names through dlsym, colliding paths
//! fell back to a strcmp over every image and a webhelper spent a quarter of its
//! startup in resolve_in_dylib, strcmp and strlen; a dlsym miss on a framework
//! handle cost 2 ms against Rosetta's 30 us.  A breadth-first search from one
//! image walks the index with a visited bitmap and memoizes its answer per image
//! and name.  Two searches share it: ocerz_cache_resolve_from_image follows every
//! link, upward ones included, and ocerz_cache_dlsym_image skips upward links
//! the way dlsym does (OCERZ_DLSYM_UPWARD follows them there too).
//!
//! A weak-coalescing bind (ordinal -3) asks whether any image already defines
//! the name, and dyld answers it only from images that define weak symbols,
//! MH_WEAK_DEFINES.  Walking the whole cache instead cost Electron Framework
//! about 2,560 misses of 1.8 ms each, 4.6 s per process, because its weak names
//! are its own C++ and no system library has them.  Those binds walk the ~300
//! weak-defining images only, and after 128 of them a 1 MB bloom filter of
//! every name those images and their re-exports export turns a miss into one
//! probe.  The names are hashed along the trie edges rather than rebuilt, which
//! keeps the build near 40 ms, and a program with a handful of weak binds never
//! pays it.  The filter is built privately and published with a release store,
//! because readers test it without the lock.
//!
//! The image list holds each library once, under its install name; every other
//! path for it, /usr/lib/libz.dylib for libz.1.dylib or libgcc_s.1.dylib for
//! libSystem, is only in the cache's dylibs trie, at header offset 0x108 in the
//! public dyld_cache_format.h, which maps a path to an image index.  A path
//! missing from the image list is looked up there, which is how 6,677 of the
//! 10,595 paths in the macOS 27 Intel cache are reached.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OcerzCache` (cache.h:20).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Cache {
    pub mapped: i32,
    pub base: u64,
    pub hdr: *const u8,
    pub images_off: u32,
    pub images_cnt: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Cache, mapped) == 0);
    assert!(core::mem::offset_of!(Cache, base) == 8);
    assert!(core::mem::offset_of!(Cache, hdr) == 16);
    assert!(core::mem::offset_of!(Cache, images_off) == 24);
    assert!(core::mem::offset_of!(Cache, images_cnt) == 28);
    assert!(core::mem::size_of::<Cache>() == 32);
    assert!(core::mem::align_of::<Cache>() == 8);
};

impl Default for Cache {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `CACHE_STEM` (src/cache.c:112).
const CACHE_STEM: &core::ffi::CStr = c"dyld_shared_cache_x86_64";

// TODO(port): initializer at src/cache.c:114
/// C `static const char *const[2] g_cache_dirs` (src/cache.c:114).
static G_CACHE_DIRS: crate::util::RacyCell<[*const c_char; 2]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 2]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `CACHE_MAX_SUBCACHES` (src/cache.c:118).
const CACHE_MAX_SUBCACHES: u64 = 16u64;

/// C `EXPORT_FLAGS_REEXPORT` (src/cache.c:119).
const EXPORT_FLAGS_REEXPORT: u64 = 0x08u64;

/// C `EXPORT_FLAGS_KIND_MASK` (src/cache.c:121).
const EXPORT_FLAGS_KIND_MASK: u64 = 0x03u64;

/// C `EXPORT_FLAGS_KIND_ABSOLUTE` (src/cache.c:122).
const EXPORT_FLAGS_KIND_ABSOLUTE: u64 = 0x02u64;

/// Port of C `rd32` (src/cache.c:124).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rd32(p: *const u8) -> u32 {
    todo!("port rd32")
}

/// Port of C `rd64` (src/cache.c:131).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rd64(p: *const u8) -> u64 {
    todo!("port rd64")
}

/// Port of C `uleb` (src/cache.c:138).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn uleb(pp: *mut *const u8, end: *const u8) -> u64 {
    todo!("port uleb")
}

/// Port of C `subcache_f2a` (src/cache.c:154).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn subcache_f2a(hdr: *const u8, rec_off: u32, rec_cnt: u32, foff: u64) -> u64 {
    todo!("port subcache_f2a")
}

/// Port of C `rebase_chain_v2` (src/cache.c:165).
fn rebase_chain_v2(page_base: u64, page_end: u64, start4: u16, cache_base: u64, delta_mask: u64, delta_shift: i32) {
    todo!("port rebase_chain_v2")
}

/// C `LAZY_MAX` (src/cache.c:187).
const LAZY_MAX: u64 = 16u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/cache.c:188:8)` (cache.c:188).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GLazyT {
    pub addr: u64,
    pub size: u64,
    pub page_size: u32,
    pub si: *const u8,
    pub cache_base: u64,
    pub final_prot: i32,
    pub done: *mut u8,
    pub fd: i32,
    pub foff: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GLazyT, addr) == 0);
    assert!(core::mem::offset_of!(GLazyT, size) == 8);
    assert!(core::mem::offset_of!(GLazyT, page_size) == 16);
    assert!(core::mem::offset_of!(GLazyT, si) == 24);
    assert!(core::mem::offset_of!(GLazyT, cache_base) == 32);
    assert!(core::mem::offset_of!(GLazyT, final_prot) == 40);
    assert!(core::mem::offset_of!(GLazyT, done) == 48);
    assert!(core::mem::offset_of!(GLazyT, fd) == 56);
    assert!(core::mem::offset_of!(GLazyT, foff) == 64);
    assert!(core::mem::size_of::<GLazyT>() == 72);
    assert!(core::mem::align_of::<GLazyT>() == 8);
};

impl Default for GLazyT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/cache.c:188:8)[16] g_lazy` (src/cache.c:197).
static G_LAZY: crate::util::RacyCell<[GLazyT; 16]> =
    // SAFETY: all-zero bytes are a valid `[GLazyT; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_lazy` (src/cache.c:198).
static G_N_LAZY: AtomicI32 = AtomicI32::new(0);

/// C `static volatile int g_lazy_lock` (src/cache.c:199).
static G_LAZY_LOCK: AtomicI32 = AtomicI32::new(0);

/// C `static int g_lazy_inflight` (src/cache.c:200).
static G_LAZY_INFLIGHT: AtomicI32 = AtomicI32::new(0);

/// Port of C `lazy_backoff` (src/cache.c:202).
fn lazy_backoff(s: u32) {
    todo!("port lazy_backoff")
}

/// Port of C `lazy_lock` (src/cache.c:214).
fn lazy_lock() {
    todo!("port lazy_lock")
}

/// Port of C `lazy_unlock` (src/cache.c:220).
fn lazy_unlock() {
    todo!("port lazy_unlock")
}

/// Port of C `rebase_page_v2` (src/cache.c:225).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rebase_page_v2(page_base: u64, page_size: u64, pg: u32, cache_base: u64, si: *const u8) {
    todo!("port rebase_page_v2")
}

/// C `LAZY_SEEN_MAX` (src/cache.c:252).
const LAZY_SEEN_MAX: u64 = 32768u64;

/// C `static uint64_t[32768] g_lazy_seen` (src/cache.c:253).
static G_LAZY_SEEN: crate::util::RacyCell<[u64; 32768]> =
    // SAFETY: all-zero bytes are a valid `[u64; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static size_t g_lazy_seen_n` (src/cache.c:254).
static G_LAZY_SEEN_N: AtomicUsize = AtomicUsize::new(0);

/// Port of C `ocerz_cache_lazy_pages` (src/cache.c:256).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_lazy_pages(out: *mut *const u64) -> usize {
    todo!("port ocerz_cache_lazy_pages")
}

/// Port of C `ocerz_cache_lazy_fault` (src/cache.c:262).
pub fn cache_lazy_fault(addr: usize) -> i32 {
    todo!("port ocerz_cache_lazy_fault")
}

/// Port of C `ocerz_cache_prefork` (src/cache.c:359).
pub fn cache_prefork() {
    todo!("port ocerz_cache_prefork")
}

/// Port of C `ocerz_cache_postfork` (src/cache.c:369).
pub fn cache_postfork() {
    todo!("port ocerz_cache_postfork")
}

/// Port of C `ocerz_cache_lazy_region` (src/cache.c:374).
pub fn cache_lazy_region(addr: usize) -> i32 {
    todo!("port ocerz_cache_lazy_region")
}

/// C `CMAP_MAX` (src/cache.c:381).
const CMAP_MAX: u64 = CACHE_MAX_SUBCACHES * 8u64;

/// C `WATCH_ARMED` (src/cache.c:382).
const WATCH_ARMED: u64 = 1u64;

/// C `WATCH_WRITABLE` (src/cache.c:383).
const WATCH_WRITABLE: u64 = 2u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/cache.c:384:8)` (cache.c:384).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GCmapT {
    pub addr: u64,
    pub size: u64,
    pub watch: *mut u8,
    pub text: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GCmapT, addr) == 0);
    assert!(core::mem::offset_of!(GCmapT, size) == 8);
    assert!(core::mem::offset_of!(GCmapT, watch) == 16);
    assert!(core::mem::offset_of!(GCmapT, text) == 24);
    assert!(core::mem::size_of::<GCmapT>() == 32);
    assert!(core::mem::align_of::<GCmapT>() == 8);
};

impl Default for GCmapT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/cache.c:384:8)[128] g_cmap` (src/cache.c:388).
static G_CMAP: crate::util::RacyCell<[GCmapT; 128]> =
    // SAFETY: all-zero bytes are a valid `[GCmapT; 128]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_cmap` (src/cache.c:389).
static G_N_CMAP: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/cache.c:390
/// C `static uint64_t g_cmap_lo` (src/cache.c:390).
static G_CMAP_LO: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/cache.c:390
/// C `static uint64_t g_cmap_hi` (src/cache.c:390).
static G_CMAP_HI: AtomicU64 = AtomicU64::new(0);

/// C `static volatile int g_any_watch` (src/cache.c:391).
static G_ANY_WATCH: AtomicI32 = AtomicI32::new(0);

/// Port of C `cmap_find` (src/cache.c:393).
fn cmap_find(addr: usize) -> i32 {
    todo!("port cmap_find")
}

/// Port of C `ocerz_cache_region` (src/cache.c:401).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_cache_region(addr: usize) -> i32 {
    todo!("port ocerz_cache_region")
}

/// Port of C `ocerz_cache_text` (src/cache.c:407).
pub fn cache_text(lo: u64, hi: u64, inside: i32) -> i32 {
    todo!("port ocerz_cache_text")
}

/// Port of C `watch_slot` (src/cache.c:421).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn watch_slot(addr: usize, alloc: i32) -> *mut u8 {
    todo!("port watch_slot")
}

/// Port of C `ocerz_cache_protect` (src/cache.c:441).
pub fn cache_protect(addr: usize, len: u64, prot: i32) -> i32 {
    todo!("port ocerz_cache_protect")
}

/// Port of C `ocerz_cache_write_fault` (src/cache.c:462).
pub fn cache_write_fault(addr: usize) -> i32 {
    todo!("port ocerz_cache_write_fault")
}

/// Port of C `ocerz_cache_arm_exec` (src/cache.c:475).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_cache_arm_exec(lo: u64, hi: u64) {
    todo!("port ocerz_cache_arm_exec")
}

/// Port of C `rebase_slide_v2` (src/cache.c:488).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rebase_slide_v2(map_addr: u64, map_size: u64, cache_base: u64, si: *const u8) {
    todo!("port rebase_slide_v2")
}

/// Port of C `map_subcache` (src/cache.c:522).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_subcache(path: *const c_char, is_main: i32, c: *mut Cache) -> i32 {
    todo!("port map_subcache")
}

/// C `static const OcerzCache * g_named_cache` (src/cache.c:632).
static G_NAMED_CACHE: core::sync::atomic::AtomicPtr<Cache> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_cache_dir` (src/cache.c:634).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_dir() -> *const c_char {
    todo!("port ocerz_cache_dir")
}

/// Port of C `ocerz_cache_map` (src/cache.c:645).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_map(c: *mut Cache) -> i32 {
    todo!("port ocerz_cache_map")
}

/// Port of C `ocerz_cache_uuid` (src/cache.c:680).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_uuid() -> *const u8 {
    todo!("port ocerz_cache_uuid")
}

/// Port of C `ocerz_cache_name_for_addr` (src/cache.c:685).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_name_for_addr(addr: u64, base_out: *mut u64) -> *const c_char {
    todo!("port ocerz_cache_name_for_addr")
}

/// Port of C `ocerz_cache_image_addr` (src/cache.c:707).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_image_addr(c: *mut Cache, i: u32, path_out: *mut *const c_char) -> u64 {
    todo!("port ocerz_cache_image_addr")
}

/// Port of C `dylib_export_region` (src/cache.c:720).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dylib_export_region(mh_addr: u64, trie_start: *mut *const u8, trie_end: *mut *const u8) -> i32 {
    todo!("port dylib_export_region")
}

/// Port of C `trie_lookup` (src/cache.c:757).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn trie_lookup(
    start: *const u8,
    end: *const u8,
    sym: *const c_char,
    is_reexport: *mut i32,
    reexport_ord: *mut u64,
    reexport_name: *mut *const c_char,
    found: *mut i32,
    flags_out: *mut u64,
) -> u64 {
    todo!("port trie_lookup")
}

/// Port of C `ocerz_cache_find_alias` (src/cache.c:805).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_find_alias(c: *mut Cache, path: *const c_char) -> u64 {
    todo!("port ocerz_cache_find_alias")
}

/// C `CacheImgInfo` (cache.c:848).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CacheImgInfo {
    pub ts: *const u8,
    pub te: *const u8,
    pub ndeps: u32,
    pub dep: *mut u32,
    pub dep_kind: *mut u8,
}

const _: () = {
    assert!(core::mem::offset_of!(CacheImgInfo, ts) == 0);
    assert!(core::mem::offset_of!(CacheImgInfo, te) == 8);
    assert!(core::mem::offset_of!(CacheImgInfo, ndeps) == 16);
    assert!(core::mem::offset_of!(CacheImgInfo, dep) == 24);
    assert!(core::mem::offset_of!(CacheImgInfo, dep_kind) == 32);
    assert!(core::mem::size_of::<CacheImgInfo>() == 40);
    assert!(core::mem::align_of::<CacheImgInfo>() == 8);
};

impl Default for CacheImgInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `CacheIndex` (cache.c:855).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CacheIndex {
    pub c: *mut Cache,
    pub n: u32,
    pub mask: u32,
    pub by_path: *mut u32,
    pub by_mh: *mut u32,
    pub info: *mut *mut CacheImgInfo,
}

const _: () = {
    assert!(core::mem::offset_of!(CacheIndex, c) == 0);
    assert!(core::mem::offset_of!(CacheIndex, n) == 8);
    assert!(core::mem::offset_of!(CacheIndex, mask) == 12);
    assert!(core::mem::offset_of!(CacheIndex, by_path) == 16);
    assert!(core::mem::offset_of!(CacheIndex, by_mh) == 24);
    assert!(core::mem::offset_of!(CacheIndex, info) == 32);
    assert!(core::mem::size_of::<CacheIndex>() == 40);
    assert!(core::mem::align_of::<CacheIndex>() == 8);
};

impl Default for CacheIndex {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): C macro CIX_NONE = 0xffffffffu (src/cache.c:863)

/// C `DEP_LOAD` (src/cache.c).
const DEP_LOAD: i64 = 0;

/// C `DEP_REEXPORT` (src/cache.c).
const DEP_REEXPORT: i64 = 1;

/// C `DEP_UPWARD` (src/cache.c).
const DEP_UPWARD: i64 = 2;

/// C `static CacheIndex * g_cix` (src/cache.c:865).
static G_CIX: core::sync::atomic::AtomicPtr<CacheIndex> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `cix_str_hash` (src/cache.c:869).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cix_str_hash(s: *const c_char) -> u32 {
    todo!("port cix_str_hash")
}

/// Port of C `cix_mh_hash` (src/cache.c:885).
fn cix_mh_hash(mh: u64) -> u32 {
    todo!("port cix_mh_hash")
}

/// Port of C `cix_get` (src/cache.c:890).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cix_get(c: *mut Cache) -> *mut CacheIndex {
    todo!("port cix_get")
}

/// Port of C `cix_by_path` (src/cache.c:943).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cix_by_path(ix: *mut CacheIndex, path: *const c_char) -> u32 {
    todo!("port cix_by_path")
}

/// Port of C `cix_by_mh` (src/cache.c:955).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cix_by_mh(ix: *mut CacheIndex, mh: u64) -> u32 {
    todo!("port cix_by_mh")
}

/// Port of C `ocerz_cache_image_of_path` (src/cache.c:965).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_image_of_path(c: *mut Cache, path: *const c_char, cache_path: *mut *const c_char) -> u64 {
    todo!("port ocerz_cache_image_of_path")
}

/// Port of C `cache_image_by_path` (src/cache.c:983).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cache_image_by_path(c: *mut Cache, path: *const c_char) -> u64 {
    todo!("port cache_image_by_path")
}

/// Port of C `cix_info` (src/cache.c:1004).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cix_info(ix: *mut CacheIndex, i: u32) -> *const CacheImgInfo {
    todo!("port cix_info")
}

/// Port of C `dylib_ordinal_name` (src/cache.c:1066).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dylib_ordinal_name(mh: u64, ord: u64) -> *const c_char {
    todo!("port dylib_ordinal_name")
}

/// Port of C `resolve_in_dylib` (src/cache.c:1086).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn resolve_in_dylib(c: *mut Cache, mh: u64, sym: *const c_char, depth: i32, found: *mut i32) -> u64 {
    todo!("port resolve_in_dylib")
}

/// C `RMEMO_SLOTS` (src/cache.c:1182).
const RMEMO_SLOTS: u64 = 1u64 << 16u64;

/// C `ResolveMemo` (cache.c:1183).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ResolveMemo {
    pub name: *mut c_char,
    pub val: u64,
    pub found: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ResolveMemo, name) == 0);
    assert!(core::mem::offset_of!(ResolveMemo, val) == 8);
    assert!(core::mem::offset_of!(ResolveMemo, found) == 16);
    assert!(core::mem::size_of::<ResolveMemo>() == 24);
    assert!(core::mem::align_of::<ResolveMemo>() == 8);
};

impl Default for ResolveMemo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static ResolveMemo[65536] g_rmemo` (src/cache.c:1184).
static G_RMEMO: crate::util::RacyCell<[ResolveMemo; 65536]> =
    // SAFETY: all-zero bytes are a valid `[ResolveMemo; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/cache.c:1185
/// C `static pthread_mutex_t g_rmemo_lock` (src/cache.c:1185).
static G_RMEMO_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `rmemo_hash` (src/cache.c:1187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rmemo_hash(s: *const c_char) -> u32 {
    todo!("port rmemo_hash")
}

/// Port of C `rmemo_find` (src/cache.c:1194).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rmemo_find(symbol: *const c_char) -> *mut ResolveMemo {
    todo!("port rmemo_find")
}

/// Port of C `ocerz_cache_resolve_ex` (src/cache.c:1208).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_resolve_ex(c: *mut Cache, symbol: *const c_char, found: *mut i32) -> u64 {
    todo!("port ocerz_cache_resolve_ex")
}

/// Port of C `cache_image_by_path_memo` (src/cache.c:1243).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cache_image_by_path_memo(c: *mut Cache, path: *const c_char) -> u64 {
    todo!("port cache_image_by_path_memo")
}

/// Port of C `ocerz_cache_resolve_in_image` (src/cache.c:1248).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_resolve_in_image(
    c: *mut Cache,
    path: *const c_char,
    symbol: *const c_char,
    found: *mut i32,
) -> u64 {
    todo!("port ocerz_cache_resolve_in_image")
}

/// Port of C `ocerz_cache_resolve_in_mh` (src/cache.c:1270).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_resolve_in_mh(c: *mut Cache, mh: u64, symbol: *const c_char, found: *mut i32) -> u64 {
    todo!("port ocerz_cache_resolve_in_mh")
}

/// Port of C `ocerz_cache_path_of_mh` (src/cache.c:1279).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_path_of_mh(c: *mut Cache, mh: u64) -> *const c_char {
    todo!("port ocerz_cache_path_of_mh")
}

/// Port of C `ocerz_cache_has_image` (src/cache.c:1295).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_has_image(c: *mut Cache, mh: u64) -> i32 {
    todo!("port ocerz_cache_has_image")
}

/// C `FMEMO_SLOTS` (src/cache.c:1308).
const FMEMO_SLOTS: u64 = 1u64 << 15u64;

/// C `FromMemo` (cache.c:1309).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FromMemo {
    pub mh: u64,
    pub name: *mut c_char,
    pub val: u64,
    pub found: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(FromMemo, mh) == 0);
    assert!(core::mem::offset_of!(FromMemo, name) == 8);
    assert!(core::mem::offset_of!(FromMemo, val) == 16);
    assert!(core::mem::offset_of!(FromMemo, found) == 24);
    assert!(core::mem::size_of::<FromMemo>() == 32);
    assert!(core::mem::align_of::<FromMemo>() == 8);
};

impl Default for FromMemo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static FromMemo[32768] g_fmemo` (src/cache.c:1310).
static G_FMEMO: crate::util::RacyCell<[FromMemo; 32768]> =
    // SAFETY: all-zero bytes are a valid `[FromMemo; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/cache.c:1311
/// C `static pthread_mutex_t g_fmemo_lock` (src/cache.c:1311).
static G_FMEMO_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `fmemo_find` (src/cache.c:1313).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fmemo_find(mh: u64, symbol: *const c_char) -> *mut FromMemo {
    todo!("port fmemo_find")
}

/// Port of C `resolve_from_index` (src/cache.c:1325).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn resolve_from_index(
    c: *mut Cache,
    ix: *mut CacheIndex,
    root: u32,
    mh: u64,
    symbol: *const c_char,
    found: *mut i32,
    skip_upward: i32,
) -> u64 {
    todo!("port resolve_from_index")
}

/// Port of C `ocerz_cache_dlsym_image` (src/cache.c:1389).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_dlsym_image(c: *mut Cache, mh: u64, symbol: *const c_char, found: *mut i32) -> u64 {
    todo!("port ocerz_cache_dlsym_image")
}

/// Port of C `ocerz_cache_resolve_from_image` (src/cache.c:1406).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_resolve_from_image(c: *mut Cache, mh: u64, symbol: *const c_char, found: *mut i32) -> u64 {
    todo!("port ocerz_cache_resolve_from_image")
}

/// Port of C `cache_resolve_walk` (src/cache.c:1451).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cache_resolve_walk(c: *mut Cache, symbol: *const c_char, found: *mut i32) -> u64 {
    todo!("port cache_resolve_walk")
}

/// C `FNV64_BASIS` (src/cache.c:1467).
const FNV64_BASIS: u64 = 14695981039346656037u64;

/// C `FNV64_PRIME` (src/cache.c:1468).
const FNV64_PRIME: u64 = 1099511628211u64;

/// C `NAMEBLOOM_BITS` (src/cache.c:1469).
const NAMEBLOOM_BITS: u64 = 1u64 << 23u64;

/// C `WEAK_FILTER_AFTER` (src/cache.c:1470).
const WEAK_FILTER_AFTER: u64 = 128u64;

/// Port of C `fnv64_extend` (src/cache.c:1472).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fnv64_extend(h: u64, s: *const c_char, n: usize) -> u64 {
    todo!("port fnv64_extend")
}

/// Port of C `bloom_probe_bits` (src/cache.c:1479).
fn bloom_probe_bits(h: u64, bits: *mut u32) {
    todo!("port bloom_probe_bits")
}

/// Port of C `bloom_add` (src/cache.c:1489).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bloom_add(bloom: *mut u8, h: u64) {
    todo!("port bloom_add")
}

/// Port of C `bloom_has` (src/cache.c:1497).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bloom_has(bloom: *const u8, h: u64) -> i32 {
    todo!("port bloom_has")
}

/// Port of C `trie_collect` (src/cache.c:1507).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn trie_collect(
    start: *const u8,
    end: *const u8,
    node: *const u8,
    h: u64,
    depth: i32,
    bloom: *mut u8,
    count: *mut u64,
) -> i32 {
    todo!("port trie_collect")
}

/// Port of C `collect_image_exports` (src/cache.c:1538).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn collect_image_exports(
    c: *mut Cache,
    mh: u64,
    bloom: *mut u8,
    count: *mut u64,
    seen: *mut u64,
    nseen: *mut u32,
    cap: u32,
    depth: i32,
) -> i32 {
    todo!("port collect_image_exports")
}

/// C `WEAKBLOOM_MAGIC` (src/cache.c:1584).
const WEAKBLOOM_MAGIC: u64 = 0x4d4c4257u64;

/// C `WeakBloomHead` (cache.c:1585).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WeakBloomHead {
    pub magic: u32,
    pub bits: u32,
    pub uuid: [u8; 16],
    pub count: u64,
    pub sum: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(WeakBloomHead, magic) == 0);
    assert!(core::mem::offset_of!(WeakBloomHead, bits) == 4);
    assert!(core::mem::offset_of!(WeakBloomHead, uuid) == 8);
    assert!(core::mem::offset_of!(WeakBloomHead, count) == 24);
    assert!(core::mem::offset_of!(WeakBloomHead, sum) == 32);
    assert!(core::mem::size_of::<WeakBloomHead>() == 40);
    assert!(core::mem::align_of::<WeakBloomHead>() == 8);
};

impl Default for WeakBloomHead {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `weakbloom_sum` (src/cache.c:1591).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn weakbloom_sum(bloom: *const u8) -> u64 {
    todo!("port weakbloom_sum")
}

/// Port of C `weakbloom_path` (src/cache.c:1602).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn weakbloom_path(c: *const Cache, path: *mut c_char, n: usize, for_write: i32) -> i32 {
    todo!("port weakbloom_path")
}

/// Port of C `weakbloom_load` (src/cache.c:1613).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn weakbloom_load(c: *const Cache) -> *mut u8 {
    todo!("port weakbloom_load")
}

/// Port of C `weakbloom_save` (src/cache.c:1637).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn weakbloom_save(c: *const Cache, bloom: *const u8, count: u64) {
    todo!("port weakbloom_save")
}

/// Port of C `ocerz_cache_resolve_weak_ex` (src/cache.c:1657).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_resolve_weak_ex(
    c: *mut Cache,
    symbol: *const c_char,
    found: *mut i32,
    loaded: Option<unsafe extern "C" fn(u64) -> i32>,
) -> u64 {
    todo!("port ocerz_cache_resolve_weak_ex")
}

/// Port of C `ocerz_cache_resolve` (src/cache.c:1723).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_resolve(c: *mut Cache, symbol: *const c_char) -> u64 {
    todo!("port ocerz_cache_resolve")
}
