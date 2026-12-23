//! Objective-C type encodings for m32 (include/ocerz/m32_objc.h).
//!
//! m32_encoding_notation turns an encoding ("v24@0:4{_NSRect={_NSPoint=ff}{_NSSize=ff}}8") into m32's notation
//! ("v(@:{ffff})") for either side: the letters mean the same on i386 and arm64 except that 'l' is always a 32-bit
//! long in an encoding (LP64 spells long 'q'), which is what makes the two encodings of one method pair up.
//!
//! m32_objc_guest_encoding answers the i386 encoding of a host class's method from runtime/apis32's .objc32 files
//! (sdkgen --guest i386): the class, its superclasses, then their protocols.

use crate::m32_objcrt::api::{class_copyProtocolList, class_getName, class_getSuperclass, protocol_getName};
use crate::m32_sig::M32_MAX_MEMBERS;
use crate::util::{cstr_bytes, getenv};
use core::cell::{Cell, RefCell};
use core::ffi::{CStr, c_char, c_void};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{CString, OsStr};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::LazyLock;

fn at(e: &[u8], i: usize) -> u8 {
    e.get(i).copied().unwrap_or(0)
}

fn skip_quals(mut e: &[u8]) -> &[u8] {
    while !e.is_empty() && b"rnNoORVA+".contains(&e[0]) {
        e = &e[1..];
    }
    e
}

fn skip_digits(mut e: &[u8]) -> &[u8] {
    while !e.is_empty() && (e[0] == b'-' || e[0].is_ascii_digit()) {
        e = &e[1..];
    }
    e
}

/// Appends `c`, `None` when the notation would pass `n` bytes.
fn put(out: &mut Vec<u8>, n: usize, c: u8) -> Option<()> {
    if out.len() + 1 >= n {
        return None;
    }
    out.push(c);
    Some(())
}

/// One type: the rest of the encoding, `None` on something m32 cannot carry.
fn one<'a>(e: &'a [u8], out: &mut Vec<u8>, n: usize, in_struct: bool) -> Option<&'a [u8]> {
    let mut e = skip_quals(e);
    let c = at(e, 0);
    e = e.get(1..).unwrap_or(&[]);
    match c {
        b'c' => put(out, n, b'b')?,
        b'C' => put(out, n, b'B')?,
        b's' => put(out, n, b'h')?,
        b'S' => put(out, n, b'H')?,
        b'i' | b'l' => put(out, n, b'i')?,
        b'I' | b'L' => put(out, n, b'u')?,
        b'q' => put(out, n, b'l')?,
        b'Q' => put(out, n, b'L')?,
        b'f' | b'd' | b'B' | b'v' | b'#' | b':' => put(out, n, c)?,
        b'*' => put(out, n, b's')?,
        b'?' => put(out, n, b'p')?,
        b'@' => {
            if at(e, 0) == b'?' {
                // a block, possibly with its signature in <...>
                e = &e[1..];
                if at(e, 0) == b'<' {
                    let mut d = 1;
                    e = &e[1..];
                    while !e.is_empty() && d != 0 {
                        d += match e[0] {
                            b'<' => 1,
                            b'>' => -1,
                            _ => 0,
                        };
                        e = &e[1..];
                    }
                }
                put(out, n, b'k')?;
            } else {
                if at(e, 0) == b'"' {
                    e = &e[1..];
                    while !e.is_empty() && e[0] != b'"' {
                        e = &e[1..];
                    }
                }
                if at(e, 0) == b'"' {
                    e = &e[1..];
                }
                put(out, n, b'@')?;
            }
        }
        b'^' => {
            // a pointer: skip what it points at
            if at(e, 0) == b'?' {
                e = &e[1..];
            } else if matches!(at(e, 0), b'{' | b'(' | b'[') {
                let open = e[0];
                let close = match open {
                    b'{' => b'}',
                    b'(' => b')',
                    _ => b']',
                };
                let mut d = 0;
                loop {
                    d += if at(e, 0) == open {
                        1
                    } else if at(e, 0) == close {
                        -1
                    } else {
                        0
                    };
                    e = e.get(1..).unwrap_or(&[]);
                    if e.is_empty() || d == 0 {
                        break;
                    }
                }
            } else {
                e = one(e, &mut Vec::new(), 512, false)?;
            }
            put(out, n, b'p')?;
        }
        b'[' => {
            // arrays: by value only inside a structure, as that many members
            let digits = e.iter().take_while(|c| c.is_ascii_digit()).count();
            let count: u64 = core::str::from_utf8(&e[..digits])
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            e = &e[digits..];
            if !in_struct || count > 16 {
                return None;
            }
            let elem = e;
            for _ in 0..count {
                e = one(elem, out, n, true)?;
            }
            if at(e, 0) != b']' {
                return None;
            }
            e = &e[1..];
        }
        b'{' => {
            while !e.is_empty() && e[0] != b'=' && e[0] != b'}' {
                e = &e[1..];
            }
            if at(e, 0) != b'=' {
                return None; // an opaque structure by value
            }
            e = &e[1..];
            put(out, n, b'{')?;
            while !e.is_empty() && e[0] != b'}' {
                if e[0] == b'"' {
                    // member names
                    e = &e[1..];
                    while !e.is_empty() && e[0] != b'"' {
                        e = &e[1..];
                    }
                    e = e.get(1..).unwrap_or(&[]);
                    continue;
                }
                e = one(e, out, n, true)?;
            }
            if at(e, 0) != b'}' {
                return None;
            }
            e = &e[1..];
            put(out, n, b'}')?;
        }
        _ => return None, // unions, bitfields, long double, vectors
    }
    Some(skip_digits(e))
}

