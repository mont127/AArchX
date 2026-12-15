//! tsearch, tfind, tdelete and twalk for i386 guests (include/ocerz/m32.h).  libc's trees are made of nodes it
//! allocates, whose first word is the key a caller reads straight out of the node tsearch hands back: on arm64 that
//! word is 8 bytes and the node host memory, and the root the caller passes is a 4-byte guest cell libc would read 8
//! bytes from (VLC 1.1's tfind faulted in libc).  So the tree is kept in guest memory instead, an AVL tree of 16-byte
//! nodes {key, left, right, height} from the guest heap, with the caller's comparison and action functions called as
//! guest code.  tdelete answers the deleted node's parent, or 1 for the root, as BSD's does.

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
use crate::vm::Vm;

// TODO(port): C function-like macro `RET` at src/m32_tsearch.c:15

/// C `KEY` (src/m32_tsearch.c).
const KEY: i64 = 0;

/// C `LEFT` (src/m32_tsearch.c).
const LEFT: i64 = 4;

/// C `RIGHT` (src/m32_tsearch.c).
const RIGHT: i64 = 8;

/// C `HEIGHT` (src/m32_tsearch.c).
const HEIGHT: i64 = 12;

/// C `NODE_BYTES` (src/m32_tsearch.c).
const NODE_BYTES: i64 = 16;

/// C `Tree` (m32_tsearch.c:19).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Tree {
    pub vm: *mut Vm,
    pub compar: u32,
    pub key: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Tree, vm) == 0);
    assert!(core::mem::offset_of!(Tree, compar) == 8);
    assert!(core::mem::offset_of!(Tree, key) == 12);
    assert!(core::mem::size_of::<Tree>() == 16);
    assert!(core::mem::align_of::<Tree>() == 8);
};

impl Default for Tree {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `at` (src/m32_tsearch.c:21).
fn at(n: u32, f: u32) -> u32 {
    todo!("port at")
}

/// Port of C `set` (src/m32_tsearch.c:22).
fn set(n: u32, f: u32, v: u32) {
    todo!("port set")
}

/// Port of C `height` (src/m32_tsearch.c:23).
fn height(n: u32) -> u32 {
    todo!("port height")
}

/// Port of C `compare` (src/m32_tsearch.c:24).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn compare(t: *const Tree, node: u32) -> i32 {
    todo!("port compare")
}

/// Port of C `fix` (src/m32_tsearch.c:30).
fn fix(n: u32) {
    todo!("port fix")
}

/// Port of C `rotate_right` (src/m32_tsearch.c:36).
fn rotate_right(n: u32) -> u32 {
    todo!("port rotate_right")
}

/// Port of C `rotate_left` (src/m32_tsearch.c:46).
fn rotate_left(n: u32) -> u32 {
    todo!("port rotate_left")
}

/// Port of C `balance` (src/m32_tsearch.c:56).
fn balance(n: u32) -> u32 {
    todo!("port balance")
}

/// Port of C `insert` (src/m32_tsearch.c:76).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn insert(t: *const Tree, n: u32, node: *mut u32) -> u32 {
    todo!("port insert")
}

/// Port of C `remove_min` (src/m32_tsearch.c:101).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn remove_min(n: u32, min: *mut u32) -> u32 {
    todo!("port remove_min")
}

/// Port of C `remove_key` (src/m32_tsearch.c:112).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn remove_key(t: *const Tree, n: u32, up: u32, parent: *mut u32, gone: *mut i32) -> u32 {
    todo!("port remove_key")
}

/// Port of C `sp_tsearch` (src/m32_tsearch.c:137).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_tsearch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_tsearch")
}

/// Port of C `sp_tfind` (src/m32_tsearch.c:148).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_tfind(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_tfind")
}

/// Port of C `sp_tdelete` (src/m32_tsearch.c:162).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_tdelete(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_tdelete")
}

/// Port of C `walk` (src/m32_tsearch.c:175).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn walk(vm: *mut Vm, action: u32, n: u32, level: u32) {
    todo!("port walk")
}

/// Port of C `sp_twalk` (src/m32_tsearch.c:191).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_twalk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_twalk")
}

/// C `const M32SpecialEntry[5] m32_tsearch_specials`.
pub static M32_TSEARCH_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
