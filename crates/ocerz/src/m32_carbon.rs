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

use crate::cpu::Cpu;
use crate::m32::{M32Special, M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_handle::{m32_handle, m32_host};
use crate::util::{cstr_bytes, fn_ptr, getenv};
use crate::{env_set, m32_handlers, m32_table};
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::LazyLock;

const K_WINDOW_COMPOSITING_ATTRIBUTE: u32 = 1 << 19;
const PARAM_ERR: i32 = -50;

type P = *mut c_void;

type CreateNewWindow = unsafe extern "C" fn(u32, u32, *const c_void, *mut P) -> i32;
static G_CREATE_NEW_WINDOW: AtomicUsize = AtomicUsize::new(0);
static G_DISPOSE_WINDOW: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn create_new_window(class: u32, attributes: u32, bounds: *const c_void, out: *mut P) -> i32 {
    // SAFETY: the host's CreateNewWindow, saved by the wrap, and the caller's arguments.
    unsafe {
        let f = fn_ptr::<CreateNewWindow>(G_CREATE_NEW_WINDOW.load(Acquire) as P);
        f.map_or(PARAM_ERR, |f| {
            f(class, attributes | K_WINDOW_COMPOSITING_ATTRIBUTE, bounds, out)
        })
    }
}

unsafe extern "C" fn dispose_window(window: P) {
    // SAFETY: a window of the guest's, and the host's DisposeWindow saved by the wrap.
    unsafe {
        crate::m32_qd::m32_qd_window_gone(window);
        if let Some(f) = fn_ptr::<unsafe extern "C" fn(P)>(G_DISPOSE_WINDOW.load(Acquire) as P) {
            f(window);
        }
    }
}

// ---- Carbon event parameters ----

const fn four(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const WILDCARD: u32 = four(b"****");
const GRAFPTR: u32 = four(b"grfp");
const DIRECT: u32 = four(b"----");
const CONTROL: u32 = four(b"ctrl");
const DATA_SIZE_MISMATCH: i32 = -9878;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Raw,
    Ptr,
    /// `n` CGFloats.
    CgFloat(usize),
    HiCommand,
    CfIndex,
}

fn param_kind(ty: u32) -> Kind {
    const PTRS: [&[u8; 4]; 28] = [
        b"rgnh", b"wind", b"ctrl", b"menu", b"cntx", b"evnt", b"hiob", b"cfst", b"cfty", b"cfar", b"cfma", b"cfdc",
        b"cfmd", b"etar", b"void", b"drag", b"grfp", b"gwld", b"shap", b"wgrp", b"tdoc", b"scrp", b"pasb", b"caup",
        b"icnr", b"tbar", b"tbit", b"cgim",
    ];
    if PTRS.iter().any(|&p| ty == four(p)) {
        Kind::Ptr
    } else if ty == four(b"hipt") || ty == four(b"hisz") {
        Kind::CgFloat(2)
    } else if ty == four(b"hir ") {
        Kind::CgFloat(4)
    } else if ty == four(b"cgfl") {
        Kind::CgFloat(1)
    } else if ty == four(b"hcmd") {
        Kind::HiCommand
    } else if ty == four(b"cfix") {
        Kind::CfIndex
    } else {
        Kind::Raw
    }
}

type GetParameter = unsafe extern "C" fn(P, u32, u32, *mut u32, u64, *mut u64, P) -> i32;
type SetParameter = unsafe extern "C" fn(P, u32, u32, u64, *const c_void) -> i32;

struct Events {
    get: GetParameter,
    set: SetParameter,
    view_window: unsafe extern "C" fn(P) -> P,
}

/// The Carbon function.
fn carbon_fn(name: &CStr) -> P {
    static HI: LazyLock<usize> = LazyLock::new(|| {
        // SAFETY: a fixed path.
        unsafe {
            libc::dlopen(
                c"/System/Library/Frameworks/Carbon.framework/Carbon".as_ptr(),
                libc::RTLD_LAZY | libc::RTLD_LOCAL,
            ) as usize
        }
    });
    if *HI == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: the loaded framework and a C string.
    unsafe { libc::dlsym(*HI as P, name.as_ptr()) }
}

static EVENTS: LazyLock<Option<Events>> = LazyLock::new(|| {
    // SAFETY: Carbon's functions of these types.
    unsafe {
        Some(Events {
            get: fn_ptr(carbon_fn(c"GetEventParameter"))?,
            set: fn_ptr(carbon_fn(c"SetEventParameter"))?,
            view_window: fn_ptr(carbon_fn(c"HIViewGetWindow"))?,
        })
    }
});

fn host_of(v: u32) -> P {
    // SAFETY: a guest value.
    unsafe { m32_host(v) }
}

fn handle_of(p: P) -> u32 {
    // SAFETY: an object of the host's, or null.
    unsafe { m32_handle(p) }
}

fn hptr(g: u32) -> P {
    if g != 0 { m32_h(g) } else { core::ptr::null_mut() }
}

fn ret(cpu: *mut Cpu, v: i32) -> i32 {
    // SAFETY: the callers' cpu.
    unsafe { m32_ok(cpu, v as u32) }
}

/// # Safety
///
/// `g` a guest block of `b`'s size.
unsafe fn copy_out(g: u32, b: &[u8]) {
    // SAFETY: per the contract.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), m32_h(g).cast::<u8>(), b.len()) };
}

fn read_bytes<const N: usize>(g: u32) -> [u8; N] {
    // SAFETY: a guest block of N bytes.
    unsafe { m32_h(g).cast::<[u8; N]>().read_unaligned() }
}

/// GetEventParameter(EventRef, EventParamName, EventParamType desired, EventParamType *actual, ByteCount size,
/// ByteCount *actualSize, void *data)
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn get_event_parameter(cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; Carbon's functions.
    unsafe {
        let event = host_of(m32_arg(cpu, 0));
        let (name, desired, gactual) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3));
        let (size, gsize, data) = (m32_arg(cpu, 4), m32_arg(cpu, 5), m32_arg(cpu, 6));
        let Some(ev) = EVENTS.as_ref() else {
            return ret(cpu, PARAM_ERR);
        };
        let (mut ty, mut actual, mut hsize) = (desired, 0, 0u64);
        let nul = core::ptr::null_mut;
        if desired == WILDCARD && (ev.get)(event, name, WILDCARD, &mut ty, 0, &mut hsize, nul()) != 0 {
            ty = WILDCARD;
        }
        let kind = if getenv(c"OCERZ_NO_M32_EVENT_PARAMS").is_some() {
            Kind::Raw
        } else {
            param_kind(ty)
        };
        let mut st;
        let out_size;
        if kind == Kind::Raw {
            st = (ev.get)(event, name, desired, &mut actual, size.into(), &mut hsize, hptr(data));
            out_size = hsize as u32;
        } else {
            let mut local = [0u64; 4];
            let want = match kind {
                Kind::Ptr | Kind::CfIndex => 8,
                Kind::HiCommand => 24,
                Kind::CgFloat(n) => 8 * n as u64,
                Kind::Raw => 0,
            };
            out_size = match kind {
                Kind::Ptr | Kind::CfIndex => 4,
                Kind::HiCommand => 16,
                Kind::CgFloat(n) => 4 * n as u32,
                Kind::Raw => 0,
            };
            st = (ev.get)(
                event,
                name,
                ty,
                &mut actual,
                want,
                &mut hsize,
                local.as_mut_ptr().cast(),
            );
            if ty == GRAFPTR && (st != 0 || local[0] == 0) {
                let mut control: P = core::ptr::null_mut();
                let mut port = 0;
                let psize = size_of::<P>() as u64;
                let cp = (&raw mut control).cast();
                if (ev.get)(
                    event,
                    DIRECT,
                    CONTROL,
                    core::ptr::null_mut(),
                    psize,
                    core::ptr::null_mut(),
                    cp,
                ) == 0
                    && !control.is_null()
                {
                    port = crate::m32_qd::m32_qd_window_port((ev.view_window)(control));
                }
                if port == 0 {
                    port = crate::m32_qd::m32_qd_current_port();
                }
                if port != 0 {
                    st = 0;
                }
                actual = GRAFPTR;
                if st == 0 && data != 0 && size >= 4 {
                    m32_wr(data, port);
                }
            } else if st == 0 && data != 0 {
                let mut g = [0u8; 16];
                match kind {
                    Kind::Ptr => g[..4].copy_from_slice(&handle_of(local[0] as usize as P).to_le_bytes()),
                    Kind::CfIndex => g[..4].copy_from_slice(&(local[0] as u32).to_le_bytes()),
                    Kind::CgFloat(n) => {
                        for i in 0..n {
                            let f = f64::from_bits(local[i]) as f32;
                            g[4 * i..4 * i + 4].copy_from_slice(&f.to_le_bytes());
                        }
                    }
                    _ => {
                        // HICommand: attributes, commandID, the reference at 8, the item index at 16
                        g[..8].copy_from_slice(&local[0].to_le_bytes());
                        g[8..12].copy_from_slice(&handle_of(local[1] as usize as P).to_le_bytes());
                        g[12..14].copy_from_slice(&(local[2] as u16).to_le_bytes());
                    }
                }
                if size < out_size {
                    st = DATA_SIZE_MISMATCH;
                } else {
                    copy_out(data, &g[..out_size as usize]);
                }
            }
        }
        if gactual != 0 {
            m32_wr(gactual, actual);
        }
        if gsize != 0 {
            m32_wr(gsize, out_size);
        }
        ret(cpu, st)
    }
}

