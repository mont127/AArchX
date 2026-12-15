//! The on-disk translation cache's store.
//!
//! ocerz/tcache.h states the interface; what follows is how records are kept.
//!
//! ---- where ----
//! Records live in tc-<fingerprint> under $HOME/Library/Caches/ocerz, or under
//! OCERZ_TCACHE_DIR when that is set.  The fingerprint is a hash of everything
//! that changes what a translation looks like without changing the guest bytes
//! it came from: this ocerz binary's LC_UUID, the memory mode and the host
//! bases it maps the guest at, the machine model, and every OCERZ_ variable in
//! the environment apart from the few that only steer logging, the loader or
//! this cache, and the hardware TSO ones (src/cpu.c), whose memory model a
//! record's key carries already (src/jit.c, tc_key).  A different build or a
//! different knob therefore opens a different directory, and nothing inside one
//! directory needs a version check of its own.  Opening a store touches its directory.  Directories of other
//! fingerprints are removed once they have not been touched for a day, and the
//! least recently touched go sooner while they hold more than 2 GB together, so
//! rebuilding ocerz does not pile up stores; one touched within the last hour
//! is never removed, because a Wine session uses several fingerprints at once.
//!
//! ---- one index, many data files ----
//! The directory holds one index, shared by every process that uses it, and
//! one data file per process that has written anything, d-<n>.td.  The index
//! is a header and an open-addressed table of (key, location) slots that every
//! process maps shared and changes with atomic operations alone: a location
//! names a data file and an offset in it, and a key is claimed with a
//! compare-and-swap before its location is stored.  A process appends to its
//! own data file only, and publishes a record's location only after the record
//! is written, so a reader that finds a location finds the whole record behind
//! it; a record written again, because the guest bytes under it changed, gets
//! a new location in the same slot, and the newest one wins.  What one process
//! translates is therefore loaded, not translated again, by every process that
//! starts after it, in the same session as well as in the next one.
//!
//! A record is kept LZ4-compressed, which makes it about 1.65 times smaller for
//! 1.6 us when it is written and 0.3 us when it is read, and carries a checksum
//! of what is stored, checked on every load, so a record torn by a crash is
//! refused rather than run.  The index is created under a temporary name and
//! linked into place, so no process ever maps half an index.
//!
//! Nothing is ever taken out of a store, so it only fills.  Writing stops, and
//! a note is printed once, when the data files add up to OCERZ_TCACHE_MAX_MB
//! (4096 by default) or the table runs out of room; reading goes on.  Every
//! process holds a shared flock on the directory's users file for as long as it
//! lives, and one that finds nobody else there (an exclusive flock succeeds)
//! and the store full removes it and starts it again, so a full store costs one
//! cold start rather than every translation from then on.
//!
//! The disk comes first.  The cache never writes while its volume has less than
//! OCERZ_TCACHE_MIN_FREE_MB free (10240 by default), checked before every
//! append, and a process takes at most half of what was free above that floor
//! when it opened the store.  A lone process that finds the volume already
//! under the floor removes the store, and the prune then removes every other
//! store that is more than an hour old.  A tester's Mac with a few GB free
//! filled up under a Steam session, stopped being able to swap, and panicked
//! on the watchdog; with the floor the cache gives up its speed instead.
//!
//! ---- in a process ----
//! A record put is copied into a 256 KB buffer and nothing more, so storing
//! costs the translator almost nothing; a full buffer goes to a writer thread,
//! which compresses its records, appends them to the data file and publishes
//! them.  When the process exits, execs or leaves through the non-main-thread
//! exit path, the last buffer is handed over too and the writer is given up to
//! three seconds to finish; a process killed outright loses what was still
//! queued, never half a record, since nothing is published before it is
//! written.  A data file
//! is mapped when a location first points into it and mapped again, larger,
//! when a location points past what is mapped.  A forked child keeps its
//! parent's mappings but not its parent's data file: it drops the buffer and
//! opens a data file of its own on its first write.
//!
//! The index is 64 MB, and the volume allocates all of it when the file is
//! created, so a page of it that no process has touched since is read from the
//! disk the first time a probe lands on it: about 70 us a fault.  A store that
//! -aot (src/jit.c) has just filled with a program's own code is exactly that,
//! and the first launch's misses on shared-cache blocks made 1300 such faults,
//! 0.1 s of xbench_dyn's 0.14.  So the thread that prunes other stores first
//! asks whether a stretch of the index is in memory (mincore) and, when it is
//! not, has the kernel read the whole index ahead (MADV_WILLNEED), while the
//! translator goes on: that launch now takes 0.03 s, a cold python3 start went
//! from 0.40 s to 0.33, and a warm one, whose index is in memory, is unchanged.
//! OCERZ_NO_TCACHE_PREFETCH=1 leaves the index to fault.  ocerz_tcache_has
//! probes the index for a key without reading the record, and ocerz_tcache_room
//! says whether the store is still under half of its size limit, which is where
//! -aot stops.
//!
//! ---- profiles ----
//! -aot cannot know which shared-cache code a program runs: ruby's and tclsh's
//! interpreters are themselves cache images, and the static closure of either
//! is 342 images and 800k function starts.  A launch knows, though, so every
//! process remembers the shared-cache rips it loaded or kept (each with the
//! memory model it ran them under) in a set of its own, and adds the new ones
//! to the program's profile when it flushes, execs or exits.  A profile lives
//! in profiles/ beside the tc- directories, named for the main executable's
//! identity (src/dyld.c, ocerz_dyld_file_ident) and the shared cache's UUID,
//! so a rebuilt ocerz or a changed knob, which open a new store, keep it, and
//! an OS update starts a new one.  It is a file of 8-byte entries appended
//! under an exclusive flock, after reading what is already there so an entry
//! is written once; a torn tail is cut off by the next writer, and the file
//! stops growing at OCERZ_TC_PROF_MAX entries.  A second file, named for the
//! identity alone (.execs), lists the programs this one was seen to execute
//! (python3's xcrun shim runs python3.9, which runs Python.app; ruby runs
//! /bin/sh and uname), one path a line.  A third (.images) lists the disk
//! dylibs and bundles its launches loaded, statically or by dlopen (ruby's
//! Ruby.framework and the encoding and extension bundles it opens), so -aot
//! does those, and a fourth (.path) the executable's own path, so -aot-all can
//! find every program with a profile.  Both are noted in memory and written
//! with the rips.  A writer that finds all of its own entries already there
//! writes nothing, and keeping profiles costs a warm
//! launch nothing measurable (python3 0.187 s with and without, tclsh 0.109
//! and 0.108).  src/jit.c ("Ahead of time") says how -aot uses them.
//! OCERZ_NO_TCACHE_PROFILE=1 writes and reads none and, like the profiles
//! themselves, stays out of the fingerprint.
//!
//! ---- ahead of the translator ----
//! A warm tclsh start asks for 31.7k records, one at a time as each block is
//! first run, and every find probed a random slot of the 64 MB index (a page
//! fault, nearly every time, until the whole index has been touched), then
//! checked and decoded about a kilobyte of data, all on the guest's thread:
//! 18 ms of a 112 ms start.  A profile lists the shared-cache records the
//! program will ask for, in the order its first run asked for them (entries are
//! written in the order they were noted).  So when ocerz_tcache_profile_open
//! names the program, a warm thread reads the profile and does those finds
//! itself, through mappings of its own and at most TC_WARM_AHEAD records past
//! as many as the translator has asked for, and ocerz_tcache_find hands out a
//! record it has ready (the caller's until the next call, as the store's own
//! buffer is) or goes to the index as before.  Everything tc_load checks still
//! runs on every record; a record the thread read is the one the index held a
//! moment before the translator asked, as it would have been for a launch that
//! started a moment earlier.  tclsh's finds went from 17.8 ms to 4.5 (27.8k of
//! its records ready), python3's from 29.7 to 15.8 (15.6k of 41k: its image
//! records are not in a profile), at the price of 2-4 ms in tc_load, since a
//! record decoded on another core arrives cold.  Warm starts: tclsh 0.098 s
//! (0.112 without), python3 0.190 (0.204), ruby 0.203 (0.208), sqlite3 0.037
//! (0.041), with 12-20 ms more cpu.  A smaller window lost more than it saved
//! (64: finds back to 13 ms), a larger one kept records long enough to go cold
//! (4096: tc_load 1.5 ms slower than 1024).  OCERZ_NO_TCACHE_WARM=1 leaves every
//! find to the translator's thread; under verify there is no profile and so no
//! warm thread.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OCERZ_TC_OFF`.
pub const TC_OFF: u32 = 0;

