//! Carbon menus and controls for i386 guests (include/ocerz/m32.h), on what Apple silicon's HIToolbox keeps.  The menu
//! and control calls that arm64 HIToolbox still exports cross through the databases (tools/sdkgen, declare_hidden);
//! these are the ones it dropped, made from their HIView and menu successors, with Carbon's documented contracts:
//!
//!   menus      EnableMenuCommand and IsMenuCommandEnabled find the item by command (GetIndMenuItemWithCommandID);
//!              SetItemCmd and GetItemCmd are its command key; the hierarchical ID calls go through the submenu's
//!              MenuRef; GetMenuBar, SetMenuBar and DisposeMenuBar keep the menus of the menu bar in a handle of
//!              their own; HMGetHelpMenu is the menu bar's Help menu, made when it has none
//!   controls   EmbedControl and AutoEmbedControl add a subview; a control's reference value is a control property;
//!              GetControlRegion is its frame in the window's coordinates; the 32-bit value, minimum, maximum and
//!              view size are the HIView's; SetControlBounds sets its frame; CountSubControls counts subviews;
//!              GetControlDataSize asks GetControlData; Draw1Control, DrawControls and UpdateControls ask for a redraw;
//!              TestControl and FindControl send the view a hit-test event; HandleControlClick and TrackControl
//!              click the part hit (HIViewSimulateClick); IsControlEnabled is HIViewIsEnabled; GetControlPropertySize
//!              reads the property (GetControlProperty) to learn its size
//!   windows    HIWindowSetBounds is SetWindowBounds of the rectangle in points; InvalWindowRect and InvalWindowRgn
//!              ask the content view for a redraw (of the rectangle, of all of it); ValidWindowRect and
//!              ValidWindowRgn, which only take a redraw back, do nothing.  GRID 2 set its window's bounds with
//!              HIWindowSetBounds and, answered 0 and left at the size it was made with, sat there
//!   user panes a view of a class of m32's own (CreateUserPaneControl) that keeps the guest's draw, hit-test,
//!              tracking, activate and focus procedures (SetControlData's kControlUserPane...ProcTag) and calls them;
//!              a draw procedure draws with QuickDraw into the window's port (src/m32_qd.c), which the pane then
//!              shows
//!
//! Most of the old control kinds (radio buttons, bevel buttons, sliders, tabs, pop-up buttons, edit text, scroll bars,
//! group boxes, the Data Browser) are gone from arm64 HIToolbox and m32 does not make them yet (docs/m32.md).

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

/// C `__ASSERT_MACROS_DEFINE_VERSIONS_WITHOUT_UNDERSCORES` (src/m32_controls.c:32).
const __ASSERT_MACROS_DEFINE_VERSIONS_WITHOUT_UNDERSCORES: u64 = 0u64;

// TODO(port): C function-like macro `RET` at src/m32_controls.c:40

// TODO(port): C function-like macro `A` at src/m32_controls.c:41

// TODO(port): C function-like macro `H` at src/m32_controls.c:42

/// C `QdPoint` (m32_controls.c:45).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct QdPoint {
    pub v: i16,
    pub h: i16,
}

const _: () = {
    assert!(core::mem::offset_of!(QdPoint, v) == 0);
    assert!(core::mem::offset_of!(QdPoint, h) == 2);
    assert!(core::mem::size_of::<QdPoint>() == 4);
    assert!(core::mem::align_of::<QdPoint>() == 2);
};

