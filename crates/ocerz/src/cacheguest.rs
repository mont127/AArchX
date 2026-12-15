//! Libraries of the Mac's own x86_64 shared cache, run as guest code in native
//! mode.
//!
//! ---- why ----
//! Native mode answers a C or Objective-C import with the host's arm64 library
//! through a crossing its API database describes.  A framework whose API is
//! Swift has no such crossing: Swift's calling convention, its metadata and its
//! generics give no signature to convert, so CryptoKit, Combine, SwiftUI and
//! the Swift halves of Foundation and the other frameworks cannot be bridged.
//! The only x86_64 code for them on a Mac with Apple silicon is the x86_64 dyld
//! shared cache macOS keeps for Rosetta, the one cache mode maps.  With
//! OCERZ_NATIVE_CACHE_SWIFT=1, native mode takes such a library from that cache
//! and runs it as guest code, as it runs a guest library from runtime/guest,
//! while every import the library makes of a library native mode does answer,
//! libSystem, libobjc, CoreFoundation, Foundation's Objective-C half, Security
//! and the rest, is pointed at the native answer.
//!
//! ---- what an image of the cache is like ----
//! An image in the cache is not a file that can be loaded.  Its segments keep
//! their cache addresses, which lie gigabytes apart (__TEXT in one subcache's
//! code mapping, __DATA_CONST and __DATA in its two data mappings, __LINKEDIT in
//! a symbol region shared by the whole subcache), and code reaches its data at
//! fixed distances, so an image can only run at those addresses, or with every
//! image it touches slid together.  It has no fixups: each pointer was bound
//! when the cache was built and is stored as a cache offset threaded into the
//! v2 slide info's per-page chains, which are the only record of which words
//! are pointers.  Its GOT entries are not its own: the builder coalesced the
//! GOTs of all the images of a subcache into one table at the start of the
//! subcache's first data mapping, and the image's own __got is left zero.  The
//! selector, class name and method type strings its Objective-C metadata names
//! are not its own either: they are uniqued into libobjc's __OBJC_RO segment,
//! and a relative method list in the cache measures its selector offsets from
//! one base, @selector(🤯), which the Objective-C optimization header names.
//!
//! Apple's dsc_extractor writes such an image out as a file, and the file keeps
//! all of that: the segments at their cache addresses with packed file
//! offsets, every pointer still in its slide-chain encoding with nothing left to
//! say which words are pointers, the __got empty, the strings missing.  It is
//! an image for reading, not for running, which is why this file reads the
//! cache itself.
//!
//! ---- mapping ----
//! The cache is slid as a whole, by one slide, so that its 28 GB window lies at
//! the top of the guest arena: everything in native mode that asks whether an
//! address is guest memory (an Objective-C class the guest defines, a pointer a
//! crossing converts, the fault report's guess at whose pointer was bad) asks
//! whether it is in the arena, and the cache's own addresses are not.  A single
//! slide keeps every distance inside the cache, so code still reaches its data
//! and its GOT, and the slide info exists exactly to add one: each unpacked
//! pointer gets it, as dyld's own sliding does.  The arena's allocator is kept
//! below the window (ocerz_mem_set_alloc_ceiling).  An image is mapped page by
//! page, 16 KB at a time: a page of a code or read-only mapping is the cache
//! file's page, mapped private and read-only, and a page of a data mapping is a
//! private copy whose slide chains are unpacked into slid pointers as it is
//! copied.  A page is mapped once whichever image asked first, because
//! neighbouring images share pages.  With an image come its subcache's coalesced
//! GOT, found as the span the patch table's GOT locations cover there, and
//! libobjc's __OBJC_RO and __OBJC_RW, the pooled strings and the canonical
//! protocols every image's protocol references were pointed at when the cache
//! was built.  Addresses this file hands out are slid; the image's own
//! load commands keep the cache's, and the loader records the slide as the
//! image's, as dyld does for a slid cache.
//!
//! ---- binding ----
//! Two images mapped in place need nothing to reach each other: the cache bound
//! them already.  What has to change is every use of a library native mode
//! answers, and the cache lists those uses itself: its patch table, the one dyld
//! uses to point the cache at a root that replaces one of its libraries, names
//! for every export of every image each location in another image that holds
//! it, and each coalesced GOT slot that holds it.  ocerz_cacheguest_each_use
//! walks that list for one exporting image, limited to mapped images and mapped
//! GOT pages, and the loader writes the native answer for each name there.  The
//! table is version 4 (dyld_cache_format.h in Apple's open-source dyld): eight-
//! byte data locations relative to the client's header and sixteen-byte GOT
//! locations relative to the cache.  A pointer into a native library that is
//! not an export, such as a string in libobjc's __OBJC_RO, is not in the table
//! and keeps pointing at the cache's copy, which is why those segments are mapped.
//!
//! ---- which libraries ----
//! ocerz_cacheguest_wants says which libraries come from the cache.  Those under
//! /usr/lib/swift, the Swift runtime and its overlays, come from it before the
//! guest root is consulted: a framework of the cache was built against Apple's
//! runtime and is bound to it, and one process holds one Swift runtime.  Any
//! other image of the cache comes from it when no API database describes it and
//! it is not one of libSystem's members, which libSystem's database answers.
//! libcorecrypto is the one member taken from the cache anyway: CryptoKit calls
//! corecrypto's C API, which no SDK header declares, so libSystem's database has
//! only stubs for it, and it is self-contained code that keeps no state of the
//! process's.  OCERZ_NATIVE_CACHE_SKIP names, colon-separated, path fragments of
//! images never to take.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C typedef `OcerzCacheUseVisit`.
pub type CacheUseVisit = Option<unsafe extern "C" fn(*mut c_void, *const c_char, u64, u64, i32) -> i32>;

