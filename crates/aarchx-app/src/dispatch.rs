//! libdispatch's queues, for the few places the app hands work to a background queue or back to the main one.

use std::ffi::c_void;

type Queue = *mut c_void;

unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> Queue;
    fn dispatch_async_f(queue: Queue, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_after_f(when: u64, queue: Queue, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_time(when: u64, delta: i64) -> u64;
}

const QOS_CLASS_UTILITY: isize = 0x11;
const DISPATCH_TIME_NOW: u64 = 0;
const NSEC_PER_SEC: i64 = 1_000_000_000;

type Work = Box<dyn FnOnce() + Send>;

extern "C" fn trampoline(context: *mut c_void) {
    // SAFETY: `context` is the `Box<Work>` that `context_of` leaked, and each is run exactly once.
    let work = unsafe { Box::from_raw(context.cast::<Work>()) };
    work();
}

fn context_of(f: impl FnOnce() + Send + 'static) -> *mut c_void {
    Box::into_raw(Box::new(Box::new(f) as Work)).cast()
}

fn main_queue() -> Queue {
    (&raw const _dispatch_main_q).cast_mut()
}

/// Runs `f` on the main queue.
pub fn on_main(f: impl FnOnce() + Send + 'static) {
    // SAFETY: the main queue is always valid and `trampoline` frees the context.
    unsafe { dispatch_async_f(main_queue(), context_of(f), trampoline) };
}

/// Runs `f` on the main queue after `seconds`.
pub fn on_main_after(seconds: i64, f: impl FnOnce() + Send + 'static) {
    // SAFETY: as in `on_main`.
    unsafe {
        dispatch_after_f(
            dispatch_time(DISPATCH_TIME_NOW, seconds * NSEC_PER_SEC),
            main_queue(),
            context_of(f),
            trampoline,
        )
    };
}

/// Runs `f` on a utility-priority global queue.
pub fn in_background(f: impl FnOnce() + Send + 'static) {
    // SAFETY: the global queue is always valid and `trampoline` frees the context.
    unsafe {
        dispatch_async_f(
            dispatch_get_global_queue(QOS_CLASS_UTILITY, 0),
            context_of(f),
            trampoline,
        )
    };
}

/// A value that is only touched on the main thread, carried across a dispatch.
pub struct MainOnly<T>(pub T);

// SAFETY: the code that builds a `MainOnly` only reads it inside a closure that `on_main` runs on the main thread.
unsafe impl<T> Send for MainOnly<T> {}
