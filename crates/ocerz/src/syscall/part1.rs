//! Lines 1-4734 of the C file `src/syscall.c`, part 1 of 2 of [`super`].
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

use crate::cpu::Cpu;
use crate::cpu::UnnamedAtUsersMaitrAArchXIncludeOcerzCpuH1685;
use crate::vm::Vm;

// TODO(port): C function-like macro `ENV_SET` at src/syscall.c:431

/// C `OCERZ_BSD_MAX` (src/syscall.c:433).
pub(super) const BSD_MAX: u64 = 600u64;

/// C `OCERZ_ENOMEM_V` (src/syscall.c:435).
pub(super) const ENOMEM_V: u64 = 12u64;

/// C `OCERZ_ENOTSUP_V` (src/syscall.c:436).
pub(super) const ENOTSUP_V: u64 = 45u64;

/// C `OCERZ_ENOSYS_V` (src/syscall.c:437).
pub(super) const ENOSYS_V: u64 = 78u64;

/// C `OCERZ_NSIG` (src/syscall.c:439).
pub(super) const NSIG: u64 = 64u64;

/// C `OCERZ_MACH_KERN_SUCCESS` (src/syscall.c:441).
pub(super) const MACH_KERN_SUCCESS: u64 = 0u64;

/// C `OCERZ_MACH_KERN_FAILURE` (src/syscall.c:442).
pub(super) const MACH_KERN_FAILURE: u64 = 5u64;

/// C `OCERZ_MACH_KERN_NO_SPACE` (src/syscall.c:443).
pub(super) const MACH_KERN_NO_SPACE: u64 = 3u64;

/// C `OCERZ_MACH_KERN_NOT_SUPPORTED` (src/syscall.c:444).
pub(super) const MACH_KERN_NOT_SUPPORTED: u64 = 46u64;

/// C `OCERZ_MACH_KERN_INVALID_ARGUMENT` (src/syscall.c:445).
pub(super) const MACH_KERN_INVALID_ARGUMENT: u64 = 4u64;

/// C `OCERZ_F_PREALLOCATE` (src/syscall.c:447).
pub(super) const F_PREALLOCATE: u64 = 42u64;

/// C `OCERZ_F_GETPATH` (src/syscall.c:448).
pub(super) const F_GETPATH: u64 = 50u64;

/// Port of C `ocerz_hostwq_on` (src/syscall.c:452).
pub(super) fn hostwq_on() -> i32 {
    todo!("port ocerz_hostwq_on")
}

/// Port of C `ocerz_fcntl_ptr_cmd` (src/syscall.c:462).
pub(super) fn fcntl_ptr_cmd(cmd: i32) -> i32 {
    todo!("port ocerz_fcntl_ptr_cmd")
}

/// C `OCERZ_IOV_MAX` (src/syscall.c:481).
pub(super) const IOV_MAX: u64 = 64u64;

/// C `ocerz_iovec` (syscall.c:483).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzIovec {
    pub iov_base: u64,
    pub iov_len: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzIovec, iov_base) == 0);
    assert!(core::mem::offset_of!(OcerzIovec, iov_len) == 8);
    assert!(core::mem::size_of::<OcerzIovec>() == 16);
    assert!(core::mem::align_of::<OcerzIovec>() == 8);
};

impl Default for OcerzIovec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `ocerz_bsd_entry` (syscall.c:490).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzBsdEntry {
    pub name: *const c_char,
    pub nargs: u8,
    pub ptr_mask: u8,
    pub dual_ret: u8,
    pub intercept: Option<unsafe extern "C" fn(*mut Vm, *mut Cpu, *mut u64) -> i32>,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzBsdEntry, name) == 0);
    assert!(core::mem::offset_of!(OcerzBsdEntry, nargs) == 8);
    assert!(core::mem::offset_of!(OcerzBsdEntry, ptr_mask) == 9);
    assert!(core::mem::offset_of!(OcerzBsdEntry, dual_ret) == 10);
    assert!(core::mem::offset_of!(OcerzBsdEntry, intercept) == 16);
    assert!(core::mem::size_of::<OcerzBsdEntry>() == 24);
    assert!(core::mem::align_of::<OcerzBsdEntry>() == 8);
};

impl Default for OcerzBsdEntry {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `GuestSigact` (syscall.c:498).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GuestSigact {
    pub handler: u64,
    pub tramp: u64,
    pub mask: u64,
    pub flags: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GuestSigact, handler) == 0);
    assert!(core::mem::offset_of!(GuestSigact, tramp) == 8);
    assert!(core::mem::offset_of!(GuestSigact, mask) == 16);
    assert!(core::mem::offset_of!(GuestSigact, flags) == 24);
    assert!(core::mem::size_of::<GuestSigact>() == 32);
    assert!(core::mem::align_of::<GuestSigact>() == 8);
};

