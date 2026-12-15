//! ocerz -report [flags] program [args...]: a field report a tester can send (include/ocerz/report.h).
//!
//! A tester's log used to be whatever the terminal kept, from a command line built for that one bug, and it said
//! nothing about the Mac, the AArchX build or the program.  The report gathers that once and the same way for
//! everyone, into one text file:
//!
//!   - the AArchX version and when this ocerz was built, the Mac's model, chip and memory, the macOS version, whether
//!     Rosetta is installed and where the x86_64 shared cache cache mode maps is, if anywhere;
//!   - the program: its bundle's identifier and versions, its executable's architectures and the macOS each was
//!     built for, or the interpreter of a script;
//!   - the OCERZ_* and DYLD_* variables set, and the mode the program will run in and why;
//!   - for an x86_64 program, what ocerz -check says of it in native mode;
//!   - the run itself, made as `ocerz [flags] program [args]` would make it with OCERZ_ABORT_REPORT=1, so an abort
//!     in host code names its frames: how it ended and how long it took, every line ocerz printed (a crash report
//!     with its register lines), and the last lines of the program's own standard error.
//!
//! The run's standard error is shown on the terminal as it comes and kept; its standard output, the program's own,
//! is the terminal's and is not kept.  Ctrl-C ends the program, not the report.  Everything written is anonymized:
//! the home directory reads ~, any /Users/<name> /Users/<user>, the user's login and full name <user> and <name>,
//! and the computer's name <host>.  The file goes to the Desktop (OCERZ_REPORT_DIR names another directory), and
//! the last lines say where it is.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `Buf` (report.c:50).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Buf {
    pub p: *mut c_char,
    pub n: usize,
    pub cap: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(Buf, p) == 0);
    assert!(core::mem::offset_of!(Buf, n) == 8);
    assert!(core::mem::offset_of!(Buf, cap) == 16);
    assert!(core::mem::size_of::<Buf>() == 24);
    assert!(core::mem::align_of::<Buf>() == 8);
};

impl Default for Buf {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `bput` (src/report.c:52).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bput(b: *mut Buf, s: *const c_char, n: usize) {
    todo!("port bput")
}

/// Port of C `bprintf` (src/report.c:69).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bprintf(b: *mut Buf, fmt: *const c_char) {
    todo!("port bprintf")
}

/// C `static char[1024] g_home` (src/report.c:82).
static G_HOME: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static char[256] g_user` (src/report.c:82).
static G_USER: crate::util::RacyCell<[c_char; 256]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static char[256] g_name` (src/report.c:82).
static G_NAME: crate::util::RacyCell<[c_char; 256]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static char[256] g_host` (src/report.c:82).
static G_HOST: crate::util::RacyCell<[c_char; 256]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `anon_init` (src/report.c:84).
fn anon_init() {
    todo!("port anon_init")
}

/// Port of C `word_at` (src/report.c:103).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn word_at(s: *const c_char, n: usize, i: usize, w: *const c_char) -> i32 {
    todo!("port word_at")
}

/// Port of C `anon` (src/report.c:114).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn anon(out: *mut Buf, s: *const c_char, n: usize) {
    todo!("port anon")
}

/// Port of C `anon_str` (src/report.c:144).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn anon_str(out: *mut Buf, s: *const c_char) {
    todo!("port anon_str")
}

/// Port of C `sysctl_text` (src/report.c:148).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sysctl_text(name: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port sysctl_text")
}

/// Port of C `sysctl_num` (src/report.c:157).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sysctl_num(name: *const c_char) -> u64 {
    todo!("port sysctl_num")
}

/// Port of C `plist_file_string` (src/report.c:164).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn plist_file_string(path: *const c_char, key: *const c_char, out: *mut c_char, n: usize) -> i32 {
    todo!("port plist_file_string")
}

/// Port of C `exists` (src/report.c:184).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn exists(path: *const c_char) -> i32 {
    todo!("port exists")
}

/// Port of C `mac_facts` (src/report.c:190).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mac_facts(r: *mut Buf, self_: *const c_char) {
    todo!("port mac_facts")
}

/// Port of C `cpu_name` (src/report.c:229).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cpu_name(type_: i32, sub: i32) -> *const c_char {
    todo!("port cpu_name")
}

/// Port of C `version_text` (src/report.c:241).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn version_text(v: u32, out: *mut c_char, n: usize) {
    todo!("port version_text")
}

/// Port of C `slice_versions` (src/report.c:250).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slice_versions(fd: i32, off: u64, r: *mut Buf) {
    todo!("port slice_versions")
}

/// Port of C `slices` (src/report.c:286).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slices(path: *const c_char, r: *mut Buf, x86_64: *mut i32, i386: *mut i32) {
    todo!("port slices")
}

/// Port of C `run_capture` (src/report.c:342).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn run_capture(
    self_: *const c_char,
    argv: *mut *mut c_char,
    err: *mut Buf,
    tee: i32,
    both: i32,
    timeout_s: i32,
    secs: *mut f64,
) -> i32 {
    todo!("port run_capture")
}

/// Port of C `signal_name` (src/report.c:419).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn signal_name(sig: i32, out: *mut c_char, n: usize) {
    todo!("port signal_name")
}

/// Port of C `status_text` (src/report.c:426).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn status_text(st: i32, r: *mut Buf) {
    todo!("port status_text")
}

/// Port of C `log_sections` (src/report.c:445).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn log_sections(r: *mut Buf, err: *const Buf) {
    todo!("port log_sections")
}

/// Port of C `file_name_part` (src/report.c:503).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn file_name_part(path: *const c_char, out: *mut c_char, n: usize) {
    todo!("port file_name_part")
}

/// Port of C `ocerz_report_main` (src/report.c:516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn report_main(self_: *const c_char, argc: i32, argv: *mut *mut c_char) -> i32 {
    todo!("port ocerz_report_main")
}