/// SetEventParameter(EventRef, EventParamName, EventParamType, ByteCount size, const void *data)
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn set_event_parameter(cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; Carbon's functions.
    unsafe {
        let event = host_of(m32_arg(cpu, 0));
        let (name, ty, size, data) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3), m32_arg(cpu, 4));
        let Some(ev) = EVENTS.as_ref() else {
            return ret(cpu, PARAM_ERR);
        };
        let kind = if getenv(c"OCERZ_NO_M32_EVENT_PARAMS").is_some() || data == 0 {
            Kind::Raw
        } else {
            param_kind(ty)
        };
        let mut local = [0u64; 4];
        let hsize = match kind {
            Kind::Raw => {
                let st = (ev.set)(event, name, ty, size.into(), hptr(data));
                return ret(cpu, st);
            }
            Kind::Ptr => {
                local[0] = host_of(m32_rd(data)) as u64;
                8
            }
            Kind::CfIndex => {
                local[0] = i64::from(m32_rd(data) as i32) as u64;
                8
            }
            Kind::CgFloat(n) => {
                for (i, l) in local.iter_mut().take(n).enumerate() {
                    *l = f64::from(f32::from_bits(m32_rd(data + 4 * i as u32))).to_bits();
                }
                8 * n as u64
            }
            Kind::HiCommand => {
                local[0] = u64::from_le_bytes(read_bytes::<8>(data));
                local[1] = host_of(m32_rd(data + 8)) as u64;
                local[2] = u16::from_le_bytes(read_bytes::<2>(data + 12)).into();
                24
            }
        };
        let st = (ev.set)(event, name, ty, hsize, local.as_ptr().cast());
        ret(cpu, st)
    }
}

