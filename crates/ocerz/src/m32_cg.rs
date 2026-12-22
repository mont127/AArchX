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

use crate::cpu::Cpu;
use crate::m32::{M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_handle::{m32_handle, m32_host};
use crate::m32_mem::{m32_free, m32_malloc};
use crate::vm::Vm;
use crate::{m32_handlers, m32_table};
use core::ffi::{CStr, c_char, c_void};
use std::sync::{LazyLock, Mutex, PoisonError};

type P = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Affine([f64; 6]);

#[repr(C)]
struct FunctionCallbacks {
    version: u32,
    evaluate: unsafe extern "C" fn(P, *const f64, *mut f64),
    release: unsafe extern "C" fn(P),
}

#[repr(C)]
struct PatternCallbacks {
    version: u32,
    draw: unsafe extern "C" fn(P, P),
    release: unsafe extern "C" fn(P),
}

#[repr(C)]
struct SequentialCallbacks {
    version: u32,
    get: unsafe extern "C" fn(P, *mut u8, usize) -> usize,
    skip: unsafe extern "C" fn(P, i64) -> i64,
    rewind: unsafe extern "C" fn(P),
    release: unsafe extern "C" fn(P),
}

#[repr(C)]
struct PathElement {
    ty: i32,
    points: *const [f64; 2],
}

// ---- the host functions, looked up once (ocerz links no frameworks) ----

struct Cg {
    function_create: unsafe extern "C" fn(P, usize, *const f64, usize, *const f64, *const FunctionCallbacks) -> P,
    pattern_create: unsafe extern "C" fn(P, Rect, Affine, f64, f64, i32, bool, *const PatternCallbacks) -> P,
    path_apply: unsafe extern "C" fn(P, P, unsafe extern "C" fn(P, *const PathElement)),
    set_blend_mode: unsafe extern "C" fn(P, i32),
    get_ctm: unsafe extern "C" fn(P) -> Affine,
    concat_ctm: unsafe extern "C" fn(P, Affine),
    concat: unsafe extern "C" fn(Affine, Affine) -> Affine,
    invert: unsafe extern "C" fn(Affine) -> Affine,
    provider_create: unsafe extern "C" fn(P, *const SequentialCallbacks) -> P,
}

fn open_cg() -> P {
    // SAFETY: a fixed path.
    unsafe {
        libc::dlopen(
            c"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics".as_ptr(),
            libc::RTLD_LAZY | libc::RTLD_LOCAL,
        )
    }
}

/// # Safety
///
/// `F` the symbol's function pointer type.
unsafe fn lookup<F: Copy>(lib: P, name: &CStr) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<P>()) };
    // SAFETY: a C string.
    let f = unsafe { libc::dlsym(lib, name.as_ptr()) };
    // SAFETY: per the contract.
    (!f.is_null()).then(|| unsafe { core::mem::transmute_copy(&f) })
}

static CG: LazyLock<Option<Cg>> = LazyLock::new(|| {
    let cg = open_cg();
    if cg.is_null() {
        return None;
    }
    // SAFETY: CoreGraphics' functions of these types.
    unsafe {
        Some(Cg {
            function_create: lookup(cg, c"CGFunctionCreate")?,
            pattern_create: lookup(cg, c"CGPatternCreate")?,
            path_apply: lookup(cg, c"CGPathApply")?,
            set_blend_mode: lookup(cg, c"CGContextSetBlendMode")?,
            get_ctm: lookup(cg, c"CGContextGetCTM")?,
            concat_ctm: lookup(cg, c"CGContextConcatCTM")?,
            concat: lookup(cg, c"CGAffineTransformConcat")?,
            invert: lookup(cg, c"CGAffineTransformInvert")?,
            provider_create: lookup(cg, c"CGDataProviderCreateSequential")?,
        })
    }
});

fn word_float(w: u32) -> f64 {
    f32::from_bits(w).into()
}

fn handle_of(p: P) -> u32 {
    // SAFETY: an object of the host's, or null.
    unsafe { m32_handle(p) }
}

/// Calls guest function `f` with `args`.
///
/// # Safety
///
/// `vm` live.
unsafe fn call(vm: *mut Vm, f: u32, args: &[u32]) -> u32 {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe { crate::m32_callback::m32_call(vm, f, args.as_ptr(), args.len() as i32, none, core::ptr::null_mut()) }
}

