//! i386 Mach-O images for m32 (include/ocerz/m32.h).
//!
//! The main executable of an i386 game is non-PIE and linked at 0x1000; the window is ours, so it maps at its own
//! addresses and needs no rebase.  Dylibs slide to wherever ocerz_map_anywhere puts them.  Every bind (lazy ones
//! included) is applied at load, so dyld_stub_binder is never reached and each __la_symbol_ptr holds its final
//! target from the first call on.

use crate::cpu::{Cpu, RSP};
use crate::diag;
use crate::interp::{STEP_EXIT, STEP_OK};
use crate::m32::{M32_EX_BAD, M32_EX_UNRESOLVED, m32_arg, m32_h, m32_ok, m32_rd, m32_str, m32_wr};
use crate::m32_image::{M32_MAX_DEPS, M32_MAX_IMAGES, M32_MAX_RPATHS, M32_MAX_SECTS, M32_MAX_SEGS, M32Image, M32Sect};
use crate::types::{OK, diag_write};
use crate::util::{cbuf_set, cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{env_set, m32_handlers, m32_table};
use core::cell::Cell;
use core::ffi::{CStr, c_char};
use core::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, Ordering::*};
use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

const MH_MAGIC: u32 = 0xfeed_face;
const MH_MAGIC_64: u32 = 0xfeed_facf;
const FAT_MAGIC: u32 = 0xcafe_babe;
const FAT_MAGIC_64: u32 = 0xcafe_babf;
const CPU_TYPE_I386: u32 = 7;
const CPU_TYPE_X86_64: u32 = 0x0100_0007;
const MH_TWOLEVEL: u32 = 0x80;
const LC_SEGMENT: u32 = 0x1;
const LC_SYMTAB: u32 = 0x2;
const LC_UNIXTHREAD: u32 = 0x5;
const LC_DYSYMTAB: u32 = 0xb;
const LC_LOAD_DYLIB: u32 = 0xc;
const LC_ID_DYLIB: u32 = 0xd;
const LC_LOAD_DYLINKER: u32 = 0xe;
const LC_LOAD_WEAK_DYLIB: u32 = 0x8000_0018;
const LC_RPATH: u32 = 0x8000_001c;
const LC_REEXPORT_DYLIB: u32 = 0x8000_001f;
const LC_LAZY_LOAD_DYLIB: u32 = 0x20;
const LC_DYLD_INFO: u32 = 0x22;
const LC_DYLD_INFO_ONLY: u32 = 0x8000_0022;
const LC_LOAD_UPWARD_DYLIB: u32 = 0x8000_0023;
const LC_MAIN: u32 = 0x8000_0028;
const N_TYPE: u8 = 0x0e;
const N_SECT: u8 = 0x0e;
const N_EXT: u8 = 0x01;
const N_WEAK_REF: u16 = 0x40;
const SECTION_TYPE: u32 = 0xff;
const S_NON_LAZY_SYMBOL_POINTERS: u32 = 0x6;
const S_LAZY_SYMBOL_POINTERS: u32 = 0x7;
const S_SYMBOL_STUBS: u32 = 0x8;
const S_MOD_INIT_FUNC_POINTERS: u32 = 0x9;
const S_ATTR_SELF_MODIFYING_CODE: u32 = 0x0400_0000;
const INDIRECT_SYMBOL_LOCAL: u32 = 0x8000_0000;
const INDIRECT_SYMBOL_ABS: u32 = 0x4000_0000;
const REBASE_OPCODE_MASK: u8 = 0xf0;
const BIND_OPCODE_MASK: u8 = 0xf0;
const IMMEDIATE_MASK: u8 = 0x0f;
const BIND_TYPE_POINTER: u8 = 1;
const BIND_TYPE_TEXT_PCREL32: u8 = 3;
const BIND_SYMBOL_FLAGS_WEAK_IMPORT: u8 = 1;
const BIND_SPECIAL_DYLIB_SELF: i32 = 0;
const BIND_SPECIAL_DYLIB_MAIN_EXECUTABLE: i32 = -1;
const BIND_SPECIAL_DYLIB_FLAT_LOOKUP: i32 = -2;
const EXPORT_SYMBOL_FLAGS_KIND_MASK: u64 = 3;
const EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE: u64 = 2;
const EXPORT_SYMBOL_FLAGS_REEXPORT: u64 = 8;
const EXPORT_SYMBOL_FLAGS_STUB_AND_RESOLVER: u64 = 0x10;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The loaded images, in load order, the main one first.
pub static M32_IMAGES: [AtomicPtr<M32Image>; M32_MAX_IMAGES as usize] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; M32_MAX_IMAGES as usize];
pub static M32_NIMAGES: AtomicI32 = AtomicI32::new(0);

fn nimages() -> usize {
    M32_NIMAGES.load(Acquire) as usize
}

/// Loaded image `i`.
pub fn m32_image(i: usize) -> Option<&'static mut M32Image> {
    if i >= nimages() {
        return None;
    }
    // SAFETY: published images are immortal; the loader alone writes them.
    unsafe { M32_IMAGES[i].load(Acquire).as_mut() }
}

/// The loaded images.
pub fn m32_images() -> impl Iterator<Item = &'static mut M32Image> {
    (0..nimages()).filter_map(m32_image)
}

fn push_image(img: &'static mut M32Image) -> bool {
    let n = nimages();
    if n >= M32_MAX_IMAGES as usize {
        return false;
    }
    M32_IMAGES[n].store(img, Release);
    M32_NIMAGES.store(n as i32 + 1, Release);
    true
}

fn le32(buf: &[u8], at: usize) -> u32 {
    buf.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn be32(buf: &[u8], at: usize) -> u32 {
    le32(buf, at).swap_bytes()
}

fn be64(buf: &[u8], at: usize) -> u64 {
    u64::from(be32(buf, at)) << 32 | u64::from(be32(buf, at + 4))
}

/// The C string at `at`.
fn text_at(buf: &[u8], at: usize) -> &[u8] {
    let rest = buf.get(at..).unwrap_or_default();
    &rest[..rest.iter().position(|&c| c == 0).unwrap_or(rest.len())]
}

fn cpath(p: &[u8]) -> CString {
    CString::new(p).unwrap_or_default()
}

fn lossy(p: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(p)
}

/// An image's file path.
pub fn m32_path(img: &M32Image) -> &[u8] {
    // SAFETY: the array holds a C string.
    unsafe { cstr_bytes(img.path.as_ptr()) }
}

fn file_bytes(img: &M32Image) -> &'static [u8] {
    // SAFETY: the slice of the image's immortal file buffer.
    unsafe { core::slice::from_raw_parts(img.file, img.flen) }
}

/// # Safety
///
/// `p` one of an image's strings.
unsafe fn own<'a>(p: *const c_char) -> &'a [u8] {
    // SAFETY: per the contract.
    unsafe { cstr_bytes(p) }
}

/// The i386 slice of a thin or fat file, as (offset, length).
fn slice_i386(buf: &[u8]) -> Option<(usize, usize)> {
    if buf.len() < 28 {
        return None;
    }
    if le32(buf, 0) == MH_MAGIC && le32(buf, 4) == CPU_TYPE_I386 {
        return Some((0, buf.len()));
    }
    if be32(buf, 0) != FAT_MAGIC && be32(buf, 0) != FAT_MAGIC_64 {
        return None;
    }
    let wide = be32(buf, 0) == FAT_MAGIC_64;
    let stride = if wide { 32 } else { 20 };
    let mut found = None;
    for i in 0..be32(buf, 4).min(64) as usize {
        let a = 8 + i * stride;
        if a + stride > buf.len() {
            break;
        }
        let (off, size) = if wide {
            (be64(buf, a + 8), be64(buf, a + 16))
        } else {
            (be32(buf, a + 8).into(), be32(buf, a + 12).into())
        };
        if be32(buf, a) == CPU_TYPE_I386 && off.saturating_add(size) <= buf.len() as u64 {
            found = Some((off as usize, size as usize));
        }
    }
    found
}

/// Which of the i386 (1) and x86_64 (2) architectures the Mach-O file at `path` holds.
fn slices(path: &[u8]) -> u32 {
    use std::io::Read;
    let mut head = [0u8; 4096];
    let Ok(mut f) = std::fs::File::open(OsStr::from_bytes(path)) else {
        return 0;
    };
    let n = f.read(&mut head).unwrap_or(0);
    if n < 28 {
        return 0;
    }
    // a fat file's slices can lie beyond the first page; its arch table cannot
    if le32(&head, 0) == MH_MAGIC {
        return u32::from(le32(&head, 4) == CPU_TYPE_I386);
    }
    let mut found = 0;
    if be32(&head, 0) == FAT_MAGIC || be32(&head, 0) == FAT_MAGIC_64 {
        let stride = if be32(&head, 0) == FAT_MAGIC_64 { 32 } else { 20 };
        for i in 0..be32(&head, 4) as usize {
            if 8 + (i + 1) * stride > n {
                break;
            }
            let cpu = be32(&head, 8 + i * stride);
            found |= u32::from(cpu == CPU_TYPE_I386) | u32::from(cpu == CPU_TYPE_X86_64) << 1;
        }
    }
    found
}

/// An i386-only program: one with an x86_64 slice runs through the x86_64 path.
///
/// # Safety
///
/// `path` a C string.
pub unsafe fn m32_is_i386(path: *const c_char) -> i32 {
    // SAFETY: per the contract.
    i32::from(slices(unsafe { cstr_bytes(path) }) == 1)
}

fn uleb(p: &mut &[u8]) -> u64 {
    let (mut v, mut shift) = (0u64, 0);
    while let Some((&b, rest)) = p.split_first() {
        *p = rest;
        if shift < 64 {
            v |= u64::from(b & 0x7f) << shift;
        }
        shift += 7;
        if b & 0x80 == 0 {
            break;
        }
    }
    v
}

fn sleb(p: &mut &[u8]) -> i64 {
    let (mut v, mut shift, mut b) = (0i64, 0, 0u8);
    while let Some((&next, rest)) = p.split_first() {
        b = next;
        *p = rest;
        if shift < 64 {
            v |= i64::from(b & 0x7f) << shift;
        }
        shift += 7;
        if b & 0x80 == 0 {
            break;
        }
    }
    if shift < 64 && b & 0x40 != 0 {
        v |= -(1i64 << shift);
    }
    v
}

fn seg_addr(img: &M32Image, seg: u32, off: u64) -> u32 {
    if seg >= img.nseg as u32 {
        return 0;
    }
    (u64::from(img.seg[seg as usize].vmaddr) + i64::from(img.slide) as u64 + off) as u32
}

fn opcodes(img: &M32Image, off: u32, size: u32) -> &'static [u8] {
    file_bytes(img)
        .get(off as usize..off as usize + size as usize)
        .unwrap_or_default()
}

