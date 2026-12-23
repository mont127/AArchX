//! Mapped OpenGL buffers for i386 guests (include/ocerz/m32.h).
//!
//! glMapBuffer hands back driver memory far outside the guest's 4 GB window, so a guest could never write its vertices
//! there (handed a handle instead, the writes went nowhere and every 3D draw came out empty).  A mapping gets a shadow
//! in the guest heap instead: flushed ranges (`glFlushMappedBufferRange[APPLE]`) are copied out as they are flushed, and
//! at unmap the whole shadow is copied out unless the guest flushed ranges itself (it is then in explicit-flush mode and
//! has said what it wrote).  A shadow is kept per (share group, buffer) for the next mapping.
//!
//! A shadow is the buffer's mirror once it has been mapped through it: what the buffer holds is what the guest last
//! wrote there, or undefined after glBufferData without data (the orphaning a game does before refilling a dynamic
//! buffer).  Mapping it again copies nothing in, and maps ask the driver nothing either: the buffer's size is the
//! shadow's.  Both cost Left 4 Dead 2's render thread about half its time: the copy of the whole buffer in at each map,
//! and glGetBufferParameteriv, which on Apple's multithreaded engine waits for every queued command to run first.
//! glBufferData with data and glBufferSubData keep the mirror true; anything else that writes a buffer (a pixel pack,
//! transform feedback, glCopyBufferSubData) does not go through m32, so only array and element array buffers are
//! mirrored and a buffer bound elsewhere is copied in at every map.
//!
//! ponytail: 256 shadows, a linear scan under one lock behind a one-slot hint.

use crate::cpu::Cpu;
use crate::diag;
use crate::interp::STEP_OK;
use crate::m32::{
    M32_GL_ARRAY, M32_GL_BIND, M32_GL_BIND_VAO, M32_GL_ELEMENT, M32_GL_NONE, M32SpecialEntry, m32_arg, m32_h, m32_ok,
    m32_rd, m32_ret, m32_wr,
};
use crate::m32_handle::{m32_handle, m32_host};
use crate::m32_mem::{m32_free, m32_malloc};
use crate::types::diag_write;
use crate::util::{atoi, cstr_bytes, getenv};
use crate::{cached, m32_handlers, m32_table};
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

type P = *mut c_void;

const GL_LIB: &CStr = c"/System/Library/Frameworks/OpenGL.framework/Versions/A/OpenGL";

fn host(name: &CStr) -> usize {
    // SAFETY: C strings.
    unsafe { crate::bridge::bridge_host_symbol(GL_LIB.as_ptr(), name.as_ptr()) as usize }
}

/// # Safety
///
/// `F` the function's pointer type.
unsafe fn func<F: Copy>(f: usize) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: per the contract.
    (f != 0).then(|| unsafe { core::mem::transmute_copy(&f) })
}

struct Gl {
    current: Option<unsafe extern "C" fn() -> P>,
    share_group: Option<unsafe extern "C" fn(P) -> P>,
    buffer_data: Option<unsafe extern "C" fn(u32, isize, P, u32)>,
    buffer_sub_data: Option<unsafe extern "C" fn(u32, isize, isize, P)>,
    delete_buffers: Option<unsafe extern "C" fn(i32, *const u32)>,
    getiv: Option<unsafe extern "C" fn(u32, *mut i32)>,
    buffer_iv: Option<unsafe extern "C" fn(u32, u32, *mut i32)>,
    map: Option<unsafe extern "C" fn(u32, u32) -> *mut u8>,
    map_range: Option<unsafe extern "C" fn(u32, isize, isize, u32) -> *mut u8>,
    unmap: Option<unsafe extern "C" fn(u32) -> u8>,
    flush_apple: Option<unsafe extern "C" fn(u32, isize, isize)>,
    flush_range: Option<unsafe extern "C" fn(u32, isize, isize)>,
}

