//! The call into host code, checked as far as it can be checked without a VM.
//!
//! Two halves.  The first is the database: every export the bridge claims must also be an export of the virtual library,
//! or the guest can never reach it, and every export the bridge deliberately does not claim must still be an export of the
//! virtual library, or it would take the 71 path (nothing bound) instead of the 72 path (bound, ran, no bridge behind
//! it).  So each name is put through BOTH readers - bridge_lookup and the export trie of the image vdylib_image builds.
//! The unbridged names are the variadic exclusion, the functions whose ellipsis stands for a list no format veneer reads.
//! Eight threads that look up the same export for the first time at once all receive the same pointer, and the
//! OCERZ_BRIDGESTAT report, captured at the end, has to count the crossings and name the export made most.
//!
//! The second half drives bridge_invoke against a hand-built CPU.  The memory map is the identity one native mode runs in,
//! so a function that returns a pointer can be checked for the right VALUE.  The dynamic-loading exports are driven with
//! no image loaded.  The register contract asserted is the one the stub implies: the return address is consumed exactly
//! as a RET would, with the result in rax, poisoned before every call.  The sysbridge handlers are driven the same way:
//! the variadic ones with an optional argument where System V leaves it, the memory ones against arena and host memory,
//! and the jump ones against Apple's jmp_buf layout, a refused jump running in a fork child.
//!
//! `harness = false`: the report is captured from fd 2 and the children fork.

mod common;

use core::ffi::{CStr, c_void};
use ocerz::bridge::*;
use ocerz::cpu::{Cpu, DF, R8, R9, R12, R13, R14, R15, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use ocerz::dyld::dyld_trie_resolve;
use ocerz::interp::STEP_OK;
use ocerz::mem::{g2h, h2g, ld, mem_overlaps, ocerz_addr_prot, ocerz_st};
use ocerz::vdylib::vdylib_image;
use ocerz::vm::Vm;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Barrier};

const LOAD_BASE: u64 = 0x2_1000_0000;
const RET_ADDR: u64 = 0x4433_2200;
const RAX_POISON: u64 = 0xfeed_face_cafe_beef;
const ARENA: u64 = 4 << 30;
const SCRATCH_LEN: u64 = 0x10000;
const LIB: &CStr = c"/usr/lib/libSystem.B.dylib";

