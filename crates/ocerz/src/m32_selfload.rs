//! i386 programs that load themselves (include/ocerz/m32.h).
//!
//! A UPX-packed executable has one segment, an LC_UNIXTHREAD entry, no libraries and no dylinker: the kernel
//! starts its stub, which makes raw system calls (sysenter, or int 0x80) to map the program it decompresses,
//! then reads that program's LC_LOAD_DYLINKER, opens /usr/lib/dyld, maps the i386 slice and jumps to its entry
//! with the program's mach header pushed above argc, as the kernel would have.  macOS has no i386 dyld any more,
//! and m32 is its own dyld, so the open is answered with a dyld of m32's making: a file holding one empty
//! segment and a thread state whose eip is the M32_ID_DYLD trap.  The stub maps it and jumps there, and
//! m32_dyld_entry takes the program from the mach header the stub pushed (m32_adopt_program) and starts it as
//! m32_run starts any other: its libraries, its fixups, its initializers, its entry.
//!
//! The raw calls are the few a loader stub makes, with darwin's i386 convention: the number in eax, the
//! arguments above the return address at the user stack (ecx for sysenter, which returns to edx), the result in
//! eax, and on failure the carry flag set and errno in eax.  m32_run keeps the addresses below the packed image
//! free until then, since the program unpacks there.  Kega Fusion 3.63's Mac build is packed this way.
//! OCERZ_M32_NO_SELFLOAD=1 starts such a program as any other, as before 2026-10-16.

use crate::cpu::{CF, Cpu, RAX, RCX, RDX, RSP};
use crate::diag;
use crate::interp::{STEP_EXIT, STEP_OK};
use crate::m32::{M32_ID_DYLD, m32_h, m32_rd, m32_trap_addr};
use crate::ocerz_log;
use crate::types::diag_write;
use crate::util::{cstr_bytes, getenv};
use crate::vm::Vm;
use core::ffi::{c_char, c_int};
use std::ffi::CString;
use std::sync::{Mutex, PoisonError};

/// The program that is loading itself.
static G_PATH: Mutex<Option<CString>> = Mutex::new(None);

fn program_path() -> CString {
    G_PATH
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_default()
}

/// Port of C `m32_selfload_begin` (src/m32_selfload.c:28).
///
/// # Safety
///
/// `path` a C string.
pub unsafe fn m32_selfload_begin(path: *const c_char) {
    // SAFETY: per the contract.
    let path = CString::new(unsafe { cstr_bytes(path) }).unwrap_or_default();
    *G_PATH.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
}

fn put32(img: &mut [u8], at: usize, v: u32) {
    img[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// A file descriptor for m32's dyld: an i386 MH_DYLINKER with one empty 16 KB segment at a free address of the window
/// and an LC_UNIXTHREAD whose eip is the M32_ID_DYLD trap.  The file is unlinked as soon as it is open.
fn dyld_fd() -> c_int {
    let at = crate::m32_mem::m32_map(0x4000);
    if at == 0 {
        return -1;
    }
    let mut img = [0u8; 0x4000];
    let len = img.len() as u32;
    put32(&mut img, 0, 0xfeed_face); // MH_MAGIC
    put32(&mut img, 4, 7); // CPU_TYPE_I386
    put32(&mut img, 8, 3); // CPU_SUBTYPE_I386_ALL
    put32(&mut img, 12, 7); // MH_DYLINKER
    put32(&mut img, 16, 2);
    put32(&mut img, 20, 56 + 80);
    let seg = 28;
    put32(&mut img, seg, 1); // LC_SEGMENT
    put32(&mut img, seg + 4, 56);
    img[seg + 8..seg + 14].copy_from_slice(b"__TEXT");
    put32(&mut img, seg + 24, at);
    put32(&mut img, seg + 28, len);
    put32(&mut img, seg + 36, len);
    put32(&mut img, seg + 40, 5); // VM_PROT_READ | VM_PROT_EXECUTE
    put32(&mut img, seg + 44, 5);
    let thr = seg + 56;
    put32(&mut img, thr, 5); // LC_UNIXTHREAD
    put32(&mut img, thr + 4, 80);
    put32(&mut img, thr + 8, 1); // x86_THREAD_STATE32
    put32(&mut img, thr + 12, 16);
    put32(&mut img, thr + 16 + 4 * 10, m32_trap_addr(M32_ID_DYLD)); // eip

    let mut dir = [0 as c_char; 1024];
    // SAFETY: the buffer's length is given.
    let got = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, dir.as_mut_ptr(), dir.len()) };
    // SAFETY: confstr leaves a C string.
    let dir = if got != 0 {
        // SAFETY: a NUL-terminated string, not null.
        unsafe { cstr_bytes(dir.as_ptr()) }
    } else {
        b"/tmp/"
    };
    let mut path = [dir, b"ocerz-m32-dyld.XXXXXX\0"].concat();
    // SAFETY: a writable template, and the descriptor it opens.
    unsafe {
        let fd = libc::mkstemp(path.as_mut_ptr().cast());
        if fd < 0 {
            return -1;
        }
        libc::unlink(path.as_ptr().cast());
        if libc::write(fd, img.as_ptr().cast(), img.len()) != img.len() as isize
            || libc::lseek(fd, 0, libc::SEEK_SET) != 0
        {
            libc::close(fd);
            return -1;
        }
        fd
    }
}

