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

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cpu::Cpu;
use crate::m32::M32Export;
use crate::m32_sig::M32Sig;
use crate::m32_sig::M32Type;
use crate::vm::Vm;

/// Port of C `scalar_size` (src/m32_cross.c:32).
fn scalar_size(c: c_char, guest: i32) -> i32 {
    todo!("port scalar_size")
}

/// Port of C `parse_members` (src/m32_cross.c:52).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn parse_members(
    s: *const c_char,
    guest: i32,
    t: *mut M32Type,
    off: *mut u32,
    align: *mut u32,
) -> *const c_char {
    todo!("port parse_members")
}

/// Port of C `parse_type` (src/m32_cross.c:106).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn parse_type(s: *const c_char, guest: i32, t: *mut M32Type) -> *const c_char {
    todo!("port parse_type")
}

/// Port of C `m32_sig_parse` (src/m32_cross.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_sig_parse(notation: *const c_char, guest: i32) -> *mut M32Sig {
    todo!("port m32_sig_parse")
}

/// C `HostCall` (m32_cross.c:174).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostCall {
    pub x: [u64; 8],
    pub v: [u64; 8],
    pub stack: [u8; 512],
    pub sp: u32,
    pub nx: i32,
    pub nv: i32,
    pub scratch: [u8; 1024],
    pub scratch_used: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(HostCall, x) == 0);
    assert!(core::mem::offset_of!(HostCall, v) == 64);
    assert!(core::mem::offset_of!(HostCall, stack) == 128);
    assert!(core::mem::offset_of!(HostCall, sp) == 640);
    assert!(core::mem::offset_of!(HostCall, nx) == 644);
    assert!(core::mem::offset_of!(HostCall, nv) == 648);
    assert!(core::mem::offset_of!(HostCall, scratch) == 652);
    assert!(core::mem::offset_of!(HostCall, scratch_used) == 1676);
    assert!(core::mem::size_of::<HostCall>() == 1680);
    assert!(core::mem::align_of::<HostCall>() == 8);
};

impl Default for HostCall {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `put_stack` (src/m32_cross.c:183).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn put_stack(h: *mut HostCall, p: *const c_void, size: u32, align: u32) {
    todo!("port put_stack")
}

/// Port of C `put_int` (src/m32_cross.c:191).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn put_int(h: *mut HostCall, v: u64, size: u32) {
    todo!("port put_int")
}

/// Port of C `put_fp` (src/m32_cross.c:199).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn put_fp(h: *mut HostCall, bits: u64, size: u32) {
    todo!("port put_fp")
}

/// Port of C `scratch` (src/m32_cross.c:207).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn scratch(h: *mut HostCall, size: u32) -> *mut c_void {
    todo!("port scratch")
}

/// Port of C `m32_is_hfa` (src/m32_cross.c:217).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_is_hfa(t: *const M32Type) -> i32 {
    todo!("port m32_is_hfa")
}

/// Port of C `put_struct` (src/m32_cross.c:227).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn put_struct(h: *mut HostCall, buf: *const u8, t: *const M32Type) {
    todo!("port put_struct")
}

/// Port of C `fbits` (src/m32_cross.c:263).
fn fbits(v: u32) -> f64 {
    todo!("port fbits")
}

/// Port of C `dbits` (src/m32_cross.c:264).
fn dbits(v: u64) -> f64 {
    todo!("port dbits")
}

/// Port of C `bitsd` (src/m32_cross.c:265).
fn bitsd(d: f64) -> u64 {
    todo!("port bitsd")
}

/// Port of C `bitsf` (src/m32_cross.c:266).
fn bitsf(f: f32) -> u32 {
    todo!("port bitsf")
}

/// C `static uint64_t * g_tags` (src/m32_cross.c:272).
static G_TAGS: core::sync::atomic::AtomicPtr<u64> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_ntags` (src/m32_cross.c:273).
static G_NTAGS: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_tag_cap` (src/m32_cross.c:273).
static G_TAG_CAP: AtomicU32 = AtomicU32::new(0);

