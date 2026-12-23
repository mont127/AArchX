//! Lines 1-4328 of the C file `src/dyld.c`, part 1 of 2 of [`super`].
//!
//! Items here are visible to the other parts through `super::*`.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::apidb::ApiEntry;
use crate::cache::Cache;
use crate::cpu::Cpu;
use crate::macho::{LC_DYSYMTAB, LC_SYMTAB, LC_UUID, MH_EXECUTE, MH_PIE, MachHeader64, SegmentCommand64};
use crate::types::{EFORMAT, ENOMEM, EUNSUP, OK};
use crate::util::{cbuf, cbuf_set, cstr_bytes};
use crate::vm::Vm;

/// C `DYN_ARENA_SIZE` (src/dyld.c:616).
pub(super) const DYN_ARENA_SIZE: u64 = 256u64 << 30u64;

/// C `DYN_STACK_SIZE` (src/dyld.c:617).
pub(super) const DYN_STACK_SIZE: u64 = 8u64 << 20u64;

/// C `MISS_LIST_MAX` (src/dyld.c:618).
pub(super) const MISS_LIST_MAX: u64 = 24u64;

/// C `BIND_ORDINAL_FLAT_LOOKUP` (src/dyld.c:619).
pub(super) const BIND_ORDINAL_FLAT_LOOKUP: i64 = -2i64;

/// C `static unsigned long g_dynlookup_miss` (src/dyld.c:621).
pub(super) static G_DYNLOOKUP_MISS: AtomicU64 = AtomicU64::new(0);

/// Port of C `rd32` (src/dyld.c:623).
///
/// # Safety
///
/// `p` must be readable for 4 bytes.
pub(super) unsafe fn rd32(p: *const u8) -> u32 {
    // SAFETY: per the contract.
    unsafe { p.cast::<u32>().read_unaligned() }
}

/// Port of C `rd64` (src/dyld.c:624).
///
/// # Safety
///
/// `p` must be readable for 8 bytes.
pub(super) unsafe fn rd64(p: *const u8) -> u64 {
    // SAFETY: per the contract.
    unsafe { p.cast::<u64>().read_unaligned() }
}

/// Port of C `wr64` (src/dyld.c:625).
///
/// # Safety
///
/// `p` must be writable for 8 bytes.
pub(super) unsafe fn wr64(p: *mut u8, v: u64) {
    // SAFETY: per the contract.
    unsafe { p.cast::<u64>().write_unaligned(v) }
}

/// Port of C `rd16` (src/dyld.c:626).
///
/// # Safety
///
/// `p` must be readable for 2 bytes.
pub(super) unsafe fn rd16(p: *const u8) -> u16 {
    // SAFETY: per the contract.
    unsafe { p.cast::<u16>().read_unaligned() }
}

/// C `RF_MAX` (src/dyld.c:637).
pub(super) const RF_MAX: u64 = 1024u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/dyld.c:638:8)` (dyld.c:638).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GRfT {
    pub p: *mut u8,
    pub n: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(GRfT, p) == 0);
    assert!(core::mem::offset_of!(GRfT, n) == 8);
    assert!(core::mem::size_of::<GRfT>() == 16);
    assert!(core::mem::align_of::<GRfT>() == 8);
};

impl Default for GRfT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/dyld.c:638:8)[1024] g_rf` (src/dyld.c:638).
pub(super) static G_RF: crate::util::RacyCell<[GRfT; 1024]> =
    // SAFETY: all-zero bytes are a valid `[GRfT; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_rf_n` (src/dyld.c:639).
pub(super) static G_RF_N: AtomicI32 = AtomicI32::new(0);

/// C `static pthread_mutex_t g_rf_lock` (src/dyld.c:640).
pub(super) static G_RF_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `read_file` (src/dyld.c:642): a file's bytes, mapped (or read when the map table is full or
/// OCERZ_NO_MAP_FILES is set); null when it cannot be read or is empty.
///
/// # Safety
///
/// `path` must be a C string and `len_out` writable.
pub(super) unsafe fn read_file(path: *const c_char, len_out: *mut usize) -> *mut u8 {
    // SAFETY: per the contract; the map table is changed under G_RF_LOCK.
    unsafe {
        let fd = libc::open(path, libc::O_RDONLY);
        if fd < 0 {
            return core::ptr::null_mut();
        }
        let sz = libc::lseek(fd, 0, libc::SEEK_END);
        if sz <= 0 {
            libc::close(fd);
            return core::ptr::null_mut();
        }
        let sz = sz as usize;
        let mut buf = libc::MAP_FAILED.cast::<u8>();
        {
            let _g = locked(&G_RF_LOCK);
            let n = G_RF_N.load(Relaxed);
            if (n as u64) < RF_MAX && getenv(c"OCERZ_NO_MAP_FILES").is_none() {
                buf = libc::mmap(
                    core::ptr::null_mut(),
                    sz,
                    libc::PROT_READ,
                    libc::MAP_PRIVATE | MAP_RESILIENT_CODESIGN,
                    fd,
                    0,
                )
                .cast();
            }
            if buf != libc::MAP_FAILED.cast() {
                (*G_RF.get())[n as usize] = GRfT { p: buf, n: sz };
                G_RF_N.store(n + 1, Relaxed);
            }
        }
        if buf == libc::MAP_FAILED.cast() {
            buf = libc::malloc(sz).cast();
            if buf.is_null() || libc::pread(fd, buf.cast(), sz, 0) != sz as isize {
                libc::free(buf.cast());
                libc::close(fd);
                return core::ptr::null_mut();
            }
        }
        libc::close(fd);
        *len_out = sz;
        buf
    }
}

/// Port of C `free_file` (src/dyld.c:675).
///
/// # Safety
///
/// `p` must be null or a buffer `read_file` returned.
pub(super) unsafe fn free_file(p: *mut c_void) {
    if p.is_null() {
        return;
    }
    // SAFETY: per the contract; the map table is changed under G_RF_LOCK.
    unsafe {
        {
            let _g = locked(&G_RF_LOCK);
            let rf = &mut *G_RF.get();
            let n = G_RF_N.load(Relaxed) as usize;
            if let Some(i) = (0..n).rev().find(|&i| rf[i].p.cast() == p) {
                libc::munmap(p, rf[i].n);
                rf[i] = rf[n - 1];
                G_RF_N.store(n as i32 - 1, Relaxed);
                return;
            }
        }
        libc::free(p);
    }
}

/// Port of C `select_slice` (src/dyld.c:691): the x86-64 Mach-O in a thin or fat file, or null.
///
/// # Safety
///
/// `buf` must be readable for `len` bytes, and `len` at least 8.
pub(super) unsafe fn select_slice(buf: *const u8, len: usize) -> *const u8 {
    // SAFETY: per the contract; fat headers are read inside the buffer as C read them.
    unsafe {
        let magic = rd32(buf);
        if magic == MH_MAGIC_64 {
            return if len >= 8 && rd32(buf.add(4)) == CPU_TYPE_X86_64 {
                buf
            } else {
                core::ptr::null()
            };
        }
        if matches!(magic, FAT_MAGIC | FAT_CIGAM | FAT_MAGIC_64 | FAT_CIGAM_64) {
            let swap = magic == FAT_CIGAM || magic == FAT_CIGAM_64;
            let is64 = magic == FAT_MAGIC_64 || magic == FAT_CIGAM_64;
            let mut nfat = rd32(buf.add(4));
            if swap {
                nfat = nfat.swap_bytes();
            }
            let fa = buf.add(8);
            let stride = if is64 { 32 } else { 20 };
            for i in 0..nfat as usize {
                let e = fa.add(i * stride);
                let mut cputype = rd32(e);
                let mut off = if is64 {
                    rd64(e.add(8))
                } else {
                    u64::from(rd32(e.add(8)))
                };
                if swap {
                    cputype = cputype.swap_bytes();
                    off = if is64 {
                        off.swap_bytes()
                    } else {
                        u64::from((off as u32).swap_bytes())
                    };
                }
                if cputype == CPU_TYPE_X86_64 && off < len as u64 {
                    return buf.add(off as usize);
                }
            }
        }
        core::ptr::null()
    }
}

/// Port of C `ocerz_peek_dynamic` (src/dyld.c:719): 1 for an executable dyld loads, 0 for a static one, -1 when
/// it cannot be read, -2 when it has no x86-64 slice.
///
/// # Safety
///
/// `path` must be a C string.
pub unsafe fn peek_dynamic(path: *const c_char) -> i32 {
    let mut flen = 0usize;
    // SAFETY: per the contract; load commands are walked as C walked them.
    unsafe {
        let buf = read_file(path, &raw mut flen);
        if buf.is_null() {
            return -1;
        }
        let slice = select_slice(buf, flen);
        if slice.is_null() {
            free_file(buf.cast());
            return -2;
        }
        let ncmds = rd32(slice.add(16));
        let mut lc = slice.add(MH64);
        let (mut dynamic, mut has_thread, mut has_dylinker) = (-1, false, false);
        for _ in 0..ncmds {
            let cmd = rd32(lc);
            if cmd == LC_MAIN {
                dynamic = 1;
                break;
            }
            has_thread |= cmd == LC_UNIXTHREAD;
            has_dylinker |= cmd == LC_LOAD_DYLINKER;
            lc = lc.add(rd32(lc.add(4)) as usize);
        }
        if dynamic < 0 && has_thread {
            dynamic = i32::from(has_dylinker);
        }
        free_file(buf.cast());
        dynamic
    }
}

/// C `DYN_SEG_MAX` (src/dyld.c:751).
pub(super) const DYN_SEG_MAX: u64 = 16u64;

/// C `DynImage` (dyld.c:753).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DynImage {
    pub slice: *const u8,
    pub owned_buf: *mut u8,
    pub path: [c_char; 1024],
    pub install_name: [c_char; 1024],
    pub id_name: [c_char; 1024],
    pub rpath_name: [c_char; 256],
    pub slide: u64,
    pub load_base: u64,
    pub main_entry: u64,
    pub thread_entry: u64,
    pub cf_off: u32,
    pub cf_size: u32,
    pub rebase_off: u32,
    pub rebase_size: u32,
    pub bind_off: u32,
    pub bind_size: u32,
    pub weak_bind_off: u32,
    pub weak_bind_size: u32,
    pub lazy_bind_off: u32,
    pub lazy_bind_size: u32,
    pub has_dyld_info: i32,
    pub seg_vmaddr: [u64; 16],
    pub seg_count: i32,
    pub is_pie: i32,
    pub scan_lo: u64,
    pub scan_hi: u64,
    pub links_dylib: i32,
    pub links_cf: i32,
    pub is_virtual: i32,
    pub local: i32,
    pub guest_root: i32,
    pub seq: u32,
    pub map_base: u64,
    pub map_size: u64,
    pub file_dev: u64,
    pub file_ino: u64,
    pub symidx: *mut SymIndex,
    pub symtab_ix: *mut SymIndex,
    pub ext_slice: *const u8,
    pub ext_slide: u64,
    pub ext_lo: u64,
    pub ext_hi: u64,
    pub ext_xlo: u64,
    pub ext_xhi: u64,
    pub tc_ident: u64,
    pub cache_image: i32,
    pub cache_half: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(DynImage, slice) == 0);
    assert!(core::mem::offset_of!(DynImage, owned_buf) == 8);
    assert!(core::mem::offset_of!(DynImage, path) == 16);
    assert!(core::mem::offset_of!(DynImage, install_name) == 1040);
    assert!(core::mem::offset_of!(DynImage, id_name) == 2064);
    assert!(core::mem::offset_of!(DynImage, rpath_name) == 3088);
    assert!(core::mem::offset_of!(DynImage, slide) == 3344);
    assert!(core::mem::offset_of!(DynImage, load_base) == 3352);
    assert!(core::mem::offset_of!(DynImage, main_entry) == 3360);
    assert!(core::mem::offset_of!(DynImage, thread_entry) == 3368);
    assert!(core::mem::offset_of!(DynImage, cf_off) == 3376);
    assert!(core::mem::offset_of!(DynImage, cf_size) == 3380);
    assert!(core::mem::offset_of!(DynImage, rebase_off) == 3384);
    assert!(core::mem::offset_of!(DynImage, rebase_size) == 3388);
    assert!(core::mem::offset_of!(DynImage, bind_off) == 3392);
    assert!(core::mem::offset_of!(DynImage, bind_size) == 3396);
    assert!(core::mem::offset_of!(DynImage, weak_bind_off) == 3400);
    assert!(core::mem::offset_of!(DynImage, weak_bind_size) == 3404);
    assert!(core::mem::offset_of!(DynImage, lazy_bind_off) == 3408);
    assert!(core::mem::offset_of!(DynImage, lazy_bind_size) == 3412);
    assert!(core::mem::offset_of!(DynImage, has_dyld_info) == 3416);
    assert!(core::mem::offset_of!(DynImage, seg_vmaddr) == 3424);
    assert!(core::mem::offset_of!(DynImage, seg_count) == 3552);
    assert!(core::mem::offset_of!(DynImage, is_pie) == 3556);
    assert!(core::mem::offset_of!(DynImage, scan_lo) == 3560);
    assert!(core::mem::offset_of!(DynImage, scan_hi) == 3568);
    assert!(core::mem::offset_of!(DynImage, links_dylib) == 3576);
    assert!(core::mem::offset_of!(DynImage, links_cf) == 3580);
    assert!(core::mem::offset_of!(DynImage, is_virtual) == 3584);
    assert!(core::mem::offset_of!(DynImage, local) == 3588);
    assert!(core::mem::offset_of!(DynImage, guest_root) == 3592);
    assert!(core::mem::offset_of!(DynImage, seq) == 3596);
    assert!(core::mem::offset_of!(DynImage, map_base) == 3600);
    assert!(core::mem::offset_of!(DynImage, map_size) == 3608);
    assert!(core::mem::offset_of!(DynImage, file_dev) == 3616);
    assert!(core::mem::offset_of!(DynImage, file_ino) == 3624);
    assert!(core::mem::offset_of!(DynImage, symidx) == 3632);
    assert!(core::mem::offset_of!(DynImage, symtab_ix) == 3640);
    assert!(core::mem::offset_of!(DynImage, ext_slice) == 3648);
    assert!(core::mem::offset_of!(DynImage, ext_slide) == 3656);
    assert!(core::mem::offset_of!(DynImage, ext_lo) == 3664);
    assert!(core::mem::offset_of!(DynImage, ext_hi) == 3672);
    assert!(core::mem::offset_of!(DynImage, ext_xlo) == 3680);
    assert!(core::mem::offset_of!(DynImage, ext_xhi) == 3688);
    assert!(core::mem::offset_of!(DynImage, tc_ident) == 3696);
    assert!(core::mem::offset_of!(DynImage, cache_image) == 3704);
    assert!(core::mem::offset_of!(DynImage, cache_half) == 3708);
    assert!(core::mem::size_of::<DynImage>() == 3712);
    assert!(core::mem::align_of::<DynImage>() == 8);
};

impl Default for DynImage {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `DYN_DIMG_MAX` (src/dyld.c:799).
pub(super) const DYN_DIMG_MAX: u64 = 2048u64;

/// C `static DynImage[2048] g_dimgs` (src/dyld.c:800).
pub(super) static G_DIMGS: crate::util::RacyCell<[DynImage; 2048]> =
    // SAFETY: all-zero bytes are a valid `[DynImage; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_dimgs_n` (src/dyld.c:801).
pub(super) static G_DIMGS_N: AtomicI32 = AtomicI32::new(0);

/// C `static _Atomic(unsigned int) g_dimgs_gen` (src/dyld.c:806).
pub(super) static G_DIMGS_GEN: crate::util::RacyCell<AtomicU32> =
    // SAFETY: all-zero bytes are a valid `AtomicU32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static DynImage g_main_dimg` (src/dyld.c:807).
pub(super) static G_MAIN_DIMG: crate::util::RacyCell<DynImage> =
    // SAFETY: all-zero bytes are a valid `DynImage`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_main_dimg_valid` (src/dyld.c:808).
pub(super) static G_MAIN_DIMG_VALID: AtomicI32 = AtomicI32::new(0);

/// C `static DynImage * g_main_loading` (src/dyld.c:810).
pub(super) static G_MAIN_LOADING: core::sync::atomic::AtomicPtr<DynImage> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static char[1024] g_main_hostpath` (src/dyld.c:811).
pub(super) static G_MAIN_HOSTPATH: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_main_dev` (src/dyld.c:812).
pub(super) static G_MAIN_DEV: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_main_ino` (src/dyld.c:812).
pub(super) static G_MAIN_INO: AtomicU64 = AtomicU64::new(0);

/// C `uint64_t ocerz_main_mh`.
pub static MAIN_MH: AtomicU64 = AtomicU64::new(0);

/// C `static OcerzCache * g_run_cache` (src/dyld.c:816).
pub(super) static G_RUN_CACHE: core::sync::atomic::AtomicPtr<Cache> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_dyld_resolve_guest_sym` (src/dyld.c:817).
///
/// # Safety
///
/// `name` must be null or a C string.
pub unsafe fn dyld_resolve_guest_sym(name: *const c_char) -> u64 {
    if name.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        if crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32 {
            let mut found = 0;
            let mut hit: *const c_char = core::ptr::null();
            return virt_flat_resolve_ex(name, core::ptr::null(), &raw mut found, &raw mut hit);
        }
        let cache = G_RUN_CACHE.load(Relaxed);
        if cache.is_null() {
            return 0;
        }
        crate::cache::cache_resolve(cache, name)
    }
}

/// C `static struct OcerzVM * g_run_vm` (src/dyld.c:831).
pub(super) static G_RUN_VM: core::sync::atomic::AtomicPtr<Vm> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint64_t[5] g_run_init_args` (src/dyld.c:832).
pub(super) static G_RUN_INIT_ARGS: crate::util::RacyCell<[u64; 5]> =
    // SAFETY: all-zero bytes are a valid `[u64; 5]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_run_init_ready` (src/dyld.c:833).
pub(super) static G_RUN_INIT_READY: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_dlerror_g` (src/dyld.c:834).
pub(super) static G_DLERROR_G: AtomicU64 = AtomicU64::new(0);

/// Port of C `dimg_changed` (src/dyld.c:834).
pub(super) fn dimg_changed() {
    // SAFETY: a static atomic.
    unsafe { &*G_DIMGS_GEN.get() }.fetch_add(1, AcqRel);
}

/// Port of C `dimg_gen` (src/dyld.c:839).
pub(super) fn dimg_gen() -> u64 {
    // SAFETY: a static atomic.
    (u64::from(unsafe { &*G_DIMGS_GEN.get() }.load(Acquire)) << 32) | u64::from(G_DIMGS_N.load(Relaxed) as u32)
}

/// C `DIMGIDX_BITS` (src/dyld.c:850).
pub(super) const DIMGIDX_BITS: u64 = 14u64;

/// C `DIMG_KEY_PATH` (src/dyld.c).
pub(super) const DIMG_KEY_PATH: i64 = 0;

/// C `DIMG_KEY_INSTALL` (src/dyld.c).
pub(super) const DIMG_KEY_INSTALL: i64 = 1;

/// C `DIMG_KEY_ID` (src/dyld.c).
pub(super) const DIMG_KEY_ID: i64 = 2;

/// C `DIMG_KEY_RPATH` (src/dyld.c).
pub(super) const DIMG_KEY_RPATH: i64 = 3;

/// C `DIMG_KEYS` (src/dyld.c).
pub(super) const DIMG_KEYS: i64 = 4;

/// C `struct (unnamed at /Users/maitr/AArchX/src/dyld.c:852:8)` (dyld.c:852).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GDimgidxT {
    pub h: u32,
    pub idx1: i32,
    pub kind: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(GDimgidxT, h) == 0);
    assert!(core::mem::offset_of!(GDimgidxT, idx1) == 4);
    assert!(core::mem::offset_of!(GDimgidxT, kind) == 8);
    assert!(core::mem::size_of::<GDimgidxT>() == 12);
    assert!(core::mem::align_of::<GDimgidxT>() == 4);
};

