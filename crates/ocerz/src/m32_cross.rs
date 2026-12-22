//! m32's generic crossing from an i386 cdecl call to an arm64 AAPCS64 one (include/ocerz/m32.h).
//!
//! A function's two notations (runtime/apis32) are parsed once: the guest one with i386 sizes (4-byte long and
//! pointer, 8-byte members aligned to 4 in structures), the host one with arm64 sizes.  Arguments are read from the
//! guest stack in order, converted class by class and placed the way Apple's arm64 ABI places them: integers in
//! x0-x7, floating point in v0-v7, a homogeneous float/double aggregate of up to four members in consecutive v
//! registers, another structure of at most 16 bytes in one or two x registers, a larger one by reference, and
//! anything that no longer fits on the stack at its natural alignment, packed.  The result comes back in EAX,
//! EDX:EAX, ST0, or through the hidden structure pointer, which the i386 callee pops.
//!
//! Guest-only classes: s is a C string (a host result outside the window is copied into it), P one pointer written
//! through a pointer, W/V one signed/unsigned long written through a pointer, O one object (an id) read and written
//! through a pointer and E one the callee only writes there, G an AppKit tag (a number standing for the host's), Q a
//! pointer to data whose layouts differ (only a handle may pass; guest memory there needs a special).

use crate::abi::{abi_dtime_to_guest, abi_dtime_to_host};
use crate::bridge::BridgeFrame;
use crate::cpu::{Cpu, RAX, RBP, RDX, RSP};
use crate::diag;
use crate::interp::STEP_OK;
use crate::m32::{
    M32_GL_ARRAY, M32_GL_BIND, M32_GL_BIND_VAO, M32_GL_ELEMENT, M32_HANDLE_LO, M32Export, m32_h, m32_rd, m32_ret,
    m32_ret_st0, m32_wr,
};
use crate::m32_bridge::m32_log_once;
use crate::m32_sig::{M32_MAX_MEMBERS, M32Sig, M32Type};
use crate::types::diag_write;
use crate::util::{cs, cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{cached, env_set};
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::*};
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

const MEMBERS: usize = M32_MAX_MEMBERS as usize;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether OCERZ_M32LOG names `part`.
fn m32log(part: &str) -> bool {
    getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(part.len()).any(|w| w == part.as_bytes()))
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

// ---- notations ----

fn scalar_size(c: u8, guest: bool) -> Option<u32> {
    Some(match c {
        b'v' => 0,
        b'b' | b'B' => 1,
        b'h' | b'H' => 2,
        b'i' | b'u' | b'f' => 4,
        b'l' | b'L' | b'T' | b'd' => 8,
        b'p' | b's' | b'P' | b'Q' | b'W' | b'V' | b'S' | b'O' | b'E' | b'G' | b'c' | b'k' | b'@' | b'#' | b':' => {
            if guest {
                4
            } else {
                8
            }
        }
        _ => return None,
    })
}

fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// Where a structure is being laid out.
struct Layout {
    off: u32,
    align: u32,
}

impl Layout {
    fn new() -> Layout {
        Layout { off: 0, align: 1 }
    }

    fn size(&self) -> u32 {
        self.off.wrapping_add(self.align - 1) & !(self.align - 1)
    }
}

fn add_member(t: &mut M32Type, cls: u8, size: u32, off: u32) -> Option<()> {
    let n = usize::from(t.n);
    if n >= MEMBERS {
        return None;
    }
    t.mcls[n] = cls as c_char;
    t.msize[n] = size as u8;
    t.moff[n] = off as u16;
    t.n += 1;
    Some(())
}

/// Flatten one structure's members into `t`, laying them out for the guest or the host.  A digit first is the most any
/// member is aligned to: "{2up}" is a structure declared under #pragma pack(2), as Carbon's AEDesc is, whose arm64
/// pointer sits at offset 4 (tools/sdkgen).
fn parse_members<'a>(mut s: &'a [u8], guest: bool, t: &mut M32Type, l: &mut Layout) -> Option<&'a [u8]> {
    let mut cap = 0;
    if (b'1'..=b'8').contains(&at(s, 0)) {
        cap = u32::from(s[0] - b'0');
        s = &s[1..];
    }
    while !matches!(at(s, 0), 0 | b'}') {
        if s[0] == b'{' {
            let mut sub = M32Type::default();
            let mut inner = Layout::new();
            let e = parse_members(&s[1..], guest, &mut sub, &mut inner)?;
            if at(e, 0) != b'}' {
                return None;
            }
            let place = if cap != 0 && inner.align > cap {
                cap
            } else {
                inner.align
            };
            l.off = (l.off + place - 1) & !(place - 1);
            for i in 0..usize::from(sub.n) {
                add_member(
                    t,
                    sub.mcls[i] as u8,
                    sub.msize[i].into(),
                    l.off + u32::from(sub.moff[i]),
                )?;
            }
            l.off += inner.size();
            l.align = l.align.max(place);
            s = &e[1..];
            continue;
        }
        let mut c = s[0];
        if c == b'c' || c == b'k' {
            // a function pointer or block inside a structure: a pointer
            let mut tmp = M32Type::default();
            s = parse_type(s, guest, &mut tmp)?;
            c = b'p';
        } else {
            s = &s[1..];
        }
        let size = scalar_size(c, guest).filter(|&n| n > 0)?;
        let mut a = if guest && size == 8 { 4 } else { size };
        if cap != 0 {
            a = a.min(cap);
        }
        l.off = (l.off + a - 1) & !(a - 1);
        add_member(t, c, size, l.off)?;
        l.off += size;
        l.align = l.align.max(a);
    }
    Some(s)
}

fn parse_type<'a>(s: &'a [u8], guest: bool, t: &mut M32Type) -> Option<&'a [u8]> {
    *t = M32Type::default();
    let c = at(s, 0);
    let pointer = if guest { 4 } else { 8 };
    if c == b'{' {
        let mut l = Layout::new();
        let e = parse_members(&s[1..], guest, t, &mut l)?;
        if at(e, 0) != b'}' {
            return None;
        }
        t.cls = b'{' as c_char;
        t.align = l.align as u8;
        t.size = l.size() as u8;
        return Some(&e[1..]);
    }
    if (c == b'R' || c == b'r') && at(s, 1) == b'{' {
        // a pointer to a structure whose layouts differ
        let mut l = Layout::new();
        let e = parse_members(&s[2..], guest, t, &mut l)?;
        if at(e, 0) != b'}' {
            return None;
        }
        t.cls = c as c_char;
        t.ssize = l.size() as u16;
        t.size = pointer;
        t.align = pointer;
        return Some(&e[1..]);
    }
    if (c == b'c' || c == b'k') && at(s, 1) == b'{' {
        let mut depth = 0;
        let mut p = 1;
        loop {
            match at(s, p) {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            p += 1;
            if at(s, p) == 0 || depth == 0 {
                break;
            }
        }
        if depth != 0 {
            return None;
        }
        t.cls = c as c_char;
        t.cb = CString::new(&s[2..p - 1]).ok()?.into_raw();
        t.size = pointer;
        t.align = pointer;
        return Some(&s[p..]);
    }
    let size = scalar_size(c, guest)?;
    t.cls = c as c_char;
    t.size = size as u8;
    t.align = if guest && size == 8 { 4 } else { size as u8 };
    Some(&s[1..])
}

fn sig_parse(notation: &[u8], guest: bool) -> Option<Box<M32Sig>> {
    // SAFETY: a signature is integers and null pointers.
    let mut g: Box<M32Sig> = Box::new(unsafe { core::mem::zeroed() });
    let s = parse_type(notation, guest, &mut g.ret)?;
    if at(s, 0) != b'(' {
        return None;
    }
    let mut s = &s[1..];
    while !matches!(at(s, 0), 0 | b')') {
        if g.nargs >= 16 {
            return None;
        }
        let i = g.nargs as usize;
        g.nargs += 1;
        s = parse_type(s, guest, &mut g.arg[i])?;
    }
    (at(s, 0) == b')').then_some(g)
}

/// Port of C `m32_sig_parse` (src/m32_cross.c:128): `guest` gives i386 sizes and layout.  Null when it does not parse.
///
/// # Safety
///
/// `notation` a C string.
pub unsafe fn m32_sig_parse(notation: *const c_char, guest: i32) -> *mut M32Sig {
    // SAFETY: per the contract.
    sig_parse(unsafe { cstr_bytes(notation) }, guest != 0).map_or(core::ptr::null_mut(), Box::into_raw)
}

// ---- host placement ----

#[repr(C, align(16))]
struct Scratch([u8; 1024]);

struct HostCall {
    x: [u64; 8],
    v: [u64; 8],
    stack: [u64; 64],
    sp: u32,
    nx: usize,
    nv: usize,
    /// Structures passed by reference, P/W/V cells.
    scratch: Scratch,
    scratch_used: usize,
}

impl HostCall {
    fn new() -> HostCall {
        HostCall {
            x: [0; 8],
            v: [0; 8],
            stack: [0; 64],
            sp: 0,
            nx: 0,
            nv: 0,
            scratch: Scratch([0; 1024]),
            scratch_used: 0,
        }
    }

    fn put_stack(&mut self, p: &[u8], align: u32) {
        let align = align.max(1);
        self.sp = (self.sp + align - 1) & !(align - 1);
        let at = self.sp as usize;
        if at + p.len() <= core::mem::size_of_val(&self.stack) {
            // SAFETY: the range was checked.
            unsafe {
                core::ptr::copy_nonoverlapping(p.as_ptr(), self.stack.as_mut_ptr().cast::<u8>().add(at), p.len())
            };
        }
        self.sp += p.len() as u32;
    }

