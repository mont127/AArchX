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

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::types::Vec128;

// TODO(port): C macro OCERZ_COMMPAGE_LO = 0x00007fffffe00000ull

// TODO(port): C macro OCERZ_COMMPAGE_HI = 0x00007fffffe04000ull

/// C `OCERZ_LOW_LIMIT`.
pub const LOW_LIMIT: u64 = 0x0000000300000000u64;

/// C `OCERZ_NULL_LIMIT`.
pub const NULL_LIMIT: u64 = 0x0000000000010000u64;

// TODO(port): C macro OCERZ_TOP_LO = 0x00007ffffe000000ull

// TODO(port): C macro OCERZ_TOP_HI = 0x00007fffffe00000ull

/// C `OCERZ_GUEST_PAGE_SIZE`.
pub const GUEST_PAGE_SIZE: u64 = 0x1000u64;

/// C `OCERZ_HOST_PAGE_SIZE`.
pub const HOST_PAGE_SIZE: u64 = 0x4000u64;

/// C `OCERZ_WINE_ARENA_BASE`.
pub const WINE_ARENA_BASE: u64 = 0x7a0000000000u64;

/// Port of C `ocerz_pinned_page` (include/ocerz/mem.h).
pub fn pinned_page(gaddr: u64) -> i32 {
    todo!("port ocerz_pinned_page")
}

/// Port of C `ocerz_g2h` (include/ocerz/mem.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_g2h(gaddr: u64) -> *mut c_void {
    todo!("port ocerz_g2h")
}

/// Port of C `ocerz_h2g` (include/ocerz/mem.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn h2g(haddr: *const c_void) -> u64 {
    todo!("port ocerz_h2g")
}

/// Port of C `ocerz_host_in_guest_space` (include/ocerz/mem.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn host_in_guest_space(haddr: *const c_void) -> i32 {
    todo!("port ocerz_host_in_guest_space")
}

/// Port of C `ocerz_host_in_guest_reservation` (include/ocerz/mem.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn host_in_guest_reservation(haddr: *const c_void) -> i32 {
    todo!("port ocerz_host_in_guest_reservation")
}

/// Port of C `ocerz_ld` (include/ocerz/mem.h).
pub fn ld(gaddr: u64, size: i32) -> u64 {
    todo!("port ocerz_ld")
}

/// Port of C `ocerz_st` (include/ocerz/mem.h).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_st(gaddr: u64, size: i32, v: u64) {
    todo!("port ocerz_st")
}

/// Port of C `ocerz_ld128` (include/ocerz/mem.h).
pub fn ld128(gaddr: u64) -> Vec128 {
    todo!("port ocerz_ld128")
}

/// Port of C `ocerz_st128` (include/ocerz/mem.h).
pub fn st128(gaddr: u64, v: Vec128) {
    todo!("port ocerz_st128")
}

/// C `OCERZ_GUEST_PAGE` (src/mem.c:130).
const GUEST_PAGE: u64 = crate::mem::GUEST_PAGE_SIZE;

/// C `OCERZ_HOST_PAGE` (src/mem.c:131).
const HOST_PAGE: u64 = crate::mem::HOST_PAGE_SIZE;

// TODO(port): initializer at src/mem.c:133
/// C `static pthread_mutex_t map_lock` (src/mem.c:133).
static MAP_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `map_lock_acquire` (src/mem.c:137).
fn map_lock_acquire() {
    todo!("port map_lock_acquire")
}

/// Port of C `map_lock_release` (src/mem.c:151).
fn map_lock_release() {
    todo!("port map_lock_release")
}

