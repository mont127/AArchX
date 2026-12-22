//! m32's threads (include/ocerz/m32.h): pthread_create and friends, pthread objects, keys, and
//! thread-local variables.
//!
//! i386 pthread objects are smaller than arm64's (a mutex is 44 bytes, not 64), so the host object lives beside
//! them: the first time a guest object is used its signature word becomes M32_PTHREAD_MAGIC and the next 8 bytes hold
//! a pointer to a host object created from the guest's own initializer (PTHREAD_MUTEX_INITIALIZER, a recursive one,
//! pthread_mutex_init with its attributes).  Every later call finds the host object in O(1) and never takes a lock
//! of ours.  Attribute objects keep their settings in the guest structure itself.

use crate::cpu::{Cpu, RAX, RBP, RDX, RSP};
use crate::diag;
use crate::interp::{STEP_EXIT, STEP_OK};
use crate::m32::{
    M32_HANDLE_LO, M32_ID_SENTINEL, M32_ID_TLV, M32_TSD_KEYS, m32_arg, m32_h, m32_ok, m32_rd, m32_ret, m32_str,
    m32_trap_addr, m32_wr,
};
use crate::m32_image::{M32_MAX_IMAGES, M32Image};
use crate::types::diag_write;
use crate::util::getenv;
use crate::vm::Vm;
use crate::{cached, m32_handlers, m32_table};
use core::cell::Cell;
use core::ffi::{c_char, c_int, c_void};
use core::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// The guest object has a host twin at +4.
const M32_PTHREAD_MAGIC: u32 = 0x4d33_3221;
const MUTEX_SIG_ERRCHK: u32 = 0x32aa_aba1;
const MUTEX_SIG_RECUR: u32 = 0x32aa_aba2;
/// Our pthread_attr_t / mutexattr_t / condattr_t contents.
const ATTR_MAGIC: u32 = 0x4d33_4154;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The guest word at `g` as an atomic.
///
/// # Safety
///
/// `g` an aligned guest word.
unsafe fn word<'a>(g: u32) -> &'a AtomicU32 {
    // SAFETY: per the contract.
    unsafe { AtomicU32::from_ptr(m32_h(g).cast()) }
}

fn twin<T>(g: u32) -> *mut T {
    // SAFETY: the guest object holds the pointer after its magic.
    unsafe { m32_h(g + 4).cast::<*mut T>().read_unaligned() }
}

fn set_twin<T>(g: u32, h: *mut T) {
    // SAFETY: the guest object has room for both, and the magic is published last.
    unsafe {
        m32_h(g + 4).cast::<*mut T>().write_unaligned(h);
        word(g).store(M32_PTHREAD_MAGIC, Release);
    }
}

/// The host object standing behind a statically initialized or already known guest one, made by `make` on first use.
fn twin_of<T>(g: u32, make: impl FnOnce() -> *mut T) -> *mut T {
    static G_LOCK: Mutex<()> = Mutex::new(());
    // SAFETY: a pthread object is word-aligned.
    if unsafe { word(g).load(Acquire) } == M32_PTHREAD_MAGIC {
        return twin(g);
    }
    let _held = lock(&G_LOCK);
    if m32_rd(g) == M32_PTHREAD_MAGIC {
        return twin(g);
    }
    let made = make();
    set_twin(g, made);
    made
}

/// A zeroed host object for pthread to initialize, kept until the guest destroys it.
fn host_object<T>() -> *mut T {
    // SAFETY: the pthread types are plain bytes.
    Box::into_raw(Box::new(unsafe { core::mem::zeroed::<T>() }))
}

/// # Safety
///
/// `kind` a mutex type.
unsafe fn new_mutex(m: *mut libc::pthread_mutex_t, kind: c_int) -> c_int {
    // SAFETY: a local attribute and writable storage.
    unsafe {
        let mut a: libc::pthread_mutexattr_t = core::mem::zeroed();
        libc::pthread_mutexattr_init(&mut a);
        libc::pthread_mutexattr_settype(&mut a, kind);
        let r = libc::pthread_mutex_init(m, &a);
        libc::pthread_mutexattr_destroy(&mut a);
        r
    }
}

fn mutex_type_of_attr(attr: u32) -> c_int {
    if attr != 0 && m32_rd(attr) == ATTR_MAGIC {
        m32_rd(attr + 4) as c_int
    } else {
        libc::PTHREAD_MUTEX_DEFAULT
    }
}

fn mutex_of(g: u32) -> *mut libc::pthread_mutex_t {
    twin_of(g, || {
        let kind = match m32_rd(g) {
            MUTEX_SIG_RECUR => libc::PTHREAD_MUTEX_RECURSIVE,
            MUTEX_SIG_ERRCHK => libc::PTHREAD_MUTEX_ERRORCHECK,
            _ => libc::PTHREAD_MUTEX_DEFAULT,
        };
        let m = host_object();
        // SAFETY: fresh storage.
        unsafe { new_mutex(m, kind) };
        m
    })
}

