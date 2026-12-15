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

/// C `static const char *const[2] g_cache_dirs` (src/cache.c:114).
const G_CACHE_DIRS: [&core::ffi::CStr; 2] = [
    c"/System/Volumes/Preboot/Cryptexes/Rosetta/System/Library/dyld/",
    c"/System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld/",
];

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
/// `p` readable for 4 bytes.
unsafe fn rd32(p: *const u8) -> u32 {
    // SAFETY: per the contract.
    unsafe { p.cast::<u32>().read_unaligned() }
}

/// Port of C `rd64` (src/cache.c:131).
///
/// # Safety
///
/// `p` readable for 8 bytes.
unsafe fn rd64(p: *const u8) -> u64 {
    // SAFETY: per the contract.
    unsafe { p.cast::<u64>().read_unaligned() }
}

/// Port of C `uleb` (src/cache.c:138).
///
/// # Safety
///
/// `*pp..end` readable.
unsafe fn uleb(pp: *mut *const u8, end: *const u8) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let mut v = 0u64;
        let mut shift = 0u32;
        let mut p = *pp;
        while p < end {
            let b = *p;
            p = p.add(1);
            v |= u64::from(b & 0x7f).wrapping_shl(shift);
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        *pp = p;
        v
    }
}

/// Port of C `subcache_f2a` (src/cache.c:154): a file offset's address, from the mapping records.
///
/// # Safety
///
/// `hdr` holds the records.
unsafe fn subcache_f2a(hdr: *const u8, rec_off: u32, rec_cnt: u32, foff: u64) -> u64 {
    for i in 0..rec_cnt {
        // SAFETY: per the contract.
        let (a, s, fo) = unsafe {
            let m = hdr.add(rec_off as usize + i as usize * 56);
            (rd64(m), rd64(m.add(8)), rd64(m.add(16)))
        };
        if foff >= fo && foff < fo + s {
            return a + (foff - fo);
        }
    }
    0
}

/// Port of C `rebase_chain_v2` (src/cache.c:165): one chain of a page's v2 slide fixups.
fn rebase_chain_v2(page_base: u64, page_end: u64, start4: u16, cache_base: u64, delta_mask: u64, delta_shift: i32) {
    let value_mask = !delta_mask;
    let mut cur = page_base + u64::from(start4) * 4;
    loop {
        if cur < page_base || cur + 8 > page_end {
            break;
        }
        let loc = cur as *mut u64;
        // SAFETY: the page is mapped writable by the caller.
        let raw = unsafe { loc.read_unaligned() };
        let mut value = raw & value_mask;
        if value != 0 {
            value = value.wrapping_add(cache_base);
        }
        let delta = (raw & delta_mask) >> delta_shift;
        // SAFETY: as above.
        unsafe { loc.write_unaligned(value) };
        if delta == 0 {
            break;
        }
        cur += delta;
    }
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
    if s < 64 {
        std::thread::yield_now();
    } else {
        let ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: if s < 512 { 200_000 } else { 2_000_000 },
        };
        // SAFETY: nanosleep(2).
        unsafe { libc::nanosleep(&raw const ts, core::ptr::null_mut()) };
    }
}

/// Port of C `lazy_lock` (src/cache.c:214): a spin lock a fault handler can take.
fn lazy_lock() {
    let mut s = 0;
    while G_LAZY_LOCK.swap(1, Acquire) != 0 {
        lazy_backoff(s);
        s += 1;
    }
}

/// Port of C `lazy_unlock` (src/cache.c:220).
fn lazy_unlock() {
    G_LAZY_LOCK.store(0, Release);
}

/// Port of C `rebase_page_v2` (src/cache.c:225): a page's slide fixups, from the slide info's page starts and
/// extras.
///
/// # Safety
///
/// `si` the slide info; the page mapped writable.
unsafe fn rebase_page_v2(page_base: u64, page_size: u64, pg: u32, cache_base: u64, si: *const u8) {
    // SAFETY: per the contract.
    unsafe {
        let ps_off = rd32(si.add(8));
        let ps_cnt = rd32(si.add(12));
        let pe_off = rd32(si.add(16));
        let pe_cnt = rd32(si.add(20));
        let delta_mask = rd64(si.add(24));
        let delta_shift = delta_mask.trailing_zeros() as i32 - 2;
        let page_starts = si.add(ps_off as usize);
        let page_extras = si.add(pe_off as usize);
        if pg >= ps_cnt {
            return;
        }
        let rd16 = |p: *const u8, i: usize| u16::from(*p.add(i * 2)) | (u16::from(*p.add(i * 2 + 1)) << 8);
        let start = rd16(page_starts, pg as usize);
        if start == 0x4000 {
            return;
        }
        let page_end = page_base + page_size;
        if start & 0x8000 != 0 {
            for idx in u32::from(start & 0x3fff)..pe_cnt {
                let e = rd16(page_extras, idx as usize);
                rebase_chain_v2(page_base, page_end, e & 0x3fff, cache_base, delta_mask, delta_shift);
                if e & 0x8000 != 0 {
                    break;
                }
            }
        } else {
            rebase_chain_v2(page_base, page_end, start, cache_base, delta_mask, delta_shift);
        }
    }
}

/// C `LAZY_SEEN_MAX` (src/cache.c:252).
const LAZY_SEEN_MAX: u64 = 32768u64;

/// C `static uint64_t[32768] g_lazy_seen` (src/cache.c:253).
static G_LAZY_SEEN: crate::util::RacyCell<[u64; 32768]> =
    // SAFETY: all-zero bytes are a valid `[u64; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static size_t g_lazy_seen_n` (src/cache.c:254).
static G_LAZY_SEEN_N: AtomicUsize = AtomicUsize::new(0);

/// Port of C `ocerz_cache_lazy_pages` (src/cache.c:256): the pages this process filled in, in order.
///
/// # Safety
///
/// `out` writable.
pub unsafe fn cache_lazy_pages(out: *mut *const u64) -> usize {
    // SAFETY: per the contract.
    unsafe { *out = G_LAZY_SEEN.get().cast::<u64>() };
    G_LAZY_SEEN_N.load(Acquire)
}

/// Port of C `ocerz_cache_lazy_fault` (src/cache.c:262): the first touch of a lazily mapped cache page: it is
/// read and rebased into a scratch page that is remapped over it in one step, so another thread never sees it
/// half done; a second fault on the same page in a row is not this one's (returns 0).
pub fn cache_lazy_fault(addr: usize) -> i32 {
    thread_local! {
        static LAST_RETRY: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }
    let hp: u64 = 0x4000;
    for i in 0..G_N_LAZY.load(Acquire) as usize {
        let l = lazy()[i];
        if (addr as u64).wrapping_sub(l.addr) >= l.size {
            continue;
        }
        let off = (addr as u64 - l.addr) & !(hp - 1);
        let hidx = (off / hp) as usize;
        let page = (l.addr + off) as usize;
        // SAFETY: `done` holds one byte per host page of the region; it is changed under the lazy lock.
        let done = unsafe { l.done.add(hidx) };
        let mut s = 0;
        loop {
            lazy_lock();
            // SAFETY: as above.
            if unsafe { *done } != 2 {
                break;
            }
            lazy_unlock();
            lazy_backoff(s);
            s += 1;
        }
        // SAFETY: as above.
        if unsafe { *done } != 0 {
            let again = LAST_RETRY.get() == page;
            LAST_RETRY.set(page);
            lazy_unlock();
            return if again { 0 } else { 1 };
        }
        LAST_RETRY.set(0);
        // SAFETY: as above.
        unsafe { *done = 2 };
        G_LAZY_INFLIGHT.fetch_add(1, Relaxed);
        lazy_unlock();
        let base = l.addr + off;
        let per = (hp / u64::from(l.page_size)) as u32;
        let mut installed = false;
        let no_remap = cached!(bool, getenv(c"OCERZ_NO_LAZY_REMAP").is_some());
        let anon = || {
            // SAFETY: a fresh private anonymous mapping.
            unsafe {
                libc::mmap(
                    core::ptr::null_mut(),
                    hp as usize,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANON,
                    -1,
                    0,
                )
            }
        };
        // SAFETY: the scratch page is this call's; the region's page is replaced whole by mach_vm_remap.
        unsafe {
            let tmp = if l.fd >= 0 && !no_remap {
                anon()
            } else {
                libc::MAP_FAILED
            };
            if tmp != libc::MAP_FAILED {
                let got = libc::pread(l.fd, tmp, hp as usize, (l.foff + off) as libc::off_t);
                if got > 0 {
                    lazy_rebase_host_page(&l, base, tmp as u64, per);
                    let mut dst: mach2::vm_types::mach_vm_address_t = base;
                    let (mut curp, mut maxp) = (0, 0);
                    let kr = mach2::vm::mach_vm_remap(
                        mach2::traps::mach_task_self(),
                        &raw mut dst,
                        hp,
                        0,
                        mach2::vm_statistics::VM_FLAGS_FIXED | mach2::vm_statistics::VM_FLAGS_OVERWRITE,
                        mach2::traps::mach_task_self(),
                        tmp as u64,
                        0,
                        &raw mut curp,
                        &raw mut maxp,
                        mach2::vm_inherit::VM_INHERIT_DEFAULT,
                    );
                    if kr == mach2::kern_return::KERN_SUCCESS && dst == base {
                        libc::mprotect(base as *mut c_void, hp as usize, l.final_prot);
                        installed = true;
                    }
                    if getenv(c"OCERZ_LAZYCHECK").is_some() && kr == mach2::kern_return::KERN_SUCCESS {
                        let chk = anon();
                        if chk != libc::MAP_FAILED
                            && libc::pread(l.fd, chk, hp as usize, (l.foff + off) as libc::off_t) == got
                        {
                            lazy_rebase_host_page(&l, base, chk as u64, per);
                            let rc = libc::memcmp(chk, base as *const c_void, got as usize);
                            diag!(
                                "ocerz: LAZYCHECK[{}] page={} region={} off={} got={} {}\n",
                                libc::getpid(),
                                Hx(base),
                                i,
                                Hx(off),
                                got,
                                if rc != 0 { "MISMATCH" } else { "ok" }
                            );
                        }
                        if chk != libc::MAP_FAILED {
                            libc::munmap(chk, hp as usize);
                        }
                    }
                }
                libc::munmap(tmp, hp as usize);
            }
            if !installed {
                libc::mprotect(base as *mut c_void, hp as usize, libc::PROT_READ | libc::PROT_WRITE);
                lazy_rebase_host_page(&l, base, base, per);
                if l.final_prot != libc::PROT_READ | libc::PROT_WRITE {
                    libc::mprotect(base as *mut c_void, hp as usize, l.final_prot);
                }
            }
        }
        lazy_lock();
        // SAFETY: as above.
        unsafe { *done = 1 };
        G_LAZY_INFLIGHT.fetch_sub(1, Relaxed);
        let n = G_LAZY_SEEN_N.load(Relaxed);
        if (n as u64) < LAZY_SEEN_MAX {
            // SAFETY: under the lazy lock; `n` below the array's length.
            unsafe { (*G_LAZY_SEEN.get())[n] = page as u64 };
            G_LAZY_SEEN_N.store(n + 1, Release);
        }
        lazy_unlock();
        return 1;
    }
    0
}

