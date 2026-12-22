//! The Objective-C 1 runtime of i386 guests (include/ocerz/m32_objc.h).
//!
//! Guest classes stay the structures the guest's compiler wrote (fragile ivars, 4-byte fields); their method lists
//! are searched here.  A host class is stood for by a *proxy* old_class in the window, flagged OC_CLS_HOST.  A guest
//! class whose chain reaches a proxy is *paired* with a host class made at load (objc_allocateClassPair), holding
//! every guest method as a callback slot into the guest IMP; its instances are pairs, a host object and a guest twin
//! of the guest instance_size, aliased both ways.  objc_msgSend enters a guest IMP directly, on the caller's own
//! frame; anything that reaches a proxy or a host object is sent to the host with the arguments converted by the
//! method's two encodings (i386 from runtime/apis32's .objc32 files or the guest's own method list, host from the
//! host runtime).

use crate::cpu::{Cpu, RAX, RSP};
use crate::diag;
use crate::interp::STEP_OK;
use crate::m32::{
    M32_EX_FN, M32Export, M32SpecialEntry, m32_arg, m32_g, m32_h, m32_in_window, m32_ok, m32_rd, m32_ret, m32_str,
    m32_wr,
};
use crate::m32_cross::{M32_CROSS_SELF, m32_cross, m32_export_sigs, m32_scalar_in, m32_tag_free};
use crate::m32_handle::{
    m32_alias, m32_cstring, m32_handle, m32_handle_twin_lookup, m32_host, m32_is_handle, m32_unalias,
};
use crate::m32_image::M32Image;
use crate::m32_mem::{m32_calloc, m32_free, m32_malloc, m32_static_alloc};
use crate::m32_objc_types::{encoding_notation, guest_encoding, last_variadic, notation_pointers};
use crate::m32_objcrt::api::*;
use crate::m32_objcrt::{Obj, ObjcSuper, class, msgsend, msgsend_super, sel, utf8};
use crate::types::diag_write;
use crate::util::{cs, cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{cached, env_set, m32_handlers, m32_msg, m32_msg_super, m32_table};
use core::cell::{Cell, UnsafeCell};
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicUsize, Ordering::*};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// C `OC_ISA`: the i386 old_class fields.
pub const OC_ISA: u32 = 0;
/// C `OC_SUPER`.
pub const OC_SUPER: u32 = 4;
/// C `OC_NAME`.
pub const OC_NAME: u32 = 8;
/// C `OC_INFO`.
pub const OC_INFO: u32 = 16;
/// C `OC_ISIZE`.
pub const OC_ISIZE: u32 = 20;
/// C `OC_IVARS`.
pub const OC_IVARS: u32 = 24;
/// C `OC_METHODS`.
pub const OC_METHODS: u32 = 28;
/// C `OC_PROTOCOLS`.
pub const OC_PROTOCOLS: u32 = 36;
/// C `OC_SIZE`.
pub const OC_SIZE: u32 = 48;
/// C `OC_CLS_CLASS`.
pub const OC_CLS_CLASS: u32 = 0x1;
/// C `OC_CLS_META`.
pub const OC_CLS_META: u32 = 0x2;
/// C `OC_CLS_HOST`.
pub const OC_CLS_HOST: u32 = 0x4000_0000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The runtime's recursive lock: loading, pairing and the class and selector tables.
struct Big;

fn big_mutex() -> *mut libc::pthread_mutex_t {
    static LOCK: LazyLock<usize> = LazyLock::new(|| {
        // SAFETY: fresh storage and a local attribute.
        unsafe {
            let m = Box::into_raw(Box::new(core::mem::zeroed::<libc::pthread_mutex_t>()));
            let mut a: libc::pthread_mutexattr_t = core::mem::zeroed();
            libc::pthread_mutexattr_init(&mut a);
            libc::pthread_mutexattr_settype(&mut a, libc::PTHREAD_MUTEX_RECURSIVE);
            libc::pthread_mutex_init(m, &a);
            libc::pthread_mutexattr_destroy(&mut a);
            m as usize
        }
    });
    *LOCK as *mut libc::pthread_mutex_t
}

impl Big {
    fn lock() -> Big {
        // SAFETY: an initialized mutex.
        unsafe { libc::pthread_mutex_lock(big_mutex()) };
        Big
    }
}

impl Drop for Big {
    fn drop(&mut self) {
        // SAFETY: held by this thread.
        unsafe { libc::pthread_mutex_unlock(big_mutex()) };
    }
}

/// The tables, each locked only for the access.
#[derive(Default)]
struct Tables {
    sel_by_name: HashMap<Vec<u8>, u32>,
    sel_host: HashMap<u32, usize>,
    sel_guest: HashMap<usize, u32>,
    guest_classes: HashSet<u32>,
    class_by_name: HashMap<Vec<u8>, u32>,
    proxy_of: HashMap<usize, u32>,
    host_of: HashMap<u32, usize>,
    pair_guest: HashMap<usize, u32>,
    /// A guest class's method lists, newest first.
    methods: HashMap<u32, Vec<u32>>,
    /// (class, sel) to IMP.
    cache: HashMap<(u32, u32), u32>,
    initialized: HashSet<u32>,
    /// A host IMP m32 installed to the guest method's types.
    imp_types: HashMap<usize, u32>,
    /// Encodings to the export that sends with them.
    sends: HashMap<Vec<u8>, usize>,
    sel_flags: HashMap<usize, u32>,
}

static G: LazyLock<Mutex<Tables>> = LazyLock::new(Mutex::default);

fn g() -> MutexGuard<'static, Tables> {
    lock(&G)
}

fn rd(a: u32) -> u32 {
    m32_rd(a)
}

/// The guest string at `a`.
fn gstr(a: u32) -> &'static [u8] {
    // SAFETY: a string of the guest's images or heap, kept while used.
    unsafe { m32_str(a) }
}

fn gptr(a: u32) -> *const c_char {
    m32_h(a).cast()
}

fn ret(cpu: *mut Cpu, v: u32) -> i32 {
    // SAFETY: the callers' cpu.
    unsafe { m32_ok(cpu, v) }
}

fn log_once(what: &str, name: &[u8]) {
    let (what, name) = (
        CString::new(what).unwrap_or_default(),
        CString::new(name).unwrap_or_default(),
    );
    // SAFETY: C strings.
    unsafe { crate::m32_bridge::m32_log_once(what.as_ptr(), name.as_ptr()) };
}

fn cstring_of(s: &[u8]) -> CString {
    CString::new(s).unwrap_or_default()
}

fn guest_cstring(s: *const c_char) -> u32 {
    // SAFETY: a C string of the host's.
    unsafe { m32_cstring(s) }
}

// ---- selectors ----

fn sel_intern(name: &[u8], candidate: u32) -> u32 {
    let mut t = g();
    if let Some(&v) = t.sel_by_name.get(name) {
        if gstr(v) == name {
            return v;
        }
    }
    let name_c = cstring_of(name);
    let v = if candidate != 0 {
        candidate
    } else {
        guest_cstring(name_c.as_ptr())
    };
    t.sel_by_name.insert(name.to_vec(), v);
    // SAFETY: a C string.
    let hs = unsafe { sel_registerName(name_c.as_ptr()) } as usize;
    t.sel_host.insert(v, hs);
    t.sel_guest.insert(hs, v);
    v
}

/// Port of C `m32_sel_guest` (src/m32_objc.c:101).
///
/// # Safety
///
/// `host_sel` null or a selector.
pub unsafe fn m32_sel_guest(host_sel: *mut c_void) -> u32 {
    if host_sel.is_null() {
        return 0;
    }
    let _big = Big::lock();
    let found = g().sel_guest.get(&(host_sel as usize)).copied();
    // SAFETY: per the contract.
    found.unwrap_or_else(|| sel_intern(unsafe { cstr_bytes(sel_getName(host_sel)) }, 0))
}

fn sel_host_locked(v: u32) -> Obj {
    if v == 0 {
        return core::ptr::null_mut();
    }
    let h = g().sel_host.get(&v).copied();
    match h {
        Some(h) => h as Obj,
        // a selector string the guest made itself
        None => {
            let s = sel_intern(gstr(v), 0);
            g().sel_host.get(&s).copied().unwrap_or(0) as Obj
        }
    }
}

/// Port of C `m32_sel_host` (src/m32_objc.c:123).
///
/// # Safety
///
/// `v` 0 or a guest selector.
pub unsafe fn m32_sel_host(v: u32) -> *mut c_void {
    if v == 0 {
        return core::ptr::null_mut();
    }
    let _big = Big::lock();
    sel_host_locked(v)
}

// ---- classes ----

fn is_guest_class(c: u32) -> bool {
    c != 0 && g().guest_classes.contains(&c)
}

fn is_proxy(c: u32) -> bool {
    c != 0 && !is_guest_class(c) && g().host_of.contains_key(&c)
}

fn is_meta(c: u32) -> bool {
    rd(c + OC_INFO) & OC_CLS_META != 0
}

fn cname(c: u32) -> &'static [u8] {
    let n = rd(c + OC_NAME);
    if n != 0 { gstr(n) } else { b"?" }
}

fn proxy_for(h: Obj) -> u32 {
    if h.is_null() {
        return 0;
    }
    if let Some(&v) = g().proxy_of.get(&(h as usize)) {
        return v;
    }
    // SAFETY: a class of the host's.
    unsafe {
        let meta = class_isMetaClass(h);
        let p = m32_static_alloc(OC_SIZE, 16);
        g().proxy_of.insert(h as usize, p);
        g().host_of.insert(p, h as usize);
        m32_wr(p + OC_NAME, guest_cstring(class_getName(h)));
        m32_wr(p + OC_INFO, if meta { OC_CLS_META } else { OC_CLS_CLASS } | OC_CLS_HOST);
        m32_wr(p + OC_ISIZE, class_getInstanceSize(h) as u32);
        m32_wr(p + OC_SUPER, proxy_for(class_getSuperclass(h)));
        m32_wr(p + OC_ISA, if meta { 0 } else { proxy_for(object_getClass(h)) });
        p
    }
}

fn class_by_name(name: &[u8]) -> u32 {
    if let Some(&v) = g().class_by_name.get(name) {
        if cname(v) == name {
            return v;
        }
    }
    // SAFETY: a C string.
    let hc = unsafe { objc_getClass(cstring_of(name).as_ptr()) };
    if hc.is_null() { 0 } else { proxy_for(hc) }
}

/// Port of C `m32_class_host` (src/m32_objc.c:201): the host class of a guest class or proxy, pairing on demand.
///
/// # Safety
///
/// `c` 0 or a guest class.
pub unsafe fn m32_class_host(c: u32) -> *mut c_void {
    if c == 0 {
        return core::ptr::null_mut();
    }
    {
        let _big = Big::lock();
        if !g().host_of.contains_key(&c) && is_guest_class(c) {
            // SAFETY: a guest class.
            unsafe { ensure_pair(if is_meta(c) { 0 } else { c }) };
        }
    }
    g().host_of.get(&c).copied().unwrap_or(0) as Obj
}

/// Port of C `m32_class_guest` (src/m32_objc.c:216).
///
/// # Safety
///
/// `h` null or a class.
pub unsafe fn m32_class_guest(h: *mut c_void) -> u32 {
    if h.is_null() {
        return 0;
    }
    let _big = Big::lock();
    let pair = g().pair_guest.get(&(h as usize)).copied();
    pair.unwrap_or_else(|| proxy_for(h))
}

// ---- objects ----

fn guest_class_of(obj: u32) -> u32 {
    if m32_is_handle(obj) != 0 {
        return 0;
    }
    let isa = rd(obj);
    if is_guest_class(isa) { isa } else { 0 }
}

/// Port of C `m32_objc_to_host` (src/m32_objc.c:244): the host object for a guest value.
///
/// # Safety
///
/// `v` 0 or a guest object, class, block or handle.
pub unsafe fn m32_objc_to_host(v: u32) -> *mut c_void {
    if v == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: a guest value, per the contract.
    unsafe {
        if m32_is_handle(v) != 0 {
            return m32_host(v);
        }
        let h = m32_host(v);
        if h != m32_h(v) {
            return h; // an alias: a twin, a CFSTR, a data placeholder
        }
        if is_guest_class(v) || is_proxy(v) {
            return m32_class_host(v);
        }
        if crate::m32_blocks::m32_is_guest_block(v) != 0 {
            // a block is an object too: -copy, -release, in collections
            return crate::m32_blocks::m32_block_to_host(v, core::ptr::null(), core::ptr::null());
        }
        let gc = guest_class_of(v);
        if gc != 0 {
            // a guest object with no twin yet: give it one
            let hc = m32_class_host(gc);
            let obj = if hc.is_null() { hc } else { class_createInstance(hc, 0) };
            if !obj.is_null() {
                m32_alias(v, obj);
                return obj;
            }
        }
        m32_h(v) // a guest object the host only passes around
    }
}

// A pair's twin lives as long as its host object.  Each twin m32 makes hangs a reaper on its host object as an
// associated object; the host releases it as the object is destroyed, and the reaper takes the alias back and frees the
// twin.  Kept, the alias outlived the object: the next object malloc placed at that address answered the dead one's
// twin, isa and all.  Adium's AICachedUserIconSource -init releases a second instance and returns the shared one; an
// AutoHyperlinks scanner allocated where that instance had been got its twin, ran the icon source's -init and came back
// as the icon source (OCERZ_NO_M32_REAP=1 keeps every twin).

#[repr(C)]
struct Reap {
    guest: u32,
    host: Obj,
}

static G_REAPER: AtomicUsize = AtomicUsize::new(0);
static G_REAP_KEY: u8 = 0;

unsafe extern "C" fn reaper_dealloc(this: Obj, cmd: Obj) {
    // SAFETY: a reaper's indexed ivars hold its Reap; then NSObject's dealloc.
    unsafe {
        let r = &*object_getIndexedIvars(this).cast::<Reap>();
        m32_unalias(r.guest, r.host);
        m32_free(r.guest);
        let mut sup = ObjcSuper {
            receiver: this,
            super_class: class_getSuperclass(G_REAPER.load(Acquire) as Obj),
        };
        m32_msg_super!((), &mut sup, cmd);
    }
}

