//! Guest memory: the mapping tables, the 4 KB-guest-in-16 KB-host slot
//! machinery, and the host protections that follow from them.
//!
//! A host page is shared by up to four guest pages, so its protection is the
//! union of its slots' - minus write while the page is ARMED, which means
//! translations were made from code in it.  Arming is how self-modifying code is
//! caught: a later store (a guest JIT rewriting its own code, as V8 does with
//! plain stores into RWX pages) faults, the translations are dropped, and the
//! page is unarmed before the new bytes run.  Only code that itself sits in a
//! guest-writable slot can be rewritten by a store - code in an RX slot changes
//! only through mprotect/mmap, which invalidate on their own - so a page is
//! armed only when a writable slot overlaps the translated bytes, which leaves
//! Wine's PE images untouched where a .text tail shares a host page with a
//! writable section.
//!
//! The reverse direction matters just as much: a kernel copyout that meets a
//! read-only page does not fault, it fails, and a mach reply is destroyed with
//! it.  So the syscall layer unarms every armed page overlapping a buffer the
//! kernel is about to write, and retries once after unarming when a syscall
//! comes back EFAULT with armed pages about.  A counter of currently-armed pages
//! lets that whole check be skipped at zero.
//!
//! Wine's PE loader re-commits over live pages constantly, and the general path
//! costs a memset plus two mprotects per 16 KB page, so a run of whole pages
//! that all have to end up zeroed is replaced with one fresh anonymous mapping.
//! Pages shared with another process are excluded, and so is one specific
//! sibling slot: Wine's syscall-dispatcher slot at 0x7ffe1000, next to
//! KUSER_SHARED_DATA, is physically the shared file every process of the prefix
//! maps.  Zero-filling it for this process zeroes it for all of them, and until
//! this process stores its pointer a few instructions later every syscall
//! elsewhere calls NULL - Steam's CEF children died that way (2026-09-06).  The
//! value is identical in every process, so the slot is left alone.
//!
//! That holds only while ntdll.so loads at the same address everywhere, so a
//! Wine process reserves its identity arena at the fixed base
//! OCERZ_WINE_ARENA_BASE, falling back to the usual placement only if that
//! range is taken.  With the arena wherever the host put it, each process
//! stored a dispatcher address the others had never mapped, and whichever
//! process wrote the shared slot last sent every other one's syscalls into
//! unmapped memory - Wine's notepad died that way while wineboot was still
//! starting services.
//!
//! A guest mmap(MAP_FIXED) that comes back ENOMEM is indistinguishable from real
//! memory pressure inside the guest, and Chromium's allocator treats a refused
//! 4 KB commit as out-of-memory, so OCERZ_MAPFAILLOG names which test in the
//! fixed-mapping path refused instead of leaving it to guesswork.
//!
//! ocerz_mem_overlaps answers whether any part of a range lies in memory these
//! tables describe.  In cache mode every page a guest can name is here, but in
//! native mode the guest's heap is the host's, so a guest that unmaps or
//! protects a buffer native malloc or a native Mach call handed it names memory
//! no table here has ever seen, and native mode passes such a range to the host
//! kernel instead of refusing it.
//!
//! The general mapping path walks the range a 4 KB slot at a time, several
//! times over, and V8 reserves and releases gigabytes at startup, so 1 GB cost
//! 1.8 ms where Rosetta pays nothing.  A mapping onto slots that are all free,
//! starting on a host page, with no shared or armed page in its reach and its
//! guard-only pages uncommitted, ends in exactly the state one host mmap of the
//! data pages gives - zeroed, at the final protection, committed - so it takes
//! that mmap and fills the slot array directly.  A replacing mapping over
//! nothing qualifies too, which is every mapping at an address hint, since that
//! region was created a moment before.  Unmapping releases slots in runs of one
//! owner, and a fully free unshared range is made inaccessible with one mmap.
//! 1 GB reserve and release costs 0.45 ms that way.
//!
//! The low shadow puts the guest's first 12 GB at another host address, so a
//! host pointer below 12 GB that a service or the kernel hands the guest names
//! the guest's own memory at that number, and has to be aliased into the
//! shadow before the guest can read it (see syscall.c).  The identity arena
//! starts at 12 GB, so the kernel placed its mappings in the free host space
//! below it, where Wine and Unity keep their memory too: IOSurface's records
//! landed on numbers the guest already used, where they cannot be aliased,
//! and R.E.P.O. failed to start in three launches of five, on wild pointers
//! in Wine's fault path; with that space reserved, eight launches of ten
//! reached the menu.  A low-shadow process therefore
//! reserves every free host range between 4 GB and 12 GB, at startup and again
//! after each alias, and the kernel maps above the arena instead, where guest
//! and host addresses are the same (OCERZ_NO_LOW_HOLE_FILL=1 turns it off).
//!
//! In native mode the guest calls the host's own libraries, so host pointers
//! below 12 GB reach it all the time: an object from the first malloc region at
//! 4 GB, a structure on the main thread's stack at 5.7 GB, a constant in the
//! shared cache between 6 and 11 GB.  Translated code reads every address below
//! 12 GB through the shadow, so ocerz_mem_pin_host_low remaps each readable host
//! region there into the shadow at the same offset, where the guest reads and
//! writes the host's own pages, and pins it: a fixed mapping, a claim or a
//! shared overlay that touches a pinned range is refused, and an unmap or a
//! protection change leaves the pinned part alone.  It runs once the main image
//! is mapped, and leaves out any page the guest already holds; that is where an
//! x86 executable's fixed segments win over the host, as Wine's loader at 8 GB
//! does over the shared cache.  Ranges the guest never maps stay the host's.
//! The free host space left below 12 GB is then reserved again, as the hole
//! fill above does at startup, so a host allocation made later cannot land
//! where the guest would see the shadow instead of it.  In a process that pins,
//! a value below 64 KB is nobody's memory and crosses unchanged (ocerz_g2h).
//! OCERZ_PINLOG=1 prints each range as it is pinned, OCERZ_NO_LOW_PIN=1 turns
//! pinning off.
//!
//! The host puts the identity arena at the same address launch after launch,
//! so a slid executable and the dylibs the bump allocator places after it land
//! where they did last time.  OCERZ_GUEST_SLIDE moves both up by that many
//! bytes (rounded to a host page, at most 256 MB), which is how the translation
//! cache's image records are checked against a different slide.
//!
//! The x86 commpage is a template plus one live field: the boot time in
//! microseconds at 0xc8 (_COMM_PAGE_BOOTTIME_USEC), read from the host's
//! kern.boottime once.  Left zero, libsystem's _mach_boottime_usec fell back
//! to sysctlbyname("kern.boottime") twice per call, and corecrypto's rng asks
//! for CLOCK_MONOTONIC on every arc4random_buf: four sysctl traps and a
//! gettimeofday each, 48% of a sqlite run that calls randomblob() per row.

use core::ffi::{c_char, c_void};
use core::sync::atomic::{
    AtomicI32, AtomicI64, AtomicPtr, AtomicU8, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence,
};

use crate::globals::{CRITICAL_DEPTH, MODE};
use crate::mode::MODE_NATIVE;
use crate::prelude::*;
use crate::types::{ENOMEM, EUNSUP, Hx, OK, Vec128};
use crate::util::{RacyCell, getenv};

use Ordering::{Acquire, Relaxed, Release};

/// C `OCERZ_COMMPAGE_LO`.
pub const COMMPAGE_LO: u64 = 0x00007fffffe00000;

/// C `OCERZ_COMMPAGE_HI`.
pub const COMMPAGE_HI: u64 = 0x00007fffffe04000;

/// C `OCERZ_LOW_LIMIT`.
pub const LOW_LIMIT: u64 = 0x0000000300000000u64;

/// C `OCERZ_NULL_LIMIT`.
pub const NULL_LIMIT: u64 = 0x0000000000010000u64;

/// C `OCERZ_TOP_LO`.
pub const TOP_LO: u64 = 0x00007ffffe000000;

/// C `OCERZ_TOP_HI`.
pub const TOP_HI: u64 = 0x00007fffffe00000;

/// C `OCERZ_GUEST_PAGE_SIZE`.
pub const GUEST_PAGE_SIZE: u64 = 0x1000u64;

/// C `OCERZ_HOST_PAGE_SIZE`.
pub const HOST_PAGE_SIZE: u64 = 0x4000u64;

/// C `OCERZ_WINE_ARENA_BASE`.
pub const WINE_ARENA_BASE: u64 = 0x7a0000000000u64;

/// Mach VM calls `libc` lacks.
mod mach {
    unsafe extern "C" {
        pub fn mach_vm_allocate(task: u32, addr: *mut u64, size: u64, flags: i32) -> i32;
        pub fn mach_vm_deallocate(task: u32, addr: u64, size: u64) -> i32;
        pub fn mach_vm_region_recurse(
            task: u32,
            addr: *mut u64,
            size: *mut u64,
            depth: *mut u32,
            info: *mut i32,
            cnt: *mut u32,
        ) -> i32;
        pub fn mach_vm_region(
            task: u32,
            addr: *mut u64,
            size: *mut u64,
            flavor: i32,
            info: *mut i32,
            cnt: *mut u32,
            object_name: *mut u32,
        ) -> i32;
        pub fn mach_vm_remap(
            target: u32,
            addr: *mut u64,
            size: u64,
            mask: u64,
            flags: i32,
            src_task: u32,
            src_addr: u64,
            copy: i32,
            cur: *mut i32,
            max: *mut i32,
            inherit: u32,
        ) -> i32;
    }
    pub const VM_FLAGS_FIXED: i32 = 0;
    pub const VM_FLAGS_OVERWRITE: i32 = 0x4000;
    pub const VM_INHERIT_DEFAULT: u32 = 1;
    pub const VM_REGION_BASIC_INFO_64: i32 = 9;
    pub const VM_REGION_BASIC_INFO_COUNT_64: u32 = 9;
    /// `VM_REGION_SUBMAP_SHORT_INFO_COUNT_64`: `sizeof(vm_region_submap_short_info_data_64_t) / 4`.
    pub const SUBMAP_SHORT_INFO_COUNT_64: u32 = 12;
}

/// A host page below the low limit that native mode pinned (mem.c): the guest
/// reads it through its alias in the shadow, and its number is the host's.
#[inline(always)]
pub fn pinned_page(gaddr: u64) -> i32 {
    let pm = PIN_MAP.load(Relaxed);
    if !pm.is_null() && gaddr < LOW_LIMIT {
        // SAFETY: the pin map covers [0, LOW_LIMIT) at one bit per host page, 8 pages per byte.
        let b = unsafe { *pm.add((gaddr >> 17) as usize) };
        return i32::from((b >> ((gaddr >> 14) & 7)) & 1 != 0);
    }
    0
}

/// The guest address's host address (the safe core of [`ocerz_g2h`]).
///
/// In native mode, which pins host memory below 12 GB, a value in the first 64 KB
/// is nobody's memory but often a sentinel handed to host code (objc's empty
/// autorelease pool is token 1), so it crosses as it is.  Cache mode keeps it in
/// the shadow, where its translated code puts it too.
#[inline(always)]
pub fn g2h(gaddr: u64) -> *mut c_void {
    let cp = COMMPAGE.load(Relaxed);
    if !cp.is_null() && (COMMPAGE_LO..COMMPAGE_HI).contains(&gaddr) {
        return cp.wrapping_add((gaddr - COMMPAGE_LO) as usize).cast();
    }
    let low_base = LOW_BASE.load(Relaxed);
    if low_base != 0 {
        if gaddr < LOW_LIMIT {
            if (gaddr < NULL_LIMIT && !PIN_MAP.load(Relaxed).is_null()) || pinned_page(gaddr) != 0 {
                return gaddr as usize as *mut c_void;
            }
            return gaddr.wrapping_add(low_base) as usize as *mut c_void;
        }
        if gaddr.wrapping_sub(TOP_LO) < TOP_HI - TOP_LO {
            return gaddr.wrapping_sub(TOP_LO).wrapping_add(TOP_BASE.load(Relaxed)) as usize as *mut c_void;
        }
    }
    gaddr.wrapping_add(GUEST_BASE.load(Relaxed)) as usize as *mut c_void
}

/// Port of C `ocerz_g2h` (include/ocerz/mem.h).
///
/// # Safety
///
/// Pure address arithmetic; unsafe only because dereferencing the result is.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_g2h(gaddr: u64) -> *mut c_void {
    g2h(gaddr)
}

/// Port of C `ocerz_h2g` (include/ocerz/mem.h).
///
/// # Safety
///
/// Pure address arithmetic.
#[inline(always)]
pub unsafe fn h2g(haddr: *const c_void) -> u64 {
    let h = haddr as usize as u64;
    let low_base = LOW_BASE.load(Relaxed);
    if low_base != 0 {
        if h.wrapping_sub(low_base) < LOW_LIMIT {
            return h.wrapping_sub(low_base);
        }
        let top_base = TOP_BASE.load(Relaxed);
        if h.wrapping_sub(top_base) < TOP_HI - TOP_LO {
            return h.wrapping_sub(top_base).wrapping_add(TOP_LO);
        }
    }
    h.wrapping_sub(GUEST_BASE.load(Relaxed))
}

/// Port of C `ocerz_host_in_guest_space` (include/ocerz/mem.h).
///
/// # Safety
///
/// Pure address arithmetic.
pub unsafe fn host_in_guest_space(haddr: *const c_void) -> i32 {
    let h = haddr as usize as u64;
    let cp = COMMPAGE.load(Relaxed);
    if !cp.is_null() {
        let c = cp as usize as u64;
        if h.wrapping_sub(c) < COMMPAGE_HI - COMMPAGE_LO {
            return 1;
        }
        if GUEST_BASE.load(Relaxed) == 0 && h.wrapping_sub(COMMPAGE_LO) < COMMPAGE_HI - COMMPAGE_LO {
            return 1;
        }
    }
    let low_base = LOW_BASE.load(Relaxed);
    if low_base != 0 {
        if h.wrapping_sub(low_base) < LOW_LIMIT {
            return 1;
        }
        if h.wrapping_sub(TOP_BASE.load(Relaxed)) < TOP_HI - TOP_LO {
            return 1;
        }
        if h.wrapping_sub(TOP_LO) < COMMPAGE_HI - TOP_LO {
            return 1;
        }
        // an address above the window that was given the window's bit by mistake (ocerz_low_spec_ok): the guest's
        // access, to be learned and repeated in full
        if LOW_SPEC_OK.load(Relaxed) != 0 && (h & low_base) != 0 && h.wrapping_sub(low_base) >= LOW_LIMIT {
            return 1;
        }
    }
    i32::from(h.wrapping_sub(GUEST_BASE.load(Relaxed)) < ARENA_HI.load(Relaxed))
}

/// Port of C `ocerz_host_in_guest_reservation` (include/ocerz/mem.h).
///
/// # Safety
///
/// Pure address arithmetic.
pub unsafe fn host_in_guest_reservation(haddr: *const c_void) -> i32 {
    let h = haddr as usize as u64;
    let low_base = LOW_BASE.load(Relaxed);
    if low_base != 0 {
        if h.wrapping_sub(low_base) < LOW_LIMIT {
            return 1;
        }
        if h.wrapping_sub(TOP_BASE.load(Relaxed)) < TOP_HI - TOP_LO {
            return 1;
        }
    }
    let g = h.wrapping_sub(GUEST_BASE.load(Relaxed));
    i32::from(g >= ARENA_LO.load(Relaxed) && g < ARENA_HI.load(Relaxed))
}

/// Port of C `ocerz_ld` (include/ocerz/mem.h).
#[inline(always)]
pub fn ld(gaddr: u64, size: i32) -> u64 {
    let p = g2h(gaddr);
    // SAFETY: the guest address contract: `p` is the host address of guest memory the caller may read, as in C.
    // An unmapped address faults into the signal handler exactly as the C load did.
    unsafe {
        match size {
            1 => return u64::from(AtomicU8::from_ptr(p.cast()).load(Acquire)),
            2 if (p as usize) & 1 == 0 => return u64::from(AtomicU16::from_ptr(p.cast()).load(Acquire)),
            4 if (p as usize) & 3 == 0 => return u64::from(AtomicU32::from_ptr(p.cast()).load(Acquire)),
            8 if (p as usize) & 7 == 0 => return AtomicU64::from_ptr(p.cast()).load(Acquire),
            _ => {}
        }
        let mut v: u64 = 0;
        core::ptr::copy_nonoverlapping(p.cast::<u8>(), (&raw mut v).cast::<u8>(), size as usize);
        fence(Acquire);
        v
    }
}

/// Port of C `ocerz_st` (include/ocerz/mem.h).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_st(gaddr: u64, size: i32, v: u64) {
    use crate::vm::{WATCH_ADDR, WATCH_LEN, WATCH_SHADOW, WATCH_VAL, watch_hit};
    let wa = WATCH_ADDR.load(Relaxed);
    if wa != 0 && gaddr < wa.wrapping_add(WATCH_LEN.load(Relaxed)) && gaddr.wrapping_add(size as u64) > wa {
        watch_hit(gaddr, size, v, 0);
    }
    let wv = WATCH_VAL.load(Relaxed);
    if wv != 0 && v == wv {
        watch_hit(gaddr, size, v, 0);
    }
    let low_base = LOW_BASE.load(Relaxed);
    if WATCH_SHADOW.load(Relaxed) != 0 && low_base != 0 && size == 8 && v.wrapping_sub(low_base) < LOW_LIMIT {
        watch_hit(gaddr, size, v, 0);
    }
    let p = g2h(gaddr);
    // SAFETY: the guest address contract, as for `ld`.
    unsafe {
        match size {
            1 => {
                AtomicU8::from_ptr(p.cast()).store(v as u8, Release);
                return;
            }
            2 if (p as usize) & 1 == 0 => {
                AtomicU16::from_ptr(p.cast()).store(v as u16, Release);
                return;
            }
            4 if (p as usize) & 3 == 0 => {
                AtomicU32::from_ptr(p.cast()).store(v as u32, Release);
                return;
            }
            8 if (p as usize) & 7 == 0 => {
                AtomicU64::from_ptr(p.cast()).store(v, Release);
                return;
            }
            _ => {}
        }
        fence(Release);
        core::ptr::copy_nonoverlapping((&raw const v).cast::<u8>(), p.cast::<u8>(), size as usize);
    }
}

