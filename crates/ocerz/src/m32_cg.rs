//! CoreGraphics calls whose i386 shapes the notation cannot carry (include/ocerz/m32.h).  Firefox 3.6 draws its
//! gradients, patterns and glyph outlines with them, through cairo's Quartz backend.
//!
//!   callbacks  CGFunctionCreate's and CGPatternCreate's callback structures are {version, two functions}, three
//!              words on i386 and three doublewords on arm64: crossed, CoreGraphics read a float of the guest's domain
//!              as the evaluate function and jumped to it.  The host gets m32's own callbacks, which call the guest's
//!              as guest code; a function's input and output values are floats there and doubles here.
//!   paths      CGPathApply hands its applier each element as {type, points}, the points floats on i386: crossed, the
//!              applier got the host's element, outside guest memory.
//!   private    two calls cairo declares itself, which no SDK does: CGContextSetCompositeOperation, whose Porter-Duff
//!              operators are CGContextSetBlendMode's from kCGBlendModeClear on, and CGContextSetCTM, a
//!              concatenation of the transform that takes the current one to the one asked for.
//!   provider   CGDataProviderCreate, Mac OS X 10.4's provider over {getBytes, skipBytes, rewind, release} callbacks,
//!              which 64-bit CoreGraphics dropped for CGDataProviderCreateSequential: SDL_image reads every image that
//!              comes from an SDL_RWops through one (Sauerbraten's textures), and got NULL.  The host's sequential
//!              provider calls the guest's functions, its bytes through guest memory.
//!   modes      CGDisplayBestModeForParameters and its refresh-rate sibling.  Today's CoreGraphics still has them, but
//!              they answer some large mode, not an exact match, even for a size CGDisplayAvailableModes lists (1280x800
//!              on a MacBook Air), and SDL 1.2 goes full screen only on an exact match: LinCity-NG, full screen by
//!              default, gave up.  m32 chooses among the available modes as Mac OS X did: that size and depth (exact),
//!              else the smallest at least that large and deep, the same depth first, else the current mode.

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

// TODO(port): C function-like macro `RET` at src/m32_cg.c:33

// TODO(port): C function-like macro `A` at src/m32_cg.c:34

// TODO(port): C function-like macro `HOST` at src/m32_cg.c:38

/// C `static typeof (CGFunctionCreate) * CGFunctionCreate_` (src/m32_cg.c:39).
static CGFUNCTIONCREATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGPatternCreate) * CGPatternCreate_` (src/m32_cg.c:39).
static CGPATTERNCREATE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGPathApply) * CGPathApply_` (src/m32_cg.c:39).
static CGPATHAPPLY_: core::sync::atomic::AtomicPtr<c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextSetBlendMode) * CGContextSetBlendMode_` (src/m32_cg.c:39).
static CGCONTEXTSETBLENDMODE_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextGetCTM) * CGContextGetCTM_` (src/m32_cg.c:40).
static CGCONTEXTGETCTM_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGContextConcatCTM) * CGContextConcatCTM_` (src/m32_cg.c:40).
static CGCONTEXTCONCATCTM_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGAffineTransformConcat) * CGAffineTransformConcat_` (src/m32_cg.c:40).
static CGAFFINETRANSFORMCONCAT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGAffineTransformInvert) * CGAffineTransformInvert_` (src/m32_cg.c:40).
static CGAFFINETRANSFORMINVERT_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static typeof (CGDataProviderCreateSequential) * CGDataProviderCreateSequential_` (src/m32_cg.c:41).
static CGDATAPROVIDERCREATESEQUENTIAL_: core::sync::atomic::AtomicPtr<c_void> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

