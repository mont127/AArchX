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
use crate::cpu::{Cpu, RAX, RBP, RCX, RDI, RDX, RSI, RSP};
use crate::macho::{LC_SEGMENT_64, LoadCommand, MH_MAGIC_64, MachHeader64, SegmentCommand64};
use crate::types::{ENOMEM, EUNSUP, Hx, OK};
use crate::util::{cbuf, cstr_bytes, getenv};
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
/// `tag` a C string.
unsafe fn methdump_diag(tag: *const c_char) {
    let Some(spec) = getenv(c"OCERZ_METHDUMP") else { return };
    let spec = &spec.to_bytes()[..spec.to_bytes().len().min(255)];
    let Some(colon) = spec.iter().position(|&c| c == b':') else {
        return;
    };
    let cls = std::str::from_utf8(&spec[..colon]).ok().map(str::trim).unwrap_or("");
    let cls = cls.strip_prefix("0x").unwrap_or(cls);
    let cls = u64::from_str_radix(cls, 16).unwrap_or(0);
    let Ok(sel) = std::ffi::CString::new(&spec[colon + 1..]) else {
        return;
    };
    // SAFETY: per the contract.
    unsafe {
        diag!("ocerz: === METHDUMP @{} ===\n", crate::util::cs(tag));
        dyldapi_dump_method(cls, sel.as_ptr());
    }
}

/// Port of C `parse_build_version` (src/dyldapi.c:186).
///
/// # Safety
///
/// The out pointers writable.
unsafe fn parse_build_version(mh: u64, plat: *mut u32, minos: *mut u32, sdk: *mut u32) {
    // SAFETY: per the contract.
    unsafe {
        *plat = 0;
        *minos = 0;
        *sdk = 0;
        let Some(h) = header(mh) else { return };
        for (l, lc) in commands(h) {
            if l.cmd == crate::macho::LC_BUILD_VERSION {
                *plat = r32(lc.add(8));
                *minos = r32(lc.add(12));
                *sdk = r32(lc.add(16));
                return;
            }
            if l.cmd == LC_VERSION_MIN_MACOSX {
                *plat = 1;
                *minos = r32(lc.add(8));
                *sdk = r32(lc.add(12));
                return;
            }
        }
    }
}

/// Port of C `build_version_at_least` (src/dyldapi.c:213).
fn build_version_at_least(plat: u32, have: u32, q: u64) -> u64 {
    let (qplat, qver) = (q as u32, (q >> 32) as u32);
    if qplat == u32::MAX {
        return 1;
    }
    u64::from(qplat == plat && have >= qver)
}

/// Port of C `dylib_name_matches` (src/dyldapi.c:224).
///
/// # Safety
///
/// Both C strings.
unsafe fn dylib_name_matches(install_name: *const c_char, library_name: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let (install, name) = unsafe { (cstr_bytes(install_name), cstr_bytes(library_name)) };
    let leaf = install.rsplit(|&c| c == b'/').next().unwrap_or(install);
    if leaf == name {
        return 1;
    }
    if leaf.len() < name.len() + 9
        || !leaf.starts_with(b"lib")
        || !leaf.ends_with(b".dylib")
        || !leaf[3..].starts_with(name)
    {
        return 0;
    }
    i32::from(leaf[name.len() + 3] == b'.')
}

/// Port of C `link_time_library_version` (src/dyldapi.c:240).
///
/// # Safety
///
/// `library_name` null or a C string.
unsafe fn link_time_library_version(library_name: *const c_char) -> i32 {
    let main = crate::dyld::MAIN_MH.load(Relaxed);
    if library_name.is_null() || main == 0 {
        return -1;
    }
    // SAFETY: per the contract.
    unsafe {
        header(main)
            .and_then(|h| library_version(h, links_library, library_name, true))
            .unwrap_or(-1)
    }
}

/// Port of C `runtime_library_version` (src/dyldapi.c:277).
///
/// # Safety
///
/// `library_name` null or a C string.
unsafe fn runtime_library_version(library_name: *const c_char) -> i32 {
    if library_name.is_null() {
        return -1;
    }
    for &mh in closure() {
        // SAFETY: the closure holds mapped images.
        unsafe {
            let found =
                header(mh).and_then(|h| library_version(h, |c| c == crate::macho::LC_ID_DYLIB, library_name, false));
            if let Some(v) = found {
                return v;
            }
        }
    }
    -1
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
/// `path` null or a C string.
pub unsafe fn dyldapi_register_image(mh: u64, path: *const c_char) {
    // SAFETY: per the contract.
    let path = unsafe { cstr_bytes(path) };
    if getenv(c"OCERZ_IMGLOG").is_some() {
        let shown = if path.is_empty() {
            "<NULL>".into()
        } else {
            String::from_utf8_lossy(path)
        };
        diag!("ocerz: IMGREG mh={} path={shown}\n", Hx(mh));
    }
    let mut gpath = 0;
    if !path.is_empty() {
        gpath = crate::mem::ocerz_map_anywhere(path.len() as u64 + 1, libc::PROT_READ | libc::PROT_WRITE);
        if gpath != 0 {
            // SAFETY: a fresh mapping of that length plus the NUL, already zero.
            unsafe { core::ptr::copy_nonoverlapping(path.as_ptr(), crate::mem::g2h(gpath).cast(), path.len()) };
        }
    }
    let n = G_DISK_N.load(Acquire) as usize;
    // SAFETY: images are registered on the loading thread.
    unsafe {
        let (mhs, paths) = (&mut *G_DISK_MH.get(), &mut *G_DISK_PATH.get());
        if mhs[..n].contains(&mh) {
            return;
        }
        if n < mhs.len() {
            mhs[n] = mh;
            paths[n] = gpath;
            G_DISK_N.store(n as i32 + 1, Release);
        }
    }
    closure_add(mh);
}

/// Port of C `disk_gpath_for_mh` (src/dyldapi.c:340).
fn disk_gpath_for_mh(mh: u64) -> u64 {
    let n = G_DISK_N.load(Acquire) as usize;
    // SAFETY: the first `n` entries are written.
    let (mhs, paths) = unsafe { (&*G_DISK_MH.get(), &*G_DISK_PATH.get()) };
    mhs[..n].iter().position(|&m| m == mh).map_or(0, |i| paths[i])
}

/// Port of C `disk_path_for_mh` (src/dyldapi.c:348).
///
/// # Safety
///
/// None.
unsafe fn disk_path_for_mh(mh: u64) -> *const c_char {
    let g = disk_gpath_for_mh(mh);
    if g != 0 { c_at(g) } else { core::ptr::null() }
}

/// Port of C `find_section_sz` (src/dyldapi.c:354).
///
/// # Safety
///
/// `mh` 0 or mapped, `sect` a C string, `size_out` null or writable.
unsafe fn find_section_sz(mh: u64, sect: *const c_char, size_out: *mut u64) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let Some(h) = header(mh) else { return 0 };
        let want = cstr_bytes(sect);
        let slide = image_slide(mh);
        for (l, lc) in commands(h) {
            if l.cmd != LC_SEGMENT_64 {
                continue;
            }
            for j in 0..segment(lc).nsects as usize {
                let sc = lc.add(size_of::<SegmentCommand64>() + j * size_of::<crate::macho::Section64>());
                let name = core::slice::from_raw_parts(sc, 16);
                let end = name.iter().position(|&c| c == 0).unwrap_or(16);
                if &name[..end] == want {
                    if !size_out.is_null() {
                        *size_out = r64(sc.add(40));
                    }
                    return r64(sc.add(32)).wrapping_add(slide);
                }
            }
        }
    }
    0
}

/// Port of C `find_section_any` (src/dyldapi.c:390).
///
/// # Safety
///
/// As [`find_section_sz`].
unsafe fn find_section_any(mh: u64, sect: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe { find_section_sz(mh, sect, core::ptr::null_mut()) }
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
/// `path` null or a C string, `cache_path` null or writable.
unsafe fn cache_find_canonical(path: *const c_char, cache_path: *mut *const c_char) -> u64 {
    let cache = G_CACHE.load(Acquire);
    if cache.is_null() || path.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let mh = cache_find_path_ex(cache, path, cache_path);
        if mh != 0 {
            return mh;
        }
        let mut canon = [0 as c_char; 1024];
        if crate::dyld::canon_dylib_path(path, canon.as_mut_ptr(), canon.len()) == 0 || cbuf(&canon) == cstr_bytes(path)
        {
            return 0;
        }
        cache_find_path_ex(cache, canon.as_ptr(), cache_path)
    }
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
/// Both point to a `PcRange`.
unsafe fn pcrange_cmp(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (x, y) = unsafe { ((*a.cast::<PcRange>()).lo, (*b.cast::<PcRange>()).lo) };
    x.cmp(&y) as i32
}

/// Port of C `pcidx_add_image` (src/dyldapi.c:480): the image's mapped segments, onto the malloc'd array `r`.
///
/// # Safety
///
/// `r`, `cap` describe a malloc'd array holding `n` entries.
unsafe fn pcidx_add_image(r: *mut *mut PcRange, mut n: usize, cap: *mut usize, mh: u64) -> usize {
    // SAFETY: per the contract.
    unsafe {
        let Some(h) = header(mh) else { return n };
        let slide = image_slide(mh);
        for (l, lc) in commands(h) {
            if l.cmd != LC_SEGMENT_64 {
                continue;
            }
            let sg = segment(lc);
            if sg.vmsize == 0 || (sg.initprot == 0 && sg.maxprot == 0) {
                continue;
            }
            if n == *cap {
                *cap = if *cap != 0 { *cap * 2 } else { 16384 };
                let nr = libc::realloc((*r).cast(), *cap * size_of::<PcRange>()).cast::<PcRange>();
                if nr.is_null() {
                    return n;
                }
                *r = nr;
            }
            let lo = sg.vmaddr.wrapping_add(slide);
            (*r).add(n).write(PcRange {
                lo,
                hi: lo.wrapping_add(sg.vmsize),
                mh,
            });
            n += 1;
        }
    }
    n
}

/// Port of C `pcidx_finish` (src/dyldapi.c:509).
///
/// # Safety
///
/// `ni` writable, `r` holds `n` entries and is given to it.
unsafe fn pcidx_finish(ni: *mut PcIndex, r: *mut PcRange, n: usize) {
    // SAFETY: per the contract.
    unsafe {
        let mut maxhi: *mut u64 = core::ptr::null_mut();
        if n != 0 {
            core::slice::from_raw_parts_mut(r, n).sort_unstable_by_key(|e| e.lo);
            maxhi = libc::malloc(n * size_of::<u64>()).cast();
        }
        if !maxhi.is_null() {
            let mut top = 0;
            for i in 0..n {
                top = (*r.add(i)).hi.max(top);
                maxhi.add(i).write(top);
            }
        }
        (*ni).maxhi = maxhi;
        (*ni).r = r;
        (*ni).n = if !maxhi.is_null() { n } else { 0 };
    }
}

/// C `static PcIndex * g_pcidx_cache` (src/dyldapi.c:529).
static G_PCIDX_CACHE: core::sync::atomic::AtomicPtr<PcIndex> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `pcidx_cache` (src/dyldapi.c:529): the index of every image of the shared cache, made once.
///
/// Two indexes: every image of the shared cache, made once (they never move), and the closure's images outside the
/// cache (the program, its disk dylibs and bundles), made again whenever the closure grows.  It was one index of both,
/// made again for every growth, ~3500 images' load commands and a sort each time: 5.5 ms of a 28 ms sqlite3 launch.
/// The closure's cache images are in the first already, so the answers are the same.
///
/// # Safety
///
/// `G_CACHE` null or valid.
unsafe fn pcidx_cache() -> *const PcIndex {
    let cur = G_PCIDX_CACHE.load(Acquire);
    let cache = G_CACHE.load(Acquire);
    if !cur.is_null() || cache.is_null() {
        return cur;
    }
    // SAFETY: built once under the lock, then only read.
    unsafe {
        libc::pthread_mutex_lock(G_PCIDX_LOCK.get());
        let mut cur = G_PCIDX_CACHE.load(Acquire);
        if cur.is_null() {
            cur = libc::calloc(1, size_of::<PcIndex>()).cast();
            if !cur.is_null() {
                let (mut n, mut cap) = (0, 0);
                let mut r = core::ptr::null_mut();
                for i in 0..(*cache).images_cnt {
                    let mh = crate::cache::cache_image_addr(cache, i, core::ptr::null_mut());
                    n = pcidx_add_image(&raw mut r, n, &raw mut cap, mh);
                }
                pcidx_finish(cur, r, n);
                G_PCIDX_CACHE.store(cur, Release);
            }
        }
        libc::pthread_mutex_unlock(G_PCIDX_LOCK.get());
        cur
    }
}

/// Port of C `pcidx_current` (src/dyldapi.c:549): the index of the closure's images outside the cache.
///
/// # Safety
///
/// `G_CACHE` null or valid.
unsafe fn pcidx_current() -> *const PcIndex {
    let stale = |cur: *mut PcIndex| {
        // SAFETY: published indexes are never freed or changed.
        cur.is_null()
            || unsafe {
                (*cur).closure_n != G_CLOSURE_N.load(Acquire) || (*cur).closure_mh != G_CLOSURE_MH.load(Acquire)
            }
    };
    let cur = G_PCIDX.load(Acquire);
    if !stale(cur) {
        return cur;
    }
    // SAFETY: built under the lock.
    unsafe {
        libc::pthread_mutex_lock(G_PCIDX_LOCK.get());
        let mut cur = G_PCIDX.load(Acquire);
        if stale(cur) {
            let ni = libc::calloc(1, size_of::<PcIndex>()).cast::<PcIndex>();
            if !ni.is_null() {
                let (mut n, mut cap) = (0, 0);
                let mut r = core::ptr::null_mut();
                (*ni).closure_n = G_CLOSURE_N.load(Acquire);
                (*ni).closure_mh = G_CLOSURE_MH.load(Acquire);
                for &mh in closure() {
                    if G_CACHE.load(Acquire).is_null() || in_cache(mh) == 0 {
                        n = pcidx_add_image(&raw mut r, n, &raw mut cap, mh);
                    }
                }
                pcidx_finish(ni, r, n);
                G_PCIDX.store(ni, Release);
                cur = ni;
            }
        }
        libc::pthread_mutex_unlock(G_PCIDX_LOCK.get());
        cur
    }
}

/// Port of C `pcidx_find` (src/dyldapi.c:571).
///
/// # Safety
///
/// `ix` null or a finished index.
unsafe fn pcidx_find(ix: *const PcIndex, pc: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        if ix.is_null() || (*ix).n == 0 {
            return 0;
        }
        let r = core::slice::from_raw_parts((*ix).r, (*ix).n);
        let maxhi = core::slice::from_raw_parts((*ix).maxhi, (*ix).n);
        let mut k = r.partition_point(|e| e.lo <= pc);
        while k > 0 && maxhi[k - 1] > pc {
            if pc < r[k - 1].hi {
                return r[k - 1].mh;
            }
            k -= 1;
        }
    }
    0
}