impl Default for QdPoint {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `QdRect` (m32_controls.c:46).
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

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_controls.c:50:8)` (m32_controls.c:50).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HiT {
    pub get_ind_item: Option<unsafe extern "C" fn(*mut c_void, u32, u32, *mut *mut c_void, *mut u16) -> i32>,
    pub enable_item: Option<unsafe extern "C" fn(*mut c_void, u16)>,
    pub item_enabled: Option<unsafe extern "C" fn(*mut c_void, u16) -> u8>,
    pub set_cmd_key: Option<unsafe extern "C" fn(*mut c_void, u16, u8, u16) -> i32>,
    pub get_cmd_key: Option<unsafe extern "C" fn(*mut c_void, u16, u8, *mut u16) -> i32>,
    pub set_submenu: Option<unsafe extern "C" fn(*mut c_void, u16, *mut c_void) -> i32>,
    pub get_submenu: Option<unsafe extern "C" fn(*mut c_void, u16, *mut *mut c_void) -> i32>,
    pub menu_handle: Option<unsafe extern "C" fn(i16) -> *mut c_void>,
    pub menu_id: Option<unsafe extern "C" fn(*mut c_void) -> i16>,
    pub root_menu: Option<unsafe extern "C" fn() -> *mut c_void>,
    pub count_items: Option<unsafe extern "C" fn(*mut c_void) -> u16>,
    pub clear_menu_bar: Option<unsafe extern "C" fn()>,
    pub insert_menu: Option<unsafe extern "C" fn(*mut c_void, i16)>,
    pub add_subview: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>,
    pub set_property: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64, *const c_void) -> i32>,
    pub get_property: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64, *mut u64, *mut c_void) -> i32>,
    pub get_frame: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>,
    pub set_frame: Option<unsafe extern "C" fn(*mut c_void, *const c_void) -> i32>,
    pub superview: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub convert_rect: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32>,
    pub convert_point: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32>,
    pub view_root: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub find_by_id: Option<unsafe extern "C" fn(*mut c_void, /* struct ControlID */ [u8; 0], *mut *mut c_void) -> i32>,
    pub view_window: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub needs_display: Option<unsafe extern "C" fn(*mut c_void, u8) -> i32>,
    pub get_value: Option<unsafe extern "C" fn(*mut c_void) -> i32>,
    pub set_value: Option<unsafe extern "C" fn(*mut c_void, i32) -> i32>,
    pub get_min: Option<unsafe extern "C" fn(*mut c_void) -> i32>,
    pub set_min: Option<unsafe extern "C" fn(*mut c_void, i32) -> i32>,
    pub get_max: Option<unsafe extern "C" fn(*mut c_void) -> i32>,
    pub set_max: Option<unsafe extern "C" fn(*mut c_void, i32) -> i32>,
    pub get_view_size: Option<unsafe extern "C" fn(*mut c_void) -> i32>,
    pub set_view_size: Option<unsafe extern "C" fn(*mut c_void, i32) -> i32>,
    pub first_subview: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub next_view: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub is_enabled: Option<unsafe extern "C" fn(*mut c_void, *mut u16) -> u8>,
    pub simulate_click: Option<unsafe extern "C" fn(*mut c_void, i16, u32, *mut i16) -> i32>,
    pub get_control_data: Option<unsafe extern "C" fn(*mut c_void, i16, u32, i64, *mut c_void, *mut i64) -> i32>,
    pub create_event: Option<unsafe extern "C" fn(*const c_void, u32, u32, f64, u32, *mut *mut c_void) -> i32>,
    pub set_param: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64, *const c_void) -> i32>,
    pub get_param: Option<unsafe extern "C" fn(*mut c_void, u32, u32, *mut u32, u64, *mut u64, *mut c_void) -> i32>,
    pub send_event: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>,
    pub control_target: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub register_subclass: Option<
        unsafe extern "C" fn(
            *const c_void,
            *const c_void,
            u32,
            Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32>,
            u64,
            *const c_void,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32,
    >,
    pub hiobject_create: Option<unsafe extern "C" fn(*const c_void, *mut c_void, *mut *mut c_void) -> i32>,
    pub set_visible: Option<unsafe extern "C" fn(*mut c_void, u8) -> i32>,
    pub get_bounds: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>,
    pub event_class: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
    pub event_kind: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
    pub set_window_bounds: Option<unsafe extern "C" fn(*mut c_void, u16, *const QdRect) -> i32>,
    pub needs_display_rect: Option<unsafe extern "C" fn(*mut c_void, *const c_void, u8) -> i32>,
    pub cf_release: Option<unsafe extern "C" fn(*const c_void)>,
}

const _: () = {
    assert!(core::mem::offset_of!(HiT, get_ind_item) == 0);
    assert!(core::mem::offset_of!(HiT, enable_item) == 8);
    assert!(core::mem::offset_of!(HiT, item_enabled) == 16);
    assert!(core::mem::offset_of!(HiT, set_cmd_key) == 24);
    assert!(core::mem::offset_of!(HiT, get_cmd_key) == 32);
    assert!(core::mem::offset_of!(HiT, set_submenu) == 40);
    assert!(core::mem::offset_of!(HiT, get_submenu) == 48);
    assert!(core::mem::offset_of!(HiT, menu_handle) == 56);
    assert!(core::mem::offset_of!(HiT, menu_id) == 64);
    assert!(core::mem::offset_of!(HiT, root_menu) == 72);
    assert!(core::mem::offset_of!(HiT, count_items) == 80);
    assert!(core::mem::offset_of!(HiT, clear_menu_bar) == 88);
    assert!(core::mem::offset_of!(HiT, insert_menu) == 96);
    assert!(core::mem::offset_of!(HiT, add_subview) == 104);
    assert!(core::mem::offset_of!(HiT, set_property) == 112);
    assert!(core::mem::offset_of!(HiT, get_property) == 120);
    assert!(core::mem::offset_of!(HiT, get_frame) == 128);
    assert!(core::mem::offset_of!(HiT, set_frame) == 136);
    assert!(core::mem::offset_of!(HiT, superview) == 144);
    assert!(core::mem::offset_of!(HiT, convert_rect) == 152);
    assert!(core::mem::offset_of!(HiT, convert_point) == 160);
    assert!(core::mem::offset_of!(HiT, view_root) == 168);
    assert!(core::mem::offset_of!(HiT, find_by_id) == 176);
    assert!(core::mem::offset_of!(HiT, view_window) == 184);
    assert!(core::mem::offset_of!(HiT, needs_display) == 192);
    assert!(core::mem::offset_of!(HiT, get_value) == 200);
    assert!(core::mem::offset_of!(HiT, set_value) == 208);
    assert!(core::mem::offset_of!(HiT, get_min) == 216);
    assert!(core::mem::offset_of!(HiT, set_min) == 224);
    assert!(core::mem::offset_of!(HiT, get_max) == 232);
    assert!(core::mem::offset_of!(HiT, set_max) == 240);
    assert!(core::mem::offset_of!(HiT, get_view_size) == 248);
    assert!(core::mem::offset_of!(HiT, set_view_size) == 256);
    assert!(core::mem::offset_of!(HiT, first_subview) == 264);
    assert!(core::mem::offset_of!(HiT, next_view) == 272);
    assert!(core::mem::offset_of!(HiT, is_enabled) == 280);
    assert!(core::mem::offset_of!(HiT, simulate_click) == 288);
    assert!(core::mem::offset_of!(HiT, get_control_data) == 296);
    assert!(core::mem::offset_of!(HiT, create_event) == 304);
    assert!(core::mem::offset_of!(HiT, set_param) == 312);
    assert!(core::mem::offset_of!(HiT, get_param) == 320);
    assert!(core::mem::offset_of!(HiT, send_event) == 328);
    assert!(core::mem::offset_of!(HiT, control_target) == 336);
    assert!(core::mem::offset_of!(HiT, register_subclass) == 344);
    assert!(core::mem::offset_of!(HiT, hiobject_create) == 352);
    assert!(core::mem::offset_of!(HiT, set_visible) == 360);
    assert!(core::mem::offset_of!(HiT, get_bounds) == 368);
    assert!(core::mem::offset_of!(HiT, event_class) == 376);
    assert!(core::mem::offset_of!(HiT, event_kind) == 384);
    assert!(core::mem::offset_of!(HiT, set_window_bounds) == 392);
    assert!(core::mem::offset_of!(HiT, needs_display_rect) == 400);
    assert!(core::mem::offset_of!(HiT, cf_release) == 408);
    assert!(core::mem::size_of::<HiT>() == 416);
    assert!(core::mem::align_of::<HiT>() == 8);
};

impl Default for HiT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_controls.c:50:8) hi` (src/m32_controls.c:104).
static HI: crate::util::RacyCell<HiT> =
    // SAFETY: all-zero bytes are a valid `HiT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_controls.c:106
