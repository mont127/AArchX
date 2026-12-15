//! Apple's layout of std::ofstream and std::fstream, on the runtime's GCC libstdc++ (include/ocerz/m32_image.h).
//!
//! Programs built for i386 with Apple's GCC 4 put a file stream's basic_filebuf on an 8-byte boundary, as Apple's
//! libstdc++.6.dylib did: an ofstream's filebuf at 8 and its basic_ios virtual base at 0x20c, where the GCC 15
//! libstdc++ in runtime/guest32 (tools/fetch_guest32_cxx.sh) has them at 4 and 0x208, as clang lays them out too.  An
//! ifstream comes out the same either way, its istream's gcount word ending at 8.  Such a program builds a stream
//! with inline code at its own offsets and then reaches the basic_ios through the library's vtable: Armagetron
//! Advanced's config save found its ios 4 bytes early, took the locale there for the tied stream and called flush
//! through it.
//!
//! So the library gets Apple's layout for basic_ofstream and basic_fstream, of char and of wchar_t.  Once it is bound,
//! the offsets in their vtables and construction vtables (the virtual base offset, and the ios's offset to top and
//! vcall offset), found through their VTTs, move by 4.  The members that use the filebuf's or the ios's offset
//! directly are answered here: the constructors (default and from a file name), the destructors (the library's D0
//! and thunks reach D1 through their stubs), open, close, is_open and rdbuf.  The work itself is the library's
//! (basic_ios, basic_ostream or basic_iostream, basic_filebuf), called with m32_call.  A failed open or close sets the
//! state as basic_ios::clear does and, when exceptions() asks for it, continues in __throw_ios_failure in place of
//! the call, so the exception unwinds straight into the program.  The C++11 members (move, swap, the string
//! overloads) keep GCC 15's code: nothing built for Apple's library calls them.  OCERZ_NO_M32_APPLE_FSTREAM=1 leaves
//! the library as it is.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cpu::Cpu;
use crate::m32_image::M32Image;
use crate::vm::Vm;

/// C `IOS_EXCEPTIONS` (src/m32_fstream.c:32).
const IOS_EXCEPTIONS: u64 = 0x10u64;

/// C `IOS_STATE` (src/m32_fstream.c:33).
const IOS_STATE: u64 = 0x14u64;

/// C `FAILBIT` (src/m32_fstream.c:34).
const FAILBIT: u64 = 4u64;

/// C `BADBIT` (src/m32_fstream.c:35).
const BADBIT: u64 = 1u64;

/// C `OPENMODE_OUT` (src/m32_fstream.c:36).
const OPENMODE_OUT: u64 = 16u64;

/// C `OP_C1` (src/m32_fstream.c).
const OP_C1: i64 = 0;

/// C `OP_C2` (src/m32_fstream.c).
const OP_C2: i64 = 1;

/// C `OP_C1_NAME` (src/m32_fstream.c).
const OP_C1_NAME: i64 = 2;

/// C `OP_C2_NAME` (src/m32_fstream.c).
const OP_C2_NAME: i64 = 3;

/// C `OP_D1` (src/m32_fstream.c).
const OP_D1: i64 = 4;

/// C `OP_D2` (src/m32_fstream.c).
const OP_D2: i64 = 5;

/// C `OP_D4` (src/m32_fstream.c).
const OP_D4: i64 = 6;

/// C `OP_OPEN` (src/m32_fstream.c).
const OP_OPEN: i64 = 7;

/// C `OP_CLOSE` (src/m32_fstream.c).
const OP_CLOSE: i64 = 8;

/// C `OP_IS_OPEN` (src/m32_fstream.c).
const OP_IS_OPEN: i64 = 9;

/// C `OP_IS_OPEN_CONST` (src/m32_fstream.c).
const OP_IS_OPEN_CONST: i64 = 10;

/// C `OP_RDBUF` (src/m32_fstream.c).
const OP_RDBUF: i64 = 11;

/// C `NOPS` (src/m32_fstream.c).
const NOPS: i64 = 12;

// TODO(port): initializer at src/m32_fstream.c:40
/// C `static const char *const[12] g_ops` (src/m32_fstream.c:40).
static G_OPS: crate::util::RacyCell<[*const c_char; 12]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 12]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `H_IOS_C2` (src/m32_fstream.c).
const H_IOS_C2: i64 = 0;

/// C `H_IOS_D2` (src/m32_fstream.c).
const H_IOS_D2: i64 = 1;

/// C `H_INIT` (src/m32_fstream.c).
const H_INIT: i64 = 2;

/// C `H_BASE_C2` (src/m32_fstream.c).
const H_BASE_C2: i64 = 3;

/// C `H_BASE_D2` (src/m32_fstream.c).
const H_BASE_D2: i64 = 4;

/// C `H_FB_C1` (src/m32_fstream.c).
const H_FB_C1: i64 = 5;

/// C `H_FB_D1` (src/m32_fstream.c).
const H_FB_D1: i64 = 6;

/// C `H_FB_OPEN` (src/m32_fstream.c).
const H_FB_OPEN: i64 = 7;

/// C `H_FB_CLOSE` (src/m32_fstream.c).
const H_FB_CLOSE: i64 = 8;

/// C `H_FB_IS_OPEN` (src/m32_fstream.c).
const H_FB_IS_OPEN: i64 = 9;

/// C `NHELP` (src/m32_fstream.c).
const NHELP: i64 = 10;

