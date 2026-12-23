//! m32's variadic stdio (printf and scanf families), the guest heap's entry points and errno
//! (include/ocerz/m32.h).
//!
//! An i386 variadic call leaves its arguments on the stack in order, and an i386 va_list is just a pointer to the
//! next one.  An Apple arm64 va_list is a pointer to 8-byte slots, one per argument.  m32_printf_slots walks a
//! format the way printf will, reads each argument at its i386 size and writes the slot arm64 printf expects: the
//! same format then runs on the host's v-form.  scanf's arguments are pointers the host writes through; where the
//! host would write more than the guest's variable holds (%ld, %zu, %p, %Lf) the slot points at a scratch cell that
//! is narrowed back after the call.

use crate::cpu::{Cpu, RSP};
use crate::diag;
use crate::interp::STEP_OK;
use crate::m32::{m32_arg, m32_h, m32_rd, m32_ret, m32_str, m32_wr};
use crate::m32_mem::{m32_calloc, m32_free, m32_malloc, m32_memalign, m32_msize, m32_realloc, m32_static_alloc};
use crate::types::diag_write;
use crate::util::cstr_bytes;
use crate::{cached, m32_handlers, m32_table};
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};
use std::ffi::CString;

const M32_MAX_SLOTS: usize = 64;

// ---- errno ----

thread_local! {
    /// The calling thread's guest errno variable.
    static T_ERRNO: Cell<u32> = const { Cell::new(0) };
}

fn errno_slot() -> u32 {
    T_ERRNO.with(|t| {
        if t.get() == 0 {
            t.set(m32_static_alloc(4, 4));
        }
        t.get()
    })
}

fn errno() -> c_int {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() }
}

fn set_errno(e: c_int) {
    // SAFETY: the thread's errno.
    unsafe { *libc::__error() = e };
}

/// Port of C `m32_save_errno` (src/m32_stdio.c:41).
///
/// # Safety
///
/// Called after a host call, on its thread.
pub unsafe fn m32_save_errno(_cpu: *mut Cpu) {
    let e = errno();
    m32_wr(errno_slot(), e as u32);
}

/// Port of C `m32_load_errno` (src/m32_stdio.c:51).  Before a call: the host's errno is the guest's, so a call that
/// sets no errno leaves the guest's as it was, as on a Mac.  m32_save_errno after it had copied whatever the host's
/// errno last was: libvorbisfile clears errno, reads, and takes 0 bytes with a non-zero errno for a read error, and
/// SuperTuxKart's music never loaded.
pub fn m32_load_errno() {
    set_errno(m32_rd(errno_slot()) as c_int);
}

fn log_once(what: &CStr, who: &[u8]) {
    let who = CString::new(who).unwrap_or_default();
    // SAFETY: C strings.
    unsafe { crate::m32_bridge::m32_log_once(what.as_ptr(), who.as_ptr()) };
}

// ---- printf ----

unsafe extern "C" {
    safe fn ldexp(x: f64, e: i32) -> f64;
    safe fn frexp(x: f64, e: &mut c_int) -> f64;
}

/// An 80-bit extended value, as i386 passes long double.
fn x87_ext_to_double(ap: u32) -> f64 {
    let mant = u64::from(m32_rd(ap)) | u64::from(m32_rd(ap + 4)) << 32;
    let se = m32_rd(ap + 8) as u16;
    let exp = i32::from(se & 0x7fff);
    let sign = if se & 0x8000 != 0 { -1.0 } else { 1.0 };
    if exp == 0 && mant == 0 {
        return 0.0 * sign;
    }
    if exp == 0x7fff {
        return if mant << 1 != 0 { f64::NAN } else { sign * f64::INFINITY };
    }
    sign * ldexp(mant as f64, exp - 16383 - 63)
}

fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// Digits followed by '$': the position, with `i` past the '$'; else `None`.
fn pos_number(f: &[u8], i: &mut usize) -> Option<usize> {
    let mut q = *i;
    let mut v = 0usize;
    while at(f, q).is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add(usize::from(f[q] - b'0'));
        q += 1;
    }
    if at(f, q) != b'$' || q == *i || v == 0 || v > 64 {
        return None;
    }
    *i = q + 1;
    Some(v)
}

/// The length modifiers: 1 hh, 2 h, 3 l, 4 ll q j, 5 z t, 6 L.
fn length(f: &[u8], i: &mut usize) -> u8 {
    let mut len = 0;
    loop {
        len = match at(f, *i) {
            b'h' => {
                if len == 2 {
                    1
                } else {
                    2
                }
            }
            b'l' => {
                if len == 3 {
                    4
                } else {
                    3
                }
            }
            b'q' | b'j' => 4,
            b'z' | b't' => 5,
            b'L' => 6,
            _ => return len,
        };
        *i += 1;
    }
}

fn skip_while(f: &[u8], i: &mut usize, pred: impl Fn(u8) -> bool) {
    while *i < f.len() && pred(f[*i]) {
        *i += 1;
    }
}

fn is_flag(c: u8) -> bool {
    b"-+ #0'".contains(&c)
}

/// The 32-bit argument at `*ap`.
fn take32(ap: &mut u32) -> u32 {
    let v = m32_rd(*ap);
    *ap += 4;
    v
}

fn take64(ap: &mut u32) -> u64 {
    let lo = u64::from(take32(ap));
    lo | u64::from(take32(ap)) << 32
}

#[derive(Clone, Copy, PartialEq)]
enum Pa {
    None,
    I32,
    U32,
    I64,
    F64,
    Ld,
    Str,
    Obj,
    Ptr,
    N,
}

