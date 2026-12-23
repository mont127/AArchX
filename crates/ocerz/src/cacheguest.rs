//! Libraries of the Mac's own x86_64 shared cache, run as guest code in native
//! mode.
//!
//! ---- why ----
//! Native mode answers a C or Objective-C import with the host's arm64 library
//! through a crossing its API database describes.  A framework whose API is
//! Swift has no such crossing: Swift's calling convention, its metadata and its
//! generics give no signature to convert, so CryptoKit, Combine, SwiftUI and
//! the Swift halves of Foundation and the other frameworks cannot be bridged.
//! The only x86_64 code for them on a Mac with Apple silicon is the x86_64 dyld
//! shared cache macOS keeps for Rosetta, the one cache mode maps.  With
//! OCERZ_NATIVE_CACHE_SWIFT=1, native mode takes such a library from that cache
//! and runs it as guest code, as it runs a guest library from runtime/guest,
//! while every import the library makes of a library native mode does answer,
//! libSystem, libobjc, CoreFoundation, Foundation's Objective-C half, Security
//! and the rest, is pointed at the native answer.
//!
//! ---- what an image of the cache is like ----
//! An image in the cache is not a file that can be loaded.  Its segments keep
//! their cache addresses, which lie gigabytes apart (__TEXT in one subcache's
//! code mapping, __DATA_CONST and __DATA in its two data mappings, __LINKEDIT in
//! a symbol region shared by the whole subcache), and code reaches its data at
//! fixed distances, so an image can only run at those addresses, or with every
//! image it touches slid together.  It has no fixups: each pointer was bound
//! when the cache was built and is stored as a cache offset threaded into the
//! v2 slide info's per-page chains, which are the only record of which words
//! are pointers.  Its GOT entries are not its own: the builder coalesced the
//! GOTs of all the images of a subcache into one table at the start of the
//! subcache's first data mapping, and the image's own __got is left zero.  The
//! selector, class name and method type strings its Objective-C metadata names
//! are not its own either: they are uniqued into libobjc's __OBJC_RO segment,
//! and a relative method list in the cache measures its selector offsets from
//! one base, @selector(🤯), which the Objective-C optimization header names.
//!
//! Apple's dsc_extractor writes such an image out as a file, and the file keeps
//! all of that: the segments at their cache addresses with packed file
//! offsets, every pointer still in its slide-chain encoding with nothing left to
//! say which words are pointers, the __got empty, the strings missing.  It is
//! an image for reading, not for running, which is why this file reads the
//! cache itself.
//!
//! ---- mapping ----
//! The cache is slid as a whole, by one slide, so that its 28 GB window lies at
//! the top of the guest arena: everything in native mode that asks whether an
//! address is guest memory (an Objective-C class the guest defines, a pointer a
//! crossing converts, the fault report's guess at whose pointer was bad) asks
//! whether it is in the arena, and the cache's own addresses are not.  A single
//! slide keeps every distance inside the cache, so code still reaches its data
//! and its GOT, and the slide info exists exactly to add one: each unpacked
//! pointer gets it, as dyld's own sliding does.  The arena's allocator is kept
//! below the window (ocerz_mem_set_alloc_ceiling).  An image is mapped page by
//! page, 16 KB at a time: a page of a code or read-only mapping is the cache
//! file's page, mapped private and read-only, and a page of a data mapping is a
//! private copy whose slide chains are unpacked into slid pointers as it is
//! copied.  A page is mapped once whichever image asked first, because
//! neighbouring images share pages.  With an image come its subcache's coalesced
//! GOT, found as the span the patch table's GOT locations cover there, and
//! libobjc's __OBJC_RO and __OBJC_RW, the pooled strings and the canonical
//! protocols every image's protocol references were pointed at when the cache
//! was built.  Addresses this file hands out are slid; the image's own
//! load commands keep the cache's, and the loader records the slide as the
//! image's, as dyld does for a slid cache.
//!
//! ---- binding ----
//! Two images mapped in place need nothing to reach each other: the cache bound
//! them already.  What has to change is every use of a library native mode
//! answers, and the cache lists those uses itself: its patch table, the one dyld
//! uses to point the cache at a root that replaces one of its libraries, names
//! for every export of every image each location in another image that holds
//! it, and each coalesced GOT slot that holds it.  ocerz_cacheguest_each_use
//! walks that list for one exporting image, limited to mapped images and mapped
//! GOT pages, and the loader writes the native answer for each name there.  The
//! table is version 4 (dyld_cache_format.h in Apple's open-source dyld): eight-
//! byte data locations relative to the client's header and sixteen-byte GOT
//! locations relative to the cache.  A pointer into a native library that is
//! not an export, such as a string in libobjc's __OBJC_RO, is not in the table
//! and keeps pointing at the cache's copy, which is why those segments are mapped.
//!
//! ---- which libraries ----
//! ocerz_cacheguest_wants says which libraries come from the cache.  Those under
//! /usr/lib/swift, the Swift runtime and its overlays, come from it before the
//! guest root is consulted: a framework of the cache was built against Apple's
//! runtime and is bound to it, and one process holds one Swift runtime.  Any
//! other image of the cache comes from it when no API database describes it and
//! it is not one of libSystem's members, which libSystem's database answers.
//! libcorecrypto is the one member taken from the cache anyway: CryptoKit calls
//! corecrypto's C API, which no SDK header declares, so libSystem's database has
//! only stubs for it, and it is self-contained code that keeps no state of the
//! process's.  OCERZ_NATIVE_CACHE_SKIP names, colon-separated, path fragments of
//! images never to take.

use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Mutex, OnceLock};

use crate::macho::{
    LC_DATA_IN_CODE, LC_DYLD_CHAINED_FIXUPS, LC_DYLD_EXPORTS_TRIE, LC_DYLD_INFO, LC_DYLD_INFO_ONLY, LC_DYSYMTAB,
    LC_FUNCTION_STARTS, LC_LOAD_DYLIB, LC_LOAD_UPWARD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB, LC_SEGMENT_64,
    LC_SYMTAB, MH_MAGIC_64,
};
use crate::types::{Hx, OK};
use crate::util::{cbuf_set_raw, cstr_bytes, getenv};
use crate::{diag, ocerz_fatal, ocerz_log};

/// Visits one use of an export: (ctx, name, location, addend, in the coalesced GOT); non-zero stops.
pub type CacheUseVisit = Option<unsafe extern "C" fn(*mut c_void, *const c_char, u64, u64, i32) -> i32>;

/// Visits one pointer slot of the cache: (ctx, location, value).
pub type CacheSlotVisit = Option<unsafe extern "C" fn(*mut c_void, u64, u64)>;

const CG_STEM: &str = "dyld_shared_cache_x86_64";
const CG_DIRS: [&str; 2] = [
    "/System/Volumes/Preboot/Cryptexes/Rosetta/System/Library/dyld/",
    "/System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld/",
];
const CG_FILES_MAX: usize = 16;
const CG_MAPS_MAX: usize = CG_FILES_MAX * 8;
const CG_PAGE: u64 = 0x4000;
const CG_SEGS_MAX: usize = 16;

const LC_LAZY_LOAD_DYLIB_INFO: u32 = 0x3a;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const LC_SEGMENT_SPLIT_INFO: u32 = 0x1e;
const LC_DYLIB_CODE_SIGN_DRS: u32 = 0x2b;
const LC_LINKER_OPTIMIZATION_HINT: u32 = 0x2e;
const LC_ATOM_INFO: u32 = 0x36;

/// One cache file, mapped for reading.
struct CacheFile {
    fd: i32,
    view: &'static [u8],
}

/// One mapping of the cache.
struct CgMap {
    addr: u64,
    size: u64,
    fileoff: u64,
    file: usize,
    /// The version 2 slide info, from its start to the end of the file.
    slide: Option<&'static [u8]>,
}

/// One segment of an image.
struct CgSeg {
    name: [u8; 16],
    vmaddr: u64,
    vmsize: u64,
}

impl CgSeg {
    fn is(&self, name: &str) -> bool {
        until_nul(&self.name) == name.as_bytes()
    }
}