fn guest_floats(g: u32) -> *mut f32 {
    m32_h(g).cast()
}

// ---- CGFunctionCreate(void *info, size_t domainDimension, const CGFloat *domain, size_t rangeDimension,
//      const CGFloat *range, const CGFunctionCallbacks *callbacks) ----

struct Function {
    vm: *mut Vm,
    info: u32,
    evaluate: u32,
    release: u32,
    /// The input floats, then the output's.
    buf: u32,
    nin: usize,
    nout: usize,
    /// One buf, and CoreGraphics may evaluate on any thread.
    lock: Mutex<()>,
}

unsafe extern "C" fn fn_evaluate(ctx: P, input: *const f64, out: *mut f64) {
    // SAFETY: the Function made for this object, and CoreGraphics' arrays.
    unsafe {
        let f = &*ctx.cast::<Function>();
        let _held = f.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let g = guest_floats(f.buf);
        for i in 0..f.nin {
            g.add(i).write_unaligned(*input.add(i) as f32);
        }
        core::ptr::write_bytes(g.add(f.nin), 0, f.nout);
        call(f.vm, f.evaluate, &[f.info, f.buf, f.buf + 4 * f.nin as u32]);
        for i in 0..f.nout {
            *out.add(i) = g.add(f.nin + i).read_unaligned().into();
        }
    }
}

unsafe extern "C" fn fn_release(ctx: P) {
    // SAFETY: the Function boxed for this object.
    unsafe {
        let f = Box::from_raw(ctx.cast::<Function>());
        if f.release != 0 {
            call(f.vm, f.release, &[f.info]);
        }
        m32_free(f.buf);
    }
}

// ---- CGPatternCreate(void *info, CGRect bounds, CGAffineTransform matrix, CGFloat xStep, CGFloat yStep,
//      CGPatternTiling, bool isColored, const CGPatternCallbacks *callbacks): words 0, 1-4, 5-10, 11..15 ----

struct Pattern {
    vm: *mut Vm,
    info: u32,
    draw: u32,
    release: u32,
}

unsafe extern "C" fn pattern_draw(ctx: P, c: P) {
    // SAFETY: the Pattern made for this object.
    unsafe {
        let p = &*ctx.cast::<Pattern>();
        if p.draw != 0 {
            call(p.vm, p.draw, &[p.info, handle_of(c)]);
        }
    }
}

unsafe extern "C" fn pattern_release(ctx: P) {
    // SAFETY: the Pattern boxed for this object.
    unsafe {
        let p = Box::from_raw(ctx.cast::<Pattern>());
        if p.release != 0 {
            call(p.vm, p.release, &[p.info]);
        }
    }
}

// ---- CGPathApply(CGPathRef, void *info, CGPathApplierFunction): each element copied into a guest one, 8 bytes and
//      then its points, up to 3 ----

struct PathWalk {
    vm: *mut Vm,
    info: u32,
    f: u32,
    el: u32,
}

unsafe extern "C" fn path_element(ctx: P, el: *const PathElement) {
    // SAFETY: the walk of CGPathApply, and its element.
    unsafe {
        let w = &*ctx.cast::<PathWalk>();
        let el = &*el;
        let n = match el.ty {
            2 => 2, // kCGPathElementAddQuadCurveToPoint
            3 => 3, // kCGPathElementAddCurveToPoint
            4 => 0, // kCGPathElementCloseSubpath
            _ => 1,
        };
        let pts = guest_floats(w.el + 8);
        for i in 0..n {
            let [x, y] = *el.points.add(i);
            pts.add(2 * i).write_unaligned(x as f32);
            pts.add(2 * i + 1).write_unaligned(y as f32);
        }
        m32_wr(w.el, el.ty as u32);
        m32_wr(w.el + 4, w.el + 8);
        call(w.vm, w.f, &[w.info, w.el]);
    }
}

// ---- CGDataProviderCreate(void *info, const CGDataProviderCallbacks *callbacks): getBytes(info, buffer, count)
//      returns the bytes it read, skipBytes(info, count) and rewind(info) return nothing, release(info) ----

struct Provider {
    vm: *mut Vm,
    info: u32,
    get: u32,
    skip: u32,
    rewind: u32,
    release: u32,
}