fn cond_of(g: u32) -> *mut libc::pthread_cond_t {
    twin_of(g, || {
        let c = host_object();
        // SAFETY: fresh storage.
        unsafe { libc::pthread_cond_init(c, core::ptr::null()) };
        c
    })
}

fn rwlock_of(g: u32) -> *mut libc::pthread_rwlock_t {
    twin_of(g, || {
        let l = host_object();
        // SAFETY: fresh storage.
        unsafe { libc::pthread_rwlock_init(l, core::ptr::null()) };
        l
    })
}

/// The guest's chain of frame pointers.
///
/// # Safety
///
/// `cpu` at a call.
unsafe fn guest_frames(cpu: *const Cpu, n: i32) -> String {
    let mut line = String::new();
    // SAFETY: per the contract.
    let mut bp = unsafe { (*cpu).gpr[RBP as usize] } as u32;
    for _ in 0..n {
        if bp == 0 || u64::from(bp) >= M32_HANDLE_LO || bp & 3 != 0 {
            break;
        }
        line += &format!(" {:#x}", m32_rd(bp + 4));
        bp = m32_rd(bp);
    }
    line
}

fn m32log(part: &str) -> bool {
    getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(part.len()).any(|w| w == part.as_bytes()))
}

fn mach_port(t: libc::pthread_t) -> u32 {
    // SAFETY: a thread handle.
    unsafe { libc::pthread_mach_thread_np(t) }
}

fn this_port() -> u32 {
    // SAFETY: the calling thread.
    mach_port(unsafe { libc::pthread_self() })
}

/// OCERZ_M32LOG=cond: each wait and signal, by thread, with the guest's callers.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn log_cond(cpu: *const Cpu, what: &str) {
    if !cached!(bool, m32log("cond")) {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        diag!(
            "ocerz: m32: {what} [t{}] {:#x} from {:#x}{}\n",
            this_port(),
            m32_arg(cpu, 0),
            m32_rd((*cpu).gpr[RSP as usize] as u32),
            guest_frames(cpu, 6)
        );
    }
}

fn ts_in(g: u32) -> libc::timespec {
    libc::timespec {
        tv_sec: i64::from(m32_rd(g) as i32),
        tv_nsec: i64::from(m32_rd(g + 4) as i32),
    }
}

unsafe extern "C" {
    fn pthread_cond_timedwait_relative_np(
        cond: *mut libc::pthread_cond_t,
        mutex: *mut libc::pthread_mutex_t,
        rel: *const libc::timespec,
    ) -> c_int;
    fn pthread_create_suspended_np(
        thread: *mut libc::pthread_t,
        attr: *const libc::pthread_attr_t,
        start: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> c_int;
}

/// # Safety
///
/// As [`m32_ret`].
unsafe fn reti(cpu: *mut Cpu, r: c_int) -> i32 {
    // SAFETY: per the contract.
    unsafe { m32_ok(cpu, r as u32) }
}

/// Destroys and frees a host twin, forgetting it.
///
/// # Safety
///
/// `destroy` the destructor of the twin's type.
unsafe fn drop_twin<T>(g: u32, destroy: unsafe extern "C" fn(*mut T) -> c_int) {
    if m32_rd(g) == M32_PTHREAD_MAGIC {
        let t = twin::<T>(g);
        // SAFETY: the twin this module boxed.
        unsafe {
            destroy(t);
            drop(Box::from_raw(t));
        }
        m32_wr(g, 0);
    }
}

// ---- thread attributes: magic, stack size, detach state, stack top, guard size ----
// A thread's stack is the guest's when it names one: Wine runs each Windows thread on the stack it allocated for it
// (pthread_attr_setstack), whose bounds its TEB records and its exception dispatch checks frames against.  A stack
// address is the top of the stack, as Darwin keeps it (pthread_attr_setstackaddr takes the top; setstack the base and
// a size), and the checks are Darwin's, with the 4 KB pages i386 programs are told.  A thread that names no stack and
// asks for more than the attached cpu's own (about 2 MB) gets a guest mapping that large.
const ATTR_STACKSIZE: u32 = 4;
const ATTR_DETACH: u32 = 8;
/// 0: none named.
const ATTR_STACKTOP: u32 = 12;
const ATTR_GUARD: u32 = 16;
/// i386's PTHREAD_STACK_MIN.
const M32_STACK_MIN: u32 = 8192;
/// What an attached cpu's own guest stack holds (vm.rs, thread_attach).
const M32_OWN_STACK: u32 = 0x1f_0000;

/// Writes argument `from`'s attribute word at `offset` through argument 1.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn attr_get(cpu: *mut Cpu, offset: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        m32_wr(m32_arg(cpu, 1), m32_rd(m32_arg(cpu, 0) + offset));
        m32_ok(cpu, 0)
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn attr_set(cpu: *mut Cpu, offset: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        m32_wr(m32_arg(cpu, 0) + offset, m32_arg(cpu, 1));
        m32_ok(cpu, 0)
    }
}

