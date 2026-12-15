//! Carbon for i386 programs, on the HIToolbox Apple silicon still has (include/ocerz/m32.h).
//!
//! Much of Carbon's window, menu, control and event API is declared for 32-bit code alone yet still exported, and
//! working, in arm64 HIToolbox; tools/sdkgen gives those functions an arm64 declaration made from the i386 one, so
//! they cross like any other.  What differs is wrapped here, at the host function an export calls (m32_carbon_wrap,
//! beside the HUD's wrap in src/m32_bridge.c):
//!
//! - CreateNewWindow: 64-bit HIToolbox makes only compositing windows.  Without kWindowCompositingAttribute it
//!   answers errUnsupportedWindowAttributesForClass (-5601) for every class and attribute set, where 32-bit Carbon
//!   made a classic window that the program drew into with QuickDraw.  A window an i386 program creates gets the
//!   attribute, and its QuickDraw port is m32's (src/m32_qd.c).
//! - DisposeWindow: the window's QuickDraw port goes first, so no drawing call reaches the window after it.
//!
//! A universal procedure pointer was a function pointer on Intel: New...UPP handed its function back and Dispose...UPP
//! did nothing.  64-bit Carbon exports neither, and m32 answered NewEventHandlerUPP with 0, so every handler Kega
//! Fusion installed was NULL.  m32_carbon_special answers every New...UPP with its argument and every Dispose...UPP
//! with nothing; the call the UPP is handed to converts the guest function like any other (OCERZ_NO_M32_UPP=1 leaves
//! them unresolved).
//!
//! A Carbon event's parameters are typed, and a type's data is laid out for the process's architecture.
//! GetEventParameter and SetEventParameter convert the types whose i386 and arm64 layouts differ:
//!   pointers  WindowRef, ControlRef, MenuRef, RgnHandle, CGContextRef, the CF types and the rest are 4-byte guest
//!             handles of the host's 8-byte pointers (handed through, a ControlRef's low half had come back)
//!   CGFloat   HIPoint, HISize, HIRect and CGFloat are floats on i386
//!   HICommand its MenuRef (or ControlRef or WindowRef) is 4 bytes at offset 8, its item index at 12
//!   CFIndex   4 bytes
//! Every other type is laid out alike and passes through.  64-bit Carbon has no QuickDraw ports, so a GrafPtr the host
//! cannot answer (kEventParamGrafPort of a control's draw event) is the QuickDraw port of the control's window, or the
//! current port.  With typeWildCard the host's actual type decides.  OCERZ_NO_M32_EVENT_PARAMS=1 crosses them raw.
//!
//! An EventRecord is 16 bytes on i386 (what, message, when, where, modifiers at 0, 2, 6, 10, 14, packed to 2) and 20
//! on arm64, whose message is a long: WaitNextEvent, GetNextEvent (WaitNextEvent that does not sleep, on arm64),
//! EventAvail, ConvertEventRefToEventRecord and AEProcessAppleEvent copy it across.
//!
//! The Text Encoding Converter's ConvertFromUnicodeToText and ConvertFromTextToUnicode take ByteCounts, ItemCounts and
//! ByteOffset arrays, longs on arm64, and ConvertFromUnicodeToPString and ConvertFromPStringToUnicode a ByteCount
//! each: they are widened in and narrowed out.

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
use crate::m32::M32Special;
use crate::vm::Vm;

/// C `M32_kWindowCompositingAttribute` (src/m32_carbon.c:50).
const M32_kWindowCompositingAttribute: u64 = 1u64 << 19u64;

/// C `static int32_t (*)(uint32_t, uint32_t, const void *, void **) g_create_new_window` (src/m32_carbon.c:52).
static G_CREATE_NEW_WINDOW: crate::util::RacyCell<
    Option<unsafe extern "C" fn(u32, u32, *const c_void, *mut *mut c_void) -> i32>,
> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(u32, u32, *const c_void, *mut *mut c_void) -> i32>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `create_new_window` (src/m32_carbon.c:54).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn create_new_window(window_class: u32, attributes: u32, bounds: *const c_void, out: *mut *mut c_void) -> i32 {
    todo!("port create_new_window")
}

/// C `static void (*)(void *) g_dispose_window` (src/m32_carbon.c:59).
static G_DISPOSE_WINDOW: crate::util::RacyCell<Option<unsafe extern "C" fn(*mut c_void)>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void)>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `dispose_window` (src/m32_carbon.c:61).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dispose_window(window: *mut c_void) {
    todo!("port dispose_window")
}

