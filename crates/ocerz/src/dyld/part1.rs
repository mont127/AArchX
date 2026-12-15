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
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rd32(p: *const u8) -> u32 {
    todo!("port rd32")
}

/// Port of C `rd64` (src/dyld.c:624).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rd64(p: *const u8) -> u64 {
    todo!("port rd64")
}

/// Port of C `wr64` (src/dyld.c:625).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn wr64(p: *mut u8, v: u64) {
    todo!("port wr64")
}

/// Port of C `rd16` (src/dyld.c:626).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rd16(p: *const u8) -> u16 {
    todo!("port rd16")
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

// TODO(port): initializer at src/dyld.c:640
/// C `static pthread_mutex_t g_rf_lock` (src/dyld.c:640).
pub(super) static G_RF_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `read_file` (src/dyld.c:642).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn read_file(path: *const c_char, len_out: *mut usize) -> *mut u8 {
    todo!("port read_file")
}

/// Port of C `free_file` (src/dyld.c:675).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn free_file(p: *mut c_void) {
    todo!("port free_file")
}

/// Port of C `select_slice` (src/dyld.c:691).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn select_slice(buf: *const u8, len: usize) -> *const u8 {
    todo!("port select_slice")
}

/// Port of C `ocerz_peek_dynamic` (src/dyld.c:719).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn peek_dynamic(path: *const c_char) -> i32 {
    todo!("port ocerz_peek_dynamic")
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

/// Port of C `ocerz_dyld_resolve_guest_sym` (src/dyld.c:820).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_resolve_guest_sym(name: *const c_char) -> u64 {
    todo!("port ocerz_dyld_resolve_guest_sym")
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

/// Port of C `dimg_changed` (src/dyld.c:836).
pub(super) fn dimg_changed() {
    todo!("port dimg_changed")
}

/// Port of C `dimg_gen` (src/dyld.c:841).
pub(super) fn dimg_gen() -> u64 {
    todo!("port dimg_gen")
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

/// Port of C `dimg_key` (src/dyld.c:856).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_key(d: *const DynImage, kind: i32) -> *const c_char {
    todo!("port dimg_key")
}

/// Port of C `dimg_index_put` (src/dyld.c:862).
pub(super) fn dimg_index_put(idx: i32, kind: i32) {
    todo!("port dimg_index_put")
}

/// Port of C `dimg_index` (src/dyld.c:881).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_index(d: *mut DynImage) {
    todo!("port dimg_index")
}

/// Port of C `dimg_index_find` (src/dyld.c:894).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_index_find(key: *const c_char, by_name: i32) -> *mut DynImage {
    todo!("port dimg_index_find")
}

/// Port of C `dimg_find_by_path` (src/dyld.c:909).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_find_by_path(path: *const c_char) -> *mut DynImage {
    todo!("port dimg_find_by_path")
}

/// Port of C `dimg_find_by_install_name` (src/dyld.c:914).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_find_by_install_name(iname: *const c_char) -> *mut DynImage {
    todo!("port dimg_find_by_install_name")
}

/// Port of C `dimg_record_id` (src/dyld.c:919).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_record_id(d: *mut DynImage) {
    todo!("port dimg_record_id")
}

/// Port of C `file_identity` (src/dyld.c:936).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn file_identity(path: *const c_char, dev: *mut u64, ino: *mut u64) -> i32 {
    todo!("port file_identity")
}

/// Port of C `dimg_find_by_identity` (src/dyld.c:951).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_find_by_identity(dev: u64, ino: u64) -> *mut DynImage {
    todo!("port dimg_find_by_identity")
}

/// Port of C `ocerz_dyld_dump_images` (src/dyld.c:959).
pub fn dyld_dump_images() {
    todo!("port ocerz_dyld_dump_images")
}

/// Port of C `ocerz_dyld_name_for_addr` (src/dyld.c:977).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_name_for_addr(addr: u64, base_out: *mut u64) -> *const c_char {
    todo!("port ocerz_dyld_name_for_addr")
}

/// Port of C `dimg_record_extent` (src/dyld.c:996).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_record_extent(d: *mut DynImage) {
    todo!("port dimg_record_extent")
}

