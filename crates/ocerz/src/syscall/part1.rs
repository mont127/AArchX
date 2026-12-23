//! Lines 1-4734 of the C file `src/syscall.c`, part 1 of 2 of [`super`].
//!
//! Items here are visible to the other parts through `super::*`.
//!
//! Nearly every function here is an `unsafe fn` over guest cpu and emulator pointers; as in the C, their bodies are
//! one unsafe region whose contract is the function's own `# Safety` section.
#![allow(unsafe_op_in_unsafe_fn)]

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

use core::sync::atomic::Ordering;

use crate::cpu::Cpu;
use crate::cpu::CpuSysring;
use crate::vm::Vm;

/// C `ENV_SET(name)`: whether the variable is set, looked up once per call site.
macro_rules! env_set {
    ($name:expr) => {{
        static SET: AtomicI32 = AtomicI32::new(-1);
        let mut s = SET.load(Ordering::Relaxed);
        if s < 0 {
            s = crate::util::getenv($name).is_some() as i32;
            SET.store(s, Ordering::Relaxed);
        }
        s != 0
    }};
}

/// C `getenv(name) != NULL`.
pub(super) fn getenv_set(name: &core::ffi::CStr) -> bool {
    crate::util::getenv(name).is_some()
}

/// `%#llx` / `%#x`: hexadecimal with a `0x` prefix, and a bare `0` for zero as C prints it.
struct Hx(u64);

impl core::fmt::Display for Hx {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.0 == 0 {
            f.write_str("0")
        } else {
            write!(f, "{:#x}", self.0)
        }
    }
}

/// `%s` of a possibly NULL C string (C's printf prints `(null)` for NULL on this platform).
///
/// # Safety
///
/// `p` is NULL or a NUL-terminated string.
pub(super) unsafe fn cs(p: *const c_char) -> std::borrow::Cow<'static, str> {
    if p.is_null() {
        return std::borrow::Cow::Borrowed("(null)");
    }
    // SAFETY: by the contract, `p` is NUL-terminated.
    std::borrow::Cow::Owned(unsafe { core::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

/// The calling thread's `errno`.
pub(super) fn errno() -> i32 {
    // SAFETY: `__error` returns the thread's errno slot.
    unsafe { *libc::__error() }
}

/// Sets the calling thread's `errno`.
pub(super) fn set_errno(e: i32) {
    // SAFETY: `__error` returns the thread's errno slot.
    unsafe { *libc::__error() = e }
}

unsafe extern "C" {
    fn __bsdthread_ctl(cmd: usize, arg1: usize, arg2: usize, arg3: usize) -> i32;
}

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
    if crate::globals::MODE.load(Ordering::Relaxed) == crate::mode::MODE_NATIVE as i32 {
        return 0;
    }
    static ON: AtomicI32 = AtomicI32::new(-1);
    let mut on = ON.load(Ordering::Relaxed);
    if on < 0 {
        on = if crate::util::getenv(c"OCERZ_NO_HOSTWQ").is_some() {
            0
        } else {
            1
        };
        ON.store(on, Ordering::Relaxed);
    }
    on
}

/// Port of C `ocerz_fcntl_ptr_cmd` (src/syscall.c:462).
pub(super) fn fcntl_ptr_cmd(cmd: i32) -> i32 {
    match cmd {
        7..=9 | 66 | 90..=92 | 42 | 44 | 49 | 65 | 50 | 102 | 52 | 99 => 1,
        _ => 0,
    }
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

/// The handler of a system call: its VM, the calling CPU and the call's eight arguments.
pub type SysHandler = unsafe fn(*mut Vm, *mut Cpu, &[u64; 8]) -> i32;

/// C `ocerz_bsd_entry` (syscall.c:490): a BSD call's name (`None` for a number ocerz does not know), argument
/// count, guest-pointer arguments, whether it returns two values, and its handler when not simply forwarded.
#[derive(Clone, Copy, Debug)]
pub struct OcerzBsdEntry {
    pub name: Option<&'static str>,
    pub nargs: u8,
    pub ptr_mask: u8,
    pub dual_ret: u8,
    pub intercept: Option<SysHandler>,
}

impl OcerzBsdEntry {
    /// The entry of a number with no call.
    pub const EMPTY: Self = Self {
        name: None,
        nargs: 0,
        ptr_mask: 0,
        dual_ret: 0,
        intercept: None,
    };
}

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
    let start = G_WQTHREAD_START.load(Ordering::Acquire);
    (start != 0 && rip == start.wrapping_add(0xf)) as i32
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
    match e {
        1 => c"EPERM",
        2 => c"ENOENT",
        3 => c"ESRCH",
        4 => c"EINTR",
        5 => c"EIO",
        9 => c"EBADF",
        11 => c"EDEADLK",
        12 => c"ENOMEM",
        13 => c"EACCES",
        14 => c"EFAULT",
        17 => c"EEXIST",
        20 => c"ENOTDIR",
        21 => c"EISDIR",
        22 => c"EINVAL",
        24 => c"EMFILE",
        35 => c"EAGAIN",
        45 => c"ENOTSUP",
        78 => c"ENOSYS",
        _ => c"E?",
    }
    .as_ptr()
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
    // SAFETY: `cpu` is the calling guest cpu.
    unsafe {
        (*cpu).rflags = ((*cpu).rflags & !SYSRET_ARITH_FLAGS) | pattern;
    }
}

/// Port of C `ret_ok` (src/syscall.c:558).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ret_ok(cpu: *mut Cpu, v: u64) {
    // SAFETY: `cpu` is the calling guest cpu.
    unsafe {
        sysret_flags(cpu, SYSRET_FLAGS_OK);
        (*cpu).gpr[crate::cpu::RAX as usize] = v;
        (*cpu).gpr[crate::cpu::RDX as usize] = 0;
    }
}

/// Port of C `ret_ok2` (src/syscall.c:565).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ret_ok2(cpu: *mut Cpu, v: u64, v2: u64) {
    // SAFETY: `cpu` is the calling guest cpu.
    unsafe {
        sysret_flags(cpu, SYSRET_FLAGS_OK);
        (*cpu).gpr[crate::cpu::RAX as usize] = v;
        (*cpu).gpr[crate::cpu::RDX as usize] = v2;
    }
}

/// Port of C `ret_err` (src/syscall.c:572).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ret_err(cpu: *mut Cpu, errno_v: u64) {
    // SAFETY: `cpu` is the calling guest cpu.
    unsafe {
        sysret_flags(cpu, SYSRET_FLAGS_ERR);
        (*cpu).gpr[crate::cpu::RAX as usize] = errno_v;
        (*cpu).gpr[crate::cpu::RDX as usize] = 0;
    }
}

/// Port of C `mach_ret` (src/syscall.c:579).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mach_ret(cpu: *mut Cpu, kr: u64) {
    // SAFETY: `cpu` is the calling guest cpu.
    unsafe {
        sysret_flags(cpu, SYSRET_FLAGS_MACH);
        (*cpu).gpr[crate::cpu::RAX as usize] = kr;
    }
}

/// Port of C `machdep_ret` (src/syscall.c:585).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn machdep_ret(cpu: *mut Cpu, v: u64) {
    // SAFETY: `cpu` is the calling guest cpu.
    unsafe {
        sysret_flags(cpu, SYSRET_FLAGS_MACH);
        (*cpu).gpr[crate::cpu::RAX as usize] = v;
    }
}

/// Port of C `machdep_err` (src/syscall.c:590).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn machdep_err(cpu: *mut Cpu, errno_v: u64) {
    // SAFETY: `cpu` is the calling guest cpu.
    unsafe {
        sysret_flags(cpu, SYSRET_FLAGS_ERR);
        (*cpu).gpr[crate::cpu::RAX as usize] = errno_v;
    }
}

/// Port of C `sys_exit` (src/syscall.c:596).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_exit(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: `vm` and `cpu` are the live emulator and the calling guest cpu; the guest memory reads are
    // bounds-checked against the arena first.
    unsafe {
        if getenv_set(c"OCERZ_EXITLOG") {
            diag!(
                "ocerz: EXITLOG[{} \"{}\"] code={} rip={} ret-chain:",
                libc::getpid(),
                cs(crate::globals::CMDLINE_SUMMARY.get().cast::<c_char>()),
                a[0] as i32,
                Hx((*cpu).rip)
            );
            let mut fp = (*cpu).gpr[crate::cpu::RBP as usize];
            let mut d = 0;
            while d < 8
                && fp >= crate::mem::ARENA_LO.load(Ordering::Relaxed)
                && fp < crate::mem::ARENA_HI.load(Ordering::Relaxed)
            {
                diag!(" {}", Hx(crate::mem::ld(fp.wrapping_add(8), 8)));
                fp = crate::mem::ld(fp, 8);
                d += 1;
            }
            diag!("\n");
            {
                let mut h = [0u64; 32];
                let n = crate::vm::vm_riphist(h.as_mut_ptr(), 32);
                diag!("ocerz: EXIT-BLOCKHIST[{}]", libc::getpid());
                for k in 0..n as usize {
                    diag!(" {}", Hx(h[k]));
                }
                diag!("\n");
            }
            {
                let eh = crate::util::getenv(c"OCERZ_EXITHIST");
                if let Some(eh) = eh
                    && (a[0] as u32 != 0 || eh.to_bytes() == b"all")
                {
                    let mut rh = [0u64; 32];
                    let rn = crate::vm::vm_riphist(rh.as_mut_ptr(), 32);
                    diag!("ocerz: EXITHIST[{}] riphist:", libc::getpid());
                    for i in 0..rn as usize {
                        diag!(" {}", Hx(rh[i]));
                    }
                    diag!("\nocerz: EXITHIST[{}] stackscan:", libc::getpid());
                    let sp = (*cpu).gpr[crate::cpu::RSP as usize];
                    let mut printed = 0;
                    let mut o = 0u64;
                    while o < 0x3000 && printed < 48 {
                        if crate::mem::addr_readable(sp.wrapping_add(o)) == 0 {
                            break;
                        }
                        let v = crate::mem::ld(sp.wrapping_add(o), 8);
                        let codey = (0x7ff800000000..0x7ffb00000000).contains(&v)
                            || (0x700000000000..0x710000000000).contains(&v)
                            || (0x6fff00000000..0x700000000000).contains(&v)
                            || (0x140000000..0x180000000).contains(&v)
                            || (0x7ff000000000..0x7ff100000000).contains(&v);
                        if codey {
                            diag!(" +{:x}:{}", o, Hx(v));
                            printed += 1;
                        }
                        o += 8;
                    }
                    diag!("\n");
                }
            }
        }
        crate::vm::vm_request_exit(vm, ((a[0] as u32) as i32) & 0xff);
        if libc::pthread_main_np() == 0 {
            crate::vm::tier_final();
            crate::jit::jit_tcache_final();
            crate::vm::guestprof_final();
            // fflush(stderr): the diagnostics are unbuffered writes.
            libc::_exit(((a[0] as u32) as i32) & 0xff);
        }
    }
    crate::interp::STEP_EXIT as i32
}

/// Port of C `sys_unsupported` (src/syscall.c:654).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_unsupported(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    crate::interp::STEP_FATAL as i32
}

/// Port of C `sys_abort_payload` (src/syscall.c:662).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_abort_payload(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    ocerz_log!(
        "guest abort_with_payload: reason_namespace={} reason_code={}\n",
        a[0],
        a[1]
    );
    // SAFETY: `vm` is the live emulator.
    unsafe {
        crate::vm::vm_request_exit(vm, 134);
        if libc::pthread_main_np() == 0 {
            libc::_exit(134);
        }
    }
    crate::interp::STEP_EXIT as i32
}

/// Port of C `memtrace` (src/syscall.c:675).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn memtrace(op: *const c_char, a: u64, l: u64, prot: i32, flags: i32) {
    static ON: AtomicI32 = AtomicI32::new(-1);
    static ALL: AtomicI32 = AtomicI32::new(-1);
    let mut on = ON.load(Ordering::Relaxed);
    if on < 0 {
        on = crate::util::getenv(c"OCERZ_MEMTRACE").is_some() as i32;
        ON.store(on, Ordering::Relaxed);
    }
    let mut all = ALL.load(Ordering::Relaxed);
    if all < 0 {
        all = crate::util::getenv(c"OCERZ_MEMTRACE_ALL").is_some() as i32;
        ALL.store(all, Ordering::Relaxed);
    }
    if on != 0 && (all != 0 || (0x7ff00000..0x80000000).contains(&a)) {
        diag!(
            "ocerz: MEM {} addr={} len={} prot={} flags={} comm={}\n",
            // SAFETY: `op` is a NUL-terminated string literal of the caller.
            unsafe { cs(op) },
            Hx(a),
            Hx(l),
            Hx(prot as u32 as u64),
            Hx(flags as u32 as u64),
            crate::mem::ocerz_addr_committed(a)
        );
    }
}

/// Port of C `image_clobber_check` (src/syscall.c:689).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn image_clobber_check(op: *const c_char, cpu: *mut Cpu, addr: u64, len: u64, exec_only: i32) {
    if len == 0 || addr.wrapping_add(len) < addr {
        return;
    }
    let mut base = 0u64;
    // SAFETY: `base` outlives the call; `op` is a NUL-terminated string of the caller.
    unsafe {
        let img = crate::dyld::dyld_image_overlapping(addr, addr.wrapping_add(len), exec_only, &mut base);
        if !img.is_null() {
            diag!(
                "ocerz: IMAGE-CLOBBER[{}] guest {} addr={} len={} lands on {} (base {}) rip={}\n",
                libc::getpid(),
                cs(op),
                Hx(addr),
                Hx(len),
                cs(img),
                Hx(base),
                Hx((*cpu).rip)
            );
        }
    }
}

/// Port of C `invalidate_guest_mapping` (src/syscall.c:701).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn invalidate_guest_mapping(vm: *mut Vm, addr: u64, len: u64) {
    // SAFETY: `vm` is the live emulator.
    unsafe { crate::jit::jit_invalidate_range(vm, addr, len) }
}

/// Port of C `readonly_shared_subpage` (src/syscall.c:706).
pub(super) fn readonly_shared_subpage(addr: u64, len: u64, prot: i32, flags: i32) -> i32 {
    ((flags & libc::MAP_SHARED) != 0
        && (prot & libc::PROT_WRITE) == 0
        && ((addr | len) & (crate::mem::HOST_PAGE_SIZE - 1)) != 0) as i32
}

/// Port of C `wine_kuser_shared_page` (src/syscall.c:713).
pub(super) fn wine_kuser_shared_page(addr: u64, len: u64, prot: i32, flags: i32, pos: u64) -> i32 {
    (addr == 0x7ffe0000
        && len == crate::mem::GUEST_PAGE_SIZE
        && pos == 0
        && (flags & (libc::MAP_FIXED | libc::MAP_SHARED)) == (libc::MAP_FIXED | libc::MAP_SHARED)
        && (prot & libc::PROT_WRITE) == 0) as i32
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
    // SAFETY: the table is only touched from guest mapping paths, which the emulator serialises.
    unsafe {
        let n = G_N_SHARED_RO.load(Ordering::Relaxed);
        let t = &mut *G_SHARED_RO.get();
        if n < 64 {
            t[n as usize].lo = gaddr;
            t[n as usize].hi = gaddr.wrapping_add(len);
            G_N_SHARED_RO.store(n + 1, Ordering::Relaxed);
        } else {
            t[0].lo = 0;
            t[0].hi = !0u64;
        }
    }
}

/// Port of C `shared_ro_overlaps` (src/syscall.c:729).
pub(super) fn shared_ro_overlaps(gaddr: u64, len: u64) -> i32 {
    // SAFETY: as in `shared_ro_record`.
    unsafe {
        let t = &*G_SHARED_RO.get();
        for i in 0..G_N_SHARED_RO.load(Ordering::Relaxed) as usize {
            if gaddr < t[i].hi && gaddr.wrapping_add(len) > t[i].lo {
                return 1;
            }
        }
    }
    0
}

/// C `static uint64_t g_pagetrap_lo` (src/syscall.c:738).
pub(super) static G_PAGETRAP_LO: AtomicU64 = AtomicU64::new(!0u64);

/// C `static uint64_t g_pagetrap_hi` (src/syscall.c:738).
pub(super) static G_PAGETRAP_HI: AtomicU64 = AtomicU64::new(0);

/// Port of C `mmap_fail_log` (src/syscall.c:739).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn mmap_fail_log(cpu: *mut Cpu, addr: u64, len: u64, prot: i32, flags: i32, fd: i32, pos: u64) {
    static LG: AtomicI32 = AtomicI32::new(-1);
    let mut lg = LG.load(Ordering::Relaxed);
    if lg < 0 {
        lg = crate::util::getenv(c"OCERZ_MAPFAILLOG").is_some() as i32;
        LG.store(lg, Ordering::Relaxed);
    }
    if lg != 0 {
        // SAFETY: `cpu` is the calling guest cpu.
        let rip = unsafe { (*cpu).rip };
        diag!(
            "ocerz: MMAPFAIL[{}] addr={} len={} prot={} flags={} fd={} off={} rip={}\n",
            // SAFETY: getpid has no preconditions.
            unsafe { libc::getpid() },
            Hx(addr),
            Hx(len),
            Hx(prot as u32 as u64),
            Hx(flags as u32 as u64),
            fd,
            Hx(pos),
            Hx(rip)
        );
    }
}

/// Port of C `pread_range` (src/syscall.c:749).
pub(super) fn pread_range(fd: i32, gaddr: u64, lo: u64, hi: u64, pos: u64) -> i32 {
    let mut lo = lo;
    while lo < hi {
        // SAFETY: the destination is guest memory the caller mapped read-write for [lo, hi).
        let n = unsafe {
            libc::pread(
                fd,
                crate::mem::ocerz_g2h(lo),
                (hi - lo) as usize,
                pos.wrapping_add(lo.wrapping_sub(gaddr)) as libc::off_t,
            )
        };
        if n < 0 {
            let e = errno();
            if e == libc::EINTR {
                continue;
            }
            return e;
        }
        if n == 0 {
            break;
        }
        lo += n as u64;
    }
    0
}

/// Port of C `private_file_backing` (src/syscall.c:763).
pub(super) fn private_file_backing(gaddr: u64, len: u64, fd: i32, pos: u64) -> i32 {
    static OFF: AtomicI32 = AtomicI32::new(-1);
    let mut off = OFF.load(Ordering::Relaxed);
    if off < 0 {
        off = crate::util::getenv(c"OCERZ_NO_FILEMAP").is_some() as i32;
        OFF.store(off, Ordering::Relaxed);
    }
    let lo = gaddr;
    let hi = gaddr.wrapping_add(len);
    let ilo = lo.wrapping_add(0x3fff) & !0x3fffu64;
    let ihi = hi & !0x3fffu64;
    // SAFETY: an all-zero `stat` is a valid out-parameter.
    let mut st: libc::stat = unsafe { core::mem::zeroed() };
    // SAFETY: `st` is a valid out-parameter; the mapping targets guest memory the caller reserved.
    unsafe {
        if off == 0
            && (pos.wrapping_sub(gaddr) & 0x3fff) == 0
            && ihi > ilo
            && libc::fstat(fd, &mut st) == 0
            && (st.st_mode & libc::S_IFMT) == libc::S_IFREG
            && (st.st_size as u64) > pos
        {
            let file_hi = gaddr.wrapping_add(st.st_size as u64 - pos);
            let mut mhi = file_hi.wrapping_add(0x3fff) & !0x3fffu64;
            if mhi > ihi {
                mhi = ihi;
            }
            if mhi > ilo {
                let hp = crate::mem::ocerz_g2h(ilo);
                if libc::mmap(
                    hp,
                    (mhi - ilo) as usize,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_FIXED,
                    fd,
                    pos.wrapping_add(ilo - lo) as libc::off_t,
                ) == hp
                {
                    if env_set!(c"OCERZ_MEMTRACE") {
                        diag!(
                            "ocerz: FILEMAP-DIRECT gaddr={} interior=[{},{}) of len={}\n",
                            Hx(gaddr),
                            Hx(ilo),
                            Hx(mhi),
                            Hx(len)
                        );
                    }
                    let mut e = pread_range(fd, gaddr, lo, ilo, pos);
                    if e == 0 {
                        e = pread_range(fd, gaddr, mhi, hi, pos);
                    }
                    return e;
                }
            }
        }
    }
    pread_range(fd, gaddr, lo, hi, pos)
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
    use crate::types::{EUNSUP, OK};
    let anon = (flags & libc::MAP_ANON) != 0 || fd < 0;
    let fixed = (flags & libc::MAP_FIXED) != 0;
    let mut gaddr: u64;
    let enomem = ENOMEM_V as i32;

    // SAFETY: `vm`, `cpu` and `out` are the live emulator, the calling cpu and the caller's result slot.
    unsafe {
        if (flags & libc::MAP_SHARED) != 0 && (prot & libc::PROT_WRITE) != 0 {
            crate::jit::jit_require_ordered(vm);
        }

        memtrace(
            if anon {
                c"mmap-anon".as_ptr()
            } else {
                c"mmap-file".as_ptr()
            },
            addr,
            len,
            prot,
            flags,
        );
        if fixed {
            image_clobber_check(
                if anon {
                    c"mmap-fixed-anon".as_ptr()
                } else {
                    c"mmap-fixed-file".as_ptr()
                },
                cpu,
                addr,
                len,
                0,
            );
        }
        if anon {
            if fixed {
                invalidate_guest_mapping(vm, addr, len);
                let mut rc = crate::mem::map_fixed(addr, len, prot);
                if rc != OK && crate::mem::mem_register_range(addr, addr.wrapping_add(len)) == OK {
                    rc = crate::mem::map_fixed(addr, len, prot);
                }
                if rc != OK {
                    mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
                    return enomem;
                }
                if (flags & libc::MAP_SHARED) != 0 && crate::mem::map_shared_anon(addr, len, prot) != OK {
                    crate::mem::unmap(addr, len);
                    mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
                    return enomem;
                }
                if prot == libc::PROT_NONE && addr <= 0x10000 && len >= 0x100000000u64.wrapping_sub(addr) {
                    crate::mem::init_gate_release();
                }
                *out = addr;
                return 0;
            }

            gaddr = 0;
            if addr != 0 && !env_set!(c"OCERZ_NO_MMAP_HINT") && crate::mem::map_hint(addr, len, prot) == OK {
                gaddr = addr & !0x3fffu64;
            }
            if gaddr == 0 {
                gaddr = crate::mem::ocerz_map_anywhere(len, prot);
            }
            if gaddr == 0 {
                mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
                return enomem;
            }
            invalidate_guest_mapping(vm, gaddr, len);
            if (flags & libc::MAP_SHARED) != 0 && crate::mem::map_shared_anon(gaddr, len, prot) != OK {
                crate::mem::unmap(gaddr, len);
                mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
                return enomem;
            }
            *out = gaddr;
            return 0;
        }

        if fixed {
            invalidate_guest_mapping(vm, addr, len);
            let mut rc = crate::mem::map_fixed(addr, len, libc::PROT_READ | libc::PROT_WRITE);
            if rc != OK && crate::mem::mem_register_range(addr, addr.wrapping_add(len)) == OK {
                rc = crate::mem::map_fixed(addr, len, libc::PROT_READ | libc::PROT_WRITE);
            }
            if rc != OK {
                mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
                return enomem;
            }
            gaddr = addr;
        } else {
            gaddr = crate::mem::ocerz_map_anywhere(len, libc::PROT_READ | libc::PROT_WRITE);
            if gaddr == 0 {
                mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
                return enomem;
            }
            invalidate_guest_mapping(vm, gaddr, len);
        }

        if env_set!(c"OCERZ_MEMTRACE") {
            let mut path = [0 as c_char; 256];
            libc::fcntl(fd, libc::F_GETPATH, path.as_mut_ptr());
            diag!(
                "ocerz: FILEMAP gaddr={} len={} prot={} SHARED={} fd={} off={} path={}\n",
                Hx(gaddr),
                Hx(len),
                Hx(prot as u32 as u64),
                ((flags & libc::MAP_SHARED) != 0) as i32,
                fd,
                Hx(pos),
                cs(path.as_ptr())
            );
        }

        if (flags & libc::MAP_SHARED) != 0 {
            let padded_kuser = wine_kuser_shared_page(gaddr, len, prot, flags, pos) != 0;
            let src = if padded_kuser {
                crate::mem::map_shared_file_padded(gaddr, len, prot, fd, pos)
            } else {
                crate::mem::map_shared_file(gaddr, len, prot, fd, pos)
            };
            if env_set!(c"OCERZ_MEMTRACE") || env_set!(c"OCERZ_SHAREDLOG") {
                let mut path = [0 as c_char; 256];
                libc::fcntl(fd, libc::F_GETPATH, path.as_mut_ptr());
                let result = if src == OK {
                    if padded_kuser { "shared-padded" } else { "shared-ok" }
                } else if (prot & libc::PROT_WRITE) != 0 {
                    "FAILED(writable-shared)"
                } else {
                    "private-copy(readonly)"
                };
                diag!(
                    "ocerz: SHAREDMAP[{}] gaddr={} len={} prot={} off={} -> {} (src={}) {}\n",
                    libc::getpid(),
                    Hx(gaddr),
                    Hx(len),
                    Hx(prot as u32 as u64),
                    Hx(pos),
                    result,
                    src,
                    cs(path.as_ptr())
                );
            }
            if src == OK {
                if (prot & libc::PROT_WRITE) == 0 {
                    shared_ro_record(gaddr, len);
                }
                if padded_kuser {
                    crate::jit::jit_require_ordered(vm);
                }
                *out = gaddr;
                return 0;
            }
            if padded_kuser {
                crate::mem::unmap(gaddr, len);
                mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
                return if src == EUNSUP { libc::EINVAL } else { enomem };
            }
            if (prot & libc::PROT_WRITE) != 0 {
                crate::mem::unmap(gaddr, len);
                mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
                return if src == EUNSUP { libc::EINVAL } else { enomem };
            }
        }
        {
            let e = private_file_backing(gaddr, len, fd, pos);
            if e != 0 {
                crate::mem::unmap(gaddr, len);
                return e;
            }
        }
        if crate::mem::protect(gaddr, len, prot) != OK {
            crate::mem::unmap(gaddr, len);
            mmap_fail_log(cpu, addr, len, prot, flags, fd, pos);
            return enomem;
        }
        *out = gaddr;
    }
    0
}

/// Port of C `sys_mmap` (src/syscall.c:933).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_mmap(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let mut gaddr = 0u64;
    // SAFETY: `vm` and `cpu` are the live emulator and the calling guest cpu.
    let e = unsafe {
        guest_mmap_apply(
            vm,
            cpu,
            a[0],
            a[1],
            a[2] as i32,
            a[3] as i32,
            a[4] as i32,
            a[5],
            &mut gaddr,
        )
    };
    if e != 0 {
        ret_err(cpu, e as u64);
    } else {
        ret_ok(cpu, gaddr);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_munmap` (src/syscall.c:945).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_munmap(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: `vm` and `cpu` are the live emulator and the calling guest cpu.
    unsafe {
        image_clobber_check(c"munmap".as_ptr(), cpu, a[0], a[1], 0);
        invalidate_guest_mapping(vm, a[0], a[1]);
    }
    crate::mem::unmap(a[0], a[1]);
    ret_ok(cpu, 0);
    crate::interp::STEP_OK as i32
}

/// Port of C `guest_mprotect_apply` (src/syscall.c:954).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn guest_mprotect_apply(vm: *mut Vm, cpu: *mut Cpu, addr: u64, len: u64, prot: i32) -> i32 {
    use crate::types::{EUNSUP, OK};
    // SAFETY: `vm` and `cpu` are the live emulator and the calling guest cpu.
    unsafe {
        memtrace(c"mprotect".as_ptr(), addr, len, prot, 0);
        if (prot & (libc::PROT_READ | libc::PROT_EXEC)) != (libc::PROT_READ | libc::PROT_EXEC) {
            image_clobber_check(
                if (prot & libc::PROT_READ) != 0 {
                    c"mprotect-noexec".as_ptr()
                } else {
                    c"mprotect-noread".as_ptr()
                },
                cpu,
                addr,
                len,
                1,
            );
        }
        if crate::cache::ocerz_cache_region(addr as usize) != 0 {
            let e = crate::cache::cache_protect(addr as usize, len, prot);
            if e != 0 {
                return e;
            }
            if (prot & libc::PROT_WRITE) != 0 {
                invalidate_guest_mapping(vm, addr, len);
            }
            return 0;
        }
        if (prot & libc::PROT_WRITE) != 0 && shared_ro_overlaps(addr, len) != 0 {
            crate::jit::jit_require_ordered(vm);
        }
        invalidate_guest_mapping(vm, addr, len);
        let rc = crate::mem::protect(addr, len, prot);
        if rc != OK && crate::util::getenv(c"OCERZ_MAPFAILLOG").is_some() {
            diag!(
                "ocerz: PROTFAIL[{}] addr={} len={} prot={} rc={} rip={}\n",
                libc::getpid(),
                Hx(addr),
                Hx(len),
                Hx(prot as u32 as u64),
                rc,
                Hx((*cpu).rip)
            );
        }
        if rc == OK {
            return 0;
        }
        if rc == EUNSUP { libc::EINVAL } else { ENOMEM_V as i32 }
    }
}

/// Port of C `sys_mprotect` (src/syscall.c:978).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_mprotect(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: `vm` and `cpu` are the live emulator and the calling guest cpu.
    let e = unsafe { guest_mprotect_apply(vm, cpu, a[0], a[1], a[2] as i32) };
    if e != 0 {
        ret_err(cpu, e as u64);
    } else {
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_madvise` (src/syscall.c:988).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_madvise(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    ret_ok(cpu, 0);
    crate::interp::STEP_OK as i32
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
    // SAFETY: the caller's contract is guest_mmap_apply's.
    unsafe { guest_mmap_apply(vm, cpu, addr, len, prot, flags, fd, off, out) }
}

/// Port of C `ocerz_guest_munmap` (src/syscall.c:1002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_munmap(vm: *mut Vm, cpu: *mut Cpu, addr: u64, len: u64) -> i32 {
    // SAFETY: `vm` is the live emulator; the host range is the guest's own memory outside ocerz's tracking.
    unsafe {
        invalidate_guest_mapping(vm, addr, len);
        if crate::mem::mem_overlaps(addr, len) == 0 {
            return if libc::munmap(crate::mem::ocerz_g2h(addr), len as usize) == 0 {
                0
            } else {
                errno()
            };
        }
    }
    crate::mem::unmap(addr, len);
    0
}

