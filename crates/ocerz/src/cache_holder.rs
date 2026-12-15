//! The cache holder.  Mapping the x86_64 shared cache's files costs a launch 0.05 ms while some other process has
//! them mapped and 1.5-4 ms once none has (a busy Mac: the kernel builds each file's memory object anew), where
//! Rosetta's shared region costs a launch nothing: uname -m 11.6 ms against 8.7, perl -e 1 15.3 against 12.0.  So a
//! cache-mode launch sees that a holder runs: `ocerz -hold-cache`, a process that maps every file of the cache
//! read-only, touches none of their pages, and exits once no launch has come for ten minutes or the cache's file
//! is not the one it holds any more.  It holds the translation cache's store too, its index and its data files,
//! whose 64 MB index alone costs a launch 0.25-0.4 ms to map when nothing else has it: every 30 seconds it maps
//! the files that came since and lets go of those deleted or replaced, so a store emptied for space is not kept
//! on the disk.  It keeps a lock on a file in the user's temporary directory named for the cache's UUID and the
//! store's path, which a launch tries: held means a holder runs, and the launch only sets the file's time, which
//! is how the holder knows launches still come; free means none does, and the launch starts one.  The holder is
//! never the launch's child, or a guest waiting for all its children would wait ten minutes for it: the launch
//! spawns a first process, which forks the holder off in a session of its own and exits, and reaps that one at
//! once.  OCERZ_NO_CACHE_HOLDER=1 starts none (the tests set it), OCERZ_CACHE_HOLDER_IDLE=<seconds> is how long
//! a holder waits for a launch (600), OCERZ_CACHE_HOLDER_DIR=<dir> puts its lock there and not in the user's
//! temporary directory.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `HOLDER_STEM` (src/cache_holder.c:41).
const HOLDER_STEM: &core::ffi::CStr = c"dyld_shared_cache_x86_64";

/// C `HOLDER_MAX_FILES` (src/cache_holder.c:42).
const HOLDER_MAX_FILES: u64 = 16u64;

/// Port of C `holder_lock_path` (src/cache_holder.c:44).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn holder_lock_path(uuid: *const u8, store: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port holder_lock_path")
}

/// Port of C `ocerz_cache_holder_note` (src/cache_holder.c:62).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_holder_note(uuid: *const u8, dir: *const c_char) {
    todo!("port ocerz_cache_holder_note")
}

/// C `HeldFile` (cache_holder.c:115).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HeldFile {
    pub dev: i32,
    pub ino: u64,
    pub p: *mut c_void,
    pub len: usize,
    pub name: [c_char; 24],
}

const _: () = {
    assert!(core::mem::offset_of!(HeldFile, dev) == 0);
    assert!(core::mem::offset_of!(HeldFile, ino) == 8);
    assert!(core::mem::offset_of!(HeldFile, p) == 16);
    assert!(core::mem::offset_of!(HeldFile, len) == 24);
    assert!(core::mem::offset_of!(HeldFile, name) == 32);
    assert!(core::mem::size_of::<HeldFile>() == 56);
    assert!(core::mem::align_of::<HeldFile>() == 8);
};

impl Default for HeldFile {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static HeldFile * g_held` (src/cache_holder.c:116).
static G_HELD: core::sync::atomic::AtomicPtr<HeldFile> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_nheld` (src/cache_holder.c:117).
static G_NHELD: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_capheld` (src/cache_holder.c:117).
static G_CAPHELD: AtomicUsize = AtomicUsize::new(0);

/// Port of C `held_map` (src/cache_holder.c:119).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn held_map(path: *const c_char, name: *const c_char) -> i32 {
    todo!("port held_map")
}

/// Port of C `held_store` (src/cache_holder.c:158).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn held_store(store: *const c_char) {
    todo!("port held_store")
}

/// Port of C `ocerz_cache_holder_main` (src/cache_holder.c:184).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cache_holder_main(argc: i32, argv: *mut *mut c_char) -> i32 {
    todo!("port ocerz_cache_holder_main")
}