/// C typedef `OcerzCacheSlotVisit`.
pub type CacheSlotVisit = Option<unsafe extern "C" fn(*mut c_void, u64, u64)>;

/// C `CG_STEM` (src/cacheguest.c:115).
const CG_STEM: &core::ffi::CStr = c"dyld_shared_cache_x86_64";

/// C `CG_FILES_MAX` (src/cacheguest.c:116).
const CG_FILES_MAX: u64 = 16u64;

/// C `CG_MAPS_MAX` (src/cacheguest.c:117).
const CG_MAPS_MAX: u64 = CG_FILES_MAX * 8u64;

/// C `CG_PAGE` (src/cacheguest.c:118).
const CG_PAGE: u64 = 0x4000u64;

/// C `CG_SEGS_MAX` (src/cacheguest.c:119).
const CG_SEGS_MAX: u64 = 16u64;

// TODO(port): initializer at src/cacheguest.c:121
/// C `static const char *const[2] g_cg_dirs` (src/cacheguest.c:121).
static G_CG_DIRS: crate::util::RacyCell<[*const c_char; 2]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 2]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `CgMap` (cacheguest.c:126).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CgMap {
    pub addr: u64,
    pub size: u64,
    pub fileoff: u64,
    pub file: i32,
    pub initprot: u32,
    pub slide: *const u8,
}

const _: () = {
    assert!(core::mem::offset_of!(CgMap, addr) == 0);
    assert!(core::mem::offset_of!(CgMap, size) == 8);
    assert!(core::mem::offset_of!(CgMap, fileoff) == 16);
    assert!(core::mem::offset_of!(CgMap, file) == 24);
    assert!(core::mem::offset_of!(CgMap, initprot) == 28);
    assert!(core::mem::offset_of!(CgMap, slide) == 32);
    assert!(core::mem::size_of::<CgMap>() == 40);
    assert!(core::mem::align_of::<CgMap>() == 8);
};

impl Default for CgMap {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `CgSeg` (cacheguest.c:133).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CgSeg {
    pub name: [c_char; 17],
    pub vmaddr: u64,
    pub vmsize: u64,
    pub initprot: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(CgSeg, name) == 0);
    assert!(core::mem::offset_of!(CgSeg, vmaddr) == 24);
    assert!(core::mem::offset_of!(CgSeg, vmsize) == 32);
    assert!(core::mem::offset_of!(CgSeg, initprot) == 40);
    assert!(core::mem::size_of::<CgSeg>() == 48);
    assert!(core::mem::align_of::<CgSeg>() == 8);
};

impl Default for CgSeg {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `CgImage` (cacheguest.c:139).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CgImage {
    pub mh: u64,
    pub path: *const c_char,
    pub nseg: i32,
    pub seg: [CgSeg; 16],
    pub file: i32,
    pub mapped: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(CgImage, mh) == 0);
    assert!(core::mem::offset_of!(CgImage, path) == 8);
    assert!(core::mem::offset_of!(CgImage, nseg) == 16);
    assert!(core::mem::offset_of!(CgImage, seg) == 24);
    assert!(core::mem::offset_of!(CgImage, file) == 792);
    assert!(core::mem::offset_of!(CgImage, mapped) == 796);
    assert!(core::mem::size_of::<CgImage>() == 800);
    assert!(core::mem::align_of::<CgImage>() == 8);
};