const BRIDGED: [&CStr; 140] = [
    c"___bzero",
    c"___error",
    c"___stack_chk_fail",
    c"__tlv_bootstrap",
    c"___memcpy_chk",
    c"___memmove_chk",
    c"___memset_chk",
    c"___strcpy_chk",
    c"___stpcpy_chk",
    c"___strcat_chk",
    c"___strncpy_chk",
    c"___stpncpy_chk",
    c"___strncat_chk",
    c"___strlcpy_chk",
    c"___strlcat_chk",
    c"_memcpy",
    c"_memcmp",
    c"_memmove",
    c"_memset",
    c"_memchr",
    c"_strcmp",
    c"_strncmp",
    c"_strcpy",
    c"_strncpy",
    c"_strlen",
    c"_strnlen",
    c"_strcat",
    c"_strchr",
    c"_strrchr",
    c"_strstr",
    c"_strdup",
    c"_strtod",
    c"_puts",
    c"_putchar",
    c"_malloc",
    c"_calloc",
    c"_realloc",
    c"_free",
    c"_exit",
    c"_abort",
    c"_getenv",
    c"_qsort",
    c"_bsearch",
    c"_abs",
    c"_labs",
    c"_atoi",
    c"_atol",
    c"_atof",
    c"_write",
    c"_read",
    c"_close",
    c"_isatty",
    c"_getpid",
    c"_time",
    c"_clock",
    c"_pthread_create",
    c"_pthread_join",
    c"_pthread_detach",
    c"_pthread_self",
    c"_pthread_mutex_init",
    c"_pthread_mutex_lock",
    c"_pthread_mutex_unlock",
    c"_pthread_mutex_destroy",
    c"_pthread_cond_init",
    c"_pthread_cond_wait",
    c"_pthread_cond_signal",
    c"_pthread_cond_broadcast",
    c"_pthread_cond_destroy",
    c"_dispatch_get_global_queue",
    c"_dispatch_async_f",
    c"_dispatch_sync_f",
    c"_dispatch_apply_f",
    c"_dispatch_semaphore_create",
    c"_dispatch_semaphore_wait",
    c"_dispatch_semaphore_signal",
    c"_dispatch_release",
    c"_signal",
    c"_sigaction",
    c"_raise",
    c"_kill",
    c"_sigprocmask",
    c"_pthread_sigmask",
    c"_sigaltstack",
    c"_pthread_kill",
    c"_sigemptyset",
    c"_sigfillset",
    c"_sigaddset",
    c"_sigdelset",
    c"_sigismember",
    c"_open",
    c"_open$NOCANCEL",
    c"_openat",
    c"_openat$NOCANCEL",
    c"_fcntl",
    c"_fcntl$NOCANCEL",
    c"_ioctl",
    c"_sem_open",
    c"_shm_open",
    c"_semctl",
    c"_ulimit",
    c"_mmap",
    c"_munmap",
    c"_mprotect",
    c"_madvise",
    c"_mach_vm_allocate",
    c"_mach_vm_deallocate",
    c"_mach_vm_protect",
    c"_vm_allocate",
    c"_vm_deallocate",
    c"_vm_protect",
    c"_setjmp",
    c"__setjmp",
    c"_sigsetjmp",
    c"_longjmp",
    c"__longjmp",
    c"_siglongjmp",
    c"_fork",
    c"_vfork",
    c"_execve",
    c"_execv",
    c"_execvp",
    c"_execvP",
    c"_execl",
    c"_execle",
    c"_execlp",
    c"_posix_spawn",
    c"_posix_spawnp",
    c"_posix_spawnattr_init",
    c"_posix_spawn_file_actions_adddup2",
    c"_system",
    c"_popen",
    c"_pclose",
    c"_syslog",
    c"_vsyslog",
    c"_warn",
    c"_warnx",
    c"_swprintf",
    c"_vswprintf",
    c"_asl_log",
    c"_asl_vlog",
];
const CF_BRIDGED: [&CStr; 89] = [
    c"_CFRetain",
    c"_CFRelease",
    c"_CFGetRetainCount",
    c"_CFEqual",
    c"_CFHash",
    c"_CFGetTypeID",
    c"_CFStringGetTypeID",
    c"_CFArrayGetTypeID",
    c"_CFDictionaryGetTypeID",
    c"_CFNumberGetTypeID",
    c"_CFBooleanGetTypeID",
    c"_CFDataGetTypeID",
    c"_CFCopyDescription",
    c"_CFGetAllocator",
    c"_CFStringCreateWithCString",
    c"_CFStringCreateWithBytes",
    c"_CFStringCreateCopy",
    c"_CFStringCreateMutable",
    c"_CFStringCreateMutableCopy",
    c"_CFStringAppendCString",
    c"_CFStringAppend",
    c"_CFStringGetLength",
    c"_CFStringGetCharacterAtIndex",
    c"_CFStringGetCString",
    c"_CFStringGetCStringPtr",
    c"_CFStringGetMaximumSizeForEncoding",
    c"_CFStringCompare",
    c"_CFStringHasPrefix",
    c"_CFStringHasSuffix",
    c"_CFStringGetIntValue",
    c"_CFStringGetDoubleValue",
    c"_CFStringCreateArrayBySeparatingStrings",
    c"_CFStringCreateByCombiningStrings",
    c"___CFStringMakeConstantString",
    c"_CFArrayCreate",
    c"_CFArrayCreateMutable",
    c"_CFArrayCreateCopy",
    c"_CFArrayCreateMutableCopy",
    c"_CFArrayGetCount",
    c"_CFArrayGetValueAtIndex",
    c"_CFArrayAppendValue",
    c"_CFArrayInsertValueAtIndex",
    c"_CFArraySetValueAtIndex",
    c"_CFArrayRemoveValueAtIndex",
    c"_CFArrayRemoveAllValues",
    c"_CFDictionaryCreate",
    c"_CFDictionaryCreateMutable",
    c"_CFDictionaryCreateCopy",
    c"_CFDictionaryCreateMutableCopy",
    c"_CFDictionaryGetCount",
    c"_CFDictionaryGetValue",
    c"_CFDictionaryGetValueIfPresent",
    c"_CFDictionaryContainsKey",
    c"_CFDictionaryAddValue",
    c"_CFDictionarySetValue",
    c"_CFDictionaryRemoveValue",
    c"_CFDictionaryGetKeysAndValues",
    c"_CFDictionaryApplyFunction",
    c"_CFNumberCreate",
    c"_CFNumberGetValue",
    c"_CFNumberGetType",
    c"_CFNumberCompare",
    c"_CFBooleanGetValue",
    c"_CFDataCreate",
    c"_CFDataGetLength",
    c"_CFDataGetBytePtr",
    c"_CFAbsoluteTimeGetCurrent",
    c"_CFRunLoopGetCurrent",
    c"_CFRunLoopGetMain",
    c"_CFRunLoopRun",
    c"_CFRunLoopRunInMode",
    c"_CFRunLoopStop",
    c"_CFRunLoopWakeUp",
    c"_CFRunLoopAddTimer",
    c"_CFRunLoopRemoveTimer",
    c"_CFRunLoopTimerCreate",
    c"_CFRunLoopTimerInvalidate",
    c"_CFRunLoopTimerIsValid",
    c"_CFRunLoopTimerGetNextFireDate",
    c"_CFRunLoopTimerSetNextFireDate",
    c"_CFRunLoopObserverCreate",
    c"_CFRunLoopAddObserver",
    c"_CFRunLoopRemoveObserver",
    c"_CFRunLoopObserverInvalidate",
    c"_CFRunLoopSourceCreate",
    c"_CFRunLoopAddSource",
    c"_CFRunLoopRemoveSource",
    c"_CFRunLoopSourceSignal",
    c"_CFRunLoopSourceInvalidate",
];
const DL_SPECIALS: [&CStr; 34] = [
    c"_dlopen",
    c"_dlopen_audited",
    c"_dlopen_from",
    c"_dlopen_preflight",
    c"_dlsym",
    c"_dladdr",
    c"_dlclose",
    c"_dlerror",
    c"__dyld_image_count",
    c"__dyld_get_image_header",
    c"__dyld_get_image_name",
    c"__dyld_get_image_vmaddr_slide",
    c"__dyld_get_image_slide",
    c"__dyld_register_func_for_add_image",
    c"__dyld_register_func_for_remove_image",
    c"__dyld_get_image_header_containing_address",
    c"_dyld_image_header_containing_address",
    c"_dyld_image_path_containing_address",
    c"__dyld_image_containing_address",
    c"__dyld_get_prog_image_header",
    c"_dyld_get_program_sdk_version",
    c"_dyld_get_program_min_os_version",
    c"_dyld_get_sdk_version",
    c"_dyld_get_min_os_version",
    c"_dyld_get_active_platform",
    c"_dyld_program_sdk_at_least",
    c"_dyld_program_minos_at_least",
    c"_dyld_sdk_at_least",
    c"_dyld_minos_at_least",
    c"__dyld_is_memory_immutable",
    c"_dyld_shared_cache_some_image_overridden",
    c"__dyld_shared_cache_contains_path",
    c"__dyld_get_image_uuid",
    c"dyld_stub_binder",
];
const UNBRIDGED: [&CStr; 1] = [c"_strfmon"];
const NO_DESCRIPTOR: [(&CStr, &CStr); 7] = [
    (LIB, c"__dyld_bind_fully_image_containing_address"),
    (LIB, c"_forkpty"),
    (LIB, c"___stack_chk_guard"),
    (BRIDGE_COREFOUNDATION, c"_kCFAllocatorDefault"),
    (BRIDGE_COREFOUNDATION, c"_kCFTypeArrayCallBacks"),
    (BRIDGE_COREFOUNDATION, c"_strlen"),
    (LIB, c"_CFRetain"),
];

static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());
static SCRATCH: AtomicU64 = AtomicU64::new(0);

fn vm() -> *mut Vm {
    VM.load(Relaxed)
}

fn cpu() -> &'static mut Cpu {
    // SAFETY: the leaked VM; one thread drives it.
    unsafe { &mut (*vm()).cpu }
}

fn scratch() -> u64 {
    SCRATCH.load(Relaxed)
}

fn stack_top() -> u64 {
    scratch() + SCRATCH_LEN / 2
}

fn gpr(r: u32) -> &'static mut u64 {
    &mut cpu().gpr[r as usize]
}

fn lookup(lib: &CStr, sym: &CStr) -> *const BridgeFn {
    // SAFETY: C strings.
    unsafe { bridge_lookup(lib.as_ptr(), sym.as_ptr()) }
}

fn invoke(f: *const BridgeFn) -> i32 {
    // SAFETY: the harness VM and a descriptor from lookup.
    unsafe { bridge_invoke(vm(), cpu(), f) }
}

fn name(s: &CStr) -> &str {
    s.to_str().unwrap()
}

fn put_str(at: u64, s: &[u8]) -> u64 {
    common::put_guest(at, s);
    common::put_guest(at + s.len() as u64, &[0]);
    at
}