/// C `OCERZ_TC_ROUNDTRIP`.
pub const TC_ROUNDTRIP: u32 = 1;

/// C `OCERZ_TC_ON`.
pub const TC_ON: u32 = 2;

/// C `OCERZ_TC_VERIFY`.
pub const TC_VERIFY: u32 = 3;

/// C `OCERZ_TC_KEY_M32`.
pub const TC_KEY_M32: u64 = 1u64 << 63u64;

/// C `OCERZ_TC_KEY_PLAIN`.
pub const TC_KEY_PLAIN: u64 = 1u64 << 62u64;

/// C `OCERZ_TC_KEY_IMAGE`.
pub const TC_KEY_IMAGE: u64 = 1u64 << 61u64;

/// C `OCERZ_TC_KEY_HWTSO`.
pub const TC_KEY_HWTSO: u64 = 1u64 << 60u64;

/// C `OCERZ_TC_REC_MAGIC`.
pub const TC_REC_MAGIC: u64 = 0x32524354u64;

/// C `OCERZ_TC_PROF_PLAIN`.
pub const TC_PROF_PLAIN: u64 = 1u64 << 62u64;

/// C `OCERZ_TC_PROF_ORDERED`.
pub const TC_PROF_ORDERED: u64 = 1u64 << 61u64;

/// C `OCERZ_TC_PROF_RIP`.
pub const TC_PROF_RIP: u64 = (1u64 << 48u64) - 1u64;

/// C `OCERZ_TC_PROF_MAX`.
pub const TC_PROF_MAX: u64 = 100000u64;

