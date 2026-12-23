//! The Objective-C bridge, checked against the host's own runtime.
//!
//! The encoding converter is run over every method of every class Foundation and CoreFoundation define, class methods
//! included, as the running arm64 runtime reports them.  Each encoding either converts or is refused, and the test
//! decides which from a reading of its own.  A converted notation has to parse, has the runtime's argument count, and
//! each argument and the result has the size NSGetSizeAndAlignment gives its type.  A hand table beside it pins the
//! shapes the frameworks do not happen to contain.
//!
//! The format classifier is a table per dialect, the variadic cursor is driven against hand-built guest register and
//! stack states with garbage in unused slots, and the selector pass runs over a synthetic image.  The send handlers run
//! against real Foundation objects, as under a guest.  Every refusal runs in a forked child, whose status must be 72 and
//! whose stderr must name the reason.
//!
//! Guest definitions start with the layout readers, over structures written into guest memory, then the x86 type
//! converter, property attributes and superclass ordering; a synthetic image then goes through
//! objcbridge_define_image against the real runtime, and each class refusal runs in a forked child.
//!
//! The database is a directory the test writes for itself, one file per library naming nothing but the library.
//! `harness = false`: it forks.

mod common;

use core::ffi::{CStr, c_char, c_void};
use core::mem::zeroed;
use ocerz::abi::*;
use ocerz::bridge::{BRIDGE_COREFOUNDATION, BRIDGE_LIBSYSTEM};
use ocerz::cpu::{Cpu, R8, R9, RAX, RCX, RDI, RDX, RSI, RSP};
use ocerz::interp::STEP_OK;
use ocerz::mem::{g2h, h2g, ld, ocerz_map_anywhere, ocerz_st};
use ocerz::objcbridge::*;
use ocerz::objcclass::*;
use ocerz::vm::Vm;
use std::ffi::CString;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering::Relaxed};

const ARENA: u64 = 4 << 30;
const SCRATCH_LEN: u64 = 0x40000;
const RET_ADDR: u64 = 0x4433_2200;
const POISON: u64 = 0xfeed_face_cafe_beef;
const GARBAGE: u64 = 0xa5a5_a5a5_dead_beef;
const OK: i32 = ocerz::types::OK;
const NOTATION_MAX: usize = OBJC_NOTATION_MAX as usize;
const RW: i32 = libc::PROT_READ | libc::PROT_WRITE;

/// NSDecimal, the one structure with bitfields that crosses: 20 bytes, which the runtime's own
/// NSGetSizeAndAlignment refuses to measure.
const KNOWN_BITFIELD_STRUCT: &[u8] = b"{?=b8b4b1b1b18[8S]}";

#[rustfmt::skip]
const ENCODINGS: [(&CStr, u32, Option<&str>, u32, u32); 60] = [
    (c"B24@0:8@16", OBJC_OK, Some("b(ppp)"), 0, 0),
    (c"c16@0:8", OBJC_OK, Some("b(pp)"), 0, 0),
    (c"C16@0:8", OBJC_OK, Some("B(pp)"), 0, 0),
    (c"s16@0:8", OBJC_OK, Some("h(pp)"), 0, 0),
    (c"S24@0:8Q16", OBJC_OK, Some("H(ppL)"), 0, 0),
    (c"i20@0:8i16", OBJC_OK, Some("i(ppi)"), 0, 0),
    (c"I20@0:8I16", OBJC_OK, Some("u(ppu)"), 0, 0),
    (c"l20@0:8L16", OBJC_OK, Some("i(ppu)"), 0, 0),
    (c"q24@0:8q16", OBJC_OK, Some("l(ppl)"), 0, 0),
    (c"f20@0:8f16", OBJC_OK, Some("f(ppf)"), 0, 0),
    (c"d24@0:8d16", OBJC_OK, Some("d(ppd)"), 0, 0),
    (c"v40@0:8*16#24:32", OBJC_OK, Some("v(ppppp)"), 0, 0),
    (c"r*16@0:8", OBJC_OK, Some("p(pp)"), 0, 0),
    (c"Vv16@0:8", OBJC_OK, Some("v(pp)"), 0, 0),
    (c"v32@0:8o^@16n^{__CFString=}24", OBJC_OK, Some("v(pppp)"), 0, 0),
    (c"@\"NSString\"16@0:8", OBJC_OK, Some("p(pp)"), 0, 0),
    (c"{_NSRange=QQ}32@0:8@16{_NSRange=QQ}24", OBJC_OK, Some("{LL}(ppp{LL})"), 0, 0),
    (c"{CGRect={CGPoint=dd}{CGSize=dd}}16@0:8", OBJC_OK, Some("{{dd}{dd}}(pp)"), 0, 0),
    (c"{CGAffineTransform=dddddd}16@0:8", OBJC_OK, Some("{dddddd}(pp)"), 0, 0),
    (c"{S=\"a\"i\"b\"d}16@0:8", OBJC_OK, Some("{id}(pp)"), 0, 0),
    (c"{?=[4f]}16@0:8", OBJC_OK, Some("{ffff}(pp)"), 0, 0),
    (c"{s=[2{p=dd}]c}16@0:8", OBJC_OK, Some("{{dd}{dd}b}(pp)"), 0, 0),
    (c"{u=^{x=(y=i)}@?#}16@0:8", OBJC_OK, Some("{ppp}(pp)"), 0, 0),
    (c"v32@0:8[4i]16", OBJC_OK, Some("v(ppp)"), 0, 0),
    (c"v24@0:8@?16", OBJC_OK, Some("v(ppk{})"), 1 << 2, 0),
    (c"v24@0:8@?<v@?@\"NSError\">16", OBJC_OK, Some("v(ppk{})"), 1 << 2, 0),
    (c"q32@0:8^?16^v24", OBJC_OK, Some("l(pppp)"), 0, 1 << 2),
    (c"v40@0:8@16@?24^?32", OBJC_OK, Some("v(pppk{}p)"), 1 << 3, 1 << 4),
    (c"@?16@0:8", OBJC_OK, Some("k{}(pp)"), 0, 0),
    (c"v24@0:8B16", OBJC_OK, Some("v(ppb)"), 0, 0),
    (c"v@:", OBJC_OK, Some("v(pp)"), 0, 0),
    (c"{?=b3b5}16@0:8", OBJC_BITFIELD, None, 0, 0),
    (c"{?=b8b4b1b1b18[8S]}16@0:8", OBJC_OK, Some("{uHHHHHHHH}(pp)"), 0, 0),
    (c"@36@0:8{?=b8b4b1b1b18[8S]}16", OBJC_OK, Some("p(pp{uHHHHHHHH})"), 0, 0),
    (c"(?=iq)16@0:8", OBJC_OK, Some("{l}(pp)"), 0, 0),
    (c"{optional<int>=(?=ci)B}16@0:8", OBJC_OK, Some("{ib}(pp)"), 0, 0),
    (c"v24@0:8{S=c(u=s[3c])}16", OBJC_OK, Some("v(pp{bhh})"), 0, 0),
    (c"v24@0:8(u=^f{p=ii}\"name\"[2S])16", OBJC_OK, Some("v(pp{l})"), 0, 0),
    (c"v24@0:8{S=(u=id)}16", OBJC_UNION, None, 0, 0),
    (c"(?=fi)16@0:8", OBJC_UNION, None, 0, 0),
    (c"v24@0:8(?=b3i)16", OBJC_UNION, None, 0, 0),
    (c"(?=[40c])16@0:8", OBJC_ENGINE, None, 0, 0),
    (c"D16@0:8", OBJC_LONG_DOUBLE, None, 0, 0),
    (c"v32@0:8jd16", OBJC_COMPLEX, None, 0, 0),
    (c"t16@0:8", OBJC_INT128, None, 0, 0),
    (c"v24@0:8T16", OBJC_INT128, None, 0, 0),
    (c"v24@0:8?16", OBJC_UNKNOWN, None, 0, 0),
    (c"v24@0:8{Opaque}16", OBJC_OPAQUE, None, 0, 0),
    (c"v24@0:8{Empty=}16", OBJC_OPAQUE, None, 0, 0),
    (c"v24@0:8v16", OBJC_VOID_VALUE, None, 0, 0),
    (c"{S=iv}16@0:8", OBJC_VOID_VALUE, None, 0, 0),
    (c"v@:iiiiiiiiiiiiiiii", OBJC_TOO_MANY_ARGS, None, 0, 0),
    (c"v@:iiiiiiiiiiiiii", OBJC_OK, Some("v(ppiiiiiiiiiiiiii)"), 0, 0),
    (c"{S=[17c]}16@0:8", OBJC_ENGINE, None, 0, 0),
    (c"{S=[16c]c}16@0:8", OBJC_ENGINE, None, 0, 0),
    (c"{S=[0i]}16@0:8", OBJC_ENGINE, None, 0, 0),
    (c"{S=[16c]}16@0:8", OBJC_OK, Some("{bbbbbbbbbbbbbbbb}(pp)"), 0, 0),
    (c"{S=dd", OBJC_MALFORMED, None, 0, 0),
    (c"", OBJC_MALFORMED, None, 0, 0),
    (c"v16@0:8x", OBJC_MALFORMED, None, 0, 0),
];
#[rustfmt::skip]
const FORMATS: [(u32, &CStr, &str); 28] = [
    (OBJC_FMT_C, c"plain", ""),
    (OBJC_FMT_C, c"%d %i %u %x %X %o", "iiiiii"),
    (OBJC_FMT_C, c"%hhd %hd %ld %lld %qd %jd %zd %td", "iillllll"),
    (OBJC_FMT_C, c"%lu %llx %zu %tx %jo", "lllll"),
    (OBJC_FMT_C, c"%Ld", "i"),
    (OBJC_FMT_C, c"%Lf %Le %Lg %La %LE %LA", "DDDDDD"),
    (OBJC_FMT_CF, c"%Lg %d %@", "Dip"),
    (OBJC_FMT_C, c"%n %d %hhn %lln", "pipp"),
    (OBJC_FMT_C, c"%D %O %U", "lll"),
    (OBJC_FMT_C, c"%c %lc %C %s %ls %S %p", "iiipppL"),
    (OBJC_FMT_C, c"%f %e %g %a %F %E %G %A %lf", "ddddddddd"),
    (OBJC_FMT_C, c"%% %5.2f%% %-10s|%+d|% d|%#x|%'d|%08.3f", "dpiiiid"),
    (OBJC_FMT_C, c"%*d %.*s %*.*f %-*c", "iiipiidii"),
    (OBJC_FMT_C, c"trailing %", ""),
    (OBJC_FMT_CF, c"%@ %d %f %s %p", "pidpL"),
    (OBJC_FMT_CF, c"%D %O %U %lD %qU", "iiill"),
    (OBJC_FMT_CF, c"%C %c %S %hhu %hu %lu %zd", "iipiill"),
    (OBJC_FMT_CF, c"%.3g %%@ %@%@", "dpp"),
    (OBJC_FMT_C, c"%1$d", "i"),
    (OBJC_FMT_CF, c"%2$@ %1$@", "pp"),
    (OBJC_FMT_CF, c"Should %1$@ check? From the %1$@ menu, %2$d times", "pi"),
    (OBJC_FMT_C, c"%2$.*1$f %3$s", "idp"),
    (OBJC_FMT_PREDICATE, c"name == %@ AND age > %d AND %K BEGINSWITH %@", "pipp"),
    (OBJC_FMT_PREDICATE, c"title == '%@' OR x == \"%K\" OR y == %f", "d"),
    (OBJC_FMT_PREDICATE, c"s == 'it\\'s %@' AND z == %ld", "l"),
    (OBJC_FMT_TYPES, c"i@d", "ppp"),
    (OBJC_FMT_TYPES, c"{CGPoint=dd}^v[4c]@\"NSString\"r*", "ppppp"),
    (OBJC_FMT_TYPES, c"", ""),
];
#[rustfmt::skip]
const FORMAT_REFUSALS: [(u32, &CStr, &str); 11] = [
    (OBJC_FMT_C, c"%1$d %d", "mixed"),
    (OBJC_FMT_C, c"%d %1$d", "mixed"),
    (OBJC_FMT_C, c"%2$d", "no conversion takes"),
    (OBJC_FMT_CF, c"%1$@ %1$d", "two different types"),
    (OBJC_FMT_C, c"%*1$d", "positional"),
    (OBJC_FMT_C, c"%.*2$f", "positional"),
    (OBJC_FMT_C, c"%@", "C format"),
    (OBJC_FMT_CF, c"%K", "predicate"),
    (OBJC_FMT_C, c"%y", "dialect"),
    (OBJC_FMT_C, c"%vd", "dialect"),
    (OBJC_FMT_TYPES, c"{S=dd", "type list"),
];
#[rustfmt::skip]
const VARIADIC: [(&CStr, u32, i32, u32); 17] = [
    (c"stringWithFormat:", OBJC_VA_FORMAT, 2, OBJC_FMT_CF),
    (c"initWithFormat:", OBJC_VA_FORMAT, 2, OBJC_FMT_CF),
    (c"initWithFormat:locale:", OBJC_VA_FORMAT, 2, OBJC_FMT_CF),
    (c"appendFormat:", OBJC_VA_FORMAT, 2, OBJC_FMT_CF),
    (c"localizedStringWithFormat:", OBJC_VA_FORMAT, 2, OBJC_FMT_CF),
    (c"stringByAppendingFormat:", OBJC_VA_FORMAT, 2, OBJC_FMT_CF),
    (c"predicateWithFormat:", OBJC_VA_FORMAT, 2, OBJC_FMT_PREDICATE),
    (c"raise:format:", OBJC_VA_FORMAT, 3, OBJC_FMT_CF),
    (c"stringWithValidatedFormat:validFormatSpecifiers:error:", OBJC_VA_FORMAT, 3, OBJC_FMT_CF),
    (c"handleFailureInMethod:object:file:lineNumber:description:", OBJC_VA_FORMAT, 6, OBJC_FMT_CF),
    (c"encodeValuesOfObjCTypes:", OBJC_VA_FORMAT, 2, OBJC_FMT_TYPES),
    (c"arrayWithObjects:", OBJC_VA_NIL_TERMINATED, 2, 0),
    (c"initWithObjects:", OBJC_VA_NIL_TERMINATED, 2, 0),
    (c"setWithObjects:", OBJC_VA_NIL_TERMINATED, 2, 0),
    (c"dictionaryWithObjectsAndKeys:", OBJC_VA_NIL_TERMINATED, 2, 0),
    (c"initWithObjectsAndKeys:", OBJC_VA_NIL_TERMINATED, 2, 0),
    (c"orderedSetWithObjects:", OBJC_VA_NIL_TERMINATED, 2, 0),
];
#[rustfmt::skip]
const GUEST_NOTATIONS: [(&CStr, u32, Option<&str>); 21] = [
    (c"c24@0:8@16", OBJC_OK, Some("b(ppp)")),
    (c"v20@0:8c16", OBJC_OK, Some("v(ppb)")),
    (c"q16@0:8", OBJC_OK, Some("l(pp)")),
    (c"Q16@0:8", OBJC_OK, Some("L(pp)")),
    (c"v24@0:8q16", OBJC_OK, Some("v(ppl)")),
    (c"@24@0:8^{_NSZone=}16", OBJC_OK, Some("p(ppp)")),
    (c"c56@0:8q16{CGRect={CGPoint=dd}{CGSize=dd}}24", OBJC_OK, Some("b(ppl{{dd}{dd}})")),
    (c"v48@0:8{CGRect={CGPoint=dd}{CGSize=dd}}16", OBJC_OK, Some("v(pp{{dd}{dd}})")),
    (c"{_NSRange=QQ}16@0:8", OBJC_OK, Some("{LL}(pp)")),
    (c"#16@0:8", OBJC_OK, Some("p(pp)")),
    (c"Vv16@0:8", OBJC_OK, Some("v(pp)")),
    (c"v24@0:8@?16", OBJC_OK, Some("v(ppk{})")),
    (c"i20@0:8i16", OBJC_OK, Some("i(ppi)")),
    (c"D16@0:8", OBJC_LONG_DOUBLE, None),
    (c"v32@0:8D16", OBJC_LONG_DOUBLE, None),
    (c"i8i0i4", OBJC_NOT_METHOD, None),
    (c"v8@0", OBJC_NOT_METHOD, None),
    (c"v24@0:8(?=iq)16", OBJC_OK, Some("v(pp{l})")),
    (c"{optional<int>=(?=ci)B}16@0:8", OBJC_OK, Some("{ib}(pp)")),
    (c"v24@0:8(?=fi)16", OBJC_UNION, None),
    (c"", OBJC_MALFORMED, None),
];