/// The type each position of a positional format takes, or `None` for a format m32 cannot place.
fn positions(f: &[u8]) -> Option<([Pa; 65], usize)> {
    let mut kind = [Pa::None; 65];
    let mut top = 0;
    let mut want = |pos: usize, k: Pa| {
        if kind[pos] != Pa::None && kind[pos] != k {
            return None;
        }
        kind[pos] = k;
        top = top.max(pos);
        Some(())
    };
    let mut i = 0;
    while i < f.len() {
        if f[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if at(f, i) == b'%' {
            i += 1;
            continue;
        }
        let pos = pos_number(f, &mut i)?;
        skip_while(f, &mut i, is_flag);
        if at(f, i) == b'*' {
            i += 1;
            want(pos_number(f, &mut i)?, Pa::I32)?;
        } else {
            skip_while(f, &mut i, |c| c.is_ascii_digit());
        }
        if at(f, i) == b'.' {
            i += 1;
            if at(f, i) == b'*' {
                i += 1;
                want(pos_number(f, &mut i)?, Pa::I32)?;
            } else {
                skip_while(f, &mut i, |c| c.is_ascii_digit());
            }
        }
        let len = length(f, &mut i);
        let k = match at(f, i) {
            b'd' | b'i' => {
                if len == 4 {
                    Pa::I64
                } else {
                    Pa::I32
                }
            }
            b'u' | b'o' | b'x' | b'X' | b'c' | b'C' => {
                if len == 4 {
                    Pa::I64
                } else {
                    Pa::U32
                }
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                if len == 6 {
                    Pa::Ld
                } else {
                    Pa::F64
                }
            }
            b's' | b'S' => Pa::Str,
            b'@' => Pa::Obj,
            b'p' => Pa::Ptr,
            b'n' if len < 3 => Pa::N,
            _ => return None,
        };
        want(pos, k)?;
        i += 1;
    }
    Some((kind, top))
}

/// Positional arguments (%2$@, %1$d, *3$): the host's printf takes argument n from the nth slot, so the slots are filled
/// in position order, each argument read from the i386 list once its predecessors' sizes are known from the conversions
/// that take them.  A format that mixes positional and sequential arguments, leaves a position unused or converts one
/// position as two sizes is refused.  Sparkle's localized strings and VLC 1.1's are positional.
fn positional_slots(f: &[u8], mut ap: u32, slots: &mut [u64], who: &[u8]) -> Option<usize> {
    let placed = positions(f).filter(|&(ref kind, top)| {
        // a position no conversion takes: its size is unknown
        top <= slots.len() && kind[1..=top].iter().all(|&k| k != Pa::None)
    });
    let Some((kind, top)) = placed else {
        log_once(
            c"positional printf arguments m32 cannot place (mixed, a gap or two sizes):",
            who,
        );
        return None;
    };
    for (slot, &k) in slots.iter_mut().zip(&kind[1..=top]) {
        *slot = match k {
            Pa::None => 0,
            Pa::I32 => take32(&mut ap) as i32 as i64 as u64,
            Pa::U32 | Pa::Ptr => take32(&mut ap).into(),
            Pa::I64 | Pa::F64 => take64(&mut ap),
            Pa::Ld => {
                let d = x87_ext_to_double(ap);
                ap += 12;
                d.to_bits()
            }
            // SAFETY: the guest's arguments, by their conversions.
            Pa::Str => unsafe { crate::m32_handle::m32_host(take32(&mut ap)) as u64 },
            // SAFETY: as above.
            Pa::Obj => unsafe { crate::m32_objc::m32_objc_to_host(take32(&mut ap)) as u64 },
            Pa::N => m32_h(take32(&mut ap)) as u64,
        };
    }
    Some(top)
}

fn has_position(f: &[u8]) -> bool {
    let mut i = 0;
    while i < f.len() {
        if f[i] == b'%' {
            if at(f, i + 1) != b'%' {
                let mut q = i + 1;
                if pos_number(f, &mut q).is_some() {
                    return true;
                }
            } else {
                i += 1;
            }
        }
        i += 1;
    }
    false
}

/// The number of slots written, or `None` when the format uses something this does not handle (logged).
fn printf_slots(f: &[u8], mut ap: u32, slots: &mut [u64], who: &[u8]) -> Option<usize> {
    if has_position(f) {
        return positional_slots(f, ap, slots, who);
    }
    let fail = |what: &CStr| {
        log_once(what, who);
        None
    };
    let mut n = 0;
    macro_rules! put {
        ($v:expr) => {{
            let v = $v;
            if n >= slots.len() {
                return fail(c"too many printf arguments:");
            }
            slots[n] = v;
            n += 1;
        }};
    }
    let mut i = 0;
    while i < f.len() {
        if f[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if at(f, i) == b'%' {
            i += 1;
            continue;
        }
        skip_while(f, &mut i, is_flag);
        if at(f, i) == b'*' {
            put!(take32(&mut ap) as i32 as i64 as u64);
            i += 1;
        } else {
            skip_while(f, &mut i, |c| c.is_ascii_digit());
            if at(f, i) == b'$' {
                return fail(c"positional printf arguments mixed with sequential ones are not supported:");
            }
        }
        if at(f, i) == b'.' {
            i += 1;
            if at(f, i) == b'*' {
                put!(take32(&mut ap) as i32 as i64 as u64);
                i += 1;
            } else {
                skip_while(f, &mut i, |c| c.is_ascii_digit());
            }
        }
        let len = length(f, &mut i);
        match at(f, i) {
            b'd' | b'i' => {
                if len == 4 {
                    put!(take64(&mut ap));
                } else {
                    put!(take32(&mut ap) as i32 as i64 as u64);
                }
            }
            b'u' | b'o' | b'x' | b'X' | b'c' | b'C' => {
                if len == 4 {
                    put!(take64(&mut ap));
                } else {
                    put!(take32(&mut ap).into());
                }
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                if len == 6 {
                    let d = x87_ext_to_double(ap);
                    ap += 12;
                    put!(d.to_bits());
                } else {
                    put!(take64(&mut ap));
                }
            }
            // SAFETY: the guest's string argument.
            b's' | b'S' => put!(unsafe { crate::m32_handle::m32_host(take32(&mut ap)) as u64 }),
            // SAFETY: the guest's object argument.
            b'@' => put!(unsafe { crate::m32_objc::m32_objc_to_host(take32(&mut ap)) as u64 }),
            // the guest's own address is what it wants printed
            b'p' => put!(take32(&mut ap).into()),
            b'n' => {
                if (3..=5).contains(&len) {
                    return fail(c"%ln and wider are not supported:");
                }
                put!(m32_h(take32(&mut ap)) as u64);
            }
            _ => return fail(c"unknown printf conversion:"),
        }
        i += 1;
    }
    Some(n)
}

/// Port of C `m32_printf_slots` (src/m32_stdio.c:207): the number of slots written, or -1 when the format uses
/// something this does not handle (logged).
///
/// # Safety
///
/// `fmt` null or a C string, `slots` writable for `max`, `who` a C string.
pub unsafe fn m32_printf_slots(fmt: *const c_char, ap: u32, slots: *mut u64, max: i32, who: *const c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let f = if fmt.is_null() { &[][..] } else { cstr_bytes(fmt) };
        let out = core::slice::from_raw_parts_mut(slots, max.max(0) as usize);
        printf_slots(f, ap, out, cstr_bytes(who)).map_or(-1, |n| n as i32)
    }
}

/// The host functions taking a va_list, which on Apple's arm64 is a pointer to the slots.
mod host {
    use core::ffi::{c_char, c_int, c_void};

    unsafe extern "C" {
        pub fn vprintf(fmt: *const c_char, ap: *const u64) -> c_int;
        pub fn vfprintf(f: *mut c_void, fmt: *const c_char, ap: *const u64) -> c_int;
        pub fn vdprintf(fd: c_int, fmt: *const c_char, ap: *const u64) -> c_int;
        pub fn vsprintf(d: *mut c_char, fmt: *const c_char, ap: *const u64) -> c_int;
        pub fn vsnprintf(d: *mut c_char, n: usize, fmt: *const c_char, ap: *const u64) -> c_int;
        pub fn vasprintf(out: *mut *mut c_char, fmt: *const c_char, ap: *const u64) -> c_int;
        pub fn vsyslog(priority: c_int, fmt: *const c_char, ap: *const u64);
        pub fn vsscanf(s: *const c_char, fmt: *const c_char, ap: *const u64) -> c_int;
        pub fn vfscanf(f: *mut c_void, fmt: *const c_char, ap: *const u64) -> c_int;
        pub fn vswscanf(s: *const i32, fmt: *const i32, ap: *const u64) -> c_int;
        pub fn vswprintf(d: *mut i32, n: usize, fmt: *const i32, ap: *const u64) -> c_int;
        pub fn wcsrtombs(d: *mut c_char, src: *mut *const i32, n: usize, ps: *mut c_void) -> usize;
        pub fn wcsnrtombs(d: *mut c_char, src: *mut *const i32, nms: usize, n: usize, ps: *mut c_void) -> usize;
        pub fn mbsrtowcs(d: *mut i32, src: *mut *const c_char, n: usize, ps: *mut c_void) -> usize;
        pub fn mbsnrtowcs(d: *mut i32, src: *mut *const c_char, nms: usize, n: usize, ps: *mut c_void) -> usize;
        pub static __stdinp: *mut c_void;
        pub fn getc(f: *mut c_void) -> c_int;
    }
}

/// The host address of guest pointer `g`, null for 0.
fn hptr<T>(g: u32) -> *mut T {
    if g == 0 { core::ptr::null_mut() } else { m32_h(g).cast() }
}

/// Returns `v` with errno saved.
///
/// # Safety
///
/// `cpu` at the call.
pub(crate) unsafe fn ret(cpu: *mut Cpu, v: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        m32_save_errno(cpu);
        m32_ret(cpu, v, 0, 0);
    }
    STEP_OK as i32
}

