//! m32's hand-written libSystem entry points (include/ocerz/m32.h): the ones whose 32-bit and 64-bit
//! forms differ in layout, that allocate for the caller, that take variadic arguments, or that exist only on i386.

use crate::cpu::{CF, Cpu, FLAG_FIXED1, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use crate::decode::{SREG_DS, SREG_ES, SREG_FS, SREG_GS, SREG_SS};
use crate::diag;
use crate::interp::{STEP_EXIT, STEP_FATAL, STEP_OK};
use crate::m32::{
    M32_HANDLE_LO, M32_ID_SIGRETURN, M32_WINDOW, M32Special, M32SpecialEntry, m32_arg, m32_arg64, m32_h, m32_ok,
    m32_rd, m32_ret, m32_ret_st0, m32_ret64, m32_str, m32_trap_addr, m32_wr,
};
use crate::m32_mem::{m32_calloc, m32_free, m32_malloc, m32_static_alloc};
use crate::m32_stdio::{m32_save_errno, ret};
use crate::mem::{GUEST_BASE, h2g};
use crate::types::{OK, diag_write};
use crate::util::{cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{cached, env_set, m32_handlers, m32_table};
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering::*};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

unsafe extern "C" {
    fn strlcpy(d: *mut c_char, s: *const c_char, n: usize) -> usize;
    fn strlcat(d: *mut c_char, s: *const c_char, n: usize) -> usize;
    safe fn getpagesize() -> c_int;
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn errno() -> c_int {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() }
}

fn set_errno(e: c_int) {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() = e };
}

fn m32log(part: &str) -> bool {
    getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(part.len()).any(|w| w == part.as_bytes()))
}

/// The host address of guest pointer `g`, null for 0.
fn hptr<T>(g: u32) -> *mut T {
    if g == 0 { core::ptr::null_mut() } else { m32_h(g).cast() }
}

/// The host object a guest value stands for.
fn host_of(g: u32) -> *mut c_void {
    // SAFETY: a value of the guest's.
    unsafe { crate::m32_handle::m32_host(g) }
}

fn cstring(s: *const c_char) -> u32 {
    // SAFETY: a C string of the host's.
    unsafe { crate::m32_handle::m32_cstring(s) }
}

fn log_once(what: &CStr, who: &CStr) {
    // SAFETY: C strings.
    unsafe { crate::m32_bridge::m32_log_once(what.as_ptr(), who.as_ptr()) };
}

