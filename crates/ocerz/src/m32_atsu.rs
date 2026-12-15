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

// TODO(port): C function-like macro `RET` at src/m32_atsu.c:39

// TODO(port): C function-like macro `A` at src/m32_atsu.c:40

/// C `NO_ERR` (src/m32_atsu.c).
const NO_ERR: i64 = 0;

/// C `PARAM_ERR` (src/m32_atsu.c).
const PARAM_ERR: i64 = -50;

/// C `FNF_ERR` (src/m32_atsu.c).
const FNF_ERR: i64 = -43;

/// C `INVALID_FONT` (src/m32_atsu.c).
const INVALID_FONT: i64 = -8796;

/// C `INVALID_LAYOUT` (src/m32_atsu.c).
const INVALID_LAYOUT: i64 = -8790;

/// C `FONT_BASE` (src/m32_atsu.c).
const FONT_BASE: i64 = 65536;

// TODO(port): C function-like macro `HOST` at src/m32_atsu.c:47

/// C `static typeof (CFStringCreateWithPascalString) * CFStringCreateWithPascalString_` (src/m32_atsu.c:48).
static CFSTRINGCREATEWITHPASCALSTRING_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFStringGetPascalString) * CFStringGetPascalString_` (src/m32_atsu.c:48).
static CFSTRINGGETPASCALSTRING_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCreateUIFontForLanguage) * CTFontCreateUIFontForLanguage_` (src/m32_atsu.c:48).
static CTFONTCREATEUIFONTFORLANGUAGE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetSymbolicTraits) * CTFontGetSymbolicTraits_` (src/m32_atsu.c:49).
static CTFONTGETSYMBOLICTRAITS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFStringCreateWithCString) * CFStringCreateWithCString_` (src/m32_atsu.c:49).
static CFSTRINGCREATEWITHCSTRING_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCopyTable) * CTFontCopyTable_` (src/m32_atsu.c:49).
static CTFONTCOPYTABLE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFDataGetLength) * CFDataGetLength_` (src/m32_atsu.c:49).
static CFDATAGETLENGTH_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFDataGetBytePtr) * CFDataGetBytePtr_` (src/m32_atsu.c:50).
static CFDATAGETBYTEPTR_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFStringCreateWithCharacters) * CFStringCreateWithCharacters_` (src/m32_atsu.c:51).
static CFSTRINGCREATEWITHCHARACTERS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFStringCompare) * CFStringCompare_` (src/m32_atsu.c:51).
static CFSTRINGCOMPARE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFRelease) * CFRelease_` (src/m32_atsu.c:51).
static CFRELEASE_: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFDataCreate) * CFDataCreate_` (src/m32_atsu.c:51).
static CFDATACREATE_: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFAttributedStringCreateMutable) * CFAttributedStringCreateMutable_` (src/m32_atsu.c:52).
static CFATTRIBUTEDSTRINGCREATEMUTABLE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFAttributedStringReplaceString) * CFAttributedStringReplaceString_` (src/m32_atsu.c:52).
static CFATTRIBUTEDSTRINGREPLACESTRING_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFAttributedStringSetAttribute) * CFAttributedStringSetAttribute_` (src/m32_atsu.c:52).
static CFATTRIBUTEDSTRINGSETATTRIBUTE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFArrayGetCount) * CFArrayGetCount_` (src/m32_atsu.c:53).
static CFARRAYGETCOUNT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFArrayGetValueAtIndex) * CFArrayGetValueAtIndex_` (src/m32_atsu.c:53).
static CFARRAYGETVALUEATINDEX_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CFNumberCreate) * CFNumberCreate_` (src/m32_atsu.c:53).
static CFNUMBERCREATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGDataProviderCreateWithCFData) * CGDataProviderCreateWithCFData_` (src/m32_atsu.c:54).
static CGDATAPROVIDERCREATEWITHCFDATA_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGDataProviderRelease) * CGDataProviderRelease_` (src/m32_atsu.c:54).
static CGDATAPROVIDERRELEASE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGFontCreateWithDataProvider) * CGFontCreateWithDataProvider_` (src/m32_atsu.c:54).
static CGFONTCREATEWITHDATAPROVIDER_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGFontCopyPostScriptName) * CGFontCopyPostScriptName_` (src/m32_atsu.c:55).
static CGFONTCOPYPOSTSCRIPTNAME_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGFontRelease) * CGFontRelease_` (src/m32_atsu.c:55).
static CGFONTRELEASE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGColorCreateSRGB) * CGColorCreateSRGB_` (src/m32_atsu.c:55).
static CGCOLORCREATESRGB_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGColorRelease) * CGColorRelease_` (src/m32_atsu.c:55).
static CGCOLORRELEASE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSaveGState) * CGContextSaveGState_` (src/m32_atsu.c:56).
static CGCONTEXTSAVEGSTATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextRestoreGState) * CGContextRestoreGState_` (src/m32_atsu.c:56).
static CGCONTEXTRESTOREGSTATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetTextMatrix) * CGContextSetTextMatrix_` (src/m32_atsu.c:56).
static CGCONTEXTSETTEXTMATRIX_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetTextPosition) * CGContextSetTextPosition_` (src/m32_atsu.c:56).
static CGCONTEXTSETTEXTPOSITION_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontManagerRegisterGraphicsFont) * CTFontManagerRegisterGraphicsFont_` (src/m32_atsu.c:57).
static CTFONTMANAGERREGISTERGRAPHICSFONT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCreateWithName) * CTFontCreateWithName_` (src/m32_atsu.c:57).
static CTFONTCREATEWITHNAME_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCreateCopyWithSymbolicTraits) * CTFontCreateCopyWithSymbolicTraits_` (src/m32_atsu.c:57).
static CTFONTCREATECOPYWITHSYMBOLICTRAITS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCopyPostScriptName) * CTFontCopyPostScriptName_` (src/m32_atsu.c:58).
static CTFONTCOPYPOSTSCRIPTNAME_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCopyFullName) * CTFontCopyFullName_` (src/m32_atsu.c:58).
static CTFONTCOPYFULLNAME_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCopyFamilyName) * CTFontCopyFamilyName_` (src/m32_atsu.c:58).
static CTFONTCOPYFAMILYNAME_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetAscent) * CTFontGetAscent_` (src/m32_atsu.c:59).
static CTFONTGETASCENT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetDescent) * CTFontGetDescent_` (src/m32_atsu.c:59).
static CTFONTGETDESCENT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetLeading) * CTFontGetLeading_` (src/m32_atsu.c:59).
static CTFONTGETLEADING_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetCapHeight) * CTFontGetCapHeight_` (src/m32_atsu.c:59).
static CTFONTGETCAPHEIGHT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetXHeight) * CTFontGetXHeight_` (src/m32_atsu.c:60).
static CTFONTGETXHEIGHT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetSlantAngle) * CTFontGetSlantAngle_` (src/m32_atsu.c:60).
static CTFONTGETSLANTANGLE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetUnderlinePosition) * CTFontGetUnderlinePosition_` (src/m32_atsu.c:60).
static CTFONTGETUNDERLINEPOSITION_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetUnderlineThickness) * CTFontGetUnderlineThickness_` (src/m32_atsu.c:61).
static CTFONTGETUNDERLINETHICKNESS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetBoundingBox) * CTFontGetBoundingBox_` (src/m32_atsu.c:61).
static CTFONTGETBOUNDINGBOX_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetGlyphsForCharacters) * CTFontGetGlyphsForCharacters_` (src/m32_atsu.c:61).
static CTFONTGETGLYPHSFORCHARACTERS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetAdvancesForGlyphs) * CTFontGetAdvancesForGlyphs_` (src/m32_atsu.c:62).
static CTFONTGETADVANCESFORGLYPHS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontGetBoundingRectsForGlyphs) * CTFontGetBoundingRectsForGlyphs_` (src/m32_atsu.c:62).
static CTFONTGETBOUNDINGRECTSFORGLYPHS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTLineCreateWithAttributedString) * CTLineCreateWithAttributedString_` (src/m32_atsu.c:63).
static CTLINECREATEWITHATTRIBUTEDSTRING_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTLineDraw) * CTLineDraw_` (src/m32_atsu.c:63).
static CTLINEDRAW_: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTLineGetGlyphRuns) * CTLineGetGlyphRuns_` (src/m32_atsu.c:63).
static CTLINEGETGLYPHRUNS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTLineGetTypographicBounds) * CTLineGetTypographicBounds_` (src/m32_atsu.c:63).
static CTLINEGETTYPOGRAPHICBOUNDS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTRunGetGlyphCount) * CTRunGetGlyphCount_` (src/m32_atsu.c:64).
static CTRUNGETGLYPHCOUNT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTRunGetGlyphs) * CTRunGetGlyphs_` (src/m32_atsu.c:64).
static CTRUNGETGLYPHS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTRunGetPositions) * CTRunGetPositions_` (src/m32_atsu.c:64).
static CTRUNGETPOSITIONS_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTRunGetStringIndices) * CTRunGetStringIndices_` (src/m32_atsu.c:64).
static CTRUNGETSTRINGINDICES_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCreateWithGraphicsFont) * CTFontCreateWithGraphicsFont_` (src/m32_atsu.c:65).
static CTFONTCREATEWITHGRAPHICSFONT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CTFontCreatePathForGlyph) * CTFontCreatePathForGlyph_` (src/m32_atsu.c:65).
static CTFONTCREATEPATHFORGLYPH_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGFontGetAscent) * CGFontGetAscent_` (src/m32_atsu.c:65).
static CGFONTGETASCENT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGFontGetDescent) * CGFontGetDescent_` (src/m32_atsu.c:65).
static CGFONTGETDESCENT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGFontGetLeading) * CGFontGetLeading_` (src/m32_atsu.c:66).
static CGFONTGETLEADING_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static CFStringRef k_font` (src/m32_atsu.c:67).
static K_FONT: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static CFStringRef k_color` (src/m32_atsu.c:67).
static K_COLOR: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static CFStringRef k_underline` (src/m32_atsu.c:67).
static K_UNDERLINE: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