/// The words of a variadic list: a v-form's va_list is argument `vi`, else the arguments follow the first `fixed`.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn va_start(cpu: *const Cpu, vi: Option<i32>, fixed: u32) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        match vi {
            Some(vi) => m32_arg(cpu, vi),
            None => (*cpu).gpr[RSP as usize] as u32 + 4 + 4 * fixed,
        }
    }
}

/// The format at argument `fi` and the slots its variadic arguments make.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn fmt_args(
    cpu: *const Cpu,
    fi: i32,
    vi: Option<i32>,
    who: &str,
) -> Option<(*const c_char, [u64; M32_MAX_SLOTS])> {
    // SAFETY: per the contract.
    unsafe {
        let f = m32_arg(cpu, fi);
        if f == 0 {
            return None;
        }
        let ap = va_start(cpu, vi, fi as u32 + 1);
        let mut slots = [0; M32_MAX_SLOTS];
        printf_slots(m32_str(f), ap, &mut slots, who.as_bytes())?;
        Some((m32_h(f).cast(), slots))
    }
}

/// Runs a printf-family call on the gathered slots.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn printing(
    cpu: *mut Cpu,
    fi: i32,
    vi: Option<i32>,
    who: &str,
    call: impl FnOnce(*const c_char, *const u64) -> c_int,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        match fmt_args(cpu, fi, vi, who) {
            Some((fmt, slots)) => {
                let r = call(fmt, slots.as_ptr());
                ret(cpu, r as u32)
            }
            None => ret(cpu, u32::MAX),
        }
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn asprintf_common(cpu: *mut Cpu, vi: Option<i32>) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let Some((fmt, slots)) = fmt_args(cpu, 1, vi, "asprintf") else {
            return ret(cpu, u32::MAX);
        };
        let mut out = core::ptr::null_mut();
        let r = host::vasprintf(&mut out, fmt, slots.as_ptr());
        let g = if r >= 0 {
            crate::m32_mem::m32_strdup_host(out)
        } else {
            0
        };
        libc::free(out.cast());
        m32_wr(m32_arg(cpu, 0), g);
        ret(cpu, if g != 0 { r as u32 } else { u32::MAX })
    }
}

// ---- scanf ----

struct ScanBack {
    guest: u32,
    /// Narrow to 32 bits, or store a long double.
    long_double: bool,
    /// The host's cell, its address stable.
    cell: Box<u64>,
}