/// Port of C `ocerz_ld128` (include/ocerz/mem.h).
#[inline(always)]
pub fn ld128(gaddr: u64) -> Vec128 {
    let p = g2h(gaddr);
    // SAFETY: the guest address contract, as for `ld`.
    unsafe {
        if (p as usize) & 7 == 0 {
            let q = p.cast::<u64>();
            Vec128 {
                lo: AtomicU64::from_ptr(q).load(Acquire),
                hi: AtomicU64::from_ptr(q.add(1)).load(Acquire),
            }
        } else {
            let mut v = Vec128 { lo: 0, hi: 0 };
            core::ptr::copy_nonoverlapping(p.cast::<u8>(), (&raw mut v).cast::<u8>(), 16);
            fence(Acquire);
            v
        }
    }
}

/// Port of C `ocerz_st128` (include/ocerz/mem.h).
#[inline(always)]
pub fn st128(gaddr: u64, v: Vec128) {
    use crate::vm::{WATCH_ADDR, WATCH_SHADOW, WATCH_VAL, watch_hit};
    let wa = WATCH_ADDR.load(Relaxed);
    if wa != 0 && wa.wrapping_sub(gaddr) < 16 {
        watch_hit(gaddr, 16, v.lo, v.hi);
    }
    let wv = WATCH_VAL.load(Relaxed);
    if wv != 0 && (v.lo == wv || v.hi == wv) {
        watch_hit(gaddr, 16, v.lo, v.hi);
    }
    let low_base = LOW_BASE.load(Relaxed);
    if WATCH_SHADOW.load(Relaxed) != 0
        && low_base != 0
        && (v.lo.wrapping_sub(low_base) < LOW_LIMIT || v.hi.wrapping_sub(low_base) < LOW_LIMIT)
    {
        watch_hit(gaddr, 16, v.lo, v.hi);
    }
    let p = g2h(gaddr);
    // SAFETY: the guest address contract, as for `ld`.
    unsafe {
        if (p as usize) & 7 == 0 {
            let q = p.cast::<u64>();
            AtomicU64::from_ptr(q).store(v.lo, Release);
            AtomicU64::from_ptr(q.add(1)).store(v.hi, Release);
        } else {
            fence(Release);
            core::ptr::copy_nonoverlapping((&raw const v).cast::<u8>(), p.cast::<u8>(), 16);
        }
    }
}

/// C `OCERZ_GUEST_PAGE` (src/mem.c:130).
const GUEST_PAGE: u64 = crate::mem::GUEST_PAGE_SIZE;

/// C `OCERZ_HOST_PAGE` (src/mem.c:131).
const HOST_PAGE: u64 = crate::mem::HOST_PAGE_SIZE;

// Thin wrappers over the libc calls that rework host mappings of the guest arena.  Each is sound for the
// reason every use is: the range is guest memory this module owns and manages under `map_lock`.

/// `mprotect`; true on success.
fn mprotect(hp: *mut c_void, len: u64, prot: i32) -> bool {
    // SAFETY: changes the protection of host pages of the guest arena, which this module owns.
    unsafe { libc::mprotect(hp, len as usize, prot) == 0 }
}

/// `mmap(hp, len, prot, MAP_ANON | MAP_PRIVATE | MAP_FIXED, -1, 0) == hp`.
fn mmap_fixed(hp: *mut c_void, len: u64, prot: i32) -> bool {
    // SAFETY: replaces host pages of the guest arena (or of memory reserved for it) with fresh anonymous ones.
    unsafe {
        libc::mmap(
            hp,
            len as usize,
            prot,
            libc::MAP_ANON | libc::MAP_PRIVATE | libc::MAP_FIXED,
            -1,
            0,
        ) == hp
    }
}

static MAP_LOCK: RacyCell<libc::pthread_mutex_t> = RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `map_lock_acquire` (src/mem.c:137).
fn map_lock_acquire() {
    CRITICAL_DEPTH.with(|d| d.set(d.get() + 1));
    static LG: AtomicI32 = AtomicI32::new(-1);
    let mut lg = LG.load(Relaxed);
    if lg < 0 {
        lg = i32::from(getenv(c"OCERZ_JITLOCKLOG").is_some());
        LG.store(lg, Relaxed);
    }
    if lg != 0 && crate::jit::jit_lock_held_self() != 0 {
        static ONCE: AtomicI32 = AtomicI32::new(0);
        if ONCE.fetch_add(1, Relaxed) < 6 {
            // SAFETY: getpid has no preconditions.
            let pid = unsafe { libc::getpid() };
            diag!(
                "ocerz: LOCKORDER[{}] map_lock wanted while holding jit_lock (ABBA risk)\n",
                pid
            );
        }
    }
    // SAFETY: MAP_LOCK is a statically initialised process-wide mutex.
    unsafe { libc::pthread_mutex_lock(MAP_LOCK.get()) };
}

/// Port of C `map_lock_release` (src/mem.c:151).
fn map_lock_release() {
    // SAFETY: the calling thread holds MAP_LOCK (taken by map_lock_acquire).
    unsafe { libc::pthread_mutex_unlock(MAP_LOCK.get()) };
    CRITICAL_DEPTH.with(|d| d.set(d.get() - 1));
}

static G_INITGATE_M: RacyCell<libc::pthread_mutex_t> = RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

static G_INITGATE_CV: RacyCell<libc::pthread_cond_t> = RacyCell::new(libc::PTHREAD_COND_INITIALIZER);

static G_INIT_RELEASED: AtomicI32 = AtomicI32::new(1);

fn initgate_lock() {
    // SAFETY: G_INITGATE_M is a statically initialised process-wide mutex.
    unsafe { libc::pthread_mutex_lock(G_INITGATE_M.get()) };
}

fn initgate_unlock() {
    // SAFETY: the caller holds G_INITGATE_M.
    unsafe { libc::pthread_mutex_unlock(G_INITGATE_M.get()) };
}

/// Port of C `ocerz_init_gate_arm` (src/mem.c:161).
pub fn init_gate_arm() {
    initgate_lock();
    G_INIT_RELEASED.store(if getenv(c"WINEARCH").is_some() { 0 } else { 1 }, Relaxed);
    initgate_unlock();
}

/// Port of C `ocerz_init_gate_release` (src/mem.c:168).
pub fn init_gate_release() {
    initgate_lock();
    if G_INIT_RELEASED.load(Relaxed) == 0 {
        G_INIT_RELEASED.store(1, Relaxed);
        // SAFETY: the condition variable is statically initialised.
        unsafe { libc::pthread_cond_broadcast(G_INITGATE_CV.get()) };
        if getenv(c"OCERZ_THRLOG").is_some() {
            // SAFETY: getpid has no preconditions.
            let pid = unsafe { libc::getpid() };
            diag!("ocerz: INITGATE released pid={}\n", pid);
        }
    }
    initgate_unlock();
}

/// Port of C `ocerz_init_gate_wait` (src/mem.c:180).
pub fn init_gate_wait() {
    initgate_lock();
    while G_INIT_RELEASED.load(Relaxed) == 0 {
        // SAFETY: the mutex is held, as pthread_cond_wait requires.
        unsafe { libc::pthread_cond_wait(G_INITGATE_CV.get(), G_INITGATE_M.get()) };
    }
    initgate_unlock();
}

/// Port of C `ocerz_init_gate_prefork` (src/mem.c:188).
pub fn init_gate_prefork() {
    initgate_lock();
}

/// Port of C `ocerz_init_gate_postfork_parent` (src/mem.c:193).
pub fn init_gate_postfork_parent() {
    initgate_unlock();
}

/// Port of C `ocerz_init_gate_postfork_child` (src/mem.c:198).
pub fn init_gate_postfork_child() {
    G_INIT_RELEASED.store(1, Relaxed);
    initgate_unlock();
}