fn make_reaper() {
    // SAFETY: a class made and registered once.
    unsafe {
        let c = objc_allocateClassPair(class(c"NSObject"), c"M32TwinReaper".as_ptr(), 0);
        if c.is_null() {
            return;
        }
        class_addMethod(c, sel(c"dealloc"), reaper_dealloc as *const c_void, c"v@:".as_ptr());
        objc_registerClassPair(c);
        G_REAPER.store(c as usize, Release);
    }
}

/// # Safety
///
/// `host` an object, `twin` its guest twin.
unsafe fn reap_with(host: Obj, twin: u32) {
    if env_set!(c"OCERZ_NO_M32_REAP") {
        return;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(make_reaper);
    let reaper = G_REAPER.load(Acquire) as Obj;
    // SAFETY: per the contract.
    unsafe {
        let r = if reaper.is_null() {
            reaper
        } else {
            class_createInstance(reaper, size_of::<Reap>())
        };
        if r.is_null() {
            return;
        }
        object_getIndexedIvars(r)
            .cast::<Reap>()
            .write(Reap { guest: twin, host });
        objc_setAssociatedObject(host, (&raw const G_REAP_KEY).cast(), r, 1); // RETAIN_NONATOMIC
        m32_msg!((), r, sel(c"release"));
    }
}

/// Port of C `m32_objc_to_guest` (src/m32_objc.c:307): the guest value for a host object.
///
/// # Safety
///
/// `h` null or a host object.
pub unsafe fn m32_objc_to_guest(h: *mut c_void) -> u32 {
    if h.is_null() {
        return 0;
    }
    if m32_in_window(h) {
        return m32_g(h);
    }
    // SAFETY: a host object, per the contract.
    unsafe {
        let v = m32_handle_twin_lookup(h);
        if v != 0 {
            return v;
        }
        if object_isClass(h) {
            return m32_class_guest(h);
        }
        let hc = object_getClass(h);
        let paired = {
            let _big = Big::lock();
            if hc.is_null() {
                None
            } else {
                g().pair_guest.get(&(hc as usize)).copied()
            }
        };
        if let Some(gc) = paired {
            // a host instance of a paired class: its guest twin
            let size = rd(gc + OC_ISIZE);
            let twin = m32_calloc(1, size.max(4));
            m32_wr(twin, gc);
            m32_alias(twin, h);
            reap_with(h, twin);
            return twin;
        }
        let v = m32_handle(h);
        if v != 0 && m32_is_handle(v) != 0 && rd(v) == 0 {
            m32_wr(v, m32_class_guest(hc)); // a handle's isa word: the proxy of its class
        }
        v
    }
}

// ---- method lookup in guest classes ----

/// The IMP of `s` in a method list, and its types.
fn list_find(list: u32, s: u32) -> Option<(u32, u32)> {
    if list == 0 {
        return None;
    }
    let n = rd(list + 4);
    (0..n.min(65536))
        .map(|i| list + 8 + 12 * i)
        .find(|&m| rd(m) == s)
        .map(|m| (rd(m + 8), rd(m + 4)))
}

/// The guest IMP for `s` starting at class `c`; `Err` the proxy the walk reached.
fn lookup(mut c: u32, s: u32) -> Result<u32, u32> {
    for _ in 0..64 {
        if c == 0 {
            break;
        }
        if !is_guest_class(c) {
            return Err(c);
        }
        let mut t = g();
        if let Some(&imp) = t.cache.get(&(c, s)) {
            return Ok(imp);
        }
        let found = t
            .methods
            .get(&c)
            .and_then(|l| l.iter().find_map(|&list| list_find(list, s).filter(|f| f.0 != 0)));
        if let Some((imp, _)) = found {
            t.cache.insert((c, s), imp);
            return Ok(imp);
        }
        drop(t);
        c = rd(c + OC_SUPER);
    }
    Err(0)
}

fn add_list(cls: u32, list: u32) {
    if list == 0 {
        return;
    }
    let mut t = g();
    t.methods.entry(cls).or_default().insert(0, list); // categories added later win, as in the runtime
    t.cache.clear();
}

fn fix_list_sels(list: u32) {
    let n = if list != 0 { rd(list + 4) } else { 0 };
    for i in 0..n.min(65536) {
        let m = list + 8 + 12 * i;
        let s = rd(m);
        if s != 0 {
            m32_wr(m, sel_intern(gstr(s), s));
        }
    }
}

// ---- pairing ----

/// # Safety
///
/// `target` a class being made, `lookup_super` null or a class, `list` a guest method list.
unsafe fn add_host_methods(target: Obj, lookup_super: Obj, list: u32) {
    let n = if list != 0 { rd(list + 4) } else { 0 };
    for i in 0..n.min(65536) {
        let m = list + 8 + 12 * i;
        let imp = rd(m + 8);
        let types = rd(m + 4);
        let gt = (types != 0).then(|| gstr(types));
        // SAFETY: per the contract.
        unsafe {
            let hs = m32_sel_host(rd(m));
            // host types: the overridden host method's, else the guest's own (the runtime reads offsets fine; names
            // may hold digits (_Select1st))
            let over = if lookup_super.is_null() {
                lookup_super
            } else {
                class_getInstanceMethod(lookup_super, hs)
            };
            let (ht, own): (&[u8], bool) = if over.is_null() {
                (gt.unwrap_or(b"v@:"), true)
            } else {
                (cstr_bytes(method_getTypeEncoding(over)), false)
            };
            let name = cstr_bytes(sel_getName(hs));
            let notes = gt.and_then(|gt| Some((encoding_notation(gt, 512)?, encoding_notation(ht, 512)?)));
            let (Some(gt), Some((mut gn, mut hn))) = (gt, notes) else {
                log_once("a guest method has an encoding m32 cannot carry:", name);
                continue;
            };
            // overriding the host's: an NSError ** or an NSRangePointer the host hands it reaches it as a guest copy
            // (src/m32_callback.rs)
            if !own && gt.contains(&b'^') {
                if let Some((a, b)) = notation_pointers(name, gt, ht, 512, 512) {
                    (gn, hn) = (a, b);
                }
            }
            let paren = |s: &[u8]| s.iter().position(|&c| c == b'(').map(|at| s.len() - at);
            if let (Some(a), Some(b)) = (paren(&gn), paren(&hn)) {
                if a != b {
                    let why = [name, b" guest ", gt, b" host ", ht].concat();
                    log_once("guest and host encodings disagree:", &why);
                }
            }
            let (gn, hn) = (cstring_of(&gn), cstring_of(&hn));
            let h = crate::m32_callback::m32_callback(imp, gn.as_ptr(), hn.as_ptr());
            if !h.is_null() {
                class_replaceMethod(target, hs, h, cstring_of(ht).as_ptr());
                g().imp_types.insert(h as usize, types); // the guest's own encoding of it
            }
        }
    }
}

fn class_lists(c: u32, max: usize) -> Vec<u32> {
    g().methods
        .get(&c)
        .map(|l| l.iter().take(max).copied().collect())
        .unwrap_or_default()
}

// The image a paired class came from, for NSBundle's bundleForClass:, which asks class_getImageName: a class made at
// run time has none, so Sparkle's window controllers looked for their nibs in the main bundle and stopped VLC 1.1 with
// "Invalid parameter not satisfying: windowNibPath".  The hook takes a lock of its own, which nothing holds while
// calling into the runtime (OCERZ_NO_M32_IMAGE_NAME=1 leaves the hook out).

/// (class, path).
static G_CLASS_IMAGES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static G_PREV_IMAGE_NAME: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn class_image_name(cls: Obj, out: *mut *const c_char) -> bool {
    let path = lock(&G_CLASS_IMAGES).iter().find(|e| e.0 == cls as usize).map(|e| e.1);
    if let Some(path) = path {
        // SAFETY: the hook's out parameter.
        unsafe { *out = path as *const c_char };
        return true;
    }
    let prev = G_PREV_IMAGE_NAME.load(Acquire);
    if prev == 0 {
        return false;
    }
    // SAFETY: the hook this one replaced.
    unsafe {
        let prev: crate::m32_objcrt::ImageNameHook = core::mem::transmute(prev);
        prev(cls, out)
    }
}

/// # Safety
///
/// `hc` a class paired with guest class `c`.
unsafe fn remember_image(hc: Obj, c: u32) {
    if env_set!(c"OCERZ_NO_M32_IMAGE_NAME") {
        return;
    }
    let at = u64::from(c);
    let path = crate::m32_dyld::m32_images()
        .find(|i| at >= u64::from(i.lo) && at < u64::from(i.hi))
        .map(|i| i.path.as_ptr() as usize);
    let Some(path) = path else { return };
    {
        let mut images = lock(&G_CLASS_IMAGES);
        // SAFETY: per the contract.
        for k in [hc, unsafe { object_getClass(hc) }] {
            if images.len() < 8192 {
                images.push((k as usize, path));
            }
        }
    }
    static HOOKED: std::sync::Once = std::sync::Once::new();
    HOOKED.call_once(|| {
        let mut prev = None;
        // SAFETY: a hook of the runtime's shape.
        unsafe { objc_setHook_getImageName(class_image_name, &mut prev) };
        G_PREV_IMAGE_NAME.store(prev.map_or(0, |f| f as usize), Release);
    });
}

// Key-value coding reaches an instance variable directly when no accessor answers, and a paired host class has none of
// the guest's: Sparkle's update prompt binds its nib to two BOOL ivars, and KVC raised valueForUndefinedKey:.  The pair
// answers valueForUndefinedKey: and setValue:forUndefinedKey: from the guest ivar named key or _key in the guest twin, a
// number boxed or unboxed by its type, an object converted (and, set, retained, the old one released), and the
// superclass's answer, which raises, for any other key (OCERZ_NO_M32_KVC=1 leaves them out, and the nib outlets below).

/// (offset, type) of the ivar.
fn guest_ivar(cls: u32, key: &[u8], exact: bool) -> Option<(u32, &'static [u8])> {
    let under = if exact { key.to_vec() } else { [b"_", key].concat() };
    let under = &under[..under.len().min(255)];
    let mut c = cls;
    while c != 0 && is_guest_class(c) {
        let list = rd(c + OC_IVARS);
        let n = if list != 0 { rd(list) } else { 0 };
        for i in 0..n.min(4096) {
            let iv = list + 4 + 12 * i;
            let (name, t) = (rd(iv), rd(iv + 4));
            let nm = if name != 0 { gstr(name) } else { b"" };
            if t != 0 && (nm == key || nm == under) {
                return Some((rd(iv + 8), gstr(t)));
            }
        }
        c = rd(c + OC_SUPER);
    }
    None
}

/// # Safety
///
/// `this` an object of a paired class.
unsafe fn kvc_super(this: Obj, cmd: Obj, a: Obj, b: Option<Obj>) -> Obj {
    // SAFETY: per the contract.
    unsafe {
        let mut sup = ObjcSuper {
            receiver: this,
            super_class: class_getSuperclass(object_getClass(this)),
        };
        match b {
            Some(b) => {
                m32_msg_super!((), &mut sup, cmd, a => Obj, b => Obj);
                core::ptr::null_mut()
            }
            None => m32_msg_super!(Obj, &mut sup, cmd, a => Obj),
        }
    }
}

fn read<T: Copy>(a: u32) -> T {
    // SAFETY: a scalar of a guest object.
    unsafe { m32_h(a).cast::<T>().read_unaligned() }
}

fn write<T>(a: u32, v: T) {
    // SAFETY: a scalar of a guest object.
    unsafe { m32_h(a).cast::<T>().write_unaligned(v) }
}

/// The NSNumber of a scalar ivar, null for another type.
///
/// # Safety
///
/// `at` the ivar.
unsafe fn kvc_number(ty: u8, at: u32) -> Obj {
    let num = class(c"NSNumber");
    // SAFETY: NSNumber's constructors.
    unsafe {
        let int = |v: i64| m32_msg!(Obj, num, sel(c"numberWithLongLong:"), v => i64);
        let uint = |v: u64| m32_msg!(Obj, num, sel(c"numberWithUnsignedLongLong:"), v => u64);
        let double = |v: f64| m32_msg!(Obj, num, sel(c"numberWithDouble:"), v => f64);
        let wide = || u64::from(rd(at)) | u64::from(rd(at + 4)) << 32;
        match ty {
            b'c' => m32_msg!(Obj, num, sel(c"numberWithChar:"), read::<i8>(at) => i8),
            b'B' => m32_msg!(Obj, num, sel(c"numberWithBool:"), read::<u8>(at) != 0 => bool),
            b'C' => uint(read::<u8>(at).into()),
            b's' => int(read::<i16>(at).into()),
            b'S' => uint(read::<u16>(at).into()),
            b'i' | b'l' => int((rd(at) as i32).into()),
            b'I' | b'L' => uint(rd(at).into()),
            b'q' => int(wide() as i64),
            b'Q' => uint(wide()),
            b'f' => double(read::<f32>(at).into()),
            b'd' => double(read::<f64>(at)),
            _ => core::ptr::null_mut(),
        }
    }
}

/// The key's ivar in the guest twin of `this`: (address, type).
///
/// # Safety
///
/// `this` an object, `key` nil or an NSString.
unsafe fn kvc_ivar(this: Obj, key: Obj) -> Option<(u32, &'static [u8])> {
    // SAFETY: per the contract.
    unsafe {
        let k = if key.is_null() { core::ptr::null() } else { utf8(key) };
        let v = m32_objc_to_guest(this);
        if k.is_null() || v == 0 {
            return None;
        }
        let (off, ty) = guest_ivar(rd(v + OC_ISA), cstr_bytes(k), false)?;
        Some((v + off, ty))
    }
}

unsafe extern "C" fn kvc_get(this: Obj, cmd: Obj, key: Obj) -> Obj {
    // SAFETY: the pair's valueForUndefinedKey:.
    unsafe {
        let Some((at, ty)) = kvc_ivar(this, key) else {
            return kvc_super(this, cmd, key, None);
        };
        let first = ty.first().copied().unwrap_or(0);
        if first == b'@' {
            return m32_objc_to_host(rd(at));
        }
        let boxed = kvc_number(first, at);
        if boxed.is_null() {
            kvc_super(this, cmd, key, None)
        } else {
            boxed
        }
    }
}

unsafe extern "C" fn kvc_set(this: Obj, cmd: Obj, value: Obj, key: Obj) {
    // SAFETY: the pair's setValue:forUndefinedKey:.
    unsafe {
        let Some((at, ty)) = kvc_ivar(this, key) else {
            kvc_super(this, cmd, value, Some(key));
            return;
        };
        let first = ty.first().copied().unwrap_or(0);
        if first == b'@' {
            let old = m32_objc_to_host(rd(at));
            if !value.is_null() {
                m32_msg!(Obj, value, sel(c"retain"));
            }
            m32_wr(at, m32_objc_to_guest(value));
            if !old.is_null() {
                m32_msg!((), old, sel(c"release"));
            }
            return;
        }
        let v = if value.is_null() {
            0
        } else {
            m32_msg!(i64, value, sel(c"longLongValue"))
        };
        let d = || {
            if value.is_null() {
                0.0
            } else {
                m32_msg!(f64, value, sel(c"doubleValue"))
            }
        };
        match first {
            b'c' | b'C' | b'B' => write(at, v as u8),
            b's' | b'S' => write(at, v as u16),
            b'i' | b'I' | b'l' | b'L' => m32_wr(at, v as u32),
            b'q' | b'Q' => {
                m32_wr(at, v as u32);
                m32_wr(at + 4, (v as u64 >> 32) as u32);
            }
            b'f' => write(at, d() as f32),
            b'd' => write(at, d()),
            _ => {
                kvc_super(this, cmd, value, Some(key));
            }
        }
    }
}

// A nib outlet whose owner has no setter is set straight into the instance variable of that name, retained (what
// AppKit's NSNibOutletConnector does), and a paired host class has none of the guest's: every such outlet of a guest
// owner stayed nil.  Sparkle's update prompt shrinks its window by its moreInfoView's height, and with that nil the
// prompt opened 0 high, a modal window no one could see.  The connector sets the guest twin's ivar itself when its
// source is a pair without the setter.

static G_ESTABLISH: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn outlet_establish(this: Obj, cmd: Obj) {
    // SAFETY: an NSNibOutletConnector's establishConnection.
    unsafe {
        let src = m32_msg!(Obj, this, sel(c"source"));
        let dst = m32_msg!(Obj, this, sel(c"destination"));
        let label = m32_msg!(Obj, this, sel(c"label"));
        let k = if label.is_null() {
            core::ptr::null()
        } else {
            utf8(label)
        };
        let k = if k.is_null() { b"" } else { cstr_bytes(k) };
        let v = if !src.is_null() && !k.is_empty() {
            m32_objc_to_guest(src)
        } else {
            0
        };
        let mut found = None;
        if v != 0 && m32_is_handle(v) == 0 && guest_class_of(v) != 0 && is_guest_class(rd(v + OC_ISA)) {
            let mut setter = [&b"set"[..], &[k[0].to_ascii_uppercase()], &k[1..], b":"].concat();
            setter.truncate(299);
            let setter = sel_registerName(cstring_of(&setter).as_ptr());
            if !m32_msg!(bool, src, sel(c"respondsToSelector:"), setter => Obj) {
                found = guest_ivar(rd(v + OC_ISA), k, true);
            }
        }
        match found.filter(|f| f.1.first() == Some(&b'@')) {
            Some((off, _)) => {
                let at = v + off;
                let old = m32_objc_to_host(rd(at));
                if !dst.is_null() {
                    m32_msg!(Obj, dst, sel(c"retain"));
                }
                m32_wr(at, m32_objc_to_guest(dst));
                if !old.is_null() {
                    m32_msg!((), old, sel(c"release"));
                }
            }
            None => {
                let orig: unsafe extern "C" fn(Obj, Obj) = core::mem::transmute(G_ESTABLISH.load(Acquire));
                orig(this, cmd);
            }
        }
    }
}

/// Once AppKit is loaded.
fn hook_outlets() {
    static HOOK: Mutex<()> = Mutex::new(());
    let _held = lock(&HOOK);
    if G_ESTABLISH.load(Acquire) != 0 {
        return;
    }
    let c = class(c"NSNibOutletConnector");
    // SAFETY: AppKit's class and method.
    unsafe {
        let m = if c.is_null() {
            c
        } else {
            class_getInstanceMethod(c, sel(c"establishConnection"))
        };
        if !m.is_null() {
            let old = method_setImplementation(m, outlet_establish as *const c_void);
            G_ESTABLISH.store(old as usize, Release);
        }
    }
}

/// # Safety
///
/// `c` 0 or a guest class, under the big lock.
unsafe fn ensure_pair(c: u32) {
    if c == 0 || g().host_of.contains_key(&c) {
        return;
    }
    // SAFETY: guest classes and the host's.
    unsafe {
        let sup = rd(c + OC_SUPER);
        let hsup = if is_guest_class(sup) {
            ensure_pair(sup);
            m32_class_host(sup)
        } else {
            m32_class_host(sup)
        };
        if hsup.is_null() {
            log_once("a guest root class (no NSObject ancestor) is not supported:", cname(c));
            return;
        }
        let mut name = cname(c)[..cname(c).len().min(299)].to_vec();
        let mut hc = objc_allocateClassPair(hsup, cstring_of(&name).as_ptr(), 0);
        if hc.is_null() {
            // the host has a class by that name
            name = [b"M32_", cname(c)].concat();
            name.truncate(299);
            hc = objc_allocateClassPair(hsup, cstring_of(&name).as_ptr(), 0);
        }
        if hc.is_null() {
            return;
        }
        for &list in class_lists(c, 32).iter().rev() {
            add_host_methods(hc, hsup, list);
        }
        let meta = rd(c + OC_ISA);
        for &list in class_lists(meta, 32).iter().rev() {
            add_host_methods(object_getClass(hc), object_getClass(hsup), list);
        }
        // the host checks conformance itself (AppKit gives a text input context only to an NSTextInputClient; without
        // one, interpretKeyEvents: sends insertText: up the chain to NSBeep).  protocol_list: next, count, list[];
        // old_protocol: isa, name, ... - ponytail: protocols a category adopts are not added
        let mut pl = rd(c + OC_PROTOCOLS);
        while pl != 0 {
            for i in 0..rd(pl + 4).min(256) {
                let pn = rd(rd(pl + 8 + 4 * i) + 4);
                let p = objc_getProtocol(gptr(pn));
                if p.is_null() {
                    log_once("a guest class adopts a protocol the host does not know:", gstr(pn));
                } else {
                    class_addProtocol(hc, p);
                }
            }
            pl = rd(pl);
        }
        if !env_set!(c"OCERZ_NO_M32_KVC") {
            // class_addMethod leaves a guest class's own versions be
            class_addMethod(
                hc,
                sel(c"valueForUndefinedKey:"),
                kvc_get as *const c_void,
                c"@@:@".as_ptr(),
            );
            class_addMethod(
                hc,
                sel(c"setValue:forUndefinedKey:"),
                kvc_set as *const c_void,
                c"v@:@@".as_ptr(),
            );
            if G_ESTABLISH.load(Acquire) == 0 {
                hook_outlets();
            }
        }
        objc_registerClassPair(hc);
        let hmeta = object_getClass(hc);
        {
            let mut t = g();
            t.host_of.insert(c, hc as usize);
            t.host_of.insert(meta, hmeta as usize);
            t.pair_guest.insert(hc as usize, c);
            t.pair_guest.insert(hmeta as usize, meta);
        }
        remember_image(hc, c);
    }
}

// ---- loading an image's __OBJC ----

struct Loads {
    img: usize,
    classes: Vec<u32>,
    cats: Vec<u32>,
}

static G_LOADS: Mutex<Vec<Loads>> = Mutex::new(Vec::new());

// An image's protocols (__OBJC,__protocol: old_protocol {isa, name, protocol_list, instance_methods, class_methods},
// 20 bytes each) get host twins of the same name, adopting the same protocols, and each guest protocol is aliased to its
// twin.  @protocol(X) in i386 code is the guest structure: handed to conformsToProtocol:, libobjc read it as its own
// protocol_t and faulted (Adium), and a paired class could adopt only the protocols the host already had.  The host one
// is used where it exists.  ponytail: method descriptions are not copied; conformance is what is checked.

/// Registers `made[i]` after the protocols it adopts that this image makes too: the host refuses to add a protocol still
/// under construction.  A registered one is cleared from `made`.
///
/// # Safety
///
/// `base` the image's protocols, `made` the ones under construction.
unsafe fn register_protocol(base: u32, made: &mut [Obj], i: usize, depth: u32) {
    let p = made[i];
    if p.is_null() || depth > 64 {
        return;
    }
    made[i] = core::ptr::null_mut(); // visited: a cycle ends here
    let mut pl = rd(base + 20 * i as u32 + 8);
    // SAFETY: per the contract.
    unsafe {
        while pl != 0 {
            for k in 0..rd(pl + 4).min(256) {
                let sub = rd(pl + 8 + 4 * k);
                let nm = if sub != 0 { rd(sub + 4) } else { 0 };
                if nm == 0 {
                    continue;
                }
                // adopted from this image: registered first
                for j in 0..made.len() {
                    if !made[j].is_null() && cstr_bytes(protocol_getName(made[j])) == gstr(nm) {
                        register_protocol(base, made, j, depth + 1);
                    }
                }
                let q = objc_getProtocol(gptr(nm));
                if !q.is_null() && q != p {
                    protocol_addProtocol(p, q);
                }
            }
            pl = rd(pl);
        }
        objc_registerProtocol(p);
    }
}

/// # Safety
///
/// `img` a loaded image.
unsafe fn host_protocols(img: &M32Image, slide: u32) {
    // SAFETY: a loaded image's sections.
    unsafe {
        let Some(ps) = crate::m32_dyld::m32_section(img, c"__OBJC".as_ptr(), c"__protocol".as_ptr()).as_ref() else {
            return;
        };
        let n = ps.size / 20;
        let base = ps.addr.wrapping_add(slide);
        let mut made: Vec<Obj> = vec![core::ptr::null_mut(); n as usize];
        for i in 0..n {
            // make them all first: they adopt each other in any order
            let at = base + 20 * i;
            let nm = rd(at + 4);
            if nm == 0 || gstr(nm).is_empty() {
                continue;
            }
            let mut p = objc_getProtocol(gptr(nm));
            if p.is_null() {
                p = objc_allocateProtocol(gptr(nm));
                made[i as usize] = p;
            }
            if !p.is_null() {
                m32_alias(at, p);
            }
        }
        for i in 0..n {
            register_protocol(base, &mut made, i as usize, 0);
        }
    }
}

/// Port of C `m32_objc_load` (src/m32_objc.c:756): an image's selectors, protocols, classes and categories.
///
/// # Safety
///
/// `img` a loaded image.
pub unsafe fn m32_objc_load(img: *mut M32Image) {
    // SAFETY: per the contract.
    unsafe {
        let section = |name: &CStr| crate::m32_dyld::m32_section(img, c"__OBJC".as_ptr(), name.as_ptr()).as_ref();
        let (mods, mrefs, crefs) = (
            section(c"__module_info"),
            section(c"__message_refs"),
            section(c"__cls_refs"),
        );
        if mods.is_none() && mrefs.is_none() {
            return;
        }
        let img_ref = &*img;
        let slide = img_ref.slide as u32;
        let _big = Big::lock();
        if let Some(mrefs) = mrefs {
            for o in (0..mrefs.size & !3).step_by(4) {
                let a = mrefs.addr.wrapping_add(slide) + o;
                let s = rd(a);
                if s != 0 {
                    m32_wr(a, sel_intern(gstr(s), s));
                }
            }
        }
        host_protocols(img_ref, slide);
        let (mut classes, mut cats) = (Vec::new(), Vec::new());
        if let Some(mods) = mods {
            let mut o = 0;
            while o + 16 <= mods.size {
                let st = rd(mods.addr.wrapping_add(slide) + o + 12);
                o += 16;
                if st == 0 {
                    continue;
                }
                let w = rd(st + 8); // uint16 cls_def_cnt, uint16 cat_def_cnt
                let (ncls, ncats) = (w & 0xffff, w >> 16);
                for i in 0..ncls {
                    if classes.len() < 4096 {
                        classes.push(rd(st + 12 + 4 * i));
                    }
                }
                for i in 0..ncats {
                    if cats.len() < 1024 {
                        cats.push(rd(st + 12 + 4 * (ncls + i)));
                    }
                }
            }
        }
        // names first: supers may come later in the list or from other images
        for &c in &classes {
            let meta = rd(c + OC_ISA);
            let name = cname(c).to_vec();
            let mut t = g();
            t.guest_classes.insert(c);
            t.guest_classes.insert(meta);
            t.class_by_name.entry(name).or_insert(c);
        }
        for &c in &classes {
            let meta = rd(c + OC_ISA);
            let supname = rd(c + OC_SUPER);
            let sup = if supname != 0 { class_by_name(gstr(supname)) } else { 0 };
            if supname != 0 && sup == 0 {
                log_once("a superclass is missing:", gstr(supname));
            }
            m32_wr(c + OC_SUPER, sup);
            let meta_super = if sup == 0 {
                c
            } else if is_guest_class(sup) {
                rd(sup + OC_ISA)
            } else {
                proxy_for(object_getClass(m32_class_host(sup)))
            };
            m32_wr(meta + OC_SUPER, meta_super);
            m32_wr(meta + OC_ISA, meta); // ponytail: the root metaclass chain is not modelled
            let (il, cl) = (rd(c + OC_METHODS), rd(meta + OC_METHODS));
            fix_list_sels(il);
            fix_list_sels(cl);
            add_list(c, il);
            add_list(meta, cl);
        }
        for &cat in &cats {
            // old_category: name, class_name, instance, class, protocols, ...
            let target = class_by_name(gstr(rd(cat + 4)));
            let (il, cl) = (rd(cat + 8), rd(cat + 12));
            fix_list_sels(il);
            fix_list_sels(cl);
            if target == 0 {
                continue;
            }
            if is_guest_class(target) {
                add_list(target, il);
                add_list(rd(target + OC_ISA), cl);
            } else {
                // a category on a host class: host methods calling the guest IMPs
                let hc = m32_class_host(target);
                add_host_methods(hc, hc, il);
                add_host_methods(object_getClass(hc), object_getClass(hc), cl);
            }
        }
        if let Some(crefs) = crefs {
            for o in (0..crefs.size & !3).step_by(4) {
                let a = crefs.addr.wrapping_add(slide) + o;
                let n = rd(a);
                if n != 0 && !is_guest_class(n) && !is_proxy(n) {
                    m32_wr(a, class_by_name(gstr(n)));
                }
            }
        }
        for &c in &classes {
            ensure_pair(c);
        }
        lock(&G_LOADS).push(Loads {
            img: img as usize,
            classes,
            cats,
        });
    }
}

/// # Safety
///
/// `vm` null or live, `imp` a guest method taking `a` and `s`.
unsafe fn call_load(vm: *mut Vm, imp: u32, a: u32, s: u32) {
    let args = [a, s];
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe { crate::m32_callback::m32_call(vm, imp, args.as_ptr(), 2, none, core::ptr::null_mut()) };
}

/// Port of C `m32_objc_run_loads` (src/m32_objc.c:880): +load of an image's classes and categories, when its
/// initializers run.
///
/// # Safety
///
/// `img` a loaded image.
pub unsafe fn m32_objc_run_loads(img: *mut M32Image) {
    let ld = {
        let _big = Big::lock();
        let mut loads = lock(&G_LOADS);
        loads
            .iter()
            .rposition(|l| l.img == img as usize)
            .map(|i| loads.remove(i))
    };
    let Some(ld) = ld else { return };
    let load = sel_intern(b"load", 0);
    let vm = crate::vm::vm_process();
    // superclasses first: the class list is in declaration order, which keeps supers first in practice
    for &c in &ld.classes {
        if let Some((imp, _)) = list_find(rd(rd(c + OC_ISA) + OC_METHODS), load).filter(|f| f.0 != 0) {
            // SAFETY: the class's +load.
            unsafe { call_load(vm, imp, c, load) };
        }
    }
    for &cat in &ld.cats {
        let imp = list_find(rd(cat + 12), load).map_or(0, |f| f.0);
        let target = class_by_name(gstr(rd(cat + 4)));
        if imp != 0 && target != 0 {
            // SAFETY: the category's +load.
            unsafe { call_load(vm, imp, target, load) };
        }
    }
}

/// +initialize before a guest class's first message, superclass first.
///
/// # Safety
///
/// `vm` live.
unsafe fn initialize(vm: *mut Vm, cls: u32) {
    if !is_guest_class(cls) || is_meta(cls) || g().initialized.contains(&cls) {
        return;
    }
    let first = {
        let _big = Big::lock();
        g().initialized.insert(cls)
    };
    if !first {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        initialize(vm, rd(cls + OC_SUPER));
        let s = sel_intern(b"initialize", 0);
        if let Some((imp, _)) = list_find(rd(rd(cls + OC_ISA) + OC_METHODS), s).filter(|f| f.0 != 0) {
            call_load(vm, imp, cls, s);
        }
    }
}

// ---- sending to the host ----

// -[NSOpenGLContext setView:] and -update trap off the main thread in today's AppKit; the Intel Macs these games ran on
// allowed them, and SDL 2 makes both from its render thread. They run on the main thread, which the guest's event loop
// keeps serving. ponytail: only these two; another AppKit call that traps off the main thread joins on_main.
//
// OpenGL views: in a program linked with today's SDK, NSView's wantsBestResolutionOpenGLSurface defaults to YES and the
// drawable has the window's pixels, twice its points on a Retina display; the i386 programs were linked when it
// defaulted to NO, the drawable in points and the window server scaling it.  One that never sets it draws at its point
// size into a drawable twice as big (Left 4 Dead 2's frame filled a quarter of the window), so a view an NSOpenGLContext
// is set on gets NO unless the guest chose itself.  ponytail: 256 views remembered as chosen.

fn chose_hidpi(view: usize, note: bool) -> bool {
    static CHOSE: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    let mut chose = lock(&CHOSE);
    let found = chose.contains(&view);
    if note && !found && chose.len() < 256 {
        chose.push(view);
    }
    found
}

/// # Safety
///
/// `view` null or an NSView.
unsafe fn legacy_drawable(view: Obj) {
    if !view.is_null() && !chose_hidpi(view as usize, false) {
        // SAFETY: per the contract.
        unsafe { m32_msg!((), view, sel(c"setWantsBestResolutionOpenGLSurface:"), 0 => i8) };
    }
}

/// # Safety
///
/// `cls` null or a class.
unsafe fn is_kind(mut cls: Obj, name: &CStr) -> bool {
    let want = class(name);
    while !cls.is_null() && !want.is_null() {
        if cls == want {
            return true;
        }
        // SAFETY: per the contract.
        cls = unsafe { class_getSuperclass(cls) };
    }
    false
}

unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_sync_f(queue: *const u8, ctx: *mut c_void, work: unsafe extern "C" fn(*mut c_void));
}