fn scan_slots(f: &[u8], mut ap: u32, who: &[u8]) -> Option<([u64; M32_MAX_SLOTS], Vec<ScanBack>)> {
    let mut slots = [0; M32_MAX_SLOTS];
    let mut back: Vec<ScanBack> = Vec::new();
    let mut n = 0;
    let mut i = 0;
    while i < f.len() {
        if f[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if at(f, i) == b'%' {
            i += 1;
            continue;
        }
        let suppress = at(f, i) == b'*';
        if suppress {
            i += 1;
        }
        skip_while(f, &mut i, |c| c.is_ascii_digit());
        let len = length(f, &mut i);
        let c = at(f, i);
        if c == b'[' {
            i += 1;
            if at(f, i) == b'^' {
                i += 1;
            }
            if at(f, i) == b']' {
                i += 1;
            }
            skip_while(f, &mut i, |c| c != b']');
        }
        i += 1;
        if suppress {
            continue;
        }
        if n >= M32_MAX_SLOTS || back.len() >= M32_MAX_SLOTS {
            log_once(c"too many scanf arguments:", who);
            return None;
        }
        let g = take32(&mut ap);
        let mut narrow = None; // Some(long double)
        if b"dioxXun".contains(&c) {
            if len == 3 || len == 5 {
                narrow = Some(false);
            }
        } else if c == b'p' {
            narrow = Some(false);
        } else if b"eEfFgGaA".contains(&c) && len == 6 {
            narrow = Some(true);
        } else if !b"eEfFgGaAscSC[".contains(&c) {
            log_once(c"unknown scanf conversion:", who);
            return None;
        }
        slots[n] = match narrow {
            Some(long_double) => {
                let mut cell = Box::new(0u64);
                let p = (&raw mut *cell) as u64;
                back.push(ScanBack {
                    guest: g,
                    long_double,
                    cell,
                });
                p
            }
            None => hptr::<u8>(g) as u64,
        };
        n += 1;
    }
    Some((slots, back))
}

fn scan_back(back: &[ScanBack]) {
    for b in back {
        // SAFETY: the host wrote the cell through the pointer it was given.
        let cell = unsafe { core::ptr::read_volatile(&*b.cell) };
        if !b.long_double {
            m32_wr(b.guest, cell as u32);
            continue;
        }
        // long double scanned as a host double: store it as an 80-bit extended, built by hand
        let d = f64::from_bits(cell);
        let mut ext = [0u8; 10];
        if d != 0.0 {
            let mut e = 0;
            let m = frexp(d.abs(), &mut e);
            let mant = ldexp(m, 64) as u64;
            let se = (e - 1 + 16383) as u16 | if d < 0.0 { 0x8000 } else { 0 };
            ext[..8].copy_from_slice(&mant.to_le_bytes());
            ext[8..].copy_from_slice(&se.to_le_bytes());
        }
        // SAFETY: the guest's long double.
        unsafe { core::ptr::copy_nonoverlapping(ext.as_ptr(), m32_h(b.guest).cast(), ext.len()) };
    }
}

/// Runs a scanf-family call whose format is the guest string `f`.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn scanning(cpu: *mut Cpu, f: &[u8], ap: u32, who: &str, call: impl FnOnce(*const u64) -> c_int) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let Some((slots, back)) = scan_slots(f, ap, who.as_bytes()) else {
            return ret(cpu, u32::MAX);
        };
        let r = call(slots.as_ptr());
        scan_back(&back);
        ret(cpu, r as u32)
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn scan_common(
    cpu: *mut Cpu,
    fi: i32,
    vi: Option<i32>,
    who: &str,
    call: impl FnOnce(*const c_char, *const u64) -> c_int,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let f = m32_arg(cpu, fi);
        if f == 0 {
            return ret(cpu, u32::MAX);
        }
        let ap = va_start(cpu, vi, fi as u32 + 1);
        let fmt = m32_h(f).cast::<c_char>();
        scanning(cpu, m32_str(f), ap, who, |slots| call(fmt, slots))
    }
}

/// The wide families: wchar_t is 4 bytes for both, and the conversions are ASCII, so only the walk over the format
/// needs a narrow copy; `None` for a format too long to walk.
///
/// # Safety
///
/// `f` 0 or a guest wide string.
unsafe fn wide_format(f: u32) -> Option<(*const i32, Vec<u8>)> {
    let wide = hptr::<i32>(f);
    if wide.is_null() {
        return None;
    }
    let mut fmt = Vec::new();
    // SAFETY: per the contract.
    unsafe {
        while fmt.len() < 511 {
            let c = wide.add(fmt.len()).read_unaligned();
            if c == 0 {
                return Some((wide, fmt));
            }
            fmt.push(if (0..0x80).contains(&c) { c as u8 } else { b'?' });
        }
        (wide.add(fmt.len()).read_unaligned() == 0).then_some((wide.cast_const(), fmt))
    }
}

/// swscanf(str, fmt, ...) and vswscanf(str, fmt, ap).
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn wscan_common(cpu: *mut Cpu, vi: Option<i32>, who: &str) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let s = m32_arg(cpu, 0);
        let Some((wfmt, fmt)) = wide_format(m32_arg(cpu, 1)).filter(|_| s != 0) else {
            return ret(cpu, u32::MAX);
        };
        let ap = va_start(cpu, vi, 2);
        scanning(cpu, &fmt, ap, who, |slots| host::vswscanf(m32_h(s).cast(), wfmt, slots))
    }
}

/// swprintf(dst, maxlen, fmt, ...) and vswprintf(dst, maxlen, fmt, ap).
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn wprint_common(cpu: *mut Cpu, vi: Option<i32>, who: &str) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let d = m32_arg(cpu, 0);
        let Some((wfmt, fmt)) = wide_format(m32_arg(cpu, 2)) else {
            return ret(cpu, u32::MAX);
        };
        let ap = va_start(cpu, vi, 3);
        let mut slots = [0; M32_MAX_SLOTS];
        if printf_slots(&fmt, ap, &mut slots, who.as_bytes()).is_none() {
            return ret(cpu, u32::MAX);
        }
        let r = host::vswprintf(hptr(d), m32_arg(cpu, 1) as usize, wfmt, slots.as_ptr());
        ret(cpu, r as u32)
    }
}

// ---- the heap's entry points and malloc zones ----
// Until the program registers a malloc zone of its own, malloc and friends are m32's dlmalloc heap.  A game that brings
// tcmalloc (Batman: Arkham Asylum) registers its zone and swaps it in as the default, as on macOS; from then on malloc,
// calloc, valloc and realloc run the guest zone's own functions: the trap jumps to a small i386 thunk that calls
// zone->fn(zone, args...) on the caller's frame.  free, realloc and malloc_size go by who owns the pointer, the way
// malloc_zone_from_ptr does: m32's heap (strdup, early allocations) or the guest zone.
// i386 malloc_zone_t: size @8, malloc @12, calloc @16, valloc @20, free @24, realloc @28, version @52, memalign @56.

/// What malloc_default_zone and malloc_create_zone answer.
static G_ZONE_CELL: AtomicU32 = AtomicU32::new(0);
/// The guest's registered zone, 0 until one is registered.
static G_GZONE: AtomicU32 = AtomicU32::new(0);
/// Per zone-function offset: a thunk calling zone->fn(zone, a0, a1, a2).
static G_THUNK: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
static G_PM_THUNK: AtomicU32 = AtomicU32::new(0);

fn gzone() -> u32 {
    G_GZONE.load(Acquire)
}

fn the_zone() -> u32 {
    let mut z = G_ZONE_CELL.load(Acquire);
    if z == 0 {
        z = m32_static_alloc(128, 16);
        G_ZONE_CELL.store(z, Release);
    }
    z
}

fn is_ours(p: u32) -> bool {
    m32_msize(p) != 0
}

/// Copies i386 code where it can run.
fn static_code(code: &[u8]) -> u32 {
    let g = crate::m32_mem::m32_static_code(code.len() as u32);
    // SAFETY: the block holds the code.
    unsafe { core::ptr::copy_nonoverlapping(code.as_ptr(), m32_h(g).cast(), code.len()) };
    g
}