/// C `uint64_t ocerz_guest_base`.
pub static GUEST_BASE: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_arena_lo`.
pub static ARENA_LO: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_arena_hi`.
pub static ARENA_HI: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_guest_slide`.
pub static GUEST_SLIDE: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_low_base`.
pub static LOW_BASE: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_top_base`.
pub static TOP_BASE: AtomicU64 = AtomicU64::new(0);

/// C `int ocerz_low_spec_ok`: the low window's base is one bit and what a high address with that bit set by
/// mistake would reach is kept unmapped, so a translated access may set the bit without testing the address
/// (src/jit.c, "an orr for a guard").
pub static LOW_SPEC_OK: AtomicI32 = AtomicI32::new(0);

/// C `uint8_t * ocerz_commpage`.
pub static COMMPAGE: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t bump_next` (src/mem.c:213).
static BUMP_NEXT: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t alloc_floor` (src/mem.c:214).
static ALLOC_FLOOR: AtomicU64 = AtomicU64::new(0);

/// Port of C `align_up` (src/mem.c:216).
fn align_up(value: u64, align: u64) -> u64 {
    value.wrapping_add(align - 1) & !(align - 1)
}

const MEM_SLOT_OWNER_MASK: u32 = 0x00ffffff;
const MEM_SLOT_PROT_SHIFT: u32 = 24;
const MEM_SLOT_PROT_MASK: u32 = 0x07000000;
const MEM_SLOT_GUARD: u32 = 0x80000000;

const MEM_SHARED_SLOT_MASK: u8 = 0x0f;
const MEM_SHARED_PADDED: u8 = 0x40;
const MEM_SHARED_PHYSICAL: u8 = 0x80;

/// C `MemOwner` (mem.c:230).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MemOwner {
    pub guard_lo: u64,
    pub guard_hi: u64,
    pub live_slots: u32,
    pub next_free: u32,
    pub region: u16,
    pub active: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(MemOwner, guard_lo) == 0);
    assert!(core::mem::offset_of!(MemOwner, guard_hi) == 8);
    assert!(core::mem::offset_of!(MemOwner, live_slots) == 16);
    assert!(core::mem::offset_of!(MemOwner, next_free) == 20);
    assert!(core::mem::offset_of!(MemOwner, region) == 24);
    assert!(core::mem::offset_of!(MemOwner, active) == 26);
    assert!(core::mem::size_of::<MemOwner>() == 32);
    assert!(core::mem::align_of::<MemOwner>() == 8);
};

impl Default for MemOwner {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `MemRegion` (mem.c:239).
///
/// The arrays are `calloc`ed by `region_add` for `[glo, ghi)` and never freed or moved; a region, once
/// published, is only read through shared references, and its arrays are changed under `map_lock` (or by the
/// atomics the C used).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MemRegion {
    pub glo: u64,
    pub ghi: u64,
    pub bm: *mut u8,
    pub shared: *mut u8,
    pub armed: *mut u8,
    pub slots: *mut u32,
    pub used: *mut u64,
    pub edge: *mut u64,
}

const _: () = {
    assert!(core::mem::offset_of!(MemRegion, glo) == 0);
    assert!(core::mem::offset_of!(MemRegion, ghi) == 8);
    assert!(core::mem::offset_of!(MemRegion, bm) == 16);
    assert!(core::mem::offset_of!(MemRegion, shared) == 24);
    assert!(core::mem::offset_of!(MemRegion, armed) == 32);
    assert!(core::mem::offset_of!(MemRegion, slots) == 40);
    assert!(core::mem::offset_of!(MemRegion, used) == 48);
    assert!(core::mem::offset_of!(MemRegion, edge) == 56);
    assert!(core::mem::size_of::<MemRegion>() == 64);
    assert!(core::mem::align_of::<MemRegion>() == 8);
};

impl Default for MemRegion {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

const MEM_REGION_MAX: usize = 128;

static REGIONS: RacyCell<[MemRegion; MEM_REGION_MAX]> =
    // SAFETY: all-zero bytes are a valid `[MemRegion; 128]`, as for the C static.
    RacyCell::new(unsafe { core::mem::zeroed() });

static G_ARMED_LIVE: AtomicI64 = AtomicI64::new(0);

static REGION_N: AtomicI32 = AtomicI32::new(0);

static OWNERS: AtomicPtr<MemOwner> = AtomicPtr::new(core::ptr::null_mut());

static OWNER_N: AtomicU32 = AtomicU32::new(0);

static OWNER_CAP: AtomicU32 = AtomicU32::new(0);

static OWNER_FREE: AtomicU32 = AtomicU32::new(0);

const CP_BOOTTIME_USEC: usize = 0xc8;

/// The region at index `k` (`k` below the published count, or being filled by `region_add`).
fn region_at(k: usize) -> &'static MemRegion {
    // SAFETY: REGIONS is a static array; entries below the published count are never modified again, and the one
    // being added is only read after the release store that publishes it.
    unsafe { &(*REGIONS.get())[k] }
}

/// The index of `r` in [`REGIONS`] (C `r - regions`).
fn region_index(r: &MemRegion) -> usize {
    // SAFETY: `r` points into REGIONS (every region reference comes from `region_at`).
    unsafe { (r as *const MemRegion).offset_from((*REGIONS.get()).as_ptr()) as usize }
}

/// The owner record for `id` (1-based); callers hold `map_lock`.
fn owner(id: u32) -> &'static mut MemOwner {
    // SAFETY: `id` is within `owner_n`, the table is never freed, and the caller holds `map_lock`, which
    // serialises every writer; no caller keeps two of these at once.
    unsafe { &mut *OWNERS.load(Relaxed).add(id as usize - 1) }
}

/// Port of C `ocerz_commpage_init` (src/mem.c:262).
pub fn commpage_init() {
    if !COMMPAGE.load(Relaxed).is_null() {
        return;
    }
    // SAFETY: plain calloc of a 16 KB page.
    let cp = unsafe { libc::calloc(1, 0x4000) }.cast::<u8>();
    if cp.is_null() {
        return;
    }
    static TMPL: [u8; 0x70] = [
        0x63, 0x6f, 0x6d, 0x6d, 0x70, 0x61, 0x67, 0x65, 0x20, 0x36, 0x34, 0x2d, 0x62, 0x69, 0x74, 0x00, 0xaf, 0x1f,
        0x0c, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0e, 0x00, 0xaf, 0x1f, 0x0c, 0x00,
        0x00, 0x00, 0x40, 0x00, 0xad, 0xdb, 0xba, 0x00, 0x00, 0x00, 0x00, 0x00, 0xe8, 0x03, 0x00, 0x00, 0x0c, 0x0c,
        0x0c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0xec, 0x5e, 0x3b, 0x57, 0x00, 0x00, 0x00, 0x00,
        0x01, 0x00, 0x00, 0x00, 0x00, 0x0e, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00,
    ];
    // SAFETY: `cp` is a zeroed 16 KB allocation, larger than every offset written below.
    let page = unsafe { core::slice::from_raw_parts_mut(cp, 0x4000) };
    page[..TMPL.len()].copy_from_slice(&TMPL);
    // The CPU counts and the memory size are this Mac's, as the kernel's commpage (Rosetta's) has them.  The
    // template's are another machine's, 12 CPUs and 32 GB against this one's 10 and 16 GB from sysctl, and a
    // program that sized its threads or caches from the commpage got the other machine's.
    let sysctl_int = |name: &core::ffi::CStr| -> Option<i32> {
        let mut n: i32 = 0;
        let mut nl = size_of::<i32>();
        // SAFETY: `n` and `nl` are valid for the sysctl to fill.
        let rc = unsafe { libc::sysctlbyname(name.as_ptr(), (&raw mut n).cast(), &mut nl, core::ptr::null_mut(), 0) };
        (rc == 0).then_some(n)
    };
    if let Some(n) = sysctl_int(c"hw.logicalcpu_max").filter(|&n| n > 0 && n < 256) {
        page[0x12] = n as u8;
        page[0x22] = n as u8;
        page[0x36] = n as u8;
    }
    if let Some(n) = sysctl_int(c"hw.activecpu").filter(|&n| n > 0 && n < 256) {
        page[0x34] = n as u8;
    }
    if let Some(n) = sysctl_int(c"hw.physicalcpu_max").filter(|&n| n > 0 && n < 256) {
        page[0x35] = n as u8;
    }
    let mut mem: u64 = 0;
    let mut ml = size_of::<u64>();
    // SAFETY: `mem` and `ml` are valid for the sysctl to fill.
    let rc = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut mem).cast(),
            &mut ml,
            core::ptr::null_mut(),
            0,
        )
    };
    if rc == 0 && mem != 0 {
        page[0x38..0x40].copy_from_slice(&mem.to_ne_bytes());
    }
    let mut bt = libc::timeval { tv_sec: 0, tv_usec: 0 };
    let mut btl = size_of::<libc::timeval>();
    // SAFETY: `bt` and `btl` are valid for the sysctl to fill.
    let rc = unsafe {
        libc::sysctlbyname(
            c"kern.boottime".as_ptr(),
            (&raw mut bt).cast(),
            &mut btl,
            core::ptr::null_mut(),
            0,
        )
    };
    if rc == 0 && btl == size_of::<libc::timeval>() {
        let us = (bt.tv_sec as u64).wrapping_mul(1000000).wrapping_add(bt.tv_usec as u64);
        page[CP_BOOTTIME_USEC..CP_BOOTTIME_USEC + 8].copy_from_slice(&us.to_ne_bytes());
    }
    COMMPAGE.store(cp, Relaxed);
}

/// Port of C `round_down` (src/mem.c:305).
fn round_down(v: u64) -> u64 {
    v & !(HOST_PAGE - 1)
}

/// Port of C `round_up` (src/mem.c:310).
fn round_up(v: u64) -> u64 {
    v.wrapping_add(HOST_PAGE - 1) & !(HOST_PAGE - 1)
}

/// Port of C `guest_round_down` (src/mem.c:315).
fn guest_round_down(v: u64) -> u64 {
    v & !(GUEST_PAGE - 1)
}

/// Port of C `guest_round_up` (src/mem.c:320).
fn guest_round_up(v: u64) -> u64 {
    v.wrapping_add(GUEST_PAGE - 1) & !(GUEST_PAGE - 1)
}

/// Port of C `host_prot` (src/mem.c:325).
fn host_prot(prot: i32) -> i32 {
    let mut p = 0;
    if prot & libc::PROT_READ != 0 {
        p |= libc::PROT_READ;
    }
    if prot & libc::PROT_WRITE != 0 {
        p |= libc::PROT_READ | libc::PROT_WRITE;
    }
    if prot & libc::PROT_EXEC != 0 {
        p |= libc::PROT_READ;
    }
    p
}

impl MemRegion {
    /// Port of C `page_host_prot` (src/mem.c:336).
    fn page_host_prot(&self, i: usize, guest_prot: i32) -> i32 {
        let mut p = host_prot(guest_prot);
        if self.armed_at(i) != 0 {
            p &= !libc::PROT_WRITE;
        }
        p
    }

    /// Port of C `pg_index` (src/mem.c:355).
    fn pg_index(&self, gaddr: u64) -> usize {
        ((round_down(gaddr).wrapping_sub(self.glo)) / HOST_PAGE) as usize
    }

    /// Port of C `slot_index` (src/mem.c:360).
    fn slot_index(&self, gaddr: u64) -> usize {
        ((guest_round_down(gaddr).wrapping_sub(self.glo)) / GUEST_PAGE) as usize
    }

    /// Port of C `slot_load` (src/mem.c:365).
    fn slot_load(&self, i: usize) -> u32 {
        if self.slots.is_null() {
            return 0;
        }
        // SAFETY: `slots` has one word per guest page of the region and `i` is a slot of it.
        unsafe { AtomicU32::from_ptr(self.slots.add(i)).load(Acquire) }
    }

    /// Port of C `region_slots` (src/mem.c:390).
    fn region_slots(&self) -> usize {
        ((self.ghi - self.glo) / GUEST_PAGE) as usize
    }

    /// The `slots` array as a mutable slice over `[i0, i0 + n)`; callers hold `map_lock`.
    #[allow(clippy::mut_from_ref)] // the region is shared, and the lock makes the borrow unique
    fn slots_mut(&self, i0: usize, n: usize) -> &mut [u32] {
        // SAFETY: `slots` has one word per guest page of the region, `[i0, i0 + n)` lies inside it, and writers
        // are serialised by `map_lock`.  Concurrent lock-free readers use atomic loads of single words, which is
        // what the C did.
        unsafe { core::slice::from_raw_parts_mut(self.slots.add(i0), n) }
    }

    /// Port of C `slot_edge_sync` (src/mem.c:438).
    fn slot_edge_sync(&self, i: usize) {
        if i >= self.region_slots() {
            return;
        }
        let prev = if i != 0 { slot_class(self.slot_load(i - 1)) } else { 0 };
        word_bit_put(self.edge, i, i32::from(slot_class(self.slot_load(i)) != prev));
    }

    /// Port of C `slot_edges_uniform` (src/mem.c:446).
    fn slot_edges_uniform(&self, i0: usize, i1: usize) {
        if i0 >= i1 {
            return;
        }
        word_bits_fill(self.edge, i0, i1, 0);
        self.slot_edge_sync(i0);
        self.slot_edge_sync(i1);
    }

    /// Port of C `slot_store` (src/mem.c:455).
    fn slot_store(&self, i: usize, value: u32) {
        if self.slots.is_null() {
            return;
        }
        // SAFETY: as for `slot_load`.
        unsafe { AtomicU32::from_ptr(self.slots.add(i)).store(value, Release) };
        word_bit_put(self.used, i, i32::from(value != 0));
        self.slot_edge_sync(i);
        self.slot_edge_sync(i + 1);
    }

    /// Port of C `bit_test` (src/mem.c:465).
    fn bit_test(&self, i: usize) -> i32 {
        if self.bm.is_null() {
            return 0;
        }
        // SAFETY: `bm` has one bit per host page of the region.
        let b = unsafe { AtomicU8::from_ptr(self.bm.add(i >> 3)).load(Acquire) };
        i32::from(b & (1u8 << (i & 7)) != 0)
    }

    /// Port of C `bit_set` (src/mem.c:471).
    fn bit_set(&self, i: usize) {
        if !self.bm.is_null() {
            // SAFETY: as for `bit_test`.
            unsafe { AtomicU8::from_ptr(self.bm.add(i >> 3)).fetch_or(1u8 << (i & 7), Release) };
        }
    }

    /// Port of C `bit_clr` (src/mem.c:478).
    fn bit_clr(&self, i: usize) {
        if !self.bm.is_null() {
            // SAFETY: as for `bit_test`.
            unsafe { AtomicU8::from_ptr(self.bm.add(i >> 3)).fetch_and(!(1u8 << (i & 7)), Release) };
        }
    }

    /// Port of C `shared_load` (src/mem.c:485).
    fn shared_load(&self, i: usize) -> u8 {
        if self.shared.is_null() {
            return 0;
        }
        // SAFETY: `shared` has one byte per host page of the region.
        unsafe { *self.shared.add(i) }
    }

    /// Port of C `shared_store` (src/mem.c:490).
    fn shared_store(&self, i: usize, value: u8) {
        if !self.shared.is_null() {
            // SAFETY: as for `shared_load`; writers hold `map_lock`.
            unsafe { *self.shared.add(i) = value };
        }
    }

    /// `armed[i]`, 0 when the region has no armed array.
    fn armed_at(&self, i: usize) -> u8 {
        if self.armed.is_null() {
            return 0;
        }
        // SAFETY: `armed` has one byte per host page of the region.
        unsafe { *self.armed.add(i) }
    }

    /// `armed[i] = v`.
    fn armed_set(&self, i: usize, v: u8) {
        if !self.armed.is_null() {
            // SAFETY: as for `armed_at`; writers hold `map_lock`.
            unsafe { *self.armed.add(i) = v };
        }
    }

    /// `if (armed[i]) { armed[i] = 0; g_armed_live-- }`.
    fn disarm_counted(&self, i: usize) {
        if self.armed_at(i) != 0 {
            self.armed_set(i, 0);
            G_ARMED_LIVE.fetch_sub(1, Relaxed);
        }
    }
}

/// Port of C `region_for_range` (src/mem.c:344).
fn region_for_range(lo: u64, hi: u64) -> Option<&'static MemRegion> {
    if hi <= lo {
        return None;
    }
    let n = REGION_N.load(Acquire);
    (0..n as usize).map(region_at).find(|r| lo >= r.glo && hi <= r.ghi)
}

/// Port of C `slot_owner` (src/mem.c:370).
fn slot_owner(state: u32) -> u32 {
    state & MEM_SLOT_OWNER_MASK
}

/// Port of C `slot_is_data` (src/mem.c:375).
fn slot_is_data(state: u32) -> i32 {
    i32::from(slot_owner(state) != 0 && state & MEM_SLOT_GUARD == 0)
}

/// Port of C `slot_data_state` (src/mem.c:380).
fn slot_data_state(owner: u32, prot: i32) -> u32 {
    owner | (((prot & 7) as u32) << MEM_SLOT_PROT_SHIFT)
}

/// Port of C `slot_class` (src/mem.c:385).
fn slot_class(state: u32) -> u32 {
    if slot_is_data(state) != 0 {
        8 | ((state & MEM_SLOT_PROT_MASK) >> MEM_SLOT_PROT_SHIFT)
    } else {
        0
    }
}

/// The protection bits of a data slot state.
fn slot_prot(state: u32) -> u32 {
    (state & MEM_SLOT_PROT_MASK) >> MEM_SLOT_PROT_SHIFT
}

/// Port of C `word_bit_put` (src/mem.c:395).
fn word_bit_put(w: *mut u64, i: usize, on: i32) {
    // SAFETY: `w` is a bitmap with a bit for every slot of its region and `i` is one of them; writers hold
    // `map_lock`.
    unsafe {
        if on != 0 {
            *w.add(i >> 6) |= 1u64 << (i & 63);
        } else {
            *w.add(i >> 6) &= !(1u64 << (i & 63));
        }
    }
}

/// Port of C `word_bits_fill` (src/mem.c:403).
fn word_bits_fill(w: *mut u64, mut i0: usize, i1: usize, on: i32) {
    while i0 < i1 && (i0 & 63) != 0 {
        word_bit_put(w, i0, on);
        i0 += 1;
    }
    while i0 + 64 <= i1 {
        // SAFETY: the whole word lies inside the bitmap, as `i0 + 64 <= i1`.
        unsafe { *w.add(i0 >> 6) = if on != 0 { !0u64 } else { 0 } };
        i0 += 64;
    }
    while i0 < i1 {
        word_bit_put(w, i0, on);
        i0 += 1;
    }
}

/// Port of C `word_bit_next` (src/mem.c:413).
fn word_bit_next(w: *const u64, mut i: usize, n: usize, on: i32) -> usize {
    while i < n {
        // SAFETY: `i < n` and the bitmap holds `n` bits.
        let word = unsafe { *w.add(i >> 6) };
        let v = (if on != 0 { word } else { !word }) & (!0u64 << (i & 63));
        if v != 0 {
            let j = (i & !63usize) + v.trailing_zeros() as usize;
            return if j < n { j } else { n };
        }
        i = (i | 63) + 1;
    }
    n
}

/// Port of C `word_bit_prev` (src/mem.c:426).
fn word_bit_prev(w: *const u64, mut i: usize) -> usize {
    loop {
        // SAFETY: `i` is a bit index inside the bitmap.
        let word = unsafe { *w.add(i >> 6) };
        let v = word & (!0u64 >> (63 - (i & 63)));
        if v != 0 {
            return (i & !63usize) + 63 - v.leading_zeros() as usize;
        }
        if i < 64 {
            return 0;
        }
        i = (i & !63usize) - 1;
    }
}

/// Port of C `shared_slot_bit` (src/mem.c:496).
fn shared_slot_bit(gaddr: u64) -> u8 {
    1u8 << ((gaddr & (HOST_PAGE - 1)) / GUEST_PAGE)
}

/// Port of C `region_add` (src/mem.c:502).
fn region_add(glo: u64, ghi: u64) -> Option<&'static MemRegion> {
    let n = REGION_N.load(Relaxed) as usize;
    if n >= MEM_REGION_MAX {
        return None;
    }
    let npages = (ghi - glo) / HOST_PAGE;
    let nslots = (ghi - glo) / GUEST_PAGE;
    // SAFETY: plain callocs; the results are checked below.
    let (bm, shared, armed, slots, used, edge) = unsafe {
        (
            libc::calloc(1, npages.div_ceil(8) as usize).cast::<u8>(),
            libc::calloc(npages as usize, 1).cast::<u8>(),
            libc::calloc(npages as usize, 1).cast::<u8>(),
            libc::calloc(nslots as usize, 4).cast::<u32>(),
            libc::calloc(nslots.div_ceil(64) as usize, 8).cast::<u64>(),
            libc::calloc(nslots.div_ceil(64) as usize, 8).cast::<u64>(),
        )
    };
    if bm.is_null() || shared.is_null() || armed.is_null() || slots.is_null() || used.is_null() || edge.is_null() {
        // SAFETY: each pointer is null or a calloc result, never used again.
        unsafe {
            libc::free(bm.cast());
            libc::free(shared.cast());
            libc::free(armed.cast());
            libc::free(slots.cast());
            libc::free(used.cast());
            libc::free(edge.cast());
        }
        return None;
    }
    // SAFETY: slot `n` is not yet published, and region_add runs under `map_lock` (or at startup), so nobody else
    // writes the array.
    unsafe {
        (*REGIONS.get())[n] = MemRegion {
            glo,
            ghi,
            bm,
            shared,
            armed,
            slots,
            used,
            edge,
        }
    };
    REGION_N.store(n as i32 + 1, Release);
    Some(region_at(n))
}

/// Port of C `guest_range` (src/mem.c:536).
fn guest_range(gaddr: u64, len: u64, lo: &mut u64, hi: &mut u64) -> bool {
    if len == 0 || gaddr > u64::MAX - len {
        return false;
    }
    let end = gaddr + len;
    if end > u64::MAX - (GUEST_PAGE - 1) {
        return false;
    }
    *lo = guest_round_down(gaddr);
    *hi = guest_round_up(end);
    *lo < *hi
}

/// Port of C `allocation_guard_end` (src/mem.c:548).
fn allocation_guard_end(data_hi: u64, guard_hi: &mut u64) -> bool {
    if data_hi > u64::MAX - (HOST_PAGE - 1) {
        return false;
    }
    let aligned = round_up(data_hi);
    if aligned > u64::MAX - HOST_PAGE {
        return false;
    }
    *guard_hi = aligned + HOST_PAGE;
    true
}

/// Port of C `map_refuse` (src/mem.c:559).
fn map_refuse(site: i32, lo: u64, hi: u64, rc: i32) -> i32 {
    static LG: AtomicI32 = AtomicI32::new(-1);
    let mut lg = LG.load(Relaxed);
    if lg < 0 {
        lg = i32::from(getenv(c"OCERZ_MAPFAILLOG").is_some());
        LG.store(lg, Relaxed);
    }
    if lg != 0 {
        // SAFETY: getpid has no preconditions.
        let pid = unsafe { libc::getpid() };
        diag!(
            "ocerz: MAPFAIL[{}] site={} range=[{},{}) rc={}\n",
            pid,
            site,
            Hx(lo),
            Hx(hi),
            rc
        );
    }
    rc
}

const PIN_MAX: usize = 256;

/// C `static struct { uint64_t lo, hi; } g_pin[PIN_MAX]` (src/mem.c:571).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GPinT {
    pub lo: u64,
    pub hi: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GPinT, lo) == 0);
    assert!(core::mem::offset_of!(GPinT, hi) == 8);
    assert!(core::mem::size_of::<GPinT>() == 16);
    assert!(core::mem::align_of::<GPinT>() == 8);
};

static G_PIN: RacyCell<[GPinT; PIN_MAX]> = RacyCell::new([GPinT { lo: 0, hi: 0 }; PIN_MAX]);

static G_PIN_N: AtomicI32 = AtomicI32::new(0);

/// C `uint8_t * ocerz_pin_map`.
pub static PIN_MAP: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());

/// The pinned ranges so far (written under `map_lock`, or while the first pins are made at startup).
fn pins() -> &'static mut [GPinT; PIN_MAX] {
    // SAFETY: G_PIN is only changed by `pin_add`, which runs under `map_lock` or from the single startup
    // path, and entries below `g_pin_n` are not rewritten except to extend `hi`.
    unsafe { &mut *G_PIN.get() }
}

/// Port of C `pinned_overlap` (src/mem.c:575).
fn pinned_overlap(lo: u64, hi: u64) -> i32 {
    let n = G_PIN_N.load(Relaxed) as usize;
    i32::from(pins()[..n].iter().any(|p| lo < p.hi && hi > p.lo))
}

/// Port of C `ocerz_mem_pinned` (src/mem.c:583).
pub fn mem_pinned(gaddr: u64, len: u64) -> i32 {
    i32::from(G_PIN_N.load(Relaxed) != 0 && len != 0 && pinned_overlap(gaddr, gaddr.wrapping_add(len)) != 0)
}

/// Calls fn on each part of [lo, hi) outside the pinned ranges, in order, and
/// answers the first failure.
fn for_unpinned(mut lo: u64, hi: u64, f: fn(u64, u64, i32) -> i32, arg: i32) -> i32 {
    while lo < hi {
        let mut end = hi;
        let mut skip = 0u64;
        let n = G_PIN_N.load(Relaxed) as usize;
        for p in &pins()[..n] {
            if p.hi <= lo || p.lo >= hi {
                continue;
            }
            if p.lo <= lo {
                if p.hi > skip {
                    skip = p.hi;
                }
            } else if p.lo < end {
                end = p.lo;
            }
        }
        if skip != 0 {
            lo = skip;
            continue;
        }
        let rc = f(lo, end, arg);
        if rc != OK {
            return rc;
        }
        lo = end;
    }
    OK
}

/// Port of C `owner_create_locked` (src/mem.c:616).
fn owner_create_locked(r: &MemRegion, live_slots: u32, guard_lo: u64, guard_hi: u64) -> u32 {
    let id;
    let free = OWNER_FREE.load(Relaxed);
    if free != 0 {
        id = free;
        OWNER_FREE.store(owner(id).next_free, Relaxed);
    } else {
        let n = OWNER_N.load(Relaxed);
        if n == MEM_SLOT_OWNER_MASK {
            return 0;
        }
        let cap = OWNER_CAP.load(Relaxed);
        if n == cap {
            let mut new_cap = if cap != 0 { cap.wrapping_mul(2) } else { 256 };
            if new_cap < cap || new_cap > MEM_SLOT_OWNER_MASK {
                new_cap = MEM_SLOT_OWNER_MASK;
            }
            let old = OWNERS.load(Relaxed);
            // SAFETY: `old` is null or a previous realloc result, and `map_lock` serialises growth; the new tail
            // is zeroed before use.
            let grown =
                unsafe { libc::realloc(old.cast(), new_cap as usize * size_of::<MemOwner>()) }.cast::<MemOwner>();
            if grown.is_null() {
                return 0;
            }
            // SAFETY: the new tail [cap, new_cap) lies inside the allocation.
            unsafe {
                core::ptr::write_bytes(grown.add(cap as usize), 0, (new_cap - cap) as usize);
            }
            OWNERS.store(grown, Relaxed);
            OWNER_CAP.store(new_cap, Relaxed);
        }
        id = n + 1;
        OWNER_N.store(id, Relaxed);
    }

    let o = owner(id);
    o.guard_lo = guard_lo;
    o.guard_hi = guard_hi;
    o.live_slots = live_slots;
    o.next_free = 0;
    o.region = region_index(r) as u16;
    o.active = 1;
    id
}

/// Port of C `owner_cancel_locked` (src/mem.c:652).
fn owner_cancel_locked(id: u32) {
    if id == 0 || id > OWNER_N.load(Relaxed) || owner(id).active == 0 {
        return;
    }
    let o = owner(id);
    o.active = 0;
    o.next_free = OWNER_FREE.load(Relaxed);
    OWNER_FREE.store(id, Relaxed);
}

/// Port of C `affected_include` (src/mem.c:661).
fn affected_include(lo: u64, hi: u64, affected_lo: &mut u64, affected_hi: &mut u64) {
    if lo >= hi {
        return;
    }
    if *affected_lo > lo {
        *affected_lo = lo;
    }
    if *affected_hi < hi {
        *affected_hi = hi;
    }
}

/// Port of C `owner_retire_locked` (src/mem.c:672).
fn owner_retire_locked(id: u32, affected_lo: &mut u64, affected_hi: &mut u64) {
    if id == 0 || id > OWNER_N.load(Relaxed) {
        return;
    }
    let (guard_lo, guard_hi, active, region) = {
        let o = owner(id);
        (o.guard_lo, o.guard_hi, o.active, o.region)
    };
    if active == 0 {
        return;
    }
    let r = region_at(region as usize);
    let mut p = guard_lo;
    while p < guard_hi {
        let i = r.slot_index(p);
        let state = r.slot_load(i);
        if slot_owner(state) == id && state & MEM_SLOT_GUARD != 0 {
            r.slot_store(i, 0);
        }
        p += GUEST_PAGE;
    }
    affected_include(guard_lo, guard_hi, affected_lo, affected_hi);
    let o = owner(id);
    o.active = 0;
    o.next_free = OWNER_FREE.load(Relaxed);
    OWNER_FREE.store(id, Relaxed);
}

/// Port of C `release_slot_locked` (src/mem.c:695).
fn release_slot_locked(r: &MemRegion, gaddr: u64, affected_lo: &mut u64, affected_hi: &mut u64) {
    let i = r.slot_index(gaddr);
    let state = r.slot_load(i);
    let id = slot_owner(state);
    if id == 0 || state & MEM_SLOT_GUARD != 0 {
        return;
    }
    r.slot_store(i, 0);
    let page_i = r.pg_index(gaddr);
    let shared = r.shared_load(page_i);
    if shared & shared_slot_bit(gaddr) != 0 {
        r.shared_store(page_i, shared & !shared_slot_bit(gaddr));
    }
    affected_include(gaddr, gaddr + GUEST_PAGE, affected_lo, affected_hi);
    if id <= OWNER_N.load(Relaxed) {
        let o = owner(id);
        if o.active != 0 && o.live_slots != 0 {
            o.live_slots -= 1;
            if o.live_slots == 0 {
                owner_retire_locked(id, affected_lo, affected_hi);
            }
        }
    }
}

/// Port of C `release_owner_run_locked` (src/mem.c:718).
fn release_owner_run_locked(id: u32, n: u64, affected_lo: &mut u64, affected_hi: &mut u64) {
    if id == 0 || id > OWNER_N.load(Relaxed) {
        return;
    }
    let o = owner(id);
    if o.active == 0 || o.live_slots == 0 {
        return;
    }
    o.live_slots = if n >= u64::from(o.live_slots) {
        0
    } else {
        o.live_slots - n as u32
    };
    if o.live_slots == 0 {
        owner_retire_locked(id, affected_lo, affected_hi);
    }
}

/// Port of C `release_range_locked` (src/mem.c:731).
fn release_range_locked(r: &MemRegion, lo: u64, hi: u64, affected_lo: &mut u64, affected_hi: &mut u64) {
    if r.slots.is_null() {
        let mut p = lo;
        while p < hi {
            release_slot_locked(r, p, affected_lo, affected_hi);
            p += GUEST_PAGE;
        }
        return;
    }
    let i0 = r.slot_index(lo);
    let n = (hi - lo) / GUEST_PAGE;
    let slots = r.slots_mut(i0, n as usize);
    let mut run_id = 0u32;
    let mut run_n = 0u64;
    let mut first = u64::MAX;
    let mut last = 0u64;
    for k in 0..n {
        let state = slots[k as usize];
        let id = slot_owner(state);
        if id == 0 || state & MEM_SLOT_GUARD != 0 {
            continue;
        }
        let p = lo + k * GUEST_PAGE;
        if !r.shared.is_null() {
            let page_i = r.pg_index(p);
            let shared = r.shared_load(page_i);
            if shared & shared_slot_bit(p) != 0 {
                r.shared_store(page_i, shared & !shared_slot_bit(p));
            }
        }
        slots[k as usize] = 0;
        word_bit_put(r.used, i0 + k as usize, 0);
        if first == u64::MAX {
            first = p;
        }
        last = p + GUEST_PAGE;
        if id != run_id {
            release_owner_run_locked(run_id, run_n, affected_lo, affected_hi);
            run_id = id;
            run_n = 0;
        }
        run_n += 1;
    }
    fence(Release);
    r.slot_edges_uniform(i0, i0 + n as usize);
    if first < last {
        affected_include(first, last, affected_lo, affected_hi);
    }
    release_owner_run_locked(run_id, run_n, affected_lo, affected_hi);
}

/// Port of C `slots_are_free` (src/mem.c:775).
fn slots_are_free(r: &MemRegion, lo: u64, hi: u64) -> i32 {
    if r.slots.is_null() || hi <= lo {
        return 1;
    }
    let n = ((guest_round_up(hi) - guest_round_down(lo)) / GUEST_PAGE) as usize;
    let any = r.slots_mut(r.slot_index(lo), n).iter().fold(0u32, |a, &s| a | s);
    i32::from(any == 0)
}

/// Port of C `host_pages_plain_locked` (src/mem.c:787).
fn host_pages_plain_locked(r: &MemRegion, lo: u64, hi: u64) -> i32 {
    let (i0, i1) = (r.pg_index(lo), r.pg_index(hi));
    let mut any = 0u8;
    if !r.shared.is_null() {
        for i in i0..i1 {
            any |= r.shared_load(i);
        }
    }
    if !r.armed.is_null() {
        for i in i0..i1 {
            any |= r.armed_at(i);
        }
    }
    i32::from(any == 0)
}

/// Port of C `bits_set_range` (src/mem.c:800).
fn bits_set_range(r: &MemRegion, i0: usize, i1: usize) {
    if r.bm.is_null() {
        return;
    }
    let mut i = i0;
    while i < i1 && (i & 7) != 0 {
        r.bit_set(i);
        i += 1;
    }
    while i + 8 <= i1 {
        // SAFETY: the byte holds bits i..i+8, all inside the bitmap.
        unsafe { AtomicU8::from_ptr(r.bm.add(i >> 3)).store(0xff, Release) };
        i += 8;
    }
    while i < i1 {
        r.bit_set(i);
        i += 1;
    }
}

/// Port of C `bits_clr_range` (src/mem.c:813).
fn bits_clr_range(r: &MemRegion, i0: usize, i1: usize) {
    if r.bm.is_null() {
        return;
    }
    let mut i = i0;
    while i < i1 && (i & 7) != 0 {
        r.bit_clr(i);
        i += 1;
    }
    while i + 8 <= i1 {
        // SAFETY: as in `bits_set_range`.
        unsafe { AtomicU8::from_ptr(r.bm.add(i >> 3)).store(0, Release) };
        i += 8;
    }
    while i < i1 {
        r.bit_clr(i);
        i += 1;
    }
}

/// Port of C `install_fresh_locked` (src/mem.c:826).
fn install_fresh_locked(r: &MemRegion, lo: u64, hi: u64, guard_hi: u64, prot: i32, owner_out: Option<&mut u32>) -> i32 {
    let (dhi, hlo) = (round_up(hi), round_down(lo));
    if (lo != hlo && (r.glo > hlo || slots_are_free(r, hlo, lo) == 0))
        || guard_hi != round_down(guard_hi)
        || dhi > guard_hi
        || host_pages_plain_locked(r, hlo, guard_hi) == 0
    {
        return -1;
    }
    let mut p = dhi;
    while p < guard_hi {
        if r.bit_test(r.pg_index(p)) != 0 {
            return -1;
        }
        p += HOST_PAGE;
    }
    let nslots = (hi - lo) / GUEST_PAGE;
    let own = owner_create_locked(r, nslots as u32, hi, guard_hi);
    if own == 0 {
        return -1;
    }
    let hp = g2h(hlo);
    if !mmap_fixed(hp, dhi - hlo, host_prot(prot)) {
        owner_cancel_locked(own);
        return -1;
    }
    bits_set_range(r, r.pg_index(hlo), r.pg_index(dhi));
    if !r.slots.is_null() {
        let i0 = r.slot_index(lo);
        let ng = (guard_hi - hi) / GUEST_PAGE;
        let s = r.slots_mut(i0, (nslots + ng) as usize);
        let v = slot_data_state(own, prot);
        for e in &mut s[..nslots as usize] {
            *e = v;
        }
        for e in &mut s[nslots as usize..] {
            *e = own | MEM_SLOT_GUARD;
        }
        fence(Release);
        word_bits_fill(r.used, i0, i0 + (nslots + ng) as usize, 1);
        r.slot_edges_uniform(i0, i0 + nslots as usize);
        r.slot_edges_uniform(i0 + nslots as usize, i0 + (nslots + ng) as usize);
    }
    if let Some(o) = owner_out {
        *o = own;
    }
    0
}

/// Port of C `claim_slots_locked` (src/mem.c:866).
fn claim_slots_locked(
    r: &MemRegion,
    lo: u64,
    hi: u64,
    guard_hi: u64,
    prot: i32,
    affected_lo: &mut u64,
    affected_hi: &mut u64,
) -> u32 {
    if slots_are_free(r, lo, guard_hi) == 0 {
        return 0;
    }
    let nslots64 = (hi - lo) / GUEST_PAGE;
    if nslots64 == 0 || nslots64 > u64::from(u32::MAX) {
        return 0;
    }
    let id = owner_create_locked(r, nslots64 as u32, hi, guard_hi);
    if id == 0 {
        return 0;
    }
    let mut p = lo;
    while p < hi {
        r.slot_store(r.slot_index(p), slot_data_state(id, libc::PROT_READ | libc::PROT_WRITE));
        p += GUEST_PAGE;
    }
    let mut p = hi;
    while p < guard_hi {
        r.slot_store(r.slot_index(p), id | MEM_SLOT_GUARD);
        p += GUEST_PAGE;
    }
    affected_include(lo, guard_hi, affected_lo, affected_hi);
    id
}

/// Port of C `host_make_writable` (src/mem.c:887).
fn host_make_writable(hp: *mut c_void) -> i32 {
    if mprotect(hp, HOST_PAGE, libc::PROT_READ | libc::PROT_WRITE) {
        return 0;
    }
    if mmap_fixed(hp, HOST_PAGE, libc::PROT_READ | libc::PROT_WRITE) {
        0
    } else {
        -1
    }
}

/// Port of C `memlog` (src/mem.c:900).
fn memlog(op: &str, gaddr: u64, len: u64, prot: i32) {
    static INIT: AtomicI32 = AtomicI32::new(0);
    static PROBE: AtomicU64 = AtomicU64::new(0);
    static LOWLOG: AtomicU64 = AtomicU64::new(0);
    if INIT.load(Relaxed) == 0 {
        INIT.store(1, Relaxed);
        let parse = |name: &core::ffi::CStr| -> u64 {
            getenv(name).map_or(0, |e| {
                // SAFETY: `e` is a NUL-terminated string.
                unsafe { libc::strtoull(e.as_ptr(), core::ptr::null_mut(), 0) }
            })
        };
        PROBE.store(parse(c"OCERZ_MEMLOG"), Relaxed);
        LOWLOG.store(parse(c"OCERZ_LOWLOG"), Relaxed);
    }
    let (probe, lowlog) = (PROBE.load(Relaxed), LOWLOG.load(Relaxed));
    if probe == 0 && lowlog == 0 {
        return;
    }
    let lo = round_down(gaddr);
    let hi = round_up(gaddr.wrapping_add(len));
    let ppg = round_down(probe);
    let hit_probe = probe != 0 && ppg >= lo && ppg < hi;
    let hit_low = lowlog != 0 && lo < lowlog && hi > 0x100000;
    if !hit_probe && !hit_low {
        return;
    }
    let rip = crate::vm::current_guest_rip();
    let mut ibase = 0u64;
    let iname = if rip != 0 {
        // SAFETY: `ibase` is valid for the callee to write; the name it returns is NUL-terminated or null.
        let p = unsafe { crate::dyld::dyld_name_for_addr(rip, &mut ibase) };
        if p.is_null() {
            None
        } else {
            // SAFETY: non-null, NUL-terminated.
            Some(unsafe { core::ffi::CStr::from_ptr(p) })
        }
    } else {
        None
    };

    let sane = iname.is_some() && rip.wrapping_sub(ibase) < 0x8000000;
    let cmp = if hit_probe { probe } else { gaddr };
    // SAFETY: getpid and pthread_self have no preconditions.
    let (pid, tid) = unsafe { (libc::getpid(), libc::pthread_self() as usize) };
    let shown = iname.map_or("<shared-cache>".into(), |n| n.to_string_lossy());
    diag!(
        "ocerz: MEMLOG[{}/{:04x}] {:<7} gaddr={} len={} prot={} rip={} ({}+{}) -> probe({})committed={}\n",
        pid,
        (tid >> 8) & 0xffff,
        op,
        Hx(gaddr),
        Hx(len),
        prot,
        Hx(rip),
        if sane { shown.as_ref() } else { "<shared-cache>" },
        Hx(if sane { rip - ibase } else { 0 }),
        Hx(cmp),
        ocerz_addr_committed(cmp)
    );

    if op.starts_with('u') && !sane {
        let sp = crate::vm::current_guest_rsp();
        let mut shown_n = 0;
        let mut i = 0u64;
        while sp != 0 && i < 160 && shown_n < 6 {
            let a = sp + i * 8;
            if addr_readable(a) == 0 {
                break;
            }
            let v = ld(a, 8);
            i += 1;
            if v < 0x300000000 {
                continue;
            }
            let mut b = 0u64;
            // SAFETY: as above.
            let n = unsafe { crate::dyld::dyld_name_for_addr(v, &mut b) };
            if !n.is_null() && v.wrapping_sub(b) < 0x8000000 {
                // SAFETY: non-null, NUL-terminated.
                let full = unsafe { core::ffi::CStr::from_ptr(n) }.to_string_lossy();
                let bn = full.rfind('/').map_or(&*full, |k| &full[k + 1..]);
                diag!("ocerz:   stk[+{:#x}]={} ({}+{})\n", (i - 1) * 8, Hx(v), bn, Hx(v - b));
                shown_n += 1;
            }
        }
    }
}

/// Port of C `ocerz_no_batch_vm` (src/mem.c:952).
fn no_batch_vm() -> i32 {
    static V: AtomicI32 = AtomicI32::new(-1);
    let mut v = V.load(Relaxed);
    if v < 0 {
        v = i32::from(getenv(c"OCERZ_NO_BATCH_VM").is_some());
        V.store(v, Relaxed);
    }
    v
}

/// Port of C `commit_range` (src/mem.c:960).
fn commit_range(r: &MemRegion, lo: u64, hi: u64, hprot: i32, zlo: u64, zhi: u64) -> i32 {
    let mut needs_overlap_zero = false;
    if zlo < zhi {
        let mut p = lo;
        while p < hi {
            if r.bit_test(r.pg_index(p)) != 0 {
                needs_overlap_zero = true;
                break;
            }
            p += HOST_PAGE;
        }
    }
    if no_batch_vm() == 0 && !needs_overlap_zero && hi > lo && mprotect(g2h(lo), hi - lo, hprot) {
        let mut p = lo;
        while p < hi {
            r.bit_set(r.pg_index(p));
            if r.armed_at(r.pg_index(p)) != 0 {
                mprotect(g2h(p), HOST_PAGE, hprot & !libc::PROT_WRITE);
            }
            p += HOST_PAGE;
        }
        return OK;
    }
    let blo = round_up(if zlo > lo { zlo } else { lo });
    let mut bhi = round_down(if zhi < hi { zhi } else { hi });
    if no_batch_vm() != 0 {
        bhi = blo;
    }
    let mut p = blo;
    while p < bhi {
        if r.shared_load(r.pg_index(p)) & MEM_SHARED_PHYSICAL != 0 {
            bhi = blo;
            break;
        }
        p += HOST_PAGE;
    }
    if blo < bhi {
        let bp = g2h(blo);
        if !mmap_fixed(bp, bhi - blo, hprot) {
            return ENOMEM;
        }
        let mut p = blo;
        while p < bhi {
            r.bit_set(r.pg_index(p));
            r.disarm_counted(r.pg_index(p));
            p += HOST_PAGE;
        }
    }

    let mut p = lo;
    while p < hi {
        if p >= blo && p < bhi {
            p += HOST_PAGE;
            continue;
        }
        let i = r.pg_index(p);
        let hp = g2h(p);
        let committed = r.bit_test(i) != 0;
        let physical = r.shared_load(i) & MEM_SHARED_PHYSICAL != 0;
        let mlo = if p > zlo { p } else { zlo };
        let mhi = if p + HOST_PAGE < zhi { p + HOST_PAGE } else { zhi };
        let padded = r.shared_load(i) & MEM_SHARED_PADDED != 0;
        if committed && mlo < mhi && !padded {
            let failed = if physical {
                !mprotect(hp, HOST_PAGE, libc::PROT_READ | libc::PROT_WRITE)
            } else {
                host_make_writable(hp) != 0
            };
            if failed {
                return ENOMEM;
            }
            // SAFETY: [mlo, mhi) lies inside the host page just made writable.
            unsafe { core::ptr::write_bytes(g2h(mlo).cast::<u8>(), 0, (mhi - mlo) as usize) };
        }
        if !mprotect(hp, HOST_PAGE, hprot) {
            if physical || !mmap_fixed(hp, HOST_PAGE, hprot) {
                return ENOMEM;
            }
            r.disarm_counted(i);
        } else if r.armed_at(i) != 0 {
            mprotect(hp, HOST_PAGE, hprot & !libc::PROT_WRITE);
        }
        if !committed {
            r.bit_set(i);
        }
        p += HOST_PAGE;
    }
    OK
}

/// Port of C `host_page_guest_prot` (src/mem.c:1038).
fn host_page_guest_prot(r: &MemRegion, page: u64, has_data: &mut i32) -> i32 {
    let mut prot = 0;
    *has_data = 0;
    let mut p = page;
    while p < page + HOST_PAGE {
        let state = r.slot_load(r.slot_index(p));
        p += GUEST_PAGE;
        if slot_is_data(state) == 0 {
            continue;
        }
        *has_data = 1;
        prot |= slot_prot(state) as i32;
    }
    prot
}

/// Port of C `sync_host_page_locked` (src/mem.c:1054).
fn sync_host_page_locked(r: &MemRegion, page: u64) -> i32 {
    let i = r.pg_index(page);
    let mut has_data = 0;
    let gp = host_page_guest_prot(r, page, &mut has_data);
    let prot = r.page_host_prot(i, gp);
    if has_data == 0 {
        r.disarm_counted(i);
    }
    let hp = g2h(page);
    let shared = r.shared_load(i);
    if shared & MEM_SHARED_PHYSICAL != 0 && shared & MEM_SHARED_SLOT_MASK == 0 {
        if !mmap_fixed(hp, HOST_PAGE, prot) {
            return ENOMEM;
        }
        r.shared_store(i, 0);
        if has_data != 0 {
            r.bit_set(i);
        } else {
            r.bit_clr(i);
        }
        return OK;
    }
    if has_data == 0 {
        if r.bit_test(i) == 0 {
            return OK;
        }
        if !mmap_fixed(hp, HOST_PAGE, libc::PROT_NONE) {
            return ENOMEM;
        }
        r.bit_clr(i);
        return OK;
    }
    if !mprotect(hp, HOST_PAGE, prot) {
        if shared & MEM_SHARED_PHYSICAL != 0 {
            return ENOMEM;
        }
        if !mmap_fixed(hp, HOST_PAGE, prot) {
            return ENOMEM;
        }
    }
    r.bit_set(i);
    OK
}

/// Port of C `sync_host_gap_locked` (src/mem.c:1097).
fn sync_host_gap_locked(r: &MemRegion, lo: u64, hi: u64) -> i32 {
    if hi - lo > HOST_PAGE && mmap_fixed(g2h(lo), hi - lo, libc::PROT_NONE) {
        let mut q = lo;
        while q < hi {
            let i = r.pg_index(q);
            r.disarm_counted(i);
            r.bit_clr(i);
            q += HOST_PAGE;
        }
        return OK;
    }
    let mut rc = OK;
    let mut q = lo;
    while q < hi {
        if sync_host_page_locked(r, q) != OK {
            rc = ENOMEM;
        }
        q += HOST_PAGE;
    }
    rc
}

/// Port of C `sync_host_range_locked` (src/mem.c:1119).
fn sync_host_range_locked(r: &MemRegion, lo: u64, hi: u64) -> i32 {
    if lo >= hi {
        return OK;
    }
    let lo = round_down(lo);
    let hi = round_up(hi);
    if hi - lo > 2 * HOST_PAGE
        && slots_are_free(r, lo, hi) != 0
        && host_pages_plain_locked(r, lo, hi) != 0
        && mmap_fixed(g2h(lo), hi - lo, libc::PROT_NONE)
    {
        bits_clr_range(r, r.pg_index(lo), r.pg_index(hi));
        return OK;
    }
    let mut rc = OK;
    let mut p = lo;
    while p < hi {
        let shared = r.shared_load(r.pg_index(p));
        if shared & MEM_SHARED_PHYSICAL != 0 && shared & MEM_SHARED_SLOT_MASK == 0 && sync_host_page_locked(r, p) != OK
        {
            rc = ENOMEM;
        }
        p += HOST_PAGE;
    }
    let mut run_lo = 0u64;
    let mut run_prot = 0i32;
    let mut have_run = false;
    let mut gap_lo = 0u64;
    let mut have_gap = false;
    let mut p = lo;
    while p <= hi {
        let mut has_data = 0;
        let mut prot = 0;
        if p < hi {
            let gp = host_page_guest_prot(r, p, &mut has_data);
            prot = r.page_host_prot(r.pg_index(p), gp);
        }
        let in_gap = p < hi && has_data == 0 && r.bit_test(r.pg_index(p)) != 0;
        if have_gap && !in_gap {
            if sync_host_gap_locked(r, gap_lo, p) != OK {
                rc = ENOMEM;
            }
            have_gap = false;
        }
        if have_run && (p == hi || has_data == 0 || prot != run_prot) {
            if mprotect(g2h(run_lo), p - run_lo, run_prot) {
                let mut q = run_lo;
                while q < p {
                    r.bit_set(r.pg_index(q));
                    q += HOST_PAGE;
                }
            } else {
                let mut q = run_lo;
                while q < p {
                    if sync_host_page_locked(r, q) != OK {
                        rc = ENOMEM;
                    }
                    q += HOST_PAGE;
                }
            }
            have_run = false;
        }
        if p == hi {
            break;
        }
        if has_data != 0 {
            if !have_run {
                run_lo = p;
                run_prot = prot;
                have_run = true;
            }
            p += HOST_PAGE;
            continue;
        }
        if in_gap && !have_gap {
            gap_lo = p;
            have_gap = true;
        }
        p += HOST_PAGE;
    }
    rc
}

/// Port of C `shared_replacement_allowed_locked` (src/mem.c:1186).
fn shared_replacement_allowed_locked(r: &MemRegion, lo: u64, hi: u64) -> i32 {
    let mut page = round_down(lo);
    while page < round_up(hi) {
        let shared = r.shared_load(r.pg_index(page));
        let next = page + HOST_PAGE;
        if shared & MEM_SHARED_PHYSICAL == 0 {
            page = next;
            continue;
        }
        if lo <= page && hi >= page + HOST_PAGE {
            page = next;
            continue;
        }
        let first = if lo > page { lo } else { page };
        let end = if hi < page + HOST_PAGE { hi } else { page + HOST_PAGE };
        let mut replaced = 0u8;
        let mut p = first;
        while p < end {
            replaced |= shared_slot_bit(p);
            p += GUEST_PAGE;
        }
        if shared & MEM_SHARED_PADDED != 0 {
            if shared & replaced != 0 {
                return 0;
            }
            page = next;
            continue;
        }
        if shared & MEM_SHARED_SLOT_MASK & !replaced != 0 {
            return 0;
        }
        page = next;
    }
    1
}

/// Port of C `preserves_padded_page_locked` (src/mem.c:1213).
fn preserves_padded_page_locked(r: &MemRegion, page: u64, lo: u64, hi: u64) -> bool {
    let shared = r.shared_load(r.pg_index(page));
    shared & (MEM_SHARED_PHYSICAL | MEM_SHARED_PADDED) == (MEM_SHARED_PHYSICAL | MEM_SHARED_PADDED)
        && (lo > page || hi < page + HOST_PAGE)
}

/// Port of C `update_padded_slots_locked` (src/mem.c:1222).
fn update_padded_slots_locked(r: &MemRegion, lo: u64, hi: u64, add: bool) {
    let mut page = round_down(lo);
    while page < round_up(hi) {
        let cur = page;
        page += HOST_PAGE;
        if !preserves_padded_page_locked(r, cur, lo, hi) {
            continue;
        }
        let i = r.pg_index(cur);
        let shared = r.shared_load(i);
        let first = if lo > cur { lo } else { cur };
        let end = if hi < cur + HOST_PAGE { hi } else { cur + HOST_PAGE };
        let mut mask = 0u8;
        let mut p = first;
        while p < end {
            mask |= shared_slot_bit(p);
            p += GUEST_PAGE;
        }
        r.shared_store(i, if add { shared | mask } else { shared & !mask });
    }
}

/// Port of C `detach_replaced_shared_pages_locked` (src/mem.c:1242).
fn detach_replaced_shared_pages_locked(r: &MemRegion, lo: u64, hi: u64) -> i32 {
    let mut page = round_down(lo);
    while page < round_up(hi) {
        let cur = page;
        page += HOST_PAGE;
        let i = r.pg_index(cur);
        if r.shared_load(i) & MEM_SHARED_PHYSICAL == 0 {
            continue;
        }
        if preserves_padded_page_locked(r, cur, lo, hi) {
            continue;
        }
        if !mmap_fixed(g2h(cur), HOST_PAGE, libc::PROT_READ | libc::PROT_WRITE) {
            return ENOMEM;
        }
        r.shared_store(i, 0);
        r.bit_set(i);
    }
    OK
}

/// A replacement of exactly one owner's data, in host pages that hold nothing else, is a fresh mapping that takes
/// over the old owner's slots in one pass. Wine maps its 8 GB reserve a second time over the one it was loaded
/// with; the general path makes some ten passes over every page of it, 14 ms in each Wine process.
///
/// Port of C `replace_whole_owner_locked` (src/mem.c:1266).
fn replace_whole_owner_locked(
    r: &MemRegion,
    lo: u64,
    hi: u64,
    prot: i32,
    zero_lo: u64,
    zero_hi: u64,
    owner_out: Option<&mut u32>,
) -> i32 {
    let (hlo, dhi, n) = (round_down(lo), round_up(hi), (hi - lo) / GUEST_PAGE);
    if r.slots.is_null() || n < 64 || zero_lo > lo || zero_hi < hi || hlo < r.glo || dhi > r.ghi || no_batch_vm() != 0 {
        return -1;
    }
    let i0 = r.slot_index(lo);
    let s = r.slots_mut(i0, n as usize);
    let old = slot_owner(s[0]);
    if slot_is_data(s[0]) == 0
        || old > OWNER_N.load(Relaxed)
        || owner(old).active == 0
        || u64::from(owner(old).live_slots) != n
    {
        return -1;
    }
    let mut diff = 0u32;
    for &e in s.iter() {
        diff |= (e & (MEM_SLOT_OWNER_MASK | MEM_SLOT_GUARD)) ^ old;
    }
    if diff != 0
        || slots_are_free(r, hlo, lo) == 0
        || slots_are_free(r, hi, dhi) == 0
        || host_pages_plain_locked(r, hlo, dhi) == 0
    {
        return -1;
    }
    let own = owner_create_locked(r, n as u32, hi, hi);
    if own == 0 {
        return -1;
    }
    let hp = g2h(hlo);
    if !mmap_fixed(hp, dhi - hlo, host_prot(prot)) {
        owner_cancel_locked(own);
        return -1;
    }
    bits_set_range(r, r.pg_index(hlo), r.pg_index(dhi));
    let v = slot_data_state(own, prot);
    let s = r.slots_mut(i0, n as usize);
    for e in s.iter_mut() {
        *e = v;
    }
    fence(Release);
    r.slot_edges_uniform(i0, i0 + n as usize);
    owner(old).live_slots = 0;
    let (mut alo, mut ahi) = (u64::MAX, 0u64);
    owner_retire_locked(old, &mut alo, &mut ahi);
    let _ = sync_host_range_locked(r, alo, ahi);
    if let Some(o) = owner_out {
        *o = own;
    }
    0
}

/// Port of C `install_mapping_locked` (src/mem.c:1304).
fn install_mapping_locked(
    r: Option<&MemRegion>,
    lo: u64,
    hi: u64,
    guard_hi: u64,
    prot: i32,
    replace: bool,
    zero_lo: u64,
    zero_hi: u64,
    owner_out: Option<&mut u32>,
) -> i32 {
    let r = match r {
        Some(r) if lo >= r.glo && lo < hi && guard_hi >= hi && guard_hi <= r.ghi => r,
        _ => return map_refuse(3, lo, hi, ENOMEM),
    };
    let nslots64 = (hi - lo) / GUEST_PAGE;
    if nslots64 == 0 || nslots64 > u64::from(u32::MAX) {
        return map_refuse(4, lo, hi, ENOMEM);
    }
    if (!replace && slots_are_free(r, lo, guard_hi) == 0)
        || (replace && guard_hi > hi && slots_are_free(r, hi, guard_hi) == 0)
    {
        return map_refuse(5, lo, hi, ENOMEM);
    }
    let mut owner_out = owner_out;
    if replace
        && guard_hi == hi
        && replace_whole_owner_locked(r, lo, hi, prot, zero_lo, zero_hi, owner_out.as_deref_mut()) == 0
    {
        return OK;
    }
    if shared_replacement_allowed_locked(r, lo, hi) == 0 {
        return map_refuse(6, lo, hi, EUNSUP);
    }
    if (!replace || slots_are_free(r, lo, guard_hi) != 0)
        && install_fresh_locked(r, lo, hi, guard_hi, prot, owner_out.as_deref_mut()) == 0
    {
        return OK;
    }

    let mut old_states: Vec<u32> = Vec::new();
    if replace {
        if old_states.try_reserve_exact(nslots64 as usize).is_err() {
            return map_refuse(7, lo, hi, ENOMEM);
        }
        for slot in 0..nslots64 {
            old_states.push(r.slot_load(r.slot_index(lo + slot * GUEST_PAGE)));
        }
    }

    let own = owner_create_locked(r, nslots64 as u32, hi, guard_hi);
    if own == 0 {
        return map_refuse(8, lo, hi, ENOMEM);
    }

    let mut rc = detach_replaced_shared_pages_locked(r, lo, hi);
    if rc != OK {
        owner_cancel_locked(own);
        return map_refuse(9, lo, hi, rc);
    }

    let mut prepare_prot = host_prot(prot);
    let mut page = round_down(lo);
    while page < round_up(hi) {
        let mut has_data = 0;
        prepare_prot |= host_prot(host_page_guest_prot(r, page, &mut has_data));
        page += HOST_PAGE;
    }
    rc = commit_range(r, round_down(lo), round_up(hi), prepare_prot, zero_lo, zero_hi);
    if rc != OK {
        owner_cancel_locked(own);
        let _ = sync_host_range_locked(r, lo, hi);
        return map_refuse(10, lo, hi, rc);
    }

    let mut affected_lo = u64::MAX;
    let mut affected_hi = 0u64;
    affected_include(lo, guard_hi, &mut affected_lo, &mut affected_hi);
    if replace {
        for &old_state in old_states.iter().take(nslots64 as usize) {
            if slot_is_data(old_state) != 0 {
                let old_owner = slot_owner(old_state);
                if old_owner <= OWNER_N.load(Relaxed)
                    && owner(old_owner).active != 0
                    && owner(old_owner).live_slots != 0
                {
                    owner(old_owner).live_slots -= 1;
                }
            }
        }
    }
    if !r.slots.is_null() {
        // every slot the same state: one fill, as install_fresh_locked makes it, not a store and two edge
        // syncs per page
        let i0 = r.slot_index(lo);
        let ng = (guard_hi - hi) / GUEST_PAGE;
        let sl = r.slots_mut(i0, (nslots64 + ng) as usize);
        let v = slot_data_state(own, prot);
        for e in &mut sl[..nslots64 as usize] {
            *e = v;
        }
        for e in &mut sl[nslots64 as usize..] {
            *e = own | MEM_SLOT_GUARD;
        }
        fence(Release);
        word_bits_fill(r.used, i0, i0 + (nslots64 + ng) as usize, 1);
        r.slot_edges_uniform(i0, i0 + nslots64 as usize);
        r.slot_edges_uniform(i0 + nslots64 as usize, i0 + (nslots64 + ng) as usize);
    }

    update_padded_slots_locked(r, lo, hi, true);

    rc = sync_host_range_locked(r, affected_lo, affected_hi);
    if rc != OK {
        update_padded_slots_locked(r, lo, hi, false);
        let mut p = hi;
        while p < guard_hi {
            let i = r.slot_index(p);
            if slot_owner(r.slot_load(i)) == own {
                r.slot_store(i, 0);
            }
            p += GUEST_PAGE;
        }
        for slot in 0..nslots64 {
            let p = lo + slot * GUEST_PAGE;
            if replace {
                r.slot_store(r.slot_index(p), old_states[slot as usize]);
                if slot_is_data(old_states[slot as usize]) != 0 {
                    let old_owner = slot_owner(old_states[slot as usize]);
                    if old_owner <= OWNER_N.load(Relaxed) && owner(old_owner).active != 0 {
                        owner(old_owner).live_slots += 1;
                    }
                }
            } else {
                r.slot_store(r.slot_index(p), 0);
            }
        }
        owner_cancel_locked(own);
        let _ = sync_host_range_locked(r, affected_lo, affected_hi);
        return map_refuse(11, lo, hi, rc);
    }

    if replace {
        for slot in 0..nslots64 {
            let st = old_states[slot as usize];
            let old_owner = slot_owner(st);
            if slot_is_data(st) != 0
                && old_owner <= OWNER_N.load(Relaxed)
                && owner(old_owner).active != 0
                && owner(old_owner).live_slots == 0
            {
                owner_retire_locked(old_owner, &mut affected_lo, &mut affected_hi);
            }
        }
        let _ = sync_host_range_locked(r, affected_lo, affected_hi);
    }
    if let Some(o) = owner_out {
        *o = own;
    }
    OK
}

/// Port of C `ocerz_commit_fault_page` (src/mem.c:1436).
pub fn commit_fault_page(gaddr: u64) -> i32 {
    let p = gaddr & !(HOST_PAGE - 1);
    let Some(r) = region_for_range(p, p + HOST_PAGE) else {
        return 0;
    };
    let state = r.slot_load(r.slot_index(gaddr));
    if slot_is_data(state) == 0 {
        return 0;
    }
    let i = r.pg_index(p);
    if r.bit_test(i) != 0 {
        return 1;
    }
    let hp = g2h(p);
    r.bit_set(i);
    if !mprotect(hp, HOST_PAGE, libc::PROT_READ | libc::PROT_WRITE)
        && !mmap_fixed(hp, HOST_PAGE, libc::PROT_READ | libc::PROT_WRITE)
    {
        r.bit_clr(i);
        return 0;
    }
    if r.slot_load(r.slot_index(gaddr)) != state {
        let mut has_data = 0;
        let prot = host_prot(host_page_guest_prot(r, p, &mut has_data));
        if has_data == 0 {
            let _ = mmap_fixed(hp, HOST_PAGE, libc::PROT_NONE);
            r.bit_clr(i);
        } else {
            let _ = mprotect(hp, HOST_PAGE, prot);
            r.bit_set(i);
        }
        return 0;
    }
    1
}

/// Port of C `ocerz_mem_init` (src/mem.c:1472).
pub fn mem_init(lo: u64, hi: u64) -> i32 {
    let len = hi - lo;
    // SAFETY: an anonymous PROT_NONE reservation; no existing mapping is touched.
    let p = unsafe {
        libc::mmap(
            core::ptr::null_mut(),
            len as usize,
            libc::PROT_NONE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        )
    };
    if p == libc::MAP_FAILED {
        ocerz_fatal!("could not reserve a {:#x}-byte guest arena\n", len);
        return ENOMEM;
    }
    let host_base = p as usize as u64;
    GUEST_BASE.store(host_base.wrapping_sub(lo), Relaxed);
    ARENA_LO.store(lo, Relaxed);
    ARENA_HI.store(hi, Relaxed);
    ALLOC_FLOOR.store(lo + len / 4, Relaxed);
    BUMP_NEXT.store(ALLOC_FLOOR.load(Relaxed), Relaxed);
    if region_add(lo, hi).is_none() {
        return ENOMEM;
    }
    ocerz_log!(
        "guest arena [{}, {}) -> host {}, guest_base {}\n",
        Hx(lo),
        Hx(hi),
        Hx(host_base),
        Hx(GUEST_BASE.load(Relaxed))
    );
    init_gate_arm();
    OK
}

/// C `int ocerz_wine_process`.
pub static WINE_PROCESS: AtomicI32 = AtomicI32::new(0);

/// Identity memory reserved at base exactly, for a static image that cannot move (-fex).
///
/// Port of C `ocerz_mem_init_identity_at` (src/mem.c:1501).
pub fn mem_init_identity_at(base: u64, size: u64) -> i32 {
    let base = base & !(HOST_PAGE - 1);
    let mut p = libc::MAP_FAILED;
    if base != 0 {
        // SAFETY: a PROT_NONE reservation at a hint address, without MAP_FIXED.
        p = unsafe {
            libc::mmap(
                base as usize as *mut c_void,
                size as usize,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
    }
    if p != libc::MAP_FAILED && p as usize as u64 != base {
        // SAFETY: `p` is the mapping just created.
        unsafe { libc::munmap(p, size as usize) };
        p = libc::MAP_FAILED;
    }
    if p == libc::MAP_FAILED {
        ocerz_fatal!(
            "could not reserve identity memory at {}, where the image wants to be\n",
            Hx(base)
        );
        return ENOMEM;
    }
    identity_arena(p, size)
}

/// Port of C `ocerz_mem_init_identity` (src/mem.c:1517).
pub fn mem_init_identity(size: u64) -> i32 {
    let mut p = libc::MAP_FAILED;
    let reserve = |at: u64| -> *mut c_void {
        // SAFETY: a PROT_NONE reservation at a hint address, without MAP_FIXED.
        unsafe {
            libc::mmap(
                at as usize as *mut c_void,
                size as usize,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        }
    };
    if WINE_PROCESS.load(Relaxed) != 0 {
        p = reserve(WINE_ARENA_BASE);
        if p != libc::MAP_FAILED && p as usize as u64 != WINE_ARENA_BASE {
            // SAFETY: `p` is the mapping just created.
            unsafe { libc::munmap(p, size as usize) };
            p = libc::MAP_FAILED;
        }
    }
    if p == libc::MAP_FAILED {
        p = reserve(LOW_LIMIT);
    }
    if p == libc::MAP_FAILED {
        ocerz_fatal!("could not reserve a {:#x}-byte identity arena\n", size);
        return ENOMEM;
    }
    identity_arena(p, size)
}

/// Port of C `identity_arena` (src/mem.c:1536).
fn identity_arena(p: *mut c_void, size: u64) -> i32 {
    let lo = p as usize as u64;
    if lo < LOW_LIMIT {
        ocerz_fatal!("identity arena landed at {}, below the low-shadow limit\n", Hx(lo));
        return ENOMEM;
    }
    GUEST_BASE.store(0, Relaxed);
    ARENA_LO.store(lo, Relaxed);
    ARENA_HI.store(lo + size, Relaxed);

    let mut loader_reserve = size / 4;
    if loader_reserve > (1u64 << 30) {
        loader_reserve = 1u64 << 30;
    }
    ALLOC_FLOOR.store(lo + loader_reserve, Relaxed);
    let slide = getenv(c"OCERZ_GUEST_SLIDE").map_or(0, |gs| {
        // SAFETY: `gs` is a NUL-terminated string.
        (unsafe { libc::strtoull(gs.as_ptr(), core::ptr::null_mut(), 0) }) & !(HOST_PAGE - 1)
    });
    GUEST_SLIDE.store(slide, Relaxed);
    if slide > (256u64 << 20) || slide >= loader_reserve / 2 {
        GUEST_SLIDE.store(0, Relaxed);
    }
    BUMP_NEXT.store(ALLOC_FLOOR.load(Relaxed) + GUEST_SLIDE.load(Relaxed), Relaxed);
    if region_add(lo, lo + size).is_none() {
        return ENOMEM;
    }
    ocerz_log!(
        "identity guest arena [{}, {}), bump {}, guest_base 0\n",
        Hx(lo),
        Hx(ARENA_HI.load(Relaxed)),
        Hx(BUMP_NEXT.load(Relaxed))
    );
    init_gate_arm();
    OK
}

/// The top of the arena that allocations without an address may use: all of it unless
/// ocerz_mem_set_alloc_ceiling kept a window at the top for something placed there by address,
/// the x86_64 cache's images in native mode (src/cacheguest.c).
static ALLOC_CEILING: AtomicU64 = AtomicU64::new(0);

/// Port of C `alloc_top` (src/mem.c:1570).
fn alloc_top() -> u64 {
    let c = ALLOC_CEILING.load(Relaxed);
    if c != 0 && c < ARENA_HI.load(Relaxed) {
        c
    } else {
        ARENA_HI.load(Relaxed)
    }
}

/// Port of C `find_free_span_locked` (src/mem.c:1575).
fn find_free_span_locked(start: u64, end: u64, glen: u64, align: u64) -> u64 {
    let mut start = start;
    let mut end = end;
    let alloc_floor = ALLOC_FLOOR.load(Relaxed);
    if start < alloc_floor {
        start = alloc_floor;
    }
    if end > alloc_top() {
        end = alloc_top();
    }
    if glen == 0 || glen > u64::MAX - HOST_PAGE {
        return 0;
    }
    if start >= end {
        return 0;
    }

    let Some(r) = region_for_range(alloc_floor, ARENA_HI.load(Relaxed)) else {
        return 0;
    };

    if start > u64::MAX - (align - 1) {
        return 0;
    }
    let mut candidate = align_up(start, align);
    let end_i = r.slot_index(end);
    while candidate < end {
        if glen > end - candidate {
            break;
        }
        let data_hi = candidate + glen;
        let mut guard_hi = 0;
        if !allocation_guard_end(data_hi, &mut guard_hi) || guard_hi > end {
            break;
        }

        let guard_i = r.slot_index(guard_hi);
        let occupied = word_bit_next(r.used, r.slot_index(candidate), guard_i, 1);
        if occupied == guard_i {
            return candidate;
        }

        let free_i = word_bit_next(r.used, occupied, end_i, 0);
        if free_i >= end_i {
            break;
        }
        let next = r.glo + free_i as u64 * GUEST_PAGE;
        if next > u64::MAX - (align - 1) {
            break;
        }
        candidate = align_up(next, align);
    }
    0
}

/// Port of C `find_anywhere_locked` (src/mem.c:1619).
fn find_anywhere_locked(glen: u64, align: u64) -> u64 {
    let alloc_floor = ALLOC_FLOOR.load(Relaxed);
    let mut start = BUMP_NEXT.load(Relaxed);
    if start < alloc_floor || start >= alloc_top() {
        start = alloc_floor;
    }

    let mut gaddr = find_free_span_locked(start, alloc_top(), glen, align);
    if gaddr == 0 && start > alloc_floor {
        gaddr = find_free_span_locked(alloc_floor, start, glen, align);
    }
    gaddr
}

/// Port of C `reserve_host_fixed` (src/mem.c:1631).
fn reserve_host_fixed(base: u64, size: u64) -> u64 {
    let mut addr = base;
    // SAFETY: a fixed allocation at an address the kernel refuses if anything is mapped there.
    let kr = unsafe { mach::mach_vm_allocate(mach2::traps::mach_task_self(), &mut addr, size, mach::VM_FLAGS_FIXED) };
    if kr != 0 {
        static RLOG: AtomicI32 = AtomicI32::new(-1);
        static RN: AtomicU64 = AtomicU64::new(0);
        let mut rlog = RLOG.load(Relaxed);
        if rlog < 0 {
            rlog = i32::from(getenv(c"OCERZ_RESVLOG").is_some());
            RLOG.store(rlog, Relaxed);
        }
        let c = RN.fetch_add(1, Relaxed) + 1;
        if rlog != 0 && ((c & 0x3ff) == 0 || c < 8) {
            diag!(
                "ocerz: RESV-FAIL n={} base={} size={} kr={}\n",
                c,
                Hx(base),
                Hx(size),
                kr
            );
        }
        return 0;
    }
    // SAFETY: `addr` is the range just allocated.
    if unsafe { libc::mprotect(addr as usize as *mut c_void, size as usize, libc::PROT_NONE) } != 0 {
        // SAFETY: undoes the allocation above.
        unsafe { mach::mach_vm_deallocate(mach2::traps::mach_task_self(), addr, size) };
        return 0;
    }
    addr
}

/// One `mach_vm_region_recurse` query at `*addr` (moved up to the next region): the size and the protection of
/// the region found, or `None` when the call fails.
fn region_recurse(addr: &mut u64, depth: u32) -> Option<(u64, i32)> {
    let mut size = 0u64;
    let mut depth = depth;
    let mut info = [0i32; 12];
    let mut cnt = mach::SUBMAP_SHORT_INFO_COUNT_64;
    // SAFETY: `info` has room for the 12 words of a vm_region_submap_short_info_data_64_t.
    let kr = unsafe {
        mach::mach_vm_region_recurse(
            mach2::traps::mach_task_self(),
            addr,
            &mut size,
            &mut depth,
            info.as_mut_ptr(),
            &mut cnt,
        )
    };
    (kr == 0).then_some((size, info[0]))
}

/// Port of C `ocerz_low_fill_host_holes` (src/mem.c:1652).
pub fn low_fill_host_holes() {
    static OFF: AtomicI32 = AtomicI32::new(-1);
    let mut off = OFF.load(Relaxed);
    if off < 0 {
        off = i32::from(getenv(c"OCERZ_NO_LOW_HOLE_FILL").is_some());
        OFF.store(off, Relaxed);
    }
    if off != 0 || LOW_BASE.load(Relaxed) == 0 {
        return;
    }
    static LOCK: RacyCell<libc::pthread_mutex_t> = RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);
    // SAFETY: LOCK is a statically initialised mutex.
    unsafe { libc::pthread_mutex_lock(LOCK.get()) };
    let mut a = 0x100000000u64;
    let mut filled = 0u64;
    while a < LOW_LIMIT {
        let mut addr = a;
        let found = region_recurse(&mut addr, 0);
        let next = if found.is_some() && addr < LOW_LIMIT {
            addr
        } else {
            LOW_LIMIT
        };
        if next > a && reserve_host_fixed(a, next - a) == a {
            filled += next - a;
        }
        match found {
            Some((size, _)) if addr + size > a => a = addr + size,
            _ => break,
        }
    }
    // SAFETY: releases the lock taken above.
    unsafe { libc::pthread_mutex_unlock(LOCK.get()) };
    if filled != 0 {
        ocerz_log!(
            "low shadow: reserved {} bytes of free host space below {}\n",
            Hx(filled),
            Hx(LOW_LIMIT)
        );
    }
}

/// Port of C `pin_add` (src/mem.c:1683).
fn pin_add(lo: u64, hi: u64) {
    static MAP: RacyCell<[u8; (LOW_LIMIT >> 17) as usize]> = RacyCell::new([0; (LOW_LIMIT >> 17) as usize]);
    let map = MAP.get().cast::<u8>();
    let mut p = lo & !(HOST_PAGE - 1);
    while p < hi {
        // SAFETY: `p >> 17` is below LOW_LIMIT >> 17 for every pinned range (they lie below LOW_LIMIT); updated
        // under `map_lock`, read lock-free by `pinned_page` as in C.
        unsafe { *map.add((p >> 17) as usize) |= 1u8 << ((p >> 14) & 7) };
        p += HOST_PAGE;
    }
    PIN_MAP.store(map, Release);
    let n = G_PIN_N.load(Relaxed) as usize;
    let g = pins();
    if n != 0 && g[n - 1].hi == lo {
        g[n - 1].hi = hi;
    } else if n < PIN_MAX {
        g[n] = GPinT { lo, hi };
        G_PIN_N.store(n as i32 + 1, Relaxed);
    } else {
        g[n - 1].hi = hi;
    }
}

/// Remaps the host range `[lo, hi)` into the shadow at the same offset; the kernel's answer.
fn remap_into_shadow(lo: u64, hi: u64) -> (i32, u64) {
    let mut dst = LOW_BASE.load(Relaxed) + lo;
    let (mut cur, mut max) = (0i32, 0i32);
    // SAFETY: remaps host memory over the shadow window, which this module reserved for exactly that.
    let kr = unsafe {
        mach::mach_vm_remap(
            mach2::traps::mach_task_self(),
            &mut dst,
            hi - lo,
            0,
            mach::VM_FLAGS_FIXED | mach::VM_FLAGS_OVERWRITE,
            mach2::traps::mach_task_self(),
            lo,
            0,
            &mut cur,
            &mut max,
            mach::VM_INHERIT_DEFAULT,
        )
    };
    (kr, dst)
}

/// Port of C `pin_alias` (src/mem.c:1697).
fn pin_alias(lo: u64, hi: u64) -> u64 {
    let (kr, dst) = remap_into_shadow(lo, hi);
    if getenv(c"OCERZ_PINLOG").is_some() {
        // SAFETY: getpid has no preconditions.
        let pid = unsafe { libc::getpid() };
        diag!("ocerz: PIN[{}] {}-{} kr={}\n", pid, Hx(lo), Hx(hi), kr);
    }
    if kr != 0 || dst != LOW_BASE.load(Relaxed) + lo {
        return 0;
    }
    pin_add(lo, hi);
    hi - lo
}

/// Port of C `ocerz_mem_range_in_use` (src/mem.c:1712).
pub fn mem_range_in_use(gaddr: u64, len: u64) -> i32 {
    if len == 0 || gaddr > u64::MAX - len {
        return 1;
    }
    if G_PIN_N.load(Relaxed) != 0 && pinned_overlap(gaddr, gaddr + len) != 0 {
        return 1;
    }
    let Some(r) = region_for_range(guest_round_down(gaddr), guest_round_up(gaddr + len)) else {
        return 0;
    };
    let mut p = guest_round_down(gaddr);
    while p < gaddr + len {
        if slot_owner(r.slot_load(r.slot_index(p))) != 0 {
            return 1;
        }
        p += GUEST_PAGE;
    }
    0
}

/// Port of C `ocerz_mem_unpinned_parts` (src/mem.c:1727).
///
/// # Safety
///
/// `out` must be valid for `2 * max` writes.
pub unsafe fn mem_unpinned_parts(lo: u64, hi: u64, out: *mut u64, max: i32) -> i32 {
    const GRAN: u64 = 0x10000;
    let mut n = 0i32;
    let mut at = lo;
    while at < hi && n < max {
        let mut next = hi;
        let mut resume = 0u64;
        let pn = G_PIN_N.load(Relaxed) as usize;
        for p in &pins()[..pn] {
            if p.hi <= at || p.lo >= hi {
                continue;
            }
            if p.lo <= at {
                if p.hi > resume {
                    resume = p.hi;
                }
            } else if p.lo < next {
                next = p.lo;
            }
        }
        if resume != 0 {
            at = (resume + GRAN - 1) & !(GRAN - 1);
            continue;
        }
        let end = if next == hi { hi } else { next & !(GRAN - 1) };
        if end > at + GRAN {
            // SAFETY: `n < max`, so both slots are inside the caller's buffer.
            unsafe {
                *out.add(2 * n as usize) = at;
                *out.add(2 * n as usize + 1) = end - at;
            }
            n += 1;
        }
        at = if next == hi { hi } else { next };
    }
    n
}

/// A fork gives the child its own copy-on-write copy of each pinned host range
/// and of its alias in the shadow, and the two copies no longer share pages:
/// Wine's process launcher builds argv in a forked child, through the alias, in
/// a malloc block of the first heap region, and the host's execv read the
/// other copy, all zeros.  The child aliases its own ranges again before any
/// guest code runs (ocerz_fork_child).
///
/// Port of C `ocerz_mem_pin_refresh` (src/mem.c:1765).
pub fn mem_pin_refresh() {
    let mut failed = 0;
    let n = G_PIN_N.load(Relaxed);
    for i in 0..n as usize {
        let p = pins()[i];
        let (kr, dst) = remap_into_shadow(p.lo, p.hi);
        if kr != 0 || dst != LOW_BASE.load(Relaxed) + p.lo {
            failed += 1;
        }
    }
    if failed != 0 {
        ocerz_log!(
            "native Wine: {} of {} pinned ranges could not be aliased again after fork\n",
            failed,
            n
        );
    }
}

/// Port of C `ocerz_host_low_readable` (src/mem.c:1780).
pub fn host_low_readable(lo: u64, hi: u64) -> i32 {
    let mut a = lo;
    while a < hi {
        let mut rlo = a;
        let Some((size, protection)) = region_recurse(&mut rlo, 999) else {
            return 0;
        };
        if rlo >= hi || size == 0 {
            return 0;
        }
        if protection & libc::PROT_READ != 0 {
            return 1;
        }
        a = rlo + size;
    }
    0
}

/// Port of C `ocerz_mem_pin_host_low` (src/mem.c:1799).
pub fn mem_pin_host_low() {
    if MODE.load(Relaxed) != MODE_NATIVE as i32
        || LOW_BASE.load(Relaxed) == 0
        || G_PIN_N.load(Relaxed) != 0
        || getenv(c"OCERZ_NO_LOW_PIN").is_some()
    {
        return;
    }
    map_lock_acquire();
    let r = region_for_range(0, LOW_LIMIT);
    let mut pinned = 0u64;
    let mut lost = 0u64;
    let mut failed = 0i32;
    let mut a = 0x100000000u64;
    let held_at = |g0: u64, len: u64| -> bool {
        let mut held = false;
        if let Some(r) = r {
            let mut g = g0;
            while g < g0 + len {
                held |= slot_owner(r.slot_load(r.slot_index(g))) != 0;
                g += GUEST_PAGE;
            }
        }
        held
    };
    while a < LOW_LIMIT {
        let mut rlo = a;
        let Some((size, protection)) = region_recurse(&mut rlo, 999) else {
            break;
        };
        if rlo >= LOW_LIMIT || size == 0 {
            break;
        }
        let rhi = if rlo + size > LOW_LIMIT { LOW_LIMIT } else { rlo + size };
        a = rhi;
        if protection & libc::PROT_READ == 0 {
            continue;
        }
        let mut p = rlo;
        while p < rhi {
            let mut q = p;
            let held = held_at(p, HOST_PAGE);
            while q < rhi {
                if held_at(q, HOST_PAGE) != held {
                    break;
                }
                q += HOST_PAGE;
            }
            if held {
                lost += q - p;
            } else {
                let got = pin_alias(p, q);
                pinned += got;
                failed += i32::from(got == 0);
            }
            p = q;
        }
    }
    map_lock_release();
    low_fill_host_holes();
    ocerz_log!(
        "native Wine: {} bytes of host memory below {} aliased into the shadow and pinned in {} ranges; {} bytes left to guest segments, {} remaps refused\n",
        Hx(pinned),
        Hx(LOW_LIMIT),
        G_PIN_N.load(Relaxed),
        Hx(lost),
        failed
    );
}

/// Port of C `ocerz_mem_init_low_shadow` (src/mem.c:1852).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_mem_init_low_shadow() -> i32 {
    const CANDIDATES: [u64; 4] = [0x8000000000, 0x10000000000, 0x500000000, 0x600000000000];
    let topsz = TOP_HI - TOP_LO;
    // with OCERZ_LOWSPEC the top strip's shadow lies below the window, so that nothing but the window stands
    // at its base and everything above the window, to twice the base, can be kept unmapped (below)
    let spec = getenv(c"OCERZ_LOWSPEC").is_some();
    let strip = if spec { round_up(topsz) } else { 0 };
    let blocksz = if spec { strip + LOW_LIMIT } else { LOW_LIMIT + topsz };
    map_lock_acquire();
    if LOW_BASE.load(Relaxed) != 0 {
        map_lock_release();
        return OK;
    }
    let mut base = 0u64;
    let env = getenv(c"OCERZ_LOWBASE").filter(|e| !e.is_empty());
    if let Some(env) = env {
        // SAFETY: `env` is a NUL-terminated string.
        let want = unsafe { libc::strtoull(env.as_ptr(), core::ptr::null_mut(), 0) };
        base = reserve_host_fixed(want.wrapping_sub(strip), blocksz);
        if base != 0 {
            base += strip;
        }
        if base != want {
            map_lock_release();
            ocerz_fatal!("cannot reserve inherited low-shadow base {}\n", Hx(want));
            return ENOMEM;
        }
    } else {
        for &c in &CANDIDATES {
            if base != 0 {
                break;
            }
            base = reserve_host_fixed(c - strip, blocksz);
            if base != 0 {
                base += strip;
            }
        }
        if base == 0 {
            map_lock_release();
            ocerz_fatal!("no host base accepts the {}-byte shadow block\n", Hx(blocksz));
            return ENOMEM;
        }
        let buf = std::ffi::CString::new(format!("{}", Hx(base))).unwrap_or_default();
        // SAFETY: both strings are NUL-terminated.
        unsafe { libc::setenv(c"OCERZ_LOWBASE".as_ptr(), buf.as_ptr(), 1) };
    }
    if region_add(0, LOW_LIMIT).is_none() || region_add(TOP_LO, TOP_HI).is_none() {
        map_lock_release();
        return ENOMEM;
    }
    TOP_BASE.store(if spec { base - strip } else { base + LOW_LIMIT }, Relaxed);
    LOW_BASE.store(base, Relaxed);
    // OCERZ_LOWSPEC=1: translated code may form a host address as addr | base without asking which side of
    // 12 GB addr is on.  That is the window for an address below it and the address itself for one above it
    // that has the bit already, as Wine's own high memory does.  For one above it without the bit the result
    // is the address plus base, which must fault so that the access can be learned (ocerz_jit_note_lowspec_fault):
    // everything from the window's end to twice the base is reserved and never mapped, and so is what stands
    // that far above the system's small-object heap.  Only when the base is one bit and both could be had.
    if spec && base & (base - 1) == 0 && base >= (LOW_LIMIT << 2) {
        let window_end = base + LOW_LIMIT;
        let nano = 0x600000000000u64 + base;
        let ok = reserve_host_fixed(window_end, 2 * base - window_end) == window_end
            && reserve_host_fixed(nano, 64u64 << 30) == nano;
        LOW_SPEC_OK.store(i32::from(ok), Relaxed);
    }
    if spec {
        ocerz_log!(
            "low window: an address may be given the window's bit untested: {}\n",
            if LOW_SPEC_OK.load(Relaxed) != 0 {
                "yes"
            } else {
                "no, the window's base is not one bit or what must stay unmapped could not be reserved"
            }
        );
    }
    map_lock_release();
    low_fill_host_holes();
    ocerz_log!(
        "low shadow window guest [0, {}) -> host {}; top strip [{}, {}) -> host {}\n",
        Hx(LOW_LIMIT),
        Hx(base),
        Hx(TOP_LO),
        Hx(TOP_HI),
        Hx(TOP_BASE.load(Relaxed))
    );
    OK
}

/// Port of C `ocerz_mem_register_range` (src/mem.c:1930).
pub fn mem_register_range(glo: u64, ghi: u64) -> i32 {
    let lo = round_down(glo);
    let hi = round_up(ghi);
    map_lock_acquire();
    if region_for_range(lo, hi).is_some() {
        map_lock_release();
        return OK;
    }
    if lo < LOW_LIMIT || reserve_host_fixed(lo, hi - lo) != lo {
        map_lock_release();
        return ENOMEM;
    }
    let ok = region_add(lo, hi).is_some();
    if !ok {
        // SAFETY: undoes the reservation made above.
        unsafe { mach::mach_vm_deallocate(mach2::traps::mach_task_self(), lo, hi - lo) };
    }
    map_lock_release();
    if ok {
        ocerz_log!("registered identity guest range [{}, {})\n", Hx(lo), Hx(hi));
    }
    if ok { OK } else { ENOMEM }
}

/// Port of C `ocerz_guest_vm_region` (src/mem.c:1953).
///
/// # Safety
///
/// All four pointers must be valid for reads/writes.
pub unsafe fn guest_vm_region(addr: *mut u64, size: *mut u64, prot: *mut u32, max_prot: *mut u32) -> i32 {
    // SAFETY: the caller guarantees `addr` is valid.
    let mut query = guest_round_down(unsafe { *addr });
    const TAIL_END: u64 = 0x1000000000000;
    map_lock_acquire();
    for _guard in 0..=MEM_REGION_MAX {
        let mut cls: Option<&MemRegion> = None;
        let mut next: Option<&MemRegion> = None;
        let n = REGION_N.load(Relaxed) as usize;
        for k in 0..n {
            let rk = region_at(k);
            if cls.is_none() && query >= rk.glo && query < rk.ghi {
                cls = Some(rk);
            } else if rk.glo > query && next.is_none_or(|nx| rk.glo < nx.glo) {
                next = Some(rk);
            }
        }
        if let Some(cls) = cls {
            let n = cls.region_slots();
            let qi = cls.slot_index(query);
            let pi = if slot_is_data(cls.slot_load(qi)) != 0 {
                qi
            } else {
                word_bit_next(cls.edge, qi + 1, n, 1)
            };
            if pi < n {
                let state = cls.slot_load(pi);
                let run_prot = slot_prot(state);
                let bi = if pi == qi { word_bit_prev(cls.edge, pi) } else { pi };
                let ei = word_bit_next(cls.edge, pi + 1, n, 1);
                // SAFETY: the caller guarantees the pointers are valid.
                unsafe {
                    *addr = cls.glo + bi as u64 * GUEST_PAGE;
                    *size = (ei - bi) as u64 * GUEST_PAGE;
                    *prot = run_prot;
                    *max_prot = (libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC) as u32;
                }
                map_lock_release();
                return 1;
            }
            query = cls.ghi;
            continue;
        }
        if let Some(nx) = next
            && query < nx.glo
        {
            query = nx.glo;
            continue;
        }
        break;
    }
    map_lock_release();
    // SAFETY: the caller guarantees the pointers are valid.
    unsafe {
        *addr = query;
        *size = if query < TAIL_END { TAIL_END - query } else { HOST_PAGE };
        *prot = 0;
        *max_prot = 0;
    }
    1
}

/// Port of C `map_fixed_locked` (src/mem.c:2004).
fn map_fixed_locked(gaddr: u64, len: u64, prot: i32, zero_overlap: bool) -> i32 {
    let (mut lo, mut hi) = (0, 0);
    if !guest_range(gaddr, len, &mut lo, &mut hi) {
        return map_refuse(1, gaddr, gaddr.wrapping_add(len), ENOMEM);
    }
    if G_PIN_N.load(Relaxed) != 0 && pinned_overlap(round_down(lo), round_up(hi)) != 0 {
        return map_refuse(12, lo, hi, ENOMEM);
    }
    let Some(r) = region_for_range(round_down(lo), round_up(hi)) else {
        return map_refuse(2, lo, hi, ENOMEM);
    };
    install_mapping_locked(
        Some(r),
        lo,
        hi,
        hi,
        prot,
        true,
        if zero_overlap { gaddr } else { 0 },
        if zero_overlap { gaddr + len } else { 0 },
        None,
    )
}

/// Port of C `ocerz_map_fixed` (src/mem.c:2019).
pub fn map_fixed(gaddr: u64, len: u64, prot: i32) -> i32 {
    map_lock_acquire();
    let rc = map_fixed_locked(gaddr, len, prot, true);
    map_lock_release();
    memlog(if prot == 0 { "reserve" } else { "commit" }, gaddr, len, prot);
    rc
}

/// Port of C `map_shared_overlay` (src/mem.c:2028).
fn map_shared_overlay(gaddr: u64, len: u64, prot: i32, fd: i32, off: u64, padded: bool, op: &str) -> i32 {
    let (mut data_lo, mut data_hi) = (0, 0);
    if !guest_range(gaddr, len, &mut data_lo, &mut data_hi) {
        return ENOMEM;
    }
    if gaddr != data_lo || (fd >= 0 && off & (GUEST_PAGE - 1) != 0) {
        return EUNSUP;
    }
    let lo = round_down(data_lo);
    let hi = round_up(data_hi);
    let mut map_off = 0u64;
    if G_PIN_N.load(Relaxed) != 0 && pinned_overlap(lo, hi) != 0 {
        return ENOMEM;
    }
    if fd >= 0 {
        let prefix = data_lo - lo;
        if off < prefix {
            return EUNSUP;
        }
        map_off = off - prefix;
        if map_off & (HOST_PAGE - 1) != 0 || map_off > i64::MAX as u64 {
            return EUNSUP;
        }
    }
    map_lock_acquire();
    let Some(r) = region_for_range(lo, hi) else {
        map_lock_release();
        return ENOMEM;
    };
    let mut p = data_lo;
    while p < data_hi {
        if slot_is_data(r.slot_load(r.slot_index(p))) == 0 {
            map_lock_release();
            return ENOMEM;
        }
        p += GUEST_PAGE;
    }
    let mut page = lo;
    while page < hi {
        if r.shared_load(r.pg_index(page)) & MEM_SHARED_PHYSICAL != 0 {
            map_lock_release();
            return EUNSUP;
        }
        let mut p = page;
        while p < page + HOST_PAGE {
            if p >= data_lo && p < data_hi {
                p += GUEST_PAGE;
                continue;
            }
            let state = r.slot_load(r.slot_index(p));
            let sibling_prot = slot_prot(state);
            if slot_is_data(state) != 0 && sibling_prot != libc::PROT_NONE as u32 {
                map_lock_release();
                return EUNSUP;
            }
            p += GUEST_PAGE;
        }
        page += HOST_PAGE;
    }
    if padded {
        // SAFETY: fcntl F_GETFL on a descriptor the caller owns (or -1, which fails).
        let fd_flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        // SAFETY: an all-zero `stat` is a valid buffer for fstat to fill.
        let mut st: libc::stat = unsafe { core::mem::zeroed() };
        let map_len = hi - lo;
        // SAFETY: `st` is a valid out-pointer.
        if fd < 0
            || fd_flags < 0
            || (fd_flags & libc::O_ACCMODE) == libc::O_RDONLY
            || map_off > i64::MAX as u64 - map_len
            // SAFETY: an open descriptor and a live structure.
            || unsafe { libc::fstat(fd, &mut st) } != 0
            || st.st_size < 0
        {
            map_lock_release();
            return EUNSUP;
        }
        let need = map_off + map_len;
        // SAFETY: ftruncate on the caller's descriptor.
        if (st.st_size as u64) < need && unsafe { libc::ftruncate(fd, need as libc::off_t) } != 0 {
            map_lock_release();
            return EUNSUP;
        }
    }
    let want = g2h(lo);
    let flags = libc::MAP_SHARED | libc::MAP_FIXED | if fd < 0 { libc::MAP_ANON } else { 0 };
    // SAFETY: replaces the guest range [lo, hi) of the arena with a shared mapping, which is the point of the call.
    let got = unsafe {
        libc::mmap(
            want,
            (hi - lo) as usize,
            host_prot(prot),
            flags,
            fd,
            map_off as libc::off_t,
        )
    };
    if got == libc::MAP_FAILED || got != want {
        map_lock_release();
        return ENOMEM;
    }
    let mut page = lo;
    while page < hi {
        let mut mask = 0u8;
        let first = if page > data_lo { page } else { data_lo };
        let end = if page + HOST_PAGE < data_hi {
            page + HOST_PAGE
        } else {
            data_hi
        };
        let mut p = first;
        while p < end {
            mask |= shared_slot_bit(p);
            p += GUEST_PAGE;
        }
        r.shared_store(
            r.pg_index(page),
            MEM_SHARED_PHYSICAL | if padded { MEM_SHARED_PADDED } else { 0 } | mask,
        );
        r.bit_set(r.pg_index(page));
        page += HOST_PAGE;
    }
    let mut p = data_lo;
    while p < data_hi {
        let i = r.slot_index(p);
        let state = r.slot_load(i);
        r.slot_store(i, slot_data_state(slot_owner(state), prot));
        p += GUEST_PAGE;
    }
    let rc = sync_host_range_locked(r, lo, hi);
    map_lock_release();
    memlog(op, gaddr, len, prot);
    rc
}

/// Port of C `ocerz_map_shared_anon` (src/mem.c:2128).
pub fn map_shared_anon(gaddr: u64, len: u64, prot: i32) -> i32 {
    map_shared_overlay(gaddr, len, prot, -1, 0, false, "shared-anon")
}

/// Port of C `ocerz_map_shared_file` (src/mem.c:2133).
pub fn map_shared_file(gaddr: u64, len: u64, prot: i32, fd: i32, off: u64) -> i32 {
    map_shared_overlay(gaddr, len, prot, fd, off, false, "shared-file")
}

/// Port of C `ocerz_map_shared_file_padded` (src/mem.c:2138).
pub fn map_shared_file_padded(gaddr: u64, len: u64, prot: i32, fd: i32, off: u64) -> i32 {
    map_shared_overlay(gaddr, len, prot, fd, off, true, "shared-file-padded")
}

/// Port of C `ocerz_map_anywhere` (src/mem.c:2145).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_map_anywhere(len: u64, prot: i32) -> u64 {
    if len == 0 || len > u64::MAX - (GUEST_PAGE - 1) {
        return 0;
    }
    let glen = guest_round_up(len);
    map_lock_acquire();
    let gaddr = find_anywhere_locked(glen, HOST_PAGE);
    if gaddr == 0 {
        if getenv(c"OCERZ_OOMLOG").is_some() {
            // SAFETY: getpid has no preconditions.
            let pid = unsafe { libc::getpid() };
            diag!(
                "ocerz: MAPOOM[{}] len={} bump_next={} arena=[{},{}) free_above_bump={}\n",
                pid,
                Hx(len),
                Hx(BUMP_NEXT.load(Relaxed)),
                Hx(ARENA_LO.load(Relaxed)),
                Hx(ARENA_HI.load(Relaxed)),
                Hx(ARENA_HI.load(Relaxed).wrapping_sub(BUMP_NEXT.load(Relaxed)))
            );
        }
        map_lock_release();
        return 0;
    }
    map_anywhere_install(gaddr, glen, prot)
}

/// The tail the two `map_anywhere` entry points share: installs the mapping found at `gaddr` and releases
/// `map_lock`.
fn map_anywhere_install(gaddr: u64, glen: u64, prot: i32) -> u64 {
    let data_hi = gaddr + glen;
    let mut guard_hi = 0;
    let rc = if allocation_guard_end(data_hi, &mut guard_hi) {
        install_mapping_locked(
            region_for_range(gaddr, guard_hi),
            gaddr,
            data_hi,
            guard_hi,
            prot,
            false,
            gaddr,
            data_hi,
            None,
        )
    } else {
        ENOMEM
    };
    if rc == OK {
        BUMP_NEXT.store(guard_hi, Relaxed);
    }
    map_lock_release();
    if rc == OK { gaddr } else { 0 }
}

/// Port of C `ocerz_map_anywhere_aligned` (src/mem.c:2176).
pub fn map_anywhere_aligned(len: u64, prot: i32, align: u64) -> u64 {
    let align = if align < HOST_PAGE { HOST_PAGE } else { align };
    if align & (align - 1) != 0 || len == 0 || len > u64::MAX - (GUEST_PAGE - 1) {
        return 0;
    }
    let glen = guest_round_up(len);
    map_lock_acquire();
    let gaddr = find_anywhere_locked(glen, align);
    if gaddr == 0 {
        map_lock_release();
        return 0;
    }
    map_anywhere_install(gaddr, glen, prot)
}

/// Port of C `ocerz_mem_prefork` (src/mem.c:2203).
pub fn mem_prefork() {
    map_lock_acquire();
}

/// Port of C `ocerz_mem_postfork` (src/mem.c:2208).
pub fn mem_postfork() {
    map_lock_release();
}

/// Port of C `ocerz_map_hint` (src/mem.c:2213).
pub fn map_hint(gaddr: u64, len: u64, prot: i32) -> i32 {
    if len == 0 || gaddr > u64::MAX - len || gaddr + len > u64::MAX - (HOST_PAGE - 1) {
        return ENOMEM;
    }
    let lo = gaddr & !(HOST_PAGE - 1);
    let hi = round_up(gaddr + len);
    if lo == 0 || hi <= lo || lo < LOW_LIMIT {
        return ENOMEM;
    }
    map_lock_acquire();
    if region_for_range(lo, hi).is_some() {
        map_lock_release();
        return ENOMEM;
    }
    if reserve_host_fixed(lo, hi - lo) != lo {
        map_lock_release();
        return ENOMEM;
    }
    if region_add(lo, hi).is_none() {
        map_lock_release();
        return ENOMEM;
    }
    let rc = map_fixed_locked(lo, hi - lo, prot, false);
    map_lock_release();
    rc
}

/// Port of C `ocerz_map_claim_fixed` (src/mem.c:2240).
pub fn map_claim_fixed(gaddr: u64, len: u64, prot: i32) -> i32 {
    let (mut lo, mut hi) = (0, 0);
    if !guest_range(gaddr, len, &mut lo, &mut hi) {
        return ENOMEM;
    }
    let mut guard_hi = 0;
    if !allocation_guard_end(hi, &mut guard_hi) {
        return ENOMEM;
    }
    map_lock_acquire();
    let r = region_for_range(round_down(lo), guard_hi);
    if r.is_none() || lo < ALLOC_FLOOR.load(Relaxed) || guard_hi > ARENA_HI.load(Relaxed) {
        map_lock_release();
        return ENOMEM;
    }
    let rc = install_mapping_locked(r, lo, hi, guard_hi, prot, false, lo, hi, None);
    if rc == OK && lo == BUMP_NEXT.load(Relaxed) {
        BUMP_NEXT.store(guard_hi, Relaxed);
    }
    map_lock_release();
    rc
}

/// Port of C `ocerz_map_donate` (src/mem.c:2262).
pub fn map_donate(len: u64) -> u64 {
    if len == 0 || len > u64::MAX - (HOST_PAGE - 1) {
        return 0;
    }
    let glen = round_up(len);
    map_lock_acquire();
    let gaddr = find_anywhere_locked(glen, HOST_PAGE);
    if gaddr == 0 {
        map_lock_release();
        return 0;
    }
    let data_hi = gaddr + glen;
    let mut guard_hi = 0;
    let mut region = None;
    let (mut affected_lo, mut affected_hi) = (u64::MAX, 0u64);
    let mut own = 0u32;
    if allocation_guard_end(data_hi, &mut guard_hi) {
        region = region_for_range(gaddr, guard_hi);
        if let Some(r) = region {
            own = claim_slots_locked(
                r,
                gaddr,
                data_hi,
                guard_hi,
                libc::PROT_READ | libc::PROT_WRITE,
                &mut affected_lo,
                &mut affected_hi,
            );
        }
    }
    let (true, Some(r)) = (own != 0, region) else {
        map_lock_release();
        return 0;
    };
    BUMP_NEXT.store(guard_hi, Relaxed);
    let mut p = gaddr;
    while p < data_hi {
        r.bit_set(r.pg_index(p));
        p += HOST_PAGE;
    }
    map_lock_release();
    gaddr
}

/// Port of C `ocerz_map_claim_region` (src/mem.c:2296).
pub fn map_claim_region(gaddr: u64, len: u64, prot: i32) -> i32 {
    let (mut lo, mut hi) = (0, 0);
    if !guest_range(gaddr, len, &mut lo, &mut hi) {
        return ENOMEM;
    }
    if G_PIN_N.load(Relaxed) != 0 && pinned_overlap(round_down(lo), round_up(hi)) != 0 {
        return ENOMEM;
    }
    map_lock_acquire();
    let r = region_for_range(round_down(lo), round_up(hi));
    match r {
        Some(rr) if !(rr.glo == ARENA_LO.load(Relaxed) && rr.ghi == ARENA_HI.load(Relaxed)) => {}
        _ => {
            map_lock_release();
            return ENOMEM;
        }
    }
    let rc = install_mapping_locked(r, lo, hi, hi, prot, false, lo, hi, None);
    map_lock_release();
    rc
}

/// Port of C `protect_part` (src/mem.c:2315).
fn protect_part(lo: u64, hi: u64, prot: i32) -> i32 {
    protect(lo, hi - lo, prot)
}

/// Port of C `ocerz_protect` (src/mem.c:2320).
pub fn protect(gaddr: u64, len: u64, prot: i32) -> i32 {
    let (mut lo, mut hi) = (0, 0);
    if !guest_range(gaddr, len, &mut lo, &mut hi) {
        return ENOMEM;
    }
    if G_PIN_N.load(Relaxed) != 0 && pinned_overlap(round_down(lo), round_up(hi)) != 0 {
        return for_unpinned(lo, hi, protect_part, prot);
    }
    map_lock_acquire();
    let r = region_for_range(round_down(lo), round_up(hi));
    let mut rc = if r.is_some() { OK } else { ENOMEM };
    let mut seen = [0u32; 64];
    let mut n = 0usize;
    let mut shared = 0u8;
    let mut p = lo;
    while rc == OK && p < hi {
        // `rc == OK` implies the region was found.
        let r = r.expect("region checked");
        let state = r.slot_load(r.slot_index(p));
        if slot_is_data(state) == 0 {
            rc = ENOMEM;
        }
        if p == lo || p & (HOST_PAGE - 1) == 0 {
            shared = r.shared_load(r.pg_index(p));
        }
        if shared & MEM_SHARED_PHYSICAL != 0 && shared & shared_slot_bit(p) == 0 && prot != libc::PROT_NONE {
            rc = EUNSUP;
        }
        if n < seen.len() {
            seen[n] = slot_owner(state);
        }
        p += GUEST_PAGE;
        n += 1;
    }
    if rc == OK {
        let r = r.expect("region checked");
        n = 0;
        let mut p = lo;
        while p < hi {
            let i = r.slot_index(p);
            let own = if n < seen.len() {
                seen[n]
            } else {
                slot_owner(r.slot_load(i))
            };
            r.slot_store(i, slot_data_state(own, prot));
            p += GUEST_PAGE;
            n += 1;
        }
        rc = sync_host_range_locked(r, lo, hi);
    }
    map_lock_release();
    memlog(
        if host_prot(prot) == (libc::PROT_READ | libc::PROT_WRITE) {
            "prot-rw"
        } else {
            "prot-ro"
        },
        gaddr,
        len,
        prot,
    );
    rc
}

/// Port of C `unmap_part` (src/mem.c:2363).
fn unmap_part(lo: u64, hi: u64, _unused: i32) -> i32 {
    unmap(lo, hi - lo)
}

/// Port of C `ocerz_unmap` (src/mem.c:2369).
pub fn unmap(gaddr: u64, len: u64) -> i32 {
    let (mut lo, mut hi) = (0, 0);
    if !guest_range(gaddr, len, &mut lo, &mut hi) {
        return ENOMEM;
    }
    if G_PIN_N.load(Relaxed) != 0 && pinned_overlap(round_down(lo), round_up(hi)) != 0 {
        return for_unpinned(lo, hi, unmap_part, 0);
    }
    map_lock_acquire();
    let Some(r) = region_for_range(round_down(lo), round_up(hi)) else {
        map_lock_release();
        return ENOMEM;
    };
    let (mut affected_lo, mut affected_hi) = (u64::MAX, 0u64);
    release_range_locked(r, lo, hi, &mut affected_lo, &mut affected_hi);
    let rc = sync_host_range_locked(r, affected_lo, affected_hi);
    map_lock_release();
    memlog("unmap", gaddr, len, 0);

    if gaddr <= 0x10000 && hi >= 0x100000000 {
        init_gate_release();
    }
    rc
}

static G_ARMSTAT_ARMED: AtomicU64 = AtomicU64::new(0);

static G_ARMSTAT_FAULTS: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_mem_armed_any` (src/mem.c:2394).
pub fn mem_armed_any() -> i32 {
    i32::from(G_ARMED_LIVE.load(Relaxed) > 0)
}