/// Returns -1 with errno `e`.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn fail(cpu: *mut Cpu, e: c_int) -> i32 {
    set_errno(e);
    // SAFETY: per the contract.
    unsafe { ret(cpu, u32::MAX) }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn ret64(cpu: *mut Cpu, v: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe { m32_ret64(cpu, v) };
    STEP_OK as i32
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn ret_st0(cpu: *mut Cpu, v: f64) -> i32 {
    // SAFETY: per the contract.
    unsafe { m32_ret_st0(cpu, v) };
    STEP_OK as i32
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

/// OCERZ_M32LOG=calls or exit: who ended the process (games quit quietly when a check fails).
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn log_exit(cpu: *const Cpu, how: &str) {
    if !m32log("calls") && !m32log("exit") {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        diag!(
            "ocerz: m32: guest {how}({}) <- {:#x} frames{}\n",
            m32_arg(cpu, 0) as i32,
            m32_rd((*cpu).gpr[RSP as usize] as u32),
            guest_frames(cpu, 12)
        );
        let c = &*cpu;
        if !c.btrace.is_null() {
            // OCERZ_BTRACE=1: the blocks that led here, oldest first
            let (n, m) = (c.btrace_n, c.btrace_mask);
            let k = n.min(4000);
            let line: String = (n - k..n)
                .map(|i| format!(" {:x}", *c.btrace.add((i & m) as usize)))
                .collect();
            diag!("ocerz: m32: btrace{line}\n");
        }
    }
}

// ---- compiler-rt: i386 has no 64-bit divide, and these live in libSystem there ----

/// # Safety
///
/// `cpu` at the call.
unsafe fn arg64(cpu: *const Cpu, n: i32) -> u64 {
    // SAFETY: per the contract.
    unsafe { m32_arg64(cpu, n) }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn argd(cpu: *const Cpu, n: i32) -> f64 {
    // SAFETY: per the contract.
    f64::from_bits(unsafe { m32_arg64(cpu, n) })
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn argf(cpu: *const Cpu, n: i32) -> f32 {
    // SAFETY: per the contract.
    f32::from_bits(unsafe { m32_arg(cpu, n) })
}

// ---- 32-bit layouts of file and time structures (offsets measured with clang -arch i386, 10.8 SDK rules) ----

fn w16(g: u32, v: u16) {
    // SAFETY: a field of a guest structure.
    unsafe { m32_h(g).cast::<u16>().write_unaligned(v) }
}

fn w64(g: u32, v: u64) {
    // SAFETY: a field of a guest structure.
    unsafe { m32_h(g).cast::<u64>().write_unaligned(v) }
}

fn w8(g: u32, v: u8) {
    // SAFETY: a field of a guest structure.
    unsafe { m32_h(g).cast::<u8>().write(v) }
}

/// Copies host bytes to the guest.
///
/// # Safety
///
/// `from` readable for `n` bytes, `g` a guest block of them.
unsafe fn out_bytes(g: u32, from: *const u8, n: usize) {
    // SAFETY: per the contract.
    unsafe { core::ptr::copy(from, m32_h(g).cast(), n) };
}

fn zero(g: u32, n: usize) {
    // SAFETY: a guest block.
    unsafe { core::ptr::write_bytes(m32_h(g).cast::<u8>(), 0, n) };
}

fn ts_out(g: u32, sec: i64, nsec: i64) {
    m32_wr(g, sec as u32);
    m32_wr(g + 4, nsec as u32);
}

fn ts_in(g: u32) -> libc::timespec {
    libc::timespec {
        tv_sec: i64::from(m32_rd(g) as i32),
        tv_nsec: i64::from(m32_rd(g + 4) as i32),
    }
}

/// struct stat with 64-bit inodes ($INODE64, stat64): 108 bytes; the old i386 struct stat: 96 bytes.
fn stat_out(g: u32, h: &libc::stat, inode64: bool) {
    zero(g, if inode64 { 108 } else { 96 });
    if inode64 {
        m32_wr(g, h.st_dev as u32);
        w16(g + 4, h.st_mode);
        w16(g + 6, h.st_nlink);
        w64(g + 8, h.st_ino);
        m32_wr(g + 16, h.st_uid);
        m32_wr(g + 20, h.st_gid);
        m32_wr(g + 24, h.st_rdev as u32);
        ts_out(g + 28, h.st_atime, h.st_atime_nsec);
        ts_out(g + 36, h.st_mtime, h.st_mtime_nsec);
        ts_out(g + 44, h.st_ctime, h.st_ctime_nsec);
        ts_out(g + 52, h.st_birthtime, h.st_birthtime_nsec);
        w64(g + 60, h.st_size as u64);
        w64(g + 68, h.st_blocks as u64);
        m32_wr(g + 76, h.st_blksize as u32);
        m32_wr(g + 80, h.st_flags);
        m32_wr(g + 84, h.st_gen);
    } else {
        m32_wr(g, h.st_dev as u32);
        m32_wr(g + 4, h.st_ino as u32);
        w16(g + 8, h.st_mode);
        w16(g + 10, h.st_nlink);
        m32_wr(g + 12, h.st_uid);
        m32_wr(g + 16, h.st_gid);
        m32_wr(g + 20, h.st_rdev as u32);
        ts_out(g + 24, h.st_atime, h.st_atime_nsec);
        ts_out(g + 32, h.st_mtime, h.st_mtime_nsec);
        ts_out(g + 40, h.st_ctime, h.st_ctime_nsec);
        w64(g + 48, h.st_size as u64);
        w64(g + 56, h.st_blocks as u64);
        m32_wr(g + 64, h.st_blksize as u32);
        m32_wr(g + 68, h.st_flags);
        m32_wr(g + 72, h.st_gen);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum StatOf {
    Path,
    Link,
    Fd,
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn stat_common(cpu: *mut Cpu, which: StatOf, inode64: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (a, out) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let mut st: libc::stat = core::mem::zeroed();
        let r = match which {
            StatOf::Fd => libc::fstat(a as c_int, &mut st),
            StatOf::Link => libc::lstat(m32_h(a).cast(), &mut st),
            StatOf::Path => libc::stat(m32_h(a).cast(), &mut st),
        };
        if r == 0 && out != 0 {
            stat_out(out, &st, inode64);
        }
        ret(cpu, r as u32)
    }
}

/// struct statfs: $INODE64's fixed-size layout is the host's (2168 bytes). The legacy one is 272 bytes: f_otype and
/// f_oflags shorts, seven longs from f_bsize @4, f_fsid @32, f_owner @40, f_type short @46, f_flags @48,
/// f_fstypename[15] @60, f_mntonname[90] @75, f_mntfromname[90] @165.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn statfs_common(cpu: *mut Cpu, fd: bool, inode64: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (a, g) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let mut h: libc::statfs = core::mem::zeroed();
        let r = if fd {
            libc::fstatfs(a as c_int, &mut h)
        } else {
            libc::statfs(m32_h(a).cast(), &mut h)
        };
        if r == 0 && g != 0 && inode64 {
            out_bytes(g, (&raw const h).cast(), core::mem::size_of_val(&h));
        } else if r == 0 && g != 0 {
            let v = [
                h.f_bsize,
                h.f_iosize as u32,
                h.f_blocks as u32,
                h.f_bfree as u32,
                h.f_bavail as u32,
                h.f_files as u32,
                h.f_ffree as u32,
            ];
            zero(g, 272);
            w16(g, h.f_type as u16);
            w16(g + 2, h.f_flags as u16);
            out_bytes(g + 4, v.as_ptr().cast(), 28);
            out_bytes(g + 32, (&raw const h.f_fsid).cast(), 8);
            m32_wr(g + 40, h.f_owner);
            w16(g + 46, h.f_type as u16);
            m32_wr(g + 48, h.f_flags);
            strlcpy(m32_h(g + 60).cast(), h.f_fstypename.as_ptr(), 15);
            strlcpy(m32_h(g + 75).cast(), h.f_mntonname.as_ptr(), 90);
            strlcpy(m32_h(g + 165).cast(), h.f_mntfromname.as_ptr(), 90);
        }
        ret(cpu, r as u32)
    }
}

// ---- directories ----

/// readdir hands back a buffer that lives until the next readdir on the same DIR: one guest buffer per DIR.
/// (DIR, buffer); a closed one's buffer is reused.
static G_DIRBUFS: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

fn dir_buffer(dir: usize) -> u32 {
    let mut bufs = lock(&G_DIRBUFS);
    if let Some(&(_, b)) = bufs.iter().find(|b| b.0 == dir) {
        return b;
    }
    if let Some(slot) = bufs.iter_mut().find(|b| b.0 == 0) {
        slot.0 = dir;
        return slot.1;
    }
    if bufs.len() >= 256 {
        return 0;
    }
    let b = m32_static_alloc(1048, 8);
    bufs.push((dir, b));
    b
}

fn dirent_out(g: u32, e: &libc::dirent, inode64: bool) {
    let name = e.d_name.as_ptr().cast::<u8>();
    // SAFETY: the guest block holds a dirent of the layout.
    unsafe {
        if inode64 {
            // d_ino u64 @0, d_seekoff u64 @8, d_reclen @16, d_namlen @18, d_type @20, d_name[1024] @21
            w64(g, e.d_ino);
            w64(g + 8, e.d_seekoff);
            w16(g + 16, 1048);
            w16(g + 18, e.d_namlen);
            w8(g + 20, e.d_type);
            out_bytes(g + 21, name, usize::from(e.d_namlen) + 1);
        } else {
            // d_ino u32 @0, d_reclen @4, d_type @6, d_namlen u8 @7, d_name[256] @8
            m32_wr(g, e.d_ino as u32);
            w16(g + 4, 264);
            w8(g + 6, e.d_type);
            let n = e.d_namlen.min(255) as u8;
            w8(g + 7, n);
            out_bytes(g + 8, name, n.into());
            w8(g + 8 + u32::from(n), 0);
        }
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn readdir_common(cpu: *mut Cpu, inode64: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let dir = host_of(m32_arg(cpu, 0)).cast::<libc::DIR>();
        let e = if dir.is_null() {
            core::ptr::null_mut()
        } else {
            libc::readdir(dir)
        };
        let b = if e.is_null() { 0 } else { dir_buffer(dir as usize) };
        if b != 0 {
            dirent_out(b, &*e, inode64);
        }
        ret(cpu, b)
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn readdir_r_common(cpu: *mut Cpu, inode64: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let dir = host_of(m32_arg(cpu, 0)).cast::<libc::DIR>();
        let (entry, result) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        // ponytail: one DIR per thread, as every caller uses it
        let e = if dir.is_null() {
            core::ptr::null_mut()
        } else {
            libc::readdir(dir)
        };
        if !e.is_null() {
            dirent_out(entry, &*e, inode64);
        }
        m32_wr(result, if e.is_null() { 0 } else { entry });
        ret(cpu, 0)
    }
}

/// scandir: the entries are guest dirents on the guest heap (the caller frees each one and the list), kept and ordered
/// by the guest's own select and compar; compar reads two dirent pointers from guest slots.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn scandir_common(vm: *mut Vm, cpu: *mut Cpu, inode64: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (path, out, sel, cmp) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3));
        let d = if path != 0 {
            libc::opendir(m32_h(path).cast())
        } else {
            core::ptr::null_mut()
        };
        if d.is_null() {
            return ret(cpu, u32::MAX);
        }
        let none = core::ptr::null_mut();
        let mut v: Vec<u32> = Vec::new();
        loop {
            let e = libc::readdir(d);
            if e.is_null() {
                break;
            }
            let g = m32_malloc(if inode64 { 1048 } else { 264 });
            if g == 0 {
                break;
            }
            dirent_out(g, &*e, inode64);
            if sel != 0 && crate::m32_callback::m32_call(vm, sel, &g, 1, none, core::ptr::null_mut()) == 0 {
                m32_free(g);
                continue;
            }
            v.push(g);
        }
        libc::closedir(d);
        if cmp != 0 && v.len() > 1 {
            let slots = m32_malloc(8);
            // the guest's comparison need not be an order; merge sort only asks
            v.sort_by(|&a, &b| {
                m32_wr(slots, a);
                m32_wr(slots + 4, b);
                let args = [slots, slots + 4];
                let r = crate::m32_callback::m32_call(vm, cmp, args.as_ptr(), 2, none, core::ptr::null_mut());
                (r as i32).cmp(&0)
            });
            m32_free(slots);
        }
        let list = m32_malloc(4 * v.len().max(1) as u32);
        for (i, &g) in v.iter().enumerate() {
            m32_wr(list + 4 * i as u32, g);
        }
        m32_wr(out, list);
        set_errno(0);
        ret(cpu, v.len() as u32)
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn alphasort_common(cpu: *mut Cpu, name: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let a = m32_h(m32_rd(m32_arg(cpu, 0)) + name);
        let b = m32_h(m32_rd(m32_arg(cpu, 1)) + name);
        m32_ok(cpu, libc::strcoll(a.cast(), b.cast()) as u32)
    }
}

// ---- time ----
// struct tm: nine ints, long tm_gmtoff @36, char *tm_zone @40 (44 bytes).

fn tm_out(g: u32, h: &libc::tm) {
    // SAFETY: the nine ints lead the structure.
    unsafe { out_bytes(g, core::ptr::from_ref(h).cast(), 36) };
    m32_wr(g + 36, h.tm_gmtoff as u32);
    m32_wr(g + 40, cstring(h.tm_zone));
}

fn tm_in(g: u32) -> libc::tm {
    // SAFETY: all zeros is a tm; the guest block holds the nine ints.
    let mut h: libc::tm = unsafe { core::mem::zeroed() };
    // SAFETY: as above.
    unsafe { core::ptr::copy_nonoverlapping(m32_h(g).cast::<u8>(), (&raw mut h).cast(), 36) };
    h.tm_gmtoff = i64::from(m32_rd(g + 36) as i32);
    h.tm_zone = hptr(m32_rd(g + 40));
    h
}

fn time_in(g: u32) -> libc::time_t {
    i64::from(m32_rd(g) as i32)
}

/// gmtime/localtime's static result, per thread.
fn tm_static() -> u32 {
    thread_local! {
        static T: Cell<u32> = const { Cell::new(0) };
    }
    T.with(|t| {
        if t.get() == 0 {
            t.set(m32_static_alloc(44, 4));
        }
        t.get()
    })
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn broken_down(cpu: *mut Cpu, local: bool, out: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let t = time_in(m32_arg(cpu, 0));
        let mut h: libc::tm = core::mem::zeroed();
        let r = if local {
            libc::localtime_r(&t, &mut h)
        } else {
            libc::gmtime_r(&t, &mut h)
        };
        if r.is_null() {
            return ret(cpu, 0);
        }
        tm_out(out, &h);
        ret(cpu, out)
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn mktime_common(cpu: *mut Cpu, gm: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let g = m32_arg(cpu, 0);
        let mut h = tm_in(g);
        let t = if gm { libc::timegm(&mut h) } else { libc::mktime(&mut h) };
        tm_out(g, &h); // both normalize the structure
        ret(cpu, t as u32)
    }
}

// ---- POSIX aio ----
// On the guest's i386 struct aiocb (48 bytes: fildes 0, off_t offset 4, buf 12, nbytes 16, reqprio 20, sigevent 24,
// lio_opcode 44) through a host aiocb kept per guest one until aio_return: the host layout (80 bytes) differs, and
// handing the guest's to the kernel had it read file data into whatever its buf/nbytes offsets held.
// ponytail: completion notification is SIGEV_NONE (games poll with aio_error/aio_suspend); add signal or thread
// delivery when one waits for it.

/// Guest control block to host one.
static G_AIO: Mutex<Vec<(u32, usize)>> = Mutex::new(Vec::new());

/// The host block for the guest one at `g`, `create` (re)loading the request from the guest's.
fn aio_host(g: u32, create: bool) -> *mut libc::aiocb {
    let mut slots = lock(&G_AIO);
    let mut h = slots.iter().find(|s| s.0 == g).map_or(0, |s| s.1) as *mut libc::aiocb;
    if h.is_null() && create && slots.len() < 1024 {
        // SAFETY: all zeros is an aiocb.
        h = Box::into_raw(Box::new(unsafe { core::mem::zeroed::<libc::aiocb>() }));
        slots.push((g, h as usize));
    }
    if !h.is_null() && create {
        // SAFETY: the block this module boxed.
        unsafe {
            h.write(core::mem::zeroed());
            let h = &mut *h;
            h.aio_fildes = m32_rd(g) as c_int;
            h.aio_offset = (u64::from(m32_rd(g + 4)) | u64::from(m32_rd(g + 8)) << 32) as libc::off_t;
            h.aio_buf = m32_h(m32_rd(g + 12));
            h.aio_nbytes = m32_rd(g + 16) as usize;
            h.aio_reqprio = m32_rd(g + 20) as c_int;
            h.aio_sigevent.sigev_notify = libc::SIGEV_NONE;
            h.aio_lio_opcode = m32_rd(g + 44) as c_int;
        }
    }
    h
}

fn aio_forget(g: u32) {
    lock(&G_AIO).retain(|s| {
        if s.0 == g {
            // SAFETY: the block this module boxed; the request is finished.
            drop(unsafe { Box::from_raw(s.1 as *mut libc::aiocb) });
        }
        s.0 != g
    });
}

/// # Safety
///
/// `cpu` at the call, `f` an aio submission.
unsafe fn aio_start(cpu: *mut Cpu, f: unsafe extern "C" fn(*mut libc::aiocb) -> c_int) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let h = aio_host(m32_arg(cpu, 0), true);
        if h.is_null() {
            return fail(cpu, libc::EAGAIN);
        }
        let r = f(h);
        ret(cpu, r as u32)
    }
}

// ---- memory mappings: inside the window, never the host's own address space ----
// Host pages are 16 KB and i386 ones 4 KB: lengths round up to 16 KB.  An mprotect that asks for write access gets it
// for the host pages it touches (an image's __TEXT, which m32 maps read and execute, is one Wine writes after
// unprotecting it); one that takes access away, and madvise, are accepted without effect (ponytail: a guard page an
// allocator protects stays writable; nothing we run relies on the fault).

const M32_MAP_FAILED: u32 = 0xffff_ffff;

fn map_len(len: u32) -> u64 {
    u64::from(len.wrapping_add(0x3fff) & !0x3fff)
}

const RW: c_int = libc::PROT_READ | libc::PROT_WRITE;

/// [a, b) of the 16 KB host page at `page`, for a fixed anonymous mapping: zeroed, the page mapped if it was not and
/// made writable if it was not (Wine maps a builtin DLL's header page over the start of its read-only image).
fn map_part(page: u32, a: u32, b: u32) -> bool {
    if crate::mem::addr_readable(page.into()) == 0 {
        return crate::mem::map_fixed(page.into(), 0x4000, RW) == OK;
    }
    if crate::mem::protect(page.into(), 0x4000, RW) != OK {
        return false;
    }
    zero(a, (b - a) as usize);
    true
}

/// Port of C `m32_mmap` (src/m32_libsystem.c:1014): mmap from i386 code, the bridged call's and a raw system call's: the
/// guest address, or 0xffffffff with errno set.
pub fn m32_mmap(want: u32, len: u32, prot: i32, mut flags: i32, fd: i32, off: u64) -> u32 {
    let failed = |e| {
        set_errno(e);
        M32_MAP_FAILED
    };
    if len == 0 {
        return failed(libc::EINVAL);
    }
    let size = map_len(len);
    // A hint is taken where the range is free, as macOS takes it: Wine's preloader reserves the address ranges Windows
    // programs need that way, and a range given out anywhere else is no use to it.
    let end = u64::from(want) + u64::from(len);
    if flags & libc::MAP_FIXED == 0 && want != 0 && want & 0xfff == 0 && end <= M32_HANDLE_LO {
        let free = (u64::from(want)..end)
            .step_by(0x1000)
            .all(|a| crate::mem::ocerz_addr_mapped(a) == 0);
        if free {
            flags |= libc::MAP_FIXED;
        }
    }
    let g;
    if flags & libc::MAP_FIXED != 0 {
        // 4 KB pages, as on the Intel Macs (MW3's VirtualAlloc commits and decommits single pages): the 16 KB host pages
        // wholly inside are mapped afresh, and of a host page the range covers only partly, just the covered part is
        // zeroed, as a fresh anonymous page would be; its other bytes stay
        g = want;
        let end = u64::from(g) + u64::from(len.wrapping_add(0xfff) & !0xfff);
        let (lo, hi) = ((u64::from(g) + 0x3fff) & !0x3fff, end & !0x3fff);
        if g & 0xfff != 0 || end > M32_HANDLE_LO {
            return failed(libc::EINVAL);
        }
        let mut ok = true;
        if lo < hi {
            crate::mem::unmap(lo, hi - lo);
            ok &= crate::mem::map_fixed(lo, hi - lo, RW) == OK;
        }
        if u64::from(g) < lo {
            ok &= map_part(g & !0x3fff, g, lo.min(end) as u32);
        }
        if hi < end && hi >= lo {
            ok &= map_part(hi as u32, hi as u32, end as u32);
        }
        if !ok {
            return failed(libc::ENOMEM);
        }
    } else {
        g = crate::m32_mem::m32_map(size);
        if g == 0 {
            return failed(libc::ENOMEM);
        }
    }
    if flags & libc::MAP_ANON == 0 && fd >= 0 {
        // a file: shared mappings overlay the file where the offset allows it, anything else is a copy
        if flags & libc::MAP_SHARED != 0
            && off & 0x3fff == 0
            && g & 0x3fff == 0
            && crate::mem::map_shared_file(g.into(), size, prot | libc::PROT_READ, fd, off) == OK
        {
            return g;
        }
        let mut done = 0u64;
        while done < u64::from(len) {
            // SAFETY: the range just mapped.
            let r = unsafe {
                libc::pread(
                    fd,
                    m32_h(g + done as u32),
                    (u64::from(len) - done) as usize,
                    (off + done) as libc::off_t,
                )
            };
            if r <= 0 {
                break;
            }
            done += r as u64;
        }
        if flags & libc::MAP_SHARED != 0 && prot & libc::PROT_WRITE != 0 {
            log_once(
                c"a writable shared file mapping at an unaligned offset is a copy (writes are not saved):",
                c"mmap",
            );
        }
    }
    g
}

// ---- signals ----
// A handler for an asynchronous signal (SIGINT, SIGTERM, SIGALRM, SIGCHLD, ...) runs at the guest's next crossing into
// the host: the host's handler only marks the signal, for the whole process since the kernel picks any thread, and
// m32_trap calls the guest's handler there as a nested call, before the call the guest was making.  A call blocked in
// the host (nanosleep, pause, read) is interrupted first, as on a Mac.  SDL 1.2 turns SIGINT and SIGTERM into its quit
// event this way, so a game asked to stop saves its settings and quits.  The handler gets (sig) or, with SA_SIGINFO,
// (sig, siginfo, ucontext) with only si_signo filled in.  A fault's handler (SIGSEGV, SIGBUS, SIGFPE, SIGILL, SIGTRAP)
// runs at the fault instead (below).  OCERZ_NO_M32_SIGNALS=1 records the asynchronous handlers only;
// OCERZ_NO_M32_FAULT_HANDLERS=1 leaves a fault to ocerz's crash report, as a program's crash handler (SDL's parachute)
// would otherwise take it.

const NSIG: u32 = 32;
static G_SIG_HANDLER: [AtomicU32; NSIG as usize] = [const { AtomicU32::new(0) }; NSIG as usize];
static G_SIG_FLAGS: [AtomicU32; NSIG as usize] = [const { AtomicU32::new(0) }; NSIG as usize];
/// Signals caught for the guest, not yet run.
pub static M32_SIG_PENDING: AtomicU32 = AtomicU32::new(0);
thread_local! {
    /// Signals whose handler is running on this thread.
    static T_SIG_RUNNING: Cell<u32> = const { Cell::new(0) };
}
/// OCERZ_NO_M32_FAULT_HANDLERS, read before any fault can ask: -1 unread.
static G_FAULTS_OFF: AtomicI32 = AtomicI32::new(-1);

fn fault_signal(sig: u32) -> bool {
    matches!(
        sig as c_int,
        libc::SIGSEGV | libc::SIGBUS | libc::SIGFPE | libc::SIGILL | libc::SIGTRAP
    )
}

fn async_signal(sig: u32) -> bool {
    matches!(
        sig as c_int,
        libc::SIGHUP
            | libc::SIGINT
            | libc::SIGQUIT
            | libc::SIGTERM
            | libc::SIGALRM
            | libc::SIGVTALRM
            | libc::SIGPROF
            | libc::SIGCHLD
            | libc::SIGWINCH
            | libc::SIGUSR1
            | libc::SIGUSR2
            | libc::SIGPIPE
            | libc::SIGCONT
            | libc::SIGINFO
            | libc::SIGURG
            | libc::SIGIO
            | libc::SIGTSTP
    )
}

extern "C" fn host_signal(sig: c_int) {
    M32_SIG_PENDING.fetch_or(1u32 << sig, SeqCst);
}

fn set_handler(sig: u32, h: u32, flags: u32) {
    let off = env_set!(c"OCERZ_NO_M32_SIGNALS");
    if G_FAULTS_OFF.load(Relaxed) < 0 {
        G_FAULTS_OFF.store(getenv(c"OCERZ_NO_M32_FAULT_HANDLERS").is_some().into(), Relaxed);
    }
    G_SIG_HANDLER[sig as usize].store(h, SeqCst);
    G_SIG_FLAGS[sig as usize].store(flags, SeqCst);
    // SAFETY: all zeros is a sigaction.
    let mut sa: libc::sigaction = unsafe { core::mem::zeroed() };
    if h == 1 {
        // SIG_IGN is honored: SIGPIPE
        sa.sa_sigaction = libc::SIG_IGN;
    } else if h > 1 && async_signal(sig) && !off {
        sa.sa_sigaction = host_signal as extern "C" fn(c_int) as usize;
        sa.sa_flags = flags as c_int & (libc::SA_RESTART | libc::SA_NOCLDSTOP | libc::SA_NOCLDWAIT);
    } else {
        if h > 1 && (!fault_signal(sig) || G_FAULTS_OFF.load(Relaxed) == 1) {
            let name = match sig as c_int {
                libc::SIGSEGV => c"SIGSEGV",
                libc::SIGBUS => c"SIGBUS",
                _ => c"another",
            };
            log_once(c"signal handler recorded (not delivered) for signal", name);
        }
        if !async_signal(sig) {
            return;
        }
        sa.sa_sigaction = libc::SIG_DFL;
    }
    // SAFETY: a valid action.
    unsafe { libc::sigaction(sig as c_int, &sa, core::ptr::null_mut()) };
}

/// Port of C `m32_signals_deliver` (src/m32_libsystem.c:1100): the guest's handlers for the signals caught since, each
/// once, on the calling thread (m32_trap).
///
/// # Safety
///
/// `vm` this thread's.
pub unsafe fn m32_signals_deliver(vm: *mut Vm) {
    let mut pending = M32_SIG_PENDING.load(SeqCst) & !T_SIG_RUNNING.get();
    while pending != 0 {
        let sig = pending.trailing_zeros();
        let bit = 1u32 << sig;
        pending &= pending - 1;
        if M32_SIG_PENDING.fetch_and(!bit, SeqCst) & bit == 0 {
            continue; // another thread ran it
        }
        let (h, flags) = (
            G_SIG_HANDLER[sig as usize].load(SeqCst),
            G_SIG_FLAGS[sig as usize].load(SeqCst) as c_int,
        );
        if h <= 1 {
            continue;
        }
        if flags & libc::SA_RESETHAND != 0 {
            set_handler(sig, 0, 0);
        }
        let mut info = 0;
        if flags & libc::SA_SIGINFO != 0 {
            // an i386 siginfo_t (64 bytes), then room for a ucontext nobody fills
            info = m32_calloc(1, 64 + 512);
            if info != 0 {
                m32_wr(info, sig);
            }
        }
        let running = if flags & libc::SA_NODEFER != 0 { 0 } else { bit };
        T_SIG_RUNNING.set(T_SIG_RUNNING.get() | running);
        let args = [sig, info, if info != 0 { info + 64 } else { 0 }];
        let none = core::ptr::null_mut();
        // SAFETY: per the contract.
        unsafe { crate::m32_callback::m32_call(vm, h, args.as_ptr(), 3, none, core::ptr::null_mut()) };
        T_SIG_RUNNING.set(T_SIG_RUNNING.get() & !running);
        if info != 0 {
            m32_free(info);
        }
    }
}

// ---- faults ----
// A fault in i386 code reaches the program's own handler for it: Mono's SIGSEGV handler turns a null access into a
// NullReferenceException and its SIGFPE one a division by zero into a DivideByZeroException, 32-bit Wine turns either
// into a Windows exception.  The host's fault handler (vm.rs), and the interpreter for a division or an int3, hand it to
// signal delivery, which sends a 32-bit cpu here.  The frame is the one XNU's sendsig builds for i386: a 64-byte
// siginfo, a 32-byte ucontext and its 600-byte mcontext (exception state, thread state, and the float state, which is
// eight reserved bytes then an FXSAVE image), on the thread's stack or on the alternate stack sigaltstack recorded when
// the handler asked for SA_ONSTACK.  The handler is called as handler(sig, info, uc) and returns to a trap that loads
// the mcontext back, whatever the handler changed in it, as sigreturn does.  A handler that faults again for its own
// signal more than a few levels deep is not run again: the kernel would have killed the process.

/// mcontext32: __es at 0, __ss at 12, __fs at 76.
const MC_SS: u32 = 12;
const MC_FS: u32 = 76;
const MC_SIZE: u32 = 600;
/// The float state's reserved bytes after xmm7.
const FS_SNAPSHOT: u32 = 296;
const SS_ONSTACK: u32 = 1;
const SS_DISABLE: u32 = 4;

#[derive(Clone, Copy)]
struct AltStack {
    sp: u32,
    size: u32,
    flags: u32,
}

impl AltStack {
    fn holds(&self, esp: u32) -> bool {
        esp.wrapping_sub(self.sp) < self.size
    }
}

thread_local! {
    static T_ALTSTACK: Cell<AltStack> = const { Cell::new(AltStack { sp: 0, size: 0, flags: SS_DISABLE }) };
    static T_FAULT_DEPTH: Cell<i32> = const { Cell::new(0) };
}

const THREAD_STATE_REGS: [u32; 8] = [RAX, RBX, RCX, RDX, RDI, RSI, RBP, RSP];

/// Port of C `m32_signal_fault` (src/m32_libsystem.c:1180): a fault's handler, or 0.
///
/// # Safety
///
/// `cpu` the faulting 32-bit thread's.
pub unsafe fn m32_signal_fault(cpu: *mut Cpu, sig: i32, addr: u64, code: i32, err: u32) -> i32 {
    let mut sig = sig as u32;
    if sig == 0 || sig >= NSIG {
        return 0;
    }
    let handler = |s: u32| G_SIG_HANDLER[s as usize].load(SeqCst);
    let mut h = handler(sig);
    let (segv, bus) = (libc::SIGSEGV as u32, libc::SIGBUS as u32);
    // macOS raises either for a bad access
    if h <= 1 && (sig == segv || sig == bus) && handler(if sig == segv { bus } else { segv }) > 1 {
        sig = if sig == segv { bus } else { segv };
        h = handler(sig);
    }
    let flags = G_SIG_FLAGS[sig as usize].load(SeqCst) as c_int;
    if h <= 1 || T_FAULT_DEPTH.get() >= 4 || G_FAULTS_OFF.load(Relaxed) == 1 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let esp = c.gpr[RSP as usize] as u32;
        let stack = T_ALTSTACK.get();
        let alt =
            flags & libc::SA_ONSTACK != 0 && stack.flags & SS_DISABLE == 0 && stack.size != 0 && !stack.holds(esp);
        let top = if alt { stack.sp.wrapping_add(stack.size) } else { esp };
        let mc = top.wrapping_sub(MC_SIZE) & !15;
        let uc = mc.wrapping_sub(32) & !15;
        let si = uc.wrapping_sub(64) & !15;
        let sp = (si.wrapping_sub(16) & !15).wrapping_sub(4); // at the handler's entry esp + 4 is 16-byte aligned
        let readable = |g: u32| crate::mem::addr_readable(g.into()) != 0;
        if top < MC_SIZE + 256 || !readable(sp) || !readable(top - 1) {
            return 0;
        }
        zero(sp, (top - sp) as usize);

        let trapno = match sig as c_int {
            libc::SIGSEGV | libc::SIGBUS => 14,
            libc::SIGFPE => 0,
            libc::SIGTRAP => 3,
            _ => 6,
        };
        m32_wr(mc, trapno);
        m32_wr(mc + 4, err);
        m32_wr(mc + 8, addr as u32);
        if c.cc_op != crate::flags::CC_NONE {
            crate::flags::ocerz_flags_materialize(cpu);
        }
        let c = &mut *cpu;
        for (i, &r) in THREAD_STATE_REGS.iter().enumerate() {
            m32_wr(mc + MC_SS + 4 * i as u32, c.gpr[r as usize] as u32);
        }
        m32_wr(mc + MC_SS + 32, c.seg_sel[SREG_SS as usize].into());
        m32_wr(mc + MC_SS + 36, c.rflags as u32);
        m32_wr(mc + MC_SS + 40, c.rip as u32);
        m32_wr(mc + MC_SS + 44, c.cs_sel.into());
        m32_wr(mc + MC_SS + 48, c.seg_sel[SREG_DS as usize].into());
        m32_wr(mc + MC_SS + 52, c.seg_sel[SREG_ES as usize].into());
        m32_wr(mc + MC_SS + 56, c.seg_sel[SREG_FS as usize].into());
        m32_wr(mc + MC_SS + 60, c.seg_sel[SREG_GS as usize].into());
        crate::x87::x87_fxsave(cpu, u64::from(mc + MC_FS + 8));
        let c = &mut *cpu;
        m32_wr(mc + MC_FS + 32, c.mxcsr);
        m32_wr(mc + MC_FS + 36, 0xffbf);
        for (i, x) in c.xmm.0.iter().take(8).enumerate() {
            w64(mc + MC_FS + 168 + 16 * i as u32, x.lo);
            w64(mc + MC_FS + 176 + 16 * i as u32, x.hi);
        }
        m32_wr(mc + MC_FS + FS_SNAPSHOT, c.fsw.into()); // fxsave's FSW folds TOP in; the exact word comes back too

        m32_wr(uc, alt.into());
        m32_wr(uc + 8, stack.sp);
        m32_wr(uc + 12, stack.size);
        m32_wr(uc + 16, stack.flags | if alt { SS_ONSTACK } else { 0 });
        m32_wr(uc + 24, MC_SIZE);
        m32_wr(uc + 28, mc);

        m32_wr(si, sig);
        m32_wr(si + 8, code as u32);
        m32_wr(si + 24, addr as u32);

        m32_wr(sp, m32_trap_addr(M32_ID_SIGRETURN));
        m32_wr(sp + 4, sig);
        m32_wr(sp + 8, si);
        m32_wr(sp + 12, uc);
        c.gpr[RSP as usize] = sp.into();
        c.rip = h.into();
        T_FAULT_DEPTH.set(T_FAULT_DEPTH.get() + 1);
        if flags & libc::SA_RESETHAND != 0 {
            G_SIG_HANDLER[sig as usize].store(0, SeqCst);
        }
    }
    1
}

/// Port of C `m32_sigreturn` (src/m32_libsystem.c:1265): the handler returned: its ret popped the trap's address, so uc
/// is the third word at esp.
///
/// # Safety
///
/// `cpu` at the trap.
pub unsafe fn m32_sigreturn(_vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the frame m32_signal_fault built.
    unsafe {
        let c = &mut *cpu;
        let esp = c.gpr[RSP as usize] as u32;
        let uc = m32_rd(esp + 8);
        let mc = if uc != 0 { m32_rd(uc + 28) } else { 0 };
        let readable = |g: u32| crate::mem::addr_readable(g.into()) != 0;
        if mc == 0 || !readable(mc) || !readable(mc + MC_SIZE - 1) {
            diag!("ocerz: m32: a signal handler returned without its context (esp {esp:#x})\n");
            return STEP_FATAL as i32;
        }
        for (i, &r) in THREAD_STATE_REGS.iter().enumerate() {
            c.gpr[r as usize] = m32_rd(mc + MC_SS + 4 * i as u32).into();
        }
        c.rflags = u64::from(m32_rd(mc + MC_SS + 36) & 0x00ff_ffff) | FLAG_FIXED1;
        c.cc_op = crate::flags::CC_NONE;
        c.rip = m32_rd(mc + MC_SS + 40).into();
        crate::x87::x87_fxrstor(cpu, u64::from(mc + MC_FS + 8));
        let c = &mut *cpu;
        c.fsw = m32_rd(mc + MC_FS + FS_SNAPSHOT) as u16;
        c.mxcsr = m32_rd(mc + MC_FS + 32);
        crate::cpu::apply_mxcsr_round(c.mxcsr);
        let read = |g: u32| m32_h(g).cast::<u64>().read_unaligned();
        for (i, x) in c.xmm.0.iter_mut().take(8).enumerate() {
            x.lo = read(mc + MC_FS + 168 + 16 * i as u32);
            x.hi = read(mc + MC_FS + 176 + 16 * i as u32);
        }
    }
    T_FAULT_DEPTH.set((T_FAULT_DEPTH.get() - 1).max(0));
    STEP_OK as i32
}

// ---- what libSystem exports as data ----

/// _DefaultRuneLocale as i386 lays it out: magic[8], encoding[32], two function pointers, invalid_rune, then
/// runetype/maplower/mapupper[256] at 0x34/0x434/0x834 (what inline ctype macros read), the rest empty.
fn rune_locale() -> u32 {
    unsafe extern "C" {
        static _DefaultRuneLocale: u8;
    }
    let g = m32_static_alloc(3164, 16);
    // SAFETY: the host's _RuneLocale: magic @0, encoding @8, invalid_rune @56, then the three tables from @60.
    unsafe {
        let h = &raw const _DefaultRuneLocale;
        out_bytes(g, h, 8);
        out_bytes(g + 8, h.add(8), 32);
        m32_wr(g + 48, h.add(56).cast::<u32>().read_unaligned());
        out_bytes(g + 52, h.add(60), 256 * 4 * 3);
    }
    g
}

/// Port of C `m32_page_size` (src/m32_libsystem.c:1309).  The page size an i386 program is told: 4 KB, as on the Intel
/// Macs it was built for, where the host's are 16 KB.  m32's mmap already maps at 4 KB (a fixed range clears just the
/// part of a host page it covers), its mprotect leaves the window as it is and a partial munmap keeps the host page, so
/// a 4 KB answer costs nothing; and a program that lays out memory by it expects 4 KB.  Wine does: told 16 KB,
/// wineserver flagged every PE DLL with 4 KB sections as one to map flat and ntdll refused it
/// (STATUS_INVALID_IMAGE_FORMAT, at kernelbase.dll).  getpagesize, sysconf(_SC_PAGESIZE), host_page_size and
/// vm_page_size, vm_page_mask, vm_page_shift and vm_kernel_page_size agree, and valloc aligns to it.
/// OCERZ_M32_HOST_PAGES=1 tells the host's.
pub fn m32_page_size() -> u32 {
    cached!(
        u32,
        if getenv(c"OCERZ_M32_HOST_PAGES").is_some() {
            getpagesize() as u32
        } else {
            4096
        }
    )
}

fn page_var(v: u32) -> u32 {
    let g = m32_static_alloc(4, 4);
    m32_wr(g, v);
    g
}

unsafe extern "C" {
    static __stdinp: *mut c_void;
    static __stdoutp: *mut c_void;
    static __stderrp: *mut c_void;
    fn arc4random() -> u32;
}

/// Port of C `m32_special_data` (src/m32_libsystem.c:1325): a guest variable for a special data import, or 0.
///
/// # Safety
///
/// `symbol` a C string, `host_var` null or the host variable.
pub unsafe fn m32_special_data(symbol: *const c_char, host_var: *mut c_void) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        match cstr_bytes(symbol) {
            b"__DefaultRuneLocale" => rune_locale(),
            b"_vm_page_size" | b"_vm_kernel_page_size" => page_var(m32_page_size()),
            b"_vm_page_mask" => page_var(m32_page_size() - 1),
            b"_vm_page_shift" => page_var(m32_page_size().trailing_zeros()),
            // object constants CoreFoundation exports but only Foundation's headers declare (so the database has no
            // record): the guest reads the object
            b"_NSDefaultRunLoopMode" | b"_NSRunLoopCommonModes" if !host_var.is_null() => {
                page_var(crate::m32_objc::m32_objc_to_guest(*host_var.cast()))
            }
            // code built against the 10.4 SDK writes stdin, stdout and stderr as &__sF[0..2]: three i386 __sFILEs (88
            // bytes) in a row, each aliased to the host's stream as m32_file's twins are (Firefox 3.6's
            // setbuf(stdout) handed libc an address in an array that was not there).  The host's own streams, not
            // ocerz's stderr
            b"___sF" => {
                let std = [__stdinp, __stdoutp, __stderrp];
                let g = m32_static_alloc(3 * 88, 4);
                for (i, f) in std.into_iter().enumerate() {
                    let at = g + 88 * i as u32;
                    crate::m32_handle::m32_alias(at, f);
                    w16(at + 14, libc::fileno(f.cast()) as u16);
                }
                g
            }
            // a canary with a NUL-free top byte
            b"___stack_chk_guard" => page_var(arc4random() | 0xff00_0000),
            _ => 0,
        }
    }
}

// ---- Mach VM regions of the guest's own address space ----
// The window is 4 GB: regions are found from the guest address up, reported in guest addresses, and none lies past the
// window (a host address would truncate to 32 bits and send a guest's walk over its address space back to the start).
// vm_address_t and vm_size_t cells are 32-bit; the info structures carry no pointers, so they are written in place with
// the guest's count.  ponytail: every task is the guest's own (mach_task_self); a game only looks at itself.

const KERN_SUCCESS: c_int = 0;
const KERN_INVALID_ADDRESS: c_int = 1;
const VM_REGION_BASIC_INFO_64: c_int = 9;
const VM_REGION_BASIC_INFO: c_int = 10;

unsafe extern "C" {
    static mach_task_self_: u32;
    static bootstrap_port: u32;
    fn mach_vm_region_recurse(
        task: u32,
        address: *mut u64,
        size: *mut u64,
        depth: *mut u32,
        info: *mut c_int,
        count: *mut u32,
    ) -> c_int;
    fn mach_vm_read_overwrite(task: u32, address: u64, size: u64, data: u64, outsize: *mut u64) -> c_int;
    fn bootstrap_look_up(bp: u32, name: *const c_char, port: *mut u32) -> c_int;
    fn bootstrap_check_in(bp: u32, name: *const c_char, port: *mut u32) -> c_int;
    fn bootstrap_register(bp: u32, name: *const c_char, port: u32) -> c_int;
}

fn guest_base() -> u64 {
    GUEST_BASE.load(Relaxed)
}

fn window_region(gaddr_cell: u32, gsize_cell: u32, wide: bool, a: u64, mut sz: u64, mut kr: c_int) -> c_int {
    let (lo, hi) = (guest_base(), guest_base() + M32_WINDOW);
    if kr == KERN_SUCCESS && (a < lo || a >= hi) {
        kr = KERN_INVALID_ADDRESS;
    }
    if kr == KERN_SUCCESS {
        sz = sz.min(hi - a).min(0xffff_f000);
        m32_wr(gaddr_cell, (a - lo) as u32);
        m32_wr(gsize_cell, sz as u32);
        if wide {
            m32_wr(gaddr_cell + 4, 0);
            m32_wr(gsize_cell + 4, 0);
        }
    }
    kr
}

/// vm_region / vm_region_64 / mach_vm_region(task, address*, size*, flavor, info, count*, object_name*); `wide`: the
/// address and size cells are mach_vm_address_t and mach_vm_size_t, 64-bit.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn region(cpu: *mut Cpu, wide: bool) -> i32 {
    unsafe extern "C" {
        fn mach_vm_region(
            task: u32,
            address: *mut u64,
            size: *mut u64,
            flavor: c_int,
            info: *mut c_int,
            count: *mut u32,
            object: *mut u32,
        ) -> c_int;
    }
    // SAFETY: per the contract.
    unsafe {
        let (ga, gs, gcnt, gobj) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 5), m32_arg(cpu, 6));
        if wide && m32_rd(ga + 4) != 0 {
            return m32_ok(cpu, KERN_INVALID_ADDRESS as u32);
        }
        let mut a = m32_h(m32_rd(ga)) as u64;
        let mut sz = 0;
        let mut cnt;
        let mut obj = 0;
        let flavor = m32_arg(cpu, 3) as c_int;
        let info = m32_h(m32_arg(cpu, 4)).cast::<c_int>();
        let mut kr;
        loop {
            cnt = m32_rd(gcnt);
            kr = mach_vm_region(mach_task_self_, &mut a, &mut sz, flavor, info, &mut cnt, &mut obj);
            if kr != KERN_SUCCESS
                || (flavor != VM_REGION_BASIC_INFO && flavor != VM_REGION_BASIC_INFO_64)
                || info.read_unaligned() != libc::PROT_NONE
                || a >= guest_base() + M32_WINDOW
            {
                break;
            }
            a += sz; // as above: the unused window is free address space
        }
        let kr = window_region(ga, gs, wide, a, sz, kr);
        if kr == KERN_SUCCESS {
            m32_wr(gcnt, cnt);
            if gobj != 0 {
                m32_wr(gobj, 0);
            }
        }
        m32_ok(cpu, kr as u32)
    }
}