/// Port of C `ocerz_guest_mprotect` (src/syscall.c:1011).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_mprotect(vm: *mut Vm, cpu: *mut Cpu, addr: u64, len: u64, prot: i32) -> i32 {
    // SAFETY: as in `guest_munmap`.
    unsafe {
        if crate::mem::mem_overlaps(addr, len) != 0 {
            return guest_mprotect_apply(vm, cpu, addr, len, prot);
        }
        invalidate_guest_mapping(vm, addr, len);
        if libc::mprotect(crate::mem::ocerz_g2h(addr), len as usize, prot) == 0 {
            0
        } else {
            errno()
        }
    }
}

/// Port of C `ocerz_guest_madvise` (src/syscall.c:1019).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn guest_madvise(vm: *mut Vm, cpu: *mut Cpu, addr: u64, len: u64, advice: i32) -> i32 {
    if crate::mem::mem_overlaps(addr, len) != 0 {
        return 0;
    }
    // SAFETY: the range is host memory outside ocerz's tracking, handed to the guest by the caller.
    unsafe {
        if libc::madvise(crate::mem::ocerz_g2h(addr), len as usize, advice) == 0 {
            0
        } else {
            errno()
        }
    }
}

/// Port of C `sys_shared_region_check_np` (src/syscall.c:1026).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_shared_region_check_np(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    ret_err(cpu, ENOSYS_V);
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_bsdthread_register` (src/syscall.c:1034).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_bsdthread_register(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    G_PTHREAD_START.store(a[0], Ordering::Release);
    G_WQTHREAD_START.store(a[1], Ordering::Release);
    if crate::util::getenv(c"OCERZ_THREADLOG").is_some() {
        diag!(
            "ocerz: THREADREG pthread_start={} wqthread_start={} pthsize={} data={} targetconc={} dqoff={} flags={}\n",
            Hx(a[0]),
            Hx(a[1]),
            Hx(a[2]),
            Hx(a[3]),
            Hx(a[4]),
            Hx(a[5]),
            Hx(a[6])
        );
    }

    let mut feat: u64 = 0x4000005f;
    if hostwq_on() != 0 {
        feat |= 0x80;
    }
    if crate::util::getenv(c"OCERZ_NO_KEVWQ").is_some() {
        feat &= !0xc0u64;
    }
    ret_ok(cpu, feat);
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_workq_stub` (src/syscall.c:1058).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_workq_stub(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    ret_ok(cpu, 0);
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_bsdthread_ctl` (src/syscall.c:1075).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_bsdthread_ctl(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    if a[0] != 0x800 {
        // SAFETY: forwarded with the caller's arguments.
        return unsafe { sys_workq_stub(vm, cpu, a) };
    }
    // SAFETY: the arguments are plain numbers; the host kernel answers.
    let r = unsafe { __bsdthread_ctl(a[0] as usize, a[1] as usize, a[2] as usize, a[3] as usize) };
    if r < 0 {
        ret_err(cpu, errno() as u64);
    } else {
        ret_ok(cpu, r as u64);
    }
    crate::interp::STEP_OK as i32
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

const fn ovr(name: &'static core::ffi::CStr, is_str: i32, sval: *const c_char, ival: u32) -> OcerzSysctlOvr {
    OcerzSysctlOvr {
        name: name.as_ptr(),
        is_str,
        sval,
        ival,
        mib: [0; 8],
        miblen: 0,
        resolved: 0,
        width: 0,
    }
}

/// C `static struct ocerz_sysctl_ovr[9] g_sysctl_ovr` (src/syscall.c:1098).
pub(super) static G_SYSCTL_OVR: crate::util::RacyCell<[OcerzSysctlOvr; 9]> = crate::util::RacyCell::new([
    ovr(c"hw.machine", 1, c"x86_64".as_ptr(), 0),
    ovr(c"hw.cputype", 0, core::ptr::null(), 7),
    ovr(c"hw.cpusubtype", 0, core::ptr::null(), 4),
    ovr(c"hw.cpufamily", 0, core::ptr::null(), 0x573B5EEC),
    ovr(c"sysctl.proc_translated", 0, core::ptr::null(), 1),
    ovr(c"hw.pagesize", 0, core::ptr::null(), 4096),
    ovr(c"hw.pagesize32", 0, core::ptr::null(), 4096),
    ovr(c"vm.pagesize", 0, core::ptr::null(), 4096),
    // an Intel Mac's cache line is 64 bytes, the M-series' 128 (tools/native-diff.py, sysfacts)
    ovr(c"hw.cachelinesize", 0, core::ptr::null(), 64),
]);

/// Port of C `ocerz_sysctl_ovr_resolve` (src/syscall.c:1111).
pub(super) fn sysctl_ovr_resolve() {
    static DONE: AtomicI32 = AtomicI32::new(0);
    if DONE.load(Ordering::Relaxed) != 0 {
        return;
    }
    DONE.store(1, Ordering::Relaxed);
    // SAFETY: the override table is resolved once, before any guest sysctl reads it; the host calls get valid
    // pointers into the table's own entries.
    unsafe {
        let t = &mut *G_SYSCTL_OVR.get();
        for o in t.iter_mut() {
            o.miblen = 8;
            if libc::sysctlnametomib(o.name, o.mib.as_mut_ptr(), &mut o.miblen) != 0 {
                continue;
            }
            o.resolved = 1;
            if o.is_str != 0 {
                continue;
            }
            let mut probe = 0u64;
            let mut plen = core::mem::size_of::<u64>();
            if libc::sysctl(
                o.mib.as_mut_ptr(),
                o.miblen as u32,
                (&mut probe as *mut u64).cast(),
                &mut plen,
                core::ptr::null_mut(),
                0,
            ) == 0
                && (plen == 4 || plen == 8)
            {
                o.width = plen as u8;
            }
        }
    }
}

/// Port of C `ocerz_sysctl_ovr_emit` (src/syscall.c:1133).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sysctl_ovr_emit(cpu: *mut Cpu, o: *const OcerzSysctlOvr, oldp: u64, oldlenp: u64) -> i32 {
    let o = &*o;
    let need: u64 = if o.is_str != 0 {
        libc::strlen(o.sval) as u64 + 1
    } else if o.width != 0 {
        o.width as u64
    } else {
        4
    };
    if oldp != 0 {
        let cap = if oldlenp != 0 { crate::mem::ld(oldlenp, 8) } else { need };
        if cap < need {
            if oldlenp != 0 {
                crate::mem::ocerz_st(oldlenp, 8, need);
            }
            ret_err(cpu, ENOMEM_V);
            return crate::interp::STEP_OK as i32;
        }
        if o.is_str != 0 {
            core::ptr::copy_nonoverlapping(
                o.sval.cast::<u8>(),
                crate::mem::ocerz_g2h(oldp).cast::<u8>(),
                need as usize,
            );
        } else {
            crate::mem::ocerz_st(oldp, need as i32, o.ival as u64);
        }
    }
    if oldlenp != 0 {
        crate::mem::ocerz_st(oldlenp, 8, need);
    }
    ret_ok(cpu, 0);
    crate::interp::STEP_OK as i32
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

const fn xs(name: &'static core::ffi::CStr, width: u8, val: u64, sval: *const c_char) -> Gx86SysctlT {
    Gx86SysctlT {
        name: name.as_ptr(),
        width,
        val,
        sval,
    }
}

/// C `static const struct (unnamed)[36] g_x86_sysctl` (src/syscall.c:1158).
pub(super) static G_X86_SYSCTL: crate::util::RacyCell<[Gx86SysctlT; 36]> = crate::util::RacyCell::new([
    xs(c"hw.optional.mmx", 4, 1, core::ptr::null()),
    xs(c"hw.optional.sse", 4, 1, core::ptr::null()),
    xs(c"hw.optional.sse2", 4, 1, core::ptr::null()),
    xs(c"hw.optional.sse3", 4, 1, core::ptr::null()),
    xs(c"hw.optional.supplementalsse3", 4, 1, core::ptr::null()),
    xs(c"hw.optional.sse4_1", 4, 1, core::ptr::null()),
    xs(c"hw.optional.sse4_2", 4, 1, core::ptr::null()),
    xs(c"hw.optional.x86_64", 4, 1, core::ptr::null()),
    xs(c"hw.optional.aes", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx1_0", 4, 0, core::ptr::null()),
    xs(c"hw.optional.rdrand", 4, 0, core::ptr::null()),
    xs(c"hw.optional.f16c", 4, 0, core::ptr::null()),
    xs(c"hw.optional.enfstrg", 4, 0, core::ptr::null()),
    xs(c"hw.optional.fma", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx2_0", 4, 0, core::ptr::null()),
    xs(c"hw.optional.bmi1", 4, 0, core::ptr::null()),
    xs(c"hw.optional.bmi2", 4, 0, core::ptr::null()),
    xs(c"hw.optional.rtm", 4, 0, core::ptr::null()),
    xs(c"hw.optional.hle", 4, 0, core::ptr::null()),
    xs(c"hw.optional.adx", 4, 0, core::ptr::null()),
    xs(c"hw.optional.mpx", 4, 0, core::ptr::null()),
    xs(c"hw.optional.sgx", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx512f", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx512cd", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx512dq", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx512bw", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx512vl", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx512ifma", 4, 0, core::ptr::null()),
    xs(c"hw.optional.avx512vbmi", 4, 0, core::ptr::null()),
    xs(
        c"machdep.cpu.features",
        0,
        0,
        c"FPU VME DE PSE TSC MSR PAE MCE CX8 APIC SEP MTRR PGE MCA CMOV PAT PSE36 CLFSH MMX FXSR SSE SSE2 SSE3 SSSE3 CX16 SSE4.1 SSE4.2 POPCNT".as_ptr(),
    ),
    xs(c"machdep.cpu.feature_bits", 8, 0x00982201078bfbff, core::ptr::null()),
    xs(c"machdep.cpu.extfeatures", 0, 0, c"SYSCALL XD RDTSCP EM64T LAHF".as_ptr()),
    xs(c"machdep.cpu.extfeature_bits", 8, 0x0000000128100800, core::ptr::null()),
    xs(c"machdep.cpu.leaf7_features", 0, 0, c"".as_ptr()),
    xs(c"machdep.cpu.leaf7_feature_bits", 8, 0, core::ptr::null()),
    xs(c"machdep.cpu.family", 4, 6, core::ptr::null()),
]);

/// Port of C `x86_sysctl_find` (src/syscall.c:1184).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x86_sysctl_find(name: *const c_char) -> i32 {
    let t = &*G_X86_SYSCTL.get();
    for (i, e) in t.iter().enumerate() {
        if libc::strcmp(name, e.name) == 0 {
            return i as i32;
        }
    }
    -1
}

/// Port of C `x86_sysctl_value` (src/syscall.c:1193).
pub(super) fn x86_sysctl_value(idx: i32) -> u64 {
    // (name, cpuid leaf, register, bit)
    static BITS: [(&core::ffi::CStr, u32, u8, u8); 21] = [
        (c"hw.optional.aes", 1, 2, 25),
        (c"hw.optional.avx1_0", 1, 2, 28),
        (c"hw.optional.rdrand", 1, 2, 30),
        (c"hw.optional.f16c", 1, 2, 29),
        (c"hw.optional.fma", 1, 2, 12),
        (c"hw.optional.enfstrg", 7, 1, 9),
        (c"hw.optional.avx2_0", 7, 1, 5),
        (c"hw.optional.bmi1", 7, 1, 3),
        (c"hw.optional.bmi2", 7, 1, 8),
        (c"hw.optional.rtm", 7, 1, 11),
        (c"hw.optional.hle", 7, 1, 4),
        (c"hw.optional.adx", 7, 1, 19),
        (c"hw.optional.mpx", 7, 1, 14),
        (c"hw.optional.sgx", 7, 1, 2),
        (c"hw.optional.avx512f", 7, 1, 16),
        (c"hw.optional.avx512cd", 7, 1, 28),
        (c"hw.optional.avx512dq", 7, 1, 17),
        (c"hw.optional.avx512bw", 7, 1, 30),
        (c"hw.optional.avx512vl", 7, 1, 31),
        (c"hw.optional.avx512ifma", 7, 1, 21),
        (c"hw.optional.avx512vbmi", 7, 2, 1),
    ];
    // SAFETY: the table is immutable after its static initializer; the engine's cpuid hook, when set, writes four
    // words through its third argument (the skeleton declared that argument by value).
    unsafe {
        let ent = &(*G_X86_SYSCTL.get())[idx as usize];
        if let Some(f) = *crate::vm::ENGINE_CPUID.get() {
            for b in BITS.iter() {
                if libc::strcmp(b.0.as_ptr(), ent.name) == 0 {
                    let mut r = [0u32; 4];
                    f(b.1, 0, r.as_mut_ptr());
                    return ((r[b.2 as usize] >> b.3) & 1) as u64;
                }
            }
        }
        ent.val
    }
}

/// Port of C `x86_sysctl_emit` (src/syscall.c:1214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn x86_sysctl_emit(cpu: *mut Cpu, idx: i32, oldp: u64, oldlenp: u64) -> i32 {
    let ent = &(*G_X86_SYSCTL.get())[idx as usize];
    let s = ent.sval;
    let need: u64 = if !s.is_null() {
        libc::strlen(s) as u64 + 1
    } else {
        ent.width as u64
    };
    if oldp != 0 {
        let cap = if oldlenp != 0 { crate::mem::ld(oldlenp, 8) } else { need };
        if cap < need {
            if oldlenp != 0 {
                crate::mem::ocerz_st(oldlenp, 8, need);
            }
            ret_err(cpu, ENOMEM_V);
            return crate::interp::STEP_OK as i32;
        }
        if !s.is_null() {
            core::ptr::copy_nonoverlapping(s.cast::<u8>(), crate::mem::ocerz_g2h(oldp).cast::<u8>(), need as usize);
        } else {
            crate::mem::ocerz_st(oldp, need as i32, x86_sysctl_value(idx));
        }
    }
    if oldlenp != 0 {
        crate::mem::ocerz_st(oldlenp, 8, need);
    }
    ret_ok(cpu, 0);
    crate::interp::STEP_OK as i32
}

/// Port of C `ocerz_sysctl_x86_value` (src/syscall.c:1247).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sysctl_x86_value(name: *const c_char, s: *mut *const c_char, v: *mut u64, width: *mut u32) -> i32 {
    sysctl_ovr_resolve();
    let t = &*G_SYSCTL_OVR.get();
    for o in t.iter() {
        if libc::strcmp(o.name, name) != 0 {
            continue;
        }
        *s = if o.is_str != 0 { o.sval } else { core::ptr::null() };
        *v = o.ival as u64;
        *width = if o.width != 0 { o.width as u32 } else { 4 };
        return 1;
    }
    let x = x86_sysctl_find(name);
    if x < 0 {
        return 0;
    }
    *s = (*G_X86_SYSCTL.get())[x as usize].sval;
    *v = x86_sysctl_value(x);
    *width = (*G_X86_SYSCTL.get())[x as usize].width as u32;
    1
}

/// Port of C `ocerz_sysctl_x86_name` (src/syscall.c:1268).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sysctl_x86_name(mib: *const i32, n: u32) -> *const c_char {
    let xt = &*G_X86_SYSCTL.get();
    if n == 2 && *mib == X86_SYSCTL_MIB as i32 {
        let i = *mib.add(1) as u32 as usize;
        return if i < xt.len() { xt[i].name } else { core::ptr::null() };
    }
    sysctl_ovr_resolve();
    let t = &*G_SYSCTL_OVR.get();
    for o in t.iter() {
        if o.resolved != 0
            && o.miblen == n as usize
            && libc::memcmp(
                mib.cast(),
                o.mib.as_ptr().cast(),
                n as usize * core::mem::size_of::<i32>(),
            ) == 0
        {
            return o.name;
        }
    }
    if n == 2 && *mib == libc::CTL_HW && *mib.add(1) == libc::HW_PAGESIZE {
        c"hw.pagesize".as_ptr()
    } else {
        core::ptr::null()
    }
}

/// Port of C `ocerz_sysctl_x86_mib` (src/syscall.c:1281).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn sysctl_x86_mib(name: *const c_char, mib: *mut i32) -> i32 {
    let x = x86_sysctl_find(name);
    if x < 0 {
        return 0;
    }
    *mib = X86_SYSCTL_MIB as i32;
    *mib.add(1) = x;
    1
}

/// Port of C `sys_sysctl` (src/syscall.c:1291).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sysctl(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let nlen = a[1];
    static SCLOG2: AtomicI32 = AtomicI32::new(-1);
    let mut sclog2 = SCLOG2.load(Ordering::Relaxed);
    if sclog2 < 0 {
        sclog2 = crate::util::getenv(c"OCERZ_SYSCTLLOG").is_some() as i32;
        SCLOG2.store(sclog2, Ordering::Relaxed);
    }
    let xt_len = (*G_X86_SYSCTL.get()).len();
    if nlen == 2
        && a[4] != 0
        && a[5] != 0
        && a[5] < 160
        && crate::mem::ld(a[0], 4) == 0
        && crate::mem::ld(a[0] + 4, 4) == 3
    {
        let mut nm = [0 as c_char; 160];
        core::ptr::copy_nonoverlapping(
            crate::mem::ocerz_g2h(a[4]).cast::<c_char>(),
            nm.as_mut_ptr(),
            a[5] as usize,
        );
        nm[a[5] as usize] = 0;
        let idx = x86_sysctl_find(nm.as_ptr());
        if idx >= 0 {
            let cap = if a[3] != 0 { crate::mem::ld(a[3], 8) } else { 0 };
            if a[2] == 0 || cap < 8 {
                ret_err(cpu, ENOMEM_V);
                return crate::interp::STEP_OK as i32;
            }
            crate::mem::ocerz_st(a[2], 4, X86_SYSCTL_MIB);
            crate::mem::ocerz_st(a[2] + 4, 4, idx as u64);
            crate::mem::ocerz_st(a[3], 8, 8);
            ret_ok(cpu, 0);
            return crate::interp::STEP_OK as i32;
        }
    }
    if a[4] == 0 && nlen == 2 && crate::mem::ld(a[0], 4) == X86_SYSCTL_MIB {
        let idx = crate::mem::ld(a[0] + 4, 4) as u32;
        if (idx as usize) < xt_len {
            return x86_sysctl_emit(cpu, idx as i32, a[2], a[3]);
        }
    }
    if a[4] == 0 && (2..=8).contains(&nlen) {
        let mut mib = [0i32; 8];
        for i in 0..nlen {
            mib[i as usize] = crate::mem::ld(a[0] + i * 4, 4) as u32 as i32;
        }
        sysctl_ovr_resolve();
        if sclog2 != 0 {
            diag!(
                "ocerz: sysctl mib={}.{} nlen={} oldp={} oldlenp={}\n",
                mib[0],
                if nlen > 1 { mib[1] } else { -1 },
                nlen,
                Hx(a[2]),
                Hx(a[3])
            );
        }
        let t = &*G_SYSCTL_OVR.get();
        for o in t.iter() {
            if o.resolved == 0 || o.miblen as u64 != nlen {
                continue;
            }
            if libc::memcmp(
                mib.as_ptr().cast(),
                o.mib.as_ptr().cast(),
                nlen as usize * core::mem::size_of::<i32>(),
            ) == 0
            {
                return sysctl_ovr_emit(cpu, o, a[2], a[3]);
            }
        }
        if nlen == 2 && mib[0] == 6 && mib[1] == 7 {
            let mut pgo = ovr(c"hw.pagesize(legacy)", 0, core::ptr::null(), 4096);
            pgo.miblen = 2;
            pgo.resolved = 1;
            pgo.width = 4;
            return sysctl_ovr_emit(cpu, &pgo, a[2], a[3]);
        }
    }
    let mut fa = *a;
    for i in 0..8 {
        if (0x1du32 & (1u32 << i)) != 0 && fa[i] != 0 {
            fa[i] = crate::mem::ocerz_g2h(fa[i]) as usize as u64;
        }
    }
    let mut err = 0i32;
    let mut ret2 = 0u64;
    let r = crate::sys_raw::host_syscall(202, &fa, &mut ret2, &mut err);
    if err != 0 {
        ret_err(cpu, r);
    } else {
        ret_ok(cpu, r);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_mac_syscall_log` (src/syscall.c:1358).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_mac_syscall_log(cpu: *mut Cpu, a: &[u64; 8]) {
    let mut pol = [0u8; 32];
    let mut i = 0;
    while a[0] != 0 && i < 31 {
        pol[i] = crate::mem::ld(a[0] + i as u64, 1) as u8;
        if pol[i] == 0 {
            break;
        }
        i += 1;
    }
    diag!(
        "ocerz: MACSYS[{}] policy={} call={} arg={}:",
        libc::getpid(),
        String::from_utf8_lossy(&pol[..pol.iter().position(|&b| b == 0).unwrap_or(31)]),
        Hx(a[1]),
        Hx(a[2])
    );
    let mut i = 0u64;
    while a[2] != 0 && i < 8 && crate::mem::addr_readable(a[2] + i * 8) != 0 {
        diag!(" {}", Hx(crate::mem::ld(a[2] + i * 8, 8)));
        i += 1;
    }
    diag!("\n");
}

/// Port of C `sys_mac_syscall` (src/syscall.c:1373).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_mac_syscall(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    static LOG: AtomicI32 = AtomicI32::new(-1);
    let mut log = LOG.load(Ordering::Relaxed);
    if log < 0 {
        log = crate::util::getenv(c"OCERZ_MACSYSLOG").is_some() as i32;
        LOG.store(log, Ordering::Relaxed);
    }
    if log != 0 {
        sys_mac_syscall_log(cpu, a);
    }
    let mut fa = *a;
    if fa[0] != 0 {
        fa[0] = crate::mem::ocerz_g2h(fa[0]) as usize as u64;
    }
    let mut slot = [0u64; 12];
    let mut orig = [0u64; 12];
    let mut ns = 0usize;
    if a[2] != 0 {
        let sp = (*cpu).gpr[crate::cpu::RSP as usize];
        let lo = sp.saturating_sub(0x10000);
        let hi = sp.wrapping_add(0x100000);
        static OFF: AtomicI32 = AtomicI32::new(-1);
        let mut off = OFF.load(Ordering::Relaxed);
        if off < 0 {
            off = crate::util::getenv(c"OCERZ_NO_MACSYS_XLATE").is_some() as i32;
            OFF.store(off, Ordering::Relaxed);
        }
        let mut i = 0u64;
        while off == 0 && i < 12 && crate::mem::addr_readable(a[2] + i * 8 + 7) != 0 {
            let at = a[2] + i * 8;
            let w = crate::mem::ld(at, 8);
            let hw = if w >= lo && w < hi {
                crate::mem::ocerz_g2h(w) as usize as u64
            } else {
                w
            };
            if hw != w {
                slot[ns] = at;
                orig[ns] = w;
                ns += 1;
                crate::mem::ocerz_st(at, 8, hw);
            }
            i += 1;
        }
        fa[2] = crate::mem::ocerz_g2h(a[2]) as usize as u64;
    }
    let mut err = 0i32;
    let mut ret2 = 0u64;
    let r = crate::sys_raw::host_syscall(381, &fa, &mut ret2, &mut err);
    for k in (0..ns).rev() {
        crate::mem::ocerz_st(slot[k], 8, orig[k]);
    }
    if err != 0 {
        ret_err(cpu, r);
    } else {
        ret_ok(cpu, r);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_sysctlbyname` (src/syscall.c:1415).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_sysctlbyname(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let mut name = [0 as c_char; 160];
    let mut nl = a[1];
    if nl >= name.len() as u64 {
        nl = name.len() as u64 - 1;
    }
    if nl != 0 {
        core::ptr::copy_nonoverlapping(
            crate::mem::ocerz_g2h(a[0]).cast::<c_char>(),
            name.as_mut_ptr(),
            nl as usize,
        );
    }
    name[nl as usize] = 0;
    static SCLOG: AtomicI32 = AtomicI32::new(-1);
    let mut sclog = SCLOG.load(Ordering::Relaxed);
    if sclog < 0 {
        sclog = crate::util::getenv(c"OCERZ_SYSCTLLOG").is_some() as i32;
        SCLOG.store(sclog, Ordering::Relaxed);
    }
    if sclog != 0 {
        diag!("ocerz: sysctlbyname '{}' oldp={}\n", cs(name.as_ptr()), Hx(a[2]));
    }
    if libc::strcmp(name.as_ptr(), c"sysctl.proc_translated".as_ptr()) == 0 {
        if a[3] != 0 {
            let cap = crate::mem::ld(a[3], 8);
            if a[2] != 0 && cap >= 4 {
                crate::mem::ocerz_st(a[2], 4, 1);
            }
            crate::mem::ocerz_st(a[3], 8, 4);
        }
        ret_ok(cpu, 0);
        return crate::interp::STEP_OK as i32;
    }
    let x86 = x86_sysctl_find(name.as_ptr());
    if x86 >= 0 {
        return x86_sysctl_emit(cpu, x86, a[2], a[3]);
    }
    let mut fa = *a;
    for i in 0..8 {
        if (0x1du32 & (1u32 << i)) != 0 && fa[i] != 0 {
            fa[i] = crate::mem::ocerz_g2h(fa[i]) as usize as u64;
        }
    }
    let mut err = 0i32;
    let mut ret2 = 0u64;
    let r = crate::sys_raw::host_syscall(274, &fa, &mut ret2, &mut err);
    if err != 0 {
        ret_err(cpu, r);
    } else {
        ret_ok(cpu, r);
    }
    crate::interp::STEP_OK as i32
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

/// Port of C `ocerz_kev_stride` (src/syscall.c:1479): the guest's kevent_qos_s stride, 0x48, or 0x40 under
/// OCERZ_STRIDE40.
pub(super) fn kev_stride() -> u64 {
    if env_set!(c"OCERZ_STRIDE40") { 0x40 } else { 0x48 }
}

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
/// `tag` must be a C string.
pub(super) unsafe fn wl_dqdump(tag: *const c_char, id: u64, cpun: u32, kp: u32) {
    if id == 0 {
        return;
    }
    // SAFETY: per the contract.
    let mut s = format!(
        "ocerz: DQ {:<6} id={} cpu#{} kport={} |",
        // SAFETY: a NUL-terminated string, not null.
        unsafe { cs(tag) },
        Hx(id),
        cpun,
        Hx(u64::from(kp))
    );
    let mut off = 0u64;
    while off <= 0x48 {
        s.push_str(&format!(" +{:02x}={:016x}", off, crate::mem::ld(id + off, 8)));
        off += 8;
    }
    diag!("{}\n", s);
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

/// Port of C `cpu_fresh_thread_state` (src/syscall.c:1530): the per-thread state a copied cpu must not inherit.
///
/// # Safety
///
/// `c` must be valid.
pub(super) unsafe fn cpu_fresh_thread_state(c: *mut Cpu) {
    // SAFETY: per the contract.
    let c = unsafe { &mut *c };
    c.suspend_count = 0;
    c.susp_parked = 0;
    c.susp_host = 0;
    c.susp_have_gpr = 0;
    c.block_since_ns = 0;
    c.block_started_ns = 0;
    c.block_nokick = 0;
    c.unix_gs_base = 0;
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

/// C `static pthread_mutex_t g_wl_lock` (src/syscall.c:1552).
pub(super) static G_WL_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `wl_try_acquire` (src/syscall.c:1554): claims a workloop for one worker; 0 when another has it or
/// the table is full.
pub(super) fn wl_try_acquire(id: u64) -> i32 {
    if id == 0 {
        return 0;
    }
    let _g = locked(&G_WL_LOCK);
    // SAFETY: under G_WL_LOCK.
    let wl = unsafe { &mut *G_ACTIVE_WL.get() };
    if wl.contains(&id) {
        return 0;
    }
    match wl.iter().position(|&w| w == 0) {
        Some(slot) => {
            wl[slot] = id;
            1
        }
        None => 0,
    }
}

/// Port of C `wl_release` (src/syscall.c:1577).
pub(super) fn wl_release(id: u64) {
    if id == 0 {
        return;
    }
    let _g = locked(&G_WL_LOCK);
    // SAFETY: under G_WL_LOCK.
    let wl = unsafe { &mut *G_ACTIVE_WL.get() };
    if let Some(w) = wl.iter_mut().find(|w| **w == id) {
        *w = 0;
    }
}

/// Port of C `ocerz_cpu_count` (src/syscall.c:1590): hw.activecpu, at least 1.
pub(super) fn cpu_count() -> i32 {
    static N: AtomicI32 = AtomicI32::new(0);
    let cur = N.load(Ordering::Relaxed);
    if cur != 0 {
        return cur;
    }
    let mut v = 0i32;
    let mut sz = size_of::<i32>();
    // SAFETY: sysctlbyname(3) into a live integer.
    if unsafe {
        libc::sysctlbyname(
            c"hw.activecpu".as_ptr(),
            (&raw mut v).cast(),
            &raw mut sz,
            core::ptr::null_mut(),
            0,
        )
    } != 0
        || v < 1
    {
        v = 1;
    }
    N.store(v, Ordering::Relaxed);
    v
}

/// Port of C `ocerz_next_cpu_number` (src/syscall.c:1604).
pub(super) fn next_cpu_number() -> i32 {
    static SEQ: AtomicI32 = AtomicI32::new(0);
    let idx = SEQ.fetch_add(1, Ordering::SeqCst);
    let ncpu = cpu_count();
    1 + idx % if ncpu > 1 { ncpu - 1 } else { 1 }
}

/// Port of C `ocerz_worker_entry` (src/syscall.c:1614): a workqueue worker's host thread.
pub(super) extern "C" fn worker_entry(p: *mut c_void) -> *mut c_void {
    let w = p.cast::<OcerzWorker>();
    crate::mem::init_gate_wait();
    // SAFETY: the worker record spawn_worker made, owned by this thread from here on.
    unsafe {
        let kp = mach2::mach_init::mach_thread_self();
        let cpu = &raw mut (*w).cpu;
        (*cpu).gpr[crate::cpu::RSI as usize] = u64::from(kp);
        crate::mem::ocerz_st((*cpu).gpr[crate::cpu::RDI as usize] + 0xf8, 4, u64::from(kp));
        if !(*w).pub_.is_null() {
            let p = (*w).pub_;
            (*w).pub_ = core::ptr::null_mut();
            libc::pthread_mutex_lock(&raw mut (*p).m);
            (*p).published = 1;
            libc::pthread_cond_signal(&raw mut (*p).c);
            libc::pthread_mutex_unlock(&raw mut (*p).m);
        }
        if getenv_set(c"OCERZ_THREADLOG") {
            diag!(
                "ocerz: THREADSTART[{}] cpu#{} rip={} pth={} kp={}\n",
                libc::getpid(),
                (*cpu).cpu_number as u32,
                Hx((*cpu).rip),
                Hx((*cpu).gpr[crate::cpu::RDI as usize]),
                Hx(u64::from(kp))
            );
        }
        let mut wrc = crate::vm::vm_run_cpu((*w).vm, cpu);
        if getenv_set(c"OCERZ_THREADLOG") {
            diag!(
                "ocerz: THREADDONE[{}] cpu#{} rip={} rc={}\n",
                libc::getpid(),
                (*cpu).cpu_number as u32,
                Hx((*cpu).rip),
                wrc
            );
        }
        if wrc == 125 {
            worker_fatal((*cpu).cpu_number as u32);
        }
        if (*w).counts_wq != 0 && (*cpu).wq_returned != 0 && (*(*w).vm).exited == 0 {
            wrc = wq_run_exit((*w).vm, cpu, (*cpu).gs_base - 0xe0, kp);
            if wrc == 125 {
                worker_fatal((*cpu).cpu_number as u32);
            }
        }
        mach2::mach_port::mach_port_deallocate(mach2::traps::mach_task_self(), kp);
        if (*w).counts_wq != 0 {
            wl_release((*cpu).wq_workloop_id);
            G_WQ_RUNNING.fetch_sub(1, Ordering::SeqCst);
        }
        libc::free(w.cast());
    }
    core::ptr::null_mut()
}

/// Port of C `ocerz_spawn_worker` (src/syscall.c:1662): a new workqueue worker running a copy of `tmpl`.
///
/// # Safety
///
/// `vm` must live for the process and `tmpl` be valid.
pub(super) unsafe fn spawn_worker(vm: *mut Vm, tmpl: *const Cpu) -> i32 {
    // SAFETY: per the contract; the record is handed to the new thread.
    unsafe {
        crate::jit::jit_thread_appears(vm);
        let w: *mut OcerzWorker = libc::calloc(1, size_of::<OcerzWorker>()).cast();
        if w.is_null() {
            return -1;
        }
        (*w).vm = vm;
        core::ptr::copy_nonoverlapping(tmpl, &raw mut (*w).cpu, 1);
        cpu_fresh_thread_state(&raw mut (*w).cpu);
        (*w).counts_wq = 1;
        (*w).cpu.ras_top = 0;
        (*w).cpu.ras = core::mem::zeroed();
        if !spawn_thread(worker_entry, w.cast(), 16 << 20) {
            libc::free(w.cast());
            return -1;
        }
        crate::vm::unstick_start();
    }
    0
}

/// Port of C `ocerz_fork_prepare` (src/syscall.c:1694).
pub(super) extern "C" fn fork_prepare() {
    crate::mem::init_gate_prefork();
    crate::vm::vm_atfork_prepare();
    crate::util::mutex_lock(&G_WL_LOCK);
    crate::jit::jit_prefork();
    crate::mem::mem_prefork();
    crate::cache::cache_prefork();
}

/// Port of C `ocerz_fork_parent` (src/syscall.c:1704).
pub(super) extern "C" fn fork_parent() {
    crate::mem::mem_postfork();
    crate::jit::jit_postfork();
    crate::util::mutex_unlock(&G_WL_LOCK);
    crate::vm::vm_atfork_parent();
    crate::mem::init_gate_postfork_parent();
    crate::cache::cache_postfork();
}

/// Port of C `ocerz_fork_child` (src/syscall.c:1714).
pub(super) extern "C" fn fork_child() {
    crate::cpu::hwtso_postfork_child();
    crate::mem::mem_pin_refresh();
    crate::mem::mem_postfork();
    crate::jit::jit_postfork();
    crate::jit::jit_postfork_child();
    crate::bridge::bridge_postfork_child();
    crate::tcache::tcache_child();
    crate::abi::abi_postfork_child();
    crate::apidb::apidb_postfork_child();
    crate::vdylib::vdylib_postfork_child();
    // SAFETY: the child is single-threaded here and holds G_WL_LOCK from fork_prepare.
    unsafe { *G_ACTIVE_WL.get() = [0; 128] };
    crate::util::mutex_unlock(&G_WL_LOCK);
    crate::vm::vm_atfork_child();
    G_WQ_RUNNING.store(0, Ordering::SeqCst);
    crate::mem::init_gate_postfork_child();
    crate::cache::cache_postfork();
}

/// C `static pthread_once_t g_fork_atfork_once` (src/syscall.c:1734).
pub(super) static G_FORK_ATFORK_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// C `static int g_fork_atfork_error` (src/syscall.c:1735).
pub(super) static G_FORK_ATFORK_ERROR: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_fork_register_atfork` (src/syscall.c:1737).
pub(super) extern "C" fn fork_register_atfork() {
    // SAFETY: pthread_atfork(3) with handlers of this module.
    let e = unsafe { libc::pthread_atfork(Some(fork_prepare), Some(fork_parent), Some(fork_child)) };
    G_FORK_ATFORK_ERROR.store(e, Ordering::Relaxed);
}

/// Port of C `ocerz_fork_register` (src/syscall.c:1743).
pub fn fork_register() {
    // SAFETY: pthread_once(3) on a static once.
    unsafe { libc::pthread_once(G_FORK_ATFORK_ONCE.get(), Some(fork_register_atfork)) };
}

/// Port of C `guest_fork_apply` (src/syscall.c:1748): fork(2) for the guest; 0 or an errno.
///
/// # Safety
///
/// `vm` must be valid and `out` writable.
pub(super) unsafe fn guest_fork_apply(vm: *mut Vm, out: *mut i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        crate::jit::jit_fork_appears(vm);
        let once_error = libc::pthread_once(G_FORK_ATFORK_ONCE.get(), Some(fork_register_atfork));
        let ae = G_FORK_ATFORK_ERROR.load(Ordering::Relaxed);
        if once_error != 0 || ae != 0 {
            return if once_error != 0 { once_error } else { ae };
        }
        let pid = libc::fork();
        if pid == 0 && getenv_set(c"OCERZ_HOSTMASKLOG") {
            let mut hm: libc::sigset_t = core::mem::zeroed();
            let mut hv = 0u32;
            if libc::pthread_sigmask(libc::SIG_BLOCK, core::ptr::null(), &raw mut hm) == 0 {
                for sg in 1..32 {
                    if libc::sigismember(&raw const hm, sg) != 0 {
                        hv |= 1 << sg;
                    }
                }
            }
            diag!(
                "ocerz: HOSTMASK-FORKCHILD[{}] mask={}\n",
                libc::getpid(),
                Hx(u64::from(hv))
            );
        }
        if pid < 0 {
            return errno();
        }
        *out = pid;
    }
    0
}

/// Port of C `sys_fork` (src/syscall.c:1769).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn sys_fork(vm: *mut Vm, cpu: *mut Cpu, _a: &[u64; 8]) -> i32 {
    let mut pid = 0;
    // SAFETY: per the contract.
    unsafe {
        let e = guest_fork_apply(vm, &raw mut pid);
        if e != 0 {
            ret_err(cpu, e as u64);
        } else if pid == 0 {
            ret_ok2(cpu, 0, 1);
        } else {
            ret_ok2(cpu, pid as u64, 0);
        }
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `ocerz_guest_fork` (src/syscall.c:1786).
///
/// # Safety
///
/// `vm` valid and `pid_out` writable.
pub unsafe fn guest_fork(vm: *mut Vm, _cpu: *mut Cpu, pid_out: *mut i32) -> i32 {
    let mut pid = 0;
    // SAFETY: per the contract.
    unsafe {
        let e = guest_fork_apply(vm, &raw mut pid);
        if e == 0 {
            *pid_out = pid;
        }
        e
    }
}

/// Port of C `ocerz_self_path` (src/syscall.c:1796): the ocerz executable's path, or null.
///
/// # Safety
///
/// The result lives for the process.
pub(super) unsafe fn self_path() -> *const c_char {
    // SAFETY: the buffer is filled once, by the first caller, as in C.
    unsafe {
        let buf = &mut *SELF_PATH.get();
        if buf[0] == 0 {
            let mut sz = buf.len() as u32;
            if _NSGetExecutablePath(buf.as_mut_ptr(), &raw mut sz) != 0 {
                buf[0] = 0;
            }
        }
        if buf[0] != 0 { buf.as_ptr() } else { core::ptr::null() }
    }
}

/// Port of C `env_inject_lowbase` (src/syscall.c:1807): the variables a guest child needs to lay its memory out
/// as this process did, appended to `henv[..m]`; the new count.
///
/// # Safety
///
/// `henv` must hold `cap` slots, the first `m` C strings.
pub(super) unsafe fn env_inject_lowbase(henv: *mut *mut c_char, mut m: i32, cap: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (mut have_low, mut have_top, mut have_nano, mut have_mode) = (false, false, false, false);
        for i in 0..m as usize {
            let e = cstr_bytes(*henv.add(i));
            have_low |= e.starts_with(b"OCERZ_LOWBASE=");
            have_top |= e.starts_with(b"OCERZ_TOPBASE=");
            have_nano |= e.starts_with(b"MallocNanoZone=");
            have_mode |= e.starts_with(b"OCERZ_MODE=");
        }
        if !have_nano && m < cap {
            *henv.add(m as usize) = c"MallocNanoZone=0".as_ptr().cast_mut();
            m += 1;
        }
        if crate::globals::MODE.load(Ordering::Relaxed) == crate::mode::MODE_NATIVE as i32 && !have_mode && m < cap {
            *henv.add(m as usize) = c"OCERZ_MODE=native".as_ptr().cast_mut();
            m += 1;
        }
        let low = crate::mem::LOW_BASE.load(Ordering::Relaxed);
        if low == 0 {
            return m;
        }
        if !have_low && m < cap {
            let kv = &mut *LOWBASE_KV.get();
            crate::util::cbuf_set(kv, format!("OCERZ_LOWBASE={}", Hx(low)).as_bytes());
            *henv.add(m as usize) = kv.as_mut_ptr();
            m += 1;
        }
        if !have_top && m < cap {
            let kv = &mut *TOPBASE_KV.get();
            crate::util::cbuf_set(
                kv,
                format!("OCERZ_TOPBASE={}", Hx(crate::mem::TOP_BASE.load(Ordering::Relaxed))).as_bytes(),
            );
            *henv.add(m as usize) = kv.as_mut_ptr();
            m += 1;
        }
        m
    }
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

/// Port of C `spawn_guest_path` (src/syscall.c:1846): a guest path string, or null when it has no NUL within
/// PATH_MAX bytes.
///
/// # Safety
///
/// `g` must be mapped guest memory.
pub(super) unsafe fn spawn_guest_path(g: u64) -> *const c_char {
    // SAFETY: per the contract.
    unsafe {
        let p = crate::mem::ocerz_g2h(g).cast::<c_char>();
        if libc::memchr(p.cast(), 0, libc::PATH_MAX as usize).is_null() {
            core::ptr::null()
        } else {
            p
        }
    }
}

/// Port of C `spawn_attr_sanitized` (src/syscall.c:1852): a spawn attribute from the guest's flags, default set,
/// mask and process group, with ocerz's own fault and wakeup signals left unblocked in the child.
///
/// # Safety
///
/// `at` must be writable and `def` valid.
pub(super) unsafe fn spawn_attr_sanitized(
    at: *mut *mut c_void,
    flags: i16,
    def: *const libc::sigset_t,
    mut mask: libc::sigset_t,
    pgroup: i32,
) {
    // SAFETY: per the contract.
    unsafe {
        for sig in [
            libc::SIGSEGV,
            libc::SIGBUS,
            libc::SIGILL,
            libc::SIGTRAP,
            libc::SIGFPE,
            libc::SIGUSR1,
            libc::SIGEMT,
        ] {
            libc::sigdelset(&raw mut mask, sig);
        }
        libc::posix_spawnattr_init(at);
        libc::posix_spawnattr_setflags(at, flags & SPAWN_FLAGS_PUBLIC);
        libc::posix_spawnattr_setsigdefault(at, def);
        libc::posix_spawnattr_setsigmask(at, &raw const mask);
        libc::posix_spawnattr_setpgroup(at, pgroup);
    }
}

/// Port of C `spawn_guest_args` (src/syscall.c:1865): the guest's posix_spawn attribute and file actions (as
/// libsystem_kernel lays them out for the trap) rebuilt as host objects; 0 or an errno.
///
/// # Safety
///
/// The out pointers must be writable; `adesc` null or mapped guest memory.
pub(super) unsafe fn spawn_guest_args(
    adesc: u64,
    at: *mut *mut c_void,
    have_at: *mut i32,
    fa: *mut *mut c_void,
    have_fa: *mut i32,
) -> i32 {
    use crate::mem::ld;
    static ADD_FILEPORT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    static ADD_CHDIR: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    static ADD_FCHDIR: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    // SAFETY: per the contract; the guest's descriptor is read through the guest-memory helpers.
    unsafe {
        *have_at = 0;
        *have_fa = 0;
        if adesc == 0 {
            return 0;
        }
        let (attr_size, attrp) = (ld(adesc, 8), ld(adesc + 8, 8));
        let (fa_size, fap) = (ld(adesc + 16, 8), ld(adesc + 24, 8));
        if attrp != 0 && attr_size >= 16 {
            let def = ld(attrp + 4, 4) as libc::sigset_t;
            let mask = ld(attrp + 8, 4) as libc::sigset_t;
            spawn_attr_sanitized(at, ld(attrp, 2) as i16, &raw const def, mask, ld(attrp + 12, 4) as i32);
            *have_at = 1;
        }
        if fap == 0 || fa_size < 8 {
            return 0;
        }
        let count = ld(fap + 4, 4) as u32;
        if 8 + u64::from(count) * PSFA_STRIDE > fa_size {
            return libc::EINVAL;
        }
        libc::posix_spawn_file_actions_init(fa);
        *have_fa = 1;
        for i in 0..u64::from(count) {
            let act = fap + 8 + i * PSFA_STRIDE;
            let (ty, fd, arg) = (ld(act, 4) as i32, ld(act + 4, 4) as i32, ld(act + 8, 4) as i32);
            let rc = match i64::from(ty) {
                PSFA_OPEN => {
                    let path = spawn_guest_path(act + 14);
                    if path.is_null() {
                        libc::EINVAL
                    } else {
                        libc::posix_spawn_file_actions_addopen(fa, fd, path, arg, ld(act + 12, 2) as libc::mode_t)
                    }
                }
                PSFA_CLOSE => libc::posix_spawn_file_actions_addclose(fa, fd),
                PSFA_DUP2 => libc::posix_spawn_file_actions_adddup2(fa, fd, arg),
                PSFA_INHERIT => posix_spawn_file_actions_addinherit_np(fa, fd),
                PSFA_FILEPORT_DUP2 => {
                    let f = dlsym_once(&ADD_FILEPORT, c"posix_spawn_file_actions_add_fileportdup2_np");
                    if f == 0 {
                        libc::ENOTSUP
                    } else {
                        let f: unsafe extern "C" fn(*mut *mut c_void, u32, i32) -> i32 = core::mem::transmute(f);
                        f(fa, fd as u32, arg)
                    }
                }
                PSFA_CHDIR | PSFA_FCHDIR => {
                    let add_chdir = dlsym_once(&ADD_CHDIR, c"posix_spawn_file_actions_addchdir_np");
                    let add_fchdir = dlsym_once(&ADD_FCHDIR, c"posix_spawn_file_actions_addfchdir_np");
                    if i64::from(ty) == PSFA_FCHDIR {
                        if add_fchdir == 0 {
                            libc::ENOTSUP
                        } else {
                            let f: unsafe extern "C" fn(*mut *mut c_void, i32) -> i32 =
                                core::mem::transmute(add_fchdir);
                            f(fa, fd)
                        }
                    } else {
                        let path = spawn_guest_path(act + 8);
                        if path.is_null() {
                            libc::EINVAL
                        } else if add_chdir == 0 {
                            libc::ENOTSUP
                        } else {
                            let f: unsafe extern "C" fn(*mut *mut c_void, *const c_char) -> i32 =
                                core::mem::transmute(add_chdir);
                            f(fa, path)
                        }
                    }
                }
                _ => {
                    diag!("ocerz: posix_spawn: skipping unknown file action {}\n", ty);
                    0
                }
            };
            if rc != 0 {
                return rc;
            }
        }
    }
    0
}

/// Port of C `file_has_slice` (src/syscall.c:1944): whether a Mach-O (thin or fat) has code for `cputype`.
///
/// # Safety
///
/// `path` must be a C string.
pub(super) unsafe fn file_has_slice(path: *const c_char, cputype: u32) -> i32 {
    let mut h = [0u8; 4096];
    // SAFETY: per the contract; read(2) into a local buffer.
    let n = unsafe {
        let fd = libc::open(path, libc::O_RDONLY);
        if fd < 0 {
            return 0;
        }
        let n = libc::read(fd, h.as_mut_ptr().cast(), h.len());
        libc::close(fd);
        n
    };
    if n < 8 {
        return 0;
    }
    let n = n as usize;
    let be = |o: usize| u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    let m = be(0);
    if m == 0xcafe_babe || m == 0xcafe_babf {
        let nf = be(4);
        let esz = if m == 0xcafe_babf { 32 } else { 20 };
        let mut off = 8;
        let mut i = 0;
        while i < nf && off + esz <= n {
            if be(off) == cputype {
                return 1;
            }
            i += 1;
            off += esz;
        }
        return 0;
    }
    if m == 0xcffa_edfe {
        return i32::from(u32::from_le_bytes([h[4], h[5], h[6], h[7]]) == cputype);
    }
    0
}

/// Port of C `file_has_x86_slice` (src/syscall.c:1970).
///
/// # Safety
///
/// `path` must be a C string.
pub(super) unsafe fn file_has_x86_slice(path: *const c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe { file_has_slice(path, 0x0100_0007) }
}

/// Port of C `file_links_xcselect` (src/syscall.c:1975): whether a binary names libxcselect.
///
/// # Safety
///
/// `path` must be a C string.
pub(super) unsafe fn file_links_xcselect(path: *const c_char) -> i32 {
    const WANT: &[u8] = b"/usr/lib/libxcselect.dylib";
    // SAFETY: per the contract; the file is mapped read-only for the search.
    unsafe {
        let fd = libc::open(path, libc::O_RDONLY | libc::O_CLOEXEC);
        if fd < 0 {
            return 0;
        }
        let mut st: libc::stat = core::mem::zeroed();
        let mut found = 0;
        if libc::fstat(fd, &raw mut st) == 0 && st.st_size > 0 && st.st_size <= 8 << 20 {
            let len = st.st_size as usize;
            let map = libc::mmap(core::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, fd, 0);
            if map != libc::MAP_FAILED {
                let b = core::slice::from_raw_parts(map.cast::<u8>(), len);
                found = i32::from(b.windows(WANT.len()).any(|w| w == WANT));
                libc::munmap(map, len);
            }
        }
        libc::close(fd);
        found
    }
}

/// Port of C `guest_child_runs_native` (src/syscall.c:1994): whether a spawned binary runs as itself rather than
/// under ocerz (see the module notes).
///
/// # Safety
///
/// `path` must be null or a C string.
pub(super) unsafe fn guest_child_runs_native(path: *const c_char) -> i32 {
    const ROOTS: [&[u8]; 5] = [b"/usr/", b"/bin/", b"/sbin/", b"/System/", b"/Library/Apple/"];
    const LAUNCHERS: [&[u8]; 20] = [
        b"sh",
        b"bash",
        b"zsh",
        b"dash",
        b"ksh",
        b"csh",
        b"tcsh",
        b"env",
        b"xargs",
        b"nohup",
        b"nice",
        b"time",
        b"script",
        b"sudo",
        b"arch",
        b"caffeinate",
        b"perl",
        b"python3",
        b"ruby",
        b"osascript",
    ];
    if env_set!(c"OCERZ_NO_NATIVE_CHILDREN") || path.is_null() {
        return 0;
    }
    let mut real = [0 as c_char; libc::PATH_MAX as usize];
    // SAFETY: per the contract; realpath(3) into a PATH_MAX buffer.
    unsafe {
        if libc::realpath(path, real.as_mut_ptr()).is_null() {
            return 0;
        }
        let rp = real.as_ptr();
        if file_has_x86_slice(rp) == 0 && file_has_slice(rp, 0x0100_000c) != 0 {
            return 1;
        }
        let r = crate::util::cbuf(&real);
        if r.starts_with(b"/usr/local/") {
            return 0;
        }
        if !ROOTS.iter().any(|root| r.starts_with(root)) {
            return 0;
        }
        if file_has_slice(rp, 0x0100_000c) != 0 && file_links_xcselect(rp) != 0 {
            return 1;
        }
        if crate::globals::MODE.load(Ordering::Relaxed) != crate::mode::MODE_NATIVE as i32 {
            return 0;
        }
        let leaf = r.rsplit(|&c| c == b'/').next().unwrap_or(r);
        if LAUNCHERS.contains(&leaf) {
            return 0;
        }
        file_has_slice(rp, 0x0100_000c)
    }
}

/// Port of C `extract_plist_path` (src/syscall.c:2030): the quoted `.plist` path in a shell command.
///
/// # Safety
///
/// `cmd` must be a C string and `out` hold `outsz` bytes.
pub(super) unsafe fn extract_plist_path(cmd: *const c_char, out: *mut c_char, outsz: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let c = cstr_bytes(cmd);
        let Some(dot) = c.windows(6).position(|w| w == b".plist") else {
            return 0;
        };
        let end = dot + 6;
        let Some(q) = (1..=dot).rev().find(|&i| c[i - 1] == b'\'' || c[i - 1] == b'"') else {
            return 0;
        };
        let len = end - q;
        if len == 0 || len >= outsz {
            return 0;
        }
        core::ptr::copy_nonoverlapping(c[q..].as_ptr().cast::<c_char>(), out, len);
        *out.add(len) = 0;
    }
    1
}

/// Port of C `launchctl_enable_label` (src/syscall.c:2046): `launchctl enable gui/<uid>/<label>`.
///
/// # Safety
///
/// `label` must be null or a C string.
pub(super) unsafe fn launchctl_enable_label(label: *const c_char) {
    // SAFETY: per the contract.
    unsafe {
        if label.is_null() || *label == 0 {
            return;
        }
        let target = crate::util::to_cstring(format!("gui/{}/{}", libc::getuid(), cs(label)).as_bytes());
        let argv = [
            c"launchctl".as_ptr().cast_mut(),
            c"enable".as_ptr().cast_mut(),
            target.as_ptr().cast_mut(),
            core::ptr::null_mut(),
        ];
        spawn_wait(c"/bin/launchctl", &argv, core::ptr::null());
    }
}

/// Port of C `plistbuddy` (src/syscall.c:2062): runs `PlistBuddy -c cmd path`; with `out`, its first output
/// line is stored there.  1 on success.
///
/// # Safety
///
/// `path` and `cmd` must be C strings; `out` null or `outsz` bytes.
pub(super) unsafe fn plistbuddy(path: *const c_char, cmd: *const c_char, out: *mut c_char, outsz: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut tmpl = *b"/tmp/ocerz_plb.XXXXXX\0";
        let mut fd = -1;
        if !out.is_null() {
            fd = libc::mkstemp(tmpl.as_mut_ptr().cast());
            if fd < 0 {
                return 0;
            }
        }
        let argv = [
            c"PlistBuddy".as_ptr().cast_mut(),
            c"-c".as_ptr().cast_mut(),
            cmd.cast_mut(),
            path.cast_mut(),
            core::ptr::null_mut(),
        ];
        let mut fa: libc::posix_spawn_file_actions_t = core::ptr::null_mut();
        let have_fa = fd >= 0;
        if have_fa {
            libc::posix_spawn_file_actions_init(&raw mut fa);
            libc::posix_spawn_file_actions_adddup2(&raw mut fa, fd, 1);
        }
        let status = spawn_wait(
            c"/usr/libexec/PlistBuddy",
            &argv,
            if have_fa { &raw const fa } else { core::ptr::null() },
        );
        if have_fa {
            libc::posix_spawn_file_actions_destroy(&raw mut fa);
        }
        if fd >= 0 {
            libc::close(fd);
        }
        let Some(status) = status else {
            if fd >= 0 {
                libc::unlink(tmpl.as_ptr().cast());
            }
            return 0;
        };
        let mut ok = libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
        if fd >= 0 {
            if ok {
                let r = libc::open(tmpl.as_ptr().cast(), libc::O_RDONLY);
                if r >= 0 {
                    let n = libc::read(r, out.cast(), outsz - 1);
                    libc::close(r);
                    if n > 0 {
                        *out.add(n as usize) = 0;
                        let nl = libc::strchr(out, b'\n' as i32);
                        if !nl.is_null() {
                            *nl = 0;
                        }
                    } else {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
            }
            libc::unlink(tmpl.as_ptr().cast());
        }
        i32::from(ok)
    }
}

/// Port of C `file_contains` (src/syscall.c:2120): whether a file of at most 1 MB holds `needle`.
///
/// # Safety
///
/// `path` and `needle` must be C strings.
pub(super) unsafe fn file_contains(path: *const c_char, needle: *const c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let fd = libc::open(path, libc::O_RDONLY);
        if fd < 0 {
            return 0;
        }
        let mut st: libc::stat = core::mem::zeroed();
        if libc::fstat(fd, &raw mut st) != 0 || st.st_size <= 0 || st.st_size > 1 << 20 {
            libc::close(fd);
            return 0;
        }
        let mut buf = vec![0u8; st.st_size as usize];
        let n = libc::read(fd, buf.as_mut_ptr().cast(), buf.len());
        libc::close(fd);
        let nd = cstr_bytes(needle);
        i32::from(n > 0 && (nd.is_empty() || buf[..n as usize].windows(nd.len()).any(|w| w == nd)))
    }
}

/// Port of C `launchd_plist_mode` (src/syscall.c:2142): the plist's OCERZ_MODE made to match this process's.
///
/// # Safety
///
/// `path` must be a C string.
pub(super) unsafe fn launchd_plist_mode(path: *const c_char) {
    let mut cur = [0 as c_char; 64];
    // SAFETY: per the contract.
    unsafe {
        let has = plb(
            path,
            "Print :EnvironmentVariables:OCERZ_MODE",
            cur.as_mut_ptr(),
            cur.len(),
        ) && cur[0] != 0;
        if crate::globals::MODE.load(Ordering::Relaxed) != crate::mode::MODE_NATIVE as i32 {
            if has {
                plb(
                    path,
                    "Delete :EnvironmentVariables:OCERZ_MODE",
                    core::ptr::null_mut(),
                    0,
                );
            }
            return;
        }
        if has && crate::util::cbuf(&cur) == b"native" {
            return;
        }
        plb(path, "Add :EnvironmentVariables dict", core::ptr::null_mut(), 0);
        if !plb(
            path,
            "Add :EnvironmentVariables:OCERZ_MODE string native",
            core::ptr::null_mut(),
            0,
        ) {
            plb(
                path,
                "Set :EnvironmentVariables:OCERZ_MODE native",
                core::ptr::null_mut(),
                0,
            );
        }
    }
}

/// Port of C `rewrite_launchd_plist_for_ocerz` (src/syscall.c:2158): a Steam launchd job made to start its
/// x86-64 program under this ocerz.
///
/// # Safety
///
/// `path` and `self_` must be C strings.
pub(super) unsafe fn rewrite_launchd_plist_for_ocerz(path: *const c_char, self_: *const c_char) {
    let null = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        let mut label = [0 as c_char; 256];
        if plb(path, "Print :Label", label.as_mut_ptr(), label.len()) {
            launchctl_enable_label(label.as_ptr());
        }
        if file_contains(path, self_) != 0 {
            launchd_plist_mode(path);
            return;
        }
        let mut exe = [0 as c_char; 1024];
        let had_args = plb(path, "Print :ProgramArguments:0", exe.as_mut_ptr(), exe.len()) && exe[0] != 0;
        if !had_args && (!plb(path, "Print :Program", exe.as_mut_ptr(), exe.len()) || exe[0] == 0) {
            return;
        }
        if libc::strcmp(exe.as_ptr(), self_) == 0 || file_has_x86_slice(exe.as_ptr()) == 0 {
            return;
        }
        let me = cs(self_);
        let exe_s = String::from_utf8_lossy(crate::util::cbuf(&exe)).into_owned();
        if !had_args {
            plb(path, "Delete :ProgramArguments", null, 0);
            if !plb(path, "Add :ProgramArguments array", null, 0) {
                return;
            }
        }
        if !plb(path, &format!("Add :ProgramArguments:0 string {me}"), null, 0) {
            return;
        }
        if !had_args {
            plb(path, &format!("Add :ProgramArguments:1 string {exe_s}"), null, 0);
        }
        plb(path, &format!("Add :Program string {me}"), null, 0);
        plb(path, &format!("Set :Program {me}"), null, 0);
        launchd_plist_mode(path);
        if getenv_set(c"OCERZ_IPCLOG") {
            plb(path, "Add :StandardErrorPath string /tmp/ocerz_ipcserver.err", null, 0);
            plb(path, "Set :StandardErrorPath /tmp/ocerz_ipcserver.err", null, 0);
            plb(path, "Add :StandardOutPath string /tmp/ocerz_ipcserver.err", null, 0);
            plb(path, "Set :StandardOutPath /tmp/ocerz_ipcserver.err", null, 0);
        }
    }
}

