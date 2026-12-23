//! The synthesized system libraries, checked as the loader will actually read them.
//!
//! Native mode maps no shared cache, so vdylib_image builds an x86_64 Mach-O for each system library in a malloc buffer
//! and the ordinary loader maps that buffer.  Every property asserted here is one some other piece of ocerz keys on, so
//! each is read back through the reader that keys on it: the export trie with dyld_trie_resolve, the bytes behind each
//! export with the same decoder the interpreter and JIT see them through.
//!
//! The export list carries proper-prefix pairs on purpose, since the trie reader takes the first matching edge and never
//! backtracks.  __TEXT's maxprot and initprot are both asserted to be read and execute, not write.  The stack guard is
//! drawn per build, so two images differ in its slot and nowhere else.
//!
//! Every function record of both databases has to resolve to its stub, move with the load base, jump through a slot
//! holding the bridge trap address and carry an id vdylib_export_name turns back into its library and symbol.  Data
//! records resolve to exactly what dlsym answers, or to what a test-supplied lookup answers, including values too wide
//! for five ULEB bytes and names with no host address, which are left out and logged once.
//!
//! A forked child builds CoreFoundation before libSystem and sends libSystem's bytes back, which must match the
//! parent's, built first.  Another points OCERZ_APIDB at a synthesized library of 6000 records.
//!
//! `harness = false`: it forks and captures fd 2.

mod common;

use core::ffi::{CStr, c_char, c_void};
use ocerz::apidb::*;
use ocerz::bridge::BRIDGE_COREFOUNDATION as CF;
use ocerz::decode::{OP_JMP, OP_MOV, OPK_IMM, OPK_MEM, OPK_REG, X86Insn, decode, op_name};
use ocerz::dyld::{dyld_trie_each, dyld_trie_resolve};
use ocerz::dyldapi::{BRIDGE_OFF, DYLDAPI_LO};
use ocerz::globals::VERBOSE;
use ocerz::vdylib::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const LOAD_BASE: u64 = 0x2_1000_0000;
const LOAD_BASE_ALT: u64 = 0xc_4700_0000;
const MOV_LEN: u64 = 6;
const JMP_LEN: u64 = 6;
const STUB_LEN: u64 = MOV_LEN + JMP_LEN;
const STUB_STRIDE: u64 = 16;
const SLOT_LEN: u64 = 8;
const LC_EXPORTS_TRIE: u32 = 0x8000_0033;
const LC_SEGMENT_64: u32 = 0x19;
const LC_ID_DYLIB: u32 = 0xd;
const IMAGE_MAX: usize = 16 << 20;
const MH_MAGIC_64: u32 = 0xfeed_facf;
const CPU_TYPE_X86_64: u32 = 0x0100_0007;
const MH_DYLIB: u32 = 6;
const HDR: usize = 32;
const WANT_SLOT: u64 = DYLDAPI_LO + BRIDGE_OFF;
const LIB: &CStr = c"/usr/lib/libSystem.B.dylib";
const GUARD: &CStr = c"___stack_chk_guard";

const EXPORTS: [&CStr; 23] = [
    c"___bzero",
    c"_memcpy",
    c"_memcmp",
    c"_memmove",
    c"_memset",
    c"_strcmp",
    c"_strncmp",
    c"_strcpy",
    c"_strlen",
    c"_write",
    c"_writev",
    c"_read",
    c"_readv",
    c"_open",
    c"_opendir",
    c"_close",
    c"_closedir",
    c"_time",
    c"_times",
    c"_exit",
    c"_malloc",
    c"_free",
    c"___stack_chk_fail",
];
const M8_LIBSYSTEM: [&CStr; 155] = [
    c"___bzero",
    c"___error",
    c"___stack_chk_fail",
    c"__tlv_bootstrap",
    c"___memcpy_chk",
    c"___memmove_chk",
    c"___memset_chk",
    c"___strcpy_chk",
    c"___stpcpy_chk",
    c"___strcat_chk",
    c"___strncpy_chk",
    c"___stpncpy_chk",
    c"___strncat_chk",
    c"___strlcpy_chk",
    c"___strlcat_chk",
    c"_memcpy",
    c"_memcmp",
    c"_memmove",
    c"_memset",
    c"_memchr",
    c"_strcmp",
    c"_strncmp",
    c"_strcpy",
    c"_strncpy",
    c"_strlen",
    c"_strnlen",
    c"_strcat",
    c"_strncat",
    c"_strchr",
    c"_strrchr",
    c"_strstr",
    c"_strdup",
    c"_strndup",
    c"_strtol",
    c"_strtoul",
    c"_strtod",
    c"_strerror",
    c"_fopen",
    c"_fclose",
    c"_fread",
    c"_fwrite",
    c"_fflush",
    c"_fprintf",
    c"_fputs",
    c"_fputc",
    c"_fgets",
    c"_printf",
    c"_puts",
    c"_putchar",
    c"_snprintf",
    c"_sprintf",
    c"_vsnprintf",
    c"_vfprintf",
    c"_perror",
    c"_malloc",
    c"_calloc",
    c"_realloc",
    c"_free",
    c"_exit",
    c"_abort",
    c"_atexit",
    c"_getenv",
    c"_setenv",
    c"_unsetenv",
    c"_qsort",
    c"_bsearch",
    c"_abs",
    c"_labs",
    c"_atoi",
    c"_atol",
    c"_atof",
    c"_rand",
    c"_srand",
    c"_write",
    c"_writev",
    c"_read",
    c"_readv",
    c"_readdir",
    c"_open",
    c"_opendir",
    c"_close",
    c"_closedir",
    c"_lseek",
    c"_unlink",
    c"_mkdir",
    c"_rmdir",
    c"_rename",
    c"_access",
    c"_dup",
    c"_dup2",
    c"_pipe",
    c"_fcntl",
    c"_ioctl",
    c"_isatty",
    c"_getpid",
    c"_getppid",
    c"_getuid",
    c"_geteuid",
    c"_mmap",
    c"_munmap",
    c"_mprotect",
    c"_madvise",
    c"_time",
    c"_times",
    c"_clock",
    c"_clock_gettime",
    c"_gettimeofday",
    c"_nanosleep",
    c"_sleep",
    c"_usleep",
    c"_mktime",
    c"_localtime",
    c"_gmtime",
    c"_strftime",
    c"_pthread_create",
    c"_pthread_join",
    c"_pthread_detach",
    c"_pthread_self",
    c"_pthread_mutex_init",
    c"_pthread_mutex_lock",
    c"_pthread_mutex_unlock",
    c"_pthread_mutex_destroy",
    c"_pthread_cond_init",
    c"_pthread_cond_wait",
    c"_pthread_cond_signal",
    c"_pthread_cond_broadcast",
    c"_pthread_cond_destroy",
    c"_dispatch_get_global_queue",
    c"_dispatch_async_f",
    c"_dispatch_sync_f",
    c"_dispatch_apply_f",
    c"_dispatch_semaphore_create",
    c"_dispatch_semaphore_wait",
    c"_dispatch_semaphore_signal",
    c"_dispatch_release",
    c"_dlopen",
    c"_dlsym",
    c"_dlclose",
    c"_dlerror",
    c"_dladdr",
    c"_signal",
    c"_sigaction",
    c"_raise",
    c"_kill",
    c"_sigprocmask",
    c"_pthread_sigmask",
    c"_sigaltstack",
    c"_pthread_kill",
    c"_sigemptyset",
    c"_sigfillset",
    c"_sigaddset",
    c"_sigdelset",
    c"_sigismember",
    c"dyld_stub_binder",
    c"___stack_chk_guard",
];
const NOT_EXPORTED: [&CStr; 8] = [
    c"_wri",
    c"_writ",
    c"_memcp",
    c"_writev2",
    c"_strlength",
    c"___stack_chk_",
    c"___stack_chk_guards",
    c"_ocerz_no_such_export_xyzzy",
];
const CF_FUNCTIONS: [&CStr; 89] = [
    c"_CFRetain",
    c"_CFRelease",
    c"_CFGetRetainCount",
    c"_CFEqual",
    c"_CFHash",
    c"_CFGetTypeID",
    c"_CFStringGetTypeID",
    c"_CFArrayGetTypeID",
    c"_CFDictionaryGetTypeID",
    c"_CFNumberGetTypeID",
    c"_CFBooleanGetTypeID",
    c"_CFDataGetTypeID",
    c"_CFCopyDescription",
    c"_CFGetAllocator",
    c"_CFStringCreateWithCString",
    c"_CFStringCreateWithBytes",
    c"_CFStringCreateCopy",
    c"_CFStringCreateMutable",
    c"_CFStringCreateMutableCopy",
    c"_CFStringAppendCString",
    c"_CFStringAppend",
    c"_CFStringGetLength",
    c"_CFStringGetCharacterAtIndex",
    c"_CFStringGetCString",
    c"_CFStringGetCStringPtr",
    c"_CFStringGetMaximumSizeForEncoding",
    c"_CFStringCompare",
    c"_CFStringHasPrefix",
    c"_CFStringHasSuffix",
    c"_CFStringGetIntValue",
    c"_CFStringGetDoubleValue",
    c"_CFStringCreateArrayBySeparatingStrings",
    c"_CFStringCreateByCombiningStrings",
    c"___CFStringMakeConstantString",
    c"_CFArrayCreate",
    c"_CFArrayCreateMutable",
    c"_CFArrayCreateCopy",
    c"_CFArrayCreateMutableCopy",
    c"_CFArrayGetCount",
    c"_CFArrayGetValueAtIndex",
    c"_CFArrayAppendValue",
    c"_CFArrayInsertValueAtIndex",
    c"_CFArraySetValueAtIndex",
    c"_CFArrayRemoveValueAtIndex",
    c"_CFArrayRemoveAllValues",
    c"_CFDictionaryCreate",
    c"_CFDictionaryCreateMutable",
    c"_CFDictionaryCreateCopy",
    c"_CFDictionaryCreateMutableCopy",
    c"_CFDictionaryGetCount",
    c"_CFDictionaryGetValue",
    c"_CFDictionaryGetValueIfPresent",
    c"_CFDictionaryContainsKey",
    c"_CFDictionaryAddValue",
    c"_CFDictionarySetValue",
    c"_CFDictionaryRemoveValue",
    c"_CFDictionaryGetKeysAndValues",
    c"_CFDictionaryApplyFunction",
    c"_CFNumberCreate",
    c"_CFNumberGetValue",
    c"_CFNumberGetType",
    c"_CFNumberCompare",
    c"_CFBooleanGetValue",
    c"_CFDataCreate",
    c"_CFDataGetLength",
    c"_CFDataGetBytePtr",
    c"_CFAbsoluteTimeGetCurrent",
    c"_CFRunLoopGetCurrent",
    c"_CFRunLoopGetMain",
    c"_CFRunLoopRun",
    c"_CFRunLoopRunInMode",
    c"_CFRunLoopStop",
    c"_CFRunLoopWakeUp",
    c"_CFRunLoopAddTimer",
    c"_CFRunLoopRemoveTimer",
    c"_CFRunLoopTimerCreate",
    c"_CFRunLoopTimerInvalidate",
    c"_CFRunLoopTimerIsValid",
    c"_CFRunLoopTimerGetNextFireDate",
    c"_CFRunLoopTimerSetNextFireDate",
    c"_CFRunLoopObserverCreate",
    c"_CFRunLoopAddObserver",
    c"_CFRunLoopRemoveObserver",
    c"_CFRunLoopObserverInvalidate",
    c"_CFRunLoopSourceCreate",
    c"_CFRunLoopAddSource",
    c"_CFRunLoopRemoveSource",
    c"_CFRunLoopSourceSignal",
    c"_CFRunLoopSourceInvalidate",
];
const CF_NATIVES: [&CStr; 17] = [
    c"___CFConstantStringClassReference",
    c"_kCFAllocatorDefault",
    c"_kCFAllocatorSystemDefault",
    c"_kCFAllocatorMalloc",
    c"_kCFAllocatorNull",
    c"_kCFTypeArrayCallBacks",
    c"_kCFTypeDictionaryKeyCallBacks",
    c"_kCFTypeDictionaryValueCallBacks",
    c"_kCFCopyStringDictionaryKeyCallBacks",
    c"_kCFBooleanTrue",
    c"_kCFBooleanFalse",
    c"_kCFNull",
    c"_kCFRunLoopDefaultMode",
    c"_kCFRunLoopCommonModes",
    c"_kCFNumberPositiveInfinity",
    c"_kCFNumberNegativeInfinity",
    c"_kCFNumberNaN",
];
const CF_NOT_EXPORTED: [&CStr; 11] = [
    c"_CFRetai",
    c"_CFRetainX",
    c"_CFArrayCreateMutableCop",
    c"_CFRunLoopRu",
    c"_CFRunLoopRunInModes",
    c"_kCFBoolean",
    c"_kCFBooleanTru",
    c"___CFConstantStringClassReferences",
    c"___CF",
    c"_CF",
    c"_kCF",
];
const PREFIX_PAIRS: [(&CStr, &CStr); 6] = [
    (c"_write", c"_writev"),
    (c"_read", c"_readv"),
    (c"_open", c"_opendir"),
    (c"_close", c"_closedir"),
    (c"_time", c"_times"),
    (c"___stack_chk_fail", c"___stack_chk_guard"),
];
const FAKE_HOST: [u64; 8] = [
    0x0000_0008_0000_0000,
    0x0000_0007_ffff_ffff,
    0x0000_0008_0000_0008,
    0x0000_7fff_ffff_f000,
    0x8000_0000_0000_0000,
    0xffff_ffff_ffff_ffff,
    0x0123_4567_89ab_cdef,
    0xfedc_ba98_7654_3210,
];