/// Port of C `dimg_segments_overlap` (src/dyld.c:1022).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_segments_overlap(d: *const DynImage, lo: u64, hi: u64, exec_only: i32) -> i32 {
    todo!("port dimg_segments_overlap")
}

/// Port of C `ocerz_dyld_guest_root_containing` (src/dyld.c:1047).
pub fn dyld_guest_root_containing(addr: u64) -> i32 {
    todo!("port ocerz_dyld_guest_root_containing")
}

/// Port of C `ocerz_dyld_path_containing` (src/dyld.c:1057).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_path_containing(addr: u64) -> *const c_char {
    todo!("port ocerz_dyld_path_containing")
}

/// Port of C `ocerz_dyld_image_overlapping` (src/dyld.c:1067).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_image_overlapping(lo: u64, hi: u64, exec_only: i32, base_out: *mut u64) -> *const c_char {
    todo!("port ocerz_dyld_image_overlapping")
}

/// Port of C `dimg_containing` (src/dyld.c:1080).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_containing(addr: u64) -> *mut DynImage {
    todo!("port dimg_containing")
}

/// Port of C `ident_mix` (src/dyld.c:1092).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ident_mix(h: u64, p: *const c_void, n: usize) -> u64 {
    todo!("port ident_mix")
}

/// Port of C `ocerz_dyld_image_ident` (src/dyld.c:1102).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_image_ident(addr: u64, lo: *mut u64, hi: *mut u64, ident: *mut u64) -> i32 {
    todo!("port ocerz_dyld_image_ident")
}

/// Port of C `ocerz_dyld_image_of_ident` (src/dyld.c:1115).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_image_of_ident(ident: u64, lo: *mut u64, hi: *mut u64) -> i32 {
    todo!("port ocerz_dyld_image_of_ident")
}

/// Port of C `dimg_tc_ident` (src/dyld.c:1128).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_tc_ident(d: *mut DynImage) -> u64 {
    todo!("port dimg_tc_ident")
}

/// Port of C `profile_ident` (src/dyld.c:1163).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn profile_ident(slice: *const u8, path: *const c_char) -> u64 {
    todo!("port profile_ident")
}

/// Port of C `launch_profile_ident` (src/dyld.c:1186).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn launch_profile_ident(slice: *const u8, path: *const c_char) -> u64 {
    todo!("port launch_profile_ident")
}

/// Port of C `ocerz_dyld_file_ident` (src/dyld.c:1210).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_file_ident(path: *const c_char) -> u64 {
    todo!("port ocerz_dyld_file_ident")
}

/// Port of C `ocerz_dyld_main_path` (src/dyld.c:1223).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_main_path() -> *const c_char {
    todo!("port ocerz_dyld_main_path")
}

/// Port of C `ocerz_dyld_set_main_path` (src/dyld.c:1228).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_set_main_path(path: *const c_char) {
    todo!("port ocerz_dyld_set_main_path")
}

/// Port of C `map_segments` (src/dyld.c:1233).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn map_segments(img: *mut DynImage, is_main: i32) -> i32 {
    todo!("port map_segments")
}

/// Port of C `self_uleb` (src/dyld.c:1391).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn self_uleb(pp: *mut *const u8, end: *const u8) -> u64 {
    todo!("port self_uleb")
}

/// Port of C `image_export_trie` (src/dyld.c:1405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn image_export_trie(slice: *const u8, size_out: *mut u32) -> u64 {
    todo!("port image_export_trie")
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

/// Port of C `symidx_hash` (src/dyld.c:1450).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn symidx_hash(s: *const c_char) -> u32 {
    todo!("port symidx_hash")
}

/// Port of C `symidx_build` (src/dyld.c:1458).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn symidx_build(slice: *const u8, text_vmaddr: u64) -> *mut SymIndex {
    todo!("port symidx_build")
}

/// Port of C `symtab_export_resolve` (src/dyld.c:1518).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn symtab_export_resolve(img: *mut DynImage, sym: *const c_char, found: *mut i32) -> u64 {
    todo!("port symtab_export_resolve")
}