impl Default for GuestSigact {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static GuestSigact[64] guest_sigact` (src/syscall.c:504).
pub(super) static GUEST_SIGACT: crate::util::RacyCell<[GuestSigact; 64]> =
    // SAFETY: all-zero bytes are a valid `[GuestSigact; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_pthread_start` (src/syscall.c:506).
pub(super) static G_PTHREAD_START: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_wqthread_start` (src/syscall.c:507).
pub(super) static G_WQTHREAD_START: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_is_wqthread_exit` (src/syscall.c:509).
#[unsafe(no_mangle)]
pub extern "C" fn ocerz_is_wqthread_exit(rip: u64) -> i32 {
    todo!("port ocerz_is_wqthread_exit")
}

/// C `DARWIN_NSIG` (src/syscall.c:516).
pub(super) const DARWIN_NSIG: u64 = 32u64;

/// C `DARWIN_MINSIGSTKSZ` (src/syscall.c:517).
pub(super) const DARWIN_MINSIGSTKSZ: u64 = 32768u64;

/// C `DARWIN_SA_ONSTACK` (src/syscall.c:518).
pub(super) const DARWIN_SA_ONSTACK: u64 = 0x0001u64;

/// C `DARWIN_SA_RESTART` (src/syscall.c:519).
pub(super) const DARWIN_SA_RESTART: u64 = 0x0002u64;

/// C `DARWIN_SA_RESETHAND` (src/syscall.c:520).
pub(super) const DARWIN_SA_RESETHAND: u64 = 0x0004u64;

/// C `DARWIN_SA_NODEFER` (src/syscall.c:521).
pub(super) const DARWIN_SA_NODEFER: u64 = 0x0010u64;

/// C `DARWIN_SA_SIGINFO` (src/syscall.c:522).
pub(super) const DARWIN_SA_SIGINFO: u64 = 0x0040u64;

/// Port of C `errno_name` (src/syscall.c:524).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn errno_name(e: i32) -> *const c_char {
    todo!("port errno_name")
}

/// C `SYSRET_FLAGS_OK` (src/syscall.c:549).
pub(super) const SYSRET_FLAGS_OK: u64 = crate::cpu::PF | crate::cpu::AF;

/// C `SYSRET_FLAGS_ERR` (src/syscall.c:550).
pub(super) const SYSRET_FLAGS_ERR: u64 = crate::cpu::CF | crate::cpu::ZF | crate::cpu::PF;

/// C `SYSRET_FLAGS_MACH` (src/syscall.c:551).
pub(super) const SYSRET_FLAGS_MACH: u64 = crate::cpu::AF;

/// C `SYSRET_ARITH_FLAGS` (src/syscall.c:552).
pub(super) const SYSRET_ARITH_FLAGS: u64 =
    crate::cpu::CF | crate::cpu::PF | crate::cpu::AF | crate::cpu::ZF | crate::cpu::SF | crate::cpu::OF;

/// Port of C `sysret_flags` (src/syscall.c:553).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sysret_flags(cpu: *mut Cpu, pattern: u64) {
    todo!("port sysret_flags")
}

/// Port of C `ret_ok` (src/syscall.c:558).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ret_ok(cpu: *mut Cpu, v: u64) {
    todo!("port ret_ok")
}

/// Port of C `ret_ok2` (src/syscall.c:565).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ret_ok2(cpu: *mut Cpu, v: u64, v2: u64) {
    todo!("port ret_ok2")
}

/// Port of C `ret_err` (src/syscall.c:572).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ret_err(cpu: *mut Cpu, errno_v: u64) {
    todo!("port ret_err")
}

/// Port of C `mach_ret` (src/syscall.c:579).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mach_ret(cpu: *mut Cpu, kr: u64) {
    todo!("port mach_ret")
}

/// Port of C `machdep_ret` (src/syscall.c:585).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn machdep_ret(cpu: *mut Cpu, v: u64) {
    todo!("port machdep_ret")
}

/// Port of C `machdep_err` (src/syscall.c:590).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn machdep_err(cpu: *mut Cpu, errno_v: u64) {
    todo!("port machdep_err")
}

/// Port of C `sys_exit` (src/syscall.c:596).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_exit(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_exit")
}

/// Port of C `sys_unsupported` (src/syscall.c:654).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_unsupported(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_unsupported")
}

/// Port of C `sys_abort_payload` (src/syscall.c:662).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_abort_payload(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_abort_payload")
}

/// Port of C `memtrace` (src/syscall.c:675).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn memtrace(op: *const c_char, a: u64, l: u64, prot: i32, flags: i32) {
    todo!("port memtrace")
}

/// Port of C `image_clobber_check` (src/syscall.c:689).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn image_clobber_check(op: *const c_char, cpu: *mut Cpu, addr: u64, len: u64, exec_only: i32) {
    todo!("port image_clobber_check")
}

/// Port of C `invalidate_guest_mapping` (src/syscall.c:701).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn invalidate_guest_mapping(vm: *mut Vm, addr: u64, len: u64) {
    todo!("port invalidate_guest_mapping")
}

/// Port of C `readonly_shared_subpage` (src/syscall.c:706).
pub(super) fn readonly_shared_subpage(addr: u64, len: u64, prot: i32, flags: i32) -> i32 {
    todo!("port readonly_shared_subpage")
}

/// Port of C `wine_kuser_shared_page` (src/syscall.c:713).
pub(super) fn wine_kuser_shared_page(addr: u64, len: u64, prot: i32, flags: i32, pos: u64) -> i32 {
    todo!("port wine_kuser_shared_page")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:722:8)` (syscall.c:722).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GSharedRoT {
    pub lo: u64,
    pub hi: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GSharedRoT, lo) == 0);
    assert!(core::mem::offset_of!(GSharedRoT, hi) == 8);
    assert!(core::mem::size_of::<GSharedRoT>() == 16);
    assert!(core::mem::align_of::<GSharedRoT>() == 8);
};

impl Default for GSharedRoT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:722:8)[64] g_shared_ro` (src/syscall.c:722).
pub(super) static G_SHARED_RO: crate::util::RacyCell<[GSharedRoT; 64]> =
    // SAFETY: all-zero bytes are a valid `[GSharedRoT; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_n_shared_ro` (src/syscall.c:723).
pub(super) static G_N_SHARED_RO: AtomicI32 = AtomicI32::new(0);

/// Port of C `shared_ro_record` (src/syscall.c:724).
pub(super) fn shared_ro_record(gaddr: u64, len: u64) {
    todo!("port shared_ro_record")
}

/// Port of C `shared_ro_overlaps` (src/syscall.c:729).
pub(super) fn shared_ro_overlaps(gaddr: u64, len: u64) -> i32 {
    todo!("port shared_ro_overlaps")
}

// TODO(port): initializer at src/syscall.c:738
/// C `static uint64_t g_pagetrap_lo` (src/syscall.c:738).
pub(super) static G_PAGETRAP_LO: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/syscall.c:738
/// C `static uint64_t g_pagetrap_hi` (src/syscall.c:738).
pub(super) static G_PAGETRAP_HI: AtomicU64 = AtomicU64::new(0);

/// Port of C `mmap_fail_log` (src/syscall.c:739).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mmap_fail_log(cpu: *mut Cpu, addr: u64, len: u64, prot: i32, flags: i32, fd: i32, pos: u64) {
    todo!("port mmap_fail_log")
}

/// Port of C `pread_range` (src/syscall.c:749).
pub(super) fn pread_range(fd: i32, gaddr: u64, lo: u64, hi: u64, pos: u64) -> i32 {
    todo!("port pread_range")
}

/// Port of C `private_file_backing` (src/syscall.c:763).
pub(super) fn private_file_backing(gaddr: u64, len: u64, fd: i32, pos: u64) -> i32 {
    todo!("port private_file_backing")
}

/// Port of C `guest_mmap_apply` (src/syscall.c:792).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_mmap_apply(
    vm: *mut Vm,
    cpu: *mut Cpu,
    addr: u64,
    len: u64,
    prot: i32,
    flags: i32,
    fd: i32,
    pos: u64,
    out: *mut u64,
) -> i32 {
    todo!("port guest_mmap_apply")
}

/// Port of C `sys_mmap` (src/syscall.c:933).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_mmap(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_mmap")
}

/// Port of C `sys_munmap` (src/syscall.c:945).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_munmap(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_munmap")
}

/// Port of C `guest_mprotect_apply` (src/syscall.c:954).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_mprotect_apply(vm: *mut Vm, cpu: *mut Cpu, addr: u64, len: u64, prot: i32) -> i32 {
    todo!("port guest_mprotect_apply")
}

/// Port of C `sys_mprotect` (src/syscall.c:978).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_mprotect(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_mprotect")
}

/// Port of C `sys_madvise` (src/syscall.c:988).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_madvise(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_madvise")
}

/// Port of C `ocerz_guest_mmap` (src/syscall.c:996).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_mmap(
    vm: *mut Vm,
    cpu: *mut Cpu,
    addr: u64,
    len: u64,
    prot: i32,
    flags: i32,
    fd: i32,
    off: u64,
    out: *mut u64,
) -> i32 {
    todo!("port ocerz_guest_mmap")
}

/// Port of C `ocerz_guest_munmap` (src/syscall.c:1002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_munmap(vm: *mut Vm, cpu: *mut Cpu, addr: u64, len: u64) -> i32 {
    todo!("port ocerz_guest_munmap")
}

/// Port of C `ocerz_guest_mprotect` (src/syscall.c:1011).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_mprotect(vm: *mut Vm, cpu: *mut Cpu, addr: u64, len: u64, prot: i32) -> i32 {
    todo!("port ocerz_guest_mprotect")
}

/// Port of C `ocerz_guest_madvise` (src/syscall.c:1019).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_madvise(vm: *mut Vm, cpu: *mut Cpu, addr: u64, len: u64, advice: i32) -> i32 {
    todo!("port ocerz_guest_madvise")
}

/// Port of C `sys_shared_region_check_np` (src/syscall.c:1026).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_shared_region_check_np(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_shared_region_check_np")
}

/// Port of C `sys_bsdthread_register` (src/syscall.c:1034).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_bsdthread_register(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_bsdthread_register")
}

/// Port of C `sys_workq_stub` (src/syscall.c:1058).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_workq_stub(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_workq_stub")
}

/// Port of C `sys_bsdthread_ctl` (src/syscall.c:1075).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_bsdthread_ctl(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_bsdthread_ctl")
}

/// C `ocerz_sysctl_ovr` (syscall.c:1087).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzSysctlOvr {
    pub name: *const c_char,
    pub is_str: i32,
    pub sval: *const c_char,
    pub ival: u32,
    pub mib: [i32; 8],
    pub miblen: usize,
    pub resolved: i32,
    pub width: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzSysctlOvr, name) == 0);
    assert!(core::mem::offset_of!(OcerzSysctlOvr, is_str) == 8);
    assert!(core::mem::offset_of!(OcerzSysctlOvr, sval) == 16);
    assert!(core::mem::offset_of!(OcerzSysctlOvr, ival) == 24);
    assert!(core::mem::offset_of!(OcerzSysctlOvr, mib) == 28);
    assert!(core::mem::offset_of!(OcerzSysctlOvr, miblen) == 64);
    assert!(core::mem::offset_of!(OcerzSysctlOvr, resolved) == 72);
    assert!(core::mem::offset_of!(OcerzSysctlOvr, width) == 76);
    assert!(core::mem::size_of::<OcerzSysctlOvr>() == 80);
    assert!(core::mem::align_of::<OcerzSysctlOvr>() == 8);
};

impl Default for OcerzSysctlOvr {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/syscall.c:1098
/// C `static struct ocerz_sysctl_ovr[9] g_sysctl_ovr` (src/syscall.c:1098).
pub(super) static G_SYSCTL_OVR: crate::util::RacyCell<[OcerzSysctlOvr; 9]> =
    // SAFETY: all-zero bytes are a valid `[OcerzSysctlOvr; 9]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_sysctl_ovr_resolve` (src/syscall.c:1111).
pub(super) fn sysctl_ovr_resolve() {
    todo!("port ocerz_sysctl_ovr_resolve")
}

/// Port of C `ocerz_sysctl_ovr_emit` (src/syscall.c:1133).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sysctl_ovr_emit(cpu: *mut Cpu, o: *const OcerzSysctlOvr, oldp: u64, oldlenp: u64) -> i32 {
    todo!("port ocerz_sysctl_ovr_emit")
}

/// C `X86_SYSCTL_MIB` (src/syscall.c:1157).
pub(super) const X86_SYSCTL_MIB: u64 = 0x4f43u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:1158:14)` (syscall.c:1158).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Gx86SysctlT {
    pub name: *const c_char,
    pub width: u8,
    pub val: u64,
    pub sval: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(Gx86SysctlT, name) == 0);
    assert!(core::mem::offset_of!(Gx86SysctlT, width) == 8);
    assert!(core::mem::offset_of!(Gx86SysctlT, val) == 16);
    assert!(core::mem::offset_of!(Gx86SysctlT, sval) == 24);
    assert!(core::mem::size_of::<Gx86SysctlT>() == 32);
    assert!(core::mem::align_of::<Gx86SysctlT>() == 8);
};

