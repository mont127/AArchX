//! Catching a native Objective-C exception where a crossing returns to the guest (src/asm/objcguard.s).
//!
//! `ocerz_objc_guarded` calls `body(ctx)` in a frame whose personality is `ocerz_objc_guard_personality`
//! (src/objcbridge.rs). The unwinder finds a handler there, runs every native frame's cleanups, and resumes at
//! the landing pad whose address `ocerz_objc_guard_pad` holds, which hands the exception to
//! `ocerz_objc_guard_landed` and makes the call answer 1.

core::arch::global_asm!(include_str!("asm/objcguard.s"));

unsafe extern "C-unwind" {
    /// Runs `body(ctx)`; answers 0, or 1 with the caught exception stored through `caught`.
    pub fn ocerz_objc_guarded(
        body: unsafe extern "C-unwind" fn(*mut core::ffi::c_void),
        ctx: *mut core::ffi::c_void,
        caught: *mut *mut core::ffi::c_void,
    ) -> i32;
    /// The landing pad's address.
    pub safe static ocerz_objc_guard_pad: usize;
}
