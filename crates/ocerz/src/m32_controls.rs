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

use crate::cpu::Cpu;
use crate::m32::{M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_wr};
use crate::m32_callback::m32_callback;
use crate::m32_handle::{m32_handle, m32_host, m32_is_handle};
use crate::m32_qd::{CgPoint, CgRect, QdPoint, QdRect};
use crate::types::diag_write;
use crate::util::fn_ptr;
use crate::{diag, host_api, m32_handlers, m32_table};
use core::ffi::{CStr, c_char, c_void};
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};

type Ref = *mut c_void;

const NO_ERR: i32 = 0;
const PARAM_ERR: i32 = -50;
const EVENT_NOT_HANDLED: i32 = -9874;
const UTF8: u32 = 0x0800_0100;
const CARBON: &CStr = c"/System/Library/Frameworks/Carbon.framework/Carbon";

const fn four(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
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

type EventHandler = unsafe extern "C" fn(*mut c_void, Ref, *mut c_void) -> i32;

host_api! {
    struct Hi {
        get_ind_item: c"GetIndMenuItemWithCommandID" = fn(Ref, u32, u32, *mut Ref, *mut u16) -> i32;
        enable_item: c"EnableMenuItem" = fn(Ref, u16);
        item_enabled: c"IsMenuItemEnabled" = fn(Ref, u16) -> u8;
        set_cmd_key: c"SetMenuItemCommandKey" = fn(Ref, u16, u8, u16) -> i32;
        get_cmd_key: c"GetMenuItemCommandKey" = fn(Ref, u16, u8, *mut u16) -> i32;
        set_submenu: c"SetMenuItemHierarchicalMenu" = fn(Ref, u16, Ref) -> i32;
        get_submenu: c"GetMenuItemHierarchicalMenu" = fn(Ref, u16, *mut Ref) -> i32;
        menu_handle: c"GetMenuHandle" = fn(i16) -> Ref;
        menu_id: c"GetMenuID" = fn(Ref) -> i16;
        root_menu: c"AcquireRootMenu" = fn() -> Ref;
        count_items: c"CountMenuItems" = fn(Ref) -> u16;
        clear_menu_bar: c"ClearMenuBar" = fn();
        insert_menu: c"InsertMenu" = fn(Ref, i16);
        add_subview: c"HIViewAddSubview" = fn(Ref, Ref) -> i32;
        set_property: c"SetControlProperty" = fn(Ref, u32, u32, u64, *const c_void) -> i32;
        get_property: c"GetControlProperty" = fn(Ref, u32, u32, u64, *mut u64, *mut c_void) -> i32;
        get_frame: c"HIViewGetFrame" = fn(Ref, *mut CgRect) -> i32;
        set_frame: c"HIViewSetFrame" = fn(Ref, *const CgRect) -> i32;
        superview: c"HIViewGetSuperview" = fn(Ref) -> Ref;
        convert_rect: c"HIViewConvertRect" = fn(*mut CgRect, Ref, Ref) -> i32;
        view_root: c"HIViewGetRoot" = fn(Ref) -> Ref;
        find_by_id: c"HIViewFindByID" = fn(Ref, HiViewId, *mut Ref) -> i32;
        view_window: c"HIViewGetWindow" = fn(Ref) -> Ref;
        needs_display: c"HIViewSetNeedsDisplay" = fn(Ref, u8) -> i32;
        get_value: c"HIViewGetValue" = fn(Ref) -> i32;
        set_value: c"HIViewSetValue" = fn(Ref, i32) -> i32;
        get_min: c"HIViewGetMinimum" = fn(Ref) -> i32;
        set_min: c"HIViewSetMinimum" = fn(Ref, i32) -> i32;
        get_max: c"HIViewGetMaximum" = fn(Ref) -> i32;
        set_max: c"HIViewSetMaximum" = fn(Ref, i32) -> i32;
        get_view_size: c"HIViewGetViewSize" = fn(Ref) -> i32;
        set_view_size: c"HIViewSetViewSize" = fn(Ref, i32) -> i32;
        first_subview: c"HIViewGetFirstSubview" = fn(Ref) -> Ref;
        next_view: c"HIViewGetNextView" = fn(Ref) -> Ref;
        is_enabled: c"HIViewIsEnabled" = fn(Ref, *mut u16) -> u8;
        simulate_click: c"HIViewSimulateClick" = fn(Ref, i16, u32, *mut i16) -> i32;
        get_control_data: c"GetControlData" = fn(Ref, i16, u32, i64, *mut c_void, *mut i64) -> i32;
        create_event: c"CreateEvent" = fn(*const c_void, u32, u32, f64, u32, *mut Ref) -> i32;
        set_param: c"SetEventParameter" = fn(Ref, u32, u32, u64, *const c_void) -> i32;
        get_param: c"GetEventParameter" = fn(Ref, u32, u32, *mut u32, u64, *mut u64, *mut c_void) -> i32;
        send_event: c"SendEventToEventTarget" = fn(Ref, Ref) -> i32;
        control_target: c"GetControlEventTarget" = fn(Ref) -> Ref;
        register_subclass: c"HIObjectRegisterSubclass" =
            fn(*const c_void, *const c_void, u32, EventHandler, u64, *const EventTypeSpec, *mut c_void, *mut Ref) -> i32;
        hiobject_create: c"HIObjectCreate" = fn(*const c_void, Ref, *mut Ref) -> i32;
        set_visible: c"HIViewSetVisible" = fn(Ref, u8) -> i32;
        get_bounds: c"HIViewGetBounds" = fn(Ref, *mut CgRect) -> i32;
        event_class: c"GetEventClass" = fn(Ref) -> u32;
        event_kind: c"GetEventKind" = fn(Ref) -> u32;
        set_window_bounds: c"SetWindowBounds" = fn(Ref, u16, *const QdRect) -> i32;
        needs_display_rect: c"HIViewSetNeedsDisplayInRect" = fn(Ref, *const CgRect, u8) -> i32;
    }
}

struct Carbon {
    hi: Hi,
    cf_release: unsafe extern "C" fn(*const c_void),
    content_id: HiViewId,
}

static HI: LazyLock<Option<Carbon>> = LazyLock::new(|| {
    // SAFETY: a C string; the library stays loaded.
    let h = unsafe { libc::dlopen(CARBON.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
    let carbon = (!h.is_null()).then_some(h).and_then(|h| {
        let hi = Hi::load(h)?;
        // SAFETY: CFRelease's prototype; kHIViewWindowContentID is an HIViewID.
        unsafe {
            let cf_release = fn_ptr(libc::dlsym(libc::RTLD_DEFAULT, c"CFRelease".as_ptr()))?;
            let id = libc::dlsym(h, c"kHIViewWindowContentID".as_ptr()).cast::<HiViewId>();
            Some(Carbon {
                hi,
                cf_release,
                content_id: *id.as_ref()?,
            })
        }
    });
    if carbon.is_none() {
        diag!("ocerz: m32: Carbon controls: a HIToolbox function is missing");
    }
    carbon
});

fn carbon() -> Option<&'static Carbon> {
    HI.as_ref()
}

/// The host pointer of the call's argument `n`.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn host_arg(cpu: *mut Cpu, n: i32) -> Ref {
    // SAFETY: per the contract.
    unsafe { m32_host(m32_arg(cpu, n)) }
}

fn wr16(g: u32, v: i16) {
    // SAFETY: a guest address the call passed.
    unsafe { m32_h(g).cast::<i16>().write_unaligned(v) };
}

fn rd<T: Copy>(g: u32) -> T {
    // SAFETY: a guest record the call passed; T is plain data.
    unsafe { m32_h(g).cast::<T>().read_unaligned() }
}

fn cg_rect(q: QdRect) -> CgRect {
    CgRect::new(
        q.left.into(),
        q.top.into(),
        (q.right - q.left).into(),
        (q.bottom - q.top).into(),
    )
}

// ---- menus ----

/// The menu and item of the first item with command `command`.
///
/// # Safety
///
/// `menu` a MenuRef or null.
unsafe fn command_item(c: &Carbon, menu: Ref, command: u32) -> Option<(Ref, u16)> {
    let (mut m, mut item) = (core::ptr::null_mut(), 0);
    // SAFETY: per the contract.
    (unsafe { (c.hi.get_ind_item)(menu, command, 1, &mut m, &mut item) } == NO_ERR).then_some((m, item))
}

m32_handlers! {
    /// EnableMenuCommand(MenuRef, MenuCommand): the first item with the command, in the menu or, NULL, the menu bar.
    fn sp_enable_menu_command(vm, cpu) {
        if let Some(c) = carbon()
            && let Some((menu, item)) = command_item(c, host_arg(cpu, 0), m32_arg(cpu, 1))
        {
            (c.hi.enable_item)(menu, item);
        }
        m32_ok(cpu, 0)
    }

    fn sp_is_menu_command_enabled(vm, cpu) {
        let on = carbon().is_some_and(|c| {
            command_item(c, host_arg(cpu, 0), m32_arg(cpu, 1)).is_some_and(|(m, i)| (c.hi.item_enabled)(m, i) != 0)
        });
        m32_ok(cpu, on.into())
    }

    /// SetItemCmd(MenuRef, MenuItemIndex, CharParameter).
    fn sp_set_item_cmd(vm, cpu) {
        if let Some(c) = carbon() {
            (c.hi.set_cmd_key)(host_arg(cpu, 0), m32_arg(cpu, 1) as u16, 0, (m32_arg(cpu, 2) & 0xff) as u16);
        }
        m32_ok(cpu, 0)
    }

    /// GetItemCmd(MenuRef, MenuItemIndex, CharParameter *).
    fn sp_get_item_cmd(vm, cpu) {
        let mut key = 0;
        if let Some(c) = carbon() {
            (c.hi.get_cmd_key)(host_arg(cpu, 0), m32_arg(cpu, 1) as u16, 0, &mut key);
        }
        if m32_arg(cpu, 2) != 0 {
            wr16(m32_arg(cpu, 2), key as i16);
        }
        m32_ok(cpu, 0)
    }

    /// SetMenuItemHierarchicalID(MenuRef, MenuItemIndex, MenuID): the menu inserted under that ID, or none for 0.
    fn sp_set_menu_item_hierarchical_id(vm, cpu) {
        let Some(c) = carbon() else { return m32_ok(cpu, PARAM_ERR as u32) };
        let id = m32_arg(cpu, 2) as i16;
        let sub = if id != 0 { (c.hi.menu_handle)(id) } else { core::ptr::null_mut() };
        m32_ok(cpu, (c.hi.set_submenu)(host_arg(cpu, 0), m32_arg(cpu, 1) as u16, sub) as u32)
    }

    fn sp_get_menu_item_hierarchical_id(vm, cpu) {
        let mut sub = core::ptr::null_mut();
        let st = carbon()
            .map_or(PARAM_ERR, |c| (c.hi.get_submenu)(host_arg(cpu, 0), m32_arg(cpu, 1) as u16, &mut sub));
        if m32_arg(cpu, 2) != 0 {
            let id = carbon().filter(|_| !sub.is_null()).map_or(0, |c| (c.hi.menu_id)(sub));
            wr16(m32_arg(cpu, 2), id);
        }
        m32_ok(cpu, st as u32)
    }
}

/// A menu bar handle is a guest handle of one of these: the root menu's menus.  A program may build its own (Kega Fusion
/// makes an empty one with NewHandleClear and sets it), which is a Memory Manager handle and is left alone.
struct MenuBar {
    menus: Vec<Ref>,
}

/// The menu bars m32 made and has not disposed of.
static MENU_BARS: LazyLock<Mutex<HashSet<usize>>> = LazyLock::new(Mutex::default);

fn menu_bars() -> std::sync::MutexGuard<'static, HashSet<usize>> {
    MENU_BARS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn menu_bar(g: u32) -> Option<*mut MenuBar> {
    if g == 0 || m32_is_handle(g) == 0 {
        return None;
    }
    // SAFETY: a handle.
    let p = unsafe { m32_host(g) };
    menu_bars().contains(&(p as usize)).then_some(p.cast())
}

/// The submenus of the menu bar's root menu.
///
/// # Safety
///
/// `root` the menu bar's root menu.
unsafe fn submenus(c: &Carbon, root: Ref) -> impl Iterator<Item = Ref> {
    // SAFETY: per the contract.
    let n = unsafe { (c.hi.count_items)(root) };
    (1..=n).filter_map(move |i| {
        let mut sub = core::ptr::null_mut();
        // SAFETY: an item of the root menu.
        (unsafe { (c.hi.get_submenu)(root, i, &mut sub) } == NO_ERR && !sub.is_null()).then_some(sub)
    })
}

m32_handlers! {
    fn sp_get_menu_bar(vm, cpu) {
        let Some(c) = carbon() else { return m32_ok(cpu, 0) };
        let root = (c.hi.root_menu)();
        if root.is_null() {
            return m32_ok(cpu, 0);
        }
        let bar = Box::into_raw(Box::new(MenuBar { menus: submenus(c, root).take(64).collect() }));
        (c.cf_release)(root);
        menu_bars().insert(bar as usize);
        m32_ok(cpu, m32_handle(bar.cast()))
    }

    fn sp_set_menu_bar(vm, cpu) {
        if let (Some(c), Some(bar)) = (carbon(), menu_bar(m32_arg(cpu, 0))) {
            (c.hi.clear_menu_bar)();
            for &menu in &(*bar).menus {
                (c.hi.insert_menu)(menu, 0);
            }
        }
        m32_ok(cpu, 0)
    }

    fn sp_dispose_menu_bar(vm, cpu) {
        if let Some(bar) = menu_bar(m32_arg(cpu, 0))
            && menu_bars().remove(&(bar as usize))
        {
            drop(Box::from_raw(bar));
        }
        m32_ok(cpu, 0)
    }
}

host_api! {
    struct Help {
        create: c"CreateNewMenu" = fn(i16, u32, *mut Ref) -> i32;
        set_title: c"SetMenuTitleWithCFString" = fn(Ref, *const c_void) -> i32;
        copy_title: c"CopyMenuTitleAsCFString" = fn(Ref, *mut *const c_void) -> i32;
        make_str: c"CFStringCreateWithCString" = fn(*const c_void, *const c_char, u32) -> *const c_void;
        compare: c"CFStringCompare" = fn(*const c_void, *const c_void, u64) -> i64;
    }
}

/// The menu bar's menu titled Help, or one made the first time, empty and last in the menu bar.
fn help_menu() -> Ref {
    static HELP: OnceLock<usize> = OnceLock::new();
    if let Some(&h) = HELP.get() {
        return h as Ref;
    }
    let none = core::ptr::null_mut();
    let Some(c) = carbon() else { return none };
    // SAFETY: a C string; RTLD_DEFAULT sees Carbon's and CoreFoundation's symbols.
    let help = unsafe {
        libc::dlopen(CARBON.as_ptr(), libc::RTLD_LAZY | libc::RTLD_GLOBAL);
        Help::load(libc::RTLD_DEFAULT)
    };
    let Some(f) = help else { return none };
    // SAFETY: the documented menu and CoreFoundation calls, each object released once.
    unsafe {
        let title = (f.make_str)(core::ptr::null(), c"Help".as_ptr(), UTF8);
        if title.is_null() {
            return none;
        }
        let root = (c.hi.root_menu)();
        let mut found = none;
        if !root.is_null() {
            for sub in submenus(c, root) {
                let mut t = core::ptr::null();
                if (f.copy_title)(sub, &mut t) == NO_ERR && !t.is_null() {
                    if (f.compare)(t, title, 1 /* case insensitive */) == 0 {
                        found = sub;
                    }
                    (c.cf_release)(t);
                }
                if !found.is_null() {
                    break;
                }
            }
            (c.cf_release)(root);
        }
        let mut made = none;
        // kHMHelpMenuID
        if found.is_null() && (f.create)(-16490, 0, &mut made) == NO_ERR && !made.is_null() {
            (f.set_title)(made, title);
            (c.hi.insert_menu)(made, 0);
            found = made;
        }
        (c.cf_release)(title);
        if !found.is_null() {
            HELP.set(found as usize).ok();
        }
        found
    }
}

m32_handlers! {
    /// HMGetHelpMenu(MenuRef *outHelpMenu, MenuItemIndex *outFirstCustomItemIndex): the Help Manager's menu is gone from
    /// 64-bit HIToolbox, and m32 answered noErr and left both as they were, so GRID 2 handed the garbage MenuRef it got
    /// to CFRetain.  It answers the menu bar's menu titled Help, or one it makes, and the item after the menu's last as
    /// the first the program may add.  Without the menu calls it is paramErr with both cleared.
    fn sp_hm_get_help_menu(vm, cpu) {
        let help = help_menu();
        if m32_arg(cpu, 0) != 0 {
            m32_wr(m32_arg(cpu, 0), m32_handle(help));
        }
        if m32_arg(cpu, 1) != 0 {
            let first = carbon().filter(|_| !help.is_null()).map_or(0, |c| (c.hi.count_items)(help) as i16 + 1);
            wr16(m32_arg(cpu, 1), first);
        }
        m32_ok(cpu, if help.is_null() { PARAM_ERR as u32 } else { 0 })
    }
}

// ---- controls ----

/// # Safety
///
/// `window` a WindowRef or null.
unsafe fn content_view(window: Ref) -> Ref {
    let mut content = core::ptr::null_mut();
    if !window.is_null()
        && let Some(c) = carbon()
    {
        // SAFETY: per the contract.
        unsafe { (c.hi.find_by_id)((c.hi.view_root)(window), c.content_id, &mut content) };
    }
    content
}

/// A control's frame in its window's content coordinates, QuickDraw's local ones.
///
/// # Safety
///
/// `control` a view or null.
unsafe fn frame_in_window(control: Ref) -> Option<CgRect> {
    let c = carbon()?;
    let mut r = CgRect::default();
    // SAFETY: per the contract, and its window's views.
    unsafe {
        if control.is_null() || (c.hi.get_frame)(control, &mut r) != NO_ERR {
            return None;
        }
        let content = content_view((c.hi.view_window)(control));
        let parent = (c.hi.superview)(control);
        if !content.is_null() && !parent.is_null() && parent != content {
            (c.hi.convert_rect)(&mut r, parent, content);
        }
    }
    Some(r)
}

/// The carbon calls and the control of the call's first argument, when both are there.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn control(cpu: *mut Cpu) -> Option<(&'static Carbon, Ref)> {
    // SAFETY: per the contract.
    unsafe {
        (m32_arg(cpu, 0) != 0)
            .then(|| host_arg(cpu, 0))
            .and_then(|h| Some((carbon()?, h)))
    }
}

