//! The dyld API surface that libdyld's trampolines dispatch through.
//!
//! The part that carries the weight is the dependency closure: the set of images
//! handed to libobjc's map_images in the initial batch.  An image left out of it
//! is one whose categories never attach to the classes other images own, which
//! surfaces as an unrecognized selector a long way from the cause.  The closure
//! used to be walked through a separate fixed 1024-entry queue, which capped it
//! well below the 3609 images this cache holds and, once full, dropped a
//! dependency for good - and it filled early, because a dylib every image links
//! was pushed once per dependent.  Safari died in SafariMain on -[NSBundle
//! safari_version] that way; the guest test for it is that Safari reaches its
//! first window.  Now the closure array is itself the work list, deduped through
//! an open-addressed set of the same mach_headers so appending stays O(1), each
//! image is appended and therefore walked exactly once, and the only bound left
//! is the cache's own size (Safari's closure is about 1500 of 3609).
//!
//! The cache has already merged every image's categories into the method lists
//! of the classes they extend, and libobjc exposes them once the owning image is
//! marked loaded, so startup images never report their category lists.  An image
//! mapped after startup does report them, because the classes it extends may be
//! realized by then with copied method lists that only a category list can reach.
//! OCERZ_PRELOAD_OBJC still moves named cache images' closures into the initial
//! batch, and "@cat" does that for every image that defines categories.
//!
//! A callback registered for bulk image loads is kept, not just driven once: it
//! hears every image already listed when it registers, and then each batch a
//! dlopen adds, before that batch's initializers for a disk image and as soon as
//! a cache image joins the list.  libxpc is the one that registers, and it is how
//! a framework's embedded XPC services become reachable: driven only at startup,
//! every framework a program dlopened later had services launchd answered with
//! "No such process", so a Wine process could not reach MTLCompilerService to
//! compile a shader or the accessibility service behind AppKit's text input, and
//! steam.exe retried the view bridge a thousand times a second.  A disk image's
//! path is handed over as well as a cache image's.  OCERZ_NO_BULK_NOTIFY=1
//! leaves later batches unannounced.
//!
//! libsystem_platform's string and memory routines get two kinds of special
//! treatment from the translator, and this file is where it learns which code
//! they are.  The image's function starts are read once, and the names
//! memmove, strlen and the rest are resolved from libSystem, as a program binds
//! them, keeping the answers that land in libsystem_platform's text.  Resolving
//! them in libsystem_platform itself only worked while it had an upward link to
//! libSystem: macOS 26.7's has none and exports __platform_memmove and the
//! like, which libsystem_c re-exports under the plain names, so every lookup
//! missed, the translator answered none of them in place and none was
//! translated with plain accesses.  Some of those exports
//! are the routine itself; others are a six-byte jump through a pointer the
//! library fills in with the variant it chose for the processor, and for those
//! the pointer is read when the question is asked, never the stub's enclosing
//! function, which is eight kilobytes of unrelated stubs.  ocerz_dyldapi_memfn
//! answers whether an address lies inside one of those routines, which are
//! translated with plain accesses even where ordered accesses are required:
//! they move bytes at arbitrary alignments, nearly half of their eight-byte
//! accesses straddle a sixteen-byte boundary at random offsets, and each one
//! that does costs a barrier, which made a copy four and a half times slower
//! than Rosetta's.  OCERZ_NO_MEMFN_PLAIN=1 turns that off.
//! ocerz_dyldapi_leaf_entry answers, for an address that is exactly the
//! exported entry of one of ten of them, the routine in src/leaf.s that does
//! the same work with the guest's registers in place, and whether it writes;
//! the translator puts a call to it at the head of that block, ahead of the
//! x86 code it keeps translating for the cases the routine declines.
//!
//! An API ocerz does not implement answers zero in RAX and zero in RDX.  RDX
//! matters because a dyld API may return a pair, and leaving the guest's own RDX
//! in place hands the caller a count it never computed.  _dyld_get_lib_msg_send
//! _offsets, slot +0x450, is exactly that shape: it answers a table and a count.
//! With RDX left alone the count was whatever happened to be in the register,
//! and a process died much later in os_unfair_lock_recursive_abort inside class
//! realization; answering an empty table with a count of zero ends that.  The
//! slot is answered explicitly as well, since ocerz has no such table to offer.
//!
//! What each slot is, is known by running code, never by reading Apple's.
//! tools/dyldslots.sh calls every name the SDK's libdyld.tbd exports, with
//! zero arguments, under OCERZ_DYLDAPI_TRACE=1, which prints each arrival in
//! this table with its arguments and caller, so a public name is paired with
//! the slot its call reaches first; OCERZ_DLSYMLOG=1 prints every dlsym with its
//! handle, result and caller.  A slot no export reaches first is named by
//! its caller in a traced run, through dladdr: +0x358 is called from
//! _dyld_objc_register_callbacks.  tools/dyldslots.sh --check, part of the
//! dynamic tests, fails for any slot answered here that has no such witness,
//! and for any change in the pinned pairs in tools/dyldslots.pinned.
//!
//! _NSGetExecutablePath behaves as dyld's does: a buffer the path fits in gets
//! the path and a size left exactly as the caller set it, and only a buffer too
//! small has the size rewritten, to the length the path needs, with -1 returned.
//! The slot used to write the length back on success as well, which an arm64
//! build of the same program never sees; the app_bundle native case compares the
//! two.
//!
//! Which image holds an address - asked by _dyld_find_unwind_sections once for
//! every frame an exception unwinds through, and by the image-containing-address
//! slots - is answered from a sorted table of every mapped segment of the
//! closure and the cache, searched by bisection, with a running maximum of the
//! segment ends so overlapping ranges are still found.  It used to walk the load
//! commands of each closure image and then of all 3609 cache images per call.
//! The table is rebuilt when the closure changes, and a segment with no
//! protection at all, __PAGEZERO, is left out of it.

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
use crate::cpu::Cpu;
use crate::macho::{LC_SEGMENT_64, LoadCommand, MH_MAGIC_64, MachHeader64, SegmentCommand64};
use crate::vm::Vm;

