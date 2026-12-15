//! The `ocerz-umbrella` executable: `ocerz` linked through libSystem alone, its fallback (see `src/syslink.rs`).
#![no_main]

/// The process entry. `ocerz` takes over the C runtime's `main` instead of Rust's runtime start, so the process
/// starts exactly as the C tree's did: no SIGPIPE disposition changed, no stack-overflow handler installed on the
/// signals the translator itself must own.
#[unsafe(no_mangle)]
pub extern "C" fn main(argc: i32, argv: *mut *mut core::ffi::c_char) -> i32 {
    // SAFETY: argc and argv come from the C runtime.
    unsafe { ocerz::cli::main(argc, argv) }
}