/// Port of C `ocerz_dyld_trie_resolve` (src/dyld.c:1546).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_trie_resolve(slice: *const u8, load_base: u64, sym: *const c_char, found: *mut i32) -> u64 {
    todo!("port ocerz_dyld_trie_resolve")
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

/// Port of C `trie_walk` (src/dyld.c:1607).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn trie_walk(w: *mut TrieWalk, off: u64, len: usize, depth: i32) -> i32 {
    todo!("port trie_walk")
}

/// Port of C `ocerz_dyld_trie_each` (src/dyld.c:1650).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_trie_each(slice: *const u8, load_base: u64, visit: TrieVisit, ctx: *mut c_void) -> i32 {
    todo!("port ocerz_dyld_trie_each")
}

/// Port of C `ocerz_image_self_resolve_ex` (src/dyld.c:1670).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn image_self_resolve_ex(img: *mut DynImage, sym: *const c_char, found: *mut i32) -> u64 {
    todo!("port ocerz_image_self_resolve_ex")
}

/// Port of C `ocerz_image_self_resolve` (src/dyld.c:1697).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn image_self_resolve(img: *mut DynImage, sym: *const c_char) -> u64 {
    todo!("port ocerz_image_self_resolve")
}

/// Port of C `ocerz_dyld_guest_export` (src/dyld.c:1702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_guest_export(install_name: *const c_char, sym: *const c_char, found: *mut i32) -> u64 {
    todo!("port ocerz_dyld_guest_export")
}

/// Port of C `ocerz_dyld_generation` (src/dyld.c:1709).
pub fn dyld_generation() -> u32 {
    todo!("port ocerz_dyld_generation")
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

/// Port of C `dimg_ordinal_name` (src/dyld.c:1721).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_ordinal_name(img: *mut DynImage, ord: i32) -> *const c_char {
    todo!("port dimg_ordinal_name")
}

/// Port of C `disk_flat_resolve_ex` (src/dyld.c:1752).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn disk_flat_resolve_ex(name: *const c_char, found: *mut i32) -> u64 {
    todo!("port disk_flat_resolve_ex")
}

/// Port of C `dimg_is_guest_system` (src/dyld.c:1774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dimg_is_guest_system(d: *const DynImage) -> i32 {
    todo!("port dimg_is_guest_system")
}

/// Port of C `disk_flat_resolve` (src/dyld.c:1789).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn disk_flat_resolve(name: *const c_char) -> u64 {
    todo!("port disk_flat_resolve")
}

/// Port of C `virt_flat_resolve_ex` (src/dyld.c:1799).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn virt_flat_resolve_ex(
    name: *const c_char,
    want: *const c_char,
    found: *mut i32,
    hit: *mut *const c_char,
) -> u64 {
    todo!("port virt_flat_resolve_ex")
}

/// Port of C `virt_ondemand_resolve_ex` (src/dyld.c:1818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn virt_ondemand_resolve_ex(
    cache: *mut Cache,
    img: *mut DynImage,
    name: *const c_char,
    found: *mut i32,
    hit: *mut *const c_char,
) -> u64 {
    todo!("port virt_ondemand_resolve_ex")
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

/// Port of C `native_miss_add` (src/dyld.c:1852).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_miss_add(lib: *const c_char, sym: *const c_char, from: *const c_char) {
    todo!("port native_miss_add")
}

/// Port of C `native_guest_runtime_for` (src/dyld.c:1878).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_guest_runtime_for(
    cache: *mut Cache,
    img: *mut DynImage,
    dep: *const DynImage,
    name: *const c_char,
) {
    todo!("port native_guest_runtime_for")
}

/// Port of C `native_foundation_overlay_resolve` (src/dyld.c:1903).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_foundation_overlay_resolve(
    cache: *mut Cache,
    img: *mut DynImage,
    dep: *const DynImage,
    name: *const c_char,
    found: *mut i32,
) -> u64 {
    todo!("port native_foundation_overlay_resolve")
}

