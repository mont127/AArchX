//! The real library on the machine running the generator: whether it has a symbol, and whether the symbol is code.

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::atomic::{AtomicPtr, Ordering};

static HOST: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Opens the host's library, or returns the loader's message.
pub fn open(install: &str) -> Result<(), String> {
    let path = CString::new(install).unwrap_or_default();
    // SAFETY: a NUL-terminated path; dlerror's string is copied before any other loader call.
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
    if handle.is_null() {
        // SAFETY: dlopen has just failed, so dlerror answers a string.
        let e = unsafe { libc::dlerror() };
        return Err(if e.is_null() {
            "(null)".to_string()
        } else {
            // SAFETY: a NUL-terminated string that is copied here.
            unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
        });
    }
    HOST.store(handle, Ordering::Relaxed);
    Ok(())
}

/// The address of `name` (without the leading underscore) in the host's library.
pub fn symbol(name: &str) -> Option<*const c_void> {
    let handle = HOST.load(Ordering::Relaxed);
    if handle.is_null() {
        return None;
    }
    let name = CString::new(name).unwrap_or_default();
    // SAFETY: a handle dlopen returned and never closed, and a NUL-terminated name.
    let p = unsafe { libc::dlsym(handle, name.as_ptr()) };
    (!p.is_null()).then_some(p.cast_const())
}

pub fn has(name: &str) -> bool {
    symbol(name).is_some()
}

#[repr(C)]
struct MachHeader64 {
    magic: u32,
    cputype: i32,
    cpusubtype: i32,
    filetype: u32,
    ncmds: u32,
    sizeofcmds: u32,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
struct LoadCommand {
    cmd: u32,
    cmdsize: u32,
}

#[repr(C)]
struct SegmentCommand64 {
    cmd: u32,
    cmdsize: u32,
    segname: [u8; 16],
    vmaddr: u64,
    vmsize: u64,
    fileoff: u64,
    filesize: u64,
    maxprot: i32,
    initprot: i32,
    nsects: u32,
    flags: u32,
}

#[repr(C)]
struct Section64 {
    sectname: [u8; 16],
    segname: [u8; 16],
    addr: u64,
    size: u64,
    offset: u32,
    align: u32,
    reloff: u32,
    nreloc: u32,
    flags: u32,
    reserved: [u32; 3],
}

const _: () = {
    assert!(size_of::<MachHeader64>() == 32);
    assert!(size_of::<SegmentCommand64>() == 72);
    assert!(size_of::<Section64>() == 80);
};

const MH_MAGIC_64: u32 = 0xfeed_facf;
const LC_SEGMENT_64: u32 = 0x19;
/// S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS
const S_ATTR_INSTRUCTIONS: u32 = 0x8000_0400;

unsafe extern "C" {
    fn _dyld_image_count() -> u32;
    fn _dyld_get_image_header(i: u32) -> *const MachHeader64;
    fn _dyld_get_image_vmaddr_slide(i: u32) -> isize;
    fn _dyld_get_image_name(i: u32) -> *const c_char;
}

/// The attributes of the section of a loaded image holding `a`: `None` when no segment of this image has it, 0 when
/// a segment has it outside every section.
///
/// # Safety
/// `mh` is the header of an image dyld has loaded at `slide` and keeps loaded.
unsafe fn section_flags(mh: *const MachHeader64, slide: isize, a: u64) -> Option<u32> {
    // SAFETY: a loaded image's header is followed by its `ncmds` load commands, each `cmdsize` bytes long, and a
    // segment command by its `nsects` sections; all are 8-aligned and mapped.
    unsafe {
        let mut lc = mh.add(1).cast::<LoadCommand>();
        for _ in 0..(*mh).ncmds {
            if (*lc).cmd == LC_SEGMENT_64 {
                let seg = lc.cast::<SegmentCommand64>();
                let lo = (*seg).vmaddr.wrapping_add_signed(slide as i64);
                if a >= lo && a - lo < (*seg).vmsize {
                    let sections = std::slice::from_raw_parts(seg.add(1).cast::<Section64>(), (*seg).nsects as usize);
                    let hit = sections.iter().find(|s| {
                        let lo = s.addr.wrapping_add_signed(slide as i64);
                        a >= lo && a - lo < s.size
                    });
                    return Some(hit.map_or(0, |s| s.flags));
                }
            }
            lc = lc.byte_add((*lc).cmdsize as usize);
        }
    }
    None
}

/// Whether an address is inside a section marked as holding instructions.
pub fn is_code(addr: *const c_void) -> bool {
    // SAFETY: dyld answers null for an image that has gone since the count was taken, and this program unloads none.
    unsafe {
        for i in 0.._dyld_image_count() {
            let mh = _dyld_get_image_header(i);
            if mh.is_null() || _dyld_get_image_name(i).is_null() || (*mh).magic != MH_MAGIC_64 {
                continue;
            }
            if let Some(flags) = section_flags(mh, _dyld_get_image_vmaddr_slide(i), addr as u64) {
                return flags & S_ATTR_INSTRUCTIONS != 0;
            }
        }
    }
    false
}