const PROP_CREATOR: u32 = four(b"ocrz");
const PROP_REFCON: u32 = four(b"rfcn");

m32_handlers! {
    fn sp_embed_control(vm, cpu) {
        let st = match carbon() {
            Some(c) if m32_arg(cpu, 0) != 0 && m32_arg(cpu, 1) != 0 => {
                (c.hi.add_subview)(host_arg(cpu, 1), host_arg(cpu, 0))
            }
            _ => PARAM_ERR,
        };
        m32_ok(cpu, st as u32)
    }

    fn sp_auto_embed_control(vm, cpu) {
        let content = content_view(if carbon().is_some() { host_arg(cpu, 1) } else { core::ptr::null_mut() });
        let st = match carbon() {
            Some(c) if !content.is_null() && m32_arg(cpu, 0) != 0 => (c.hi.add_subview)(content, host_arg(cpu, 0)),
            _ => PARAM_ERR,
        };
        m32_ok(cpu, st as u32)
    }

    fn sp_set_control_reference(vm, cpu) {
        let v = m32_arg(cpu, 1);
        if let Some((c, h)) = control(cpu) {
            (c.hi.set_property)(h, PROP_CREATOR, PROP_REFCON, 4, (&raw const v).cast());
        }
        m32_ok(cpu, 0)
    }

    fn sp_get_control_reference(vm, cpu) {
        let mut v = 0u32;
        if let Some((c, h)) = control(cpu) {
            (c.hi.get_property)(h, PROP_CREATOR, PROP_REFCON, 4, core::ptr::null_mut(), (&raw mut v).cast());
        }
        m32_ok(cpu, v)
    }

    /// GetControlRegion(ControlRef, ControlPartCode, RgnHandle): every part is the control's frame.
    fn sp_get_control_region(vm, cpu) {
        static RECT_RGN: LazyLock<usize> = LazyLock::new(|| {
            // SAFETY: a C string.
            unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"RectRgn".as_ptr()) as usize }
        });
        let rect_rgn = fn_ptr::<unsafe extern "C" fn(Ref, *const QdRect)>(*RECT_RGN as Ref);
        let frame = frame_in_window(host_arg(cpu, 0));
        let (Some(rect_rgn), Some(r)) = (rect_rgn, frame.filter(|_| m32_arg(cpu, 2) != 0)) else {
            return m32_ok(cpu, PARAM_ERR as u32);
        };
        let q = QdRect {
            top: r.origin.y as i16,
            left: r.origin.x as i16,
            bottom: (r.origin.y + r.size.height) as i16,
            right: (r.origin.x + r.size.width) as i16,
        };
        rect_rgn(host_arg(cpu, 2), &q);
        m32_ok(cpu, 0)
    }

    /// SetControlBounds(ControlRef, const Rect *): its frame, in its parent's coordinates as GetControlBounds answers.
    fn sp_set_control_bounds(vm, cpu) {
        if let Some((c, h)) = control(cpu)
            && m32_arg(cpu, 1) != 0
        {
            let r = cg_rect(rd::<QdRect>(m32_arg(cpu, 1)));
            (c.hi.set_frame)(h, &r);
        }
        m32_ok(cpu, 0)
    }

    fn sp_get_value(vm, cpu) {
        let v = control(cpu).map_or(0, |(c, h)| (c.hi.get_value)(h));
        m32_ok(cpu, v as u32)
    }

    fn sp_set_value(vm, cpu) {
        if let Some((c, h)) = control(cpu) {
            (c.hi.set_value)(h, m32_arg(cpu, 1) as i32);
        }
        m32_ok(cpu, 0)
    }

    fn sp_get_minimum(vm, cpu) {
        let v = control(cpu).map_or(0, |(c, h)| (c.hi.get_min)(h));
        m32_ok(cpu, v as u32)
    }

    fn sp_set_minimum(vm, cpu) {
        if let Some((c, h)) = control(cpu) {
            (c.hi.set_min)(h, m32_arg(cpu, 1) as i32);
        }
        m32_ok(cpu, 0)
    }

    fn sp_get_maximum(vm, cpu) {
        let v = control(cpu).map_or(0, |(c, h)| (c.hi.get_max)(h));
        m32_ok(cpu, v as u32)
    }

    fn sp_set_maximum(vm, cpu) {
        if let Some((c, h)) = control(cpu) {
            (c.hi.set_max)(h, m32_arg(cpu, 1) as i32);
        }
        m32_ok(cpu, 0)
    }

    fn sp_get_view_size(vm, cpu) {
        let v = control(cpu).map_or(0, |(c, h)| (c.hi.get_view_size)(h));
        m32_ok(cpu, v as u32)
    }

    fn sp_set_view_size(vm, cpu) {
        if let Some((c, h)) = control(cpu) {
            (c.hi.set_view_size)(h, m32_arg(cpu, 1) as i32);
        }
        m32_ok(cpu, 0)
    }

    /// The 16-bit forms: the value clamped to a short.
    fn sp_get_minimum16(vm, cpu) {
        let v = control(cpu).map_or(0, |(c, h)| clamp16((c.hi.get_min)(h)));
        m32_ok(cpu, v)
    }

    fn sp_get_maximum16(vm, cpu) {
        let v = control(cpu).map_or(0, |(c, h)| clamp16((c.hi.get_max)(h)));
        m32_ok(cpu, v)
    }

    fn sp_set_minimum16(vm, cpu) {
        if let Some((c, h)) = control(cpu) {
            (c.hi.set_min)(h, (m32_arg(cpu, 1) as i16).into());
        }
        m32_ok(cpu, 0)
    }

    fn sp_set_maximum16(vm, cpu) {
        if let Some((c, h)) = control(cpu) {
            (c.hi.set_max)(h, (m32_arg(cpu, 1) as i16).into());
        }
        m32_ok(cpu, 0)
    }

    /// CountSubControls(ControlRef, UInt16 *).
    fn sp_count_sub_controls(vm, cpu) {
        let mut n = 0u16;
        if let Some((c, h)) = control(cpu) {
            let mut v = (c.hi.first_subview)(h);
            while !v.is_null() {
                n = n.wrapping_add(1);
                v = (c.hi.next_view)(v);
            }
        }
        if m32_arg(cpu, 1) != 0 {
            wr16(m32_arg(cpu, 1), n as i16);
        }
        m32_ok(cpu, 0)
    }

    /// GetControlDataSize(ControlRef, ControlPartCode, ResType, Size *).
    fn sp_get_control_data_size(vm, cpu) {
        let mut n = 0i64;
        let st = control(cpu).map_or(PARAM_ERR, |(c, h)| {
            (c.hi.get_control_data)(h, m32_arg(cpu, 1) as i16, m32_arg(cpu, 2), 0, core::ptr::null_mut(), &mut n)
        });
        if m32_arg(cpu, 3) != 0 {
            m32_wr(m32_arg(cpu, 3), n as u32);
        }
        m32_ok(cpu, st as u32)
    }

    /// GetControlPropertySize(ControlRef, OSType creator, OSType tag, ByteCount *): the size GetControlProperty answers.
    fn sp_get_control_property_size(vm, cpu) {
        let mut n = 0u64;
        let st = control(cpu).map_or(PARAM_ERR, |(c, h)| {
            let mut buf = vec![0u8; 65536];
            (c.hi.get_property)(h, m32_arg(cpu, 1), m32_arg(cpu, 2), 65536, &mut n, buf.as_mut_ptr().cast())
        });
        if st == NO_ERR && m32_arg(cpu, 3) != 0 {
            m32_wr(m32_arg(cpu, 3), n as u32);
        }
        m32_ok(cpu, st as u32)
    }

    fn sp_draw1_control(vm, cpu) {
        if let Some((c, h)) = control(cpu) {
            (c.hi.needs_display)(h, 1);
        }
        m32_ok(cpu, 0)
    }

    fn sp_draw_controls(vm, cpu) {
        if let Some(c) = carbon() {
            let content = content_view(host_arg(cpu, 0));
            if !content.is_null() {
                (c.hi.needs_display)(content, 1);
            }
        }
        m32_ok(cpu, 0)
    }

    fn sp_is_control_enabled(vm, cpu) {
        let on = control(cpu).is_some_and(|(c, h)| (c.hi.is_enabled)(h, core::ptr::null_mut()) != 0);
        m32_ok(cpu, on.into())
    }
}