/// Port of C `stub_missing_enabled` (src/dyld.c:1951).
pub(super) fn stub_missing_enabled() -> i32 {
    todo!("port stub_missing_enabled")
}

/// Port of C `missing_nil_imp` (src/dyld.c:1959).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn missing_nil_imp(self_: *mut c_void, sel: *mut c_void) -> *mut c_void {
    todo!("port missing_nil_imp")
}

/// Port of C `missing_resolve_instance` (src/dyld.c:1965).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn missing_resolve_instance(cls: *mut c_void, sel: *mut c_void, want: *mut c_void) -> i8 {
    todo!("port missing_resolve_instance")
}

/// Port of C `missing_resolve_class` (src/dyld.c:1972).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn missing_resolve_class(cls: *mut c_void, sel: *mut c_void, want: *mut c_void) -> i8 {
    todo!("port missing_resolve_class")
}

/// Port of C `missing_null_class` (src/dyld.c:1980).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn missing_null_class(cname: *const c_char, meta: i32) -> u64 {
    todo!("port missing_null_class")
}

/// Port of C `removed_system_library` (src/dyld.c:2015).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn removed_system_library(path: *const c_char) -> i32 {
    todo!("port removed_system_library")
}

/// Port of C `native_missing_stub` (src/dyld.c:2029).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_missing_stub(name: *const c_char, lib: *const c_char) -> u64 {
    todo!("port native_missing_stub")
}

/// Port of C `native_ivar_offset` (src/dyld.c:2074).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_ivar_offset(name: *const c_char, found: *mut i32) -> u64 {
    todo!("port native_ivar_offset")
}

/// Port of C `flat_walk_first` (src/dyld.c:2112).
pub(super) fn flat_walk_first() -> i32 {
    todo!("port flat_walk_first")
}

/// Port of C `cache_flat_loaded_ex` (src/dyld.c:2120).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cache_flat_loaded_ex(cache: *mut Cache, name: *const c_char, found: *mut i32) -> u64 {
    todo!("port cache_flat_loaded_ex")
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

/// Port of C `native_check_kind` (src/dyld.c:2165).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_check_kind(e: *const ApiEntry) -> *const c_char {
    todo!("port native_check_kind")
}

/// Port of C `native_check_note` (src/dyld.c:2177).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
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
    todo!("port native_check_note")
}

/// Port of C `native_check_order` (src/dyld.c:2236).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_check_order(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port native_check_order")
}

/// Port of C `native_check_report` (src/dyld.c:2249).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_check_report(path: *const c_char) -> i32 {
    todo!("port native_check_report")
}

/// Port of C `reexported_half_resolve` (src/dyld.c:2295).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn reexported_half_resolve(
    cache: *mut Cache,
    dep: *mut DynImage,
    name: *const c_char,
    found: *mut i32,
) -> u64 {
    todo!("port reexported_half_resolve")
}

/// Port of C `resolve_import` (src/dyld.c:2311).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn resolve_import(
    cache: *mut Cache,
    img: *mut DynImage,
    name: *const c_char,
    libord: i32,
    weak: i32,
) -> u64 {
    todo!("port resolve_import")
}

/// C `SEG_FLAG_READ_ONLY` (src/dyld.c:2485).
pub(super) const SEG_FLAG_READ_ONLY: u64 = 0x10u64;

/// C `static DynImage *[2048] g_ro_pending` (src/dyld.c:2487).
pub(super) static G_RO_PENDING: crate::util::RacyCell<[*mut DynImage; 2048]> =
    // SAFETY: all-zero bytes are a valid `[*mut DynImage; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ro_pending_n` (src/dyld.c:2488).
pub(super) static G_RO_PENDING_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `apply_seg_prots` (src/dyld.c:2490).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn apply_seg_prots(img: *mut DynImage) {
    todo!("port apply_seg_prots")
}

/// Port of C `protect_ro_segments` (src/dyld.c:2521).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn protect_ro_segments(img: *mut DynImage) {
    todo!("port protect_ro_segments")
}

/// Port of C `protect_ro_flush` (src/dyld.c:2537).
pub(super) fn protect_ro_flush() {
    todo!("port protect_ro_flush")
}