// ---- threads ----

/// What a new thread starts with.
struct Start {
    vm: *mut Vm,
    fn_: u32,
    arg: u32,
    /// The top of the guest stack the thread starts on (0: the attached cpu's own).
    stack: u32,
    /// A mapping m32 made for it, given back when the thread function returns (ponytail: not when the thread ends in
    /// pthread_exit).
    own: u32,
    own_size: u32,
}

extern "C" fn thread_main(p: *mut c_void) -> *mut c_void {
    // SAFETY: the box `create` made for this thread.
    unsafe {
        let s = Box::from_raw(p.cast::<Start>());
        let cpu = crate::m32_callback::m32_thread_attach(s.vm);
        if cpu.is_null() {
            return core::ptr::null_mut();
        }
        if s.stack != 0 {
            (*cpu).gpr[RSP as usize] = s.stack.into();
        }
        // A game's threads are interactive work.  At the default QoS macOS sometimes parks Batman's render thread on
        // the efficiency cores for good (7x slower frames, glstat cpus=0-3); the game's own pthread_setschedparam is
        // not applied (sp_setschedparam), since a fixed priority would take the thread out of QoS again.
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
        let (edx, st0) = (core::ptr::null_mut(), core::ptr::null_mut());
        let r = crate::m32_callback::m32_call(s.vm, s.fn_, &s.arg, 1, edx, st0);
        if s.own != 0 {
            crate::mem::unmap(s.own.into(), s.own_size.into());
        }
        r as usize as *mut c_void
    }
}

/// pthread_create, and pthread_create_suspended_np: Bink's decoders start suspended and run on thread_resume(port),
/// which reaches the host thread directly (pthread_mach_thread_np of our handle is the host thread's port).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn create(vm: *mut Vm, cpu: *mut Cpu, suspended: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (out, attr) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let mut s = Box::new(Start {
            vm,
            fn_: m32_arg(cpu, 2),
            arg: m32_arg(cpu, 3),
            stack: 0,
            own: 0,
            own_size: 0,
        });
        let mut a: libc::pthread_attr_t = core::mem::zeroed();
        libc::pthread_attr_init(&mut a);
        if attr != 0 && m32_rd(attr) == ATTR_MAGIC {
            if m32_rd(attr + ATTR_DETACH) == libc::PTHREAD_CREATE_DETACHED as u32 {
                libc::pthread_attr_setdetachstate(&mut a, libc::PTHREAD_CREATE_DETACHED);
            }
            let size = m32_rd(attr + ATTR_STACKSIZE);
            s.stack = m32_rd(attr + ATTR_STACKTOP);
            if s.stack == 0 && size > M32_OWN_STACK {
                let len = size.wrapping_add(0x3fff) & !0x3fff; // whole host pages, so the unmap takes it all
                let rw = libc::PROT_READ | libc::PROT_WRITE;
                let g = crate::m32_libsystem::m32_mmap(0, len, rw, libc::MAP_ANON | libc::MAP_PRIVATE, -1, 0);
                if g == 0xffff_ffff {
                    libc::pthread_attr_destroy(&mut a);
                    return reti(cpu, libc::EAGAIN);
                }
                s.own = g;
                s.own_size = len;
                s.stack = g.wrapping_add(len);
            }
        }
        // the host side: the guest stack is the attached cpu's own
        libc::pthread_attr_setstacksize(&mut a, 1 << 20);
        let mut t: libc::pthread_t = 0;
        let (own, own_size) = (s.own, s.own_size);
        let p = Box::into_raw(s).cast::<c_void>();
        let r = if suspended {
            pthread_create_suspended_np(&mut t, &a, thread_main, p)
        } else {
            libc::pthread_create(&mut t, &a, thread_main, p)
        };
        libc::pthread_attr_destroy(&mut a);
        if r != 0 {
            if own != 0 {
                crate::mem::unmap(own.into(), own_size.into());
            }
            drop(Box::from_raw(p.cast::<Start>()));
        } else if out != 0 {
            m32_wr(out, crate::m32_handle::m32_handle(t as *mut c_void));
        }
        reti(cpu, r)
    }
}

// ---- thread-specific data ----

/// Port of C `m32_tsd_set` (src/m32_thread.c:537): i386 Darwin's gs points at the thread's specific data, and code reads
/// a key's value straight from gs:[key * 4] (V8, in Left 4 Dead 2's Chromium, checks that it can): what
/// pthread_setspecific stores is mirrored there.  A thread's gs is its AArchX thread block's, the main thread's a block
/// of its own (m32_run).
pub fn m32_tsd_set(key: u32, value: u32) {
    let c = crate::vm::vm_current_cpu();
    // SAFETY: the calling thread's cpu.
    unsafe {
        if !c.is_null() && (*c).gs_base != 0 && u64::from(key) < M32_TSD_KEYS {
            m32_wr((*c).gs_base as u32 + 4 * key, value);
        }
    }
}