fn text_of<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "(null)";
    }
    // SAFETY: a C string of the database's or the image's.
    unsafe { CStr::from_ptr(p).to_str().unwrap_or("(not UTF-8)") }
}

fn name(s: &CStr) -> &str {
    s.to_str().unwrap()
}

/// A built image, freed when dropped.
struct Image {
    p: *mut u8,
    len: usize,
}

impl Image {
    fn take(p: *mut u8, len: usize) -> Option<Self> {
        (!p.is_null()).then_some(Self { p, len })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: vdylib_image's buffer of `len` bytes.
        unsafe { core::slice::from_raw_parts(self.p, self.len) }
    }

    /// (found, value) through the export trie.
    fn resolve_at(&self, base: u64, sym: &CStr) -> (bool, u64) {
        let mut found = 1;
        // SAFETY: an image, a C string, a writable local.
        let v = unsafe { dyld_trie_resolve(self.p, base, sym.as_ptr(), &mut found) };
        (found != 0, v)
    }

    fn resolve(&self, sym: &CStr) -> (bool, u64) {
        self.resolve_at(LOAD_BASE, sym)
    }

    fn rd32(&self, at: u64) -> u32 {
        u32::from_le_bytes(self.bytes()[at as usize..][..4].try_into().unwrap())
    }

    fn rd64(&self, at: u64) -> u64 {
        u64::from_le_bytes(self.bytes()[at as usize..][..8].try_into().unwrap())
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: vdylib_image's malloc'd buffer.
        unsafe { libc::free(self.p.cast()) };
    }
}

fn image(lib: &CStr) -> Option<Image> {
    let mut len = 0;
    // SAFETY: a C string and a writable local.
    let p = unsafe { vdylib_image(lib.as_ptr(), &mut len) };
    let img = Image::take(p, len);
    check!(img.is_some(), "vdylib_image({}) returned no buffer", name(lib));
    img
}

fn image_with(lib: &CStr, host: VdylibHostSym) -> Option<Image> {
    let mut len = 0;
    // SAFETY: a C string, a lookup of the right type and a writable local.
    let p = unsafe { vdylib_image_with(lib.as_ptr(), host, &mut len) };
    Image::take(p, len)
}

fn have(lib: &CStr) -> bool {
    // SAFETY: a C string.
    unsafe { vdylib_have(lib.as_ptr()) != 0 }
}

fn library(lib: &CStr) -> Option<&'static ApiLibrary> {
    // SAFETY: a C string; libraries live for the process.
    unsafe { apidb_library(lib.as_ptr()).as_ref() }
}

fn entries(api: &ApiLibrary) -> &[ApiEntry] {
    // SAFETY: the library's entries.
    unsafe { core::slice::from_raw_parts(api.entries, api.nentries as usize) }
}

fn export(e: &ApiEntry) -> &'static CStr {
    // SAFETY: a C string that lives as long as its library, the process.
    unsafe { CStr::from_ptr(e.export_name) }
}

#[derive(Default, Clone, Copy)]
struct Seg {
    found: bool,
    vmaddr: u64,
    vmsize: u64,
    fileoff: u64,
    filesize: u64,
    maxprot: u32,
    initprot: u32,
    sect_found: bool,
    sect_addr: u64,
    sect_size: u64,
}

