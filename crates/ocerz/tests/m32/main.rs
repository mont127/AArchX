//! m32's specials and raw system calls, called directly on a 32-bit cpu over the 4 GB window (the C tree's
//! `tests/unit/test_m32.c`).  These are the calls the i386 programs in `tests/m32` cannot pin on a machine without
//! Xcode 26, whose ld-classic is the last linker that links i386.
//!
//! QuickDraw's GWorlds and drawing are checked pixel by pixel in their guest memory.
//!
//! `carbon` as the argument runs the tests that need a window server session and `runtime/apis32` instead.
#![allow(
    clippy::missing_safety_doc,
    clippy::undocumented_unsafe_blocks,
    clippy::not_unsafe_ptr_arg_deref
)]

#[path = "../common/mod.rs"]
mod common;

mod carbon;
mod graphics;
mod objc;
mod opencl;
mod system;

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::atomic::AtomicPtr;
pub use std::sync::atomic::Ordering::Relaxed;

pub use ocerz::cpu::{CF, Cpu, RAX, RCX, RDX, RSP};
pub use ocerz::m32::{M32_HANDLE_HI, M32_HANDLE_LO, M32_WINDOW, m32_h, m32_rd, m32_wr};
use ocerz::vm::Vm;

pub const STACK: u32 = 0x0080_0000;
pub const DATA: u32 = 0x0090_0000;
pub const CODE: u32 = 0x00a0_0000;
pub const RET_ADDR: u32 = 0x0012_3456;

pub const CARBON: &CStr = c"/System/Library/Frameworks/Carbon.framework/Versions/A/Carbon";
pub const APPSERVICES: &CStr =
    c"/System/Library/Frameworks/ApplicationServices.framework/Versions/A/ApplicationServices";
pub const LIBSYSTEM: &CStr = c"/usr/lib/libSystem.B.dylib";
pub const FOUNDATION: &CStr = c"/System/Library/Frameworks/Foundation.framework/Foundation";
pub const APPKIT: &CStr = c"/System/Library/Frameworks/AppKit.framework/AppKit";

static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());

pub fn vm() -> *mut Vm {
    VM.load(Relaxed)
}

pub fn cpu() -> *mut Cpu {
    unsafe { &raw mut (*vm()).cpu }
}

pub fn reg(r: u32) -> u64 {
    unsafe { (*cpu()).gpr[r as usize] }
}

pub fn set_reg(r: u32, v: u64) {
    unsafe { (*cpu()).gpr[r as usize] = v };
}

pub fn set_esp() {
    set_reg(RSP, u64::from(STACK));
}

pub fn rip() -> u64 {
    unsafe { (*cpu()).rip }
}

pub fn set_rip(v: u64) {
    unsafe { (*cpu()).rip = v };
}

pub fn check(what: &str, ok: bool) {
    common::record(ok, || what.to_string());
}

/// Writes `v` at guest address `g`.
pub fn put<T: Copy>(g: u32, v: T) {
    unsafe { m32_h(g).cast::<T>().write_unaligned(v) };
}

/// Reads a `T` of integers or floats at guest address `g`.
pub fn get<T: Copy>(g: u32) -> T {
    unsafe { m32_h(g).cast::<T>().read_unaligned() }
}

pub fn fill(g: u32, byte: u8, n: usize) {
    unsafe { core::ptr::write_bytes(m32_h(g).cast::<u8>(), byte, n) };
}

pub fn bytes<'a>(g: u32, n: usize) -> &'a [u8] {
    unsafe { core::slice::from_raw_parts(m32_h(g).cast(), n) }
}

pub fn put_bytes(g: u32, b: &[u8]) {
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), m32_h(g).cast(), b.len()) };
}

pub fn put_str(g: u32, s: &str) {
    put_bytes(g, s.as_bytes());
    put(g + s.len() as u32, 0u8);
}

/// The guest C string at `g`.
pub fn str_at<'a>(g: u32) -> &'a [u8] {
    unsafe { CStr::from_ptr(m32_h(g).cast()) }.to_bytes()
}

