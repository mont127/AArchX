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

/// C `__ASSERT_MACROS_DEFINE_VERSIONS_WITHOUT_UNDERSCORES` (src/m32_qd.c:29).
const __ASSERT_MACROS_DEFINE_VERSIONS_WITHOUT_UNDERSCORES: u64 = 0u64;

// TODO(port): C function-like macro `RET` at src/m32_qd.c:42

// TODO(port): C function-like macro `A` at src/m32_qd.c:43

/// C `NO_ERR` (src/m32_qd.c).
const NO_ERR: i64 = 0;

/// C `PARAM_ERR` (src/m32_qd.c).
const PARAM_ERR: i64 = -50;

/// C `DEPTH_ERR` (src/m32_qd.c).
const DEPTH_ERR: i64 = -157;

/// C `QD_MAGIC` (src/m32_qd.c).
const QD_MAGIC: i64 = 1363439732;

/// C `PM_BASE` (src/m32_qd.c).
const PM_BASE: i64 = 0;

/// C `PM_ROWBYTES` (src/m32_qd.c).
const PM_ROWBYTES: i64 = 4;

/// C `PM_BOUNDS` (src/m32_qd.c).
const PM_BOUNDS: i64 = 6;

/// C `PM_VERSION` (src/m32_qd.c).
const PM_VERSION: i64 = 14;

/// C `PM_HRES` (src/m32_qd.c).
const PM_HRES: i64 = 22;

/// C `PM_VRES` (src/m32_qd.c).
const PM_VRES: i64 = 26;

/// C `PM_TYPE` (src/m32_qd.c).
const PM_TYPE: i64 = 30;

/// C `PM_SIZE` (src/m32_qd.c).
const PM_SIZE: i64 = 32;

/// C `PM_CMPCOUNT` (src/m32_qd.c).
const PM_CMPCOUNT: i64 = 34;

/// C `PM_CMPSIZE` (src/m32_qd.c).
const PM_CMPSIZE: i64 = 36;

/// C `PM_FORMAT` (src/m32_qd.c).
const PM_FORMAT: i64 = 38;

/// C `PIXMAP_BYTES` (src/m32_qd.c).
const PIXMAP_BYTES: i64 = 50;

/// C `GD_TYPE` (src/m32_qd.c).
const GD_TYPE: i64 = 4;

/// C `GD_FLAGS` (src/m32_qd.c).
const GD_FLAGS: i64 = 20;

/// C `GD_PMAP` (src/m32_qd.c).
const GD_PMAP: i64 = 22;

/// C `GD_NEXT` (src/m32_qd.c).
const GD_NEXT: i64 = 30;

/// C `GD_RECT` (src/m32_qd.c).
const GD_RECT: i64 = 34;

/// C `GDEVICE_BYTES` (src/m32_qd.c).
const GDEVICE_BYTES: i64 = 62;

/// C `CURSOR_BYTES` (src/m32_qd.c).
const CURSOR_BYTES: i64 = 68;

/// C `CCRSR_BYTES` (src/m32_qd.c).
const CCRSR_BYTES: i64 = 96;

/// C `QdRect` (m32_qd.c:54).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct QdRect {
    pub top: i16,
    pub left: i16,
    pub bottom: i16,
    pub right: i16,
}

const _: () = {
    assert!(core::mem::offset_of!(QdRect, top) == 0);
    assert!(core::mem::offset_of!(QdRect, left) == 2);
    assert!(core::mem::offset_of!(QdRect, bottom) == 4);
    assert!(core::mem::offset_of!(QdRect, right) == 6);
    assert!(core::mem::size_of::<QdRect>() == 8);
    assert!(core::mem::align_of::<QdRect>() == 2);
};

