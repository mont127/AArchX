//! QuickDraw, AGL, Carbon events, fonts and CoreGraphics.

use std::ffi::{CStr, c_char, c_void};

use ocerz::m32::{m32_h, m32_rd, m32_wr};
use ocerz::m32_handle::{m32_handle, m32_host, m32_is_handle};
use ocerz::m32_qd::{CgPoint, CgRect, CgSize};

use crate::*;

pub fn qd_pixel(pmh: u32, h: i32, v: i32) -> u32 {
    let base = call(c"_GetPixBaseAddr", &[pmh]);
    let rb = call(c"_GetPixRowBytes", &[pmh]);
    let px = bytes(base + v as u32 * rb + 4 * h as u32, 4);
    u32::from(px[1]) << 16 | u32::from(px[2]) << 8 | u32::from(px[3])
}

pub fn qd_rect(g: u32, top: i16, left: i16, bottom: i16, right: i16) -> u32 {
    put(g, [top, left, bottom, right]);
    g
}

pub fn qd_rgb(g: u32, r: u16, gr: u16, b: u16) {
    put(g, [r, gr, b]);
}

/// Red, after the display's color matching (0xff0000 shows as 0xff2500 or so).
pub fn reddish(c: u32) -> bool {
    (c >> 16 & 0xff) > 0xe0 && (c >> 8 & 0xff) < 0x60 && (c & 0xff) < 0x60
}

type Draw = unsafe extern "C" fn(*mut c_void, CgRect, *const c_void);
type Bitmap = unsafe extern "C" fn(*mut c_void, usize, usize, usize, usize, *const c_void, u32) -> *mut c_void;
type Release = unsafe extern "C" fn(*const c_void);
type MakeSpace = unsafe extern "C" fn() -> *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct ViewId {
    signature: u32,
    id: i32,
}

/// The pixel at (h, v) of a window's content view as HIToolbox draws it, through every draw handler, as 0xRRGGBB.
pub fn view_pixel(window: *mut c_void, h: i32, v: i32) -> u32 {
    type Root = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type Find = unsafe extern "C" fn(*mut c_void, ViewId, *mut *mut c_void) -> i32;
    type Offscreen = unsafe extern "C" fn(*mut c_void, u32, *mut CgRect, *mut *const c_void) -> i32;
    type Size = unsafe extern "C" fn(*const c_void) -> usize;
    let hi = dlopen(CARBON, libc::RTLD_LAZY);
    let (Some(root), Some(find), Some(content_id), Some(offscreen)) = (
        sym::<Root>(hi, c"HIViewGetRoot"),
        sym::<Find>(hi, c"HIViewFindByID"),
        sym::<*const ViewId>(hi, c"kHIViewWindowContentID"),
        sym::<Offscreen>(hi, c"HIViewCreateOffscreenImage"),
    ) else {
        return 0xdead_beef;
    };
    let width: Size = def(c"CGImageGetWidth");
    let height: Size = def(c"CGImageGetHeight");
    let rgb: MakeSpace = def(c"CGColorSpaceCreateDeviceRGB");
    let bitmap: Bitmap = def(c"CGBitmapContextCreate");
    let draw: Draw = def(c"CGContextDrawImage");
    let release: Release = def(c"CFRelease");
    let mut content = core::ptr::null_mut();
    let mut frame = CgRect::default();
    let mut img = core::ptr::null();
    unsafe {
        if find(root(window), *content_id, &mut content) != 0
            || content.is_null()
            || offscreen(content, 0, &mut frame, &mut img) != 0
            || img.is_null()
        {
            return 0xdead_beef;
        }
        let (w, ht) = (width(img), height(img));
        let scale = if frame.size.width > 0.0 {
            w / frame.size.width as usize
        } else {
            1
        };
        let mut px = vec![0u8; w * ht * 4];
        let cs = rgb();
        // premultiplied last, big-endian 32-bit
        let c = bitmap(px.as_mut_ptr().cast(), w, ht, 8, w * 4, cs, 1 | 4 << 12);
        draw(c, CgRect::new(0.0, 0.0, w as f64, ht as f64), img);
        let at = (v as usize * scale + scale / 2) * w * 4 + (h as usize * scale + scale / 2) * 4;
        let value = u32::from(px[at]) << 16 | u32::from(px[at + 1]) << 8 | u32::from(px[at + 2]);
        release(c);
        release(cs);
        release(img);
        value
    }
}

