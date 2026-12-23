//! m32's CoreFoundation pieces (include/ocerz/m32.h): the guest's constant strings and the CF calls that
//! take arrays of object pointers.
//!
//! An i386 CFSTR("...") is a 16-byte structure in the image's __DATA,__cfstring {isa, flags, const char *str,
//! long length}.  Each one gets an immortal host CFString, and the guest address is aliased to it, so passing the
//! literal to any CF or Foundation function reaches a real string while the guest keeps its own pointer.

use crate::cpu::{Cpu, RSP};
use crate::diag;
use crate::m32::{
    M32_EX_UNRESOLVED, M32_HANDLE_LO, M32SpecialEntry, m32_arg, m32_arg64, m32_g, m32_h, m32_in_window, m32_ok, m32_rd,
    m32_wr,
};
use crate::m32_handle::{m32_alias, m32_handle, m32_host};
use crate::m32_image::M32Image;
use crate::m32_mem::{m32_calloc, m32_free, m32_malloc, m32_realloc};
use crate::m32_objcrt::{Obj, class, sel};
use crate::types::diag_write;
use crate::util::cs;
use crate::{cached, m32_handlers, m32_msg, m32_table};
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicI16, Ordering::Release};
use std::sync::{LazyLock, Mutex, PoisonError};

const CF: &CStr = c"/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation";
const CORE_SERVICES: &CStr = c"/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices";
const IOKIT: &CStr = c"/System/Library/Frameworks/IOKit.framework/Versions/A/IOKit";
const SYSTEM_CONFIGURATION: &CStr =
    c"/System/Library/Frameworks/SystemConfiguration.framework/Versions/A/SystemConfiguration";
const UTF8: u32 = 0x0800_0100;
const UTF16LE: u32 = 0x1400_0100;

type P = *mut c_void;

fn host_symbol(lib: &CStr, sym: &CStr) -> P {
    // SAFETY: C strings.
    unsafe { crate::bridge::bridge_host_symbol(lib.as_ptr(), sym.as_ptr()) }
}

/// The CoreFoundation function (or variable), logged when missing.
fn cf_sym(sym: &CStr) -> P {
    let f = host_symbol(CF, sym);
    if f.is_null() {
        diag!("ocerz: m32: CoreFoundation has no {}\n", sym.to_string_lossy());
    }
    f
}

fn cs_sym(sym: &CStr) -> P {
    let f = host_symbol(CORE_SERVICES, sym);
    if f.is_null() {
        diag!("ocerz: m32: CoreServices has no {}\n", sym.to_string_lossy());
    }
    f
}

/// The host function at `p` with signature `F`, `None` when missing.
///
/// # Safety
///
/// `F` a function pointer type the function has.
unsafe fn func<F: Copy>(p: P) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<P>()) };
    // SAFETY: per the contract.
    (!p.is_null()).then(|| unsafe { core::mem::transmute_copy(&p) })
}

/// Gets the named function as `F`.
macro_rules! host {
    ($get:expr, $ty:ty) => {
        func::<$ty>($get)
    };
}

fn log_once(what: &CStr, who: &CStr) {
    // SAFETY: C strings.
    unsafe { crate::m32_bridge::m32_log_once(what.as_ptr(), who.as_ptr()) };
}

/// # Safety
///
/// `v` a guest value.
unsafe fn host_of(v: u32) -> P {
    // SAFETY: per the contract.
    unsafe { m32_host(v) }
}

fn handle_of(p: *const c_void) -> u32 {
    // SAFETY: an object of the host's, or null.
    unsafe { m32_handle(p.cast_mut()) }
}

/// Guest code as a host function of these notations, null for 0.
fn callback(f: u32, g: &CStr, h: &CStr) -> P {
    if f == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: C strings.
    unsafe { crate::m32_callback::m32_callback(f, g.as_ptr(), h.as_ptr()) }
}

fn hptr(g: u32) -> P {
    if g == 0 { core::ptr::null_mut() } else { m32_h(g) }
}

/// Port of C `m32_cf_alias_strings` (src/m32_cf.c:39): the image's constant strings get host twins.
///
/// # Safety
///
/// `img` a loaded image.
pub unsafe fn m32_cf_alias_strings(img: *mut M32Image) {
    type Create = unsafe extern "C" fn(P, *const u8, i64, u32, u8) -> P;
    // SAFETY: per the contract.
    unsafe {
        let Some(create) = host!(cf_sym(c"CFStringCreateWithBytes"), Create) else {
            return;
        };
        let slide = (*img).slide as u32;
        let section = |seg: &CStr, name: &CStr| crate::m32_dyld::m32_section(img, seg.as_ptr(), name.as_ptr()).as_ref();
        let make = |g: u32, str: u32, len: i64, encoding: u32| {
            if str == 0 {
                return;
            }
            let h = create(core::ptr::null_mut(), m32_h(str).cast(), len, encoding, 0);
            if !h.is_null() {
                m32_alias(g, h); // immortal: the +1 from Create is never released
            }
        };
        if let Some(s) = section(c"__DATA", c"__cfstring") {
            for off in (0..s.size).step_by(16).take_while(|&o| o + 16 <= s.size) {
                let g = s.addr.wrapping_add(slide) + off;
                let (flags, str, len) = (m32_rd(g + 4), m32_rd(g + 8), i64::from(m32_rd(g + 12)));
                // 0x7c8: 8-bit, 0x7d0: UTF-16 (clang's two forms)
                if flags & 0xff == 0xd0 {
                    make(g, str, len * 2, UTF16LE);
                } else {
                    make(g, str, len, UTF8);
                }
            }
        }
        // Objective-C 1's own constant strings, 12-byte {isa, cString, length} objects of NSConstantString, which GCC
        // emits for @"..." without -fconstant-cfstrings (ScummVM's Cocoa code looks its Info.plist keys up with them):
        // handed to the host as they were, their isa read as a host one
        if let Some(o) = section(c"__OBJC", c"__cstring_object") {
            for off in (0..o.size).step_by(12).take_while(|&x| x + 12 <= o.size) {
                let g = o.addr.wrapping_add(slide) + off;
                make(g, m32_rd(g + 4), m32_rd(g + 8).into(), UTF8);
            }
        }
    }
}

/// A guest array of `n` object pointers as a host one.
///
/// # Safety
///
/// `g` 0 or a guest array of `n`.
unsafe fn host_array(g: u32, n: u32) -> Vec<P> {
    (0..n)
        // SAFETY: per the contract.
        .map(|i| {
            if g != 0 {
                // SAFETY: a word of the guest's array, which may be any handle.
                unsafe { host_of(m32_rd(g + 4 * i)) }
            } else {
                core::ptr::null_mut()
            }
        })
        .collect()
}

/// The host callbacks structure a guest value stands for, null for a guest-built one.
///
/// # Safety
///
/// `v` a guest value.
unsafe fn host_callbacks(v: u32, who: &CStr) -> P {
    if v == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: per the contract.
    let h = unsafe { host_of(v) };
    if h == m32_h(v) {
        log_once(c"guest-built callbacks are not supported; using NULL for", who);
        return core::ptr::null_mut();
    }
    h
}