// ---- EventRecords ----

#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
struct HostEventRecord {
    what: u16,
    message: u64,
    when: u32,
    v: i16,
    h: i16,
    modifiers: u16,
}

fn record_in(g: u32) -> HostEventRecord {
    let b = read_bytes::<16>(g);
    let w = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let d = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    HostEventRecord {
        what: w(0),
        message: d(2).into(),
        when: d(6),
        v: w(10) as i16,
        h: w(12) as i16,
        modifiers: w(14),
    }
}

/// # Safety
///
/// `g` a guest EventRecord.
unsafe fn record_out(r: &HostEventRecord, g: u32) {
    let (what, message, when, v, h, modifiers) = (r.what, r.message, r.when, r.v, r.h, r.modifiers);
    let mut b = [0u8; 16];
    b[0..2].copy_from_slice(&what.to_le_bytes());
    b[2..6].copy_from_slice(&(message as u32).to_le_bytes());
    b[6..10].copy_from_slice(&when.to_le_bytes());
    b[10..12].copy_from_slice(&v.to_le_bytes());
    b[12..14].copy_from_slice(&h.to_le_bytes());
    b[14..16].copy_from_slice(&modifiers.to_le_bytes());
    // SAFETY: per the contract.
    unsafe { copy_out(g, &b) };
}