// TODO(port): initializer at src/mem.c:157
/// C `static pthread_mutex_t g_initgate_m` (src/mem.c:157).
static G_INITGATE_M: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/mem.c:158
/// C `static pthread_cond_t g_initgate_cv` (src/mem.c:158).
static G_INITGATE_CV: crate::util::RacyCell<libc::pthread_cond_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_cond_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/mem.c:159
/// C `static volatile int g_init_released` (src/mem.c:159).
static G_INIT_RELEASED: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_init_gate_arm` (src/mem.c:161).
pub fn init_gate_arm() {
    todo!("port ocerz_init_gate_arm")
}

/// Port of C `ocerz_init_gate_release` (src/mem.c:168).
pub fn init_gate_release() {
    todo!("port ocerz_init_gate_release")
}

/// Port of C `ocerz_init_gate_wait` (src/mem.c:180).
pub fn init_gate_wait() {
    todo!("port ocerz_init_gate_wait")
}

/// Port of C `ocerz_init_gate_prefork` (src/mem.c:188).
pub fn init_gate_prefork() {
    todo!("port ocerz_init_gate_prefork")
}

/// Port of C `ocerz_init_gate_postfork_parent` (src/mem.c:193).
pub fn init_gate_postfork_parent() {
    todo!("port ocerz_init_gate_postfork_parent")
}

/// Port of C `ocerz_init_gate_postfork_child` (src/mem.c:198).
pub fn init_gate_postfork_child() {
    todo!("port ocerz_init_gate_postfork_child")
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

/// C `int ocerz_low_spec_ok`.
pub static LOW_SPEC_OK: AtomicI32 = AtomicI32::new(0);

/// C `uint8_t * ocerz_commpage`.
pub static COMMPAGE: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t bump_next` (src/mem.c:213).
static BUMP_NEXT: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t alloc_floor` (src/mem.c:214).
static ALLOC_FLOOR: AtomicU64 = AtomicU64::new(0);

/// Port of C `align_up` (src/mem.c:216).
fn align_up(value: u64, align: u64) -> u64 {
    todo!("port align_up")
}

// TODO(port): C macro MEM_SLOT_OWNER_MASK = 0x00ffffffu (src/mem.c:221)

/// C `MEM_SLOT_PROT_SHIFT` (src/mem.c:222).
const MEM_SLOT_PROT_SHIFT: u64 = 24u64;

/// C `MEM_SLOT_PROT_MASK` (src/mem.c:223).
const MEM_SLOT_PROT_MASK: u64 = 0x07000000u64;

/// C `MEM_SLOT_GUARD` (src/mem.c:224).
const MEM_SLOT_GUARD: u64 = 0x80000000u64;

/// C `MEM_SHARED_SLOT_MASK` (src/mem.c:226).
const MEM_SHARED_SLOT_MASK: u64 = 0x0fu64;

/// C `MEM_SHARED_PADDED` (src/mem.c:227).
const MEM_SHARED_PADDED: u64 = 0x40u64;

/// C `MEM_SHARED_PHYSICAL` (src/mem.c:228).
const MEM_SHARED_PHYSICAL: u64 = 0x80u64;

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

/// C `MEM_REGION_MAX` (src/mem.c:250).
const MEM_REGION_MAX: u64 = 128u64;

/// C `static MemRegion[128] regions` (src/mem.c:251).
static REGIONS: crate::util::RacyCell<[MemRegion; 128]> =
    // SAFETY: all-zero bytes are a valid `[MemRegion; 128]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static long g_armed_live` (src/mem.c:252).
static G_ARMED_LIVE: AtomicI64 = AtomicI64::new(0);

/// C `static int region_n` (src/mem.c:253).
static REGION_N: AtomicI32 = AtomicI32::new(0);

/// C `static MemOwner * owners` (src/mem.c:255).
static OWNERS: core::sync::atomic::AtomicPtr<MemOwner> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t owner_n` (src/mem.c:256).
static OWNER_N: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t owner_cap` (src/mem.c:257).
static OWNER_CAP: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t owner_free` (src/mem.c:258).
static OWNER_FREE: AtomicU32 = AtomicU32::new(0);

// TODO(port): C macro OCERZ_CP_BOOTTIME_USEC = 0xc8 (src/mem.c:260)

/// Port of C `ocerz_commpage_init` (src/mem.c:262).
pub fn commpage_init() {
    todo!("port ocerz_commpage_init")
}

/// Port of C `round_down` (src/mem.c:305).
fn round_down(v: u64) -> u64 {
    todo!("port round_down")
}