fn rebase(img: &M32Image) {
    if img.slide == 0 || img.rebase_size == 0 {
        return;
    }
    let mut p = opcodes(img, img.rebase_off, img.rebase_size);
    let (mut seg, mut off) = (0u32, 0u64);
    let one = |seg: u32, off: &mut u64| {
        let a = seg_addr(img, seg, *off);
        if a != 0 {
            m32_wr(a, m32_rd(a).wrapping_add(img.slide as u32));
        }
        *off += 4;
    };
    while let Some((&b, rest)) = p.split_first() {
        p = rest;
        let (op, imm) = (b & REBASE_OPCODE_MASK, b & IMMEDIATE_MASK);
        match op {
            0x00 => break, // done
            0x10 => {}     // set type: POINTER and TEXT_ABSOLUTE32 both add the slide to a 32-bit word
            0x20 => {
                seg = imm.into();
                off = uleb(&mut p);
            }
            0x30 => off = off.wrapping_add(uleb(&mut p)),
            0x40 => off += u64::from(imm) * 4,
            0x50 => (0..imm).for_each(|_| one(seg, &mut off)),
            0x60 => (0..uleb(&mut p)).for_each(|_| one(seg, &mut off)),
            0x70 => {
                one(seg, &mut off);
                off = off.wrapping_add(uleb(&mut p));
            }
            0x80 => {
                let (n, skip) = (uleb(&mut p), uleb(&mut p));
                for _ in 0..n {
                    one(seg, &mut off);
                    off = off.wrapping_add(skip);
                }
            }
            _ => {
                diag!("ocerz: m32: {}: unknown rebase opcode {op:#x}\n", lossy(m32_path(img)));
                break;
            }
        }
    }
}

/// The first definition of a weak symbol among the loaded images, the main executable first.
fn weak_definition(name: &[u8]) -> u32 {
    m32_images()
        .map(|img| lookup_in(img, name, 0))
        .find(|&v| v != 0)
        .unwrap_or(0)
}

/// bind, weak bind and lazy bind share one walker; lazy streams keep going after each DONE.
fn bind_stream(img: &M32Image, boff: u32, bsize: u32, lazy: bool, weak_stream: bool) -> i32 {
    if bsize == 0 {
        return 0;
    }
    let mut p = opcodes(img, boff, bsize);
    let (mut ordinal, mut kind, mut flags, mut bad) = (0i32, BIND_TYPE_POINTER, 0u8, 0);
    let mut name: &[u8] = b"";
    // the last weak symbol looked up, and its definition: one lookup per symbol
    let mut weak: Option<(&[u8], u32)> = None;
    let mut addend = 0i64;
    let (mut seg, mut off) = (0u32, 0u64);
    macro_rules! bind_one {
        () => {{
            let a = seg_addr(img, seg, off);
            if weak_stream {
                // dyld coalesces a weak symbol to its first definition in load order
                let w = match weak {
                    Some((n, w)) if core::ptr::eq(n, name) => w,
                    _ => {
                        let w = weak_definition(name);
                        weak = Some((name, w));
                        w
                    }
                };
                if a != 0 && w != 0 {
                    let v = w.wrapping_add(addend as u32);
                    m32_wr(
                        a,
                        if kind == BIND_TYPE_TEXT_PCREL32 {
                            v.wrapping_sub(a + 4)
                        } else {
                            v
                        },
                    );
                }
            } else {
                let weak_import = flags & BIND_SYMBOL_FLAGS_WEAK_IMPORT != 0;
                let v = resolve(img, ordinal, name, weak_import);
                if v == 0 && !weak_import {
                    bad += 1;
                }
                if a != 0 {
                    if kind == BIND_TYPE_TEXT_PCREL32 {
                        m32_wr(a, v.wrapping_add(addend as u32).wrapping_sub(a + 4));
                    } else {
                        m32_wr(a, if v != 0 { v.wrapping_add(addend as u32) } else { 0 });
                    }
                }
            }
            off += 4;
        }};
    }
    while let Some((&b, rest)) = p.split_first() {
        p = rest;
        let (op, imm) = (b & BIND_OPCODE_MASK, b & IMMEDIATE_MASK);
        match op {
            0x00 => {
                if !lazy {
                    break;
                }
            }
            0x10 => ordinal = imm.into(),
            0x20 => ordinal = uleb(&mut p) as i32,
            0x30 => {
                ordinal = if imm != 0 {
                    i32::from((BIND_OPCODE_MASK | imm) as i8)
                } else {
                    0
                }
            }
            0x40 => {
                flags = imm;
                let n = p.iter().position(|&c| c == 0).unwrap_or(p.len());
                name = &p[..n];
                p = p.get(n + 1..).unwrap_or_default();
            }
            0x50 => kind = imm,
            0x60 => addend = sleb(&mut p),
            0x70 => {
                seg = imm.into();
                off = uleb(&mut p);
            }
            0x80 => off = off.wrapping_add(uleb(&mut p)),
            0x90 => bind_one!(),
            0xa0 => {
                bind_one!();
                off = off.wrapping_add(uleb(&mut p));
            }
            0xb0 => {
                bind_one!();
                off += u64::from(imm) * 4;
            }
            0xc0 => {
                let (n, skip) = (uleb(&mut p), uleb(&mut p));
                for _ in 0..n {
                    bind_one!();
                    off = off.wrapping_add(skip);
                }
            }
            _ => {
                diag!("ocerz: m32: {}: unknown bind opcode {op:#x}\n", lossy(m32_path(img)));
                break;
            }
        }
    }
    bad
}

/// Parse the load commands of a slice already in memory.
fn parse(img: &mut M32Image) -> bool {
    let f = file_bytes(img);
    if f.len() < 28 || le32(f, 0) != MH_MAGIC {
        return false;
    }
    img.filetype = le32(f, 12);
    let (ncmds, sizeofcmds) = (le32(f, 16), le32(f, 20) as usize);
    let lend = 28 + sizeofcmds;
    if lend > f.len() {
        return false;
    }
    let mut lc = 28;
    for _ in 0..ncmds {
        if lc + 8 > lend {
            break;
        }
        let (cmd, size) = (le32(f, lc), le32(f, lc + 4) as usize);
        if size < 8 || lc + size > lend {
            return false;
        }
        let word = |at: usize| le32(f, lc + at);
        let string = || text_at(f, lc + word(8) as usize);
        match cmd {
            LC_SEGMENT => {
                if img.nseg >= M32_MAX_SEGS as i32 {
                    return false;
                }
                let s = &mut img.seg[img.nseg as usize];
                img.nseg += 1;
                cbuf_set(&mut s.name, text_at(&f[..lc + 24], lc + 8));
                s.vmaddr = word(24);
                s.vmsize = word(28);
                s.fileoff = word(32);
                s.filesize = word(36);
                s.initprot = word(44);
                for k in 0..word(48) as usize {
                    if img.nsect >= M32_MAX_SECTS as i32 {
                        break;
                    }
                    let sc = lc + 56 + k * 68;
                    if sc + 68 > f.len() {
                        break;
                    }
                    let t = &mut img.sect[img.nsect as usize];
                    img.nsect += 1;
                    cbuf_set(&mut t.name, text_at(&f[..sc + 16], sc));
                    cbuf_set(&mut t.seg, text_at(&f[..sc + 32], sc + 16));
                    t.addr = le32(f, sc + 32);
                    t.size = le32(f, sc + 36);
                    t.offset = le32(f, sc + 40);
                    t.flags = le32(f, sc + 56);
                    t.reserved1 = le32(f, sc + 60);
                    t.reserved2 = le32(f, sc + 64);
                }
            }
            LC_DYSYMTAB => {
                img.indirectsymoff = word(56);
                img.nindirectsyms = word(60);
                img.extreloff = word(64);
                img.nextrel = word(68);
                img.locreloff = word(72);
                img.nlocrel = word(76);
            }
            LC_DYLD_INFO | LC_DYLD_INFO_ONLY => {
                img.has_dyld_info = 1;
                img.rebase_off = word(8);
                img.rebase_size = word(12);
                img.bind_off = word(16);
                img.bind_size = word(20);
                img.weak_off = word(24);
                img.weak_size = word(28);
                img.lazy_off = word(32);
                img.lazy_size = word(36);
                img.export_off = word(40);
                img.export_size = word(44);
            }
            LC_SYMTAB => {
                img.symoff = word(8);
                img.nsyms = word(12);
                img.stroff = word(16);
                img.strsize = word(20);
            }
            LC_MAIN => {
                img.entry_main_off = word(8);
                img.has_main = 1;
            }
            LC_UNIXTHREAD => {
                if word(8) == 1 {
                    // x86_THREAD_STATE32
                    img.entry_thread = word(16 + 40);
                }
            }
            LC_LOAD_DYLINKER => img.has_dylinker = 1,
            LC_ID_DYLIB => cbuf_set(&mut img.install_name, string()),
            LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB | LC_LOAD_UPWARD_DYLIB | LC_LAZY_LOAD_DYLIB => {
                if img.ndeps >= M32_MAX_DEPS as i32 {
                    return false;
                }
                let i = img.ndeps as usize;
                img.dep_weak[i] = i32::from(cmd == LC_LOAD_WEAK_DYLIB);
                img.dep_reexport[i] = i32::from(cmd == LC_REEXPORT_DYLIB);
                img.deps[i] = cpath(string()).into_raw();
                img.ndeps += 1;
            }
            LC_RPATH => {
                if img.nrpath < M32_MAX_RPATHS as i32 {
                    img.rpath[img.nrpath as usize] = cpath(string()).into_raw();
                    img.nrpath += 1;
                }
            }
            _ => {}
        }
        lc += size;
    }
    true
}

/// A segment with something to map: not __PAGEZERO.
fn mapped_segments(img: &M32Image) -> impl Iterator<Item = &crate::m32_image::M32Seg> {
    img.seg[..img.nseg as usize]
        .iter()
        .filter(|s| s.vmsize != 0 && (s.filesize != 0 || s.initprot != 0))
}

fn extent(img: &M32Image) -> (u32, u32) {
    mapped_segments(img).fold((u32::MAX, 0), |(lo, hi), s| {
        (lo.min(s.vmaddr), hi.max(s.vmaddr.wrapping_add(s.vmsize)))
    })
}

/// Map the image's segments into the window: at their own addresses (`want_fixed`) or wherever there is room.
fn map(img: &mut M32Image, want_fixed: bool) -> bool {
    let (lo, hi) = extent(img);
    if lo >= hi {
        return false;
    }
    let span = (hi - lo).wrapping_add(0x3fff) & !0x3fff;
    if want_fixed {
        // host pages are 16 KB: a program linked at 0x1000 also gets guest page 0 (a NULL read sees zeros)
        let flo = lo & !0x3fff;
        let fspan = (hi - flo).wrapping_add(0x3fff) & !0x3fff;
        if crate::mem::map_fixed(flo.into(), fspan.into(), libc::PROT_READ | libc::PROT_WRITE) != OK {
            return false;
        }
        img.slide = 0;
    } else {
        let base = crate::m32_mem::m32_map(span.into());
        if base == 0 {
            return false;
        }
        img.slide = base.wrapping_sub(lo) as i32;
    }
    img.lo = lo.wrapping_add(img.slide as u32);
    img.hi = hi.wrapping_add(img.slide as u32);
    let f = file_bytes(img);
    let mut base = img.base;
    for s in mapped_segments(img) {
        let Some(bytes) = f.get(s.fileoff as usize..s.fileoff as usize + s.filesize as usize) else {
            return false;
        };
        let at = s.vmaddr.wrapping_add(img.slide as u32);
        // SAFETY: the pages just mapped for the image.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), m32_h(at).cast(), bytes.len()) };
        if s.fileoff == 0 && s.filesize != 0 {
            base = at;
        }
    }
    img.base = base;
    true
}

fn name_matches(field: &[c_char; 17], name: &[u8]) -> bool {
    // SAFETY: the field holds a C string.
    let field = unsafe { cstr_bytes(field.as_ptr()) };
    field == &name[..name.len().min(16)]
}