/// Port of C `m32_encoding_notation` (src/m32_objc_types.c:132): an encoding in m32's notation, in under `n` bytes.
/// The letters carry the size difference: 'l' 32-bit, 'q' 64-bit, '@' a pointer each side.
pub fn encoding_notation(enc: &[u8], n: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = one(enc, &mut out, n, false)?;
    if out.len() + 2 >= n {
        return None;
    }
    out.push(b'(');
    while !e.is_empty() {
        e = one(e, &mut out, n, false)?;
        if out.len() + 2 >= n {
            return None;
        }
    }
    out.push(b')');
    Some(out)
}

/// Whether the encoding, qualifiers and all, is a plain id * ("^@", "o^@"; not a const one, not a block's).
fn plain_id_ptr(mut e: &[u8]) -> bool {
    while !e.is_empty() && b"rnNoORVA+".contains(&e[0]) {
        if e[0] == b'r' {
            return false;
        }
        e = &e[1..];
    }
    at(e, 0) == b'^' && at(e, 1) == b'@' && at(e, 2) != b'?'
}

/// A pointer to one structure with members ("^{_NSRange=II}"): its notation ("{uu}"), 'r' when it is const (only read),
/// 'R' when the callee may write it, `None` for anything else.
fn struct_ptr(mut e: &[u8], n: usize) -> Option<(u8, Vec<u8>)> {
    let mut cls = b'R';
    while !e.is_empty() && b"rnNoORVA+".contains(&e[0]) {
        if e[0] == b'r' {
            cls = b'r';
        }
        e = &e[1..];
    }
    let mut out = Vec::new();
    if at(e, 0) != b'^' || at(e, 1) != b'{' || one(&e[1..], &mut out, n, false).is_none() {
        return None;
    }
    if out.len() < 3 || out.len() + 1 >= n {
        return None;
    }
    // a notation's structure holds at most M32_MAX_MEMBERS: a larger one stays a pointer
    let members = out.iter().filter(|&&c| c != b'{' && c != b'}').count();
    (members <= M32_MAX_MEMBERS as usize).then_some((cls, out))
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Port of C `m32_notation_pointers` (src/m32_objc_types.c:173): the guest's and host's notations of a method whose
/// selector's parts name the pointers it takes (an NSError **, an NSRange *), `None` where they do not pair up.
pub fn notation_pointers(
    sel: &[u8],
    genc: &[u8],
    henc: &[u8],
    gsize: usize,
    hsize: usize,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let (mut go, mut ho) = (Vec::new(), Vec::new());
    let (mut ge, mut he) = (genc, henc);
    let mut part = -3; // the return value, self and _cmd come before the selector's parts
    while !ge.is_empty() && !he.is_empty() {
        let (mut gt, mut ht) = (Vec::new(), Vec::new());
        let gnext = one(ge, &mut gt, 510, false)?;
        let hnext = one(he, &mut ht, 510, false)?;
        if part >= 0 && gt == b"p" && ht == b"p" {
            let mut s = Some(sel);
            for _ in 0..part {
                s = s.and_then(|s| s.iter().position(|&c| c == b':').map(|i| &s[i + 1..]));
            }
            let name = s
                .and_then(|s| s.iter().position(|&c| c == b':').map(|i| &s[..i.min(255)]))
                .unwrap_or(&[]);
            let (g, h) = (struct_ptr(ge, 400), struct_ptr(he, 400));
            let plural = [&b"bjects"[..], b"eys", b"oints", b"ects"]
                .iter()
                .any(|w| contains(name, w));
            if name.is_empty() || plural {
                // an array of them: their count is another argument
            } else if plain_id_ptr(ge) && plain_id_ptr(he) {
                // validateValue: reads it
                gt = vec![if contains(name, b"alidateValue") { b'O' } else { b'E' }];
            } else if let (Some((gc, gs)), Some((_, hs))) = (g, h) {
                gt = [&[gc][..], &gs].concat();
                ht = [&[gc][..], &hs].concat();
            }
        }
        if go.len() + gt.len() + 2 >= 1024 || ho.len() + ht.len() + 2 >= 1024 {
            return None;
        }
        go.extend_from_slice(&gt);
        ho.extend_from_slice(&ht);
        if part == -3 {
            go.push(b'(');
            ho.push(b'(');
        }
        ge = gnext;
        he = hnext;
        part += 1;
    }
    if !ge.is_empty() || !he.is_empty() || go.len() + 2 > gsize || ho.len() + 2 > hsize {
        return None;
    }
    go.push(b')');
    ho.push(b')');
    Some((go, ho))
}

// ---- the i386 method database ----

struct Rec {
    enc: CString,
    variadic: bool,
}

/// "Class -sel" to its encoding, read from runtime/apis32's .objc32 files on the first lookup.
static G_RECS: LazyLock<HashMap<Vec<u8>, Rec>> = LazyLock::new(load);

fn load() -> HashMap<Vec<u8>, Rec> {
    let var = |name| getenv(name).map(CStr::to_bytes).filter(|v| !v.is_empty());
    let root: Vec<u8> = if let Some(env) = var(c"OCERZ_APIDB32") {
        [env, b"/macos"].concat()
    } else if let Some(apidb) = var(c"OCERZ_APIDB") {
        [apidb, b"32/macos"].concat()
    } else {
        let exe = std::env::current_exe().and_then(std::fs::canonicalize);
        exe.ok()
            .and_then(|p| {
                p.parent()
                    .map(|d| d.join("runtime/apis32/macos").into_os_string().into_vec())
            })
            .unwrap_or_default()
    };
    let root = PathBuf::from(OsStr::from_bytes(&root));
    let best = std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .filter(|n| !n.as_bytes().starts_with(b".") && n.len() < 64)
        .max_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let mut recs = HashMap::new();
    let Some(best) = best else { return recs };
    for entry in std::fs::read_dir(root.join(best))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
    {
        if !entry.file_name().as_bytes().ends_with(b".objc32") {
            continue;
        }
        let text = std::fs::read(entry.path()).unwrap_or_default();
        for line in text.split(|&c| c == b'\n') {
            // m <class> <selector> <encoding> [variadic]
            let mut w = line.split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty());
            if w.next() != Some(b"m") {
                continue;
            }
            let (Some(cls), Some(sel), Some(enc)) = (w.next(), w.next(), w.next()) else {
                continue;
            };
            let variadic = w.next() == Some(b"variadic");
            let Ok(enc) = CString::new(enc) else { continue };
            recs.entry([cls, b" ", sel].concat()).or_insert(Rec { enc, variadic });
        }
    }
    recs
}

