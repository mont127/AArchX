//! m32's hand-written libSystem entry points (include/ocerz/m32.h): the ones whose 32-bit and 64-bit
//! forms differ in layout, that allocate for the caller, that take variadic arguments, or that exist only on i386.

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
use crate::m32::M32Special;
use crate::m32::M32SpecialEntry;
use crate::vm::Vm;

/// Port of C `log_exit` (src/m32_libsystem.c:46).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn log_exit(cpu: *mut Cpu, how: *const c_char) {
    todo!("port log_exit")
}

/// Port of C `sp_exit` (src/m32_libsystem.c:65).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_exit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_exit")
}

/// Port of C `sp__exit` (src/m32_libsystem.c:72).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_u_exit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp__exit")
}

/// Port of C `sp_SetFrontProcess` (src/m32_libsystem.c:83).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_front_process(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetFrontProcess")
}

/// Port of C `sp_CPSGetCurrentProcess` (src/m32_libsystem.c:104).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cpsget_current_process(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CPSGetCurrentProcess")
}

/// Port of C `sp_CPSEnableForegroundOperation` (src/m32_libsystem.c:114).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cpsenable_foreground_operation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CPSEnableForegroundOperation")
}

/// Port of C `sp_ok0` (src/m32_libsystem.c:127).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_ok0(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ok0")
}

/// Port of C `sp_stub_binder` (src/m32_libsystem.c:133).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_stub_binder(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_stub_binder")
}

// TODO(port): C function-like macro `ARG64` at src/m32_libsystem.c:142

/// Port of C `argd` (src/m32_libsystem.c:143).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn argd(cpu: *mut Cpu, n: i32) -> f64 {
    todo!("port argd")
}

/// Port of C `argf` (src/m32_libsystem.c:144).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn argf(cpu: *mut Cpu, n: i32) -> f32 {
    todo!("port argf")
}

// TODO(port): C function-like macro `RET64` at src/m32_libsystem.c:145

// TODO(port): C function-like macro `RETV_PLAIN` at src/m32_libsystem.c:146

/// Port of C `sp_udivdi3` (src/m32_libsystem.c:147).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_udivdi3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_udivdi3")
}

/// Port of C `sp_umoddi3` (src/m32_libsystem.c:148).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_umoddi3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_umoddi3")
}

/// Port of C `sp_divdi3` (src/m32_libsystem.c:149).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_divdi3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_divdi3")
}

/// Port of C `sp_moddi3` (src/m32_libsystem.c:150).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_moddi3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_moddi3")
}

/// Port of C `sp_muldi3` (src/m32_libsystem.c:151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_muldi3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_muldi3")
}

/// Port of C `sp_ashldi3` (src/m32_libsystem.c:152).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_ashldi3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ashldi3")
}

/// Port of C `sp_ashrdi3` (src/m32_libsystem.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_ashrdi3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ashrdi3")
}

/// Port of C `sp_lshrdi3` (src/m32_libsystem.c:154).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_lshrdi3(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_lshrdi3")
}

/// Port of C `sp_cmpdi2` (src/m32_libsystem.c:155).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cmpdi2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_cmpdi2")
}

/// Port of C `sp_ucmpdi2` (src/m32_libsystem.c:156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_ucmpdi2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ucmpdi2")
}

/// Port of C `sp_fixunsdfdi` (src/m32_libsystem.c:157).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fixunsdfdi(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fixunsdfdi")
}

/// Port of C `sp_fixunssfdi` (src/m32_libsystem.c:158).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fixunssfdi(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fixunssfdi")
}

/// Port of C `sp_fixdfdi` (src/m32_libsystem.c:159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fixdfdi(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fixdfdi")
}

/// Port of C `sp_fixsfdi` (src/m32_libsystem.c:160).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fixsfdi(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fixsfdi")
}

/// Port of C `sp_floatdidf` (src/m32_libsystem.c:161).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_floatdidf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_floatdidf")
}

/// Port of C `sp_floatundidf` (src/m32_libsystem.c:162).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_floatundidf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_floatundidf")
}

/// Port of C `sp_floatdisf` (src/m32_libsystem.c:163).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_floatdisf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_floatdisf")
}

/// Port of C `sp_floatundisf` (src/m32_libsystem.c:164).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_floatundisf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_floatundisf")
}

/// Port of C `sp_bzero` (src/m32_libsystem.c:165).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bzero(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_bzero")
}

/// Port of C `sp_memcpy_chk` (src/m32_libsystem.c:175).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_memcpy_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_memcpy_chk")
}

/// Port of C `sp_memset_chk` (src/m32_libsystem.c:183).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_memset_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_memset_chk")
}

/// Port of C `sp_strcpy_chk` (src/m32_libsystem.c:191).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strcpy_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strcpy_chk")
}

/// Port of C `sp_stpcpy_chk` (src/m32_libsystem.c:198).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_stpcpy_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_stpcpy_chk")
}

/// Port of C `sp_strcat_chk` (src/m32_libsystem.c:205).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strcat_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strcat_chk")
}

/// Port of C `sp_strncpy_chk` (src/m32_libsystem.c:212).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strncpy_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strncpy_chk")
}

/// Port of C `sp_strncat_chk` (src/m32_libsystem.c:219).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strncat_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strncat_chk")
}

/// Port of C `sp_strlcpy_chk` (src/m32_libsystem.c:226).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strlcpy_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strlcpy_chk")
}

/// Port of C `sp_strlcat_chk` (src/m32_libsystem.c:231).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strlcat_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strlcat_chk")
}

// TODO(port): C function-like macro `RETV` at src/m32_libsystem.c:239

