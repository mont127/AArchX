//! Small building blocks the port of the C tree leans on everywhere.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

/// A global the C tree kept as a plain mutable variable and synchronised by convention (written once at
/// startup, or only under a lock the surrounding code holds).
///
/// Access goes through raw pointers, so every read and write names its own `unsafe` contract instead of a
/// `static mut` reference.
#[repr(transparent)]
pub struct RacyCell<T>(UnsafeCell<T>);

// SAFETY: callers uphold the C tree's synchronisation conventions documented at each global.
unsafe impl<T> Sync for RacyCell<T> {}

impl<T> RacyCell<T> {
    /// Wraps `value`.
    pub const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    /// The raw pointer to the value.
    pub const fn get(&self) -> *mut T {
        self.0.get()
    }
}

impl<T: Copy> RacyCell<T> {
    /// Reads the value.
    ///
    /// # Safety
    ///
    /// No other thread may be writing it concurrently.
    pub unsafe fn read(&self) -> T {
        // SAFETY: guaranteed by the caller.
        unsafe { *self.0.get() }
    }

    /// Writes the value.
    ///
    /// # Safety
    ///
    /// No other thread may be reading or writing it concurrently.
    pub unsafe fn write(&self, value: T) {
        // SAFETY: guaranteed by the caller.
        unsafe { *self.0.get() = value }
    }
}

macro_rules! aligned {
    ($name:ident, $n:literal) => {
        #[doc = concat!("A field the C tree declared `__attribute__((aligned(", stringify!($n), ")))`.")]
        #[repr(C, align($n))]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $name<T>(pub T);

        impl<T> Deref for $name<T> {
            type Target = T;
            fn deref(&self) -> &T {
                &self.0
            }
        }

        impl<T> DerefMut for $name<T> {
            fn deref_mut(&mut self) -> &mut T {
                &mut self.0
            }
        }
    };
}

aligned!(Align8, 8);
aligned!(Align16, 16);
aligned!(Align64, 64);
aligned!(Align4096, 4096);
aligned!(Align16384, 16384);

/// Reads an environment variable the way the C tree's `getenv` did: `None` when unset, the raw bytes otherwise.
///
/// The C tree reads its `OCERZ_*` knobs from the process environment at the moment it needs them; so does this,
/// through libc, so a value the guest's own environment manipulation set is seen exactly as C saw it.
pub fn getenv(name: &core::ffi::CStr) -> Option<&'static core::ffi::CStr> {
    // SAFETY: `name` is NUL-terminated; getenv returns null or a NUL-terminated string that stays valid until
    // the variable is next changed, which the C tree also relied on.
    let p = unsafe { libc::getenv(name.as_ptr()) };
    if p.is_null() {
        None
    } else {
        // SAFETY: non-null, NUL-terminated, see above.
        Some(unsafe { core::ffi::CStr::from_ptr(p) })
    }
}

/// `getenv(name) && atoi(getenv(name))`, the C tree's usual test for a numeric switch.
pub fn env_flag(name: &core::ffi::CStr) -> bool {
    env_int(name).is_some_and(|v| v != 0)
}

/// `atoi(getenv(name))`, or `None` when unset.
pub fn env_int(name: &core::ffi::CStr) -> Option<i64> {
    // SAFETY: atol reads the NUL-terminated string getenv returned.
    getenv(name).map(|v| unsafe { libc::atol(v.as_ptr()) })
}