impl Default for Gx86SysctlT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/syscall.c:1158
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:1158:14)[36] g_x86_sysctl` (src/syscall.c:1158).
pub(super) static G_X86_SYSCTL: crate::util::RacyCell<[Gx86SysctlT; 36]> =
    // SAFETY: all-zero bytes are a valid `[Gx86SysctlT; 36]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `x86_sysctl_find` (src/syscall.c:1184).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x86_sysctl_find(name: *const c_char) -> i32 {
    todo!("port x86_sysctl_find")
}

/// Port of C `x86_sysctl_value` (src/syscall.c:1193).
pub(super) fn x86_sysctl_value(idx: i32) -> u64 {
    todo!("port x86_sysctl_value")
}

/// Port of C `x86_sysctl_emit` (src/syscall.c:1214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x86_sysctl_emit(cpu: *mut Cpu, idx: i32, oldp: u64, oldlenp: u64) -> i32 {
    todo!("port x86_sysctl_emit")
}

/// Port of C `ocerz_sysctl_x86_value` (src/syscall.c:1247).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sysctl_x86_value(name: *const c_char, s: *mut *const c_char, v: *mut u64, width: *mut u32) -> i32 {
    todo!("port ocerz_sysctl_x86_value")
}

/// Port of C `ocerz_sysctl_x86_name` (src/syscall.c:1268).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sysctl_x86_name(mib: *const i32, n: u32) -> *const c_char {
    todo!("port ocerz_sysctl_x86_name")
}

/// Port of C `ocerz_sysctl_x86_mib` (src/syscall.c:1281).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sysctl_x86_mib(name: *const c_char, mib: [i32; 2]) -> i32 {
    todo!("port ocerz_sysctl_x86_mib")
}

/// Port of C `sys_sysctl` (src/syscall.c:1291).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sysctl(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_sysctl")
}

/// Port of C `sys_mac_syscall_log` (src/syscall.c:1358).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_mac_syscall_log(cpu: *mut Cpu, a: [u64; 8]) {
    todo!("port sys_mac_syscall_log")
}

/// Port of C `sys_mac_syscall` (src/syscall.c:1373).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_mac_syscall(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_mac_syscall")
}

/// Port of C `sys_sysctlbyname` (src/syscall.c:1415).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sysctlbyname(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_sysctlbyname")
}

/// C `ocerz_kevent_qos_s` (syscall.c:1456).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzKeventQosS {
    pub ident: u64,
    pub filter: i16,
    pub flags: u16,
    pub qos: u32,
    pub udata: u64,
    pub fflags: u32,
    pub xflags: u32,
    pub data: i64,
    pub ext: [u64; 4],
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzKeventQosS, ident) == 0);
    assert!(core::mem::offset_of!(OcerzKeventQosS, filter) == 8);
    assert!(core::mem::offset_of!(OcerzKeventQosS, flags) == 10);
    assert!(core::mem::offset_of!(OcerzKeventQosS, qos) == 12);
    assert!(core::mem::offset_of!(OcerzKeventQosS, udata) == 16);
    assert!(core::mem::offset_of!(OcerzKeventQosS, fflags) == 24);
    assert!(core::mem::offset_of!(OcerzKeventQosS, xflags) == 28);
    assert!(core::mem::offset_of!(OcerzKeventQosS, data) == 32);
    assert!(core::mem::offset_of!(OcerzKeventQosS, ext) == 40);
    assert!(core::mem::size_of::<OcerzKeventQosS>() == 72);
    assert!(core::mem::align_of::<OcerzKeventQosS>() == 8);
};

