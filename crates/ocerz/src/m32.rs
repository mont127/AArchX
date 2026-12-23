//! Running an i386 Mach-O program (include/ocerz/m32.h).
//!
//! m32_run reserves the 4 GB window, loads the program, builds the initial stack the way the kernel and dyld leave
//! it, starts a 32-bit cpu and runs it.  An LC_MAIN program starts at main with dyld's frame (argc, argv, envp,
//! apple) and returns into the M32_ID_EXIT trap; an LC_UNIXTHREAD program starts at its own start routine with argc
//! at the stack pointer.

use crate::cpu::{Cpu, RAX, RDX, RSP};
use crate::m32_bridge::M32_LOG_IMPORTS;
use crate::m32_callback::M32_STARTED;
use crate::m32_dyld::{M32_ARGC_VAR, M32_ARGV_VAR, M32_ENVIRON_VAR, M32_PROGNAME_VAR};
use crate::m32_image::{M32_MAX_IMAGES, M32Image};
use crate::m32_sig::M32Sig;
use crate::mem::GUEST_BASE;
use crate::types::OK;
use crate::util::{cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{diag, ocerz_log};
use core::ffi::{CStr, c_char, c_int, c_void};
use core::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::ffi::CString;

/// C `M32_LEAF_I32`.
pub const M32_LEAF_I32: u32 = 0;

/// C `M32_LEAF_I64`.
pub const M32_LEAF_I64: u32 = 1;

/// C `M32_LEAF_ARG0`.
pub const M32_LEAF_ARG0: u32 = 2;

/// C `M32_LEAF_VOID`.
pub const M32_LEAF_VOID: u32 = 3;

/// C `M32_GL_NONE`.
pub const M32_GL_NONE: u32 = 0;

/// C `M32_GL_ARRAY`.
pub const M32_GL_ARRAY: u32 = 1;

/// C `M32_GL_ELEMENT`.
pub const M32_GL_ELEMENT: u32 = 2;

/// C `M32_GL_BIND`.
pub const M32_GL_BIND: u32 = 3;

/// C `M32_GL_BIND_VAO`.
pub const M32_GL_BIND_VAO: u32 = 4;

/// C `M32_EX_UNRESOLVED`.
pub const M32_EX_UNRESOLVED: u32 = 0;

/// C `M32_EX_SPECIAL`.
pub const M32_EX_SPECIAL: u32 = 1;

/// C `M32_EX_FN`.
pub const M32_EX_FN: u32 = 2;

/// C `M32_EX_BAD`.
pub const M32_EX_BAD: u32 = 3;

/// C `M32_EX_DATA`.
pub const M32_EX_DATA: u32 = 4;

/// C `M32_WINDOW`.
pub const M32_WINDOW: u64 = 0x100000000u64;

/// C `M32_CS`.
pub const M32_CS: u64 = 0x0fu64;

/// C `M32_HANDLE_LO`.
pub const M32_HANDLE_LO: u64 = 0xE0000000u64;

/// C `M32_HANDLE_HI`.
pub const M32_HANDLE_HI: u64 = 0xF0000000u64;

/// C `M32_TOP_LO`.
pub const M32_TOP_LO: u64 = 0xF0000000u64;

/// C `M32_WINE_FLOOR`.
pub const M32_WINE_FLOOR: u64 = 0x82000000u64;

// TODO(port): C macro M32_ID_SENTINEL = 0xfff0

// TODO(port): C macro M32_ID_EXIT = 0xfff4

// TODO(port): C macro M32_ID_TLV = 0xfff8

// TODO(port): C macro M32_ID_DYLD = 0xfffc

// TODO(port): C macro M32_ID_SIGRETURN = 0xffec

/// C `M32_ID_FIRST`.
pub const M32_ID_FIRST: u64 = 0x0010u64;

/// C `M32_ID_LIMIT`.
pub const M32_ID_LIMIT: u64 = 0xfff0;

/// C `M32_TSD_KEYS`.
pub const M32_TSD_KEYS: u64 = 768u64;

/// C typedef `M32Special`.
pub type M32Special = Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32>;

/// C `M32SpecialEntry` (m32.h:36).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32SpecialEntry {
    pub name: *const c_char,
    pub fn_: M32Special,
}

