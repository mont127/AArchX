//! The host Objective-C runtime for m32, resolved on first use (ocerz links no framework, as
//! src/objcbridge.c's OB_SYM does).  Include after <objc/runtime.h>: the names below then call these wrappers.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

// TODO(port): C macro class_copyProtocolList = m32rt_class_copyProtocolList

// TODO(port): C macro class_createInstance = m32rt_class_createInstance

// TODO(port): C macro class_getInstanceMethod = m32rt_class_getInstanceMethod

// TODO(port): C macro class_getInstanceSize = m32rt_class_getInstanceSize

// TODO(port): C macro class_getName = m32rt_class_getName

// TODO(port): C macro class_getSuperclass = m32rt_class_getSuperclass

// TODO(port): C macro class_isMetaClass = m32rt_class_isMetaClass

// TODO(port): C macro class_replaceMethod = m32rt_class_replaceMethod

// TODO(port): C macro class_respondsToSelector = m32rt_class_respondsToSelector

// TODO(port): C macro method_getImplementation = m32rt_method_getImplementation

// TODO(port): C macro method_getName = m32rt_method_getName

// TODO(port): C macro method_getTypeEncoding = m32rt_method_getTypeEncoding

// TODO(port): C macro method_setImplementation = m32rt_method_setImplementation

// TODO(port): C macro object_getClass = m32rt_object_getClass

// TODO(port): C macro object_getClassName = m32rt_object_getClassName

// TODO(port): C macro object_isClass = m32rt_object_isClass

// TODO(port): C macro objc_allocateClassPair = m32rt_objc_allocateClassPair

// TODO(port): C macro objc_getClass = m32rt_objc_getClass

// TODO(port): C macro objc_registerClassPair = m32rt_objc_registerClassPair

// TODO(port): C macro objc_sync_enter = m32rt_objc_sync_enter

// TODO(port): C macro objc_sync_exit = m32rt_objc_sync_exit

// TODO(port): C macro protocol_getName = m32rt_protocol_getName

// TODO(port): C macro sel_getName = m32rt_sel_getName

// TODO(port): C macro sel_registerName = m32rt_sel_registerName

// TODO(port): C macro M32_MSGSEND = ( ( void * ) m32rt_sym ( "objc_msgSend" ) )

// TODO(port): C macro M32_MSGSENDSUPER = ( ( void * ) m32rt_sym ( "objc_msgSendSuper" ) )

/// Port of C `m32rt_sym` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_sym(name: *const c_char) -> *mut c_void {
    todo!("port m32rt_sym")
}

/// Port of C `m32rt_class_copyProtocolList` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_copy_protocol_list(c: *mut c_void, n: *mut u32) -> *mut *mut c_void {
    todo!("port m32rt_class_copyProtocolList")
}

/// Port of C `m32rt_class_createInstance` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_create_instance(c: *mut c_void, extra: usize) -> *mut c_void {
    todo!("port m32rt_class_createInstance")
}

/// Port of C `m32rt_class_getInstanceMethod` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_get_instance_method(c: *mut c_void, s: *const c_void) -> *mut c_void {
    todo!("port m32rt_class_getInstanceMethod")
}

/// Port of C `m32rt_class_getInstanceSize` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_get_instance_size(c: *mut c_void) -> usize {
    todo!("port m32rt_class_getInstanceSize")
}

/// Port of C `m32rt_class_getName` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_get_name(c: *mut c_void) -> *const c_char {
    todo!("port m32rt_class_getName")
}

/// Port of C `m32rt_class_getSuperclass` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_get_superclass(c: *mut c_void) -> *mut c_void {
    todo!("port m32rt_class_getSuperclass")
}

/// Port of C `m32rt_class_isMetaClass` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_is_meta_class(c: *mut c_void) -> bool {
    todo!("port m32rt_class_isMetaClass")
}

/// Port of C `m32rt_class_replaceMethod` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_replace_method(
    c: *mut c_void,
    s: *const c_void,
    i: *const c_void,
    t: *const c_char,
) -> *const c_void {
    todo!("port m32rt_class_replaceMethod")
}

/// Port of C `m32rt_class_respondsToSelector` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_class_responds_to_selector(c: *mut c_void, s: *const c_void) -> bool {
    todo!("port m32rt_class_respondsToSelector")
}

/// Port of C `m32rt_method_getImplementation` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_method_get_implementation(m: *mut c_void) -> *const c_void {
    todo!("port m32rt_method_getImplementation")
}

/// Port of C `m32rt_method_getName` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_method_get_name(m: *mut c_void) -> *const c_void {
    todo!("port m32rt_method_getName")
}

/// Port of C `m32rt_method_getTypeEncoding` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_method_get_type_encoding(m: *mut c_void) -> *const c_char {
    todo!("port m32rt_method_getTypeEncoding")
}

/// Port of C `m32rt_method_setImplementation` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_method_set_implementation(m: *mut c_void, i: *const c_void) -> *const c_void {
    todo!("port m32rt_method_setImplementation")
}

/// Port of C `m32rt_object_getClass` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_object_get_class(o: *mut c_void) -> *mut c_void {
    todo!("port m32rt_object_getClass")
}

/// Port of C `m32rt_object_getClassName` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_object_get_class_name(o: *mut c_void) -> *const c_char {
    todo!("port m32rt_object_getClassName")
}

/// Port of C `m32rt_object_isClass` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_object_is_class(o: *mut c_void) -> bool {
    todo!("port m32rt_object_isClass")
}

/// Port of C `m32rt_objc_allocateClassPair` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_objc_allocate_class_pair(s: *mut c_void, n: *const c_char, e: usize) -> *mut c_void {
    todo!("port m32rt_objc_allocateClassPair")
}

/// Port of C `m32rt_objc_getClass` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_objc_get_class(n: *const c_char) -> *mut c_void {
    todo!("port m32rt_objc_getClass")
}

/// Port of C `m32rt_objc_registerClassPair` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_objc_register_class_pair(c: *mut c_void) {
    todo!("port m32rt_objc_registerClassPair")
}

/// Port of C `m32rt_objc_sync_enter` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_objc_sync_enter(o: *mut c_void) -> i32 {
    todo!("port m32rt_objc_sync_enter")
}

/// Port of C `m32rt_objc_sync_exit` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_objc_sync_exit(o: *mut c_void) -> i32 {
    todo!("port m32rt_objc_sync_exit")
}

/// Port of C `m32rt_protocol_getName` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_protocol_get_name(p: *mut c_void) -> *const c_char {
    todo!("port m32rt_protocol_getName")
}

/// Port of C `m32rt_sel_getName` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_sel_get_name(s: *const c_void) -> *const c_char {
    todo!("port m32rt_sel_getName")
}

/// Port of C `m32rt_sel_registerName` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32rt_sel_register_name(n: *const c_char) -> *const c_void {
    todo!("port m32rt_sel_registerName")
}
