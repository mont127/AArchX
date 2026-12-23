//! m32's exports and its trap (include/ocerz/m32.h).
//!
//! Every import of a system library becomes an export with an id; its address is M32_TRAP(id).  The table is a fixed
//! array indexed by id, so the trap reads it without a lock; entries are only ever added, under g_lock.

use crate::cpu::{Cpu, RAX, RSP};
use crate::diag;
use crate::env_set;
use crate::interp::{STEP_EXIT, STEP_FATAL, STEP_OK};
use crate::m32::{
    M32_EX_BAD, M32_EX_DATA, M32_EX_FN, M32_EX_SPECIAL, M32_EX_UNRESOLVED, M32_ID_DYLD, M32_ID_EXIT, M32_ID_FIRST,
    M32_ID_LIMIT, M32_ID_SIGRETURN, M32_ID_TLV, M32Export, M32Special, m32_h, m32_rd, m32_ret, m32_trap_addr, m32_wr,
};
use crate::m32_db::{M32_DB_DATA, M32_DB_FN, M32DbRec};
use crate::types::diag_write;
use crate::util::{cs, cstr_bytes, getenv};
use crate::vm::Vm;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// OCERZ_M32LOG=imports: each import is named as it is bound.
pub static M32_LOG_IMPORTS: AtomicI32 = AtomicI32::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A C string that lives as long as the process.
fn keep(s: &[u8]) -> *mut c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

/// Whether a host symbol is code: the segment of its image that holds it is executable.
fn host_is_code(p: *mut c_void) -> bool {
    const LC_SEGMENT_64: u32 = 0x19;
    const HEADER_BYTES: usize = 32;
    const SECTION_BYTES: usize = 80;
    const SEGMENT_BYTES: usize = 72;
    const INSTRUCTIONS: u32 = 0x8000_0400; // S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS
    const VM_PROT_EXECUTE: u32 = 4;
    // SAFETY: dladdr fills the record; the header and load commands are the loaded image's.
    unsafe {
        let mut info: libc::Dl_info = core::mem::zeroed();
        if libc::dladdr(p, &mut info) == 0 || info.dli_fbase.is_null() {
            return true;
        }
        let mh = info.dli_fbase.cast::<u8>().cast_const();
        let u32_at = |at: *const u8| at.cast::<u32>().read_unaligned();
        let u64_at = |at: *const u8| at.cast::<u64>().read_unaligned();
        let ncmds = u32_at(mh.add(16));
        let commands = || {
            let mut lc = mh.add(HEADER_BYTES);
            (0..ncmds).map(move |_| {
                let at = lc;
                lc = lc.add(u32_at(lc.add(4)) as usize);
                at
            })
        };
        let segments = || commands().filter(|&lc| u32_at(lc) == LC_SEGMENT_64);
        let mut slide = 0u64;
        for seg in segments() {
            if core::slice::from_raw_parts(seg.add(8), 16).starts_with(b"__TEXT\0") {
                slide = (mh as u64).wrapping_sub(u64_at(seg.add(24)));
            }
        }
        let p = p as u64;
        for seg in segments() {
            let lo = u64_at(seg.add(24)).wrapping_add(slide);
            if p < lo || p >= lo + u64_at(seg.add(32)) {
                continue;
            }
            // __TEXT also holds constants (NSZeroPoint)
            for k in 0..u32_at(seg.add(64)) as usize {
                let sc = seg.add(SEGMENT_BYTES + k * SECTION_BYTES);
                let a = u64_at(sc.add(32)).wrapping_add(slide);
                if p >= a && p < a + u64_at(sc.add(40)) {
                    return u32_at(sc.add(64)) & INSTRUCTIONS != 0;
                }
            }
            return u32_at(seg.add(60)) & VM_PROT_EXECUTE != 0;
        }
    }
    true
}

