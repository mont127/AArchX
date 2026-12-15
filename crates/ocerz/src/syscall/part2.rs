//! Lines 4735-9327 of the C file `src/syscall.c`, part 2 of 2 of [`super`].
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

/// Port of C `deliver_async_signals` (src/syscall.c:4735).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn deliver_async_signals(vm: *mut Vm, cpu: *mut Cpu, taken: u32) -> i32 {
    todo!("port deliver_async_signals")
}

/// Port of C `guest_signal_ready` (src/syscall.c:4774).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_signal_ready(cpu: *mut Cpu) -> i32 {
    todo!("port guest_signal_ready")
}

/// Port of C `ocerz_signal_before_syscall` (src/syscall.c:4780).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn signal_before_syscall(cpu: *mut Cpu, insn_rip: u64) -> i32 {
    todo!("port ocerz_signal_before_syscall")
}

/// Port of C `sys_sigreturn` (src/syscall.c:4792).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sigreturn(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_sigreturn")
}

// TODO(port): initializer at src/syscall.c:4880
/// C `static const uint8_t[47] native_sigtramp_code` (src/syscall.c:4880).
pub(super) static NATIVE_SIGTRAMP_CODE: crate::util::RacyCell<[u8; 47]> =
    // SAFETY: all-zero bytes are a valid `[u8; 47]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_native_sigtramp` (src/syscall.c:4887).
pub(super) static G_NATIVE_SIGTRAMP: AtomicU64 = AtomicU64::new(0);