/// Whether `g` is a system allocator (NULL, the default, the system default, malloc).
///
/// # Safety
///
/// `g` a guest value.
unsafe fn system_allocator(g: u32) -> bool {
    // SAFETY: per the contract; CoreFoundation's variables.
    unsafe {
        let a = host_of(g);
        a.is_null()
            || [
                c"kCFAllocatorDefault",
                c"kCFAllocatorSystemDefault",
                c"kCFAllocatorMalloc",
                c"kCFAllocatorMallocZone",
            ]
            .iter()
            .any(|name| {
                let v = cf_sym(name).cast::<P>();
                !v.is_null() && *v == a
            })
    }
}

/// CFBundleGetFunctionPointerForName(bundle, name) / ...DataPointerForName: a system function by name becomes the m32
/// export of that name (a trap with its database signature); a name no database knows is logged and 0.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn bundle_pointer(cpu: *mut Cpu, data: bool) -> i32 {
    type GetC = unsafe extern "C" fn(P, *mut c_char, i64, u32) -> u8;
    // SAFETY: per the contract.
    unsafe {
        let name = crate::m32_objc::m32_objc_to_host(m32_arg(cpu, 1));
        let mut buf = [0 as c_char; 300];
        buf[0] = b'_' as c_char;
        let got = match host!(cf_sym(c"CFStringGetCString"), GetC) {
            Some(getc) if !name.is_null() => getc(name, buf.as_mut_ptr().add(1), buf.len() as i64 - 1, UTF8) != 0,
            _ => false,
        };
        if !got {
            return m32_ok(cpu, 0);
        }
        let mut v = crate::m32_bridge::m32_export(core::ptr::null(), buf.as_ptr());
        let trap = u64::from(v).wrapping_sub(crate::dyldapi::DYLDAPI_LO);
        let e = if trap < crate::dyldapi::DYLDAPI_HI - crate::dyldapi::DYLDAPI_LO {
            crate::m32_bridge::m32_export_by_id(trap as u32)
        } else {
            core::ptr::null_mut()
        };
        if !e.is_null() && (*e).kind == M32_EX_UNRESOLVED as i32 {
            let what = if data {
                c"CFBundleGetDataPointerForName: unknown, answering NULL:"
            } else {
                c"CFBundleGetFunctionPointerForName: unknown, answering NULL:"
            };
            log_once(what, CStr::from_ptr(buf.as_ptr().add(1)));
            v = 0;
        }
        m32_ok(cpu, v)
    }
}

/// The {version, info, retain, release, copyDescription} context most CF sources take (timers, observers, ports): five
/// 4-byte fields on i386, five 8-byte ones on the host; the callbacks run the guest's own.
#[repr(C)]
#[derive(Clone, Copy)]
struct HostCtx {
    version: i64,
    info: P,
    retain: P,
    release: P,
    copy_desc: P,
}

const NO_CTX: HostCtx = HostCtx {
    version: 0,
    info: core::ptr::null_mut(),
    retain: core::ptr::null_mut(),
    release: core::ptr::null_mut(),
    copy_desc: core::ptr::null_mut(),
};

/// Fills `h` from the guest context `c` and returns it, null for 0.
///
/// # Safety
///
/// `c` 0 or a guest context.
unsafe fn host_ctx(c: u32, h: &mut HostCtx) -> *mut HostCtx {
    if c == 0 {
        return core::ptr::null_mut();
    }
    *h = HostCtx {
        version: i64::from(m32_rd(c) as i32),
        // SAFETY: per the contract.
        info: unsafe { host_of(m32_rd(c + 4)) },
        retain: callback(m32_rd(c + 8), c"p(p)", c"p(p)"),
        release: callback(m32_rd(c + 12), c"v(p)", c"v(p)"),
        copy_desc: callback(m32_rd(c + 16), c"p(p)", c"p(p)"),
    };
    h
}

#[repr(C)]
struct HostSourceCtx {
    base: HostCtx,
    equal: P,
    hash: P,
    schedule: P,
    cancel: P,
    perform: P,
}

/// CF{Read,Write}StreamSetClient(stream, CFOptionFlags events, callback(stream, event, info), CFStreamClientContext *)
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn stream_client(cpu: *mut Cpu, sym: &CStr) -> i32 {
    type F = unsafe extern "C" fn(P, u64, P, *mut HostCtx) -> u8;
    // SAFETY: per the contract.
    unsafe {
        let f = host!(cf_sym(sym), F);
        let mut ctx = NO_CTX;
        let r = match f {
            Some(f) => f(
                host_of(m32_arg(cpu, 0)),
                m32_arg(cpu, 1).into(),
                callback(m32_arg(cpu, 2), c"v(pup)", c"v(pLp)"),
                host_ctx(m32_arg(cpu, 3), &mut ctx),
            ),
            None => 0,
        };
        m32_ok(cpu, r.into())
    }
}

// ---- the Carbon Memory Manager, in the guest heap ----
// Bink allocates its movie buffers with it.  A block from the host is out of the guest's reach, and a Handle is a
// pointer to a master pointer the guest dereferences; so pointers and handles are made here: a handle is an 8-byte guest
// cell {master pointer, size}.  Locking is a no-op (nothing ever moves).

fn os_err(g: u32, e: i16) {
    if g != 0 {
        // SAFETY: a guest OSErr.
        unsafe { m32_h(g).cast::<i16>().write_unaligned(e) };
    }
}

fn new_handle(size: u32) -> u32 {
    let (h, p) = (m32_malloc(8), m32_malloc(size));
    if h == 0 || p == 0 {
        m32_free(h);
        m32_free(p);
        return 0;
    }
    m32_wr(h, p);
    m32_wr(h + 4, size);
    h
}

// UCKeyTranslate(layout, keyCode, action, modifiers, keyboardType, options, UInt32 *deadKeyState, UniCharCount max,
// UniCharCount *actual, UniChar *string): UniCharCount is 4 bytes on i386, so the database had no notation for it and
// the call did nothing; Feral's key mapping then had no character for any letter key (WASD beeped, Escape worked).  The
// layout is the guest's copy of the host bytes (CFDataGetBytePtr).

/// CFDataGetBytePtr, CFDataGetMutableBytePtr, IOHIDValueGetBytePtr: the database has them returning C strings (a const
/// UInt8 * looks like one), so the guest got a copy up to the first zero byte.  The keyboard layout ('uchr') Feral hands
/// UCKeyTranslate was cut after a few bytes and every letter key translated to paramErr: WASD did nothing.  Bytes
/// outside the window are copied whole into a guest buffer kept per host pointer and refreshed on each call.
/// ponytail: a copy, so guest writes through CFDataGetMutableBytePtr do not reach the host data; and no alias back to
/// the host bytes (CF reuses those addresses for other objects), so host calls handed the pointer read the copy.
///
/// # Safety
///
/// `p` null or `n` readable bytes.
unsafe fn bytes_to_guest(p: *const u8, n: i64) -> u32 {
    if p.is_null() {
        return 0;
    }
    if m32_in_window(p.cast_mut().cast()) {
        return m32_g(p.cast_mut().cast());
    }
    /// (host, guest, capacity).
    static CACHE: LazyLock<Mutex<Vec<(usize, u32, u32)>>> = LazyLock::new(|| Mutex::new(vec![(0, 0, 0); 1024]));
    let i = (((p as usize >> 4) as u32).wrapping_mul(0x9e37_79b1) & 1023) as usize;
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let slot = &mut cache[i];
    if slot.0 != p as usize || slot.2 < n as u32 {
        // a collision replaces the slot (the old copy leaks)
        let cap = if n > 16 { n as u32 } else { 16 };
        *slot = (p as usize, m32_malloc(cap), cap);
    }
    let g = slot.1;
    if g != 0 {
        // SAFETY: per the contract, into a block at least that large.
        unsafe { core::ptr::copy_nonoverlapping(p, m32_h(g).cast::<u8>(), n as usize) };
    }
    g
}