/// push ebp; mov ebp,esp; and esp,-16; sub esp,16; copy three args; `[esp]`=zone; call `[zone+off]`; leave; ret
fn zone_thunk(off: u32) -> u32 {
    let cell = &G_THUNK[off as usize / 4];
    if cell.load(Acquire) != 0 {
        return cell.load(Acquire);
    }
    let mut code = vec![
        0x55, 0x89, 0xe5, 0x83, 0xe4, 0xf0, 0x83, 0xec, 0x10, 0x8b, 0x45, 0x08, 0x89, 0x44, 0x24, 0x04, 0x8b, 0x45,
        0x0c, 0x89, 0x44, 0x24, 0x08, 0x8b, 0x45, 0x10, 0x89, 0x44, 0x24, 0x0c,
    ];
    let (zone, slot) = (gzone(), gzone() + off);
    code.extend_from_slice(&[0xc7, 0x04, 0x24]); // mov [esp], zone
    code.extend_from_slice(&zone.to_le_bytes());
    code.push(0xa1); // mov eax, [slot]
    code.extend_from_slice(&slot.to_le_bytes());
    code.extend_from_slice(&[0xff, 0xd0]); // call eax
    code.extend_from_slice(&[0x89, 0xec, 0x5d, 0xc3]); // mov esp,ebp; pop ebp; ret
    let g = static_code(&code);
    cell.store(g, Release);
    g
}

/// posix_memalign(out, align, size) with a guest zone: zone->memalign(zone, align, size) stored through out, 0 or
/// ENOMEM, all in guest code.  It went through m32_call, a nested run loop with its signal-mask syscalls, which was ~7%
/// of Batman's render thread (UE3 allocates aligned all the time).
fn memalign_thunk() -> u32 {
    if G_PM_THUNK.load(Acquire) != 0 {
        return G_PM_THUNK.load(Acquire);
    }
    let (zone, slot) = (gzone(), gzone() + 56);
    let mut c = vec![
        0x8b, 0x44, 0x24, 0x08, // mov eax, [esp+8] (align)
        0x83, 0xf8, 0x04, 0x72, 0x07, // cmp eax, 4; jb einval
        0x8d, 0x48, 0xff, 0x85, 0xc8, 0x74, 0x06, // lea ecx,[eax-1]; test eax,ecx; jz ok
        0xb8, 22, 0, 0, 0, 0xc3, // einval: mov eax, EINVAL; ret
        0x55, 0x89, 0xe5, 0x83, 0xe4, 0xf0, 0x83, 0xec, 0x10, // ok: frame, 16-aligned
        0x8b, 0x45, 0x0c, 0x89, 0x44, 0x24, 0x04, // [esp+4] = align
        0x8b, 0x45, 0x10, 0x89, 0x44, 0x24, 0x08, // [esp+8] = size
    ];
    c.extend_from_slice(&[0xc7, 0x04, 0x24]); // mov [esp], zone
    c.extend_from_slice(&zone.to_le_bytes());
    c.push(0xa1); // mov eax, [zone+56]
    c.extend_from_slice(&slot.to_le_bytes());
    c.extend_from_slice(&[
        0xff, 0xd0, // call eax
        0x8b, 0x4d, 0x08, // mov ecx, [ebp+8]
        0x85, 0xc0, // test eax, eax
        0x74, 0x08, // jz fail
        0x89, 0x01, // mov [ecx], eax
        0x31, 0xc0, // xor eax, eax
        0x89, 0xec, 0x5d, 0xc3, // leave; ret
        0xb8, 12, 0, 0, 0, // fail: mov eax, ENOMEM
        0x89, 0xec, 0x5d, 0xc3, // leave; ret
    ]);
    let g = static_code(&c);
    G_PM_THUNK.store(g, Release);
    g
}

fn zone_memalign_ok() -> bool {
    let z = gzone();
    z != 0 && m32_rd(z + 52) >= 5 && m32_rd(z + 56) != 0
}

/// Continue in the guest zone's function: the trapped call's own frame becomes the thunk's.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn to_zone(cpu: *mut Cpu, off: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe { (*cpu).rip = zone_thunk(off).into() };
    STEP_OK as i32
}

/// malloc_zone_*(zone, ...) with a guest zone: its own function, on this very frame.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn zone_call(cpu: *mut Cpu, off: u32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let z = m32_arg(cpu, 0);
        (*cpu).rip = m32_rd(z + off).into();
    }
    STEP_OK as i32
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn guest_zone_arg(cpu: *const Cpu) -> bool {
    // SAFETY: per the contract.
    let z = unsafe { m32_arg(cpu, 0) };
    z != 0 && z != the_zone() && z == gzone()
}

/// The guest's FILE for a host stream.  i386 code reads struct __sFILE's fields inline: Valve's file system flocks
/// fp->_file (offset 14) of a file it opened for writing, and on a handle (fd 0) gave up with the file already
/// truncated.  The twin is an i386 __sFILE (88 bytes) aliased to the host stream with only _file kept current; the rest
/// reads 0, so the getc/putc macros fall through to __srget/__swbuf.  libc reuses closed FILEs, and their twins.
///
/// Port of C `m32_file` (src/m32_stdio.c:797).
///
/// # Safety
///
/// `host_file` an open host stream.
pub unsafe fn m32_file(host_file: *mut c_void) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let mut g = crate::m32_handle::m32_handle_twin_lookup(host_file);
        if g == 0 {
            g = m32_static_alloc(88, 4);
            crate::m32_handle::m32_alias(g, host_file);
        }
        m32_h(g + 14)
            .cast::<i16>()
            .write_unaligned(libc::fileno(host_file.cast()) as i16);
        g
    }
}

/// wcsrtombs(dst, &src, len, ps), mbsrtowcs and their n forms: src points at the guest's 4-byte pointer to the string,
/// which the call advances (or sets to NULL at the end).  The host gets a pointer of its own and the guest's is written
/// back from it.  mbstate_t is 128 bytes on both.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn src_conv(cpu: *mut Cpu, nform: bool, wide_src: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (dst, srcp) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let n = if nform { m32_arg(cpu, 2) as usize } else { 0 };
        let len = m32_arg(cpu, if nform { 3 } else { 2 }) as usize;
        let ps = hptr::<c_void>(m32_arg(cpu, if nform { 4 } else { 3 }));
        let src = if srcp != 0 { m32_rd(srcp) } else { 0 };
        let mut hsrc = hptr::<u8>(src).cast_const();
        let r = if wide_src {
            let from = (&raw mut hsrc).cast::<*const i32>();
            if nform {
                host::wcsnrtombs(hptr(dst), from, n, len, ps)
            } else {
                host::wcsrtombs(hptr(dst), from, len, ps)
            }
        } else {
            let from = (&raw mut hsrc).cast::<*const c_char>();
            if nform {
                host::mbsnrtowcs(hptr(dst), from, n, len, ps)
            } else {
                host::mbsrtowcs(hptr(dst), from, len, ps)
            }
        };
        // without a destination the call leaves src alone
        if srcp != 0 && dst != 0 {
            let moved = if hsrc.is_null() {
                0
            } else {
                src + (hsrc as usize - m32_h(src) as usize) as u32
            };
            m32_wr(srcp, moved);
        }
        ret(cpu, r as u32)
    }
}

