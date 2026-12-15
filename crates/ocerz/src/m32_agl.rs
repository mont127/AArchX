//! AGL, Carbon's OpenGL, for i386 guests (include/ocerz/m32.h).  Apple silicon still exports AGL and it still works:
//! a context set on a compositing window with aglSetWindowRef draws there (a native probe cleared one and read the
//! color back).  No SDK has AGL's headers any more, so these specials keep agl.h's documented signatures and call the
//! host's AGL:
//!
//!   objects    pixel formats, contexts and renderer infos are guest handles of the host's
//!   devices    AGL's GDHandles are QuickDraw's, which m32 makes in guest memory (src/m32_qd.c): a list of them
//!              chooses among every display, as no list does
//!   drawables  an AGLDrawable is a QuickDraw port.  64-bit AGL has no ports (aglSetDrawable refuses every one), so a
//!              window's port is set as its window with aglSetWindowRef, a GWorld's as its pixels with
//!              aglSetOffScreen, and NULL detaches the context; aglGetDrawable answers the port that was set
//!   parameters aglSetInteger's AGL_CLIP_REGION is a RgnHandle, the rest are GLint arrays, read and written as many
//!              as each parameter has
//!
//! GLboolean results are a byte in AL.  ponytail: pbuffers and aglUseFont are not provided.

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

// TODO(port): C function-like macro `RET` at src/m32_agl.c:27

// TODO(port): C function-like macro `A` at src/m32_agl.c:28

// TODO(port): C function-like macro `H` at src/m32_agl.c:29

/// C `AGL_SWAP_RECT` (src/m32_agl.c).
const AGL_SWAP_RECT: i64 = 200;

/// C `AGL_BUFFER_RECT` (src/m32_agl.c).
const AGL_BUFFER_RECT: i64 = 202;

/// C `AGL_CLIP_REGION` (src/m32_agl.c).
const AGL_CLIP_REGION: i64 = 254;

/// C `AGL_SURFACE_BACKING_SIZE` (src/m32_agl.c).
const AGL_SURFACE_BACKING_SIZE: i64 = 304;

