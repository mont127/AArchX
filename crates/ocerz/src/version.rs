//! Project name and version, printed by `ocerz version`.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OCERZ_PROJECT`.
pub const PROJECT: &core::ffi::CStr = c"AArchX";

/// C `OCERZ_VERSION`.
pub const VERSION: &core::ffi::CStr = c"1.0.7";
