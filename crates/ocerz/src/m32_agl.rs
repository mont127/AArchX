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

use crate::cpu::Cpu;
use crate::diag;
use crate::m32::{M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_handle::{m32_cstring, m32_handle, m32_host};
use crate::types::diag_write;
use crate::{m32_handlers, m32_table};
use core::ffi::{c_char, c_int, c_void};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

const AGL_SWAP_RECT: u32 = 200;
const AGL_BUFFER_RECT: u32 = 202;
const AGL_CLIP_REGION: u32 = 254;
const AGL_SURFACE_BACKING_SIZE: u32 = 304;

type P = *mut c_void;

macro_rules! agl {
    ($($field:ident: $ty:ty = $name:literal;)*) => {
        struct Agl {
            $($field: $ty,)*
        }

        /// The host's AGL, `None` when it is missing a function.
        static AGL: LazyLock<Option<Agl>> = LazyLock::new(|| {
            // SAFETY: a fixed path and C strings; each symbol is AGL's function of that type.
            let a = unsafe {
                let h = libc::dlopen(
                    c"/System/Library/Frameworks/AGL.framework/AGL".as_ptr(),
                    libc::RTLD_LAZY | libc::RTLD_LOCAL,
                );
                if h.is_null() {
                    None
                } else {
                    (|| Some(Agl {
                        $($field: {
                            let f = libc::dlsym(h, $name.as_ptr());
                            if f.is_null() {
                                return None;
                            }
                            core::mem::transmute::<P, $ty>(f)
                        },)*
                    }))()
                }
            };
            if a.is_none() {
                diag!("ocerz: m32: AGL: the host's AGL is missing a function\n");
            }
            a
        });
    };
}

agl! {
    choose: unsafe extern "C" fn(P, c_int, *const c_int) -> P = c"aglChoosePixelFormat";
    create_pixel_format: unsafe extern "C" fn(*const c_int) -> P = c"aglCreatePixelFormat";
    destroy_pixel_format: unsafe extern "C" fn(P) = c"aglDestroyPixelFormat";
    next_pixel_format: unsafe extern "C" fn(P) -> P = c"aglNextPixelFormat";
    describe_pixel_format: unsafe extern "C" fn(P, c_int, *mut c_int) -> u8 = c"aglDescribePixelFormat";
    query_renderer_info: unsafe extern "C" fn(P, c_int) -> P = c"aglQueryRendererInfo";
    destroy_renderer_info: unsafe extern "C" fn(P) = c"aglDestroyRendererInfo";
    next_renderer_info: unsafe extern "C" fn(P) -> P = c"aglNextRendererInfo";
    describe_renderer: unsafe extern "C" fn(P, c_int, *mut c_int) -> u8 = c"aglDescribeRenderer";
    create_context: unsafe extern "C" fn(P, P) -> P = c"aglCreateContext";
    destroy_context: unsafe extern "C" fn(P) -> u8 = c"aglDestroyContext";
    copy_context: unsafe extern "C" fn(P, P, u32) -> u8 = c"aglCopyContext";
    update_context: unsafe extern "C" fn(P) -> u8 = c"aglUpdateContext";
    set_current: unsafe extern "C" fn(P) -> u8 = c"aglSetCurrentContext";
    get_current: unsafe extern "C" fn() -> P = c"aglGetCurrentContext";
    set_window_ref: unsafe extern "C" fn(P, P) -> u8 = c"aglSetWindowRef";
    get_window_ref: unsafe extern "C" fn(P) -> P = c"aglGetWindowRef";
    set_hiview_ref: unsafe extern "C" fn(P, P) -> u8 = c"aglSetHIViewRef";
    get_hiview_ref: unsafe extern "C" fn(P) -> P = c"aglGetHIViewRef";
    set_off_screen: unsafe extern "C" fn(P, c_int, c_int, c_int, P) -> u8 = c"aglSetOffScreen";
    set_full_screen: unsafe extern "C" fn(P, c_int, c_int, c_int, c_int) -> u8 = c"aglSetFullScreen";
    set_virtual_screen: unsafe extern "C" fn(P, c_int) -> u8 = c"aglSetVirtualScreen";
    get_virtual_screen: unsafe extern "C" fn(P) -> c_int = c"aglGetVirtualScreen";
    get_version: unsafe extern "C" fn(*mut c_int, *mut c_int) = c"aglGetVersion";
    configure: unsafe extern "C" fn(u32, u32) -> u8 = c"aglConfigure";
    swap_buffers: unsafe extern "C" fn(P) = c"aglSwapBuffers";
    enable: unsafe extern "C" fn(P, u32) -> u8 = c"aglEnable";
    disable: unsafe extern "C" fn(P, u32) -> u8 = c"aglDisable";
    is_enabled: unsafe extern "C" fn(P, u32) -> u8 = c"aglIsEnabled";
    set_integer: unsafe extern "C" fn(P, u32, *const c_int) -> u8 = c"aglSetInteger";
    get_integer: unsafe extern "C" fn(P, u32, *mut c_int) -> u8 = c"aglGetInteger";
    get_error: unsafe extern "C" fn() -> u32 = c"aglGetError";
    error_string: unsafe extern "C" fn(u32) -> *const c_char = c"aglErrorString";
    reset_library: unsafe extern "C" fn() = c"aglResetLibrary";
    get_cgl_context: unsafe extern "C" fn(P, *mut P) -> u8 = c"aglGetCGLContext";
    get_cgl_pixel_format: unsafe extern "C" fn(P, *mut P) -> u8 = c"aglGetCGLPixelFormat";
}

/// The attribute list, AGL_NONE-terminated GLints, copied out (at most 255 and the terminator).
fn attribs(g: u32) -> Option<Vec<c_int>> {
    if g == 0 {
        return None;
    }
    let mut v: Vec<c_int> = (0..255)
        .map(|i| m32_rd(g + 4 * i) as c_int)
        .take_while(|&a| a != 0)
        .collect();
    v.push(0);
    Some(v)
}

fn list(a: &Option<Vec<c_int>>) -> *const c_int {
    a.as_ref().map_or(core::ptr::null(), |a| a.as_ptr())
}

fn handle_of(p: P) -> u32 {
    // SAFETY: an object of the host's, or null.
    unsafe { m32_handle(p) }
}

/// The object behind argument `i`.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn h(cpu: *const Cpu, i: i32) -> P {
    // SAFETY: per the contract.
    unsafe { m32_host(m32_arg(cpu, i)) }
}