// TODO(port): initializer at src/m32_cg.c:43
/// C `static pthread_once_t g_once` (src/m32_cg.c:43).
static G_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ok` (src/m32_cg.c:44).
static G_OK: AtomicI32 = AtomicI32::new(0);

/// Port of C `load` (src/m32_cg.c:45).
fn load() {
    todo!("port load")
}

// TODO(port): C macro L = ( fn ) ok &= ( fn ## _ = cg ? ( __typeof__ ( fn ) * ) dlsym ( cg , # fn ) : NULL ) != NULL (src/m32_cg.c:49)

/// Port of C `ready` (src/m32_cg.c:55).
fn ready() -> i32 {
    todo!("port ready")
}

/// Port of C `word_float` (src/m32_cg.c:61).
fn word_float(w: u32) -> f32 {
    todo!("port word_float")
}

/// C `Fn` (m32_cg.c:71).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Fn {
    pub vm: *mut Vm,
    pub info: u32,
    pub evaluate: u32,
    pub release: u32,
    pub buf: u32,
    pub nin: usize,
    pub nout: usize,
    pub lock: libc::pthread_mutex_t,
}

const _: () = {
    assert!(core::mem::offset_of!(Fn, vm) == 0);
    assert!(core::mem::offset_of!(Fn, info) == 8);
    assert!(core::mem::offset_of!(Fn, evaluate) == 12);
    assert!(core::mem::offset_of!(Fn, release) == 16);
    assert!(core::mem::offset_of!(Fn, buf) == 20);
    assert!(core::mem::offset_of!(Fn, nin) == 24);
    assert!(core::mem::offset_of!(Fn, nout) == 32);
    assert!(core::mem::offset_of!(Fn, lock) == 40);
    assert!(core::mem::size_of::<Fn>() == 104);
    assert!(core::mem::align_of::<Fn>() == 8);
};

impl Default for Fn {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `fn_evaluate` (src/m32_cg.c:78).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fn_evaluate(ctx: *mut c_void, in_: *const f64, out: *mut f64) {
    todo!("port fn_evaluate")
}

/// Port of C `fn_release` (src/m32_cg.c:92).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fn_release(ctx: *mut c_void) {
    todo!("port fn_release")
}

/// Port of C `sp_CGFunctionCreate` (src/m32_cg.c:102).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgfunction_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGFunctionCreate")
}

/// C `Pattern` (m32_cg.c:138).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Pattern {
    pub vm: *mut Vm,
    pub info: u32,
    pub draw: u32,
    pub release: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Pattern, vm) == 0);
    assert!(core::mem::offset_of!(Pattern, info) == 8);
    assert!(core::mem::offset_of!(Pattern, draw) == 12);
    assert!(core::mem::offset_of!(Pattern, release) == 16);
    assert!(core::mem::size_of::<Pattern>() == 24);
    assert!(core::mem::align_of::<Pattern>() == 8);
};

impl Default for Pattern {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `pattern_draw` (src/m32_cg.c:140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pattern_draw(ctx: *mut c_void, c: *mut c_void) {
    todo!("port pattern_draw")
}

/// Port of C `pattern_release` (src/m32_cg.c:147).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn pattern_release(ctx: *mut c_void) {
    todo!("port pattern_release")
}

/// Port of C `sp_CGPatternCreate` (src/m32_cg.c:155).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgpattern_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGPatternCreate")
}

/// C `PathWalk` (m32_cg.c:176).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PathWalk {
    pub vm: *mut Vm,
    pub info: u32,
    pub fn_: u32,
    pub el: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(PathWalk, vm) == 0);
    assert!(core::mem::offset_of!(PathWalk, info) == 8);
    assert!(core::mem::offset_of!(PathWalk, fn_) == 12);
    assert!(core::mem::offset_of!(PathWalk, el) == 16);
    assert!(core::mem::size_of::<PathWalk>() == 24);
    assert!(core::mem::align_of::<PathWalk>() == 8);
};

impl Default for PathWalk {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `path_element` (src/m32_cg.c:178).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn path_element(ctx: *mut c_void, el: *const c_void) {
    todo!("port path_element")
}

/// Port of C `sp_CGPathApply` (src/m32_cg.c:193).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgpath_apply(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGPathApply")
}

/// Port of C `sp_CGContextSetCompositeOperation` (src/m32_cg.c:208).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgcontext_set_composite_operation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGContextSetCompositeOperation")
}

/// Port of C `sp_CGContextSetCTM` (src/m32_cg.c:221).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgcontext_set_ctm(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGContextSetCTM")
}

/// C `Provider` (m32_cg.c:237).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Provider {
    pub vm: *mut Vm,
    pub info: u32,
    pub get: u32,
    pub skip: u32,
    pub rewind: u32,
    pub release: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Provider, vm) == 0);
    assert!(core::mem::offset_of!(Provider, info) == 8);
    assert!(core::mem::offset_of!(Provider, get) == 12);
    assert!(core::mem::offset_of!(Provider, skip) == 16);
    assert!(core::mem::offset_of!(Provider, rewind) == 20);
    assert!(core::mem::offset_of!(Provider, release) == 24);
    assert!(core::mem::size_of::<Provider>() == 32);
    assert!(core::mem::align_of::<Provider>() == 8);
};

impl Default for Provider {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `provider_get` (src/m32_cg.c:239).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn provider_get(ctx: *mut c_void, buffer: *mut c_void, count: usize) -> usize {
    todo!("port provider_get")
}

/// Port of C `provider_skip` (src/m32_cg.c:253).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn provider_skip(ctx: *mut c_void, count: i64) -> i64 {
    todo!("port provider_skip")
}

/// Port of C `provider_rewind` (src/m32_cg.c:261).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn provider_rewind(ctx: *mut c_void) {
    todo!("port provider_rewind")
}

/// Port of C `provider_release` (src/m32_cg.c:268).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn provider_release(ctx: *mut c_void) {
    todo!("port provider_release")
}

/// Port of C `sp_CGDataProviderCreate` (src/m32_cg.c:276).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgdata_provider_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGDataProviderCreate")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_cg.c:294:8)` (m32_cg.c:294).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GModeT {
    pub available: Option<unsafe extern "C" fn(u32) -> *const c_void>,
    pub current: Option<unsafe extern "C" fn(u32) -> *const c_void>,
    pub count: Option<unsafe extern "C" fn(*const c_void) -> i64>,
    pub at: Option<unsafe extern "C" fn(*const c_void, i64) -> *const c_void>,
    pub get: Option<unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void>,
    pub number: Option<unsafe extern "C" fn(*const c_void, i64, *mut c_void) -> u8>,
    pub string: Option<unsafe extern "C" fn(*const c_void, *const c_char, u32) -> *const c_void>,
}

