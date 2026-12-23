//! The `ocerz-umbrella` executable: `ocerz` linked through libSystem alone, its fallback (see `src/syslink.rs`).
#![no_main]

/// The process entry. `ocerz` takes over the C runtime's `main` instead of Rust's runtime start, so the process
/// starts exactly as the C tree's did: no SIGPIPE disposition changed, no stack-overflow handler installed on the
/// signals the translator itself must own.
#[unsafe(no_mangle)]
#[allow(clippy::not_unsafe_ptr_arg_deref)] // the C runtime calls it
pub extern "C" fn main(argc: i32, argv: *mut *mut core::ffi::c_char) -> i32 {
    // SAFETY: argc and argv come from the C runtime.
    unsafe { ocerz::cli::main(argc, argv) }
}

/// The import check of `ocerz::syslink`, run by dyld before anything else, as the C tree's constructor was.
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs")]
static SYSLINK_CHECK: ocerz::syslink::Initializer = ocerz::syslink::sl_check;

/// In a fork child, libobjc refuses to run a class's +initialize if the process had ever had a second thread, and
/// crashes instead; the flag is sticky, a joined thread or a libdispatch worker sets it too.  In native mode that
/// libobjc is the host's, and the process is ocerz's: a single-threaded program that waits, forks and uses
/// Foundation in the child, which an Intel Mac runs, was killed.  A `__DATA,__objc_fork_ok` section in the main
/// executable turns the check off, as an executable built for a macOS older than 10.13 has it off.  The guest's own
/// x86 libobjc, in cache mode, goes by the guest's executable instead.
#[used]
#[unsafe(link_section = "__DATA,__objc_fork_ok")]
static OBJC_FORK_OK: i32 = 1;

/// libobjc looks for the section above only in an image that carries Objective-C metadata, which a Rust binary does
/// not of itself (version 0, class properties).
#[used]
#[unsafe(link_section = "__DATA,__objc_imageinfo")]
static OBJC_IMAGE_INFO: [u32; 2] = [0, 0x40];