fn clamp16(v: i32) -> u32 {
    v.clamp(i16::MIN.into(), i16::MAX.into()) as u32
}

/// The part of `control` at a point in its window's coordinates: the control is asked with a hit-test event.
///
/// # Safety
///
/// `control` a view or null.
unsafe fn part_at(control: Ref, at: QdPoint) -> i16 {
    // SAFETY: per the contract; the event is released.
    unsafe {
        let (Some(c), Some(frame)) = (carbon(), frame_in_window(control)) else {
            return 0;
        };
        let local = CgPoint {
            x: f64::from(at.h) - frame.origin.x,
            y: f64::from(at.v) - frame.origin.y,
        };
        let mut e = core::ptr::null_mut();
        if (c.hi.create_event)(core::ptr::null(), four(b"cntl"), 3 /* hit test */, 0.0, 0, &mut e) != NO_ERR {
            return 0;
        }
        let mut part = 0i16;
        let (direct, mouse) = (four(b"----"), four(b"mloc"));
        (c.hi.set_param)(e, direct, four(b"ctrl"), 8, (&raw const control).cast());
        (c.hi.set_param)(e, mouse, four(b"hipt"), 16, (&raw const local).cast());
        if (c.hi.send_event)(e, (c.hi.control_target)(control)) == NO_ERR {
            let (cprt, none) = (four(b"cprt"), core::ptr::null_mut::<u64>());
            (c.hi.get_param)(e, cprt, cprt, none.cast(), 2, none, (&raw mut part).cast());
        }
        (c.cf_release)(e);
        part
    }
}

