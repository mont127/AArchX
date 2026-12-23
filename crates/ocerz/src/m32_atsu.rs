//! ATS fonts and ATSUI text for i386 guests (include/ocerz/m32.h), on CoreText.  Left 4 Dead 2's vgui finds and
//! activates its fonts, lays out and draws each glyph into a bitmap context and measures glyphs with them.  On today's
//! macOS both are shells: ATSUI rejects every font (kATSUInvalidFontErr) and ATS traps on purpose in
//! Crash__Please_File_a_Radar_against_ATS..., and the SDK declares none of ATSUI's functions any more.  These specials
//! keep the calls' contracts (Apple's documented signatures, the i386 structure layouts measured with clang -arch i386)
//! and do the work with CoreText:
//!
//!   fonts     activated from memory or a file with CTFontManagerRegisterGraphicsFont, found by PostScript, full or
//!             family name; an ATSFontRef (and ATSUFontID, the same value) is 0x10000 + an index into g_fonts
//!   metrics   ATSFontMetrics in em units, as ATS gave them
//!   styles    font, size, bold, italic, underline and RGBA color; layouts keep the guest's text, runs, CGContext
//!   drawing   ATSUDrawText draws the line with its baseline at (x, y) in the layout's CGContext
//!   records   ATSLayoutRecords (14 bytes on i386, packed to 2) for the glyphs and a terminator, in guest memory
//!   glyphs    ideal and screen metrics from CoreText's advances and bounding boxes
//!
//!   families  QuickDraw's and the Font Manager's font families: 0 and 1, the system and application fonts, are
//!             Lucida Grande, the classic IDs (Geneva 3, Monaco 4, Times 20, Helvetica 21, Courier 22 and
//!             the rest) their families, and any other family a program names gets an ID from 1024; an FMFont is the
//!             ATSFontRef above.  Theme fonts are the system font at Aqua's sizes.
//!
//! ponytail: the ATSUI covered is what Source's COSXFont uses; other attribute tags are accepted and ignored, other
//! direct-access selectors refused.  CoreText's layout is not ATSUI's to the pixel.

use crate::cpu::Cpu;
use crate::m32::{M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_bridge::m32_log_once;
use crate::m32_handle::{m32_handle, m32_host};
use crate::m32_mem::{m32_free, m32_malloc, m32_static_alloc};
use crate::m32_qd::{CgPoint, CgRect, CgSize};
use crate::types::diag_write;
use crate::util::fn_ptr;
use crate::{diag, host_api, m32_handlers, m32_table};
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

type P = *mut c_void;

const NO_ERR: u32 = 0;
const PARAM_ERR: u32 = -50i32 as u32;
const FNF_ERR: u32 = -43i32 as u32;
const INVALID_FONT: u32 = -8796i32 as u32;
const INVALID_LAYOUT: u32 = -8790i32 as u32;
const FONT_BASE: u32 = 0x10000;
const FAMILY_BASE: i32 = 1024;
const INVALID_FAMILY: i32 = -1;
const FM_INVALID_FAMILY_ERR: u32 = -985i32 as u32;
const FM_INVALID_FONT_ERR: u32 = -986i32 as u32;
const MAC_ROMAN: u32 = 0;
const CASE_INSENSITIVE: u64 = 1;
const TRAIT_ITALIC: u32 = 1;
const TRAIT_BOLD: u32 = 2;
const HORIZONTAL: u32 = 1;
/// kATSUFromTextBeginning and kATSUToTextEnd.
const WHOLE: u32 = 0xffff_ffff;

#[repr(C)]
#[derive(Clone, Copy)]
struct CfRange {
    location: i64,
    length: i64,
}

fn range(location: i64, length: i64) -> CfRange {
    CfRange { location, length }
}

#[repr(C)]
struct CgAffine([f64; 6]);

const IDENTITY: CgAffine = CgAffine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- the host functions, looked up once (ocerz links no frameworks) ----

host_api! {
    struct Cf {
        string_pascal: c"CFStringCreateWithPascalString" = fn(P, *const c_void, u32) -> P;
        get_pascal: c"CFStringGetPascalString" = fn(P, *mut c_void, i64, u32) -> u8;
        string_c: c"CFStringCreateWithCString" = fn(P, *const c_char, u32) -> P;
        data_length: c"CFDataGetLength" = fn(P) -> i64;
        data_bytes: c"CFDataGetBytePtr" = fn(P) -> *const u8;
        string_chars: c"CFStringCreateWithCharacters" = fn(P, *const u16, i64) -> P;
        compare: c"CFStringCompare" = fn(P, P, u64) -> i64;
        release: c"CFRelease" = fn(P);
        data: c"CFDataCreate" = fn(P, *const u8, i64) -> P;
        attributed: c"CFAttributedStringCreateMutable" = fn(P, i64) -> P;
        replace: c"CFAttributedStringReplaceString" = fn(P, CfRange, P);
        set_attribute: c"CFAttributedStringSetAttribute" = fn(P, CfRange, P, P);
        array_count: c"CFArrayGetCount" = fn(P) -> i64;
        array_at: c"CFArrayGetValueAtIndex" = fn(P, i64) -> P;
        number: c"CFNumberCreate" = fn(P, i64, *const c_void) -> P;
    }
}

host_api! {
    struct Cg {
        provider: c"CGDataProviderCreateWithCFData" = fn(P) -> P;
        provider_release: c"CGDataProviderRelease" = fn(P);
        font: c"CGFontCreateWithDataProvider" = fn(P) -> P;
        postscript_name: c"CGFontCopyPostScriptName" = fn(P) -> P;
        font_release: c"CGFontRelease" = fn(P);
        color: c"CGColorCreateSRGB" = fn(f64, f64, f64, f64) -> P;
        color_release: c"CGColorRelease" = fn(P);
        save: c"CGContextSaveGState" = fn(P);
        restore: c"CGContextRestoreGState" = fn(P);
        text_matrix: c"CGContextSetTextMatrix" = fn(P, CgAffine);
        text_position: c"CGContextSetTextPosition" = fn(P, f64, f64);
        font_ascent: c"CGFontGetAscent" = fn(P) -> i32;
        font_descent: c"CGFontGetDescent" = fn(P) -> i32;
        font_leading: c"CGFontGetLeading" = fn(P) -> i32;
    }
}

host_api! {
    struct Ct {
        ui_font: c"CTFontCreateUIFontForLanguage" = fn(u32, f64, P) -> P;
        traits: c"CTFontGetSymbolicTraits" = fn(P) -> u32;
        table: c"CTFontCopyTable" = fn(P, u32, u32) -> P;
        register: c"CTFontManagerRegisterGraphicsFont" = fn(P, *mut P) -> u8;
        font: c"CTFontCreateWithName" = fn(P, f64, *const CgAffine) -> P;
        with_traits: c"CTFontCreateCopyWithSymbolicTraits" = fn(P, f64, *const CgAffine, u32, u32) -> P;
        postscript_name: c"CTFontCopyPostScriptName" = fn(P) -> P;
        full_name: c"CTFontCopyFullName" = fn(P) -> P;
        family_name: c"CTFontCopyFamilyName" = fn(P) -> P;
        ascent: c"CTFontGetAscent" = fn(P) -> f64;
        descent: c"CTFontGetDescent" = fn(P) -> f64;
        leading: c"CTFontGetLeading" = fn(P) -> f64;
        cap_height: c"CTFontGetCapHeight" = fn(P) -> f64;
        x_height: c"CTFontGetXHeight" = fn(P) -> f64;
        slant: c"CTFontGetSlantAngle" = fn(P) -> f64;
        underline_position: c"CTFontGetUnderlinePosition" = fn(P) -> f64;
        underline_thickness: c"CTFontGetUnderlineThickness" = fn(P) -> f64;
        bounding_box: c"CTFontGetBoundingBox" = fn(P) -> CgRect;
        glyphs: c"CTFontGetGlyphsForCharacters" = fn(P, *const u16, *mut u16, i64) -> u8;
        advances: c"CTFontGetAdvancesForGlyphs" = fn(P, u32, *const u16, *mut CgSize, i64) -> f64;
        rects: c"CTFontGetBoundingRectsForGlyphs" = fn(P, u32, *const u16, *mut CgRect, i64) -> CgRect;
        line: c"CTLineCreateWithAttributedString" = fn(P) -> P;
        line_draw: c"CTLineDraw" = fn(P, P);
        line_runs: c"CTLineGetGlyphRuns" = fn(P) -> P;
        line_bounds: c"CTLineGetTypographicBounds" = fn(P, *mut f64, *mut f64, *mut f64) -> f64;
        run_count: c"CTRunGetGlyphCount" = fn(P) -> i64;
        run_glyphs: c"CTRunGetGlyphs" = fn(P, CfRange, *mut u16);
        run_positions: c"CTRunGetPositions" = fn(P, CfRange, *mut CgPoint);
        run_indices: c"CTRunGetStringIndices" = fn(P, CfRange, *mut i64);
        graphics_font: c"CTFontCreateWithGraphicsFont" = fn(P, f64, *const CgAffine, P) -> P;
        glyph_path: c"CTFontCreatePathForGlyph" = fn(P, u16, *const CgAffine) -> P;
    }
}

struct Host {
    cf: Cf,
    cg: Cg,
    ct: Ct,
    /// The attribute names: font, foreground color and underline style.
    font_attr: P,
    color_attr: P,
    underline_attr: P,
}

// SAFETY: the attribute names are constant CFStrings.
unsafe impl Send for Host {}
// SAFETY: as above.
unsafe impl Sync for Host {}

static HOST: LazyLock<Option<Host>> = LazyLock::new(|| {
    // SAFETY: C strings; the libraries stay loaded.
    let open = |path: &CStr| unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
    let ct = open(c"/System/Library/Frameworks/CoreText.framework/CoreText");
    let cg = open(c"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics");
    let cf = open(c"/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation");
    let load = || {
        if [ct, cg, cf].iter().any(|h| h.is_null()) {
            return None;
        }
        // SAFETY: each is a CFStringRef constant.
        let attr = |name: &CStr| unsafe { libc::dlsym(ct, name.as_ptr()).cast::<P>().as_ref().copied() };
        Some(Host {
            cf: Cf::load(cf)?,
            cg: Cg::load(cg)?,
            ct: Ct::load(ct)?,
            font_attr: attr(c"kCTFontAttributeName")?,
            color_attr: attr(c"kCTForegroundColorAttributeName")?,
            underline_attr: attr(c"kCTUnderlineStyleAttributeName")?,
        })
    };
    let host = load();
    if host.is_none() {
        diag!("ocerz: m32: CoreText is missing a function the ATSUI stand-in needs");
    }
    host
});

fn host() -> Option<&'static Host> {
    HOST.as_ref()
}