static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());
static SCRATCH: AtomicU64 = AtomicU64::new(0);
static FORWARD_TARGET: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

mod rt {
    use core::ffi::{c_char, c_void};

    #[link(name = "objc")]
    unsafe extern "C" {
        pub fn objc_getClass(name: *const c_char) -> *mut c_void;
        pub fn object_getClass(o: *mut c_void) -> *mut c_void;
        pub fn sel_registerName(name: *const c_char) -> *mut c_void;
        pub fn sel_getName(sel: *mut c_void) -> *const c_char;
        pub fn class_getName(c: *mut c_void) -> *const c_char;
        pub fn class_copyMethodList(c: *mut c_void, n: *mut u32) -> *mut *mut c_void;
        pub fn method_getTypeEncoding(m: *mut c_void) -> *const c_char;
        pub fn method_getName(m: *mut c_void) -> *mut c_void;
        pub fn method_getNumberOfArguments(m: *mut c_void) -> u32;
        pub fn method_copyReturnType(m: *mut c_void) -> *mut c_char;
        pub fn method_copyArgumentType(m: *mut c_void, i: u32) -> *mut c_char;
        pub fn method_getImplementation(m: *mut c_void) -> *mut c_void;
        pub fn objc_copyClassNamesForImage(image: *const c_char, n: *mut u32) -> *mut *const c_char;
        pub fn objc_msgSend();
        pub fn objc_autoreleasePoolPush() -> *mut c_void;
        pub fn objc_autoreleasePoolPop(pool: *mut c_void);
        pub fn objc_allocateClassPair(superclass: *mut c_void, name: *const c_char, extra: usize) -> *mut c_void;
        pub fn class_addMethod(c: *mut c_void, sel: *mut c_void, imp: *const c_void, types: *const c_char) -> bool;
        pub fn objc_registerClassPair(c: *mut c_void);
        pub fn objc_disposeClassPair(c: *mut c_void);
        pub fn class_getSuperclass(c: *mut c_void) -> *mut c_void;
        pub fn class_getInstanceSize(c: *mut c_void) -> usize;
        pub fn class_getInstanceMethod(c: *mut c_void, sel: *mut c_void) -> *mut c_void;
        pub fn class_conformsToProtocol(c: *mut c_void, p: *mut c_void) -> bool;
        pub fn class_getProperty(c: *mut c_void, name: *const c_char) -> *mut c_void;
        pub fn class_respondsToSelector(c: *mut c_void, sel: *mut c_void) -> bool;
        pub fn property_getAttributes(p: *mut c_void) -> *const c_char;
        pub fn objc_getProtocol(name: *const c_char) -> *mut c_void;
        pub fn protocol_conformsToProtocol(p: *mut c_void, q: *mut c_void) -> bool;
        pub fn protocol_getMethodDescription(
            p: *mut c_void,
            sel: *mut c_void,
            required: bool,
            inst: bool,
        ) -> Description;
        pub fn protocol_getProperty(p: *mut c_void, name: *const c_char, required: bool, inst: bool) -> *mut c_void;
    }

    #[repr(C)]
    pub struct Description {
        pub name: *mut c_void,
        pub types: *const c_char,
    }
}

fn vm() -> *mut Vm {
    VM.load(Relaxed)
}

fn scratch() -> u64 {
    SCRATCH.load(Relaxed)
}

fn stack_top() -> u64 {
    scratch() + SCRATCH_LEN
}

/// The symbol `name` among everything loaded, or in `image`.
fn symbol(image: Option<&CStr>, name: &CStr) -> *mut c_void {
    // SAFETY: C strings; images opened are kept.
    let p = unsafe {
        let h = image.map_or(libc::RTLD_DEFAULT, |i| libc::dlopen(i.as_ptr(), libc::RTLD_LAZY));
        libc::dlsym(h, name.as_ptr())
    };
    assert!(!p.is_null(), "cannot find {name:?}");
    p
}

/// objc_msgSend as a function of type `F`.
///
/// # Safety
/// `F` is the `extern "C"` function pointer type of the method sent.
unsafe fn msg<F: Copy>() -> F {
    let p = rt::objc_msgSend as unsafe extern "C" fn() as usize;
    // SAFETY: a function pointer is an address.
    unsafe { core::mem::transmute_copy::<usize, F>(&p) }
}

type O = *mut c_void;

/// `[o sel]` returning an object.
fn send(o: O, s: &str) -> O {
    // SAFETY: an object and a method with no argument.
    unsafe { msg::<extern "C" fn(O, O) -> O>()(o, sel(s)) }
}

/// `[o sel:a]` returning an object.
fn send1(o: O, s: &str, a: O) -> O {
    // SAFETY: an object and a method with one object argument.
    unsafe { msg::<extern "C" fn(O, O, O) -> O>()(o, sel(s), a) }
}

fn count_of(o: O) -> u64 {
    // SAFETY: a collection's -count.
    unsafe { msg::<extern "C" fn(O, O) -> u64>()(o, sel("count")) }
}

fn cs(s: &str) -> CString {
    CString::new(s).unwrap()
}

fn text_of<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "(null)";
    }
    // SAFETY: a C string.
    unsafe { CStr::from_ptr(p).to_str().unwrap_or("(not UTF-8)") }
}

fn sel(name: &str) -> O {
    // SAFETY: a C string.
    unsafe { rt::sel_registerName(cs(name).as_ptr()) }
}

fn cls(name: &str) -> O {
    // SAFETY: a C string.
    unsafe { rt::objc_getClass(cs(name).as_ptr()) }
}

fn meta_of(o: O) -> O {
    // SAFETY: an object or class.
    unsafe { rt::object_getClass(o) }
}

fn guest(p: *const c_void) -> u64 {
    // SAFETY: identity map.
    unsafe { h2g(p) }
}

fn gsel(name: &str) -> u64 {
    guest(sel(name))
}

/// A host C string as the guest sees it; kept for the life of the process.
fn gstr(s: &str) -> u64 {
    guest(cs(s).into_raw().cast())
}

fn nsstr(s: &str) -> O {
    let c = cs(s);
    // SAFETY: +stringWithUTF8String: with a C string.
    unsafe {
        msg::<extern "C" fn(O, O, *const c_char) -> O>()(cls("NSString"), sel("stringWithUTF8String:"), c.as_ptr())
    }
}

fn gns(s: &str) -> u64 {
    guest(nsstr(s))
}

fn cfstr_text(s: O) -> String {
    let mut buf = [0u8; 256];
    if !s.is_null() {
        type Get = extern "C" fn(O, *mut u8, i64, u32) -> bool;
        let get = symbol(Some(BRIDGE_COREFOUNDATION), c"CFStringGetCString");
        // SAFETY: CFStringGetCString with a buffer of that length, in UTF-8.
        unsafe { core::mem::transmute::<*mut c_void, Get>(get)(s, buf.as_mut_ptr(), 256, 0x0800_0100) };
    }
    let n = buf.iter().position(|&b| b == 0).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn fill(at: u64, byte: u8, len: usize) {
    // SAFETY: mapped guest memory.
    unsafe { core::ptr::write_bytes(g2h(at).cast::<u8>(), byte, len) };
}

fn guest_bytes(at: u64, len: usize) -> Vec<u8> {
    // SAFETY: mapped guest memory.
    unsafe { core::slice::from_raw_parts(g2h(at).cast::<u8>(), len) }.to_vec()
}

fn guest_text(at: u64) -> String {
    text_of(g2h(at).cast()).to_string()
}

/// The harness CPU, garbage wherever the call does not set it.
fn fresh_cpu() -> &'static mut Cpu {
    // SAFETY: the leaked VM; the main thread drives it.
    let cpu = unsafe { &mut (*vm()).cpu };
    let rsp = (stack_top() & !0xf) - 8 * 64;
    cpu.gpr = [0; 16];
    for i in 0..16 {
        cpu.xmm.0[i].lo = GARBAGE ^ i as u64;
        cpu.xmm.0[i].hi = GARBAGE;
    }
    for i in 0..64 {
        ocerz_st(rsp + 8 * i, 8, GARBAGE + i);
    }
    ocerz_st(rsp, 8, RET_ADDR);
    cpu.gpr[RSP as usize] = rsp;
    cpu.gpr[RAX as usize] = POISON;
    cpu.gpr[RDX as usize] = POISON;
    cpu.sig_pending = Default::default();
    cpu.sig_mask = 0;
    cpu
}

fn set(cpu: &mut Cpu, r: u32, v: u64) {
    cpu.gpr[r as usize] = v;
}

fn get(cpu: &Cpu, r: u32) -> u64 {
    cpu.gpr[r as usize]
}

/// Rdi, rsi, rdx, rcx, r8, r9 from `a`, as far as it goes.
fn set_args(cpu: &mut Cpu, a: &[u64]) {
    for (&r, &v) in [RDI, RSI, RDX, RCX, R8, R9].iter().zip(a) {
        set(cpu, r, v);
    }
}

fn stack_arg(cpu: &Cpu, slot: u64, v: u64) {
    ocerz_st(get(cpu, RSP) + 8 + 8 * slot, 8, v);
}

fn returned(cpu: &Cpu, rsp: u64) -> bool {
    cpu.rip == RET_ADDR && get(cpu, RSP) == rsp + 8
}

type Handler = unsafe fn(*mut Vm, *mut Cpu) -> i32;

/// Runs a handler on the harness CPU: whether it stepped and returned as the call would.
fn run(h: Handler, cpu: &mut Cpu) -> bool {
    let rsp = get(cpu, RSP);
    // SAFETY: the harness VM and CPU set up for the call.
    let r = unsafe { h(vm(), cpu) };
    r == STEP_OK as i32 && returned(cpu, rsp)
}

fn refusal(code: i32) -> &'static str {
    // SAFETY: a static string.
    text_of(unsafe { objc_refusal(code) })
}

struct Notation {
    rc: i32,
    text: String,
    nargs: i32,
    blocks: u32,
    fnptrs: u32,
}

fn notation(enc: &CStr, cap: usize) -> Notation {
    let mut out = [0 as c_char; NOTATION_MAX];
    let (mut nargs, mut blocks, mut fnptrs) = (-1, 99, 99);
    // SAFETY: a C string, `cap` writable bytes and three writable words.
    let rc = unsafe {
        objc_notation(
            enc.as_ptr(),
            out.as_mut_ptr(),
            cap,
            &mut nargs,
            &mut blocks,
            &mut fnptrs,
        )
    };
    Notation {
        rc,
        text: text_of(out.as_ptr()).to_string(),
        nargs,
        blocks,
        fnptrs,
    }
}

fn test_encoding_table() {
    for (enc, rc, want, blocks, fnptrs) in ENCODINGS {
        let n = notation(enc, NOTATION_MAX);
        check!(
            n.rc == rc as i32,
            "{enc:?}: rc {} ({}), want {rc} ({})",
            n.rc,
            refusal(n.rc),
            refusal(rc as i32)
        );
        if n.rc == OBJC_OK as i32 && rc == OBJC_OK {
            let want = want.unwrap_or("");
            check!(n.text == want, "{enc:?}: notation {}, want {want}", n.text);
            check!(
                n.blocks == blocks && n.fnptrs == fnptrs,
                "{enc:?}: blocks {:#x} fnptrs {:#x}, want {blocks:#x} {fnptrs:#x}",
                n.blocks,
                n.fnptrs
            );
        }
    }
    let tiny = notation(c"{CGRect={CGPoint=dd}{CGSize=dd}}16@0:8", 6);
    check!(
        tiny.rc == OBJC_TOO_LONG as i32,
        "a notation longer than its buffer is refused"
    );
    let long = cs(&format!("v@:{}", "{S={T=dd}{U=ii}}".repeat(14)));
    check!(
        notation(&long, NOTATION_MAX).rc == OBJC_OK as i32,
        "fourteen structure arguments fit a notation"
    );
    for i in OBJC_OK..=OBJC_MALFORMED {
        check!(
            !refusal(i as i32).is_empty() && refusal(i as i32) != "(null)",
            "refusal {i} has words"
        );
    }
}

fn oracle_quals(mut p: &[u8]) -> &[u8] {
    while p.first().is_some_and(|c| b"rnNoORVA".contains(c)) {
        p = &p[1..];
    }
    p
}

fn at(p: &[u8], i: usize) -> u8 {
    p.get(i).copied().unwrap_or(0)
}

/// What follows the group `p` opens.
fn oracle_close(mut p: &[u8], open: u8, close: u8) -> Option<&[u8]> {
    let mut depth = 0;
    loop {
        if at(p, 0) == b'"' {
            p = &p[1 + p[1..].iter().position(|&c| c == b'"')?..];
        } else if at(p, 0) == open {
            depth += 1;
        } else if at(p, 0) == close {
            depth -= 1;
        }
        p = p.get(1..).unwrap_or_default();
        if p.is_empty() || depth <= 0 {
            break;
        }
    }
    (depth == 0).then_some(p)
}

#[derive(Default)]
struct Oracle {
    rc: u32,
    leaves: u64,
    deferred: bool,
}

impl Oracle {
    fn fail(&mut self, code: u32) {
        if self.rc == OBJC_OK {
            self.rc = code;
        }
    }
}

fn skip(p: &[u8], n: usize) -> &[u8] {
    p.get(n..).unwrap_or_default()
}

fn past_quoted(p: &[u8]) -> &[u8] {
    skip(p, 2 + skip(p, 1).iter().position(|&c| c == b'"').unwrap_or(p.len()))
}

fn number(p: &[u8]) -> (u64, usize) {
    let n = p.iter().take_while(|c| c.is_ascii_digit()).count();
    (
        std::str::from_utf8(&p[..n])
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        n,
    )
}

fn runtime_size_align(t: &[u8]) -> (u64, u64) {
    let (mut size, mut align) = (0u64, 0u64);
    let t = CString::new(t).unwrap_or_default();
    type Measure = extern "C" fn(*const c_char, *mut u64, *mut u64) -> *const c_char;
    let f = symbol(Some(OBJC_FOUNDATION), c"NSGetSizeAndAlignment");
    // SAFETY: NSGetSizeAndAlignment with a type string and two writable words.
    unsafe { core::mem::transmute::<*mut c_void, Measure>(f)(t.as_ptr(), &mut size, &mut align) };
    (size, align)
}