fn point_arg(w: u32) -> QdPoint {
    QdPoint {
        v: w as i16,
        h: (w >> 16) as i16,
    }
}

/// The deepest visible subview of `view` whose frame holds `at` (window coordinates).
///
/// # Safety
///
/// `view` a view.
unsafe fn subview_at(c: &Carbon, view: Ref, at: QdPoint) -> Ref {
    // SAFETY: the view's subviews.
    unsafe {
        let mut v = (c.hi.first_subview)(view);
        while !v.is_null() {
            let inside = frame_in_window(v).is_some_and(|r| {
                let (x, y) = (f64::from(at.h), f64::from(at.v));
                x >= r.origin.x && x < r.origin.x + r.size.width && y >= r.origin.y && y < r.origin.y + r.size.height
            });
            if inside {
                let deeper = subview_at(c, v, at);
                return if deeper.is_null() { v } else { deeper };
            }
            v = (c.hi.next_view)(v);
        }
    }
    core::ptr::null_mut()
}

/// HandleControlClick and TrackControl: the part under the point clicked, the part released in answered; the action
/// procedure is not called during the click.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn click(cpu: *mut Cpu, modifiers: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let Some((c, h)) = control(cpu) else {
            return m32_ok(cpu, 0);
        };
        let part = part_at(h, point_arg(m32_arg(cpu, 1)));
        let mut out = 0i16;
        if part != 0 {
            (c.hi.simulate_click)(h, part, modifiers, &mut out);
        }
        m32_ok(cpu, i32::from(out) as u32)
    }
}