/// Port of C `round_up` (src/mem.c:310).
fn round_up(v: u64) -> u64 {
    todo!("port round_up")
}

/// Port of C `guest_round_down` (src/mem.c:315).
fn guest_round_down(v: u64) -> u64 {
    todo!("port guest_round_down")
}

/// Port of C `guest_round_up` (src/mem.c:320).
fn guest_round_up(v: u64) -> u64 {
    todo!("port guest_round_up")
}

/// Port of C `host_prot` (src/mem.c:325).
fn host_prot(prot: i32) -> i32 {
    todo!("port host_prot")
}

/// Port of C `page_host_prot` (src/mem.c:336).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn page_host_prot(r: *const MemRegion, i: usize, guest_prot: i32) -> i32 {
    todo!("port page_host_prot")
}

/// Port of C `region_for_range` (src/mem.c:344).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn region_for_range(lo: u64, hi: u64) -> *mut MemRegion {
    todo!("port region_for_range")
}

/// Port of C `pg_index` (src/mem.c:355).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pg_index(r: *const MemRegion, gaddr: u64) -> usize {
    todo!("port pg_index")
}

/// Port of C `slot_index` (src/mem.c:360).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slot_index(r: *const MemRegion, gaddr: u64) -> usize {
    todo!("port slot_index")
}

/// Port of C `slot_load` (src/mem.c:365).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slot_load(r: *const MemRegion, i: usize) -> u32 {
    todo!("port slot_load")
}

/// Port of C `slot_owner` (src/mem.c:370).
fn slot_owner(state: u32) -> u32 {
    todo!("port slot_owner")
}

/// Port of C `slot_is_data` (src/mem.c:375).
fn slot_is_data(state: u32) -> i32 {
    todo!("port slot_is_data")
}

/// Port of C `slot_data_state` (src/mem.c:380).
fn slot_data_state(owner: u32, prot: i32) -> u32 {
    todo!("port slot_data_state")
}

/// Port of C `slot_class` (src/mem.c:385).
fn slot_class(state: u32) -> u32 {
    todo!("port slot_class")
}

/// Port of C `region_slots` (src/mem.c:390).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn region_slots(r: *const MemRegion) -> usize {
    todo!("port region_slots")
}

/// Port of C `word_bit_put` (src/mem.c:395).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn word_bit_put(w: *mut u64, i: usize, on: i32) {
    todo!("port word_bit_put")
}

/// Port of C `word_bits_fill` (src/mem.c:403).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn word_bits_fill(w: *mut u64, i0: usize, i1: usize, on: i32) {
    todo!("port word_bits_fill")
}

/// Port of C `word_bit_next` (src/mem.c:413).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn word_bit_next(w: *const u64, i: usize, n: usize, on: i32) -> usize {
    todo!("port word_bit_next")
}

/// Port of C `word_bit_prev` (src/mem.c:426).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn word_bit_prev(w: *const u64, i: usize) -> usize {
    todo!("port word_bit_prev")
}

/// Port of C `slot_edge_sync` (src/mem.c:438).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slot_edge_sync(r: *const MemRegion, i: usize) {
    todo!("port slot_edge_sync")
}

/// Port of C `slot_edges_uniform` (src/mem.c:446).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slot_edges_uniform(r: *const MemRegion, i0: usize, i1: usize) {
    todo!("port slot_edges_uniform")
}

/// Port of C `slot_store` (src/mem.c:455).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slot_store(r: *const MemRegion, i: usize, value: u32) {
    todo!("port slot_store")
}

/// Port of C `bit_test` (src/mem.c:465).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bit_test(r: *const MemRegion, i: usize) -> i32 {
    todo!("port bit_test")
}

/// Port of C `bit_set` (src/mem.c:471).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bit_set(r: *const MemRegion, i: usize) {
    todo!("port bit_set")
}

/// Port of C `bit_clr` (src/mem.c:478).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bit_clr(r: *const MemRegion, i: usize) {
    todo!("port bit_clr")
}