/// Fills a host record with `f` and copies it to the guest's at argument `at`.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn with_record(cpu: *mut Cpu, at: i32, f: impl FnOnce(&mut HostEventRecord) -> u8) -> i32 {
    let mut r = HostEventRecord::default();
    let got = f(&mut r);
    // SAFETY: per the contract.
    unsafe {
        let g = m32_arg(cpu, at);
        if g != 0 {
            record_out(&r, g);
        }
        m32_ok(cpu, got.into())
    }
}

/// WaitNextEvent(EventMask, EventRecord *, UInt32 sleep, RgnHandle mouseRgn) -> Boolean
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn wait_next_event(cpu: *mut Cpu, sleep: u32, region: P) -> i32 {
    type Wait = unsafe extern "C" fn(u16, *mut HostEventRecord, u32, P) -> u8;
    // SAFETY: per the contract.
    unsafe {
        let mask = m32_arg(cpu, 0) as u16;
        let f = fn_ptr::<Wait>(carbon_fn(c"WaitNextEvent"));
        with_record(cpu, 1, |r| f.map_or(0, |f| f(mask, r, sleep, region)))
    }
}

/// HostProcessInfoRec as Processes.h declares it: the pointers unaligned, 72 bytes (80 extended).
#[repr(C, packed(2))]
struct HostProcessInfoRec {
    length: u32,
    name: P,
    psn: [u32; 2],
    ty: u32,
    signature: u32,
    mode: u32,
    location: P,
    size: u32,
    free_mem: u32,
    launcher: [u32; 2],
    launch_date: u32,
    active_time: u32,
    app_ref: P,
    /// ProcessInfoExtendedRec.
    temp_total: u32,
    purgeable_total: u32,
}

const _: () = assert!(size_of::<HostProcessInfoRec>() == 80);

// ---- the Text Encoding Converter ----

type TecConvert =
    unsafe extern "C" fn(P, u64, P, u32, u64, *const u64, *mut u64, *mut u64, u64, *mut u64, *mut u64, P) -> i32;

/// (info, ByteCount srcLen, src, OptionBits, ItemCount offsets, const ByteOffset in[], ItemCount *outOffsets,
/// ByteOffset out[], ByteCount outLen, ByteCount *read, ByteCount *written, out)
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn tec_convert(cpu: *mut Cpu, name: &CStr) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let f = fn_ptr::<TecConvert>(carbon_fn(name));
        let n = m32_arg(cpu, 4);
        let Some(f) = f.filter(|_| n <= 65536) else {
            return ret(cpu, PARAM_ERR);
        };
        let gin = m32_arg(cpu, 5);
        let input: Vec<u64> = (0..n)
            .map(|i| if gin != 0 { m32_rd(gin + 4 * i).into() } else { 0 })
            .collect();
        let mut out = vec![0u64; n as usize];
        let (mut count, mut read, mut written) = (0u64, 0u64, 0u64);
        let (src, gcount, gout, dst) = (m32_arg(cpu, 2), m32_arg(cpu, 6), m32_arg(cpu, 7), m32_arg(cpu, 11));
        let st = f(
            host_of(m32_arg(cpu, 0)),
            m32_arg(cpu, 1).into(),
            hptr(src),
            m32_arg(cpu, 3),
            n.into(),
            if gin != 0 && n != 0 {
                input.as_ptr()
            } else {
                core::ptr::null()
            },
            &mut count,
            if gout != 0 && n != 0 {
                out.as_mut_ptr()
            } else {
                core::ptr::null_mut()
            },
            m32_arg(cpu, 8).into(),
            &mut read,
            &mut written,
            hptr(dst),
        );
        if gcount != 0 {
            m32_wr(gcount, count as u32);
        }
        if gout != 0 {
            for (i, &v) in out.iter().take(count as usize).enumerate() {
                m32_wr(gout + 4 * i as u32, v as u32);
            }
        }
        for (i, v) in [(9, read), (10, written)] {
            if m32_arg(cpu, i) != 0 {
                m32_wr(m32_arg(cpu, i), v as u32);
            }
        }
        ret(cpu, st)
    }
}