pub fn host_str<'a>(p: *const c_char) -> &'a [u8] {
    unsafe { CStr::from_ptr(p) }.to_bytes()
}

pub const fn four(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

/// A host function or variable's address as `T`, a pointer-sized type.
pub fn sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    assert_eq!(size_of::<T>(), size_of::<*mut c_void>());
    let p = unsafe { libc::dlsym(handle, name.as_ptr()) };
    (!p.is_null()).then(|| unsafe { core::mem::transmute_copy(&p) })
}

pub fn def<T: Copy>(name: &CStr) -> T {
    sym(libc::RTLD_DEFAULT, name).unwrap_or_else(|| panic!("no {name:?}"))
}

pub fn dlopen(path: &CStr, flags: c_int) -> *mut c_void {
    unsafe { libc::dlopen(path.as_ptr(), flags) }
}

/// A host function the tests cannot do without, checked.
pub fn host_fn<T: Copy>(name: &CStr) -> T {
    let f = sym(libc::RTLD_DEFAULT, name);
    check(name.to_str().unwrap_or_default(), f.is_some());
    f.unwrap_or_else(|| panic!("no {name:?}"))
}

pub type CfStringCreate = unsafe extern "C" fn(*const c_void, *const c_char, u32) -> *mut c_void;
pub type CfStringGet = unsafe extern "C" fn(*const c_void, *mut c_char, isize, u32) -> u8;

/// A host CFString, UTF-8.
pub fn cfstr(s: &CStr) -> *mut c_void {
    let make: CfStringCreate = def(c"CFStringCreateWithCString");
    unsafe { make(core::ptr::null(), s.as_ptr(), 0x0800_0100) }
}

/// The host CFString's text, empty if it is none.
pub fn cftext(s: *const c_void) -> Vec<u8> {
    let get: CfStringGet = def(c"CFStringGetCString");
    let mut buf = [0u8; 256];
    if s.is_null() || unsafe { get(s, buf.as_mut_ptr().cast(), 256, 0x0800_0100) } == 0 {
        return Vec::new();
    }
    CStr::from_bytes_until_nul(&buf)
        .map(|c| c.to_bytes().to_vec())
        .unwrap_or_default()
}

fn push_args(args: &[u32]) {
    m32_wr(STACK, RET_ADDR);
    for (i, &a) in args.iter().enumerate() {
        m32_wr(STACK + 4 + 4 * i as u32, a);
    }
    set_esp();
}

/// A cdecl call of the special for `symbol`: the return address at the stack pointer, the words above it; eax.
pub fn call(symbol: &CStr, args: &[u32]) -> u32 {
    let name = symbol.to_str().unwrap_or_default();
    let special = unsafe { ocerz::m32_libsystem::m32_special(symbol.as_ptr()) };
    check(name, special.is_some());
    let Some(special) = special else { return 0xdead_beef };
    push_args(args);
    set_rip(0);
    unsafe { special(vm(), cpu()) };
    common::record(rip() == u64::from(RET_ADDR) && reg(RSP) == u64::from(STACK + 4), || {
        format!("a special returns to its caller: {name}")
    });
    reg(RAX) as u32
}

/// A raw system call by sysenter: number in eax, arguments above the return address at ecx, back to edx.
pub fn sysenter(eax: u32, args: &[u32]) -> u32 {
    m32_wr(STACK, 0x0bad_f00d);
    for (i, &a) in args.iter().enumerate() {
        m32_wr(STACK + 4 + 4 * i as u32, a);
    }
    unsafe { (*cpu()).cc_op = 0 };
    set_reg(RAX, u64::from(eax));
    set_reg(RCX, u64::from(STACK));
    set_reg(RDX, u64::from(RET_ADDR));
    set_reg(RSP, 0x1234);
    unsafe { ocerz::m32_selfload::m32_raw_syscall(vm(), cpu(), 1) };
    check(
        "sysenter returns to edx with the stack at ecx",
        rip() == u64::from(RET_ADDR) && reg(RSP) == u64::from(STACK),
    );
    reg(RAX) as u32
}

pub fn carry() -> bool {
    unsafe { (*cpu()).rflags & CF != 0 }
}