// TODO(port): initializer at src/m32_fstream.c:48
/// C `static const char *const[10] g_helpers` (src/m32_fstream.c:48).
static G_HELPERS: crate::util::RacyCell<[*const c_char; 10]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 10]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `FsClass` (m32_fstream.c:56).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FsClass {
    pub cls: *const c_char,
    pub ch: c_char,
    pub fstream: i32,
    pub ios_gcc: u32,
    pub base_c2: *const c_char,
    pub base_d2: *const c_char,
    pub tt: u32,
    pub fn_: [u32; 10],
    pub trap: [u32; 12],
}

const _: () = {
    assert!(core::mem::offset_of!(FsClass, cls) == 0);
    assert!(core::mem::offset_of!(FsClass, ch) == 8);
    assert!(core::mem::offset_of!(FsClass, fstream) == 12);
    assert!(core::mem::offset_of!(FsClass, ios_gcc) == 16);
    assert!(core::mem::offset_of!(FsClass, base_c2) == 24);
    assert!(core::mem::offset_of!(FsClass, base_d2) == 32);
    assert!(core::mem::offset_of!(FsClass, tt) == 40);
    assert!(core::mem::offset_of!(FsClass, fn_) == 44);
    assert!(core::mem::offset_of!(FsClass, trap) == 84);
    assert!(core::mem::size_of::<FsClass>() == 136);
    assert!(core::mem::align_of::<FsClass>() == 8);
};

impl Default for FsClass {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_fstream.c:65
/// C `static FsClass[4] g_cls` (src/m32_fstream.c:65).
static G_CLS: crate::util::RacyCell<[FsClass; 4]> =
    // SAFETY: all-zero bytes are a valid `[FsClass; 4]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): C macro NCLS = ( ( int ) ( sizeof g_cls / sizeof g_cls [ 0 ] ) ) (src/m32_fstream.c:73)

/// C `UNCHECKED` (src/m32_fstream.c).
const UNCHECKED: i64 = 0;

/// C `CHECKING` (src/m32_fstream.c).
const CHECKING: i64 = 1;

/// C `READY` (src/m32_fstream.c).
const READY: i64 = 2;

/// C `OFF` (src/m32_fstream.c).
const OFF: i64 = 3;

/// C `static int g_state` (src/m32_fstream.c:76).
static G_STATE: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/m32_fstream.c:77
/// C `static pthread_mutex_t g_lock` (src/m32_fstream.c:77).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t g_throw` (src/m32_fstream.c:78).
static G_THROW: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_throw_what` (src/m32_fstream.c:78).
static G_THROW_WHAT: AtomicU32 = AtomicU32::new(0);

/// Port of C `fb_off` (src/m32_fstream.c:80).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fb_off(c: *const FsClass) -> u32 {
    todo!("port fb_off")
}

/// Port of C `ios_off` (src/m32_fstream.c:81).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ios_off(c: *const FsClass) -> u32 {
    todo!("port ios_off")
}

/// Port of C `streambuf_off` (src/m32_fstream.c:82).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn streambuf_off(c: *const FsClass) -> u32 {
    todo!("port streambuf_off")
}

/// Port of C `vtt_ios` (src/m32_fstream.c:83).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vtt_ios(c: *const FsClass) -> i32 {
    todo!("port vtt_ios")
}

/// Port of C `helper` (src/m32_fstream.c:85).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn helper(img: *mut M32Image, pattern: *const c_char, ch: c_char) -> u32 {
    todo!("port helper")
}

/// Port of C `check` (src/m32_fstream.c:96).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn check(img: *mut M32Image) -> *const c_char {
    todo!("port check")
}

/// Port of C `ready` (src/m32_fstream.c:126).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ready(img: *mut M32Image) -> i32 {
    todo!("port ready")
}

/// Port of C `m32_fstream_symbol` (src/m32_fstream.c:139).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_fstream_symbol(img: *mut M32Image, name: *const c_char) -> u32 {
    todo!("port m32_fstream_symbol")
}

/// Port of C `move_offset` (src/m32_fstream.c:165).
fn move_offset(at: u32, ios: u32) {
    todo!("port move_offset")
}

/// Port of C `m32_fstream_fixup` (src/m32_fstream.c:185).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_fstream_fixup(img: *mut M32Image) {
    todo!("port m32_fstream_fixup")
}

/// Port of C `call` (src/m32_fstream.c:204).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn call(vm: *mut Vm, fn_: u32, n: i32, a0: u32, a1: u32, a2: u32) -> u32 {
    todo!("port call")
}

/// Port of C `ios_of` (src/m32_fstream.c:211).
fn ios_of(self_: u32) -> u32 {
    todo!("port ios_of")
}

/// Port of C `set_vptrs` (src/m32_fstream.c:214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_vptrs(c: *const FsClass, self_: u32, vtt: u32) {
    todo!("port set_vptrs")
}

/// Port of C `construct` (src/m32_fstream.c:224).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn construct(vm: *mut Vm, c: *const FsClass, self_: u32, vtt: u32, complete: i32) {
    todo!("port construct")
}

/// Port of C `destroy` (src/m32_fstream.c:237).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn destroy(vm: *mut Vm, c: *const FsClass, self_: u32, flags: u32, vtt: u32) {
    todo!("port destroy")
}

// TODO(port): C function-like macro `RET` at src/m32_fstream.c:248

/// Port of C `clear_and_return` (src/m32_fstream.c:251).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn clear_and_return(cpu: *mut Cpu, c: *const FsClass, ios: u32, state: u32) -> i32 {
    todo!("port clear_and_return")
}

/// Port of C `open_and_return` (src/m32_fstream.c:263).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn open_and_return(vm: *mut Vm, cpu: *mut Cpu, c: *const FsClass, self_: u32, name: u32, mode: u32) -> i32 {
    todo!("port open_and_return")
}

/// Port of C `sp_fstream` (src/m32_fstream.c:271).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fstream(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fstream")
}
