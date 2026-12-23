//! The on-disk translation cache's store.
//!
//! ocerz/tcache.h states the interface; what follows is how records are kept.
//!
//! ---- where ----
//! Records live in `tc-<fingerprint>` under $HOME/Library/Caches/ocerz, or under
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
//! one data file per process that has written anything, `d-<n>.td`.  The index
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
pub const TC_REC_MAGIC: u32 = 0x3252_4354;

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

/// C `static pthread_mutex_t g_lock` (src/tcache.c:208).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static int g_mode` (src/tcache.c:209).
static G_MODE: AtomicI32 = AtomicI32::new(-1);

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

/// C `static int g_dfd` (src/tcache.c:221).
static G_DFD: AtomicI32 = AtomicI32::new(-1);

/// C `static uint64_t g_doff` (src/tcache.c:222).
static G_DOFF: AtomicU64 = AtomicU64::new(0);

/// C `static uint8_t * g_buf` (src/tcache.c:223).
static G_BUF: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_buf_n` (src/tcache.c:224).
static G_BUF_N: AtomicUsize = AtomicUsize::new(0);

/// C `static int g_log` (src/tcache.c:225).
static G_LOG: AtomicI32 = AtomicI32::new(-1);

/// C `static int g_ufd` (src/tcache.c:226).
static G_UFD: AtomicI32 = AtomicI32::new(-1);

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

/// C `static pthread_mutex_t g_qlock` (src/tcache.c:228).
static G_QLOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static pthread_cond_t g_qwork` (src/tcache.c:229).
static G_QWORK: crate::util::RacyCell<libc::pthread_cond_t> =
    crate::util::RacyCell::new(libc::PTHREAD_COND_INITIALIZER);

/// C `static pthread_cond_t g_qdone` (src/tcache.c:230).
static G_QDONE: crate::util::RacyCell<libc::pthread_cond_t> =
    crate::util::RacyCell::new(libc::PTHREAD_COND_INITIALIZER);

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

/// Port of C `ocerz_tcache_mode` (src/tcache.c:236): OCERZ_TCACHE: on (default), 0/off, verify or roundtrip.
pub fn tcache_mode() -> i32 {
    let m = G_MODE.load(Relaxed);
    if m >= 0 {
        return m;
    }
    let m = match getenv(c"OCERZ_TCACHE").map(|e| e.to_bytes()) {
        Some(b"0" | b"off") => TC_OFF,
        Some(b"verify") => TC_VERIFY,
        Some(b"roundtrip") => TC_ROUNDTRIP,
        _ => TC_ON,
    } as i32;
    G_MODE.store(m, Relaxed);
    m
}

/// Port of C `fnv` (src/tcache.c:252).
///
/// # Safety
///
/// `p` readable for `n` bytes.
unsafe fn fnv(h: u64, p: *const c_void, n: usize) -> u64 {
    // SAFETY: per the contract.
    let b = unsafe { core::slice::from_raw_parts(p.cast::<u8>(), n) };
    b.iter()
        .fold(h, |h, &c| (h ^ u64::from(c)).wrapping_mul(0x100_0000_01b3))
}

/// Port of C `mix` (src/tcache.c:262).
fn mix(h: u64, w: u64) -> u64 {
    let h = (h ^ w).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^ (h >> 29)
}

/// Port of C `stored_sum` (src/tcache.c:276): every record loaded is summed before it is trusted, with CRC32C
/// in three lanes so the instructions overlap; it only has to catch a torn or damaged record.
///
/// # Safety
///
/// `z` a stored record of `z.size` readable bytes.
unsafe fn stored_sum(z: *const TcStored) -> u64 {
    use core::arch::aarch64::__crc32cd;
    // SAFETY: per the contract; CRC32 is part of every arm64 Mac's base architecture.
    unsafe {
        let mut p = z.add(1).cast::<u8>();
        let mut n = (*z).size as usize - size_of::<TcStored>();
        let (mut c0, mut c1, mut c2) = (0x4528_21e6u32, 0x38d0_1377u32, 0xbe54_66cfu32);
        while n >= 24 {
            c0 = __crc32cd(c0, p.cast::<u64>().read_unaligned());
            c1 = __crc32cd(c1, p.add(8).cast::<u64>().read_unaligned());
            c2 = __crc32cd(c2, p.add(16).cast::<u64>().read_unaligned());
            p = p.add(24);
            n -= 24;
        }
        while n >= 8 {
            c0 = __crc32cd(c0, p.cast::<u64>().read_unaligned());
            p = p.add(8);
            n -= 8;
        }
        let h = mix(
            mix(0x4528_21e6_38d0_1377, (*z).key),
            (u64::from((*z).raw) << 32) | u64::from((*z).zlen),
        );
        mix(mix(h, (u64::from(c0) << 32) | u64::from(c1)), u64::from(c2))
    }
}

/// Port of C `env_ignored` (src/tcache.c:298).
///
/// # Safety
///
/// `kv` a C string.
unsafe fn env_ignored(kv: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let b = unsafe { core::ffi::CStr::from_ptr(kv) }.to_bytes();
    i32::from(ENV_SKIP.iter().any(|s| b.starts_with(s)))
}

/// Port of C `cmp_str` (src/tcache.c:317).
///
/// # Safety
///
/// Both point at C string pointers.
unsafe fn cmp_str(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    unsafe { libc::strcmp(*a.cast::<*const c_char>(), *b.cast::<*const c_char>()) }
}

/// Port of C `fingerprint` (src/tcache.c:322): this binary's LC_UUID, the memory mode and host bases, the
/// machine model and every OCERZ_ variable that changes a translation.
fn fingerprint() -> u64 {
    unsafe extern "C" {
        fn _dyld_get_image_header(index: u32) -> *const c_void;
    }
    const LC_UUID: u32 = 0x1b;
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    // SAFETY: the main image's header and load commands are mapped for the process; environ is the process's.
    unsafe {
        h = fnv(h, c"ocerz-tc-2".as_ptr().cast(), 10);
        let mh = _dyld_get_image_header(0).cast::<u8>();
        if !mh.is_null() {
            let ncmds = mh.add(16).cast::<u32>().read_unaligned();
            let mut lc = mh.add(32);
            for _ in 0..ncmds {
                let cmd = lc.cast::<u32>().read_unaligned();
                if cmd == LC_UUID {
                    h = fnv(h, lc.add(8).cast(), 16);
                }
                lc = lc.add(lc.add(4).cast::<u32>().read_unaligned() as usize);
            }
        }
        let v: [u64; 4] = [
            crate::globals::MODE.load(Relaxed) as i64 as u64,
            crate::mem::LOW_BASE.load(Relaxed),
            crate::mem::TOP_BASE.load(Relaxed),
            crate::mem::GUEST_BASE.load(Relaxed),
        ];
        h = fnv(h, v.as_ptr().cast(), 32);
        let mut model = [0u8; 128];
        let mut ml = model.len() - 1;
        if libc::sysctlbyname(
            c"hw.model".as_ptr(),
            model.as_mut_ptr().cast(),
            &raw mut ml,
            core::ptr::null_mut(),
            0,
        ) == 0
        {
            let n = model.iter().position(|&c| c == 0).unwrap_or(model.len());
            h = fnv(h, model.as_ptr().cast(), n);
        }
        let mut kv: Vec<&[u8]> = Vec::new();
        let mut e = environ;
        while !e.is_null() && !(*e).is_null() {
            let s = core::ffi::CStr::from_ptr(*e).to_bytes_with_nul();
            if s.starts_with(b"OCERZ_") && env_ignored(*e) == 0 {
                kv.push(s);
            }
            e = e.add(1);
        }
        kv.sort_unstable();
        for s in kv {
            h = fnv(h, s.as_ptr().cast(), s.len());
        }
    }
    h
}

/// Port of C `mkdirs` (src/tcache.c:360).
///
/// # Safety
///
/// `path` a C string.
unsafe fn mkdirs(path: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let p = unsafe { core::ffi::CStr::from_ptr(path) }.to_bytes();
    let p = &p[..p.len().min(1023)];
    for i in 1..p.len() {
        if p[i] == b'/' {
            let d = to_cstring(&p[..i]);
            // SAFETY: mkdir(2) of a NUL-terminated path.
            unsafe { libc::mkdir(d.as_ptr(), 0o755) };
        }
    }
    let d = to_cstring(p);
    // SAFETY: as above.
    if unsafe { libc::mkdir(d.as_ptr(), 0o755) } == 0
        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST)
    {
        0
    } else {
        -1
    }
}

/// Port of C `free_bytes` (src/tcache.c:374): bytes free to this user on the volume that holds the store.
fn free_bytes() -> u64 {
    // SAFETY: statfs(2) of the store's directory into a live record.
    unsafe {
        let mut s: libc::statfs = core::mem::zeroed();
        if libc::statfs(G_DIR.get().cast(), &raw mut s) == 0 {
            s.f_bavail.wrapping_mul(u64::from(s.f_bsize))
        } else {
            u64::MAX
        }
    }
}

/// Port of C `remove_dir_at` (src/tcache.c:381): a store and the side directories in it, one level deep.
///
/// # Safety
///
/// `dir` a C string.
unsafe fn remove_dir_at(dir: *const c_char, depth: i32) {
    // SAFETY: per the contract.
    let d = unsafe { crate::util::cs(dir) }.into_owned();
    if std::fs::read_dir(&d).is_err() {
        return;
    }
    for n in dir_entries(&d) {
        let path = format!("{d}/{n}");
        if std::fs::remove_file(&path).is_err() && depth == 0 {
            let p = to_cstring(path.as_bytes());
            // SAFETY: a NUL-terminated path.
            unsafe { remove_dir_at(p.as_ptr(), 1) };
        }
    }
    let _ = std::fs::remove_dir(&d);
}

/// Port of C `remove_dir` (src/tcache.c:399).
///
/// # Safety
///
/// `dir` a C string.
unsafe fn remove_dir(dir: *const c_char) {
    // SAFETY: per the contract.
    unsafe { remove_dir_at(dir, 0) }
}

/// Port of C `dir_bytes_at` (src/tcache.c:404).
///
/// # Safety
///
/// `dir` a C string.
unsafe fn dir_bytes_at(dir: *const c_char, depth: i32) -> u64 {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: per the contract.
    let d = unsafe { crate::util::cs(dir) }.into_owned();
    let mut total = 0u64;
    for n in dir_entries(&d) {
        let path = format!("{d}/{n}");
        let Ok(st) = std::fs::metadata(&path) else { continue };
        total += st.blocks() * 512;
        if st.is_dir() && depth == 0 {
            let p = to_cstring(path.as_bytes());
            // SAFETY: a NUL-terminated path.
            total += unsafe { dir_bytes_at(p.as_ptr(), 1) };
        }
    }
    total
}

/// Port of C `dir_bytes` (src/tcache.c:427).
///
/// # Safety
///
/// `dir` a C string.
unsafe fn dir_bytes(dir: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe { dir_bytes_at(dir, 0) }
}

/// Port of C `prune_other_dirs` (src/tcache.c:432): on its own thread: has the kernel read the index ahead when
/// it is not in memory, and removes stores of other fingerprints untouched for a day, or the oldest while they
/// hold more than 2 GB (none touched within the hour).
extern "C" fn prune_other_dirs(_arg: *mut c_void) -> *mut c_void {
    use std::os::unix::fs::MetadataExt;
    let len = size_of::<TcIdxHdr>() + TC_SLOTS as usize * size_of::<TcSlot>();
    // SAFETY: sysconf(3); mincore/madvise of the mapped index.
    unsafe {
        let pg = libc::sysconf(libc::_SC_PAGESIZE) as usize;
        let mut vec = [0 as c_char; 64];
        let hdr = G_HDR.load(Acquire).cast::<u8>();
        if getenv(c"OCERZ_NO_TCACHE_PREFETCH").is_none()
            && libc::mincore(hdr.add(len / 2).cast(), 64 * pg, vec.as_mut_ptr()) == 0
        {
            let out = vec.iter().filter(|&&v| v as i32 & libc::MINCORE_INCORE == 0).count();
            if out > 4 {
                libc::madvise(hdr.cast(), len, libc::MADV_WILLNEED);
            }
        }
    }
    let gdir = dir_str();
    let Some(slash) = gdir.rfind('/') else {
        return core::ptr::null_mut();
    };
    if !gdir[slash + 1..].starts_with("tc-") {
        return core::ptr::null_mut();
    }
    let parent = &gdir[..slash];
    if std::fs::read_dir(parent).is_err() {
        return core::ptr::null_mut();
    }
    let mut keep: Vec<(String, i64, u64)> = Vec::new();
    let mut total = 0u64;
    // SAFETY: time(3).
    let now = unsafe { libc::time(core::ptr::null_mut()) };
    for n in dir_entries(parent) {
        if !n.starts_with("tc-") || n.len() != 19 {
            continue;
        }
        let path = format!("{parent}/{n}");
        if path == gdir {
            continue;
        }
        let Ok(st) = std::fs::metadata(&path) else { continue };
        if !st.is_dir() {
            continue;
        }
        let mt = st.mtime();
        if now - mt < 3600 {
            continue;
        }
        let p = to_cstring(path.as_bytes());
        if now - mt > 86400 || keep.len() == 64 {
            // SAFETY: a NUL-terminated path.
            unsafe { remove_dir(p.as_ptr()) };
            continue;
        }
        // SAFETY: as above.
        let bytes = unsafe { dir_bytes(p.as_ptr()) };
        total += bytes;
        keep.push((path, mt, bytes));
    }
    let budget = if free_bytes() < G_FLOOR_BYTES.load(Relaxed) {
        0
    } else {
        2u64 << 30
    };
    while !keep.is_empty() && total > budget {
        let mut oldest = 0;
        for i in 1..keep.len() {
            if keep[i].1 < keep[oldest].1 {
                oldest = i;
            }
        }
        let (path, _, bytes) = keep.swap_remove(oldest);
        let p = to_cstring(path.as_bytes());
        // SAFETY: a NUL-terminated path.
        unsafe { remove_dir(p.as_ptr()) };
        total -= bytes;
    }
    core::ptr::null_mut()
}