fn guest_str(at: u64) -> String {
    if at == 0 {
        return "(null)".into();
    }
    // SAFETY: a C string in guest memory.
    unsafe { CStr::from_ptr(g2h(at).cast()) }.to_string_lossy().into_owned()
}

fn fill(at: u64, byte: u8, len: usize) {
    // SAFETY: guest memory of the scratch or mapping under test.
    unsafe { core::ptr::write_bytes(g2h(at).cast::<u8>(), byte, len) };
}

/// Sets up the crossing as the stub leaves it: the return rsp.
fn arm_call(a0: u64, a1: u64, a2: u64) -> u64 {
    let sp = stack_top() - 8;
    cpu().gpr = [0; 16];
    *gpr(RDI) = a0;
    *gpr(RSI) = a1;
    *gpr(RDX) = a2;
    *gpr(RAX) = RAX_POISON;
    *gpr(RSP) = sp;
    cpu().rip = ocerz::dyldapi::DYLDAPI_LO + ocerz::dyldapi::BRIDGE_OFF;
    ocerz_st(sp, 8, RET_ADDR);
    sp
}

fn check_return(sym: &str, sp: u64) {
    check!(cpu().rip == RET_ADDR, "{sym}: rip is {:#x} after the bridge", cpu().rip);
    check!(
        *gpr(RSP) == sp + 8,
        "{sym}: rsp is {:#x}, want {:#x}",
        *gpr(RSP),
        sp + 8
    );
}

/// (found, address) in the image's export trie.
fn trie(img: *const u8, sym: &CStr) -> (bool, u64) {
    let mut found = 0;
    // SAFETY: an image vdylib_image built, a C string, a writable local.
    let a = unsafe { dyld_trie_resolve(img, LOAD_BASE, sym.as_ptr(), &mut found) };
    (found != 0, a)
}

fn image(lib: &CStr) -> *mut u8 {
    let mut len = 0;
    // SAFETY: a C string and a writable local.
    let img = unsafe { vdylib_image(lib.as_ptr(), &mut len) };
    check!(!img.is_null(), "vdylib_image({}) returned no buffer", name(lib));
    img
}

fn free(p: *mut u8) {
    // SAFETY: vdylib_image's malloc'd buffer.
    unsafe { libc::free(p.cast()) };
}

fn test_table() {
    let img = image(LIB);
    for sym in BRIDGED {
        let f = lookup(LIB, sym);
        check!(!f.is_null(), "{} has no bridge descriptor", name(sym));
        check!(
            f == lookup(LIB, sym),
            "{} resolves to a different descriptor on a second lookup",
            name(sym)
        );
        if !img.is_null() {
            let (found, a) = trie(img, sym);
            check!(found, "{} is bridged but not exported", name(sym));
            check!(!found || a != 0, "{} resolved to address zero", name(sym));
        }
    }
    for sym in UNBRIDGED {
        check!(
            lookup(LIB, sym).is_null(),
            "{} has a bridge descriptor, but bridge.rs excludes it",
            name(sym)
        );
        if !img.is_null() {
            check!(trie(img, sym).0, "{} is neither bridged nor exported", name(sym));
        }
    }
    check!(
        lookup(c"/usr/lib/libNoSuchLibrary.dylib", c"_memcpy").is_null(),
        "a missing library has _memcpy"
    );
    check!(
        lookup(c"", c"_memcpy").is_null(),
        "the empty install name has a bridge for _memcpy"
    );
    check!(
        lookup(LIB, c"_ocerz_no_such_export_xyzzy").is_null(),
        "a missing symbol has a descriptor"
    );
    for (lib, sym) in NO_DESCRIPTOR {
        check!(
            lookup(lib, sym).is_null(),
            "{} in {} has a descriptor",
            name(sym),
            name(lib)
        );
    }
    let cf = image(BRIDGE_COREFOUNDATION);
    for sym in CF_BRIDGED {
        let f = lookup(BRIDGE_COREFOUNDATION, sym);
        check!(!f.is_null(), "CoreFoundation's {} has no bridge descriptor", name(sym));
        check!(
            f == lookup(BRIDGE_COREFOUNDATION, sym),
            "{} moved on a second lookup",
            name(sym)
        );
        if !cf.is_null() {
            check!(
                trie(cf, sym).0,
                "{} is bridged but CoreFoundation does not export it",
                name(sym)
            );
        }
    }
    free(cf);
    free(img);
}

fn test_race() {
    let go = Arc::new(Barrier::new(8));
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let go = go.clone();
            std::thread::spawn(move || {
                go.wait();
                lookup(LIB, c"_strncmp") as usize
            })
        })
        .collect();
    let got: Vec<usize> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let f = lookup(LIB, c"_strncmp") as usize;
    check!(f != 0, "_strncmp has no descriptor");
    check!(
        got.iter().all(|&g| g == f),
        "threads were handed {got:x?} for _strncmp, the main thread {f:x}"
    );
}