/// Whether a union member is made of integers only: what follows it.
fn oracle_intonly<'a>(p: &'a [u8], ok: &mut bool) -> &'a [u8] {
    let p = oracle_quals(p);
    let c = at(p, 0);
    if c != 0 && b"cCsSiIlLqQB*#:%".contains(&c) {
        return skip(p, 1);
    }
    if c == b'^' || c == b'@' {
        return oracle_type(p, true, false, &mut Oracle::default());
    }
    if c == b'[' {
        let end = oracle_close(p, b'[', b']');
        let (n, digits) = number(skip(p, 1));
        if n == 0 {
            *ok = false;
        }
        oracle_intonly(skip(p, 1 + digits), ok);
        return end.unwrap_or_default();
    }
    if c == b'{' || c == b'(' {
        let Some(end) = oracle_close(p, c, if c == b'{' { b'}' } else { b')' }) else {
            *ok = false;
            return &[];
        };
        let group = &p[..p.len() - end.len()];
        let mut members = 0;
        match group.iter().position(|&c| c == b'=') {
            Some(eq) => {
                let mut q = &p[eq + 1..];
                while *ok && q.len() > end.len() + 1 {
                    if at(q, 0) == b'"' {
                        q = past_quoted(q);
                        continue;
                    }
                    q = oracle_intonly(q, ok);
                    members += 1;
                }
            }
            None => *ok = false,
        }
        if members == 0 {
            *ok = false;
        }
        return end;
    }
    *ok = false;
    skip(p, 1)
}

/// The test's own reading of one type of an encoding: what follows it.
fn oracle_type<'a>(p: &'a [u8], member: bool, result: bool, o: &mut Oracle) -> &'a [u8] {
    let p = oracle_quals(p);
    let c = at(p, 0);
    if c != 0 && b"cCsSiIlLqQfdB*#:%".contains(&c) {
        o.leaves += 1;
        return skip(p, 1);
    }
    if c == b'v' {
        if !result {
            o.fail(OBJC_VOID_VALUE);
        }
        return skip(p, 1);
    }
    if c == b'^' || c == b'j' {
        if c == b'j' {
            o.fail(OBJC_COMPLEX);
        }
        let q = oracle_type(skip(p, 1), false, true, &mut Oracle::default());
        o.leaves += 1;
        return q;
    }
    if c == b'@' {
        o.leaves += 1;
        let p = skip(p, 1);
        return match at(p, 0) {
            b'?' if at(p, 1) == b'<' => oracle_close(skip(p, 1), b'<', b'>').unwrap_or_default(),
            b'?' => skip(p, 1),
            b'"' => past_quoted(p),
            _ => p,
        };
    }
    if c == b'(' {
        let mut ok = true;
        let end = oracle_intonly(p, &mut ok);
        let (mut size, mut align) = (0, 0);
        if ok && !end.is_empty() {
            (size, align) = runtime_size_align(&p[..p.len() - end.len()]);
        }
        if !ok || size == 0 || align == 0 {
            o.fail(OBJC_UNION);
        } else if size / align > 16 {
            o.fail(OBJC_ENGINE);
        }
        if ok && align != 0 {
            o.leaves += size / align;
        }
        return end;
    }
    let code = match c {
        b'b' => OBJC_BITFIELD,
        b'D' => OBJC_LONG_DOUBLE,
        b't' | b'T' => OBJC_INT128,
        b'?' => OBJC_UNKNOWN,
        _ => 0,
    };
    if code != 0 {
        o.fail(code);
        let p = skip(p, 1);
        return skip(p, number(p).1);
    }
    if c == b'[' {
        let end = oracle_close(p, b'[', b']').unwrap_or_default();
        if !member {
            o.leaves += 1;
            return end;
        }
        let (n, digits) = number(skip(p, 1));
        if n == 0 || n > 16 {
            o.fail(OBJC_ENGINE);
        }
        let mut inner = Oracle::default();
        oracle_type(skip(p, 1 + digits), true, false, &mut inner);
        if inner.rc != OBJC_OK {
            o.fail(inner.rc);
        }
        o.leaves += n * inner.leaves;
        return end;
    }
    if c == b'{' && p.starts_with(KNOWN_BITFIELD_STRUCT) {
        o.leaves += 9;
        return skip(p, KNOWN_BITFIELD_STRUCT.len());
    }
    if c == b'{' {
        let end = oracle_close(p, b'{', b'}').unwrap_or_default();
        let group = &p[..p.len() - end.len()];
        let Some(eq) = group.iter().position(|&c| c == b'=') else {
            o.fail(OBJC_OPAQUE);
            return end;
        };
        let mut q = &p[eq + 1..];
        let mut members = 0;
        let mut inner = Oracle::default();
        while q.len() > end.len() + 1 {
            if at(q, 0) == b'"' {
                q = past_quoted(q);
            }
            if q.len() <= end.len() + 1 {
                break;
            }
            q = oracle_type(q, true, false, &mut inner);
            members += 1;
        }
        if inner.rc != OBJC_OK {
            o.fail(inner.rc);
        }
        if members == 0 {
            o.fail(OBJC_OPAQUE);
        }
        if inner.leaves > 16 {
            o.deferred = true;
        }
        o.leaves += inner.leaves;
        return end;
    }
    o.fail(OBJC_MALFORMED);
    skip(p, 1)
}

/// A malloc'd C string of the runtime's, freed.
fn taken(p: *mut c_char) -> Vec<u8> {
    let v = text_of(p).as_bytes().to_vec();
    // SAFETY: method_copy* results are malloc'd.
    unsafe { libc::free(p.cast()) };
    v
}

fn oracle(m: O) -> u32 {
    let mut o = Oracle::default();
    // SAFETY (the method_* calls): a method of a registered class.
    // SAFETY: a class, method, property or protocol the runtime has.
    let rt_type = taken(unsafe { rt::method_copyReturnType(m) });
    oracle_type(&rt_type, false, true, &mut o);
    // SAFETY: as above.
    let n = unsafe { rt::method_getNumberOfArguments(m) };
    for i in 0..n {
        if o.rc != OBJC_OK {
            break;
        }
        if i == 16 {
            return OBJC_TOO_MANY_ARGS;
        }
        // SAFETY: as above.
        let t = taken(unsafe { rt::method_copyArgumentType(m, i) });
        oracle_type(&t, false, false, &mut o);
    }
    if o.rc == OBJC_OK && o.deferred {
        return OBJC_ENGINE;
    }
    o.rc
}

fn class_size(c: u8, st: &AbiStruct) -> u64 {
    match c {
        b'v' => 0,
        b'b' | b'B' => 1,
        b'h' | b'H' => 2,
        b'i' | b'u' | b'f' => 4,
        b'{' => st.size as u64,
        _ => 8,
    }
}

fn runtime_size(t: &[u8]) -> u64 {
    let q = oracle_quals(t);
    match at(q, 0) {
        b'v' => 0,
        b'[' => 8,
        b'l' | b'L' => 4,
        _ if q == KNOWN_BITFIELD_STRUCT => 20,
        _ => runtime_size_align(t).0,
    }
}

#[derive(Default)]
struct Tally {
    methods: u32,
    converted: u32,
    refused: std::collections::BTreeMap<i32, (u32, String)>,
}

fn parse(notation: &str) -> (i32, AbiSig) {
    let n = cs(notation);
    let mut sig = AbiSig::default();
    // SAFETY: a C string and a writable record.
    let r = unsafe { abi_parse(n.as_ptr(), &mut sig) };
    (r, sig)
}

fn sweep_class(c: O, t: &mut Tally) {
    let mut count = 0;
    // SAFETY: a class and a writable count.
    let list = unsafe { rt::class_copyMethodList(c, &mut count) };
    for i in 0..count as usize {
        // SAFETY: the list's methods.
        let (m, enc) = unsafe {
            let m = *list.add(i);
            (m, rt::method_getTypeEncoding(m))
        };
        if enc.is_null() {
            continue;
        }
        // SAFETY: the runtime's strings.
        let (enc, class, selector) = unsafe {
            (
                CStr::from_ptr(enc),
                rt::class_getName(c),
                rt::sel_getName(rt::method_getName(m)),
            )
        };
        let who = || format!("{} {} {enc:?}", text_of(class), text_of(selector));
        let n = notation(enc, NOTATION_MAX);
        let want = oracle(m) as i32;
        t.methods += 1;
        check!(
            n.rc == want,
            "{}: converter says {}, the runtime's own types say {}",
            who(),
            refusal(n.rc),
            refusal(want)
        );
        if n.rc != OBJC_OK as i32 {
            let e = t.refused.entry(n.rc).or_insert_with(|| (0, who()));
            e.0 += 1;
            continue;
        }
        t.converted += 1;
        let (r, sig) = parse(&n.text);
        check!(r == OK, "{enc:?}: notation {} does not parse", n.text);
        // SAFETY: a method.
        let args = unsafe { rt::method_getNumberOfArguments(m) };
        check!(
            n.nargs == args as i32 && sig.nargs == args as i32,
            "{enc:?}: {} arguments in {}, the runtime says {args}",
            sig.nargs,
            n.text
        );
        // SAFETY: a method.
        let rt_type = taken(unsafe { rt::method_copyReturnType(m) });
        let (got, want) = (class_size(sig.ret as u8, &sig.ret_struct), runtime_size(&rt_type));
        check!(
            got == want,
            "{}: the result is {got} bytes as {}, the runtime says {want}",
            who(),
            sig.ret as u8 as char
        );
        for a in 0..args.min(sig.nargs.max(0) as u32) {
            // SAFETY: as above.
            let t = taken(unsafe { rt::method_copyArgumentType(m, a) });
            let k = a as usize;
            let (got, want) = (class_size(sig.arg[k] as u8, &sig.arg_struct[k]), runtime_size(&t));
            check!(
                got == want,
                "{}: argument {a} is {got} bytes, the runtime says {want}",
                who()
            );
        }
    }
    // SAFETY: the list is malloc'd.
    unsafe { libc::free(list.cast()) };
}

fn test_encoding_sweep() {
    let mut t = Tally::default();
    let mut classes = 0;
    for (image, probe) in [(OBJC_FOUNDATION, c"NSLog"), (BRIDGE_COREFOUNDATION, c"CFRetain")] {
        // SAFETY: an image already loaded, a symbol of it and a writable record.
        let (found, info) = unsafe {
            let mut info: libc::Dl_info = zeroed();
            let h = libc::dlopen(image.as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD);
            let p = if h.is_null() { h } else { libc::dlsym(h, probe.as_ptr()) };
            (!p.is_null() && libc::dladdr(p, &mut info) != 0, info)
        };
        if !found {
            check!(false, "cannot find the image of {image:?}");
            continue;
        }
        let mut n = 0;
        // SAFETY: an image path and a writable count.
        let names = unsafe { rt::objc_copyClassNamesForImage(info.dli_fname, &mut n) };
        for i in 0..n as usize {
            // SAFETY: the list's names.
            let c = unsafe { rt::objc_getClass(*names.add(i)) };
            if c.is_null() {
                continue;
            }
            classes += 1;
            sweep_class(c, &mut t);
            sweep_class(meta_of(c), &mut t);
        }
        // SAFETY: the list is malloc'd.
        unsafe { libc::free(names.cast()) };
    }
    check!(
        classes > 500 && t.methods > 10000,
        "swept {classes} classes and {} methods",
        t.methods
    );
    eprintln!(
        "objcbridge: {classes} classes, {} method encodings, {} converted",
        t.methods, t.converted
    );
    for (r, (n, example)) in &t.refused {
        eprintln!("objcbridge:   {n:5} refused for {}, e.g. {example}", refusal(*r));
    }
}

/// (count, classes, reason) of objc_format_classes into `cap` bytes.
fn format_classes(fmt: *const c_char, dialect: u32, cap: usize) -> (i32, String, Option<&'static str>) {
    let mut out = [0 as c_char; 600];
    let unset = c"unset";
    let mut why = unset.as_ptr();
    // SAFETY: a C string or null, `cap` writable bytes and a writable pointer.
    let n = unsafe { objc_format_classes(fmt, dialect as i32, out.as_mut_ptr(), cap, &mut why) };
    (
        n,
        text_of(out.as_ptr()).to_string(),
        (!why.is_null() && why != unset.as_ptr()).then(|| text_of(why)),
    )
}

fn test_formats() {
    for (dialect, fmt, classes) in FORMATS {
        let (n, out, why) = format_classes(fmt.as_ptr(), dialect, 64);
        check!(
            n == classes.len() as i32 && out == classes && why.is_none(),
            "dialect {dialect} {fmt:?}: {n} classes \"{out}\", want \"{classes}\" ({why:?})"
        );
    }
    for (dialect, fmt, part) in FORMAT_REFUSALS {
        let (n, _, why) = format_classes(fmt.as_ptr(), dialect, 64);
        check!(
            n == -1 && why.is_some_and(|w| w.contains(part)),
            "dialect {dialect} {fmt:?}: {n}, reason {why:?}, want a refusal naming {part}"
        );
    }
    let max = OBJC_VARIADIC_MAX as usize;
    let many = cs(&"%d".repeat(max + 1));
    let (n, _, why) = format_classes(many.as_ptr(), OBJC_FMT_C, max + 1);
    check!(
        n == -1 && why.is_some_and(|w| w.contains("more")),
        "more conversions than slots is refused"
    );
    let exact = cs(&"%d".repeat(max));
    check!(
        format_classes(exact.as_ptr(), OBJC_FMT_C, max + 1).0 == max as i32,
        "exactly as many as slots is taken"
    );
    check!(
        format_classes(core::ptr::null(), OBJC_FMT_CF, max + 1).0 == 0,
        "a null format consumes nothing"
    );
}

fn variadic(s: &CStr) -> Option<&'static ObjcVariadic> {
    // SAFETY: a C string; the table is static.
    unsafe { objc_variadic(s.as_ptr()).as_ref() }
}

fn test_variadic_table() {
    for (s, kind, arg, dialect) in VARIADIC {
        let v = variadic(s);
        check!(
            v.is_some_and(|v| v.kind == kind as i32
                && v.arg == arg
                && (kind != OBJC_VA_FORMAT || v.dialect == dialect as i32)),
            "{s:?} is variadic of kind {kind} at argument {arg}"
        );
    }
    for s in [
        c"exceptionWithName:reason:userInfo:",
        c"initWithObjects:count:",
        c"arrayWithObjects:count:",
        c"stringWithString:",
        c"length",
    ] {
        check!(variadic(s).is_none(), "{s:?} is not variadic");
    }
    for (s, arg, va) in [
        (c"initWithFormat:arguments:", 2, 3),
        (c"initWithFormat:locale:arguments:", 2, 4),
        (c"initWithValidatedFormat:validFormatSpecifiers:arguments:error:", 2, 4),
        (c"raise:format:arguments:", 3, 4),
        (c"predicateWithFormat:arguments:", 2, 3),
    ] {
        let v = variadic(s);
        check!(
            v.is_some_and(|v| v.kind == OBJC_VA_LIST as i32 && v.arg == arg && v.va == va),
            "{s:?} takes its format at argument {arg} and a va_list at {va}"
        );
    }
}

fn va_start(notation: &str, cpu: &Cpu, va: &mut AbiVaList) -> bool {
    let (r, sig) = parse(notation);
    check!(r == OK, "{notation} parses");
    // SAFETY: a parsed signature, the CPU and a writable cursor.
    unsafe { abi_va_start(&sig, cpu, va) == OK }
}

/// The next variadic word of class `c`: (status, value).
fn va_arg(va: &mut AbiVaList, cpu: &Cpu, c: u8) -> (i32, u64) {
    let mut v = 0;
    // SAFETY: a started cursor and a writable word.
    let r = unsafe { abi_va_arg(va, cpu, c as c_char, &mut v) };
    (r, v)
}

