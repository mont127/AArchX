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

/// Locks a C mutex static.
pub fn mutex_lock(m: &RacyCell<libc::pthread_mutex_t>) {
    // SAFETY: the static holds an initialized mutex for the life of the process.
    unsafe { libc::pthread_mutex_lock(m.get()) };
}

/// Unlocks a C mutex static the calling thread holds.
pub fn mutex_unlock(m: &RacyCell<libc::pthread_mutex_t>) {
    // SAFETY: as `mutex_lock`; the caller holds the lock.
    unsafe { libc::pthread_mutex_unlock(m.get()) };
}

/// A held C mutex, unlocked when dropped.
pub struct MutexGuard<'a>(&'a RacyCell<libc::pthread_mutex_t>);

impl Drop for MutexGuard<'_> {
    fn drop(&mut self) {
        mutex_unlock(self.0);
    }
}

/// Locks a C mutex static until the returned guard is dropped.
pub fn locked(m: &RacyCell<libc::pthread_mutex_t>) -> MutexGuard<'_> {
    mutex_lock(m);
    MutexGuard(m)
}

/// The atomic view of a plain `i32` field that other threads access with C's `__atomic` builtins.
///
/// # Safety
///
/// `p` must be valid, aligned and live for `'a`, and every concurrent access to it must be atomic.
pub unsafe fn atomic_i32<'a>(p: *mut i32) -> &'a core::sync::atomic::AtomicI32 {
    // SAFETY: per the contract.
    unsafe { core::sync::atomic::AtomicI32::from_ptr(p) }
}

/// As `atomic_i32`, for a `u32`.
///
/// # Safety
///
/// As `atomic_i32`.
pub unsafe fn atomic_u32<'a>(p: *mut u32) -> &'a core::sync::atomic::AtomicU32 {
    // SAFETY: per the contract.
    unsafe { core::sync::atomic::AtomicU32::from_ptr(p) }
}

/// As `atomic_i32`, for a `u64`.
///
/// # Safety
///
/// As `atomic_i32`.
pub unsafe fn atomic_u64<'a>(p: *mut u64) -> &'a core::sync::atomic::AtomicU64 {
    // SAFETY: per the contract.
    unsafe { core::sync::atomic::AtomicU64::from_ptr(p) }
}

/// As `atomic_i32`, for a pointer.
///
/// # Safety
///
/// As `atomic_i32`.
pub unsafe fn atomic_ptr<'a, T>(p: *mut *mut T) -> &'a core::sync::atomic::AtomicPtr<T> {
    // SAFETY: per the contract.
    unsafe { core::sync::atomic::AtomicPtr::from_ptr(p) }
}

/// `pthread_cond_timedwait` on a C condition static with a deadline `ns` nanoseconds of real time from now.
pub fn cond_wait_ns(c: &RacyCell<libc::pthread_cond_t>, m: &RacyCell<libc::pthread_mutex_t>, ns: i64) {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime(2) into a live record; the condition and mutex are initialized statics and the caller
    // holds the mutex.
    unsafe {
        libc::clock_gettime(libc::CLOCK_REALTIME, &raw mut ts);
        ts.tv_nsec += ns;
        while ts.tv_nsec >= 1_000_000_000 {
            ts.tv_sec += 1;
            ts.tv_nsec -= 1_000_000_000;
        }
        libc::pthread_cond_timedwait(c.get(), m.get(), &raw const ts);
    }
}

unsafe extern "C" {
    /// `_NSGetExecutablePath(3)`.
    pub fn _NSGetExecutablePath(buf: *mut core::ffi::c_char, size: *mut u32) -> i32;
    /// `clock_gettime_nsec_np(3)`.
    pub safe fn clock_gettime_nsec_np(clock: libc::clockid_t) -> u64;
}

/// C's `ENV_SET(name)`: whether a variable is set, read once per call site.
#[macro_export]
macro_rules! env_set {
    ($name:literal) => {{
        static SET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *SET.get_or_init(|| $crate::util::getenv($name).is_some())
    }};
}

/// A value worked out once, the first time it is asked for (C's `static int x = -1; if (x < 0) x = ...;`).
#[macro_export]
macro_rules! cached {
    ($t:ty, $e:expr) => {{
        static V: std::sync::OnceLock<$t> = std::sync::OnceLock::new();
        *V.get_or_init(|| $e)
    }};
}