static GL: LazyLock<Gl> = LazyLock::new(|| {
    // SAFETY: OpenGL's functions of these types.
    unsafe {
        Gl {
            current: func(host(c"CGLGetCurrentContext")),
            share_group: func(host(c"CGLGetShareGroup")),
            buffer_data: func(host(c"glBufferData")),
            buffer_sub_data: func(host(c"glBufferSubData")),
            delete_buffers: func(host(c"glDeleteBuffers")),
            getiv: func(host(c"glGetIntegerv")),
            buffer_iv: func(host(c"glGetBufferParameteriv")),
            map: func(host(c"glMapBuffer")),
            map_range: func(host(c"glMapBufferRange")),
            unmap: func(host(c"glUnmapBuffer")),
            flush_apple: func(host(c"glFlushMappedBufferRangeAPPLE")),
            flush_range: func(host(c"glFlushMappedBufferRange")),
        }
    }
});

fn current() -> P {
    // SAFETY: no arguments.
    GL.current.map_or(core::ptr::null_mut(), |f| unsafe { f() })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// Vertex and element arrays in buffer objects.  With a buffer bound to GL_ARRAY_BUFFER, a gl*Pointer's pointer is an
// offset into it, and with one bound to GL_ELEMENT_ARRAY_BUFFER, so is a glDraw*Elements' indices pointer.  m32 made
// every such pointer a window address: GL then read at the buffer's storage plus the window's base, and Nexuiz's
// benchmark demo faulted in gleRunVertexSubmitImmediate whenever a surface drew from its buffers.  Each context's two
// bindings are kept as the guest binds them (asking GL would wait on its multithreaded engine); with a vertex array
// object bound, the element binding is the object's and GL is asked.  Deleting a bound buffer unbinds it.

#[derive(Default)]
struct Binds {
    ctx: AtomicUsize,
    used: AtomicBool,
    array: AtomicU32,
    element: AtomicU32,
    vao: AtomicU32,
}

static G_BINDS: LazyLock<[Binds; 64]> = LazyLock::new(|| core::array::from_fn(|_| Binds::default()));
static G_BIND_LOCK: Mutex<()> = Mutex::new(());

/// The current context's bindings.
fn binds() -> Option<&'static Binds> {
    thread_local! {
        static T_BINDS: Cell<usize> = const { Cell::new(usize::MAX) };
    }
    let ctx = current() as usize;
    let last = T_BINDS.get();
    if let Some(b) = G_BINDS
        .get(last)
        .filter(|b| b.used.load(Relaxed) && b.ctx.load(Relaxed) == ctx)
    {
        return Some(b);
    }
    let _held = lock(&G_BIND_LOCK);
    let found = G_BINDS
        .iter()
        .position(|b| b.used.load(Relaxed) && b.ctx.load(Relaxed) == ctx)
        .or_else(|| {
            let at = G_BINDS.iter().position(|b| !b.used.load(Relaxed))?;
            let b = &G_BINDS[at];
            b.ctx.store(ctx, Relaxed);
            b.used.store(true, Relaxed);
            Some(at)
        })?;
    T_BINDS.set(found);
    Some(&G_BINDS[found])
}

