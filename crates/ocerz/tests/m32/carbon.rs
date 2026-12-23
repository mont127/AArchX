//! The `carbon` run: windows, menus, controls and the databases' crossings, which need a window server session and
//! `runtime/apis32`.

use std::ffi::{CStr, c_void};

use ocerz::m32_handle::{m32_handle, m32_host};
use ocerz::m32_qd::CgRect;

use crate::graphics::{qd_pixel, qd_rect, qd_rgb, reddish, test_agl, test_event_params, test_float_arrays, view_pixel};
use crate::*;

const CORESERVICES: &CStr = c"/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices";
const COREGRAPHICS: &CStr = c"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics";
const GLUT: &CStr = c"/System/Library/Frameworks/GLUT.framework/Versions/A/GLUT";
const ICONV: &CStr = c"/usr/lib/libiconv.2.dylib";
const CONTENT_RGN: u32 = 33; // kWindowContentRgn

fn string(s: &CStr) -> u32 {
    unsafe { m32_handle(cfstr(s)) }
}

/// A guest Point argument: v in the low half, h in the high.
const fn point(v: u32, h: u32) -> u32 {
    v | h << 16
}

/// A Boolean result.
fn truth(v: u32) -> bool {
    v & 0xff == 1
}

fn is_false(v: u32) -> bool {
    v & 0xff == 0
}

/// Menus arm64 HIToolbox dropped calls for.
fn test_menus() {
    let load = four(b"load");
    let mo = DATA + 0x1000;
    cross(CARBON, c"_CreateNewMenu", &[300, 0, mo]);
    let menu = m32_rd(mo);
    cross(
        CARBON,
        c"_AppendMenuItemTextWithCFString",
        &[menu, string(c"Load ROM"), 0, load, 0],
    );
    cross(CARBON, c"_DisableMenuCommand", &[menu, load]);
    check(
        "a disabled command",
        is_false(call(c"_IsMenuCommandEnabled", &[menu, load])),
    );
    call(c"_EnableMenuCommand", &[menu, load]);
    check(
        "EnableMenuCommand",
        truth(call(c"_IsMenuCommandEnabled", &[menu, load])),
    );
    call(c"_SetItemCmd", &[menu, 1, u32::from(b'O')]);
    call(c"_GetItemCmd", &[menu, 1, DATA + 0x1010]);
    check(
        "SetItemCmd and GetItemCmd",
        get::<i16>(DATA + 0x1010) == i16::from(b'O'),
    );
    cross(CARBON, c"_CreateNewMenu", &[301, 0, mo]);
    let hierarchical = -1i32 as u32; // kInsertHierarchicalMenu
    cross(CARBON, c"_InsertMenu", &[m32_rd(mo), hierarchical]);
    check(
        "SetMenuItemHierarchicalID",
        call(c"_SetMenuItemHierarchicalID", &[menu, 1, 301]) == 0,
    );
    call(c"_GetMenuItemHierarchicalID", &[menu, 1, DATA + 0x1014]);
    check("GetMenuItemHierarchicalID", get::<i16>(DATA + 0x1014) == 301);
    // a menu bar the program made itself, as Kega Fusion does
    let mine = unsafe { m32_handle(libc::calloc(1, 64)) };
    call(c"_SetMenuBar", &[mine]);
    call(c"_DisposeMenuBar", &[mine]);
    let bar = call(c"_GetMenuBar", &[]);
    check("GetMenuBar", bar != 0);
    call(c"_SetMenuBar", &[bar]);
    call(c"_DisposeMenuBar", &[bar]);
    // HMGetHelpMenu fills both outputs (GRID 2 retained the MenuRef it was left with), the same menu every time
    let (out, item) = (DATA + 0x1018, DATA + 0x101c);
    m32_wr(out, 0xc200_0008);
    put(item, 0xffffu16);
    check(
        "HMGetHelpMenu answers a menu",
        call(c"_HMGetHelpMenu", &[out, item]) == 0 && m32_rd(out) != 0 && m32_rd(out) != 0xc200_0008,
    );
    let help = m32_rd(out);
    let count = cross(CARBON, c"_CountMenuItems", &[help]);
    check(
        "... its first free item after the ones it has",
        get::<u16>(item) == (count + 1) as u16,
    );
    m32_wr(out, 0);
    call(c"_HMGetHelpMenu", &[out, 0]);
    check("... and the same one again", m32_rd(out) == help);
}