fn release(cf: P) {
    if let Some(h) = host()
        && !cf.is_null()
    {
        // SAFETY: an object this module created or copied.
        unsafe { (h.cf.release)(cf) };
    }
}

/// An owned CF object, released when dropped.
struct Cfo(P);

impl Drop for Cfo {
    fn drop(&mut self) {
        release(self.0);
    }
}

impl Cfo {
    fn some(p: P) -> Option<Self> {
        (!p.is_null()).then(|| Self(p))
    }

    fn into_raw(self) -> P {
        std::mem::ManuallyDrop::new(self).0
    }
}

fn equal(h: &Host, a: P, b: P, options: u64) -> bool {
    // SAFETY: two CFStrings.
    unsafe { (h.cf.compare)(a, b, options) == 0 }
}

// ---- fonts: PostScript names, by ATSFontRef ----

static FONTS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// The ATSFontRef of a PostScript name, which it takes over.
fn font_id(h: &Host, ps: P) -> u32 {
    let Some(ps) = Cfo::some(ps) else { return 0 };
    let mut fonts = lock(&FONTS);
    let i = fonts
        .iter()
        .position(|&f| equal(h, f as P, ps.0, 0))
        .unwrap_or_else(|| {
            if fonts.len() < 512 {
                fonts.push(ps.into_raw() as usize);
                fonts.len() - 1
            } else {
                512
            }
        });
    if i < 512 { FONT_BASE + i as u32 } else { 0 }
}

/// The PostScript name of an ATSFontRef, or null.
fn font_name(id: u32) -> P {
    let fonts = lock(&FONTS);
    id.checked_sub(FONT_BASE)
        .and_then(|i| fonts.get(i as usize))
        .map_or(core::ptr::null_mut(), |&f| f as P)
}

fn named_font(h: &Host, name: P, size: f64) -> Option<Cfo> {
    // SAFETY: a CFString.
    Cfo::some(unsafe { (h.ct.font)(name, size, core::ptr::null()) })
}

fn font_at(h: &Host, id: u32, size: f64) -> Option<Cfo> {
    let ps = font_name(id);
    if ps.is_null() {
        return None;
    }
    named_font(h, ps, size)
}

fn copy_of(f: &Cfo, get: unsafe extern "C" fn(P) -> P) -> Option<Cfo> {
    // SAFETY: a font and one of its copy functions.
    Cfo::some(unsafe { get(f.0) })
}

/// CoreText falls back to another font for a name it does not know: the font it made must carry the name.
fn find(name: P, postscript_only: bool) -> u32 {
    let Some(h) = host().filter(|_| !name.is_null()) else {
        return 0;
    };
    let Some(f) = named_font(h, name, 12.0) else { return 0 };
    let same = |get| copy_of(&f, get).is_some_and(|n| equal(h, n.0, name, CASE_INSENSITIVE));
    let hit = same(h.ct.postscript_name) || (!postscript_only && (same(h.ct.full_name) || same(h.ct.family_name)));
    // SAFETY: a font.
    if hit {
        // SAFETY: a font CoreText just answered.
        font_id(h, unsafe { (h.ct.postscript_name)(f.0) })
    } else {
        0
    }
}

// ---- font families: QuickDraw's and the Font Manager's IDs ----

/// The classic family IDs and their names.
const CLASSIC: [(i32, &CStr); 7] = [
    (2, c"New York"),
    (3, c"Geneva"),
    (4, c"Monaco"),
    (20, c"Times"),
    (21, c"Helvetica"),
    (22, c"Courier"),
    (23, c"Symbol"),
];

static FAMILIES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn cf_string(h: &Host, s: &CStr) -> P {
    // SAFETY: a C string in MacRoman.
    unsafe { (h.cf.string_c)(core::ptr::null_mut(), s.as_ptr(), MAC_ROMAN) }
}

/// Lucida Grande, the system font of the Macs these programs were written for and still installed; the UI font's hidden
/// family (.AppleSystemUIFont), which CoreText warns about when it is asked for by name, only without it.  Null before
/// CoreText loads.
fn system_family() -> P {
    static NAME: LazyLock<usize> = LazyLock::new(|| {
        let Some(h) = host() else { return 0 };
        let lucida = Cfo(cf_string(h, c"Lucida Grande"));
        let fam = named_font(h, lucida.0, 13.0).and_then(|f| copy_of(&f, h.ct.family_name));
        if let Some(fam) = fam
            && equal(h, fam.0, lucida.0, 0)
        {
            return fam.into_raw() as usize;
        }
        // SAFETY: the system UI font.
        let ui = Cfo::some(unsafe { (h.ct.ui_font)(2, 13.0, core::ptr::null_mut()) });
        ui.and_then(|f| copy_of(&f, h.ct.family_name))
            .map_or(0, |n| n.into_raw() as usize)
    });
    *NAME as P
}

/// The family's name, not retained, or null.
fn family_name(id: i32) -> P {
    static NAMES: LazyLock<Vec<usize>> = LazyLock::new(|| {
        host().map_or_else(Vec::new, |h| {
            CLASSIC.iter().map(|c| cf_string(h, c.1) as usize).collect()
        })
    });
    if id == 0 || id == 1 {
        return system_family();
    }
    if let Some(i) = CLASSIC.iter().position(|c| c.0 == id) {
        return NAMES.get(i).map_or(core::ptr::null_mut(), |&n| n as P);
    }
    let families = lock(&FAMILIES);
    let at = id.checked_sub(FAMILY_BASE).and_then(|i| usize::try_from(i).ok());
    at.and_then(|i| families.get(i))
        .map_or(core::ptr::null_mut(), |&f| f as P)
}

/// The ID of a family the system has, given out once, or [`INVALID_FAMILY`].
fn family_id(name: P) -> i32 {
    let Some(h) = host().filter(|_| !name.is_null()) else {
        return INVALID_FAMILY;
    };
    let is = |other: P| !other.is_null() && equal(h, name, other, CASE_INSENSITIVE);
    if is(system_family()) {
        return 0;
    }
    if let Some(c) = CLASSIC.iter().find(|c| is(family_name(c.0))) {
        return c.0;
    }
    if let Some(i) = lock(&FAMILIES).iter().position(|&f| is(f as P)) {
        return FAMILY_BASE + i as i32;
    }
    let real = named_font(h, name, 12.0).and_then(|f| copy_of(&f, h.ct.family_name));
    let Some(real) = real.filter(|r| equal(h, r.0, name, CASE_INSENSITIVE)) else {
        return INVALID_FAMILY;
    };
    let mut families = lock(&FAMILIES);
    if families.len() >= 256 {
        return INVALID_FAMILY;
    }
    families.push(real.into_raw() as usize);
    FAMILY_BASE + families.len() as i32 - 1
}

