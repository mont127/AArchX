//! __divdc3 and __divsc3, which the arm64 libSystem does not export.  x86_64
//! code calls these compiler-rt builtins for complex division (Unity 2019's
//! libmonobdwgc imports __divdc3), and the libSystem database bridges them to
//! the host, whose RTLD_DEFAULT lookup searches ocerz itself first and finds
//! these.  arm64 has __muldc3 and __mulsc3, so only the divisions are here.  The
//! algorithm is C99 Annex G's (G.5.1): scaled division, then recovery of the
//! infinities and zeros that the plain quotient turns into NaN.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OcerzCDouble` (complexdiv.c:12).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CDouble {
    pub re: f64,
    pub im: f64,
}

const _: () = {
    assert!(core::mem::offset_of!(CDouble, re) == 0);
    assert!(core::mem::offset_of!(CDouble, im) == 8);
    assert!(core::mem::size_of::<CDouble>() == 16);
    assert!(core::mem::align_of::<CDouble>() == 8);
};

impl Default for CDouble {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzCFloat` (complexdiv.c:13).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CFloat {
    pub re: f32,
    pub im: f32,
}

const _: () = {
    assert!(core::mem::offset_of!(CFloat, re) == 0);
    assert!(core::mem::offset_of!(CFloat, im) == 4);
    assert!(core::mem::size_of::<CFloat>() == 8);
    assert!(core::mem::align_of::<CFloat>() == 4);
};

impl Default for CFloat {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `__divdc3` (src/complexdiv.c:15).
#[unsafe(no_mangle)]
pub extern "C" fn __divdc3(a: f64, b: f64, c: f64, d: f64) -> CDouble {
    todo!("port __divdc3")
}

/// Port of C `__divsc3` (src/complexdiv.c:46).
#[unsafe(no_mangle)]
pub extern "C" fn __divsc3(a: f32, b: f32, c: f32, d: f32) -> CFloat {
    todo!("port __divsc3")
}