// TODO(port): initializer at src/m32_atsu.c:69
/// C `static pthread_once_t g_once` (src/m32_atsu.c:69).
static G_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ok` (src/m32_atsu.c:70).
static G_OK: AtomicI32 = AtomicI32::new(0);

/// Port of C `load` (src/m32_atsu.c:71).
fn load() {
    todo!("port load")
}

// TODO(port): C macro L = ( h , fn ) ok &= ( fn ## _ = ( __typeof__ ( fn ) * ) dlsym ( h , # fn ) ) != NULL (src/m32_atsu.c:77)

/// Port of C `ready` (src/m32_atsu.c:112).
fn ready() -> i32 {
    todo!("port ready")
}

/// Port of C `release` (src/m32_atsu.c:117).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn release(cf: *const c_void) {
    todo!("port release")
}

/// C `static CFStringRef[512] g_fonts` (src/m32_atsu.c:125).
static G_FONTS: crate::util::RacyCell<[*const c_void; 512]> =
    // SAFETY: all-zero bytes are a valid `[*const c_void; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nfonts` (src/m32_atsu.c:126).
static G_NFONTS: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/m32_atsu.c:127
/// C `static pthread_mutex_t g_font_lock` (src/m32_atsu.c:127).
static G_FONT_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `font_id` (src/m32_atsu.c:129).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn font_id(ps: *const c_void) -> u32 {
    todo!("port font_id")
}

/// Port of C `font_at` (src/m32_atsu.c:144).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn font_at(id: u32, size: f64) -> *const c_void {
    todo!("port font_at")
}

/// Port of C `same` (src/m32_atsu.c:153).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn same(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port same")
}

/// Port of C `find` (src/m32_atsu.c:160).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find(name: *const c_void, postscript_only: i32) -> u32 {
    todo!("port find")
}

/// Port of C `sp_ATSFontFindFromName` (src/m32_atsu.c:173).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsfont_find_from_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSFontFindFromName")
}

/// C `FAMILY_BASE` (src/m32_atsu.c).
const FAMILY_BASE: i64 = 1024;

/// C `INVALID_FAMILY` (src/m32_atsu.c).
const INVALID_FAMILY: i64 = -1;

/// C `FM_INVALID_FAMILY_ERR` (src/m32_atsu.c).
const FM_INVALID_FAMILY_ERR: i64 = -985;

/// C `FM_INVALID_FONT_ERR` (src/m32_atsu.c).
const FM_INVALID_FONT_ERR: i64 = -986;

// TODO(port): initializer at src/m32_atsu.c:178
/// C `static const char *const[24] g_classic` (src/m32_atsu.c:178).
static G_CLASSIC: crate::util::RacyCell<[*const c_char; 24]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 24]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static CFStringRef[256] g_families` (src/m32_atsu.c:180).
static G_FAMILIES: crate::util::RacyCell<[*const c_void; 256]> =
    // SAFETY: all-zero bytes are a valid `[*const c_void; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nfamilies` (src/m32_atsu.c:181).
static G_NFAMILIES: AtomicI32 = AtomicI32::new(0);

/// Port of C `system_family` (src/m32_atsu.c:185).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn system_family() -> *const c_void {
    todo!("port system_family")
}