/// GWorlds: their pixels and PixMap in guest memory, pens, fills, clipping, the origin and CopyBits.
pub fn test_quickdraw() {
    let (out, r, rgb) = (DATA + 0xb00, DATA + 0xb10, DATA + 0xb20);
    let a = [out, 32, qd_rect(r, 0, 0, 32, 64), 0, 0, 0];
    check("NewGWorld 32 bits", call(c"_NewGWorld", &a) == 0 && m32_rd(out) != 0);
    let gw = m32_rd(out);
    let s = [gw, 0];
    call(c"_SetGWorld", &s);
    call(c"_GetGWorld", &[DATA + 0xb30, DATA + 0xb34]);
    check("GetGWorld answers the GWorld SetGWorld set", m32_rd(DATA + 0xb30) == gw);
    let w = [gw];
    let pmh = call(c"_GetGWorldPixMap", &w);
    let pm = [pmh];
    check("LockPixels", (call(c"_LockPixels", &pm) & 0xff) == 1);
    check(
        "GetPixBaseAddr, GetPixRowBytes and GetPixDepth",
        call(c"_GetPixBaseAddr", &pm) != 0
            && call(c"_GetPixRowBytes", &pm) >= 256
            && (call(c"_GetPixDepth", &pm) & 0xffff) == 32,
    );
    let pmp = m32_rd(pmh);
    let rowbytes: i16 = get(pmp + 4);
    let bounds: [i16; 4] = get(pmp + 6);
    check(
        "the PixMap is marked one and bounds the GWorld",
        rowbytes < 0 && bounds == [0, 0, 32, 64],
    );
    let whole = [qd_rect(r, 0, 0, 32, 64)];
    call(c"_EraseRect", &whole);
    check(
        "EraseRect paints the background, white",
        qd_pixel(pmh, 5, 5) == 0xffffff,
    );
    qd_rgb(rgb, 0xffff, 0, 0);
    let c = [rgb];
    call(c"_RGBForeColor", &c);
    call(c"_MoveTo", &[0, 10]);
    call(c"_LineTo", &[63, 10]);
    check(
        "LineTo draws a one-pixel line below and right of the pen",
        qd_pixel(pmh, 20, 10) == 0xff0000 && qd_pixel(pmh, 20, 11) == 0xffffff && qd_pixel(pmh, 20, 9) == 0xffffff,
    );
    call(c"_GetPen", &[DATA + 0xb40]);
    let pv: [i16; 2] = get(DATA + 0xb40);
    check("the pen ends where the line does", pv == [10, 63]);
    qd_rgb(rgb, 0, 0, 0xffff);
    call(c"_RGBForeColor", &c);
    let pr = [qd_rect(r, 20, 40, 30, 50)];
    call(c"_PaintRect", &pr);
    check(
        "PaintRect fills its rectangle and not its right or bottom edge",
        qd_pixel(pmh, 45, 25) == 0x0000ff
            && qd_pixel(pmh, 40, 20) == 0x0000ff
            && qd_pixel(pmh, 39, 25) == 0xffffff
            && qd_pixel(pmh, 50, 25) == 0xffffff
            && qd_pixel(pmh, 45, 30) == 0xffffff,
    );
    call(c"_SetOrigin", &[100, 200]);
    call(c"_GetPortBounds", &[gw, DATA + 0xb50]);
    let pb: [i16; 4] = get(DATA + 0xb50);
    check("SetOrigin moves the port's bounds", pb == [200, 100, 232, 164]);
    qd_rgb(rgb, 0, 0xffff, 0);
    call(c"_RGBForeColor", &c);
    let po = [qd_rect(r, 201, 101, 203, 103)];
    call(c"_PaintRect", &po);
    check(
        "drawing after SetOrigin lands at the pixels the local coordinates name",
        qd_pixel(pmh, 1, 1) == 0x00ff00 && qd_pixel(pmh, 3, 3) == 0xffffff,
    );
    call(c"_SetOrigin", &[0, 0]);
    let left = [qd_rect(r, 0, 0, 32, 32)];
    call(c"_ClipRect", &left);
    qd_rgb(rgb, 0, 0, 0);
    call(c"_RGBForeColor", &c);
    let low = [qd_rect(r, 0, 0, 8, 64)];
    call(c"_PaintRect", &low);
    check(
        "the clip region keeps drawing inside it",
        qd_pixel(pmh, 10, 5) == 0 && qd_pixel(pmh, 40, 5) == 0xffffff,
    );
    let wide = [qd_rect(r, -32767, -32767, 32767, 32767)];
    call(c"_ClipRect", &wide);
    let a2 = [out, 32, qd_rect(r, 0, 0, 32, 64), 0, 0, 0];
    call(c"_NewGWorld", &a2);
    let gw2 = m32_rd(out);
    let w2 = [gw2];
    let pmh2 = call(c"_GetGWorldPixMap", &w2);
    let cb = [
        call(c"_GetPortBitMapForCopyBits", &[gw]),
        call(c"_GetPortBitMapForCopyBits", &[gw2]),
        qd_rect(DATA + 0xb60, 20, 40, 30, 50),
        qd_rect(DATA + 0xb68, 0, 0, 10, 10),
        0,
        0,
    ];
    call(c"_CopyBits", &cb);
    check(
        "CopyBits copies one GWorld's rectangle into another's",
        qd_pixel(pmh2, 5, 5) == 0x0000ff && qd_pixel(pmh2, 9, 9) == 0x0000ff,
    );
    let q = [gw, DATA + 0xb70];
    check(
        "QDBeginCGContext hands out the port's context",
        call(c"_QDBeginCGContext", &q) == 0 && m32_rd(DATA + 0xb70) != 0,
    );
    check("QDEndCGContext takes it back", call(c"_QDEndCGContext", &q) == 0);
    call(c"_DisposeGWorld", &w2);
    check(
        "a disposed GWorld is no port",
        call(c"_IsValidPort", &w2) == 0 && call(c"_IsValidPort", &w) == 1,
    );
    let a16 = [out, 16, qd_rect(r, 0, 0, 8, 8), 0, 0, 0];
    check("NewGWorld 16 bits", call(c"_NewGWorld", &a16) == 0);
    let g16 = m32_rd(out);
    call(c"_SetGWorld", &[g16, 0]);
    qd_rgb(rgb, 0xffff, 0, 0);
    call(c"_RGBForeColor", &c);
    let small = qd_rect(r, 0, 0, 8, 8);
    call(c"_PaintRect", &[small]);
    let pm16 = [call(c"_GetGWorldPixMap", &[g16])];
    let base16 = call(c"_GetPixBaseAddr", &pm16);
    check(
        "16-bit pixels are big-endian x555",
        (call(c"_GetPixDepth", &pm16) & 0xffff) == 16 && bytes(base16, 2) == [0x7c, 0x00],
    );
    let a8 = [out, 8, qd_rect(r, 0, 0, 8, 8), 0, 0, 0];
    check(
        "an 8-bit GWorld is refused with cDepthErr",
        call(c"_NewGWorld", &a8) as i16 == -157 && m32_rd(out) == 0,
    );
    call(c"_SetGWorld", &s);
}