// SAFETY: entries live in static tables and point only at static, immutable data.
unsafe impl Sync for M32SpecialEntry {}

const _: () = {
    assert!(core::mem::offset_of!(M32SpecialEntry, name) == 0);
    assert!(core::mem::offset_of!(M32SpecialEntry, fn_) == 8);
    assert!(core::mem::size_of::<M32SpecialEntry>() == 16);
    assert!(core::mem::align_of::<M32SpecialEntry>() == 8);
};

impl Default for M32SpecialEntry {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `M32Leaf` (m32.h:83).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Leaf {
    pub name: *const c_char,
    pub fn_: *mut c_void,
    pub nargs: u8,
    pub ptrs: u8,
    pub ret: u8,
    pub simd: u8,
    pub tramp: u8,
    pub bytes: u8,
    pub host_fp: u8,
    pub gl: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Leaf, name) == 0);
    assert!(core::mem::offset_of!(M32Leaf, fn_) == 8);
    assert!(core::mem::offset_of!(M32Leaf, nargs) == 16);
    assert!(core::mem::offset_of!(M32Leaf, ptrs) == 17);
    assert!(core::mem::offset_of!(M32Leaf, ret) == 18);
    assert!(core::mem::offset_of!(M32Leaf, simd) == 19);
    assert!(core::mem::offset_of!(M32Leaf, tramp) == 20);
    assert!(core::mem::offset_of!(M32Leaf, bytes) == 21);
    assert!(core::mem::offset_of!(M32Leaf, host_fp) == 22);
    assert!(core::mem::offset_of!(M32Leaf, gl) == 23);
    assert!(core::mem::size_of::<M32Leaf>() == 24);
    assert!(core::mem::align_of::<M32Leaf>() == 8);
};

impl Default for M32Leaf {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `M32Export` (m32.h:111).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct M32Export {
    pub lib: *mut c_char,
    pub name: *mut c_char,
    pub special: M32Special,
    pub kind: i32,
    pub reason: *const c_char,
    pub variant: *const c_char,
    pub host_symbol: *mut c_char,
    pub host_fn: *mut c_void,
    pub gnote: *mut c_char,
    pub hnote: *mut c_char,
    pub gsig: *mut M32Sig,
    pub hsig: *mut M32Sig,
    pub data: u32,
    pub gsize: i32,
    pub hsize: i32,
    pub data_kind: *mut c_char,
    pub file_ret: i32,
    pub gl_ptr: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(M32Export, lib) == 0);
    assert!(core::mem::offset_of!(M32Export, name) == 8);
    assert!(core::mem::offset_of!(M32Export, special) == 16);
    assert!(core::mem::offset_of!(M32Export, kind) == 24);
    assert!(core::mem::offset_of!(M32Export, reason) == 32);
    assert!(core::mem::offset_of!(M32Export, variant) == 40);
    assert!(core::mem::offset_of!(M32Export, host_symbol) == 48);
    assert!(core::mem::offset_of!(M32Export, host_fn) == 56);
    assert!(core::mem::offset_of!(M32Export, gnote) == 64);
    assert!(core::mem::offset_of!(M32Export, hnote) == 72);
    assert!(core::mem::offset_of!(M32Export, gsig) == 80);
    assert!(core::mem::offset_of!(M32Export, hsig) == 88);
    assert!(core::mem::offset_of!(M32Export, data) == 96);
    assert!(core::mem::offset_of!(M32Export, gsize) == 100);
    assert!(core::mem::offset_of!(M32Export, hsize) == 104);
    assert!(core::mem::offset_of!(M32Export, data_kind) == 112);
    assert!(core::mem::offset_of!(M32Export, file_ret) == 120);
    assert!(core::mem::offset_of!(M32Export, gl_ptr) == 124);
    assert!(core::mem::size_of::<M32Export>() == 128);
    assert!(core::mem::align_of::<M32Export>() == 8);
};