/// Port of C `protect_ro_drop` (src/dyld.c:2545).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn protect_ro_drop(img: *const DynImage) {
    todo!("port protect_ro_drop")
}

/// C `static int g_flat_defer` (src/dyld.c:2554).
pub(super) static G_FLAT_DEFER: AtomicI32 = AtomicI32::new(0);

/// Port of C `apply_fixups` (src/dyld.c:2565).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn apply_fixups(img: *mut DynImage, cache: *mut Cache) -> i32 {
    todo!("port apply_fixups")
}

/// Port of C `self_sleb` (src/dyld.c:2664).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn self_sleb(pp: *mut *const u8, end: *const u8) -> i64 {
    todo!("port self_sleb")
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

/// Port of C `classic_resolve` (src/dyld.c:2687).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn classic_resolve(
    img: *mut DynImage,
    cache: *mut Cache,
    name: *const c_char,
    libord: i32,
    weak: i32,
    m: *mut ClassicMemo,
) -> u64 {
    todo!("port classic_resolve")
}

/// Port of C `scan_rebase` (src/dyld.c:2715).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn scan_rebase(img: *mut DynImage) {
    todo!("port scan_rebase")
}

/// Port of C `classic_rebase` (src/dyld.c:2762).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn classic_rebase(img: *mut DynImage) {
    todo!("port classic_rebase")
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

/// Port of C `flat_defer` (src/dyld.c:2844).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn flat_defer(
    img: *mut DynImage,
    addr: u64,
    name: *const c_char,
    addend: i64,
    weak: i32,
    lazy: i32,
) -> i32 {
    todo!("port flat_defer")
}

/// Port of C `flat_flush` (src/dyld.c:2861).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn flat_flush(cache: *mut Cache) {
    todo!("port flat_flush")
}

/// Port of C `classic_bind` (src/dyld.c:2888).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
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
    todo!("port classic_bind")
}

/// Port of C `classic_bind_stream` (src/dyld.c:2907).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn classic_bind_stream(
    img: *mut DynImage,
    cache: *mut Cache,
    p: *const u8,
    end: *const u8,
    is_lazy: i32,
    weak_stream: i32,
) {
    todo!("port classic_bind_stream")
}

/// Port of C `legacy_ordinal` (src/dyld.c:2987).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn legacy_ordinal(img: *const DynImage, n_desc: u16) -> i32 {
    todo!("port legacy_ordinal")
}

/// Port of C `legacy_symbol` (src/dyld.c:2998).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn legacy_symbol(
    img: *mut DynImage,
    cache: *mut Cache,
    syms: *const u8,
    nsyms: u32,
    strs: *const c_char,
    strsize: u32,
    index: u32,
) -> u64 {
    todo!("port legacy_symbol")
}

/// Port of C `apply_legacy_relocations` (src/dyld.c:3019).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn apply_legacy_relocations(img: *mut DynImage, cache: *mut Cache) -> i32 {
    todo!("port apply_legacy_relocations")
}

/// Port of C `weak_stream_enabled` (src/dyld.c:3101).
pub(super) fn weak_stream_enabled() -> i32 {
    todo!("port weak_stream_enabled")
}

/// Port of C `apply_classic_fixups` (src/dyld.c:3109).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn apply_classic_fixups(img: *mut DynImage, cache: *mut Cache) -> i32 {
    todo!("port apply_classic_fixups")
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

/// Port of C `put_str` (src/dyld.c:3139).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn put_str(sp: *mut u64, s: *const c_char) -> u64 {
    todo!("port put_str")
}

/// Port of C `build_frame` (src/dyld.c:3147).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn build_frame(
    path: *const c_char,
    argc: i32,
    argv: *mut *mut c_char,
    envp: *mut *mut c_char,
    out: *mut DynFrame,
) -> i32 {
    todo!("port build_frame")
}

/// Port of C `find_dylib_init` (src/dyld.c:3247).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn find_dylib_init(cache: *mut Cache, substr: *const c_char) -> u64 {
    todo!("port find_dylib_init")
}