fn pascal_in(g: u32) -> Option<Cfo> {
    let h = host().filter(|_| g != 0)?;
    // SAFETY: a guest Pascal string.
    Cfo::some(unsafe { (h.cf.string_pascal)(core::ptr::null_mut(), m32_h(g), MAC_ROMAN) })
}

fn pascal_out(s: P, g: u32) {
    let Some(h) = host().filter(|_| g != 0) else { return };
    // SAFETY: a guest Str255.
    unsafe {
        m32_h(g).cast::<u8>().write(0);
        if !s.is_null() {
            (h.cf.get_pascal)(s, m32_h(g), 256, MAC_ROMAN);
        }
    }
}

fn wr16(g: u32, v: i16) {
    if g != 0 {
        // SAFETY: a guest SInt16.
        unsafe { m32_h(g).cast::<i16>().write_unaligned(v) };
    }
}

fn wr8(g: u32, v: u8) {
    if g != 0 {
        // SAFETY: a guest byte.
        unsafe { m32_h(g).cast::<u8>().write(v) };
    }
}

fn wrf(g: u32, d: f64) {
    // SAFETY: a guest float.
    unsafe { m32_h(g).cast::<f32>().write_unaligned(d as f32) };
}

fn put<T: Copy>(g: u32, v: T) {
    // SAFETY: guest memory of the record being written.
    unsafe { m32_h(g).cast::<T>().write_unaligned(v) };
}

fn zero(g: u32, n: usize) {
    // SAFETY: guest memory of that size.
    unsafe { core::ptr::write_bytes(m32_h(g).cast::<u8>(), 0, n) };
}

/// The host object of a guest handle (null for 0).
fn host_of(g: u32) -> P {
    // SAFETY: any guest value.
    unsafe { m32_host(g) }
}

fn handle_of(p: P) -> u32 {
    // SAFETY: a host object, or null.
    unsafe { m32_handle(p) }
}

/// The QuickDraw style bits (bold 1, italic 2) of symbolic traits.
fn style_bits(traits: u32) -> i16 {
    i16::from(traits & TRAIT_BOLD != 0) | i16::from(traits & TRAIT_ITALIC != 0) << 1
}

/// A CFString host symbol's function, looked up once.
fn late<F: Copy>(cell: &LazyLock<usize>) -> Option<F> {
    // SAFETY: the callers name each function's prototype.
    unsafe { fn_ptr(**cell as P) }
}

macro_rules! default_symbol {
    ($name:ident, $sym:literal) => {
        static $name: LazyLock<usize> = LazyLock::new(|| {
            // SAFETY: a C string.
            unsafe { libc::dlsym(libc::RTLD_DEFAULT, $sym.as_ptr()) as usize }
        });
    };
}

m32_handlers! {
    fn sp_ats_font_find_from_name(vm, cpu) {
        let id = find(host_of(m32_arg(cpu, 0)), false);
        m32_ok(cpu, id)
    }

    fn sp_ats_font_find_from_postscript_name(vm, cpu) {
        let id = find(host_of(m32_arg(cpu, 0)), true);
        m32_ok(cpu, id)
    }

    /// GetFNum(ConstStr255Param name, short *familyID): 0 for a name the system has no family of.
    fn sp_get_f_num(vm, cpu) {
        let id = pascal_in(m32_arg(cpu, 0)).map_or(INVALID_FAMILY, |n| family_id(n.0));
        wr16(m32_arg(cpu, 1), id.max(0) as i16);
        m32_ok(cpu, 0)
    }

    fn sp_fm_get_font_family_from_name(vm, cpu) {
        let id = pascal_in(m32_arg(cpu, 0)).map_or(INVALID_FAMILY, |n| family_id(n.0));
        m32_ok(cpu, id as u32)
    }

    fn sp_fm_get_font_family_name(vm, cpu) {
        let n = if host().is_some() { family_name((m32_arg(cpu, 0) as i16).into()) } else { core::ptr::null_mut() };
        pascal_out(n, m32_arg(cpu, 1));
        m32_ok(cpu, if n.is_null() { FM_INVALID_FAMILY_ERR } else { NO_ERR })
    }

    fn sp_get_font_name(vm, cpu) {
        let n = if host().is_some() { family_name((m32_arg(cpu, 0) as i16).into()) } else { core::ptr::null_mut() };
        pascal_out(n, m32_arg(cpu, 1));
        m32_ok(cpu, 0)
    }

    /// FMGetFontFromFontFamilyInstance(FMFontFamily, FMFontStyle, FMFont *, FMFontStyle *intrinsic): the family's font
    /// in the style (bold 1, italic 2) CoreText has, and the style it has of its own.
    fn sp_fm_get_font_from_font_family_instance(vm, cpu) {
        let found = host().and_then(|h| {
            let n = family_name((m32_arg(cpu, 0) as i16).into());
            (!n.is_null()).then(|| named_font(h, n, 12.0)).flatten().map(|f| (h, f))
        });
        let Some((h, mut f)) = found else { return m32_ok(cpu, FM_INVALID_FAMILY_ERR) };
        let style = m32_arg(cpu, 1) as i16;
        let want = if style & 1 != 0 { TRAIT_BOLD } else { 0 } | if style & 2 != 0 { TRAIT_ITALIC } else { 0 };
        if want != 0
            && let Some(styled) = Cfo::some((h.ct.with_traits)(f.0, 12.0, core::ptr::null(), want, want))
        {
            f = styled;
        }
        let has = (h.ct.traits)(f.0);
        let id = font_id(h, (h.ct.postscript_name)(f.0));
        if m32_arg(cpu, 2) != 0 {
            m32_wr(m32_arg(cpu, 2), id);
        }
        wr16(m32_arg(cpu, 3), style_bits(has));
        m32_ok(cpu, if id != 0 { NO_ERR } else { FM_INVALID_FONT_ERR })
    }

    /// FMGetFontFamilyInstanceFromFont(FMFont, FMFontFamily *, FMFontStyle *).
    fn sp_fm_get_font_family_instance_from_font(vm, cpu) {
        let found = host().and_then(|h| Some((h, font_at(h, m32_arg(cpu, 0), 12.0)?)));
        let Some((h, f)) = found else { return m32_ok(cpu, FM_INVALID_FONT_ERR) };
        let has = (h.ct.traits)(f.0);
        let id = copy_of(&f, h.ct.family_name).map_or(INVALID_FAMILY, |fam| family_id(fam.0));
        wr16(m32_arg(cpu, 1), id as i16);
        wr16(m32_arg(cpu, 2), style_bits(has));
        m32_ok(cpu, NO_ERR)
    }

    /// An ATSFontFamilyRef (the host ATS's, which a crossed ATSFontFamilyFindFromName hands out) and a family ID,
    /// through the family's name.
    fn sp_fm_get_font_family_from_ats_font_family_ref(vm, cpu) {
        default_symbol!(GET_NAME, c"ATSFontFamilyGetName");
        type GetName = unsafe extern "C" fn(u32, u32, *mut P) -> i32;
        let mut n = core::ptr::null_mut();
        let got = host().and(late::<GetName>(&GET_NAME)).is_some_and(|f| f(m32_arg(cpu, 0), 0, &mut n) == 0);
        let Some(n) = Cfo::some(n).filter(|_| got) else { return m32_ok(cpu, INVALID_FAMILY as u32) };
        m32_ok(cpu, family_id(n.0) as u32)
    }

    fn sp_fm_get_ats_font_family_ref_from_font_family(vm, cpu) {
        default_symbol!(FIND, c"ATSFontFamilyFindFromName");
        type Find = unsafe extern "C" fn(P, u32) -> u32;
        let n = if host().is_some() { family_name((m32_arg(cpu, 0) as i16).into()) } else { core::ptr::null_mut() };
        let found = late::<Find>(&FIND).filter(|_| !n.is_null()).map_or(0, |f| f(n, 0));
        m32_ok(cpu, found)
    }

    /// CGFontCreateWithPlatformFont(void *platformFontReference): a pointer to an ATSFontRef.  CoreGraphics asks ATS for
    /// it, and ATS stops in Crash__Please_File_a_Radar_against_ATS, which puts up an alert and waits (Firefox 3.6 sat
    /// there with no window).  A font of ours is made from its PostScript name instead; any other answers NULL.
    fn sp_cg_font_create_with_platform_font(vm, cpu) {
        default_symbol!(BY_NAME, c"CGFontCreateWithFontName");
        type ByName = unsafe extern "C" fn(P) -> P;
        let id = if m32_arg(cpu, 0) != 0 { m32_rd(m32_arg(cpu, 0)) } else { 0 };
        let ps = font_name(id);
        let font = late::<ByName>(&BY_NAME)
            .filter(|_| !ps.is_null() && host().is_some())
            .map_or(0, |f| handle_of(f(ps)));
        m32_ok(cpu, font)
    }

    /// ATSFontGetTable(ATSFontRef, FourCharCode tag, ByteOffset, ByteCount size, void *buffer, ByteCount *actual): the
    /// table CoreText has for a font of ours, its size alone without a buffer.  Crossed, ATS answered paramErr for every
    /// one of our ATSFontRefs, and Firefox 3.6, reading each font's 'name' table, found no usable font and aborted.
    fn sp_ats_font_get_table(vm, cpu) {
        let found = host().and_then(|h| {
            let f = font_at(h, m32_arg(cpu, 0), 12.0)?;
            Some((h, Cfo::some((h.ct.table)(f.0, m32_arg(cpu, 1), 0))?))
        });
        let Some((h, t)) = found else { return m32_ok(cpu, PARAM_ERR) };
        let len = (h.cf.data_length)(t.0) as u32;
        let (off, size, out) = (m32_arg(cpu, 2), m32_arg(cpu, 3), m32_arg(cpu, 4));
        let mut n = 0;
        if out != 0 && off < len {
            n = (len - off).min(size);
            core::ptr::copy_nonoverlapping((h.cf.data_bytes)(t.0).add(off as usize), m32_h(out).cast(), n as usize);
        }
        if m32_arg(cpu, 5) != 0 {
            m32_wr(m32_arg(cpu, 5), if out != 0 { n } else { len });
        }
        m32_ok(cpu, NO_ERR)
    }
}