/// Port of C `shared_load` (src/mem.c:485).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn shared_load(r: *const MemRegion, i: usize) -> u8 {
    todo!("port shared_load")
}

/// Port of C `shared_store` (src/mem.c:490).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn shared_store(r: *const MemRegion, i: usize, value: u8) {
    todo!("port shared_store")
}

/// Port of C `shared_slot_bit` (src/mem.c:496).
fn shared_slot_bit(gaddr: u64) -> u8 {
    todo!("port shared_slot_bit")
}

/// Port of C `region_add` (src/mem.c:502).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn region_add(glo: u64, ghi: u64) -> *mut MemRegion {
    todo!("port region_add")
}

/// Port of C `guest_range` (src/mem.c:536).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_range(gaddr: u64, len: u64, lo: *mut u64, hi: *mut u64) -> i32 {
    todo!("port guest_range")
}

/// Port of C `allocation_guard_end` (src/mem.c:548).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn allocation_guard_end(data_hi: u64, guard_hi: *mut u64) -> i32 {
    todo!("port allocation_guard_end")
}

/// Port of C `map_refuse` (src/mem.c:559).
fn map_refuse(site: i32, lo: u64, hi: u64, rc: i32) -> i32 {
    todo!("port map_refuse")
}

/// C `PIN_MAX` (src/mem.c:570).
const PIN_MAX: u64 = 256u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/mem.c:571:8)` (mem.c:571).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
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

impl Default for GPinT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/mem.c:571:8)[256] g_pin` (src/mem.c:571).
static G_PIN: crate::util::RacyCell<[GPinT; 256]> =
    // SAFETY: all-zero bytes are a valid `[GPinT; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_pin_n` (src/mem.c:572).
static G_PIN_N: AtomicI32 = AtomicI32::new(0);

/// C `uint8_t * ocerz_pin_map`.
pub static PIN_MAP: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `pinned_overlap` (src/mem.c:575).
fn pinned_overlap(lo: u64, hi: u64) -> i32 {
    todo!("port pinned_overlap")
}

/// Port of C `ocerz_mem_pinned` (src/mem.c:583).
pub fn mem_pinned(gaddr: u64, len: u64) -> i32 {
    todo!("port ocerz_mem_pinned")
}

/// Port of C `for_unpinned` (src/mem.c:590).
fn for_unpinned(lo: u64, hi: u64, fn_: Option<unsafe extern "C" fn(u64, u64, i32) -> i32>, arg: i32) -> i32 {
    todo!("port for_unpinned")
}

/// Port of C `owner_create_locked` (src/mem.c:616).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn owner_create_locked(r: *const MemRegion, live_slots: u32, guard_lo: u64, guard_hi: u64) -> u32 {
    todo!("port owner_create_locked")
}

/// Port of C `owner_cancel_locked` (src/mem.c:652).
fn owner_cancel_locked(id: u32) {
    todo!("port owner_cancel_locked")
}

/// Port of C `affected_include` (src/mem.c:661).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn affected_include(lo: u64, hi: u64, affected_lo: *mut u64, affected_hi: *mut u64) {
    todo!("port affected_include")
}

/// Port of C `owner_retire_locked` (src/mem.c:672).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn owner_retire_locked(id: u32, affected_lo: *mut u64, affected_hi: *mut u64) {
    todo!("port owner_retire_locked")
}

/// Port of C `release_slot_locked` (src/mem.c:695).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn release_slot_locked(r: *mut MemRegion, gaddr: u64, affected_lo: *mut u64, affected_hi: *mut u64) {
    todo!("port release_slot_locked")
}

/// Port of C `release_owner_run_locked` (src/mem.c:718).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn release_owner_run_locked(id: u32, n: u64, affected_lo: *mut u64, affected_hi: *mut u64) {
    todo!("port release_owner_run_locked")
}

/// Port of C `release_range_locked` (src/mem.c:731).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn release_range_locked(r: *mut MemRegion, lo: u64, hi: u64, affected_lo: *mut u64, affected_hi: *mut u64) {
    todo!("port release_range_locked")
}