    fn put_int(&mut self, v: u64, size: u8) {
        if self.nx < 8 {
            self.x[self.nx] = v;
            self.nx += 1;
        } else {
            let n = usize::from(size).min(8);
            self.put_stack(&v.to_le_bytes()[..n], size.into()); // little-endian: the low bytes come first
        }
    }

    fn put_fp(&mut self, bits: u64, size: u8) {
        if self.nv < 8 {
            self.v[self.nv] = bits;
            self.nv += 1;
        } else {
            let n = usize::from(size).min(8);
            self.put_stack(&bits.to_le_bytes()[..n], size.into());
        }
    }

    /// Zeroed space of the call's own, `None` when it is used up.
    fn scratch(&mut self, size: u32) -> Option<*mut u8> {
        let at = (self.scratch_used + 15) & !15;
        if at + size as usize > self.scratch.0.len() {
            return None;
        }
        self.scratch_used = at + size as usize;
        self.scratch.0[at..self.scratch_used].fill(0);
        // SAFETY: within the array.
        Some(unsafe { self.scratch.0.as_mut_ptr().add(at) })
    }

    fn put_struct(&mut self, buf: &[u8; 256], t: &M32Type) {
        let size = usize::from(t.size);
        if hfa(t) {
            if self.nv + usize::from(t.n) <= 8 {
                for i in 0..usize::from(t.n) {
                    self.v[self.nv] = get(buf, t.moff[i], t.msize[i]);
                    self.nv += 1;
                }
            } else {
                self.nv = 8;
                self.put_stack(&buf[..size], t.align.into());
            }
            return;
        }
        if size <= 16 {
            let words = size.div_ceil(8);
            let w = [get(buf, 0, t.size.min(8)), get(buf, 8, t.size.saturating_sub(8))];
            if self.nx + words <= 8 {
                for &word in &w[..words] {
                    self.x[self.nx] = word;
                    self.nx += 1;
                }
            } else {
                self.nx = 8;
                let mut bytes = [0u8; 16];
                bytes[..8].copy_from_slice(&w[0].to_le_bytes());
                bytes[8..].copy_from_slice(&w[1].to_le_bytes());
                self.put_stack(&bytes[..words * 8], if t.align > 8 { t.align.into() } else { 8 });
            }
            return;
        }
        let copy = self.scratch(t.size.into());
        if let Some(copy) = copy {
            // SAFETY: the scratch block holds the structure.
            unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr(), copy, size) };
        }
        self.put_int(copy.map_or(0, |p| p as u64), 8);
    }
}

fn get(buf: &[u8], off: u16, size: u8) -> u64 {
    let mut b = [0; 8];
    let n = usize::from(size).min(8);
    let off = usize::from(off);
    b[..n].copy_from_slice(&buf[off..off + n]);
    u64::from_le_bytes(b)
}

fn put(buf: &mut [u8], off: u16, size: u8, v: u64) {
    let n = usize::from(size).min(8);
    let off = usize::from(off);
    buf[off..off + n].copy_from_slice(&v.to_le_bytes()[..n]);
}

fn hfa(t: &M32Type) -> bool {
    let n = usize::from(t.n);
    t.cls as u8 == b'{'
        && (1..=4).contains(&n)
        && matches!(t.mcls[0] as u8, b'f' | b'd')
        && t.mcls[1..n].iter().all(|&c| c == t.mcls[0])
}

/// Port of C `m32_is_hfa` (src/m32_cross.c:189).
///
/// # Safety
///
/// `t` readable.
pub unsafe fn m32_is_hfa(t: *const M32Type) -> i32 {
    // SAFETY: per the contract.
    i32::from(hfa(unsafe { &*t }))
}

/// i386 Darwin returns structures of 1, 2, 4 and 8 bytes in registers, one whose only member is a float or a double in
/// ST0, and every other one through the hidden pointer.
fn in_regs(t: &M32Type) -> bool {
    matches!(t.size, 1 | 2 | 4 | 8)
}

/// Port of C `m32_struct_in_regs` (src/m32_cross.c:326).
///
/// # Safety
///
/// `t` readable.
pub unsafe fn m32_struct_in_regs(t: *const M32Type) -> i32 {
    // SAFETY: per the contract.
    i32::from(in_regs(unsafe { &*t }))
}

// ---- conversions ----

fn fbits(v: u32) -> f64 {
    f32::from_bits(v).into()
}

fn dbits(v: u64) -> f64 {
    f64::from_bits(v)
}

/* AppKit's tags (NSTrackingRectTag, NSToolTipTag) are 64-bit values, and a 32-bit program keeps them in an NSInteger:
Adium's contact list removed a truncated one and AppKit raised "an invalid NSTrackingRectTag ... Truncated the
NSTrackingRectTag to 32bit".  The guest gets a small number for each (class G), and the host its own tag back. */
/// Guest number n is `[n - 1]`; 0 is a free slot.
static G_TAGS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Port of C `m32_tag_guest` (src/m32_cross.c:347).
pub fn m32_tag_guest(host: u64) -> u32 {
    if host == 0 {
        return 0;
    }
    let mut tags = lock(&G_TAGS);
    if let Some(i) = tags.iter().position(|&t| t == host) {
        return i as u32 + 1;
    }
    if let Some(i) = tags.iter().position(|&t| t == 0) {
        tags[i] = host;
        return i as u32 + 1;
    }
    tags.push(host);
    tags.len() as u32
}

/// Port of C `m32_tag_host` (src/m32_cross.c:378).
pub fn m32_tag_host(guest: u32) -> u64 {
    let tags = lock(&G_TAGS);
    if guest != 0 && guest as usize <= tags.len() {
        tags[guest as usize - 1]
    } else {
        guest.into()
    }
}

/// Port of C `m32_tag_free` (src/m32_cross.c:386): after the tag is removed.
pub fn m32_tag_free(guest: u32) {
    let mut tags = lock(&G_TAGS);
    if guest != 0 && guest as usize <= tags.len() {
        tags[guest as usize - 1] = 0;
    }
}

/// Port of C `m32_scalar_in` (src/m32_cross.c:395): one scalar value from guest class `g` to host class `h`.
///
/// # Safety
///
/// `fn_` null or a C string.
pub unsafe fn m32_scalar_in(g: c_char, h: c_char, raw: u64, fn_: *const c_char, argno: i32) -> u64 {
    let (g, h) = (g as u8, h as u8);
    let word = raw as u32;
    // SAFETY: the guest's values, by their classes.
    unsafe {
        match g {
            b'b' => raw as i8 as i64 as u64,
            b'B' => u64::from(raw as u8),
            b'h' => raw as i16 as i64 as u64,
            b'H' => u64::from(raw as u16),
            b'i' => raw as i32 as i64 as u64,
            b'u' => {
                // NSNotFound in a message: the host's is INT64_MAX
                if h == b'L' && word == 0x7fff_ffff && !fn_.is_null() && *fn_ as u8 != b'_' {
                    i64::MAX as u64
                } else {
                    word.into()
                }
            }
            b'f' => {
                if h == b'd' {
                    fbits(word).to_bits()
                } else {
                    word.into()
                }
            }
            b'd' => {
                if h == b'f' {
                    (dbits(raw) as f32).to_bits().into()
                } else {
                    raw
                }
            }
            b'T' => abi_dtime_to_host(raw),
            b'G' => m32_tag_host(word),
            b'p' | b's' | b'c' => crate::m32_handle::m32_host(word) as u64,
            b'@' => crate::m32_objc::m32_objc_to_host(word) as u64,
            b'#' => crate::m32_objc::m32_class_host(word) as u64,
            b':' => crate::m32_objc::m32_sel_host(word) as u64,
            b'k' => crate::m32_blocks::m32_block_to_host(word, core::ptr::null(), core::ptr::null()) as u64,
            b'Q' => {
                // guest memory, not a handle or alias
                if raw != 0 && crate::m32_handle::m32_host(word) == m32_h(word) {
                    let what = format!(
                        "argument {argno} points at guest data whose 32/64-bit layouts differ (needs a special):"
                    );
                    m32_log_once(CString::new(what).unwrap_or_default().as_ptr(), fn_);
                }
                crate::m32_handle::m32_host(word) as u64
            }
            _ => raw,
        }
    }
}

/// Port of C `m32_scalar_out` (src/m32_cross.c:441): one scalar value from host class `h` back to guest class `g`, as
/// the bits the guest stores.
pub fn m32_scalar_out(g: c_char, h: c_char, raw: u64) -> u64 {
    let (g, h) = (g as u8, h as u8);
    // SAFETY: the host's values, by their classes.
    unsafe {
        match g {
            // NSNotFound and NSIntegerMax are INT64_MAX here and INT32_MAX there; truncated, they read -1
            b'i' | b'u' => {
                if matches!(h, b'l' | b'L') && raw == i64::MAX as u64 {
                    0x7fff_ffff
                } else if h == b'l' && raw == i64::MIN as u64 {
                    0x8000_0000 // NSIntegerMin
                } else {
                    raw
                }
            }
            b'f' => {
                if h == b'd' {
                    (dbits(raw) as f32).to_bits().into()
                } else {
                    u64::from(raw as u32)
                }
            }
            b'd' => {
                if h == b'f' {
                    fbits(raw as u32).to_bits()
                } else {
                    raw
                }
            }
            b'T' => abi_dtime_to_guest(raw),
            b'G' => m32_tag_guest(raw).into(),
            b'p' | b'Q' | b'c' => crate::m32_handle::m32_handle(raw as *mut c_void).into(),
            b'@' => crate::m32_objc::m32_objc_to_guest(raw as *mut c_void).into(),
            b'#' => crate::m32_objc::m32_class_guest(raw as *mut c_void).into(),
            b':' => crate::m32_objc::m32_sel_guest(raw as *mut c_void).into(),
            b'k' => crate::m32_blocks::m32_block_to_guest(raw as *mut c_void).into(),
            b's' => crate::m32_handle::m32_cstring(raw as *const c_char).into(),
            _ => raw,
        }
    }
}