/// One image of the cache.
struct CgImage {
    mh: u64,
    path: &'static CStr,
    segs: Vec<CgSeg>,
    file: usize,
    mapped: AtomicBool,
    /// 1 + the answer of [`cacheguest_exports_swift`], 0 before it is asked.
    exports_swift: AtomicU8,
    /// 1 + the answer of [`cacheguest_swift_only`], 0 before it is asked.
    swift_only: AtomicU8,
}

struct CgSpan {
    lo: u64,
    hi: u64,
    image: usize,
}

/// The patch table, version 4: addresses and counts.
#[derive(Default, Clone, Copy)]
struct PatchTable {
    table: u64,
    table_n: u64,
    exports: u64,
    exports_n: u64,
    clients: u64,
    clients_n: u64,
    client_exports: u64,
    client_exports_n: u64,
    locations: u64,
    locations_n: u64,
    names: u64,
    names_size: u64,
    got_clients: u64,
    got_clients_n: u64,
    got_client_exports: u64,
    got_client_exports_n: u64,
    got_locations: u64,
    got_locations_n: u64,
}

/// The opened cache.  Only the atomics change after it is built.
struct Cache {
    files: Vec<CacheFile>,
    maps: Vec<CgMap>,
    base: u64,
    end: u64,
    hdr: &'static [u8],
    img: Vec<CgImage>,
    span: Vec<CgSpan>,
    patches: Option<PatchTable>,
    /// The span of each file's coalesced GOT.
    got: [(u64, u64); CG_FILES_MAX],
    got_mapped: [AtomicBool; CG_FILES_MAX],
    selector_base: u64,
    /// A bit per guest page of the window that is mapped.
    mapped: Vec<AtomicU8>,
    objc_mapped: AtomicBool,
    dylibs_trie: &'static [u8],
}

/// `Some(None)` once the cache failed to open.
static G_CG: OnceLock<Option<Cache>> = OnceLock::new();
static G_CG_SLIDE: AtomicU64 = AtomicU64::new(0);
/// The window has been placed.
static G_CG_SLID: AtomicBool = AtomicBool::new(false);
/// The patch table is one the loader may use.
static G_CG_PATCHES: AtomicBool = AtomicBool::new(false);
static G_CG_LOCK: Mutex<()> = Mutex::new(());

/// The cache, when it is open.
fn cg() -> Option<&'static Cache> {
    G_CG.get().and_then(Option::as_ref)
}

fn slide() -> u64 {
    G_CG_SLIDE.load(Acquire)
}

fn slid() -> bool {
    G_CG_SLID.load(Acquire)
}

/// Little-endian u32 at `at`, 0 past the end.
fn rd32(b: &[u8], at: usize) -> u32 {
    b.get(at..at.wrapping_add(4))
        .map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Little-endian u64 at `at`, 0 past the end.
fn rd64(b: &[u8], at: usize) -> u64 {
    u64::from(rd32(b, at)) | u64::from(rd32(b, at.wrapping_add(4))) << 32
}

fn rd16(b: &[u8], at: usize) -> u16 {
    b.get(at..at.wrapping_add(2))
        .map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

/// The bytes of `b` before its first NUL.
fn until_nul(b: &[u8]) -> &[u8] {
    b.split(|&c| c == 0).next().unwrap_or(b)
}

/// The ULEB128 number at `*pos`.
fn uleb(b: &[u8], pos: &mut usize) -> u64 {
    let mut v = 0u64;
    let mut shift = 0;
    while let Some(&byte) = b.get(*pos) {
        *pos += 1;
        if shift < 64 {
            v |= u64::from(byte & 0x7f) << shift;
        }
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    v
}

/// One node of an export trie: its terminal information and its edges with the offsets they lead to.
struct TrieNode<'a> {
    terminal: &'a [u8],
    edges: Vec<(&'a [u8], u64)>,
}

/// The node of `trie` at `off`.
fn trie_node(trie: &[u8], off: u64) -> Option<TrieNode<'_>> {
    let mut p = usize::try_from(off).ok().filter(|&o| o < trie.len())?;
    let term = uleb(trie, &mut p);
    if term > (trie.len() - p) as u64 {
        return None;
    }
    let terminal = &trie[p..p + term as usize];
    p += term as usize;
    let mut edges = Vec::new();
    if let Some(&children) = trie.get(p) {
        p += 1;
        for _ in 0..children {
            if p >= trie.len() {
                break;
            }
            let edge = until_nul(&trie[p..]);
            p += edge.len() + 1;
            let child = uleb(trie, &mut p);
            edges.push((edge, child));
        }
    }
    Some(TrieNode { terminal, edges })
}

fn cg_logging() -> i32 {
    static ON: OnceLock<i32> = OnceLock::new();
    *ON.get_or_init(|| match getenv(c"OCERZ_CACHEGUEST_LOG") {
        Some(e) if !e.is_empty() => {
            // SAFETY: a C string.
            let n = unsafe { libc::atoi(e.as_ptr()) };
            if n > 0 { n } else { 1 }
        }
        _ => 0,
    })
}

impl Cache {
    fn map_of(&self, addr: u64) -> Option<&CgMap> {
        let k = self.maps.partition_point(|m| m.addr <= addr);
        k.checked_sub(1)
            .map(|k| &self.maps[k])
            .filter(|m| addr - m.addr < m.size)
    }

    /// The read-only view of `len` bytes of the cache at `addr`, when they are in one mapping.
    fn view(&self, addr: u64, len: u64) -> Option<&'static [u8]> {
        let m = self.map_of(addr)?;
        let end = addr.checked_add(len)?;
        if end > m.addr + m.size {
            return None;
        }
        let off = m.fileoff + (addr - m.addr);
        self.files[m.file]
            .view
            .get(off as usize..off.checked_add(len)? as usize)
    }

    fn cstr(&self, addr: u64) -> Option<&'static CStr> {
        let m = self.map_of(addr)?;
        let off = (m.fileoff + (addr - m.addr)) as usize;
        let view = self.files[m.file].view;
        let room = ((m.addr + m.size - addr) as usize).min(view.len().checked_sub(off)?);
        CStr::from_bytes_until_nul(&view[off..off + room]).ok()
    }

    /// The load commands of the image whose header is at `mh`: (header, commands).
    #[allow(clippy::type_complexity)]
    fn commands(&self, mh: u64) -> Option<(&'static [u8], Vec<(u32, &'static [u8])>)> {
        let h = self.view(mh, 32)?;
        let (ncmds, size) = (rd32(h, 16), rd32(h, 20));
        let mut lc = self.view(mh + 32, size.into())?;
        let mut cmds = Vec::new();
        for _ in 0..ncmds {
            if lc.len() < 8 {
                break;
            }
            let (cmd, csize) = (rd32(lc, 0), rd32(lc, 4) as usize);
            if csize < 8 || csize > lc.len() {
                break;
            }
            cmds.push((cmd, &lc[..csize]));
            lc = &lc[csize..];
        }
        Some((h, cmds))
    }

    fn parse_image(&self, mh: u64) -> (Vec<CgSeg>, usize) {
        let mut segs = Vec::new();
        let Some((_, cmds)) = self.commands(mh).filter(|(h, _)| rd32(h, 0) == MH_MAGIC_64) else {
            return (segs, 0);
        };
        for (cmd, lc) in cmds {
            if cmd == LC_SEGMENT_64 && segs.len() < CG_SEGS_MAX && lc.len() >= 64 {
                let mut name = [0; 16];
                name.copy_from_slice(&lc[8..24]);
                segs.push(CgSeg {
                    name,
                    vmaddr: rd64(lc, 24),
                    vmsize: rd64(lc, 32),
                });
            }
        }
        (segs, self.map_of(mh).map_or(0, |m| m.file))
    }

    fn find_got_spans(&mut self) {
        let Some(pt) = self.patches else { return };
        let Some(locs) = self.view(pt.got_locations, pt.got_locations_n.wrapping_mul(16)) else {
            return;
        };
        let mut got = self.got;
        for i in 0..pt.got_locations_n as usize {
            let at = self.base.wrapping_add(rd64(locs, i * 16));
            if let Some(m) = self.map_of(at) {
                got[m.file].0 = got[m.file].0.min(at);
                got[m.file].1 = got[m.file].1.max(at + 8);
            }
        }
        self.got = got;
    }

    fn read_patch_table(&mut self) {
        let info = rd64(self.hdr, 0x98);
        let Some(p) = (if info != 0 { self.view(info, 8 + 18 * 8) } else { None }) else {
            ocerz_log!("cacheguest: the cache has no patch table\n");
            return;
        };
        if rd32(p, 0) != 4 {
            ocerz_log!(
                "cacheguest: patch table version {} is not read; only version 4 is\n",
                rd32(p, 0)
            );
            return;
        }
        let q = |i: usize| rd64(p, 8 + i * 8);
        let pt = PatchTable {
            table: q(0),
            table_n: q(1),
            exports: q(2),
            exports_n: q(3),
            clients: q(4),
            clients_n: q(5),
            client_exports: q(6),
            client_exports_n: q(7),
            locations: q(8),
            locations_n: q(9),
            names: q(10),
            names_size: q(11),
            got_clients: q(12),
            got_clients_n: q(13),
            got_client_exports: q(14),
            got_client_exports_n: q(15),
            got_locations: q(16),
            got_locations_n: q(17),
        };
        let n = self.img.len() as u64;
        if pt.table_n != n || pt.got_clients_n != n {
            ocerz_log!("cacheguest: patch table covers {} images of {}\n", pt.table_n, n);
            return;
        }
        self.patches = Some(pt);
        self.find_got_spans();
    }

    fn image_at_unslid(&self, addr: u64) -> i32 {
        if addr < self.base || addr >= self.end {
            return -1;
        }
        let k = self.span.partition_point(|s| s.lo <= addr);
        k.checked_sub(1)
            .map(|k| &self.span[k])
            .filter(|s| addr < s.hi)
            .map_or(-1, |s| s.image as i32)
    }

    fn image(&self, image: i32) -> Option<&CgImage> {
        usize::try_from(image).ok().and_then(|i| self.img.get(i))
    }

    fn page_bit(&self, page: u64) -> (&AtomicU8, u8) {
        let i = (page - self.base) / CG_PAGE;
        (&self.mapped[(i >> 3) as usize], 1 << (i & 7))
    }

    fn page_mapped(&self, page: u64) -> bool {
        let (byte, bit) = self.page_bit(page);
        byte.load(Acquire) & bit != 0
    }

    fn trie_alias(&self, path: &[u8]) -> i32 {
        let mut off = 0;
        let mut s = path;
        for _ in 0..512 {
            let Some(node) = trie_node(self.dylibs_trie, off) else {
                return -1;
            };
            if s.is_empty() {
                if node.terminal.is_empty() {
                    return -1;
                }
                let idx = uleb(node.terminal, &mut 0);
                return if idx < self.img.len() as u64 { idx as i32 } else { -1 };
            }
            let Some(&(edge, child)) = node.edges.iter().find(|(edge, _)| s.starts_with(edge)) else {
                return -1;
            };
            s = &s[edge.len()..];
            off = child;
        }
        -1
    }

    /// The image whose install name or alias is `path`.
    fn find(&self, path: &[u8]) -> i32 {
        static INDEX: OnceLock<HashMap<&'static [u8], i32>> = OnceLock::new();
        if path.first() != Some(&b'/') {
            return -1;
        }
        let index = INDEX.get_or_init(|| {
            let mut index = HashMap::new();
            for (i, im) in cg().into_iter().flat_map(|c| &c.img).enumerate() {
                index.entry(im.path.to_bytes()).or_insert(i as i32);
            }
            index
        });
        index.get(path).copied().unwrap_or_else(|| self.trie_alias(path))
    }
}

