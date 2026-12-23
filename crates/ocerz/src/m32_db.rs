//! m32's i386 API database (`runtime/apis32/macos/<version>/<leaf>.api`, written by
//! tools/sdkgen.sh --guest i386).  Records:
//!
//! ```text
//! fn32 <export> <host symbol> <guest notation> <host notation>
//! data32 <export> <host symbol> <guest size> <host size> ptr|int|blob
//! bad32 <export> <reason>
//! ```
//!
//! A library's file is read the first time something is looked up in it and kept for the life of the process.
//! i386 import names carry variant suffixes the x86_64 export list does not ($UNIX2003, $INODE64, $DARWIN_EXTSN,
//! $NOCANCEL): lookups strip everything from the first '$'.

use crate::diag;
use crate::types::diag_write;
use crate::util::{cstr_bytes, getenv};
use core::ffi::{c_char, c_int};
use std::ffi::{CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// A function: host symbol and the two notations.
pub const M32_DB_FN: u32 = 1;
/// A variable.
pub const M32_DB_DATA: u32 = 2;
/// An export that cannot cross, with the reason.
pub const M32_DB_BAD: u32 = 3;

/// C `M32DbRec` (m32_db.h).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32DbRec {
    pub kind: i32,
    /// Export name without variant suffix.
    pub name: *mut c_char,
    pub host_symbol: *mut c_char,
    /// Notations (fn32).
    pub guest: *mut c_char,
    pub host: *mut c_char,
    pub guest_size: i32,
    pub host_size: i32,
    /// ptr, int, blob (data32).
    pub data_kind: *mut c_char,
    /// bad32.
    pub reason: *mut c_char,
    /// The looked-up name's suffix, from its first '$', or null.
    pub variant: *const c_char,
}

// SAFETY: the strings are leaked and never written.
unsafe impl Send for M32DbRec {}

struct Lib {
    leaf: Vec<u8>,
    recs: Vec<M32DbRec>,
}

static G_LIBS: LazyLock<Mutex<Vec<Lib>>> = LazyLock::new(Default::default);

fn libs() -> MutexGuard<'static, Vec<Lib>> {
    G_LIBS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn name_of(r: &M32DbRec) -> &[u8] {
    // SAFETY: a record's name is a C string.
    unsafe { cstr_bytes(r.name) }
}

/// `runtime/apis32/macos/<version>`.
static G_DIR: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
    let var = |name| getenv(name).map(core::ffi::CStr::to_bytes).filter(|v| !v.is_empty());
    let root = if let Some(dir) = var(c"OCERZ_APIDB32") {
        PathBuf::from(OsStr::from_bytes(dir))
    } else if let Some(apidb) = var(c"OCERZ_APIDB") {
        // .../AArchX/apis -> .../AArchX/apis32
        PathBuf::from(OsStr::from_bytes(&[apidb, b"32"].concat()))
    } else {
        let exe = std::env::current_exe().and_then(std::fs::canonicalize);
        exe.ok()
            .and_then(|p| p.parent().map(|d| d.join("runtime/apis32")))
            .unwrap_or_default()
    };
    let macos = root.join("macos");
    let Ok(entries) = std::fs::read_dir(&macos) else {
        diag!(
            "ocerz: m32: no i386 API database at {} (make apis32)\n",
            macos.display()
        );
        return None;
    };
    // ponytail: newest by string order; fine while only one SDK is present
    entries
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .filter(|n| !n.as_bytes().starts_with(b"."))
        .max_by(|a, b| a.as_bytes().cmp(b.as_bytes()))
        .map(|best| macos.join(best))
});

/// Port of C `m32_db_dir` (src/m32_db.c:67): the database directory, or null.
///
/// # Safety
///
/// None beyond the call.
pub unsafe fn m32_db_dir() -> *const c_char {
    static DIR: LazyLock<Option<CString>> =
        LazyLock::new(|| G_DIR.as_ref().and_then(|d| CString::new(d.as_os_str().as_bytes()).ok()));
    DIR.as_ref().map_or(core::ptr::null(), |d| d.as_ptr())
}

fn keep(s: &[u8]) -> *mut c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

fn number(s: &[u8]) -> c_int {
    CString::new(s).map_or(0, |s| crate::util::atoi(&s))
}

