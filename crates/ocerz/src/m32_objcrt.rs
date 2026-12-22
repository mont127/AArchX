//! The host Objective-C runtime for m32, resolved on first use (ocerz links no framework, as
//! src/objcbridge.c's OB_SYM does).  Include after <objc/runtime.h>: the names below then call these wrappers.

use core::ffi::{CStr, c_char, c_void};
use std::sync::LazyLock;

/// A host Objective-C object, class, selector, method or protocol.
pub type Obj = *mut c_void;

/// Port of C `m32rt_sym` (include/ocerz/m32_objcrt.h).
///
/// # Safety
///
/// `name` a C string.
pub unsafe fn m32rt_sym(name: *const c_char) -> *mut c_void {
    // SAFETY: a fixed path, and per the contract.
    static LIB: LazyLock<usize> = LazyLock::new(|| unsafe {
        libc::dlopen(
            c"/usr/lib/libobjc.A.dylib".as_ptr(),
            libc::RTLD_LAZY | libc::RTLD_GLOBAL,
        ) as usize
    });
    let lib = if *LIB != 0 {
        *LIB as *mut c_void
    } else {
        libc::RTLD_DEFAULT
    };
    // SAFETY: per the contract.
    unsafe { libc::dlsym(lib, name) }
}

macro_rules! rt {
    ($(fn $name:ident($($a:ident: $t:ty),*) $(-> $r:ty)?;)*) => { $(
        /// The runtime's function of this name.
        ///
        /// # Safety
        ///
        /// The runtime's contract.
        pub unsafe fn $name($($a: $t),*) $(-> $r)? {
            static F: LazyLock<usize> = LazyLock::new(|| {
                // SAFETY: a C string.
                unsafe { m32rt_sym(concat!(stringify!($name), "\0").as_ptr().cast()) as usize }
            });
            // SAFETY: the runtime's function has this signature.
            unsafe {
                let f: unsafe extern "C" fn($($t),*) $(-> $r)? = core::mem::transmute(*F);
                f($($a),*)
            }
        }
    )* };
}

/// The `objc_super` the message senders to a superclass take.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjcSuper {
    pub receiver: Obj,
    pub super_class: Obj,
}

/// `class_getImageName`'s hook.
pub type ImageNameHook = unsafe extern "C" fn(Obj, *mut *const c_char) -> bool;

#[allow(non_snake_case)]
pub mod api {
    use super::*;

    rt! {
        fn class_addMethod(c: Obj, s: Obj, i: *const c_void, t: *const c_char) -> bool;
        fn class_addProtocol(c: Obj, p: Obj) -> bool;
        fn class_copyProtocolList(c: Obj, n: *mut u32) -> *mut Obj;
        fn class_createInstance(c: Obj, extra: usize) -> Obj;
        fn class_getInstanceMethod(c: Obj, s: Obj) -> Obj;
        fn class_getInstanceSize(c: Obj) -> usize;
        fn class_getName(c: Obj) -> *const c_char;
        fn class_getSuperclass(c: Obj) -> Obj;
        fn class_isMetaClass(c: Obj) -> bool;
        fn class_replaceMethod(c: Obj, s: Obj, i: *const c_void, t: *const c_char) -> *const c_void;
        fn class_respondsToSelector(c: Obj, s: Obj) -> bool;
        fn method_exchangeImplementations(a: Obj, b: Obj);
        fn method_getArgumentType(m: Obj, i: u32, dst: *mut c_char, len: usize);
        fn method_getImplementation(m: Obj) -> *const c_void;
        fn method_getName(m: Obj) -> Obj;
        fn method_getTypeEncoding(m: Obj) -> *const c_char;
        fn method_setImplementation(m: Obj, i: *const c_void) -> *const c_void;
        fn object_getClass(o: Obj) -> Obj;
        fn object_getClassName(o: Obj) -> *const c_char;
        fn object_getIndexedIvars(o: Obj) -> *mut c_void;
        fn object_isClass(o: Obj) -> bool;
        fn objc_allocateClassPair(s: Obj, n: *const c_char, e: usize) -> Obj;
        fn objc_allocateProtocol(n: *const c_char) -> Obj;
        fn objc_getClass(n: *const c_char) -> Obj;
        fn objc_getProtocol(n: *const c_char) -> Obj;
        fn objc_registerClassPair(c: Obj);
        fn objc_registerProtocol(p: Obj);
        fn objc_setAssociatedObject(o: Obj, key: *const c_void, value: Obj, policy: usize);
        fn objc_setHook_getImageName(new: ImageNameHook, old: *mut Option<ImageNameHook>);
        fn objc_sync_enter(o: Obj) -> i32;
        fn objc_sync_exit(o: Obj) -> i32;
        fn protocol_addProtocol(p: Obj, q: Obj);
        fn protocol_getName(p: Obj) -> *const c_char;
        fn sel_getName(s: Obj) -> *const c_char;
        fn sel_registerName(n: *const c_char) -> Obj;
    }
}

/// `objc_msgSend`, cast at each use.
pub fn msgsend() -> *mut c_void {
    static F: LazyLock<usize> = LazyLock::new(|| {
        // SAFETY: a C string.
        unsafe { m32rt_sym(c"objc_msgSend".as_ptr()) as usize }
    });
    *F as *mut c_void
}

/// `objc_msgSendSuper`, cast at each use.
pub fn msgsend_super() -> *mut c_void {
    static F: LazyLock<usize> = LazyLock::new(|| {
        // SAFETY: a C string.
        unsafe { m32rt_sym(c"objc_msgSendSuper".as_ptr()) as usize }
    });
    *F as *mut c_void
}

/// The host selector of a name.
pub fn sel(name: &CStr) -> Obj {
    // SAFETY: a C string.
    unsafe { api::sel_registerName(name.as_ptr()) }
}

/// The host class of a name, or null.
pub fn class(name: &CStr) -> Obj {
    // SAFETY: a C string.
    unsafe { api::objc_getClass(name.as_ptr()) }
}

/// A message to `$obj` with the selector `$sel` and typed arguments, returning `$ret`.
#[macro_export]
macro_rules! m32_msg {
    ($ret:ty, $obj:expr, $sel:expr $(, $a:expr => $t:ty)*) => {{
        let f: unsafe extern "C" fn($crate::m32_objcrt::Obj, $crate::m32_objcrt::Obj $(, $t)*) -> $ret =
            core::mem::transmute($crate::m32_objcrt::msgsend());
        f($obj, $sel $(, $a)*)
    }};
}

/// The same, to the superclass in `$sup`.
#[macro_export]
macro_rules! m32_msg_super {
    ($ret:ty, $sup:expr, $sel:expr $(, $a:expr => $t:ty)*) => {{
        let f: unsafe extern "C" fn(*mut $crate::m32_objcrt::ObjcSuper, $crate::m32_objcrt::Obj $(, $t)*) -> $ret =
            core::mem::transmute($crate::m32_objcrt::msgsend_super());
        f($sup, $sel $(, $a)*)
    }};
}

/// `[s UTF8String]`, null for nil.
///
/// # Safety
///
/// `s` nil or an NSString.
pub unsafe fn utf8(s: Obj) -> *const c_char {
    // SAFETY: per the contract.
    unsafe { crate::m32_msg!(*const c_char, s, sel(c"UTF8String")) }
}