// ---- CoreGraphics' private font calls ----

// cairo's Quartz font backend (Gecko 1.9's text) looks these up with dlsym and makes no font unless all are there.  No
// SDK declares them, so the databases have no notation for them and CGFontGetGlyphPath not even a record: Firefox 3.6's
// dlsym found no CGFontGetGlyphPath, cairo made no font at all, and Firefox aborted with "unable to find a usable font".
// They keep the contracts cairo's source gives them, on CoreText:
//   void CGFontGetGlyphsForUnichars(CGFontRef, const UniChar[], CGGlyph[], size_t), ...ForUnicodes in 10.4
//   CGPathRef CGFontGetGlyphPath(CGFontRef, const CGAffineTransform *, int, CGGlyph): the outline at an em of 1
//   const struct { int ascent, descent, leading; } *CGFontGetHMetrics(CGFontRef): font units, descent negative

fn ct_font(cg: u32, size: f64) -> Option<(&'static Host, Cfo)> {
    let h = host()?;
    let f = host_of(cg);
    if f.is_null() {
        return None;
    }
    // SAFETY: a CGFont.
    Some((
        h,
        Cfo::some(unsafe { (h.ct.graphics_font)(f, size, core::ptr::null(), core::ptr::null_mut()) })?,
    ))
}

m32_handlers! {
    fn sp_cg_font_get_glyphs_for_unichars(vm, cpu) {
        let (chars, glyphs, n) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3));
        if chars == 0 || glyphs == 0 || n == 0 || n > 1 << 24 {
            return m32_ok(cpu, 0);
        }
        zero(glyphs, 2 * n as usize); // a character the font lacks is glyph 0
        if let Some((h, f)) = ct_font(m32_arg(cpu, 0), 12.0) {
            (h.ct.glyphs)(f.0, m32_h(chars).cast(), m32_h(glyphs).cast(), n.into());
        }
        m32_ok(cpu, 0)
    }

    fn sp_cg_font_get_glyph_path(vm, cpu) {
        let mut t = IDENTITY;
        if m32_arg(cpu, 1) != 0 {
            // six floats on i386
            let m = m32_h(m32_arg(cpu, 1)).cast::<[f32; 6]>().read_unaligned();
            t = CgAffine(m.map(f64::from));
        }
        let path = ct_font(m32_arg(cpu, 0), 1.0)
            .map_or(core::ptr::null_mut(), |(h, f)| (h.ct.glyph_path)(f.0, m32_arg(cpu, 3) as u16, &t));
        m32_ok(cpu, if path.is_null() { 0 } else { m32_handle(path) })
    }

    fn sp_cg_font_get_h_metrics(vm, cpu) {
        const CELLS: u32 = 16; // read at once by the caller: a ring of cells, not one per font
        static CELL_BASE: LazyLock<u32> = LazyLock::new(|| m32_static_alloc(CELLS * 12, 4));
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let f = if host().is_some() { host_of(m32_arg(cpu, 0)) } else { core::ptr::null_mut() };
        let Some(h) = host().filter(|_| !f.is_null()) else { return m32_ok(cpu, 0) };
        let c = *CELL_BASE + 12 * (NEXT.fetch_add(1, Relaxed) % CELLS);
        m32_wr(c, (h.cg.font_ascent)(f) as u32);
        m32_wr(c + 4, (h.cg.font_descent)(f) as u32);
        m32_wr(c + 8, (h.cg.font_leading)(f) as u32);
        m32_ok(cpu, c)
    }

    fn sp_identity(vm, cpu) {
        m32_ok(cpu, m32_arg(cpu, 0))
    }

    fn sp_get_app_font(vm, cpu) {
        m32_ok(cpu, 1)
    }

    fn sp_get_sys_font(vm, cpu) {
        m32_ok(cpu, 0)
    }

    fn sp_get_def_font_size(vm, cpu) {
        m32_ok(cpu, 12)
    }

    /// GetThemeFont(ThemeFontID, ScriptCode, Str255 name, SInt16 *size, Style *style): the system font at Aqua's sizes.
    fn sp_get_theme_font(vm, cpu) {
        const K: [(i16, i16, bool); 17] = [
            (0, 13, false), (1, 11, false), (2, 11, true), (3, 12, false), (4, 13, true), (5, 13, false),
            (6, 10, false), (100, 14, false), (101, 14, false), (102, 14, false), (103, 14, false), (104, 13, false),
            (105, 13, false), (106, 11, false), (107, 13, true), (108, 11, false), (109, 9, false),
        ];
        let id = m32_arg(cpu, 0) as i16;
        let (size, bold) = K.iter().find(|k| k.0 == id).map_or((13, false), |k| (k.1, k.2));
        if host().is_none() {
            return m32_ok(cpu, PARAM_ERR);
        }
        pascal_out(system_family(), m32_arg(cpu, 2));
        wr16(m32_arg(cpu, 3), size);
        wr8(m32_arg(cpu, 4), bold.into());
        m32_ok(cpu, NO_ERR)
    }
}

/// Activation: the font's bytes are copied (a game frees its buffer at once) and registered for this process; the
/// container is the font's reference.
fn activate(data: &[u8], out: u32) -> u32 {
    let Some(h) = host() else { return PARAM_ERR };
    // SAFETY: the bytes are copied into the CFData; each object is released.
    unsafe {
        let bytes = Cfo::some((h.cf.data)(core::ptr::null_mut(), data.as_ptr(), data.len() as i64));
        let provider = bytes.as_ref().map_or(core::ptr::null_mut(), |b| (h.cg.provider)(b.0));
        let font = if provider.is_null() {
            provider
        } else {
            (h.cg.font)(provider)
        };
        drop(bytes);
        if !provider.is_null() {
            (h.cg.provider_release)(provider);
        }
        if font.is_null() {
            return PARAM_ERR;
        }
        (h.ct.register)(font, core::ptr::null_mut()); // fails harmlessly when it is registered already
        let id = font_id(h, (h.cg.postscript_name)(font));
        (h.cg.font_release)(font);
        if out != 0 {
            m32_wr(out, id);
        }
        if id != 0 { NO_ERR } else { PARAM_ERR }
    }
}