// ---- clocks: an Intel Mac's, as ocerz gives its 64-bit guests (syscall.rs) ----
// mach_absolute_time counts nanoseconds with a 1/1 timebase, which x86 code took for granted (Bink's timer runs on
// UpTime, frozen without this, and the startup movies with it).  CoreServices' AbsoluteTime is the same count; UpTime
// and the conversions return their 8-byte structs in EDX:EAX, as i386 Darwin returns small structs.

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock: libc::clockid_t) -> u64;
}

fn now_ns() -> u64 {
    // SAFETY: a clock that always exists.
    unsafe { clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) }
}

/// bootstrap_look_up and bootstrap_check_in take the service as a name_t, a char[128] typedef the generator cannot
/// describe: the name is a C string in the window, and the port comes back as a 32-bit name in both modes, written only
/// on success as the host does.  Steam's libsteam_api finds the running client through
/// bootstrap_look_up("com.valvesoftware.steam.ipctool").
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn bootstrap_query(cpu: *mut Cpu, f: unsafe extern "C" fn(u32, *const c_char, *mut u32) -> c_int) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut port = 0;
        let kr = f(m32_arg(cpu, 0), m32_h(m32_arg(cpu, 1)).cast(), &mut port);
        if kr == KERN_SUCCESS && m32_arg(cpu, 2) != 0 {
            m32_wr(m32_arg(cpu, 2), port);
        }
        m32_ok(cpu, kr as u32)
    }
}

// ---- once ----
// dispatch_once and dispatch_once_f on i386: the predicate is a 4-byte long the program's own inline check compares
// with ~0, which the host's 8-byte one would overrun, and the block or function is guest code.  So they run here: the
// predicate goes 0 -> 1 (running) -> ~0 (done) under one lock, a thread finding it running waits, and the block's invoke
// (offset 12 of an i386 block) or the function is called as guest code.

static G_ONCE_LOCK: Mutex<()> = Mutex::new(());
static G_ONCE_DONE: std::sync::Condvar = std::sync::Condvar::new();

/// # Safety
///
/// `vm` this thread's.
unsafe fn once_run(vm: *mut Vm, pred: u32, f: u32, arg: u32) {
    if pred == 0 || m32_rd(pred) == 0xffff_ffff {
        return;
    }
    let mut held = lock(&G_ONCE_LOCK);
    while m32_rd(pred) == 1 {
        held = G_ONCE_DONE.wait(held).unwrap_or_else(PoisonError::into_inner);
    }
    if m32_rd(pred) == 0xffff_ffff {
        return;
    }
    m32_wr(pred, 1);
    drop(held);
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe { crate::m32_callback::m32_call(vm, f, &arg, 1, none, core::ptr::null_mut()) };
    let _held = lock(&G_ONCE_LOCK);
    m32_wr(pred, 0xffff_ffff);
    G_ONCE_DONE.notify_all();
}

// ---- networking ----
// getaddrinfo(node, service, hints, res*) and freeaddrinfo(list): the i386 struct addrinfo is {flags, family, socktype,
// protocol, addrlen, canonname, addr, next}, 32 bytes, where the host's pointers are 8 bytes.  The host's list is copied
// to guest memory, one block per entry holding its address and name, and freed at once; freeaddrinfo frees the guest
// copy.  A sockaddr is the same bytes to both sides.  MW3 aborted in the host's freeaddrinfo.

const AI_ADDRLEN: u32 = 16;
const AI_CANON: u32 = 20;
const AI_ADDR: u32 = 24;
const AI_NEXT: u32 = 28;
const AI_SIZE32: u32 = 32;
const EAI_MEMORY: c_int = 6;

fn addrinfo_free(mut g: u32) {
    while g != 0 {
        let next = m32_rd(g + AI_NEXT);
        m32_free(g);
        g = next;
    }
}