impl Default for OcerzKeventQosS {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ocerz_kev_stride` (src/syscall.c:1479).
pub(super) fn kev_stride() -> u64 {
    todo!("port ocerz_kev_stride")
}

// TODO(port): C macro OCERZ_KEVENT_QOS_S = ( ocerz_kev_stride ( ) ) (src/syscall.c:1486)

/// C `OCERZ_WQ_KEVENT_LIST_LEN` (src/syscall.c:1488).
pub(super) const WQ_KEVENT_LIST_LEN: u64 = 16u64;

/// C `OCERZ_OOL_COPY_MAX` (src/syscall.c:1489).
pub(super) const OOL_COPY_MAX: u64 = 64u64 * 1024u64 * 1024u64;

/// C `OCERZ_KEVENT_QOS_REARM` (src/syscall.c:1491).
pub(super) const KEVENT_QOS_REARM: u64 = 0x48u64;

/// C `OCERZ_EVFILT_TIMER` (src/syscall.c:1498).
pub(super) const EVFILT_TIMER: i64 = -7i64;

/// C `OCERZ_NOTE_LEEWAY` (src/syscall.c:1499).
pub(super) const NOTE_LEEWAY: u64 = 0x00000010u64;

/// C `OCERZ_NOTE_MACHTIME` (src/syscall.c:1500).
pub(super) const NOTE_MACHTIME: u64 = 0x00000100u64;

/// C `OCERZ_WQ_FLAG_OVERCOMMIT` (src/syscall.c:1502).
pub(super) const WQ_FLAG_OVERCOMMIT: u64 = 0x10000u64;

/// C `OCERZ_PTHREAD_PRIORITY_OVERCOMMIT` (src/syscall.c:1503).
pub(super) const PTHREAD_PRIORITY_OVERCOMMIT: u64 = 0x80000000u64;

/// C `OCERZ_PTHREAD_PRIORITY_COOPERATIVE` (src/syscall.c:1505).
pub(super) const PTHREAD_PRIORITY_COOPERATIVE: u64 = 0x08000000u64;

/// C `OCERZ_WQ_FLAG_COOPERATIVE` (src/syscall.c:1506).
pub(super) const WQ_FLAG_COOPERATIVE: u64 = 0x01000000u64;

/// Port of C `wl_dqdump` (src/syscall.c:1508).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn wl_dqdump(tag: *const c_char, id: u64, cpun: u32, kp: u32) {
    todo!("port wl_dqdump")
}

thread_local! {
    /// C `static __thread void ** g_hostwq_tl_events` (src/syscall.c:1520).
    pub(super) static G_HOSTWQ_TL_EVENTS: core::cell::Cell<*mut *mut c_void> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

thread_local! {
    /// C `static __thread int * g_hostwq_tl_nevents` (src/syscall.c:1521).
    pub(super) static G_HOSTWQ_TL_NEVENTS: core::cell::Cell<*mut i32> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

thread_local! {
    /// C `static __thread int g_hostwq_tl_evcap` (src/syscall.c:1522).
    pub(super) static G_HOSTWQ_TL_EVCAP: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// C `ocerz_worker_pub` (syscall.c:1524).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzWorkerPub {
    pub m: libc::pthread_mutex_t,
    pub c: libc::pthread_cond_t,
    pub published: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzWorkerPub, m) == 0);
    assert!(core::mem::offset_of!(OcerzWorkerPub, c) == 64);
    assert!(core::mem::offset_of!(OcerzWorkerPub, published) == 112);
    assert!(core::mem::size_of::<OcerzWorkerPub>() == 120);
    assert!(core::mem::align_of::<OcerzWorkerPub>() == 8);
};

impl Default for OcerzWorkerPub {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cpu_fresh_thread_state` (src/syscall.c:1530).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cpu_fresh_thread_state(c: *mut Cpu) {
    todo!("port cpu_fresh_thread_state")
}

/// C `ocerz_worker` (syscall.c:1542).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzWorker {
    pub vm: *mut Vm,
    pub cpu: Cpu,
    pub counts_wq: i32,
    pub pub_: *mut OcerzWorkerPub,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzWorker, vm) == 0);
    assert!(core::mem::offset_of!(OcerzWorker, cpu) == 16);
    assert!(core::mem::offset_of!(OcerzWorker, counts_wq) == 8240);
    assert!(core::mem::offset_of!(OcerzWorker, pub_) == 8248);
    assert!(core::mem::size_of::<OcerzWorker>() == 8256);
    assert!(core::mem::align_of::<OcerzWorker>() == 16);
};

impl Default for OcerzWorker {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static volatile int g_wq_running` (src/syscall.c:1549).
pub(super) static G_WQ_RUNNING: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t[128] g_active_wl` (src/syscall.c:1551).
pub(super) static G_ACTIVE_WL: crate::util::RacyCell<[u64; 128]> =
    // SAFETY: all-zero bytes are a valid `[u64; 128]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/syscall.c:1552
/// C `static pthread_mutex_t g_wl_lock` (src/syscall.c:1552).
pub(super) static G_WL_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `wl_try_acquire` (src/syscall.c:1554).
pub(super) fn wl_try_acquire(id: u64) -> i32 {
    todo!("port wl_try_acquire")
}

/// Port of C `wl_release` (src/syscall.c:1577).
pub(super) fn wl_release(id: u64) {
    todo!("port wl_release")
}

/// Port of C `ocerz_cpu_count` (src/syscall.c:1590).
pub(super) fn cpu_count() -> i32 {
    todo!("port ocerz_cpu_count")
}

/// Port of C `ocerz_next_cpu_number` (src/syscall.c:1604).
pub(super) fn next_cpu_number() -> i32 {
    todo!("port ocerz_next_cpu_number")
}

/// Port of C `ocerz_worker_entry` (src/syscall.c:1614).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn worker_entry(p: *mut c_void) -> *mut c_void {
    todo!("port ocerz_worker_entry")
}

/// Port of C `ocerz_spawn_worker` (src/syscall.c:1662).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn spawn_worker(vm: *mut Vm, tmpl: *const Cpu) -> i32 {
    todo!("port ocerz_spawn_worker")
}

/// Port of C `ocerz_fork_prepare` (src/syscall.c:1694).
pub(super) fn fork_prepare() {
    todo!("port ocerz_fork_prepare")
}

/// Port of C `ocerz_fork_parent` (src/syscall.c:1704).
pub(super) fn fork_parent() {
    todo!("port ocerz_fork_parent")
}

/// Port of C `ocerz_fork_child` (src/syscall.c:1714).
pub(super) fn fork_child() {
    todo!("port ocerz_fork_child")
}

// TODO(port): initializer at src/syscall.c:1734
/// C `static pthread_once_t g_fork_atfork_once` (src/syscall.c:1734).
pub(super) static G_FORK_ATFORK_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_fork_atfork_error` (src/syscall.c:1735).
pub(super) static G_FORK_ATFORK_ERROR: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_fork_register_atfork` (src/syscall.c:1737).
pub(super) fn fork_register_atfork() {
    todo!("port ocerz_fork_register_atfork")
}

/// Port of C `ocerz_fork_register` (src/syscall.c:1743).
pub fn fork_register() {
    todo!("port ocerz_fork_register")
}

/// Port of C `guest_fork_apply` (src/syscall.c:1748).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_fork_apply(vm: *mut Vm, out: *mut i32) -> i32 {
    todo!("port guest_fork_apply")
}

/// Port of C `sys_fork` (src/syscall.c:1769).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_fork(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_fork")
}

/// Port of C `ocerz_guest_fork` (src/syscall.c:1786).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_fork(vm: *mut Vm, cpu: *mut Cpu, pid_out: *mut i32) -> i32 {
    todo!("port ocerz_guest_fork")
}

/// Port of C `ocerz_self_path` (src/syscall.c:1796).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn self_path() -> *const c_char {
    todo!("port ocerz_self_path")
}

/// Port of C `env_inject_lowbase` (src/syscall.c:1807).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn env_inject_lowbase(henv: *mut *mut c_char, m: i32, cap: i32) -> i32 {
    todo!("port env_inject_lowbase")
}

/// C `PSFA_STRIDE` (src/syscall.c:1842).
pub(super) const PSFA_STRIDE: u64 = 1040u64;

/// C `PSFA_OPEN` (src/syscall.c).
pub(super) const PSFA_OPEN: i64 = 0;

/// C `PSFA_CLOSE` (src/syscall.c).
pub(super) const PSFA_CLOSE: i64 = 1;

/// C `PSFA_DUP2` (src/syscall.c).
pub(super) const PSFA_DUP2: i64 = 2;