/// AGL on a window's QuickDraw port: the context draws into the window.
pub fn test_agl(port: u32) {
    let attrs = DATA + 0xc00;
    put(attrs, [4u32 /* AGL_RGBA */, 5 /* AGL_DOUBLEBUFFER */, 0]);
    let pf = call(c"_aglChoosePixelFormat", &[0, 0, attrs]);
    check("aglChoosePixelFormat", pf != 0);
    let ctx = call(c"_aglCreateContext", &[pf, 0]);
    check("aglCreateContext", ctx != 0);
    check(
        "aglSetDrawable on a window's port",
        (call(c"_aglSetDrawable", &[ctx, port]) & 0xff) == 1,
    );
    check(
        "aglGetDrawable answers the port",
        call(c"_aglGetDrawable", &[ctx]) == port,
    );
    check(
        "aglSetCurrentContext",
        (call(c"_aglSetCurrentContext", &[ctx]) & 0xff) == 1 && call(c"_aglGetCurrentContext", &[]) == ctx,
    );
    type ClearColor = unsafe extern "C" fn(f32, f32, f32, f32);
    type Clear = unsafe extern "C" fn(u32);
    type Read = unsafe extern "C" fn(i32, i32, i32, i32, u32, u32, *mut c_void);
    type GetIntegerv = unsafe extern "C" fn(u32, *mut i32);
    let clear_color = sym::<ClearColor>(libc::RTLD_DEFAULT, c"glClearColor");
    let clear = sym::<Clear>(libc::RTLD_DEFAULT, c"glClear");
    let read = sym::<Read>(libc::RTLD_DEFAULT, c"glReadPixels");
    let viewport = sym::<GetIntegerv>(libc::RTLD_DEFAULT, c"glGetIntegerv");
    let mut vp = [0i32; 4];
    let mut px = [0u8; 4];
    if let (Some(clear_color), Some(clear), Some(read), Some(viewport)) = (clear_color, clear, read, viewport) {
        unsafe {
            viewport(0x0BA2 /* GL_VIEWPORT */, vp.as_mut_ptr());
            clear_color(0.0, 1.0, 0.0, 1.0);
            clear(0x4000 /* GL_COLOR_BUFFER_BIT */);
            read(
                5,
                5,
                1,
                1,
                0x1908, /* GL_RGBA */
                0x1401, /* GL_UNSIGNED_BYTE */
                px.as_mut_ptr().cast(),
            );
        }
    }
    check(
        "the context draws into the window's content",
        vp[2] == 400 && vp[3] == 200 && px[0] == 0 && px[1] == 0xff,
    );
    put(DATA + 0xc20, [0u32, 0, 100, 50]);
    check(
        "aglSetInteger(AGL_BUFFER_RECT)",
        (call(c"_aglSetInteger", &[ctx, 202, DATA + 0xc20]) & 0xff) == 1,
    );
    m32_wr(DATA + 0xc30, 0xffff_ffff);
    check(
        "aglGetInteger(AGL_SWAP_INTERVAL)",
        (call(c"_aglGetInteger", &[ctx, 222, DATA + 0xc30]) & 0xff) == 1 && m32_rd(DATA + 0xc30) != 0xffff_ffff,
    );
    check(
        "aglGetCGLContext",
        (call(c"_aglGetCGLContext", &[ctx, DATA + 0xc40]) & 0xff) == 1 && m32_rd(DATA + 0xc40) != 0,
    );
    call(c"_aglSwapBuffers", &[ctx]);
    check(
        "aglSetDrawable(NULL) detaches",
        (call(c"_aglSetDrawable", &[ctx, 0]) & 0xff) == 1 && call(c"_aglGetDrawable", &[ctx]) == 0,
    );
    call(c"_aglSetCurrentContext", &[0]);
    check("aglDestroyContext", (call(c"_aglDestroyContext", &[ctx]) & 0xff) == 1);
    call(c"_aglDestroyPixelFormat", &[pf]);
    check("aglGetError", call(c"_aglGetError", &[]) == 0);
}

