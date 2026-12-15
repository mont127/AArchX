//! i386 guest blocks and host blocks (include/ocerz/m32_objc.h).
//!
//! An i386 block is {isa, flags, reserved, invoke, descriptor}; its descriptor {reserved, size, [copy, dispose],
//! [signature]}.  A guest block crossing to the host becomes a global host block (never copied or freed by the host)
//! whose invoke is a callback slot into the guest invoke, aliased to the guest block so the invoke's first argument
//! converts back to it.  A guest stack block is first copied to the guest heap, as Block_copy would, because the host
//! may run it after the frame that made it is gone (dispatch_async).  _Block_copy and friends run here on the i386
//! layout, calling the block's own copy/dispose helpers in the guest.
//!
//! ponytail: heap copies and host wrappers are never freed; a program that makes blocks per frame leaks them.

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

// TODO(port): C macro BLOCK_REFCOUNT_MASK = 0xfffe (src/m32_blocks.c:22)

/// C `BLOCK_NEEDS_FREE` (src/m32_blocks.c:23).
const BLOCK_NEEDS_FREE: u64 = 1u64 << 24u64;

/// C `BLOCK_HAS_COPY_DISPOSE` (src/m32_blocks.c:24).
const BLOCK_HAS_COPY_DISPOSE: u64 = 1u64 << 25u64;

/// C `BLOCK_IS_GLOBAL` (src/m32_blocks.c:25).
const BLOCK_IS_GLOBAL: u64 = 1u64 << 28u64;

/// C `BLOCK_HAS_SIGNATURE` (src/m32_blocks.c:26).
const BLOCK_HAS_SIGNATURE: u64 = 1u64 << 30u64;

/// C `BLOCK_FIELD_IS_OBJECT` (src/m32_blocks.c:27).
const BLOCK_FIELD_IS_OBJECT: u64 = 3u64;

/// C `BLOCK_FIELD_IS_BLOCK` (src/m32_blocks.c:28).
const BLOCK_FIELD_IS_BLOCK: u64 = 7u64;

/// C `BLOCK_FIELD_IS_BYREF` (src/m32_blocks.c:29).
const BLOCK_FIELD_IS_BYREF: u64 = 8u64;

/// C `BLOCK_BYREF_CALLER` (src/m32_blocks.c:30).
const BLOCK_BYREF_CALLER: u64 = 128u64;

/// C `HostDesc` (m32_blocks.c:32).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostDesc {
    pub reserved: u64,
    pub size: u64,
    pub copy: *mut c_void,
    pub dispose: *mut c_void,
    pub signature: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(HostDesc, reserved) == 0);
    assert!(core::mem::offset_of!(HostDesc, size) == 8);
    assert!(core::mem::offset_of!(HostDesc, copy) == 16);
    assert!(core::mem::offset_of!(HostDesc, dispose) == 24);
    assert!(core::mem::offset_of!(HostDesc, signature) == 32);
    assert!(core::mem::size_of::<HostDesc>() == 40);
    assert!(core::mem::align_of::<HostDesc>() == 8);
};

impl Default for HostDesc {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `HostBlock` (m32_blocks.c:33).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostBlock {
    pub isa: *mut c_void,
    pub flags: i32,
    pub reserved: i32,
    pub invoke: *mut c_void,
    pub desc: *mut HostDesc,
}

const _: () = {
    assert!(core::mem::offset_of!(HostBlock, isa) == 0);
    assert!(core::mem::offset_of!(HostBlock, flags) == 8);
    assert!(core::mem::offset_of!(HostBlock, reserved) == 12);
    assert!(core::mem::offset_of!(HostBlock, invoke) == 16);
    assert!(core::mem::offset_of!(HostBlock, desc) == 24);
    assert!(core::mem::size_of::<HostBlock>() == 32);
    assert!(core::mem::align_of::<HostBlock>() == 8);
};

impl Default for HostBlock {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `isa_of` (src/m32_blocks.c:35).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn isa_of(name: *const c_char) -> u32 {
    todo!("port isa_of")
}

/// Port of C `stack_isa` (src/m32_blocks.c:36).
fn stack_isa() -> u32 {
    todo!("port stack_isa")
}

/// Port of C `global_isa` (src/m32_blocks.c:37).
fn global_isa() -> u32 {
    todo!("port global_isa")
}

/// Port of C `malloc_isa` (src/m32_blocks.c:38).
fn malloc_isa() -> u32 {
    todo!("port malloc_isa")
}

/// Port of C `desc_signature` (src/m32_blocks.c:40).
fn desc_signature(blk: u32) -> u32 {
    todo!("port desc_signature")
}

/// Port of C `block_copy` (src/m32_blocks.c:49).
fn block_copy(blk: u32) -> u32 {
    todo!("port block_copy")
}

// TODO(port): initializer at src/m32_blocks.c:72
/// C `static pthread_mutex_t g_lock` (src/m32_blocks.c:72).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_is_guest_block` (src/m32_blocks.c:74).
pub fn m32_is_guest_block(g: u32) -> i32 {
    todo!("port m32_is_guest_block")
}

/// Port of C `m32_block_to_host` (src/m32_blocks.c:82).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_block_to_host(blk: u32, guest_sig: *const c_char, host_sig: *const c_char) -> *mut c_void {
    todo!("port m32_block_to_host")
}

/// Port of C `m32_block_to_guest` (src/m32_blocks.c:132).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_block_to_guest(hb: *mut c_void) -> u32 {
    todo!("port m32_block_to_guest")
}

// TODO(port): C function-like macro `RET` at src/m32_blocks.c:157

/// Port of C `sp_Block_copy` (src/m32_blocks.c:159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_block_copy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_Block_copy")
}

/// Port of C `sp_Block_release` (src/m32_blocks.c:167).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_block_release(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_Block_release")
}

/// Port of C `sp_Block_object_assign` (src/m32_blocks.c:179).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_block_object_assign(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_Block_object_assign")
}

/// Port of C `sp_Block_object_dispose` (src/m32_blocks.c:221).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_block_object_dispose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_Block_object_dispose")
}

/// C `const M32SpecialEntry[5] m32_block_specials`.
pub static M32_BLOCK_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
