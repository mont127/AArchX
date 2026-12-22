//! Running an i386 Mach-O program (include/ocerz/m32.h).
//!
//! m32_run reserves the 4 GB window, loads the program, builds the initial stack the way the kernel and dyld leave
//! it, starts a 32-bit cpu and runs it.  An LC_MAIN program starts at main with dyld's frame (argc, argv, envp,
//! apple) and returns into the M32_ID_EXIT trap; an LC_UNIXTHREAD program starts at its own start routine with argc
//! at the stack pointer.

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
use crate::m32_sig::M32Sig;
use crate::vm::Vm;

/// C `M32_LEAF_I32`.
pub const M32_LEAF_I32: u32 = 0;

/// C `M32_LEAF_I64`.
pub const M32_LEAF_I64: u32 = 1;

/// C `M32_LEAF_ARG0`.
pub const M32_LEAF_ARG0: u32 = 2;

/// C `M32_LEAF_VOID`.
pub const M32_LEAF_VOID: u32 = 3;

/// C `M32_GL_NONE`.
pub const M32_GL_NONE: u32 = 0;

/// C `M32_GL_ARRAY`.
pub const M32_GL_ARRAY: u32 = 1;

/// C `M32_GL_ELEMENT`.
pub const M32_GL_ELEMENT: u32 = 2;

/// C `M32_GL_BIND`.
pub const M32_GL_BIND: u32 = 3;

/// C `M32_GL_BIND_VAO`.
pub const M32_GL_BIND_VAO: u32 = 4;

/// C `M32_EX_UNRESOLVED`.
pub const M32_EX_UNRESOLVED: u32 = 0;

/// C `M32_EX_SPECIAL`.
pub const M32_EX_SPECIAL: u32 = 1;

/// C `M32_EX_FN`.
pub const M32_EX_FN: u32 = 2;

/// C `M32_EX_BAD`.
pub const M32_EX_BAD: u32 = 3;

/// C `M32_EX_DATA`.
pub const M32_EX_DATA: u32 = 4;

/// C `M32_WINDOW`.
pub const M32_WINDOW: u64 = 0x100000000u64;

/// C `M32_CS`.
pub const M32_CS: u64 = 0x0fu64;

/// C `M32_HANDLE_LO`.
pub const M32_HANDLE_LO: u64 = 0xE0000000u64;

/// C `M32_HANDLE_HI`.
pub const M32_HANDLE_HI: u64 = 0xF0000000u64;

/// C `M32_TOP_LO`.
pub const M32_TOP_LO: u64 = 0xF0000000u64;

/// C `M32_WINE_FLOOR`.
pub const M32_WINE_FLOOR: u64 = 0x82000000u64;

// TODO(port): C macro M32_ID_SENTINEL = 0xfff0

// TODO(port): C macro M32_ID_EXIT = 0xfff4

// TODO(port): C macro M32_ID_TLV = 0xfff8

// TODO(port): C macro M32_ID_DYLD = 0xfffc

// TODO(port): C macro M32_ID_SIGRETURN = 0xffec

/// C `M32_ID_FIRST`.
pub const M32_ID_FIRST: u64 = 0x0010u64;

/// C `M32_ID_LIMIT`.
pub const M32_ID_LIMIT: u64 = 0xfff0;

/// C `M32_TSD_KEYS`.
pub const M32_TSD_KEYS: u64 = 768u64;

/// C typedef `M32Special`.
pub type M32Special = Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32>;

/// C `M32SpecialEntry` (m32.h:36).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32SpecialEntry {
    pub name: *const c_char,
    pub fn_: M32Special,
}

// SAFETY: entries live in static tables and point only at static, immutable data.
unsafe impl Sync for M32SpecialEntry {}

const _: () = {
    assert!(core::mem::offset_of!(M32SpecialEntry, name) == 0);
    assert!(core::mem::offset_of!(M32SpecialEntry, fn_) == 8);
    assert!(core::mem::size_of::<M32SpecialEntry>() == 16);
    assert!(core::mem::align_of::<M32SpecialEntry>() == 8);
};

impl Default for M32SpecialEntry {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `M32Leaf` (m32.h:83).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Leaf {
    pub name: *const c_char,
    pub fn_: *mut c_void,
    pub nargs: u8,
    pub ptrs: u8,
    pub ret: u8,
    pub simd: u8,
    pub tramp: u8,
    pub bytes: u8,
    pub host_fp: u8,
    pub gl: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Leaf, name) == 0);
    assert!(core::mem::offset_of!(M32Leaf, fn_) == 8);
    assert!(core::mem::offset_of!(M32Leaf, nargs) == 16);
    assert!(core::mem::offset_of!(M32Leaf, ptrs) == 17);
    assert!(core::mem::offset_of!(M32Leaf, ret) == 18);
    assert!(core::mem::offset_of!(M32Leaf, simd) == 19);
    assert!(core::mem::offset_of!(M32Leaf, tramp) == 20);
    assert!(core::mem::offset_of!(M32Leaf, bytes) == 21);
    assert!(core::mem::offset_of!(M32Leaf, host_fp) == 22);
    assert!(core::mem::offset_of!(M32Leaf, gl) == 23);
    assert!(core::mem::size_of::<M32Leaf>() == 24);
    assert!(core::mem::align_of::<M32Leaf>() == 8);
};