/// Port of C `w16` (src/m32_libsystem.c:241).
fn w16(g: u32, v: u16) {
    todo!("port w16")
}

/// Port of C `w64` (src/m32_libsystem.c:242).
fn w64(g: u32, v: u64) {
    todo!("port w64")
}

/// Port of C `ts_out` (src/m32_libsystem.c:243).
fn ts_out(g: u32, t: libc::timespec) {
    todo!("port ts_out")
}

/// Port of C `stat_out` (src/m32_libsystem.c:246).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn stat_out(g: u32, h: *const libc::stat, inode64: i32) {
    todo!("port stat_out")
}

/// Port of C `stat_common` (src/m32_libsystem.c:263).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn stat_common(cpu: *mut Cpu, which: i32, inode64: i32) -> i32 {
    todo!("port stat_common")
}

/// Port of C `sp_stat` (src/m32_libsystem.c:272).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_stat(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_stat")
}

/// Port of C `sp_lstat` (src/m32_libsystem.c:273).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_lstat(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_lstat")
}

/// Port of C `sp_fstat` (src/m32_libsystem.c:274).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fstat(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fstat")
}

/// Port of C `sp_stat64` (src/m32_libsystem.c:275).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_stat64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_stat64")
}

/// Port of C `sp_lstat64` (src/m32_libsystem.c:276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_lstat64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_lstat64")
}

/// Port of C `sp_fstat64` (src/m32_libsystem.c:277).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fstat64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fstat64")
}

/// Port of C `statfs_common` (src/m32_libsystem.c:282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn statfs_common(cpu: *mut Cpu, fd: i32, inode64: i32) -> i32 {
    todo!("port statfs_common")
}

/// Port of C `sp_statfs` (src/m32_libsystem.c:306).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_statfs(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_statfs")
}

/// Port of C `sp_fstatfs` (src/m32_libsystem.c:307).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fstatfs(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fstatfs")
}

/// Port of C `sp_statfs64` (src/m32_libsystem.c:308).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_statfs64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_statfs64")
}

/// Port of C `sp_fstatfs64` (src/m32_libsystem.c:309).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fstatfs64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fstatfs64")
}

// TODO(port): initializer at src/m32_libsystem.c:312
/// C `static pthread_mutex_t g_dir_lock` (src/m32_libsystem.c:312).
static G_DIR_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_libsystem.c:313:8)` (m32_libsystem.c:313).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GDirbufsT {
    pub dir: *mut c_void,
    pub buf: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GDirbufsT, dir) == 0);
    assert!(core::mem::offset_of!(GDirbufsT, buf) == 8);
    assert!(core::mem::size_of::<GDirbufsT>() == 16);
    assert!(core::mem::align_of::<GDirbufsT>() == 8);
};

impl Default for GDirbufsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_libsystem.c:313:8)[256] g_dirbufs` (src/m32_libsystem.c:313).
static G_DIRBUFS: crate::util::RacyCell<[GDirbufsT; 256]> =
    // SAFETY: all-zero bytes are a valid `[GDirbufsT; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `dir_buffer` (src/m32_libsystem.c:314).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dir_buffer(dir: *mut c_void) -> u32 {
    todo!("port dir_buffer")
}

/// Port of C `dirent_out` (src/m32_libsystem.c:331).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dirent_out(g: u32, e: *const libc::dirent, inode64: i32) {
    todo!("port dirent_out")
}

/// Port of C `readdir_common` (src/m32_libsystem.c:345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn readdir_common(cpu: *mut Cpu, inode64: i32) -> i32 {
    todo!("port readdir_common")
}

/// Port of C `sp_readdir` (src/m32_libsystem.c:354).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_readdir(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_readdir")
}

/// Port of C `sp_readdir64` (src/m32_libsystem.c:355).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_readdir64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_readdir64")
}

/// Port of C `readdir_r_common` (src/m32_libsystem.c:356).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn readdir_r_common(cpu: *mut Cpu, inode64: i32) -> i32 {
    todo!("port readdir_r_common")
}

/// Port of C `sp_readdir_r` (src/m32_libsystem.c:366).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_readdir_r(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_readdir_r")
}

/// Port of C `sp_readdir_r64` (src/m32_libsystem.c:367).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_readdir_r64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_readdir_r64")
}

/// C `ScandirCmp` (m32_libsystem.c:370).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ScandirCmp {
    pub vm: *mut Vm,
    pub fn_: u32,
    pub slots: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(ScandirCmp, vm) == 0);
    assert!(core::mem::offset_of!(ScandirCmp, fn_) == 8);
    assert!(core::mem::offset_of!(ScandirCmp, slots) == 12);
    assert!(core::mem::size_of::<ScandirCmp>() == 16);
    assert!(core::mem::align_of::<ScandirCmp>() == 8);
};

impl Default for ScandirCmp {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `scandir_cmp` (src/m32_libsystem.c:371).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn scandir_cmp(t: *mut c_void, a: *const c_void, b: *const c_void) -> i32 {
    todo!("port scandir_cmp")
}

/// Port of C `scandir_common` (src/m32_libsystem.c:379).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn scandir_common(vm: *mut Vm, cpu: *mut Cpu, inode64: i32) -> i32 {
    todo!("port scandir_common")
}

/// Port of C `sp_scandir` (src/m32_libsystem.c:413).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_scandir(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_scandir")
}

/// Port of C `sp_scandir64` (src/m32_libsystem.c:414).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_scandir64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_scandir64")
}

/// Port of C `alphasort_common` (src/m32_libsystem.c:415).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn alphasort_common(cpu: *mut Cpu, name: u32) -> i32 {
    todo!("port alphasort_common")
}