impl Default for QdRect {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `rd16` (src/m32_qd.c:56).
fn rd16(g: u32) -> i16 {
    todo!("port rd16")
}

/// Port of C `wr16` (src/m32_qd.c:57).
fn wr16(g: u32, v: i16) {
    todo!("port wr16")
}

/// Port of C `rd_rect` (src/m32_qd.c:58).
fn rd_rect(g: u32) -> QdRect {
    todo!("port rd_rect")
}

/// Port of C `wr_rect` (src/m32_qd.c:59).
fn wr_rect(g: u32, r: QdRect) {
    todo!("port wr_rect")
}

/// Port of C `wr_point` (src/m32_qd.c:60).
fn wr_point(g: u32, h: i16, v: i16) {
    todo!("port wr_point")
}

// TODO(port): C function-like macro `HOST` at src/m32_qd.c:64

/// C `static typeof (CGColorSpaceCreateDeviceRGB) * CGColorSpaceCreateDeviceRGB_` (src/m32_qd.c:65).
static CGCOLORSPACECREATEDEVICERGB_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGColorSpaceRelease) * CGColorSpaceRelease_` (src/m32_qd.c:65).
static CGCOLORSPACERELEASE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGBitmapContextCreate) * CGBitmapContextCreate_` (src/m32_qd.c:65).
static CGBITMAPCONTEXTCREATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextRelease) * CGContextRelease_` (src/m32_qd.c:65).
static CGCONTEXTRELEASE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSaveGState) * CGContextSaveGState_` (src/m32_qd.c:66).
static CGCONTEXTSAVEGSTATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextRestoreGState) * CGContextRestoreGState_` (src/m32_qd.c:66).
static CGCONTEXTRESTOREGSTATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextConcatCTM) * CGContextConcatCTM_` (src/m32_qd.c:66).
static CGCONTEXTCONCATCTM_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextTranslateCTM) * CGContextTranslateCTM_` (src/m32_qd.c:66).
static CGCONTEXTTRANSLATECTM_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextScaleCTM) * CGContextScaleCTM_` (src/m32_qd.c:67).
static CGCONTEXTSCALECTM_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetRGBFillColor) * CGContextSetRGBFillColor_` (src/m32_qd.c:67).
static CGCONTEXTSETRGBFILLCOLOR_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetRGBStrokeColor) * CGContextSetRGBStrokeColor_` (src/m32_qd.c:67).
static CGCONTEXTSETRGBSTROKECOLOR_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextFillRect) * CGContextFillRect_` (src/m32_qd.c:67).
static CGCONTEXTFILLRECT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextStrokeRectWithWidth) * CGContextStrokeRectWithWidth_` (src/m32_qd.c:68).
static CGCONTEXTSTROKERECTWITHWIDTH_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetLineWidth) * CGContextSetLineWidth_` (src/m32_qd.c:68).
static CGCONTEXTSETLINEWIDTH_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetLineCap) * CGContextSetLineCap_` (src/m32_qd.c:68).
static CGCONTEXTSETLINECAP_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextBeginPath) * CGContextBeginPath_` (src/m32_qd.c:68).
static CGCONTEXTBEGINPATH_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextMoveToPoint) * CGContextMoveToPoint_` (src/m32_qd.c:69).
static CGCONTEXTMOVETOPOINT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextAddLineToPoint) * CGContextAddLineToPoint_` (src/m32_qd.c:69).
static CGCONTEXTADDLINETOPOINT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextStrokePath) * CGContextStrokePath_` (src/m32_qd.c:69).
static CGCONTEXTSTROKEPATH_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextFillPath) * CGContextFillPath_` (src/m32_qd.c:69).
static CGCONTEXTFILLPATH_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetShouldAntialias) * CGContextSetShouldAntialias_` (src/m32_qd.c:70).
static CGCONTEXTSETSHOULDANTIALIAS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextClip) * CGContextClip_` (src/m32_qd.c:70).
static CGCONTEXTCLIP_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetBlendMode) * CGContextSetBlendMode_` (src/m32_qd.c:70).
static CGCONTEXTSETBLENDMODE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetInterpolationQuality) * CGContextSetInterpolationQuality_` (src/m32_qd.c:70).
static CGCONTEXTSETINTERPOLATIONQUALITY_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGBitmapContextCreateImage) * CGBitmapContextCreateImage_` (src/m32_qd.c:71).
static CGBITMAPCONTEXTCREATEIMAGE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGImageCreateWithImageInRect) * CGImageCreateWithImageInRect_` (src/m32_qd.c:71).
static CGIMAGECREATEWITHIMAGEINRECT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGImageCreate) * CGImageCreate_` (src/m32_qd.c:71).
static CGIMAGECREATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGImageRelease) * CGImageRelease_` (src/m32_qd.c:71).
static CGIMAGERELEASE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextDrawImage) * CGContextDrawImage_` (src/m32_qd.c:72).
static CGCONTEXTDRAWIMAGE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGDataProviderCreateWithData) * CGDataProviderCreateWithData_` (src/m32_qd.c:72).
static CGDATAPROVIDERCREATEWITHDATA_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGDataProviderRelease) * CGDataProviderRelease_` (src/m32_qd.c:72).
static CGDATAPROVIDERRELEASE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGEventCreate) * CGEventCreate_` (src/m32_qd.c:72).
static CGEVENTCREATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGEventGetLocation) * CGEventGetLocation_` (src/m32_qd.c:73).
static CGEVENTGETLOCATION_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGGetActiveDisplayList) * CGGetActiveDisplayList_` (src/m32_qd.c:73).
static CGGETACTIVEDISPLAYLIST_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGMainDisplayID) * CGMainDisplayID_` (src/m32_qd.c:73).
static CGMAINDISPLAYID_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGDisplayBounds) * CGDisplayBounds_` (src/m32_qd.c:73).
static CGDISPLAYBOUNDS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFRelease) * CFRelease_` (src/m32_qd.c:74).
static CFRELEASE_: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (InstallEventHandler) * InstallEventHandler_` (src/m32_qd.c:75).
static INSTALLEVENTHANDLER_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (GetEventParameter) * GetEventParameter_` (src/m32_qd.c:75).
static GETEVENTPARAMETER_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static OSStatus (*)(WindowRef, WindowRegionCode, Rect *) GetWindowBounds_` (src/m32_qd.c:77).
static GETWINDOWBOUNDS_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void, u16, *mut c_void) -> i32>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, u16, *mut c_void) -> i32>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static HIViewRef (*)(WindowRef) HIViewGetRoot_` (src/m32_qd.c:78).
static HIVIEWGETROOT_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OSStatus (*)(HIViewRef, HIViewID, HIViewRef *) HIViewFindByID_` (src/m32_qd.c:79).
static HIVIEWFINDBYID_: crate::util::RacyCell<
    Option<unsafe extern "C" fn(*mut c_void, /* struct ControlID */ [u8; 0], *mut *mut c_void) -> i32>,
> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, /* struct ControlID */ [u8; 0], *mut *mut c_void) -> i32>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OSStatus (*)(HIViewRef, Boolean) HIViewSetNeedsDisplay_` (src/m32_qd.c:80).
static HIVIEWSETNEEDSDISPLAY_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void, u8) -> i32>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, u8) -> i32>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static EventTargetRef (*)(HIViewRef) GetControlEventTarget_` (src/m32_qd.c:81).
static GETCONTROLEVENTTARGET_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static HIShapeRef (*)(void *) HIShapeCreateWithQDRgn_` (src/m32_qd.c:82).
static HISHAPECREATEWITHQDRGN_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void) -> *const c_void>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void) -> *const c_void>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OSStatus (*)(HIShapeRef, CGContextRef) HIShapeReplacePathInCGContext_` (src/m32_qd.c:83).
static HISHAPEREPLACEPATHINCGCONTEXT_: crate::util::RacyCell<
    Option<unsafe extern "C" fn(*const c_void, *mut c_void) -> i32>,
> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*const c_void, *mut c_void) -> i32>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static QdRgn (*)(void) NewRgn_` (src/m32_qd.c:85).
static NEWRGN_: crate::util::RacyCell<Option<unsafe extern "C" fn() -> *mut c_void>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn() -> *mut c_void>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void (*)(QdRgn) DisposeRgn_` (src/m32_qd.c:86).
static DISPOSERGN_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void)>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void)>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void (*)(QdRgn, QdRgn) CopyRgn_` (src/m32_qd.c:87).
static COPYRGN_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void (*)(QdRgn, const QdRect *) RectRgn_` (src/m32_qd.c:88).
static RECTRGN_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void, *const QdRect)>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, *const QdRect)>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static QdRect *(*)(QdRgn, QdRect *) GetRegionBounds_` (src/m32_qd.c:89).
static GETREGIONBOUNDS_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void, *mut QdRect) -> *mut QdRect>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, *mut QdRect) -> *mut QdRect>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static Boolean (*)(QdRgn) IsRegionRectangular_` (src/m32_qd.c:90).
static ISREGIONRECTANGULAR_: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void) -> u8>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void) -> u8>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static void (*)(void) NSBeep_` (src/m32_qd.c:91).
static NSBEEP_: crate::util::RacyCell<Option<unsafe extern "C" fn()>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn()>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static const HIViewID * content_id_` (src/m32_qd.c:92).
static CONTENT_ID_: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

// TODO(port): initializer at src/m32_qd.c:94
/// C `static pthread_once_t g_once` (src/m32_qd.c:94).
static G_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ok` (src/m32_qd.c:95).
static G_OK: AtomicI32 = AtomicI32::new(0);