struct MainSend {
    f: *const c_void,
    this: Obj,
    sel: Obj,
    arg: Obj,
}

unsafe extern "C" fn main_send_run(p: *mut c_void) {
    // SAFETY: the MainSend of main_call, a message taking one pointer.
    unsafe {
        let m = &*p.cast::<MainSend>();
        if m.sel == sel(c"setView:") {
            legacy_drawable(m.arg); // an NSOpenGLContext the guest attaches itself
        }
        let f: unsafe extern "C" fn(Obj, Obj, Obj) = core::mem::transmute(m.f);
        f(m.this, m.sel, m.arg);
    }
}

/// # Safety
///
/// A message of one pointer argument.
unsafe fn main_call(f: *const c_void, this: Obj, sel: Obj, arg: Obj) {
    let mut m = MainSend { f, this, sel, arg };
    let p = (&raw mut m).cast();
    // SAFETY: per the contract.
    unsafe {
        if libc::pthread_main_np() != 0 {
            main_send_run(p);
        } else {
            dispatch_sync_f(&raw const _dispatch_main_q, p, main_send_run);
        }
    }
}

unsafe extern "C" fn main_send(this: Obj, sel: Obj, arg: Obj) {
    // SAFETY: objc_msgSend.
    unsafe { main_call(msgsend(), this, sel, arg) }
}