/// Port of C `family_name` (src/m32_atsu.c:207).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn family_name(id: i32) -> *const c_void {
    todo!("port family_name")
}

/// Port of C `family_id` (src/m32_atsu.c:226).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn family_id(name: *const c_void) -> i32 {
    todo!("port family_id")
}

/// Port of C `pascal_in` (src/m32_atsu.c:264).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pascal_in(g: u32) -> *const c_void {
    todo!("port pascal_in")
}

/// Port of C `pascal_out` (src/m32_atsu.c:268).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pascal_out(s: *const c_void, g: u32) {
    todo!("port pascal_out")
}

/// Port of C `sp_GetFNum` (src/m32_atsu.c:278).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_fnum(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetFNum")
}

/// Port of C `sp_FMGetFontFamilyFromName` (src/m32_atsu.c:288).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fmget_font_family_from_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FMGetFontFamilyFromName")
}

/// Port of C `sp_FMGetFontFamilyName` (src/m32_atsu.c:296).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fmget_font_family_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FMGetFontFamilyName")
}

/// Port of C `sp_GetFontName` (src/m32_atsu.c:303).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_font_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetFontName")
}

/// Port of C `sp_FMGetFontFromFontFamilyInstance` (src/m32_atsu.c:312).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fmget_font_from_font_family_instance(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FMGetFontFromFontFamilyInstance")
}