/// Maps the cache file at `path` as file `index`, adding its mappings.
fn open_file(path: &str, index: usize, maps: &mut Vec<CgMap>) -> Option<CacheFile> {
    let cpath = CString::new(path).ok()?;
    // SAFETY: a C string; `st` is a local; the mapping is private, read-only and never unmapped once kept.
    let (fd, view) = unsafe {
        let fd = libc::open(cpath.as_ptr(), libc::O_RDONLY);
        if fd < 0 {
            return None;
        }
        let mut st: libc::stat = core::mem::zeroed();
        if libc::fstat(fd, &raw mut st) != 0 || st.st_size < 0x400 {
            libc::close(fd);
            return None;
        }
        let len = st.st_size as usize;
        let view = libc::mmap(core::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, fd, 0);
        if view == libc::MAP_FAILED {
            libc::close(fd);
            return None;
        }
        let h: &'static [u8] = core::slice::from_raw_parts(view.cast::<u8>(), len);
        if !h.starts_with(b"dyld_v1") || !until_nul(&h[..16]).windows(6).any(|w| w == b"x86_64") {
            libc::munmap(view, len);
            libc::close(fd);
            return None;
        }
        (fd, h)
    };
    let (moff, mcnt) = (rd32(view, 0x138) as usize, rd32(view, 0x13c));
    if moff == 0 || mcnt == 0 || mcnt > 8 {
        return None;
    }
    for i in 0..mcnt {
        if maps.len() >= CG_MAPS_MAX {
            break;
        }
        let r = moff + i as usize * 56;
        let (slide_off, slide_size) = (rd64(view, r + 24), rd64(view, r + 32));
        let mut slide = None;
        if slide_size != 0 {
            let at = slide_off as usize;
            if slide_off.saturating_add(40) <= view.len() as u64 && rd32(view, at) == 2 {
                slide = Some(&view[at..]);
            } else {
                ocerz_log!(
                    "cacheguest: {} mapping {} has slide info version {}, which is not read\n",
                    path,
                    i,
                    rd32(view, at)
                );
            }
        }
        maps.push(CgMap {
            addr: rd64(view, r),
            size: rd64(view, r + 8),
            fileoff: rd64(view, r + 16),
            file: index,
            slide,
        });
    }
    Some(CacheFile { fd, view })
}

fn open_cache() -> Option<Cache> {
    let dir = CG_DIRS.iter().find(|dir| {
        CString::new(format!("{dir}{CG_STEM}"))
            // SAFETY: a C string.
            .is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::R_OK) } == 0)
    })?;
    let mut maps = Vec::new();
    let mut files = Vec::new();
    for i in 0..CG_FILES_MAX {
        let path = if i == 0 {
            format!("{dir}{CG_STEM}")
        } else {
            format!("{dir}{CG_STEM}.{i:02}")
        };
        match open_file(&path, i, &mut maps) {
            Some(f) => files.push(f),
            None if i == 0 => return None,
            None => break,
        }
    }
    maps.sort_unstable_by_key(|m| m.addr);
    let hdr = files[0].view;
    let base = rd64(hdr, 0xe0);
    let end = base.wrapping_add(rd64(hdr, 0xe8));
    if base == 0 || end <= base {
        return None;
    }
    let (ioff, icnt) = (rd32(hdr, 0x1c0) as usize, rd32(hdr, 0x1c4) as usize);
    if ioff == 0 || icnt == 0 || ioff as u64 + icnt as u64 * 32 > hdr.len() as u64 {
        return None;
    }
    let mut c = Cache {
        files,
        maps,
        base,
        end,
        hdr,
        img: Vec::with_capacity(icnt),
        span: Vec::new(),
        patches: None,
        got: [(u64::MAX, 0); CG_FILES_MAX],
        got_mapped: [const { AtomicBool::new(false) }; CG_FILES_MAX],
        selector_base: 0,
        mapped: (0..(end - base) / CG_PAGE / 8 + 1).map(|_| AtomicU8::new(0)).collect(),
        objc_mapped: AtomicBool::new(false),
        dylibs_trie: &[],
    };
    for i in 0..icnt {
        let e = ioff + i * 32;
        let mh = rd64(hdr, e);
        let path = hdr
            .get(rd32(hdr, e + 24) as usize..)
            .and_then(|s| CStr::from_bytes_until_nul(s).ok())
            .unwrap_or(c"");
        let (segs, file) = c.parse_image(mh);
        for s in &segs {
            if s.vmsize != 0 && !s.is("__LINKEDIT") {
                c.span.push(CgSpan {
                    lo: s.vmaddr,
                    hi: s.vmaddr + s.vmsize,
                    image: i,
                });
            }
        }
        c.img.push(CgImage {
            mh,
            path,
            segs,
            file,
            mapped: AtomicBool::new(false),
            exports_swift: AtomicU8::new(0),
            swift_only: AtomicU8::new(0),
        });
    }
    c.span.sort_unstable_by_key(|s| s.lo);
    let (taddr, tsize) = (rd64(hdr, 0x108), rd64(hdr, 0x110));
    if taddr != 0 && tsize != 0 && tsize < (64 << 20) {
        c.dylibs_trie = c.view(taddr, tsize).unwrap_or(&[]);
    }
    let objc_opt = rd64(hdr, 0x1d0);
    if objc_opt != 0
        && let Some(oo) = c.view(base + objc_opt, 0x38)
    {
        c.selector_base = base + rd64(oo, 0x30);
    }
    c.read_patch_table();
    ocerz_log!(
        "cacheguest: x86_64 cache in {}, {} files, {} images, patch table {}, selector base {}\n",
        dir,
        c.files.len(),
        c.img.len(),
        if c.patches.is_some() { "read" } else { "missing" },
        Hx(c.selector_base)
    );
    Some(c)
}

