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
use crate::cpu::UnnamedAtUsersMaitrAArchXIncludeOcerzCpuH1685;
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
fn getenv_set(name: &core::ffi::CStr) -> bool {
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
unsafe fn cs(p: *const c_char) -> std::borrow::Cow<'static, str> {
    if p.is_null() {
        return std::borrow::Cow::Borrowed("(null)");
    }
    // SAFETY: by the contract, `p` is NUL-terminated.
    std::borrow::Cow::Owned(unsafe { core::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

/// The calling thread's `errno`.
fn errno() -> i32 {
    // SAFETY: `__error` returns the thread's errno slot.
    unsafe { *libc::__error() }
}

/// Sets the calling thread's `errno`.
fn set_errno(e: i32) {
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
            let f: unsafe extern "C" fn(u32, u32, *mut u32) = core::mem::transmute(f);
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
        let lo = if sp > 0x10000 { sp - 0x10000 } else { 0 };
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
pub(super) unsafe fn sys_fork(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_posix_spawn(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_posix_spawn")
}

/// Port of C `sys_execve` (src/syscall.c:2418).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_execve(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_workq_kernreturn(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_gettimeofday(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_kevent_id(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_kevent_id")
}

/// Port of C `sys_kevent_qos` (src/syscall.c:4043).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_kevent_qos(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
    todo!("port sys_kevent_qos")
}

/// Port of C `sys_bsdthread_create` (src/syscall.c:4107).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn sys_bsdthread_create(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_bsdthread_terminate(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_sigaction(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_pthread_kill(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_sigprocmask(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
pub(super) unsafe fn sys_sigaltstack(vm: *mut Vm, cpu: *mut Cpu, a: &[u64; 8]) -> i32 {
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