fn members(a: &M32Type, b: &M32Type) -> usize {
    usize::from(a.n.min(b.n))
}

/// # Safety
///
/// As [`m32_scalar_in`].
unsafe fn struct_in(g: &M32Type, h: &M32Type, gbuf: &[u8], hbuf: &mut [u8; 256], f: *const c_char, argno: i32) {
    for i in 0..members(g, h) {
        let raw = get(gbuf, g.moff[i], g.msize[i]);
        // SAFETY: per the contract.
        let v = unsafe { m32_scalar_in(g.mcls[i], h.mcls[i], raw, f, argno) };
        put(hbuf, h.moff[i], h.msize[i], v);
    }
}

fn struct_out(g: &M32Type, h: &M32Type, hbuf: &[u8], gbuf: &mut [u8]) {
    for i in 0..members(g, h) {
        let v = m32_scalar_out(g.mcls[i], h.mcls[i], get(hbuf, h.moff[i], h.msize[i]));
        put(gbuf, g.moff[i], g.msize[i], v);
    }
}

/// The bytes a structure's members reach.
fn extent(t: &M32Type) -> usize {
    (0..usize::from(t.n))
        .map(|i| usize::from(t.moff[i]) + usize::from(t.msize[i]))
        .max()
        .unwrap_or(0)
}

/// # Safety
///
/// Guest memory at `g` holding `n` bytes.
unsafe fn guest_bytes<'a>(g: u32, n: usize) -> &'a mut [u8] {
    // SAFETY: per the contract.
    unsafe { core::slice::from_raw_parts_mut(m32_h(g).cast(), n) }
}

/// An out object's cell until the callee stores one: odd, so no object.
const UNWRITTEN: u64 = 0x57_5249_5445;

/* Structures the notation cannot describe.  HIToolbox's theme structures are packed to 2, and some hold a union, so
sdkgen gave the arguments that point at them Q and they crossed as the guest's bytes.  Most are laid out alike on
both (a button's draw info is 30 bytes on each, measured with clang -arch i386 and -arch arm64); these are not, as
their CGFloats, longs and CF references widen.  Each is a run of steps: b copies bytes, F widens floats to doubles,
L words to longs, P handles to host pointers.  Firefox 3.6 draws its scroll bars with HIThemeDrawTrack, whose
HIThemeTrackDrawInfo has its HIRect after six bytes: crossed, HIToolbox read its floats as doubles and everything
after them 16 bytes off.  An output structure (out) is copied back.  OCERZ_NO_M32_PACKED=1 crosses them as before. */
struct Packed {
    steps: &'static [u8],
    hsize: u16,
}

const K_TRACK: Packed = Packed {
    steps: b"b6F4b26",
    hsize: 64,
}; // HIThemeTrackDrawInfo
const K_MENU: Packed = Packed {
    steps: b"b6L1F1b4F2",
    hsize: 42,
}; // HIThemeMenuDrawInfo
const K_TEXT: Packed = Packed {
    steps: b"b32P1",
    hsize: 40,
}; // HIThemeTextInfo: truncationHappened comes back
const K_WINDOW: Packed = Packed {
    steps: b"b14F2",
    hsize: 30,
}; // HIThemeWindowDrawInfo
const K_SBTRACK: Packed = Packed {
    steps: b"b6F1",
    hsize: 14,
}; // HIScrollBarTrackInfo
const K_TITLE: Packed = Packed {
    steps: b"b10F1",
    hsize: 18,
}; // HIThemeMenuTitleDrawInfo

/// (export, argument, copied back, layout)
static PACKED: [(&str, i32, bool, &Packed); 22] = [
    ("_HIThemeDrawTrack", 0, false, &K_TRACK),
    ("_HIThemeDrawTrackTickMarks", 0, false, &K_TRACK),
    ("_HIThemeGetScrollBarTrackRect", 1, false, &K_TRACK),
    ("_HIThemeGetTrackBounds", 0, false, &K_TRACK),
    ("_HIThemeGetTrackDragRect", 0, false, &K_TRACK),
    ("_HIThemeGetTrackLiveValue", 0, false, &K_TRACK),
    ("_HIThemeGetTrackPartBounds", 0, false, &K_TRACK),
    ("_HIThemeGetTrackParts", 0, false, &K_TRACK),
    ("_HIThemeGetTrackThumbPositionFromBounds", 0, false, &K_TRACK),
    ("_HIThemeGetTrackThumbPositionFromOffset", 0, false, &K_TRACK),
    ("_HIThemeGetTrackThumbShape", 0, false, &K_TRACK),
    ("_HIThemeHitTestTrack", 0, false, &K_TRACK),
    ("_HIThemeDrawMenuBackground", 1, false, &K_MENU),
    ("_HIThemeGetMenuBackgroundShape", 1, false, &K_MENU),
    ("_HIThemeDrawTextBox", 2, true, &K_TEXT),
    ("_HIThemeGetTextDimensions", 2, true, &K_TEXT),
    ("_HIThemeDrawWindowFrame", 1, false, &K_WINDOW),
    ("_HIThemeDrawTitleBarWidget", 1, false, &K_WINDOW),
    ("_HIThemeGetWindowRegionHit", 1, false, &K_WINDOW),
    ("_HIThemeGetWindowShape", 1, false, &K_WINDOW),
    ("_HIThemeHitTestScrollBarArrows", 1, false, &K_SBTRACK),
    ("_HIThemeDrawMenuTitle", 2, false, &K_TITLE),
];

fn packed_layout(name: &[u8], arg: i32) -> Option<(bool, &'static Packed)> {
    if env_set!(c"OCERZ_NO_M32_PACKED") {
        return None;
    }
    PACKED
        .iter()
        .find(|p| p.1 == arg && p.0.as_bytes() == name)
        .map(|p| (p.2, p.3))
}

/// Guest bytes to host (`to_host`) or back, step by step.
///
/// # Safety
///
/// Both structures, of the layout's sizes.
unsafe fn packed_copy(p: &Packed, mut g: *mut u8, mut h: *mut u8, to_host: bool) {
    let mut s = p.steps;
    while let Some((&op, rest)) = s.split_first() {
        s = rest;
        let mut n = 0usize;
        while at(s, 0).is_ascii_digit() {
            n = n * 10 + usize::from(s[0] - b'0');
            s = &s[1..];
        }
        // SAFETY: per the contract.
        unsafe {
            if op == b'b' {
                let (from, to) = if to_host { (g, h) } else { (h, g) };
                core::ptr::copy_nonoverlapping(from, to, n);
                g = g.add(n);
                h = h.add(n);
                continue;
            }
            for _ in 0..n {
                if to_host {
                    let w = g.cast::<u32>().read_unaligned();
                    let x = match op {
                        b'F' => fbits(w).to_bits(),
                        b'P' => crate::m32_handle::m32_host(w) as u64,
                        _ => w.into(),
                    };
                    h.cast::<u64>().write_unaligned(x);
                } else {
                    let x = h.cast::<u64>().read_unaligned();
                    let w = match op {
                        b'F' => (dbits(x) as f32).to_bits(),
                        b'P' => crate::m32_handle::m32_handle(x as *mut c_void),
                        _ => x as u32,
                    };
                    g.cast::<u32>().write_unaligned(w);
                }
                g = g.add(4);
                h = h.add(8);
            }
        }
    }
}

/* Arrays of CGFloats, and of the structures made of them (CGPoint, CGSize, CGRect), are floats on i386 and doubles on
arm64.  A notation says only that an argument points at data laid out differently (Q) or at one such structure
(r, R), so these say how long each array is: a fixed count, the value of a count argument (its stack word), the
components of a color space argument and alpha, or a CFArray's count; times the CGFloats of one element.  The array
crosses as a host copy of doubles, and an output array (out) is copied back as floats.  Kega Fusion's CGColorCreate
handed CoreGraphics its floats as doubles; CGContextFillRects crossed its first rectangle only.
OCERZ_NO_M32_FLOAT_ARRAYS=1 crosses them as before. */
struct FloatArray {
    name: &'static str,
    arg: i8,
    per: u8,
    count_word: i8,
    space_word: i8,
    array_word: i8,
    fixed: u8,
    out: bool,
}

macro_rules! float_arrays {
    ($(($name:literal, $arg:literal, $per:literal, $cw:literal, $sw:literal, $aw:literal, $fixed:literal, $out:literal))*) => {
        [$(FloatArray { name: $name, arg: $arg, per: $per, count_word: $cw, space_word: $sw, array_word: $aw,
                        fixed: $fixed, out: $out }),*]
    };
}