unsafe extern "C" fn provider_get(ctx: P, buffer: *mut u8, count: usize) -> usize {
    // SAFETY: the Provider made for this object, and CoreGraphics' buffer.
    unsafe {
        let p = &*ctx.cast::<Provider>();
        let want = count.min(1 << 20) as u32;
        let g = if want != 0 { m32_malloc(want) } else { 0 };
        if g == 0 {
            return 0;
        }
        let mut n = call(p.vm, p.get, &[p.info, g, want]);
        if n > want {
            n = 0; // a failure the guest reported as (size_t)-1, or nonsense
        }
        core::ptr::copy_nonoverlapping(m32_h(g).cast::<u8>(), buffer, n as usize);
        m32_free(g);
        n as usize
    }
}

unsafe extern "C" fn provider_skip(ctx: P, count: i64) -> i64 {
    // SAFETY: the Provider made for this object.
    unsafe {
        let p = &*ctx.cast::<Provider>();
        if p.skip != 0 && count > 0 {
            call(p.vm, p.skip, &[p.info, count as u32]);
        }
    }
    count
}

unsafe extern "C" fn provider_rewind(ctx: P) {
    // SAFETY: the Provider made for this object.
    unsafe {
        let p = &*ctx.cast::<Provider>();
        if p.rewind != 0 {
            call(p.vm, p.rewind, &[p.info]);
        }
    }
}

unsafe extern "C" fn provider_release(ctx: P) {
    // SAFETY: the Provider boxed for this object.
    unsafe {
        let p = Box::from_raw(ctx.cast::<Provider>());
        if p.release != 0 {
            call(p.vm, p.release, &[p.info]);
        }
    }
}

// ---- CGDisplayBestModeForParameters(display, bpp, width, height, boolean_t *exact) and the one with a refresh rate
//      (a double) before exact; the dictionary calls are not in today's SDK headers ----

struct Modes {
    available: unsafe extern "C" fn(u32) -> P,
    current: Option<unsafe extern "C" fn(u32) -> P>,
    count: unsafe extern "C" fn(P) -> i64,
    at: unsafe extern "C" fn(P, i64) -> P,
    get: unsafe extern "C" fn(P, P) -> P,
    number: unsafe extern "C" fn(P, i64, *mut i64) -> u8,
    /// The dictionaries' keys: width, height, depth and refresh rate.
    keys: [usize; 4],
}

static MODES: LazyLock<Option<Modes>> = LazyLock::new(|| {
    let cg = open_cg();
    if cg.is_null() {
        return None;
    }
    let cf = libc::RTLD_DEFAULT;
    type Make = unsafe extern "C" fn(P, *const c_char, u32) -> P;
    // SAFETY: CoreGraphics' and CoreFoundation's functions of these types.
    unsafe {
        let string: Make = lookup(cf, c"CFStringCreateWithCString")?;
        let key = |name: &CStr| string(core::ptr::null_mut(), name.as_ptr(), 0x0600) as usize; // ASCII
        Some(Modes {
            available: lookup(cg, c"CGDisplayAvailableModes")?,
            current: lookup(cg, c"CGDisplayCurrentMode"),
            count: lookup(cf, c"CFArrayGetCount")?,
            at: lookup(cf, c"CFArrayGetValueAtIndex")?,
            get: lookup(cf, c"CFDictionaryGetValue")?,
            number: lookup(cf, c"CFNumberGetValue")?,
            keys: [key(c"Width"), key(c"Height"), key(c"BitsPerPixel"), key(c"RefreshRate")],
        })
    }
});

impl Modes {
    /// # Safety
    ///
    /// `mode` a mode dictionary.
    unsafe fn value(&self, mode: P, key: usize) -> i64 {
        // SAFETY: per the contract.
        unsafe {
            let n = if key != 0 {
                (self.get)(mode, key as P)
            } else {
                core::ptr::null_mut()
            };
            let mut v = -1;
            if !n.is_null() {
                (self.number)(n, 10, &mut v); // kCFNumberLongType
            }
            v
        }
    }
}