/// Port of C `load` (src/m32_qd.c:96).
fn load() {
    todo!("port load")
}

// TODO(port): C macro L = ( h , fn ) ok &= ( fn ## _ = ( __typeof__ ( fn ## _ ) ) dlsym ( h , # fn ) ) != NULL (src/m32_qd.c:104)

/// Port of C `ready` (src/m32_qd.c:126).
fn ready() -> i32 {
    todo!("port ready")
}

/// C `QdPort` (m32_qd.c:130).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct QdPort {
    pub magic: u32,
    pub window: i32,
    pub win: *mut c_void,
    pub view: *mut c_void,
    pub ctx: *mut c_void,
    pub w: i32,
    pub h: i32,
    pub depth: i32,
    pub pixels: u32,
    pub rowbytes: u32,
    pub own_pixels: i32,
    pub pixmap: u32,
    pub oh: i16,
    pub ov: i16,
    pub clip: *mut c_void,
    pub pen_h: i16,
    pub pen_v: i16,
    pub pen_w: i16,
    pub pen_ht: i16,
    pub fore: [f64; 3],
    pub back: [f64; 3],
    pub font: i16,
    pub size: i16,
    pub mode: i16,
    pub face: u8,
    pub guest: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(QdPort, magic) == 0);
    assert!(core::mem::offset_of!(QdPort, window) == 4);
    assert!(core::mem::offset_of!(QdPort, win) == 8);
    assert!(core::mem::offset_of!(QdPort, view) == 16);
    assert!(core::mem::offset_of!(QdPort, ctx) == 24);
    assert!(core::mem::offset_of!(QdPort, w) == 32);
    assert!(core::mem::offset_of!(QdPort, h) == 36);
    assert!(core::mem::offset_of!(QdPort, depth) == 40);
    assert!(core::mem::offset_of!(QdPort, pixels) == 44);
    assert!(core::mem::offset_of!(QdPort, rowbytes) == 48);
    assert!(core::mem::offset_of!(QdPort, own_pixels) == 52);
    assert!(core::mem::offset_of!(QdPort, pixmap) == 56);
    assert!(core::mem::offset_of!(QdPort, oh) == 60);
    assert!(core::mem::offset_of!(QdPort, ov) == 62);
    assert!(core::mem::offset_of!(QdPort, clip) == 64);
    assert!(core::mem::offset_of!(QdPort, pen_h) == 72);
    assert!(core::mem::offset_of!(QdPort, pen_v) == 74);
    assert!(core::mem::offset_of!(QdPort, pen_w) == 76);
    assert!(core::mem::offset_of!(QdPort, pen_ht) == 78);
    assert!(core::mem::offset_of!(QdPort, fore) == 80);
    assert!(core::mem::offset_of!(QdPort, back) == 104);
    assert!(core::mem::offset_of!(QdPort, font) == 128);
    assert!(core::mem::offset_of!(QdPort, size) == 130);
    assert!(core::mem::offset_of!(QdPort, mode) == 132);
    assert!(core::mem::offset_of!(QdPort, face) == 134);
    assert!(core::mem::offset_of!(QdPort, guest) == 136);
    assert!(core::mem::size_of::<QdPort>() == 144);
    assert!(core::mem::align_of::<QdPort>() == 8);
};

