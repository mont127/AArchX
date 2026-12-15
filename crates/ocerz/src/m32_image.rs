//! m32's i386 images (src/m32_dyld.c), shared by the m32 files only.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `M32_MAX_IMAGES`.
pub const M32_MAX_IMAGES: u64 = 256u64;

/// C `M32_MAX_SEGS`.
pub const M32_MAX_SEGS: u64 = 16u64;

/// C `M32_MAX_SECTS`.
pub const M32_MAX_SECTS: u64 = 96u64;

/// C `M32_MAX_DEPS`.
pub const M32_MAX_DEPS: u64 = 64u64;

/// C `M32_MAX_RPATHS`.
pub const M32_MAX_RPATHS: u64 = 8u64;

/// C `M32Seg` (m32_image.h:16).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Seg {
    pub name: [c_char; 17],
    pub vmaddr: u32,
    pub vmsize: u32,
    pub fileoff: u32,
    pub filesize: u32,
    pub initprot: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Seg, name) == 0);
    assert!(core::mem::offset_of!(M32Seg, vmaddr) == 20);
    assert!(core::mem::offset_of!(M32Seg, vmsize) == 24);
    assert!(core::mem::offset_of!(M32Seg, fileoff) == 28);
    assert!(core::mem::offset_of!(M32Seg, filesize) == 32);
    assert!(core::mem::offset_of!(M32Seg, initprot) == 36);
    assert!(core::mem::size_of::<M32Seg>() == 40);
    assert!(core::mem::align_of::<M32Seg>() == 4);
};

impl Default for M32Seg {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `M32Sect` (m32_image.h:21).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Sect {
    pub seg: [c_char; 17],
    pub name: [c_char; 17],
    pub addr: u32,
    pub size: u32,
    pub offset: u32,
    pub flags: u32,
    pub reserved1: u32,
    pub reserved2: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Sect, seg) == 0);
    assert!(core::mem::offset_of!(M32Sect, name) == 17);
    assert!(core::mem::offset_of!(M32Sect, addr) == 36);
    assert!(core::mem::offset_of!(M32Sect, size) == 40);
    assert!(core::mem::offset_of!(M32Sect, offset) == 44);
    assert!(core::mem::offset_of!(M32Sect, flags) == 48);
    assert!(core::mem::offset_of!(M32Sect, reserved1) == 52);
    assert!(core::mem::offset_of!(M32Sect, reserved2) == 56);
    assert!(core::mem::size_of::<M32Sect>() == 60);
    assert!(core::mem::align_of::<M32Sect>() == 4);
};