/// Port of C `spawn_rewrite_launchd` (src/syscall.c:2199).
///
/// # Safety
///
/// `hargv` must hold `n` entries, each null or a C string.
pub(super) unsafe fn spawn_rewrite_launchd(hargv: *const *mut c_char, n: i32, self_: *const c_char) {
    // SAFETY: per the contract.
    unsafe {
        for k in 0..n.max(0) as usize {
            let a = *hargv.add(k);
            if a.is_null() {
                continue;
            }
            let ab = cstr_bytes(a);
            let has = |s: &[u8]| ab.windows(s.len()).any(|w| w == s);
            if !has(b"launchctl") || !has(b".plist") {
                continue;
            }
            let mut pp = [0 as c_char; 1200];
            if extract_plist_path(a, pp.as_mut_ptr(), pp.len()) != 0
                && crate::util::cbuf(&pp).windows(19).any(|w| w == b"valvesoftware.steam")
            {
                rewrite_launchd_plist_for_ocerz(pp.as_ptr(), self_);
            }
        }
    }
}

/// Port of C `spawn_mock_keychain` (src/syscall.c:2211): `--use-mock-keychain` inserted before a Steam Helper's
/// arguments; the new count.
///
/// # Safety
///
/// `hargv` must hold at least `n + 1` slots.
pub(super) unsafe fn spawn_mock_keychain(hargv: *mut *mut c_char, n: i32, at: i32, gpath: *const c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let g = cstr_bytes(gpath);
        let base = g.rsplit(|&c| c == b'/').next().unwrap_or(g);
        if base != b"Steam Helper" || getenv_set(c"OCERZ_NO_MOCK_KEYCHAIN") || n >= 259 || at > n {
            return n;
        }
        for k in at..n {
            let a = *hargv.add(k as usize);
            if !a.is_null() {
                let ab = cstr_bytes(a);
                if ab == b"--use-mock-keychain" || ab.starts_with(b"--type=crashpad-handler") {
                    return n;
                }
            }
        }
        core::ptr::copy(hargv.add(at as usize), hargv.add(at as usize + 1), (n - at) as usize);
        *hargv.add(at as usize) = c"--use-mock-keychain".as_ptr().cast_mut();
        n + 1
    }
}