/// The best mode dictionary and whether it is exact.
fn best_mode(display: u32, bpp: i64, w: i64, h: i64, rate: f64) -> (P, bool) {
    let none = (core::ptr::null_mut(), false);
    let Some(m) = MODES.as_ref() else { return none };
    // SAFETY: CoreGraphics' modes.
    unsafe {
        let modes = (m.available)(display);
        let mut best: P = core::ptr::null_mut();
        let mut best_score = 0;
        let n = if modes.is_null() { 0 } else { (m.count)(modes) };
        for i in 0..n {
            let mode = (m.at)(modes, i);
            let [mw, mh, mb, mr] = m.keys.map(|k| m.value(mode, k));
            if mw < w || mh < h || mb < bpp {
                continue;
            }
            let rate_off = rate > 0.0 && mr > 0 && mr != (rate + 0.5) as i64;
            if mw == w && mh == h && mb == bpp && !rate_off {
                return (mode, true);
            }
            let score = i64::from(mb != bpp) * (1 << 40) + i64::from(rate_off) * (1 << 39) + mw * mh;
            if best.is_null() || score < best_score {
                best = mode;
                best_score = score;
            }
        }
        if best.is_null() {
            best = m.current.map_or(core::ptr::null_mut(), |f| f(display));
        }
        (best, false)
    }
}

/// # Safety
///
/// `cpu` at the call, the exact flag's pointer its argument `n`.
unsafe fn mode_result(cpu: *mut Cpu, rate: f64, n: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let a = |i| i64::from(m32_arg(cpu, i));
        let (mode, exact) = best_mode(m32_arg(cpu, 0), a(1), a(2), a(3), rate);
        let out = m32_arg(cpu, n);
        if out != 0 {
            m32_wr(out, exact.into());
        }
        m32_ok(cpu, handle_of(mode))
    }
}