/// The CF calls that fill a caller's array with pointers: 4-byte slots on i386, 8 on the host.
fn guest_array_out(g: u32, h: &[P], n: i64) {
    if g == 0 {
        return;
    }
    for (i, &p) in h.iter().take(n.max(0) as usize).enumerate() {
        m32_wr(g + 4 * i as u32, handle_of(p));
    }
}

/// CFSetGetValues(set, values) / CFBagGetValues(bag, values)
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn get_values(cpu: *mut Cpu, count_sym: &CStr, sym: &CStr) -> i32 {
    type Count = unsafe extern "C" fn(P) -> i64;
    type Get = unsafe extern "C" fn(P, *mut P);
    // SAFETY: per the contract.
    unsafe {
        let (count, f) = (host!(cf_sym(count_sym), Count), host!(cf_sym(sym), Get));
        let c = host_of(m32_arg(cpu, 0));
        let n = match count {
            Some(count) if !c.is_null() => count(c),
            _ => 0,
        };
        let mut v = vec![core::ptr::null_mut(); n.max(0) as usize + 1];
        if let Some(f) = f.filter(|_| n != 0) {
            f(c, v.as_mut_ptr());
        }
        guest_array_out(m32_arg(cpu, 1), &v, n);
        m32_ok(cpu, 0)
    }
}

/// CFStringCreateWithFormat(alloc, options, format, ...) and CFStringCreateWithFormatAndArguments(alloc, options,
/// format, va_list): the format is a CFString; its arguments become host slots as printf's do (%@ a host object).
/// ponytail: a format longer than 4 KB in UTF-8 fails, as an unknown conversion does.
///
/// # Safety
///
/// `cpu` at the call, the arguments at `ap`.
unsafe fn cf_format(cpu: *mut Cpu, ap: u32) -> i32 {
    type Make = unsafe extern "C" fn(P, P, P, *mut u64) -> P;
    type GetC = unsafe extern "C" fn(P, *mut c_char, i64, u32) -> u8;
    // SAFETY: per the contract.
    unsafe {
        let make = host!(cf_sym(c"CFStringCreateWithFormatAndArguments"), Make);
        let utf8 = host!(cf_sym(c"CFStringGetCString"), GetC);
        let fmt = host_of(m32_arg(cpu, 2));
        let mut r = core::ptr::null_mut();
        let mut buf = [0 as c_char; 4096];
        let mut slots = [0u64; 64];
        if let (Some(make), Some(utf8)) = (make, utf8) {
            let who = c"CFStringCreateWithFormat".as_ptr();
            if !fmt.is_null()
                && utf8(fmt, buf.as_mut_ptr(), buf.len() as i64, UTF8) != 0
                && crate::m32_stdio::m32_printf_slots(buf.as_ptr(), ap, slots.as_mut_ptr(), 64, who) >= 0
            {
                r = make(
                    host_of(m32_arg(cpu, 0)),
                    host_of(m32_arg(cpu, 1)),
                    fmt,
                    slots.as_mut_ptr(),
                );
            }
        }
        m32_ok(cpu, handle_of(r))
    }
}

/// CFUUIDGetConstantUUIDWithBytes and CFUUIDCreateWithBytes(alloc, byte0, ..., byte15): sixteen byte arguments, each a
/// stack word on i386, are past what a notation describes.  IOKit's plug-in UUIDs (kIOHIDDeviceUserClientTypeID and the
/// rest) are made this way; answered 0, Source's input system handed the NULL to CoreFoundation.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn uuid_bytes(cpu: *mut Cpu, sym: &CStr) -> i32 {
    type F = unsafe extern "C" fn(P, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8) -> P;
    // SAFETY: per the contract.
    unsafe {
        let f = host!(cf_sym(sym), F);
        let b: [u8; 16] = core::array::from_fn(|i| m32_arg(cpu, 1 + i as i32) as u8);
        let r = match f {
            Some(f) => f(
                host_of(m32_arg(cpu, 0)),
                b[0],
                b[1],
                b[2],
                b[3],
                b[4],
                b[5],
                b[6],
                b[7],
                b[8],
                b[9],
                b[10],
                b[11],
                b[12],
                b[13],
                b[14],
                b[15],
            ),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }
}

/// CFNumberCreate(alloc, type, valuePtr) and CFNumberGetValue(number, type, valuePtr): kCFNumberLongType, CFIndexType and
/// NSIntegerType are 4 bytes on i386 and 8 on the host, kCFNumberCGFloatType a float there and a double here, so the host
/// read 8 bytes from the guest's 4 and wrote 8 into them (Left 4 Dead 2 reads display modes this way).  They become the
/// 4-byte types they are on i386.
fn number_type(t: i64) -> i64 {
    match t {
        10 | 14 | 15 => 3, // kCFNumberSInt32Type
        16 => 5,           // kCFNumberFloat32Type
        t => t,
    }
}

// FSCatalogInfo: the i386 FSPermissionInfo ends in a 4-byte reserved word where the host's has an 8-byte FileSecRef, so
// from the permissions on every field sits 4 bytes later on the host (i386 144 bytes, valence at 136; host 148, at 140).
// Handed through as is, a directory's valence came back 0 and a game sized its listing from it, then wrote every entry
// past the end of the array.
const CAT_PERM: usize = 56;
const CAT_REST32: usize = 72;
const CAT_REST64: usize = 76;
const CAT_SIZE32: usize = 144;
const CAT_SIZE64: usize = 148;

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct CatInfo([u8; CAT_SIZE64]);

const NO_CAT: CatInfo = CatInfo([0; CAT_SIZE64]);

/// # Safety
///
/// `g` a guest FSCatalogInfo.
unsafe fn cat_to_guest(h: &[u8; CAT_SIZE64], g: u32) {
    // SAFETY: per the contract.
    unsafe {
        let out = m32_h(g).cast::<u8>();
        // through userID, groupID, reserved1, userAccess, mode
        core::ptr::copy_nonoverlapping(h.as_ptr(), out, CAT_PERM + 12);
        m32_wr(g + CAT_PERM as u32 + 12, 0); // reserved2
        core::ptr::copy_nonoverlapping(h.as_ptr().add(CAT_REST64), out.add(CAT_REST32), CAT_SIZE32 - CAT_REST32);
    }
}

/// # Safety
///
/// `g` a guest FSCatalogInfo.
unsafe fn cat_from_guest(g: u32) -> CatInfo {
    let mut h = NO_CAT;
    // SAFETY: per the contract.
    unsafe {
        let from = m32_h(g).cast::<u8>();
        core::ptr::copy_nonoverlapping(from, h.0.as_mut_ptr(), CAT_PERM + 12); // fileSec stays NULL
        core::ptr::copy_nonoverlapping(
            from.add(CAT_REST32),
            h.0.as_mut_ptr().add(CAT_REST64),
            CAT_SIZE32 - CAT_REST32,
        );
    }
    h
}