/// C `PSFA_INHERIT` (src/syscall.c).
pub(super) const PSFA_INHERIT: i64 = 3;

/// C `PSFA_FILEPORT_DUP2` (src/syscall.c).
pub(super) const PSFA_FILEPORT_DUP2: i64 = 4;

/// C `PSFA_CHDIR` (src/syscall.c).
pub(super) const PSFA_CHDIR: i64 = 5;

/// C `PSFA_FCHDIR` (src/syscall.c).
pub(super) const PSFA_FCHDIR: i64 = 6;

// TODO(port): C macro SPAWN_FLAGS_PUBLIC = 0x44cf (src/syscall.c:1844)

/// Port of C `spawn_guest_path` (src/syscall.c:1846).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn spawn_guest_path(g: u64) -> *const c_char {
    todo!("port spawn_guest_path")
}

/// Port of C `spawn_attr_sanitized` (src/syscall.c:1852).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn spawn_attr_sanitized(
    at: *mut *mut c_void,
    flags: i16,
    def: *const libc::sigset_t,
    mask: libc::sigset_t,
    pgroup: i32,
) {
    todo!("port spawn_attr_sanitized")
}

/// Port of C `spawn_guest_args` (src/syscall.c:1865).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn spawn_guest_args(
    adesc: u64,
    at: *mut *mut c_void,
    have_at: *mut i32,
    fa: *mut *mut c_void,
    have_fa: *mut i32,
) -> i32 {
    todo!("port spawn_guest_args")
}

/// Port of C `file_has_slice` (src/syscall.c:1944).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn file_has_slice(path: *const c_char, cputype: u32) -> i32 {
    todo!("port file_has_slice")
}

/// Port of C `file_has_x86_slice` (src/syscall.c:1970).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn file_has_x86_slice(path: *const c_char) -> i32 {
    todo!("port file_has_x86_slice")
}

/// Port of C `file_links_xcselect` (src/syscall.c:1975).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn file_links_xcselect(path: *const c_char) -> i32 {
    todo!("port file_links_xcselect")
}

/// Port of C `guest_child_runs_native` (src/syscall.c:1994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_child_runs_native(path: *const c_char) -> i32 {
    todo!("port guest_child_runs_native")
}

/// Port of C `extract_plist_path` (src/syscall.c:2030).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn extract_plist_path(cmd: *const c_char, out: *mut c_char, outsz: usize) -> i32 {
    todo!("port extract_plist_path")
}

/// Port of C `launchctl_enable_label` (src/syscall.c:2046).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn launchctl_enable_label(label: *const c_char) {
    todo!("port launchctl_enable_label")
}

/// Port of C `plistbuddy` (src/syscall.c:2062).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn plistbuddy(path: *const c_char, cmd: *const c_char, out: *mut c_char, outsz: usize) -> i32 {
    todo!("port plistbuddy")
}

/// Port of C `file_contains` (src/syscall.c:2120).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn file_contains(path: *const c_char, needle: *const c_char) -> i32 {
    todo!("port file_contains")
}

/// Port of C `launchd_plist_mode` (src/syscall.c:2142).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn launchd_plist_mode(path: *const c_char) {
    todo!("port launchd_plist_mode")
}

/// Port of C `rewrite_launchd_plist_for_ocerz` (src/syscall.c:2158).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rewrite_launchd_plist_for_ocerz(path: *const c_char, self_: *const c_char) {
    todo!("port rewrite_launchd_plist_for_ocerz")
}

/// Port of C `spawn_rewrite_launchd` (src/syscall.c:2199).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn spawn_rewrite_launchd(hargv: *const *mut c_char, n: i32, self_: *const c_char) {
    todo!("port spawn_rewrite_launchd")
}

/// Port of C `spawn_mock_keychain` (src/syscall.c:2211).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn spawn_mock_keychain(hargv: *mut *mut c_char, n: i32, at: i32, gpath: *const c_char) -> i32 {
    todo!("port spawn_mock_keychain")
}

/// Port of C `shebang_split` (src/syscall.c:2226).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn shebang_split(
    path: *const c_char,
    line: *mut c_char,
    cap: usize,
    interp: *mut *const c_char,
    arg: *mut *const c_char,
) -> i32 {
    todo!("port shebang_split")
}

/// Port of C `guest_child_argv` (src/syscall.c:2260).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_child_argv(
    hargv: *mut *mut c_char,
    cap: i32,
    self_: *const c_char,
    path: *const c_char,
    argv: *const *mut c_char,
    shline: *mut c_char,
    shcap: usize,
) -> i32 {
    todo!("port guest_child_argv")
}

/// Port of C `guest_child_env` (src/syscall.c:2290).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_child_env(henv: *mut *mut c_char, cap: i32, envp: *const *mut c_char) {
    todo!("port guest_child_env")
}

/// Port of C `guest_child_profile` (src/syscall.c:2299).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_child_profile(path: *const c_char) {
    todo!("port guest_child_profile")
}

/// Port of C `guest_vector` (src/syscall.c:2305).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_vector(gv: u64, out: *mut *mut c_char, cap: i32) -> i32 {
    todo!("port guest_vector")
}

/// C `GUEST_ARGV_MAX` (src/syscall.c:2315).
pub(super) const GUEST_ARGV_MAX: u64 = 256u64;

/// C `GUEST_ENV_MAX` (src/syscall.c:2316).
pub(super) const GUEST_ENV_MAX: u64 = 512u64;

/// Port of C `guest_spawn_apply` (src/syscall.c:2318).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_spawn_apply(
    vm: *mut Vm,
    pid: *mut i32,
    path: *const c_char,
    fa: *const *mut c_void,
    at: *const *mut c_void,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> i32 {
    todo!("port guest_spawn_apply")
}

/// Port of C `guest_exec_apply` (src/syscall.c:2348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_exec_apply(path: *const c_char, argv: *const *mut c_char, envp: *const *mut c_char) -> i32 {
    todo!("port guest_exec_apply")
}

/// Port of C `sys_posix_spawn` (src/syscall.c:2387).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_posix_spawn(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_posix_spawn")
}

/// Port of C `sys_execve` (src/syscall.c:2418).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_execve(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_execve")
}

/// Port of C `ocerz_guest_execve` (src/syscall.c:2432).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_execve(
    vm: *mut Vm,
    cpu: *mut Cpu,
    path: *const c_char,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> i32 {
    todo!("port ocerz_guest_execve")
}

/// Port of C `ocerz_guest_posix_spawn` (src/syscall.c:2440).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_posix_spawn(
    vm: *mut Vm,
    cpu: *mut Cpu,
    pid: *mut i32,
    path: *const c_char,
    fa: *const *mut c_void,
    attr: *const *mut c_void,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> i32 {
    todo!("port ocerz_guest_posix_spawn")
}

// TODO(port): C macro OCERZ_PTHREAD_COOKIE = 0x7ff8436bd690ull (src/syscall.c:2470)

/// C `OCERZ_WQ_GUARD_SIZE` (src/syscall.c:2471).
pub(super) const WQ_GUARD_SIZE: u64 = 0x1000u64;

/// Port of C `async_accept` (src/syscall.c:2475).
pub(super) fn async_accept(guest_mask: u64) -> u32 {
    todo!("port async_accept")
}

// TODO(port): C function-like macro `OCERZ_ENV_ON` at src/syscall.c:2481

/// Port of C `sys_workq_kernreturn` (src/syscall.c:2483).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_workq_kernreturn(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_workq_kernreturn")
}

/// C `OCERZ_WQ_FLAG_BASE` (src/syscall.c:2639).
pub(super) const WQ_FLAG_BASE: u64 = 0x40000u64 | 0x200000u64 | 0x4000u64;