impl Default for M32Export {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `M32_ID_SENTINEL`: return address of calls into the guest.
pub const M32_ID_SENTINEL: u64 = 0xfff0;
/// C `M32_ID_EXIT`: main()'s return address: exit(eax).
pub const M32_ID_EXIT: u64 = 0xfff4;
/// C `M32_ID_TLV`: the __tlv_bootstrap thunk.
pub const M32_ID_TLV: u64 = 0xfff8;
/// C `M32_ID_DYLD`: the entry of the dyld a self-loading program maps.
pub const M32_ID_DYLD: u64 = 0xfffc;
/// C `M32_ID_SIGRETURN`: a fault handler's return address: its context loaded back.
pub const M32_ID_SIGRETURN: u64 = 0xffec;

/// C `M32_TRAP(id)`: the guest address whose execution traps to `id`.
pub const fn m32_trap_addr(id: u64) -> u32 {
    (crate::dyldapi::DYLDAPI_LO + id) as u32
}

/// Returns `v` from an i386 call.
///
/// # Safety
///
/// As [`m32_ret`].
pub unsafe fn m32_ok(cpu: *mut Cpu, v: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe { m32_ret(cpu, v, 0, 0) };
    crate::interp::STEP_OK as i32
}

/// The bytes of the guest string at `g`, empty for a null pointer.
///
/// # Safety
///
/// `g` 0 or a guest C string that outlives the borrow.
pub unsafe fn m32_str<'a>(g: u32) -> &'a [u8] {
    // SAFETY: per the contract.
    if g == 0 {
        &[]
    } else {
        // SAFETY: a NUL-terminated string, not null.
        unsafe { cstr_bytes(m32_h(g).cast()) }
    }
}

/// A module's table of special exports: `"_name" => handler`.
#[macro_export]
macro_rules! m32_table {
    ($($name:literal => $f:ident),* $(,)?) => {
        &[$($crate::m32::M32SpecialEntry { name: $name.as_ptr(), fn_: Some($f) }),*]
    };
}

/// Handlers of special exports: each answers a trap with the guest's arguments on its stack and returns a step code.
#[macro_export]
macro_rules! m32_handlers {
    ($($(#[$m:meta])* fn $name:ident($vm:ident, $cpu:ident) $body:block)*) => {$(
        $(#[$m])*
        unsafe extern "C" fn $name($vm: *mut $crate::vm::Vm, $cpu: *mut $crate::cpu::Cpu) -> i32 {
            let _ = $vm; // not every handler asks for it
            #[allow(unused_unsafe, clippy::macro_metavars_in_unsafe)] // a body is written as the unsafe code it is
            // SAFETY: the trap's contract: `cpu` is at an i386 call's entry.
            unsafe { $body }
        }
    )*};
}

/// The host address of a 32-bit guest address.
pub fn m32_h(g: u32) -> *mut c_void {
    (GUEST_BASE.load(Relaxed) + u64::from(g)) as *mut c_void
}

/// Reads a guest word.
pub fn m32_rd(g: u32) -> u32 {
    // SAFETY: the guest address contract, as in C.
    unsafe { m32_h(g).cast::<u32>().read_unaligned() }
}

/// Writes a guest word.
pub fn m32_wr(g: u32, v: u32) {
    // SAFETY: the guest address contract, as in C.
    unsafe { m32_h(g).cast::<u32>().write_unaligned(v) }
}

/// Whether a host address lies in the guest window.
pub fn m32_in_window(h: *const c_void) -> bool {
    (h as u64).wrapping_sub(GUEST_BASE.load(Relaxed)) < M32_WINDOW
}

/// The guest address of a host address in the window.
pub fn m32_g(h: *const c_void) -> u32 {
    (h as u64).wrapping_sub(GUEST_BASE.load(Relaxed)) as u32
}

/// Argument `n` of the i386 call `cpu` is in.
///
/// # Safety
///
/// `cpu` at a call's entry.
pub unsafe fn m32_arg(cpu: *const Cpu, n: i32) -> u32 {
    // SAFETY: per the contract.
    let esp = unsafe { (*cpu).gpr[RSP as usize] } as u32;
    m32_rd(esp.wrapping_add((4 + 4 * n) as u32))
}

/// The two argument words from `n` as one value.
///
/// # Safety
///
/// As [`m32_arg`].
pub unsafe fn m32_arg64(cpu: *const Cpu, n: i32) -> u64 {
    // SAFETY: per the contract.
    unsafe { u64::from(m32_arg(cpu, n)) | u64::from(m32_arg(cpu, n + 1)) << 32 }
}

/// Returns from an i386 call with `v` in edx:eax.
///
/// # Safety
///
/// As [`m32_ret`].
pub unsafe fn m32_ret64(cpu: *mut Cpu, v: u64) {
    // SAFETY: per the contract.
    unsafe { m32_ret(cpu, v as u32, (v >> 32) as u32, 0) }
}

/// Port of C `m32_ret` (src/m32.c:19): returns from an i386 call, popping `pop_extra` bytes of arguments.
///
/// # Safety
///
/// `cpu` at a call's entry.
pub unsafe fn m32_ret(cpu: *mut Cpu, eax: u32, edx: u32, pop_extra: i32) {
    // SAFETY: per the contract.
    unsafe {
        let esp = (*cpu).gpr[RSP as usize] as u32;
        (*cpu).rip = m32_rd(esp).into();
        (*cpu).gpr[RSP as usize] = esp.wrapping_add(4).wrapping_add(pop_extra as u32).into();
        (*cpu).gpr[RAX as usize] = eax.into();
        (*cpu).gpr[RDX as usize] = edx.into();
    }
}

/// Port of C `m32_ret_st0` (src/m32.c:29): returns with `v` pushed on the x87 stack.
///
/// # Safety
///
/// As [`m32_ret`].
pub unsafe fn m32_ret_st0(cpu: *mut Cpu, v: f64) {
    // SAFETY: per the contract.
    unsafe {
        m32_ret(cpu, (*cpu).gpr[RAX as usize] as u32, (*cpu).gpr[RDX as usize] as u32, 0);
        (*cpu).ftop = (*cpu).ftop.wrapping_sub(1) & 7;
        (*cpu).fpr[(*cpu).ftop as usize] = v;
        (*cpu).ftw = 0xff;
    }
}

/// Copies a string below `*p` in the guest and returns its address.
fn push_str(p: &mut u32, s: &[u8]) -> u32 {
    let n = s.len() as u32 + 1;
    *p = p.wrapping_sub(n);
    // SAFETY: the stack just mapped holds the strings.
    unsafe {
        let at = m32_h(*p).cast::<u8>();
        core::ptr::copy_nonoverlapping(s.as_ptr(), at, s.len());
        *at.add(s.len()) = 0;
    }
    *p
}

/// The NULL-terminated vector's strings.
///
/// # Safety
///
/// `v` null or a NULL-terminated vector of C strings.
unsafe fn strings<'a>(v: *mut *mut c_char, n: Option<usize>) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    // SAFETY: per the contract.
    unsafe {
        while !v.is_null() && n.map_or(!(*v.add(out.len())).is_null(), |n| out.len() < n) {
            out.push(cstr_bytes(*v.add(out.len())));
        }
    }
    out
}

/// The path with its links resolved, or as given.
fn resolved(path: &[u8]) -> CString {
    let given = CString::new(path).unwrap_or_default();
    let mut real = [0 as c_char; 1024];
    // SAFETY: the buffer is PATH_MAX bytes.
    unsafe {
        if libc::realpath(given.as_ptr(), real.as_mut_ptr()).is_null() {
            given
        } else {
            CStr::from_ptr(real.as_ptr()).to_owned()
        }
    }
}

/* argc, argv[], 0, envp[], 0, apple[], 0 at the returned stack pointer; the strings above them */
///
/// # Safety
///
/// `argv` of `argc` strings, `envp` NULL-terminated.
unsafe fn build_frame(top: u32, path: &[u8], argc: i32, argv: *mut *mut c_char, envp: *mut *mut c_char) -> u32 {
    // SAFETY: per the contract.
    let (args, envs) = unsafe { (strings(argv, Some(argc.max(0) as usize)), strings(envp, None)) };
    let exe = [&b"executable_path="[..], resolved(path).as_bytes()].concat();
    let mut p = top;
    let av: Vec<u32> = args.iter().map(|s| push_str(&mut p, s)).collect();
    let ev: Vec<u32> = envs.iter().map(|s| push_str(&mut p, s)).collect();
    let apple = push_str(&mut p, &exe[..exe.len().min(1099)]);
    p &= !15;
    let words = 1 + av.len() as u32 + 1 + ev.len() as u32 + 1 + 2;
    let sp = p.wrapping_sub(4 * words) & !15;
    let mut w = sp;
    let mut put = |v: u32| {
        m32_wr(w, v);
        w = w.wrapping_add(4);
    };
    put(argc as u32);
    av.iter().for_each(|&a| put(a));
    put(0);
    ev.iter().for_each(|&e| put(e));
    put(0);
    put(apple);
    put(0);
    sp
}

// OCERZ_M32_ACTIVATE=1 (measurement runs): bring the game's app to the front 5 s after launch, as a Finder launch
// would.  Launched from a shell it stays behind the active app, and macOS then runs a background app on the
// efficiency cores (always in Low Power Mode, after a while otherwise), which makes frame rates meaningless.
// m32_activate_soon does the same at once for a game that asks to be in front (SetFrontProcess).
unsafe extern "C" fn activate_now(_unused: *mut c_void) {
    // SAFETY: the runtime's functions, looked up by name.
    unsafe {
        let find = |name: &CStr| libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        let send = find(c"objc_msgSend");
        let cls = find(c"objc_getClass");
        let sel = find(c"sel_registerName");
        if send.is_null() || cls.is_null() || sel.is_null() {
            return;
        }
        let cls: unsafe extern "C" fn(*const c_char) -> *mut c_void = core::mem::transmute(cls);
        let sel: unsafe extern "C" fn(*const c_char) -> *mut c_void = core::mem::transmute(sel);
        let app_class = cls(c"NSApplication".as_ptr());
        if app_class.is_null() {
            return;
        }
        let get: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = core::mem::transmute(send);
        let app = get(app_class, sel(c"sharedApplication".as_ptr()));
        if !app.is_null() {
            let set: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) = core::mem::transmute(send);
            set(app, sel(c"activateIgnoringOtherApps:".as_ptr()), 1);
        }
    }
}

unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, context: *mut c_void, work: unsafe extern "C" fn(*mut c_void));
    fn dispatch_after_f(when: u64, queue: *const u8, context: *mut c_void, work: unsafe extern "C" fn(*mut c_void));
    fn dispatch_time(when: u64, delta: i64) -> u64;
}