/// Port of C `armstat_dump` (src/mem.c:2395).
extern "C" fn armstat_dump() {
    // SAFETY: getpid has no preconditions.
    let pid = unsafe { libc::getpid() };
    diag!(
        "ocerz: ARMSTAT[{}] armed={} write-faults={}\n",
        pid,
        G_ARMSTAT_ARMED.load(Relaxed),
        G_ARMSTAT_FAULTS.load(Relaxed)
    );
}

/// Port of C `ocerz_mem_arm_exec` (src/mem.c:2400).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_mem_arm_exec(lo: u64, hi: u64) -> i32 {
    static DIS: AtomicI32 = AtomicI32::new(-1);
    let mut dis = DIS.load(Relaxed);
    if dis < 0 {
        dis = i32::from(getenv(c"OCERZ_NO_ARM_EXEC").is_some());
        DIS.store(dis, Relaxed);
        if getenv(c"OCERZ_ARMSTAT").is_some() {
            // SAFETY: `armstat_dump` is a valid atexit handler.
            unsafe { libc::atexit(armstat_dump) };
        }
    }
    if dis != 0 || hi <= lo {
        return 0;
    }
    let plo = round_down(lo);
    let phi = round_up(hi);
    if region_for_range(plo, phi).is_none() {
        // the shared cache's code, which no region holds: every block a launch loads
        return 0;
    }
    map_lock_acquire();
    let r = region_for_range(plo, phi);
    let mut n = 0;
    if let Some(r) = r.filter(|r| !r.armed.is_null()) {
        let mut page = plo;
        while page < phi {
            let cur = page;
            page += HOST_PAGE;
            let i = r.pg_index(cur);
            if r.armed_at(i) != 0 {
                continue;
            }
            if r.bit_test(i) == 0 {
                continue;
            }
            if r.shared_load(i) & MEM_SHARED_PHYSICAL != 0 {
                continue;
            }
            let mut code_writable = false;
            let slo = if lo > cur { lo } else { cur };
            let shi = if hi < cur + HOST_PAGE { hi } else { cur + HOST_PAGE };
            let mut p = slo & !(GUEST_PAGE - 1);
            while p < shi {
                let st = r.slot_load(r.slot_index(p));
                if slot_is_data(st) != 0 && slot_prot(st) & libc::PROT_WRITE as u32 != 0 {
                    code_writable = true;
                    break;
                }
                p += GUEST_PAGE;
            }
            if !code_writable {
                continue;
            }
            let mut has_data = 0;
            let gp = host_page_guest_prot(r, cur, &mut has_data);
            if has_data == 0 {
                continue;
            }
            r.armed_set(i, 1);
            if !mprotect(g2h(cur), HOST_PAGE, host_prot(gp) & !libc::PROT_WRITE) {
                r.armed_set(i, 0);
            } else {
                n += 1;
                G_ARMSTAT_ARMED.fetch_add(1, Relaxed);
                G_ARMED_LIVE.fetch_add(1, Relaxed);
            }
        }
    }
    map_lock_release();
    n
}