// data32 records: ptr/obj variables hold the host value as the guest sees it, int and blob copy the bytes.  Pointer
// variables can change after load (NSApp): they are live, and m32_refresh_data re-reads them after every crossing
// (ponytail: a scan of every live variable; a few dozen in a game).
const LIVE_MAX: usize = 512;
static G_LIVE: [AtomicPtr<M32Export>; LIVE_MAX] = [const { AtomicPtr::new(core::ptr::null_mut()) }; LIVE_MAX];
static G_LIVE_SEEN: [AtomicPtr<c_void>; LIVE_MAX] = [const { AtomicPtr::new(core::ptr::null_mut()) }; LIVE_MAX];
static G_NLIVE: AtomicUsize = AtomicUsize::new(0);

/// # Safety
///
/// `e` an export of a data variable.
unsafe fn live_value(e: &M32Export, v: *mut c_void) -> u32 {
    // SAFETY: the variable holds an object or a pointer, by its record.
    unsafe {
        if cstr_bytes(e.data_kind) == b"obj" {
            crate::m32_objc::m32_objc_to_guest(v)
        } else {
            crate::m32_handle::m32_handle(v)
        }
    }
}

/// # Safety
///
/// `e` an export of a data variable.
unsafe fn m32_fill_data(e: *mut M32Export) {
    // SAFETY: per the contract; the sizes are the record's.
    unsafe {
        let x = &*e;
        if x.host_fn.is_null() || x.data == 0 {
            return;
        }
        let kind = cstr_bytes(x.data_kind);
        if kind == b"obj" || kind == b"ptr" {
            let v = *x.host_fn.cast::<*mut c_void>();
            m32_wr(x.data, live_value(x, v));
            // the variable's address stands for the host's: GLUT's fonts are the addresses of its font variables
            // (GLUT_BITMAP_HELVETICA_12 is &glutBitmapHelvetica12), which GLUT compares with its own
            crate::m32_handle::m32_alias(x.data, x.host_fn);
            let n = G_NLIVE.load(Relaxed);
            if n < LIVE_MAX {
                G_LIVE_SEEN[n].store(v, Relaxed);
                G_LIVE[n].store(e, Relaxed);
                G_NLIVE.store(n + 1, Release);
            }
        } else if x.gsize <= x.hsize {
            // little-endian: an int's low bytes first
            core::ptr::copy_nonoverlapping(
                x.host_fn.cast::<u8>(),
                m32_h(x.data).cast::<u8>(),
                x.gsize.max(0) as usize,
            );
        }
    }
}

/// Port of C `m32_refresh_data` (src/m32_bridge.c:96).
pub fn m32_refresh_data() {
    // ponytail: after a million crossings (startup, where NSApp and friends get set) every 64th crossing rescans; a
    // variable that changes later is seen within 64 host calls.  The scan after every GL call was 3% of Batman's
    // render thread.
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let n = CALLS.fetch_add(1, Relaxed) + 1;
    if n > 1 << 20 && n & 63 != 0 {
        return;
    }
    for i in 0..G_NLIVE.load(Acquire) {
        // SAFETY: published exports are immortal, and a live one's host_fn is the variable.
        unsafe {
            let e = &*G_LIVE[i].load(Relaxed);
            let v = *e.host_fn.cast::<*mut c_void>();
            if v != G_LIVE_SEEN[i].load(Relaxed) {
                G_LIVE_SEEN[i].store(v, Relaxed);
                m32_wr(e.data, live_value(e, v));
            }
        }
    }
}

const ID_LIMIT: usize = M32_ID_LIMIT as usize;

/// The exports by id; read without the lock.
static G_EXPORTS: [AtomicPtr<M32Export>; ID_LIMIT] = [const { AtomicPtr::new(core::ptr::null_mut()) }; ID_LIMIT];

/// What is known under `G_LOCK`.
struct Table {
    next: u32,
    /// A name keeps its first export.
    by_name: HashMap<Vec<u8>, u32>,
    /// The host functions' ids, in id order.
    by_fn: HashMap<usize, Vec<u32>>,
}