impl Default for CgImage {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `CgSpan` (cacheguest.c:148).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CgSpan {
    pub lo: u64,
    pub hi: u64,
    pub image: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(CgSpan, lo) == 0);
    assert!(core::mem::offset_of!(CgSpan, hi) == 8);
    assert!(core::mem::offset_of!(CgSpan, image) == 16);
    assert!(core::mem::size_of::<CgSpan>() == 24);
    assert!(core::mem::align_of::<CgSpan>() == 8);
};

impl Default for CgSpan {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/cacheguest.c:153:8)` (cacheguest.c:153).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GCgT {
    pub state: i32,
    pub nfiles: i32,
    pub fd: [i32; 16],
    pub view: [*const u8; 16],
    pub view_len: [usize; 16],
    pub map: [CgMap; 128],
    pub nmap: i32,
    pub base: u64,
    pub end: u64,
    pub hdr: *const u8,
    pub nimages: u32,
    pub img: *mut CgImage,
    pub span: *mut CgSpan,
    pub nspan: i32,
    pub patches: i32,
    pub pt_table: u64,
    pub pt_exports: u64,
    pub pt_clients: u64,
    pub pt_client_exports: u64,
    pub pt_locations: u64,
    pub pt_names: u64,
    pub pt_table_n: u64,
    pub pt_exports_n: u64,
    pub pt_clients_n: u64,
    pub pt_client_exports_n: u64,
    pub pt_locations_n: u64,
    pub pt_names_size: u64,
    pub pt_got_clients: u64,
    pub pt_got_client_exports: u64,
    pub pt_got_locations: u64,
    pub pt_got_clients_n: u64,
    pub pt_got_client_exports_n: u64,
    pub pt_got_locations_n: u64,
    pub got_lo: [u64; 16],
    pub got_hi: [u64; 16],
    pub got_mapped: [u8; 16],
    pub selector_base: u64,
    pub mapped: *mut u8,
    pub objc_mapped: i32,
    pub dylibs_trie: *const u8,
    pub dylibs_trie_size: u64,
    pub slide: u64,
    pub slid: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GCgT, state) == 0);
    assert!(core::mem::offset_of!(GCgT, nfiles) == 4);
    assert!(core::mem::offset_of!(GCgT, fd) == 8);
    assert!(core::mem::offset_of!(GCgT, view) == 72);
    assert!(core::mem::offset_of!(GCgT, view_len) == 200);
    assert!(core::mem::offset_of!(GCgT, map) == 328);
    assert!(core::mem::offset_of!(GCgT, nmap) == 5448);
    assert!(core::mem::offset_of!(GCgT, base) == 5456);
    assert!(core::mem::offset_of!(GCgT, end) == 5464);
    assert!(core::mem::offset_of!(GCgT, hdr) == 5472);
    assert!(core::mem::offset_of!(GCgT, nimages) == 5480);
    assert!(core::mem::offset_of!(GCgT, img) == 5488);
    assert!(core::mem::offset_of!(GCgT, span) == 5496);
    assert!(core::mem::offset_of!(GCgT, nspan) == 5504);
    assert!(core::mem::offset_of!(GCgT, patches) == 5508);
    assert!(core::mem::offset_of!(GCgT, pt_table) == 5512);
    assert!(core::mem::offset_of!(GCgT, pt_exports) == 5520);
    assert!(core::mem::offset_of!(GCgT, pt_clients) == 5528);
    assert!(core::mem::offset_of!(GCgT, pt_client_exports) == 5536);
    assert!(core::mem::offset_of!(GCgT, pt_locations) == 5544);
    assert!(core::mem::offset_of!(GCgT, pt_names) == 5552);
    assert!(core::mem::offset_of!(GCgT, pt_table_n) == 5560);
    assert!(core::mem::offset_of!(GCgT, pt_exports_n) == 5568);
    assert!(core::mem::offset_of!(GCgT, pt_clients_n) == 5576);
    assert!(core::mem::offset_of!(GCgT, pt_client_exports_n) == 5584);
    assert!(core::mem::offset_of!(GCgT, pt_locations_n) == 5592);
    assert!(core::mem::offset_of!(GCgT, pt_names_size) == 5600);
    assert!(core::mem::offset_of!(GCgT, pt_got_clients) == 5608);
    assert!(core::mem::offset_of!(GCgT, pt_got_client_exports) == 5616);
    assert!(core::mem::offset_of!(GCgT, pt_got_locations) == 5624);
    assert!(core::mem::offset_of!(GCgT, pt_got_clients_n) == 5632);
    assert!(core::mem::offset_of!(GCgT, pt_got_client_exports_n) == 5640);
    assert!(core::mem::offset_of!(GCgT, pt_got_locations_n) == 5648);
    assert!(core::mem::offset_of!(GCgT, got_lo) == 5656);
    assert!(core::mem::offset_of!(GCgT, got_hi) == 5784);
    assert!(core::mem::offset_of!(GCgT, got_mapped) == 5912);
    assert!(core::mem::offset_of!(GCgT, selector_base) == 5928);
    assert!(core::mem::offset_of!(GCgT, mapped) == 5936);
    assert!(core::mem::offset_of!(GCgT, objc_mapped) == 5944);
    assert!(core::mem::offset_of!(GCgT, dylibs_trie) == 5952);
    assert!(core::mem::offset_of!(GCgT, dylibs_trie_size) == 5960);
    assert!(core::mem::offset_of!(GCgT, slide) == 5968);
    assert!(core::mem::offset_of!(GCgT, slid) == 5976);
    assert!(core::mem::size_of::<GCgT>() == 5984);
    assert!(core::mem::align_of::<GCgT>() == 8);
};

impl Default for GCgT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/cacheguest.c:153:8) g_cg` (src/cacheguest.c:181).
static G_CG: crate::util::RacyCell<GCgT> =
    // SAFETY: all-zero bytes are a valid `GCgT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/cacheguest.c:183