/// Port of C `sp_FMGetFontFamilyInstanceFromFont` (src/m32_atsu.c:337).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fmget_font_family_instance_from_font(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FMGetFontFamilyInstanceFromFont")
}

/// Port of C `sp_FMGetFontFamilyFromATSFontFamilyRef` (src/m32_atsu.c:357).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fmget_font_family_from_atsfont_family_ref(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FMGetFontFamilyFromATSFontFamilyRef")
}

/// Port of C `sp_FMGetATSFontFamilyRefFromFontFamily` (src/m32_atsu.c:370).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fmget_atsfont_family_ref_from_font_family(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FMGetATSFontFamilyRefFromFontFamily")
}

/// Port of C `sp_CGFontCreateWithPlatformFont` (src/m32_atsu.c:383).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgfont_create_with_platform_font(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGFontCreateWithPlatformFont")
}

/// Port of C `sp_ATSFontGetTable` (src/m32_atsu.c:401).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsfont_get_table(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSFontGetTable")
}

/// Port of C `ct_font` (src/m32_atsu.c:429).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ct_font(cg: u32, size: f64) -> *const c_void {
    todo!("port ct_font")
}

/// Port of C `sp_CGFontGetGlyphsForUnichars` (src/m32_atsu.c:435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgfont_get_glyphs_for_unichars(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGFontGetGlyphsForUnichars")
}

/// Port of C `sp_CGFontGetGlyphPath` (src/m32_atsu.c:450).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgfont_get_glyph_path(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGFontGetGlyphPath")
}

/// Port of C `sp_CGFontGetHMetrics` (src/m32_atsu.c:464).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgfont_get_hmetrics(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGFontGetHMetrics")
}

/// Port of C `sp_identity` (src/m32_atsu.c:482).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_identity(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_identity")
}

/// Port of C `sp_GetAppFont` (src/m32_atsu.c:483).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_app_font(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetAppFont")
}

/// Port of C `sp_GetSysFont` (src/m32_atsu.c:484).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_sys_font(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetSysFont")
}

/// Port of C `sp_GetDefFontSize` (src/m32_atsu.c:485).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_def_font_size(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetDefFontSize")
}

