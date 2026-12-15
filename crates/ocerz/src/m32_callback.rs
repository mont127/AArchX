//! Calls into i386 guest code (include/ocerz/m32.h).
//!
//! m32_call runs a guest function with 32-bit arguments on the calling thread's guest cpu (loader work: initializers,
//! atexit handlers).  m32_callback turns a guest function pointer handed to a host function into something the host
//! can call: a slot of AArchX's callback bank reserved for m32, whose dispatcher reads the arm64 arguments by the
//! host notation, converts them to i386 cdecl words by the guest notation, runs the guest function and converts its
//! EAX / EDX:EAX / ST0 result back.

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
use crate::m32_sig::M32Sig;
use crate::m32_sig::M32Type;
use crate::vm::Vm;

/// C `M32Cb` (m32_callback.c:23).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Cb {
    pub fn_: u32,
    pub g: *mut M32Sig,
    pub h: *mut M32Sig,
    pub gnote: *mut c_char,
    pub hnote: *mut c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Cb, fn_) == 0);
    assert!(core::mem::offset_of!(M32Cb, g) == 8);
    assert!(core::mem::offset_of!(M32Cb, h) == 16);
    assert!(core::mem::offset_of!(M32Cb, gnote) == 24);
    assert!(core::mem::offset_of!(M32Cb, hnote) == 32);
    assert!(core::mem::size_of::<M32Cb>() == 40);
    assert!(core::mem::align_of::<M32Cb>() == 8);
};

impl Default for M32Cb {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_callback.c:29
/// C `static pthread_mutex_t g_lock` (src/m32_callback.c:29).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static M32Cb *[65536] g_cbs` (src/m32_callback.c:30).
static G_CBS: crate::util::RacyCell<[*mut M32Cb; 65536]> =
    // SAFETY: all-zero bytes are a valid `[*mut M32Cb; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_callback.c:31:8) * g_known` (src/m32_callback.c:31).
static G_KNOWN: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_nknown` (src/m32_callback.c:32).
static G_NKNOWN: AtomicI32 = AtomicI32::new(0);

/// C `static int g_capknown` (src/m32_callback.c:32).
static G_CAPKNOWN: AtomicI32 = AtomicI32::new(0);

/// C `int m32_started`.
pub static M32_STARTED: AtomicI32 = AtomicI32::new(0);

/// Port of C `guest_cpu` (src/m32_callback.c:37).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_cpu(vm: *mut Vm) -> *mut Cpu {
    todo!("port guest_cpu")
}

/// Port of C `m32_thread_attach` (src/m32_callback.c:48).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_thread_attach(vm: *mut Vm) -> *mut Cpu {
    todo!("port m32_thread_attach")
}

/// Port of C `m32_call` (src/m32_callback.c:59).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_call(vm: *mut Vm, fn_: u32, args: *const u32, nargs: i32, edx: *mut u32, st0: *mut f64) -> u32 {
    todo!("port m32_call")
}

/// C `HostArgs` (m32_callback.c:84).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostArgs {
    pub x: *const u64,
    pub v: *const u64,
    pub stack: *const u8,
    pub nx: i32,
    pub nv: i32,
    pub sp: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(HostArgs, x) == 0);
    assert!(core::mem::offset_of!(HostArgs, v) == 8);
    assert!(core::mem::offset_of!(HostArgs, stack) == 16);
    assert!(core::mem::offset_of!(HostArgs, nx) == 24);
    assert!(core::mem::offset_of!(HostArgs, nv) == 28);
    assert!(core::mem::offset_of!(HostArgs, sp) == 32);
    assert!(core::mem::size_of::<HostArgs>() == 40);
    assert!(core::mem::align_of::<HostArgs>() == 8);
};

impl Default for HostArgs {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `take_stack` (src/m32_callback.c:86).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn take_stack(a: *mut HostArgs, size: u32, align: u32) -> u64 {
    todo!("port take_stack")
}

/// Port of C `take_struct` (src/m32_callback.c:95).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn take_struct(a: *mut HostArgs, t: *const M32Type, buf: *mut u8) {
    todo!("port take_struct")
}

/// C `CB_UNWRITTEN` (src/m32_callback.c:128).
const CB_UNWRITTEN: u64 = 0x57524945u64;

/// C `CbOut` (m32_callback.c:130).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CbOut {
    pub cls: c_char,
    pub guest: u32,
    pub host: *mut c_void,
    pub g: *const M32Type,
    pub h: *const M32Type,
}

const _: () = {
    assert!(core::mem::offset_of!(CbOut, cls) == 0);
    assert!(core::mem::offset_of!(CbOut, guest) == 4);
    assert!(core::mem::offset_of!(CbOut, host) == 8);
    assert!(core::mem::offset_of!(CbOut, g) == 16);
    assert!(core::mem::offset_of!(CbOut, h) == 24);
    assert!(core::mem::size_of::<CbOut>() == 32);
    assert!(core::mem::align_of::<CbOut>() == 8);
};

impl Default for CbOut {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `out_in` (src/m32_callback.c:132).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn out_in(ga: *const M32Type, ha: *const M32Type, host: *mut c_void, o: *mut CbOut) -> u32 {
    todo!("port out_in")
}

/// Port of C `out_back` (src/m32_callback.c:155).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn out_back(o: *const CbOut, gnote: *const c_char) {
    todo!("port out_back")
}

/// Port of C `dispatch` (src/m32_callback.c:172).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dispatch(
    slot: u32,
    x: *const u64,
    v: *const u64,
    stack: *const u8,
    x8: *mut c_void,
    out_x: *mut u64,
    out_v: *mut u64,
) {
    todo!("port dispatch")
}

/// Port of C `m32_callback` (src/m32_callback.c:288).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_callback(guest_fn: u32, guest_sig: *const c_char, host_sig: *const c_char) -> *mut c_void {
    todo!("port m32_callback")
}
