//! Builds the initial process stack the way XNU's exec path lays it out: the
//! strings at the top, then the apple[] array, envp, argv and argc below them,
//! with the whole thing 16-byte aligned at entry.  Guest crt0 code and dyld both
//! read this layout positionally, so the order and the alignment are the
//! contract, not an implementation detail.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use core::ffi::CStr;

use crate::cpu::{RBP, RSP};
use crate::loader::Image;
use crate::mem::{ocerz_g2h, ocerz_map_anywhere, ocerz_st};
use crate::types::{ENOMEM, OK};
use crate::vm::Vm;

/// C `OCERZ_GUEST_STACK_SIZE` (src/stack.c:15).
const GUEST_STACK_SIZE: u64 = 8u64 << 20u64;

/// C `OCERZ_STACK_TOP_PAD` (src/stack.c:16).
const STACK_TOP_PAD: u64 = 16u64;

/// Port of C `align_down16` (src/stack.c:18).
fn align_down16(v: u64) -> u64 {
    v & !0xf
}

/// Port of C `push_string` (src/stack.c:23): copies `s` with its NUL below `*top` and returns its guest address.
fn push_string(top: &mut u64, s: &CStr) -> u64 {
    let bytes = s.to_bytes_with_nul();
    let at = *top - bytes.len() as u64;
    // SAFETY: `at..*top` lies inside the guest stack mapped by `setup_stack`, which `g2h` maps to host memory.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), ocerz_g2h(at).cast::<u8>(), bytes.len()) };
    *top = at;
    at
}

/// Port of C `ocerz_setup_stack` (src/stack.c:32).
///
/// # Safety
///
/// `vm` and `img` must be valid; `argv` must hold `argc` NUL-terminated strings and `envp` must be null or a
/// null-terminated vector of NUL-terminated strings.
pub unsafe fn setup_stack(
    vm: *mut Vm,
    img: *const Image,
    argc: i32,
    argv: *mut *mut c_char,
    envp: *mut *mut c_char,
) -> i32 {
    // SAFETY: the caller passes valid, exclusive `vm` and valid `img`.
    let (vm, img) = unsafe { (&mut *vm, &*img) };
    let base = ocerz_map_anywhere(GUEST_STACK_SIZE, libc::PROT_READ | libc::PROT_WRITE);
    if base == 0 {
        ocerz_fatal!("cannot map guest stack\n");
        return ENOMEM;
    }
    vm.stack_lo = base;
    vm.stack_hi = base + GUEST_STACK_SIZE;

    // SAFETY: `envp` is null or null-terminated, per the contract.
    let envs: Vec<&CStr> = unsafe { cstr_vec(envp, None) };
    // SAFETY: `argv` holds `argc` strings, per the contract.
    let args: Vec<&CStr> = unsafe { cstr_vec(argv, Some(argc.max(0) as usize)) };

    let mut top = vm.stack_hi;
    top -= STACK_TOP_PAD;
    // SAFETY: the pad lies at the top of the stack just mapped.
    unsafe { core::ptr::write_bytes(ocerz_g2h(top).cast::<u8>(), 0, STACK_TOP_PAD as usize) };

    // SAFETY: `path` is NUL-terminated (the loader fills it with a C string).
    let path = unsafe { CStr::from_ptr(img.path.as_ptr()) };
    let mut applestr = b"executable_path=".to_vec();
    applestr.extend_from_slice(path.to_bytes_with_nul());
    let apple_gaddr = push_string(&mut top, CStr::from_bytes_with_nul(&applestr).unwrap_or(c""));

    let env_gaddr: Vec<u64> = envs.iter().map(|e| push_string(&mut top, e)).collect();
    let arg_gaddr: Vec<u64> = args.iter().map(|a| push_string(&mut top, a)).collect();

    let strings_base = align_down16(top);

    let mut nwords: u64 = 0;
    if img.entry_is_unixthread == 0 {
        nwords += 1;
    }
    nwords += 1;
    nwords += arg_gaddr.len() as u64 + 1;
    nwords += env_gaddr.len() as u64 + 1;
    nwords += 1 + 1;

    let ptr_area = nwords * 8;
    let rsp = align_down16(strings_base - ptr_area);

    let mut w = rsp;
    let mut push = |v: u64| {
        ocerz_st(w, 8, v);
        w += 8;
    };
    if img.entry_is_unixthread == 0 {
        push(img.mh_gaddr);
    }
    push(u64::from(argc as u32));
    arg_gaddr.iter().for_each(|&a| push(a));
    push(0);
    env_gaddr.iter().for_each(|&e| push(e));
    push(0);
    push(apple_gaddr);
    push(0);

    vm.cpu.gpr[RSP as usize] = rsp;
    vm.cpu.gpr[RBP as usize] = 0;

    ocerz_log!(
        "guest stack [{},{}) rsp={} argc={} envc={} {}\n",
        Hx(vm.stack_lo),
        Hx(vm.stack_hi),
        Hx(rsp),
        argc,
        envs.len(),
        if img.entry_is_unixthread != 0 {
            "unixthread"
        } else {
            "dyld"
        }
    );
    OK
}

/// Collects a C string vector: `n` entries when given, else up to its null terminator (none for a null `v`).
///
/// # Safety
///
/// `v` must be null or point to `n` valid strings (or a null-terminated vector of them when `n` is `None`).
unsafe fn cstr_vec<'a>(v: *mut *mut c_char, n: Option<usize>) -> Vec<&'a CStr> {
    let mut out = Vec::new();
    if v.is_null() {
        return out;
    }
    let mut i = 0;
    loop {
        if n.is_some_and(|n| i >= n) {
            break;
        }
        // SAFETY: `i` is within the vector, per the contract.
        let p = unsafe { *v.add(i) };
        if n.is_none() && p.is_null() {
            break;
        }
        // SAFETY: each entry is a NUL-terminated string.
        out.push(unsafe { CStr::from_ptr(p) });
        i += 1;
    }
    out
}