impl Default for GDimgidxT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/dyld.c:852:8)[16384] g_dimgidx` (src/dyld.c:852).
pub(super) static G_DIMGIDX: crate::util::RacyCell<[GDimgidxT; 16384]> =
    // SAFETY: all-zero bytes are a valid `[GDimgidxT; 16384]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned int g_dimgidx_n` (src/dyld.c:853).
pub(super) static G_DIMGIDX_N: AtomicU32 = AtomicU32::new(0);

/// Port of C `dimg_key` (src/dyld.c:853).
///
/// # Safety
///
/// `d` must be valid.
pub(super) unsafe fn dimg_key(d: *const DynImage, kind: i32) -> *const c_char {
    // SAFETY: per the contract.
    unsafe {
        match i64::from(kind) {
            DIMG_KEY_PATH => (*d).path.as_ptr(),
            DIMG_KEY_INSTALL => (*d).install_name.as_ptr(),
            DIMG_KEY_ID => (*d).id_name.as_ptr(),
            _ => (*d).rpath_name.as_ptr(),
        }
    }
}

/// Port of C `dimg_index_put` (src/dyld.c:859).
pub(super) fn dimg_index_put(idx: i32, kind: i32) {
    // SAFETY: the image list and index are changed under the dyld lock, as in C.
    unsafe {
        let k = dimg_key(&raw const (*G_DIMGS.get())[idx as usize], kind);
        if *k == 0 {
            return;
        }
        let ix = &mut *G_DIMGIDX.get();
        let h = depmap_hash(k);
        let m = (1u32 << DIMGIDX_BITS) - 1;
        let mut s = h & m;
        loop {
            let e = &mut ix[s as usize];
            if e.idx1 == 0 {
                e.h = h;
                e.kind = kind;
                e.idx1 = idx + 1;
                G_DIMGIDX_N.fetch_add(1, Relaxed);
                return;
            }
            if e.idx1 == idx + 1 && e.kind == kind && e.h == h {
                return;
            }
            s = (s + 1) & m;
        }
    }
}

/// Port of C `dimg_index` (src/dyld.c:877).
///
/// # Safety
///
/// `d` must be an entry of the image list.
pub(super) unsafe fn dimg_index(d: *mut DynImage) {
    // SAFETY: per the contract.
    unsafe {
        if G_DIMGIDX_N.load(Relaxed) >= (3u32 << DIMGIDX_BITS) / 4 {
            core::ptr::write_bytes(G_DIMGIDX.get(), 0, 1);
            G_DIMGIDX_N.store(0, Relaxed);
            for i in 0..G_DIMGS_N.load(Relaxed) {
                for k in 0..DIMG_KEYS as i32 {
                    dimg_index_put(i, k);
                }
            }
        }
        let idx = d.offset_from(G_DIMGS.get().cast::<DynImage>()) as i32;
        for k in 0..DIMG_KEYS as i32 {
            dimg_index_put(idx, k);
        }
    }
}

/// Port of C `dimg_index_find` (src/dyld.c:891).
///
/// # Safety
///
/// `key` must be a C string.
pub(super) unsafe fn dimg_index_find(key: *const c_char, by_name: i32) -> *mut DynImage {
    // SAFETY: per the contract; the index is read as C read it.
    unsafe {
        if *key == 0 {
            return core::ptr::null_mut();
        }
        let ix = &*G_DIMGIDX.get();
        let h = depmap_hash(key);
        let m = (1u32 << DIMGIDX_BITS) - 1;
        let n = G_DIMGS_N.load(Relaxed);
        let all = G_DIMGS.get().cast::<DynImage>();
        let mut best = -1;
        let mut s = h & m;
        while ix[s as usize].idx1 != 0 {
            let e = &ix[s as usize];
            let (i, kind) = (e.idx1 - 1, e.kind);
            if e.h == h
                && i32::from(i64::from(kind) != DIMG_KEY_PATH) == by_name
                && i < n
                && (best < 0 || i < best)
                && libc::strcmp(dimg_key(all.add(i as usize), kind), key) == 0
            {
                best = i;
            }
            s = (s + 1) & m;
        }
        if best < 0 {
            core::ptr::null_mut()
        } else {
            all.add(best as usize)
        }
    }
}

/// Port of C `dimg_find_by_path` (src/dyld.c:909).
///
/// # Safety
///
/// `path` must be a C string.
pub(super) unsafe fn dimg_find_by_path(path: *const c_char) -> *mut DynImage {
    // SAFETY: per the contract.
    unsafe { dimg_index_find(path, 0) }
}

/// Port of C `dimg_find_by_install_name` (src/dyld.c:914).
///
/// # Safety
///
/// `iname` must be a C string.
pub(super) unsafe fn dimg_find_by_install_name(iname: *const c_char) -> *mut DynImage {
    // SAFETY: per the contract.
    unsafe { dimg_index_find(iname, 1) }
}

/// Port of C `dimg_record_id` (src/dyld.c:919): the LC_ID_DYLIB name into `id_name`.
///
/// # Safety
///
/// `d` must be valid with a mapped slice.
pub(super) unsafe fn dimg_record_id(d: *mut DynImage) {
    // SAFETY: per the contract.
    unsafe {
        let mh = (*d).slice;
        let ncmds = rd32(mh.add(16));
        let mut lc = mh.add(MH64);
        for _ in 0..ncmds {
            let csize = rd32(lc.add(4));
            let noff = rd32(lc.add(8));
            if rd32(lc) == LC_ID_DYLIB && noff < csize {
                let s = core::slice::from_raw_parts(lc.add(noff as usize), (csize - noff) as usize);
                let s = s.iter().position(|&c| c == 0).map_or(s, |n| &s[..n]);
                cbuf_set(&mut (*d).id_name, s);
                return;
            }
            lc = lc.add(csize as usize);
        }
    }
}

/// Port of C `file_identity` (src/dyld.c:935).
///
/// # Safety
///
/// `path` must be a C string; `dev` and `ino` writable.
pub(super) unsafe fn file_identity(path: *const c_char, dev: *mut u64, ino: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let fd = libc::open(path, libc::O_RDONLY);
        if fd < 0 {
            return 0;
        }
        let mut st: libc::stat = core::mem::zeroed();
        let ok = libc::fstat(fd, &raw mut st) == 0 && st.st_ino != 0;
        libc::close(fd);
        if !ok {
            return 0;
        }
        *dev = st.st_dev as u64;
        *ino = st.st_ino;
        1
    }
}

/// Port of C `dimg_find_by_identity` (src/dyld.c:951).
///
/// # Safety
///
/// As `dimgs`.
pub(super) unsafe fn dimg_find_by_identity(dev: u64, ino: u64) -> *mut DynImage {
    // SAFETY: per the contract.
    unsafe { dimgs() }
        .iter_mut()
        .find(|d| d.file_ino == ino && d.file_dev == dev)
        .map_or(core::ptr::null_mut(), |d| d as *mut DynImage)
}

/// Port of C `ocerz_dyld_dump_images` (src/dyld.c:959).
pub fn dyld_dump_images() {
    // SAFETY: read as C read it.
    let ims = unsafe { dimgs() };
    let mut s = format!(
        "ocerz: IMGMAP[{}] n={} arena_lo={}\n",
        // SAFETY: getpid(2).
        unsafe { libc::getpid() },
        ims.len(),
        Hx(crate::mem::ARENA_LO.load(Relaxed))
    );
    for (i, im) in ims.iter().enumerate() {
        let lo = im.load_base;
        let mut hi = lo;
        for s in 0..im.seg_count as usize {
            hi = hi.max(im.seg_vmaddr[s].wrapping_add(im.slide));
        }
        s.push_str(&format!(
            "ocerz:   img[{}] base={} slide={} segs={} hi~={} {}\n",
            i,
            Hx(lo),
            Hx(im.slide),
            im.seg_count,
            Hx(hi),
            String::from_utf8_lossy(dimg_name(im))
        ));
    }
    diag!("{}", s);
}

/// Port of C `ocerz_dyld_name_for_addr` (src/dyld.c:976): the image an address falls in, by the nearest load
/// base below it.
///
/// # Safety
///
/// `base_out` null or writable.
pub unsafe fn dyld_name_for_addr(addr: u64, base_out: *mut u64) -> *const c_char {
    // SAFETY: per the contract; read as C read it.
    unsafe {
        let mut best: Option<&DynImage> = None;
        for d in dimgs().iter() {
            if d.load_base <= addr && best.is_none_or(|b| d.load_base > b.load_base) {
                best = Some(d);
            }
        }
        let mut cbase = 0u64;
        let cname = crate::cache::cache_name_for_addr(addr, &raw mut cbase);
        if !cname.is_null() && best.is_none_or(|b| cbase > b.load_base) {
            if !base_out.is_null() {
                *base_out = cbase;
            }
            return cname;
        }
        let Some(b) = best else { return core::ptr::null() };
        if !base_out.is_null() {
            *base_out = b.load_base;
        }
        if b.install_name[0] != 0 {
            b.install_name.as_ptr()
        } else {
            b.path.as_ptr()
        }
    }
}

/// Port of C `dimg_record_extent` (src/dyld.c:996): the image's mapped and executable ranges, cached for
/// `dimg_segments_overlap`.
///
/// # Safety
///
/// `d` must be valid with a mapped slice.
pub(super) unsafe fn dimg_record_extent(d: *mut DynImage) {
    // SAFETY: per the contract.
    unsafe {
        let (mut lo, mut hi, mut xlo, mut xhi) = (!0u64, 0u64, !0u64, 0u64);
        let mh = (*d).slice;
        let ncmds = rd32(mh.add(16));
        let mut lc = mh.add(MH64);
        for _ in 0..ncmds {
            if rd32(lc) == LC_SEGMENT_64 && rd64(lc.add(32)) != 0 && rd32(lc.add(60)) != 0 {
                let slo = rd64(lc.add(24)).wrapping_add((*d).slide);
                let shi = slo.wrapping_add(rd64(lc.add(32)));
                lo = lo.min(slo);
                hi = hi.max(shi);
                if rd32(lc.add(60)) & VM_PROT_EXECUTE != 0 {
                    xlo = xlo.min(slo);
                    xhi = xhi.max(shi);
                }
            }
            lc = lc.add(rd32(lc.add(4)) as usize);
        }
        let d = &mut *d;
        d.ext_lo = lo;
        d.ext_hi = hi;
        d.ext_xlo = xlo;
        d.ext_xhi = xhi;
        d.ext_slide = d.slide;
        d.ext_slice = d.slice;
    }
}

/// Port of C `dimg_segments_overlap` (src/dyld.c:1023).
///
/// # Safety
///
/// `d` must be valid; its slice, when set, mapped.
pub(super) unsafe fn dimg_segments_overlap(d: *const DynImage, lo: u64, hi: u64, exec_only: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let d = &*d;
        if d.slice.is_null() || d.is_virtual != 0 {
            return 0;
        }
        if d.ext_slice == d.slice
            && d.ext_slide == d.slide
            && if exec_only != 0 {
                hi <= d.ext_xlo || lo >= d.ext_xhi
            } else {
                hi <= d.ext_lo || lo >= d.ext_hi
            }
        {
            return 0;
        }
        let mh = d.slice;
        let ncmds = rd32(mh.add(16));
        let mut lc = mh.add(MH64);
        for _ in 0..ncmds {
            if rd32(lc) == LC_SEGMENT_64
                && rd64(lc.add(32)) != 0
                && rd32(lc.add(60)) != 0
                && (exec_only == 0 || rd32(lc.add(60)) & VM_PROT_EXECUTE != 0)
            {
                let slo = rd64(lc.add(24)).wrapping_add(d.slide);
                let shi = slo.wrapping_add(rd64(lc.add(32)));
                if lo < shi && hi > slo {
                    return 1;
                }
            }
            lc = lc.add(rd32(lc.add(4)) as usize);
        }
        0
    }
}

/// Port of C `ocerz_dyld_guest_root_containing` (src/dyld.c:1049).
pub fn dyld_guest_root_containing(addr: u64) -> i32 {
    // SAFETY: read as C read it.
    for d in unsafe { dimgs() }.iter() {
        // SAFETY: a live image.
        if d.is_virtual == 0 && unsafe { dimg_segments_overlap(d, addr, addr + 1, 0) } != 0 {
            return d.guest_root;
        }
    }
    0
}

/// Port of C `ocerz_dyld_path_containing` (src/dyld.c:1059): the file of the guest image whose segments hold
/// `addr`.
///
/// # Safety
///
/// The result lives while the image does.
pub unsafe fn dyld_path_containing(addr: u64) -> *const c_char {
    // SAFETY: read as C read it.
    for d in unsafe { dimgs() }.iter() {
        // SAFETY: a live image.
        if d.is_virtual == 0
            && d.path[0] == b'/' as c_char
            // SAFETY: `d` is an entry of the image table.
            && unsafe { dimg_segments_overlap(d, addr, addr + 1, 0) } != 0
        {
            return d.path.as_ptr();
        }
    }
    core::ptr::null()
}

/// Port of C `ocerz_dyld_image_overlapping` (src/dyld.c:1069).
///
/// # Safety
///
/// `base_out` null or writable.
pub unsafe fn dyld_image_overlapping(lo: u64, hi: u64, exec_only: i32, base_out: *mut u64) -> *const c_char {
    // SAFETY: per the contract; read as C read it.
    unsafe {
        for d in dimgs().iter() {
            if dimg_segments_overlap(d, lo, hi, exec_only) != 0 {
                if !base_out.is_null() {
                    *base_out = d.load_base;
                }
                return if d.install_name[0] != 0 {
                    d.install_name.as_ptr()
                } else {
                    d.path.as_ptr()
                };
            }
        }
    }
    core::ptr::null()
}

/// Port of C `dimg_containing` (src/dyld.c:1082).
///
/// # Safety
///
/// As `dimgs`.
pub(super) unsafe fn dimg_containing(addr: u64) -> *mut DynImage {
    if addr == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: per the contract.
    unsafe {
        for d in dimgs().iter_mut() {
            if dimg_segments_overlap(d, addr, addr + 1, 0) != 0 {
                return d;
            }
        }
        if G_MAIN_DIMG_VALID.load(Relaxed) != 0 && dimg_segments_overlap(G_MAIN_DIMG.get(), addr, addr + 1, 0) != 0 {
            return G_MAIN_DIMG.get();
        }
    }
    core::ptr::null_mut()
}

/// Port of C `ident_mix` (src/dyld.c:1094): FNV-1a over `n` bytes.
///
/// # Safety
///
/// `p` must be readable for `n` bytes.
pub(super) unsafe fn ident_mix(h: u64, p: *const c_void, n: usize) -> u64 {
    // SAFETY: per the contract.
    let b = unsafe { core::slice::from_raw_parts(p.cast::<u8>(), n) };
    b.iter()
        .fold(h, |h, &c| (h ^ u64::from(c)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Port of C `ocerz_dyld_image_ident` (src/dyld.c:1104): the extent and identity of the image holding `addr`.
///
/// # Safety
///
/// The out pointers writable.
pub unsafe fn dyld_image_ident(addr: u64, lo: *mut u64, hi: *mut u64, ident: *mut u64) -> i32 {
    // SAFETY: per the contract; the image list is changed by the loading thread only.
    unsafe {
        let d = dimg_containing(addr);
        let id = if d.is_null() { 0 } else { dimg_tc_ident(d) };
        if id == 0 {
            return 0;
        }
        *lo = (*d).ext_lo;
        *hi = (*d).ext_hi;
        *ident = id;
    }
    1
}

/// Port of C `ocerz_dyld_image_of_ident` (src/dyld.c:1117): the image whose identity [`dyld_image_ident`] gave as
/// `ident`, where it is now.
///
/// # Safety
///
/// The out pointers writable.
pub unsafe fn dyld_image_of_ident(ident: u64, lo: *mut u64, hi: *mut u64) -> i32 {
    if ident == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let n = G_DIMGS_N.load(Relaxed);
        for i in -1..n {
            let d: *mut DynImage = if i >= 0 {
                &raw mut (*G_DIMGS.get())[i as usize]
            } else if G_MAIN_DIMG_VALID.load(Relaxed) != 0 {
                G_MAIN_DIMG.get()
            } else {
                continue;
            };
            if dimg_tc_ident(d) == ident {
                *lo = (*d).ext_lo;
                *hi = (*d).ext_hi;
                return 1;
            }
        }
    }
    0
}

/// Port of C `dimg_tc_ident` (src/dyld.c:1131): an identity for the image's code, for the translation cache.
///
/// # Safety
///
/// `d` a live image.
pub(super) unsafe fn dimg_tc_ident(d: *mut DynImage) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let img = &mut *d;
        if img.is_virtual != 0
            || img.slice.is_null()
            || img.ext_slice != img.slice
            || img.ext_slide != img.slide
            || img.ext_hi <= img.ext_lo
        {
            return 0;
        }
        if img.tc_ident == 0 {
            let mut h = ident_mix(0xcbf2_9ce4_8422_2325, c"ocerz-img-1".as_ptr().cast(), 11);
            let span = img.ext_hi - img.ext_lo;
            h = ident_mix(h, (&raw const span).cast(), size_of::<u64>());
            let mh = img.slice;
            let mut have_uuid = false;
            for (cmd, lc) in load_commands(mh) {
                if cmd == LC_UUID {
                    h = ident_mix(h, lc.add(8).cast(), 16);
                    have_uuid = true;
                }
            }
            if !have_uuid {
                h = ident_mix_stat(h, img.path.as_ptr());
                h = ident_mix(h, mh.cast(), size_of::<MachHeader64>() + rd32(mh.add(20)) as usize);
            }
            img.tc_ident = if h != 0 { h } else { 1 };
        }
        img.tc_ident
    }
}

/// Port of C `profile_ident` (src/dyld.c:1166).
///
/// # Safety
///
/// `slice` a whole Mach-O header and commands, `path` a C string.
pub(super) unsafe fn profile_ident(slice: *const u8, path: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let h = ident_mix(0xcbf2_9ce4_8422_2325, c"ocerz-prof-1".as_ptr().cast(), 12);
        match load_commands(slice).find(|c| c.0 == LC_UUID) {
            Some((_, lc)) => ident_mix(h, lc.add(8).cast(), 16) | 1,
            None => ident_mix_stat(h, path) | 1,
        }
    }
}

/// Port of C `launch_profile_ident` (src/dyld.c:1189).
///
/// The profile a launch keeps (tcache.rs): its program's, except in the Wine layout, where every process runs the same
/// loader and the loader's profile would be every Windows program's at once.  There the first .exe on the command line
/// (its summary, cli.rs) is part of it, so services.exe, cmd.exe and each game have their own.
///
/// # Safety
///
/// As [`profile_ident`].
pub(super) unsafe fn launch_profile_ident(slice: *const u8, path: *const c_char) -> u64 {
    // SAFETY: per the contract.
    let id = unsafe { profile_ident(slice, path) };
    if crate::mem::LOW_BASE.load(Relaxed) == 0 {
        return id;
    }
    // SAFETY: the summary is written once at startup.
    let summary = cbuf(unsafe { &*crate::globals::CMDLINE_SUMMARY.get() });
    let exe = summary
        .split(|&c| c == b' ')
        .find(|w| w.len() > 4 && w[w.len() - 4..].eq_ignore_ascii_case(b".exe"));
    match exe {
        Some(w) => {
            let low = w[..w.len().min(256)].to_ascii_lowercase();
            // SAFETY: the slice's own bytes.
            unsafe { ident_mix(id, low.as_ptr().cast(), low.len()) | 1 }
        }
        None => id,
    }
}

/// Port of C `ocerz_dyld_file_ident` (src/dyld.c:1211): the profile identity of the executable at `path`, or 0.
///
/// # Safety
///
/// `path` a C string.
pub unsafe fn dyld_file_ident(path: *const c_char) -> u64 {
    let mut abspath = [0 as c_char; libc::PATH_MAX as usize];
    // SAFETY: per the contract; realpath(3) writes at most PATH_MAX bytes.
    unsafe {
        let path = if libc::realpath(path, abspath.as_mut_ptr()).is_null() {
            path
        } else {
            abspath.as_ptr()
        };
        let mut flen = 0;
        let buf = read_file(path, &raw mut flen);
        let slice = if buf.is_null() {
            core::ptr::null()
        } else {
            select_slice(buf, flen)
        };
        let id = if !slice.is_null() && rd32(slice.add(12)) == MH_EXECUTE {
            profile_ident(slice, path)
        } else {
            0
        };
        free_file(buf.cast());
        id
    }
}

/// Port of C `ocerz_dyld_main_path` (src/dyld.c:1224).
///
/// # Safety
///
/// Set before guest threads run.
pub unsafe fn dyld_main_path() -> *const c_char {
    // SAFETY: the buffer is written while the program is loaded.
    let path = unsafe { &*G_MAIN_HOSTPATH.get() };
    if path[0] != 0 { path.as_ptr() } else { core::ptr::null() }
}

/// Port of C `ocerz_dyld_set_main_path` (src/dyld.c:1229).
///
/// # Safety
///
/// `path` a C string; before guest threads run.
pub unsafe fn dyld_set_main_path(path: *const c_char) {
    // SAFETY: per the contract.
    unsafe { cbuf_set(&mut *G_MAIN_HOSTPATH.get(), core::ffi::CStr::from_ptr(path).to_bytes()) };
}

/// Port of C `map_segments` (src/dyld.c:1232): maps an image read-write, copies its segments and records its entry
/// points and linkedit ranges.
///
/// # Safety
///
/// `img` a parsed image whose slice outlives it; on the loading thread.
pub(super) unsafe fn map_segments(img: *mut DynImage, is_main: i32) -> i32 {
    use crate::mem::{LOW_LIMIT, map_fixed, ocerz_map_anywhere};
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    // SAFETY: per the contract.
    unsafe {
        let img = &mut *img;
        let mh = img.slice;
        img.is_pie = i32::from(rd32(mh.add(24)) & MH_PIE != 0);
        let text =
            load_commands(mh).find(|&(cmd, lc)| cmd == LC_SEGMENT_64 && rd64(lc.add(40)) == 0 && rd64(lc.add(48)) != 0);
        let Some((_, text)) = text else { return EFORMAT };
        let text_vmaddr = rd64(text.add(24));

        let (mut vmlo, mut vmhi, mut pagezero) = (u64::MAX, 0, 0);
        for (cmd, lc) in load_commands(mh) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            let (vmaddr, vmsize, initprot) = (rd64(lc.add(24)), rd64(lc.add(32)), rd32(lc.add(56)));
            if vmaddr == 0 && initprot == 0 {
                pagezero = vmsize;
            } else {
                vmlo = vmlo.min(vmaddr);
                vmhi = vmhi.max(vmaddr + vmsize);
            }
        }
        if vmhi <= vmlo {
            return EFORMAT;
        }

        // A non-PIE executable below the low limit would need the low shadow, and native mode shares the address space
        // with a host whose heap and shared-cache pointers it hands the guest directly: an ordinary one, Objective-C
        // classes and all, crashed there.  So it is slid into the arena like a PIE, and scan_rebase fixes the absolute
        // pointers such an image carries no rebase information for.  Wine's loader keeps the low shadow: it gives
        // itself a page zero smaller than the default 4 GB to reserve the low addresses Windows programs expect, and
        // that layout is what the shadow exists for.  OCERZ_NOPIE_LOW=1 keeps any other where it asked to be too.
        // FEXCore has no low shadow at all - guest addresses are host addresses, and the host keeps everything below
        // 4 GB plus its own slide - so -fex slides such an image the same way.
        let native = crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32;
        let engine = (*crate::vm::ENGINE_RUN.get()).is_some();
        if is_main != 0
            && img.is_pie == 0
            && (native || engine)
            && vmlo < LOW_LIMIT
            && pagezero >= (1 << 32)
            && crate::mem::WINE_PROCESS.load(Relaxed) == 0
            && getenv(c"OCERZ_NOPIE_LOW").is_none()
        {
            img.scan_lo = vmlo;
            img.scan_hi = vmhi;
        }
        if is_main != 0 && img.is_pie == 0 && img.scan_hi == 0 {
            img.load_base = text_vmaddr;
            img.slide = 0;
            let rc = map_fixed_executable(img);
            if rc != OK {
                return rc;
            }
            crate::mem::mem_pin_host_low();
        } else if is_main != 0 {
            img.load_base = crate::mem::ARENA_LO.load(Relaxed) + crate::mem::GUEST_SLIDE.load(Relaxed);
            img.slide = img.load_base.wrapping_sub(text_vmaddr);
            if map_fixed(vmlo.wrapping_add(img.slide), vmhi - vmlo, rw) != OK {
                return ENOMEM;
            }
        } else {
            let region = ocerz_map_anywhere(vmhi - vmlo, rw);
            if region == 0 {
                return ENOMEM;
            }
            img.map_base = region;
            img.map_size = vmhi - vmlo;
            img.slide = region.wrapping_sub(vmlo);
            img.load_base = text_vmaddr.wrapping_add(img.slide);
        }
        if is_main != 0 {
            MAIN_MH.store(img.load_base, Relaxed);
        }
        dimg_record_extent(img);

        for (cmd, lc) in load_commands(mh) {
            let csize = rd32(lc.add(4));
            match cmd {
                LC_SEGMENT_64 => {
                    let vmaddr = rd64(lc.add(24));
                    let (fileoff, filesize) = (rd64(lc.add(40)), rd64(lc.add(48)));
                    if (img.seg_count as u64) < DYN_SEG_MAX {
                        img.seg_vmaddr[img.seg_count as usize] = vmaddr;
                        img.seg_count += 1;
                    }
                    if !(vmaddr == 0 && rd32(lc.add(56)) == 0) && filesize != 0 {
                        core::ptr::copy_nonoverlapping(
                            img.slice.add(fileoff as usize),
                            crate::mem::g2h(vmaddr.wrapping_add(img.slide)).cast(),
                            filesize as usize,
                        );
                    }
                }
                0x8000_0028 => img.main_entry = text_vmaddr.wrapping_add(rd64(lc.add(8))).wrapping_add(img.slide),
                LC_UNIXTHREAD if csize >= 152 && rd32(lc.add(8)) == 4 => {
                    img.thread_entry = rd64(lc.add(144)).wrapping_add(img.slide);
                }
                0x8000_0034 => {
                    img.cf_off = rd32(lc.add(8));
                    img.cf_size = rd32(lc.add(12));
                }
                0x22 | 0x8000_0022 => {
                    img.has_dyld_info = 1;
                    img.rebase_off = rd32(lc.add(8));
                    img.rebase_size = rd32(lc.add(12));
                    img.bind_off = rd32(lc.add(0x10));
                    img.bind_size = rd32(lc.add(0x14));
                    img.weak_bind_off = rd32(lc.add(0x18));
                    img.weak_bind_size = rd32(lc.add(0x1c));
                    img.lazy_bind_off = rd32(lc.add(0x20));
                    img.lazy_bind_size = rd32(lc.add(0x24));
                }
                0x0c | 0x8000_001f | 0x8000_0018 => {
                    img.links_dylib = 1;
                    let noff = rd32(lc.add(8));
                    if noff < csize {
                        let dp = core::ffi::CStr::from_ptr(lc.add(noff as usize).cast()).to_bytes();
                        let links = [
                            &b"/CoreFoundation.framework/"[..],
                            b"/Foundation.framework/",
                            b"/AppKit.framework/",
                        ];
                        if links.iter().any(|f| dp.windows(f.len()).any(|w| w == *f)) {
                            img.links_cf = 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    OK
}

/// Port of C `self_uleb` (src/dyld.c:1389).
///
/// # Safety
///
/// `*pp..end` readable.
pub(super) unsafe fn self_uleb(pp: *mut *const u8, end: *const u8) -> u64 {
    let mut r = 0u64;
    let mut sh = 0u32;
    // SAFETY: per the contract.
    unsafe {
        while *pp < end {
            let b = **pp;
            *pp = (*pp).add(1);
            r |= u64::from(b & 0x7f).checked_shl(sh).unwrap_or(0);
            if b & 0x80 == 0 {
                break;
            }
            sh += 7;
        }
    }
    r
}

/// Port of C `image_export_trie` (src/dyld.c:1403): the file offset of the export trie, 0 without one.
///
/// # Safety
///
/// `slice` a whole Mach-O; `size_out` writable.
pub(super) unsafe fn image_export_trie(slice: *const u8, size_out: *mut u32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        for (cmd, lc) in load_commands(slice) {
            if cmd == 0x8000_0033 {
                *size_out = rd32(lc.add(12));
                return rd32(lc.add(8)).into();
            }
            if cmd == 0x22 || cmd == 0x8000_0022 {
                *size_out = rd32(lc.add(0x2c));
                return rd32(lc.add(0x28)).into();
            }
        }
        *size_out = 0;
    }
    0
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/dyld.c:1447:5)` (dyld.c:1447).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SymIndexEnt {
    pub stroff: u32,
    pub value: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(SymIndexEnt, stroff) == 0);
    assert!(core::mem::offset_of!(SymIndexEnt, value) == 8);
    assert!(core::mem::size_of::<SymIndexEnt>() == 16);
    assert!(core::mem::align_of::<SymIndexEnt>() == 8);
};