fn section<'a>(img: &'a M32Image, seg: &[u8], sect: &[u8]) -> Option<&'a M32Sect> {
    img.sect[..img.nsect as usize]
        .iter()
        .find(|s| name_matches(&s.seg, seg) && name_matches(&s.name, sect))
}

/// Port of C `m32_section` (src/m32_dyld.c): the section of that name, or null.
///
/// # Safety
///
/// `img` a loaded image, the names C strings.
pub unsafe fn m32_section(img: *const M32Image, seg: *const c_char, sect: *const c_char) -> *const M32Sect {
    // SAFETY: per the contract.
    unsafe { section(&*img, cstr_bytes(seg), cstr_bytes(sect)).map_or(core::ptr::null(), core::ptr::from_ref) }
}

/// An entry of the symbol table: (name offset, type, value).
fn nlist(img: &M32Image, i: u32) -> (u32, u8, u32) {
    let f = file_bytes(img);
    let at = (img.symoff as usize).saturating_add(i as usize * 12);
    (le32(f, at), f.get(at + 4).copied().unwrap_or(0), le32(f, at + 8))
}

fn symbol_name(img: &M32Image, strx: u32) -> &'static [u8] {
    text_at(file_bytes(img), (img.stroff as usize).saturating_add(strx as usize))
}

fn defined_ext(kind: u8) -> bool {
    kind & N_TYPE == N_SECT && kind & N_EXT != 0
}

fn sym_hash(s: &[u8]) -> u32 {
    s.iter()
        .fold(2_166_136_261, |h, &c| (h ^ u32::from(c)).wrapping_mul(16_777_619))
}

/// An image without an export trie is looked up in its symbol table: hash its external definitions by name once,
/// before the image is published.  Linear probing in symbol table order finds the first definition of a name first, as
/// the scan it replaces did.
fn index_symbols(img: &mut M32Image) {
    if img.export_size != 0 || img.nsyms == 0 {
        return;
    }
    let wanted = |&i: &u32| {
        let (strx, kind, _) = nlist(img, i);
        defined_ext(kind) && strx < img.strsize
    };
    let found: Vec<u32> = (0..img.nsyms).filter(wanted).collect();
    let mut cap = 64usize;
    while cap < found.len() * 2 {
        cap <<= 1;
    }
    let mut t = vec![0u32; cap];
    for i in found {
        let mut h = sym_hash(symbol_name(img, nlist(img, i).0)) as usize & (cap - 1);
        while t[h] != 0 {
            h = (h + 1) & (cap - 1);
        }
        t[h] = i + 1;
    }
    img.symhash = Box::leak(t.into_boxed_slice()).as_mut_ptr();
    img.symhash_mask = cap as u32 - 1;
}

fn image_of(buf: &'static [u8], path: &[u8], slide: i32) -> &'static mut M32Image {
    let img = Box::leak(Box::new(M32Image::default()));
    img.buf = buf.as_ptr().cast_mut();
    img.file = buf.as_ptr();
    img.flen = buf.len();
    img.slide = slide;
    cbuf_set(&mut img.path, path);
    cbuf_set(&mut img.install_name, path);
    img
}

fn finish_entries(img: &mut M32Image) {
    if img.has_main != 0 {
        img.entry_main = img.base.wrapping_add(img.entry_main_off); // entryoff counts from the mach header
    }
    if img.entry_thread != 0 {
        img.entry_thread = img.entry_thread.wrapping_add(img.slide as u32);
    }
    index_symbols(img);
}

/// Load an i386 image from `path`.  The main executable maps at its own addresses.
fn image_load(path: &[u8], is_main: bool) -> Option<&'static mut M32Image> {
    let buf = std::fs::read(OsStr::from_bytes(path)).ok().filter(|b| !b.is_empty());
    let found = buf.as_deref().and_then(slice_i386);
    let (Some(buf), Some((off, len))) = (buf.as_ref(), found) else {
        let why = if buf.is_some() { "no i386 slice" } else { "cannot read" };
        diag!("ocerz: m32: {}: {why}\n", lossy(path));
        return None;
    };
    let file: &'static [u8] = &Box::leak(buf.clone().into_boxed_slice())[off..off + len];
    let img = image_of(file, path, 0);
    if !parse(img) || !map(img, is_main) {
        diag!("ocerz: m32: {}: cannot map the image\n", lossy(path));
        return None;
    }
    img.runtime_cxx = runtime_libstdcxx(path).into();
    finish_entries(img);
    let (lo, hi, slide) = (img.lo, img.hi, img.slide);
    let at: *mut M32Image = img;
    // SAFETY: the image is immortal.
    push_image(unsafe { &mut *at });
    static LOG: LazyLock<bool> =
        LazyLock::new(|| getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(6).any(|w| w == b"images")));
    if *LOG {
        diag!(
            "ocerz: m32: image {lo:#x}-{hi:#x} slide {:#x} {}\n",
            slide as u32,
            lossy(path)
        );
    }
    // SAFETY: as above.
    Some(unsafe { &mut *at })
}

/// Port of C `m32_image_load` (src/m32_dyld.c).
///
/// # Safety
///
/// `path` a C string.
pub unsafe fn m32_image_load(path: *const c_char, is_main: i32) -> *mut M32Image {
    // SAFETY: per the contract.
    image_load(unsafe { cstr_bytes(path) }, is_main != 0).map_or(core::ptr::null_mut(), core::ptr::from_mut)
}

// ---- images without dyld info (linked for 10.5 and older, or by tools that never switched) ----
// Local relocations slide 32-bit words (r_address counts from the first segment on i386); indirect symbols fill the
// non-lazy and lazy pointer tables and patch __IMPORT,__jump_table stubs into jmp rel32.

fn legacy_ordinal(n_desc: u16) -> i32 {
    match (n_desc >> 8) & 0xff {
        0 => BIND_SPECIAL_DYLIB_SELF,
        0xff => BIND_SPECIAL_DYLIB_MAIN_EXECUTABLE,
        0xfe => BIND_SPECIAL_DYLIB_FLAT_LOOKUP,
        n => n.into(),
    }
}

/// The address an import by symbol table index stands for, and whether it is weak.
fn legacy_symbol(img: &M32Image, symidx: u32) -> (u32, bool) {
    if symidx >= img.nsyms {
        return (0, false);
    }
    let (strx, kind, value) = nlist(img, symidx);
    let f = file_bytes(img);
    let desc = (le32(f, img.symoff as usize + symidx as usize * 12 + 4) >> 16) as u16;
    let name = if strx < img.strsize {
        symbol_name(img, strx)
    } else {
        b""
    };
    let weak = desc & N_WEAK_REF != 0;
    if kind & N_TYPE == N_SECT {
        // defined here: its own address
        return (value.wrapping_add(img.slide as u32), weak);
    }
    // an image linked with -flat_namespace (no MH_TWOLEVEL: Wesnoth's GLib and Pango) records no library for an
    // import; dyld looks each one up in every image, then the system, which a two-level ordinal of 0 would not
    let ordinal = if le32(f, 24) & MH_TWOLEVEL != 0 {
        legacy_ordinal(desc)
    } else {
        BIND_SPECIAL_DYLIB_FLAT_LOOKUP
    };
    (resolve(img, ordinal, name, weak), weak)
}

fn legacy_fixups(img: &M32Image) -> i32 {
    let f = file_bytes(img);
    let mut reloc_base = if img.nseg != 0 { img.seg[0].vmaddr } else { 0 };
    if img.nseg != 0 && img.seg[0].vmsize == 0 && img.nseg > 1 {
        reloc_base = img.seg[1].vmaddr; // skip __PAGEZERO
    }
    let slide = img.slide as u32;
    let slide_word = |a: u32, by: u32| m32_wr(a, m32_rd(a).wrapping_add(by));
    for i in 0..if slide != 0 { img.nlocrel } else { 0 } {
        let r = img.locreloff as usize + i as usize * 8;
        let (w0, w1) = (le32(f, r), le32(f, r + 4));
        let (addr, len) = if w0 & 0x8000_0000 != 0 {
            (w0 & 0x00ff_ffff, (w0 >> 28) & 3) // scattered: r_address 24 bits, r_length at bits 28-29
        } else {
            if (w1 >> 24) & 1 != 0 {
                continue; // pc-relative: unchanged by a slide
            }
            (w0, (w1 >> 25) & 3)
        };
        if len == 2 {
            slide_word(reloc_base.wrapping_add(addr).wrapping_add(slide), slide);
        }
    }
    let mut bad = 0;
    // external relocations: a symbol's address plus the addend in place
    for i in 0..img.nextrel {
        let r = img.extreloff as usize + i as usize * 8;
        let (w0, w1) = (le32(f, r), le32(f, r + 4));
        if w0 & 0x8000_0000 != 0 || (w1 >> 27) & 1 == 0 || (w1 >> 25) & 3 != 2 {
            continue;
        }
        let (v, weak) = legacy_symbol(img, w1 & 0x00ff_ffff);
        if v == 0 && !weak {
            bad += 1;
        }
        slide_word(reloc_base.wrapping_add(w0).wrapping_add(slide), v);
    }
    for sc in &img.sect[..img.nsect as usize] {
        let kind = sc.flags & SECTION_TYPE;
        let stride = if kind == S_NON_LAZY_SYMBOL_POINTERS || kind == S_LAZY_SYMBOL_POINTERS {
            4
        } else if kind == S_SYMBOL_STUBS && sc.flags & S_ATTR_SELF_MODIFYING_CODE != 0 && sc.reserved2 == 5 {
            5
        } else {
            continue;
        };
        for j in 0..sc.size / stride {
            let n = sc.reserved1.wrapping_add(j);
            let a = sc.addr.wrapping_add(slide).wrapping_add(j * stride);
            if n >= img.nindirectsyms {
                break;
            }
            let symidx = le32(f, img.indirectsymoff as usize + n as usize * 4);
            if symidx & INDIRECT_SYMBOL_ABS != 0 {
                continue;
            }
            if symidx & INDIRECT_SYMBOL_LOCAL != 0 {
                if stride == 4 {
                    slide_word(a, slide);
                }
                continue;
            }
            let (v, weak) = legacy_symbol(img, symidx);
            if v == 0 && !weak {
                bad += 1;
            }
            if stride == 4 {
                m32_wr(a, v);
            } else {
                let rel = v.wrapping_sub(a + 5).to_le_bytes();
                let jmp = [0xe9, rel[0], rel[1], rel[2], rel[3]];
                // SAFETY: the image's own jump table, still writable.
                unsafe { core::ptr::copy_nonoverlapping(jmp.as_ptr(), m32_h(a).cast(), jmp.len()) };
            }
        }
    }
    bad
}

/// Each segment gets its own protection once fixups have written it (map() made all of them read-write).  The JIT
/// write-protects a host page while it holds translations of code it believes writable, so a __TEXT left writable
/// sharing a 16 KB host page with __DATA (i386 segments are 4 KB aligned) had every data store there fault and throw
/// the page's translations away, and a lock-prefixed store racing that from another thread killed the process.
fn protect_segments(img: &M32Image) {
    for g in mapped_segments(img) {
        let at = g.vmaddr.wrapping_add(img.slide as u32);
        crate::mem::protect(
            at.into(),
            u64::from(g.vmsize.wrapping_add(0xfff) & !0xfff),
            (g.initprot & 7) as i32,
        );
    }
}

/// An export answered by one of this module's handlers.
fn special(name: &CStr, f: unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32) -> u32 {
    // SAFETY: a C string.
    unsafe { crate::m32_bridge::m32_export_special(name.as_ptr(), Some(f)) }
}