/// C `static pthread_once_t g_once` (src/m32_controls.c:106).
static G_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ok` (src/m32_controls.c:107).
static G_OK: AtomicI32 = AtomicI32::new(0);

/// C `static const HIViewID * g_content_id` (src/m32_controls.c:108).
static G_CONTENT_ID: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Port of C `load` (src/m32_controls.c:109).
fn load() {
    todo!("port load")
}

// TODO(port): C macro L = ( field , name ) ok &= ( * ( void * * ) & hi . field = h ? dlsym ( h , name ) : NULL ) != NULL (src/m32_controls.c:113)

/// Port of C `ready` (src/m32_controls.c:140).
fn ready() -> i32 {
    todo!("port ready")
}

/// Port of C `wr16` (src/m32_controls.c:142).
fn wr16(g: u32, v: i16) {
    todo!("port wr16")
}

/// Port of C `sp_EnableMenuCommand` (src/m32_controls.c:147).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_enable_menu_command(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_EnableMenuCommand")
}

/// Port of C `sp_IsMenuCommandEnabled` (src/m32_controls.c:156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_is_menu_command_enabled(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_IsMenuCommandEnabled")
}

/// Port of C `sp_SetItemCmd` (src/m32_controls.c:164).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_item_cmd(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetItemCmd")
}

/// Port of C `sp_GetItemCmd` (src/m32_controls.c:171).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_item_cmd(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetItemCmd")
}

/// Port of C `sp_SetMenuItemHierarchicalID` (src/m32_controls.c:182).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_menu_item_hierarchical_id(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetMenuItemHierarchicalID")
}

/// Port of C `sp_GetMenuItemHierarchicalID` (src/m32_controls.c:191).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_menu_item_hierarchical_id(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetMenuItemHierarchicalID")
}

/// C `MENU_BAR_MAGIC` (src/m32_controls.c).
const MENU_BAR_MAGIC: i64 = 1833066866;

/// C `MenuBar` (m32_controls.c:204).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MenuBar {
    pub magic: u32,
    pub n: i32,
    pub menus: [*mut c_void; 64],
}

const _: () = {
    assert!(core::mem::offset_of!(MenuBar, magic) == 0);
    assert!(core::mem::offset_of!(MenuBar, n) == 4);
    assert!(core::mem::offset_of!(MenuBar, menus) == 8);
    assert!(core::mem::size_of::<MenuBar>() == 520);
    assert!(core::mem::align_of::<MenuBar>() == 8);
};

impl Default for MenuBar {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `menu_bar` (src/m32_controls.c:206).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn menu_bar(g: u32) -> *mut MenuBar {
    todo!("port menu_bar")
}

/// Port of C `sp_GetMenuBar` (src/m32_controls.c:212).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_menu_bar(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetMenuBar")
}

/// Port of C `sp_SetMenuBar` (src/m32_controls.c:231).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_menu_bar(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetMenuBar")
}

/// Port of C `sp_DisposeMenuBar` (src/m32_controls.c:242).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dispose_menu_bar(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_DisposeMenuBar")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_controls.c:260:8)` (m32_controls.c:260).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HmT {
    pub create: Option<unsafe extern "C" fn(i16, u32, *mut *mut c_void) -> i32>,
    pub set_title: Option<unsafe extern "C" fn(*mut c_void, *const c_void) -> i32>,
    pub copy_title: Option<unsafe extern "C" fn(*mut c_void, *mut *const c_void) -> i32>,
    pub make_str: Option<unsafe extern "C" fn(*const c_void, *const c_char, u32) -> *const c_void>,
    pub compare: Option<unsafe extern "C" fn(*const c_void, *const c_void, u64) -> i64>,
}

