//! m32's parsed notations (src/m32_cross.c), shared by the crossing and the callbacks.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `M32_MAX_MEMBERS`.
pub const M32_MAX_MEMBERS: u64 = 16u64;

/// C `M32Type` (m32_sig.h:11).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Type {
    pub cls: c_char,
    pub size: u8,
    pub align: u8,
    pub n: u8,
    pub mcls: [c_char; 16],
    pub msize: [u8; 16],
    pub moff: [u16; 16],
    pub cb: *mut c_char,
    pub ssize: u16,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Type, cls) == 0);
    assert!(core::mem::offset_of!(M32Type, size) == 1);
    assert!(core::mem::offset_of!(M32Type, align) == 2);
    assert!(core::mem::offset_of!(M32Type, n) == 3);
    assert!(core::mem::offset_of!(M32Type, mcls) == 4);
    assert!(core::mem::offset_of!(M32Type, msize) == 20);
    assert!(core::mem::offset_of!(M32Type, moff) == 36);
    assert!(core::mem::offset_of!(M32Type, cb) == 72);
    assert!(core::mem::offset_of!(M32Type, ssize) == 80);
    assert!(core::mem::size_of::<M32Type>() == 88);
    assert!(core::mem::align_of::<M32Type>() == 8);
};

impl Default for M32Type {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `M32Sig` (m32_sig.h:22).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Sig {
    pub ret: M32Type,
    pub arg: [M32Type; 16],
    pub nargs: i32,
    pub farr: [u8; 16],
}

const _: () = {
    assert!(core::mem::offset_of!(M32Sig, ret) == 0);
    assert!(core::mem::offset_of!(M32Sig, arg) == 88);
    assert!(core::mem::offset_of!(M32Sig, nargs) == 1496);
    assert!(core::mem::offset_of!(M32Sig, farr) == 1500);
    assert!(core::mem::size_of::<M32Sig>() == 1520);
    assert!(core::mem::align_of::<M32Sig>() == 8);
};

impl Default for M32Sig {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}