/// Puts the cache's window at the top of the guest arena, 1 GB aligned, with the arena's allocator kept below it.
fn choose_slide(c: &Cache) -> bool {
    let span = c.end - c.base;
    let (lo, hi) = (crate::mem::ARENA_LO.load(Relaxed), crate::mem::ARENA_HI.load(Relaxed));
    if hi == 0 || hi - lo < span * 2 {
        return false;
    }
    let start = (hi - span) & !((1 << 30) - 1);
    if crate::mem::mem_set_alloc_ceiling(start) != OK {
        return false;
    }
    G_CG_SLIDE.store(start.wrapping_sub(c.base), Release);
    G_CG_SLID.store(true, Release);
    ocerz_log!(
        "cacheguest: the x86_64 cache's window [{}, {}) lies at [{}, {})\n",
        Hx(c.base),
        Hx(c.end),
        Hx(start),
        Hx(start + span)
    );
    true
}

/// Port of C `ocerz_cacheguest_enabled` (src/cacheguest.c:506).
pub fn cacheguest_enabled() -> i32 {
    static ON: OnceLock<bool> = OnceLock::new();
    i32::from(*ON.get_or_init(|| {
        if crate::globals::MODE.load(Relaxed) != crate::mode::MODE_NATIVE as i32
            || getenv(c"OCERZ_NATIVE_CACHE_SWIFT").map(CStr::to_bytes) != Some(b"1")
        {
            return false;
        }
        match G_CG.get_or_init(open_cache) {
            None => diag!("ocerz: native: OCERZ_NATIVE_CACHE_SWIFT=1 but no readable x86_64 shared cache was found\n"),
            Some(c) if c.patches.is_none() => diag!(
                "ocerz: native: OCERZ_NATIVE_CACHE_SWIFT=1 but the x86_64 cache's patch table is not one ocerz reads, \
                 so its libraries are not used\n"
            ),
            Some(c) if !choose_slide(c) => diag!(
                "ocerz: native: OCERZ_NATIVE_CACHE_SWIFT=1 but the guest arena has no room for the x86_64 cache's \
                 window, so its libraries are not used\n"
            ),
            Some(_) => G_CG_PATCHES.store(true, Release),
        }
        G_CG_PATCHES.load(Acquire) && slid()
    }))
}

/// Port of C `ocerz_cacheguest_slide` (src/cacheguest.c:531).
pub fn cacheguest_slide() -> u64 {
    slide()
}

/// Port of C `ocerz_cacheguest_count` (src/cacheguest.c:536).
pub fn cacheguest_count() -> i32 {
    cg().map_or(0, |c| c.img.len() as i32)
}

/// Port of C `ocerz_cacheguest_path` (src/cacheguest.c:541).
///
/// # Safety
///
/// None.
pub unsafe fn cacheguest_path(image: i32) -> *const c_char {
    cg().and_then(|c| c.image(image))
        .map_or(core::ptr::null(), |im| im.path.as_ptr())
}

/// Port of C `ocerz_cacheguest_header` (src/cacheguest.c:546).
pub fn cacheguest_header(image: i32) -> u64 {
    cg().and_then(|c| c.image(image))
        .map_or(0, |im| im.mh.wrapping_add(slide()))
}

/// Port of C `ocerz_cacheguest_find` (src/cacheguest.c:619).
///
/// # Safety
///
/// `path` null or a C string.
pub unsafe fn cacheguest_find(path: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let path = unsafe { cstr_bytes(path) };
    cg().map_or(-1, |c| c.find(path))
}

/// Whether OCERZ_NATIVE_CACHE_SKIP names a fragment of `path`.
fn skipped(path: &[u8]) -> bool {
    let Some(list) = getenv(c"OCERZ_NATIVE_CACHE_SKIP") else {
        return false;
    };
    let list = &list.to_bytes()[..list.to_bytes().len().min(1023)];
    list.split(|&c| c == b':')
        .any(|tok| !tok.is_empty() && path.windows(tok.len()).any(|w| w == tok))
}

/// Port of C `ocerz_cacheguest_wants` (src/cacheguest.c:645): 2 for a Swift library, 1 for another image taken from the
/// cache, 0 otherwise.
///
/// # Safety
///
/// `install_name` null or a C string.
pub unsafe fn cacheguest_wants(install_name: *const c_char) -> i32 {
    if cacheguest_enabled() == 0 {
        return 0;
    }
    let Some(c) = cg() else { return 0 };
    // SAFETY: per the contract.
    let name = unsafe { cstr_bytes(install_name) };
    let Some(im) = c.image(c.find(name)) else { return 0 };
    let path = im.path.to_bytes();
    if skipped(path) {
        return 0;
    }
    if path.starts_with(b"/usr/lib/swift/") {
        return 2;
    }
    if path == b"/usr/lib/system/libcorecrypto.dylib" {
        return 1;
    }
    if path.starts_with(b"/usr/lib/system/") {
        return 0;
    }
    // SAFETY: both C strings.
    let virt =
        unsafe { crate::vdylib::vdylib_have(install_name) != 0 || crate::vdylib::vdylib_have(im.path.as_ptr()) != 0 };
    i32::from(!virt)
}

/// Port of C `ocerz_cacheguest_image_at` (src/cacheguest.c:682).
pub fn cacheguest_image_at(addr: u64) -> i32 {
    match cg() {
        Some(c) if slid() => c.image_at_unslid(addr.wrapping_sub(slide())),
        _ => -1,
    }
}

/// Port of C `ocerz_cacheguest_segment` (src/cacheguest.c:687).
///
/// # Safety
///
/// `name` writable for 17 bytes, `vmaddr` and `vmsize` writable.
pub unsafe fn cacheguest_segment(image: i32, n: i32, name: *mut c_char, vmaddr: *mut u64, vmsize: *mut u64) -> i32 {
    let seg = cg()
        .and_then(|c| c.image(image))
        .and_then(|im| usize::try_from(n).ok().and_then(|n| im.segs.get(n)));
    let Some(s) = seg else { return 0 };
    // SAFETY: per the contract.
    unsafe {
        core::ptr::copy_nonoverlapping(s.name.as_ptr(), name.cast(), 16);
        *name.add(16) = 0;
        *vmaddr = s.vmaddr.wrapping_add(slide());
        *vmsize = s.vmsize;
    }
    1
}

/// Port of C `ocerz_cacheguest_selector_base` (src/cacheguest.c:698).
pub fn cacheguest_selector_base(addr: u64) -> u64 {
    let Some(c) = cg() else { return 0 };
    let unslid = addr.wrapping_sub(slide());
    if !slid() || c.selector_base == 0 || unslid < c.base || unslid >= c.end {
        return 0;
    }
    c.selector_base.wrapping_add(slide())
}