#[derive(Default)]
struct Commands {
    text: Seg,
    data: Seg,
    trie_off: u32,
    trie_size: u32,
    trie_found: bool,
    id_found: bool,
    id_named: bool,
    malformed: bool,
    seen: u32,
    walked: u32,
}

/// Walks the load commands of an image whose header and sizeofcmds fit it.
fn commands(img: &Image, install: &str) -> Commands {
    let (ncmds, sizeofcmds) = (img.rd32(16), img.rd32(20));
    let mut c = Commands::default();
    let mut lc = HDR as u64;
    for _ in 0..ncmds {
        if u64::from(c.walked) + 8 > u64::from(sizeofcmds) {
            c.malformed = true;
            break;
        }
        let (cmd, size) = (img.rd32(lc), img.rd32(lc + 4));
        if size < 8 || size & 7 != 0 || u64::from(c.walked) + u64::from(size) > u64::from(sizeofcmds) {
            c.malformed = true;
            break;
        }
        if cmd == LC_SEGMENT_64 && size >= 72 {
            let mut s = Seg {
                found: true,
                vmaddr: img.rd64(lc + 24),
                vmsize: img.rd64(lc + 32),
                fileoff: img.rd64(lc + 40),
                filesize: img.rd64(lc + 48),
                maxprot: img.rd32(lc + 56),
                initprot: img.rd32(lc + 60),
                ..Seg::default()
            };
            if img.rd32(lc + 64) >= 1 && size >= 72 + 80 {
                (s.sect_found, s.sect_addr, s.sect_size) = (true, img.rd64(lc + 104), img.rd64(lc + 112));
            }
            let seg = &img.bytes()[lc as usize + 8..][..7];
            if seg == b"__TEXT\0" {
                c.text = s;
            } else if seg == b"__DATA\0" {
                c.data = s;
            }
        } else if cmd == LC_EXPORTS_TRIE && size >= 16 {
            c.trie_found = true;
            (c.trie_off, c.trie_size) = (img.rd32(lc + 8), img.rd32(lc + 12));
        } else if cmd == LC_ID_DYLIB && size >= 24 {
            c.id_found = true;
            let off = img.rd32(lc + 8);
            if off >= 24 && off < size {
                let room = &img.bytes()[(lc + u64::from(off)) as usize..(lc + u64::from(size)) as usize];
                c.id_named = CStr::from_bytes_until_nul(room).is_ok_and(|n| n.to_bytes() == install.as_bytes());
            }
        }
        lc += u64::from(size);
        c.walked += size;
        c.seen += 1;
    }
    c
}

fn header_fits(img: &Image) -> bool {
    img.len > HDR && HDR as u64 + u64::from(img.rd32(20)) <= img.len as u64
}

fn guard_shape_ok(v: u64) -> bool {
    v != 0 && v & 0xff == 0
}

fn check_distinct(what: &str, v: &[u64], ok: &[bool]) {
    let mut bad = None;
    'outer: for i in 0..v.len() {
        for j in i + 1..v.len() {
            if ok[i] && ok[j] && v[i] == v[j] {
                bad = Some((i, j));
                break 'outer;
            }
        }
    }
    check!(
        bad.is_none(),
        "{}",
        bad.map(|(i, j)| format!(
            "{} and {} share a {what} ({:#x})",
            name(EXPORTS[i]),
            name(EXPORTS[j]),
            v[i]
        ))
        .unwrap_or_default()
    );
}

fn decode_at(img: &Image, at: u64, rip: u64) -> (i32, X86Insn) {
    let mut insn = X86Insn::default();
    let b = &img.bytes()[at as usize..];
    // SAFETY: `b.len()` readable bytes and a writable record.
    let r = unsafe { decode(b.as_ptr(), b.len(), rip, &mut insn) };
    (r, insn)
}

fn op(o: u16) -> &'static str {
    // SAFETY: a static name.
    text_of(unsafe { op_name(u32::from(o)) })
}