m32_handlers! {
    /// ATSFontActivateFromMemory(data, length, context, format, reserved, options, ATSFontContainerRef *).
    fn sp_ats_font_activate_from_memory(vm, cpu) {
        let data = m32_arg(cpu, 0);
        let r = if data != 0 {
            let bytes = core::slice::from_raw_parts(m32_h(data).cast::<u8>(), m32_arg(cpu, 1) as usize);
            activate(bytes, m32_arg(cpu, 6))
        } else {
            PARAM_ERR
        };
        m32_ok(cpu, r)
    }

    /// ATSFontActivateFromFileReference(const FSRef *, context, format, refCon, options, ATSFontContainerRef *).
    fn sp_ats_font_activate_from_file_reference(vm, cpu) {
        type PathOf = unsafe extern "C" fn(*const c_void, *mut u8, u32) -> i32;
        let core_services = c"/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices";
        let sym = crate::bridge::bridge_host_symbol(core_services.as_ptr(), c"FSRefMakePath".as_ptr());
        let mut path = [0u8; 1024];
        let got = fn_ptr::<PathOf>(sym).is_some_and(|f| {
            m32_arg(cpu, 0) != 0 && f(m32_h(m32_arg(cpu, 0)), path.as_mut_ptr(), 1024) == 0
        });
        if !got {
            return m32_ok(cpu, FNF_ERR);
        }
        let path = CStr::from_bytes_until_nul(&path).map_or_else(|_| String::new(), |p| p.to_string_lossy().into_owned());
        let data = std::fs::metadata(&path)
            .ok()
            .filter(|m| m.len() > 0 && m.len() < 1 << 30)
            .and_then(|_| std::fs::read(&path).ok());
        let r = data.map_or(FNF_ERR, |d| activate(&d, m32_arg(cpu, 5)));
        m32_ok(cpu, r)
    }
}

/// ATSFontGetHorizontalMetrics / ATSFontGetVerticalMetrics(font, options, ATSFontMetrics *): i386 {UInt32 version,
/// ascent, descent, leading, avgAdvanceWidth, maxAdvanceWidth, minLeftSideBearing, minRightSideBearing, stemWidth,
/// stemHeight, capHeight, xHeight, italicAngle, underlinePosition, underlineThickness}, floats in em units.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn font_metrics(cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; a font and its getters.
    unsafe {
        let out = m32_arg(cpu, 2);
        let found = host().and_then(|h| Some((h, font_at(h, m32_arg(cpu, 0), 1.0)?)));
        let Some((h, f)) = found else {
            return m32_ok(cpu, INVALID_FONT);
        };
        let bbox = (h.ct.bounding_box)(f.0);
        let x = u16::from(b'x');
        let mut g = 0;
        let mut adv = CgSize::default();
        if (h.ct.glyphs)(f.0, &x, &mut g, 1) != 0 {
            (h.ct.advances)(f.0, HORIZONTAL, &g, &mut adv, 1);
        }
        let v = [
            (h.ct.ascent)(f.0),
            -(h.ct.descent)(f.0),
            (h.ct.leading)(f.0),
            adv.width,
            bbox.size.width,
            bbox.origin.x,
            0.0,
            0.0,
            0.0,
            (h.ct.cap_height)(f.0),
            (h.ct.x_height)(f.0),
            (h.ct.slant)(f.0),
            (h.ct.underline_position)(f.0),
            (h.ct.underline_thickness)(f.0),
        ];
        if out != 0 {
            m32_wr(out, 0);
            for (i, &d) in v.iter().enumerate() {
                wrf(out + 4 + 4 * i as u32, d);
            }
        }
        m32_ok(cpu, NO_ERR)
    }
}

m32_handlers! {
    fn sp_ats_font_get_metrics(vm, cpu) {
        let _ = vm;
        font_metrics(cpu)
    }
}

// ---- styles and layouts ----

/// Host objects behind guest handles.  A disposed one lives on while something (a layout's runs) still holds it.
struct Objects<T>(LazyLock<Mutex<HashMap<usize, Arc<Mutex<T>>>>>);

impl<T> Objects<T> {
    const fn new() -> Self {
        Self(LazyLock::new(Mutex::default))
    }

    fn add(&self, v: T) -> u32 {
        let a = Arc::new(Mutex::new(v));
        let key = Arc::as_ptr(&a);
        lock(&self.0).insert(key as usize, a);
        handle_of(key.cast_mut().cast())
    }

    fn get(&self, g: u32) -> Option<Arc<Mutex<T>>> {
        if g == 0 {
            return None;
        }
        lock(&self.0).get(&(host_of(g) as usize)).cloned()
    }

    fn remove(&self, g: u32) {
        if g != 0 {
            lock(&self.0).remove(&(host_of(g) as usize));
        }
    }
}

#[derive(Clone, Default)]
struct Style {
    font: u32,
    size: f64,
    bold: bool,
    italic: bool,
    underline: bool,
    color: Option<[f32; 4]>,
}

type StyleRef = Arc<Mutex<Style>>;

#[derive(Default)]
struct Layout {
    text: u32,
    offset: u32,
    length: u32,
    /// Each run's length ([`WHOLE`]: to the end) and style.
    runs: Vec<(u32, Option<StyleRef>)>,
    /// The CGContext it draws into.
    ctx: usize,
}

static STYLES: Objects<Style> = Objects::new();
static LAYOUTS: Objects<Layout> = Objects::new();

fn style_font(h: &Host, s: &Style) -> Option<Cfo> {
    let f = font_at(h, s.font, s.size)?;
    let t = if s.bold { TRAIT_BOLD } else { 0 } | if s.italic { TRAIT_ITALIC } else { 0 };
    if t != 0 {
        // SAFETY: a font.
        let styled = Cfo::some(unsafe { (h.ct.with_traits)(f.0, s.size, core::ptr::null(), t, t) });
        if styled.is_some() {
            return styled;
        }
    }
    Some(f)
}

fn range_start(o: u32) -> u32 {
    if o == WHOLE { 0 } else { o }
}

/// The line range a call asks for: `WHOLE` stands for the layout's start and its end.
fn line_range(l: &Layout, from: u32, count: u32) -> (u32, u32) {
    let from = if from == WHOLE { l.offset } else { from };
    let count = if count == WHOLE {
        l.offset.wrapping_add(l.length).wrapping_sub(from)
    } else {
        count
    };
    (from, count)
}

/// Each run's absolute (start, length, style).
fn run_spans(l: &Layout) -> impl Iterator<Item = (u32, u32, Option<&StyleRef>)> {
    let end = l.offset.wrapping_add(l.length);
    l.runs.iter().scan(l.offset, move |at, (len, style)| {
        let start = *at;
        let len = if *len == WHOLE { end.wrapping_sub(start) } else { *len };
        *at = start.wrapping_add(len);
        Some((start, len, style.as_ref()))
    })
}

/// The CTLine for [from, from + count) of the layout's text, each run's style on its part.
fn make_line(h: &Host, l: &Layout, from: u32, count: u32) -> Option<Cfo> {
    if l.text == 0 || count == 0 {
        return None;
    }
    let null = core::ptr::null_mut();
    // SAFETY: the guest's UTF-16 text; CoreFoundation objects released by their owners.
    unsafe {
        let text = m32_h(l.text + 2 * from).cast();
        let string = Cfo::some((h.cf.string_chars)(null, text, count.into()))?;
        let attributed = Cfo::some((h.cf.attributed)(null, 0))?;
        (h.cf.replace)(attributed.0, range(0, 0), string.0);
        drop(string);
        for (at, len, style) in run_spans(l) {
            let lo = at.max(from);
            let hi = at.saturating_add(len).min(from.saturating_add(count));
            let Some(style) = style.filter(|_| lo < hi) else {
                continue;
            };
            let s = lock(style).clone();
            let r = range((lo - from).into(), (hi - lo).into());
            if let Some(f) = style_font(h, &s) {
                (h.cf.set_attribute)(attributed.0, r, h.font_attr, f.0);
            }
            if let Some(rgba) = s.color {
                let [red, green, blue, alpha] = rgba.map(f64::from);
                let c = (h.cg.color)(red, green, blue, alpha);
                (h.cf.set_attribute)(attributed.0, r, h.color_attr, c);
                (h.cg.color_release)(c);
            }
            if s.underline {
                let single = 1i32;
                if let Some(u) = Cfo::some((h.cf.number)(null, 3 /* SInt32 */, (&raw const single).cast())) {
                    (h.cf.set_attribute)(attributed.0, r, h.underline_attr, u.0);
                }
            }
        }
        Cfo::some((h.ct.line)(attributed.0))
    }
}

/// The typographic (width, ascent, descent) of a line.
fn line_bounds(h: &Host, line: Option<&Cfo>) -> (f64, f64, f64) {
    let Some(line) = line else { return (0.0, 0.0, 0.0) };
    let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
    // SAFETY: a line and three writable floats.
    let width = unsafe { (h.ct.line_bounds)(line.0, &mut ascent, &mut descent, &mut leading) };
    (width, ascent, descent)
}

/// One glyph run of a line: its glyphs, positions and string indices.
struct Run {
    glyphs: Vec<u16>,
    positions: Vec<CgPoint>,
    indices: Vec<i64>,
}