impl Default for QdPort {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/m32_qd.c:149
/// C `static pthread_mutex_t g_lock` (src/m32_qd.c:149).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static QdPort ** g_ports` (src/m32_qd.c:150).
static G_PORTS: core::sync::atomic::AtomicPtr<*mut QdPort> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_nports` (src/m32_qd.c:151).
static G_NPORTS: AtomicI32 = AtomicI32::new(0);

/// C `static int g_cports` (src/m32_qd.c:151).
static G_CPORTS: AtomicI32 = AtomicI32::new(0);

/// C `static QdPort * g_dead` (src/m32_qd.c:152).
static G_DEAD: core::sync::atomic::AtomicPtr<QdPort> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static QdPort * g_cur` (src/m32_qd.c:153).
static G_CUR: core::sync::atomic::AtomicPtr<QdPort> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint32_t g_cur_gdev` (src/m32_qd.c:154).
static G_CUR_GDEV: AtomicU32 = AtomicU32::new(0);

/// Port of C `port_of` (src/m32_qd.c:156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn port_of(g: u32) -> *mut QdPort {
    todo!("port port_of")
}

/// Port of C `port_by_window` (src/m32_qd.c:164).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn port_by_window(w: *mut c_void) -> *mut QdPort {
    todo!("port port_by_window")
}

/// Port of C `port_by_pixmap` (src/m32_qd.c:175).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn port_by_pixmap(pm: u32) -> *mut QdPort {
    todo!("port port_by_pixmap")
}

/// Port of C `port_new` (src/m32_qd.c:186).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn port_new() -> *mut QdPort {
    todo!("port port_new")
}

/// Port of C `port_free` (src/m32_qd.c:215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn port_free(p: *mut QdPort) {
    todo!("port port_free")
}

/// Port of C `m32_qd_port_window` (src/m32_qd.c:243).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_qd_port_window(port: u32) -> *mut c_void {
    todo!("port m32_qd_port_window")
}

/// Port of C `m32_qd_port_pixels` (src/m32_qd.c:249).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_qd_port_pixels(port: u32, w: *mut i32, h: *mut i32, rowbytes: *mut u32, pixels: *mut u32) -> i32 {
    todo!("port m32_qd_port_pixels")
}

/// Port of C `m32_qd_window_gone` (src/m32_qd.c:262).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_qd_window_gone(window: *mut c_void) {
    todo!("port m32_qd_window_gone")
}

/// Port of C `cg_info` (src/m32_qd.c:270).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cg_info(format: u32, bpp: *mut i32) -> u32 {
    todo!("port cg_info")
}

/// Port of C `write_pixmap` (src/m32_qd.c:282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn write_pixmap(p: *mut QdPort, format: u32) {
    todo!("port write_pixmap")
}

/// Port of C `port_pixels` (src/m32_qd.c:304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn port_pixels(p: *mut QdPort, w: i32, h: i32, format: u32, pixels: u32, rowbytes: u32) -> i32 {
    todo!("port port_pixels")
}

/// Port of C `window_size` (src/m32_qd.c:335).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn window_size(p: *mut QdPort) {
    todo!("port window_size")
}

/// Port of C `window_draw` (src/m32_qd.c:345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn window_draw(next: *mut c_void, ev: *mut c_void, data: *mut c_void) -> i32 {
    todo!("port window_draw")
}

/// C `static int g_quiet` (src/m32_qd.c:367).
static G_QUIET: AtomicI32 = AtomicI32::new(0);

/// Port of C `port_changed` (src/m32_qd.c:368).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn port_changed(p: *mut QdPort) {
    todo!("port port_changed")
}

/// Port of C `local_to_cg` (src/m32_qd.c:385).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn local_to_cg(p: *const QdPort) -> [u8; 0] {
    todo!("port local_to_cg")
}

/// Port of C `begin` (src/m32_qd.c:391).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn begin(p: *mut QdPort) -> *mut c_void {
    todo!("port begin")
}

/// Port of C `end` (src/m32_qd.c:414).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn end(p: *mut QdPort) {
    todo!("port end")
}

/// Port of C `cgrect` (src/m32_qd.c:420).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cgrect(r: QdRect) -> [u8; 0] {
    todo!("port cgrect")
}

/// Port of C `draw_image` (src/m32_qd.c:423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn draw_image(c: *mut c_void, img: *mut c_void, r: QdRect) {
    todo!("port draw_image")
}

/// Port of C `port_for_window` (src/m32_qd.c:435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn port_for_window(w: *mut c_void) -> *mut QdPort {
    todo!("port port_for_window")
}

/// Port of C `window_port` (src/m32_qd.c:449).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn window_port(gwin: u32) -> *mut QdPort {
    todo!("port window_port")
}

/// Port of C `m32_qd_window_port` (src/m32_qd.c:452).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_qd_window_port(window: *mut c_void) -> u32 {
    todo!("port m32_qd_window_port")
}

/// Port of C `m32_qd_current_port` (src/m32_qd.c:458).
pub fn m32_qd_current_port() -> u32 {
    todo!("port m32_qd_current_port")
}

/// Port of C `m32_qd_set_current_port` (src/m32_qd.c:460).
pub fn m32_qd_set_current_port(port: u32) {
    todo!("port m32_qd_set_current_port")
}

/// Port of C `m32_qd_quiet` (src/m32_qd.c:469).
pub fn m32_qd_quiet(on: i32) {
    todo!("port m32_qd_quiet")
}

/// Port of C `m32_qd_show_window_rect` (src/m32_qd.c:473).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_qd_show_window_rect(window: *mut c_void, cg_context: *mut c_void, x: f64, y: f64, w: f64, h: f64) {
    todo!("port m32_qd_show_window_rect")
}

/// Port of C `qd_GetWindowPort` (src/m32_qd.c:494).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_window_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetWindowPort")
}

/// Port of C `qd_SetPortWindowPort` (src/m32_qd.c:495).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_port_window_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetPortWindowPort")
}

/// Port of C `qd_GetWindowFromPort` (src/m32_qd.c:496).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_window_from_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetWindowFromPort")
}

/// Port of C `qd_IsValidPort` (src/m32_qd.c:502).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_is_valid_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_IsValidPort")
}

/// Port of C `qd_GetPort` (src/m32_qd.c:503).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPort")
}

/// Port of C `qd_SetPort` (src/m32_qd.c:504).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetPort")
}

/// Port of C `qd_GetQDGlobalsThePort` (src/m32_qd.c:505).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_qdglobals_the_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetQDGlobalsThePort")
}

/// Port of C `qd_QDSwapPort` (src/m32_qd.c:506).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_qdswap_port(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_QDSwapPort")
}

/// Port of C `qd_GetPortBounds` (src/m32_qd.c:516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port_bounds(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPortBounds")
}

/// Port of C `qd_SetOrigin` (src/m32_qd.c:529).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_origin(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetOrigin")
}

/// Port of C `to_global` (src/m32_qd.c:545).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn to_global(p: *const QdPort, dh: *mut i32, dv: *mut i32) {
    todo!("port to_global")
}

/// Port of C `qd_LocalToGlobal` (src/m32_qd.c:557).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_local_to_global(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_LocalToGlobal")
}

/// Port of C `qd_GlobalToLocal` (src/m32_qd.c:567).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_global_to_local(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GlobalToLocal")
}

/// Port of C `qd_GetClip` (src/m32_qd.c:579).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_clip(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetClip")
}

/// Port of C `qd_SetClip` (src/m32_qd.c:580).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_clip(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetClip")
}

/// Port of C `qd_ClipRect` (src/m32_qd.c:581).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_clip_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_ClipRect")
}

/// Port of C `qd_GetPortClipRegion` (src/m32_qd.c:589).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port_clip_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPortClipRegion")
}

/// Port of C `qd_SetPortClipRegion` (src/m32_qd.c:597).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_port_clip_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetPortClipRegion")
}

/// Port of C `qd_GetPortVisibleRegion` (src/m32_qd.c:605).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port_visible_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPortVisibleRegion")
}

/// Port of C `new_gworld` (src/m32_qd.c:620).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn new_gworld(cpu: *mut Cpu, out: u32, format: u32, bounds: u32, pixels: u32, rowbytes: u32) -> i32 {
    todo!("port new_gworld")
}

/// Port of C `qd_NewGWorld` (src/m32_qd.c:640).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_new_gworld(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_NewGWorld")
}

/// Port of C `qd_NewGWorldFromPtr` (src/m32_qd.c:654).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_new_gworld_from_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_NewGWorldFromPtr")
}

/// Port of C `qd_UpdateGWorld` (src/m32_qd.c:662).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_update_gworld(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_UpdateGWorld")
}

/// Port of C `qd_DisposeGWorld` (src/m32_qd.c:682).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_dispose_gworld(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_DisposeGWorld")
}

/// Port of C `qd_GetGWorld` (src/m32_qd.c:691).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_gworld(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetGWorld")
}

/// Port of C `qd_SetGWorld` (src/m32_qd.c:701).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_gworld(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetGWorld")
}

/// Port of C `qd_GetGWorldPixMap` (src/m32_qd.c:712).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_gworld_pix_map(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetGWorldPixMap")
}

/// Port of C `qd_GetPortBitMapForCopyBits` (src/m32_qd.c:722).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port_bit_map_for_copy_bits(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPortBitMapForCopyBits")
}

/// Port of C `qd_LockPixels` (src/m32_qd.c:731).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_lock_pixels(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_LockPixels")
}

/// Port of C `qd_Ok0` (src/m32_qd.c:732).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_ok0(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_Ok0")
}

/// Port of C `qd_GetPixBaseAddr` (src/m32_qd.c:733).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_pix_base_addr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPixBaseAddr")
}

/// Port of C `qd_GetPixRowBytes` (src/m32_qd.c:738).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_pix_row_bytes(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPixRowBytes")
}

/// Port of C `qd_GetPixDepth` (src/m32_qd.c:746).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_pix_depth(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPixDepth")
}

/// Port of C `classic_color` (src/m32_qd.c:754).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn classic_color(c: i32, rgb: *mut f64) {
    todo!("port classic_color")
}

/// Port of C `read_rgb` (src/m32_qd.c:772).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_rgb(g: u32, rgb: *mut f64) {
    todo!("port read_rgb")
}

/// Port of C `write_rgb` (src/m32_qd.c:778).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn write_rgb(g: u32, rgb: *const f64) {
    todo!("port write_rgb")
}

/// Port of C `qd_ForeColor` (src/m32_qd.c:784).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_fore_color(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_ForeColor")
}

/// Port of C `qd_BackColor` (src/m32_qd.c:785).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_back_color(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_BackColor")
}

/// Port of C `qd_RGBForeColor` (src/m32_qd.c:786).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_rgbfore_color(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_RGBForeColor")
}

/// Port of C `qd_RGBBackColor` (src/m32_qd.c:787).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_rgbback_color(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_RGBBackColor")
}

/// Port of C `qd_GetForeColor` (src/m32_qd.c:788).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_fore_color(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetForeColor")
}

/// Port of C `qd_GetBackColor` (src/m32_qd.c:789).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_back_color(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetBackColor")
}

/// Port of C `qd_PenSize` (src/m32_qd.c:791).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_pen_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_PenSize")
}

/// Port of C `qd_PenNormal` (src/m32_qd.c:800).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_pen_normal(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_PenNormal")
}

/// Port of C `qd_GetPen` (src/m32_qd.c:801).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_pen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPen")
}

/// Port of C `qd_MoveTo` (src/m32_qd.c:802).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_move_to(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_MoveTo")
}

/// Port of C `qd_Move` (src/m32_qd.c:811).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_move(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_Move")
}

/// Port of C `line_to` (src/m32_qd.c:822).
fn line_to(h: i16, v: i16) {
    todo!("port line_to")
}

/// Port of C `qd_LineTo` (src/m32_qd.c:843).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_line_to(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_LineTo")
}

/// Port of C `qd_Line` (src/m32_qd.c:844).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_line(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_Line")
}

/// Port of C `fill_rect` (src/m32_qd.c:852).
fn fill_rect(gr: u32, back: i32, invert: i32) {
    todo!("port fill_rect")
}

/// Port of C `qd_PaintRect` (src/m32_qd.c:870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_paint_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_PaintRect")
}

/// Port of C `qd_EraseRect` (src/m32_qd.c:871).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_erase_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_EraseRect")
}

/// Port of C `qd_InvertRect` (src/m32_qd.c:872).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_invert_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_InvertRect")
}

/// Port of C `qd_FrameRect` (src/m32_qd.c:873).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_frame_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_FrameRect")
}

/// Port of C `fill_rgn` (src/m32_qd.c:891).
fn fill_rgn(grgn: u32, back: i32) {
    todo!("port fill_rgn")
}

/// Port of C `qd_PaintRgn` (src/m32_qd.c:908).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_paint_rgn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_PaintRgn")
}

/// Port of C `qd_EraseRgn` (src/m32_qd.c:909).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_erase_rgn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_EraseRgn")
}

/// Port of C `foreign_image` (src/m32_qd.c:914).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn foreign_image(bm: u32, bounds: *mut QdRect) -> *mut c_void {
    todo!("port foreign_image")
}

/// Port of C `qd_CopyBits` (src/m32_qd.c:940).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_copy_bits(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_CopyBits")
}

/// Port of C `qd_QDBeginCGContext` (src/m32_qd.c:987).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_qdbegin_cgcontext(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_QDBeginCGContext")
}

/// Port of C `qd_QDEndCGContext` (src/m32_qd.c:1000).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_qdend_cgcontext(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_QDEndCGContext")
}

/// Port of C `qd_QDFlushPortBuffer` (src/m32_qd.c:1013).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_qdflush_port_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_QDFlushPortBuffer")
}

/// Port of C `qd_True` (src/m32_qd.c:1014).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_true(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_True")
}

/// Port of C `qd_TextFont` (src/m32_qd.c:1018).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_text_font(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_TextFont")
}

/// Port of C `qd_TextFace` (src/m32_qd.c:1019).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_text_face(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_TextFace")
}

/// Port of C `qd_TextSize` (src/m32_qd.c:1020).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_text_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_TextSize")
}

/// Port of C `qd_TextMode` (src/m32_qd.c:1021).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_text_mode(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_TextMode")
}

/// Port of C `qd_GetPortTextFont` (src/m32_qd.c:1022).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port_text_font(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPortTextFont")
}

/// Port of C `qd_GetPortTextFace` (src/m32_qd.c:1023).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port_text_face(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPortTextFace")
}

/// Port of C `qd_GetPortTextSize` (src/m32_qd.c:1024).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port_text_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPortTextSize")
}

/// Port of C `qd_GetPortTextMode` (src/m32_qd.c:1025).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_port_text_mode(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetPortTextMode")
}

/// Port of C `global_mouse` (src/m32_qd.c:1029).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn global_mouse(h: *mut i16, v: *mut i16) {
    todo!("port global_mouse")
}

/// Port of C `qd_GetGlobalMouse` (src/m32_qd.c:1039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_global_mouse(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetGlobalMouse")
}

/// Port of C `qd_GetMouse` (src/m32_qd.c:1049).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_mouse(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetMouse")
}

/// Port of C `send0` (src/m32_qd.c:1064).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn send0(obj: *mut c_void, sel: *const c_char) -> *mut c_void {
    todo!("port send0")
}

/// Port of C `set_named` (src/m32_qd.c:1065).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_named(name: *const c_char) {
    todo!("port set_named")
}

// TODO(port): initializer at src/m32_qd.c:1068
/// C `static const uint16_t[34] g_arrow` (src/m32_qd.c:1068).
static G_ARROW: crate::util::RacyCell<[u16; 34]> =
    // SAFETY: all-zero bytes are a valid `[u16; 34]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[5] g_sys_cursor` (src/m32_qd.c:1075).
static G_SYS_CURSOR: crate::util::RacyCell<[u32; 5]> =
    // SAFETY: all-zero bytes are a valid `[u32; 5]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_qd.c:1076
/// C `static const char *const[5] g_sys_name` (src/m32_qd.c:1076).
static G_SYS_NAME: crate::util::RacyCell<[*const c_char; 5]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 5]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `qd_GetQDGlobalsArrow` (src/m32_qd.c:1078).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_qdglobals_arrow(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetQDGlobalsArrow")
}

