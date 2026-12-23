//! QuickDraw for i386 guests (include/ocerz/m32.h), on CoreGraphics.  Apple silicon keeps QuickDraw's region,
//! rectangle and point math and cursor visibility (ApplicationServices still exports them, and
//! tools/sdkgen/headers/QuickDrawRetained.h declares them so they cross); ports, GWorlds, drawing, pen and text
//! state, cursors, the mouse and graphics devices are gone.  These specials keep the calls' documented contracts,
//! with the i386 structure layouts measured with clang -arch i386 against the SDK's QD headers (pack 2):
//!
//!   ports     a GrafPtr is the guest handle of a QdPort.  A window's port draws into a bitmap context the size of the
//!             window's content, whose pixels are in guest memory, and the window's content view draws that bitmap
//!             when it draws, through a kEventControlDraw handler installed the first time anything is drawn; every
//!             drawing call asks the view to redraw.  A GWorld's port is a bitmap context over guest pixels.
//!   pixels    32-bit ones are QuickDraw's xRGB in big-endian byte order, 16-bit ones x555, also big-endian, as they
//!             were on Intel Macs; PixMaps live in guest memory, so a program that writes pixels through
//!             GetPixBaseAddr draws.  Other depths are refused (cDepthErr).
//!   drawing   pens, lines, rectangle fills and frames, regions filled through HIShape, CopyBits between ports and
//!             PixMaps the program built itself, clipped to the clip region; the colors are RGB, the eight classic
//!             ones as Inside Macintosh gives them.  QDBeginCGContext hands out the port's own context, with
//!             CoreGraphics' coordinates.
//!   cursors   GetCursor's system cursors and SetCursor's arrow are NSCursor's; any other Cursor is made from its
//!             16x16 bits.  Color cursors (resources) are the arrow.
//!   devices   one GDevice per display, main first, with its bounds in global coordinates and a 32-bit PixMap.
//!
//! ponytail: transfer modes other than srcCopy copy, and text is not drawn (QuickDraw's text calls only keep the
//! port's state).  docs/m32.md, Limits.

use crate::cpu::Cpu;
use crate::m32::{M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_bridge::m32_log_once;
use crate::m32_handle::{m32_handle, m32_host, m32_is_handle};
use crate::m32_mem::{m32_calloc, m32_free, m32_malloc, m32_static_alloc};
use crate::m32_objcrt::{class, sel};
use crate::types::diag_write;
use crate::util::fn_ptr;
use crate::{diag, host_api, m32_handlers, m32_msg, m32_table};
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

type P = *mut c_void;

const NO_ERR: i32 = 0;
const PARAM_ERR: i32 = -50;
const DEPTH_ERR: i32 = -157;
const MEM_FULL_ERR: i32 = -108;

// guest structure offsets (i386, pack 2): Rect 8 (top, left, bottom, right), Point 4 (v, h), RGBColor 6, PixMap 50,
// BitMap 14, GDevice 62, Cursor 68
const PM_BASE: u32 = 0;
const PM_ROWBYTES: u32 = 4;
const PM_BOUNDS: u32 = 6;
const PM_HRES: u32 = 22;
const PM_VRES: u32 = 26;
const PM_TYPE: u32 = 30;
const PM_SIZE: u32 = 32;
const PM_CMPCOUNT: u32 = 34;
const PM_CMPSIZE: u32 = 36;
const PM_FORMAT: u32 = 38;
const PIXMAP_BYTES: u32 = 50;
const GD_TYPE: u32 = 4;
const GD_FLAGS: u32 = 20;
const GD_PMAP: u32 = 22;
const GD_NEXT: u32 = 30;
const GD_RECT: u32 = 34;
const GDEVICE_BYTES: u32 = 62;
const CURSOR_BYTES: usize = 68;
const CCRSR_BYTES: u32 = 96;

const fn four(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CgPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CgSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CgRect {
    pub origin: CgPoint,
    pub size: CgSize,
}

impl CgRect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            origin: CgPoint { x, y },
            size: CgSize { width, height },
        }
    }
}

#[repr(C)]
struct CgAffine([f64; 6]);

/// A QuickDraw point.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct QdPoint {
    pub v: i16,
    pub h: i16,
}

/// A QuickDraw rectangle.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct QdRect {
    pub top: i16,
    pub left: i16,
    pub bottom: i16,
    pub right: i16,
}

fn rd16(g: u32) -> i16 {
    // SAFETY: a guest address of the call's.
    unsafe { m32_h(g).cast::<i16>().read_unaligned() }
}

fn wr16(g: u32, v: i16) {
    // SAFETY: a guest address of the call's.
    unsafe { m32_h(g).cast::<i16>().write_unaligned(v) }
}

fn rd_rect(g: u32) -> QdRect {
    if g == 0 {
        return QdRect::default();
    }
    // SAFETY: a guest Rect.
    unsafe { m32_h(g).cast::<QdRect>().read_unaligned() }
}

fn wr_rect(g: u32, r: QdRect) {
    if g != 0 {
        // SAFETY: a guest Rect.
        unsafe { m32_h(g).cast::<QdRect>().write_unaligned(r) }
    }
}

fn wr_point(g: u32, h: i16, v: i16) {
    if g != 0 {
        wr16(g, v);
        wr16(g + 2, h);
    }
}

fn zero(g: u32, n: usize) {
    // SAFETY: a guest record of `n` bytes.
    unsafe { core::ptr::write_bytes(m32_h(g).cast::<u8>(), 0, n) }
}

fn guest_bytes(g: u32, n: usize) -> &'static [u8] {
    // SAFETY: a guest record of `n` bytes.
    unsafe { core::slice::from_raw_parts(m32_h(g).cast::<u8>(), n) }
}

fn put_bytes(g: u32, b: &[u8]) {
    // SAFETY: a guest record that large.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), m32_h(g).cast::<u8>(), b.len()) }
}

fn log_once(what: &CStr, name: &CStr) {
    // SAFETY: two C strings.
    unsafe { m32_log_once(what.as_ptr(), name.as_ptr()) }
}

// ---- the host functions, looked up once (ocerz links no frameworks) ----

host_api! {
    struct Cg {
        color_space: c"CGColorSpaceCreateDeviceRGB" = fn() -> P;
        color_space_release: c"CGColorSpaceRelease" = fn(P);
        bitmap: c"CGBitmapContextCreate" = fn(P, usize, usize, usize, usize, P, u32) -> P;
        context_release: c"CGContextRelease" = fn(P);
        save: c"CGContextSaveGState" = fn(P);
        restore: c"CGContextRestoreGState" = fn(P);
        concat: c"CGContextConcatCTM" = fn(P, CgAffine);
        translate: c"CGContextTranslateCTM" = fn(P, f64, f64);
        scale: c"CGContextScaleCTM" = fn(P, f64, f64);
        fill_color: c"CGContextSetRGBFillColor" = fn(P, f64, f64, f64, f64);
        stroke_color: c"CGContextSetRGBStrokeColor" = fn(P, f64, f64, f64, f64);
        fill_rect: c"CGContextFillRect" = fn(P, CgRect);
        line_width: c"CGContextSetLineWidth" = fn(P, f64);
        line_cap: c"CGContextSetLineCap" = fn(P, i32);
        begin_path: c"CGContextBeginPath" = fn(P);
        move_to: c"CGContextMoveToPoint" = fn(P, f64, f64);
        line_to: c"CGContextAddLineToPoint" = fn(P, f64, f64);
        stroke_path: c"CGContextStrokePath" = fn(P);
        fill_path: c"CGContextFillPath" = fn(P);
        antialias: c"CGContextSetShouldAntialias" = fn(P, u8);
        clip: c"CGContextClip" = fn(P);
        blend: c"CGContextSetBlendMode" = fn(P, i32);
        interpolation: c"CGContextSetInterpolationQuality" = fn(P, i32);
        context_image: c"CGBitmapContextCreateImage" = fn(P) -> P;
        sub_image: c"CGImageCreateWithImageInRect" = fn(P, CgRect) -> P;
        image: c"CGImageCreate" = fn(usize, usize, usize, usize, usize, P, u32, P, *const f64, u8, i32) -> P;
        image_release: c"CGImageRelease" = fn(P);
        draw_image: c"CGContextDrawImage" = fn(P, CgRect, P);
        provider: c"CGDataProviderCreateWithData" = fn(P, *const c_void, usize, P) -> P;
        provider_release: c"CGDataProviderRelease" = fn(P);
        event: c"CGEventCreate" = fn(P) -> P;
        event_location: c"CGEventGetLocation" = fn(P) -> CgPoint;
        active_displays: c"CGGetActiveDisplayList" = fn(u32, *mut u32, *mut u32) -> i32;
        main_display: c"CGMainDisplayID" = fn() -> u32;
        display_bounds: c"CGDisplayBounds" = fn(u32) -> CgRect;
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HiViewId {
    signature: u32,
    id: i32,
}

#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}

type EventHandler = unsafe extern "C" fn(P, P, P) -> i32;

// declared for 32-bit code alone, as the hidden HIToolbox calls tools/sdkgen crosses are: their documented prototypes
host_api! {
    struct Toolbox {
        window_bounds: c"GetWindowBounds" = fn(P, u16, *mut QdRect) -> i32;
        view_root: c"HIViewGetRoot" = fn(P) -> P;
        find_by_id: c"HIViewFindByID" = fn(P, HiViewId, *mut P) -> i32;
        needs_display: c"HIViewSetNeedsDisplay" = fn(P, u8) -> i32;
        install_handler: c"InstallEventHandler" = fn(P, EventHandler, u64, *const EventTypeSpec, P, *mut P) -> i32;
        control_target: c"GetControlEventTarget" = fn(P) -> P;
        event_param: c"GetEventParameter" = fn(P, u32, u32, *mut u32, u64, *mut u64, *mut c_void) -> i32;
        shape_with_rgn: c"HIShapeCreateWithQDRgn" = fn(P) -> P;
        shape_path: c"HIShapeReplacePathInCGContext" = fn(P, P) -> i32;
    }
}

host_api! {
    struct Regions {
        new: c"NewRgn" = fn() -> P;
        dispose: c"DisposeRgn" = fn(P);
        copy: c"CopyRgn" = fn(P, P);
        rect: c"RectRgn" = fn(P, *const QdRect);
        bounds: c"GetRegionBounds" = fn(P, *mut QdRect) -> *mut QdRect;
        is_rect: c"IsRegionRectangular" = fn(P) -> u8;
    }
}

struct Host {
    cg: Cg,
    hi: Toolbox,
    rgn: Regions,
    release: unsafe extern "C" fn(P),
    content_id: HiViewId,
    beep: Option<unsafe extern "C" fn()>,
}

fn open(path: &CStr) -> P {
    // SAFETY: a C string; the library stays loaded.
    unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) }
}

