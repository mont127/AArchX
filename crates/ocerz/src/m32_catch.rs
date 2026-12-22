//! Calling host code from m32 with Objective-C exceptions caught (was src/m32_catch.m).

use core::ffi::{c_char, c_void};

struct Call {
    f: *const c_void,
    x: *const u64,
    v: *const u64,
    stack: *const u64,
    stackbytes: u64,
    x8: *mut c_void,
    out_x: *mut u64,
    out_v: *mut u64,
}

unsafe extern "C-unwind" fn call_body(ctx: *mut c_void) {
    // SAFETY: the record m32_call_native_catching made.
    unsafe {
        let c = &*ctx.cast::<Call>();
        crate::abicall::ocerz_abi_call_native(c.f, c.x, c.v, c.stack, c.stackbytes, c.x8, c.out_x, c.out_v);
    }
}

/// Port of C `m32_call_native_catching` (src/m32_catch.m:16): the host call, an NSException stopped at the crossing.
/// 1 with the retained exception stored through `exception` when one was raised.
///
/// # Safety
///
/// As `ocerz_abi_call_native`; `exception` writable.
pub unsafe fn m32_call_native_catching(
    f: *const c_void,
    x: *const u64,
    v: *const u64,
    stack: *const u64,
    stackbytes: u64,
    x8: *mut c_void,
    out_x: *mut u64,
    out_v: *mut u64,
    exception: *mut *mut c_void,
) -> i32 {
    let mut c = Call {
        f,
        x,
        v,
        stack,
        stackbytes,
        x8,
        out_x,
        out_v,
    };
    // SAFETY: per the contract.
    unsafe {
        *exception = core::ptr::null_mut();
        crate::objcguard::ocerz_objc_guarded(call_body, (&raw mut c).cast(), exception)
    }
}

unsafe extern "C" {
    fn objc_msgSend();
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn object_getClassName(obj: *mut c_void) -> *const c_char;
}

/// Port of C `m32_describe_exception` (src/m32_catch.m:29): "name: reason" of a host exception, for
/// OCERZ_M32LOG=throws (ocerz links no Foundation: by message).
///
/// # Safety
///
/// `exception` an object, `buf` writable for `size` bytes.
pub unsafe fn m32_describe_exception(exception: *mut c_void, buf: *mut c_char, size: u64) {
    // SAFETY: messages NSException and NSString define.
    unsafe {
        let send = objc_msgSend as unsafe extern "C" fn() as *const c_void;
        let get: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = core::mem::transmute(send);
        let utf8: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *const c_char = core::mem::transmute(send);
        let kind: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> bool = core::mem::transmute(send);
        let nsexc = objc_getClass(c"NSException".as_ptr());
        let is = sel_registerName(c"isKindOfClass:".as_ptr());
        let text = if !nsexc.is_null() && kind(exception, is, nsexc) {
            let u = sel_registerName(c"UTF8String".as_ptr());
            let part = |selector: &core::ffi::CStr, absent: &'static str| -> std::borrow::Cow<'static, str> {
                let s = get(exception, sel_registerName(selector.as_ptr()));
                if s.is_null() {
                    absent.into()
                } else {
                    crate::util::cs(utf8(s, u))
                }
            };
            format!("{}: {}", part(c"name", "?"), part(c"reason", ""))
        } else {
            crate::util::cs(object_getClassName(exception)).into_owned()
        };
        if size > 0 {
            let n = text.len().min(size as usize - 1);
            core::ptr::copy_nonoverlapping(text.as_ptr().cast(), buf, n);
            *buf.add(n) = 0;
        }
    }
}