// TODO(port): initializer at src/syscall.c:4888
/// C `static pthread_mutex_t g_native_sigtramp_lock` (src/syscall.c:4888).
pub(super) static G_NATIVE_SIGTRAMP_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_native_sigtramp` (src/syscall.c:4890).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn native_sigtramp(vm: *mut Vm) -> u64 {
    todo!("port ocerz_native_sigtramp")
}

/// Port of C `native_sig_settable` (src/syscall.c:4919).
pub(super) fn native_sig_settable(sig: i32) -> i32 {
    todo!("port native_sig_settable")
}

/// Port of C `native_sigaction` (src/syscall.c:4924).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_sigaction(
    vm: *mut Vm,
    sig: i32,
    nsa: *const GuestSigact,
    oact: u64,
    old_handler: *mut u64,
) -> i32 {
    todo!("port native_sigaction")
}

/// Port of C `ocerz_guest_sigaction_user` (src/syscall.c:4939).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_sigaction_user(vm: *mut Vm, cpu: *mut Cpu, sig: i32, act: u64, oact: u64) -> i32 {
    todo!("port ocerz_guest_sigaction_user")
}

/// Port of C `ocerz_guest_signal` (src/syscall.c:4953).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_signal(vm: *mut Vm, cpu: *mut Cpu, sig: i32, handler: u64, old_handler: *mut u64) -> i32 {
    todo!("port ocerz_guest_signal")
}

/// Port of C `ocerz_guest_sigprocmask` (src/syscall.c:4962).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_sigprocmask(vm: *mut Vm, cpu: *mut Cpu, how: i32, set: u64, oset: u64) -> i32 {
    todo!("port ocerz_guest_sigprocmask")
}

/// Port of C `ocerz_guest_sigaltstack` (src/syscall.c:4969).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_sigaltstack(vm: *mut Vm, cpu: *mut Cpu, ss: u64, oss: u64) -> i32 {
    todo!("port ocerz_guest_sigaltstack")
}

/// Port of C `ocerz_guest_altstack_flags` (src/syscall.c:4974).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_altstack_flags(cpu: *const Cpu) -> u32 {
    todo!("port ocerz_guest_altstack_flags")
}

/// Port of C `ocerz_guest_set_onstack` (src/syscall.c:4979).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_set_onstack(cpu: *mut Cpu, on: i32) {
    todo!("port ocerz_guest_set_onstack")
}

/// Port of C `native_kill_host` (src/syscall.c:4984).
pub(super) fn native_kill_host(port: u32, sig: i32) -> i32 {
    todo!("port native_kill_host")
}

/// Port of C `ocerz_guest_raise` (src/syscall.c:4992).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_raise(vm: *mut Vm, cpu: *mut Cpu, sig: i32) -> i32 {
    todo!("port ocerz_guest_raise")
}

/// Port of C `ocerz_guest_kill_self` (src/syscall.c:5010).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_kill_self(vm: *mut Vm, cpu: *mut Cpu, sig: i32) -> i32 {
    todo!("port ocerz_guest_kill_self")
}

/// Port of C `ocerz_guest_pthread_kill` (src/syscall.c:5023).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_pthread_kill(vm: *mut Vm, cpu: *mut Cpu, thread: u64, sig: i32) -> i32 {
    todo!("port ocerz_guest_pthread_kill")
}

/// Port of C `ocerz_guest_deliver_pending` (src/syscall.c:5043).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_deliver_pending(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_guest_deliver_pending")
}

/// Port of C `sys_sigpending` (src/syscall.c:5050).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sigpending(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_sigpending")
}

/// Port of C `disarm_guest_buffer` (src/syscall.c:5060).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn disarm_guest_buffer(cpu: *mut Cpu, gaddr: u64, len: u64) {
    todo!("port disarm_guest_buffer")
}

/// Port of C `disarm_guest_iov` (src/syscall.c:5075).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn disarm_guest_iov(cpu: *mut Cpu, giov: u64, cnt: u64) {
    todo!("port disarm_guest_iov")
}

/// Port of C `efault_disarm_retry` (src/syscall.c:5086).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn efault_disarm_retry(cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port efault_disarm_retry")
}

/// Port of C `unstick_kickable` (src/syscall.c:5101).
pub(super) fn unstick_kickable(num: i32) -> i32 {
    todo!("port unstick_kickable")
}

/// Port of C `semwait_kick_retry` (src/syscall.c:5110).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn semwait_kick_retry(
    cpu: *mut Cpu,
    num: i32,
    a: *mut u64,
    ret2: *mut u64,
    err: *mut i32,
    t0: u64,
) -> u64 {
    todo!("port semwait_kick_retry")
}

/// Port of C `forward_with_scratch` (src/syscall.c:5129).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn forward_with_scratch(cpu: *mut Cpu, num: i32, a: *mut u64, dual_ret: i32) -> i32 {
    todo!("port forward_with_scratch")
}

/// Port of C `sys_iov` (src/syscall.c:5150).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_iov(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8], num: i32) -> i32 {
    todo!("port sys_iov")
}

/// Port of C `sys_preadv_pwritev` (src/syscall.c:5168).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_preadv_pwritev(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8], num: i32) -> i32 {
    todo!("port sys_preadv_pwritev")
}

/// Port of C `sys_preadv` (src/syscall.c:5184).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_preadv(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_preadv")
}

/// Port of C `sys_pwritev` (src/syscall.c:5185).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_pwritev(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_pwritev")
}

/// Port of C `sys_preadv_nc` (src/syscall.c:5186).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_preadv_nc(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_preadv_nc")
}

/// Port of C `sys_pwritev_nc` (src/syscall.c:5187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_pwritev_nc(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_pwritev_nc")
}

/// C `GUEST_WAITERS` (src/syscall.c:5192).
pub(super) const GUEST_WAITERS: u64 = 64u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:5193:8)` (syscall.c:5193).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GGuestWaitersT {
    pub cpu: *mut Cpu,
    pub accept: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GGuestWaitersT, cpu) == 0);
    assert!(core::mem::offset_of!(GGuestWaitersT, accept) == 8);
    assert!(core::mem::size_of::<GGuestWaitersT>() == 16);
    assert!(core::mem::align_of::<GGuestWaitersT>() == 8);
};