fn errno() -> c_int {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() }
}

fn set_errno(e: c_int) {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() = e };
}

/// The i386 system calls a program that loads itself makes, by number, with its argument words at `a`.
///
/// # Safety
///
/// The guest's own arguments.
unsafe fn syscall(nr: u32, a: impl Fn(u32) -> u32) -> i64 {
    let off = |lo: u32, hi: u32| (u64::from(a(lo)) | u64::from(a(hi)) << 32) as libc::off_t;
    // SAFETY: per the contract.
    unsafe {
        match nr {
            1 => {
                libc::fflush(core::ptr::null_mut());
                libc::exit((a(0) & 0xff) as c_int)
            }
            3 => libc::read(a(0) as c_int, m32_h(a(1)), a(2) as usize) as i64,
            4 => libc::write(a(0) as c_int, m32_h(a(1)), a(2) as usize) as i64,
            5 => {
                if crate::mem::addr_readable(a(0).into()) == 0 {
                    set_errno(libc::EFAULT);
                    return -1;
                }
                let path = m32_h(a(0)).cast::<c_char>().cast_const();
                let dyld = cstr_bytes(path).ends_with(b"/dyld");
                let fd = if dyld {
                    dyld_fd()
                } else {
                    libc::open(path, a(1) as c_int, a(2) as c_int)
                };
                if fd < 0 && errno() == 0 {
                    set_errno(libc::ENOENT);
                }
                fd.into()
            }
            6 => libc::close(a(0) as c_int).into(),
            20 => libc::getpid().into(),
            24 => libc::getuid().into(),
            25 => libc::geteuid().into(),
            37 => libc::kill(a(0) as libc::pid_t, a(1) as c_int).into(),
            39 => libc::getppid().into(),
            43 => libc::getegid().into(),
            47 => libc::getgid().into(),
            372 => {
                // thread_selfid: the thread's 64-bit id, in edx:eax
                let mut tid = 0;
                libc::pthread_threadid_np(0, &mut tid);
                tid as i64
            }
            73 => {
                // munmap: a partial 4 KB unmap keeps the host page, as the bridged call does
                if a(0) & 0x3fff == 0 {
                    crate::mem::unmap(a(0).into(), (u64::from(a(1)) + 0x3fff) & !0x3fff);
                }
                0
            }
            // mprotect, madvise: accepted without effect, as the bridged calls are
            74 | 75 => 0,
            78 => {
                // mincore: a page with a mapping in the window is in core, and a range with none is not mapped
                let lo = a(0) & !0xfff;
                let n = ((u64::from(a(1)) + u64::from(a(0) & 0xfff) + 0xfff) >> 12) as u32;
                let vec = a(2);
                let mut any = false;
                for i in 0..n {
                    let here = crate::mem::ocerz_addr_mapped(u64::from(lo) + u64::from(i) * 0x1000) == 1;
                    any |= here;
                    if vec != 0 {
                        *m32_h(vec + i).cast::<u8>() = here.into();
                    }
                }
                if any {
                    0
                } else {
                    set_errno(libc::ENOMEM);
                    -1
                }
            }
            153 => libc::pread(a(0) as c_int, m32_h(a(1)), a(2) as usize, off(3, 4)) as i64,
            197 => {
                let g = crate::m32_libsystem::m32_mmap(
                    a(0),
                    a(1),
                    a(2) as c_int,
                    a(3) as c_int,
                    a(4) as c_int,
                    u64::from(a(5)) | u64::from(a(6)) << 32,
                );
                if g == 0xffff_ffff { -1 } else { g.into() }
            }
            199 => libc::lseek(a(0) as c_int, off(1, 2), a(3) as c_int),
            _ => {
                let what = CString::new(nr.to_string()).unwrap_or_default();
                crate::m32_bridge::m32_log_once(
                    c"raw i386 system call not handled, failing with ENOSYS:".as_ptr(),
                    what.as_ptr(),
                );
                set_errno(libc::ENOSYS);
                -1
            }
        }
    }
}