/// C `OcerzTcRecHead` (tcache.h:65).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcRecHead {
    pub magic: u32,
    pub size: u32,
    pub key: u64,
    pub sum: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(TcRecHead, magic) == 0);
    assert!(core::mem::offset_of!(TcRecHead, size) == 4);
    assert!(core::mem::offset_of!(TcRecHead, key) == 8);
    assert!(core::mem::offset_of!(TcRecHead, sum) == 16);
    assert!(core::mem::size_of::<TcRecHead>() == 24);
    assert!(core::mem::align_of::<TcRecHead>() == 8);
};

impl Default for TcRecHead {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TC_IDX_MAGIC` (src/tcache.c:171).
const TC_IDX_MAGIC: u64 = 0x32494354u64;

/// C `TC_DAT_MAGIC` (src/tcache.c:172).
const TC_DAT_MAGIC: u64 = 0x32444354u64;

/// C `TC_ZREC_MAGIC` (src/tcache.c:173).
const TC_ZREC_MAGIC: u64 = 0x315a4354u64;

/// C `TC_SLOTS` (src/tcache.c:174).
const TC_SLOTS: u64 = 1u64 << 22u64;

/// C `TC_PROBE` (src/tcache.c:175).
const TC_PROBE: u64 = 64u64;

/// C `TC_BUF_BYTES` (src/tcache.c:176).
const TC_BUF_BYTES: u64 = 256u64 << 10u64;

/// C `TC_OUT_BYTES` (src/tcache.c:177).
const TC_OUT_BYTES: u64 = 512u64 << 10u64;

/// C `TC_QMAX` (src/tcache.c:178).
const TC_QMAX: u64 = 4u64;

/// C `TC_REC_MAX` (src/tcache.c:179).
const TC_REC_MAX: u64 = 256u64 << 10u64;

/// C `TC_LOC_OFF_BITS` (src/tcache.c:180).
const TC_LOC_OFF_BITS: u64 = 40u64;

/// C `TcIdxHdr` (tcache.c:182).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcIdxHdr {
    pub magic: u32,
    pub version: u32,
    pub fp: u64,
    pub slots: u64,
    pub next_file: u64,
    pub bytes: u64,
    pub pad: [u64; 3],
}

const _: () = {
    assert!(core::mem::offset_of!(TcIdxHdr, magic) == 0);
    assert!(core::mem::offset_of!(TcIdxHdr, version) == 4);
    assert!(core::mem::offset_of!(TcIdxHdr, fp) == 8);
    assert!(core::mem::offset_of!(TcIdxHdr, slots) == 16);
    assert!(core::mem::offset_of!(TcIdxHdr, next_file) == 24);
    assert!(core::mem::offset_of!(TcIdxHdr, bytes) == 32);
    assert!(core::mem::offset_of!(TcIdxHdr, pad) == 40);
    assert!(core::mem::size_of::<TcIdxHdr>() == 64);
    assert!(core::mem::align_of::<TcIdxHdr>() == 8);
};

impl Default for TcIdxHdr {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TcSlot` (tcache.c:187).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcSlot {
    pub key: u64,
    pub loc: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(TcSlot, key) == 0);
    assert!(core::mem::offset_of!(TcSlot, loc) == 8);
    assert!(core::mem::size_of::<TcSlot>() == 16);
    assert!(core::mem::align_of::<TcSlot>() == 8);
};

impl Default for TcSlot {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TcDatHdr` (tcache.c:191).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcDatHdr {
    pub magic: u32,
    pub version: u32,
    pub fp: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(TcDatHdr, magic) == 0);
    assert!(core::mem::offset_of!(TcDatHdr, version) == 4);
    assert!(core::mem::offset_of!(TcDatHdr, fp) == 8);
    assert!(core::mem::size_of::<TcDatHdr>() == 16);
    assert!(core::mem::align_of::<TcDatHdr>() == 8);
};

impl Default for TcDatHdr {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TcFile` (tcache.c:196).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcFile {
    pub p: *const u8,
    pub len: usize,
    pub fd: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(TcFile, p) == 0);
    assert!(core::mem::offset_of!(TcFile, len) == 8);
    assert!(core::mem::offset_of!(TcFile, fd) == 16);
    assert!(core::mem::size_of::<TcFile>() == 24);
    assert!(core::mem::align_of::<TcFile>() == 8);
};

impl Default for TcFile {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `TcStored` (tcache.c:202).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcStored {
    pub magic: u32,
    pub size: u32,
    pub key: u64,
    pub sum: u64,
    pub raw: u32,
    pub zlen: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(TcStored, magic) == 0);
    assert!(core::mem::offset_of!(TcStored, size) == 4);
    assert!(core::mem::offset_of!(TcStored, key) == 8);
    assert!(core::mem::offset_of!(TcStored, sum) == 16);
    assert!(core::mem::offset_of!(TcStored, raw) == 24);
    assert!(core::mem::offset_of!(TcStored, zlen) == 28);
    assert!(core::mem::size_of::<TcStored>() == 32);
    assert!(core::mem::align_of::<TcStored>() == 8);
};

