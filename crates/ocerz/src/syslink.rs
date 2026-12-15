//! ocerz links libSystem's sub-libraries themselves (libsystem_c, libsystem_kernel, ... : Makefile, SYSLIBS) and
//! not only libSystem.  dyld looks a symbol up in the library its import names, and through libSystem that is a walk
//! of its forty re-exported libraries: 50 thousand instructions an import, 0.75 ms of every launch of every program
//! for ocerz's 380 of them, before main.  The sub-libraries are linked weak, so an import a later macOS has moved to
//! another sub-library loads as NULL instead of stopping the launch; before anything else runs, this checks the
//! imports (the GOT, and each thread-local descriptor's thunk) and, finding one NULL, executes ocerz-umbrella beside
//! the real executable, the same program linked against libSystem alone.  It uses nothing it might be checking: the
//! kernel's executable_path, raw readlink, execve and write, its own string loops.  OCERZ_TEST_SYSLINK_FALLBACK=1
//! takes the fallback without a NULL, for the tests.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

// The C marks every function here `no_builtin` so no loop becomes a libSystem `memcpy`/`strlen` call; the loops
// below read and write through volatile accesses for the same reason, and Rust adds no stack protector.

unsafe extern "C" {
    #[link_name = "\x01section$start$__DATA_CONST$__got"]
    static GOT_START: *const c_void;
    #[link_name = "\x01section$end$__DATA_CONST$__got"]
    static GOT_END: *const c_void;
    #[link_name = "\x01section$start$__DATA$__thread_vars"]
    static TLV_START: u8;
    #[link_name = "\x01section$end$__DATA$__thread_vars"]
    static TLV_END: u8;
}

/// Port of C `sl_sys3` (src/syslink.c:22): a raw three-argument system call, `-errno` on failure.
///
/// # Safety
///
/// The arguments must be valid for system call `n`.
unsafe fn sl_sys3(n: i64, a: i64, b: i64, c: i64) -> i64 {
    let mut x0 = a;
    // SAFETY: a Darwin system call per the caller's contract; the kernel sets carry on failure.
    unsafe {
        core::arch::asm!(
            "svc #0x80",
            "b.cc 2f",
            "neg x0, x0",
            "2:",
            inout("x0") x0,
            inout("x1") b => _,
            in("x2") c,
            in("x16") n,
            options(nostack),
        );
    }
    x0
}

/// The byte at `s + i`, read so the compiler cannot turn the loop around it into a library call.
///
/// # Safety
///
/// `s + i` must be readable.
#[inline(always)]
unsafe fn at(s: *const c_char, i: usize) -> c_char {
    // SAFETY: per the contract.
    unsafe { s.add(i).read_volatile() }
}

/// Port of C `sl_len` (src/syslink.c:32).
///
/// # Safety
///
/// `s` must be NUL-terminated.
unsafe fn sl_len(s: *const c_char) -> usize {
    let mut n = 0;
    // SAFETY: up to the NUL, per the contract.
    while unsafe { at(s, n) } != 0 {
        n += 1;
    }
    n
}

/// Port of C `sl_prefix` (src/syslink.c:40).
///
/// # Safety
///
/// Both must be NUL-terminated.
unsafe fn sl_prefix(s: *const c_char, p: &[u8]) -> bool {
    for (i, &c) in p.iter().enumerate() {
        // SAFETY: `s` is read only while it matched `p`, so not past its NUL.
        if unsafe { at(s, i) } as u8 != c {
            return false;
        }
    }
    true
}

/// Port of C `sl_say` (src/syslink.c:48).
fn sl_say(s: &[u8]) {
    // SAFETY: write(2) of a live buffer.
    unsafe { sl_sys3(4, 2, s.as_ptr() as i64, s.len() as i64) };
}

/// Port of C `sl_imports_missing` (src/syslink.c:53).
fn sl_imports_missing() -> bool {
    // SAFETY: the linker-made section bounds delimit the GOT and the thread-local descriptors, three pointers each.
    unsafe {
        let mut p = &raw const GOT_START;
        while p < &raw const GOT_END {
            if p.read_volatile().is_null() {
                return true;
            }
            p = p.add(1);
        }
        let step = 3 * core::mem::size_of::<*const c_void>();
        let mut d = &raw const TLV_START;
        while d.wrapping_add(step) <= &raw const TLV_END {
            if d.cast::<*const c_void>().read_volatile().is_null() {
                return true;
            }
            d = d.add(step);
        }
    }
    false
}