/// The version 2 slide info of a mapping.
struct SlideInfo {
    si: &'static [u8],
    page_size: u64,
    delta_mask: u64,
    delta_shift: u32,
    value_add: u64,
}

impl SlideInfo {
    fn new(si: &'static [u8]) -> Self {
        let delta_mask = rd64(si, 24);
        SlideInfo {
            si,
            page_size: rd32(si, 4).into(),
            delta_mask,
            delta_shift: delta_mask.trailing_zeros().wrapping_sub(2),
            value_add: rd64(si, 32),
        }
    }

    /// The offsets (in 4-byte words) where the chains of page `pg` start.
    fn chains(&self, pg: u64) -> Vec<u16> {
        let si = self.si;
        let (starts_off, starts_n) = (rd32(si, 8) as usize, u64::from(rd32(si, 12)));
        let (extras_off, extras_n) = (rd32(si, 16) as usize, rd32(si, 20) as usize);
        let mut chains = Vec::new();
        if pg >= starts_n {
            return chains;
        }
        let start = rd16(si, starts_off + pg as usize * 2);
        if start == 0x4000 {
            return chains;
        }
        if start & 0x8000 == 0 {
            chains.push(start);
            return chains;
        }
        for idx in usize::from(start & 0x3fff)..extras_n {
            let e = rd16(si, extras_off + idx * 2);
            chains.push(e & 0x3fff);
            if e & 0x8000 != 0 {
                break;
            }
        }
        chains
    }

    /// Walks the chains of page `pg`, whose bytes are `page`, giving each slot's offset and value slid by `by`.
    fn walk(&self, pg: u64, page: &[u8], by: u64, mut slot: impl FnMut(usize, u64)) {
        for start in self.chains(pg) {
            let mut off = u64::from(start) * 4;
            while off + 8 <= self.page_size && off + 8 <= page.len() as u64 {
                let raw = rd64(page, off as usize);
                let mut value = raw & !self.delta_mask;
                if value != 0 {
                    value = value.wrapping_add(self.value_add).wrapping_add(by);
                }
                slot(off as usize, value);
                let delta = (raw & self.delta_mask).wrapping_shr(self.delta_shift);
                if delta == 0 {
                    break;
                }
                off += delta;
            }
        }
    }
}

/// Port of C `ocerz_cacheguest_each_slot` (src/cacheguest.c:830): every pointer of the cache whose slid location is in
/// [lo, hi), read from the cache file's bytes.
///
/// # Safety
///
/// `visit` callable with `ctx`.
pub unsafe fn cacheguest_each_slot(lo: u64, hi: u64, visit: CacheSlotVisit, ctx: *mut c_void) {
    let (Some(c), Some(visit)) = (cg(), visit) else { return };
    let by = slide();
    let mut a = lo.wrapping_sub(by);
    let end = hi.wrapping_sub(by);
    while a < end {
        let Some(m) = c.map_of(a) else { return };
        let mend = (m.addr + m.size).min(end);
        if let Some(si) = m.slide {
            let info = SlideInfo::new(si);
            let mut pg = (a - m.addr) / info.page_size.max(1);
            while info.page_size != 0 && m.addr + pg * info.page_size < mend {
                let page_addr = m.addr + pg * info.page_size;
                if let Some(bytes) = c.view(page_addr, info.page_size) {
                    info.walk(pg, bytes, by, |off, value| {
                        let location = (page_addr + off as u64).wrapping_add(by);
                        if location >= lo && location < hi {
                            // SAFETY: per the contract.
                            unsafe { visit(ctx, location, value) };
                        }
                    });
                }
                pg += 1;
            }
        }
        a = mend;
    }
}

/// Maps the pages [lo, hi) of mapping `m` at their slid addresses.
fn map_run(c: &Cache, m: &CgMap, lo: u64, hi: u64) -> bool {
    let at = lo.wrapping_add(slide());
    let len = hi - lo;
    if crate::mem::map_fixed(at, len, libc::PROT_READ | libc::PROT_WRITE) != OK {
        ocerz_fatal!("cacheguest: cannot map [{}, {})\n", Hx(at), Hx(at + len));
        return false;
    }
    let off = m.fileoff + (lo - m.addr);
    let file = &c.files[m.file];
    let want = crate::mem::g2h(at).cast::<c_void>();
    if let Some(si) = m.slide {
        let Some(src) = file.view.get(off as usize..(off + len) as usize) else {
            return false;
        };
        // SAFETY: `len` bytes were just mapped read-write at `at`, and nothing else has them yet.
        let dst = unsafe { core::slice::from_raw_parts_mut(want.cast::<u8>(), len as usize) };
        dst.copy_from_slice(src);
        let info = SlideInfo::new(si);
        let mut p = 0;
        while info.page_size != 0 && p < len {
            let page = &src[p as usize..];
            info.walk((lo + p - m.addr) / info.page_size, page, slide(), |off, value| {
                dst[p as usize + off..p as usize + off + 8].copy_from_slice(&value.to_le_bytes());
            });
            p += info.page_size;
        }
    } else {
        // SAFETY: replaces the pages just mapped with the cache file's.
        let got = unsafe {
            libc::mmap(
                want,
                len as usize,
                libc::PROT_READ,
                libc::MAP_PRIVATE | libc::MAP_FIXED,
                file.fd,
                off as i64,
            )
        };
        if got != want {
            ocerz_fatal!("cacheguest: cannot map the cache's file at {}\n", Hx(at));
            return false;
        }
        crate::mem::protect(at, len, libc::PROT_READ);
    }
    for p in (lo..hi).step_by(CG_PAGE as usize) {
        let (byte, bit) = c.page_bit(p);
        byte.fetch_or(bit, Release);
    }
    true
}

/// Maps the pages of [lo, hi) not mapped yet.  With `G_CG_LOCK`.
fn map_range(c: &Cache, lo: u64, hi: u64) -> bool {
    let lo = lo & !(CG_PAGE - 1);
    let hi = (hi + CG_PAGE - 1) & !(CG_PAGE - 1);
    let mut p = lo;
    while p < hi {
        if p < c.base || p >= c.end {
            return false;
        }
        if c.page_mapped(p) {
            p += CG_PAGE;
            continue;
        }
        let Some(m) = c.map_of(p) else { return false };
        let mut q = p;
        while q < hi && q < m.addr + m.size && !c.page_mapped(q) {
            q += CG_PAGE;
        }
        if !map_run(c, m, p, q) {
            return false;
        }
        p = q;
    }
    true
}

/// Maps libobjc's pooled strings and canonical protocols.
fn map_objc_strings(c: &Cache) -> bool {
    if c.objc_mapped.load(Acquire) {
        return true;
    }
    let Some(objc) = c.image(c.find(b"/usr/lib/libobjc.A.dylib")) else {
        return false;
    };
    for s in &objc.segs {
        if (s.is("__OBJC_RO") || s.is("__OBJC_RW")) && !map_range(c, s.vmaddr, s.vmaddr + s.vmsize) {
            return false;
        }
    }
    c.objc_mapped.store(true, Release);
    true
}

/// Port of C `ocerz_cacheguest_map_image` (src/cacheguest.c:936).
pub fn cacheguest_map_image(image: i32) -> i32 {
    let Some(c) = cg() else { return -1 };
    let Some(im) = c.image(image) else { return -1 };
    if im.mapped.load(Acquire) {
        return 0;
    }
    let guard = G_CG_LOCK.lock();
    let mut ok = im
        .segs
        .iter()
        .filter(|s| s.vmsize != 0 && !s.is("__LINKEDIT"))
        .all(|s| map_range(c, s.vmaddr, s.vmaddr + s.vmsize));
    let f = im.file;
    if ok && !c.got_mapped[f].load(Acquire) && c.got[f].1 > c.got[f].0 {
        ok = map_range(c, c.got[f].0, c.got[f].1);
        c.got_mapped[f].store(ok, Release);
    }
    ok = ok && map_objc_strings(c);
    if ok {
        im.mapped.store(true, Release);
    }
    drop(guard);
    if ok {
        // SAFETY: a static C string.
        ocerz_log!(
            "cacheguest: mapped {} at {}\n",
            // SAFETY: the image's path, NUL-terminated.
            unsafe { crate::util::cs(im.path.as_ptr()) },
            Hx(im.mh)
        );
    }
    if ok { 0 } else { -1 }
}

