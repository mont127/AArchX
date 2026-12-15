//! Mach-O image loading for the guest: pick the x86_64 slice out of a fat
//! binary, read the load commands, and lay the segments out in guest memory.
//! Reads are done at explicit offsets rather than by mapping the file, so a fat
//! slice needs no separate mapping and a truncated or malformed image fails the
//! read instead of faulting later.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use core::ffi::CStr;
use std::ffi::OsStr;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;

use crate::macho::*;
use crate::mem::{map_fixed, ocerz_g2h, protect};
use crate::types::{EFORMAT, EIO, ENOMEM, OK};

/// C `OcerzImage` (loader.h:11).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub entry: u64,
    pub entry_is_unixthread: i32,
    pub mh_gaddr: u64,
    pub vmaddr_lo: u64,
    pub vmaddr_hi: u64,
    pub slide: u64,
    pub is_pie: i32,
    pub path: [c_char; 1024],
}

const _: () = {
    assert!(core::mem::offset_of!(Image, entry) == 0);
    assert!(core::mem::offset_of!(Image, entry_is_unixthread) == 8);
    assert!(core::mem::offset_of!(Image, mh_gaddr) == 16);
    assert!(core::mem::offset_of!(Image, vmaddr_lo) == 24);
    assert!(core::mem::offset_of!(Image, vmaddr_hi) == 32);
    assert!(core::mem::offset_of!(Image, slide) == 40);
    assert!(core::mem::offset_of!(Image, is_pie) == 48);
    assert!(core::mem::offset_of!(Image, path) == 52);
    assert!(core::mem::size_of::<Image>() == 1080);
    assert!(core::mem::align_of::<Image>() == 8);
};

impl Default for Image {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OCERZ_X86_THREAD_STATE64` (src/loader.c:20).
const X86_THREAD_STATE64: u64 = 4u64;

/// C `OCERZ_X86_THREAD_STATE64_RIP_INDEX` (src/loader.c:21).
const X86_THREAD_STATE64_RIP_INDEX: u64 = 16u64;

/// Port of C `swap32` (src/loader.c:23).
fn swap32(v: u32) -> u32 {
    v.swap_bytes()
}

/// Port of C `swap64` (src/loader.c:29).
fn swap64(v: u64) -> u64 {
    v.swap_bytes()
}

/// Port of C `read_exact` (src/loader.c:34): `EIO` on a read error, `EFORMAT` when the file ends first.
fn read_exact(file: &File, buf: &mut [u8], off: u64) -> i32 {
    let mut got = 0;
    while got < buf.len() {
        match file.read_at(&mut buf[got..], off + got as u64) {
            Ok(0) => return EFORMAT,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return EIO,
        }
    }
    OK
}

/// Reads a plain-data `T` at `off`.
fn read_pod<T: Copy + Default>(file: &File, off: u64) -> Result<T, i32> {
    let mut v = T::default();
    // SAFETY: `T` is a `#[repr(C)]` record of integers, so any bytes form a valid value.
    let bytes = unsafe { core::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), core::mem::size_of::<T>()) };
    match read_exact(file, bytes, off) {
        OK => Ok(v),
        r => Err(r),
    }
}

/// Port of C `select_fat_slice` (src/loader.c:49): the file offset of the x86_64 slice.
fn select_fat_slice(file: &File, magic: u32) -> Result<u64, i32> {
    let is_64 = magic == FAT_MAGIC_64 || magic == FAT_CIGAM_64;
    let Ok(fh) = read_pod::<FatHeader>(file, 0) else {
        ocerz_fatal!("truncated fat header\n");
        return Err(EFORMAT);
    };
    let nfat = swap32(fh.nfat_arch);
    if nfat == 0 || nfat > 64 {
        ocerz_fatal!("implausible fat arch count {}\n", nfat);
        return Err(EFORMAT);
    }
    let mut off = core::mem::size_of::<FatHeader>() as u64;
    for _ in 0..nfat {
        if is_64 {
            let fa = read_pod::<FatArch64>(file, off).map_err(|_| EFORMAT)?;
            off += core::mem::size_of::<FatArch64>() as u64;
            if swap32(fa.cputype as u32) as i32 == CPU_TYPE_X86_64 {
                return Ok(swap64(fa.offset));
            }
        } else {
            let fa = read_pod::<FatArch>(file, off).map_err(|_| EFORMAT)?;
            off += core::mem::size_of::<FatArch>() as u64;
            if swap32(fa.cputype as u32) as i32 == CPU_TYPE_X86_64 {
                return Ok(u64::from(swap32(fa.offset)));
            }
        }
    }
    ocerz_fatal!("fat binary contains no x86_64 slice\n");
    Err(EFORMAT)
}

/// Port of C `ocerz_load_image` (src/loader.c:88).
///
/// # Safety
///
/// `path` must be a NUL-terminated string and `img` valid for writes.
pub unsafe fn load_image(path: *const c_char, img: *mut Image) -> i32 {
    // SAFETY: per the contract.
    let (path, img) = unsafe { (CStr::from_ptr(path), &mut *img) };
    match load_image_inner(path, img) {
        Ok(()) => OK,
        Err(r) => r,
    }
}