impl Default for GGuestWaitersT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:5193:8)[64] g_guest_waiters` (src/syscall.c:5196).
pub(super) static G_GUEST_WAITERS: crate::util::RacyCell<[GGuestWaitersT; 64]> =
    // SAFETY: all-zero bytes are a valid `[GGuestWaitersT; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/syscall.c:5197
/// C `static pthread_mutex_t g_guest_waiters_lock` (src/syscall.c:5197).
pub(super) static G_GUEST_WAITERS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `guest_waiter` (src/syscall.c:5199).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_waiter(cpu: *mut Cpu, accept: u64) {
    todo!("port guest_waiter")
}

/// Port of C `ocerz_guest_post_to_waiter` (src/syscall.c:5221).
pub fn guest_post_to_waiter(sig: i32) -> i32 {
    todo!("port ocerz_guest_post_to_waiter")
}

/// Port of C `guest_suspend_wait` (src/syscall.c:5238).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_suspend_wait(vm: *mut Vm, cpu: *mut Cpu, suspend: u64) -> i32 {
    todo!("port guest_suspend_wait")
}

/// Port of C `ocerz_guest_sigsuspend` (src/syscall.c:5269).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_sigsuspend(vm: *mut Vm, cpu: *mut Cpu, mask: u64) -> i32 {
    todo!("port ocerz_guest_sigsuspend")
}

/// Port of C `ocerz_guest_deliver_now` (src/syscall.c:5274).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_deliver_now(cpu: *mut Cpu, sig: i32) {
    todo!("port ocerz_guest_deliver_now")
}

/// Port of C `ocerz_guest_sigpending` (src/syscall.c:5280).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_sigpending(cpu: *mut Cpu) -> u32 {
    todo!("port ocerz_guest_sigpending")
}

/// Port of C `ocerz_guest_sigwait` (src/syscall.c:5285).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_sigwait(vm: *mut Vm, cpu: *mut Cpu, want: u32) -> i32 {
    todo!("port ocerz_guest_sigwait")
}

/// Port of C `sys_sigsuspend` (src/syscall.c:5311).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sigsuspend(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_sigsuspend")
}

/// Port of C `sys_sigwait` (src/syscall.c:5345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sigwait(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_sigwait")
}

/// Port of C `sys_identity_only` (src/syscall.c:5378).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_identity_only(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8], num: i32, mask: u8) -> i32 {
    todo!("port sys_identity_only")
}

/// Port of C `sys_connectx` (src/syscall.c:5393).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_connectx(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_connectx")
}

/// Port of C `sys_sendfile` (src/syscall.c:5394).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sendfile(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_sendfile")
}

/// Port of C `sys_recvmsg_x` (src/syscall.c:5395).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_recvmsg_x(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_recvmsg_x")
}

/// Port of C `sys_sendmsg_x` (src/syscall.c:5396).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sendmsg_x(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_sendmsg_x")
}

/// Port of C `sys_semctl` (src/syscall.c:5398).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_semctl(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_semctl")
}

/// C `OCERZ_SHM_ATTACH_MAX` (src/syscall.c:5411).
pub(super) const SHM_ATTACH_MAX: u64 = 64u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:5413:8)` (syscall.c:5413).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GShmAttachT {
    pub gaddr: u64,
    pub size: u64,
    pub host: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(GShmAttachT, gaddr) == 0);
    assert!(core::mem::offset_of!(GShmAttachT, size) == 8);
    assert!(core::mem::offset_of!(GShmAttachT, host) == 16);
    assert!(core::mem::size_of::<GShmAttachT>() == 24);
    assert!(core::mem::align_of::<GShmAttachT>() == 8);
};

impl Default for GShmAttachT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:5413:8)[64] g_shm_attach` (src/syscall.c:5417).
pub(super) static G_SHM_ATTACH: crate::util::RacyCell<[GShmAttachT; 64]> =
    // SAFETY: all-zero bytes are a valid `[GShmAttachT; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/syscall.c:5418
/// C `static pthread_mutex_t g_shm_lock` (src/syscall.c:5418).
pub(super) static G_SHM_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `shm_slot_reserve` (src/syscall.c:5420).
pub(super) fn shm_slot_reserve() -> i32 {
    todo!("port shm_slot_reserve")
}