unsafe extern "C" fn main_send_super(sup: Obj, sel: Obj, arg: Obj) {
    // SAFETY: objc_msgSendSuper.
    unsafe { main_call(msgsend_super(), sup, sel, arg) }
}

/// setView: and update (SF_MAIN).
///
/// # Safety
///
/// `cls` null or a class.
unsafe fn on_main(cls: Obj) -> bool {
    // SAFETY: per the contract.
    unsafe { is_kind(cls, c"NSOpenGLContext") }
}

/// The messages whose NSInteger is one of AppKit's tags (class G in src/m32_cross.rs): 1 their result, 2 their first
/// argument, removed.
fn tag_message(name: &[u8]) -> u8 {
    if [
        &b"addTrackingRect:owner:userData:assumeInside:"[..],
        b"addToolTipRect:owner:userData:",
        b"trackingNumber",
    ]
    .contains(&name)
    {
        1
    } else if name == b"removeTrackingRect:" || name == b"removeToolTip:" {
        2
    } else {
        0
    }
}

fn leak(s: &[u8]) -> *mut c_char {
    cstring_of(s).into_raw()
}

/// The export that sends a message of these encodings, null when m32 cannot carry it.
fn send_export(name: &[u8], genc: &[u8], henc: &[u8], sup: bool, main: bool) -> *mut M32Export {
    let tag = tag_message(name);
    let named = main || tag != 0 || genc.contains(&b'^');
    let mut key = [
        genc,
        b"|",
        henc,
        if sup { b"|1|" } else { b"|0|" },
        if named { name } else { b"" },
    ]
    .concat();
    key.truncate(2099);
    let _big = Big::lock();
    if let Some(&e) = g().sends.get(&key) {
        return e as *mut M32Export;
    }
    let notes = (encoding_notation(genc, 1024), encoding_notation(henc, 1024));
    let (Some(mut gn), Some(mut hn)) = notes else {
        return core::ptr::null_mut();
    };
    if genc.contains(&b'^') {
        if let Some((a, b)) = notation_pointers(name, genc, henc, 1024, 1024) {
            (gn, hn) = (a, b);
        }
    }
    let t = match tag {
        1 => Some(0),
        2 => gn
            .iter()
            .position(|&c| c == b'(')
            .filter(|&p| gn[p..].starts_with(b"(@:"))
            .map(|p| p + 3),
        _ => None,
    };
    if let Some(c) = t.and_then(|t| gn.get_mut(t)) {
        if *c == b'i' || *c == b'u' {
            *c = b'G';
        }
    }
    let host_fn = match (main, sup) {
        (true, true) => main_send_super as *mut c_void,
        (true, false) => main_send as *mut c_void,
        (false, true) => msgsend_super(),
        (false, false) => msgsend(),
    };
    let e = Box::into_raw(Box::new(M32Export {
        lib: leak(&key),
        name: leak(name),
        kind: M32_EX_FN as i32,
        gnote: leak(&gn),
        hnote: leak(&hn),
        host_fn,
        ..M32Export::default()
    }));
    g().sends.insert(key, e as usize);
    e
}

/// The i386 encoding when the header database has none: the host's with LP64 integers narrowed.
fn guess_guest(henc: &[u8]) -> Vec<u8> {
    henc.iter()
        .take(1023)
        .map(|&c| match c {
            b'q' => b'i',
            b'Q' => b'I',
            c => c,
        })
        .collect()
}

fn ret_nil(cpu: *mut Cpu, stret_pop: i32) -> i32 {
    // SAFETY: the callers' cpu.
    unsafe { m32_ret(cpu, 0, 0, stret_pop) };
    STEP_OK as i32
}

fn esp_of(cpu: *const Cpu) -> u32 {
    // SAFETY: the callers' cpu.
    unsafe { (*cpu).gpr[RSP as usize] as u32 }
}

/// countByEnumeratingWithState:objects:count: with the i386 NSFastEnumerationState {state, itemsPtr, mutationsPtr,
/// extra[5]} (32 bytes) standing for the host's 64-byte one, kept per guest state until the enumeration restarts.
#[derive(Default)]
struct FastEnum {
    guest: u32,
    items: u32,
    items_cap: u32,
    mutations: u32,
    host: [u64; 8],
}

#[allow(clippy::vec_box)] // the host keeps pointers into an entry
static G_FE: Mutex<Vec<Box<FastEnum>>> = Mutex::new(Vec::new());

/// # Safety
///
/// `cpu` at the send, `this` a collection.
unsafe fn fast_enumeration(cpu: *mut Cpu, this: Obj, hs: Obj) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (gstate, gbuf, len) = (m32_arg(cpu, 2), m32_arg(cpu, 3), m32_arg(cpu, 4));
        let fe = {
            let _big = Big::lock();
            let mut all = lock(&G_FE);
            let at = match all.iter().position(|e| e.guest == gstate) {
                Some(at) => at,
                None => {
                    if all.len() < 64 {
                        all.push(Box::default());
                    }
                    let at = all.len() - 1;
                    let e = &mut all[at];
                    e.guest = gstate;
                    e.items = 0;
                    e.items_cap = 0;
                    e.mutations = m32_static_alloc(4, 4);
                    at
                }
            };
            &raw mut *all[at]
        };
        let fe = &mut *fe;
        if m32_rd(gstate) == 0 {
            fe.host = [0; 8]; // a new enumeration
        }
        let mut hbuf = [core::ptr::null_mut::<c_void>(); 64];
        let n = m32_msg!(usize, this, hs, fe.host.as_mut_ptr() => *mut u64, hbuf.as_mut_ptr() => *mut Obj,
                         len.min(64) as usize => usize);
        let items = fe.host[1] as *const Obj;
        let mut dst = gbuf;
        if n > len as usize {
            // the host answered with its own storage, larger than the guest's buffer
            if n > fe.items_cap as usize {
                fe.items = m32_malloc(n as u32 * 4);
                fe.items_cap = n as u32;
            }
            dst = fe.items;
        }
        for i in 0..n {
            let obj = if items.is_null() {
                hbuf.get(i).copied().unwrap_or_default()
            } else {
                *items.add(i)
            };
            m32_wr(dst + 4 * i as u32, m32_objc_to_guest(obj));
        }
        let muts = fe.host[2] as *const u64;
        m32_wr(fe.mutations, if muts.is_null() { 0 } else { *muts as u32 });
        m32_wr(gstate, fe.host[0] as u32);
        m32_wr(gstate + 4, dst);
        m32_wr(gstate + 8, fe.mutations);
        for i in 0..5 {
            m32_wr(gstate + 12 + 4 * i, fe.host[3 + i as usize] as u32);
        }
        m32_ret(cpu, n as u32, 0, 0);
    }
    STEP_OK as i32
}

/// The guest argument at `at`, of `size` bytes, and what follows it.
fn guest_word(at: u32, size: u8) -> (u64, u32) {
    if size == 8 {
        (u64::from(m32_rd(at)) | u64::from(m32_rd(at + 4)) << 32, at + 8)
    } else {
        (m32_rd(at).into(), at + 4)
    }
}

/// The result of a catching call, by the guest notation's first letter.
///
/// # Safety
///
/// `cpu` at the send, `e` its export.
unsafe fn finish_call(cpu: *mut Cpu, e: *mut M32Export, x0: u64, exc: Obj) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if !exc.is_null() {
            return crate::m32_objc_exc::m32_objc_guest_throw(cpu, m32_objc_to_guest(exc));
        }
        let eax = match *(*e).gnote as u8 {
            b'@' => m32_objc_to_guest(x0 as usize as Obj),
            b'v' => 0,
            _ => x0 as u32,
        };
        m32_ret(cpu, eax, 0, 0);
    }
    STEP_OK as i32
}