fn test_va_cursor() {
    // SAFETY: a record of integers and pointers.
    let mut va: AbiVaList = unsafe { zeroed() };
    let cpu = fresh_cpu();
    set_args(
        cpu,
        &[
            0x1000,
            0xffff_ffff_0000_0000 | 0xffff_fff6,
            0x1234_5678_9abc_def0,
            0x2000,
            0xdead_0000_0000_0007,
            0,
        ],
    );
    cpu.xmm.0[0].lo = 0x3ff8_0000_0000_0000;
    cpu.xmm.0[1].lo = 0x4004_0000_0000_0000;
    stack_arg(cpu, 0, 0x7777_0000_0000_0011);
    stack_arg(cpu, 1, 0x3000);
    check!(va_start("i(p)", cpu, &mut va), "va_start over i(p)");
    let wants: [(u8, u64); 9] = [
        (b'i', -10i64 as u64),
        (b'd', 0x3ff8_0000_0000_0000),
        (b'L', 0x1234_5678_9abc_def0),
        (b'p', 0x2000),
        (b'u', 7),
        (b'p', 0),
        (b'd', 0x4004_0000_0000_0000),
        (b'i', 0x11),
        (b'l', 0x3000),
    ];
    for (i, (c, want)) in wants.into_iter().enumerate() {
        let (r, v) = va_arg(&mut va, cpu, c);
        check!(
            r == OK && v == want,
            "variadic word {i} of class {}: {v:#x} ({r}), want {want:#x}",
            c as char
        );
    }

    let cpu = fresh_cpu();
    set_args(cpu, &[5, 0x55, 0x66]);
    stack_arg(cpu, 0, 0x400c_0000_0000_0000);
    stack_arg(cpu, 1, 0x77);
    check!(va_start("v(ddddddddi)", cpu, &mut va), "va_start after eight doubles");
    check!(
        va_arg(&mut va, cpu, b'l') == (OK, 0x55),
        "the next integer is rsi, after the named int took rdi"
    );
    check!(
        va_arg(&mut va, cpu, b'd') == (OK, 0x400c_0000_0000_0000),
        "a double past xmm7 is the first eightbyte"
    );
    check!(
        va_arg(&mut va, cpu, b'l') == (OK, 0x66),
        "an integer after it is rdx, not the stack"
    );

    let cpu = fresh_cpu();
    set_args(cpu, &[0xaaaa, 1, 2, 3, 4, 0x99]);
    cpu.xmm.0[2].lo = 0x4020_0000_0000_0000;
    check!(
        va_start("{LLL}(p{LL}p{dd})", cpu, &mut va),
        "va_start past the result pointer and structures"
    );
    check!(va_arg(&mut va, cpu, b'l') == (OK, 0x99), "the next integer is r9");
    check!(
        va_arg(&mut va, cpu, b'd') == (OK, 0x4020_0000_0000_0000),
        "the next double is xmm2"
    );

    let cpu = fresh_cpu();
    set(cpu, R9, 0x606);
    for (i, v) in [0xa, 0xb, 0xc].into_iter().enumerate() {
        stack_arg(cpu, i as u64, v);
    }
    check!(
        va_start("v(lllll{LL}l)", cpu, &mut va),
        "va_start past a stacked structure"
    );
    check!(
        va_arg(&mut va, cpu, b'l') == (OK, 0xc),
        "the first variadic word is stack 16"
    );
    for &bad in b"fbBhH{c" {
        check!(
            va_arg(&mut va, cpu, bad).0 == ocerz::types::EUNSUP,
            "class {} is no variadic argument",
            bad as char
        );
    }
    // SAFETY: a null signature is refused.
    check!(
        // SAFETY: as the function asks: null where it is allowed, and otherwise live test data.
        unsafe { abi_va_start(core::ptr::null(), cpu, &mut va) } == ocerz::types::EUNDEF,
        "va_start with none"
    );
}

const MH_MAGIC: u32 = 0xfeed_face;
const MH_MAGIC_64: u32 = 0xfeed_facf;
const MH_DYLIB: u32 = 6;
const LC_SEGMENT_64: u32 = 0x19;

/// One 64-bit segment command with its sections, `(sectname, address, size)`.
fn segment(segname: &str, sects: &[(&str, u64, u64)]) -> Vec<u8> {
    let mut out = vec![0u8; 72 + 80 * sects.len()];
    let size = out.len() as u32;
    let mut put = |at: usize, v: &[u8]| out[at..at + v.len()].copy_from_slice(v);
    put(0, &LC_SEGMENT_64.to_le_bytes());
    put(4, &size.to_le_bytes());
    put(8, segname.as_bytes());
    put(64, &(sects.len() as u32).to_le_bytes());
    for (i, (name, addr, len)) in sects.iter().enumerate() {
        let base = 72 + 80 * i;
        put(base, &name.as_bytes()[..name.len().min(16)]);
        put(base + 16, segname.as_bytes());
        put(base + 32, &addr.to_le_bytes());
        put(base + 40, &len.to_le_bytes());
    }
    out
}

/// Writes a dylib header and its segment commands at `at`.
fn write_header(at: u64, segments: &[Vec<u8>]) -> *const u8 {
    let size: usize = segments.iter().map(Vec::len).sum();
    let mut h = Vec::new();
    for w in [MH_MAGIC_64, 0, 0, MH_DYLIB, segments.len() as u32, size as u32, 0, 0] {
        h.extend_from_slice(&w.to_le_bytes());
    }
    for s in segments {
        h.extend_from_slice(s);
    }
    common::put_guest(at, &h);
    g2h(at).cast()
}

fn fix_selrefs(img: *const u8, slide: i64) -> i32 {
    // SAFETY: a mapped image, or null.
    unsafe { objcbridge_fix_selrefs(img, slide) }
}

fn test_selrefs() {
    let base = ocerz_map_anywhere(0x4000, RW);
    check!(base != 0, "an image page");
    fill(base, 0, 0x4000);
    let (strings, selrefs, msgrefs, text, other) = (0x2000u64, 0x3000, 0x3040, 0x3080, 0x30c0);
    let names = ["length", "fooBar:baz:", "count", "ocerzTestSelectorNobodyRegistered:"];
    let mut at = strings;
    let addr = names.map(|n| {
        let here = at;
        common::put_guest(base + here, n.as_bytes());
        at += n.len() as u64 + 1;
        here
    });
    let data = segment(
        "__DATA_CONST",
        &[
            ("__objc_selrefs", selrefs, 32),
            ("__objc_msgrefs", msgrefs, 16),
            ("__objc_classref", other, 8),
        ],
    );
    let tseg = segment("__TEXT", &[("__objc_selrefs", text, 8)]);
    let img = write_header(base, &[data, tseg]);
    for (at, v) in [
        (selrefs, base + addr[0]),
        (selrefs + 8, 0),
        (selrefs + 16, base + addr[1]),
        (selrefs + 24, base + addr[3]),
        (msgrefs, 0x1234),
        (msgrefs + 8, base + addr[2]),
        (text, base + addr[0]),
        (other, base + addr[0]),
    ] {
        ocerz_st(base + at, 8, v);
    }
    let n = fix_selrefs(img, base as i64);
    check!(n == 4, "four selector words rewritten, got {n}");
    check!(
        ld(base + selrefs, 8) == gsel("length"),
        "a selref becomes the native SEL"
    );
    check!(ld(base + selrefs + 8, 8) == 0, "a null selref stays null");
    check!(ld(base + selrefs + 16, 8) == gsel("fooBar:baz:"), "a second selref");
    let fresh = ld(base + selrefs + 24, 8);
    check!(
        fresh != base + addr[3] && fresh == gsel(names[3]),
        "an unregistered selector is registered"
    );
    common::put_guest(base + addr[3], b"X");
    // SAFETY: a selector.
    let registered = text_of(unsafe { rt::sel_getName(fresh as O) });
    check!(
        registered == names[3],
        "the registered name does not point into the image"
    );
    check!(
        ld(base + msgrefs, 8) == 0x1234,
        "a message reference keeps its implementation word"
    );
    check!(ld(base + msgrefs + 8, 8) == gsel("count"), "and gets the native SEL");
    check!(
        ld(base + text, 8) == base + addr[0],
        "a section of the name outside __DATA is untouched"
    );
    check!(
        ld(base + other, 8) == base + addr[0],
        "a __DATA section of another name is untouched"
    );
    check!(fix_selrefs(img, base as i64) == 0, "a second pass rewrites nothing");
    check!(fix_selrefs(core::ptr::null(), 0) == 0, "no image, nothing");
    let bad = MH_MAGIC;
    check!(
        fix_selrefs((&raw const bad).cast(), 0) == 0,
        "a 32-bit header is not walked"
    );
}

fn zero_results(cpu: &Cpu) -> bool {
    let x = |i: usize| (cpu.xmm.0[i].lo, cpu.xmm.0[i].hi);
    get(cpu, RAX) == 0 && get(cpu, RDX) == 0 && x(0) == (0, 0) && x(1) == (0, 0)
}

fn objc_super(at: u64, receiver: u64, class: u64) -> u64 {
    ocerz_st(at, 8, receiver);
    ocerz_st(at + 8, 8, class);
    at
}

fn test_nil() {
    let cpu = fresh_cpu();
    set_args(cpu, &[0, gsel("length")]);
    check!(run(objc_msg_send, cpu), "a send to nil returns");
    check!(zero_results(cpu), "a send to nil zeroes rax, rdx, xmm0 and xmm1");

    let buf = scratch() + 0x100;
    fill(buf, 0xaa, 64);
    let cpu = fresh_cpu();
    set_args(cpu, &[buf, 0, gsel("rectValue")]);
    check!(run(objc_msg_send_stret, cpu), "a _stret send to nil");
    check!(
        get(cpu, RAX) == buf && get(cpu, RDX) == 0 && cpu.xmm.0[0].lo == 0 && cpu.xmm.0[1].lo == 0,
        "it answers the result pointer in rax"
    );
    let b = guest_bytes(buf, 32);
    check!(
        b[0] == 0xaa && b[31] == 0xaa,
        "and leaves the memory, whose size no class says"
    );

    let sup = objc_super(scratch() + 0x200, 0, guest(cls("NSValue")));
    let cpu = fresh_cpu();
    set_args(cpu, &[buf, sup, gsel("rectValue")]);
    check!(run(objc_msg_send_super_stret, cpu), "a super _stret send to nil");
    let b = guest_bytes(buf, 33);
    check!(
        b[..32].iter().all(|&b| b == 0) && b[32] == 0xaa && get(cpu, RAX) == buf,
        "zeroes exactly the 32 bytes of the CGRect its class names"
    );

    let cpu = fresh_cpu();
    let sup = objc_super(scratch() + 0x220, 0, guest(cls("NSString")));
    set_args(cpu, &[sup, gsel("length")]);
    check!(
        run(objc_msg_send_super2, cpu) && get(cpu, RAX) == 0 && get(cpu, RDX) == 0,
        "a super2 send to nil answers zero"
    );
}

/// objc_msgSend with `a` in the integer argument registers: rax.
fn gsend(a: &[u64]) -> u64 {
    let cpu = fresh_cpu();
    set_args(cpu, a);
    run(objc_msg_send, cpu);
    get(cpu, RAX)
}