// TODO(port): C macro OCERZ_DYLDAPI_LO = 0x00000000dda00000ull

// TODO(port): C macro OCERZ_DYLDAPI_HI = 0x00000000dda10000ull

/// C `OCERZ_BRIDGE_OFF`.
pub const BRIDGE_OFF: u64 = 0x8000u64;

/// C `OCERZ_DYLDAPI_LO` (dyldapi.h:10): the guest page the dyld API trampolines live in.
pub const DYLDAPI_LO: u64 = 0x0000_0000_dda0_0000;
/// C `OCERZ_DYLDAPI_HI` (dyldapi.h:11).
pub const DYLDAPI_HI: u64 = 0x0000_0000_dda1_0000;

/// C `DYLDAPI_VTABLE_SIZE` (src/dyldapi.c:120).
const DYLDAPI_VTABLE_SIZE: u64 = 0x2000u64;

/// C `PRELOAD_MAX` (src/dyldapi.c:122).
const PRELOAD_MAX: u64 = 8192u64;

/// C `static uint64_t g_apis_global` (src/dyldapi.c:124).
static G_APIS_GLOBAL: AtomicU64 = AtomicU64::new(0);

/// C `static struct OcerzCache * g_cache` (src/dyldapi.c:125).
static G_CACHE: core::sync::atomic::AtomicPtr<Cache> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t g_headeropt_rw` (src/dyldapi.c:126).
static G_HEADEROPT_RW: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_headeropt_ro` (src/dyldapi.c:127).
static G_HEADEROPT_RO: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_sel_pool` (src/dyldapi.c:128).
static G_SEL_POOL: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_selopt` (src/dyldapi.c:129).
static G_SELOPT: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_clsopt` (src/dyldapi.c:130).
static G_CLSOPT: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_protoopt` (src/dyldapi.c:131).
static G_PROTOOPT: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_block_scratch` (src/dyldapi.c:132).
static G_BLOCK_SCRATCH: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_objc_make_mutable` (src/dyldapi.c:133).
static G_OBJC_MAKE_MUTABLE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_cache_start` (src/dyldapi.c:134).
static G_CACHE_START: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_cache_size` (src/dyldapi.c:135).
static G_CACHE_SIZE: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t g_main_path`.
pub static G_MAIN_PATH: AtomicU64 = AtomicU64::new(0);

/// C `DYLDAPI_NOOP_OFF` (src/dyldapi.c:138).
const DYLDAPI_NOOP_OFF: u64 = 0x2000u64;

/// C `static uint64_t * g_closure_mh` (src/dyldapi.c:139).
static G_CLOSURE_MH: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_closure_n` (src/dyldapi.c:140).
static G_CLOSURE_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_closure_cap` (src/dyldapi.c:141).
static G_CLOSURE_CAP: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t * g_closure_hash` (src/dyldapi.c:142).
static G_CLOSURE_HASH: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static unsigned int g_closure_hash_mask` (src/dyldapi.c:143).
static G_CLOSURE_HASH_MASK: AtomicU32 = AtomicU32::new(0);

/// C `static uint64_t g_objc_mapped_cb` (src/dyldapi.c:145).
static G_OBJC_MAPPED_CB: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_objc_init_cb` (src/dyldapi.c:147).
static G_OBJC_INIT_CB: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_objc_init_info` (src/dyldapi.c:149).
static G_OBJC_INIT_INFO: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t * g_objc_dlopen_mapped` (src/dyldapi.c:150).
static G_OBJC_DLOPEN_MAPPED: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_objc_dlopen_mapped_n` (src/dyldapi.c:151).
static G_OBJC_DLOPEN_MAPPED_N: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t * g_objc_mapped_hash` (src/dyldapi.c:156).
static G_OBJC_MAPPED_HASH: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t * g_objc_cdone_hash` (src/dyldapi.c:156).
static G_OBJC_CDONE_HASH: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_main_bv_platform` (src/dyldapi.c:158).
static G_MAIN_BV_PLATFORM: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_main_bv_minos` (src/dyldapi.c:158).
static G_MAIN_BV_MINOS: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_main_bv_sdk` (src/dyldapi.c:158).
static G_MAIN_BV_SDK: AtomicU32 = AtomicU32::new(0);

/// Port of C `methdump_diag` (src/dyldapi.c:170).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn methdump_diag(tag: *const c_char) {
    todo!("port methdump_diag")
}

/// Port of C `parse_build_version` (src/dyldapi.c:186).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn parse_build_version(mh: u64, plat: *mut u32, minos: *mut u32, sdk: *mut u32) {
    todo!("port parse_build_version")
}

/// Port of C `build_version_at_least` (src/dyldapi.c:213).
fn build_version_at_least(plat: u32, have: u32, q: u64) -> u64 {
    todo!("port build_version_at_least")
}

/// Port of C `dylib_name_matches` (src/dyldapi.c:224).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dylib_name_matches(install_name: *const c_char, library_name: *const c_char) -> i32 {
    todo!("port dylib_name_matches")
}

/// Port of C `link_time_library_version` (src/dyldapi.c:240).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn link_time_library_version(library_name: *const c_char) -> i32 {
    todo!("port link_time_library_version")
}

/// Port of C `runtime_library_version` (src/dyldapi.c:277).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn runtime_library_version(library_name: *const c_char) -> i32 {
    todo!("port runtime_library_version")
}

/// C `DYLDAPI_DISK_MAX` (src/dyldapi.c:312).
const DYLDAPI_DISK_MAX: u64 = 256u64;