/// Port of C `slots_are_free` (src/mem.c:775).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slots_are_free(r: *const MemRegion, lo: u64, hi: u64) -> i32 {
    todo!("port slots_are_free")
}

/// Port of C `host_pages_plain_locked` (src/mem.c:787).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_pages_plain_locked(r: *const MemRegion, lo: u64, hi: u64) -> i32 {
    todo!("port host_pages_plain_locked")
}

/// Port of C `bits_set_range` (src/mem.c:800).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bits_set_range(r: *const MemRegion, i0: usize, i1: usize) {
    todo!("port bits_set_range")
}

/// Port of C `bits_clr_range` (src/mem.c:813).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bits_clr_range(r: *const MemRegion, i0: usize, i1: usize) {
    todo!("port bits_clr_range")
}

/// Port of C `install_fresh_locked` (src/mem.c:826).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn install_fresh_locked(
    r: *mut MemRegion,
    lo: u64,
    hi: u64,
    guard_hi: u64,
    prot: i32,
    owner_out: *mut u32,
) -> i32 {
    todo!("port install_fresh_locked")
}

/// Port of C `claim_slots_locked` (src/mem.c:866).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn claim_slots_locked(
    r: *mut MemRegion,
    lo: u64,
    hi: u64,
    guard_hi: u64,
    prot: i32,
    affected_lo: *mut u64,
    affected_hi: *mut u64,
) -> u32 {
    todo!("port claim_slots_locked")
}

/// Port of C `host_make_writable` (src/mem.c:887).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_make_writable(hp: *mut c_void) -> i32 {
    todo!("port host_make_writable")
}

/// Port of C `memlog` (src/mem.c:900).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn memlog(op: *const c_char, gaddr: u64, len: u64, prot: i32) {
    todo!("port memlog")
}

/// Port of C `ocerz_no_batch_vm` (src/mem.c:952).
fn no_batch_vm() -> i32 {
    todo!("port ocerz_no_batch_vm")
}

/// Port of C `commit_range` (src/mem.c:960).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn commit_range(r: *const MemRegion, lo: u64, hi: u64, hprot: i32, zlo: u64, zhi: u64) -> i32 {
    todo!("port commit_range")
}

/// Port of C `host_page_guest_prot` (src/mem.c:1038).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_page_guest_prot(r: *const MemRegion, page: u64, has_data: *mut i32) -> i32 {
    todo!("port host_page_guest_prot")
}

/// Port of C `sync_host_page_locked` (src/mem.c:1054).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sync_host_page_locked(r: *const MemRegion, page: u64) -> i32 {
    todo!("port sync_host_page_locked")
}

/// Port of C `sync_host_gap_locked` (src/mem.c:1097).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sync_host_gap_locked(r: *const MemRegion, lo: u64, hi: u64) -> i32 {
    todo!("port sync_host_gap_locked")
}

/// Port of C `sync_host_range_locked` (src/mem.c:1119).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sync_host_range_locked(r: *const MemRegion, lo: u64, hi: u64) -> i32 {
    todo!("port sync_host_range_locked")
}

/// Port of C `shared_replacement_allowed_locked` (src/mem.c:1186).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn shared_replacement_allowed_locked(r: *const MemRegion, lo: u64, hi: u64) -> i32 {
    todo!("port shared_replacement_allowed_locked")
}

/// Port of C `preserves_padded_page_locked` (src/mem.c:1213).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn preserves_padded_page_locked(r: *const MemRegion, page: u64, lo: u64, hi: u64) -> i32 {
    todo!("port preserves_padded_page_locked")
}

/// Port of C `update_padded_slots_locked` (src/mem.c:1222).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn update_padded_slots_locked(r: *const MemRegion, lo: u64, hi: u64, add: i32) {
    todo!("port update_padded_slots_locked")
}

/// Port of C `detach_replaced_shared_pages_locked` (src/mem.c:1242).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn detach_replaced_shared_pages_locked(r: *const MemRegion, lo: u64, hi: u64) -> i32 {
    todo!("port detach_replaced_shared_pages_locked")
}