/// Port of C `ocerz_mem_disarm_range` (src/mem.c:2447).
///
/// # Safety
///
/// `pages` must be valid for `max` writes.
pub unsafe fn mem_disarm_range(lo: u64, hi: u64, pages: *mut u64, max: i32) -> i32 {
    if hi <= lo || G_ARMED_LIVE.load(Relaxed) <= 0 {
        return 0;
    }
    let plo = round_down(lo);
    let phi = round_up(hi);
    let mut n = 0i32;
    map_lock_acquire();
    let r = region_for_range(plo, phi);
    if let Some(r) = r.filter(|r| !r.armed.is_null()) {
        let mut page = plo;
        while page < phi && n < max {
            let cur = page;
            page += HOST_PAGE;
            let i = r.pg_index(cur);
            if r.armed_at(i) == 0 {
                continue;
            }
            r.disarm_counted(i);
            let mut has_data = 0;
            let gp = host_page_guest_prot(r, cur, &mut has_data);
            if has_data != 0 {
                mprotect(g2h(cur), HOST_PAGE, host_prot(gp));
            }
            // SAFETY: `n < max`, inside the caller's buffer.
            unsafe { *pages.add(n as usize) = cur };
            n += 1;
        }
    }
    map_lock_release();
    n
}

/// C `static int disarm_ri` (src/mem.c:2471).
static DISARM_RI: AtomicI32 = AtomicI32::new(0);