/// Carbon event parameters cross in their i386 layouts; UPPs are their functions; EventRecords are 16 bytes.
pub fn test_event_params(w: u32, port: u32) {
    check(
        "New...UPP hands back its function",
        call(c"_NewEventHandlerUPP", &[0x1234]) == 0x1234 && call(c"_NewControlUserPaneDrawUPP", &[0x5678]) == 0x5678,
    );
    check(
        "Dispose...UPP does nothing",
        call(c"_DisposeNavEventUPP", &[0x1234]) == 0
            && unsafe { ocerz::m32_libsystem::m32_special(c"_NewWindowsBitmap".as_ptr()) }.is_none(),
    );
    type Create = unsafe extern "C" fn(*const c_void, u32, u32, f64, u32, *mut *mut c_void) -> i32;
    type Root = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type HostGet = unsafe extern "C" fn(*mut c_void, u32, u32, *mut u32, u64, *mut u64, *mut c_void) -> i32;
    type HostSet = unsafe extern "C" fn(*mut c_void, u32, u32, u64, *const c_void) -> i32;
    type Avail = unsafe extern "C" fn(u32, i32, *mut CgRect) -> i32;
    type MainId = unsafe extern "C" fn() -> u32;
    let hi = dlopen(CARBON, libc::RTLD_LAZY);
    let create: Create = sym(hi, c"CreateEvent").expect("CreateEvent");
    let root: Root = sym(hi, c"HIViewGetRoot").expect("HIViewGetRoot");
    let any = four(b"----");
    let ctrl = four(b"ctrl");
    let mut ev = core::ptr::null_mut();
    unsafe {
        create(
            core::ptr::null(),
            four(b"cntl"),
            4, /* kEventControlDraw */
            0.0,
            0,
            &mut ev,
        )
    };
    let gev = unsafe { m32_handle(ev) };
    // a ControlRef: a 4-byte handle in, the same out
    let view = unsafe { root(m32_host(w)) };
    let hview = unsafe { m32_handle(view) };
    m32_wr(DATA + 0xd00, hview);
    check(
        "SetEventParameter(typeControlRef)",
        call(c"_SetEventParameter", &[gev, any, ctrl, 4, DATA + 0xd00]) == 0,
    );
    m32_wr(DATA + 0xd10, 0);
    let get_args = [gev, any, ctrl, DATA + 0xd20, 4, DATA + 0xd24, DATA + 0xd10];
    check(
        "GetEventParameter(typeControlRef) gives the handle back",
        call(c"_GetEventParameter", &get_args) == 0 && m32_rd(DATA + 0xd10) == hview && m32_rd(DATA + 0xd24) == 4,
    );
    let wild = [gev, any, four(b"****"), DATA + 0xd20, 4, DATA + 0xd24, DATA + 0xd10];
    check(
        "... and with typeWildCard",
        call(c"_GetEventParameter", &wild) == 0 && m32_rd(DATA + 0xd10) == hview && m32_rd(DATA + 0xd20) == ctrl,
    );
    // the draw event's GrafPtr, which 64-bit Carbon has none of: the control's window's port
    let gp = [gev, four(b"grfp"), four(b"grfp"), 0, 4, 0, DATA + 0xd30];
    check(
        "GetEventParameter(typeGrafPtr) is the window's QuickDraw port",
        call(c"_GetEventParameter", &gp) == 0 && m32_rd(DATA + 0xd30) == port,
    );
    // an HIPoint: two floats on i386
    let (mloc, hipt) = (four(b"mloc"), four(b"hipt"));
    put(DATA + 0xd40, [12.5f32, -3.25]);
    call(c"_SetEventParameter", &[gev, mloc, hipt, 8, DATA + 0xd40]);
    let host_get: HostGet = sym(hi, c"GetEventParameter").expect("GetEventParameter");
    let mut hd = [0f64; 2];
    unsafe {
        host_get(
            ev,
            mloc,
            hipt,
            core::ptr::null_mut(),
            16,
            core::ptr::null_mut(),
            hd.as_mut_ptr().cast(),
        );
    }
    call(
        c"_GetEventParameter",
        &[gev, mloc, hipt, 0, 8, DATA + 0xd24, DATA + 0xd50],
    );
    let back: [f32; 2] = get(DATA + 0xd50);
    check(
        "an HIPoint crosses as doubles and comes back as floats",
        hd == [12.5, -3.25] && back == [12.5, -3.25] && m32_rd(DATA + 0xd24) == 8,
    );
    // an HICommand: its MenuRef at 8, its index at 12
    let hcmd = four(b"hcmd");
    put(DATA + 0xd60, [1u32, four(b"quit"), hview, 7]);
    call(c"_SetEventParameter", &[gev, any, hcmd, 16, DATA + 0xd60]);
    fill(DATA + 0xd70, 0, 16);
    call(c"_GetEventParameter", &[gev, any, hcmd, 0, 16, 0, DATA + 0xd70]);
    check(
        "an HICommand crosses",
        bytes(DATA + 0xd60, 14) == bytes(DATA + 0xd70, 14),
    );
    // an EventRecord from a key event: what, then a 4-byte message at 2
    let mut down = core::ptr::null_mut();
    unsafe {
        create(
            core::ptr::null(),
            four(b"keyb"),
            1, /* kEventRawKeyDown */
            0.0,
            0,
            &mut down,
        )
    };
    let host_set: HostSet = sym(hi, c"SetEventParameter").expect("SetEventParameter");
    let ch = b'a';
    let zero = 0u32;
    unsafe {
        host_set(down, four(b"kchr"), four(b"TEXT"), 1, (&raw const ch).cast());
        host_set(down, four(b"kcod"), four(b"magn"), 4, (&raw const zero).cast());
        host_set(down, four(b"kmod"), four(b"magn"), 4, (&raw const zero).cast());
    }
    fill(DATA + 0xd80, 0xee, 16);
    let hdown = unsafe { m32_handle(down) };
    check(
        "ConvertEventRefToEventRecord",
        (call(c"_ConvertEventRefToEventRecord", &[hdown, DATA + 0xd80]) & 0xff) == 1,
    );
    let what: u16 = get(DATA + 0xd80);
    let message: u32 = get(DATA + 0xd82);
    check(
        "... in i386's 16 bytes: keyDown, 'a'",
        what == 3 /* keyDown */ && message == u32::from(b'a'),
    );
    let release: Release = def(c"CFRelease");
    unsafe {
        release(ev);
        release(down);
    }

    // GetAvailableWindowPositioningBounds: what HIToolbox gives for the main display
    let avail: Avail = sym(hi, c"HIWindowGetAvailablePositioningBounds").expect("positioning bounds");
    let main_id: MainId = def(c"CGMainDisplayID");
    let mut ab = CgRect::default();
    unsafe { avail(main_id(), 1, &mut ab) };
    let device = call(c"_GetMainDevice", &[]);
    check(
        "GetAvailableWindowPositioningBounds",
        call(c"_GetAvailableWindowPositioningBounds", &[device, DATA + 0xd90]) == 0,
    );
    let ar: [i16; 4] = get(DATA + 0xd90);
    check(
        "... the display less its menu bar and Dock",
        ar == [
            ab.origin.y as i16,
            ab.origin.x as i16,
            (ab.origin.y + ab.size.height) as i16,
            (ab.origin.x + ab.size.width) as i16,
        ],
    );
}

const CG: &CStr = c"/System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics";

/// CGFloat arrays: floats on i386, doubles on the host.
pub fn test_float_arrays() {
    type Components = unsafe extern "C" fn(*mut c_void) -> *const f64;
    let rgb: MakeSpace = def(c"CGColorSpaceCreateDeviceRGB");
    let components: Components = def(c"CGColorGetComponents");
    let space = unsafe { m32_handle(rgb()) };
    put(DATA + 0xe00, [0.25f32, 0.5, 0.75, 1.0]);
    let color = cross(CG, c"_CGColorCreate", &[space, DATA + 0xe00]);
    let ok = color != 0 && {
        let hc = unsafe { components(m32_host(color)) };
        !hc.is_null() && unsafe { *hc.cast::<[f64; 4]>() } == [0.25, 0.5, 0.75, 1.0]
    };
    check("CGColorCreate takes its components as floats", ok);
    // two rectangles filled into a bitmap: both, not the first alone
    let a = [DATA + 0xe10, 32, qd_rect(DATA + 0xe20, 0, 0, 16, 64), 0, 0, 0];
    call(c"_NewGWorld", &a);
    let gw = m32_rd(DATA + 0xe10);
    let q = [gw, DATA + 0xe30];
    call(c"_SetGWorld", &[gw, 0]);
    let whole = qd_rect(DATA + 0xe20, 0, 0, 16, 64);
    call(c"_EraseRect", &[whole]);
    call(c"_QDBeginCGContext", &q);
    let ctx = m32_rd(DATA + 0xe30);
    // CoreGraphics' coordinates: from the bottom left
    put(DATA + 0xe40, [0f32, 0.0, 4.0, 4.0, 40.0, 0.0, 4.0, 4.0]);
    let one = 1.0f32.to_bits();
    cross(CG, c"_CGContextSetRGBFillColor", &[ctx, one, 0, 0, one]);
    cross(CG, c"_CGContextFillRects", &[ctx, DATA + 0xe40, 2]);
    call(c"_QDEndCGContext", &q);
    let pmh = call(c"_GetGWorldPixMap", &[gw]);
    check(
        "CGContextFillRects fills every rectangle",
        qd_pixel(pmh, 1, 14) == 0xff0000 && qd_pixel(pmh, 41, 14) == 0xff0000 && qd_pixel(pmh, 20, 14) == 0xffffff,
    );
    call(c"_DisposeGWorld", &[gw]);
}

/// A Pascal string at guest address `g`.
fn pstr(g: u32, s: &str) -> u32 {
    put(g, s.len() as u8);
    put_bytes(g + 1, s.as_bytes());
    g
}