/// C `static uint64_t[256] g_disk_mh` (src/dyldapi.c:313).
static G_DISK_MH: crate::util::RacyCell<[u64; 256]> =
    // SAFETY: all-zero bytes are a valid `[u64; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t[256] g_disk_path` (src/dyldapi.c:314).
static G_DISK_PATH: crate::util::RacyCell<[u64; 256]> =
    // SAFETY: all-zero bytes are a valid `[u64; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_disk_n` (src/dyldapi.c:315).
static G_DISK_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_dyldapi_register_image` (src/dyldapi.c:317).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyldapi_register_image(mh: u64, path: *const c_char) {
    todo!("port ocerz_dyldapi_register_image")
}

/// Port of C `disk_gpath_for_mh` (src/dyldapi.c:340).
fn disk_gpath_for_mh(mh: u64) -> u64 {
    todo!("port disk_gpath_for_mh")
}

/// Port of C `disk_path_for_mh` (src/dyldapi.c:348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn disk_path_for_mh(mh: u64) -> *const c_char {
    todo!("port disk_path_for_mh")
}

/// Port of C `find_section_sz` (src/dyldapi.c:354).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find_section_sz(mh: u64, sect: *const c_char, size_out: *mut u64) -> u64 {
    todo!("port find_section_sz")
}

/// Port of C `find_section_any` (src/dyldapi.c:390).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find_section_any(mh: u64, sect: *const c_char) -> u64 {
    todo!("port find_section_any")
}

/// Port of C `image_slide` (src/dyldapi.c:395).
fn image_slide(mh: u64) -> u64 {
    if mh == 0 {
        return 0;
    }
    // SAFETY: `mh` is the guest address of a mapped image header, whose load commands follow it.
    unsafe {
        let h = crate::mem::g2h(mh).cast::<MachHeader64>();
        if (*h).magic != MH_MAGIC_64 {
            return 0;
        }
        let mut lc = h.add(1).cast::<u8>().cast_const();
        for _ in 0..(*h).ncmds {
            let l = lc.cast::<LoadCommand>().read_unaligned();
            if l.cmd == LC_SEGMENT_64 {
                let s = lc.cast::<SegmentCommand64>().read_unaligned();
                if s.fileoff == 0 && s.filesize != 0 {
                    return mh.wrapping_sub(s.vmaddr);
                }
            }
            lc = lc.add(l.cmdsize as usize);
        }
    }
    0
}

/// C `CACHE_HDR_OBJC_OPTS` (src/dyldapi.c:413).
const CACHE_HDR_OBJC_OPTS: u64 = 0x1d0u64;

/// C `OBJC_OPTS_SEL_TABLE` (src/dyldapi.c:414).
const OBJC_OPTS_SEL_TABLE: u64 = 0x18u64;

/// C `OBJC_OPTS_SEL_BASE` (src/dyldapi.c:415).
const OBJC_OPTS_SEL_BASE: u64 = 0x30u64;

/// Port of C `cache_find_path_ex` (src/dyldapi.c:418): the cache's image of a path, by its own index
/// (ocerz_cache_image_of_path), then an alias.
///
/// # Safety
///
/// `cache` valid, `path` a C string, `cache_path` null or writable.
unsafe fn cache_find_path_ex(cache: *mut Cache, path: *const c_char, cache_path: *mut *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let mh = crate::cache::cache_image_of_path(cache, path, cache_path);
        if mh != 0 {
            return mh;
        }
        let alias = crate::cache::cache_find_alias(cache, path);
        if alias != 0 && !cache_path.is_null() {
            *cache_path = core::ptr::null();
            let mut i = 0;
            while i < (*cache).images_cnt && (*cache_path).is_null() {
                let mut p = core::ptr::null();
                if crate::cache::cache_image_addr(cache, i, &raw mut p) == alias {
                    *cache_path = p;
                }
                i += 1;
            }
            if (*cache_path).is_null() {
                return 0;
            }
        }
        alias
    }
}

/// Port of C `cache_find_path` (src/dyldapi.c:437).
///
/// # Safety
///
/// `cache` valid and `path` a C string.
unsafe fn cache_find_path(cache: *mut Cache, path: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe { cache_find_path_ex(cache, path, core::ptr::null_mut()) }
}

/// Port of C `cache_find_canonical` (src/dyldapi.c:442).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cache_find_canonical(path: *const c_char, cache_path: *mut *const c_char) -> u64 {
    todo!("port cache_find_canonical")
}

/// C `PcRange` (dyldapi.c:459).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PcRange {
    pub lo: u64,
    pub hi: u64,
    pub mh: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(PcRange, lo) == 0);
    assert!(core::mem::offset_of!(PcRange, hi) == 8);
    assert!(core::mem::offset_of!(PcRange, mh) == 16);
    assert!(core::mem::size_of::<PcRange>() == 24);
    assert!(core::mem::align_of::<PcRange>() == 8);
};

impl Default for PcRange {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `PcIndex` (dyldapi.c:463).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PcIndex {
    pub r: *mut PcRange,
    pub maxhi: *mut u64,
    pub n: usize,
    pub closure_n: i32,
    pub closure_mh: *mut u64,
}

const _: () = {
    assert!(core::mem::offset_of!(PcIndex, r) == 0);
    assert!(core::mem::offset_of!(PcIndex, maxhi) == 8);
    assert!(core::mem::offset_of!(PcIndex, n) == 16);
    assert!(core::mem::offset_of!(PcIndex, closure_n) == 24);
    assert!(core::mem::offset_of!(PcIndex, closure_mh) == 32);
    assert!(core::mem::size_of::<PcIndex>() == 40);
    assert!(core::mem::align_of::<PcIndex>() == 8);
};

impl Default for PcIndex {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static PcIndex * g_pcidx` (src/dyldapi.c:471).
static G_PCIDX: core::sync::atomic::AtomicPtr<PcIndex> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static pthread_mutex_t g_pcidx_lock` (src/dyldapi.c:472).
static G_PCIDX_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `pcrange_cmp` (src/dyldapi.c:474).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pcrange_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port pcrange_cmp")
}

/// Port of C `pcidx_add_image` (src/dyldapi.c:480).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pcidx_add_image(r: *mut *mut PcRange, n: usize, cap: *mut usize, mh: u64) -> usize {
    todo!("port pcidx_add_image")
}

/// Port of C `pcidx_finish` (src/dyldapi.c:510).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pcidx_finish(ni: *mut PcIndex, r: *mut PcRange, n: usize) {
    todo!("port pcidx_finish")
}

/// C `static PcIndex * g_pcidx_cache` (src/dyldapi.c:529).
static G_PCIDX_CACHE: core::sync::atomic::AtomicPtr<PcIndex> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `pcidx_cache` (src/dyldapi.c:531).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pcidx_cache() -> *const PcIndex {
    todo!("port pcidx_cache")
}

/// Port of C `pcidx_current` (src/dyldapi.c:550).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pcidx_current() -> *const PcIndex {
    todo!("port pcidx_current")
}

/// Port of C `pcidx_find` (src/dyldapi.c:576).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pcidx_find(ix: *const PcIndex, pc: u64) -> u64 {
    todo!("port pcidx_find")
}

/// Port of C `image_for_pc` (src/dyldapi.c:594).
fn image_for_pc(pc: u64) -> u64 {
    todo!("port image_for_pc")
}

/// Port of C `image_nearest_symbol` (src/dyldapi.c:600).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn image_nearest_symbol(mh: u64, addr: u64, sname_out: *mut u64, saddr_out: *mut u64) {
    todo!("port image_nearest_symbol")
}

/// Port of C `cache_path_for_mh` (src/dyldapi.c:670).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cache_path_for_mh(cache: *mut Cache, mh: u64) -> *const c_char {
    todo!("port cache_path_for_mh")
}

/// Port of C `set_add` (src/dyldapi.c:678).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_add(out: *mut u64, n: i32, cap: i32, seen: *mut u64, mask: u32, mh: u64) -> i32 {
    todo!("port set_add")
}

/// Port of C `set_has` (src/dyldapi.c:697).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_has(seen: *const u64, mask: u32, mh: u64) -> i32 {
    todo!("port set_has")
}

/// Port of C `closure_add` (src/dyldapi.c:708).
fn closure_add(mh: u64) {
    todo!("port closure_add")
}

/// Port of C `ocerz_dylib_dep_delayed` (src/dyldapi.c:727).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dylib_dep_delayed(lc: *const u8) -> i32 {
    todo!("port ocerz_dylib_dep_delayed")
}

/// Port of C `image_closure_walk` (src/dyldapi.c:743).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn image_closure_walk(
    cache: *mut Cache,
    root: u64,
    out: *mut u64,
    n: i32,
    cap: i32,
    seen: *mut u64,
    mask: u32,
) -> i32 {
    todo!("port image_closure_walk")
}

/// Port of C `compute_closure` (src/dyldapi.c:770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn compute_closure(cache: *mut Cache, main_mh: u64) {
    todo!("port compute_closure")
}

/// Port of C `ocerz_dyldapi_cache_image_loaded` (src/dyldapi.c:782).
pub fn dyldapi_cache_image_loaded(mh: u64) -> i32 {
    todo!("port ocerz_dyldapi_cache_image_loaded")
}

/// Port of C `ocerz_dyldapi_loaded_images` (src/dyldapi.c:791).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyldapi_loaded_images(mh: *mut *const u64) -> i32 {
    todo!("port ocerz_dyldapi_loaded_images")
}

/// Port of C `ocerz_dyldapi_register_cache_image` (src/dyldapi.c:797).
pub fn dyldapi_register_cache_image(mh: u64) {
    todo!("port ocerz_dyldapi_register_cache_image")
}

/// Port of C `lazy_load_path` (src/dyldapi.c:810).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn lazy_load_path(mh: u64, flag: u64, weak: *mut i32) -> *const c_char {
    todo!("port lazy_load_path")
}

/// Port of C `api_lazy_load` (src/dyldapi.c:868).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn api_lazy_load(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port api_lazy_load")
}

/// Port of C `ocerz_dyldapi_setup` (src/dyldapi.c:897).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyldapi_setup(cache: *mut Cache) -> i32 {
    todo!("port ocerz_dyldapi_setup")
}

/// Port of C `api_return` (src/dyldapi.c:1006).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn api_return(cpu: *mut Cpu, result: u64) {
    todo!("port api_return")
}

/// Port of C `fast_const` (src/dyldapi.c:1024).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fast_const(p: *mut u8, v: u32) -> usize {
    todo!("port fast_const")
}

/// Port of C `fast_at_least` (src/dyldapi.c:1032).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fast_at_least(p: *mut u8, plat: u32, have: u32) -> usize {
    todo!("port fast_at_least")
}

/// Port of C `dyldapi_fast_slots` (src/dyldapi.c:1053).
fn dyldapi_fast_slots(vtable: u64) {
    todo!("port dyldapi_fast_slots")
}

/// C `BULK_CB_MAX` (src/dyldapi.c:1074).
const BULK_CB_MAX: u64 = 16u64;

/// C `static uint64_t[16] g_bulk_cb` (src/dyldapi.c:1075).
static G_BULK_CB: crate::util::RacyCell<[u64; 16]> =
    // SAFETY: all-zero bytes are a valid `[u64; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_bulk_n` (src/dyldapi.c:1076).
static G_BULK_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_bulk_reported` (src/dyldapi.c:1077).
static G_BULK_REPORTED: AtomicI32 = AtomicI32::new(0);

/// C `static pthread_mutex_t g_bulk_lock` (src/dyldapi.c:1078).
static G_BULK_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `bulk_call` (src/dyldapi.c:1080).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bulk_call(vm: *mut Vm, func: u64, from: i32, to: i32, stack_top: u64) {
    todo!("port bulk_call")
}

/// Port of C `bulk_take_new` (src/dyldapi.c:1103).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bulk_take_new(cbs: *mut u64, nc: *mut i32, from: *mut i32, to: *mut i32) -> i32 {
    todo!("port bulk_take_new")
}