/// Controls arm64 HIToolbox dropped calls for, in window `w`.
fn test_controls(w: u32) {
    type NewRgn = unsafe extern "C" fn() -> *mut c_void;
    type RegionBounds = unsafe extern "C" fn(*mut c_void, *mut i16);
    // a push button: its reference value, 32-bit value, region and hit part
    let r = qd_rect(DATA + 0x1020, 20, 30, 40, 130);
    check(
        "CreatePushButtonControl",
        cross(
            CARBON,
            c"_CreatePushButtonControl",
            &[w, r, string(c"Push"), DATA + 0x1030],
        ) == 0,
    );
    let button = m32_rd(DATA + 0x1030);
    call(c"_SetControlReference", &[button, 0xcafe_1234]);
    check(
        "SetControlReference and GetControlReference",
        call(c"_GetControlReference", &[button]) == 0xcafe_1234,
    );
    call(c"_SetControl32BitMaximum", &[button, 1000]);
    call(c"_SetControl32BitValue", &[button, 1]);
    check(
        "the 32-bit value and maximum",
        call(c"_GetControl32BitMaximum", &[button]) == 1000 && call(c"_GetControl32BitValue", &[button]) == 1,
    );
    let (new_rgn, bounds): (NewRgn, RegionBounds) = (def(c"NewRgn"), def(c"GetRegionBounds"));
    let rgn = unsafe { new_rgn() };
    let hrgn = unsafe { m32_handle(rgn) };
    let structure = -1i32 as u32; // kControlStructureMetaPart
    check(
        "GetControlRegion",
        call(c"_GetControlRegion", &[button, structure, hrgn]) == 0,
    );
    let mut rb = [0i16; 4];
    unsafe { bounds(rgn, rb.as_mut_ptr()) };
    check("... is the control's frame in the window", rb == [20, 30, 40, 130]);
    let hit = |control: u32, p: u32| call(c"_TestControl", &[control, p]) as i16;
    check(
        "TestControl inside the button",
        hit(button, point(30, 80)) != 0 && hit(button, point(5, 5)) == 0,
    );
    check(
        "FindControl finds it",
        call(c"_FindControl", &[point(30, 80), w, DATA + 0x1034]) as i16 != 0 && m32_rd(DATA + 0x1034) == button,
    );
    check("IsControlEnabled", truth(call(c"_IsControlEnabled", &[button])));
    // GetControlPropertySize is the size of what SetControlProperty stored; a property never set answers its error
    let (grid, size) = (four(b"grid"), four(b"size"));
    m32_wr(DATA + 0x1038, 0x1122_3344);
    cross(CARBON, c"_SetControlProperty", &[button, grid, size, 12, DATA + 0x1100]);
    m32_wr(DATA + 0x103c, 0xdead_beef);
    check(
        "GetControlPropertySize",
        call(c"_GetControlPropertySize", &[button, grid, size, DATA + 0x103c]) == 0 && m32_rd(DATA + 0x103c) == 12,
    );
    let missing = call(
        c"_GetControlPropertySize",
        &[button, grid, four(b"none"), DATA + 0x103c],
    );
    check(
        "... of a property never set: errControlPropertyNotFound",
        missing as i32 == -5604,
    );
    // HIWindowSetBounds moves and sizes the window (GRID 2 sized its own with it); the invalidations answer noErr
    put(DATA + 0x1110, [140f32, 160.0, 320.0, 200.0]);
    let global = 1; // kHICoordSpace72DPIGlobal
    check(
        "HIWindowSetBounds",
        call(c"_HIWindowSetBounds", &[w, CONTENT_RGN, global, DATA + 0x1110]) == 0,
    );
    cross(CARBON, c"_GetWindowBounds", &[w, CONTENT_RGN, DATA + 0x1120]);
    check(
        "... GetWindowBounds answers it",
        get::<[i16; 4]>(DATA + 0x1120) == [160, 140, 360, 460],
    );
    let r = qd_rect(DATA + 0x1130, 0, 0, 20, 20);
    check("InvalWindowRect", call(c"_InvalWindowRect", &[w, r]) == 0);
    check("InvalWindowRgn", call(c"_InvalWindowRgn", &[w, hrgn]) == 0);
    test_user_pane(w);
}