/// An image linked for Mac OS X 10.4 or earlier reaches dyld through its __DATA,__dyld section: the first word is the
/// lazy binding helper and the second _dyld_func_lookup, at the fixed addresses dyld had then (0x8fe01000 and
/// 0x8fe01008), which nothing maps any more.  They point at m32's own.
fn dyld_section(img: &M32Image) {
    let Some(s) = section(img, b"__DATA", b"__dyld").filter(|s| s.size >= 8) else {
        return;
    };
    let at = s.addr.wrapping_add(img.slide as u32);
    m32_wr(at, special(c"dyld_stub_binding_helper", sp_stub_binding_helper));
    m32_wr(at + 4, special(c"__dyld_func_lookup", sp_dyld_func_lookup));
}

/// Apply rebases and every bind of one image; returns the number of required imports left unresolved.
fn image_fixup(img: &mut M32Image) -> i32 {
    dyld_section(img);
    let legacy = img.has_dyld_info == 0;
    let mut bad;
    if legacy {
        bad = legacy_fixups(img);
    } else {
        rebase(img);
        bad = bind_stream(img, img.bind_off, img.bind_size, false, false);
        bad += bind_stream(img, img.lazy_off, img.lazy_size, true, false);
        bind_stream(img, img.weak_off, img.weak_size, false, true);
    }
    let p: *mut M32Image = img;
    // SAFETY: the image is loaded and its segments still writable.
    unsafe {
        if !legacy {
            crate::m32_fstream::m32_fstream_fixup(p);
        }
        crate::m32_cf::m32_cf_alias_strings(p);
        crate::m32_thread::m32_tlv_register(p);
        crate::m32_objc::m32_objc_load(p);
    }
    protect_segments(img);
    bad
}

/// Port of C `m32_image_fixup` (src/m32_dyld.c).
///
/// # Safety
///
/// `img` a loaded image not yet fixed up.
pub unsafe fn m32_image_fixup(img: *mut M32Image) -> i32 {
    // SAFETY: per the contract.
    image_fixup(unsafe { &mut *img })
}

// ---- guest dylibs ----

static G_EXE_DIR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn exe_dir() -> Vec<u8> {
    lock(&G_EXE_DIR).clone()
}

fn join(dir: &[u8], leaf: &[u8]) -> Vec<u8> {
    [dir, b"/", leaf].concat()
}

fn parent(p: &[u8]) -> &[u8] {
    p.iter().rposition(|&c| c == b'/').map_or(p, |i| &p[..i])
}

fn leaf_of(p: &[u8]) -> Option<&[u8]> {
    p.iter().rposition(|&c| c == b'/').map(|i| &p[i + 1..])
}

fn realpath(p: &[u8]) -> Option<Vec<u8>> {
    std::fs::canonicalize(OsStr::from_bytes(p))
        .ok()
        .map(|p| p.into_os_string().into_vec())
}

fn file_exists(p: &[u8]) -> bool {
    std::fs::metadata(OsStr::from_bytes(p)).is_ok_and(|m| m.is_file())
}

fn dir_exists(p: &[u8]) -> bool {
    std::fs::metadata(OsStr::from_bytes(p)).is_ok_and(|m| m.is_dir())
}

fn env_bytes(name: &CStr) -> Option<&'static [u8]> {
    getenv(name).map(CStr::to_bytes)
}

/// The directory ocerz itself is in, where a release keeps runtime/ and tools/.
fn ocerz_dir() -> Option<Vec<u8>> {
    let exe = std::env::current_exe().and_then(std::fs::canonicalize).ok()?;
    Some(exe.parent()?.as_os_str().as_bytes().to_vec())
}

/// The i386 runtime: runtime/guest32 beside ocerz, or else the installer's in ~/.aarchx.  AArchX.zip's app carries an
/// ocerz of its own and no 32-bit runtime, which no release carries; the runtime one fetch put in ~/.aarchx serves
/// that copy too.  GRID 2 run through the app found no libstdc++, took 0 from ___cxa_guard_acquire and used a static
/// it had never constructed.
fn guest32_root() -> &'static [u8] {
    static ROOT: LazyLock<Vec<u8>> = LazyLock::new(|| {
        if let Some(env) = env_bytes(c"OCERZ_GUEST32_ROOT").filter(|e| !e.is_empty()) {
            return env.to_vec();
        }
        let mut root = ocerz_dir().map_or(Vec::new(), |d| join(&d, b"runtime/guest32"));
        if let Some(home) = env_bytes(c"HOME").filter(|h| !h.is_empty()) {
            if root.is_empty() || !std::path::Path::new(OsStr::from_bytes(&root)).exists() {
                let alt = join(home, b".aarchx/runtime/guest32");
                if dir_exists(&alt) {
                    root = alt;
                }
            }
        }
        root
    });
    &ROOT
}

/// A C++ runtime only the i386 runtime has: macOS no longer ships one, and a bridged stand-in would answer every call
/// with 0 (an unresolved import), which is no C++ at all.
fn cxx_runtime_name(name: &[u8]) -> bool {
    matches!(
        name,
        b"/usr/lib/libstdc++.6.dylib" | b"/usr/lib/libc++.1.dylib" | b"/usr/lib/libc++abi.dylib"
    )
}

/// The runtime's libstdc++ (tools/fetch_guest32_cxx.sh), which m32_fstream.rs gives Apple's file streams: the file the
/// runtime's /usr/lib name leads to, a symlink into MacPorts' layout since the fetch needs no Xcode tools (an image's
/// path is its real path), or the name itself as older fetches wrote it.
fn runtime_libstdcxx(path: &[u8]) -> bool {
    let root = guest32_root();
    let want = [root, b"/usr/lib/libstdc++.6.dylib"].concat();
    !root.is_empty() && (path == want || realpath(&want).is_some_and(|real| real == path))
}

/// fontconfig from runtime/guest32 (tools/fetch_guest32_x11.sh) looks for /opt/local/etc/fonts/fonts.conf, where it was
/// built; the fonts.conf installed beside it names the Mac's font folders, and is the one used unless the user named
/// another.
pub fn m32_fontconfig_default() {
    let root = guest32_root();
    if root.is_empty() || getenv(c"FONTCONFIG_FILE").is_some() {
        return;
    }
    let conf = cpath(&[root, b"/usr/X11R6/etc/fonts/fonts.conf"].concat());
    // SAFETY: C strings, before the guest runs.
    unsafe {
        if libc::access(conf.as_ptr(), libc::R_OK) == 0 {
            libc::setenv(c"FONTCONFIG_FILE".as_ptr(), conf.as_ptr(), 0);
        }
    }
}

/// An LC_RPATH entry, a directory: @executable_path and @loader_path expanded as text.  Resolving files only, a
/// directory rpath (Adium's @executable_path/../Frameworks) came back unexpanded, so no @rpath library of it was found.
fn rpath_dir(img: &M32Image, rp: &[u8]) -> Vec<u8> {
    if let Some(rest) = rp.strip_prefix(b"@executable_path/") {
        join(&exe_dir(), rest)
    } else if let Some(rest) = rp.strip_prefix(b"@loader_path/") {
        join(parent(m32_path(img)), rest)
    } else {
        rp.to_vec()
    }
}

/// The entries of a colon-separated list.
fn path_list(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|&c| c == b':').filter(|d| !d.is_empty())
}

/// A leaf name alone, as DarkPlaces asks for zlib ("libz.dylib"), is looked for as dyld looks: in
/// DYLD_FALLBACK_LIBRARY_PATH, by default ~/lib, /usr/local/lib and /usr/lib.  An i386 image there is the guest's; one
/// in /usr/lib is our runtime's (runtime/guest32) or else a system library, bridged, if the host has it.  Nexuiz found
/// no zlib and read none of its data.  So is the leaf of a library that is not where its path says, as dyld falls back:
/// LinCity-NG's Mac build links libiconv, libz, libstdc++, libgcc_s and even libSystem from its own Frameworks, which
/// it does not carry, and ran on the ones in /usr/lib.
fn fallback_path(name: &[u8]) -> Option<Vec<u8>> {
    let default = [env_bytes(c"HOME").unwrap_or_default(), b"/lib:/usr/local/lib:/usr/lib"].concat();
    let list = env_bytes(c"DYLD_FALLBACK_LIBRARY_PATH")
        .filter(|f| !f.is_empty())
        .unwrap_or(&default);
    for d in path_list(list) {
        let cand = join(d, name);
        if cand.starts_with(b"/usr/lib/") {
            let root = guest32_root();
            let ours = [root, &cand].concat();
            if !root.is_empty() && file_exists(&ours) {
                if let Some(real) = realpath(&ours) {
                    return Some(real);
                }
            }
            // SAFETY: a C string.
            if !unsafe { libc::dlopen(cpath(&cand).as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) }.is_null() {
                return Some(Vec::new()); // a system library
            }
        } else if file_exists(&cand) && slices(&cand) & 1 != 0 {
            if let Some(real) = realpath(&cand) {
                return Some(real);
            }
        }
    }
    None
}

/// Expand @executable_path, @loader_path and @rpath; empty when the name is a system library, `None` when it is not
/// found.
fn resolve_path(loader: Option<&M32Image>, name: &[u8]) -> Option<Vec<u8>> {
    let found = |p: &[u8]| file_exists(p).then(|| realpath(p)).flatten();
    // as dyld does, a library's leaf name in the DYLD_LIBRARY_PATH directories first (Valve's hl2.sh points it at the
    // game's bin); only an i386 image counts, so the host's own libraries on that path are passed over
    let leaf = leaf_of(name).or_else(|| (name.first() != Some(&b'@')).then_some(name)); // or a leaf name alone
    if let (Some(dl), Some(leaf)) = (env_bytes(c"DYLD_LIBRARY_PATH"), leaf) {
        for d in path_list(dl) {
            let cand = join(d, leaf);
            if file_exists(&cand) && slices(&cand) & 1 != 0 {
                if let Some(real) = realpath(&cand) {
                    return Some(real);
                }
            }
        }
    }
    let buf;
    if let Some(rest) = name.strip_prefix(b"@executable_path/") {
        buf = join(&exe_dir(), rest);
    } else if let (Some(rest), Some(loader)) = (name.strip_prefix(b"@loader_path/"), loader) {
        buf = join(parent(m32_path(loader)), rest);
    } else if let Some(rest) = name.strip_prefix(b"@rpath/") {
        let main = m32_image(0);
        for img in [loader, main.as_deref()].into_iter().flatten() {
            for i in 0..img.nrpath as usize {
                // SAFETY: the image's rpath strings.
                let rp = rpath_dir(img, unsafe { own(img.rpath[i]) });
                if let Some(real) = found(&join(&rp, rest)) {
                    return Some(real);
                }
            }
        }
        // An image already loaded under exactly that install name is the one, as dyld reuses it: Wine's ntdll.dll.so
        // names @rpath/libwine.1.dylib and has no rpath that finds it, and the loader chain whose rpaths would
        // (libwine's own, wine's) is not the one m32 searches
        // SAFETY: the images' install names.
        let loaded = m32_images().find(|i| unsafe { own(i.install_name.as_ptr()) } == name);
        return loaded.map(|i| m32_path(i).to_vec());
    } else {
        let ours = [guest32_root(), name].concat(); // our i386 runtime (libstdc++, libgcc_s)
        if name.first() == Some(&b'/') {
            if let Some(real) = found(&ours) {
                return Some(real);
            }
        }
        if name.starts_with(b"/usr/lib/") || name.starts_with(b"/System/") {
            return Some(Vec::new()); // a system library: bridged
        }
        buf = name.to_vec();
    }
    if let Some(real) = found(&buf) {
        return Some(real);
    }
    if !name.contains(&b'/') && name.first() != Some(&b'@') {
        return fallback_path(name);
    }
    leaf.filter(|l| !l.is_empty()).and_then(fallback_path)
}