static HOST: LazyLock<Option<Host>> = LazyLock::new(|| {
    let cg = open(c"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics");
    let cf = open(c"/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation");
    let hi = open(c"/System/Library/Frameworks/Carbon.framework/Carbon");
    let services = open(c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices");
    let appkit = open(c"/System/Library/Frameworks/AppKit.framework/AppKit");
    let load = || {
        if [cg, cf, hi, services].iter().any(|h| h.is_null()) {
            return None;
        }
        // SAFETY: CFRelease's and NSBeep's prototypes; kHIViewWindowContentID is an HIViewID.
        unsafe {
            let id = libc::dlsym(hi, c"kHIViewWindowContentID".as_ptr()).cast::<HiViewId>();
            Some(Host {
                cg: Cg::load(cg)?,
                hi: Toolbox::load(hi)?,
                rgn: Regions::load(services)?,
                release: fn_ptr(libc::dlsym(cf, c"CFRelease".as_ptr()))?,
                content_id: *id.as_ref()?,
                beep: (!appkit.is_null())
                    .then(|| fn_ptr(libc::dlsym(appkit, c"NSBeep".as_ptr())))
                    .flatten(),
            })
        }
    };
    let host = load();
    if host.is_none() {
        diag!("ocerz: m32: QuickDraw: a CoreGraphics, HIToolbox or QuickDraw function is missing");
    }
    host
});

fn host() -> Option<&'static Host> {
    HOST.as_ref()
}

// ---- ports ----

/// A GrafPtr: a window's port, or a GWorld's.
struct QdPort {
    /// Whether it is a window's port, else a GWorld's.
    window: bool,
    win: P,
    /// The window's content view, once its draw handler is in.
    view: P,
    ctx: P,
    w: i32,
    h: i32,
    depth: i32,
    /// The guest pixel buffer.
    pixels: u32,
    rowbytes: u32,
    /// Allocated here, freed with the port.
    own_pixels: bool,
    /// The guest PixMapHandle: a master pointer to the PixMap after it.
    pixmap: u32,
    /// SetOrigin.
    oh: i16,
    ov: i16,
    clip: P,
    pen_h: i16,
    pen_v: i16,
    pen_w: i16,
    pen_ht: i16,
    fore: [f64; 3],
    back: [f64; 3],
    font: i16,
    size: i16,
    mode: i16,
    face: u8,
    guest: u32,
}

impl QdPort {
    fn new(clip: P, guest: u32) -> Self {
        let null = core::ptr::null_mut();
        Self {
            window: false,
            win: null,
            view: null,
            ctx: null,
            w: 0,
            h: 0,
            depth: 0,
            pixels: 0,
            rowbytes: 0,
            own_pixels: false,
            pixmap: 0,
            oh: 0,
            ov: 0,
            clip,
            pen_h: 0,
            pen_v: 0,
            pen_w: 1,
            pen_ht: 1,
            fore: [0.0; 3],
            back: [1.0; 3],
            font: 0,
            size: 12,
            mode: 0,
            face: 0,
            guest,
        }
    }

    /// The bounds in local coordinates.
    fn bounds(&self) -> QdRect {
        QdRect {
            top: self.ov,
            left: self.oh,
            bottom: (i32::from(self.ov) + self.h) as i16,
            right: (i32::from(self.oh) + self.w) as i16,
        }
    }
}

/// The live ports, and the disposed ones, kept so a stale GrafPtr never names freed memory and reused by the next.
/// Ports are leaked boxes, held by address.
#[derive(Default)]
struct Ports {
    live: Vec<usize>,
    dead: Vec<usize>,
}

static PORTS: LazyLock<Mutex<Ports>> = LazyLock::new(Mutex::default);
static G_CUR: AtomicUsize = AtomicUsize::new(0);
static G_CUR_GDEV: AtomicU32 = AtomicU32::new(0);
static G_QUIET: AtomicI32 = AtomicI32::new(0);

fn ports() -> MutexGuard<'static, Ports> {
    PORTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The port at address `p`.  As in C, one guest thread draws into a port at a time, and no caller holds two
/// references to one port.
fn deref(p: usize) -> &'static mut QdPort {
    // SAFETY: a leaked box of `ports`, never freed.
    unsafe { &mut *(p as *mut QdPort) }
}

fn find(pred: impl Fn(&QdPort) -> bool) -> Option<usize> {
    ports().live.iter().copied().find(|&p| pred(deref(p)))
}

fn port_addr(g: u32) -> Option<usize> {
    if g == 0 || m32_is_handle(g) == 0 {
        return None;
    }
    // SAFETY: a handle.
    let p = unsafe { m32_host(g) } as usize;
    ports().live.contains(&p).then_some(p)
}

fn port_of(g: u32) -> Option<&'static mut QdPort> {
    port_addr(g).map(deref)
}

fn current() -> Option<&'static mut QdPort> {
    let p = G_CUR.load(Relaxed);
    (p != 0).then(|| deref(p))
}

fn set_current(p: Option<&QdPort>) {
    G_CUR.store(p.map_or(0, |p| core::ptr::from_ref(p) as usize), Relaxed);
}

fn current_guest() -> u32 {
    current().map_or(0, |p| p.guest)
}

fn port_by_window(w: P) -> Option<usize> {
    find(|p| p.window && p.win == w)
}

fn port_by_pixmap(pm: u32) -> Option<usize> {
    find(|p| p.pixmap != 0 && m32_rd(p.pixmap) == pm)
}

/// A new port.
fn port_new(h: &Host) -> &'static mut QdPort {
    let reused = ports().dead.pop();
    let wide = QdRect {
        top: -32767,
        left: -32767,
        bottom: 32767,
        right: 32767,
    };
    // SAFETY: the region calls, on a region just made.
    let clip = unsafe {
        let clip = (h.rgn.new)();
        (h.rgn.rect)(clip, &wide);
        clip
    };
    let addr = match reused {
        Some(p) => {
            let guest = deref(p).guest;
            *deref(p) = QdPort::new(clip, guest);
            p
        }
        None => {
            let p = Box::into_raw(Box::new(QdPort::new(clip, 0)));
            // SAFETY: the port just boxed, kept for the life of the process.
            deref(p as usize).guest = unsafe { m32_handle(p.cast()) };
            p as usize
        }
    };
    ports().live.push(addr);
    deref(addr)
}

fn port_free(h: &Host, p: &'static mut QdPort) {
    let addr = core::ptr::from_mut(p) as usize;
    ports().live.retain(|&q| q != addr);
    G_CUR.compare_exchange(addr, 0, Relaxed, Relaxed).ok();
    // SAFETY: the context and region this port owns.
    unsafe {
        if !p.ctx.is_null() {
            (h.cg.context_release)(p.ctx);
        }
        (h.rgn.dispose)(p.clip);
    }
    if p.own_pixels {
        m32_free(p.pixels);
    }
    if p.pixmap != 0 {
        m32_free(m32_rd(p.pixmap));
        m32_free(p.pixmap);
    }
    let guest = p.guest;
    *p = QdPort::new(core::ptr::null_mut(), guest);
    ports().dead.push(addr);
}

/// A port's host window, or null: AGL draws into either (m32_agl.rs).
///
/// # Safety
///
/// None beyond a guest port value.
pub unsafe fn m32_qd_port_window(port: u32) -> *mut c_void {
    port_of(port)
        .filter(|p| p.window)
        .map_or(core::ptr::null_mut(), |p| p.win)
}

/// A GWorld's size and pixels: 1, or 0 for another port.
///
/// # Safety
///
/// Four writable words.
pub unsafe fn m32_qd_port_pixels(port: u32, w: *mut i32, h: *mut i32, rowbytes: *mut u32, pixels: *mut u32) -> i32 {
    let Some(p) = port_of(port).filter(|p| !p.window && !p.ctx.is_null()) else {
        return 0;
    };
    // SAFETY: per the contract.
    unsafe {
        *w = p.w;
        *h = p.h;
        *rowbytes = p.rowbytes;
        *pixels = p.pixels;
    }
    1
}

/// DisposeWindow takes the window's port with it (m32_carbon.rs calls this first).
///
/// # Safety
///
/// `window` a WindowRef or null.
pub unsafe fn m32_qd_window_gone(window: *mut c_void) {
    if window.is_null() {
        return;
    }
    if let (Some(h), Some(p)) = (host(), port_by_window(window)) {
        port_free(h, deref(p));
    }
}

/// CoreGraphics' bitmap info and bits per pixel for a QuickDraw pixel format, or `None` when CoreGraphics cannot draw
/// into it.
fn cg_info(format: u32) -> Option<(u32, usize)> {
    const SKIP_FIRST: u32 = 6;
    const ARGB: u32 = four(b"ARGB");
    const BGRA: u32 = four(b"BGRA");
    const L555: u32 = four(b"L555");
    match format {
        32 | ARGB => Some((SKIP_FIRST | 0x4000, 32)),
        BGRA => Some((SKIP_FIRST | 0x2000, 32)),
        16 => Some((SKIP_FIRST | 0x3000, 16)),
        L555 => Some((SKIP_FIRST | 0x1000, 16)),
        _ => None,
    }
}