/// Port of C `sp_alphasort` (src/m32_libsystem.c:421).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_alphasort(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_alphasort")
}

/// Port of C `sp_alphasort64` (src/m32_libsystem.c:422).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_alphasort64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_alphasort64")
}

/// Port of C `sp_closedir` (src/m32_libsystem.c:423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_closedir(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_closedir")
}

/// Port of C `tm_out` (src/m32_libsystem.c:435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn tm_out(g: u32, h: *const libc::tm) {
    todo!("port tm_out")
}

/// Port of C `tm_in` (src/m32_libsystem.c:441).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn tm_in(g: u32, h: *mut libc::tm) {
    todo!("port tm_in")
}

/// Port of C `time_in` (src/m32_libsystem.c:449).
fn time_in(g: u32) -> i64 {
    todo!("port time_in")
}

thread_local! {
    /// C `static __thread uint32_t t_tm` (src/m32_libsystem.c:450).
    static T_TM: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// Port of C `sp_gmtime_r` (src/m32_libsystem.c:451).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gmtime_r(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_gmtime_r")
}

/// Port of C `sp_localtime_r` (src/m32_libsystem.c:460).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_localtime_r(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_localtime_r")
}

/// Port of C `sp_gmtime` (src/m32_libsystem.c:469).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gmtime(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_gmtime")
}

/// Port of C `sp_localtime` (src/m32_libsystem.c:478).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_localtime(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_localtime")
}

/// Port of C `mktime_common` (src/m32_libsystem.c:487).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mktime_common(cpu: *mut Cpu, gm: i32) -> i32 {
    todo!("port mktime_common")
}

/// Port of C `sp_mktime` (src/m32_libsystem.c:496).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mktime(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mktime")
}

/// Port of C `sp_timegm` (src/m32_libsystem.c:497).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_timegm(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_timegm")
}

/// Port of C `sp_strftime` (src/m32_libsystem.c:498).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_strftime(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_strftime")
}

/// Port of C `sp_asctime` (src/m32_libsystem.c:504).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_asctime(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_asctime")
}

/// Port of C `sp_ctime` (src/m32_libsystem.c:510).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_ctime(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ctime")
}

/// Port of C `sp_gettimeofday` (src/m32_libsystem.c:515).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gettimeofday(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_gettimeofday")
}

/// Port of C `sp_getrusage` (src/m32_libsystem.c:527).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getrusage(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getrusage")
}

/// Port of C `sp_nanosleep` (src/m32_libsystem.c:543).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nanosleep(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_nanosleep")
}

/// C `AioSlot` (m32_libsystem.c:558).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AioSlot {
    pub g: u32,
    pub h: *mut libc::aiocb,
}

const _: () = {
    assert!(core::mem::offset_of!(AioSlot, g) == 0);
    assert!(core::mem::offset_of!(AioSlot, h) == 8);
    assert!(core::mem::size_of::<AioSlot>() == 16);
    assert!(core::mem::align_of::<AioSlot>() == 8);
};

impl Default for AioSlot {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static AioSlot[1024] g_aio` (src/m32_libsystem.c:559).
static G_AIO: crate::util::RacyCell<[AioSlot; 1024]> =
    // SAFETY: all-zero bytes are a valid `[AioSlot; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_libsystem.c:560
/// C `static pthread_mutex_t g_aio_lock` (src/m32_libsystem.c:560).
static G_AIO_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `aio_host` (src/m32_libsystem.c:562).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn aio_host(g: u32, create: i32) -> *mut libc::aiocb {
    todo!("port aio_host")
}

/// Port of C `aio_forget` (src/m32_libsystem.c:590).
fn aio_forget(g: u32) {
    todo!("port aio_forget")
}

/// Port of C `aio_start` (src/m32_libsystem.c:600).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn aio_start(cpu: *mut Cpu, f: Option<unsafe extern "C" fn(*mut libc::aiocb) -> i32>) -> i32 {
    todo!("port aio_start")
}

/// Port of C `sp_aio_read` (src/m32_libsystem.c:609).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_aio_read(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_aio_read")
}

/// Port of C `sp_aio_write` (src/m32_libsystem.c:610).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_aio_write(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_aio_write")
}

/// Port of C `sp_aio_error` (src/m32_libsystem.c:611).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_aio_error(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_aio_error")
}

/// Port of C `sp_aio_return` (src/m32_libsystem.c:620).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_aio_return(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_aio_return")
}

/// Port of C `sp_aio_cancel` (src/m32_libsystem.c:632).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_aio_cancel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_aio_cancel")
}

/// Port of C `sp_aio_suspend` (src/m32_libsystem.c:638).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_aio_suspend(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_aio_suspend")
}

/// Port of C `sp_select` (src/m32_libsystem.c:657).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_select(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_select")
}

/// Port of C `sp_open` (src/m32_libsystem.c:675).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_open(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_open")
}

/// Port of C `sp_openat` (src/m32_libsystem.c:685).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_openat(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_openat")
}

/// Port of C `sp_fcntl` (src/m32_libsystem.c:689).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fcntl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fcntl")
}

// TODO(port): C macro M32_MAP_FAILED = 0xffffffffu (src/m32_libsystem.c:706)

/// Port of C `map_len` (src/m32_libsystem.c:707).
fn map_len(len: u32) -> u32 {
    todo!("port map_len")
}

/// Port of C `map_part` (src/m32_libsystem.c:710).
fn map_part(page: u32, a: u32, b: u32) -> i32 {
    todo!("port map_part")
}

/// Port of C `sp_mprotect` (src/m32_libsystem.c:720).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mprotect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mprotect")
}