fn check_libsystem() {
    check!(have(LIB), "vdylib_have says no for libSystem");
    check!(
        !have(c"/usr/lib/libNoSuchLibrary.dylib"),
        "vdylib_have claims a library nobody provides"
    );
    check!(!have(c""), "vdylib_have claims the empty install name");

    let Some(img) = image(LIB) else { return };
    let len = img.len as u64;
    check!(
        img.len > HDR && img.len < IMAGE_MAX,
        "image is {len} bytes, which is implausible"
    );
    if img.len <= HDR || img.len >= IMAGE_MAX {
        return;
    }
    let (magic, cputype, filetype) = (img.rd32(0), img.rd32(4), img.rd32(12));
    let (ncmds, sizeofcmds) = (img.rd32(16), img.rd32(20));
    check!(magic == MH_MAGIC_64, "magic is {magic:#x}");
    check!(cputype == CPU_TYPE_X86_64, "cputype is {cputype}");
    check!(filetype == MH_DYLIB, "filetype is {filetype}");
    check!(ncmds > 0, "ncmds is zero");
    check!(sizeofcmds > 0, "sizeofcmds is zero");
    check!(
        header_fits(&img),
        "header plus sizeofcmds {sizeofcmds} runs past the image"
    );
    if magic != MH_MAGIC_64 || ncmds == 0 || !header_fits(&img) {
        return;
    }
    let c = commands(&img, name(LIB));
    let (text, data) = (c.text, c.data);
    let (trie_off, trie_size) = (u64::from(c.trie_off), u64::from(c.trie_size));
    check!(
        !c.malformed,
        "load command {} is malformed or runs past sizeofcmds",
        c.seen
    );
    check!(c.seen == ncmds, "walked {} load commands, ncmds says {ncmds}", c.seen);
    check!(
        c.walked == sizeofcmds,
        "load commands span {} bytes, sizeofcmds says {sizeofcmds}",
        c.walked
    );
    check!(c.id_found, "no LC_ID_DYLIB");
    check!(c.id_named, "LC_ID_DYLIB does not name libSystem");
    check!(c.trie_found, "no LC_DYLD_EXPORTS_TRIE");
    check!(trie_size != 0, "LC_DYLD_EXPORTS_TRIE has a zero datasize");
    check!(trie_off + trie_size <= len, "the export trie is not inside the image");
    check!(text.found, "no __TEXT segment");
    check!(data.found, "no __DATA segment");
    if !text.found || !data.found {
        return;
    }
    check!(text.fileoff == 0, "__TEXT fileoff is {}, want 0", text.fileoff);
    check!(text.filesize != 0, "__TEXT filesize is zero");
    check!(text.vmsize != 0, "__TEXT vmsize is zero");
    check!(
        text.fileoff + text.filesize <= len,
        "__TEXT file range runs past the image"
    );
    let (r, w, x) = (libc::PROT_READ as u32, libc::PROT_WRITE as u32, libc::PROT_EXEC as u32);
    check!(
        text.initprot & r != 0,
        "__TEXT initprot {:#x} is not readable",
        text.initprot
    );
    check!(
        text.initprot & x != 0,
        "__TEXT initprot {:#x} is not executable",
        text.initprot
    );
    check!(
        text.initprot & w == 0,
        "__TEXT initprot {:#x} is writable",
        text.initprot
    );
    check!(
        text.maxprot & r != 0,
        "__TEXT maxprot {:#x} is not readable",
        text.maxprot
    );
    check!(
        text.maxprot & x != 0,
        "__TEXT maxprot {:#x} is not executable",
        text.maxprot
    );
    check!(text.maxprot & w == 0, "__TEXT maxprot {:#x} is writable", text.maxprot);
    check!(
        data.filesize != 0,
        "__DATA filesize is zero, so the bridge slots are not in the image"
    );
    check!(
        data.fileoff + data.filesize <= len,
        "__DATA file range runs past the image"
    );
    check!(
        data.vmaddr >= text.vmaddr,
        "__DATA vmaddr {:#x} is below __TEXT's",
        data.vmaddr
    );
    if data.vmaddr < text.vmaddr || data.filesize == 0 {
        return;
    }

    let (text_lo, text_hi) = (LOAD_BASE, LOAD_BASE + text.vmsize);
    let data_lo = LOAD_BASE + (data.vmaddr - text.vmaddr);
    let data_hi = data_lo + data.filesize;
    const N: usize = EXPORTS.len();
    let (mut addr, mut ids, mut slots, mut ok) = ([0u64; N], [0u64; N], [0u64; N], [false; N]);

    for (i, sym) in EXPORTS.into_iter().enumerate() {
        let s = name(sym);
        let (found, a) = img.resolve(sym);
        check!(found, "{s} does not resolve through the export trie");
        if !found {
            continue;
        }
        let in_text = a >= text_lo && a + STUB_LEN <= text_hi;
        check!(in_text, "{s} resolved to {a:#x}, outside the mapped __TEXT");
        if !in_text {
            continue;
        }
        addr[i] = a;
        let foff = text.fileoff + (a - text_lo);
        check!(foff + STUB_LEN <= len, "{s} stub at offset {foff} runs past the image");
        if foff + STUB_LEN > len {
            continue;
        }
        let (r, mov) = decode_at(&img, foff, a);
        check!(
            r == ocerz::types::OK,
            "{s} stub: the first instruction does not decode ({r})"
        );
        if r != ocerz::types::OK {
            continue;
        }
        check!(
            u32::from(mov.op) == OP_MOV,
            "{s} stub: the first instruction is {}, want MOV",
            op(mov.op)
        );
        check!(
            u64::from(mov.len) == MOV_LEN,
            "{s} stub: the first instruction is {} bytes",
            mov.len
        );
        check!(
            mov.nops == 2,
            "{s} stub: the first instruction has {} operands",
            mov.nops
        );
        check!(
            u32::from(mov.ops[0].kind) == OPK_REG
                && u32::from(mov.ops[0].reg) == ocerz::cpu::R11
                && mov.ops[0].size == 4,
            "{s} stub: the first instruction does not write r11d"
        );
        check!(
            u32::from(mov.ops[1].kind) == OPK_IMM,
            "{s} stub: the source is not an immediate"
        );
        ids[i] = mov.ops[1].imm;

        let (r, jmp) = decode_at(&img, foff + MOV_LEN, a + MOV_LEN);
        check!(
            r == ocerz::types::OK,
            "{s} stub: the second instruction does not decode ({r})"
        );
        if r != ocerz::types::OK {
            continue;
        }
        let m = jmp.ops[0];
        check!(
            u32::from(jmp.op) == OP_JMP,
            "{s} stub: the second instruction is {}, want JMP",
            op(jmp.op)
        );
        check!(
            u64::from(jmp.len) == JMP_LEN,
            "{s} stub: the second instruction is {} bytes",
            jmp.len
        );
        check!(jmp.opsize == 8, "{s} stub: the jump reads {} bytes, want 8", jmp.opsize);
        check!(
            jmp.nops == 1 && u32::from(m.kind) == OPK_MEM,
            "{s} stub: the jump is not through memory"
        );
        check!(m.riprel == 1, "{s} stub: the jump's address is not rip-relative");
        check!(
            m.base == 0xff && m.index == 0xff,
            "{s} stub: the jump's address carries a register term"
        );
        if jmp.nops != 1 || u32::from(m.kind) != OPK_MEM || m.riprel != 1 {
            continue;
        }
        let slot = m.disp as u64;
        let in_data = slot >= data_lo && slot + 8 <= data_hi;
        check!(in_data, "{s} stub: the jump reads {slot:#x}, outside the mapped __DATA");
        if !in_data {
            continue;
        }
        (slots[i], ok[i]) = (slot, true);
        let soff = data.fileoff + (slot - data_lo);
        check!(soff + 8 <= len, "{s} stub: its __DATA slot is past the image");
        if soff + 8 > len {
            continue;
        }
        let got = img.rd64(soff);
        check!(
            got == WANT_SLOT,
            "{s} stub: its __DATA slot holds {got:#x}, want {WANT_SLOT:#x}"
        );
    }

    check_distinct("stub address", &addr, &ok);
    check_distinct("export id", &ids, &ok);
    check_distinct("__DATA slot", &slots, &ok);

    for (short, long) in PREFIX_PAIRS {
        let ((fs, a), (fl, b)) = (img.resolve(short), img.resolve(long));
        check!(
            fs && fl,
            "{} / {}: one of the pair does not resolve",
            name(short),
            name(long)
        );
        check!(
            !(fs && fl) || a != b,
            "{} and {} both resolve to {a:#x}",
            name(short),
            name(long)
        );
    }

    let stubs_ok = ok.iter().filter(|&&o| o).count();
    check!(
        stubs_ok == N,
        "only {stubs_ok} of the {N} guaranteed function exports reach a stub through __DATA"
    );
    check!(
        text.sect_found,
        "__TEXT carries no section, so the stubs cannot be counted"
    );
    check!(
        data.sect_found,
        "__DATA carries no section, so the jump slots cannot be located"
    );
    if !text.sect_found || !data.sect_found {
        return;
    }
    check!(
        text.sect_size % STUB_STRIDE == 0,
        "__text is {} bytes, not whole stubs",
        text.sect_size
    );
    let nstubs = text.sect_size / STUB_STRIDE;
    check!(nstubs >= N as u64, "__text holds {nstubs} stubs, fewer than {N}");
    let jslots_lo = LOAD_BASE + (data.sect_addr - text.vmaddr);
    let jslots_hi = jslots_lo + nstubs * SLOT_LEN;
    let jslots_in = (0..N)
        .filter(|&i| ok[i] && slots[i] >= jslots_lo && slots[i] + SLOT_LEN <= jslots_hi)
        .count();
    check!(
        jslots_in == stubs_ok,
        "only {jslots_in} of {stubs_ok} stubs read a slot inside the jump slots"
    );

    let (gfound, guard) = img.resolve(GUARD);
    let (mut guard_val, mut guard_off, mut guard_ok) = (0, 0, false);
    check!(gfound, "___stack_chk_guard does not resolve through the export trie");
    if gfound {
        let data_vm_hi = data_lo + data.vmsize;
        check!(
            guard + SLOT_LEN <= text_lo || guard >= text_hi,
            "the guard is inside __TEXT: {guard:#x}"
        );
        check!(
            guard >= data_lo && guard + SLOT_LEN <= data_vm_hi,
            "the guard is outside __DATA's vm range"
        );
        check!(
            guard >= data_lo && guard + SLOT_LEN <= data_hi,
            "the guard is outside __DATA's file range"
        );
        check!(
            guard >= jslots_hi,
            "the guard is below the end of the jump slots: {guard:#x}"
        );
        check!(
            (guard - LOAD_BASE) & (SLOT_LEN - 1) == 0,
            "the guard is not on an 8-byte boundary"
        );
        check!(
            trie_off >= data.fileoff + data.filesize,
            "the export trie starts inside __DATA's file range"
        );
        if guard >= data_lo && guard + SLOT_LEN <= data_hi && guard + SLOT_LEN <= data_vm_hi {
            guard_off = data.fileoff + (guard - data_lo);
            check!(guard_off + SLOT_LEN <= len, "the guard's slot runs past the image");
            if guard_off + SLOT_LEN <= len {
                guard_val = img.rd64(guard_off);
                check!(guard_val != 0, "___stack_chk_guard holds zero");
                check!(
                    guard_val.to_le_bytes().contains(&0),
                    "___stack_chk_guard has no zero byte"
                );
                check!(guard_val & 0xff == 0, "___stack_chk_guard's lowest byte is not zero");
                guard_ok = guard_shape_ok(guard_val);
            }
        }
    }

    if let Some(img2) = image(LIB) {
        check!(
            img2.len == img.len,
            "the second image is {} bytes, the first {len}",
            img2.len
        );
        let (g2found, guard2) = img2.resolve(GUARD);
        check!(
            g2found && guard2 == guard,
            "the guard moved between images: {guard2:#x} and {guard:#x}"
        );
        if guard_ok && img2.len == img.len && g2found && guard2 == guard {
            let v2 = img2.rd64(guard_off);
            check!(
                guard_shape_ok(v2),
                "the second image's guard is zero or has a non-zero lowest byte"
            );
            check!(
                v2 != guard_val,
                "both images carry the same guard, so it is not drawn per build"
            );
            let (at, tail) = (guard_off as usize, (guard_off + SLOT_LEN) as usize);
            check!(
                img.bytes()[..at] == img2.bytes()[..at] && img.bytes()[tail..] == img2.bytes()[tail..],
                "the two images differ outside the guard's slot"
            );
        }
    }

    for sym in NOT_EXPORTED {
        let (found, a) = img.resolve(sym);
        check!(!found, "{} is not an export but resolved to {a:#x}", name(sym));
        check!(found || a == 0, "{} reported not-found but returned {a:#x}", name(sym));
    }

    let (tfound, ta) = img.resolve(c"__tlv_bootstrap");
    check!(tfound, "__tlv_bootstrap does not resolve through the export trie");
    let tin = tfound && ta >= text_lo && ta + 16 <= text_hi;
    check!(
        !tfound || tin,
        "__tlv_bootstrap resolved to {ta:#x}, outside the mapped __TEXT"
    );
    if tin {
        let at = text.fileoff + (ta - text_lo);
        let t = &img.bytes()[at as usize..][..16];
        check!(
            t[0] == 0x41 && t[1] == 0x53,
            "__tlv_bootstrap stub does not start with push r11"
        );
        check!(
            t[2] == 0x41 && t[3] == 0xbb,
            "__tlv_bootstrap stub does not load its id with mov r11d"
        );
        check!(
            t[8] == 0xff && t[9] == 0x25,
            "__tlv_bootstrap stub does not end with jmp [rip+disp]"
        );
        let disp = img.rd32(at + 10) as i32;
        let slot = (ta + 14).wrapping_add_signed(disp.into());
        let sin = slot >= data_lo && slot + 8 <= data_hi;
        check!(sin, "__tlv_bootstrap stub jumps through {slot:#x}, outside __DATA");
        if sin {
            let v = img.rd64(data.fileoff + (slot - data_lo));
            check!(
                v == WANT_SLOT,
                "__tlv_bootstrap slot holds {v:#x}, want the trap address"
            );
        }
    }
}