/// C `AGL_BAD_DRAWABLE` (src/m32_agl.c).
const AGL_BAD_DRAWABLE: i64 = 10006;

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_agl.c:35:8)` (m32_agl.c:35).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AglT {
    pub choose: Option<unsafe extern "C" fn(*const c_void, i32, *const i32) -> *mut c_void>,
    pub create_pixel_format: Option<unsafe extern "C" fn(*const i32) -> *mut c_void>,
    pub destroy_pixel_format: Option<unsafe extern "C" fn(*mut c_void)>,
    pub next_pixel_format: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub describe_pixel_format: Option<unsafe extern "C" fn(*mut c_void, i32, *mut i32) -> u8>,
    pub query_renderer_info: Option<unsafe extern "C" fn(*const c_void, i32) -> *mut c_void>,
    pub destroy_renderer_info: Option<unsafe extern "C" fn(*mut c_void)>,
    pub next_renderer_info: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub describe_renderer: Option<unsafe extern "C" fn(*mut c_void, i32, *mut i32) -> u8>,
    pub create_context: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void>,
    pub destroy_context: Option<unsafe extern "C" fn(*mut c_void) -> u8>,
    pub copy_context: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, u32) -> u8>,
    pub update_context: Option<unsafe extern "C" fn(*mut c_void) -> u8>,
    pub set_current: Option<unsafe extern "C" fn(*mut c_void) -> u8>,
    pub get_current: Option<unsafe extern "C" fn() -> *mut c_void>,
    pub set_window_ref: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> u8>,
    pub get_window_ref: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub set_hiview_ref: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> u8>,
    pub get_hiview_ref: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub set_off_screen: Option<unsafe extern "C" fn(*mut c_void, i32, i32, i32, *mut c_void) -> u8>,
    pub set_full_screen: Option<unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32) -> u8>,
    pub set_virtual_screen: Option<unsafe extern "C" fn(*mut c_void, i32) -> u8>,
    pub get_virtual_screen: Option<unsafe extern "C" fn(*mut c_void) -> i32>,
    pub get_version: Option<unsafe extern "C" fn(*mut i32, *mut i32)>,
    pub configure: Option<unsafe extern "C" fn(u32, u32) -> u8>,
    pub swap_buffers: Option<unsafe extern "C" fn(*mut c_void)>,
    pub enable: Option<unsafe extern "C" fn(*mut c_void, u32) -> u8>,
    pub disable: Option<unsafe extern "C" fn(*mut c_void, u32) -> u8>,
    pub is_enabled: Option<unsafe extern "C" fn(*mut c_void, u32) -> u8>,
    pub set_integer: Option<unsafe extern "C" fn(*mut c_void, u32, *const i32) -> u8>,
    pub get_integer: Option<unsafe extern "C" fn(*mut c_void, u32, *mut i32) -> u8>,
    pub get_error: Option<unsafe extern "C" fn() -> u32>,
    pub error_string: Option<unsafe extern "C" fn(u32) -> *const c_char>,
    pub reset_library: Option<unsafe extern "C" fn()>,
    pub get_cgl_context: Option<unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> u8>,
    pub get_cgl_pixel_format: Option<unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> u8>,
}

const _: () = {
    assert!(core::mem::offset_of!(AglT, choose) == 0);
    assert!(core::mem::offset_of!(AglT, create_pixel_format) == 8);
    assert!(core::mem::offset_of!(AglT, destroy_pixel_format) == 16);
    assert!(core::mem::offset_of!(AglT, next_pixel_format) == 24);
    assert!(core::mem::offset_of!(AglT, describe_pixel_format) == 32);
    assert!(core::mem::offset_of!(AglT, query_renderer_info) == 40);
    assert!(core::mem::offset_of!(AglT, destroy_renderer_info) == 48);
    assert!(core::mem::offset_of!(AglT, next_renderer_info) == 56);
    assert!(core::mem::offset_of!(AglT, describe_renderer) == 64);
    assert!(core::mem::offset_of!(AglT, create_context) == 72);
    assert!(core::mem::offset_of!(AglT, destroy_context) == 80);
    assert!(core::mem::offset_of!(AglT, copy_context) == 88);
    assert!(core::mem::offset_of!(AglT, update_context) == 96);
    assert!(core::mem::offset_of!(AglT, set_current) == 104);
    assert!(core::mem::offset_of!(AglT, get_current) == 112);
    assert!(core::mem::offset_of!(AglT, set_window_ref) == 120);
    assert!(core::mem::offset_of!(AglT, get_window_ref) == 128);
    assert!(core::mem::offset_of!(AglT, set_hiview_ref) == 136);
    assert!(core::mem::offset_of!(AglT, get_hiview_ref) == 144);
    assert!(core::mem::offset_of!(AglT, set_off_screen) == 152);
    assert!(core::mem::offset_of!(AglT, set_full_screen) == 160);
    assert!(core::mem::offset_of!(AglT, set_virtual_screen) == 168);
    assert!(core::mem::offset_of!(AglT, get_virtual_screen) == 176);
    assert!(core::mem::offset_of!(AglT, get_version) == 184);
    assert!(core::mem::offset_of!(AglT, configure) == 192);
    assert!(core::mem::offset_of!(AglT, swap_buffers) == 200);
    assert!(core::mem::offset_of!(AglT, enable) == 208);
    assert!(core::mem::offset_of!(AglT, disable) == 216);
    assert!(core::mem::offset_of!(AglT, is_enabled) == 224);
    assert!(core::mem::offset_of!(AglT, set_integer) == 232);
    assert!(core::mem::offset_of!(AglT, get_integer) == 240);
    assert!(core::mem::offset_of!(AglT, get_error) == 248);
    assert!(core::mem::offset_of!(AglT, error_string) == 256);
    assert!(core::mem::offset_of!(AglT, reset_library) == 264);
    assert!(core::mem::offset_of!(AglT, get_cgl_context) == 272);
    assert!(core::mem::offset_of!(AglT, get_cgl_pixel_format) == 280);
    assert!(core::mem::size_of::<AglT>() == 288);
    assert!(core::mem::align_of::<AglT>() == 8);
};

impl Default for AglT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_agl.c:35:8) agl` (src/m32_agl.c:72).
static AGL: crate::util::RacyCell<AglT> =
    // SAFETY: all-zero bytes are a valid `AglT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_agl.c:74
/// C `static pthread_once_t g_once` (src/m32_agl.c:74).
static G_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ok` (src/m32_agl.c:75).
static G_OK: AtomicI32 = AtomicI32::new(0);

/// Port of C `load` (src/m32_agl.c:76).
fn load() {
    todo!("port load")
}

// TODO(port): C macro L = ( field , name ) ok &= ( * ( void * * ) & agl . field = h ? dlsym ( h , name ) : NULL ) != NULL (src/m32_agl.c:80)

/// Port of C `ready` (src/m32_agl.c:101).
fn ready() -> i32 {
    todo!("port ready")
}

/// Port of C `attribs` (src/m32_agl.c:104).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn attribs(g: u32, buf: *mut i32, n: i32) -> *const i32 {
    todo!("port attribs")
}

/// Port of C `agl_ChoosePixelFormat` (src/m32_agl.c:117).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_choose_pixel_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_ChoosePixelFormat")
}

/// Port of C `agl_CreatePixelFormat` (src/m32_agl.c:123).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_create_pixel_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_CreatePixelFormat")
}

/// Port of C `agl_DestroyPixelFormat` (src/m32_agl.c:129).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_destroy_pixel_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_DestroyPixelFormat")
}

/// Port of C `agl_NextPixelFormat` (src/m32_agl.c:130).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_next_pixel_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_NextPixelFormat")
}

/// Port of C `agl_DescribePixelFormat` (src/m32_agl.c:131).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_describe_pixel_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_DescribePixelFormat")
}

/// Port of C `agl_QueryRendererInfo` (src/m32_agl.c:140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_query_renderer_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_QueryRendererInfo")
}

/// Port of C `agl_DestroyRendererInfo` (src/m32_agl.c:141).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_destroy_renderer_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_DestroyRendererInfo")
}

/// Port of C `agl_NextRendererInfo` (src/m32_agl.c:142).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_next_renderer_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_NextRendererInfo")
}

/// Port of C `agl_DescribeRenderer` (src/m32_agl.c:143).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_describe_renderer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_DescribeRenderer")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_agl.c:156:8)` (m32_agl.c:156).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GDrawablesT {
    pub ctx: *mut c_void,
    pub port: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(GDrawablesT, ctx) == 0);
    assert!(core::mem::offset_of!(GDrawablesT, port) == 8);
    assert!(core::mem::size_of::<GDrawablesT>() == 16);
    assert!(core::mem::align_of::<GDrawablesT>() == 8);
};