/// Port of C `m32_mmap` (src/m32_libsystem.c:739).
pub fn m32_mmap(want: u32, len: u32, prot: i32, flags: i32, fd: i32, off: u64) -> u32 {
    todo!("port m32_mmap")
}

/// Port of C `sp_mmap` (src/m32_libsystem.c:802).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mmap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mmap")
}

/// Port of C `sp_munmap` (src/m32_libsystem.c:808).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_munmap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_munmap")
}

/// Port of C `sp_NSAllocateMemoryPages` (src/m32_libsystem.c:818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsallocate_memory_pages(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSAllocateMemoryPages")
}

/// Port of C `sp_NSDeallocateMemoryPages` (src/m32_libsystem.c:825).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsdeallocate_memory_pages(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSDeallocateMemoryPages")
}

/// Port of C `sp_NSCopyMemoryPages` (src/m32_libsystem.c:833).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nscopy_memory_pages(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSCopyMemoryPages")
}

/// Port of C `sp_vm_allocate` (src/m32_libsystem.c:841).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vm_allocate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vm_allocate")
}

/// Port of C `sp_vm_deallocate` (src/m32_libsystem.c:856).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vm_deallocate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vm_deallocate")
}

/// Port of C `sp_sbrk` (src/m32_libsystem.c:863).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sbrk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sbrk")
}

/// Port of C `setjmp_common` (src/m32_libsystem.c:871).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn setjmp_common(cpu: *mut Cpu) -> i32 {
    todo!("port setjmp_common")
}

/// Port of C `sp_setjmp` (src/m32_libsystem.c:883).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_setjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_setjmp")
}

/// Port of C `sp_longjmp` (src/m32_libsystem.c:884).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_longjmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_longjmp")
}

/// C `static uint32_t[32] g_sig_handler` (src/m32_libsystem.c:907).
static G_SIG_HANDLER: crate::util::RacyCell<[u32; 32]> =
    // SAFETY: all-zero bytes are a valid `[u32; 32]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[32] g_sig_flags` (src/m32_libsystem.c:907).
static G_SIG_FLAGS: crate::util::RacyCell<[u32; 32]> =
    // SAFETY: all-zero bytes are a valid `[u32; 32]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `volatile uint32_t m32_sig_pending`.
pub static M32_SIG_PENDING: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// C `static __thread uint32_t t_sig_running` (src/m32_libsystem.c:909).
    static T_SIG_RUNNING: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// Port of C `fault_signal` (src/m32_libsystem.c:911).
fn fault_signal(sig: u32) -> i32 {
    todo!("port fault_signal")
}

// TODO(port): initializer at src/m32_libsystem.c:915
/// C `static int g_faults_off` (src/m32_libsystem.c:915).
static G_FAULTS_OFF: AtomicI32 = AtomicI32::new(0);

/// Port of C `async_signal` (src/m32_libsystem.c:917).
fn async_signal(sig: u32) -> i32 {
    todo!("port async_signal")
}

/// Port of C `host_signal` (src/m32_libsystem.c:928).
fn host_signal(sig: i32) {
    todo!("port host_signal")
}

/// Port of C `set_handler` (src/m32_libsystem.c:930).
fn set_handler(sig: u32, h: u32, flags: u32) {
    todo!("port set_handler")
}

/// Port of C `m32_signals_deliver` (src/m32_libsystem.c:958).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_signals_deliver(vm: *mut Vm) {
    todo!("port m32_signals_deliver")
}

/// Port of C `sp_signal` (src/m32_libsystem.c:987).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_signal(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_signal")
}

/// Port of C `sp_sigaction` (src/m32_libsystem.c:996).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sigaction(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sigaction")
}

/// C `MC_SS` (src/m32_libsystem.c:1021).
const MC_SS: u64 = 12u64;

/// C `MC_FS` (src/m32_libsystem.c:1022).
const MC_FS: u64 = 76u64;

/// C `MC_SIZE` (src/m32_libsystem.c:1023).
const MC_SIZE: u64 = 600u64;

/// C `FS_SNAPSHOT` (src/m32_libsystem.c:1024).
const FS_SNAPSHOT: u64 = 296u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_libsystem.c:1025:17)` (m32_libsystem.c:1025).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TAltstackT {
    pub sp: u32,
    pub size: u32,
    pub flags: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(TAltstackT, sp) == 0);
    assert!(core::mem::offset_of!(TAltstackT, size) == 4);
    assert!(core::mem::offset_of!(TAltstackT, flags) == 8);
    assert!(core::mem::size_of::<TAltstackT>() == 12);
    assert!(core::mem::align_of::<TAltstackT>() == 4);
};

impl Default for TAltstackT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_libsystem.c:1025
thread_local! {
    /// C `static __thread struct (unnamed struct at /Users/maitr/AArchX/src/m32_libsystem.c:1025:17) t_altstack` (src/m32_libsystem.c:1025).
    static T_ALTSTACK: core::cell::RefCell<TAltstackT> = const { core::cell::RefCell::new(unsafe { core::mem::zeroed() }) };
}

thread_local! {
    /// C `static __thread int t_fault_depth` (src/m32_libsystem.c:1026).
    static T_FAULT_DEPTH: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// Port of C `sp_sigaltstack` (src/m32_libsystem.c:1030).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sigaltstack(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sigaltstack")
}

// TODO(port): initializer at src/m32_libsystem.c:1056
/// C `static const int[8] g_thread_state_regs` (src/m32_libsystem.c:1056).
static G_THREAD_STATE_REGS: crate::util::RacyCell<[i32; 8]> =
    // SAFETY: all-zero bytes are a valid `[i32; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `m32_signal_fault` (src/m32_libsystem.c:1059).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_signal_fault(cpu: *mut Cpu, sig: i32, addr: u64, code: i32, err: u32) -> i32 {
    todo!("port m32_signal_fault")
}

/// Port of C `m32_sigreturn` (src/m32_libsystem.c:1129).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_sigreturn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port m32_sigreturn")
}