thread_local! {
    static T_VARIADIC: Cell<bool> = const { Cell::new(false) };
}

fn find(cls: &[u8], kind: u8, sel: &[u8]) -> Option<&'static CStr> {
    let r = G_RECS.get(&[cls, b" ", &[kind], sel].concat())?;
    T_VARIADIC.set(r.variadic);
    Some(&r.enc)
}

/// Port of C `m32_objc_last_variadic` (src/m32_objc_types.c:321): whether the last [`guest_encoding`] hit is a variadic
/// method.
pub fn last_variadic() -> bool {
    T_VARIADIC.get()
}

/// Where today's SDK headers describe i386 differently from the i386 frameworks games linked against: the event masks of
/// nextEventMatchingMask: and discardEventsMatchingMask: became unsigned long long (NSEventMask) in the 10.12 SDK, while
/// i386 AppKit kept reading a 32-bit NSUInteger (10.9 games push 4 bytes).  The first 'Q' of these selectors is 'I' on
/// i386.  The event monitors (add{Local,Global}MonitorForEventsMatchingMask:handler:) took an NSEventMask from the start
/// (10.6): Batman, built with the 10.9 SDK, pushes 8 bytes, and reading 4 handed AppKit the mask's zero high word as the
/// handler - a NULL block every key event then called (the 0x10 crash).
fn drift(sel: &[u8], enc: Option<&'static CStr>) -> Option<Cow<'static, CStr>> {
    let enc = enc?;
    if !contains(sel, b"MonitorForEventsMatchingMask:")
        && [&b"EventMatchingMask:"[..], b"EventsMatchingMask:"]
            .iter()
            .any(|m| contains(sel, m))
    {
        let mut b = enc.to_bytes().to_vec();
        if let Some(q) = b.iter().position(|&c| c == b'Q') {
            b[q] = b'I';
            return Some(Cow::Owned(CString::new(b).unwrap_or_default()));
        }
    }
    Some(Cow::Borrowed(enc))
}

// The answer for a class and a selector does not change once the headers are loaded, and sends ask it again and again: a
// method the class's own records have took about 200 ns, one only a protocol declares (or none, as for -self) about
// 5.6 us, a name formatted and looked up for every protocol of every class up the chain.  Each thread keeps its last
// answers, misses too, by class, selector and kind (ponytail: a protocol added to a class after it was asked about is
// not seen; m32 adds a paired class's protocols before its first send).  OCERZ_NO_M32_ENCODING_CACHE=1 looks every send
// up.

#[derive(Clone, Copy)]
struct EncHit {
    cls: usize,
    sel: *const c_char,
    enc: Option<&'static CStr>,
    is_class: bool,
    variadic: bool,
}

const ENC_CACHE: usize = 256;

thread_local! {
    static T_ENC: RefCell<[EncHit; ENC_CACHE]> = const {
        RefCell::new([EncHit { cls: 0, sel: core::ptr::null(), enc: None, is_class: false, variadic: false }; ENC_CACHE])
    };
}

/// Port of C `m32_objc_guest_encoding` (src/m32_objc_types.c:352): the i386 encoding of a host class's method.
///
/// # Safety
///
/// `host_cls` null or a class, `sel` a selector's name (kept by the runtime for good).
pub unsafe fn guest_encoding(host_cls: *mut c_void, sel: *const c_char, is_class: bool) -> Option<Cow<'static, CStr>> {
    // SAFETY: per the contract.
    let name = unsafe { cstr_bytes(sel) };
    // SAFETY: per the contract.
    let walk = || unsafe { walk_classes(host_cls, name, is_class) };
    if crate::cached!(bool, getenv(c"OCERZ_NO_M32_ENCODING_CACHE").is_some()) || host_cls.is_null() || sel.is_null() {
        return drift(name, walk());
    }
    let slot = ((host_cls as usize >> 4) ^ (sel as usize >> 2) ^ usize::from(is_class)) & (ENC_CACHE - 1);
    let hit = T_ENC.with_borrow(|t| t[slot]);
    // SAFETY: a cached selector name is one of these.
    if hit.cls == host_cls as usize
        && hit.is_class == is_class
        // SAFETY: a cached selector is one the runtime keeps.
        && (hit.sel == sel || unsafe { cstr_bytes(hit.sel) } == name)
    {
        T_VARIADIC.set(hit.variadic);
        return drift(name, hit.enc);
    }
    let enc = walk();
    let hit = EncHit {
        cls: host_cls as usize,
        sel,
        enc,
        is_class,
        variadic: T_VARIADIC.get(),
    };
    T_ENC.with_borrow_mut(|t| t[slot] = hit);
    drift(name, enc)
}

/// The class, its superclasses, then their protocols.
///
/// # Safety
///
/// `host_cls` null or a class.
unsafe fn walk_classes(host_cls: *mut c_void, sel: &[u8], is_class: bool) -> Option<&'static CStr> {
    T_VARIADIC.set(false);
    let kind = if is_class { b'+' } else { b'-' };
    // SAFETY: classes and protocols of the runtime's.
    unsafe {
        let mut c = host_cls;
        while !c.is_null() {
            if let Some(e) = find(cstr_bytes(class_getName(c)), kind, sel) {
                return Some(e);
            }
            c = class_getSuperclass(c);
        }
        let mut c = host_cls;
        while !c.is_null() {
            let mut n = 0;
            let ps = class_copyProtocolList(c, &mut n);
            let mut found = None;
            for i in 0..n as usize {
                let pname = [b"@", cstr_bytes(protocol_getName(*ps.add(i)))].concat();
                found = find(&pname, kind, sel);
                if found.is_some() {
                    break;
                }
            }
            libc::free(ps.cast());
            if found.is_some() {
                return found;
            }
            c = class_getSuperclass(c);
        }
    }
    None
}