/// The guest copy of a host list; `Err` when the heap is full.
///
/// # Safety
///
/// `a` null or a list of getaddrinfo's.
unsafe fn addrinfo_copy(mut a: *const libc::addrinfo) -> Result<u32, u32> {
    let (mut head, mut prev) = (0, 0);
    // SAFETY: per the contract.
    unsafe {
        while let Some(e) = a.as_ref() {
            let alen = if e.ai_addr.is_null() { 0 } else { e.ai_addrlen };
            let nlen = if e.ai_canonname.is_null() {
                0
            } else {
                cstr_bytes(e.ai_canonname).len() as u32 + 1
            };
            let g = m32_malloc(AI_SIZE32 + alen + nlen);
            if g == 0 {
                return Err(head);
            }
            out_bytes(g, a.cast(), 16);
            m32_wr(g + AI_ADDRLEN, alen);
            m32_wr(g + AI_ADDR, if alen != 0 { g + AI_SIZE32 } else { 0 });
            m32_wr(g + AI_CANON, if nlen != 0 { g + AI_SIZE32 + alen } else { 0 });
            m32_wr(g + AI_NEXT, 0);
            if alen != 0 {
                out_bytes(g + AI_SIZE32, e.ai_addr.cast(), alen as usize);
            }
            if nlen != 0 {
                out_bytes(g + AI_SIZE32 + alen, e.ai_canonname.cast(), nlen as usize);
            }
            if prev != 0 {
                m32_wr(prev + AI_NEXT, g);
            } else {
                head = g;
            }
            prev = g;
            a = e.ai_next;
        }
    }
    Ok(head)
}

#[repr(C)]
struct HostEnt {
    h_name: *const c_char,
    h_aliases: *const *const c_char,
    h_addrtype: c_int,
    h_length: c_int,
    h_addr_list: *const *const u8,
}

/// The strings or addresses of a NULL-terminated vector.
///
/// # Safety
///
/// `v` null or NULL-terminated.
unsafe fn vector<T>(v: *const *const T) -> Vec<*const T> {
    let mut out = Vec::new();
    // SAFETY: per the contract.
    unsafe {
        while !v.is_null() && !(*v.add(out.len())).is_null() {
            out.push(*v.add(out.len()));
        }
    }
    out
}

/// gethostbyname(name): the i386 struct hostent {name, aliases, addrtype, length, addr_list}, 20 bytes, rebuilt in guest
/// memory with its arrays, names and addresses; like the host's static one, the next call replaces it.
///
/// # Safety
///
/// `name` 0 or a guest string.
unsafe fn host_entry(name: u32) -> u32 {
    unsafe extern "C" {
        fn gethostbyname(name: *const c_char) -> *const HostEnt;
    }
    static LAST: Mutex<u32> = Mutex::new(0);
    let mut last = lock(&LAST);
    // SAFETY: the resolver's static entry, read under the lock.
    unsafe {
        let h = if name != 0 {
            gethostbyname(m32_h(name).cast())
        } else {
            core::ptr::null()
        };
        let Some(h) = h.as_ref() else { return 0 };
        let aliases = vector(h.h_aliases);
        let addrs = vector(h.h_addr_list);
        let len = h.h_length.max(0) as u32;
        let strings: Vec<&[u8]> = aliases.iter().chain([&h.h_name]).map(|&s| cstr_bytes(s)).collect();
        let arrays = 4 * (aliases.len() as u32 + 1 + addrs.len() as u32 + 1);
        let size = 20 + arrays + len * addrs.len() as u32 + strings.iter().map(|s| s.len() as u32 + 1).sum::<u32>();
        let g = m32_malloc(size);
        if g == 0 {
            return 0;
        }
        let alias_at = g + 20;
        let addr_at = alias_at + 4 * (aliases.len() as u32 + 1);
        let mut data = addr_at + 4 * (addrs.len() as u32 + 1);
        m32_wr(g + 8, h.h_addrtype as u32);
        m32_wr(g + 12, len);
        m32_wr(g + 4, alias_at);
        m32_wr(g + 16, addr_at);
        for (i, &a) in addrs.iter().enumerate() {
            out_bytes(data, a, len as usize);
            m32_wr(addr_at + 4 * i as u32, data);
            data += len;
        }
        m32_wr(addr_at + 4 * addrs.len() as u32, 0);
        for (i, s) in strings.iter().enumerate() {
            out_bytes(data, s.as_ptr(), s.len());
            w8(data + s.len() as u32, 0);
            m32_wr(if i < aliases.len() { alias_at + 4 * i as u32 } else { g }, data);
            data += s.len() as u32 + 1;
        }
        m32_wr(alias_at + 4 * aliases.len() as u32, 0);
        m32_free(*last);
        *last = g;
        g
    }
}

// ---- programs ----

unsafe extern "C" {
    static environ: *const *mut c_char;
}

/// The host vector over a guest vector of 4-byte pointers.
fn guest_vector(gv: u32) -> Vec<*mut c_char> {
    let mut v = Vec::new();
    while gv != 0 && v.len() < 511 {
        let p = m32_rd(gv + 4 * v.len() as u32);
        if p == 0 {
            break;
        }
        v.push(m32_h(p).cast());
    }
    v.push(core::ptr::null_mut());
    v
}

/// execv/execve: the vectors hold 4-byte pointers; the new program runs under ocerz as well (an i386 one by m32).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn exec_guest(vm: *mut Vm, cpu: *mut Cpu, genv: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let argv = guest_vector(m32_arg(cpu, 1));
        let envp = guest_vector(genv);
        let envp = if genv != 0 { envp.as_ptr() } else { environ };
        let path = m32_h(m32_arg(cpu, 0)).cast();
        let e = crate::syscall::guest_execve(vm, cpu, path, argv.as_ptr(), envp);
        fail(cpu, e)
    }
}

/// posix_spawn(pid_t *pid, path, file_actions *, attr *, argv, envp) and posix_spawnp: the vectors hold 4-byte pointers,
/// and the file actions and attributes are the host's own, behind the handle their _init calls left in the guest's slot
/// (the database crosses those as one pointer written back).  The program starts under ocerz as the syscall's does, an
/// i386 one by m32 and POSIX_SPAWN_SETEXEC in place of this one.  The database had no shape for the vectors and answered
/// 0 without starting anything: Wine fell back to execv.  posix_spawnp looks a name without a slash up in PATH, as libc
/// does.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn spawn_guest(vm: *mut Vm, cpu: *mut Cpu, search: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (gargv, genv) = (m32_arg(cpu, 4), m32_arg(cpu, 5));
        let argv = guest_vector(gargv);
        let envp = guest_vector(genv);
        let (gpid, gpath, gfa, gat) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3));
        let fa = if gfa != 0 {
            host_of(m32_rd(gfa))
        } else {
            core::ptr::null_mut()
        };
        let at = if gat != 0 {
            host_of(m32_rd(gat))
        } else {
            core::ptr::null_mut()
        };
        let fap: *const *mut c_void = if gfa != 0 { &fa } else { core::ptr::null() };
        let atp: *const *mut c_void = if gat != 0 { &at } else { core::ptr::null() };
        let argv = if gargv != 0 { argv.as_ptr() } else { core::ptr::null() };
        let envp = if genv != 0 { envp.as_ptr() } else { environ };
        let path = m32_str(gpath);
        let mut pid = 0;
        let mut spawn =
            |p: *const c_char| crate::syscall::guest_posix_spawn(vm, cpu, &mut pid, p, fap, atp, argv, envp);
        let e = if path.is_empty() {
            if gpath != 0 { libc::ENOENT } else { libc::EINVAL }
        } else if search && !path.contains(&b'/') {
            let dirs = getenv(c"PATH").map_or(&b"/usr/bin:/bin"[..], CStr::to_bytes);
            let mut e = libc::ENOENT;
            for d in dirs.split(|&c| c == b':') {
                let d: &[u8] = if d.is_empty() { b"." } else { d };
                let mut full = [d, b"/", path].concat();
                full.truncate(libc::PATH_MAX as usize - 1);
                let full = CString::new(full).unwrap_or_default();
                e = spawn(full.as_ptr());
                if !matches!(e, libc::ENOENT | libc::ENOTDIR | libc::EACCES) {
                    break;
                }
            }
            e
        } else {
            spawn(m32_h(gpath).cast())
        };
        if e == 0 && gpid != 0 {
            m32_wr(gpid, pid as u32);
        }
        m32_ok(cpu, e as u32) // the error number itself, errno untouched
    }
}

// ---- keymgr ----
// The process-wide pointers GCC 3 and 4's runtime support keeps under fixed keys, one lock each (crt3.o's atexit list,
// libgcc's unwinder object list).  libkeymgr has no header in today's SDK, so its calls had no declaration and answered
// 0 without writing the pointer back: Kega Fusion's crt3.o then read whatever the stack held.  Here every key's pointer
// starts NULL, as keymgr's did, and one recursive lock stands for all the keys.

fn keymgr_lock() -> *mut libc::pthread_mutex_t {
    static LOCK: LazyLock<usize> = LazyLock::new(|| {
        // SAFETY: fresh storage and a local attribute.
        unsafe {
            let m = Box::into_raw(Box::new(core::mem::zeroed::<libc::pthread_mutex_t>()));
            let mut a: libc::pthread_mutexattr_t = core::mem::zeroed();
            libc::pthread_mutexattr_init(&mut a);
            libc::pthread_mutexattr_settype(&mut a, libc::PTHREAD_MUTEX_RECURSIVE);
            libc::pthread_mutex_init(m, &a);
            libc::pthread_mutexattr_destroy(&mut a);
            m as usize
        }
    });
    *LOCK as *mut libc::pthread_mutex_t
}

static G_KEYMGR: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

/// Reads the key's pointer, `set` replacing it; `None` when there is no room for another key.
fn keymgr_slot(key: u32, set: Option<u32>) -> Option<u32> {
    let mut slots = lock(&G_KEYMGR);
    let at = match slots.iter().position(|s| s.0 == key) {
        Some(at) => at,
        None => {
            if slots.len() >= 64 {
                return None;
            }
            slots.push((key, 0));
            slots.len() - 1
        }
    };
    if let Some(v) = set {
        slots[at].1 = v;
    }
    Some(slots[at].1)
}

// ---- locales ----
// localeconv() and localeconv_l(locale): a struct lconv is ten string pointers and fourteen chars, 56 bytes on i386 (the
// chars at 40) and 96 on arm64 (at 80, clang -arch i386 and -arch arm64).  Crossed, the guest read the host's structure
// as its own, and GLib's g_ascii_strtod found an empty decimal point and asserted (Wesnoth).  The guest gets an i386
// copy, kept per thread, with the strings in guest memory.

/// # Safety
///
/// `l` null or a struct lconv.
unsafe fn lconv_guest(l: *const u8) -> u32 {
    thread_local! {
        static G: Cell<u32> = const { Cell::new(0) };
    }
    let g = G.with(|g| {
        if g.get() == 0 {
            g.set(m32_static_alloc(56, 4));
        }
        g.get()
    });
    if g == 0 || l.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        for i in 0..10 {
            m32_wr(g + 4 * i, cstring(l.cast::<*const c_char>().add(i as usize).read()));
        }
        out_bytes(g + 40, l.add(80), 14);
    }
    g
}

// ---- getopt ----
// getopt, getopt_long and getopt_long_only: argv is an array of guest pointers and a long option a 16-byte {name,
// has_arg, flag, val}, and the state lives in variables the guest has its own copies of.  The host's getopt runs on a
// host argv over the same strings, with the guest's optind, opterr and optreset copied in; optind, optarg and optopt
// come back, and so does argv's order, which getopt_long permutes.

/// The guest's copy of a libSystem variable, or 0 where the import is not one (no database: a trap address).
fn data_cell(name: &CStr) -> u32 {
    // SAFETY: a C string.
    let a = unsafe { crate::m32_bridge::m32_export(core::ptr::null(), name.as_ptr()) };
    let trap = u64::from(a).wrapping_sub(crate::dyldapi::DYLDAPI_LO);
    if trap < crate::dyldapi::DYLDAPI_HI - crate::dyldapi::DYLDAPI_LO {
        0
    } else {
        a
    }
}

#[repr(C)]
struct LongOption {
    name: *const c_char,
    has_arg: c_int,
    flag: *mut c_int,
    val: c_int,
}

unsafe extern "C" {
    fn getopt(argc: c_int, argv: *const *mut c_char, opts: *const c_char) -> c_int;
    fn getopt_long(
        argc: c_int,
        argv: *const *mut c_char,
        opts: *const c_char,
        long: *const LongOption,
        index: *mut c_int,
    ) -> c_int;
    fn getopt_long_only(
        argc: c_int,
        argv: *const *mut c_char,
        opts: *const c_char,
        long: *const LongOption,
        index: *mut c_int,
    ) -> c_int;
    static mut optind: c_int;
    static mut opterr: c_int;
    static mut optopt: c_int;
    static mut optreset: c_int;
    static mut optarg: *const c_char;
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn getopt_common(cpu: *mut Cpu, kind: u8) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let argc = m32_arg(cpu, 0) as c_int;
        let (gargv, gopts) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        let glong = if kind != 0 { m32_arg(cpu, 3) } else { 0 };
        let gindex = if kind != 0 { m32_arg(cpu, 4) } else { 0 };
        let (c_optind, c_optarg) = (data_cell(c"_optind"), data_cell(c"_optarg"));
        let (c_opterr, c_optopt) = (data_cell(c"_opterr"), data_cell(c"_optopt"));
        let c_optreset = data_cell(c"_optreset");
        if !(0..=4096).contains(&argc) || gargv == 0 || gopts == 0 {
            return m32_ok(cpu, u32::MAX);
        }
        let mut argv: Vec<*mut c_char> = (0..argc as u32).map(|i| hptr(m32_rd(gargv + 4 * i))).collect();
        argv.push(core::ptr::null_mut());
        let mut long = Vec::new();
        while glong != 0 && long.len() < 1024 && m32_rd(glong + 16 * long.len() as u32) != 0 {
            let at = glong + 16 * long.len() as u32;
            long.push(LongOption {
                name: m32_h(m32_rd(at)).cast(),
                has_arg: m32_rd(at + 4) as c_int,
                flag: hptr(m32_rd(at + 8)),
                val: m32_rd(at + 12) as c_int,
            });
        }
        long.push(LongOption {
            name: core::ptr::null(),
            has_arg: 0,
            flag: core::ptr::null_mut(),
            val: 0,
        });
        if c_optind != 0 {
            optind = m32_rd(c_optind) as c_int;
        }
        if c_opterr != 0 {
            opterr = m32_rd(c_opterr) as c_int;
        }
        if c_optreset != 0 {
            optreset = m32_rd(c_optreset) as c_int;
        }
        let mut longindex = if gindex != 0 { m32_rd(gindex) as c_int } else { 0 };
        let index: *mut c_int = if gindex != 0 {
            &mut longindex
        } else {
            core::ptr::null_mut()
        };
        let opts = m32_h(gopts).cast();
        let r = match kind {
            0 => getopt(argc, argv.as_ptr(), opts),
            1 => getopt_long(argc, argv.as_ptr(), opts, long.as_ptr(), index),
            _ => getopt_long_only(argc, argv.as_ptr(), opts, long.as_ptr(), index),
        };
        let guest = |p: *const c_char| if p.is_null() { 0 } else { h2g(p.cast()) as u32 };
        for (i, &a) in argv[..argc as usize].iter().enumerate() {
            m32_wr(gargv + 4 * i as u32, guest(a));
        }
        if gindex != 0 {
            m32_wr(gindex, longindex as u32);
        }
        if c_optind != 0 {
            m32_wr(c_optind, optind as u32);
        }
        if c_optarg != 0 {
            m32_wr(c_optarg, guest(optarg));
        }
        if c_optopt != 0 {
            m32_wr(c_optopt, optopt as u32);
        }
        if c_optreset != 0 {
            m32_wr(c_optreset, optreset as u32);
        }
        m32_ok(cpu, r as u32)
    }
}

// ---- kevent ----
// kevent and kevent64 take arrays, nchanges structures in and up to nevents out, where the database's r{} carries one.
// i386's struct kevent is 20 bytes, {ident, filter, flags, fflags, data, udata} with 4-byte ident, data and udata,
// against 32 on the host; kevent64_s is the same 48 bytes on both; a timeout's two longs are 4 bytes each.  udata comes
// back as the guest stored it.  Wine's server waits on its clients' sockets this way.

// ---- sendmsg, recvmsg, readv and writev ----
// sendmsg and recvmsg: i386's struct msghdr is {name, namelen, iov, iovlen, control, controllen, flags} in 28 bytes and
// an iovec {base, len} 8, where the database converts the header and hands the host an i386 iovec array.  The control
// data, the descriptors SCM_RIGHTS passes among it, has one layout on both (4-byte cmsghdr fields and alignment), and so
// do the names.  Wine's client and server talk this way.

const M32_MSG_IOV_MAX: u32 = 1024;

fn iov_in(giov: u32, n: u32) -> Vec<libc::iovec> {
    (0..n)
        .map(|i| libc::iovec {
            iov_base: hptr(m32_rd(giov + 8 * i)),
            iov_len: m32_rd(giov + 8 * i + 4) as usize,
        })
        .collect()
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn msg_call(cpu: *mut Cpu, receive: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let g = m32_arg(cpu, 1);
        let n = m32_rd(g + 12);
        if n > M32_MSG_IOV_MAX {
            return fail(cpu, libc::EMSGSIZE);
        }
        let mut iov = iov_in(m32_rd(g + 8), n);
        let mut m: libc::msghdr = core::mem::zeroed();
        m.msg_name = hptr(m32_rd(g));
        m.msg_namelen = m32_rd(g + 4);
        m.msg_iov = if n != 0 {
            iov.as_mut_ptr()
        } else {
            core::ptr::null_mut()
        };
        m.msg_iovlen = n as c_int;
        m.msg_control = hptr(m32_rd(g + 16));
        m.msg_controllen = m32_rd(g + 20);
        m.msg_flags = m32_rd(g + 24) as c_int;
        let (fd, flags) = (m32_arg(cpu, 0) as c_int, m32_arg(cpu, 2) as c_int);
        if !receive {
            let r = libc::sendmsg(fd, &m, flags);
            return ret(cpu, r as u32);
        }
        let r = libc::recvmsg(fd, &mut m, flags);
        let err = errno();
        if r >= 0 {
            m32_wr(g + 4, m.msg_namelen);
            m32_wr(g + 20, m.msg_controllen);
            m32_wr(g + 24, m.msg_flags as u32);
        }
        set_errno(err);
        ret(cpu, r as u32)
    }
}