/// Port of C `sp_GetThemeFont` (src/m32_atsu.c:488).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_theme_font(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetThemeFont")
}

/// Port of C `sp_ATSFontFindFromPostScriptName` (src/m32_atsu.c:511).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsfont_find_from_post_script_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSFontFindFromPostScriptName")
}

/// Port of C `activate` (src/m32_atsu.c:515).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn activate(data: *const c_void, len: u32, gout: u32) -> i32 {
    todo!("port activate")
}

/// Port of C `sp_ATSFontActivateFromMemory` (src/m32_atsu.c:535).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsfont_activate_from_memory(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSFontActivateFromMemory")
}

/// Port of C `sp_ATSFontActivateFromFileReference` (src/m32_atsu.c:540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsfont_activate_from_file_reference(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSFontActivateFromFileReference")
}

/// Port of C `wrf` (src/m32_atsu.c:558).
fn wrf(g: u32, d: f64) {
    todo!("port wrf")
}

/// Port of C `font_metrics` (src/m32_atsu.c:563).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn font_metrics(cpu: *mut Cpu) -> i32 {
    todo!("port font_metrics")
}

/// Port of C `sp_ATSFontGetHorizontalMetrics` (src/m32_atsu.c:586).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsfont_get_horizontal_metrics(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSFontGetHorizontalMetrics")
}

/// Port of C `sp_ATSFontGetVerticalMetrics` (src/m32_atsu.c:587).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsfont_get_vertical_metrics(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSFontGetVerticalMetrics")
}

/// C `AtsuStyle` (m32_atsu.c:591).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AtsuStyle {
    pub font: u32,
    pub size: f64,
    pub bold: i32,
    pub italic: i32,
    pub underline: i32,
    pub colored: i32,
    pub rgba: [f32; 4],
}

const _: () = {
    assert!(core::mem::offset_of!(AtsuStyle, font) == 0);
    assert!(core::mem::offset_of!(AtsuStyle, size) == 8);
    assert!(core::mem::offset_of!(AtsuStyle, bold) == 16);
    assert!(core::mem::offset_of!(AtsuStyle, italic) == 20);
    assert!(core::mem::offset_of!(AtsuStyle, underline) == 24);
    assert!(core::mem::offset_of!(AtsuStyle, colored) == 28);
    assert!(core::mem::offset_of!(AtsuStyle, rgba) == 32);
    assert!(core::mem::size_of::<AtsuStyle>() == 48);
    assert!(core::mem::align_of::<AtsuStyle>() == 8);
};

impl Default for AtsuStyle {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `style_font` (src/m32_atsu.c:598).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn style_font(s: *const AtsuStyle) -> *const c_void {
    todo!("port style_font")
}

/// Port of C `sp_ATSUCreateStyle` (src/m32_atsu.c:609).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsucreate_style(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUCreateStyle")
}

/// Port of C `sp_ATSUCreateAndCopyStyle` (src/m32_atsu.c:619).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsucreate_and_copy_style(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUCreateAndCopyStyle")
}

/// Port of C `sp_ATSUDisposeStyle` (src/m32_atsu.c:633).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsudispose_style(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUDisposeStyle")
}

/// Port of C `sp_ATSUSetAttributes` (src/m32_atsu.c:639).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuset_attributes(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUSetAttributes")
}

/// C `AtsuLayout` (m32_atsu.c:674).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AtsuLayout {
    pub text: u32,
    pub offset: u32,
    pub length: u32,
    pub runs: u32,
    pub run_len: *mut u32,
    pub run_style: *mut *mut AtsuStyle,
    pub ctx: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(AtsuLayout, text) == 0);
    assert!(core::mem::offset_of!(AtsuLayout, offset) == 4);
    assert!(core::mem::offset_of!(AtsuLayout, length) == 8);
    assert!(core::mem::offset_of!(AtsuLayout, runs) == 12);
    assert!(core::mem::offset_of!(AtsuLayout, run_len) == 16);
    assert!(core::mem::offset_of!(AtsuLayout, run_style) == 24);
    assert!(core::mem::offset_of!(AtsuLayout, ctx) == 32);
    assert!(core::mem::size_of::<AtsuLayout>() == 40);
    assert!(core::mem::align_of::<AtsuLayout>() == 8);
};