/// Calls `f` with the context of argument 0, 0 without AGL or a context.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn on_context(cpu: *mut Cpu, f: impl FnOnce(&Agl, P) -> u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let r = match AGL.as_ref().filter(|_| m32_arg(cpu, 0) != 0) {
            Some(a) => f(a, h(cpu, 0)),
            None => 0,
        };
        m32_ok(cpu, r)
    }
}

/// Writes `v` at the guest pointer of argument `i`.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn out(cpu: *const Cpu, i: i32, v: u32) {
    // SAFETY: per the contract.
    let g = unsafe { m32_arg(cpu, i) };
    if g != 0 {
        m32_wr(g, v);
    }
}

/// The port each context draws into, as aglGetDrawable answers it.
static G_DRAWABLES: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

fn drawables() -> MutexGuard<'static, Vec<(usize, u32)>> {
    G_DRAWABLES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn remember(ctx: P, port: u32) {
    let mut d = drawables();
    d.retain(|e| e.0 != ctx as usize);
    if port != 0 && d.len() < 64 {
        d.push((ctx as usize, port));
    }
}

/// How many GLints a parameter has.
fn count_of(pname: u32) -> usize {
    match pname {
        AGL_SWAP_RECT | AGL_BUFFER_RECT => 4,
        AGL_SURFACE_BACKING_SIZE => 2,
        _ => 1,
    }
}

/// The CGL objects under AGL's: the guest calls CGL with them as with any.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn cgl_object(cpu: *mut Cpu, f: fn(&Agl) -> unsafe extern "C" fn(P, *mut P) -> u8) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut cgl = core::ptr::null_mut();
        let ok = match AGL.as_ref().filter(|_| m32_arg(cpu, 0) != 0) {
            Some(a) => f(a)(h(cpu, 0), &mut cgl),
            None => 0,
        };
        out(cpu, 1, handle_of(cgl));
        m32_ok(cpu, ok.into())
    }
}