struct Layout {
    text: Seg,
    data: Seg,
    trie_off: u32,
    trie_size: u32,
}

fn layout_of(what: &str, img: &Image, install: &str) -> Option<Layout> {
    check!(
        img.len > HDR,
        "{what}: image is {} bytes, too small to hold a mach header",
        img.len
    );
    if img.len <= HDR {
        return None;
    }
    let shape = img.rd32(0) == MH_MAGIC_64
        && img.rd32(4) == CPU_TYPE_X86_64
        && img.rd32(12) == MH_DYLIB
        && img.rd32(16) > 0
        && header_fits(img);
    check!(
        shape,
        "{what}: not an x86_64 MH_DYLIB whose load commands fit the image"
    );
    if !shape {
        return None;
    }
    let c = commands(img, install);
    let ly = Layout {
        text: c.text,
        data: c.data,
        trie_off: c.trie_off,
        trie_size: c.trie_size,
    };
    check!(!c.malformed, "{what}: a load command is malformed");
    check!(c.id_named, "{what}: LC_ID_DYLIB does not name \"{install}\"");
    let len = img.len as u64;
    let placed = c.trie_found && ly.trie_size != 0 && u64::from(ly.trie_off) + u64::from(ly.trie_size) <= len;
    check!(placed, "{what}: no export trie inside the image");
    let segs = ly.text.found
        && ly.data.found
        && ly.text.fileoff == 0
        && ly.text.vmaddr == 0
        && ly.data.filesize != 0
        && ly.data.fileoff + ly.data.filesize <= len
        && ly.data.vmaddr == ly.data.fileoff
        && u64::from(ly.trie_off) >= ly.data.fileoff + ly.data.filesize;
    check!(
        segs,
        "{what}: __TEXT and __DATA are not laid out file-equals-memory ahead of the trie"
    );
    (!c.malformed && c.id_named && placed && segs).then_some(ly)
}

fn check_function_stubs(what: &str, img: &Image, ly: &Layout, lib: &CStr, names: &[&CStr]) {
    let len = img.len as u64;
    let mut good = 0;
    for &sym in names {
        let s = name(sym);
        let ((found, a), (found_alt, a_alt)) = (img.resolve(sym), img.resolve_at(LOAD_BASE_ALT, sym));
        check!(
            found && found_alt,
            "{what}: {s} does not resolve through the export trie"
        );
        if !found || !found_alt {
            continue;
        }
        check!(
            a_alt.wrapping_sub(a) == LOAD_BASE_ALT - LOAD_BASE,
            "{what}: {s} resolves to {a:#x} and {a_alt:#x}, so its stub does not move with the image"
        );
        let off = a.wrapping_sub(LOAD_BASE);
        let in_text = a >= LOAD_BASE && off + STUB_STRIDE <= ly.text.filesize && off + STUB_STRIDE <= len;
        check!(in_text, "{what}: {s} resolved to offset {off:#x}, outside __TEXT");
        if !in_text {
            continue;
        }
        let st = &img.bytes()[off as usize..][..16];
        let shape = st[..2] == [0x41, 0xbb] && st[6..8] == [0xff, 0x25] && st[12..] == [0xcc; 4];
        check!(
            shape,
            "{what}: {s} stub is {st:02x?}, want 41 bb <id> ff 25 <rel32> and int3 padding"
        );
        if !shape {
            continue;
        }
        let id = img.rd32(off + 2);
        let slot = (off + STUB_LEN) as i64 + i64::from(img.rd32(off + 8) as i32);
        let in_data = slot >= ly.data.fileoff as i64 && slot as u64 + SLOT_LEN <= ly.data.fileoff + ly.data.filesize;
        check!(
            in_data,
            "{what}: {s} stub jumps through offset {slot:#x}, outside __DATA"
        );
        if !in_data {
            continue;
        }
        let held = img.rd64(slot as u64);
        check!(
            held == WANT_SLOT,
            "{what}: {s} stub's slot holds {held:#x}, want {WANT_SLOT:#x}"
        );
        let (mut got_lib, mut got_sym) = (core::ptr::null(), core::ptr::null());
        // SAFETY: two writable pointers.
        let named = unsafe { vdylib_export_name(id.into(), &mut got_lib, &mut got_sym) } != 0;
        let back = named && text_of(got_lib) == name(lib) && text_of(got_sym) == s;
        check!(
            back,
            "{what}: {s} stub carries id {id}, which dispatches to {} {}",
            text_of(got_lib),
            text_of(got_sym)
        );
        good += usize::from(held == WANT_SLOT && back);
    }
    check!(
        good == names.len(),
        "{what}: only {good} of the {} function exports trap as themselves",
        names.len()
    );
}

/// The position of a library's file among the database's.
fn db_ordinal(api: &ApiLibrary) -> Option<u32> {
    // SAFETY: a static or null.
    let dir = unsafe { apidb_dir() };
    if dir.is_null() {
        return None;
    }
    let base = text_of(api.path).rsplit('/').next().unwrap_or_default().to_string();
    let (mut before, mut found) = (0, false);
    for e in std::fs::read_dir(text_of(dir)).ok()?.filter_map(Result::ok) {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with('.') || n.len() <= 4 || !n.ends_with(".api") {
            continue;
        }
        before += u32::from(n < base);
        found |= n == base;
    }
    found.then_some(before)
}

fn check_xmm_contracts() {
    let want: [(&CStr, bool, u16, u16); 6] = [
        (c"__tlv_bootstrap", false, 0, 0),
        (c"___chkstk_darwin", false, 0, 0),
        (c"_strlen", true, 0x00, 0x0),
        (c"_strtod", true, 0x00, 0x1),
        (c"_printf", true, 0xff, 0x3),
        (c"_scanf", true, 0xff, 0x3),
    ];
    let api = library(LIB);
    let ord = api.and_then(db_ordinal);
    check!(
        api.is_some() && ord.is_some(),
        "xmm contracts: the database has no numbered file for libSystem"
    );
    let (Some(api), Some(ord)) = (api, ord) else { return };
    let contract = |id: u64| {
        let (mut i, mut o) = (0xeeee, 0xeeee);
        // SAFETY: two writable masks.
        let known = unsafe { vdylib_xmm_contract(id, &mut i, &mut o) } != 0;
        (known, i, o)
    };
    for (sym, known, win, wout) in want {
        // SAFETY: a library and a C string.
        let e = unsafe { apidb_find(api, sym.as_ptr()).as_ref() };
        check!(e.is_some(), "xmm contracts: {} has no record", name(sym));
        let Some(e) = e else { continue };
        // SAFETY: an entry of this library.
        let k = unsafe { core::ptr::from_ref(e).offset_from(api.entries) } as u64;
        let (got, i, o) = contract(u64::from(ord) << 20 | k);
        check!(
            got == known && (!got || (i == win && o == wout)),
            "xmm contracts: {} answers {got} read {i:#x} written {o:#x}",
            name(sym)
        );
    }
    check!(
        !contract(0xfff << 20 | 7).0,
        "xmm contracts: an id no library minted has a contract"
    );
}