/// Port of C `qd_GetCursor` (src/m32_qd.c:1086).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_cursor(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetCursor")
}

/// Port of C `cursor_from_bits` (src/m32_qd.c:1102).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cursor_from_bits(g: u32) -> *mut c_void {
    todo!("port cursor_from_bits")
}

/// Port of C `qd_SetCursor` (src/m32_qd.c:1132).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_cursor(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetCursor")
}

/// Port of C `qd_GetCCursor` (src/m32_qd.c:1168).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_ccursor(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetCCursor")
}

/// Port of C `qd_SetCCursor` (src/m32_qd.c:1175).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_ccursor(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetCCursor")
}

/// Port of C `qd_DisposeCCursor` (src/m32_qd.c:1176).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_dispose_ccursor(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_DisposeCCursor")
}

/// C `static uint32_t g_devices` (src/m32_qd.c:1188).
static G_DEVICES: AtomicU32 = AtomicU32::new(0);

/// Port of C `devices` (src/m32_qd.c:1190).
fn devices() -> u32 {
    todo!("port devices")
}

/// Port of C `qd_GetMainDevice` (src/m32_qd.c:1241).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_main_device(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetMainDevice")
}

/// Port of C `qd_GetGDevice` (src/m32_qd.c:1242).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_gdevice(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetGDevice")
}