m32_handlers! {
    // ---- pixel formats and renderers ----
    fn sp_choose_pixel_format(_vm, cpu) {
        let a = attribs(m32_arg(cpu, 2));
        let r = AGL.as_ref().map_or(0, |agl| handle_of((agl.choose)(core::ptr::null_mut(), 0, list(&a))));
        m32_ok(cpu, r)
    }
    fn sp_create_pixel_format(_vm, cpu) {
        let a = attribs(m32_arg(cpu, 0));
        let r = AGL.as_ref().map_or(0, |agl| handle_of((agl.create_pixel_format)(list(&a))));
        m32_ok(cpu, r)
    }
    fn sp_destroy_pixel_format(_vm, cpu) {
        on_context(cpu, |a, p| {
            (a.destroy_pixel_format)(p);
            0
        })
    }
    fn sp_next_pixel_format(_vm, cpu) {
        on_context(cpu, |a, p| handle_of((a.next_pixel_format)(p)))
    }
    fn sp_describe_pixel_format(_vm, cpu) {
        let mut v = 0;
        let ok = match AGL.as_ref().filter(|_| m32_arg(cpu, 0) != 0) {
            Some(a) => (a.describe_pixel_format)(h(cpu, 0), m32_arg(cpu, 1) as c_int, &mut v),
            None => 0,
        };
        out(cpu, 2, v as u32);
        m32_ok(cpu, ok.into())
    }
    fn sp_query_renderer_info(_vm, cpu) {
        let r = AGL.as_ref().map_or(0, |a| handle_of((a.query_renderer_info)(core::ptr::null_mut(), 0)));
        m32_ok(cpu, r)
    }
    fn sp_destroy_renderer_info(_vm, cpu) {
        on_context(cpu, |a, p| {
            (a.destroy_renderer_info)(p);
            0
        })
    }
    fn sp_next_renderer_info(_vm, cpu) {
        on_context(cpu, |a, p| handle_of((a.next_renderer_info)(p)))
    }
    fn sp_describe_renderer(_vm, cpu) {
        let mut v = 0;
        let ok = match AGL.as_ref().filter(|_| m32_arg(cpu, 0) != 0) {
            Some(a) => (a.describe_renderer)(h(cpu, 0), m32_arg(cpu, 1) as c_int, &mut v),
            None => 0,
        };
        out(cpu, 2, v as u32);
        m32_ok(cpu, ok.into())
    }

    // ---- contexts and drawables ----
    fn sp_create_context(_vm, cpu) {
        let share = h(cpu, 1);
        on_context(cpu, |a, p| handle_of((a.create_context)(p, share)))
    }
    fn sp_destroy_context(_vm, cpu) {
        on_context(cpu, |a, p| {
            remember(p, 0);
            (a.destroy_context)(p).into()
        })
    }
    fn sp_copy_context(_vm, cpu) {
        let r = match AGL.as_ref() {
            Some(a) => (a.copy_context)(h(cpu, 0), h(cpu, 1), m32_arg(cpu, 2)),
            None => 0,
        };
        m32_ok(cpu, r.into())
    }
    fn sp_update_context(_vm, cpu) {
        on_context(cpu, |a, p| (a.update_context)(p).into())
    }
    fn sp_set_current_context(_vm, cpu) {
        let r = match AGL.as_ref() {
            Some(a) => (a.set_current)(h(cpu, 0)),
            None => 0,
        };
        m32_ok(cpu, r.into())
    }
    fn sp_get_current_context(_vm, cpu) {
        let r = AGL.as_ref().map_or(0, |a| handle_of((a.get_current)()));
        m32_ok(cpu, r)
    }

    // aglSetDrawable(AGLContext, AGLDrawable): the port's window, or its GWorld's pixels; NULL detaches
    fn sp_set_drawable(_vm, cpu) {
        let Some(a) = AGL.as_ref().filter(|_| m32_arg(cpu, 0) != 0) else { return m32_ok(cpu, 0) };
        let ctx = h(cpu, 0);
        let port = m32_arg(cpu, 1);
        let win = if port != 0 { crate::m32_qd::m32_qd_port_window(port) } else { core::ptr::null_mut() };
        let (mut w, mut hh, mut rowbytes, mut pixels) = (0, 0, 0, 0);
        let ok = if port == 0 {
            (a.set_window_ref)(ctx, core::ptr::null_mut())
        } else if !win.is_null() {
            (a.set_window_ref)(ctx, win)
        } else if crate::m32_qd::m32_qd_port_pixels(port, &mut w, &mut hh, &mut rowbytes, &mut pixels) != 0 {
            (a.set_off_screen)(ctx, w, hh, rowbytes as c_int, m32_h(pixels))
        } else {
            crate::m32_bridge::m32_log_once(
                c"AGL: aglSetDrawable with something that is no QuickDraw port (AGL_BAD_DRAWABLE):".as_ptr(),
                c"aglSetDrawable".as_ptr(),
            );
            return m32_ok(cpu, 0);
        };
        remember(ctx, if ok != 0 { port } else { 0 });
        m32_ok(cpu, ok.into())
    }
    fn sp_get_drawable(_vm, cpu) {
        let port = if m32_arg(cpu, 0) != 0 {
            let ctx = h(cpu, 0) as usize;
            drawables().iter().find(|e| e.0 == ctx).map_or(0, |e| e.1)
        } else {
            0
        };
        m32_ok(cpu, port)
    }
    fn sp_set_off_screen(_vm, cpu) {
        let a1 = m32_arg(cpu, 1) as c_int;
        let a2 = m32_arg(cpu, 2) as c_int;
        let a3 = m32_arg(cpu, 3) as c_int;
        let base = m32_arg(cpu, 4);
        let base = if base != 0 { m32_h(base) } else { core::ptr::null_mut() };
        on_context(cpu, |a, p| (a.set_off_screen)(p, a1, a2, a3, base).into())
    }
    fn sp_set_full_screen(_vm, cpu) {
        let v: [c_int; 4] = core::array::from_fn(|i| m32_arg(cpu, 1 + i as i32) as c_int);
        on_context(cpu, |a, p| (a.set_full_screen)(p, v[0], v[1], v[2], v[3]).into())
    }
    fn sp_set_window_ref(_vm, cpu) {
        let w = h(cpu, 1);
        on_context(cpu, |a, p| (a.set_window_ref)(p, w).into())
    }
    fn sp_get_window_ref(_vm, cpu) {
        on_context(cpu, |a, p| handle_of((a.get_window_ref)(p)))
    }
    fn sp_set_hiview_ref(_vm, cpu) {
        let w = h(cpu, 1);
        on_context(cpu, |a, p| (a.set_hiview_ref)(p, w).into())
    }
    fn sp_get_hiview_ref(_vm, cpu) {
        on_context(cpu, |a, p| handle_of((a.get_hiview_ref)(p)))
    }
    fn sp_set_virtual_screen(_vm, cpu) {
        let s = m32_arg(cpu, 1) as c_int;
        on_context(cpu, |a, p| (a.set_virtual_screen)(p, s).into())
    }
    fn sp_get_virtual_screen(_vm, cpu) {
        on_context(cpu, |a, p| (a.get_virtual_screen)(p) as u32)
    }
    fn sp_swap_buffers(_vm, cpu) {
        on_context(cpu, |a, p| {
            (a.swap_buffers)(p);
            0
        })
    }

    // ---- options ----
    fn sp_enable(_vm, cpu) {
        let v = m32_arg(cpu, 1);
        on_context(cpu, |a, p| (a.enable)(p, v).into())
    }
    fn sp_disable(_vm, cpu) {
        let v = m32_arg(cpu, 1);
        on_context(cpu, |a, p| (a.disable)(p, v).into())
    }
    fn sp_is_enabled(_vm, cpu) {
        let v = m32_arg(cpu, 1);
        on_context(cpu, |a, p| (a.is_enabled)(p, v).into())
    }
    fn sp_set_integer(_vm, cpu) {
        let Some(a) = AGL.as_ref().filter(|_| m32_arg(cpu, 0) != 0) else { return m32_ok(cpu, 0) };
        let pname = m32_arg(cpu, 1);
        if pname == AGL_CLIP_REGION {
            // the parameter is the RgnHandle itself
            let r = (a.set_integer)(h(cpu, 0), pname, h(cpu, 2).cast_const().cast());
            return m32_ok(cpu, r.into());
        }
        let g = m32_arg(cpu, 2);
        let mut v = [0; 4];
        if g != 0 {
            for (i, x) in v.iter_mut().take(count_of(pname)).enumerate() {
                *x = m32_rd(g + 4 * i as u32) as c_int;
            }
        }
        let p = if g != 0 { v.as_ptr() } else { core::ptr::null() };
        let r = (a.set_integer)(h(cpu, 0), pname, p);
        m32_ok(cpu, r.into())
    }
    fn sp_get_integer(_vm, cpu) {
        let pname = m32_arg(cpu, 1);
        let Some(a) = AGL.as_ref().filter(|_| m32_arg(cpu, 0) != 0 && pname != AGL_CLIP_REGION) else {
            return m32_ok(cpu, 0);
        };
        let mut v = [0; 4];
        let ok = (a.get_integer)(h(cpu, 0), pname, v.as_mut_ptr());
        let g = m32_arg(cpu, 2);
        if g != 0 {
            for (i, &x) in v.iter().take(count_of(pname)).enumerate() {
                m32_wr(g + 4 * i as u32, x as u32);
            }
        }
        m32_ok(cpu, ok.into())
    }
    fn sp_configure(_vm, cpu) {
        let r = AGL.as_ref().map_or(0, |a| (a.configure)(m32_arg(cpu, 0), m32_arg(cpu, 1)));
        m32_ok(cpu, r.into())
    }
    fn sp_reset_library(_vm, cpu) {
        if let Some(a) = AGL.as_ref() {
            (a.reset_library)();
        }
        m32_ok(cpu, 0)
    }
    fn sp_get_version(_vm, cpu) {
        let (mut major, mut minor) = (0, 0);
        if let Some(a) = AGL.as_ref() {
            (a.get_version)(&mut major, &mut minor);
        }
        out(cpu, 0, major as u32);
        out(cpu, 1, minor as u32);
        m32_ok(cpu, 0)
    }
    fn sp_get_error(_vm, cpu) {
        let r = AGL.as_ref().map_or(0, |a| (a.get_error)());
        m32_ok(cpu, r)
    }
    fn sp_error_string(_vm, cpu) {
        // AGL_NO_ERROR, then the errors from 10000
        static STRINGS: Mutex<[u32; 65]> = Mutex::new([0; 65]);
        let code = m32_arg(cpu, 0);
        let slot = match code {
            0 => Some(0),
            10000..10064 => Some((code - 9999) as usize),
            _ => None,
        };
        let Some(a) = AGL.as_ref() else { return m32_ok(cpu, 0) };
        let make = || m32_cstring((a.error_string)(code));
        let r = match slot {
            None => make(),
            Some(slot) => {
                let mut s = STRINGS.lock().unwrap_or_else(PoisonError::into_inner);
                if s[slot] == 0 {
                    s[slot] = make();
                }
                s[slot]
            }
        };
        m32_ok(cpu, r)
    }
    fn sp_get_cgl_context(_vm, cpu) {
        cgl_object(cpu, |a| a.get_cgl_context)
    }
    fn sp_get_cgl_pixel_format(_vm, cpu) {
        cgl_object(cpu, |a| a.get_cgl_pixel_format)
    }
}