impl Default for M32Leaf {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `M32Export` (m32.h:111).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Export {
    pub lib: *mut c_char,
    pub name: *mut c_char,
    pub special: M32Special,
    pub kind: i32,
    pub reason: *const c_char,
    pub variant: *const c_char,
    pub host_symbol: *mut c_char,
    pub host_fn: *mut c_void,
    pub gnote: *mut c_char,
    pub hnote: *mut c_char,
    pub gsig: *mut M32Sig,
    pub hsig: *mut M32Sig,
    pub data: u32,
    pub gsize: i32,
    pub hsize: i32,
    pub data_kind: *mut c_char,
    pub file_ret: i32,
    pub gl_ptr: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Export, lib) == 0);
    assert!(core::mem::offset_of!(M32Export, name) == 8);
    assert!(core::mem::offset_of!(M32Export, special) == 16);
    assert!(core::mem::offset_of!(M32Export, kind) == 24);
    assert!(core::mem::offset_of!(M32Export, reason) == 32);
    assert!(core::mem::offset_of!(M32Export, variant) == 40);
    assert!(core::mem::offset_of!(M32Export, host_symbol) == 48);
    assert!(core::mem::offset_of!(M32Export, host_fn) == 56);
    assert!(core::mem::offset_of!(M32Export, gnote) == 64);
    assert!(core::mem::offset_of!(M32Export, hnote) == 72);
    assert!(core::mem::offset_of!(M32Export, gsig) == 80);
    assert!(core::mem::offset_of!(M32Export, hsig) == 88);
    assert!(core::mem::offset_of!(M32Export, data) == 96);
    assert!(core::mem::offset_of!(M32Export, gsize) == 100);
    assert!(core::mem::offset_of!(M32Export, hsize) == 104);
    assert!(core::mem::offset_of!(M32Export, data_kind) == 112);
    assert!(core::mem::offset_of!(M32Export, file_ret) == 120);
    assert!(core::mem::offset_of!(M32Export, gl_ptr) == 124);
    assert!(core::mem::size_of::<M32Export>() == 128);
    assert!(core::mem::align_of::<M32Export>() == 8);
};

impl Default for M32Export {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `m32_h` (include/ocerz/m32.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_h(g: u32) -> *mut c_void {
    todo!("port m32_h")
}

/// Port of C `m32_rd` (include/ocerz/m32.h).
pub fn m32_rd(g: u32) -> u32 {
    todo!("port m32_rd")
}

/// Port of C `m32_wr` (include/ocerz/m32.h).
pub fn m32_wr(g: u32, v: u32) {
    todo!("port m32_wr")
}

/// Port of C `m32_in_window` (include/ocerz/m32.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_in_window(h: *const c_void) -> i32 {
    todo!("port m32_in_window")
}

/// Port of C `m32_g` (include/ocerz/m32.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_g(h: *const c_void) -> u32 {
    todo!("port m32_g")
}

/// Port of C `m32_arg` (include/ocerz/m32.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_arg(cpu: *const Cpu, n: i32) -> u32 {
    todo!("port m32_arg")
}

/// Port of C `m32_arg64` (include/ocerz/m32.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_arg64(cpu: *const Cpu, n: i32) -> u64 {
    todo!("port m32_arg64")
}

/// Port of C `m32_ret64` (include/ocerz/m32.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_ret64(cpu: *mut Cpu, v: u64) {
    todo!("port m32_ret64")
}

/// Port of C `m32_ret` (src/m32.c:27).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_ret(cpu: *mut Cpu, eax: u32, edx: u32, pop_extra: i32) {
    todo!("port m32_ret")
}

/// Port of C `m32_ret_st0` (src/m32.c:36).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_ret_st0(cpu: *mut Cpu, v: f64) {
    todo!("port m32_ret_st0")
}

/// Port of C `push_str` (src/m32.c:44).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn push_str(p: *mut u32, s: *const c_char) -> u32 {
    todo!("port push_str")
}

/// Port of C `build_frame` (src/m32.c:53).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn build_frame(top: u32, path: *const c_char, argc: i32, argv: *mut *mut c_char, envp: *mut *mut c_char) -> u32 {
    todo!("port build_frame")
}

/// Port of C `activate_now` (src/m32.c:87).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn activate_now(unused: *mut c_void) {
    todo!("port activate_now")
}

/// Port of C `m32_activate_soon` (src/m32.c:100).
pub fn m32_activate_soon() {
    todo!("port m32_activate_soon")
}

/// C `int m32_active`.
pub static M32_ACTIVE: AtomicI32 = AtomicI32::new(0);

/// Port of C `m32_start_program` (src/m32.c:109).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_start_program(vm: *mut Vm, img: *mut M32Image, sp: u32, path: *const c_char) -> i32 {
    todo!("port m32_start_program")
}

/// Port of C `m32_run` (src/m32.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_run(
    vm: *mut Vm,
    path: *const c_char,
    argc: i32,
    argv: *mut *mut c_char,
    envp: *mut *mut c_char,
) -> i32 {
    todo!("port m32_run")
}