/// Port of C `ocerz_dyldapi_notify_added` (src/dyldapi.c:1116).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyldapi_notify_added(vm: *mut Vm, stack_top: u64) {
    todo!("port ocerz_dyldapi_notify_added")
}

/// Port of C `api_register_for_bulk_image_loads` (src/dyldapi.c:1129).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn api_register_for_bulk_image_loads(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port api_register_for_bulk_image_loads")
}

/// Port of C `objc_preload_append` (src/dyldapi.c:1151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn objc_preload_append(mhs: *mut u64, paths: *mut u64, iis: *mut u64, np: *mut i32, max: i32) {
    todo!("port objc_preload_append")
}

/// C `static int g_objc_preload_added` (src/dyldapi.c:1221).
static G_OBJC_PRELOAD_ADDED: AtomicI32 = AtomicI32::new(0);

/// Port of C `api_objc_register_callbacks` (src/dyldapi.c:1223).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn api_objc_register_callbacks(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port api_objc_register_callbacks")
}

/// Port of C `objc_image_already_loaded` (src/dyldapi.c:1336).
fn objc_image_already_loaded(mh: u64) -> i32 {
    todo!("port objc_image_already_loaded")
}

/// Port of C `hash_put` (src/dyldapi.c:1341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hash_put(seen: *mut u64, mask: u32, mh: u64) {
    todo!("port hash_put")
}