/// Port of C `m32_resolve_path` (src/m32_dyld.c): 0 with `out` filled, empty for a system library, or -1.
///
/// # Safety
///
/// `loader` null or a loaded image, `name` a C string, `out` writable for `outlen` bytes.
pub unsafe fn m32_resolve_path(loader: *const M32Image, name: *const c_char, out: *mut c_char, outlen: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let found = resolve_path(loader.as_ref(), cstr_bytes(name));
        let text = found.as_deref().unwrap_or_default();
        if outlen > 0 {
            let n = text.len().min(outlen - 1);
            core::ptr::copy_nonoverlapping(text.as_ptr().cast(), out, n);
            *out.add(n) = 0;
        }
        if found.is_some() { 0 } else { -1 }
    }
}

fn find_loaded(path: &[u8]) -> Option<&'static mut M32Image> {
    m32_images().find(|i| m32_path(i) == path)
}

/// A program's own OpenAL library is the system's.  A bundled one (SuperTuxKart's is Apple's old open-source OpenAL)
/// mixes as i386 code, crossing into an AUGraph and called back into the guest for every buffer; the OpenAL macOS
/// ships is the same C API, crossed like any other library, and mixes natively (AssaultCube plays through it).  A
/// bundled libopenal*.dylib or OpenAL.framework becomes it (OCERZ_NO_M32_SYSTEM_OPENAL=1 loads the program's own).
const SYSTEM_OPENAL: &CStr = c"/System/Library/Frameworks/OpenAL.framework/Versions/A/OpenAL";

fn bundled_openal(path: &[u8]) -> bool {
    !env_set!(c"OCERZ_NO_M32_SYSTEM_OPENAL")
        && leaf_of(path)
            .is_some_and(|base| base.starts_with(b"libopenal") || path.windows(18).any(|w| w == b"/OpenAL.framework/"))
}

/// Load every guest dependency of `img`, recursively; false when a required one is missing.
fn load_deps(img: &mut M32Image) -> bool {
    for i in 0..img.ndeps as usize {
        // SAFETY: the image's dependency names.
        let name = unsafe { own(img.deps[i]) };
        let Some(mut path) = resolve_path(Some(img), name) else {
            if img.dep_weak[i] != 0 {
                continue;
            }
            diag!("ocerz: m32: {}: cannot find {}\n", lossy(m32_path(img)), lossy(name));
            return false;
        };
        if !path.is_empty() && bundled_openal(&path) {
            img.deps[i] = SYSTEM_OPENAL.to_owned().into_raw();
            path.clear();
        }
        // SAFETY: as above.
        let name = unsafe { own(img.deps[i]) };
        if path.is_empty() && cxx_runtime_name(name) && img.dep_weak[i] == 0 {
            diag!(
                "ocerz: m32: {} needs {}, which only AArchX's 32-bit runtime provides, and it is not installed; fetch \
                 it (about 15 MB) with\nocerz: m32:   '{}/tools/fetch_guest32_cxx.sh' ~/.aarchx/runtime/guest32\n",
                lossy(m32_path(img)),
                lossy(name),
                lossy(&ocerz_dir().unwrap_or_else(|| b".".to_vec()))
            );
            return false;
        }
        if path.is_empty() {
            // system: open it now, so the classes of one used only for them (WebKit) exist
            // SAFETY: the name is a C string.
            unsafe { crate::bridge::bridge_host_library(img.deps[i]) };
            continue;
        }
        let d = match find_loaded(&path) {
            Some(d) => d,
            None => {
                let Some(d) = image_load(&path, false) else {
                    return false;
                };
                let at: *mut M32Image = d;
                // SAFETY: the image is immortal; its dependencies are loaded through this one reference.
                if !load_deps(unsafe { &mut *at }) {
                    return false;
                }
                // SAFETY: as above.
                unsafe { &mut *at }
            }
        };
        img.dep_img[i] = d;
    }
    true
}

// ---- exports of a guest image: the dyld-info trie, or the symbol table of an older image ----

/// # Safety
///
/// Nothing beyond the arguments being what they name.
fn export(lib: *const c_char, name: &[u8]) -> u32 {
    // SAFETY: C strings.
    unsafe { crate::m32_bridge::m32_export(lib, cpath(name).as_ptr()) }
}

/// The library an import of `img` by ordinal `ordinal` (from 1) names, resolved there.
fn from_dependency(img: &M32Image, ordinal: usize, name: &[u8], depth: u32) -> u32 {
    // SAFETY: a loaded image's dependency is immortal.
    match unsafe { img.dep_img[ordinal].as_ref() } {
        Some(d) => lookup_in(d, name, depth),
        None => export(img.deps[ordinal], name),
    }
}

fn trie_lookup(img: &M32Image, name: &[u8], depth: u32) -> u32 {
    let trie = opcodes(img, img.export_off, img.export_size);
    let mut s = name;
    let mut at = 0;
    // each step descends; a looping trie ends after as many steps as it has bytes
    for _ in 0..=trie.len() {
        let mut p = trie.get(at..).unwrap_or_default();
        if p.is_empty() {
            return 0;
        }
        let term = uleb(&mut p);
        let children = trie.len() - p.len() + term as usize;
        if s.is_empty() && term != 0 {
            let flags = uleb(&mut p);
            if flags & EXPORT_SYMBOL_FLAGS_REEXPORT != 0 {
                let ord = uleb(&mut p);
                let other = text_at(p, 0);
                if ord >= 1 && ord <= img.ndeps as u64 {
                    let want = if other.is_empty() { name } else { other };
                    return from_dependency(img, ord as usize - 1, want, depth + 1);
                }
                return 0;
            }
            let off = uleb(&mut p);
            if flags & EXPORT_SYMBOL_FLAGS_STUB_AND_RESOLVER != 0 {
                return 0; // ponytail: resolvers are not run; none of the i386 libraries we load has one
            }
            return if flags & EXPORT_SYMBOL_FLAGS_KIND_MASK == EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE {
                off as u32
            } else {
                img.base.wrapping_add(off as u32)
            };
        }
        let mut p = trie.get(children..).unwrap_or_default();
        let Some((&n, rest)) = p.split_first() else { return 0 };
        p = rest;
        let mut next = None;
        for _ in 0..n {
            if p.is_empty() {
                break;
            }
            let edge = text_at(p, 0);
            p = p.get(edge.len() + 1..).unwrap_or_default();
            let child = uleb(&mut p);
            if next.is_none() {
                if let Some(rest) = s.strip_prefix(edge) {
                    s = rest;
                    next = Some(child as usize);
                }
            }
        }
        let Some(next) = next else { return 0 };
        at = next;
    }
    0
}

fn nlist_lookup(img: &M32Image, name: &[u8]) -> u32 {
    let slid = |value: u32| value.wrapping_add(img.slide as u32);
    if !img.symhash.is_null() {
        // SAFETY: a table of `symhash_mask + 1` entries with room to spare.
        let t = unsafe { core::slice::from_raw_parts(img.symhash, img.symhash_mask as usize + 1) };
        let mut h = sym_hash(name) & img.symhash_mask;
        while t[h as usize] != 0 {
            let (strx, _, value) = nlist(img, t[h as usize] - 1);
            if symbol_name(img, strx) == name {
                return slid(value);
            }
            h = (h + 1) & img.symhash_mask;
        }
        return 0;
    }
    (0..img.nsyms)
        .map(|i| nlist(img, i))
        .find(|&(strx, kind, _)| defined_ext(kind) && strx < img.strsize && symbol_name(img, strx) == name)
        .map_or(0, |(_, _, value)| slid(value))
}

/// Whether `img` is a GCC support library (libgcc_*): our runtime's or one a program brings.
fn guest_libgcc(img: &M32Image) -> bool {
    leaf_of(m32_path(img)).is_some_and(|base| base.starts_with(b"libgcc_"))
}

/// Whether m32 has a handler of that name.
fn has_special(name: &[u8]) -> bool {
    // SAFETY: a C string.
    unsafe { crate::m32_libsystem::m32_special(cpath(name).as_ptr()) }.is_some()
}

fn lookup_in(img: &M32Image, name: &[u8], depth: u32) -> u32 {
    if depth > 8 {
        return 0;
    }
    // One unwinder for every frame: a program built with Apple's GCC imports _Unwind_Resume and the rest from
    // libgcc_s, which our runtime's GCC libraries answer with their own unwinder, while libstdc++'s throw goes through
    // m32's (m32_unwind.rs), and the two do not know each other's state: SuperTuxKart aborted inside libgcc's unwinder
    // after its first throw.  A libgcc_s the program bundles is the same: Pingus's found no frame to unwind its first
    // exception through and aborted.  GCC's arithmetic helpers stay where they are.
    if name.starts_with(b"__Unwind_") && guest_libgcc(img) && has_special(name) {
        return export(c"/usr/lib/libSystem.B.dylib".as_ptr(), name);
    }
    if img.runtime_cxx != 0 {
        // Apple's file streams
        let p = core::ptr::from_ref(img).cast_mut();
        // SAFETY: a loaded image and a C string.
        let f = unsafe { crate::m32_fstream::m32_fstream_symbol(p, cpath(name).as_ptr()) };
        if f != 0 {
            return f;
        }
    }
    let mut v = if img.export_size != 0 {
        trie_lookup(img, name, depth)
    } else {
        nlist_lookup(img, name)
    };
    let mut i = 0;
    while v == 0 && i < img.ndeps as usize {
        // LC_REEXPORT_DYLIB
        if img.dep_reexport[i] != 0 {
            v = from_dependency(img, i, name, depth + 1);
        }
        i += 1;
    }
    v
}

/// Port of C `m32_image_symbol` (src/m32_dyld.c): the address of an export of the image, or 0.
///
/// # Safety
///
/// `img` a loaded image, `name` a C string.
pub unsafe fn m32_image_symbol(img: *mut M32Image, name: *const c_char) -> u32 {
    // SAFETY: per the contract.
    unsafe { lookup_in(&*img, cstr_bytes(name), 0) }
}

/// Where an import of `img`, by two-level ordinal, comes from.
fn resolve(img: &M32Image, ordinal: i32, name: &[u8], weak_import: bool) -> u32 {
    // ___dso_handle, which old linkers left as an import, is the importing image's own header, as dyld answers it:
    // C++'s __cxa_atexit keys an image's destructors by it (Armagetron Advanced)
    if name == b"___dso_handle" {
        return img.base;
    }
    let mut lib: &[u8] = b"(flat)";
    let v = if ordinal > 0 && ordinal <= img.ndeps {
        // SAFETY: the image's dependency names.
        lib = unsafe { own(img.deps[ordinal as usize - 1]) };
        from_dependency(img, ordinal as usize - 1, name, 0)
    } else if ordinal == BIND_SPECIAL_DYLIB_SELF {
        lookup_in(img, name, 0)
    } else if ordinal == BIND_SPECIAL_DYLIB_MAIN_EXECUTABLE {
        m32_image(0).map_or(0, |main| lookup_in(main, name, 0))
    } else {
        // flat lookup: every image in load order, then the system
        match m32_images().map(|i| lookup_in(i, name, 0)).find(|&v| v != 0) {
            Some(v) => v,
            None => export(core::ptr::null(), name),
        }
    };
    if v == 0 && !weak_import {
        diag!(
            "ocerz: m32: {}: unresolved {} from {}\n",
            lossy(m32_path(img)),
            lossy(name),
            lossy(lib)
        );
    }
    v
}