/// Port of C `m32_activate_soon` (src/m32.c:101).
pub fn m32_activate_soon() {
    // SAFETY: the main queue and a function that takes no context.
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, core::ptr::null_mut(), activate_now) };
}

/// Set by [`m32_run`]: the process is an i386 Mach-O program, not Wine's WoW64.
pub static M32_ACTIVE: AtomicI32 = AtomicI32::new(0);

/// Port of C `m32_start_program` (src/m32.c:110).  Start the program from the kernel's frame at `sp`: its entry state
/// set on the main cpu, then the initializers of every image, dependencies first.  Returns the exit code when an
/// initializer ended the process, else -1.
///
/// # Safety
///
/// `vm` live, `img` the loaded program, `path` a C string.
pub unsafe fn m32_start_program(vm: *mut Vm, img: *mut M32Image, sp: u32, path: *const c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let cpu = &raw mut (*vm).cpu;
        let img = &*img;
        let path = cstr_bytes(path);
        let argc = m32_rd(sp);
        let argv_g = sp + 4;
        let envp_g = argv_g + 4 * (argc + 1);
        let mut apple_g = envp_g;
        while m32_rd(apple_g) != 0 {
            apple_g += 4;
        }
        apple_g += 4;
        if img.entry_main != 0 {
            // dyld's LC_MAIN contract: main(argc, argv, envp, apple), then exit(result)
            let esp = ((sp - 20) & !15) - 4; // (esp + 4) % 16 == 0 at main's first instruction
            m32_wr(esp, m32_trap_addr(M32_ID_EXIT));
            m32_wr(esp + 4, argc);
            m32_wr(esp + 8, argv_g);
            m32_wr(esp + 12, envp_g);
            m32_wr(esp + 16, apple_g);
            (*cpu).gpr[RSP as usize] = esp.into();
            (*cpu).rip = img.entry_main.into();
        } else {
            (*cpu).gpr[RSP as usize] = sp.into();
            (*cpu).rip = img.entry_thread.into();
        }
        ocerz_log!(
            "m32: {} entry {:#x} esp {:#x}\n",
            String::from_utf8_lossy(path),
            (*cpu).rip as u32,
            (*cpu).gpr[RSP as usize] as u32
        );
        // initializers, dependencies before their dependents (the images are in load order, the main image first)
        let mut init_args = [argc, argv_g, envp_g, apple_g, 0];
        // what _NSGetArgc and friends point at
        let vars = crate::m32_mem::m32_static_alloc(16, 4);
        M32_ARGC_VAR.store(vars, Relaxed);
        M32_ARGV_VAR.store(vars + 4, Relaxed);
        M32_ENVIRON_VAR.store(vars + 8, Relaxed);
        M32_PROGNAME_VAR.store(vars + 12, Relaxed);
        m32_wr(vars, argc);
        m32_wr(vars + 4, argv_g);
        m32_wr(vars + 8, envp_g);
        let base = path.rsplit(|&c| c == b'/').next().unwrap_or(path);
        let base = CString::new(base).unwrap_or_default();
        m32_wr(vars + 12, crate::m32_handle::m32_cstring(base.as_ptr()));
        let mut order = vec![core::ptr::null_mut(); M32_MAX_IMAGES as usize];
        let n = crate::m32_dyld::m32_dep_order(0, order.as_mut_ptr()); // dependencies first
        for &image in &order[..n as usize] {
            if (*vm).exited != 0 {
                break;
            }
            crate::m32_dyld::m32_run_initializers(vm, image, init_args.as_mut_ptr());
        }
        if (*vm).exited != 0 {
            return (*vm).exit_code;
        }
        M32_STARTED.store(1, Relaxed);
    }
    -1
}