fn check_database_stubs(what: &str, img: &Image, ly: &Layout, lib: &CStr) {
    let api = library(lib);
    check!(api.is_some(), "{what}: the database has no file for {}", name(lib));
    let Some(api) = api else { return };
    let ord = db_ordinal(api);
    check!(
        ord.is_some(),
        "{what}: {} is not among the database's files",
        text_of(api.path)
    );
    let Some(ord) = ord else { return };
    let len = img.len as u64;
    let mut names = Vec::new();
    let (mut want_ids, mut ids_ok, mut want_vars, mut vars_ok) = (0, 0, 0, 0);
    let (mut bad_id, mut bad_var) = (None, None);
    for (i, e) in entries(api).iter().enumerate() {
        let sym = export(e);
        let (found, a) = img.resolve(sym);
        let off = a.wrapping_sub(LOAD_BASE);
        let kind = e.kind as u32;
        if kind == API_FN || kind == API_SPECIAL || kind == API_STUB {
            let tlv = kind == API_SPECIAL && matches!(text_of(e.handler), "tlv_bootstrap" | "chkstk");
            want_ids += 1;
            let want = ord << 20 | i as u32;
            let ok = found && off + STUB_STRIDE <= ly.text.filesize && img.rd32(off + if tlv { 4 } else { 2 }) == want;
            ids_ok += u32::from(ok);
            if !ok {
                bad_id.get_or_insert(sym);
            }
            if !tlv {
                names.push(sym);
            }
        } else if kind == API_VAR {
            want_vars += 1;
            let end = off.wrapping_add(e.bytes.into());
            let ok = found
                && off >= ly.data.fileoff
                && off & (SLOT_LEN - 1) == 0
                && end <= ly.data.fileoff + ly.data.filesize
                && end <= len;
            vars_ok += u32::from(ok);
            if !ok {
                bad_var.get_or_insert(sym);
            }
        }
    }
    check!(
        ids_ok == want_ids,
        "{what}: only {ids_ok} of {want_ids} records carry their id (first wrong: {bad_id:?})"
    );
    check!(
        vars_ok == want_vars,
        "{what}: only {vars_ok} of {want_vars} var records resolve (first wrong: {bad_var:?})"
    );
    check_function_stubs(what, img, ly, lib, &names);
}

fn check_libsystem_database() {
    let Some(img) = image(LIB) else { return };
    if let Some(ly) = layout_of("libSystem", &img, name(LIB)) {
        check_database_stubs("libSystem", &img, &ly, LIB);
        for sym in M8_LIBSYSTEM {
            check!(img.resolve(sym).0, "libSystem no longer exports {}", name(sym));
        }
    }
}

fn check_absent(what: &str, img: &Image, names: &[&CStr]) {
    for &sym in names {
        let (found, v) = img.resolve(sym);
        check!(
            !found && v == 0,
            "{what}: {} resolved to {v:#x}, but it is not exported there",
            name(sym)
        );
    }
}

struct CfRecords {
    /// (export name, host symbol) of every data record.
    natives: Vec<(&'static CStr, String)>,
    functions: u64,
    var_bytes: u64,
}

static CF_RECORDS: OnceLock<CfRecords> = OnceLock::new();
static WRONG_LIB: AtomicUsize = AtomicUsize::new(0);

fn cf() -> &'static CfRecords {
    CF_RECORDS.get().expect("CoreFoundation's records")
}

fn load_cf_records() -> bool {
    let Some(api) = library(CF) else { return false };
    let mut r = CfRecords {
        natives: Vec::new(),
        functions: 0,
        var_bytes: 0,
    };
    for e in entries(api) {
        match e.kind as u32 {
            API_DATA => r.natives.push((export(e), text_of(e.host).to_string())),
            API_FN | API_SPECIAL | API_STUB => r.functions += 1,
            API_VAR => r.var_bytes += u64::from((e.bytes + 7) & !7),
            _ => {}
        }
    }
    CF_RECORDS.set(r).is_ok()
}

fn fake_host_value(k: usize) -> u64 {
    FAKE_HOST
        .get(k)
        .copied()
        .unwrap_or(0x0000_1000_0000_0000 + ((k as u64) << 40))
}

fn fake_misses(k: usize) -> bool {
    k.is_multiple_of(3)
}

fn native_index(install: *const c_char, sym: *const c_char) -> Option<usize> {
    if install.is_null() || text_of(install) != name(CF) {
        WRONG_LIB.fetch_add(1, Relaxed);
    }
    let sym = text_of(sym);
    cf().natives.iter().position(|(_, host)| host == sym)
}

unsafe extern "C" fn fake_host_all(install: *const c_char, sym: *const c_char) -> *mut c_void {
    native_index(install, sym).map_or(core::ptr::null_mut(), |k| fake_host_value(k) as *mut c_void)
}

unsafe extern "C" fn fake_host_some(install: *const c_char, sym: *const c_char) -> *mut c_void {
    native_index(install, sym)
        .filter(|&k| !fake_misses(k))
        .map_or(core::ptr::null_mut(), |k| fake_host_value(k) as *mut c_void)
}

fn check_natives_are(what: &str, img: &Image, want: impl Fn(usize) -> u64) {
    for (k, (sym, _)) in cf().natives.iter().enumerate() {
        let s = name(sym);
        let w = want(k);
        let ((found, v), (found_alt, v_alt)) = (img.resolve(sym), img.resolve_at(LOAD_BASE_ALT, sym));
        if w == 0 {
            check!(
                !found && !found_alt && v == 0,
                "{what}: {s} has no host address but resolved to {v:#x}"
            );
            continue;
        }
        check!(
            found && v == w,
            "{what}: {s} resolved to {v:#x} (found {found}), want exactly {w:#x}"
        );
        check!(
            found_alt && v_alt == w,
            "{what}: {s} resolved to {v_alt:#x} at a second base: not absolute"
        );
    }
}

fn same_segments(a: &Image, b: &Image, ly: &Layout) -> bool {
    let (lo, hi) = (ly.text.sect_addr as usize, ly.trie_off as usize);
    lo < hi && a.bytes().get(lo..hi).is_some_and(|x| b.bytes().get(lo..hi) == Some(x))
}

fn dlsym(handle: *mut c_void, sym: &str) -> u64 {
    if handle.is_null() {
        return 0;
    }
    let sym = std::ffi::CString::new(sym).unwrap();
    // SAFETY: a live handle and a C string.
    unsafe { libc::dlsym(handle, sym.as_ptr()) as u64 }
}