/// Port of C `shebang_split` (src/syscall.c:2226): a script's `#!` line split into interpreter and one argument,
/// both pointing into `line`.
///
/// # Safety
///
/// `path` must be a C string, `line` hold `cap` bytes, the out pointers writable.
pub(super) unsafe fn shebang_split(
    path: *const c_char,
    line: *mut c_char,
    cap: usize,
    interp: *mut *const c_char,
    arg: *mut *const c_char,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        *interp = core::ptr::null();
        *arg = core::ptr::null();
        let fd = libc::open(path, libc::O_RDONLY);
        if fd < 0 {
            return 0;
        }
        let n = libc::read(fd, line.cast(), cap - 1);
        libc::close(fd);
        if n < 2 || *line != b'#' as c_char || *line.add(1) != b'!' as c_char {
            return 0;
        }
        *line.add(n as usize) = 0;
        let nl = libc::strchr(line, b'\n' as i32);
        if !nl.is_null() {
            *nl = 0;
        }
        let blank = |p: *const c_char| *p == b' ' as c_char || *p == b'\t' as c_char;
        let mut p = line.add(2);
        while blank(p) {
            p = p.add(1);
        }
        if *p == 0 {
            return 0;
        }
        *interp = p;
        while *p != 0 && !blank(p) {
            p = p.add(1);
        }
        if *p != 0 {
            *p = 0;
            p = p.add(1);
            while blank(p) {
                p = p.add(1);
            }
            if *p != 0 {
                *arg = p;
            }
        }
    }
    1
}

/// Port of C `guest_child_argv` (src/syscall.c:2260): the host argv that runs a guest binary (or the
/// interpreter of a guest script) under this ocerz.
///
/// # Safety
///
/// `hargv` must hold `cap` slots; `argv` null or a NULL-terminated vector; `shline` `shcap` bytes.
pub(super) unsafe fn guest_child_argv(
    hargv: *mut *mut c_char,
    cap: i32,
    self_: *const c_char,
    path: *const c_char,
    argv: *const *mut c_char,
    shline: *mut c_char,
    shcap: usize,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut n = 0usize;
        macro_rules! push {
            ($p:expr) => {{
                *hargv.add(n) = ($p) as *mut c_char;
                n += 1;
            }};
        }
        push!(self_);
        push!(c"-path".as_ptr());
        let (mut interp, mut iarg) = (core::ptr::null(), core::ptr::null());
        let cap = cap as usize;
        if shebang_split(path, shline, shcap, &raw mut interp, &raw mut iarg) != 0 {
            push!(interp);
            push!(c"--".as_ptr());
            push!(interp);
            if !iarg.is_null() {
                push!(iarg);
            }
            push!(path);
            if !argv.is_null() && !(*argv).is_null() {
                let mut k = 1;
                while !(*argv.add(k)).is_null() && n < cap - 2 {
                    push!(*argv.add(k));
                    k += 1;
                }
            }
        } else {
            push!(path);
            push!(c"--".as_ptr());
            let first = n;
            if !argv.is_null() {
                let mut k = 0;
                while !(*argv.add(k)).is_null() && n < cap - 2 {
                    push!(*argv.add(k));
                    k += 1;
                }
            }
            if n == first {
                push!(path);
            }
            n = spawn_mock_keychain(hargv, n as i32, first as i32 + 1, path) as usize;
        }
        *hargv.add(n) = core::ptr::null_mut();
        n as i32
    }
}

/// Port of C `guest_child_env` (src/syscall.c:2290).
///
/// # Safety
///
/// `henv` must hold `cap` slots; `envp` null or a NULL-terminated vector.
pub(super) unsafe fn guest_child_env(henv: *mut *mut c_char, cap: i32, envp: *const *mut c_char) {
    // SAFETY: per the contract.
    unsafe {
        let mut m = 0;
        if !envp.is_null() {
            while !(*envp.add(m as usize)).is_null() && m < cap - 2 {
                *henv.add(m as usize) = *envp.add(m as usize);
                m += 1;
            }
        }
        m = env_inject_lowbase(henv, m, cap - 2);
        *henv.add(m as usize) = core::ptr::null_mut();
    }
}

/// Port of C `guest_child_profile` (src/syscall.c:2299).
///
/// # Safety
///
/// `path` must be a C string.
pub(super) unsafe fn guest_child_profile(path: *const c_char) {
    let mut abspath = [0 as c_char; libc::PATH_MAX as usize];
    // SAFETY: per the contract.
    unsafe {
        let p = if libc::realpath(path, abspath.as_mut_ptr()).is_null() {
            path
        } else {
            abspath.as_ptr()
        };
        crate::tcache::tcache_profile_exec(p);
    }
}

/// Port of C `guest_vector` (src/syscall.c:2305): a guest string vector as host pointers, NULL-terminated.
///
/// # Safety
///
/// `out` must hold `cap` slots; `gv` null or mapped guest memory.
pub(super) unsafe fn guest_vector(gv: u64, out: *mut *mut c_char, cap: i32) -> i32 {
    let mut n = 0;
    let mut at = gv;
    // SAFETY: per the contract.
    unsafe {
        while gv != 0 && n < cap - 1 {
            let p = crate::mem::ld(at, 8);
            if p == 0 {
                break;
            }
            *out.add(n as usize) = crate::mem::ocerz_g2h(p).cast();
            n += 1;
            at += 8;
        }
        *out.add(n as usize) = core::ptr::null_mut();
    }
    n
}

/// C `GUEST_ARGV_MAX` (src/syscall.c:2315).
pub(super) const GUEST_ARGV_MAX: u64 = 256u64;

/// C `GUEST_ENV_MAX` (src/syscall.c:2316).
pub(super) const GUEST_ENV_MAX: u64 = 512u64;

/// Port of C `guest_spawn_apply` (src/syscall.c:2318): posix_spawn for the guest; 0 or an errno.
///
/// # Safety
///
/// `vm` valid, `pid` writable, the rest null or valid as posix_spawn takes them.
pub(super) unsafe fn guest_spawn_apply(
    vm: *mut Vm,
    pid: *mut i32,
    path: *const c_char,
    fa: *const *mut c_void,
    at: *const *mut c_void,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let self_ = self_path();
        if self_.is_null() || path.is_null() {
            return libc::EINVAL;
        }
        if libc::access(path, libc::X_OK) != 0 {
            return errno();
        }
        if guest_child_runs_native(path) != 0 {
            let mut count = 0;
            while !argv.is_null() && !(*argv.add(count)).is_null() {
                count += 1;
            }
            spawn_rewrite_launchd(argv, count as i32, self_);
            return libc::posix_spawn(pid, path, fa, at, argv.cast(), envp.cast());
        }
        const AC: usize = GUEST_ARGV_MAX as usize + 12;
        const EC: usize = GUEST_ENV_MAX as usize + 8;
        let mut hargv = [core::ptr::null_mut::<c_char>(); AC];
        let mut shline = [0 as c_char; 1024];
        let n = guest_child_argv(
            hargv.as_mut_ptr(),
            AC as i32,
            self_,
            path,
            argv,
            shline.as_mut_ptr(),
            shline.len(),
        );
        spawn_rewrite_launchd(hargv.as_ptr(), n, self_);
        let mut henv = [core::ptr::null_mut::<c_char>(); EC];
        guest_child_env(henv.as_mut_ptr(), EC as i32, envp);
        crate::jit::jit_thread_appears(vm);
        guest_child_profile(path);
        let mut sf: i16 = 0;
        if !at.is_null()
            && libc::posix_spawnattr_getflags(at, &raw mut sf) == 0
            && sf & libc::POSIX_SPAWN_SETEXEC as i16 != 0
        {
            crate::tcache::tcache_flush();
        }
        libc::posix_spawn(pid, self_, fa, at, hargv.as_ptr().cast(), henv.as_ptr().cast())
    }
}

/// Port of C `guest_exec_apply` (src/syscall.c:2348): execve for the guest; returns only with an errno.
///
/// # Safety
///
/// `path` a C string, `argv` and `envp` NULL-terminated vectors (envp may be null).
pub(super) unsafe fn guest_exec_apply(path: *const c_char, argv: *const *mut c_char, envp: *const *mut c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let self_ = self_path();
        if self_.is_null() || path.is_null() || argv.is_null() {
            return libc::EINVAL;
        }
        if getenv_set(c"OCERZ_HOSTMASKLOG") {
            diag!(
                "ocerz: HOSTMASK-EXEC[{}] mask={} path={}\n",
                libc::getpid(),
                Hx(u64::from(host_mask_bits())),
                cs(path)
            );
        }
        if libc::access(path, libc::X_OK) != 0 {
            return errno();
        }
        if guest_child_runs_native(path) == 0 {
            guest_child_profile(path);
        }
        crate::tcache::tcache_flush();
        if guest_child_runs_native(path) != 0 {
            libc::execve(path, argv.cast(), envp.cast());
            return errno();
        }
        const AC: usize = GUEST_ARGV_MAX as usize + 12;
        const EC: usize = GUEST_ENV_MAX as usize + 8;
        let mut hargv = [core::ptr::null_mut::<c_char>(); AC];
        let mut shline = [0 as c_char; 1024];
        let n = guest_child_argv(
            hargv.as_mut_ptr(),
            AC as i32,
            self_,
            path,
            argv,
            shline.as_mut_ptr(),
            shline.len(),
        );
        let mut henv = [core::ptr::null_mut::<c_char>(); EC];
        guest_child_env(henv.as_mut_ptr(), EC as i32, envp);
        if getenv_set(c"OCERZ_EXECLOG") {
            let mut s = String::from("ocerz: EXECLOG ->");
            for &h in &hargv[..n as usize] {
                s.push(' ');
                s.push_str(&cs(h));
            }
            diag!("{}\n", s);
        }
        libc::execve(self_, hargv.as_ptr().cast(), henv.as_ptr().cast());
        let exec_errno = errno();
        if getenv_set(c"OCERZ_EXECLOG") {
            diag!(
                "ocerz: EXECFAIL[{}] {}: {} ({})\n",
                libc::getpid(),
                cs(self_),
                cs(libc::strerror(exec_errno)),
                exec_errno
            );
        }
        exec_errno
    }
}