/// QuickDraw's and the Font Manager's font families, on CoreText.
pub fn test_fonts() {
    let id = DATA + 0xf00;
    let name = DATA + 0xf10;
    let gn = |s: &str| {
        let p = pstr(name, s);
        call(c"_GetFNum", &[p, id]);
    };
    gn("Helvetica");
    check("GetFNum: Helvetica is classic 21", get::<i16>(id) == 21);
    gn("geneva");
    check("... Geneva 3, whatever its case", get::<i16>(id) == 3);
    put(id, 99i16);
    gn("No Such Family Q9");
    check("... a family the system lacks, 0", get::<i16>(id) == 0);
    let from_name = |s: &str| {
        let p = pstr(name, s);
        call(c"_FMGetFontFamilyFromName", &[p]) as i16
    };
    let menlo = from_name("Menlo");
    check(
        "FMGetFontFamilyFromName gives another family an ID from 1024",
        menlo >= 1024 && from_name("Menlo") == menlo,
    );
    check(
        "FMGetFontFamilyFromName: kInvalidFontFamily",
        from_name("No Such Family Q9") == -1,
    );
    let umenlo = u32::from(menlo as u16);
    call(c"_FMGetFontFamilyName", &[umenlo, DATA + 0xf20]);
    check("FMGetFontFamilyName", bytes(DATA + 0xf20, 6) == b"\x05Menlo");
    check(
        "FMGetFontFamilyName of no family",
        call(c"_FMGetFontFamilyName", &[777, DATA + 0xf20]) as i16 == -985,
    );
    let inst = [21, 1 /* bold */, DATA + 0xf30, DATA + 0xf34];
    check(
        "FMGetFontFromFontFamilyInstance: Helvetica Bold",
        call(c"_FMGetFontFromFontFamilyInstance", &inst) == 0
            && m32_rd(DATA + 0xf30) >= 0x10000
            && (get::<i16>(DATA + 0xf34) & 1) != 0,
    );
    let back = [m32_rd(DATA + 0xf30), DATA + 0xf40, DATA + 0xf44];
    check(
        "FMGetFontFamilyInstanceFromFont goes back",
        call(c"_FMGetFontFamilyInstanceFromFont", &back) == 0 && get::<i16>(DATA + 0xf40) == 21,
    );
    check(
        "GetAppFont and GetSysFont",
        call(c"_GetAppFont", &[]) == 1 && call(c"_GetSysFont", &[]) == 0,
    );
    let ats = call(c"_FMGetATSFontFamilyRefFromFontFamily", &[umenlo]);
    check(
        "an ATS family and back",
        ats != 0 && call(c"_FMGetFontFamilyFromATSFontFamilyRef", &[ats]) as i16 == menlo,
    );
    let theme = [
        1, /* kThemeSmallSystemFont */
        0,
        DATA + 0xf50,
        DATA + 0xf60,
        DATA + 0xf64,
    ];
    check(
        "GetThemeFont: the small system font",
        call(c"_GetThemeFont", &theme) == 0 && get::<u8>(DATA + 0xf50) > 0 && get::<i16>(DATA + 0xf60) == 11,
    );
    call(c"_GetFNum", &[DATA + 0xf50, id]);
    check("... whose name GetFNum knows as the system font", get::<i16>(id) == 0);
    // ATSUI: a copied style, and the unjustified bounds of a line laid out in it
    let (st, cp) = (DATA + 0xf70, DATA + 0xf74);
    call(c"_ATSUCreateStyle", &[st]);
    let style = m32_rd(st);
    check(
        "ATSUCreateAndCopyStyle",
        call(c"_ATSUCreateAndCopyStyle", &[style, cp]) == 0 && m32_rd(cp) != 0 && m32_rd(cp) != m32_rd(st),
    );
    put(DATA + 0xf80, [b'H', b'e', b'l', b'l', b'o'].map(u16::from));
    m32_wr(DATA + 0xf90, 5);
    m32_wr(DATA + 0xf94, m32_rd(cp));
    call(
        c"_ATSUCreateTextLayoutWithTextPtr",
        &[DATA + 0xf80, 0, 5, 5, 1, DATA + 0xf90, DATA + 0xf94, DATA + 0xf98],
    );
    let ub = [
        m32_rd(DATA + 0xf98),
        0,
        5,
        DATA + 0xfa0,
        DATA + 0xfa4,
        DATA + 0xfa8,
        DATA + 0xfac,
    ];
    check(
        "ATSUGetUnjustifiedBounds",
        call(c"_ATSUGetUnjustifiedBounds", &ub) == 0
            && m32_rd(DATA + 0xfa4) as i32 > 10 << 16
            && m32_rd(DATA + 0xfa8) as i32 > 4 << 16,
    );
    // the Text Encoding Converter, its longs narrowed: Unicode to MacRoman
    type CreateInfo = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    let mut info = core::ptr::null_mut();
    if let Some(create) = sym::<CreateInfo>(libc::RTLD_DEFAULT, c"CreateUnicodeToTextInfoByEncoding") {
        unsafe {
            create(0 /* kTextEncodingMacRoman */, &mut info)
        };
    }
    put(DATA + 0xfb0, [u16::from(b'c'), u16::from(b'a'), u16::from(b'f'), 0xe9]);
    let hinfo = unsafe { m32_handle(info) };
    let tec = [
        hinfo,
        8,
        DATA + 0xfb0,
        0,
        0,
        0,
        0,
        0,
        16,
        DATA + 0xfc0,
        DATA + 0xfc4,
        DATA + 0xfd0,
    ];
    check(
        "ConvertFromUnicodeToText",
        !info.is_null()
            && call(c"_ConvertFromUnicodeToText", &tec) == 0
            && m32_rd(DATA + 0xfc0) == 8
            && m32_rd(DATA + 0xfc4) == 4
            && bytes(DATA + 0xfd0, 4) == b"caf\x8e",
    );
}