/// Port of C `upp_new` (src/m32_carbon.c:67).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn upp_new(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port upp_new")
}

/// Port of C `upp_dispose` (src/m32_carbon.c:74).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn upp_dispose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port upp_dispose")
}

// TODO(port): C function-like macro `FOUR` at src/m32_carbon.c:83

/// C `RAW` (src/m32_carbon.c).
const RAW: i64 = 0;

/// C `PTR` (src/m32_carbon.c).
const PTR: i64 = 1;

/// C `CGF` (src/m32_carbon.c).
const CGF: i64 = 2;

/// C `HCMD` (src/m32_carbon.c).
const HCMD: i64 = 3;

/// C `CFIDX` (src/m32_carbon.c).
const CFIDX: i64 = 4;

/// Port of C `param_kind` (src/m32_carbon.c:86).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn param_kind(type_: u32, n: *mut i32) -> i32 {
    todo!("port param_kind")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_carbon.c:117:8)` (m32_carbon.c:117).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct EvT {
    pub get: Option<unsafe extern "C" fn(*mut c_void, u32, u32, *mut u32, u64, *mut u64, *mut c_void) -> i32>,
    pub set: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64, *const c_void) -> i32>,
    pub view_window: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
}

const _: () = {
    assert!(core::mem::offset_of!(EvT, get) == 0);
    assert!(core::mem::offset_of!(EvT, set) == 8);
    assert!(core::mem::offset_of!(EvT, view_window) == 16);
    assert!(core::mem::size_of::<EvT>() == 24);
    assert!(core::mem::align_of::<EvT>() == 8);
};

impl Default for EvT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_carbon.c:117:8) ev` (src/m32_carbon.c:121).
static EV: crate::util::RacyCell<EvT> =
    // SAFETY: all-zero bytes are a valid `EvT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ev_ready` (src/m32_carbon.c:123).
fn ev_ready() -> i32 {
    todo!("port ev_ready")
}

/// C `WILDCARD` (src/m32_carbon.c).
const WILDCARD: i64 = 707406378;

/// C `GRAFPTR` (src/m32_carbon.c).
const GRAFPTR: i64 = 1735550576;

/// C `DIRECT` (src/m32_carbon.c).
const DIRECT: i64 = 757935405;

/// C `CONTROL` (src/m32_carbon.c).
const CONTROL: i64 = 1668575852;

/// C `DATA_SIZE_MISMATCH` (src/m32_carbon.c).
const DATA_SIZE_MISMATCH: i64 = -9878;

/// Port of C `sp_GetEventParameter` (src/m32_carbon.c:141).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_event_parameter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetEventParameter")
}

/// Port of C `sp_SetEventParameter` (src/m32_carbon.c:215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_event_parameter(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SetEventParameter")
}

/// C `HostEventRecord` (m32_carbon.c:261).
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct HostEventRecord {
    pub what: u16,
    pub message: u64,
    pub when: u32,
    pub v: i16,
    pub h: i16,
    pub modifiers: u16,
}

const _: () = {
    assert!(core::mem::offset_of!(HostEventRecord, what) == 0);
    assert!(core::mem::offset_of!(HostEventRecord, message) == 2);
    assert!(core::mem::offset_of!(HostEventRecord, when) == 10);
    assert!(core::mem::offset_of!(HostEventRecord, v) == 14);
    assert!(core::mem::offset_of!(HostEventRecord, h) == 16);
    assert!(core::mem::offset_of!(HostEventRecord, modifiers) == 18);
    assert!(core::mem::size_of::<HostEventRecord>() == 20);
    assert!(core::mem::align_of::<HostEventRecord>() == 1);
};

impl Default for HostEventRecord {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `record_in` (src/m32_carbon.c:269).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn record_in(g: u32, r: *mut HostEventRecord) {
    todo!("port record_in")
}

/// Port of C `record_out` (src/m32_carbon.c:283).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn record_out(r: *const HostEventRecord, g: u32) {
    todo!("port record_out")
}

/// Port of C `carbon_fn` (src/m32_carbon.c:296).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn carbon_fn(name: *const c_char) -> *mut c_void {
    todo!("port carbon_fn")
}

/// Port of C `ret_value` (src/m32_carbon.c:304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ret_value(cpu: *mut Cpu, v: u32) -> i32 {
    todo!("port ret_value")
}

/// Port of C `sp_WaitNextEvent` (src/m32_carbon.c:311).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_wait_next_event(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_WaitNextEvent")
}

/// Port of C `sp_GetNextEvent` (src/m32_carbon.c:326).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_next_event(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetNextEvent")
}