/// Port of C `ocerz_cache_prefork` (src/cache.c:359): no page half filled in across a fork; the lock is held
/// through it.
pub fn cache_prefork() {
    let mut s = 0;
    loop {
        lazy_lock();
        if G_LAZY_INFLIGHT.load(Relaxed) == 0 {
            return;
        }
        lazy_unlock();
        lazy_backoff(s);
        s += 1;
    }
}

/// Port of C `ocerz_cache_postfork` (src/cache.c:369).
pub fn cache_postfork() {
    lazy_unlock();
}

/// Port of C `ocerz_cache_lazy_region` (src/cache.c:374).
pub fn cache_lazy_region(addr: usize) -> i32 {
    let n = G_N_LAZY.load(Acquire) as usize;
    i32::from(lazy()[..n].iter().any(|l| (addr as u64).wrapping_sub(l.addr) < l.size))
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
static G_CMAP_LO: AtomicU64 = AtomicU64::new(u64::MAX);

// TODO(port): initializer at src/cache.c:390
/// C `static uint64_t g_cmap_hi` (src/cache.c:390).
static G_CMAP_HI: AtomicU64 = AtomicU64::new(0);

/// C `static volatile int g_any_watch` (src/cache.c:391).
static G_ANY_WATCH: AtomicI32 = AtomicI32::new(0);

/// Port of C `cmap_find` (src/cache.c:393).
fn cmap_find(addr: usize) -> i32 {
    let (lo, hi) = (G_CMAP_LO.load(Relaxed), G_CMAP_HI.load(Relaxed));
    if (addr as u64).wrapping_sub(lo) >= hi.wrapping_sub(lo) {
        return -1;
    }
    let n = G_N_CMAP.load(Acquire) as usize;
    cmap()[..n]
        .iter()
        .position(|m| (addr as u64).wrapping_sub(m.addr) < m.size)
        .map_or(-1, |i| i as i32)
}

/// Port of C `ocerz_cache_region` (src/cache.c:401).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_cache_region(addr: usize) -> i32 {
    i32::from(cmap_find(addr) >= 0)
}

/// Port of C `ocerz_cache_text` (src/cache.c:407): whether [lo, hi) lies in one of the cache's code regions
/// (inside), or meets any (else).
pub fn cache_text(lo: u64, hi: u64, inside: i32) -> i32 {
    if hi <= lo {
        return 0;
    }
    let n = G_N_CMAP.load(Acquire) as usize;
    i32::from(cmap()[..n].iter().filter(|m| m.text != 0).any(|m| {
        let (a, b) = (m.addr, m.addr + m.size);
        if inside != 0 {
            lo >= a && hi <= b
        } else {
            lo < b && hi > a
        }
    }))
}

/// Port of C `watch_slot` (src/cache.c:421): a region page's write-watch byte, its array made on first need.
///
/// # Safety
///
/// The returned byte is shared: access it atomically.
unsafe fn watch_slot(addr: usize, alloc: i32) -> *mut u8 {
    use crate::mem::HOST_PAGE_SIZE;
    let i = cmap_find(addr);
    if i < 0 {
        return core::ptr::null_mut();
    }
    let m = &mut cmap()[i as usize];
    // SAFETY: the field is only accessed atomically.
    let slot = unsafe { core::sync::atomic::AtomicPtr::from_ptr(&raw mut m.watch) };
    let mut w = slot.load(Acquire);
    if w.is_null() {
        if alloc == 0 {
            return core::ptr::null_mut();
        }
        let n = m.size.div_ceil(HOST_PAGE_SIZE) as usize;
        // SAFETY: calloc(3).
        w = unsafe { libc::calloc(n, 1).cast() };
        if w.is_null() {
            return w;
        }
        if let Err(had) = slot.compare_exchange(core::ptr::null_mut(), w, Release, Acquire) {
            // SAFETY: ours, never published.
            unsafe { libc::free(w.cast()) };
            w = had;
        }
    }
    // SAFETY: inside the array, one byte per host page of the region.
    unsafe { w.add(((addr as u64 - m.addr) / HOST_PAGE_SIZE) as usize) }
}

/// Port of C `ocerz_cache_protect` (src/cache.c:441): the guest's mprotect of cache pages: never executable on
/// the host, and pages made writable are watched.
pub fn cache_protect(addr: usize, len: u64, prot: i32) -> i32 {
    use crate::mem::HOST_PAGE_SIZE as HP;
    let lo = addr as u64 & !(HP - 1);
    let hi = (addr as u64 + len + HP - 1) & !(HP - 1);
    if hi <= lo {
        return libc::EINVAL;
    }
    let mut prot = prot & !libc::PROT_EXEC;
    if prot == 0 {
        prot = libc::PROT_READ;
    }
    for p in (lo..hi).step_by(HP as usize) {
        if cache_lazy_region(p as usize) != 0 {
            cache_lazy_fault(p as usize);
        }
    }
    // SAFETY: mprotect(2) of the guest's cache pages.
    if unsafe { libc::mprotect(lo as *mut c_void, (hi - lo) as usize, prot) } != 0 {
        return std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL);
    }
    if prot & libc::PROT_WRITE != 0 {
        for p in (lo..hi).step_by(HP as usize) {
            // SAFETY: the byte is accessed atomically.
            unsafe {
                let s = watch_slot(p as usize, 1);
                if !s.is_null() {
                    AtomicU8::from_ptr(s).store(WATCH_WRITABLE as u8, Release);
                }
            }
        }
        G_ANY_WATCH.store(1, Release);
    }
    0
}

/// Port of C `ocerz_cache_write_fault` (src/cache.c:462): a write to a watched page made read-only again
/// (ocerz_cache_arm_exec) when code ran from it: writable again.
pub fn cache_write_fault(addr: usize) -> i32 {
    use crate::mem::HOST_PAGE_SIZE as HP;
    if G_ANY_WATCH.load(Acquire) == 0 {
        return 0;
    }
    // SAFETY: the byte is accessed atomically; mprotect(2) of a watched cache page.
    unsafe {
        let s = watch_slot(addr, 0);
        if s.is_null() || AtomicU8::from_ptr(s).load(Acquire) == 0 {
            return 0;
        }
        let page = addr as u64 & !(HP - 1);
        if libc::mprotect(page as *mut c_void, HP as usize, libc::PROT_READ | libc::PROT_WRITE) != 0 {
            return 0;
        }
        AtomicU8::from_ptr(s).store(WATCH_WRITABLE as u8, Release);
    }
    1
}

/// Port of C `ocerz_cache_arm_exec` (src/cache.c:475): watched pages code runs from are made read-only, so
/// the next write is seen (ocerz_cache_write_fault) and the translations dropped.
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_cache_arm_exec(lo: u64, hi: u64) {
    use crate::mem::HOST_PAGE_SIZE as HP;
    if G_ANY_WATCH.load(Acquire) == 0 {
        return;
    }
    if hi <= lo || hi - lo > 1 << 20 {
        return;
    }
    let mut p = lo & !(HP - 1);
    while p < hi {
        // SAFETY: the byte is accessed atomically; mprotect(2) of a watched cache page.
        unsafe {
            let s = watch_slot(p as usize, 0);
            if !s.is_null()
                && AtomicU8::from_ptr(s).load(Acquire) == WATCH_WRITABLE as u8
                && libc::mprotect(p as *mut c_void, HP as usize, libc::PROT_READ) == 0
            {
                AtomicU8::from_ptr(s).store(WATCH_ARMED as u8, Release);
            }
        }
        p += HP;
    }
}

/// Port of C `rebase_slide_v2` (src/cache.c:488): every page of a mapping rebased at once.
///
/// # Safety
///
/// `si` the slide info; the mapping writable.
unsafe fn rebase_slide_v2(map_addr: u64, map_size: u64, cache_base: u64, si: *const u8) {
    // SAFETY: per the contract.
    unsafe {
        let page_size = u64::from(rd32(si.add(4)));
        let ps_cnt = rd32(si.add(12));
        for pg in 0..ps_cnt {
            let page_base = map_addr + u64::from(pg) * page_size;
            let ps_off = rd32(si.add(8)) as usize;
            let p = si.add(ps_off + pg as usize * 2);
            let start = u16::from(*p) | (u16::from(*p.add(1)) << 8);
            if start == 0x4000 {
                continue;
            }
            if page_base + page_size > map_addr + map_size {
                break;
            }
            rebase_page_v2(page_base, page_size, pg, cache_base, si);
        }
    }
}

