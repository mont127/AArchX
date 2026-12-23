//! Calls into the Objective-C runtime.

use std::ffi::{CStr, c_char, c_void};

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_msgSend();
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
}

pub fn class(name: &CStr) -> *mut c_void {
    unsafe { objc_getClass(name.as_ptr()) }
}

pub fn sel(name: &CStr) -> *mut c_void {
    unsafe { sel_registerName(name.as_ptr()) }
}

/// `objc_msgSend` as the function type `T`.
pub fn msg<T: Copy>() -> T {
    let f = objc_msgSend as unsafe extern "C" fn() as *const ();
    assert_eq!(size_of::<T>(), size_of_val(&f));
    unsafe { core::mem::transmute_copy(&f) }
}