/// Port of C `slot_hash` (src/tcache.c:492).
fn slot_hash(mut key: u64) -> u64 {
    key ^= key >> 33;
    key = key.wrapping_mul(0xff51_afd7_ed55_8ccd);
    key ^= key >> 29;
    key
}

/// Port of C `open_index` (src/tcache.c:500): the shared index, made under a temporary name and linked into
/// place so no process maps half of one.
fn open_index() -> i32 {
    let d = dir_str();
    let len = size_of::<TcIdxHdr>() + TC_SLOTS as usize * size_of::<TcSlot>();
    let path = to_cstring(format!("{d}/index").as_bytes());
    // SAFETY: file calls on NUL-terminated paths; the mapping is checked before it is used.
    unsafe {
        let mut fd = libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if fd < 0 {
            let tmp = to_cstring(format!("{d}/index.{}", libc::getpid()).as_bytes());
            let t = libc::open(
                tmp.as_ptr(),
                libc::O_RDWR | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC,
                0o644,
            );
            if t < 0 {
                return 0;
            }
            let h = TcIdxHdr {
                magic: TC_IDX_MAGIC as u32,
                version: 1,
                fp: G_FP.load(Relaxed),
                slots: TC_SLOTS,
                next_file: 1,
                bytes: 0,
                pad: [0; 3],
            };
            if libc::ftruncate(t, len as libc::off_t) != 0
                || libc::pwrite(t, (&raw const h).cast(), size_of::<TcIdxHdr>(), 0) != size_of::<TcIdxHdr>() as isize
            {
                libc::close(t);
                libc::unlink(tmp.as_ptr());
                return 0;
            }
            if libc::link(tmp.as_ptr(), path.as_ptr()) == 0 {
                fd = t;
            } else {
                libc::close(t);
                fd = libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
            }
            libc::unlink(tmp.as_ptr());
            if fd < 0 {
                return 0;
            }
        }
        let mut st: libc::stat = core::mem::zeroed();
        if libc::fstat(fd, &raw mut st) != 0 || st.st_size as usize != len {
            libc::close(fd);
            return 0;
        }
        let p = libc::mmap(
            core::ptr::null_mut(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        );
        libc::close(fd);
        if p == libc::MAP_FAILED {
            return 0;
        }
        let h = p.cast::<TcIdxHdr>();
        if (*h).magic != TC_IDX_MAGIC as u32
            || (*h).version != 1
            || (*h).fp != G_FP.load(Relaxed)
            || (*h).slots != TC_SLOTS
        {
            libc::munmap(p, len);
            return 0;
        }
        G_HDR.store(h, Release);
        G_SLOT.store(h.add(1).cast(), Release);
        G_MASK.store(TC_SLOTS - 1, Release);
    }
    1
}

/// Port of C `reset_store` (src/tcache.c:547): the index and the data files removed.
fn reset_store() {
    let d = dir_str();
    if std::fs::read_dir(&d).is_err() {
        return;
    }
    for n in dir_entries(&d) {
        if n.starts_with("d-") || n == "index" {
            let _ = std::fs::remove_file(format!("{d}/{n}"));
        }
    }
}

/// Port of C `claim_store` (src/tcache.c:563): a shared flock on the users file for the process's life; one that
/// is alone there and finds the store full, or the disk under the floor, starts it again.
fn claim_store() -> i32 {
    let d = dir_str();
    let users = to_cstring(format!("{d}/users").as_bytes());
    // SAFETY: file calls on NUL-terminated paths and our own descriptors.
    unsafe {
        let ufd = libc::open(users.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC, 0o644);
        G_UFD.store(ufd, Relaxed);
        if ufd < 0 {
            return 0;
        }
        if libc::flock(ufd, libc::LOCK_EX | libc::LOCK_NB) == 0 {
            let idx = to_cstring(format!("{d}/index").as_bytes());
            let mut h = TcIdxHdr::default();
            let fd = libc::open(idx.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
            if fd >= 0 {
                let log = G_LOG.load(Relaxed) > 0;
                if libc::pread(fd, (&raw mut h).cast(), size_of::<TcIdxHdr>(), 0) == size_of::<TcIdxHdr>() as isize
                    && (h.pad[0] != 0 || h.bytes > G_CAP_BYTES.load(Relaxed))
                {
                    if log {
                        diag!("ocerz: TCACHE[{}] {} is full; starting it again\n", libc::getpid(), d);
                    }
                    reset_store();
                } else if free_bytes() < G_FLOOR_BYTES.load(Relaxed) {
                    if log {
                        diag!(
                            "ocerz: TCACHE[{}] {}: the disk is under the floor; removing the store\n",
                            libc::getpid(),
                            d
                        );
                    }
                    reset_store();
                }
                libc::close(fd);
            }
        }
        i32::from(libc::flock(ufd, libc::LOCK_SH) == 0)
    }
}

/// Port of C `store_dir_name` (src/tcache.c:592).
///
/// # Safety
///
/// `out` writable for `n` bytes.
unsafe fn store_dir_name(out: *mut c_char, n: usize, fp: u64) -> i32 {
    let Some(s) = store_dir_string(fp) else { return 0 };
    if s.is_empty() || s.len() >= n {
        // SAFETY: per the contract (snprintf truncates).
        unsafe { crate::util::cbuf_set_raw(out, n, s.as_bytes()) };
        return 0;
    }
    // SAFETY: per the contract.
    unsafe { crate::util::cbuf_set_raw(out, n, s.as_bytes()) };
    1
}

/// Port of C `ocerz_tcache_store_path` (src/tcache.c:607): where the store is, or will be once something opens
/// it, for the cache holder; 0 when it is off.
///
/// # Safety
///
/// `out` writable for `n` bytes.
pub unsafe fn tcache_store_path(out: *mut c_char, n: usize) -> i32 {
    if tcache_mode() != TC_ON as i32 {
        return 0;
    }
    let fp = if G_OPENED.load(Acquire) != 0 && G_FP.load(Relaxed) != 0 {
        G_FP.load(Relaxed)
    } else {
        fingerprint()
    };
    // SAFETY: per the contract.
    unsafe { store_dir_name(out, n, fp) }
}

/// Port of C `ocerz_tcache_native` (src/tcache.c:615): whether native mode keeps its translations too
/// (OCERZ_TCACHE_NATIVE=1).
pub fn tcache_native() -> i32 {
    cached!(
        i32,
        i32::from(crate::util::env_int(c"OCERZ_TCACHE_NATIVE").is_some_and(|v| v as i32 > 0))
    )
}

/// Port of C `ocerz_tcache_side_dir` (src/tcache.c:628): a directory of the store's that another part of ocerz
/// keeps its own files in: `<store>/<sub>`, made, with the store itself, when make is set.  0 when the
/// translation cache is off.
///
/// # Safety
///
/// `sub` a C string; `out` writable for `n` bytes.
pub unsafe fn tcache_side_dir(sub: *const c_char, make: i32, out: *mut c_char, n: usize) -> i32 {
    let mut store = [0 as c_char; libc::PATH_MAX as usize];
    // SAFETY: per the contract.
    unsafe {
        if tcache_store_path(store.as_mut_ptr(), store.len()) == 0 {
            return 0;
        }
        let s = format!("{}/{}", crate::util::cs(store.as_ptr()), crate::util::cs(sub));
        if s.is_empty() || s.len() >= n {
            crate::util::cbuf_set_raw(out, n, s.as_bytes());
            return 0;
        }
        crate::util::cbuf_set_raw(out, n, s.as_bytes());
        if make != 0 {
            let b = s.as_bytes();
            for i in 1..=b.len() {
                if i == b.len() || b[i] == b'/' {
                    let d = to_cstring(&b[..i]);
                    libc::mkdir(d.as_ptr(), 0o755);
                }
            }
        }
    }
    1
}

/// Port of C `open_store` (src/tcache.c:649): once per process, under the store lock.
fn open_store() -> i32 {
    if G_OPENED.load(Relaxed) != 0 {
        return i32::from(!G_HDR.load(Acquire).is_null());
    }
    G_OPENED.store(1, Release);
    if G_LOG.load(Relaxed) < 0 {
        G_LOG.store(i32::from(getenv(c"OCERZ_TCACHE_LOG").is_some()), Relaxed);
    }
    let mx = crate::util::env_int(c"OCERZ_TCACHE_MAX_MB").map_or(0, |v| v as i32);
    G_CAP_BYTES.store((if mx > 0 { mx as u64 } else { 4096 }) << 20, Relaxed);
    let floor = match getenv(c"OCERZ_TCACHE_MIN_FREE_MB").filter(|v| !v.is_empty()) {
        // SAFETY: a NUL-terminated string.
        Some(v) => unsafe { libc::strtoull(v.as_ptr(), core::ptr::null_mut(), 10) },
        None => 10240,
    } << 20;
    G_FLOOR_BYTES.store(floor, Relaxed);
    let fp = fingerprint();
    G_FP.store(fp, Relaxed);
    // SAFETY: the directory buffer is written here, once, under the store lock.
    if unsafe { store_dir_name(G_DIR.get().cast(), 1024, fp) } == 0 {
        return 0;
    }
    // SAFETY: as above.
    if unsafe { mkdirs(G_DIR.get().cast()) } != 0 || claim_store() == 0 || open_index() == 0 {
        return 0;
    }
    // SAFETY: utimes(2) of our directory; the index header is mapped and shared.
    unsafe {
        libc::utimes(G_DIR.get().cast(), core::ptr::null());
        let fr = free_bytes();
        let bytes = AtomicU64::from_ptr(&raw mut (*G_HDR.load(Relaxed)).bytes).load(Relaxed);
        G_ROOM_END.store(bytes + if fr > floor { (fr - floor) / 2 } else { 0 }, Relaxed);
        if fr < floor {
            G_FULL.store(1, Relaxed);
            if G_LOG.load(Relaxed) > 0 {
                diag!(
                    "ocerz: TCACHE[{}] {}: {} MB free, under the {} MB floor; not writing\n",
                    libc::getpid(),
                    dir_str(),
                    fr >> 20,
                    floor >> 20
                );
            }
        }
        let ds = compression_decode_scratch_buffer_size(COMPRESSION_LZ4_RAW);
        let rbuf = libc::malloc(TC_REC_MAX as usize).cast::<u8>();
        let dscratch = libc::malloc(if ds != 0 { ds } else { 1 }).cast::<u8>();
        G_RBUF.store(rbuf, Release);
        G_DSCRATCH.store(dscratch, Release);
        if rbuf.is_null() || dscratch.is_null() {
            return 0;
        }
        if G_LOG.load(Relaxed) > 0 {
            diag!(
                "ocerz: TCACHE[{}] store {} mode={} low={} top={} base={}\n",
                libc::getpid(),
                dir_str(),
                crate::globals::MODE.load(Relaxed),
                Hx(crate::mem::LOW_BASE.load(Relaxed)),
                Hx(crate::mem::TOP_BASE.load(Relaxed)),
                Hx(crate::mem::GUEST_BASE.load(Relaxed))
            );
        }
        spawn_detached_c(prune_other_dirs, core::ptr::null_mut());
    }
    1
}

/// Port of C `file_at` (src/tcache.c:692): `need` bytes at `off` of data file `no`, mapped (again, larger)
/// when needed.
///
/// # Safety
///
/// Under the store lock.
unsafe fn file_at(no: u64, off: u64, need: u64) -> *const u8 {
    if no == 0 || no >= 1 << 24 {
        return core::ptr::null();
    }
    // SAFETY: per the contract: the file table is the lock's.
    unsafe {
        let mut nfile = G_NFILE.load(Relaxed);
        if no >= nfile {
            let mut n = if nfile != 0 { nfile } else { 64 };
            while n <= no {
                n *= 2;
            }
            let nv: *mut TcFile = libc::realloc(G_FILE.load(Relaxed).cast(), n as usize * size_of::<TcFile>()).cast();
            if nv.is_null() {
                return core::ptr::null();
            }
            for i in nfile..n {
                *nv.add(i as usize) = TcFile {
                    p: core::ptr::null(),
                    len: 0,
                    fd: -1,
                };
            }
            G_FILE.store(nv, Relaxed);
            G_NFILE.store(n, Relaxed);
            nfile = n;
        }
        let _ = nfile;
        let f = &mut *G_FILE.load(Relaxed).add(no as usize);
        if off + need <= f.len as u64 {
            return f.p.add(off as usize);
        }
        if f.fd < 0 {
            let path = to_cstring(format!("{}/d-{no}.td", dir_str()).as_bytes());
            f.fd = libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
            if f.fd < 0 {
                return core::ptr::null();
            }
        }
        let mut st: libc::stat = core::mem::zeroed();
        if libc::fstat(f.fd, &raw mut st) != 0 || (st.st_size as u64) < off + need {
            return core::ptr::null();
        }
        let p = libc::mmap(
            core::ptr::null_mut(),
            st.st_size as usize,
            libc::PROT_READ,
            libc::MAP_SHARED,
            f.fd,
            0,
        );
        if p == libc::MAP_FAILED {
            return core::ptr::null();
        }
        if !f.p.is_null() {
            libc::munmap(f.p as *mut c_void, f.len);
        }
        f.p = p.cast();
        f.len = st.st_size as usize;
        f.p.add(off as usize)
    }
}

/// Port of C `ocerz_tcache_dir` (src/tcache.c:738): the store's directory, for other per-build caches kept
/// beside it: null when the store is off or did not open, and for writing when it is under the free-space
/// floor too.
///
/// # Safety
///
/// The result is a static C string, or null.
pub unsafe fn tcache_dir(for_write: i32) -> *const c_char {
    let m = tcache_mode();
    if m != TC_ON as i32 && m != TC_VERIFY as i32 {
        return core::ptr::null();
    }
    let ok = {
        let _g = locked(&G_LOCK);
        open_store()
    };
    if ok != 0 && !(for_write != 0 && G_FULL.load(Relaxed) != 0) {
        G_DIR.get().cast()
    } else {
        core::ptr::null()
    }
}

/// Port of C `ocerz_tcache_has` (src/tcache.c:749): whether the index has a record for a key, without reading
/// it.
pub fn tcache_has(key: u64) -> i32 {
    let _g = locked(&G_LOCK);
    if open_store() == 0 {
        return 0;
    }
    let mask = G_MASK.load(Relaxed);
    let mut i = slot_hash(key) & mask;
    for _ in 0..TC_PROBE {
        // SAFETY: the index is open.
        let (k, l) = unsafe { slot(i) };
        let sk = k.load(Acquire);
        if sk == 0 || sk == key {
            return i32::from(sk != 0 && l.load(Acquire) != 0);
        }
        i = (i + 1) & mask;
    }
    0
}

/// Port of C `ocerz_tcache_room` (src/tcache.c:767): whether the store is still under half of its size limit.
pub fn tcache_room() -> i32 {
    if tcache_mode() != TC_ON as i32 {
        return 0;
    }
    let _g = locked(&G_LOCK);
    // SAFETY: the index header is mapped once the store is open.
    i32::from(
        open_store() != 0
            && G_FULL.load(Relaxed) == 0
            && unsafe { AtomicU64::from_ptr(&raw mut (*G_HDR.load(Relaxed)).bytes) }.load(Relaxed)
                < G_CAP_BYTES.load(Relaxed) / 2,
    )
}

/// Port of C `slot_loc` (src/tcache.c:778).
fn slot_loc(key: u64) -> u64 {
    let mask = G_MASK.load(Relaxed);
    let mut i = slot_hash(key) & mask;
    for _ in 0..TC_PROBE {
        // SAFETY: the caller opened the index.
        let (k, l) = unsafe { slot(i) };
        let sk = k.load(Acquire);
        if sk == 0 {
            return 0;
        }
        if sk == key {
            return l.load(Acquire);
        }
        i = (i + 1) & mask;
    }
    0
}

/// Port of C `stored_head_ok` (src/tcache.c:791).
///
/// # Safety
///
/// `z` null or readable for its header.
unsafe fn stored_head_ok(z: *const TcStored, key: u64) -> i32 {
    if z.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    let z = unsafe { &*z };
    let hs = size_of::<TcStored>() as u32;
    i32::from(
        z.magic == TC_ZREC_MAGIC as u32
            && z.key == key
            && z.size >= hs
            && u64::from(z.size) <= TC_REC_MAX
            && z.size % 8 == 0
            && z.zlen <= z.size - hs
            && u64::from(z.raw) <= TC_REC_MAX - size_of::<TcRecHead>() as u64
            && z.raw % 8 == 0,
    )
}

/// Port of C `unpack` (src/tcache.c:798): a stored record checked against its sum and decompressed.
///
/// # Safety
///
/// `z` a record that passed stored_head_ok; `r` writable for the whole record; `scratch` the decoder's.
unsafe fn unpack(z: *const TcStored, r: *mut TcRecHead, scratch: *mut u8) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let zr = &*z;
        if zr.sum != stored_sum(z) {
            return 0;
        }
        let got = if zr.zlen == zr.raw {
            core::ptr::copy_nonoverlapping(z.add(1).cast::<u8>(), r.add(1).cast::<u8>(), zr.raw as usize);
            zr.raw as usize
        } else {
            compression_decode_buffer(
                r.add(1).cast(),
                zr.raw as usize,
                z.add(1).cast(),
                zr.zlen as usize,
                scratch.cast(),
                COMPRESSION_LZ4_RAW,
            )
        };
        if got != zr.raw as usize {
            return 0;
        }
        (*r).magic = TC_REC_MAGIC;
        (*r).size = (size_of::<TcRecHead>() + zr.raw as usize) as u32;
        (*r).key = zr.key;
        (*r).sum = zr.sum;
    }
    1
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

/// C `static size_t g_warm_last_i` (src/tcache.c:830).
static G_WARM_LAST_I: AtomicUsize = AtomicUsize::new(usize::MAX);

/// C `static void * g_warm_last_prep` (src/tcache.c:831).
static G_WARM_LAST_PREP: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static void *(*)(const OcerzTcRecHead *, uint64_t) g_prep_fn` (src/tcache.c:832).
static G_PREP_FN: core::sync::atomic::AtomicPtr<()> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static void (*)(void *) g_prep_drop` (src/tcache.c:833).
static G_PREP_DROP: core::sync::atomic::AtomicPtr<()> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_tcache_set_prep` (src/tcache.c:841): a hook the warm thread runs on each record it decodes,
/// off the guest's thread; whoever takes a record takes what the hook made of it with it, and drop frees one
/// nobody took.
///
/// # Safety
///
/// The hooks are safe to call from the warm thread.
pub unsafe fn tcache_set_prep(prep: Option<PrepFn>, drop: Option<DropFn>) {
    G_PREP_DROP.store(drop.map_or(core::ptr::null_mut(), |f| f as *mut ()), Release);
    G_PREP_FN.store(prep.map_or(core::ptr::null_mut(), |f| f as *mut ()), Release);
}

/// Port of C `warm_drop` (src/tcache.c:847).
///
/// # Safety
///
/// `v` a warm state that was exchanged out (owned).
unsafe fn warm_drop(v: usize, prep: *mut c_void) {
    if v > 1 {
        // SAFETY: per the contract.
        unsafe { libc::free(v as *mut c_void) };
        drop_prep(prep);
    }
}

/// Port of C `ocerz_tcache_take_prep` (src/tcache.c:857): what the hook made of the record the last
/// ocerz_tcache_find handed out of the warm set; the caller owns it.
///
/// # Safety
///
/// The caller owns the result.
pub unsafe fn tcache_take_prep() -> *mut c_void {
    G_WARM_LAST_PREP.swap(core::ptr::null_mut(), Relaxed)
}

/// Port of C `warm_take` (src/tcache.c:864).
///
/// # Safety
///
/// Under the store lock.
unsafe fn warm_take(key: u64) -> *const TcRecHead {
    if G_WARM_ON.load(Acquire) == 0 {
        return core::ptr::null();
    }
    // SAFETY: per the contract; the set is built once warm_on is set.
    unsafe {
        let j = warm_slot(key);
        let wh = *G_WHASH.load(Acquire).add(j);
        if wh == 0 {
            return core::ptr::null();
        }
        let i = wh as usize - 1;
        warm_at_add(1);
        let v = warm_st(i).swap(1, AcqRel);
        if v > 1 {
            G_WARM_LAST_I.store(i, Relaxed);
            G_WARM_LAST_PREP.store(warm(i).prep, Relaxed);
            G_WARM_LAST.store(v as *mut TcRecHead, Relaxed);
            return v as *const TcRecHead;
        }
    }
    core::ptr::null()
}

/// Port of C `ocerz_tcache_warm_has` (src/tcache.c:883): whether the warm set, the profile as it was read when it
/// opened, names this key.
pub fn tcache_warm_has(key: u64) -> i32 {
    if G_WARM_ON.load(Acquire) == 0 {
        return 0;
    }
    // SAFETY: the set is built once warm_on is set.
    unsafe { i32::from(*G_WHASH.load(Acquire).add(warm_slot(key)) != 0) }
}

/// Port of C `ocerz_tcache_found_warm` (src/tcache.c:893): whether the last ocerz_tcache_find answered from the
/// warm set.
pub fn tcache_found_warm() -> i32 {
    i32::from(G_WARM_LAST_I.load(Relaxed) != usize::MAX)
}

/// Port of C `ocerz_tcache_warm_next` (src/tcache.c:903): the decoded record the profile names next after the
/// one ocerz_tcache_find last handed out of the warm set, and its key; the caller owns it (free) and may take
/// the one after with another call.  Null once the next is not ready.
///
/// # Safety
///
/// `key`, `prep` writable.
pub unsafe fn tcache_warm_next(key: *mut u64, prep: *mut *mut c_void) -> *mut TcRecHead {
    let mut r: *mut TcRecHead = core::ptr::null_mut();
    // SAFETY: per the contract; the set under the store lock.
    unsafe {
        *prep = core::ptr::null_mut();
        let _g = locked(&G_LOCK);
        let last = G_WARM_LAST_I.load(Relaxed);
        let nwarm = G_NWARM.load(Relaxed);
        let mut i = last.wrapping_add(1);
        while last != usize::MAX && i < nwarm && warm(i).key & TC_KEY_M32 != 0 {
            i += 1;
        }
        if G_WARM_ON.load(Acquire) != 0 && last != usize::MAX && i < nwarm && warm_st(i).load(Acquire) > 1 {
            let v = warm_st(i).swap(1, AcqRel);
            if v > 1 {
                r = v as *mut TcRecHead;
                *key = warm(i).key;
                *prep = warm(i).prep;
                G_WARM_LAST_I.store(i, Relaxed);
                warm_at_add(1);
            }
        }
    }
    r
}

/// Port of C `ocerz_tcache_warm_at` (src/tcache.c:934): the installer's walk through the warm set: the record at
/// *i, passing over what something else took or the warm thread gave up on.  1 with the record (taken, and *i
/// past it, when take is set); 0 while the record at *i is not decoded yet; -1 once the set is done.
///
/// # Safety
///
/// The pointers writable.
pub unsafe fn tcache_warm_at(
    i: *mut usize,
    take: i32,
    rec: *mut *mut TcRecHead,
    key: *mut u64,
    prep: *mut *mut c_void,
) -> i32 {
    let mut rc = -1;
    // SAFETY: per the contract; the set under the store lock.
    unsafe {
        let _g = locked(&G_LOCK);
        while G_WARM_ON.load(Acquire) != 0 && *i < G_NWARM.load(Relaxed) {
            let mut st = warm_st(*i).load(Acquire);
            if st == 1 || warm(*i).key & TC_KEY_M32 != 0 {
                *i += 1;
                continue;
            }
            if st == 0 {
                rc = 0;
                break;
            }
            if take != 0 {
                st = warm_st(*i).swap(1, AcqRel);
                if st <= 1 {
                    *i += 1;
                    continue;
                }
                warm_at_add(1);
            }
            *rec = st as *mut TcRecHead;
            *key = warm(*i).key;
            *prep = warm(*i).prep;
            *i += usize::from(take != 0);
            rc = 1;
            break;
        }
    }
    rc
}

/// Port of C `ocerz_tcache_warm_take_at` (src/tcache.c:968): the record at exactly index i of the warm set,
/// taken, if nothing took it or dropped it yet; 1 then, else 0.
///
/// # Safety
///
/// The pointers writable.
pub unsafe fn tcache_warm_take_at(i: usize, rec: *mut *mut TcRecHead, key: *mut u64, prep: *mut *mut c_void) -> i32 {
    // SAFETY: per the contract; the set under the store lock.
    unsafe {
        let _g = locked(&G_LOCK);
        if G_WARM_ON.load(Acquire) != 0 && i < G_NWARM.load(Relaxed) {
            let st = warm_st(i).swap(1, AcqRel);
            if st > 1 {
                *rec = st as *mut TcRecHead;
                *key = warm(i).key;
                *prep = warm(i).prep;
                warm_at_add(1);
                return 1;
            }
        }
    }
    0
}

/// Port of C `ocerz_tcache_warm_untake` (src/tcache.c:987): puts back what ocerz_tcache_warm_at took at i,
/// untouched, for whoever comes to it next.
///
/// # Safety
///
/// `rec` taken from the set (owned).
pub unsafe fn tcache_warm_untake(i: usize, rec: *mut TcRecHead) {
    let _g = locked(&G_LOCK);
    // SAFETY: per the contract.
    unsafe {
        if i < G_NWARM.load(Relaxed) && warm_st(i).compare_exchange(1, rec as usize, AcqRel, Relaxed).is_ok() {
            warm_at_add(-1);
        } else {
            libc::free(rec.cast());
        }
    }
}

/// Port of C `ocerz_tcache_find` (src/tcache.c:999): the record for a key, from the warm set or the index; the
/// caller's until the next call.
///
/// # Safety
///
/// The result is valid until the next call.
pub unsafe fn tcache_find(key: u64) -> *const TcRecHead {
    let _g = locked(&G_LOCK);
    // SAFETY: under the store lock: the last warm record is ours to free.
    unsafe {
        libc::free(G_WARM_LAST.swap(core::ptr::null_mut(), Relaxed).cast());
        G_WARM_LAST_I.store(usize::MAX, Relaxed);
        drop_prep(G_WARM_LAST_PREP.swap(core::ptr::null_mut(), Relaxed));
        let found = warm_take(key);
        if !found.is_null() {
            return found;
        }
        if open_store() == 0 {
            return core::ptr::null();
        }
        let loc = slot_loc(key);
        let no = loc >> TC_LOC_OFF_BITS;
        let off = loc & ((1 << TC_LOC_OFF_BITS) - 1);
        let mut z: *const TcStored = if loc != 0 {
            file_at(no, off, size_of::<TcStored>() as u64).cast()
        } else {
            core::ptr::null()
        };
        if stored_head_ok(z, key) != 0 {
            z = file_at(no, off, u64::from((*z).size)).cast();
            let rbuf = G_RBUF.load(Relaxed).cast::<TcRecHead>();
            if !z.is_null() && unpack(z, rbuf, G_DSCRATCH.load(Relaxed)) != 0 {
                return rbuf;
            }
        }
    }
    core::ptr::null()
}

/// Port of C `warm_at` (src/tcache.c:1027): a stored record through the warm thread's own mappings (file_at may
/// move the shared ones under it).
///
/// # Safety
///
/// `mp`, `nm` the warm thread's mapping table.
unsafe fn warm_at(mp: *mut *mut TcFile, nm: *mut u64, no: u64, off: u64) -> *const TcStored {
    let zs = size_of::<TcStored>() as u64;
    // SAFETY: per the contract.
    unsafe {
        if no >= *nm {
            let mut n = if *nm != 0 { *nm } else { 64 };
            while n <= no {
                n *= 2;
            }
            let nv: *mut TcFile = libc::realloc((*mp).cast(), n as usize * size_of::<TcFile>()).cast();
            if nv.is_null() {
                return core::ptr::null();
            }
            for i in *nm..n {
                *nv.add(i as usize) = TcFile {
                    p: core::ptr::null(),
                    len: 0,
                    fd: -1,
                };
            }
            *mp = nv;
            *nm = n;
        }
        let f = &mut *(*mp).add(no as usize);
        let z: *const TcStored = if off + zs <= f.len as u64 {
            f.p.add(off as usize).cast()
        } else {
            core::ptr::null()
        };
        if !z.is_null() && off + u64::from((*z).size) <= f.len as u64 {
            return z;
        }
        if f.fd < 0 {
            let path = to_cstring(format!("{}/d-{no}.td", dir_str()).as_bytes());
            f.fd = libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
        }
        let mut st: libc::stat = core::mem::zeroed();
        let p = if f.fd >= 0 && libc::fstat(f.fd, &raw mut st) == 0 && st.st_size as u64 >= off + zs {
            libc::mmap(
                core::ptr::null_mut(),
                st.st_size as usize,
                libc::PROT_READ,
                libc::MAP_SHARED,
                f.fd,
                0,
            )
        } else {
            libc::MAP_FAILED
        };
        if p == libc::MAP_FAILED {
            return core::ptr::null();
        }
        if !f.p.is_null() {
            libc::munmap(f.p as *mut c_void, f.len);
        }
        f.p = p.cast();
        f.len = st.st_size as usize;
        let z: *const TcStored = f.p.add(off as usize).cast();
        if off + u64::from((*z).size) <= f.len as u64 {
            z
        } else {
            core::ptr::null()
        }
    }
}

/// C `static int g_warm_keys` (src/tcache.c:1062).
static G_WARM_KEYS: AtomicI32 = AtomicI32::new(0);

/// Port of C `profile_keys_name` (src/tcache.c:1065): `<profile>.keys` beside `<profile>.rips`: every record a launch
/// loaded or kept, by key, in order.
///
/// # Safety
///
/// As profile_sibling.
unsafe fn profile_keys_name(out: *mut c_char, n: usize, rips: *const c_char) {
    // SAFETY: per the contract.
    unsafe { profile_sibling(out, n, rips, b".keys") }
}

/// Port of C `profile_lazy_name` (src/tcache.c:1077): `<profile>.lazy`: the shared cache's slid pages a launch
/// filled in.
///
/// # Safety
///
/// As profile_sibling.
unsafe fn profile_lazy_name(out: *mut c_char, n: usize, rips: *const c_char) {
    // SAFETY: per the contract.
    unsafe { profile_sibling(out, n, rips, b".lazy") }
}

/// Port of C `warm_build` (src/tcache.c:1088): the warm set, from the profile's .keys or its rips.
///
/// # Safety
///
/// `path` a C string.
unsafe fn warm_build(path: *const c_char) -> usize {
    let mut kpath = [0 as c_char; 1200];
    // SAFETY: per the contract; the set is built before warm_on is set.
    unsafe {
        profile_keys_name(kpath.as_mut_ptr(), kpath.len(), path);
        let mut fd = if kpath[0] != 0 && getenv(c"OCERZ_NO_TCACHE_KEYS").is_none() {
            libc::open(kpath.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC)
        } else {
            -1
        };
        let keys = fd >= 0;
        G_WARM_KEYS.store(i32::from(keys), Relaxed);
        if fd < 0 {
            fd = libc::open(path, libc::O_RDONLY | libc::O_CLOEXEC);
        }
        let mut st: libc::stat = core::mem::zeroed();
        let mut n = if fd >= 0 && libc::fstat(fd, &raw mut st) == 0 {
            st.st_size as usize / 8
        } else {
            0
        };
        n = n.min(TC_PROF_MAX as usize);
        let mut v = vec![0u64; n];
        if n != 0 && libc::pread(fd, v.as_mut_ptr().cast(), n * 8, 0) != (n * 8) as isize {
            n = 0;
        }
        if fd >= 0 {
            libc::close(fd);
        }
        let mut cap = 1usize;
        while cap < 2 * n {
            cap *= 2;
        }
        let w: *mut TcWarm = if n != 0 {
            libc::calloc(n, size_of::<TcWarm>()).cast()
        } else {
            core::ptr::null_mut()
        };
        let wh: *mut u32 = if n != 0 {
            libc::calloc(cap, 4).cast()
        } else {
            core::ptr::null_mut()
        };
        G_WARM.store(w, Release);
        G_WHASH.store(wh, Release);
        G_WMASK.store(cap - 1, Relaxed);
        let ord = G_PORD_START.load(Relaxed) != 0;
        let mut k = 0usize;
        if !w.is_null() && !wh.is_null() {
            for &e in &v[..n] {
                let key = if keys {
                    if e == 0 {
                        continue;
                    }
                    if ord { e & !TC_KEY_PLAIN } else { e }
                } else {
                    let mut m = e & (TC_PROF_PLAIN | TC_PROF_ORDERED);
                    if m != TC_PROF_PLAIN && m != TC_PROF_ORDERED {
                        continue;
                    }
                    if ord {
                        m = TC_PROF_ORDERED;
                    }
                    (e & TC_PROF_RIP) | if m == TC_PROF_PLAIN { TC_KEY_PLAIN } else { 0 }
                };
                let j = warm_slot(key);
                if *wh.add(j) != 0 {
                    continue;
                }
                (*w.add(k)).key = key;
                k += 1;
                *wh.add(j) = k as u32;
            }
        }
        if !w.is_null() && !wh.is_null() { k } else { 0 }
    }
}

/// Port of C `warm_main` (src/tcache.c:1137): the warm thread: the records a program's profile names, read,
/// checked and decoded ahead of the translator, at most TC_WARM_AHEAD past as many as it has asked for; those
/// left that far behind, and all of them once nothing has been asked for in two seconds, are dropped.
extern "C" fn warm_main(arg: *mut c_void) -> *mut c_void {
    let mut m: *mut TcFile = core::ptr::null_mut();
    let mut nm = 0u64;
    let ds = compression_decode_scratch_buffer_size(COMPRESSION_LZ4_RAW);
    let (mut back, mut seen) = (0usize, 0usize);
    let ahead = TC_WARM_AHEAD as usize;
    // SAFETY: `arg` is a malloc'd C string this thread owns; the set is this thread's to fill, its states changed
    // atomically.
    unsafe {
        let scratch = libc::malloc(if ds != 0 { ds } else { 1 }).cast::<u8>();
        let nwarm = warm_build(arg.cast());
        G_NWARM.store(nwarm, Release);
        libc::free(arg);
        let mut idle = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        let mut ok = {
            let _g = locked(&G_LOCK);
            nwarm != 0 && !scratch.is_null() && open_store() != 0
        };
        if ok {
            G_WARM_ON.store(1, Release);
        }
        let mut i = 0;
        while ok && i < nwarm {
            let mut at = G_WARM_AT.load(Relaxed);
            while ok && i > at + ahead {
                let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
                if at != seen {
                    seen = at;
                    idle = now;
                }
                ok = now - idle < 2_000_000_000;
                let ts = libc::timespec {
                    tv_sec: 0,
                    tv_nsec: 200_000,
                };
                libc::nanosleep(&raw const ts, core::ptr::null_mut());
                at = G_WARM_AT.load(Relaxed);
            }
            while back + ahead < at {
                warm_drop(warm_st(back).swap(1, AcqRel), warm(back).prep);
                back += 1;
            }
            if !ok || warm_st(i).load(Acquire) != 0 {
                i += 1;
                continue;
            }
            let key = warm(i).key;
            let loc = slot_loc(key);
            let no = loc >> TC_LOC_OFF_BITS;
            let off = loc & ((1 << TC_LOC_OFF_BITS) - 1);
            let z = if loc != 0 && no < 1 << 24 {
                warm_at(&raw mut m, &raw mut nm, no, off)
            } else {
                core::ptr::null()
            };
            if stored_head_ok(z, key) == 0 {
                let _ = warm_st(i).compare_exchange(0, 1, AcqRel, Relaxed);
                i += 1;
                continue;
            }
            let r: *mut TcRecHead = libc::malloc(size_of::<TcRecHead>() + (*z).raw as usize).cast();
            if r.is_null() || unpack(z, r, scratch) == 0 {
                libc::free(r.cast());
                let _ = warm_st(i).compare_exchange(0, 1, AcqRel, Relaxed);
                i += 1;
                continue;
            }
            warm(i).prep = match prep_fn() {
                Some(p) if key & TC_KEY_M32 == 0 => p(r, key),
                _ => core::ptr::null_mut(),
            };
            if warm_st(i).compare_exchange(0, r as usize, AcqRel, Relaxed).is_err() {
                warm_drop(r as usize, warm(i).prep);
            }
            i += 1;
        }
        for i in back..nwarm {
            warm_drop(warm_st(i).swap(1, AcqRel), warm(i).prep);
        }
        for k in 0..nm as usize {
            let f = &*m.add(k);
            if !f.p.is_null() {
                libc::munmap(f.p as *mut c_void, f.len);
            }
            if f.fd >= 0 {
                libc::close(f.fd);
            }
        }
        libc::free(m.cast());
        libc::free(scratch.cast());
    }
    core::ptr::null_mut()
}

/// Port of C `publish` (src/tcache.c:1198): a record's location stored in its key's slot, claimed with a
/// compare-and-swap; no slot near the key makes the store full.
fn publish(key: u64, loc: u64) {
    let mask = G_MASK.load(Relaxed);
    let mut i = slot_hash(key) & mask;
    for _ in 0..TC_PROBE {
        // SAFETY: the index is open (write_stored's caller).
        let (k, l) = unsafe { slot(i) };
        let mut sk = k.load(Acquire);
        if sk == 0 {
            sk = match k.compare_exchange(0, key, AcqRel, Acquire) {
                Ok(_) => key,
                Err(v) => v,
            };
        }
        if sk == key {
            l.store(loc, Release);
            return;
        }
        i = (i + 1) & mask;
    }
    if G_FULL.load(Relaxed) == 0 && G_LOG.load(Relaxed) > 0 {
        diag!(
            "ocerz: TCACHE[{}] index has no room near key {}\n",
            std::process::id(),
            Hx(key)
        );
    }
    G_FULL.store(1, Relaxed);
    // SAFETY: as above.
    unsafe { hdr_field(|h| (&raw mut (*h).pad).cast()) }.store(1, Relaxed);
}

/// Port of C `open_data` (src/tcache.c:1223): this process's own data file, made on its first write.
fn open_data() -> i32 {
    if G_DFD.load(Relaxed) >= 0 {
        return 1;
    }
    for _ in 0..8 {
        // SAFETY: the index is open.
        let no = unsafe { hdr_field(|h| &raw mut (*h).next_file) }.fetch_add(1, Relaxed);
        if no == 0 || no >= 1 << 24 {
            return 0;
        }
        let path = to_cstring(format!("{}/d-{no}.td", dir_str()).as_bytes());
        // SAFETY: file calls on a NUL-terminated path and our own descriptor.
        unsafe {
            let fd = libc::open(
                path.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC,
                0o644,
            );
            if fd < 0 {
                continue;
            }
            let h = TcDatHdr {
                magic: TC_DAT_MAGIC as u32,
                version: 1,
                fp: G_FP.load(Relaxed),
            };
            if libc::pwrite(fd, (&raw const h).cast(), size_of::<TcDatHdr>(), 0) != size_of::<TcDatHdr>() as isize {
                libc::close(fd);
                libc::unlink(path.as_ptr());
                return 0;
            }
            G_DNO.store(no, Relaxed);
            G_DFD.store(fd, Relaxed);
            G_DOFF.store(size_of::<TcDatHdr>() as u64, Relaxed);
        }
        return 1;
    }
    0
}

/// Port of C `write_stored` (src/tcache.c:1250): stored records appended to the data file, then published;
/// never past the room this process took or under the free-space floor.
///
/// # Safety
///
/// `p` holds `n` bytes of stored records.
unsafe fn write_stored(p: *const u8, n: usize) {
    if n == 0 || G_HDR.load(Acquire).is_null() || G_FULL.load(Relaxed) != 0 {
        return;
    }
    // SAFETY: the index is open.
    let bytes = unsafe { hdr_field(|h| &raw mut (*h).bytes) };
    if bytes.load(Relaxed) + n as u64 > G_ROOM_END.load(Relaxed)
        || free_bytes() < G_FLOOR_BYTES.load(Relaxed) + n as u64
    {
        if G_LOG.load(Relaxed) > 0 {
            diag!(
                "ocerz: TCACHE[{}] {}: out of disk room ({} MB free); no longer writing\n",
                std::process::id(),
                dir_str(),
                free_bytes() >> 20
            );
        }
        G_FULL.store(1, Relaxed);
        return;
    }
    if open_data() == 0 {
        return;
    }
    let dfd = G_DFD.load(Relaxed);
    let doff = G_DOFF.load(Relaxed);
    let mut done = 0usize;
    while done < n {
        // SAFETY: per the contract.
        let w = unsafe { libc::pwrite(dfd, p.add(done).cast(), n - done, (doff + done as u64) as libc::off_t) };
        if w < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            // SAFETY: our descriptor.
            unsafe { libc::close(dfd) };
            G_DFD.store(-1, Relaxed);
            return;
        }
        done += w as usize;
    }
    let dno = G_DNO.load(Relaxed);
    let mut at = 0usize;
    while at < n {
        // SAFETY: per the contract.
        let z = unsafe { &*p.add(at).cast::<TcStored>() };
        publish(z.key, (dno << TC_LOC_OFF_BITS) | (doff + at as u64));
        at += z.size as usize;
    }
    G_DOFF.store(doff + n as u64, Relaxed);
    let total = bytes.fetch_add(n as u64, Relaxed) + n as u64;
    if total > G_CAP_BYTES.load(Relaxed) {
        if G_FULL.load(Relaxed) == 0 && G_LOG.load(Relaxed) > 0 {
            diag!(
                "ocerz: TCACHE[{}] {} holds {} MB; no longer writing\n",
                std::process::id(),
                dir_str(),
                total >> 20
            );
        }
        G_FULL.store(1, Relaxed);
        // SAFETY: the index is open.
        unsafe { hdr_field(|h| (&raw mut (*h).pad).cast()) }.store(1, Relaxed);
    }
}

/// Port of C `store_buffer` (src/tcache.c:1290): a buffer of records compressed, summed and written.
///
/// # Safety
///
/// `raw_buf` holds `n` bytes of records; the writer's buffers allocated.
unsafe fn store_buffer(raw_buf: *const u8, n: usize) {
    let zbuf = G_ZBUF.load(Relaxed);
    let obuf = G_OBUF.load(Relaxed);
    let zscratch = G_ZSCRATCH.load(Relaxed);
    let mut o = 0usize;
    let mut at = 0usize;
    // SAFETY: per the contract.
    unsafe {
        while at < n {
            let rec = raw_buf.add(at).cast::<TcRecHead>();
            at += (*rec).size as usize;
            let raw = (*rec).size - size_of::<TcRecHead>() as u32;
            let mut zl = compression_encode_buffer(
                zbuf,
                TC_REC_MAX as usize,
                rec.add(1).cast(),
                raw as usize,
                zscratch.cast(),
                COMPRESSION_LZ4_RAW,
            );
            let mut payload: *const u8 = zbuf;
            if zl == 0 || zl >= raw as usize {
                zl = raw as usize;
                payload = rec.add(1).cast();
            }
            let size = ((size_of::<TcStored>() + zl + 7) & !7) as u32;
            if o + size as usize > TC_OUT_BYTES as usize {
                write_stored(obuf, o);
                o = 0;
            }
            let z = obuf.add(o).cast::<TcStored>();
            (*z).magic = TC_ZREC_MAGIC as u32;
            (*z).size = size;
            (*z).key = (*rec).key;
            (*z).raw = raw;
            (*z).zlen = zl as u32;
            core::ptr::copy_nonoverlapping(payload, z.add(1).cast::<u8>(), zl);
            core::ptr::write_bytes(
                z.add(1).cast::<u8>().add(zl),
                0,
                size as usize - size_of::<TcStored>() - zl,
            );
            (*z).sum = stored_sum(z);
            o += size as usize;
        }
        write_stored(obuf, o);
    }
}

/// Port of C `writer_main` (src/tcache.c:1323): the writer thread: queued buffers compressed and appended.
extern "C" fn writer_main(_arg: *mut c_void) -> *mut c_void {
    crate::util::mutex_lock(&G_QLOCK);
    loop {
        while G_QN.load(Relaxed) == 0 {
            // SAFETY: initialized statics; we hold the queue lock.
            unsafe { libc::pthread_cond_wait(G_QWORK.get(), G_QLOCK.get()) };
        }
        let GqT { p: b, n } = queue()[0];
        G_BUSY.store(1, Relaxed);
        crate::util::mutex_unlock(&G_QLOCK);
        // SAFETY: the buffer was handed over whole; the writer's buffers are allocated before the first hand-off.
        unsafe { store_buffer(b, n) };
        crate::util::mutex_lock(&G_QLOCK);
        G_BUSY.store(0, Relaxed);
        let qn = G_QN.load(Relaxed) as usize - 1;
        G_QN.store(qn as i32, Relaxed);
        queue().copy_within(1..=qn, 0);
        let ns = G_NSPARE.load(Relaxed) as usize;
        if (ns as u64) < TC_QMAX {
            // SAFETY: under the queue lock.
            unsafe { (*G_SPARE.get())[ns] = b };
            G_NSPARE.store(ns as i32 + 1, Relaxed);
        } else {
            // SAFETY: ours.
            unsafe { libc::free(b.cast()) };
        }
        // SAFETY: an initialized static.
        unsafe { libc::pthread_cond_broadcast(G_QDONE.get()) };
    }
}

/// Port of C `take_buffer` (src/tcache.c:1348): a spare buffer, or a new one.
///
/// # Safety
///
/// The caller owns the result.
unsafe fn take_buffer() -> *mut u8 {
    let b = {
        let _g = locked(&G_QLOCK);
        let ns = G_NSPARE.load(Relaxed);
        if ns != 0 {
            G_NSPARE.store(ns - 1, Relaxed);
            // SAFETY: under the queue lock.
            unsafe { (*G_SPARE.get())[ns as usize - 1] }
        } else {
            core::ptr::null_mut()
        }
    };
    // SAFETY: malloc(3).
    if b.is_null() {
        // SAFETY: malloc(3) has no preconditions.
        unsafe { libc::malloc(TC_BUF_BYTES as usize).cast() }
    } else {
        b
    }
}

/// Port of C `hand_off_locked` (src/tcache.c:1358): the current buffer to the writer thread (started on first
/// need), waiting while the queue is full; written here if no thread can be started.  Under the store lock.
fn hand_off_locked() {
    let buf = G_BUF.load(Relaxed);
    let n = G_BUF_N.load(Relaxed);
    if buf.is_null() || n == 0 {
        return;
    }
    crate::util::mutex_lock(&G_QLOCK);
    if G_WRITER.load(Relaxed) == 0 {
        // SAFETY: pthread attributes on the stack; the thread id into its static.
        unsafe {
            let mut at: libc::pthread_attr_t = core::mem::zeroed();
            libc::pthread_attr_init(&raw mut at);
            libc::pthread_attr_setdetachstate(&raw mut at, libc::PTHREAD_CREATE_DETACHED);
            let ok = libc::pthread_create(G_WRITER_TID.get(), &raw const at, writer_main, core::ptr::null_mut()) == 0;
            G_WRITER.store(i32::from(ok), Relaxed);
            libc::pthread_attr_destroy(&raw mut at);
        }
    }
    if G_WRITER.load(Relaxed) == 0 {
        crate::util::mutex_unlock(&G_QLOCK);
        // SAFETY: the buffer holds `n` bytes of records.
        unsafe { store_buffer(buf, n) };
        G_BUF_N.store(0, Relaxed);
        return;
    }
    while G_QN.load(Relaxed) as u64 == TC_QMAX {
        // SAFETY: initialized statics; we hold the queue lock.
        unsafe { libc::pthread_cond_wait(G_QDONE.get(), G_QLOCK.get()) };
    }
    let qn = G_QN.load(Relaxed) as usize;
    queue()[qn] = GqT { p: buf, n };
    G_QN.store(qn as i32 + 1, Relaxed);
    // SAFETY: an initialized static.
    unsafe { libc::pthread_cond_signal(G_QWORK.get()) };
    crate::util::mutex_unlock(&G_QLOCK);
    // SAFETY: the new buffer is ours.
    G_BUF.store(unsafe { take_buffer() }, Relaxed);
    G_BUF_N.store(0, Relaxed);
}

/// Port of C `profile_off` (src/tcache.c:1387).
fn profile_off() -> i32 {
    cached!(
        i32,
        i32::from(getenv(c"OCERZ_NO_TCACHE_PROFILE").is_some() || tcache_mode() != TC_ON as i32)
    )
}

/// Port of C `profile_path` (src/tcache.c:1395).
///
/// # Safety
///
/// `out` writable for `n` bytes; `leaf` null or a C string.
unsafe fn profile_path(out: *mut c_char, n: usize, leaf: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let leaf = if leaf.is_null() {
        None
    } else {
        // SAFETY: a NUL-terminated string, not null.
        Some(unsafe { crate::util::cs(leaf) })
    };
    match profile_path_string(leaf.as_deref()) {
        Some(s) => {
            // SAFETY: per the contract.
            unsafe { crate::util::cbuf_set_raw(out, n, s.as_bytes()) };
            1
        }
        None => 0,
    }
}

/// Port of C `profile_rips_name` (src/tcache.c:1408).
///
/// # Safety
///
/// `out` writable for `n` bytes; `uuid` 16 bytes.
unsafe fn profile_rips_name(out: *mut c_char, n: usize, ident: u64, uuid: *const u8) {
    // SAFETY: per the contract.
    unsafe {
        let u: String = core::slice::from_raw_parts(uuid, 16)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        profile_name_into(out, n, &format!("{ident:016x}-{u}.rips"));
    }
}

/// Port of C `profile_ord_name` (src/tcache.c:1420): `<profile>.ord` beside `<profile>.rips`: the program needs
/// ordered memory early.
///
/// # Safety
///
/// As profile_sibling.
unsafe fn profile_ord_name(out: *mut c_char, n: usize, rips: *const c_char) {
    // SAFETY: per the contract.
    unsafe { profile_sibling(out, n, rips, b".ord") }
}

/// Port of C `profile_execs_name` (src/tcache.c:1431).
///
/// # Safety
///
/// `out` writable for `n` bytes.
unsafe fn profile_execs_name(out: *mut c_char, n: usize, ident: u64) {
    // SAFETY: per the contract.
    unsafe { profile_name_into(out, n, &format!("{ident:016x}.execs")) }
}

/// Port of C `profile_images_name` (src/tcache.c:1439).
///
/// # Safety
///
/// `out` writable for `n` bytes.
unsafe fn profile_images_name(out: *mut c_char, n: usize, ident: u64) {
    // SAFETY: per the contract.
    unsafe { profile_name_into(out, n, &format!("{ident:016x}.images")) }
}

/// C `PROF_LINES_MAX`.
const PROF_LINES_MAX: usize = 256 << 10;

/// Port of C `profile_lines_add` (src/tcache.c:1450): appends to the line file each of the n paths it does not
/// hold yet, under an exclusive flock.
///
/// # Safety
///
/// `name` a C string; `paths` holds `n` C strings.
unsafe fn profile_lines_add(name: *const c_char, paths: *const *mut c_char, n: usize) {
    // SAFETY: per the contract.
    unsafe {
        if n == 0 || *name == 0 {
            return;
        }
        let Some(dir) = profile_path_string(None) else { return };
        let d = to_cstring(dir.as_bytes());
        if mkdirs(d.as_ptr()) != 0 {
            return;
        }
        let fd = libc::open(name, libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC, 0o644);
        if fd < 0 {
            return;
        }
        let mut st: libc::stat = core::mem::zeroed();
        if libc::flock(fd, libc::LOCK_EX) == 0
            && libc::fstat(fd, &raw mut st) == 0
            && (st.st_size as usize) < PROF_LINES_MAX
        {
            let have = st.st_size as usize;
            let mut add = 0usize;
            let mut buf = vec![0u8; have + 2];
            if libc::pread(fd, buf.as_mut_ptr().add(1).cast(), have, 0) == have as isize {
                buf[0] = b'\n';
                buf[have + 1] = b'\n';
                for k in 0..n {
                    let p = core::ffi::CStr::from_ptr(*paths.add(k)).to_bytes();
                    if has_line(&buf, p) || have + add + p.len() + 1 > PROF_LINES_MAX {
                        continue;
                    }
                    let mut rec = p.to_vec();
                    rec.push(b'\n');
                    let _ = libc::pwrite(fd, rec.as_ptr().cast(), rec.len(), (have + add) as libc::off_t);
                    add += rec.len();
                }
            }
        }
        libc::close(fd);
    }
}

/// Port of C `profile_lines_read` (src/tcache.c:1488): a line file whole, malloc'd, or null.
///
/// # Safety
///
/// `name` a C string; the caller frees the result.
unsafe fn profile_lines_read(name: *const c_char) -> *mut c_char {
    // SAFETY: per the contract.
    unsafe {
        let fd = if *name != 0 {
            libc::open(name, libc::O_RDONLY | libc::O_CLOEXEC)
        } else {
            -1
        };
        let mut st: libc::stat = core::mem::zeroed();
        let mut buf: *mut c_char = core::ptr::null_mut();
        if fd >= 0
            && libc::flock(fd, libc::LOCK_SH) == 0
            && libc::fstat(fd, &raw mut st) == 0
            && st.st_size > 0
            && st.st_size as usize <= PROF_LINES_MAX
        {
            buf = libc::malloc(st.st_size as usize + 1).cast();
            if !buf.is_null() {
                let got = libc::pread(fd, buf.cast(), st.st_size as usize, 0);
                *buf.add(if got > 0 { got as usize } else { 0 }) = 0;
            }
        }
        if fd >= 0 {
            libc::close(fd);
        }
        buf
    }
}

/// C `static os_unfair_lock g_plock` (src/tcache.c:1503).
static G_PLOCK: crate::util::RacyCell<libc::os_unfair_lock_s> = crate::util::RacyCell::new(libc::OS_UNFAIR_LOCK_INIT);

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
/// Both point at u64s.
unsafe fn cmp_u64(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (x, y) = unsafe { (*a.cast::<u64>(), *b.cast::<u64>()) };
    x.cmp(&y) as i32
}

/// C `static int g_pord_done` (src/tcache.c:1521).
static G_PORD_DONE: AtomicI32 = AtomicI32::new(0);

/// C `static int64_t g_pord_ms` (src/tcache.c:1522).
static G_PORD_MS: AtomicI64 = AtomicI64::new(-1);

/// C `static uint64_t g_popen_ns` (src/tcache.c:1523).
static G_POPEN_NS: AtomicU64 = AtomicU64::new(0);

/// C `static pid_t g_popen_pid` (src/tcache.c:1524).
static G_POPEN_PID: AtomicI32 = AtomicI32::new(0);

/// Port of C `pset_add` (src/tcache.c:1526): v into an open-addressed set (grown at half full); 1 when it was new.
///
/// # Safety
///
/// The set's three parts, malloc'd.
unsafe fn pset_add(set: *mut *mut u64, cap: *mut usize, n: *mut usize, v: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if 2 * (*n + 1) > *cap {
            let nc = if *cap != 0 { *cap * 2 } else { 8192 };
            let ns: *mut u64 = libc::calloc(nc, 8).cast();
            if ns.is_null() {
                return 0;
            }
            for i in 0..*cap {
                let e = *(*set).add(i);
                if e != 0 {
                    let mut j = slot_hash(e) as usize & (nc - 1);
                    while *ns.add(j) != 0 {
                        j = (j + 1) & (nc - 1);
                    }
                    *ns.add(j) = e;
                }
            }
            libc::free((*set).cast());
            *set = ns;
            *cap = nc;
        }
        let mut j = slot_hash(v) as usize & (*cap - 1);
        while *(*set).add(j) != 0 && *(*set).add(j) != v {
            j = (j + 1) & (*cap - 1);
        }
        if *(*set).add(j) != 0 {
            return 0;
        }
        *(*set).add(j) = v;
        *n += 1;
    }
    1
}

/// Port of C `pset_slot` (src/tcache.c:1553): the slot of v in the set, or -1.
///
/// # Safety
///
/// `set` holds `cap` entries.
unsafe fn pset_slot(set: *const u64, cap: usize, v: u64) -> i64 {
    if v == 0 || cap == 0 {
        return -1;
    }
    let mut j = slot_hash(v) as usize & (cap - 1);
    // SAFETY: per the contract.
    unsafe {
        while *set.add(j) != 0 && *set.add(j) != v {
            j = (j + 1) & (cap - 1);
        }
        if *set.add(j) != 0 { j as i64 } else { -1 }
    }
}

/// C `ORD_EARLY_MS`.
const ORD_EARLY_MS: i64 = 100;

/// Port of C `profile_ord_decide` (src/tcache.c:1574): a program that went ordered within ORD_EARLY_MS of its
/// profile opening leaves a .ord beside its profile, and its next launch starts ordered; a launch that started
/// so and then needed ordered memory late or never takes the file away again.  A forked child decides nothing.
fn profile_ord_decide() {
    // SAFETY: getpid(2).
    let pid = unsafe { libc::getpid() };
    if G_PORD_DONE.load(Relaxed) != 0
        || !prips_set()
        || G_POPEN_NS.load(Relaxed) == 0
        || G_POPEN_PID.load(Relaxed) != pid
    {
        return;
    }
    G_PORD_DONE.store(1, Relaxed);
    let ms = G_PORD_MS.load(Relaxed);
    let want = i32::from((0..=ORD_EARLY_MS).contains(&ms));
    let mut ord = [0 as c_char; 1200];
    // SAFETY: the profile path under the profile lock.
    unsafe { profile_ord_name(ord.as_mut_ptr(), ord.len(), prips()) };
    if want == G_PORD_START.load(Relaxed) || ord[0] == 0 || getenv(c"OCERZ_NO_TCACHE_ORDSTART").is_some() {
        return;
    }
    // SAFETY: file calls on NUL-terminated paths.
    unsafe {
        if want == 0 {
            libc::unlink(ord.as_ptr());
        } else if let Some(dir) = profile_path_string(None) {
            let d = to_cstring(dir.as_bytes());
            if mkdirs(d.as_ptr()) == 0 {
                let fd = libc::open(ord.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_CLOEXEC, 0o644);
                if fd >= 0 {
                    libc::close(fd);
                }
            }
        }
    }
    if G_LOG.load(Relaxed) > 0 {
        diag!(
            "ocerz: TCACHE[{}] {} {} (ordered at {} ms)\n",
            pid,
            if want != 0 { "wrote" } else { "removed" },
            // SAFETY: a NUL-terminated buffer.
            unsafe { crate::util::cs(ord.as_ptr()) },
            ms
        );
    }
}

/// Port of C `profile_merge` (src/tcache.c:1597): adds to the profile file at path the entries of ord (n, also in
/// set) it does not hold yet, in their order.
///
/// # Safety
///
/// `path` a C string; `ord` holds `n` entries; `set` holds `cap`.
unsafe fn profile_merge(path: *const c_char, ord: *const u64, n: usize, set: *const u64, cap: usize) {
    let max = TC_PROF_MAX as usize;
    // SAFETY: per the contract.
    unsafe {
        let mut fd = -1;
        if let Some(dir) = profile_path_string(None) {
            let d = to_cstring(dir.as_bytes());
            if mkdirs(d.as_ptr()) == 0 {
                fd = libc::open(path, libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC, 0o644);
            }
        }
        let mut st: libc::stat = core::mem::zeroed();
        if fd >= 0 && libc::flock(fd, libc::LOCK_EX) == 0 && libc::fstat(fd, &raw mut st) == 0 {
            let have = st.st_size as usize / 8;
            let (mut nout, mut held) = (0usize, 0usize);
            let mut old = if have != 0 && have < max {
                Some(vec![0u64; have])
            } else {
                None
            };
            let mut out = if have < max { Some(Vec::with_capacity(n)) } else { None };
            let mut seen = if cap != 0 { Some(vec![0u8; cap]) } else { None };
            if let (Some(o), Some(s)) = (old.as_mut(), seen.as_mut())
                && libc::pread(fd, o.as_mut_ptr().cast(), have * 8, 0) == (have * 8) as isize
            {
                for &e in o.iter() {
                    if held >= n {
                        break;
                    }
                    let k = pset_slot(set, cap, e);
                    if k >= 0 && s[k as usize] == 0 {
                        s[k as usize] = 1;
                        held += 1;
                    }
                }
            }
            if held >= n || (have != 0 && old.is_none()) || seen.is_none() {
                out = None;
            }
            if let (Some(o), Some(s)) = (out.as_mut(), seen.as_ref()) {
                for i in 0..n {
                    if have + nout >= max {
                        break;
                    }
                    let e = *ord.add(i);
                    let k = pset_slot(set, cap, e);
                    if k >= 0 && s[k as usize] == 0 {
                        o.push(e);
                        nout += 1;
                    }
                }
                if nout != 0 {
                    let _ = libc::pwrite(fd, o.as_ptr().cast(), nout * 8, (have * 8) as libc::off_t);
                }
            }
            if G_LOG.load(Relaxed) > 0 {
                diag!(
                    "ocerz: TCACHE[{}] profile {}: {} held, {} added\n",
                    libc::getpid(),
                    crate::util::cs(path),
                    have,
                    nout
                );
            }
        }
        if fd >= 0 {
            libc::close(fd);
        }
    }
}

/// Port of C `profile_write` (src/tcache.c:1640): the program's path, images, new rips, keys and lazy pages
/// added to its profile.
fn profile_write() {
    let _pl = PLock::new();
    profile_ord_decide();
    let ident = G_PIDENT.load(Relaxed);
    // SAFETY: the profile state is the profile lock's.
    unsafe {
        let ppath = G_PPATH.get().cast::<c_char>();
        if prips_set() && ident != 0 && *ppath != 0 {
            let leaf = format!("{ident:016x}.path");
            let pl = libc::strlen(ppath);
            let me = core::slice::from_raw_parts(ppath.cast::<u8>(), pl);
            if let Some(name) = profile_path_string(Some(&leaf)) {
                if let Ok(was) = std::fs::read(&name)
                    && was.len() == pl + 1
                    && &was[..pl] == me
                    && was[pl] == b'\n'
                {
                    *ppath = 0;
                }
                if *ppath != 0
                    && let Some(dir) = profile_path_string(None)
                {
                    let d = to_cstring(dir.as_bytes());
                    let nm = to_cstring(name.as_bytes());
                    let fd = if mkdirs(d.as_ptr()) == 0 {
                        libc::open(
                            nm.as_ptr(),
                            libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC,
                            0o644,
                        )
                    } else {
                        -1
                    };
                    if fd >= 0 {
                        let mut rec = me.to_vec();
                        rec.push(b'\n');
                        if libc::write(fd, rec.as_ptr().cast(), pl + 1) == (pl + 1) as isize {
                            *ppath = 0;
                        }
                        libc::close(fd);
                    }
                }
            }
        }
        let (n, w) = (G_PIMG_N.load(Relaxed), G_PIMG_WRITTEN.load(Relaxed));
        if prips_set() && ident != 0 && w < n {
            let mut name = [0 as c_char; 1200];
            profile_images_name(name.as_mut_ptr(), name.len(), ident);
            profile_lines_add(name.as_ptr(), G_PIMG.load(Relaxed).add(w), n - w);
            G_PIMG_WRITTEN.store(n, Relaxed);
        }
        let pn = G_PN.load(Relaxed);
        if prips_set() && G_PWRITTEN.load(Relaxed) != pn {
            profile_merge(
                prips(),
                G_PORD.load(Relaxed),
                pn,
                G_PSET.load(Relaxed),
                G_PCAP.load(Relaxed),
            );
            G_PWRITTEN.store(pn, Relaxed);
        }
        let mut keys = [0 as c_char; 1200];
        profile_keys_name(keys.as_mut_ptr(), keys.len(), prips());
        let kn = G_KN.load(Relaxed);
        if keys[0] != 0 && G_KWRITTEN.load(Relaxed) != kn {
            profile_merge(
                keys.as_ptr(),
                G_KORD.load(Relaxed),
                kn,
                G_KSET.load(Relaxed),
                G_KCAP.load(Relaxed),
            );
            G_KWRITTEN.store(kn, Relaxed);
        }
        let mut lazy: *const u64 = core::ptr::null();
        let nl = crate::cache::cache_lazy_pages(&raw mut lazy);
        let mut lname = [0 as c_char; 1200];
        profile_lazy_name(lname.as_mut_ptr(), lname.len(), prips());
        let lw = G_LWRITTEN.load(Relaxed);
        let plazy = G_PLAZY.load(Relaxed);
        let npl = G_NPLAZY.load(Relaxed);
        let known = if plazy.is_null() {
            &[][..]
        } else {
            core::slice::from_raw_parts(plazy, npl)
        };
        let pages = if nl == 0 {
            &[][..]
        } else {
            core::slice::from_raw_parts(lazy, nl)
        };
        let lnew = pages
            .get(lw..)
            .unwrap_or(&[])
            .iter()
            .any(|p| npl == 0 || known.binary_search(p).is_err());
        if lname[0] != 0 && nl > lw && !lnew {
            G_LWRITTEN.store(nl, Relaxed);
        }
        if lname[0] != 0 && nl > G_LWRITTEN.load(Relaxed) {
            let (mut lset, mut lcap, mut ln): (*mut u64, usize, usize) = (core::ptr::null_mut(), 0, 0);
            for &p in pages {
                pset_add(&raw mut lset, &raw mut lcap, &raw mut ln, p);
            }
            profile_merge(lname.as_ptr(), lazy, nl, lset, lcap);
            libc::free(lset.cast());
            G_LWRITTEN.store(nl, Relaxed);
        }
    }
}

/// Port of C `profile_atexit` (src/tcache.c:1704).
extern "C" fn profile_atexit() {
    profile_write();
}

/// Port of C `ocerz_tcache_profile_open` (src/tcache.c:1709): the program's profile, named for its identity and
/// the shared cache's UUID; the first open also decides whether the launch starts ordered and starts the warm
/// thread.
///
/// # Safety
///
/// `cache_uuid` null or 16 bytes; `path` null or a C string.
pub unsafe fn tcache_profile_open(ident: u64, cache_uuid: *const u8, path: *const c_char) {
    if ident == 0 || cache_uuid.is_null() || profile_off() != 0 {
        return;
    }
    if G_LOG.load(Relaxed) < 0 {
        G_LOG.store(i32::from(getenv(c"OCERZ_TCACHE_LOG").is_some()), Relaxed);
    }
    // SAFETY: per the contract; the profile state under its lock.
    unsafe {
        let first = {
            let _pl = PLock::new();
            let first = !prips_set();
            profile_rips_name(prips(), 1200, ident, cache_uuid);
            G_PIDENT.store(ident, Relaxed);
            if !path.is_null() && *path == b'/' as c_char && libc::strchr(path, b'\n' as i32).is_null() {
                let p = core::ffi::CStr::from_ptr(path).to_bytes();
                if p.len() < 1023 {
                    crate::util::cbuf_set_raw(G_PPATH.get().cast(), 1024, p);
                }
            }
            first
        };
        if !first || !prips_set() {
            return;
        }
        let mut ord = [0 as c_char; 1200];
        profile_ord_name(ord.as_mut_ptr(), ord.len(), prips());
        G_POPEN_NS.store(crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW), Relaxed);
        G_POPEN_PID.store(libc::getpid(), Relaxed);
        let start =
            ord[0] != 0 && getenv(c"OCERZ_NO_TCACHE_ORDSTART").is_none() && libc::access(ord.as_ptr(), libc::F_OK) == 0;
        G_PORD_START.store(i32::from(start), Relaxed);
        let mut keys = [0 as c_char; 1200];
        let mut st: libc::stat = core::mem::zeroed();
        profile_keys_name(keys.as_mut_ptr(), keys.len(), prips());
        if (keys[0] != 0 && libc::stat(keys.as_ptr(), &raw mut st) == 0) || libc::stat(prips(), &raw mut st) == 0 {
            G_PENTRIES.store(st.st_size as usize / 8, Relaxed);
        }
        if G_LOG.load(Relaxed) > 0 && start {
            diag!(
                "ocerz: TCACHE[{}] {}: starting ordered\n",
                libc::getpid(),
                crate::util::cs(ord.as_ptr())
            );
        }
        libc::atexit(profile_atexit);
        let rips = if getenv(c"OCERZ_NO_TCACHE_WARM").is_some() {
            core::ptr::null_mut()
        } else {
            libc::strdup(prips())
        };
        if !rips.is_null() && spawn_detached_c(warm_main, rips.cast()) != 0 {
            libc::free(rips.cast());
        }
    }
}

/// Port of C `ocerz_tcache_profile_lazy` (src/tcache.c:1750): the pages the program's earlier launches filled in
/// (.lazy), for the caller to free.
///
/// # Safety
///
/// `n` writable; the caller frees the result.
pub unsafe fn tcache_profile_lazy(n: *mut usize) -> *mut u64 {
    // SAFETY: per the contract.
    unsafe {
        *n = 0;
        if !prips_set() {
            return core::ptr::null_mut();
        }
        let mut name = [0 as c_char; 1200];
        profile_lazy_name(name.as_mut_ptr(), name.len(), prips());
        let fd = if name[0] != 0 {
            libc::open(name.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC)
        } else {
            -1
        };
        let mut st: libc::stat = core::mem::zeroed();
        let mut v: *mut u64 = core::ptr::null_mut();
        if fd >= 0 && libc::fstat(fd, &raw mut st) == 0 && st.st_size >= 8 && st.st_size <= 8 << 20 {
            v = libc::malloc(st.st_size as usize).cast();
            if !v.is_null() {
                if libc::pread(fd, v.cast(), st.st_size as usize, 0) == st.st_size as isize {
                    *n = st.st_size as usize / 8;
                } else {
                    libc::free(v.cast());
                    v = core::ptr::null_mut();
                }
            }
        }
        if fd >= 0 {
            libc::close(fd);
        }
        if !v.is_null() && *n != 0 {
            let k: *mut u64 = libc::malloc(*n * 8).cast();
            if !k.is_null() {
                core::ptr::copy_nonoverlapping(v, k, *n);
                core::slice::from_raw_parts_mut(k, *n).sort_unstable();
                let _pl = PLock::new();
                libc::free(G_PLAZY.load(Relaxed).cast());
                G_PLAZY.store(k, Relaxed);
                G_NPLAZY.store(*n, Relaxed);
            }
        }
        v
    }
}

/// Port of C `ocerz_tcache_profile_entries` (src/tcache.c:1786): how many records the program's profile names
/// (.keys, else .rips), counted when it opened.
pub fn tcache_profile_entries() -> usize {
    G_PENTRIES.load(Relaxed)
}

/// Port of C `ocerz_tcache_profile_ordered` (src/tcache.c:1791).
pub fn tcache_profile_ordered() -> i32 {
    G_PORD_START.load(Relaxed)
}

/// Port of C `ocerz_tcache_note_ordered` (src/tcache.c:1796): when the program first needed ordered memory.
pub fn tcache_note_ordered() {
    let open = G_POPEN_NS.load(Relaxed);
    if open != 0 && G_PORD_MS.load(Relaxed) < 0 {
        let now = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
        G_PORD_MS.store(((now - open) / 1_000_000) as i64, Relaxed);
    }
}

/// Port of C `ocerz_tcache_profile_note_key` (src/tcache.c:1802).
pub fn tcache_profile_note_key(key: u64) {
    if !prips_set() || key == 0 {
        return;
    }
    let _pl = PLock::new();
    // SAFETY: the key set under the profile lock.
    unsafe {
        if G_KORD.load(Relaxed).is_null() {
            G_KORD.store(libc::malloc(TC_PROF_MAX as usize * 8).cast(), Relaxed);
        }
        let kord = G_KORD.load(Relaxed);
        if !kord.is_null()
            && (G_KN.load(Relaxed) as u64) < TC_PROF_MAX
            && pset_add(G_KSET.as_ptr(), G_KCAP.as_ptr(), G_KN.as_ptr(), key) != 0
        {
            *kord.add(G_KN.load(Relaxed) - 1) = key;
        }
    }
}

/// Port of C `ocerz_tcache_warm_keys` (src/tcache.c:1814).
pub fn tcache_warm_keys() -> i32 {
    G_WARM_KEYS.load(Relaxed)
}

/// Port of C `ocerz_tcache_profile_note` (src/tcache.c:1819).
pub fn tcache_profile_note(v: u64) {
    if !prips_set() {
        return;
    }
    let _pl = PLock::new();
    // SAFETY: the rip set under the profile lock.
    unsafe {
        if G_PORD.load(Relaxed).is_null() {
            G_PORD.store(libc::malloc(TC_PROF_MAX as usize * 8).cast(), Relaxed);
        }
        let pord = G_PORD.load(Relaxed);
        if !pord.is_null()
            && (G_PN.load(Relaxed) as u64) < TC_PROF_MAX
            && pset_add(G_PSET.as_ptr(), G_PCAP.as_ptr(), G_PN.as_ptr(), v) != 0
        {
            *pord.add(G_PN.load(Relaxed) - 1) = v;
        }
    }
}

/// Port of C `ocerz_tcache_profile_image` (src/tcache.c:1831): a disk image this process loaded, for .images.
///
/// # Safety
///
/// `path` null or a C string.
pub unsafe fn tcache_profile_image(path: *const c_char) {
    // SAFETY: per the contract; the image list under the profile lock.
    unsafe {
        if path.is_null()
            || *path != b'/' as c_char
            || !libc::strchr(path, b'\n' as i32).is_null()
            || profile_off() != 0
        {
            return;
        }
        let _pl = PLock::new();
        let img = G_PIMG.load(Relaxed);
        let n = G_PIMG_N.load(Relaxed);
        if (0..n).any(|i| libc::strcmp(*img.add(i), path) == 0) {
            return;
        }
        let mut cap = G_PIMG_CAP.load(Relaxed);
        if n == cap {
            let nc = if cap != 0 { 2 * cap } else { 64 };
            let nv: *mut *mut c_char = libc::realloc(img.cast(), nc * size_of::<*mut c_char>()).cast();
            if !nv.is_null() {
                G_PIMG.store(nv, Relaxed);
                G_PIMG_CAP.store(nc, Relaxed);
                cap = nc;
            }
        }
        let d = if n < cap {
            libc::strdup(path)
        } else {
            core::ptr::null_mut()
        };
        if !d.is_null() {
            *G_PIMG.load(Relaxed).add(n) = d;
            G_PIMG_N.store(n + 1, Relaxed);
        }
    }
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

/// Port of C `prof_prog_cmp` (src/tcache.c:1857): newest first.
///
/// # Safety
///
/// Both point at ProfProg records.
unsafe fn prof_prog_cmp(pa: *const c_void, pb: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (a, b) = unsafe { (&*pa.cast::<ProfProg>(), &*pb.cast::<ProfProg>()) };
    b.mtime.cmp(&a.mtime) as i32
}

/// Port of C `ocerz_tcache_profile_programs` (src/tcache.c:1863): every program with a profile (its .path),
/// "`<ident>` `<path>`" a line, newest first; malloc'd, or null.
///
/// # Safety
///
/// The caller frees the result.
pub unsafe fn tcache_profile_programs() -> *mut c_char {
    use std::os::unix::fs::MetadataExt;
    if profile_off() != 0 {
        return core::ptr::null_mut();
    }
    let Some(dir) = profile_path_string(None) else {
        return core::ptr::null_mut();
    };
    if std::fs::read_dir(&dir).is_err() {
        return core::ptr::null_mut();
    }
    let mut v: Vec<(u64, i64, String)> = Vec::new();
    for n in dir_entries(&dir) {
        let b = n.as_bytes();
        if b.len() != 21 || &n[16..] != ".path" || !b[..16].iter().all(u8::is_ascii_hexdigit) {
            continue;
        }
        let Ok(ident) = u64::from_str_radix(&n[..16], 16) else {
            continue;
        };
        if ident == 0 {
            continue;
        }
        let name = format!("{dir}/{n}");
        let cn = to_cstring(name.as_bytes());
        // SAFETY: a NUL-terminated path; the buffer is ours to free.
        let path = unsafe { profile_lines_read(cn.as_ptr()) };
        if path.is_null() {
            continue;
        }
        // SAFETY: as above.
        let s = unsafe { crate::util::cs(path) };
        // SAFETY: as above.
        unsafe { libc::free(path.cast()) };
        let (Some(nl), Ok(st)) = (s.find('\n'), std::fs::metadata(&name)) else {
            continue;
        };
        v.push((ident, st.mtime(), s[..nl].to_string()));
    }
    if v.is_empty() {
        return core::ptr::null_mut();
    }
    v.sort_by_key(|e| core::cmp::Reverse(e.1));
    let out: String = v.iter().map(|(i, _, p)| format!("{i:016x} {p}\n")).collect();
    // SAFETY: a malloc'd copy for the caller.
    unsafe { libc::strdup(to_cstring(out.as_bytes()).as_ptr()) }
}

/// Port of C `ocerz_tcache_profile_images` (src/tcache.c:1907).
///
/// # Safety
///
/// The caller frees the result.
pub unsafe fn tcache_profile_images(ident: u64) -> *mut c_char {
    if ident == 0 || profile_off() != 0 {
        return core::ptr::null_mut();
    }
    let mut name = [0 as c_char; 1200];
    // SAFETY: a buffer of ours.
    unsafe {
        profile_images_name(name.as_mut_ptr(), name.len(), ident);
        profile_lines_read(name.as_ptr())
    }
}

/// Port of C `ocerz_tcache_profile_exec` (src/tcache.c:1916): a program this one was seen to execute, into .execs.
///
/// # Safety
///
/// `path` null or a C string.
pub unsafe fn tcache_profile_exec(path: *const c_char) {
    let ident = G_PIDENT.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if ident == 0 || path.is_null() || *path == 0 || !libc::strchr(path, b'\n' as i32).is_null() {
            return;
        }
        let mut name = [0 as c_char; 1200];
        profile_execs_name(name.as_mut_ptr(), name.len(), ident);
        let Some(dir) = profile_path_string(None) else { return };
        let d = to_cstring(dir.as_bytes());
        if name[0] == 0 || mkdirs(d.as_ptr()) != 0 {
            return;
        }
        let fd = libc::open(name.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC, 0o644);
        if fd < 0 {
            return;
        }
        let mut st: libc::stat = core::mem::zeroed();
        if libc::flock(fd, libc::LOCK_EX) == 0 && libc::fstat(fd, &raw mut st) == 0 && st.st_size < 64 << 10 {
            let have = st.st_size as usize;
            let p = core::ffi::CStr::from_ptr(path).to_bytes();
            let mut buf = vec![0u8; have + 2];
            if libc::pread(fd, buf.as_mut_ptr().add(1).cast(), have, 0) == have as isize {
                buf[0] = b'\n';
                buf[have + 1] = 0;
                if !has_line(&buf[..have + 1], p) {
                    let mut rec = p.to_vec();
                    rec.push(b'\n');
                    let _ = libc::pwrite(fd, rec.as_ptr().cast(), rec.len(), have as libc::off_t);
                }
            }
        }
        libc::close(fd);
    }
}

/// Port of C `ocerz_tcache_profile_read` (src/tcache.c:1952): a program's rips, ordered ones for a program with a
/// .ord.
///
/// # Safety
///
/// `cache_uuid` null or 16 bytes; `out` writable; the caller frees *out.
pub unsafe fn tcache_profile_read(ident: u64, cache_uuid: *const u8, out: *mut *mut u64) -> usize {
    // SAFETY: per the contract.
    unsafe {
        *out = core::ptr::null_mut();
        if ident == 0 || cache_uuid.is_null() || profile_off() != 0 {
            return 0;
        }
        let mut name = [0 as c_char; 1200];
        profile_rips_name(name.as_mut_ptr(), name.len(), ident, cache_uuid);
        let fd = if name[0] != 0 {
            libc::open(name.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC)
        } else {
            -1
        };
        let mut st: libc::stat = core::mem::zeroed();
        let mut n = 0usize;
        if fd >= 0 && libc::flock(fd, libc::LOCK_SH) == 0 && libc::fstat(fd, &raw mut st) == 0 && st.st_size >= 8 {
            n = (st.st_size as usize / 8).min(TC_PROF_MAX as usize);
            *out = libc::malloc(n * 8).cast();
            if (*out).is_null() || libc::pread(fd, (*out).cast(), n * 8, 0) != (n * 8) as isize {
                libc::free((*out).cast());
                *out = core::ptr::null_mut();
                n = 0;
            }
        }
        if fd >= 0 {
            libc::close(fd);
        }
        let mut ord = [0 as c_char; 1200];
        profile_ord_name(ord.as_mut_ptr(), ord.len(), name.as_ptr());
        if n != 0 && ord[0] != 0 && libc::access(ord.as_ptr(), libc::F_OK) == 0 {
            for e in core::slice::from_raw_parts_mut(*out, n) {
                if *e & TC_PROF_PLAIN != 0 {
                    *e = (*e & !TC_PROF_PLAIN) | TC_PROF_ORDERED;
                }
            }
        }
        n
    }
}

/// Port of C `ocerz_tcache_profile_execs` (src/tcache.c:1984).
///
/// # Safety
///
/// The caller frees the result.
pub unsafe fn tcache_profile_execs(ident: u64) -> *mut c_char {
    if ident == 0 || profile_off() != 0 {
        return core::ptr::null_mut();
    }
    let mut name = [0 as c_char; 1200];
    // SAFETY: buffers of ours.
    unsafe {
        profile_execs_name(name.as_mut_ptr(), name.len(), ident);
        let fd = if name[0] != 0 {
            libc::open(name.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC)
        } else {
            -1
        };
        let mut st: libc::stat = core::mem::zeroed();
        let mut buf: *mut c_char = core::ptr::null_mut();
        if fd >= 0 && libc::fstat(fd, &raw mut st) == 0 && st.st_size > 0 && st.st_size < 64 << 10 {
            buf = libc::malloc(st.st_size as usize + 1).cast();
            if !buf.is_null() {
                let got = libc::pread(fd, buf.cast(), st.st_size as usize, 0);
                *buf.add(if got > 0 { got as usize } else { 0 }) = 0;
            }
        }
        if fd >= 0 {
            libc::close(fd);
        }
        buf
    }
}

/// Port of C `flush_atexit` (src/tcache.c:2003).
extern "C" fn flush_atexit() {
    tcache_flush();
}

/// Port of C `ocerz_tcache_put` (src/tcache.c:2008): a record copied into the buffer; a full buffer goes to the
/// writer thread.
///
/// # Safety
///
/// `rec` null or a whole record.
pub unsafe fn tcache_put(rec: *const TcRecHead) {
    // SAFETY: per the contract.
    unsafe {
        if rec.is_null()
            || u64::from((*rec).size) > TC_REC_MAX
            || !(*rec).size.is_multiple_of(8)
            || ((*rec).size as usize) < size_of::<TcRecHead>()
        {
            return;
        }
        let size = (*rec).size as usize;
        let _g = locked(&G_LOCK);
        if open_store() == 0 || G_FULL.load(Relaxed) != 0 {
            return;
        }
        if G_ZBUF.load(Relaxed).is_null() {
            let zs = compression_encode_scratch_buffer_size(COMPRESSION_LZ4_RAW);
            let z = libc::malloc(TC_REC_MAX as usize).cast::<u8>();
            let o = libc::malloc(TC_OUT_BYTES as usize).cast::<u8>();
            let s = libc::malloc(if zs != 0 { zs } else { 1 }).cast::<u8>();
            if z.is_null() || o.is_null() || s.is_null() {
                libc::free(z.cast());
                return;
            }
            G_OBUF.store(o, Relaxed);
            G_ZSCRATCH.store(s, Relaxed);
            G_ZBUF.store(z, Release);
            libc::atexit(flush_atexit);
        }
        if !G_BUF.load(Relaxed).is_null() && G_BUF_N.load(Relaxed) + size > TC_BUF_BYTES as usize {
            hand_off_locked();
        }
        if G_BUF.load(Relaxed).is_null() {
            G_BUF.store(take_buffer(), Relaxed);
        }
        let buf = G_BUF.load(Relaxed);
        if !buf.is_null() {
            let n = G_BUF_N.load(Relaxed);
            core::ptr::copy_nonoverlapping(rec.cast::<u8>(), buf.add(n), size);
            G_BUF_N.store(n + size, Relaxed);
        }
    }
}

/// Port of C `ocerz_tcache_flush` (src/tcache.c:2041): the profile written and the last buffer handed over; the
/// writer is given up to three seconds to finish.
pub fn tcache_flush() {
    profile_write();
    if G_ZBUF.load(Acquire).is_null() {
        return;
    }
    {
        let _g = locked(&G_LOCK);
        hand_off_locked();
    }
    let mut until = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime(2); the condition and mutex are initialized statics and we hold the mutex.
    unsafe {
        libc::clock_gettime(libc::CLOCK_REALTIME, &raw mut until);
        until.tv_sec += 3;
        let _q = locked(&G_QLOCK);
        while G_QN.load(Relaxed) != 0 || G_BUSY.load(Relaxed) != 0 {
            if libc::pthread_cond_timedwait(G_QDONE.get(), G_QLOCK.get(), &raw const until) != 0 {
                break;
            }
        }
    }
}

/// Port of C `ocerz_tcache_child` (src/tcache.c:2059): a forked child keeps its parent's mappings but not its data
/// file or writer: it drops the buffer and opens a data file of its own on its first write.
pub fn tcache_child() {
    // SAFETY: the locks are reinitialized in the single-threaded child.
    unsafe {
        libc::pthread_mutex_init(G_LOCK.get(), core::ptr::null());
        libc::pthread_mutex_init(G_QLOCK.get(), core::ptr::null());
        libc::pthread_cond_init(G_QWORK.get(), core::ptr::null());
        libc::pthread_cond_init(G_QDONE.get(), core::ptr::null());
        *G_PLOCK.get() = libc::OS_UNFAIR_LOCK_INIT;
    }
    G_WRITER.store(0, Relaxed);
    G_QN.store(0, Relaxed);
    G_BUSY.store(0, Relaxed);
    let dfd = G_DFD.swap(-1, Relaxed);
    if dfd >= 0 {
        // SAFETY: the parent's descriptor, ours to close in the child.
        unsafe { libc::close(dfd) };
    }
    G_BUF_N.store(0, Relaxed);
}

/// libcompression's raw LZ4.
const COMPRESSION_LZ4_RAW: i32 = 0x101;

unsafe extern "C" {
    fn compression_decode_buffer(
        dst: *mut u8,
        dst_size: usize,
        src: *const u8,
        src_size: usize,
        scratch: *mut c_void,
        algorithm: i32,
    ) -> usize;
    fn compression_encode_buffer(
        dst: *mut u8,
        dst_size: usize,
        src: *const u8,
        src_size: usize,
        scratch: *mut c_void,
        algorithm: i32,
    ) -> usize;
    safe fn compression_decode_scratch_buffer_size(algorithm: i32) -> usize;
    safe fn compression_encode_scratch_buffer_size(algorithm: i32) -> usize;
    static environ: *const *const c_char;
}

/// The store's directory, as a Rust string.
fn dir_str() -> String {
    // SAFETY: written once when the store opens, under the store lock, before anything reads it.
    unsafe { crate::util::cs(G_DIR.get().cast()) }.into_owned()
}

/// The OCERZ_ variables that only steer logging, the loader or this cache, left out of the fingerprint.
const ENV_SKIP: &[&[u8]] = &[
    b"OCERZ_TCACHE=",
    b"OCERZ_TCACHE_LOG=",
    b"OCERZ_TCACHE_DIR=",
    b"OCERZ_TCACHE_TRACE=",
    b"OCERZ_TCACHE_NATIVE=",
    b"OCERZ_TCACHE_MAX_MB=",
    b"OCERZ_TCACHE_MIN_FREE_MB=",
    b"OCERZ_GUESTPROF=",
    b"OCERZ_GUESTPROF_PERIOD=",
    b"OCERZ_LOWBASE=",
    b"OCERZ_GUEST_DYLD_INSERT_LIBRARIES=",
    b"OCERZ_PRELOAD_OBJC=",
    b"OCERZ_GUEST_SLIDE=",
    b"OCERZ_NO_TCACHE_PROFILE=",
    b"OCERZ_AOT_NO_EXECS=",
    b"OCERZ_NO_TCACHE_FOLD=",
    b"OCERZ_NO_TCACHE_SLAB=",
    b"OCERZ_NO_TCACHE_WARM=",
    b"OCERZ_NO_CONT_PLACE=",
    b"OCERZ_EXIT_STOP_ALL=",
    b"OCERZ_AOT_NO_PROFILE_IMAGES=",
    b"OCERZ_TCACHE_AHEAD=",
    b"OCERZ_NO_WX_HOLD=",
    b"OCERZ_NO_TCACHE_BATCH=",
    b"OCERZ_NO_TCACHE_ORDSTART=",
    b"OCERZ_NO_TCACHE_PREP=",
    b"OCERZ_NO_TCACHE_KEYS=",
    b"OCERZ_NO_JIT_PREFAULT=",
    b"OCERZ_NO_LAZY_PREFAULT=",
    b"OCERZ_NO_TCACHE_PRISTINE=",
    b"OCERZ_SR_LOG=",
    b"OCERZ_SR_VERIFY=",
    b"OCERZ_SR_HOLD_US=",
    b"OCERZ_NO_MAP_FILES=",
    b"OCERZ_NO_CACHE_HOLDER=",
    b"OCERZ_CACHE_HOLDER_IDLE=",
    b"OCERZ_CACHE_HOLDER_DIR=",
    b"OCERZ_NO_TCACHE_INSTALLER=",
    b"OCERZ_TCACHE_INSTALLER_MIN=",
    b"OCERZ_NO_HW_TSO=",
    b"OCERZ_PRETEND_HW_TSO=",
    b"OCERZ_PRETEND_HW_TSO_REFUSE=",
];

/// The entries of a directory, without the dot files.
fn dir_entries(dir: &str) -> Vec<String> {
    std::fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |d| {
            d.filter_map(Result::ok)
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| !n.starts_with('.'))
                .collect()
        },
    )
}

/// The store's directory for a fingerprint: under OCERZ_TCACHE_DIR, else ~/Library/Caches/ocerz.
fn store_dir_string(fp: u64) -> Option<String> {
    match (
        getenv(c"OCERZ_TCACHE_DIR").filter(|d| !d.is_empty()),
        getenv(c"HOME").filter(|h| !h.is_empty()),
    ) {
        (Some(d), _) => Some(format!("{}/tc-{fp:016x}", d.to_string_lossy())),
        (None, Some(h)) => Some(format!("{}/Library/Caches/ocerz/tc-{fp:016x}", h.to_string_lossy())),
        _ => None,
    }
}

/// A detached thread.
fn spawn_detached_c(f: extern "C" fn(*mut c_void) -> *mut c_void, arg: *mut c_void) -> i32 {
    // SAFETY: pthread attributes on the stack, destroyed after use.
    unsafe {
        let mut t: libc::pthread_t = core::mem::zeroed();
        let mut at: libc::pthread_attr_t = core::mem::zeroed();
        libc::pthread_attr_init(&raw mut at);
        libc::pthread_attr_setdetachstate(&raw mut at, libc::PTHREAD_CREATE_DETACHED);
        let rc = libc::pthread_create(&raw mut t, &raw const at, f, arg);
        libc::pthread_attr_destroy(&raw mut at);
        rc
    }
}

/// A slot of the shared index, accessed atomically.
///
/// # Safety
///
/// The index open; `i` within it.
unsafe fn slot(i: u64) -> (&'static AtomicU64, &'static AtomicU64) {
    // SAFETY: per the contract: every process changes the index with atomic operations alone.
    unsafe {
        let s = G_SLOT.load(Relaxed).add(i as usize);
        (
            AtomicU64::from_ptr(&raw mut (*s).key),
            AtomicU64::from_ptr(&raw mut (*s).loc),
        )
    }
}

/// The JIT's record hook.
type PrepFn = unsafe extern "C" fn(*const TcRecHead, u64) -> *mut c_void;

/// The JIT's hook result destructor.
type DropFn = unsafe extern "C" fn(*mut c_void);

/// The prep hook, if set.
fn prep_fn() -> Option<PrepFn> {
    let p = G_PREP_FN.load(Acquire);
    // SAFETY: only ever a PrepFn or null.
    (!p.is_null()).then(|| unsafe { core::mem::transmute::<*mut (), PrepFn>(p) })
}

/// The drop hook, if set.
fn prep_drop() -> Option<DropFn> {
    let p = G_PREP_DROP.load(Acquire);
    // SAFETY: only ever a DropFn or null.
    (!p.is_null()).then(|| unsafe { core::mem::transmute::<*mut (), DropFn>(p) })
}

/// Drops what the hook made, if anything.
fn drop_prep(prep: *mut c_void) {
    if !prep.is_null()
        && let Some(d) = prep_drop()
    {
        // SAFETY: the JIT's destructor for what its hook made.
        unsafe { d(prep) };
    }
}

/// The warm set's entry `i`.
///
/// # Safety
///
/// `i` below the set's size.
unsafe fn warm(i: usize) -> &'static mut TcWarm {
    // SAFETY: per the contract; `st` is accessed atomically (warm_st).
    unsafe { &mut *G_WARM.load(Acquire).add(i) }
}

/// The warm entry's state: 0 not decoded yet, 1 taken or given up, else the decoded record.
///
/// # Safety
///
/// As warm.
unsafe fn warm_st(i: usize) -> &'static AtomicUsize {
    // SAFETY: per the contract.
    unsafe { AtomicUsize::from_ptr(&raw mut (*G_WARM.load(Acquire).add(i)).st) }
}

/// One more record handed out of the warm set.
fn warm_at_add(d: isize) {
    G_WARM_AT.store(G_WARM_AT.load(Relaxed).wrapping_add_signed(d), Relaxed);
}

/// The hash slot of a key in the warm set (the key's, or the free one where it would go).
///
/// # Safety
///
/// The set built.
unsafe fn warm_slot(key: u64) -> usize {
    let mask = G_WMASK.load(Relaxed);
    let wh = G_WHASH.load(Acquire);
    let mut j = slot_hash(key) as usize & mask;
    // SAFETY: per the contract.
    unsafe {
        while *wh.add(j) != 0 && warm(*wh.add(j) as usize - 1).key != key {
            j = (j + 1) & mask;
        }
    }
    j
}

/// `<profile>.<ext>` beside `<profile>.rips`, or empty.
///
/// # Safety
///
/// `out` writable for `n` bytes; `rips` a C string.
unsafe fn profile_sibling(out: *mut c_char, n: usize, rips: *const c_char, ext: &[u8]) {
    // SAFETY: per the contract.
    unsafe {
        let r = core::ffi::CStr::from_ptr(rips).to_bytes();
        let l = r.len();
        if l < 5 || l + 1 > n || &r[l - 5..] != b".rips" {
            *out = 0;
            return;
        }
        let mut v = r[..l - 5].to_vec();
        v.extend_from_slice(ext);
        crate::util::cbuf_set_raw(out, n, &v);
    }
}

/// The index header's shared counters.
///
/// # Safety
///
/// The index open.
unsafe fn hdr_field(f: fn(*mut TcIdxHdr) -> *mut u64) -> &'static AtomicU64 {
    // SAFETY: per the contract: the header is shared and changed atomically.
    unsafe { AtomicU64::from_ptr(f(G_HDR.load(Acquire))) }
}

/// The writer queue.
fn queue() -> &'static mut [GqT; 4] {
    // SAFETY: only touched under the queue lock.
    unsafe { &mut *G_Q.get() }
}

/// The profiles directory, or a file in it.
fn profile_path_string(leaf: Option<&str>) -> Option<String> {
    let tail = leaf.map_or(String::new(), |l| format!("/{l}"));
    match (
        getenv(c"OCERZ_TCACHE_DIR").filter(|d| !d.is_empty()),
        getenv(c"HOME").filter(|h| !h.is_empty()),
    ) {
        (Some(d), _) => Some(format!("{}/profiles{tail}", d.to_string_lossy())),
        (None, Some(h)) => Some(format!("{}/Library/Caches/ocerz/profiles{tail}", h.to_string_lossy())),
        _ => None,
    }
}

/// Writes a profile file name, or an empty one.
///
/// # Safety
///
/// `out` writable for `n` bytes.
unsafe fn profile_name_into(out: *mut c_char, n: usize, leaf: &str) {
    // SAFETY: per the contract.
    unsafe {
        match profile_path_string(Some(leaf)) {
            Some(s) => crate::util::cbuf_set_raw(out, n, s.as_bytes()),
            None => *out = 0,
        }
    }
}

/// Whether `buf` (starting with a newline) holds `path` as a whole line.
fn has_line(buf: &[u8], path: &[u8]) -> bool {
    let pl = path.len();
    buf.windows(pl + 2)
        .any(|w| w[0] == b'\n' && &w[1..=pl] == path && w[pl + 1] == b'\n')
}

/// The profile lock (an os_unfair_lock, as in C), held until dropped.
struct PLock;

impl PLock {
    fn new() -> Self {
        // SAFETY: an initialized static lock.
        unsafe { libc::os_unfair_lock_lock(G_PLOCK.get()) };
        PLock
    }
}

impl Drop for PLock {
    fn drop(&mut self) {
        // SAFETY: held by this thread.
        unsafe { libc::os_unfair_lock_unlock(G_PLOCK.get()) };
    }
}

/// The profile's rips path, as a C string pointer.
fn prips() -> *mut c_char {
    G_PRIPS.get().cast()
}

/// Whether a profile is open.
fn prips_set() -> bool {
    // SAFETY: the first byte of the path buffer.
    unsafe { *prips() != 0 }
}