m32_handlers! {
    /// TestControl(ControlRef, Point) -> ControlPartCode.
    fn sp_test_control(vm, cpu) {
        let part = if carbon().is_some() { part_at(host_arg(cpu, 0), point_arg(m32_arg(cpu, 1))) } else { 0 };
        m32_ok(cpu, i32::from(part) as u32)
    }

    /// FindControl(Point, WindowRef, ControlRef *) -> ControlPartCode.
    fn sp_find_control(vm, cpu) {
        let at = point_arg(m32_arg(cpu, 0));
        let mut hit = core::ptr::null_mut();
        if let Some(c) = carbon() {
            let content = content_view(host_arg(cpu, 1));
            if !content.is_null() {
                hit = subview_at(c, content, at);
            }
        }
        let part = if hit.is_null() { 0 } else { part_at(hit, at) };
        if m32_arg(cpu, 2) != 0 {
            m32_wr(m32_arg(cpu, 2), if part != 0 { m32_handle(hit) } else { 0 });
        }
        m32_ok(cpu, i32::from(part) as u32)
    }

    fn sp_handle_control_click(vm, cpu) {
        click(cpu, m32_arg(cpu, 2) & 0xffff)
    }

    fn sp_track_control(vm, cpu) {
        click(cpu, 0)
    }
}