/// readv and writev, and the positioned preadv and pwritev: an array of i386 iovecs, as in a msghdr above (Wine's
/// client sends each request to its server with writev).
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn iov_call(cpu: *mut Cpu, kind: u8) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let fd = m32_arg(cpu, 0) as c_int;
        let n = m32_arg(cpu, 2);
        if n > M32_MSG_IOV_MAX {
            return fail(cpu, libc::EINVAL);
        }
        let iov = iov_in(m32_arg(cpu, 1), n);
        let off = (u64::from(m32_arg(cpu, 3)) | u64::from(m32_arg(cpu, 4)) << 32) as libc::off_t;
        let (v, n) = (iov.as_ptr(), n as c_int);
        let r = match kind {
            0 => libc::readv(fd, v, n),
            1 => libc::writev(fd, v, n),
            2 => libc::preadv(fd, v, n, off),
            _ => libc::pwritev(fd, v, n, off),
        };
        ret(cpu, r as u32)
    }
}

// libcrypto 0.9.7's MD5_Init, MD5_Update and MD5_Final: the library is gone from Apple silicon, and CommonCrypto's
// CC_MD5 calls do the same with a context of the same layout (92 bytes: four state words, the bit count's two, a 64-byte
// block, its fill), so the guest's context is used where it is.  Firefox 3.6 links them.
unsafe extern "C" {
    fn CC_MD5_Init(c: *mut c_void) -> c_int;
    fn CC_MD5_Update(c: *mut c_void, data: *const c_void, len: u32) -> c_int;
    fn CC_MD5_Final(md: *mut u8, c: *mut c_void) -> c_int;
    fn wcscmp(a: *const i32, b: *const i32) -> c_int;
    fn wcslen(s: *const i32) -> usize;
}

fn kevent_timeout(g: u32) -> Option<libc::timespec> {
    (g != 0).then(|| ts_in(g))
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn kevent32(cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (kq, nch, nev) = (
            m32_arg(cpu, 0) as c_int,
            m32_arg(cpu, 2) as c_int,
            m32_arg(cpu, 4) as c_int,
        );
        let (gch, gev) = (m32_arg(cpu, 1), m32_arg(cpu, 3));
        let ts = kevent_timeout(m32_arg(cpu, 5));
        if !(0..=65536).contains(&nch) || !(0..=65536).contains(&nev) {
            return fail(cpu, libc::EINVAL);
        }
        let blank: libc::kevent = core::mem::zeroed();
        let ch: Vec<libc::kevent> = (0..nch as u32)
            .map(|i| {
                let g = gch + 20 * i;
                let mut k = blank;
                k.ident = m32_rd(g) as usize;
                k.filter = m32_rd(g + 4) as i16;
                k.flags = (m32_rd(g + 4) >> 16) as u16;
                k.fflags = m32_rd(g + 8);
                k.data = (m32_rd(g + 12) as i32) as isize;
                k.udata = m32_rd(g + 16) as usize as *mut c_void;
                k
            })
            .collect();
        let mut ev = vec![blank; nev as usize];
        let tp = ts.as_ref().map_or(core::ptr::null(), |t| t);
        let r = libc::kevent(kq, ch.as_ptr(), nch, ev.as_mut_ptr(), nev, tp);
        let err = errno();
        for (i, e) in ev.iter().take(r.max(0) as usize).enumerate() {
            let g = gev + 20 * i as u32;
            let (filter, flags, fflags, data, udata) = (e.filter, e.flags, e.fflags, e.data, e.udata);
            m32_wr(g, e.ident as u32);
            w16(g + 4, filter as u16);
            w16(g + 6, flags);
            m32_wr(g + 8, fflags);
            m32_wr(g + 12, data as i32 as u32);
            m32_wr(g + 16, udata as usize as u32);
        }
        set_errno(err);
        ret(cpu, r as u32)
    }
}

