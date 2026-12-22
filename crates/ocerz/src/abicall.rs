//! The arm64 side of a native call: loads an argument block into the AAPCS64 registers and stack, calls,
//! and stores the result registers back (src/asm/abicall.s), plus the bank of callback entry stubs.

core::arch::global_asm!(include_str!("asm/abicall.s"));

unsafe extern "C-unwind" {
    /// Calls `f` with `x[0..8]` in x0-x7, `v[0..8]` in q0-q7, `stackbytes` of `stack` on the stack and `x8` in
    /// x8, then stores x0-x7 and q0-q7 to `out_x` and `out_v`.
    pub fn ocerz_abi_call_native(
        f: *const core::ffi::c_void,
        x: *const u64,
        v: *const u64,
        stack: *const u64,
        stackbytes: u64,
        x8: *mut core::ffi::c_void,
        out_x: *mut u64,
        out_v: *mut u64,
    );
    /// First of the callback entry stubs.
    pub safe static ocerz_abi_callback_bank: [u8; 0];
    /// One past the last callback entry stub.
    pub safe static ocerz_abi_callback_bank_end: [u8; 0];
}
