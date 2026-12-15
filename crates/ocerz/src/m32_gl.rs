//! Mapped OpenGL buffers for i386 guests (include/ocerz/m32.h).
//!
//! glMapBuffer hands back driver memory far outside the guest's 4 GB window, so a guest could never write its vertices
//! there (handed a handle instead, the writes went nowhere and every 3D draw came out empty).  A mapping gets a shadow
//! in the guest heap instead: flushed ranges (glFlushMappedBufferRange[APPLE]) are copied out as they are flushed, and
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

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cpu::Cpu;
use crate::vm::Vm;

/// C `GL_LIB` (src/m32_gl.c:30).
const GL_LIB: &core::ffi::CStr = c"/System/Library/Frameworks/OpenGL.framework/Versions/A/OpenGL";

/// C `Shadow` (m32_gl.c:32).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Shadow {
    pub group: *mut c_void,
    pub buffer: u32,
    pub guest: u32,
    pub cap: u32,
    pub host: *mut u8,
    pub size: u32,
    pub flushed: u32,
    pub bufsize: u32,
    pub mirror: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Shadow, group) == 0);
    assert!(core::mem::offset_of!(Shadow, buffer) == 8);
    assert!(core::mem::offset_of!(Shadow, guest) == 12);
    assert!(core::mem::offset_of!(Shadow, cap) == 16);
    assert!(core::mem::offset_of!(Shadow, host) == 24);
    assert!(core::mem::offset_of!(Shadow, size) == 32);
    assert!(core::mem::offset_of!(Shadow, flushed) == 36);
    assert!(core::mem::offset_of!(Shadow, bufsize) == 40);
    assert!(core::mem::offset_of!(Shadow, mirror) == 44);
    assert!(core::mem::size_of::<Shadow>() == 48);
    assert!(core::mem::align_of::<Shadow>() == 8);
};

impl Default for Shadow {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Shadow[256] g_shadows` (src/m32_gl.c:39).
static G_SHADOWS: crate::util::RacyCell<[Shadow; 256]> =
    // SAFETY: all-zero bytes are a valid `[Shadow; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_gl.c:40
/// C `static pthread_mutex_t g_lock` (src/m32_gl.c:40).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_gl.c:42:8)` (m32_gl.c:42).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GlT {
    pub current: Option<unsafe extern "C" fn() -> *mut c_void>,
    pub share_group: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub buffer_data: Option<unsafe extern "C" fn(u32, isize, *const c_void, u32)>,
    pub buffer_sub_data: Option<unsafe extern "C" fn(u32, isize, isize, *const c_void)>,
    pub delete_buffers: Option<unsafe extern "C" fn(i32, *const u32)>,
    pub getiv: Option<unsafe extern "C" fn(u32, *mut i32)>,
    pub buffer_iv: Option<unsafe extern "C" fn(u32, u32, *mut i32)>,
    pub map: Option<unsafe extern "C" fn(u32, u32) -> *mut c_void>,
    pub map_range: Option<unsafe extern "C" fn(u32, isize, isize, u32) -> *mut c_void>,
    pub unmap: Option<unsafe extern "C" fn(u32) -> u8>,
    pub flush_apple: Option<unsafe extern "C" fn(u32, isize, isize)>,
    pub flush_range: Option<unsafe extern "C" fn(u32, isize, isize)>,
}

const _: () = {
    assert!(core::mem::offset_of!(GlT, current) == 0);
    assert!(core::mem::offset_of!(GlT, share_group) == 8);
    assert!(core::mem::offset_of!(GlT, buffer_data) == 16);
    assert!(core::mem::offset_of!(GlT, buffer_sub_data) == 24);
    assert!(core::mem::offset_of!(GlT, delete_buffers) == 32);
    assert!(core::mem::offset_of!(GlT, getiv) == 40);
    assert!(core::mem::offset_of!(GlT, buffer_iv) == 48);
    assert!(core::mem::offset_of!(GlT, map) == 56);
    assert!(core::mem::offset_of!(GlT, map_range) == 64);
    assert!(core::mem::offset_of!(GlT, unmap) == 72);
    assert!(core::mem::offset_of!(GlT, flush_apple) == 80);
    assert!(core::mem::offset_of!(GlT, flush_range) == 88);
    assert!(core::mem::size_of::<GlT>() == 96);
    assert!(core::mem::align_of::<GlT>() == 8);
};

impl Default for GlT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_gl.c:42:8) gl` (src/m32_gl.c:55).
static GL: crate::util::RacyCell<GlT> =
    // SAFETY: all-zero bytes are a valid `GlT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `gl_init` (src/m32_gl.c:57).
fn gl_init() {
    todo!("port gl_init")
}

/// C `Binds` (m32_gl.c:87).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Binds {
    pub ctx: *mut c_void,
    pub array: u32,
    pub element: u32,
    pub vao: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Binds, ctx) == 0);
    assert!(core::mem::offset_of!(Binds, array) == 8);
    assert!(core::mem::offset_of!(Binds, element) == 12);
    assert!(core::mem::offset_of!(Binds, vao) == 16);
    assert!(core::mem::size_of::<Binds>() == 24);
    assert!(core::mem::align_of::<Binds>() == 8);
};