/// A C string for a message, `(null)` for a null pointer as printf prints it.
///
/// # Safety
///
/// `p` null or NUL-terminated.
pub unsafe fn cs(p: *const core::ffi::c_char) -> std::borrow::Cow<'static, str> {
    if p.is_null() {
        return std::borrow::Cow::Borrowed("(null)");
    }
    // SAFETY: by the contract, `p` is NUL-terminated.
    std::borrow::Cow::Owned(unsafe { core::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

unsafe extern "C" {
    fn backtrace(buf: *mut *mut core::ffi::c_void, size: core::ffi::c_int) -> core::ffi::c_int;
    fn backtrace_symbols_fd(buf: *const *mut core::ffi::c_void, size: core::ffi::c_int, fd: core::ffi::c_int);
}

/// The calling thread's stack, up to `max` frames, symbolized to stderr (C `backtrace` and `backtrace_symbols_fd`).
pub fn backtrace_stderr(max: usize) {
    let mut bt = [core::ptr::null_mut(); 64];
    let max = max.min(bt.len());
    // SAFETY: backtrace(3) into `bt`, which holds `max`; backtrace_symbols_fd(3) of what it filled.
    unsafe {
        let n = backtrace(bt.as_mut_ptr(), max as core::ffi::c_int);
        backtrace_symbols_fd(bt.as_ptr(), n, 2);
    }
}

/// The bytes of a NUL-terminated C `char` array, up to its NUL (all of it when there is none).
pub fn cbuf(b: &[core::ffi::c_char]) -> &[u8] {
    // SAFETY: `c_char` and `u8` have the same size and alignment.
    let b = unsafe { core::slice::from_raw_parts(b.as_ptr().cast::<u8>(), b.len()) };
    b.iter().position(|&c| c == 0).map_or(b, |n| &b[..n])
}

/// C's `snprintf(b, sizeof b, "%s", s)`: `s` copied into a `char` array, cut to fit, always NUL-terminated.
pub fn cbuf_set(b: &mut [core::ffi::c_char], s: &[u8]) {
    if b.is_empty() {
        return;
    }
    let n = s.len().min(b.len() - 1);
    for (d, &c) in b.iter_mut().zip(&s[..n]) {
        *d = c as core::ffi::c_char;
    }
    b[n] = 0;
}

/// The bytes of a C string, up to its NUL; empty for null.
///
/// # Safety
///
/// `p` must be null or point to a NUL-terminated string that lives for `'a`.
pub unsafe fn cstr_bytes<'a>(p: *const core::ffi::c_char) -> &'a [u8] {
    if p.is_null() {
        return &[];
    }
    // SAFETY: per the contract.
    unsafe { core::ffi::CStr::from_ptr(p) }.to_bytes()
}

/// `s` as an owned C string, cut at the first NUL.
pub fn to_cstring(s: &[u8]) -> std::ffi::CString {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    std::ffi::CString::new(&s[..n]).unwrap_or_default()
}

/// C `atoi(s)`.
pub fn atoi(s: &core::ffi::CStr) -> i32 {
    // SAFETY: `s` is NUL-terminated.
    unsafe { libc::atoi(s.as_ptr()) }
}

/// C `strtol(s, NULL, 0)`: decimal, 0x hexadecimal or 0 octal.
pub fn strtol0(s: &core::ffi::CStr) -> i64 {
    // SAFETY: `s` is NUL-terminated; no end pointer is asked for.
    unsafe { libc::strtol(s.as_ptr(), core::ptr::null_mut(), 0) }
}

/// `cbuf_set` on a raw `char` buffer of `n` bytes.
///
/// # Safety
///
/// `out` writable for `n` bytes.
pub unsafe fn cbuf_set_raw(out: *mut core::ffi::c_char, n: usize, s: &[u8]) {
    if out.is_null() || n == 0 {
        return;
    }
    // SAFETY: per the contract.
    cbuf_set(unsafe { core::slice::from_raw_parts_mut(out, n) }, s);
}

/// strerror(3) as text.
pub fn strerror_text(e: i32) -> String {
    // SAFETY: strerror answers a NUL-terminated string that stays valid until the next call on this thread.
    unsafe { cs(libc::strerror(e)) }.into_owned()
}

/// A recursive pthread mutex, made on first use.
pub struct RecursiveMutex(std::sync::OnceLock<usize>);

/// Unlocks a [`RecursiveMutex`] when dropped.
pub struct RecursiveGuard(*mut libc::pthread_mutex_t);

impl RecursiveMutex {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        RecursiveMutex(std::sync::OnceLock::new())
    }

    pub fn lock(&self) -> RecursiveGuard {
        let m = *self.0.get_or_init(|| {
            // SAFETY: fresh storage and a local attribute.
            unsafe {
                let m = Box::into_raw(Box::new(core::mem::zeroed::<libc::pthread_mutex_t>()));
                let mut a: libc::pthread_mutexattr_t = core::mem::zeroed();
                libc::pthread_mutexattr_init(&mut a);
                libc::pthread_mutexattr_settype(&mut a, libc::PTHREAD_MUTEX_RECURSIVE);
                libc::pthread_mutex_init(m, &a);
                libc::pthread_mutexattr_destroy(&mut a);
                m as usize
            }
        }) as *mut libc::pthread_mutex_t;
        // SAFETY: an initialized mutex.
        unsafe { libc::pthread_mutex_lock(m) };
        RecursiveGuard(m)
    }
}

impl Drop for RecursiveGuard {
    fn drop(&mut self) {
        // SAFETY: held by this thread.
        unsafe { libc::pthread_mutex_unlock(self.0) };
    }
}

/// The function at `p` as `F`, `None` for null.
///
/// # Safety
///
/// `F` the function pointer type the function has.
pub unsafe fn fn_ptr<F: Copy>(p: *mut core::ffi::c_void) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<*mut core::ffi::c_void>()) };
    // SAFETY: per the contract.
    (!p.is_null()).then(|| unsafe { core::mem::transmute_copy(&p) })
}

/// A table of a host library's functions, resolved by name: `load` answers `None` when any is missing.
#[macro_export]
macro_rules! host_api {
    ($(#[$m:meta])* $vis:vis struct $name:ident { $($field:ident: $sym:literal = fn($($a:ty),*) $(-> $r:ty)?;)* }) => {
        $(#[$m])*
        $vis struct $name {
            $($vis $field: unsafe extern "C" fn($($a),*) $(-> $r)?,)*
        }

        impl $name {
            /// Every function of the table from `handle`, or `None`.
            $vis fn load(handle: *mut core::ffi::c_void) -> Option<Self> {
                // SAFETY: a loaded library's handle and a NUL-terminated name.
                let find = |name: &core::ffi::CStr| unsafe { libc::dlsym(handle, name.as_ptr()) };
                Some(Self {
                    $($field: {
                        let f = find($sym);
                        // SAFETY: the named function has the declared prototype.
                        unsafe { $crate::util::fn_ptr(f) }?
                    },)*
                })
            }
        }
    };
}