static G_LOCK: LazyLock<Mutex<Table>> = LazyLock::new(|| {
    Mutex::new(Table {
        next: M32_ID_FIRST as u32,
        by_name: HashMap::new(),
        by_fn: HashMap::new(),
    })
});

fn export_at(id: u32) -> Option<&'static M32Export> {
    // SAFETY: published exports are immortal.
    unsafe { G_EXPORTS.get(id as usize)?.load(Acquire).as_ref() }
}

/// Makes a complete export visible under the next id, which it returns.
fn publish(t: &mut Table, e: M32Export) -> u32 {
    let id = t.next;
    t.next += 1;
    let e = Box::leak(Box::new(e));
    G_EXPORTS[id as usize].store(e, Release);
    // SAFETY: the name is a C string of this export.
    let name = unsafe { cstr_bytes(e.name) };
    t.by_name.entry(name.to_vec()).or_insert(id);
    if u32::try_from(e.kind) == Ok(M32_EX_FN) && !e.gnote.is_null() && !e.host_fn.is_null() {
        t.by_fn.entry(e.host_fn as usize).or_default().push(id);
    }
    id
}

/// Port of C `m32_log_once` (src/m32_bridge.c:174).
///
/// # Safety
///
/// C strings.
pub unsafe fn m32_log_once(what: *const c_char, name: *const c_char) {
    static SEEN: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
    // SAFETY: per the contract.
    let (what, name) = unsafe { (cs(what), cs(name)) };
    if lock(&SEEN).insert(format!("{what}|{name}")) {
        diag!("ocerz: m32: {what} {name}\n");
    }
}

/// Port of C `m32_export_hostfn` (src/m32_bridge.c:194): a host function handed to the guest as a callable address (a
/// host IMP, a function pointer from the host).
///
/// # Safety
///
/// `fn_` null or a host function, the notations C strings.
pub unsafe fn m32_export_hostfn(fn_: *mut c_void, gnote: *const c_char, hnote: *const c_char) -> u32 {
    if fn_.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    let (gnote, hnote) = unsafe { (cstr_bytes(gnote), cstr_bytes(hnote)) };
    let mut t = lock(&G_LOCK);
    for &id in t.by_fn.get(&(fn_ as usize)).into_iter().flatten() {
        let Some(x) = export_at(id) else { continue };
        // SAFETY: its notations are C strings.
        if unsafe { cstr_bytes(x.gnote) == gnote && cstr_bytes(x.hnote) == hnote } {
            return m32_trap_addr(id.into());
        }
    }
    if u64::from(t.next) >= M32_ID_LIMIT {
        return 0;
    }
    let e = M32Export {
        lib: keep(b"(host function)"),
        name: keep(format!("hostfn@{fn_:p}").as_bytes()),
        kind: M32_EX_FN as i32,
        host_fn: fn_,
        gnote: keep(gnote),
        hnote: keep(hnote),
        ..M32Export::default()
    };
    m32_trap_addr(publish(&mut t, e).into())
}

/// Port of C `m32_export_by_id` (src/m32_bridge.c:223).
///
/// # Safety
///
/// None beyond the call.
pub unsafe fn m32_export_by_id(id: u32) -> *mut M32Export {
    export_at(id).map_or(core::ptr::null_mut(), |e| core::ptr::from_ref(e).cast_mut())
}

/* A function pointer to an export (dlsym's, a GL extension's) is its trap, and a call through it jumped into the trap
window, which sent the call back to the run loop: out of translated code and in again, every call.  DarkPlaces
calls all of OpenGL that way, a quarter of a million calls a second.  The JIT translates a trap as the import stub
it stands for, `jmp [slot]` with this slot holding the trap, so the call crosses (or runs as a leaf) from inside a
block and chains back like any other (OCERZ_NO_M32_TRAP_BLOCKS=1 turns it off).  0: not an export's. */
static G_TRAP_SLOTS: [AtomicU32; ID_LIMIT] = [const { AtomicU32::new(0) }; ID_LIMIT];