/// Port of C `m32_resolve` (src/m32_dyld.c).
///
/// # Safety
///
/// `img` a loaded image, `name` a C string.
pub unsafe fn m32_resolve(img: *mut M32Image, ordinal: i32, name: *const c_char, weak_import: i32) -> u32 {
    // SAFETY: per the contract.
    unsafe { resolve(&*img, ordinal, cstr_bytes(name), weak_import != 0) }
}

/// Port of C `m32_load_program` (src/m32_dyld.c): the main executable and everything it needs: loaded, not yet fixed
/// up.
///
/// # Safety
///
/// `path` a C string.
pub unsafe fn m32_load_program(path: *const c_char) -> *mut M32Image {
    // SAFETY: per the contract.
    let path = unsafe { cstr_bytes(path) };
    let real = realpath(path).unwrap_or_else(|| path.to_vec());
    *lock(&G_EXE_DIR) = parent(&real).to_vec();
    let Some(main) = image_load(path, true) else {
        return core::ptr::null_mut();
    };
    if load_deps(main) { main } else { core::ptr::null_mut() }
}

/// Port of C `m32_adopt_program` (src/m32_dyld.c): a program that loaded itself (m32_selfload.rs) has its segments in
/// the window already, `mh` being its mapped mach header: at their own addresses (UPX 3), or all slid by the same
/// amount, wherever the stub found room (UPX 5, which relies on the program being position-independent, as i386
/// programs for 10.7 and later are).  Its file is put back together from them, each segment's bytes at its file
/// offset, so the load commands, symbols, rebase and bind opcodes are read as for any image, and the fixups slide it
/// as dyld would; the segments are not mapped again.  It replaces the packed image as the main one.
///
/// # Safety
///
/// `path` a C string.
pub unsafe fn m32_adopt_program(mh: u32, path: *const c_char) -> *mut M32Image {
    let none = core::ptr::null_mut();
    let readable = |g: u32| crate::mem::addr_readable(g.into()) != 0;
    if !readable(mh) || m32_rd(mh) != MH_MAGIC || m32_rd(mh + 4) != CPU_TYPE_I386 {
        return none;
    }
    let (ncmds, sizeofcmds) = (m32_rd(mh + 16), m32_rd(mh + 20));
    if sizeofcmds > 1 << 20 || !readable(mh + 28 + sizeofcmds - 1) {
        return none;
    }
    let mut flen = 28 + sizeofcmds;
    // SAFETY: the header and its commands are readable.
    let commands = unsafe { core::slice::from_raw_parts(m32_h(mh + 28).cast::<u8>(), sizeofcmds as usize) };
    let mut segments = Vec::new();
    let mut slide = None;
    let mut lc = 0;
    for _ in 0..ncmds {
        if lc + 8 > commands.len() {
            break;
        }
        let size = le32(commands, lc + 4) as usize;
        if size < 8 || lc + size > commands.len() {
            return none;
        }
        if le32(commands, lc) == LC_SEGMENT && le32(commands, lc + 36) != 0 {
            let (vmaddr, fileoff, filesize) = (
                le32(commands, lc + 24),
                le32(commands, lc + 32),
                le32(commands, lc + 36),
            );
            flen = flen.max(fileoff.saturating_add(filesize));
            if fileoff == 0 && slide.is_none() {
                slide = Some(mh.wrapping_sub(vmaddr) as i32); // the segment holding the header
            }
            segments.push((vmaddr, fileoff, filesize));
        }
        lc += size;
    }
    let Some(slide) = slide else { return none };
    let mut buf = vec![0u8; flen as usize];
    for (vmaddr, fileoff, filesize) in segments {
        let at = vmaddr.wrapping_add(slide as u32);
        if !readable(at) || !readable(at + filesize - 1) {
            return none;
        }
        // SAFETY: the segment is readable and the buffer holds it.
        unsafe {
            core::ptr::copy_nonoverlapping(
                m32_h(at).cast(),
                buf[fileoff as usize..].as_mut_ptr(),
                filesize as usize,
            );
        }
    }
    // SAFETY: per the contract.
    let path = unsafe { cstr_bytes(path) };
    let img = image_of(Box::leak(buf.into_boxed_slice()), path, slide);
    if !parse(img) {
        return none;
    }
    let (lo, hi) = extent(img);
    img.lo = lo.wrapping_add(slide as u32);
    img.hi = hi.wrapping_add(slide as u32);
    img.base = mh;
    finish_entries(img);
    let at: *mut M32Image = img;
    M32_NIMAGES.store(0, Release);
    // SAFETY: the image is immortal.
    unsafe {
        push_image(&mut *at);
        if !load_deps(&mut *at) {
            return none;
        }
    }
    at
}

/// The images from `from` in dependency order, each after every image it depends on, as dyld binds and initializes
/// them.  Reverse load order is not that: Adium's executable loads AIUtilities as its own dependency before
/// Adium.framework, which needs it, so Adium.framework's classes were set up first and their superclasses from
/// AIUtilities were missing.
fn dep_order(from: usize) -> Vec<*mut M32Image> {
    fn visit(img: *mut M32Image, mine: &[*mut M32Image], seen: &mut Vec<*mut M32Image>, out: &mut Vec<*mut M32Image>) {
        if seen.contains(&img) || !mine.contains(&img) {
            return;
        }
        seen.push(img);
        // SAFETY: a loaded image.
        let i = unsafe { &*img };
        for &d in &i.dep_img[..i.ndeps as usize] {
            if !d.is_null() {
                visit(d, mine, seen, out);
            }
        }
        out.push(img);
    }
    let mine: Vec<*mut M32Image> = (from..nimages()).map(|i| M32_IMAGES[i].load(Acquire)).collect();
    let (mut seen, mut out) = (Vec::new(), Vec::new());
    for &img in mine.iter().rev() {
        visit(img, &mine, &mut seen, &mut out);
    }
    out
}

/// Port of C `m32_dep_order` (src/m32_dyld.c): fills `out` and returns the count.
///
/// # Safety
///
/// `out` writable for `M32_MAX_IMAGES` pointers.
pub unsafe fn m32_dep_order(from: i32, out: *mut *mut M32Image) -> i32 {
    let order = dep_order(from.max(0) as usize);
    // SAFETY: per the contract.
    unsafe { core::ptr::copy_nonoverlapping(order.as_ptr(), out, order.len()) };
    order.len() as i32
}

/// Port of C `m32_fixup_all` (src/m32_dyld.c): fix up the images from `from`, dependencies first.
pub fn m32_fixup_all(from: i32) -> i32 {
    // SAFETY: loaded images not yet fixed up.
    dep_order(from.max(0) as usize)
        .into_iter()
        .map(|img| image_fixup(unsafe { &mut *img }))
        .sum()
}

/// Port of C `m32_run_initializers` (src/m32_dyld.c): __mod_init_func holds 4-byte function pointers, called as
/// fn(argc, argv, envp, apple, vars).
///
/// # Safety
///
/// `vm` live, `img` a fixed-up image, `args` five words.
pub unsafe fn m32_run_initializers(vm: *mut Vm, img: *mut M32Image, args: *mut u32) {
    // SAFETY: per the contract.
    unsafe {
        crate::m32_objc::m32_objc_run_loads(img); // +load before C++ static initializers, as dyld and objc do
        let img = &*img;
        for s in &img.sect[..img.nsect as usize] {
            if s.flags & SECTION_TYPE != S_MOD_INIT_FUNC_POINTERS {
                continue;
            }
            let at = s.addr.wrapping_add(img.slide as u32);
            for k in (0..s.size / 4).map(|k| k * 4) {
                let f = m32_rd(at + k);
                if f != 0 {
                    crate::m32_callback::m32_call(vm, f, args, 5, core::ptr::null_mut(), core::ptr::null_mut());
                }
            }
        }
    }
}

// ---- dlopen and the dyld image APIs ----

/// A dlopen handle for a system library: {magic, index}.
const DL_SYSTEM_MAGIC: u32 = 0x4d33_534c;
const RTLD_DEFAULT32: u32 = 0xffff_fffe;
const RTLD_NEXT32: u32 = 0xffff_ffff;
const RTLD_SELF32: u32 = 0xffff_fffd;
const RTLD_MAIN32: u32 = 0xffff_fffb;

static G_DL_LOCK: Mutex<()> = Mutex::new(());
/// The system libraries opened: install name and handle.
static G_SYSLIBS: Mutex<Vec<(CString, u32)>> = Mutex::new(Vec::new());
static G_ADD_IMAGE_CB: Mutex<Vec<u32>> = Mutex::new(Vec::new());
thread_local! {
    static T_DLERROR: Cell<u32> = const { Cell::new(0) };
}
/// What _NSGetArgc and friends point at.
pub static M32_ARGC_VAR: AtomicU32 = AtomicU32::new(0);
pub static M32_ARGV_VAR: AtomicU32 = AtomicU32::new(0);
pub static M32_ENVIRON_VAR: AtomicU32 = AtomicU32::new(0);
pub static M32_PROGNAME_VAR: AtomicU32 = AtomicU32::new(0);

fn cstring(text: &[u8]) -> u32 {
    // SAFETY: a C string.
    unsafe { crate::m32_handle::m32_cstring(cpath(text).as_ptr()) }
}

fn set_dlerror(before: &str, what: &[u8], after: &str) {
    let text = [before.as_bytes(), what, after.as_bytes()].concat();
    T_DLERROR.set(cstring(&text[..text.len().min(1199)]));
}

/// A system library's path as its install name, which is what the bridge knows it by: a framework's short path
/// (X.framework/X) is a chain of symlinks to X.framework/Versions/<v>/X, and the file itself lives only in the shared
/// cache, so the links are followed one at a time instead of by realpath.
fn install_name(path: &[u8]) -> Vec<u8> {
    let mut cur = path.to_vec();
    for _ in 0..8 {
        let Some(slash) = cur.iter().rposition(|&c| c == b'/').filter(|&i| i != 0) else {
            break;
        };
        let Some(real) = realpath(&cur[..slash]) else { break };
        let whole = [&real[..], &cur[slash..]].concat(); // the directory resolved, the leaf as given
        let link = std::fs::read_link(OsStr::from_bytes(&whole))
            .map(|l| l.into_os_string())
            .unwrap_or(OsString::new());
        cur = whole;
        let link = link.into_vec();
        if link.is_empty() {
            break;
        }
        cur = if link[0] == b'/' { link } else { join(&real, &link) };
    }
    cur
}

fn system_handle(install: &[u8]) -> u32 {
    let mut libs = lock(&G_SYSLIBS);
    if let Some((_, h)) = libs.iter().find(|(n, _)| n.as_bytes() == install) {
        return *h;
    }
    if libs.len() >= 256 {
        return 0;
    }
    let h = crate::m32_mem::m32_static_alloc(8, 8);
    m32_wr(h, DL_SYSTEM_MAGIC);
    m32_wr(h + 4, libs.len() as u32);
    libs.push((cpath(install), h));
    h
}