// TODO(port): initializer at src/m32_cross.c:274
/// C `static pthread_mutex_t g_tag_lock` (src/m32_cross.c:274).
static G_TAG_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_tag_guest` (src/m32_cross.c:276).
pub fn m32_tag_guest(host: u64) -> u32 {
    todo!("port m32_tag_guest")
}

/// Port of C `m32_tag_host` (src/m32_cross.c:306).
pub fn m32_tag_host(guest: u32) -> u64 {
    todo!("port m32_tag_host")
}

/// Port of C `m32_tag_free` (src/m32_cross.c:314).
pub fn m32_tag_free(guest: u32) {
    todo!("port m32_tag_free")
}

/// Port of C `m32_scalar_in` (src/m32_cross.c:323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_scalar_in(g: c_char, h: c_char, raw: u64, fn_: *const c_char, argno: i32) -> u64 {
    todo!("port m32_scalar_in")
}

/// Port of C `m32_scalar_out` (src/m32_cross.c:364).
pub fn m32_scalar_out(g: c_char, h: c_char, raw: u64) -> u64 {
    todo!("port m32_scalar_out")
}

/// Port of C `struct_in` (src/m32_cross.c:394).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn struct_in(
    g: *const M32Type,
    h: *const M32Type,
    gbuf: *const u8,
    hbuf: *mut u8,
    fn_: *const c_char,
    argno: i32,
) {
    todo!("port struct_in")
}

/// Port of C `struct_out` (src/m32_cross.c:404).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn struct_out(g: *const M32Type, h: *const M32Type, hbuf: *const u8, gbuf: *mut u8) {
    todo!("port struct_out")
}

/// Port of C `m32_struct_in_regs` (src/m32_cross.c:416).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_struct_in_regs(t: *const M32Type) -> i32 {
    todo!("port m32_struct_in_regs")
}

/// C `UNWRITTEN` (src/m32_cross.c:421).
const UNWRITTEN: u64 = 0x5752495445u64;

/// C `Writeback` (m32_cross.c:423).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Writeback {
    pub cls: c_char,
    pub guest: u32,
    pub cell: *mut u64,
    pub gt: *const M32Type,
    pub ht: *const M32Type,
    pub n: u32,
    pub pk: *const Packed,
}

const _: () = {
    assert!(core::mem::offset_of!(Writeback, cls) == 0);
    assert!(core::mem::offset_of!(Writeback, guest) == 4);
    assert!(core::mem::offset_of!(Writeback, cell) == 8);
    assert!(core::mem::offset_of!(Writeback, gt) == 16);
    assert!(core::mem::offset_of!(Writeback, ht) == 24);
    assert!(core::mem::offset_of!(Writeback, n) == 32);
    assert!(core::mem::offset_of!(Writeback, pk) == 40);
    assert!(core::mem::size_of::<Writeback>() == 48);
    assert!(core::mem::align_of::<Writeback>() == 8);
};

impl Default for Writeback {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `Packed` (m32_cross.c:441).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Packed {
    pub steps: *const c_char,
    pub gsize: u16,
    pub hsize: u16,
}

// SAFETY: values of this type sit in immutable static tables and point only at static data.
unsafe impl Sync for Packed {}

const _: () = {
    assert!(core::mem::offset_of!(Packed, steps) == 0);
    assert!(core::mem::offset_of!(Packed, gsize) == 8);
    assert!(core::mem::offset_of!(Packed, hsize) == 10);
    assert!(core::mem::size_of::<Packed>() == 16);
    assert!(core::mem::align_of::<Packed>() == 8);
};

impl Default for Packed {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_cross.c:442
/// C `static const Packed k_track` (src/m32_cross.c:442).
static K_TRACK: Packed =
    // SAFETY: placeholder until the table is ported; all-zero bytes are a valid `Packed`.
    unsafe { core::mem::zeroed() };

// TODO(port): initializer at src/m32_cross.c:443
/// C `static const Packed k_menu` (src/m32_cross.c:443).
static K_MENU: Packed =
    // SAFETY: placeholder until the table is ported; all-zero bytes are a valid `Packed`.
    unsafe { core::mem::zeroed() };

// TODO(port): initializer at src/m32_cross.c:444
/// C `static const Packed k_text` (src/m32_cross.c:444).
static K_TEXT: Packed =
    // SAFETY: placeholder until the table is ported; all-zero bytes are a valid `Packed`.
    unsafe { core::mem::zeroed() };

// TODO(port): initializer at src/m32_cross.c:445
/// C `static const Packed k_window` (src/m32_cross.c:445).
static K_WINDOW: Packed =
    // SAFETY: placeholder until the table is ported; all-zero bytes are a valid `Packed`.
    unsafe { core::mem::zeroed() };

// TODO(port): initializer at src/m32_cross.c:446
/// C `static const Packed k_sbtrack` (src/m32_cross.c:446).
static K_SBTRACK: Packed =
    // SAFETY: placeholder until the table is ported; all-zero bytes are a valid `Packed`.
    unsafe { core::mem::zeroed() };

// TODO(port): initializer at src/m32_cross.c:447
/// C `static const Packed k_title` (src/m32_cross.c:447).
static K_TITLE: Packed =
    // SAFETY: placeholder until the table is ported; all-zero bytes are a valid `Packed`.
    unsafe { core::mem::zeroed() };

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_cross.c:448:14)` (m32_cross.c:448).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GPackedT {
    pub name: *const c_char,
    pub arg: i8,
    pub out: i8,
    pub p: *const Packed,
}