fn check_corefoundation() {
    check!(have(CF), "vdylib_have says no for CoreFoundation");
    let Some(img) = image(CF) else { return };
    check!(
        img.len < IMAGE_MAX,
        "CoreFoundation image is {} bytes, which is implausible",
        img.len
    );
    let Some(ly) = layout_of("CoreFoundation", &img, name(CF)) else {
        return;
    };
    let r = cf();
    check!(
        ly.text.sect_found && ly.text.sect_size == r.functions * STUB_STRIDE,
        "CoreFoundation's __text is {} bytes, want {} stubs",
        ly.text.sect_size,
        r.functions
    );
    check!(
        ly.data.sect_found && ly.data.sect_size == r.functions * SLOT_LEN + r.var_bytes,
        "CoreFoundation's __data is {} bytes, want {} jump slots and {} bytes of vars",
        ly.data.sect_size,
        r.functions,
        r.var_bytes
    );
    check_function_stubs("CoreFoundation", &img, &ly, CF, &CF_FUNCTIONS);
    check_database_stubs("CoreFoundation", &img, &ly, CF);
    let api = library(CF);
    for sym in CF_NATIVES {
        // SAFETY: a library (or null) and a C string.
        let e = api.and_then(|a| unsafe { apidb_find(a, sym.as_ptr()).as_ref() });
        check!(
            e.is_some_and(|e| e.kind as u32 == API_DATA && text_of(e.host) == &name(sym)[1..]),
            "CoreFoundation's database does not carry {} as data",
            name(sym)
        );
    }

    // SAFETY: a C string; the handle lives for the process.
    let handle = unsafe { libc::dlopen(CF.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
    check!(!handle.is_null(), "the host will not dlopen CoreFoundation");
    let host_native = |k: usize| dlsym(handle, &cf().natives[k].1);
    let host_has = (0..r.natives.len()).filter(|&k| host_native(k) != 0).count();
    let m8_has = CF_NATIVES.iter().filter(|s| dlsym(handle, &name(s)[1..]) != 0).count();
    check!(
        m8_has == CF_NATIVES.len(),
        "the host CoreFoundation has only {m8_has} of the native data names"
    );
    check_natives_are("CoreFoundation", &img, host_native);

    if let Some(ls) = image(LIB) {
        check_absent("libSystem", &ls, &CF_FUNCTIONS);
        check_absent("libSystem", &ls, &CF_NATIVES);
    }
    check_absent("CoreFoundation", &img, &EXPORTS);
    check_absent("CoreFoundation", &img, &[GUARD, c"__tlv_bootstrap"]);
    check_absent("CoreFoundation", &img, &CF_NOT_EXPORTED);

    WRONG_LIB.store(0, Relaxed);
    let all = image_with(CF, Some(fake_host_all));
    check!(
        all.is_some(),
        "CoreFoundation built against high host addresses returned no buffer"
    );
    if let Some(all) = &all
        && let Some(aly) = layout_of("CoreFoundation (high)", all, name(CF))
    {
        check_natives_are("CoreFoundation (high)", all, fake_host_value);
        check_function_stubs("CoreFoundation (high)", all, &aly, CF, &CF_FUNCTIONS);
        if host_has == r.natives.len() {
            check!(
                all.len == img.len && aly.trie_off == ly.trie_off && aly.trie_size == ly.trie_size,
                "a terminal's width depends on its value: {} and {} bytes",
                all.len,
                img.len
            );
        }
        check!(
            aly.trie_off == ly.trie_off && same_segments(all, &img, &ly),
            "the stubs or __DATA differ when only native addresses change"
        );
    }

    let mut some = None;
    let mut again = None;
    let log = captured(|| {
        let prev = VERBOSE.swap(1, Relaxed);
        some = image_with(CF, Some(fake_host_some));
        again = image_with(CF, Some(fake_host_some));
        VERBOSE.store(prev, Relaxed);
    });
    check!(
        WRONG_LIB.load(Relaxed) == 0,
        "the host lookup was asked about another library"
    );
    check!(
        some.is_some(),
        "CoreFoundation built with missing host names returned no buffer"
    );
    if let Some(some) = &some
        && let Some(sly) = layout_of("CoreFoundation (missing)", some, name(CF))
    {
        check_natives_are("CoreFoundation (missing)", some, |k| {
            if fake_misses(k) { 0 } else { fake_host_value(k) }
        });
        check_function_stubs("CoreFoundation (missing)", some, &sly, CF, &CF_FUNCTIONS);
        check!(some.len < img.len, "leaving native names out did not shrink the trie");
        check!(
            sly.trie_off == ly.trie_off && same_segments(some, &img, &ly),
            "the stubs or __DATA differ when native names are missing"
        );
    }
    check!(
        matches!((&some, &again), (Some(a), Some(b)) if a.bytes() == b.bytes()),
        "two builds against the same missing names are not identical"
    );
    for (k, (sym, _)) in r.natives.iter().enumerate() {
        let n = log.matches(&format!("does not export {}\n", name(sym))).count();
        if host_native(k) == 0 {
            continue;
        }
        if fake_misses(k) {
            check!(
                n == 1,
                "{} went missing in two builds and was logged {n} times",
                name(sym)
            );
        } else {
            check!(n == 0, "{} resolved but was logged missing {n} times", name(sym));
        }
    }
}

/// Runs `f` with fd 2 in a temporary file: what it wrote.
fn captured(f: impl FnOnce()) -> String {
    let path = std::env::temp_dir().join(format!("ocerz-vdylib-log-{}", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    // SAFETY: fd 2 is saved, redirected and restored.
    unsafe {
        let saved = libc::dup(2);
        libc::dup2(std::os::fd::AsRawFd::as_raw_fd(&file), 2);
        f();
        libc::dup2(saved, 2);
        libc::close(saved);
    }
    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap_or_default()).into_owned();
    let _ = std::fs::remove_file(path);
    text
}

/// libSystem with its guard slot zeroed.
fn libsystem_unguarded() -> Option<Vec<u8>> {
    let img = image(LIB)?;
    let (found, guard) = img.resolve_at(0, GUARD);
    if !found || guard + SLOT_LEN > img.len as u64 {
        return None;
    }
    let mut out = img.bytes().to_vec();
    out[guard as usize..][..SLOT_LEN as usize].fill(0);
    Some(out)
}

/// Runs `f` in a forked child: the bytes it sent back, and whether it exited 0.
fn forked(f: impl FnOnce() -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let mut fds = [0; 2];
    // SAFETY: two writable ints; the child writes and exits, the parent drains then reaps.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return None;
        }
        libc::fflush(core::ptr::null_mut());
        let pid = libc::fork();
        if pid == 0 {
            libc::close(fds[0]);
            let Some(out) = f() else { libc::_exit(1) };
            let mut at = 0;
            while at < out.len() {
                let w = libc::write(fds[1], out[at..].as_ptr().cast(), out.len() - at);
                if w <= 0 {
                    libc::_exit(1);
                }
                at += w as usize;
            }
            libc::_exit(0);
        }
        libc::close(fds[1]);
        let mut pipe = <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fds[0]);
        let mut got = Vec::new();
        let read = std::io::Read::read_to_end(&mut pipe, &mut got);
        let mut status = 0;
        let reaped = pid > 0
            && libc::waitpid(pid, &mut status, 0) == pid
            && libc::WIFEXITED(status)
            && libc::WEXITSTATUS(status) == 0;
        (reaped && read.is_ok() && !got.is_empty()).then_some(got)
    }
}

const SYNTH_LIB: &CStr = c"/usr/lib/libocerzsynth.dylib";
const SYNTH_LIB2: &CStr = c"/usr/lib/libocerzsynth2.dylib";
const SYNTH_N: u32 = 6000;

/// Runs `f` in a child and adds its check counts to this process's.
fn in_child(what: &str, f: impl FnOnce()) {
    let got = forked(|| {
        let before = common::counts();
        f();
        let after = common::counts();
        Some(
            [after.0 - before.0, after.1 - before.1]
                .iter()
                .flat_map(|n| (*n as u64).to_le_bytes())
                .collect(),
        )
    });
    check!(
        got.as_ref().is_some_and(|g| g.len() == 16),
        "{what}: the child did not report back"
    );
    if let Some(g) = got.filter(|g| g.len() == 16) {
        let n = |at: usize| u64::from_le_bytes(g[at..at + 8].try_into().unwrap()) as usize;
        common::add_counts(n(0), n(8));
    }
}

fn synth_name(i: u32) -> String {
    if i % 500 == 7 {
        let mut s = format!("_synth_long_{i}_");
        while s.len() < 400 {
            s.push(char::from(b'a' + ((i as usize + s.len()) % 26) as u8));
        }
        return s;
    }
    format!("_synth_{i}")
}

fn synth_misses(i: u32) -> bool {
    i % 40 == 18
}

fn synth_value(i: u32) -> u64 {
    0x0000_1000_0000_0000 + (u64::from(i) << 12) + u64::from(i)
}

unsafe extern "C" fn synth_host(install: *const c_char, sym: *const c_char) -> *mut c_void {
    let i = text_of(sym)
        .strip_prefix("synthhost_")
        .and_then(|n| n.parse::<u32>().ok());
    match i {
        Some(i) if text_of(install) == name(SYNTH_LIB) && !synth_misses(i) => synth_value(i) as *mut c_void,
        _ => core::ptr::null_mut(),
    }
}

fn synth_kind(i: u32) -> u32 {
    if i == 3 {
        return API_SPECIAL;
    }
    match i % 10 {
        6 | 7 => API_STUB,
        8 => API_DATA,
        9 => API_VAR,
        _ => API_FN,
    }
}

fn write_synth(dir: &std::path::Path) -> std::io::Result<()> {
    let lib = name(SYNTH_LIB);
    let mut t = format!("# synthesized by test_vdylib\nocerz-apidb 1\nlibrary {lib}\nsdk macos 27.0\n");
    for i in 0..SYNTH_N {
        let n = synth_name(i);
        t += &match synth_kind(i) {
            API_SPECIAL => format!("special {n} exit\n"),
            API_STUB => format!("stub {n} synthetic\n"),
            API_DATA => format!("data {n} synthhost_{i}\n"),
            API_VAR => format!("var {n} {} stack_guard\n", if i % 20 == 9 { 24 } else { 8 }),
            _ => format!("fn {n} strlen L(p)\n"),
        };
    }
    std::fs::write(dir.join("libocerzsynth.dylib.api"), t)?;
    let t = format!(
        "ocerz-apidb 1\nlibrary {}\nsdk macos 27.0\nfn _two_a strlen L(p)\nstub _two_b synthetic\n\
         fn _two_c strlen L(p)\n",
        name(SYNTH_LIB2)
    );
    std::fs::write(dir.join("libocerzsynth2.dylib.api"), t)
}

