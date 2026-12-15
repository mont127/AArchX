//! Objective-C type encodings for m32 (include/ocerz/m32_objc.h).
//!
//! m32_encoding_notation turns an encoding ("v24@0:4{_NSRect={_NSPoint=ff}{_NSSize=ff}}8") into m32's notation
//! ("v(@:{ffff})") for either side: the letters mean the same on i386 and arm64 except that 'l' is always a 32-bit
//! long in an encoding (LP64 spells long 'q'), which is what makes the two encodings of one method pair up.
//!
//! m32_objc_guest_encoding answers the i386 encoding of a host class's method from runtime/apis32's .objc32 files
//! (sdkgen --guest i386): the class, its superclasses, then their protocols.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// Port of C `skip_quals` (src/m32_objc_types.c:22).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn skip_quals(e: *const c_char) -> *const c_char {
    todo!("port skip_quals")
}

/// Port of C `skip_digits` (src/m32_objc_types.c:29).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn skip_digits(e: *const c_char) -> *const c_char {
    todo!("port skip_digits")
}

/// Port of C `one` (src/m32_objc_types.c:37).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn one(e: *const c_char, out: *mut c_char, o: *mut usize, n: usize, in_struct: i32) -> *const c_char {
    todo!("port one")
}

// TODO(port): C macro PUT = ( c ) do { if ( * o + 1 >= n ) return NULL ; out [ ( * o ) ++ ] = ( c ) ; } while ( 0 ) (src/m32_objc_types.c:40)

/// Port of C `m32_encoding_notation` (src/m32_objc_types.c:133).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_encoding_notation(enc: *const c_char, guest: i32, out: *mut c_char, n: usize) -> i32 {
    todo!("port m32_encoding_notation")
}

/// Port of C `plain_id_ptr` (src/m32_objc_types.c:151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn plain_id_ptr(e: *const c_char) -> i32 {
    todo!("port plain_id_ptr")
}

/// Port of C `struct_ptr` (src/m32_objc_types.c:161).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn struct_ptr(e: *const c_char, out: *mut c_char, n: usize) -> c_char {
    todo!("port struct_ptr")
}

/// Port of C `m32_notation_pointers` (src/m32_objc_types.c:177).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_notation_pointers(
    sel: *const c_char,
    genc: *const c_char,
    henc: *const c_char,
    gn: *mut c_char,
    gsize: usize,
    hn: *mut c_char,
    hsize: usize,
) -> i32 {
    todo!("port m32_notation_pointers")
}

/// C `Rec` (m32_objc_types.c:235).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Rec {
    pub key: *mut c_char,
    pub enc: *mut c_char,
    pub variadic: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(Rec, key) == 0);
    assert!(core::mem::offset_of!(Rec, enc) == 8);
    assert!(core::mem::offset_of!(Rec, variadic) == 16);
    assert!(core::mem::size_of::<Rec>() == 24);
    assert!(core::mem::align_of::<Rec>() == 8);
};

impl Default for Rec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Rec * g_recs` (src/m32_objc_types.c:236).
static G_RECS: core::sync::atomic::AtomicPtr<Rec> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_n` (src/m32_objc_types.c:237).
static G_N: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_cap` (src/m32_objc_types.c:237).
static G_CAP: AtomicUsize = AtomicUsize::new(0);

/// C `static int g_loaded` (src/m32_objc_types.c:238).
static G_LOADED: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/m32_objc_types.c:239
/// C `static pthread_mutex_t g_lock` (src/m32_objc_types.c:239).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `cmp_rec` (src/m32_objc_types.c:241).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cmp_rec(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_rec")
}

/// Port of C `load` (src/m32_objc_types.c:243).
fn load() {
    todo!("port load")
}

thread_local! {
    /// C `static __thread int t_variadic` (src/m32_objc_types.c:302).
    static T_VARIADIC: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// Port of C `find` (src/m32_objc_types.c:304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find(cls: *const c_char, kind: c_char, sel: *const c_char) -> *const c_char {
    todo!("port find")
}

/// Port of C `m32_objc_last_variadic` (src/m32_objc_types.c:315).
pub fn m32_objc_last_variadic() -> i32 {
    todo!("port m32_objc_last_variadic")
}

// TODO(port): initializer at src/m32_objc_types.c:323
/// C `static const char *const[3] g_mask_selectors` (src/m32_objc_types.c:323).
static G_MASK_SELECTORS: crate::util::RacyCell<[*const c_char; 3]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `drift` (src/m32_objc_types.c:325).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn drift(sel: *const c_char, enc: *const c_char) -> *const c_char {
    todo!("port drift")
}

/// C `EncHit` (m32_objc_types.c:347).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct EncHit {
    pub cls: *mut c_void,
    pub sel: *const c_char,
    pub enc: *const c_char,
    pub is_class: i32,
    pub variadic: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(EncHit, cls) == 0);
    assert!(core::mem::offset_of!(EncHit, sel) == 8);
    assert!(core::mem::offset_of!(EncHit, enc) == 16);
    assert!(core::mem::offset_of!(EncHit, is_class) == 24);
    assert!(core::mem::offset_of!(EncHit, variadic) == 28);
    assert!(core::mem::size_of::<EncHit>() == 32);
    assert!(core::mem::align_of::<EncHit>() == 8);
};

impl Default for EncHit {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `ENC_CACHE` (src/m32_objc_types.c:348).
const ENC_CACHE: u64 = 256u64;

thread_local! {
    /// C `static __thread EncHit[256] t_enc` (src/m32_objc_types.c:349).
    static T_ENC: core::cell::RefCell<[EncHit; 256]> = const { core::cell::RefCell::new(unsafe { core::mem::zeroed() }) };
}

/// Port of C `m32_objc_guest_encoding` (src/m32_objc_types.c:351).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_objc_guest_encoding(host_cls: *mut c_void, sel: *const c_char, is_class: i32) -> *const c_char {
    todo!("port m32_objc_guest_encoding")
}

/// Port of C `guest_encoding` (src/m32_objc_types.c:368).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_encoding(host_cls: *mut c_void, sel: *const c_char, is_class: i32) -> *const c_char {
    todo!("port guest_encoding")
}