/// Port of C `shm_slot_release` (src/syscall.c:5434).
pub(super) fn shm_slot_release(slot: i32) {
    todo!("port shm_slot_release")
}

/// Port of C `sys_shmat` (src/syscall.c:5443).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_shmat(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_shmat")
}

/// Port of C `sys_shmdt` (src/syscall.c:5538).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_shmdt(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_shmdt")
}

/// Port of C `sys_readv` (src/syscall.c:5566).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_readv(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_readv")
}

/// Port of C `sys_writev` (src/syscall.c:5571).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_writev(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_writev")
}

/// Port of C `sys_msg` (src/syscall.c:5576).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_msg(cpu: *mut Cpu, a: &[u64; 8], num: i32, is_send: i32) -> i32 {
    todo!("port sys_msg")
}

/// Port of C `sys_recvmsg` (src/syscall.c:5646).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_recvmsg(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_recvmsg")
}

/// Port of C `sys_sendmsg` (src/syscall.c:5652).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sendmsg(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_sendmsg")
}

/// Port of C `sys_recvmsg_nocancel` (src/syscall.c:5658).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_recvmsg_nocancel(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_recvmsg_nocancel")
}

/// Port of C `sys_sendmsg_nocancel` (src/syscall.c:5664).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sendmsg_nocancel(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_sendmsg_nocancel")
}

/// Port of C `sys_ioctl` (src/syscall.c:5670).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_ioctl(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_ioctl")
}

/// Port of C `sys_fcntl` (src/syscall.c:5679).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_fcntl(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_fcntl")
}

// TODO(port): initializer at src/syscall.c:5690
/// C `static const ocerz_bsd_entry[600] bsd_table` (src/syscall.c:5690).
pub(super) static BSD_TABLE: crate::util::RacyCell<[OcerzBsdEntry; 600]> =
    // SAFETY: all-zero bytes are a valid `[OcerzBsdEntry; 600]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_sysfail_note` (src/syscall.c:6070).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sysfail_note(cpu: *mut Cpu, num: i32, eno: i32, orig: *const u64) {
    todo!("port ocerz_sysfail_note")
}

/// Port of C `strace_bsd` (src/syscall.c:6099).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn strace_bsd(vm: *mut Vm, e: *const OcerzBsdEntry, num: i32, orig: *mut u64, cpu: *mut Cpu) {
    todo!("port strace_bsd")
}

/// Port of C `set_comm_field` (src/syscall.c:6129).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn set_comm_field(g: u64, cap: usize, name: *const c_char) {
    todo!("port set_comm_field")
}

/// Port of C `proc_info_self_fixup` (src/syscall.c:6137).
pub(super) fn proc_info_self_fixup(num: i32, orig: *mut u64) {
    todo!("port proc_info_self_fixup")
}

/// Port of C `dispatch_bsd` (src/syscall.c:6171).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dispatch_bsd(vm: *mut Vm, cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port dispatch_bsd")
}

/// Port of C `dispatch_bsd_at` (src/syscall.c:6176).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dispatch_bsd_at(vm: *mut Vm, cpu: *mut Cpu, num: i32, stack_skip: u64) -> i32 {
    todo!("port dispatch_bsd_at")
}

/// Port of C `mach_trap_name` (src/syscall.c:6734).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mach_trap_name(num: i32) -> *const c_char {
    todo!("port mach_trap_name")
}

/// C `OCERZ_SC_UNIVERSE_MAX` (src/syscall.c:6778).
pub(super) const SC_UNIVERSE_MAX: u64 = 16u64;

/// C `ocerz_sc_universe` (syscall.c:6780).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzScUniverse {
    pub uid_key: u64,
    pub address: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzScUniverse, uid_key) == 0);
    assert!(core::mem::offset_of!(OcerzScUniverse, address) == 8);
    assert!(core::mem::size_of::<OcerzScUniverse>() == 16);
    assert!(core::mem::align_of::<OcerzScUniverse>() == 8);
};