/// Port of C `m32_run` (src/m32.c:155): loads and runs an i386 program.
///
/// # Safety
///
/// `vm` live, `path` a C string, `argv` of `argc` strings, `envp` NULL-terminated.
pub unsafe fn m32_run(
    vm: *mut Vm,
    path: *const c_char,
    argc: i32,
    argv: *mut *mut c_char,
    envp: *mut *mut c_char,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        M32_ACTIVE.store(1, Relaxed);
        if getenv(c"OCERZ_M32_ACTIVATE").is_some() {
            const NSEC_PER_SEC: i64 = 1_000_000_000;
            dispatch_after_f(
                dispatch_time(0, 5 * NSEC_PER_SEC),
                &raw const _dispatch_main_q,
                core::ptr::null_mut(),
                activate_now,
            );
        }
        let log_imports = getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(7).any(|w| w == b"imports"));
        M32_LOG_IMPORTS.store(log_imports.into(), Relaxed);
        if crate::mem::mem_init(0, M32_WINDOW) != OK {
            return 70;
        }
        // never handed out: the trap window, the handle cells (readable: a handle's isa word) and the top
        let (lo, hi) = (crate::dyldapi::DYLDAPI_LO, crate::dyldapi::DYLDAPI_HI);
        crate::mem::map_fixed(lo, hi - lo, libc::PROT_NONE);
        crate::mem::map_fixed(
            M32_HANDLE_LO,
            M32_HANDLE_HI - M32_HANDLE_LO,
            libc::PROT_READ | libc::PROT_WRITE,
        );
        crate::mem::map_fixed(M32_TOP_LO, M32_WINDOW - M32_TOP_LO, libc::PROT_NONE);
        let path_bytes = cstr_bytes(path);
        let leaf = path_bytes.rsplit(|&c| c == b'/').next().unwrap_or(path_bytes);
        // Wine's preloader reserves the low 2 GB for Windows programs (from 0x110000, the builtin DLLs at
        // 0x7a000000, its heaps to 0x82000000) before it loads Wine, and a program built for a fixed base needs its
        // range free.  What m32 maps for itself, its heap, stacks and libraries, goes above that (OCERZ_M32_WINE=1
        // or 0 decides for a preloader under another name).
        let wine = match getenv(c"OCERZ_M32_WINE") {
            Some(w) => crate::util::atoi(w) != 0,
            None => leaf.ends_with(b"preloader"),
        };
        if wine {
            crate::mem::mem_set_alloc_floor(M32_WINE_FLOOR);
        }
        crate::m32_dyld::m32_fontconfig_default();
        // CoreFoundation's main bundle is the game's
        crate::dyld::dyld_set_main_path(resolved(path_bytes).as_ptr());
        crate::bridge::bridge_set_process_args(argc, argv);
        crate::m32_bridge::m32_hud_start();
        let img = crate::m32_dyld::m32_load_program(path);
        if img.is_null() {
            return 65;
        }
        // No dylinker and no libraries: the program loads itself (a UPX-packed executable, m32_selfload.rs).  What
        // it unpacks goes where an i386 program is linked, from 0x1000 up, below the packed segments (UPX 3) or over
        // and past them (UPX 5), so the low 256 MB around them are reserved before anything else is put in the
        // window, for the unpacking to map over.
        let selfload = (*img).entry_thread != 0
            && (*img).has_dylinker == 0
            && (*img).ndeps == 0
            && getenv(c"OCERZ_M32_NO_SELFLOAD").is_none();
        if selfload {
            let flo = (*img).lo & !0x3fff;
            let fhi = ((*img).hi + 0x3fff) & !0x3fff;
            let top = 0x1000_0000u32;
            if flo != 0 {
                crate::mem::map_fixed(0, flo.into(), libc::PROT_NONE);
            }
            if fhi < top {
                crate::mem::map_fixed(fhi.into(), (top - fhi).into(), libc::PROT_NONE);
            }
        }
        if crate::m32_mem::m32_heap_init() != 0 {
            return 70;
        }
        if !selfload && crate::m32_dyld::m32_fixup_all(0) != 0 {
            diag!(
                "ocerz: m32: {}: required imports are unresolved\n",
                String::from_utf8_lossy(path_bytes)
            );
            if getenv(c"OCERZ_M32_KEEP_GOING").is_none() {
                return 71;
            }
        }
        if (*img).entry_main == 0 && (*img).entry_thread == 0 {
            diag!(
                "ocerz: m32: {} has no entry point\n",
                String::from_utf8_lossy(path_bytes)
            );
            return 65;
        }
        crate::syscall::ldt_install(M32_CS as u32, 0, 0xfffff, 0xfb, 1, 0, 1);
        const STACK_SIZE: u32 = 8 << 20;
        let stack_lo = crate::mem::ocerz_map_anywhere(STACK_SIZE.into(), libc::PROT_READ | libc::PROT_WRITE) as u32;
        if stack_lo == 0 {
            return 70;
        }
        crate::vm::vm_set_main_stack(stack_lo.into(), u64::from(stack_lo) + u64::from(STACK_SIZE));
        let sp = build_frame(stack_lo.wrapping_add(STACK_SIZE), path_bytes, argc, argv, envp);
        let cpu = &raw mut (*vm).cpu;
        crate::cpu::cpu_reset(cpu);
        // the main thread's specific data (m32_tsd_set)
        (*cpu).gs_base = crate::m32_mem::m32_static_alloc(4 * M32_TSD_KEYS as u32, 16).into();
        (*cpu).mode32 = 1;
        (*cpu).cs_sel = M32_CS as u16;
        (*cpu).seg_sel[crate::decode::SREG_CS as usize] = M32_CS as u16;
        crate::vm::vm_install_handlers(vm);
        if selfload {
            // its own start routine, with argc at the stack pointer as the kernel leaves it; the dyld it maps hands
            // the unpacked program back (m32_dyld_entry)
            crate::m32_selfload::m32_selfload_begin(path);
            (*cpu).gpr[RSP as usize] = sp.into();
            (*cpu).rip = (*img).entry_thread.into();
            ocerz_log!(
                "m32: {} loads itself from {:#x}\n",
                String::from_utf8_lossy(path_bytes),
                (*cpu).rip as u32
            );
            return crate::vm::vm_run(vm);
        }
        let rc = m32_start_program(vm, img, sp, path);
        if rc >= 0 {
            return rc;
        }
        crate::vm::vm_run(vm)
    }
}