impl Default for AtsuLayout {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `range_start` (src/m32_atsu.c:681).
fn range_start(o: u32) -> u32 {
    todo!("port range_start")
}

/// Port of C `sp_ATSUCreateTextLayoutWithTextPtr` (src/m32_atsu.c:685).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsucreate_text_layout_with_text_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUCreateTextLayoutWithTextPtr")
}

/// Port of C `sp_ATSUCreateTextLayout` (src/m32_atsu.c:709).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsucreate_text_layout(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUCreateTextLayout")
}

/// Port of C `sp_ATSUSetTextPointerLocation` (src/m32_atsu.c:719).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuset_text_pointer_location(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUSetTextPointerLocation")
}

/// Port of C `sp_ATSUSetRunStyle` (src/m32_atsu.c:730).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuset_run_style(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUSetRunStyle")
}

/// Port of C `sp_ATSUDisposeTextLayout` (src/m32_atsu.c:758).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsudispose_text_layout(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUDisposeTextLayout")
}

/// Port of C `sp_ATSUSetLayoutControls` (src/m32_atsu.c:770).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuset_layout_controls(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUSetLayoutControls")
}

/// Port of C `sp_ATSUSetTransientFontMatching` (src/m32_atsu.c:781).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuset_transient_font_matching(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUSetTransientFontMatching")
}

/// Port of C `make_line` (src/m32_atsu.c:784).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn make_line(l: *const AtsuLayout, from: u32, count: u32) -> *const c_void {
    todo!("port make_line")
}

/// Port of C `sp_ATSUGetUnjustifiedBounds` (src/m32_atsu.c:824).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuget_unjustified_bounds(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUGetUnjustifiedBounds")
}

/// Port of C `style_at` (src/m32_atsu.c:843).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn style_at(l: *const AtsuLayout, at: u32) -> u32 {
    todo!("port style_at")
}

/// Port of C `sp_ATSUGetGlyphInfo` (src/m32_atsu.c:858).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuget_glyph_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUGetGlyphInfo")
}

/// Port of C `sp_ATSUGetGlyphBounds` (src/m32_atsu.c:911).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuget_glyph_bounds(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUGetGlyphBounds")
}

/// Port of C `sp_ATSUSetFontFeatures` (src/m32_atsu.c:932).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuset_font_features(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUSetFontFeatures")
}

/// Port of C `sp_ATSUDrawText` (src/m32_atsu.c:935).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsudraw_text(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUDrawText")
}

/// Port of C `put_record` (src/m32_atsu.c:956).
fn put_record(d: u32, glyph: u16, flags: u32, offset: u32, x: f64) {
    todo!("port put_record")
}

/// Port of C `sp_ATSUDirectGetLayoutDataArrayPtrFromTextLayout` (src/m32_atsu.c:965).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsudirect_get_layout_data_array_ptr_from_text_layout(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUDirectGetLayoutDataArrayPtrFromTextLayout")
}

/// Port of C `sp_ATSUDirectReleaseLayoutDataArrayPtr` (src/m32_atsu.c:1011).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsudirect_release_layout_data_array_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUDirectReleaseLayoutDataArrayPtr")
}

/// Port of C `glyph_boxes` (src/m32_atsu.c:1023).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn glyph_boxes(
    cpu: *mut Cpu,
    n: u32,
    font: *mut *const c_void,
    glyphs: *mut *mut u16,
    adv: *mut *mut c_void,
    box_: *mut *mut c_void,
) -> i32 {
    todo!("port glyph_boxes")
}

/// Port of C `glyph_boxes_free` (src/m32_atsu.c:1041).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn glyph_boxes_free(font: *const c_void, glyphs: *mut u16, adv: *mut c_void, box_: *mut c_void) {
    todo!("port glyph_boxes_free")
}

/// Port of C `sp_ATSUGlyphGetIdealMetrics` (src/m32_atsu.c:1050).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuglyph_get_ideal_metrics(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUGlyphGetIdealMetrics")
}

/// Port of C `sp_ATSUGlyphGetScreenMetrics` (src/m32_atsu.c:1071).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_atsuglyph_get_screen_metrics(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ATSUGlyphGetScreenMetrics")
}

/// C `const M32SpecialEntry[47] m32_atsu_specials`.
pub static M32_ATSU_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