m32_handlers! {
    fn sp_upp_new(_vm, cpu) {
        let v = m32_arg(cpu, 0);
        m32_ok(cpu, v)
    }
    fn sp_upp_dispose(_vm, cpu) {
        m32_ok(cpu, 0)
    }
    fn sp_get_event_parameter(_vm, cpu) {
        get_event_parameter(cpu)
    }
    fn sp_set_event_parameter(_vm, cpu) {
        set_event_parameter(cpu)
    }
    fn sp_wait_next_event(_vm, cpu) {
        let (sleep, region) = (m32_arg(cpu, 2), host_of(m32_arg(cpu, 3)));
        wait_next_event(cpu, sleep, region)
    }
    // GetNextEvent(EventMask, EventRecord *) -> Boolean: WaitNextEvent that does not sleep
    fn sp_get_next_event(_vm, cpu) {
        wait_next_event(cpu, 0, core::ptr::null_mut())
    }
    // EventAvail(EventMask, EventRecord *) -> Boolean
    fn sp_event_avail(_vm, cpu) {
        let f = fn_ptr::<unsafe extern "C" fn(u16, *mut HostEventRecord) -> u8>(carbon_fn(c"EventAvail"));
        let mask = m32_arg(cpu, 0) as u16;
        with_record(cpu, 1, |r| f.map_or(0, |f| f(mask, r)))
    }
    // ConvertEventRefToEventRecord(EventRef, EventRecord *) -> Boolean
    fn sp_convert_event_ref(_vm, cpu) {
        type F = unsafe extern "C" fn(P, *mut HostEventRecord) -> u8;
        let f = fn_ptr::<F>(carbon_fn(c"ConvertEventRefToEventRecord"));
        let e = m32_arg(cpu, 0);
        with_record(cpu, 1, |r| f.map_or(0, |f| f(host_of(e), r)))
    }
    // AEProcessAppleEvent(const EventRecord *) -> OSErr
    fn sp_ae_process_apple_event(_vm, cpu) {
        type F = unsafe extern "C" fn(*const HostEventRecord) -> i16;
        let f = fn_ptr::<F>(carbon_fn(c"AEProcessAppleEvent"));
        let g = m32_arg(cpu, 0);
        let r = if g != 0 { record_in(g) } else { HostEventRecord::default() };
        ret(cpu, f.map_or(PARAM_ERR, |f| f(&r).into()))
    }
    // GetProcessInformation(const ProcessSerialNumber *, ProcessInfoRec *) -> OSErr.  The i386 ProcessInfoRec is 60
    // bytes of 4-byte fields, its processName at 4 and an FSSpec * last (68 with the extended record's two memory
    // totals); the arm64 one has 8-byte pointers and an FSRef * last.  Crossed as a pointer, HIServices read the guest's
    // record as its own and followed its characters as a pointer (Adium at launch).  The record crosses field by field;
    // the name is written into the guest's buffer, and the FSSpec, which 64-bit code has no way to make, is left as it
    // was.
    fn sp_get_process_information(_vm, cpu) {
        type F = unsafe extern "C" fn(P, *mut HostProcessInfoRec) -> i16;
        let f = fn_ptr::<F>(carbon_fn(c"GetProcessInformation"));
        let (psn, g) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let Some(f) = f.filter(|_| g != 0) else { return ret(cpu, PARAM_ERR) };
        let extended = m32_rd(g) >= 68;
        let mut r: HostProcessInfoRec = core::mem::zeroed();
        r.length =
            if extended { size_of::<HostProcessInfoRec>() } else { core::mem::offset_of!(HostProcessInfoRec, temp_total) }
                as u32;
        r.name = hptr(m32_rd(g + 4));
        let psn = if psn != 0 { host_of(psn) } else { core::ptr::null_mut() };
        let err = f(psn, &mut r);
        if err == 0 {
            let (p, l) = (r.psn, r.launcher);
            let words = [
                p[0], p[1], r.ty, r.signature, r.mode, 0, r.size, r.free_mem, l[0], l[1], r.launch_date, r.active_time,
            ];
            for (i, w) in words.into_iter().enumerate() {
                m32_wr(g + 8 + 4 * i as u32, w);
            }
            if extended {
                m32_wr(g + 60, r.temp_total);
                m32_wr(g + 64, r.purgeable_total);
            }
        }
        ret(cpu, err.into())
    }

    fn sp_from_unicode_to_text(_vm, cpu) {
        tec_convert(cpu, c"ConvertFromUnicodeToText")
    }
    fn sp_from_text_to_unicode(_vm, cpu) {
        tec_convert(cpu, c"ConvertFromTextToUnicode")
    }
    // ConvertFromUnicodeToPString(UnicodeToTextInfo, ByteCount, ConstUniCharPtr, Str255)
    fn sp_from_unicode_to_pstring(_vm, cpu) {
        type F = unsafe extern "C" fn(P, u64, P, P) -> i32;
        let f = fn_ptr::<F>(carbon_fn(c"ConvertFromUnicodeToPString"));
        let (src, dst) = (m32_arg(cpu, 2), m32_arg(cpu, 3));
        let info = host_of(m32_arg(cpu, 0));
        let r = f.map_or(PARAM_ERR, |f| f(info, m32_arg(cpu, 1).into(), hptr(src), hptr(dst)));
        ret(cpu, r)
    }
    // ConvertFromPStringToUnicode(TextToUnicodeInfo, ConstStr255Param, ByteCount outLen, ByteCount *written, UniChar *)
    fn sp_from_pstring_to_unicode(_vm, cpu) {
        type F = unsafe extern "C" fn(P, P, u64, *mut u64, P) -> i32;
        let f = fn_ptr::<F>(carbon_fn(c"ConvertFromPStringToUnicode"));
        let mut written = 0;
        let (src, dst) = (m32_arg(cpu, 1), m32_arg(cpu, 4));
        let info = host_of(m32_arg(cpu, 0));
        let st = f.map_or(PARAM_ERR, |f| f(info, hptr(src), m32_arg(cpu, 2).into(), &mut written, hptr(dst)));
        if m32_arg(cpu, 3) != 0 {
            m32_wr(m32_arg(cpu, 3), written as u32);
        }
        ret(cpu, st)
    }

    // _LSCopyDefaultSchemeHandlerURL(CFStringRef scheme, CFURLRef *app): LaunchServices' private call, the default
    // handler of a URL scheme, which Firefox 3.6 imports to ask whether it is the default browser.  m32 had no
    // declaration for it, answered 0, noErr, and left *app as it was: Firefox handed that garbage to CFBundleCreate.  It
    // is now LSCopyDefaultApplicationURLForURL on "scheme:", or kLSApplicationNotFoundErr (-10814) with *app NULL.
    fn sp_copy_default_scheme_handler(_vm, cpu) {
        type Cfstr = unsafe extern "C" fn(P, *const c_char, u32) -> P;
        type Format = unsafe extern "C" fn(P, P, P, ...) -> P;
        type UrlWithString = unsafe extern "C" fn(P, P, P) -> P;
        type AppForUrl = unsafe extern "C" fn(P, u32, *mut P) -> P;
        let sym = |name: &CStr| libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        let fns = (
            fn_ptr::<Format>(sym(c"CFStringCreateWithFormat")),
            fn_ptr::<UrlWithString>(sym(c"CFURLCreateWithString")),
            fn_ptr::<AppForUrl>(carbon_fn(c"LSCopyDefaultApplicationURLForURL")),
            fn_ptr::<unsafe extern "C" fn(P)>(sym(c"CFRelease")),
            fn_ptr::<Cfstr>(sym(c"CFStringCreateWithCString")),
        );
        let scheme = host_of(m32_arg(cpu, 0));
        let mut app = core::ptr::null_mut();
        if let (Some(format), Some(url_with_string), Some(app_for_url), Some(release), Some(cfstr)) = fns {
            if !scheme.is_null() {
                let null = core::ptr::null_mut;
                let fmt = cfstr(null(), c"%@:".as_ptr(), 0x0800_0100);
                let s = if fmt.is_null() { fmt } else { format(null(), null(), fmt, scheme) };
                let url = if s.is_null() { s } else { url_with_string(null(), s, null()) };
                if !url.is_null() {
                    app = app_for_url(url, 0xffff_ffff, core::ptr::null_mut()); // kLSRolesAll
                }
                for o in [url, s, fmt] {
                    if !o.is_null() {
                        release(o);
                    }
                }
            }
        }
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), handle_of(app));
        }
        ret(cpu, if app.is_null() { -10814 } else { 0 })
    }

    // GetScriptManagerVariable(short selector) -> long: smKCHRCache (38) is the address of the keyboard's KCHR, a pointer
    // the long holds, which the i386 int cut to 32 bits; SDL 1.2 handed it to KeyTranslate, which faulted in HIToolbox
    // (AssaultCube).  It answers 0, no KCHR, as on a Mac with Unicode layouts alone, and callers use their own key
    // tables; the other selectors are numbers and pass through.
    fn sp_get_script_manager_variable(_vm, cpu) {
        let f = fn_ptr::<unsafe extern "C" fn(i16) -> i64>(carbon_fn(c"GetScriptManagerVariable"));
        let sel = m32_arg(cpu, 0) as i16;
        let v = match f {
            Some(f) if sel != 38 => f(sel) as u32,
            _ => 0,
        };
        m32_ok(cpu, v)
    }
}