/// A user pane keeps the procedures the program hands it.
fn test_user_pane(w: u32) {
    let draw = four(b"draw"); // kControlUserPaneDrawProcTag
    let (proc_, back) = (DATA + 0x1060, DATA + 0x1064);
    let r = qd_rect(DATA + 0x1040, 50, 10, 90, 60);
    check(
        "CreateUserPaneControl",
        call(c"_CreateUserPaneControl", &[w, r, 0, DATA + 0x1050]) == 0 && m32_rd(DATA + 0x1050) != 0,
    );
    let pane = m32_rd(DATA + 0x1050);
    m32_wr(proc_, 0x0012_3450);
    check(
        "SetControlData(kControlUserPaneDrawProcTag)",
        cross(CARBON, c"_SetControlData", &[pane, 0, draw, 4, proc_]) as i16 == 0,
    );
    m32_wr(back, 0);
    cross(CARBON, c"_GetControlData", &[pane, 0, draw, 4, back, 0]);
    check("GetControlData gives the procedure back", m32_rd(back) == 0x0012_3450);
    let hit = |p: u32| call(c"_TestControl", &[pane, p]) as i16;
    check(
        "a pane with no hit-test procedure is hit inside",
        hit(point(70, 20)) == 1 && hit(point(20, 70)) == 0,
    );
    m32_wr(proc_, 0);
    cross(CARBON, c"_SetControlData", &[pane, 0, draw, 4, proc_]);
    let root = DATA + 0x1070;
    cross(CARBON, c"_GetRootControl", &[w, root]);
    call(c"_CountSubControls", &[m32_rd(root), DATA + 0x1074]);
    check("CountSubControls", get::<u16>(DATA + 0x1074) >= 2);
}

pub fn test_carbon() {
    type Session = unsafe extern "C" fn() -> *mut c_void;
    let session = sym::<Session>(dlopen(COREGRAPHICS, libc::RTLD_LAZY), c"CGSessionCopyCurrentDictionary");
    if session.is_none_or(|s| unsafe { s() }.is_null()) {
        println!("test_m32: SKIP carbon (no window server session)");
        return;
    }
    // as m32 opens a program's libraries
    check(
        "Carbon opens",
        !dlopen(CARBON, libc::RTLD_LAZY | libc::RTLD_GLOBAL).is_null(),
    );
    let rect = [100i16, 120, 300, 520]; // top, left, bottom, right
    put(DATA + 0xa00, rect);
    m32_wr(DATA + 0xa10, 0);
    let document = 6; // kDocumentWindowClass
    check(
        "CreateNewWindow without the compositing attribute makes a window",
        cross(CARBON, c"_CreateNewWindow", &[document, 0, DATA + 0xa00, DATA + 0xa10]) == 0,
    );
    let w = m32_rd(DATA + 0xa10);
    check("... and hands the guest a window", w != 0);
    if w == 0 {
        return;
    }
    check(
        "GetWindowBounds answers the bounds it was made with",
        cross(CARBON, c"_GetWindowBounds", &[w, CONTENT_RGN, DATA + 0xa20]) == 0
            && get::<[i16; 4]>(DATA + 0xa20) == rect,
    );
    check(
        "SetWindowTitleWithCFString",
        cross(CARBON, c"_SetWindowTitleWithCFString", &[w, string(c"m32 carbon")]) == 0,
    );
    check(
        "CopyWindowTitleAsCFString gives the title back",
        cross(CARBON, c"_CopyWindowTitleAsCFString", &[w, DATA + 0xa30]) == 0
            && cftext(unsafe { m32_host(m32_rd(DATA + 0xa30)) }) == b"m32 carbon",
    );
    check(
        "IsWindowVisible before ShowWindow",
        is_false(cross(CARBON, c"_IsWindowVisible", &[w])),
    );
    check(
        "CreateNewMenu",
        cross(CARBON, c"_CreateNewMenu", &[128, 0, DATA + 0xa40]) == 0 && m32_rd(DATA + 0xa40) != 0,
    );
    let menu = m32_rd(DATA + 0xa40);
    check(
        "InsertMenuItemTextWithCFString",
        cross(
            CARBON,
            c"_InsertMenuItemTextWithCFString",
            &[menu, string(c"Open ROM"), 0, 0, four(b"open")],
        ) == 0,
    );
    check(
        "CountMenuItems counts it",
        cross(CARBON, c"_CountMenuItems", &[menu]) & 0xffff == 1,
    );
    let port = test_window_port(w);
    test_devices_and_cursors();
    test_regions();
    test_agl(port);
    test_event_params(w, port);
    test_float_arrays();
    test_menus();
    test_controls(w);
    cross(CARBON, c"_DisposeWindow", &[w]);
    check(
        "DisposeWindow takes the window's port with it",
        call(c"_IsValidPort", &[port]) == 0,
    );
}