impl Default for TcStored {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/tcache.c:208
/// C `static pthread_mutex_t g_lock` (src/tcache.c:208).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/tcache.c:209
/// C `static int g_mode` (src/tcache.c:209).
static G_MODE: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_fp` (src/tcache.c:210).
static G_FP: AtomicU64 = AtomicU64::new(0);

/// C `static char[1024] g_dir` (src/tcache.c:211).
static G_DIR: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_opened` (src/tcache.c:212).
static G_OPENED: AtomicI32 = AtomicI32::new(0);

/// C `static TcIdxHdr * g_hdr` (src/tcache.c:213).
static G_HDR: core::sync::atomic::AtomicPtr<TcIdxHdr> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static TcSlot * g_slot` (src/tcache.c:214).
static G_SLOT: core::sync::atomic::AtomicPtr<TcSlot> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t g_mask` (src/tcache.c:215).
static G_MASK: AtomicU64 = AtomicU64::new(0);

/// C `static TcFile * g_file` (src/tcache.c:216).
static G_FILE: core::sync::atomic::AtomicPtr<TcFile> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t g_nfile` (src/tcache.c:217).
static G_NFILE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_cap_bytes` (src/tcache.c:218).
static G_CAP_BYTES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_floor_bytes` (src/tcache.c:218).
static G_FLOOR_BYTES: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_room_end` (src/tcache.c:218).
static G_ROOM_END: AtomicU64 = AtomicU64::new(0);

/// C `static int g_full` (src/tcache.c:219).
static G_FULL: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_dno` (src/tcache.c:220).
static G_DNO: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/tcache.c:221
/// C `static int g_dfd` (src/tcache.c:221).
static G_DFD: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_doff` (src/tcache.c:222).
static G_DOFF: AtomicU64 = AtomicU64::new(0);

/// C `static uint8_t * g_buf` (src/tcache.c:223).
static G_BUF: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_buf_n` (src/tcache.c:224).
static G_BUF_N: AtomicUsize = AtomicUsize::new(0);

// TODO(port): initializer at src/tcache.c:225
/// C `static int g_log` (src/tcache.c:225).
static G_LOG: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/tcache.c:226
/// C `static int g_ufd` (src/tcache.c:226).
static G_UFD: AtomicI32 = AtomicI32::new(0);

/// C `static uint8_t * g_zbuf` (src/tcache.c:227).
static G_ZBUF: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint8_t * g_obuf` (src/tcache.c:227).
static G_OBUF: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint8_t * g_rbuf` (src/tcache.c:227).
static G_RBUF: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint8_t * g_zscratch` (src/tcache.c:227).
static G_ZSCRATCH: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint8_t * g_dscratch` (src/tcache.c:227).
static G_DSCRATCH: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

// TODO(port): initializer at src/tcache.c:228
/// C `static pthread_mutex_t g_qlock` (src/tcache.c:228).
static G_QLOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/tcache.c:229
/// C `static pthread_cond_t g_qwork` (src/tcache.c:229).
static G_QWORK: crate::util::RacyCell<libc::pthread_cond_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_cond_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/tcache.c:230
/// C `static pthread_cond_t g_qdone` (src/tcache.c:230).
static G_QDONE: crate::util::RacyCell<libc::pthread_cond_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_cond_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `struct (unnamed at /Users/maitr/AArchX/src/tcache.c:231:8)` (tcache.c:231).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GqT {
    pub p: *mut u8,
    pub n: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(GqT, p) == 0);
    assert!(core::mem::offset_of!(GqT, n) == 8);
    assert!(core::mem::size_of::<GqT>() == 16);
    assert!(core::mem::align_of::<GqT>() == 8);
};

impl Default for GqT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/tcache.c:231:8)[4] g_q` (src/tcache.c:231).
static G_Q: crate::util::RacyCell<[GqT; 4]> =
    // SAFETY: all-zero bytes are a valid `[GqT; 4]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_qn` (src/tcache.c:232).
static G_QN: AtomicI32 = AtomicI32::new(0);

/// C `static int g_busy` (src/tcache.c:232).
static G_BUSY: AtomicI32 = AtomicI32::new(0);

/// C `static int g_writer` (src/tcache.c:232).
static G_WRITER: AtomicI32 = AtomicI32::new(0);

/// C `static int g_nspare` (src/tcache.c:232).
static G_NSPARE: AtomicI32 = AtomicI32::new(0);

/// C `static uint8_t *[4] g_spare` (src/tcache.c:233).
static G_SPARE: crate::util::RacyCell<[*mut u8; 4]> =
    // SAFETY: all-zero bytes are a valid `[*mut u8; 4]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_t g_writer_tid` (src/tcache.c:234).
static G_WRITER_TID: crate::util::RacyCell<libc::pthread_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_tcache_mode` (src/tcache.c:236).
pub fn tcache_mode() -> i32 {
    todo!("port ocerz_tcache_mode")
}

/// Port of C `fnv` (src/tcache.c:252).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fnv(h: u64, p: *const c_void, n: usize) -> u64 {
    todo!("port fnv")
}

/// Port of C `mix` (src/tcache.c:262).
fn mix(h: u64, w: u64) -> u64 {
    todo!("port mix")
}

/// Port of C `stored_sum` (src/tcache.c:276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn stored_sum(z: *const TcStored) -> u64 {
    todo!("port stored_sum")
}

/// Port of C `env_ignored` (src/tcache.c:298).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn env_ignored(kv: *const c_char) -> i32 {
    todo!("port env_ignored")
}

/// Port of C `cmp_str` (src/tcache.c:317).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cmp_str(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_str")
}

/// Port of C `fingerprint` (src/tcache.c:322).
fn fingerprint() -> u64 {
    todo!("port fingerprint")
}

/// Port of C `mkdirs` (src/tcache.c:360).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mkdirs(path: *const c_char) -> i32 {
    todo!("port mkdirs")
}

/// Port of C `free_bytes` (src/tcache.c:374).
fn free_bytes() -> u64 {
    todo!("port free_bytes")
}

/// Port of C `remove_dir_at` (src/tcache.c:381).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn remove_dir_at(dir: *const c_char, depth: i32) {
    todo!("port remove_dir_at")
}

/// Port of C `remove_dir` (src/tcache.c:399).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn remove_dir(dir: *const c_char) {
    todo!("port remove_dir")
}

/// Port of C `dir_bytes_at` (src/tcache.c:404).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dir_bytes_at(dir: *const c_char, depth: i32) -> u64 {
    todo!("port dir_bytes_at")
}

/// Port of C `dir_bytes` (src/tcache.c:427).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dir_bytes(dir: *const c_char) -> u64 {
    todo!("port dir_bytes")
}

/// Port of C `prune_other_dirs` (src/tcache.c:432).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn prune_other_dirs(arg: *mut c_void) -> *mut c_void {
    todo!("port prune_other_dirs")
}

/// Port of C `slot_hash` (src/tcache.c:492).
fn slot_hash(key: u64) -> u64 {
    todo!("port slot_hash")
}

/// Port of C `open_index` (src/tcache.c:500).
fn open_index() -> i32 {
    todo!("port open_index")
}

/// Port of C `reset_store` (src/tcache.c:547).
fn reset_store() {
    todo!("port reset_store")
}

/// Port of C `claim_store` (src/tcache.c:563).
fn claim_store() -> i32 {
    todo!("port claim_store")
}

/// Port of C `store_dir_name` (src/tcache.c:592).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn store_dir_name(out: *mut c_char, n: usize, fp: u64) -> i32 {
    todo!("port store_dir_name")
}

/// Port of C `ocerz_tcache_store_path` (src/tcache.c:607).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_store_path(out: *mut c_char, n: usize) -> i32 {
    todo!("port ocerz_tcache_store_path")
}

/// Port of C `ocerz_tcache_native` (src/tcache.c:615).
pub fn tcache_native() -> i32 {
    todo!("port ocerz_tcache_native")
}

/// Port of C `ocerz_tcache_side_dir` (src/tcache.c:628).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_side_dir(sub: *const c_char, make: i32, out: *mut c_char, n: usize) -> i32 {
    todo!("port ocerz_tcache_side_dir")
}

/// Port of C `open_store` (src/tcache.c:649).
fn open_store() -> i32 {
    todo!("port open_store")
}

/// Port of C `file_at` (src/tcache.c:692).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn file_at(no: u64, off: u64, need: u64) -> *const u8 {
    todo!("port file_at")
}

/// Port of C `ocerz_tcache_dir` (src/tcache.c:738).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_dir(for_write: i32) -> *const c_char {
    todo!("port ocerz_tcache_dir")
}

/// Port of C `ocerz_tcache_has` (src/tcache.c:749).
pub fn tcache_has(key: u64) -> i32 {
    todo!("port ocerz_tcache_has")
}

/// Port of C `ocerz_tcache_room` (src/tcache.c:767).
pub fn tcache_room() -> i32 {
    todo!("port ocerz_tcache_room")
}

/// Port of C `slot_loc` (src/tcache.c:778).
fn slot_loc(key: u64) -> u64 {
    todo!("port slot_loc")
}

/// Port of C `stored_head_ok` (src/tcache.c:791).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn stored_head_ok(z: *const TcStored, key: u64) -> i32 {
    todo!("port stored_head_ok")
}

/// Port of C `unpack` (src/tcache.c:798).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn unpack(z: *const TcStored, r: *mut TcRecHead, scratch: *mut u8) -> i32 {
    todo!("port unpack")
}

/// C `TC_WARM_AHEAD` (src/tcache.c:815).
const TC_WARM_AHEAD: u64 = 1024u64;

/// C `TcWarm` (tcache.c:817).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcWarm {
    pub key: u64,
    pub st: usize,
    pub prep: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(TcWarm, key) == 0);
    assert!(core::mem::offset_of!(TcWarm, st) == 8);
    assert!(core::mem::offset_of!(TcWarm, prep) == 16);
    assert!(core::mem::size_of::<TcWarm>() == 24);
    assert!(core::mem::align_of::<TcWarm>() == 8);
};

impl Default for TcWarm {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static TcWarm * g_warm` (src/tcache.c:823).
static G_WARM: core::sync::atomic::AtomicPtr<TcWarm> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t * g_whash` (src/tcache.c:824).
static G_WHASH: core::sync::atomic::AtomicPtr<u32> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_nwarm` (src/tcache.c:825).
static G_NWARM: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_wmask` (src/tcache.c:825).
static G_WMASK: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_warm_at` (src/tcache.c:825).
static G_WARM_AT: AtomicUsize = AtomicUsize::new(0);

/// C `static int g_warm_on` (src/tcache.c:826).
static G_WARM_ON: AtomicI32 = AtomicI32::new(0);

/// C `static OcerzTcRecHead * g_warm_last` (src/tcache.c:827).
static G_WARM_LAST: core::sync::atomic::AtomicPtr<TcRecHead> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_pord_start` (src/tcache.c:828).
static G_PORD_START: AtomicI32 = AtomicI32::new(0);

/// C `static size_t g_pentries` (src/tcache.c:829).
static G_PENTRIES: AtomicUsize = AtomicUsize::new(0);

// TODO(port): initializer at src/tcache.c:830
/// C `static size_t g_warm_last_i` (src/tcache.c:830).
static G_WARM_LAST_I: AtomicUsize = AtomicUsize::new(0);

/// C `static void * g_warm_last_prep` (src/tcache.c:831).
static G_WARM_LAST_PREP: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static void *(*)(const OcerzTcRecHead *, uint64_t) g_prep_fn` (src/tcache.c:832).
static G_PREP_FN: crate::util::RacyCell<Option<unsafe extern "C" fn(*const TcRecHead, u64) -> *mut c_void>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*const TcRecHead, u64) -> *mut c_void>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void (*)(void *) g_prep_drop` (src/tcache.c:833).
static G_PREP_DROP: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void)>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void)>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_tcache_set_prep` (src/tcache.c:841).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_set_prep(
    prep: Option<unsafe extern "C" fn(*const TcRecHead, u64) -> *mut c_void>,
    drop: Option<unsafe extern "C" fn(*mut c_void)>,
) {
    todo!("port ocerz_tcache_set_prep")
}