// ---- user panes ----

/// The ControlData tags of a user pane's procedures: draw, hit test, tracking, idle, key down, activate, focus,
/// background.
const PANE_TAGS: [u32; 8] = [
    four(b"draw"),
    four(b"hitt"),
    four(b"trak"),
    four(b"idle"),
    four(b"keyd"),
    four(b"acti"),
    four(b"foci"),
    four(b"back"),
];
const DRAW: usize = 0;
const HIT_TEST: usize = 1;
const TRACKING: usize = 2;
const ACTIVATE: usize = 5;
const FOCUS: usize = 6;

struct UserPane {
    view: Ref,
    /// The guest's procedures, by [`PANE_TAGS`].
    proc_: [u32; 8],
}

/// The host function of a guest procedure of notation `sig`, or `None` for no procedure.
///
/// # Safety
///
/// `F` the function pointer type of `sig`.
unsafe fn callback<F: Copy>(proc_: u32, sig: &CStr) -> Option<F> {
    // SAFETY: per the contract.
    (proc_ != 0)
        .then(|| unsafe { fn_ptr::<F>(m32_callback(proc_, sig.as_ptr(), sig.as_ptr())) })
        .flatten()
}

/// # Safety
///
/// An event's parameter `name` of type `kind` that fits `T`.
unsafe fn param<T: Default>(c: &Carbon, e: Ref, name: u32, kind: u32) -> Option<T> {
    let mut v = T::default();
    let none = core::ptr::null_mut::<u64>();
    // SAFETY: a buffer of the size given.
    let st = unsafe {
        (c.hi.get_param)(
            e,
            name,
            kind,
            none.cast(),
            size_of::<T>() as u64,
            none,
            (&raw mut v).cast(),
        )
    };
    (st == NO_ERR).then_some(v)
}

/// Where a point in the view's coordinates is in its window's.
///
/// # Safety
///
/// `view` a view.
unsafe fn to_window(view: Ref, local: CgPoint) -> QdPoint {
    // SAFETY: per the contract.
    let frame = unsafe { frame_in_window(view) }.unwrap_or_default();
    QdPoint {
        v: (local.y + frame.origin.y) as i16,
        h: (local.x + frame.origin.x) as i16,
    }
}