/// Port of C `replace_whole_owner_locked` (src/mem.c:1266).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn replace_whole_owner_locked(
    r: *mut MemRegion,
    lo: u64,
    hi: u64,
    prot: i32,
    zero_lo: u64,
    zero_hi: u64,
    owner_out: *mut u32,
) -> i32 {
    todo!("port replace_whole_owner_locked")
}

/// Port of C `install_mapping_locked` (src/mem.c:1304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn install_mapping_locked(
    r: *mut MemRegion,
    lo: u64,
    hi: u64,
    guard_hi: u64,
    prot: i32,
    replace: i32,
    zero_lo: u64,
    zero_hi: u64,
    owner_out: *mut u32,
) -> i32 {
    todo!("port install_mapping_locked")
}

/// Port of C `ocerz_commit_fault_page` (src/mem.c:1436).
pub fn commit_fault_page(gaddr: u64) -> i32 {
    todo!("port ocerz_commit_fault_page")
}

/// Port of C `ocerz_mem_init` (src/mem.c:1472).
pub fn mem_init(lo: u64, hi: u64) -> i32 {
    todo!("port ocerz_mem_init")
}

/// C `int ocerz_wine_process`.
pub static WINE_PROCESS: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_mem_init_identity_at` (src/mem.c:1501).
pub fn mem_init_identity_at(base: u64, size: u64) -> i32 {
    todo!("port ocerz_mem_init_identity_at")
}

/// Port of C `ocerz_mem_init_identity` (src/mem.c:1517).
pub fn mem_init_identity(size: u64) -> i32 {
    todo!("port ocerz_mem_init_identity")
}

/// Port of C `identity_arena` (src/mem.c:1536).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn identity_arena(p: *mut c_void, size: u64) -> i32 {
    todo!("port identity_arena")
}

/// C `static uint64_t alloc_ceiling` (src/mem.c:1568).
static ALLOC_CEILING: AtomicU64 = AtomicU64::new(0);

/// Port of C `alloc_top` (src/mem.c:1570).
fn alloc_top() -> u64 {
    todo!("port alloc_top")
}

/// Port of C `find_free_span_locked` (src/mem.c:1575).
fn find_free_span_locked(start: u64, end: u64, glen: u64, align: u64) -> u64 {
    todo!("port find_free_span_locked")
}

/// Port of C `find_anywhere_locked` (src/mem.c:1619).
fn find_anywhere_locked(glen: u64, align: u64) -> u64 {
    todo!("port find_anywhere_locked")
}

/// Port of C `reserve_host_fixed` (src/mem.c:1631).
fn reserve_host_fixed(base: u64, size: u64) -> u64 {
    todo!("port reserve_host_fixed")
}

/// Port of C `ocerz_low_fill_host_holes` (src/mem.c:1652).
pub fn low_fill_host_holes() {
    todo!("port ocerz_low_fill_host_holes")
}

/// Port of C `pin_add` (src/mem.c:1683).
fn pin_add(lo: u64, hi: u64) {
    todo!("port pin_add")
}

/// Port of C `pin_alias` (src/mem.c:1697).
fn pin_alias(lo: u64, hi: u64) -> u64 {
    todo!("port pin_alias")
}

/// Port of C `ocerz_mem_range_in_use` (src/mem.c:1712).
pub fn mem_range_in_use(gaddr: u64, len: u64) -> i32 {
    todo!("port ocerz_mem_range_in_use")
}

/// Port of C `ocerz_mem_unpinned_parts` (src/mem.c:1727).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn mem_unpinned_parts(lo: u64, hi: u64, out: *mut u64, max: i32) -> i32 {
    todo!("port ocerz_mem_unpinned_parts")
}

/// Port of C `ocerz_mem_pin_refresh` (src/mem.c:1765).
pub fn mem_pin_refresh() {
    todo!("port ocerz_mem_pin_refresh")
}

/// Port of C `ocerz_host_low_readable` (src/mem.c:1780).
pub fn host_low_readable(lo: u64, hi: u64) -> i32 {
    todo!("port ocerz_host_low_readable")
}

/// Port of C `ocerz_mem_pin_host_low` (src/mem.c:1799).
pub fn mem_pin_host_low() {
    todo!("port ocerz_mem_pin_host_low")
}

/// Port of C `ocerz_mem_init_low_shadow` (src/mem.c:1852).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_mem_init_low_shadow() -> i32 {
    todo!("port ocerz_mem_init_low_shadow")
}

/// Port of C `ocerz_mem_register_range` (src/mem.c:1930).
pub fn mem_register_range(glo: u64, ghi: u64) -> i32 {
    todo!("port ocerz_mem_register_range")
}

/// Port of C `ocerz_guest_vm_region` (src/mem.c:1953).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_vm_region(addr: *mut u64, size: *mut u64, prot: *mut u32, max_prot: *mut u32) -> i32 {
    todo!("port ocerz_guest_vm_region")
}

/// Port of C `map_fixed_locked` (src/mem.c:2004).
fn map_fixed_locked(gaddr: u64, len: u64, prot: i32, zero_overlap: i32) -> i32 {
    todo!("port map_fixed_locked")
}

/// Port of C `ocerz_map_fixed` (src/mem.c:2019).
pub fn map_fixed(gaddr: u64, len: u64, prot: i32) -> i32 {
    todo!("port ocerz_map_fixed")
}

/// Port of C `map_shared_overlay` (src/mem.c:2028).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_shared_overlay(
    gaddr: u64,
    len: u64,
    prot: i32,
    fd: i32,
    off: u64,
    padded: i32,
    op: *const c_char,
) -> i32 {
    todo!("port map_shared_overlay")
}

/// Port of C `ocerz_map_shared_anon` (src/mem.c:2128).
pub fn map_shared_anon(gaddr: u64, len: u64, prot: i32) -> i32 {
    todo!("port ocerz_map_shared_anon")
}

/// Port of C `ocerz_map_shared_file` (src/mem.c:2133).
pub fn map_shared_file(gaddr: u64, len: u64, prot: i32, fd: i32, off: u64) -> i32 {
    todo!("port ocerz_map_shared_file")
}

/// Port of C `ocerz_map_shared_file_padded` (src/mem.c:2138).
pub fn map_shared_file_padded(gaddr: u64, len: u64, prot: i32, fd: i32, off: u64) -> i32 {
    todo!("port ocerz_map_shared_file_padded")
}

/// Port of C `ocerz_map_anywhere` (src/mem.c:2145).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_map_anywhere(len: u64, prot: i32) -> u64 {
    todo!("port ocerz_map_anywhere")
}

/// Port of C `ocerz_map_anywhere_aligned` (src/mem.c:2176).
pub fn map_anywhere_aligned(len: u64, prot: i32, align: u64) -> u64 {
    todo!("port ocerz_map_anywhere_aligned")
}

/// Port of C `ocerz_mem_prefork` (src/mem.c:2203).
pub fn mem_prefork() {
    todo!("port ocerz_mem_prefork")
}

/// Port of C `ocerz_mem_postfork` (src/mem.c:2208).
pub fn mem_postfork() {
    todo!("port ocerz_mem_postfork")
}

/// Port of C `ocerz_map_hint` (src/mem.c:2213).
pub fn map_hint(gaddr: u64, len: u64, prot: i32) -> i32 {
    todo!("port ocerz_map_hint")
}

/// Port of C `ocerz_map_claim_fixed` (src/mem.c:2240).
pub fn map_claim_fixed(gaddr: u64, len: u64, prot: i32) -> i32 {
    todo!("port ocerz_map_claim_fixed")
}

/// Port of C `ocerz_map_donate` (src/mem.c:2262).
pub fn map_donate(len: u64) -> u64 {
    todo!("port ocerz_map_donate")
}

/// Port of C `ocerz_map_claim_region` (src/mem.c:2296).
pub fn map_claim_region(gaddr: u64, len: u64, prot: i32) -> i32 {
    todo!("port ocerz_map_claim_region")
}

/// Port of C `protect_part` (src/mem.c:2315).
fn protect_part(lo: u64, hi: u64, prot: i32) -> i32 {
    todo!("port protect_part")
}

/// Port of C `ocerz_protect` (src/mem.c:2320).
pub fn protect(gaddr: u64, len: u64, prot: i32) -> i32 {
    todo!("port ocerz_protect")
}

/// Port of C `unmap_part` (src/mem.c:2363).
fn unmap_part(lo: u64, hi: u64, unused: i32) -> i32 {
    todo!("port unmap_part")
}

/// Port of C `ocerz_unmap` (src/mem.c:2369).
pub fn unmap(gaddr: u64, len: u64) -> i32 {
    todo!("port ocerz_unmap")
}

/// C `static unsigned long g_armstat_armed` (src/mem.c:2393).
static G_ARMSTAT_ARMED: AtomicU64 = AtomicU64::new(0);

/// C `static unsigned long g_armstat_faults` (src/mem.c:2393).
static G_ARMSTAT_FAULTS: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_mem_armed_any` (src/mem.c:2394).
pub fn mem_armed_any() -> i32 {
    todo!("port ocerz_mem_armed_any")
}