/// Port of C `depmap_hash` (src/dyld.c:3279).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn depmap_hash(s: *const c_char) -> u32 {
    todo!("port depmap_hash")
}

/// Port of C `dep_find` (src/dyld.c:3286).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_find(cache: *mut Cache, path: *const c_char) -> u64 {
    todo!("port dep_find")
}

/// Port of C `dep_mh` (src/dyld.c:3294).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dep_mh(cache: *mut Cache, path: *const c_char) -> u64 {
    todo!("port dep_mh")
}

/// Port of C `image_slide_d` (src/dyld.c:3308).
pub(super) fn image_slide_d(mh: u64) -> i64 {
    todo!("port image_slide_d")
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

/// Port of C `seg_cmp` (src/dyld.c:3334).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn seg_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port seg_cmp")
}

/// Port of C `build_segs` (src/dyld.c:3339).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn build_segs(cache: *mut Cache) {
    todo!("port build_segs")
}

/// Port of C `seg_search` (src/dyld.c:3366).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn seg_search(segs: *const SegEnt, n: i32, addr: u64) -> i32 {
    todo!("port seg_search")
}

/// Port of C `seg_index` (src/dyld.c:3376).
pub(super) fn seg_index(addr: u64) -> i32 {
    todo!("port seg_index")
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

/// Port of C `eager_slot` (src/dyld.c:3389).
pub(super) fn eager_slot(mh: u64) -> u32 {
    todo!("port eager_slot")
}

/// Port of C `eager_has` (src/dyld.c:3397).
pub(super) fn eager_has(mh: u64) -> i32 {
    todo!("port eager_has")
}

/// Port of C `eager_add` (src/dyld.c:3407).
pub(super) fn eager_add(mh: u64) {
    todo!("port eager_add")
}

/// C `static uint64_t[8192] g_delayed_set` (src/dyld.c:3420).
pub(super) static G_DELAYED_SET: crate::util::RacyCell<[u64; 8192]> =
    // SAFETY: all-zero bytes are a valid `[u64; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `delayed_slot` (src/dyld.c:3422).
pub(super) fn delayed_slot(mh: u64) -> u32 {
    todo!("port delayed_slot")
}

/// C `static struct seg_ent[32768] g_esegs` (src/dyld.c:3436).
pub(super) static G_ESEGS: crate::util::RacyCell<[SegEnt; 32768]> =
    // SAFETY: all-zero bytes are a valid `[SegEnt; 32768]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_esegs_n` (src/dyld.c:3437).
pub(super) static G_ESEGS_N: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/dyld.c:3437
/// C `static int g_esegs_of` (src/dyld.c:3437).
pub(super) static G_ESEGS_OF: AtomicI32 = AtomicI32::new(0);

/// Port of C `eseg_index` (src/dyld.c:3439).
pub(super) fn eseg_index(addr: u64) -> i32 {
    todo!("port eseg_index")
}

/// Port of C `scan_uses` (src/dyld.c:3467).
pub(super) fn scan_uses(mh: u64) {
    todo!("port scan_uses")
}

/// C `UNRES_MAX` (src/dyld.c:3533).
pub(super) const UNRES_MAX: u64 = 256u64;

/// C `static uint64_t[256] g_unres` (src/dyld.c:3534).
pub(super) static G_UNRES: crate::util::RacyCell<[u64; 256]> =
    // SAFETY: all-zero bytes are a valid `[u64; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_unres_n` (src/dyld.c:3535).
pub(super) static G_UNRES_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `dylib_lc_is_weak` (src/dyld.c:3537).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dylib_lc_is_weak(lc: *const u8) -> i32 {
    todo!("port dylib_lc_is_weak")
}

/// Port of C `scan_needed` (src/dyld.c:3546).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn scan_needed(cache: *mut Cache, mh: u64) -> i32 {
    todo!("port scan_needed")
}

/// Port of C `eager_add_direct_deps` (src/dyld.c:3559).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn eager_add_direct_deps(cache: *mut Cache, mh: u64) {
    todo!("port eager_add_direct_deps")
}

