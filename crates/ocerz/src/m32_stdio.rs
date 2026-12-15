//! m32's variadic stdio (printf and scanf families), the guest heap's entry points and errno
//! (include/ocerz/m32.h).
//!
//! An i386 variadic call leaves its arguments on the stack in order, and an i386 va_list is just a pointer to the
//! next one.  An Apple arm64 va_list is a pointer to 8-byte slots, one per argument.  m32_printf_slots walks a
//! format the way printf will, reads each argument at its i386 size and writes the slot arm64 printf expects: the
//! same format then runs on the host's v-form.  scanf's arguments are pointers the host writes through; where the
//! host would write more than the guest's variable holds (%ld, %zu, %p, %Lf) the slot points at a scratch cell that
//! is narrowed back after the call.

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
use crate::vm::Vm;

/// C `M32_MAX_SLOTS` (src/m32_stdio.c:29).
const M32_MAX_SLOTS: u64 = 64u64;

thread_local! {
    /// C `static __thread uint32_t t_errno` (src/m32_stdio.c:33).
    static T_ERRNO: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// Port of C `errno_slot` (src/m32_stdio.c:35).
fn errno_slot() -> u32 {
    todo!("port errno_slot")
}

/// Port of C `m32_save_errno` (src/m32_stdio.c:42).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_save_errno(cpu: *mut Cpu) {
    todo!("port m32_save_errno")
}

/// Port of C `m32_load_errno` (src/m32_stdio.c:52).
pub fn m32_load_errno() {
    todo!("port m32_load_errno")
}

/// Port of C `sp___error` (src/m32_stdio.c:57).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_u__error(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp___error")
}

/// Port of C `x87_ext_to_double` (src/m32_stdio.c:65).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_ext_to_double(p: *const u8) -> f64 {
    todo!("port x87_ext_to_double")
}

/// C `PA_NONE` (src/m32_stdio.c).
const PA_NONE: i64 = 0;

/// C `PA_I32` (src/m32_stdio.c).
const PA_I32: i64 = 1;

/// C `PA_U32` (src/m32_stdio.c).
const PA_U32: i64 = 2;

/// C `PA_I64` (src/m32_stdio.c).
const PA_I64: i64 = 3;

/// C `PA_F64` (src/m32_stdio.c).
const PA_F64: i64 = 4;

/// C `PA_LD` (src/m32_stdio.c).
const PA_LD: i64 = 5;

/// C `PA_STR` (src/m32_stdio.c).
const PA_STR: i64 = 6;

/// C `PA_OBJ` (src/m32_stdio.c).
const PA_OBJ: i64 = 7;

/// C `PA_PTR` (src/m32_stdio.c).
const PA_PTR: i64 = 8;

/// C `PA_N` (src/m32_stdio.c).
const PA_N: i64 = 9;

/// Port of C `pos_number` (src/m32_stdio.c:86).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pos_number(p: *mut *const c_char) -> i32 {
    todo!("port pos_number")
}

/// Port of C `positional_slots` (src/m32_stdio.c:98).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn positional_slots(fmt: *const c_char, ap: u32, slots: *mut u64, max: i32, who: *const c_char) -> i32 {
    todo!("port positional_slots")
}

// TODO(port): C macro WANT = ( pos , k ) do { if ( kind [ pos ] && kind [ pos ] != ( k ) ) goto refuse ; kind [ pos ] = ( k ) ; if ( ( pos ) > top ) top = ( pos ) ; } while ( 0 ) (src/m32_stdio.c:102)

/// Port of C `has_position` (src/m32_stdio.c:188).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn has_position(fmt: *const c_char) -> i32 {
    todo!("port has_position")
}

/// Port of C `m32_printf_slots` (src/m32_stdio.c:202).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_printf_slots(fmt: *const c_char, ap: u32, slots: *mut u64, max: i32, who: *const c_char) -> i32 {
    todo!("port m32_printf_slots")
}

// TODO(port): C macro TAKE32 = ( ) ( ap += 4 , m32_rd ( ap - 4 ) ) (src/m32_stdio.c:207)