/// Port of C `warm_drop` (src/tcache.c:847).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn warm_drop(v: usize, prep: *mut c_void) {
    todo!("port warm_drop")
}

/// Port of C `ocerz_tcache_take_prep` (src/tcache.c:857).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_take_prep() -> *mut c_void {
    todo!("port ocerz_tcache_take_prep")
}

/// Port of C `warm_take` (src/tcache.c:864).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn warm_take(key: u64) -> *const TcRecHead {
    todo!("port warm_take")
}

/// Port of C `ocerz_tcache_warm_has` (src/tcache.c:883).
pub fn tcache_warm_has(key: u64) -> i32 {
    todo!("port ocerz_tcache_warm_has")
}

/// Port of C `ocerz_tcache_found_warm` (src/tcache.c:893).
pub fn tcache_found_warm() -> i32 {
    todo!("port ocerz_tcache_found_warm")
}

/// Port of C `ocerz_tcache_warm_next` (src/tcache.c:903).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_warm_next(key: *mut u64, prep: *mut *mut c_void) -> *mut TcRecHead {
    todo!("port ocerz_tcache_warm_next")
}

/// Port of C `ocerz_tcache_warm_at` (src/tcache.c:934).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_warm_at(
    i: *mut usize,
    take: i32,
    rec: *mut *mut TcRecHead,
    key: *mut u64,
    prep: *mut *mut c_void,
) -> i32 {
    todo!("port ocerz_tcache_warm_at")
}