fn glyph_runs(h: &Host, line: Option<&Cfo>) -> Vec<Run> {
    let Some(line) = line else { return Vec::new() };
    // SAFETY: a line's runs, each read into buffers of its glyph count.
    unsafe {
        let runs = (h.ct.line_runs)(line.0);
        if runs.is_null() {
            return Vec::new();
        }
        (0..(h.cf.array_count)(runs))
            .map(|r| {
                let run = (h.cf.array_at)(runs, r);
                let n = (h.ct.run_count)(run).max(0) as usize;
                let mut out = Run {
                    glyphs: vec![0; n],
                    positions: vec![CgPoint::default(); n],
                    indices: vec![0; n],
                };
                let all = range(0, n as i64);
                (h.ct.run_glyphs)(run, all, out.glyphs.as_mut_ptr());
                (h.ct.run_positions)(run, all, out.positions.as_mut_ptr());
                (h.ct.run_indices)(run, all, out.indices.as_mut_ptr());
                out
            })
            .collect()
    }
}

/// The guest's ATSUStyle for the character at `at` (absolute), from the layout's runs.
fn style_at(l: &Layout, at: u32) -> u32 {
    let found = run_spans(l).find(|&(start, len, _)| at >= start && at - start < len);
    found
        .and_then(|(.., s)| s)
        .map_or(0, |s| handle_of(Arc::as_ptr(s).cast_mut().cast()))
}

fn fixed(v: f64) -> u32 {
    (v * 65536.0).round() as i64 as u32
}

fn from_fixed(v: u32) -> f64 {
    f64::from(v as i32) / 65536.0
}

m32_handlers! {
    /// ATSUCreateStyle(ATSUStyle *).
    fn sp_atsu_create_style(vm, cpu) {
        if host().is_none() {
            return m32_ok(cpu, PARAM_ERR);
        }
        if m32_arg(cpu, 0) != 0 {
            m32_wr(m32_arg(cpu, 0), STYLES.add(Style { size: 12.0, ..Style::default() }));
        }
        m32_ok(cpu, NO_ERR)
    }

    /// ATSUCreateAndCopyStyle(ATSUStyle src, ATSUStyle *).
    fn sp_atsu_create_and_copy_style(vm, cpu) {
        if host().is_none() {
            return m32_ok(cpu, PARAM_ERR);
        }
        let src = STYLES.get(m32_arg(cpu, 0));
        let s = src.map_or_else(|| Style { size: 12.0, ..Style::default() }, |s| lock(&s).clone());
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), STYLES.add(s));
        }
        m32_ok(cpu, NO_ERR)
    }

    fn sp_atsu_dispose_style(vm, cpu) {
        STYLES.remove(m32_arg(cpu, 0));
        m32_ok(cpu, NO_ERR)
    }

    /// ATSUSetAttributes(style, count, tags[], sizes[], values[]): the 4-byte arrays and values read in guest memory.
    fn sp_atsu_set_attributes(vm, cpu) {
        let style = STYLES.get(m32_arg(cpu, 0));
        let (n, tags, sizes, values) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3), m32_arg(cpu, 4));
        let (Some(h), Some(style), true) = (host(), style, n <= 4096) else { return m32_ok(cpu, PARAM_ERR) };
        let mut s = lock(&style);
        for i in 0..n {
            let tag = m32_rd(tags + 4 * i);
            let size = m32_rd(sizes + 4 * i);
            let v = m32_rd(values + 4 * i);
            if v == 0 {
                continue;
            }
            let b = m32_h(v).cast::<u8>().read() != 0;
            match tag {
                256 => s.bold = b,      // kATSUQDBoldfaceTag
                257 => s.italic = b,    // kATSUQDItalicTag
                258 => s.underline = b, // kATSUQDUnderlineTag
                261 => {
                    // kATSUFontTag
                    if font_at(h, m32_rd(v), 1.0).is_none() {
                        return m32_ok(cpu, INVALID_FONT);
                    }
                    s.font = m32_rd(v);
                }
                262 => s.size = from_fixed(m32_rd(v)), // kATSUSizeTag
                288 if size == 16 => s.color = Some(m32_h(v).cast::<[f32; 4]>().read_unaligned()), // kATSURGBAlphaColorTag
                _ => {} // rendering options and the rest: CoreText's own
            }
        }
        m32_ok(cpu, NO_ERR)
    }

    /// ATSUCreateTextLayoutWithTextPtr(text, offset, length, totalLength, runs, runLengths[], styles[],
    /// ATSUTextLayout *): the layout keeps pointing at the guest's text.
    fn sp_atsu_create_text_layout_with_text_ptr(vm, cpu) {
        let a = |n| m32_arg(cpu, n);
        let (total, runs, lens, styles, out) = (a(3), a(4), a(5), a(6), a(7));
        if runs > 65536 || host().is_none() {
            return m32_ok(cpu, PARAM_ERR);
        }
        let offset = range_start(a(1));
        let length = if a(2) == WHOLE { total.wrapping_sub(offset) } else { a(2) };
        let runs = (0..runs)
            .map(|i| {
                let len = if lens != 0 { m32_rd(lens + 4 * i) } else { WHOLE };
                let style = (styles != 0).then(|| STYLES.get(m32_rd(styles + 4 * i))).flatten();
                (len, style)
            })
            .collect();
        let l = Layout { text: a(0), offset, length, runs, ctx: 0 };
        if out != 0 {
            m32_wr(out, LAYOUTS.add(l));
        }
        m32_ok(cpu, NO_ERR)
    }

    /// ATSUCreateTextLayout(ATSUTextLayout *), ATSUSetTextPointerLocation(layout, text, offset, length, totalLength) and
    /// ATSUSetRunStyle(layout, style, runStart, runLength): a layout made empty and given its text and runs afterwards,
    /// as Pango's ATSUI renderer makes them (Wesnoth); a run over the whole text replaces the runs, one starting where
    /// the last ended is appended.
    fn sp_atsu_create_text_layout(vm, cpu) {
        if host().is_none() {
            return m32_ok(cpu, PARAM_ERR);
        }
        if m32_arg(cpu, 0) != 0 {
            m32_wr(m32_arg(cpu, 0), LAYOUTS.add(Layout::default()));
        }
        m32_ok(cpu, NO_ERR)
    }

    fn sp_atsu_set_text_pointer_location(vm, cpu) {
        let Some(l) = LAYOUTS.get(m32_arg(cpu, 0)) else { return m32_ok(cpu, INVALID_LAYOUT) };
        let mut l = lock(&l);
        l.text = m32_arg(cpu, 1);
        l.offset = range_start(m32_arg(cpu, 2));
        let len = m32_arg(cpu, 3);
        l.length = if len == WHOLE { m32_arg(cpu, 4).wrapping_sub(l.offset) } else { len };
        m32_ok(cpu, NO_ERR)
    }

    fn sp_atsu_set_run_style(vm, cpu) {
        let Some(l) = LAYOUTS.get(m32_arg(cpu, 0)) else { return m32_ok(cpu, INVALID_LAYOUT) };
        let style = STYLES.get(m32_arg(cpu, 1));
        let (start, len) = (range_start(m32_arg(cpu, 2)), m32_arg(cpu, 3));
        let mut l = lock(&l);
        let end = l.runs.iter().take_while(|r| r.0 != WHOLE).fold(0u32, |e, r| e.wrapping_add(r.0));
        let whole = start == 0 && (len == WHOLE || len >= l.length);
        if whole {
            l.runs.clear();
        } else if start != end {
            return m32_ok(cpu, NO_ERR); // ponytail: a run inside the others restyles nothing
        }
        l.runs.push((if whole { WHOLE } else { len }, style));
        m32_ok(cpu, NO_ERR)
    }

    fn sp_atsu_dispose_text_layout(vm, cpu) {
        LAYOUTS.remove(m32_arg(cpu, 0));
        m32_ok(cpu, NO_ERR)
    }

    /// ATSUSetLayoutControls(layout, count, tags[], sizes[], values[]): the CGContext (kATSUCGContextTag) is kept, the
    /// line width, flush factor and the rest are CoreText's business.
    fn sp_atsu_set_layout_controls(vm, cpu) {
        let (n, tags, values) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 4));
        let Some(l) = LAYOUTS.get(m32_arg(cpu, 0)).filter(|_| n <= 4096) else { return m32_ok(cpu, PARAM_ERR) };
        for i in 0..n {
            if m32_rd(tags + 4 * i) == 32767 && m32_rd(values + 4 * i) != 0 {
                lock(&l).ctx = host_of(m32_rd(m32_rd(values + 4 * i))) as usize;
            }
        }
        m32_ok(cpu, NO_ERR)
    }

    fn sp_atsu_set_transient_font_matching(vm, cpu) {
        let st = if LAYOUTS.get(m32_arg(cpu, 0)).is_some() { NO_ERR } else { INVALID_LAYOUT };
        m32_ok(cpu, st)
    }

    /// ATSUGetUnjustifiedBounds(layout, lineStart, lineLength, ATSUTextMeasurement *before, *after, *ascent, *descent):
    /// the line's typographic width and height, Fixed.
    fn sp_atsu_get_unjustified_bounds(vm, cpu) {
        let Some(l) = LAYOUTS.get(m32_arg(cpu, 0)) else { return m32_ok(cpu, INVALID_LAYOUT) };
        let l = lock(&l);
        let (from, count) = line_range(&l, m32_arg(cpu, 1), m32_arg(cpu, 2));
        let (width, ascent, descent) =
            host().map_or((0.0, 0.0, 0.0), |h| line_bounds(h, make_line(h, &l, from, count).as_ref()));
        for (i, v) in [0.0, width, ascent, descent].into_iter().enumerate() {
            let out = m32_arg(cpu, 3 + i as i32);
            if out != 0 {
                m32_wr(out, fixed(v));
            }
        }
        m32_ok(cpu, NO_ERR)
    }

    /// ATSUGetGlyphInfo(layout, lineStart, lineLength, ByteCount *size, ATSUGlyphInfoArray *): i386 {layout, numGlyphs}
    /// then 28-byte ATSUGlyphInfos {glyphID @0, layoutFlags @4, charIndex @8, style @12, deltaY @16, idealX @20, screenX
    /// @24, caretX @26}; with no array, the size it takes.
    fn sp_atsu_get_glyph_info(vm, cpu) {
        let size = m32_arg(cpu, 3);
        let l = LAYOUTS.get(m32_arg(cpu, 0));
        let (Some(h), Some(l), true) = (host(), l, size != 0) else { return m32_ok(cpu, INVALID_LAYOUT) };
        let l = lock(&l);
        let (from, count) = line_range(&l, m32_arg(cpu, 1), m32_arg(cpu, 2));
        let runs = glyph_runs(h, make_line(h, &l, from, count).as_ref());
        let n: usize = runs.iter().map(|r| r.glyphs.len()).sum();
        let (have, out) = (m32_rd(size), m32_arg(cpu, 4));
        m32_wr(size, 8 + 28 * n as u32);
        if out == 0 {
            return m32_ok(cpu, NO_ERR);
        }
        let fit = if have >= 8 { (have - 8) / 28 } else { 0 };
        m32_wr(out, m32_arg(cpu, 0));
        let glyphs = runs.iter().flat_map(|r| {
            r.glyphs.iter().zip(&r.positions).zip(&r.indices).map(|((&g, p), &i)| (g, p.x, i))
        });
        let mut k = 0;
        for (glyph, x, index) in glyphs.take(fit as usize) {
            let d = out + 8 + 28 * k;
            let ci = from.wrapping_add(index as u32);
            let sx = x.round() as i16;
            zero(d, 28);
            put(d, glyph);
            m32_wr(d + 8, ci);
            m32_wr(d + 12, style_at(&l, ci));
            put(d + 16, 0f32);
            put(d + 20, x as f32);
            put(d + 24, sx);
            put(d + 26, sx);
            k += 1;
        }
        m32_wr(out + 4, k);
        m32_ok(cpu, NO_ERR)
    }

    /// ATSUGetGlyphBounds(layout, Fixed x, Fixed y, start, length, UInt16 type, ItemCount max, ATSTrapezoid bounds[],
    /// ItemCount *actual): one trapezoid, the run's typographic box about its baseline at (x, y), y growing down.
    fn sp_atsu_get_glyph_bounds(vm, cpu) {
        let a = |n| m32_arg(cpu, n);
        let Some(l) = LAYOUTS.get(a(0)) else { return m32_ok(cpu, INVALID_LAYOUT) };
        let l = lock(&l);
        let (from, count) = line_range(&l, a(3), a(4));
        let (width, ascent, descent) =
            host().map_or((0.0, 0.0, 0.0), |h| line_bounds(h, make_line(h, &l, from, count).as_ref()));
        let (x, y) = (from_fixed(a(1)), from_fixed(a(2)));
        let pt = [x, y - ascent, x + width, y - ascent, x + width, y + descent, x, y + descent];
        if a(6) >= 1 && a(7) != 0 {
            for (i, &v) in pt.iter().enumerate() {
                m32_wr(a(7) + 4 * i as u32, fixed(v));
            }
        }
        if a(8) != 0 {
            m32_wr(a(8), (a(6) >= 1).into());
        }
        m32_ok(cpu, NO_ERR)
    }

    fn sp_atsu_set_font_features(vm, cpu) {
        m32_ok(cpu, NO_ERR) // ponytail: ignored
    }

    /// ATSUDrawText(layout, lineOffset, lineLength, Fixed x, Fixed y): the baseline at (x, y) in the layout's CGContext.
    fn sp_atsu_draw_text(vm, cpu) {
        let l = LAYOUTS.get(m32_arg(cpu, 0));
        let Some(l) = l.filter(|l| lock(l).ctx != 0) else { return m32_ok(cpu, INVALID_LAYOUT) };
        let l = lock(&l);
        let (from, count) = line_range(&l, m32_arg(cpu, 1), m32_arg(cpu, 2));
        if let Some(h) = host()
            && let Some(line) = make_line(h, &l, from, count)
        {
            let ctx = l.ctx as P;
            (h.cg.save)(ctx);
            (h.cg.text_matrix)(ctx, IDENTITY);
            (h.cg.text_position)(ctx, from_fixed(m32_arg(cpu, 3)), from_fixed(m32_arg(cpu, 4)));
            (h.ct.line_draw)(line.0, ctx);
            (h.cg.restore)(ctx);
        }
        m32_ok(cpu, NO_ERR)
    }
}