/// One line of a database file.
fn record(line: &[u8]) -> Option<M32DbRec> {
    let w: Vec<&[u8]> = line
        .split(|&c| matches!(c, b' ' | b'\t' | b'\n'))
        .filter(|s| !s.is_empty())
        .take(8)
        .collect();
    if w.len() < 3 {
        return None;
    }
    let none = core::ptr::null_mut();
    let mut r = M32DbRec {
        kind: 0,
        name: none,
        host_symbol: none,
        guest: none,
        host: none,
        guest_size: 0,
        host_size: 0,
        data_kind: none,
        reason: none,
        variant: core::ptr::null(),
    };
    match (w[0], w.len()) {
        (b"fn32", 5) => {
            r.kind = M32_DB_FN as i32;
            r.guest = keep(w[3]);
            r.host = keep(w[4]);
        }
        (b"data32", 6) => {
            r.kind = M32_DB_DATA as i32;
            r.guest_size = number(w[3]);
            r.host_size = number(w[4]);
            r.data_kind = keep(w[5]);
        }
        (b"bad32", 3) => {
            r.kind = M32_DB_BAD as i32;
            r.reason = keep(w[2]);
        }
        _ => return None,
    }
    r.name = keep(w[1]);
    if r.kind != M32_DB_BAD as i32 {
        r.host_symbol = keep(w[2]);
    }
    Some(r)
}

/// The record of `name` in the database of the library `leaf`, loading it first if need be.
fn find(libs: &mut Vec<Lib>, leaf: &[u8], name: &[u8]) -> Option<M32DbRec> {
    let at = libs.iter().position(|l| l.leaf == leaf).unwrap_or_else(|| {
        let text = G_DIR
            .as_ref()
            .and_then(|d| std::fs::read(d.join(OsStr::from_bytes(&[leaf, b".api"].concat()))).ok())
            .unwrap_or_default();
        let mut recs: Vec<M32DbRec> = text.split(|&c| c == b'\n').filter_map(record).collect();
        recs.sort_by(|a, b| name_of(a).cmp(name_of(b)));
        libs.push(Lib {
            leaf: leaf.to_vec(),
            recs,
        });
        libs.len() - 1
    });
    let recs = &libs[at].recs;
    recs.binary_search_by(|r| name_of(r).cmp(name)).ok().map(|i| recs[i])
}

/// Libraries whose files a flat lookup, or a symbol a library re-exports, falls back to.
const FALLBACK: [&[u8]; 8] = [
    b"libSystem.B.dylib",
    b"CoreFoundation",
    b"Foundation",
    b"AppKit",
    b"libobjc.A.dylib",
    b"ApplicationServices",
    b"CoreServices",
    b"OpenGL",
];

/// Port of C `m32_db_lookup` (src/m32_db.c:142): 1 with `out` filled when the database knows the symbol.
///
/// # Safety
///
/// `install_name` null or a C string, `symbol` a C string, `out` writable.
pub unsafe fn m32_db_lookup(install_name: *const c_char, symbol: *const c_char, out: *mut M32DbRec) -> i32 {
    // SAFETY: per the contract.
    let full = unsafe { cstr_bytes(symbol) };
    let dollar = full.iter().position(|&c| c == b'$');
    let base = &full[..dollar.unwrap_or(full.len()).min(511)];
    let leaf = if install_name.is_null() {
        None
    } else {
        // SAFETY: per the contract.
        let name = unsafe { cstr_bytes(install_name) };
        name.rsplit(|&c| c == b'/').next()
    };
    let mut libs = libs();
    let found = leaf
        .and_then(|l| find(&mut libs, l, base))
        .or_else(|| FALLBACK.iter().find_map(|l| find(&mut libs, l, base)))
        .or_else(|| {
            // an umbrella re-exports its parts (ApplicationServices: CoreGraphics, CoreText...): every file
            let entries = std::fs::read_dir(G_DIR.as_ref()?).ok()?;
            entries.filter_map(Result::ok).find_map(|e| {
                let file = e.file_name();
                let lf = file.as_bytes().strip_suffix(b".api").filter(|l| !l.is_empty())?;
                find(&mut libs, lf, base)
            })
        });
    let Some(mut r) = found else { return 0 };
    // SAFETY: the suffix lies within the caller's string; `out` per the contract.
    unsafe {
        r.variant = dollar.map_or(core::ptr::null(), |d| symbol.add(d));
        out.write(r);
    }
    1
}