/// The PixMap describing a port's pixels, written again whenever they move.
fn write_pixmap(p: &mut QdPort, format: u32) {
    if p.pixmap == 0 {
        p.pixmap = m32_malloc(4);
        m32_wr(p.pixmap, m32_malloc(PIXMAP_BYTES));
    }
    let pm = m32_rd(p.pixmap);
    zero(pm, PIXMAP_BYTES as usize);
    m32_wr(pm + PM_BASE, p.pixels);
    wr16(pm + PM_ROWBYTES, (0x8000 | (p.rowbytes & 0x3fff)) as i16);
    wr_rect(pm + PM_BOUNDS, p.bounds());
    m32_wr(pm + PM_HRES, 72 << 16);
    m32_wr(pm + PM_VRES, 72 << 16);
    wr16(pm + PM_TYPE, 16); // RGBDirect
    wr16(pm + PM_SIZE, p.depth as i16);
    wr16(pm + PM_CMPCOUNT, 3);
    wr16(pm + PM_CMPSIZE, if p.depth == 32 { 8 } else { 5 });
    m32_wr(pm + PM_FORMAT, format);
}

/// A bitmap context over pixels of w x h at a format, in guest memory (allocated when `pixels` is 0).
fn port_pixels(h: &Host, p: &mut QdPort, w: i32, height: i32, format: u32, mut pixels: u32, mut rowbytes: u32) -> i32 {
    let Some((info, bpp)) = cg_info(format).filter(|_| w > 0 && height > 0) else {
        return DEPTH_ERR;
    };
    if !p.ctx.is_null() {
        // SAFETY: the port's context.
        unsafe { (h.cg.context_release)(p.ctx) };
    }
    p.ctx = core::ptr::null_mut();
    if p.own_pixels {
        m32_free(p.pixels);
    }
    p.own_pixels = pixels == 0;
    if pixels == 0 {
        rowbytes = (w as u32 * bpp as u32 / 8 + 15) & !15;
        pixels = m32_calloc(rowbytes, height as u32);
        if pixels == 0 {
            return MEM_FULL_ERR;
        }
    }
    p.w = w;
    p.h = height;
    p.depth = bpp as i32;
    p.pixels = pixels;
    p.rowbytes = rowbytes;
    // SAFETY: the guest pixels, `rowbytes` by `height` of them.
    unsafe {
        let rgb = (h.cg.color_space)();
        let bits = if bpp == 32 { 8 } else { 5 };
        p.ctx = (h.cg.bitmap)(
            m32_h(pixels),
            w as usize,
            height as usize,
            bits,
            rowbytes as usize,
            rgb,
            info,
        );
        (h.cg.color_space_release)(rgb);
    }
    write_pixmap(p, format);
    if p.ctx.is_null() { PARAM_ERR } else { NO_ERR }
}

fn content_bounds(h: &Host, win: P) -> Option<QdRect> {
    let mut r = QdRect::default();
    // SAFETY: a window and a writable Rect; 33 is kWindowContentRgn.
    (unsafe { (h.hi.window_bounds)(win, 33, &mut r) } == 0).then_some(r)
}

/// A window's port follows its content's size.
fn window_size(p: &mut QdPort) {
    let Some(h) = host() else { return };
    let Some(r) = content_bounds(h, p.win) else { return };
    let (w, ht) = (
        i32::from(r.right) - i32::from(r.left),
        i32::from(r.bottom) - i32::from(r.top),
    );
    if w > 0 && ht > 0 && (w != p.w || ht != p.h || p.ctx.is_null()) && port_pixels(h, p, w, ht, 32, 0, 0) == NO_ERR {
        // a window's content starts erased, white
        // SAFETY: the port's own pixels.
        unsafe { core::ptr::write_bytes(m32_h(p.pixels).cast::<u8>(), 0xff, p.rowbytes as usize * ht as usize) };
    }
}

/// The window port follows its content, if it is a window's.
fn sized(p: &mut QdPort) {
    if p.window {
        window_size(p);
    }
}

unsafe extern "C" fn window_draw(_next: P, ev: P, data: P) -> i32 {
    const NOT_HANDLED: i32 = -9874;
    let Some(h) = host() else { return NOT_HANDLED };
    let p = deref(data as usize);
    let mut c: P = core::ptr::null_mut();
    let (name, none) = (four(b"cntx"), core::ptr::null_mut::<u64>());
    // SAFETY: the draw event of the port's content view; the image is released.
    unsafe {
        if p.ctx.is_null()
            || (h.hi.event_param)(ev, name, name, none.cast(), 8, none, (&raw mut c).cast()) != 0
            || c.is_null()
        {
            return NOT_HANDLED;
        }
        let img = (h.cg.context_image)(p.ctx);
        if img.is_null() {
            return NOT_HANDLED;
        }
        (h.cg.save)(c);
        // the view's context has its origin at the top left: flip so the image stands upright, its top at the top
        (h.cg.translate)(c, 0.0, p.h.into());
        (h.cg.scale)(c, 1.0, -1.0);
        (h.cg.draw_image)(c, CgRect::new(0.0, 0.0, p.w.into(), p.h.into()), img);
        (h.cg.restore)(c);
        (h.cg.image_release)(img);
    }
    0
}

/// After drawing into a window's port: the content view draws the port, now and whenever it redraws.
fn port_changed(h: &Host, p: &mut QdPort) {
    if !p.window || G_QUIET.load(Relaxed) != 0 {
        return;
    }
    // SAFETY: the window's views; the handler's data is this port, which is never freed.
    unsafe {
        if p.view.is_null() {
            let mut content = core::ptr::null_mut();
            (h.hi.find_by_id)((h.hi.view_root)(p.win), h.content_id, &mut content);
            if content.is_null() {
                return;
            }
            static DRAW: EventTypeSpec = EventTypeSpec {
                class: four(b"cntl"),
                kind: 4,
            };
            let data = core::ptr::from_mut(p).cast();
            let target = (h.hi.control_target)(content);
            (h.hi.install_handler)(target, window_draw, 1, &DRAW, data, core::ptr::null_mut());
            p.view = content;
        }
        (h.hi.needs_display)(p.view, 1);
    }
}

/// The port's context, ready for a QuickDraw call in local coordinates and clipped to the clip region, then `f` on it,
/// then the context restored and the view told.  Does nothing without a context.
fn draw(p: &mut QdPort, f: impl FnOnce(&Host, &QdPort, P)) {
    let Some(h) = host() else { return };
    sized(p);
    let ctx = p.ctx;
    if ctx.is_null() {
        return;
    }
    // SAFETY: the port's context and clip region; the shape is released.
    unsafe {
        (h.cg.save)(ctx);
        // local QuickDraw coordinates (top left, past SetOrigin) to the bitmap's (bottom left)
        let flip = CgAffine([1.0, 0.0, 0.0, -1.0, -f64::from(p.oh), f64::from(p.h) + f64::from(p.ov)]);
        (h.cg.concat)(ctx, flip);
        (h.cg.antialias)(ctx, 0);
        let mut b = QdRect::default();
        (h.rgn.bounds)(p.clip, &mut b);
        let all = p.bounds();
        if !((h.rgn.is_rect)(p.clip) != 0
            && b.left <= p.oh
            && b.top <= p.ov
            && b.right >= all.right
            && b.bottom >= all.bottom)
        {
            let shape = (h.hi.shape_with_rgn)(p.clip);
            if !shape.is_null() {
                (h.hi.shape_path)(shape, ctx);
                (h.cg.clip)(ctx);
                (h.release)(shape);
            }
        }
        f(h, p, ctx);
        (h.cg.restore)(ctx);
    }
    port_changed(h, p);
}

fn cgrect(r: QdRect) -> CgRect {
    CgRect::new(
        r.left.into(),
        r.top.into(),
        (r.right - r.left).into(),
        (r.bottom - r.top).into(),
    )
}

// ---- GetPort, SetPort and the window's port ----

fn port_for_window(w: P) -> Option<&'static mut QdPort> {
    if w.is_null() {
        return None;
    }
    let h = host()?;
    if let Some(p) = port_by_window(w) {
        return Some(deref(p));
    }
    let p = port_new(h);
    p.window = true;
    p.win = w;
    window_size(p);
    Some(p)
}

fn window_port(gwin: u32) -> Option<&'static mut QdPort> {
    // SAFETY: the guest's WindowRef.
    port_for_window(unsafe { m32_host(gwin) })
}

/// For Carbon events (m32_carbon.rs): a window's port.
///
/// # Safety
///
/// `window` a WindowRef or null.
pub unsafe fn m32_qd_window_port(window: *mut c_void) -> u32 {
    port_for_window(window).map_or(0, |p| p.guest)
}

/// The current port.
pub fn m32_qd_current_port() -> u32 {
    current_guest()
}

/// SetPort, ignoring what is no port.
pub fn m32_qd_set_current_port(port: u32) {
    let p = port_of(port);
    if p.is_some() || port == 0 {
        set_current(p.as_deref());
    }
}

/// A user pane's draw procedure draws into its window's port from inside the pane's own draw: asking the content view to
/// redraw then would draw again at every frame.
pub fn m32_qd_quiet(on: i32) {
    G_QUIET.fetch_add(if on != 0 { 1 } else { -1 }, Relaxed);
}

/// The window port's pixels at a rectangle (QuickDraw's local coordinates), drawn into a view's context whose origin is
/// that rectangle's top left (an HIView's, flipped).
///
/// # Safety
///
/// `window` a WindowRef or null, `cg_context` a CGContextRef or null.
pub unsafe fn m32_qd_show_window_rect(window: *mut c_void, cg_context: *mut c_void, x: f64, y: f64, w: f64, h: f64) {
    let port = (!window.is_null()).then(|| port_by_window(window)).flatten().map(deref);
    let (Some(host), Some(p), false) = (host(), port, cg_context.is_null()) else {
        return;
    };
    if p.ctx.is_null() {
        return;
    }
    let r = CgRect::new(x, y, w, h);
    let c = cg_context;
    // SAFETY: the port's context and the view's; the images are released.
    unsafe {
        let whole = (host.cg.context_image)(p.ctx);
        if whole.is_null() {
            return;
        }
        let part = (host.cg.sub_image)(whole, r);
        if !part.is_null() {
            (host.cg.save)(c);
            (host.cg.translate)(c, 0.0, h);
            (host.cg.scale)(c, 1.0, -1.0);
            (host.cg.draw_image)(c, CgRect::new(0.0, 0.0, w, h), part);
            (host.cg.restore)(c);
            (host.cg.image_release)(part);
        }
        (host.cg.image_release)(whole);
    }
}