impl Default for M32Sect {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `M32Image` (m32_image.h:27).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Image {
    pub path: [c_char; 1024],
    pub install_name: [c_char; 1024],
    pub buf: *mut u8,
    pub file: *const u8,
    pub flen: usize,
    pub filetype: u32,
    pub slide: i32,
    pub base: u32,
    pub lo: u32,
    pub hi: u32,
    pub entry_main: u32,
    pub entry_main_off: u32,
    pub entry_thread: u32,
    pub has_main: i32,
    pub has_dylinker: i32,
    pub seg: [M32Seg; 16],
    pub nseg: i32,
    pub sect: [M32Sect; 96],
    pub nsect: i32,
    pub rebase_off: u32,
    pub rebase_size: u32,
    pub bind_off: u32,
    pub bind_size: u32,
    pub weak_off: u32,
    pub weak_size: u32,
    pub lazy_off: u32,
    pub lazy_size: u32,
    pub export_off: u32,
    pub export_size: u32,
    pub symoff: u32,
    pub nsyms: u32,
    pub stroff: u32,
    pub strsize: u32,
    pub symhash: *mut u32,
    pub symhash_mask: u32,
    pub byaddr: *mut [u32; 2],
    pub nbyaddr: u32,
    pub byaddr_built: i32,
    pub indirectsymoff: u32,
    pub nindirectsyms: u32,
    pub extreloff: u32,
    pub nextrel: u32,
    pub locreloff: u32,
    pub nlocrel: u32,
    pub has_dyld_info: i32,
    pub deps: [*mut c_char; 64],
    pub dep_weak: [i32; 64],
    pub dep_reexport: [i32; 64],
    pub dep_img: [*mut M32Image; 64],
    pub ndeps: i32,
    pub rpath: [*mut c_char; 8],
    pub nrpath: i32,
    pub runtime_cxx: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Image, path) == 0);
    assert!(core::mem::offset_of!(M32Image, install_name) == 1024);
    assert!(core::mem::offset_of!(M32Image, buf) == 2048);
    assert!(core::mem::offset_of!(M32Image, file) == 2056);
    assert!(core::mem::offset_of!(M32Image, flen) == 2064);
    assert!(core::mem::offset_of!(M32Image, filetype) == 2072);
    assert!(core::mem::offset_of!(M32Image, slide) == 2076);
    assert!(core::mem::offset_of!(M32Image, base) == 2080);
    assert!(core::mem::offset_of!(M32Image, lo) == 2084);
    assert!(core::mem::offset_of!(M32Image, hi) == 2088);
    assert!(core::mem::offset_of!(M32Image, entry_main) == 2092);
    assert!(core::mem::offset_of!(M32Image, entry_main_off) == 2096);
    assert!(core::mem::offset_of!(M32Image, entry_thread) == 2100);
    assert!(core::mem::offset_of!(M32Image, has_main) == 2104);
    assert!(core::mem::offset_of!(M32Image, has_dylinker) == 2108);
    assert!(core::mem::offset_of!(M32Image, seg) == 2112);
    assert!(core::mem::offset_of!(M32Image, nseg) == 2752);
    assert!(core::mem::offset_of!(M32Image, sect) == 2756);
    assert!(core::mem::offset_of!(M32Image, nsect) == 8516);
    assert!(core::mem::offset_of!(M32Image, rebase_off) == 8520);
    assert!(core::mem::offset_of!(M32Image, rebase_size) == 8524);
    assert!(core::mem::offset_of!(M32Image, bind_off) == 8528);
    assert!(core::mem::offset_of!(M32Image, bind_size) == 8532);
    assert!(core::mem::offset_of!(M32Image, weak_off) == 8536);
    assert!(core::mem::offset_of!(M32Image, weak_size) == 8540);
    assert!(core::mem::offset_of!(M32Image, lazy_off) == 8544);
    assert!(core::mem::offset_of!(M32Image, lazy_size) == 8548);
    assert!(core::mem::offset_of!(M32Image, export_off) == 8552);
    assert!(core::mem::offset_of!(M32Image, export_size) == 8556);
    assert!(core::mem::offset_of!(M32Image, symoff) == 8560);
    assert!(core::mem::offset_of!(M32Image, nsyms) == 8564);
    assert!(core::mem::offset_of!(M32Image, stroff) == 8568);
    assert!(core::mem::offset_of!(M32Image, strsize) == 8572);
    assert!(core::mem::offset_of!(M32Image, symhash) == 8576);
    assert!(core::mem::offset_of!(M32Image, symhash_mask) == 8584);
    assert!(core::mem::offset_of!(M32Image, byaddr) == 8592);
    assert!(core::mem::offset_of!(M32Image, nbyaddr) == 8600);
    assert!(core::mem::offset_of!(M32Image, byaddr_built) == 8604);
    assert!(core::mem::offset_of!(M32Image, indirectsymoff) == 8608);
    assert!(core::mem::offset_of!(M32Image, nindirectsyms) == 8612);
    assert!(core::mem::offset_of!(M32Image, extreloff) == 8616);
    assert!(core::mem::offset_of!(M32Image, nextrel) == 8620);
    assert!(core::mem::offset_of!(M32Image, locreloff) == 8624);
    assert!(core::mem::offset_of!(M32Image, nlocrel) == 8628);
    assert!(core::mem::offset_of!(M32Image, has_dyld_info) == 8632);
    assert!(core::mem::offset_of!(M32Image, deps) == 8640);
    assert!(core::mem::offset_of!(M32Image, dep_weak) == 9152);
    assert!(core::mem::offset_of!(M32Image, dep_reexport) == 9408);
    assert!(core::mem::offset_of!(M32Image, dep_img) == 9664);
    assert!(core::mem::offset_of!(M32Image, ndeps) == 10176);
    assert!(core::mem::offset_of!(M32Image, rpath) == 10184);
    assert!(core::mem::offset_of!(M32Image, nrpath) == 10248);
    assert!(core::mem::offset_of!(M32Image, runtime_cxx) == 10252);
    assert!(core::mem::size_of::<M32Image>() == 10256);
    assert!(core::mem::align_of::<M32Image>() == 8);
};

impl Default for M32Image {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}
