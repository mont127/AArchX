//! Recovery points: what the C tree did with `sigsetjmp(buf, 0)` and `siglongjmp`.
//!
//! The JIT, the VM and the bridges protect a region of work (decoding guest bytes that may be unmapped, running a
//! callback, translating a block) so that a fault inside it lands back at a known point instead of killing the
//! process. Rust has no `returns_twice` functions, so the protected region is a function instead:
//! [`call_with_recovery`] saves the callee-saved state into a [`RecoverBuf`] and calls `f(ctx)`. Either `f`
//! returns normally and its value is returned, or something calls [`jump`] (or rewrites a signal context with
//! [`resume_context`]) and `call_with_recovery` returns the code passed there instead.
//!
//! Frames between the recovery point and the jump are discarded without running destructors, exactly as C's
//! `siglongjmp` discarded them: code inside a protected region must not hold values with `Drop` across a point
//! that may jump.

use core::ffi::c_void;

/// Saved state of a recovery point: x19-x28, x29, x30, sp, d8-d15 and the resume address.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default)]
pub struct RecoverBuf {
    /// x19..=x28.
    pub x: [u64; 10],
    /// Frame pointer.
    pub fp: u64,
    /// Link register at the recovery point (kept for diagnostics).
    pub lr: u64,
    /// Stack pointer to resume with.
    pub sp: u64,
    /// d8..=d15.
    pub d: [u64; 8],
    /// Address to resume at.
    pub pc: u64,
}

const _: () = assert!(core::mem::size_of::<RecoverBuf>() == 176);

/// Runs `f(ctx)` with `buf` as its recovery point, answering what `f` returned or the code a [`jump`] to `buf`
/// passed.
///
/// # Safety
///
/// `buf` must stay valid while `f` runs; frames inside `f` that a jump discards must not need dropping.
#[unsafe(naked)]
pub unsafe extern "C" fn call_with_recovery(
    buf: *mut RecoverBuf,
    f: unsafe extern "C" fn(*mut c_void) -> i64,
    ctx: *mut c_void,
) -> i64 {
    core::arch::naked_asm!(
        "stp x29, x30, [sp, #-16]!",
        "mov x29, sp",
        "stp x19, x20, [x0, #0]",
        "stp x21, x22, [x0, #16]",
        "stp x23, x24, [x0, #32]",
        "stp x25, x26, [x0, #48]",
        "stp x27, x28, [x0, #64]",
        "stp x29, x30, [x0, #80]",
        "mov x9, sp",
        "str x9, [x0, #96]",
        "stp d8, d9, [x0, #104]",
        "stp d10, d11, [x0, #120]",
        "stp d12, d13, [x0, #136]",
        "stp d14, d15, [x0, #152]",
        "adr x9, 2f",
        "str x9, [x0, #168]",
        "mov x9, x1",
        "mov x0, x2",
        "blr x9",
        "2:",
        "ldp x29, x30, [sp], #16",
        "ret",
    )
}

/// Leaves for the recovery point `buf`, making its [`call_with_recovery`] return `code` (C's `siglongjmp`).
///
/// # Safety
///
/// `buf` must belong to a [`call_with_recovery`] still running on this thread's stack; the discarded frames must
/// not need dropping. Called from a signal handler it leaves the handler as `siglongjmp` did, so the caller is
/// responsible for the signal mask and the alternate stack, as the C tree was.
#[unsafe(naked)]
pub unsafe extern "C" fn jump(buf: *const RecoverBuf, code: i64) -> ! {
    core::arch::naked_asm!(
        "ldp x19, x20, [x0, #0]",
        "ldp x21, x22, [x0, #16]",
        "ldp x23, x24, [x0, #32]",
        "ldp x25, x26, [x0, #48]",
        "ldp x27, x28, [x0, #64]",
        "ldr x29, [x0, #80]",
        "ldr x9, [x0, #96]",
        "mov sp, x9",
        "ldp d8, d9, [x0, #104]",
        "ldp d10, d11, [x0, #120]",
        "ldp d12, d13, [x0, #136]",
        "ldp d14, d15, [x0, #152]",
        "ldr x9, [x0, #168]",
        "mov x0, x1",
        "br x9",
    )
}

/// Rewrites a signal context so that returning from the handler resumes at the recovery point `buf` with `code`.
///
/// # Safety
///
/// `uc` is the context the kernel passed to the handler; `buf` is as for [`jump`].
pub unsafe fn resume_context(uc: *mut libc::ucontext_t, buf: &RecoverBuf, code: i64) {
    // SAFETY: the kernel's context is valid for the handler's duration.
    let mc = unsafe { &mut *(*uc).uc_mcontext };
    mc.__ss.__x[19..29].copy_from_slice(&buf.x);
    mc.__ss.__x[0] = code as u64;
    mc.__ss.__fp = buf.fp;
    mc.__ss.__sp = buf.sp;
    mc.__ss.__pc = buf.pc;
    for (i, d) in buf.d.iter().enumerate() {
        let v = &mut mc.__ns.__v[8 + i];
        *v = (*v & !u128::from(u64::MAX)) | u128::from(*d);
    }
}

/// Runs the closure `f` with `buf` as its recovery point, as [`call_with_recovery`] runs a C-style function:
/// what `f` returned, or the code a [`jump`] to `buf` passed.
///
/// # Safety
///
/// As [`call_with_recovery`]: `buf` must stay valid while `f` runs, and nothing inside `f` that a jump may
/// discard may need dropping.
pub unsafe fn with_recovery<F: FnOnce() -> i64>(buf: *mut RecoverBuf, f: F) -> i64 {
    unsafe extern "C" fn trampoline<F: FnOnce() -> i64>(ctx: *mut c_void) -> i64 {
        // SAFETY: `ctx` is the `Option<F>` below, filled exactly once.
        let f = unsafe { (*ctx.cast::<Option<F>>()).take() };
        f.map_or(0, |f| f())
    }
    let mut slot = Some(f);
    // SAFETY: per the contract; `slot` outlives the call.
    unsafe { call_with_recovery(buf, trampoline::<F>, (&raw mut slot).cast()) }
}