/// The host call of a variadic or va_list send, an NSException stopped.
///
/// # Safety
///
/// `x` and `stack` as the message takes them.
unsafe fn call_catching(
    cpu: *mut Cpu,
    e: *mut M32Export,
    name: *const c_char,
    sup: bool,
    x: &[u64; 8],
    stack: &[u64],
) -> i32 {
    let v = [0u64; 8];
    let (mut out_x, mut out_v) = ([0u64; 2], [0u64; 4]);
    let mut frame = core::mem::MaybeUninit::<crate::bridge::BridgeFrame>::uninit();
    let mut exc: Obj = core::ptr::null_mut();
    let f = if sup { msgsend_super() } else { msgsend() };
    let stack_at = if stack.is_empty() {
        core::ptr::null()
    } else {
        stack.as_ptr()
    };
    // SAFETY: per the contract.
    unsafe {
        crate::bridge::bridge_raise(
            frame.as_mut_ptr(),
            c"objc".as_ptr(),
            name,
            (*e).hnote,
            core::ptr::null(),
        );
        crate::m32_catch::m32_call_native_catching(
            f,
            x.as_ptr(),
            v.as_ptr(),
            stack_at,
            stack.len() as u64 * 8,
            core::ptr::null_mut(),
            out_x.as_mut_ptr(),
            out_v.as_mut_ptr(),
            &mut exc,
        );
        crate::bridge::bridge_lower(frame.as_ptr());
        finish_call(cpu, e, out_x[0], exc)
    }
}

/// The signatures of a send's export.
///
/// # Safety
///
/// `e` null or an export.
unsafe fn sigs<'a>(e: *mut M32Export) -> Option<(&'a crate::m32_sig::M32Sig, &'a crate::m32_sig::M32Sig)> {
    // SAFETY: per the contract.
    unsafe {
        if e.is_null() || m32_export_sigs(e) == 0 {
            return None;
        }
        Some(((*e).gsig.as_ref()?, (*e).hsig.as_ref()?))
    }
}

/// A variadic method: the named arguments convert as usual, then either a format's arguments (the last named one is the
/// format NSString) or objects up to a nil, each in an 8-byte arm64 variadic stack slot.
///
/// # Safety
///
/// `cpu` at the send of `hs` to `this` (the super receiver when `super_cls`).
unsafe fn send_variadic(cpu: *mut Cpu, this: Obj, super_cls: Obj, hs: Obj, e: *mut M32Export, format: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let name = sel_getName(hs);
        let Some((gs, hsig)) = sigs(e).filter(|s| s.0.nargs >= 2) else {
            log_once("a variadic message m32 cannot carry:", cstr_bytes(name));
            return ret_nil(cpu, 0);
        };
        let mut ap = esp_of(cpu) + 4;
        let mut x = [0u64; 8];
        let mut slots = [0u64; 64];
        let mut sup = ObjcSuper {
            receiver: this,
            super_class: super_cls,
        };
        x[0] = if super_cls.is_null() {
            this as u64
        } else {
            &raw mut sup as u64
        };
        x[1] = hs as u64;
        ap += 8;
        let mut nx = 2;
        let mut last = 0;
        for i in 2..gs.nargs as usize {
            if nx >= 8 {
                break;
            }
            let (raw, next) = guest_word(ap, gs.arg[i].size);
            ap = next;
            last = m32_scalar_in(gs.arg[i].cls, hsig.arg[i].cls, raw, name, i as i32);
            x[nx] = last;
            nx += 1;
        }
        let ns = if format {
            // the format is the last named argument
            let fmt = if last != 0 {
                utf8(last as usize as Obj)
            } else {
                c"".as_ptr()
            };
            crate::m32_stdio::m32_printf_slots(fmt, ap, slots.as_mut_ptr(), 64, name)
        } else {
            // objects up to and including the terminating nil
            let mut ns = 0;
            while ns < 63 {
                let w = m32_rd(ap);
                if w == 0 {
                    break;
                }
                slots[ns] = m32_objc_to_host(w) as u64;
                ns += 1;
                ap += 4;
            }
            slots[ns] = 0;
            ns as i32 + 1
        };
        if ns < 0 {
            return ret_nil(cpu, 0);
        }
        call_catching(cpu, e, name, !super_cls.is_null(), &x, &slots[..ns as usize])
    }
}

/// A method whose last argument is a format's va_list (initWithFormat:arguments:, initWithFormat:locale:arguments:,
/// +raise:format:arguments:): the named arguments convert as usual, and the va_list, the address of the format's first
/// argument on the guest's stack, becomes a pointer to 8-byte arm64 slots, which is what an Apple arm64 va_list is.  The
/// format is the argument whose part of the selector ends in "ormat".
///
/// # Safety
///
/// `cpu` at the send of `hs` to `this` (the super receiver when `super_cls`).
unsafe fn send_va_list(cpu: *mut Cpu, this: Obj, super_cls: Obj, hs: Obj, e: *mut M32Export) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let name = sel_getName(hs);
        let text = cstr_bytes(name);
        let parts: Vec<&[u8]> = text.split(|&c| c == b':').collect();
        let fi = parts[..parts.len() - 1]
            .iter()
            .rposition(|p| p.ends_with(b"ormat"))
            .map(|p| 2 + p);
        let found = sigs(e)
            .zip(fi)
            .filter(|((g, _), fi)| g.nargs >= 4 && *fi < g.nargs as usize - 1 && g.nargs <= 8);
        let Some(((gs, hsig), fi)) = found else {
            log_once("a va_list message m32 cannot carry:", text);
            return ret_nil(cpu, 0);
        };
        let mut at = esp_of(cpu) + 12;
        let mut x = [0u64; 8];
        let mut slots = [0u64; 64];
        let mut sup = ObjcSuper {
            receiver: this,
            super_class: super_cls,
        };
        x[0] = if super_cls.is_null() {
            this as u64
        } else {
            &raw mut sup as u64
        };
        x[1] = hs as u64;
        let last = gs.nargs as usize - 1;
        for i in 2..last {
            let (raw, next) = guest_word(at, gs.arg[i].size);
            at = next;
            x[i] = m32_scalar_in(gs.arg[i].cls, hsig.arg[i].cls, raw, name, i as i32);
        }
        let fmt = if x[fi] != 0 {
            utf8(x[fi] as usize as Obj)
        } else {
            c"".as_ptr()
        };
        if crate::m32_stdio::m32_printf_slots(fmt, m32_rd(at), slots.as_mut_ptr(), 64, name) < 0 {
            return ret_nil(cpu, 0);
        }
        x[last] = slots.as_ptr() as u64;
        call_catching(cpu, e, name, !super_cls.is_null(), &x, &[])
    }
}

/// Arrays of objects with their count last (arrayWithObjects:count:, dictionaryWithObjects:forKeys:count:,
/// getObjects:andKeys:count:): the guest's ids are 4 bytes and the host's 8, so each array crosses as a copy of host
/// ids, written back as guest ids when the method fills it.
///
/// # Safety
///
/// `vm`, `cpu` at the send of method `m` with export `e`.
unsafe fn objects_send(vm: *mut Vm, cpu: *mut Cpu, m: Obj, e: *mut M32Export) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let gs = sigs(e)
            .map(|s| s.0)
            .filter(|g| g.nargs >= 3 && matches!(g.arg[g.nargs as usize - 1].cls as u8, b'u' | b'i'));
        let Some(gs) = gs else { return m32_cross(vm, cpu, e) };
        let esp = esp_of(cpu);
        let mut off = 4;
        let mut count = 0;
        let mut arrays: Vec<(u32, bool)> = Vec::new();
        for i in 0..gs.nargs as usize {
            let mut t = [0 as c_char; 16];
            method_getArgumentType(m, i as u32, t.as_mut_ptr(), t.len());
            let t = cstr_bytes(t.as_ptr());
            if (t == b"r^@" || t == b"^@") && arrays.len() < 8 {
                arrays.push((esp + off, t[0] == b'^'));
            }
            count = m32_rd(esp + off);
            off += if gs.arg[i].size > 4 { 8 } else { 4 };
        }
        if count > 1 << 24 {
            return m32_cross(vm, cpu, e);
        }
        let copies: Vec<(u32, u32)> = arrays
            .iter()
            .map(|&(at, _)| {
                let old = m32_rd(at);
                let buf = if old != 0 { m32_malloc(count * 8 + 8) } else { 0 };
                for k in 0..if buf != 0 { count } else { 0 } {
                    write(buf + 8 * k, m32_objc_to_host(m32_rd(old + 4 * k)) as u64);
                }
                m32_wr(at, buf);
                (old, buf)
            })
            .collect();
        let r = m32_cross(vm, cpu, e);
        for (&(at, out), &(old, buf)) in arrays.iter().zip(&copies) {
            for k in 0..if buf != 0 && out { count } else { 0 } {
                m32_wr(old + 4 * k, m32_objc_to_guest(read::<u64>(buf + 8 * k) as usize as Obj));
            }
            m32_wr(at, old);
            if buf != 0 {
                m32_free(buf);
            }
        }
        r
    }
}

/// The system font a 32-bit program asks AppKit for is Lucida Grande, the system font of the Macs it was written for and
/// still installed: today's is .AppleSystemUIFont, a family no font list carries, and Firefox 3.6, looking the default
/// font up in the list NSFontManager gave it, found no usable font and aborted.  +[NSFont systemFontOfSize:] and its
/// siblings answer Lucida Grande at the size asked, bold for boldSystemFontOfSize: (OCERZ_NO_M32_LUCIDA=1 leaves them
/// to AppKit).
///
/// # Safety
///
/// `cpu` at the send of `name` to `this`.
unsafe fn system_font(cpu: *mut Cpu, this: Obj, name: &[u8]) -> bool {
    const SELS: [&[u8]; 11] = [
        b"systemFontOfSize:",
        b"boldSystemFontOfSize:",
        b"userFontOfSize:",
        b"messageFontOfSize:",
        b"labelFontOfSize:",
        b"menuFontOfSize:",
        b"menuBarFontOfSize:",
        b"controlContentFontOfSize:",
        b"titleBarFontOfSize:",
        b"toolTipsFontOfSize:",
        b"paletteFontOfSize:",
    ];
    let font = class(c"NSFont");
    if env_set!(c"OCERZ_NO_M32_LUCIDA") || this != font {
        return false;
    }
    let Some(i) = SELS.iter().position(|&s| s == name) else {
        return false;
    };
    // self, _cmd, then the CGFloat size, a float on i386
    let mut size = f32::from_bits(rd(esp_of(cpu) + 12));
    if size <= 0.0 {
        size = if i == 4 { 10.0 } else { 13.0 };
    }
    // SAFETY: NSString's and NSFont's constructors.
    unsafe {
        let face = if i == 1 { c"LucidaGrande-Bold" } else { c"LucidaGrande" };
        let fname = m32_msg!(Obj, class(c"NSString"), sel(c"stringWithUTF8String:"), face.as_ptr() => *const c_char);
        let f = m32_msg!(Obj, font, sel(c"fontWithName:size:"), fname => Obj, f64::from(size) => f64);
        if f.is_null() {
            return false;
        }
        m32_ret(cpu, m32_objc_to_guest(f), 0, 0);
    }
    true
}

// What host_send asks of a selector's name, worked out on its first send.
const SF_FAST_ENUM: u32 = 1;
const SF_VA_LIST: u32 = 2;
const SF_FORMAT: u32 = 4;
const SF_COUNT: u32 = 8;
const SF_HIDPI: u32 = 16;
const SF_GL_VIEW: u32 = 32;
const SF_MAIN: u32 = 64;

fn name_flags(name: &[u8]) -> u32 {
    let has = |w: &[u8]| name.windows(w.len()).any(|x| x == w);
    let flag = |on: bool, f: u32| if on { f } else { 0 };
    flag(name == b"countByEnumeratingWithState:objects:count:", SF_FAST_ENUM)
        | flag(
            has(b"ormat:") && name.len() > 10 && name.ends_with(b"arguments:"),
            SF_VA_LIST,
        )
        | flag(has(b"ormat"), SF_FORMAT)
        | flag(has(b"count:"), SF_COUNT)
        | flag(name == b"setWantsBestResolutionOpenGLSurface:", SF_HIDPI)
        | flag(name == b"initWithFrame:pixelFormat:", SF_GL_VIEW)
        | flag(name == b"setView:" || name == b"update", SF_MAIN)
}

fn send_sel(gsel: u32) -> (Obj, u32) {
    let _big = Big::lock();
    let hs = sel_host_locked(gsel);
    if !hs.is_null() {
        if let Some(&f) = g().sel_flags.get(&(hs as usize)) {
            return (hs, f);
        }
    }
    // SAFETY: a selector's name.
    let f = name_flags(unsafe { cstr_bytes(sel_getName(hs)) });
    if !hs.is_null() {
        g().sel_flags.insert(hs as usize, f);
    }
    (hs, f)
}

/// -[NSView getRectsBeingDrawn:(const NSRect **)rects count:(NSInteger *)count] hands back AppKit's own array, valid
/// while drawRect: runs: a host pointer to NSRects of doubles.  Crossed, the guest got that pointer cut to 32 bits, and
/// Firefox 3.6's drawRect: read its rectangles from there and faulted.  The rectangles are copied, as floats, into a
/// guest array kept per thread and grown as needed.
///
/// # Safety
///
/// `cpu` at the send of `hs` to `this`.
unsafe fn rects_being_drawn(cpu: *mut Cpu, this: Obj, super_cls: Obj, hs: Obj, name: &[u8]) -> bool {
    if name != b"getRectsBeingDrawn:count:" {
        return false;
    }
    thread_local! {
        static BUF: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }
    let mut r: *const [f64; 4] = core::ptr::null(); // NSRects on arm64
    let mut n: i64 = 0;
    // SAFETY: per the contract.
    unsafe {
        if super_cls.is_null() {
            m32_msg!((), this, hs, &mut r => *mut *const [f64; 4], &mut n => *mut i64);
        } else {
            let mut sup = ObjcSuper {
                receiver: this,
                super_class: super_cls,
            };
            m32_msg_super!((), &mut sup, hs, &mut r => *mut *const [f64; 4], &mut n => *mut i64);
        }
    }
    if r.is_null() || n < 0 || n > 1 << 20 {
        n = 0;
    }
    let (mut buf, mut cap) = BUF.get();
    if n as u32 > cap {
        if buf != 0 {
            m32_free(buf);
        }
        buf = m32_malloc(16 * n as u32);
        cap = if buf != 0 { n as u32 } else { 0 };
        BUF.set((buf, cap));
        if buf == 0 {
            n = 0;
        }
    }
    for i in 0..n as usize {
        // SAFETY: AppKit's `n` rectangles.
        let rect = unsafe { *r.add(i) };
        for (k, v) in rect.into_iter().enumerate() {
            write(buf + 16 * i as u32 + 4 * k as u32, v as f32);
        }
    }
    let esp = esp_of(cpu); // self, _cmd, rects, count
    if rd(esp + 12) != 0 {
        m32_wr(rd(esp + 12), if n != 0 { buf } else { 0 });
    }
    if rd(esp + 16) != 0 {
        m32_wr(rd(esp + 16), n as u32);
    }
    ret_nil(cpu, 0);
    true
}