/// Port of C `armstat_dump` (src/mem.c:2395).
fn armstat_dump() {
    todo!("port armstat_dump")
}

/// Port of C `ocerz_mem_arm_exec` (src/mem.c:2400).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_mem_arm_exec(lo: u64, hi: u64) -> i32 {
    todo!("port ocerz_mem_arm_exec")
}

/// Port of C `ocerz_mem_disarm_range` (src/mem.c:2447).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn mem_disarm_range(lo: u64, hi: u64, pages: *mut u64, max: i32) -> i32 {
    todo!("port ocerz_mem_disarm_range")
}

/// C `static int disarm_ri` (src/mem.c:2471).
static DISARM_RI: AtomicI32 = AtomicI32::new(0);

/// C `static size_t disarm_pi` (src/mem.c:2472).
static DISARM_PI: AtomicUsize = AtomicUsize::new(0);

/// Port of C `ocerz_mem_disarm_all` (src/mem.c:2474).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn mem_disarm_all(pages: *mut u64, max: i32) -> i32 {
    todo!("port ocerz_mem_disarm_all")
}

/// Port of C `ocerz_mem_exec_write_fault` (src/mem.c:2507).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_mem_exec_write_fault(gaddr: u64) -> i32 {
    todo!("port ocerz_mem_exec_write_fault")
}