const _: () = {
    assert!(core::mem::offset_of!(HmT, create) == 0);
    assert!(core::mem::offset_of!(HmT, set_title) == 8);
    assert!(core::mem::offset_of!(HmT, copy_title) == 16);
    assert!(core::mem::offset_of!(HmT, make_str) == 24);
    assert!(core::mem::offset_of!(HmT, compare) == 32);
    assert!(core::mem::size_of::<HmT>() == 40);
    assert!(core::mem::align_of::<HmT>() == 8);
};

impl Default for HmT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_controls.c:260:8) hm` (src/m32_controls.c:266).
static HM: crate::util::RacyCell<HmT> =
    // SAFETY: all-zero bytes are a valid `HmT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `help_menu` (src/m32_controls.c:268).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn help_menu() -> *mut c_void {
    todo!("port help_menu")
}

/// Port of C `sp_HMGetHelpMenu` (src/m32_controls.c:305).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_hmget_help_menu(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_HMGetHelpMenu")
}

/// Port of C `content_view` (src/m32_controls.c:318).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn content_view(window: *mut c_void) -> *mut c_void {
    todo!("port content_view")
}

/// Port of C `frame_in_window` (src/m32_controls.c:327).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn frame_in_window(control: *mut c_void, r: *mut c_void) -> i32 {
    todo!("port frame_in_window")
}