/// NSBitmapImageRep's planes, which a program writes its pixels into: initWithBitmapDataPlanes:... with NULL planes had
/// AppKit allocate them in host memory, and getBitmapDataPlanes: handed the guest those addresses (SDL 1.2 writes its
/// cursors that way; AssaultCube faulted on the first).  The planes now live in guest memory: the guest's own, passed as
/// host pointers (the guest's array holds 4-byte ones), or, for NULL, ones m32 allocates for the rep, and
/// getBitmapDataPlanes: answers their guest addresses.  ponytail: m32's planes are never freed (AppKit does not free
/// planes it was given); programs make a handful, for cursors and icons.
///
/// # Safety
///
/// `cpu` at the send of `hs` to `this`.
unsafe fn bitmap_planes(cpu: *mut Cpu, this: Obj, super_cls: Obj, hs: Obj, name: &[u8]) -> bool {
    const INIT10: &[u8] = b"initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:\
isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:";
    const INIT11: &[u8] = b"initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:\
isPlanar:colorSpaceName:bitmapFormat:bytesPerRow:bitsPerPixel:";
    let esp = esp_of(cpu); // self, _cmd, then the arguments, a word each
    let arg = |i: u32| rd(esp + 12 + 4 * i);
    let mut planes = [core::ptr::null_mut::<u8>(); 5];
    // SAFETY: per the contract.
    unsafe {
        if name == b"getBitmapDataPlanes:" {
            if super_cls.is_null() {
                m32_msg!((), this, hs, planes.as_mut_ptr() => *mut *mut u8);
            } else {
                let mut sup = ObjcSuper {
                    receiver: this,
                    super_class: super_cls,
                };
                m32_msg_super!((), &mut sup, hs, planes.as_mut_ptr() => *mut *mut u8);
            }
            for (i, p) in planes.into_iter().enumerate() {
                if arg(0) != 0 {
                    m32_wr(arg(0) + 4 * i as u32, m32_handle(p.cast()));
                }
            }
            ret_nil(cpu, 0);
            return true;
        }
        let fmt = u32::from(name == INIT11);
        if fmt == 0 && name != INIT10 {
            return false;
        }
        let (w, h) = (i64::from(arg(1) as i32), i64::from(arg(2) as i32));
        let (bps, spp) = (i64::from(arg(3) as i32), i64::from(arg(4) as i32));
        let (alpha, planar) = (arg(5) & 0xff != 0, arg(6) & 0xff != 0);
        let space = m32_objc_to_host(arg(7));
        let format = if fmt != 0 { u64::from(arg(8)) } else { 0 };
        let mut bpr = i64::from(arg(8 + fmt) as i32);
        let bpp = i64::from(arg(9 + fmt) as i32);
        if arg(0) != 0 {
            for (i, p) in planes.iter_mut().enumerate() {
                let g = rd(arg(0) + 4 * i as u32);
                if g != 0 {
                    *p = m32_h(g).cast();
                }
            }
        } else if w > 0 && h > 0 && bps > 0 && spp > 0 && spp <= 5 && w <= 16384 && h <= 16384 {
            let pixel_bits = if bpp != 0 {
                bpp
            } else {
                bps * if planar { 1 } else { spp }
            };
            if bpr == 0 {
                bpr = (w * pixel_bits + 7) / 8;
            }
            let n = if planar { spp } else { 1 };
            let g = if bpr > 0 { m32_malloc((n * bpr * h) as u32) } else { 0 };
            if g != 0 {
                core::ptr::write_bytes(m32_h(g).cast::<u8>(), 0, (n * bpr * h) as usize);
                for i in 0..n {
                    planes[i as usize] = m32_h(g + (i * bpr * h) as u32).cast();
                }
            }
        }
        let p = planes.as_mut_ptr();
        let r = if fmt != 0 {
            m32_msg!(Obj, this, hs, p => *mut *mut u8, w => i64, h => i64, bps => i64, spp => i64, alpha => bool,
                     planar => bool, space => Obj, format => u64, bpr => i64, bpp => i64)
        } else {
            m32_msg!(Obj, this, hs, p => *mut *mut u8, w => i64, h => i64, bps => i64, spp => i64, alpha => bool,
                     planar => bool, space => Obj, bpr => i64, bpp => i64)
        };
        m32_ret(cpu, m32_objc_to_guest(r), 0, 0);
    }
    true
}

/// NSArray's sortUsingFunction:context:, sortedArrayUsingFunction:context: and sortedArrayUsingFunction:context:hint:
/// take a C comparator, NSInteger (*)(id, id, void *), which a method encoding spells only as ^?.  Crossed as a pointer,
/// CoreFoundation's merge sort jumped into guest code (Adium sorting its contact list at launch).  The comparator becomes
/// a callback; the context passes through and comes back to it as the guest's.
///
/// # Safety
///
/// `cpu` at the send of `hs` to `this`.
unsafe fn function_sort(cpu: *mut Cpu, this: Obj, super_cls: Obj, hs: Obj, name: &[u8]) -> bool {
    let sorted = name == b"sortedArrayUsingFunction:context:";
    let hint = name == b"sortedArrayUsingFunction:context:hint:";
    if !sorted && !hint && name != b"sortUsingFunction:context:" {
        return false;
    }
    let esp = esp_of(cpu);
    let (f, ctx) = (rd(esp + 12), rd(esp + 16));
    // SAFETY: per the contract.
    unsafe {
        let cmp = if f != 0 {
            crate::m32_callback::m32_callback(f, c"i(@@p)".as_ptr(), c"l(@@p)".as_ptr())
        } else {
            core::ptr::null_mut()
        };
        // guest memory: the callback hands the comparator ctx back
        let hctx = if ctx != 0 { m32_h(ctx) } else { core::ptr::null_mut() };
        let hint_data = if hint {
            m32_objc_to_host(rd(esp + 20))
        } else {
            core::ptr::null_mut()
        };
        let mut sup = ObjcSuper {
            receiver: this,
            super_class: super_cls,
        };
        let r = match (hint, super_cls.is_null()) {
            (true, false) => {
                m32_msg_super!(Obj, &mut sup, hs, cmp => *mut c_void, hctx => *mut c_void, hint_data => Obj)
            }
            (true, true) => m32_msg!(Obj, this, hs, cmp => *mut c_void, hctx => *mut c_void, hint_data => Obj),
            (false, false) => m32_msg_super!(Obj, &mut sup, hs, cmp => *mut c_void, hctx => *mut c_void),
            (false, true) => m32_msg!(Obj, this, hs, cmp => *mut c_void, hctx => *mut c_void),
        };
        m32_ret(cpu, if sorted || hint { m32_objc_to_guest(r) } else { 0 }, 0, 0);
    }
    true
}

thread_local! {
    /// The objc_super of the last super send, which the crossing passes as the receiver.
    static T_SUPER: UnsafeCell<ObjcSuper> = const {
        UnsafeCell::new(ObjcSuper { receiver: core::ptr::null_mut(), super_class: core::ptr::null_mut() })
    };
}

/// # Safety
///
/// `vm`, `cpu` at a send of `gsel` to the host object `this`.
unsafe fn host_send(vm: *mut Vm, cpu: *mut Cpu, this: Obj, super_cls: Obj, gsel: u32, is_super: bool) -> i32 {
    let (hs, f) = send_sel(gsel);
    // SAFETY: per the contract.
    unsafe {
        let name_ptr = sel_getName(hs);
        let name = cstr_bytes(name_ptr);
        let on_super = if is_super { super_cls } else { core::ptr::null_mut() };
        if (!is_super && system_font(cpu, this, name))
            || rects_being_drawn(cpu, this, on_super, hs, name)
            || (!is_super && bitmap_planes(cpu, this, core::ptr::null_mut(), hs, name))
            || function_sort(cpu, this, on_super, hs, name)
        {
            return STEP_OK as i32;
        }
        let is_class = object_isClass(this);
        let lookup_cls = if super_cls.is_null() {
            object_getClass(this)
        } else {
            super_cls
        };
        let m = class_getInstanceMethod(lookup_cls, hs);
        if m.is_null() {
            let mut what = [if is_class { &b"+"[..] } else { b"-" }, name].concat();
            what.truncate(299);
            log_once("unrecognized selector (returning 0):", &what);
            return ret_nil(cpu, 0);
        }
        let henc = cstr_bytes(method_getTypeEncoding(m));
        let own = g().imp_types.get(&(method_getImplementation(m) as usize)).copied();
        let mut genc: Option<Vec<u8>> = own.map(|t| gstr(t).to_vec());
        if f & SF_FAST_ENUM != 0 {
            return fast_enumeration(cpu, this, hs);
        }
        if genc.is_none() {
            let asked = if is_class || class_isMetaClass(lookup_cls) {
                this
            } else {
                lookup_cls
            };
            genc = guest_encoding(asked, name_ptr, is_class).map(|c| c.to_bytes().to_vec());
        }
        let genc = genc.unwrap_or_else(|| {
            log_once("no i386 encoding in the headers, guessed from the host's:", name);
            guess_guest(henc)
        });
        let receiver = if is_super { core::ptr::null_mut() } else { this };
        if last_variadic() {
            let e = send_export(name, &genc, henc, is_super, false);
            // a super send passes its receiver in the objc_super
            let this = if is_super { this } else { receiver };
            return send_variadic(cpu, this, super_cls, hs, e, f & SF_FORMAT != 0);
        }
        if f & SF_VA_LIST != 0 {
            let e = send_export(name, &genc, henc, is_super, false);
            return send_va_list(cpu, this, super_cls, hs, e);
        }
        let e = send_export(name, &genc, henc, is_super, f & SF_MAIN != 0 && on_main(lookup_cls));
        if e.is_null() {
            log_once("a message m32 cannot carry (union, bitfield, long double):", name);
            return ret_nil(cpu, 0);
        }
        if is_super {
            let sup = T_SUPER.with(UnsafeCell::get);
            sup.write(ObjcSuper {
                receiver: this,
                super_class: super_cls,
            });
            M32_CROSS_SELF.set(sup.cast());
        }
        if f & SF_COUNT != 0 && henc.windows(2).any(|w| w == b"^@") {
            return objects_send(vm, cpu, m, e);
        }
        if f & SF_HIDPI != 0 {
            chose_hidpi(this as usize, true);
        }
        let removed = if tag_message(name) == 2 {
            rd(esp_of(cpu) + 12)
        } else {
            0
        };
        let r = m32_cross(vm, cpu, e);
        if removed != 0 {
            m32_tag_free(removed);
        }
        if f & SF_GL_VIEW != 0 && is_kind(lookup_cls, c"NSOpenGLView") {
            legacy_drawable(m32_objc_to_host((*cpu).gpr[RAX as usize] as u32)); // attaches its own
        }
        r
    }
}

/// Watched receivers of OCERZ_M32_SENDLOG.
static G_WATCHED: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The class name of the host object behind handle `a`, "" otherwise.
///
/// # Safety
///
/// `a` a guest value.
unsafe fn handle_class(a: u32) -> String {
    // SAFETY: a handle's object.
    unsafe {
        if m32_is_handle(a) == 0 {
            return String::new();
        }
        let h = m32_host(a);
        if h.is_null() {
            String::new()
        } else {
            cs(object_getClassName(h)).into_owned()
        }
    }
}

/// One argument of a logged send: the host object's class or the guest object's own, and a string's text.
///
/// # Safety
///
/// `a` a guest value.
unsafe fn describe(a: u32) -> String {
    let readable = |g: u32| crate::mem::addr_readable(g.into()) != 0;
    // SAFETY: guest values, host objects behind them.
    unsafe {
        let ha = if m32_is_handle(a) != 0 {
            m32_host(a)
        } else {
            core::ptr::null_mut()
        };
        let gc = if ha.is_null() && a > 0x1000 && m32_is_handle(a) == 0 && readable(a) && readable(a + 3) {
            guest_class_of(a)
        } else {
            0
        };
        let mut what = if !ha.is_null() {
            cs(object_getClassName(ha)).into_owned()
        } else if gc != 0 {
            let tw = m32_host(a);
            let twin = tw != m32_h(a);
            let mut s = String::from_utf8_lossy(cname(gc)).into_owned();
            s += if twin { "(guest, twin " } else { "(guest, no twin" };
            if twin {
                s += &cs(object_getClassName(tw));
            }
            s + ")"
        } else {
            String::new()
        };
        let string = !ha.is_null() && m32_msg!(bool, ha, sel(c"isKindOfClass:"), class(c"NSString") => Obj);
        let sv = if string { utf8(ha) } else { core::ptr::null() };
        if !sv.is_null() {
            // a string: it, or its last characters (a path's end tells most)
            let sv = cstr_bytes(sv);
            let long = sv.len() > 64;
            let tail = if long { &sv[sv.len() - 61..] } else { sv };
            what += &format!(
                " \"{}{}\"",
                if long { "..." } else { "" },
                String::from_utf8_lossy(tail)
            );
        }
        what.truncate(159);
        what
    }
}