impl Default for OcerzScUniverse {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct ocerz_sc_universe[16] g_sc_universes` (src/syscall.c:6785).
pub(super) static G_SC_UNIVERSES: crate::util::RacyCell<[OcerzScUniverse; 16]> =
    // SAFETY: all-zero bytes are a valid `[OcerzScUniverse; 16]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/syscall.c:6786
/// C `static pthread_mutex_t g_sc_universes_lock` (src/syscall.c:6786).
pub(super) static G_SC_UNIVERSES_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_sc_remember_universe` (src/syscall.c:6788).
pub(super) fn sc_remember_universe(uid: u32, address: u64) {
    todo!("port ocerz_sc_remember_universe")
}

/// Port of C `ocerz_sc_find_universe` (src/syscall.c:6815).
pub(super) fn sc_find_universe(uid: u32) -> u64 {
    todo!("port ocerz_sc_find_universe")
}

/// Port of C `ocerz_host_region_is_device` (src/syscall.c:6830).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn host_region_is_device(addr: u64, prot_out: *mut i32) -> i32 {
    todo!("port ocerz_host_region_is_device")
}

/// Port of C `host_region_entry` (src/syscall.c:6849).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn host_region_entry(a: u64, start: *mut u64, end: *mut u64, obj: *mut u32, prot: *mut i32) -> i32 {
    todo!("port host_region_entry")
}

/// C `ALIAS_REG_MAX` (src/syscall.c).
pub(super) const ALIAS_REG_MAX: i64 = 4096;

/// C `struct (unnamed at /Users/maitr/AArchX/src/syscall.c:6868:8)` (syscall.c:6868).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GAliasRegT {
    pub lo: u64,
    pub hi: u64,
    pub obj: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GAliasRegT, lo) == 0);
    assert!(core::mem::offset_of!(GAliasRegT, hi) == 8);
    assert!(core::mem::offset_of!(GAliasRegT, obj) == 16);
    assert!(core::mem::size_of::<GAliasRegT>() == 24);
    assert!(core::mem::align_of::<GAliasRegT>() == 8);
};

impl Default for GAliasRegT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/syscall.c:6868:8)[4096] g_alias_reg` (src/syscall.c:6868).
pub(super) static G_ALIAS_REG: crate::util::RacyCell<[GAliasRegT; 4096]> =
    // SAFETY: all-zero bytes are a valid `[GAliasRegT; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t g_alias_reg_n` (src/syscall.c:6869).
pub(super) static G_ALIAS_REG_N: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_alias_reg_next` (src/syscall.c:6869).
pub(super) static G_ALIAS_REG_NEXT: AtomicU32 = AtomicU32::new(0);

// TODO(port): initializer at src/syscall.c:6870
/// C `static pthread_mutex_t g_alias_reg_lock` (src/syscall.c:6870).
pub(super) static G_ALIAS_REG_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `alias_reg_add` (src/syscall.c:6872).
pub(super) fn alias_reg_add(lo: u64, hi: u64, obj: u32) {
    todo!("port alias_reg_add")
}

/// Port of C `alias_reg_find` (src/syscall.c:6887).
pub(super) fn alias_reg_find(g: u64, obj: u32, any_obj: i32) -> i32 {
    todo!("port alias_reg_find")
}

/// C `alias_walk` (syscall.c:6897).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AliasWalk {
    pub hs: u64,
    pub he: u64,
    pub rlo: u64,
    pub rhi: u64,
    pub hobj: u32,
    pub robj: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(AliasWalk, hs) == 0);
    assert!(core::mem::offset_of!(AliasWalk, he) == 8);
    assert!(core::mem::offset_of!(AliasWalk, rlo) == 16);
    assert!(core::mem::offset_of!(AliasWalk, rhi) == 24);
    assert!(core::mem::offset_of!(AliasWalk, hobj) == 32);
    assert!(core::mem::offset_of!(AliasWalk, robj) == 36);
    assert!(core::mem::size_of::<AliasWalk>() == 40);
    assert!(core::mem::align_of::<AliasWalk>() == 8);
};

impl Default for AliasWalk {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `alias_reg_entry` (src/syscall.c:6899).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn alias_reg_entry(g: u64, obj: u32, w: *mut AliasWalk) -> i32 {
    todo!("port alias_reg_entry")
}

/// Port of C `alias_page_ours_in` (src/syscall.c:6913).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn alias_page_ours_in(hpage: u64, w: *mut AliasWalk) -> i32 {
    todo!("port alias_page_ours_in")
}

/// Port of C `alias_page_ours` (src/syscall.c:6931).
pub(super) fn alias_page_ours(hpage: u64) -> i32 {
    todo!("port alias_page_ours")
}

/// Port of C `alias_page_taken` (src/syscall.c:6937).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn alias_page_taken(hpage: u64, w: *mut AliasWalk) -> i32 {
    todo!("port alias_page_taken")
}

/// Port of C `alias_refresh_if_stale` (src/syscall.c:6947).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn alias_refresh_if_stale(vm: *mut Vm, pointer: u64) -> i32 {
    todo!("port alias_refresh_if_stale")
}

/// Port of C `ocerz_alias_raw_region` (src/syscall.c:6977).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn alias_raw_region(vm: *mut Vm, pointer: u64) -> i32 {
    todo!("port ocerz_alias_raw_region")
}

/// Port of C `alias_raw_region` (src/syscall.c:6982).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn alias_raw_region_local(vm: *mut Vm, pointer: u64, refresh: i32) -> i32 {
    todo!("port alias_raw_region")
}

/// Port of C `ocerz_alias_raw_contiguous` (src/syscall.c:7066).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn alias_raw_contiguous(vm: *mut Vm, pointer: u64) -> i32 {
    todo!("port ocerz_alias_raw_contiguous")
}

/// Port of C `mig_vm_refuse_taken` (src/syscall.c:7107).
pub(super) fn mig_vm_refuse_taken(reply_buf: u64, size: u64) {
    todo!("port mig_vm_refuse_taken")
}

/// Port of C `host_range_shared` (src/syscall.c:7139).
pub(super) fn host_range_shared(addr: u64, size: u64) -> i32 {
    todo!("port host_range_shared")
}

/// Port of C `mig_vm_reply_relocate` (src/syscall.c:7182).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mig_vm_reply_relocate(
    vm: *mut Vm,
    reply_buf: u64,
    preserve_address: i32,
    requested_size: u64,
    alignment: u64,
) {
    todo!("port mig_vm_reply_relocate")
}

/// Port of C `ocerz_reply_relocate_ool` (src/syscall.c:7307).
pub(super) fn reply_relocate_ool(reply_buf: u64, recv_size: u32, trap: i32) {
    todo!("port ocerz_reply_relocate_ool")
}

/// Port of C `ocerz_reply_alias_iokit` (src/syscall.c:7380).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn reply_alias_iokit(vm: *mut Vm, reply_buf: u64, recv_size: u32) {
    todo!("port ocerz_reply_alias_iokit")
}

/// Port of C `ocerz_vmmsg_trace` (src/syscall.c:7449).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn vmmsg_trace(phase: *const c_char, msg: u64, size_limit: u32) {
    todo!("port ocerz_vmmsg_trace")
}

/// Port of C `thread_act_emulate` (src/syscall.c:7480).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn thread_act_emulate(cpu: *mut Cpu, buf: u64, id: u32, rcv_size: u32) -> i32 {
    todo!("port thread_act_emulate")
}

/// Port of C `guest_vm_allocate_apply` (src/syscall.c:7535).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_vm_allocate_apply(vm: *mut Vm, addrp: u64, size: u64, flags: u64) -> i32 {
    todo!("port guest_vm_allocate_apply")
}

/// Port of C `guest_vm_deallocate_apply` (src/syscall.c:7563).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_vm_deallocate_apply(vm: *mut Vm, addr: u64, size: u64) -> i32 {
    todo!("port guest_vm_deallocate_apply")
}

/// Port of C `guest_vm_protect_apply` (src/syscall.c:7571).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_vm_protect_apply(vm: *mut Vm, addr: u64, size: u64, prot: i32) -> i32 {
    todo!("port guest_vm_protect_apply")
}

/// Port of C `ocerz_guest_vm_allocate` (src/syscall.c:7579).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_vm_allocate(vm: *mut Vm, cpu: *mut Cpu, task: u64, addrp: u64, size: u64, flags: i32) -> i32 {
    todo!("port ocerz_guest_vm_allocate")
}

/// Port of C `ocerz_guest_vm_deallocate` (src/syscall.c:7588).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_vm_deallocate(vm: *mut Vm, cpu: *mut Cpu, task: u64, addr: u64, size: u64) -> i32 {
    todo!("port ocerz_guest_vm_deallocate")
}

/// Port of C `ocerz_guest_vm_protect` (src/syscall.c:7601).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_vm_protect(
    vm: *mut Vm,
    cpu: *mut Cpu,
    task: u64,
    addr: u64,
    size: u64,
    set_maximum: i32,
    prot: i32,
) -> i32 {
    todo!("port ocerz_guest_vm_protect")
}

/// Port of C `dispatch_mach` (src/syscall.c:7615).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dispatch_mach(vm: *mut Vm, cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port dispatch_mach")
}

/// C `OCERZ_LDT_MAX` (src/syscall.c:8673).
pub(super) const LDT_MAX: u64 = 8192u64;

/// C `ocerz_ldt_entry` (syscall.c:8674).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcerzLdtEntry {
    pub base: u64,
    pub limit: u32,
    pub access: u8,
    pub big: u8,
    pub is_long: u8,
    pub gran: u8,
    pub present: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(OcerzLdtEntry, base) == 0);
    assert!(core::mem::offset_of!(OcerzLdtEntry, limit) == 8);
    assert!(core::mem::offset_of!(OcerzLdtEntry, access) == 12);
    assert!(core::mem::offset_of!(OcerzLdtEntry, big) == 13);
    assert!(core::mem::offset_of!(OcerzLdtEntry, is_long) == 14);
    assert!(core::mem::offset_of!(OcerzLdtEntry, gran) == 15);
    assert!(core::mem::offset_of!(OcerzLdtEntry, present) == 16);
    assert!(core::mem::size_of::<OcerzLdtEntry>() == 24);
    assert!(core::mem::align_of::<OcerzLdtEntry>() == 8);
};

impl Default for OcerzLdtEntry {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct ocerz_ldt_entry[8192] g_ldt` (src/syscall.c:8683).
pub(super) static G_LDT: crate::util::RacyCell<[OcerzLdtEntry; 8192]> =
    // SAFETY: all-zero bytes are a valid `[OcerzLdtEntry; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/syscall.c:8685
/// C `static int g_ldt_next` (src/syscall.c:8685).
pub(super) static G_LDT_NEXT: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/syscall.c:8686
/// C `static pthread_mutex_t g_ldt_lock` (src/syscall.c:8686).
pub(super) static G_LDT_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static volatile int g_ldt_installed` (src/syscall.c:8687).
pub(super) static G_LDT_INSTALLED: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_ldt_base` (src/syscall.c:8689).
pub fn ldt_base(sel: u32) -> u64 {
    todo!("port ocerz_ldt_base")
}

/// Port of C `ocerz_ldt_is_big` (src/syscall.c:8697).
pub fn ldt_is_big(sel: u32) -> i32 {
    todo!("port ocerz_ldt_is_big")
}

/// Port of C `ocerz_ldt_installed` (src/syscall.c:8705).
pub fn ldt_installed() -> i32 {
    todo!("port ocerz_ldt_installed")
}

/// Port of C `ocerz_ldt_is_long` (src/syscall.c:8710).
pub fn ldt_is_long(sel: u32) -> i32 {
    todo!("port ocerz_ldt_is_long")
}

/// Port of C `ocerz_ldt_install` (src/syscall.c:8718).
pub fn ldt_install(sel: u32, base: u64, limit: u32, access: u8, big: i32, is_long: i32, gran: i32) {
    todo!("port ocerz_ldt_install")
}

/// Port of C `ocerz_ldt_unpack` (src/syscall.c:8741).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ldt_unpack(d: u64, e: *mut OcerzLdtEntry) {
    todo!("port ocerz_ldt_unpack")
}