/// C `static pthread_mutex_t g_cg_lock` (src/cacheguest.c:183).
static G_CG_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `cg_rd32` (src/cacheguest.c:185).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_rd32(p: *const u8) -> u32 {
    todo!("port cg_rd32")
}

/// Port of C `cg_rd64` (src/cacheguest.c:192).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_rd64(p: *const u8) -> u64 {
    todo!("port cg_rd64")
}

/// Port of C `cg_uleb` (src/cacheguest.c:199).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_uleb(pp: *mut *const u8, end: *const u8) -> u64 {
    todo!("port cg_uleb")
}

/// Port of C `cg_logging` (src/cacheguest.c:215).
fn cg_logging() -> i32 {
    todo!("port cg_logging")
}

/// Port of C `cg_map_of` (src/cacheguest.c:225).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_map_of(addr: u64) -> *mut CgMap {
    todo!("port cg_map_of")
}

/// Port of C `cg_view` (src/cacheguest.c:242).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_view(addr: u64, len: u64) -> *const u8 {
    todo!("port cg_view")
}

/// Port of C `cg_cstr` (src/cacheguest.c:253).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_cstr(addr: u64) -> *const c_char {
    todo!("port cg_cstr")
}

/// Port of C `cg_map_cmp` (src/cacheguest.c:263).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_map_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cg_map_cmp")
}

/// Port of C `cg_span_cmp` (src/cacheguest.c:269).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_span_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cg_span_cmp")
}

/// Port of C `cg_open_file` (src/cacheguest.c:275).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_open_file(path: *const c_char, index: i32) -> i32 {
    todo!("port cg_open_file")
}

/// Port of C `cg_parse_image` (src/cacheguest.c:321).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_parse_image(im: *mut CgImage) {
    todo!("port cg_parse_image")
}

/// Port of C `cg_find_got_spans` (src/cacheguest.c:349).
fn cg_find_got_spans() {
    todo!("port cg_find_got_spans")
}

/// Port of C `cg_read_patch_table` (src/cacheguest.c:370).
fn cg_read_patch_table() {
    todo!("port cg_read_patch_table")
}

/// Port of C `cg_open_locked` (src/cacheguest.c:410).
fn cg_open_locked() -> i32 {
    todo!("port cg_open_locked")
}

/// Port of C `cg_choose_slide` (src/cacheguest.c:487).
fn cg_choose_slide() -> i32 {
    todo!("port cg_choose_slide")
}