/// Runs `f` with fd 2 in a temporary file: what it wrote.
fn captured(f: impl FnOnce()) -> String {
    let path = std::env::temp_dir().join(format!("ocerz-bridge-report-{}", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    // SAFETY: fd 2 is saved, redirected and restored.
    unsafe {
        let saved = libc::dup(2);
        libc::dup2(std::os::fd::AsRawFd::as_raw_fd(&file), 2);
        f();
        libc::dup2(saved, 2);
        libc::close(saved);
    }
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let _ = std::fs::remove_file(path);
    text
}

fn test_report() {
    let text = captured(bridge_report);
    eprint!("{text}");
    let pid = std::process::id();
    let head = format!("ocerz: BRIDGESTAT[{pid}] crossings=");
    let fields = text.split_once(&head).map(|(_, rest)| {
        // "<crossings> over <used> of <declared> bridged export(s)"
        let w: Vec<&str> = rest.split_whitespace().take(5).collect();
        let n = |i: usize| w.get(i).and_then(|v| v.parse::<u64>().ok());
        (n(0), n(2), n(4))
    });
    let Some((Some(crossings), Some(used), Some(declared))) = fields else {
        check!(false, "the report has no crossings line: {text}");
        return;
    };
    check!(
        crossings == 6 && used == 4,
        "the report counts {crossings} crossings over {used} exports, want 6 over 4"
    );
    check!(
        declared >= (BRIDGED.len() + CF_BRIDGED.len()) as u64,
        "only {declared} bridged exports"
    );
    check!(
        text.contains(&format!("ocerz: BRIDGESTAT[{pid}]   # 1 _str")),
        "the busiest export is not _strlen/_strchr"
    );
}

/// Crosses `sym` with three arguments: rax.
fn dl_call(sym: &CStr, a0: u64, a1: u64, a2: u64) -> u64 {
    let f = lookup(LIB, sym);
    check!(!f.is_null(), "{} has no bridge descriptor", name(sym));
    if f.is_null() {
        return RAX_POISON;
    }
    let sp = arm_call(a0, a1, a2);
    let r = invoke(f);
    check!(r == STEP_OK as i32, "{}: invoke returned {r}", name(sym));
    check_return(name(sym), sp);
    *gpr(RAX)
}

fn test_dl_specials() {
    let img = image(LIB);
    for sym in DL_SPECIALS {
        check!(!lookup(LIB, sym).is_null(), "{} has no descriptor", name(sym));
        check!(!img.is_null() && trie(img, sym).0, "{} is not exported", name(sym));
    }
    free(img);
    let buf = scratch() + 256;
    let s = |t: &str| put_str(buf, t.as_bytes());
    let error = || {
        let e = dl_call(c"_dlerror", 0, 0, 0);
        (e, guest_str(e))
    };

    check!(
        dl_call(c"_dlerror", 0, 0, 0) == 0,
        "dlerror answered before any call failed"
    );
    check!(
        dl_call(c"_dlsym", -2i64 as u64, s("ocerz_no_such_symbol"), 0) == 0,
        "dlsym found a missing symbol"
    );
    let (e, t) = error();
    check!(
        e != 0 && t == "dlsym(RTLD_DEFAULT, ocerz_no_such_symbol): symbol not found",
        "after a miss: '{t}'"
    );
    check!(
        dl_call(c"_dlerror", 0, 0, 0) == 0,
        "dlerror answered a second time for one failure"
    );
    check!(
        dl_call(c"_dlopen", 0, 2, 0) == -2i64 as u64,
        "dlopen(NULL) is not RTLD_DEFAULT"
    );
    check!(
        dl_call(c"_dlopen", 0, 0x102, 0) == -5i64 as u64,
        "dlopen(NULL, RTLD_FIRST) is not RTLD_MAIN_ONLY"
    );
    check!(
        dl_call(c"_dlerror", 0, 0, 0) == 0,
        "dlerror answered after dlopen(NULL) succeeded"
    );
    check!(
        dl_call(c"_dlopen", s("/nonexistent/ocerz/libnope.dylib"), 2, 0) == 0,
        "a missing path gave a handle"
    );
    let (e, t) = error();
    check!(
        e != 0 && t.contains("tried: '/nonexistent/ocerz/libnope.dylib' (no such file)"),
        "missing path: '{t}'"
    );
    check!(
        dl_call(c"_dlopen", s("/usr/lib/libmdns.dylib"), 2, 0) == 0,
        "a library with no database gave a handle"
    );
    let (e, t) = error();
    check!(
        e != 0 && t.contains("native library without an API database"),
        "dlopen of libmdns left '{t}'"
    );
    check!(
        dl_call(c"_dlclose", -2i64 as u64, 0, 0) == 0,
        "dlclose(RTLD_DEFAULT) failed"
    );
    check!(
        dl_call(c"_dlclose", 0x1234, 0, 0) as u32 == u32::MAX,
        "dlclose of a bogus handle did not fail"
    );
    let (e, t) = error();
    check!(
        e != 0 && t == "dlclose(0x1234): invalid handle",
        "dlclose of a bogus handle left '{t}'"
    );
    check!(
        dl_call(c"_dlsym", 0x1234, s("strlen"), 0) == 0,
        "dlsym on a bogus handle found something"
    );
    let (e, t) = error();
    check!(
        e != 0 && t == "dlsym(0x1234, strlen): invalid handle",
        "dlsym on a bogus handle left '{t}'"
    );
    check!(
        dl_call(c"__dyld_image_count", 0, 0, 0) as u32 == 0,
        "an empty image list is not empty"
    );
    check!(
        dl_call(c"__dyld_get_image_header", 0, 0, 0) == 0,
        "image 0 has a header with nothing loaded"
    );
    check!(
        dl_call(c"_dyld_shared_cache_some_image_overridden", 0, 0, 0) == 0,
        "an image is overridden"
    );
    let contains = |t: &str| dl_call(c"__dyld_shared_cache_contains_path", s(t), 0, 0);
    check!(
        contains(name(LIB)) == 1,
        "libSystem is not a library the cache contains"
    );
    let cf = "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation";
    check!(contains(cf) == 1, "CoreFoundation through its symlink is not contained");
    check!(contains("/usr/lib/libmdns.dylib") == 0, "libmdns is contained");

    let info = scratch() + 512;
    fill(info, 0, 32);
    let strlen = libc::strlen as *const c_void;
    // SAFETY: a record of pointers, valid zeroed.
    let mut host: libc::Dl_info = unsafe { core::mem::zeroed() };
    // SAFETY: a function address and a writable record.
    check!(
        // SAFETY: a loaded image's path or address, and a live structure.
        unsafe { libc::dladdr(strlen, &mut host) } != 0,
        "the host's dladdr does not know strlen"
    );
    // SAFETY: identity map.
    let g = |p: *const c_void| unsafe { h2g(p) };
    check!(
        dl_call(c"_dladdr", g(strlen), info, 0) == 1,
        "dladdr on the host's strlen answered nothing"
    );
    // SAFETY: dladdr's symbol name.
    let want = unsafe { CStr::from_ptr(host.dli_sname) }.to_string_lossy().into_owned();
    check!(
        ld(info + 8, 8) == g(host.dli_fbase.cast_const())
            && ld(info + 0x18, 8) == g(host.dli_saddr.cast_const())
            && guest_str(ld(info + 0x10, 8)) == want,
        "dladdr answered base {:#x} symbol {}",
        ld(info + 8, 8),
        guest_str(ld(info + 0x10, 8))
    );
    check!(
        dl_call(c"_dladdr", scratch(), info, 0) == 0,
        "dladdr on guest memory answered something"
    );
}

/// Crosses a looked-up descriptor with three arguments: rax.
fn cross(f: *const BridgeFn, sym: &str, a0: u64, a1: u64) -> u64 {
    let sp = arm_call(a0, a1, 0);
    let r = invoke(f);
    check!(r == STEP_OK as i32, "{sym}: invoke returned {r}");
    check_return(sym, sp);
    *gpr(RAX)
}

fn found(sym: &CStr) -> Option<*const BridgeFn> {
    let f = lookup(LIB, sym);
    check!(!f.is_null(), "{} has no bridge descriptor", name(sym));
    (!f.is_null()).then_some(f)
}

fn test_invoke_int() {
    let Some(f) = found(c"_strlen") else { return };
    let got = cross(f, "_strlen", put_str(scratch(), b"ocerz-bridge"), 0);
    check!(got == 12, "_strlen(\"ocerz-bridge\") put {got:#x} in rax, want 12");
    let got = cross(f, "_strlen", put_str(scratch() + 64, b""), 0);
    check!(got == 0, "_strlen(\"\") put {got:#x} in rax, want 0");
}

fn test_invoke_ptr() {
    let gs = put_str(scratch() + 128, b"ocerz-bridge");
    let Some(f) = found(c"_strchr") else { return };
    let got = cross(f, "_strchr", gs, u64::from(b'-'));
    check!(
        got == gs + 5,
        "_strchr(.., '-') put {got:#x} in rax, want {:#x}",
        gs + 5
    );
    let got = cross(f, "_strchr", gs, u64::from(b'q'));
    check!(got == 0, "_strchr(.., 'q') put {got:#x} in rax, want 0");
}

fn test_invoke_heap() {
    let (Some(malloc), Some(free)) = (found(c"_malloc"), found(c"_free")) else {
        return;
    };
    let block = cross(malloc, "_malloc", 64, 0);
    check!(block != 0 && block != RAX_POISON, "_malloc(64) put {block:#x} in rax");
    if block == 0 || block == RAX_POISON {
        return;
    }
    fill(block, 0x5a, 64);
    // SAFETY: the 64 bytes malloc handed out.
    let back = unsafe { core::slice::from_raw_parts(g2h(block).cast::<u8>(), 64) };
    check!(
        back.iter().all(|&b| b == 0x5a),
        "the bytes written at {block:#x} did not read back"
    );
    cross(free, "_free", block, 0);
}

/// Crosses `sym` with up to six arguments: rax as signed.
fn sys_call(sym: &CStr, a: &[u64]) -> i64 {
    let Some(f) = found(sym) else { return i64::MIN };
    let mut v = [0u64; 6];
    v[..a.len()].copy_from_slice(a);
    let sp = arm_call(v[0], v[1], v[2]);
    *gpr(RCX) = v[3];
    *gpr(R8) = v[4];
    *gpr(R9) = v[5];
    let r = invoke(f);
    check!(r == STEP_OK as i32, "{}: invoke returned {r}", name(sym));
    check_return(name(sym), sp);
    *gpr(RAX) as i64
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn clear_errno() {
    // SAFETY: this thread's errno.
    unsafe { *libc::__error() = 0 };
}

fn fstat(fd: i64) -> Option<libc::stat> {
    // SAFETY: a stat record, valid zeroed.
    unsafe {
        let mut st: libc::stat = core::mem::zeroed();
        (libc::fstat(fd as i32, &mut st) == 0).then_some(st)
    }
}

fn mode(fd: i64) -> u32 {
    fstat(fd).map_or(0, |s| u32::from(s.st_mode) & 0o777)
}

fn close(fd: i64) {
    if fd as i32 >= 0 {
        // SAFETY: an open descriptor of this test's.
        unsafe { libc::close(fd as i32) };
    }
}

/// (fds[0], fds[1]) of a new pipe.
fn pipe() -> [i32; 2] {
    let mut p = [0; 2];
    // SAFETY: two writable ints.
    check!(unsafe { libc::pipe(p.as_mut_ptr()) } == 0, "pipe failed");
    p
}

fn test_sys_files() {
    let dir = std::env::temp_dir();
    let pid = std::process::id();
    let path = dir.join(format!("ocerz-test-bridge-{pid}"));
    let other = dir.join(format!("ocerz-test-bridge-{pid}.at"));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&other);
    // SAFETY: the umask of this process.
    let old_mask = unsafe { libc::umask(0o022) };
    let cpath = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    let gpath = put_str(scratch() + 0x400, cpath.to_bytes());
    let gother = put_str(scratch() + 0x600, other.to_str().unwrap().as_bytes());
    let creat_excl = (libc::O_CREAT | libc::O_EXCL | libc::O_RDWR) as u64;

    let fd = sys_call(c"_open", &[gpath, creat_excl, 0xdead_beef_0000_0000 | 0o640]);
    check!(fd as i32 >= 0, "_open with O_CREAT returned {fd}");
    check!(
        mode(fd) == 0o640,
        "_open created the file with mode {:o}, want 640 from the low half of rdx",
        mode(fd)
    );
    let rd = sys_call(c"_open$NOCANCEL", &[gpath, libc::O_RDONLY as u64, u64::MAX]);
    check!(rd as i32 >= 0, "_open$NOCANCEL without O_CREAT returned {rd}");
    close(rd);
    clear_errno();
    let miss = sys_call(c"_open", &[put_str(scratch() + 0x800, b"/ocerz/no/such/file"), 0]);
    check!(
        miss == -1 && errno() == libc::ENOENT,
        "_open of a missing file gave {miss} errno {}",
        errno()
    );
    let cw = (libc::O_CREAT | libc::O_WRONLY) as u64;
    let at = sys_call(c"_openat", &[libc::AT_FDCWD as u64, gother, cw, 0o600]);
    check!(
        at as i32 >= 0 && mode(at) == 0o600,
        "_openat with O_CREAT gave fd {at} mode {:o}",
        mode(at)
    );
    close(at);

    let ufd = fd as u64;
    let fl = sys_call(c"_fcntl", &[ufd, libc::F_GETFL as u64]);
    check!(
        fl as i32 & libc::O_ACCMODE == libc::O_RDWR,
        "_fcntl F_GETFL gave {fl:#x}"
    );
    let dirty = 0x7777_7777_0000_0000 | (fl | i64::from(libc::O_NONBLOCK)) as u64;
    check!(
        sys_call(c"_fcntl", &[ufd, libc::F_SETFL as u64, dirty]) == 0,
        "F_SETFL with a dirty upper half failed"
    );
    // SAFETY (the fcntl calls): an open descriptor.
    // SAFETY: live descriptors, buffers and variables.
    let host_fcntl = |cmd| unsafe { libc::fcntl(fd as i32, cmd) };
    check!(
        host_fcntl(libc::F_GETFL) & libc::O_NONBLOCK != 0,
        "F_SETFL did not set O_NONBLOCK"
    );
    let cloexec = 0xabcd_ef00_0000_0000 | libc::FD_CLOEXEC as u64;
    check!(
        sys_call(c"_fcntl$NOCANCEL", &[ufd, libc::F_SETFD as u64, cloexec]) == 0
            && host_fcntl(libc::F_GETFD) & libc::FD_CLOEXEC != 0,
        "_fcntl$NOCANCEL F_SETFD did not set FD_CLOEXEC"
    );
    let gbuf = scratch() + 0x1000;
    fill(gbuf, 0, libc::PATH_MAX as usize);
    let real = std::fs::canonicalize(&path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    check!(
        sys_call(c"_fcntl", &[ufd, libc::F_GETPATH as u64, gbuf]) == 0 && guest_str(gbuf) == real,
        "F_GETPATH wrote '{}', want '{real}'",
        guest_str(gbuf)
    );
    let lk = libc::flock {
        l_start: 0,
        l_len: 16,
        l_pid: 0,
        l_type: libc::F_WRLCK,
        l_whence: libc::SEEK_SET as i16,
    };
    let glk = scratch() + 0x2000;
    // SAFETY: room for a flock in the scratch.
    unsafe { g2h(glk).cast::<libc::flock>().write_unaligned(lk) };
    check!(
        sys_call(c"_fcntl", &[ufd, libc::F_SETLK as u64, glk]) == 0,
        "_fcntl F_SETLK failed"
    );
    let got = sys_call(c"_fcntl", &[ufd, libc::F_GETLK as u64, glk]);
    // SAFETY: the flock just crossed.
    let l_type = unsafe { g2h(glk).cast::<libc::flock>().read_unaligned().l_type };
    check!(
        got == 0 && l_type == libc::F_UNLCK,
        "F_GETLK on the owner's own lock did not answer F_UNLCK"
    );
    close(fd);

    let p = pipe();
    // SAFETY: the pipe's write end.
    check!(
        // SAFETY: live descriptors, buffers and variables.
        unsafe { libc::write(p[1], c"hello".as_ptr().cast(), 5) } == 5,
        "pipe write failed"
    );
    let gint = scratch() + 0x2100;
    ocerz_st(gint, 4, 0);
    check!(
        sys_call(c"_ioctl", &[p[0] as u64, libc::FIONREAD, gint]) == 0 && ld(gint, 4) == 5,
        "_ioctl FIONREAD gave {}, want 5",
        ld(gint, 4)
    );
    // SAFETY: the pipe's write end.
    let flags = || unsafe { libc::fcntl(p[1], libc::F_GETFD) };
    check!(
        sys_call(c"_ioctl", &[p[1] as u64, libc::FIOCLEX, 0x1234]) == 0 && flags() & libc::FD_CLOEXEC != 0,
        "_ioctl FIOCLEX did not set FD_CLOEXEC"
    );
    close(p[0].into());
    close(p[1].into());

    let sem_name = std::ffi::CString::new(format!("/ocz-tb-{pid}")).unwrap();
    // SAFETY: a C string.
    unsafe { libc::sem_unlink(sem_name.as_ptr()) };
    let gname = put_str(scratch() + 0x2200, sem_name.to_bytes());
    let sem = sys_call(c"_sem_open", &[gname, (libc::O_CREAT | libc::O_EXCL) as u64, 0o600, 2]);
    check!(sem != -1 && sem != 0, "_sem_open with O_CREAT returned {sem}");
    if sem != -1 && sem != 0 {
        let h = sem as usize as *mut libc::sem_t;
        // SAFETY: the semaphore just opened.
        unsafe {
            let tries = [libc::sem_trywait(h), libc::sem_trywait(h), libc::sem_trywait(h)];
            check!(
                tries == [0, 0, -1],
                "the semaphore did not start at 2 from rcx: {tries:?}"
            );
            libc::sem_close(h);
        }
    }
    // SAFETY: a C string.
    unsafe { libc::sem_unlink(sem_name.as_ptr()) };
    clear_errno();
    check!(
        sys_call(c"_sem_open", &[gname]) == -1 && errno() == libc::ENOENT,
        "_sem_open of an unlinked name"
    );

    let shm_name = std::ffi::CString::new(format!("/ocz-tb-shm-{pid}")).unwrap();
    // SAFETY: a C string.
    unsafe { libc::shm_unlink(shm_name.as_ptr()) };
    let gname = put_str(scratch() + 0x2200, shm_name.to_bytes());
    let shm = sys_call(c"_shm_open", &[gname, (libc::O_CREAT | libc::O_RDWR) as u64, 0o600]);
    check!(
        shm as i32 >= 0 && mode(shm) == 0o600,
        "_shm_open with O_CREAT gave {shm} mode {:o}",
        mode(shm)
    );
    close(shm);
    // SAFETY: a C string.
    unsafe { libc::shm_unlink(shm_name.as_ptr()) };

    // SAFETY: a writable rlimit.
    let rl = unsafe {
        let mut rl: libc::rlimit = core::mem::zeroed();
        check!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut rl) == 0, "getrlimit failed");
        rl
    };
    let ul = sys_call(c"_ulimit", &[1 /* UL_GETFSIZE */]);
    check!(
        rl.rlim_cur == libc::RLIM_INFINITY || ul == (rl.rlim_cur / 512) as i64,
        "_ulimit gave {ul}"
    );

    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(other);
    // SAFETY: as above.
    unsafe { libc::umask(old_mask) };
}

unsafe extern "C" {
    static mach_task_self_: u32;
    fn mach_vm_region(
        task: u32,
        address: *mut u64,
        size: *mut u64,
        flavor: i32,
        info: *mut i32,
        count: *mut u32,
        object: *mut u32,
    ) -> i32;
    fn mach_vm_allocate(task: u32, address: *mut u64, size: u64, flags: i32) -> i32;
}

const VM_FLAGS_ANYWHERE: u64 = 1;
const VM_PROT_READ: u64 = 1;

/// (protection, region base), `None` when the host has nothing at or above `addr`.
fn host_prot(addr: u64) -> Option<(u32, u64)> {
    let (mut a, mut size, mut count, mut obj) = (addr, 0, 9, 0); // VM_REGION_BASIC_INFO_COUNT_64
    let mut info = [0i32; 9];
    // SAFETY: an info buffer of that count.
    let kr = unsafe {
        mach_vm_region(
            mach_task_self_,
            &mut a,
            &mut size,
            9,
            info.as_mut_ptr(),
            &mut count,
            &mut obj,
        )
    };
    (kr == 0).then(|| (info[0] as u32, a))
}

fn mach_task() -> u64 {
    // SAFETY: set before main.
    u64::from(unsafe { mach_task_self_ })
}

fn test_sys_memory() {
    let len = 0x8000u64;
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    let anon = (libc::MAP_ANON | libc::MAP_PRIVATE) as u64;
    let m = sys_call(c"_mmap", &[0, len, rw as u64, anon, 0xffff_ffff, 0]);
    check!(
        m != -1 && mem_overlaps(m as u64, len) != 0 && m & 0xfff == 0,
        "_mmap handed out {m:#x}"
    );
    if m == -1 {
        return;
    }
    let m = m as u64;
    fill(m, 0x6b, len as usize);
    check!(
        ocerz_addr_prot(m) == rw,
        "the page table says {} for fresh mmap memory",
        ocerz_addr_prot(m)
    );
    check!(
        sys_call(c"_mprotect", &[m, 0x1000, libc::PROT_READ as u64]) == 0
            && ocerz_addr_prot(m) == libc::PROT_READ
            && ocerz_addr_prot(m + 0x1000) == rw,
        "_mprotect of one 4 KB guest page did not change exactly that page"
    );
    check!(
        sys_call(c"_madvise", &[m, len, libc::MADV_WILLNEED as u64]) == 0,
        "_madvise failed"
    );
    check!(
        sys_call(c"_munmap", &[m, len]) == 0 && ocerz_addr_prot(m) == -1,
        "_munmap left pages in the table"
    );

    let mut host = core::ptr::null_mut();
    // SAFETY: a writable pointer.
    check!(
        // SAFETY: live descriptors, buffers and variables.
        unsafe { libc::posix_memalign(&mut host, 0x4000, 0x4000) } == 0,
        "posix_memalign failed"
    );
    if !host.is_null() {
        let h = host as u64;
        check!(
            mem_overlaps(h, 0x4000) == 0,
            "a host heap page is inside the guest arena"
        );
        let read = sys_call(c"_mprotect", &[h, 0x4000, libc::PROT_READ as u64]);
        let prot = host_prot(h);
        check!(
            read == 0 && prot.is_some_and(|(p, base)| p == libc::PROT_READ as u32 && base <= h),
            "_mprotect of a host heap page did not reach the host kernel: {prot:?}"
        );
        check!(
            sys_call(c"_mprotect", &[h, 0x4000, rw as u64]) == 0,
            "_mprotect could not restore write access"
        );
        // SAFETY: the page is writable again, then freed.
        unsafe {
            host.cast::<u8>().write_volatile(1);
            libc::free(host);
        }
    }

    let gaddr = scratch() + 0x2300;
    ocerz_st(gaddr, 8, 0);
    let r = sys_call(c"_mach_vm_allocate", &[mach_task(), gaddr, 0x3000, VM_FLAGS_ANYWHERE]);
    check!(
        r == 0 && mem_overlaps(ld(gaddr, 8), 0x3000) != 0,
        "_mach_vm_allocate did not hand out arena memory"
    );
    let va = ld(gaddr, 8);
    if va != 0 {
        check!(ld(va, 8) == 0, "_mach_vm_allocate memory is not zeroed");
        check!(
            sys_call(c"_vm_protect", &[mach_task(), va, 0x1000, 0, VM_PROT_READ]) == 0
                && ocerz_addr_prot(va) == libc::PROT_READ,
            "_vm_protect did not change the guest page"
        );
        check!(
            sys_call(c"_vm_deallocate", &[mach_task(), va, 0x3000]) == 0 && ocerz_addr_prot(va) == -1,
            "_vm_deallocate left the pages in the table"
        );
    }
    let mut hv = 0;
    // SAFETY: a writable address.
    let kr = unsafe { mach_vm_allocate(mach_task_self_, &mut hv, 0x4000, VM_FLAGS_ANYWHERE as i32) };
    check!(kr == 0, "the host would not allocate");
    if hv != 0 {
        check!(
            mem_overlaps(hv, 0x4000) == 0,
            "host Mach memory is inside the guest arena"
        );
        let r = sys_call(c"_mach_vm_protect", &[mach_task(), hv, 0x4000, 0, VM_PROT_READ]);
        check!(
            r == 0 && host_prot(hv).is_some_and(|(p, _)| p == VM_PROT_READ as u32),
            "_mach_vm_protect of host memory did not reach the host kernel"
        );
        let r = sys_call(c"_mach_vm_deallocate", &[mach_task(), hv, 0x4000]);
        check!(
            r == 0 && host_prot(hv).is_none_or(|(_, base)| base > hv),
            "_mach_vm_deallocate of host memory left it mapped"
        );
    }
}

const JB_BYTES: usize = 152;

/// Arms (env, value) and crosses `f`: true when it stepped.
fn jump(f: *const BridgeFn, env: u64, value: u64) -> bool {
    arm_call(env, value, 0);
    invoke(f) == STEP_OK as i32
}

fn test_sys_jmp() {
    let env = scratch() + 0x3000;
    fill(env, 0xee, JB_BYTES);
    let fs = [
        c"_setjmp",
        c"_longjmp",
        c"__setjmp",
        c"__longjmp",
        c"_sigsetjmp",
        c"_siglongjmp",
    ]
    .map(|s| lookup(LIB, s));
    check!(
        fs.iter().all(|f| !f.is_null()),
        "a setjmp or longjmp export has no descriptor"
    );
    if fs.iter().any(|f| f.is_null()) {
        return;
    }
    let [sj, lj, usj, ulj, ssj, slj] = fs;
    let saved = [
        (RBX, 0x1111),
        (RBP, 0x2222),
        (R12, 0x3333),
        (R13, 0x4444),
        (R14, 0x5555),
        (R15, 0x6666),
    ];

    let sp = arm_call(env, 0, 0);
    for (r, v) in saved {
        *gpr(r) = v;
    }
    cpu().mxcsr = 0x3fa0;
    cpu().fcw = 0x027f;
    cpu().sig_mask = 0x5;
    check!(invoke(sj) == STEP_OK as i32, "_setjmp did not step");
    check_return("_setjmp", sp);
    check!(*gpr(RAX) == 0, "_setjmp returned {:#x}, want 0", *gpr(RAX));
    let words: Vec<u64> = (0..8).map(|i| ld(env + 8 * i, 8)).collect();
    check!(
        words == [0x1111, 0x2222, sp + 8, 0x3333, 0x4444, 0x5555, 0x6666, RET_ADDR],
        "_setjmp did not lay rbx, rbp, rsp, r12-r15 and rip out at 0..56: {words:x?}"
    );
    check!(
        ld(env + 64, 8) == 0xeeee_eeee_eeee_eeee,
        "_setjmp wrote the unused rflags word"
    );
    check!(
        ld(env + 72, 4) == 0x3fa0 && ld(env + 76, 2) == 0x027f,
        "_setjmp did not save MXCSR and FCW"
    );
    check!(
        ld(env + 80, 4) == 0x5 && ld(env + 88, 4) == 0x4,
        "_setjmp saved mask {:#x} and alternate-stack flags {:#x}, want 5 and SS_DISABLE",
        ld(env + 80, 4),
        ld(env + 88, 4)
    );
    check!(
        ld(env + 84, 4) == 0xeeee_eeee,
        "_setjmp wrote sigsetjmp's savemask word"
    );

    arm_call(env, 0xffff_ffff_0000_0000, 0);
    cpu().mxcsr = 0x1f80;
    cpu().fcw = 0x037f;
    cpu().sig_mask = 0;
    cpu().rflags |= DF;
    check!(invoke(lj) == STEP_OK as i32, "_longjmp did not step");
    check!(
        cpu().rip == RET_ADDR && *gpr(RSP) == sp + 8,
        "_longjmp went to rip {:#x} rsp {:#x}",
        cpu().rip,
        *gpr(RSP)
    );
    check!(
        *gpr(RAX) == 1,
        "_longjmp with a zero low half returned {:#x}, want 1",
        *gpr(RAX)
    );
    check!(
        *gpr(RBX) == 0x1111 && *gpr(RBP) == 0x2222 && *gpr(R12) == 0x3333 && *gpr(R15) == 0x6666,
        "_longjmp did not restore the callee-saved registers"
    );
    let c = cpu();
    check!(
        c.mxcsr == 0x3fa0 && c.fcw == 0x027f && c.rflags & DF == 0,
        "_longjmp did not restore MXCSR, FCW, DF"
    );
    check!(
        c.sig_mask == 0x5,
        "_longjmp did not restore the signal mask setjmp saved"
    );
    ocerz::cpu::apply_mxcsr_round(0x1f80);
    c.mxcsr = 0x1f80;

    fill(env, 0xee, JB_BYTES);
    arm_call(env, 0, 0);
    cpu().sig_mask = 0x3;
    check!(invoke(usj) == STEP_OK as i32, "__setjmp did not step");
    check!(ld(env + 80, 4) == 0xeeee_eeee, "__setjmp saved a signal mask");
    arm_call(env, 7, 0);
    cpu().sig_mask = 0x9;
    check!(invoke(ulj) == STEP_OK as i32, "__longjmp did not step");
    check!(
        *gpr(RAX) == 7 && cpu().sig_mask == 0x9 && cpu().rip == RET_ADDR,
        "__longjmp returned {:#x} with mask {:#x}",
        *gpr(RAX),
        cpu().sig_mask
    );

    fill(env, 0xee, JB_BYTES);
    arm_call(env, 1, 0);
    cpu().sig_mask = 0x10;
    check!(invoke(ssj) == STEP_OK as i32, "_sigsetjmp did not step");
    check!(
        ld(env + 84, 4) == 1 && ld(env + 80, 4) == 0x10,
        "_sigsetjmp(env, 1) did not record the mask"
    );
    arm_call(env, 3, 0);
    cpu().sig_mask = 0;
    check!(
        invoke(slj) == STEP_OK as i32 && cpu().sig_mask == 0x10 && *gpr(RAX) == 3,
        "_siglongjmp did not restore"
    );
    arm_call(env, 0, 0);
    cpu().sig_mask = 0x10;
    check!(
        invoke(ssj) == STEP_OK as i32 && ld(env + 84, 4) == 0,
        "_sigsetjmp(env, 0) did not record zero"
    );
    arm_call(env, 3, 0);
    cpu().sig_mask = 0x20;
    check!(
        invoke(slj) == STEP_OK as i32 && cpu().sig_mask == 0x20,
        "_siglongjmp changed an unsaved mask"
    );
    cpu().sig_mask = 0;
}

fn test_sys_jmp_refused() {
    let env = scratch() + 0x3200;
    let (sj, lj) = (lookup(LIB, c"__setjmp"), lookup(LIB, c"__longjmp"));
    if sj.is_null() || lj.is_null() {
        return;
    }
    check!(jump(sj, env, 0), "__setjmp did not step");

    // SAFETY: two frame records, kept until leave and lower.
    let (mut outer, mut saved): (BridgeFrame, BridgeFrame) = unsafe { (core::mem::zeroed(), core::mem::zeroed()) };
    // SAFETY: as above, static strings.
    unsafe {
        bridge_raise(
            &mut outer,
            LIB.as_ptr(),
            c"_qsort".as_ptr(),
            c"v(pLLc{i(pp)})".as_ptr(),
            core::ptr::null(),
        );
        bridge_guest_enter(&mut saved);
    }
    let inner = scratch() + 0x3400;
    check!(jump(sj, inner, 0), "__setjmp inside a callback did not step");
    check!(
        jump(lj, inner, 5) && *gpr(RAX) == 5,
        "a __longjmp inside a callback to its own setjmp was not performed"
    );

    let p = pipe();
    let mut msg = [0u8; 512];
    let mut status = 0;
    // SAFETY: the child jumps with its stderr in the pipe and exits.
    let (child, waited, n) = unsafe {
        libc::fflush(core::ptr::null_mut());
        let child = libc::fork();
        if child == 0 {
            libc::dup2(p[1], 2);
            jump(lj, env, 1);
            libc::_exit(0);
        }
        libc::close(p[1]);
        let n = libc::read(p[0], msg.as_mut_ptr().cast::<c_void>(), msg.len() - 1);
        libc::close(p[0]);
        (child, libc::waitpid(child, &mut status, 0), n.max(0) as usize)
    };
    check!(
        child > 0 && waited == child,
        "the refusal child could not be waited for"
    );
    check!(
        libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == ocerz::vdylib::BRIDGE_UNIMPL_EXIT as i32,
        "a __longjmp out of a callback ended with status {status:#x}"
    );
    let msg = String::from_utf8_lossy(&msg[..n]);
    check!(
        msg.contains("__longjmp") && msg.contains("native frames of _qsort"),
        "the refusal reads '{msg}'"
    );

    // SAFETY: the frames entered above.
    unsafe {
        bridge_guest_leave(&saved);
        bridge_lower(&outer);
    }
    check!(
        jump(lj, env, 9) && *gpr(RAX) == 9,
        "after the callback, a __longjmp outside it was not performed"
    );
}

fn main() {
    common::require_no_arm_exec();
    // the databases sit beside the repository root, two levels up from this package
    if std::env::var_os("OCERZ_APIDB").is_none() {
        let apis = concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/apis");
        // SAFETY: before any thread.
        unsafe { std::env::set_var("OCERZ_APIDB", apis) };
    }
    assert_eq!(
        ocerz::mem::mem_init_identity(ARENA),
        ocerz::types::OK,
        "identity mem init"
    );
    VM.store(Box::into_raw(common::new_vm()), Relaxed);
    let at = ocerz::mem::ocerz_map_anywhere(SCRATCH_LEN, libc::PROT_READ | libc::PROT_WRITE);
    assert_ne!(at, 0, "scratch alloc failed");
    SCRATCH.store(at, Relaxed);

    test_table();
    test_invoke_int();
    test_invoke_ptr();
    test_invoke_heap();
    test_race();
    test_report();
    test_dl_specials();
    test_sys_files();
    test_sys_memory();
    test_sys_jmp();
    test_sys_jmp_refused();
    common::report("bridge");
}