/// Port of C `ocerz_ldt_pack` (src/syscall.c:8753).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ldt_pack(e: *const OcerzLdtEntry) -> u64 {
    todo!("port ocerz_ldt_pack")
}

/// Port of C `ocerz_ldt_call` (src/syscall.c:8771).
pub fn ldt_call(num: i32, start: i32, descs: u64, count: i32) -> i64 {
    todo!("port ocerz_ldt_call")
}

/// Port of C `dispatch_machdep_ldt` (src/syscall.c:8821).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dispatch_machdep_ldt(cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port dispatch_machdep_ldt")
}

/// Port of C `dispatch_machdep` (src/syscall.c:8832).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn dispatch_machdep(vm: *mut Vm, cpu: *mut Cpu, num: i32) -> i32 {
    todo!("port dispatch_machdep")
}

/// Port of C `pe_scan_print` (src/syscall.c:8903).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pe_scan_print(cpu: *mut Cpu, tag: *const c_char, detail: *const c_char) {
    todo!("port pe_scan_print")
}

/// Port of C `writetrap_check` (src/syscall.c:8920).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn writetrap_check(cpu: *mut Cpu, num: i32) {
    todo!("port writetrap_check")
}

/// Port of C `pagetrap_init` (src/syscall.c:8961).
pub(super) fn pagetrap_init() {
    todo!("port pagetrap_init")
}