/// Port of C `objc_note_mapped` (src/dyldapi.c:1351).
fn objc_note_mapped(mh: u64) {
    todo!("port objc_note_mapped")
}

/// Port of C `objc_closure_done` (src/dyldapi.c:1370).
fn objc_closure_done(mh: u64) -> i32 {
    todo!("port objc_closure_done")
}

/// Port of C `objc_note_closure_done` (src/dyldapi.c:1377).
fn objc_note_closure_done(mh: u64) {
    todo!("port objc_note_closure_done")
}

/// Port of C `hinfo_ro_index` (src/dyldapi.c:1384).
fn hinfo_ro_index(mh: u64) -> i32 {
    todo!("port hinfo_ro_index")
}

/// Port of C `hinfo_diag` (src/dyldapi.c:1402).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn hinfo_diag(tag: *const c_char, mh: u64) {
    todo!("port hinfo_diag")
}

/// Port of C `objc_drive_map_images` (src/dyldapi.c:1414).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn objc_drive_map_images(vm: *mut Vm, mhs: *const u64, n: i32) {
    todo!("port objc_drive_map_images")
}

/// Port of C `ocerz_dyldapi_objc_map_one` (src/dyldapi.c:1446).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyldapi_objc_map_one(vm: *mut Vm, mh: u64) {
    todo!("port ocerz_dyldapi_objc_map_one")
}

// TODO(port): C function-like macro `CLSHASH_MIX` at src/dyldapi.c:1493

/// Port of C `clshash_lookup8` (src/dyldapi.c:1501).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn clshash_lookup8(k: *const u8, length: usize, level: u64) -> u64 {
    todo!("port clshash_lookup8")
}

/// C `CLSOPT_MAX_HITS` (src/dyldapi.c:1546).
const CLSOPT_MAX_HITS: u64 = 16u64;

/// Port of C `stringhash_find_raw` (src/dyldapi.c:1548).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn stringhash_find_raw(table: u64, key: *const c_char, od_out: *mut u64, dups_out: *mut u64) -> i32 {
    todo!("port stringhash_find_raw")
}

/// Port of C `stringhash_lookup` (src/dyldapi.c:1585).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn stringhash_lookup(table: u64, key: *const c_char, out: *mut u64, max: i32) -> i32 {
    todo!("port stringhash_lookup")
}

/// Port of C `clsopt_lookup` (src/dyldapi.c:1606).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn clsopt_lookup(key: *const c_char, out: *mut u64, max: i32) -> i32 {
    todo!("port clsopt_lookup")
}

/// C `static const char ** g_selidx` (src/dyldapi.c:1611).
static G_SELIDX: core::sync::atomic::AtomicPtr<*const c_char> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_selidx_cap` (src/dyldapi.c:1612).
static G_SELIDX_CAP: AtomicU32 = AtomicU32::new(0);

/// C `static pthread_mutex_t g_selidx_lock` (src/dyldapi.c:1613).
static G_SELIDX_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `selhash` (src/dyldapi.c:1615).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn selhash(s: *const c_char, n: usize) -> u64 {
    todo!("port selhash")
}

/// Port of C `selpool_build` (src/dyldapi.c:1632).
fn selpool_build() {
    todo!("port selpool_build")
}

/// Port of C `selopt_canonical` (src/dyldapi.c:1692).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn selopt_canonical(want: *const c_char) -> u64 {
    todo!("port selopt_canonical")
}

/// Port of C `selpool_canonical` (src/dyldapi.c:1728).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn selpool_canonical(want: *const c_char) -> u64 {
    todo!("port selpool_canonical")
}

/// C `MEMFN_MAX` (src/dyldapi.c:1767).
const MEMFN_MAX: u64 = 128u64;

/// C `MEMFN_BYTES_MAX` (src/dyldapi.c:1768).
const MEMFN_BYTES_MAX: u64 = 0x4000u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/dyldapi.c:1770:8)` (dyldapi.c:1770).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GMemfnT {
    pub lo: u64,
    pub hi: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GMemfnT, lo) == 0);
    assert!(core::mem::offset_of!(GMemfnT, hi) == 8);
    assert!(core::mem::size_of::<GMemfnT>() == 16);
    assert!(core::mem::align_of::<GMemfnT>() == 8);
};