/// Port of C `ocerz_tcache_warm_take_at` (src/tcache.c:968).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_warm_take_at(i: usize, rec: *mut *mut TcRecHead, key: *mut u64, prep: *mut *mut c_void) -> i32 {
    todo!("port ocerz_tcache_warm_take_at")
}

/// Port of C `ocerz_tcache_warm_untake` (src/tcache.c:987).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_warm_untake(i: usize, rec: *mut TcRecHead) {
    todo!("port ocerz_tcache_warm_untake")
}

/// Port of C `ocerz_tcache_find` (src/tcache.c:999).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_find(key: u64) -> *const TcRecHead {
    todo!("port ocerz_tcache_find")
}

/// Port of C `warm_at` (src/tcache.c:1027).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn warm_at(mp: *mut *mut TcFile, nm: *mut u64, no: u64, off: u64) -> *const TcStored {
    todo!("port warm_at")
}

/// C `static int g_warm_keys` (src/tcache.c:1062).
static G_WARM_KEYS: AtomicI32 = AtomicI32::new(0);

/// Port of C `profile_keys_name` (src/tcache.c:1065).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_keys_name(out: *mut c_char, n: usize, rips: *const c_char) {
    todo!("port profile_keys_name")
}

/// Port of C `profile_lazy_name` (src/tcache.c:1077).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_lazy_name(out: *mut c_char, n: usize, rips: *const c_char) {
    todo!("port profile_lazy_name")
}

/// Port of C `warm_build` (src/tcache.c:1088).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn warm_build(path: *const c_char) -> usize {
    todo!("port warm_build")
}

/// Port of C `warm_main` (src/tcache.c:1137).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn warm_main(arg: *mut c_void) -> *mut c_void {
    todo!("port warm_main")
}

/// Port of C `publish` (src/tcache.c:1198).
fn publish(key: u64, loc: u64) {
    todo!("port publish")
}

/// Port of C `open_data` (src/tcache.c:1223).
fn open_data() -> i32 {
    todo!("port open_data")
}

/// Port of C `write_stored` (src/tcache.c:1250).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn write_stored(p: *const u8, n: usize) {
    todo!("port write_stored")
}