/// Port of C `sp_getpagesize` (src/m32_libsystem.c:1156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getpagesize(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getpagesize")
}

/// Port of C `sp_sysconf` (src/m32_libsystem.c:1157).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sysconf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sysconf")
}

/// Port of C `sp_host_page_size` (src/m32_libsystem.c:1163).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_host_page_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_host_page_size")
}

/// Port of C `sp_stack_chk_fail` (src/m32_libsystem.c:1170).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_stack_chk_fail(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_stack_chk_fail")
}

/// Port of C `rune_locale` (src/m32_libsystem.c:1180).
fn rune_locale() -> u32 {
    todo!("port rune_locale")
}

/// Port of C `m32_page_size` (src/m32_libsystem.c:1200).
pub fn m32_page_size() -> u32 {
    todo!("port m32_page_size")
}

/// Port of C `page_var` (src/m32_libsystem.c:1208).
fn page_var(v: u32) -> u32 {
    todo!("port page_var")
}

/// Port of C `m32_special_data` (src/m32_libsystem.c:1215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_special_data(symbol: *const c_char, host_var: *mut c_void) -> u32 {
    todo!("port m32_special_data")
}

// TODO(port): C function-like macro `FAST_I` at src/m32_libsystem.c:1255

// TODO(port): C macro A = ( n ) m32_arg ( cpu , n ) (src/m32_libsystem.c:1256)

// TODO(port): C macro H = ( n ) m32_h ( m32_arg ( cpu , n ) ) (src/m32_libsystem.c:1257)

/// Port of C `sp_isinff` (src/m32_libsystem.c:1261).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_isinff(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_isinff")
}

/// Port of C `sp_isnanf` (src/m32_libsystem.c:1262).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_isnanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_isnanf")
}

/// Port of C `sp_isfinitef` (src/m32_libsystem.c:1263).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_isfinitef(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_isfinitef")
}

/// Port of C `sp_isnormalf` (src/m32_libsystem.c:1264).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_isnormalf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_isnormalf")
}

/// Port of C `sp_signbitf` (src/m32_libsystem.c:1265).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_signbitf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_signbitf")
}

/// Port of C `sp_isinfd` (src/m32_libsystem.c:1266).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_isinfd(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_isinfd")
}

/// Port of C `sp_isnand` (src/m32_libsystem.c:1267).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_isnand(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_isnand")
}

/// Port of C `sp_isfinited` (src/m32_libsystem.c:1268).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_isfinited(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_isfinited")
}

/// Port of C `sp_isnormald` (src/m32_libsystem.c:1269).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_isnormald(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_isnormald")
}

/// Port of C `sp_signbitd` (src/m32_libsystem.c:1270).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_signbitd(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_signbitd")
}

/// Port of C `sp_fast_strlen` (src/m32_libsystem.c:1271).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_strlen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_strlen")
}

/// Port of C `sp_fast_strcmp` (src/m32_libsystem.c:1272).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_strcmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_strcmp")
}

/// Port of C `sp_fast_strncmp` (src/m32_libsystem.c:1273).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_strncmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_strncmp")
}

/// Port of C `sp_fast_memcmp` (src/m32_libsystem.c:1274).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_memcmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_memcmp")
}

/// Port of C `sp_fast_wcscmp` (src/m32_libsystem.c:1275).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_wcscmp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_wcscmp")
}

/// Port of C `sp_fast_wcslen` (src/m32_libsystem.c:1276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_wcslen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_wcslen")
}

/// Port of C `sp_fast_memcpy` (src/m32_libsystem.c:1277).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_memcpy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_memcpy")
}

/// Port of C `sp_fast_memset` (src/m32_libsystem.c:1278).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_memset(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_memset")
}

/// Port of C `sp_fast_barrier` (src/m32_libsystem.c:1279).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_barrier(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_barrier")
}

// TODO(port): C function-like macro `FAST_F` at src/m32_libsystem.c:1280

// TODO(port): C function-like macro `FAST_D` at src/m32_libsystem.c:1281

/// Port of C `sp_fast_sinf` (src/m32_libsystem.c:1282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_sinf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_sinf")
}

/// Port of C `sp_fast_cosf` (src/m32_libsystem.c:1282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_cosf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_cosf")
}

/// Port of C `sp_fast_tanf` (src/m32_libsystem.c:1282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_tanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_tanf")
}

/// Port of C `sp_fast_sqrtf` (src/m32_libsystem.c:1282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_sqrtf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_sqrtf")
}

/// Port of C `sp_fast_logf` (src/m32_libsystem.c:1283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_logf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_logf")
}

/// Port of C `sp_fast_expf` (src/m32_libsystem.c:1283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_expf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_expf")
}

/// Port of C `sp_fast_acosf` (src/m32_libsystem.c:1283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_acosf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_acosf")
}

/// Port of C `sp_fast_asinf` (src/m32_libsystem.c:1283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_asinf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_asinf")
}

/// Port of C `sp_fast_atanf` (src/m32_libsystem.c:1284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_atanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_atanf")
}

/// Port of C `sp_fast_floorf` (src/m32_libsystem.c:1284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_floorf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_floorf")
}

/// Port of C `sp_fast_ceilf` (src/m32_libsystem.c:1284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_ceilf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_ceilf")
}

