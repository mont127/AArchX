//! m32's window memory (include/ocerz/m32.h).
//!
//! m32_static_alloc hands out zeroed guest memory that lives for the whole run (data import variables, pooled
//! strings, per-image tables); it grows in 1 MB chunks from the window's arena.

use crate::diag;
use crate::m32::{M32_HANDLE_LO, m32_g, m32_h};
use crate::types::diag_write;
use crate::util::{cstr_bytes, getenv};
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use dlmalloc::{Allocator, Dlmalloc};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The granule of `map_anywhere`, and the heap's page.
const GRANULE: usize = 0x4000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Port of C `m32_map` (src/m32_mem.c:24): a fresh read-write mapping of `n` bytes anywhere below the handle cells, or
/// 0.  One that reaches past them is given back (`m32_run` reserves the cells and the top first, so none should).
pub fn m32_map(n: u64) -> u32 {
    let g = crate::mem::ocerz_map_anywhere(n, libc::PROT_READ | libc::PROT_WRITE);
    if g != 0 && g + n > M32_HANDLE_LO {
        crate::mem::unmap(g, n);
        return 0;
    }
    g as u32
}

struct Pool {
    next: u32,
    end: u32,
}

static G_DATA: Mutex<Pool> = Mutex::new(Pool { next: 0, end: 0 });
static G_CODE: Mutex<Pool> = Mutex::new(Pool { next: 0, end: 0 });

fn pool_alloc(pool: &Mutex<Pool>, size: u32, align: u32) -> u32 {
    let align = align.max(4);
    let aligned = |a: u32| a.wrapping_add(align - 1) & !(align - 1);
    let mut p = lock(pool);
    let mut at = aligned(p.next);
    if p.next == 0 || at.wrapping_add(size) > p.end {
        let chunk = if size + align > 1 << 20 {
            (size + align + 0x3fff) & !0x3fff
        } else {
            1 << 20
        };
        let base = m32_map(chunk.into());
        if base == 0 {
            diag!("ocerz: m32: window full (static allocation of {size} bytes)\n");
            return 0;
        }
        p.next = base;
        p.end = base + chunk;
        at = aligned(base);
    }
    p.next = at + size;
    at
}

/// Port of C `m32_static_alloc` (src/m32_mem.c:57): zeroed guest memory kept for the whole run.
pub fn m32_static_alloc(size: u32, align: u32) -> u32 {
    pool_alloc(&G_DATA, size, align)
}

/// Port of C `m32_static_code` (src/m32_mem.c:61).  The i386 code m32 generates gets pages of its own: the JIT
/// write-protects a page holding translated code it believes writable, so a data cell beside it (a thread's errno)
/// would fault and drop the translations at every store.
pub fn m32_static_code(size: u32) -> u32 {
    pool_alloc(&G_CODE, size, 16)
}

// ---- the guest heap: one dlmalloc whose segments come from the window as it grows ----
//
// A fixed block would take its size out of the 4 GB address space up front whether the guest uses it or not (a game
// with its own malloc zone barely does).  Each segment is marked in a bitmap of 16 KB granules, which is how free and
// malloc_size tell the heap's pointers from the guest zone's.

/// One bit per 16 KB of the window: `map_anywhere`'s granule, so a guest zone's block never shares a bit with a heap
/// segment.
static G_HEAP_MAP: [AtomicU8; (1 << 18) / 8] = [const { AtomicU8::new(0) }; (1 << 18) / 8];

fn in_heap(g: u32) -> bool {
    G_HEAP_MAP[(g >> 17) as usize].load(Relaxed) >> ((g >> 14) & 7) & 1 != 0
}

fn heap_mark(g: u32, n: usize, on: bool) {
    let mut a = u64::from(g) & !0x3fff;
    while a < u64::from(g) + n as u64 {
        let i = (a >> 14) as usize;
        let bit = 1u8 << (i & 7);
        if on {
            G_HEAP_MAP[i >> 3].fetch_or(bit, Relaxed);
        } else {
            G_HEAP_MAP[i >> 3].fetch_and(!bit, Relaxed);
        }
        a += 0x4000;
    }
}

fn heap_unmap(p: *mut u8, n: usize) {
    let g = m32_g(p.cast());
    heap_mark(g, n, false);
    crate::mem::unmap(g.into(), n as u64);
}

/// Gives dlmalloc its segments from the guest window.
struct Window;

// SAFETY: every region handed out is a fresh mapping of the size reported, returned only through these methods.
unsafe impl Allocator for Window {
    fn alloc(&self, size: usize) -> (*mut u8, usize, u32) {
        let g = m32_map(size as u64);
        if g == 0 {
            return (core::ptr::null_mut(), 0, 0);
        }
        heap_mark(g, size, true);
        (m32_h(g).cast(), size, 0)
    }

    fn remap(&self, _ptr: *mut u8, _oldsize: usize, _newsize: usize, _can_move: bool) -> *mut u8 {
        core::ptr::null_mut()
    }

    fn free_part(&self, ptr: *mut u8, oldsize: usize, newsize: usize) -> bool {
        // SAFETY: the tail of a region `alloc` returned.
        heap_unmap(unsafe { ptr.add(newsize) }, oldsize - newsize);
        true
    }

    fn free(&self, ptr: *mut u8, size: usize) -> bool {
        heap_unmap(ptr, size);
        true
    }

    fn can_release_part(&self, _flags: u32) -> bool {
        true
    }

    fn allocates_zeros(&self) -> bool {
        true
    }

    fn page_size(&self) -> usize {
        GRANULE
    }
}