/// Port of C `ocerz_addr_committed` (src/mem.c:2533).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_addr_committed(gaddr: u64) -> i32 {
    todo!("port ocerz_addr_committed")
}

/// Port of C `ocerz_addr_prot` (src/mem.c:2543).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_addr_prot(gaddr: u64) -> i32 {
    todo!("port ocerz_addr_prot")
}

/// Port of C `ocerz_addr_mapped` (src/mem.c:2559).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_addr_mapped(gaddr: u64) -> i32 {
    todo!("port ocerz_addr_mapped")
}

/// Port of C `ocerz_mem_set_alloc_floor` (src/mem.c:2570).
pub fn mem_set_alloc_floor(floor: u64) {
    todo!("port ocerz_mem_set_alloc_floor")
}

/// Port of C `ocerz_mem_set_alloc_ceiling` (src/mem.c:2581).
pub fn mem_set_alloc_ceiling(ceiling: u64) -> i32 {
    todo!("port ocerz_mem_set_alloc_ceiling")
}

/// Port of C `ocerz_addr_readable` (src/mem.c:2591).
pub fn addr_readable(gaddr: u64) -> i32 {
    todo!("port ocerz_addr_readable")
}

/// Port of C `ocerz_mem_overlaps` (src/mem.c:2597).
pub fn mem_overlaps(gaddr: u64, len: u64) -> i32 {
    todo!("port ocerz_mem_overlaps")
}

/// Port of C `ocerz_host_region_prot` (src/mem.c:2609).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn host_region_prot(gaddr: u64, base: *mut u64, size: *mut u64) -> u32 {
    todo!("port ocerz_host_region_prot")
}