/// C `OCERZ_WQ_FLAG_WORKLOOP` (src/syscall.c:2640).
pub(super) const WQ_FLAG_WORKLOOP: u64 = 0x400000u64;

/// C `OCERZ_WQ_FLAG_KEVENT` (src/syscall.c:2641).
pub(super) const WQ_FLAG_KEVENT: u64 = 0x80000u64;

/// C `OCERZ_WQ_FLAG_REUSE` (src/syscall.c:2643).
pub(super) const WQ_FLAG_REUSE: u64 = 0x20000u64;

/// C `OCERZ_WQ_FLAG_EVENT_MANAGER` (src/syscall.c:2644).
pub(super) const WQ_FLAG_EVENT_MANAGER: u64 = 0x100000u64;

/// C `OCERZ_PTHREAD_PRIORITY_EVENT_MANAGER` (src/syscall.c:2646).
pub(super) const PTHREAD_PRIORITY_EVENT_MANAGER: u64 = 0x02000000u64;

// TODO(port): C macro OCERZ_PTHREAD_TSD_SLOT_QOS = ( ( pthread_key_t ) 4 ) (src/syscall.c:2647)

/// Port of C `ocerz_hostwq_is_manager` (src/syscall.c:2649).
pub(super) fn hostwq_is_manager() -> i32 {
    todo!("port ocerz_hostwq_is_manager")
}

/// C `OCERZ_EVFILT_WORKLOOP` (src/syscall.c:2655).
pub(super) const EVFILT_WORKLOOP: i64 = -17i64;

/// Port of C `ocerz_spawn_workloop_worker` (src/syscall.c:2657).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn spawn_workloop_worker(
    vm: *mut Vm,
    cpu: *const Cpu,
    workloop_id: u64,
    changelist: u64,
    nchanges: i32,
) -> i32 {
    todo!("port ocerz_spawn_workloop_worker")
}

/// C `static OcerzVM * g_hostwq_vm` (src/syscall.c:2744).
pub(super) static G_HOSTWQ_VM: core::sync::atomic::AtomicPtr<Vm> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

thread_local! {
    /// C `static __thread uint64_t g_hostwq_tl_region` (src/syscall.c:2746).
    pub(super) static G_HOSTWQ_TL_REGION: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

thread_local! {
    /// C `static __thread int g_hostwq_tl_fatal` (src/syscall.c:2748).
    pub(super) static G_HOSTWQ_TL_FATAL: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// C `static pthread_key_t g_hostwq_exit_key` (src/syscall.c:2749).
pub(super) static G_HOSTWQ_EXIT_KEY: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/syscall.c:2750
/// C `static pthread_once_t g_hostwq_exit_once` (src/syscall.c:2750).
pub(super) static G_HOSTWQ_EXIT_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_hostwq_exit_key_init` (src/syscall.c:2754).
pub(super) fn hostwq_exit_key_init() {
    todo!("port ocerz_hostwq_exit_key_init")
}

/// Port of C `ocerz_hostwq_mark_region` (src/syscall.c:2759).
pub(super) fn hostwq_mark_region(region: u64) {
    todo!("port ocerz_hostwq_mark_region")
}

/// Port of C `ocerz_no_stackbounds` (src/syscall.c:2765).
pub(super) fn no_stackbounds() -> i32 {
    todo!("port ocerz_no_stackbounds")
}

/// Port of C `ocerz_shadow_scan` (src/syscall.c:2772).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn shadow_scan(tag: *const c_char, id: u64, gaddr: u64, len: u64) {
    todo!("port ocerz_shadow_scan")
}

/// Port of C `ocerz_release_received_ool` (src/syscall.c:2795).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn release_received_ool(
    descriptor: *const c_void,
    type_: u8,
    address: u64,
    bytes: u64,
    keep_port_rights: i32,
) {
    todo!("port ocerz_release_received_ool")
}

/// Port of C `ocerz_bridge_mach_msg` (src/syscall.c:2819).
pub(super) fn bridge_mach_msg(hbuf: u64, sz: u64) -> u64 {
    todo!("port ocerz_bridge_mach_msg")
}

/// Port of C `ocerz_mach_err_interesting` (src/syscall.c:2906).
pub(super) fn mach_err_interesting(r: u64) -> i32 {
    todo!("port ocerz_mach_err_interesting")
}

/// Port of C `ocerz_guest_ns_to_host_ticks` (src/syscall.c:2915).
pub(super) fn guest_ns_to_host_ticks(ns: u64) -> u64 {
    todo!("port ocerz_guest_ns_to_host_ticks")
}

/// Port of C `ocerz_host_ticks_to_guest_ns` (src/syscall.c:2932).
pub(super) fn host_ticks_to_guest_ns(ticks: u64) -> u64 {
    todo!("port ocerz_host_ticks_to_guest_ns")
}

// TODO(port): C function-like macro `TC_POLICY_FLAVOR` at src/syscall.c:2960

/// C `tc_policy_save` (syscall.c:2961).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TcPolicySave {
    pub msg: u64,
    pub orig: [u32; 3],
    pub n: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(TcPolicySave, msg) == 0);
    assert!(core::mem::offset_of!(TcPolicySave, orig) == 8);
    assert!(core::mem::offset_of!(TcPolicySave, n) == 20);
    assert!(core::mem::size_of::<TcPolicySave>() == 24);
    assert!(core::mem::align_of::<TcPolicySave>() == 8);
};

impl Default for TcPolicySave {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `tc_policy_xlate_off` (src/syscall.c:2963).
pub(super) fn tc_policy_xlate_off() -> i32 {
    todo!("port tc_policy_xlate_off")
}

/// Port of C `tc_policy_send` (src/syscall.c:2970).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_policy_send(gmsg: u64, send_size: u32, ts: *mut TcPolicySave) {
    todo!("port tc_policy_send")
}

/// Port of C `tc_policy_send_done` (src/syscall.c:2995).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tc_policy_send_done(ts: *const TcPolicySave, kr: u64) {
    todo!("port tc_policy_send_done")
}

/// Port of C `tc_policy_get_request` (src/syscall.c:3003).
pub(super) fn tc_policy_get_request(gmsg: u64) -> i32 {
    todo!("port tc_policy_get_request")
}

/// Port of C `tc_policy_get_reply` (src/syscall.c:3010).
pub(super) fn tc_policy_get_reply(reply: u64, rcv_size: u32) {
    todo!("port tc_policy_get_reply")
}

/// Port of C `tod_block_ns` (src/syscall.c:3042).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn tod_block_ns(q: *const u64, tick: u64) -> u64 {
    todo!("port tod_block_ns")
}

/// Port of C `commpage_timeofday_refresh` (src/syscall.c:3052).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn commpage_timeofday_refresh(tick_out: *mut u64) -> u64 {
    todo!("port commpage_timeofday_refresh")
}

/// Port of C `sys_gettimeofday` (src/syscall.c:3093).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_gettimeofday(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_gettimeofday")
}

/// Port of C `ocerz_kev_timer_to_host` (src/syscall.c:3123).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn kev_timer_to_host(hev: *mut c_void, nev: i32) {
    todo!("port ocerz_kev_timer_to_host")
}

/// Port of C `ocerz_log_mach_send_err` (src/syscall.c:3149).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn log_mach_send_err(trap: i32, kr: u64, a: *const u64, gmsg: u64, cpu: *const Cpu) {
    todo!("port ocerz_log_mach_send_err")
}

/// C `ocerz_ool_save` (syscall.c:3196).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzOolSave {
    pub off: u64,
    pub orig: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzOolSave, off) == 0);
    assert!(core::mem::offset_of!(OcerzOolSave, orig) == 8);
    assert!(core::mem::size_of::<OcerzOolSave>() == 16);
    assert!(core::mem::align_of::<OcerzOolSave>() == 8);
};

impl Default for OcerzOolSave {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/syscall.c:3198
/// C `static int g_sendxlate_off` (src/syscall.c:3198).
pub(super) static G_SENDXLATE_OFF: AtomicI32 = AtomicI32::new(0);

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:3200:17)` (syscall.c:3200).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GVmmapPadT {
    pub armed: i32,
    pub head_lo: u64,
    pub head_n: u64,
    pub tail_lo: u64,
    pub tail_n: u64,
    pub head: *mut u8,
    pub tail: *mut u8,
}

const _: () = {
    assert!(core::mem::offset_of!(GVmmapPadT, armed) == 0);
    assert!(core::mem::offset_of!(GVmmapPadT, head_lo) == 8);
    assert!(core::mem::offset_of!(GVmmapPadT, head_n) == 16);
    assert!(core::mem::offset_of!(GVmmapPadT, tail_lo) == 24);
    assert!(core::mem::offset_of!(GVmmapPadT, tail_n) == 32);
    assert!(core::mem::offset_of!(GVmmapPadT, head) == 40);
    assert!(core::mem::offset_of!(GVmmapPadT, tail) == 48);
    assert!(core::mem::size_of::<GVmmapPadT>() == 56);
    assert!(core::mem::align_of::<GVmmapPadT>() == 8);
};

impl Default for GVmmapPadT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

thread_local! {
    /// C `static __thread struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:3200:17) g_vmmap_pad` (src/syscall.c:3205).
    pub(super) static G_VMMAP_PAD: core::cell::RefCell<GVmmapPadT> = const { core::cell::RefCell::new(unsafe { core::mem::zeroed() }) };
}

/// Port of C `vmmap_pad_take` (src/syscall.c:3207).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn vmmap_pad_take(lo: u64, n: u64) -> *mut u8 {
    todo!("port vmmap_pad_take")
}

/// Port of C `vmmap_pad_save` (src/syscall.c:3231).
pub(super) fn vmmap_pad_save(gmsg: u64, send_size: u32) {
    todo!("port vmmap_pad_save")
}

/// Port of C `vmmap_pad_restore` (src/syscall.c:3262).
pub(super) fn vmmap_pad_restore() {
    todo!("port vmmap_pad_restore")
}

/// Port of C `peer_g2h` (src/syscall.c:3281).
pub(super) fn peer_g2h(ga: u64) -> u64 {
    todo!("port peer_g2h")
}

/// Port of C `xlate_task_vm_request` (src/syscall.c:3298).
pub(super) fn xlate_task_vm_request(gmsg: u64, send_size: u32, msg_id: u32) {
    todo!("port xlate_task_vm_request")
}

/// Port of C `xlate_gpu_nocopy_buffer` (src/syscall.c:3322).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn xlate_gpu_nocopy_buffer(gmsg: u64, send_size: u32, saved: *mut OcerzOolSave) -> i32 {
    todo!("port xlate_gpu_nocopy_buffer")
}