m32_handlers! {
    fn sp_error(_vm, cpu) {
        m32_ret(cpu, errno_slot(), 0, 0);
        STEP_OK as i32
    }

    fn sp_printf(_vm, cpu) {
        printing(cpu, 0, None, "printf", |f, s| host::vprintf(f, s))
    }
    fn sp_vprintf(_vm, cpu) {
        printing(cpu, 0, Some(1), "vprintf", |f, s| host::vprintf(f, s))
    }
    fn sp_fprintf(_vm, cpu) {
        let out = crate::m32_handle::m32_host(m32_arg(cpu, 0));
        printing(cpu, 1, None, "fprintf", |f, s| host::vfprintf(out, f, s))
    }
    fn sp_vfprintf(_vm, cpu) {
        let out = crate::m32_handle::m32_host(m32_arg(cpu, 0));
        printing(cpu, 1, Some(2), "vfprintf", |f, s| host::vfprintf(out, f, s))
    }
    fn sp_dprintf(_vm, cpu) {
        let fd = m32_arg(cpu, 0) as c_int;
        printing(cpu, 1, None, "dprintf", |f, s| host::vdprintf(fd, f, s))
    }
    fn sp_sprintf(_vm, cpu) {
        let d = m32_h(m32_arg(cpu, 0)).cast();
        printing(cpu, 1, None, "sprintf", |f, s| host::vsprintf(d, f, s))
    }
    fn sp_vsprintf(_vm, cpu) {
        let d = m32_h(m32_arg(cpu, 0)).cast();
        printing(cpu, 1, Some(2), "vsprintf", |f, s| host::vsprintf(d, f, s))
    }
    fn sp_snprintf(_vm, cpu) {
        let (d, size) = (m32_arg(cpu, 0), m32_arg(cpu, 1) as usize);
        printing(cpu, 2, None, "snprintf", |f, s| host::vsnprintf(hptr(d), size, f, s))
    }
    fn sp_vsnprintf(_vm, cpu) {
        let (d, size) = (m32_arg(cpu, 0), m32_arg(cpu, 1) as usize);
        printing(cpu, 2, Some(3), "vsnprintf", |f, s| host::vsnprintf(hptr(d), size, f, s))
    }
    // __sprintf_chk(dst, flag, dstlen, fmt, ...) and friends: the length is honored, the check was the guest's
    fn sp_sprintf_chk(_vm, cpu) {
        let (d, size) = (m32_h(m32_arg(cpu, 0)).cast(), m32_arg(cpu, 2) as usize);
        printing(cpu, 3, None, "__sprintf_chk", |f, s| host::vsnprintf(d, size, f, s))
    }
    fn sp_vsprintf_chk(_vm, cpu) {
        let (d, size) = (m32_h(m32_arg(cpu, 0)).cast(), m32_arg(cpu, 2) as usize);
        printing(cpu, 3, Some(4), "__vsprintf_chk", |f, s| host::vsnprintf(d, size, f, s))
    }
    // (dst, maxlen, flag, dstlen, fmt, ...)
    fn sp_snprintf_chk(_vm, cpu) {
        let (d, size) = (m32_arg(cpu, 0), m32_arg(cpu, 1) as usize);
        printing(cpu, 4, None, "__snprintf_chk", |f, s| host::vsnprintf(hptr(d), size, f, s))
    }
    fn sp_vsnprintf_chk(_vm, cpu) {
        let (d, size) = (m32_arg(cpu, 0), m32_arg(cpu, 1) as usize);
        printing(cpu, 4, Some(5), "__vsnprintf_chk", |f, s| host::vsnprintf(hptr(d), size, f, s))
    }
    fn sp_asprintf(_vm, cpu) {
        asprintf_common(cpu, None)
    }
    fn sp_vasprintf(_vm, cpu) {
        asprintf_common(cpu, Some(2))
    }
    fn sp_syslog(_vm, cpu) {
        if let Some((f, s)) = fmt_args(cpu, 1, None, "syslog") {
            host::vsyslog(m32_arg(cpu, 0) as c_int, f, s.as_ptr());
        }
        ret(cpu, 0)
    }

    fn sp_sscanf(_vm, cpu) {
        let src = m32_h(m32_arg(cpu, 0)).cast();
        scan_common(cpu, 1, None, "sscanf", |f, s| host::vsscanf(src, f, s))
    }
    fn sp_vsscanf(_vm, cpu) {
        let src = m32_h(m32_arg(cpu, 0)).cast();
        scan_common(cpu, 1, Some(2), "vsscanf", |f, s| host::vsscanf(src, f, s))
    }
    fn sp_fscanf(_vm, cpu) {
        let src = crate::m32_handle::m32_host(m32_arg(cpu, 0));
        scan_common(cpu, 1, None, "fscanf", |f, s| host::vfscanf(src, f, s))
    }
    fn sp_vfscanf(_vm, cpu) {
        let src = crate::m32_handle::m32_host(m32_arg(cpu, 0));
        scan_common(cpu, 1, Some(2), "vfscanf", |f, s| host::vfscanf(src, f, s))
    }
    fn sp_scanf(_vm, cpu) {
        scan_common(cpu, 0, None, "scanf", |f, s| host::vfscanf(host::__stdinp, f, s))
    }
    fn sp_vswscanf(_vm, cpu) {
        wscan_common(cpu, Some(2), "vswscanf")
    }
    fn sp_swscanf(_vm, cpu) {
        wscan_common(cpu, None, "swscanf")
    }
    fn sp_vswprintf(_vm, cpu) {
        wprint_common(cpu, Some(3), "vswprintf")
    }
    fn sp_swprintf(_vm, cpu) {
        wprint_common(cpu, None, "swprintf")
    }

    fn sp_malloc(_vm, cpu) {
        if gzone() != 0 {
            return to_zone(cpu, 12);
        }
        let p = m32_malloc(m32_arg(cpu, 0));
        ret(cpu, p)
    }
    fn sp_calloc(_vm, cpu) {
        if gzone() != 0 {
            return to_zone(cpu, 16);
        }
        let p = m32_calloc(m32_arg(cpu, 0), m32_arg(cpu, 1));
        ret(cpu, p)
    }
    // valloc: aligned to the page size the guest is told (m32_page_size): GLib's slice allocator takes a valloc'd page
    // and asserts it is aligned to sysconf(_SC_PAGESIZE), and when the two disagreed Wesnoth stopped there ("GSlice:
    // assertion failed: aligned_memory == (gpointer) addr")
    fn sp_valloc(_vm, cpu) {
        if gzone() != 0 {
            return to_zone(cpu, 20);
        }
        let p = m32_memalign(crate::m32_libsystem::m32_page_size(), m32_arg(cpu, 0));
        ret(cpu, p)
    }
    fn sp_free(_vm, cpu) {
        let p = m32_arg(cpu, 0);
        if gzone() != 0 && p != 0 && !is_ours(p) {
            return to_zone(cpu, 24);
        }
        m32_free(p);
        ret(cpu, 0)
    }
    fn sp_realloc(vm, cpu) {
        let (p, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if gzone() == 0 {
            let q = m32_realloc(p, n);
            return ret(cpu, q);
        }
        if p == 0 || !is_ours(p) {
            return to_zone(cpu, 28);
        }
        // an early m32 allocation grows into the guest zone
        let args = [gzone(), n];
        let none = core::ptr::null_mut();
        let f = m32_rd(gzone() + 12);
        let q = crate::m32_callback::m32_call(vm, f, args.as_ptr(), 2, none, core::ptr::null_mut());
        if q != 0 {
            let have = m32_msize(p);
            core::ptr::copy_nonoverlapping(m32_h(p).cast::<u8>(), m32_h(q).cast(), have.min(n) as usize);
            m32_free(p);
        }
        ret(cpu, q)
    }
    // ponytail: reallocf's free-on-failure is lost with a guest zone
    fn sp_reallocf(vm, cpu) {
        if gzone() != 0 {
            return sp_realloc(vm, cpu);
        }
        let g = m32_realloc(m32_arg(cpu, 0), m32_arg(cpu, 1));
        if g == 0 {
            m32_free(m32_arg(cpu, 0));
        }
        ret(cpu, g)
    }
    fn sp_posix_memalign(_vm, cpu) {
        let (align, size) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        if align < 4 || !align.is_power_of_two() {
            return ret(cpu, libc::EINVAL as u32);
        }
        if zone_memalign_ok() {
            (*cpu).rip = memalign_thunk().into();
            return STEP_OK as i32;
        }
        let g = m32_memalign(align, size);
        static CALLS: AtomicU64 = AtomicU64::new(0);
        static FAILS: AtomicU64 = AtomicU64::new(0);
        let log = cached!(bool, crate::util::getenv(c"OCERZ_M32LOG")
            .is_some_and(|v| v.to_bytes().windows(8).any(|w| w == b"memalign")));
        let calls = CALLS.fetch_add(1, Relaxed) + 1;
        if log && (g == 0 || calls.is_multiple_of(100_000)) {
            let fails = FAILS.load(Relaxed) + u64::from(g == 0);
            diag!("ocerz: m32: posix_memalign #{calls} align {align:#x} size {size:#x} -> {g:#x} (failed {fails})\n");
        }
        if g == 0 {
            FAILS.fetch_add(1, Relaxed);
            return ret(cpu, libc::ENOMEM as u32);
        }
        m32_wr(m32_arg(cpu, 0), g);
        ret(cpu, 0)
    }
    fn sp_malloc_size(_vm, cpu) {
        let p = m32_arg(cpu, 0);
        if gzone() != 0 && p != 0 && !is_ours(p) {
            return to_zone(cpu, 8);
        }
        ret(cpu, m32_msize(p))
    }
    fn sp_malloc_good_size(_vm, cpu) {
        ret(cpu, m32_arg(cpu, 0).wrapping_add(15) & !15)
    }
    fn sp_malloc_default_zone(_vm, cpu) {
        ret(cpu, the_zone())
    }
    fn sp_zone_register(_vm, cpu) {
        let z = m32_arg(cpu, 0);
        if z != 0 && z != the_zone() && gzone() == 0 {
            G_GZONE.store(z, Release);
            let name = m32_str(m32_rd(z + 36));
            let name = if name.is_empty() { &b"(unnamed)"[..] } else { &name[..name.len().min(63)] };
            log_once(c"the program registered its own malloc zone; malloc now runs it:", name);
            zone_thunk(12);
            zone_thunk(16);
            zone_thunk(20);
            if zone_memalign_ok() {
                memalign_thunk();
            }
        }
        ret(cpu, 0)
    }
    fn sp_zone_unregister(_vm, cpu) {
        if m32_arg(cpu, 0) == gzone() && gzone() != 0 {
            G_GZONE.store(0, Release);
            G_THUNK.iter().for_each(|t| t.store(0, Release));
            G_PM_THUNK.store(0, Release);
        }
        ret(cpu, 0)
    }
    fn sp_zone_malloc(_vm, cpu) {
        if guest_zone_arg(cpu) {
            return zone_call(cpu, 12);
        }
        let p = m32_malloc(m32_arg(cpu, 1));
        ret(cpu, p)
    }
    fn sp_zone_calloc(_vm, cpu) {
        if guest_zone_arg(cpu) {
            return zone_call(cpu, 16);
        }
        let p = m32_calloc(m32_arg(cpu, 1), m32_arg(cpu, 2));
        ret(cpu, p)
    }
    fn sp_zone_valloc(_vm, cpu) {
        if guest_zone_arg(cpu) {
            return zone_call(cpu, 20);
        }
        let p = m32_memalign(4096, m32_arg(cpu, 1));
        ret(cpu, p)
    }
    fn sp_zone_free(_vm, cpu) {
        let p = m32_arg(cpu, 1);
        // whatever zone was named, the pointer's owner frees it
        if p != 0 && !is_ours(p) && gzone() != 0 {
            m32_wr((*cpu).gpr[RSP as usize] as u32 + 4, gzone());
            return zone_call(cpu, 24);
        }
        m32_free(p);
        ret(cpu, 0)
    }
    fn sp_zone_realloc(_vm, cpu) {
        if guest_zone_arg(cpu) {
            return zone_call(cpu, 28);
        }
        let p = m32_realloc(m32_arg(cpu, 1), m32_arg(cpu, 2));
        ret(cpu, p)
    }
    fn sp_zone_memalign(_vm, cpu) {
        if guest_zone_arg(cpu) {
            return zone_call(cpu, 56);
        }
        let p = m32_memalign(m32_arg(cpu, 1), m32_arg(cpu, 2));
        ret(cpu, p)
    }
    fn sp_noop0(_vm, cpu) {
        ret(cpu, 0)
    }
    fn sp_zone_from_ptr(_vm, cpu) {
        let p = m32_arg(cpu, 0);
        let z = if p == 0 {
            0
        } else if is_ours(p) {
            the_zone()
        } else {
            gzone()
        };
        ret(cpu, z)
    }

    fn sp_strdup(_vm, cpu) {
        let s = m32_arg(cpu, 0);
        let g = if s != 0 { crate::m32_mem::m32_strdup_host(m32_h(s).cast()) } else { 0 };
        ret(cpu, g)
    }
    fn sp_strndup(_vm, cpu) {
        let (s, n) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        if s == 0 {
            return ret(cpu, 0);
        }
        let len = libc::strnlen(m32_h(s).cast(), n as usize);
        let g = m32_malloc(len as u32 + 1);
        if g != 0 {
            core::ptr::copy_nonoverlapping(m32_h(s).cast::<u8>(), m32_h(g).cast(), len);
            *m32_h(g).cast::<u8>().add(len) = 0;
        }
        ret(cpu, g)
    }
    fn sp_realpath(_vm, cpu) {
        let (p, out) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let mut buf = [0 as c_char; 1024];
        let r = if p != 0 { libc::realpath(m32_h(p).cast(), buf.as_mut_ptr()) } else { core::ptr::null_mut() };
        if r.is_null() {
            return ret(cpu, 0);
        }
        if out != 0 {
            libc::strcpy(m32_h(out).cast(), r);
            return ret(cpu, out);
        }
        let g = crate::m32_mem::m32_strdup_host(r);
        ret(cpu, g)
    }
    fn sp_getcwd(_vm, cpu) {
        let (out, size) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let mut buf = [0 as c_char; 1024];
        if libc::getcwd(buf.as_mut_ptr(), buf.len()).is_null() {
            return ret(cpu, 0);
        }
        if out == 0 {
            let g = crate::m32_mem::m32_strdup_host(buf.as_ptr());
            return ret(cpu, g);
        }
        if cstr_bytes(buf.as_ptr()).len() + 1 > size as usize {
            set_errno(libc::ERANGE);
            return ret(cpu, 0);
        }
        libc::strcpy(m32_h(out).cast(), buf.as_ptr());
        ret(cpu, out)
    }

    // __srget(fp): the guest twin's _r stays 0 or less, so i386's getc and getc_unlocked macros call it for every
    // character, and libc's __srget refills the buffer first: each call answered the first character of the next 4 KB
    // and dropped the rest.  Pango read its config files that way and parsed none of them (Wesnoth: "pango.aliases:1:
    // Line is not of the form KEY=VALUE").  It is the next character of the host's stream, getc.
    fn sp_srget(_vm, cpu) {
        let f = crate::m32_handle::m32_host(m32_arg(cpu, 0));
        let c = if f.is_null() { libc::EOF } else { host::getc(f) };
        ret(cpu, c as u32)
    }
}

/// errno, printf and scanf, the heap and a few string functions.
pub static M32_STDIO_SPECIALS: &[crate::m32::M32SpecialEntry] = m32_table! {
    c"___error" => sp_error,
    c"___srget" => sp_srget,
    c"_wcsrtombs" => sp_wcsrtombs,
    c"_wcsnrtombs" => sp_wcsnrtombs,
    c"_mbsrtowcs" => sp_mbsrtowcs,
    c"_mbsnrtowcs" => sp_mbsnrtowcs,
    c"_printf" => sp_printf,
    c"_vprintf" => sp_vprintf,
    c"_fprintf" => sp_fprintf,
    c"_vfprintf" => sp_vfprintf,
    c"_dprintf" => sp_dprintf,
    c"_sprintf" => sp_sprintf,
    c"_vsprintf" => sp_vsprintf,
    c"_snprintf" => sp_snprintf,
    c"_vsnprintf" => sp_vsnprintf,
    c"___sprintf_chk" => sp_sprintf_chk,
    c"___vsprintf_chk" => sp_vsprintf_chk,
    c"___snprintf_chk" => sp_snprintf_chk,
    c"___vsnprintf_chk" => sp_vsnprintf_chk,
    c"_asprintf" => sp_asprintf,
    c"_vasprintf" => sp_vasprintf,
    c"_syslog" => sp_syslog,
    c"_sscanf" => sp_sscanf,
    c"_vsscanf" => sp_vsscanf,
    c"_fscanf" => sp_fscanf,
    c"_vfscanf" => sp_vfscanf,
    c"_scanf" => sp_scanf,
    c"_vswscanf" => sp_vswscanf,
    c"_swscanf" => sp_swscanf,
    c"_swprintf" => sp_swprintf,
    c"_vswprintf" => sp_vswprintf,
    c"_malloc" => sp_malloc,
    c"_calloc" => sp_calloc,
    c"_realloc" => sp_realloc,
    c"_reallocf" => sp_reallocf,
    c"_free" => sp_free,
    c"_valloc" => sp_valloc,
    c"_posix_memalign" => sp_posix_memalign,
    c"_malloc_size" => sp_malloc_size,
    c"_malloc_good_size" => sp_malloc_good_size,
    c"_malloc_default_zone" => sp_malloc_default_zone,
    c"_malloc_default_purgeable_zone" => sp_malloc_default_zone,
    c"_malloc_create_zone" => sp_malloc_default_zone,
    c"_malloc_zone_malloc" => sp_zone_malloc,
    c"_malloc_zone_calloc" => sp_zone_calloc,
    c"_malloc_zone_realloc" => sp_zone_realloc,
    c"_malloc_zone_free" => sp_zone_free,
    c"_malloc_zone_memalign" => sp_zone_memalign,
    c"_malloc_zone_valloc" => sp_zone_valloc,
    c"_malloc_set_zone_name" => sp_noop0,
    c"_malloc_zone_register" => sp_zone_register,
    c"_malloc_zone_unregister" => sp_zone_unregister,
    c"_malloc_destroy_zone" => sp_noop0,
    c"_malloc_zone_from_ptr" => sp_zone_from_ptr,
    c"_strdup" => sp_strdup,
    c"_strndup" => sp_strndup,
    c"_realpath" => sp_realpath,
    c"_getcwd" => sp_getcwd,
};

m32_handlers! {
    fn sp_wcsrtombs(_vm, cpu) {
        src_conv(cpu, false, true)
    }
    fn sp_wcsnrtombs(_vm, cpu) {
        src_conv(cpu, true, true)
    }
    fn sp_mbsrtowcs(_vm, cpu) {
        src_conv(cpu, false, false)
    }
    fn sp_mbsnrtowcs(_vm, cpu) {
        src_conv(cpu, true, false)
    }
}