impl Default for GDrawablesT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_agl.c:156:8)[64] g_drawables` (src/m32_agl.c:156).
static G_DRAWABLES: crate::util::RacyCell<[GDrawablesT; 64]> =
    // SAFETY: all-zero bytes are a valid `[GDrawablesT; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_agl.c:157
/// C `static pthread_mutex_t g_lock` (src/m32_agl.c:157).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `remember` (src/m32_agl.c:159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn remember(ctx: *mut c_void, port: u32) {
    todo!("port remember")
}

/// Port of C `drawable_of` (src/m32_agl.c:176).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn drawable_of(ctx: *mut c_void) -> u32 {
    todo!("port drawable_of")
}

/// Port of C `agl_CreateContext` (src/m32_agl.c:187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_create_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_CreateContext")
}

/// Port of C `agl_DestroyContext` (src/m32_agl.c:188).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_destroy_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_DestroyContext")
}

/// Port of C `agl_CopyContext` (src/m32_agl.c:196).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_copy_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_CopyContext")
}

/// Port of C `agl_UpdateContext` (src/m32_agl.c:197).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_update_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_UpdateContext")
}

/// Port of C `agl_SetCurrentContext` (src/m32_agl.c:198).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_set_current_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SetCurrentContext")
}

/// Port of C `agl_GetCurrentContext` (src/m32_agl.c:199).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_current_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetCurrentContext")
}

/// Port of C `agl_SetDrawable` (src/m32_agl.c:202).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_set_drawable(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SetDrawable")
}

/// Port of C `agl_GetDrawable` (src/m32_agl.c:226).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_drawable(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetDrawable")
}

/// Port of C `agl_SetOffScreen` (src/m32_agl.c:227).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_set_off_screen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SetOffScreen")
}

/// Port of C `agl_SetFullScreen` (src/m32_agl.c:232).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_set_full_screen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SetFullScreen")
}

/// Port of C `agl_SetWindowRef` (src/m32_agl.c:237).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_set_window_ref(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SetWindowRef")
}

/// Port of C `agl_GetWindowRef` (src/m32_agl.c:238).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_window_ref(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetWindowRef")
}

/// Port of C `agl_SetHIViewRef` (src/m32_agl.c:239).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_set_hiview_ref(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SetHIViewRef")
}

/// Port of C `agl_GetHIViewRef` (src/m32_agl.c:240).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_hiview_ref(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetHIViewRef")
}

/// Port of C `agl_SetVirtualScreen` (src/m32_agl.c:241).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_set_virtual_screen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SetVirtualScreen")
}

/// Port of C `agl_GetVirtualScreen` (src/m32_agl.c:242).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_virtual_screen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetVirtualScreen")
}

/// Port of C `agl_SwapBuffers` (src/m32_agl.c:243).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_swap_buffers(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SwapBuffers")
}

/// Port of C `agl_Enable` (src/m32_agl.c:247).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_enable(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_Enable")
}

/// Port of C `agl_Disable` (src/m32_agl.c:248).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_disable(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_Disable")
}

/// Port of C `agl_IsEnabled` (src/m32_agl.c:249).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_is_enabled(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_IsEnabled")
}

/// Port of C `count_of` (src/m32_agl.c:252).
fn count_of(pname: u32) -> i32 {
    todo!("port count_of")
}

/// Port of C `agl_SetInteger` (src/m32_agl.c:257).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_set_integer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_SetInteger")
}

/// Port of C `agl_GetInteger` (src/m32_agl.c:271).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_integer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetInteger")
}

/// Port of C `agl_Configure` (src/m32_agl.c:283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_configure(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_Configure")
}

/// Port of C `agl_ResetLibrary` (src/m32_agl.c:284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_reset_library(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_ResetLibrary")
}

/// Port of C `agl_GetVersion` (src/m32_agl.c:285).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_version(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetVersion")
}

/// Port of C `agl_GetError` (src/m32_agl.c:297).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_error(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetError")
}

/// Port of C `agl_ErrorString` (src/m32_agl.c:298).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_error_string(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_ErrorString")
}

/// Port of C `agl_GetCGLContext` (src/m32_agl.c:313).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_cglcontext(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetCGLContext")
}

/// Port of C `agl_GetCGLPixelFormat` (src/m32_agl.c:322).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn agl_get_cglpixel_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port agl_GetCGLPixelFormat")
}

/// C `const M32SpecialEntry[39] m32_agl_specials`.
pub static M32_AGL_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