/// Port of C `sp_EmbedControl` (src/m32_controls.c:337).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_embed_control(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_EmbedControl")
}

/// Port of C `sp_AutoEmbedControl` (src/m32_controls.c:342).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_auto_embed_control(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AutoEmbedControl")
}

/// C `PROP_CREATOR` (src/m32_controls.c).
const PROP_CREATOR: i64 = 1868788346;

/// C `PROP_REFCON` (src/m32_controls.c).
const PROP_REFCON: i64 = 1919312750;

/// Port of C `sp_SetControlReference` (src/m32_controls.c:350).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_control_reference(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetControlReference")
}

/// Port of C `sp_GetControlReference` (src/m32_controls.c:358).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_control_reference(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetControlReference")
}

/// Port of C `sp_GetControlRegion` (src/m32_controls.c:368).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_control_region(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetControlRegion")
}

/// Port of C `sp_SetControlBounds` (src/m32_controls.c:384).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_control_bounds(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetControlBounds")
}

/// Port of C `sp_GetValue` (src/m32_controls.c:396).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_value(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetValue")
}

/// Port of C `sp_SetValue` (src/m32_controls.c:397).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_value(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetValue")
}

/// Port of C `sp_GetMinimum` (src/m32_controls.c:398).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_minimum(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetMinimum")
}

/// Port of C `sp_SetMinimum` (src/m32_controls.c:399).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_minimum(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetMinimum")
}

/// Port of C `sp_GetMaximum` (src/m32_controls.c:400).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_maximum(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetMaximum")
}

/// Port of C `sp_SetMaximum` (src/m32_controls.c:401).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_maximum(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetMaximum")
}

/// Port of C `sp_GetViewSize` (src/m32_controls.c:402).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_view_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetViewSize")
}

/// Port of C `sp_SetViewSize` (src/m32_controls.c:403).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_view_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetViewSize")
}

/// Port of C `clamp16` (src/m32_controls.c:405).
fn clamp16(v: i32) -> u32 {
    todo!("port clamp16")
}

/// Port of C `sp_GetMinimum16` (src/m32_controls.c:406).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_minimum16(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetMinimum16")
}

/// Port of C `sp_GetMaximum16` (src/m32_controls.c:407).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_maximum16(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetMaximum16")
}

/// Port of C `sp_SetMinimum16` (src/m32_controls.c:408).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_minimum16(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetMinimum16")
}

/// Port of C `sp_SetMaximum16` (src/m32_controls.c:409).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_maximum16(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetMaximum16")
}

/// Port of C `sp_CountSubControls` (src/m32_controls.c:412).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_count_sub_controls(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CountSubControls")
}

/// Port of C `sp_GetControlDataSize` (src/m32_controls.c:425).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_control_data_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetControlDataSize")
}

/// Port of C `sp_GetControlPropertySize` (src/m32_controls.c:436).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_control_property_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetControlPropertySize")
}

/// Port of C `sp_Draw1Control` (src/m32_controls.c:449).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_draw1_control(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_Draw1Control")
}

/// Port of C `sp_DrawControls` (src/m32_controls.c:450).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_draw_controls(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_DrawControls")
}

/// Port of C `sp_IsControlEnabled` (src/m32_controls.c:458).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_is_control_enabled(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_IsControlEnabled")
}

/// Port of C `part_at` (src/m32_controls.c:461).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn part_at(control: *mut c_void, where_: QdPoint) -> i16 {
    todo!("port part_at")
}

/// Port of C `point_arg` (src/m32_controls.c:479).
fn point_arg(w: u32) -> QdPoint {
    todo!("port point_arg")
}

/// Port of C `sp_TestControl` (src/m32_controls.c:482).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_test_control(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_TestControl")
}