fn test_sends() {
    let hello = guest(nsstr("hello, world"));
    let cpu = fresh_cpu();
    set_args(cpu, &[hello, gsel("length")]);
    check!(
        run(objc_msg_send, cpu) && get(cpu, RAX) == 12,
        "-length answers 12, got {:#x}",
        get(cpu, RAX)
    );

    let cpu = fresh_cpu();
    set_args(cpu, &[hello, gsel("rangeOfString:"), gns("world")]);
    run(objc_msg_send, cpu);
    check!(
        get(cpu, RAX) == 7 && get(cpu, RDX) == 5,
        "-rangeOfString: answers {{7, 5}} in rax:rdx"
    );

    check!(
        gsend(&[hello, gsel("isEqual:"), gns("hello, world")]) == 1,
        "-isEqual: answers YES"
    );

    let cpu = fresh_cpu();
    set_args(cpu, &[guest(cls("NSNumber")), gsel("numberWithFloat:")]);
    cpu.xmm.0[0].lo = 0x3fc0_0000;
    run(objc_msg_send, cpu);
    let num = get(cpu, RAX);
    let cpu = fresh_cpu();
    set_args(cpu, &[num, gsel("doubleValue")]);
    run(objc_msg_send, cpu);
    check!(
        cpu.xmm.0[0].lo == 0x3ff8_0000_0000_0000 && cpu.xmm.0[0].hi == 0,
        "+numberWithFloat: takes a float from xmm0 and -doubleValue answers 1.5 in xmm0"
    );

    let cpu = fresh_cpu();
    set_args(
        cpu,
        &[
            guest(cls("NSString")),
            gsel("stringWithFormat:"),
            gns("%d|%@|%.2f|%ld|%s|%f|%c|%lu|%d"),
            0xffff_ffff_0000_0000 | u64::from(-42i32 as u32),
            gns("obj"),
            1_234_567_890_123,
        ],
    );
    cpu.xmm.0[0].lo = 0x4004_0000_0000_0000;
    cpu.xmm.0[1].lo = 0x3fe0_0000_0000_0000;
    stack_arg(cpu, 0, gstr("cstr"));
    stack_arg(cpu, 1, 0x00ab_cdef_0000_0000 | u64::from(b'Z'));
    stack_arg(cpu, 2, u64::MAX);
    stack_arg(cpu, 3, 0x1111_1111_0000_0007);
    run(objc_msg_send, cpu);
    let t = cfstr_text(get(cpu, RAX) as O);
    check!(
        t == "-42|obj|2.50|1234567890123|cstr|0.500000|Z|18446744073709551615|7",
        "+stringWithFormat: gathers registers, xmm and stack slots: \"{t}\""
    );

    let cpu = fresh_cpu();
    set_args(
        cpu,
        &[
            guest(cls("NSArray")),
            gsel("arrayWithObjects:"),
            gns("a"),
            gns("b"),
            gns("c"),
            gns("d"),
        ],
    );
    stack_arg(cpu, 0, gns("e"));
    stack_arg(cpu, 1, 0);
    run(objc_msg_send, cpu);
    let count = count_of(get(cpu, RAX) as O);
    check!(
        count == 5,
        "+arrayWithObjects: stops at the nil on the stack, got {count}"
    );
    let empty = gsend(&[guest(cls("NSArray")), gsel("arrayWithObjects:"), 0]);
    let count = count_of(empty as O);
    check!(
        count == 0,
        "+arrayWithObjects:nil reads no variadic argument, got {count}"
    );

    let rect = [1.5f64, 2.5, 30.0, 40.0];
    // SAFETY: +valueWithRect: takes a CGRect, four doubles in v0-v3.
    let value = unsafe {
        msg::<extern "C" fn(O, O, f64, f64, f64, f64) -> O>()(
            cls("NSValue"),
            sel("valueWithRect:"),
            rect[0],
            rect[1],
            rect[2],
            rect[3],
        )
    };
    let out = scratch() + 0x300;
    fill(out, 0x55, 40);
    let cpu = fresh_cpu();
    set_args(cpu, &[out, guest(value), gsel("rectValue")]);
    check!(run(objc_msg_send_stret, cpu), "-rectValue by _stret");
    let want: Vec<u8> = rect.iter().flat_map(|d| d.to_le_bytes()).collect();
    let b = guest_bytes(out, 33);
    check!(
        b[..32] == want[..] && b[32] == 0x55 && get(cpu, RAX) == out,
        "writes the CGRect through the guest's pointer and answers it in rax"
    );

    let mstr = send1(cls("NSMutableString"), "stringWithString:", nsstr("abc"));
    let sup = objc_super(scratch() + 0x400, guest(mstr), guest(meta_of(mstr)));
    let cpu = fresh_cpu();
    set_args(cpu, &[sup, gsel("length")]);
    run(objc_msg_send_super, cpu);
    check!(
        get(cpu, RAX) == 3,
        "a super send through a guest objc_super reaches the receiver"
    );

    let buf = scratch() + 0x500;
    let cpu = fresh_cpu();
    set_args(
        cpu,
        &[
            buf,
            64,
            gstr("%d %s %.2f %ld %p %c%%"),
            0xdead_beef_0000_0000 | u64::from(-7i32 as u32),
            gstr("str"),
            -5i64 as u64,
        ],
    );
    cpu.xmm.0[0].lo = 0x400c_0000_0000_0000;
    stack_arg(cpu, 0, 0x1234);
    stack_arg(cpu, 1, 0x7700_0000_0000_0000 | u64::from(b'k'));
    check!(run(fmt_snprintf, cpu), "snprintf crosses");
    let t = guest_text(buf);
    check!(
        t == "-7 str 3.50 -5 0x1234 k%" && get(cpu, RAX) == 24,
        "snprintf formats \"{t}\""
    );

    let cpu = fresh_cpu();
    set_args(cpu, &[buf, 4, gstr("%s"), gstr("truncated")]);
    run(fmt_snprintf, cpu);
    check!(
        guest_text(buf) == "tru" && get(cpu, RAX) == 9,
        "snprintf truncates and answers the full length"
    );

    let (gva, saved, overflow) = (scratch() + 0x800, scratch() + 0x840, scratch() + 0x940);
    ocerz_st(gva, 4, 40);
    ocerz_st(gva + 4, 4, 160);
    ocerz_st(gva + 8, 8, overflow);
    ocerz_st(gva + 16, 8, saved);
    ocerz_st(saved + 40, 8, 0xdead_beef_0000_0000 | u64::from(-7i32 as u32));
    ocerz_st(saved + 160, 8, 0x400c_0000_0000_0000);
    ocerz_st(overflow, 8, gstr("str"));
    ocerz_st(overflow + 8, 8, 0x4004_0000_0000_0000);
    ocerz_st(overflow + 16, 8, -5i64 as u64);
    let cpu = fresh_cpu();
    set_args(cpu, &[buf, 64, gstr("%d %s %.2f %.2f %ld"), gva]);
    check!(run(fmt_vsnprintf, cpu), "vsnprintf crosses");
    let t = guest_text(buf);
    check!(
        t == "-7 str 3.50 2.50 -5" && get(cpu, RAX) == 19,
        "vsnprintf gathers the save and overflow areas: \"{t}\""
    );
    check!(
        ld(gva, 4) == 40 && ld(gva + 4, 4) == 160 && ld(gva + 8, 8) == overflow,
        "vsnprintf preserves the supplied va_list storage"
    );

    let strp = scratch() + 0x600;
    let cpu = fresh_cpu();
    set_args(cpu, &[strp, gstr("%d-%d"), 4, 2]);
    run(fmt_asprintf, cpu);
    let p = ld(strp, 8) as *mut c_char;
    check!(
        !p.is_null() && text_of(p) == "4-2" && get(cpu, RAX) == 3,
        "asprintf allocates \"4-2\""
    );
    // SAFETY: asprintf's malloc'd string.
    unsafe { libc::free(p.cast()) };

    let [r, w] = pipe();
    let cpu = fresh_cpu();
    set_args(cpu, &[w as u64 | 0xffff_ffff_0000_0000, gstr("fd %d %f\n"), 9]);
    cpu.xmm.0[0].lo = 0x3fd0_0000_0000_0000;
    run(fmt_dprintf, cpu);
    let mut got = [0u8; 64];
    // SAFETY: the pipe's read end and a buffer of that size.
    let n = unsafe { libc::read(r, got.as_mut_ptr().cast(), 63) };
    check!(
        n == 14 && &got[..14] == b"fd 9 0.250000\n" && get(cpu, RAX) == 14,
        "dprintf writes to the int fd from edi, ignoring the upper half"
    );
    close(r);
    close(w);

    let cpu = fresh_cpu();
    set_args(cpu, &[w as u64, gstr("closed %d\n"), 1]);
    // SAFETY: this thread's errno.
    unsafe { *libc::__error() = 0 };
    run(fmt_dprintf, cpu);
    let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    check!(
        get(cpu, RAX) as i32 == -1 && e == libc::EBADF,
        "dprintf to a closed fd answers -1 EBADF, errno {e}"
    );

    let cpu = fresh_cpu();
    set_args(cpu, &[buf, 0, 64, gstr("chk %s %d"), gstr("ok"), 3]);
    run(fmt_sprintf_chk, cpu);
    check!(
        guest_text(buf) == "chk ok 3" && get(cpu, RAX) == 8,
        "__sprintf_chk takes its format fourth"
    );

    let cpu = fresh_cpu();
    set_args(cpu, &[buf, 64, 0, 64, gstr("%s|%d|%d"), gstr("snchk")]);
    stack_arg(cpu, 0, 11);
    stack_arg(cpu, 1, 12);
    run(fmt_snprintf_chk, cpu);
    check!(
        guest_text(buf) == "snchk|11|12",
        "__snprintf_chk takes variadics from r9 then the stack: {}",
        guest_text(buf)
    );

    let cpu = fresh_cpu();
    set_args(cpu, &[0, 0, gns("cf %d %@ %.1f"), 5, gns("x")]);
    cpu.xmm.0[0].lo = 0x4022_0000_0000_0000;
    run(fmt_cfstring_create_with_format, cpu);
    let t = cfstr_text(get(cpu, RAX) as O);
    check!(t == "cf 5 x 9.0", "CFStringCreateWithFormat: \"{t}\"");

    let mutable = send1(cls("NSMutableString"), "stringWithString:", nsstr("m"));
    let cpu = fresh_cpu();
    set_args(cpu, &[guest(mutable), 0, gns("+%lu"), 77]);
    let ok = run(fmt_cfstring_append_format, cpu);
    let t = cfstr_text(mutable);
    check!(t == "m+77" && ok && get(cpu, RAX) == 0, "CFStringAppendFormat: \"{t}\"");

    // SAFETY: reads this thread's bridge frames.
    check!(
        // SAFETY: as the function asks: null where it is allowed, and otherwise live test data.
        unsafe { ocerz::bridge::bridge_in_flight() }.is_null(),
        "no bridge frame is left raised"
    );
}

fn pipe() -> [i32; 2] {
    let mut p = [0; 2];
    // SAFETY: two writable ints.
    check!(unsafe { libc::pipe(p.as_mut_ptr()) } == 0, "a pipe");
    p
}

fn close(fd: i32) {
    // SAFETY: a descriptor of this test's.
    unsafe { libc::close(fd) };
}