/// The name of the system library a handle stands for.
fn system_library(h: u32) -> Option<CString> {
    if h == 0 || m32_rd(h) != DL_SYSTEM_MAGIC {
        return None;
    }
    lock(&G_SYSLIBS).get(m32_rd(h + 4) as usize).map(|(n, _)| n.clone())
}

/// # Safety
///
/// `vm` this thread's.
unsafe fn call2(vm: *mut Vm, f: u32, args: &[u32]) {
    // SAFETY: per the contract.
    unsafe {
        let n = args.len() as i32;
        crate::m32_callback::m32_call(vm, f, args.as_ptr(), n, core::ptr::null_mut(), core::ptr::null_mut());
    }
}

/// # Safety
///
/// `vm` this thread's.
unsafe fn run_add_image_callbacks(vm: *mut Vm, from: usize, callbacks: &[u32]) {
    for &cb in callbacks {
        let mut i = from;
        while let Some(img) = m32_image(i) {
            // SAFETY: per the contract.
            unsafe { call2(vm, cb, &[img.base, img.slide as u32]) };
            i += 1;
        }
    }
}

/// The handle of the image at `name`, loaded (and its dependencies, initializers and add-image callbacks run) unless
/// `only_loaded`; 0 with dlerror set when it cannot be.
///
/// # Safety
///
/// `vm` this thread's.
unsafe fn dl_open(vm: *mut Vm, name: &[u8], only_loaded: bool) -> u32 {
    let mut held = lock(&G_DL_LOCK);
    let mut handle = 0;
    match resolve_path(m32_image(0).as_deref(), name) {
        None => set_dlerror("dlopen(", name, "): image not found"),
        Some(path) if path.is_empty() => handle = system_handle(&install_name(name)),
        Some(path) => {
            // a steamclient.dylib with no i386 slice: the host's own, bridged (m32_steam.rs)
            // SAFETY: a C string.
            handle = unsafe { crate::m32_steam::m32_steam_dlopen(cpath(&path).as_ptr()) };
            if handle == 0 {
                if let Some(img) = find_loaded(&path) {
                    handle = img.base;
                } else if only_loaded {
                    set_dlerror("dlopen(", name, "): not loaded");
                } else {
                    let from = nimages();
                    let img = image_load(&path, false).map(core::ptr::from_mut);
                    // SAFETY: the image just loaded.
                    match img.filter(|&i| load_deps(unsafe { &mut *i })) {
                        None => set_dlerror("dlopen(", name, "): cannot load the image or its dependencies"),
                        Some(img) => {
                            m32_fixup_all(from as i32);
                            let mut init = [
                                m32_rd(M32_ARGC_VAR.load(Relaxed)),
                                m32_rd(M32_ARGV_VAR.load(Relaxed)),
                                m32_rd(M32_ENVIRON_VAR.load(Relaxed)),
                                0,
                                0,
                            ];
                            drop(held);
                            let callbacks = lock(&G_ADD_IMAGE_CB).clone();
                            // SAFETY: per the contract; fixed-up images.
                            unsafe {
                                for image in dep_order(from) {
                                    m32_run_initializers(vm, image, init.as_mut_ptr());
                                }
                                run_add_image_callbacks(vm, from, &callbacks);
                                handle = (*img).base;
                            }
                            held = lock(&G_DL_LOCK);
                        }
                    }
                }
            }
        }
    }
    drop(held);
    handle
}

/// A function m32 cannot call - no declaration to cross it by, or a shape it cannot carry - is not there to dlsym: a
/// program probing for an optional function takes its own fallback, where the trap would answer 0.  cairo's Quartz
/// backend asks for CGContextGetType that way and, given the trap, took every bitmap context for some other kind
/// (OCERZ_NO_M32_DLSYM_NULL=1 hands out the traps again).  Data stays: its placeholder stands for the host variable.
fn system_symbol(lib: *const c_char, sym: &[u8]) -> u32 {
    let v = export(lib, sym);
    let off = u64::from(v).wrapping_sub(crate::dyldapi::DYLDAPI_LO);
    if off >= crate::dyldapi::DYLDAPI_HI - crate::dyldapi::DYLDAPI_LO {
        return v;
    }
    // SAFETY: published exports are immortal.
    let Some(e) = (unsafe { crate::m32_bridge::m32_export_by_id(off as u32).as_ref() }) else {
        return v;
    };
    if e.kind == M32_EX_BAD as i32 && e.data == 0 && !env_set!(c"OCERZ_NO_M32_DLSYM_NULL") {
        return 0;
    }
    if e.kind == M32_EX_UNRESOLVED as i32 { 0 } else { v }
}

/// The first of the loaded images that defines `sym`.
fn in_images(sym: &[u8]) -> u32 {
    m32_images()
        .map(|i| lookup_in(i, sym, 0))
        .find(|&v| v != 0)
        .unwrap_or(0)
}

/// The address of `sym` (its linker name, "_" first) in the image whose handle is `h`, or 0.
fn dl_sym(h: u32, sym: &[u8]) -> u32 {
    if matches!(h, RTLD_DEFAULT32 | RTLD_NEXT32 | RTLD_SELF32 | RTLD_MAIN32) {
        let v = in_images(sym);
        return if v == 0 && h != RTLD_MAIN32 {
            system_symbol(core::ptr::null(), sym)
        } else {
            v
        };
    }
    if let Some(lib) = system_library(h) {
        return system_symbol(lib.as_ptr(), sym);
    }
    // SAFETY: a C string.
    let v = unsafe { crate::m32_steam::m32_steam_dlsym(h, cpath(sym).as_ptr()) };
    if v != 0 {
        return v;
    }
    m32_images()
        .filter(|i| i.base == h)
        .map(|i| lookup_in(i, sym, 0))
        .last()
        .unwrap_or(0)
}