/// Port of C `ocerz_cacheguest_enabled` (src/cacheguest.c:503).
pub fn cacheguest_enabled() -> i32 {
    todo!("port ocerz_cacheguest_enabled")
}

/// Port of C `ocerz_cacheguest_slide` (src/cacheguest.c:530).
pub fn cacheguest_slide() -> u64 {
    todo!("port ocerz_cacheguest_slide")
}

/// Port of C `ocerz_cacheguest_count` (src/cacheguest.c:535).
pub fn cacheguest_count() -> i32 {
    todo!("port ocerz_cacheguest_count")
}

/// Port of C `ocerz_cacheguest_path` (src/cacheguest.c:540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_path(image: i32) -> *const c_char {
    todo!("port ocerz_cacheguest_path")
}

/// Port of C `ocerz_cacheguest_header` (src/cacheguest.c:545).
pub fn cacheguest_header(image: i32) -> u64 {
    todo!("port ocerz_cacheguest_header")
}

/// Port of C `cg_trie_alias` (src/cacheguest.c:550).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_trie_alias(path: *const c_char) -> i32 {
    todo!("port cg_trie_alias")
}

/// Port of C `cg_hash` (src/cacheguest.c:589).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_hash(s: *const c_char) -> u32 {
    todo!("port cg_hash")
}

/// C `static uint32_t * g_cg_path_index` (src/cacheguest.c:598).
static G_CG_PATH_INDEX: core::sync::atomic::AtomicPtr<u32> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_cg_path_mask` (src/cacheguest.c:599).
static G_CG_PATH_MASK: AtomicU32 = AtomicU32::new(0);

/// Port of C `cg_build_path_index` (src/cacheguest.c:601).
fn cg_build_path_index() {
    todo!("port cg_build_path_index")
}

/// Port of C `ocerz_cacheguest_find` (src/cacheguest.c:618).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_find(path: *const c_char) -> i32 {
    todo!("port ocerz_cacheguest_find")
}

/// Port of C `cg_skipped` (src/cacheguest.c:632).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_skipped(path: *const c_char) -> i32 {
    todo!("port cg_skipped")
}

/// Port of C `ocerz_cacheguest_wants` (src/cacheguest.c:645).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_wants(install_name: *const c_char) -> i32 {
    todo!("port ocerz_cacheguest_wants")
}

/// Port of C `cg_image_at_unslid` (src/cacheguest.c:666).
fn cg_image_at_unslid(addr: u64) -> i32 {
    todo!("port cg_image_at_unslid")
}

/// Port of C `ocerz_cacheguest_image_at` (src/cacheguest.c:683).
pub fn cacheguest_image_at(addr: u64) -> i32 {
    todo!("port ocerz_cacheguest_image_at")
}

/// Port of C `ocerz_cacheguest_segment` (src/cacheguest.c:688).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_segment(image: i32, n: i32, name: [c_char; 17], vmaddr: *mut u64, vmsize: *mut u64) -> i32 {
    todo!("port ocerz_cacheguest_segment")
}

/// Port of C `ocerz_cacheguest_selector_base` (src/cacheguest.c:699).
pub fn cacheguest_selector_base(addr: u64) -> u64 {
    todo!("port ocerz_cacheguest_selector_base")
}

/// Port of C `cg_unpack_chain` (src/cacheguest.c:709).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_unpack_chain(
    page: *mut u8,
    page_size: u64,
    start: u32,
    delta_mask: u64,
    delta_shift: i32,
    value_add: u64,
) {
    todo!("port cg_unpack_chain")
}

/// Port of C `cg_each_chain_slot` (src/cacheguest.c:729).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_each_chain_slot(
    m: *const CgMap,
    pg: u32,
    visit: Option<unsafe extern "C" fn(*mut c_void, u64, u64)>,
    ctx: *mut c_void,
) {
    todo!("port cg_each_chain_slot")
}

/// Port of C `cg_unpack_page` (src/cacheguest.c:774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_unpack_page(m: *const CgMap, page_addr: u64, dst: *mut u8) {
    todo!("port cg_unpack_page")
}

/// C `CgSlotCtx` (cacheguest.c:800).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CgSlotCtx {
    pub lo: u64,
    pub hi: u64,
    pub visit: CacheSlotVisit,
    pub ctx: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(CgSlotCtx, lo) == 0);
    assert!(core::mem::offset_of!(CgSlotCtx, hi) == 8);
    assert!(core::mem::offset_of!(CgSlotCtx, visit) == 16);
    assert!(core::mem::offset_of!(CgSlotCtx, ctx) == 24);
    assert!(core::mem::size_of::<CgSlotCtx>() == 32);
    assert!(core::mem::align_of::<CgSlotCtx>() == 8);
};

impl Default for CgSlotCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cg_slot_filter` (src/cacheguest.c:806).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_slot_filter(ctx: *mut c_void, location: u64, value: u64) {
    todo!("port cg_slot_filter")
}