// ---- thread-local variables ----
// i386 descriptors in __thread_vars are {thunk, key, offset}.  The loader points every thunk at the M32_ID_TLV trap and
// puts the image's TLV index in key; the trap takes the descriptor in EAX and answers the address in EAX, changing no
// other register (the i386 TLV contract).

const S_THREAD_LOCAL_REGULAR: u32 = 0x11;
const S_THREAD_LOCAL_ZEROFILL: u32 = 0x12;

#[derive(Clone, Copy)]
struct TlvImage {
    start: u32,
    size: u32,
    init_size: u32,
}

static G_TLV: Mutex<Vec<TlvImage>> = Mutex::new(Vec::new());
thread_local! {
    static T_TLV: [Cell<u32>; M32_MAX_IMAGES as usize] = const { [const { Cell::new(0) }; M32_MAX_IMAGES as usize] };
}

/// Port of C `m32_tlv_register` (src/m32_thread.c:581).
///
/// # Safety
///
/// `img` a loaded image.
pub unsafe fn m32_tlv_register(img: *mut M32Image) {
    // SAFETY: per the contract.
    unsafe {
        let vars = crate::m32_dyld::m32_section(img, c"__DATA".as_ptr(), c"__thread_vars".as_ptr());
        if vars.is_null() {
            return;
        }
        let (img, vars) = (&*img, &*vars);
        let (mut lo, mut hi, mut init_hi) = (u32::MAX, 0, 0);
        for s in &img.sect[..img.nsect as usize] {
            let kind = s.flags & 0xff;
            if kind != S_THREAD_LOCAL_REGULAR && kind != S_THREAD_LOCAL_ZEROFILL {
                continue;
            }
            let a = s.addr.wrapping_add(img.slide as u32);
            lo = lo.min(a);
            hi = hi.max(a + s.size);
            if kind == S_THREAD_LOCAL_REGULAR {
                init_hi = init_hi.max(a + s.size);
            }
        }
        let idx = {
            let mut tlv = lock(&G_TLV);
            if tlv.len() >= M32_MAX_IMAGES as usize {
                return;
            }
            tlv.push(TlvImage {
                start: if lo < hi { lo } else { 0 },
                size: if lo < hi { hi - lo } else { 0 },
                init_size: if init_hi > lo { init_hi - lo } else { 0 },
            });
            tlv.len() as u32 - 1
        };
        let at = vars.addr.wrapping_add(img.slide as u32);
        for off in (0..vars.size / 12).map(|k| k * 12) {
            m32_wr(at + off, m32_trap_addr(M32_ID_TLV));
            m32_wr(at + off + 4, idx);
        }
    }
}

/// Port of C `m32_tlv_trap` (src/m32_thread.c:611).
///
/// # Safety
///
/// `vm`, `cpu` at the trap.
pub unsafe fn m32_tlv_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let desc = (*cpu).gpr[RAX as usize] as u32;
        let (idx, off) = (m32_rd(desc + 4), m32_rd(desc + 8));
        let Some(t) = lock(&G_TLV).get(idx as usize).copied() else {
            diag!("ocerz: m32: bad thread-local descriptor {desc:#x}\n");
            crate::vm::vm_request_exit(vm, 134);
            return STEP_EXIT as i32;
        };
        let block = T_TLV.with(|blocks| {
            let slot = &blocks[idx as usize];
            if slot.get() == 0 {
                let block = crate::m32_mem::m32_malloc(t.size.max(4));
                core::ptr::write_bytes(m32_h(block).cast::<u8>(), 0, t.size as usize);
                if t.init_size != 0 {
                    core::ptr::copy_nonoverlapping(
                        m32_h(t.start).cast::<u8>(),
                        m32_h(block).cast(),
                        t.init_size as usize,
                    );
                }
                slot.set(block);
            }
            slot.get()
        });
        m32_ret(cpu, block.wrapping_add(off), (*cpu).gpr[RDX as usize] as u32, 0);
    }
    STEP_OK as i32
}

// OSAtomicEnqueue/Dequeue (a LIFO: head, generation) and OSAtomicFifoEnqueue/Dequeue (head, tail, spare) link the
// guest's own elements through a 4-byte pointer at offset in each.  Crossed, the host copied the head in and out, which
// is not atomic, and wrote 8-byte host addresses into the elements.  They run on the guest's words, under one lock.
static G_QUEUE_LOCK: Mutex<()> = Mutex::new(());

/// A recursive lock, for once routines that run others.
fn once_lock() -> *mut libc::pthread_mutex_t {
    static LOCK: LazyLock<usize> = LazyLock::new(|| {
        let m = host_object();
        // SAFETY: fresh storage.
        unsafe { new_mutex(m, libc::PTHREAD_MUTEX_RECURSIVE) };
        m as usize
    });
    *LOCK as *mut libc::pthread_mutex_t
}

