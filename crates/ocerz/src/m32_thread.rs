//! m32's threads (include/ocerz/m32.h): pthread_create and friends, pthread objects, keys, and
//! thread-local variables.
//!
//! i386 pthread objects are smaller than arm64's (a mutex is 44 bytes, not 64), so the host object lives beside
//! them: the first time a guest object is used its signature word becomes M32_PTHREAD_MAGIC and the next 8 bytes hold
//! a pointer to a host object created from the guest's own initializer (PTHREAD_MUTEX_INITIALIZER, a recursive one,
//! pthread_mutex_init with its attributes).  Every later call finds the host object in O(1) and never takes a lock
//! of ours.  Attribute objects keep their settings in the guest structure itself.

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
use crate::m32_image::M32Image;
use crate::vm::Vm;

/// C `M32_PTHREAD_MAGIC` (src/m32_thread.c:26).
const M32_PTHREAD_MAGIC: u64 = 0x4d333221u64;

// TODO(port): C macro MUTEX_SIG_INIT = 0x32aaaba7u (src/m32_thread.c:27)

// TODO(port): C macro MUTEX_SIG_ERRCHK = 0x32aaaba1u (src/m32_thread.c:28)

// TODO(port): C macro MUTEX_SIG_RECUR = 0x32aaaba2u (src/m32_thread.c:29)

// TODO(port): C macro COND_SIG_INIT = 0x3cb0b1bbu (src/m32_thread.c:30)

// TODO(port): C macro RWLOCK_SIG_INIT = 0x2da8b3b4u (src/m32_thread.c:31)

/// C `ATTR_MAGIC` (src/m32_thread.c:32).
const ATTR_MAGIC: u64 = 0x4d334154u64;

// TODO(port): C function-like macro `RETI` at src/m32_thread.c:34

// TODO(port): initializer at src/m32_thread.c:36
/// C `static pthread_mutex_t g_lock` (src/m32_thread.c:36).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `twin` (src/m32_thread.c:38).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn twin(g: u32) -> *mut c_void {
    todo!("port twin")
}

/// Port of C `set_twin` (src/m32_thread.c:45).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_twin(g: u32, h: *mut c_void) {
    todo!("port set_twin")
}

/// Port of C `mutex_type_of_attr` (src/m32_thread.c:51).
fn mutex_type_of_attr(attr: u32) -> i32 {
    todo!("port mutex_type_of_attr")
}

/// Port of C `mutex_of` (src/m32_thread.c:56).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mutex_of(g: u32) -> *mut libc::pthread_mutex_t {
    todo!("port mutex_of")
}

/// Port of C `cond_of` (src/m32_thread.c:79).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cond_of(g: u32) -> *mut libc::pthread_cond_t {
    todo!("port cond_of")
}

/// Port of C `rwlock_of` (src/m32_thread.c:96).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rwlock_of(g: u32) -> *mut libc::pthread_rwlock_t {
    todo!("port rwlock_of")
}

/// Port of C `sp_mutex_init` (src/m32_thread.c:114).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mutex_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mutex_init")
}

/// Port of C `sp_mutex_destroy` (src/m32_thread.c:126).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mutex_destroy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mutex_destroy")
}

/// Port of C `sp_mutex_lock` (src/m32_thread.c:137).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mutex_lock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mutex_lock")
}

/// Port of C `sp_mutex_trylock` (src/m32_thread.c:138).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mutex_trylock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mutex_trylock")
}

/// Port of C `sp_mutex_unlock` (src/m32_thread.c:139).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mutex_unlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mutex_unlock")
}

/// Port of C `sp_mutexattr_init` (src/m32_thread.c:141).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mutexattr_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mutexattr_init")
}

/// Port of C `sp_mutexattr_settype` (src/m32_thread.c:148).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mutexattr_settype(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mutexattr_settype")
}

/// Port of C `sp_mutexattr_gettype` (src/m32_thread.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mutexattr_gettype(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_mutexattr_gettype")
}

/// Port of C `sp_ok` (src/m32_thread.c:158).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_ok(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ok")
}

/// Port of C `sp_cond_init` (src/m32_thread.c:161).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cond_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_cond_init")
}

/// Port of C `sp_cond_destroy` (src/m32_thread.c:168).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cond_destroy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_cond_destroy")
}

/// Port of C `log_cond` (src/m32_thread.c:180).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn log_cond(cpu: *const Cpu, what: *const c_char) {
    todo!("port log_cond")
}

/// Port of C `sp_cond_wait` (src/m32_thread.c:194).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cond_wait(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_cond_wait")
}

/// Port of C `ts_in` (src/m32_thread.c:199).
fn ts_in(g: u32) -> libc::timespec {
    todo!("port ts_in")
}