/// OCERZ_M32_SENDLOG=<selector part>[|<part>...]: the matching host sends, their first argument words and their result,
/// then every message the objects they return receive (who retains and releases them).
///
/// # Safety
///
/// `vm`, `cpu` at a send of `s` to `this`, the host object of `obj`.
unsafe fn logged_send(vm: *mut Vm, cpu: *mut Cpu, obj: u32, s: u32, this: Obj) -> Option<i32> {
    static SENDLOG: LazyLock<Option<&'static [u8]>> =
        LazyLock::new(|| getenv(c"OCERZ_M32_SENDLOG").map(CStr::to_bytes));
    let log = (*SENDLOG)?;
    let watch = lock(&G_WATCHED).contains(&obj);
    let name = gstr(s);
    let hit = watch
        || log
            .split(|&c| c == b'|')
            .map(|t| &t[..t.len().min(127)])
            .any(|t| !t.is_empty() && name.windows(t.len()).any(|w| w == t));
    if !hit {
        return None;
    }
    // SAFETY: per the contract.
    unsafe {
        let esp = esp_of(cpu);
        let what: Vec<String> = (0..3).map(|k| describe(rd(esp + 12 + 4 * k))).collect();
        diag!(
            "ocerz: m32: sendlog [t{}] {} to {obj:#x} ({this:p} {}) args {:#x} {}, {:#x} {}, {:#x} {}, {:#x}, {:#x} from {:#x}\n",
            libc::pthread_mach_thread_np(libc::pthread_self()),
            String::from_utf8_lossy(name),
            if this.is_null() {
                "".into()
            } else {
                cs(object_getClassName(this))
            },
            rd(esp + 12),
            what[0],
            rd(esp + 16),
            what[1],
            rd(esp + 20),
            what[2],
            rd(esp + 24),
            rd(esp + 28),
            rd(esp)
        );
        let r = host_send(vm, cpu, this, core::ptr::null_mut(), s, false);
        let ret = (*cpu).gpr[RAX as usize] as u32;
        let host = if m32_is_handle(ret) != 0 {
            m32_host(ret)
        } else {
            core::ptr::null_mut()
        };
        diag!("ocerz: m32: sendlog   -> {ret:#x} ({host:p} {})\n", handle_class(ret));
        let mut watched = lock(&G_WATCHED);
        if !watch && m32_is_handle(ret) != 0 && watched.len() < 16 {
            watched.push(ret);
        }
        Some(r)
    }
}

/// The shared body of objc_msgSend and objc_msgSend_stret/_fpret: self at stack word `self_at`.
///
/// # Safety
///
/// `vm`, `cpu` at the send.
unsafe fn send(vm: *mut Vm, cpu: *mut Cpu, self_at: u32) -> i32 {
    let esp = esp_of(cpu);
    let (obj, s) = (rd(esp + 4 * self_at), rd(esp + 4 * self_at + 4));
    let pop = if self_at == 2 { 4 } else { 0 };
    // SAFETY: per the contract.
    unsafe {
        if obj == 0 {
            if self_at == 2 {
                return ret_nil(cpu, pop);
            }
            ret_nil(cpu, 0);
            let c = &mut *cpu;
            c.ftop = c.ftop.wrapping_sub(1) & 7; // a nil receiver's float result is 0.0
            c.fpr[usize::from(c.ftop)] = 0.0;
            return STEP_OK as i32;
        }
        if cached!(
            bool,
            getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(4).any(|w| w == b"objc"))
        ) {
            let handle = m32_is_handle(obj);
            let class_name = if handle != 0 {
                handle_class(obj) // a host object: its class's name
            } else if is_guest_class(obj) || is_proxy(obj) {
                String::from_utf8_lossy(cname(obj)).into_owned()
            } else {
                String::new()
            };
            diag!(
                "ocerz: m32: send {} to {obj:#x} {class_name} (isa {:#x}, guest-class {}, proxy {}, handle {handle})\n",
                String::from_utf8_lossy(gstr(s)),
                if handle != 0 { 0 } else { rd(obj) },
                u8::from(is_guest_class(obj)),
                u8::from(is_proxy(obj))
            );
        }
        let cls = if is_guest_class(obj) {
            rd(obj + OC_ISA) // a guest class: class methods
        } else if m32_is_handle(obj) == 0 {
            guest_class_of(obj) // a guest object, twin or not
        } else {
            0
        };
        if cls != 0 {
            initialize(vm, if is_meta(cls) { obj } else { cls });
            if let Ok(imp) = lookup(cls, s) {
                (*cpu).rip = imp.into(); // the guest method, on this very frame
                return STEP_OK as i32;
            }
        }
        let h = m32_objc_to_host(obj);
        if let Some(r) = logged_send(vm, cpu, obj, s, h) {
            return r;
        }
        host_send(vm, cpu, h, core::ptr::null_mut(), s, false)
    }
}

/// objc_msgSendSuper(struct objc_super {receiver, class} *, sel, ...)
///
/// # Safety
///
/// `vm`, `cpu` at the send.
unsafe fn send_super(vm: *mut Vm, cpu: *mut Cpu, sup_at: u32) -> i32 {
    let esp = esp_of(cpu);
    let (sp, s) = (rd(esp + 4 * sup_at), rd(esp + 4 * sup_at + 4));
    let (obj, mut cls) = (rd(sp), rd(sp + 4));
    if obj == 0 {
        return ret_nil(cpu, if sup_at == 2 { 4 } else { 0 });
    }
    // SAFETY: per the contract.
    unsafe {
        if is_guest_class(cls) {
            match lookup(cls, s) {
                Ok(imp) => {
                    m32_wr(esp + 4 * sup_at, obj); // the IMP wants self where the objc_super pointer was
                    (*cpu).rip = imp.into();
                    return STEP_OK as i32;
                }
                Err(stop) => cls = stop,
            }
        }
        let hsup = m32_class_host(cls);
        let h = m32_objc_to_host(obj);
        host_send(vm, cpu, h, hsup, s, true)
    }
}

// ---- runtime API ----

/// # Safety
///
/// `cpu` at the call.
unsafe fn str_arg(cpu: *const Cpu, n: i32) -> &'static [u8] {
    // SAFETY: per the contract.
    gstr(unsafe { m32_arg(cpu, n) })
}

fn class_named(name: &[u8]) -> u32 {
    let _big = Big::lock();
    class_by_name(name)
}

/// The name of the host NSString `s`.
///
/// # Safety
///
/// `s` null or an NSString.
unsafe fn name_of(s: Obj) -> Option<&'static [u8]> {
    // SAFETY: per the contract.
    unsafe {
        let n = if s.is_null() { core::ptr::null() } else { utf8(s) };
        (!n.is_null()).then(|| cstr_bytes(n))
    }
}

/// A host NSString of `s`, as a guest value.
///
/// # Safety
///
/// `s` a C string.
unsafe fn ns_string(s: *const c_char) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let ns = m32_msg!(Obj, class(c"NSString"), sel(c"stringWithUTF8String:"), s => *const c_char);
        m32_objc_to_guest(ns)
    }
}

/// A guest method, or a handle to the host Method; the handle's cell word 0 marks it a Method.
///
/// # Safety
///
/// Guest values.
unsafe fn instance_method(c: u32, s: u32) -> u32 {
    if c == 0 {
        return 0;
    }
    let mut k = c;
    while is_guest_class(k) {
        let lists = class_lists(k, usize::MAX);
        for list in lists {
            for i in 0..rd(list + 4) {
                if rd(list + 8 + 12 * i) == s {
                    return list + 8 + 12 * i;
                }
            }
        }
        k = rd(k + OC_SUPER);
    }
    // SAFETY: per the contract.
    unsafe {
        let stop = lookup(c, s).err().unwrap_or(0);
        let h = m32_class_host(if stop != 0 { stop } else { c });
        let m = if h.is_null() {
            h
        } else {
            class_getInstanceMethod(h, m32_sel_host(s))
        };
        if m.is_null() { 0 } else { m32_handle(m) }
    }
}

/// The export calling host function `f` of a method of these encodings, 0 when m32 cannot carry them.
///
/// # Safety
///
/// `f` a method's implementation.
unsafe fn hostfn_export(f: *const c_void, genc: &[u8], henc: &[u8]) -> u32 {
    let (Some(gn), Some(hn)) = (encoding_notation(genc, 1024), encoding_notation(henc, 1024)) else {
        return 0;
    };
    let (gn, hn) = (cstring_of(&gn), cstring_of(&hn));
    // SAFETY: per the contract.
    unsafe { crate::m32_bridge::m32_export_hostfn(f.cast_mut(), gn.as_ptr(), hn.as_ptr()) }
}

/// A method's implementation as the guest calls it: a guest method's own, or a host one's as an export.
///
/// # Safety
///
/// `m` 0, a guest method or a handle to a host one.
unsafe fn method_imp(m: u32) -> u32 {
    if m == 0 {
        return 0;
    }
    if m32_is_handle(m) == 0 {
        return rd(m + 8);
    }
    // SAFETY: a handle to a Method.
    unsafe {
        let hm = m32_host(m);
        let henc = cstr_bytes(method_getTypeEncoding(hm));
        hostfn_export(method_getImplementation(hm), &guess_guest(henc), henc)
    }
}

/// Sets a method's implementation, answering the old one.
///
/// # Safety
///
/// `m` as for [`method_imp`], `imp` a guest function.
unsafe fn method_set(m: u32, imp: u32) -> u32 {
    if m == 0 {
        return 0;
    }
    if m32_is_handle(m) == 0 {
        // a guest method: edit it in place, and the paired host method with it
        let old = rd(m + 8);
        m32_wr(m + 8, imp);
        let _big = Big::lock();
        g().cache.clear();
        return old;
    }
    // SAFETY: a handle to a Method.
    unsafe {
        let hm = m32_host(m);
        let henc = cstr_bytes(method_getTypeEncoding(hm));
        let genc = guess_guest(henc);
        let (Some(gn), Some(hn)) = (encoding_notation(&genc, 1024), encoding_notation(henc, 1024)) else {
            return 0;
        };
        let (gn, hn) = (cstring_of(&gn), cstring_of(&hn));
        let new = crate::m32_callback::m32_callback(imp, gn.as_ptr(), hn.as_ptr());
        let old = if new.is_null() {
            core::ptr::null()
        } else {
            method_setImplementation(hm, new)
        };
        if old.is_null() {
            0
        } else {
            crate::m32_bridge::m32_export_hostfn(old.cast_mut(), gn.as_ptr(), hn.as_ptr())
        }
    }
}

/// NSLog(format, ...) and NSLogv(format, va_list): the format walk over the arguments at ap, then the host's NSLogv.  An
/// i386 va_list is the address of the next argument on the stack.  NSLogv had no special: crossed by its notation, the
/// guest's va_list reached Foundation as an arm64 one, and iWeb crashed there.  NSLog looked NSLogv up in libobjc, found
/// nothing and logged nothing.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn ns_logv(cpu: *mut Cpu, ap: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let fmt = m32_objc_to_host(m32_arg(cpu, 0));
        let mut slots = [0u64; 64];
        let n = if fmt.is_null() {
            -1
        } else {
            crate::m32_stdio::m32_printf_slots(utf8(fmt), ap, slots.as_mut_ptr(), 64, c"NSLog".as_ptr())
        };
        // Foundation's, not libobjc's: m32rt_sym only searches libobjc and what it links
        let logv = cached!(usize, libc::dlsym(libc::RTLD_DEFAULT, c"NSLogv".as_ptr()) as usize);
        if n >= 0 && logv != 0 {
            let logv: unsafe extern "C" fn(Obj, *mut u64) = core::mem::transmute(logv);
            logv(fmt, slots.as_mut_ptr());
        }
        m32_ok(cpu, 0)
    }
}

// NSCreateMapTable and NSCreateHashTable take their callback structures by value: on i386 they are the words on the
// stack, a key's six (hash, isEqual, retain, release, describe, notAKeyMarker), a value's three, a hash table's five,
// then the capacity and, ...WithZone, the zone.  A function word is NULL, a host function the guest copied out of
// Foundation's NSObjectMapKeyCallBacks and the like (a handle), or a guest function, called back; the arm64 call takes
// the structures as copies.  VLC 1.1's interface makes its tables this way.

#[repr(C)]
#[derive(Clone, Copy)]
struct HostCallBacks<const N: usize> {
    w: [u64; N],
}

const KEY_SIGS: [(&CStr, &CStr); 5] = [
    (c"u(pp)", c"L(pp)"),
    (c"b(ppp)", c"B(ppp)"),
    (c"v(pp)", c"v(pp)"),
    (c"v(pp)", c"v(pp)"),
    (c"@(pp)", c"@(pp)"),
];