unsafe extern "C" fn pane_event(_next: *mut c_void, e: Ref, data: *mut c_void) -> i32 {
    let Some(c) = carbon() else { return EVENT_NOT_HANDLED };
    // SAFETY: the event HIToolbox hands its handler, with the pane this handler made as its data.
    unsafe {
        let (class, kind) = ((c.hi.event_class)(e), (c.hi.event_kind)(e));
        if class == four(b"hiob") && kind == 1 {
            let mut pane = Box::new(UserPane {
                view: core::ptr::null_mut(),
                proc_: [0; 8],
            });
            let none = core::ptr::null_mut::<u64>();
            let view = (&raw mut pane.view).cast();
            (c.hi.get_param)(e, four(b"hioi"), four(b"hiob"), none.cast(), 8, none, view);
            let pane = Box::into_raw(pane);
            (c.hi.set_param)(e, four(b"hioi"), four(b"void"), 8, (&raw const pane).cast());
            return NO_ERR;
        }
        let Some(p) = data.cast::<UserPane>().as_mut() else {
            return EVENT_NOT_HANDLED;
        };
        if class == four(b"hiob") && kind == 3 {
            drop(Box::from_raw(data.cast::<UserPane>()));
            return NO_ERR;
        }
        if class != four(b"cntl") {
            return EVENT_NOT_HANDLED;
        }
        let part_name = four(b"cprt");
        match kind {
            0x67 | 0x68 => {
                let tag = param::<u32>(c, e, four(b"cdtg"), four(b"enum")).unwrap_or(0);
                let buf = param::<usize>(c, e, four(b"cdbf"), four(b"ptr ")).unwrap_or(0) as *mut u32;
                match PANE_TAGS.iter().position(|&t| t == tag) {
                    Some(i) if !buf.is_null() => {
                        // a guest procedure, 4 bytes in guest memory
                        if kind == 0x67 {
                            p.proc_[i] = buf.read_unaligned();
                        } else {
                            buf.write_unaligned(p.proc_[i]);
                        }
                        NO_ERR
                    }
                    _ => EVENT_NOT_HANDLED,
                }
            }
            4 => {
                let ctx = param::<usize>(c, e, four(b"cntx"), four(b"cntx")).unwrap_or(0) as *mut c_void;
                let window = (c.hi.view_window)(p.view);
                let proc_ = p.proc_[DRAW];
                let Some(frame) = frame_in_window(p.view).filter(|_| proc_ != 0 && !window.is_null()) else {
                    return NO_ERR;
                };
                // the procedure draws into the window's QuickDraw port, which the pane then shows
                let draw = callback::<unsafe extern "C" fn(Ref, i16)>(proc_, c"v(ph)");
                let port = crate::m32_qd::m32_qd_window_port(window);
                let was = crate::m32_qd::m32_qd_current_port();
                crate::m32_qd::m32_qd_set_current_port(port);
                crate::m32_qd::m32_qd_quiet(1);
                if let Some(draw) = draw {
                    draw(p.view, 0);
                }
                crate::m32_qd::m32_qd_quiet(0);
                crate::m32_qd::m32_qd_set_current_port(was);
                if !ctx.is_null() {
                    let (o, s) = (frame.origin, frame.size);
                    crate::m32_qd::m32_qd_show_window_rect(window, ctx, o.x, o.y, s.width, s.height);
                }
                NO_ERR
            }
            3 | 0x33 => {
                let Some(at) = param::<CgPoint>(c, e, four(b"mloc"), four(b"hipt")) else {
                    return EVENT_NOT_HANDLED;
                };
                let at_window = to_window(p.view, at);
                let hit = kind == 3;
                let proc_ = p.proc_[if hit { HIT_TEST } else { TRACKING }];
                let part: i16 = if hit && proc_ == 0 {
                    let mut b = CgRect::default();
                    (c.hi.get_bounds)(p.view, &mut b);
                    let inside = at.x >= b.origin.x
                        && at.x < b.origin.x + b.size.width
                        && at.y >= b.origin.y
                        && at.y < b.origin.y + b.size.height;
                    inside.into()
                } else if proc_ == 0 {
                    return EVENT_NOT_HANDLED;
                } else if hit {
                    let f = callback::<unsafe extern "C" fn(Ref, QdPoint) -> i16>(proc_, c"h(p{hh})");
                    f.map_or(0, |f| f(p.view, at_window))
                } else {
                    type Track = unsafe extern "C" fn(Ref, QdPoint, *mut c_void) -> i16;
                    let f = callback::<Track>(proc_, c"h(p{hh}p)");
                    f.map_or(0, |f| f(p.view, at_window, core::ptr::null_mut()))
                };
                (c.hi.set_param)(e, part_name, part_name, 2, (&raw const part).cast());
                NO_ERR
            }
            9 | 10 => match callback::<unsafe extern "C" fn(Ref, u8)>(p.proc_[ACTIVATE], c"v(pB)") {
                Some(f) => {
                    f(p.view, (kind == 9).into());
                    NO_ERR
                }
                None => EVENT_NOT_HANDLED,
            },
            7 => {
                let part = param::<i16>(c, e, part_name, part_name).unwrap_or(0);
                let Some(f) = callback::<unsafe extern "C" fn(Ref, i16) -> i16>(p.proc_[FOCUS], c"h(ph)") else {
                    return EVENT_NOT_HANDLED;
                };
                let part = f(p.view, part);
                (c.hi.set_param)(e, part_name, part_name, 2, (&raw const part).cast());
                NO_ERR
            }
            _ => EVENT_NOT_HANDLED,
        }
    }
}

/// The HIObject class of m32's user panes, registered once: its CFString, or null.
fn pane_class() -> *const c_void {
    static CLASS: OnceLock<usize> = OnceLock::new();
    if let Some(&id) = CLASS.get() {
        return id as *const c_void;
    }
    let null = core::ptr::null();
    let Some(c) = carbon() else { return null };
    let events = [
        (b"hiob", 1),
        (b"hiob", 3),
        (b"cntl", 4),
        (b"cntl", 3),
        (b"cntl", 0x33),
        (b"cntl", 0x67),
        (b"cntl", 0x68),
        (b"cntl", 9),
        (b"cntl", 10),
        (b"cntl", 7),
    ]
    .map(|(class, kind)| EventTypeSpec {
        class: four(class),
        kind,
    });
    // CFSTR needs CoreFoundation linked, which ocerz is not
    // SAFETY: CFStringCreateWithCString, then HIObjectRegisterSubclass with its names and event list.
    unsafe {
        type Make = unsafe extern "C" fn(*const c_void, *const c_char, u32) -> *const c_void;
        let make = fn_ptr::<Make>(libc::dlsym(libc::RTLD_DEFAULT, c"CFStringCreateWithCString".as_ptr()));
        let Some(make) = make else { return null };
        let want = make(null, c"org.ocerz.m32.UserPane".as_ptr(), UTF8);
        let base = make(null, c"com.apple.hiview".as_ptr(), UTF8);
        let mut out = core::ptr::null_mut();
        let n = events.len() as u64;
        let none = core::ptr::null_mut();
        if want.is_null()
            || base.is_null()
            || (c.hi.register_subclass)(want, base, 0, pane_event, n, events.as_ptr(), none, &mut out) != NO_ERR
        {
            return null;
        }
        CLASS.set(want as usize).ok();
        want
    }
}

m32_handlers! {
    /// CreateUserPaneControl(WindowRef, const Rect *, UInt32 features, ControlRef *).
    fn sp_create_user_pane_control(vm, cpu) {
        let class = pane_class();
        let content = content_view(host_arg(cpu, 0));
        let mut view = core::ptr::null_mut();
        let made = carbon().filter(|c| {
            !class.is_null() && !content.is_null()
                && (c.hi.hiobject_create)(class, core::ptr::null_mut(), &mut view) == NO_ERR
                && !view.is_null()
        });
        let Some(c) = made else { return m32_ok(cpu, PARAM_ERR as u32) };
        let q = if m32_arg(cpu, 1) != 0 { rd::<QdRect>(m32_arg(cpu, 1)) } else { QdRect::default() };
        let r = cg_rect(q);
        (c.hi.add_subview)(content, view);
        (c.hi.set_frame)(view, &r);
        (c.hi.set_visible)(view, 1);
        if m32_arg(cpu, 3) != 0 {
            m32_wr(m32_arg(cpu, 3), m32_handle(view));
        }
        m32_ok(cpu, 0)
    }
}

// ---- windows ----