/// Port of C `sp_cond_timedwait` (src/m32_thread.c:200).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cond_timedwait(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_cond_timedwait")
}

/// Port of C `sp_cond_timedwait_rel` (src/m32_thread.c:209).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cond_timedwait_rel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_cond_timedwait_rel")
}

/// Port of C `sp_cond_signal` (src/m32_thread.c:215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cond_signal(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_cond_signal")
}

/// Port of C `sp_cond_broadcast` (src/m32_thread.c:220).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cond_broadcast(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_cond_broadcast")
}

/// Port of C `sp_rwlock_init` (src/m32_thread.c:227).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlock_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlock_init")
}

/// Port of C `sp_rwlock_destroy` (src/m32_thread.c:234).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlock_destroy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlock_destroy")
}

/// Port of C `sp_rwlock_rdlock` (src/m32_thread.c:235).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlock_rdlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlock_rdlock")
}

/// Port of C `sp_rwlock_wrlock` (src/m32_thread.c:236).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlock_wrlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlock_wrlock")
}

/// Port of C `sp_rwlock_tryrdlock` (src/m32_thread.c:237).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlock_tryrdlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlock_tryrdlock")
}

/// Port of C `sp_rwlock_trywrlock` (src/m32_thread.c:238).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlock_trywrlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlock_trywrlock")
}

/// Port of C `sp_rwlock_unlock` (src/m32_thread.c:239).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlock_unlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlock_unlock")
}

/// Port of C `sp_rwlockattr_init` (src/m32_thread.c:243).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlockattr_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlockattr_init")
}

/// Port of C `sp_rwlockattr_setpshared` (src/m32_thread.c:253).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlockattr_setpshared(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlockattr_setpshared")
}

/// Port of C `sp_rwlockattr_getpshared` (src/m32_thread.c:262).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_rwlockattr_getpshared(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_rwlockattr_getpshared")
}

// TODO(port): initializer at src/m32_thread.c:274
/// C `static pthread_mutex_t g_queue_lock` (src/m32_thread.c:274).
static G_QUEUE_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `sp_OSAtomicEnqueue` (src/m32_thread.c:276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osatomic_enqueue(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_OSAtomicEnqueue")
}

/// Port of C `sp_OSAtomicDequeue` (src/m32_thread.c:286).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osatomic_dequeue(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_OSAtomicDequeue")
}

/// Port of C `sp_OSAtomicFifoEnqueue` (src/m32_thread.c:298).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osatomic_fifo_enqueue(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_OSAtomicFifoEnqueue")
}

/// Port of C `sp_OSAtomicFifoDequeue` (src/m32_thread.c:309).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_osatomic_fifo_dequeue(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_OSAtomicFifoDequeue")
}

// TODO(port): initializer at src/m32_thread.c:324
/// C `static pthread_mutex_t g_once_lock` (src/m32_thread.c:324).
static G_ONCE_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `sp_once` (src/m32_thread.c:325).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_once(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_once")
}

/// C `ATTR_STACKSIZE` (src/m32_thread.c:345).
const ATTR_STACKSIZE: u64 = 4u64;

/// C `ATTR_DETACH` (src/m32_thread.c:346).
const ATTR_DETACH: u64 = 8u64;

/// C `ATTR_STACKTOP` (src/m32_thread.c:347).
const ATTR_STACKTOP: u64 = 12u64;

/// C `ATTR_GUARD` (src/m32_thread.c:348).
const ATTR_GUARD: u64 = 16u64;

/// C `M32_STACK_MIN` (src/m32_thread.c:349).
const M32_STACK_MIN: u64 = 8192u64;

/// C `M32_OWN_STACK` (src/m32_thread.c:350).
const M32_OWN_STACK: u64 = 0x1f0000u64;

/// Port of C `sp_attr_init` (src/m32_thread.c:352).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_init")
}

/// Port of C `sp_attr_setstacksize` (src/m32_thread.c:363).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_setstacksize(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_setstacksize")
}

/// Port of C `sp_attr_getstacksize` (src/m32_thread.c:369).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_getstacksize(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_getstacksize")
}

/// Port of C `sp_attr_setdetachstate` (src/m32_thread.c:370).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_setdetachstate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_setdetachstate")
}

/// Port of C `sp_attr_getdetachstate` (src/m32_thread.c:371).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_getdetachstate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_getdetachstate")
}

/// Port of C `sp_attr_setstack` (src/m32_thread.c:373).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_setstack(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_setstack")
}

/// Port of C `sp_attr_getstack` (src/m32_thread.c:382).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_getstack(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_getstack")
}