fn synth_child() {
    let root = std::env::temp_dir().join(format!("ocerz-vdylib-{}", std::process::id()));
    let dir = root.join("macos/27.0");
    let made = std::fs::create_dir_all(&dir).and_then(|()| write_synth(&dir));
    check!(
        made.is_ok(),
        "cannot write the synthetic database under {}",
        root.display()
    );
    if made.is_err() {
        return;
    }
    // SAFETY: a single-threaded child.
    unsafe { std::env::set_var("OCERZ_APIDB", &root) };
    check!(have(SYNTH_LIB), "the synthetic library is not synthesized");
    check!(
        !have(LIB),
        "libSystem is synthesized from a database with no file for it"
    );

    let img2 = image_with(SYNTH_LIB2, Some(synth_host));
    let img = image_with(SYNTH_LIB, Some(synth_host));
    check!(
        img.is_some() && img2.is_some(),
        "the synthetic libraries were not built"
    );

    if let Some(img) = &img
        && let Some(ly) = layout_of("synthetic", img, name(SYNTH_LIB))
    {
        let kinds = || (0..SYNTH_N).map(synth_kind);
        let nfunc = kinds()
            .filter(|&k| k == API_FN || k == API_SPECIAL || k == API_STUB)
            .count() as u64;
        let nvar = kinds().filter(|&k| k == API_VAR).count();
        check!(
            ly.text.sect_found && ly.text.sect_size == nfunc * STUB_STRIDE,
            "synthetic __text is {} bytes, want {nfunc} stubs",
            ly.text.sect_size
        );
        check!(
            ly.text.vmsize >= 16 * 4096 && ly.data.vmsize >= 4 * 4096,
            "synthetic __TEXT is {} bytes and __DATA {}",
            ly.text.vmsize,
            ly.data.vmsize
        );
        check_database_stubs("synthetic", img, &ly, SYNTH_LIB);
        let (mut data_ok, mut data_n, mut var_ok, mut long_ok, mut long_n) = (0, 0, 0, 0, 0);
        for i in 0..SYNTH_N {
            let n = std::ffi::CString::new(synth_name(i)).unwrap();
            let ((found, v), (found_alt, v_alt)) = (img.resolve(&n), img.resolve_at(LOAD_BASE_ALT, &n));
            if n.as_bytes().len() > 300 {
                long_n += 1;
                long_ok += u32::from(found);
            }
            if synth_kind(i) == API_DATA {
                data_n += 1;
                let good = if synth_misses(i) {
                    !found && !found_alt
                } else {
                    found && found_alt && v == synth_value(i) && v_alt == synth_value(i)
                };
                data_ok += u32::from(good);
            } else if synth_kind(i) == API_VAR && found {
                let off = v - LOAD_BASE;
                let g = if off + 8 <= img.len as u64 { img.rd64(off) } else { 0 };
                var_ok += usize::from(guard_shape_ok(g));
            }
        }
        check!(
            data_ok == data_n,
            "only {data_ok} of {data_n} synthetic data records resolve as they must"
        );
        check!(
            var_ok == nvar,
            "only {var_ok} of {nvar} synthetic var slots hold a filled canary"
        );
        check!(
            long_n > 0 && long_ok == long_n,
            "only {long_ok} of {long_n} long names resolve"
        );
        check_absent(
            "synthetic",
            img,
            &[
                c"_synth_6000",
                c"_synth_",
                c"_synth_long_7_",
                c"_synth_10000",
                c"_synth_1a",
            ],
        );
    }
    if let Some(img2) = &img2
        && let Some(ly2) = layout_of("synthetic second", img2, name(SYNTH_LIB2))
    {
        check_database_stubs("synthetic second", img2, &ly2, SYNTH_LIB2);
    }
    check!(
        library(SYNTH_LIB2).and_then(db_ordinal) == Some(1) && library(SYNTH_LIB).and_then(db_ordinal) == Some(0),
        "the synthetic files are not numbered 0 and 1 in directory order"
    );
    let _ = std::fs::remove_dir_all(root);
}

struct TrieSeen<'a> {
    img: &'a Image,
    api: &'static ApiLibrary,
    what: &'a str,
    visited: i32,
    stop_at: i32,
}

unsafe extern "C" fn trie_seen_visit(ctx: *mut c_void, sym: *const c_char, value: u64, flags: u64) -> i32 {
    // SAFETY: the TrieSeen passed to dyld_trie_each and its C string.
    let (t, sym) = unsafe { (&mut *ctx.cast::<TrieSeen>(), CStr::from_ptr(sym)) };
    let (found, want) = t.img.resolve(sym);
    t.visited += 1;
    check!(
        found && want == value,
        "{}: the trie walk visits {} at {value:#x} (flags {flags:#x}), the resolver answers {found} {want:#x}",
        t.what,
        name(sym)
    );
    // SAFETY: a library and a C string.
    let known = unsafe { !apidb_find(t.api, sym.as_ptr()).is_null() };
    check!(
        known,
        "{}: the trie walk visits {}, which the database does not name",
        t.what,
        name(sym)
    );
    i32::from(t.stop_at != 0 && t.visited == t.stop_at)
}

fn check_trie_each_of(what: &str, install: &CStr) {
    let (img, api) = (image(install), library(install));
    check!(
        img.is_some() && api.is_some(),
        "{what}: no image or no database to walk"
    );
    let (Some(img), Some(api)) = (img, api) else { return };
    let expected = entries(api).iter().filter(|e| img.resolve(export(e)).0).count() as i32;
    let walk = |stop_at| {
        let mut t = TrieSeen {
            img: &img,
            api,
            what,
            visited: 0,
            stop_at,
        };
        // SAFETY: an image and a visitor taking that context.
        let n = unsafe { dyld_trie_each(img.p, LOAD_BASE, Some(trie_seen_visit), (&raw mut t).cast()) };
        (n, t.visited)
    };
    let (n, visited) = walk(0);
    check!(
        n == expected && visited == expected,
        "{what}: the walk answered {n}, visited {visited}, want {expected}"
    );
    let (_, early) = walk(10);
    check!(
        early == 10,
        "{what}: a visitor that asked to stop at 10 was called {early} times"
    );

    let mut lc = HDR as u64;
    let mut cut = false;
    for _ in 0..img.rd32(16) {
        let (cmd, size) = (img.rd32(lc), img.rd32(lc + 4));
        if cmd == LC_EXPORTS_TRIE {
            // SAFETY: the command's datasize, inside the image.
            unsafe { img.p.add(lc as usize + 12).cast::<u32>().write_unaligned(2) };
            cut = true;
            break;
        }
        lc += u64::from(size);
    }
    check!(cut, "{what}: the image has no LC_DYLD_EXPORTS_TRIE to cut short");
    // SAFETY: the same image; no visitor.
    let r = unsafe { dyld_trie_each(img.p, LOAD_BASE, None, core::ptr::null_mut()) };
    check!(r == -1, "{what}: a trie cut to two bytes was walked instead of refused");
}

fn main() {
    // the databases sit beside the repository root, two levels up from this package
    if std::env::var_os("OCERZ_APIDB").is_none() {
        let apis = concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/apis");
        // SAFETY: before any thread.
        unsafe { std::env::set_var("OCERZ_APIDB", apis) };
    }
    in_child("the 6000-export synthetic library", synth_child);
    check!(load_cf_records(), "the database has no CoreFoundation records");

    let late = forked(|| {
        let _cf = image_with(CF, Some(fake_host_all))?;
        libsystem_unguarded()
    });

    check_libsystem();
    check_xmm_contracts();
    check_libsystem_database();
    check_corefoundation();
    check_trie_each_of("libSystem", LIB);
    check_trie_each_of("CoreFoundation", CF);

    check!(
        late.is_some(),
        "a child that built CoreFoundation before libSystem sent nothing back"
    );
    let early = libsystem_unguarded();
    check!(
        early.is_some(),
        "cannot rebuild libSystem to compare against the child's"
    );
    if let (Some(late), Some(early)) = (late, early) {
        check!(
            late == early,
            "libSystem built after CoreFoundation differs from libSystem built first"
        );
    }
    common::report("vdylib");
}
