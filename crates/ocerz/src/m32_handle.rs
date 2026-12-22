//! m32's pointer rule (include/ocerz/m32.h).
//!
//! The guest never holds a host address.  A host pointer inside the window is the guest address it already is; a
//! host object with a guest twin (a guest ObjC object, a guest CFConstantString, a guest block) is that twin; any
//! other host pointer gets an 8-byte handle cell in [M32_HANDLE_LO, M32_HANDLE_HI): word 0 is an isa word the
//! Objective-C layer fills (0 until then), word 1 the cell's index.  Reading through a handle therefore sees a sane
//! isa and nothing else of the host object.
//!
//! ponytail: one global lock and handles that are never freed; the per-minute log line counts them, and per-object
//! lifetime (associated-object dealloc hooks) comes in if the count grows per frame.

use crate::diag;
use crate::m32::{M32_HANDLE_HI, M32_HANDLE_LO, m32_g, m32_h, m32_in_window, m32_wr};
use crate::types::diag_write;
use crate::util::cstr_bytes;
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError, RwLock};

#[derive(Default)]
struct Handles {
    /// Host pointer to cell index.
    by_host: HashMap<usize, u32>,
    /// Guest address to the host object it stands for.
    alias: HashMap<u32, usize>,
    /// Host object to the guest address standing for it.
    alias_rev: HashMap<usize, u32>,
    /// Content to guest copies of host strings.
    strings: HashMap<Vec<u8>, Vec<u32>>,
}

static G: LazyLock<Mutex<Handles>> = LazyLock::new(Default::default);
/// Cell index to host pointer.
static G_HOST: RwLock<Vec<usize>> = RwLock::new(Vec::new());
static G_NCELLS: AtomicU32 = AtomicU32::new(0);
static G_HAVE_ALIAS: AtomicBool = AtomicBool::new(false);

fn lock() -> MutexGuard<'static, Handles> {
    G.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Port of C `m32_is_handle` (src/m32_handle.c:100).
pub fn m32_is_handle(g: u32) -> i32 {
    let g = u64::from(g);
    let end = M32_HANDLE_LO + 8 * u64::from(G_NCELLS.load(Acquire));
    i32::from(g >= M32_HANDLE_LO && g < end && g & 7 == 0)
}

/// Port of C `m32_host` (src/m32_handle.c:105): 0 is null, a handle its host pointer, an alias the object it stands
/// for, else the window address.
///
/// # Safety
///
/// `g` a value of the guest's.
pub unsafe fn m32_host(g: u32) -> *mut c_void {
    if g == 0 {
        return core::ptr::null_mut();
    }
    if (M32_HANDLE_LO..M32_HANDLE_HI).contains(&u64::from(g)) {
        let i = ((u64::from(g) - M32_HANDLE_LO) / 8) as usize;
        let hosts = G_HOST.read().unwrap_or_else(PoisonError::into_inner);
        return match hosts.get(i) {
            Some(&h) if g & 7 == 0 => h as *mut c_void,
            _ => core::ptr::null_mut(),
        };
    }
    if G_HAVE_ALIAS.load(Acquire) {
        if let Some(&h) = lock().alias.get(&g) {
            return h as *mut c_void;
        }
    }
    m32_h(g)
}

/// Port of C `m32_handle` (src/m32_handle.c:126): the guest value standing for a host pointer: 0 for null, an
/// in-window pointer's offset, an alias's guest object, else a handle cell.
///
/// # Safety
///
/// `host` null or a host object.
pub unsafe fn m32_handle(host: *mut c_void) -> u32 {
    if host.is_null() {
        return 0;
    }
    if m32_in_window(host) {
        return m32_g(host);
    }
    let key = host as usize;
    let mut st = lock();
    if G_HAVE_ALIAS.load(Relaxed) {
        if let Some(&g) = st.alias_rev.get(&key) {
            return g;
        }
    }
    let v = match st.by_host.get(&key) {
        Some(&v) => v,
        None => {
            let v = G_NCELLS.load(Relaxed);
            if u64::from(v) >= (M32_HANDLE_HI - M32_HANDLE_LO) / 8 {
                diag!("ocerz: m32: out of handles\n");
                return 0;
            }
            G_HOST.write().unwrap_or_else(PoisonError::into_inner).push(key);
            let cell = (M32_HANDLE_LO as u32) + 8 * v;
            m32_wr(cell, 0);
            m32_wr(cell + 4, v);
            G_NCELLS.store(v + 1, Release);
            st.by_host.insert(key, v);
            v
        }
    };
    (M32_HANDLE_LO as u32) + 8 * v
}

/// Port of C `m32_handle_twin_lookup` (src/m32_handle.c:159): the guest object aliased to `host`, or 0 (no handle is
/// made).
///
/// # Safety
///
/// `host` a host object.
pub unsafe fn m32_handle_twin_lookup(host: *mut c_void) -> u32 {
    if !G_HAVE_ALIAS.load(Acquire) {
        return 0;
    }
    lock().alias_rev.get(&(host as usize)).copied().unwrap_or(0)
}

/// Port of C `m32_alias` (src/m32_handle.c:173): the guest-resident object `g` stands for `host`.
///
/// # Safety
///
/// `host` a host object.
pub unsafe fn m32_alias(g: u32, host: *mut c_void) {
    let mut st = lock();
    st.alias.insert(g, host as usize);
    st.alias_rev.insert(host as usize, g);
    G_HAVE_ALIAS.store(true, Release);
}

/// Port of C `m32_unalias` (src/m32_handle.c:195): `host` is gone (or `g` is): neither stands for the other any more.
///
/// # Safety
///
/// `host` as it was aliased.
pub unsafe fn m32_unalias(g: u32, host: *mut c_void) {
    let mut st = lock();
    if st.alias_rev.get(&(host as usize)) == Some(&g) {
        st.alias_rev.remove(&(host as usize));
    }
    if st.alias.get(&g) == Some(&(host as usize)) {
        st.alias.remove(&g);
    }
}

/// Port of C `m32_handle_count` (src/m32_handle.c:212).
pub fn m32_handle_count() -> u32 {
    G_NCELLS.load(Relaxed)
}

/// Port of C `m32_cstring` (src/m32_handle.c:218): a C string for the guest.  Guest memory stays where it is, host
/// memory is copied once per distinct string.
///
/// # Safety
///
/// `host` null or a C string.
pub unsafe fn m32_cstring(host: *const c_char) -> u32 {
    if host.is_null() {
        return 0;
    }
    if m32_in_window(host.cast()) {
        return m32_g(host.cast());
    }
    // SAFETY: per the contract.
    let text = unsafe { cstr_bytes(host) };
    let mut st = lock();
    let copies = st.strings.entry(text.to_vec()).or_default();
    // the guest may have written over a copy it was given
    // SAFETY: the copies are C strings in static guest memory.
    if let Some(&g) = copies.iter().find(|&&g| unsafe { cstr_bytes(m32_h(g).cast()) } == text) {
        return g;
    }
    // slack past the NUL: scanners peek at p[1] (a GL extension list)
    let g = crate::m32_mem::m32_static_alloc(text.len() as u32 + 1 + 16, 4);
    if g != 0 {
        // SAFETY: the block holds the string and its NUL.
        unsafe { core::ptr::copy_nonoverlapping(host.cast::<u8>(), m32_h(g).cast::<u8>(), text.len() + 1) };
        copies.push(g);
    }
    g
}