/// Port of C `image_for_pc` (src/dyldapi.c:590).
fn image_for_pc(pc: u64) -> u64 {
    // SAFETY: published indexes.
    unsafe {
        let mh = pcidx_find(pcidx_current(), pc);
        if mh != 0 { mh } else { pcidx_find(pcidx_cache(), pc) }
    }
}

/// Port of C `image_nearest_symbol` (src/dyldapi.c:596): the symbol of the image at `mh` at or below `addr`.
///
/// # Safety
///
/// `mh` 0 or mapped; the outs writable.
unsafe fn image_nearest_symbol(mh: u64, addr: u64, sname_out: *mut u64, saddr_out: *mut u64) {
    const N_STAB: u8 = 0xe0;
    const N_TYPE: u8 = 0x0e;
    const N_SECT: u8 = 0x0e;
    // SAFETY: per the contract.
    unsafe {
        *sname_out = 0;
        *saddr_out = 0;
        let Some(h) = header(mh) else { return };
        let slide = image_slide(mh);
        let (mut symoff, mut nsyms, mut stroff, mut strsize) = (0u64, 0u64, 0u64, 0u64);
        let mut le = None;
        let mut have_sym = false;
        for (l, lc) in commands(h) {
            if l.cmd == crate::macho::LC_SYMTAB {
                symoff = r32(lc.add(8)).into();
                nsyms = r32(lc.add(12)).into();
                stroff = r32(lc.add(16)).into();
                strsize = r32(lc.add(20)).into();
                have_sym = true;
            } else if l.cmd == LC_SEGMENT_64 {
                let s = segment(lc);
                if s.segname.starts_with(b"__LINKEDIT\0") {
                    le = Some((s.vmaddr, s.fileoff, s.filesize));
                }
            }
        }
        let Some((vmaddr, fileoff, filesize)) = le else { return };
        if !have_sym
            || nsyms == 0
            || symoff < fileoff
            || stroff < fileoff
            || symoff + nsyms * 16 > fileoff + filesize
            || stroff + strsize > fileoff + filesize
        {
            return;
        }
        let symtab = vmaddr.wrapping_add(slide) + (symoff - fileoff);
        let strtab = vmaddr.wrapping_add(slide) + (stroff - fileoff);
        let mut best: Option<(u64, u64)> = None;
        for i in 0..nsyms {
            let n = at(symtab + i * 16);
            let strx = u64::from(r32(n));
            let kind = *n.add(4);
            if kind & N_STAB != 0 || kind & N_TYPE != N_SECT || strx == 0 || strx >= strsize {
                continue;
            }
            let val = r64(n.add(8)).wrapping_add(slide);
            if val <= addr && best.is_none_or(|(v, _)| val > v) {
                best = Some((val, strx));
            }
        }
        let Some((val, strx)) = best else { return };
        let mut namep = strtab + strx;
        if *at(namep) == b'_' {
            namep += 1;
        }
        *saddr_out = val;
        *sname_out = namep;
    }
}

/// Port of C `cache_path_for_mh` (src/dyldapi.c:654).
///
/// # Safety
///
/// `cache` valid.
unsafe fn cache_path_for_mh(cache: *mut Cache, mh: u64) -> *const c_char {
    // SAFETY: per the contract.
    unsafe {
        let dp = disk_path_for_mh(mh);
        if !dp.is_null() {
            dp
        } else {
            crate::cache::cache_path_of_mh(cache, mh)
        }
    }
}

/// Port of C `set_add` (src/dyldapi.c:662): appends the image at `mh` to `out` unless `seen` has it.
///
/// # Safety
///
/// `out` holds `cap` entries, `seen` `mask + 1`, both or null.
unsafe fn set_add(out: *mut u64, mut n: i32, cap: i32, seen: *mut u64, mask: u32, mh: u64) -> i32 {
    if mh == 0 || out.is_null() || seen.is_null() {
        return n;
    }
    // SAFETY: per the contract.
    unsafe {
        if header(mh).is_none() {
            return n;
        }
        let mut i = set_slot(mh, mask);
        while *seen.add(i as usize) != 0 {
            if *seen.add(i as usize) == mh {
                return n;
            }
            i = (i + 1) & mask;
        }
        if n >= cap {
            return n;
        }
        *seen.add(i as usize) = mh;
        *out.add(n as usize) = mh;
        n += 1;
    }
    n
}

/// Port of C `set_has` (src/dyldapi.c:683).
///
/// # Safety
///
/// `seen` null or `mask + 1` entries.
unsafe fn set_has(seen: *const u64, mask: u32, mh: u64) -> i32 {
    if mh == 0 || seen.is_null() {
        return 0;
    }
    let mut i = set_slot(mh, mask);
    // SAFETY: per the contract.
    unsafe {
        while *seen.add(i as usize) != 0 {
            if *seen.add(i as usize) == mh {
                return 1;
            }
            i = (i + 1) & mask;
        }
    }
    0
}

/// Port of C `closure_add` (src/dyldapi.c:694).
fn closure_add(mh: u64) {
    // SAFETY: the closure's arrays, sized by dyldapi_setup, or null.
    let n = unsafe {
        set_add(
            G_CLOSURE_MH.load(Acquire),
            G_CLOSURE_N.load(Acquire),
            G_CLOSURE_CAP.load(Relaxed),
            G_CLOSURE_HASH.load(Acquire),
            G_CLOSURE_HASH_MASK.load(Relaxed),
            mh,
        )
    };
    G_CLOSURE_N.store(n, Release);
}

/// Port of C `ocerz_dylib_dep_delayed` (src/dyldapi.c:712).
///
/// A dependency marked delayed-init (DYLIB_USE_DELAYED_INIT, macOS 15) is no part of the launch.  dyld maps and binds
/// it, which for a cache image is free, but keeps it off the image list, runs none of its initializers and does not
/// tell libobjc about it, unless an ordinary link reaches it as well.  A client that needs it dlopens it first, which
/// follows only the ordinary links from there (dyld-1378, RuntimeState::recursiveMarkNonDelayed).  A re-export is never
/// delayed.  Under Rosetta, a program that links only CoreFoundation has 346 images; ocerz followed the delayed links
/// too and loaded and initialized 505, CoreGraphics' delayed link to TextRecognition bringing CoreML and Vision with it,
/// which took 120 ms of every launch.  OCERZ_NO_DELAY_INIT=1 follows them again.
///
/// # Safety
///
/// `lc` a load command.
pub unsafe fn dylib_dep_delayed(lc: *const u8) -> i32 {
    if env_set!(c"OCERZ_NO_DELAY_INIT") {
        return 0;
    }
    // SAFETY: per the contract; a `struct dylib_use_command` is 28 bytes, checked before it is read.
    unsafe {
        let (cmd, size) = (r32(lc), r32(lc.add(4)));
        if (cmd != crate::macho::LC_LOAD_DYLIB && cmd != crate::macho::LC_LOAD_WEAK_DYLIB) || size < 28 {
            return 0;
        }
        if r32(lc.add(8)) != 28 || r32(lc.add(12)) != DYLIB_USE_MARKER {
            return 0;
        }
        let flags = r32(lc.add(24));
        i32::from(flags & DYLIB_USE_DELAYED_INIT != 0 && flags & DYLIB_USE_REEXPORT == 0)
    }
}

/// Port of C `image_closure_walk` (src/dyldapi.c:728): appends `root` and everything it links, the array being the work
/// list.
///
/// # Safety
///
/// As [`set_add`], `cache` valid.
unsafe fn image_closure_walk(
    cache: *mut Cache,
    root: u64,
    out: *mut u64,
    n: i32,
    cap: i32,
    seen: *mut u64,
    mask: u32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let start = n;
        let mut n = set_add(out, n, cap, seen, mask, root);
        let mut i = start;
        while i < n {
            let Some(h) = header(*out.add(i as usize)) else { break };
            for (l, lc) in commands(h) {
                if links_library(l.cmd) && dylib_dep_delayed(lc) == 0 {
                    let noff = r32(lc.add(8));
                    if noff < l.cmdsize {
                        let dep = cache_find_path(cache, lc.add(noff as usize).cast());
                        n = set_add(out, n, cap, seen, mask, dep);
                    }
                }
            }
            i += 1;
        }
        n
    }
}

/// Port of C `compute_closure` (src/dyldapi.c:753).
///
/// # Safety
///
/// As [`closure_walk`].
unsafe fn compute_closure(cache: *mut Cache, main_mh: u64) {
    G_CLOSURE_N.store(0, Release);
    let hash = G_CLOSURE_HASH.load(Acquire);
    // SAFETY: per the contract.
    unsafe {
        if !hash.is_null() {
            core::ptr::write_bytes(hash, 0, G_CLOSURE_HASH_MASK.load(Relaxed) as usize + 1);
        }
        closure_walk(cache, main_mh);
        let n = G_DISK_N.load(Acquire) as usize;
        for i in 0..n {
            closure_add((*G_DISK_MH.get())[i]);
        }
    }
}

/// Port of C `ocerz_dyldapi_cache_image_loaded` (src/dyldapi.c:764).
pub fn dyldapi_cache_image_loaded(mh: u64) -> i32 {
    if G_CLOSURE_MH.load(Acquire).is_null() {
        return 1;
    }
    // SAFETY: the closure's set.
    unsafe { set_has(G_CLOSURE_HASH.load(Acquire), G_CLOSURE_HASH_MASK.load(Relaxed), mh) }
}

/// Port of C `ocerz_dyldapi_loaded_images` (src/dyldapi.c:773).
///
/// The images the guest has loaded, in load order: the main image's closure breadth first, the disk images, then what
/// dlopen added.  The array never moves, and grows only at its end.
///
/// # Safety
///
/// `mh` writable.
pub unsafe fn dyldapi_loaded_images(mh: *mut *const u64) -> i32 {
    let p = G_CLOSURE_MH.load(Acquire);
    // SAFETY: per the contract.
    unsafe { *mh = p };
    if p.is_null() { 0 } else { G_CLOSURE_N.load(Acquire) }
}

/// Port of C `ocerz_dyldapi_register_cache_image` (src/dyldapi.c:779).
pub fn dyldapi_register_cache_image(mh: u64) {
    let cache = G_CACHE.load(Acquire);
    if mh == 0 || cache.is_null() || G_CLOSURE_MH.load(Acquire).is_null() {
        return;
    }
    // SAFETY: the cache and the closure arrays are set up.
    unsafe {
        if set_has(G_CLOSURE_HASH.load(Acquire), G_CLOSURE_HASH_MASK.load(Relaxed), mh) != 0 {
            return;
        }
        closure_walk(cache, mh);
    }
    if getenv(c"OCERZ_IMGLOG").is_some() {
        diag!(
            "ocerz: IMGREG cache mh={} closure now {}\n",
            Hx(mh),
            G_CLOSURE_N.load(Acquire)
        );
    }
}

/// Port of C `lazy_load_path` (src/dyldapi.c:791).
///
/// # Safety
///
/// `mh` 0 or mapped, `weak` null or writable.
unsafe fn lazy_load_path(mh: u64, flag: u64, weak: *mut i32) -> *const c_char {
    let none = core::ptr::null();
    // SAFETY: per the contract; offsets are checked against the record and __LINKEDIT.
    unsafe {
        let Some(h) = header(mh) else { return none };
        if flag == 0 {
            return none;
        }
        let slide = image_slide(mh);
        let (mut le_addr, mut le_fileoff, mut le_size) = (0, 0, 0);
        for (l, lc) in commands(h) {
            if l.cmd == LC_SEGMENT_64 {
                let s = segment(lc);
                if s.segname.starts_with(b"__LINKEDIT\0") {
                    le_addr = s.vmaddr.wrapping_add(slide);
                    le_fileoff = s.fileoff;
                    le_size = s.filesize;
                }
            }
        }
        if le_addr == 0 {
            return none;
        }
        for (l, lc) in commands(h) {
            if l.cmd != LC_LAZY_LOAD_DYLIB_INFO || l.cmdsize < 16 {
                continue;
            }
            let dataoff = u64::from(r32(lc.add(8)));
            let datasize = u64::from(r32(lc.add(12)));
            if dataoff < le_fileoff
                || dataoff - le_fileoff > le_size
                || datasize < 24
                || datasize > le_size - (dataoff - le_fileoff)
            {
                continue;
            }
            let info = at(le_addr + dataoff - le_fileoff);
            let pathoff = u64::from(r32(info));
            let flagoff = u64::from(r32(info.add(4)));
            let flags = info.add(8).cast::<u16>().read_unaligned();
            let ptrfmt = info.add(10).cast::<u16>().read_unaligned();
            let (chainoff, symcount) = (r32(info.add(12)), r32(info.add(16)));
            if mh + flagoff != flag || pathoff >= datasize {
                continue;
            }
            let path = core::slice::from_raw_parts(info.add(pathoff as usize), (datasize - pathoff) as usize);
            if !path.contains(&0) {
                continue;
            }
            let path = path.as_ptr().cast::<c_char>();
            if getenv(c"OCERZ_LAZYLOADLOG").is_some() {
                diag!(
                    "ocerz: LAZYLOAD path={} flag={} fmt={ptrfmt} chain={chainoff:#x} symbols={symcount}\n",
                    crate::util::cs(path),
                    Hx(flag)
                );
            }
            if !weak.is_null() {
                *weak = i32::from(flags & 1);
            }
            return path;
        }
    }
    none
}

/// Port of C `api_lazy_load` (src/dyldapi.c:841).
///
/// # Safety
///
/// `vm`, `cpu` valid; on a guest thread.
unsafe fn api_lazy_load(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let flag = (*cpu).gpr[RSI as usize];
        let mh = (*cpu).gpr[RDX as usize];
        let mut weak = 0;
        let path = lazy_load_path(mh, flag, &raw mut weak);
        if path.is_null() {
            ocerz_log!(
                "dyldapi: lazy_load flag={} mh={} has no matching metadata\n",
                Hx(flag),
                Hx(mh)
            );
            api_return(cpu, 0);
            return STEP_OK;
        }
        if crate::mem::ld(flag, 4) == 0 {
            let handle = slot_dlopen(vm, cpu, path, 0x100, None);
            if (*vm).exited != 0 {
                return STEP_OK;
            }
            if handle != 0 {
                crate::mem::ocerz_st(flag, 4, 1);
            } else if weak == 0 {
                ocerz_log!("dyldapi: lazy_load failed for {}\n", crate::util::cs(path));
            }
        }
        api_return(cpu, 0);
    }
    STEP_OK
}