/// Port of C `ocerz_cacheguest_each_slot` (src/cacheguest.c:813).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_each_slot(lo: u64, hi: u64, visit: CacheSlotVisit, ctx: *mut c_void) {
    todo!("port ocerz_cacheguest_each_slot")
}

/// Port of C `cg_page_mapped` (src/cacheguest.c:835).
fn cg_page_mapped(page: u64) -> i32 {
    todo!("port cg_page_mapped")
}

/// Port of C `cg_page_mark` (src/cacheguest.c:841).
fn cg_page_mark(page: u64) {
    todo!("port cg_page_mark")
}

/// Port of C `cg_map_run` (src/cacheguest.c:847).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_map_run(m: *mut CgMap, lo: u64, hi: u64) -> i32 {
    todo!("port cg_map_run")
}

/// Port of C `cg_map_range` (src/cacheguest.c:876).
fn cg_map_range(lo: u64, hi: u64) -> i32 {
    todo!("port cg_map_range")
}

/// Port of C `cg_map_objc_strings` (src/cacheguest.c:900).
fn cg_map_objc_strings() -> i32 {
    todo!("port cg_map_objc_strings")
}

/// Port of C `ocerz_cacheguest_map_image` (src/cacheguest.c:917).
pub fn cacheguest_map_image(image: i32) -> i32 {
    todo!("port ocerz_cacheguest_map_image")
}

/// C `CgBuf` (cacheguest.c:949).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CgBuf {
    pub p: *mut u8,
    pub n: usize,
    pub cap: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(CgBuf, p) == 0);
    assert!(core::mem::offset_of!(CgBuf, n) == 8);
    assert!(core::mem::offset_of!(CgBuf, cap) == 16);
    assert!(core::mem::size_of::<CgBuf>() == 24);
    assert!(core::mem::align_of::<CgBuf>() == 8);
};