m32_handlers! {
    fn qd_get_window_port(vm, cpu) {
        let p = window_port(m32_arg(cpu, 0));
        m32_ok(cpu, p.map_or(0, |p| p.guest))
    }

    fn qd_set_port_window_port(vm, cpu) {
        if let Some(p) = window_port(m32_arg(cpu, 0)) {
            set_current(Some(p));
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_window_from_port(vm, cpu) {
        let win = port_of(m32_arg(cpu, 0)).filter(|p| p.window).map(|p| p.win);
        m32_ok(cpu, win.map_or(0, |w| m32_handle(w)))
    }

    fn qd_is_valid_port(vm, cpu) {
        m32_ok(cpu, port_addr(m32_arg(cpu, 0)).is_some().into())
    }

    fn qd_get_port(vm, cpu) {
        if m32_arg(cpu, 0) != 0 {
            m32_wr(m32_arg(cpu, 0), current_guest());
        }
        m32_ok(cpu, 0)
    }

    fn qd_set_port(vm, cpu) {
        m32_qd_set_current_port(m32_arg(cpu, 0));
        m32_ok(cpu, 0)
    }

    fn qd_get_qd_globals_the_port(vm, cpu) {
        m32_ok(cpu, current_guest())
    }

    fn qd_qd_swap_port(vm, cpu) {
        let was = G_CUR.load(Relaxed);
        let now = port_addr(m32_arg(cpu, 0)).unwrap_or(0);
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), current_guest());
        }
        G_CUR.store(now, Relaxed);
        m32_ok(cpu, (now != was).into())
    }

    fn qd_get_port_bounds(vm, cpu) {
        let p = port_of(m32_arg(cpu, 0));
        let r = p.map_or_else(QdRect::default, |p| {
            sized(p);
            p.bounds()
        });
        wr_rect(m32_arg(cpu, 1), r);
        m32_ok(cpu, m32_arg(cpu, 1))
    }

    fn qd_set_origin(vm, cpu) {
        if let Some(p) = current() {
            p.oh = m32_arg(cpu, 0) as i16;
            p.ov = m32_arg(cpu, 1) as i16;
            if p.pixmap != 0 {
                wr_rect(m32_rd(p.pixmap) + PM_BOUNDS, p.bounds());
            }
        }
        m32_ok(cpu, 0)
    }
}

/// The content's top left in global coordinates, minus the origin: local + this = global.
fn to_global(p: Option<&QdPort>) -> (i32, i32) {
    let Some(p) = p.filter(|p| p.window) else { return (0, 0) };
    let r = host().and_then(|h| content_bounds(h, p.win));
    r.map_or((0, 0), |r| {
        (i32::from(r.left) - i32::from(p.oh), i32::from(r.top) - i32::from(p.ov))
    })
}

/// Moves the guest Point at `g` by (dh, dv).
fn shift_point(g: u32, dh: i32, dv: i32) {
    if g != 0 {
        let h = (i32::from(rd16(g + 2)) + dh) as i16;
        let v = (i32::from(rd16(g)) + dv) as i16;
        wr_point(g, h, v);
    }
}

m32_handlers! {
    fn qd_local_to_global(vm, cpu) {
        let (dh, dv) = to_global(current().as_deref());
        shift_point(m32_arg(cpu, 0), dh, dv);
        m32_ok(cpu, 0)
    }

    fn qd_global_to_local(vm, cpu) {
        let (dh, dv) = to_global(current().as_deref());
        shift_point(m32_arg(cpu, 0), -dh, -dv);
        m32_ok(cpu, 0)
    }
}

// ---- clip ----

/// Copies one region to another, when the port and the handle are there.
fn copy_region(p: Option<&QdPort>, g: u32, into_port: bool) {
    let (Some(h), Some(p)) = (host(), p) else { return };
    if g == 0 {
        return;
    }
    // SAFETY: the port's clip region and the guest's region handle.
    unsafe {
        let other = m32_host(g);
        let (src, dst) = if into_port { (other, p.clip) } else { (p.clip, other) };
        (h.rgn.copy)(src, dst);
    }
}

fn set_region_rect(rgn: P, r: &QdRect) {
    if let Some(h) = host() {
        // SAFETY: a region and a Rect.
        unsafe { (h.rgn.rect)(rgn, r) };
    }
}