impl Default for SymIndexEnt {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `SymIndex` (dyld.c:1443).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SymIndex {
    pub cap: u32,
    pub n: u32,
    pub strtab: *const c_char,
    pub ent: *mut SymIndexEnt,
}

const _: () = {
    assert!(core::mem::offset_of!(SymIndex, cap) == 0);
    assert!(core::mem::offset_of!(SymIndex, n) == 4);
    assert!(core::mem::offset_of!(SymIndex, strtab) == 8);
    assert!(core::mem::offset_of!(SymIndex, ent) == 16);
    assert!(core::mem::size_of::<SymIndex>() == 24);
    assert!(core::mem::align_of::<SymIndex>() == 8);
};

impl Default for SymIndex {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `symidx_hash` (src/dyld.c:1449).
///
/// # Safety
///
/// `s` a C string.
pub(super) unsafe fn symidx_hash(s: *const c_char) -> u32 {
    // SAFETY: per the contract.
    let bytes = unsafe { core::ffi::CStr::from_ptr(s) }.to_bytes();
    bytes
        .iter()
        .fold(2_166_136_261u32, |h, &b| (h ^ u32::from(b)).wrapping_mul(16_777_619))
}

/// Port of C `symidx_build` (src/dyld.c:1457).
///
/// Exports of an image that has no export trie.  A dylib built by an old enough toolchain, or linked without one,
/// carries its exports only in the classic symbol table that LC_SYMTAB points at, and says nothing in LC_DYLD_INFO or
/// LC_DYLD_EXPORTS_TRIE.  Resolving through the trie alone therefore finds nothing in it at all, and every import
/// naming it goes unresolved - twenty-one of the sixty dylibs Photoshop ships are of that kind, which is how its
/// OpenCV could not find a single Intel IPP entry point.
///
/// The table is read once per image and turned into an open-addressed index of the external symbols it defines, which
/// is what an export trie holds.  LC_DYSYMTAB names the run of them, so the scan touches those and not the image's
/// local symbols.  Only an image with no trie is indexed: where there is one it is the whole truth about what the
/// image exports, and a miss in it is a real miss rather than a reason to go looking somewhere slower.
///
/// # Safety
///
/// `slice` a whole Mach-O file that outlives the index.
pub(super) unsafe fn symidx_build(slice: *const u8, text_vmaddr: u64) -> *mut SymIndex {
    let none = core::ptr::null_mut();
    let (mut symoff, mut nsyms, mut stroff, mut strsize) = (0, 0u32, 0, 0);
    let (mut iextdef, mut nextdef, mut have_dysym) = (0u32, 0u32, false);
    // SAFETY: per the contract.
    unsafe {
        for (cmd, lc) in load_commands(slice) {
            if cmd == LC_SYMTAB {
                symoff = rd32(lc.add(8));
                nsyms = rd32(lc.add(12));
                stroff = rd32(lc.add(16));
                strsize = rd32(lc.add(20));
            } else if cmd == LC_DYSYMTAB {
                iextdef = rd32(lc.add(8 + 3 * 4));
                nextdef = rd32(lc.add(8 + 4 * 4));
                have_dysym = true;
            }
        }
        if symoff == 0 || nsyms == 0 || stroff == 0 || strsize == 0 {
            return none;
        }
        let (mut first, mut count) = (0, nsyms);
        if have_dysym && nextdef != 0 && u64::from(iextdef) + u64::from(nextdef) <= u64::from(nsyms) {
            first = iextdef;
            count = nextdef;
        }
        let ix = libc::calloc(1, size_of::<SymIndex>()).cast::<SymIndex>();
        if ix.is_null() {
            return none;
        }
        let mut cap = 64u32;
        while cap < count.wrapping_mul(2) {
            cap <<= 1;
        }
        (*ix).ent = libc::calloc(cap as usize, size_of::<SymIndexEnt>()).cast();
        if (*ix).ent.is_null() {
            libc::free(ix.cast());
            return none;
        }
        (*ix).cap = cap;
        (*ix).strtab = slice.add(stroff as usize).cast();
        for k in 0..count {
            let nl = slice.add(symoff as usize + (first + k) as usize * 16);
            let strx = rd32(nl);
            let kind = *nl.add(4);
            if strx == 0 || strx >= strsize || kind & N_EXT == 0 || kind & N_TYPE != N_SECT {
                continue;
            }
            let value = rd64(nl.add(8));
            if value == 0 {
                continue;
            }
            let mut h = symidx_hash((*ix).strtab.add(strx as usize)) & (cap - 1);
            while (*(*ix).ent.add(h as usize)).stroff != 0 {
                h = (h + 1) & (cap - 1);
            }
            *(*ix).ent.add(h as usize) = SymIndexEnt {
                stroff: strx,
                value: value.wrapping_sub(text_vmaddr),
            };
            (*ix).n += 1;
        }
        ix
    }
}

/// Port of C `symtab_export_resolve` (src/dyld.c:1511).
///
/// # Safety
///
/// `img` a mapped image, `sym` a C string, `found` null or writable.
pub(super) unsafe fn symtab_export_resolve(img: *mut DynImage, sym: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract; the index is built by the loading thread.
    unsafe {
        let img = &mut *img;
        if img.symidx.is_null() {
            let mut tsize = 0;
            if image_export_trie(img.slice, &raw mut tsize) != 0 && tsize != 0 {
                return 0;
            }
            let text = if img.seg_count > 0 { img.seg_vmaddr[0] } else { 0 };
            img.symidx = symidx_build(img.slice, text);
            if img.symidx.is_null() {
                return 0;
            }
            let name = if img.install_name[0] != 0 {
                &img.install_name[..]
            } else {
                &img.path[..]
            };
            ocerz_log!(
                "dynamic: {} has no export trie; indexed {} exports from its symbol table\n",
                String::from_utf8_lossy(cbuf(name)),
                (*img.symidx).n
            );
        }
        let ix = &*img.symidx;
        if ix.cap == 0 {
            return 0;
        }
        let mut h = symidx_hash(sym) & (ix.cap - 1);
        loop {
            let e = *ix.ent.add(h as usize);
            if e.stroff == 0 {
                return 0;
            }
            if libc::strcmp(ix.strtab.add(e.stroff as usize), sym) == 0 {
                if !found.is_null() {
                    *found = 1;
                }
                return img.load_base.wrapping_add(e.value);
            }
            h = (h + 1) & (ix.cap - 1);
        }
    }
}

/// Port of C `ocerz_dyld_trie_resolve` (src/dyld.c:1537): looks `sym` up in the image's export trie.  `found` says
/// whether it is exported; a re-export answers as not found.
///
/// # Safety
///
/// `slice` a whole Mach-O, `sym` a C string, `found` null or writable.
pub unsafe fn dyld_trie_resolve(slice: *const u8, load_base: u64, sym: *const c_char, found: *mut i32) -> u64 {
    let mut dummy = 0;
    let found = if found.is_null() { &raw mut dummy } else { found };
    // SAFETY: per the contract; reads stay within the trie as C's did.
    unsafe {
        *found = 0;
        let mut tsize = 0;
        let toff = image_export_trie(slice, &raw mut tsize);
        if toff == 0 || tsize == 0 {
            return 0;
        }
        let start = slice.add(toff as usize);
        let end = start.add(tsize as usize);
        let mut p = start;
        let mut s = core::ffi::CStr::from_ptr(sym).to_bytes();
        while p < end {
            let term = self_uleb(&raw mut p, end);
            if s.is_empty() && term != 0 {
                let mut tp = p;
                let flags = self_uleb(&raw mut tp, end);
                if flags & 0x08 != 0 {
                    return 0;
                }
                *found = 1;
                let value = self_uleb(&raw mut tp, end);
                return if flags & 0x03 == 0x02 {
                    value
                } else {
                    load_base.wrapping_add(value)
                };
            }
            p = p.wrapping_add(term as usize);
            if p >= end {
                return 0;
            }
            let children = *p;
            p = p.add(1);
            let mut next = None;
            for _ in 0..children {
                let edge = core::ffi::CStr::from_ptr(p.cast()).to_bytes();
                p = p.add(edge.len() + 1);
                let child_off = self_uleb(&raw mut p, end);
                if next.is_none() && s.starts_with(edge) {
                    s = &s[edge.len()..];
                    next = Some(start.wrapping_add(child_off as usize));
                }
            }
            match next {
                Some(n) => p = n,
                None => return 0,
            }
        }
    }
    0
}

/// C `TrieWalk` (dyld.c:1596).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TrieWalk {
    pub start: *const u8,
    pub end: *const u8,
    pub load_base: u64,
    pub visit: TrieVisit,
    pub ctx: *mut c_void,
    pub count: i32,
    pub stopped: i32,
    pub name: [c_char; 4096],
}

const _: () = {
    assert!(core::mem::offset_of!(TrieWalk, start) == 0);
    assert!(core::mem::offset_of!(TrieWalk, end) == 8);
    assert!(core::mem::offset_of!(TrieWalk, load_base) == 16);
    assert!(core::mem::offset_of!(TrieWalk, visit) == 24);
    assert!(core::mem::offset_of!(TrieWalk, ctx) == 32);
    assert!(core::mem::offset_of!(TrieWalk, count) == 40);
    assert!(core::mem::offset_of!(TrieWalk, stopped) == 44);
    assert!(core::mem::offset_of!(TrieWalk, name) == 48);
    assert!(core::mem::size_of::<TrieWalk>() == 4144);
    assert!(core::mem::align_of::<TrieWalk>() == 8);
};

impl Default for TrieWalk {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `trie_walk` (src/dyld.c:1597): visits every export under the node at `off`.
///
/// # Safety
///
/// `w` a walk over a readable trie.
pub(super) unsafe fn trie_walk(w: *mut TrieWalk, off: u64, len: usize, depth: i32) -> i32 {
    // SAFETY: per the contract; every read is checked against the end.
    unsafe {
        let end = (*w).end;
        if depth > 512 || off >= end.offset_from((*w).start) as u64 {
            return -1;
        }
        let mut p = (*w).start.add(off as usize);
        let term = self_uleb(&raw mut p, end);
        if p >= end || term >= end.offset_from(p) as u64 {
            return -1;
        }
        let after = p.add(term as usize);
        if term != 0 {
            let mut tp = p;
            let flags = self_uleb(&raw mut tp, after);
            let mut value = 0;
            if flags & 0x08 == 0 {
                let raw = self_uleb(&raw mut tp, after);
                value = if flags & 0x03 == 0x02 {
                    raw
                } else {
                    (*w).load_base.wrapping_add(raw)
                };
            }
            (*w).name[len] = 0;
            (*w).count += 1;
            if let Some(visit) = (*w).visit
                && visit((*w).ctx, (*w).name.as_ptr(), value, flags) != 0
            {
                (*w).stopped = 1;
                return 0;
            }
        }
        p = after;
        let children = *p;
        p = p.add(1);
        for _ in 0..children {
            if p >= end {
                return -1;
            }
            let left = end.offset_from(p) as usize;
            let elen = libc::strnlen(p.cast(), left);
            if elen == left || len + elen >= (*w).name.len() {
                return -1;
            }
            core::ptr::copy_nonoverlapping(p.cast::<c_char>(), (*w).name.as_mut_ptr().add(len), elen);
            p = p.add(elen + 1);
            let child = self_uleb(&raw mut p, end);
            if trie_walk(w, child, len + elen, depth + 1) < 0 {
                return -1;
            }
            if (*w).stopped != 0 {
                return 0;
            }
        }
    }
    0
}

/// Port of C `ocerz_dyld_trie_each` (src/dyld.c:1640): calls `visit` with each export; the number visited, or -1 for a
/// malformed trie.
///
/// # Safety
///
/// `slice` null or a whole Mach-O; `visit` callable with `ctx`.
pub unsafe fn dyld_trie_each(slice: *const u8, load_base: u64, visit: TrieVisit, ctx: *mut c_void) -> i32 {
    // SAFETY: per the contract; an all-zero TrieWalk is valid.
    unsafe {
        let mut tsize = 0;
        let toff = if slice.is_null() {
            0
        } else {
            image_export_trie(slice, &raw mut tsize)
        };
        if toff == 0 || tsize == 0 {
            return 0;
        }
        let w = libc::calloc(1, size_of::<TrieWalk>()).cast::<TrieWalk>();
        if w.is_null() {
            return -1;
        }
        (*w).start = slice.add(toff as usize);
        (*w).end = (*w).start.add(tsize as usize);
        (*w).load_base = load_base;
        (&raw mut (*w).visit).write(visit);
        (*w).ctx = ctx;
        let rc = trie_walk(w, 0, 0, 0);
        let n = (*w).count;
        libc::free(w.cast());
        if rc < 0 { -1 } else { n }
    }
}

/// Port of C `ocerz_image_self_resolve_ex` (src/dyld.c:1660): `sym` as the image itself exports it.
///
/// # Safety
///
/// `img` a mapped image, `sym` a C string, `found` null or writable.
pub(super) unsafe fn image_self_resolve_ex(img: *mut DynImage, sym: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let set_found = || {
            if !found.is_null() {
                *found = 1;
            }
        };
        if crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32
            && (*img).is_virtual != 0
            && cbuf(&(*img).install_name) == b"/usr/lib/libSystem.B.dylib"
            && is_unwind_symbol(cstr_bytes(sym))
        {
            let unwind = dimg_find_by_install_name(c"/usr/lib/libunwind.1.dylib".as_ptr());
            if !unwind.is_null() && (*unwind).is_virtual == 0 {
                let mut present = 0;
                let addr = dyld_trie_resolve((*unwind).slice, (*unwind).load_base, sym, &raw mut present);
                if present != 0 {
                    set_found();
                    return addr;
                }
            }
        }
        let mut f = 0;
        let v = dyld_trie_resolve((*img).slice, (*img).load_base, sym, &raw mut f);
        if f != 0 {
            set_found();
            return v;
        }
        symtab_export_resolve(img, sym, found)
    }
}

/// Port of C `ocerz_image_self_resolve` (src/dyld.c:1689).
///
/// # Safety
///
/// As [`image_self_resolve_ex`].
pub(super) unsafe fn image_self_resolve(img: *mut DynImage, sym: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe { image_self_resolve_ex(img, sym, core::ptr::null_mut()) }
}

/// Port of C `ocerz_dyld_guest_export` (src/dyld.c:1694): `sym` as the guest's own library `install_name` exports it.
///
/// # Safety
///
/// Both names C strings, `found` writable.
pub unsafe fn dyld_guest_export(install_name: *const c_char, sym: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        *found = 0;
        let d = dimg_find_by_install_name(install_name);
        if !d.is_null() && (*d).is_virtual == 0 {
            image_self_resolve_ex(d, sym, found)
        } else {
            0
        }
    }
}

/// Port of C `ocerz_dyld_generation` (src/dyld.c:1701).
pub fn dyld_generation() -> u32 {
    G_DIMGS_N.load(Relaxed) as u32
}

/// C `static const DynImage * g_ord_img` (src/dyld.c:1717).
pub(super) static G_ORD_IMG: core::sync::atomic::AtomicPtr<DynImage> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static const char ** g_ord_name` (src/dyld.c:1718).
pub(super) static G_ORD_NAME: core::sync::atomic::AtomicPtr<*const c_char> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ord_n` (src/dyld.c:1719).
pub(super) static G_ORD_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ord_cap` (src/dyld.c:1719).
pub(super) static G_ORD_CAP: AtomicI32 = AtomicI32::new(0);

/// Port of C `dimg_ordinal_name` (src/dyld.c:1712).
///
/// The dylib load commands' names of the image being bound, by ordinal, read once for all of its imports.
/// apply_fixups and apply_classic_fixups drop it, so an image that comes to occupy a freed one's DynImage reads its own.
///
/// # Safety
///
/// `img` a mapped image; on the loading thread.
pub(super) unsafe fn dimg_ordinal_name(img: *mut DynImage, ord: i32) -> *const c_char {
    if ord <= 0 {
        return core::ptr::null();
    }
    // SAFETY: per the contract; the name table is the loading thread's.
    unsafe {
        if G_ORD_IMG.load(Relaxed) != img {
            G_ORD_IMG.store(core::ptr::null_mut(), Relaxed);
            G_ORD_N.store(0, Relaxed);
            for (cmd, lc) in load_commands((*img).slice) {
                if matches!(cmd, 0x0c | 0x8000_0018 | 0x8000_001f | 0x8000_0023) {
                    let n = G_ORD_N.load(Relaxed);
                    let mut cap = G_ORD_CAP.load(Relaxed);
                    if n == cap {
                        cap = if cap != 0 { cap * 2 } else { 64 };
                        let grown = libc::realloc(
                            G_ORD_NAME.load(Relaxed).cast(),
                            cap as usize * size_of::<*const c_char>(),
                        )
                        .cast::<*const c_char>();
                        if grown.is_null() {
                            return core::ptr::null();
                        }
                        G_ORD_NAME.store(grown, Relaxed);
                        G_ORD_CAP.store(cap, Relaxed);
                    }
                    *G_ORD_NAME.load(Relaxed).add(n as usize) = lc.add(rd32(lc.add(8)) as usize).cast();
                    G_ORD_N.store(n + 1, Relaxed);
                }
            }
            G_ORD_IMG.store(img, Relaxed);
        }
        if ord <= G_ORD_N.load(Relaxed) {
            *G_ORD_NAME.load(Relaxed).add(ord as usize - 1)
        } else {
            core::ptr::null()
        }
    }
}

/// Port of C `disk_flat_resolve_ex` (src/dyld.c:1746): `name` in the first disk image that exports it.
///
/// # Safety
///
/// `name` a C string, `found` writable.
pub(super) unsafe fn disk_flat_resolve_ex(name: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        for d in dimg_ptrs() {
            if (*d).local != 0 {
                continue;
            }
            let mut f = 0;
            let v = image_self_resolve_ex(d, name, &raw mut f);
            if f != 0 {
                *found = 1;
                return v;
            }
        }
    }
    0
}

/// Port of C `dimg_is_guest_system` (src/dyld.c:1766).
///
/// An image from a guest root (runtime/guest: the x86 libc++, libc++abi, libunwind and Swift, and runtime/guest-gnu:
/// libstdc++, which stand in for the system's).  The real ones live in the shared cache, whose weak references dyld
/// answers from the cache and the main executable's overrides only, never from another dylib: Unity 2019's UnityPlayer
/// exports its own operator new, and libc++ bound to it allocated strings that a game's libsteam_api then freed with
/// free().
///
/// # Safety
///
/// `d` null or a live image.
pub(super) unsafe fn dimg_is_guest_system(d: *const DynImage) -> i32 {
    if d.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    let (cache_image, path) = unsafe { ((*d).cache_image, cbuf(&(*d).path)) };
    if cache_image != 0 {
        return 1;
    }
    for (env, dir) in [
        (c"OCERZ_GUEST_ROOT", &b"/runtime/guest/"[..]),
        (c"OCERZ_GUEST_GNU_ROOT", b"/runtime/guest-gnu/"),
    ] {
        let root = getenv(env).map_or(&b""[..], |r| r.to_bytes());
        let inside = if root.is_empty() {
            path.windows(dir.len()).any(|w| w == dir)
        } else {
            path.starts_with(root) && path.get(root.len()) == Some(&b'/')
        };
        if inside {
            return 1;
        }
    }
    0
}

/// Port of C `disk_flat_resolve` (src/dyld.c:1780).
///
/// # Safety
///
/// `name` a C string.
pub(super) unsafe fn disk_flat_resolve(name: *const c_char) -> u64 {
    let mut f = 0;
    // SAFETY: per the contract.
    unsafe { disk_flat_resolve_ex(name, &raw mut f) }
}

/// Port of C `virt_flat_resolve_ex` (src/dyld.c:1791): `name` in the first virtual library that exports it, `want`
/// excluded.
///
/// # Safety
///
/// `name` a C string, `want` null or a C string, `found` writable, `hit` null or writable.
pub(super) unsafe fn virt_flat_resolve_ex(
    name: *const c_char,
    want: *const c_char,
    found: *mut i32,
    hit: *mut *const c_char,
) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        for d in dimg_ptrs() {
            if (*d).is_virtual == 0 || (!want.is_null() && cbuf(&(*d).install_name) == cstr_bytes(want)) {
                continue;
            }
            let mut f = 0;
            let v = image_self_resolve_ex(d, name, &raw mut f);
            if f != 0 {
                *found = 1;
                if !hit.is_null() {
                    *hit = (*d).install_name.as_ptr();
                }
                return v;
            }
        }
    }
    0
}

/// Port of C `virt_ondemand_resolve_ex` (src/dyld.c:1810): loads the virtual library the API database says exports
/// `name`, and resolves it there.
///
/// # Safety
///
/// As [`load_disk_dylib`]; `name` a C string, `found` writable, `hit` null or writable.
pub(super) unsafe fn virt_ondemand_resolve_ex(
    cache: *mut Cache,
    img: *mut DynImage,
    name: *const c_char,
    found: *mut i32,
    hit: *mut *const c_char,
) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let mut n = 0;
        let names = crate::apidb::apidb_install_names(&raw mut n);
        for i in 0..n.max(0) as usize {
            let install = *names.add(i);
            if !dimg_find_by_install_name(install).is_null() {
                continue;
            }
            let lib = crate::apidb::apidb_library(install);
            if lib.is_null() || crate::apidb::apidb_find(lib, name).is_null() {
                continue;
            }
            let dep = load_disk_dylib(cache, install, img, core::ptr::null());
            if dep.is_null() {
                continue;
            }
            let mut f = 0;
            let v = image_self_resolve_ex(dep, name, &raw mut f);
            if f != 0 {
                *found = 1;
                if !hit.is_null() {
                    *hit = (*dep).install_name.as_ptr();
                }
                return v;
            }
        }
    }
    0
}

/// C `NATIVE_MISS_MAX` (src/dyld.c:1846).
pub(super) const NATIVE_MISS_MAX: u64 = 256u64;

/// C `native_miss` (dyld.c:1847).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NativeMiss {
    pub lib: [c_char; 256],
    pub sym: [c_char; 256],
    pub from: [c_char; 256],
}

const _: () = {
    assert!(core::mem::offset_of!(NativeMiss, lib) == 0);
    assert!(core::mem::offset_of!(NativeMiss, sym) == 256);
    assert!(core::mem::offset_of!(NativeMiss, from) == 512);
    assert!(core::mem::size_of::<NativeMiss>() == 768);
    assert!(core::mem::align_of::<NativeMiss>() == 1);
};

impl Default for NativeMiss {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct native_miss[256] g_native_miss` (src/dyld.c:1848).
pub(super) static G_NATIVE_MISS: crate::util::RacyCell<[NativeMiss; 256]> =
    // SAFETY: all-zero bytes are a valid `[NativeMiss; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_native_miss_n` (src/dyld.c:1849).
pub(super) static G_NATIVE_MISS_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_native_miss_dropped` (src/dyld.c:1850).
pub(super) static G_NATIVE_MISS_DROPPED: AtomicI32 = AtomicI32::new(0);

/// Port of C `native_miss_add` (src/dyld.c:1845): records an import no library provides, for the report.
///
/// # Safety
///
/// `lib` and `from` null or C strings, `sym` a C string; on the loading thread.
pub(super) unsafe fn native_miss_add(lib: *const c_char, sym: *const c_char, from: *const c_char) {
    // SAFETY: per the contract; the table is the loading thread's.
    unsafe {
        let lib = match cstr_bytes(lib) {
            b"" => &b"(flat)"[..],
            l => l,
        };
        let sym = cstr_bytes(sym);
        let table = &mut *G_NATIVE_MISS.get();
        let n = G_NATIVE_MISS_N.load(Relaxed) as usize;
        if table[..n].iter().any(|m| cbuf(&m.sym) == sym && cbuf(&m.lib) == lib) {
            return;
        }
        if n as u64 >= NATIVE_MISS_MAX {
            G_NATIVE_MISS_DROPPED.fetch_add(1, Relaxed);
            return;
        }
        cbuf_set(&mut table[n].lib, lib);
        cbuf_set(&mut table[n].sym, sym);
        cbuf_set(&mut table[n].from, cstr_bytes(from));
        G_NATIVE_MISS_N.store(n as i32 + 1, Relaxed);
    }
}

/// Port of C `native_guest_runtime_for` (src/dyld.c:1869).
///
/// An import whose crossing is guest code of runtime/guest's: libSystem's unwinder calls belong to libunwind, and
/// libobjc's exception calls are made of libc++abi's (objcbridge.rs).  The library is loaded while the import binds, so
/// it is mapped, bound and initialized with the image that needs it.
///
/// # Safety
///
/// As [`load_disk_dylib`]; `img` and `dep` live, `name` a C string.
pub(super) unsafe fn native_guest_runtime_for(
    cache: *mut Cache,
    img: *mut DynImage,
    dep: *const DynImage,
    name: *const c_char,
) {
    const OBJC_EH: [&[u8]; 6] = [
        b"_objc_exception_throw",
        b"_objc_exception_rethrow",
        b"_objc_begin_catch",
        b"_objc_end_catch",
        b"_objc_terminate",
        b"___objc_personality_v0",
    ];
    // SAFETY: per the contract.
    unsafe {
        if crate::globals::MODE.load(Relaxed) != crate::mode::MODE_NATIVE as i32 || (*dep).is_virtual == 0 {
            return;
        }
        let install = cbuf(&(*dep).install_name);
        let sym = cstr_bytes(name);
        let want = if install == b"/usr/lib/libSystem.B.dylib" && is_unwind_symbol(sym) {
            c"/usr/lib/libunwind.1.dylib"
        } else if install == b"/usr/lib/libobjc.A.dylib" && OBJC_EH.contains(&sym) {
            c"/usr/lib/libc++abi.dylib"
        } else {
            return;
        };
        let mut path = [0 as c_char; 1024];
        if !dimg_find_by_install_name(want.as_ptr()).is_null()
            || native_guest_path(want.as_ptr(), path.as_mut_ptr(), path.len()) == 0
        {
            return;
        }
        if load_disk_dylib(cache, want.as_ptr(), img, core::ptr::null()).is_null() {
            ocerz_log!(
                "dynamic: {} wanted {} for {} and it did not load\n",
                String::from_utf8_lossy(cbuf(&(*img).path)),
                want.to_string_lossy(),
                String::from_utf8_lossy(sym)
            );
        }
    }
}

/// Port of C `native_foundation_overlay_resolve` (src/dyld.c:1896): with OCERZ_SWIFT_FOUNDATION_OVERLAY, binds Swift
/// imports of Foundation in libswiftFoundation.
///
/// # Safety
///
/// As [`native_guest_runtime_for`]; `found` writable.
pub(super) unsafe fn native_foundation_overlay_resolve(
    cache: *mut Cache,
    img: *mut DynImage,
    dep: *const DynImage,
    name: *const c_char,
    found: *mut i32,
) -> u64 {
    const FOUNDATION: &str = "/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation";
    const OVERLAY: &core::ffi::CStr = c"/usr/lib/swift/libswiftFoundation.dylib";
    // SAFETY: per the contract.
    unsafe {
        if crate::globals::MODE.load(Relaxed) != crate::mode::MODE_NATIVE as i32
            || (*dep).is_virtual == 0
            || cbuf(&(*dep).install_name) != FOUNDATION.as_bytes()
            || !cstr_bytes(name).starts_with(b"_$s")
        {
            return 0;
        }
        if !cached!(bool, env_set!(c"OCERZ_SWIFT_FOUNDATION_OVERLAY")) {
            return 0;
        }
        *found = 0;
        let mut d = dimg_find_by_install_name(OVERLAY.as_ptr());
        if d.is_null() {
            let mut path = [0 as c_char; 1024];
            if native_guest_path(OVERLAY.as_ptr(), path.as_mut_ptr(), path.len()) == 0 {
                return 0;
            }
            d = load_disk_dylib(cache, OVERLAY.as_ptr(), img, core::ptr::null());
            if d.is_null() {
                ocerz_log!(
                    "dynamic: {} wanted {} for {} and it did not load\n",
                    String::from_utf8_lossy(cbuf(&(*img).path)),
                    OVERLAY.to_string_lossy(),
                    String::from_utf8_lossy(cstr_bytes(name))
                );
                return 0;
            }
        }
        if (*d).is_virtual != 0 {
            return 0;
        }
        let value = image_self_resolve_ex(d, name, found);
        if *found != 0 {
            ocerz_log!(
                "dynamic: {} in {} bound in {} instead\n",
                String::from_utf8_lossy(cstr_bytes(name)),
                FOUNDATION,
                OVERLAY.to_string_lossy()
            );
        }
        value
    }
}

/// Port of C `stub_missing_enabled` (src/dyld.c:1940).
///
/// OCERZ_STUB_MISSING=1 binds an import that no virtual library exports to a placeholder instead of refusing the load,
/// which in native mode fails the whole image, or a dlopen of a game's own bundle, on the first one.  A game usually
/// reaches few of the symbols it imports.  A class becomes an empty Objective-C class that answers every message with
/// nil, a constant (k... or NS...Name, ...Key, ...Notification) a CFString of its own name, anything else a function
/// returning 0, or -1 for OpenCL's status-returning calls.  Each is logged once, at bind time.  Names decide the kind,
/// and a function that returns 0 can hide that it ran, so a stub the log shows a game calling wants a real bridge.
pub(super) fn stub_missing_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_STUB_MISSING").is_some()))
}

/// Port of C `missing_nil_imp` (src/dyld.c:1948): the method of a stubbed class, which answers nil.
///
/// # Safety
///
/// None; an Objective-C method implementation.
pub(super) unsafe extern "C" fn missing_nil_imp(_self: *mut c_void, _sel: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

/// Port of C `missing_resolve_instance` (src/dyld.c:1954): +resolveInstanceMethod: of a stubbed class.
///
/// # Safety
///
/// Called by the Objective-C runtime.
pub(super) unsafe extern "C" fn missing_resolve_instance(cls: *mut c_void, _sel: *mut c_void, want: *mut c_void) -> i8 {
    // SAFETY: the runtime passes a class and a selector.
    unsafe { add_nil_method(cls, want) };
    1
}

/// Port of C `missing_resolve_class` (src/dyld.c:1961): +resolveClassMethod: of a stubbed class.
///
/// # Safety
///
/// As [`missing_resolve_instance`].
pub(super) unsafe extern "C" fn missing_resolve_class(cls: *mut c_void, _sel: *mut c_void, want: *mut c_void) -> i8 {
    // SAFETY: the runtime passes a class and a selector.
    unsafe { add_nil_method(host_fn::<GetClass>(c"object_getClass")(cls), want) };
    1
}

/// Port of C `missing_null_class` (src/dyld.c:1969): the placeholder class (or metaclass) for a missing `cname`.
///
/// # Safety
///
/// `cname` a C string; the Objective-C runtime loaded.
pub(super) unsafe fn missing_null_class(cname: *const c_char, meta: i32) -> u64 {
    type ByName = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type Alloc = unsafe extern "C" fn(*mut c_void, *const c_char, usize) -> *mut c_void;
    type Register = unsafe extern "C" fn(*mut c_void);
    type Sel = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    // SAFETY: the runtime's functions with their declared types.
    unsafe {
        let get: ByName = host_fn(c"objc_getClass");
        let meta_of: GetClass = host_fn(c"object_getClass");
        let mut name = b"OcerzMissing_".to_vec();
        name.extend_from_slice(cstr_bytes(cname));
        name.truncate(299);
        name.push(0);
        let mut cls = get(name.as_ptr().cast());
        if cls.is_null() {
            let alloc: Alloc = host_fn(c"objc_allocateClassPair");
            let reg: Register = host_fn(c"objc_registerClassPair");
            let sel: Sel = host_fn(c"sel_registerName");
            let add: AddMethod = host_fn(c"class_addMethod");
            cls = alloc(get(c"NSObject".as_ptr()), name.as_ptr().cast(), 0);
            let m = meta_of(cls);
            let instance: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i8 = missing_resolve_instance;
            let class: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i8 = missing_resolve_class;
            add(
                m,
                sel(c"resolveInstanceMethod:".as_ptr()),
                instance as usize as *mut c_void,
                c"c@::".as_ptr(),
            );
            add(
                m,
                sel(c"resolveClassMethod:".as_ptr()),
                class as usize as *mut c_void,
                c"c@::".as_ptr(),
            );
            reg(cls);
        }
        (if meta != 0 { meta_of(cls) } else { cls }) as u64
    }
}

/// Port of C `removed_system_library` (src/dyld.c:2006).
///
/// A library Apple shipped for Intel Macs that no macOS on Apple silicon has at all: under /System/Library or
/// /usr/lib, on no disk, in neither the host's shared cache nor a guest root, and in no database.  QTKit,
/// VideoDecodeAcceleration and the 0.9.x libcrypto are.  Rosetta's x86_64 cache still holds them, so an Intel program
/// links them freely, and in native mode no image for one can exist: refusing a program, or a dlopen of its plug-in,
/// over it keeps all of it from running.  Its imports are stubbed instead, by default, the way OCERZ_STUB_MISSING=1
/// stubs any (native_missing_stub), each named as it binds.  VLC 2.2's interface links QTKit for its capture panel
/// alone.  OCERZ_NO_STUB_REMOVED=1 refuses them again.
///
/// # Safety
///
/// `path` null or a C string.
pub(super) unsafe fn removed_system_library(path: *const c_char) -> i32 {
    let off = cached!(bool, getenv(c"OCERZ_NO_STUB_REMOVED").is_some());
    if off || crate::globals::MODE.load(Relaxed) != crate::mode::MODE_NATIVE as i32 || path.is_null() {
        return 0;
    }
    // SAFETY: per the contract; stat(2) writes a local.
    unsafe {
        let p = cstr_bytes(path);
        if !p.starts_with(b"/System/Library/") && !p.starts_with(b"/usr/lib/") {
            return 0;
        }
        let mut st: libc::stat = core::mem::zeroed();
        let mut guest = [0 as c_char; libc::PATH_MAX as usize];
        i32::from(
            libc::stat(path, &raw mut st) != 0
                && host_cache_real_path(path).is_null()
                && native_guest_path(path, guest.as_mut_ptr(), guest.len()) == 0
                && crate::vdylib::vdylib_have(path) == 0,
        )
    }
}

/// Port of C `native_missing_stub` (src/dyld.c:2018): the placeholder bound for a missing import `name` of `lib`.
///
/// # Safety
///
/// `name` and `lib` C strings; on the loading thread.
pub(super) unsafe fn native_missing_stub(name: *const c_char, lib: *const c_char) -> u64 {
    static RET0: AtomicU64 = AtomicU64::new(0);
    // SAFETY: per the contract.
    unsafe {
        let n = cstr_bytes(name);
        let at = |i: usize| n.get(i).copied().unwrap_or(0);
        let contains = |s: &[u8]| n.windows(s.len()).any(|w| w == s);
        let (v, kind) = if n.starts_with(b"_OBJC_CLASS_$_") || n.starts_with(b"_OBJC_METACLASS_$_") {
            let meta = at(6) == b'M';
            (
                missing_null_class(name.add(if meta { 18 } else { 14 }), i32::from(meta)),
                "class",
            )
        } else if (at(1) == b'k' && at(2).is_ascii_uppercase())
            || (n.starts_with(b"_NS") && (contains(b"Name") || contains(b"Key") || contains(b"Notification")))
        {
            type CfStr = unsafe extern "C" fn(*const c_void, *const c_char, u32) -> *const c_void;
            let cfstr: CfStr = host_fn(c"CFStringCreateWithCString");
            let slot = libc::malloc(size_of::<*const c_void>()).cast::<*const c_void>();
            *slot = cfstr(core::ptr::null(), name.add(1), 0x0800_0100);
            (slot as u64, "constant")
        } else {
            // Two shared stubs: `xor eax, eax; ret`, and `mov eax, -1; ret` for OpenCL's cl_int-returning calls (-1 is
            // CL_DEVICE_NOT_FOUND: no platform, so a game skips its compute path; 0 would say "succeeded" and leave
            // every output uninitialized).  The handle-returning clCreate* keep 0, a NULL handle.
            let cl_status = n.starts_with(b"_cl") && at(3).is_ascii_uppercase() && !n.starts_with(b"_clCreate");
            let mut page = RET0.load(Relaxed);
            if page == 0 {
                page = crate::mem::ocerz_map_anywhere(0x1000, libc::PROT_READ | libc::PROT_WRITE);
                if page != 0 {
                    let p = crate::mem::g2h(page).cast::<u8>();
                    core::ptr::copy_nonoverlapping([0x31u8, 0xc0, 0xc3].as_ptr(), p, 3); // xor eax, eax; ret
                    core::ptr::copy_nonoverlapping([0xb8u8, 0xff, 0xff, 0xff, 0xff, 0xc3].as_ptr(), p.add(16), 6); // mov eax, -1; ret
                    RET0.store(page, Relaxed);
                }
            }
            let v = if cl_status && page != 0 { page + 16 } else { page };
            (v, "function")
        };
        diag!(
            "ocerz: native: stubbed {kind} {} (missing in {})
",
            String::from_utf8_lossy(n),
            if lib.is_null() {
                "(flat)".into()
            } else {
                String::from_utf8_lossy(cstr_bytes(lib))
            }
        );
        v
    }
}

/// Port of C `native_ivar_offset` (src/dyld.c:2075).
///
/// An `_OBJC_IVAR_$_<class>.<ivar>` import is the offset a guest subclass reads a superclass's field at, which the
/// databases omit (tools/sdkgen, objc-ivar).  In native mode the object is the native class's, so the offset is the
/// native runtime's, ivar_getOffset, in a cell of its own: x86_64 reads the variable as 64 bits where arm64 declares it
/// 32, so the host's own symbol would give the guest the next variable's bits as well.  VLC's interface reads
/// NSWindow's _styleMask this way.  An ivar the native class does not have stays a miss.
///
/// # Safety
///
/// `name` a C string, `found` writable.
pub(super) unsafe fn native_ivar_offset(name: *const c_char, found: *mut i32) -> u64 {
    const PREFIX: &[u8] = b"_OBJC_IVAR_$_";
    type ByName = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type Ivar = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
    type Offset = unsafe extern "C" fn(*mut c_void) -> isize;
    // SAFETY: per the contract; the runtime's functions with their declared types.
    unsafe {
        let n = cstr_bytes(name);
        let Some(rest) = n.strip_prefix(PREFIX) else { return 0 };
        let Some(dot) = rest.iter().position(|&c| c == b'.') else {
            return 0;
        };
        if crate::globals::MODE.load(Relaxed) != crate::mode::MODE_NATIVE as i32
            || getenv(c"OCERZ_NO_NATIVE_IVAR").is_some()
            || dot == 0
            || dot >= 256
        {
            return 0;
        }
        let mut cname = [0 as c_char; 256];
        cbuf_set(&mut cname, &rest[..dot]);
        let get: Option<ByName> = host_fn(c"objc_getClass");
        let ivar: Option<Ivar> = host_fn(c"class_getInstanceVariable");
        let offset: Option<Offset> = host_fn(c"ivar_getOffset");
        let cls = get.map_or(core::ptr::null_mut(), |f| f(cname.as_ptr()));
        let iv = match ivar {
            Some(f) if !cls.is_null() => f(cls, name.add(PREFIX.len() + dot + 1)),
            _ => core::ptr::null_mut(),
        };
        let Some(offset) = offset else { return 0 };
        if iv.is_null() {
            return 0;
        }
        let cell = libc::malloc(size_of::<u64>()).cast::<u64>();
        if cell.is_null() {
            return 0;
        }
        *cell = offset(iv) as u64;
        *found = 1;
        ocerz_log!("dynamic: {} is native offset {}\n", String::from_utf8_lossy(n), *cell);
        crate::mem::h2g(cell.cast())
    }
}

/// Port of C `flat_walk_first` (src/dyld.c:2117).
///
/// A flat lookup the way dyld makes one: the images the guest has loaded, the first that exports the name.
/// ocerz_cache_resolve_ex asks every image of the shared cache instead, about 2,000 export tries for a name it does not
/// find, and a flat lookup made that walk before it looked at the loaded disk images: perl -MPOSIX's POSIX.bundle and
/// Fcntl.bundle import a hundred Perl_* names flat, every one of them from libperl, a disk image, and the walks were
/// 23 ms of a 70 ms launch.  So the cache images the guest has loaded are asked first, in load order
/// (ocerz_dyldapi_loaded_images), then the disk images, and only a name none of them exports goes to the walk, as
/// before.  OCERZ_NO_FLAT_LOADED=1 walks the cache first again.
pub(super) fn flat_walk_first() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_FLAT_LOADED").is_some()))
}

/// Port of C `cache_flat_loaded_ex` (src/dyld.c:2125).
///
/// # Safety
///
/// `cache` null or valid, `name` a C string, `found` writable.
pub(super) unsafe fn cache_flat_loaded_ex(cache: *mut Cache, name: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        *found = 0;
        let mut mh = core::ptr::null();
        let n = if flat_walk_first() != 0 || cache.is_null() {
            0
        } else {
            crate::dyldapi::dyldapi_loaded_images(&raw mut mh)
        };
        for i in 0..n.max(0) as usize {
            let at = *mh.add(i);
            let v = if at != 0 {
                crate::cache::cache_resolve_in_mh(cache, at, name, found)
            } else {
                0
            };
            if *found != 0 {
                return v;
            }
        }
    }
    0
}

/// C `int ocerz_native_check`.
pub static NATIVE_CHECK: AtomicI32 = AtomicI32::new(0);

/// C `static int g_check_lazy` (src/dyld.c:2153).
pub(super) static G_CHECK_LAZY: AtomicI32 = AtomicI32::new(0);

/// C `NativeCheck` (dyld.c:2155).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NativeCheck {
    pub lib: *mut c_char,
    pub sym: *mut c_char,
    pub from: *mut c_char,
    pub kind: *const c_char,
    pub reason: *const c_char,
    pub refs: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(NativeCheck, lib) == 0);
    assert!(core::mem::offset_of!(NativeCheck, sym) == 8);
    assert!(core::mem::offset_of!(NativeCheck, from) == 16);
    assert!(core::mem::offset_of!(NativeCheck, kind) == 24);
    assert!(core::mem::offset_of!(NativeCheck, reason) == 32);
    assert!(core::mem::offset_of!(NativeCheck, refs) == 40);
    assert!(core::mem::size_of::<NativeCheck>() == 48);
    assert!(core::mem::align_of::<NativeCheck>() == 8);
};

impl Default for NativeCheck {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NativeCheck * g_check` (src/dyld.c:2160).
pub(super) static G_CHECK: core::sync::atomic::AtomicPtr<NativeCheck> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_check_n` (src/dyld.c:2161).
pub(super) static G_CHECK_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_check_cap` (src/dyld.c:2161).
pub(super) static G_CHECK_CAP: AtomicI32 = AtomicI32::new(0);