/// Port of C `sp_fast_sin` (src/m32_libsystem.c:1285).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_sin(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_sin")
}

/// Port of C `sp_fast_cos` (src/m32_libsystem.c:1285).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_cos(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_cos")
}

/// Port of C `sp_fast_tan` (src/m32_libsystem.c:1285).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_tan(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_tan")
}

/// Port of C `sp_fast_sqrt` (src/m32_libsystem.c:1285).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_sqrt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_sqrt")
}

/// Port of C `sp_fast_log` (src/m32_libsystem.c:1285).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_log(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_log")
}

/// Port of C `sp_fast_exp` (src/m32_libsystem.c:1286).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_exp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_exp")
}

/// Port of C `sp_fast_acos` (src/m32_libsystem.c:1286).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_acos(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_acos")
}

/// Port of C `sp_fast_asin` (src/m32_libsystem.c:1286).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_asin(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_asin")
}

/// Port of C `sp_fast_atan` (src/m32_libsystem.c:1286).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_atan(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_atan")
}

/// Port of C `sp_fast_floor` (src/m32_libsystem.c:1287).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_floor(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_floor")
}

/// Port of C `sp_fast_ceil` (src/m32_libsystem.c:1287).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_ceil(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_ceil")
}

/// Port of C `sp_fast_log10` (src/m32_libsystem.c:1287).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_log10(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_log10")
}

/// Port of C `sp_fast_powf` (src/m32_libsystem.c:1288).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_powf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_powf")
}

/// Port of C `sp_fast_atan2f` (src/m32_libsystem.c:1289).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_atan2f(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_atan2f")
}

/// Port of C `sp_fast_fmodf` (src/m32_libsystem.c:1290).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_fmodf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_fmodf")
}

/// Port of C `sp_fast_pow` (src/m32_libsystem.c:1291).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_pow(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_pow")
}

/// Port of C `sp_fast_atan2` (src/m32_libsystem.c:1292).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_atan2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_atan2")
}

/// Port of C `sp_fast_fmod` (src/m32_libsystem.c:1293).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fast_fmod(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fast_fmod")
}

/// Port of C `cell32` (src/m32_libsystem.c:1296).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cell32(cpu: *mut Cpu, n: i32) -> *mut u32 {
    todo!("port cell32")
}

/// Port of C `cas32` (src/m32_libsystem.c:1297).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cas32(p: *mut u32, old: u32, new: u32) -> i32 {
    todo!("port cas32")
}

/// Port of C `sp_osa_cas32` (src/m32_libsystem.c:1301).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osa_cas32(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_osa_cas32")
}

/// Port of C `sp_osa_add32` (src/m32_libsystem.c:1302).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osa_add32(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_osa_add32")
}

/// Port of C `sp_osa_inc32` (src/m32_libsystem.c:1303).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osa_inc32(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_osa_inc32")
}

/// Port of C `sp_osa_dec32` (src/m32_libsystem.c:1304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osa_dec32(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_osa_dec32")
}

/// Port of C `sp_osa_or32` (src/m32_libsystem.c:1305).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osa_or32(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_osa_or32")
}

/// Port of C `sp_osa_and32` (src/m32_libsystem.c:1306).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osa_and32(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_osa_and32")
}

/// Port of C `sp_osa_add64` (src/m32_libsystem.c:1307).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osa_add64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_osa_add64")
}

/// Port of C `sp_osa_cas64` (src/m32_libsystem.c:1312).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osa_cas64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_osa_cas64")
}

/// Port of C `sp_spin_lock` (src/m32_libsystem.c:1319).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_spin_lock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_spin_lock")
}

/// Port of C `sp_spin_try` (src/m32_libsystem.c:1327).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_spin_try(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_spin_try")
}

/// Port of C `sp_spin_unlock` (src/m32_libsystem.c:1328).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_spin_unlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_spin_unlock")
}

/// Port of C `window_region` (src/m32_libsystem.c:1334).
fn window_region(gaddr_cell: u32, gsize_cell: u32, wide: i32, a: u64, sz: u64, kr: i32) -> i32 {
    todo!("port window_region")
}

/// Port of C `region` (src/m32_libsystem.c:1356).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn region(vm: *mut Vm, cpu: *mut Cpu, wide: i32) -> i32 {
    todo!("port region")
}

/// Port of C `sp_vm_region` (src/m32_libsystem.c:1386).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vm_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vm_region")
}

/// Port of C `sp_mach_vm_region` (src/m32_libsystem.c:1387).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mach_vm_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mach_vm_region")
}

/// Port of C `sp_vm_region_recurse_64` (src/m32_libsystem.c:1389).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vm_region_recurse_64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vm_region_recurse_64")
}

/// Port of C `sp_vm_read_overwrite` (src/m32_libsystem.c:1422).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_vm_read_overwrite(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_vm_read_overwrite")
}

/// Port of C `now_ns` (src/m32_libsystem.c:1439).
fn now_ns() -> u64 {
    todo!("port now_ns")
}

/// Port of C `sp_mach_absolute_time` (src/m32_libsystem.c:1440).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mach_absolute_time(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mach_absolute_time")
}

/// Port of C `sp_mach_timebase_info` (src/m32_libsystem.c:1441).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mach_timebase_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mach_timebase_info")
}

/// Port of C `sp_AbsoluteToNanoseconds` (src/m32_libsystem.c:1448).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_absolute_to_nanoseconds(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AbsoluteToNanoseconds")
}

/// Port of C `sp_AbsoluteToDuration` (src/m32_libsystem.c:1450).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_absolute_to_duration(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AbsoluteToDuration")
}