const _: () = {
    assert!(core::mem::offset_of!(GModeT, available) == 0);
    assert!(core::mem::offset_of!(GModeT, current) == 8);
    assert!(core::mem::offset_of!(GModeT, count) == 16);
    assert!(core::mem::offset_of!(GModeT, at) == 24);
    assert!(core::mem::offset_of!(GModeT, get) == 32);
    assert!(core::mem::offset_of!(GModeT, number) == 40);
    assert!(core::mem::offset_of!(GModeT, string) == 48);
    assert!(core::mem::size_of::<GModeT>() == 56);
    assert!(core::mem::align_of::<GModeT>() == 8);
};

impl Default for GModeT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_cg.c:294:8) g_mode` (src/m32_cg.c:302).
static G_MODE: crate::util::RacyCell<GModeT> =
    // SAFETY: all-zero bytes are a valid `GModeT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `load_modes` (src/m32_cg.c:304).
fn load_modes() {
    todo!("port load_modes")
}

/// Port of C `mode_value` (src/m32_cg.c:319).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn mode_value(mode: *const c_void, key: *const c_void) -> i64 {
    todo!("port mode_value")
}

/// Port of C `best_mode` (src/m32_cg.c:328).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn best_mode(display: u32, bpp: i64, w: i64, h: i64, rate: f64, exact: *mut i32) -> *const c_void {
    todo!("port best_mode")
}

/// Port of C `sp_CGDisplayBestModeForParameters` (src/m32_cg.c:365).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgdisplay_best_mode_for_parameters(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGDisplayBestModeForParameters")
}

/// Port of C `sp_CGDisplayBestModeForParametersAndRefreshRate` (src/m32_cg.c:375).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cgdisplay_best_mode_for_parameters_and_refresh_rate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CGDisplayBestModeForParametersAndRefreshRate")
}

/// C `const M32SpecialEntry[9] m32_cg_specials`.
pub static M32_CG_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