/// Port of C `sys_posix_spawn` (src/syscall.c:2387).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn sys_posix_spawn(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if a[1] == 0 {
            ret_err(cpu, libc::EINVAL as u64);
            return crate::interp::STEP_OK as i32;
        }
        let mut argv = [core::ptr::null_mut::<c_char>(); GUEST_ARGV_MAX as usize];
        let mut envp = [core::ptr::null_mut::<c_char>(); GUEST_ENV_MAX as usize];
        guest_vector(a[3], argv.as_mut_ptr(), GUEST_ARGV_MAX as i32);
        guest_vector(a[4], envp.as_mut_ptr(), GUEST_ENV_MAX as i32);
        let mut at: libc::posix_spawnattr_t = core::ptr::null_mut();
        let mut fa: libc::posix_spawn_file_actions_t = core::ptr::null_mut();
        let (mut have_at, mut have_fa) = (0, 0);
        let mut hpid = 0;
        let mut rc = spawn_guest_args(a[2], &raw mut at, &raw mut have_at, &raw mut fa, &raw mut have_fa);
        if rc == 0 {
            rc = guest_spawn_apply(
                vm,
                &raw mut hpid,
                crate::mem::ocerz_g2h(a[1]).cast(),
                if have_fa != 0 { &raw const fa } else { core::ptr::null() },
                if have_at != 0 { &raw const at } else { core::ptr::null() },
                if a[3] != 0 { argv.as_ptr() } else { core::ptr::null() },
                if a[4] != 0 { envp.as_ptr() } else { core::ptr::null() },
            );
        }
        if have_fa != 0 {
            libc::posix_spawn_file_actions_destroy(&raw mut fa);
        }
        if have_at != 0 {
            libc::posix_spawnattr_destroy(&raw mut at);
        }
        if rc != 0 {
            ret_err(cpu, rc as u64);
            return crate::interp::STEP_OK as i32;
        }
        if a[0] != 0 {
            crate::mem::ocerz_st(a[0], 4, u64::from(hpid as u32));
        }
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_execve` (src/syscall.c:2418).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_execve(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if a[0] == 0 || a[1] == 0 {
            ret_err(cpu, libc::EINVAL as u64);
            return crate::interp::STEP_OK as i32;
        }
        let mut argv = [core::ptr::null_mut::<c_char>(); GUEST_ARGV_MAX as usize];
        let mut envp = [core::ptr::null_mut::<c_char>(); GUEST_ENV_MAX as usize];
        guest_vector(a[1], argv.as_mut_ptr(), GUEST_ARGV_MAX as i32);
        guest_vector(a[2], envp.as_mut_ptr(), GUEST_ENV_MAX as i32);
        let e = guest_exec_apply(
            crate::mem::ocerz_g2h(a[0]).cast(),
            argv.as_ptr(),
            if a[2] != 0 { envp.as_ptr() } else { core::ptr::null() },
        );
        ret_err(cpu, e as u64);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `ocerz_guest_execve` (src/syscall.c:2432).
///
/// # Safety
///
/// As `guest_exec_apply`.
pub unsafe fn guest_execve(
    _vm: *mut Vm,
    _cpu: *mut Cpu,
    path: *const c_char,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> i32 {
    // SAFETY: per the contract.
    unsafe { guest_exec_apply(path, argv, envp) }
}

/// Port of C `ocerz_guest_posix_spawn` (src/syscall.c:2440): posix_spawn from a bridged call, whose attribute is
/// a host one, sanitized like the guest's.
///
/// # Safety
///
/// As `guest_spawn_apply`.
pub unsafe fn guest_posix_spawn(
    vm: *mut Vm,
    _cpu: *mut Cpu,
    pid: *mut i32,
    path: *const c_char,
    fa: *const *mut c_void,
    attr: *const *mut c_void,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut at: libc::posix_spawnattr_t = core::ptr::null_mut();
        let mut have_at = false;
        if !attr.is_null() && !(*attr).is_null() {
            let mut flags: i16 = 0;
            let mut def: libc::sigset_t = 0;
            let mut mask: libc::sigset_t = 0;
            let mut pgroup = 0;
            libc::posix_spawnattr_getflags(attr, &raw mut flags);
            libc::posix_spawnattr_getsigdefault(attr, &raw mut def);
            libc::posix_spawnattr_getsigmask(attr, &raw mut mask);
            libc::posix_spawnattr_getpgroup(attr, &raw mut pgroup);
            spawn_attr_sanitized(&raw mut at, flags, &raw const def, mask, pgroup);
            have_at = true;
        }
        let mut hpid = 0;
        let rc = guest_spawn_apply(
            vm,
            &raw mut hpid,
            path,
            if !fa.is_null() && !(*fa).is_null() {
                fa
            } else {
                core::ptr::null()
            },
            if have_at { &raw const at } else { core::ptr::null() },
            argv,
            envp,
        );
        if have_at {
            libc::posix_spawnattr_destroy(&raw mut at);
        }
        if rc == 0 && !pid.is_null() {
            *pid = hpid;
        }
        rc
    }
}

/// C `OCERZ_WQ_GUARD_SIZE` (src/syscall.c:2471).
pub(super) const WQ_GUARD_SIZE: u64 = 0x1000u64;

/// Port of C `async_accept` (src/syscall.c:2475): the host-signal bits a guest mask lets through.
pub(super) fn async_accept(guest_mask: u64) -> u32 {
    !((guest_mask as u32) << 1) & !1
}

/// Port of C `sys_workq_kernreturn` (src/syscall.c:2483).
///
/// # Safety
///
/// `vm` and `cpu` valid.
#[allow(clippy::too_many_lines)]
pub(super) unsafe fn sys_workq_kernreturn(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    use crate::cpu::{R8, R9, RCX, RDI, RDX, RSI, RSP};
    use crate::mem::{ld, ocerz_st as st};
    // SAFETY: per the contract.
    unsafe {
        let op = a[0];
        let c = &mut *cpu;
        if env_set!(c"OCERZ_WQLOG") {
            diag!(
                "WQ cpu#{} op={} a1={} a2={} a3={} hostwq={}\n",
                c.cpu_number as u32,
                Hx(op),
                Hx(a[1]),
                Hx(a[2]),
                Hx(a[3]),
                hostwq_on()
            );
        }
        if op == 0x4 {
            c.wq_returned = 1;
            c.terminated = 1;
            ret_ok(cpu, 0);
            return crate::interp::STEP_OK as i32;
        }
        if op == 0x40 || op == 0x100 {
            let rstride = if env_set!(c"OCERZ_REARM40") {
                0x40
            } else {
                KEVENT_QOS_REARM
            };
            let evp = G_HOSTWQ_TL_EVENTS.get();
            let nvp = G_HOSTWQ_TL_NEVENTS.get();
            if !evp.is_null() && !nvp.is_null() {
                let mut n = (a[2] as i64 as i32).max(0);
                let evcap = G_HOSTWQ_TL_EVCAP.get();
                if env_set!(c"OCERZ_KRLOG") {
                    let mut s = format!(
                        "ocerz: KRET cpu#{} op={} n={} evcap={}{} |",
                        c.cpu_number as u32,
                        Hx(op),
                        n,
                        evcap,
                        if n > evcap { "  **TRUNCATED**" } else { "" }
                    );
                    for i in 0..n.min(8) {
                        let k = a[1] + i as u64 * rstride;
                        let wl = ld(k, 8);
                        s.push_str(&format!(
                            " [{}]{{id={} filt={} fl={} fflags={} dqs+38={}}}{}",
                            i,
                            Hx(wl),
                            ld(k + 0x08, 2) as i16,
                            Hx(ld(k + 0x0a, 2)),
                            Hx(ld(k + 0x18, 4)),
                            Hx(if wl != 0 { ld(wl + 0x38, 8) } else { 0 }),
                            if i >= evcap { "<<DROPPED" } else { "" }
                        ));
                    }
                    diag!("{}\n", s);
                }
                if n > evcap {
                    diag!(
                        "ocerz: BUG: workq_kernreturn re-arm list n={} exceeds kernel buffer capacity {} (op={}) -- \
                         libdispatch's ddi_maxevents contract is broken on this OS build; re-arms are being DROPPED\n",
                        n,
                        evcap,
                        Hx(op)
                    );
                    n = evcap;
                }
                let hbuf = *evp;
                if !hbuf.is_null() && a[1] != 0 {
                    for i in 0..n as u64 {
                        core::ptr::copy_nonoverlapping(
                            crate::mem::ocerz_g2h(a[1] + i * rstride).cast::<u8>(),
                            hbuf.cast::<u8>().add((i * rstride) as usize),
                            rstride as usize,
                        );
                    }
                    kev_timer_to_host(hbuf, n);
                } else {
                    n = 0;
                }
                *nvp = n;
                G_HOSTWQ_TL_EVENTS.set(core::ptr::null_mut());
                G_HOSTWQ_TL_NEVENTS.set(core::ptr::null_mut());
            }
            c.wq_returned = 1;
            c.terminated = 1;
            ret_ok(cpu, 0);
            return crate::interp::STEP_OK as i32;
        }
        // 0x20 asks for threads; 0x30 (REQTHREADS2) is how libdispatch asks for cooperative ones, and dropping it
        // left every Swift task unrun: Hearts of Iron IV's main thread waited forever in NSSpeechSynthesizer's init
        // for one that AXCoreUtilities runs synchronously.
        if op == 0x20 || op == 0x30 {
            if hostwq_on() != 0 {
                hostwq_register(vm);
                let fa = *a;
                let (mut r2, mut err) = (0u64, 0i32);
                let result = crate::sys_raw::host_syscall(368, &fa, &raw mut r2, &raw mut err);
                if err != 0 {
                    ret_err(cpu, i64::from(result as i32) as u64);
                } else {
                    ret_ok(cpu, result);
                }
                return crate::interp::STEP_OK as i32;
            }
            let reqcount = (a[2] as i32).max(1);
            let prio = a[3];
            let cookie = ld(PTHREAD_COOKIE, 8);
            let wqthread_start = G_WQTHREAD_START.load(Ordering::Acquire);
            if wqthread_start == 0 {
                ret_err(cpu, ENOTSUP_V);
                return crate::interp::STEP_OK as i32;
            }
            let running = G_WQ_RUNNING.load(Ordering::SeqCst);
            let mut want = reqcount.min(8);
            if running + want > 32 {
                want = 32 - running;
            }
            for _ in 0..want {
                let region = crate::mem::ocerz_map_anywhere(0x20_0000, libc::PROT_READ | libc::PROT_WRITE);
                if region == 0 {
                    break;
                }
                G_WQ_RUNNING.fetch_add(1, Ordering::SeqCst);
                let pth = region + 0x1f_0000;
                st(pth, 8, pth ^ cookie);
                st(pth + 0xe0, 8, pth);
                let mut t: Cpu = core::ptr::read(cpu);
                t.terminated = 0;
                t.cpu_number = next_cpu_number();
                t.rip = wqthread_start;
                t.gpr[RSP as usize] = pth - 0x100;
                t.gpr[RDI as usize] = pth;
                t.gpr[RSI as usize] = 0;
                t.gpr[RDX as usize] = region + WQ_GUARD_SIZE;
                t.gpr[RCX as usize] = 0;
                t.gpr[R8 as usize] = 0x40000
                    | 0x20_0000
                    | 0x4000
                    | qos_index(prio)
                    | if prio & PTHREAD_PRIORITY_OVERCOMMIT != 0 {
                        WQ_FLAG_OVERCOMMIT
                    } else {
                        0
                    }
                    | if prio & PTHREAD_PRIORITY_COOPERATIVE != 0 {
                        WQ_FLAG_COOPERATIVE
                    } else {
                        0
                    };
                t.gpr[R9 as usize] = 0;
                t.gs_base = pth + 0xe0;
                worker_signals_reset(&mut t);
                if spawn_worker(vm, &raw const t) != 0 {
                    G_WQ_RUNNING.fetch_sub(1, Ordering::SeqCst);
                    break;
                }
            }
            ret_ok(cpu, 0);
            return crate::interp::STEP_OK as i32;
        }
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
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

/// Port of C `ocerz_hostwq_is_manager` (src/syscall.c:2649): whether this host workqueue thread is the event
/// manager.
pub(super) fn hostwq_is_manager() -> i32 {
    // SAFETY: pthread_getspecific(3) of libpthread's QoS slot.
    let pri = unsafe { libc::pthread_getspecific(PTHREAD_TSD_SLOT_QOS) } as u64;
    i32::from(pri & PTHREAD_PRIORITY_EVENT_MANAGER != 0)
}

/// C `OCERZ_EVFILT_WORKLOOP` (src/syscall.c:2655).
pub(super) const EVFILT_WORKLOOP: i64 = -17i64;

/// Port of C `ocerz_spawn_workloop_worker` (src/syscall.c:2657): a worker for the workloop events of a
/// changelist, without the host workqueue; -1 when there are none or it could not be started.
///
/// # Safety
///
/// `vm` and `cpu` valid; `changelist` mapped guest memory.
pub(super) unsafe fn spawn_workloop_worker(
    vm: *mut Vm,
    cpu: *const Cpu,
    workloop_id: u64,
    changelist: u64,
    nchanges: i32,
) -> i32 {
    use crate::cpu::{R8, R9, RCX, RDI, RDX, RSI, RSP};
    use crate::mem::{ld, ocerz_st as st};
    let stride = kev_stride();
    let nchanges = nchanges.clamp(0, 16) as u64;
    let is_wl = |i: u64| ld(changelist + i * stride + 8, 2) as i16 as i64 == EVFILT_WORKLOOP;
    if !(0..nchanges).any(is_wl) {
        return -1;
    }
    let cookie = ld(PTHREAD_COOKIE, 8);
    let wqthread_start = G_WQTHREAD_START.load(Ordering::Acquire);
    if wqthread_start == 0 {
        return -1;
    }
    let region = crate::mem::ocerz_map_anywhere(0x20_0000, libc::PROT_READ | libc::PROT_WRITE);
    if region == 0 {
        return -1;
    }
    let pth = region + 0x1f_0000;
    let evbuf = pth + 0x8000;
    st(evbuf - 8, 8, workloop_id);
    let mut nev = 0u64;
    let mut prio = 0u64;
    for i in 0..nchanges {
        let src = changelist + i * stride;
        if !is_wl(i) {
            continue;
        }
        let dst = evbuf + nev * stride;
        let mut off = 0;
        while off < stride {
            st(dst + off, 8, ld(src + off, 8));
            off += 8;
        }
        let fl = ld(dst + 0x0a, 2) as u16 & !(0x0001 | 0x0004);
        st(dst + 0x0a, 2, u64::from(fl));
        if nev == 0 {
            prio = ld(src + 0x0c, 4) as u32 as u64;
        }
        nev += 1;
    }
    G_WQ_RUNNING.fetch_add(1, Ordering::SeqCst);
    st(pth, 8, pth ^ cookie);
    st(pth + 0xe0, 8, pth);
    // SAFETY: per the contract.
    unsafe {
        let mut t: Cpu = core::ptr::read(cpu);
        t.terminated = 0;
        t.cpu_number = next_cpu_number();
        t.rip = wqthread_start;
        t.gpr[..16].fill(0);
        t.gpr[RSP as usize] = pth - 0x100;
        t.gpr[RDI as usize] = pth;
        t.gpr[RSI as usize] = 0;
        t.gpr[RDX as usize] = region + WQ_GUARD_SIZE;
        t.gpr[RCX as usize] = evbuf;
        t.gpr[R8 as usize] = WQ_FLAG_BASE | WQ_FLAG_WORKLOOP | WQ_FLAG_KEVENT | qos_index(prio);
        t.gpr[R9 as usize] = nev;
        t.gs_base = pth + 0xe0;
        t.wq_workloop_id = workloop_id;
        worker_signals_reset(&mut t);
        if spawn_worker(vm, &raw const t) != 0 {
            G_WQ_RUNNING.fetch_sub(1, Ordering::SeqCst);
            return -1;
        }
    }
    0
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

/// C `static pthread_once_t g_hostwq_exit_once` (src/syscall.c:2750).
pub(super) static G_HOSTWQ_EXIT_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `ocerz_hostwq_exit_key_init` (src/syscall.c:2754).
pub(super) extern "C" fn hostwq_exit_key_init() {
    let mut k: libc::pthread_key_t = 0;
    // SAFETY: pthread_key_create(3) with a destructor of this module.
    unsafe { libc::pthread_key_create(&raw mut k, Some(hostwq_thread_exit)) };
    G_HOSTWQ_EXIT_KEY.store(k as u64, Ordering::Relaxed);
}

/// Port of C `ocerz_hostwq_mark_region` (src/syscall.c:2759): the worker's guest region, freed when its host
/// thread exits.
pub(super) fn hostwq_mark_region(region: u64) {
    // SAFETY: pthread_once(3) and pthread_setspecific(3) on this module's key.
    unsafe {
        libc::pthread_once(G_HOSTWQ_EXIT_ONCE.get(), Some(hostwq_exit_key_init));
        libc::pthread_setspecific(
            G_HOSTWQ_EXIT_KEY.load(Ordering::Relaxed) as libc::pthread_key_t,
            region as *const c_void,
        );
    }
}

/// Port of C `ocerz_no_stackbounds` (src/syscall.c:2765).
pub(super) fn no_stackbounds() -> i32 {
    i32::from(env_set!(c"OCERZ_NO_STACKBOUNDS"))
}

/// Port of C `ocerz_shadow_scan` (src/syscall.c:2772): OCERZ_MACHLEAK's report of host shadow addresses in a
/// message handed to the guest.
///
/// # Safety
///
/// `tag` must be a C string; `gaddr` mapped for `len` bytes.
pub(super) unsafe fn shadow_scan(tag: *const c_char, id: u64, gaddr: u64, len: u64) {
    let low = crate::mem::LOW_BASE.load(Ordering::Relaxed);
    if !env_set!(c"OCERZ_MACHLEAK") || low == 0 || gaddr == 0 {
        return;
    }
    let len = len.min(0x2000);
    let mut hits = 0;
    let mut off = 0u64;
    while off + 8 <= len && hits < 8 {
        let v = crate::mem::ld(gaddr + off, 8);
        if v.wrapping_sub(low) < crate::mem::LOW_LIMIT {
            diag!(
                "ocerz: SHADOWLEAK[{}] {} id={} off={} addr={} val={} guest={}\n",
                // SAFETY: getpid(2); per the contract.
                unsafe { libc::getpid() },
                // SAFETY: a NUL-terminated string, not null.
                unsafe { cs(tag) },
                id,
                Hx(off),
                Hx(gaddr + off),
                Hx(v),
                Hx(v.wrapping_sub(low))
            );
            hits += 1;
        }
        off += 4;
    }
}

/// Port of C `ocerz_release_received_ool` (src/syscall.c:2795): an out-of-line region (or port array) the
/// kernel gave the host for a message the guest got as a copy.
///
/// # Safety
///
/// `descriptor` must point to the 16-byte descriptor; `address` and `bytes` describe what the kernel mapped.
pub(super) unsafe fn release_received_ool(
    descriptor: *const c_void,
    type_: u8,
    address: u64,
    bytes: u64,
    keep_port_rights: i32,
) {
    if address == 0 || bytes == 0 || env_set!(c"OCERZ_KEEP_RAW_OOL") {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        if type_ == MACH_MSG_OOL_PORTS_DESCRIPTOR && keep_port_rights == 0 {
            // header (24) + body (4) + one OOL ports descriptor (16), as the C struct lays them out.
            #[repr(C, packed(4))]
            struct Msg {
                bits: u32,
                size: u32,
                remote: u32,
                local: u32,
                voucher: u32,
                id: i32,
                dcount: u32,
                desc: [u8; 16],
            }
            let mut m: Msg = core::mem::zeroed();
            m.bits = 0x8000_0000;
            m.size = size_of::<Msg>() as u32;
            m.dcount = 1;
            core::ptr::copy_nonoverlapping(descriptor.cast::<u8>(), m.desc.as_mut_ptr(), 16);
            mach_msg_destroy((&raw mut m).cast());
            return;
        }
        mach2::vm::mach_vm_deallocate(mach2::traps::mach_task_self(), address, bytes);
    }
}

/// Port of C `ocerz_bridge_mach_msg` (src/syscall.c:2819): a message the host received copied into guest memory,
/// with its out-of-line regions copied too; the guest buffer, or 0.
pub(super) fn bridge_mach_msg(hbuf: u64, sz: u64) -> u64 {
    if hbuf == 0 || sz == 0 || sz > 0x10_0000 {
        return 0;
    }
    let rd32 = |p: *const u8| -> u32 {
        // SAFETY: inside the message buffers.
        unsafe { p.cast::<u32>().read_unaligned() }
    };
    let mut total = sz;
    if !env_set!(c"OCERZ_NO_AUXTAIL") {
        let h = hbuf as usize as *const u8;
        // SAFETY: the receive buffer holds the trailer words after the message, as C read them.
        let (a0, a1) = unsafe { (rd32(h.add(sz as usize)), rd32(h.add(sz as usize + 4))) };
        if (8..=0x4000).contains(&a0) && a0 & 7 == 0 && a1 == 0 {
            total = sz + u64::from(a0);
        }
    }
    let gbuf = crate::mem::ocerz_map_anywhere((total + 0x3fff) & !0x3fff, libc::PROT_READ | libc::PROT_WRITE);
    if gbuf == 0 {
        return 0;
    }
    // SAFETY: the new guest buffer holds `total` bytes; the host buffer as C read it.
    unsafe {
        let g = crate::mem::ocerz_g2h(gbuf).cast::<u8>();
        core::ptr::copy_nonoverlapping(hbuf as usize as *const u8, g, total as usize);
        let mm_log = env_set!(c"OCERZ_MACHMSG");
        let (mut mm_ool, mut mm_oolfail, mut mm_unhandled) = (0, 0, 0);
        let bits = rd32(g);
        if bits & 0x8000_0000 != 0 {
            let dcnt = rd32(g.add(0x18));
            let mut off = 0x1cu64;
            let mut d = 0;
            while d < dcnt && off + 12 <= sz {
                let ty = *g.add(off as usize + 11);
                if ty == 0 {
                    off += 12;
                    d += 1;
                    continue;
                }
                if ty == 4 {
                    off += 16;
                    d += 1;
                    continue;
                }
                if ty == 1 || ty == 2 || ty == 3 {
                    if off + 16 > sz {
                        break;
                    }
                    let ool_addr = g.add(off as usize).cast::<u64>().read_unaligned();
                    let ool_n = rd32(g.add(off as usize + 12));
                    let bytes = if ty == 2 {
                        u64::from(ool_n) * 4
                    } else {
                        u64::from(ool_n)
                    };
                    if mm_log {
                        diag!(
                            "ocerz: BRIDGE-OOL type={} ool_addr={} bytes={}\n",
                            ty,
                            Hx(ool_addr),
                            Hx(bytes)
                        );
                    }
                    if ool_addr != 0 && bytes != 0 {
                        let ogb = if bytes <= OOL_COPY_MAX {
                            crate::mem::ocerz_map_anywhere(
                                (bytes + 0x3fff) & !0x3fff,
                                libc::PROT_READ | libc::PROT_WRITE,
                            )
                        } else {
                            0
                        };
                        if ogb != 0 {
                            core::ptr::copy_nonoverlapping(
                                ool_addr as usize as *const u8,
                                crate::mem::ocerz_g2h(ogb).cast::<u8>(),
                                bytes as usize,
                            );
                            g.add(off as usize).cast::<u64>().write_unaligned(ogb);
                            mm_ool += 1;
                        } else {
                            g.add(off as usize).cast::<u64>().write_unaligned(0);
                            g.add(off as usize + 12).cast::<u32>().write_unaligned(0);
                            mm_oolfail += 1;
                        }
                    }
                    off += 16;
                    d += 1;
                    continue;
                }
                if mm_log {
                    diag!(
                        "ocerz: BRIDGE unknown desc type={} off={} dcnt={} (walk aborts; rest un-relocated)\n",
                        ty,
                        Hx(off),
                        dcnt
                    );
                }
                mm_unhandled = 1;
                break;
            }
        }
        if mm_log {
            let msgh_size = rd32(g.add(4));
            let msgh_id = rd32(g.add(0x14));
            let dcnt2 = if bits & 0x8000_0000 != 0 { rd32(g.add(0x18)) } else { 0 };
            diag!(
                "ocerz: BRIDGE-MSG recv_sz={} msgh_size={} bits={} id={} dcnt={} ool={} oolfail={} unhandled={}{}\n",
                Hx(sz),
                Hx(u64::from(msgh_size)),
                Hx(u64::from(bits)),
                msgh_id,
                dcnt2,
                mm_ool,
                mm_oolfail,
                mm_unhandled,
                if u64::from(msgh_size) > sz {
                    " **MSGH_SIZE>RECV**"
                } else {
                    ""
                }
            );
        }
        shadow_scan(
            c"bridge".as_ptr(),
            crate::mem::ld(gbuf + 0x14, 4) as u32 as u64,
            gbuf,
            total,
        );
    }
    gbuf
}

/// Port of C `ocerz_mach_err_interesting` (src/syscall.c:2906).
pub(super) fn mach_err_interesting(r: u64) -> i32 {
    if r & 0xffff_f000 == 0x1000_0000 {
        return 1;
    }
    if r & 0xffff_f000 == 0x1000_4000 {
        return i32::from(r != 0x1000_4003 && r != 0x1000_4004);
    }
    0
}

/// Port of C `ocerz_guest_ns_to_host_ticks` (src/syscall.c:2915).
pub(super) fn guest_ns_to_host_ticks(ns: u64) -> u64 {
    let (numer, denom) = timebase();
    if numer == denom || ns == 0 {
        return ns;
    }
    (u128::from(ns) * u128::from(denom) / u128::from(numer)) as u64
}

/// Port of C `ocerz_host_ticks_to_guest_ns` (src/syscall.c:2932).
pub(super) fn host_ticks_to_guest_ns(ticks: u64) -> u64 {
    let (numer, denom) = timebase();
    if numer == denom || ticks == 0 {
        return ticks;
    }
    (u128::from(ticks) * u128::from(numer) / u128::from(denom)) as u64
}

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
    i32::from(env_set!(c"OCERZ_NO_TC_XLATE"))
}

/// Port of C `tc_policy_send` (src/syscall.c:2970): a thread_policy_set request's time-constraint values
/// converted from nanoseconds to host ticks, the originals saved in `ts`.
///
/// # Safety
///
/// `ts` must be writable; `gmsg` null or a mapped guest message.
pub(super) unsafe fn tc_policy_send(gmsg: u64, send_size: u32, ts: *mut TcPolicySave) {
    use crate::mem::{ld, ocerz_st as st};
    // SAFETY: per the contract.
    let ts = unsafe { &mut *ts };
    ts.n = 0;
    if gmsg == 0
        || tc_policy_xlate_off() != 0
        || ld(gmsg + 0x14, 4) as u32 != 3617
        || ld(gmsg, 4) as u32 & 0x8000_0000 != 0
    {
        return;
    }
    let msz = ld(gmsg + 4, 4) as u32;
    let (flavor, cnt) = (ld(gmsg + 0x20, 4) as u32, ld(gmsg + 0x24, 4) as u32);
    if msz < 0x28 + 12
        || (send_size != 0 && send_size < msz)
        || !tc_policy_flavor(flavor)
        || !(3..=16).contains(&cnt)
        || 0x28 + cnt * 4 > msz
    {
        return;
    }
    ts.msg = gmsg;
    for i in 0..3u64 {
        ts.orig[i as usize] = ld(gmsg + 0x28 + 4 * i, 4) as u32;
        let t = guest_ns_to_host_ticks(u64::from(ts.orig[i as usize]));
        st(gmsg + 0x28 + 4 * i, 4, t.min(u64::from(u32::MAX)));
    }
    ts.n = 3;
    if env_set!(c"OCERZ_POLICYLOG") {
        diag!(
            "ocerz: TCPOLICY[{}] set flavor={} ns {}/{}/{} -> ticks {}/{}/{}\n",
            // SAFETY: getpid(2).
            unsafe { libc::getpid() },
            flavor,
            ts.orig[0],
            ts.orig[1],
            ts.orig[2],
            ld(gmsg + 0x28, 4) as u32,
            ld(gmsg + 0x2c, 4) as u32,
            ld(gmsg + 0x30, 4) as u32
        );
    }
}

/// Port of C `tc_policy_send_done` (src/syscall.c:2995): the request put back when its send failed.
///
/// # Safety
///
/// `ts` must be valid.
pub(super) unsafe fn tc_policy_send_done(ts: *const TcPolicySave, kr: u64) {
    // SAFETY: per the contract.
    let ts = unsafe { &*ts };
    if ts.n == 0 || kr & 0xffff_f000 != 0x1000_0000 {
        return;
    }
    for i in 0..3u64 {
        crate::mem::ocerz_st(ts.msg + 0x28 + 4 * i, 4, u64::from(ts.orig[i as usize]));
    }
}

/// Port of C `tc_policy_get_request` (src/syscall.c:3003).
pub(super) fn tc_policy_get_request(gmsg: u64) -> i32 {
    use crate::mem::ld;
    i32::from(
        gmsg != 0
            && tc_policy_xlate_off() == 0
            && ld(gmsg + 0x14, 4) as u32 == 3618
            && ld(gmsg + 4, 4) as u32 >= 0x2c
            && tc_policy_flavor(ld(gmsg + 0x20, 4) as u32),
    )
}

/// Port of C `tc_policy_get_reply` (src/syscall.c:3010): a thread_policy_get reply's values back in nanoseconds.
pub(super) fn tc_policy_get_reply(reply: u64, rcv_size: u32) {
    use crate::mem::{ld, ocerz_st as st};
    if reply == 0 || ld(reply + 0x14, 4) as u32 != 3718 {
        return;
    }
    let rsize = ld(reply + 4, 4) as u32;
    if rcv_size != 0 && rsize > rcv_size {
        return;
    }
    let cnt = ld(reply + 0x24, 4) as u32;
    if rsize < 0x28 + 12 || ld(reply + 0x20, 4) != 0 || !(3..=16).contains(&cnt) || 0x28 + cnt * 4 > rsize {
        return;
    }
    for i in 0..3u64 {
        let ns = host_ticks_to_guest_ns(ld(reply + 0x28 + 4 * i, 4) as u32 as u64);
        st(reply + 0x28 + 4 * i, 4, ns.min(u64::from(u32::MAX)));
    }
}

/// Port of C `tod_block_ns` (src/syscall.c:3042): the time a commpage time-of-day block gives for `tick`, or 0.
///
/// # Safety
///
/// `q` must point to the block's five words.
pub(super) unsafe fn tod_block_ns(q: *const u64, tick: u64) -> u64 {
    // SAFETY: per the contract; the words are read as C read them.
    let (t0, q1, q2, q3) = unsafe { (*q, *q.add(1), *q.add(2), *q.add(3)) };
    if t0 == 0 || tick < t0 {
        return 0;
    }
    let f = u128::from(q2) + u128::from(q3) * u128::from(tick - t0);
    let sec = q1.wrapping_add((f >> 64) as u64);
    sec.wrapping_mul(1_000_000_000)
        .wrapping_add(((u128::from(f as u64) * 1_000_000_000) >> 64) as u64)
}

/// Port of C `commpage_timeofday_refresh` (src/syscall.c:3052): refills the commpage's time-of-day block (see
/// the note above `tod_block_ns`); the time it holds, or 0 when another thread is refilling it.
///
/// # Safety
///
/// `tick_out` must be writable.
pub(super) unsafe fn commpage_timeofday_refresh(tick_out: *mut u64) -> u64 {
    let nominal = ((1u128 << 64) / 1_000_000_000) as u64;
    let cp = crate::mem::COMMPAGE.load(Ordering::Relaxed);
    if cp.is_null() || env_set!(c"OCERZ_NO_COMMPAGE_TOD") || TOD_BUSY.swap(true, Ordering::Acquire) {
        return 0;
    }
    let (mut t1, mut t2, mut real) = (0u64, 0u64, 0u64);
    for _ in 0..8 {
        // SAFETY: clock reads.
        unsafe {
            t1 = mach_absolute_time();
            real = crate::util::clock_gettime_nsec_np(libc::CLOCK_REALTIME);
            t2 = mach_absolute_time();
        }
        if host_ticks_to_guest_ns(t2 - t1) <= 1000 {
            break;
        }
    }
    let tick = host_ticks_to_guest_ns(t1 + (t2 - t1) / 2);
    let (prev_tick, prev_real, scale) = (
        TOD_PREV_TICK.load(Ordering::Relaxed),
        TOD_PREV_REAL.load(Ordering::Relaxed),
        TOD_SCALE.load(Ordering::Relaxed),
    );
    let mut new_scale = scale;
    if scale == 0 || prev_tick == 0 || real < prev_real || tick < prev_tick {
        new_scale = nominal;
        TOD_PREV_TICK.store(tick, Ordering::Relaxed);
        TOD_PREV_REAL.store(real, Ordering::Relaxed);
    } else if tick - prev_tick >= 200_000_000 {
        let sc = (u128::from(real - prev_real) << 64) / (u128::from(tick - prev_tick) * 1_000_000_000);
        let lo = u128::from(nominal - nominal / 2000);
        let hi = u128::from(nominal + nominal / 2000);
        new_scale = if sc > lo && sc < hi { sc as u64 } else { nominal };
        TOD_PREV_TICK.store(tick, Ordering::Relaxed);
        TOD_PREV_REAL.store(real, Ordering::Relaxed);
    }
    TOD_SCALE.store(new_scale, Ordering::Relaxed);
    // SAFETY: the commpage's time-of-day block, written by one refresher at a time (TOD_BUSY).
    unsafe {
        let q = cp.add(0xd0).cast::<u64>();
        let mut now = real;
        let old = tod_block_ns(q, tick);
        if old > now && old - now < 1_000_000 {
            now = old;
        }
        let w = |i: usize| AtomicU64::from_ptr(q.add(i));
        w(0).store(0, Ordering::Release);
        w(1).store(now / 1_000_000_000, Ordering::Relaxed);
        w(2).store(
            ((u128::from(now % 1_000_000_000) << 64) / 1_000_000_000) as u64,
            Ordering::Relaxed,
        );
        w(3).store(new_scale, Ordering::Relaxed);
        w(4).store(1_000_000_000, Ordering::Relaxed);
        w(0).store(tick, Ordering::Release);
        TOD_BUSY.store(false, Ordering::Release);
        *tick_out = tick;
        now
    }
}

/// Port of C `sys_gettimeofday` (src/syscall.c:3093).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_gettimeofday(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    use crate::mem::{ld, ocerz_st as st};
    let mut fa = *a;
    for f in fa.iter_mut().take(3) {
        if *f != 0 {
            // SAFETY: address arithmetic.
            *f = unsafe { crate::mem::ocerz_g2h(*f) } as u64;
        }
    }
    let (mut ret2, mut err) = (0u64, 0i32);
    // SAFETY: per the contract.
    unsafe {
        let r = crate::sys_raw::host_syscall(116, &fa, &raw mut ret2, &raw mut err);
        if err != 0 {
            ret_err(cpu, r);
            return crate::interp::STEP_OK as i32;
        }
        let mut tick = 0;
        let now = commpage_timeofday_refresh(&raw mut tick);
        if now != 0 {
            if a[0] != 0 {
                st(a[0], 8, now / 1_000_000_000);
                st(a[0] + 8, 4, (now % 1_000_000_000) / 1000);
            }
            if a[2] != 0 {
                st(a[2], 8, tick);
            }
        } else if a[2] != 0 {
            st(a[2], 8, host_ticks_to_guest_ns(ld(a[2], 8)));
        }
        ret_ok(cpu, r);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `ocerz_kev_timer_to_host` (src/syscall.c:3123): EVFILT_TIMER events in mach time units converted
/// from the guest's nanoseconds to host ticks.
///
/// # Safety
///
/// `hev` must hold `nev` events of `kev_stride()` bytes.
pub(super) unsafe fn kev_timer_to_host(hev: *mut c_void, nev: i32) {
    if hev.is_null() || nev <= 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        for i in 0..nev as usize {
            let e = hev.cast::<u8>().add(i * kev_stride() as usize);
            if i64::from(e.add(0x08).cast::<i16>().read_unaligned()) != EVFILT_TIMER {
                continue;
            }
            let fflags = u64::from(e.add(0x18).cast::<u32>().read_unaligned());
            if fflags & NOTE_MACHTIME == 0 {
                continue;
            }
            let p = e.add(0x20).cast::<u64>();
            p.write_unaligned(guest_ns_to_host_ticks(p.read_unaligned()));
            if fflags & NOTE_LEEWAY != 0 {
                let p = e.add(0x30).cast::<u64>();
                p.write_unaligned(guest_ns_to_host_ticks(p.read_unaligned()));
            }
        }
    }
}

/// Port of C `ocerz_log_mach_send_err` (src/syscall.c:3149): OCERZ_MACHMSG's report of a failed send.
///
/// # Safety
///
/// `a` must hold 6 arguments, `cpu` be valid; `gmsg` mapped guest memory.
pub(super) unsafe fn log_mach_send_err(trap: i32, kr: u64, a: *const u64, gmsg: u64, cpu: *const Cpu) {
    use crate::mem::ld;
    if !env_set!(c"OCERZ_MACHMSG") {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let a = core::slice::from_raw_parts(a, 6);
        let rbits = a[2] as u32;
        let rsize = (a[2] >> 32) as u32;
        let rdcnt = a[5] as u32;
        let complex = if trap == 47 {
            rbits & 0x8000_0000 != 0
        } else {
            ld(gmsg, 4) as u32 & 0x8000_0000 != 0
        };
        let mut dc = if complex {
            if trap == 47 { rdcnt } else { ld(gmsg + 0x18, 4) as u32 }
        } else {
            0
        };
        let mut s = format!(
            "ocerz: MACH-SEND-ERR(t{})[{}] kr={} opt={} REG{{bits={} size={} ports={} dcnt={}}} BUF{{bits={} size={}}} complex={}",
            trap,
            libc::getpid(),
            Hx(kr),
            Hx(a[1]),
            Hx(u64::from(rbits)),
            Hx(u64::from(rsize)),
            Hx(a[3]),
            rdcnt,
            Hx(ld(gmsg, 4) as u32 as u64),
            Hx(ld(gmsg + 4, 4) as u32 as u64),
            i32::from(complex)
        );
        dc = dc.min(8);
        for di in 0..u64::from(dc) {
            let doff = gmsg + 0x1c + di * 16;
            let da = ld(doff, 8);
            let dt = ld(doff + 11, 1) as u8;
            s.push_str(&format!(
                " d{}{{addr={} type={} committed={} low={}}}",
                di,
                Hx(da),
                dt,
                crate::mem::ocerz_addr_committed(da),
                i32::from(da < crate::mem::LOW_LIMIT)
            ));
        }
        s.push_str(" buf:");
        let mut k = 0;
        while k < 0x30 {
            s.push_str(&format!(" {:016x}", ld(gmsg + k, 8)));
            k += 8;
        }
        let dest = if trap == 47 {
            a[3] as u32
        } else {
            ld(gmsg + 8, 4) as u32
        };
        let mut pt: u32 = 0;
        let pkr = crate::machx::mach_port_type(mach2::traps::mach_task_self(), dest, &raw mut pt);
        let c = &*cpu;
        s.push_str(&format!(
            " dest={} type_kr={} type={} rip={} ret0={} bt:",
            Hx(u64::from(dest)),
            pkr,
            Hx(u64::from(pt)),
            Hx(c.rip),
            Hx(ld(c.gpr[crate::cpu::RSP as usize], 8))
        ));
        let mut fp = c.gpr[crate::cpu::RBP as usize];
        let mut d = 0;
        while d < 6 && fp > 0x1000 {
            s.push_str(&format!(" {}", Hx(ld(fp + 8, 8))));
            let nf = ld(fp, 8);
            if nf <= fp {
                break;
            }
            fp = nf;
            d += 1;
        }
        diag!("{}\n", s);
    }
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

/// C `static int g_sendxlate_off` (src/syscall.c:3198).
pub(super) static G_SENDXLATE_OFF: AtomicI32 = AtomicI32::new(-1);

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
    /// C `static __thread struct {...} g_vmmap_pad` (src/syscall.c:3200).
    pub(super) static G_VMMAP_PAD: core::cell::Cell<GVmmapPadT> =
        // SAFETY: all-zero bytes are a valid `GVmmapPadT`, as for the C thread-local.
        const { core::cell::Cell::new(unsafe { core::mem::zeroed() }) };
}

/// Port of C `vmmap_pad_take` (src/syscall.c:3207): a malloc'd copy of guest bytes `lo..lo+n`, or null when any
/// of it is unreadable.
///
/// # Safety
///
/// Reads guest memory it has checked.
pub(super) unsafe fn vmmap_pad_take(lo: u64, n: u64) -> *mut u8 {
    use crate::mem::GUEST_PAGE_SIZE as PS;
    if n == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: malloc(3); the copies are of pages checked readable.
    unsafe {
        let b: *mut u8 = libc::malloc(n as usize).cast();
        if b.is_null() {
            return b;
        }
        let mut i = 0;
        while i < n {
            let a = lo + i;
            let c = (PS - (a & (PS - 1))).min(n - i);
            if crate::mem::addr_readable(a) == 0
                && !(crate::cache::ocerz_cache_region(a as usize) != 0
                    && crate::cache::ocerz_cache_region((a + c - 1) as usize) != 0)
            {
                libc::free(b.cast());
                return core::ptr::null_mut();
            }
            core::ptr::copy_nonoverlapping(crate::mem::ocerz_g2h(a).cast::<u8>(), b.add(i as usize), c as usize);
            i += c;
        }
        core::sync::atomic::fence(Ordering::Acquire);
        b
    }
}

/// Port of C `vmmap_pad_save` (src/syscall.c:3231): for a vm_map request at a fixed address that is not on a
/// host page boundary, the guest bytes the host mapping will cover beyond the request, kept to put back.
pub(super) fn vmmap_pad_save(gmsg: u64, send_size: u32) {
    use crate::mem::{HOST_PAGE_SIZE as HP, ld};
    let mut p = G_VMMAP_PAD.get();
    p.armed = 0;
    G_VMMAP_PAD.set(p);
    if send_size != 0 && send_size < 0x4c {
        return;
    }
    let flags = ld(gmsg + 0x48, 4) as u32;
    if flags & 0x1 != 0 || flags & 0x4000 == 0 {
        return;
    }
    let (addr, size) = (ld(gmsg + 0x30, 8), ld(gmsg + 0x38, 8));
    if addr == 0 || size == 0 || size > 1 << 30 {
        return;
    }
    let lo = addr & !(HP - 1);
    let hi = (addr + size + HP - 1) & !(HP - 1);
    if lo == addr && hi == addr + size {
        return;
    }
    p.head_lo = lo;
    p.head_n = addr - lo;
    p.tail_lo = addr + size;
    p.tail_n = hi - (addr + size);
    // SAFETY: checked reads of guest memory.
    unsafe {
        p.head = vmmap_pad_take(p.head_lo, p.head_n);
        p.tail = vmmap_pad_take(p.tail_lo, p.tail_n);
    }
    p.armed = i32::from(!p.head.is_null() || !p.tail.is_null());
    G_VMMAP_PAD.set(p);
    if p.armed != 0 && env_set!(c"OCERZ_VMMAPLOG") {
        diag!(
            "ocerz: VMMAP-PAD save addr={} size={} head={}+{} tail={}+{}\n",
            Hx(addr),
            Hx(size),
            Hx(p.head_lo),
            Hx(p.head_n),
            Hx(p.tail_lo),
            Hx(p.tail_n)
        );
    }
}

/// Port of C `vmmap_pad_restore` (src/syscall.c:3262).
pub(super) fn vmmap_pad_restore() {
    let mut p = G_VMMAP_PAD.get();
    if p.armed == 0 {
        return;
    }
    p.armed = 0;
    // SAFETY: the copies vmmap_pad_save made, of the lengths it recorded.
    unsafe {
        if !p.head.is_null() {
            for i in 0..p.head_n {
                crate::mem::ocerz_st(p.head_lo + i, 1, u64::from(*p.head.add(i as usize)));
            }
            libc::free(p.head.cast());
            p.head = core::ptr::null_mut();
        }
        if !p.tail.is_null() {
            for i in 0..p.tail_n {
                crate::mem::ocerz_st(p.tail_lo + i, 1, u64::from(*p.tail.add(i as usize)));
            }
            libc::free(p.tail.cast());
            p.tail = core::ptr::null_mut();
        }
    }
    G_VMMAP_PAD.set(p);
}

/// Port of C `peer_g2h` (src/syscall.c:3281): a guest address as the host address it has in another ocerz
/// process laid out by this one's OCERZ_LOWBASE and OCERZ_TOPBASE.
pub(super) fn peer_g2h(ga: u64) -> u64 {
    static BASES: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    let (low, top) = *BASES.get_or_init(|| {
        // SAFETY: strtoull(3) of NUL-terminated strings.
        let p = |n: &core::ffi::CStr| {
            // SAFETY: an environment value is a NUL-terminated string.
            getenv(n).map_or(0, |v| unsafe { libc::strtoull(v.as_ptr(), core::ptr::null_mut(), 0) })
        };
        (p(c"OCERZ_LOWBASE"), p(c"OCERZ_TOPBASE"))
    });
    if low != 0 && ga < crate::mem::LOW_LIMIT {
        return ga + low;
    }
    if top != 0 && ga.wrapping_sub(crate::mem::TOP_LO) < crate::mem::TOP_HI - crate::mem::TOP_LO {
        return ga - crate::mem::TOP_LO + top;
    }
    ga
}

/// Port of C `xlate_task_vm_request` (src/syscall.c:3298): the address of a mach_vm_read/write/copy request
/// on a task port made a host address.
pub(super) fn xlate_task_vm_request(gmsg: u64, send_size: u32, msg_id: u32) {
    use crate::mem::{ld, ocerz_st as st};
    if env_set!(c"OCERZ_NO_PEER_VM") {
        return;
    }
    let aoff = if msg_id == 4806 { 0x34 } else { 0x20 };
    let need = match msg_id {
        4806 => 0x40,
        4808 => 0x38,
        _ => 0x30,
    };
    if send_size != 0 && send_size < need {
        return;
    }
    // SAFETY: mach_task_self(3).
    let self_ = ld(gmsg + 8, 4) as u32 == unsafe { mach2::traps::mach_task_self() };
    let ga = ld(gmsg + aoff, 8);
    let ha = if self_ { g2h_u64(ga) } else { peer_g2h(ga) };
    if ha != ga {
        st(gmsg + aoff, 8, ha);
    }
    if msg_id == 4808 {
        let local = ld(gmsg + 0x30, 8);
        let hl = g2h_u64(local);
        if hl != local {
            st(gmsg + 0x30, 8, hl);
        }
    }
}

/// Port of C `xlate_gpu_nocopy_buffer` (src/syscall.c:3322): the buffer of an IOGPU no-copy resource request made
/// a host address; the number of saved words.
///
/// # Safety
///
/// `saved` must hold two entries.
pub(super) unsafe fn xlate_gpu_nocopy_buffer(gmsg: u64, send_size: u32, saved: *mut OcerzOolSave) -> i32 {
    use crate::mem::{LOW_LIMIT, addr_readable, ld, ocerz_st as st};
    if env_set!(c"OCERZ_NO_GPU_NOCOPY_XLATE") {
        return 0;
    }
    if ld(gmsg + 0x20, 4) as u32 != 9 || ld(gmsg + 0x24, 4) as u32 != 0 {
        return 0;
    }
    let ib = gmsg + 0x2c;
    if ld(gmsg + 0x28, 4) as u32 != 104 || (send_size != 0 && 0x2c + 104 > send_size) {
        return 0;
    }
    let (a0, a1, len) = (ld(ib + 0x38, 8), ld(ib + 0x40, 8), ld(ib + 0x48, 8));
    if a0 == 0 || a0 != a1 || a0 >= LOW_LIMIT || len == 0 || len > LOW_LIMIT - a0 {
        return 0;
    }
    let ha = g2h_u64(a0);
    if ha == a0 || addr_readable(a0) == 0 || addr_readable(a0 + len - 1) == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        for k in 0..2 {
            let s = &mut *saved.add(k);
            s.off = 0x2c + 0x38 + 8 * k as u64;
            s.orig = a0;
            st(gmsg + s.off, 8, ha);
        }
    }
    if env_set!(c"OCERZ_MIGTRACE") {
        // SAFETY: getpid(2).
        diag!(
            "ocerz: GPU-NOCOPY[{}] buffer {}+{} -> host {}\n",
            // SAFETY: getpid(2) has no preconditions.
            unsafe { libc::getpid() },
            Hx(a0),
            Hx(len),
            Hx(ha)
        );
    }
    2
}

/// Port of C `ocerz_send_xlate_descriptors` (src/syscall.c:3351): the guest addresses a message carries for the
/// kernel (out-of-line descriptors and the in-line addresses of the MIG requests that take them) made host
/// addresses, each change saved to undo after the send; the number saved.
///
/// # Safety
///
/// `saved` must hold `max_saved` entries; `gmsg` null or a mapped guest message.
#[allow(clippy::too_many_lines)]
pub(super) unsafe fn send_xlate_descriptors(
    gmsg: u64,
    send_size: u32,
    saved: *mut OcerzOolSave,
    max_saved: i32,
) -> i32 {
    use crate::mem::{LOW_LIMIT, TOP_LO, ld, ocerz_st as st};
    if env_set!(c"OCERZ_NO_SENDXLATE") || gmsg == 0 {
        return 0;
    }
    let low = crate::mem::LOW_BASE.load(Ordering::Relaxed);
    let bits = ld(gmsg, 4) as u32;
    let msg_id = ld(gmsg + 0x14, 4) as u32;
    let mut n = 0i32;
    // SAFETY: per the contract.
    let mut save = |n: &mut i32, off: u64, orig: u64, ha: u64| unsafe {
        let s = &mut *saved.add(*n as usize);
        s.off = off;
        s.orig = orig;
        *n += 1;
        st(gmsg + off, 8, ha);
    };
    let fits = |msz: u32| send_size == 0 || msz <= send_size;
    if (msg_id == 2888 || msg_id == 2889) && n < max_saved {
        let msz = ld(gmsg + 4, 4) as u32;
        if msz >= 0x30 && fits(msz) {
            let poff = u64::from(msz) - 0x10;
            let ga = ld(gmsg + poff, 8);
            if ga != 0 {
                let ha = g2h_u64(ga);
                if ha != ga {
                    save(&mut n, poff, ga, ha);
                }
            }
        }
    }
    if (msg_id == 2865 || msg_id == 2866) && n + 2 <= max_saved {
        let msz = ld(gmsg + 4, 4) as u32;
        if msz >= 0x28 + 0x28 && fits(msz) {
            for off in [u64::from(msz) - 0x28, u64::from(msz) - 0x10] {
                let ga = ld(gmsg + off, 8);
                if ga == 0 {
                    continue;
                }
                let ha = g2h_u64(ga);
                if ha != ga {
                    save(&mut n, off, ga, ha);
                }
            }
        }
    }
    if msg_id == 2865 && low != 0 && bits & 0x8000_0000 == 0 && n + 2 <= max_saved {
        // SAFETY: two free entries remain.
        n += unsafe { xlate_gpu_nocopy_buffer(gmsg, send_size, saved.add(n as usize)) };
    }
    if matches!(msg_id, 4802 | 4804 | 4806 | 4808 | 4809) {
        xlate_task_vm_request(gmsg, send_size, msg_id);
    }
    if msg_id == 4811 {
        if (send_size == 0 || send_size >= 0x4c) && env_set!(c"OCERZ_VMMAPLOG") {
            diag!(
                "ocerz: VMMAP-REQ addr={} size={} mask={} flags={}\n",
                Hx(ld(gmsg + 0x30, 8)),
                Hx(ld(gmsg + 0x38, 8)),
                Hx(ld(gmsg + 0x40, 8)),
                Hx(ld(gmsg + 0x48, 4))
            );
        }
        vmmap_pad_save(gmsg, send_size);
    }
    if msg_id == 4811
        && low != 0
        && bits & 0x8000_0000 != 0
        && (send_size == 0 || send_size >= 0x4c)
        && !env_set!(c"OCERZ_NO_VMMAP_STEER")
    {
        let flags = ld(gmsg + 0x48, 4) as u32;
        let size = ld(gmsg + 0x38, 8);
        let mask = ld(gmsg + 0x40, 8);
        if flags & 0x1 != 0 && size != 0 && size < 1 << 32 && mask < 1 << 30 {
            let align = if mask != 0 { mask + 1 } else { 0x4000 }.max(0x4000);
            let rsz = (size + 0x3fff) & !0x3fff;
            let g = crate::mem::map_anywhere_aligned(rsz, libc::PROT_READ | libc::PROT_WRITE, align);
            if g != 0 && (LOW_LIMIT..TOP_LO).contains(&g) && g2h_u64(g) == g {
                st(gmsg + 0x30, 8, g);
                st(gmsg + 0x48, 4, u64::from((flags & !0x1) | 0x4000));
                if env_set!(c"OCERZ_MIGTRACE") {
                    diag!(
                        "ocerz: VMMAP-STEER[{}] size={} mask={} -> guest identity {}\n",
                        // SAFETY: getpid(2).
                        unsafe { libc::getpid() },
                        Hx(size),
                        Hx(mask),
                        Hx(g)
                    );
                }
            }
        }
    }
    if (msg_id == 4815 || msg_id == 4816) && (send_size == 0 || send_size >= 0x28) && n < max_saved {
        let ga = ld(gmsg + 0x20, 8);
        let ha = if low != 0 { low } else { g2h_u64(ga) };
        if ha != ga {
            save(&mut n, 0x20, ga, ha);
        }
    }
    if bits & 0x8000_0000 == 0 {
        return n;
    }
    let dcnt = ld(gmsg + 0x18, 4) as u32;
    if dcnt == 0 || dcnt > 4096 {
        return n;
    }
    let mut off = 0x1cu64;
    for _ in 0..dcnt {
        if send_size != 0 && off + 12 > u64::from(send_size) {
            break;
        }
        let ty = ld(gmsg + off + 11, 1) as u8;
        if ty == 0 {
            off += 12;
            continue;
        }
        if ty == 1 || ty == 2 || ty == 3 {
            if send_size != 0 && off + 16 > u64::from(send_size) {
                break;
            }
            let ga = ld(gmsg + off, 8);
            if ga != 0 {
                let ha = g2h_u64(ga);
                if ha != ga && n < max_saved {
                    save(&mut n, off, ga, ha);
                }
            }
            off += 16;
            continue;
        }
        if ty == 4 {
            off += 16;
            continue;
        }
        break;
    }
    n
}

/// Port of C `ocerz_send_restore_descriptors` (src/syscall.c:3473).
///
/// # Safety
///
/// `saved` must hold `n` entries.
pub(super) unsafe fn send_restore_descriptors(gmsg: u64, saved: *const OcerzOolSave, n: i32) {
    // SAFETY: per the contract.
    let saved = unsafe { core::slice::from_raw_parts(saved, n.max(0) as usize) };
    for s in saved {
        if crate::mem::ld(gmsg + s.off, 8) == g2h_u64(s.orig) {
            crate::mem::ocerz_st(gmsg + s.off, 8, s.orig);
        }
    }
}

/// Port of C `ocerz_reply_xlate_vm_region` (src/syscall.c:3482): a mach_vm_region reply answered for the guest's
/// own view of its memory (for a request on its own task), or its host address made a guest one.
pub(super) fn reply_xlate_vm_region(reply_buf: u64, recv_size: u32, req_addr: u64) {
    use crate::mem::{ld, ocerz_st as st};
    if reply_buf == 0 {
        return;
    }
    let bits = ld(reply_buf, 4) as u32;
    let mut size = ld(reply_buf + 4, 4) as u32;
    if recv_size != 0 && size > recv_size {
        size = recv_size;
    }
    let reply_id = ld(reply_buf + 0x14, 4) as u32;
    let address_off = match reply_id {
        4915 => {
            if bits & 0x8000_0000 != 0 || size < 0x2c || ld(reply_buf + 0x20, 4) as u32 as u64 != MACH_KERN_SUCCESS {
                return;
            }
            0x24
        }
        4916 => {
            if bits & 0x8000_0000 == 0 || size < 0x38 {
                return;
            }
            0x30
        }
        _ => return,
    };
    if req_addr != u64::MAX {
        let (mut ga, mut gsz, mut prot, mut maxprot) = (req_addr, 0u64, 0u32, 0u32);
        // SAFETY: out pointers to locals.
        unsafe { crate::mem::guest_vm_region(&raw mut ga, &raw mut gsz, &raw mut prot, &raw mut maxprot) };
        if !(crate::mem::LOW_BASE.load(Ordering::Relaxed) == 0 && prot == 0 && maxprot == 0) {
            st(reply_buf + address_off, 8, ga);
            st(reply_buf + address_off + 8, 8, gsz);
            if reply_id == 4915 && size >= 0x44 {
                st(reply_buf + 0x34, 4, 0);
                st(reply_buf + 0x3c, 4, u64::from(prot));
                st(reply_buf + 0x40, 4, u64::from(maxprot));
            } else if reply_id == 4916 && size >= 0x4c {
                st(reply_buf + 0x44, 4, u64::from(prot));
                st(reply_buf + 0x48, 4, u64::from(maxprot));
            }
            return;
        }
    }
    let haddr = ld(reply_buf + address_off, 8);
    // SAFETY: address arithmetic.
    unsafe {
        if crate::mem::host_in_guest_space(haddr as usize as *const c_void) != 0 {
            st(
                reply_buf + address_off,
                8,
                crate::mem::h2g(haddr as usize as *const c_void),
            );
        }
    }
}

/// Port of C `ocerz_send_xlate_vector` (src/syscall.c:3532): the guest addresses of a mach_msg2 vector made host
/// addresses (and the first segment's message translated as a whole), saved to undo.
///
/// # Safety
///
/// `saved` must hold `max_saved` entries.
pub(super) unsafe fn send_xlate_vector(
    gvec: u64,
    count: u32,
    sending: i32,
    receiving: i32,
    saved: *mut OcerzOolSave,
    max_saved: i32,
) -> i32 {
    use crate::mem::{ld, ocerz_st as st};
    if env_set!(c"OCERZ_NO_SENDXLATE") || gvec == 0 || count == 0 || count > 64 {
        return 0;
    }
    let vlog = env_set!(c"OCERZ_MACHMSG");
    let seg0 = ld(gvec, 8);
    let seg0_size = ld(gvec + 0x10, 4) as u32;
    let mut n = 0i32;
    // SAFETY: per the contract.
    unsafe {
        for i in 0..u64::from(count) {
            let e = gvec + i * 24;
            if vlog && i < 4 {
                diag!(
                    "ocerz: VEC[{}] data={} rcv_addr={} ssize={} rsize={}\n",
                    i,
                    Hx(ld(e, 8)),
                    Hx(ld(e + 8, 8)),
                    Hx(ld(e + 0x10, 4)),
                    Hx(ld(e + 0x14, 4))
                );
            }
            for f in [0u64, 8] {
                let rcv_addr = ld(e + 8, 8);
                if if f == 0 {
                    sending == 0 && !(receiving != 0 && rcv_addr == 0)
                } else {
                    receiving == 0
                } {
                    continue;
                }
                let ga = ld(e + f, 8);
                if ga == 0 {
                    continue;
                }
                let ha = g2h_u64(ga);
                if ha != ga && n < max_saved {
                    let s = &mut *saved.add(n as usize);
                    s.off = e + f - gvec;
                    s.orig = ga;
                    n += 1;
                    st(e + f, 8, ha);
                }
            }
        }
        if sending != 0 && seg0 != 0 && crate::mem::ocerz_addr_committed(seg0) == 1 {
            let mut segsv = [OcerzOolSave::default(); 32];
            let segn = send_xlate_descriptors(seg0, seg0_size, segsv.as_mut_ptr(), 32);
            for sv in &segsv[..segn as usize] {
                if n >= max_saved {
                    break;
                }
                let s = &mut *saved.add(n as usize);
                s.off = seg0 + sv.off - gvec;
                s.orig = sv.orig;
                n += 1;
            }
        }
    }
    n
}

/// Port of C `ocerz_hostwq_bridge` (src/syscall.c:3582): runs a host workqueue callback's events on a guest
/// worker thread of this host thread.
///
/// # Safety
///
/// `hev` must hold `nev` kevents of `kev_stride()` bytes.
#[allow(clippy::too_many_lines)]
pub(super) unsafe fn hostwq_bridge(extra_r8: u64, workloop_id: u64, hev: *const c_void, nev: i32) {
    use crate::cpu::{R8, R9, RCX, RDI, RDX, RSI, RSP};
    use crate::mem::{ld, ocerz_st as st};
    let vm = G_HOSTWQ_VM.load(Ordering::Relaxed);
    if vm.is_null() || nev <= 0 || hev.is_null() {
        return;
    }
    let wqthread_start = G_WQTHREAD_START.load(Ordering::Acquire);
    if wqthread_start == 0 {
        return;
    }
    let nev = nev.min(WQ_KEVENT_LIST_LEN as i32);
    let stride = kev_stride();
    let cookie = ld(PTHREAD_COOKIE, 8);
    let mut region = G_HOSTWQ_TL_REGION.get();
    if region == 0 {
        region = crate::mem::ocerz_map_anywhere(0x20_0000, libc::PROT_READ | libc::PROT_WRITE);
        if region == 0 {
            return;
        }
        G_HOSTWQ_TL_REGION.set(region);
        hostwq_mark_region(region);
    }
    let pth = region + 0x1f_0000;
    let evbuf = pth + 0x8000;
    st(evbuf - 8, 8, workloop_id);
    if nev > 1 && env_set!(c"OCERZ_NEVLOG") {
        let mut s = format!("ocerz: HOSTWQ-NEV nev={} filters=", nev);
        for i in 0..nev as u64 {
            if i != 0 {
                s.push(',');
            }
            s.push_str(&(ld(evbuf + i * stride + 8, 2) as i16).to_string());
        }
        diag!("{}\n", s);
    }
    // SAFETY: per the contract; the event buffer is in the worker's own guest region.
    unsafe {
        for i in 0..nev as u64 {
            core::ptr::copy_nonoverlapping(
                hev.cast::<u8>().add((i * stride) as usize),
                crate::mem::ocerz_g2h(evbuf + i * stride).cast::<u8>(),
                stride as usize,
            );
        }
        if env_set!(c"OCERZ_WSIG") {
            for i in 0..nev as usize {
                let e = hev.cast::<u8>().add(i * stride as usize);
                let r8 = |o: usize| e.add(o).cast::<u64>().read_unaligned();
                diag!(
                    "ocerz: HOSTWQ-EV[{}] filt={} flags={} ident={} udata={} data={} ext0={} ext1={}\n",
                    i,
                    e.add(8).cast::<i16>().read_unaligned(),
                    Hx(u64::from(e.add(0x0a).cast::<u16>().read_unaligned())),
                    Hx(r8(0)),
                    Hx(r8(0x10)),
                    Hx(r8(0x20)),
                    Hx(r8(0x28)),
                    Hx(r8(0x30))
                );
            }
        }
        if !env_set!(c"OCERZ_NO_MACHBRIDGE") {
            for i in 0..nev as u64 {
                let dst = evbuf + i * stride;
                if ld(dst + 0x08, 2) as i16 != -8 {
                    continue;
                }
                let hbuf = ld(dst + 0x28, 8);
                let sz = ld(dst + 0x30, 8);
                let gbuf = bridge_mach_msg(hbuf, sz);
                if gbuf != 0 {
                    st(dst + 0x28, 8, gbuf);
                } else if hbuf != 0 {
                    st(dst + 0x28, 8, 0);
                }
                if gbuf != 0 && env_set!(c"OCERZ_WSIG") {
                    diag!(
                        "ocerz: MACHBRIDGE ev[{}] hbuf={} sz={} -> gbuf={}{}\n",
                        i,
                        Hx(hbuf),
                        Hx(sz),
                        Hx(gbuf),
                        if core::ptr::read_volatile(hbuf as usize as *const u32) & 0x8000_0000 != 0 {
                            " COMPLEX"
                        } else {
                            ""
                        }
                    );
                }
            }
        }
        shadow_scan(c"wqev".as_ptr(), nev as u64, evbuf, nev as u64 * stride);
        let kp = mach2::mach_init::mach_thread_self();
        if G_HOSTWQ_TL_FATAL.get() != 0 || !env_set!(c"OCERZ_NO_DDIRESET") {
            st(pth + 0x1c8, 8, 0);
            st(pth + 0x1b8, 8, 0);
            G_HOSTWQ_TL_FATAL.set(0);
        }
        let registered = ld(pth + 0xd8, 8) != 0;
        if !registered {
            st(pth, 8, pth ^ cookie);
            st(pth + 0xe0, 8, pth);
        }
        st(pth + 0xf8, 4, u64::from(kp));
        if no_stackbounds() == 0 {
            st(pth + 0xb0, 8, pth);
            st(pth + 0xb8, 8, region + WQ_GUARD_SIZE);
        }
        let tb: *mut Cpu = Box::into_raw(Box::<Cpu>::new_zeroed().assume_init());
        let t = &mut *tb;
        t.vm = vm;
        t.mxcsr = 0x1f80;
        t.fcw = 0x037f;
        t.cpu_number = next_cpu_number();
        t.rip = wqthread_start;
        t.gpr[RSP as usize] = pth - 0x100;
        t.gpr[RDI as usize] = pth;
        t.gpr[RSI as usize] = u64::from(kp);
        t.gpr[RDX as usize] = region + WQ_GUARD_SIZE;
        t.gpr[RCX as usize] = evbuf;
        let mgr = if hostwq_is_manager() != 0 && !env_set!(c"OCERZ_NO_MGRFLAG") {
            WQ_FLAG_EVENT_MANAGER
        } else {
            0
        };
        t.gpr[R8 as usize] =
            WQ_FLAG_BASE | extra_r8 | mgr | if mgr != 0 { 0 } else { 4 } | if registered { WQ_FLAG_REUSE } else { 0 };
        if mgr != 0 && env_set!(c"OCERZ_ULOCKLOG") {
            diag!(
                "ocerz: WQ-MANAGER delivery nev={} guest_tsd_qos={}\n",
                nev,
                Hx(ld(pth + 0xe0 + 4 * 8, 8))
            );
        }
        t.gpr[R9 as usize] = nev as u64;
        t.gs_base = pth + 0xe0;
        if env_set!(c"OCERZ_GSTRACE") {
            diag!(
                "ocerz: HOSTWQ worker enter region={} pth={} gs={} rsp={} nev={}\n",
                Hx(region),
                Hx(pth),
                Hx(t.gs_base),
                Hx(t.gpr[RSP as usize]),
                nev
            );
        }
        crate::mem::init_gate_wait();
        let flt0 = if nev > 0 {
            i32::from(ld(evbuf + 0x08, 2) as i16)
        } else {
            0
        };
        let ident0 = if nev > 0 { ld(evbuf, 8) } else { 0 };
        if env_set!(c"OCERZ_ULOCKLOG") {
            diag!(
                "ocerz: WQ-ENTER cpu#{} kport={} nev={} flt0={} ident0={}\n",
                t.cpu_number as u32,
                Hx(u64::from(kp)),
                nev,
                flt0,
                Hx(ident0)
            );
        }
        let dqdump = env_set!(c"OCERZ_DQDUMP");
        if dqdump {
            wl_dqdump(c"ENTER".as_ptr(), workloop_id, t.cpu_number as u32, kp);
        }
        let wrc = crate::vm::vm_run_cpu(vm, tb);
        let t = &mut *tb;
        if dqdump {
            wl_dqdump(
                if wrc == 125 { c"FATAL" } else { c"EXIT" }.as_ptr(),
                workloop_id,
                t.cpu_number as u32,
                kp,
            );
        }
        if wrc == 125 {
            G_HOSTWQ_TL_FATAL.set(1);
            let gs = t.gs_base;
            let ddi = ld(gs + 0xe8, 8) & !2;
            let sdq = if ddi != 0 { ld(ddi + 8, 8) } else { 0 };
            diag!(
                "ocerz: WQ-FATAL cpu#{} kport={} wlid={} rsp_base={} | wlh(gs:0xd8)={} ddi(gs:0xe8)={} tid(gs:0x18)={} \
                 stashed_dq={} dq_state={}\n",
                t.cpu_number as u32,
                Hx(u64::from(kp)),
                Hx(workloop_id),
                Hx(pth - 0x100),
                Hx(ld(gs + 0xd8, 8)),
                Hx(ddi),
                Hx(ld(gs + 0x18, 8)),
                Hx(sdq),
                Hx(if sdq != 0 { ld(sdq + 0x38, 8) } else { 0 })
            );
        }
        if env_set!(c"OCERZ_ULOCKLOG") {
            diag!(
                "ocerz: WQ-EXIT  cpu#{} kport={} rc={}\n",
                t.cpu_number as u32,
                Hx(u64::from(kp)),
                wrc
            );
        }
        if env_set!(c"OCERZ_WQHIST") && wrc == 125 {
            let mut rh = [0u64; 32];
            let rn = crate::vm::vm_riphist(rh.as_mut_ptr(), 32);
            let mut s = format!(
                "ocerz: WQ-HIST cpu#{} flt0={} ident0={} rip={} hist:",
                t.cpu_number as u32,
                flt0,
                Hx(ident0),
                Hx(t.rip)
            );
            for &r in &rh[..rn as usize] {
                s.push_str(&format!(" {}", Hx(r)));
            }
            diag!("{}\n", s);
        }
        drop(Box::from_raw(tb));
        mach2::mach_port::mach_port_deallocate(mach2::traps::mach_task_self(), kp);
    }
}

/// Port of C `ocerz_hostwq_queue_cb` (src/syscall.c:3738): the host workqueue's thread request, run as a guest
/// workqueue thread.
pub(super) extern "C" fn hostwq_queue_cb(pri: u64) {
    use crate::cpu::{R8, R9, RCX, RDI, RDX, RSI, RSP};
    use crate::mem::{ld, ocerz_st as st};
    let vm = G_HOSTWQ_VM.load(Ordering::Relaxed);
    if vm.is_null() {
        return;
    }
    let wqthread_start = G_WQTHREAD_START.load(Ordering::Acquire);
    if wqthread_start == 0 {
        return;
    }
    let cookie = ld(PTHREAD_COOKIE, 8);
    let region = hostwq_region();
    if region == 0 {
        return;
    }
    let pth = region + 0x1f_0000;
    if G_HOSTWQ_TL_FATAL.get() != 0 || !env_set!(c"OCERZ_NO_DDIRESET") {
        st(pth + 0x1c8, 8, 0);
        st(pth + 0x1b8, 8, 0);
        G_HOSTWQ_TL_FATAL.set(0);
    }
    // SAFETY: mach_thread_self(3).
    let kp = unsafe { mach2::mach_init::mach_thread_self() };
    let registered = ld(pth + 0xd8, 8) != 0;
    if !registered {
        st(pth, 8, pth ^ cookie);
        st(pth + 0xe0, 8, pth);
    }
    st(pth + 0xf8, 4, u64::from(kp));
    if no_stackbounds() == 0 {
        st(pth + 0xb0, 8, pth);
        st(pth + 0xb8, 8, region + WQ_GUARD_SIZE);
    }
    let mut t = fresh_worker_cpu(vm);
    t.rip = wqthread_start;
    t.gpr[RSP as usize] = pth - 0x100;
    t.gpr[RDI as usize] = pth;
    t.gpr[RSI as usize] = u64::from(kp);
    t.gpr[RDX as usize] = region + WQ_GUARD_SIZE;
    t.gpr[RCX as usize] = 0;
    t.gpr[R8 as usize] = WQ_FLAG_BASE
        | qos_index(pri)
        | if registered { WQ_FLAG_REUSE } else { 0 }
        | if pri & PTHREAD_PRIORITY_OVERCOMMIT != 0 {
            WQ_FLAG_OVERCOMMIT
        } else {
            0
        }
        | if pri & PTHREAD_PRIORITY_COOPERATIVE != 0 {
            WQ_FLAG_COOPERATIVE
        } else {
            0
        };
    if env_set!(c"OCERZ_WQLOG") {
        diag!("WQCB pri={} r8={}\n", Hx(pri), Hx(t.gpr[R8 as usize]));
    }
    t.gpr[R9 as usize] = 0;
    t.gs_base = pth + 0xe0;
    crate::mem::init_gate_wait();
    // SAFETY: the VM lives for the process; the cpu is this thread's own.
    if unsafe { crate::vm::vm_run_cpu(vm, &raw mut *t) } == 125 {
        G_HOSTWQ_TL_FATAL.set(1);
    }
    // SAFETY: the send right mach_thread_self gave.
    unsafe { mach2::mach_port::mach_port_deallocate(mach2::traps::mach_task_self(), kp) };
}

/// Port of C `ocerz_wq_run_exit` (src/syscall.c:3807): a workqueue thread that returned to the kernel re-entered
/// so libpthread can run its exit path.
///
/// # Safety
///
/// `vm` and `t` valid.
pub(super) unsafe fn wq_run_exit(vm: *mut Vm, t: *mut Cpu, pth: u64, kp: u32) -> i32 {
    use crate::cpu::{R8, R9, RCX, RDI, RDX, RSI, RSP};
    let wqthread_start = G_WQTHREAD_START.load(Ordering::Acquire);
    if wqthread_start == 0 || pth == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *t;
        c.terminated = 0;
        c.wq_returned = 0;
        c.ras_top = 0;
        c.ras = core::mem::zeroed();
        c.rip = wqthread_start;
        c.gpr[RSP as usize] = pth - 0x100;
        c.gpr[RDI as usize] = pth;
        c.gpr[RSI as usize] = u64::from(kp);
        c.gpr[RDX as usize] = pth - 0x1f_0000 + WQ_GUARD_SIZE;
        c.gpr[RCX as usize] = 0;
        c.gpr[R8 as usize] = WQ_FLAG_BASE | 4 | WQ_FLAG_REUSE;
        c.gpr[R9 as usize] = 0xffff_ffff;
        c.gs_base = pth + 0xe0;
        crate::mem::init_gate_wait();
        crate::vm::vm_run_cpu(vm, t)
    }
}

/// Port of C `ocerz_hostwq_thread_exit` (src/syscall.c:3829): a host workqueue thread's guest thread run through
/// its exit when the host thread goes away.
pub(super) unsafe extern "C" fn hostwq_thread_exit(arg: *mut c_void) {
    let region = arg as u64;
    let vm = G_HOSTWQ_VM.load(Ordering::Relaxed);
    // SAFETY: the VM lives for the process.
    if vm.is_null() || unsafe { (*vm).exited } != 0 || region == 0 {
        return;
    }
    let pth = region + 0x1f_0000;
    if crate::mem::ld(pth + 0xd8, 8) == 0 {
        return;
    }
    // SAFETY: mach_thread_self(3); a cpu of this thread.
    unsafe {
        let kp = mach2::mach_init::mach_thread_self();
        crate::mem::ocerz_st(pth + 0xf8, 4, u64::from(kp));
        let mut t = fresh_worker_cpu(vm);
        wq_run_exit(vm, &raw mut *t, pth, kp);
        mach2::mach_port::mach_port_deallocate(mach2::traps::mach_task_self(), kp);
    }
}

/// Port of C `ocerz_hostwq_kevent_cb` (src/syscall.c:3850).
pub(super) extern "C" fn hostwq_kevent_cb(events: *mut *mut c_void, nevents: *mut i32) {
    G_HOSTWQ_TL_EVENTS.set(events);
    G_HOSTWQ_TL_NEVENTS.set(nevents);
    G_HOSTWQ_TL_EVCAP.set(WQ_KEVENT_LIST_LEN as i32);
    // SAFETY: the kernel's event list for this callback.
    unsafe {
        hostwq_bridge(
            WQ_FLAG_KEVENT,
            0,
            if events.is_null() { core::ptr::null() } else { *events },
            if nevents.is_null() { 0 } else { *nevents },
        );
        if !G_HOSTWQ_TL_NEVENTS.get().is_null() {
            if !nevents.is_null() {
                *nevents = 0;
            }
            G_HOSTWQ_TL_EVENTS.set(core::ptr::null_mut());
            G_HOSTWQ_TL_NEVENTS.set(core::ptr::null_mut());
        }
        if env_set!(c"OCERZ_REARMLOG")
            && !nevents.is_null()
            && *nevents > 0
            && !events.is_null()
            && !(*events).is_null()
        {
            for i in 0..*nevents as usize {
                let e = (*events).cast::<u8>().add(i * kev_stride() as usize);
                let r = |o: usize| e.add(o);
                diag!(
                    "ocerz: REARM[{}] filt={} ident={} flags={} fflags={} data={} udata={}\n",
                    i,
                    r(8).cast::<i16>().read_unaligned(),
                    Hx(r(0).cast::<u64>().read_unaligned()),
                    Hx(u64::from(r(0x0a).cast::<u16>().read_unaligned())),
                    Hx(u64::from(r(0x18).cast::<u32>().read_unaligned())),
                    r(0x20).cast::<i64>().read_unaligned(),
                    Hx(r(0x10).cast::<u64>().read_unaligned())
                );
            }
        }
    }
}

/// Port of C `ocerz_hostwq_workloop_cb` (src/syscall.c:3882).
pub(super) extern "C" fn hostwq_workloop_cb(workloop_id: *mut u64, events: *mut *mut c_void, nevents: *mut i32) {
    // SAFETY: the kernel's arguments for this callback.
    unsafe {
        let wlid = if workloop_id.is_null() { 0 } else { *workloop_id };
        if env_set!(c"OCERZ_ULOCKLOG") || env_set!(c"OCERZ_KEVID") {
            diag!("ocerz: HOSTWQ-WORKLOOP wlid={}\n", Hx(wlid));
        }
        G_HOSTWQ_TL_EVENTS.set(events);
        G_HOSTWQ_TL_NEVENTS.set(nevents);
        G_HOSTWQ_TL_EVCAP.set(WQ_KEVENT_LIST_LEN as i32);
        if env_set!(c"OCERZ_SPINLOG") {
            static DISP: AtomicU64 = AtomicU64::new(0);
            let d = DISP.fetch_add(1, Ordering::SeqCst) + 1;
            if d.is_multiple_of(5000) {
                let ne = if nevents.is_null() { 0 } else { *nevents };
                let ev: *const u8 = if events.is_null() {
                    core::ptr::null()
                } else {
                    (*events).cast()
                };
                let (mut f0, mut id0, mut dt0, mut ff0) = (0i16, 0u64, 0u64, 0u32);
                if !ev.is_null() && ne > 0 {
                    id0 = ev.cast::<u64>().read_unaligned();
                    f0 = ev.add(8).cast::<i16>().read_unaligned();
                    ff0 = ev.add(0x0c).cast::<u32>().read_unaligned();
                    dt0 = ev.add(0x20).cast::<u64>().read_unaligned();
                }
                diag!(
                    "ocerz: SPINLOG disp={} wlid={} dq={} nev={} ev0{{filt={} fflags={} id={} data={}}}\n",
                    d,
                    Hx(wlid),
                    Hx(if wlid != 0 { crate::mem::ld(wlid + 0x38, 8) } else { 0 }),
                    ne,
                    f0,
                    Hx(u64::from(ff0)),
                    Hx(id0),
                    Hx(dt0)
                );
            }
        }
        hostwq_bridge(
            WQ_FLAG_WORKLOOP | WQ_FLAG_KEVENT,
            wlid,
            if events.is_null() { core::ptr::null() } else { *events },
            if nevents.is_null() { 0 } else { *nevents },
        );
        if !G_HOSTWQ_TL_NEVENTS.get().is_null() {
            if !nevents.is_null() {
                *nevents = 0;
            }
            G_HOSTWQ_TL_EVENTS.set(core::ptr::null_mut());
            G_HOSTWQ_TL_NEVENTS.set(core::ptr::null_mut());
        }
    }
}

/// Port of C `ocerz_hostwq_register` (src/syscall.c:3921): the host workqueue's callbacks registered once.
///
/// # Safety
///
/// `vm` must live for the process.
pub(super) unsafe fn hostwq_register(vm: *mut Vm) {
    static DONE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    let mut done = DONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !*done {
        // SAFETY: per the contract.
        unsafe { crate::jit::jit_thread_appears(vm) };
        *done = true;
        G_HOSTWQ_VM.store(vm, Ordering::Relaxed);
        // SAFETY: libpthread's registration with callbacks of this module.
        let rc = unsafe {
            _pthread_workqueue_init_with_workloop(hostwq_queue_cb, hostwq_kevent_cb, hostwq_workloop_cb, 0, 0)
        };
        if rc == 0 {
            crate::vm::unstick_start();
        }
        if getenv_set(c"OCERZ_HOSTWQ_LOG") {
            diag!("ocerz: HOSTWQ registered rc={}\n", rc);
        }
    }
}

/// Port of C `sys_kevent_id` (src/syscall.c:3940).
///
/// # Safety
///
/// `vm` and `cpu` valid.
#[allow(clippy::too_many_lines)]
pub(super) unsafe fn sys_kevent_id(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    use crate::mem::ld;
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let stride = kev_stride();
        if hostwq_on() != 0 {
            hostwq_register(vm);
            let mut fa = *a;
            let rsp = c.gpr[crate::cpu::RSP as usize];
            fa[6] = ld(rsp + 8, 8);
            fa[7] = ld(rsp + 16, 8);
            if env_set!(c"OCERZ_WSIG") && a[1] != 0 && a[2] as i32 > 0 {
                for i in 0..(a[2] as i32).min(8) as u64 {
                    let k = a[1] + i * stride;
                    let filt = ld(k + 0x08, 2) as i16;
                    if filt != -8 && filt != -7 {
                        continue;
                    }
                    diag!(
                        "ocerz: KEVREG[{}] filt={} flags={} fflags={} ident={} udata={} ext0={} ext1={} (ext0 g={})\n",
                        i,
                        filt,
                        Hx(ld(k + 0x0a, 2)),
                        Hx(ld(k + 0x18, 4)),
                        Hx(ld(k, 8)),
                        Hx(ld(k + 0x10, 8)),
                        Hx(ld(k + 0x28, 8)),
                        Hx(ld(k + 0x30, 8)),
                        crate::mem::ocerz_addr_committed(ld(k + 0x28, 8))
                    );
                }
            }
            for i in [1, 3, 5, 6] {
                if fa[i] != 0 {
                    fa[i] = g2h_u64(fa[i]);
                }
            }
            let (mut ret2, mut err) = (0u64, 0i32);
            let kid_log = env_set!(c"OCERZ_ULOCKLOG");
            let (mut chg0f, mut chg0fl, mut chg0id) = (0i32, 0u32, 0u64);
            if kid_log && a[1] != 0 && a[2] as i32 > 0 {
                chg0f = i32::from(ld(a[1] + 0x08, 2) as i16);
                chg0fl = u32::from(ld(a[1] + 0x0a, 2) as u16);
                chg0id = ld(a[1], 8);
            }
            if env_set!(c"OCERZ_KEVLOG") && a[2] as i32 == 0 && a[4] as i64 > 0 {
                diag!(
                    "ocerz: KEVIDWAIT-ENTER[{}] cpu#{} id={} nev={} flags={} caller={}\n",
                    libc::getpid(),
                    c.cpu_number as u32,
                    Hx(a[0]),
                    a[4] as i64,
                    Hx(fa[7]),
                    Hx(ld(rsp, 8))
                );
            }
            c.block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
            let r = crate::sys_raw::host_syscall(375, &fa, &raw mut ret2, &raw mut err);
            c.block_since_ns = 0;
            if kid_log {
                diag!(
                    "ocerz: KEVID[{}] cpu#{} id={} nchg={} nev={} flags={} chg0{{id={} filt={} fl={}}} -> r={} err={}\n",
                    libc::getpid(),
                    c.cpu_number as u32,
                    Hx(a[0]),
                    a[2] as i64,
                    a[4] as i64,
                    Hx(fa[7]),
                    Hx(chg0id),
                    chg0f,
                    Hx(u64::from(chg0fl)),
                    r as i64,
                    err
                );
            }
            if env_set!(c"OCERZ_DQDUMP") && chg0f == -17 {
                wl_dqdump(c"ARM".as_ptr(), a[0], c.cpu_number as u32, 0);
            }
            if err == 0 && r as i64 > 0 && a[3] != 0 {
                bridge_event_msgs(a[3], r, c"kevid");
            }
            if err != 0 {
                ret_err(cpu, r);
            } else {
                ret_ok(cpu, r);
            }
            return crate::interp::STEP_OK as i32;
        }
        if getenv_set(c"OCERZ_KEVENT_WORKER") {
            let changelist = a[1];
            let nchanges = a[2] as i32;
            if nchanges > 0
                && changelist != 0
                && G_WQ_RUNNING.load(Ordering::SeqCst) == 0
                && wl_try_acquire(a[0]) != 0
                && spawn_workloop_worker(vm, cpu, a[0], changelist, nchanges) != 0
            {
                wl_release(a[0]);
            }
        }
        if env_set!(c"OCERZ_MACHMSG") {
            let some = a[1] != 0 && a[2] as i32 > 0;
            let filt0 = if some { i32::from(ld(a[1] + 0x08, 2) as i16) } else { 0 };
            let id0 = if some { ld(a[1], 8) } else { 0 };
            diag!(
                "ocerz: KEVID-STUB[{}] wl={} nchg={} nev={} filt0={} ident0={} (dropped)\n",
                libc::getpid(),
                Hx(a[0]),
                a[2] as i64,
                a[4] as i64,
                filt0,
                Hx(id0)
            );
        }
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_kevent_qos` (src/syscall.c:4043).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn sys_kevent_qos(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    use crate::mem::ld;
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let rsp = c.gpr[crate::cpu::RSP as usize];
        let kq_flags = ld(rsp + 16, 8);
        if getenv_set(c"OCERZ_MGRPROBE") && kq_flags & 0x20 != 0 {
            let nch = a[2] as i32;
            let cl = a[1];
            let mut s = format!(
                "ocerz: KQWORKQ[{}] flags={} nchg={} nev={}",
                libc::getpid(),
                Hx(kq_flags),
                nch,
                a[4] as i64
            );
            let mut i = 0;
            while i < nch && i < 4 && cl != 0 {
                let k = cl + i as u64 * kev_stride();
                s.push_str(&format!(
                    " [{}]{{id={} filt={} fl={} qos={} fflags={}}}",
                    i,
                    Hx(ld(k, 8)),
                    ld(k + 0x08, 2) as i16,
                    Hx(ld(k + 0x0a, 2) as u16 as u64),
                    Hx(ld(k + 0x0c, 4) as u32 as u64),
                    Hx(ld(k + 0x18, 4) as u32 as u64)
                ));
                i += 1;
            }
            diag!("{}\n", s);
        }
        let fwd_workq = !env_set!(c"OCERZ_NO_FWD_WORKQ");
        if hostwq_on() != 0 && (kq_flags & 0x20 == 0 || fwd_workq) {
            hostwq_register(vm);
            let mut fa = *a;
            fa[6] = ld(rsp + 8, 8);
            fa[7] = kq_flags;
            for i in [1, 3, 5, 6] {
                if fa[i] != 0 {
                    fa[i] = g2h_u64(fa[i]);
                }
            }
            let (mut ret2, mut err) = (0u64, 0i32);
            c.block_since_ns = crate::util::clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW);
            let r = crate::sys_raw::host_syscall(374, &fa, &raw mut ret2, &raw mut err);
            c.block_since_ns = 0;
            if err == 0 && r as i64 > 0 && a[3] != 0 {
                bridge_event_msgs(a[3], r, c"kevqos");
            }
            if err != 0 {
                ret_err(cpu, r);
            } else {
                ret_ok(cpu, r);
            }
            return crate::interp::STEP_OK as i32;
        }
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sys_bsdthread_create` (src/syscall.c:4107): a guest pthread on a new host thread; returns once the
/// new thread has published its kernel port.
///
/// # Safety
///
/// `vm` and `cpu` valid.
#[allow(clippy::too_many_lines)]
pub(super) unsafe fn sys_bsdthread_create(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    use crate::cpu::{R8, R9, RCX, RDI, RDX, RSI, RSP};
    // SAFETY: per the contract; the worker record goes to the new thread, which takes `pub_` off it before
    // signalling, so the publication record on this stack outlives its use.
    unsafe {
        if getenv_set(c"OCERZ_HOSTMASKLOG") {
            let cv = host_mask_bits();
            if cv != 0 {
                diag!(
                    "ocerz: HOSTMASK-CREATOR[{}] cpu#{} creating a thread with {} blocked rip={}\n",
                    libc::getpid(),
                    (*cpu).cpu_number as u32,
                    Hx(u64::from(cv)),
                    Hx((*cpu).rip)
                );
            }
        }
        let (func, funarg, stack, pth, flags) = (a[0], a[1], a[2], a[3], a[4]);
        let pthread_start = G_PTHREAD_START.load(Ordering::Acquire);
        if pthread_start == 0 {
            ret_err(cpu, ENOTSUP_V);
            return crate::interp::STEP_OK as i32;
        }
        crate::jit::jit_thread_appears(vm);
        let w: *mut OcerzWorker = libc::calloc(1, size_of::<OcerzWorker>()).cast();
        if w.is_null() {
            ret_err(cpu, ENOMEM_V);
            return crate::interp::STEP_OK as i32;
        }
        (*w).vm = vm;
        core::ptr::copy_nonoverlapping(cpu, &raw mut (*w).cpu, 1);
        let t = &mut (*w).cpu;
        cpu_fresh_thread_state(t);
        t.ras_top = 0;
        t.ras = core::mem::zeroed();
        t.terminated = 0;
        t.cpu_number = next_cpu_number();
        t.rip = pthread_start;
        t.gpr[RSP as usize] = stack;
        t.gpr[RDI as usize] = pth;
        t.gpr[RSI as usize] = 0;
        t.gpr[RDX as usize] = func;
        t.gpr[RCX as usize] = funarg;
        t.gpr[R8 as usize] = stack;
        t.gpr[R9 as usize] = flags | 0x1000_0000;
        t.gs_base = pth + 0xe0;
        if env_set!(c"OCERZ_TERMLOG") {
            diag!(
                "ocerz: TCREATE[{}] cpu#{} stack={} pth={} gs={}\n",
                libc::getpid(),
                t.cpu_number as u32,
                Hx(stack),
                Hx(pth),
                Hx(t.gs_base)
            );
        }
        t.sig_altstack_sp = 0;
        t.sig_altstack_size = 0;
        t.sig_pending = 0;
        t.sig_stop_n = 0;
        t.sig_on_stack = 0;
        t.sig_last_fault = 0;
        t.sig_repeat = 0;
        if getenv_set(c"OCERZ_SIGTRACE") || getenv_set(c"OCERZ_THREADLOG") {
            diag!(
                "ocerz: THREADCREATE start={} func={} arg={} pth={} comm(pth)={} stack={} flags={} icount={}\n",
                Hx(pthread_start),
                Hx(func),
                Hx(funarg),
                Hx(pth),
                crate::mem::ocerz_addr_committed(pth),
                Hx(stack),
                Hx(flags),
                Hx((*vm).insn_count)
            );
        }
        crate::mem::ocerz_st(pth + 0xe0, 8, pth);
        let mut pub_: OcerzWorkerPub = core::mem::zeroed();
        libc::pthread_mutex_init(&raw mut pub_.m, core::ptr::null());
        libc::pthread_cond_init(&raw mut pub_.c, core::ptr::null());
        pub_.published = 0;
        (*w).pub_ = &raw mut pub_;
        if !spawn_thread(worker_entry, w.cast(), 16 << 20) {
            libc::free(w.cast());
            ret_err(cpu, ENOMEM_V);
            return crate::interp::STEP_OK as i32;
        }
        libc::pthread_mutex_lock(&raw mut pub_.m);
        while core::ptr::read_volatile(&raw const pub_.published) == 0 {
            libc::pthread_cond_wait(&raw mut pub_.c, &raw mut pub_.m);
        }
        libc::pthread_mutex_unlock(&raw mut pub_.m);
        libc::pthread_mutex_destroy(&raw mut pub_.m);
        libc::pthread_cond_destroy(&raw mut pub_.c);
        crate::vm::unstick_start();
        ret_ok(cpu, pth);
    }
    crate::interp::STEP_OK as i32
}

/// C `OCERZ_UL_UNFAIR_LOCK`, `OCERZ_ULF_WAKE_ALL` and `OCERZ_ULF_WAKE_ALLOW_NON_OWNER` (src/syscall.c:4201).
const UL_UNFAIR_LOCK: u64 = 0x2;

const ULF_WAKE_ALL: u64 = 0x100;

const ULF_WAKE_ALLOW_NON_OWNER: u64 = 0x400;

/// Port of C `ocerz_bsdthread_sema_is_port` (src/syscall.c:4205).
pub(super) fn bsdthread_sema_is_port(value: u64) -> i32 {
    i32::from(value == u64::from(value as u32) && value & 3 == 3)
}

/// Port of C `ocerz_pe_stack_dump` (src/syscall.c:4210): a Wine thread's Windows stack, by module, from its
/// TEB's syscall frame.
///
/// # Safety
///
/// `cpu` valid and `tag` a C string.
pub unsafe fn pe_stack_dump(cpu: *mut Cpu, tag: *const c_char) {
    use crate::mem::ld;
    // SAFETY: per the contract.
    let c = unsafe { &*cpu };
    let tsd = c.gs_base;
    if tsd == 0 {
        return;
    }
    let bad = |t: u64| !(0x10000..=0x7fff_ffff_ffff).contains(&t) || t & 0xfff != 0;
    let mut teb = ld(tsd + 0x30, 8);
    if bad(teb) {
        teb = c.wine_teb_base;
    }
    if bad(teb) || ld(teb + 0x30, 8) != teb {
        return;
    }
    let wtid = ld(teb + 0x48, 8);
    let sbase = ld(teb + 8, 8);
    let sf = ld(teb + 0x378, 8);
    // SAFETY: per the contract.
    let mut line = format!(
        "ocerz: {}[{}] cpu#{} wtid={}",
        // SAFETY: a NUL-terminated string, not null.
        unsafe { cs(tag) },
        // SAFETY: getpid(2) has no preconditions.
        unsafe { libc::getpid() },
        c.cpu_number as u32,
        Hx(wtid)
    );
    if sf == 0 {
        line.push_str(" no-syscall-frame\n");
        diag!("{}", line);
        return;
    }
    let (rsp, rip) = (ld(sf + 0x88, 8), ld(sf + 0x70, 8));
    let (rcx, rdx) = (ld(sf + 0x10, 8), ld(sf + 0x18, 8));
    let sid = ld(sf + 0xb0, 4) as u32;
    let mut mods: Vec<(u64, u64, String)> = Vec::new();
    let peb = ld(teb + 0x60, 8);
    let ldr = if peb != 0 { ld(peb + 0x18, 8) } else { 0 };
    if ldr != 0 {
        let head = ldr + 0x10;
        let mut e = ld(head, 8);
        while e != 0 && e != head && mods.len() < 160 {
            let base = ld(e + 0x30, 8);
            let size = ld(e + 0x40, 8) & 0xffff_ffff;
            let len = ld(e + 0x58, 2) as u32 / 2;
            let buf = ld(e + 0x60, 8);
            let mut name = String::new();
            let mut k = 0;
            while k < len && k < 23 && buf != 0 {
                let ch = ld(buf + 2 * u64::from(k), 2) as u32;
                name.push(if (0x20..0x7f).contains(&ch) {
                    ch as u8 as char
                } else {
                    '?'
                });
                k += 1;
            }
            mods.push((base, size, name));
            e = ld(e, 8);
        }
    }
    line.push_str(&format!(
        " sid={} rcx={} rdx={} rsp={}",
        Hx(u64::from(sid)),
        Hx(rcx),
        Hx(rdx),
        Hx(rsp)
    ));
    let mut hits = 0;
    let mut i = -1i64;
    while i < 400 && hits < 48 {
        let w = if i < 0 {
            rip
        } else {
            let at = rsp + 8 * i as u64;
            if sbase != 0 && at >= sbase {
                break;
            }
            ld(at, 8)
        };
        if let Some((base, _, name)) = mods.iter().find(|(b, s, _)| w >= *b && w < b + s) {
            line.push_str(&format!(
                " {}{}+{}",
                if i < 0 { "rip=" } else { "" },
                name,
                Hx(w - base)
            ));
            hits += 1;
        }
        i += 1;
    }
    line.push('\n');
    if line.len() > 4095 {
        line.truncate(4094);
        line.push('\n');
    }
    diag!("{}", line);
}

/// Port of C `exitlog_pe_stack` (src/syscall.c:4274).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn exitlog_pe_stack(cpu: *mut Cpu) {
    // SAFETY: per the contract.
    unsafe { pe_stack_dump(cpu, c"THREADEXIT-PE".as_ptr()) };
}

/// Port of C `sys_bsdthread_terminate` (src/syscall.c:4279).
///
/// # Safety
///
/// `vm` and `cpu` valid.
pub(super) unsafe fn sys_bsdthread_terminate(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        if getenv_set(c"OCERZ_EXITLOG") {
            diag!(
                "ocerz: THREADEXIT[{}] cpu#{} rip={} free={}+{} kport={} sema={} gs={} quit={}/{} usr1={}/{} bt:{}\n",
                libc::getpid(),
                c.cpu_number as u32,
                Hx(c.rip),
                Hx(a[0]),
                Hx(a[1]),
                Hx(a[2]),
                Hx(a[3]),
                Hx(c.gs_base),
                c.sig_host_rcvd[libc::SIGQUIT as usize],
                c.sig_delivered[libc::SIGQUIT as usize],
                c.sig_host_rcvd[libc::SIGUSR1 as usize],
                c.sig_delivered[libc::SIGUSR1 as usize],
                fp_chain(c.gpr[crate::cpu::RBP as usize], 8, false)
            );
            exitlog_pe_stack(cpu);
        }
        if env_set!(c"OCERZ_TERMLOG") {
            diag!(
                "ocerz: TERM[{}] cpu#{} freeaddr={} freesize={} kport={} sema={}\n",
                libc::getpid(),
                c.cpu_number as u32,
                Hx(a[0]),
                Hx(a[1]),
                Hx(a[2]),
                Hx(a[3])
            );
        }
        let sema_or_ulock = a[3];
        if sema_or_ulock != 0 && bsdthread_sema_is_port(sema_or_ulock) != 0 {
            semaphore_signal(sema_or_ulock as u32);
        } else if sema_or_ulock != 0 {
            crate::mem::ocerz_st(sema_or_ulock, 4, u64::from(a[2] as u32 & !3));
            let wa = [
                UL_UNFAIR_LOCK | ULF_WAKE_ALL | ULF_WAKE_ALLOW_NON_OWNER,
                g2h_u64(sema_or_ulock),
                0,
                0,
                0,
                0,
                0,
                0,
            ];
            let mut err = 0;
            crate::sys_raw::host_syscall(516, &wa, core::ptr::null_mut(), &raw mut err);
        }
        if a[0] != 0 && a[1] != 0 && a[0].wrapping_add(a[1]) > a[0] {
            invalidate_guest_mapping(vm, a[0], a[1]);
            crate::mem::unmap(a[0], a[1]);
        }
        c.terminated = 1;
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `guest_sigact_store_user` (src/syscall.c:4332).
///
/// # Safety
///
/// `sa` valid.
pub(super) unsafe fn guest_sigact_store_user(oact: u64, sa: *const GuestSigact) {
    // SAFETY: per the contract.
    let sa = unsafe { &*sa };
    crate::mem::ocerz_st(oact, 8, sa.handler);
    crate::mem::ocerz_st(oact + 8, 4, u64::from(sa.mask as u32));
    crate::mem::ocerz_st(oact + 12, 4, u64::from(sa.flags));
}

/// Port of C `guest_sigact_install` (src/syscall.c:4339).
pub(super) fn guest_sigact_install(sig: i32, handler: u64, tramp: u64, mask: u32, flags: u32) {
    // SAFETY: the table is written by sigaction calls, as in C.
    let s = unsafe { &mut (*GUEST_SIGACT.get())[sig as usize] };
    s.handler = handler;
    s.tramp = tramp;
    s.mask = u64::from(mask);
    s.flags = flags;
    crate::vm::vm_mirror_host_signal(
        sig,
        match handler {
            0 => 0,
            1 => 1,
            _ => 2,
        },
    );
}

/// Port of C `guest_sig_catchable` (src/syscall.c:4349).
pub(super) fn guest_sig_catchable(sig: i32) -> i32 {
    if sig <= 0 || sig as u64 >= NSIG {
        return 0;
    }
    // SAFETY: read as C read it.
    let s = unsafe { &(*GUEST_SIGACT.get())[sig as usize] };
    i32::from(s.handler > 1 && s.tramp != 0)
}

/// Port of C `sys_sigaction` (src/syscall.c:4355).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_sigaction(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    use crate::mem::ld;
    let sig = a[0] as i32;
    let (act, oact) = (a[1], a[2]);
    let in_range = sig >= 0 && (sig as u64) < NSIG;
    // SAFETY: per the contract; the table is indexed in range.
    unsafe {
        if oact != 0 && in_range {
            guest_sigact_store_user(oact, &raw const (*GUEST_SIGACT.get())[sig as usize]);
        }
        if act != 0 && in_range {
            guest_sigact_install(
                sig,
                ld(act, 8),
                ld(act + 8, 8),
                ld(act + 16, 4) as u32,
                ld(act + 20, 4) as u32,
            );
        }
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// C `GUEST_SELFSIG_HOST` (src/syscall.c:4374).
pub(super) const GUEST_SELFSIG_HOST: u64 = 0u64;

/// C `GUEST_SELFSIG_PENDING` (src/syscall.c:4375).
pub(super) const GUEST_SELFSIG_PENDING: u64 = 1u64;

/// C `GUEST_SELFSIG_DELIVERED` (src/syscall.c:4376).
pub(super) const GUEST_SELFSIG_DELIVERED: u64 = 2u64;

/// Port of C `guest_selfkill_routed` (src/syscall.c:4378).
pub(super) fn guest_selfkill_routed() -> i32 {
    i32::from(!env_set!(c"OCERZ_NO_GUEST_SELFKILL"))
}

/// Port of C `guest_abort_note` (src/syscall.c:4385).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn guest_abort_note(cpu: *mut Cpu) {
    // SAFETY: per the contract.
    let c = unsafe { &*cpu };
    diag!(
        "ocerz: GUEST-ABORT[{}] cpu#{} rip={} bt:{}\n",
        // SAFETY: getpid(2).
        unsafe { libc::getpid() },
        c.cpu_number as u32,
        Hx(c.rip),
        fp_chain(c.gpr[crate::cpu::RBP as usize], 10, true)
    );
}

/// Port of C `guest_self_signal` (src/syscall.c:4400): a signal a guest thread sends itself, made pending,
/// delivered, or (for an uncaught fatal one) the end of the process.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn guest_self_signal(cpu: *mut Cpu, signo: i32, defer: i32) -> i32 {
    let bit = 1u64 << (signo - 1);
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        if c.sig_mask & bit != 0 || (defer != 0 && guest_sig_catchable(signo) != 0) {
            atomic_u64(&raw mut c.sig_pending).fetch_or(bit, Ordering::SeqCst);
            return GUEST_SELFSIG_PENDING as i32;
        }
        if defer == 0 && ocerz_signal_deliver(cpu, signo, 0, 0, 0) != 0 {
            return GUEST_SELFSIG_DELIVERED as i32;
        }
        if matches!(signo, 3 | 4 | 5 | 6 | 7 | 8 | 10 | 11) {
            crate::vm::peek_dump("guest-abort");
            diag!(
                "ocerz: guest self-signal {} rip={} bt:{}\n",
                signo,
                Hx(c.rip),
                fp_chain(c.gpr[crate::cpu::RBP as usize], 16, true)
            );
            diag!(
                "ocerz: guest self-signal {}, no handler; exiting {}\n",
                signo,
                128 + signo
            );
            libc::_exit(128 + signo);
        }
    }
    GUEST_SELFSIG_HOST as i32
}

/// Port of C `ocerz_guest_thread_port_kill` (src/syscall.c:4440): pthread_kill by thread port from a bridged
/// call; 0, or -1 with the errno in `err`.
///
/// # Safety
///
/// `vm` and `cpu` valid, `err` writable.
pub unsafe fn guest_thread_port_kill(vm: *mut Vm, cpu: *mut Cpu, port: u64, sig: i32, err: *mut i32) -> i32 {
    let a = [port, u64::from(sig as u32), 0, 0, 0, 0, 0, 0];
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let (saved_rax, saved_flags) = (c.gpr[crate::cpu::RAX as usize], c.rflags);
        sys_pthread_kill(vm, cpu, &a);
        let c = &mut *cpu;
        *err = if c.rflags & 1 != 0 {
            c.gpr[crate::cpu::RAX as usize] as i32
        } else {
            0
        };
        c.gpr[crate::cpu::RAX as usize] = saved_rax;
        c.rflags = saved_flags;
        if *err != 0 { -1 } else { 0 }
    }
}

/// Port of C `sys_pthread_kill` (src/syscall.c:4452).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_pthread_kill(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    let signo = a[1];
    // SAFETY: per the contract.
    unsafe {
        if getenv_set(c"OCERZ_PTKILL") {
            let selfport = crate::sys_raw::host_mach_trap(27, a);
            diag!(
                "ocerz: PTKILL[{}] target={} signo={} self={} cross={} handler={}\n",
                libc::getpid(),
                Hx(a[0]),
                signo,
                Hx(selfport),
                i32::from(a[0] != 0 && a[0] != selfport),
                Hx(if signo < NSIG {
                    (*GUEST_SIGACT.get())[signo as usize].handler
                } else {
                    0
                })
            );
        }
        if signo == 6 {
            guest_abort_note(cpu);
        }
        let route = guest_selfkill_routed();
        let self_ = mach2::mach_init::mach_thread_self();
        let is_self = a[0] == 0 || a[0] == u64::from(self_);
        if self_ != 0 {
            mach2::mach_port::mach_port_deallocate(mach2::traps::mach_task_self(), self_);
        }
        if route != 0 && is_self && signo > 0 && signo < NSIG {
            ret_ok(cpu, 0);
            let how = guest_self_signal(cpu, signo as i32, 0);
            if how == GUEST_SELFSIG_PENDING as i32 || how == GUEST_SELFSIG_DELIVERED as i32 {
                return crate::interp::STEP_OK as i32;
            }
        }
        let mut err = 0;
        let r = crate::sys_raw::host_syscall(328, a, core::ptr::null_mut(), &raw mut err);
        if err != 0 {
            ret_err(cpu, r);
        } else {
            ret_ok(cpu, r);
        }
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `sigmask_trace_addr` (src/syscall.c:4482): an address by image and offset, for SIGMASK lines.
pub(super) fn sigmask_trace_addr(a: u64) -> String {
    let mut base = 0u64;
    // SAFETY: a lookup in the image list; the name is NUL-terminated.
    let n = unsafe { crate::dyld::dyld_name_for_addr(a, &raw mut base) };
    if n.is_null() {
        return format!(" {}", Hx(a));
    }
    // SAFETY: as above.
    let nb = unsafe { cstr_bytes(n) };
    let leaf = nb.rsplit(|&c| c == b'/').next().unwrap_or(nb);
    format!(" {}+{}", String::from_utf8_lossy(leaf), Hx(a.wrapping_sub(base)))
}

/// Port of C `sigmask_trace` (src/syscall.c:4493): OCERZ_SIGMASKLOG's report of a change to a wide mask.
///
/// # Safety
///
/// `cpu` valid and `how` a C string.
pub(super) unsafe fn sigmask_trace(cpu: *mut Cpu, how: *const c_char, old: u64, now: u64) {
    use crate::mem::{addr_readable as rd, ld};
    if !env_set!(c"OCERZ_SIGMASKLOG") || old == now || (now & 0xffff_ffff).count_ones() < 16 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = &*cpu;
        let mut s = format!(
            "ocerz: SIGMASK[{}] cpu#{} tid={} {} {} -> {} at",
            libc::getpid(),
            c.cpu_number as u32,
            Hx(c.host_tid),
            cs(how),
            Hx(old),
            Hx(now)
        );
        s.push_str(&sigmask_trace_addr(c.rip));
        let (sp, mut fp) = (c.gpr[crate::cpu::RSP as usize], c.gpr[crate::cpu::RBP as usize]);
        if rd(sp) != 0 && rd(sp + 7) != 0 {
            s.push_str(" ret:");
            s.push_str(&sigmask_trace_addr(ld(sp, 8)));
        }
        s.push_str(" chain:");
        let mut d = 0;
        while d < 12 && fp > 0x1000 && fp & 7 == 0 && rd(fp + 15) != 0 {
            s.push_str(&sigmask_trace_addr(ld(fp + 8, 8)));
            let nf = ld(fp, 8);
            if nf <= fp {
                break;
            }
            fp = nf;
            d += 1;
        }
        diag!("{}\n", s);
        pe_stack_dump(cpu, c"SIGMASK-PE".as_ptr());
    }
}

/// Port of C `guest_sigmask_apply` (src/syscall.c:4519): sigprocmask on the guest's own mask.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn guest_sigmask_apply(cpu: *mut Cpu, how: i32, set: u64, oset: u64) {
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let before = c.sig_mask;
        if oset != 0 {
            crate::mem::ocerz_st(oset, 4, u64::from(c.sig_mask as u32));
        }
        if set != 0 {
            let v = crate::mem::ld(set, 4) as u32 as u64;
            match how {
                1 => c.sig_mask |= v,
                2 => c.sig_mask &= !v,
                _ => c.sig_mask = v,
            }
        }
        let name = match how {
            1 => c"BLOCK",
            2 => c"UNBLOCK",
            _ => c"SETMASK",
        };
        sigmask_trace(cpu, name.as_ptr(), before, (*cpu).sig_mask);
    }
}

/// Port of C `sys_sigprocmask` (src/syscall.c:4536).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_sigprocmask(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        guest_sigmask_apply(cpu, a[0] as i32, a[1], a[2]);
        ret_ok(cpu, 0);
    }
    crate::interp::STEP_OK as i32
}

/// Port of C `guest_altstack_flags` (src/syscall.c:4544): SS_ONSTACK and SS_DISABLE as the guest sees them.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn guest_altstack_flags_local(cpu: *const Cpu) -> u32 {
    // SAFETY: per the contract.
    let c = unsafe { &*cpu };
    u32::from(c.sig_on_stack != 0)
        | if c.sig_altstack_sp == 0 && c.sig_altstack_size == 0 {
            0x4
        } else {
            0
        }
}

/// Port of C `guest_sigaltstack_apply` (src/syscall.c:4550); 0 or an errno.
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn guest_sigaltstack_apply(cpu: *mut Cpu, ss: u64, oss: u64) -> i32 {
    use crate::mem::{ld, ocerz_st as st};
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        if oss != 0 {
            st(oss, 8, c.sig_altstack_sp);
            st(oss + 8, 8, c.sig_altstack_size);
            st(oss + 16, 4, u64::from(guest_altstack_flags_local(cpu)));
        }
        if ss != 0 {
            let flags = ld(ss + 16, 4) as u32;
            if flags & 0x4 != 0 {
                c.sig_altstack_sp = 0;
                c.sig_altstack_size = 0;
            } else {
                if ld(ss + 8, 8) < DARWIN_MINSIGSTKSZ {
                    return libc::ENOMEM;
                }
                c.sig_altstack_sp = ld(ss, 8);
                c.sig_altstack_size = ld(ss + 8, 8);
                if c.sig_altstack_sp != 0 && c.sig_altstack_size != 0 {
                    crate::mem::protect(c.sig_altstack_sp, c.sig_altstack_size, 3);
                }
            }
        }
    }
    0
}

/// Port of C `sys_sigaltstack` (src/syscall.c:4578).
///
/// # Safety
///
/// `cpu` valid.
pub(super) unsafe fn sys_sigaltstack(_vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let err = guest_sigaltstack_apply(cpu, a[0], a[1]);
        if err != 0 {
            ret_err(cpu, err as u64);
        } else {
            ret_ok(cpu, 0);
        }
    }
    crate::interp::STEP_OK as i32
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

/// Port of C `ocerz_signal_deliver` (src/syscall.c:4610): builds the x86-64 signal frame (siginfo, ucontext,
/// mcontext) on the guest's stack or alternate stack and enters the handler's trampoline; 0 when the guest has
/// no handler for `sig`.
///
/// # Safety
///
/// `cpu` valid; its stack mapped.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_lines)]
pub unsafe extern "C" fn ocerz_signal_deliver(cpu: *mut Cpu, sig: i32, fault_addr: u64, si_code: i32, err: u32) -> i32 {
    use crate::cpu::{R8, R9, R10, R11, R12, R13, R14, R15, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
    use crate::mem::{ocerz_st as st, st128};
    // SAFETY: per the contract.
    unsafe {
        if (*cpu).mode32 != 0 && crate::m32::M32_ACTIVE.load(Ordering::Relaxed) != 0 {
            return crate::m32_libsystem::m32_signal_fault(cpu, sig, fault_addr, si_code, err);
        }
        if guest_sig_catchable(sig) == 0 {
            return 0;
        }
        let sa = (*GUEST_SIGACT.get())[sig as usize];
        let c = &mut *cpu;
        let src = G_OCERZ_DELIVER_SRC.get();
        G_OCERZ_DELIVER_SRC.set(0);
        if env_set!(c"OCERZ_WSIG") && c.sig_altstack_sp == 0 && crate::cpu::gs_is_teb_band(c.gs_base) == 0 {
            diag!(
                "ocerz: WSIG sig={} src={} faddr={} code={} gs={} rsp={} rip={} handler={} wteb={}\n",
                sig,
                src,
                Hx(fault_addr),
                si_code,
                Hx(c.gs_base),
                Hx(c.gpr[RSP as usize]),
                Hx(c.rip),
                Hx(sa.handler),
                Hx(c.wine_teb_base)
            );
        }
        let (asp, asz) = (c.sig_altstack_sp, c.sig_altstack_size);
        let sp_on_alt = asp != 0 && c.gpr[RSP as usize].wrapping_sub(asp) < asz;
        let old_on_stack = c.sig_on_stack;
        let use_alt = u64::from(sa.flags) & DARWIN_SA_ONSTACK != 0 && asp != 0 && old_on_stack == 0;
        if env_set!(c"OCERZ_SIGTRACE") {
            diag!(
                "ocerz:   altstk sig={} flags={} ONSTACK={} altsp={} altsz={} on_stack={} sp_on_alt={} -> use_alt={}\n",
                sig,
                Hx(u64::from(sa.flags)),
                i32::from(u64::from(sa.flags) & DARWIN_SA_ONSTACK != 0),
                Hx(c.sig_altstack_sp),
                Hx(c.sig_altstack_size),
                c.sig_on_stack,
                i32::from(sp_on_alt),
                i32::from(use_alt)
            );
        }
        let full = ldt_installed() != 0;
        let mcsize = if full { MCTX_FULL_SIZE } else { MCTX_SIZE };
        let fpoff = if full { MCTX_FULL_FP_OFF } else { MCTX_FP_OFF };
        let top = if use_alt {
            c.sig_altstack_sp + c.sig_altstack_size
        } else {
            c.gpr[RSP as usize]
        } - REDZONE;
        let mc = (top - mcsize) & !15;
        let uc = (mc - UCTX_SIZE) & !15;
        let si = (uc - SIGINFO_SIZE) & !15;
        let newsp = si - 8;
        core::ptr::write_bytes(crate::mem::ocerz_g2h(mc).cast::<u8>(), 0, mcsize as usize);
        core::ptr::write_bytes(crate::mem::ocerz_g2h(uc).cast::<u8>(), 0, UCTX_SIZE as usize);
        core::ptr::write_bytes(crate::mem::ocerz_g2h(si).cast::<u8>(), 0, SIGINFO_SIZE as usize);
        let trapno: u32 = if sig == libc::SIGSEGV || sig == libc::SIGBUS {
            14
        } else if sig == libc::SIGILL {
            6
        } else if sig == libc::SIGTRAP {
            3
        } else {
            0
        };
        st(mc, 4, u64::from(trapno));
        st(mc + 4, 4, u64::from(err));
        st(mc + 8, 8, fault_addr);
        for (k, r) in [
            RAX, RBX, RCX, RDX, RDI, RSI, RBP, RSP, R8, R9, R10, R11, R12, R13, R14, R15,
        ]
        .into_iter()
        .enumerate()
        {
            st(mc + 16 + 8 * k as u64, 8, c.gpr[r as usize]);
        }
        st(mc + 144, 8, c.rip);
        // A block can leave its flags as a record (cc_op) for the block after it, as a side exit does with the
        // compare its jcc tested, and a signal delivered between two blocks finds them there.  The frame takes
        // them as rflags: the handler's own blocks replace the record, and sigreturn gives back only the frame.
        crate::flags::ocerz_flags_materialize(cpu);
        let c = &mut *cpu;
        st(mc + 152, 8, c.rflags);
        st(mc + 160, 8, u64::from(c.cs_sel));
        if full {
            st(mc + MCTX_FULL_DS_OFF, 8, SEL_USER_DS64);
            st(mc + MCTX_FULL_DS_OFF + 8, 8, SEL_USER_DS64);
            st(mc + MCTX_FULL_DS_OFF + 16, 8, SEL_USER_DS64);
            st(mc + MCTX_FULL_DS_OFF + 24, 8, c.gs_base);
        }
        st(mc + fpoff + FP_MXCSR_OFF, 4, u64::from(c.mxcsr));
        for i in 0..16 {
            st128(mc + fpoff + FP_XMM_OFF + i as u64 * 16, c.xmm.0[i]);
        }
        for i in 0..16 {
            st128(mc + fpoff + FP_YMMH_OFF + i as u64 * 16, c.ymmh.0[i]);
        }
        let old_mask = c.sig_mask;
        st(uc, 4, u64::from(old_on_stack != 0));
        st(uc + 4, 4, u64::from(old_mask as u32));
        st(uc + 8, 8, c.sig_altstack_sp);
        st(uc + 16, 8, c.sig_altstack_size);
        st(uc + 24, 4, u64::from(c.sig_on_stack != 0));
        st(uc + 40, 8, mcsize);
        st(uc + 48, 8, mc);
        st(uc + 56, 8, c.gs_base);
        st(uc + 64, 8, c.fs_base);
        st(uc + 72, 8, UCTX_SEGBASE_COOKIE);
        st(si, 4, u64::from(sig as u32));
        st(si + 8, 4, u64::from(si_code as u32));
        st(si + 24, 8, fault_addr);
        c.gpr[RDI as usize] = sa.handler;
        c.gpr[RDX as usize] = u64::from(sig as u32);
        c.gpr[RCX as usize] = si;
        c.gpr[R8 as usize] = uc;
        c.gpr[R9 as usize] = uc;
        c.gpr[RSP as usize] = newsp;
        c.rip = sa.tramp;
        c.mode32 = 0;
        c.cs_sel = SEL_USER_CS64 as u16;
        c.seg_sel[crate::decode::SREG_CS as usize] = SEL_USER_CS64 as u16;
        if use_alt {
            c.sig_on_stack = 1;
        }
        c.sig_mask = old_mask | sa.mask;
        if u64::from(sa.flags) & DARWIN_SA_NODEFER == 0 && sig > 0 {
            c.sig_mask |= 1u64 << (sig - 1);
        }
        let now = c.sig_mask;
        sigmask_trace(
            cpu,
            if sig == 30 { c"DELIVER-USR1" } else { c"DELIVER" }.as_ptr(),
            old_mask,
            now,
        );
    }
    1
}

/// C `static SysRingEntry * g_bigring` (src/syscall.c:4731).
pub(super) static G_BIGRING: core::sync::atomic::AtomicPtr<CpuSysring> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_bigring_n` (src/syscall.c:4732).
pub(super) static G_BIGRING_N: AtomicU32 = AtomicU32::new(0);