/// Port of C `m32_gl_ptr_kind` (src/m32_gl.c:139): what a GL call's pointer is.
///
/// # Safety
///
/// `name` a C string.
pub unsafe fn m32_gl_ptr_kind(name: *const c_char) -> i32 {
    const ARRAYS: [&[u8]; 15] = [
        b"_glVertexPointer",
        b"_glNormalPointer",
        b"_glColorPointer",
        b"_glIndexPointer",
        b"_glTexCoordPointer",
        b"_glEdgeFlagPointer",
        b"_glFogCoordPointer",
        b"_glFogCoordPointerEXT",
        b"_glSecondaryColorPointer",
        b"_glSecondaryColorPointerEXT",
        b"_glVertexAttribPointer",
        b"_glVertexAttribPointerARB",
        b"_glVertexAttribIPointer",
        b"_glVertexAttribIPointerEXT",
        b"_glInterleavedArrays",
    ];
    const ELEMENTS: [&[u8]; 9] = [
        b"_glDrawElements",
        b"_glDrawRangeElements",
        b"_glDrawRangeElementsEXT",
        b"_glDrawElementsInstanced",
        b"_glDrawElementsInstancedARB",
        b"_glDrawElementsInstancedEXT",
        b"_glDrawElementsBaseVertex",
        b"_glDrawRangeElementsBaseVertex",
        b"_glDrawElementsInstancedBaseVertex",
    ];
    // SAFETY: per the contract.
    let name = unsafe { cstr_bytes(name) };
    let kind = if !name.starts_with(b"_gl") {
        M32_GL_NONE
    } else if ARRAYS.contains(&name) {
        M32_GL_ARRAY
    } else if ELEMENTS.contains(&name) {
        M32_GL_ELEMENT
    } else if name == b"_glBindBuffer" || name == b"_glBindBufferARB" {
        M32_GL_BIND
    } else if name == b"_glBindVertexArray" || name == b"_glBindVertexArrayAPPLE" {
        M32_GL_BIND_VAO
    } else {
        M32_GL_NONE
    };
    kind as i32
}

/// Port of C `m32_gl_ptr` (src/m32_gl.c:164): the host value of a GL pointer argument: the offset itself with a buffer
/// bound, else the guest pointer's address.
pub fn m32_gl_ptr(kind: i32, g: u32) -> u64 {
    let buffer = binds().map_or(0, |b| {
        if kind == M32_GL_ARRAY as i32 {
            b.array.load(Relaxed)
        } else if b.vao.load(Relaxed) != 0 {
            bound(0x8893)
        } else {
            b.element.load(Relaxed)
        }
    });
    // SAFETY: a guest value.
    if buffer != 0 {
        g.into()
    } else {
        // SAFETY: any guest word may be asked for.
        unsafe { m32_host(g) as u64 }
    }
}

/// Port of C `m32_gl_bound` (src/m32_gl.c:171): records glBindBuffer and glBindVertexArray.
pub fn m32_gl_bound(kind: i32, target: u32, buffer: u32) {
    let Some(b) = binds() else { return };
    if kind == M32_GL_BIND_VAO as i32 {
        b.vao.store(target, Relaxed); // glBindVertexArray(array): one argument
    } else if target == 0x8892 {
        b.array.store(buffer, Relaxed);
    } else if target == 0x8893 && b.vao.load(Relaxed) == 0 {
        b.element.store(buffer, Relaxed);
    }
}

fn unbind_deleted(buffer: u32) {
    if let Some(b) = binds() {
        for slot in [&b.array, &b.element] {
            if slot.load(Relaxed) == buffer {
                slot.store(0, Relaxed);
            }
        }
    }
}

/// Buffers are shared by the contexts of a share group, so their shadows are too.
fn share_group() -> usize {
    let ctx = current();
    let g = match GL.share_group {
        // SAFETY: the current context.
        Some(f) if !ctx.is_null() => unsafe { f(ctx) },
        _ => core::ptr::null_mut(),
    };
    if g.is_null() { ctx as usize } else { g as usize }
}

/// Only these are mirrored: the guest's own calls are the only writers m32 sees.
fn mirrored(target: u32) -> bool {
    target == 0x8892 || target == 0x8893 // GL_[ELEMENT_]ARRAY_BUFFER
}