/// paramErr, when a File Manager call is missing.
const PARAM_ERR: i16 = -50;

fn os_status(cpu: *mut Cpu, r: i16) -> i32 {
    // SAFETY: the callers' cpu.
    unsafe { m32_ok(cpu, i32::from(r) as u32) }
}

// PBReadForkAsync(FSForkIOParam *): the i386 block (offsets measured with clang -arch i386) is read on a queue standing
// in for the File Manager's thread, as on a Mac: ioResult is 1 while queued, then the read's result and actualCount,
// then the guest's ioCompletion(block) runs on that thread.
const FIO_COMPLETION: u32 = 12;
const FIO_RESULT: u32 = 16;
const FIO_REFNUM: u32 = 24;
const FIO_BUFFER: u32 = 32;
const FIO_REQUEST: u32 = 36;
const FIO_ACTUAL: u32 = 40;
const FIO_MODE: u32 = 44;
const FIO_OFFSET: u32 = 46;

unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: P) -> P;
    fn dispatch_async_f(queue: *const u8, ctx: P, work: unsafe extern "C" fn(P));
}

/// # Safety
///
/// `g` an ioResult field.
unsafe fn io_result<'a>(pb: u32) -> &'a AtomicI16 {
    // SAFETY: per the contract.
    unsafe { AtomicI16::from_ptr(m32_h(pb + FIO_RESULT).cast()) }
}

unsafe extern "C" fn fork_read(ctx: P) {
    type Read = unsafe extern "C" fn(i32, u16, i64, u64, P, *mut u64) -> i16;
    let pb = ctx as usize as u32;
    // SAFETY: the parameter block the guest queued.
    unsafe {
        let off = m32_h(pb + FIO_OFFSET).cast::<i64>().read_unaligned();
        let mode = m32_h(pb + FIO_MODE).cast::<u16>().read_unaligned();
        let r#ref = m32_h(pb + FIO_REFNUM).cast::<i16>().read_unaligned();
        let mut got = 0;
        let r = match host!(cs_sym(c"FSReadFork"), Read) {
            Some(rd) => {
                let buffer = m32_h(m32_rd(pb + FIO_BUFFER));
                rd(
                    r#ref.into(),
                    mode,
                    off,
                    m32_rd(pb + FIO_REQUEST).into(),
                    buffer,
                    &mut got,
                )
            }
            None => PARAM_ERR,
        };
        m32_wr(pb + FIO_ACTUAL, got as u32);
        io_result(pb).store(r, Release);
        let done = m32_rd(pb + FIO_COMPLETION);
        if done != 0 {
            let f = callback(done, c"v(u)", c"v(u)");
            if let Some(f) = func::<unsafe extern "C" fn(u32)>(f) {
                f(pb);
            }
        }
    }
}