/// Runs `f` in a forked child with fd 2 in a pipe: (stderr, wait status).
fn child(f: impl FnOnce()) -> Option<(String, i32)> {
    let [r, w] = pipe();
    // SAFETY: the child runs `f` and exits; the parent drains and reaps.
    let pid = unsafe {
        libc::fflush(core::ptr::null_mut());
        libc::fork()
    };
    if pid == 0 {
        // SAFETY: the pipe's ends.
        unsafe {
            libc::close(r);
            libc::dup2(w, 2);
        }
        f();
        // SAFETY: leaves at once.
        unsafe { libc::_exit(0) };
    }
    close(w);
    let mut err = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        // SAFETY: the pipe's read end and a buffer of that size.
        let n = unsafe { libc::read(r, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
        err.extend_from_slice(&buf[..n as usize]);
    }
    close(r);
    let mut status = 0;
    // SAFETY: the child.
    let ok = pid > 0 && unsafe { libc::waitpid(pid, &mut status, 0) } == pid;
    ok.then(|| (String::from_utf8_lossy(&err).into_owned(), status))
}

fn exited(status: i32, code: i32) -> bool {
    libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == code
}

fn check_refused(what: &str, got: Option<(String, i32)>, message: &str) {
    check!(got.is_some(), "{what}: child ran");
    let Some((err, status)) = got else { return };
    check!(exited(status, 72), "{what}: exits 72, status {status:#x}: {err}");
    let named = (err.contains("ocerz: bridge: ") || err.contains("ocerz: blocks: ")) && err.contains(message);
    check!(named, "{what}: stderr names it: {err}");
}

fn r_memory_plain(cpu: &mut Cpu) {
    // SAFETY: +valueWithRect: takes four doubles.
    let v = unsafe {
        msg::<extern "C" fn(O, O, f64, f64, f64, f64) -> O>()(cls("NSValue"), sel("valueWithRect:"), 1.0, 2.0, 3.0, 4.0)
    };
    set_args(cpu, &[guest(v), gsel("rectValue")]);
}

fn r_stret_small(cpu: &mut Cpu) {
    set_args(cpu, &[scratch() + 0x100, gns("abc"), gsel("length")]);
}

fn r_fpret(cpu: &mut Cpu) {
    set_args(cpu, &[gns("abc"), gsel("doubleValue")]);
}

fn r_unrecognized(cpu: &mut Cpu) {
    set_args(cpu, &[gns("abc"), gsel("ocerzNoSuchMethod")]);
}

static UNSIGNED_DESCRIPTOR: [u64; 2] = [0, 32];

fn array_of(s: &str) -> u64 {
    guest(send1(cls("NSArray"), "arrayWithObject:", nsstr(s)))
}

/// A global block in guest memory.
fn guest_block(isa: u64, flags: u64, invoke: u64) -> u64 {
    let block = scratch() + 0x700;
    ocerz_st(block, 8, isa);
    ocerz_st(block + 8, 8, flags);
    ocerz_st(block + 16, 8, invoke);
    ocerz_st(block + 24, 8, guest(UNSIGNED_DESCRIPTOR.as_ptr().cast()));
    block
}

fn r_guest_block(cpu: &mut Cpu) {
    let isa = guest(symbol(None, c"_NSConcreteGlobalBlock"));
    let block = guest_block(isa, 0x1000_0000, scratch() + 0x800);
    set_args(cpu, &[array_of("x"), gsel("enumerateObjectsUsingBlock:"), block]);
}

fn r_guest_fnptr(cpu: &mut Cpu) {
    // SAFETY: +pointerFunctionsWithOptions: takes a word.
    let f = unsafe {
        msg::<extern "C" fn(O, O, u64) -> O>()(cls("NSPointerFunctions"), sel("pointerFunctionsWithOptions:"), 0)
    };
    set_args(cpu, &[guest(f), gsel("setHashFunction:"), scratch() + 0x800]);
}

extern "C" fn bitfield_imp(_: O, _: O) -> u8 {
    0
}

/// A new subclass of NSObject with one method.
fn new_class(name: &str, method: &str, imp: *const c_void, types: &CStr) -> O {
    let name = cs(name);
    // SAFETY: a class under construction, then registered; the method's imp matches its types.
    unsafe {
        let c = rt::objc_allocateClassPair(cls("NSObject"), name.as_ptr(), 0);
        rt::class_addMethod(c, sel(method), imp, types.as_ptr());
        rt::objc_registerClassPair(c);
        c
    }
}

fn r_bitfield(cpu: &mut Cpu) {
    let imp = bitfield_imp as extern "C" fn(O, O) -> u8 as *const c_void;
    let c = new_class("OcerzBitfielder", "flagBits", imp, c"{?=b3b5}16@0:8");
    set_args(cpu, &[guest(send(c, "new")), gsel("flagBits")]);
}

fn r_va_null(cpu: &mut Cpu) {
    set_args(cpu, &[scratch() + 0x100, 64, gstr("%d"), 0]);
}

fn r_va_offsets(cpu: &mut Cpu) {
    r_va_null(cpu);
    let at = scratch() + 0x800;
    fill(at, 0, 24);
    ocerz_st(at, 4, 49);
    ocerz_st(at + 4, 4, 48);
    set(cpu, RCX, at);
}

fn r_va_fp_offset(cpu: &mut Cpu) {
    r_va_offsets(cpu);
    ocerz_st(get(cpu, RCX), 4, 0);
    ocerz_st(get(cpu, RCX) + 4, 4, 49);
}

fn r_va_saved(cpu: &mut Cpu) {
    r_va_offsets(cpu);
    ocerz_st(get(cpu, RCX), 4, 0);
}

fn r_va_overflow(cpu: &mut Cpu) {
    r_va_offsets(cpu);
    ocerz_st(get(cpu, RCX), 4, 48);
}

fn r_nslog_mixed(cpu: &mut Cpu) {
    set_args(cpu, &[gns("%1$@ %@")]);
}

fn r_null_super(cpu: &mut Cpu) {
    set_args(cpu, &[0, gsel("length")]);
}

fn test_refusals() {
    type Setup = fn(&mut Cpu);
    let refusals: [(&str, Setup, Handler, &str); 15] = [
        (
            "a MEMORY result through plain objc_msgSend",
            r_memory_plain,
            objc_msg_send,
            "rectValue] returns a structure System V returns in memory",
        ),
        (
            "a register result through objc_msgSend_stret",
            r_stret_small,
            objc_msg_send_stret,
            "length] was sent with objc_msgSend_stret, but its result",
        ),
        ("objc_msgSend_fpret", r_fpret, objc_msg_send_fpret, "long double result"),
        (
            "objc_msgSend_fp2ret",
            r_fpret,
            objc_msg_send_fp2ret,
            "long double _Complex result",
        ),
        (
            "an unrecognized selector",
            r_unrecognized,
            objc_msg_send,
            "ocerzNoSuchMethod] is not a selector the receiver recognizes",
        ),
        (
            "a guest block with no signature",
            r_guest_block,
            objc_msg_send,
            "a guest block handed to native code was called, and it cannot be: it has no signature",
        ),
        (
            "a guest function pointer",
            r_guest_fnptr,
            objc_msg_send,
            "setHashFunction:] cannot cross: argument 0 is an x86 function pointer",
        ),
        (
            "a bitfield result",
            r_bitfield,
            objc_msg_send,
            "flagBits] cannot cross: its method type encoding {",
        ),
        (
            "a null va_list",
            r_va_null,
            fmt_vsnprintf,
            "_vsnprintf: null guest va_list",
        ),
        (
            "invalid va_list GP offsets",
            r_va_offsets,
            fmt_vsnprintf,
            "invalid guest va_list offsets",
        ),
        (
            "invalid va_list FP offsets",
            r_va_fp_offset,
            fmt_vsnprintf,
            "invalid guest va_list offsets",
        ),
        (
            "a null va_list save area",
            r_va_saved,
            fmt_vsnprintf,
            "null guest va_list register save area",
        ),
        (
            "a null va_list overflow area",
            r_va_overflow,
            fmt_vsnprintf,
            "null guest va_list overflow area",
        ),
        (
            "NSLog mixing positional and sequential",
            r_nslog_mixed,
            fmt_nslog,
            "_NSLog refuses the format \"%1$@ %@\": it has positional and sequential arguments mixed",
        ),
        (
            "a null objc_super",
            r_null_super,
            objc_msg_send_super,
            "_objc_msgSendSuper was handed a null struct objc_super",
        ),
    ];
    for (what, setup, handler, message) in refusals {
        let got = child(|| {
            let cpu = fresh_cpu();
            setup(cpu);
            // SAFETY: the harness VM and the CPU set up for the refused call.
            unsafe { handler(vm(), cpu) };
        });
        check_refused(what, got, message);
    }
}

fn test_callables_allowed() {
    let empty_array = || guest(send(cls("NSArray"), "array"));
    let got = child(|| {
        let a = empty_array();
        gsend(&[a, gsel("enumerateObjectsUsingBlock:"), 0]);
    });
    check!(
        got.as_ref().is_some_and(|(e, _)| !e.contains("cannot cross")),
        "a null block is not refused: {got:?}"
    );
    let got = child(|| {
        let a = empty_array();
        let isa = guest(symbol(None, c"_NSConcreteGlobalBlock"));
        let block = guest_block(isa, 1 << 28, guest(symbol(None, c"strlen")));
        gsend(&[a, gsel("enumerateObjectsUsingBlock:"), block]);
    });
    check!(
        got.as_ref()
            .is_some_and(|(e, s)| !e.contains("cannot cross") && exited(*s, 0)),
        "a block whose invoke is native code is not refused: {got:?}"
    );
}

extern "C" fn forward_target_imp(_: O, _: O, _: O) -> O {
    FORWARD_TARGET.load(Relaxed)
}

extern "C" fn chain_target_imp(_: O, _: O, _: O) -> O {
    nsstr("forwarded twice")
}

fn test_forwarding_target() {
    type Imp = extern "C" fn(O, O, O) -> O;
    let class = |name, imp: Imp| {
        new_class(
            name,
            "forwardingTargetForSelector:",
            imp as *const c_void,
            c"@24@0:8:16",
        )
    };
    let fwd = class("OcerzForwarder", forward_target_imp);
    let chain = class("OcerzForwarderChain", chain_target_imp);
    let obj = guest(send(fwd, "new"));
    FORWARD_TARGET.store(nsstr("five!"), Relaxed);
    let cpu = fresh_cpu();
    set_args(cpu, &[obj, gsel("length")]);
    check!(
        run(objc_msg_send, cpu) && get(cpu, RAX) == 5,
        "a forwarded send takes the target's signature: -length answers {}",
        get(cpu, RAX)
    );
    FORWARD_TARGET.store(send(chain, "new"), Relaxed);
    let cpu = fresh_cpu();
    set_args(cpu, &[obj, gsel("rangeOfString:"), gns("twice")]);
    run(objc_msg_send, cpu);
    check!(
        get(cpu, RAX) == 10 && get(cpu, RDX) == 5,
        "a target that forwards again is followed: {{{}, {}}}",
        get(cpu, RAX),
        get(cpu, RDX)
    );
}

extern "C" fn runtime_native_imp(_: O, _: O) -> i64 {
    42
}

fn test_runtime_classes() {
    let cpu = fresh_cpu();
    set_args(cpu, &[guest(cls("NSObject")), gstr("OcerzRuntimeUnit"), 0]);
    check!(
        run(objc_allocate_class_pair, cpu),
        "runtime class allocation returns through the call frame"
    );
    let created = get(cpu, RAX);
    check!(created != 0, "runtime class allocation creates a class");
    if created == 0 {
        return;
    }
    let imp = guest(runtime_native_imp as extern "C" fn(O, O) -> i64 as *const c_void);
    for i in 0..3 {
        let cpu = fresh_cpu();
        set_args(
            cpu,
            &[
                if i == 2 { 0 } else { created },
                gsel("runtimeUnitValue"),
                imp,
                if i == 1 { 0 } else { gstr("q@:") },
            ],
        );
        check!(
            run(objc_class_add_method, cpu) && get(cpu, RAX) == u64::from(i == 0),
            "class_addMethod succeeds once, refuses duplicates and accepts a null class ({i})"
        );
    }
    let c = g2h(created).cast::<c_void>();
    // SAFETY: the class allocated above, registered then disposed after its only object is released.
    unsafe {
        rt::objc_registerClassPair(c);
        let obj = send(c, "new");
        let v = msg::<extern "C" fn(O, O) -> i64>()(obj, sel("runtimeUnitValue"));
        check!(
            v == 42,
            "a native implementation passes through class_addMethod without a wrapper"
        );
        msg::<extern "C" fn(O, O)>()(obj, sel("release"));
        rt::objc_disposeClassPair(c);
    }
}

const SYN_SPAN: u64 = 0x10000;
const SYN_HEADER: u64 = 0x800;

struct Syn {
    base: u64,
    at: u64,
    sects: Vec<(String, u64, u64)>,
}

impl Syn {
    fn new() -> Self {
        let base = ocerz_map_anywhere(SYN_SPAN, RW);
        assert_ne!(base, 0, "synthetic image alloc failed");
        fill(base, 0, SYN_SPAN as usize);
        Syn {
            base,
            at: SYN_HEADER,
            sects: Vec::new(),
        }
    }

    fn alloc(&mut self, n: u64) -> u64 {
        let a = self.base + self.at;
        self.at = (self.at + n + 7) & !7;
        assert!(self.at <= SYN_SPAN, "synthetic image overflow");
        a
    }

    fn str(&mut self, s: &str) -> u64 {
        let a = self.alloc(s.len() as u64 + 1);
        common::put_guest(a, s.as_bytes());
        a
    }

    /// Fresh memory holding `words` eightbytes.
    fn words(&mut self, words: &[u64]) -> u64 {
        let a = self.alloc(8 * words.len() as u64);
        put_words(a, words);
        a
    }

    fn methods(&mut self, m: &[(&str, &str, u64)]) -> u64 {
        if m.is_empty() {
            return 0;
        }
        let list = self.alloc(8 + 24 * m.len() as u64);
        ocerz_st(list, 4, 24);
        ocerz_st(list + 4, 4, m.len() as u64);
        for (i, &(name, types, imp)) in m.iter().enumerate() {
            let w = [self.str(name), self.str(types), imp];
            put_words(list + 8 + 24 * i as u64, &w);
        }
        list
    }

    fn refs(&mut self, refs: &[u64]) -> u64 {
        let list = self.alloc(8 + 8 * refs.len() as u64);
        ocerz_st(list, 8, refs.len() as u64);
        put_words(list + 8, refs);
        list
    }

    fn props(&mut self, pairs: &[(&str, &str)]) -> u64 {
        let list = self.alloc(8 + 16 * pairs.len() as u64);
        ocerz_st(list, 4, 16);
        ocerz_st(list + 4, 4, pairs.len() as u64);
        for (i, &(name, attrs)) in pairs.iter().enumerate() {
            let w = [self.str(name), self.str(attrs)];
            put_words(list + 8 + 16 * i as u64, &w);
        }
        list
    }

    fn protocol(&mut self, name: &str, adopted: u64, required: u64, props: u64, size: u64) -> u64 {
        let p = self.alloc(96);
        let name = self.str(name);
        for (at, v) in [(8, name), (16, adopted), (24, required), (56, props)] {
            ocerz_st(p + at, 8, v);
        }
        ocerz_st(p + 64, 4, size);
        p
    }

    /// (class, metaclass)
    fn class(&mut self, c: &SynClass) -> (u64, u64) {
        let name = self.str(c.name);
        let (klass, meta) = (self.alloc(40), self.alloc(40));
        let (ro, mro) = (self.alloc(72), self.alloc(72));
        ocerz_st(ro, 4, c.flags.into());
        ocerz_st(ro + 4, 4, c.start.into());
        ocerz_st(ro + 8, 4, c.size.into());
        for (at, v) in [
            (24, name),
            (32, c.imethods),
            (40, c.protocols),
            (48, c.ivars),
            (64, c.props),
        ] {
            ocerz_st(ro + at, 8, v);
        }
        ocerz_st(mro, 4, (c.flags | 1).into());
        ocerz_st(mro + 4, 4, 40);
        ocerz_st(mro + 8, 4, 40);
        for (at, v) in [(24, name), (32, c.cmethods), (40, c.protocols)] {
            ocerz_st(mro + at, 8, v);
        }
        put_words(klass, &[meta, c.sup]);
        ocerz_st(klass + 24, 8, 0x1122_3344_5566_7788);
        ocerz_st(klass + 32, 8, ro);
        put_words(meta, &[guest(meta_of(cls("NSObject"))), c.supermeta]);
        ocerz_st(meta + 32, 8, mro);
        (klass, meta)
    }

    fn category(&mut self, name: &str, cls: u64, imethods: u64, cmethods: u64, protocols: u64, props: u64) -> u64 {
        let cat = self.alloc(56);
        let name = self.str(name);
        put_words(cat, &[name, cls, imethods, cmethods, protocols, props]);
        cat
    }

    fn section(&mut self, name: &str, words: &[u64]) -> u64 {
        let addr = self.words(words);
        self.sects.push((name.to_string(), addr, 8 * words.len() as u64));
        addr
    }

    fn header(&self, segname: &str) -> *const u8 {
        let sects: Vec<_> = self.sects.iter().map(|(n, a, l)| (n.as_str(), *a, *l)).collect();
        write_header(self.base, &[segment(segname, &sects)])
    }
}

fn put_words(at: u64, words: &[u64]) {
    for (i, &w) in words.iter().enumerate() {
        ocerz_st(at + 8 * i as u64, 8, w);
    }
}

#[derive(Default)]
struct SynClass {
    name: &'static str,
    sup: u64,
    supermeta: u64,
    flags: u32,
    start: u32,
    size: u32,
    imethods: u64,
    cmethods: u64,
    ivars: u64,
    protocols: u64,
    props: u64,
}

/// A class named `name`, instance start and size 8.
fn plain(name: &'static str, sup: u64, supermeta: u64) -> SynClass {
    SynClass {
        name,
        sup,
        supermeta,
        flags: 0x80,
        start: 8,
        size: 8,
        ..SynClass::default()
    }
}

fn under_nsobject(name: &'static str) -> SynClass {
    let ns = cls("NSObject");
    plain(name, guest(ns), guest(meta_of(ns)))
}

/// Reads a record through a `*mut T` out-parameter: (status, record).
fn read<T>(f: impl FnOnce(*mut T) -> i32) -> (u32, T) {
    // SAFETY: the records read here are integers, valid zeroed.
    let mut out: T = unsafe { zeroed() };
    let r = f(&mut out);
    (r as u32, out)
}

fn test_class_layouts() {
    let mut s = Syn::new();
    let ro = s.alloc(80);
    for i in 0..72 {
        ocerz_st(ro + i, 1, 0x10 + i);
    }
    // SAFETY (the readers below): guest addresses and writable records.
    // SAFETY: a guest address, and a record to fill.
    let read_ro = |a| read::<ObjcRo>(|o| unsafe { objc_read_ro(a, o) });
    let (rc, r) = read_ro(ro);
    check!(
        rc == OBJC_OK
            && r.flags == 0x1312_1110
            && r.instance_start == 0x1716_1514
            && r.instance_size == 0x1b1a_1918
            && r.reserved == 0x1f1e_1d1c
            && r.ivar_layout == 0x2726_2524_2322_2120
            && r.name == 0x2f2e_2d2c_2b2a_2928
            && r.base_methods == 0x3736_3534_3332_3130
            && r.base_protocols == 0x3f3e_3d3c_3b3a_3938
            && r.ivars == 0x4746_4544_4342_4140
            && r.weak_ivar_layout == 0x4f4e_4d4c_4b4a_4948
            && r.base_properties == 0x5756_5554_5352_5150,
        "class_ro_t is read field by field at its LP64 offsets"
    );
    ocerz_st(ro, 4, 0x40);
    ocerz_st(ro + 72, 8, 0x5f5e_5d5c_5b5a_5958);
    let (rc, r) = read_ro(ro);
    check!(
        rc == OBJC_OK && r.swift_initializer == 0x5f5e_5d5c_5b5a_5958,
        "the Swift initializer follows 72 bytes"
    );
    check!(read_ro(0).0 == OBJC_NULL, "a null class_ro_t");

    let cl = s.words(&[0x1111, 0x2222, 0x3333, 0x4444, ro]);
    let read_class = || {
        // SAFETY: as above.
        read::<ObjcClass>(|o| unsafe { objc_read_class(cl, o) })
    };
    let (rc, c) = read_class();
    check!(
        rc == OBJC_OK
            && c.isa == 0x1111
            && c.superclass == 0x2222
            && c.cache == 0x3333
            && c.vtable == 0x4444
            && c.ro == ro
            && c.swift == 0,
        "class_t is isa, superclass, cache, vtable and bits"
    );
    for (bit, what) in [(1, "the legacy Swift bit"), (2, "the stable Swift bit")] {
        ocerz_st(cl + 32, 8, ro | bit);
        let (rc, c) = read_class();
        check!(rc == OBJC_OK && c.ro == ro && c.swift as u64 == bit, "bits with {what}");
    }
    ocerz_st(cl + 32, 8, 0);
    check!(read_class().0 == OBJC_NULL, "a class with no class_ro_t");

    let (n0, n1) = (s.str("alpha"), s.str("beta:"));
    let (t0, t1) = (s.str("c24@0:8@16"), s.str("v16@0:8"));
    let abs = s.alloc(8 + 2 * 24);
    ocerz_st(abs, 4, 24 | 3);
    ocerz_st(abs + 4, 4, 2);
    put_words(abs + 8, &[n0, t0, 0xaaaa, n1, t1, 0xbbbb]);
    // SAFETY: as above.
    let method_list = |a| read::<ObjcList>(|o| unsafe { objc_method_list(a, o) });
    // SAFETY: as above, a list read by objc_method_list.
    let method_at = |l: &ObjcList, i| read::<ObjcMethod>(|o| unsafe { objc_method_at(l, i, o) });
    let (rc, l) = method_list(abs);
    check!(
        rc == OBJC_OK && l.count == 2 && l.entsize == 24 && l.flags == 3,
        "an absolute method list"
    );
    let (rc, m) = method_at(&l, 1);
    check!(
        rc == OBJC_OK && m.name == n1 && m.types == t1 && m.imp == 0xbbbb,
        "an entry is name, types, imp"
    );
    check!(method_at(&l, 2).0 == OBJC_BAD_LIST, "an index past the count");
    ocerz_st(abs, 4, 16);
    check!(
        method_list(abs).0 == OBJC_BAD_LIST,
        "an absolute list of 16-byte entries is refused"
    );
    let (rc, empty) = method_list(0);
    check!(rc == OBJC_OK && empty.count == 0, "no list is an empty list");

    let selref = s.words(&[n0]);
    let imp_target = s.base + 0x40;
    let rel = s.alloc(8 + 2 * 12);
    let off = |at: u64, to: u64| ocerz_st(rel + at, 4, u64::from(to.wrapping_sub(rel + at) as u32));
    ocerz_st(rel, 4, 0x8000_0000 | 12);
    ocerz_st(rel + 4, 4, 2);
    off(8, selref);
    off(12, t0);
    off(16, imp_target);
    off(20, selref);
    off(24, t1);
    ocerz_st(rel + 28, 4, 0);
    let (rc, l) = method_list(rel);
    check!(
        rc == OBJC_OK && l.entsize == 12 && l.count == 2,
        "a relative method list"
    );
    let (rc, m) = method_at(&l, 0);
    check!(
        rc == OBJC_OK && m.name == n0 && m.types == t0 && m.imp == imp_target,
        "a relative entry goes through its selector reference: name {:#x} types {:#x} imp {:#x}",
        m.name,
        m.types,
        m.imp
    );
    let (rc, m) = method_at(&l, 1);
    check!(rc == OBJC_OK && m.imp == 0, "a zero imp offset is no imp");
    ocerz_st(rel, 4, 0xc000_0000 | 12);
    off(8, n1);
    let (rc, l) = method_list(rel);
    check!(
        rc == OBJC_OK && method_at(&l, 0).1.name == n1,
        "direct selectors name their string itself"
    );
    ocerz_st(rel, 4, 0x8000_0000 | 24);
    check!(
        method_list(rel).0 == OBJC_BAD_LIST,
        "a relative list of 24-byte entries is refused"
    );

    let (ivoff, iname, itype) = (s.alloc(8), s.str("_count"), s.str("i"));
    let ivars = s.alloc(8 + 32);
    ocerz_st(ivars, 4, 32);
    ocerz_st(ivars + 4, 4, 1);
    put_words(ivars + 8, &[ivoff, iname, itype]);
    ocerz_st(ivars + 32, 4, 2);
    ocerz_st(ivars + 36, 4, 4);
    // SAFETY: as above.
    let ivar_list = || read::<ObjcList>(|o| unsafe { objc_ivar_list(ivars, o) });
    let (rc, l) = ivar_list();
    // SAFETY: as above.
    let (rc2, iv) = read::<ObjcIvar>(|o| unsafe { objc_ivar_at(&l, 0, o) });
    check!(
        rc == OBJC_OK
            && rc2 == OBJC_OK
            && iv.offset == ivoff
            && iv.name == iname
            && iv.type_ == itype
            && iv.alignment == 2
            && iv.size == 4,
        "an ivar entry is offset pointer, name, type, alignment and size"
    );
    ocerz_st(ivars, 4, 24);
    check!(
        ivar_list().0 == OBJC_BAD_LIST,
        "an ivar list of 24-byte entries is refused"
    );

    let attrs = "T@\"NSString\",C,N,V_name";
    let props = s.props(&[("name", attrs)]);
    // SAFETY: as above.
    let (rc, l) = read::<ObjcList>(|o| unsafe { objc_property_list(props, o) });
    // SAFETY: as above.
    let (rc2, pr) = read::<ObjcProperty>(|o| unsafe { objc_property_at(&l, 0, o) });
    check!(
        rc == OBJC_OK && rc2 == OBJC_OK && guest_text(pr.name) == "name" && guest_text(pr.attributes) == attrs,
        "a property entry is name and attributes"
    );

    let plist = s.refs(&[0x10, 0x20, 0x30]);
    check!(
        objc_protocol_count(plist) == 3 && objc_protocol_ref(plist, 2) == 0x30 && objc_protocol_count(0) == 0,
        "a protocol list is a 64-bit count and its references"
    );

    let cat = s.words(&core::array::from_fn::<u64, 7, _>(|i| 0x100 + i as u64));
    let category = |has| {
        // SAFETY: as above.
        read::<ObjcCategory>(|o| unsafe { objc_read_category(cat, has, o) })
    };
    let (rc, c) = category(1);
    check!(
        rc == OBJC_OK
            && c.name == 0x100
            && c.cls == 0x101
            && c.instance_methods == 0x102
            && c.class_methods == 0x103
            && c.protocols == 0x104
            && c.instance_properties == 0x105
            && c.class_properties == 0x106,
        "category_t with class properties"
    );
    let (rc, c) = category(0);
    check!(
        rc == OBJC_OK && c.class_properties == 0,
        "category_t of an image with no class properties"
    );

    let proto = s.words(&core::array::from_fn::<u64, 12, _>(|i| 0x200 + i as u64));
    ocerz_st(proto + 64, 4, 96);
    ocerz_st(proto + 68, 4, 5);
    let protocol = || {
        // SAFETY: as above.
        read::<ObjcProtocol>(|o| unsafe { objc_read_protocol(proto, o) })
    };
    let (rc, p) = protocol();
    check!(
        rc == OBJC_OK
            && p.name == 0x201
            && p.protocols == 0x202
            && p.instance_methods == 0x203
            && p.class_methods == 0x204
            && p.optional_instance_methods == 0x205
            && p.optional_class_methods == 0x206
            && p.instance_properties == 0x207
            && p.size == 96
            && p.flags == 5
            && p.extended_types == 0x209
            && p.demangled_name == 0x20a
            && p.class_properties == 0x20b,
        "protocol_t of 96 bytes"
    );
    ocerz_st(proto + 64, 4, 72);
    let (rc, p) = protocol();
    check!(
        rc == OBJC_OK && p.extended_types == 0 && p.class_properties == 0,
        "protocol_t of 72 bytes"
    );
}

fn test_guest_notation() {
    for (types, rc, want) in GUEST_NOTATIONS {
        let mut out = [0 as c_char; NOTATION_MAX];
        // SAFETY: a C string and a buffer of that length.
        let got = unsafe { objc_method_notation(types.as_ptr(), out.as_mut_ptr(), out.len()) };
        check!(
            got == rc as i32,
            "x86 types {types:?}: {}, want {}",
            refusal(got),
            refusal(rc as i32)
        );
        if got == OBJC_OK as i32
            && let Some(want) = want
        {
            let out = text_of(out.as_ptr());
            check!(out == want, "x86 types {types:?} give {out}, want {want}");
        }
    }
    for i in OBJC_NOT_METHOD..=OBJC_CYCLE {
        let words = refusal(i as i32);
        check!(
            !words.is_empty() && words != "(null)" && words != refusal(99),
            "class refusal {i} has words"
        );
    }

    let attributes = |attrs: *const c_char, max: i32, cap: usize| {
        let mut a = [ObjcAttribute {
            name: core::ptr::null(),
            value: core::ptr::null(),
        }; 8];
        let mut storage = Box::new([0 as c_char; 128]);
        // SAFETY: a C string or null, `max` records and `cap` bytes.
        let n = unsafe { objc_property_attributes(attrs, a.as_mut_ptr(), max, storage.as_mut_ptr(), cap) };
        let v: Vec<(String, String)> = (0..n.max(0) as usize)
            .map(|i| (text_of(a[i].name).to_string(), text_of(a[i].value).to_string()))
            .collect();
        (n, v)
    };
    let pair = |n: &str, v: &str| (n.to_string(), v.to_string());
    let (n, a) = attributes(c"T@\"NSString\",C,N,V_name".as_ptr(), 8, 128);
    check!(
        n == 4
            && a == [
                pair("T", "@\"NSString\""),
                pair("C", ""),
                pair("N", ""),
                pair("V", "_name")
            ],
        "property attributes split at commas, one letter of name each, got {a:?}"
    );
    let (n, a) = attributes(c"T{CGRect={CGPoint=dd}{CGSize=dd}},R".as_ptr(), 8, 128);
    check!(
        n == 2 && a[0].1 == "{CGRect={CGPoint=dd}{CGSize=dd}}" && a[1].0 == "R",
        "a structure type attribute"
    );
    check!(
        attributes(c"".as_ptr(), 8, 128).0 == 0 && attributes(core::ptr::null(), 8, 128).0 == 0,
        "no attributes"
    );
    check!(
        attributes(c"Ti,N,R,C,&,W,D,P,G_g,S_s:".as_ptr(), 4, 128).0 == -1,
        "more attributes than room"
    );
    let long = c"T@\"AVeryLongClassNameThatDoesNotFit\"";
    check!(
        attributes(long.as_ptr(), 8, 16).0 == -1,
        "attributes longer than the storage"
    );
}

fn class_order(classes: &[u64], supers: &[u64]) -> (u32, i32, Vec<i32>) {
    let mut order = vec![0; classes.len()];
    let mut culprit = -1;
    // SAFETY: `n` classes, superclasses and order slots.
    let r = unsafe {
        objc_class_order(
            classes.as_ptr(),
            supers.as_ptr(),
            classes.len() as i32,
            order.as_mut_ptr(),
            &mut culprit,
        )
    };
    (r as u32, culprit, order)
}

fn test_class_order() {
    let classes = [0x60, 0x50, 0x40, 0x30, 0x20, 0x10];
    let supers = [0x50, 0x40, 0x9000, 0x20, 0x10, 0x9000];
    let (rc, culprit, order) = class_order(&classes, &supers);
    check!(rc == OBJC_OK && culprit == -1, "two chains listed subclass first order");
    let pos = |i: usize| order.iter().position(|&o| o as usize == i);
    let mut ok = (0..6).all(|i| order.iter().filter(|&&o| o as usize == i).count() == 1);
    for i in 0..6 {
        for j in 0..6 {
            ok &= supers[i] != classes[j] || pos(j) < pos(i);
        }
    }
    check!(ok, "every class comes after its superclass and exactly once: {order:?}");
    check!(
        order[..3] == [2, 1, 0],
        "a chain whose root is native starts at the class nearest the root"
    );
    let (rc, culprit, _) = class_order(&[0x10, 0x20, 0x30], &[0x20, 0x30, 0x10]);
    check!(
        rc == OBJC_CYCLE && (0..3).contains(&culprit),
        "a chain that comes back to itself"
    );
    let (rc, culprit, _) = class_order(&[0x10, 0x20], &[0, 0x20]);
    check!(rc == OBJC_CYCLE && culprit == 1, "a class that is its own superclass");
    check!(class_order(&[], &[]).0 == OBJC_OK, "no classes");
}

/// A +load that counts, records its order in `slot` and its class in `who`.
fn load_stub(s: &mut Syn, counter: u64, slot: u64, who: u64) -> u64 {
    let mut stub: [u8; 32] = [
        0x48, 0x8b, 0x05, 0, 0, 0, 0, 0x48, 0xff, 0xc0, 0x48, 0x89, 0x05, 0, 0, 0, 0, 0x48, 0x89, 0x05, 0, 0, 0, 0,
        0x48, 0x89, 0x3d, 0, 0, 0, 0, 0xc3,
    ];
    let code = s.alloc(stub.len() as u64);
    for (at, target, next) in [(3, counter, 7), (13, counter, 17), (20, slot, 24), (27, who, 31)] {
        let d = target.wrapping_sub(code + next) as u32;
        stub[at..at + 4].copy_from_slice(&d.to_le_bytes());
    }
    common::put_guest(code, &stub);
    code
}

struct Defined {
    s: Syn,
    base: u64,
    base_meta: u64,
    sub: u64,
    sub_meta: u64,
    off_count: u64,
    off_obj: u64,
    protoref_proto: u64,
    protoref_copying: u64,
    imp_count: u64,
    imp_sub_count: u64,
    imp_cat_count: u64,
    imp_equal: u64,
    imp_make: u64,
    imp_reverse: u64,
    guest_proto: u64,
    slot: [u64; 3],
    who: [u64; 3],
}

fn build_defined_image() -> Defined {
    let mut s = Syn::new();
    let guest_at = s.base + 0x100;
    let [
        imp_count,
        imp_sub_count,
        imp_cat_count,
        imp_equal,
        imp_long_double,
        imp_make,
        imp_reverse,
    ] = core::array::from_fn(|i| guest_at + 0x10 * (i as u64 + 1));
    let counter = s.alloc(8);
    let mut slot = [0; 3];
    let mut who = [0; 3];
    for i in 0..3 {
        slot[i] = s.alloc(8);
        who[i] = s.alloc(8);
    }

    let guest_nsobject = s.protocol("NSObject", 0, 0, 0, 96);
    let adopted = s.refs(&[guest_nsobject]);
    let required = s.methods(&[("ocerzM11Count", "i16@0:8", 0)]);
    let proto_props = s.props(&[("ocerzM11Count", "Ti,R")]);
    let guest_proto = s.protocol("OcerzM11Proto", adopted, required, proto_props, 96);
    let types = s.str("i16@0:8");
    let extended = s.words(&[types]);
    ocerz_st(guest_proto + 72, 8, extended);
    let guest_copying = s.protocol("NSCopying", 0, 0, 0, 96);
    let protos = s.refs(&[guest_proto, guest_copying]);

    let off_count = s.words(&[4]);
    let off_obj = s.words(&[0xaaaa_aaaa_0000_0010]);
    let ivars = s.alloc(8 + 2 * 32);
    ocerz_st(ivars, 4, 32);
    ocerz_st(ivars + 4, 4, 2);
    for (i, (off, name, type_, align, size)) in [(off_count, "_count", "i", 2, 4), (off_obj, "_obj", "@", 3, 8)]
        .into_iter()
        .enumerate()
    {
        let at = ivars + 8 + 32 * i as u64;
        let w = [off, s.str(name), s.str(type_)];
        put_words(at, &w);
        ocerz_st(at + 24, 4, align);
        ocerz_st(at + 28, 4, size);
    }

    let load0 = load_stub(&mut s, counter, slot[0], who[0]);
    let base_i = s.methods(&[
        ("ocerzM11Count", "i16@0:8", imp_count),
        ("isEqual:", "c24@0:8@16", imp_equal),
        ("ocerzM11LongDouble", "D16@0:8", imp_long_double),
        ("ocerzM11Replaced", "i16@0:8", guest_at + 0x80),
    ]);
    let base_c = s.methods(&[("load", "v16@0:8", load0), ("ocerzM11Make", "@16@0:8", imp_make)]);
    let base_props = s.props(&[("ocerzM11Count", "Ti,R,V_count")]);
    let (base, base_meta) = s.class(&SynClass {
        start: 4,
        size: 24,
        imethods: base_i,
        cmethods: base_c,
        ivars,
        protocols: protos,
        props: base_props,
        ..under_nsobject("OcerzM11Base")
    });
    let sub_i = s.methods(&[("ocerzM11Count", "i16@0:8", imp_sub_count)]);
    let load1 = load_stub(&mut s, counter, slot[1], who[1]);
    let sub_c = s.methods(&[("load", "v16@0:8", load1)]);
    let (sub, sub_meta) = s.class(&SynClass {
        start: 24,
        size: 24,
        imethods: sub_i,
        cmethods: sub_c,
        ..plain("OcerzM11Sub", base, base_meta)
    });

    let str_i = s.methods(&[("ocerzM11Reverse", "@16@0:8", imp_reverse)]);
    let load2 = load_stub(&mut s, counter, slot[2], who[2]);
    let str_c = s.methods(&[
        ("ocerzM11StringCount", "Q16@0:8", guest_at + 0x90),
        ("load", "v16@0:8", load2),
    ]);
    let cat_protos = s.refs(&[guest_proto]);
    let str_props = s.props(&[("ocerzM11Reversed", "T@\"NSString\",R")]);
    let strcat = s.category("OcerzM11", guest(cls("NSString")), str_i, str_c, cat_protos, str_props);
    let basecat_i = s.methods(&[("ocerzM11Replaced", "i16@0:8", imp_cat_count)]);
    let basecat = s.category("OcerzM11Own", base, basecat_i, 0, 0, 0);

    s.section("__objc_classlist", &[sub, base]);
    s.section("__objc_nlclslist", &[sub]);
    s.section("__objc_catlist", &[strcat, basecat]);
    s.section("__objc_nlcatlist", &[strcat]);
    s.section("__objc_protolist", &[guest_proto, guest_nsobject, guest_copying]);
    let protorefs = s.section("__objc_protorefs", &[guest_proto, guest_copying]);
    s.section("__objc_imageinfo", &[0x40 << 32]);
    Defined {
        s,
        base,
        base_meta,
        sub,
        sub_meta,
        off_count,
        off_obj,
        protoref_proto: protorefs,
        protoref_copying: protorefs + 8,
        imp_count,
        imp_sub_count,
        imp_cat_count,
        imp_equal,
        imp_make,
        imp_reverse,
        guest_proto,
        slot,
        who,
    }
}

fn imp_of(k: O, selector: &str) -> *mut c_void {
    // SAFETY: a class and a selector.
    unsafe {
        let m = rt::class_getInstanceMethod(k, sel(selector));
        if m.is_null() {
            m
        } else {
            rt::method_getImplementation(m)
        }
    }
}

fn callback_sig(imp: *mut c_void) -> (*const AbiSig, u64) {
    let mut f = 0;
    // SAFETY: any address and a writable word.
    let sig = unsafe { abi_callback_sig(imp, &mut f) };
    (sig, f)
}

/// Whether `imp` is a slot bound to `want_fn` under the result and argument classes `want`.
fn slot_notation(imp: *mut c_void, want: &str, want_fn: u64) -> bool {
    let (sig, f) = callback_sig(imp);
    // SAFETY: a parsed signature that lives as long as its slot.
    let Some(sig) = (unsafe { sig.as_ref() }) else {
        return false;
    };
    let got: String = core::iter::once(sig.ret)
        .chain(sig.arg[..sig.nargs as usize].iter().copied())
        .map(|c| c as u8 as char)
        .collect();
    f == want_fn && got == want
}

fn define_image(img: *const u8) -> i32 {
    // SAFETY: a mapped image, slid by nothing.
    unsafe { objcbridge_define_image(img, 0) }
}

fn test_define_image() {
    let d = build_defined_image();
    let img = d.s.header("__DATA_CONST");
    let n = define_image(img);
    check!(n == 4, "two classes and two categories defined, got {n}");
    let (base, sub) = (g2h(d.base).cast::<c_void>(), g2h(d.sub).cast::<c_void>());
    // SAFETY (the runtime calls below): the classes and protocols just defined, or the runtime's.
    // SAFETY: a class, method, property or protocol the runtime has.
    let superclass = |c| unsafe { rt::class_getSuperclass(c) };
    // SAFETY: a class, method, property or protocol the runtime has.
    let conforms = |c, p| unsafe { rt::class_conformsToProtocol(c, p) };
    // SAFETY: a class, method, property or protocol the runtime has.
    let get_protocol = |n: &CStr| unsafe { rt::objc_getProtocol(n.as_ptr()) };
    let property_attrs = |c, n: &CStr| {
        // SAFETY: as above.
        let p = unsafe { rt::class_getProperty(c, n.as_ptr()) };
        if p.is_null() {
            String::new()
        } else {
            // SAFETY: a class, method, property or protocol the runtime has.
            text_of(unsafe { rt::property_getAttributes(p) }).to_string()
        }
    };

    check!(
        cls("OcerzM11Base") == base && cls("OcerzM11Sub") == sub,
        "the native runtime finds both classes by name at the guest's own addresses"
    );
    check!(
        superclass(sub) == base && superclass(base) == cls("NSObject"),
        "the subclass was defined after its super"
    );
    check!(
        meta_of(base) == g2h(d.base_meta).cast() && meta_of(sub) == g2h(d.sub_meta).cast(),
        "each class's metaclass is the guest's own"
    );
    let defined = |a| objcbridge_is_defined(a) != 0;
    check!(
        defined(d.base) && defined(d.sub) && !defined(guest(cls("NSObject"))),
        "ocerz records the two guest classes and not the native one"
    );
    check!(
        ld(d.base + 16, 8) == guest(symbol(None, c"_objc_empty_cache")),
        "the cache word is the empty cache"
    );
    check!(
        ld(d.off_count, 8) == 12 && ld(d.off_obj, 8) == 0xaaaa_aaaa_0000_0018,
        "the runtime slid the ivars past NSObject's 8 bytes: {:#x} {:#x}",
        ld(d.off_count, 8),
        ld(d.off_obj, 8)
    );
    // SAFETY: as above.
    let size = |c| unsafe { rt::class_getInstanceSize(c) };
    check!(
        size(base) == 32 && size(sub) == 32,
        "instance sizes after the slide: {} {}",
        size(base),
        size(sub)
    );

    let (count_imp, sub_imp) = (imp_of(base, "ocerzM11Count"), imp_of(sub, "ocerzM11Count"));
    check!(
        slot_notation(count_imp, "ipp", d.imp_count),
        "-[OcerzM11Base ocerzM11Count] is a slot under i(pp)"
    );
    check!(
        slot_notation(sub_imp, "ipp", d.imp_sub_count) && sub_imp != count_imp,
        "the override in the subclass is a slot of its own"
    );
    check!(
        callback_sig(count_imp).0 == callback_sig(sub_imp).0,
        "one notation shares one parsed signature"
    );
    check!(
        slot_notation(imp_of(base, "isEqual:"), "bppp", d.imp_equal),
        "an x86 BOOL result is b"
    );
    // SAFETY: no precondition.
    let dead = unsafe { objcbridge_dead_imp() };
    check!(
        imp_of(base, "ocerzM11LongDouble") == dead,
        "a long double method is bound to the named refusal"
    );
    check!(
        slot_notation(imp_of(meta_of(base), "ocerzM11Make"), "ppp", d.imp_make),
        "a class method is on the meta"
    );
    check!(
        slot_notation(imp_of(base, "ocerzM11Replaced"), "ipp", d.imp_cat_count),
        "a category replaces a method"
    );

    let proto = get_protocol(c"OcerzM11Proto");
    let copying = get_protocol(c"NSCopying");
    check!(
        !proto.is_null() && proto as u64 != d.guest_proto,
        "the guest-only protocol is registered natively"
    );
    // SAFETY: -conformsToProtocol: on a class.
    let through = unsafe { msg::<extern "C" fn(O, O, O) -> bool>()(sub, sel("conformsToProtocol:"), proto) };
    check!(
        conforms(base, proto) && conforms(base, copying) && !conforms(sub, proto) && through,
        "the class conforms to the native protocols itself, and its subclass through it"
    );
    check!(
        ld(d.protoref_proto, 8) == guest(proto) && ld(d.protoref_copying, 8) == guest(copying),
        "protocol references hold the native protocols"
    );
    // SAFETY: as above.
    let adopts = unsafe { rt::protocol_conformsToProtocol(proto, get_protocol(c"NSObject")) };
    check!(adopts, "the registered protocol adopts the native NSObject");
    // SAFETY: as above.
    let described = unsafe { rt::protocol_getMethodDescription(proto, sel("ocerzM11Count"), true, true) }.types;
    check!(
        !described.is_null() && text_of(described) == "i16@0:8",
        "the registered protocol has its method"
    );
    type Extended = extern "C" fn(O, O, bool, bool) -> *const c_char;
    let f = symbol(None, c"_protocol_getMethodTypeEncoding");
    // SAFETY: that function's signature.
    let ext = unsafe { core::mem::transmute::<*mut c_void, Extended>(f)(proto, sel("ocerzM11Count"), true, true) };
    check!(
        !ext.is_null() && text_of(ext) == "i16@0:8" && ext != described,
        "the registered protocol's extended method types are the guest's own: {}",
        text_of(ext)
    );
    // SAFETY: as above.
    let prop = unsafe { rt::protocol_getProperty(proto, c"ocerzM11Count".as_ptr(), true, true) };
    check!(!prop.is_null(), "and its property");
    check!(
        property_attrs(base, c"ocerzM11Count") == "Ti,R,V_count",
        "the class property list is the guest's own"
    );

    let nsstring = cls("NSString");
    // SAFETY: as above.
    let responds = unsafe { rt::class_respondsToSelector(nsstring, sel("ocerzM11Reverse")) };
    check!(
        responds && slot_notation(imp_of(nsstring, "ocerzM11Reverse"), "ppp", d.imp_reverse),
        "a category on a native class adds its instance method as a slot"
    );
    check!(
        slot_notation(
            imp_of(meta_of(nsstring), "ocerzM11StringCount"),
            "Lpp",
            d.s.base + 0x190
        ),
        "and its class method"
    );
    check!(
        property_attrs(nsstring, c"ocerzM11Reversed") == "T@\"NSString\",R",
        "and its property"
    );
    check!(conforms(nsstring, proto), "and its protocol");
    check!(
        define_image(img) == 0 && cls("OcerzM11Base") == base,
        "defining the same image again defines nothing"
    );

    // SAFETY: the harness VM and a guest stack.
    let run_loads = || unsafe { objcbridge_run_loads(vm(), stack_top()) };
    // SAFETY: the harness VM.
    let jit = unsafe { &mut (*vm()).jit_enabled };
    let saved = *jit;
    *jit = 0;
    let ran = run_loads();
    *jit = saved;
    check!(ran == 3, "three +load methods ran, got {ran}");
    let order: Vec<u64> = d.slot.iter().map(|&a| ld(a, 8)).collect();
    check!(
        order == [1, 2, 3],
        "+load order is superclass, non-lazy class, category: {order:?}"
    );
    check!(
        ld(d.who[0], 8) == d.base && ld(d.who[1], 8) == d.sub && ld(d.who[2], 8) == guest(nsstring),
        "each +load receives its class in rdi"
    );
    check!(run_loads() == 0, "the queue is empty afterwards");
}

fn classlist(s: &mut Syn, c: &SynClass) {
    let k = s.class(c).0;
    s.section("__objc_classlist", &[k]);
}

fn cr_root(s: &mut Syn) {
    classlist(
        s,
        &SynClass {
            flags: 0x82,
            ..plain("OcerzM11Root", 0, 0)
        },
    );
}

fn cr_unknown_super(s: &mut Syn) {
    let (parent, meta) = s.class(&under_nsobject("OcerzM11NotListed"));
    classlist(s, &plain("OcerzM11Orphan", parent, meta));
}

fn cr_null_super(s: &mut Syn) {
    classlist(s, &plain("OcerzM11WeakSuper", 0, 0));
}

fn cr_cycle(s: &mut Syn) {
    let (a, _) = s.class(&plain("OcerzM11CycleA", 0, 0));
    let (b, _) = s.class(&plain("OcerzM11CycleB", 0, 0));
    ocerz_st(a + 8, 8, b);
    ocerz_st(b + 8, 8, a);
    s.section("__objc_classlist", &[a, b]);
}

fn cr_category(s: &mut Syn) {
    let k = s.class(&under_nsobject("OcerzM11NotDefined")).0;
    let cat = s.category("Stray", k, 0, 0, 0, 0);
    s.section("__objc_catlist", &[cat]);
}

fn dead_class(s: &mut Syn, types: &str) {
    let m = s.methods(&[("ocerzM11Wide", types, s.base + 0x100)]);
    classlist(
        s,
        &SynClass {
            imethods: m,
            ..under_nsobject("OcerzM11Dead")
        },
    );
}

fn cr_call_dead(s: &mut Syn) {
    dead_class(s, "D16@0:8");
}

fn cr_full_bank(s: &mut Syn) {
    for k in 0..ABI_CALLBACK_SLOTS {
        // SAFETY: a C string.
        if unsafe { abi_callback_intern(s.base + 0x1000 + k, c"v(pp)".as_ptr()) }.is_null() {
            break;
        }
    }
    dead_class(s, "v16@0:8");
}

fn test_class_refusals() {
    type Build = fn(&mut Syn);
    let refusals: [(&str, Build, &str); 5] = [
        (
            "a superclass ocerz never defined",
            cr_unknown_super,
            "guest class OcerzM11Orphan has the superclass OcerzM11NotListed at",
        ),
        (
            "a superclass cycle",
            cr_cycle,
            "is its own superclass, through a chain of superclasses",
        ),
        (
            "a category on an undefined guest class",
            cr_category,
            "guest category Stray is on the class OcerzM11NotDefined at",
        ),
        (
            "calling a method whose types do not cross",
            cr_call_dead,
            "-[OcerzM11Dead ocerzM11Wide] is guest code native code cannot call: its type encoding D16@0:8 has a long \
          double",
        ),
        (
            "calling a method the full bank had no slot for",
            cr_full_bank,
            "-[OcerzM11Dead ocerzM11Wide] is guest code native code cannot call: its type encoding v16@0:8 has no slot \
          left in the callback bank",
        ),
    ];
    for (what, build, message) in refusals {
        let got = child(|| {
            let mut s = Syn::new();
            build(&mut s);
            define_image(s.header("__DATA"));
            let k = cls("OcerzM11Dead");
            if !k.is_null() {
                send(send(k, "new"), "ocerzM11Wide");
            }
        });
        check_refused(what, got, message);
    }
}

fn test_class_fates() {
    type Build = fn(&mut Syn);
    let fates: [(&str, Build, &str, bool); 2] = [
        ("a guest root class", cr_root, "OcerzM11Root", true),
        ("a null superclass", cr_null_super, "OcerzM11WeakSuper", false),
    ];
    for (what, build, name, defined) in fates {
        let got = child(|| {
            let mut s = Syn::new();
            build(&mut s);
            define_image(s.header("__DATA"));
            // SAFETY: the child leaves with its verdict.
            unsafe { libc::_exit(i32::from(cls(name).is_null() == defined)) };
        });
        check!(got.is_some(), "{what}: child ran");
        if let Some((err, status)) = got {
            check!(exited(status, 0), "{what}: exits 0, status {status:#x}: {err}");
        }
    }
}

const DB_FILES: [(&str, &CStr); 4] = [
    ("libobjc.A.dylib.api", OBJC_LIBOBJC),
    ("Foundation.api", OBJC_FOUNDATION),
    ("CoreFoundation.api", BRIDGE_COREFOUNDATION),
    ("libSystem.B.dylib.api", BRIDGE_LIBSYSTEM),
];

fn write_db() -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("ocerz-objcbridge-{}", std::process::id()));
    let dir = root.join("macos/27.0");
    std::fs::create_dir_all(&dir).unwrap();
    for (file, lib) in DB_FILES {
        let t = format!("ocerz-apidb 1\nlibrary {}\nsdk macos 27.0\n", lib.to_str().unwrap());
        std::fs::write(dir.join(file), t).unwrap();
    }
    // SAFETY: before any thread.
    unsafe { std::env::set_var("OCERZ_APIDB", &root) };
    root
}