/// C `static uint32_t g_bigring_mask` (src/syscall.c:4732).
pub(super) static G_BIGRING_MASK: AtomicU32 = AtomicU32::new(0);

/// The fatal message of a guest thread whose run ended in a fatal step; the process exits 125.
fn worker_fatal(cpu_number: u32) -> ! {
    // SAFETY: getpid(2); the summary is a NUL-terminated buffer set at startup.
    unsafe {
        diag!(
            "ocerz: fatal on guest thread cpu#{}; exiting process {} \"{}\"\n",
            cpu_number,
            libc::getpid(),
            cs(crate::globals::CMDLINE_SUMMARY.get().cast::<c_char>())
        );
        libc::exit(125)
    }
}

/// A detached host thread with a stack of `stack` bytes running `f(arg)`; false when it could not be made.
///
/// # Safety
///
/// `arg` must stay valid for `f`.
pub(super) unsafe fn spawn_thread(
    f: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
    stack: usize,
) -> bool {
    // SAFETY: pthread_attr(3) and pthread_create(3) with a live attribute; per the contract.
    unsafe {
        let mut attr: libc::pthread_attr_t = core::mem::zeroed();
        libc::pthread_attr_init(&raw mut attr);
        libc::pthread_attr_setstacksize(&raw mut attr, stack);
        libc::pthread_attr_setdetachstate(&raw mut attr, libc::PTHREAD_CREATE_DETACHED);
        let mut th: libc::pthread_t = core::mem::zeroed();
        let rc = libc::pthread_create(&raw mut th, &raw const attr, f, arg);
        libc::pthread_attr_destroy(&raw mut attr);
        rc == 0
    }
}

