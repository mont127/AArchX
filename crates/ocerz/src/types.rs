//! Shared primitive types, error codes and logging.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OCERZ_OK`.
pub const OK: i32 = 0;

/// C `OCERZ_EUNDEF`.
pub const EUNDEF: i32 = -1;

/// C `OCERZ_ETRUNC`.
pub const ETRUNC: i32 = -2;

/// C `OCERZ_ETOOLONG`.
pub const ETOOLONG: i32 = -3;

/// C `OCERZ_EIO`.
pub const EIO: i32 = -4;

/// C `OCERZ_EFORMAT`.
pub const EFORMAT: i32 = -5;

/// C `OCERZ_ENOMEM`.
pub const ENOMEM: i32 = -6;

/// C `OCERZ_EUNSUP`.
pub const EUNSUP: i32 = -7;

/// C `Ocerz128` (types.h:13).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Vec128 {
    pub lo: u64,
    pub hi: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(Vec128, lo) == 0);
    assert!(core::mem::offset_of!(Vec128, hi) == 8);
    assert!(core::mem::size_of::<Vec128>() == 16);
    assert!(core::mem::align_of::<Vec128>() == 8);
};

impl Default for Vec128 {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Writes a diagnostic to descriptor 2, one `write` per 1 KB as the C tree's unbuffered `FILE` did.
///
/// The C tree gave its diagnostics a `FILE` of its own on descriptor 2 (`ocerz_diag_init`) so that a native-mode
/// guest that took over the host's `stderr` (its `_write`, its lock) could not capture them; writing the
/// descriptor directly has the same effect without any `FILE` at all.
pub fn diag_write(args: core::fmt::Arguments<'_>) {
    struct Fd2 {
        buf: [u8; 1024],
        len: usize,
    }
    impl Fd2 {
        fn flush(&mut self) {
            let mut off = 0;
            while off < self.len {
                // SAFETY: the slice is initialised and in bounds.
                let n = unsafe { libc::write(2, self.buf[off..self.len].as_ptr().cast(), self.len - off) };
                if n <= 0 {
                    if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
                off += n as usize;
            }
            self.len = 0;
        }
    }
    impl core::fmt::Write for Fd2 {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            for chunk in s.as_bytes().chunks(self.buf.len()) {
                if self.len + chunk.len() > self.buf.len() {
                    self.flush();
                }
                self.buf[self.len..self.len + chunk.len()].copy_from_slice(chunk);
                self.len += chunk.len();
            }
            Ok(())
        }
    }
    let mut w = Fd2 { buf: [0; 1024], len: 0 };
    let _ = core::fmt::Write::write_fmt(&mut w, args);
    w.flush();
}

/// `fprintf(stderr, ...)` of the C tree.
#[macro_export]
macro_rules! diag {
    ($($arg:tt)*) => {
        $crate::types::diag_write(format_args!($($arg)*))
    };
}

/// C `OCERZ_LOG`: a diagnostic shown with `-v`.
#[macro_export]
macro_rules! ocerz_log {
    ($fmt:literal $($arg:tt)*) => {
        if $crate::globals::VERBOSE.load(core::sync::atomic::Ordering::Relaxed) >= 1 {
            $crate::types::diag_write(format_args!(concat!("ocerz: ", $fmt) $($arg)*))
        }
    };
}

/// C `OCERZ_TRACE`: a diagnostic shown with `-vv`.
#[macro_export]
macro_rules! ocerz_trace {
    ($fmt:literal $($arg:tt)*) => {
        if $crate::globals::VERBOSE.load(core::sync::atomic::Ordering::Relaxed) >= 2 {
            $crate::types::diag_write(format_args!(concat!("ocerz: ", $fmt) $($arg)*))
        }
    };
}

/// C `OCERZ_FATAL`: the message; the caller decides how to stop.
#[macro_export]
macro_rules! ocerz_fatal {
    ($fmt:literal $($arg:tt)*) => {
        $crate::types::diag_write(format_args!(concat!("ocerz: fatal: ", $fmt) $($arg)*))
    };
}

/// C's `%#llx`: `0` for zero and `0x..` otherwise, where Rust's `{:#x}` always carries the prefix.
#[derive(Clone, Copy, Debug)]
pub struct Hx(pub u64);

impl core::fmt::Display for Hx {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.0 == 0 {
            f.write_str("0")
        } else {
            write!(f, "{:#x}", self.0)
        }
    }
}