/// Port of C `sp_bootstrap_look_up` (src/m32_libsystem.c:1461).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bootstrap_look_up(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_bootstrap_look_up")
}

/// Port of C `sp_bootstrap_check_in` (src/m32_libsystem.c:1469).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bootstrap_check_in(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_bootstrap_check_in")
}

// TODO(port): initializer at src/m32_libsystem.c:1482
/// C `static pthread_mutex_t g_once_lock` (src/m32_libsystem.c:1482).
static G_ONCE_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_libsystem.c:1483
/// C `static pthread_cond_t g_once_done` (src/m32_libsystem.c:1483).
static G_ONCE_DONE: crate::util::RacyCell<libc::pthread_cond_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_cond_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `once_run` (src/m32_libsystem.c:1484).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn once_run(vm: *mut Vm, pred: u32, fn_: u32, arg: u32) {
    todo!("port once_run")
}

/// Port of C `sp_dispatch_once` (src/m32_libsystem.c:1503).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dispatch_once(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dispatch_once")
}

/// Port of C `sp_dispatch_once_f` (src/m32_libsystem.c:1509).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dispatch_once_f(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dispatch_once_f")
}

/// C `AI_ADDRLEN` (src/m32_libsystem.c).
const AI_ADDRLEN: i64 = 16;

/// C `AI_CANON` (src/m32_libsystem.c).
const AI_CANON: i64 = 20;

/// C `AI_ADDR` (src/m32_libsystem.c).
const AI_ADDR: i64 = 24;

/// C `AI_NEXT` (src/m32_libsystem.c).
const AI_NEXT: i64 = 28;

/// C `AI_SIZE32` (src/m32_libsystem.c).
const AI_SIZE32: i64 = 32;

/// Port of C `addrinfo_free` (src/m32_libsystem.c:1520).
fn addrinfo_free(g: u32) {
    todo!("port addrinfo_free")
}

/// Port of C `sp_getaddrinfo` (src/m32_libsystem.c:1527).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getaddrinfo(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getaddrinfo")
}

/// Port of C `sp_freeaddrinfo` (src/m32_libsystem.c:1565).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_freeaddrinfo(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_freeaddrinfo")
}

/// Port of C `sp_gethostbyname` (src/m32_libsystem.c:1572).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gethostbyname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_gethostbyname")
}

/// Port of C `sp_pipe` (src/m32_libsystem.c:1621).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_pipe(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_pipe")
}

/// Port of C `sp_ioctl` (src/m32_libsystem.c:1628).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_ioctl(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ioctl")
}

/// Port of C `exec_guest` (src/m32_libsystem.c:1636).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn exec_guest(vm: *mut Vm, cpu: *mut Cpu, genv: u32) -> i32 {
    todo!("port exec_guest")
}

/// Port of C `sp_execv` (src/m32_libsystem.c:1650).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_execv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_execv")
}

/// Port of C `sp_execve` (src/m32_libsystem.c:1651).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_execve(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_execve")
}

/// Port of C `spawn_guest` (src/m32_libsystem.c:1659).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn spawn_guest(vm: *mut Vm, cpu: *mut Cpu, search: i32) -> i32 {
    todo!("port spawn_guest")
}

/// Port of C `sp_syscall` (src/m32_libsystem.c:1700).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_syscall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_syscall")
}

/// Port of C `sp_posix_spawn` (src/m32_libsystem.c:1718).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_posix_spawn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_posix_spawn")
}

/// Port of C `sp_posix_spawnp` (src/m32_libsystem.c:1719).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_posix_spawnp(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_posix_spawnp")
}

// TODO(port): initializer at src/m32_libsystem.c:1725
/// C `static pthread_mutex_t g_keymgr_lock` (src/m32_libsystem.c:1725).
static G_KEYMGR_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_libsystem.c:1726:8)` (m32_libsystem.c:1726).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GKeymgrT {
    pub key: u32,
    pub ptr: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GKeymgrT, key) == 0);
    assert!(core::mem::offset_of!(GKeymgrT, ptr) == 4);
    assert!(core::mem::size_of::<GKeymgrT>() == 8);
    assert!(core::mem::align_of::<GKeymgrT>() == 4);
};

impl Default for GKeymgrT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_libsystem.c:1726:8)[64] g_keymgr` (src/m32_libsystem.c:1726).
static G_KEYMGR: crate::util::RacyCell<[GKeymgrT; 64]> =
    // SAFETY: all-zero bytes are a valid `[GKeymgrT; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nkeymgr` (src/m32_libsystem.c:1727).
static G_NKEYMGR: AtomicI32 = AtomicI32::new(0);

/// Port of C `keymgr_slot` (src/m32_libsystem.c:1728).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn keymgr_slot(key: u32) -> *mut u32 {
    todo!("port keymgr_slot")
}

/// Port of C `sp_keymgr_get_lock_2` (src/m32_libsystem.c:1740).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_keymgr_get_lock_2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_keymgr_get_lock_2")
}

/// Port of C `sp_keymgr_get_lock` (src/m32_libsystem.c:1749).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_keymgr_get_lock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_keymgr_get_lock")
}

/// Port of C `sp_keymgr_set_unlock` (src/m32_libsystem.c:1756).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_keymgr_set_unlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_keymgr_set_unlock")
}

/// Port of C `sp_keymgr_unlock` (src/m32_libsystem.c:1765).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_keymgr_unlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_keymgr_unlock")
}

/// Port of C `sp_MD5_Init` (src/m32_libsystem.c:1777).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_md5_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_MD5_Init")
}

/// Port of C `sp_MD5_Update` (src/m32_libsystem.c:1782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_md5_update(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_MD5_Update")
}