static G_HEAP: Mutex<Dlmalloc<Window>> = Mutex::new(Dlmalloc::new_with_allocator(Window));

/// The usable bytes of the heap block at `p`, from its chunk header.
///
/// # Safety
///
/// `p` a live block of the heap.
unsafe fn usable_size(p: *const u8) -> usize {
    const INUSE: usize = 3;
    const FLAGS: usize = 7;
    // SAFETY: dlmalloc keeps the chunk's size and flags in the word below the block.
    let head = unsafe { p.sub(size_of::<usize>()).cast::<usize>().read() };
    let overhead = if head & INUSE == 0 {
        2 * size_of::<usize>()
    } else {
        size_of::<usize>()
    };
    (head & !FLAGS) - overhead
}

/// Port of C `m32_heap_init` (src/m32_mem.c:123): 0, or -1 when the window has no room for a heap.
pub fn m32_heap_init() -> i32 {
    // the first segment; later ones come as needed (OCERZ_M32_HEAP_MB)
    let mb = getenv(c"OCERZ_M32_HEAP_MB").map_or(0, crate::util::atoi);
    let size = (if mb > 0 { mb as usize } else { 16 }) << 20;
    let mut heap = lock(&G_HEAP);
    // SAFETY: a block of the heap made and freed again.
    unsafe {
        let p = heap.c_malloc(size - 0x10000);
        if p.is_null() {
            diag!("ocerz: m32: no room for a {} MB guest heap\n", size >> 20);
            return -1;
        }
        heap.c_free(p);
    }
    0
}

fn to_guest(p: *mut u8) -> u32 {
    if p.is_null() { 0 } else { m32_g(p.cast()) }
}

/// Port of C `m32_malloc` (src/m32_mem.c:136).
pub fn m32_malloc(n: u32) -> u32 {
    // SAFETY: any size may be asked for.
    to_guest(unsafe { lock(&G_HEAP).c_malloc(n.max(1) as usize) })
}

/// Port of C `m32_calloc` (src/m32_mem.c:137).
pub fn m32_calloc(n: u32, size: u32) -> u32 {
    let total = u64::from(n) * u64::from(size);
    if total > 0xffff_ffff {
        return 0;
    }
    let total = (total as usize).max(1);
    // SAFETY: the block holds `total` bytes.
    unsafe {
        let p = lock(&G_HEAP).c_malloc(total);
        if !p.is_null() {
            core::ptr::write_bytes(p, 0, total);
        }
        to_guest(p)
    }
}

/// Port of C `m32_memalign` (src/m32_mem.c:142).
pub fn m32_memalign(align: u32, n: u32) -> u32 {
    let align = (align as usize).max(1).next_power_of_two();
    // SAFETY: a power-of-two alignment.
    to_guest(unsafe { lock(&G_HEAP).c_memalign(align, n.max(1) as usize) })
}

/// Port of C `m32_msize` (src/m32_mem.c:143): 0 for a pointer outside the heap.
pub fn m32_msize(g: u32) -> u32 {
    // SAFETY: a pointer into a heap segment is a block the guest holds.
    if in_heap(g) {
        // SAFETY: a block of the heap, as just tested.
        unsafe { usable_size(m32_h(g).cast()) as u32 }
    } else {
        0
    }
}

/// Port of C `m32_free` (src/m32_mem.c:145).
pub fn m32_free(g: u32) {
    if g == 0 {
        return;
    }
    // SAFETY: a heap block, or memory a host function allocated and the guest was handed.
    unsafe {
        if in_heap(g) {
            lock(&G_HEAP).c_free(m32_h(g).cast());
        } else if crate::m32_handle::m32_is_handle(g) != 0 {
            libc::free(crate::m32_handle::m32_host(g));
        } else {
            crate::m32_bridge::m32_log_once(
                c"free of a pointer outside the guest heap, ignored:".as_ptr(),
                c"free".as_ptr(),
            );
        }
    }
}

unsafe extern "C" {
    fn malloc_size(p: *const c_void) -> usize;
}

/// Port of C `m32_realloc` (src/m32_mem.c:157).
pub fn m32_realloc(g: u32, n: u32) -> u32 {
    if g == 0 {
        return m32_malloc(n);
    }
    if in_heap(g) {
        // SAFETY: a heap block the guest holds.
        return to_guest(unsafe { lock(&G_HEAP).c_realloc(m32_h(g).cast(), n.max(1) as usize) });
    }
    let fresh = m32_malloc(n);
    if fresh != 0 && crate::m32_handle::m32_is_handle(g) != 0 {
        // SAFETY: the host block behind the handle, and the fresh block of `n` bytes.
        unsafe {
            let old = crate::m32_handle::m32_host(g);
            let have = malloc_size(old);
            core::ptr::copy_nonoverlapping(old.cast::<u8>(), m32_h(fresh).cast::<u8>(), have.min(n as usize));
            libc::free(old);
        }
    }
    fresh
}

/// Port of C `m32_strdup_host` (src/m32_mem.c:176): a guest-heap copy of a host string, which the guest may free.
///
/// # Safety
///
/// `s` null or a C string.
pub unsafe fn m32_strdup_host(s: *const c_char) -> u32 {
    if s.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    let bytes = unsafe { cstr_bytes(s) };
    let g = m32_malloc(bytes.len() as u32 + 1);
    if g != 0 {
        // SAFETY: the block holds the string and its NUL.
        unsafe { core::ptr::copy_nonoverlapping(s.cast::<u8>(), m32_h(g).cast::<u8>(), bytes.len() + 1) };
    }
    g
}