const _: () = {
    assert!(core::mem::offset_of!(GPackedT, name) == 0);
    assert!(core::mem::offset_of!(GPackedT, arg) == 8);
    assert!(core::mem::offset_of!(GPackedT, out) == 9);
    assert!(core::mem::offset_of!(GPackedT, p) == 16);
    assert!(core::mem::size_of::<GPackedT>() == 24);
    assert!(core::mem::align_of::<GPackedT>() == 8);
};

impl Default for GPackedT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_cross.c:448
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/m32_cross.c:448:14)[22] g_packed` (src/m32_cross.c:448).
static G_PACKED: crate::util::RacyCell<[GPackedT; 22]> =
    // SAFETY: all-zero bytes are a valid `[GPackedT; 22]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `packed_layout` (src/m32_cross.c:463).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn packed_layout(name: *const c_char, arg: i32, out: *mut i32) -> *const Packed {
    todo!("port packed_layout")
}

/// Port of C `packed_copy` (src/m32_cross.c:477).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn packed_copy(p: *const Packed, g: *mut u8, h: *mut u8, in_: i32) {
    todo!("port packed_copy")
}

/// C `FloatArray` (m32_cross.c:531).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FloatArray {
    pub name: *const c_char,
    pub arg: i8,
    pub per: i8,
    pub count_word: i8,
    pub space_word: i8,
    pub array_word: i8,
    pub fixed: i8,
    pub out: i8,
}

const _: () = {
    assert!(core::mem::offset_of!(FloatArray, name) == 0);
    assert!(core::mem::offset_of!(FloatArray, arg) == 8);
    assert!(core::mem::offset_of!(FloatArray, per) == 9);
    assert!(core::mem::offset_of!(FloatArray, count_word) == 10);
    assert!(core::mem::offset_of!(FloatArray, space_word) == 11);
    assert!(core::mem::offset_of!(FloatArray, array_word) == 12);
    assert!(core::mem::offset_of!(FloatArray, fixed) == 13);
    assert!(core::mem::offset_of!(FloatArray, out) == 14);
    assert!(core::mem::size_of::<FloatArray>() == 16);
    assert!(core::mem::align_of::<FloatArray>() == 8);
};

impl Default for FloatArray {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_cross.c:535
/// C `static const FloatArray[41] g_float_arrays` (src/m32_cross.c:535).
static G_FLOAT_ARRAYS: crate::util::RacyCell<[FloatArray; 41]> =
    // SAFETY: all-zero bytes are a valid `[FloatArray; 41]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `float_array_rules` (src/m32_cross.c:582).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn float_array_rules(g: *mut M32Sig, name: *const c_char) {
    todo!("port float_array_rules")
}

/// Port of C `float_array_count` (src/m32_cross.c:598).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn float_array_count(f: *const FloatArray, esp: u32, out: *mut i32) -> i32 {
    todo!("port float_array_count")
}

// TODO(port): initializer at src/m32_cross.c:621
/// C `static pthread_mutex_t g_sig_lock` (src/m32_cross.c:621).
static G_SIG_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `log_glerr` (src/m32_cross.c:625).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn log_glerr(name: *const c_char, x: *const u64, caller: u32) {
    todo!("port log_glerr")
}

/// Port of C `log_glnan` (src/m32_cross.c:675).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn log_glnan(name: *const c_char, x: *const u64, caller: u32) {
    todo!("port log_glnan")
}

/// Port of C `dump_frame` (src/m32_cross.c:704).
fn dump_frame() {
    todo!("port dump_frame")
}

/// C `static int g_trace` (src/m32_cross.c:757).
static G_TRACE: AtomicI32 = AtomicI32::new(0);

/// C `static unsigned int g_frame_draws` (src/m32_cross.c:758).
static G_FRAME_DRAWS: AtomicU32 = AtomicU32::new(0);

/// Port of C `trace_flush` (src/m32_cross.c:759).
fn trace_flush() {
    todo!("port trace_flush")
}

/// Port of C `trace_draw` (src/m32_cross.c:778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn trace_draw(name: *const c_char, x: *const u64) {
    todo!("port trace_draw")
}

/// Port of C `trace_clear` (src/m32_cross.c:822).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn trace_clear(x: *const u64) {
    todo!("port trace_clear")
}

/// Port of C `count_gl` (src/m32_cross.c:838).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn count_gl(name: *const c_char) {
    todo!("port count_gl")
}

/// Port of C `log_cfdesc` (src/m32_cross.c:896).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn log_cfdesc(p: *mut c_void) {
    todo!("port log_cfdesc")
}

thread_local! {
    /// C `__thread void * m32_cross_self`.
    pub static M32_CROSS_SELF: core::cell::Cell<*mut c_void> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

/// Port of C `m32_export_sigs` (src/m32_cross.c:919).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_export_sigs(e: *mut M32Export) -> i32 {
    todo!("port m32_export_sigs")
}

/// Port of C `m32_cross` (src/m32_cross.c:940).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_cross(vm: *mut Vm, cpu: *mut Cpu, e: *mut M32Export) -> i32 {
    todo!("port m32_cross")
}