m32_handlers! {
    // ---- mutexes ----
    fn sp_mutex_init(_vm, cpu) {
        let g = m32_arg(cpu, 0);
        let m = host_object();
        let r = new_mutex(m, mutex_type_of_attr(m32_arg(cpu, 1)));
        set_twin(g, m);
        reti(cpu, r)
    }
    fn sp_mutex_destroy(_vm, cpu) {
        drop_twin(m32_arg(cpu, 0), libc::pthread_mutex_destroy);
        reti(cpu, 0)
    }
    fn sp_mutex_lock(_vm, cpu) {
        let r = libc::pthread_mutex_lock(mutex_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    fn sp_mutex_trylock(_vm, cpu) {
        let r = libc::pthread_mutex_trylock(mutex_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    fn sp_mutex_unlock(_vm, cpu) {
        let r = libc::pthread_mutex_unlock(mutex_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    fn sp_mutexattr_init(_vm, cpu) {
        let g = m32_arg(cpu, 0);
        m32_wr(g, ATTR_MAGIC);
        m32_wr(g + 4, libc::PTHREAD_MUTEX_DEFAULT as u32);
        reti(cpu, 0)
    }
    fn sp_mutexattr_settype(_vm, cpu) {
        attr_set(cpu, 4)
    }
    fn sp_mutexattr_gettype(_vm, cpu) {
        attr_get(cpu, 4)
    }
    fn sp_ok(_vm, cpu) {
        reti(cpu, 0)
    }

    // ---- condition variables ----
    fn sp_cond_init(_vm, cpu) {
        let c = host_object();
        let r = libc::pthread_cond_init(c, core::ptr::null());
        set_twin(m32_arg(cpu, 0), c);
        reti(cpu, r)
    }
    fn sp_cond_destroy(_vm, cpu) {
        drop_twin(m32_arg(cpu, 0), libc::pthread_cond_destroy);
        reti(cpu, 0)
    }
    fn sp_cond_wait(_vm, cpu) {
        log_cond(cpu, "cond_wait");
        let r = libc::pthread_cond_wait(cond_of(m32_arg(cpu, 0)), mutex_of(m32_arg(cpu, 1)));
        reti(cpu, r)
    }
    fn sp_cond_timedwait(_vm, cpu) {
        log_cond(cpu, "cond_timedwait");
        let t = ts_in(m32_arg(cpu, 2));
        let r = libc::pthread_cond_timedwait(cond_of(m32_arg(cpu, 0)), mutex_of(m32_arg(cpu, 1)), &t);
        if r == libc::ETIMEDOUT {
            log_cond(cpu, "cond_timeout");
        }
        reti(cpu, r)
    }
    fn sp_cond_timedwait_rel(_vm, cpu) {
        log_cond(cpu, "cond_timedwait_rel");
        let t = ts_in(m32_arg(cpu, 2));
        let r = pthread_cond_timedwait_relative_np(cond_of(m32_arg(cpu, 0)), mutex_of(m32_arg(cpu, 1)), &t);
        reti(cpu, r)
    }
    fn sp_cond_signal(_vm, cpu) {
        log_cond(cpu, "cond_signal");
        let r = libc::pthread_cond_signal(cond_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    fn sp_cond_broadcast(_vm, cpu) {
        log_cond(cpu, "cond_broadcast");
        let r = libc::pthread_cond_broadcast(cond_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }

    // ---- read-write locks ----
    fn sp_rwlock_init(_vm, cpu) {
        let l = host_object();
        let r = libc::pthread_rwlock_init(l, core::ptr::null());
        set_twin(m32_arg(cpu, 0), l);
        reti(cpu, r)
    }
    // ponytail: the twin is kept
    fn sp_rwlock_destroy(_vm, cpu) {
        reti(cpu, 0)
    }
    fn sp_rwlock_rdlock(_vm, cpu) {
        let r = libc::pthread_rwlock_rdlock(rwlock_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    fn sp_rwlock_wrlock(_vm, cpu) {
        let r = libc::pthread_rwlock_wrlock(rwlock_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    fn sp_rwlock_tryrdlock(_vm, cpu) {
        let r = libc::pthread_rwlock_tryrdlock(rwlock_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    fn sp_rwlock_trywrlock(_vm, cpu) {
        let r = libc::pthread_rwlock_trywrlock(rwlock_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    fn sp_rwlock_unlock(_vm, cpu) {
        let r = libc::pthread_rwlock_unlock(rwlock_of(m32_arg(cpu, 0)));
        reti(cpu, r)
    }
    // pthread_rwlockattr_t is 16 bytes on i386 and 24 on arm64, and rwlock_init above makes its lock without one: the
    // attribute lives in the guest's bytes, its process-shared setting in word 1 (2, PTHREAD_PROCESS_PRIVATE, unset).
    fn sp_rwlockattr_init(_vm, cpu) {
        let a = m32_arg(cpu, 0);
        if a != 0 {
            core::ptr::write_bytes(m32_h(a).cast::<u8>(), 0, 16);
            m32_wr(a, 0x5257_4c41); // 'RWLA', i386's signature
            m32_wr(a + 4, 2);
        }
        reti(cpu, 0)
    }
    fn sp_rwlockattr_setpshared(_vm, cpu) {
        let (a, v) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if v != 1 && v != 2 {
            return reti(cpu, libc::EINVAL);
        }
        if a != 0 {
            m32_wr(a + 4, v);
        }
        reti(cpu, 0)
    }
    fn sp_rwlockattr_getpshared(_vm, cpu) {
        let (a, out) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if out != 0 {
            m32_wr(out, if a != 0 && m32_rd(a + 4) == 1 { 1 } else { 2 });
        }
        reti(cpu, 0)
    }

    // ---- the atomic queues ----
    // (OSQueueHead *, void *new, size_t offset)
    fn sp_atomic_enqueue(_vm, cpu) {
        let (q, item, off) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        let _held = lock(&G_QUEUE_LOCK);
        m32_wr(item + off, m32_rd(q));
        m32_wr(q, item);
        m32_wr(q + 4, m32_rd(q + 4).wrapping_add(1));
        reti(cpu, 0)
    }
    // (OSQueueHead *, size_t offset)
    fn sp_atomic_dequeue(_vm, cpu) {
        let (q, off) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let _held = lock(&G_QUEUE_LOCK);
        let item = m32_rd(q);
        if item != 0 {
            m32_wr(q, m32_rd(item + off));
            m32_wr(q + 4, m32_rd(q + 4).wrapping_add(1));
        }
        m32_ok(cpu, item)
    }
    // (OSFifoQueueHead *, void *new, offset)
    fn sp_fifo_enqueue(_vm, cpu) {
        let (q, item, off) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        let _held = lock(&G_QUEUE_LOCK);
        m32_wr(item + off, 0);
        let tail = m32_rd(q + 4);
        m32_wr(if tail != 0 { tail + off } else { q }, item);
        m32_wr(q + 4, item);
        reti(cpu, 0)
    }
    // (OSFifoQueueHead *, size_t offset)
    fn sp_fifo_dequeue(_vm, cpu) {
        let (q, off) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let _held = lock(&G_QUEUE_LOCK);
        let item = m32_rd(q);
        if item != 0 {
            m32_wr(q, m32_rd(item + off));
            if m32_rd(q) == 0 {
                m32_wr(q + 4, 0);
            }
        }
        m32_ok(cpu, item)
    }

    // ---- once: word 1 of the 8-byte pthread_once_t is 1 when done ----
    fn sp_once(vm, cpu) {
        let (g, f) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if word(g + 4).load(Acquire) == 1 {
            return reti(cpu, 0);
        }
        libc::pthread_mutex_lock(once_lock());
        if m32_rd(g + 4) != 1 {
            let (edx, st0) = (core::ptr::null_mut(), core::ptr::null_mut());
            crate::m32_callback::m32_call(vm, f, core::ptr::null(), 0, edx, st0);
            word(g + 4).store(1, Release);
        }
        libc::pthread_mutex_unlock(once_lock());
        reti(cpu, 0)
    }

    // ---- attributes ----
    fn sp_attr_init(_vm, cpu) {
        let g = m32_arg(cpu, 0);
        core::ptr::write_bytes(m32_h(g).cast::<u8>(), 0, 40);
        m32_wr(g, ATTR_MAGIC);
        m32_wr(g + ATTR_STACKSIZE, 512 << 10);
        m32_wr(g + ATTR_DETACH, libc::PTHREAD_CREATE_JOINABLE as u32);
        m32_wr(g + ATTR_GUARD, 4096);
        reti(cpu, 0)
    }
    // any size, rounded up to whole pages, as m32 always took it (a game that once got 0 does not get EINVAL now)
    fn sp_attr_setstacksize(_vm, cpu) {
        let size = m32_arg(cpu, 1);
        let size = if size > 0xffff_f000 { 0xffff_f000 } else { (size + 0xfff) & !0xfff };
        m32_wr(m32_arg(cpu, 0) + ATTR_STACKSIZE, size);
        reti(cpu, 0)
    }
    fn sp_attr_getstacksize(_vm, cpu) {
        attr_get(cpu, ATTR_STACKSIZE)
    }
    fn sp_attr_setdetachstate(_vm, cpu) {
        attr_set(cpu, ATTR_DETACH)
    }
    fn sp_attr_getdetachstate(_vm, cpu) {
        attr_get(cpu, ATTR_DETACH)
    }
    // (attr, base, size): the stack is [base, base + size)
    fn sp_attr_setstack(_vm, cpu) {
        let (attr, base, size) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        let past = u64::from(base) + u64::from(size) > 0x1_0000_0000;
        if base & 0xfff != 0 || size & 0xfff != 0 || size < M32_STACK_MIN || past {
            return reti(cpu, libc::EINVAL);
        }
        m32_wr(attr + ATTR_STACKTOP, base.wrapping_add(size));
        m32_wr(attr + ATTR_STACKSIZE, size);
        reti(cpu, 0)
    }
    fn sp_attr_getstack(_vm, cpu) {
        let attr = m32_arg(cpu, 0);
        let (top, size) = (m32_rd(attr + ATTR_STACKTOP), m32_rd(attr + ATTR_STACKSIZE));
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), if top != 0 { top.wrapping_sub(size) } else { 0 });
        }
        if m32_arg(cpu, 2) != 0 {
            m32_wr(m32_arg(cpu, 2), size);
        }
        reti(cpu, 0)
    }
    // (attr, top)
    fn sp_attr_setstackaddr(_vm, cpu) {
        let top = m32_arg(cpu, 1);
        if top & 0xfff != 0 {
            return reti(cpu, libc::EINVAL);
        }
        m32_wr(m32_arg(cpu, 0) + ATTR_STACKTOP, top);
        reti(cpu, 0)
    }
    fn sp_attr_getstackaddr(_vm, cpu) {
        attr_get(cpu, ATTR_STACKTOP)
    }
    fn sp_attr_setguardsize(_vm, cpu) {
        attr_set(cpu, ATTR_GUARD)
    }
    fn sp_attr_getguardsize(_vm, cpu) {
        attr_get(cpu, ATTR_GUARD)
    }

    // pthread_setname_np(name): the host thread gets it too (sample, the crash reports)
    fn sp_setname(_vm, cpu) {
        let name = m32_str(m32_arg(cpu, 0));
        let mut buf = [0 as c_char; 64];
        for (d, &s) in buf.iter_mut().zip(&name[..name.len().min(63)]) {
            *d = s as c_char;
        }
        let r = libc::pthread_setname_np(buf.as_ptr());
        reti(cpu, r)
    }

    // ---- threads ----
    fn sp_pthread_create(vm, cpu) {
        create(vm, cpu, false)
    }
    fn sp_pthread_create_suspended(vm, cpu) {
        create(vm, cpu, true)
    }
    // pthread_setschedparam(thread, policy, param): not applied, the thread keeps the QoS thread_main gave it (Batman
    // asks SCHED_OTHER 31-33); OCERZ_M32LOG=sched prints what the game asks
    fn sp_setschedparam(_vm, cpu) {
        let t = crate::m32_handle::m32_host(m32_arg(cpu, 0)) as libc::pthread_t;
        let policy = m32_arg(cpu, 1) as c_int;
        let priority = m32_rd(m32_arg(cpu, 2)) as c_int;
        if m32log("sched") {
            diag!(
                "ocerz: m32: pthread_setschedparam [t{}] policy={policy} priority={priority} from {:#x}\n",
                mach_port(t),
                m32_rd((*cpu).gpr[RSP as usize] as u32)
            );
        }
        reti(cpu, 0)
    }
    fn sp_pthread_join(_vm, cpu) {
        let mut v = core::ptr::null_mut();
        let r = libc::pthread_join(crate::m32_handle::m32_host(m32_arg(cpu, 0)) as libc::pthread_t, &mut v);
        let out = m32_arg(cpu, 1);
        if r == 0 && out != 0 {
            m32_wr(out, v as usize as u32);
        }
        reti(cpu, r)
    }
    fn sp_pthread_self(_vm, cpu) {
        m32_ok(cpu, crate::m32_handle::m32_handle(libc::pthread_self() as *mut c_void))
    }
    fn sp_pthread_exit(_vm, cpu) {
        // end the guest function this thread was started with: its m32_call returns the value
        (*cpu).gpr[RAX as usize] = m32_arg(cpu, 0).into();
        (*cpu).rip = m32_trap_addr(M32_ID_SENTINEL).into();
        STEP_OK as i32
    }

    // ---- keys: values are guest words kept as host pointers ----
    fn sp_key_create(_vm, cpu) {
        let mut k = 0;
        let dtor = m32_arg(cpu, 1);
        let hd = if dtor != 0 {
            crate::m32_callback::m32_callback(dtor, c"v(u)".as_ptr(), c"v(L)".as_ptr())
        } else {
            core::ptr::null_mut()
        };
        let hd = core::mem::transmute::<*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>>(hd);
        let r = libc::pthread_key_create(&mut k, hd);
        m32_wr(m32_arg(cpu, 0), k as u32);
        reti(cpu, r)
    }
    fn sp_key_delete(_vm, cpu) {
        let r = libc::pthread_key_delete(m32_arg(cpu, 0).into());
        reti(cpu, r)
    }
    fn sp_getspecific(_vm, cpu) {
        let v = libc::pthread_getspecific(m32_arg(cpu, 0).into());
        m32_ok(cpu, v as usize as u32)
    }
    fn sp_setspecific(_vm, cpu) {
        let (k, v) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        m32_tsd_set(k, v);
        let r = libc::pthread_setspecific(k.into(), v as usize as *const c_void);
        reti(cpu, r)
    }

    fn sp_sched_yield(_vm, cpu) {
        static N: AtomicU32 = AtomicU32::new(0);
        // OCERZ_M32LOG=yield: who spins
        if cached!(bool, m32log("yield")) && (N.fetch_add(1, Relaxed) + 1) & 4095 == 0 {
            diag!(
                "ocerz: m32: sched_yield [t{}] from {:#x}{}\n",
                this_port(),
                m32_rd((*cpu).gpr[RSP as usize] as u32),
                guest_frames(cpu, 12)
            );
        }
        let r = libc::sched_yield();
        reti(cpu, r)
    }
}

/// The pthread and queue API.
pub static M32_THREAD_SPECIALS: &[crate::m32::M32SpecialEntry] = m32_table! {
    c"_pthread_mutex_init" => sp_mutex_init,
    c"_pthread_mutex_destroy" => sp_mutex_destroy,
    c"_pthread_mutex_lock" => sp_mutex_lock,
    c"_pthread_mutex_trylock" => sp_mutex_trylock,
    c"_pthread_mutex_unlock" => sp_mutex_unlock,
    c"_pthread_mutexattr_init" => sp_mutexattr_init,
    c"_pthread_mutexattr_destroy" => sp_ok,
    c"_pthread_mutexattr_settype" => sp_mutexattr_settype,
    c"_pthread_mutexattr_gettype" => sp_mutexattr_gettype,
    c"_pthread_mutexattr_setpshared" => sp_ok,
    c"_pthread_mutexattr_setprotocol" => sp_ok,
    c"_pthread_cond_init" => sp_cond_init,
    c"_pthread_cond_destroy" => sp_cond_destroy,
    c"_pthread_cond_wait" => sp_cond_wait,
    c"_pthread_cond_timedwait" => sp_cond_timedwait,
    c"_pthread_cond_timedwait_relative_np" => sp_cond_timedwait_rel,
    c"_pthread_cond_signal" => sp_cond_signal,
    c"_pthread_cond_broadcast" => sp_cond_broadcast,
    c"_pthread_condattr_init" => sp_ok,
    c"_pthread_condattr_destroy" => sp_ok,
    c"_pthread_rwlock_init" => sp_rwlock_init,
    c"_pthread_rwlock_destroy" => sp_rwlock_destroy,
    c"_pthread_rwlock_rdlock" => sp_rwlock_rdlock,
    c"_pthread_rwlock_wrlock" => sp_rwlock_wrlock,
    c"_pthread_rwlock_tryrdlock" => sp_rwlock_tryrdlock,
    c"_pthread_rwlock_trywrlock" => sp_rwlock_trywrlock,
    c"_pthread_rwlock_unlock" => sp_rwlock_unlock,
    c"_pthread_rwlockattr_init" => sp_rwlockattr_init,
    c"_pthread_rwlockattr_destroy" => sp_ok,
    c"_pthread_rwlockattr_setpshared" => sp_rwlockattr_setpshared,
    c"_pthread_rwlockattr_getpshared" => sp_rwlockattr_getpshared,
    c"_OSAtomicEnqueue" => sp_atomic_enqueue,
    c"_OSAtomicDequeue" => sp_atomic_dequeue,
    c"_OSAtomicFifoEnqueue" => sp_fifo_enqueue,
    c"_OSAtomicFifoDequeue" => sp_fifo_dequeue,
    c"_pthread_once" => sp_once,
    c"_pthread_attr_init" => sp_attr_init,
    c"_pthread_attr_destroy" => sp_ok,
    c"_pthread_attr_setstacksize" => sp_attr_setstacksize,
    c"_pthread_attr_getstacksize" => sp_attr_getstacksize,
    c"_pthread_attr_setdetachstate" => sp_attr_setdetachstate,
    c"_pthread_attr_getdetachstate" => sp_attr_getdetachstate,
    c"_pthread_attr_setschedparam" => sp_ok,
    c"_pthread_attr_setschedpolicy" => sp_ok,
    c"_pthread_attr_setinheritsched" => sp_ok,
    c"_pthread_attr_setscope" => sp_ok,
    c"_pthread_attr_setstack" => sp_attr_setstack,
    c"_pthread_attr_getstack" => sp_attr_getstack,
    c"_pthread_attr_setstackaddr" => sp_attr_setstackaddr,
    c"_pthread_attr_getstackaddr" => sp_attr_getstackaddr,
    c"_pthread_attr_setguardsize" => sp_attr_setguardsize,
    c"_pthread_attr_getguardsize" => sp_attr_getguardsize,
    c"_pthread_create" => sp_pthread_create,
    c"_pthread_create_suspended_np" => sp_pthread_create_suspended,
    c"_pthread_join" => sp_pthread_join,
    c"_pthread_setschedparam" => sp_setschedparam,
    c"_pthread_setname_np" => sp_setname,
    c"_pthread_self" => sp_pthread_self,
    c"_pthread_exit" => sp_pthread_exit,
    c"_pthread_key_create" => sp_key_create,
    c"_pthread_key_delete" => sp_key_delete,
    c"_pthread_getspecific" => sp_getspecific,
    c"_pthread_setspecific" => sp_setspecific,
    c"_sched_yield" => sp_sched_yield,
};