static FLOAT_ARRAYS: [FloatArray; 41] = float_arrays! {
    ("_CGColorCreate", 1, 1, -1, 0, -1, 0, false)
    ("_CGColorCreateWithPattern", 2, 1, -1, 0, -1, 0, false)
    // the fill space's components and alpha, at most 5
    ("_CGContextSetFillColor", 1, 1, -1, -1, -1, 5, false)
    ("_CGContextSetStrokeColor", 1, 1, -1, -1, -1, 5, false)
    ("_CGContextSetFillPattern", 2, 1, -1, -1, -1, 5, false)
    ("_CGContextSetStrokePattern", 2, 1, -1, -1, -1, 5, false)
    ("_CGContextSetLineDash", 2, 1, 3, -1, -1, 0, false)
    ("_CGContextStrokeLineSegments", 1, 2, 2, -1, -1, 0, false)
    ("_CGContextAddLines", 1, 2, 2, -1, -1, 0, false)
    ("_CGContextFillRects", 1, 4, 2, -1, -1, 0, false)
    ("_CGContextClipToRects", 1, 4, 2, -1, -1, 0, false)
    ("_CGContextAddRects", 1, 4, 2, -1, -1, 0, false)
    ("_CGContextShowGlyphsAtPositions", 2, 2, 3, -1, -1, 0, false)
    ("_CGContextShowGlyphsWithAdvances", 2, 2, 3, -1, -1, 0, false)
    ("_CGPathAddLines", 2, 2, 3, -1, -1, 0, false)
    ("_CGPathAddRects", 2, 4, 3, -1, -1, 0, false)
    ("_CGPathCreateCopyByDashingPath", 3, 1, 4, -1, -1, 0, false)
    ("_CGGradientCreateWithColorComponents", 1, 1, 3, 0, -1, 0, false)
    ("_CGGradientCreateWithColorComponents", 2, 1, 3, -1, -1, 0, false)
    ("_CGGradientCreateWithColors", 2, 1, -1, -1, 1, 0, false)
    ("_CGColorSpaceCreateCalibratedRGB", 0, 1, -1, -1, -1, 3, false)
    ("_CGColorSpaceCreateCalibratedRGB", 1, 1, -1, -1, -1, 3, false)
    ("_CGColorSpaceCreateCalibratedRGB", 2, 1, -1, -1, -1, 3, false)
    ("_CGColorSpaceCreateCalibratedRGB", 3, 1, -1, -1, -1, 9, false)
    ("_CGColorSpaceCreateCalibratedGray", 0, 1, -1, -1, -1, 3, false)
    ("_CGColorSpaceCreateCalibratedGray", 1, 1, -1, -1, -1, 3, false)
    ("_CGColorSpaceCreateLab", 0, 1, -1, -1, -1, 3, false)
    ("_CGColorSpaceCreateLab", 1, 1, -1, -1, -1, 3, false)
    ("_CGColorSpaceCreateLab", 2, 1, -1, -1, -1, 4, false)
    ("_CGColorSpaceCreateICCBased", 1, 2, 0, -1, -1, 0, false)
    ("_CGFunctionCreate", 2, 2, 1, -1, -1, 0, false)
    ("_CGFunctionCreate", 4, 2, 3, -1, -1, 0, false)
    ("_CGFontGetGlyphBBoxes", 3, 4, 2, -1, -1, 0, true)
    // width, height and baseline
    ("_HIThemeGetTextDimensions", 3, 1, -1, -1, -1, 1, true)
    ("_HIThemeGetTextDimensions", 4, 1, -1, -1, -1, 1, true)
    ("_HIThemeGetTextDimensions", 5, 1, -1, -1, -1, 1, true)
    // HIThemeTrackPosition, a CGFloat
    ("_HIThemeGetTrackThumbPositionFromBounds", 2, 1, -1, -1, -1, 1, true)
    ("_HIThemeGetTrackThumbPositionFromOffset", 2, 1, -1, -1, -1, 1, true)
    ("_CTFontGetAdvancesForGlyphs", 3, 2, 4, -1, -1, 0, true)
    ("_CTFontGetBoundingRectsForGlyphs", 3, 4, 4, -1, -1, 0, true)
    ("_CTFontGetVerticalTranslationsForGlyphs", 2, 2, 3, -1, -1, 0, true)
};

const _: () = assert!(FLOAT_ARRAYS.len() < 255, "M32Sig.farr holds 1 + a row");

/// The rules for the arguments of export `name`, into `g.farr`, once when its notations are first parsed.
fn float_array_rules(g: &mut M32Sig, name: &[u8]) {
    if getenv(c"OCERZ_NO_M32_FLOAT_ARRAYS").is_some() {
        return;
    }
    for i in 0..g.nargs.max(0) as usize {
        if !matches!(g.arg[i].cls as u8, b'Q' | b'r' | b'R') {
            continue;
        }
        let rule = FLOAT_ARRAYS
            .iter()
            .position(|r| r.arg as usize == i && r.name.as_bytes() == name);
        if let Some(r) = rule {
            g.farr[i] = r as u8 + 1;
        }
    }
}

/// How many CGFloats an argument with rule `f` points at, from the guest's other arguments at `esp`; 0: none.
///
/// # Safety
///
/// `esp` the call's stack.
unsafe fn float_array_count(f: &FloatArray, esp: u32) -> usize {
    if f.fixed != 0 {
        return f.fixed.into();
    }
    let word = |k: i8| m32_rd(esp + 4 + 4 * k as u32);
    let mut n = u64::from(f.per);
    if f.count_word >= 0 {
        n *= u64::from(word(f.count_word));
    }
    if f.space_word >= 0 || f.array_word >= 0 {
        static FNS: LazyLock<(usize, usize)> = LazyLock::new(|| {
            // SAFETY: C strings.
            let find = |name: &CStr| unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) as usize };
            (find(c"CGColorSpaceGetNumberOfComponents"), find(c"CFArrayGetCount"))
        });
        let (components, count) = *FNS;
        // SAFETY: the functions take one object.
        unsafe {
            let obj = crate::m32_handle::m32_host(word(if f.space_word >= 0 { f.space_word } else { f.array_word }));
            if obj.is_null() || components == 0 || count == 0 {
                return 0;
            }
            let call = |addr: usize| core::mem::transmute::<usize, unsafe extern "C" fn(*mut c_void) -> u64>(addr)(obj);
            n *= if f.space_word >= 0 {
                call(components) + 1
            } else {
                call(count)
            };
        }
    }
    if n > 0 && n <= 1 << 20 { n as usize } else { 0 }
}

// ---- diagnostics ----

const GL_LIB: &CStr = c"/System/Library/Frameworks/OpenGL.framework/Versions/A/OpenGL";

/// The host GL function `name`, as the type given; `None` when the host has none.
macro_rules! gl {
    ($name:literal, fn($($t:ty),*) $(-> $r:ty)?) => {{
        static F: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let a = *F.get_or_init(|| host_symbol(GL_LIB, $name));
        // SAFETY: the function has this type.
        #[allow(unused_unsafe, reason = "the macro is used in safe and unsafe functions")]
        (a != 0).then(|| unsafe { core::mem::transmute::<usize, unsafe extern "C" fn($($t),*) $(-> $r)?>(a) })
    }};
}

fn host_symbol(lib: &CStr, name: &CStr) -> usize {
    // SAFETY: C strings.
    unsafe { crate::bridge::bridge_host_symbol(lib.as_ptr(), name.as_ptr()) as usize }
}

/// OCERZ_M32LOG=glerr: the GL errors each GL call leaves, and why a shader or program did not build.  Diagnosis only:
/// it drains the error flag a game would read itself.  ponytail: stops after 5000 lines.
///
/// # Safety
///
/// On the thread that made the call.
unsafe fn log_glerr(name: &[u8], x: &[u64; 8], caller: u32) {
    static PRINTED: AtomicU32 = AtomicU32::new(0);
    thread_local! {
        // glGetError between glBegin and glEnd is itself an error
        static IN_BEGIN: Cell<bool> = const { Cell::new(false) };
    }
    if matches!(name, b"_glBegin" | b"_glEnd" | b"_glGetError") {
        IN_BEGIN.set(name == b"_glBegin");
        return;
    }
    if IN_BEGIN.get() || PRINTED.load(Relaxed) > 5000 {
        return;
    }
    let Some(get_error) = gl!(c"glGetError", fn() -> u32) else {
        return;
    };
    let shown = String::from_utf8_lossy(&name[1..]);
    // SAFETY: GL queries with room for their answers.
    unsafe {
        let (compile, link) = (name == b"_glCompileShader", name == b"_glLinkProgram");
        if compile || link {
            let (getiv, info_log) = if compile {
                (
                    gl!(c"glGetShaderiv", fn(u32, u32, *mut i32)),
                    gl!(c"glGetShaderInfoLog", fn(u32, i32, *mut i32, *mut c_char)),
                )
            } else {
                (
                    gl!(c"glGetProgramiv", fn(u32, u32, *mut i32)),
                    gl!(c"glGetProgramInfoLog", fn(u32, i32, *mut i32, *mut c_char)),
                )
            };
            if let (Some(getiv), Some(info_log)) = (getiv, info_log) {
                let mut ok = 1;
                let mut buf = [0 as c_char; 2048];
                // GL_COMPILE_STATUS, GL_LINK_STATUS
                getiv(x[0] as u32, if compile { 0x8B81 } else { 0x8B82 }, &mut ok);
                if ok == 0 {
                    info_log(x[0] as u32, buf.len() as i32, core::ptr::null_mut(), buf.as_mut_ptr());
                    diag!(
                        "ocerz: m32: gl {shown} {} failed <- {caller:#x}: {}\n",
                        x[0] as u32,
                        cs(buf.as_ptr())
                    );
                    PRINTED.fetch_add(1, Relaxed);
                }
            }
        }
        for _ in 0..4 {
            let e = get_error();
            if e == 0 {
                break;
            }
            diag!(
                "ocerz: m32: gl error {e:#x} after {shown} <- {caller:#x} args {:#x} {:#x} {:#x}\n",
                x[0],
                x[1],
                x[2]
            );
            if name == b"_glProgramStringARB" {
                let mut pos = -1;
                if let (Some(get_integerv), Some(get_string)) = (
                    gl!(c"glGetIntegerv", fn(u32, *mut i32)),
                    gl!(c"glGetString", fn(u32) -> *const c_char),
                ) {
                    get_integerv(0x864B, &mut pos); // GL_PROGRAM_ERROR_POSITION_ARB
                    diag!("ocerz: m32:   program error at {pos}: {}\n", cs(get_string(0x8874)));
                }
            }
            PRINTED.fetch_add(1, Relaxed);
        }
    }
}