/// Port of C `subview_at` (src/m32_controls.c:485).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn subview_at(view: *mut c_void, where_: QdPoint) -> *mut c_void {
    todo!("port subview_at")
}

/// Port of C `sp_FindControl` (src/m32_controls.c:499).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_find_control(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FindControl")
}

/// Port of C `click` (src/m32_controls.c:513).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn click(cpu: *mut Cpu, modifiers: u32) -> i32 {
    todo!("port click")
}

/// Port of C `sp_HandleControlClick` (src/m32_controls.c:522).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_handle_control_click(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_HandleControlClick")
}

/// Port of C `sp_TrackControl` (src/m32_controls.c:523).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_track_control(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_TrackControl")
}

/// C `TAG_DRAW` (src/m32_controls.c).
const TAG_DRAW: i64 = 1685217655;

/// C `TAG_HITTEST` (src/m32_controls.c).
const TAG_HITTEST: i64 = 1751741556;

/// C `TAG_TRACKING` (src/m32_controls.c).
const TAG_TRACKING: i64 = 1953653099;

/// C `TAG_IDLE` (src/m32_controls.c).
const TAG_IDLE: i64 = 1768189029;

/// C `TAG_KEYDOWN` (src/m32_controls.c).
const TAG_KEYDOWN: i64 = 1801812324;

/// C `TAG_ACTIVATE` (src/m32_controls.c).
const TAG_ACTIVATE: i64 = 1633907817;

/// C `TAG_FOCUS` (src/m32_controls.c).
const TAG_FOCUS: i64 = 1718575977;

/// C `TAG_BACKGROUND` (src/m32_controls.c).
const TAG_BACKGROUND: i64 = 1650549611;

// TODO(port): initializer at src/m32_controls.c:529
/// C `static const uint32_t[8] g_pane_tags` (src/m32_controls.c:529).
static G_PANE_TAGS: crate::util::RacyCell<[u32; 8]> =
    // SAFETY: all-zero bytes are a valid `[u32; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `UserPane` (m32_controls.c:532).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct UserPane {
    pub view: *mut c_void,
    pub proc: [u32; 8],
}

const _: () = {
    assert!(core::mem::offset_of!(UserPane, view) == 0);
    assert!(core::mem::offset_of!(UserPane, proc) == 8);
    assert!(core::mem::size_of::<UserPane>() == 40);
    assert!(core::mem::align_of::<UserPane>() == 8);
};

impl Default for UserPane {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `pane_proc` (src/m32_controls.c:537).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pane_proc(p: *const UserPane, tag: u32) -> u32 {
    todo!("port pane_proc")
}

/// Port of C `to_window` (src/m32_controls.c:546).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn to_window(view: *mut c_void, local: /* struct CGPoint */ [u8; 0]) -> QdPoint {
    todo!("port to_window")
}

/// Port of C `pane_event` (src/m32_controls.c:554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pane_event(next: *mut c_void, e: *mut c_void, data: *mut c_void) -> i32 {
    todo!("port pane_event")
}

/// Port of C `pane_class` (src/m32_controls.c:658).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pane_class() -> *const c_void {
    todo!("port pane_class")
}

/// Port of C `sp_CreateUserPaneControl` (src/m32_controls.c:682).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_create_user_pane_control(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CreateUserPaneControl")
}

/// Port of C `sp_HIWindowSetBounds` (src/m32_controls.c:707).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_hiwindow_set_bounds(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_HIWindowSetBounds")
}

/// Port of C `sp_InvalWindowRect` (src/m32_controls.c:719).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_inval_window_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_InvalWindowRect")
}

/// Port of C `sp_InvalWindowRgn` (src/m32_controls.c:731).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_inval_window_rgn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_InvalWindowRgn")
}

/// Port of C `sp_Nothing` (src/m32_controls.c:742).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nothing(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_Nothing")
}

/// Port of C `sp_StillDown` (src/m32_controls.c:745).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_still_down(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_StillDown")
}

/// Port of C `sp_ThemeStyleOne` (src/m32_controls.c:756).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_theme_style_one(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ThemeStyleOne")
}

/// C `const M32SpecialEntry[52] m32_controls_specials`.
pub static M32_CONTROLS_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