/// Port of C `native_check_kind` (src/dyld.c:2169).
///
/// # Safety
///
/// `e` a database record.
pub(super) unsafe fn native_check_kind(e: *const ApiEntry) -> *const c_char {
    use crate::apidb::ApiKind;
    // SAFETY: per the contract.
    let kind = match unsafe { (*e).kind } {
        ApiKind::Fn | ApiKind::Data => c"bridged",
        ApiKind::Var | ApiKind::Special => c"ocerz",
        ApiKind::Stub => c"stub",
        #[allow(unreachable_patterns)]
        _ => c"ocerz",
    };
    kind.as_ptr()
}

/// Port of C `native_check_note` (src/dyld.c:2181): records how -check saw an import answered.
///
/// -check (cli.rs) asks whether a program can run in native mode without running it: the program and every library it
/// loads at launch are loaded and bound as for a run, each import is noted here with how it was answered, and the run
/// stops after the main image's fixups ([`native_check_report`]) with nothing of the program's executed.  An import
/// crosses to the Mac's framework (a fn or data record), is answered by ocerz itself (special and var records,
/// Objective-C ivar offsets), binds in the program's own code or a guest library, binds to a stub that stops the
/// program with a named message if it is ever called, binds to a placeholder (OCERZ_STUB_MISSING, or a library macOS
/// removed), or is missing, which makes native mode refuse to start the program.  A weak import nothing exports is left
/// NULL as on a Mac without it, and a lazy flat-namespace import nothing loaded at launch defines binds when it is
/// first called (flat_flush).  The record kind comes from the API database of the library the import names when that
/// library is a virtual one, and otherwise from the image the bound address lies in.  Imports are kept once per library
/// and name, with a count of the images that asked for them.  What the check cannot see: libraries the program dlopens
/// later, and the Objective-C messages it sends, which cross by selector at run time.
///
/// # Safety
///
/// `img` live, `name` a C string, `tgt` null or a C string; on the loading thread.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn native_check_note(
    img: *const DynImage,
    name: *const c_char,
    tgt: *const c_char,
    libord: i32,
    weak: i32,
    found: i32,
    placeholder: i32,
    value: u64,
) {
    // SAFETY: per the contract; the table is the loading thread's.
    unsafe {
        let target = cstr_bytes(tgt);
        let lib: *const c_char = if libord == -1 {
            c"(main executable)".as_ptr()
        } else if !target.is_empty() {
            tgt
        } else {
            c"(flat)".as_ptr()
        };
        let mut kind = c"ocerz".as_ptr();
        let mut reason = c"".as_ptr();
        if found == 0 {
            kind = if G_CHECK_LAZY.load(Relaxed) != 0 {
                c"lazy".as_ptr()
            } else if weak != 0 {
                c"absent-weak".as_ptr()
            } else {
                c"missing".as_ptr()
            };
            // A library native mode has nothing for at all, rather than one missing a name: Swift's runtime and
            // overlays, SwiftUI and Combine, which no API database can describe, and libraries macOS dropped.
            if !target.is_empty()
                && crate::vdylib::vdylib_have(tgt) == 0
                && dimg_find_by_install_name(tgt).is_null()
                && dimg_find_by_path(tgt).is_null()
            {
                reason = c"no-library".as_ptr();
            }
        } else if placeholder != 0 {
            kind = c"placeholder".as_ptr();
        } else if cstr_bytes(name) == b"dyld_stub_binder" {
            // bridge.c's special, reached only by a lazy flat import nothing defined at launch
            kind = c"ocerz".as_ptr();
        } else {
            // Where the import bound decides first: libSystem's unwinder names bind in the guest's libunwind
            // (ocerz_image_self_resolve_ex) though libSystem's database stubs them.  A specials' trampoline page and a
            // data export's native address lie in no image, and the library the import names says what they are.
            let main: *const DynImage = if G_MAIN_DIMG_VALID.load(Relaxed) != 0 {
                G_MAIN_DIMG.get()
            } else {
                G_MAIN_LOADING.load(Relaxed)
            };
            let covers = |d: *const DynImage| ndl_covers((*d).load_base, value, 1, core::ptr::null_mut()) != 0;
            let inside = if !main.is_null() && covers(main) {
                main
            } else {
                dimg_ptrs()
                    .map(<*mut DynImage>::cast_const)
                    .find(|&d| covers(d))
                    .unwrap_or(core::ptr::null())
            };
            let apilib = if !inside.is_null() {
                if (*inside).is_virtual != 0 {
                    (*inside).install_name.as_ptr()
                } else {
                    core::ptr::null()
                }
            } else if !tgt.is_null() && crate::vdylib::vdylib_have(tgt) != 0 {
                tgt
            } else {
                core::ptr::null()
            };
            let api = if apilib.is_null() {
                core::ptr::null()
            } else {
                crate::apidb::apidb_library(apilib)
            };
            let e = if api.is_null() {
                core::ptr::null()
            } else {
                crate::apidb::apidb_find(api, name)
            };
            if !e.is_null() {
                kind = native_check_kind(e);
                if (*e).kind == crate::apidb::ApiKind::Stub && !(*e).reason.is_null() {
                    reason = (*e).reason;
                }
            } else if !inside.is_null() {
                kind = c"guest".as_ptr();
            }
        }
        let n = G_CHECK_N.load(Relaxed) as usize;
        let table = G_CHECK.load(Relaxed);
        for i in 0..n {
            let c = &mut *table.add(i);
            if libc::strcmp(c.sym, name) == 0 && libc::strcmp(c.lib, lib) == 0 {
                c.refs += 1;
                return;
            }
        }
        if n as i32 == G_CHECK_CAP.load(Relaxed) {
            let cap = if n != 0 { n * 2 } else { 1024 };
            let grown =
                libc::realloc(G_CHECK.load(Relaxed).cast(), cap * size_of::<NativeCheck>()).cast::<NativeCheck>();
            if grown.is_null() {
                return;
            }
            G_CHECK.store(grown, Relaxed);
            G_CHECK_CAP.store(cap as i32, Relaxed);
        }
        G_CHECK.load(Relaxed).add(n).write(NativeCheck {
            lib: libc::strdup(lib),
            sym: libc::strdup(name),
            from: libc::strdup((*img).path.as_ptr()),
            kind,
            reason,
            refs: 1,
        });
        G_CHECK_N.store(n as i32 + 1, Relaxed);
    }
}

/// Port of C `native_check_order` (src/dyld.c:2241): by kind, library and name.
///
/// # Safety
///
/// Both point to a `NativeCheck`.
pub(super) unsafe fn native_check_order(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (x, y) = (&*a.cast::<NativeCheck>(), &*b.cast::<NativeCheck>());
        let mut c = libc::strcmp(x.kind, y.kind);
        if c == 0 {
            c = libc::strcmp(x.lib, y.lib);
        }
        if c != 0 { c } else { libc::strcmp(x.sym, y.sym) }
    }
}

/// Port of C `native_check_report` (src/dyld.c:2255).
///
/// The report, on stdout: a summary and every import that keeps the program from running or may stop it, or with
/// OCERZ_CHECK_ALL=1 every import as tab-separated kind, library, name, reason and first importer (what
/// tools/native-coverage.sh reads).  Exit status: 0 when everything binds to something that runs, 1 when some imports
/// bind to stubs or placeholders, 71 when native mode would refuse to start the program.
///
/// # Safety
///
/// `path` a C string; after loading.
pub(super) unsafe fn native_check_report(path: *const c_char) -> i32 {
    const KINDS: [&[u8]; 8] = [
        b"bridged",
        b"ocerz",
        b"guest",
        b"stub",
        b"placeholder",
        b"missing",
        b"absent-weak",
        b"lazy",
    ];
    let mut count = [0usize; 8];
    // SAFETY: per the contract; the table's strings are live.
    unsafe {
        let n = G_CHECK_N.load(Relaxed) as usize;
        let table = G_CHECK.load(Relaxed);
        if n != 0 {
            libc::qsort(table.cast(), n, size_of::<NativeCheck>(), Some(native_check_sort));
        }
        let checks: &[NativeCheck] = if n == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(table, n)
        };
        let text = |p: *const c_char| String::from_utf8_lossy(cstr_bytes(p));
        for c in checks {
            if let Some(k) = KINDS.iter().position(|&k| cstr_bytes(c.kind) == k) {
                count[k] += 1;
            }
        }
        let images = G_DIMGS_N.load(Relaxed) + 1;
        let mut out = String::new();
        if env_set!(c"OCERZ_CHECK_ALL") {
            for c in checks {
                out += &format!(
                    "{}\t{}\t{}\t{}\t{}\n",
                    text(c.kind),
                    text(c.lib),
                    text(c.sym),
                    text(c.reason),
                    text(c.from)
                );
            }
        } else {
            out += &format!(
                "{}: {n} imports, from the program and {} librar{} it loads at launch\n",
                text(path),
                images - 1,
                if images - 1 == 1 { "y" } else { "ies" }
            );
            out += &format!("  {:6} cross to the Mac's own frameworks\n", count[0]);
            out += &format!("  {:6} are answered by ocerz\n", count[1]);
            out += &format!("  {:6} bind in the program's own code or guest libraries\n", count[2]);
            out += &format!(
                "  {:6} bind to stubs, which stop the program if it calls one\n",
                count[3]
            );
            if count[4] != 0 {
                out += &format!("  {:6} bind to placeholders that return 0 or nil\n", count[4]);
            }
            out += &format!(
                "  {:6} are missing, so native mode will not start the program\n",
                count[5]
            );
            if count[6] != 0 {
                out += &format!(
                    "  {:6} weak imports this Mac does not have stay NULL, as they would without ocerz\n",
                    count[6]
                );
            }
            if count[7] != 0 {
                out += &format!(
                    "  {:6} lazy imports nothing loaded at launch defines bind when first called, as under dyld\n",
                    count[7]
                );
            }
            for c in checks {
                let kind = cstr_bytes(c.kind);
                if kind != b"stub" && kind != b"placeholder" && kind != b"missing" {
                    continue;
                }
                let reason = text(c.reason);
                let (open, close) = if reason.is_empty() { ("", "") } else { (" (", ")") };
                out += &format!(
                    "{:<11} {} in {}{open}{reason}{close}\n",
                    text(c.kind),
                    text(c.sym),
                    text(c.lib)
                );
            }
        }
        libc::write(1, out.as_ptr().cast(), out.len());
    }
    if count[5] != 0 || G_NATIVE_MISS_DROPPED.load(Relaxed) != 0 {
        71
    } else {
        i32::from(count[3] != 0 || count[4] != 0)
    }
}

/// Port of C `reexported_half_resolve` (src/dyld.c:2300).
///
/// A cache library that re-exports a synthesized one re-exports its Swift half with it.  libswiftFoundation is the
/// case: a program built for a macOS from before Foundation took its overlay in names that library for Data, and all
/// the cache's copy still holds of it is the re-export of Foundation.
///
/// # Safety
///
/// As [`resolve_import`]; `dep` live, `found` writable.
pub(super) unsafe fn reexported_half_resolve(
    cache: *mut Cache,
    dep: *mut DynImage,
    name: *const c_char,
    found: *mut i32,
) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        for (cmd, lc) in load_commands((*dep).slice) {
            if cmd != 0x8000_001f {
                continue;
            }
            let install = lc.add(rd32(lc.add(8)) as usize).cast();
            let half = cacheguest_half(cache, dimg_find_by_install_name(install));
            let value = if half.is_null() {
                0
            } else {
                image_self_resolve_ex(half, name, found)
            };
            if *found != 0 {
                return value;
            }
        }
    }
    0
}

/// Port of C `resolve_import` (src/dyld.c:2317): the address one import of `img` binds to, 0 when nothing exports it.
///
/// # Safety
///
/// `cache` null or valid, `img` a mapped image, `name` a C string; on the loading thread.
pub(super) unsafe fn resolve_import(
    cache: *mut Cache,
    img: *mut DynImage,
    name: *const c_char,
    libord: i32,
    weak: i32,
) -> u64 {
    const FLAT: i32 = BIND_ORDINAL_FLAT_LOOKUP as i32;
    const WEAK_LOOKUP: i32 = -3;
    let native = || crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32;
    let mut value = 0;
    let mut found = 0;
    let mut virtual_dep = false;
    let mut tgt: *const c_char = core::ptr::null();
    // SAFETY: per the contract.
    unsafe {
        let f = &raw mut found;
        if libord > 0 {
            tgt = dimg_ordinal_name(img, libord);
            if !tgt.is_null() {
                let mut dep = dimg_find_by_install_name(tgt);
                if dep.is_null() {
                    dep = dimg_find_by_path(tgt);
                }
                if dep.is_null() && *tgt as u8 == b'@' {
                    let mut ex = [0 as c_char; 1024];
                    if expand_at_prefix(img, tgt, ex.as_mut_ptr(), ex.len()) != 0 {
                        dep = dimg_find_by_path(ex.as_ptr());
                        if dep.is_null() {
                            dep = dimg_find_by_install_name(ex.as_ptr());
                        }
                    }
                }
                if !dep.is_null() && (*dep).is_virtual != 0 && is_swift_name(name) != 0 {
                    let half = cacheguest_half(cache, dep);
                    if !half.is_null() {
                        value = image_self_resolve_ex(half, name, f);
                    }
                }
                if !dep.is_null() && *f == 0 {
                    native_guest_runtime_for(cache, img, dep, name);
                    let mut overlay_found = 0;
                    let overlay = native_foundation_overlay_resolve(cache, img, dep, name, &raw mut overlay_found);
                    if overlay_found != 0 {
                        value = overlay;
                        *f = 1;
                    } else {
                        value = image_self_resolve_ex(dep, name, f);
                    }
                    virtual_dep = native() && crate::vdylib::vdylib_have(tgt) != 0;
                }
                if !dep.is_null() && *f == 0 && (*dep).cache_image != 0 && is_swift_name(name) != 0 {
                    value = reexported_half_resolve(cache, dep, name, f);
                }
                if *f == 0 && dep.is_null() && *tgt as u8 != b'@' {
                    value = crate::cache::cache_resolve_in_image(cache, tgt, name, f);
                }
            }
        }
        let weak_all_cache = cached!(bool, getenv(c"OCERZ_WEAK_ALL_CACHE").is_some());
        // A weak-def lookup takes the first image in load order that has weak definitions and exports the symbol, and
        // the main executable comes first (dyld-1378, Loader::resolveSymbol).  A program's own operator new, or its own
        // copy of a template, is the one its weak binds get, not the shared cache's.  OCERZ_NO_WEAK_MAIN_FIRST=1 asks
        // the cache first again.
        let weak_main_first = cached!(bool, getenv(c"OCERZ_NO_WEAK_MAIN_FIRST").is_none());
        if *f == 0 && libord == WEAK_LOOKUP && weak_main_first {
            let first: *mut DynImage = if G_MAIN_DIMG_VALID.load(Relaxed) != 0 {
                G_MAIN_DIMG.get()
            } else {
                G_MAIN_LOADING.load(Relaxed)
            };
            // MH_WEAK_DEFINES
            if !first.is_null() && rd32((*first).slice.add(24)) & 0x8000 != 0 {
                value = image_self_resolve_ex(first, name, f);
            }
        }
        // A main-executable ordinal means the main executable first, as dyld does: a bundle's import of Sleep is its
        // launcher's (Feral's), not the legacy CoreServices Sleep the flat search below would find.
        if *f == 0 && libord == -1 {
            value = main_image_resolve_ex(name, f);
        }
        if *f == 0 && libord == WEAK_LOOKUP {
            let loaded: Option<unsafe extern "C" fn(u64) -> i32> =
                if weak_all_cache { None } else { Some(cache_image_loaded) };
            value = crate::cache::cache_resolve_weak_ex(cache, name, f, loaded);
        } else if *f == 0 {
            if libord == FLAT {
                value = cache_flat_loaded_ex(cache, name, f);
            }
            if *f == 0 && libord == FLAT && flat_walk_first() == 0 {
                value = disk_flat_resolve_ex(name, f);
            }
            if *f == 0 {
                value = crate::cache::cache_resolve_ex(cache, name, f);
            }
        }
        if *f == 0 && (libord == WEAK_LOOKUP || libord == 0 || libord == FLAT) {
            value = image_self_resolve_ex(img, name, f);
        }
        let shown_target = || {
            if tgt.is_null() {
                "(flat)".into()
            } else {
                String::from_utf8_lossy(cstr_bytes(tgt))
            }
        };
        let log_elsewhere = |hit: *const c_char| {
            let hit = if hit.is_null() {
                "?".into()
            } else {
                String::from_utf8_lossy(cstr_bytes(hit))
            };
            ocerz_log!(
                "dynamic: {} in {} bound in {} instead\n",
                String::from_utf8_lossy(cstr_bytes(name)),
                shown_target(),
                hit
            );
        };
        if *f == 0 && virtual_dep {
            let mut hit = core::ptr::null();
            value = virt_flat_resolve_ex(name, tgt, f, &raw mut hit);
            if *f != 0 {
                log_elsewhere(hit);
            }
        }
        if *f == 0 && libord == WEAK_LOOKUP && native() && dimg_is_guest_system(img) != 0 {
            value = main_image_resolve_ex(name, f);
            for d in dimg_ptrs() {
                if *f != 0 {
                    break;
                }
                if dimg_is_guest_system(d) != 0 {
                    value = image_self_resolve_ex(d, name, f);
                }
            }
        }
        if *f == 0 && !virtual_dep {
            value = disk_flat_resolve_ex(name, f);
        }
        if *f == 0 && (libord == -1 || libord == FLAT || libord == WEAK_LOOKUP) {
            value = main_image_resolve_ex(name, f);
        }
        if *f == 0 && native() {
            let mut hit = core::ptr::null();
            value = virt_ondemand_resolve_ex(cache, img, name, f, &raw mut hit);
            if *f != 0 {
                log_elsewhere(hit);
            }
        }
        if *f == 0 && native() {
            value = native_ivar_offset(name, f);
        }
        // A weak import is stubbed too, except a weak class, which stays NULL as it would on a macOS without it: the
        // game tests [NSTouchBar class] and skips the feature, where a placeholder would send it into it.
        let stub = *f == 0 && native() && (stub_missing_enabled() != 0 || removed_system_library(tgt) != 0);
        let main_name = c"(main executable)".as_ptr();
        if stub && weak != 0 && cstr_bytes(name).starts_with(b"_OBJC_") {
            diag!(
                "ocerz: native: weak class {} left NULL (missing in {})\n",
                String::from_utf8_lossy(cstr_bytes(name)),
                shown_target()
            );
        } else if stub {
            value = native_missing_stub(name, if libord == -1 { main_name } else { tgt });
            *f = 1;
        }
        if NATIVE_CHECK.load(Relaxed) != 0 {
            native_check_note(img, name, tgt, libord, weak, *f, i32::from(stub), value);
        }
        if *f == 0 && weak == 0 {
            let image = || String::from_utf8_lossy(dimg_name(&*img));
            if native() {
                native_miss_add(if libord == -1 { main_name } else { tgt }, name, (*img).path.as_ptr());
            } else if libord == FLAT {
                G_DYNLOOKUP_MISS.fetch_add(1, Relaxed);
                if getenv(c"OCERZ_DYNLOOKUPLOG").is_some() {
                    diag!(
                        "ocerz: dynamic-lookup miss: {}, wanted by {}\n",
                        String::from_utf8_lossy(cstr_bytes(name)),
                        image()
                    );
                }
            } else {
                static SHOWN: AtomicU64 = AtomicU64::new(0);
                let all = cached!(bool, getenv(c"OCERZ_ALLMISS").is_some());
                let shown = SHOWN.fetch_add(1, Relaxed);
                if all || shown < MISS_LIST_MAX {
                    let from = match cstr_bytes(tgt) {
                        b"" => "the flat namespace".into(),
                        t => String::from_utf8_lossy(t),
                    };
                    ocerz_fatal!(
                        "unresolved import: {}, wanted by {} from {}\n",
                        String::from_utf8_lossy(cstr_bytes(name)),
                        image(),
                        from
                    );
                } else if shown == MISS_LIST_MAX {
                    ocerz_fatal!("unresolved import: further ones are not listed; OCERZ_ALLMISS=1 lists them all\n");
                }
            }
        }
    }
    value
}

/// C `SEG_FLAG_READ_ONLY` (src/dyld.c:2485).
pub(super) const SEG_FLAG_READ_ONLY: u64 = 0x10u64;

/// C `static DynImage *[2048] g_ro_pending` (src/dyld.c:2487).
pub(super) static G_RO_PENDING: crate::util::RacyCell<[*mut DynImage; 2048]> =
    // SAFETY: all-zero bytes are a valid `[*mut DynImage; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ro_pending_n` (src/dyld.c:2488).