/// C `static size_t disarm_pi` (src/mem.c:2472).
static DISARM_PI: AtomicUsize = AtomicUsize::new(0);

/// Port of C `ocerz_mem_disarm_all` (src/mem.c:2474).
///
/// # Safety
///
/// `pages` must be valid for `max` writes.
pub unsafe fn mem_disarm_all(pages: *mut u64, max: i32) -> i32 {
    if G_ARMED_LIVE.load(Relaxed) <= 0 {
        return 0;
    }
    let mut n = 0i32;
    map_lock_acquire();
    let sri = DISARM_RI.load(Relaxed);
    let spi = DISARM_PI.load(Relaxed);
    let mut pass = 0;
    while pass < 2 && n < max {
        let rend = if pass != 0 { sri + 1 } else { REGION_N.load(Relaxed) };
        let mut ri = if pass != 0 { 0 } else { sri };
        while ri < rend && n < max {
            let r = region_at(ri as usize);
            if r.armed.is_null() {
                ri += 1;
                continue;
            }
            let mut np = ((r.ghi - r.glo) / HOST_PAGE) as usize;
            let mut i = if pass == 0 && ri == sri { spi } else { 0 };
            if pass != 0 && ri == sri && spi < np {
                np = spi;
            }
            while i < np && n < max {
                if r.armed_at(i) == 0 {
                    i += 1;
                    continue;
                }
                r.disarm_counted(i);
                let page = r.glo + i as u64 * HOST_PAGE;
                let mut has_data = 0;
                let gp = host_page_guest_prot(r, page, &mut has_data);
                if has_data != 0 {
                    mprotect(g2h(page), HOST_PAGE, host_prot(gp));
                }
                // SAFETY: `n < max`, inside the caller's buffer.
                unsafe { *pages.add(n as usize) = page };
                n += 1;
                i += 1;
            }
            DISARM_RI.store(ri, Relaxed);
            DISARM_PI.store(i, Relaxed);
            ri += 1;
        }
        pass += 1;
    }
    map_lock_release();
    n
}