fn align8(b: &mut Vec<u8>) {
    b.resize(b.len().next_multiple_of(8), 0);
}

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// The file image of one cache image: its header and load commands, then a __LINKEDIT of its own.
fn build_slice(c: &Cache, im: &CgImage) -> Option<Vec<u8>> {
    let h = c.view(im.mh, 32)?;
    let (ncmds, sizeofcmds) = (rd32(h, 16), rd32(h, 20) as usize);
    let head = 32 + sizeofcmds;
    let mut b = c.view(im.mh, head as u64)?.to_vec();
    align8(&mut b);
    // the load commands: (command, offset, size)
    let mut cmds = Vec::new();
    let mut off = 32;
    for _ in 0..ncmds {
        if off + 8 > head {
            break;
        }
        let (cmd, size) = (rd32(&b, off), rd32(&b, off + 4) as usize);
        if size < 8 || off + size > head {
            break;
        }
        cmds.push((cmd, off, size));
        off += size;
    }
    let (mut le_vmaddr, mut le_fileoff) = (0, 0);
    for &(cmd, off, _) in &cmds {
        if cmd == LC_SEGMENT_64 && b[off + 8..].starts_with(b"__LINKEDIT\0") {
            le_vmaddr = rd64(&b, off + 24);
            le_fileoff = rd64(&b, off + 40);
        }
    }
    // the bytes at file offset `foff` of the image's __LINKEDIT
    let linkedit = |foff: u32, size: u64| {
        if size == 0 {
            return None;
        }
        c.view(le_vmaddr.wrapping_add(u64::from(foff).wrapping_sub(le_fileoff)), size)
    };
    let le_start = b.len();
    for &(cmd, off, csize) in &cmds {
        match cmd {
            LC_DYLD_EXPORTS_TRIE | LC_DYLD_INFO | LC_DYLD_INFO_ONLY => {
                let info = cmd != LC_DYLD_EXPORTS_TRIE;
                if csize < if info { 48 } else { 16 } {
                    continue;
                }
                let toff = rd32(&b, off + if info { 40 } else { 8 });
                let mut tsize = rd32(&b, off + if info { 44 } else { 12 });
                let at = b.len();
                match linkedit(toff, tsize.into()) {
                    Some(trie) => {
                        b.extend_from_slice(trie);
                        align8(&mut b);
                    }
                    None => tsize = 0,
                }
                let at = if tsize != 0 { at as u32 } else { 0 };
                if info {
                    b[off + 8..off + 40].fill(0);
                    put32(&mut b, off + 40, at);
                    put32(&mut b, off + 44, tsize);
                } else {
                    put32(&mut b, off + 8, at);
                    put32(&mut b, off + 12, tsize);
                }
            }
            LC_SYMTAB if csize >= 24 => {
                let (symoff, mut nsyms) = (rd32(&b, off + 8), rd32(&b, off + 12));
                let (stroff, strsize) = (rd32(&b, off + 16), rd32(&b, off + 20));
                let syms = linkedit(symoff, u64::from(nsyms) * 16);
                let strs = linkedit(stroff, strsize.into()).unwrap_or(&[]);
                if syms.is_none() || strs.is_empty() {
                    nsyms = 0;
                }
                let sym_at = b.len();
                b.extend_from_slice(&syms.unwrap_or(&[])[..nsyms as usize * 16]);
                let str_at = b.len();
                b.extend_from_slice(&[0, 0]);
                for k in 0..nsyms as usize {
                    let nl = sym_at + k * 16;
                    let name = until_nul(strs.get(rd32(&b, nl) as usize..).unwrap_or(&[]));
                    let at = (b.len() - str_at) as u32;
                    b.extend_from_slice(name);
                    b.push(0);
                    put32(&mut b, nl, if name.is_empty() { 0 } else { at });
                }
                align8(&mut b);
                let end = b.len();
                put32(&mut b, off + 8, if nsyms != 0 { sym_at as u32 } else { 0 });
                put32(&mut b, off + 12, nsyms);
                put32(&mut b, off + 16, str_at as u32);
                put32(&mut b, off + 20, (end - str_at) as u32);
            }
            // the record of a library the image links lazily, which _dyld_lazy_load reads
            LC_LAZY_LOAD_DYLIB_INFO if csize >= 16 => {
                let doff = rd32(&b, off + 8);
                let mut dsize = rd32(&b, off + 12);
                let at = b.len();
                match linkedit(doff, dsize.into()) {
                    Some(data) => {
                        b.extend_from_slice(data);
                        align8(&mut b);
                    }
                    None => dsize = 0,
                }
                put32(&mut b, off + 8, if dsize != 0 { at as u32 } else { 0 });
                put32(&mut b, off + 12, dsize);
            }
            LC_DYSYMTAB if csize > 32 => b[off + 32..off + csize].fill(0),
            LC_FUNCTION_STARTS
            | LC_DATA_IN_CODE
            | LC_SEGMENT_SPLIT_INFO
            | LC_CODE_SIGNATURE
            | LC_DYLD_CHAINED_FIXUPS
            | LC_DYLIB_CODE_SIGN_DRS
            | LC_LINKER_OPTIMIZATION_HINT
            | LC_ATOM_INFO
                if csize >= 16 =>
            {
                b[off + 8..off + 16].fill(0);
            }
            _ => {}
        }
    }
    let total = b.len();
    for &(cmd, off, csize) in &cmds {
        if cmd != LC_SEGMENT_64 || csize < 64 {
            continue;
        }
        let (mut fileoff, mut filesize) = (0, 0);
        if b[off + 8..].starts_with(b"__TEXT\0") {
            filesize = head as u64;
        } else if b[off + 8..].starts_with(b"__LINKEDIT\0") {
            fileoff = le_start as u64;
            filesize = (total - le_start) as u64;
            put32(&mut b, off + 56, 0);
            put32(&mut b, off + 60, 0);
        }
        put64(&mut b, off + 40, fileoff);
        put64(&mut b, off + 48, filesize);
    }
    Some(b)
}

/// Port of C `ocerz_cacheguest_slice` (src/cacheguest.c:1005): the image as a malloc'd file image the loader can read.
///
/// # Safety
///
/// `len_out` writable.
pub unsafe fn cacheguest_slice(image: i32, len_out: *mut usize) -> *mut u8 {
    // SAFETY: per the contract.
    unsafe {
        *len_out = 0;
        let Some(b) = cg().and_then(|c| c.image(image).and_then(|im| build_slice(c, im))) else {
            return core::ptr::null_mut();
        };
        let p = libc::malloc(b.len()).cast::<u8>();
        if !p.is_null() {
            core::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
            *len_out = b.len();
        }
        p
    }
}

/// The name and implementation offset of the patch table's export `index`.
fn export_name(c: &Cache, pt: &PatchTable, index: u64) -> (Option<&'static CStr>, u32) {
    if index >= pt.exports_n {
        return (None, 0);
    }
    let Some(e) = c.view(pt.exports + index * 8, 8) else {
        return (None, 0);
    };
    let name_off = u64::from(rd32(e, 4) & 0x0fff_ffff);
    let name = if name_off < pt.names_size {
        c.cstr(pt.names + name_off)
    } else {
        None
    };
    (name, rd32(e, 0))
}

fn addend(bits: u32) -> u64 {
    if bits & 1 != 0 {
        0
    } else {
        u64::from((bits >> 9) & 0x7f_ffff)
    }
}