// ---- direct access: the line's ATSLayoutRecords, i386 {UInt16 glyphID, UInt32 flags, UInt32 originalOffset (bytes),
// Fixed realPos}, 14 bytes; the last one the terminator at the line's width ----

fn put_record(d: u32, glyph: u16, flags: u32, offset: u32, x: f64) {
    put(d, glyph);
    put(d + 2, flags);
    put(d + 6, offset);
    put(d + 10, fixed(x));
}

m32_handlers! {
    /// ATSUDirectGetLayoutDataArrayPtrFromTextLayout(layout, lineOffset, selector, void **array, ItemCount *count).
    fn sp_atsu_direct_get_layout_data_array_ptr(vm, cpu) {
        let (gout, gcount) = (m32_arg(cpu, 3), m32_arg(cpu, 4));
        if gout != 0 {
            m32_wr(gout, 0);
        }
        if gcount != 0 {
            m32_wr(gcount, 0);
        }
        let Some(l) = LAYOUTS.get(m32_arg(cpu, 0)) else { return m32_ok(cpu, INVALID_LAYOUT) };
        if m32_arg(cpu, 2) != 100 {
            // kATSUDirectDataLayoutRecordATSLayoutRecordCurrent
            m32_log_once(
                c"an ATSUI direct-access selector the stand-in does not answer:".as_ptr(),
                c"ATSUDirectGetLayoutDataArrayPtrFromTextLayout".as_ptr(),
            );
            return m32_ok(cpu, PARAM_ERR);
        }
        let l = lock(&l);
        let Some(h) = host() else { return m32_ok(cpu, PARAM_ERR) };
        let line = make_line(h, &l, l.offset, l.length);
        let runs = glyph_runs(h, line.as_ref());
        let n: usize = runs.iter().map(|r| r.glyphs.len()).sum();
        let g = m32_malloc(14 * (n as u32 + 1));
        if g != 0 {
            let mut d = g;
            for r in &runs {
                for ((&glyph, p), &i) in r.glyphs.iter().zip(&r.positions).zip(&r.indices) {
                    put_record(d, glyph, 0, 2 * i as u32, p.x);
                    d += 14;
                }
            }
            // kATSDeletedGlyphcode, kATSGlyphInfoTerminatorGlyph
            put_record(d, 0xffff, 0x0008_0000, 2 * l.length, line_bounds(h, line.as_ref()).0);
        }
        if gout != 0 {
            m32_wr(gout, g);
        }
        if gcount != 0 {
            m32_wr(gcount, if g != 0 { n as u32 + 1 } else { 0 });
        }
        m32_ok(cpu, if g != 0 { NO_ERR } else { PARAM_ERR })
    }

    /// ATSUDirectReleaseLayoutDataArrayPtr(lineRef, selector, void **array).
    fn sp_atsu_direct_release_layout_data_array_ptr(vm, cpu) {
        let gp = m32_arg(cpu, 2);
        if gp != 0 && m32_rd(gp) != 0 {
            m32_free(m32_rd(gp));
            m32_wr(gp, 0);
        }
        m32_ok(cpu, NO_ERR)
    }
}