/// The window's QuickDraw port: its content's size, drawn into in guest memory.
fn test_window_port(w: u32) -> u32 {
    let port = call(c"_GetWindowPort", &[w]);
    check(
        "GetWindowPort",
        port != 0 && call(c"_GetWindowPort", &[w]) == port && call(c"_GetWindowFromPort", &[port]) == w,
    );
    call(c"_SetPortWindowPort", &[w]);
    call(c"_GetPort", &[DATA + 0xa50]);
    check(
        "SetPortWindowPort makes it the current port",
        m32_rd(DATA + 0xa50) == port,
    );
    call(c"_GetPortBounds", &[port, DATA + 0xa60]);
    check(
        "a window's port bounds its content",
        get::<[i16; 4]>(DATA + 0xa60) == [0, 0, 200, 400],
    );
    qd_rgb(DATA + 0xa70, 0xffff, 0, 0);
    call(c"_RGBForeColor", &[DATA + 0xa70]);
    let r = qd_rect(DATA + 0xa80, 10, 10, 20, 20);
    call(c"_PaintRect", &[r]);
    let pmh = call(c"_GetPortPixMap", &[port]);
    check(
        "drawing into a window's port fills its pixels",
        qd_pixel(pmh, 15, 15) == 0xff0000 && qd_pixel(pmh, 25, 15) != 0xff0000,
    );
    let shown = |h, v| view_pixel(unsafe { m32_host(w) }, h, v);
    check(
        "... and the window's content view shows them, on white",
        reddish(shown(15, 15)) && shown(25, 15) == 0xffffff && shown(15, 185) == 0xffffff,
    );
    let at = DATA + 0xa90;
    put(at, [5i16, 7]); // v, h
    call(c"_LocalToGlobal", &[at]);
    check(
        "LocalToGlobal adds the content's top left",
        get::<[i16; 2]>(at) == [105, 127],
    );
    call(c"_GlobalToLocal", &[at]);
    check("GlobalToLocal takes it away", get::<[i16; 2]>(at) == [5, 7]);
    let q = [port, DATA + 0xaa0];
    check(
        "QDBeginCGContext on a window's port",
        call(c"_QDBeginCGContext", &q) == 0 && m32_rd(DATA + 0xaa0) != 0 && call(c"_QDEndCGContext", &q) == 0,
    );
    port
}

/// Devices, the main display first in global coordinates; the arrow and a system cursor become NSCursor's.
fn test_devices_and_cursors() {
    let bounds: unsafe extern "C" fn(u32) -> CgRect = def(c"CGDisplayBounds");
    let main_id: unsafe extern "C" fn() -> u32 = def(c"CGMainDisplayID");
    let gd = call(c"_GetMainDevice", &[]);
    let gr: [i16; 4] = get(m32_rd(gd) + 34);
    let mb = unsafe { bounds(main_id()) };
    check(
        "GetMainDevice bounds the main display",
        gd != 0
            && gr
                == [
                    mb.origin.y as i16,
                    mb.origin.x as i16,
                    (mb.origin.y + mb.size.height) as i16,
                    (mb.origin.x + mb.size.width) as i16,
                ],
    );
    check(
        "QDGetCGDirectDisplayID names it",
        call(c"_QDGetCGDirectDisplayID", &[gd]) == unsafe { main_id() },
    );
    check(
        "TestDeviceAttribute: mainScreen",
        truth(call(c"_TestDeviceAttribute", &[gd, 11])),
    );
    call(c"_GetQDGlobalsArrow", &[DATA + 0xab0]);
    call(c"_SetCursor", &[DATA + 0xab0]);
    let ibeam = call(c"_GetCursor", &[1]);
    check("GetCursor(iBeamCursor)", ibeam != 0 && m32_rd(ibeam) != 0);
    call(c"_SetCursor", &[m32_rd(ibeam)]);
}