/// Port of C `ocerz_mem_exec_write_fault` (src/mem.c:2507).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_mem_exec_write_fault(gaddr: u64) -> i32 {
    if gaddr == u64::MAX {
        return 0;
    }
    let page = round_down(gaddr);
    map_lock_acquire();
    let r = region_for_range(page, page + HOST_PAGE);
    let mut hit = 0;
    if let Some(r) = r.filter(|r| !r.armed.is_null()) {
        let i = r.pg_index(page);
        let mut has_data = 0;
        let gp = host_page_guest_prot(r, page, &mut has_data);
        if r.armed_at(i) != 0 {
            r.disarm_counted(i);
            G_ARMSTAT_FAULTS.fetch_add(1, Relaxed);
            if has_data != 0 && mprotect(g2h(page), HOST_PAGE, host_prot(gp)) {
                hit = 1;
            }
        } else if has_data != 0
            && r.bit_test(i) != 0
            && gp & libc::PROT_WRITE != 0
            && r.shared_load(i) & MEM_SHARED_PHYSICAL == 0
        {
            hit = 2;
        }
    }
    map_lock_release();
    hit
}

/// Port of C `ocerz_addr_committed` (src/mem.c:2533).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_addr_committed(gaddr: u64) -> i32 {
    if gaddr == u64::MAX {
        return -1;
    }
    let Some(r) = region_for_range(round_down(gaddr), round_up(gaddr.wrapping_add(1))) else {
        return -1;
    };
    i32::from(slot_is_data(r.slot_load(r.slot_index(gaddr))) != 0)
}

