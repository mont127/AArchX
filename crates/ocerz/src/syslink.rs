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

// TODO(port): C macro SL_ATTR = __attribute__ ( ( no_builtin , no_stack_protector , used ) ) (src/syslink.c:20)

/// Port of C `sl_sys3` (src/syslink.c:22).
fn sl_sys3(n: i64, a: i64, b: i64, c: i64) -> i64 {
    todo!("port sl_sys3")
}

/// Port of C `sl_len` (src/syslink.c:32).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sl_len(s: *const c_char) -> usize {
    todo!("port sl_len")
}

/// Port of C `sl_prefix` (src/syslink.c:40).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sl_prefix(s: *const c_char, p: *const c_char) -> i32 {
    todo!("port sl_prefix")
}

/// Port of C `sl_say` (src/syslink.c:48).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sl_say(s: *const c_char) {
    todo!("port sl_say")
}

/// Port of C `sl_imports_missing` (src/syslink.c:53).
fn sl_imports_missing() -> i32 {
    todo!("port sl_imports_missing")
}

/// Port of C `sl_resolve` (src/syslink.c:65).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sl_resolve(path: *const c_char, buf: *mut c_char, cap: usize) -> i32 {
    todo!("port sl_resolve")
}

/// Port of C `sl_check` (src/syslink.c:96).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sl_check(argc: i32, argv: *mut *mut c_char, envp: *mut *mut c_char, apple: *mut *mut c_char) {
    todo!("port sl_check")
}