/// The region and rectangle calls QuickDraw still exports cross.
fn test_regions() {
    let rgn = cross(APPSERVICES, c"_NewRgn", &[]);
    check("NewRgn", rgn != 0);
    let r = qd_rect(DATA + 0xac0, 1, 2, 30, 40);
    cross(APPSERVICES, c"_RectRgn", &[rgn, r]);
    cross(APPSERVICES, c"_GetRegionBounds", &[rgn, DATA + 0xac8]);
    check(
        "RectRgn and GetRegionBounds",
        bytes(DATA + 0xac0, 8) == bytes(DATA + 0xac8, 8),
    );
    check(
        "PtInRgn takes its Point by value",
        truth(cross(APPSERVICES, c"_PtInRgn", &[point(10, 20), rgn]))
            && is_false(cross(APPSERVICES, c"_PtInRgn", &[point(10, 50), rgn])),
    );
    call(c"_SetClip", &[rgn]);
    let clip = cross(APPSERVICES, c"_NewRgn", &[]);
    call(c"_GetClip", &[clip]);
    check(
        "SetClip and GetClip",
        truth(cross(APPSERVICES, c"_EqualRgn", &[rgn, clip])),
    );
    cross(APPSERVICES, c"_DisposeRgn", &[rgn]);
    cross(APPSERVICES, c"_DisposeRgn", &[clip]);
}

/// Through the databases: theme structures packed to 2, GNU libiconv's names, and dlsym of a function m32 cannot call.
pub fn test_db_shapes() {
    // HIThemeTrackDrawInfo, i386: version, kind, HIRect of floats at 6, min, max, value, reserved, attributes,
    // enableState, filler, then the scroll bar's viewsize and pressState at 42
    let (info, out) = (DATA + 0x3000, DATA + 0x3040);
    fill(info, 0, 48);
    put(info + 6, [10f32, 20.0, 15.0, 200.0]);
    put(info + 22, [0i32, 100, 50, 0]);
    put(info + 38, 4u16); // kThemeTrackShowThumb
    put(info + 42, 10i32);
    fill(out, 0, 16);
    let st = cross(CARBON, c"_HIThemeGetTrackBounds", &[info, out]);
    let [x, y, w, h] = get::<[f32; 4]>(out);
    check(
        "HIThemeGetTrackBounds reads the i386 HIThemeTrackDrawInfo", // about the bounds
        st == 0 && w > 0.0 && h > 100.0 && x >= 8.0 && x + w <= 27.0 && y >= 18.0 && y + h <= 222.0,
    );
    // HIThemeTextInfo, i386: 36 bytes, the font reference last; the dimensions come back as floats
    let _: CfStringCreate = host_fn(c"CFStringCreateWithCString");
    fill(DATA + 0x3080, 0, 36);
    m32_wr(DATA + 0x3084, 1); // kThemeStateActive
    fill(DATA + 0x30c0, 0, 12);
    let a = [
        string(c"Hello"),
        0,
        DATA + 0x3080,
        DATA + 0x30c0,
        DATA + 0x30c4,
        DATA + 0x30c8,
    ];
    let st = cross(CARBON, c"_HIThemeGetTextDimensions", &a);
    let [w, h] = get::<[f32; 2]>(DATA + 0x30c0);
    check(
        "HIThemeGetTextDimensions",
        st == 0 && w > 10.0 && w < 200.0 && h > 5.0 && h < 50.0,
    );
    // libiconv_open and libiconv_close are iconv_open and iconv_close
    put_str(DATA + 0x3100, "ISO-8859-1");
    put_str(DATA + 0x3110, "UTF-8");
    let cd = cross(ICONV, c"_libiconv_open", &[DATA + 0x3100, DATA + 0x3110]);
    check("libiconv_open", cd != 0 && cd != 0xffff_ffff);
    check("libiconv_close", cross(ICONV, c"_libiconv_close", &[cd]) == 0);
    // dlsym: NULL for a function no declaration lets m32 call, so the program takes its own fallback
    let rtld_default = -2i32 as u32;
    put_str(DATA + 0x3120, "CGContextGetType");
    put_str(DATA + 0x3140, "CGFontGetGlyphPath");
    check(
        "dlsym of a function m32 cannot call",
        call(c"_dlsym", &[rtld_default, DATA + 0x3120]) == 0,
    );
    check(
        "dlsym of a special",
        call(c"_dlsym", &[rtld_default, DATA + 0x3140]) != 0,
    );
    // a pointer variable's address stands for the host's: GLUT_BITMAP_HELVETICA_12 is &glutBitmapHelvetica12
    let hfont = sym::<*mut c_void>(dlopen(GLUT, libc::RTLD_LAZY), c"glutBitmapHelvetica12");
    let gfont = export(GLUT, c"_glutBitmapHelvetica12");
    check(
        "GLUT's font variable is the host's",
        gfont != 0 && hfont == Some(unsafe { m32_host(gfont) }),
    );
    // errno: a call that sets none leaves the guest's as it was, whatever the host's last was (libvorbisfile)
    let slot = call(c"___error", &[]);
    m32_wr(slot, 0);
    unsafe { *libc::__error() = libc::ENOENT };
    cross(LIBSYSTEM, c"_getpid", &[]);
    check("a call that sets no errno leaves the guest's", m32_rd(slot) == 0);
    cross(LIBSYSTEM, c"_close", &[0xffff_ffff]);
    check(
        "a call that fails sets the guest's errno",
        m32_rd(slot) == libc::EBADF as u32,
    );
    test_ae_desc();
}