/// The buffer bound to `target` (the binding query of each buffer target).
fn bound(target: u32) -> u32 {
    let q = match target {
        0x8892 => 0x8894, // GL_ARRAY_BUFFER
        0x8893 => 0x8895, // GL_ELEMENT_ARRAY_BUFFER
        0x88eb => 0x88ed, // GL_PIXEL_PACK_BUFFER
        0x88ec => 0x88ef, // GL_PIXEL_UNPACK_BUFFER
        0x8a11 => 0x8a28, // GL_UNIFORM_BUFFER
        0x8c8e => 0x8c8f, // GL_TRANSFORM_FEEDBACK_BUFFER
        t => t,           // GL_COPY_READ/WRITE_BUFFER and the rest bind under their own name
    };
    let mut b = 0;
    if let Some(f) = GL.getiv {
        // SAFETY: an int out.
        unsafe { f(q, &mut b) };
    }
    b as u32
}

#[derive(Clone, Copy, Default)]
struct Shadow {
    group: usize,
    buffer: u32,
    /// The guest copy and its capacity.
    guest: u32,
    cap: u32,
    /// While mapped: the driver's pointer to the mapped range.
    host: usize,
    /// The mapped range's size, and whether the guest flushed any part of it.
    size: u32,
    flushed: bool,
    /// The buffer's size (0: not known), and whether the copy is the buffer's mirror.
    bufsize: u32,
    mirror: bool,
}

impl Shadow {
    fn is(&self, group: usize, buffer: u32) -> bool {
        self.group == group && self.buffer == buffer
    }
}

struct Shadows {
    all: [Shadow; 256],
    /// The slot last made or found, tried before the scan: a (group, buffer) has at most one slot, and the buffer just
    /// mapped is the one flushed and unmapped next (and usually mapped again).
    hint: usize,
}

static G_SHADOWS: LazyLock<Mutex<Shadows>> = LazyLock::new(|| {
    Mutex::new(Shadows {
        all: [Shadow::default(); 256],
        hint: 0,
    })
});

impl Shadows {
    /// The shadow of (group, buffer) with a guest copy (`live`) or a mapping (`!live`).
    fn lookup(&mut self, group: usize, buffer: u32, live: bool) -> Option<usize> {
        let has = |s: &Shadow| s.is(group, buffer) && if live { s.guest != 0 } else { s.host != 0 };
        if has(&self.all[self.hint]) {
            return Some(self.hint);
        }
        let at = self.all.iter().position(has)?;
        self.hint = at;
        Some(at)
    }

    /// The shadow of (group, buffer), made or grown to `size` (a grown one mirrors nothing yet); `None` when there is no
    /// room.
    fn shadow_for(&mut self, group: usize, buffer: u32, size: u32) -> Option<usize> {
        let mut found = self.all[self.hint].is(group, buffer).then_some(self.hint);
        let mut spare = None;
        if found.is_none() {
            for (i, s) in self.all.iter().enumerate() {
                if s.is(group, buffer) {
                    found = Some(i);
                    break;
                }
                if spare.is_none() && s.host == 0 {
                    spare = Some(i); // empty, or an unmapped one to recycle
                }
            }
        }
        if found.is_none()
            && let Some(i) = spare
        {
            m32_free(self.all[i].guest);
            self.all[i] = Shadow {
                group,
                buffer,
                ..Shadow::default()
            };
            found = Some(i);
        }
        let at = found?;
        let s = &mut self.all[at];
        if s.cap < size {
            m32_free(s.guest);
            s.guest = m32_malloc(size);
            s.cap = if s.guest != 0 { size } else { 0 };
            s.mirror = false;
        }
        let ok = s.guest != 0;
        self.hint = at;
        ok.then_some(at)
    }
}

fn shadows() -> MutexGuard<'static, Shadows> {
    lock(&G_SHADOWS)
}

/// # Safety
///
/// `to` a guest block, `from` a host one, both of `n` bytes.
unsafe fn copy_to_guest(to: u32, from: *const u8, n: u32) {
    // SAFETY: per the contract.
    unsafe { core::ptr::copy(from, m32_h(to).cast::<u8>(), n as usize) };
}