/// Port of C `map_subcache` (src/cache.c:522): one cache file's mappings at their addresses; slid ones are
/// rebased, lazily (on first touch) unless OCERZ_EAGER_SLIDE.
///
/// # Safety
///
/// `path` a C string; `c` writable.
unsafe fn map_subcache(path: *const c_char, is_main: i32, c: *mut Cache) -> i32 {
    // SAFETY: per the contract; the cache's addresses are reserved for it.
    unsafe {
        let fd = libc::open(path, libc::O_RDONLY);
        if fd < 0 {
            return -1;
        }
        let mut hdr = [0u8; 0x400];
        if libc::pread(fd, hdr.as_mut_ptr().cast(), hdr.len(), 0) != hdr.len() as isize {
            libc::close(fd);
            return -1;
        }
        let h = hdr.as_ptr();
        let rec_off = rd32(h.add(0x138));
        let rec_cnt = rd32(h.add(0x13c));
        if rec_off == 0 || rec_cnt == 0 || rec_cnt > 8 {
            libc::close(fd);
            return -1;
        }
        let mut slide_regions = [[0u64; 6]; 8];
        let mut n_slide = 0;
        for i in 0..rec_cnt {
            let m = h.add(rec_off as usize + i as usize * 56);
            let addr = rd64(m);
            let size = rd64(m.add(8));
            let foff = rd64(m.add(16));
            let slide_off = rd64(m.add(24));
            let slide_size = rd64(m.add(32));
            let initp = rd32(m.add(52)) as i32;
            if let Some(cml) = getenv(c"OCERZ_CACHEMAPLOG") {
                let of = if cml.is_empty() {
                    0
                } else {
                    libc::strtoull(cml.as_ptr(), core::ptr::null_mut(), 0)
                };
                diag!(
                    "ocerz: CMAP {} map{} addr={} size={} foff={} slide_off={} slide_size={} initp={} {}\n",
                    if is_main != 0 { "main" } else { "sub" },
                    i,
                    Hx(addr),
                    Hx(size),
                    Hx(foff),
                    Hx(slide_off),
                    Hx(slide_size),
                    Hx(initp as u64),
                    if of != 0 && of >= addr && of < addr + size {
                        "<-- contains address of interest"
                    } else {
                        ""
                    }
                );
            }
            use mach2::vm_prot::{VM_PROT_EXECUTE, VM_PROT_READ, VM_PROT_WRITE};
            let mut prot = 0;
            if initp & VM_PROT_READ != 0 {
                prot |= libc::PROT_READ;
            }
            if initp & VM_PROT_WRITE != 0 {
                prot |= libc::PROT_READ | libc::PROT_WRITE;
            }
            if initp & VM_PROT_EXECUTE != 0 {
                prot |= libc::PROT_READ;
            }
            if slide_size != 0 {
                prot |= libc::PROT_READ | libc::PROT_WRITE;
            }
            if prot == 0 {
                prot = libc::PROT_READ;
            }
            let eager = cached!(bool, getenv(c"OCERZ_EAGER_SLIDE").is_some());
            let lazy = slide_size != 0 && !eager && (G_N_LAZY.load(Relaxed) as u64) < LAZY_MAX;
            let p = libc::mmap(
                addr as *mut c_void,
                size as usize,
                if lazy { libc::PROT_NONE } else { prot },
                libc::MAP_PRIVATE | libc::MAP_FIXED,
                fd,
                foff as libc::off_t,
            );
            if p as u64 != addr {
                ocerz_fatal!(
                    "cache mapping {} of {} failed ({:p} want {})\n",
                    i,
                    crate::util::cs(path),
                    p,
                    Hx(addr)
                );
                libc::close(fd);
                return -1;
            }
            let n = G_N_CMAP.load(Relaxed) as usize;
            if (n as u64) < CMAP_MAX {
                let e = &mut cmap()[n];
                e.addr = addr;
                e.size = size;
                e.text = i32::from(initp & VM_PROT_EXECUTE != 0 && slide_size == 0);
                G_N_CMAP.store(n as i32 + 1, Release);
                if addr < G_CMAP_LO.load(Relaxed) {
                    G_CMAP_LO.store(addr, Relaxed);
                }
                if addr + size > G_CMAP_HI.load(Relaxed) {
                    G_CMAP_HI.store(addr + size, Relaxed);
                }
            }
            if is_main != 0 && i == 0 {
                (*c).base = addr;
                (*c).hdr = addr as *const u8;
            }
            if slide_size != 0 {
                let fp = if initp & VM_PROT_WRITE != 0 {
                    libc::PROT_READ | libc::PROT_WRITE
                } else {
                    libc::PROT_READ
                };
                slide_regions[n_slide] = [addr, slide_off, size, u64::from(lazy), fp as u64, foff];
                n_slide += 1;
            }
        }
        let cache_base = (*c).base;
        for r in &slide_regions[..n_slide] {
            let si_addr = subcache_f2a(h, rec_off, rec_cnt, r[1]);
            if si_addr == 0 {
                continue;
            }
            let si = si_addr as *const u8;
            if rd32(si) != 2 {
                continue;
            }
            if r[3] != 0 {
                let hp = 0x4000u64;
                let npages = r[2].div_ceil(hp) as usize;
                let n = G_N_LAZY.load(Relaxed) as usize;
                let l = &mut lazy()[n];
                l.addr = r[0];
                l.size = r[2];
                l.page_size = rd32(si.add(4));
                l.si = si;
                l.cache_base = cache_base;
                l.final_prot = r[4] as i32;
                l.fd = libc::dup(fd);
                l.foff = r[5];
                l.done = libc::calloc(npages, 1).cast();
                if l.done.is_null() {
                    rebase_slide_v2(r[0], r[2], cache_base, si);
                } else {
                    G_N_LAZY.store(n as i32 + 1, Release);
                }
            } else {
                rebase_slide_v2(r[0], r[2], cache_base, si);
            }
        }
        libc::close(fd);
    }
    0
}