/// Port of C `qd_SetGDevice` (src/m32_qd.c:1243).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_set_gdevice(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SetGDevice")
}

/// Port of C `qd_GetNextDevice` (src/m32_qd.c:1244).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_next_device(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetNextDevice")
}

/// Port of C `qd_GetGDevPixMap` (src/m32_qd.c:1245).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_gdev_pix_map(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetGDevPixMap")
}

/// Port of C `qd_TestDeviceAttribute` (src/m32_qd.c:1246).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_test_device_attribute(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_TestDeviceAttribute")
}

/// Port of C `qd_QDGetCGDirectDisplayID` (src/m32_qd.c:1251).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_qdget_cgdirect_display_id(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_QDGetCGDirectDisplayID")
}

/// Port of C `qd_GetQDGlobalsScreenBits` (src/m32_qd.c:1259).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_qdglobals_screen_bits(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetQDGlobalsScreenBits")
}

/// Port of C `display_of` (src/m32_qd.c:1272).
fn display_of(gdh: u32) -> u32 {
    todo!("port display_of")
}

/// Port of C `available_bounds` (src/m32_qd.c:1283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn available_bounds(gdh: u32, r: *mut QdRect) -> i32 {
    todo!("port available_bounds")
}

/// Port of C `qd_GetAvailableWindowPositioningBounds` (src/m32_qd.c:1296).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_available_window_positioning_bounds(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetAvailableWindowPositioningBounds")
}

/// Port of C `qd_GetAvailableWindowPositioningRegion` (src/m32_qd.c:1306).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_get_available_window_positioning_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_GetAvailableWindowPositioningRegion")
}

/// Port of C `qd_SysBeep` (src/m32_qd.c:1316).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn qd_sys_beep(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port qd_SysBeep")
}

/// C `const M32SpecialEntry[93] m32_qd_specials`.
pub static M32_QD_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