/// # Safety
///
/// `cpu` at the map call, `host` what the driver returned; `whole`: the mapping is the whole buffer, of `size` bytes,
/// and the shadow may be (or become) its mirror.
unsafe fn map_common(
    cpu: *mut Cpu,
    target: u32,
    buffer: u32,
    group: usize,
    host: *mut u8,
    size: u32,
    whole: bool,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if host.is_null() {
            return m32_ok(cpu, 0);
        }
        let found = {
            let mut s = shadows();
            s.shadow_for(group, buffer, size.max(1)).map(|at| (at, s.all[at]))
        };
        let Some((at, s)) = found else {
            diag!("ocerz: m32: glMapBuffer: no guest shadow for {size} bytes\n");
            if let Some(f) = GL.unmap {
                f(target);
            }
            return m32_ok(cpu, 0);
        };
        let keep = whole && mirrored(target);
        if !(keep && s.mirror) {
            copy_to_guest(s.guest, host, size);
        }
        let mut all = shadows();
        let e = &mut all.all[at];
        if whole {
            e.bufsize = size;
        }
        e.mirror = keep;
        e.host = host as usize;
        e.size = size;
        e.flushed = false;
        m32_ok(cpu, e.guest)
    }
}

fn hptr(g: u32) -> P {
    // SAFETY: a guest value.
    if g == 0 {
        core::ptr::null_mut()
    } else {
        // SAFETY: any guest word may be asked for.
        unsafe { m32_host(g) }
    }
}

/// `glFlushMappedBufferRange[APPLE](target, offset, size)`: the offset is within the mapped range.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn flush_common(cpu: *mut Cpu, flush: Option<unsafe extern "C" fn(u32, isize, isize)>) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let target = m32_arg(cpu, 0);
        let (off, len) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        let (group, buffer) = (share_group(), bound(target));
        let found = {
            let mut s = shadows();
            s.lookup(group, buffer, false).map(|at| {
                let e = &mut s.all[at];
                let inside = off <= e.size && len <= e.size - off;
                if inside {
                    e.flushed = true;
                }
                (inside, e.host, e.guest)
            })
        };
        if let Some((true, host, guest)) = found {
            core::ptr::copy(
                m32_h(guest + off).cast::<u8>(),
                (host as *mut u8).add(off as usize),
                len as usize,
            );
        }
        if let Some(f) = flush {
            f(target, off as isize, len as isize);
        }
        m32_ok(cpu, 0)
    }
}

/// glShaderSource(shader, count, const GLchar *const *strings, const GLint *lengths): the strings are an array of 4-byte
/// guest pointers (Feral's IndirectX with UseGLSL=1); the lengths are ints either way.  glShaderSourceARB takes a
/// GLhandleARB (a pointer-sized integer on the Mac), zero-extended.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn shader_source(cpu: *mut Cpu, name: &CStr) -> i32 {
    type Source = unsafe extern "C" fn(usize, i32, *const *const c_char, *const i32);
    // SAFETY: per the contract.
    unsafe {
        let f = func::<Source>(host(name));
        let count = m32_arg(cpu, 1) as i32;
        let (strings, lengths) = (m32_arg(cpu, 2), m32_arg(cpu, 3));
        let Some(f) = f.filter(|_| (0..=4096).contains(&count)) else {
            return m32_ok(cpu, 0);
        };
        let host: Vec<*const c_char> = (0..count as u32)
            .map(|i| m32_host(m32_rd(strings + 4 * i)).cast_const().cast())
            .collect();
        let lens = if lengths != 0 {
            m32_h(lengths).cast::<i32>()
        } else {
            core::ptr::null_mut()
        };
        // <dir>: each source as shader-<n>.glsl
        if let Some(dir) = getenv(c"OCERZ_M32_SHADERDUMP") {
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Relaxed);
            let mut path = std::path::PathBuf::from(std::ffi::OsStr::from_bytes(dir.to_bytes()));
            path.push(format!("shader-{n:04}.glsl"));
            if let Ok(mut file) = std::fs::File::create(path) {
                for (i, &s) in host.iter().enumerate() {
                    let len = if lens.is_null() {
                        -1
                    } else {
                        lens.add(i).read_unaligned()
                    };
                    let text = if len >= 0 {
                        core::slice::from_raw_parts(s.cast::<u8>(), len as usize)
                    } else {
                        cstr_bytes(s)
                    };
                    let _ = file.write_all(text);
                }
            }
        }
        f(m32_arg(cpu, 0) as usize, count, host.as_ptr(), lens);
        m32_ok(cpu, 0)
    }
}