impl Default for GMemfnT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/dyldapi.c:1770:8)[128] g_memfn` (src/dyldapi.c:1772).
static G_MEMFN: crate::util::RacyCell<[GMemfnT; 128]> =
    // SAFETY: all-zero bytes are a valid `[GMemfnT; 128]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(int) g_memfn_n` (src/dyldapi.c:1773).
static G_MEMFN_N: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t[128] g_memfn_slot` (src/dyldapi.c:1774).
static G_MEMFN_SLOT: crate::util::RacyCell<[u64; 128]> =
    // SAFETY: all-zero bytes are a valid `[u64; 128]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_memfn_slots` (src/dyldapi.c:1775).
static G_MEMFN_SLOTS: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t * g_memfn_starts` (src/dyldapi.c:1776).
static G_MEMFN_STARTS: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_memfn_nstarts` (src/dyldapi.c:1777).
static G_MEMFN_NSTARTS: AtomicUsize = AtomicUsize::new(0);

/// C `static uint64_t g_memfn_text_lo` (src/dyldapi.c:1778).
static G_MEMFN_TEXT_LO: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_memfn_text_hi` (src/dyldapi.c:1778).
static G_MEMFN_TEXT_HI: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(int) g_memfn_built` (src/dyldapi.c:1779).
static G_MEMFN_BUILT: AtomicI32 = AtomicI32::new(0);

/// C `static pthread_mutex_t g_memfn_lock` (src/dyldapi.c:1780).
static G_MEMFN_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `LEAF_ENTRY_MAX` (src/dyldapi.c:1793).
const LEAF_ENTRY_MAX: u64 = 16u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/dyldapi.c:1794:8)` (dyldapi.c:1794).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GLeafEntryT {
    pub entry: u64,
    pub routine: Option<unsafe extern "C" fn()>,
    pub writes: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GLeafEntryT, entry) == 0);
    assert!(core::mem::offset_of!(GLeafEntryT, routine) == 8);
    assert!(core::mem::offset_of!(GLeafEntryT, writes) == 16);
    assert!(core::mem::size_of::<GLeafEntryT>() == 24);
    assert!(core::mem::align_of::<GLeafEntryT>() == 8);
};

impl Default for GLeafEntryT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/dyldapi.c:1794:8)[16] g_leaf_entry` (src/dyldapi.c:1798).
static G_LEAF_ENTRY: crate::util::RacyCell<[GLeafEntryT; 16]> =
    // SAFETY: all-zero bytes are a valid `[GLeafEntryT; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_leaf_entries` (src/dyldapi.c:1799).
static G_LEAF_ENTRIES: AtomicI32 = AtomicI32::new(0);

/// Port of C `memfn_function` (src/dyldapi.c:1807): the bounds of the function of libsystem_platform's text that holds
/// `addr`, if it is small enough to be one of the routines.
///
/// # Safety
///
/// `lo_out` and `hi_out` writable; called after the build.
unsafe fn memfn_function(addr: u64, lo_out: *mut u64, hi_out: *mut u64) -> i32 {
    let n = G_MEMFN_NSTARTS.load(Relaxed);
    let text_hi = G_MEMFN_TEXT_HI.load(Relaxed);
    let starts = G_MEMFN_STARTS.load(Relaxed);
    if n == 0 {
        return 0;
    }
    // SAFETY: the build leaves `n` ascending starts, never freed.
    unsafe {
        let starts = core::slice::from_raw_parts(starts, n);
        if addr < starts[0] || addr >= text_hi {
            return 0;
        }
        let at = starts.partition_point(|&s| s <= addr) - 1;
        let end = starts.get(at + 1).copied().unwrap_or(text_hi);
        if end - starts[at] > MEMFN_BYTES_MAX {
            return 0;
        }
        *lo_out = starts[at];
        *hi_out = end;
    }
    1
}

/// Port of C `memfn_confirm_locked` (src/dyldapi.c:1829): records a routine's bounds; under `G_MEMFN_LOCK`.
fn memfn_confirm_locked(lo: u64, hi: u64) {
    let count = &G_MEMFN_N;
    let n = count.load(SeqCst) as usize;
    // SAFETY: entries below the count are never rewritten, and the lock keeps writers apart.
    unsafe {
        let table = G_MEMFN.get();
        if (0..n).any(|k| (*table)[k].lo == lo) {
            return;
        }
        if n < MEMFN_MAX as usize {
            (*table)[n].lo = lo;
            (*table)[n].hi = hi;
            count.store(n as i32 + 1, SeqCst);
        }
    }
}