/// Port of C `is_libsystem_path` (src/dyld.c:3586).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn is_libsystem_path(p: *const c_char) -> i32 {
    todo!("port is_libsystem_path")
}

/// Port of C `closure_links_cf` (src/dyld.c:3592).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn closure_links_cf(cache: *mut Cache, main_mh: u64) -> i32 {
    todo!("port closure_links_cf")
}

/// Port of C `compute_eager_set` (src/dyld.c:3633).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn compute_eager_set(cache: *mut Cache, main_mh: u64) {
    todo!("port compute_eager_set")
}

/// C `TLV_REG_MAX` (src/dyld.c:3662).
pub(super) const TLV_REG_MAX: u64 = 4096u64;

/// C `static uint64_t[4096] g_tlv_registered` (src/dyld.c:3663).
pub(super) static G_TLV_REGISTERED: crate::util::RacyCell<[u64; 4096]> =
    // SAFETY: all-zero bytes are a valid `[u64; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_tlv_registered_n` (src/dyld.c:3664).
pub(super) static G_TLV_REGISTERED_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `tlv_is_registered` (src/dyld.c:3666).
pub(super) fn tlv_is_registered(mh: u64) -> i32 {
    todo!("port tlv_is_registered")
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

/// Port of C `tlv_find_sections` (src/dyld.c:3682).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tlv_find_sections(mh: u64, ts: *mut TlvSections) -> i32 {
    todo!("port tlv_find_sections")
}

/// Port of C `tlv_pack_descriptors` (src/dyld.c:3723).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tlv_pack_descriptors(ts: *const TlvSections, thunk: u64, key: u32) {
    todo!("port tlv_pack_descriptors")
}

/// Port of C `ocerz_tlv_register_image` (src/dyld.c:3742).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tlv_register_image(vm: *mut Vm, cache: *mut Cache, mh: u64, stack_top: u64) {
    todo!("port ocerz_tlv_register_image")
}

/// C `NATIVE_TLV_KEYS` (src/dyld.c:3790).
pub(super) const NATIVE_TLV_KEYS: u64 = DYN_DIMG_MAX + 1u64;

/// C `NATIVE_TLV_TABLE_BYTES` (src/dyld.c:3791).
pub(super) const NATIVE_TLV_TABLE_BYTES: u64 = (NATIVE_TLV_KEYS + 1u64) * 8u64;

/// C `static uint32_t[2050] g_native_tlv_size` (src/dyld.c:3793).
pub(super) static G_NATIVE_TLV_SIZE: crate::util::RacyCell<[u32; 2050]> =
    // SAFETY: all-zero bytes are a valid `[u32; 2050]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(uint32_t) g_native_tlv_keys` (src/dyld.c:3794).
pub(super) static G_NATIVE_TLV_KEYS: crate::util::RacyCell<AtomicU32> =
    // SAFETY: all-zero bytes are a valid `AtomicU32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `native_tlv_register_image` (src/dyld.c:3796).
pub(super) fn native_tlv_register_image(mh: u64) {
    todo!("port native_tlv_register_image")
}

/// Port of C `native_tlv_register_loaded` (src/dyld.c:3820).
pub(super) fn native_tlv_register_loaded(main_mh: u64) {
    todo!("port native_tlv_register_loaded")
}

/// Port of C `native_tlv_first_touch` (src/dyld.c:3827).
pub(super) fn native_tlv_first_touch(gs_base: u64, desc: u64, key: u32, off: u32, size: u32) -> u64 {
    todo!("port native_tlv_first_touch")
}

/// Port of C `ocerz_tlv_address` (src/dyld.c:3858).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn tlv_address(cpu: *mut Cpu, desc: u64) -> u64 {
    todo!("port ocerz_tlv_address")
}

/// Port of C `ocerz_tlv_release_thread` (src/dyld.c:3874).
pub fn tlv_release_thread(gs_base: u64) {
    todo!("port ocerz_tlv_release_thread")
}

/// Port of C `ocerz_tlv_register_closure` (src/dyld.c:3892).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tlv_register_closure(vm: *mut Vm, cache: *mut Cache, main_mh: u64, stack_top: u64) {
    todo!("port ocerz_tlv_register_closure")
}