/// Port of C `m32_trap_slot` (src/m32_bridge.c:235).
pub fn m32_trap_slot(trap: u64) -> u32 {
    let id = trap.wrapping_sub(crate::dyldapi::DYLDAPI_LO);
    if env_set!(c"OCERZ_NO_M32_TRAP_BLOCKS") || !(M32_ID_FIRST..M32_ID_LIMIT).contains(&id) {
        return 0;
    }
    let cell = &G_TRAP_SLOTS[id as usize];
    let slot = cell.load(Acquire);
    if slot != 0 {
        return slot;
    }
    let _held = lock(&G_LOCK);
    let callable = export_at(id as u32).is_some_and(|e| u32::try_from(e.kind) != Ok(M32_EX_DATA));
    if cell.load(Relaxed) == 0 && callable {
        let slot = crate::m32_mem::m32_static_alloc(4, 4);
        if slot != 0 {
            m32_wr(slot, trap as u32);
            cell.store(slot, Release);
        }
    }
    cell.load(Relaxed)
}

/* OCERZ_M32_HUD=<overlay dylib>: an FPS overlay (simpleoverlay, whose exported fake_dlsym hands back its
CGLFlushDrawable wrapper) is loaded here rather than through DYLD_INSERT_LIBRARIES, which every child process
inherits (Batman then ran a shell and quit); each frame the guest presents is drawn on before the real flush.  It
is loaded at start, with AppKit, because its first lookup also swizzles -[NSOpenGLContext flushBuffer], which is how
games that never import CGLFlushDrawable present (Left 4 Dead 2).  AppKit is opened as the bridge opens a framework,
CoreFoundation first with the game's identity: opened plainly, the main bundle was ocerz's and MW3's launcher found
no nib. */
type HudLookup = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;

static G_HUD_LOOKUP: std::sync::OnceLock<HudLookup> = std::sync::OnceLock::new();