m32_handlers! {
    // CFArrayCreate(allocator, const void **values, CFIndex n, const CFArrayCallBacks *cb): the callbacks pointer is
    // NULL or one of CF's own structures (aliased); a guest-built one would need its functions wrapped
    fn sp_array_create(_vm, cpu) {
        type F = unsafe extern "C" fn(P, *const P, i64, P) -> P;
        let n = m32_arg(cpu, 2);
        let hcb = host_callbacks(m32_arg(cpu, 3), c"CFArrayCreate");
        let vals = host_array(m32_arg(cpu, 1), n);
        let r = match host!(cf_sym(c"CFArrayCreate"), F) {
            Some(f) => f(host_of(m32_arg(cpu, 0)), vals.as_ptr(), n.into(), hcb),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }

    // CFDictionaryCreate(allocator, keys, values, n, keyCallBacks, valueCallBacks)
    fn sp_dictionary_create(_vm, cpu) {
        type F = unsafe extern "C" fn(P, *const P, *const P, i64, P, P) -> P;
        let n = m32_arg(cpu, 3);
        let hk = host_callbacks(m32_arg(cpu, 4), c"CFDictionaryCreate");
        let hv = host_callbacks(m32_arg(cpu, 5), c"CFDictionaryCreate");
        let (keys, vals) = (host_array(m32_arg(cpu, 1), n), host_array(m32_arg(cpu, 2), n));
        let r = match host!(cf_sym(c"CFDictionaryCreate"), F) {
            Some(f) => f(host_of(m32_arg(cpu, 0)), keys.as_ptr(), vals.as_ptr(), n.into(), hk, hv),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }

    // CFAllocatorCreate(allocator, CFAllocatorContext *): nine 4-byte fields on i386 (version, info, then seven
    // callbacks), nine 8-byte ones on the host; every callback becomes a host-callable slot running the guest function
    fn sp_allocator_create(_vm, cpu) {
        #[repr(C)]
        struct Ctx {
            version: i64,
            info: P,
            fns: [P; 7],
        }
        const G: [&CStr; 7] = [c"p(p)", c"v(p)", c"p(p)", c"p(iup)", c"p(piup)", c"v(pp)", c"i(iup)"];
        const H: [&CStr; 7] = [c"p(p)", c"v(p)", c"p(p)", c"p(lLp)", c"p(plLp)", c"v(pp)", c"l(lLp)"];
        type F = unsafe extern "C" fn(P, *mut Ctx) -> P;
        let c = m32_arg(cpu, 1);
        let mut r = core::ptr::null_mut();
        if c != 0 {
            let mut ctx = Ctx {
                version: i64::from(m32_rd(c) as i32),
                info: host_of(m32_rd(c + 4)),
                fns: core::array::from_fn(|i| callback(m32_rd(c + 8 + 4 * i as u32), G[i], H[i])),
            };
            if let Some(f) = host!(cf_sym(c"CFAllocatorCreate"), F) {
                r = f(host_of(m32_arg(cpu, 0)), &mut ctx);
            }
        }
        m32_ok(cpu, handle_of(r))
    }

    // CFAllocatorAllocate, CFAllocatorReallocate and CFAllocatorDeallocate with a system allocator (NULL, the default,
    // the system default, malloc): the program writes what they hand out, so it comes from the guest heap, where host
    // memory came back as a handle cell (PhysFS allocates its paths this way, under Warzone 2100).  An allocator the
    // guest made runs its own callbacks through the host, as before.
    fn sp_allocator_allocate(_vm, cpu) {
        type F = unsafe extern "C" fn(P, i64, u64) -> P;
        let (al, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if system_allocator(al) {
            return m32_ok(cpu, if n != 0 { m32_malloc(n) } else { 0 });
        }
        let r = match host!(cf_sym(c"CFAllocatorAllocate"), F) {
            Some(f) => f(host_of(al), i64::from(n as i32), m32_arg(cpu, 2).into()),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }
    fn sp_allocator_reallocate(_vm, cpu) {
        type F = unsafe extern "C" fn(P, P, i64, u64) -> P;
        let (al, p, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        if system_allocator(al) && (p == 0 || m32_in_window(m32_h(p))) {
            let r = if n == 0 {
                m32_free(p);
                0
            } else if p != 0 {
                m32_realloc(p, n)
            } else {
                m32_malloc(n)
            };
            return m32_ok(cpu, r);
        }
        let r = match host!(cf_sym(c"CFAllocatorReallocate"), F) {
            Some(f) => f(host_of(al), host_of(p), i64::from(n as i32), m32_arg(cpu, 3).into()),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }
    fn sp_allocator_deallocate(_vm, cpu) {
        type F = unsafe extern "C" fn(P, P);
        let (al, p) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if system_allocator(al) && p != 0 && u64::from(p) < M32_HANDLE_LO {
            m32_free(p);
        } else if p != 0
            && let Some(f) = host!(cf_sym(c"CFAllocatorDeallocate"), F) {
                f(host_of(al), host_of(p));
            }
        m32_ok(cpu, 0)
    }

    fn sp_bundle_function_pointer(_vm, cpu) {
        bundle_pointer(cpu, false)
    }
    fn sp_bundle_data_pointer(_vm, cpu) {
        bundle_pointer(cpu, true)
    }

    // CFDictionaryGetValueIfPresent(dict, key, const void **value): one value written back
    fn sp_dictionary_get_value_if_present(_vm, cpu) {
        type F = unsafe extern "C" fn(P, P, *mut P) -> u8;
        let mut v = core::ptr::null_mut();
        let out = m32_arg(cpu, 2);
        let r = match host!(cf_sym(c"CFDictionaryGetValueIfPresent"), F) {
            Some(f) => f(host_of(m32_arg(cpu, 0)), host_of(m32_arg(cpu, 1)), &mut v),
            None => 0,
        };
        if r != 0 && out != 0 {
            m32_wr(out, handle_of(v));
        }
        m32_ok(cpu, r.into())
    }

    // CFRunLoopTimerCreate(allocator, double fireDate, double interval, CFOptionFlags, CFIndex order, callout, ctx)
    fn sp_timer_create(_vm, cpu) {
        type F = unsafe extern "C" fn(P, f64, f64, u64, i64, P, *mut HostCtx) -> P;
        let fire = f64::from_bits(m32_arg64(cpu, 1));
        let interval = f64::from_bits(m32_arg64(cpu, 3));
        let mut ctx = NO_CTX;
        let r = match host!(cf_sym(c"CFRunLoopTimerCreate"), F) {
            Some(f) => f(
                host_of(m32_arg(cpu, 0)),
                fire,
                interval,
                m32_arg(cpu, 5).into(),
                i64::from(m32_arg(cpu, 6) as i32),
                callback(m32_arg(cpu, 7), c"v(pp)", c"v(pp)"),
                host_ctx(m32_arg(cpu, 8), &mut ctx),
            ),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }

    // CFRunLoopObserverCreate(allocator, activities, repeats, order, callout, ctx): the context as a timer's.  Passed
    // through, the i386 context crashed the host on Left 4 Dead 2's threads.
    fn sp_observer_create(_vm, cpu) {
        type F = unsafe extern "C" fn(P, u64, u8, i64, P, *mut HostCtx) -> P;
        let mut ctx = NO_CTX;
        let r = match host!(cf_sym(c"CFRunLoopObserverCreate"), F) {
            Some(f) => f(
                host_of(m32_arg(cpu, 0)),
                m32_arg(cpu, 1).into(),
                m32_arg(cpu, 2) as u8,
                i64::from(m32_arg(cpu, 3) as i32),
                callback(m32_arg(cpu, 4), c"v(pup)", c"v(pLp)"),
                host_ctx(m32_arg(cpu, 5), &mut ctx),
            ),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }

    // CFRunLoopSourceCreate(allocator, order, ctx): a version 0 context is the timer's five fields and {equal, hash,
    // schedule, cancel, perform}, ten 4-byte fields on i386.  ponytail: version 1 (Mach port sources) is refused.
    fn sp_source_create(_vm, cpu) {
        type F = unsafe extern "C" fn(P, i64, *mut HostSourceCtx) -> P;
        let f = host!(cf_sym(c"CFRunLoopSourceCreate"), F);
        let c = m32_arg(cpu, 2);
        let Some(f) = f.filter(|_| c != 0 && m32_rd(c) == 0) else {
            log_once(c"only version 0 run loop source contexts cross:", c"CFRunLoopSourceCreate");
            return m32_ok(cpu, 0);
        };
        let mut base = NO_CTX;
        host_ctx(c, &mut base);
        let mut h = HostSourceCtx {
            base,
            equal: callback(m32_rd(c + 20), c"B(pp)", c"B(pp)"),
            hash: callback(m32_rd(c + 24), c"u(p)", c"L(p)"),
            schedule: callback(m32_rd(c + 28), c"v(ppp)", c"v(ppp)"),
            cancel: callback(m32_rd(c + 32), c"v(ppp)", c"v(ppp)"),
            perform: callback(m32_rd(c + 36), c"v(p)", c"v(p)"),
        };
        let r = f(host_of(m32_arg(cpu, 0)), i64::from(m32_arg(cpu, 1) as i32), &mut h);
        m32_ok(cpu, handle_of(r))
    }

    // SCDynamicStoreCreate(allocator, name, callout, ctx), SCDynamicStoreCreateWithOptions(allocator, name, options,
    // callout, ctx) and SCNetworkReachabilitySetCallback(target, callout, ctx): the context as a timer's (Chromium in
    // Left 4 Dead 2 watches the network with them)
    fn sp_dynamic_store_create(_vm, cpu) {
        type F = unsafe extern "C" fn(P, P, P, *mut HostCtx) -> P;
        let mut ctx = NO_CTX;
        let r = match host!(host_symbol(SYSTEM_CONFIGURATION, c"SCDynamicStoreCreate"), F) {
            Some(f) => f(
                host_of(m32_arg(cpu, 0)),
                host_of(m32_arg(cpu, 1)),
                callback(m32_arg(cpu, 2), c"v(ppp)", c"v(ppp)"),
                host_ctx(m32_arg(cpu, 3), &mut ctx),
            ),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }
    fn sp_dynamic_store_create_with_options(_vm, cpu) {
        type F = unsafe extern "C" fn(P, P, P, P, *mut HostCtx) -> P;
        let mut ctx = NO_CTX;
        let r = match host!(host_symbol(SYSTEM_CONFIGURATION, c"SCDynamicStoreCreateWithOptions"), F) {
            Some(f) => f(
                host_of(m32_arg(cpu, 0)),
                host_of(m32_arg(cpu, 1)),
                host_of(m32_arg(cpu, 2)),
                callback(m32_arg(cpu, 3), c"v(ppp)", c"v(ppp)"),
                host_ctx(m32_arg(cpu, 4), &mut ctx),
            ),
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }
    fn sp_reachability_set_callback(_vm, cpu) {
        type F = unsafe extern "C" fn(P, P, *mut HostCtx) -> u8;
        let mut ctx = NO_CTX;
        let r = match host!(host_symbol(SYSTEM_CONFIGURATION, c"SCNetworkReachabilitySetCallback"), F) {
            Some(f) => f(
                host_of(m32_arg(cpu, 0)),
                callback(m32_arg(cpu, 1), c"v(pup)", c"v(pup)"),
                host_ctx(m32_arg(cpu, 2), &mut ctx),
            ),
            None => 0,
        };
        m32_ok(cpu, r.into())
    }

    // CFRunLoopTimerGetContext(timer, ctx): version and info back in the guest's layout.
    // ponytail: the callbacks come back NULL (the host holds slots, not the guest's functions); keep a map if a game
    // reads them back.
    fn sp_timer_get_context(_vm, cpu) {
        type F = unsafe extern "C" fn(P, *mut HostCtx);
        let mut h = NO_CTX;
        let c = m32_arg(cpu, 1);
        if let Some(f) = host!(cf_sym(c"CFRunLoopTimerGetContext"), F) {
            f(host_of(m32_arg(cpu, 0)), &mut h);
        }
        if c != 0 {
            m32_wr(c, h.version as u32);
            m32_wr(c + 4, handle_of(h.info));
            for i in 2..5 {
                m32_wr(c + 4 * i, 0);
            }
        }
        m32_ok(cpu, 0)
    }

    fn sp_read_stream_set_client(_vm, cpu) {
        stream_client(cpu, c"CFReadStreamSetClient")
    }
    fn sp_write_stream_set_client(_vm, cpu) {
        stream_client(cpu, c"CFWriteStreamSetClient")
    }

    // The process is ocerz, but the game asks about itself.  GetProcessBundleLocation(psn, FSRef *) answers with the
    // main bundle (the game's, by the CFProcessPath identity).  ponytail: every psn counts as the game's own; games ask
    // only about themselves.
    fn sp_get_process_bundle_location(_vm, cpu) {
        let main_bundle = host!(cf_sym(c"CFBundleGetMainBundle"), unsafe extern "C" fn() -> P);
        let copy_url = host!(cf_sym(c"CFBundleCopyBundleURL"), unsafe extern "C" fn(P) -> P);
        let get_ref = host!(cf_sym(c"CFURLGetFSRef"), unsafe extern "C" fn(P, P) -> u8);
        let release = host!(cf_sym(c"CFRelease"), unsafe extern "C" fn(P));
        let r#ref = m32_arg(cpu, 1);
        let url = match (main_bundle, copy_url) {
            (Some(m), Some(c)) => c(m()),
            _ => core::ptr::null_mut(),
        };
        // an FSRef is 80 opaque bytes on both
        let ok = !url.is_null() && r#ref != 0 && get_ref.is_some_and(|g| g(url, m32_h(r#ref)) != 0);
        if let (false, Some(release)) = (url.is_null(), release) {
            release(url);
        }
        m32_ok(cpu, if ok { 0 } else { -50i32 as u32 }) // paramErr
    }

    // SecCodeCheckValidity(code, flags, requirement): the running code is ocerz, signed by whoever built it, so a game's
    // check of its own signature against its publisher's requirement would fail (errSecCSReqFailed); it passes
    fn sp_sec_code_check_validity(_vm, cpu) {
        m32_ok(cpu, 0)
    }

    fn sp_new_ptr(_vm, cpu) {
        let v = m32_malloc(m32_arg(cpu, 0));
        m32_ok(cpu, v)
    }
    fn sp_new_ptr_clear(_vm, cpu) {
        let v = m32_calloc(1, m32_arg(cpu, 0));
        m32_ok(cpu, v)
    }
    fn sp_dispose_ptr(_vm, cpu) {
        m32_free(m32_arg(cpu, 0));
        m32_ok(cpu, 0)
    }
    // TempNewHandle(size, OSErr *), TempHLock / TempHUnlock(h, OSErr *), TempDisposeHandle(h, OSErr *)
    fn sp_temp_new_handle(_vm, cpu) {
        let h = new_handle(m32_arg(cpu, 0));
        os_err(m32_arg(cpu, 1), if h != 0 { 0 } else { -108 }); // memFullErr
        m32_ok(cpu, h)
    }
    fn sp_temp_h_lock(_vm, cpu) {
        os_err(m32_arg(cpu, 1), 0);
        m32_ok(cpu, 0)
    }
    fn sp_temp_dispose_handle(_vm, cpu) {
        let h = m32_arg(cpu, 0);
        if h != 0 {
            m32_free(m32_rd(h));
            m32_free(h);
        }
        os_err(m32_arg(cpu, 1), 0);
        m32_ok(cpu, 0)
    }
    fn sp_max_block(_vm, cpu) {
        m32_ok(cpu, 256 << 20)
    }
    fn sp_mem_error(_vm, cpu) {
        m32_ok(cpu, 0)
    }
    // CFM's GetSharedLibrary / FindSymbol: no Code Fragment Manager libraries exist; say so (an unresolved 0 is noErr,
    // and the caller would then call the symbol it never got)
    fn sp_get_shared_library(_vm, cpu) {
        m32_ok(cpu, -2804i32 as u32) // cfragNoLibraryErr
    }
    fn sp_find_symbol(_vm, cpu) {
        m32_ok(cpu, -2805i32 as u32) // cfragNoSymbolErr
    }

    // ActiveNonFloatingWindow(): Carbon's window list is gone on arm64 (the call does not resolve), and Feral's code
    // takes "no window" to mean the game lost focus, then sends its GL context a message it does not yet have (a crash
    // in makeCurrentContext while the game loads).  The app's front window answers, as the Carbon call would for it.
    fn sp_active_non_floating_window(_vm, cpu) {
        let app = m32_msg!(Obj, class(c"NSApplication"), sel(c"sharedApplication"));
        let mut w = core::ptr::null_mut();
        if !app.is_null() {
            w = m32_msg!(Obj, app, sel(c"mainWindow"));
            if w.is_null() {
                w = m32_msg!(Obj, app, sel(c"keyWindow"));
            }
        }
        if w.is_null() && !app.is_null() {
            let list = m32_msg!(Obj, app, sel(c"orderedWindows"));
            let n = if list.is_null() { 0 } else { m32_msg!(usize, list, sel(c"count")) };
            for i in 0..n {
                let c = m32_msg!(Obj, list, sel(c"objectAtIndex:"), i => usize);
                if m32_msg!(bool, c, sel(c"isVisible")) {
                    w = c;
                    break;
                }
            }
        }
        m32_ok(cpu, if w.is_null() { 0 } else { handle_of(w) })
    }

    fn sp_uc_key_translate(_vm, cpu) {
        type F = unsafe extern "C" fn(P, u16, u16, u32, u32, u32, *mut u32, u64, *mut u64, *mut u16) -> i32;
        let (dead, act, str) = (m32_arg(cpu, 6), m32_arg(cpu, 8), m32_arg(cpu, 9));
        let mut actual = 0u64;
        let r = match host!(cs_sym(c"UCKeyTranslate"), F) {
            Some(f) => f(
                host_of(m32_arg(cpu, 0)),
                m32_arg(cpu, 1) as u16,
                m32_arg(cpu, 2) as u16,
                m32_arg(cpu, 3),
                m32_arg(cpu, 4),
                m32_arg(cpu, 5),
                hptr(dead).cast(),
                m32_arg(cpu, 7).into(),
                &mut actual,
                hptr(str).cast(),
            ),
            None => PARAM_ERR.into(),
        };
        if act != 0 {
            m32_wr(act, actual as u32);
        }
        m32_ok(cpu, r as u32)
    }

    fn sp_cf_data_get_byte_ptr(_vm, cpu) {
        let ptr = host!(cf_sym(c"CFDataGetBytePtr"), unsafe extern "C" fn(P) -> *const u8);
        let len = host!(cf_sym(c"CFDataGetLength"), unsafe extern "C" fn(P) -> i64);
        let d = host_of(m32_arg(cpu, 0));
        let v = match (ptr, len) {
            (Some(ptr), Some(len)) if !d.is_null() => bytes_to_guest(ptr(d), len(d)),
            _ => 0,
        };
        m32_ok(cpu, v)
    }
    fn sp_hid_value_get_byte_ptr(_vm, cpu) {
        let ptr = cached!(usize, host_symbol(IOKIT, c"IOHIDValueGetBytePtr") as usize) as P;
        let len = cached!(usize, host_symbol(IOKIT, c"IOHIDValueGetLength") as usize) as P;
        let v = host_of(m32_arg(cpu, 0));
        let ptr = func::<unsafe extern "C" fn(P) -> *const u8>(ptr);
        let len = func::<unsafe extern "C" fn(P) -> i64>(len);
        let r = match (ptr, len) {
            (Some(ptr), Some(len)) if !v.is_null() => bytes_to_guest(ptr(v), len(v)),
            _ => 0,
        };
        m32_ok(cpu, r)
    }

    // CFDictionaryGetKeysAndValues(dict, keys, values)
    fn sp_dictionary_get_keys_and_values(_vm, cpu) {
        let count = host!(cf_sym(c"CFDictionaryGetCount"), unsafe extern "C" fn(P) -> i64);
        let f = host!(cf_sym(c"CFDictionaryGetKeysAndValues"), unsafe extern "C" fn(P, *mut P, *mut P));
        let d = host_of(m32_arg(cpu, 0));
        let (gk, gv) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        let n = match count {
            Some(count) if !d.is_null() => count(d),
            _ => 0,
        };
        let size = n.max(0) as usize + 1;
        let (mut k, mut v) = (vec![core::ptr::null_mut(); size], vec![core::ptr::null_mut(); size]);
        if let Some(f) = f.filter(|_| n != 0) {
            let kp = if gk != 0 { k.as_mut_ptr() } else { core::ptr::null_mut() };
            let vp = if gv != 0 { v.as_mut_ptr() } else { core::ptr::null_mut() };
            f(d, kp, vp);
        }
        guest_array_out(gk, &k, n);
        guest_array_out(gv, &v, n);
        m32_ok(cpu, 0)
    }
    fn sp_set_get_values(_vm, cpu) {
        get_values(cpu, c"CFSetGetCount", c"CFSetGetValues")
    }
    fn sp_bag_get_values(_vm, cpu) {
        get_values(cpu, c"CFBagGetCount", c"CFBagGetValues")
    }
    // CFArrayGetValues(array, CFRange {loc, len}, values)
    fn sp_array_get_values(_vm, cpu) {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Range {
            loc: i64,
            len: i64,
        }
        type F = unsafe extern "C" fn(P, Range, *mut P);
        let r = Range { loc: i64::from(m32_arg(cpu, 1) as i32), len: i64::from(m32_arg(cpu, 2) as i32) };
        let mut v = vec![core::ptr::null_mut(); r.len.max(0) as usize + 1];
        if r.len > 0
            && let Some(f) = host!(cf_sym(c"CFArrayGetValues"), F) {
                f(host_of(m32_arg(cpu, 0)), r, v.as_mut_ptr());
            }
        guest_array_out(m32_arg(cpu, 3), &v, r.len);
        m32_ok(cpu, 0)
    }

    fn sp_string_create_with_format(_vm, cpu) {
        let ap = (*cpu).gpr[RSP as usize] as u32 + 16;
        cf_format(cpu, ap)
    }
    fn sp_string_create_with_format_and_arguments(_vm, cpu) {
        let ap = m32_arg(cpu, 3);
        cf_format(cpu, ap)
    }
    fn sp_uuid_get_constant(_vm, cpu) {
        uuid_bytes(cpu, c"CFUUIDGetConstantUUIDWithBytes")
    }
    fn sp_uuid_create(_vm, cpu) {
        uuid_bytes(cpu, c"CFUUIDCreateWithBytes")
    }

    // IOCreatePlugInInterfaceForService(service, pluginType, interfaceType, theInterface**, theScore*): the interface is
    // a COM-style table of host function pointers (IOCFPlugInInterface, then IOHIDDeviceInterface and the like), which
    // i386 code reads as 4-byte slots; Left 4 Dead 2's input system called through one and reached NULL.  Until m32
    // hands out guest tables for them, the documented failure: the caller skips the device.
    // ponytail: no COM plug-ins for i386 (old-style HID joysticks, ForceFeedback); proxy tables as the Steam bridge's
    // would add them
    fn sp_create_plug_in_interface(_vm, cpu) {
        if m32_arg(cpu, 3) != 0 {
            m32_wr(m32_arg(cpu, 3), 0);
        }
        log_once(
            c"COM plug-in interfaces are not available to i386 code (kIOReturnUnsupported):",
            c"IOCreatePlugInInterfaceForService",
        );
        m32_ok(cpu, 0xe000_02c7) // kIOReturnUnsupported
    }

    fn sp_number_create(_vm, cpu) {
        type F = unsafe extern "C" fn(P, i64, P) -> P;
        let v = m32_arg(cpu, 2);
        let r = match host!(cf_sym(c"CFNumberCreate"), F) {
            Some(f) => {
                let ty = number_type(i64::from(m32_arg(cpu, 1) as i32));
                f(host_of(m32_arg(cpu, 0)), ty, hptr(v))
            }
            None => core::ptr::null_mut(),
        };
        m32_ok(cpu, handle_of(r))
    }
    fn sp_number_get_value(_vm, cpu) {
        type F = unsafe extern "C" fn(P, i64, P) -> u8;
        let v = m32_arg(cpu, 2);
        let r = match host!(cf_sym(c"CFNumberGetValue"), F) {
            Some(f) => {
                let ty = number_type(i64::from(m32_arg(cpu, 1) as i32));
                f(host_of(m32_arg(cpu, 0)), ty, hptr(v))
            }
            None => 0,
        };
        m32_ok(cpu, r.into())
    }

    // FSGetCatalogInfo(ref, whichInfo, catalogInfo, outName, fsSpec, parentRef)
    fn sp_fs_get_catalog_info(_vm, cpu) {
        type F = unsafe extern "C" fn(P, u32, P, P, P, P) -> i16;
        let (info, name, spec, parent) = (m32_arg(cpu, 2), m32_arg(cpu, 3), m32_arg(cpu, 4), m32_arg(cpu, 5));
        let mut h = NO_CAT;
        let r = match host!(cs_sym(c"FSGetCatalogInfo"), F) {
            Some(f) => {
                let hp = if info != 0 { h.0.as_mut_ptr().cast() } else { core::ptr::null_mut() };
                f(m32_h(m32_arg(cpu, 0)), m32_arg(cpu, 1), hp, hptr(name), hptr(spec), hptr(parent))
            }
            None => PARAM_ERR,
        };
        if info != 0 && r == 0 {
            cat_to_guest(&h.0, info);
        }
        os_status(cpu, r)
    }
    // FSGetCatalogInfoBulk(iterator, maximumObjects, actualObjects*, containerChanged*, whichInfo, catalogInfos, refs,
    // specs, names): the catalog records convert one by one and the count is an ItemCount; FSRef, FSSpec and
    // HFSUniStr255 are the same bytes to both sides
    fn sp_fs_get_catalog_info_bulk(_vm, cpu) {
        type F = unsafe extern "C" fn(P, u64, *mut u64, P, u32, P, P, P, P) -> i16;
        let (max, gact, gchg, info) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3), m32_arg(cpu, 5));
        let (refs, specs, names) = (m32_arg(cpu, 6), m32_arg(cpu, 7), m32_arg(cpu, 8));
        // the records stand CAT_SIZE64 apart, which a CatInfo's alignment would round up
        let mut h = (info != 0 && max != 0 && max < 1 << 20)
            .then(|| vec![0u64; (max as usize * CAT_SIZE64).div_ceil(8)]);
        let mut n = 0u64;
        let f = host!(cs_sym(c"FSGetCatalogInfoBulk"), F).filter(|_| h.is_some() || info == 0);
        let r = match f {
            Some(f) => {
                let hp = h.as_mut().map_or(core::ptr::null_mut(), |h| h.as_mut_ptr().cast());
                let which = m32_arg(cpu, 4);
                let it = host_of(m32_arg(cpu, 0));
                f(it, max.into(), &mut n, hptr(gchg), which, hp, hptr(refs), hptr(specs), hptr(names))
            }
            None => PARAM_ERR,
        };
        if let Some(h) = &h {
            // SAFETY: `max` records of bytes.
            let bytes = core::slice::from_raw_parts(h.as_ptr().cast::<u8>(), max as usize * CAT_SIZE64);
            for (i, rec) in bytes.as_chunks::<CAT_SIZE64>().0.iter().take(n as usize).enumerate() {
                cat_to_guest(rec, info + (i * CAT_SIZE32) as u32);
            }
        }
        if gact != 0 {
            m32_wr(gact, n as u32);
        }
        os_status(cpu, r)
    }
    fn sp_pb_read_fork_async(_vm, cpu) {
        static QUEUE: LazyLock<usize> = LazyLock::new(|| {
            // SAFETY: a new serial queue.
            unsafe { dispatch_queue_create(c"ocerz.m32.file-manager".as_ptr(), core::ptr::null_mut()) as usize }
        });
        let pb = m32_arg(cpu, 0);
        io_result(pb).store(1, Release);
        dispatch_async_f(*QUEUE as *const u8, pb as usize as P, fork_read);
        m32_ok(cpu, 0)
    }
    // FSSetCatalogInfo(ref, whichInfo, catalogInfo)
    fn sp_fs_set_catalog_info(_vm, cpu) {
        type F = unsafe extern "C" fn(P, u32, *const u8) -> i16;
        let info = m32_arg(cpu, 2);
        let h = if info != 0 { cat_from_guest(info) } else { NO_CAT };
        let r = match host!(cs_sym(c"FSSetCatalogInfo"), F) {
            Some(f) => {
                let hp = if info != 0 { h.0.as_ptr() } else { core::ptr::null() };
                f(m32_h(m32_arg(cpu, 0)), m32_arg(cpu, 1), hp)
            }
            None => PARAM_ERR,
        };
        os_status(cpu, r)
    }
}

/// C `const M32SpecialEntry[] m32_cf_specials`.
pub static M32_CF_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_NewPtr" => sp_new_ptr, c"_NewPtrClear" => sp_new_ptr_clear, c"_DisposePtr" => sp_dispose_ptr,
    c"_TempNewHandle" => sp_temp_new_handle, c"_TempHLock" => sp_temp_h_lock, c"_TempHUnlock" => sp_temp_h_lock,
    c"_TempDisposeHandle" => sp_temp_dispose_handle, c"_MaxBlock" => sp_max_block, c"_MemError" => sp_mem_error,
    c"_GetSharedLibrary" => sp_get_shared_library, c"_FindSymbol" => sp_find_symbol,
    c"_ActiveNonFloatingWindow" => sp_active_non_floating_window, c"_UCKeyTranslate" => sp_uc_key_translate,
    c"_CFDataGetBytePtr" => sp_cf_data_get_byte_ptr, c"_CFDataGetMutableBytePtr" => sp_cf_data_get_byte_ptr,
    c"_IOHIDValueGetBytePtr" => sp_hid_value_get_byte_ptr,
    c"_FSGetCatalogInfo" => sp_fs_get_catalog_info, c"_FSSetCatalogInfo" => sp_fs_set_catalog_info,
    c"_FSGetCatalogInfoBulk" => sp_fs_get_catalog_info_bulk, c"_PBReadForkAsync" => sp_pb_read_fork_async,
    c"_CFStringCreateWithFormat" => sp_string_create_with_format,
    c"_CFStringCreateWithFormatAndArguments" => sp_string_create_with_format_and_arguments,
    c"_CFUUIDGetConstantUUIDWithBytes" => sp_uuid_get_constant,
    c"_CFUUIDCreateWithBytes" => sp_uuid_create,
    c"_IOCreatePlugInInterfaceForService" => sp_create_plug_in_interface,
    c"_CFNumberCreate" => sp_number_create, c"_CFNumberGetValue" => sp_number_get_value,
    c"_CFDictionaryGetKeysAndValues" => sp_dictionary_get_keys_and_values, c"_CFSetGetValues" => sp_set_get_values,
    c"_CFBagGetValues" => sp_bag_get_values, c"_CFArrayGetValues" => sp_array_get_values,
    c"_GetProcessBundleLocation" => sp_get_process_bundle_location,
    c"_SecCodeCheckValidity" => sp_sec_code_check_validity,
    c"_CFReadStreamSetClient" => sp_read_stream_set_client,
    c"_CFWriteStreamSetClient" => sp_write_stream_set_client,
    c"_CFRunLoopTimerGetContext" => sp_timer_get_context,
    c"_CFRunLoopTimerCreate" => sp_timer_create,
    c"_CFRunLoopObserverCreate" => sp_observer_create, c"_CFRunLoopSourceCreate" => sp_source_create,
    c"_SCDynamicStoreCreate" => sp_dynamic_store_create,
    c"_SCDynamicStoreCreateWithOptions" => sp_dynamic_store_create_with_options,
    c"_SCNetworkReachabilitySetCallback" => sp_reachability_set_callback,
    c"_CFDictionaryGetValueIfPresent" => sp_dictionary_get_value_if_present,
    c"_CFBundleGetFunctionPointerForName" => sp_bundle_function_pointer,
    c"_CFBundleGetDataPointerForName" => sp_bundle_data_pointer,
    c"_CFAllocatorCreate" => sp_allocator_create, c"_CFAllocatorAllocate" => sp_allocator_allocate,
    c"_CFAllocatorReallocate" => sp_allocator_reallocate, c"_CFAllocatorDeallocate" => sp_allocator_deallocate,
    c"_CFArrayCreate" => sp_array_create,
    c"_CFDictionaryCreate" => sp_dictionary_create,
};