/// Port of C `sp_MD5_Final` (src/m32_libsystem.c:1788).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_md5_final(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_MD5_Final")
}

/// Port of C `lconv_guest` (src/m32_libsystem.c:1802).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn lconv_guest(l: *const libc::lconv) -> u32 {
    todo!("port lconv_guest")
}

/// Port of C `sp_localeconv` (src/m32_libsystem.c:1815).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_localeconv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_localeconv")
}

/// Port of C `sp_localeconv_l` (src/m32_libsystem.c:1820).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_localeconv_l(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_localeconv_l")
}

/// Port of C `data_cell` (src/m32_libsystem.c:1832).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn data_cell(name: *const c_char) -> u32 {
    todo!("port data_cell")
}

/// Port of C `getopt_common` (src/m32_libsystem.c:1837).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn getopt_common(cpu: *mut Cpu, kind: i32) -> i32 {
    todo!("port getopt_common")
}

/// Port of C `sp_getopt` (src/m32_libsystem.c:1886).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getopt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getopt")
}

/// Port of C `sp_getopt_long` (src/m32_libsystem.c:1887).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getopt_long(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getopt_long")
}

/// Port of C `sp_getopt_long_only` (src/m32_libsystem.c:1888).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getopt_long_only(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getopt_long_only")
}

/// Port of C `kevent_timeout` (src/m32_libsystem.c:1894).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn kevent_timeout(g: u32, ts: *mut libc::timespec) -> i32 {
    todo!("port kevent_timeout")
}

/// Port of C `sp_kevent` (src/m32_libsystem.c:1902).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_kevent(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_kevent")
}

/// Port of C `sp_kevent64` (src/m32_libsystem.c:1934).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_kevent64(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_kevent64")
}

/// Port of C `sp_bootstrap_register` (src/m32_libsystem.c:1948).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_bootstrap_register(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_bootstrap_register")
}

/// Port of C `sp_fork` (src/m32_libsystem.c:1957).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fork(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_fork")
}

/// C `M32_MSG_IOV_MAX` (src/m32_libsystem.c:1973).
const M32_MSG_IOV_MAX: u64 = 1024u64;

/// Port of C `msg_in` (src/m32_libsystem.c:1974).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn msg_in(g: u32, m: *mut libc::msghdr, iov: *mut libc::iovec) -> i32 {
    todo!("port msg_in")
}

/// Port of C `sp_sendmsg` (src/m32_libsystem.c:1994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sendmsg(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sendmsg")
}

/// Port of C `sp_recvmsg` (src/m32_libsystem.c:2004).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_recvmsg(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_recvmsg")
}

/// Port of C `ldt_common` (src/m32_libsystem.c:2027).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ldt_common(cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port ldt_common")
}

/// Port of C `sp_i386_set_ldt` (src/m32_libsystem.c:2034).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_i386_set_ldt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_i386_set_ldt")
}

/// Port of C `sp_i386_get_ldt` (src/m32_libsystem.c:2035).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_i386_get_ldt(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_i386_get_ldt")
}

/// Port of C `iov_in` (src/m32_libsystem.c:2039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn iov_in(giov: u32, n: i32, iov: *mut libc::iovec) -> i32 {
    todo!("port iov_in")
}

/// Port of C `iov_call` (src/m32_libsystem.c:2050).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn iov_call(cpu: *mut Cpu, kind: i32) -> i32 {
    todo!("port iov_call")
}

/// Port of C `sp_readv` (src/m32_libsystem.c:2066).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_readv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_readv")
}

/// Port of C `sp_writev` (src/m32_libsystem.c:2067).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_writev(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_writev")
}

/// Port of C `sp_preadv` (src/m32_libsystem.c:2068).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_preadv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_preadv")
}

/// Port of C `sp_pwritev` (src/m32_libsystem.c:2069).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_pwritev(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_pwritev")
}

// TODO(port): initializer at src/m32_libsystem.c:2071
/// C `static const M32SpecialEntry[240] g_specials` (src/m32_libsystem.c:2071).
static G_SPECIALS: crate::util::RacyCell<[M32SpecialEntry; 240]> =
    // SAFETY: all-zero bytes are a valid `[M32SpecialEntry; 240]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_libsystem.c:2176
/// C `static const M32SpecialEntry *const[21] g_tables` (src/m32_libsystem.c:2176).
static G_TABLES: crate::util::RacyCell<[*const M32SpecialEntry; 21]> =
    // SAFETY: all-zero bytes are a valid `[*const M32SpecialEntry; 21]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static const M32SpecialEntry ** g_special_ix` (src/m32_libsystem.c:2186).
static G_SPECIAL_IX: core::sync::atomic::AtomicPtr<*const M32SpecialEntry> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_special_mask` (src/m32_libsystem.c:2187).
static G_SPECIAL_MASK: AtomicU32 = AtomicU32::new(0);

// TODO(port): initializer at src/m32_libsystem.c:2188
/// C `static pthread_once_t g_special_once` (src/m32_libsystem.c:2188).
static G_SPECIAL_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `special_hash` (src/m32_libsystem.c:2190).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn special_hash(s: *const c_char) -> u32 {
    todo!("port special_hash")
}

/// Port of C `special_index` (src/m32_libsystem.c:2198).
fn special_index() {
    todo!("port special_index")
}

/// Port of C `find_special` (src/m32_libsystem.c:2218).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find_special(name: *const c_char) -> M32Special {
    todo!("port find_special")
}

/// Port of C `m32_special` (src/m32_libsystem.c:2228).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_special(symbol: *const c_char) -> M32Special {
    todo!("port m32_special")
}