/// OCERZ_M32LOG=glnan: shader constants that are not finite or absurdly large (a translated math bug shows up here
/// first: the 3D scene draws nothing while the 2D UI is fine).  ponytail: stops after 2000 lines.
///
/// # Safety
///
/// The arguments the call was made with.
unsafe fn log_glnan(name: &[u8], x: &[u64; 8], caller: u32) {
    static PRINTED: AtomicU32 = AtomicU32::new(0);
    let (v, n) = match name {
        b"_glProgramLocalParameters4fvEXT" | b"_glProgramEnvParameters4fvEXT" => (x[3], 4 * x[2]),
        b"_glProgramEnvParameter4fvARB" | b"_glProgramLocalParameter4fvARB" => (x[2], 4),
        b"_glUniform4fv" => (x[2], 4 * x[1]),
        b"_glUniformMatrix4fv" => (x[3], 16 * x[1]),
        _ => return,
    };
    if v == 0 || PRINTED.load(Relaxed) > 2000 {
        return;
    }
    // SAFETY: the array the call was given.
    let v = unsafe { core::slice::from_raw_parts(v as *const f32, n.min(4096) as usize) };
    if let Some(i) = v.iter().position(|f| !f.is_finite() || f.abs() > 1e30) {
        let four = |k: usize| v.get((i & !3) + k).copied().unwrap_or(0.0);
        diag!(
            "ocerz: m32: gl {} index {}: [{i}] = {} ({} {} {} {}) <- {caller:#x}\n",
            String::from_utf8_lossy(&name[1..]),
            x[1],
            v[i],
            four(0),
            four(1),
            four(2),
            four(3)
        );
        PRINTED.fetch_add(1, Relaxed);
    }
}

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock: libc::clockid_t) -> u64;
    fn pthread_cpu_number_np(cpu: *mut usize) -> i32;
    fn malloc_zone_from_ptr(p: *const c_void) -> *mut c_void;
}

fn now_ns(clock: libc::clockid_t) -> u64 {
    // SAFETY: clocks that exist.
    unsafe { clock_gettime_nsec_np(clock) }
}

/// OCERZ_M32LOG=framedump: every 5 seconds, the frame CGLFlushDrawable is about to show, read back from the default
/// framebuffer's back buffer (the viewport's extent) into $OCERZ_M32_FRAMEDIR (default /tmp)/ocerz-frame-<n>.tga, so a
/// frame can be looked at without screen capture.  Called before the flush, on the flushing thread with its context
/// current.
fn dump_frame() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static N: AtomicU32 = AtomicU32::new(0);
    let now = now_ns(libc::CLOCK_UPTIME_RAW);
    if now < NEXT.load(Relaxed) {
        return;
    }
    NEXT.store(now + 5_000_000_000, Relaxed);
    let (Some(getiv), Some(bind), Some(read_buffer), Some(pixel_store), Some(read_pixels)) = (
        gl!(c"glGetIntegerv", fn(u32, *mut i32)),
        gl!(c"glBindFramebuffer", fn(u32, u32)),
        gl!(c"glReadBuffer", fn(u32)),
        gl!(c"glPixelStorei", fn(u32, i32)),
        gl!(c"glReadPixels", fn(i32, i32, i32, i32, u32, u32, *mut c_void)),
    ) else {
        return;
    };
    let (mut fb, mut rb, mut pack, mut vp) = (0, 0, 4, [0; 4]);
    // SAFETY: GL queries with room for their answers, and a buffer of the frame's size.
    unsafe {
        getiv(0x8CAA, &mut fb); // GL_READ_FRAMEBUFFER_BINDING
        getiv(0x0C02, &mut rb); // GL_READ_BUFFER
        getiv(0x0D05, &mut pack); // GL_PACK_ALIGNMENT
        getiv(0x0BA2, vp.as_mut_ptr()); // GL_VIEWPORT
        let (w, h) = (vp[2], vp[3]);
        if w <= 0 || h <= 0 || w > 8192 || h > 8192 {
            diag!("ocerz: m32: frame not dumped: viewport {},{} {w}x{h}\n", vp[0], vp[1]);
            return;
        }
        let mut px = vec![0u8; w as usize * h as usize * 4];
        bind(0x8CA8, 0); // GL_READ_FRAMEBUFFER
        read_buffer(0x0405); // GL_BACK
        pixel_store(0x0D05, 1);
        read_pixels(vp[0], vp[1], w, h, 0x80E1, 0x1401, px.as_mut_ptr().cast()); // GL_BGRA, GL_UNSIGNED_BYTE
        pixel_store(0x0D05, pack);
        bind(0x8CA8, fb as u32);
        read_buffer(rb as u32);
        let dir = getenv(c"OCERZ_M32_FRAMEDIR").map_or("/tmp".into(), |d| d.to_string_lossy().into_owned());
        let path = format!("{dir}/ocerz-frame-{}.tga", N.fetch_add(1, Relaxed));
        // uncompressed 32-bit TGA, bottom-up rows as GL reads them
        let mut file = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        file.extend_from_slice(&(w as u16).to_le_bytes());
        file.extend_from_slice(&(h as u16).to_le_bytes());
        file.extend_from_slice(&[32, 8]);
        file.extend_from_slice(&px);
        if std::fs::write(&path, file).is_ok() {
            diag!("ocerz: m32: frame {path} {w}x{h}\n");
        }
    }
}

/* OCERZ_M32LOG=drawtrace: one whole frame, the first after OCERZ_M32_TRACE_AT seconds (default 400) from the first
flush that follows a frame of more than 200 draws: after each draw, the target framebuffer, viewport, the color and
depth at its center, and the bound vertex program's first 4 local constants (where a world-view-projection matrix
usually sits).  Slow; one frame. */
/// Set while the traced frame runs.
static G_TRACE: AtomicBool = AtomicBool::new(false);
/// Draws since the last flush.
static G_FRAME_DRAWS: AtomicU32 = AtomicU32::new(0);

fn trace_flush() {
    static FIRST: AtomicU64 = AtomicU64::new(0);
    static DONE: AtomicBool = AtomicBool::new(false);
    let draws = G_FRAME_DRAWS.swap(0, Relaxed);
    let now = now_ns(libc::CLOCK_UPTIME_RAW);
    if FIRST.load(Relaxed) == 0 {
        FIRST.store(now, Relaxed);
    }
    if G_TRACE.load(Relaxed) {
        G_TRACE.store(false, Relaxed);
        DONE.store(true, Relaxed);
        diag!("ocerz: m32: drawtrace end\n");
        return;
    }
    let at = getenv(c"OCERZ_M32_TRACE_AT").map_or(400, crate::util::atoi);
    // a busy frame
    if !DONE.load(Relaxed) && draws > 200 && now - FIRST.load(Relaxed) > at as u64 * 1_000_000_000 {
        G_TRACE.store(true, Relaxed);
        diag!("ocerz: m32: drawtrace begin\n");
    }
}

fn trace_draw(name: &[u8], x: &[u64; 8]) {
    static N: AtomicU32 = AtomicU32::new(0);
    let (Some(getiv), Some(bind), Some(read_pixels), Some(attach), Some(local), Some(is_enabled)) = (
        gl!(c"glGetIntegerv", fn(u32, *mut i32)),
        gl!(c"glBindFramebuffer", fn(u32, u32)),
        gl!(c"glReadPixels", fn(i32, i32, i32, i32, u32, u32, *mut c_void)),
        gl!(c"glGetFramebufferAttachmentParameteriv", fn(u32, u32, u32, *mut i32)),
        gl!(c"glGetProgramLocalParameterfvARB", fn(u32, u32, *mut f32)),
        gl!(c"glIsEnabled", fn(u32) -> u8),
    ) else {
        return;
    };
    let (mut draw_fb, mut read_fb, mut vp, mut kind, mut obj, mut depth_func, mut vprog) = (0, 0, [0; 4], 0, 0, 0, 0);
    // SAFETY: GL queries with room for their answers.
    unsafe {
        getiv(0x8CA6, &mut draw_fb); // GL_DRAW_FRAMEBUFFER_BINDING
        getiv(0x8CAA, &mut read_fb);
        getiv(0x0BA2, vp.as_mut_ptr());
        getiv(0x0B74, &mut depth_func); // GL_DEPTH_FUNC
        if let Some(progiv) = gl!(c"glGetProgramivARB", fn(u32, u32, *mut i32)) {
            progiv(0x8620, 0x8677, &mut vprog); // GL_VERTEX_PROGRAM_ARB, GL_PROGRAM_BINDING_ARB
        }
        if draw_fb != 0 {
            attach(0x8CA9, 0x8CE0, 0x8CD0, &mut kind); // GL_DRAW_FRAMEBUFFER, COLOR_ATTACHMENT0, OBJECT_TYPE
            attach(0x8CA9, 0x8CE0, 0x8CD1, &mut obj); // OBJECT_NAME
        }
        bind(0x8CA8, draw_fb as u32);
        let mut rgba = [-1.0f32; 4];
        let mut depth = -1.0f32;
        let (cx, cy) = (vp[0] + vp[2] / 2, vp[1] + vp[3] / 2);
        read_pixels(cx, cy, 1, 1, 0x1908, 0x1406, rgba.as_mut_ptr().cast()); // GL_RGBA, GL_FLOAT
        read_pixels(cx, cy, 1, 1, 0x1902, 0x1406, (&raw mut depth).cast()); // GL_DEPTH_COMPONENT
        bind(0x8CA8, read_fb as u32);
        let mut c = [0.0f32; 16];
        for i in 0..4 {
            local(0x8620, i, c.as_mut_ptr().add(4 * i as usize)); // GL_VERTEX_PROGRAM_ARB
        }
        let four = |k: usize| format!("{:.3} {:.3} {:.3} {:.3}", c[k], c[k + 1], c[k + 2], c[k + 3]);
        diag!(
            "ocerz: m32: draw {} {} n={} fb={draw_fb} att={kind:#x}:{obj} vp={},{},{}x{} depth({} {depth_func:#x}) \
             center=({:.3} {:.3} {:.3} {:.3}) z={depth:.4} vprog={vprog} c0-3=[{} | {} | {} | {}]\n",
            N.fetch_add(1, Relaxed),
            String::from_utf8_lossy(&name[1..]),
            x[1],
            vp[0],
            vp[1],
            vp[2],
            vp[3],
            if is_enabled(0x0B71) != 0 { "on" } else { "off" },
            rgba[0],
            rgba[1],
            rgba[2],
            rgba[3],
            four(0),
            four(4),
            four(8),
            four(12)
        );
    }
}