/// Carbon's structures packed to 2: an AEDesc is {DescType, pointer}, 8 bytes on i386 and 12 on arm64, the pointer at
/// 4 on both ("R{2up}", the generator's notation).
fn test_ae_desc() {
    let packed = unsafe { ocerz::m32_cross::m32_sig_parse(c"v(R{2up})".as_ptr(), 0) };
    check("a packed host structure's layout", unsafe {
        !packed.is_null() && (*packed).arg[0].ssize == 12 && (*packed).arg[0].moff[1] == 4
    });
    unsafe { libc::free(packed.cast()) };
    let ty = four(b"type");
    let (desc, word) = (DATA + 0x3200, DATA + 0x3210);
    m32_wr(word, 0x1234_5678);
    fill(desc, 0xff, 12);
    let err = cross(CORESERVICES, c"_AECreateDesc", &[ty, word, 4, desc]) as i16;
    check(
        "AECreateDesc fills an i386 AEDesc",
        err == 0 && m32_rd(desc) == ty && m32_rd(desc + 4) != 0 && m32_rd(desc + 8) == 0xffff_ffff,
    );
    check(
        "AEGetDescDataSize reads it",
        cross(CORESERVICES, c"_AEGetDescDataSize", &[desc]) == 4,
    );
    m32_wr(word + 4, 0);
    cross(CORESERVICES, c"_AEGetDescData", &[desc, word + 4, 4]);
    check("AEGetDescData", m32_rd(word + 4) == 0x1234_5678);
    check(
        "AEDisposeDesc",
        cross(CORESERVICES, c"_AEDisposeDesc", &[desc]) == 0 && m32_rd(desc + 4) == 0,
    );
}