/// Port of C `ocerz_addr_prot` (src/mem.c:2543).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_addr_prot(gaddr: u64) -> i32 {
    if gaddr == u64::MAX {
        return -1;
    }
    let Some(r) = region_for_range(round_down(gaddr), round_up(gaddr.wrapping_add(1))) else {
        return -1;
    };
    let state = r.slot_load(r.slot_index(gaddr));
    if slot_is_data(state) == 0 {
        return -1;
    }
    slot_prot(state) as i32
}

/// 1 if a mapping, of any protection, or an allocation's guard covers the guest page at gaddr, 0 if it is free,
/// -1 outside the arena: what mincore and an mmap hint ask, where ocerz_addr_prot sees only readable data.
///
/// Port of C `ocerz_addr_mapped` (src/mem.c:2559).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_addr_mapped(gaddr: u64) -> i32 {
    if gaddr == u64::MAX {
        return -1;
    }
    let Some(r) = region_for_range(round_down(gaddr), round_up(gaddr.wrapping_add(1))) else {
        return -1;
    };
    i32::from(r.slot_load(r.slot_index(gaddr)) != 0)
}

/// Raises the address ocerz_map_anywhere hands memory out from, leaving what lies below to fixed mappings.
///
/// Port of C `ocerz_mem_set_alloc_floor` (src/mem.c:2570).
pub fn mem_set_alloc_floor(floor: u64) {
    map_lock_acquire();
    if floor > ALLOC_FLOOR.load(Relaxed) && floor < ARENA_HI.load(Relaxed) {
        ALLOC_FLOOR.store(floor, Relaxed);
        if BUMP_NEXT.load(Relaxed) < floor {
            BUMP_NEXT.store(floor, Relaxed);
        }
    }
    map_lock_release();
}

/// Keeps allocations without an address below ceiling, leaving the arena above it to callers that map by address.
///
/// Port of C `ocerz_mem_set_alloc_ceiling` (src/mem.c:2581).
pub fn mem_set_alloc_ceiling(ceiling: u64) -> i32 {
    map_lock_acquire();
    let ok = ceiling > ALLOC_FLOOR.load(Relaxed) && ceiling <= alloc_top() && BUMP_NEXT.load(Relaxed) <= ceiling;
    if ok {
        ALLOC_CEILING.store(ceiling, Relaxed);
    }
    map_lock_release();
    if ok { OK } else { ENOMEM }
}

/// Port of C `ocerz_addr_readable` (src/mem.c:2591).
pub fn addr_readable(gaddr: u64) -> i32 {
    let prot = ocerz_addr_prot(gaddr);
    i32::from(prot >= 0 && prot & libc::PROT_READ != 0)
}

/// Port of C `ocerz_mem_overlaps` (src/mem.c:2597).
pub fn mem_overlaps(gaddr: u64, len: u64) -> i32 {
    if len == 0 || gaddr > u64::MAX - len {
        return 0;
    }
    let lo = round_down(gaddr);
    let hi = gaddr + len;
    let n = REGION_N.load(Acquire);
    i32::from((0..n as usize).map(region_at).any(|r| lo < r.ghi && hi > r.glo))
}

/// Port of C `ocerz_host_region_prot` (src/mem.c:2609).
///
/// # Safety
///
/// `base` and `size` are null or valid for writes.
pub unsafe fn host_region_prot(gaddr: u64, base: *mut u64, size: *mut u64) -> u32 {
    let mut a = g2h(gaddr) as usize as u64;
    let mut sz = 0u64;
    let mut info = [0i32; 9];
    let mut cnt = mach::VM_REGION_BASIC_INFO_COUNT_64;
    let mut obj = 0u32;
    // SAFETY: `info` has room for the 9 words of a vm_region_basic_info_data_64_t.
    let kr = unsafe {
        mach::mach_vm_region(
            mach2::traps::mach_task_self(),
            &mut a,
            &mut sz,
            mach::VM_REGION_BASIC_INFO_64,
            info.as_mut_ptr(),
            &mut cnt,
            &mut obj,
        )
    };
    if kr != 0 {
        return !0u32;
    }
    // SAFETY: the caller guarantees the pointers are null or valid.
    unsafe {
        if !base.is_null() {
            *base = a;
        }
        if !size.is_null() {
            *size = sz;
        }
    }
    (info[0] as u32 & 0xff) | ((info[1] as u32 & 0xff) << 8)
}