m32_handlers! {
    /// HIWindowSetBounds(WindowRef, WindowRegionCode, HICoordinateSpace, const HIRect *): an i386 HIRect is four floats.
    /// A Carbon program's scale factor is 1, so a screen pixel is a 72 dpi point; a rectangle in a window's or a view's
    /// own coordinates is refused, as no program sets its window that way.
    fn sp_hi_window_set_bounds(vm, cpu) {
        let space = m32_arg(cpu, 2);
        let ok = m32_arg(cpu, 0) != 0 && m32_arg(cpu, 3) != 0 && (space == 1 || space == 2);
        let Some(c) = carbon().filter(|_| ok) else { return m32_ok(cpu, PARAM_ERR as u32) };
        let [x, y, w, h] = rd::<[f32; 4]>(m32_arg(cpu, 3));
        let r = QdRect { top: y as i16, left: x as i16, bottom: (y + h) as i16, right: (x + w) as i16 };
        m32_ok(cpu, (c.hi.set_window_bounds)(host_arg(cpu, 0), m32_arg(cpu, 1) as u16, &r) as u32)
    }

    /// InvalWindowRect(WindowRef, const Rect *): the rectangle, in the window's port coordinates, needs drawing.
    fn sp_inval_window_rect(vm, cpu) {
        if let Some(c) = carbon() {
            let content = content_view(host_arg(cpu, 0));
            if !content.is_null() && m32_arg(cpu, 1) != 0 {
                let r = cg_rect(rd::<QdRect>(m32_arg(cpu, 1)));
                (c.hi.needs_display_rect)(content, &r, 1);
            }
        }
        m32_ok(cpu, 0)
    }

    // ---- the rest ----

    fn sp_nothing(vm, cpu) {
        m32_ok(cpu, 0)
    }

    /// StillDown: whether the mouse button is down, from the session's state.
    fn sp_still_down(vm, cpu) {
        type State = unsafe extern "C" fn(i32, u32) -> u8;
        static STATE: LazyLock<usize> = LazyLock::new(|| {
            // SAFETY: a C string.
            unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"CGEventSourceButtonState".as_ptr()) as usize }
        });
        // kCGEventSourceStateCombinedSessionState, kCGMouseButtonLeft
        let down = fn_ptr::<State>(*STATE as Ref).is_some_and(|f| f(0, 0) != 0);
        m32_ok(cpu, down.into())
    }

    /// GetThemeScrollBarArrowStyle and GetThemeScrollBarThumbStyle: Aqua's own, arrows together at the lower right (1)
    /// and a proportional thumb (1), as the Macs these programs were written for had them.
    fn sp_theme_style_one(vm, cpu) {
        if m32_arg(cpu, 0) != 0 {
            wr16(m32_arg(cpu, 0), 1);
        }
        m32_ok(cpu, 0)
    }
}

pub static M32_CONTROLS_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_EnableMenuCommand" => sp_enable_menu_command,
    c"_IsMenuCommandEnabled" => sp_is_menu_command_enabled,
    c"_SetItemCmd" => sp_set_item_cmd,
    c"_GetItemCmd" => sp_get_item_cmd,
    c"_SetMenuItemHierarchicalID" => sp_set_menu_item_hierarchical_id,
    c"_GetMenuItemHierarchicalID" => sp_get_menu_item_hierarchical_id,
    c"_GetMenuBar" => sp_get_menu_bar,
    c"_SetMenuBar" => sp_set_menu_bar,
    c"_DisposeMenuBar" => sp_dispose_menu_bar,
    c"_HMGetHelpMenu" => sp_hm_get_help_menu,
    c"_EmbedControl" => sp_embed_control,
    c"_AutoEmbedControl" => sp_auto_embed_control,
    c"_SetControlReference" => sp_set_control_reference,
    c"_GetControlReference" => sp_get_control_reference,
    c"_GetControlRegion" => sp_get_control_region,
    c"_SetControlBounds" => sp_set_control_bounds,
    c"_GetControl32BitValue" => sp_get_value,
    c"_SetControl32BitValue" => sp_set_value,
    c"_GetControl32BitMinimum" => sp_get_minimum,
    c"_SetControl32BitMinimum" => sp_set_minimum,
    c"_GetControl32BitMaximum" => sp_get_maximum,
    c"_SetControl32BitMaximum" => sp_set_maximum,
    c"_GetControlMinimum" => sp_get_minimum16,
    c"_SetControlMinimum" => sp_set_minimum16,
    c"_GetControlMaximum" => sp_get_maximum16,
    c"_SetControlMaximum" => sp_set_maximum16,
    c"_GetControlViewSize" => sp_get_view_size,
    c"_SetControlViewSize" => sp_set_view_size,
    c"_CountSubControls" => sp_count_sub_controls,
    c"_GetControlDataSize" => sp_get_control_data_size,
    c"_GetControlPropertySize" => sp_get_control_property_size,
    c"_HIWindowSetBounds" => sp_hi_window_set_bounds,
    c"_InvalWindowRect" => sp_inval_window_rect,
    c"_InvalWindowRgn" => sp_draw_controls,
    c"_ValidWindowRect" => sp_nothing,
    c"_ValidWindowRgn" => sp_nothing,
    c"_Draw1Control" => sp_draw1_control,
    c"_DrawControls" => sp_draw_controls,
    c"_UpdateControls" => sp_draw_controls,
    c"_IsControlEnabled" => sp_is_control_enabled,
    c"_TestControl" => sp_test_control,
    c"_FindControl" => sp_find_control,
    c"_HandleControlClick" => sp_handle_control_click,
    c"_TrackControl" => sp_track_control,
    c"_CreateUserPaneControl" => sp_create_user_pane_control,
    c"_SetEventMask" => sp_nothing,
    c"_TXNInitTextension" => sp_nothing,
    c"_SetWindowGroupParent" => sp_nothing,
    c"_StillDown" => sp_still_down,
    c"_GetThemeScrollBarArrowStyle" => sp_theme_style_one,
    c"_GetThemeScrollBarThumbStyle" => sp_theme_style_one,
};