/// CGDataProviderCreate's guest callbacks feed a host sequential provider, as SDL_image's images from an SDL_RWops
/// are read: getBytes hands out "AAAABBBB" once, rewind starts it over.
pub fn test_data_provider() {
    const GET: u32 = CODE + 0x3900;
    const NOP: u32 = CODE + 0x3940;
    const REWIND: u32 = CODE + 0x3950;
    const INFO: u32 = DATA + 0x4d00;
    const CBS: u32 = DATA + 0x4d10;
    #[rustfmt::skip]
    put_bytes(GET, &[
        0x8b, 0x44, 0x24, 0x04,                     // mov eax, [esp+4] (info)
        0x83, 0x38, 0x00, 0x75, 0x1d,               // cmp dword [eax], 0; jne done
        0xc7, 0x00, 0x01, 0x00, 0x00, 0x00,         // mov dword [eax], 1
        0x8b, 0x54, 0x24, 0x08,                     // mov edx, [esp+8] (buffer)
        0xc7, 0x02, 0x41, 0x41, 0x41, 0x41,         // mov dword [edx], "AAAA"
        0xc7, 0x42, 0x04, 0x42, 0x42, 0x42, 0x42,   // mov dword [edx+4], "BBBB"
        0xb8, 0x08, 0x00, 0x00, 0x00, 0xc3,         // mov eax, 8; ret
        0x31, 0xc0, 0xc3,                           // done: xor eax, eax; ret
    ]);
    put(NOP, 0xc3u8);
    // [info] = 0
    put_bytes(REWIND, &[0x8b, 0x44, 0x24, 0x04, 0xc7, 0x00, 0, 0, 0, 0, 0xc3]);
    m32_wr(INFO, 0);
    put(CBS, [GET, NOP, REWIND, NOP]);
    let provider = call(c"_CGDataProviderCreate", &[INFO, CBS]);
    check("CGDataProviderCreate over guest callbacks", provider != 0);
    if provider == 0 {
        return;
    }
    let copy: unsafe extern "C" fn(*const c_void) -> *const c_void = def(c"CGDataProviderCopyData");
    let length: unsafe extern "C" fn(*const c_void) -> isize = def(c"CFDataGetLength");
    let start: unsafe extern "C" fn(*const c_void) -> *const [u8; 8] = def(c"CFDataGetBytePtr");
    set_esp();
    let data = unsafe { copy(m32_host(provider)) };
    check("... the host reads the guest's bytes through it", unsafe {
        !data.is_null() && length(data) == 8 && &*start(data) == b"AAAABBBB"
    });
}

/// CGDisplayBestModeForParameters chooses among the display's modes as Mac OS X did, where today's answers some large
/// mode, never exact.
pub fn test_display_modes() {
    let cg = dlopen(COREGRAPHICS, libc::RTLD_LAZY);
    if cg.is_null() {
        return;
    }
    type Current = unsafe extern "C" fn(u32) -> *const c_void;
    let main_display: unsafe extern "C" fn() -> u32 = def(c"CGMainDisplayID");
    let Some(current) = sym::<Current>(cg, c"CGDisplayCurrentMode") else {
        return;
    };
    let lookup: unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void = def(c"CFDictionaryGetValue");
    let number: unsafe extern "C" fn(*const c_void, isize, *mut i64) -> u8 = def(c"CFNumberGetValue");
    let display = unsafe { main_display() };
    let mode = unsafe { current(display) };
    if mode.is_null() {
        return; // no display
    }
    let value = |mode: *const c_void, key: &CStr| {
        let mut v = 0i64;
        unsafe {
            number(lookup(mode, cfstr(key)), 9 /* kCFNumberLongType */, &mut v)
        };
        v
    };
    let (w, h, b) = (
        value(mode, c"Width"),
        value(mode, c"Height"),
        value(mode, c"BitsPerPixel"),
    );
    let exact = DATA + 0x4c00;
    m32_wr(exact, 7);
    let best = |w: u32, h: u32| call(c"_CGDisplayBestModeForParameters", &[display, b as u32, w, h, exact]);
    let host = |g: u32| unsafe { m32_host(g) }.cast_const();
    let got = best(w as u32, h as u32);
    check(
        "the current mode's size and depth are an exact match",
        got != 0 && m32_rd(exact) == 1 && value(host(got), c"Width") == w && value(host(got), c"Height") == h,
    );
    let got = best(1, 1);
    check(
        "... a smaller size answers a mode at least that large, not exact",
        got != 0 && m32_rd(exact) == 0 && value(host(got), c"Width") >= 1,
    );
    let got = best(100_000, 100_000);
    check(
        "... and a size no mode has, the current mode",
        got != 0 && host(got) == mode && m32_rd(exact) == 0,
    );
}