/// Port of C `sp_EventAvail` (src/m32_carbon.c:341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_event_avail(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_EventAvail")
}

/// Port of C `sp_ConvertEventRefToEventRecord` (src/m32_carbon.c:356).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_convert_event_ref_to_event_record(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ConvertEventRefToEventRecord")
}

/// Port of C `sp_AEProcessAppleEvent` (src/m32_carbon.c:371).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_aeprocess_apple_event(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AEProcessAppleEvent")
}

/// C `HostProcessInfoRec` (m32_carbon.c:390).
#[repr(C, packed(2))]
#[derive(Clone, Copy, Debug)]
pub struct HostProcessInfoRec {
    pub length: u32,
    pub name: *mut u8,
    pub psn: [u32; 2],
    pub type_: u32,
    pub signature: u32,
    pub mode: u32,
    pub location: *mut c_void,
    pub size: u32,
    pub free_mem: u32,
    pub launcher: [u32; 2],
    pub launch_date: u32,
    pub active_time: u32,
    pub app_ref: *mut c_void,
    pub temp_total: u32,
    pub purgeable_total: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(HostProcessInfoRec, length) == 0);
    assert!(core::mem::offset_of!(HostProcessInfoRec, name) == 4);
    assert!(core::mem::offset_of!(HostProcessInfoRec, psn) == 12);
    assert!(core::mem::offset_of!(HostProcessInfoRec, type_) == 20);
    assert!(core::mem::offset_of!(HostProcessInfoRec, signature) == 24);
    assert!(core::mem::offset_of!(HostProcessInfoRec, mode) == 28);
    assert!(core::mem::offset_of!(HostProcessInfoRec, location) == 32);
    assert!(core::mem::offset_of!(HostProcessInfoRec, size) == 40);
    assert!(core::mem::offset_of!(HostProcessInfoRec, free_mem) == 44);
    assert!(core::mem::offset_of!(HostProcessInfoRec, launcher) == 48);
    assert!(core::mem::offset_of!(HostProcessInfoRec, launch_date) == 56);
    assert!(core::mem::offset_of!(HostProcessInfoRec, active_time) == 60);
    assert!(core::mem::offset_of!(HostProcessInfoRec, app_ref) == 64);
    assert!(core::mem::offset_of!(HostProcessInfoRec, temp_total) == 72);
    assert!(core::mem::offset_of!(HostProcessInfoRec, purgeable_total) == 76);
    assert!(core::mem::size_of::<HostProcessInfoRec>() == 80);
    assert!(core::mem::align_of::<HostProcessInfoRec>() == 2);
};

impl Default for HostProcessInfoRec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `sp_GetProcessInformation` (src/m32_carbon.c:402).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_process_information(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetProcessInformation")
}

/// Port of C `tec_convert` (src/m32_carbon.c:437).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn tec_convert(cpu: *mut Cpu, name: *const c_char) -> i32 {
    todo!("port tec_convert")
}

/// Port of C `sp_ConvertFromUnicodeToText` (src/m32_carbon.c:463).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_convert_from_unicode_to_text(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ConvertFromUnicodeToText")
}

/// Port of C `sp_ConvertFromTextToUnicode` (src/m32_carbon.c:464).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_convert_from_text_to_unicode(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ConvertFromTextToUnicode")
}

/// Port of C `sp_ConvertFromUnicodeToPString` (src/m32_carbon.c:467).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_convert_from_unicode_to_pstring(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ConvertFromUnicodeToPString")
}

/// Port of C `sp_ConvertFromPStringToUnicode` (src/m32_carbon.c:477).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_convert_from_pstring_to_unicode(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ConvertFromPStringToUnicode")
}

/// Port of C `sp_LSCopyDefaultSchemeHandlerURL` (src/m32_carbon.c:495).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_lscopy_default_scheme_handler_url(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_LSCopyDefaultSchemeHandlerURL")
}

/// Port of C `sp_GetScriptManagerVariable` (src/m32_carbon.c:530).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_script_manager_variable(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetScriptManagerVariable")
}

/// C `const M32SpecialEntry[15] m32_carbon_specials`.
pub static M32_CARBON_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table

/// Port of C `m32_carbon_special` (src/m32_carbon.c:553).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_carbon_special(symbol: *const c_char) -> M32Special {
    todo!("port m32_carbon_special")
}

/// Port of C `m32_carbon_wrap` (src/m32_carbon.c:565).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_carbon_wrap(symbol: *const c_char, fn_: *mut c_void) -> *mut c_void {
    todo!("port m32_carbon_wrap")
}