fn main() {
    common::require_no_arm_exec();
    let db = write_db();
    assert_eq!(ocerz::mem::mem_init_identity(ARENA), OK, "identity mem init");
    VM.store(Box::into_raw(common::new_vm()), Relaxed);
    let at = ocerz_map_anywhere(SCRATCH_LEN, RW);
    assert_ne!(at, 0, "scratch alloc failed");
    SCRATCH.store(at, Relaxed);
    for image in [OBJC_LIBOBJC, OBJC_FOUNDATION, BRIDGE_COREFOUNDATION] {
        // SAFETY: a C string; the handle is kept.
        assert!(
            // SAFETY: a loaded image's path or address, and a live structure.
            !unsafe { libc::dlopen(image.as_ptr(), libc::RTLD_LAZY) }.is_null(),
            "cannot open {image:?}"
        );
    }
    // SAFETY: popped before exit.
    let pool = unsafe { rt::objc_autoreleasePoolPush() };

    test_encoding_table();
    test_formats();
    test_variadic_table();
    test_va_cursor();
    test_selrefs();
    test_nil();
    test_sends();
    test_refusals();
    test_callables_allowed();
    test_forwarding_target();
    test_runtime_classes();
    test_class_layouts();
    test_guest_notation();
    test_class_order();
    test_define_image();
    test_class_refusals();
    test_class_fates();
    test_encoding_sweep();

    // SAFETY: the pool pushed above.
    unsafe { rt::objc_autoreleasePoolPop(pool) };
    let _ = std::fs::remove_dir_all(db);
    common::report("objcbridge");
}