m32_handlers! {
    fn sp_exit(_vm, cpu) {
        log_exit(cpu, "exit");
        libc::fflush(core::ptr::null_mut());
        libc::exit((m32_arg(cpu, 0) & 0xff) as c_int)
    }

    fn sp_exit_now(_vm, cpu) {
        log_exit(cpu, "_exit");
        libc::fflush(core::ptr::null_mut());
        libc::_exit((m32_arg(cpu, 0) & 0xff) as c_int)
    }

    // SetFrontProcess(&psn) is how a game started by a script (Left 4 Dead 2 from Steam, through hl2.sh) came to the
    // front.  Today's cooperative activation ignores it while another app is active, so the game started unfocused:
    // throttled by engine_no_focus_sleep and without the mouse until the user switched away and back.  For the current
    // process the call still goes through, and the app also asks to activate once its run loop turns, which is honored.
    fn sp_set_front_process(_vm, cpu) {
        let same = libc::dlsym(libc::RTLD_DEFAULT, c"SameProcess".as_ptr());
        let set_front = libc::dlsym(libc::RTLD_DEFAULT, c"SetFrontProcess".as_ptr());
        let psn = m32_h(m32_arg(cpu, 0)).cast::<[u32; 2]>().cast_const();
        let current = [0u32, 2]; // kCurrentProcess
        let mut me = u8::from(psn.read_unaligned() == current);
        if me == 0 && !same.is_null() {
            type Same = unsafe extern "C" fn(*const [u32; 2], *const [u32; 2], *mut u8) -> i16;
            let same: Same = core::mem::transmute(same);
            if same(psn, &current, &mut me) != 0 {
                me = 0;
            }
        }
        if me != 0 {
            crate::m32::m32_activate_soon();
        }
        let r = if set_front.is_null() {
            0
        } else {
            let set_front: unsafe extern "C" fn(*const [u32; 2]) -> i16 = core::mem::transmute(set_front);
            set_front(psn)
        };
        m32_ok(cpu, i32::from(r) as u32)
    }

    // CoreGraphics' private process calls SDL 1.2's main makes a program started outside a bundle a foreground app
    // with: CPSGetCurrentProcess is GetCurrentProcess (a CPSProcessSerNum is a ProcessSerialNumber),
    // CPSEnableForegroundOperation TransformProcessType to a foreground application, and CPSSetFrontProcess
    // SetFrontProcess.  m32 had no declaration for them and answered 0 without doing anything, so such a program stayed
    // in the background without a menu bar.
    fn sp_cps_get_current_process(_vm, cpu) {
        let current = libc::dlsym(libc::RTLD_DEFAULT, c"GetCurrentProcess".as_ptr());
        let psn = m32_arg(cpu, 0);
        let r = if psn != 0 && !current.is_null() {
            let current: unsafe extern "C" fn(*mut c_void) -> i16 = core::mem::transmute(current);
            i32::from(current(m32_h(psn))) as u32
        } else {
            -50i32 as u32
        };
        m32_ok(cpu, r)
    }

    fn sp_cps_enable_foreground_operation(_vm, cpu) {
        let transform = libc::dlsym(libc::RTLD_DEFAULT, c"TransformProcessType".as_ptr());
        let psn = m32_arg(cpu, 0);
        if psn != 0 && !transform.is_null() {
            let transform: unsafe extern "C" fn(*const c_void, u32) -> i32 = core::mem::transmute(transform);
            transform(m32_h(psn), 1); // kProcessTransformToForegroundApplication; already one is no error to SDL
        }
        m32_ok(cpu, 0)
    }

    fn sp_ok0(_vm, cpu) {
        m32_ok(cpu, 0)
    }

    fn sp_stub_binder(vm, _cpu) {
        diag!("ocerz: m32: dyld_stub_binder reached: an import was left lazy\n");
        crate::vm::vm_request_exit(vm, 134);
        STEP_EXIT as i32
    }

    fn sp_tlv_bootstrap(vm, cpu) {
        crate::m32_thread::m32_tlv_trap(vm, cpu)
    }

    // ---- compiler-rt ----
    fn sp_udivdi3(_vm, cpu) {
        let v = arg64(cpu, 0).checked_div(arg64(cpu, 2)).unwrap_or(0);
        ret64(cpu, v)
    }
    fn sp_umoddi3(_vm, cpu) {
        let v = arg64(cpu, 0).checked_rem(arg64(cpu, 2)).unwrap_or(0);
        ret64(cpu, v)
    }
    fn sp_divdi3(_vm, cpu) {
        let (a, b) = (arg64(cpu, 0) as i64, arg64(cpu, 2) as i64);
        ret64(cpu, if b != 0 { a.wrapping_div(b) } else { 0 } as u64)
    }
    fn sp_moddi3(_vm, cpu) {
        let (a, b) = (arg64(cpu, 0) as i64, arg64(cpu, 2) as i64);
        ret64(cpu, if b != 0 { a.wrapping_rem(b) } else { 0 } as u64)
    }
    fn sp_muldi3(_vm, cpu) {
        ret64(cpu, arg64(cpu, 0).wrapping_mul(arg64(cpu, 2)))
    }
    fn sp_ashldi3(_vm, cpu) {
        ret64(cpu, arg64(cpu, 0) << (m32_arg(cpu, 2) & 63))
    }
    fn sp_ashrdi3(_vm, cpu) {
        ret64(cpu, (arg64(cpu, 0) as i64 >> (m32_arg(cpu, 2) & 63)) as u64)
    }
    fn sp_lshrdi3(_vm, cpu) {
        ret64(cpu, arg64(cpu, 0) >> (m32_arg(cpu, 2) & 63))
    }
    fn sp_cmpdi2(_vm, cpu) {
        let order = (arg64(cpu, 0) as i64).cmp(&(arg64(cpu, 2) as i64));
        m32_ok(cpu, (order as i32 + 1) as u32)
    }
    fn sp_ucmpdi2(_vm, cpu) {
        let order = arg64(cpu, 0).cmp(&arg64(cpu, 2));
        m32_ok(cpu, (order as i32 + 1) as u32)
    }
    fn sp_fixunsdfdi(_vm, cpu) {
        ret64(cpu, argd(cpu, 0) as u64)
    }
    fn sp_fixunssfdi(_vm, cpu) {
        ret64(cpu, argf(cpu, 0) as u64)
    }
    fn sp_fixdfdi(_vm, cpu) {
        ret64(cpu, argd(cpu, 0) as i64 as u64)
    }
    fn sp_fixsfdi(_vm, cpu) {
        ret64(cpu, argf(cpu, 0) as i64 as u64)
    }
    fn sp_floatdidf(_vm, cpu) {
        ret_st0(cpu, arg64(cpu, 0) as i64 as f64)
    }
    fn sp_floatundidf(_vm, cpu) {
        ret_st0(cpu, arg64(cpu, 0) as f64)
    }
    fn sp_floatdisf(_vm, cpu) {
        ret_st0(cpu, f64::from(arg64(cpu, 0) as i64 as f32))
    }
    fn sp_floatundisf(_vm, cpu) {
        ret_st0(cpu, f64::from(arg64(cpu, 0) as f32))
    }

    fn sp_bzero(_vm, cpu) {
        let (p, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if p != 0 && n != 0 {
            zero(p, n as usize);
        }
        m32_ok(cpu, 0)
    }

    // _FORTIFY_SOURCE entry points: the object-size argument only matters for the check, which the guest compiled in
    fn sp_memcpy_chk(_vm, cpu) {
        let (d, s, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        if n != 0 {
            out_bytes(d, m32_h(s).cast(), n as usize);
        }
        m32_ok(cpu, d)
    }
    fn sp_memset_chk(_vm, cpu) {
        let (d, c, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        if n != 0 {
            core::ptr::write_bytes(m32_h(d).cast::<u8>(), c as u8, n as usize);
        }
        m32_ok(cpu, d)
    }
    fn sp_strcpy_chk(_vm, cpu) {
        let (d, s) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        out_bytes(d, m32_h(s).cast(), libc::strlen(m32_h(s).cast()) + 1);
        m32_ok(cpu, d)
    }
    fn sp_stpcpy_chk(_vm, cpu) {
        let (d, s) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let n = libc::strlen(m32_h(s).cast());
        out_bytes(d, m32_h(s).cast(), n + 1);
        m32_ok(cpu, d.wrapping_add(n as u32))
    }
    fn sp_strcat_chk(_vm, cpu) {
        let (d, s) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        libc::strcat(m32_h(d).cast(), m32_h(s).cast());
        m32_ok(cpu, d)
    }
    fn sp_strncpy_chk(_vm, cpu) {
        let (d, s, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2) as usize);
        libc::strncpy(m32_h(d).cast(), m32_h(s).cast(), n);
        m32_ok(cpu, d)
    }
    fn sp_strncat_chk(_vm, cpu) {
        let (d, s, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2) as usize);
        libc::strncat(m32_h(d).cast(), m32_h(s).cast(), n);
        m32_ok(cpu, d)
    }
    fn sp_strlcpy_chk(_vm, cpu) {
        let (d, s, n) = (m32_h(m32_arg(cpu, 0)), m32_h(m32_arg(cpu, 1)), m32_arg(cpu, 2) as usize);
        m32_ok(cpu, strlcpy(d.cast(), s.cast(), n) as u32)
    }
    fn sp_strlcat_chk(_vm, cpu) {
        let (d, s, n) = (m32_h(m32_arg(cpu, 0)), m32_h(m32_arg(cpu, 1)), m32_arg(cpu, 2) as usize);
        m32_ok(cpu, strlcat(d.cast(), s.cast(), n) as u32)
    }

    // ---- files ----
    fn sp_stat(_vm, cpu) {
        stat_common(cpu, StatOf::Path, false)
    }
    fn sp_lstat(_vm, cpu) {
        stat_common(cpu, StatOf::Link, false)
    }
    fn sp_fstat(_vm, cpu) {
        stat_common(cpu, StatOf::Fd, false)
    }
    fn sp_stat64(_vm, cpu) {
        stat_common(cpu, StatOf::Path, true)
    }
    fn sp_lstat64(_vm, cpu) {
        stat_common(cpu, StatOf::Link, true)
    }
    fn sp_fstat64(_vm, cpu) {
        stat_common(cpu, StatOf::Fd, true)
    }
    fn sp_statfs(_vm, cpu) {
        statfs_common(cpu, false, false)
    }
    fn sp_fstatfs(_vm, cpu) {
        statfs_common(cpu, true, false)
    }
    fn sp_statfs64(_vm, cpu) {
        statfs_common(cpu, false, true)
    }
    fn sp_fstatfs64(_vm, cpu) {
        statfs_common(cpu, true, true)
    }
    fn sp_readdir(_vm, cpu) {
        readdir_common(cpu, false)
    }
    fn sp_readdir64(_vm, cpu) {
        readdir_common(cpu, true)
    }
    fn sp_readdir_r(_vm, cpu) {
        readdir_r_common(cpu, false)
    }
    fn sp_readdir_r64(_vm, cpu) {
        readdir_r_common(cpu, true)
    }
    fn sp_scandir(vm, cpu) {
        scandir_common(vm, cpu, false)
    }
    fn sp_scandir64(vm, cpu) {
        scandir_common(vm, cpu, true)
    }
    fn sp_alphasort(_vm, cpu) {
        alphasort_common(cpu, 8)
    }
    fn sp_alphasort64(_vm, cpu) {
        alphasort_common(cpu, 21)
    }
    fn sp_closedir(_vm, cpu) {
        let dir = host_of(m32_arg(cpu, 0));
        // the buffer is reused by the next opendir
        lock(&G_DIRBUFS).iter_mut().filter(|b| b.0 == dir as usize).for_each(|b| b.0 = 0);
        let r = if dir.is_null() { -1 } else { libc::closedir(dir.cast()) };
        ret(cpu, r as u32)
    }

    // ---- time ----
    fn sp_gmtime_r(_vm, cpu) {
        let out = m32_arg(cpu, 1);
        broken_down(cpu, false, out)
    }
    fn sp_localtime_r(_vm, cpu) {
        let out = m32_arg(cpu, 1);
        broken_down(cpu, true, out)
    }
    fn sp_gmtime(_vm, cpu) {
        broken_down(cpu, false, tm_static())
    }
    fn sp_localtime(_vm, cpu) {
        broken_down(cpu, true, tm_static())
    }
    fn sp_mktime(_vm, cpu) {
        mktime_common(cpu, false)
    }
    fn sp_timegm(_vm, cpu) {
        mktime_common(cpu, true)
    }
    fn sp_strftime(_vm, cpu) {
        let h = tm_in(m32_arg(cpu, 3));
        let (d, max) = (m32_h(m32_arg(cpu, 0)).cast(), m32_arg(cpu, 1) as usize);
        let r = libc::strftime(d, max, m32_h(m32_arg(cpu, 2)).cast(), &h);
        ret(cpu, r as u32)
    }
    fn sp_asctime(_vm, cpu) {
        unsafe extern "C" {
            fn asctime(tm: *const libc::tm) -> *const c_char;
        }
        let h = tm_in(m32_arg(cpu, 0));
        let g = cstring(asctime(&h));
        ret(cpu, g)
    }
    fn sp_ctime(_vm, cpu) {
        unsafe extern "C" {
            fn ctime(t: *const libc::time_t) -> *const c_char;
        }
        let t = time_in(m32_arg(cpu, 0));
        let g = cstring(ctime(&t));
        ret(cpu, g)
    }
    fn sp_gettimeofday(_vm, cpu) {
        let mut tv: libc::timeval = core::mem::zeroed();
        let r = libc::gettimeofday(&mut tv, core::ptr::null_mut());
        let g = m32_arg(cpu, 0);
        if r == 0 && g != 0 {
            ts_out(g, tv.tv_sec, tv.tv_usec.into());
        }
        ret(cpu, r as u32)
    }
    // struct rusage: two 8-byte timevals, then fourteen 4-byte longs (72 bytes)
    fn sp_getrusage(_vm, cpu) {
        let mut ru: libc::rusage = core::mem::zeroed();
        let r = libc::getrusage(m32_arg(cpu, 0) as c_int, &mut ru);
        let g = m32_arg(cpu, 1);
        if r == 0 && g != 0 {
            ts_out(g, ru.ru_utime.tv_sec, ru.ru_utime.tv_usec.into());
            ts_out(g + 8, ru.ru_stime.tv_sec, ru.ru_stime.tv_usec.into());
            let rest = (&raw const ru.ru_maxrss).cast::<u8>();
            for i in 0..14 {
                m32_wr(g + 16 + 4 * i, rest.add(8 * i as usize).cast::<u32>().read_unaligned());
            }
        }
        ret(cpu, r as u32)
    }
    fn sp_nanosleep(_vm, cpu) {
        let (a, b) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let want = ts_in(a);
        let mut left = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        let r = libc::nanosleep(&want, &mut left);
        if b != 0 {
            ts_out(b, left.tv_sec, left.tv_nsec);
        }
        ret(cpu, r as u32)
    }

    // ---- aio ----
    fn sp_aio_read(_vm, cpu) {
        aio_start(cpu, libc::aio_read)
    }
    fn sp_aio_write(_vm, cpu) {
        aio_start(cpu, libc::aio_write)
    }
    fn sp_aio_error(_vm, cpu) {
        let h = aio_host(m32_arg(cpu, 0), false);
        if h.is_null() {
            return fail(cpu, libc::EINVAL);
        }
        let r = libc::aio_error(h);
        ret(cpu, r as u32)
    }
    fn sp_aio_return(_vm, cpu) {
        let g = m32_arg(cpu, 0);
        let h = aio_host(g, false);
        if h.is_null() {
            return fail(cpu, libc::EINVAL);
        }
        let r = libc::aio_return(h);
        aio_forget(g);
        ret(cpu, r as u32)
    }
    fn sp_aio_cancel(_vm, cpu) {
        let g = m32_arg(cpu, 1);
        let h = if g != 0 { aio_host(g, false) } else { core::ptr::null_mut() };
        let r = libc::aio_cancel(m32_arg(cpu, 0) as c_int, h);
        ret(cpu, r as u32)
    }
    // aio_suspend(const struct aiocb *const list[], int n, const struct timespec *timeout)
    fn sp_aio_suspend(_vm, cpu) {
        let (list, t) = (m32_arg(cpu, 0), m32_arg(cpu, 2));
        let n = m32_arg(cpu, 1) as c_int;
        if !(0..=1024).contains(&n) {
            return fail(cpu, libc::EINVAL);
        }
        let hl: Vec<*const libc::aiocb> = (0..n as u32)
            .map(|i| {
                let g = m32_rd(list + 4 * i);
                if g != 0 { aio_host(g, false).cast_const() } else { core::ptr::null() }
            })
            .collect();
        let ts = if t != 0 { ts_in(t) } else { libc::timespec { tv_sec: 0, tv_nsec: 0 } };
        let tp = if t != 0 { &raw const ts } else { core::ptr::null() };
        let r = libc::aio_suspend(hl.as_ptr(), n, tp);
        ret(cpu, r as u32)
    }

    fn sp_select(_vm, cpu) {
        let t = m32_arg(cpu, 4);
        let mut tv: libc::timeval = core::mem::zeroed();
        if t != 0 {
            tv.tv_sec = i64::from(m32_rd(t) as i32);
            tv.tv_usec = m32_rd(t + 4) as i32;
        }
        let tp = if t != 0 { &raw mut tv } else { core::ptr::null_mut() };
        let set = |n| host_of(m32_arg(cpu, n)).cast::<libc::fd_set>();
        let r = libc::select(m32_arg(cpu, 0) as c_int, set(1), set(2), set(3), tp);
        if t != 0 {
            ts_out(t, tv.tv_sec, tv.tv_usec.into());
        }
        ret(cpu, r as u32)
    }

    // open(path, flags, ...) and fcntl(fd, cmd, ...): one optional int, or a flock pointer (same layout: off_t pairs)
    fn sp_open(_vm, cpu) {
        let path = m32_h(m32_arg(cpu, 0)).cast::<c_char>();
        let fd = libc::open(path, m32_arg(cpu, 1) as c_int, m32_arg(cpu, 2) as c_int);
        if cached!(bool, m32log("files")) {
            let text = m32_str(m32_arg(cpu, 0));
            diag!("ocerz: m32: file open {} -> {fd}\n", String::from_utf8_lossy(&text[..text.len().min(300)]));
        }
        ret(cpu, fd as u32)
    }
    fn sp_openat(_vm, cpu) {
        let path = m32_h(m32_arg(cpu, 1)).cast();
        let (flags, mode) = (m32_arg(cpu, 2) as c_int, m32_arg(cpu, 3) as c_int);
        let fd = libc::openat(m32_arg(cpu, 0) as c_int, path, flags, mode);
        ret(cpu, fd as u32)
    }
    fn sp_fcntl(_vm, cpu) {
        let (fd, cmd) = (m32_arg(cpu, 0) as c_int, m32_arg(cpu, 1) as c_int);
        let a = m32_arg(cpu, 2);
        // flock, a path buffer: no pointers or longs inside that differ
        let pointer = [libc::F_GETLK, libc::F_SETLK, libc::F_SETLKW, libc::F_GETPATH, libc::F_PREALLOCATE,
                       libc::F_RDADVISE];
        let r = if pointer.contains(&cmd) {
            libc::fcntl(fd, cmd, m32_h(a))
        } else {
            libc::fcntl(fd, cmd, a as c_int)
        };
        ret(cpu, r as u32)
    }

    // ---- memory ----
    fn sp_mprotect(_vm, cpu) {
        let (g, len) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let prot = m32_arg(cpu, 2) as c_int;
        if g & 0xfff != 0 || u64::from(g) + u64::from(len) > M32_HANDLE_LO {
            return fail(cpu, libc::EINVAL);
        }
        if prot & libc::PROT_WRITE != 0 && len != 0 {
            let mut p = u64::from(g & !0x3fff);
            let hi = (u64::from(g) + u64::from(len) + 0x3fff) & !0x3fff;
            while p < hi {
                if crate::mem::addr_readable(p) != 0 {
                    crate::mem::protect(p, 0x4000, RW);
                }
                p += 0x4000;
            }
        }
        ret(cpu, 0)
    }
    fn sp_mmap(_vm, cpu) {
        let (want, len) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let (prot, flags, fd) = (m32_arg(cpu, 2) as c_int, m32_arg(cpu, 3) as c_int, m32_arg(cpu, 4) as c_int);
        let g = m32_mmap(want, len, prot, flags, fd, arg64(cpu, 5));
        ret(cpu, g)
    }
    fn sp_munmap(_vm, cpu) {
        let (g, len) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if g & 0x3fff == 0 {
            crate::mem::unmap(g.into(), map_len(len)); // ponytail: a partial 4 KB unmap keeps the host page
        }
        ret(cpu, 0)
    }
    // Foundation's page calls hand out memory the program writes, which has to be in the window: SDL 1.2's main
    // converts its arguments to UTF-16 in NSAllocateMemoryPages' pages (Armagetron Advanced), and given host pages it
    // got a handle cell instead and wrote past it
    fn sp_ns_allocate_memory_pages(_vm, cpu) {
        let n = m32_arg(cpu, 0);
        let g = if n != 0 { m32_mmap(0, n, RW, libc::MAP_ANON | libc::MAP_PRIVATE, -1, 0) } else { 0 };
        m32_ok(cpu, if g == M32_MAP_FAILED { 0 } else { g })
    }
    fn sp_ns_deallocate_memory_pages(_vm, cpu) {
        let (g, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if g != 0 && g & 0x3fff == 0 {
            crate::mem::unmap(g.into(), map_len(n));
        }
        m32_ok(cpu, 0)
    }
    fn sp_ns_copy_memory_pages(_vm, cpu) {
        let (s, d, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        if s != 0 && d != 0 && n != 0 {
            out_bytes(d, m32_h(s).cast(), n as usize);
        }
        m32_ok(cpu, 0)
    }
    fn sp_vm_allocate(_vm, cpu) {
        let (addrp, size, flags) = (m32_arg(cpu, 1), map_len(m32_arg(cpu, 2)), m32_arg(cpu, 3));
        let g = if flags & 1 == 0 {
            // not VM_FLAGS_ANYWHERE
            let g = m32_rd(addrp);
            if g & 0x3fff != 0 || crate::mem::map_fixed(g.into(), size, RW) != OK { 0 } else { g }
        } else {
            crate::m32_mem::m32_map(size)
        };
        if g == 0 {
            return ret(cpu, 3); // KERN_NO_SPACE
        }
        m32_wr(addrp, g);
        ret(cpu, 0)
    }
    fn sp_vm_deallocate(_vm, cpu) {
        let (g, size) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        if g != 0 && g & 0x3fff == 0 {
            crate::mem::unmap(g.into(), map_len(size));
        }
        ret(cpu, 0)
    }
    fn sp_sbrk(_vm, cpu) {
        fail(cpu, libc::ENOMEM)
    }

    // ---- setjmp/longjmp: the guest's own registers in its own buffer (i386 jmp_buf is 72 bytes, sigjmp_buf 76) ----
    // layout (ours): 0 ebx, 4 esi, 8 edi, 12 ebp, 16 esp after return, 20 return eip
    fn sp_setjmp(_vm, cpu) {
        let (b, esp) = (m32_arg(cpu, 0), (*cpu).gpr[RSP as usize] as u32);
        let r = |i: u32| (*cpu).gpr[i as usize] as u32;
        m32_wr(b, r(RBX));
        m32_wr(b + 4, r(RSI));
        m32_wr(b + 8, r(RDI));
        m32_wr(b + 12, r(RBP));
        m32_wr(b + 16, esp + 4);
        m32_wr(b + 20, m32_rd(esp));
        m32_ret(cpu, 0, (*cpu).gpr[RDX as usize] as u32, 0);
        STEP_OK as i32
    }
    fn sp_longjmp(_vm, cpu) {
        let (b, v) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let c = &mut *cpu;
        c.gpr[RBX as usize] = m32_rd(b).into();
        c.gpr[RSI as usize] = m32_rd(b + 4).into();
        c.gpr[RDI as usize] = m32_rd(b + 8).into();
        c.gpr[RBP as usize] = m32_rd(b + 12).into();
        c.gpr[RSP as usize] = m32_rd(b + 16).into();
        c.rip = m32_rd(b + 20).into();
        c.gpr[RAX as usize] = if v != 0 { v.into() } else { 1 };
        STEP_OK as i32
    }

    // ---- signals ----
    fn sp_signal(_vm, cpu) {
        let (sig, h) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if sig == 0 || sig >= NSIG {
            return ret(cpu, u32::MAX); // SIG_ERR
        }
        let old = G_SIG_HANDLER[sig as usize].load(SeqCst);
        set_handler(sig, h, libc::SA_RESTART as u32); // signal() is BSD's: interrupted calls restart
        ret(cpu, old)
    }
    fn sp_sigaction(_vm, cpu) {
        let (sig, act, old) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        if sig == 0 || sig >= NSIG {
            return ret(cpu, u32::MAX);
        }
        if old != 0 {
            // struct sigaction: handler, mask, flags
            m32_wr(old, G_SIG_HANDLER[sig as usize].load(SeqCst));
            m32_wr(old + 4, 0);
            m32_wr(old + 8, G_SIG_FLAGS[sig as usize].load(SeqCst));
        }
        if act != 0 {
            set_handler(sig, m32_rd(act), m32_rd(act + 8));
        }
        ret(cpu, 0)
    }
    // sigaltstack(const stack_t *ss, stack_t *old): {ss_sp, ss_size, ss_flags}, kept for the guest's fault handlers;
    // the host thread keeps its own
    fn sp_sigaltstack(_vm, cpu) {
        let (ss, old) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let esp = (*cpu).gpr[RSP as usize] as u32;
        let mut stack = T_ALTSTACK.get();
        let on = stack.flags & SS_DISABLE == 0 && stack.holds(esp);
        if old != 0 {
            m32_wr(old, stack.sp);
            m32_wr(old + 4, stack.size);
            m32_wr(old + 8, (stack.flags & SS_DISABLE) | if on { SS_ONSTACK } else { 0 });
        }
        if ss != 0 {
            let flags = m32_rd(ss + 8);
            if on {
                return fail(cpu, libc::EPERM);
            }
            if flags & SS_DISABLE != 0 {
                stack.flags = SS_DISABLE;
            } else {
                stack = AltStack { sp: m32_rd(ss), size: m32_rd(ss + 4), flags: 0 };
            }
            T_ALTSTACK.set(stack);
        }
        ret(cpu, 0)
    }

    // ---- the machine ----
    fn sp_getpagesize(_vm, cpu) {
        ret(cpu, m32_page_size())
    }
    fn sp_sysconf(_vm, cpu) {
        let name = m32_arg(cpu, 0) as c_int;
        let v = if name == libc::_SC_PAGESIZE { i64::from(m32_page_size()) } else { libc::sysconf(name) };
        ret(cpu, v as u32)
    }
    // host_page_size(host, vm_size_t *size): KERN_SUCCESS
    fn sp_host_page_size(_vm, cpu) {
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), m32_page_size());
        }
        ret(cpu, 0)
    }
    fn sp_stack_chk_fail(vm, cpu) {
        let from = m32_rd((*cpu).gpr[RSP as usize] as u32);
        diag!("ocerz: m32: stack protector tripped (called from {from:#x})\n");
        crate::vm::vm_request_exit(vm, 134);
        STEP_EXIT as i32
    }
}