/// Port of C `m32_hud_start` (src/m32_bridge.c:260).
pub fn m32_hud_start() {
    let Some(hud) = getenv(c"OCERZ_M32_HUD") else { return };
    // SAFETY: C strings; fake_dlsym has dlsym's type.
    unsafe {
        crate::bridge::bridge_host_library(c"/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit".as_ptr());
        let h = libc::dlopen(hud.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        let found = if h.is_null() {
            h
        } else {
            libc::dlsym(h, c"fake_dlsym".as_ptr())
        };
        if !found.is_null() {
            let lookup = core::mem::transmute::<*mut c_void, HudLookup>(found);
            let _ = G_HUD_LOOKUP.set(lookup);
            lookup(libc::RTLD_DEFAULT, c"CGLFlushDrawable".as_ptr());
        }
        let state = if found.is_null() { "not loaded" } else { "loaded" };
        diag!("ocerz: m32: HUD {}: {state}\n", hud.to_string_lossy());
    }
}

/// # Safety
///
/// `sym` a C string.
unsafe fn hud_wrap(sym: *const c_char, fn_: *mut c_void) -> *mut c_void {
    let Some(lookup) = G_HUD_LOOKUP.get() else { return fn_ };
    // SAFETY: per the contract.
    unsafe {
        if fn_.is_null() || cstr_bytes(sym) != b"CGLFlushDrawable" {
            return fn_;
        }
        let w = lookup(libc::RTLD_DEFAULT, sym);
        if w.is_null() { fn_ } else { w }
    }
}

/// Port of C `m32_export_special` (src/m32_bridge.c:283): an export answered by `fn_`, which finds what it serves by
/// its trap (cpu->rip).
///
/// # Safety
///
/// `name` a C string.
pub unsafe fn m32_export_special(name: *const c_char, fn_: M32Special) -> u32 {
    let mut t = lock(&G_LOCK);
    if u64::from(t.next) >= M32_ID_LIMIT {
        return 0;
    }
    let e = M32Export {
        lib: keep(b"(m32)"),
        // SAFETY: per the contract.
        name: keep(unsafe { cstr_bytes(name) }),
        special: fn_,
        kind: M32_EX_SPECIAL as i32,
        ..M32Export::default()
    };
    m32_trap_addr(publish(&mut t, e).into())
}

/// Port of C `m32_refill_data` (src/m32_bridge.c:303): copies a host variable into the guest's copy of it again, if
/// the guest imported it: a fork child's mach_task_self_ and bootstrap_port, which libSystem sets afresh there and the
/// guest copied in its parent.
///
/// # Safety
///
/// `name` a C string.
pub unsafe fn m32_refill_data(name: *const c_char) {
    let t = lock(&G_LOCK);
    // SAFETY: per the contract; published exports are immortal.
    unsafe {
        let name = cstr_bytes(name);
        for id in M32_ID_FIRST as u32..t.next {
            let e = m32_export_by_id(id);
            if !e.is_null() && cstr_bytes((*e).name) == name && u32::try_from((*e).kind) == Ok(M32_EX_DATA) {
                m32_fill_data(e);
            }
        }
    }
}

/// The plain name `dlsym` knows an import by: without the underscore and the variant suffix.
fn base_name(name: &[u8]) -> CString {
    let name = name.strip_prefix(b"_").unwrap_or(name);
    let name = &name[..name.len().min(255)];
    CString::new(name.split(|&c| c == b'$').next().unwrap_or(name)).unwrap_or_default()
}

/// Fills `e` from the database's record for the import.
///
/// # Safety
///
/// `lib` null or a C string, `r` a record of the database's.
unsafe fn apply_record(e: &mut M32Export, lib: *const c_char, r: &M32DbRec) {
    const FILE_RETURNS: [&[u8]; 8] = [
        b"fopen",
        b"fdopen",
        b"freopen",
        b"popen",
        b"tmpfile",
        b"funopen",
        b"fmemopen",
        b"open_memstream",
    ];
    let from = if lib.is_null() {
        crate::bridge::BRIDGE_LIBSYSTEM.as_ptr()
    } else {
        lib
    };
    e.variant = r.variant;
    e.host_symbol = r.host_symbol;
    // SAFETY: the record's strings are C strings.
    unsafe {
        let host = || {
            let found = crate::bridge::bridge_host_symbol(from, r.host_symbol);
            if found.is_null() {
                libc::dlsym(libc::RTLD_DEFAULT, r.host_symbol)
            } else {
                found
            }
        };
        match u32::try_from(r.kind) {
            Ok(M32_DB_FN) => {
                e.kind = M32_EX_FN as i32;
                e.gnote = r.guest;
                e.hnote = r.host;
                e.host_fn = host();
                if e.host_fn.is_null() {
                    e.kind = M32_EX_BAD as i32;
                    e.reason = c"host-missing".as_ptr();
                }
                e.host_fn = hud_wrap(r.host_symbol, e.host_fn);
                e.host_fn = crate::m32_carbon::m32_carbon_wrap(r.host_symbol, e.host_fn);
                e.file_ret = i32::from(FILE_RETURNS.contains(&cstr_bytes(r.host_symbol)));
            }
            Ok(M32_DB_DATA) => {
                e.kind = M32_EX_DATA as i32;
                e.gsize = r.guest_size;
                e.hsize = r.host_size;
                e.data_kind = r.data_kind;
                e.host_fn = host();
            }
            _ => {
                e.kind = M32_EX_BAD as i32;
                e.reason = r.reason;
            }
        }
    }
}

/// Port of C `m32_export` (src/m32_bridge.c:313): the trap address for an import of `name` from `lib` (null: flat
/// lookup).  One export per symbol name.
///
/// # Safety
///
/// `lib` null or a C string, `name` a C string.
pub unsafe fn m32_export(lib: *const c_char, name: *const c_char) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let text = cstr_bytes(name);
        let mut t = lock(&G_LOCK);
        if let Some(&found) = t.by_name.get(text) {
            // a variable is its guest address, every time
            let data = export_at(found).map_or(0, |e| e.data);
            return if data != 0 { data } else { m32_trap_addr(found.into()) };
        }
        if u64::from(t.next) >= M32_ID_LIMIT {
            diag!("ocerz: m32: out of export ids at {}\n", cs(name));
            return 0;
        }
        let mut e = M32Export {
            lib: keep(if lib.is_null() { b"(flat)" } else { cstr_bytes(lib) }),
            name: keep(text),
            gl_ptr: crate::m32_gl::m32_gl_ptr_kind(name),
            special: crate::m32_libsystem::m32_special(name),
            ..M32Export::default()
        };
        e.kind = if e.special.is_some() {
            M32_EX_SPECIAL
        } else {
            M32_EX_UNRESOLVED
        } as i32;
        // GNU libiconv's own names, which Apple's libiconv exported beside iconv's until Apple silicon (Firefox 3.6)
        let looked: &[u8] = match text {
            b"_libiconv" => b"_iconv",
            b"_libiconv_open" => b"_iconv_open",
            b"_libiconv_close" => b"_iconv_close",
            _ => text,
        };
        let looked = CString::new(looked).unwrap_or_default();
        if e.special.is_none() {
            let mut r: M32DbRec = core::mem::zeroed();
            if crate::m32_db::m32_db_lookup(lib, looked.as_ptr(), &raw mut r) != 0 {
                apply_record(&mut e, lib, &r);
            }
        }
        let id = t.next;
        let mut addr = m32_trap_addr(id.into());
        let mut hv = core::ptr::null_mut();
        if e.special.is_none() {
            let base = base_name(text);
            // frameworks open RTLD_LOCAL: ask the handle
            let lh = if lib.is_null() {
                core::ptr::null_mut()
            } else {
                crate::bridge::bridge_host_library(lib)
            };
            if !lh.is_null() {
                hv = libc::dlsym(lh, base.as_ptr());
            }
            if hv.is_null() {
                hv = libc::dlsym(libc::RTLD_DEFAULT, base.as_ptr());
            }
        }
        let sd = if e.special.is_some() {
            0
        } else {
            crate::m32_libsystem::m32_special_data(name, hv)
        };
        let is_data = e.kind == M32_EX_DATA as i32;
        let mut fill = false;
        if sd != 0 {
            e.kind = M32_EX_DATA as i32;
            e.data = sd;
            addr = sd;
        } else if is_data && cstr_bytes(e.data_kind) != b"opaque" && e.gsize > 0 {
            e.data = crate::m32_mem::m32_static_alloc(e.gsize.max(4) as u32, 4);
            addr = e.data;
            fill = true;
        } else if is_data {
            // opaque: a placeholder whose address stands for the host object
            e.data = crate::m32_mem::m32_static_alloc(64, 16);
            if !e.host_fn.is_null() {
                crate::m32_handle::m32_alias(e.data, e.host_fn);
            }
            addr = e.data;
        } else if (e.kind == M32_EX_BAD as i32 || e.kind == M32_EX_UNRESOLVED as i32)
            && !hv.is_null()
            && !host_is_code(hv)
        {
            // data whose layouts differ or that no header declares: a zeroed guest placeholder aliased to the host
            // variable, so passing its address (&kCFTypeArrayCallBacks) reaches the host one, and a read sees 0
            if e.kind == M32_EX_UNRESOLVED as i32 {
                e.reason = c"undeclared-data".as_ptr();
            }
            e.kind = M32_EX_BAD as i32;
            e.data = crate::m32_mem::m32_static_alloc(64, 16);
            crate::m32_handle::m32_alias(e.data, hv);
            addr = e.data;
        }
        publish(&mut t, e); // published after it is complete
        if fill {
            m32_fill_data(m32_export_by_id(id));
        }
        drop(t);
        if M32_LOG_IMPORTS.load(Relaxed) != 0
            && let Some(e) = export_at(id)
        {
            const KINDS: [&str; 5] = ["unresolved", "special", "fn", "needs a special", "data"];
            let is_fn = e.kind == M32_EX_FN as i32;
            let note = if is_fn {
                cs(e.gnote)
            } else if e.kind == M32_EX_BAD as i32 {
                cs(e.reason)
            } else {
                "".into()
            };
            let host = if is_fn { cs(e.hnote) } else { "".into() };
            diag!(
                "ocerz: m32: import {} {} -> {} {note} {host} @{addr:#x}\n",
                cs(e.lib),
                cs(name),
                KINDS[e.kind as usize]
            );
        }
        addr
    }
}