/// What Firefox 3.6 needed of fonts: tables, platform fonts, glyph info and bounds, and Lucida Grande as the system
/// font.
pub fn test_font_tables() {
    let lucida = DATA + 0x1400;
    let ps = unsafe { m32_handle(cfstr(c"LucidaGrande")) };
    let font = call(c"_ATSFontFindFromPostScriptName", &[ps, 0]);
    check("ATSFontFindFromPostScriptName(LucidaGrande)", font >= 0x10000);
    let head = four(b"head");
    let t = [font, head, 0, 0, 0, DATA + 0x1410];
    check(
        "ATSFontGetTable sizes a table",
        call(c"_ATSFontGetTable", &t) == 0 && m32_rd(DATA + 0x1410) >= 54,
    );
    let r = [font, head, 12, 4, DATA + 0x1420, DATA + 0x1410];
    check(
        "... and reads it from an offset",
        call(c"_ATSFontGetTable", &r) == 0 && m32_rd(DATA + 0x1410) == 4,
    );
    check(
        "... 'head''s magic number",
        bytes(DATA + 0x1420, 4) == [0x5f, 0x0f, 0x3c, 0xf5],
    );
    m32_wr(lucida, font);
    let cg = call(c"_CGFontCreateWithPlatformFont", &[lucida]);
    type PsName = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    let psname: PsName = def(c"CGFontCopyPostScriptName");
    let name = if cg != 0 {
        cftext(unsafe { psname(m32_host(cg)) })
    } else {
        Vec::new()
    };
    check(
        "CGFontCreateWithPlatformFont makes the font without ATS",
        cg != 0 && name == b"LucidaGrande",
    );
    // glyph info and bounds of "Hi" in a style of that font
    let st = DATA + 0x1430;
    call(c"_ATSUCreateStyle", &[st]);
    let style = m32_rd(st);
    check(
        "ATSUSetFontFeatures is accepted",
        call(c"_ATSUSetFontFeatures", &[style, 0, 0, 0]) == 0,
    );
    put(DATA + 0x1440, [u16::from(b'H'), u16::from(b'i')]);
    m32_wr(DATA + 0x1450, 2);
    m32_wr(DATA + 0x1454, m32_rd(st));
    call(
        c"_ATSUCreateTextLayoutWithTextPtr",
        &[DATA + 0x1440, 0, 2, 2, 1, DATA + 0x1450, DATA + 0x1454, DATA + 0x1458],
    );
    let layout = m32_rd(DATA + 0x1458);
    m32_wr(DATA + 0x1460, 0);
    call(c"_ATSUGetGlyphInfo", &[layout, 0, 2, DATA + 0x1460, 0]);
    let need = m32_rd(DATA + 0x1460);
    check("ATSUGetGlyphInfo sizes its array", need == 8 + 2 * 28);
    let arr = DATA + 0x1500;
    m32_wr(DATA + 0x1460, need);
    check(
        "ATSUGetGlyphInfo",
        call(c"_ATSUGetGlyphInfo", &[layout, 0, 2, DATA + 0x1460, arr]) == 0,
    );
    let x0: f32 = get(arr + 8 + 20);
    let x1: f32 = get(arr + 8 + 28 + 20);
    check(
        "... two glyphs, their characters, style and advancing positions",
        m32_rd(arr) == layout
            && m32_rd(arr + 4) == 2
            && m32_rd(arr + 8 + 8) == 0
            && m32_rd(arr + 8 + 28 + 8) == 1
            && m32_rd(arr + 8 + 12) == m32_rd(st)
            && x0 == 0.0
            && x1 > 3.0,
    );
    let gb = [layout, 10 << 16, 50 << 16, 0, 2, 0, 1, DATA + 0x1600, DATA + 0x1640];
    check(
        "ATSUGetGlyphBounds",
        call(c"_ATSUGetGlyphBounds", &gb) == 0 && m32_rd(DATA + 0x1640) == 1,
    );
    let trapz: [i32; 8] = get(DATA + 0x1600);
    check(
        "... a box about the baseline at (10, 50)",
        trapz[0] == 10 << 16 && trapz[1] < 50 << 16 && trapz[5] > 50 << 16 && trapz[2] > trapz[0],
    );
    // +[NSFont systemFontOfSize:] from i386 code is Lucida Grande
    if dlopen(APPKIT, libc::RTLD_LAZY | libc::RTLD_GLOBAL).is_null() {
        return;
    }
    let cls = unsafe { ocerz::m32_objc::m32_class_guest(objc::class(c"NSFont")) };
    let sel = unsafe { ocerz::m32_objc::m32_sel_guest(objc::sel(c"systemFontOfSize:")) };
    let f = call(c"_objc_msgSend", &[cls, sel, 12f32.to_bits()]);
    let hf = if f != 0 {
        unsafe { ocerz::m32_objc::m32_objc_to_host(f) }
    } else {
        core::ptr::null_mut()
    };
    let send: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = objc::msg();
    let send_d: unsafe extern "C" fn(*mut c_void, *mut c_void) -> f64 = objc::msg();
    let name = if hf.is_null() {
        Vec::new()
    } else {
        cftext(unsafe { send(hf, objc::sel(c"fontName")) })
    };
    check(
        "systemFontOfSize: is Lucida Grande for i386 code",
        name == b"LucidaGrande" && unsafe { send_d(hf, objc::sel(c"pointSize")) } == 12.0,
    );
}

/// i386 functions the CoreGraphics callback tests hand over, assembled with clang -target i386 (at CODE + 0x200):
///   0x00 applier(info, element): info[0]++, info[1] += element->type, info[2 + n] = element->points[0].x
///   0x1d evaluate(info, in, out): out[0] = in[0] * 0.5f
///   0x3b counter(info, ...): (*info)++
///   0x42 size(void): {1.5f, 2.5f} in EAX:EDX
///   0x4d rect(sret): {1, 2, 3, 4} through the hidden pointer, popped with ret $4
#[rustfmt::skip]
const K_CG_CODE: [u8; 111] = [
    0x8b, 0x44, 0x24, 0x04, 0x8b, 0x4c, 0x24, 0x08, 0x8b, 0x10, 0xff, 0x00, 0x53, 0x8b, 0x19, 0x01, 0x58, 0x04, 0x8b,
    0x49, 0x04, 0x8b, 0x19, 0x89, 0x5c, 0x90, 0x08, 0x5b, 0xc3, 0x8b, 0x44, 0x24, 0x08, 0x8b, 0x4c, 0x24, 0x0c, 0xf3,
    0x0f, 0x10, 0x00, 0xba, 0x00, 0x00, 0x00, 0x3f, 0x66, 0x0f, 0x6e, 0xca, 0xf3, 0x0f, 0x59, 0xc1, 0xf3, 0x0f, 0x11,
    0x01, 0xc3, 0x8b, 0x44, 0x24, 0x04, 0xff, 0x00, 0xc3, 0xb8, 0x00, 0x00, 0xc0, 0x3f, 0xba, 0x00, 0x00, 0x20, 0x40,
    0xc3, 0x8b, 0x44, 0x24, 0x04, 0xc7, 0x00, 0x00, 0x00, 0x80, 0x3f, 0xc7, 0x40, 0x04, 0x00, 0x00, 0x00, 0x40, 0xc7,
    0x40, 0x08, 0x00, 0x00, 0x40, 0x40, 0xc7, 0x40, 0x0c, 0x00, 0x00, 0x80, 0x40, 0xc2, 0x04, 0x00,
];
const CG_CODE: u32 = CODE + 0x200;
const APPLIER: u32 = CG_CODE;
const EVALUATE: u32 = CG_CODE + 0x1d;
pub const COUNTER: u32 = CG_CODE + 0x3b;
const SIZE_FN: u32 = CG_CODE + 0x42;
const RECT_FN: u32 = CG_CODE + 0x4d;