m32_handlers! {
    fn sp_function_create(vm, cpu) {
        const MAX: u32 = 32;
        let (nin, nout, cbs) = (m32_arg(cpu, 1), m32_arg(cpu, 3), m32_arg(cpu, 5));
        let Some(cg) = CG.as_ref().filter(|_| cbs != 0 && m32_rd(cbs + 4) != 0 && nin <= MAX && nout <= MAX) else {
            return m32_ok(cpu, 0);
        };
        let floats = |g: u32, n: u32| (0..2 * n).map(|i| word_float(m32_rd(g + 4 * i))).collect::<Vec<f64>>();
        let (gd, gr) = (m32_arg(cpu, 2), m32_arg(cpu, 4));
        let domain = (gd != 0).then(|| floats(gd, nin));
        let range = (gr != 0).then(|| floats(gr, nout));
        let buf = m32_malloc(4 * (nin + nout) + 4);
        if buf == 0 {
            return m32_ok(cpu, 0);
        }
        let f = Box::into_raw(Box::new(Function {
            vm,
            info: m32_arg(cpu, 0),
            evaluate: m32_rd(cbs + 4),
            release: m32_rd(cbs + 8),
            buf,
            nin: nin as usize,
            nout: nout as usize,
            lock: Mutex::new(()),
        }));
        static CALLBACKS: FunctionCallbacks = FunctionCallbacks { version: 0, evaluate: fn_evaluate, release: fn_release };
        let ptr = |v: &Option<Vec<f64>>| v.as_ref().map_or(core::ptr::null(), |v| v.as_ptr());
        let r = (cg.function_create)(f.cast(), nin as usize, ptr(&domain), nout as usize, ptr(&range), &CALLBACKS);
        if r.is_null() {
            // nothing will release it
            m32_free(buf);
            drop(Box::from_raw(f));
        }
        m32_ok(cpu, handle_of(r))
    }

    fn sp_pattern_create(vm, cpu) {
        let cbs = m32_arg(cpu, 15);
        let Some(cg) = CG.as_ref().filter(|_| cbs != 0) else { return m32_ok(cpu, 0) };
        let p = Box::into_raw(Box::new(Pattern {
            vm,
            info: m32_arg(cpu, 0),
            draw: m32_rd(cbs + 4),
            release: m32_rd(cbs + 8),
        }));
        let f = |i| word_float(m32_arg(cpu, i));
        let bounds = Rect { x: f(1), y: f(2), w: f(3), h: f(4) };
        let matrix = Affine(core::array::from_fn(|i| f(5 + i as i32)));
        static CALLBACKS: PatternCallbacks =
            PatternCallbacks { version: 0, draw: pattern_draw, release: pattern_release };
        let colored = m32_arg(cpu, 14) & 0xff != 0;
        let tiling = m32_arg(cpu, 13) as i32;
        let r = (cg.pattern_create)(p.cast(), bounds, matrix, f(11), f(12), tiling, colored, &CALLBACKS);
        if r.is_null() {
            drop(Box::from_raw(p));
        }
        m32_ok(cpu, handle_of(r))
    }

    fn sp_path_apply(vm, cpu) {
        let cg = CG.as_ref();
        let path = if cg.is_some() { m32_host(m32_arg(cpu, 0)) } else { core::ptr::null_mut() };
        let (info, f) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        let Some(cg) = cg.filter(|_| !path.is_null() && f != 0) else { return m32_ok(cpu, 0) };
        let el = m32_malloc(8 + 3 * 8);
        if el == 0 {
            return m32_ok(cpu, 0);
        }
        let mut w = PathWalk { vm, info, f, el };
        (cg.path_apply)(path, (&raw mut w).cast(), path_element);
        m32_free(el);
        m32_ok(cpu, 0)
    }

    // CGContextSetCompositeOperation(CGContextRef, int op): cairo's operators 0 clear, 1 copy, 2 source over, then
    // source in, source out, source atop, destination over, in, out, atop, XOR, plus darker and plus lighter (12)
    fn sp_set_composite_operation(_vm, cpu) {
        let c = if CG.is_some() { m32_host(m32_arg(cpu, 0)) } else { core::ptr::null_mut() };
        let op = m32_arg(cpu, 1);
        if let Some(cg) = CG.as_ref().filter(|_| !c.is_null() && op <= 12) {
            // kCGBlendModeNormal, else kCGBlendModeClear (16) or kCGBlendModeSourceIn (18) on
            let mode = match op {
                2 => 0,
                0 | 1 => 16 + op as i32,
                _ => 18 + op as i32 - 3,
            };
            (cg.set_blend_mode)(c, mode);
        }
        m32_ok(cpu, 0)
    }

    // CGContextSetCTM(CGContextRef, CGAffineTransform): words 1-6
    fn sp_set_ctm(_vm, cpu) {
        let c = if CG.is_some() { m32_host(m32_arg(cpu, 0)) } else { core::ptr::null_mut() };
        let Some(cg) = CG.as_ref().filter(|_| !c.is_null()) else { return m32_ok(cpu, 0) };
        let want = Affine(core::array::from_fn(|i| word_float(m32_arg(cpu, 1 + i as i32))));
        let now = (cg.get_ctm)(c);
        (cg.concat_ctm)(c, (cg.concat)(want, (cg.invert)(now)));
        m32_ok(cpu, 0)
    }

    fn sp_data_provider_create(vm, cpu) {
        let cbs = m32_arg(cpu, 1);
        let Some(cg) = CG.as_ref().filter(|_| cbs != 0 && m32_rd(cbs) != 0) else { return m32_ok(cpu, 0) };
        let p = Box::into_raw(Box::new(Provider {
            vm,
            info: m32_arg(cpu, 0),
            get: m32_rd(cbs),
            skip: m32_rd(cbs + 4),
            rewind: m32_rd(cbs + 8),
            release: m32_rd(cbs + 12),
        }));
        static CALLBACKS: SequentialCallbacks = SequentialCallbacks {
            version: 0,
            get: provider_get,
            skip: provider_skip,
            rewind: provider_rewind,
            release: provider_release,
        };
        let r = (cg.provider_create)(p.cast(), &CALLBACKS);
        if r.is_null() {
            drop(Box::from_raw(p));
        }
        m32_ok(cpu, handle_of(r))
    }

    fn sp_best_mode(_vm, cpu) {
        mode_result(cpu, 0.0, 4)
    }

    fn sp_best_mode_and_refresh_rate(_vm, cpu) {
        let rate = f64::from_bits(u64::from(m32_arg(cpu, 4)) | u64::from(m32_arg(cpu, 5)) << 32);
        mode_result(cpu, rate, 6)
    }
}

/// C `const M32SpecialEntry[] m32_cg_specials`.
pub static M32_CG_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_CGFunctionCreate" => sp_function_create, c"_CGPatternCreate" => sp_pattern_create,
    c"_CGPathApply" => sp_path_apply, c"_CGContextSetCompositeOperation" => sp_set_composite_operation,
    c"_CGContextSetCTM" => sp_set_ctm,
    c"_CGDataProviderCreate" => sp_data_provider_create,
    c"_CGDisplayBestModeForParameters" => sp_best_mode,
    c"_CGDisplayBestModeForParametersAndRefreshRate" => sp_best_mode_and_refresh_rate,
};