/// CGLSetCurrentContext, CGLLockContext, CGLUnlockContext(ctx): Batman's IndirectX brackets every GL call with them (~85%
/// of its render thread's crossings, ~1M a second); straight to the host function, without m32_cross's generic
/// marshalling.  The context is a handle (m32_host).
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn context_call(cpu: *mut Cpu, f: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let r = match func::<unsafe extern "C" fn(P) -> i32>(f) {
            Some(f) => f(m32_host(m32_arg(cpu, 0))) as u32,
            None => 10000, // kCGLBadAttribute
        };
        m32_ok(cpu, r)
    }
}

m32_handlers! {
    // glMapBuffer(target, access)
    fn sp_map_buffer(_vm, cpu) {
        let target = m32_arg(cpu, 0);
        let buffer = bound(target);
        let group = share_group();
        let mut size = if mirrored(target) {
            let mut s = shadows();
            s.lookup(group, buffer, true).map_or(0, |at| s.all[at].bufsize)
        } else {
            0
        };
        if size == 0 {
            let mut q = 0;
            if let Some(f) = GL.buffer_iv {
                f(target, 0x8764, &mut q); // GL_BUFFER_SIZE
            }
            size = q as u32;
        }
        let host = GL.map.map_or(core::ptr::null_mut(), |f| f(target, m32_arg(cpu, 1)));
        map_common(cpu, target, buffer, group, host, size, true)
    }
    // glMapBufferRange(target, offset, length, access): the shadow holds just the range, and mirrors nothing
    fn sp_map_buffer_range(_vm, cpu) {
        let target = m32_arg(cpu, 0);
        let len = m32_arg(cpu, 2);
        let offset = m32_arg(cpu, 1) as i32 as isize;
        let access = m32_arg(cpu, 3);
        let host = GL.map_range.map_or(core::ptr::null_mut(), |f| f(target, offset, len as isize, access));
        map_common(cpu, target, bound(target), share_group(), host, len, false)
    }

    // glBufferData(target, size, data, usage): the buffer's new size; without data its contents are undefined, which any
    // shadow mirrors, and with data the shadow takes them too
    fn sp_buffer_data(_vm, cpu) {
        let target = m32_arg(cpu, 0);
        let size = m32_arg(cpu, 1) as i32;
        let data = m32_arg(cpu, 2);
        if let Some(f) = GL.buffer_data {
            f(target, size as isize, hptr(data), m32_arg(cpu, 3));
        }
        if mirrored(target) {
            let (group, buffer) = (share_group(), bound(target));
            let mut all = shadows();
            if let Some(at) = all.lookup(group, buffer, true) {
                let e = &mut all.all[at];
                e.bufsize = size.max(0) as u32;
                if data == 0 {
                    e.mirror = true; // undefined contents: whatever the shadow holds will do
                } else if size > 0 && e.cap >= size as u32 {
                    copy_to_guest(e.guest, hptr(data).cast(), size as u32);
                    e.mirror = true;
                } else {
                    e.mirror = false;
                }
            }
        }
        m32_ok(cpu, 0)
    }
    // glBufferSubData(target, offset, size, data): written into the mirror too
    fn sp_buffer_sub_data(_vm, cpu) {
        let target = m32_arg(cpu, 0);
        let (off, size) = (m32_arg(cpu, 1) as i32, m32_arg(cpu, 2) as i32);
        let data = m32_arg(cpu, 3);
        if let Some(f) = GL.buffer_sub_data {
            f(target, off as isize, size as isize, hptr(data));
        }
        if mirrored(target) {
            let (group, buffer) = (share_group(), bound(target));
            let mut all = shadows();
            if let Some(at) = all.lookup(group, buffer, true).filter(|&at| all.all[at].mirror) {
                let e = &mut all.all[at];
                if data != 0 && off >= 0 && size >= 0 && u64::from(off as u32) + u64::from(size as u32) <= e.cap.into() {
                    copy_to_guest(e.guest + off as u32, hptr(data).cast(), size as u32);
                } else {
                    e.mirror = false;
                }
            }
        }
        m32_ok(cpu, 0)
    }
    // glDeleteBuffers(n, buffers): their shadows go, so a name made again starts with none
    fn sp_delete_buffers(_vm, cpu) {
        let n = m32_arg(cpu, 0) as i32;
        let names = m32_arg(cpu, 1);
        let group = share_group();
        let count = if names != 0 { n.max(0) as u32 } else { 0 };
        {
            let mut all = shadows();
            for i in 0..count {
                if let Some(at) = all.lookup(group, m32_rd(names + 4 * i), true) {
                    m32_free(all.all[at].guest);
                    all.all[at] = Shadow::default();
                }
            }
        }
        for i in 0..count.min(65536) {
            unbind_deleted(m32_rd(names + 4 * i));
        }
        if let Some(f) = GL.delete_buffers.filter(|_| n >= 0) {
            f(n, if names != 0 { m32_h(names).cast() } else { core::ptr::null() });
        }
        m32_ok(cpu, 0)
    }
    fn sp_flush_mapped_range_apple(_vm, cpu) {
        flush_common(cpu, GL.flush_apple)
    }
    fn sp_flush_mapped_range(_vm, cpu) {
        flush_common(cpu, GL.flush_range)
    }
    // glUnmapBuffer(target)
    fn sp_unmap_buffer(_vm, cpu) {
        let target = m32_arg(cpu, 0);
        let (group, buffer) = (share_group(), bound(target));
        let mapped = {
            let mut s = shadows();
            s.lookup(group, buffer, false).map(|at| {
                let e = &mut s.all[at];
                let out = (!e.flushed).then_some((e.host, e.guest, e.size));
                e.host = 0;
                out
            })
        };
        if let Some(Some((host, guest, size))) = mapped {
            core::ptr::copy(m32_h(guest).cast::<u8>(), host as *mut u8, size as usize);
        }
        let r = GL.unmap.map_or(0, |f| f(target));
        m32_ok(cpu, r.into())
    }

    // CGLSetParameter(ctx, param, const GLint *values): passed through; the swap interval (kCGLCPSwapInterval, 222) the
    // game asks for is logged once, and OCERZ_M32_SWAPINTERVAL=<n> replaces it (vsync quantizes a frame to 60/n fps)
    fn sp_set_parameter(_vm, cpu) {
        type Set = unsafe extern "C" fn(P, i32, *const i32) -> i32;
        let f = func::<Set>(host(c"CGLSetParameter"));
        let param = m32_arg(cpu, 1) as i32;
        let vals = m32_arg(cpu, 2);
        let mut local = [0i32; 4];
        let mut v = if vals != 0 { m32_h(vals).cast::<i32>().cast_const() } else { core::ptr::null() };
        if param == 222 && !v.is_null() {
            static LOGGED: AtomicBool = AtomicBool::new(false);
            let o = getenv(c"OCERZ_M32_SWAPINTERVAL");
            if !LOGGED.swap(true, Relaxed) {
                let text = o.map(CStr::to_string_lossy);
                let (using, o) = text.as_deref().map_or(("", ""), |t| (", using ", t));
                diag!("ocerz: m32: swap interval {} requested{using}{o}\n", v.read_unaligned());
            }
            if let Some(o) = o {
                local[0] = atoi(o);
                v = local.as_ptr();
            }
        }
        let r = f.map_or(10000, |f| f(m32_host(m32_arg(cpu, 0)), param, v) as u32); // kCGLBadAttribute
        m32_ok(cpu, r)
    }

    fn sp_shader_source(_vm, cpu) {
        shader_source(cpu, c"glShaderSource")
    }
    fn sp_shader_source_arb(_vm, cpu) {
        shader_source(cpu, c"glShaderSourceARB")
    }

    fn sp_set_current_context(_vm, cpu) {
        context_call(cpu, cached!(usize, host(c"CGLSetCurrentContext")))
    }
    fn sp_lock_context(_vm, cpu) {
        context_call(cpu, cached!(usize, host(c"CGLLockContext")))
    }
    fn sp_unlock_context(_vm, cpu) {
        context_call(cpu, cached!(usize, host(c"CGLUnlockContext")))
    }

    // glutInit(int *argcp, char **argv): GLUT reads the whole argument vector and takes its own options out of it, and
    // the guest's vector holds 4-byte pointers; crossed, GLUT read argv[0] alone right.  The host gets a vector of its
    // own, and the guest's count and vector come back without what GLUT took.
    fn sp_glut_init(_vm, cpu) {
        let init = cached!(usize, {
            let lib = c"/System/Library/Frameworks/GLUT.framework/Versions/A/GLUT";
            crate::bridge::bridge_host_symbol(lib.as_ptr(), c"glutInit".as_ptr()) as usize
        });
        let (pargc, argv) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let mut argc = if pargc != 0 { m32_rd(pargc) as i32 } else { 0 };
        if !(0..=4096).contains(&argc) || argv == 0 {
            argc = 0;
        }
        let was = argc;
        let mut hv: Vec<*mut c_char> = (0..argc as u32)
            .map(|i| {
                let a = m32_rd(argv + 4 * i);
                if a != 0 { m32_h(a).cast() } else { core::ptr::null_mut() }
            })
            .collect();
        hv.push(core::ptr::null_mut());
        if let Some(init) = func::<unsafe extern "C" fn(*mut i32, *mut *mut c_char)>(init) {
            init(&mut argc, hv.as_mut_ptr());
        }
        for i in 0..argc.min(was).max(0) {
            m32_wr(argv + 4 * i as u32, m32_handle(hv[i as usize].cast()));
        }
        if argc < was {
            m32_wr(argv + 4 * argc as u32, 0);
        }
        if pargc != 0 {
            m32_wr(pargc, argc as u32);
        }
        m32_ret(cpu, 0, 0, 0);
        STEP_OK as i32
    }
}