/// Port of C `pagetrap_check` (src/syscall.c:8973).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn pagetrap_check(cpu: *mut Cpu, num: i32) {
    todo!("port pagetrap_check")
}

/// Port of C `peekguard` (src/syscall.c:8994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn peekguard(cpu: *mut Cpu, class: i32, num: i32, when: *const c_char) {
    todo!("port peekguard")
}

/// Port of C `ocerz_bigring_init` (src/syscall.c:9020).
pub fn bigring_init() {
    todo!("port ocerz_bigring_init")
}

/// Port of C `ocerz_bigring_dump` (src/syscall.c:9031).
pub fn bigring_dump() {
    todo!("port ocerz_bigring_dump")
}

/// Port of C `ocerz_bigring_push` (src/syscall.c:9048).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn bigring_push(cpu: *mut Cpu, e: *const UnnamedAtUsersMaitrAArchXIncludeOcerzCpuH1685) {
    todo!("port ocerz_bigring_push")
}

/// Port of C `sysring_enter` (src/syscall.c:9057).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sysring_enter(cpu: *mut Cpu, class: i32, num: i32) -> u32 {
    todo!("port sysring_enter")
}

/// Port of C `sysring_exit` (src/syscall.c:9071).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sysring_exit(cpu: *mut Cpu, at: u32, class: i32, num: i32) {
    todo!("port sysring_exit")
}

/// Port of C `restartable_bsd` (src/syscall.c:9108).
pub(super) fn restartable_bsd(num: i32) -> i32 {
    todo!("port restartable_bsd")
}

/// Port of C `ocerz_signals_restart` (src/syscall.c:9121).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn signals_restart(cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_signals_restart")
}

/// Port of C `ocerz_guest_syscall` (src/syscall.c:9141).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_syscall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_guest_syscall")
}

/// Port of C `ocerz_handle_syscall` (src/syscall.c:9152).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_handle_syscall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_handle_syscall")
}