/// Places the callbacks' code.
pub fn put_cg_code() {
    put_bytes(CG_CODE, &K_CG_CODE);
}

fn host_fn<T: Copy>(name: &CStr) -> T {
    let f = sym(libc::RTLD_DEFAULT, name);
    check(name.to_str().unwrap_or_default(), f.is_some());
    f.unwrap_or_else(|| panic!("no {name:?}"))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

/// CoreGraphics' callbacks, path elements and the private calls cairo uses, and structures a guest callback returns.
pub fn test_cg() {
    type P = *mut c_void;
    put_cg_code();
    let font_named: unsafe extern "C" fn(P) -> P = host_fn(c"CGFontCreateWithFontName");
    let ascent: unsafe extern "C" fn(P) -> i32 = host_fn(c"CGFontGetAscent");
    let path_box: unsafe extern "C" fn(P) -> CgRect = host_fn(c"CGPathGetBoundingBox");
    let _: CfStringCreate = host_fn(c"CFStringCreateWithCString");
    let font = unsafe { font_named(cfstr(c"Helvetica")) };
    check("Helvetica as a CGFont", !font.is_null());
    let f = unsafe { m32_handle(font) };
    // CGFontGetGlyphsForUnichars: two characters, two glyphs, and glyph 0 for none
    put(DATA + 0x2000, [u16::from(b'H'), u16::from(b'i'), 0xFFFF]);
    fill(DATA + 0x2010, 0xff, 6);
    call(c"_CGFontGetGlyphsForUnichars", &[f, DATA + 0x2000, DATA + 0x2010, 3]);
    let glyphs: [u16; 3] = get(DATA + 0x2010);
    check(
        "CGFontGetGlyphsForUnichars",
        glyphs[0] != 0 && glyphs[1] != 0 && glyphs[0] != glyphs[1] && glyphs[2] == 0,
    );
    // CGFontGetHMetrics: a guest pointer to {ascent, descent, leading} in font units
    let m = call(c"_CGFontGetHMetrics", &[f]);
    check(
        "CGFontGetHMetrics",
        m != 0 && m32_rd(m) as i32 == unsafe { ascent(font) } && (m32_rd(m + 4) as i32) < 0,
    );
    // CGFontGetGlyphPath: the outline at an em of 1, scaled by the transform's six floats
    put(DATA + 0x2020, [2f32, 0.0, 0.0, 2.0, 0.0, 0.0]);
    let g0 = u32::from(glyphs[0]);
    let p1 = call(c"_CGFontGetGlyphPath", &[f, 0, 0, g0]);
    let p2 = call(c"_CGFontGetGlyphPath", &[f, DATA + 0x2020, 0, g0]);
    let box_of = |p: u32| {
        if p != 0 {
            unsafe { path_box(m32_host(p)) }
        } else {
            CgRect::default()
        }
    };
    let (b1, b2) = (box_of(p1), box_of(p2));
    check(
        "CGFontGetGlyphPath at an em of 1",
        b1.size.width > 0.3 && b1.size.width < 1.5 && b1.size.height > 0.3,
    );
    check(
        "CGFontGetGlyphPath through the transform",
        b2.size.width > 1.9 * b1.size.width && b2.size.width < 2.1 * b1.size.width,
    );
    // CGPathApply: the guest applier sees each element as {type, points}, its points as floats
    let mk_path: unsafe extern "C" fn() -> P = host_fn(c"CGPathCreateMutable");
    let mv: unsafe extern "C" fn(P, *const c_void, f64, f64) = host_fn(c"CGPathMoveToPoint");
    let line: unsafe extern "C" fn(P, *const c_void, f64, f64) = host_fn(c"CGPathAddLineToPoint");
    let curve: unsafe extern "C" fn(P, *const c_void, f64, f64, f64, f64, f64, f64) = host_fn(c"CGPathAddCurveToPoint");
    let close_path: unsafe extern "C" fn(P) = host_fn(c"CGPathCloseSubpath");
    let path = unsafe {
        let path = mk_path();
        mv(path, core::ptr::null(), 1.0, 2.0);
        line(path, core::ptr::null(), 3.0, 4.0);
        curve(path, core::ptr::null(), 5.0, 6.0, 7.0, 8.0, 9.0, 10.0);
        close_path(path);
        path
    };
    fill(DATA + 0x2040, 0, 32);
    let hpath = unsafe { m32_handle(path) };
    call(c"_CGPathApply", &[hpath, DATA + 0x2040, APPLIER]);
    let xs: [f32; 3] = get(DATA + 0x2048);
    check(
        "CGPathApply hands the guest each element",
        m32_rd(DATA + 0x2040) == 4 && m32_rd(DATA + 0x2044) == 1 + 3 + 4 && xs == [1.0, 3.0, 5.0],
    );
    // CGFunctionCreate: a gray axial shading 0 to 0.5 across 16 pixels, evaluated by guest code
    let gray: MakeSpace = host_fn(c"CGColorSpaceCreateDeviceGray");
    let axial: unsafe extern "C" fn(P, CgPoint, CgPoint, P, bool, bool) -> P = host_fn(c"CGShadingCreateAxial");
    let bitmap: Bitmap = host_fn(c"CGBitmapContextCreate");
    let draw_shading: unsafe extern "C" fn(P, P) = host_fn(c"CGContextDrawShading");
    put(DATA + 0x2080, [0f32, 1.0]);
    put(DATA + 0x2088, [0f32, 1.0]);
    m32_wr(DATA + 0x2090, 0); // CGFunctionCallbacks: version, evaluate, releaseInfo
    m32_wr(DATA + 0x2094, EVALUATE);
    m32_wr(DATA + 0x2098, 0);
    let func = call(
        c"_CGFunctionCreate",
        &[0, 1, DATA + 0x2080, 1, DATA + 0x2088, DATA + 0x2090],
    );
    check("CGFunctionCreate", func != 0);
    let mut px = vec![0u8; 16].into_boxed_slice();
    let pxp = px.as_mut_ptr();
    let px = |i: usize| unsafe { pxp.add(i).read_volatile() };
    let ctx = unsafe { bitmap(pxp.cast(), 16, 1, 8, 16, gray(), 0) };
    let sh = if func != 0 {
        unsafe {
            axial(
                gray(),
                CgPoint { x: 0.0, y: 0.0 },
                CgPoint { x: 16.0, y: 0.0 },
                m32_host(func),
                false,
                false,
            )
        }
    } else {
        core::ptr::null_mut()
    };
    if !ctx.is_null() && !sh.is_null() {
        unsafe { draw_shading(ctx, sh) };
    }
    check(
        "a CGFunction evaluated by guest code",
        px(0) < 16 && px(15) > 100 && px(15) < 140 && px(8) > px(4),
    );
    // CGPatternCreate: the guest's draw callback runs when the pattern fills, its release when the pattern goes
    let pattern_space: unsafe extern "C" fn(P) -> P = host_fn(c"CGColorSpaceCreatePattern");
    let fill_space: unsafe extern "C" fn(P, P) = host_fn(c"CGContextSetFillColorSpace");
    let fill_pattern: unsafe extern "C" fn(P, P, *const f64) = host_fn(c"CGContextSetFillPattern");
    let fill_rect: unsafe extern "C" fn(P, CgRect) = host_fn(c"CGContextFillRect");
    let release: Release = host_fn(c"CFRelease");
    m32_wr(DATA + 0x20a0, 0); // draws
    m32_wr(DATA + 0x20b0, 0); // CGPatternCallbacks
    m32_wr(DATA + 0x20b4, COUNTER);
    m32_wr(DATA + 0x20b8, COUNTER);
    let (four_, one) = (4f32.to_bits(), 1f32.to_bits());
    let pa = [
        DATA + 0x20a0,
        0,
        0,
        four_,
        four_,
        one,
        0,
        0,
        one,
        0,
        0,
        four_,
        four_,
        0,
        1,
        DATA + 0x20b0,
    ];
    let pat = call(c"_CGPatternCreate", &pa);
    check("CGPatternCreate", pat != 0);
    if pat != 0 && !ctx.is_null() {
        let alpha = 1.0f64;
        unsafe {
            fill_space(ctx, pattern_space(core::ptr::null_mut()));
            fill_pattern(ctx, m32_host(pat), &alpha);
            fill_rect(ctx, CgRect::new(0.0, 0.0, 16.0, 1.0));
        }
    }
    let draws = m32_rd(DATA + 0x20a0);
    check("a pattern's guest draw callback", draws > 0);
    if pat != 0 {
        unsafe { release(m32_host(pat)) }; // the context's fill keeps it until the fill changes
    }
    // CGContextSetCompositeOperation and CGContextSetCTM, cairo's private calls
    let set_gray: unsafe extern "C" fn(P, f64, f64) = host_fn(c"CGContextSetGrayFillColor");
    let get_ctm: unsafe extern "C" fn(P) -> Affine = host_fn(c"CGContextGetCTM");
    if !ctx.is_null() {
        unsafe {
            fill_space(ctx, gray());
            set_gray(ctx, 1.0, 1.0);
        }
        check(
            "a pattern's guest release callback",
            pat == 0 || m32_rd(DATA + 0x20a0) == draws + 1,
        );
        unsafe { fill_rect(ctx, CgRect::new(0.0, 0.0, 16.0, 1.0)) };
        let hctx = unsafe { m32_handle(ctx) };
        call(c"_CGContextSetCompositeOperation", &[hctx, 0]); // clear
        unsafe { fill_rect(ctx, CgRect::new(0.0, 0.0, 8.0, 1.0)) };
        check("CGContextSetCompositeOperation: clear", px(2) == 0 && px(12) == 255);
        let f = |x: f32| x.to_bits();
        call(c"_CGContextSetCTM", &[hctx, f(2.0), 0, 0, f(3.0), f(5.0), f(7.0)]);
        let t = unsafe { get_ctm(ctx) };
        check(
            "CGContextSetCTM",
            t.a == 2.0 && t.d == 3.0 && t.tx == 5.0 && t.ty == 7.0 && t.b == 0.0 && t.c == 0.0,
        );
    }
    // structures returned by guest callbacks: in EAX:EDX, and through a hidden pointer (a callback finds the guest
    // through the process's VM, as in a real run)
    unsafe { ocerz::vm::vm_install_handlers(vm()) };
    let callback = |at: u32, guest: &CStr, host: &CStr| unsafe {
        ocerz::m32_callback::m32_callback(at, guest.as_ptr(), host.as_ptr())
    };
    let size_fn = callback(SIZE_FN, c"{ff}()", c"{dd}()");
    let mut sz = CgSize::default();
    if !size_fn.is_null() {
        let size_fn: unsafe extern "C" fn() -> CgSize = unsafe { core::mem::transmute(size_fn) };
        sz = unsafe { size_fn() };
    }
    check(
        "a structure a guest callback returns in EAX:EDX",
        sz.width == 1.5 && sz.height == 2.5,
    );
    let rect_fn = callback(RECT_FN, c"{{ff}{ff}}()", c"{{dd}{dd}}()");
    let mut r = CgRect::default();
    if !rect_fn.is_null() {
        let rect_fn: unsafe extern "C" fn() -> CgRect = unsafe { core::mem::transmute(rect_fn) };
        r = unsafe { rect_fn() };
    }
    check(
        "a structure a guest callback returns through memory",
        r.origin.x == 1.0 && r.origin.y == 2.0 && r.size.width == 3.0 && r.size.height == 4.0,
    );
    let _ = (m32_h(0), m32_is_handle(0) as usize, core::ptr::null::<c_char>());
}