/// Port of C `store_buffer` (src/tcache.c:1290).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn store_buffer(raw_buf: *const u8, n: usize) {
    todo!("port store_buffer")
}

/// Port of C `writer_main` (src/tcache.c:1323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn writer_main(arg: *mut c_void) -> *mut c_void {
    todo!("port writer_main")
}

/// Port of C `take_buffer` (src/tcache.c:1348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn take_buffer() -> *mut u8 {
    todo!("port take_buffer")
}

/// Port of C `hand_off_locked` (src/tcache.c:1358).
fn hand_off_locked() {
    todo!("port hand_off_locked")
}

/// Port of C `profile_off` (src/tcache.c:1387).
fn profile_off() -> i32 {
    todo!("port profile_off")
}

/// Port of C `profile_path` (src/tcache.c:1395).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_path(out: *mut c_char, n: usize, leaf: *const c_char) -> i32 {
    todo!("port profile_path")
}

/// Port of C `profile_rips_name` (src/tcache.c:1408).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_rips_name(out: *mut c_char, n: usize, ident: u64, uuid: *const u8) {
    todo!("port profile_rips_name")
}

/// Port of C `profile_ord_name` (src/tcache.c:1420).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_ord_name(out: *mut c_char, n: usize, rips: *const c_char) {
    todo!("port profile_ord_name")
}

/// Port of C `profile_execs_name` (src/tcache.c:1431).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_execs_name(out: *mut c_char, n: usize, ident: u64) {
    todo!("port profile_execs_name")
}

/// Port of C `profile_images_name` (src/tcache.c:1439).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_images_name(out: *mut c_char, n: usize, ident: u64) {
    todo!("port profile_images_name")
}

/// C `PROF_LINES_MAX` (src/tcache.c:1447).
const PROF_LINES_MAX: u64 = 256u64 << 10u64;

/// Port of C `profile_lines_add` (src/tcache.c:1450).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_lines_add(name: *const c_char, paths: *const *mut c_char, n: usize) {
    todo!("port profile_lines_add")
}

/// Port of C `profile_lines_read` (src/tcache.c:1488).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_lines_read(name: *const c_char) -> *mut c_char {
    todo!("port profile_lines_read")
}

// TODO(port): initializer at src/tcache.c:1503
/// C `static os_unfair_lock g_plock` (src/tcache.c:1503).
static G_PLOCK: crate::util::RacyCell<libc::os_unfair_lock_s> =
    // SAFETY: all-zero bytes are a valid `libc::os_unfair_lock_s`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t * g_pset` (src/tcache.c:1504).
static G_PSET: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t * g_pord` (src/tcache.c:1504).
static G_PORD: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_pcap` (src/tcache.c:1505).
static G_PCAP: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_pn` (src/tcache.c:1505).
static G_PN: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_pwritten` (src/tcache.c:1505).
static G_PWRITTEN: AtomicUsize = AtomicUsize::new(0);