pub fn export(lib: &CStr, symbol: &CStr) -> u32 {
    unsafe { ocerz::m32_bridge::m32_export(lib.as_ptr(), symbol.as_ptr()) }
}

pub fn trap() {
    unsafe { ocerz::m32_bridge::m32_trap(vm(), cpu()) };
}

/// A cdecl call of an import through its trap, as translated code makes it.
pub fn cross(lib: &CStr, symbol: &CStr, args: &[u32]) -> u32 {
    let name = symbol.to_str().unwrap_or_default();
    let t = export(lib, symbol);
    check(name, t != 0);
    push_args(args);
    set_rip(u64::from(t));
    trap();
    common::record(rip() == u64::from(RET_ADDR) && reg(RSP) == u64::from(STACK + 4), || {
        format!("a crossing returns to its caller: {name}")
    });
    reg(RAX) as u32
}

pub fn realpath(p: &str) -> Option<std::path::PathBuf> {
    std::fs::canonicalize(p).ok()
}

fn setenv_default(name: &CStr, path: &std::path::Path, overwrite: c_int) {
    let v = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap_or_default();
    unsafe { libc::setenv(name.as_ptr(), v.as_ptr(), overwrite) };
}

/// test_posix_spawn's child: a line to a file or stdout.
fn spawned(file: &str, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if file == "-" {
        writeln!(std::io::stdout(), "{text}")
    } else {
        writeln!(std::fs::OpenOptions::new().append(true).open(file)?, "{text}")
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let [_, mode, file, text] = args.as_slice()
        && mode == "spawned"
    {
        std::process::exit(i32::from(spawned(file, text).is_err()));
    }
    let me = std::env::current_exe().and_then(std::fs::canonicalize).ok();
    // the harness runs from the repository's root, as `make check-m32` did
    std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).expect("the repository root");
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    let map = |at: u32, len: u64, prot| ocerz::mem::map_fixed(u64::from(at), len, prot) == ocerz::types::OK;
    if ocerz::mem::mem_init(0, M32_WINDOW) != ocerz::types::OK
        || !map(STACK - 0x1_0000, 0x2_0000, rw)
        || !map(DATA, 0x1_0000, rw)
        || !map(CODE, 0x4000, rw | libc::PROT_EXEC)
        || ocerz::mem::map_fixed(M32_HANDLE_LO, M32_HANDLE_HI - M32_HANDLE_LO, rw) != ocerz::types::OK
    {
        eprintln!("test_m32: cannot set up the window");
        std::process::exit(2);
    }
    if std::env::var_os("OCERZ_GUEST32_ROOT").is_none()
        && let Some(g32) = realpath("runtime/guest32")
    {
        setenv_default(c"OCERZ_GUEST32_ROOT", &g32, 1); // the i386 runtime, as ocerz finds it beside itself
    }
    let mut boxed = common::new_vm();
    boxed.jit_enabled = 0;
    VM.store(Box::into_raw(boxed), Relaxed);
    unsafe {
        ocerz::cpu::cpu_reset(cpu());
        (*cpu()).mode32 = 1;
    }
    ocerz::m32_mem::m32_heap_init();
    if args.get(1).is_some_and(|a| a == "carbon") {
        let Some(db) = realpath("runtime/apis32") else {
            eprintln!("test_m32: no runtime/apis32 here (make apis32, run from the repository)");
            std::process::exit(2);
        };
        setenv_default(c"OCERZ_APIDB32", &db, 0); // unless the caller named one
        if let Some(db64) = realpath("runtime/apis") {
            setenv_default(c"OCERZ_APIDB", &db64, 0); // the host side: frameworks the bridge opens by install name
        }
        carbon::test_carbon();
        carbon::test_db_shapes();
        objc::test_objc_pairs();
        objc::test_objc1_strings();
        system::test_fstreams();
        carbon::test_display_modes();
        carbon::test_data_provider();
        objc::test_encoding_cache();
        system::test_posix_spawn(me.as_deref());
        common::report("test_m32 carbon");
        return;
    }
    test_keymgr();
    test_dyld_func_lookup();
    test_wide_conversions();
    test_nslogv();
    test_raw_syscalls();
    graphics::test_quickdraw();
    graphics::test_fonts();
    system::test_tsearch();
    system::test_positional();
    objc::test_map_table();
    graphics::test_font_tables();
    system::test_s_f();
    graphics::test_cg();
    system::test_removed_calls();
    opencl::test_opencl();
    objc::test_sdl_shims();
    system::test_game_libs();
    system::test_image_order();
    system::test_queues();
    system::test_gl_buffers();
    system::test_unix_calls();
    system::test_signals();
    system::test_iret32();
    system::test_thread_stacks();
    system::test_syscall();
    system::test_fault_handlers();
    common::report("test_m32");
}