/// Walks every use of `exporter`'s exports in mapped images and mapped GOT pages; `None` once `visit` stops it.
fn each_use(c: &Cache, exporter: usize, mut visit: impl FnMut(&CStr, u64, u64, bool) -> bool) -> Option<()> {
    let pt = c.patches.filter(|_| G_CG_PATCHES.load(Acquire))?;
    let t = c.view(pt.table + exporter as u64 * 16, 16)?;
    let (clients, nclients) = (u64::from(rd32(t, 0)), u64::from(rd32(t, 4)));
    for i in clients..(clients + nclients).min(pt.clients_n) {
        let ce = c.view(pt.clients + i * 12, 12)?;
        let (client, pe, npe) = (rd32(ce, 0), u64::from(rd32(ce, 4)), u64::from(rd32(ce, 8)));
        let Some(im) = c.image(client as i32).filter(|im| im.mapped.load(Acquire)) else {
            continue;
        };
        let client_mh = im.mh.wrapping_add(slide());
        for e in pe..(pe + npe).min(pt.client_exports_n) {
            let x = c.view(pt.client_exports + e * 12, 12)?;
            let (loc, nloc) = (u64::from(rd32(x, 4)), u64::from(rd32(x, 8)));
            let Some(name) = export_name(c, &pt, rd32(x, 0).into()).0 else {
                continue;
            };
            for l in loc..(loc + nloc).min(pt.locations_n) {
                if let Some(le) = c.view(pt.locations + l * 8, 8)
                    && visit(
                        name,
                        client_mh.wrapping_add(rd32(le, 0).into()),
                        addend(rd32(le, 4)),
                        false,
                    )
                {
                    return None;
                }
            }
        }
    }
    let g = c.view(pt.got_clients + exporter as u64 * 8, 8)?;
    let (ge, nge) = (u64::from(rd32(g, 0)), u64::from(rd32(g, 4)));
    for e in ge..(ge + nge).min(pt.got_client_exports_n) {
        let x = c.view(pt.got_client_exports + e * 12, 12)?;
        let mut name = None;
        let (loc, nloc) = (u64::from(rd32(x, 4)), u64::from(rd32(x, 8)));
        for l in loc..(loc + nloc).min(pt.got_locations_n) {
            let le = c.view(pt.got_locations + l * 16, 16)?;
            let at = c.base.wrapping_add(rd64(le, 0));
            if at < c.base || at >= c.end || !c.page_mapped(at & !(CG_PAGE - 1)) {
                continue;
            }
            if name.is_none() {
                name = export_name(c, &pt, rd32(x, 0).into()).0;
            }
            let Some(name) = name else { break };
            if visit(name, at.wrapping_add(slide()), addend(rd32(le, 8)), true) {
                return None;
            }
        }
    }
    Some(())
}

/// Port of C `ocerz_cacheguest_each_use` (src/cacheguest.c:1152).
///
/// # Safety
///
/// `visit` callable with `ctx`.
pub unsafe fn cacheguest_each_use(exporter: i32, visit: CacheUseVisit, ctx: *mut c_void) {
    let (Some(c), Some(visit)) = (cg(), visit) else { return };
    let Some(exporter) = usize::try_from(exporter).ok().filter(|&e| e < c.img.len()) else {
        return;
    };
    each_use(c, exporter, |name, location, addend, got| {
        // SAFETY: per the contract.
        unsafe { visit(ctx, name.as_ptr(), location, addend, i32::from(got)) != 0 }
    });
}

/// Port of C `ocerz_cacheguest_describe` (src/cacheguest.c:1217): names a slid cache address for a report.
///
/// # Safety
///
/// `buf` writable for `n` bytes.
pub unsafe fn cacheguest_describe(at: u64, buf: *mut c_char, n: usize) -> *const c_char {
    let addr = at.wrapping_sub(slide());
    let c = cg();
    let image = c.and_then(|c| c.image(c.image_at_unslid(addr)).map(|im| (c, im)));
    let text = match image {
        None if c.is_some_and(|c| c.map_of(addr).is_some()) => {
            format!(
                "the x86_64 cache at {} (cache address {}), outside every image",
                Hx(at),
                Hx(addr)
            )
        }
        None => format!("{}", Hx(at)),
        Some((c, im)) => {
            let mut best: Option<(&CStr, u64)> = None;
            let index = c.image_at_unslid(addr) as u64;
            if let Some(pt) = c.patches.filter(|_| G_CG_PATCHES.load(Acquire))
                && let Some(t) = c.view(pt.table + index * 16, 16)
            {
                let (ex, nex) = (u64::from(rd32(t, 8)), u64::from(rd32(t, 12)));
                for k in ex..ex + nex {
                    let (name, imp) = export_name(c, &pt, k);
                    let found = im.mh + u64::from(imp);
                    if let Some(name) = name
                        && found <= addr
                        && best.is_none_or(|(_, b)| found > b)
                    {
                        best = Some((name, found));
                    }
                }
            }
            let path = im.path.to_string_lossy();
            let leaf = path.rsplit('/').next().unwrap_or(&path);
            match best {
                Some((name, found)) => format!("{leaf} {}+{}", name.to_string_lossy(), Hx(addr - found)),
                None => format!("{leaf}+{}", Hx(addr.wrapping_sub(im.mh))),
            }
        }
    };
    // SAFETY: per the contract.
    unsafe { cbuf_set_raw(buf, n, text.as_bytes()) };
    buf
}

/// Port of C `ocerz_cacheguest_logging` (src/cacheguest.c:1256).
pub fn cacheguest_logging() -> i32 {
    cg_logging()
}

/// Port of C `ocerz_cacheguest_mapped` (src/cacheguest.c:1261).
pub fn cacheguest_mapped(at: u64) -> i32 {
    let Some(c) = cg() else { return 0 };
    let addr = at.wrapping_sub(slide());
    if !slid() || addr < c.base || addr >= c.end {
        return 0;
    }
    i32::from(c.page_mapped(addr & !(CG_PAGE - 1)))
}

/// Port of C `ocerz_cacheguest_peek_pointer` (src/cacheguest.c:1269): the pointer the slot at `at` will hold.
pub fn cacheguest_peek_pointer(at: u64) -> u64 {
    let addr = at.wrapping_sub(slide());
    let Some(c) = cg().filter(|_| slid()) else { return 0 };
    let Some(m) = c.map_of(addr) else { return 0 };
    let Some(p) = c.view(addr, 8) else { return 0 };
    let raw = rd64(p, 0);
    let Some(si) = m.slide else { return raw };
    let value = raw & !rd64(si, 24);
    if value != 0 {
        value.wrapping_add(rd64(si, 32)).wrapping_add(slide())
    } else {
        0
    }
}

/// Port of C `ocerz_cacheguest_peek_cstr` (src/cacheguest.c:1283).
///
/// # Safety
///
/// None.
pub unsafe fn cacheguest_peek_cstr(at: u64) -> *const c_char {
    cg().filter(|_| slid())
        .and_then(|c| c.cstr(at.wrapping_sub(slide())))
        .map_or(core::ptr::null(), CStr::as_ptr)
}

/// The export trie LC_DYLD_EXPORTS_TRIE names in a file image built by [`build_slice`].
fn slice_trie(slice: &[u8]) -> &[u8] {
    let (mut toff, mut tsize) = (0, 0);
    let mut off = 32;
    for _ in 0..rd32(slice, 16) {
        let size = rd32(slice, off + 4) as usize;
        if size < 8 {
            break;
        }
        if rd32(slice, off) == LC_DYLD_EXPORTS_TRIE {
            toff = rd32(slice, off + 8) as usize;
            tsize = rd32(slice, off + 12) as usize;
        }
        off += size;
    }
    slice.get(toff..toff + tsize).unwrap_or(&[])
}