/// Port of C `m32_raw_syscall` (src/m32_selfload.c:97): sysenter, or int 0x80.
///
/// # Safety
///
/// `cpu` at the instruction.
pub unsafe fn m32_raw_syscall(_vm: *mut Vm, cpu: *mut Cpu, sysenter: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let nr = (*cpu).gpr[RAX as usize] as u32 & 0xffff; // above it, the arguments' size in bytes
        let sp = (*cpu).gpr[if sysenter != 0 { RCX } else { RSP } as usize] as u32;
        let back = if sysenter != 0 {
            (*cpu).gpr[RDX as usize] as u32
        } else {
            (*cpu).rip as u32
        };
        set_errno(0);
        let r = syscall(nr, |n| m32_rd(sp + 4 + 4 * n));
        let e = errno();
        crate::flags::ocerz_flags_materialize(cpu);
        if r < 0 {
            (*cpu).rflags |= CF;
            (*cpu).gpr[RAX as usize] = u64::from(if e != 0 { e } else { libc::EINVAL } as u32);
        } else {
            (*cpu).rflags &= !CF;
            (*cpu).gpr[RAX as usize] = u64::from(r as u32);
            if nr == 199 || nr == 372 {
                (*cpu).gpr[RDX as usize] = (r as u64) >> 32;
            }
        }
        (*cpu).gpr[RSP as usize] = sp.into();
        (*cpu).rip = back.into();
    }
    STEP_OK as i32
}

/// Port of C `m32_dyld_entry` (src/m32_selfload.c:207): the M32_ID_DYLD trap.
///
/// # Safety
///
/// `vm`, `cpu` at the trap.
pub unsafe fn m32_dyld_entry(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let esp = (*cpu).gpr[RSP as usize] as u32;
        let (mh, sp) = (m32_rd(esp), esp + 4);
        let path = program_path();
        let shown = if path.is_empty() {
            "the program".into()
        } else {
            path.to_string_lossy()
        };
        let img = if path.is_empty() {
            core::ptr::null_mut()
        } else {
            crate::m32_dyld::m32_adopt_program(mh, path.as_ptr())
        };
        let exit = |code| {
            crate::vm::vm_request_exit(vm, code);
            STEP_EXIT as i32
        };
        if img.is_null() {
            diag!("ocerz: m32: {shown}: what it unpacked at {mh:#x} is not an i386 program m32 can load\n");
            return exit(65);
        }
        ocerz_log!(
            "m32: {} unpacked itself: mach header {:#x}, {} images\n",
            shown,
            mh,
            crate::m32_dyld::M32_NIMAGES.load(core::sync::atomic::Ordering::Relaxed)
        );
        if crate::m32_dyld::m32_fixup_all(0) != 0 {
            diag!("ocerz: m32: {shown}: required imports are unresolved\n");
            if getenv(c"OCERZ_M32_KEEP_GOING").is_none() {
                return exit(71);
            }
        }
        if (*img).entry_main == 0 && (*img).entry_thread == 0 {
            diag!("ocerz: m32: {shown} has no entry point\n");
            return exit(65);
        }
        let rc = crate::m32::m32_start_program(vm, img, sp, path.as_ptr());
        if rc >= 0 {
            return exit(rc);
        }
        STEP_OK as i32
    }
}