/// C `static const OcerzCache * g_named_cache` (src/cache.c:632).
static G_NAMED_CACHE: core::sync::atomic::AtomicPtr<Cache> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_cache_dir` (src/cache.c:634): the directory holding the x86_64 shared cache.
///
/// # Safety
///
/// The result is a static C string, or null.
pub unsafe fn cache_dir() -> *const c_char {
    for d in G_CACHE_DIRS {
        let mut path = d.to_bytes().to_vec();
        path.extend_from_slice(CACHE_STEM.to_bytes());
        path.push(0);
        // SAFETY: access(2) of a NUL-terminated path.
        if unsafe { libc::access(path.as_ptr().cast(), libc::R_OK) } == 0 {
            return d.as_ptr();
        }
    }
    core::ptr::null()
}

/// Port of C `ocerz_cache_map` (src/cache.c:645): the main cache file and its subcaches.
///
/// # Safety
///
/// `c` writable, and kept for the process (it is remembered).
pub unsafe fn cache_map(c: *mut Cache) -> i32 {
    use crate::types::{EFORMAT, EIO, OK};
    // SAFETY: per the contract.
    unsafe {
        *c = Cache::default();
        let dir = cache_dir();
        if dir.is_null() {
            ocerz_fatal!(
                "cannot find the x86_64 shared cache in {} or {}\n",
                G_CACHE_DIRS[0].to_string_lossy(),
                G_CACHE_DIRS[1].to_string_lossy()
            );
            return EIO;
        }
        let dirs = crate::util::cs(dir);
        let stem = CACHE_STEM.to_string_lossy();
        let main = to_cstring(format!("{dirs}{stem}").as_bytes());
        if map_subcache(main.as_ptr(), 1, c) != 0 {
            ocerz_fatal!("cannot map shared cache {}\n", main.to_string_lossy());
            return EIO;
        }
        for n in 1..CACHE_MAX_SUBCACHES {
            let sub = to_cstring(format!("{dirs}{stem}.{n:02}").as_bytes());
            if map_subcache(sub.as_ptr(), 0, c) != 0 {
                break;
            }
        }
        let cr = &mut *c;
        cr.images_off = rd32(cr.hdr.add(0x1c0));
        cr.images_cnt = rd32(cr.hdr.add(0x1c4));
        if cr.images_cnt == 0 || cr.images_off == 0 {
            ocerz_fatal!(
                "shared cache image table not found (off={} cnt={})\n",
                Hx(u64::from(cr.images_off)),
                cr.images_cnt
            );
            return EFORMAT;
        }
        cr.mapped = 1;
        G_NAMED_CACHE.store(c, Release);
        ocerz_log!("shared cache mapped at {}, {} images\n", Hx(cr.base), cr.images_cnt);
        crate::cache_holder::cache_holder_note(cr.hdr.add(0x58), dir);
        OK
    }
}

/// Port of C `ocerz_cache_uuid` (src/cache.c:680).
///
/// # Safety
///
/// The result points into the mapped cache, or is null.
pub unsafe fn cache_uuid() -> *const u8 {
    let c = G_NAMED_CACHE.load(Acquire);
    // SAFETY: the named cache lives for the process.
    unsafe {
        if !c.is_null() && (*c).mapped != 0 {
            (*c).hdr.add(0x58)
        } else {
            core::ptr::null()
        }
    }
}

/// Port of C `ocerz_cache_name_for_addr` (src/cache.c:685): the image an address is in (the highest start at
/// or below it).
///
/// # Safety
///
/// `base_out` null or writable.
pub unsafe fn cache_name_for_addr(addr: u64, base_out: *mut u64) -> *const c_char {
    let c = G_NAMED_CACHE.load(Acquire);
    // SAFETY: the named cache lives for the process; per the contract.
    unsafe {
        if c.is_null() || (*c).mapped == 0 || (*c).images_cnt == 0 {
            return core::ptr::null();
        }
        let c = &*c;
        let mut best = 0u64;
        let mut best_path: *const c_char = core::ptr::null();
        for i in 0..c.images_cnt as usize {
            let e = c.hdr.add(c.images_off as usize + i * 32);
            let a = rd64(e);
            if a <= addr && a > best {
                best = a;
                best_path = c.hdr.add(rd32(e.add(0x18)) as usize).cast();
            }
        }
        if best_path.is_null() {
            return best_path;
        }
        if !base_out.is_null() {
            *base_out = best;
        }
        best_path
    }
}

/// Port of C `ocerz_cache_image_addr` (src/cache.c:707).
///
/// # Safety
///
/// `c` a mapped cache; `path_out` null or writable.
pub unsafe fn cache_image_addr(c: *mut Cache, i: u32, path_out: *mut *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let c = &*c;
        if i >= c.images_cnt {
            return 0;
        }
        let e = c.hdr.add(c.images_off as usize + i as usize * 32);
        if !path_out.is_null() {
            *path_out = c.hdr.add(rd32(e.add(0x18)) as usize).cast();
        }
        rd64(e)
    }
}

/// Port of C `dylib_export_region` (src/cache.c:720): an image's export trie, from its LINKEDIT and its exports
/// trie or dyld info load command.
///
/// # Safety
///
/// `mh_addr` a mapped Mach-O header; the outs writable.
unsafe fn dylib_export_region(mh_addr: u64, trie_start: *mut *const u8, trie_end: *mut *const u8) -> i32 {
    use crate::macho::{LC_DYLD_EXPORTS_TRIE, LC_DYLD_INFO, LC_DYLD_INFO_ONLY, LC_SEGMENT_64};
    // SAFETY: per the contract.
    unsafe {
        let mh = mh_addr as *const u8;
        let ncmds = rd32(mh.add(16));
        let mut lc = mh.add(32);
        let (mut le_vmaddr, mut le_fileoff, mut have_le) = (0u64, 0u64, false);
        let (mut exp_off, mut exp_size) = (0u32, 0u32);
        for _ in 0..ncmds {
            let cmd = rd32(lc);
            let csize = rd32(lc.add(4));
            if csize < 8 {
                return -1;
            }
            if cmd == LC_SEGMENT_64 {
                if core::slice::from_raw_parts(lc.add(8), 10) == b"__LINKEDIT" {
                    le_vmaddr = rd64(lc.add(24));
                    le_fileoff = rd64(lc.add(40));
                    have_le = true;
                }
            } else if cmd == LC_DYLD_EXPORTS_TRIE {
                exp_off = rd32(lc.add(8));
                exp_size = rd32(lc.add(12));
            } else if (cmd == LC_DYLD_INFO || cmd == LC_DYLD_INFO_ONLY) && exp_off == 0 {
                exp_off = rd32(lc.add(40));
                exp_size = rd32(lc.add(44));
            }
            lc = lc.add(csize as usize);
        }
        if !have_le || exp_off == 0 || exp_size == 0 {
            return -1;
        }
        let addr = le_vmaddr.wrapping_add(u64::from(exp_off).wrapping_sub(le_fileoff));
        *trie_start = addr as *const u8;
        *trie_end = (*trie_start).add(exp_size as usize);
    }
    0
}

/// Port of C `trie_lookup` (src/cache.c:757): a symbol in an export trie: its address, or its re-export.
///
/// # Safety
///
/// The trie readable; `sym` a C string; the outs writable.
#[allow(clippy::too_many_arguments)]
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
    // SAFETY: per the contract.
    unsafe {
        *is_reexport = 0;
        *found = 0;
        *flags_out = 0;
        let mut p = start;
        let mut s = sym;
        while p < end {
            let term = uleb(&raw mut p, end);
            if *s == 0 {
                if term == 0 {
                    return 0;
                }
                let mut tp = p;
                let flags = uleb(&raw mut tp, end);
                *flags_out = flags;
                *found = 1;
                if flags & EXPORT_FLAGS_REEXPORT != 0 {
                    *is_reexport = 1;
                    *reexport_ord = uleb(&raw mut tp, end);
                    *reexport_name = tp.cast();
                    return 1;
                }
                return uleb(&raw mut tp, end);
            }
            p = p.add(term as usize);
            if p >= end {
                return 0;
            }
            let children = *p;
            p = p.add(1);
            let mut next: *const u8 = core::ptr::null();
            for _ in 0..children {
                let edge = p.cast::<c_char>();
                let elen = libc::strlen(edge);
                p = p.add(elen + 1);
                let child_off = uleb(&raw mut p, end);
                if next.is_null() && libc::strncmp(s, edge, elen) == 0 {
                    s = s.add(elen);
                    next = start.add(child_off as usize);
                }
            }
            if next.is_null() {
                return 0;
            }
            p = next;
        }
    }
    0
}

/// Port of C `ocerz_cache_find_alias` (src/cache.c:805): an install name the cache knows through its dylib
/// aliases trie (a symlinked path).
///
/// # Safety
///
/// `c` null or valid; `path` null or a C string.
pub unsafe fn cache_find_alias(c: *mut Cache, path: *const c_char) -> u64 {
    // SAFETY: per the contract; the trie is in the mapped cache and bounds-checked.
    unsafe {
        if c.is_null() || (*c).mapped == 0 || path.is_null() {
            return 0;
        }
        let taddr = rd64((*c).hdr.add(0x108));
        let tsize = rd64((*c).hdr.add(0x110));
        if taddr == 0 || tsize == 0 || tsize > 64 << 20 {
            return 0;
        }
        let start = taddr as *const u8;
        let end = start.add(tsize as usize);
        let mut p = start;
        let mut s = path;
        let mut depth = 0;
        while depth < 512 && p < end {
            let term = uleb(&raw mut p, end);
            if *s == 0 {
                if term == 0 {
                    return 0;
                }
                let mut tp = p;
                let idx = uleb(&raw mut tp, end);
                return if idx < u64::from((*c).images_cnt) {
                    cache_image_addr(c, idx as u32, core::ptr::null_mut())
                } else {
                    0
                };
            }
            if term > end.offset_from(p) as u64 {
                return 0;
            }
            p = p.add(term as usize);
            if p >= end {
                return 0;
            }
            let children = *p;
            p = p.add(1);
            let mut next: *const u8 = core::ptr::null();
            let mut i = 0;
            while i < children && p < end {
                let edge = p.cast::<c_char>();
                let elen = libc::strnlen(edge, end.offset_from(p) as usize);
                p = p.add(elen + 1);
                let child_off = uleb(&raw mut p, end);
                if next.is_null() && libc::strncmp(s, edge, elen) == 0 {
                    s = s.add(elen);
                    next = start.add(child_off as usize);
                }
                i += 1;
            }
            if next.is_null() {
                return 0;
            }
            p = next;
            depth += 1;
        }
    }
    0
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

/// C `CIX_NONE` (src/cache.c:863).
const CIX_NONE: u32 = 0xffff_ffff;

/// C `DEP_LOAD` (src/cache.c).
const DEP_LOAD: i64 = 0;

/// C `DEP_REEXPORT` (src/cache.c).
const DEP_REEXPORT: i64 = 1;

/// C `DEP_UPWARD` (src/cache.c).
const DEP_UPWARD: i64 = 2;

/// C `static CacheIndex * g_cix` (src/cache.c:865).
static G_CIX: core::sync::atomic::AtomicPtr<CacheIndex> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `cix_str_hash` (src/cache.c:869): eight bytes at a time: every launch hashes the cache's 3500-odd
/// image paths into the index.
///
/// # Safety
///
/// `s` a C string.
unsafe fn cix_str_hash(s: *const c_char) -> u32 {
    // SAFETY: per the contract.
    let b = unsafe { core::ffi::CStr::from_ptr(s) }.to_bytes();
    let mut h = 0x9E37_79B9_7F4A_7C15u64 ^ b.len() as u64;
    let mut chunks = b.chunks_exact(8);
    for w in chunks.by_ref() {
        h = (h ^ u64::from_le_bytes(w.try_into().unwrap_or_default())).wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 32;
    }
    let mut t = [0u8; 8];
    t[..chunks.remainder().len()].copy_from_slice(chunks.remainder());
    h = (h ^ u64::from_le_bytes(t)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    (h ^ (h >> 29)) as u32
}

/// Port of C `cix_mh_hash` (src/cache.c:885).
fn cix_mh_hash(mh: u64) -> u32 {
    (mh.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as u32
}

/// Port of C `cix_get` (src/cache.c:890): the cache's image index by path and by header, made once.
///
/// # Safety
///
/// `c` a cache that lives for the process.
unsafe fn cix_get(c: *mut Cache) -> *mut CacheIndex {
    // SAFETY: per the contract; the index, once published, is never freed.
    unsafe {
        let ix = G_CIX.load(Acquire);
        if !ix.is_null() {
            return if (*ix).c == c { ix } else { core::ptr::null_mut() };
        }
        if (*c).mapped == 0 || (*c).images_cnt == 0 {
            return core::ptr::null_mut();
        }
        let mut cap = 1024u32;
        while cap < (*c).images_cnt * 4 {
            cap <<= 1;
        }
        let ix: *mut CacheIndex = libc::calloc(1, size_of::<CacheIndex>()).cast();
        let bp: *mut u32 = if ix.is_null() {
            core::ptr::null_mut()
        } else {
            libc::calloc(cap as usize, 4).cast()
        };
        let bm: *mut u32 = if bp.is_null() {
            core::ptr::null_mut()
        } else {
            libc::calloc(cap as usize, 4).cast()
        };
        let info: *mut *mut CacheImgInfo = if bm.is_null() {
            core::ptr::null_mut()
        } else {
            libc::calloc((*c).images_cnt as usize, 8).cast()
        };
        if info.is_null() {
            libc::free(bm.cast());
            libc::free(bp.cast());
            libc::free(ix.cast());
            return core::ptr::null_mut();
        }
        let x = &mut *ix;
        x.c = c;
        x.n = (*c).images_cnt;
        x.mask = cap - 1;
        x.by_path = bp;
        x.by_mh = bm;
        x.info = info;
        for i in 0..x.n {
            let mut p: *const c_char = core::ptr::null();
            let mh = cache_image_addr(c, i, &raw mut p);
            if mh == 0 {
                continue;
            }
            if !p.is_null() {
                let mut h = cix_str_hash(p) & x.mask;
                while *bp.add(h as usize) != 0 {
                    h = (h + 1) & x.mask;
                }
                *bp.add(h as usize) = i + 1;
            }
            let mut h = cix_mh_hash(mh) & x.mask;
            while *bm.add(h as usize) != 0 {
                h = (h + 1) & x.mask;
            }
            *bm.add(h as usize) = i + 1;
        }
        match G_CIX.compare_exchange(core::ptr::null_mut(), ix, AcqRel, Acquire) {
            Ok(_) => ix,
            Err(expected) => {
                libc::free(info.cast());
                libc::free(bm.cast());
                libc::free(bp.cast());
                libc::free(ix.cast());
                if (*expected).c == c {
                    expected
                } else {
                    core::ptr::null_mut()
                }
            }
        }
    }
}

/// Port of C `cix_by_path` (src/cache.c:943).
///
/// # Safety
///
/// `ix` an index; `path` a C string.
unsafe fn cix_by_path(ix: *mut CacheIndex, path: *const c_char) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*ix;
        let mut h = cix_str_hash(path) & x.mask;
        while *x.by_path.add(h as usize) != 0 {
            let i = *x.by_path.add(h as usize) - 1;
            let mut p: *const c_char = core::ptr::null();
            cache_image_addr(x.c, i, &raw mut p);
            if !p.is_null() && libc::strcmp(p, path) == 0 {
                return i;
            }
            h = (h + 1) & x.mask;
        }
    }
    CIX_NONE
}

/// Port of C `cix_by_mh` (src/cache.c:955).
///
/// # Safety
///
/// `ix` an index.
unsafe fn cix_by_mh(ix: *mut CacheIndex, mh: u64) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let x = &*ix;
        let mut h = cix_mh_hash(mh) & x.mask;
        while *x.by_mh.add(h as usize) != 0 {
            let i = *x.by_mh.add(h as usize) - 1;
            if cache_image_addr(x.c, i, core::ptr::null_mut()) == mh {
                return i;
            }
            h = (h + 1) & x.mask;
        }
    }
    CIX_NONE
}

/// Port of C `ocerz_cache_image_of_path` (src/cache.c:965).
///
/// # Safety
///
/// `c` a mapped cache; `path` a C string; `cache_path` null or writable.
pub unsafe fn cache_image_of_path(c: *mut Cache, path: *const c_char, cache_path: *mut *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let ix = cix_get(c);
        let mut i = CIX_NONE;
        if !ix.is_null() {
            i = cix_by_path(ix, path);
        } else {
            let mut k = 0;
            while k < (*c).images_cnt && i == CIX_NONE {
                let mut p: *const c_char = core::ptr::null();
                if cache_image_addr(c, k, &raw mut p) != 0 && !p.is_null() && libc::strcmp(p, path) == 0 {
                    i = k;
                }
                k += 1;
            }
        }
        if i == CIX_NONE {
            return 0;
        }
        cache_image_addr(c, i, cache_path)
    }
}

/// Port of C `cache_image_by_path` (src/cache.c:983): by install name, then by alias.
///
/// # Safety
///
/// `c` a mapped cache; `path` a C string.
unsafe fn cache_image_by_path(c: *mut Cache, path: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let ix = cix_get(c);
        if !ix.is_null() {
            let i = cix_by_path(ix, path);
            if i != CIX_NONE {
                return cache_image_addr(c, i, core::ptr::null_mut());
            }
            return cache_find_alias(c, path);
        }
        for i in 0..(*c).images_cnt {
            let mut p: *const c_char = core::ptr::null();
            let mh = cache_image_addr(c, i, &raw mut p);
            if mh != 0 && !p.is_null() && libc::strcmp(p, path) == 0 {
                return mh;
            }
        }
        cache_find_alias(c, path)
    }
}

/// Port of C `cix_info` (src/cache.c:1004): an image's export trie and its dependencies as index entries, made
/// on first need.
///
/// # Safety
///
/// `ix` an index; `i` below its count.
unsafe fn cix_info(ix: *mut CacheIndex, i: u32) -> *const CacheImgInfo {
    use crate::macho::{LC_LOAD_UPWARD_DYLIB, LC_REEXPORT_DYLIB};
    const DYLIB_USE_CMD_SIZE: u32 = 28;
    const DYLIB_USE_MARKER: u32 = 0x1a74_1800;
    const DYLIB_USE_UPWARD: u32 = 0x04;
    // SAFETY: per the contract; the info, once published, is never freed.
    unsafe {
        let x = &*ix;
        let slot = core::sync::atomic::AtomicPtr::from_ptr(x.info.add(i as usize));
        let inf = slot.load(Acquire);
        if !inf.is_null() {
            return inf;
        }
        let mh = cache_image_addr(x.c, i, core::ptr::null_mut());
        if mh == 0 {
            return core::ptr::null();
        }
        let m = mh as *const u8;
        let ncmds = rd32(m.add(16));
        let mut nd = 0u32;
        let mut lc = m.add(32);
        for _ in 0..ncmds {
            let (cmd, size) = (rd32(lc), rd32(lc.add(4)));
            if size < 8 {
                break;
            }
            if is_dep_cmd(cmd) {
                nd += 1;
            }
            lc = lc.add(size as usize);
        }
        let inf: *mut CacheImgInfo = libc::calloc(1, size_of::<CacheImgInfo>() + nd as usize * 5).cast();
        if inf.is_null() {
            return inf;
        }
        let f = &mut *inf;
        f.dep = inf.add(1).cast();
        f.dep_kind = f.dep.add(nd as usize).cast();
        if dylib_export_region(mh, &raw mut f.ts, &raw mut f.te) != 0 {
            f.ts = core::ptr::null();
            f.te = core::ptr::null();
        }
        lc = m.add(32);
        let mut k = 0;
        while k < ncmds && f.ndeps < nd {
            let (cmd, size) = (rd32(lc), rd32(lc.add(4)));
            if size < 8 {
                break;
            }
            if is_dep_cmd(cmd) {
                let noff = rd32(lc.add(8));
                let mut di = CIX_NONE;
                if noff < size {
                    let path = lc.add(noff as usize).cast::<c_char>();
                    di = cix_by_path(ix, path);
                    if di == CIX_NONE {
                        let amh = cache_find_alias(x.c, path);
                        if amh != 0 {
                            di = cix_by_mh(ix, amh);
                        }
                    }
                }
                *f.dep.add(f.ndeps as usize) = di;
                let upward = cmd == LC_LOAD_UPWARD_DYLIB
                    || (cmd != LC_REEXPORT_DYLIB
                        && size >= DYLIB_USE_CMD_SIZE
                        && noff == DYLIB_USE_CMD_SIZE
                        && rd32(lc.add(12)) == DYLIB_USE_MARKER
                        && rd32(lc.add(24)) & DYLIB_USE_UPWARD != 0);
                *f.dep_kind.add(f.ndeps as usize) = if cmd == LC_REEXPORT_DYLIB {
                    DEP_REEXPORT as u8
                } else if upward {
                    DEP_UPWARD as u8
                } else {
                    DEP_LOAD as u8
                };
                f.ndeps += 1;
            }
            lc = lc.add(size as usize);
            k += 1;
        }
        match slot.compare_exchange(core::ptr::null_mut(), inf, AcqRel, Acquire) {
            Ok(_) => inf,
            Err(expected) => {
                libc::free(inf.cast());
                expected
            }
        }
    }
}

/// Port of C `dylib_ordinal_name` (src/cache.c:1066): the install name of an image's ord-th dependency.
///
/// # Safety
///
/// `mh` a mapped Mach-O header.
unsafe fn dylib_ordinal_name(mh: u64, ord: u64) -> *const c_char {
    // SAFETY: per the contract.
    unsafe {
        let m = mh as *const u8;
        let ncmds = rd32(m.add(16));
        let mut lc = m.add(32);
        let mut n = 0u64;
        for _ in 0..ncmds {
            if is_dep_cmd(rd32(lc)) {
                n += 1;
                if n == ord {
                    return lc.add(rd32(lc.add(8)) as usize).cast();
                }
            }
            lc = lc.add(rd32(lc.add(4)) as usize);
        }
    }
    core::ptr::null()
}

/// Port of C `resolve_in_dylib` (src/cache.c:1085): what an image exports under a symbol, following its
/// re-exports.
///
/// # Safety
///
/// `c` a mapped cache; `mh` one of its images; `sym` a C string; `found` writable.
unsafe fn resolve_in_dylib(c: *mut Cache, mh: u64, sym: *const c_char, depth: i32, found: *mut i32) -> u64 {
    if depth > 16 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let ix = cix_get(c);
        let ii = if ix.is_null() { CIX_NONE } else { cix_by_mh(ix, mh) };
        let inf = if ii != CIX_NONE {
            cix_info(ix, ii)
        } else {
            core::ptr::null()
        };
        let (mut reexp, mut lfound) = (0i32, 0i32);
        let (mut ord, mut lflags) = (0u64, 0u64);
        let mut imp: *const c_char = core::ptr::null();
        if !inf.is_null() {
            let f = &*inf;
            if f.ts.is_null() {
                return 0;
            }
            let off = trie_lookup(
                f.ts,
                f.te,
                sym,
                &raw mut reexp,
                &raw mut ord,
                &raw mut imp,
                &raw mut lfound,
                &raw mut lflags,
            );
            if lfound == 0 {
                for k in 0..f.ndeps as usize {
                    if *f.dep_kind.add(k) != DEP_REEXPORT as u8 || *f.dep.add(k) == CIX_NONE {
                        continue;
                    }
                    let tmh = cache_image_addr(c, *f.dep.add(k), core::ptr::null_mut());
                    if tmh == 0 || tmh == mh {
                        continue;
                    }
                    let mut fd = 0;
                    let v = resolve_in_dylib(c, tmh, sym, depth + 1, &raw mut fd);
                    if fd != 0 {
                        *found = 1;
                        return v;
                    }
                }
                return 0;
            }
            if reexp == 0 {
                *found = 1;
                if lflags & EXPORT_FLAGS_KIND_MASK == EXPORT_FLAGS_KIND_ABSOLUTE {
                    return off;
                }
                return mh.wrapping_add(off);
            }
            if ord == 0 || ord > u64::from(f.ndeps) || *f.dep.add(ord as usize - 1) == CIX_NONE {
                return 0;
            }
            let tmh = cache_image_addr(c, *f.dep.add(ord as usize - 1), core::ptr::null_mut());
            if tmh == 0 {
                return 0;
            }
            let want = if !imp.is_null() && *imp != 0 { imp } else { sym };
            return resolve_in_dylib(c, tmh, want, depth + 1, found);
        }
        let (mut ts, mut te): (*const u8, *const u8) = (core::ptr::null(), core::ptr::null());
        if dylib_export_region(mh, &raw mut ts, &raw mut te) != 0 {
            return 0;
        }
        let off = trie_lookup(
            ts,
            te,
            sym,
            &raw mut reexp,
            &raw mut ord,
            &raw mut imp,
            &raw mut lfound,
            &raw mut lflags,
        );
        if lfound == 0 {
            let h = mh as *const u8;
            let ncmds = rd32(h.add(16));
            let mut lc = h.add(32);
            for _ in 0..ncmds {
                let (cmd, size) = (rd32(lc), rd32(lc.add(4)));
                if size < 8 {
                    break;
                }
                if cmd == crate::macho::LC_REEXPORT_DYLIB {
                    let noff = rd32(lc.add(8));
                    if noff < size {
                        let tmh = cache_image_by_path_memo(c, lc.add(noff as usize).cast());
                        if tmh != 0 && tmh != mh {
                            let mut fd = 0;
                            let v = resolve_in_dylib(c, tmh, sym, depth + 1, &raw mut fd);
                            if fd != 0 {
                                *found = 1;
                                return v;
                            }
                        }
                    }
                }
                lc = lc.add(size as usize);
            }
            return 0;
        }
        if reexp == 0 {
            *found = 1;
            if lflags & EXPORT_FLAGS_KIND_MASK == EXPORT_FLAGS_KIND_ABSOLUTE {
                return off;
            }
            return mh.wrapping_add(off);
        }
        let want = if !imp.is_null() && *imp != 0 { imp } else { sym };
        let tgt = dylib_ordinal_name(mh, ord);
        if tgt.is_null() {
            return 0;
        }
        let tmh = cache_image_by_path(c, tgt);
        if tmh == 0 {
            return 0;
        }
        resolve_in_dylib(c, tmh, want, depth + 1, found)
    }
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

/// C `static pthread_mutex_t g_rmemo_lock` (src/cache.c:1185).
static G_RMEMO_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `rmemo_hash` (src/cache.c:1187).
///
/// # Safety
///
/// `s` a C string.
unsafe fn rmemo_hash(s: *const c_char) -> u32 {
    // SAFETY: per the contract.
    let b = unsafe { core::ffi::CStr::from_ptr(s) }.to_bytes();
    let h = b
        .iter()
        .fold(2_166_136_261u32, |h, &c| (h ^ u32::from(c)).wrapping_mul(16_777_619));
    h & (RMEMO_SLOTS as u32 - 1)
}

/// Port of C `rmemo_find` (src/cache.c:1194): the symbol's memo slot, or a free one, within 32 probes.
///
/// # Safety
///
/// Under the memo lock; `symbol` a C string.
unsafe fn rmemo_find(symbol: *const c_char) -> *mut ResolveMemo {
    // SAFETY: per the contract.
    unsafe {
        let memo = &mut *G_RMEMO.get();
        let mut i = rmemo_hash(symbol) as usize;
        for _ in 0..32 {
            let m = &mut memo[i];
            if m.name.is_null() || libc::strcmp(m.name, symbol) == 0 {
                return m;
            }
            i = (i + 1) & (RMEMO_SLOTS as usize - 1);
        }
    }
    core::ptr::null_mut()
}

/// Port of C `ocerz_cache_resolve_ex` (src/cache.c:1208): a symbol anywhere in the cache (memoised).
///
/// # Safety
///
/// `c` valid; `symbol` a C string; `found` null or writable.
pub unsafe fn cache_resolve_ex(c: *mut Cache, symbol: *const c_char, found: *mut i32) -> u64 {
    let mut dummy = 0;
    let found = if found.is_null() { &raw mut dummy } else { found };
    // SAFETY: per the contract; memo slots are read and written under the memo lock.
    unsafe {
        *found = 0;
        if (*c).mapped == 0 {
            return 0;
        }
        {
            let _g = locked(&G_RMEMO_LOCK);
            let m = rmemo_find(symbol);
            if !m.is_null() && !(*m).name.is_null() {
                *found = (*m).found;
                return (*m).val;
            }
        }
        let mut f = 0;
        let v = cache_resolve_walk(c, symbol, &raw mut f);
        {
            let _g = locked(&G_RMEMO_LOCK);
            let m = rmemo_find(symbol);
            if !m.is_null() && (*m).name.is_null() {
                (*m).val = v;
                (*m).found = f;
                (*m).name = libc::strdup(symbol);
            }
        }
        *found = f;
        v
    }
}

/// Port of C `cache_image_by_path_memo` (src/cache.c:1242).
///
/// # Safety
///
/// As cache_image_by_path.
unsafe fn cache_image_by_path_memo(c: *mut Cache, path: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe { cache_image_by_path(c, path) }
}

/// Port of C `ocerz_cache_resolve_in_image` (src/cache.c:1247): a symbol of the image at an install path.
///
/// # Safety
///
/// `c` valid; `path`, `symbol` null or C strings; `found` null or writable.
pub unsafe fn cache_resolve_in_image(
    c: *mut Cache,
    path: *const c_char,
    symbol: *const c_char,
    found: *mut i32,
) -> u64 {
    let mut dummy = 0;
    let found = if found.is_null() { &raw mut dummy } else { found };
    // SAFETY: per the contract.
    unsafe {
        *found = 0;
        if (*c).mapped == 0 || path.is_null() || symbol.is_null() {
            return 0;
        }
        let mh = cache_image_by_path_memo(c, path);
        if mh == 0 {
            return 0;
        }
        let mut f = 0;
        let v = resolve_in_dylib(c, mh, symbol, 0, &raw mut f);
        *found = f;
        v
    }
}

/// Port of C `ocerz_cache_resolve_in_mh` (src/cache.c:1269): what the cache image at mh exports under symbol,
/// following its re-exports; 0 with *found clear for an mh that is not one of the cache's images.
///
/// # Safety
///
/// `c` valid; `symbol` null or a C string; `found` writable.
pub unsafe fn cache_resolve_in_mh(c: *mut Cache, mh: u64, symbol: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        *found = 0;
        if (*c).mapped == 0 || symbol.is_null() || cache_has_image(c, mh) == 0 {
            return 0;
        }
        resolve_in_dylib(c, mh, symbol, 0, found)
    }
}

/// Port of C `ocerz_cache_path_of_mh` (src/cache.c:1278): the install path of the cache image at mh, by the
/// index; null for an mh no image of the cache has.
///
/// # Safety
///
/// `c` valid.
pub unsafe fn cache_path_of_mh(c: *mut Cache, mh: u64) -> *const c_char {
    // SAFETY: per the contract.
    unsafe {
        if (*c).mapped == 0 || mh == 0 {
            return core::ptr::null();
        }
        let ix = cix_get(c);
        let mut p: *const c_char = core::ptr::null();
        if !ix.is_null() {
            let i = cix_by_mh(ix, mh);
            return if i != CIX_NONE && cache_image_addr(c, i, &raw mut p) == mh {
                p
            } else {
                core::ptr::null()
            };
        }
        for i in 0..(*c).images_cnt {
            if cache_image_addr(c, i, &raw mut p) == mh {
                return p;
            }
        }
    }
    core::ptr::null()
}

/// Port of C `ocerz_cache_has_image` (src/cache.c:1295).
///
/// # Safety
///
/// `c` valid.
pub unsafe fn cache_has_image(c: *mut Cache, mh: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if (*c).mapped == 0 || mh == 0 {
            return 0;
        }
        let ix = cix_get(c);
        if !ix.is_null() {
            return i32::from(cix_by_mh(ix, mh) != CIX_NONE);
        }
        i32::from((0..(*c).images_cnt).any(|i| cache_image_addr(c, i, core::ptr::null_mut()) == mh))
    }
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

/// C `static pthread_mutex_t g_fmemo_lock` (src/cache.c:1311).
static G_FMEMO_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `fmemo_find` (src/cache.c:1313).
///
/// # Safety
///
/// Under the memo lock; `symbol` a C string.
unsafe fn fmemo_find(mh: u64, symbol: *const c_char) -> *mut FromMemo {
    // SAFETY: per the contract.
    unsafe {
        let memo = &mut *G_FMEMO.get();
        let mut i = ((cix_str_hash(symbol) ^ cix_mh_hash(mh)) & (FMEMO_SLOTS as u32 - 1)) as usize;
        for _ in 0..16 {
            let m = &mut memo[i];
            if m.name.is_null() || (m.mh == mh && libc::strcmp(m.name, symbol) == 0) {
                return m;
            }
            i = (i + 1) & (FMEMO_SLOTS as usize - 1);
        }
    }
    core::ptr::null_mut()
}

/// Port of C `resolve_from_index` (src/cache.c:1326): a symbol as dlsym from an image finds it, breadth first
/// through its dependencies (upward ones skipped when asked), memoised.
///
/// # Safety
///
/// `c` mapped; `ix` its index; `root` an image of it; `symbol` a C string; `found` writable.
unsafe fn resolve_from_index(
    c: *mut Cache,
    ix: *mut CacheIndex,
    root: u32,
    mh: u64,
    symbol: *const c_char,
    found: *mut i32,
    skip_upward: i32,
) -> u64 {
    let key = mh | u64::from(skip_upward != 0);
    // SAFETY: per the contract; memo slots under the memo lock.
    unsafe {
        {
            let _g = locked(&G_FMEMO_LOCK);
            let m = fmemo_find(key, symbol);
            if !m.is_null() && !(*m).name.is_null() {
                *found = (*m).found;
                return (*m).val;
            }
        }
        let mut order = [0u32; 1024];
        let (mut head, mut tail) = (0usize, 0usize);
        let mut seen = vec![0u8; (*ix).n.div_ceil(8) as usize];
        let mut v = 0u64;
        let mut f = 0i32;
        order[tail] = root;
        tail += 1;
        seen[(root >> 3) as usize] |= 1 << (root & 7);
        while head < tail {
            let cur = order[head];
            head += 1;
            v = resolve_in_dylib(
                c,
                cache_image_addr(c, cur, core::ptr::null_mut()),
                symbol,
                0,
                &raw mut f,
            );
            if f != 0 {
                break;
            }
            v = 0;
            let inf = cix_info(ix, cur);
            if inf.is_null() {
                continue;
            }
            let inf = &*inf;
            for k in 0..inf.ndeps as usize {
                let d = *inf.dep.add(k);
                if d == CIX_NONE
                    || seen[(d >> 3) as usize] & (1 << (d & 7)) != 0
                    || (skip_upward != 0 && *inf.dep_kind.add(k) == DEP_UPWARD as u8)
                {
                    continue;
                }
                if tail >= order.len() {
                    break;
                }
                seen[(d >> 3) as usize] |= 1 << (d & 7);
                order[tail] = d;
                tail += 1;
            }
        }
        {
            let _g = locked(&G_FMEMO_LOCK);
            let m = fmemo_find(key, symbol);
            if !m.is_null() && (*m).name.is_null() {
                (*m).name = libc::strdup(symbol);
                if !(*m).name.is_null() {
                    (*m).mh = key;
                    (*m).val = v;
                    (*m).found = f;
                }
            }
        }
        *found = f;
        v
    }
}

/// Port of C `ocerz_cache_dlsym_image` (src/cache.c:1390): dlsym with an image handle: its own exports and its
/// dependencies', upward ones skipped unless OCERZ_DLSYM_UPWARD.
///
/// # Safety
///
/// `c` valid; `symbol` null or a C string; `found` null or writable.
pub unsafe fn cache_dlsym_image(c: *mut Cache, mh: u64, symbol: *const c_char, found: *mut i32) -> u64 {
    let mut dummy = 0;
    let found = if found.is_null() { &raw mut dummy } else { found };
    // SAFETY: per the contract.
    unsafe {
        *found = 0;
        if (*c).mapped == 0 || mh == 0 || symbol.is_null() {
            return 0;
        }
        let ix = cix_get(c);
        let root = if ix.is_null() { CIX_NONE } else { cix_by_mh(ix, mh) };
        if root == CIX_NONE {
            return cache_resolve_from_image(c, mh, symbol, found);
        }
        let upward = cached!(bool, getenv(c"OCERZ_DLSYM_UPWARD").is_some());
        resolve_from_index(c, ix, root, mh, symbol, found, i32::from(!upward))
    }
}

/// Port of C `ocerz_cache_resolve_from_image` (src/cache.c:1407): a symbol from an image and, breadth first,
/// everything it loads.
///
/// # Safety
///
/// `c` valid; `symbol` null or a C string; `found` null or writable.
pub unsafe fn cache_resolve_from_image(c: *mut Cache, mh: u64, symbol: *const c_char, found: *mut i32) -> u64 {
    let mut dummy = 0;
    let found = if found.is_null() { &raw mut dummy } else { found };
    // SAFETY: per the contract.
    unsafe {
        *found = 0;
        if (*c).mapped == 0 || mh == 0 || symbol.is_null() {
            return 0;
        }
        let ix = cix_get(c);
        let root = if ix.is_null() { CIX_NONE } else { cix_by_mh(ix, mh) };
        if root != CIX_NONE {
            return resolve_from_index(c, ix, root, mh, symbol, found, 0);
        }
        let mut order = [0u64; 1024];
        let (mut head, mut tail) = (0usize, 1usize);
        order[0] = mh;
        while head < tail {
            let cur = order[head];
            head += 1;
            let mut f = 0;
            let v = resolve_in_dylib(c, cur, symbol, 0, &raw mut f);
            if f != 0 {
                *found = 1;
                return v;
            }
            let m = cur as *const u8;
            let ncmds = rd32(m.add(16));
            let mut lc = m.add(32);
            for _ in 0..ncmds {
                if is_dep_cmd(rd32(lc)) {
                    let dep = cache_image_by_path_memo(c, lc.add(rd32(lc.add(8)) as usize).cast());
                    if dep != 0 && !order[..tail].contains(&dep) && tail < order.len() {
                        order[tail] = dep;
                        tail += 1;
                    }
                }
                lc = lc.add(rd32(lc.add(4)) as usize);
            }
        }
    }
    0
}

/// Port of C `cache_resolve_walk` (src/cache.c:1452): a symbol in any image of the cache, in image order.
///
/// # Safety
///
/// `c` mapped; `symbol` a C string; `found` writable.
unsafe fn cache_resolve_walk(c: *mut Cache, symbol: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        for i in 0..(*c).images_cnt {
            let mh = cache_image_addr(c, i, core::ptr::null_mut());
            if mh == 0 || rd32(mh as *const u8) != crate::macho::MH_MAGIC_64 {
                continue;
            }
            let mut f = 0;
            let r = resolve_in_dylib(c, mh, symbol, 0, &raw mut f);
            if f != 0 {
                *found = 1;
                return r;
            }
        }
    }
    0
}

/// C `FNV64_BASIS` (src/cache.c:1467).
const FNV64_BASIS: u64 = 14695981039346656037u64;

/// C `FNV64_PRIME` (src/cache.c:1468).
const FNV64_PRIME: u64 = 1099511628211u64;

/// C `NAMEBLOOM_BITS` (src/cache.c:1469).
const NAMEBLOOM_BITS: u64 = 1u64 << 23u64;

/// C `WEAK_FILTER_AFTER` (src/cache.c:1470).
const WEAK_FILTER_AFTER: u64 = 128u64;

/// Port of C `fnv64_extend` (src/cache.c:1470).
fn fnv64_extend(h: u64, s: &[u8]) -> u64 {
    s.iter().fold(h, |h, &c| (h ^ u64::from(c)).wrapping_mul(FNV64_PRIME))
}

/// Port of C `bloom_probe_bits` (src/cache.c:1479).
fn bloom_probe_bits(mut h: u64) -> [u32; 4] {
    h ^= h >> 29;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 32;
    let (a, b) = (h as u32, (h >> 32) as u32 | 1);
    core::array::from_fn(|k| a.wrapping_add((k as u32).wrapping_mul(b)) & (NAMEBLOOM_BITS as u32 - 1))
}

/// Port of C `bloom_add` (src/cache.c:1489).
fn bloom_add(bloom: &mut [u8], h: u64) {
    for b in bloom_probe_bits(h) {
        bloom[(b >> 3) as usize] |= 1 << (b & 7);
    }
}

/// Port of C `bloom_has` (src/cache.c:1497).
fn bloom_has(bloom: &[u8], h: u64) -> bool {
    bloom_probe_bits(h)
        .iter()
        .all(|&b| bloom[(b >> 3) as usize] & (1 << (b & 7)) != 0)
}

/// Port of C `trie_collect` (src/cache.c:1507): every name an export trie holds, into the filter.
///
/// # Safety
///
/// The trie readable.
unsafe fn trie_collect(
    start: *const u8,
    end: *const u8,
    node: *const u8,
    h: u64,
    depth: i32,
    bloom: &mut [u8],
    count: &mut u64,
) -> i32 {
    if depth > 256 || node < start || node >= end {
        return -1;
    }
    // SAFETY: per the contract; every step is bounds-checked against `end`.
    unsafe {
        let mut p = node;
        let term = uleb(&raw mut p, end);
        if term != 0 {
            bloom_add(bloom, h);
            *count += 1;
        }
        if term > end.offset_from(p) as u64 {
            return -1;
        }
        p = p.add(term as usize);
        if p >= end {
            return 0;
        }
        let children = *p;
        p = p.add(1);
        for _ in 0..children {
            let edge = p;
            let elen = libc::strnlen(edge.cast(), end.offset_from(p) as usize);
            if p.add(elen) >= end {
                return -1;
            }
            p = p.add(elen + 1);
            let child_off = uleb(&raw mut p, end);
            let eh = fnv64_extend(h, core::slice::from_raw_parts(edge, elen));
            if trie_collect(
                start,
                end,
                start.wrapping_add(child_off as usize),
                eh,
                depth + 1,
                bloom,
                count,
            ) != 0
            {
                return -1;
            }
        }
    }
    0
}

/// Port of C `collect_image_exports` (src/cache.c:1537): an image's exports and its re-exports', into the
/// filter.
///
/// # Safety
///
/// `c` mapped; `mh` one of its images.
unsafe fn collect_image_exports(
    c: *mut Cache,
    mh: u64,
    bloom: &mut [u8],
    count: &mut u64,
    seen: &mut Vec<u64>,
    cap: u32,
    depth: i32,
) -> i32 {
    if depth > 16 {
        return -1;
    }
    if seen.contains(&mh) {
        return 0;
    }
    if seen.len() >= cap as usize {
        return -1;
    }
    seen.push(mh);
    // SAFETY: per the contract.
    unsafe {
        let (mut ts, mut te): (*const u8, *const u8) = (core::ptr::null(), core::ptr::null());
        if dylib_export_region(mh, &raw mut ts, &raw mut te) == 0
            && trie_collect(ts, te, ts, FNV64_BASIS, 0, bloom, count) != 0
        {
            return -1;
        }
        let h = mh as *const u8;
        let ncmds = rd32(h.add(16));
        let mut lc = h.add(32);
        for _ in 0..ncmds {
            let (cmd, size) = (rd32(lc), rd32(lc.add(4)));
            if size < 8 {
                break;
            }
            if cmd == crate::macho::LC_REEXPORT_DYLIB && rd32(lc.add(8)) < size {
                let tmh = cache_image_by_path_memo(c, lc.add(rd32(lc.add(8)) as usize).cast());
                if tmh == 0 || collect_image_exports(c, tmh, bloom, count, seen, cap, depth + 1) != 0 {
                    return -1;
                }
            }
            lc = lc.add(size as usize);
        }
    }
    0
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

/// Port of C `weakbloom_sum` (src/cache.c:1593).
fn weakbloom_sum(bloom: &[u8]) -> u64 {
    let mut h = 0x6a09_e667_f3bc_c909u64;
    for w in bloom[..(NAMEBLOOM_BITS / 8) as usize].chunks_exact(8) {
        h = (h ^ u64::from_ne_bytes(w.try_into().unwrap_or_default())).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h ^= h >> 29;
    }
    h
}

/// Port of C `weakbloom_path` (src/cache.c:1604): the filter's file in the translation store, named for the
/// cache's UUID.
///
/// # Safety
///
/// `c` valid.
unsafe fn weakbloom_path(c: *const Cache, for_write: i32) -> Option<String> {
    // SAFETY: per the contract; the UUID is in the mapped header.
    unsafe {
        let dir = crate::tcache::tcache_dir(for_write);
        if dir.is_null() || (*c).hdr.is_null() {
            return None;
        }
        let u = core::slice::from_raw_parts((*c).hdr.add(0x58), 16);
        let hex: String = u.iter().map(|b| format!("{b:02x}")).collect();
        Some(format!("{}/weakbloom-{hex}.bin", crate::util::cs(dir)))
    }
}

/// Port of C `weakbloom_load` (src/cache.c:1615).
///
/// # Safety
///
/// `c` mapped.
unsafe fn weakbloom_load(c: *const Cache) -> Option<Vec<u8>> {
    use std::io::Read;
    // SAFETY: per the contract.
    let path = unsafe { weakbloom_path(c, 0) }?;
    let mut f = std::fs::File::open(&path).ok()?;
    let mut hd = [0u8; size_of::<WeakBloomHead>()];
    let mut bloom = vec![0u8; (NAMEBLOOM_BITS / 8) as usize];
    let rd = |f: &mut std::fs::File, b: &mut [u8]| f.read(b).is_ok_and(|n| n == b.len());
    let ok = rd(&mut f, &mut hd) && {
        // SAFETY: plain bytes into a plain-integer record.
        let h: WeakBloomHead = unsafe { core::ptr::read_unaligned(hd.as_ptr().cast()) };
        // SAFETY: the UUID is in the mapped header.
        let uuid = unsafe { core::slice::from_raw_parts((*c).hdr.add(0x58), 16) };
        h.magic == WEAKBLOOM_MAGIC as u32
            && u64::from(h.bits) == NAMEBLOOM_BITS
            && h.uuid == uuid
            && rd(&mut f, &mut bloom)
            && weakbloom_sum(&bloom) == h.sum
    };
    drop(f);
    if getenv(c"OCERZ_TCACHE_LOG").is_some() {
        diag!(
            "ocerz: TCACHE[{}] weak filter {} {}\n",
            std::process::id(),
            if ok { "read from" } else { "rejected," },
            path
        );
    }
    ok.then_some(bloom)
}

/// Port of C `weakbloom_save` (src/cache.c:1640): written to a temporary name and renamed into place.
///
/// # Safety
///
/// `c` mapped.
unsafe fn weakbloom_save(c: *const Cache, bloom: &[u8], count: u64) {
    use std::io::Write;
    // SAFETY: per the contract.
    let Some(path) = (unsafe { weakbloom_path(c, 1) }) else {
        return;
    };
    let tmp = format!("{path}.{}", std::process::id());
    let mut hd = WeakBloomHead {
        magic: WEAKBLOOM_MAGIC as u32,
        bits: NAMEBLOOM_BITS as u32,
        uuid: [0; 16],
        count,
        sum: weakbloom_sum(bloom),
    };
    // SAFETY: the UUID is in the mapped header.
    hd.uuid
        .copy_from_slice(unsafe { core::slice::from_raw_parts((*c).hdr.add(0x58), 16) });
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(mut f) = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(&tmp)
    else {
        return;
    };
    // SAFETY: a plain-integer record as bytes.
    let hb = unsafe { core::slice::from_raw_parts((&raw const hd).cast::<u8>(), size_of::<WeakBloomHead>()) };
    let ok = f.write_all(hb).is_ok() && f.write_all(&bloom[..(NAMEBLOOM_BITS / 8) as usize]).is_ok();
    drop(f);
    if !ok || std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    } else if getenv(c"OCERZ_TCACHE_LOG").is_some() {
        diag!("ocerz: TCACHE[{}] weak filter kept in {}\n", std::process::id(), path);
    }
}

/// Port of C `ocerz_cache_resolve_weak_ex` (src/cache.c:1664): a weak definition in the images that make them
/// (and are loaded, if asked), after a name filter once 128 lookups were made.
///
/// # Safety
///
/// `c` valid; `symbol` null or a C string; `found` null or writable.
pub unsafe fn cache_resolve_weak_ex(
    c: *mut Cache,
    symbol: *const c_char,
    found: *mut i32,
    loaded: Option<unsafe extern "C" fn(u64) -> i32>,
) -> u64 {
    static STATE: std::sync::Mutex<WeakState> = std::sync::Mutex::new(WeakState {
        weak: Vec::new(),
        built: false,
        bloom_built: false,
        lookups: 0,
    });
    static BLOOM: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
    const MH_WEAK_DEFINES: u32 = 0x8000;
    let mut dummy = 0;
    let found = if found.is_null() { &raw mut dummy } else { found };
    // SAFETY: per the contract.
    unsafe {
        *found = 0;
        if (*c).mapped == 0 || symbol.is_null() {
            return 0;
        }
        let weak = {
            let mut st = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let cap = if (*c).images_cnt != 0 { (*c).images_cnt } else { 1 };
            if !st.built {
                for i in 0..(*c).images_cnt {
                    let mh = cache_image_addr(c, i, core::ptr::null_mut());
                    let h = mh as *const u8;
                    if mh != 0 && rd32(h) == crate::macho::MH_MAGIC_64 && rd32(h.add(24)) & MH_WEAK_DEFINES != 0 {
                        st.weak.push(mh);
                    }
                }
                st.built = true;
                if let Some(kept) = weakbloom_load(c) {
                    BLOOM.store(Box::leak(kept.into_boxed_slice()).as_mut_ptr(), Release);
                    st.bloom_built = true;
                }
            }
            if !st.bloom_built && {
                st.lookups += 1;
                u64::from(st.lookups) > WEAK_FILTER_AFTER
            } {
                let mut seen = Vec::new();
                let mut count = 0u64;
                let mut fresh = Some(vec![0u8; (NAMEBLOOM_BITS / 8) as usize]);
                for &mh in &st.weak {
                    let Some(b) = fresh.as_mut() else { break };
                    if collect_image_exports(c, mh, b, &mut count, &mut seen, cap, 0) != 0 {
                        fresh = None;
                    }
                }
                st.bloom_built = true;
                if let Some(b) = fresh {
                    weakbloom_save(c, &b, count);
                    BLOOM.store(Box::leak(b.into_boxed_slice()).as_mut_ptr(), Release);
                }
            }
            st.weak.clone()
        };
        let bl = BLOOM.load(Acquire);
        if !bl.is_null() {
            let bloom = core::slice::from_raw_parts(bl, (NAMEBLOOM_BITS / 8) as usize);
            let name = core::ffi::CStr::from_ptr(symbol).to_bytes();
            if !bloom_has(bloom, fnv64_extend(FNV64_BASIS, name)) {
                return 0;
            }
        }
        for mh in weak {
            if let Some(l) = loaded
                && l(mh) == 0
            {
                continue;
            }
            let mut f = 0;
            let v = resolve_in_dylib(c, mh, symbol, 0, &raw mut f);
            if f != 0 {
                *found = 1;
                return v;
            }
        }
    }
    0
}

/// Port of C `ocerz_cache_resolve` (src/cache.c:1723).
///
/// # Safety
///
/// As cache_resolve_ex.
pub unsafe fn cache_resolve(c: *mut Cache, symbol: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe { cache_resolve_ex(c, symbol, core::ptr::null_mut()) }
}

/// The lazy regions.
fn lazy() -> &'static mut [GLazyT; 16] {
    // SAFETY: entries are added before any fault can look and changed under the lazy lock.
    unsafe { &mut *G_LAZY.get() }
}

/// The rebase of a lazy region's page at `base` from `src` (the page's bytes): each of the region's pages in
/// the host page.
///
/// # Safety
///
/// `src` a writable host page.
unsafe fn lazy_rebase_host_page(l: &GLazyT, base: u64, src: u64, per: u32) {
    let ps = u64::from(l.page_size);
    for k in 0..u64::from(per) {
        let pb = base + k * ps;
        if pb + ps > l.addr + l.size {
            break;
        }
        // SAFETY: per the contract.
        unsafe { rebase_page_v2(src + k * ps, ps, ((pb - l.addr) / ps) as u32, l.cache_base, l.si) };
    }
}

/// The cache's mapped regions.
fn cmap() -> &'static mut [GCmapT; 128] {
    // SAFETY: entries are added while mapping the cache, before guest code runs; `watch` is set atomically.
    unsafe { &mut *G_CMAP.get() }
}

/// Whether a load command names a dependency (load, weak, re-export or upward).
fn is_dep_cmd(cmd: u32) -> bool {
    use crate::macho::{LC_LOAD_DYLIB, LC_LOAD_UPWARD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB};
    cmd == LC_LOAD_DYLIB || cmd == LC_LOAD_WEAK_DYLIB || cmd == LC_REEXPORT_DYLIB || cmd == LC_LOAD_UPWARD_DYLIB
}

/// The weak-definition state of ocerz_cache_resolve_weak_ex.
struct WeakState {
    weak: Vec<u64>,
    built: bool,
    bloom_built: bool,
    lookups: u32,
}