/// Port of C `ocerz_cacheguest_exports_swift` (src/cacheguest.c:1289): whether an image's export trie has a node for the
/// prefix `_$s`, that is, whether it exports Swift names.
pub fn cacheguest_exports_swift(image: i32) -> i32 {
    let Some(c) = cg() else { return 0 };
    let Some(im) = c.image(image) else { return 0 };
    let known = im.exports_swift.load(Acquire);
    if known != 0 {
        return i32::from(known - 1);
    }
    let Some(slice) = build_slice(c, im) else { return 0 };
    let trie = slice_trie(&slice);
    let mut want: &[u8] = b"_$s";
    let mut off = 0;
    let mut found = false;
    while !found {
        let Some(node) = trie_node(trie, off) else { break };
        if want.is_empty() {
            found = true;
            break;
        }
        let next = node.edges.iter().find(|(edge, _)| {
            let common = edge.len().min(want.len());
            want[..common] == edge[..common]
        });
        let Some(&(edge, child)) = next else { break };
        found = edge.len() >= want.len();
        want = &want[edge.len().min(want.len())..];
        off = child;
    }
    im.exports_swift.store(u8::from(found) + 1, Release);
    i32::from(found)
}

/// Counts the names of an export trie as Swift (`_$s`) or not.
fn trie_count(trie: &[u8], off: u64, name: &mut Vec<u8>, depth: u32, swift: &mut u32, other: &mut u32) {
    if depth > 256 {
        return;
    }
    let Some(node) = trie_node(trie, off) else { return };
    if !node.terminal.is_empty() {
        if name.starts_with(b"_$s") {
            *swift += 1;
        } else {
            *other += 1;
        }
    }
    let len = name.len();
    for (edge, child) in node.edges {
        if len + edge.len() >= 1024 {
            return;
        }
        name.extend_from_slice(edge);
        trie_count(trie, child, name, depth + 1, swift, other);
        name.truncate(len);
    }
}

/// Port of C `ocerz_cacheguest_swift_only` (src/cacheguest.c:1394): whether an image's API is Swift and nothing else: it
/// exports Swift names and fewer than 50 others, as the Swift overlays and Combine, CollectionsInternal or
/// RuntimeInternal do, and SkyLight, with 2426 C names beside its 488 Swift ones, does not.
pub fn cacheguest_swift_only(image: i32) -> i32 {
    let Some(c) = cg() else { return 0 };
    let Some(im) = c.image(image) else { return 0 };
    let known = im.swift_only.load(Acquire);
    if known != 0 {
        return i32::from(known - 1);
    }
    let (mut swift, mut other) = (0, 0);
    if let Some(slice) = build_slice(c, im) {
        trie_count(slice_trie(&slice), 0, &mut Vec::new(), 0, &mut swift, &mut other);
    }
    let answer = swift > 0 && other < 50;
    im.swift_only.store(u8::from(answer) + 1, Release);
    i32::from(answer)
}

// ---- re-exported aliases ----
// The patch table names a use by the export of the image that implements it, and libSystem's members implement several
// functions under names of their own: libsystem_c's strncmp is a re-export of libsystem_platform's _platform_strncmp,
// so a library that called strncmp has a GOT slot listed under _platform_strncmp, a name libSystem's database knows
// only as a stub.  The aliases are read from the export tries of libSystem's members: every re-export that renames, as
// (implementing image, its name, the alias).

struct CgAlias {
    image: i32,
    name: Vec<u8>,
    alias: CString,
}

/// Collects the renaming re-exports below the node at `off`, `deps` being the image's linked libraries.
fn trie_aliases(
    c: &Cache,
    trie: &[u8],
    deps: &[&[u8]],
    off: u64,
    name: &mut Vec<u8>,
    depth: u32,
    out: &mut Vec<CgAlias>,
) {
    if depth > 256 {
        return;
    }
    let Some(node) = trie_node(trie, off) else { return };
    if !node.terminal.is_empty() {
        let t = node.terminal;
        let mut p = 0;
        let flags = uleb(t, &mut p);
        if flags & 0x08 != 0 {
            let ordinal = uleb(t, &mut p) as usize;
            let imported = until_nul(t.get(p..).unwrap_or(&[]));
            if !imported.is_empty() && imported != name.as_slice() && ordinal >= 1 && ordinal <= deps.len() {
                let target = c.find(deps[ordinal - 1]);
                if target >= 0
                    && let Ok(alias) = CString::new(name.clone())
                {
                    out.push(CgAlias {
                        image: target,
                        name: imported.to_vec(),
                        alias,
                    });
                }
            }
        }
    }
    let len = name.len();
    for (edge, child) in node.edges {
        if len + edge.len() >= 1024 {
            return;
        }
        name.extend_from_slice(edge);
        trie_aliases(c, trie, deps, child, name, depth + 1, out);
        name.truncate(len);
    }
}

fn build_aliases(c: &Cache) -> Vec<CgAlias> {
    let mut out = Vec::new();
    for im in c
        .img
        .iter()
        .filter(|im| im.path.to_bytes().starts_with(b"/usr/lib/system/"))
    {
        let Some((_, cmds)) = c.commands(im.mh) else { continue };
        let mut deps: Vec<&[u8]> = Vec::new();
        let (mut le_vmaddr, mut le_fileoff, mut toff, mut tsize) = (0, 0, 0, 0);
        for (cmd, lc) in cmds {
            if matches!(
                cmd,
                LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB | LC_LOAD_UPWARD_DYLIB
            ) && deps.len() < 64
            {
                deps.push(until_nul(lc.get(rd32(lc, 8) as usize..).unwrap_or(&[])));
            } else if cmd == LC_SEGMENT_64 && lc.get(8..).is_some_and(|n| n.starts_with(b"__LINKEDIT\0")) {
                le_vmaddr = rd64(lc, 24);
                le_fileoff = rd64(lc, 40);
            } else if cmd == LC_DYLD_EXPORTS_TRIE {
                toff = rd32(lc, 8);
                tsize = rd32(lc, 12);
            } else if (cmd == LC_DYLD_INFO || cmd == LC_DYLD_INFO_ONLY) && toff == 0 {
                toff = rd32(lc, 40);
                tsize = rd32(lc, 44);
            }
        }
        if tsize == 0 {
            continue;
        }
        let at = le_vmaddr + u64::from(toff).wrapping_sub(le_fileoff);
        if let Some(trie) = c.view(at, tsize.into()) {
            trie_aliases(c, trie, &deps, 0, &mut Vec::new(), 0, &mut out);
        }
    }
    out
}

/// Port of C `ocerz_cacheguest_alias` (src/cacheguest.c:1490): the `nth` other name libSystem's members give `name` of
/// `image`, or null.
///
/// # Safety
///
/// `name` a C string.
pub unsafe fn cacheguest_alias(image: i32, name: *const c_char, nth: i32) -> *const c_char {
    static ALIASES: OnceLock<Vec<CgAlias>> = OnceLock::new();
    let Some(c) = cg() else { return core::ptr::null() };
    // SAFETY: per the contract.
    let name = unsafe { cstr_bytes(name) };
    let Ok(nth) = usize::try_from(nth) else {
        return core::ptr::null();
    };
    ALIASES
        .get_or_init(|| build_aliases(c))
        .iter()
        .filter(|a| a.image == image && a.name == name)
        .nth(nth)
        .map_or(core::ptr::null(), |a| a.alias.as_ptr())
}

/// Port of C `ocerz_cacheguest_objc_header` (src/cacheguest.c:1500): the slid header of the mapped image that has the
/// Objective-C header index `index`.
pub fn cacheguest_objc_header(index: u32) -> u64 {
    let Some(c) = cg().filter(|_| slid()) else { return 0 };
    let opt = rd64(c.hdr, 0x1d0);
    let Some(oo) = (if opt != 0 { c.view(c.base + opt, 0x10) } else { None }) else {
        return 0;
    };
    let table = c.base + rd64(oo, 8);
    let Some(t) = c.view(table, 8) else { return 0 };
    if index >= rd32(t, 0) || rd32(t, 4) < 8 {
        return 0;
    }
    let entry = table + 8 + u64::from(index) * u64::from(rd32(t, 4));
    let Some(e) = c.view(entry, 8) else { return 0 };
    let mh = entry.wrapping_add(rd64(e, 0));
    match c.image(c.image_at_unslid(mh)) {
        Some(im) if im.mapped.load(Acquire) && im.mh == mh => mh.wrapping_add(slide()),
        _ => 0,
    }
}
