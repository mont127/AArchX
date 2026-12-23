//! Objective-C 1 exceptions of i386 guests (include/ocerz/m32_objc.h).
//!
//! The fragile runtime's @try is setjmp-based: objc_exception_try_enter(data) registers the frame, the compiler
//! calls _setjmp(data->buf), and objc_exception_throw longjmps to the innermost frame with the exception in
//! `data->pointers[0]` (`struct _objc_exception_data { int buf[18]; void *pointers[4]; }`).  The frames are a
//! per-thread list here; the guest's _setjmp/_longjmp are m32's own (src/m32_libsystem.c), so a throw restores
//! guest registers only.  A host NSException stopped at a crossing (src/m32_catch.m) is thrown the same way.

use crate::cpu::{Cpu, RAX, RBP, RBX, RDI, RSI, RSP};
use crate::diag;
use crate::interp::STEP_OK;
use crate::m32::{M32SpecialEntry, m32_arg, m32_ok, m32_rd, m32_wr};
use crate::m32_objcrt::{sel, utf8};
use crate::types::diag_write;
use crate::util::cs;
use crate::{m32_handlers, m32_table};
use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const MAX_FRAMES: usize = 256;

thread_local! {
    static T_FRAMES: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// NSSetUncaughtExceptionHandler's guest function.
static G_UNCAUGHT: AtomicU32 = AtomicU32::new(0);

/// # Safety
///
/// Guest values.
unsafe fn kind_of(obj: u32, cls: u32) -> bool {
    // SAFETY: per the contract.
    unsafe {
        let h = crate::m32_objc::m32_objc_to_host(obj);
        let hc = crate::m32_objc::m32_class_host(cls);
        !h.is_null() && !hc.is_null() && crate::m32_msg!(bool, h, sel(c"isKindOfClass:"), hc => *mut core::ffi::c_void)
    }
}

/// Port of C `m32_objc_guest_throw` (src/m32_objc_exc.c:54): longjmp to the innermost guest @try.
///
/// # Safety
///
/// `cpu` at a call.
pub unsafe fn m32_objc_guest_throw(cpu: *mut Cpu, exc: u32) -> i32 {
    let Some(d) = T_FRAMES.with_borrow_mut(Vec::pop) else {
        // SAFETY: the exception and its description are objects of the host's.
        unsafe {
            let h = crate::m32_objc::m32_objc_to_host(exc);
            let reason = if h.is_null() {
                core::ptr::null_mut()
            } else {
                crate::m32_msg!(*mut core::ffi::c_void, h, sel(c"description"))
            };
            let text = if reason.is_null() {
                std::borrow::Cow::Borrowed("(nil)")
            } else {
                cs(utf8(reason))
            };
            diag!("ocerz: m32: uncaught Objective-C exception: {text}\n");
            let handler = G_UNCAUGHT.load(Relaxed);
            if handler != 0 {
                let none = core::ptr::null_mut();
                crate::m32_callback::m32_call(crate::vm::vm_process(), handler, &exc, 1, none, core::ptr::null_mut());
            }
            libc::fflush(core::ptr::null_mut());
            libc::abort();
        }
    };
    m32_wr(d + 72, exc);
    // the guest's own longjmp layout (m32_libsystem.rs): ebx, esi, edi, ebp, esp, eip
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        c.gpr[RBX as usize] = m32_rd(d).into();
        c.gpr[RSI as usize] = m32_rd(d + 4).into();
        c.gpr[RDI as usize] = m32_rd(d + 8).into();
        c.gpr[RBP as usize] = m32_rd(d + 12).into();
        c.gpr[RSP as usize] = m32_rd(d + 16).into();
        c.rip = m32_rd(d + 20).into();
        c.gpr[RAX as usize] = 1;
    }
    STEP_OK as i32
}

m32_handlers! {
    fn sp_try_enter(_vm, cpu) {
        let d = m32_arg(cpu, 0);
        T_FRAMES.with_borrow_mut(|f| {
            if f.len() < MAX_FRAMES {
                f.push(d);
            }
        });
        m32_ok(cpu, 0)
    }

    fn sp_try_exit(_vm, cpu) {
        let d = m32_arg(cpu, 0);
        T_FRAMES.with_borrow_mut(|f| {
            while f.last().is_some_and(|&t| t != d) {
                f.pop(); // frames a longjmp skipped
            }
            f.pop();
        });
        m32_ok(cpu, 0)
    }

    fn sp_extract(_vm, cpu) {
        let v = m32_rd(m32_arg(cpu, 0) + 72);
        m32_ok(cpu, v)
    }

    fn sp_match(_vm, cpu) {
        let v = kind_of(m32_arg(cpu, 1), m32_arg(cpu, 0));
        m32_ok(cpu, v.into())
    }

    fn sp_throw(_vm, cpu) {
        let e = m32_arg(cpu, 0);
        m32_objc_guest_throw(cpu, e)
    }

    fn sp_uncaught_handler(_vm, cpu) {
        G_UNCAUGHT.store(m32_arg(cpu, 0), Relaxed);
        m32_ok(cpu, 0)
    }

    fn sp_get_uncaught_handler(_vm, cpu) {
        m32_ok(cpu, G_UNCAUGHT.load(Relaxed))
    }
}

/// C `const M32SpecialEntry[] m32_exc_specials`.
pub static M32_EXC_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_objc_exception_try_enter" => sp_try_enter, c"_objc_exception_try_exit" => sp_try_exit,
    c"_objc_exception_extract" => sp_extract, c"_objc_exception_match" => sp_match,
    c"_objc_exception_throw" => sp_throw, c"_NSSetUncaughtExceptionHandler" => sp_uncaught_handler,
    c"_NSGetUncaughtExceptionHandler" => sp_get_uncaught_handler,
};