/// Port of C `image_id_name` (src/dyld.c:3903).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn image_id_name(mh: u64) -> *const c_char {
    todo!("port image_id_name")
}

/// C `static int g_init_dlopen_restricted` (src/dyld.c:3921).
pub(super) static G_INIT_DLOPEN_RESTRICTED: AtomicI32 = AtomicI32::new(0);

/// C `static int g_foundation_inited` (src/dyld.c:3922).
pub(super) static G_FOUNDATION_INITED: AtomicI32 = AtomicI32::new(0);

/// Port of C `image_is_objc_core` (src/dyld.c:3923).
pub(super) fn image_is_objc_core(mh: u64) -> i32 {
    todo!("port image_is_objc_core")
}

/// Port of C `image_is_foundation` (src/dyld.c:3930).
pub(super) fn image_is_foundation(mh: u64) -> i32 {
    todo!("port image_is_foundation")
}

/// Port of C `run_image_inits` (src/dyld.c:3936).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn run_image_inits(vm: *mut Vm, mh: u64, ia: *const u64, stack_top: u64) {
    todo!("port run_image_inits")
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

/// Port of C `init_mark` (src/dyld.c:4018).
pub(super) fn init_mark(mh: u64) -> i32 {
    todo!("port init_mark")
}

/// Port of C `init_is_done` (src/dyld.c:4033).
pub(super) fn init_is_done(mh: u64) -> i32 {
    todo!("port init_is_done")
}

/// Port of C `is_umbrella_path` (src/dyld.c:4041).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn is_umbrella_path(p: *const c_char) -> i32 {
    todo!("port is_umbrella_path")
}

/// Port of C `init_mark_done_closure` (src/dyld.c:4046).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn init_mark_done_closure(cache: *mut Cache, mh: u64) {
    todo!("port init_mark_done_closure")
}

/// Port of C `upward_init_enabled` (src/dyld.c:4074).
pub(super) fn upward_init_enabled() -> i32 {
    todo!("port upward_init_enabled")
}

/// Port of C `dlopen_upward_enabled` (src/dyld.c:4081).
pub(super) fn dlopen_upward_enabled() -> i32 {
    todo!("port dlopen_upward_enabled")
}

/// Port of C `dylib_lc_is_init_dep` (src/dyld.c:4088).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dylib_lc_is_init_dep(lc: *const u8) -> i32 {
    todo!("port dylib_lc_is_init_dep")
}

/// Port of C `dylib_lc_is_upward_dep` (src/dyld.c:4101).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dylib_lc_is_upward_dep(lc: *const u8) -> i32 {
    todo!("port dylib_lc_is_upward_dep")
}

/// Port of C `init_collect` (src/dyld.c:4115).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn init_collect(cache: *mut Cache, mh: u64, list: *mut u64, n: *mut i32, cap: i32) {
    todo!("port init_collect")
}

/// C `INIT_CLOSURE_CAP` (src/dyld.c:4152).
pub(super) const INIT_CLOSURE_CAP: u64 = 4096u64;

/// Port of C `init_closure` (src/dyld.c:4154).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn init_closure(vm: *mut Vm, cache: *mut Cache, mh: u64, ia: *const u64, stack_top: u64) {
    todo!("port init_closure")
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

/// Port of C `init_upward_add` (src/dyld.c:4211).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn init_upward_add(up: *mut InitUpward, mh: u64) {
    todo!("port init_upward_add")
}

/// Port of C `run_init_phase` (src/dyld.c:4229).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn run_init_phase(
    vm: *mut Vm,
    cache: *mut Cache,
    mh: u64,
    ia: *const u64,
    stack_top: u64,
    skip_mh: u64,
    up: *mut InitUpward,
) {
    todo!("port run_init_phase")
}

/// Port of C `run_init_root` (src/dyld.c:4319).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn run_init_root(
    vm: *mut Vm,
    cache: *mut Cache,
    mh: u64,
    ia: *const u64,
    stack_top: u64,
    skip_mh: u64,
) {
    todo!("port run_init_root")
}