/// C `static char buf[1024]` of `ocerz_self_path`.
static SELF_PATH: crate::util::RacyCell<[c_char; 1024]> = crate::util::RacyCell::new([0; 1024]);

unsafe extern "C" {
    fn _NSGetExecutablePath(buf: *mut c_char, bufsize: *mut u32) -> i32;
    fn posix_spawn_file_actions_addinherit_np(fa: *mut libc::posix_spawn_file_actions_t, fd: i32) -> i32;
    static mut environ: *const *const c_char;
}

/// C `static char lowbase_kv[40]`, `topbase_kv[40]` and `mode_kv[]` of `env_inject_lowbase`.
static LOWBASE_KV: crate::util::RacyCell<[c_char; 40]> = crate::util::RacyCell::new([0; 40]);

static TOPBASE_KV: crate::util::RacyCell<[c_char; 40]> = crate::util::RacyCell::new([0; 40]);

/// C `SPAWN_FLAGS_PUBLIC` (src/syscall.c:1844).
const SPAWN_FLAGS_PUBLIC: i16 = 0x44cf;

/// A libc function looked up once by name (C's lazily set static function pointers).
fn dlsym_once(cell: &std::sync::OnceLock<usize>, name: &core::ffi::CStr) -> usize {
    // SAFETY: dlsym(3) in the default namespace.
    *cell.get_or_init(|| unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) } as usize)
}