pub(super) static G_RO_PENDING_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `apply_seg_prots` (src/dyld.c:2491).
///
/// # Safety
///
/// `img` a mapped image.
pub(super) unsafe fn apply_seg_prots(img: *mut DynImage) {
    const PROT_WRITE_BIT: u32 = 2;
    // SAFETY: per the contract.
    unsafe {
        for (cmd, lc) in load_commands((*img).slice) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            let (vmaddr, vmsize) = (rd64(lc.add(24)), rd64(lc.add(32)));
            let initprot = rd32(lc.add(60));
            let flags = rd32(lc.add(68));
            if vmsize == 0 || (vmaddr == 0 && initprot == 0) {
                continue;
            }
            let want = if u64::from(flags) & SEG_FLAG_READ_ONLY != 0 {
                libc::PROT_READ
            } else if initprot & PROT_WRITE_BIT != 0 {
                continue;
            } else {
                (if initprot & 1 != 0 { libc::PROT_READ } else { 0 })
                    | (if initprot & VM_PROT_EXECUTE != 0 {
                        libc::PROT_EXEC
                    } else {
                        0
                    })
            };
            if want > 0 {
                crate::mem::protect(vmaddr.wrapping_add((*img).slide), vmsize, want);
            }
        }
    }
}

/// Port of C `protect_ro_segments` (src/dyld.c:2525).
///
/// The protections an image's segments are meant to have, applied once its fixups and ocerz's own writes into it are
/// done.  A segment is mapped writable while it is being bound, and dyld then puts each one at its initprot; a segment
/// carrying SG_READ_ONLY, which is what __DATA_CONST is, ends up read-only rather than at the read-write initprot it
/// declares.  ocerz used to do this for __TEXT alone, so everything else stayed writable and said so: mach_vm_region
/// reported read-write for __DATA_CONST and __LINKEDIT where the same query on a real system reports read-only.  That
/// is not a cosmetic difference.  Electron asks mach_vm_region about a region it expects to be read-only and executes
/// an int3 when the answer is anything else, which is why Discord's renderers died on startup.
///
/// The word read here is initprot at offset 60, not maxprot at 56.  The two agree in everything a modern linker emits,
/// so the distinction only shows up in an older image whose __TEXT is writable in maxprot and not in initprot - which
/// would previously have been left unprotected.
///
/// This runs after canonicalize_objc_selrefs, because the selector references it rewrites live in __DATA_CONST, and
/// after the fixups for the same reason.  Native mode has a third writer to wait for: there the objc bridge builds the
/// image's classes itself, and ocerz_objcbridge_define_image writes them into the same read-only segment long after the
/// image is loaded.  So native mode queues each image and protects the batch once the bridge has defined it -
/// protecting at load time bus-errored ocerz itself, inside its own loader, before the guest ran a single instruction.
/// OCERZ_NO_TEXT_RO=1 leaves every segment as it was mapped.
///
/// # Safety
///
/// `img` a mapped image; on the loading thread.
pub(super) unsafe fn protect_ro_segments(img: *mut DynImage) {
    // SAFETY: per the contract; the pending list is the loading thread's.
    unsafe {
        if cached!(bool, getenv(c"OCERZ_NO_TEXT_RO").is_some()) || (*img).slice.is_null() {
            return;
        }
        let n = G_RO_PENDING_N.load(Relaxed) as usize;
        let pending = &mut *G_RO_PENDING.get();
        if pending[..n].contains(&img) {
            return;
        }
        if n < pending.len() {
            pending[n] = img;
            G_RO_PENDING_N.store(n as i32 + 1, Relaxed);
            return;
        }
        apply_seg_prots(img);
    }
}

/// Port of C `protect_ro_flush` (src/dyld.c:2539).
pub(super) fn protect_ro_flush() {
    let n = G_RO_PENDING_N.swap(0, Relaxed) as usize;
    for i in 0..n {
        // SAFETY: entries below the count are live images; on the loading thread.
        unsafe { apply_seg_prots((&*G_RO_PENDING.get())[i]) };
    }
}

/// Port of C `protect_ro_drop` (src/dyld.c:2547).
///
/// # Safety
///
/// On the loading thread.
pub(super) unsafe fn protect_ro_drop(img: *const DynImage) {
    let count = G_RO_PENDING_N.load(Relaxed) as usize;
    // SAFETY: per the contract.
    let pending = unsafe { &mut *G_RO_PENDING.get() };
    let mut n = 0;
    for i in 0..count {
        if pending[i].cast_const() != img {
            pending[n] = pending[i];
            n += 1;
        }
    }
    G_RO_PENDING_N.store(n as i32, Relaxed);
}

/// C `static int g_flat_defer` (src/dyld.c:2554).
pub(super) static G_FLAT_DEFER: AtomicI32 = AtomicI32::new(0);

/// Port of C `apply_fixups` (src/dyld.c:2567): applies an image's chained fixups.
///
/// # Safety
///
/// `img` a mapped image, `cache` null or valid; on the loading thread.
pub(super) unsafe fn apply_fixups(img: *mut DynImage, cache: *mut Cache) -> i32 {
    G_ORD_IMG.store(core::ptr::null_mut(), Relaxed);
    // SAFETY: per the contract; the fixup chains are in the image's linkedit and segments.
    unsafe {
        let im = &*img;
        if im.cf_off == 0 {
            return OK;
        }
        let cf = im.slice.add(im.cf_off as usize);
        let starts_off = rd32(cf.add(4)) as usize;
        let imports_off = rd32(cf.add(8)) as usize;
        let symbols_off = rd32(cf.add(12)) as usize;
        let imports_cnt = rd32(cf.add(16));
        let imports_format = rd32(cf.add(20));
        if !(1..=3).contains(&imports_format) || rd32(cf.add(24)) != 0 {
            ocerz_fatal!(
                "unsupported chained import format {}, symbols format {}\n",
                imports_format,
                rd32(cf.add(24))
            );
            return EUNSUP;
        }
        let mut memo: Vec<Option<u64>> = vec![
            None;
            if imports_cnt < (1 << 24) {
                imports_cnt as usize
            } else {
                0
            }
        ];

        let sii = cf.add(starts_off);
        for s in 0..rd32(sii) as usize {
            let so = rd32(sii.add(4 + s * 4)) as usize;
            if so == 0 {
                continue;
            }
            let sis = sii.add(so);
            let page_size = u64::from(rd16(sis.add(4)));
            let ptr_format = rd16(sis.add(6));
            let seg_off = rd64(sis.add(8));
            let page_count = rd16(sis.add(0x14));
            let page_start = sis.add(0x16);
            if ptr_format != 2 && ptr_format != 6 {
                ocerz_fatal!("unsupported chained pointer format {}\n", ptr_format);
                return EUNSUP;
            }
            for pg in 0..usize::from(page_count) {
                let start = rd16(page_start.add(pg * 2));
                if start == 0xffff {
                    continue;
                }
                let mut addr = im.load_base + seg_off + pg as u64 * page_size + u64::from(start);
                loop {
                    let raw = crate::mem::ld(addr, 8);
                    let next = (raw >> 51) & 0xfff;
                    if raw >> 63 != 0 {
                        let ordinal = (raw & 0xff_ffff) as u32;
                        let addend = (raw >> 24) & 0xff;
                        let mut value = 0;
                        let mut deferred = false;
                        if ordinal < imports_cnt {
                            let (libord, weakimp, noff, iaddend) =
                                chained_import(cf.add(imports_off), imports_format, ordinal as usize);
                            let name = cf.add(symbols_off + noff as usize).cast::<c_char>();
                            deferred = libord == FLAT_LOOKUP
                                && G_FLAT_DEFER.load(Relaxed) != 0
                                && flat_defer(img, addr, name, (iaddend + addend) as i64, weakimp, 0) != 0;
                            if !deferred {
                                let slot = memo.get_mut(ordinal as usize);
                                value = match slot.as_deref() {
                                    Some(&Some(v)) => v,
                                    _ => {
                                        let v = resolve_import(cache, img, name, libord, weakimp);
                                        if let Some(slot) = slot {
                                            *slot = Some(v);
                                        }
                                        v
                                    }
                                };
                                value = value.wrapping_add(iaddend);
                            }
                        }
                        if !deferred {
                            crate::mem::ocerz_st(addr, 8, value.wrapping_add(addend));
                        }
                    } else {
                        let target = raw & 0xf_ffff_ffff;
                        let high8 = (raw >> 36) & 0xff;
                        let value = if ptr_format == 6 {
                            im.load_base.wrapping_add(target)
                        } else {
                            target.wrapping_add(im.slide)
                        };
                        crate::mem::ocerz_st(addr, 8, value | high8 << 56);
                    }
                    if next == 0 {
                        break;
                    }
                    addr += next * 4;
                }
            }
        }
    }
    OK
}

/// Port of C `self_sleb` (src/dyld.c:2668).
///
/// # Safety
///
/// `*pp..end` readable.
pub(super) unsafe fn self_sleb(pp: *mut *const u8, end: *const u8) -> i64 {
    let mut r = 0i64;
    let mut sh = 0u32;
    let mut b = 0;
    // SAFETY: per the contract.
    unsafe {
        while *pp < end {
            b = **pp;
            *pp = (*pp).add(1);
            r |= i64::from(b & 0x7f).checked_shl(sh).unwrap_or(0);
            sh += 7;
            if b & 0x80 == 0 {
                break;
            }
        }
    }
    if sh < 64 && b & 0x40 != 0 {
        r |= -1i64 << sh;
    }
    r
}

/// C `ClassicMemo` (dyld.c:2681).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ClassicMemo {
    pub name: *const c_char,
    pub libord: i32,
    pub weak: i32,
    pub valid: i32,
    pub value: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ClassicMemo, name) == 0);
    assert!(core::mem::offset_of!(ClassicMemo, libord) == 8);
    assert!(core::mem::offset_of!(ClassicMemo, weak) == 12);
    assert!(core::mem::offset_of!(ClassicMemo, valid) == 16);
    assert!(core::mem::offset_of!(ClassicMemo, value) == 24);
    assert!(core::mem::size_of::<ClassicMemo>() == 32);
    assert!(core::mem::align_of::<ClassicMemo>() == 8);
};

impl Default for ClassicMemo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `classic_resolve` (src/dyld.c:2690): [`resolve_import`], remembering the last answer for a run of binds of
/// one symbol.
///
/// # Safety
///
/// As [`resolve_import`]; `m` valid.
pub(super) unsafe fn classic_resolve(
    img: *mut DynImage,
    cache: *mut Cache,
    name: *const c_char,
    libord: i32,
    weak: i32,
    m: *mut ClassicMemo,
) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        if (*m).valid != 0 && name == (*m).name && libord == (*m).libord && weak == (*m).weak {
            return (*m).value;
        }
        let v = resolve_import(cache, img, name, libord, weak);
        m.write(ClassicMemo {
            name,
            libord,
            weak,
            valid: 1,
            value: v,
        });
        v
    }
}

/// Port of C `scan_rebase` (src/dyld.c:2718).
///
/// Rebases a slid non-PIE executable (see map_segments).  x86_64 Darwin code is always position-independent, and
/// -no_pie only drops the rebase information, so its absolute pointers are in the file-backed sections of its __DATA
/// segments: Objective-C metadata, CFStrings, initializers, vtables, lazy pointers.  An aligned word there that points
/// into one of the image's sections is taken to be one.  Requiring a section rejects the pairs of 32-bit fields whose
/// second is 1 (a method list's entsize and a count of 1 read as the image base plus 24), which land in the header: 183
/// such words in Aragami, against 50,800 pointers.  Pointers into the middle of strings ("kPrimitive" + 10) and of
/// functions are real, so nothing finer is asked.  A non-pointer whose halves are 1 and an offset inside a section
/// would be slid too; none has been seen.
///
/// # Safety
///
/// `img` a mapped image.
pub(super) unsafe fn scan_rebase(img: *mut DynImage) {
    // SAFETY: per the contract; the sections are in the mapped image.
    unsafe {
        let im = &*img;
        let mut sects = Vec::with_capacity(256);
        for (cmd, lc) in load_commands(im.slice) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            for k in 0..rd32(lc.add(64)) as usize {
                if sects.len() >= 256 {
                    break;
                }
                let sect = lc.add(72 + k * 80);
                let lo = rd64(sect.add(32));
                sects.push((lo, lo + rd64(sect.add(40))));
            }
        }
        let (mut n, mut skipped) = (0u64, 0u64);
        for (cmd, lc) in load_commands(im.slice) {
            if cmd != LC_SEGMENT_64 || core::slice::from_raw_parts(lc.add(8), 6) != b"__DATA" {
                continue;
            }
            for k in 0..rd32(lc.add(64)) as usize {
                let sect = lc.add(72 + k * 80);
                let kind = rd32(sect.add(64)) & 0xff;
                if matches!(kind, 0x1 | 0xc | 0x12) {
                    continue; // zerofill: nothing from the file
                }
                let mut a = (rd64(sect.add(32)) + 7) & !7;
                let e = rd64(sect.add(32)) + rd64(sect.add(40));
                while a + 8 <= e {
                    let v = crate::mem::ld(a.wrapping_add(im.slide), 8);
                    if v >= im.scan_lo && v < im.scan_hi {
                        if sects.iter().any(|&(lo, hi)| v >= lo && v < hi) {
                            crate::mem::ocerz_st(a.wrapping_add(im.slide), 8, v.wrapping_add(im.slide));
                            n += 1;
                        } else {
                            skipped += 1;
                        }
                    }
                    a += 8;
                }
            }
        }
        ocerz_log!(
            "non-PIE {} slid by {}: {} pointers rebased by scan, {} look-alikes left\n",
            String::from_utf8_lossy(cbuf(&im.path)),
            Hx(im.slide),
            n,
            skipped
        );
    }
}

/// Port of C `classic_rebase` (src/dyld.c:2766): runs the rebase opcode stream.
///
/// # Safety
///
/// `img` a mapped image.
pub(super) unsafe fn classic_rebase(img: *mut DynImage) {
    // SAFETY: per the contract; the stream is in the image's linkedit.
    unsafe {
        let im = &*img;
        if im.scan_hi != 0 {
            scan_rebase(img);
        }
        if im.rebase_size == 0 {
            return;
        }
        let mut p = im.slice.add(im.rebase_off as usize);
        let end = p.add(im.rebase_size as usize);
        let pp = &raw mut p;
        let mut addr = 0u64;
        let slide = |addr: u64| crate::mem::ocerz_st(addr, 8, crate::mem::ld(addr, 8).wrapping_add(im.slide));
        while *pp < end {
            let op = **pp & 0xf0;
            let imm = **pp & 0x0f;
            *pp = (*pp).add(1);
            match op {
                0x10 => {}
                0x20 => {
                    let off = self_uleb(pp, end);
                    if i32::from(imm) < im.seg_count {
                        addr = im.seg_vmaddr[usize::from(imm)].wrapping_add(im.slide).wrapping_add(off);
                    }
                }
                0x30 => addr = addr.wrapping_add(self_uleb(pp, end)),
                0x40 => addr = addr.wrapping_add(u64::from(imm) * 8),
                0x50 => {
                    for _ in 0..imm {
                        slide(addr);
                        addr = addr.wrapping_add(8);
                    }
                }
                0x60 => {
                    for _ in 0..self_uleb(pp, end) {
                        slide(addr);
                        addr = addr.wrapping_add(8);
                    }
                }
                0x70 => {
                    slide(addr);
                    addr = addr.wrapping_add(8).wrapping_add(self_uleb(pp, end));
                }
                0x80 => {
                    let cnt = self_uleb(pp, end);
                    let skip = self_uleb(pp, end);
                    for _ in 0..cnt {
                        slide(addr);
                        addr = addr.wrapping_add(8).wrapping_add(skip);
                    }
                }
                _ => break,
            }
        }
    }
}

/// C `FlatPending` (dyld.c:2839).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FlatPending {
    pub img: *mut DynImage,
    pub addr: u64,
    pub name: *const c_char,
    pub addend: i64,
    pub weak: i32,
    pub lazy: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(FlatPending, img) == 0);
    assert!(core::mem::offset_of!(FlatPending, addr) == 8);
    assert!(core::mem::offset_of!(FlatPending, name) == 16);
    assert!(core::mem::offset_of!(FlatPending, addend) == 24);
    assert!(core::mem::offset_of!(FlatPending, weak) == 32);
    assert!(core::mem::offset_of!(FlatPending, lazy) == 36);
    assert!(core::mem::size_of::<FlatPending>() == 40);
    assert!(core::mem::align_of::<FlatPending>() == 8);
};