/// Port of C `m32_fastcall` (src/m32_bridge.c:424): a crossing made from inside a translated block, the i386 form of
/// `vdylib_fastcall`: the export at `trap` runs with esp at the return address the guest's call pushed.  0 when it came
/// back the way a function does - rip the word that was at esp, esp 4 (cdecl) to 4+256 (stdcall) higher - with nothing
/// pending and no translation retired meanwhile, so the block can return in place; otherwise the step code + 1, and
/// the block leaves for the dispatcher to carry on from rip.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe extern "C" fn m32_fastcall(vm: *mut Vm, cpu: *mut Cpu, trap: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let epoch = crate::jit::jit_retire_epoch();
        let esp0 = (*cpu).gpr[RSP as usize] as u32;
        let ret = m32_rd(esp0);
        (*cpu).rip = trap.into();
        if (*cpu).cc_op != crate::flags::CC_NONE {
            crate::flags::ocerz_flags_materialize(cpu);
        }
        let rc = m32_trap(vm, cpu);
        let moved = ((*cpu).gpr[RSP as usize] as u32).wrapping_sub(esp0);
        if rc == STEP_OK as i32
            && (*cpu).rip == u64::from(ret)
            && (4..=4 + 256).contains(&moved)
            && (*cpu).interrupt == 0
            && (*cpu).terminated == 0
            && (*vm).exited == 0
            && (*cpu).suspend_count == 0
            && (*cpu).interp_once == 0
            && crate::jit::jit_retire_epoch() == epoch
        {
            return 0;
        }
        if rc == STEP_EXIT as i32 || rc == STEP_FATAL as i32 {
            return rc + 1;
        }
        STEP_OK as i32 + 1
    }
}