impl Default for CgBuf {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cg_put` (src/cacheguest.c:954).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_put(b: *mut CgBuf, data: *const c_void, len: usize) -> i32 {
    todo!("port cg_put")
}

/// Port of C `cg_align` (src/cacheguest.c:974).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_align(b: *mut CgBuf) {
    todo!("port cg_align")
}

/// Port of C `cg_wr32` (src/cacheguest.c:980).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_wr32(p: *mut u8, v: u32) {
    todo!("port cg_wr32")
}

/// Port of C `cg_wr64` (src/cacheguest.c:985).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_wr64(p: *mut u8, v: u64) {
    todo!("port cg_wr64")
}

/// Port of C `ocerz_cacheguest_slice` (src/cacheguest.c:990).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_slice(image: i32, len_out: *mut usize) -> *mut u8 {
    todo!("port ocerz_cacheguest_slice")
}

/// Port of C `cg_export_name` (src/cacheguest.c:1112).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_export_name(export_index: u64, impl_out: *mut u32) -> *const c_char {
    todo!("port cg_export_name")
}

/// Port of C `cg_addend` (src/cacheguest.c:1125).
fn cg_addend(bits: u32) -> u64 {
    todo!("port cg_addend")
}

/// Port of C `ocerz_cacheguest_each_use` (src/cacheguest.c:1130).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_each_use(exporter: i32, visit: CacheUseVisit, ctx: *mut c_void) {
    todo!("port ocerz_cacheguest_each_use")
}

/// Port of C `ocerz_cacheguest_describe` (src/cacheguest.c:1186).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_describe(slid: u64, buf: *mut c_char, n: usize) -> *const c_char {
    todo!("port ocerz_cacheguest_describe")
}

/// Port of C `ocerz_cacheguest_logging` (src/cacheguest.c:1223).
pub fn cacheguest_logging() -> i32 {
    todo!("port ocerz_cacheguest_logging")
}

/// Port of C `ocerz_cacheguest_mapped` (src/cacheguest.c:1228).
pub fn cacheguest_mapped(slid: u64) -> i32 {
    todo!("port ocerz_cacheguest_mapped")
}

/// Port of C `ocerz_cacheguest_peek_pointer` (src/cacheguest.c:1236).
pub fn cacheguest_peek_pointer(slid: u64) -> u64 {
    todo!("port ocerz_cacheguest_peek_pointer")
}

/// Port of C `ocerz_cacheguest_peek_cstr` (src/cacheguest.c:1250).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_peek_cstr(slid: u64) -> *const c_char {
    todo!("port ocerz_cacheguest_peek_cstr")
}

/// Port of C `ocerz_cacheguest_exports_swift` (src/cacheguest.c:1256).
pub fn cacheguest_exports_swift(image: i32) -> i32 {
    todo!("port ocerz_cacheguest_exports_swift")
}

/// Port of C `cg_trie_count` (src/cacheguest.c:1323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_trie_count(
    start: *const u8,
    end: *const u8,
    off: u64,
    name: *mut c_char,
    len: usize,
    depth: i32,
    swift: *mut u32,
    other: *mut u32,
) {
    todo!("port cg_trie_count")
}

/// Port of C `ocerz_cacheguest_swift_only` (src/cacheguest.c:1357).
pub fn cacheguest_swift_only(image: i32) -> i32 {
    todo!("port ocerz_cacheguest_swift_only")
}

/// C `CgAlias` (cacheguest.c:1397).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CgAlias {
    pub image: i32,
    pub name: *const c_char,
    pub alias: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(CgAlias, image) == 0);
    assert!(core::mem::offset_of!(CgAlias, name) == 8);
    assert!(core::mem::offset_of!(CgAlias, alias) == 16);
    assert!(core::mem::size_of::<CgAlias>() == 24);
    assert!(core::mem::align_of::<CgAlias>() == 8);
};

impl Default for CgAlias {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static CgAlias * g_cg_alias` (src/cacheguest.c:1403).
static G_CG_ALIAS: core::sync::atomic::AtomicPtr<CgAlias> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_cg_alias_n` (src/cacheguest.c:1404).
static G_CG_ALIAS_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_cg_alias_cap` (src/cacheguest.c:1404).
static G_CG_ALIAS_CAP: AtomicI32 = AtomicI32::new(0);

/// C `CgTrieWalk` (cacheguest.c:1406).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CgTrieWalk {
    pub start: *const u8,
    pub end: *const u8,
    pub image: i32,
    pub deps: *mut *const c_char,
    pub ndeps: i32,
    pub name: [c_char; 1024],
}

const _: () = {
    assert!(core::mem::offset_of!(CgTrieWalk, start) == 0);
    assert!(core::mem::offset_of!(CgTrieWalk, end) == 8);
    assert!(core::mem::offset_of!(CgTrieWalk, image) == 16);
    assert!(core::mem::offset_of!(CgTrieWalk, deps) == 24);
    assert!(core::mem::offset_of!(CgTrieWalk, ndeps) == 32);
    assert!(core::mem::offset_of!(CgTrieWalk, name) == 36);
    assert!(core::mem::size_of::<CgTrieWalk>() == 1064);
    assert!(core::mem::align_of::<CgTrieWalk>() == 8);
};

impl Default for CgTrieWalk {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cg_alias_add` (src/cacheguest.c:1414).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_alias_add(image: i32, name: *const c_char, alias: *const c_char) {
    todo!("port cg_alias_add")
}

/// Port of C `cg_trie_aliases` (src/cacheguest.c:1430).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_trie_aliases(w: *mut CgTrieWalk, off: u64, len: usize, depth: i32) {
    todo!("port cg_trie_aliases")
}

/// Port of C `cg_build_aliases` (src/cacheguest.c:1469).
fn cg_build_aliases() {
    todo!("port cg_build_aliases")
}

/// Port of C `ocerz_cacheguest_alias` (src/cacheguest.c:1507).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cacheguest_alias(image: i32, name: *const c_char, nth: i32) -> *const c_char {
    todo!("port ocerz_cacheguest_alias")
}

/// Port of C `ocerz_cacheguest_objc_header` (src/cacheguest.c:1519).
pub fn cacheguest_objc_header(index: u32) -> u64 {
    todo!("port ocerz_cacheguest_objc_header")
}