/// C `const M32SpecialEntry[] m32_agl_specials`.
pub static M32_AGL_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_aglChoosePixelFormat" => sp_choose_pixel_format, c"_aglCreatePixelFormat" => sp_create_pixel_format,
    c"_aglDestroyPixelFormat" => sp_destroy_pixel_format, c"_aglNextPixelFormat" => sp_next_pixel_format,
    c"_aglDescribePixelFormat" => sp_describe_pixel_format, c"_aglQueryRendererInfo" => sp_query_renderer_info,
    c"_aglDestroyRendererInfo" => sp_destroy_renderer_info, c"_aglNextRendererInfo" => sp_next_renderer_info,
    c"_aglDescribeRenderer" => sp_describe_renderer, c"_aglCreateContext" => sp_create_context,
    c"_aglDestroyContext" => sp_destroy_context, c"_aglCopyContext" => sp_copy_context,
    c"_aglUpdateContext" => sp_update_context, c"_aglSetCurrentContext" => sp_set_current_context,
    c"_aglGetCurrentContext" => sp_get_current_context, c"_aglSetDrawable" => sp_set_drawable,
    c"_aglGetDrawable" => sp_get_drawable, c"_aglSetOffScreen" => sp_set_off_screen,
    c"_aglSetFullScreen" => sp_set_full_screen, c"_aglSetWindowRef" => sp_set_window_ref,
    c"_aglGetWindowRef" => sp_get_window_ref, c"_aglSetHIViewRef" => sp_set_hiview_ref,
    c"_aglGetHIViewRef" => sp_get_hiview_ref, c"_aglSetVirtualScreen" => sp_set_virtual_screen,
    c"_aglGetVirtualScreen" => sp_get_virtual_screen, c"_aglSwapBuffers" => sp_swap_buffers,
    c"_aglEnable" => sp_enable, c"_aglDisable" => sp_disable, c"_aglIsEnabled" => sp_is_enabled,
    c"_aglSetInteger" => sp_set_integer, c"_aglGetInteger" => sp_get_integer, c"_aglConfigure" => sp_configure,
    c"_aglResetLibrary" => sp_reset_library, c"_aglGetVersion" => sp_get_version, c"_aglGetError" => sp_get_error,
    c"_aglErrorString" => sp_error_string, c"_aglGetCGLContext" => sp_get_cgl_context,
    c"_aglGetCGLPixelFormat" => sp_get_cgl_pixel_format,
};