impl Default for Binds {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Binds[64] g_binds` (src/m32_gl.c:88).
static G_BINDS: crate::util::RacyCell<[Binds; 64]> =
    // SAFETY: all-zero bytes are a valid `[Binds; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_gl.c:89
/// C `static pthread_mutex_t g_bind_lock` (src/m32_gl.c:89).
static G_BIND_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

thread_local! {
    /// C `static __thread Binds * t_binds` (src/m32_gl.c:90).
    static T_BINDS: core::cell::Cell<*mut Binds> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

/// Port of C `binds` (src/m32_gl.c:92).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn binds() -> *mut Binds {
    todo!("port binds")
}

/// Port of C `m32_gl_ptr_kind` (src/m32_gl.c:113).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_gl_ptr_kind(name: *const c_char) -> i32 {
    todo!("port m32_gl_ptr_kind")
}

/// Port of C `m32_gl_ptr` (src/m32_gl.c:137).
pub fn m32_gl_ptr(kind: i32, g: u32) -> u64 {
    todo!("port m32_gl_ptr")
}

/// Port of C `m32_gl_bound` (src/m32_gl.c:144).
pub fn m32_gl_bound(kind: i32, target: u32, buffer: u32) {
    todo!("port m32_gl_bound")
}

/// Port of C `unbind_deleted` (src/m32_gl.c:157).
fn unbind_deleted(buffer: u32) {
    todo!("port unbind_deleted")
}

/// Port of C `share_group` (src/m32_gl.c:167).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn share_group() -> *mut c_void {
    todo!("port share_group")
}

/// Port of C `mirrored` (src/m32_gl.c:175).
fn mirrored(target: u32) -> i32 {
    todo!("port mirrored")
}

/// Port of C `bound` (src/m32_gl.c:178).
fn bound(target: u32) -> u32 {
    todo!("port bound")
}

/// C `static int g_hint` (src/m32_gl.c:198).
static G_HINT: AtomicI32 = AtomicI32::new(0);

/// Port of C `is` (src/m32_gl.c:200).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn is(s: *const Shadow, group: *mut c_void, buffer: u32) -> i32 {
    todo!("port is")
}

/// Port of C `has` (src/m32_gl.c:203).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn has(s: *const Shadow, group: *mut c_void, buffer: u32, live: i32) -> i32 {
    todo!("port has")
}

/// Port of C `lookup` (src/m32_gl.c:208).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn lookup(group: *mut c_void, buffer: u32, live: i32) -> *mut Shadow {
    todo!("port lookup")
}

/// Port of C `find` (src/m32_gl.c:222).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find(group: *mut c_void, buffer: u32) -> *mut Shadow {
    todo!("port find")
}

/// Port of C `shadow_for` (src/m32_gl.c:225).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn shadow_for(group: *mut c_void, buffer: u32, size: u32) -> *mut Shadow {
    todo!("port shadow_for")
}

/// Port of C `mapped` (src/m32_gl.c:255).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mapped(target: u32) -> *mut Shadow {
    todo!("port mapped")
}

// TODO(port): C function-like macro `RET` at src/m32_gl.c:257

/// Port of C `map_common` (src/m32_gl.c:260).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_common(
    cpu: *mut Cpu,
    target: u32,
    buffer: u32,
    group: *mut c_void,
    host: *mut u8,
    size: u32,
    whole: i32,
) -> i32 {
    todo!("port map_common")
}

/// Port of C `sp_glMapBuffer` (src/m32_gl.c:284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_map_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glMapBuffer")
}

/// Port of C `sp_glMapBufferRange` (src/m32_gl.c:303).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_map_buffer_range(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glMapBufferRange")
}

/// Port of C `sp_glBufferData` (src/m32_gl.c:314).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_buffer_data(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glBufferData")
}

/// Port of C `sp_glBufferSubData` (src/m32_gl.c:341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_buffer_sub_data(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glBufferSubData")
}

/// Port of C `sp_glDeleteBuffers` (src/m32_gl.c:365).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_delete_buffers(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glDeleteBuffers")
}

/// Port of C `flush_common` (src/m32_gl.c:388).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn flush_common(cpu: *mut Cpu, flush: Option<unsafe extern "C" fn(u32, isize, isize)>) -> i32 {
    todo!("port flush_common")
}

/// Port of C `sp_glFlushMappedBufferRangeAPPLE` (src/m32_gl.c:402).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_flush_mapped_buffer_range_apple(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glFlushMappedBufferRangeAPPLE")
}

/// Port of C `sp_glFlushMappedBufferRange` (src/m32_gl.c:403).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_flush_mapped_buffer_range(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glFlushMappedBufferRange")
}

/// Port of C `sp_glUnmapBuffer` (src/m32_gl.c:405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_unmap_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glUnmapBuffer")
}

/// Port of C `sp_CGLSetParameter` (src/m32_gl.c:420).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cglset_parameter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGLSetParameter")
}

/// Port of C `shader_source` (src/m32_gl.c:444).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn shader_source(cpu: *mut Cpu, name: *const c_char) -> i32 {
    todo!("port shader_source")
}

/// Port of C `sp_glShaderSource` (src/m32_gl.c:474).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_shader_source(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glShaderSource")
}

/// Port of C `sp_glShaderSourceARB` (src/m32_gl.c:475).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_gl_shader_source_arb(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glShaderSourceARB")
}

// TODO(port): C function-like macro `CGL_CTX_CALL` at src/m32_gl.c:480

/// Port of C `sp_CGLSetCurrentContext` (src/m32_gl.c:488).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cglset_current_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGLSetCurrentContext")
}

/// Port of C `sp_CGLLockContext` (src/m32_gl.c:489).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgllock_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGLLockContext")
}

/// Port of C `sp_CGLUnlockContext` (src/m32_gl.c:490).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cglunlock_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGLUnlockContext")
}

/// Port of C `sp_glutInit` (src/m32_gl.c:495).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_glut_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_glutInit")
}

/// C `const M32SpecialEntry[21] m32_gl_specials`.
pub static M32_GL_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