/// C `const M32SpecialEntry[] m32_carbon_specials`.
pub static M32_CARBON_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"__LSCopyDefaultSchemeHandlerURL" => sp_copy_default_scheme_handler,
    c"_GetScriptManagerVariable" => sp_get_script_manager_variable,
    c"_ConvertFromUnicodeToText" => sp_from_unicode_to_text,
    c"_ConvertFromTextToUnicode" => sp_from_text_to_unicode,
    c"_ConvertFromUnicodeToPString" => sp_from_unicode_to_pstring,
    c"_ConvertFromPStringToUnicode" => sp_from_pstring_to_unicode,
    c"_GetEventParameter" => sp_get_event_parameter, c"_SetEventParameter" => sp_set_event_parameter,
    c"_WaitNextEvent" => sp_wait_next_event, c"_GetNextEvent" => sp_get_next_event, c"_EventAvail" => sp_event_avail,
    c"_ConvertEventRefToEventRecord" => sp_convert_event_ref,
    c"_AEProcessAppleEvent" => sp_ae_process_apple_event,
    c"_GetProcessInformation" => sp_get_process_information,
};

/// Port of C `m32_carbon_special` (src/m32_carbon.c:553): the UPP calls, New...UPP answering its argument.
///
/// # Safety
///
/// `symbol` a C string.
pub unsafe fn m32_carbon_special(symbol: *const c_char) -> M32Special {
    // SAFETY: per the contract.
    let s = unsafe { cstr_bytes(symbol) };
    if s.len() < 8 || !s.ends_with(b"UPP") || env_set!(c"OCERZ_NO_M32_UPP") {
        return None;
    }
    if s.starts_with(b"_New") {
        return Some(sp_upp_new);
    }
    if s.starts_with(b"_Dispose") {
        return Some(sp_upp_dispose);
    }
    None
}

/// Port of C `m32_carbon_wrap` (src/m32_carbon.c:565): the host function an export of this name calls.
///
/// # Safety
///
/// `symbol` a C string, `fn_` the host function or null.
pub unsafe fn m32_carbon_wrap(symbol: *const c_char, fn_: *mut c_void) -> *mut c_void {
    if fn_.is_null() || getenv(c"OCERZ_NO_M32_CARBON_WRAP").is_some() {
        return fn_;
    }
    // SAFETY: per the contract.
    match unsafe { cstr_bytes(symbol) } {
        b"CreateNewWindow" => {
            G_CREATE_NEW_WINDOW.store(fn_ as usize, Release);
            create_new_window as *mut c_void
        }
        b"DisposeWindow" => {
            G_DISPOSE_WINDOW.store(fn_ as usize, Release);
            dispose_window as *mut c_void
        }
        _ => fn_,
    }
}