// TODO(port): C macro TAKE64 = ( ) ( ap += 8 , ( uint64_t ) m32_rd ( ap - 8 ) | ( uint64_t ) m32_rd ( ap - 4 ) << 32 ) (src/m32_stdio.c:208)

// TODO(port): C macro PUT = ( v ) do { if ( n >= max ) goto too_many ; slots [ n ++ ] = ( uint64_t ) ( v ) ; } while ( 0 ) (src/m32_stdio.c:209)

/// Port of C `fmt_args` (src/m32_stdio.c:303).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fmt_args(
    cpu: *mut Cpu,
    fi: i32,
    vi: i32,
    fmt: *mut *const c_char,
    slots: *mut u64,
    who: *const c_char,
) -> i32 {
    todo!("port fmt_args")
}

// TODO(port): C function-like macro `M32_VA` at src/m32_stdio.c:313

// TODO(port): C function-like macro `RET` at src/m32_stdio.c:314

// TODO(port): C function-like macro `FAIL` at src/m32_stdio.c:315

/// Port of C `sp_printf` (src/m32_stdio.c:317).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_printf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_printf")
}

/// Port of C `sp_vprintf` (src/m32_stdio.c:323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vprintf")
}

/// Port of C `sp_fprintf` (src/m32_stdio.c:329).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fprintf")
}

/// Port of C `sp_vfprintf` (src/m32_stdio.c:335).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vfprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vfprintf")
}

/// Port of C `sp_dprintf` (src/m32_stdio.c:341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dprintf")
}

/// Port of C `sp_sprintf` (src/m32_stdio.c:347).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sprintf")
}

/// Port of C `sp_vsprintf` (src/m32_stdio.c:353).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vsprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vsprintf")
}

/// Port of C `sp_snprintf` (src/m32_stdio.c:359).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_snprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_snprintf")
}

/// Port of C `sp_vsnprintf` (src/m32_stdio.c:366).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vsnprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vsnprintf")
}

/// Port of C `sp_sprintf_chk` (src/m32_stdio.c:374).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sprintf_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sprintf_chk")
}

/// Port of C `sp_vsprintf_chk` (src/m32_stdio.c:380).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vsprintf_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vsprintf_chk")
}

/// Port of C `sp_snprintf_chk` (src/m32_stdio.c:386).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_snprintf_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_snprintf_chk")
}

/// Port of C `sp_vsnprintf_chk` (src/m32_stdio.c:393).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vsnprintf_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vsnprintf_chk")
}

/// Port of C `asprintf_common` (src/m32_stdio.c:400).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn asprintf_common(cpu: *mut Cpu, vi: i32) -> i32 {
    todo!("port asprintf_common")
}

/// Port of C `sp_asprintf` (src/m32_stdio.c:411).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_asprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_asprintf")
}

/// Port of C `sp_vasprintf` (src/m32_stdio.c:412).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vasprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vasprintf")
}

/// Port of C `sp_syslog` (src/m32_stdio.c:413).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_syslog(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_syslog")
}

/// C `ScanBack` (m32_stdio.c:423).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ScanBack {
    pub guest: u32,
    pub kind: i32,
    pub cell: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ScanBack, guest) == 0);
    assert!(core::mem::offset_of!(ScanBack, kind) == 4);
    assert!(core::mem::offset_of!(ScanBack, cell) == 8);
    assert!(core::mem::size_of::<ScanBack>() == 16);
    assert!(core::mem::align_of::<ScanBack>() == 8);
};

impl Default for ScanBack {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `scan_slots` (src/m32_stdio.c:425).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn scan_slots(
    fmt: *const c_char,
    ap: u32,
    slots: *mut u64,
    back: *mut ScanBack,
    nback: *mut i32,
    who: *const c_char,
) -> i32 {
    todo!("port scan_slots")
}

/// Port of C `scan_back` (src/m32_stdio.c:487).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn scan_back(back: *const ScanBack, nback: i32) {
    todo!("port scan_back")
}