/// Spawns `path` with `argv` (and the given file actions), waits for it, and returns its wait status, or None
/// when it could not be started.
///
/// # Safety
///
/// `argv` must be a NULL-terminated vector of C strings; `fa` null or initialised.
unsafe fn spawn_wait(
    path: &core::ffi::CStr,
    argv: &[*mut c_char],
    fa: *const libc::posix_spawn_file_actions_t,
) -> Option<i32> {
    // SAFETY: per the contract.
    unsafe {
        let mut pid: libc::pid_t = 0;
        if libc::posix_spawn(
            &raw mut pid,
            path.as_ptr(),
            fa,
            core::ptr::null(),
            argv.as_ptr(),
            environ.cast(),
        ) != 0
            || pid <= 0
        {
            return None;
        }
        let mut status = 0;
        while libc::waitpid(pid, &raw mut status, 0) < 0 && errno() == libc::EINTR {}
        Some(status)
    }
}

/// A PlistBuddy command built from Rust text.
///
/// # Safety
///
/// `path` must be a C string; `out` null or `outsz` bytes.
unsafe fn plb(path: *const c_char, cmd: &str, out: *mut c_char, outsz: usize) -> bool {
    let c = crate::util::to_cstring(cmd.as_bytes());
    // SAFETY: per the contract.
    unsafe { plistbuddy(path, c.as_ptr(), out, outsz) != 0 }
}

/// The host's signal mask as a bit set of signals 1..31 (the HOSTMASK diagnostics).
pub(super) fn host_mask_bits() -> u32 {
    let mut hv = 0u32;
    // SAFETY: pthread_sigmask(3) reading into a local set.
    unsafe {
        let mut hm: libc::sigset_t = core::mem::zeroed();
        if libc::pthread_sigmask(libc::SIG_BLOCK, core::ptr::null(), &raw mut hm) == 0 {
            for sg in 1..32 {
                if libc::sigismember(&raw const hm, sg) != 0 {
                    hv |= 1 << sg;
                }
            }
        }
    }
    hv
}

/// C `OCERZ_PTHREAD_COOKIE` (src/syscall.c:2470).
pub(super) const PTHREAD_COOKIE: u64 = 0x7ff8_436b_d690;

/// C `OCERZ_PTHREAD_TSD_SLOT_QOS` (src/syscall.c:2647).
const PTHREAD_TSD_SLOT_QOS: libc::pthread_key_t = 4;

/// The QoS index (1..=6) a pthread priority carries; 4 when it carries none.
fn qos_index(prio: u64) -> u64 {
    let qosbits = ((prio >> 8) & 0x3fff) as u32;
    let i = if qosbits != 0 { qosbits.trailing_zeros() + 1 } else { 4 };
    u64::from(i.clamp(1, 6))
}

/// A worker's cpu started from `cpu` with fresh signal state.
fn worker_signals_reset(t: &mut Cpu) {
    t.sig_altstack_sp = 0;
    t.sig_altstack_size = 0;
    t.sig_mask = 0;
    t.sig_pending = 0;
    t.sig_stop_n = 0;
    t.sig_on_stack = 0;
    t.sig_last_fault = 0;
    t.sig_repeat = 0;
}

unsafe extern "C" {
    fn _pthread_workqueue_init_with_workloop(
        queue_func: extern "C" fn(u64),
        kevent_func: extern "C" fn(*mut *mut c_void, *mut i32),
        workloop_func: extern "C" fn(*mut u64, *mut *mut c_void, *mut i32),
        offset: i32,
        flags: i32,
    ) -> i32;
}

/// `MACH_MSG_OOL_PORTS_DESCRIPTOR`.
const MACH_MSG_OOL_PORTS_DESCRIPTOR: u8 = 2;

unsafe extern "C" {
    fn mach_msg_destroy(msg: *mut c_void);
}

/// The host timebase as (numer, denom), 1/1 when it cannot be read.
fn timebase() -> (u64, u64) {
    static TB: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    *TB.get_or_init(|| {
        let mut tb = mach2::mach_time::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: mach_timebase_info(3) into a local record.
        if unsafe { mach2::mach_time::mach_timebase_info(&raw mut tb) } != 0 || tb.numer == 0 || tb.denom == 0 {
            (1, 1)
        } else {
            (u64::from(tb.numer), u64::from(tb.denom))
        }
    })
}

/// C `TC_POLICY_FLAVOR(f)` (src/syscall.c:2960): THREAD_TIME_CONSTRAINT_POLICY and its _WITH_PRIORITY form.
fn tc_policy_flavor(f: u32) -> bool {
    f == 2 || f == 10
}

unsafe extern "C" {
    fn mach_absolute_time() -> u64;
}

/// C `commpage_timeofday_refresh`'s statics.
static TOD_BUSY: AtomicBool = AtomicBool::new(false);

static TOD_PREV_TICK: AtomicU64 = AtomicU64::new(0);

static TOD_PREV_REAL: AtomicU64 = AtomicU64::new(0);

static TOD_SCALE: AtomicU64 = AtomicU64::new(0);

/// The host address of a guest address.
pub(super) fn g2h_u64(ga: u64) -> u64 {
    // SAFETY: address arithmetic.
    unsafe { crate::mem::ocerz_g2h(ga) as u64 }
}

/// A zeroed worker cpu of `vm` with the reset FPU state C gave its stack copy.
fn fresh_worker_cpu(vm: *mut Vm) -> Box<Cpu> {
    // SAFETY: all-zero bytes are a valid `Cpu`.
    let mut t = unsafe { Box::<Cpu>::new_zeroed().assume_init() };
    t.vm = vm;
    t.mxcsr = 0x1f80;
    t.fcw = 0x037f;
    t.cpu_number = next_cpu_number();
    t
}

/// The worker region of this host thread, mapped on first use and freed at thread exit.
fn hostwq_region() -> u64 {
    let mut region = G_HOSTWQ_TL_REGION.get();
    if region == 0 {
        region = crate::mem::ocerz_map_anywhere(0x20_0000, libc::PROT_READ | libc::PROT_WRITE);
        if region == 0 {
            return 0;
        }
        G_HOSTWQ_TL_REGION.set(region);
        hostwq_mark_region(region);
    }
    region
}

/// The mach messages that arrived as kevents of a host kevent call copied into guest memory.
fn bridge_event_msgs(evs: u64, r: u64, tag: &core::ffi::CStr) {
    use crate::mem::{ld, ocerz_st as st};
    let stride = kev_stride();
    let got = (r as i64).min(64) as u64;
    for i in 0..got {
        let ev = evs + i * stride;
        if ld(ev + 0x08, 2) as i16 != -8 {
            continue;
        }
        let hb = ld(ev + 0x28, 8);
        let s = ld(ev + 0x30, 8);
        let gb = bridge_mach_msg(hb, s);
        if gb != 0 {
            st(ev + 0x28, 8, gb);
        } else if hb != 0 {
            st(ev + 0x28, 8, 0);
        }
    }
    // SAFETY: a C string literal.
    unsafe { shadow_scan(tag.as_ptr(), r, evs, got * stride) };
}

unsafe extern "C" {
    fn semaphore_signal(semaphore: u32) -> i32;
}

/// The return addresses of the frame-pointer chain from `fp`, as " 0x..." words: at most `max`, stopping at a
/// frame at or below 0x1000 or one that does not move up.
pub(super) fn fp_chain(mut fp: u64, max: usize, check_readable: bool) -> String {
    use crate::mem::ld;
    let mut s = String::new();
    for _ in 0..max {
        if fp <= 0x1000 || (check_readable && crate::mem::addr_readable(fp + 8) == 0) {
            break;
        }
        s.push_str(&format!(" {}", Hx(ld(fp + 8, 8))));
        let nf = ld(fp, 8);
        if nf <= fp {
            break;
        }
        fp = nf;
    }
    s
}