/// C `const M32SpecialEntry[] m32_gl_specials`.
pub static M32_GL_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_glutInit" => sp_glut_init,
    c"_CGLSetCurrentContext" => sp_set_current_context, c"_CGLLockContext" => sp_lock_context,
    c"_CGLUnlockContext" => sp_unlock_context,
    c"_CGLSetParameter" => sp_set_parameter,
    c"_glShaderSource" => sp_shader_source, c"_glShaderSourceARB" => sp_shader_source_arb,
    c"_glMapBuffer" => sp_map_buffer, c"_glMapBufferARB" => sp_map_buffer,
    c"_glMapBufferRange" => sp_map_buffer_range,
    c"_glFlushMappedBufferRange" => sp_flush_mapped_range,
    c"_glFlushMappedBufferRangeAPPLE" => sp_flush_mapped_range_apple,
    c"_glUnmapBuffer" => sp_unmap_buffer, c"_glUnmapBufferARB" => sp_unmap_buffer,
    c"_glBufferData" => sp_buffer_data, c"_glBufferDataARB" => sp_buffer_data,
    c"_glBufferSubData" => sp_buffer_sub_data, c"_glBufferSubDataARB" => sp_buffer_sub_data,
    c"_glDeleteBuffers" => sp_delete_buffers, c"_glDeleteBuffersARB" => sp_delete_buffers,
};
