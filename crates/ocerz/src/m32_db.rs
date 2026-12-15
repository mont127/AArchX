//! m32's i386 API database (runtime/apis32/macos/<version>/<leaf>.api, written by
//! tools/sdkgen.sh --guest i386).  Records:
//!
//!     fn32 <export> <host symbol> <guest notation> <host notation>
//!     data32 <export> <host symbol> <guest size> <host size> ptr|int|blob
//!     bad32 <export> <reason>
//!
//! A library's file is read the first time something is looked up in it and kept for the life of the process.
//! i386 import names carry variant suffixes the x86_64 export list does not ($UNIX2003, $INODE64, $DARWIN_EXTSN,
//! $NOCANCEL): lookups strip everything from the first '$'.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `M32_DB_FN`.
pub const M32_DB_FN: u32 = 1;

/// C `M32_DB_DATA`.
pub const M32_DB_DATA: u32 = 2;

/// C `M32_DB_BAD`.
pub const M32_DB_BAD: u32 = 3;

/// C `M32DbRec` (m32_db.h:9).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32DbRec {
    pub kind: i32,
    pub name: *mut c_char,
    pub host_symbol: *mut c_char,
    pub guest: *mut c_char,
    pub host: *mut c_char,
    pub guest_size: i32,
    pub host_size: i32,
    pub data_kind: *mut c_char,
    pub reason: *mut c_char,
    pub variant: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(M32DbRec, kind) == 0);
    assert!(core::mem::offset_of!(M32DbRec, name) == 8);
    assert!(core::mem::offset_of!(M32DbRec, host_symbol) == 16);
    assert!(core::mem::offset_of!(M32DbRec, guest) == 24);
    assert!(core::mem::offset_of!(M32DbRec, host) == 32);
    assert!(core::mem::offset_of!(M32DbRec, guest_size) == 40);
    assert!(core::mem::offset_of!(M32DbRec, host_size) == 44);
    assert!(core::mem::offset_of!(M32DbRec, data_kind) == 48);
    assert!(core::mem::offset_of!(M32DbRec, reason) == 56);
    assert!(core::mem::offset_of!(M32DbRec, variant) == 64);
    assert!(core::mem::size_of::<M32DbRec>() == 72);
    assert!(core::mem::align_of::<M32DbRec>() == 8);
};

impl Default for M32DbRec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `Lib` (m32_db.c:25).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Lib {
    pub next: *mut Lib,
    pub leaf: [c_char; 256],
    pub recs: *mut M32DbRec,
    pub n: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(Lib, next) == 0);
    assert!(core::mem::offset_of!(Lib, leaf) == 8);
    assert!(core::mem::offset_of!(Lib, recs) == 264);
    assert!(core::mem::offset_of!(Lib, n) == 272);
    assert!(core::mem::size_of::<Lib>() == 280);
    assert!(core::mem::align_of::<Lib>() == 8);
};

impl Default for Lib {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Lib * g_libs` (src/m32_db.c:32).
static G_LIBS: core::sync::atomic::AtomicPtr<Lib> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static char[1024] g_dir` (src/m32_db.c:33).
static G_DIR: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_dir_chosen` (src/m32_db.c:34).
static G_DIR_CHOSEN: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/m32_db.c:35
/// C `static pthread_mutex_t g_lock` (src/m32_db.c:35).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `choose_dir` (src/m32_db.c:37).
fn choose_dir() {
    todo!("port choose_dir")
}

/// Port of C `m32_db_dir` (src/m32_db.c:72).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_db_dir() -> *const c_char {
    todo!("port m32_db_dir")
}

/// Port of C `cmp_rec` (src/m32_db.c:80).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cmp_rec(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_rec")
}

/// Port of C `load_lib` (src/m32_db.c:85).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn load_lib(leaf: *const c_char) -> *mut Lib {
    todo!("port load_lib")
}

/// Port of C `find` (src/m32_db.c:141).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find(l: *mut Lib, name: *const c_char) -> *const M32DbRec {
    todo!("port find")
}

// TODO(port): initializer at src/m32_db.c:148
/// C `static const char *const[8] g_fallback` (src/m32_db.c:148).
static G_FALLBACK: crate::util::RacyCell<[*const c_char; 8]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_db_lookup` (src/m32_db.c:151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_db_lookup(install_name: *const c_char, symbol: *const c_char, out: *mut M32DbRec) -> i32 {
    todo!("port m32_db_lookup")
}