impl Default for FlatPending {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static FlatPending * g_flat_pending` (src/dyld.c:2840).
pub(super) static G_FLAT_PENDING: core::sync::atomic::AtomicPtr<FlatPending> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_flat_pending_n` (src/dyld.c:2841).
pub(super) static G_FLAT_PENDING_N: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_flat_pending_cap` (src/dyld.c:2841).
pub(super) static G_FLAT_PENDING_CAP: AtomicUsize = AtomicUsize::new(0);

/// Port of C `flat_defer` (src/dyld.c:2854).
///
/// dyld binds a launch's images once all of them are loaded, and a lazy flat-namespace bind only on first call, so a
/// flat lookup sees every image the program loads at launch.  ocerz binds eagerly as each image loads: LÖVE's
/// love.framework imports Lua's API flat while the executable loads Lua.framework after it, and Photoshop's
/// libmkl_intel_lp64 points __got and __data at MKL's BLAS and threader names, which libmkl_sequential, loaded after
/// it, defines.  While the main executable's dependencies load, every flat bind waits here, lazy or not, from the
/// classic streams or chained fixups, and is resolved once all are in.
///
/// # Safety
///
/// On the loading thread; `img` and `name` outlive the pending entry.
pub(super) unsafe fn flat_defer(
    img: *mut DynImage,
    addr: u64,
    name: *const c_char,
    addend: i64,
    weak: i32,
    lazy: i32,
) -> i32 {
    let n = G_FLAT_PENDING_N.load(Relaxed);
    let cap = G_FLAT_PENDING_CAP.load(Relaxed);
    // SAFETY: per the contract; the list is the loading thread's.
    unsafe {
        if n == cap {
            let cap = if cap != 0 { cap * 2 } else { 256 };
            let p = libc::realloc(G_FLAT_PENDING.load(Relaxed).cast(), cap * size_of::<FlatPending>())
                .cast::<FlatPending>();
            if p.is_null() {
                return 0;
            }
            G_FLAT_PENDING.store(p, Relaxed);
            G_FLAT_PENDING_CAP.store(cap, Relaxed);
        }
        G_FLAT_PENDING.load(Relaxed).add(n).write(FlatPending {
            img,
            addr,
            name,
            addend,
            weak,
            lazy,
        });
    }
    G_FLAT_PENDING_N.store(n + 1, Relaxed);
    1
}

/// Port of C `flat_flush` (src/dyld.c:2871): resolves the deferred flat binds.
///
/// In native mode a lazy one that nothing loaded by then defines stays as the image left it, its lazy pointer on the
/// __stub_helper entry, and binds on its first call through dyld_stub_binder (ocerz_dyld_lazy_bind), as under dyld,
/// for a program that loads the definition itself later.  Cache mode still writes 0 there.
///
/// # Safety
///
/// On the loading thread.
pub(super) unsafe fn flat_flush(cache: *mut Cache) {
    G_FLAT_DEFER.store(0, Relaxed);
    let native = crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32;
    // SAFETY: per the contract.
    unsafe {
        let mut i = 0;
        while i < G_FLAT_PENDING_N.load(Relaxed) {
            let f = G_FLAT_PENDING.load(Relaxed).add(i).read();
            i += 1;
            let quiet = f.lazy != 0 && native;
            G_CHECK_LAZY.store(i32::from(quiet), Relaxed);
            let v = resolve_import(cache, f.img, f.name, FLAT_LOOKUP, i32::from(quiet || f.weak != 0));
            G_CHECK_LAZY.store(0, Relaxed);
            if v != 0 || !quiet {
                crate::mem::ocerz_st(f.addr, 8, if v != 0 { v.wrapping_add(f.addend as u64) } else { 0 });
            }
        }
        libc::free(G_FLAT_PENDING.load(Relaxed).cast());
    }
    G_FLAT_PENDING.store(core::ptr::null_mut(), Relaxed);
    G_FLAT_PENDING_N.store(0, Relaxed);
    G_FLAT_PENDING_CAP.store(0, Relaxed);
}

/// Port of C `classic_bind` (src/dyld.c:2900): one bind of the classic streams.  A lazy flat bind outside the launch (a
/// dlopened library's) that nothing defines yet is left on its stub helper in native mode, to bind on first call.
///
/// # Safety
///
/// As [`resolve_import`]; `addr` in the image's writable segments, `memo` valid.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn classic_bind(
    img: *mut DynImage,
    cache: *mut Cache,
    addr: u64,
    name: *const c_char,
    libord: i32,
    weak: i32,
    addend: i64,
    is_lazy: i32,
    memo: *mut ClassicMemo,
) {
    // SAFETY: per the contract.
    unsafe {
        if libord == FLAT_LOOKUP {
            if G_FLAT_DEFER.load(Relaxed) != 0 && flat_defer(img, addr, name, addend, weak, is_lazy) != 0 {
                return;
            }
            if is_lazy != 0 && crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32 {
                G_CHECK_LAZY.store(1, Relaxed);
                let lv = resolve_import(cache, img, name, libord, 1);
                G_CHECK_LAZY.store(0, Relaxed);
                if lv != 0 {
                    crate::mem::ocerz_st(addr, 8, lv.wrapping_add(addend as u64));
                }
                return;
            }
        }
        let v = classic_resolve(img, cache, name, libord, weak, memo);
        crate::mem::ocerz_st(addr, 8, if v != 0 { v.wrapping_add(addend as u64) } else { 0 });
    }
}

/// Port of C `classic_bind_stream` (src/dyld.c:2918): runs a bind, weak-bind or lazy-bind opcode stream.
///
/// The weak-bind stream (weak_stream) names no library: each of its binds is a weak-def lookup, which is how dyld runs
/// it.  ocerz took it as ordinal 0, the image itself, but asked the whole cache first, so every template copy a C++
/// program binds to itself was a search of 3,900 images that found nothing: 1,743 of them, 621 ms, in ffmpeg -version.
///
/// # Safety
///
/// As [`resolve_import`]; `p..end` the stream in the image's linkedit.
pub(super) unsafe fn classic_bind_stream(
    img: *mut DynImage,
    cache: *mut Cache,
    mut p: *const u8,
    end: *const u8,
    is_lazy: i32,
    weak_stream: i32,
) {
    let mut memo = ClassicMemo {
        name: core::ptr::null(),
        libord: 0,
        weak: 0,
        valid: 0,
        value: 0,
    };
    let mut addr = 0u64;
    let mut name = c"".as_ptr();
    let mut addend = 0i64;
    let mut libord = if weak_stream != 0 { WEAK_LOOKUP } else { 0 };
    let mut weak = 0;
    let pp = &raw mut p;
    let m = &raw mut memo;
    // SAFETY: per the contract.
    unsafe {
        let bind = |addr: u64, name: *const c_char, libord: i32, weak: i32, addend: i64| {
            classic_bind(img, cache, addr, name, libord, weak, addend, is_lazy, m);
        };
        while *pp < end {
            let op = **pp & 0xf0;
            let imm = **pp & 0x0f;
            *pp = (*pp).add(1);
            match op {
                0x00 => {
                    if is_lazy == 0 {
                        break;
                    }
                    addr = 0;
                    addend = 0;
                    weak = 0;
                }
                0x10 => libord = i32::from(imm),
                0x20 => libord = self_uleb(pp, end) as i32,
                0x30 => libord = if imm != 0 { i32::from((0xf0 | imm) as i8) } else { 0 },
                0x40 => {
                    weak = i32::from(imm & 0x1 != 0);
                    name = (*pp).cast();
                    *pp = (*pp).add(libc::strlen(name) + 1);
                }
                0x50 => {}
                0x60 => addend = self_sleb(pp, end),
                0x70 => {
                    let off = self_uleb(pp, end);
                    if i32::from(imm) < (*img).seg_count {
                        addr = (*img).seg_vmaddr[usize::from(imm)]
                            .wrapping_add((*img).slide)
                            .wrapping_add(off);
                    }
                }
                0x80 => addr = addr.wrapping_add(self_uleb(pp, end)),
                0x90 => {
                    bind(addr, name, libord, weak, addend);
                    addr = addr.wrapping_add(8);
                }
                0xa0 => {
                    bind(addr, name, libord, weak, addend);
                    addr = addr.wrapping_add(8).wrapping_add(self_uleb(pp, end));
                }
                0xb0 => {
                    bind(addr, name, libord, weak, addend);
                    addr = addr.wrapping_add(8 + u64::from(imm) * 8);
                }
                0xc0 => {
                    let cnt = self_uleb(pp, end);
                    let skip = self_uleb(pp, end);
                    for _ in 0..cnt {
                        bind(addr, name, libord, weak, addend);
                        addr = addr.wrapping_add(8).wrapping_add(skip);
                    }
                }
                _ => break,
            }
        }
    }
}

/// Port of C `legacy_ordinal` (src/dyld.c:3013): the bind ordinal of a symbol table entry.
///
/// # Safety
///
/// `img` a parsed image.
pub(super) unsafe fn legacy_ordinal(img: *const DynImage, n_desc: u16) -> i32 {
    // SAFETY: per the contract.
    let flags = unsafe { rd32((*img).slice.add(24)) };
    let ord = i32::from(n_desc >> 8);
    // MH_TWOLEVEL
    if flags & 0x80 == 0 || ord == 0xff {
        return BIND_ORDINAL_FLAT_LOOKUP as i32;
    }
    if ord == 0xfe { -1 } else { ord }
}

/// Port of C `legacy_symbol` (src/dyld.c:3024): the value of symbol `index` for a legacy relocation or pointer.
///
/// # Safety
///
/// As [`resolve_import`]; `syms` and `strs` the image's symbol and string tables.
pub(super) unsafe fn legacy_symbol(
    img: *mut DynImage,
    cache: *mut Cache,
    syms: *const u8,
    nsyms: u32,
    strs: *const c_char,
    strsize: u32,
    index: u32,
) -> u64 {
    const N_ABS: u8 = 0x2;
    const N_WEAK_REF: u16 = 0x40;
    if index >= nsyms {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let n = syms.add(index as usize * 16);
        let strx = rd32(n);
        let kind = *n.add(4);
        let desc = rd16(n.add(6));
        let value = rd64(n.add(8));
        if kind & N_TYPE == N_SECT {
            return value.wrapping_add((*img).slide);
        }
        if kind & N_TYPE == N_ABS {
            return value;
        }
        if strx >= strsize {
            return 0;
        }
        resolve_import(
            cache,
            img,
            strs.add(strx as usize),
            legacy_ordinal(img, desc),
            i32::from(desc & N_WEAK_REF != 0),
        )
    }
}

/// Port of C `apply_legacy_relocations` (src/dyld.c:3045): the relocations and indirect symbol pointers of an image
/// without dyld info.
///
/// # Safety
///
/// As [`apply_fixups`].
pub(super) unsafe fn apply_legacy_relocations(img: *mut DynImage, cache: *mut Cache) -> i32 {
    const INDIRECT_SYMBOL_LOCAL: u32 = 0x8000_0000;
    const INDIRECT_SYMBOL_ABS: u32 = 0x4000_0000;
    // SAFETY: per the contract; the tables are in the image's linkedit.
    unsafe {
        let h = (*img).slice;
        let img_slide = (*img).slide;
        let mut symtab = core::ptr::null::<u8>();
        let mut dysymtab = core::ptr::null::<u8>();
        let mut reloc_base = None;
        for (cmd, lc) in load_commands(h) {
            if rd32(lc.add(4)) < 8 {
                return OK;
            }
            if cmd == LC_SYMTAB {
                symtab = lc;
            } else if cmd == LC_DYSYMTAB {
                dysymtab = lc;
            } else if cmd == LC_SEGMENT_64 && reloc_base.is_none() && rd32(lc.add(60)) & 2 != 0 {
                reloc_base = Some(rd64(lc.add(24)).wrapping_add(img_slide));
            }
        }
        if symtab.is_null() || dysymtab.is_null() {
            return OK;
        }
        let at = |lc: *const u8, off: usize| rd32(lc.add(off));
        let syms = h.add(at(symtab, 8) as usize);
        let nsyms = at(symtab, 12);
        let strs = h.add(at(symtab, 16) as usize).cast::<c_char>();
        let strsize = at(symtab, 20);
        let indirect = h.add(at(dysymtab, 0x38) as usize);
        let nindirect = at(dysymtab, 0x3c);
        let extrel = h.add(at(dysymtab, 0x40) as usize);
        let nextrel = at(dysymtab, 0x44);
        let locrel = h.add(at(dysymtab, 0x48) as usize);
        let nlocrel = at(dysymtab, 0x4c);
        let symbol = |index: u32| legacy_symbol(img, cache, syms, nsyms, strs, strsize, index);
        // A relocation_info of a 64-bit pointer: (address, its info word).
        let reloc = |table: *const u8, i: u32| {
            (
                rd32(table.add(i as usize * 8)) as i32,
                rd32(table.add(i as usize * 8 + 4)),
            )
        };
        let add = |a: u64, v: u64| crate::mem::ocerz_st(a, 8, crate::mem::ld(a, 8).wrapping_add(v));

        if let Some(base) = reloc_base {
            if img_slide != 0 {
                for i in 0..nlocrel {
                    let (addr, info) = reloc(locrel, i);
                    if (info >> 25) & 3 != 3 || (info >> 24) & 1 != 0 || (info >> 27) & 1 != 0 || info >> 28 != 0 {
                        continue;
                    }
                    add(base.wrapping_add(i64::from(addr) as u64), img_slide);
                }
            }
            for i in 0..nextrel {
                let (addr, info) = reloc(extrel, i);
                if (info >> 25) & 3 != 3 || (info >> 24) & 1 != 0 || (info >> 27) & 1 == 0 || info >> 28 != 0 {
                    continue;
                }
                let target = symbol(info & 0xff_ffff);
                add(base.wrapping_add(i64::from(addr) as u64), target);
            }
        }
        for (cmd, lc) in load_commands(h) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            let size = rd32(lc.add(4));
            let mut k = 0;
            while k < rd32(lc.add(64)) && 72 + (k + 1) * 80 <= size {
                let sc = lc.add(72 + k as usize * 80);
                k += 1;
                // S_NON_LAZY_SYMBOL_POINTERS or S_LAZY_SYMBOL_POINTERS
                let kind = rd32(sc.add(64)) & 0xff;
                if kind != 6 && kind != 7 {
                    continue;
                }
                let addr = rd64(sc.add(32)).wrapping_add(img_slide);
                let count = rd64(sc.add(40)) / 8;
                let first = rd32(sc.add(68));
                let mut j = 0;
                while j < count && u64::from(first) + j < u64::from(nindirect) {
                    let index = rd32(indirect.add((u64::from(first) + j) as usize * 4));
                    let slot = addr + j * 8;
                    j += 1;
                    if index == INDIRECT_SYMBOL_ABS || index == (INDIRECT_SYMBOL_LOCAL | INDIRECT_SYMBOL_ABS) {
                        continue;
                    }
                    if index == INDIRECT_SYMBOL_LOCAL {
                        add(slot, img_slide);
                    } else {
                        crate::mem::ocerz_st(slot, 8, symbol(index));
                    }
                }
            }
        }
    }
    OK
}

/// Port of C `weak_stream_enabled` (src/dyld.c:3134).
pub(super) fn weak_stream_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_WEAK_STREAM").is_none()))
}

/// Port of C `apply_classic_fixups` (src/dyld.c:3142): the fixups of an image without chained fixups.
///
/// # Safety
///
/// As [`apply_fixups`].
pub(super) unsafe fn apply_classic_fixups(img: *mut DynImage, cache: *mut Cache) -> i32 {
    G_ORD_IMG.store(core::ptr::null_mut(), Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if (*img).has_dyld_info == 0 {
            return apply_legacy_relocations(img, cache);
        }
        classic_rebase(img);
        let im = &*img;
        for (off, size, lazy, weak) in [
            (im.bind_off, im.bind_size, 0, 0),
            (im.weak_bind_off, im.weak_bind_size, 0, weak_stream_enabled()),
            (im.lazy_bind_off, im.lazy_bind_size, 1, 0),
        ] {
            if size != 0 {
                let p = im.slice.add(off as usize);
                classic_bind_stream(img, cache, p, p.add(size as usize), lazy, weak);
            }
        }
    }
    OK
}

/// C `DynFrame` (dyld.c:3128).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DynFrame {
    pub argc: u64,
    pub argv_arr: u64,
    pub envp_arr: u64,
    pub apple_arr: u64,
    pub progvars: u64,
    pub stack_top: u64,
    pub exit_stub: u64,
    pub exec_path: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(DynFrame, argc) == 0);
    assert!(core::mem::offset_of!(DynFrame, argv_arr) == 8);
    assert!(core::mem::offset_of!(DynFrame, envp_arr) == 16);
    assert!(core::mem::offset_of!(DynFrame, apple_arr) == 24);
    assert!(core::mem::offset_of!(DynFrame, progvars) == 32);
    assert!(core::mem::offset_of!(DynFrame, stack_top) == 40);
    assert!(core::mem::offset_of!(DynFrame, exit_stub) == 48);
    assert!(core::mem::offset_of!(DynFrame, exec_path) == 56);
    assert!(core::mem::size_of::<DynFrame>() == 64);
    assert!(core::mem::align_of::<DynFrame>() == 8);
};

impl Default for DynFrame {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `put_str` (src/dyld.c:3170): pushes a string below `*sp` in guest memory.
///
/// # Safety
///
/// `s` a C string; the memory below `*sp` mapped.
pub(super) unsafe fn put_str(sp: *mut u64, s: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let l = libc::strlen(s) + 1;
        *sp -= l as u64;
        core::ptr::copy_nonoverlapping(s, crate::mem::g2h(*sp).cast(), l);
        *sp
    }
}

/// Port of C `build_frame` (src/dyld.c:3178): the main thread's guest stack, strings and vectors.
///
/// # Safety
///
/// `path` a C string, `argv` `argc` C strings, `envp` null or a null-terminated array, `out` writable.
pub(super) unsafe fn build_frame(
    path: *const c_char,
    argc: i32,
    argv: *mut *mut c_char,
    envp: *mut *mut c_char,
    out: *mut DynFrame,
) -> i32 {
    use crate::mem::{ocerz_map_anywhere, ocerz_st};
    // SAFETY: per the contract.
    unsafe {
        let argc = argc.max(0) as usize;
        let mut envc = 0;
        while !envp.is_null() && !(*envp.add(envc)).is_null() {
            envc += 1;
        }
        let mut apple0 = b"executable_path=".to_vec();
        apple0.extend_from_slice(cstr_bytes(path));
        apple0.truncate(2047);
        apple0.push(0);
        let mut need = apple0.len() + 512;
        for i in 0..argc {
            need += libc::strlen(*argv.add(i)) + 1;
        }
        for i in 0..envc {
            need += libc::strlen(*envp.add(i)) + 1;
        }
        need += (argc + envc + 16) * 8 + 256;
        let mut aux_size = 1u64 << 20;
        if need as u64 + 65536 > aux_size {
            aux_size = (need as u64 + 65536 + 0x3fff) & !0x3fff;
        }
        let rw = libc::PROT_READ | libc::PROT_WRITE;
        let aux = ocerz_map_anywhere(aux_size, rw);
        let stack = ocerz_map_anywhere(DYN_STACK_SIZE, rw);
        if aux == 0 || stack == 0 {
            return ENOMEM;
        }
        crate::vm::vm_set_main_stack(stack, stack + DYN_STACK_SIZE);

        const EXIT_STUB: [u8; 9] = [0x89, 0xc7, 0xb8, 0x01, 0x00, 0x00, 0x02, 0x0f, 0x05];
        (*out).exit_stub = stack + DYN_STACK_SIZE - 64;
        core::ptr::copy_nonoverlapping(
            EXIT_STUB.as_ptr(),
            crate::mem::g2h((*out).exit_stub).cast(),
            EXIT_STUB.len(),
        );
        (*out).stack_top = ((*out).exit_stub - 256) & !0xf;

        let mut sp = aux + aux_size;
        let spp = &raw mut sp;
        let mut argv_g = vec![0u64; argc];
        for i in (0..argc).rev() {
            argv_g[i] = put_str(spp, *argv.add(i));
        }
        let mut envp_g = vec![0u64; envc];
        for i in (0..envc).rev() {
            envp_g[i] = put_str(spp, *envp.add(i));
        }
        let thbuf = format!("th_port=0x{:x}\0", mach_thread_self());
        let stkbuf = format!(
            "main_stack=0x{:x},0x{:x},0x{:x},0x{:x}\0",
            stack + DYN_STACK_SIZE,
            DYN_STACK_SIZE,
            0x4000,
            0x4000
        );
        let apple_g = [
            put_str(spp, apple0.as_ptr().cast()),
            put_str(spp, c"stack_guard=0x6f6365727a5f6700".as_ptr()),
            put_str(spp, c"ptr_munge=0xa3f1c2b4d5e60718".as_ptr()),
            put_str(spp, c"malloc_entropy=0x91827364a5b6c7d8,0x1f2e3d4c5b6a7988".as_ptr()),
            put_str(spp, stkbuf.as_ptr().cast()),
            put_str(spp, thbuf.as_ptr().cast()),
        ];
        (*out).exec_path = put_str(spp, path);

        sp &= !0xf;

        // Stores a null-terminated vector at `at`, returning the address after it.
        let vector = |at: u64, items: &[u64]| {
            for (i, &v) in items.iter().enumerate() {
                ocerz_st(at + i as u64 * 8, 8, v);
            }
            ocerz_st(at + items.len() as u64 * 8, 8, 0);
            at + (items.len() as u64 + 1) * 8
        };
        let vec_bytes = (argc + 1 + envc + 1 + apple_g.len() + 1) as u64 * 8;
        let argv_arr = (sp - vec_bytes) & !0xf;
        let envp_arr = vector(argv_arr, &argv_g);
        let apple_arr = vector(envp_arr, &envp_g);
        vector(apple_arr, &apple_g);

        let cells = (argv_arr - 8 * 8) & !0xf;
        let arg0 = cstr_bytes(*argv);
        let leaf =
            argv_g.first().copied().unwrap_or(0) + arg0.iter().rposition(|&c| c == b'/').map_or(0, |s| s + 1) as u64;
        ocerz_st(cells, 4, argc as u64);
        ocerz_st(cells + 8, 8, argv_arr);
        ocerz_st(cells + 16, 8, envp_arr);
        ocerz_st(cells + 24, 8, leaf);

        let pv = cells - 48;
        let main_mh = MAIN_MH.load(Relaxed);
        ocerz_st(
            pv,
            8,
            if main_mh != 0 {
                main_mh
            } else {
                crate::mem::ARENA_LO.load(Relaxed)
            },
        );
        ocerz_st(pv + 8, 8, cells);
        ocerz_st(pv + 16, 8, cells + 8);
        ocerz_st(pv + 24, 8, cells + 16);
        ocerz_st(pv + 32, 8, cells + 24);

        (*out).argc = argc as u64;
        (*out).argv_arr = argv_arr;
        (*out).envp_arr = envp_arr;
        (*out).apple_arr = apple_arr;
        (*out).progvars = pv;
    }
    OK
}

/// Port of C `find_dylib_init` (src/dyld.c:3283): the first initializer of the cache image whose path contains
/// `substr`.
///
/// # Safety
///
/// `cache` valid, `substr` a C string.
pub(super) unsafe fn find_dylib_init(cache: *mut Cache, substr: *const c_char) -> u64 {
    // SAFETY: per the contract; the cache is mapped.
    unsafe {
        let want = cstr_bytes(substr);
        for i in 0..(*cache).images_cnt {
            let mut path = core::ptr::null();
            let mh = crate::cache::cache_image_addr(cache, i, &raw mut path);
            if path.is_null() || !cstr_bytes(path).windows(want.len()).any(|w| w == want) {
                continue;
            }
            let Some(h) = guest_header(mh) else { continue };
            for (cmd, lc) in load_commands(h) {
                if cmd != LC_SEGMENT_64 {
                    continue;
                }
                for s in 0..rd32(lc.add(64)) as usize {
                    let sec = lc.add(72 + s * 80);
                    let ty = rd32(sec.add(64)) & 0xff;
                    let (sa, ssz) = (rd64(sec.add(32)), rd64(sec.add(40)));
                    let data = crate::mem::g2h(sa).cast::<u8>().cast_const();
                    if ty == 0x16 && ssz >= 4 {
                        return mh + u64::from(rd32(data));
                    }
                    if ty == 0x09 && ssz >= 8 {
                        return rd64(data);
                    }
                }
            }
            return 0;
        }
    }
    0
}

/// Port of C `depmap_hash` (src/dyld.c:3316).
///
/// # Safety
///
/// `s` a C string.
pub(super) unsafe fn depmap_hash(s: *const c_char) -> u32 {
    // SAFETY: per the contract.
    unsafe { symidx_hash(s) }
}

/// Port of C `dep_find` (src/dyld.c:3323): a cache image by its path, through cache.rs's index of them (the first image
/// of a path, as dyld takes), else an alias.
///
/// # Safety
///
/// `cache` null or valid, `path` a C string.
pub(super) unsafe fn dep_find(cache: *mut Cache, path: *const c_char) -> u64 {
    if cache.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let mh = crate::cache::cache_image_of_path(cache, path, core::ptr::null_mut());
        if mh != 0 {
            mh
        } else {
            crate::cache::cache_find_alias(cache, path)
        }
    }
}

/// Port of C `dep_mh` (src/dyld.c:3331): the header of the image a load command's `path` names.
///
/// # Safety
///
/// As [`dep_find`].
pub(super) unsafe fn dep_mh(cache: *mut Cache, path: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let mh = dep_find(cache, path);
        if mh != 0 {
            return mh;
        }
        let mut d = dimg_find_by_install_name(path);
        if d.is_null() {
            d = dimg_find_by_path(path);
        }
        if d.is_null() { 0 } else { (*d).load_base }
    }
}

/// Port of C `image_slide_d` (src/dyld.c:3346).
///
/// The slide of an image from its header: the segment that starts the file, or failing one, __TEXT.  An image of the
/// shared cache has no segment at file offset 0, since its __TEXT's offset is where it lies in the cache's file, and in
/// native mode such an image is mapped slid (cacheguest.rs).
pub(super) fn image_slide_d(mh: u64) -> i64 {
    let mut text_slide = 0;
    // SAFETY: callers pass the header of a mapped image.
    unsafe {
        for (_, s) in segments(crate::mem::g2h(mh).cast()) {
            let slide = (mh as i64).wrapping_sub(s.vmaddr as i64);
            if s.fileoff == 0 && s.filesize != 0 {
                return slide;
            }
            if s.segname.starts_with(b"__TEXT\0") {
                text_slide = slide;
            }
        }
    }
    text_slide
}

/// C `seg_ent` (dyld.c:3328).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SegEnt {
    pub lo: u64,
    pub hi: u64,
    pub mh: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(SegEnt, lo) == 0);
    assert!(core::mem::offset_of!(SegEnt, hi) == 8);
    assert!(core::mem::offset_of!(SegEnt, mh) == 16);
    assert!(core::mem::size_of::<SegEnt>() == 24);
    assert!(core::mem::align_of::<SegEnt>() == 8);
};

impl Default for SegEnt {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `SEG_MAX` (src/dyld.c:3329).
pub(super) const SEG_MAX: u64 = 32768u64;

/// C `static struct seg_ent[32768] g_segs` (src/dyld.c:3330).
pub(super) static G_SEGS: crate::util::RacyCell<[SegEnt; 32768]> =
    // SAFETY: all-zero bytes are a valid `[SegEnt; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_segs_n` (src/dyld.c:3331).
pub(super) static G_SEGS_N: AtomicI32 = AtomicI32::new(0);

/// C `static OcerzCache * g_segs_cache` (src/dyld.c:3332).
pub(super) static G_SEGS_CACHE: core::sync::atomic::AtomicPtr<Cache> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_segs_built` (src/dyld.c:3333).
pub(super) static G_SEGS_BUILT: AtomicI32 = AtomicI32::new(0);

/// Port of C `seg_cmp` (src/dyld.c:3369).
///
/// # Safety
///
/// Both point to a `SegEnt`.
pub(super) unsafe fn seg_cmp(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (x, y) = unsafe { ((*a.cast::<SegEnt>()).lo, (*b.cast::<SegEnt>()).lo) };
    x.cmp(&y) as i32
}

/// Port of C `build_segs` (src/dyld.c:3374): every segment of every cache image, sorted.
///
/// # Safety
///
/// `cache` valid; on the loading thread.
pub(super) unsafe fn build_segs(cache: *mut Cache) {
    let mut n = 0;
    // SAFETY: per the contract; the table is the loading thread's.
    unsafe {
        let table = &mut *G_SEGS.get();
        for i in 0..(*cache).images_cnt {
            let mut p = core::ptr::null();
            let mh = crate::cache::cache_image_addr(cache, i, &raw mut p);
            if mh == 0 {
                continue;
            }
            let Some(h) = guest_header(mh) else { continue };
            let slide = image_slide_d(mh) as u64;
            for (_, s) in segments(h) {
                if s.vmsize != 0 && n < table.len() {
                    let lo = s.vmaddr.wrapping_add(slide);
                    table[n] = SegEnt {
                        lo,
                        hi: lo + s.vmsize,
                        mh,
                    };
                    n += 1;
                }
            }
        }
        table[..n].sort_by_key(|e| e.lo);
    }
    G_SEGS_N.store(n as i32, Relaxed);
}

/// Port of C `seg_search` (src/dyld.c:3399): the segment of the sorted `segs` holding `addr`, or -1.
///
/// # Safety
///
/// `segs` holds `n` entries sorted by start.
pub(super) unsafe fn seg_search(segs: *const SegEnt, n: i32, addr: u64) -> i32 {
    if n <= 0 {
        return -1;
    }
    // SAFETY: per the contract.
    let segs = unsafe { core::slice::from_raw_parts(segs, n as usize) };
    match segs.partition_point(|e| e.lo <= addr).checked_sub(1) {
        Some(best) if addr < segs[best].hi => best as i32,
        _ => -1,
    }
}

/// Port of C `seg_index` (src/dyld.c:3409).
pub(super) fn seg_index(addr: u64) -> i32 {
    // SAFETY: the table holds G_SEGS_N sorted entries.
    unsafe { seg_search(G_SEGS.get().cast(), G_SEGS_N.load(Relaxed), addr) }
}

/// C `EAGER_MAX` (src/dyld.c:3382).
pub(super) const EAGER_MAX: u64 = 4096u64;

/// C `static uint64_t[4096] g_eager` (src/dyld.c:3383).
pub(super) static G_EAGER: crate::util::RacyCell<[u64; 4096]> =
    // SAFETY: all-zero bytes are a valid `[u64; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_eager_n` (src/dyld.c:3384).
pub(super) static G_EAGER_N: AtomicI32 = AtomicI32::new(0);

/// C `EAGER_SET` (src/dyld.c:3385).
pub(super) const EAGER_SET: u64 = EAGER_MAX * 2u64;

/// C `static uint64_t[8192] g_eager_set` (src/dyld.c:3386).
pub(super) static G_EAGER_SET: crate::util::RacyCell<[u64; 8192]> =
    // SAFETY: all-zero bytes are a valid `[u64; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_eager_set_n` (src/dyld.c:3387).
pub(super) static G_EAGER_SET_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `eager_slot` (src/dyld.c:3420).
pub(super) fn eager_slot(mh: u64) -> u32 {
    // SAFETY: the sets are the loading thread's.
    unsafe { set_slot(&*G_EAGER_SET.get(), mh) }
}

/// Port of C `eager_has` (src/dyld.c:3428).
pub(super) fn eager_has(mh: u64) -> i32 {
    let n = G_EAGER_N.load(Relaxed);
    // SAFETY: the sets are the loading thread's.
    unsafe {
        if G_EAGER_SET_N.load(Relaxed) != n {
            let set = &mut *G_EAGER_SET.get();
            set.fill(0);
            for &m in &(&*G_EAGER.get())[..n as usize] {
                let at = set_slot(set, m) as usize;
                set[at] = m;
            }
            G_EAGER_SET_N.store(n, Relaxed);
        }
        i32::from((&*G_EAGER_SET.get())[eager_slot(mh) as usize] == mh)
    }
}

/// Port of C `eager_add` (src/dyld.c:3438).
pub(super) fn eager_add(mh: u64) {
    let n = G_EAGER_N.load(Relaxed);
    if mh != 0 && eager_has(mh) == 0 && (n as u64) < EAGER_MAX {
        // SAFETY: the sets are the loading thread's.
        unsafe {
            (*G_EAGER.get())[n as usize] = mh;
            let at = eager_slot(mh) as usize;
            (*G_EAGER_SET.get())[at] = mh;
        }
        G_EAGER_N.store(n + 1, Relaxed);
        G_EAGER_SET_N.store(n + 1, Relaxed);
    }
}

/// C `static uint64_t[8192] g_delayed_set` (src/dyld.c:3420).
pub(super) static G_DELAYED_SET: crate::util::RacyCell<[u64; 8192]> =
    // SAFETY: all-zero bytes are a valid `[u64; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `delayed_slot` (src/dyld.c:3453).
///
/// Images a delayed-init link reaches from the eager set.  A pointer into one of them - a prebound GOT slot, say - does
/// not make it eager: dyld would not have initialized it either, and the client dlopens it before using it.
pub(super) fn delayed_slot(mh: u64) -> u32 {
    // SAFETY: the sets are the loading thread's.
    unsafe { set_slot(&*G_DELAYED_SET.get(), mh) }
}

/// C `static struct seg_ent[32768] g_esegs` (src/dyld.c:3436).
pub(super) static G_ESEGS: crate::util::RacyCell<[SegEnt; 32768]> =
    // SAFETY: all-zero bytes are a valid `[SegEnt; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_esegs_n` (src/dyld.c:3437).
pub(super) static G_ESEGS_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_esegs_of` (src/dyld.c:3437).
pub(super) static G_ESEGS_OF: AtomicI32 = AtomicI32::new(-1);

/// Port of C `eseg_index` (src/dyld.c:3470).
///
/// The segments of the eager images alone, which is where nearly every pointer scan_uses reads leads; it searches them
/// first, and g_segs - every segment of all 3,900 cache images, whose headers it takes 4 ms to read - only for a pointer
/// that leads elsewhere.  Rebuilt when the set has grown since.
pub(super) fn eseg_index(addr: u64) -> i32 {
    let eager_n = G_EAGER_N.load(Relaxed);
    // SAFETY: the tables are the loading thread's, the eager images mapped.
    unsafe {
        if G_ESEGS_OF.load(Relaxed) != eager_n {
            let table = &mut *G_ESEGS.get();
            let mut n = 0;
            for &mh in &(&*G_EAGER.get())[..eager_n as usize] {
                let Some(h) = guest_header(mh) else { continue };
                let slide = image_slide_d(mh) as u64;
                for (_, s) in segments(h) {
                    if s.vmsize == 0 || n >= table.len() || s.segname.starts_with(b"__LINKEDIT\0") {
                        continue;
                    }
                    let lo = s.vmaddr.wrapping_add(slide);
                    table[n] = SegEnt {
                        lo,
                        hi: lo + s.vmsize,
                        mh,
                    };
                    n += 1;
                }
            }
            table[..n].sort_by_key(|e| e.lo);
            G_ESEGS_N.store(n as i32, Relaxed);
            G_ESEGS_OF.store(eager_n, Relaxed);
        }
        seg_search(G_ESEGS.get().cast(), G_ESEGS_N.load(Relaxed), addr)
    }
}

/// Port of C `scan_uses` (src/dyld.c:3494): adds to the eager set the images that `mh`'s pointers lead into.
pub(super) fn scan_uses(mh: u64) {
    let slide = image_slide_d(mh) as u64;
    // SAFETY: `mh` is a mapped image; the segment tables are the loading thread's.
    unsafe {
        for (lc, s) in segments(crate::mem::g2h(mh).cast()) {
            for j in 0..s.nsects as usize {
                let sc = lc.add(72 + j * 80);
                if !pointer_section(rd32(sc.add(64)), core::slice::from_raw_parts(sc, 16)) {
                    continue;
                }
                let a = rd64(sc.add(32)).wrapping_add(slide);
                let e = a + rd64(sc.add(40));
                let (mut last_lo, mut last_hi) = (1u64, 0u64);
                let mut pp = a;
                while pp + 8 <= e {
                    let v = rd64(crate::mem::g2h(pp).cast());
                    pp += 8;
                    if v >= last_lo && v < last_hi {
                        continue;
                    }
                    let ea = eseg_index(v);
                    if ea >= 0 {
                        let seg = (&*G_ESEGS.get())[ea as usize];
                        (last_lo, last_hi) = (seg.lo, seg.hi);
                        continue;
                    }
                    if G_SEGS_BUILT.load(Relaxed) == 0 {
                        build_segs(G_SEGS_CACHE.load(Relaxed));
                        G_SEGS_BUILT.store(1, Relaxed);
                    }
                    let at = seg_index(v);
                    if at < 0 {
                        continue;
                    }
                    let seg = (&*G_SEGS.get())[at as usize];
                    (last_lo, last_hi) = (seg.lo, seg.hi);
                    if seg.mh != mh && (&*G_DELAYED_SET.get())[delayed_slot(seg.mh) as usize] != seg.mh {
                        eager_add(seg.mh);
                    }
                }
            }
        }
    }
}

/// C `UNRES_MAX` (src/dyld.c:3533).
pub(super) const UNRES_MAX: u64 = 256u64;

/// C `static uint64_t[256] g_unres` (src/dyld.c:3534).
pub(super) static G_UNRES: crate::util::RacyCell<[u64; 256]> =
    // SAFETY: all-zero bytes are a valid `[u64; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_unres_n` (src/dyld.c:3535).
pub(super) static G_UNRES_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `dylib_lc_is_weak` (src/dyld.c:3555).
///
/// # Safety
///
/// `lc` a whole dylib load command.
pub(super) unsafe fn dylib_lc_is_weak(lc: *const u8) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if rd32(lc) == DYLIB_WEAK {
            return 1;
        }
        // DYLIB_USE_WEAK_LINK
        i32::from(rd32(lc) == DYLIB_LOAD && dylib_use_flags(lc).is_some_and(|f| f & 0x1 != 0))
    }
}

/// Port of C `scan_needed` (src/dyld.c:3563).
///
/// # Safety
///
/// `cache` valid; on the loading thread.
pub(super) unsafe fn scan_needed(cache: *mut Cache, mh: u64) -> i32 {
    // SAFETY: per the contract.
    if cached!(bool, getenv(c"OCERZ_SCAN_ALL_USES").is_some())
        // SAFETY: the process's cache, not null.
        || unsafe { crate::cache::cache_has_image(cache, mh) } == 0
    {
        return 1;
    }
    // SAFETY: the list is the loading thread's.
    let unres = unsafe { &(&*G_UNRES.get())[..G_UNRES_N.load(Relaxed) as usize] };
    i32::from(unres.contains(&mh))
}

/// Port of C `eager_add_direct_deps` (src/dyld.c:3575).
///
/// Cache images with a link this could not resolve are noted.  The pointer scan is for links the walk did not follow: a
/// cache image whose links all resolved was bound by the cache builder to those images and no others, so its pointers
/// lead nowhere the walk has not been (but into delayed-init images, which stay out).  Scanning every cache image read
/// 830,000 pointers for a program that links only CoreFoundation, 22 ms of each launch, and in CoreFoundation,
/// Foundation, AppKit and Swift programs found nothing.  Weak links to images the system does not have (libobjc-env,
/// for one) do not count.  OCERZ_SCAN_ALL_USES=1 scans every image again.
///
/// # Safety
///
/// `cache` valid, `mh` a mapped image; on the loading thread.
pub(super) unsafe fn eager_add_direct_deps(cache: *mut Cache, mh: u64) {
    // SAFETY: per the contract.
    unsafe {
        let Some(h) = guest_header(mh) else { return };
        for (cmd, lc) in load_commands(h) {
            if !links_image(cmd) {
                continue;
            }
            let Some(path) = dylib_path(lc) else { continue };
            let dmh = dep_mh(cache, path);
            let delayed = crate::dyldapi::dylib_dep_delayed(lc) != 0;
            let n = G_UNRES_N.load(Relaxed) as usize;
            let unres = &mut *G_UNRES.get();
            if dmh == 0 && dylib_lc_is_weak(lc) == 0 && !delayed && n < unres.len() && (n == 0 || unres[n - 1] != mh) {
                unres[n] = mh;
                G_UNRES_N.store(n as i32 + 1, Relaxed);
            }
            if !delayed {
                eager_add(dmh);
            } else if dmh != 0 {
                let at = delayed_slot(dmh) as usize;
                (*G_DELAYED_SET.get())[at] = dmh;
            }
        }
    }
}

/// Port of C `is_libsystem_path` (src/dyld.c:3600).
///
/// # Safety
///
/// `p` a C string.
pub(super) unsafe fn is_libsystem_path(p: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let p = unsafe { cstr_bytes(p) };
    i32::from(p.windows(16).any(|w| w == b"/usr/lib/system/") || p == b"/usr/lib/libSystem.B.dylib")
}

/// Port of C `closure_links_cf` (src/dyld.c:3606).
///
/// # Safety
///
/// `cache` null or valid; on the loading thread.
pub(super) unsafe fn closure_links_cf(cache: *mut Cache, main_mh: u64) -> i32 {
    const FRAMEWORKS: [&[u8]; 3] = [
        b"/CoreFoundation.framework/",
        b"/Foundation.framework/",
        b"/AppKit.framework/",
    ];
    let mut seen = Vec::new();
    if main_mh != 0 {
        seen.push(main_mh);
    }
    let mut i = 0;
    // SAFETY: per the contract.
    unsafe {
        while i < seen.len() {
            let h = guest_header(seen[i]);
            i += 1;
            let Some(h) = h else { continue };
            for (cmd, lc) in load_commands(h) {
                if !links_image(cmd) {
                    continue;
                }
                let Some(dp) = dylib_path(lc) else { continue };
                let path = cstr_bytes(dp);
                if FRAMEWORKS.iter().any(|f| path.windows(f.len()).any(|w| w == *f)) {
                    return 1;
                }
                if is_libsystem_path(dp) != 0 {
                    continue;
                }
                let dmh = dep_mh(cache, dp);
                if dmh != 0 && (seen.len() as u64) < EAGER_MAX && !seen.contains(&dmh) {
                    seen.push(dmh);
                }
            }
        }
    }
    0
}

/// Port of C `compute_eager_set` (src/dyld.c:3648): the images to initialize before main.
///
/// # Safety
///
/// `cache` valid, `main_mh` a mapped image or 0; on the loading thread.
pub(super) unsafe fn compute_eager_set(cache: *mut Cache, main_mh: u64) {
    G_SEGS_CACHE.store(cache, Relaxed);
    G_SEGS_BUILT.store(0, Relaxed);
    G_ESEGS_OF.store(-1, Relaxed);
    G_UNRES_N.store(0, Relaxed);
    G_EAGER_N.store(0, Relaxed);
    eager_add(main_mh);
    let at = |i: usize| {
        // SAFETY: entries below the count are set.
        unsafe { (&*G_EAGER.get())[i] }
    };
    // SAFETY: per the contract.
    unsafe {
        eager_add_direct_deps(cache, main_mh);
        for i in 0..(*cache).images_cnt {
            let mut p = core::ptr::null();
            let mh = crate::cache::cache_image_addr(cache, i, &raw mut p);
            if mh != 0 && !p.is_null() && is_libsystem_path(p) != 0 {
                eager_add(mh);
            }
        }
        let root_n = G_EAGER_N.load(Relaxed);
        (*G_DELAYED_SET.get()).fill(0);
        // every image's links before any pointer scan, so the delayed set is known when it runs
        let (mut i, mut s) = (0, 0);
        while s < G_EAGER_N.load(Relaxed) as usize {
            while i < G_EAGER_N.load(Relaxed) as usize {
                eager_add_direct_deps(cache, at(i));
                i += 1;
            }
            if scan_needed(cache, at(s)) != 0 {
                scan_uses(at(s));
            }
            s += 1;
        }
        if getenv(c"OCERZ_INITLOG").is_some() {
            diag!(
                "dynamic: eager init set: root={root_n} eager={} (of closure)\n",
                G_EAGER_N.load(Relaxed)
            );
        }
    }
}

/// C `TLV_REG_MAX` (src/dyld.c:3662).
pub(super) const TLV_REG_MAX: u64 = 4096u64;

/// C `static uint64_t[4096] g_tlv_registered` (src/dyld.c:3663).
pub(super) static G_TLV_REGISTERED: crate::util::RacyCell<[u64; 4096]> =
    // SAFETY: all-zero bytes are a valid `[u64; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_tlv_registered_n` (src/dyld.c:3664).
pub(super) static G_TLV_REGISTERED_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `tlv_is_registered` (src/dyld.c:3681).
pub(super) fn tlv_is_registered(mh: u64) -> i32 {
    // SAFETY: the list is the loading thread's.
    let list = unsafe { &(&*G_TLV_REGISTERED.get())[..G_TLV_REGISTERED_N.load(Relaxed) as usize] };
    i32::from(list.contains(&mh))
}

/// C `TlvSections` (dyld.c:3674).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TlvSections {
    pub descs: u64,
    pub descs_size: u64,
    pub tmpl: u64,
    pub block_size: u64,
    pub has_data: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(TlvSections, descs) == 0);
    assert!(core::mem::offset_of!(TlvSections, descs_size) == 8);
    assert!(core::mem::offset_of!(TlvSections, tmpl) == 16);
    assert!(core::mem::offset_of!(TlvSections, block_size) == 24);
    assert!(core::mem::offset_of!(TlvSections, has_data) == 32);
    assert!(core::mem::size_of::<TlvSections>() == 40);
    assert!(core::mem::align_of::<TlvSections>() == 8);
};

impl Default for TlvSections {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `tlv_find_sections` (src/dyld.c:3697): the thread-local descriptors and initial image of `mh`.
///
/// # Safety
///
/// `mh` a mapped image, `ts` writable.
pub(super) unsafe fn tlv_find_sections(mh: u64, ts: *mut TlvSections) -> i32 {
    let (mut vars_addr, mut vars_size) = (0u64, 0u64);
    let (mut tmpl_lo, mut tmpl_hi, mut data_lo) = (u64::MAX, 0u64, u64::MAX);
    // SAFETY: per the contract.
    unsafe {
        let Some(h) = guest_header(mh) else { return 0 };
        let slide = image_slide_d(mh) as u64;
        for (lc, s) in segments(h) {
            for k in 0..s.nsects as usize {
                let sec = lc.add(72 + k * 80);
                let ty = rd32(sec.add(64)) & 0xff;
                let (sa, ssz) = (rd64(sec.add(32)), rd64(sec.add(40)));
                if ty == 0x13 {
                    (vars_addr, vars_size) = (sa, ssz);
                } else if ty == 0x11 || ty == 0x12 {
                    tmpl_lo = tmpl_lo.min(sa);
                    tmpl_hi = tmpl_hi.max(sa + ssz);
                    if ty == 0x11 {
                        data_lo = data_lo.min(sa);
                    }
                }
            }
        }
        ts.write(TlvSections {
            descs: vars_addr.wrapping_add(slide),
            descs_size: if vars_addr != 0 { vars_size } else { 0 },
            tmpl: tmpl_lo.wrapping_add(slide),
            block_size: tmpl_hi.saturating_sub(tmpl_lo),
            has_data: i32::from(data_lo != u64::MAX),
        });
    }
    1
}

/// Port of C `tlv_pack_descriptors` (src/dyld.c:3739): rewrites each descriptor to (thunk, key, offset, template
/// delta, block size).
///
/// # Safety
///
/// `ts` describes the writable descriptors of a mapped image.
pub(super) unsafe fn tlv_pack_descriptors(ts: *const TlvSections, thunk: u64, key: u32) {
    use crate::mem::{ld, ocerz_st};
    // SAFETY: per the contract.
    let ts = unsafe { &*ts };
    let mut off = 0;
    while off + 24 <= ts.descs_size {
        let desc = ts.descs + off;
        off += 24;
        let packed_off = ld(desc + 0xc, 4) as u32;
        let var_off = if packed_off != 0 {
            packed_off
        } else {
            ld(desc + 0x10, 8) as u32
        };
        let self_rel = if ts.has_data != 0 {
            ts.tmpl.wrapping_sub(desc + 0x10) as u32
        } else {
            0
        };
        if thunk != 0 {
            ocerz_st(desc, 8, thunk);
        }
        ocerz_st(desc + 8, 4, key.into());
        ocerz_st(desc + 0xc, 4, var_off.into());
        ocerz_st(desc + 0x10, 4, self_rel.into());
        ocerz_st(desc + 0x14, 4, ts.block_size);
    }
}

/// Port of C `ocerz_tlv_register_image` (src/dyld.c:3757): sets up an image's thread locals in cache mode, with a
/// pthread key of the guest's libpthread.
///
/// # Safety
///
/// `vm` valid, `cache` valid, `mh` 0 or a mapped image; on the main guest thread before main.
pub(super) unsafe fn tlv_register_image(vm: *mut Vm, cache: *mut Cache, mh: u64, stack_top: u64) {
    // SAFETY: per the contract.
    unsafe {
        if mh == 0 || tlv_is_registered(mh) != 0 {
            return;
        }
        let mut ts = TlvSections {
            descs: 0,
            descs_size: 0,
            tmpl: 0,
            block_size: 0,
            has_data: 0,
        };
        if tlv_find_sections(mh, &raw mut ts) == 0 {
            return;
        }
        tlv_note_registered(mh);
        if ts.descs_size < 24 {
            return;
        }
        let boot = crate::cache::cache_resolve(cache, c"__tlv_bootstrap".as_ptr());
        if boot == 0 {
            ocerz_log!("dynamic: TLV: __tlv_bootstrap unresolved, skipping mh={}\n", Hx(mh));
            return;
        }
        let tlv_get_addr = boot + 8;
        let keycreate = crate::cache::cache_resolve(cache, c"_pthread_key_create".as_ptr());
        if keycreate == 0 {
            ocerz_log!("dynamic: TLV: _pthread_key_create unresolved, skipping mh={}\n", Hx(mh));
            return;
        }
        let scratch = crate::mem::ocerz_map_anywhere(16, libc::PROT_READ | libc::PROT_WRITE);
        if scratch == 0 {
            return;
        }
        crate::mem::ocerz_st(scratch, 8, 0);
        let ka = [scratch, 0];
        let krc = crate::vm::vm_call(vm, keycreate, ka.as_ptr(), 2, stack_top);
        if (*vm).exited != 0 {
            return;
        }
        let key = crate::mem::ld(scratch, 4) as u32;
        if krc != 0 || !(0xa..=0x2ff).contains(&key) {
            ocerz_log!(
                "dynamic: TLV: pthread_key_create failed (rc={} key={}) mh={}\n",
                krc,
                key,
                Hx(mh)
            );
            return;
        }
        tlv_pack_descriptors(&raw const ts, tlv_get_addr, key);
        ocerz_log!(
            "dynamic: TLV: registered mh={} key={} block={} descs@{} size={}\n",
            Hx(mh),
            key,
            ts.block_size,
            Hx(ts.descs),
            ts.descs_size
        );
    }
}

/// C `NATIVE_TLV_KEYS` (src/dyld.c:3790).
pub(super) const NATIVE_TLV_KEYS: u64 = DYN_DIMG_MAX + 1u64;

/// C `NATIVE_TLV_TABLE_BYTES` (src/dyld.c:3791).
pub(super) const NATIVE_TLV_TABLE_BYTES: u64 = (NATIVE_TLV_KEYS + 1u64) * 8u64;

/// C `static uint32_t[2050] g_native_tlv_size` (src/dyld.c:3793).
pub(super) static G_NATIVE_TLV_SIZE: crate::util::RacyCell<[u32; 2050]> =
    // SAFETY: all-zero bytes are a valid `[u32; 2050]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `g_native_tlv_keys`: the last key given to a native thread-local block.
pub(super) static G_NATIVE_TLV_KEYS: AtomicU32 = AtomicU32::new(0);

/// Port of C `native_tlv_register_image` (src/dyld.c:3814).
pub(super) fn native_tlv_register_image(mh: u64) {
    if mh == 0 || tlv_is_registered(mh) != 0 {
        return;
    }
    let mut ts = TlvSections {
        descs: 0,
        descs_size: 0,
        tmpl: 0,
        block_size: 0,
        has_data: 0,
    };
    // SAFETY: the loaded images are mapped.
    if unsafe { tlv_find_sections(mh, &raw mut ts) } == 0 {
        return;
    }
    tlv_note_registered(mh);
    if ts.descs_size < 24 {
        return;
    }
    let key = G_NATIVE_TLV_KEYS.load(SeqCst) + 1;
    if u64::from(key) > NATIVE_TLV_KEYS {
        ocerz_log!("dynamic: TLV: no native key left for mh={}\n", Hx(mh));
        return;
    }
    // SAFETY: the table has a slot per key.
    unsafe { (*G_NATIVE_TLV_SIZE.get())[key as usize] = ts.block_size as u32 };
    G_NATIVE_TLV_KEYS.store(key, SeqCst);
    // SAFETY: the image's descriptors are writable while it is loaded.
    unsafe { tlv_pack_descriptors(&raw const ts, 0, key) };
    ocerz_log!(
        "dynamic: TLV: native mh={} key={} block={} descs@{} size={}\n",
        Hx(mh),
        key,
        ts.block_size,
        Hx(ts.descs),
        ts.descs_size
    );
}

/// Port of C `native_tlv_register_loaded` (src/dyld.c:3839).
pub(super) fn native_tlv_register_loaded(main_mh: u64) {
    native_tlv_register_image(main_mh);
    // SAFETY: the list is the loading thread's.
    for d in unsafe { dimg_ptrs() } {
        // SAFETY: a live image.
        native_tlv_register_image(unsafe { (*d).load_base });
    }
}

/// Port of C `native_tlv_first_touch` (src/dyld.c:3846): the calling thread's block of a key, made and filled.
pub(super) fn native_tlv_first_touch(gs_base: u64, desc: u64, key: u32, off: u32, size: u32) -> u64 {
    use crate::mem::{g2h, ld, ocerz_map_anywhere, ocerz_st};
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    // SAFETY: the table has a slot per key.
    if key > G_NATIVE_TLV_KEYS.load(SeqCst) || size != unsafe { (&*G_NATIVE_TLV_SIZE.get())[key as usize] } {
        ocerz_log!(
            "dynamic: TLV: descriptor {} names key {} with a {}-byte block, which no registered image has\n",
            Hx(desc),
            key,
            size
        );
        return 0;
    }
    let slot = gs_base + crate::dyld::TLV_TABLE_SLOT;
    let mut table = ld(slot, 8);
    if table == 0 {
        table = ocerz_map_anywhere(NATIVE_TLV_TABLE_BYTES, rw);
        if table == 0 {
            ocerz_log!(
                "dynamic: TLV: no guest memory for the thread table of gs={}\n",
                Hx(gs_base)
            );
            return 0;
        }
        ocerz_st(slot, 8, table);
    }
    let block = ocerz_map_anywhere(size.into(), rw);
    if block == 0 {
        ocerz_log!(
            "dynamic: TLV: no guest memory for a {}-byte block of key {}\n",
            size,
            key
        );
        return 0;
    }
    // SAFETY: the descriptor's template is in its mapped image, the block just mapped.
    unsafe {
        let delta = rd32(g2h(desc + 0x10).cast()) as i32;
        if delta != 0 {
            let from = g2h((desc + 0x10).wrapping_add(i64::from(delta) as u64));
            core::ptr::copy_nonoverlapping(from.cast::<u8>(), g2h(block).cast::<u8>(), size as usize);
        }
    }
    ocerz_st(table + u64::from(key) * 8, 8, block);
    block + u64::from(off)
}

/// Port of C `ocerz_tlv_address` (src/dyld.c:3880): the calling thread's address of a native-mode thread local.
///
/// # Safety
///
/// `cpu` the calling thread's; `desc` a packed descriptor.
pub unsafe fn tlv_address(cpu: *mut Cpu, desc: u64) -> u64 {
    // SAFETY: per the contract.
    let (key, off, size, gs_base) = unsafe {
        let d = crate::mem::g2h(desc).cast::<u8>();
        (rd32(d.add(8)), rd32(d.add(0xc)), rd32(d.add(0x14)), (*cpu).gs_base)
    };
    if key == 0 || u64::from(key) > NATIVE_TLV_KEYS || size == 0 || off > size || gs_base == 0 {
        return 0;
    }
    let table = crate::mem::ld(gs_base + crate::dyld::TLV_TABLE_SLOT, 8);
    let block = if table != 0 {
        crate::mem::ld(table + u64::from(key) * 8, 8)
    } else {
        0
    };
    if block != 0 {
        return block + u64::from(off);
    }
    native_tlv_first_touch(gs_base, desc, key, off, size)
}

/// Port of C `ocerz_tlv_release_thread` (src/dyld.c:3897).
pub fn tlv_release_thread(gs_base: u64) {
    use crate::mem::{ld, ocerz_st, unmap};
    if crate::globals::MODE.load(Relaxed) != crate::mode::MODE_NATIVE as i32 || gs_base == 0 {
        return;
    }
    let slot = gs_base + crate::dyld::TLV_TABLE_SLOT;
    let table = ld(slot, 8);
    if table == 0 {
        return;
    }
    ocerz_st(slot, 8, 0);
    let keys = u64::from(G_NATIVE_TLV_KEYS.load(SeqCst)).min(NATIVE_TLV_KEYS);
    for key in 1..=keys {
        let block = ld(table + key * 8, 8);
        // SAFETY: the table has a slot per key.
        let size = unsafe { (&*G_NATIVE_TLV_SIZE.get())[key as usize] };
        if block != 0 && size != 0 {
            unmap(block, size.into());
        }
    }
    unmap(table, NATIVE_TLV_TABLE_BYTES);
}

/// Port of C `ocerz_tlv_register_closure` (src/dyld.c:3915).
///
/// # Safety
///
/// As [`tlv_register_image`].
pub(super) unsafe fn tlv_register_closure(vm: *mut Vm, cache: *mut Cache, main_mh: u64, stack_top: u64) {
    // SAFETY: per the contract.
    unsafe {
        tlv_register_image(vm, cache, main_mh, stack_top);
        let mut i = 0;
        while i < G_EAGER_N.load(Relaxed) as usize && (*vm).exited == 0 {
            tlv_register_image(vm, cache, (&*G_EAGER.get())[i], stack_top);
            i += 1;
        }
        for d in dimg_ptrs() {
            if (*vm).exited != 0 {
                break;
            }
            if (*d).load_base != 0 {
                tlv_register_image(vm, cache, (*d).load_base, stack_top);
            }
        }
    }
}

/// Port of C `image_id_name` (src/dyld.c:3924): the LC_ID_DYLIB name of the image at `mh`, or null.
///
/// # Safety
///
/// `mh` a mapped image.
pub(super) unsafe fn image_id_name(mh: u64) -> *const c_char {
    // SAFETY: per the contract.
    unsafe {
        let Some(h) = guest_header(mh) else {
            return core::ptr::null();
        };
        load_commands(h)
            .filter(|c| c.0 == LC_ID_DYLIB)
            .find_map(|(_, lc)| dylib_path(lc))
            .unwrap_or(core::ptr::null())
    }
}

/// C `static int g_init_dlopen_restricted` (src/dyld.c:3921).
pub(super) static G_INIT_DLOPEN_RESTRICTED: AtomicI32 = AtomicI32::new(0);

/// C `static int g_foundation_inited` (src/dyld.c:3922).
pub(super) static G_FOUNDATION_INITED: AtomicI32 = AtomicI32::new(0);

/// Port of C `image_is_objc_core` (src/dyld.c:3943).
pub(super) fn image_is_objc_core(mh: u64) -> i32 {
    image_id_has(
        mh,
        &[
            b"/Foundation.framework/",
            b"/CoreFoundation.framework/",
            b"/libobjc.A.dylib",
        ],
    )
}

/// Port of C `image_is_foundation` (src/dyld.c:3950).
pub(super) fn image_is_foundation(mh: u64) -> i32 {
    image_id_has(mh, &[b"/Foundation.framework/"])
}

/// Port of C `run_image_inits` (src/dyld.c:3956): runs one image's initializers.
///
/// # Safety
///
/// `vm` valid, `mh` a mapped image, `ia` the five initializer arguments; on a guest thread.
pub(super) unsafe fn run_image_inits(vm: *mut Vm, mh: u64, ia: *const u64, stack_top: u64) {
    // SAFETY: per the contract.
    unsafe {
        let h = crate::mem::g2h(mh).cast::<u8>().cast_const();
        let slide = image_slide_d(mh) as u64;
        if let Some(e) = getenv(c"OCERZ_INITSCAN")
            && (e.to_bytes().first() == Some(&b'*') || libc::strtoull(e.as_ptr(), core::ptr::null_mut(), 0) == mh)
        {
            init_scan_dump(h, mh);
        }
        let initlog = getenv(c"OCERZ_INITLOG").is_some();
        // Runs `func`; false once the guest has exited.
        let run = |func: u64| {
            if initlog {
                diag!("INIT mh={} fn={}\n", Hx(mh), Hx(func));
            }
            crate::vm::vm_call(vm, func, ia, 5, stack_top);
            (*vm).exited == 0
        };
        for (lc, seg) in segments(h) {
            for s in 0..seg.nsects as usize {
                let sec = lc.add(72 + s * 80);
                let ty = rd32(sec.add(64)) & 0xff;
                let sa = rd64(sec.add(32)).wrapping_add(slide);
                let ssz = rd64(sec.add(40));
                if ty == 0x16 {
                    let mut o = 0;
                    while o + 4 <= ssz {
                        if !run(mh + u64::from(rd32(crate::mem::g2h(sa + o).cast()))) {
                            return;
                        }
                        o += 4;
                    }
                } else if ty == 0x09 {
                    let mut o = 0;
                    while o + 8 <= ssz {
                        let func = rd64(crate::mem::g2h(sa + o).cast());
                        if func != 0 {
                            run(func);
                        }
                        if (*vm).exited != 0 {
                            return;
                        }
                        o += 8;
                    }
                }
            }
        }
        if image_is_foundation(mh) != 0 {
            if G_FOUNDATION_INITED.load(Relaxed) == 0 && getenv(c"OCERZ_INITTRACE").is_some() {
                diag!("ocerz: FOUNDATION-INITED mh={}\n", Hx(mh));
            }
            G_FOUNDATION_INITED.store(1, Relaxed);
        }
    }
}

/// C `INIT_VISITED_MAX` (src/dyld.c:4006).
pub(super) const INIT_VISITED_MAX: u64 = 8192u64;

/// C `static uint64_t[8192] g_init_visited` (src/dyld.c:4007).
pub(super) static G_INIT_VISITED: crate::util::RacyCell<[u64; 8192]> =
    // SAFETY: all-zero bytes are a valid `[u64; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[8192] g_init_gen` (src/dyld.c:4008).
pub(super) static G_INIT_GEN: crate::util::RacyCell<[u32; 8192]> =
    // SAFETY: all-zero bytes are a valid `[u32; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[8192] g_init_done` (src/dyld.c:4009).
pub(super) static G_INIT_DONE: crate::util::RacyCell<[u8; 8192]> =
    // SAFETY: all-zero bytes are a valid `[u8; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[8192] g_load_done` (src/dyld.c:4010).
pub(super) static G_LOAD_DONE: crate::util::RacyCell<[u8; 8192]> =
    // SAFETY: all-zero bytes are a valid `[u8; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint8_t[8192] g_init_being` (src/dyld.c:4011).
pub(super) static G_INIT_BEING: crate::util::RacyCell<[u8; 8192]> =
    // SAFETY: all-zero bytes are a valid `[u8; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_init_visited_n` (src/dyld.c:4012).
pub(super) static G_INIT_VISITED_N: AtomicI32 = AtomicI32::new(0);

/// C `static uint32_t g_init_cur_gen` (src/dyld.c:4013).
pub(super) static G_INIT_CUR_GEN: AtomicU32 = AtomicU32::new(0);

/// C `static int g_init_force` (src/dyld.c:4014).
pub(super) static G_INIT_FORCE: AtomicI32 = AtomicI32::new(0);

/// C `static int g_init_collect_depth` (src/dyld.c:4015).
pub(super) static G_INIT_COLLECT_DEPTH: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t g_libsys_mh` (src/dyld.c:4016).
pub(super) static G_LIBSYS_MH: AtomicU64 = AtomicU64::new(0);

/// Port of C `init_mark` (src/dyld.c:4034): the index of `mh` in the visited table, adding it; -1 when full.
pub(super) fn init_mark(mh: u64) -> i32 {
    let n = G_INIT_VISITED_N.load(Relaxed) as usize;
    // SAFETY: the tables are the initializing thread's.
    unsafe {
        let visited = &mut *G_INIT_VISITED.get();
        if let Some(i) = visited[..n].iter().position(|&m| m == mh) {
            return i as i32;
        }
        if n >= visited.len() {
            return -1;
        }
        visited[n] = mh;
        (*G_INIT_GEN.get())[n] = 0;
        (*G_INIT_DONE.get())[n] = 0;
        (*G_INIT_BEING.get())[n] = 0;
    }
    G_INIT_VISITED_N.store(n as i32 + 1, Relaxed);
    n as i32
}

/// Port of C `init_is_done` (src/dyld.c:4050).
pub(super) fn init_is_done(mh: u64) -> i32 {
    let n = G_INIT_VISITED_N.load(Relaxed) as usize;
    // SAFETY: the tables are the initializing thread's.
    unsafe {
        (&*G_INIT_VISITED.get())[..n]
            .iter()
            .position(|&m| m == mh)
            .map_or(0, |i| i32::from((&*G_INIT_DONE.get())[i]))
    }
}

/// Port of C `is_umbrella_path` (src/dyld.c:4058).
///
/// # Safety
///
/// `p` null or a C string.
pub(super) unsafe fn is_umbrella_path(p: *const c_char) -> i32 {
    // SAFETY: per the contract.
    i32::from(unsafe { cstr_bytes(p) }.starts_with(b"/usr/lib/system/"))
}

/// Port of C `init_mark_done_closure` (src/dyld.c:4063): marks `mh` and the libsystem images it links as initialized.
///
/// # Safety
///
/// `cache` valid, `mh` 0 or a mapped image.
pub(super) unsafe fn init_mark_done_closure(cache: *mut Cache, mh: u64) {
    if mh == 0 {
        return;
    }
    let idx = init_mark(mh);
    if idx < 0 {
        return;
    }
    let idx = idx as usize;
    // SAFETY: per the contract.
    unsafe {
        if (&*G_INIT_DONE.get())[idx] != 0 || (&*G_INIT_BEING.get())[idx] != 0 {
            return;
        }
        (*G_INIT_BEING.get())[idx] = 1;
        if let Some(h) = guest_header(mh) {
            for (cmd, lc) in load_commands(h) {
                if !matches!(cmd, DYLIB_LOAD | DYLIB_WEAK | DYLIB_REEXPORT) {
                    continue;
                }
                let Some(dpath) = dylib_path(lc) else { continue };
                if is_umbrella_path(dpath) != 0 {
                    init_mark_done_closure(cache, dep_mh(cache, dpath));
                }
            }
        }
        (*G_INIT_BEING.get())[idx] = 0;
        (*G_INIT_DONE.get())[idx] = 1;
    }
}

/// Port of C `upward_init_enabled` (src/dyld.c:4090).
pub(super) fn upward_init_enabled() -> i32 {
    cached!(i32, i32::from(getenv(c"OCERZ_NO_UPWARD_INIT").is_none()))
}

/// Port of C `dlopen_upward_enabled` (src/dyld.c:4097).
pub(super) fn dlopen_upward_enabled() -> i32 {
    cached!(
        i32,
        i32::from(upward_init_enabled() != 0 && getenv(c"OCERZ_NO_DLOPEN_UPWARD").is_none())
    )
}

/// Port of C `dylib_lc_is_init_dep` (src/dyld.c:4104): whether initialization follows this load command.
///
/// # Safety
///
/// `lc` a whole load command.
pub(super) unsafe fn dylib_lc_is_init_dep(lc: *const u8) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let cmd = rd32(lc);
        if !matches!(cmd, DYLIB_LOAD | DYLIB_WEAK | DYLIB_REEXPORT) || crate::dyldapi::dylib_dep_delayed(lc) != 0 {
            return 0;
        }
        match dylib_use_flags(lc) {
            Some(f) if cmd != DYLIB_REEXPORT => i32::from(f & DYLIB_USE_UPWARD == 0),
            _ => 1,
        }
    }
}

/// Port of C `dylib_lc_is_upward_dep` (src/dyld.c:4117).
///
/// # Safety
///
/// `lc` a whole load command.
pub(super) unsafe fn dylib_lc_is_upward_dep(lc: *const u8) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let cmd = rd32(lc);
        if cmd == DYLIB_UPWARD {
            return 1;
        }
        if crate::dyldapi::dylib_dep_delayed(lc) != 0 {
            return 0;
        }
        i32::from(
            (cmd == DYLIB_LOAD || cmd == DYLIB_WEAK) && dylib_use_flags(lc).is_some_and(|f| f & DYLIB_USE_UPWARD != 0),
        )
    }
}

/// Port of C `init_collect` (src/dyld.c:4131): appends `mh`'s uninitialized closure to `list`, dependencies first.
///
/// # Safety
///
/// `cache` valid; `list` holds `cap` entries with `n` used.
pub(super) unsafe fn init_collect(cache: *mut Cache, mh: u64, list: *mut u64, n: *mut i32, cap: i32) {
    if mh == 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let Some(h) = guest_header(mh) else { return };
        let idx = init_mark(mh);
        if idx < 0 || (&*G_INIT_DONE.get())[idx as usize] != 0 || (&*G_INIT_BEING.get())[idx as usize] != 0 {
            return;
        }
        (*G_INIT_BEING.get())[idx as usize] = 1;
        for (_, lc) in load_commands(h) {
            if dylib_lc_is_init_dep(lc) != 0
                && let Some(path) = dylib_path(lc)
            {
                init_collect(cache, dep_mh(cache, path), list, n, cap);
            }
        }
        if *n < cap {
            *list.add(*n as usize) = mh;
            *n += 1;
        }
        if dlopen_upward_enabled() == 0 {
            return;
        }
        for (_, lc) in load_commands(h) {
            if dylib_lc_is_upward_dep(lc) != 0 {
                let umh = dylib_path(lc).map_or(0, |p| dep_mh(cache, p));
                if umh != 0 && image_is_objc_core(umh) != 0 {
                    init_collect(cache, umh, list, n, cap);
                }
            }
        }
    }
}

/// C `INIT_CLOSURE_CAP` (src/dyld.c:4152).
pub(super) const INIT_CLOSURE_CAP: u64 = 4096u64;

/// Port of C `init_closure` (src/dyld.c:4169): initializes `mh` and everything it needs that is not yet initialized.
///
/// # Safety
///
/// `vm` and `cache` valid, `ia` the five initializer arguments; on a guest thread.
pub(super) unsafe fn init_closure(vm: *mut Vm, cache: *mut Cache, mh: u64, ia: *const u64, stack_top: u64) {
    // SAFETY: per the contract.
    unsafe {
        if (*vm).exited != 0 || mh == 0 {
            return;
        }
        let mut list = vec![0u64; INIT_CLOSURE_CAP as usize];
        G_INIT_COLLECT_DEPTH.fetch_add(1, Relaxed);
        let mut n = 0;
        init_collect(cache, mh, list.as_mut_ptr(), &raw mut n, INIT_CLOSURE_CAP as i32);
        list.truncate(n as usize);
        for &m in &list {
            let idx = init_mark(m);
            if idx >= 0 {
                (*G_INIT_BEING.get())[idx as usize] = 0;
            }
        }
        for &m in &list {
            if (*vm).exited != 0 {
                break;
            }
            let idx = init_mark(m);
            if idx < 0 || (&*G_INIT_DONE.get())[idx as usize] != 0 {
                continue;
            }
            let idx = idx as usize;
            if G_INIT_DLOPEN_RESTRICTED.load(Relaxed) != 0 && image_is_objc_core(m) == 0 {
                if getenv(c"OCERZ_INITTRACE").is_some() {
                    diag!("INITCLOSURE skip-restricted mh={}\n", Hx(m));
                }
                continue;
            }
            if getenv(c"OCERZ_INITTRACE").is_some() {
                let id = image_id_name(m);
                diag!(
                    "INITCLOSURE[{}] run mh={} {}\n",
                    std::process::id(),
                    Hx(m),
                    if id.is_null() {
                        "?".into()
                    } else {
                        String::from_utf8_lossy(cstr_bytes(id))
                    }
                );
            }
            let prev_tol = crate::vm::INIT_TOLERANT.load(Relaxed);
            crate::vm::INIT_TOLERANT.store(1, Relaxed);
            if (&*G_LOAD_DONE.get())[idx] == 0 && getenv(c"OCERZ_NO_CLOSURE_LOADS").is_none() {
                crate::dyldapi::dyldapi_run_image_loads(vm, m, stack_top);
                (*G_LOAD_DONE.get())[idx] = 1;
                if (*vm).exited != 0 {
                    crate::vm::INIT_TOLERANT.store(prev_tol, Relaxed);
                    break;
                }
            }
            run_image_inits(vm, m, ia, stack_top);
            crate::vm::INIT_TOLERANT.store(prev_tol, Relaxed);
            (*G_INIT_DONE.get())[idx] = 1;
        }
        G_INIT_COLLECT_DEPTH.fetch_sub(1, Relaxed);
    }
}

/// C `InitUpward` (dyld.c:4206).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InitUpward {
    pub mh: *mut u64,
    pub n: i32,
    pub cap: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(InitUpward, mh) == 0);
    assert!(core::mem::offset_of!(InitUpward, n) == 8);
    assert!(core::mem::offset_of!(InitUpward, cap) == 12);
    assert!(core::mem::size_of::<InitUpward>() == 16);
    assert!(core::mem::align_of::<InitUpward>() == 8);
};

impl Default for InitUpward {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `init_upward_add` (src/dyld.c:4231).
///
/// # Safety
///
/// `up` null or valid.
pub(super) unsafe fn init_upward_add(up: *mut InitUpward, mh: u64) {
    if up.is_null() || mh == 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let u = &mut *up;
        if (0..u.n as usize).any(|i| *u.mh.add(i) == mh) {
            return;
        }
        if u.n == u.cap {
            let cap = if u.cap != 0 { u.cap * 2 } else { 64 };
            let p = libc::realloc(u.mh.cast(), size_of::<u64>() * cap as usize).cast::<u64>();
            if p.is_null() {
                return;
            }
            u.mh = p;
            u.cap = cap;
        }
        *u.mh.add(u.n as usize) = mh;
        u.n += 1;
    }
}

/// Port of C `run_init_phase` (src/dyld.c:4247): initializes `mh`'s dependencies, then `mh` when it is eager; upward
/// links are collected in `up` for afterwards.
///
/// # Safety
///
/// As [`init_closure`]; `up` null or valid.
pub(super) unsafe fn run_init_phase(
    vm: *mut Vm,
    cache: *mut Cache,
    mh: u64,
    ia: *const u64,
    stack_top: u64,
    skip_mh: u64,
    up: *mut InitUpward,
) {
    // SAFETY: per the contract.
    unsafe {
        if (*vm).exited != 0 || mh == 0 {
            return;
        }
        let Some(h) = guest_header(mh) else { return };
        let idx = init_mark(mh);
        let trace = getenv(c"OCERZ_INITTRACE").is_some();
        let edge = getenv(c"OCERZ_INITEDGE").is_some();
        let cur = G_INIT_CUR_GEN.load(Relaxed);
        if idx >= 0 {
            let at = idx as usize;
            let (done, seen_gen) = ((&*G_INIT_DONE.get())[at], (&*G_INIT_GEN.get())[at]);
            if done != 0 || seen_gen == cur {
                if trace {
                    diag!("INITTRACE skip mh={} done={done} gen={seen_gen} cur={cur}\n", Hx(mh));
                }
                return;
            }
            (*G_INIT_GEN.get())[at] = cur;
        }
        if trace {
            diag!("INITTRACE enter mh={} force={}\n", Hx(mh), G_INIT_FORCE.load(Relaxed));
        }
        if let Some(cf) = getenv(c"OCERZ_CFDUMP")
            && mh == libc::strtoull(cf.as_ptr(), core::ptr::null_mut(), 0)
        {
            init_cf_dump(h, mh);
        }
        let text = |p: *const c_char| String::from_utf8_lossy(cstr_bytes(p));
        for (_, lc) in load_commands(h) {
            if dylib_lc_is_init_dep(lc) == 0 {
                continue;
            }
            let Some(path) = dylib_path(lc) else { continue };
            let dmh = dep_mh(cache, path);
            if edge {
                diag!("INITEDGE {} -> {} \"{}\"\n", Hx(mh), Hx(dmh), text(path));
            }
            if dmh == 0 && trace {
                diag!("INITTRACE dep-unresolved mh={} dep=\"{}\"\n", Hx(mh), text(path));
            }
            run_init_phase(vm, cache, dmh, ia, stack_top, skip_mh, up);
        }
        if (*vm).exited != 0 {
            return;
        }
        if mh != skip_mh && (G_INIT_FORCE.load(Relaxed) != 0 || G_EAGER_N.load(Relaxed) == 0 || eager_has(mh) != 0) {
            if idx < 0 || (&*G_LOAD_DONE.get())[idx as usize] == 0 {
                crate::dyldapi::dyldapi_run_image_loads(vm, mh, stack_top);
                if idx >= 0 {
                    (*G_LOAD_DONE.get())[idx as usize] = 1;
                }
                if (*vm).exited != 0 {
                    return;
                }
            }
            run_image_inits(vm, mh, ia, stack_top);
            if idx >= 0 {
                (*G_INIT_DONE.get())[idx as usize] = 1;
            }
        } else if getenv(c"OCERZ_INITLOG").is_some() {
            diag!(
                "INITSKIP mh={} eager={} is_libsystem={}\n",
                Hx(mh),
                eager_has(mh),
                i32::from(mh == skip_mh)
            );
        }
        if upward_init_enabled() == 0 || (*vm).exited != 0 {
            return;
        }
        for (_, lc) in load_commands(h) {
            if dylib_lc_is_upward_dep(lc) == 0 {
                continue;
            }
            let Some(path) = dylib_path(lc) else { continue };
            let umh = dep_mh(cache, path);
            if edge {
                diag!("INITEDGE-UPWARD {} -> {} \"{}\"\n", Hx(mh), Hx(umh), text(path));
            }
            init_upward_add(up, umh);
        }
    }
}

/// Port of C `run_init_root` (src/dyld.c:4320).
///
/// # Safety
///
/// As [`init_closure`].
pub(super) unsafe fn run_init_root(
    vm: *mut Vm,
    cache: *mut Cache,
    mh: u64,
    ia: *const u64,
    stack_top: u64,
    skip_mh: u64,
) {
    let mut up = InitUpward {
        mh: core::ptr::null_mut(),
        n: 0,
        cap: 0,
    };
    let upp = &raw mut up;
    // SAFETY: per the contract.
    unsafe {
        run_init_phase(vm, cache, mh, ia, stack_top, skip_mh, upp);
        let mut i = 0;
        while i < (*upp).n && (*vm).exited == 0 {
            run_init_phase(vm, cache, *(*upp).mh.add(i as usize), ia, stack_top, skip_mh, upp);
            i += 1;
        }
        libc::free((*upp).mh.cast());
    }
}

/// `MAP_RESILIENT_CODESIGN` (<sys/mman.h>).
const MAP_RESILIENT_CODESIGN: i32 = 0x2000;

/// `MH_MAGIC_64` (<mach-o/loader.h>).
pub(super) const MH_MAGIC_64: u32 = 0xfeed_facf;

/// `FAT_MAGIC` (<mach-o/fat.h>).
pub(super) const FAT_MAGIC: u32 = 0xcafe_babe;

/// `FAT_CIGAM`.
pub(super) const FAT_CIGAM: u32 = 0xbeba_feca;

/// `FAT_MAGIC_64`.
pub(super) const FAT_MAGIC_64: u32 = 0xcafe_babf;

/// `FAT_CIGAM_64`.
pub(super) const FAT_CIGAM_64: u32 = 0xbfba_feca;

/// `CPU_TYPE_X86_64` (<mach/machine.h>).
pub(super) const CPU_TYPE_X86_64: u32 = 0x0100_0007;

/// `sizeof(struct mach_header_64)`.
pub(super) const MH64: usize = 32;

/// `LC_UNIXTHREAD`.
pub(super) const LC_UNIXTHREAD: u32 = 0x5;

/// `LC_LOAD_DYLINKER`.
pub(super) const LC_LOAD_DYLINKER: u32 = 0xe;

/// `LC_ID_DYLIB`.
pub(super) const LC_ID_DYLIB: u32 = 0xd;

/// `LC_SEGMENT_64`.
pub(super) const LC_SEGMENT_64: u32 = 0x19;

/// `LC_MAIN`.
pub(super) const LC_MAIN: u32 = 0x8000_0028;

/// `VM_PROT_EXECUTE`.
pub(super) const VM_PROT_EXECUTE: u32 = 4;

/// The image list as a slice of its live images.
///
/// # Safety
///
/// The caller holds the dyld lock, or reads as C read without it.
pub(super) unsafe fn dimgs<'a>() -> &'a mut [DynImage] {
    // SAFETY: per the contract.
    unsafe { &mut (&mut *G_DIMGS.get())[..G_DIMGS_N.load(Relaxed) as usize] }
}

/// The name an image is reported by: its install name, else its path.
pub(super) fn dimg_name(d: &DynImage) -> &[u8] {
    let i = cbuf(&d.install_name);
    if i.is_empty() { cbuf(&d.path) } else { i }
}

/// The load commands of the 64-bit Mach-O at `mh`, as (command, pointer).
///
/// # Safety
///
/// `mh` a whole header and load commands.
pub(super) unsafe fn load_commands(mh: *const u8) -> impl Iterator<Item = (u32, *const u8)> {
    // SAFETY: per the contract.
    let n = unsafe { rd32(mh.add(16)) };
    let mut lc = mh.wrapping_add(size_of::<MachHeader64>());
    (0..n).map(move |_| {
        let at = lc;
        // SAFETY: per the contract.
        unsafe {
            lc = lc.add(rd32(at.add(4)) as usize);
            (rd32(at), at)
        }
    })
}

/// Adds the modification identity of the file at `path` to `h`.
///
/// # Safety
///
/// `path` a C string.
unsafe fn ident_mix_stat(mut h: u64, path: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        h = ident_mix(h, path.cast(), libc::strlen(path));
        let mut st: libc::stat = core::mem::zeroed();
        if libc::stat(path, &raw mut st) == 0 {
            let v = [st.st_size as u64, st.st_mtime as u64, st.st_mtime_nsec as u64];
            h = ident_mix(h, v.as_ptr().cast(), size_of_val(&v));
        }
    }
    h
}

/// Maps the segments of a non-PIE executable where it asks to be.
///
/// # Safety
///
/// As [`map_segments`].
unsafe fn map_fixed_executable(img: &DynImage) -> i32 {
    use crate::mem::{ARENA_HI, ARENA_LO, LOW_LIMIT, map_fixed};
    let native = crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32;
    // SAFETY: per the contract.
    unsafe {
        for (cmd, lc) in load_commands(img.slice) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            let vmaddr = rd64(lc.add(24));
            let vmsize = rd64(lc.add(32));
            let initprot = rd32(lc.add(56));
            if (vmaddr == 0 && initprot == 0) || vmsize == 0 {
                continue;
            }
            let mut unmapped = false;
            if vmaddr < LOW_LIMIT {
                if vmaddr + vmsize > LOW_LIMIT || crate::mem::ocerz_mem_init_low_shadow() != OK {
                    return ENOMEM;
                }
                if native && rd64(lc.add(48)) == 0 && crate::mem::host_low_readable(vmaddr, vmaddr + vmsize) != 0 {
                    let name = core::slice::from_raw_parts(lc.add(8), 16);
                    let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(16)];
                    ocerz_log!(
                        "dynamic: zero-fill segment {} [{}, {}) overlaps host memory and stays unmapped\n",
                        String::from_utf8_lossy(name),
                        Hx(vmaddr),
                        Hx(vmaddr + vmsize)
                    );
                    unmapped = true;
                }
            } else if !(vmaddr >= ARENA_LO.load(Relaxed) && vmaddr + vmsize <= ARENA_HI.load(Relaxed))
                && crate::mem::mem_register_range(vmaddr, vmaddr + vmsize) != OK
            {
                return ENOMEM;
            }
            if !unmapped && map_fixed(vmaddr, vmsize, libc::PROT_READ | libc::PROT_WRITE) != OK {
                return ENOMEM;
            }
        }
    }
    OK
}

/// C `N_EXT` (mach-o/nlist.h).
const N_EXT: u8 = 0x01;

/// C `N_TYPE` (mach-o/nlist.h).
const N_TYPE: u8 = 0x0e;

/// C `N_SECT` (mach-o/nlist.h).
const N_SECT: u8 = 0x0e;

/// Whether `sym` is one of the unwinder's entry points.
fn is_unwind_symbol(sym: &[u8]) -> bool {
    sym.starts_with(b"__Unwind_")
        || sym.starts_with(b"_unw_")
        || sym == b"___register_frame"
        || sym == b"___deregister_frame"
}

/// A function of the host's Objective-C runtime, looked up by name.
///
/// # Safety
///
/// `F` must be the function's type, and the symbol must exist.
unsafe fn host_fn<F: Copy>(name: &core::ffi::CStr) -> F {
    // SAFETY: dlsym returns the function's address; F is a function pointer per the contract.
    unsafe {
        let p = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        core::mem::transmute_copy(&p)
    }
}

type AddMethod = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const c_char) -> i32;

type GetClass = unsafe extern "C" fn(*mut c_void) -> *mut c_void;

/// Gives `cls` a method for `want` that answers nil.
///
/// # Safety
///
/// `cls` a class and `want` a selector.
unsafe fn add_nil_method(cls: *mut c_void, want: *mut c_void) {
    let imp: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = missing_nil_imp;
    // SAFETY: per the contract.
    unsafe { host_fn::<AddMethod>(c"class_addMethod")(cls, want, imp as usize as *mut c_void, c"@@:".as_ptr()) };
}

/// The loaded images.
///
/// # Safety
///
/// The list is only changed by the loading thread.
pub(super) unsafe fn dimg_ptrs() -> impl Iterator<Item = *mut DynImage> {
    let n = G_DIMGS_N.load(Relaxed).max(0) as usize;
    let base = G_DIMGS.get().cast::<DynImage>();
    (0..n).map(move |i| base.wrapping_add(i))
}

/// qsort(3) form of [`native_check_order`].
unsafe extern "C" fn native_check_sort(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: qsort passes elements of the table.
    unsafe { native_check_order(a, b) }
}

/// The form of [`crate::dyldapi::dyldapi_cache_image_loaded`] the cache's weak resolver takes.
unsafe extern "C" fn cache_image_loaded(mh: u64) -> i32 {
    crate::dyldapi::dyldapi_cache_image_loaded(mh)
}

/// `BIND_SPECIAL_DYLIB_FLAT_LOOKUP` (mach-o/loader.h).
const FLAT_LOOKUP: i32 = -2;

/// `BIND_SPECIAL_DYLIB_WEAK_LOOKUP` (mach-o/loader.h).
const WEAK_LOOKUP: i32 = -3;

/// One entry of a chained-fixups import table: library ordinal, weak import, name offset and addend.  The table has
/// three layouts, which the linker picks by the largest addend an import carries (a bind pointer holds only 8 bits of
/// one): 4-byte entries with none, 8-byte ones with a 32-bit addend, and 16-byte ones with a 16-bit library ordinal and
/// a 64-bit addend.  Reading every table as the first bound each ordinal to another import's name, or to the empty name
/// in an addend word: Photoshop's dvaui has the second.
///
/// # Safety
///
/// `table` holds more than `ordinal` entries of `format`.
unsafe fn chained_import(table: *const u8, format: u32, ordinal: usize) -> (i32, i32, u32, u64) {
    // SAFETY: per the contract.
    unsafe {
        if format == 3 {
            let imp = rd64(table.add(ordinal * 16));
            let addend = rd64(table.add(ordinal * 16 + 8));
            return (
                i32::from(imp as u16 as i16),
                ((imp >> 16) & 1) as i32,
                (imp >> 32) as u32,
                addend,
            );
        }
        let esz = if format == 2 { 8 } else { 4 };
        let imp = rd32(table.add(ordinal * esz));
        let addend = if format == 2 {
            i64::from(rd32(table.add(ordinal * 8 + 4)) as i32) as u64
        } else {
            0
        };
        (i32::from(imp as u8 as i8), ((imp >> 8) & 1) as i32, imp >> 9, addend)
    }
}

/// The calling thread's Mach port.
fn mach_thread_self() -> u32 {
    unsafe extern "C" {
        safe fn mach_thread_self() -> u32;
    }
    mach_thread_self()
}

/// `LC_LOAD_DYLIB` (mach-o/loader.h).
const DYLIB_LOAD: u32 = 0xc;

/// `LC_LOAD_WEAK_DYLIB`.
const DYLIB_WEAK: u32 = 0x8000_0018;

/// `LC_REEXPORT_DYLIB`.
const DYLIB_REEXPORT: u32 = 0x8000_001f;

/// `LC_LOAD_UPWARD_DYLIB`.
const DYLIB_UPWARD: u32 = 0x8000_0023;

/// Whether `cmd` links another image.
fn links_image(cmd: u32) -> bool {
    matches!(cmd, DYLIB_LOAD | DYLIB_WEAK | DYLIB_REEXPORT | DYLIB_UPWARD)
}

/// The header of the cache or disk image at guest address `mh`, when it is a 64-bit Mach-O.
///
/// # Safety
///
/// `mh` a mapped guest address.
unsafe fn guest_header(mh: u64) -> Option<*const u8> {
    let h = crate::mem::g2h(mh).cast::<u8>().cast_const();
    // SAFETY: per the contract.
    (unsafe { rd32(h) } == crate::macho::MH_MAGIC_64).then_some(h)
}

/// The path a dylib load command names, when its offset is inside the command.
///
/// # Safety
///
/// `lc` a whole dylib load command.
unsafe fn dylib_path(lc: *const u8) -> Option<*const c_char> {
    // SAFETY: per the contract.
    unsafe {
        let noff = rd32(lc.add(8));
        (noff < rd32(lc.add(4))).then(|| lc.add(noff as usize).cast())
    }
}

/// The 64-bit segments of the image whose header is at `h`: (command pointer, segment).
///
/// # Safety
///
/// As [`load_commands`].
pub(super) unsafe fn segments(h: *const u8) -> impl Iterator<Item = (*const u8, SegmentCommand64)> {
    // SAFETY: per the contract.
    unsafe {
        load_commands(h)
            .filter(|c| c.0 == LC_SEGMENT_64)
            .map(|(_, lc)| (lc, lc.cast::<SegmentCommand64>().read_unaligned()))
    }
}

/// The slot of `mh`, or of the gap it would go in, of an open-addressed set of image headers.
fn set_slot(set: &[u64], mh: u64) -> u32 {
    let mask = set.len() - 1;
    let mut at = (mh.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) as usize & mask;
    while set[at] != 0 && set[at] != mh {
        at = (at + 1) & mask;
    }
    at as u32
}

/// Whether a section of this type and name holds pointers scan_uses follows.
fn pointer_section(flags: u32, sectname: &[u8]) -> bool {
    const NAMES: [&[u8]; 10] = [
        b"__got",
        b"__la_symbol_ptr",
        b"__auth_got",
        b"__objc_classrefs",
        b"__objc_superrefs",
        b"__objc_protorefs",
        b"__objc_nlclslist",
        b"__objc_catlist",
        b"__cfstring",
        b"__objc_classlist",
    ];
    let name = &sectname[..sectname.iter().position(|&c| c == 0).unwrap_or(sectname.len())];
    matches!(flags & 0xff, 6 | 7) || NAMES.contains(&name)
}

/// `sizeof(struct dylib_use_command)`.
const DYLIB_USE_SIZE: u32 = 28;

/// `DYLIB_USE_MARKER`.
const DYLIB_USE_MARKER: u32 = 0x1a74_1800;

/// The flags of a load command written as a `dylib_use_command`.
///
/// # Safety
///
/// `lc` a whole dylib load command.
unsafe fn dylib_use_flags(lc: *const u8) -> Option<u32> {
    // SAFETY: per the contract; the fields are read only when the command is long enough.
    unsafe {
        (rd32(lc.add(4)) >= DYLIB_USE_SIZE && rd32(lc.add(8)) == DYLIB_USE_SIZE && rd32(lc.add(12)) == DYLIB_USE_MARKER)
            .then(|| rd32(lc.add(24)))
    }
}

/// Records `mh` as having its thread locals set up.
fn tlv_note_registered(mh: u64) {
    let n = G_TLV_REGISTERED_N.load(Relaxed);
    if (n as u64) < TLV_REG_MAX {
        // SAFETY: the list is the loading thread's.
        unsafe { (*G_TLV_REGISTERED.get())[n as usize] = mh };
        G_TLV_REGISTERED_N.store(n + 1, Relaxed);
    }
}

/// Whether the image's id contains one of `parts`.
fn image_id_has(mh: u64, parts: &[&[u8]]) -> i32 {
    // SAFETY: callers pass mapped images; the name is in the image's header.
    let id = unsafe { cstr_bytes(image_id_name(mh)) };
    i32::from(parts.iter().any(|p| id.windows(p.len()).any(|w| w == *p)))
}

/// OCERZ_INITSCAN: the image's load commands and sections.
///
/// # Safety
///
/// `h` the header of a mapped image at `mh`.
unsafe fn init_scan_dump(h: *const u8, mh: u64) {
    // SAFETY: per the contract.
    unsafe {
        let text = |p: *const u8| {
            let b = core::slice::from_raw_parts(p, 16);
            String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(16)]).into_owned()
        };
        for (cmd, lc) in load_commands(h) {
            if cmd != LC_SEGMENT_64 {
                diag!("INITSCAN mh={} LC cmd={}\n", Hx(mh), Hx(cmd.into()));
                continue;
            }
            for s in 0..rd32(lc.add(64)) as usize {
                let sec = lc.add(72 + s * 80);
                diag!(
                    "INITSCAN mh={} seg={} sect={} type={} addr={} sz={}\n",
                    Hx(mh),
                    text(sec.add(16)),
                    text(sec),
                    Hx((rd32(sec.add(64)) & 0xff).into()),
                    Hx(rd64(sec.add(32))),
                    Hx(rd64(sec.add(40)))
                );
            }
        }
    }
}

/// `DYLIB_USE_UPWARD`.
const DYLIB_USE_UPWARD: u32 = 0x4;

/// OCERZ_CFDUMP: the dylib commands of the image at `mh`.
///
/// # Safety
///
/// `h` the header of a mapped image.
unsafe fn init_cf_dump(h: *const u8, mh: u64) {
    // SAFETY: per the contract.
    unsafe {
        diag!("CFDUMP mh={} ncmds={} (h={h:p})\n", Hx(mh), rd32(h.add(16)));
        for (j, (c, p)) in load_commands(h).enumerate() {
            if matches!(c, 0xc | 0x8000_001f | 0x8000_0018 | 0x8000_0022) {
                diag!(
                    "  CFDUMP [{j}] cmd={c:#x} sz={} name={}\n",
                    rd32(p.add(4)),
                    String::from_utf8_lossy(cstr_bytes(p.add(rd32(p.add(8)) as usize).cast()))
                );
            }
        }
    }
}