m32_handlers! {
    fn qd_get_clip(vm, cpu) {
        copy_region(current().as_deref(), m32_arg(cpu, 0), false);
        m32_ok(cpu, 0)
    }

    fn qd_set_clip(vm, cpu) {
        copy_region(current().as_deref(), m32_arg(cpu, 0), true);
        m32_ok(cpu, 0)
    }

    fn qd_clip_rect(vm, cpu) {
        let r = rd_rect(m32_arg(cpu, 0));
        if let Some(p) = current()
            && m32_arg(cpu, 0) != 0
        {
            set_region_rect(p.clip, &r);
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_port_clip_region(vm, cpu) {
        copy_region(port_of(m32_arg(cpu, 0)).as_deref(), m32_arg(cpu, 1), false);
        m32_ok(cpu, m32_arg(cpu, 1))
    }

    fn qd_set_port_clip_region(vm, cpu) {
        copy_region(port_of(m32_arg(cpu, 0)).as_deref(), m32_arg(cpu, 1), true);
        m32_ok(cpu, 0)
    }

    fn qd_get_port_visible_region(vm, cpu) {
        if let Some(p) = port_of(m32_arg(cpu, 0))
            && m32_arg(cpu, 1) != 0
        {
            sized(p);
            set_region_rect(m32_host(m32_arg(cpu, 1)), &p.bounds());
        }
        m32_ok(cpu, m32_arg(cpu, 1))
    }
}

// ---- GWorlds and PixMaps ----

/// # Safety
///
/// `cpu` at the call.
unsafe fn new_gworld(cpu: *mut Cpu, out: u32, format: u32, bounds: u32, pixels: u32, rowbytes: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let Some(h) = host().filter(|_| out != 0 && bounds != 0) else {
            return m32_ok(cpu, PARAM_ERR as u32);
        };
        let b = rd_rect(bounds);
        let p = port_new(h);
        p.oh = b.left;
        p.ov = b.top;
        let (w, ht) = (
            i32::from(b.right) - i32::from(b.left),
            i32::from(b.bottom) - i32::from(b.top),
        );
        let err = port_pixels(h, p, w, ht, format, pixels, rowbytes);
        if err != NO_ERR {
            port_free(h, p);
            m32_wr(out, 0);
            return m32_ok(cpu, err as u32);
        }
        m32_wr(out, p.guest);
        m32_ok(cpu, NO_ERR as u32)
    }
}

m32_handlers! {
    /// NewGWorld(GWorldPtr *, short depth, const Rect *, CTabHandle, GDHandle, GWorldFlags): depth 0 is the main
    /// device's, 32.
    fn qd_new_gworld(vm, cpu) {
        let depth = m32_arg(cpu, 1) as i16;
        if ![0, 32, 16].contains(&depth) {
            log_once(c"QuickDraw: a GWorld of a depth other than 16 or 32 bits (cDepthErr):", c"NewGWorld");
            if m32_arg(cpu, 0) != 0 {
                m32_wr(m32_arg(cpu, 0), 0);
            }
            return m32_ok(cpu, DEPTH_ERR as u32);
        }
        new_gworld(cpu, m32_arg(cpu, 0), if depth == 16 { 16 } else { 32 }, m32_arg(cpu, 2), 0, 0)
    }

    /// NewGWorldFromPtr(GWorldPtr *, OSType pixelFormat, const Rect *, CTabHandle, GDHandle, GWorldFlags, Ptr, long).
    fn qd_new_gworld_from_ptr(vm, cpu) {
        let a = |n| m32_arg(cpu, n);
        new_gworld(cpu, a(0), a(1), a(2), a(6), a(7))
    }

    /// UpdateGWorld(GWorldPtr *, short depth, const Rect *, CTabHandle, GDHandle, GWorldFlags): new pixels when the
    /// bounds changed, reported as reallocPix.
    fn qd_update_gworld(vm, cpu) {
        let p = (m32_arg(cpu, 0) != 0).then(|| port_of(m32_rd(m32_arg(cpu, 0)))).flatten();
        let (Some(h), Some(p)) = (host(), p) else { return m32_ok(cpu, PARAM_ERR as u32) };
        let b = rd_rect(m32_arg(cpu, 2));
        let depth = match m32_arg(cpu, 1) as i16 {
            0 => p.depth,
            d => d.into(),
        };
        let (w, ht) = (i32::from(b.right) - i32::from(b.left), i32::from(b.bottom) - i32::from(b.top));
        p.oh = b.left;
        p.ov = b.top;
        if w == p.w && ht == p.h && depth == p.depth {
            write_pixmap(p, p.depth as u32);
            return m32_ok(cpu, 0);
        }
        let err = port_pixels(h, p, w, ht, if depth == 16 { 16 } else { 32 }, 0, 0);
        m32_ok(cpu, if err != NO_ERR { err as u32 } else { 1 /* reallocPix */ })
    }

    fn qd_dispose_gworld(vm, cpu) {
        if let (Some(h), Some(p)) = (host(), port_of(m32_arg(cpu, 0)))
            && !p.window
        {
            port_free(h, p);
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_gworld(vm, cpu) {
        if m32_arg(cpu, 0) != 0 {
            m32_wr(m32_arg(cpu, 0), current_guest());
        }
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), G_CUR_GDEV.load(Relaxed));
        }
        m32_ok(cpu, 0)
    }

    fn qd_set_gworld(vm, cpu) {
        m32_qd_set_current_port(m32_arg(cpu, 0));
        if m32_arg(cpu, 1) != 0 {
            G_CUR_GDEV.store(m32_arg(cpu, 1), Relaxed);
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_gworld_pix_map(vm, cpu) {
        let pm = port_of(m32_arg(cpu, 0)).map_or(0, |p| {
            sized(p);
            p.pixmap
        });
        m32_ok(cpu, pm)
    }

    /// The PixMap a port's pixels are, as CopyBits takes it.
    fn qd_get_port_bit_map_for_copy_bits(vm, cpu) {
        let pm = port_of(m32_arg(cpu, 0)).map_or(0, |p| {
            sized(p);
            if p.pixmap != 0 { m32_rd(p.pixmap) } else { 0 }
        });
        m32_ok(cpu, pm)
    }

    fn qd_lock_pixels(vm, cpu) {
        m32_ok(cpu, (m32_arg(cpu, 0) != 0).into())
    }

    fn qd_ok0(vm, cpu) {
        m32_ok(cpu, 0)
    }
}

/// The record a guest handle names, or 0.
fn master(g: u32) -> u32 {
    if g != 0 { m32_rd(g) } else { 0 }
}

m32_handlers! {
    fn qd_get_pix_base_addr(vm, cpu) {
        let pm = master(m32_arg(cpu, 0));
        m32_ok(cpu, if pm != 0 { m32_rd(pm + PM_BASE) } else { 0 })
    }

    fn qd_get_pix_row_bytes(vm, cpu) {
        let pm = master(m32_arg(cpu, 0));
        if pm == 0 {
            return m32_ok(cpu, 0);
        }
        let rb = port_by_pixmap(pm).map_or_else(|| (rd16(pm + PM_ROWBYTES) & 0x3fff) as u32, |p| deref(p).rowbytes);
        m32_ok(cpu, rb)
    }

    fn qd_get_pix_depth(vm, cpu) {
        let pm = master(m32_arg(cpu, 0));
        m32_ok(cpu, if pm != 0 { i32::from(rd16(pm + PM_SIZE)) as u32 } else { 0 })
    }
}

// ---- pens, colors and shapes ----

fn classic_color(c: i32, rgb: &mut [f64; 3]) {
    const K: [(i32, [u16; 3]); 8] = [
        (33, [0, 0, 0]),
        (30, [0xffff, 0xffff, 0xffff]),
        (205, [0xdd6b, 0x08c2, 0x06a2]),
        (341, [0, 0x8000, 0x11b0]),
        (409, [0, 0, 0xd400]),
        (273, [0x0241, 0xab54, 0xeaff]),
        (137, [0xf2d7, 0x0856, 0x84ec]),
        (69, [0xfc00, 0xf37d, 0x052f]),
    ];
    if let Some((_, v)) = K.iter().find(|k| k.0 == c) {
        *rgb = v.map(|v| f64::from(v) / 65535.0);
    }
}

fn read_rgb(g: u32) -> [f64; 3] {
    core::array::from_fn(|i| f64::from(rd16(g + 2 * i as u32) as u16) / 65535.0)
}

fn write_rgb(g: u32, rgb: &[f64; 3]) {
    for (i, v) in rgb.iter().enumerate() {
        wr16(g + 2 * i as u32, (v * 65535.0 + 0.5) as u16 as i16);
    }
}

m32_handlers! {
    fn qd_fore_color(vm, cpu) {
        if let Some(p) = current() {
            classic_color(m32_arg(cpu, 0) as i32, &mut p.fore);
        }
        m32_ok(cpu, 0)
    }

    fn qd_back_color(vm, cpu) {
        if let Some(p) = current() {
            classic_color(m32_arg(cpu, 0) as i32, &mut p.back);
        }
        m32_ok(cpu, 0)
    }

    fn qd_rgb_fore_color(vm, cpu) {
        if let Some(p) = current()
            && m32_arg(cpu, 0) != 0
        {
            p.fore = read_rgb(m32_arg(cpu, 0));
        }
        m32_ok(cpu, 0)
    }

    fn qd_rgb_back_color(vm, cpu) {
        if let Some(p) = current()
            && m32_arg(cpu, 0) != 0
        {
            p.back = read_rgb(m32_arg(cpu, 0));
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_fore_color(vm, cpu) {
        if let Some(p) = current()
            && m32_arg(cpu, 0) != 0
        {
            write_rgb(m32_arg(cpu, 0), &p.fore);
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_back_color(vm, cpu) {
        if let Some(p) = current()
            && m32_arg(cpu, 0) != 0
        {
            write_rgb(m32_arg(cpu, 0), &p.back);
        }
        m32_ok(cpu, 0)
    }

    fn qd_pen_size(vm, cpu) {
        if let Some(p) = current() {
            p.pen_w = m32_arg(cpu, 0) as i16;
            p.pen_ht = m32_arg(cpu, 1) as i16;
        }
        m32_ok(cpu, 0)
    }

    fn qd_pen_normal(vm, cpu) {
        if let Some(p) = current() {
            p.pen_w = 1;
            p.pen_ht = 1;
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_pen(vm, cpu) {
        if let Some(p) = current() {
            wr_point(m32_arg(cpu, 0), p.pen_h, p.pen_v);
        }
        m32_ok(cpu, 0)
    }

    fn qd_move_to(vm, cpu) {
        if let Some(p) = current() {
            p.pen_h = m32_arg(cpu, 0) as i16;
            p.pen_v = m32_arg(cpu, 1) as i16;
        }
        m32_ok(cpu, 0)
    }

    fn qd_move(vm, cpu) {
        if let Some(p) = current() {
            p.pen_h = p.pen_h.wrapping_add(m32_arg(cpu, 0) as i16);
            p.pen_v = p.pen_v.wrapping_add(m32_arg(cpu, 1) as i16);
        }
        m32_ok(cpu, 0)
    }
}

/// QuickDraw's pen hangs below and right of its location: a one-pixel pen covers the pixel at (h, v).
fn line_to(to_h: i16, to_v: i16) {
    let Some(p) = current() else { return };
    // SAFETY: the context `draw` prepared.
    draw(p, |host, p, c| unsafe {
        let (ox, oy) = (f64::from(p.pen_w) / 2.0, f64::from(p.pen_ht) / 2.0);
        (host.cg.stroke_color)(c, p.fore[0], p.fore[1], p.fore[2], 1.0);
        (host.cg.line_width)(c, p.pen_w.max(p.pen_ht).into());
        (host.cg.line_cap)(c, 2 /* square */);
        (host.cg.begin_path)(c);
        (host.cg.move_to)(c, f64::from(p.pen_h) + ox, f64::from(p.pen_v) + oy);
        (host.cg.line_to)(c, f64::from(to_h) + ox, f64::from(to_v) + oy);
        (host.cg.stroke_path)(c);
    });
    p.pen_h = to_h;
    p.pen_v = to_v;
}

fn fill_rect(gr: u32, back: bool, invert: bool) {
    let r = rd_rect(gr);
    let Some(p) = current().filter(|_| gr != 0) else { return };
    // SAFETY: the context `draw` prepared.
    draw(p, |host, p, c| unsafe {
        let rgb = if back { p.back } else { p.fore };
        if invert {
            (host.cg.blend)(c, 10 /* difference */);
            (host.cg.fill_color)(c, 1.0, 1.0, 1.0, 1.0);
        } else {
            (host.cg.fill_color)(c, rgb[0], rgb[1], rgb[2], 1.0);
        }
        (host.cg.fill_rect)(c, cgrect(r));
    });
}

fn fill_rgn(grgn: u32, back: bool) {
    let Some(p) = current().filter(|_| grgn != 0) else {
        return;
    };
    // SAFETY: the context `draw` prepared, the guest's region and a shape released here.
    draw(p, |host, p, c| unsafe {
        let shape = (host.hi.shape_with_rgn)(m32_host(grgn));
        if !shape.is_null() {
            let rgb = if back { p.back } else { p.fore };
            (host.cg.fill_color)(c, rgb[0], rgb[1], rgb[2], 1.0);
            (host.hi.shape_path)(shape, c);
            (host.cg.fill_path)(c);
            (host.release)(shape);
        }
    });
}

m32_handlers! {
    fn qd_line_to(vm, cpu) {
        line_to(m32_arg(cpu, 0) as i16, m32_arg(cpu, 1) as i16);
        m32_ok(cpu, 0)
    }

    fn qd_line(vm, cpu) {
        if let Some(p) = current() {
            let h = p.pen_h.wrapping_add(m32_arg(cpu, 0) as i16);
            let v = p.pen_v.wrapping_add(m32_arg(cpu, 1) as i16);
            line_to(h, v);
        }
        m32_ok(cpu, 0)
    }

    fn qd_paint_rect(vm, cpu) {
        fill_rect(m32_arg(cpu, 0), false, false);
        m32_ok(cpu, 0)
    }

    fn qd_erase_rect(vm, cpu) {
        fill_rect(m32_arg(cpu, 0), true, false);
        m32_ok(cpu, 0)
    }

    fn qd_invert_rect(vm, cpu) {
        fill_rect(m32_arg(cpu, 0), false, true);
        m32_ok(cpu, 0)
    }

    fn qd_frame_rect(vm, cpu) {
        let r = rd_rect(m32_arg(cpu, 0));
        if let Some(p) = current().filter(|_| m32_arg(cpu, 0) != 0) {
            draw(p, |host, p, c| {
                (host.cg.fill_color)(c, p.fore[0], p.fore[1], p.fore[2], 1.0);
                let (pw, ph) = (f64::from(p.pen_w), f64::from(p.pen_ht));
                let CgRect { origin: CgPoint { x, y }, size: CgSize { width, height } } = cgrect(r);
                let (right, bottom) = (f64::from(r.right), f64::from(r.bottom));
                (host.cg.fill_rect)(c, CgRect::new(x, y, width, ph));
                (host.cg.fill_rect)(c, CgRect::new(x, bottom - ph, width, ph));
                (host.cg.fill_rect)(c, CgRect::new(x, y, pw, height));
                (host.cg.fill_rect)(c, CgRect::new(right - pw, y, pw, height));
            });
        }
        m32_ok(cpu, 0)
    }

    fn qd_paint_rgn(vm, cpu) {
        fill_rgn(m32_arg(cpu, 0), false);
        m32_ok(cpu, 0)
    }

    fn qd_erase_rgn(vm, cpu) {
        fill_rgn(m32_arg(cpu, 0), true);
        m32_ok(cpu, 0)
    }
}

// ---- CopyBits ----

/// An image of a BitMap or PixMap the program described itself, 16 or 32 bits deep, and its bounds.
fn foreign_image(h: &Host, bm: u32) -> (P, QdRect) {
    let rb = rd16(bm + PM_ROWBYTES);
    let bounds = rd_rect(bm + PM_BOUNDS);
    let none = (core::ptr::null_mut(), bounds);
    if rb as u16 & 0x8000 == 0 {
        return none; // a 1-bit BitMap
    }
    let depth = rd16(bm + PM_SIZE);
    let format = m32_rd(bm + PM_FORMAT);
    let info = cg_info(if format != 0 { format } else { i32::from(depth) as u32 });
    let w = i32::from(bounds.right) - i32::from(bounds.left);
    let ht = i32::from(bounds.bottom) - i32::from(bounds.top);
    let base = m32_rd(bm + PM_BASE);
    let Some((info, bpp)) = info.filter(|_| w > 0 && ht > 0 && base != 0) else {
        return none;
    };
    let (w, ht, rowbytes) = (w as usize, ht as usize, (rb as u16 & 0x3fff) as usize);
    let null = core::ptr::null_mut();
    // SAFETY: the guest's pixels; the color space and provider are released, the image keeps them.
    unsafe {
        let dp = (h.cg.provider)(null, m32_h(base), rowbytes * ht, null);
        let rgb = (h.cg.color_space)();
        let bits = if bpp == 32 { 8 } else { 5 };
        let img = (h.cg.image)(w, ht, bits, bpp, rowbytes, rgb, info, dp, core::ptr::null(), 0, 0);
        (h.cg.color_space_release)(rgb);
        (h.cg.provider_release)(dp);
        (img, bounds)
    }
}

/// CopyBits(const BitMap *src, const BitMap *dst, const Rect *srcRect, const Rect *dstRect, short mode, RgnHandle
/// mask): the source's pixels in srcRect, in its own coordinates, drawn into dstRect in the destination's.  The
/// destination is a port; the source a port or a PixMap the program built.
fn copy_bits(src_bm: u32, dst_bm: u32, src_rect: u32, dst_rect: u32, mode: i16) {
    let Some(h) = host() else { return };
    let src = port_by_pixmap(src_bm);
    let Some(dst) = port_by_pixmap(dst_bm) else {
        log_once(
            c"QuickDraw: CopyBits into pixels that are no port's, not drawn:",
            c"CopyBits",
        );
        return;
    };
    if mode != 0 && mode != 64 {
        log_once(
            c"QuickDraw: CopyBits transfer modes other than srcCopy copy:",
            c"CopyBits",
        );
    }
    let (sr, dr) = (rd_rect(src_rect), rd_rect(dst_rect));
    let (whole, sb) = match src {
        Some(src) => {
            let src = deref(src);
            sized(src);
            // SAFETY: the source port's context.
            let img = if src.ctx.is_null() {
                src.ctx
            } else {
                // SAFETY: the source's own context, not null.
                unsafe { (h.cg.context_image)(src.ctx) }
            };
            (img, src.bounds())
        }
        None => foreign_image(h, src_bm),
    };
    if whole.is_null() {
        log_once(
            c"QuickDraw: CopyBits from pixels it cannot read (a 1-bit BitMap or another depth):",
            c"CopyBits",
        );
        return;
    }
    let part_rect = CgRect::new(
        f64::from(sr.left) - f64::from(sb.left),
        f64::from(sr.top) - f64::from(sb.top),
        f64::from(sr.right) - f64::from(sr.left),
        f64::from(sr.bottom) - f64::from(sr.top),
    );
    // SAFETY: the image just made; both are released.
    let part = unsafe { (h.cg.sub_image)(whole, part_rect) };
    if !part.is_null() {
        let was = G_CUR.swap(dst, Relaxed);
        // SAFETY: the context `draw` prepared; dstRect drawn upright.
        draw(deref(dst), |h, _, c| unsafe {
            (h.cg.blend)(c, 17 /* copy */);
            (h.cg.save)(c);
            (h.cg.translate)(c, dr.left.into(), dr.bottom.into());
            (h.cg.scale)(c, 1.0, -1.0);
            (h.cg.interpolation)(c, 1 /* none */);
            let (w, ht) = (f64::from(dr.right - dr.left), f64::from(dr.bottom - dr.top));
            (h.cg.draw_image)(c, CgRect::new(0.0, 0.0, w, ht), part);
            (h.cg.restore)(c);
        });
        G_CUR.store(was, Relaxed);
        // SAFETY: the sub-image.
        unsafe { (h.cg.image_release)(part) };
    }
    // SAFETY: the source image.
    unsafe { (h.cg.image_release)(whole) };
}

m32_handlers! {
    fn qd_copy_bits(vm, cpu) {
        let a = |n| m32_arg(cpu, n);
        copy_bits(a(0), a(1), a(2), a(3), a(4) as i16);
        m32_ok(cpu, 0)
    }

    // ---- CoreGraphics on a port ----

    /// QDBeginCGContext(CGrafPtr, CGContextRef *): the port's own context, CoreGraphics' coordinates (origin at the
    /// bottom left of the port).
    fn qd_qd_begin_cg_context(vm, cpu) {
        let mut p = port_of(m32_arg(cpu, 0));
        if let Some(p) = &mut p {
            sized(p);
        }
        let out = m32_arg(cpu, 1);
        let (Some(h), Some(p)) = (host(), p.filter(|p| !p.ctx.is_null() && out != 0)) else {
            return m32_ok(cpu, PARAM_ERR as u32);
        };
        (h.cg.save)(p.ctx);
        m32_wr(out, m32_handle(p.ctx));
        m32_ok(cpu, NO_ERR as u32)
    }

    fn qd_qd_end_cg_context(vm, cpu) {
        let p = port_of(m32_arg(cpu, 0)).filter(|p| !p.ctx.is_null());
        let (Some(h), Some(p)) = (host(), p) else { return m32_ok(cpu, PARAM_ERR as u32) };
        (h.cg.restore)(p.ctx);
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), 0);
        }
        port_changed(h, p);
        m32_ok(cpu, NO_ERR as u32)
    }

    fn qd_qd_flush_port_buffer(vm, cpu) {
        if let (Some(h), Some(p)) = (host(), port_of(m32_arg(cpu, 0))) {
            port_changed(h, p);
        }
        m32_ok(cpu, 0)
    }

    fn qd_true(vm, cpu) {
        m32_ok(cpu, 1)
    }

    // ---- text state: kept, not drawn ----

    fn qd_text_font(vm, cpu) {
        if let Some(p) = current() {
            p.font = m32_arg(cpu, 0) as i16;
        }
        m32_ok(cpu, 0)
    }

    fn qd_text_face(vm, cpu) {
        if let Some(p) = current() {
            p.face = m32_arg(cpu, 0) as u8;
        }
        m32_ok(cpu, 0)
    }

    fn qd_text_size(vm, cpu) {
        if let Some(p) = current() {
            p.size = m32_arg(cpu, 0) as i16;
        }
        m32_ok(cpu, 0)
    }

    fn qd_text_mode(vm, cpu) {
        if let Some(p) = current() {
            p.mode = m32_arg(cpu, 0) as i16;
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_port_text_font(vm, cpu) {
        let v = port_of(m32_arg(cpu, 0)).map_or(0, |p| p.font);
        m32_ok(cpu, i32::from(v) as u32)
    }

    fn qd_get_port_text_face(vm, cpu) {
        let v = port_of(m32_arg(cpu, 0)).map_or(0, |p| p.face);
        m32_ok(cpu, v.into())
    }

    fn qd_get_port_text_size(vm, cpu) {
        let v = port_of(m32_arg(cpu, 0)).map_or(0, |p| p.size);
        m32_ok(cpu, i32::from(v) as u32)
    }

    fn qd_get_port_text_mode(vm, cpu) {
        let v = port_of(m32_arg(cpu, 0)).map_or(0, |p| p.mode);
        m32_ok(cpu, i32::from(v) as u32)
    }
}

// ---- the mouse ----

fn global_mouse() -> (i16, i16) {
    let Some(h) = host() else { return (0, 0) };
    // SAFETY: an event made for its location and released.
    unsafe {
        let e = (h.cg.event)(core::ptr::null_mut());
        if e.is_null() {
            return (0, 0);
        }
        let at = (h.cg.event_location)(e);
        (h.release)(e);
        (at.x as i16, at.y as i16)
    }
}

// ---- cursors ----

fn send0(obj: P, name: &CStr) -> P {
    // SAFETY: a host object or class (or null) and a method with no argument returning an object or nothing.
    unsafe { m32_msg!(P, obj, sel(name)) }
}

fn set_named(name: &CStr) {
    let c = send0(class(c"NSCursor"), name);
    if !c.is_null() {
        send0(c, c"set");
    }
}

/// The classic arrow, as GetQDGlobalsArrow hands it out (16 rows of data, 16 of mask, the hot spot at (1, 1)).
const ARROW: [u16; 34] = [
    0x0000, 0x4000, 0x6000, 0x7000, 0x7800, 0x7c00, 0x7e00, 0x7f00, 0x7f80, 0x7c00, 0x6c00, 0x4600, 0x0600, 0x0300,
    0x0300, 0x0000, 0xc000, 0xe000, 0xf000, 0xf800, 0xfc00, 0xfe00, 0xff00, 0xff80, 0xffc0, 0xffe0, 0xfe00, 0xef00,
    0xcf00, 0x8780, 0x0780, 0x0380, 0x0001, 0x0001,
];

fn arrow_bytes() -> [u8; CURSOR_BYTES] {
    core::array::from_fn(|i| ARROW[i / 2].to_ne_bytes()[i % 2])
}

/// GetCursor's system cursors, by id: iBeamCursor 1, crossCursor 2, plusCursor 3, watchCursor 4.
static SYS_CURSOR: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];
const SYS_NAME: [&CStr; 5] = [
    c"arrowCursor",
    c"IBeamCursor",
    c"crosshairCursor",
    c"crosshairCursor",
    c"arrowCursor",
];

/// A cursor from a Cursor's bits: data and mask black, mask alone white, neither clear.
fn cursor_from_bits(h: &Host, b: &[u8]) -> P {
    let bits: [u16; 34] = core::array::from_fn(|i| u16::from_ne_bytes([b[2 * i], b[2 * i + 1]]));
    // the image keeps these pixels, so they outlive it
    let mut rgba = Box::new([0u8; 16 * 16 * 4]);
    for y in 0..16 {
        for x in 0..16 {
            let d = bits[y] >> (15 - x) & 1 != 0;
            let m = bits[16 + y] >> (15 - x) & 1 != 0;
            let px = &mut rgba[(y * 16 + x) * 4..][..4];
            let v = if d { 0 } else { 255 };
            let on = m || d;
            px[..3].fill(if on { v } else { 0 });
            px[3] = if on { 255 } else { 0 };
        }
    }
    let rgba = Box::leak(rgba);
    let null = core::ptr::null_mut();
    // SAFETY: the pixels above; CGImageCreate, NSImage and NSCursor with their documented arguments.
    unsafe {
        let dp = (h.cg.provider)(null, rgba.as_ptr().cast(), rgba.len(), null);
        let rgb = (h.cg.color_space)();
        let img = (h.cg.image)(
            16,
            16,
            8,
            32,
            64,
            rgb,
            3, /* alpha last */
            dp,
            core::ptr::null(),
            0,
            0,
        );
        (h.cg.color_space_release)(rgb);
        (h.cg.provider_release)(dp);
        if img.is_null() {
            return img;
        }
        let size = CgSize {
            width: 16.0,
            height: 16.0,
        };
        let image = send0(class(c"NSImage"), c"alloc");
        let image = m32_msg!(P, image, sel(c"initWithCGImage:size:"), img => P, size => CgSize);
        (h.cg.image_release)(img);
        let hot = CgPoint {
            x: f64::from(bits[33] as i16),
            y: f64::from(bits[32] as i16),
        };
        let cursor = send0(class(c"NSCursor"), c"alloc");
        m32_msg!(P, cursor, sel(c"initWithImage:hotSpot:"), image => P, hot => CgPoint)
    }
}

/// The last few cursors made, by their bits (a program sets its cursor at every mouse move), and the next to replace.
struct Made {
    cursors: [([u8; CURSOR_BYTES], usize); 8],
    next: usize,
}

static MADE: Mutex<Made> = Mutex::new(Made {
    cursors: [([0; CURSOR_BYTES], 0); 8],
    next: 0,
});

fn set_cursor(h: &Host, c: u32) {
    for (id, cursor) in SYS_CURSOR.iter().enumerate().skip(1) {
        let hnd = cursor.load(Relaxed);
        if hnd != 0 && m32_rd(hnd) == c {
            set_named(SYS_NAME[id]);
            return;
        }
    }
    let bits = guest_bytes(c, CURSOR_BYTES);
    if bits == arrow_bytes() {
        set_named(c"arrowCursor");
        return;
    }
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&(_, cur)) = made.cursors.iter().find(|m| m.1 != 0 && m.0 == bits) {
        send0(cur as P, c"set");
        return;
    }
    let cur = cursor_from_bits(h, bits);
    if cur.is_null() {
        return;
    }
    let n = made.next;
    if made.cursors[n].1 != 0 {
        send0(made.cursors[n].1 as P, c"release");
    }
    made.cursors[n].0.copy_from_slice(bits);
    made.cursors[n].1 = cur as usize;
    made.next = (n + 1) % 8;
    send0(cur, c"set");
}

m32_handlers! {
    fn qd_get_global_mouse(vm, cpu) {
        let (h, v) = global_mouse();
        wr_point(m32_arg(cpu, 0), h, v);
        m32_ok(cpu, 0)
    }

    fn qd_get_mouse(vm, cpu) {
        let (h, v) = global_mouse();
        let (dh, dv) = if host().is_some() { to_global(current().as_deref()) } else { (0, 0) };
        wr_point(m32_arg(cpu, 0), (i32::from(h) - dh) as i16, (i32::from(v) - dv) as i16);
        m32_ok(cpu, 0)
    }

    fn qd_get_qd_globals_arrow(vm, cpu) {
        if m32_arg(cpu, 0) != 0 {
            put_bytes(m32_arg(cpu, 0), &arrow_bytes());
        }
        m32_ok(cpu, m32_arg(cpu, 0))
    }

    fn qd_get_cursor(vm, cpu) {
        let id = m32_arg(cpu, 0) as i16;
        if !(1..=4).contains(&id) {
            return m32_ok(cpu, 0); // a 'CURS' resource of the program's own
        }
        let slot = &SYS_CURSOR[id as usize];
        if slot.load(Relaxed) == 0 {
            let c = m32_static_alloc(CURSOR_BYTES as u32, 4);
            let hnd = m32_static_alloc(4, 4);
            put_bytes(c, &arrow_bytes());
            m32_wr(hnd, c);
            slot.store(hnd, Relaxed);
        }
        m32_ok(cpu, slot.load(Relaxed))
    }

    fn qd_set_cursor(vm, cpu) {
        let c = m32_arg(cpu, 0);
        if let Some(h) = host().filter(|_| c != 0) {
            set_cursor(h, c);
        }
        m32_ok(cpu, 0)
    }

    /// Color cursors come from the program's 'crsr' resources, which m32 does not read: each is the arrow.
    fn qd_get_c_cursor(vm, cpu) {
        let c = m32_calloc(1, CCRSR_BYTES);
        let hnd = m32_malloc(4);
        m32_wr(hnd, c);
        m32_ok(cpu, hnd)
    }

    fn qd_set_c_cursor(vm, cpu) {
        if m32_arg(cpu, 0) != 0 && host().is_some() {
            set_named(c"arrowCursor");
        }
        m32_ok(cpu, 0)
    }

    fn qd_dispose_c_cursor(vm, cpu) {
        let hnd = m32_arg(cpu, 0);
        if hnd != 0 {
            m32_free(m32_rd(hnd));
            m32_free(hnd);
        }
        m32_ok(cpu, 0)
    }
}

// ---- graphics devices ----

/// The first GDHandle; each one's gdNextGD names the next.
static DEVICES: Mutex<u32> = Mutex::new(0);

fn qd_rect_of(b: CgRect) -> QdRect {
    QdRect {
        top: b.origin.y as i16,
        left: b.origin.x as i16,
        bottom: (b.origin.y + b.size.height) as i16,
        right: (b.origin.x + b.size.width) as i16,
    }
}

fn devices() -> u32 {
    let mut first = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(h) = host().filter(|_| *first == 0) else {
        return *first;
    };
    let mut ids = [0u32; 16];
    let mut n = 0;
    // SAFETY: room for 16 display ids.
    let main_id = unsafe {
        if (h.cg.active_displays)(16, ids.as_mut_ptr(), &mut n) != 0 || n == 0 {
            ids[0] = (h.cg.main_display)();
            n = 1;
        }
        (h.cg.main_display)()
    };
    // the main display first
    if let Some(i) = ids[..n as usize].iter().position(|&id| id == main_id) {
        ids.swap(0, i);
    }
    let mut prev = 0;
    for (i, &id) in ids[..n as usize].iter().enumerate() {
        // SAFETY: an active display.
        let r = qd_rect_of(unsafe { (h.cg.display_bounds)(id) });
        let gd = m32_static_alloc(GDEVICE_BYTES + 4 /* the display id */, 4);
        let hnd = m32_static_alloc(4, 4);
        let pm = m32_static_alloc(PIXMAP_BYTES, 4);
        let pmh = m32_static_alloc(4, 4);
        m32_wr(hnd, gd);
        m32_wr(pmh, pm);
        wr16(pm + PM_ROWBYTES, i16::MIN);
        wr_rect(pm + PM_BOUNDS, r);
        m32_wr(pm + PM_HRES, 72 << 16);
        m32_wr(pm + PM_VRES, 72 << 16);
        wr16(pm + PM_TYPE, 16);
        wr16(pm + PM_SIZE, 32);
        wr16(pm + PM_CMPCOUNT, 3);
        wr16(pm + PM_CMPSIZE, 8);
        m32_wr(pm + PM_FORMAT, 32);
        wr16(gd + GD_TYPE, 2); // directType
        // gdDevType, ext32Device, screenDevice, screenActive, and mainScreen for the first
        let flags: u16 = 1 | 1 << 8 | 1 << 13 | 1 << 15 | if i == 0 { 1 << 11 } else { 0 };
        wr16(gd + GD_FLAGS, flags as i16);
        m32_wr(gd + GD_PMAP, pmh);
        wr_rect(gd + GD_RECT, r);
        m32_wr(gd + GDEVICE_BYTES, id);
        if prev != 0 {
            m32_wr(m32_rd(prev) + GD_NEXT, hnd);
        } else {
            *first = hnd;
        }
        prev = hnd;
    }
    G_CUR_GDEV.compare_exchange(0, *first, Relaxed, Relaxed).ok();
    *first
}

/// The GDHandles, the main display's first.
fn device_list() -> impl Iterator<Item = u32> {
    core::iter::successors(Some(devices()), |&d| Some(m32_rd(m32_rd(d) + GD_NEXT))).take_while(|&d| d != 0)
}

fn main_display() -> u32 {
    // SAFETY: no arguments.
    host().map_or(0, |h| unsafe { (h.cg.main_display)() })
}

/// The display a GDHandle of ours stands for, else the main one.
fn display_of(gdh: u32) -> u32 {
    device_list()
        .find(|&d| d == gdh)
        .map_or_else(main_display, |d| m32_rd(m32_rd(d) + GDEVICE_BYTES))
}

/// GetAvailableWindowPositioningBounds(GDHandle, Rect *): the display less its menu bar and Dock, in global
/// coordinates, as HIWindowGetAvailablePositioningBounds gives it; Kega Fusion sized its window from it, and from the
/// garbage an unanswered call left, AppKit refused to make the window's surface.
fn available_bounds(gdh: u32) -> Option<QdRect> {
    static AVAILABLE: LazyLock<usize> = LazyLock::new(|| {
        // SAFETY: a C string.
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"HIWindowGetAvailablePositioningBounds".as_ptr()) as usize }
    });
    host()?;
    // SAFETY: that function's prototype.
    let avail = unsafe { fn_ptr::<unsafe extern "C" fn(u32, i32, *mut CgRect) -> i32>(*AVAILABLE as P) }?;
    let mut b = CgRect::default();
    let display = display_of(gdh);
    // SAFETY: that function, with kHICoordSpace72DPIGlobal and a writable rectangle.
    (unsafe { avail(display, 1, &mut b) } == 0).then(|| qd_rect_of(b))
}

m32_handlers! {
    fn qd_get_main_device(vm, cpu) {
        m32_ok(cpu, devices())
    }

    fn qd_get_g_device(vm, cpu) {
        devices();
        m32_ok(cpu, G_CUR_GDEV.load(Relaxed))
    }

    fn qd_set_g_device(vm, cpu) {
        if m32_arg(cpu, 0) != 0 {
            G_CUR_GDEV.store(m32_arg(cpu, 0), Relaxed);
        }
        m32_ok(cpu, 0)
    }

    fn qd_get_next_device(vm, cpu) {
        let gd = master(m32_arg(cpu, 0));
        m32_ok(cpu, if gd != 0 { m32_rd(gd + GD_NEXT) } else { 0 })
    }

    fn qd_get_g_dev_pix_map(vm, cpu) {
        let gd = master(m32_arg(cpu, 0));
        m32_ok(cpu, if gd != 0 { m32_rd(gd + GD_PMAP) } else { 0 })
    }

    fn qd_test_device_attribute(vm, cpu) {
        let gd = master(m32_arg(cpu, 0));
        let on = gd != 0 && (rd16(gd + GD_FLAGS) as u16) >> (m32_arg(cpu, 1) & 15) & 1 != 0;
        m32_ok(cpu, on.into())
    }

    fn qd_qd_get_cg_direct_display_id(vm, cpu) {
        let id = display_of(m32_arg(cpu, 0));
        m32_ok(cpu, id)
    }

    fn qd_get_qd_globals_screen_bits(vm, cpu) {
        let d = devices();
        let out = m32_arg(cpu, 0);
        if out != 0 {
            zero(out, 14);
            if d != 0 {
                wr_rect(out + PM_BOUNDS, rd_rect(m32_rd(d) + GD_RECT));
            }
        }
        m32_ok(cpu, out)
    }

    fn qd_get_available_window_positioning_bounds(vm, cpu) {
        let Some(r) = available_bounds(m32_arg(cpu, 0)) else { return m32_ok(cpu, PARAM_ERR as u32) };
        wr_rect(m32_arg(cpu, 1), r);
        m32_ok(cpu, NO_ERR as u32)
    }

    fn qd_get_available_window_positioning_region(vm, cpu) {
        let Some(r) = available_bounds(m32_arg(cpu, 0)) else { return m32_ok(cpu, PARAM_ERR as u32) };
        if m32_arg(cpu, 1) != 0 {
            set_region_rect(m32_host(m32_arg(cpu, 1)), &r);
        }
        m32_ok(cpu, NO_ERR as u32)
    }

    fn qd_sys_beep(vm, cpu) {
        if let Some(beep) = host().and_then(|h| h.beep) {
            beep();
        }
        m32_ok(cpu, 0)
    }
}

pub static M32_QD_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_GetWindowPort" => qd_get_window_port,
    c"_SetPortWindowPort" => qd_set_port_window_port,
    c"_GetWindowFromPort" => qd_get_window_from_port,
    c"_IsValidPort" => qd_is_valid_port,
    c"_GetPort" => qd_get_port,
    c"_SetPort" => qd_set_port,
    c"_MacSetPort" => qd_set_port,
    c"_QDSwapPort" => qd_qd_swap_port,
    c"_GetQDGlobalsThePort" => qd_get_qd_globals_the_port,
    c"_GetPortBounds" => qd_get_port_bounds,
    c"_SetOrigin" => qd_set_origin,
    c"_LocalToGlobal" => qd_local_to_global,
    c"_GlobalToLocal" => qd_global_to_local,
    c"_GetClip" => qd_get_clip,
    c"_SetClip" => qd_set_clip,
    c"_ClipRect" => qd_clip_rect,
    c"_GetPortClipRegion" => qd_get_port_clip_region,
    c"_SetPortClipRegion" => qd_set_port_clip_region,
    c"_GetPortVisibleRegion" => qd_get_port_visible_region,
    c"_NewGWorld" => qd_new_gworld,
    c"_NewGWorldFromPtr" => qd_new_gworld_from_ptr,
    c"_UpdateGWorld" => qd_update_gworld,
    c"_DisposeGWorld" => qd_dispose_gworld,
    c"_GetGWorld" => qd_get_gworld,
    c"_SetGWorld" => qd_set_gworld,
    c"_GetGWorldPixMap" => qd_get_gworld_pix_map,
    c"_GetPortPixMap" => qd_get_gworld_pix_map,
    c"_GetPortBitMapForCopyBits" => qd_get_port_bit_map_for_copy_bits,
    c"_LockPixels" => qd_lock_pixels,
    c"_UnlockPixels" => qd_ok0,
    c"_LockPortBits" => qd_ok0,
    c"_UnlockPortBits" => qd_ok0,
    c"_GetPixBaseAddr" => qd_get_pix_base_addr,
    c"_GetPixRowBytes" => qd_get_pix_row_bytes,
    c"_GetPixDepth" => qd_get_pix_depth,
    c"_ForeColor" => qd_fore_color,
    c"_BackColor" => qd_back_color,
    c"_RGBForeColor" => qd_rgb_fore_color,
    c"_RGBBackColor" => qd_rgb_back_color,
    c"_GetForeColor" => qd_get_fore_color,
    c"_GetBackColor" => qd_get_back_color,
    c"_PenSize" => qd_pen_size,
    c"_PenNormal" => qd_pen_normal,
    c"_GetPen" => qd_get_pen,
    c"_MoveTo" => qd_move_to,
    c"_Move" => qd_move,
    c"_LineTo" => qd_line_to,
    c"_Line" => qd_line,
    c"_MacLineTo" => qd_line_to,
    c"_PaintRect" => qd_paint_rect,
    c"_EraseRect" => qd_erase_rect,
    c"_InvertRect" => qd_invert_rect,
    c"_FrameRect" => qd_frame_rect,
    c"_MacFrameRect" => qd_frame_rect,
    c"_PaintRgn" => qd_paint_rgn,
    c"_MacPaintRgn" => qd_paint_rgn,
    c"_EraseRgn" => qd_erase_rgn,
    c"_CopyBits" => qd_copy_bits,
    c"_QDBeginCGContext" => qd_qd_begin_cg_context,
    c"_QDEndCGContext" => qd_qd_end_cg_context,
    c"_QDFlushPortBuffer" => qd_qd_flush_port_buffer,
    c"_QDIsPortBuffered" => qd_true,
    c"_TextFont" => qd_text_font,
    c"_TextFace" => qd_text_face,
    c"_TextSize" => qd_text_size,
    c"_TextMode" => qd_text_mode,
    c"_GetPortTextFont" => qd_get_port_text_font,
    c"_GetPortTextFace" => qd_get_port_text_face,
    c"_GetPortTextSize" => qd_get_port_text_size,
    c"_GetPortTextMode" => qd_get_port_text_mode,
    c"_GetMouse" => qd_get_mouse,
    c"_GetGlobalMouse" => qd_get_global_mouse,
    c"_GetQDGlobalsArrow" => qd_get_qd_globals_arrow,
    c"_GetCursor" => qd_get_cursor,
    c"_SetCursor" => qd_set_cursor,
    c"_MacSetCursor" => qd_set_cursor,
    c"_GetCCursor" => qd_get_c_cursor,
    c"_SetCCursor" => qd_set_c_cursor,
    c"_DisposeCCursor" => qd_dispose_c_cursor,
    c"_GetMainDevice" => qd_get_main_device,
    c"_GetDeviceList" => qd_get_main_device,
    c"_GetGDevice" => qd_get_g_device,
    c"_SetGDevice" => qd_set_g_device,
    c"_GetNextDevice" => qd_get_next_device,
    c"_GetGDevPixMap" => qd_get_g_dev_pix_map,
    c"_TestDeviceAttribute" => qd_test_device_attribute,
    c"_QDGetCGDirectDisplayID" => qd_qd_get_cg_direct_display_id,
    c"_GetQDGlobalsScreenBits" => qd_get_qd_globals_screen_bits,
    c"_GetAvailableWindowPositioningBounds" => qd_get_available_window_positioning_bounds,
    c"_GetAvailableWindowPositioningRegion" => qd_get_available_window_positioning_region,
    c"_SysBeep" => qd_sys_beep,
    c"_KillPicture" => qd_ok0,
};