fn test_keymgr() {
    let a = [14, DATA]; // KEYMGR_ATEXIT_LIST, as crt3.o asks
    m32_wr(DATA, 0xcccc_cccc);
    check(
        "keymgr: get_and_lock_2 succeeds",
        call(c"__keymgr_get_and_lock_processwide_ptr_2", &a) == 0,
    );
    check("keymgr: a key starts NULL", m32_rd(DATA) == 0);
    let s = [14, 0x4321];
    check(
        "keymgr: set_and_unlock succeeds",
        call(c"__keymgr_set_and_unlock_processwide_ptr", &s) == 0,
    );
    check(
        "keymgr: get_and_lock_2 reads it back",
        call(c"__keymgr_get_and_lock_processwide_ptr_2", &a) == 0 && m32_rd(DATA) == 0x4321,
    );
    let u = [14];
    call(c"__keymgr_unlock_processwide_ptr", &u);
    check(
        "keymgr: the older get_and_lock returns it",
        call(c"__keymgr_get_and_lock_processwide_ptr", &u) == 0x4321,
    );
    call(c"__keymgr_unlock_processwide_ptr", &u);
    let other = [302, DATA];
    check(
        "keymgr: keys are separate",
        call(c"__keymgr_get_and_lock_processwide_ptr_2", &other) == 0 && m32_rd(DATA) == 0,
    );
    call(c"__keymgr_unlock_processwide_ptr", &other);
}

fn test_dyld_func_lookup() {
    put_str(DATA + 0x100, "__dyld_make_delayed_module_initializer_calls");
    let a = [DATA + 0x100, DATA + 0x200];
    check(
        "_dyld_func_lookup answers crt1.o's initializer call",
        call(c"__dyld_func_lookup", &a) == 1,
    );
    let f = u64::from(m32_rd(DATA + 0x200));
    check(
        "... with a trap address",
        (ocerz::dyldapi::DYLDAPI_LO..ocerz::dyldapi::DYLDAPI_HI).contains(&f),
    );
    put_str(DATA + 0x100, "__dyld_image_count");
    check(
        "_dyld_func_lookup answers a dyld API m32 has",
        call(c"__dyld_func_lookup", &a) == 1 && m32_rd(DATA + 0x200) != 0,
    );
    put_str(DATA + 0x100, "__dyld_no_such_function");
    check(
        "_dyld_func_lookup answers 0 for what m32 lacks",
        call(c"__dyld_func_lookup", &a) == 0 && m32_rd(DATA + 0x200) == 0,
    );
}

fn test_wide_conversions() {
    let (wide, cell, out) = (DATA + 0x300, DATA + 0x400, DATA + 0x500);
    put(wide, [u32::from(b'h'), u32::from(b'i'), 0]);
    m32_wr(cell, wide);
    fill(out, b'x', 16);
    check(
        "wcsrtombs converts",
        call(c"_wcsrtombs", &[out, cell, 16, 0]) == 2 && str_at(out) == b"hi",
    );
    check(
        "wcsrtombs sets the guest's pointer to NULL at the end",
        m32_rd(cell) == 0,
    );
    put_str(DATA + 0x600, "xy");
    m32_wr(cell, DATA + 0x600);
    check(
        "mbsrtowcs converts one",
        call(c"_mbsrtowcs", &[out, cell, 1, 0]) == 1 && m32_rd(out) == u32::from(b'x'),
    );
    check("mbsrtowcs advances the guest's pointer", m32_rd(cell) == DATA + 0x601);
    m32_wr(cell, DATA + 0x600);
    check(
        "mbsrtowcs without a destination counts",
        call(c"_mbsrtowcs", &[0, cell, 0, 0]) == 2 && m32_rd(cell) == DATA + 0x600,
    );
}