/// Port of C `sl_resolve` (src/syslink.c:65): `path`, with every symbolic link along its last component
/// followed, in `buf`.
///
/// # Safety
///
/// `path` must be NUL-terminated.
unsafe fn sl_resolve(path: *const c_char, buf: &mut [c_char]) -> bool {
    let cap = buf.len();
    // SAFETY: per the contract.
    let n = unsafe { sl_len(path) };
    if n + 1 > cap {
        return false;
    }
    for i in 0..=n {
        // SAFETY: `i <= n`, inside the string and its NUL.
        unsafe { buf.as_mut_ptr().add(i).write_volatile(at(path, i)) };
    }
    for _ in 0..16 {
        let mut link = [0 as c_char; 1024];
        // SAFETY: readlink(2) of a NUL-terminated path into a live buffer.
        let got = unsafe { sl_sys3(58, buf.as_ptr() as i64, link.as_mut_ptr() as i64, link.len() as i64 - 1) };
        if got <= 0 {
            return true;
        }
        let got = got as usize;
        link[got] = 0;
        let dir = if link[0] as u8 == b'/' {
            0
        } else {
            // SAFETY: `buf` holds a NUL-terminated path.
            let mut dir = unsafe { sl_len(buf.as_ptr()) };
            while dir > 0 && buf[dir - 1] as u8 != b'/' {
                dir -= 1;
            }
            dir
        };
        if dir + got + 1 > cap {
            return false;
        }
        for i in 0..=got {
            // SAFETY: `dir + i < cap` and `i <= got` is inside `link`.
            unsafe { buf.as_mut_ptr().add(dir + i).write_volatile(at(link.as_ptr(), i)) };
        }
    }
    true
}

/// Port of C `sl_check` (src/syslink.c:96), the constructor both binaries register (see `main.rs`).
///
/// # Safety
///
/// Called by dyld as an initializer, with the process's argument, environment and apple vectors.
pub unsafe extern "C" fn sl_check(_argc: i32, argv: *mut *mut c_char, envp: *mut *mut c_char, apple: *mut *mut c_char) {
    // SAFETY: the vectors are null-terminated arrays of NUL-terminated strings, as dyld passes them.
    unsafe {
        let mut forced = false;
        let mut e = envp;
        while !e.is_null() && !(*e).is_null() && !forced {
            forced = sl_prefix(*e, b"OCERZ_TEST_SYSLINK_FALLBACK=1");
            e = e.add(1);
        }
        if !forced && !sl_imports_missing() {
            return;
        }
        let mut exe: *const c_char = core::ptr::null();
        let mut a = apple;
        while !a.is_null() && !(*a).is_null() && exe.is_null() {
            if sl_prefix(*a, b"executable_path=") {
                exe = (*a).add(16);
            }
            a = a.add(1);
        }
        let mut path = [0 as c_char; 2048];
        const NAME: &[u8] = b"ocerz-umbrella\0";
        if !exe.is_null() && sl_resolve(exe, &mut path) {
            let mut dir = sl_len(path.as_ptr());
            while dir > 0 && path[dir - 1] as u8 != b'/' {
                dir -= 1;
            }
            if dir + NAME.len() <= path.len() {
                for (i, &c) in NAME.iter().enumerate() {
                    path.as_mut_ptr().add(dir + i).write_volatile(c as c_char);
                }
                // The umbrella copy checks too and finds nothing missing: no second hop, but for the test's knob.
                let mut env = [core::ptr::null_mut::<c_char>(); 512];
                let mut pass = envp;
                if forced {
                    let mut k = 0;
                    let mut e = envp;
                    while !e.is_null() && !(*e).is_null() && k < 510 {
                        if !sl_prefix(*e, b"OCERZ_TEST_SYSLINK_FALLBACK=") {
                            env.as_mut_ptr().add(k).write_volatile(*e);
                            k += 1;
                        }
                        e = e.add(1);
                    }
                    env[k] = core::ptr::null_mut();
                    pass = env.as_mut_ptr();
                }
                sl_sys3(59, path.as_ptr() as i64, argv as i64, pass as i64);
            }
        }
        sl_say(
            b"ocerz: this macOS has moved a function ocerz takes from one of libSystem's libraries, and \
ocerz-umbrella, the copy that needs no such thing, is not beside ocerz: reinstall AArchX\n",
        );
        sl_sys3(1, 127, 0, 0);
    }
}

/// The type of a Mach-O initializer as dyld calls it.
pub type Initializer = unsafe extern "C" fn(i32, *mut *mut c_char, *mut *mut c_char, *mut *mut c_char);