/// Port of C `scan_common` (src/m32_stdio.c:511).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn scan_common(
    cpu: *mut Cpu,
    fi: i32,
    vi: i32,
    call: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> i32>,
    src: *mut c_void,
    who: *const c_char,
) -> i32 {
    todo!("port scan_common")
}

/// Port of C `call_vsscanf` (src/m32_stdio.c:525).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn call_vsscanf(src: *mut c_void, fmt: *const c_char, ap: *mut c_void) -> i32 {
    todo!("port call_vsscanf")
}

/// Port of C `call_vfscanf` (src/m32_stdio.c:526).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn call_vfscanf(src: *mut c_void, fmt: *const c_char, ap: *mut c_void) -> i32 {
    todo!("port call_vfscanf")
}

/// Port of C `sp_sscanf` (src/m32_stdio.c:527).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sscanf")
}

/// Port of C `sp_vsscanf` (src/m32_stdio.c:528).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vsscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vsscanf")
}

/// Port of C `sp_fscanf` (src/m32_stdio.c:529).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fscanf")
}

/// Port of C `sp_vfscanf` (src/m32_stdio.c:530).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vfscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vfscanf")
}

/// Port of C `sp_scanf` (src/m32_stdio.c:531).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_scanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_scanf")
}

/// Port of C `wide_format` (src/m32_stdio.c:534).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn wide_format(f: u32, fmt: *mut c_char) -> *const i32 {
    todo!("port wide_format")
}

/// Port of C `wscan_common` (src/m32_stdio.c:544).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn wscan_common(cpu: *mut Cpu, vi: i32, who: *const c_char) -> i32 {
    todo!("port wscan_common")
}

/// Port of C `sp_vswscanf` (src/m32_stdio.c:559).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vswscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vswscanf")
}

/// Port of C `sp_swscanf` (src/m32_stdio.c:560).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_swscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_swscanf")
}

/// Port of C `wprint_common` (src/m32_stdio.c:562).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn wprint_common(cpu: *mut Cpu, vi: i32, who: *const c_char) -> i32 {
    todo!("port wprint_common")
}

/// Port of C `sp_vswprintf` (src/m32_stdio.c:573).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vswprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vswprintf")
}

/// Port of C `sp_swprintf` (src/m32_stdio.c:574).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_swprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_swprintf")
}

/// C `static uint32_t g_zone_cell` (src/m32_stdio.c:583).
static G_ZONE_CELL: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_gzone` (src/m32_stdio.c:584).
static G_GZONE: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t[64] g_thunk` (src/m32_stdio.c:585).
static G_THUNK: crate::util::RacyCell<[u32; 64]> =
    // SAFETY: all-zero bytes are a valid `[u32; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `the_zone` (src/m32_stdio.c:587).
fn the_zone() -> u32 {
    todo!("port the_zone")
}

/// Port of C `is_ours` (src/m32_stdio.c:593).
fn is_ours(p: u32) -> i32 {
    todo!("port is_ours")
}

/// Port of C `zone_thunk` (src/m32_stdio.c:596).
fn zone_thunk(off: u32) -> u32 {
    todo!("port zone_thunk")
}

/// C `static uint32_t g_pm_thunk` (src/m32_stdio.c:620).
static G_PM_THUNK: AtomicU32 = AtomicU32::new(0);

/// Port of C `memalign_thunk` (src/m32_stdio.c:621).
fn memalign_thunk() -> u32 {
    todo!("port memalign_thunk")
}

/// Port of C `zone_memalign_ok` (src/m32_stdio.c:654).
fn zone_memalign_ok() -> i32 {
    todo!("port zone_memalign_ok")
}

/// Port of C `to_zone` (src/m32_stdio.c:657).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn to_zone(cpu: *mut Cpu, off: u32) -> i32 {
    todo!("port to_zone")
}

/// Port of C `sp_malloc` (src/m32_stdio.c:663).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_malloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_malloc")
}

/// Port of C `sp_calloc` (src/m32_stdio.c:664).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_calloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_calloc")
}