/// Port of C `ocerz_send_xlate_descriptors` (src/syscall.c:3351).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn send_xlate_descriptors(
    gmsg: u64,
    send_size: u32,
    saved: *mut OcerzOolSave,
    max_saved: i32,
) -> i32 {
    todo!("port ocerz_send_xlate_descriptors")
}

/// Port of C `ocerz_send_restore_descriptors` (src/syscall.c:3473).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn send_restore_descriptors(gmsg: u64, saved: *const OcerzOolSave, n: i32) {
    todo!("port ocerz_send_restore_descriptors")
}

/// Port of C `ocerz_reply_xlate_vm_region` (src/syscall.c:3482).
pub(super) fn reply_xlate_vm_region(reply_buf: u64, recv_size: u32, req_addr: u64) {
    todo!("port ocerz_reply_xlate_vm_region")
}

/// Port of C `ocerz_send_xlate_vector` (src/syscall.c:3532).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn send_xlate_vector(
    gvec: u64,
    count: u32,
    sending: i32,
    receiving: i32,
    saved: *mut OcerzOolSave,
    max_saved: i32,
) -> i32 {
    todo!("port ocerz_send_xlate_vector")
}

/// Port of C `ocerz_hostwq_bridge` (src/syscall.c:3582).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn hostwq_bridge(extra_r8: u64, workloop_id: u64, hev: *const c_void, nev: i32) {
    todo!("port ocerz_hostwq_bridge")
}

/// Port of C `ocerz_hostwq_queue_cb` (src/syscall.c:3738).
pub(super) fn hostwq_queue_cb(pri: u64) {
    todo!("port ocerz_hostwq_queue_cb")
}

/// Port of C `ocerz_wq_run_exit` (src/syscall.c:3807).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn wq_run_exit(vm: *mut Vm, t: *mut Cpu, pth: u64, kp: u32) -> i32 {
    todo!("port ocerz_wq_run_exit")
}

/// Port of C `ocerz_hostwq_thread_exit` (src/syscall.c:3829).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn hostwq_thread_exit(arg: *mut c_void) {
    todo!("port ocerz_hostwq_thread_exit")
}

/// Port of C `ocerz_hostwq_kevent_cb` (src/syscall.c:3850).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn hostwq_kevent_cb(events: *mut *mut c_void, nevents: *mut i32) {
    todo!("port ocerz_hostwq_kevent_cb")
}

/// Port of C `ocerz_hostwq_workloop_cb` (src/syscall.c:3882).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn hostwq_workloop_cb(workloop_id: *mut u64, events: *mut *mut c_void, nevents: *mut i32) {
    todo!("port ocerz_hostwq_workloop_cb")
}

/// Port of C `ocerz_hostwq_register` (src/syscall.c:3921).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn hostwq_register(vm: *mut Vm) {
    todo!("port ocerz_hostwq_register")
}

/// Port of C `sys_kevent_id` (src/syscall.c:3940).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_kevent_id(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_kevent_id")
}

/// Port of C `sys_kevent_qos` (src/syscall.c:4043).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_kevent_qos(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_kevent_qos")
}

/// Port of C `sys_bsdthread_create` (src/syscall.c:4107).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_bsdthread_create(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_bsdthread_create")
}

/// C `OCERZ_UL_UNFAIR_LOCK` (src/syscall.c:4201).
pub(super) const UL_UNFAIR_LOCK: u64 = 0x00000002u64;

/// C `OCERZ_ULF_WAKE_ALL` (src/syscall.c:4202).
pub(super) const ULF_WAKE_ALL: u64 = 0x00000100u64;

/// C `OCERZ_ULF_WAKE_ALLOW_NON_OWNER` (src/syscall.c:4203).
pub(super) const ULF_WAKE_ALLOW_NON_OWNER: u64 = 0x00000400u64;

/// Port of C `ocerz_bsdthread_sema_is_port` (src/syscall.c:4205).
pub(super) fn bsdthread_sema_is_port(value: u64) -> i32 {
    todo!("port ocerz_bsdthread_sema_is_port")
}

/// Port of C `ocerz_pe_stack_dump` (src/syscall.c:4210).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn pe_stack_dump(cpu: *mut Cpu, tag: *const c_char) {
    todo!("port ocerz_pe_stack_dump")
}

// TODO(port): C macro PEOUT = ( ... ) do { if ( pos < ( int ) sizeof ( line ) - 1 ) pos += snprintf ( line + pos , sizeof ( line ) - ( size_t ) pos , __VA_ARGS__ ) ; } while ( 0 ) (src/syscall.c:4223)