/// Port of C `m32_trap` (src/m32_bridge.c:443): every call the guest makes into the host: host code runs without
/// FPCR.AH.
///
/// # Safety
///
/// `vm`, `cpu` at the trap.
pub unsafe fn m32_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if crate::m32_libsystem::M32_SIG_PENDING.load(Relaxed) != 0
            && (*cpu).rip.wrapping_sub(crate::dyldapi::DYLDAPI_LO) < M32_ID_LIMIT
        {
            crate::m32_libsystem::m32_signals_deliver(vm); // a signal's guest handler runs before the call
        }
        let fpcr = crate::cpu::afp_host();
        let r = trap_dispatch(vm, cpu);
        crate::cpu::afp_restore(fpcr);
        r
    }
}

/// Whether `OCERZ_M32_CALLLOG=<name part>[|<part>...]` names this import.
fn calllog_hit(name: &[u8]) -> bool {
    static PARTS: LazyLock<Vec<&'static [u8]>> = LazyLock::new(|| {
        getenv(c"OCERZ_M32_CALLLOG").map_or(Vec::new(), |v| v.to_bytes().split(|&c| c == b'|').collect())
    });
    PARTS
        .iter()
        .map(|p| &p[..p.len().min(127)])
        .any(|p| !p.is_empty() && name.windows(p.len()).any(|w| w == p))
}