/// Port of C `sp_attr_setstackaddr` (src/m32_thread.c:392).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_setstackaddr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_setstackaddr")
}

/// Port of C `sp_attr_getstackaddr` (src/m32_thread.c:400).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_getstackaddr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_getstackaddr")
}

/// Port of C `sp_attr_setguardsize` (src/m32_thread.c:401).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_setguardsize(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_setguardsize")
}

/// Port of C `sp_attr_getguardsize` (src/m32_thread.c:402).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_attr_getguardsize(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_attr_getguardsize")
}

/// Port of C `sp_setname` (src/m32_thread.c:405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_setname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_setname")
}

/// C `Start` (m32_thread.c:416).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub vm: *mut Vm,
    pub fn_: u32,
    pub arg: u32,
    pub stack: u32,
    pub own: u32,
    pub own_size: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Start, vm) == 0);
    assert!(core::mem::offset_of!(Start, fn_) == 8);
    assert!(core::mem::offset_of!(Start, arg) == 12);
    assert!(core::mem::offset_of!(Start, stack) == 16);
    assert!(core::mem::offset_of!(Start, own) == 20);
    assert!(core::mem::offset_of!(Start, own_size) == 24);
    assert!(core::mem::size_of::<Start>() == 32);
    assert!(core::mem::align_of::<Start>() == 8);
};

impl Default for Start {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `thread_main` (src/m32_thread.c:418).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn thread_main(p: *mut c_void) -> *mut c_void {
    todo!("port thread_main")
}

/// Port of C `create` (src/m32_thread.c:439).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn create(vm: *mut Vm, cpu: *mut Cpu, suspended: i32) -> i32 {
    todo!("port create")
}

/// Port of C `sp_pthread_create` (src/m32_thread.c:480).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_pthread_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_pthread_create")
}

/// Port of C `sp_pthread_create_suspended` (src/m32_thread.c:481).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_pthread_create_suspended(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_pthread_create_suspended")
}

/// Port of C `sp_setschedparam` (src/m32_thread.c:484).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_setschedparam(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_setschedparam")
}

/// Port of C `sp_pthread_join` (src/m32_thread.c:494).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_pthread_join(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_pthread_join")
}

/// Port of C `sp_pthread_self` (src/m32_thread.c:503).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_pthread_self(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_pthread_self")
}

/// Port of C `sp_pthread_exit` (src/m32_thread.c:504).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_pthread_exit(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_pthread_exit")
}

/// Port of C `sp_key_create` (src/m32_thread.c:513).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_key_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_key_create")
}

/// Port of C `sp_key_delete` (src/m32_thread.c:522).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_key_delete(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_key_delete")
}

/// Port of C `sp_getspecific` (src/m32_thread.c:523).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getspecific(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getspecific")
}

/// Port of C `m32_tsd_set` (src/m32_thread.c:527).
pub fn m32_tsd_set(key: u32, value: u32) {
    todo!("port m32_tsd_set")
}

/// Port of C `sp_setspecific` (src/m32_thread.c:533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_setspecific(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_setspecific")
}

/// Port of C `sp_sched_yield` (src/m32_thread.c:539).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sched_yield(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_sched_yield")
}

/// C `TlvImage` (m32_thread.c:560).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TlvImage {
    pub start: u32,
    pub size: u32,
    pub init_size: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(TlvImage, start) == 0);
    assert!(core::mem::offset_of!(TlvImage, size) == 4);
    assert!(core::mem::offset_of!(TlvImage, init_size) == 8);
    assert!(core::mem::size_of::<TlvImage>() == 12);
    assert!(core::mem::align_of::<TlvImage>() == 4);
};

impl Default for TlvImage {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static TlvImage[256] g_tlv` (src/m32_thread.c:561).
static G_TLV: crate::util::RacyCell<[TlvImage; 256]> =
    // SAFETY: all-zero bytes are a valid `[TlvImage; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ntlv` (src/m32_thread.c:562).
static G_NTLV: AtomicI32 = AtomicI32::new(0);

thread_local! {
    /// C `static __thread uint32_t[256] t_tlv` (src/m32_thread.c:563).
    static T_TLV: core::cell::RefCell<[u32; 256]> = const { core::cell::RefCell::new(unsafe { core::mem::zeroed() }) };
}

/// Port of C `m32_tlv_register` (src/m32_thread.c:565).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_tlv_register(img: *mut M32Image) {
    todo!("port m32_tlv_register")
}

/// Port of C `m32_tlv_trap` (src/m32_thread.c:595).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_tlv_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port m32_tlv_trap")
}

/// C `const M32SpecialEntry[65] m32_thread_specials`.
pub static M32_THREAD_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