/// # Safety
///
/// `word` 0, a handle or a guest function of `sigs`.
unsafe fn table_fn(word: u32, sigs: (&CStr, &CStr)) -> u64 {
    if word == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        if m32_is_handle(word) != 0 {
            m32_host(word) as u64
        } else {
            crate::m32_callback::m32_callback(word, sigs.0.as_ptr(), sigs.1.as_ptr()) as u64
        }
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn map_table(cpu: *mut Cpu, zoned: bool) -> i32 {
    let name = if zoned {
        c"NSCreateMapTableWithZone"
    } else {
        c"NSCreateMapTable"
    };
    // SAFETY: per the contract.
    unsafe {
        let f = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        if f.is_null() {
            return m32_ok(cpu, 0);
        }
        let mut k = HostCallBacks { w: [0u64; 6] };
        let mut v = HostCallBacks { w: [0u64; 3] };
        for i in 0..5 {
            k.w[i] = table_fn(m32_arg(cpu, i as i32), KEY_SIGS[i]);
        }
        let marker = m32_arg(cpu, 5);
        k.w[5] = if marker != 0 { m32_host(marker) as u64 } else { 0 }; // notAKeyMarker, as keys cross
        for i in 0..3 {
            v.w[i] = table_fn(m32_arg(cpu, 6 + i as i32), KEY_SIGS[i + 2]);
        }
        let capacity = u64::from(m32_arg(cpu, 9));
        type Zoned = unsafe extern "C" fn(HostCallBacks<6>, HostCallBacks<3>, u64, *mut c_void) -> *mut c_void;
        type Plain = unsafe extern "C" fn(HostCallBacks<6>, HostCallBacks<3>, u64) -> *mut c_void;
        let t = if zoned {
            core::mem::transmute::<*mut c_void, Zoned>(f)(k, v, capacity, core::ptr::null_mut())
        } else {
            core::mem::transmute::<*mut c_void, Plain>(f)(k, v, capacity)
        };
        m32_ok(cpu, m32_handle(t))
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn hash_table(cpu: *mut Cpu, zoned: bool) -> i32 {
    let name = if zoned {
        c"NSCreateHashTableWithZone"
    } else {
        c"NSCreateHashTable"
    };
    // SAFETY: per the contract.
    unsafe {
        let f = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        if f.is_null() {
            return m32_ok(cpu, 0);
        }
        let mut c = HostCallBacks { w: [0u64; 5] };
        for i in 0..5 {
            c.w[i] = table_fn(m32_arg(cpu, i as i32), KEY_SIGS[i]);
        }
        let capacity = u64::from(m32_arg(cpu, 5));
        type Zoned = unsafe extern "C" fn(HostCallBacks<5>, u64, *mut c_void) -> *mut c_void;
        type Plain = unsafe extern "C" fn(HostCallBacks<5>, u64) -> *mut c_void;
        let t = if zoned {
            core::mem::transmute::<*mut c_void, Zoned>(f)(c, capacity, core::ptr::null_mut())
        } else {
            core::mem::transmute::<*mut c_void, Plain>(f)(c, capacity)
        };
        m32_ok(cpu, m32_handle(t))
    }
}

m32_handlers! {
    fn sp_msg_send(vm, cpu) {
        send(vm, cpu, 1)
    }
    fn sp_msg_send_stret(vm, cpu) {
        send(vm, cpu, 2)
    }
    fn sp_msg_send_super(vm, cpu) {
        send_super(vm, cpu, 1)
    }
    fn sp_msg_send_super_stret(vm, cpu) {
        send_super(vm, cpu, 2)
    }

    fn sp_get_class(_vm, cpu) {
        let c = class_named(str_arg(cpu, 0));
        ret(cpu, c)
    }
    fn sp_get_meta_class(_vm, cpu) {
        let c = class_named(str_arg(cpu, 0));
        ret(cpu, if c != 0 { rd(c + OC_ISA) } else { 0 })
    }
    fn sp_class_get_name(_vm, cpu) {
        let c = m32_arg(cpu, 0);
        ret(cpu, if c != 0 { rd(c + OC_NAME) } else { guest_cstring(c"nil".as_ptr()) })
    }
    fn sp_object_get_class(_vm, cpu) {
        let o = m32_arg(cpu, 0);
        if o == 0 {
            return ret(cpu, 0);
        }
        let gc = guest_class_of(o);
        if gc != 0 {
            return ret(cpu, gc);
        }
        let h = m32_objc_to_host(o);
        let c = if h.is_null() { 0 } else { m32_class_guest(object_getClass(h)) };
        ret(cpu, c)
    }
    fn sp_object_get_class_name(_vm, cpu) {
        let o = m32_arg(cpu, 0);
        let gc = if o != 0 { guest_class_of(o) } else { 0 };
        if gc != 0 {
            return ret(cpu, rd(gc + OC_NAME));
        }
        let h = m32_objc_to_host(o);
        ret(cpu, guest_cstring(if h.is_null() { c"nil".as_ptr() } else { object_getClassName(h) }))
    }
    fn sp_class_get_superclass(_vm, cpu) {
        let c = m32_arg(cpu, 0);
        ret(cpu, if c != 0 { rd(c + OC_SUPER) } else { 0 })
    }
    fn sp_sel_register_name(_vm, cpu) {
        let s = {
            let _big = Big::lock();
            sel_intern(str_arg(cpu, 0), 0)
        };
        ret(cpu, s)
    }
    fn sp_sel_get_name(_vm, cpu) {
        let s = m32_arg(cpu, 0); // a guest SEL is its name
        ret(cpu, s)
    }
    fn sp_class_responds_to_selector(_vm, cpu) {
        let (c, s) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if c == 0 {
            return ret(cpu, 0);
        }
        let stop = match lookup(c, s) {
            Ok(_) => return ret(cpu, 1),
            Err(stop) => stop,
        };
        let h = m32_class_host(if stop != 0 { stop } else { c });
        let r = !h.is_null() && class_respondsToSelector(h, m32_sel_host(s));
        ret(cpu, r.into())
    }
    fn sp_class_get_instance_method(_vm, cpu) {
        let v = instance_method(m32_arg(cpu, 0), m32_arg(cpu, 1));
        ret(cpu, v)
    }
    fn sp_class_get_class_method(_vm, cpu) {
        let c = m32_arg(cpu, 0);
        let meta = if c != 0 { rd(c + OC_ISA) } else { 0 };
        m32_wr(esp_of(cpu) + 4, meta);
        let v = instance_method(meta, m32_arg(cpu, 1));
        ret(cpu, v)
    }
    fn sp_method_get_implementation(_vm, cpu) {
        let v = method_imp(m32_arg(cpu, 0));
        ret(cpu, v)
    }
    fn sp_method_set_implementation(_vm, cpu) {
        let v = method_set(m32_arg(cpu, 0), m32_arg(cpu, 1));
        ret(cpu, v)
    }
    // method_exchangeImplementations(m1, m2): either may be a guest method or a handle to a host one.  Crossed, the
    // host runtime took a guest method for its own and faulted (Adium swizzles at launch).  Two host methods swap in the
    // host runtime; otherwise each gets the other's implementation as the guest calls it.
    fn sp_method_exchange_implementations(_vm, cpu) {
        let (m1, m2) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if m1 != 0 && m2 != 0 {
            if m32_is_handle(m1) != 0 && m32_is_handle(m2) != 0 {
                method_exchangeImplementations(m32_host(m1), m32_host(m2));
            } else {
                let (i1, i2) = (method_imp(m1), method_imp(m2));
                method_set(m1, i2);
                method_set(m2, i1);
            }
        }
        ret(cpu, 0)
    }
    fn sp_method_get_type_encoding(_vm, cpu) {
        let m = m32_arg(cpu, 0);
        let v = if m == 0 {
            0
        } else if m32_is_handle(m) == 0 {
            rd(m + 4)
        } else {
            guest_cstring(method_getTypeEncoding(m32_host(m)))
        };
        ret(cpu, v)
    }
    fn sp_method_get_name(_vm, cpu) {
        let m = m32_arg(cpu, 0);
        let v = if m == 0 {
            0
        } else if m32_is_handle(m) != 0 {
            m32_sel_guest(method_getName(m32_host(m)))
        } else {
            rd(m)
        };
        ret(cpu, v)
    }
    fn sp_class_from_string(_vm, cpu) {
        let c = name_of(m32_objc_to_host(m32_arg(cpu, 0))).map_or(0, class_named);
        ret(cpu, c)
    }
    fn sp_string_from_class(_vm, cpu) {
        let c = m32_arg(cpu, 0);
        let v = if c != 0 { ns_string(cstring_of(cname(c)).as_ptr()) } else { 0 };
        ret(cpu, v)
    }
    fn sp_selector_from_string(_vm, cpu) {
        let name = name_of(m32_objc_to_host(m32_arg(cpu, 0)));
        let v = name.map_or(0, |n| {
            let _big = Big::lock();
            sel_intern(n, 0)
        });
        ret(cpu, v)
    }
    fn sp_string_from_selector(_vm, cpu) {
        let s = m32_arg(cpu, 0);
        let v = if s != 0 { ns_string(gptr(s)) } else { 0 };
        ret(cpu, v)
    }
    fn sp_sync_enter(_vm, cpu) {
        let o = m32_objc_to_host(m32_arg(cpu, 0));
        ret(cpu, objc_sync_enter(o) as u32)
    }
    fn sp_sync_exit(_vm, cpu) {
        let o = m32_objc_to_host(m32_arg(cpu, 0));
        ret(cpu, objc_sync_exit(o) as u32)
    }
    // The garbage collector's write barriers, which code built to support it (-fobjc-gc, Adium) calls for every store of
    // an object into a global, an ivar or the heap: without the collector they are the stores themselves, on guest
    // memory.  Unresolved, they answered 0 and stored nothing, and the global stayed nil.
    fn sp_assign(_vm, cpu) {
        // (id value, id *dest)
        let (v, dest) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if dest != 0 {
            m32_wr(dest, v);
        }
        ret(cpu, v)
    }
    fn sp_assign_ivar(_vm, cpu) {
        // (id value, id object, ptrdiff_t offset)
        let (v, obj) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if obj != 0 {
            m32_wr(obj.wrapping_add(m32_arg(cpu, 2)), v);
        }
        ret(cpu, v)
    }
    fn sp_read_weak(_vm, cpu) {
        let at = m32_arg(cpu, 0);
        ret(cpu, if at != 0 { rd(at) } else { 0 })
    }
    fn sp_memmove_collectable(_vm, cpu) {
        let (dst, src, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        if n != 0 {
            core::ptr::copy(m32_h(src).cast::<u8>(), m32_h(dst).cast::<u8>(), n as usize);
        }
        ret(cpu, dst)
    }
    // objc_getProperty(self, _cmd, offset, atomic) / objc_setProperty(self, _cmd, offset, newValue, atomic, copy): the
    // ivar is the guest twin's word at offset
    fn sp_get_property(_vm, cpu) {
        let v = rd(m32_arg(cpu, 0).wrapping_add(m32_arg(cpu, 2)));
        ret(cpu, v)
    }
    fn sp_set_property(_vm, cpu) {
        let (obj, off, val) = (m32_arg(cpu, 0), m32_arg(cpu, 2), m32_arg(cpu, 3));
        let copy = m32_arg(cpu, 5) & 0xff != 0;
        let h = m32_objc_to_host(val);
        let new = if h.is_null() { h } else { m32_msg!(Obj, h, sel(if copy { c"copy" } else { c"retain" })) };
        let at = obj.wrapping_add(off);
        let old = m32_objc_to_host(rd(at));
        m32_wr(at, m32_objc_to_guest(new));
        if !old.is_null() {
            m32_msg!((), old, sel(c"release"));
        }
        ret(cpu, 0)
    }
    fn sp_enumeration_mutation(_vm, cpu) {
        log_once("collection mutated during fast enumeration:", b"objc_enumerationMutation");
        ret(cpu, 0)
    }

    fn sp_ns_log(_vm, cpu) {
        let ap = esp_of(cpu) + 8;
        ns_logv(cpu, ap)
    }
    fn sp_ns_logv(_vm, cpu) {
        let ap = m32_arg(cpu, 1);
        ns_logv(cpu, ap)
    }

    fn sp_create_map_table(_vm, cpu) {
        map_table(cpu, false)
    }
    fn sp_create_map_table_with_zone(_vm, cpu) {
        map_table(cpu, true)
    }
    fn sp_create_hash_table(_vm, cpu) {
        hash_table(cpu, false)
    }
    fn sp_create_hash_table_with_zone(_vm, cpu) {
        hash_table(cpu, true)
    }

    // NSApplicationMain(int argc, const char **argv): argv is the guest's vector of 4-byte pointers, which AppKit read as
    // 8-byte ones and faulted on (SDL 1.2's SDLMain.m calls it in every SDL game that ships it: Wesnoth).  AppKit gets
    // a vector of its own.  It does not return.
    fn sp_application_main(_vm, cpu) {
        let app_main = crate::bridge::bridge_host_symbol(
            c"/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit".as_ptr(),
            c"NSApplicationMain".as_ptr(),
        );
        let esp = esp_of(cpu);
        let argv = rd(esp + 8);
        let mut argc = rd(esp + 4) as i32;
        if !(0..=4096).contains(&argc) || argv == 0 {
            argc = 0;
        }
        let mut hv: Vec<*const c_char> = (0..argc as u32)
            .map(|i| {
                let a = rd(argv + 4 * i);
                if a != 0 { gptr(a) } else { core::ptr::null() }
            })
            .collect();
        hv.push(core::ptr::null());
        let r = if app_main.is_null() {
            1
        } else {
            let app_main: unsafe extern "C" fn(i32, *const *const c_char) -> i32 = core::mem::transmute(app_main);
            app_main(argc, hv.as_ptr())
        };
        ret(cpu, r as u32)
    }
}

/// C `const M32SpecialEntry[] m32_objc_specials`.
pub static M32_OBJC_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_NSApplicationMain" => sp_application_main,
    c"_NSCreateMapTable" => sp_create_map_table, c"_NSCreateMapTableWithZone" => sp_create_map_table_with_zone,
    c"_NSCreateHashTable" => sp_create_hash_table, c"_NSCreateHashTableWithZone" => sp_create_hash_table_with_zone,
    c"_NSLog" => sp_ns_log, c"_NSLogv" => sp_ns_logv,
    c"_objc_msgSend" => sp_msg_send, c"_objc_msgSend_fpret" => sp_msg_send,
    c"_objc_msgSend_stret" => sp_msg_send_stret, c"_objc_msgSendSuper" => sp_msg_send_super,
    c"_objc_msgSendSuper_stret" => sp_msg_send_super_stret,
    c"_objc_getClass" => sp_get_class, c"_objc_lookUpClass" => sp_get_class,
    c"_objc_getRequiredClass" => sp_get_class, c"_objc_getMetaClass" => sp_get_meta_class,
    c"_class_getName" => sp_class_get_name, c"_object_getClass" => sp_object_get_class,
    c"_object_getClassName" => sp_object_get_class_name, c"_class_getSuperclass" => sp_class_get_superclass,
    c"_sel_registerName" => sp_sel_register_name, c"_sel_getUid" => sp_sel_register_name,
    c"_sel_getName" => sp_sel_get_name, c"_class_respondsToSelector" => sp_class_responds_to_selector,
    c"_class_getInstanceMethod" => sp_class_get_instance_method,
    c"_class_getClassMethod" => sp_class_get_class_method,
    c"_method_getImplementation" => sp_method_get_implementation,
    c"_method_exchangeImplementations" => sp_method_exchange_implementations,
    c"_objc_assign_global" => sp_assign,
    c"_objc_assign_strongCast" => sp_assign,
    c"_objc_assign_threadlocal" => sp_assign,
    c"_objc_assign_weak" => sp_assign,
    c"_objc_assign_ivar" => sp_assign_ivar,
    c"_objc_read_weak" => sp_read_weak,
    c"_objc_memmove_collectable" => sp_memmove_collectable,
    c"_method_setImplementation" => sp_method_set_implementation,
    c"_method_getTypeEncoding" => sp_method_get_type_encoding, c"_method_getName" => sp_method_get_name,
    c"_NSClassFromString" => sp_class_from_string, c"_NSStringFromClass" => sp_string_from_class,
    c"_NSSelectorFromString" => sp_selector_from_string, c"_NSStringFromSelector" => sp_string_from_selector,
    c"_objc_sync_enter" => sp_sync_enter, c"_objc_sync_exit" => sp_sync_exit,
    c"_objc_getProperty" => sp_get_property, c"_objc_setProperty" => sp_set_property,
    c"_objc_enumerationMutation" => sp_enumeration_mutation,
};