fn trace_clear(x: &[u64; 8]) {
    let (Some(getiv), Some(getfv)) = (
        gl!(c"glGetIntegerv", fn(u32, *mut i32)),
        gl!(c"glGetFloatv", fn(u32, *mut f32)),
    ) else {
        return;
    };
    let (mut fb, mut col, mut z) = (0, [0.0f32; 4], 0.0f32);
    // SAFETY: GL queries with room for their answers.
    unsafe {
        getiv(0x8CA6, &mut fb);
        getfv(0x0C22, col.as_mut_ptr()); // GL_COLOR_CLEAR_VALUE
        getfv(0x0B73, &mut z); // GL_DEPTH_CLEAR_VALUE
    }
    diag!(
        "ocerz: m32: clear mask={:#x} fb={fb} color=({:.3} {:.3} {:.3} {:.3}) depth={z:.3}\n",
        x[0],
        col[0],
        col[1],
        col[2],
        col[3]
    );
}

/// OCERZ_M32LOG=glstat: how often each GL/CGL call ran in the last 10 seconds, most first (what a frame does).
/// ponytail: 512 names, racy counts (it is a rough picture).
fn count_gl(name: *const c_char) {
    static NAMES: [AtomicPtr<c_char>; 512] = [const { AtomicPtr::new(core::ptr::null_mut()) }; 512];
    static COUNTS: [AtomicU32; 512] = [const { AtomicU32::new(0) }; 512];
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut h = ((name as usize >> 3) as u32).wrapping_mul(2_654_435_761) as usize & 511;
    let name_p = name.cast_mut();
    for _ in 0..512 {
        let taken = NAMES[h].load(Relaxed) == name_p
            || NAMES[h]
                .compare_exchange(core::ptr::null_mut(), name_p, Relaxed, Relaxed)
                .is_ok()
            || NAMES[h].load(Relaxed) == name_p;
        if taken {
            COUNTS[h].fetch_add(1, Relaxed);
            break;
        }
        h = (h + 1) & 511;
    }
    // the core each frame was flushed from: on this M4 Max 0-3 are efficiency cores, where Batman's render thread
    // sometimes lands for good and runs 7x slower
    static CPUS: [AtomicU32; 16] = [const { AtomicU32::new(0) }; 16];
    // the flushing (render) thread's CPU time per frame: the headroom at a display cap is 16.7 ms over it (spin-waits
    // count as work)
    static RCPU_LAST: AtomicU64 = AtomicU64::new(0);
    static RCPU_SUM: AtomicU64 = AtomicU64::new(0);
    static RCPU_N: AtomicU32 = AtomicU32::new(0);
    // SAFETY: the name is an export's C string.
    if unsafe { cstr_bytes(name) } == b"_CGLFlushDrawable" {
        let mut cpu = 0;
        // SAFETY: a local.
        if unsafe { pthread_cpu_number_np(&mut cpu) } == 0 {
            CPUS[cpu & 15].fetch_add(1, Relaxed);
        }
        let t = now_ns(libc::CLOCK_THREAD_CPUTIME_ID);
        let last = RCPU_LAST.swap(t, Relaxed);
        if last != 0 && t > last {
            RCPU_SUM.fetch_add(t - last, Relaxed);
            RCPU_N.fetch_add(1, Relaxed);
        }
    }
    static TICK: AtomicU32 = AtomicU32::new(0); // the clock every 256th call: reading it on each one was 2-5%
    let next = NEXT.load(Relaxed);
    if next != 0 && (TICK.fetch_add(1, Relaxed) + 1) & 255 != 0 {
        return;
    }
    let now = now_ns(libc::CLOCK_UPTIME_RAW);
    let next = if next == 0 {
        NEXT.store(now + 10_000_000_000, Relaxed);
        now + 10_000_000_000
    } else {
        next
    };
    if now < next
        || NEXT
            .compare_exchange(next, now + 10_000_000_000, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }
    let mut line = String::from("ocerz: m32: glstat");
    let mut found: Vec<(u32, &[u8])> = NAMES
        .iter()
        .zip(&COUNTS)
        .filter_map(|(n, c)| {
            let (n, c) = (n.load(Relaxed), c.swap(0, Relaxed));
            // SAFETY: as above.
            (!n.is_null() && c != 0).then(|| (c, unsafe { cstr_bytes(n) }))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (c, n) in found {
        line += &format!(" {}={c}", String::from_utf8_lossy(&n[1..]));
    }
    let cpus: Vec<String> = CPUS.iter().map(|c| c.swap(0, Relaxed).to_string()).collect();
    let n = RCPU_N.swap(0, Relaxed);
    let sum = RCPU_SUM.swap(0, Relaxed);
    let rcpu = if n != 0 { sum as f64 / 1e6 / f64::from(n) } else { 0.0 };
    diag!("{line} cpus={} rcpu={rcpu:.2}ms\n", cpus.join(","));
}

/// OCERZ_M32LOG=calls OCERZ_M32_CFDESC=<name part>: what matching calls return, described (they must return CF
/// objects: a raw pointer from another call would be taken for one).
fn log_cfdesc(p: *mut c_void) {
    const CF: &CStr = c"/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation";
    let desc = host_symbol(CF, c"CFCopyDescription");
    let cstr = host_symbol(CF, c"CFStringGetCString");
    let release = host_symbol(CF, c"CFRelease");
    // SAFETY: a CF object by the caller's word, and functions of these types.
    unsafe {
        if p.is_null() || desc == 0 || !(p as u64 >> 63 != 0 || !malloc_zone_from_ptr(p).is_null()) {
            return;
        }
        let desc: unsafe extern "C" fn(*const c_void) -> *mut c_void = core::mem::transmute(desc);
        let cstr: unsafe extern "C" fn(*const c_void, *mut c_char, i64, u32) -> i32 = core::mem::transmute(cstr);
        let release: unsafe extern "C" fn(*const c_void) = core::mem::transmute(release);
        let d = desc(p);
        if d.is_null() {
            return;
        }
        let mut buf = [0 as c_char; 200];
        if cstr(d, buf.as_mut_ptr(), buf.len() as i64, 0x0800_0100) != 0 {
            diag!("ocerz: m32:   = {}\n", cs(buf.as_ptr()));
        }
        release(d);
    }
}

// ---- the crossing ----

thread_local! {
    /// When set, the first host argument (a super send's objc_super).
    pub static M32_CROSS_SELF: Cell<*mut c_void> = const { Cell::new(core::ptr::null_mut()) };
}

static G_SIG_LOCK: Mutex<()> = Mutex::new(());

/// The guest and host signatures of an export, parsed once.
///
/// # Safety
///
/// `e` a published export of a function.
unsafe fn export_sigs(e: *mut M32Export) -> Option<(&'static M32Sig, &'static M32Sig)> {
    // SAFETY: per the contract; the two fields are published once, the guest's last.
    unsafe {
        let gsig = AtomicPtr::from_ptr(&raw mut (*e).gsig);
        if gsig.load(Acquire).is_null() {
            let _held = lock(&G_SIG_LOCK);
            if gsig.load(Acquire).is_null() {
                let h = sig_parse(cstr_bytes((*e).hnote), false)?;
                let mut g = sig_parse(cstr_bytes((*e).gnote), true)?;
                if h.nargs != g.nargs {
                    return None;
                }
                float_array_rules(&mut g, cstr_bytes((*e).name));
                (*e).hsig = Box::into_raw(h);
                gsig.store(Box::into_raw(g), Release);
            }
        }
        Some((&*gsig.load(Acquire), &*(*e).hsig))
    }
}

/// Port of C `m32_export_sigs` (src/m32_cross.c:955): parses the export's notations once; 0 when they do not parse.
///
/// # Safety
///
/// `e` a published export of a function.
pub unsafe fn m32_export_sigs(e: *mut M32Export) -> i32 {
    // SAFETY: per the contract.
    i32::from(unsafe { export_sigs(e) }.is_some())
}

/// What goes back to the guest after the call.
enum Writeback<'a> {
    Floats {
        guest: u32,
        cell: Vec<f64>,
    },
    Struct {
        guest: u32,
        cell: *mut u8,
        g: &'a M32Type,
        h: &'a M32Type,
    },
    Packed {
        guest: u32,
        cell: *mut u8,
        p: &'static Packed,
    },
    Cell {
        cls: u8,
        guest: u32,
        cell: *mut u64,
    },
}

/// A block's notation: the API's block type lacks the block itself as the invoke's first argument.
fn block_note(cb: *const c_char) -> Option<CString> {
    if cb.is_null() {
        return None;
    }
    // SAFETY: a notation of a parsed signature.
    let cb = unsafe { cstr_bytes(cb) };
    let open = cb.iter().position(|&c| c == b'(')?;
    CString::new([&cb[..=open], b"k", &cb[open + 1..]].concat()).ok()
}

/// # Safety
///
/// `esp` the call's stack, the first argument a path.
unsafe fn log_file(e: &M32Export, name: &[u8], esp: u32) {
    let asks = [&b"open"[..], b"stat", b"access", b"PathMakeRef"]
        .iter()
        .any(|p| contains(name, p));
    let a0 = m32_rd(esp + 4);
    if asks && a0 != 0 && crate::m32_handle::m32_is_handle(a0) == 0 {
        // SAFETY: per the contract.
        let path = unsafe { cstr_bytes(m32_h(a0).cast()) };
        diag!(
            "ocerz: m32: file {} {}\n",
            cs_of(e),
            String::from_utf8_lossy(&path[..path.len().min(300)])
        );
    }
}

fn cs_of(e: &M32Export) -> std::borrow::Cow<'static, str> {
    // SAFETY: an export's name.
    unsafe { cs(e.name) }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn log_call(e: &M32Export, g: &M32Sig, cpu: *const Cpu, x: &[u64; 8]) {
    // SAFETY: per the contract.
    unsafe {
        let esp = (*cpu).gpr[RSP as usize] as u32;
        let arg = |n: u32| m32_rd(esp + 4 * n);
        diag!(
            "ocerz: m32: call {} {} <- {:#x} [t{}] args {:#x} {:#x} {:#x} {:#x} {:#x} {:#x} x0={:#x} x1={:#x} x4={:#x}\n",
            cs_of(e),
            cs(e.gnote),
            arg(0),
            libc::pthread_mach_thread_np(libc::pthread_self()),
            arg(1),
            arg(2),
            arg(3),
            arg(4),
            arg(5),
            arg(6),
            x[0],
            x[1],
            x[4]
        );
        let mut off = 4;
        for i in 0..g.nargs.clamp(0, 4) as usize {
            let a = m32_rd(esp + off);
            if g.arg[i].cls as u8 == b's' && a != 0 && crate::m32_handle::m32_is_handle(a) == 0 {
                let text = cstr_bytes(m32_h(a).cast());
                diag!(
                    "ocerz: m32:   arg{i} \"{}\"\n",
                    String::from_utf8_lossy(&text[..text.len().min(300)])
                );
            }
            off += if g.arg[i].size > 4 { 8 } else { 4 };
        }
        if m32log("frames") {
            // the guest's EBP chain: who is calling
            let mut bp = (*cpu).gpr[RBP as usize] as u32;
            let mut line = String::from("ocerz: m32:   frames");
            for _ in 0..8 {
                if bp == 0 || u64::from(bp) >= M32_HANDLE_LO || bp & 3 != 0 {
                    break;
                }
                line += &format!(" {:#x}", m32_rd(bp + 4));
                bp = m32_rd(bp);
            }
            diag!("{line}\n");
        }
    }
}

/// Port of C `m32_cross` (src/m32_cross.c:980): an i386 call made into the host function `e` names.
///
/// # Safety
///
/// `vm`, `cpu` at the call, `e` a published export of a function.
pub unsafe fn m32_cross(_vm: *mut Vm, cpu: *mut Cpu, e: *mut M32Export) -> i32 {
    let self_override = M32_CROSS_SELF.replace(core::ptr::null_mut());
    // SAFETY: the guest's call, read by its signature.
    unsafe {
        let sigs = export_sigs(e);
        let x = &*e;
        let Some((g, h)) = sigs else {
            m32_log_once(c"notations do not parse, returning 0:".as_ptr(), x.name);
            m32_ret(cpu, 0, 0, 0);
            return STEP_OK as i32;
        };
        let name = cstr_bytes(x.name);
        // OCERZ_M32_CALLLOG also names the notations a crossing uses
        if let Some(part) = getenv_once() {
            if contains(name, part) {
                diag!(
                    "ocerz: m32: calllog {} crosses as {} / {}\n",
                    cs_of(x),
                    cs(x.gnote),
                    cs(x.hnote)
                );
            }
        }
        let mut hc = HostCall::new();
        let mut wb: Vec<Writeback> = Vec::new();
        let mut floats: Vec<Vec<f64>> = Vec::new();
        let esp = (*cpu).gpr[RSP as usize] as u32;
        let mut ap = esp.wrapping_add(4);
        let (mut sret, mut pop) = (0, 0);
        if g.ret.cls as u8 == b'{' && !in_regs(&g.ret) {
            sret = m32_rd(ap);
            ap += 4;
            pop = 4;
        }
        let gl_offsets = x.gl_ptr == M32_GL_ARRAY as i32 || x.gl_ptr == M32_GL_ELEMENT as i32;
        for i in 0..g.nargs.clamp(0, 16) as usize {
            let (ga, ha) = (&g.arg[i], &h.arg[i]);
            let cls = ga.cls as u8;
            if cls == b'{' {
                let mut hbuf = [0u8; 256];
                struct_in(ga, ha, guest_bytes(ap, extent(ga)), &mut hbuf, x.name, i as i32);
                hc.put_struct(&hbuf, ha);
                ap += (u32::from(ga.size) + 3) & !3;
                continue;
            }
            let wide = ga.size == 8;
            let raw = if wide {
                u64::from(m32_rd(ap)) | u64::from(m32_rd(ap + 4)) << 32
            } else {
                m32_rd(ap).into()
            };
            let word = raw as u32;
            ap += if wide { 8 } else { 4 };
            if i == 0 && !self_override.is_null() {
                hc.put_int(self_override as u64, 8);
                continue;
            }
            if cls == b'k' {
                let notes = block_note(ga.cb).zip(block_note(ha.cb));
                let (gs, hs) = notes.as_ref().map_or((core::ptr::null(), core::ptr::null()), |(g, h)| {
                    (g.as_ptr(), h.as_ptr())
                });
                let hblk = crate::m32_blocks::m32_block_to_host(word, gs, hs);
                if hblk.is_null() && raw != 0 {
                    // a guest block that would reach the host as NULL: say why
                    let why = format!(
                        "{} arg {i}: block {word:#x} isa {:#x} flags {:#x} guest-block {} ({} / {})",
                        cs_of(x),
                        m32_rd(word),
                        m32_rd(word + 4),
                        crate::m32_blocks::m32_is_guest_block(word),
                        if gs.is_null() { "-".into() } else { cs(gs) },
                        if hs.is_null() { "-".into() } else { cs(hs) }
                    );
                    let why = CString::new(why).unwrap_or_default();
                    m32_log_once(c"a guest block crossed as NULL:".as_ptr(), why.as_ptr());
                }
                hc.put_int(hblk as u64, 8);
                continue;
            }
            if cls == b'c' && raw != 0 {
                hc.put_int(crate::m32_callback::m32_callback(word, ga.cb, ha.cb) as u64, 8);
                continue;
            }
            let pk = if cls == b'Q' && raw != 0 {
                packed_layout(name, i as i32)
            } else {
                None
            };
            if let Some((out, pk)) = pk {
                let hs = hc.scratch(pk.hsize.into());
                if let Some(hs) = hs {
                    packed_copy(pk, m32_h(word).cast(), hs, true);
                    if out && wb.len() < 16 {
                        wb.push(Writeback::Packed {
                            guest: word,
                            cell: hs,
                            p: pk,
                        });
                    }
                }
                hc.put_int(hs.map_or(0, |p| p as u64), 8);
                continue;
            }
            if g.farr[i] != 0 && raw != 0 && floats.len() < 4 && wb.len() < 16 {
                let rule = &FLOAT_ARRAYS[usize::from(g.farr[i]) - 1];
                let n = float_array_count(rule, esp);
                if n != 0 {
                    let src = m32_h(word).cast::<f32>();
                    let mut d: Vec<f64> = (0..n).map(|k| src.add(k).read_unaligned().into()).collect();
                    hc.put_int(d.as_mut_ptr() as u64, 8);
                    if rule.out {
                        wb.push(Writeback::Floats {
                            guest: word,
                            cell: core::mem::take(&mut d),
                        });
                    }
                    floats.push(d);
                    continue;
                }
            }
            let host_has_layout = matches!(ha.cls as u8, b'R' | b'r');
            if matches!(cls, b'R' | b'r') && !host_has_layout {
                // no host layout to copy to
                m32_log_once(
                    c"a structure pointer with no host layout crosses as the guest's bytes:".as_ptr(),
                    x.name,
                );
                hc.put_int(crate::m32_handle::m32_host(word) as u64, 8);
                continue;
            }
            if matches!(cls, b'R' | b'r') {
                // copy in, and back out when the callee may write it
                let hs = if raw != 0 { hc.scratch(ha.ssize.into()) } else { None };
                if let Some(hs) = hs {
                    let mut hbuf = [0u8; 256];
                    struct_in(ga, ha, guest_bytes(word, extent(ga)), &mut hbuf, x.name, i as i32);
                    core::ptr::copy_nonoverlapping(hbuf.as_ptr(), hs, usize::from(ha.ssize).min(256));
                    if cls == b'R' && wb.len() < 16 {
                        wb.push(Writeback::Struct {
                            guest: word,
                            cell: hs,
                            g: ga,
                            h: ha,
                        });
                    }
                }
                hc.put_int(hs.map_or(0, |p| p as u64), 8);
                continue;
            }
            if cls == b'O' || cls == b'E' {
                // a handle is already a host cell
                let own = raw != 0 && crate::m32_handle::m32_is_handle(word) == 0 && wb.len() < 16;
                let cell = if own { hc.scratch(8) } else { None };
                if let Some(cell) = cell {
                    // an E is only written (NSError *error; is often uninitialized), and kept if it is not
                    let cell = cell.cast::<u64>();
                    *cell = if cls == b'O' {
                        crate::m32_objc::m32_objc_to_host(m32_rd(word)) as u64
                    } else {
                        UNWRITTEN
                    };
                    wb.push(Writeback::Cell {
                        cls: b'O',
                        guest: word,
                        cell,
                    });
                }
                let p = cell.map_or_else(|| crate::m32_handle::m32_host(word) as u64, |c| c as u64);
                hc.put_int(p, 8);
                continue;
            }
            if matches!(cls, b'P' | b'W' | b'V' | b'S') {
                let cell = if raw != 0 { hc.scratch(8) } else { None };
                if let Some(cell) = cell {
                    let cell = cell.cast::<u64>();
                    let cur = if cls == b'S' {
                        m32_h(word).cast::<i16>().read_unaligned() as i32 as u32
                    } else {
                        m32_rd(word)
                    };
                    *cell = match cls {
                        b'P' => crate::m32_handle::m32_host(cur) as u64,
                        b'W' | b'S' => cur as i32 as i64 as u64,
                        _ => cur.into(),
                    };
                    wb.push(Writeback::Cell { cls, guest: word, cell });
                }
                hc.put_int(cell.map_or(0, |p| p as u64), 8);
                continue;
            }
            let v = if gl_offsets && cls == b'p' {
                crate::m32_gl::m32_gl_ptr(x.gl_ptr, word)
            } else {
                m32_scalar_in(ga.cls, ha.cls, raw, x.name, i as i32)
            };
            if matches!(ha.cls as u8, b'f' | b'd') {
                hc.put_fp(v, ha.size);
            } else {
                hc.put_int(v, ha.size);
            }
        }
        let log_calls = cached!(bool, m32log("calls"));
        if cached!(bool, m32log("files")) && !log_calls && g.nargs != 0 && g.arg[0].cls as u8 == b's' {
            log_file(x, name, esp);
        }
        if log_calls {
            log_call(x, g, cpu, &hc.x);
        }
        #[repr(C, align(16))]
        struct Big([u8; 256]);
        let mut big = Big([0; 256]);
        let mut out_x = [0u64; 2];
        let mut out_v = [0u64; 4];
        let flush = name == b"_CGLFlushDrawable";
        if flush && cached!(bool, m32log("framedump")) {
            dump_frame();
        }
        let log_trace = cached!(bool, m32log("drawtrace"));
        if flush && log_trace {
            trace_flush();
        }
        let mut frame = core::mem::MaybeUninit::<BridgeFrame>::zeroed();
        crate::bridge::bridge_raise(frame.as_mut_ptr(), x.lib, x.name, x.hnote, x.host_fn);
        let mut exc = core::ptr::null_mut();
        let indirect = h.ret.cls as u8 == b'{' && !hfa(&h.ret) && h.ret.size > 16;
        crate::m32_catch::m32_call_native_catching(
            x.host_fn,
            hc.x.as_ptr(),
            hc.v.as_ptr(),
            hc.stack.as_ptr(),
            u64::from((hc.sp + 15) & !15),
            if indirect {
                big.0.as_mut_ptr().cast()
            } else {
                core::ptr::null_mut()
            },
            out_x.as_mut_ptr(),
            out_v.as_mut_ptr(),
            &mut exc,
        );
        crate::bridge::bridge_lower(frame.as_ptr());
        crate::m32_bridge::m32_refresh_data();
        if !exc.is_null() {
            // the host raised: the guest's innermost @try gets it
            if cached!(bool, m32log("throws")) {
                let mut what = [0 as c_char; 512];
                crate::m32_catch::m32_describe_exception(exc, what.as_mut_ptr(), what.len() as u64);
                diag!(
                    "ocerz: m32: {} raised {} (caller {:#x})\n",
                    cs_of(x),
                    cs(what.as_ptr()),
                    m32_rd(esp)
                );
            }
            return crate::m32_objc_exc::m32_objc_guest_throw(cpu, crate::m32_objc::m32_objc_to_guest(exc));
        }
        crate::m32_stdio::m32_save_errno(cpu);
        if x.gl_ptr == M32_GL_BIND as i32 || x.gl_ptr == M32_GL_BIND_VAO as i32 {
            crate::m32_gl::m32_gl_bound(x.gl_ptr, m32_rd(esp + 4), m32_rd(esp + 8));
        }
        let is_gl = name.get(1) == Some(&b'g') && name.get(2) == Some(&b'l');
        if cached!(bool, m32log("glstat")) && (name.starts_with(b"_gl") || name.starts_with(b"_CGL")) {
            count_gl(x.name);
        }
        if is_gl && cached!(bool, m32log("glerr")) {
            log_glerr(name, &hc.x, m32_rd(esp));
        }
        if is_gl && cached!(bool, m32log("glnan")) {
            log_glnan(name, &hc.x, m32_rd(esp));
        }
        let draw = name.starts_with(b"_glDraw");
        if log_trace && draw {
            G_FRAME_DRAWS.fetch_add(1, Relaxed);
        }
        if G_TRACE.load(Relaxed) && draw {
            trace_draw(name, &hc.x);
        }
        if G_TRACE.load(Relaxed) && name == b"_glClear" {
            trace_clear(&hc.x);
        }
        if log_calls {
            diag!("ocerz: m32:   -> x0={:#x} v0={:#x}\n", out_x[0], out_v[0]);
            // calls whose name contains it return CF objects
            let only = getenv(c"OCERZ_M32_CFDESC");
            if only.is_some_and(|o| contains(name, o.to_bytes())) && h.ret.cls as u8 == b'p' {
                log_cfdesc(out_x[0] as *mut c_void);
            }
        }
        for w in &wb {
            match *w {
                Writeback::Floats { guest, ref cell } => {
                    let dst = m32_h(guest).cast::<f32>();
                    for (k, &d) in cell.iter().enumerate() {
                        dst.add(k).write_unaligned(d as f32);
                    }
                }
                Writeback::Struct { guest, cell, g, h } => {
                    let from = core::slice::from_raw_parts(cell, usize::from(h.ssize));
                    struct_out(g, h, from, guest_bytes(guest, extent(g)));
                }
                Writeback::Packed { guest, cell, p } => packed_copy(p, m32_h(guest).cast(), cell, false),
                Writeback::Cell { cls, guest, cell } => {
                    let v = *cell;
                    if cls == b'O' && v == UNWRITTEN {
                        continue;
                    }
                    match cls {
                        b'S' => m32_h(guest).cast::<i16>().write_unaligned(v as i16),
                        b'P' => m32_wr(guest, crate::m32_handle::m32_handle(v as *mut c_void)),
                        b'O' => m32_wr(guest, crate::m32_objc::m32_objc_to_guest(v as *mut c_void)),
                        _ => m32_wr(guest, v as u32),
                    }
                }
            }
        }
        drop(floats);
        let (gr, hr) = (&g.ret, &h.ret);
        let ret = gr.cls as u8;
        if ret == b'v' {
            m32_ret(cpu, (*cpu).gpr[RAX as usize] as u32, (*cpu).gpr[RDX as usize] as u32, 0);
            return STEP_OK as i32;
        }
        if ret == b'{' {
            let (mut hbuf, mut gbuf) = ([0u8; 256], [0u8; 256]);
            if hfa(hr) {
                for i in 0..usize::from(hr.n) {
                    put(&mut hbuf, hr.moff[i], hr.msize[i], out_v[i]);
                }
            } else if hr.size <= 16 {
                let mut x16 = [0u8; 16];
                x16[..8].copy_from_slice(&out_x[0].to_le_bytes());
                x16[8..].copy_from_slice(&out_x[1].to_le_bytes());
                hbuf[..usize::from(hr.size)].copy_from_slice(&x16[..usize::from(hr.size)]);
            } else {
                hbuf[..usize::from(hr.size)].copy_from_slice(&big.0[..usize::from(hr.size)]);
            }
            struct_out(gr, hr, &hbuf, &mut gbuf);
            let size = usize::from(gr.size);
            if !in_regs(gr) {
                guest_bytes(sret, size).copy_from_slice(&gbuf[..size]);
                m32_ret(cpu, sret, 0, pop);
            } else if gr.n == 1 && matches!(gr.mcls[0] as u8, b'f' | b'd') {
                let raw = get(&gbuf, 0, gr.size);
                m32_ret_st0(
                    cpu,
                    if gr.mcls[0] as u8 == b'f' {
                        fbits(raw as u32)
                    } else {
                        dbits(raw)
                    },
                );
            } else {
                m32_ret(cpu, get(&gbuf, 0, 4) as u32, get(&gbuf, 4, 4) as u32, 0);
            }
            return STEP_OK as i32;
        }
        let mut raw = if matches!(hr.cls as u8, b'f' | b'd') {
            out_v[0]
        } else {
            out_x[0]
        };
        if hr.cls as u8 == b'f' {
            raw = u64::from(raw as u32);
        }
        let v = if x.file_ret != 0 && raw != 0 {
            u64::from(crate::m32_stdio::m32_file(raw as *mut c_void))
        } else {
            m32_scalar_out(gr.cls, hr.cls, raw)
        };
        match ret {
            b'f' => m32_ret_st0(cpu, fbits(v as u32)),
            b'd' => m32_ret_st0(cpu, dbits(v)),
            b'l' | b'L' | b'T' => m32_ret(cpu, v as u32, (v >> 32) as u32, 0),
            b'b' => m32_ret(cpu, v as i8 as i32 as u32, 0, 0),
            b'B' => m32_ret(cpu, (v as u8).into(), 0, 0),
            b'h' => m32_ret(cpu, v as i16 as i32 as u32, 0, 0),
            b'H' => m32_ret(cpu, (v as u16).into(), 0, 0),
            _ => m32_ret(cpu, v as u32, 0, 0),
        }
        STEP_OK as i32
    }
}

/// OCERZ_M32_CALLLOG, read once.
fn getenv_once() -> Option<&'static [u8]> {
    static LOG: LazyLock<Option<&'static [u8]>> = LazyLock::new(|| getenv(c"OCERZ_M32_CALLLOG").map(CStr::to_bytes));
    *LOG
}