/// `OCERZ_M32_CALLLOG_DESC=<k>`: argument k (0-based) described by CF - name only CF-object arguments.
///
/// # Safety
///
/// `esp` the call's stack.
unsafe fn calllog_describe(esp: u32) {
    let Some(dk) = getenv(c"OCERZ_M32_CALLLOG_DESC") else {
        return;
    };
    // SAFETY: CoreFoundation's functions, looked up by name.
    unsafe {
        let desc = libc::dlsym(libc::RTLD_DEFAULT, c"CFCopyDescription".as_ptr());
        let cstr = libc::dlsym(libc::RTLD_DEFAULT, c"CFStringGetCString".as_ptr());
        let o = crate::m32_handle::m32_host(m32_rd(esp + 4 + 4 * crate::util::atoi(dk) as u32));
        if o.is_null() || desc.is_null() || cstr.is_null() {
            return;
        }
        let desc: unsafe extern "C" fn(*const c_void) -> *mut c_void = core::mem::transmute(desc);
        let cstr: unsafe extern "C" fn(*const c_void, *mut c_char, i64, u32) -> c_int = core::mem::transmute(cstr);
        let d = desc(o);
        let mut buf = [0 as c_char; 4096];
        if !d.is_null() && cstr(d, buf.as_mut_ptr(), buf.len() as i64, 0x0800_0100) != 0 {
            diag!(
                "ocerz: m32: calllog   arg {} = {}\n",
                dk.to_string_lossy(),
                cs(buf.as_ptr())
            );
        }
    }
}

/// # Safety
///
/// As [`m32_trap`].
unsafe fn trap_dispatch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let id = (*cpu).rip.wrapping_sub(crate::dyldapi::DYLDAPI_LO) as u32;
        match u64::from(id) {
            M32_ID_EXIT => {
                libc::fflush(core::ptr::null_mut());
                libc::exit(((*cpu).gpr[RAX as usize] & 0xff) as c_int);
            }
            M32_ID_TLV => return crate::m32_thread::m32_tlv_trap(vm, cpu),
            M32_ID_DYLD => return crate::m32_selfload::m32_dyld_entry(vm, cpu),
            M32_ID_SIGRETURN => return crate::m32_libsystem::m32_sigreturn(vm, cpu),
            _ => {}
        }
        let e = m32_export_by_id(id);
        if e.is_null() {
            diag!(
                "ocerz: m32: call to trap id {id:#x} with no export (from {:#x})\n",
                m32_rd((*cpu).gpr[RSP as usize] as u32)
            );
            crate::vm::vm_request_exit(vm, 134);
            return STEP_EXIT as i32;
        }
        crate::m32_stdio::m32_load_errno();
        let x = &*e;
        if env_set!(c"OCERZ_M32_CALLLOG") && calllog_hit(cstr_bytes(x.name)) {
            let esp = (*cpu).gpr[RSP as usize] as u32;
            let rc = match x.special {
                Some(f) => f(vm, cpu),
                None if x.kind == M32_EX_FN as i32 => crate::m32_cross::m32_cross(vm, cpu, e),
                None => -1,
            };
            diag!(
                "ocerz: m32: calllog [t{}] {}({:#x}, {:#x}, {:#x}, {:#x}) from {:#x} -> eax {:#x}\n",
                libc::pthread_mach_thread_np(libc::pthread_self()),
                cs(x.name),
                m32_rd(esp + 4),
                m32_rd(esp + 8),
                m32_rd(esp + 12),
                m32_rd(esp + 16),
                m32_rd(esp),
                (*cpu).gpr[RAX as usize] as u32
            );
            calllog_describe(esp);
            if rc >= 0 {
                return rc;
            }
        }
        if let Some(f) = x.special {
            return f(vm, cpu);
        }
        if x.kind == M32_EX_FN as i32 {
            return crate::m32_cross::m32_cross(vm, cpu, e);
        }
        if x.kind == M32_EX_BAD as i32 {
            m32_log_once(x.reason, x.name);
        } else {
            let what: &CStr = c"unresolved, returning 0:";
            m32_log_once(what.as_ptr(), x.name);
        }
        m32_ret(cpu, 0, 0, 0);
        STEP_OK as i32
    }
}