/// Port of C `sp_valloc` (src/m32_stdio.c:668).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_valloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_valloc")
}

/// Port of C `sp_free` (src/m32_stdio.c:674).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_free(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_free")
}

/// Port of C `sp_realloc` (src/m32_stdio.c:682).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_realloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_realloc")
}

/// Port of C `sp_reallocf` (src/m32_stdio.c:699).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_reallocf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_reallocf")
}

/// Port of C `sp_posix_memalign` (src/m32_stdio.c:708).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_posix_memalign(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_posix_memalign")
}

/// Port of C `sp_malloc_size` (src/m32_stdio.c:733).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_malloc_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_malloc_size")
}

/// Port of C `sp_malloc_good_size` (src/m32_stdio.c:740).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_malloc_good_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_malloc_good_size")
}

/// Port of C `sp_malloc_default_zone` (src/m32_stdio.c:741).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_malloc_default_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_malloc_default_zone")
}

/// Port of C `sp_zone_register` (src/m32_stdio.c:742).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_register(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_register")
}

/// Port of C `sp_zone_unregister` (src/m32_stdio.c:758).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_unregister(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_unregister")
}

/// Port of C `zone_call` (src/m32_stdio.c:768).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn zone_call(cpu: *mut Cpu, off: u32) -> i32 {
    todo!("port zone_call")
}

/// Port of C `guest_zone_arg` (src/m32_stdio.c:774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_zone_arg(cpu: *mut Cpu) -> i32 {
    todo!("port guest_zone_arg")
}

/// Port of C `sp_zone_malloc` (src/m32_stdio.c:775).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_malloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_malloc")
}

/// Port of C `sp_zone_calloc` (src/m32_stdio.c:776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_calloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_calloc")
}

/// Port of C `sp_zone_valloc` (src/m32_stdio.c:777).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_valloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_valloc")
}

/// Port of C `sp_zone_free` (src/m32_stdio.c:778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_free(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_free")
}

/// Port of C `sp_zone_realloc` (src/m32_stdio.c:788).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_realloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_realloc")
}

/// Port of C `sp_zone_memalign` (src/m32_stdio.c:789).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_memalign(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_memalign")
}

/// Port of C `sp_noop0` (src/m32_stdio.c:790).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_noop0(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_noop0")
}

/// Port of C `sp_zone_from_ptr` (src/m32_stdio.c:791).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zone_from_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zone_from_ptr")
}

/// Port of C `sp_strdup` (src/m32_stdio.c:797).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strdup(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strdup")
}

/// Port of C `sp_strndup` (src/m32_stdio.c:802).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strndup(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strndup")
}

/// Port of C `sp_realpath` (src/m32_stdio.c:815).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_realpath(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_realpath")
}

/// Port of C `sp_getcwd` (src/m32_stdio.c:828).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getcwd(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getcwd")
}

/// Port of C `m32_file` (src/m32_stdio.c:848).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_file(host_file: *mut c_void) -> u32 {
    todo!("port m32_file")
}

/// Port of C `src_conv` (src/m32_stdio.c:862).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn src_conv(cpu: *mut Cpu, nform: i32, wide_src: i32) -> i32 {
    todo!("port src_conv")
}

/// Port of C `sp_wcsrtombs` (src/m32_stdio.c:879).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_wcsrtombs(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_wcsrtombs")
}

/// Port of C `sp_wcsnrtombs` (src/m32_stdio.c:880).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_wcsnrtombs(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_wcsnrtombs")
}

/// Port of C `sp_mbsrtowcs` (src/m32_stdio.c:881).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mbsrtowcs(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mbsrtowcs")
}

/// Port of C `sp_mbsnrtowcs` (src/m32_stdio.c:882).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mbsnrtowcs(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mbsnrtowcs")
}

/// Port of C `sp___srget` (src/m32_stdio.c:888).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_u__srget(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp___srget")
}

/// C `const M32SpecialEntry[59] m32_stdio_specials`.
pub static M32_STDIO_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