/// Port of C `ocerz_dyldapi_setup` (src/dyldapi.c:867).
///
/// # Safety
///
/// `cache` the mapped shared cache, which outlives the process.
pub unsafe fn dyldapi_setup(cache: *mut Cache) -> i32 {
    use crate::mem::{ocerz_map_anywhere, ocerz_st};
    const RW: i32 = libc::PROT_READ | libc::PROT_WRITE;
    // SAFETY: per the contract; the addresses read are inside the cache.
    unsafe {
        let fn_ = crate::cache::cache_resolve(cache, c"_dyld_get_active_platform".as_ptr());
        if fn_ == 0 {
            return EUNSUP;
        }
        // push rbp; mov rbp, rsp; mov rdi, [rip + disp]
        let p = core::slice::from_raw_parts(at(fn_), 11);
        if p[..7] != [0x55, 0x48, 0x89, 0xe5, 0x48, 0x8b, 0x3d] {
            return EUNSUP;
        }
        let disp = i32::from_le_bytes([p[7], p[8], p[9], p[10]]);
        let apis = (fn_ + 11).wrapping_add(i64::from(disp) as u64);
        G_APIS_GLOBAL.store(apis, Relaxed);

        let vtable = ocerz_map_anywhere(DYLDAPI_VTABLE_SIZE, RW);
        let obj = ocerz_map_anywhere(0x400, RW);
        if vtable == 0 || obj == 0 {
            return ENOMEM;
        }
        for off in (0..DYLDAPI_VTABLE_SIZE).step_by(8) {
            ocerz_st(vtable + off, 8, DYLDAPI_LO + off);
        }
        ocerz_st(obj, 8, vtable);
        ocerz_st(apis, 8, obj);

        G_CACHE.store(cache, Release);
        let base = (*cache).base;
        G_CACHE_START.store(base, Relaxed);
        G_CACHE_SIZE.store(0x400_0000_0000, Relaxed);

        let cap = (*cache).images_cnt as usize + DYLDAPI_DISK_MAX as usize;
        let hsz = (cap * 2).next_power_of_two();
        let words = |n: usize| libc::calloc(n, size_of::<u64>()).cast::<u64>();
        let (mhs, hash, mapped, mapped_hash, cdone) = (words(cap), words(hsz), words(cap), words(hsz), words(hsz));
        if mhs.is_null() || hash.is_null() || mapped.is_null() || mapped_hash.is_null() || cdone.is_null() {
            return ENOMEM;
        }
        G_CLOSURE_CAP.store(cap as i32, Relaxed);
        G_CLOSURE_HASH_MASK.store(hsz as u32 - 1, Relaxed);
        G_CLOSURE_MH.store(mhs, Release);
        G_CLOSURE_HASH.store(hash, Release);
        G_OBJC_DLOPEN_MAPPED.store(mapped, Release);
        G_OBJC_MAPPED_HASH.store(mapped_hash, Release);
        G_OBJC_CDONE_HASH.store(cdone, Release);

        compute_closure(cache, crate::dyld::MAIN_MH.load(Relaxed));
        ocerz_log!(
            "dyldapi: closure {} image(s) of {} in the cache\n",
            G_CLOSURE_N.load(Relaxed),
            (*cache).images_cnt
        );

        let mut objc_mh = 0;
        for i in 0..(*cache).images_cnt {
            let mut path = core::ptr::null();
            let mh = crate::cache::cache_image_addr(cache, i, &raw mut path);
            if mh != 0 && !path.is_null() && cstr_bytes(path) == b"/usr/lib/libobjc.A.dylib" {
                objc_mh = mh;
                break;
            }
        }
        let opt = if objc_mh != 0 {
            find_section_any(objc_mh, c"__objc_opt_ro".as_ptr())
        } else {
            0
        };
        if opt != 0 {
            let rel32 = |o: u64| {
                let v = r32(at(opt + o)) as i32;
                if v != 0 {
                    opt.wrapping_add(i64::from(v) as u64)
                } else {
                    0
                }
            };
            G_SELOPT.store(rel32(0x08), Relaxed);
            G_HEADEROPT_RO.store(rel32(0x0c), Relaxed);
            G_HEADEROPT_RW.store(rel32(0x18), Relaxed);
            G_CLSOPT.store(rel32(0x20), Relaxed);
            G_PROTOOPT.store(rel32(0x24), Relaxed);
            let sel_off = r64(at(opt + 0x28));
            G_SEL_POOL.store(if sel_off != 0 { opt.wrapping_add(sel_off) } else { 0 }, Relaxed);
        }
        let sel_pool = G_SEL_POOL.load(Relaxed);
        if G_SELOPT.load(Relaxed) == 0 && sel_pool != 0 {
            let hd = at(base);
            let mapping_off = u64::from(r32(hd.add(0x10)));
            let (mut opts_off, mut opts_size) = (0, 0);
            if mapping_off >= CACHE_HDR_OBJC_OPTS + 16 {
                opts_off = r64(hd.add(CACHE_HDR_OBJC_OPTS as usize));
                opts_size = r64(hd.add(CACHE_HDR_OBJC_OPTS as usize + 8));
            }
            if opts_off != 0 && opts_size >= OBJC_OPTS_SEL_BASE + 8 {
                let ob = hd.add(opts_off as usize);
                let table_off = r64(ob.add(OBJC_OPTS_SEL_TABLE as usize));
                let sel_base = r64(ob.add(OBJC_OPTS_SEL_BASE as usize));
                if table_off != 0 && base + sel_base == sel_pool {
                    G_SELOPT.store(base + table_off, Relaxed);
                }
            }
            ocerz_log!(
                "dyldapi: selector table {} the cache header's objc optimizations\n",
                if G_SELOPT.load(Relaxed) != 0 {
                    "taken from"
                } else {
                    "not found in"
                }
            );
        }

        let (mut plat, mut minos, mut sdk) = (0, 0, 0);
        parse_build_version(
            crate::dyld::MAIN_MH.load(Relaxed),
            &raw mut plat,
            &raw mut minos,
            &raw mut sdk,
        );
        G_MAIN_BV_PLATFORM.store(plat, Relaxed);
        G_MAIN_BV_MINOS.store(minos, Relaxed);
        G_MAIN_BV_SDK.store(sdk, Relaxed);
        dyldapi_fast_slots(vtable);

        G_BLOCK_SCRATCH.store(ocerz_map_anywhere(0x40, RW), Relaxed);

        let mutable = ocerz_map_anywhere(0x40, RW);
        G_OBJC_MAKE_MUTABLE.store(mutable, Relaxed);
        if mutable != 0 {
            for o in (0..0x40).step_by(8) {
                ocerz_st(mutable + o, 8, DYLDAPI_LO + DYLDAPI_NOOP_OFF);
            }
        }

        ocerz_log!(
            "dyldapi: apis_global={} obj={} vtable={} opt={} rw={} ro={}\n",
            Hx(apis),
            Hx(obj),
            Hx(vtable),
            Hx(opt),
            Hx(G_HEADEROPT_RW.load(Relaxed)),
            Hx(G_HEADEROPT_RO.load(Relaxed))
        );
    }
    OK
}

/// Port of C `api_return` (src/dyldapi.c:976): returns `result` from the slot.
///
/// # Safety
///
/// `cpu` valid with a return address on its stack.
unsafe fn api_return(cpu: *mut Cpu, result: u64) {
    // SAFETY: per the contract.
    unsafe {
        let rsp = (*cpu).gpr[RSP as usize];
        (*cpu).rip = crate::mem::ld(rsp, 8);
        (*cpu).gpr[RSP as usize] = rsp + 8;
        (*cpu).gpr[RAX as usize] = result;
    }
}

/// Port of C `fast_const` (src/dyldapi.c:992).
///
/// # Safety
///
/// Six bytes writable at `p`.
unsafe fn fast_const(p: *mut u8, v: u32) -> usize {
    let b = v.to_le_bytes();
    // mov eax, v; ret
    let code = [0xb8, b[0], b[1], b[2], b[3], 0xc3];
    // SAFETY: per the contract.
    unsafe { core::ptr::copy_nonoverlapping(code.as_ptr(), p, code.len()) };
    code.len()
}

/// Port of C `fast_at_least` (src/dyldapi.c:1000).
///
/// # Safety
///
/// 37 bytes writable at `p`.
unsafe fn fast_at_least(p: *mut u8, plat: u32, have: u32) -> usize {
    let mut code: [u8; 37] = [
        0xb8, 0x01, 0x00, 0x00, 0x00, // mov eax, 1
        0x83, 0xfe, 0xff, // cmp esi, -1: any platform
        0x74, 0x1a, // je ret
        0x31, 0xc0, // xor eax, eax
        0x81, 0xfe, 0, 0, 0, 0, // cmp esi, plat
        0x75, 0x10, // jne ret
        0x48, 0x89, 0xf1, // mov rcx, rsi
        0x48, 0xc1, 0xe9, 0x20, // shr rcx, 32: the version asked for
        0x81, 0xf9, 0, 0, 0, 0, // cmp ecx, have
        0x0f, 0x96, 0xc0, // setbe al
        0xc3, // ret
    ];
    code[14..18].copy_from_slice(&plat.to_le_bytes());
    code[29..33].copy_from_slice(&have.to_le_bytes());
    // SAFETY: per the contract.
    unsafe { core::ptr::copy_nonoverlapping(code.as_ptr(), p, code.len()) };
    code.len()
}

/// Port of C `dyldapi_fast_slots` (src/dyldapi.c:1020).
///
/// Slots whose answer is fixed for the process get real x86 code, which the JIT translates and chains into like any
/// guest function.  Through the trap window every call left translated code for ocerz_dyldapi_dispatch and came back
/// through a lookup of its return address, and CoreFoundation asks +0x238 (dyld_program_sdk_at_least) and +0x210 in
/// nearly every call: 1.2 million times while building a 200,000-entry dictionary, a tenth of the time it took.  The
/// code answers as the switch in ocerz_dyldapi_dispatch and build_version_at_least do.  OCERZ_NO_DYLDAPI_FAST=1, or
/// OCERZ_DYLDAPI_TRACE, keeps every slot trapping.
fn dyldapi_fast_slots(vtable: u64) {
    if getenv(c"OCERZ_NO_DYLDAPI_FAST").is_some() || getenv(c"OCERZ_DYLDAPI_TRACE").is_some() {
        return;
    }
    let code = crate::mem::ocerz_map_anywhere(0x1000, libc::PROT_READ | libc::PROT_WRITE);
    if code == 0 {
        return;
    }
    let p = crate::mem::g2h(code).cast::<u8>();
    let plat = G_MAIN_BV_PLATFORM.load(Relaxed);
    let (minos, sdk) = (G_MAIN_BV_MINOS.load(Relaxed), G_MAIN_BV_SDK.load(Relaxed));
    let mut n = 0;
    let st = |slot: u64, at: usize| crate::mem::ocerz_st(vtable + slot, 8, code + at as u64);
    // SAFETY: a fresh page holds these few stubs.
    unsafe {
        st(0x210, n);
        n += fast_const(p.add(n), 1);
        st(0x188, n);
        n += fast_const(p.add(n), sdk);
        st(0x190, n);
        n += fast_const(p.add(n), minos);
        st(0x238, n);
        n += fast_at_least(p.add(n), plat, sdk);
        st(0x240, n);
        fast_at_least(p.add(n), plat, minos);
    }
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

/// Port of C `bulk_call` (src/dyldapi.c:1038): calls a bulk image load callback with closure entries `from..to`.
///
/// # Safety
///
/// `vm` valid; on a guest thread.
unsafe fn bulk_call(vm: *mut Vm, func: u64, from: i32, to: i32, stack_top: u64) {
    let n = to - from;
    // SAFETY: per the contract.
    unsafe {
        if func == 0 || n <= 0 || stack_top == 0 || (*vm).exited != 0 {
            return;
        }
        let bytes = n as u64 * 16;
        let mhs = crate::mem::ocerz_map_anywhere(bytes, libc::PROT_READ | libc::PROT_WRITE);
        if mhs == 0 {
            return;
        }
        let paths = mhs + n as u64 * 8;
        let images = &closure()[from as usize..to as usize];
        for (k, &mh) in images.iter().enumerate() {
            let path = cache_path_for_mh(G_CACHE.load(Acquire), mh);
            crate::mem::ocerz_st(mhs + k as u64 * 8, 8, mh);
            let p = if path.is_null() {
                disk_gpath_for_mh(mh)
            } else {
                crate::mem::h2g(path.cast())
            };
            crate::mem::ocerz_st(paths + k as u64 * 8, 8, p);
        }
        ocerz_log!("dyldapi: bulk_image_loads driving {} image(s) to cb={}\n", n, Hx(func));
        let args = [n as u64, mhs, paths];
        crate::vm::vm_call(vm, func, args.as_ptr(), 3, stack_top);
        crate::mem::unmap(mhs, bytes);
    }
}

/// Port of C `bulk_take_new` (src/dyldapi.c:1062).
///
/// # Safety
///
/// `cbs` holds `BULK_CB_MAX` entries; the others writable.
unsafe fn bulk_take_new(cbs: *mut u64, nc: *mut i32, from: *mut i32, to: *mut i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        libc::pthread_mutex_lock(G_BULK_LOCK.get());
        *nc = G_BULK_N.load(Relaxed);
        core::ptr::copy_nonoverlapping(G_BULK_CB.get().cast::<u64>(), cbs, BULK_CB_MAX as usize);
        *from = G_BULK_REPORTED.load(Relaxed);
        *to = G_CLOSURE_N.load(Acquire);
        if *from < *to {
            G_BULK_REPORTED.store(*to, Relaxed);
        }
        libc::pthread_mutex_unlock(G_BULK_LOCK.get());
        i32::from(*nc > 0 && *to > *from)
    }
}

/// Port of C `ocerz_dyldapi_notify_added` (src/dyldapi.c:1074).
///
/// # Safety
///
/// `vm` null or valid; on a guest thread.
pub unsafe fn dyldapi_notify_added(vm: *mut Vm, stack_top: u64) {
    let mut cbs = [0u64; BULK_CB_MAX as usize];
    let (mut nc, mut from, mut to) = (0, 0, 0);
    // SAFETY: per the contract.
    unsafe {
        if env_set!(c"OCERZ_NO_BULK_NOTIFY")
            || vm.is_null()
            || bulk_take_new(cbs.as_mut_ptr(), &raw mut nc, &raw mut from, &raw mut to) == 0
        {
            return;
        }
        for &cb in &cbs[..nc as usize] {
            if (*vm).exited != 0 {
                break;
            }
            bulk_call(vm, cb, from, to, stack_top);
        }
    }
}