/// C `static uint64_t * g_kset` (src/tcache.c:1506).
static G_KSET: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t * g_kord` (src/tcache.c:1506).
static G_KORD: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_kcap` (src/tcache.c:1507).
static G_KCAP: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_kn` (src/tcache.c:1507).
static G_KN: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_kwritten` (src/tcache.c:1507).
static G_KWRITTEN: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_lwritten` (src/tcache.c:1508).
static G_LWRITTEN: AtomicUsize = AtomicUsize::new(0);

/// C `static uint64_t g_pident` (src/tcache.c:1509).
static G_PIDENT: AtomicU64 = AtomicU64::new(0);

/// C `static char[1200] g_prips` (src/tcache.c:1510).
static G_PRIPS: crate::util::RacyCell<[c_char; 1200]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1200]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static char ** g_pimg` (src/tcache.c:1511).
static G_PIMG: core::sync::atomic::AtomicPtr<*mut c_char> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_pimg_n` (src/tcache.c:1512).
static G_PIMG_N: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_pimg_cap` (src/tcache.c:1512).
static G_PIMG_CAP: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_pimg_written` (src/tcache.c:1512).
static G_PIMG_WRITTEN: AtomicUsize = AtomicUsize::new(0);

/// C `static char[1024] g_ppath` (src/tcache.c:1513).
static G_PPATH: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t * g_plazy` (src/tcache.c:1514).
static G_PLAZY: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_nplazy` (src/tcache.c:1515).
static G_NPLAZY: AtomicUsize = AtomicUsize::new(0);

/// Port of C `cmp_u64` (src/tcache.c:1516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cmp_u64(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_u64")
}

/// C `static int g_pord_done` (src/tcache.c:1521).
static G_PORD_DONE: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/tcache.c:1522
/// C `static int64_t g_pord_ms` (src/tcache.c:1522).
static G_PORD_MS: AtomicI64 = AtomicI64::new(0);

/// C `static uint64_t g_popen_ns` (src/tcache.c:1523).
static G_POPEN_NS: AtomicU64 = AtomicU64::new(0);

/// C `static pid_t g_popen_pid` (src/tcache.c:1524).
static G_POPEN_PID: AtomicI32 = AtomicI32::new(0);

/// Port of C `pset_add` (src/tcache.c:1526).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pset_add(set: *mut *mut u64, cap: *mut usize, n: *mut usize, v: u64) -> i32 {
    todo!("port pset_add")
}

/// Port of C `pset_slot` (src/tcache.c:1553).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pset_slot(set: *const u64, cap: usize, v: u64) -> i64 {
    todo!("port pset_slot")
}

/// C `ORD_EARLY_MS` (src/tcache.c:1572).
const ORD_EARLY_MS: u64 = 100u64;

/// Port of C `profile_ord_decide` (src/tcache.c:1574).
fn profile_ord_decide() {
    todo!("port profile_ord_decide")
}

/// Port of C `profile_merge` (src/tcache.c:1597).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn profile_merge(path: *const c_char, ord: *const u64, n: usize, set: *const u64, cap: usize) {
    todo!("port profile_merge")
}

/// Port of C `profile_write` (src/tcache.c:1640).
fn profile_write() {
    todo!("port profile_write")
}

/// Port of C `profile_atexit` (src/tcache.c:1704).
fn profile_atexit() {
    todo!("port profile_atexit")
}

/// Port of C `ocerz_tcache_profile_open` (src/tcache.c:1709).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_profile_open(ident: u64, cache_uuid: *const u8, path: *const c_char) {
    todo!("port ocerz_tcache_profile_open")
}

/// Port of C `ocerz_tcache_profile_lazy` (src/tcache.c:1750).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_profile_lazy(n: *mut usize) -> *mut u64 {
    todo!("port ocerz_tcache_profile_lazy")
}

/// Port of C `ocerz_tcache_profile_entries` (src/tcache.c:1786).
pub fn tcache_profile_entries() -> usize {
    todo!("port ocerz_tcache_profile_entries")
}

/// Port of C `ocerz_tcache_profile_ordered` (src/tcache.c:1791).
pub fn tcache_profile_ordered() -> i32 {
    todo!("port ocerz_tcache_profile_ordered")
}

/// Port of C `ocerz_tcache_note_ordered` (src/tcache.c:1796).
pub fn tcache_note_ordered() {
    todo!("port ocerz_tcache_note_ordered")
}

/// Port of C `ocerz_tcache_profile_note_key` (src/tcache.c:1802).
pub fn tcache_profile_note_key(key: u64) {
    todo!("port ocerz_tcache_profile_note_key")
}

/// Port of C `ocerz_tcache_warm_keys` (src/tcache.c:1814).
pub fn tcache_warm_keys() -> i32 {
    todo!("port ocerz_tcache_warm_keys")
}

/// Port of C `ocerz_tcache_profile_note` (src/tcache.c:1819).
pub fn tcache_profile_note(v: u64) {
    todo!("port ocerz_tcache_profile_note")
}

/// Port of C `ocerz_tcache_profile_image` (src/tcache.c:1831).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_profile_image(path: *const c_char) {
    todo!("port ocerz_tcache_profile_image")
}

/// C `ProfProg` (tcache.c:1855).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ProfProg {
    pub ident: u64,
    pub mtime: i64,
    pub path: *mut c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(ProfProg, ident) == 0);
    assert!(core::mem::offset_of!(ProfProg, mtime) == 8);
    assert!(core::mem::offset_of!(ProfProg, path) == 16);
    assert!(core::mem::size_of::<ProfProg>() == 24);
    assert!(core::mem::align_of::<ProfProg>() == 8);
};

impl Default for ProfProg {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `prof_prog_cmp` (src/tcache.c:1857).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn prof_prog_cmp(pa: *const c_void, pb: *const c_void) -> i32 {
    todo!("port prof_prog_cmp")
}

/// Port of C `ocerz_tcache_profile_programs` (src/tcache.c:1863).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_profile_programs() -> *mut c_char {
    todo!("port ocerz_tcache_profile_programs")
}

/// Port of C `ocerz_tcache_profile_images` (src/tcache.c:1907).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_profile_images(ident: u64) -> *mut c_char {
    todo!("port ocerz_tcache_profile_images")
}

/// Port of C `ocerz_tcache_profile_exec` (src/tcache.c:1916).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_profile_exec(path: *const c_char) {
    todo!("port ocerz_tcache_profile_exec")
}

/// Port of C `ocerz_tcache_profile_read` (src/tcache.c:1952).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_profile_read(ident: u64, cache_uuid: *const u8, out: *mut *mut u64) -> usize {
    todo!("port ocerz_tcache_profile_read")
}

/// Port of C `ocerz_tcache_profile_execs` (src/tcache.c:1984).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_profile_execs(ident: u64) -> *mut c_char {
    todo!("port ocerz_tcache_profile_execs")
}

/// Port of C `flush_atexit` (src/tcache.c:2003).
fn flush_atexit() {
    todo!("port flush_atexit")
}

/// Port of C `ocerz_tcache_put` (src/tcache.c:2008).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tcache_put(rec: *const TcRecHead) {
    todo!("port ocerz_tcache_put")
}

/// Port of C `ocerz_tcache_flush` (src/tcache.c:2041).
pub fn tcache_flush() {
    todo!("port ocerz_tcache_flush")
}

/// Port of C `ocerz_tcache_child` (src/tcache.c:2059).
pub fn tcache_child() {
    todo!("port ocerz_tcache_child")
}