/// Port of C `memfn_build` (src/dyldapi.c:1842): reads libsystem_platform's function starts and resolves the routines'
/// names.
fn memfn_build() {
    let cache = G_CACHE.load(Acquire);
    // SAFETY: the cache is set and mapped; load commands and linkedit are read where the image says they are.
    unsafe {
        let mh = cache_find_path(cache, c"/usr/lib/system/libsystem_platform.dylib".as_ptr());
        if mh == 0 {
            return;
        }
        let h = crate::mem::g2h(mh).cast::<MachHeader64>();
        if (*h).magic != MH_MAGIC_64 {
            return;
        }
        let slide = image_slide(mh);
        let (mut le_addr, mut le_fileoff, mut fs_off, mut fs_size) = (0u64, 0u64, 0u64, 0u64);
        let (mut text_lo, mut text_hi) = (0u64, 0u64);
        let mut lc = h.add(1).cast::<u8>().cast_const();
        for _ in 0..(*h).ncmds {
            let l = lc.cast::<LoadCommand>().read_unaligned();
            if l.cmd == LC_SEGMENT_64 {
                let sg = lc.cast::<SegmentCommand64>().read_unaligned();
                if sg.segname.starts_with(b"__TEXT\0") {
                    text_lo = sg.vmaddr.wrapping_add(slide);
                    text_hi = text_lo + sg.vmsize;
                } else if sg.segname.starts_with(b"__LINKEDIT\0") {
                    le_addr = sg.vmaddr.wrapping_add(slide);
                    le_fileoff = sg.fileoff;
                }
            } else if l.cmd == LC_FUNCTION_STARTS {
                let d = lc.cast::<LinkeditDataCommand>().read_unaligned();
                fs_off = u64::from(d.dataoff);
                fs_size = u64::from(d.datasize);
            }
            lc = lc.add(l.cmdsize as usize);
        }
        if text_hi == 0 || le_addr == 0 || fs_size == 0 || fs_off < le_fileoff {
            return;
        }
        G_MEMFN_TEXT_LO.store(text_lo, Relaxed);
        G_MEMFN_TEXT_HI.store(text_hi, Relaxed);
        let data = core::slice::from_raw_parts(
            crate::mem::g2h(le_addr + (fs_off - le_fileoff)).cast::<u8>(),
            fs_size as usize,
        );
        let starts = function_starts(data, text_lo).leak();
        G_MEMFN_STARTS.store(starts.as_mut_ptr(), Relaxed);
        G_MEMFN_NSTARTS.store(starts.len(), Relaxed);

        let sys = cache_find_path(cache, c"/usr/lib/libSystem.B.dylib".as_ptr());
        let names = leaf_names();
        for name in MEMFN_NAMES.iter().filter(|_| !starts.is_empty()) {
            let mut found = 0;
            let a = crate::cache::cache_resolve_from_image(
                cache,
                if sys != 0 { sys } else { mh },
                name.as_ptr(),
                &raw mut found,
            );
            if found == 0 || a < text_lo || a + 6 > text_hi {
                continue;
            }
            for &(leaf, routine, writes) in &names {
                let n = G_LEAF_ENTRIES.load(Relaxed);
                if leaf == *name && (n as u64) < LEAF_ENTRY_MAX {
                    (*G_LEAF_ENTRY.get())[n as usize] = GLeafEntryT {
                        entry: a,
                        routine: Some(routine),
                        writes,
                    };
                    G_LEAF_ENTRIES.store(n + 1, Relaxed);
                }
            }
            let code = crate::mem::g2h(a).cast::<u8>();
            if *code == 0xff && *code.add(1) == 0x25 {
                let rel = code.add(2).cast::<i32>().read_unaligned();
                let slots = G_MEMFN_SLOTS.load(Relaxed);
                if (slots as u64) < MEMFN_MAX {
                    (*G_MEMFN_SLOT.get())[slots as usize] = (a + 6).wrapping_add(rel as i64 as u64);
                    G_MEMFN_SLOTS.store(slots + 1, Relaxed);
                }
            } else {
                let (mut lo, mut hi) = (0, 0);
                if memfn_function(a, &raw mut lo, &raw mut hi) != 0 {
                    memfn_confirm_locked(lo, hi);
                }
            }
        }
    }
    ocerz_log!(
        "dyldapi: libsystem_platform has {} string and memory routines of its own and {} chosen through a pointer; both \
         kinds are translated with plain accesses\n",
        G_MEMFN_N.load(SeqCst),
        G_MEMFN_SLOTS.load(Relaxed)
    );
}

/// Port of C `memfn_ensure` (src/dyldapi.c:1927).
fn memfn_ensure() {
    if G_MEMFN_BUILT.load(SeqCst) != 0 {
        return;
    }
    memfn_locked(|| {
        if G_MEMFN_BUILT.load(SeqCst) == 0 {
            memfn_build();
            G_MEMFN_BUILT.store(1, SeqCst);
        }
    });
}

/// Port of C `ocerz_dyldapi_leaf_entry` (src/dyldapi.c:1939).
///
/// # Safety
///
/// `writes` null or writable.
pub unsafe fn dyldapi_leaf_entry(rip: u64, writes: *mut i32) -> *const c_void {
    if writes.is_null() || !memfn_text(rip) {
        return core::ptr::null();
    }
    // SAFETY: entries below the count are complete.
    unsafe {
        let n = G_LEAF_ENTRIES.load(Relaxed) as usize;
        let table = &*G_LEAF_ENTRY.get();
        let Some(e) = table[..n].iter().find(|e| e.entry == rip) else {
            return core::ptr::null();
        };
        *writes = e.writes;
        e.routine.map_or(core::ptr::null(), |f| f as *const c_void)
    }
}

/// Port of C `ocerz_dyldapi_memfn` (src/dyldapi.c:1954): whether `rip` is inside one of the string and memory routines.
pub fn dyldapi_memfn(rip: u64) -> i32 {
    if cached!(bool, getenv(c"OCERZ_NO_MEMFN_PLAIN").is_some()) || !memfn_text(rip) {
        return 0;
    }
    let n = G_MEMFN_N.load(SeqCst) as usize;
    // SAFETY: entries below the count are complete.
    let known = unsafe { (&*G_MEMFN.get())[..n].iter().any(|r| rip >= r.lo && rip < r.hi) };
    if known {
        return 1;
    }
    let (mut lo, mut hi) = (0, 0);
    // SAFETY: the out pointers are locals.
    if unsafe { memfn_function(rip, &raw mut lo, &raw mut hi) } == 0 {
        return 0;
    }
    for k in 0..G_MEMFN_SLOTS.load(Relaxed) as usize {
        // SAFETY: slots below the count are complete and hold readable guest addresses.
        let target = unsafe { crate::mem::ld((&*G_MEMFN_SLOT.get())[k], 8) };
        if target >= lo && target < hi {
            memfn_locked(|| memfn_confirm_locked(lo, hi));
            return 1;
        }
    }
    0
}

/// Port of C `ocerz_dyldapi_canonical_selector` (src/dyldapi.c:1983).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyldapi_canonical_selector(name: *const c_char) -> u64 {
    todo!("port ocerz_dyldapi_canonical_selector")
}