/// Port of C `exitlog_pe_stack` (src/syscall.c:4274).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn exitlog_pe_stack(cpu: *mut Cpu) {
    todo!("port exitlog_pe_stack")
}

/// Port of C `sys_bsdthread_terminate` (src/syscall.c:4279).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_bsdthread_terminate(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_bsdthread_terminate")
}

/// Port of C `guest_sigact_store_user` (src/syscall.c:4332).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_sigact_store_user(oact: u64, sa: *const GuestSigact) {
    todo!("port guest_sigact_store_user")
}

/// Port of C `guest_sigact_install` (src/syscall.c:4339).
pub(super) fn guest_sigact_install(sig: i32, handler: u64, tramp: u64, mask: u32, flags: u32) {
    todo!("port guest_sigact_install")
}

/// Port of C `guest_sig_catchable` (src/syscall.c:4349).
pub(super) fn guest_sig_catchable(sig: i32) -> i32 {
    todo!("port guest_sig_catchable")
}

/// Port of C `sys_sigaction` (src/syscall.c:4355).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sigaction(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_sigaction")
}

/// C `GUEST_SELFSIG_HOST` (src/syscall.c:4374).
pub(super) const GUEST_SELFSIG_HOST: u64 = 0u64;

/// C `GUEST_SELFSIG_PENDING` (src/syscall.c:4375).
pub(super) const GUEST_SELFSIG_PENDING: u64 = 1u64;

/// C `GUEST_SELFSIG_DELIVERED` (src/syscall.c:4376).
pub(super) const GUEST_SELFSIG_DELIVERED: u64 = 2u64;

/// Port of C `guest_selfkill_routed` (src/syscall.c:4378).
pub(super) fn guest_selfkill_routed() -> i32 {
    todo!("port guest_selfkill_routed")
}

/// Port of C `guest_abort_note` (src/syscall.c:4385).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_abort_note(cpu: *mut Cpu) {
    todo!("port guest_abort_note")
}

/// Port of C `guest_self_signal` (src/syscall.c:4400).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_self_signal(cpu: *mut Cpu, signo: i32, defer: i32) -> i32 {
    todo!("port guest_self_signal")
}

/// Port of C `ocerz_guest_thread_port_kill` (src/syscall.c:4434).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_thread_port_kill(vm: *mut Vm, cpu: *mut Cpu, port: u64, sig: i32, err: *mut i32) -> i32 {
    todo!("port ocerz_guest_thread_port_kill")
}

/// Port of C `sys_pthread_kill` (src/syscall.c:4445).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_pthread_kill(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_pthread_kill")
}

/// Port of C `sigmask_trace_addr` (src/syscall.c:4482).
pub(super) fn sigmask_trace_addr(a: u64) {
    todo!("port sigmask_trace_addr")
}

/// Port of C `sigmask_trace` (src/syscall.c:4493).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sigmask_trace(cpu: *mut Cpu, how: *const c_char, old: u64, now: u64) {
    todo!("port sigmask_trace")
}

/// Port of C `guest_sigmask_apply` (src/syscall.c:4520).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_sigmask_apply(cpu: *mut Cpu, how: i32, set: u64, oset: u64) {
    todo!("port guest_sigmask_apply")
}

/// Port of C `sys_sigprocmask` (src/syscall.c:4537).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sigprocmask(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_sigprocmask")
}

/// Port of C `guest_altstack_flags` (src/syscall.c:4545).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_altstack_flags_local(cpu: *const Cpu) -> u32 {
    todo!("port guest_altstack_flags")
}

/// Port of C `guest_sigaltstack_apply` (src/syscall.c:4551).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_sigaltstack_apply(cpu: *mut Cpu, ss: u64, oss: u64) -> i32 {
    todo!("port guest_sigaltstack_apply")
}

/// Port of C `sys_sigaltstack` (src/syscall.c:4577).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sigaltstack(vm: *mut Vm, cpu: *mut Cpu, a: [u64; 8]) -> i32 {
    todo!("port sys_sigaltstack")
}

/// C `OCERZ_MCTX_SIZE` (src/syscall.c:4588).
pub(super) const MCTX_SIZE: u64 = 1032u64;

/// C `OCERZ_MCTX_FULL_SIZE` (src/syscall.c:4589).
pub(super) const MCTX_FULL_SIZE: u64 = 1064u64;

/// C `OCERZ_MCTX_FP_OFF` (src/syscall.c:4590).
pub(super) const MCTX_FP_OFF: u64 = 184u64;

/// C `OCERZ_MCTX_FULL_FP_OFF` (src/syscall.c:4591).
pub(super) const MCTX_FULL_FP_OFF: u64 = 216u64;

/// C `OCERZ_MCTX_FULL_DS_OFF` (src/syscall.c:4592).
pub(super) const MCTX_FULL_DS_OFF: u64 = 184u64;

/// C `OCERZ_FP_MXCSR_OFF` (src/syscall.c:4593).
pub(super) const FP_MXCSR_OFF: u64 = 32u64;

/// C `OCERZ_FP_XMM_OFF` (src/syscall.c:4594).
pub(super) const FP_XMM_OFF: u64 = 168u64;

/// C `OCERZ_FP_YMMH_OFF` (src/syscall.c:4595).
pub(super) const FP_YMMH_OFF: u64 = 588u64;

/// C `OCERZ_REDZONE` (src/syscall.c:4596).
pub(super) const REDZONE: u64 = 128u64;

/// C `OCERZ_SEL_USER_CS64` (src/syscall.c:4597).
pub(super) const SEL_USER_CS64: u64 = 0x2bu64;

/// C `OCERZ_SEL_USER_DS64` (src/syscall.c:4598).
pub(super) const SEL_USER_DS64: u64 = 0x23u64;

/// C `OCERZ_UCTX_SIZE` (src/syscall.c:4599).
pub(super) const UCTX_SIZE: u64 = 768u64;

/// C `OCERZ_SIGINFO_SIZE` (src/syscall.c:4600).
pub(super) const SIGINFO_SIZE: u64 = 104u64;

/// C `OCERZ_UCTX_SEGBASE_COOKIE` (src/syscall.c:4601).
pub(super) const UCTX_SEGBASE_COOKIE: u64 = 0x4f4345525a534547u64;

/// C `OCERZ_UC_SET_ALT_STACK` (src/syscall.c:4602).
pub(super) const UC_SET_ALT_STACK: u64 = 0x40000000u64;

/// C `OCERZ_UC_RESET_ALT_STACK` (src/syscall.c:4603).
pub(super) const UC_RESET_ALT_STACK: u64 = 0x80000000u64;

thread_local! {
    /// C `__thread int g_ocerz_deliver_src`.
    pub static G_OCERZ_DELIVER_SRC: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// Port of C `ocerz_signal_deliver` (src/syscall.c:4607).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_signal_deliver(cpu: *mut Cpu, sig: i32, fault_addr: u64, si_code: i32, err: u32) -> i32 {
    todo!("port ocerz_signal_deliver")
}

/// C `static SysRingEntry * g_bigring` (src/syscall.c:4731).
pub(super) static G_BIGRING: core::sync::atomic::AtomicPtr<UnnamedAtUsersMaitrAArchXIncludeOcerzCpuH1685> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_bigring_n` (src/syscall.c:4732).
pub(super) static G_BIGRING_N: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_bigring_mask` (src/syscall.c:4732).
pub(super) static G_BIGRING_MASK: AtomicU32 = AtomicU32::new(0);