fn load_image_inner(path: &CStr, img: &mut Image) -> Result<(), i32> {
    let disp = path.to_string_lossy();
    let Ok(file) = File::open(OsStr::from_bytes(path.to_bytes())) else {
        ocerz_fatal!("cannot open {}\n", disp);
        return Err(EIO);
    };

    *img = Image::default();
    let real = std::fs::canonicalize(OsStr::from_bytes(path.to_bytes()));
    let src: Vec<u8> = match &real {
        Ok(r) => r.as_os_str().as_bytes().to_vec(),
        Err(_) => path.to_bytes().to_vec(),
    };
    let n = src.len().min(img.path.len() - 1);
    for (d, &b) in img.path.iter_mut().zip(&src[..n]) {
        *d = b as c_char;
    }
    img.path[n] = 0;

    let Ok(magic) = read_pod::<u32>(&file, 0) else {
        ocerz_fatal!("cannot read magic from {}\n", disp);
        return Err(EFORMAT);
    };

    let mut slice_off = 0;
    if matches!(magic, FAT_MAGIC | FAT_CIGAM | FAT_MAGIC_64 | FAT_CIGAM_64) {
        slice_off = select_fat_slice(&file, magic)?;
    }

    let Ok(mh) = read_pod::<MachHeader64>(&file, slice_off) else {
        ocerz_fatal!("truncated mach_header_64\n");
        return Err(EFORMAT);
    };
    if mh.magic != MH_MAGIC_64 {
        ocerz_fatal!("not a 64-bit Mach-O (magic {})\n", Hx(u64::from(mh.magic)));
        return Err(EFORMAT);
    }
    if mh.cputype != CPU_TYPE_X86_64 {
        ocerz_fatal!("not an x86_64 image (cputype {})\n", Hx(u64::from(mh.cputype as u32)));
        return Err(EFORMAT);
    }
    if mh.filetype != MH_EXECUTE && mh.filetype != MH_DYLINKER {
        ocerz_fatal!(
            "unsupported filetype {} (need MH_EXECUTE or MH_DYLINKER)\n",
            Hx(u64::from(mh.filetype))
        );
        return Err(EFORMAT);
    }

    img.is_pie = i32::from(mh.flags & MH_PIE != 0);
    img.slide = 0;

    let sizeofcmds = mh.sizeofcmds;
    if sizeofcmds == 0 || sizeofcmds > (16u32 << 20) {
        ocerz_fatal!("implausible sizeofcmds {}\n", sizeofcmds);
        return Err(EFORMAT);
    }
    let mh_size = core::mem::size_of::<MachHeader64>() as u64;
    let mut cmds = vec![0u8; sizeofcmds as usize];
    if read_exact(&file, &mut cmds, slice_off + mh_size) != OK {
        ocerz_fatal!("truncated load commands\n");
        return Err(EFORMAT);
    }

    let mut vmaddr_lo = u64::MAX;
    let mut vmaddr_hi = 0u64;
    let mut have_range = false;
    let mut have_mh = false;
    let mut entry_found = false;
    let mut entry = 0u64;
    let mut entry_is_unixthread = false;
    let mut main_entryoff = 0u64;
    let mut have_main = false;

    let lc_size = core::mem::size_of::<LoadCommand>();
    let mut off = 0usize;
    for i in 0..mh.ncmds {
        if off + lc_size > sizeofcmds as usize {
            ocerz_fatal!("load command {} runs past sizeofcmds\n", i);
            return Err(EFORMAT);
        }
        let lc: LoadCommand = read_at(&cmds, off).ok_or(EFORMAT)?;
        let end = off + lc.cmdsize as usize;
        if (lc.cmdsize as usize) < lc_size || end > sizeofcmds as usize {
            ocerz_fatal!("load command {} has bad cmdsize {}\n", i, lc.cmdsize);
            return Err(EFORMAT);
        }

        if lc.cmd == LC_SEGMENT_64 {
            if (lc.cmdsize as usize) < core::mem::size_of::<SegmentCommand64>() {
                ocerz_fatal!("LC_SEGMENT_64 too small\n");
                return Err(EFORMAT);
            }
            let sc: SegmentCommand64 = read_at(&cmds, off).ok_or(EFORMAT)?;
            if sc.vmaddr == 0 && sc.initprot == 0 {
                off = end;
                continue;
            }
            vmaddr_lo = vmaddr_lo.min(sc.vmaddr);
            if sc.vmaddr.wrapping_add(sc.vmsize) > vmaddr_hi {
                vmaddr_hi = sc.vmaddr.wrapping_add(sc.vmsize);
            }
            have_range = true;
            if sc.fileoff == 0 {
                img.mh_gaddr = sc.vmaddr;
                have_mh = true;
            }
        } else if lc.cmd == LC_UNIXTHREAD {
            let mut p = off + core::mem::size_of::<ThreadCommand>();
            while p + 8 <= end {
                let flavor: u32 = read_at(&cmds, p).ok_or(EFORMAT)?;
                let count: u32 = read_at(&cmds, p + 4).ok_or(EFORMAT)?;
                let body = p as u64 + 8;
                let regbytes = u64::from(count) * 4;
                if body + regbytes > end as u64 {
                    ocerz_fatal!("LC_UNIXTHREAD flavor block runs past command\n");
                    return Err(EFORMAT);
                }
                if u64::from(flavor) == X86_THREAD_STATE64 {
                    let rip_off = body + X86_THREAD_STATE64_RIP_INDEX * 8;
                    if rip_off + 8 > end as u64 {
                        ocerz_fatal!("x86_THREAD_STATE64 too short for rip\n");
                        return Err(EFORMAT);
                    }
                    entry = read_at(&cmds, rip_off as usize).ok_or(EFORMAT)?;
                    entry_found = true;
                    entry_is_unixthread = true;
                }
                p = (body + regbytes) as u32 as usize;
            }
        } else if lc.cmd == LC_MAIN {
            if (lc.cmdsize as usize) < core::mem::size_of::<EntryPointCommand>() {
                ocerz_fatal!("LC_MAIN too small\n");
                return Err(EFORMAT);
            }
            let ec: EntryPointCommand = read_at(&cmds, off).ok_or(EFORMAT)?;
            main_entryoff = ec.entryoff;
            have_main = true;
        }
        off = end;
    }

    if !have_range || !have_mh {
        ocerz_fatal!("image has no mappable segments or no __TEXT at fileoff 0\n");
        return Err(EFORMAT);
    }

    if !entry_found {
        if have_main {
            entry = img.mh_gaddr.wrapping_add(main_entryoff);
            entry_is_unixthread = false;
        } else {
            ocerz_fatal!("image has neither LC_UNIXTHREAD nor LC_MAIN entry\n");
            return Err(EFORMAT);
        }
    }

    img.vmaddr_lo = vmaddr_lo.wrapping_add(img.slide);
    img.vmaddr_hi = vmaddr_hi.wrapping_add(img.slide);
    img.mh_gaddr = img.mh_gaddr.wrapping_add(img.slide);
    img.entry = entry.wrapping_add(img.slide);
    img.entry_is_unixthread = i32::from(entry_is_unixthread);

    if map_fixed(
        img.vmaddr_lo,
        img.vmaddr_hi - img.vmaddr_lo,
        libc::PROT_READ | libc::PROT_WRITE,
    ) != OK
    {
        ocerz_fatal!(
            "cannot map guest range [{}, {})\n",
            Hx(img.vmaddr_lo),
            Hx(img.vmaddr_hi)
        );
        return Err(ENOMEM);
    }

    // The C rereads the commands here; the copy already read is identical, so it is reused.
    let cmds_ref: &[u8] = &cmds;
    let segments = || {
        let mut off = 0usize;
        (0..mh.ncmds).filter_map(move |_| {
            let lc: LoadCommand = read_at(cmds_ref, off)?;
            let at = off;
            off += lc.cmdsize as usize;
            if lc.cmd != LC_SEGMENT_64 {
                return None;
            }
            let sc: SegmentCommand64 = read_at(cmds_ref, at)?;
            (!(sc.vmaddr == 0 && sc.initprot == 0)).then_some(sc)
        })
    };

    for sc in segments() {
        let vmaddr = sc.vmaddr.wrapping_add(img.slide);
        if sc.filesize > 0 {
            // SAFETY: the segment lies inside the range just mapped read-write by `map_fixed`.
            let dst = unsafe { core::slice::from_raw_parts_mut(ocerz_g2h(vmaddr).cast::<u8>(), sc.filesize as usize) };
            if read_exact(&file, dst, slice_off + sc.fileoff) != OK {
                ocerz_fatal!("cannot read segment data\n");
                return Err(EIO);
            }
        }
        ocerz_log!(
            "segment {:<16} vmaddr={} vmsize={} fileoff={} filesize={} prot={}{}{}\n",
            String::from_utf8_lossy(name16(&sc.segname)),
            Hx(vmaddr),
            Hx(sc.vmsize),
            Hx(sc.fileoff),
            Hx(sc.filesize),
            if sc.initprot & VM_PROT_READ != 0 { 'r' } else { '-' },
            if sc.initprot & VM_PROT_WRITE != 0 { 'w' } else { '-' },
            if sc.initprot & VM_PROT_EXECUTE != 0 { 'x' } else { '-' }
        );
    }

    for writable in [false, true] {
        for sc in segments() {
            if (sc.initprot & VM_PROT_WRITE != 0) == writable {
                protect(sc.vmaddr.wrapping_add(img.slide), sc.vmsize, sc.initprot);
            }
        }
    }

    ocerz_log!(
        "loaded {} entry={} mh={} range=[{},{}) {} pie={}\n",
        // SAFETY: `path` was NUL-terminated above.
        unsafe { CStr::from_ptr(img.path.as_ptr()) }.to_string_lossy(),
        Hx(img.entry),
        Hx(img.mh_gaddr),
        Hx(img.vmaddr_lo),
        Hx(img.vmaddr_hi),
        if entry_is_unixthread { "unixthread" } else { "lc_main" },
        img.is_pie
    );
    Ok(())
}