/// Port of C `objc_index_loaded` (src/dyldapi.c:1988).
fn objc_index_loaded(idx: u32) -> u64 {
    todo!("port objc_index_loaded")
}

/// Port of C `api_for_each_objc_class` (src/dyldapi.c:2000).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn api_for_each_objc_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port api_for_each_objc_class")
}

/// Port of C `api_for_each_objc_protocol` (src/dyldapi.c:2039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn api_for_each_objc_protocol(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port api_for_each_objc_protocol")
}

/// Port of C `in_cache` (src/dyldapi.c:2085).
fn in_cache(a: u64) -> i32 {
    todo!("port in_cache")
}

/// Port of C `load_in_plain_list` (src/dyldapi.c:2090).
fn load_in_plain_list(ml: u64) -> u64 {
    todo!("port load_in_plain_list")
}

/// Port of C `load_in_method_list` (src/dyldapi.c:2118).
fn load_in_method_list(raw: u64) -> u64 {
    todo!("port load_in_method_list")
}

/// Port of C `metaclass_load_imp` (src/dyldapi.c:2141).
fn metaclass_load_imp(cls: u64) -> u64 {
    todo!("port metaclass_load_imp")
}

/// Port of C `meth_list_has` (src/dyldapi.c:2154).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn meth_list_has(ml: u64, want: *const c_char) -> i32 {
    todo!("port meth_list_has")
}

/// Port of C `meth_list_print_substr` (src/dyldapi.c:2179).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn meth_list_print_substr(ml: u64, substr: *const c_char) {
    todo!("port meth_list_print_substr")
}

/// Port of C `ocerz_dyldapi_dump_method` (src/dyldapi.c:2203).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyldapi_dump_method(cls: u64, sel: *const c_char) {
    todo!("port ocerz_dyldapi_dump_method")
}

/// Port of C `ocerz_dyldapi_run_image_loads` (src/dyldapi.c:2254).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyldapi_run_image_loads(vm: *mut Vm, mh: u64, stack_top: u64) {
    todo!("port ocerz_dyldapi_run_image_loads")
}

/// Port of C `mh_copy_uuid` (src/dyldapi.c:2310).
fn mh_copy_uuid(mh: u64, out: u64) -> i32 {
    todo!("port mh_copy_uuid")
}

/// Port of C `ocerz_dyldapi_dispatch` (src/dyldapi.c:2330).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_dyldapi_dispatch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_dyldapi_dispatch")
}

/// C `LC_FUNCTION_STARTS`.
const LC_FUNCTION_STARTS: u32 = 0x26;

/// C `struct linkedit_data_command`.
#[repr(C)]
#[derive(Clone, Copy)]
struct LinkeditDataCommand {
    cmd: u32,
    cmdsize: u32,
    dataoff: u32,
    datasize: u32,
}

/// The routines of src/asm/leaf.s by the name libSystem exports, and whether they write.
fn leaf_names() -> [(&'static core::ffi::CStr, unsafe extern "C" fn(), i32); 10] {
    use crate::leaf::*;
    [
        (c"_strlen", ocerz_leaf_strlen, 0),
        (c"_strnlen", ocerz_leaf_strnlen, 0),
        (c"_strcmp", ocerz_leaf_strcmp, 0),
        (c"_strncmp", ocerz_leaf_strncmp, 0),
        (c"_memcmp", ocerz_leaf_memcmp, 0),
        (c"_strchr", ocerz_leaf_strchr, 0),
        (c"_memchr", ocerz_leaf_memchr, 0),
        (c"_memcpy", ocerz_leaf_memmove, 1),
        (c"_memmove", ocerz_leaf_memmove, 1),
        (c"_memset", ocerz_leaf_memset, 1),
    ]
}

/// The names of libsystem_platform's string and memory routines.
const MEMFN_NAMES: [&core::ffi::CStr; 21] = [
    c"_memmove",
    c"_memcpy",
    c"_memset",
    c"_bzero",
    c"___bzero",
    c"_memset_pattern4",
    c"_memset_pattern8",
    c"_memset_pattern16",
    c"_memccpy",
    c"_memchr",
    c"_memcmp",
    c"_strchr",
    c"_strcmp",
    c"_strncmp",
    c"_strcpy",
    c"_strlcpy",
    c"_strlcat",
    c"_strlen",
    c"_strncpy",
    c"_strnlen",
    c"_strstr",
];

/// The function starts of LC_FUNCTION_STARTS data `p`, ULEB128 deltas from `at`.
fn function_starts(p: &[u8], mut at: u64) -> Vec<u64> {
    let mut starts = Vec::with_capacity(4096);
    let mut bytes = p.iter().copied().peekable();
    while bytes.peek().is_some_and(|&b| b != 0) {
        let mut delta = 0u64;
        let mut shift = 0;
        for byte in bytes.by_ref() {
            delta |= u64::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 || shift > 63 {
                break;
            }
        }
        at = at.wrapping_add(delta);
        starts.push(at);
    }
    starts
}

/// Runs `f` under `G_MEMFN_LOCK`.
fn memfn_locked(f: impl FnOnce()) {
    // SAFETY: the lock is a static initialised mutex.
    unsafe { libc::pthread_mutex_lock(G_MEMFN_LOCK.get()) };
    f();
    // SAFETY: held by this thread.
    unsafe { libc::pthread_mutex_unlock(G_MEMFN_LOCK.get()) };
}

/// Whether `rip` is in libsystem_platform's text, the tables built.
fn memfn_text(rip: u64) -> bool {
    if G_CACHE.load(Acquire).is_null() {
        return false;
    }
    memfn_ensure();
    rip >= G_MEMFN_TEXT_LO.load(Relaxed) && rip < G_MEMFN_TEXT_HI.load(Relaxed)
}