/// NSLogv(format, va_list): the va_list is the address of the format's first argument on the guest's stack.
fn test_nslogv() {
    if dlopen(FOUNDATION, libc::RTLD_LAZY | libc::RTLD_GLOBAL).is_null() {
        return;
    }
    let fmt = cfstr(c"nslogv %d %s|");
    check("a CFString for the format", !fmt.is_null());
    if fmt.is_null() {
        return;
    }
    put_str(DATA + 0x800, "ok");
    m32_wr(DATA + 0x900, 7);
    m32_wr(DATA + 0x904, DATA + 0x800);
    let mut pipefd = [0; 2];
    let saved = unsafe { libc::dup(2) };
    if unsafe { libc::pipe(pipefd.as_mut_ptr()) } != 0 {
        return;
    }
    unsafe { libc::dup2(pipefd[1], 2) };
    let a = [unsafe { ocerz::m32_handle::m32_handle(fmt) }, DATA + 0x900];
    call(c"_NSLogv", &a);
    let mut buf = [0u8; 512];
    let n = unsafe {
        libc::dup2(saved, 2);
        libc::close(saved);
        libc::close(pipefd[1]);
        let n = libc::read(pipefd[0], buf.as_mut_ptr().cast(), buf.len() - 1);
        libc::close(pipefd[0]);
        n.max(0) as usize
    };
    check(
        "NSLogv logs the format's arguments from the va_list",
        String::from_utf8_lossy(&buf[..n]).contains("nslogv 7 ok|"),
    );
    let release: unsafe extern "C" fn(*const c_void) = def(c"CFRelease");
    unsafe { release(fmt) };
}

fn test_raw_syscalls() {
    let pid = unsafe { libc::getpid() } as u32;
    check("getpid", sysenter(20, &[]) == pid && !carry());
    check(
        "the argument size above the number is ignored",
        sysenter(74 | 12 << 16, &[DATA, 0x1000, libc::PROT_READ as u32]) == 0 && !carry(),
    );
    check(
        "an unknown call fails with ENOSYS and the carry set",
        sysenter(9999, &[]) == libc::ENOSYS as u32 && carry(),
    );
    let mm = [
        0,
        0x4000,
        (libc::PROT_READ | libc::PROT_WRITE) as u32,
        (libc::MAP_ANON | libc::MAP_PRIVATE) as u32,
        0xffff_ffff,
        0,
        0,
    ];
    let g = sysenter(197, &mm);
    check(
        "mmap maps in the window",
        !carry()
            && g != 0
            && ocerz::mem::addr_readable(u64::from(g)) != 0
            && ocerz::mem::addr_readable(u64::from(g) + 0x3fff) != 0,
    );
    put_str(DATA + 0x700, "/usr/lib/dyld");
    let fd = sysenter(5, &[DATA + 0x700, libc::O_RDONLY as u32, 0]) as i32;
    check("opening the dyld gives m32's own", !carry() && fd >= 0);
    let mut h = [0u8; 0x200];
    check(
        "... which reads",
        fd >= 0 && unsafe { libc::pread(fd, h.as_mut_ptr().cast(), h.len(), 0) } == 0x200,
    );
    let word = |at: usize| u32::from_le_bytes(h[at..at + 4].try_into().unwrap_or_default());
    check(
        "... an i386 dylinker",
        word(0) == 0xfeed_face && word(4) == 7 && word(12) == 7,
    );
    let eip = word(28 + 56 + 16 + 4 * 10);
    check(
        "... whose entry is the dyld trap",
        eip == ocerz::m32::m32_trap_addr(ocerz::m32::M32_ID_DYLD),
    );
    if fd >= 0 {
        unsafe { libc::close(fd) };
    }
}