// ---- glyph metrics: the glyph IDs read in guest memory at the guest's stride ----

/// The advances and bounding boxes of the call's `n` glyphs in its style's font.
///
/// # Safety
///
/// `cpu` at a glyph-metrics call (style, count, glyphIDs, inputOffset, ...).
unsafe fn glyph_boxes(cpu: *mut Cpu, n: u32) -> Option<(Vec<CgSize>, Vec<CgRect>)> {
    // SAFETY: per the contract.
    let (style, ids, stride) = unsafe { (m32_arg(cpu, 0), m32_arg(cpu, 2), m32_arg(cpu, 3)) };
    let style = STYLES.get(style)?;
    let h = host().filter(|_| n <= 1 << 20)?;
    let font = style_font(h, &lock(&style))?;
    let glyphs: Vec<u16> = (0..n)
        .map(|i| {
            // SAFETY: the guest's glyph IDs at its stride.
            let g = unsafe {
                m32_h(ids + i * if stride != 0 { stride } else { 2 })
                    .cast::<u16>()
                    .read_unaligned()
            };
            if g == 0xffff { 0 } else { g }
        })
        .collect();
    let mut adv = vec![CgSize::default(); glyphs.len()];
    let mut boxes = vec![CgRect::default(); glyphs.len()];
    // SAFETY: a font and buffers of `n` records each.
    unsafe {
        (h.ct.advances)(font.0, HORIZONTAL, glyphs.as_ptr(), adv.as_mut_ptr(), n.into());
        (h.ct.rects)(font.0, HORIZONTAL, glyphs.as_ptr(), boxes.as_mut_ptr(), n.into());
    }
    Some((adv, boxes))
}

m32_handlers! {
    /// ATSUGlyphGetIdealMetrics(style, count, glyphIDs, inputOffset, ATSGlyphIdealMetrics[]): i386 {advance,
    /// sideBearing, otherSideBearing} float points, 24 bytes.
    fn sp_atsu_glyph_get_ideal_metrics(vm, cpu) {
        let (n, out) = (m32_arg(cpu, 1), m32_arg(cpu, 4));
        let Some((adv, boxes)) = glyph_boxes(cpu, n) else { return m32_ok(cpu, PARAM_ERR) };
        if out != 0 {
            for (i, (a, b)) in adv.iter().zip(&boxes).enumerate() {
                let d = out + 24 * i as u32;
                let v = [a.width, 0.0, b.origin.x, 0.0, a.width - (b.origin.x + b.size.width), 0.0];
                for (k, &v) in v.iter().enumerate() {
                    wrf(d + 4 * k as u32, v);
                }
            }
        }
        m32_ok(cpu, NO_ERR)
    }

    /// ATSUGlyphGetScreenMetrics(style, count, glyphIDs, inputOffset, forcingAntiAlias, antiAliasSwitch,
    /// ATSGlyphScreenMetrics[]): i386 {deviceAdvance, topLeft, UInt32 height, UInt32 width, sideBearing,
    /// otherSideBearing}, 40 bytes, in whole pixels.
    fn sp_atsu_glyph_get_screen_metrics(vm, cpu) {
        let (n, out) = (m32_arg(cpu, 1), m32_arg(cpu, 6));
        let Some((adv, boxes)) = glyph_boxes(cpu, n) else { return m32_ok(cpu, PARAM_ERR) };
        if out != 0 {
            for (i, (a, b)) in adv.iter().zip(&boxes).enumerate() {
                let d = out + 40 * i as u32;
                let empty = b.size.width <= 0.0 || b.size.height <= 0.0;
                let left = if empty { 0.0 } else { b.origin.x.floor() };
                let top = if empty { 0.0 } else { (b.origin.y + b.size.height).ceil() };
                let w = if empty { 0 } else { ((b.origin.x + b.size.width).ceil() - left) as u32 };
                let ht = if empty { 0 } else { (top - b.origin.y.floor()) as u32 };
                let device = a.width.round();
                wrf(d, device);
                wrf(d + 4, 0.0);
                wrf(d + 8, left);
                wrf(d + 12, top);
                m32_wr(d + 16, ht);
                m32_wr(d + 20, w);
                wrf(d + 24, left);
                wrf(d + 28, 0.0);
                wrf(d + 32, device - (left + f64::from(w)));
                wrf(d + 36, 0.0);
            }
        }
        m32_ok(cpu, NO_ERR)
    }
}

pub static M32_ATSU_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_ATSFontFindFromName" => sp_ats_font_find_from_name,
    c"_ATSFontFindFromPostScriptName" => sp_ats_font_find_from_postscript_name,
    c"_ATSFontActivateFromMemory" => sp_ats_font_activate_from_memory,
    c"_ATSFontActivateFromFileReference" => sp_ats_font_activate_from_file_reference,
    c"_ATSFontGetHorizontalMetrics" => sp_ats_font_get_metrics,
    c"_ATSFontGetVerticalMetrics" => sp_ats_font_get_metrics,
    c"_ATSUCreateStyle" => sp_atsu_create_style,
    c"_ATSUDisposeStyle" => sp_atsu_dispose_style,
    c"_ATSUCreateAndCopyStyle" => sp_atsu_create_and_copy_style,
    c"_ATSUGetUnjustifiedBounds" => sp_atsu_get_unjustified_bounds,
    c"_GetFNum" => sp_get_f_num,
    c"_FMGetFontFamilyFromName" => sp_fm_get_font_family_from_name,
    c"_FMGetFontFamilyName" => sp_fm_get_font_family_name,
    c"_GetFontName" => sp_get_font_name,
    c"_FMGetFontFromFontFamilyInstance" => sp_fm_get_font_from_font_family_instance,
    c"_FMGetFontFamilyInstanceFromFont" => sp_fm_get_font_family_instance_from_font,
    c"_FMGetATSFontRefFromFont" => sp_identity,
    c"_FMGetFontFromATSFontRef" => sp_identity,
    c"_FMGetFontFamilyFromATSFontFamilyRef" => sp_fm_get_font_family_from_ats_font_family_ref,
    c"_FMGetATSFontFamilyRefFromFontFamily" => sp_fm_get_ats_font_family_ref_from_font_family,
    c"_GetAppFont" => sp_get_app_font,
    c"_GetSysFont" => sp_get_sys_font,
    c"_GetDefFontSize" => sp_get_def_font_size,
    c"_GetThemeFont" => sp_get_theme_font,
    c"_CGFontCreateWithPlatformFont" => sp_cg_font_create_with_platform_font,
    c"_ATSFontGetTable" => sp_ats_font_get_table,
    c"_ATSUGetGlyphInfo" => sp_atsu_get_glyph_info,
    c"_ATSUGetGlyphBounds" => sp_atsu_get_glyph_bounds,
    c"_ATSUSetFontFeatures" => sp_atsu_set_font_features,
    c"_CGFontGetGlyphsForUnichars" => sp_cg_font_get_glyphs_for_unichars,
    c"_CGFontGetGlyphsForUnicodes" => sp_cg_font_get_glyphs_for_unichars,
    c"_CGFontGetGlyphPath" => sp_cg_font_get_glyph_path,
    c"_CGFontGetHMetrics" => sp_cg_font_get_h_metrics,
    c"_ATSUSetAttributes" => sp_atsu_set_attributes,
    c"_ATSUCreateTextLayoutWithTextPtr" => sp_atsu_create_text_layout_with_text_ptr,
    c"_ATSUDisposeTextLayout" => sp_atsu_dispose_text_layout,
    c"_ATSUCreateTextLayout" => sp_atsu_create_text_layout,
    c"_ATSUSetTextPointerLocation" => sp_atsu_set_text_pointer_location,
    c"_ATSUSetRunStyle" => sp_atsu_set_run_style,
    c"_ATSUSetLayoutControls" => sp_atsu_set_layout_controls,
    c"_ATSUSetTransientFontMatching" => sp_atsu_set_transient_font_matching,
    c"_ATSUDrawText" => sp_atsu_draw_text,
    c"_ATSUDirectGetLayoutDataArrayPtrFromTextLayout" => sp_atsu_direct_get_layout_data_array_ptr,
    c"_ATSUDirectReleaseLayoutDataArrayPtr" => sp_atsu_direct_release_layout_data_array_ptr,
    c"_ATSUGlyphGetIdealMetrics" => sp_atsu_glyph_get_ideal_metrics,
    c"_ATSUGlyphGetScreenMetrics" => sp_atsu_glyph_get_screen_metrics,
};