/// Hot pure calls straight to the host function: no signature walk, bridge frame or data refresh per call.
macro_rules! fast {
    ($($name:ident($cpu:ident) = $e:expr;)*) => {
        m32_handlers! {
            $(fn $name(_vm, $cpu) {
                let v: u32 = $e;
                m32_ok($cpu, v)
            })*
        }
    };
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn h(cpu: *const Cpu, n: i32) -> *mut c_void {
    // SAFETY: per the contract.
    m32_h(unsafe { m32_arg(cpu, n) })
}

/// A libkern atomic acts on the guest's own 4- and 8-byte cells in place: pointers and longs are 32-bit on i386, and a
/// guest pointer value must not be converted (the generic crossing would hand the host a translated pointer).
///
/// # Safety
///
/// `cpu` at the call, argument `n` the cell.
unsafe fn cell32<'a>(cpu: *const Cpu, n: i32) -> &'a AtomicU32 {
    // SAFETY: per the contract.
    unsafe { AtomicU32::from_ptr(h(cpu, n).cast()) }
}

fn cas32(p: &AtomicU32, old: u32, new: u32) -> u32 {
    p.compare_exchange(old, new, SeqCst, SeqCst).is_ok().into()
}

fast! {
    // The classifiers isinf/isnan/isfinite/signbit/isnormal compile to in i386 code (the 10.x SDK's math.h).
    // libSystem's declarations have none of them, so they resolved to "return 0": every float was neither NaN nor
    // infinite, and not finite either.  0 or 1, as Apple's answer.
    sp_isinff(cpu) = argf(cpu, 0).is_infinite().into();
    sp_isnanf(cpu) = argf(cpu, 0).is_nan().into();
    sp_isfinitef(cpu) = argf(cpu, 0).is_finite().into();
    sp_isnormalf(cpu) = argf(cpu, 0).is_normal().into();
    sp_signbitf(cpu) = argf(cpu, 0).is_sign_negative().into();
    sp_isinfd(cpu) = argd(cpu, 0).is_infinite().into();
    sp_isnand(cpu) = argd(cpu, 0).is_nan().into();
    sp_isfinited(cpu) = argd(cpu, 0).is_finite().into();
    sp_isnormald(cpu) = argd(cpu, 0).is_normal().into();
    sp_signbitd(cpu) = argd(cpu, 0).is_sign_negative().into();
    sp_fast_strlen(cpu) = libc::strlen(h(cpu, 0).cast()) as u32;
    sp_fast_strcmp(cpu) = libc::strcmp(h(cpu, 0).cast(), h(cpu, 1).cast()) as u32;
    sp_fast_strncmp(cpu) = libc::strncmp(h(cpu, 0).cast(), h(cpu, 1).cast(), m32_arg(cpu, 2) as usize) as u32;
    sp_fast_memcmp(cpu) = match m32_arg(cpu, 2) {
        0 => 0,
        n => libc::memcmp(h(cpu, 0), h(cpu, 1), n as usize) as u32,
    };
    // wchar_t is 4 bytes on both
    sp_fast_wcscmp(cpu) = wcscmp(h(cpu, 0).cast(), h(cpu, 1).cast()) as u32;
    sp_fast_wcslen(cpu) = wcslen(h(cpu, 0).cast()) as u32;
    sp_fast_memcpy(cpu) = {
        let n = m32_arg(cpu, 2) as usize;
        if n != 0 {
            libc::memmove(h(cpu, 0), h(cpu, 1), n);
        }
        m32_arg(cpu, 0)
    };
    sp_fast_memset(cpu) = {
        let n = m32_arg(cpu, 2) as usize;
        if n != 0 {
            libc::memset(h(cpu, 0), m32_arg(cpu, 1) as c_int, n);
        }
        m32_arg(cpu, 0)
    };
    sp_fast_barrier(cpu) = {
        core::sync::atomic::fence(SeqCst);
        0
    };
    // CompareAndSwap32/Int/Long/Ptr(old, new, cell)
    sp_osa_cas32(cpu) = cas32(cell32(cpu, 2), m32_arg(cpu, 0), m32_arg(cpu, 1));
    // Add32(amount, cell): new value
    sp_osa_add32(cpu) = cell32(cpu, 1).fetch_add(m32_arg(cpu, 0), SeqCst).wrapping_add(m32_arg(cpu, 0));
    sp_osa_inc32(cpu) = cell32(cpu, 0).fetch_add(1, SeqCst).wrapping_add(1);
    sp_osa_dec32(cpu) = cell32(cpu, 0).fetch_sub(1, SeqCst).wrapping_sub(1);
    sp_osa_or32(cpu) = cell32(cpu, 1).fetch_or(m32_arg(cpu, 0), SeqCst) | m32_arg(cpu, 0);
    sp_osa_and32(cpu) = cell32(cpu, 1).fetch_and(m32_arg(cpu, 0), SeqCst) & m32_arg(cpu, 0);
    sp_spin_try(cpu) = cas32(cell32(cpu, 0), 0, 1);
    sp_spin_unlock(cpu) = {
        cell32(cpu, 0).store(0, Release);
        0
    };
}

macro_rules! fast_f {
    ($($name:ident = $f:ident;)*) => {
        m32_handlers! { $(fn $name(_vm, cpu) { ret_st0(cpu, f64::from(argf(cpu, 0).$f())) })* }
    };
}

macro_rules! fast_d {
    ($($name:ident = $f:ident;)*) => {
        m32_handlers! { $(fn $name(_vm, cpu) { ret_st0(cpu, argd(cpu, 0).$f()) })* }
    };
}

fast_f! {
    sp_fast_sinf = sin; sp_fast_cosf = cos; sp_fast_tanf = tan; sp_fast_sqrtf = sqrt; sp_fast_logf = ln;
    sp_fast_expf = exp; sp_fast_acosf = acos; sp_fast_asinf = asin; sp_fast_atanf = atan; sp_fast_floorf = floor;
    sp_fast_ceilf = ceil;
}

fast_d! {
    sp_fast_sin = sin; sp_fast_cos = cos; sp_fast_tan = tan; sp_fast_sqrt = sqrt; sp_fast_log = ln;
    sp_fast_exp = exp; sp_fast_acos = acos; sp_fast_asin = asin; sp_fast_atan = atan; sp_fast_floor = floor;
    sp_fast_ceil = ceil; sp_fast_log10 = log10;
}

unsafe extern "C" {
    safe fn fmodf(x: f32, y: f32) -> f32;
    safe fn fmod(x: f64, y: f64) -> f64;
}

m32_handlers! {
    fn sp_fast_powf(_vm, cpu) {
        ret_st0(cpu, argf(cpu, 0).powf(argf(cpu, 1)).into())
    }
    fn sp_fast_atan2f(_vm, cpu) {
        ret_st0(cpu, argf(cpu, 0).atan2(argf(cpu, 1)).into())
    }
    fn sp_fast_fmodf(_vm, cpu) {
        ret_st0(cpu, fmodf(argf(cpu, 0), argf(cpu, 1)).into())
    }
    fn sp_fast_pow(_vm, cpu) {
        ret_st0(cpu, argd(cpu, 0).powf(argd(cpu, 2)))
    }
    fn sp_fast_atan2(_vm, cpu) {
        ret_st0(cpu, argd(cpu, 0).atan2(argd(cpu, 2)))
    }
    fn sp_fast_fmod(_vm, cpu) {
        ret_st0(cpu, fmod(argd(cpu, 0), argd(cpu, 2)))
    }

    // Add64(int64 amount, int64 *cell)
    fn sp_osa_add64(_vm, cpu) {
        let amount = arg64(cpu, 0);
        let cell = AtomicU64::from_ptr(h(cpu, 2).cast());
        ret64(cpu, cell.fetch_add(amount, SeqCst).wrapping_add(amount))
    }
    // CompareAndSwap64(old, new, cell)
    fn sp_osa_cas64(_vm, cpu) {
        let cell = AtomicU64::from_ptr(h(cpu, 4).cast());
        let ok = cell.compare_exchange(arg64(cpu, 0), arg64(cpu, 2), SeqCst, SeqCst).is_ok();
        m32_ok(cpu, ok.into())
    }
    // ponytail: yields instead of spinning; guests hold these locks only briefly
    fn sp_spin_lock(_vm, cpu) {
        let l = cell32(cpu, 0);
        while cas32(l, 0, 1) == 0 {
            libc::sched_yield();
        }
        m32_ok(cpu, 0)
    }

    fn sp_vm_region(_vm, cpu) {
        region(cpu, false)
    }
    fn sp_mach_vm_region(_vm, cpu) {
        region(cpu, true)
    }
    // vm_region_recurse_64(task, address*, size*, nesting_depth*, info, count*)
    fn sp_vm_region_recurse_64(_vm, cpu) {
        let (ga, gs, gd, gcnt) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3), m32_arg(cpu, 5));
        let mut a = m32_h(m32_rd(ga)) as u64;
        let mut sz = 0;
        let asked = m32_rd(ga);
        let info = h(cpu, 4).cast::<c_int>();
        let (mut depth, mut cnt, mut kr);
        loop {
            depth = m32_rd(gd);
            cnt = m32_rd(gcnt);
            kr = mach_vm_region_recurse(mach_task_self_, &mut a, &mut sz, &mut depth, info, &mut cnt);
            if kr != KERN_SUCCESS
                || info.read_unaligned() != libc::PROT_NONE
                || a >= guest_base() + M32_WINDOW
            {
                break;
            }
            a += sz; // unused window: free, as unmapped address space is in a real 32-bit process
        }
        let kr = window_region(ga, gs, false, a, sz, kr);
        static N: AtomicU64 = AtomicU64::new(0);
        if cached!(bool, m32log("vmregion")) {
            let n = N.fetch_add(1, Relaxed) + 1;
            if n < 64 || n % 20000 == 0 {
                diag!(
                    "ocerz: m32: vm_region_recurse_64 #{n} {asked:#x} -> {:#x}+{:#x} depth {depth} kr {kr} <- {:#x}\n",
                    m32_rd(ga),
                    m32_rd(gs),
                    m32_rd((*cpu).gpr[RSP as usize] as u32)
                );
            }
        }
        if kr == KERN_SUCCESS {
            m32_wr(gd, depth);
            m32_wr(gcnt, cnt);
        }
        m32_ok(cpu, kr as u32)
    }
    // vm_read_overwrite(task, address, size, data, outsize*): a guest's safe read of its own memory
    fn sp_vm_read_overwrite(_vm, cpu) {
        let mut out = 0;
        let (from, to) = (h(cpu, 1) as u64, h(cpu, 3) as u64);
        let kr = mach_vm_read_overwrite(mach_task_self_, from, m32_arg(cpu, 2).into(), to, &mut out);
        if m32_arg(cpu, 4) != 0 {
            m32_wr(m32_arg(cpu, 4), out as u32);
        }
        m32_ok(cpu, kr as u32)
    }

    fn sp_mach_absolute_time(_vm, cpu) {
        ret64(cpu, now_ns())
    }
    fn sp_mach_timebase_info(_vm, cpu) {
        m32_wr(m32_arg(cpu, 0), 1);
        m32_wr(m32_arg(cpu, 0) + 4, 1);
        m32_ok(cpu, 0)
    }
    fn sp_absolute_to_nanoseconds(_vm, cpu) {
        ret64(cpu, arg64(cpu, 0))
    }
    // a Duration: negative microseconds when they fit, else positive milliseconds (DriverServices.h)
    fn sp_absolute_to_duration(_vm, cpu) {
        let us = arg64(cpu, 0) / 1000;
        let ms = us / 1000;
        let v = if us <= 0x7fff_ffff { (-(us as i32)) as u32 } else { ms.min(0x7fff_ffff) as u32 };
        m32_ok(cpu, v)
    }
    fn sp_bootstrap_look_up(_vm, cpu) {
        bootstrap_query(cpu, bootstrap_look_up)
    }
    fn sp_bootstrap_check_in(_vm, cpu) {
        bootstrap_query(cpu, bootstrap_check_in)
    }
    // bootstrap_register takes a name_t, which crosses as the pointer C passes; the ports are names
    fn sp_bootstrap_register(_vm, cpu) {
        let r = bootstrap_register(m32_arg(cpu, 0), h(cpu, 1).cast(), m32_arg(cpu, 2));
        ret(cpu, r as u32)
    }

    fn sp_dispatch_once(vm, cpu) {
        let blk = m32_arg(cpu, 1);
        once_run(vm, m32_arg(cpu, 0), if blk != 0 { m32_rd(blk + 12) } else { 0 }, blk);
        m32_ok(cpu, 0)
    }
    fn sp_dispatch_once_f(vm, cpu) {
        once_run(vm, m32_arg(cpu, 0), m32_arg(cpu, 2), m32_arg(cpu, 1));
        m32_ok(cpu, 0)
    }

    fn sp_getaddrinfo(_vm, cpu) {
        let (node, serv) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let (gh, gres) = (m32_arg(cpu, 2), m32_arg(cpu, 3));
        let mut hints: libc::addrinfo = core::mem::zeroed();
        if gh != 0 {
            // flags, family, socktype, protocol
            core::ptr::copy_nonoverlapping(m32_h(gh).cast::<u8>(), (&raw mut hints).cast(), 16);
        }
        let mut list = core::ptr::null_mut();
        let hp = if gh != 0 { &raw const hints } else { core::ptr::null() };
        let mut r = libc::getaddrinfo(hptr(node), hptr(serv), hp, &mut list);
        let mut head = 0;
        if r == 0 {
            match addrinfo_copy(list) {
                Ok(h) => head = h,
                Err(partial) => {
                    addrinfo_free(partial);
                    r = EAI_MEMORY;
                }
            }
        }
        if !list.is_null() {
            libc::freeaddrinfo(list);
        }
        if gres != 0 {
            m32_wr(gres, head);
        }
        ret(cpu, r as u32)
    }
    fn sp_freeaddrinfo(_vm, cpu) {
        addrinfo_free(m32_arg(cpu, 0));
        m32_ok(cpu, 0)
    }
    fn sp_gethostbyname(_vm, cpu) {
        let g = host_entry(m32_arg(cpu, 0));
        m32_ok(cpu, g)
    }

    // pipe(int fds[2]): an array the generator cannot describe, the same bytes to both sides (libevent's wakeup pipe in
    // Left 4 Dead 2's Chromium)
    fn sp_pipe(_vm, cpu) {
        let fds = m32_arg(cpu, 0);
        if fds == 0 {
            return fail(cpu, libc::EFAULT);
        }
        let r = libc::pipe(m32_h(fds).cast());
        ret(cpu, r as u32)
    }
    // ioctl(fd, request, ...): one argument, guest memory when the request carries data (IOC_IN/IOC_OUT), else a number
    fn sp_ioctl(_vm, cpu) {
        const IOC_OUT: u64 = 0x4000_0000;
        const IOC_IN: u64 = 0x8000_0000;
        let req = u64::from(m32_arg(cpu, 1));
        let a = m32_arg(cpu, 2);
        let arg = if req & (IOC_IN | IOC_OUT) != 0 && a != 0 { m32_h(a) } else { a as usize as *mut c_void };
        let r = libc::ioctl(m32_arg(cpu, 0) as c_int, req, arg);
        ret(cpu, r as u32)
    }

    fn sp_execv(vm, cpu) {
        exec_guest(vm, cpu, 0)
    }
    fn sp_execve(vm, cpu) {
        let genv = m32_arg(cpu, 2);
        exec_guest(vm, cpu, genv)
    }
    fn sp_posix_spawn(vm, cpu) {
        spawn_guest(vm, cpu, false)
    }
    fn sp_posix_spawnp(vm, cpu) {
        spawn_guest(vm, cpu, true)
    }
    // syscall(number, ...): the raw system calls m32 answers (m32_selfload.rs), in libc's convention: -1 and errno
    // where the kernel's sets the carry flag, a 64-bit result (lseek, thread_selfid) in edx:eax.  Being variadic it had
    // no crossing and answered 0, so syscall(SYS_thread_selfid) gave every thread the same id.
    fn sp_syscall(vm, cpu) {
        let esp = (*cpu).gpr[RSP as usize] as u32;
        let back = m32_rd(esp);
        (*cpu).gpr[RAX as usize] = m32_arg(cpu, 0).into();
        // the number's slot stands for the return address: arguments at [sp + 4]
        (*cpu).gpr[RSP as usize] = u64::from(esp + 4);
        (*cpu).rip = back.into();
        let rc = crate::m32_selfload::m32_raw_syscall(vm, cpu, 0);
        if rc != STEP_OK as i32 {
            return rc;
        }
        (*cpu).gpr[RSP as usize] = u64::from(esp + 4); // as ret leaves it
        if (*cpu).rflags & CF != 0 {
            set_errno((*cpu).gpr[RAX as usize] as u32 as c_int);
            m32_save_errno(cpu);
            (*cpu).gpr[RAX as usize] = 0xffff_ffff;
            (*cpu).gpr[RDX as usize] = 0xffff_ffff;
        }
        STEP_OK as i32
    }

    // int _keymgr_get_and_lock_processwide_ptr_2(unsigned key, void **result)
    fn sp_keymgr_get_lock_2(_vm, cpu) {
        libc::pthread_mutex_lock(keymgr_lock());
        let slot = keymgr_slot(m32_arg(cpu, 0), None);
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), slot.unwrap_or(0));
        }
        m32_ok(cpu, if slot.is_some() { 0 } else { libc::ENOMEM as u32 })
    }
    // void *_keymgr_get_and_lock_processwide_ptr(unsigned key)
    fn sp_keymgr_get_lock(_vm, cpu) {
        libc::pthread_mutex_lock(keymgr_lock());
        let slot = keymgr_slot(m32_arg(cpu, 0), None);
        m32_ok(cpu, slot.unwrap_or(0))
    }
    // int _keymgr_set_and_unlock_processwide_ptr(unsigned key, void *ptr)
    fn sp_keymgr_set_unlock(_vm, cpu) {
        let slot = keymgr_slot(m32_arg(cpu, 0), Some(m32_arg(cpu, 1)));
        libc::pthread_mutex_unlock(keymgr_lock());
        m32_ok(cpu, if slot.is_some() { 0 } else { libc::ENOMEM as u32 })
    }
    // int _keymgr_unlock_processwide_ptr(unsigned key)
    fn sp_keymgr_unlock(_vm, cpu) {
        libc::pthread_mutex_unlock(keymgr_lock());
        m32_ok(cpu, 0)
    }

    fn sp_md5_init(_vm, cpu) {
        let c = m32_arg(cpu, 0);
        let r = if c != 0 { CC_MD5_Init(m32_h(c)) } else { 0 };
        m32_ok(cpu, r as u32)
    }
    fn sp_md5_update(_vm, cpu) {
        let (c, d, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        let data = if d != 0 { m32_h(d).cast_const() } else { c"".as_ptr().cast() };
        let r = if c != 0 && (d != 0 || n == 0) { CC_MD5_Update(m32_h(c), data, n) } else { 0 };
        m32_ok(cpu, r as u32)
    }
    fn sp_md5_final(_vm, cpu) {
        let (md, c) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let r = if md != 0 && c != 0 { CC_MD5_Final(m32_h(md).cast(), m32_h(c)) } else { 0 };
        m32_ok(cpu, r as u32)
    }

    fn sp_localeconv(_vm, cpu) {
        let g = lconv_guest(libc::localeconv().cast());
        m32_ok(cpu, g)
    }
    fn sp_localeconv_l(_vm, cpu) {
        unsafe extern "C" {
            fn localeconv_l(locale: *mut c_void) -> *const u8;
        }
        let loc = host_of(m32_arg(cpu, 0));
        // LC_GLOBAL_LOCALE is (locale_t)-1
        let loc = if loc.is_null() { usize::MAX as *mut c_void } else { loc };
        let g = lconv_guest(localeconv_l(loc));
        m32_ok(cpu, g)
    }

    fn sp_getopt(_vm, cpu) {
        getopt_common(cpu, 0)
    }
    fn sp_getopt_long(_vm, cpu) {
        getopt_common(cpu, 1)
    }
    fn sp_getopt_long_only(_vm, cpu) {
        getopt_common(cpu, 2)
    }

    fn sp_kevent(_vm, cpu) {
        kevent32(cpu)
    }
    fn sp_kevent64(_vm, cpu) {
        let (kq, nch, nev) = (m32_arg(cpu, 0) as c_int, m32_arg(cpu, 2) as c_int, m32_arg(cpu, 4) as c_int);
        let (gch, gev, flags) = (m32_arg(cpu, 1), m32_arg(cpu, 3), m32_arg(cpu, 5));
        let ts = kevent_timeout(m32_arg(cpu, 6));
        let ch = if nch > 0 { m32_h(gch).cast() } else { core::ptr::null() };
        let ev = if nev > 0 { m32_h(gev).cast() } else { core::ptr::null_mut() };
        let tp = ts.as_ref().map_or(core::ptr::null(), |t| t);
        let r = libc::kevent64(kq, ch, nch, ev, nev, flags, tp);
        ret(cpu, r as u32)
    }

    // fork and vfork: in the child libSystem sets mach_task_self_ and bootstrap_port afresh, since the names can differ
    // there, and so are the guest's copies of them (Wine's server forks to run as a daemon and then looks for the
    // bootstrap port).  vfork runs as fork, the child having its own copy of the window.
    fn sp_fork(_vm, cpu) {
        let pid = libc::fork();
        let err = errno();
        if pid == 0 {
            crate::m32_bridge::m32_refill_data(c"_mach_task_self_".as_ptr());
            crate::m32_bridge::m32_refill_data(c"_bootstrap_port".as_ptr());
        }
        set_errno(err);
        ret(cpu, pid as u32)
    }

    fn sp_sendmsg(_vm, cpu) {
        msg_call(cpu, false)
    }
    fn sp_recvmsg(_vm, cpu) {
        msg_call(cpu, true)
    }

    // i386_set_ldt and i386_get_ldt on ocerz's one table, which a segment register load reads: Wine gives each thread
    // an %fs selector for its TEB this way, LDT_AUTO_ALLOC (-1) choosing the index.  The 8-byte descriptors are read and
    // written in the window.
    fn sp_i386_set_ldt(_vm, cpu) {
        ldt_common(cpu, 5)
    }
    fn sp_i386_get_ldt(_vm, cpu) {
        ldt_common(cpu, 6)
    }

    fn sp_readv(_vm, cpu) {
        iov_call(cpu, 0)
    }
    fn sp_writev(_vm, cpu) {
        iov_call(cpu, 1)
    }
    fn sp_preadv(_vm, cpu) {
        iov_call(cpu, 2)
    }
    fn sp_pwritev(_vm, cpu) {
        iov_call(cpu, 3)
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn ldt_common(cpu: *mut Cpu, num: c_int) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let start = m32_arg(cpu, 0) as i32;
        let r = crate::syscall::ldt_call(num, start, m32_arg(cpu, 1).into(), m32_arg(cpu, 2) as i32);
        if r < 0 {
            set_errno((-r) as c_int);
        }
        ret(cpu, if r < 0 { u32::MAX } else { r as u32 })
    }
}

static SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_readv" => sp_readv, c"_writev" => sp_writev, c"_preadv" => sp_preadv, c"_pwritev" => sp_pwritev,
    c"_i386_set_ldt" => sp_i386_set_ldt, c"_i386_get_ldt" => sp_i386_get_ldt, c"_sendmsg" => sp_sendmsg,
    c"_recvmsg" => sp_recvmsg, c"_fork" => sp_fork, c"_vfork" => sp_fork, c"_kevent" => sp_kevent,
    c"_kevent64" => sp_kevent64, c"_bootstrap_register" => sp_bootstrap_register, c"_getopt" => sp_getopt,
    c"_getopt_long" => sp_getopt_long, c"_getopt_long_only" => sp_getopt_long_only, c"_localeconv" => sp_localeconv,
    c"_localeconv_l" => sp_localeconv_l, c"_MD5_Init" => sp_md5_init, c"_MD5_Update" => sp_md5_update,
    c"_MD5_Final" => sp_md5_final, c"_dispatch_once" => sp_dispatch_once, c"_dispatch_once_f" => sp_dispatch_once_f,
    c"__keymgr_get_and_lock_processwide_ptr_2" => sp_keymgr_get_lock_2,
    c"__keymgr_get_and_lock_processwide_ptr" => sp_keymgr_get_lock,
    c"__keymgr_set_and_unlock_processwide_ptr" => sp_keymgr_set_unlock,
    c"__keymgr_unlock_processwide_ptr" => sp_keymgr_unlock, c"_execv" => sp_execv, c"_execve" => sp_execve,
    c"_posix_spawn" => sp_posix_spawn, c"_posix_spawnp" => sp_posix_spawnp, c"_syscall" => sp_syscall,
    c"_ioctl" => sp_ioctl, c"_pipe" => sp_pipe, c"_getaddrinfo" => sp_getaddrinfo,
    c"_freeaddrinfo" => sp_freeaddrinfo, c"_gethostbyname" => sp_gethostbyname,
    c"_bootstrap_look_up" => sp_bootstrap_look_up, c"_bootstrap_check_in" => sp_bootstrap_check_in,
    c"_mach_absolute_time" => sp_mach_absolute_time, c"_mach_timebase_info" => sp_mach_timebase_info,
    c"_UpTime" => sp_mach_absolute_time, c"_AbsoluteToNanoseconds" => sp_absolute_to_nanoseconds,
    c"_AbsoluteToDuration" => sp_absolute_to_duration,
    c"_strlen" => sp_fast_strlen, c"_strcmp" => sp_fast_strcmp, c"_strncmp" => sp_fast_strncmp,
    c"_memcmp" => sp_fast_memcmp, c"_wcscmp" => sp_fast_wcscmp, c"_wcslen" => sp_fast_wcslen,
    c"_memcpy" => sp_fast_memcpy, c"_memmove" => sp_fast_memcpy, c"_memset" => sp_fast_memset,
    c"_OSMemoryBarrier" => sp_fast_barrier,
    c"___isinff" => sp_isinff, c"___isnanf" => sp_isnanf, c"___isfinitef" => sp_isfinitef,
    c"___isnormalf" => sp_isnormalf, c"___signbitf" => sp_signbitf, c"___isinfd" => sp_isinfd,
    c"___isnand" => sp_isnand, c"___isfinited" => sp_isfinited,
    // the old BSD name, which the SDK no longer declares (Left 4 Dead 2's vphysics)
    c"_finite" => sp_isfinited,
    c"___isnormald" => sp_isnormald, c"___signbitd" => sp_signbitd,
    c"_aio_read" => sp_aio_read, c"_aio_write" => sp_aio_write, c"_aio_error" => sp_aio_error,
    c"_aio_return" => sp_aio_return, c"_aio_cancel" => sp_aio_cancel, c"_aio_suspend" => sp_aio_suspend,
    c"_aio_suspend$UNIX2003" => sp_aio_suspend,
    c"_vm_region" => sp_vm_region, c"_vm_region_64" => sp_vm_region, c"_mach_vm_region" => sp_mach_vm_region,
    c"_vm_region_recurse_64" => sp_vm_region_recurse_64, c"_vm_read_overwrite" => sp_vm_read_overwrite,
    c"_OSAtomicCompareAndSwap32" => sp_osa_cas32, c"_OSAtomicCompareAndSwap32Barrier" => sp_osa_cas32,
    c"_OSAtomicCompareAndSwapInt" => sp_osa_cas32, c"_OSAtomicCompareAndSwapIntBarrier" => sp_osa_cas32,
    c"_OSAtomicCompareAndSwapLong" => sp_osa_cas32, c"_OSAtomicCompareAndSwapLongBarrier" => sp_osa_cas32,
    c"_OSAtomicCompareAndSwapPtr" => sp_osa_cas32, c"_OSAtomicCompareAndSwapPtrBarrier" => sp_osa_cas32,
    c"_OSAtomicCompareAndSwap64" => sp_osa_cas64, c"_OSAtomicCompareAndSwap64Barrier" => sp_osa_cas64,
    c"_OSAtomicAdd32" => sp_osa_add32, c"_OSAtomicAdd32Barrier" => sp_osa_add32,
    c"_OSAtomicIncrement32" => sp_osa_inc32, c"_OSAtomicIncrement32Barrier" => sp_osa_inc32,
    c"_OSAtomicDecrement32" => sp_osa_dec32, c"_OSAtomicDecrement32Barrier" => sp_osa_dec32,
    c"_OSAtomicOr32" => sp_osa_or32, c"_OSAtomicOr32Barrier" => sp_osa_or32,
    c"_OSAtomicAnd32" => sp_osa_and32, c"_OSAtomicAnd32Barrier" => sp_osa_and32,
    c"_OSAtomicAdd64" => sp_osa_add64, c"_OSAtomicAdd64Barrier" => sp_osa_add64,
    c"_OSSpinLockLock" => sp_spin_lock, c"_OSSpinLockTry" => sp_spin_try, c"_OSSpinLockUnlock" => sp_spin_unlock,
    c"_sinf" => sp_fast_sinf, c"_cosf" => sp_fast_cosf, c"_tanf" => sp_fast_tanf, c"_sqrtf" => sp_fast_sqrtf,
    c"_logf" => sp_fast_logf, c"_expf" => sp_fast_expf, c"_acosf" => sp_fast_acosf, c"_asinf" => sp_fast_asinf,
    c"_atanf" => sp_fast_atanf, c"_floorf" => sp_fast_floorf, c"_ceilf" => sp_fast_ceilf,
    c"_powf" => sp_fast_powf, c"_atan2f" => sp_fast_atan2f, c"_fmodf" => sp_fast_fmodf,
    c"_sin" => sp_fast_sin, c"_cos" => sp_fast_cos, c"_tan" => sp_fast_tan, c"_sqrt" => sp_fast_sqrt,
    c"_log" => sp_fast_log, c"_exp" => sp_fast_exp, c"_acos" => sp_fast_acos, c"_asin" => sp_fast_asin,
    c"_atan" => sp_fast_atan, c"_floor" => sp_fast_floor, c"_ceil" => sp_fast_ceil, c"_log10" => sp_fast_log10,
    c"_pow" => sp_fast_pow, c"_atan2" => sp_fast_atan2, c"_fmod" => sp_fast_fmod,
    c"___udivdi3" => sp_udivdi3, c"___umoddi3" => sp_umoddi3, c"___divdi3" => sp_divdi3,
    c"___moddi3" => sp_moddi3, c"___muldi3" => sp_muldi3, c"___ashldi3" => sp_ashldi3,
    c"___ashrdi3" => sp_ashrdi3, c"___lshrdi3" => sp_lshrdi3, c"___cmpdi2" => sp_cmpdi2,
    c"___ucmpdi2" => sp_ucmpdi2, c"___fixunsdfdi" => sp_fixunsdfdi, c"___fixunssfdi" => sp_fixunssfdi,
    c"___fixdfdi" => sp_fixdfdi, c"___fixsfdi" => sp_fixsfdi, c"___floatdidf" => sp_floatdidf,
    c"___floatundidf" => sp_floatundidf, c"___floatdisf" => sp_floatdisf, c"___floatundisf" => sp_floatundisf,
    c"___memcpy_chk" => sp_memcpy_chk, c"___memmove_chk" => sp_memcpy_chk, c"___memset_chk" => sp_memset_chk,
    c"___strcpy_chk" => sp_strcpy_chk, c"___stpcpy_chk" => sp_stpcpy_chk, c"___strcat_chk" => sp_strcat_chk,
    c"___strncpy_chk" => sp_strncpy_chk, c"___strncat_chk" => sp_strncat_chk,
    c"___strlcpy_chk" => sp_strlcpy_chk, c"___strlcat_chk" => sp_strlcat_chk,
    c"_stat" => sp_stat, c"_lstat" => sp_lstat, c"_fstat" => sp_fstat,
    c"_stat$INODE64" => sp_stat64, c"_lstat$INODE64" => sp_lstat64, c"_fstat$INODE64" => sp_fstat64,
    c"_stat64" => sp_stat64, c"_lstat64" => sp_lstat64, c"_fstat64" => sp_fstat64,
    c"_statfs" => sp_statfs, c"_fstatfs" => sp_fstatfs, c"_statfs$INODE64" => sp_statfs64,
    c"_fstatfs$INODE64" => sp_fstatfs64, c"_statfs64" => sp_statfs64, c"_fstatfs64" => sp_fstatfs64,
    c"_readdir" => sp_readdir, c"_readdir$INODE64" => sp_readdir64,
    c"_scandir" => sp_scandir, c"_scandir$INODE64" => sp_scandir64, c"_alphasort" => sp_alphasort,
    c"_alphasort$INODE64" => sp_alphasort64,
    c"_readdir_r" => sp_readdir_r, c"_readdir_r$INODE64" => sp_readdir_r64, c"_closedir" => sp_closedir,
    c"_gmtime_r" => sp_gmtime_r, c"_localtime_r" => sp_localtime_r, c"_gmtime" => sp_gmtime,
    c"_localtime" => sp_localtime, c"_mktime" => sp_mktime, c"_timegm" => sp_timegm,
    c"_strftime" => sp_strftime, c"_asctime" => sp_asctime, c"_ctime" => sp_ctime,
    c"_getrusage" => sp_getrusage, c"_gettimeofday" => sp_gettimeofday, c"_nanosleep" => sp_nanosleep,
    c"_select" => sp_select, c"_open" => sp_open, c"_openat" => sp_openat, c"_fcntl" => sp_fcntl,
    c"_NSAllocateMemoryPages" => sp_ns_allocate_memory_pages,
    c"_NSDeallocateMemoryPages" => sp_ns_deallocate_memory_pages,
    c"_NSCopyMemoryPages" => sp_ns_copy_memory_pages,
    c"_mmap" => sp_mmap, c"_munmap" => sp_munmap, c"_mprotect" => sp_mprotect, c"_madvise" => sp_ok0,
    c"_getpagesize" => sp_getpagesize, c"_sysconf" => sp_sysconf, c"_host_page_size" => sp_host_page_size,
    c"__host_page_size" => sp_host_page_size,
    c"_msync" => sp_ok0, c"_vm_allocate" => sp_vm_allocate, c"_vm_deallocate" => sp_vm_deallocate,
    c"_sbrk" => sp_sbrk,
    c"_setjmp" => sp_setjmp, c"__setjmp" => sp_setjmp, c"_sigsetjmp" => sp_setjmp,
    c"_longjmp" => sp_longjmp, c"__longjmp" => sp_longjmp, c"_siglongjmp" => sp_longjmp,
    c"_signal" => sp_signal, c"_sigaction" => sp_sigaction, c"_sigaltstack" => sp_sigaltstack,
    c"___bzero" => sp_bzero, c"_bzero" => sp_bzero, c"___stack_chk_fail" => sp_stack_chk_fail,
    c"_exit" => sp_exit,
    c"_SetFrontProcess" => sp_set_front_process, c"_CPSSetFrontProcess" => sp_set_front_process,
    c"_CPSGetCurrentProcess" => sp_cps_get_current_process,
    c"__CPSGetCurrentProcess" => sp_cps_get_current_process,
    c"_CPSEnableForegroundOperation" => sp_cps_enable_foreground_operation,
    c"__exit" => sp_exit_now,
    c"__Exit" => sp_exit_now,
    // ponytail: C++ static destructors do not run at exit
    c"___cxa_atexit" => sp_ok0,
    // nor at an image's unloading: nothing was registered
    c"___cxa_finalize" => sp_ok0,
    // GCC's crt3 offering its EH frames; m32_unwind finds them
    c"___keymgr_dwarf2_register_sections" => sp_ok0,
    c"dyld_stub_binder" => sp_stub_binder,
    c"__tlv_bootstrap" => sp_tlv_bootstrap,
};

/// Every table's entries by name, built once; the first entry of a name in table order is kept.
static SPECIAL_INDEX: LazyLock<HashMap<&'static [u8], M32Special>> = LazyLock::new(|| {
    let tables: [&[M32SpecialEntry]; 21] = [
        SPECIALS,
        crate::m32_stdio::M32_STDIO_SPECIALS,
        crate::m32_cf::M32_CF_SPECIALS,
        crate::m32_thread::M32_THREAD_SPECIALS,
        crate::m32_dyld::M32_DYLD_SPECIALS,
        crate::m32_objc::M32_OBJC_SPECIALS,
        crate::m32_blocks::M32_BLOCK_SPECIALS,
        crate::m32_objc_exc::M32_EXC_SPECIALS,
        crate::m32_zlib::M32_ZLIB_SPECIALS,
        crate::m32_unwind::M32_UNWIND_SPECIALS,
        crate::m32_gl::M32_GL_SPECIALS,
        crate::m32_audio::M32_AUDIO_SPECIALS,
        crate::m32_atsu::M32_ATSU_SPECIALS,
        crate::m32_qd::M32_QD_SPECIALS,
        crate::m32_agl::M32_AGL_SPECIALS,
        crate::m32_carbon::M32_CARBON_SPECIALS,
        crate::m32_controls::M32_CONTROLS_SPECIALS,
        crate::m32_tsearch::M32_TSEARCH_SPECIALS,
        crate::m32_cg::M32_CG_SPECIALS,
        crate::m32_iokit::M32_IOKIT_SPECIALS,
        crate::m32_cl::M32_CL_SPECIALS,
    ];
    let mut index = HashMap::new();
    for e in tables.into_iter().flatten() {
        // SAFETY: the tables' names are static C strings.
        index.entry(unsafe { cstr_bytes(e.name) }).or_insert(e.fn_);
    }
    index
});

fn find_special(name: &[u8]) -> M32Special {
    SPECIAL_INDEX.get(name).copied().flatten()
}

/// Port of C `m32_special` (src/m32_libsystem.c:2226): the exact import name first ($INODE64 variants can differ), then
/// without its variant suffix.
///
/// # Safety
///
/// `symbol` a C string.
pub unsafe fn m32_special(symbol: *const c_char) -> M32Special {
    // SAFETY: per the contract.
    let name = unsafe { cstr_bytes(symbol) };
    let mut f = find_special(name);
    if f.is_none() {
        if let Some(dollar) = name.iter().position(|&c| c == b'$') {
            f = find_special(&name[..dollar]);
        }
    }
    // SAFETY: per the contract.
    f.or_else(|| unsafe { crate::m32_carbon::m32_carbon_special(symbol) })
}