m32_handlers! {
    fn sp_ret0(_vm, cpu) {
        m32_ok(cpu, 0)
    }

    /// A lazy pointer left unbound: m32 binds every one at load, so reaching dyld's binding helper means it could not.
    fn sp_stub_binding_helper(vm, cpu) {
        diag!(
            "ocerz: m32: a lazy symbol was left unbound (dyld_stub_binding_helper from {:#x})\n",
            m32_rd((*cpu).gpr[RSP as usize] as u32 + 8)
        );
        crate::vm::vm_request_exit(vm, 134);
        STEP_EXIT as i32
    }

    fn sp_dlopen(vm, cpu) {
        let pg = m32_arg(cpu, 0);
        // dlopen(NULL): the program
        let h = if pg != 0 { dl_open(vm, m32_str(pg), false) } else { RTLD_DEFAULT32 };
        m32_ok(cpu, h)
    }

    fn sp_dlsym(_vm, cpu) {
        let h = m32_arg(cpu, 0);
        let name = m32_str(m32_arg(cpu, 1));
        let mut sym = [b"_", name].concat();
        sym.truncate(511);
        let v = dl_sym(h, &sym);
        if v == 0 {
            set_dlerror("dlsym: symbol ", &sym[1..], " not found");
        }
        // OCERZ_M32LOG=dlsym: lookups that found nothing
        static LOG: LazyLock<bool> =
            LazyLock::new(|| getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(5).any(|w| w == b"dlsym")));
        if v == 0 && *LOG {
            diag!(
                "ocerz: m32: dlsym found no {} (called from {:#x})\n",
                lossy(&sym[1..]),
                m32_rd((*cpu).gpr[RSP as usize] as u32)
            );
        }
        m32_ok(cpu, v)
    }

    fn sp_dlerror(_vm, cpu) {
        m32_ok(cpu, T_DLERROR.replace(0))
    }

    // dyld's older API, NSModule: NSAddImage and NSLookupSymbolInImage are dlopen and dlsym on m32's own loader
    // (crossed to the host's dyld, they loaded nothing an i386 program can run, and Firefox 3.6's XPCOM glue, which
    // finds XUL this way, gave up).  Symbol names come with their leading underscore; an NSSymbol is the symbol's
    // address (as the NSSymbol calls below have it), and an NSObjectFileImage a guest copy of the bundle's path, which
    // NSLinkModule opens.
    fn sp_ns_add_image(vm, cpu) {
        const ADDIMAGE_RETURN_ONLY_IF_LOADED: u32 = 0x4;
        let p = m32_arg(cpu, 0);
        let h = if p != 0 {
            dl_open(vm, m32_str(p), m32_arg(cpu, 1) & ADDIMAGE_RETURN_ONLY_IF_LOADED != 0)
        } else {
            0
        };
        m32_ok(cpu, h)
    }

    fn sp_ns_lookup_symbol_in_image(_vm, cpu) {
        let (h, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        m32_ok(cpu, if h != 0 && n != 0 { dl_sym(h, m32_str(n)) } else { 0 })
    }

    fn sp_ns_link_edit_error(_vm, cpu) {
        static EMPTY: LazyLock<u32> = LazyLock::new(|| crate::m32_mem::m32_static_alloc(4, 4));
        for i in 0..4 {
            let out = m32_arg(cpu, i);
            if out != 0 {
                m32_wr(out, if i < 2 { 0 } else { *EMPTY });
            }
        }
        m32_ok(cpu, 0)
    }

    /// NSCreateObjectFileImageFromFile(const char *path, NSObjectFileImage *) -> NSObjectFileImageSuccess (1), or
    /// NSObjectFileImageAccess (5) for a file that is not there.
    fn sp_ns_create_object_file_image_from_file(_vm, cpu) {
        let (p, out) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if p == 0 || libc::access(m32_h(p).cast(), libc::R_OK) != 0 {
            return m32_ok(cpu, 5);
        }
        if out != 0 {
            m32_wr(out, crate::m32_mem::m32_strdup_host(m32_h(p).cast()));
        }
        m32_ok(cpu, 1)
    }

    fn sp_ns_link_module(vm, cpu) {
        let ofi = m32_arg(cpu, 0);
        m32_ok(cpu, if ofi != 0 { dl_open(vm, m32_str(ofi), false) } else { 0 })
    }

    fn sp_ns_true(_vm, cpu) {
        m32_ok(cpu, 1)
    }

    /// dladdr(addr, Dl_info *): i386 Dl_info is {dli_fname, dli_fbase, dli_sname, dli_saddr}.
    fn sp_dladdr(_vm, cpu) {
        let (addr, info) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let Some(img) = image_at(addr).filter(|_| info != 0) else { return m32_ok(cpu, 0) };
        let index = address_index(img);
        // the nearest external symbol at or below addr, the last of equals
        let lo = index.partition_point(|e| e[0] <= addr);
        let (best, best_name) =
            if lo > 0 { (index[lo - 1][0], nlist(img, index[lo - 1][1]).0) } else { (0, 0) };
        m32_wr(info, cstring(m32_path(img)));
        m32_wr(info + 4, img.base);
        let name = if best != 0 && best_name < img.strsize {
            cstring(symbol_name(img, best_name).get(1..).unwrap_or_default())
        } else {
            0
        };
        m32_wr(info + 8, name);
        m32_wr(info + 12, best);
        m32_ok(cpu, 1)
    }

    fn sp_ns_is_symbol_name_defined(_vm, cpu) {
        let v = ns_lookup(cpu);
        m32_ok(cpu, (v != 0).into())
    }

    fn sp_ns_lookup_and_bind_symbol(_vm, cpu) {
        let v = ns_lookup(cpu);
        m32_ok(cpu, v)
    }

    fn sp_ns_address_of_symbol(_vm, cpu) {
        m32_ok(cpu, m32_arg(cpu, 0))
    }

    fn sp_ns_module_for_symbol(_vm, cpu) {
        m32_ok(cpu, image_at(m32_arg(cpu, 0)).map_or(0, |i| i.base))
    }

    fn sp_ns_library_name_for_module(_vm, cpu) {
        m32_ok(cpu, image_at(m32_arg(cpu, 0)).map_or(0, |i| cstring(m32_path(i))))
    }

    fn sp_image_count(_vm, cpu) {
        m32_ok(cpu, nimages() as u32)
    }

    fn sp_image_name(_vm, cpu) {
        m32_ok(cpu, m32_image(m32_arg(cpu, 0) as usize).map_or(0, |i| cstring(m32_path(i))))
    }

    fn sp_image_header(_vm, cpu) {
        m32_ok(cpu, m32_image(m32_arg(cpu, 0) as usize).map_or(0, |i| i.base))
    }

    fn sp_image_slide(_vm, cpu) {
        m32_ok(cpu, m32_image(m32_arg(cpu, 0) as usize).map_or(0, |i| i.slide as u32))
    }

    /// intptr_t _dyld_get_image_slide(const struct mach_header *): the slide of the image whose header that is, 0 for
    /// one m32 did not load.
    fn sp_image_slide_of(_vm, cpu) {
        let mh = m32_arg(cpu, 0);
        m32_ok(cpu, m32_images().filter(|i| i.base == mh).map(|i| i.slide as u32).last().unwrap_or(0))
    }

    fn sp_register_add_image(vm, cpu) {
        let f = m32_arg(cpu, 0);
        let added = {
            let mut cbs = lock(&G_ADD_IMAGE_CB);
            let room = f != 0 && cbs.len() < 32;
            if room {
                cbs.push(f);
            }
            room
        };
        if added {
            run_add_image_callbacks(vm, 0, &[f]); // dyld calls it once per image already loaded
        }
        m32_ok(cpu, 0)
    }

    /// int _dyld_func_lookup(const char *name, void **address): how code linked for 10.4 and before finds dyld's
    /// functions (dyld_section).  crt1.o asks for two, which do nothing here because m32 runs the initializers and
    /// terminators itself; a dyld API m32 answers comes back as its export, anything else as 0.
    fn sp_dyld_func_lookup(_vm, cpu) {
        let (name_g, out) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let name = if name_g != 0 && crate::mem::addr_readable(name_g.into()) != 0 { m32_str(name_g) } else { b"" };
        let mut f = 0;
        if name == b"__dyld_make_delayed_module_initializer_calls" || name == b"__dyld_mod_term_funcs" {
            f = special(c"__dyld_m32_nothing", sp_ret0);
        } else if name.starts_with(b"__dyld_") && has_special(name) {
            f = export(core::ptr::null(), name);
        } else if !name.is_empty() {
            crate::m32_bridge::m32_log_once(
                c"_dyld_func_lookup of a function m32 does not have:".as_ptr(),
                cpath(name).as_ptr(),
            );
        }
        if out != 0 {
            m32_wr(out, f);
        }
        m32_ok(cpu, (f != 0).into())
    }

    fn sp_ns_get_executable_path(_vm, cpu) {
        let (buf, szp) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let path = m32_image(0).map_or(&b""[..], |i| m32_path(i));
        let need = path.len() as u32 + 1;
        if need > m32_rd(szp) {
            m32_wr(szp, need);
            return m32_ok(cpu, 0xffff_ffff);
        }
        let dst = m32_h(buf).cast::<u8>();
        core::ptr::copy_nonoverlapping(path.as_ptr(), dst, path.len());
        *dst.add(path.len()) = 0;
        m32_ok(cpu, 0)
    }

    fn sp_ns_get_argc(_vm, cpu) {
        m32_ok(cpu, M32_ARGC_VAR.load(Relaxed))
    }

    fn sp_ns_get_argv(_vm, cpu) {
        m32_ok(cpu, M32_ARGV_VAR.load(Relaxed))
    }

    fn sp_ns_get_environ(_vm, cpu) {
        m32_ok(cpu, M32_ENVIRON_VAR.load(Relaxed))
    }

    fn sp_ns_get_progname(_vm, cpu) {
        m32_ok(cpu, M32_PROGNAME_VAR.load(Relaxed))
    }

    fn sp_getprogname(_vm, cpu) {
        m32_ok(cpu, m32_rd(M32_PROGNAME_VAR.load(Relaxed)))
    }

    // getsectdata family: answered from the m32 images (the main executable unless a header is given)
    fn sp_getsectdata(_vm, cpu) {
        let main = m32_image(0);
        let found = main.as_deref().and_then(|i| {
            section(i, m32_str(m32_arg(cpu, 0)), m32_str(m32_arg(cpu, 1))).map(|s| (s.addr, s.size))
        });
        let szp = m32_arg(cpu, 2);
        if szp != 0 {
            m32_wr(szp, found.map_or(0, |f| f.1));
        }
        m32_ok(cpu, found.map_or(0, |f| f.0)) // getsectdata answers the unslid address
    }

    fn sp_getsectdatafromheader(_vm, cpu) {
        let img = image_at(m32_arg(cpu, 0));
        let found = img.as_deref().and_then(|i| {
            section(i, m32_str(m32_arg(cpu, 1)), m32_str(m32_arg(cpu, 2))).map(|s| (s.addr, s.size))
        });
        let szp = m32_arg(cpu, 3);
        if szp != 0 {
            m32_wr(szp, found.map_or(0, |f| f.1));
        }
        m32_ok(cpu, found.map_or(0, |f| f.0))
    }

    /// uint8_t *getsegmentdata(const struct mach_header *, const char *segname, unsigned long *size): the segment of
    /// an i386 header, read in the window, slid by what its __TEXT, which the header starts, was slid by.  The host's
    /// walks 64-bit load commands, and over a 32-bit header it read past the image (Wine looks up its own segments).
    fn sp_getsegmentdata(_vm, cpu) {
        let (mh, szp) = (m32_arg(cpu, 0), m32_arg(cpu, 2));
        let want = m32_str(m32_arg(cpu, 1));
        let want = &want[..want.len().min(16)];
        let (mut text, mut found) = (None, None);
        let ncmds = if mh != 0 { m32_rd(mh + 16) } else { 0 };
        let mut at = mh.wrapping_add(28);
        for _ in 0..ncmds.min(1024) {
            let (cmd, cmdsize) = (m32_rd(at), m32_rd(at + 4));
            if cmd == LC_SEGMENT {
                let seg = core::slice::from_raw_parts(m32_h(at + 8).cast::<u8>(), 16);
                let seg = text_at(seg, 0);
                if seg == b"__TEXT" {
                    text = Some(m32_rd(at + 24));
                }
                if found.is_none() && seg == want {
                    found = Some((m32_rd(at + 24), m32_rd(at + 28)));
                }
            }
            if cmdsize < 8 {
                break;
            }
            at = at.wrapping_add(cmdsize);
        }
        if szp != 0 {
            m32_wr(szp, found.map_or(0, |f| f.1));
        }
        let slide = text.map_or(0, |t| mh.wrapping_sub(t));
        m32_ok(cpu, found.map_or(0, |f| f.0.wrapping_add(slide)))
    }
}

fn image_at(addr: u32) -> Option<&'static mut M32Image> {
    m32_images().find(|i| addr >= i.lo && addr < i.hi)
}

/// An image's external definitions as {address, symbol table index}, by address then index: sorted on dladdr's first
/// call for the image.
fn address_index(img: &mut M32Image) -> &'static [[u32; 2]] {
    static LOCK: Mutex<()> = Mutex::new(());
    let _held = lock(&LOCK);
    if img.byaddr_built == 0 {
        let mut index: Vec<[u32; 2]> = (0..img.nsyms)
            .filter_map(|i| {
                let (_, kind, value) = nlist(img, i);
                defined_ext(kind).then(|| [value.wrapping_add(img.slide as u32), i])
            })
            .collect();
        index.sort_unstable();
        img.nbyaddr = index.len() as u32;
        img.byaddr = Box::leak(index.into_boxed_slice()).as_mut_ptr();
        img.byaddr_built = 1;
    }
    // SAFETY: the leaked index.
    unsafe { core::slice::from_raw_parts(img.byaddr, img.nbyaddr as usize) }
}

/// NSIsSymbolNameDefined and the rest of the NSSymbol calls, from the i386 images (Miles finds its own folder, and the
/// decoders in osx32 beside it, through them): an NSSymbol is the symbol's address, an NSModule the base of the image
/// holding it.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn ns_lookup(cpu: *mut Cpu) -> u32 {
    // SAFETY: per the contract.
    let sym = unsafe { m32_str(m32_arg(cpu, 0)) };
    let v = in_images(sym);
    if v != 0 {
        v
    } else {
        system_symbol(core::ptr::null(), sym)
    }
}

/// The dyld API.
pub static M32_DYLD_SPECIALS: &[crate::m32::M32SpecialEntry] = m32_table! {
    c"_getsegmentdata" => sp_getsegmentdata,
    c"__dyld_func_lookup" => sp_dyld_func_lookup,
    c"_dlopen" => sp_dlopen,
    c"_dlsym" => sp_dlsym,
    c"_dlclose" => sp_ret0,
    c"_dlerror" => sp_dlerror,
    c"_dladdr" => sp_dladdr,
    // dyld's own names for them, which Wine's preloader asks _dyld_func_lookup for: it has no libSystem to call
    c"__dyld_dlopen" => sp_dlopen,
    c"__dyld_dlsym" => sp_dlsym,
    c"__dyld_dladdr" => sp_dladdr,
    c"__dyld_get_image_slide" => sp_image_slide_of,
    c"_NSAddImage" => sp_ns_add_image,
    c"_NSLookupSymbolInImage" => sp_ns_lookup_symbol_in_image,
    c"_NSLinkEditError" => sp_ns_link_edit_error,
    c"_NSCreateObjectFileImageFromFile" => sp_ns_create_object_file_image_from_file,
    c"_NSLinkModule" => sp_ns_link_module,
    c"_NSLookupSymbolInModule" => sp_ns_lookup_symbol_in_image,
    c"_NSUnLinkModule" => sp_ns_true,
    c"_NSDestroyObjectFileImage" => sp_ns_true,
    c"_NSIsSymbolNameDefined" => sp_ns_is_symbol_name_defined,
    c"_NSLookupAndBindSymbol" => sp_ns_lookup_and_bind_symbol,
    c"_NSAddressOfSymbol" => sp_ns_address_of_symbol,
    c"_NSModuleForSymbol" => sp_ns_module_for_symbol,
    c"_NSLibraryNameForModule" => sp_ns_library_name_for_module,
    c"__dyld_image_count" => sp_image_count,
    c"__dyld_get_image_name" => sp_image_name,
    c"__dyld_get_image_header" => sp_image_header,
    c"__dyld_get_image_vmaddr_slide" => sp_image_slide,
    c"__dyld_register_func_for_add_image" => sp_register_add_image,
    c"__dyld_register_func_for_remove_image" => sp_ret0,
    c"__NSGetExecutablePath" => sp_ns_get_executable_path,
    c"__NSGetArgc" => sp_ns_get_argc,
    c"__NSGetArgv" => sp_ns_get_argv,
    c"__NSGetEnviron" => sp_ns_get_environ,
    c"__NSGetProgname" => sp_ns_get_progname,
    c"_getprogname" => sp_getprogname,
    c"_getsectdata" => sp_getsectdata,
    c"_getsectdatafromheader" => sp_getsectdatafromheader,
};