/// Port of C `api_register_for_bulk_image_loads` (src/dyldapi.c:1086).
///
/// # Safety
///
/// `vm`, `cpu` valid; on a guest thread.
unsafe fn api_register_for_bulk_image_loads(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let func = (*cpu).gpr[RSI as usize];
        let rsp = (*cpu).gpr[RSP as usize];
        let caller_ret = crate::mem::ld(rsp, 8);
        let ret_rsp = rsp + 8;
        dyldapi_notify_added(vm, ret_rsp);
        let mut n = 0;
        if func != 0 {
            libc::pthread_mutex_lock(G_BULK_LOCK.get());
            let have = G_BULK_N.load(Relaxed);
            if (have as u64) < BULK_CB_MAX {
                (*G_BULK_CB.get())[have as usize] = func;
                G_BULK_N.store(have + 1, Relaxed);
            }
            n = G_BULK_REPORTED.load(Relaxed);
            libc::pthread_mutex_unlock(G_BULK_LOCK.get());
        }
        bulk_call(vm, func, 0, n, ret_rsp);
        (*cpu).rip = caller_ret;
        (*cpu).gpr[RSP as usize] = ret_rsp;
        (*cpu).gpr[RAX as usize] = 0;
    }
    STEP_OK
}

/// Port of C `objc_preload_append` (src/dyldapi.c:1107): OCERZ_PRELOAD_OBJC, the closures of named cache images put
/// into the initial batch as (header, path, image info).
///
/// # Safety
///
/// `G_CACHE` null or valid.
unsafe fn objc_preload_append(batch: &mut Vec<(u64, u64, u64)>, max: usize) {
    const LIMIT: usize = 8192;
    let cache = G_CACHE.load(Acquire);
    let Some(spec) = getenv(c"OCERZ_PRELOAD_OBJC") else {
        return;
    };
    if cache.is_null() {
        return;
    }
    let spec = &spec.to_bytes()[..spec.to_bytes().len().min(2047)];
    let mut visited = std::collections::HashSet::new();
    // SAFETY: per the contract.
    unsafe {
        for tok in spec.split(|&c| c == b',').filter(|t| !t.is_empty()) {
            let all_cats = tok == b"@cat";
            let mut i = 0;
            while i < (*cache).images_cnt && batch.len() < max {
                let mut p = core::ptr::null();
                let mh = crate::cache::cache_image_addr(cache, i, &raw mut p);
                i += 1;
                if mh == 0 || p.is_null() {
                    continue;
                }
                if all_cats {
                    if find_section_any(mh, c"__objc_catlist".as_ptr()) == 0 {
                        continue;
                    }
                } else if !cstr_bytes(p).windows(tok.len()).any(|w| w == tok) {
                    continue;
                }
                let mut queue = vec![mh];
                while batch.len() < max {
                    let Some(cur) = queue.pop() else { break };
                    if visited.contains(&cur) {
                        continue;
                    }
                    if visited.len() < LIMIT {
                        visited.insert(cur);
                    }
                    let Some(h) = header(cur) else { continue };
                    let dup = batch.iter().any(|b| b.0 == cur);
                    let ii = if dup {
                        0
                    } else {
                        find_section_any(cur, c"__objc_imageinfo".as_ptr())
                    };
                    if ii != 0 {
                        let cp = cache_path_for_mh(cache, cur);
                        batch.push((cur, if cp.is_null() { 0 } else { crate::mem::h2g(cp.cast()) }, ii));
                    }
                    for (l, lc) in commands(h) {
                        if links_library(l.cmd) {
                            let noff = r32(lc.add(8));
                            if noff < l.cmdsize {
                                let dep = cache_find_path(cache, lc.add(noff as usize).cast());
                                if dep != 0 && queue.len() < LIMIT {
                                    queue.push(dep);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// C `static int g_objc_preload_added` (src/dyldapi.c:1221).
static G_OBJC_PRELOAD_ADDED: AtomicI32 = AtomicI32::new(0);

/// Port of C `api_objc_register_callbacks` (src/dyldapi.c:1170).
///
/// # Safety
///
/// `vm`, `cpu` valid; on a guest thread.
unsafe fn api_objc_register_callbacks(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    use crate::mem::ld;
    // SAFETY: per the contract.
    unsafe {
        let cb = (*cpu).gpr[RSI as usize];
        let mapped = if cb != 0 { ld(cb + 0x08, 8) } else { 0 };
        if cb != 0 && getenv(c"OCERZ_OBJCCB").is_some() {
            diag!(
                "ocerz: OBJCCB struct@{} version={} mapped={} init={} unmapped={} patches={}\n",
                Hx(cb),
                ld(cb, 8),
                Hx(ld(cb + 0x08, 8)),
                Hx(ld(cb + 0x10, 8)),
                Hx(ld(cb + 0x18, 8)),
                Hx(ld(cb + 0x20, 8))
            );
        }
        let cache = G_CACHE.load(Acquire);
        if mapped == 0 || cache.is_null() {
            api_return(cpu, 0);
            return STEP_OK;
        }
        G_OBJC_MAPPED_CB.store(mapped, Relaxed);
        G_OBJC_INIT_CB.store(ld(cb + 0x10, 8), Relaxed);

        let max = PRELOAD_MAX as usize;
        let mut batch = Vec::new();
        for &mh in closure() {
            if batch.len() >= max {
                break;
            }
            let ii = find_section_any(mh, c"__objc_imageinfo".as_ptr());
            if ii == 0 {
                continue;
            }
            let path = cache_path_for_mh(cache, mh);
            batch.push((
                mh,
                if path.is_null() {
                    0
                } else {
                    crate::mem::h2g(path.cast())
                },
                ii,
            ));
        }
        let before = batch.len();
        objc_preload_append(&mut batch, max);
        let added = batch.len() - before;
        G_OBJC_PRELOAD_ADDED.store(added as i32, Relaxed);
        if added != 0 && getenv(c"OCERZ_OBJCLOG").is_some() {
            diag!(
                "ocerz: PRELOAD_OBJC added {added} image(s) to the initial batch ({} total)\n",
                batch.len()
            );
        }
        let n = batch.len();
        let infos = if n == 0 { 0 } else { objc_infos(&batch) };
        if infos == 0 {
            api_return(cpu, 0);
            return STEP_OK;
        }

        let rsp = (*cpu).gpr[RSP as usize];
        let caller_ret = ld(rsp, 8);
        let ret_rsp = rsp + 8;

        ocerz_log!("dyldapi: objc map_images driving {} images (infos={})\n", n, Hx(infos));

        for b in batch.iter().take(3) {
            hinfo_diag(c"pre-init".as_ptr(), b.0);
        }
        let args = [n as u64, infos, G_OBJC_MAKE_MUTABLE.load(Relaxed)];
        crate::vm::vm_call(vm, mapped, args.as_ptr(), 3, ret_rsp);
        if getenv(c"OCERZ_HINFO").is_some() {
            let loaded = batch
                .iter()
                .filter(|b| {
                    let idx = hinfo_ro_index(b.0);
                    idx >= 0 && objc_index_loaded(idx as u32) != 0
                })
                .count();
            diag!("ocerz: HINFO initial batch n={n} isLoaded-after={loaded}\n");
        }
        methdump_diag(c"post-initial".as_ptr());
        if let Some(want) = getenv(c"OCERZ_HINFO_PRESET") {
            hinfo_preset(want.to_bytes());
        }

        for b in &batch {
            objc_note_mapped(b.0);
        }
        if n < max {
            for &mh in closure() {
                if in_cache(mh) != 0 {
                    objc_note_closure_done(mh);
                }
            }
        }

        (*cpu).rip = caller_ret;
        (*cpu).gpr[RSP as usize] = ret_rsp;
        (*cpu).gpr[RAX as usize] = 0;
    }
    STEP_OK
}

/// Port of C `objc_image_already_loaded` (src/dyldapi.c:1301).
fn objc_image_already_loaded(mh: u64) -> i32 {
    // SAFETY: the set sized with the closure's, or null.
    unsafe { set_has(G_OBJC_MAPPED_HASH.load(Acquire), G_CLOSURE_HASH_MASK.load(Relaxed), mh) }
}

/// Port of C `hash_put` (src/dyldapi.c:1306).
///
/// # Safety
///
/// `seen` null or `mask + 1` entries, not full.
unsafe fn hash_put(seen: *mut u64, mask: u32, mh: u64) {
    // SAFETY: per the contract.
    unsafe {
        if seen.is_null() || mh == 0 || set_has(seen, mask, mh) != 0 {
            return;
        }
        let mut i = set_slot(mh, mask);
        while *seen.add(i as usize) != 0 {
            i = (i + 1) & mask;
        }
        *seen.add(i as usize) = mh;
    }
}

/// Port of C `objc_note_mapped` (src/dyldapi.c:1316).
fn objc_note_mapped(mh: u64) {
    let n = G_OBJC_DLOPEN_MAPPED_N.load(Relaxed);
    let list = G_OBJC_DLOPEN_MAPPED.load(Acquire);
    if n < G_CLOSURE_CAP.load(Relaxed) && !list.is_null() {
        // SAFETY: the list has the closure's capacity.
        unsafe {
            *list.add(n as usize) = mh;
            G_OBJC_DLOPEN_MAPPED_N.store(n + 1, Relaxed);
            hash_put(G_OBJC_MAPPED_HASH.load(Acquire), G_CLOSURE_HASH_MASK.load(Relaxed), mh);
        }
    }
}

/// Port of C `objc_closure_done` (src/dyldapi.c:1333).
///
/// An image whose closure libobjc has seen in full: every image with ObjC metadata it reaches has been mapped, so
/// ocerz_dyldapi_objc_map_one has nothing to send for it.  That holds for each cache image of the launch's closure once
/// the initial batch went (disk images are added to the closure without their links, so they never count), and for each
/// image of a walk once its batch went.  The load phase asked for every image of a launch in turn, and each walked its
/// whole closure, a few hundred images of path lookups, to find nothing: 7 ms of a tclsh start.
/// OCERZ_NO_OBJC_CDONE=1 walks every time.
fn objc_closure_done(mh: u64) -> i32 {
    if env_set!(c"OCERZ_NO_OBJC_CDONE") {
        return 0;
    }
    // SAFETY: the set sized with the closure's, or null.
    unsafe { set_has(G_OBJC_CDONE_HASH.load(Acquire), G_CLOSURE_HASH_MASK.load(Relaxed), mh) }
}

/// Port of C `objc_note_closure_done` (src/dyldapi.c:1340).
fn objc_note_closure_done(mh: u64) {
    // SAFETY: the set sized with the closure's, or null.
    unsafe { hash_put(G_OBJC_CDONE_HASH.load(Acquire), G_CLOSURE_HASH_MASK.load(Relaxed), mh) };
}

/// Port of C `hinfo_ro_index` (src/dyldapi.c:1347).
fn hinfo_ro_index(mh: u64) -> i32 {
    let ro = G_HEADEROPT_RO.load(Relaxed);
    if ro == 0 {
        return -1;
    }
    // SAFETY: the table is in the mapped cache.
    let (count, entsize) = unsafe { (r32(at(ro)), r32(at(ro + 4))) };
    if entsize == 0 || entsize > 0x40 || count > 100_000 {
        return -1;
    }
    (0..count)
        .find(|&i| {
            let e = ro + 8 + u64::from(i) * u64::from(entsize);
            e.wrapping_add(crate::mem::ld(e, 8)) == mh
        })
        .map_or(-1, |i| i as i32)
}

/// Port of C `hinfo_diag` (src/dyldapi.c:1365).
///
/// # Safety
///
/// `tag` a C string.
unsafe fn hinfo_diag(tag: *const c_char, mh: u64) {
    if getenv(c"OCERZ_HINFO").is_none() {
        return;
    }
    let idx = hinfo_ro_index(mh);
    let cache = G_CACHE.load(Acquire);
    // SAFETY: per the contract.
    unsafe {
        let p = if cache.is_null() {
            core::ptr::null()
        } else {
            cache_path_for_mh(cache, mh)
        };
        diag!(
            "ocerz: HINFO {:<10} mh={} roidx={idx} isLoaded={} {}\n",
            crate::util::cs(tag),
            Hx(mh),
            if idx >= 0 { objc_index_loaded(idx as u32) } else { 9 },
            text_or_q(p)
        );
    }
}

/// Port of C `objc_drive_map_images` (src/dyldapi.c:1377).
///
/// # Safety
///
/// `vm` valid, `mhs` `n` mapped images; on a guest thread.
unsafe fn objc_drive_map_images(vm: *mut Vm, mhs: *const u64, n: i32) {
    let cb = G_OBJC_MAPPED_CB.load(Relaxed);
    if cb == 0 || n <= 0 {
        return;
    }
    let cache = G_CACHE.load(Acquire);
    // SAFETY: per the contract.
    unsafe {
        let mhs = core::slice::from_raw_parts(mhs, n as usize);
        let batch: Vec<(u64, u64, u64)> = mhs
            .iter()
            .map(|&mh| {
                let path = cache_path_for_mh(cache, mh);
                let path = if path.is_null() {
                    0
                } else {
                    crate::mem::h2g(path.cast())
                };
                (mh, path, find_section_any(mh, c"__objc_imageinfo".as_ptr()))
            })
            .collect();
        let infos = objc_infos(&batch);
        let istk = crate::mem::ocerz_map_anywhere(0x10_0000, libc::PROT_READ | libc::PROT_WRITE);
        if infos == 0 || istk == 0 {
            return;
        }
        if getenv(c"OCERZ_DLOPENLOG").is_some() {
            for &mh in mhs {
                diag!("ocerz: MAPIMG {}\n", text_or_q(cache_path_for_mh(cache, mh)));
            }
        }
        ocerz_log!(
            "dyldapi: objc map_images (dlopen) {} image(s), first {}\n",
            n,
            text_or_q(cache_path_for_mh(cache, mhs[0]))
        );
        for &mh in mhs {
            hinfo_diag(c"pre-dlopen".as_ptr(), mh);
        }
        methdump_diag(c"pre-dlopen".as_ptr());
        let args = [n as u64, infos, G_OBJC_MAKE_MUTABLE.load(Relaxed)];
        crate::vm::vm_call(vm, cb, args.as_ptr(), 3, istk + 0x10_0000 - 64);
        for &mh in mhs {
            hinfo_diag(c"post-dlopen".as_ptr(), mh);
        }
        methdump_diag(c"post-dlopen".as_ptr());
    }
}

/// Port of C `ocerz_dyldapi_objc_map_one` (src/dyldapi.c:1407).
///
/// # Safety
///
/// `vm` valid; on a guest thread.
pub unsafe fn dyldapi_objc_map_one(vm: *mut Vm, mh: u64) {
    let cache = G_CACHE.load(Acquire);
    let cb = G_OBJC_MAPPED_CB.load(Relaxed);
    if getenv(c"OCERZ_OBJCLOG").is_some() {
        diag!(
            "ocerz: OBJCMAP1 mh={} cb={} cache={} already={}\n",
            Hx(mh),
            i32::from(cb != 0),
            i32::from(!cache.is_null()),
            if mh != 0 { objc_image_already_loaded(mh) } else { -1 }
        );
    }
    if cb == 0 || mh == 0 || cache.is_null() || objc_image_already_loaded(mh) != 0 || objc_closure_done(mh) != 0 {
        return;
    }
    let cap = G_CLOSURE_CAP.load(Relaxed);
    let mask = G_CLOSURE_HASH_MASK.load(Relaxed);
    let mut walk = vec![0u64; cap as usize];
    let mut seen = vec![0u64; mask as usize + 1];
    // SAFETY: per the contract; the arrays have the sizes given.
    unsafe {
        let wn = image_closure_walk(cache, mh, walk.as_mut_ptr(), 0, cap, seen.as_mut_ptr(), mask);
        walk.truncate(wn as usize);
        let batch: Vec<u64> = walk
            .iter()
            .copied()
            .filter(|&w| objc_image_already_loaded(w) == 0 && find_section_any(w, c"__objc_imageinfo".as_ptr()) != 0)
            .collect();
        for &w in &walk {
            if in_cache(w) != 0 {
                objc_note_closure_done(w);
            }
        }
        if getenv(c"OCERZ_OBJCLOG").is_some() {
            diag!(
                "ocerz: OBJCMAP mh={} batch={} path={}\n",
                Hx(mh),
                batch.len(),
                text_or_q(cache_path_for_mh(cache, mh))
            );
            for (k, &b) in batch.iter().enumerate() {
                diag!(
                    "ocerz:   batch[{k}] mh={} {}\n",
                    Hx(b),
                    text_or_q(cache_path_for_mh(cache, b))
                );
            }
        }
        if batch.is_empty() {
            return;
        }
        for &b in &batch {
            objc_note_mapped(b);
        }
        objc_drive_map_images(vm, batch.as_ptr(), batch.len() as i32);
    }
}

// TODO(port): C function-like macro `CLSHASH_MIX` at src/dyldapi.c:1493

/// Port of C `clshash_lookup8` (src/dyldapi.c:1473): the hash of the cache's Objective-C tables.
///
/// # Safety
///
/// `length` bytes readable at `k`.
unsafe fn clshash_lookup8(k: *const u8, length: usize, level: u64) -> u64 {
    macro_rules! mix {
        ($a:ident, $b:ident, $c:ident) => {
            mix!(@round $a, $b, $c, 43, 9, 8);
            mix!(@round $a, $b, $c, 38, 23, 5);
            mix!(@round $a, $b, $c, 35, 49, 11);
            mix!(@round $a, $b, $c, 12, 18, 22);
        };
        (@round $a:ident, $b:ident, $c:ident, $x:literal, $y:literal, $z:literal) => {
            $a = $a.wrapping_sub($b).wrapping_sub($c) ^ ($c >> $x);
            $b = $b.wrapping_sub($c).wrapping_sub($a) ^ ($a << $y);
            $c = $c.wrapping_sub($a).wrapping_sub($b) ^ ($b >> $z);
        };
    }
    // SAFETY: per the contract.
    let key = unsafe { core::slice::from_raw_parts(k, length) };
    let (mut a, mut b, mut c) = (level, level, 0x9e37_79b9_7f4a_7c13u64);
    let word = |s: &[u8]| s.iter().rev().fold(0u64, |v, &x| (v << 8) | u64::from(x));
    let mut blocks = key.chunks_exact(24);
    for block in &mut blocks {
        a = a.wrapping_add(word(&block[..8]));
        b = b.wrapping_add(word(&block[8..16]));
        c = c.wrapping_add(word(&block[16..24]));
        mix!(a, b, c);
    }
    let tail = blocks.remainder();
    let part = |from: usize, to: usize| word(&tail[from.min(tail.len())..to.min(tail.len())]);
    c = c.wrapping_add(length as u64);
    // the last word's bytes go in above the length's low byte
    c = c.wrapping_add(part(16, 23) << 8);
    b = b.wrapping_add(part(8, 16));
    a = a.wrapping_add(part(0, 8));
    mix!(a, b, c);
    c
}

/// C `CLSOPT_MAX_HITS` (src/dyldapi.c:1546).
const CLSOPT_MAX_HITS: u64 = 16u64;

/// Port of C `stringhash_find_raw` (src/dyldapi.c:1531).
///
/// # Safety
///
/// `table` 0 or a string hash table, `key` null or a C string, the outs writable.
unsafe fn stringhash_find_raw(table: u64, key: *const c_char, od_out: *mut u64, dups_out: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let key = cstr_bytes(key);
        if table == 0 || key.is_empty() {
            return 0;
        }
        let Some(s) = hash_slot(table, key) else { return 0 };
        let t = at(table);
        let so = r32(t.add((s.stroffs + s.h * 4) as usize)) as i32;
        if so == 0 || cstr_bytes(t.offset(so as isize).cast()) != key {
            return 0;
        }
        let off_obj = s.stroffs + s.capacity * 4;
        let off_dups = off_obj + s.capacity * 8 + 4;
        *od_out = r64(t.add((off_obj + s.h * 8) as usize));
        *dups_out = table + off_dups;
    }
    1
}

/// Port of C `stringhash_lookup` (src/dyldapi.c:1572).
///
/// # Safety
///
/// As [`stringhash_find_raw`]; `out` holds `max` entries.
unsafe fn stringhash_lookup(table: u64, key: *const c_char, out: *mut u64, max: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (mut od, mut dups) = (0, 0);
        if stringhash_find_raw(table, key, &raw mut od, &raw mut dups) == 0 {
            return 0;
        }
        if od & 1 == 0 {
            *out = od;
            return 1;
        }
        let didx = (od >> 1) & ((1 << 47) - 1);
        let dcnt = od >> 48;
        let mut n = 0;
        let mut i = 0;
        while i < dcnt && n < max {
            let d = r64(at(dups + (didx + i) * 8));
            if d & 1 == 0 {
                *out.add(n as usize) = d;
                n += 1;
            }
            i += 1;
        }
        n
    }
}

/// Port of C `clsopt_lookup` (src/dyldapi.c:1596).
///
/// # Safety
///
/// As [`stringhash_lookup`].
unsafe fn clsopt_lookup(key: *const c_char, out: *mut u64, max: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe { stringhash_lookup(G_CLSOPT.load(Relaxed), key, out, max) }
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
/// `n` bytes readable at `s`.
unsafe fn selhash(s: *const c_char, n: usize) -> u64 {
    // SAFETY: per the contract.
    let s = unsafe { core::slice::from_raw_parts(s.cast::<u8>(), n) };
    let mut h = 0x9e37_79b9_7f4a_7c15u64 ^ n as u64;
    let mut words = s.chunks_exact(8);
    for w in &mut words {
        let mut b = [0; 8];
        b.copy_from_slice(w);
        h = (h ^ u64::from_le_bytes(b)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 32;
    }
    let mut b = [0; 8];
    b[..words.remainder().len()].copy_from_slice(words.remainder());
    h = (h ^ u64::from_le_bytes(b)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ (h >> 29)
}

/// Port of C `selpool_build` (src/dyldapi.c:1630): an index of the selector string pool, when the cache has no table of
/// its own.
fn selpool_build() {
    let pool = G_SEL_POOL.load(Relaxed);
    if !G_SELIDX.load(Acquire).is_null() || pool == 0 {
        return;
    }
    // SAFETY: the pool is mapped; built once under the lock.
    unsafe {
        libc::pthread_mutex_lock(G_SELIDX_LOCK.get());
        if !G_SELIDX.load(Acquire).is_null() {
            libc::pthread_mutex_unlock(G_SELIDX_LOCK.get());
            return;
        }
        let base = at(pool).cast::<c_char>();
        let cap_end = base.wrapping_add(0x1000_0000);
        let mut count = 0u64;
        let mut zeros = 0;
        let (mut p, mut pool_end) = (base, base);
        while p < cap_end {
            if *p == 0 {
                zeros += 1;
                if zeros > 256 {
                    break;
                }
                p = p.add(1);
                continue;
            }
            zeros = 0;
            count += 1;
            p = p.add(libc::strlen(p) + 1);
            pool_end = p;
        }
        let cap = (count * 2 + 16).next_power_of_two() as u32;
        let idx = libc::calloc(cap as usize, size_of::<*const c_char>()).cast::<*const c_char>();
        if !idx.is_null() {
            let mut p = base;
            while p < pool_end {
                if *p == 0 {
                    p = p.add(1);
                    continue;
                }
                let l = libc::strlen(p);
                let mut h = selhash(p, l) as u32 & (cap - 1);
                let mut probes = 0;
                while !(*idx.add(h as usize)).is_null() {
                    probes += 1;
                    if probes >= cap || libc::strcmp(*idx.add(h as usize), p) == 0 {
                        break;
                    }
                    h = (h + 1) & (cap - 1);
                }
                if (*idx.add(h as usize)).is_null() {
                    *idx.add(h as usize) = p;
                }
                p = p.add(l + 1);
            }
            if getenv(c"OCERZ_SELPOOLLOG").is_some() {
                diag!(
                    "ocerz: SELPOOL base={:p} bytes={} strings={count} cap={cap}\n",
                    base,
                    pool_end.offset_from(base)
                );
            }
            G_SELIDX_CAP.store(cap, Relaxed);
            G_SELIDX.store(idx, Release);
        }
        libc::pthread_mutex_unlock(G_SELIDX_LOCK.get());
    }
}

/// Port of C `selopt_canonical` (src/dyldapi.c:1681): the cache's selector table.
///
/// # Safety
///
/// `want` null or a C string.
unsafe fn selopt_canonical(want: *const c_char) -> u64 {
    let selopt = G_SELOPT.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        let want = cstr_bytes(want);
        if selopt == 0 || want.is_empty() {
            return 0;
        }
        let Some(s) = hash_slot(selopt, want) else { return 0 };
        let so = r32(at(selopt).add((s.stroffs + s.h * 4) as usize)) as i32;
        if so == 0 {
            return 0;
        }
        let canon = selopt.wrapping_add(i64::from(so) as u64);
        if cstr_bytes(c_at(canon)) != want {
            return 0;
        }
        canon
    }
}

/// Port of C `selpool_canonical` (src/dyldapi.c:1717): the one address of the selector `want`.
///
/// # Safety
///
/// `want` null or a C string.
unsafe fn selpool_canonical(want: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        if want.is_null() || *want == 0 {
            return 0;
        }
        if G_SELOPT.load(Relaxed) != 0 {
            let r = selopt_canonical(want);
            if getenv(c"OCERZ_SELVERIFY").is_some() && G_SEL_POOL.load(Relaxed) != 0 {
                selpool_build();
                let b = selidx_find(want);
                if b != r {
                    diag!(
                        "ocerz: SELVERIFY MISMATCH \"{}\" selopt={} build={}\n",
                        crate::util::cs(want),
                        Hx(r),
                        Hx(b)
                    );
                }
            }
            return r;
        }
        if G_SEL_POOL.load(Relaxed) == 0 {
            return 0;
        }
        selpool_build();
        selidx_find(want)
    }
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
/// `name` null or a C string.
pub unsafe fn dyldapi_canonical_selector(name: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe { selpool_canonical(name) }
}

/// Port of C `objc_index_loaded` (src/dyldapi.c:1988).
fn objc_index_loaded(idx: u32) -> u64 {
    let rw = G_HEADEROPT_RW.load(Relaxed);
    if rw == 0 {
        return 1;
    }
    // SAFETY: the table is in the mapped cache.
    let (count, entsize) = unsafe { (r32(at(rw)), r32(at(rw + 4))) };
    if entsize == 0 || entsize > 0x40 || idx >= count {
        return 0;
    }
    crate::mem::ld(rw + 8 + u64::from(idx) * u64::from(entsize), 8) & 1
}

/// Port of C `api_for_each_objc_class` (src/dyldapi.c:2000).
///
/// # Safety
///
/// `vm`, `cpu` valid; on a guest thread.
unsafe fn api_for_each_objc_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    use crate::mem::{ld, ocerz_st};
    // SAFETY: per the contract.
    unsafe {
        let name = (*cpu).gpr[RSI as usize];
        let block = (*cpu).gpr[RDX as usize];
        let rsp = (*cpu).gpr[RSP as usize];
        let caller_ret = ld(rsp, 8);
        let ret_rsp = rsp + 8;
        let invoke = if block != 0 { ld(block + 0x10, 8) } else { 0 };
        let mut hits = [0u64; CLSOPT_MAX_HITS as usize];
        let scratch = G_BLOCK_SCRATCH.load(Relaxed);
        let mut n = 0;
        if name != 0 && invoke != 0 && scratch != 0 {
            n = clsopt_lookup(c_at(name), hits.as_mut_ptr(), CLSOPT_MAX_HITS as i32);
        }
        ocerz_log!("dyldapi: for_each_objc_class \"{}\" -> {} hit(s)\n", text_at(name), n);
        if n == 0 {
            api_return(cpu, 0);
            return STEP_OK;
        }
        ocerz_st(scratch, 8, 0);
        for &hit in &hits[..n as usize] {
            let cls = G_CACHE_START.load(Relaxed) + ((hit >> 1) & ((1 << 47) - 1));
            let loaded = objc_index_loaded((hit >> 48) as u32);
            if getenv(c"OCERZ_CLSLOG").is_some() && name != 0 && text_at(name).contains("NSString") {
                diag!(
                    "ocerz: CLSLOOKUP[{}] \"{}\" cls={} imgidx={} loaded={loaded}\n",
                    libc::getpid(),
                    text_at(name),
                    Hx(cls),
                    hit >> 48
                );
            }
            match call_for_each(vm, invoke, block, cls, loaded, ret_rsp) {
                Err(()) => return STEP_OK,
                Ok(false) => break,
                Ok(true) => {}
            }
        }
        finish_for_each(cpu, caller_ret, ret_rsp);
    }
    STEP_OK
}

/// Port of C `api_for_each_objc_protocol` (src/dyldapi.c:2039).
///
/// # Safety
///
/// `vm`, `cpu` valid; on a guest thread.
unsafe fn api_for_each_objc_protocol(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    use crate::mem::{ld, ocerz_st};
    // SAFETY: per the contract.
    unsafe {
        let name = (*cpu).gpr[RSI as usize];
        let block = (*cpu).gpr[RDX as usize];
        let rsp = (*cpu).gpr[RSP as usize];
        let caller_ret = ld(rsp, 8);
        let ret_rsp = rsp + 8;
        let invoke = if block != 0 { ld(block + 0x10, 8) } else { 0 };
        let scratch = G_BLOCK_SCRATCH.load(Relaxed);
        let (mut od, mut dups) = (0, 0);
        let found = name != 0
            && invoke != 0
            && scratch != 0
            && stringhash_find_raw(G_PROTOOPT.load(Relaxed), c_at(name), &raw mut od, &raw mut dups) != 0;
        ocerz_log!(
            "dyldapi: for_each_objc_protocol \"{}\" -> {}\n",
            text_at(name),
            if found { "hit" } else { "miss" }
        );
        if !found {
            api_return(cpu, 0);
            return STEP_OK;
        }
        ocerz_st(scratch, 8, 0);
        let (mut run_base, mut run_cnt) = (0, 1);
        if od & 1 != 0 {
            run_base = dups + ((od >> 1) & ((1 << 47) - 1)) * 8;
            run_cnt = od >> 48;
        }
        for i in 0..run_cnt {
            let mut d = od;
            if od & 1 != 0 {
                d = r64(at(run_base + i * 8));
                if d & 1 != 0 {
                    continue;
                }
            }
            let proto = G_CACHE_START.load(Relaxed) + ((d >> 1) & ((1 << 47) - 1));
            let loaded = objc_index_loaded((d >> 48) as u32);
            match call_for_each(vm, invoke, block, proto, loaded, ret_rsp) {
                Err(()) => return STEP_OK,
                Ok(false) => break,
                Ok(true) => {}
            }
        }
        finish_for_each(cpu, caller_ret, ret_rsp);
    }
    STEP_OK
}

/// Port of C `in_cache` (src/dyldapi.c:2085).
fn in_cache(a: u64) -> i32 {
    let start = G_CACHE_START.load(Relaxed);
    i32::from(a >= start && a < start + G_CACHE_SIZE.load(Relaxed))
}

/// Port of C `load_in_plain_list` (src/dyldapi.c:2090).
fn load_in_plain_list(ml: u64) -> u64 {
    method_entries(ml)
        .find(|&(_, name, _)| name_is(name, b"load"))
        .map_or(0, |(ent, _, rel)| method_imp(ent, rel))
}

/// Port of C `load_in_method_list` (src/dyldapi.c:2118).
fn load_in_method_list(raw: u64) -> u64 {
    let ptr = raw & !0x7;
    if raw == 0 || in_cache(ptr) == 0 {
        return 0;
    }
    if raw & 1 == 0 {
        return load_in_plain_list(ptr);
    }
    let count = crate::mem::ld(ptr + 4, 4) as u32;
    if count > 4096 {
        return 0;
    }
    (0..u64::from(count))
        .map(|i| {
            let ent = ptr + 8 + i * 8;
            let off = crate::mem::ld(ent, 8) as i64 >> 16;
            load_in_plain_list(ent.wrapping_add(off as u64))
        })
        .find(|&imp| imp != 0)
        .unwrap_or(0)
}

/// Port of C `metaclass_load_imp` (src/dyldapi.c:2141).
fn metaclass_load_imp(cls: u64) -> u64 {
    if in_cache(cls) == 0 {
        return 0;
    }
    let meta = crate::mem::ld(cls, 8) & 0x0000_7fff_ffff_fff8;
    if in_cache(meta) == 0 {
        return 0;
    }
    let data = crate::mem::ld(meta + 0x20, 8) & !0x7;
    if in_cache(data) == 0 {
        return 0;
    }
    load_in_method_list(crate::mem::ld(data + 0x20, 8))
}

/// Port of C `meth_list_has` (src/dyldapi.c:2154).
///
/// # Safety
///
/// `want` a C string.
unsafe fn meth_list_has(ml: u64, want: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let want = unsafe { cstr_bytes(want) };
    i32::from(method_entries(ml).any(|(_, name, _)| name_is(name, want)))
}

/// Port of C `meth_list_print_substr` (src/dyldapi.c:2179).
///
/// # Safety
///
/// `substr` a C string.
unsafe fn meth_list_print_substr(ml: u64, substr: *const c_char) {
    // SAFETY: per the contract.
    let substr = unsafe { cstr_bytes(substr) };
    for (ent, name, rel) in method_entries(ml) {
        if name == 0 {
            continue;
        }
        // SAFETY: method names are NUL-terminated strings of the cache.
        let nm = unsafe { cstr_bytes(c_at(name)) };
        if substr.is_empty() || nm.windows(substr.len()).any(|w| w == substr) {
            diag!(
                "ocerz:       method \"{}\" imp={}\n",
                String::from_utf8_lossy(nm),
                Hx(method_imp(ent, rel))
            );
        }
    }
}

/// Port of C `ocerz_dyldapi_dump_method` (src/dyldapi.c:2203).
///
/// # Safety
///
/// `sel` a C string.
pub unsafe fn dyldapi_dump_method(cls: u64, sel: *const c_char) {
    use crate::mem::ld;
    if in_cache(cls) == 0 || G_SEL_POOL.load(Relaxed) == 0 {
        diag!("ocerz: METHDUMP cls={} not-in-cache or no selpool\n", Hx(cls));
        return;
    }
    let (meta, data) = class_meta_data(cls);
    let mut ro = data;
    let realized = ld(data, 4) as u32 & 0x8000_0000 != 0;
    if realized {
        let roe = ld(data + 0x08, 8);
        ro = if roe & 1 != 0 { ld(roe & !1, 8) } else { roe };
    }
    let raw = ld(ro + 0x20, 8);
    // SAFETY: per the contract.
    unsafe {
        let name = crate::util::cs(sel);
        diag!(
            "ocerz: METHDUMP cls={} meta={} realized={} ro={} baseMethods={} sel={name}\n",
            Hx(cls),
            Hx(meta),
            i32::from(realized),
            Hx(ro),
            Hx(raw)
        );
        let ptr = raw & !0x7;
        if in_cache(ptr) == 0 {
            diag!("ocerz:   baseMethods not in cache\n");
            return;
        }
        if raw & 1 != 0 {
            let count = (ld(ptr + 4, 4) as u32).min(4096);
            for i in 0..count {
                let ent = ptr + 8 + u64::from(i) * 8;
                let rawent = ld(ent, 8);
                let imgidx = (rawent & 0xffff) as u32;
                let sublist = ent.wrapping_add((rawent as i64 >> 16) as u64);
                let loaded = objc_index_loaded(imgidx);
                let has = meth_list_has(sublist, sel);
                diag!(
                    "ocerz:   sub[{i}] list={} imgidx={imgidx} loaded={loaded} has({name})={has}{}\n",
                    Hx(sublist),
                    if has != 0 && loaded == 0 {
                        "  <== DROPPED (has sel but image unloaded)"
                    } else {
                        ""
                    }
                );
                meth_list_print_substr(sublist, c"allocWithZone:".as_ptr());
            }
        } else {
            diag!("ocerz:   single list has({name})={}\n", meth_list_has(ptr, sel));
        }
    }
    let g = 0x7ff8_436d_ad48;
    diag!(
        "ocerz:   ALLOCGLOBAL[{}]={}  cls={}  match={}\n",
        Hx(g),
        Hx(ld(g, 8)),
        Hx(cls),
        i32::from(ld(g, 8) == cls)
    );
}

/// Port of C `ocerz_dyldapi_run_image_loads` (src/dyldapi.c:2254): the +load methods of the image at `mh`.
///
/// # Safety
///
/// `vm` valid; on a guest thread.
pub unsafe fn dyldapi_run_image_loads(vm: *mut Vm, mh: u64, stack_top: u64) {
    use crate::mem::{ld, ocerz_st};
    if G_SEL_POOL.load(Relaxed) == 0 {
        return;
    }
    let cache = G_CACHE.load(Acquire);
    // SAFETY: per the contract.
    unsafe {
        let imgpath = if cache.is_null() {
            core::ptr::null()
        } else {
            cache_path_for_mh(cache, mh)
        };
        ocerz_log!("loadphase: image {} (mh={})\n", text_or_q(imgpath), Hx(mh));

        if in_cache(mh) != 0 && getenv(c"OCERZ_NO_LOADMAP").is_none() {
            dyldapi_objc_map_one(vm, mh);
        }

        let init_cb = G_OBJC_INIT_CB.load(Relaxed);
        if init_cb != 0 {
            let mut info = G_OBJC_INIT_INFO.load(Relaxed);
            if info == 0 {
                info = crate::mem::ocerz_map_anywhere(0x20, libc::PROT_READ | libc::PROT_WRITE);
                G_OBJC_INIT_INFO.store(info, Relaxed);
            }
            if info != 0 {
                ocerz_st(info, 8, mh);
                let path = if imgpath.is_null() {
                    0
                } else {
                    crate::mem::h2g(imgpath.cast())
                };
                ocerz_st(info + 0x08, 8, path);
                ocerz_st(info + 0x10, 8, mh);
                ocerz_st(info + 0x18, 8, find_section_any(mh, c"__objc_imageinfo".as_ptr()));
                let ia = [info];
                crate::vm::vm_call(vm, init_cb, ia.as_ptr(), 1, stack_top);
                return;
            }
        }

        let mut size = 0;
        let nl = find_section_sz(mh, c"__objc_nlclslist".as_ptr(), &raw mut size);
        let mut i = 0;
        while nl != 0 && i < size / 8 {
            let cls = ld(nl + i * 8, 8) & !0x1;
            i += 1;
            let imp = metaclass_load_imp(cls);
            if imp != 0 {
                let a = [cls, 0];
                crate::vm::vm_call(vm, imp, a.as_ptr(), 2, stack_top);
                if (*vm).exited != 0 {
                    return;
                }
            }
        }
        let mut csize = 0;
        let ncl = find_section_sz(mh, c"__objc_nlcatlist".as_ptr(), &raw mut csize);
        let mut i = 0;
        while ncl != 0 && i < csize / 8 {
            let cat = ld(ncl + i * 8, 8) & !0x1;
            i += 1;
            if in_cache(cat) == 0 {
                continue;
            }
            let imp = load_in_method_list(ld(cat + 0x18, 8));
            if imp != 0 {
                let cls = ld(cat + 0x08, 8);
                let a = [cls, 0];
                ocerz_log!("loadphase:   +load category imp={} cls={}\n", Hx(imp), Hx(cls));
                crate::vm::vm_call(vm, imp, a.as_ptr(), 2, stack_top);
                if (*vm).exited != 0 {
                    return;
                }
            }
        }
    }
}

/// Port of C `mh_copy_uuid` (src/dyldapi.c:2310).
fn mh_copy_uuid(mh: u64, out: u64) -> i32 {
    use crate::mem::{ld, ocerz_st};
    if mh == 0 || out == 0 || crate::mem::addr_readable(mh + 32) == 0 {
        return 0;
    }
    let ncmds = ld(mh + 16, 4) as u32;
    let mut lc = mh + 32;
    let end = lc + ld(mh + 20, 4);
    let mut i = 0;
    while i < ncmds && lc + 8 <= end {
        let cmd = ld(lc, 4) as u32;
        let cmdsize = ld(lc + 4, 4);
        if cmdsize < 8 || lc + cmdsize > end {
            return 0;
        }
        if cmd == crate::macho::LC_UUID && cmdsize >= 24 {
            ocerz_st(out, 8, ld(lc + 8, 8));
            ocerz_st(out + 8, 8, ld(lc + 16, 8));
            return 1;
        }
        lc += cmdsize;
        i += 1;
    }
    0
}

/// Port of C `ocerz_dyldapi_dispatch` (src/dyldapi.c:2330): a guest call into the dyld API trampolines.
///
/// # Safety
///
/// `vm`, `cpu` valid; on a guest thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_dyldapi_dispatch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    use crate::mem::{addr_readable, ld, ocerz_st};
    // SAFETY: per the contract.
    unsafe {
        let off = (*cpu).rip.wrapping_sub(DYLDAPI_LO);

        if crate::m32::M32_ACTIVE.load(Relaxed) != 0 && (*cpu).mode32 != 0 {
            return crate::m32_bridge::m32_trap(vm, cpu);
        }
        if off == BRIDGE_OFF {
            return crate::vdylib::vdylib_dispatch(vm, cpu);
        }
        if env_set!(c"OCERZ_DYLDAPI_TRACE") {
            trace_slot(cpu, off);
        }

        let rdi = (*cpu).gpr[RDI as usize];
        let a0 = (*cpu).gpr[RSI as usize];
        let a1 = (*cpu).gpr[RDX as usize];
        let platform = G_MAIN_BV_PLATFORM.load(Relaxed);
        let (minos, sdk) = (G_MAIN_BV_MINOS.load(Relaxed), G_MAIN_BV_SDK.load(Relaxed));
        let cache = G_CACHE.load(Acquire);
        let closure_at = |idx: u64| closure().get(idx as u32 as usize).copied();
        let result = match off {
            DYLDAPI_NOOP_OFF => 0,
            0x210 => 1,
            0x238 => build_version_at_least(platform, sdk, a0),
            0x240 => build_version_at_least(platform, minos, a0),
            0x188 => sdk.into(),
            0x190 => minos.into(),
            0x178 | 0x180 => {
                let (mut p, mut m, mut s) = (0, 0, 0);
                parse_build_version(a0, &raw mut p, &raw mut m, &raw mut s);
                if off == 0x178 { s.into() } else { m.into() }
            }
            0x3d8 | 0x3e0 => u64::from(if off == 0x3d8 { sdk } else { minos }) << 32 | u64::from(platform),
            0x218 => {
                const BASE: [u8; 13] = [0, 1, 2, 3, 4, 5, 2, 2, 3, 4, 10, 11, 11];
                let p = u64::from(a0 as u32);
                BASE.get(p as usize).map_or(p, |&b| b.into())
            }
            0x1d8 => mh_copy_uuid(a0, a1) as u64,
            0x1e0 => {
                let ok = !cache.is_null() && a0 != 0;
                if ok {
                    ocerz_st(a0, 8, ld((*cache).base + 0x58, 8));
                    ocerz_st(a0 + 8, 8, ld((*cache).base + 0x60, 8));
                }
                ok.into()
            }
            0x2d0 => {
                let mut real = core::ptr::null();
                if a0 != 0 && cache_find_canonical(c_at(a0), &raw mut real) != 0 && !real.is_null() {
                    crate::mem::h2g(real.cast())
                } else {
                    0
                }
            }
            0x278 => 0,
            0x228 | 0x230 => {
                let (mut p, mut m, mut s) = (0, 0, 0);
                parse_build_version(a0, &raw mut p, &raw mut m, &raw mut s);
                build_version_at_least(p, if off == 0x228 { s } else { m }, a1)
            }
            0x198 | 0x1a0 | 0x328 | 0x360 | 0x3c8 | 0x3d0 => 0,
            0x1e8 => (in_cache(a0) != 0 && in_cache(a0.wrapping_add(a1)) != 0).into(),
            0x318 | 0x320 | 0x368 | 0x370 => {
                (*cpu).gpr[RDX as usize] = 0;
                2
            }
            0x290 => return api_register_for_bulk_image_loads(vm, cpu),
            0x2b0 => return api_for_each_objc_protocol(vm, cpu),
            0x2d8 => (a0 != 0 && cache_find_canonical(c_at(a0), core::ptr::null_mut()) != 0).into(),
            0x68 | 0x2e0 => {
                api_dlopen(vm, cpu, off);
                return STEP_OK;
            }
            0x88 => {
                let mut ok = false;
                if a0 != 0 {
                    let host = c_at(a0);
                    ok = cache_find_canonical(host, core::ptr::null_mut()) != 0 || libc::access(host, libc::R_OK) == 0;
                    if getenv(c"OCERZ_DLPATH").is_some() {
                        diag!(
                            "ocerz: dlopen_preflight(\"{}\") -> {}\n",
                            crate::util::cs(host),
                            i32::from(ok)
                        );
                    }
                }
                ok.into()
            }
            0x80 => {
                let addr = if a1 != 0 { crate::dyld::dlsym(a0, c_at(a1)) } else { 0 };
                if getenv(c"OCERZ_DLSYMLOG").is_some() {
                    let sp = (*cpu).gpr[RSP as usize];
                    diag!(
                        "ocerz: DLSYM[{}] handle={} \"{}\" -> {} caller={}\n",
                        libc::getpid(),
                        Hx(a0),
                        text_at(a1),
                        Hx(addr),
                        Hx(if addr_readable(sp) != 0 { ld(sp, 8) } else { 0 })
                    );
                }
                addr
            }
            0x70 => crate::dyld::dlclose(a0) as u64,
            0x78 => crate::dyld::dlerror(),
            0x10 => closure().len() as u64,
            0x18 => closure_at(a0).unwrap_or(0),
            0x20 => closure_at(a0).map_or(0, image_slide),
            0x28 => {
                let idx = a0 as u32;
                if idx == 0 && G_MAIN_PATH.load(Relaxed) != 0 {
                    G_MAIN_PATH.load(Relaxed)
                } else {
                    closure_at(a0).map_or(0, |mh| cache_path_for_mh(cache, mh) as u64)
                }
            }
            0x40 => {
                let v = if a0 != 0 {
                    link_time_library_version(c_at(a0))
                } else {
                    -1
                };
                u64::from(v as u32)
            }
            0x48 => {
                let v = if a0 != 0 { runtime_library_version(c_at(a0)) } else { -1 };
                u64::from(v as u32)
            }
            0x50 => {
                let main = G_MAIN_PATH.load(Relaxed);
                if main == 0 {
                    u64::MAX
                } else {
                    let host = c_at(main);
                    let need = libc::strlen(host) as u32 + 1;
                    let have = if a1 != 0 { ld(a1, 4) as u32 } else { 0 };
                    if a0 != 0 && have >= need {
                        core::ptr::copy(host.cast::<u8>(), crate::mem::g2h(a0).cast::<u8>(), need as usize);
                        0
                    } else {
                        if a1 != 0 {
                            ocerz_st(a1, 4, need.into());
                        }
                        u64::MAX
                    }
                }
            }
            0x160 => image_slide(a0),
            0x168 => closure()
                .iter()
                .copied()
                .find(|&mh| image_holds(mh, a0))
                .map_or(0, |mh| image_name(mh)),
            0x170 => {
                let (pc, info) = (a0, a1);
                let mh = image_for_pc(pc);
                if mh != 0 && info != 0 {
                    let (mut eh_sz, mut cu_sz) = (0, 0);
                    let eh = find_section_sz(mh, c"__eh_frame".as_ptr(), &raw mut eh_sz);
                    let cu = find_section_sz(mh, c"__unwind_info".as_ptr(), &raw mut cu_sz);
                    ocerz_st(info, 8, mh);
                    ocerz_st(info + 0x08, 8, eh);
                    ocerz_st(info + 0x10, 8, if eh != 0 { eh_sz } else { 0 });
                    ocerz_st(info + 0x18, 8, cu);
                    ocerz_st(info + 0x20, 8, if cu != 0 { cu_sz } else { 0 });
                    if getenv(c"OCERZ_UNWLOG").is_some() {
                        diag!(
                            "ocerz: UNWLOG pc={} mh={} eh={} eh_sz={} cu={} cu_sz={}\n",
                            Hx(pc),
                            Hx(mh),
                            Hx(eh),
                            Hx(eh_sz),
                            Hx(cu),
                            Hx(cu_sz)
                        );
                    }
                } else if getenv(c"OCERZ_UNWLOG").is_some() {
                    diag!("ocerz: UNWLOG pc={} mh=0 (no image)\n", Hx(pc));
                }
                (mh != 0).into()
            }
            0x1b0 => image_for_pc(a0),
            0x60 => {
                let (addr, info) = (a0, a1);
                let mh = image_for_pc(addr);
                if mh == 0 || info == 0 {
                    0
                } else {
                    let fname = image_name(mh);
                    let (mut sname, mut saddr) = (0, 0);
                    image_nearest_symbol(mh, addr, &raw mut sname, &raw mut saddr);
                    ocerz_st(info, 8, fname);
                    ocerz_st(info + 0x08, 8, mh);
                    ocerz_st(info + 0x10, 8, sname);
                    ocerz_st(info + 0x18, 8, saddr);
                    1
                }
            }
            0x2f0 => crate::dyld::MAIN_MH.load(Relaxed),
            0x1f8 => {
                if a0 != 0 {
                    ocerz_st(a0, 8, G_CACHE_SIZE.load(Relaxed));
                }
                G_CACHE_START.load(Relaxed)
            }
            0x2a8 => return api_for_each_objc_class(vm, cpu),
            0x358 => return api_objc_register_callbacks(vm, cpu),
            0x378 => {
                const KINDS: [&core::ffi::CStr; 21] = [
                    c"__swift5_protos",
                    c"__swift5_proto",
                    c"__swift5_types",
                    c"__swift5_replace",
                    c"__swift5_replac2",
                    c"__swift5_acfuncs",
                    c"__objc_imageinfo",
                    c"__objc_selrefs",
                    c"__objc_msgrefs",
                    c"__objc_classrefs",
                    c"__objc_superrefs",
                    c"__objc_protorefs",
                    c"__objc_classlist",
                    c"__objc_nlclslist",
                    c"__objc_stublist",
                    c"__objc_catlist",
                    c"__objc_catlist2",
                    c"__objc_nlcatlist",
                    c"__objc_protolist",
                    c"__objc_fork_ok",
                    c"__objc_rawisa",
                ];
                let mh = a0;
                let kind = (*cpu).gpr[RCX as usize];
                let (mut addr, mut size) = (0, 0);
                let start = G_CACHE_START.load(Relaxed);
                let hash = G_CLOSURE_HASH.load(Acquire);
                let is_swift_kind = kind <= 5;
                let is_load_marker = kind == 13 || kind == 17;
                let is_late_catlist = (kind == 15 || kind == 16)
                    && mh >= start
                    && !hash.is_null()
                    && set_has(hash, G_CLOSURE_HASH_MASK.load(Relaxed), mh) == 0
                    && getenv(c"OCERZ_NO_LATE_CATLIST").is_none();
                let name = KINDS.get(kind as usize);
                if let Some(name) = name {
                    if mh != 0 && (is_swift_kind || is_load_marker || is_late_catlist || mh < start) {
                        addr = find_section_sz(mh, name.as_ptr(), &raw mut size);
                    }
                }
                if getenv(c"OCERZ_SECLOG").is_some() {
                    diag!(
                        "ocerz: SECINFO mh={} kind={kind} ({}) -> addr={} size={}\n",
                        Hx(mh),
                        name.map_or("?", |n| n.to_str().unwrap_or("?")),
                        Hx(addr),
                        Hx(size)
                    );
                }
                (*cpu).gpr[RDX as usize] = size;
                addr
            }
            0x308 => {
                let clsopt = G_CLSOPT.load(Relaxed);
                if clsopt != 0 { r32(at(clsopt + 8)).into() } else { 0 }
            }
            0x3a8 => G_HEADEROPT_RW.load(Relaxed),
            0x2a0 => {
                let result = if a0 != 0 { selpool_canonical(c_at(a0)) } else { 0 };
                if result == 0 && a0 != 0 && getenv(c"OCERZ_SELLOG").is_some() {
                    diag!("ocerz: SELMISS \"{}\"\n", text_at(a0));
                }
                result
            }
            0x3b0 => G_HEADEROPT_RO.load(Relaxed),
            0x438 => return api_lazy_load(vm, cpu),
            0x450 => {
                (*cpu).gpr[RDX as usize] = 0;
                0
            }
            _ => {
                ocerz_log!(
                    "dyldapi: unimplemented vtable slot +{} (this={} a0={} a1={} a2={} caller={})\n",
                    Hx(off),
                    Hx(rdi),
                    Hx(a0),
                    Hx(a1),
                    Hx((*cpu).gpr[RCX as usize]),
                    Hx(ld((*cpu).gpr[RSP as usize], 8))
                );
                (*cpu).gpr[RDX as usize] = 0;
                0
            }
        };
        api_return(cpu, result);
    }
    STEP_OK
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

/// `OCERZ_STEP_OK` as the dispatcher returns it.
const STEP_OK: i32 = crate::interp::STEP_OK as i32;

/// `LC_VERSION_MIN_MACOSX`.
const LC_VERSION_MIN_MACOSX: u32 = 0x24;

/// `LC_LAZY_LOAD_DYLIB_INFO`.
const LC_LAZY_LOAD_DYLIB_INFO: u32 = 0x3a;

/// `DYLIB_USE_MARKER`.
const DYLIB_USE_MARKER: u32 = 0x1a74_1800;

/// `DYLIB_USE_REEXPORT`.
const DYLIB_USE_REEXPORT: u32 = 0x02;

/// `DYLIB_USE_DELAYED_INIT`.
const DYLIB_USE_DELAYED_INIT: u32 = 0x08;

/// The host view of guest address `a`.
fn at(a: u64) -> *const u8 {
    crate::mem::g2h(a).cast::<u8>().cast_const()
}

/// The guest C string at `a` as a C string pointer.
fn c_at(a: u64) -> *const c_char {
    at(a).cast()
}

/// The guest C string at `a` as text, `(null)` for 0.
fn text_at(a: u64) -> std::borrow::Cow<'static, str> {
    if a == 0 {
        return std::borrow::Cow::Borrowed("(null)");
    }
    // SAFETY: `a` is the guest address of a NUL-terminated string.
    unsafe { crate::util::cs(c_at(a)) }
}

/// A C string as text, `?` for null.
///
/// # Safety
///
/// `p` null or a C string.
unsafe fn text_or_q(p: *const c_char) -> std::borrow::Cow<'static, str> {
    // SAFETY: per the contract.
    if p.is_null() {
        std::borrow::Cow::Borrowed("?")
    } else {
        unsafe { crate::util::cs(p) }
    }
}

/// Unaligned little-endian u32 at `p`.
///
/// # Safety
///
/// Four bytes readable at `p`.
unsafe fn r32(p: *const u8) -> u32 {
    // SAFETY: per the contract.
    unsafe { p.cast::<u32>().read_unaligned() }
}

/// Unaligned u64 at `p`.
///
/// # Safety
///
/// Eight bytes readable at `p`.
unsafe fn r64(p: *const u8) -> u64 {
    // SAFETY: per the contract.
    unsafe { p.cast::<u64>().read_unaligned() }
}

/// The 64-bit Mach-O header at guest `mh`, if one is there.
///
/// # Safety
///
/// `mh` 0 or mapped.
unsafe fn header(mh: u64) -> Option<*const MachHeader64> {
    if mh == 0 {
        return None;
    }
    let h = crate::mem::g2h(mh).cast::<MachHeader64>().cast_const();
    // SAFETY: per the contract.
    (unsafe { (*h).magic } == MH_MAGIC_64).then_some(h)
}

/// The load commands of `h`, each with its address.
///
/// # Safety
///
/// `h` a mapped header with its load commands.
unsafe fn commands(h: *const MachHeader64) -> impl Iterator<Item = (LoadCommand, *const u8)> {
    // SAFETY: per the contract.
    let (n, mut lc) = unsafe { ((*h).ncmds, h.add(1).cast::<u8>()) };
    (0..n).map(move |_| {
        // SAFETY: per the contract.
        let l = unsafe { lc.cast::<LoadCommand>().read_unaligned() };
        let here = lc;
        lc = lc.wrapping_add(l.cmdsize as usize);
        (l, here)
    })
}

/// The segment command at `lc`.
///
/// # Safety
///
/// `lc` an LC_SEGMENT_64 command.
unsafe fn segment(lc: *const u8) -> SegmentCommand64 {
    // SAFETY: per the contract.
    unsafe { lc.cast::<SegmentCommand64>().read_unaligned() }
}

/// Whether `l` is a command naming a library the image links.
fn links_library(cmd: u32) -> bool {
    use crate::macho::{LC_LOAD_DYLIB, LC_LOAD_UPWARD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB};
    matches!(
        cmd,
        LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB | LC_LOAD_UPWARD_DYLIB
    )
}

/// The closure so far.
fn closure() -> &'static [u64] {
    let p = G_CLOSURE_MH.load(Acquire);
    if p.is_null() {
        return &[];
    }
    // SAFETY: the array never moves and its first `G_CLOSURE_N` entries are written.
    unsafe { core::slice::from_raw_parts(p, G_CLOSURE_N.load(Acquire) as usize) }
}

/// The current version of the dylib command `cmd` of the image at `mh` whose name matches `library_name`; the last one
/// when `last`.
///
/// # Safety
///
/// `h` a mapped header, `library_name` a C string.
unsafe fn library_version(
    h: *const MachHeader64,
    wanted: impl Fn(u32) -> bool,
    library_name: *const c_char,
    last: bool,
) -> Option<i32> {
    let mut result = None;
    // SAFETY: per the contract; every command is checked against sizeofcmds before it is read.
    unsafe {
        let mut lc = h.add(1).cast::<u8>();
        let end = lc.add((*h).sizeofcmds as usize);
        for _ in 0..(*h).ncmds {
            let left = end.offset_from(lc) as usize;
            if left < size_of::<LoadCommand>() {
                break;
            }
            let l = lc.cast::<LoadCommand>().read_unaligned();
            let size = l.cmdsize as usize;
            if size < size_of::<LoadCommand>() || left < size {
                break;
            }
            // struct dylib_command is 24 bytes: name offset at 8, current version at 16
            if wanted(l.cmd) && size >= 24 {
                let name_off = r32(lc.add(8)) as usize;
                if name_off < size {
                    let name = core::slice::from_raw_parts(lc.add(name_off), size - name_off);
                    if name.contains(&0) && dylib_name_matches(name.as_ptr().cast(), library_name) != 0 {
                        result = Some(r32(lc.add(16)) as i32);
                        if !last {
                            break;
                        }
                    }
                }
            }
            lc = lc.add(size);
        }
    }
    result
}

/// Where `mh` starts in a set of `mask + 1` slots.
fn set_slot(mh: u64, mask: u32) -> u32 {
    (mh.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as u32 & mask
}

/// Walks the closure of `root` onto the end of the closure.
///
/// # Safety
///
/// `cache` valid, the closure arrays allocated.
unsafe fn closure_walk(cache: *mut Cache, root: u64) {
    // SAFETY: per the contract.
    let n = unsafe {
        image_closure_walk(
            cache,
            root,
            G_CLOSURE_MH.load(Acquire),
            G_CLOSURE_N.load(Acquire),
            G_CLOSURE_CAP.load(Relaxed),
            G_CLOSURE_HASH.load(Acquire),
            G_CLOSURE_HASH_MASK.load(Relaxed),
        )
    };
    G_CLOSURE_N.store(n, Release);
}

/// Calls `ocerz_dlopen_from` from a dyld API slot, keeping the caller's registers.
///
/// # Safety
///
/// `vm`, `cpu` valid; on a guest thread.
unsafe fn slot_dlopen(vm: *mut Vm, cpu: *mut Cpu, path: *const c_char, mode: i32, caller: Option<u64>) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let saved = cpu.read();
        let h = match caller {
            Some(c) => crate::dyld::dlopen_from(vm, path, mode, c),
            None => crate::dyld::dlopen(vm, path, mode),
        };
        crate::vm::cpu_restore_saved(cpu, &raw const saved);
        if (*vm).jit_ordered_required.load(Relaxed) != 0 {
            (*cpu).ras_top = 0;
        }
        h
    }
}

/// The guest array of `struct _dyld_objc_notify_mapped_info` for a batch of (header, path, image info).
fn objc_infos(batch: &[(u64, u64, u64)]) -> u64 {
    use crate::mem::ocerz_st;
    let infos = crate::mem::ocerz_map_anywhere(batch.len() as u64 * 0x20, libc::PROT_READ | libc::PROT_WRITE);
    if infos != 0 {
        for (k, &(mh, path, ii)) in batch.iter().enumerate() {
            let e = infos + k as u64 * 0x20;
            ocerz_st(e, 8, mh);
            ocerz_st(e + 0x08, 8, path);
            ocerz_st(e + 0x10, 8, mh);
            ocerz_st(e + 0x18, 8, ii);
        }
    }
    infos
}

/// OCERZ_HINFO_PRESET: marks the named images loaded in the header optimization table.
///
/// # Safety
///
/// `want` a C string.
unsafe fn hinfo_preset(want: &[u8]) {
    use crate::mem::{ld, ocerz_st};
    let ro = G_HEADEROPT_RO.load(Relaxed);
    let rw = G_HEADEROPT_RW.load(Relaxed);
    if ro == 0 || rw == 0 {
        return;
    }
    // SAFETY: the tables are in the mapped cache.
    unsafe {
        let (rocnt, roent) = (r32(at(ro)), r32(at(ro + 4)));
        let (rwcnt, rwent) = (r32(at(rw)), r32(at(rw + 4)));
        let mut set = 0;
        if roent != 0 && rwent != 0 {
            for i in 0..rocnt.min(rwcnt) {
                let e = ro + 8 + u64::from(i) * u64::from(roent);
                let mh = e.wrapping_add(ld(e, 8));
                let p = cache_path_for_mh(G_CACHE.load(Acquire), mh);
                if p.is_null() || (!want.is_empty() && !cstr_bytes(p).windows(want.len()).any(|w| w == want)) {
                    continue;
                }
                let rwe = rw + 8 + u64::from(i) * u64::from(rwent);
                ocerz_st(rwe, 8, ld(rwe, 8) | 1);
                diag!("ocerz: HINFO PRESET idx={i} {}\n", crate::util::cs(p));
                set += 1;
            }
        }
        diag!("ocerz: HINFO PRESET set {set} image(s)\n");
    }
}

/// The fields of a cache string hash table and the slot `key` hashes to, if the check byte matches.
struct HashSlot {
    stroffs: u64,
    capacity: u64,
    h: u64,
}

/// The slot of the table at `table` for `key`.
///
/// # Safety
///
/// `table` a string hash table of the mapped cache, `key` non-empty.
unsafe fn hash_slot(table: u64, key: &[u8]) -> Option<HashSlot> {
    // SAFETY: per the contract.
    unsafe {
        let t = at(table);
        let capacity = r32(t.add(4));
        let shift = r32(t.add(12));
        let mask = r32(t.add(16));
        let salt = r64(t.add(24));
        if capacity == 0 || capacity > 0x100_0000 {
            return None;
        }
        let val = clshash_lookup8(key.as_ptr(), key.len(), salt);
        let off_tab = 0x420u64;
        let off_check = off_tab + u64::from(mask) + 1;
        let stroffs = off_check + u64::from(capacity);
        let tab = *t.add((off_tab + (val & u64::from(mask))) as usize);
        let scr = r32(t.add(0x20 + tab as usize * 4));
        let h = (if shift >= 64 { 0 } else { (val >> shift) as u32 }) ^ scr;
        if h >= capacity {
            return None;
        }
        let check = (key[0] & 0x7) << 5 | (key.len() as u8 & 0x1f);
        if *t.add((off_check + u64::from(h)) as usize) != check {
            return None;
        }
        Some(HashSlot {
            stroffs,
            capacity: capacity.into(),
            h: h.into(),
        })
    }
}

/// The string of the built selector index equal to `want`.
///
/// # Safety
///
/// `want` a C string.
unsafe fn selidx_find(want: *const c_char) -> u64 {
    let idx = G_SELIDX.load(Acquire);
    if idx.is_null() {
        return 0;
    }
    let cap = G_SELIDX_CAP.load(Relaxed);
    // SAFETY: per the contract; the index has `cap` slots, some empty.
    unsafe {
        let mut h = selhash(want, libc::strlen(want)) as u32 & (cap - 1);
        while !(*idx.add(h as usize)).is_null() {
            let s = *idx.add(h as usize);
            if libc::strcmp(s, want) == 0 {
                return s as u64;
            }
            h = (h + 1) & (cap - 1);
        }
    }
    0
}

/// Calls the block of a for_each slot with (object, loaded, stop); true to go on.  `Err` when the guest exited.
///
/// # Safety
///
/// `vm` valid; on a guest thread.
unsafe fn call_for_each(vm: *mut Vm, invoke: u64, block: u64, obj: u64, loaded: u64, sp: u64) -> Result<bool, ()> {
    let scratch = G_BLOCK_SCRATCH.load(Relaxed);
    let args = [block, obj, loaded, scratch];
    // SAFETY: per the contract.
    unsafe {
        crate::vm::vm_call(vm, invoke, args.as_ptr(), 4, sp);
        if (*vm).exited != 0 {
            return Err(());
        }
    }
    Ok(crate::mem::ld(scratch, 1) & 1 == 0)
}

/// Returns 0 from a for_each slot to the caller saved before the block calls.
///
/// # Safety
///
/// `cpu` valid.
unsafe fn finish_for_each(cpu: *mut Cpu, caller_ret: u64, ret_rsp: u64) {
    // SAFETY: per the contract.
    unsafe {
        (*cpu).rip = caller_ret;
        (*cpu).gpr[RSP as usize] = ret_rsp;
        (*cpu).gpr[RAX as usize] = 0;
    }
}

/// The entries of the cache's method list at `ml`: (entry address, name pointer, whether relative).
fn method_entries(ml: u64) -> impl Iterator<Item = (u64, u64, bool)> {
    let (mut count, mut entsize, mut rel) = (0, 0, false);
    if in_cache(ml) != 0 {
        let ef = crate::mem::ld(ml, 4) as u32;
        count = crate::mem::ld(ml + 4, 4) as u32;
        entsize = ef & 0xfffc;
        rel = ef & 0x8000_0000 != 0;
        if count == 0 || count > 65536 || entsize == 0 || entsize > 64 {
            count = 0;
        }
    }
    let pool = G_SEL_POOL.load(Relaxed);
    (0..count).map(move |i| {
        let ent = ml + 8 + u64::from(i) * u64::from(entsize);
        let name = if rel {
            pool.wrapping_add(i64::from(crate::mem::ld(ent, 4) as u32 as i32) as u64)
        } else {
            crate::mem::ld(ent, 8)
        };
        (ent, name, rel)
    })
}

/// The implementation a method entry names.
fn method_imp(ent: u64, rel: bool) -> u64 {
    if rel {
        (ent + 8).wrapping_add(i64::from(crate::mem::ld(ent + 8, 4) as u32 as i32) as u64)
    } else {
        crate::mem::ld(ent + 16, 8)
    }
}

/// Whether the guest C string at `p` is `want`.
fn name_is(p: u64, want: &[u8]) -> bool {
    // SAFETY: method names are NUL-terminated strings of the cache.
    p != 0 && unsafe { cstr_bytes(c_at(p)) } == want
}

/// The metaclass and data pointer of a class.
fn class_meta_data(cls: u64) -> (u64, u64) {
    let meta = crate::mem::ld(cls, 8) & 0x0000_7fff_ffff_fff8;
    (meta, crate::mem::ld(meta + 0x20, 8) & !0x7)
}

/// The guest path the dyld APIs report for the image at `mh`.
///
/// # Safety
///
/// `G_CACHE` valid.
unsafe fn image_name(mh: u64) -> u64 {
    if mh == crate::dyld::MAIN_MH.load(Relaxed) {
        return G_MAIN_PATH.load(Relaxed);
    }
    // SAFETY: per the contract.
    unsafe { cache_path_for_mh(G_CACHE.load(Acquire), mh) as u64 }
}

/// Whether `addr` lies in a segment of the image at `mh`.
///
/// # Safety
///
/// `mh` mapped.
unsafe fn image_holds(mh: u64, addr: u64) -> bool {
    // SAFETY: per the contract.
    unsafe {
        let Some(h) = header(mh) else { return false };
        let slide = image_slide(mh);
        commands(h).any(|(l, lc)| {
            l.cmd == LC_SEGMENT_64 && {
                let s = segment(lc);
                let lo = s.vmaddr.wrapping_add(slide);
                s.vmsize != 0 && addr >= lo && addr < lo + s.vmsize
            }
        })
    }
}

/// OCERZ_DYLDAPI_TRACE: each arrival in the table with its arguments and caller.
///
/// # Safety
///
/// `cpu` valid.
unsafe fn trace_slot(cpu: *const Cpu, off: u64) {
    use crate::mem::{addr_readable, ld};
    // SAFETY: per the contract.
    let (a1, a2, sp) = unsafe {
        (
            (*cpu).gpr[RSI as usize],
            (*cpu).gpr[RDX as usize],
            (*cpu).gpr[RSP as usize],
        )
    };
    let mut s = String::new();
    let mut k = 0;
    while k < 95 && a1 != 0 && addr_readable(a1 + k) != 0 {
        let ch = ld(a1 + k, 1) as u8;
        if !(0x20..=0x7e).contains(&ch) {
            if ch != 0 {
                s.clear();
            }
            break;
        }
        s.push(ch.into());
        k += 1;
    }
    diag!(
        "ocerz: DYLDAPI +{} a1={} a2={} caller={}{}{s}\n",
        Hx(off),
        Hx(a1),
        Hx(a2),
        Hx(if addr_readable(sp) != 0 { ld(sp, 8) } else { 0 }),
        if s.is_empty() { "" } else { " a1-string=" }
    );
}

/// The dlopen slots, +0x68 and +0x2e0.
///
/// # Safety
///
/// `vm`, `cpu` valid; on a guest thread.
unsafe fn api_dlopen(vm: *mut Vm, cpu: *mut Cpu, off: u64) {
    use crate::mem::{addr_readable, ld};
    // SAFETY: per the contract.
    unsafe {
        let pathg = (*cpu).gpr[RSI as usize];
        let mode = (*cpu).gpr[RDX as usize];
        let host = if pathg != 0 { c_at(pathg) } else { core::ptr::null() };
        if let Some(want) = getenv(c"OCERZ_DLBT") {
            let want = want.to_bytes();
            if !host.is_null() && (want.is_empty() || cstr_bytes(host).windows(want.len()).any(|w| w == want)) {
                diag!("ocerz: DLBT dlopen(\"{}\") caller-chain:", crate::util::cs(host));
                let mut fp = (*cpu).gpr[RBP as usize];
                let mut d = 0;
                while d < 14 && fp >= 0x3_0000_0000 {
                    diag!(" {}", Hx(ld(fp + 8, 8)));
                    let nf = ld(fp, 8);
                    if nf <= fp {
                        break;
                    }
                    fp = nf;
                    d += 1;
                }
                diag!("\n");
            }
        }
        let sp = (*cpu).gpr[RSP as usize];
        let caller = if off == 0x2e0 {
            (*cpu).gpr[RCX as usize]
        } else if addr_readable(sp) != 0 {
            ld(sp, 8)
        } else {
            0
        };
        let h = slot_dlopen(vm, cpu, host, mode as i32, Some(caller));
        if (*vm).exited == 0 {
            api_return(cpu, h);
        }
    }
}
