//! The call engine, abi.rs, checked against what the host compiler does with the same signatures.
//!
//! Every case names a signature and a host function compiled with the matching C ABI prototype.  The test builds a guest
//! CPU with the arguments where System V puts them, garbage everywhere else (including above narrow values), performs the
//! crossing, and compares what the host function read with what the guest passed, and what the guest sees with what the
//! function returned: the floating-point rounding mode, the return address popped, the guest stack untouched.  The host
//! side of a call is checked register by register and byte by byte on the stack, since Apple's arm64 packs stacked
//! arguments at their own size.  Structures are real `repr(C)` types, so their layout is the compiler's.  The bad
//! notations and hand-built bad signatures must be refused without running anything.
//!
//! `harness = false`: the rounding mode is per thread and checked across the crossing.

#![allow(non_snake_case)]

mod common;

use core::ffi::{CStr, c_char, c_void};
use core::mem::{align_of, offset_of, size_of, zeroed};
use ocerz::abi::*;
use ocerz::cpu::{Cpu, R8, R9, RAX, RCX, RDI, RDX, RSI, RSP, apply_mxcsr_round};
use ocerz::mem::{g2h, ld, ocerz_map_anywhere, ocerz_st};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const ARENA: u64 = 4 << 30;
const SCRATCH_LEN: u64 = 0x10000;
const TRAP_RIP: u64 = 0xaabb_cc00;
const RET_ADDR: u64 = 0x4433_2200;
const RAX_POISON: u64 = 0xfeed_face_cafe_beef;
const XMM_LO_POISON: u64 = 0xdead_beef_0bad_f00d;
const XMM_HI_POISON: u64 = 0x0f0f_0f0f_a5a5_a5a5;
const MXCSR_DEFAULT: u32 = 0x1f80;
const RES_I: i32 = 0xc0ff_ee11u32 as i32;
const RES_U: u32 = 0xdec0_de22;
const RES_L: i64 = 0x51de_0033_f00d_ba11;
const RES_LU: u64 = 0xa11c_e044_badf_00d5;
const RES_I8: i8 = -128;
const RES_U8: u8 = 0x80;
const RES_I16: i16 = -32768;
const RES_U16: u16 = 0x8000;
const RES_FBITS: u32 = 0x4caf_fee1;
const RES_DBITS: u64 = 0x41de_face_0bad_f00d;
const REC_MAX: usize = 96;
const ST_STACK_OFF: u64 = 0x8000;
const ST_RET_OFF: u64 = 0xa000;
const ST_RET_SPAN: usize = 0x200;
const OK: i32 = ocerz::types::OK;
const MAX_ARGS: usize = ABI_MAX_ARGS as usize;
const STRUCT_BYTES: usize = ABI_STRUCT_BYTES as usize;
const INT_REG: [u32; 6] = [RDI, RSI, RDX, RCX, R8, R9];
const EDGE_F: [u32; 8] = [
    0x7fc0_dead,
    0x7f80_0001,
    0xff80_0000,
    0x8000_0000,
    0x0000_0001,
    0x7f7f_ffff,
    0x7f80_0000,
    0xc2f6_e979,
];
const EDGE_D: [u64; 8] = [
    0x7ff8_0000_1234_5678,
    0x7ff0_0000_0000_0001,
    0xfff0_0000_0000_0000,
    0x8000_0000_0000_0000,
    0x0000_0000_0000_0001,
    0x7fef_ffff_ffff_ffff,
    0x7ff0_0000_0000_0000,
    0xc0f8_6a32_10fe_dcba,
];
const EDGE_8: [u8; 8] = [0x80, 0xff, 0x7f, 0x00, 0x01, 0xfe, 0x81, 0x40];
const EDGE_16: [u16; 8] = [0x8000, 0xffff, 0x7fff, 0x0000, 0x00ff, 0xff80, 0x8001, 0x0080];

/// What the last host function saw.
struct Record {
    words: [u64; REC_MAX],
    n: i64,
    entered: u32,
    fpcr_in: u64,
}

static REC: Mutex<Record> = Mutex::new(Record {
    words: [0; REC_MAX],
    n: 0,
    entered: 0,
    fpcr_in: 0,
});
static DEREF: AtomicU64 = AtomicU64::new(0);
static DTIME_SEEN: AtomicU64 = AtomicU64::new(0);
static SCRATCH: AtomicU64 = AtomicU64::new(0);

struct StType {
    notation: &'static str,
    size: usize,
    align: usize,
    cls: &'static [u8],
    off: &'static [usize],
}

struct StCase {
    sig: &'static str,
    f: *const (),
    ret: u8,
    ret_type: i32,
    args: &'static [u8],
    types: &'static [i32],
}

fn st(sig: &'static str, f: *const (), ret: u8, ret_type: i32, args: &'static [u8], types: &'static [i32]) -> StCase {
    StCase {
        sig,
        f,
        ret,
        ret_type,
        args,
        types,
    }
}

struct Case {
    sig: &'static str,
    f: *const (),
    edge: bool,
    nullret: bool,
}

fn case(sig: &'static str, f: *const (), edge: bool, nullret: bool) -> Case {
    Case { sig, f, edge, nullret }
}

fn scratch() -> u64 {
    SCRATCH.load(Relaxed)
}

fn ptr_base() -> u64 {
    scratch() + 0x100
}

fn stack_base() -> u64 {
    (scratch() + SCRATCH_LEN - 0x200) & !0xf
}

fn res_ptr() -> *mut c_void {
    g2h(scratch() + 0x80).cast()
}

fn rd_fpcr() -> u64 {
    let v: u64;
    // SAFETY: reads the floating-point control register.
    unsafe { core::arch::asm!("mrs {v}, fpcr", v = out(reg) v) };
    v
}

fn record() -> std::sync::MutexGuard<'static, Record> {
    REC.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn enter() {
    let fpcr = rd_fpcr();
    let mut r = record();
    r.entered += 1;
    r.fpcr_in = fpcr;
    r.n = 0;
}

/// C's implicit conversion to uint64_t: signed values sign-extend.
trait Word {
    fn word(self) -> u64;
}

macro_rules! words {
    ($($t:ty),+) => {$(
        impl Word for $t {
            fn word(self) -> u64 {
                self as u64
            }
        }
    )+};
}

words!(u64, i64, u32, i32, u16, i16, u8, i8, *mut c_void, *const c_void);

fn rec(v: impl Word) {
    let v = v.word();
    let mut r = record();
    if let Some(slot) = usize::try_from(r.n).ok().and_then(|n| r.words.get_mut(n)) {
        *slot = v;
    }
    r.n += 1;
}

fn rec_f(f: f32) {
    rec(f.to_bits());
}

fn rec_d(d: f64) {
    rec(d.to_bits());
}

fn rec_s8(v: i8) {
    rec(i64::from(v) as u64);
}

fn rec_u8(v: u8) {
    rec(v);
}

fn rec_s16(v: i16) {
    rec(i64::from(v) as u64);
}

fn rec_u16(v: u16) {
    rec(v);
}

fn res_f() -> f32 {
    f32::from_bits(RES_FBITS)
}

fn res_d() -> f64 {
    f64::from_bits(RES_DBITS)
}

fn zeroed_st<T: Copy>() -> T {
    // SAFETY: the structures here are integers, floats and pointers.
    unsafe { zeroed() }
}

extern "C" fn fn_DEREF(a0: *const c_void) -> u64 {
    enter();
    rec(a0 as u64);
    // SAFETY: the crossing's pointer, eight readable bytes.
    DEREF.store(unsafe { a0.cast::<u64>().read_unaligned() }, Relaxed);
    RES_LU
}

extern "C" fn fn_dtime(t: u64) -> u64 {
    enter();
    DTIME_SEEN.store(t, Relaxed);
    t.wrapping_add(1000)
}

extern "C" fn fn_dtime8(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, t: u64) -> u64 {
    enter();
    DTIME_SEEN.store(t, Relaxed);
    [a0, a1, a2, a3, a4, a5, a6].iter().fold(t, |s, &a| s.wrapping_add(a))
}

unsafe extern "C" {
    fn fesetround(mode: i32) -> i32;
}

extern "C" fn fn_ROUNDZ() {
    enter();
    // SAFETY: FE_TOWARDZERO; the crossing restores the guest's mode.
    unsafe { fesetround(0x00c0_0000) };
}

extern "C" fn echo_b(a: i8) -> i8 {
    enter();
    a
}

extern "C" fn echo_B(a: u8) -> u8 {
    enter();
    a
}

extern "C" fn echo_h(a: i16) -> i16 {
    enter();
    a
}

extern "C" fn echo_H(a: u16) -> u16 {
    enter();
    a
}

extern "C" fn sum_bhBH(b: i8, h: i16, ub: u8, uh: u16) -> i64 {
    enter();
    i64::from(b) + 3 * i64::from(h) + 5 * i64::from(ub) + 7 * i64::from(uh)
}

#[allow(clippy::too_many_arguments)]
extern "C" fn sum_spill(
    a0: i32,
    a1: i32,
    a2: i32,
    a3: i32,
    a4: i32,
    a5: i32,
    a6: i32,
    a7: i32,
    b: i8,
    h: i16,
    ub: u8,
    uh: u16,
    i: i32,
) -> i64 {
    enter();
    let ints = [a0, a1, a2, a3, a4, a5, a6, a7];
    let head: i64 = ints.iter().zip(1i64..).map(|(&a, k)| k * i64::from(a)).sum();
    head + 11 * i64::from(b) + 13 * i64::from(h) + 17 * i64::from(ub) + 19 * i64::from(uh) + 23 * i64::from(i)
}

extern "C" fn garbage_result() -> u64 {
    enter();
    0xdead_beef_cafe_8080
}

const ST_OBC: i32 = 0;
const ST_OHC: i32 = 1;
const ST_OIC: i32 = 2;
const ST_OLC: i32 = 3;
const ST_OPC: i32 = 4;
const ST_OLLC: i32 = 5;
const ST_OILC: i32 = 6;
const ST_OLIC: i32 = 7;
const ST_OFC: i32 = 8;
const ST_OFFC: i32 = 9;
const ST_OFFFC: i32 = 10;
const ST_OFFFFC: i32 = 11;
const ST_OFFFFFC: i32 = 12;
const ST_ODC: i32 = 13;
const ST_ODDC: i32 = 14;
const ST_ODDDC: i32 = 15;
const ST_ODDDDC: i32 = 16;
const ST_ODDDDDC: i32 = 17;
const ST_ODFC: i32 = 18;
const ST_ODLC: i32 = 19;
const ST_OLDC: i32 = 20;
const ST_OODDCODDCC: i32 = 21;
const ST_OLLLC: i32 = 22;
const ST_OBBHHIUC: i32 = 23;
const ST_OPDIC: i32 = 24;
const ST_OBDC: i32 = 25;
const ST_OBHBC: i32 = 26;
const ST_OLBC: i32 = 27;
const ST_OFDC: i32 = 28;
const ST_OBFC: i32 = 29;
const ST_OFIC: i32 = 30;
const ST_OODBCBC: i32 = 31;
const ST_OOBHCIC: i32 = 32;
const ST_OBBBC: i32 = 33;
const ST_OOFFCODDCC: i32 = 34;
const ST_ODDDDDDC: i32 = 35;
const ST_ODDDDDDDDDDDDDDDDC: i32 = 36;
const ST_OOFCOFCC: i32 = 37;
const ST_OOODCCC: i32 = 38;
const ST_OHUC: i32 = 39;
const ST_OLHC: i32 = 40;
const ST_OOFFCFC: i32 = 41;
const ST_OHBC: i32 = 42;
const ST_OUBC: i32 = 43;
const ST_OBODCBODCBODCBODCBODCBODCBODCBODCC: i32 = 44;
const ST_OOOOOOOODCCCCCCCC: i32 = 45;
const ST_OODBCODBCBC: i32 = 46;
const ST_OOBHBCOLBCC: i32 = 47;
const ST_OULBC: i32 = 48;
#[repr(C)]
#[derive(Clone, Copy)]
struct StB {
    m0: u8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Sth {
    m0: i16,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Sti {
    m0: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StL {
    m0: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stp {
    m0: *mut c_void,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StLL {
    m0: u64,
    m1: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StiL {
    m0: i32,
    m1: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StLi {
    m0: u64,
    m1: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stf {
    m0: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stff {
    m0: f32,
    m1: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stfff {
    m0: f32,
    m1: f32,
    m2: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stffff {
    m0: f32,
    m1: f32,
    m2: f32,
    m3: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stfffff {
    m0: f32,
    m1: f32,
    m2: f32,
    m3: f32,
    m4: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Std {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stdd {
    m0: f64,
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stddd {
    m0: f64,
    m1: f64,
    m2: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stdddd {
    m0: f64,
    m1: f64,
    m2: f64,
    m3: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stddddd {
    m0: f64,
    m1: f64,
    m2: f64,
    m3: f64,
    m4: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stdf {
    m0: f64,
    m1: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StdL {
    m0: f64,
    m1: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StLd {
    m0: u64,
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StoddcoddcM0 {
    m0: f64,
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StoddcoddcM1 {
    m0: f64,
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stoddcoddc {
    m0: StoddcoddcM0,
    m1: StoddcoddcM1,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StLLL {
    m0: u64,
    m1: u64,
    m2: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbBhHiu {
    m0: i8,
    m1: u8,
    m2: i16,
    m3: u16,
    m4: i32,
    m5: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stpdi {
    m0: *mut c_void,
    m1: f64,
    m2: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stbd {
    m0: i8,
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stbhb {
    m0: i8,
    m1: i16,
    m2: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StLb {
    m0: u64,
    m1: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stfd {
    m0: f32,
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stbf {
    m0: i8,
    m1: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stfi {
    m0: f32,
    m1: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StodbcbM0 {
    m0: f64,
    m1: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stodbcb {
    m0: StodbcbM0,
    m1: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StobhciM0 {
    m0: i8,
    m1: i16,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stobhci {
    m0: StobhciM0,
    m1: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StBBB {
    m0: u8,
    m1: u8,
    m2: u8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StoffcoddcM0 {
    m0: f32,
    m1: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StoffcoddcM1 {
    m0: f64,
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stoffcoddc {
    m0: StoffcoddcM0,
    m1: StoffcoddcM1,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stdddddd {
    m0: f64,
    m1: f64,
    m2: f64,
    m3: f64,
    m4: f64,
    m5: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stdddddddddddddddd {
    m0: f64,
    m1: f64,
    m2: f64,
    m3: f64,
    m4: f64,
    m5: f64,
    m6: f64,
    m7: f64,
    m8: f64,
    m9: f64,
    m10: f64,
    m11: f64,
    m12: f64,
    m13: f64,
    m14: f64,
    m15: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StofcofcM0 {
    m0: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StofcofcM1 {
    m0: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stofcofc {
    m0: StofcofcM0,
    m1: StofcofcM1,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StoodccM0M0 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StoodccM0 {
    m0: StoodccM0M0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stoodcc {
    m0: StoodccM0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StHu {
    m0: u16,
    m1: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StlH {
    m0: i64,
    m1: u16,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StoffcfM0 {
    m0: f32,
    m1: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stoffcf {
    m0: StoffcfM0,
    m1: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Sthb {
    m0: i16,
    m1: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stub {
    m0: u32,
    m1: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbodcbodcbodcbodcbodcbodcbodcbodcM1 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbodcbodcbodcbodcbodcbodcbodcbodcM3 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbodcbodcbodcbodcbodcbodcbodcbodcM5 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbodcbodcbodcbodcbodcbodcbodcbodcM7 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbodcbodcbodcbodcbodcbodcbodcbodcM9 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbodcbodcbodcbodcbodcbodcbodcbodcM11 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbodcbodcbodcbodcbodcbodcbodcbodcM13 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StbodcbodcbodcbodcbodcbodcbodcbodcM15 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stbodcbodcbodcbodcbodcbodcbodcbodc {
    m0: i8,
    m1: StbodcbodcbodcbodcbodcbodcbodcbodcM1,
    m2: i8,
    m3: StbodcbodcbodcbodcbodcbodcbodcbodcM3,
    m4: i8,
    m5: StbodcbodcbodcbodcbodcbodcbodcbodcM5,
    m6: i8,
    m7: StbodcbodcbodcbodcbodcbodcbodcbodcM7,
    m8: i8,
    m9: StbodcbodcbodcbodcbodcbodcbodcbodcM9,
    m10: i8,
    m11: StbodcbodcbodcbodcbodcbodcbodcbodcM11,
    m12: i8,
    m13: StbodcbodcbodcbodcbodcbodcbodcbodcM13,
    m14: i8,
    m15: StbodcbodcbodcbodcbodcbodcbodcbodcM15,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StooooooodcccccccM0M0M0M0M0M0M0 {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StooooooodcccccccM0M0M0M0M0M0 {
    m0: StooooooodcccccccM0M0M0M0M0M0M0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StooooooodcccccccM0M0M0M0M0 {
    m0: StooooooodcccccccM0M0M0M0M0M0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StooooooodcccccccM0M0M0M0 {
    m0: StooooooodcccccccM0M0M0M0M0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StooooooodcccccccM0M0M0 {
    m0: StooooooodcccccccM0M0M0M0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StooooooodcccccccM0M0 {
    m0: StooooooodcccccccM0M0M0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StooooooodcccccccM0 {
    m0: StooooooodcccccccM0M0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stooooooodccccccc {
    m0: StooooooodcccccccM0,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StodbcodbcbM0 {
    m0: f64,
    m1: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StodbcodbcbM1 {
    m0: f64,
    m1: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stodbcodbcb {
    m0: StodbcodbcbM0,
    m1: StodbcodbcbM1,
    m2: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StobhbcoLbcM0 {
    m0: i8,
    m1: i16,
    m2: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StobhbcoLbcM1 {
    m0: u64,
    m1: i8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StobhbcoLbc {
    m0: StobhbcoLbcM0,
    m1: StobhbcoLbcM1,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StuLb {
    m0: u32,
    m1: u64,
    m2: i8,
}
#[rustfmt::skip]
const ST_TYPES: [StType; 49] = [
    StType { notation: "{B}", size: size_of::<StB>(), align: align_of::<StB>(), cls: b"B", off: &[offset_of!(StB, m0)] },
    StType { notation: "{h}", size: size_of::<Sth>(), align: align_of::<Sth>(), cls: b"h", off: &[offset_of!(Sth, m0)] },
    StType { notation: "{i}", size: size_of::<Sti>(), align: align_of::<Sti>(), cls: b"i", off: &[offset_of!(Sti, m0)] },
    StType { notation: "{L}", size: size_of::<StL>(), align: align_of::<StL>(), cls: b"L", off: &[offset_of!(StL, m0)] },
    StType { notation: "{p}", size: size_of::<Stp>(), align: align_of::<Stp>(), cls: b"p", off: &[offset_of!(Stp, m0)] },
    StType { notation: "{LL}", size: size_of::<StLL>(), align: align_of::<StLL>(), cls: b"LL", off: &[offset_of!(StLL, m0), offset_of!(StLL, m1)] },
    StType { notation: "{iL}", size: size_of::<StiL>(), align: align_of::<StiL>(), cls: b"iL", off: &[offset_of!(StiL, m0), offset_of!(StiL, m1)] },
    StType { notation: "{Li}", size: size_of::<StLi>(), align: align_of::<StLi>(), cls: b"Li", off: &[offset_of!(StLi, m0), offset_of!(StLi, m1)] },
    StType { notation: "{f}", size: size_of::<Stf>(), align: align_of::<Stf>(), cls: b"f", off: &[offset_of!(Stf, m0)] },
    StType { notation: "{ff}", size: size_of::<Stff>(), align: align_of::<Stff>(), cls: b"ff", off: &[offset_of!(Stff, m0), offset_of!(Stff, m1)] },
    StType { notation: "{fff}", size: size_of::<Stfff>(), align: align_of::<Stfff>(), cls: b"fff", off: &[offset_of!(Stfff, m0), offset_of!(Stfff, m1), offset_of!(Stfff, m2)] },
    StType { notation: "{ffff}", size: size_of::<Stffff>(), align: align_of::<Stffff>(), cls: b"ffff", off: &[offset_of!(Stffff, m0), offset_of!(Stffff, m1), offset_of!(Stffff, m2), offset_of!(Stffff, m3)] },
    StType { notation: "{fffff}", size: size_of::<Stfffff>(), align: align_of::<Stfffff>(), cls: b"fffff", off: &[offset_of!(Stfffff, m0), offset_of!(Stfffff, m1), offset_of!(Stfffff, m2), offset_of!(Stfffff, m3), offset_of!(Stfffff, m4)] },
    StType { notation: "{d}", size: size_of::<Std>(), align: align_of::<Std>(), cls: b"d", off: &[offset_of!(Std, m0)] },
    StType { notation: "{dd}", size: size_of::<Stdd>(), align: align_of::<Stdd>(), cls: b"dd", off: &[offset_of!(Stdd, m0), offset_of!(Stdd, m1)] },
    StType { notation: "{ddd}", size: size_of::<Stddd>(), align: align_of::<Stddd>(), cls: b"ddd", off: &[offset_of!(Stddd, m0), offset_of!(Stddd, m1), offset_of!(Stddd, m2)] },
    StType { notation: "{dddd}", size: size_of::<Stdddd>(), align: align_of::<Stdddd>(), cls: b"dddd", off: &[offset_of!(Stdddd, m0), offset_of!(Stdddd, m1), offset_of!(Stdddd, m2), offset_of!(Stdddd, m3)] },
    StType { notation: "{ddddd}", size: size_of::<Stddddd>(), align: align_of::<Stddddd>(), cls: b"ddddd", off: &[offset_of!(Stddddd, m0), offset_of!(Stddddd, m1), offset_of!(Stddddd, m2), offset_of!(Stddddd, m3), offset_of!(Stddddd, m4)] },
    StType { notation: "{df}", size: size_of::<Stdf>(), align: align_of::<Stdf>(), cls: b"df", off: &[offset_of!(Stdf, m0), offset_of!(Stdf, m1)] },
    StType { notation: "{dL}", size: size_of::<StdL>(), align: align_of::<StdL>(), cls: b"dL", off: &[offset_of!(StdL, m0), offset_of!(StdL, m1)] },
    StType { notation: "{Ld}", size: size_of::<StLd>(), align: align_of::<StLd>(), cls: b"Ld", off: &[offset_of!(StLd, m0), offset_of!(StLd, m1)] },
    StType { notation: "{{dd}{dd}}", size: size_of::<Stoddcoddc>(), align: align_of::<Stoddcoddc>(), cls: b"dddd", off: &[offset_of!(Stoddcoddc, m0.m0), offset_of!(Stoddcoddc, m0.m1), offset_of!(Stoddcoddc, m1.m0), offset_of!(Stoddcoddc, m1.m1)] },
    StType { notation: "{LLL}", size: size_of::<StLLL>(), align: align_of::<StLLL>(), cls: b"LLL", off: &[offset_of!(StLLL, m0), offset_of!(StLLL, m1), offset_of!(StLLL, m2)] },
    StType { notation: "{bBhHiu}", size: size_of::<StbBhHiu>(), align: align_of::<StbBhHiu>(), cls: b"bBhHiu", off: &[offset_of!(StbBhHiu, m0), offset_of!(StbBhHiu, m1), offset_of!(StbBhHiu, m2), offset_of!(StbBhHiu, m3), offset_of!(StbBhHiu, m4), offset_of!(StbBhHiu, m5)] },
    StType { notation: "{pdi}", size: size_of::<Stpdi>(), align: align_of::<Stpdi>(), cls: b"pdi", off: &[offset_of!(Stpdi, m0), offset_of!(Stpdi, m1), offset_of!(Stpdi, m2)] },
    StType { notation: "{bd}", size: size_of::<Stbd>(), align: align_of::<Stbd>(), cls: b"bd", off: &[offset_of!(Stbd, m0), offset_of!(Stbd, m1)] },
    StType { notation: "{bhb}", size: size_of::<Stbhb>(), align: align_of::<Stbhb>(), cls: b"bhb", off: &[offset_of!(Stbhb, m0), offset_of!(Stbhb, m1), offset_of!(Stbhb, m2)] },
    StType { notation: "{Lb}", size: size_of::<StLb>(), align: align_of::<StLb>(), cls: b"Lb", off: &[offset_of!(StLb, m0), offset_of!(StLb, m1)] },
    StType { notation: "{fd}", size: size_of::<Stfd>(), align: align_of::<Stfd>(), cls: b"fd", off: &[offset_of!(Stfd, m0), offset_of!(Stfd, m1)] },
    StType { notation: "{bf}", size: size_of::<Stbf>(), align: align_of::<Stbf>(), cls: b"bf", off: &[offset_of!(Stbf, m0), offset_of!(Stbf, m1)] },
    StType { notation: "{fi}", size: size_of::<Stfi>(), align: align_of::<Stfi>(), cls: b"fi", off: &[offset_of!(Stfi, m0), offset_of!(Stfi, m1)] },
    StType { notation: "{{db}b}", size: size_of::<Stodbcb>(), align: align_of::<Stodbcb>(), cls: b"dbb", off: &[offset_of!(Stodbcb, m0.m0), offset_of!(Stodbcb, m0.m1), offset_of!(Stodbcb, m1)] },
    StType { notation: "{{bh}i}", size: size_of::<Stobhci>(), align: align_of::<Stobhci>(), cls: b"bhi", off: &[offset_of!(Stobhci, m0.m0), offset_of!(Stobhci, m0.m1), offset_of!(Stobhci, m1)] },
    StType { notation: "{BBB}", size: size_of::<StBBB>(), align: align_of::<StBBB>(), cls: b"BBB", off: &[offset_of!(StBBB, m0), offset_of!(StBBB, m1), offset_of!(StBBB, m2)] },
    StType { notation: "{{ff}{dd}}", size: size_of::<Stoffcoddc>(), align: align_of::<Stoffcoddc>(), cls: b"ffdd", off: &[offset_of!(Stoffcoddc, m0.m0), offset_of!(Stoffcoddc, m0.m1), offset_of!(Stoffcoddc, m1.m0), offset_of!(Stoffcoddc, m1.m1)] },
    StType { notation: "{dddddd}", size: size_of::<Stdddddd>(), align: align_of::<Stdddddd>(), cls: b"dddddd", off: &[offset_of!(Stdddddd, m0), offset_of!(Stdddddd, m1), offset_of!(Stdddddd, m2), offset_of!(Stdddddd, m3), offset_of!(Stdddddd, m4), offset_of!(Stdddddd, m5)] },
    StType { notation: "{dddddddddddddddd}", size: size_of::<Stdddddddddddddddd>(), align: align_of::<Stdddddddddddddddd>(), cls: b"dddddddddddddddd", off: &[offset_of!(Stdddddddddddddddd, m0), offset_of!(Stdddddddddddddddd, m1), offset_of!(Stdddddddddddddddd, m2), offset_of!(Stdddddddddddddddd, m3), offset_of!(Stdddddddddddddddd, m4), offset_of!(Stdddddddddddddddd, m5), offset_of!(Stdddddddddddddddd, m6), offset_of!(Stdddddddddddddddd, m7), offset_of!(Stdddddddddddddddd, m8), offset_of!(Stdddddddddddddddd, m9), offset_of!(Stdddddddddddddddd, m10), offset_of!(Stdddddddddddddddd, m11), offset_of!(Stdddddddddddddddd, m12), offset_of!(Stdddddddddddddddd, m13), offset_of!(Stdddddddddddddddd, m14), offset_of!(Stdddddddddddddddd, m15)] },
    StType { notation: "{{f}{f}}", size: size_of::<Stofcofc>(), align: align_of::<Stofcofc>(), cls: b"ff", off: &[offset_of!(Stofcofc, m0.m0), offset_of!(Stofcofc, m1.m0)] },
    StType { notation: "{{{d}}}", size: size_of::<Stoodcc>(), align: align_of::<Stoodcc>(), cls: b"d", off: &[offset_of!(Stoodcc, m0.m0.m0)] },
    StType { notation: "{Hu}", size: size_of::<StHu>(), align: align_of::<StHu>(), cls: b"Hu", off: &[offset_of!(StHu, m0), offset_of!(StHu, m1)] },
    StType { notation: "{lH}", size: size_of::<StlH>(), align: align_of::<StlH>(), cls: b"lH", off: &[offset_of!(StlH, m0), offset_of!(StlH, m1)] },
    StType { notation: "{{ff}f}", size: size_of::<Stoffcf>(), align: align_of::<Stoffcf>(), cls: b"fff", off: &[offset_of!(Stoffcf, m0.m0), offset_of!(Stoffcf, m0.m1), offset_of!(Stoffcf, m1)] },
    StType { notation: "{hb}", size: size_of::<Sthb>(), align: align_of::<Sthb>(), cls: b"hb", off: &[offset_of!(Sthb, m0), offset_of!(Sthb, m1)] },
    StType { notation: "{ub}", size: size_of::<Stub>(), align: align_of::<Stub>(), cls: b"ub", off: &[offset_of!(Stub, m0), offset_of!(Stub, m1)] },
    StType { notation: "{b{d}b{d}b{d}b{d}b{d}b{d}b{d}b{d}}", size: size_of::<Stbodcbodcbodcbodcbodcbodcbodcbodc>(), align: align_of::<Stbodcbodcbodcbodcbodcbodcbodcbodc>(), cls: b"bdbdbdbdbdbdbdbd", off: &[offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m0), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m1.m0), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m2), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m3.m0), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m4), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m5.m0), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m6), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m7.m0), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m8), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m9.m0), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m10), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m11.m0), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m12), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m13.m0), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m14), offset_of!(Stbodcbodcbodcbodcbodcbodcbodcbodc, m15.m0)] },
    StType { notation: "{{{{{{{{d}}}}}}}}", size: size_of::<Stooooooodccccccc>(), align: align_of::<Stooooooodccccccc>(), cls: b"d", off: &[offset_of!(Stooooooodccccccc, m0.m0.m0.m0.m0.m0.m0.m0)] },
    StType { notation: "{{db}{db}b}", size: size_of::<Stodbcodbcb>(), align: align_of::<Stodbcodbcb>(), cls: b"dbdbb", off: &[offset_of!(Stodbcodbcb, m0.m0), offset_of!(Stodbcodbcb, m0.m1), offset_of!(Stodbcodbcb, m1.m0), offset_of!(Stodbcodbcb, m1.m1), offset_of!(Stodbcodbcb, m2)] },
    StType { notation: "{{bhb}{Lb}}", size: size_of::<StobhbcoLbc>(), align: align_of::<StobhbcoLbc>(), cls: b"bhbLb", off: &[offset_of!(StobhbcoLbc, m0.m0), offset_of!(StobhbcoLbc, m0.m1), offset_of!(StobhbcoLbc, m0.m2), offset_of!(StobhbcoLbc, m1.m0), offset_of!(StobhbcoLbc, m1.m1)] },
    StType { notation: "{uLb}", size: size_of::<StuLb>(), align: align_of::<StuLb>(), cls: b"uLb", off: &[offset_of!(StuLb, m0), offset_of!(StuLb, m1), offset_of!(StuLb, m2)] },
];
extern "C" fn fn_L0() -> u64 {
    enter();
    RES_LU
}
extern "C" fn fn_L1(a0: u64) -> u64 {
    enter();
    rec(a0);
    RES_LU
}
extern "C" fn fn_L2(a0: u64, a1: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    RES_LU
}
extern "C" fn fn_L3(a0: u64, a1: u64, a2: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    RES_LU
}
extern "C" fn fn_L4(a0: u64, a1: u64, a2: u64, a3: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    RES_LU
}
extern "C" fn fn_L5(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    RES_LU
}
extern "C" fn fn_L6(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    RES_LU
}
extern "C" fn fn_L7(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    RES_LU
}
extern "C" fn fn_L8(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    RES_LU
}
extern "C" fn fn_L9(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64, a8: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec(a8);
    RES_LU
}
extern "C" fn fn_L10(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64, a8: u64, a9: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec(a8);
    rec(a9);
    RES_LU
}
extern "C" fn fn_L11(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: u64,
    a9: u64,
    a10: u64,
) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec(a8);
    rec(a9);
    rec(a10);
    RES_LU
}
extern "C" fn fn_L12(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: u64,
    a9: u64,
    a10: u64,
    a11: u64,
) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec(a8);
    rec(a9);
    rec(a10);
    rec(a11);
    RES_LU
}
extern "C" fn fn_D0() -> f64 {
    enter();
    res_d()
}
extern "C" fn fn_D1(a0: f64) -> f64 {
    enter();
    rec_d(a0);
    res_d()
}
extern "C" fn fn_D2(a0: f64, a1: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    res_d()
}
extern "C" fn fn_D3(a0: f64, a1: f64, a2: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    res_d()
}
extern "C" fn fn_D4(a0: f64, a1: f64, a2: f64, a3: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    res_d()
}
extern "C" fn fn_D5(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    res_d()
}
extern "C" fn fn_D6(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    res_d()
}
extern "C" fn fn_D7(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64, a6: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    res_d()
}
extern "C" fn fn_D8(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64, a6: f64, a7: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    res_d()
}
extern "C" fn fn_D9(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64, a6: f64, a7: f64, a8: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec_d(a8);
    res_d()
}
extern "C" fn fn_D10(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64, a6: f64, a7: f64, a8: f64, a9: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec_d(a8);
    rec_d(a9);
    res_d()
}
extern "C" fn fn_l8(a0: i64, a1: i64, a2: i64, a3: i64, a4: i64, a5: i64, a6: i64, a7: i64) -> i64 {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    rec(a2 as u64);
    rec(a3 as u64);
    rec(a4 as u64);
    rec(a5 as u64);
    rec(a6 as u64);
    rec(a7 as u64);
    RES_L
}
extern "C" fn fn_i12(
    a0: i32,
    a1: i32,
    a2: i32,
    a3: i32,
    a4: i32,
    a5: i32,
    a6: i32,
    a7: i32,
    a8: i32,
    a9: i32,
    a10: i32,
    a11: i32,
) -> i32 {
    enter();
    rec(u64::from(a0 as u32));
    rec(u64::from(a1 as u32));
    rec(u64::from(a2 as u32));
    rec(u64::from(a3 as u32));
    rec(u64::from(a4 as u32));
    rec(u64::from(a5 as u32));
    rec(u64::from(a6 as u32));
    rec(u64::from(a7 as u32));
    rec(u64::from(a8 as u32));
    rec(u64::from(a9 as u32));
    rec(u64::from(a10 as u32));
    rec(u64::from(a11 as u32));
    RES_I
}
extern "C" fn fn_u8(a0: u32, a1: u32, a2: u32, a3: u32, a4: u32, a5: u32, a6: u32, a7: u32) -> u32 {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    rec(a2 as u64);
    rec(a3 as u64);
    rec(a4 as u64);
    rec(a5 as u64);
    rec(a6 as u64);
    rec(a7 as u64);
    RES_U
}
extern "C" fn fn_mixw(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: i32,
    a9: i32,
    a10: u64,
) -> i64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec(u64::from(a8 as u32));
    rec(u64::from(a9 as u32));
    rec(a10);
    RES_L
}
extern "C" fn fn_F8(a0: f32, a1: f32, a2: f32, a3: f32, a4: f32, a5: f32, a6: f32, a7: f32) -> f32 {
    enter();
    rec_f(a0);
    rec_f(a1);
    rec_f(a2);
    rec_f(a3);
    rec_f(a4);
    rec_f(a5);
    rec_f(a6);
    rec_f(a7);
    res_f()
}
extern "C" fn fn_F12(
    a0: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    a4: f32,
    a5: f32,
    a6: f32,
    a7: f32,
    a8: f32,
    a9: f32,
    a10: f32,
    a11: f32,
) -> f32 {
    enter();
    rec_f(a0);
    rec_f(a1);
    rec_f(a2);
    rec_f(a3);
    rec_f(a4);
    rec_f(a5);
    rec_f(a6);
    rec_f(a7);
    rec_f(a8);
    rec_f(a9);
    rec_f(a10);
    rec_f(a11);
    res_f()
}
extern "C" fn fn_FD12(
    a0: f32,
    a1: f64,
    a2: f32,
    a3: f64,
    a4: f32,
    a5: f64,
    a6: f32,
    a7: f64,
    a8: f32,
    a9: f64,
    a10: f32,
    a11: f64,
) -> f32 {
    enter();
    rec_f(a0);
    rec_d(a1);
    rec_f(a2);
    rec_d(a3);
    rec_f(a4);
    rec_d(a5);
    rec_f(a6);
    rec_d(a7);
    rec_f(a8);
    rec_d(a9);
    rec_f(a10);
    rec_d(a11);
    res_f()
}
extern "C" fn fn_F8D2(a0: f32, a1: f32, a2: f32, a3: f32, a4: f32, a5: f32, a6: f32, a7: f32, a8: f64, a9: f64) -> f64 {
    enter();
    rec_f(a0);
    rec_f(a1);
    rec_f(a2);
    rec_f(a3);
    rec_f(a4);
    rec_f(a5);
    rec_f(a6);
    rec_f(a7);
    rec_d(a8);
    rec_d(a9);
    res_d()
}
extern "C" fn fn_ALT12(
    a0: u64,
    a1: f64,
    a2: u64,
    a3: f64,
    a4: u64,
    a5: f64,
    a6: u64,
    a7: f64,
    a8: u64,
    a9: f64,
    a10: u64,
    a11: f64,
) -> u64 {
    enter();
    rec(a0);
    rec_d(a1);
    rec(a2);
    rec_d(a3);
    rec(a4);
    rec_d(a5);
    rec(a6);
    rec_d(a7);
    rec(a8);
    rec_d(a9);
    rec(a10);
    rec_d(a11);
    RES_LU
}
extern "C" fn fn_I8D2(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64, a8: f64, a9: f64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec_d(a8);
    rec_d(a9);
    RES_LU
}
extern "C" fn fn_I2D10(
    a0: u64,
    a1: u64,
    a2: f64,
    a3: f64,
    a4: f64,
    a5: f64,
    a6: f64,
    a7: f64,
    a8: f64,
    a9: f64,
    a10: f64,
    a11: f64,
) -> f64 {
    enter();
    rec(a0);
    rec(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec_d(a8);
    rec_d(a9);
    rec_d(a10);
    rec_d(a11);
    res_d()
}
extern "C" fn fn_D4I8(
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: u64,
    a9: u64,
    a10: u64,
    a11: u64,
) -> u64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec(a8);
    rec(a9);
    rec(a10);
    rec(a11);
    RES_LU
}
extern "C" fn fn_I8D4(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: f64,
    a9: f64,
    a10: f64,
    a11: f64,
) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec_d(a8);
    rec_d(a9);
    rec_d(a10);
    rec_d(a11);
    RES_LU
}
extern "C" fn fn_D8I8(
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    a4: f64,
    a5: f64,
    a6: f64,
    a7: f64,
    a8: u64,
    a9: u64,
    a10: u64,
    a11: u64,
    a12: u64,
    a13: u64,
    a14: u64,
    a15: u64,
) -> u64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec(a8);
    rec(a9);
    rec(a10);
    rec(a11);
    rec(a12);
    rec(a13);
    rec(a14);
    rec(a15);
    RES_LU
}
extern "C" fn fn_7I9D(
    a0: u64,
    a1: f64,
    a2: u64,
    a3: f64,
    a4: u64,
    a5: f64,
    a6: u64,
    a7: f64,
    a8: u64,
    a9: f64,
    a10: u64,
    a11: f64,
    a12: u64,
    a13: f64,
    a14: f64,
    a15: f64,
) -> i64 {
    enter();
    rec(a0);
    rec_d(a1);
    rec(a2);
    rec_d(a3);
    rec(a4);
    rec_d(a5);
    rec(a6);
    rec_d(a7);
    rec(a8);
    rec_d(a9);
    rec(a10);
    rec_d(a11);
    rec(a12);
    rec_d(a13);
    rec_d(a14);
    rec_d(a15);
    RES_L
}
extern "C" fn fn_D8IFI(
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    a4: f64,
    a5: f64,
    a6: f64,
    a7: f64,
    a8: i32,
    a9: f32,
    a10: i32,
) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec(u64::from(a8 as u32));
    rec_f(a9);
    rec(u64::from(a10 as u32));
    res_d()
}
extern "C" fn fn_F10I2(
    a0: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    a4: f32,
    a5: f32,
    a6: f32,
    a7: f32,
    a8: f32,
    a9: f32,
    a10: i32,
    a11: i32,
) {
    enter();
    rec_f(a0);
    rec_f(a1);
    rec_f(a2);
    rec_f(a3);
    rec_f(a4);
    rec_f(a5);
    rec_f(a6);
    rec_f(a7);
    rec_f(a8);
    rec_f(a9);
    rec(u64::from(a10 as u32));
    rec(u64::from(a11 as u32));
}
extern "C" fn fn_b1(a0: i8) -> i8 {
    enter();
    rec_s8(a0);
    RES_I8
}
extern "C" fn fn_B1(a0: u8) -> u8 {
    enter();
    rec_u8(a0);
    RES_U8
}
extern "C" fn fn_h1(a0: i16) -> i16 {
    enter();
    rec_s16(a0);
    RES_I16
}
extern "C" fn fn_H1(a0: u16) -> u16 {
    enter();
    rec_u16(a0);
    RES_U16
}
extern "C" fn fn_B4(a0: i8, a1: u8, a2: i16, a3: u16) -> u8 {
    enter();
    rec_s8(a0);
    rec_u8(a1);
    rec_s16(a2);
    rec_u16(a3);
    RES_U8
}
extern "C" fn fn_bBhH8(a0: i8, a1: u8, a2: i16, a3: u16, a4: i8, a5: u8, a6: i16, a7: u16) -> u64 {
    enter();
    rec_s8(a0);
    rec_u8(a1);
    rec_s16(a2);
    rec_u16(a3);
    rec_s8(a4);
    rec_u8(a5);
    rec_s16(a6);
    rec_u16(a7);
    RES_LU
}
extern "C" fn fn_i8bhBHi(
    a0: i32,
    a1: i32,
    a2: i32,
    a3: i32,
    a4: i32,
    a5: i32,
    a6: i32,
    a7: i32,
    a8: i8,
    a9: i16,
    a10: u8,
    a11: u16,
    a12: i32,
) -> i64 {
    enter();
    rec(u64::from(a0 as u32));
    rec(u64::from(a1 as u32));
    rec(u64::from(a2 as u32));
    rec(u64::from(a3 as u32));
    rec(u64::from(a4 as u32));
    rec(u64::from(a5 as u32));
    rec(u64::from(a6 as u32));
    rec(u64::from(a7 as u32));
    rec_s8(a8);
    rec_s16(a9);
    rec_u8(a10);
    rec_u16(a11);
    rec(u64::from(a12 as u32));
    RES_L
}
extern "C" fn fn_n16(
    a0: i8,
    a1: i16,
    a2: u8,
    a3: u16,
    a4: i8,
    a5: i16,
    a6: u8,
    a7: u16,
    a8: i8,
    a9: i16,
    a10: u8,
    a11: u16,
    a12: i8,
    a13: i16,
    a14: u8,
    a15: u16,
) -> i16 {
    enter();
    rec_s8(a0);
    rec_s16(a1);
    rec_u8(a2);
    rec_u16(a3);
    rec_s8(a4);
    rec_s16(a5);
    rec_u8(a6);
    rec_u16(a7);
    rec_s8(a8);
    rec_s16(a9);
    rec_u8(a10);
    rec_u16(a11);
    rec_s8(a12);
    rec_s16(a13);
    rec_u8(a14);
    rec_u16(a15);
    RES_I16
}
extern "C" fn fn_align(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: i8,
    a9: i32,
    a10: u8,
    a11: i64,
    a12: i16,
    a13: u64,
) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec_s8(a8);
    rec(u64::from(a9 as u32));
    rec_u8(a10);
    rec(a11 as u64);
    rec_s16(a12);
    rec(a13);
    RES_LU
}
extern "C" fn fn_nfp(a0: i8, a1: f64, a2: u8, a3: f64, a4: i16, a5: f32, a6: u16, a7: f32) -> f64 {
    enter();
    rec_s8(a0);
    rec_d(a1);
    rec_u8(a2);
    rec_d(a3);
    rec_s16(a4);
    rec_f(a5);
    rec_u16(a6);
    rec_f(a7);
    res_d()
}
extern "C" fn fn_F9h(
    a0: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    a4: f32,
    a5: f32,
    a6: f32,
    a7: f32,
    a8: f32,
    a9: i16,
    a10: u8,
    a11: i8,
    a12: u16,
    a13: i64,
    a14: u8,
    a15: i16,
) -> u16 {
    enter();
    rec_f(a0);
    rec_f(a1);
    rec_f(a2);
    rec_f(a3);
    rec_f(a4);
    rec_f(a5);
    rec_f(a6);
    rec_f(a7);
    rec_f(a8);
    rec_s16(a9);
    rec_u8(a10);
    rec_s8(a11);
    rec_u16(a12);
    rec(a13 as u64);
    rec_u8(a14);
    rec_s16(a15);
    RES_U16
}
extern "C" fn fn_V(a0: *mut c_void, a1: u64, a2: f64) {
    enter();
    rec(a0 as u64);
    rec(a1);
    rec_d(a2);
}
extern "C" fn fn_V0() {
    enter();
}
extern "C" fn fn_I(a0: *const c_void, a1: *const c_void) -> i32 {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    RES_I
}
extern "C" fn fn_U(a0: u64) -> u32 {
    enter();
    rec(a0);
    RES_U
}
extern "C" fn fn_P(a0: *mut c_void, a1: u64, a2: u64) -> *mut c_void {
    enter();
    rec(a0 as u64);
    rec(a1);
    rec(a2);
    res_ptr()
}
extern "C" fn fn_PNULL(a0: *mut c_void) -> *mut c_void {
    enter();
    rec(a0 as u64);
    core::ptr::null_mut()
}
extern "C" fn fn_P8(
    a0: *mut c_void,
    a1: *mut c_void,
    a2: *mut c_void,
    a3: *mut c_void,
    a4: *mut c_void,
    a5: *mut c_void,
    a6: *mut c_void,
    a7: *mut c_void,
) -> *mut c_void {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    rec(a2 as u64);
    rec(a3 as u64);
    rec(a4 as u64);
    rec(a5 as u64);
    rec(a6 as u64);
    rec(a7 as u64);
    res_ptr()
}
extern "C" fn sfn_0(a0: StB) -> StB {
    enter();
    rec_u8(a0.m0);
    let mut r: StB = zeroed_st();
    st_result(&mut r, ST_OBC);
    r
}
extern "C" fn sfn_1(a0: u64, a1: StB, a2: f64, a3: StB) -> StB {
    enter();
    rec(a0);
    rec_u8(a1.m0);
    rec_d(a2);
    rec_u8(a3.m0);
    let mut r: StB = zeroed_st();
    st_result(&mut r, ST_OBC);
    r
}
extern "C" fn sfn_2(a0: Sth) -> Sth {
    enter();
    rec_s16(a0.m0);
    let mut r: Sth = zeroed_st();
    st_result(&mut r, ST_OHC);
    r
}
extern "C" fn sfn_3(a0: u64, a1: Sth, a2: f64, a3: Sth) -> Sth {
    enter();
    rec(a0);
    rec_s16(a1.m0);
    rec_d(a2);
    rec_s16(a3.m0);
    let mut r: Sth = zeroed_st();
    st_result(&mut r, ST_OHC);
    r
}
extern "C" fn sfn_4(a0: Sti) -> Sti {
    enter();
    rec(u64::from(a0.m0 as u32));
    let mut r: Sti = zeroed_st();
    st_result(&mut r, ST_OIC);
    r
}
extern "C" fn sfn_5(a0: u64, a1: Sti, a2: f64, a3: Sti) -> Sti {
    enter();
    rec(a0);
    rec(u64::from(a1.m0 as u32));
    rec_d(a2);
    rec(u64::from(a3.m0 as u32));
    let mut r: Sti = zeroed_st();
    st_result(&mut r, ST_OIC);
    r
}
extern "C" fn sfn_6(a0: StL) -> StL {
    enter();
    rec(a0.m0);
    let mut r: StL = zeroed_st();
    st_result(&mut r, ST_OLC);
    r
}
extern "C" fn sfn_7(a0: u64, a1: StL, a2: f64, a3: StL) -> StL {
    enter();
    rec(a0);
    rec(a1.m0);
    rec_d(a2);
    rec(a3.m0);
    let mut r: StL = zeroed_st();
    st_result(&mut r, ST_OLC);
    r
}
extern "C" fn sfn_8(a0: Stp) -> Stp {
    enter();
    rec(a0.m0 as u64);
    let mut r: Stp = zeroed_st();
    st_result(&mut r, ST_OPC);
    r
}
extern "C" fn sfn_9(a0: u64, a1: Stp, a2: f64, a3: Stp) -> Stp {
    enter();
    rec(a0);
    rec(a1.m0 as u64);
    rec_d(a2);
    rec(a3.m0 as u64);
    let mut r: Stp = zeroed_st();
    st_result(&mut r, ST_OPC);
    r
}
extern "C" fn sfn_10(a0: StLL) -> StLL {
    enter();
    rec(a0.m0);
    rec(a0.m1);
    let mut r: StLL = zeroed_st();
    st_result(&mut r, ST_OLLC);
    r
}
extern "C" fn sfn_11(a0: u64, a1: StLL, a2: f64, a3: StLL) -> StLL {
    enter();
    rec(a0);
    rec(a1.m0);
    rec(a1.m1);
    rec_d(a2);
    rec(a3.m0);
    rec(a3.m1);
    let mut r: StLL = zeroed_st();
    st_result(&mut r, ST_OLLC);
    r
}
extern "C" fn sfn_12(a0: StiL) -> StiL {
    enter();
    rec(u64::from(a0.m0 as u32));
    rec(a0.m1);
    let mut r: StiL = zeroed_st();
    st_result(&mut r, ST_OILC);
    r
}
extern "C" fn sfn_13(a0: u64, a1: StiL, a2: f64, a3: StiL) -> StiL {
    enter();
    rec(a0);
    rec(u64::from(a1.m0 as u32));
    rec(a1.m1);
    rec_d(a2);
    rec(u64::from(a3.m0 as u32));
    rec(a3.m1);
    let mut r: StiL = zeroed_st();
    st_result(&mut r, ST_OILC);
    r
}
extern "C" fn sfn_14(a0: StLi) -> StLi {
    enter();
    rec(a0.m0);
    rec(u64::from(a0.m1 as u32));
    let mut r: StLi = zeroed_st();
    st_result(&mut r, ST_OLIC);
    r
}
extern "C" fn sfn_15(a0: u64, a1: StLi, a2: f64, a3: StLi) -> StLi {
    enter();
    rec(a0);
    rec(a1.m0);
    rec(u64::from(a1.m1 as u32));
    rec_d(a2);
    rec(a3.m0);
    rec(u64::from(a3.m1 as u32));
    let mut r: StLi = zeroed_st();
    st_result(&mut r, ST_OLIC);
    r
}
extern "C" fn sfn_16(a0: Stf) -> Stf {
    enter();
    rec_f(a0.m0);
    let mut r: Stf = zeroed_st();
    st_result(&mut r, ST_OFC);
    r
}
extern "C" fn sfn_17(a0: u64, a1: Stf, a2: f64, a3: Stf) -> Stf {
    enter();
    rec(a0);
    rec_f(a1.m0);
    rec_d(a2);
    rec_f(a3.m0);
    let mut r: Stf = zeroed_st();
    st_result(&mut r, ST_OFC);
    r
}
extern "C" fn sfn_18(a0: Stff) -> Stff {
    enter();
    rec_f(a0.m0);
    rec_f(a0.m1);
    let mut r: Stff = zeroed_st();
    st_result(&mut r, ST_OFFC);
    r
}
extern "C" fn sfn_19(a0: u64, a1: Stff, a2: f64, a3: Stff) -> Stff {
    enter();
    rec(a0);
    rec_f(a1.m0);
    rec_f(a1.m1);
    rec_d(a2);
    rec_f(a3.m0);
    rec_f(a3.m1);
    let mut r: Stff = zeroed_st();
    st_result(&mut r, ST_OFFC);
    r
}
extern "C" fn sfn_20(a0: Stfff) -> Stfff {
    enter();
    rec_f(a0.m0);
    rec_f(a0.m1);
    rec_f(a0.m2);
    let mut r: Stfff = zeroed_st();
    st_result(&mut r, ST_OFFFC);
    r
}
extern "C" fn sfn_21(a0: u64, a1: Stfff, a2: f64, a3: Stfff) -> Stfff {
    enter();
    rec(a0);
    rec_f(a1.m0);
    rec_f(a1.m1);
    rec_f(a1.m2);
    rec_d(a2);
    rec_f(a3.m0);
    rec_f(a3.m1);
    rec_f(a3.m2);
    let mut r: Stfff = zeroed_st();
    st_result(&mut r, ST_OFFFC);
    r
}
extern "C" fn sfn_22(a0: Stffff) -> Stffff {
    enter();
    rec_f(a0.m0);
    rec_f(a0.m1);
    rec_f(a0.m2);
    rec_f(a0.m3);
    let mut r: Stffff = zeroed_st();
    st_result(&mut r, ST_OFFFFC);
    r
}
extern "C" fn sfn_23(a0: u64, a1: Stffff, a2: f64, a3: Stffff) -> Stffff {
    enter();
    rec(a0);
    rec_f(a1.m0);
    rec_f(a1.m1);
    rec_f(a1.m2);
    rec_f(a1.m3);
    rec_d(a2);
    rec_f(a3.m0);
    rec_f(a3.m1);
    rec_f(a3.m2);
    rec_f(a3.m3);
    let mut r: Stffff = zeroed_st();
    st_result(&mut r, ST_OFFFFC);
    r
}
extern "C" fn sfn_24(a0: Stfffff) -> Stfffff {
    enter();
    rec_f(a0.m0);
    rec_f(a0.m1);
    rec_f(a0.m2);
    rec_f(a0.m3);
    rec_f(a0.m4);
    let mut r: Stfffff = zeroed_st();
    st_result(&mut r, ST_OFFFFFC);
    r
}
extern "C" fn sfn_25(a0: u64, a1: Stfffff, a2: f64, a3: Stfffff) -> Stfffff {
    enter();
    rec(a0);
    rec_f(a1.m0);
    rec_f(a1.m1);
    rec_f(a1.m2);
    rec_f(a1.m3);
    rec_f(a1.m4);
    rec_d(a2);
    rec_f(a3.m0);
    rec_f(a3.m1);
    rec_f(a3.m2);
    rec_f(a3.m3);
    rec_f(a3.m4);
    let mut r: Stfffff = zeroed_st();
    st_result(&mut r, ST_OFFFFFC);
    r
}
extern "C" fn sfn_26(a0: Std) -> Std {
    enter();
    rec_d(a0.m0);
    let mut r: Std = zeroed_st();
    st_result(&mut r, ST_ODC);
    r
}
extern "C" fn sfn_27(a0: u64, a1: Std, a2: f64, a3: Std) -> Std {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec_d(a2);
    rec_d(a3.m0);
    let mut r: Std = zeroed_st();
    st_result(&mut r, ST_ODC);
    r
}
extern "C" fn sfn_28(a0: Stdd) -> Stdd {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    let mut r: Stdd = zeroed_st();
    st_result(&mut r, ST_ODDC);
    r
}
extern "C" fn sfn_29(a0: u64, a1: Stdd, a2: f64, a3: Stdd) -> Stdd {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a2);
    rec_d(a3.m0);
    rec_d(a3.m1);
    let mut r: Stdd = zeroed_st();
    st_result(&mut r, ST_ODDC);
    r
}
extern "C" fn sfn_30(a0: Stddd) -> Stddd {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    let mut r: Stddd = zeroed_st();
    st_result(&mut r, ST_ODDDC);
    r
}
extern "C" fn sfn_31(a0: u64, a1: Stddd, a2: f64, a3: Stddd) -> Stddd {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a1.m2);
    rec_d(a2);
    rec_d(a3.m0);
    rec_d(a3.m1);
    rec_d(a3.m2);
    let mut r: Stddd = zeroed_st();
    st_result(&mut r, ST_ODDDC);
    r
}
extern "C" fn sfn_32(a0: Stdddd) -> Stdddd {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    rec_d(a0.m3);
    let mut r: Stdddd = zeroed_st();
    st_result(&mut r, ST_ODDDDC);
    r
}
extern "C" fn sfn_33(a0: u64, a1: Stdddd, a2: f64, a3: Stdddd) -> Stdddd {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a1.m2);
    rec_d(a1.m3);
    rec_d(a2);
    rec_d(a3.m0);
    rec_d(a3.m1);
    rec_d(a3.m2);
    rec_d(a3.m3);
    let mut r: Stdddd = zeroed_st();
    st_result(&mut r, ST_ODDDDC);
    r
}
extern "C" fn sfn_34(a0: Stddddd) -> Stddddd {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    rec_d(a0.m3);
    rec_d(a0.m4);
    let mut r: Stddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDC);
    r
}
extern "C" fn sfn_35(a0: u64, a1: Stddddd, a2: f64, a3: Stddddd) -> Stddddd {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a1.m2);
    rec_d(a1.m3);
    rec_d(a1.m4);
    rec_d(a2);
    rec_d(a3.m0);
    rec_d(a3.m1);
    rec_d(a3.m2);
    rec_d(a3.m3);
    rec_d(a3.m4);
    let mut r: Stddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDC);
    r
}
extern "C" fn sfn_36(a0: Stdf) -> Stdf {
    enter();
    rec_d(a0.m0);
    rec_f(a0.m1);
    let mut r: Stdf = zeroed_st();
    st_result(&mut r, ST_ODFC);
    r
}
extern "C" fn sfn_37(a0: u64, a1: Stdf, a2: f64, a3: Stdf) -> Stdf {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec_f(a1.m1);
    rec_d(a2);
    rec_d(a3.m0);
    rec_f(a3.m1);
    let mut r: Stdf = zeroed_st();
    st_result(&mut r, ST_ODFC);
    r
}
extern "C" fn sfn_38(a0: StdL) -> StdL {
    enter();
    rec_d(a0.m0);
    rec(a0.m1);
    let mut r: StdL = zeroed_st();
    st_result(&mut r, ST_ODLC);
    r
}
extern "C" fn sfn_39(a0: u64, a1: StdL, a2: f64, a3: StdL) -> StdL {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec(a1.m1);
    rec_d(a2);
    rec_d(a3.m0);
    rec(a3.m1);
    let mut r: StdL = zeroed_st();
    st_result(&mut r, ST_ODLC);
    r
}
extern "C" fn sfn_40(a0: StLd) -> StLd {
    enter();
    rec(a0.m0);
    rec_d(a0.m1);
    let mut r: StLd = zeroed_st();
    st_result(&mut r, ST_OLDC);
    r
}
extern "C" fn sfn_41(a0: u64, a1: StLd, a2: f64, a3: StLd) -> StLd {
    enter();
    rec(a0);
    rec(a1.m0);
    rec_d(a1.m1);
    rec_d(a2);
    rec(a3.m0);
    rec_d(a3.m1);
    let mut r: StLd = zeroed_st();
    st_result(&mut r, ST_OLDC);
    r
}
extern "C" fn sfn_42(a0: Stoddcoddc) -> Stoddcoddc {
    enter();
    rec_d(a0.m0.m0);
    rec_d(a0.m0.m1);
    rec_d(a0.m1.m0);
    rec_d(a0.m1.m1);
    let mut r: Stoddcoddc = zeroed_st();
    st_result(&mut r, ST_OODDCODDCC);
    r
}
extern "C" fn sfn_43(a0: u64, a1: Stoddcoddc, a2: f64, a3: Stoddcoddc) -> Stoddcoddc {
    enter();
    rec(a0);
    rec_d(a1.m0.m0);
    rec_d(a1.m0.m1);
    rec_d(a1.m1.m0);
    rec_d(a1.m1.m1);
    rec_d(a2);
    rec_d(a3.m0.m0);
    rec_d(a3.m0.m1);
    rec_d(a3.m1.m0);
    rec_d(a3.m1.m1);
    let mut r: Stoddcoddc = zeroed_st();
    st_result(&mut r, ST_OODDCODDCC);
    r
}
extern "C" fn sfn_44(a0: StLLL) -> StLLL {
    enter();
    rec(a0.m0);
    rec(a0.m1);
    rec(a0.m2);
    let mut r: StLLL = zeroed_st();
    st_result(&mut r, ST_OLLLC);
    r
}
extern "C" fn sfn_45(a0: u64, a1: StLLL, a2: f64, a3: StLLL) -> StLLL {
    enter();
    rec(a0);
    rec(a1.m0);
    rec(a1.m1);
    rec(a1.m2);
    rec_d(a2);
    rec(a3.m0);
    rec(a3.m1);
    rec(a3.m2);
    let mut r: StLLL = zeroed_st();
    st_result(&mut r, ST_OLLLC);
    r
}
extern "C" fn sfn_46(a0: StbBhHiu) -> StbBhHiu {
    enter();
    rec_s8(a0.m0);
    rec_u8(a0.m1);
    rec_s16(a0.m2);
    rec_u16(a0.m3);
    rec(u64::from(a0.m4 as u32));
    rec(a0.m5);
    let mut r: StbBhHiu = zeroed_st();
    st_result(&mut r, ST_OBBHHIUC);
    r
}
extern "C" fn sfn_47(a0: u64, a1: StbBhHiu, a2: f64, a3: StbBhHiu) -> StbBhHiu {
    enter();
    rec(a0);
    rec_s8(a1.m0);
    rec_u8(a1.m1);
    rec_s16(a1.m2);
    rec_u16(a1.m3);
    rec(u64::from(a1.m4 as u32));
    rec(a1.m5);
    rec_d(a2);
    rec_s8(a3.m0);
    rec_u8(a3.m1);
    rec_s16(a3.m2);
    rec_u16(a3.m3);
    rec(u64::from(a3.m4 as u32));
    rec(a3.m5);
    let mut r: StbBhHiu = zeroed_st();
    st_result(&mut r, ST_OBBHHIUC);
    r
}
extern "C" fn sfn_48(a0: Stpdi) -> Stpdi {
    enter();
    rec(a0.m0 as u64);
    rec_d(a0.m1);
    rec(u64::from(a0.m2 as u32));
    let mut r: Stpdi = zeroed_st();
    st_result(&mut r, ST_OPDIC);
    r
}
extern "C" fn sfn_49(a0: u64, a1: Stpdi, a2: f64, a3: Stpdi) -> Stpdi {
    enter();
    rec(a0);
    rec(a1.m0 as u64);
    rec_d(a1.m1);
    rec(u64::from(a1.m2 as u32));
    rec_d(a2);
    rec(a3.m0 as u64);
    rec_d(a3.m1);
    rec(u64::from(a3.m2 as u32));
    let mut r: Stpdi = zeroed_st();
    st_result(&mut r, ST_OPDIC);
    r
}
extern "C" fn sfn_50(a0: Stbd) -> Stbd {
    enter();
    rec_s8(a0.m0);
    rec_d(a0.m1);
    let mut r: Stbd = zeroed_st();
    st_result(&mut r, ST_OBDC);
    r
}
extern "C" fn sfn_51(a0: u64, a1: Stbd, a2: f64, a3: Stbd) -> Stbd {
    enter();
    rec(a0);
    rec_s8(a1.m0);
    rec_d(a1.m1);
    rec_d(a2);
    rec_s8(a3.m0);
    rec_d(a3.m1);
    let mut r: Stbd = zeroed_st();
    st_result(&mut r, ST_OBDC);
    r
}
extern "C" fn sfn_52(a0: Stbhb) -> Stbhb {
    enter();
    rec_s8(a0.m0);
    rec_s16(a0.m1);
    rec_s8(a0.m2);
    let mut r: Stbhb = zeroed_st();
    st_result(&mut r, ST_OBHBC);
    r
}
extern "C" fn sfn_53(a0: u64, a1: Stbhb, a2: f64, a3: Stbhb) -> Stbhb {
    enter();
    rec(a0);
    rec_s8(a1.m0);
    rec_s16(a1.m1);
    rec_s8(a1.m2);
    rec_d(a2);
    rec_s8(a3.m0);
    rec_s16(a3.m1);
    rec_s8(a3.m2);
    let mut r: Stbhb = zeroed_st();
    st_result(&mut r, ST_OBHBC);
    r
}
extern "C" fn sfn_54(a0: StLb) -> StLb {
    enter();
    rec(a0.m0);
    rec_s8(a0.m1);
    let mut r: StLb = zeroed_st();
    st_result(&mut r, ST_OLBC);
    r
}
extern "C" fn sfn_55(a0: u64, a1: StLb, a2: f64, a3: StLb) -> StLb {
    enter();
    rec(a0);
    rec(a1.m0);
    rec_s8(a1.m1);
    rec_d(a2);
    rec(a3.m0);
    rec_s8(a3.m1);
    let mut r: StLb = zeroed_st();
    st_result(&mut r, ST_OLBC);
    r
}
extern "C" fn sfn_56(a0: Stfd) -> Stfd {
    enter();
    rec_f(a0.m0);
    rec_d(a0.m1);
    let mut r: Stfd = zeroed_st();
    st_result(&mut r, ST_OFDC);
    r
}
extern "C" fn sfn_57(a0: u64, a1: Stfd, a2: f64, a3: Stfd) -> Stfd {
    enter();
    rec(a0);
    rec_f(a1.m0);
    rec_d(a1.m1);
    rec_d(a2);
    rec_f(a3.m0);
    rec_d(a3.m1);
    let mut r: Stfd = zeroed_st();
    st_result(&mut r, ST_OFDC);
    r
}
extern "C" fn sfn_58(a0: Stbf) -> Stbf {
    enter();
    rec_s8(a0.m0);
    rec_f(a0.m1);
    let mut r: Stbf = zeroed_st();
    st_result(&mut r, ST_OBFC);
    r
}
extern "C" fn sfn_59(a0: u64, a1: Stbf, a2: f64, a3: Stbf) -> Stbf {
    enter();
    rec(a0);
    rec_s8(a1.m0);
    rec_f(a1.m1);
    rec_d(a2);
    rec_s8(a3.m0);
    rec_f(a3.m1);
    let mut r: Stbf = zeroed_st();
    st_result(&mut r, ST_OBFC);
    r
}
extern "C" fn sfn_60(a0: Stfi) -> Stfi {
    enter();
    rec_f(a0.m0);
    rec(u64::from(a0.m1 as u32));
    let mut r: Stfi = zeroed_st();
    st_result(&mut r, ST_OFIC);
    r
}
extern "C" fn sfn_61(a0: u64, a1: Stfi, a2: f64, a3: Stfi) -> Stfi {
    enter();
    rec(a0);
    rec_f(a1.m0);
    rec(u64::from(a1.m1 as u32));
    rec_d(a2);
    rec_f(a3.m0);
    rec(u64::from(a3.m1 as u32));
    let mut r: Stfi = zeroed_st();
    st_result(&mut r, ST_OFIC);
    r
}
extern "C" fn sfn_62(a0: Stodbcb) -> Stodbcb {
    enter();
    rec_d(a0.m0.m0);
    rec_s8(a0.m0.m1);
    rec_s8(a0.m1);
    let mut r: Stodbcb = zeroed_st();
    st_result(&mut r, ST_OODBCBC);
    r
}
extern "C" fn sfn_63(a0: u64, a1: Stodbcb, a2: f64, a3: Stodbcb) -> Stodbcb {
    enter();
    rec(a0);
    rec_d(a1.m0.m0);
    rec_s8(a1.m0.m1);
    rec_s8(a1.m1);
    rec_d(a2);
    rec_d(a3.m0.m0);
    rec_s8(a3.m0.m1);
    rec_s8(a3.m1);
    let mut r: Stodbcb = zeroed_st();
    st_result(&mut r, ST_OODBCBC);
    r
}
extern "C" fn sfn_64(a0: Stobhci) -> Stobhci {
    enter();
    rec_s8(a0.m0.m0);
    rec_s16(a0.m0.m1);
    rec(u64::from(a0.m1 as u32));
    let mut r: Stobhci = zeroed_st();
    st_result(&mut r, ST_OOBHCIC);
    r
}
extern "C" fn sfn_65(a0: u64, a1: Stobhci, a2: f64, a3: Stobhci) -> Stobhci {
    enter();
    rec(a0);
    rec_s8(a1.m0.m0);
    rec_s16(a1.m0.m1);
    rec(u64::from(a1.m1 as u32));
    rec_d(a2);
    rec_s8(a3.m0.m0);
    rec_s16(a3.m0.m1);
    rec(u64::from(a3.m1 as u32));
    let mut r: Stobhci = zeroed_st();
    st_result(&mut r, ST_OOBHCIC);
    r
}
extern "C" fn sfn_66(a0: StBBB) -> StBBB {
    enter();
    rec_u8(a0.m0);
    rec_u8(a0.m1);
    rec_u8(a0.m2);
    let mut r: StBBB = zeroed_st();
    st_result(&mut r, ST_OBBBC);
    r
}
extern "C" fn sfn_67(a0: u64, a1: StBBB, a2: f64, a3: StBBB) -> StBBB {
    enter();
    rec(a0);
    rec_u8(a1.m0);
    rec_u8(a1.m1);
    rec_u8(a1.m2);
    rec_d(a2);
    rec_u8(a3.m0);
    rec_u8(a3.m1);
    rec_u8(a3.m2);
    let mut r: StBBB = zeroed_st();
    st_result(&mut r, ST_OBBBC);
    r
}
extern "C" fn sfn_68(a0: Stoffcoddc) -> Stoffcoddc {
    enter();
    rec_f(a0.m0.m0);
    rec_f(a0.m0.m1);
    rec_d(a0.m1.m0);
    rec_d(a0.m1.m1);
    let mut r: Stoffcoddc = zeroed_st();
    st_result(&mut r, ST_OOFFCODDCC);
    r
}
extern "C" fn sfn_69(a0: u64, a1: Stoffcoddc, a2: f64, a3: Stoffcoddc) -> Stoffcoddc {
    enter();
    rec(a0);
    rec_f(a1.m0.m0);
    rec_f(a1.m0.m1);
    rec_d(a1.m1.m0);
    rec_d(a1.m1.m1);
    rec_d(a2);
    rec_f(a3.m0.m0);
    rec_f(a3.m0.m1);
    rec_d(a3.m1.m0);
    rec_d(a3.m1.m1);
    let mut r: Stoffcoddc = zeroed_st();
    st_result(&mut r, ST_OOFFCODDCC);
    r
}
extern "C" fn sfn_70(a0: Stdddddd) -> Stdddddd {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    rec_d(a0.m3);
    rec_d(a0.m4);
    rec_d(a0.m5);
    let mut r: Stdddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDDC);
    r
}
extern "C" fn sfn_71(a0: u64, a1: Stdddddd, a2: f64, a3: Stdddddd) -> Stdddddd {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a1.m2);
    rec_d(a1.m3);
    rec_d(a1.m4);
    rec_d(a1.m5);
    rec_d(a2);
    rec_d(a3.m0);
    rec_d(a3.m1);
    rec_d(a3.m2);
    rec_d(a3.m3);
    rec_d(a3.m4);
    rec_d(a3.m5);
    let mut r: Stdddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDDC);
    r
}
extern "C" fn sfn_72(a0: Stdddddddddddddddd) -> Stdddddddddddddddd {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    rec_d(a0.m3);
    rec_d(a0.m4);
    rec_d(a0.m5);
    rec_d(a0.m6);
    rec_d(a0.m7);
    rec_d(a0.m8);
    rec_d(a0.m9);
    rec_d(a0.m10);
    rec_d(a0.m11);
    rec_d(a0.m12);
    rec_d(a0.m13);
    rec_d(a0.m14);
    rec_d(a0.m15);
    let mut r: Stdddddddddddddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDDDDDDDDDDDDC);
    r
}
extern "C" fn sfn_73(a0: u64, a1: Stdddddddddddddddd, a2: f64, a3: Stdddddddddddddddd) -> Stdddddddddddddddd {
    enter();
    rec(a0);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a1.m2);
    rec_d(a1.m3);
    rec_d(a1.m4);
    rec_d(a1.m5);
    rec_d(a1.m6);
    rec_d(a1.m7);
    rec_d(a1.m8);
    rec_d(a1.m9);
    rec_d(a1.m10);
    rec_d(a1.m11);
    rec_d(a1.m12);
    rec_d(a1.m13);
    rec_d(a1.m14);
    rec_d(a1.m15);
    rec_d(a2);
    rec_d(a3.m0);
    rec_d(a3.m1);
    rec_d(a3.m2);
    rec_d(a3.m3);
    rec_d(a3.m4);
    rec_d(a3.m5);
    rec_d(a3.m6);
    rec_d(a3.m7);
    rec_d(a3.m8);
    rec_d(a3.m9);
    rec_d(a3.m10);
    rec_d(a3.m11);
    rec_d(a3.m12);
    rec_d(a3.m13);
    rec_d(a3.m14);
    rec_d(a3.m15);
    let mut r: Stdddddddddddddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDDDDDDDDDDDDC);
    r
}
extern "C" fn sfn_74(a0: Stofcofc) -> Stofcofc {
    enter();
    rec_f(a0.m0.m0);
    rec_f(a0.m1.m0);
    let mut r: Stofcofc = zeroed_st();
    st_result(&mut r, ST_OOFCOFCC);
    r
}
extern "C" fn sfn_75(a0: u64, a1: Stofcofc, a2: f64, a3: Stofcofc) -> Stofcofc {
    enter();
    rec(a0);
    rec_f(a1.m0.m0);
    rec_f(a1.m1.m0);
    rec_d(a2);
    rec_f(a3.m0.m0);
    rec_f(a3.m1.m0);
    let mut r: Stofcofc = zeroed_st();
    st_result(&mut r, ST_OOFCOFCC);
    r
}
extern "C" fn sfn_76(a0: Stoodcc) -> Stoodcc {
    enter();
    rec_d(a0.m0.m0.m0);
    let mut r: Stoodcc = zeroed_st();
    st_result(&mut r, ST_OOODCCC);
    r
}
extern "C" fn sfn_77(a0: u64, a1: Stoodcc, a2: f64, a3: Stoodcc) -> Stoodcc {
    enter();
    rec(a0);
    rec_d(a1.m0.m0.m0);
    rec_d(a2);
    rec_d(a3.m0.m0.m0);
    let mut r: Stoodcc = zeroed_st();
    st_result(&mut r, ST_OOODCCC);
    r
}
extern "C" fn sfn_78(a0: StHu) -> StHu {
    enter();
    rec_u16(a0.m0);
    rec(a0.m1);
    let mut r: StHu = zeroed_st();
    st_result(&mut r, ST_OHUC);
    r
}
extern "C" fn sfn_79(a0: u64, a1: StHu, a2: f64, a3: StHu) -> StHu {
    enter();
    rec(a0);
    rec_u16(a1.m0);
    rec(a1.m1);
    rec_d(a2);
    rec_u16(a3.m0);
    rec(a3.m1);
    let mut r: StHu = zeroed_st();
    st_result(&mut r, ST_OHUC);
    r
}
extern "C" fn sfn_80(a0: StlH) -> StlH {
    enter();
    rec(a0.m0 as u64);
    rec_u16(a0.m1);
    let mut r: StlH = zeroed_st();
    st_result(&mut r, ST_OLHC);
    r
}
extern "C" fn sfn_81(a0: u64, a1: StlH, a2: f64, a3: StlH) -> StlH {
    enter();
    rec(a0);
    rec(a1.m0 as u64);
    rec_u16(a1.m1);
    rec_d(a2);
    rec(a3.m0 as u64);
    rec_u16(a3.m1);
    let mut r: StlH = zeroed_st();
    st_result(&mut r, ST_OLHC);
    r
}
extern "C" fn sfn_82(a0: Stoffcf) -> Stoffcf {
    enter();
    rec_f(a0.m0.m0);
    rec_f(a0.m0.m1);
    rec_f(a0.m1);
    let mut r: Stoffcf = zeroed_st();
    st_result(&mut r, ST_OOFFCFC);
    r
}
extern "C" fn sfn_83(a0: u64, a1: Stoffcf, a2: f64, a3: Stoffcf) -> Stoffcf {
    enter();
    rec(a0);
    rec_f(a1.m0.m0);
    rec_f(a1.m0.m1);
    rec_f(a1.m1);
    rec_d(a2);
    rec_f(a3.m0.m0);
    rec_f(a3.m0.m1);
    rec_f(a3.m1);
    let mut r: Stoffcf = zeroed_st();
    st_result(&mut r, ST_OOFFCFC);
    r
}
extern "C" fn sfn_84(a0: Sthb) -> Sthb {
    enter();
    rec_s16(a0.m0);
    rec_s8(a0.m1);
    let mut r: Sthb = zeroed_st();
    st_result(&mut r, ST_OHBC);
    r
}
extern "C" fn sfn_85(a0: u64, a1: Sthb, a2: f64, a3: Sthb) -> Sthb {
    enter();
    rec(a0);
    rec_s16(a1.m0);
    rec_s8(a1.m1);
    rec_d(a2);
    rec_s16(a3.m0);
    rec_s8(a3.m1);
    let mut r: Sthb = zeroed_st();
    st_result(&mut r, ST_OHBC);
    r
}
extern "C" fn sfn_86(a0: Stub) -> Stub {
    enter();
    rec(a0.m0);
    rec_s8(a0.m1);
    let mut r: Stub = zeroed_st();
    st_result(&mut r, ST_OUBC);
    r
}
extern "C" fn sfn_87(a0: u64, a1: Stub, a2: f64, a3: Stub) -> Stub {
    enter();
    rec(a0);
    rec(a1.m0);
    rec_s8(a1.m1);
    rec_d(a2);
    rec(a3.m0);
    rec_s8(a3.m1);
    let mut r: Stub = zeroed_st();
    st_result(&mut r, ST_OUBC);
    r
}
extern "C" fn sfn_88(a0: Stbodcbodcbodcbodcbodcbodcbodcbodc) -> Stbodcbodcbodcbodcbodcbodcbodcbodc {
    enter();
    rec_s8(a0.m0);
    rec_d(a0.m1.m0);
    rec_s8(a0.m2);
    rec_d(a0.m3.m0);
    rec_s8(a0.m4);
    rec_d(a0.m5.m0);
    rec_s8(a0.m6);
    rec_d(a0.m7.m0);
    rec_s8(a0.m8);
    rec_d(a0.m9.m0);
    rec_s8(a0.m10);
    rec_d(a0.m11.m0);
    rec_s8(a0.m12);
    rec_d(a0.m13.m0);
    rec_s8(a0.m14);
    rec_d(a0.m15.m0);
    let mut r: Stbodcbodcbodcbodcbodcbodcbodcbodc = zeroed_st();
    st_result(&mut r, ST_OBODCBODCBODCBODCBODCBODCBODCBODCC);
    r
}
extern "C" fn sfn_89(
    a0: u64,
    a1: Stbodcbodcbodcbodcbodcbodcbodcbodc,
    a2: f64,
    a3: Stbodcbodcbodcbodcbodcbodcbodcbodc,
) -> Stbodcbodcbodcbodcbodcbodcbodcbodc {
    enter();
    rec(a0);
    rec_s8(a1.m0);
    rec_d(a1.m1.m0);
    rec_s8(a1.m2);
    rec_d(a1.m3.m0);
    rec_s8(a1.m4);
    rec_d(a1.m5.m0);
    rec_s8(a1.m6);
    rec_d(a1.m7.m0);
    rec_s8(a1.m8);
    rec_d(a1.m9.m0);
    rec_s8(a1.m10);
    rec_d(a1.m11.m0);
    rec_s8(a1.m12);
    rec_d(a1.m13.m0);
    rec_s8(a1.m14);
    rec_d(a1.m15.m0);
    rec_d(a2);
    rec_s8(a3.m0);
    rec_d(a3.m1.m0);
    rec_s8(a3.m2);
    rec_d(a3.m3.m0);
    rec_s8(a3.m4);
    rec_d(a3.m5.m0);
    rec_s8(a3.m6);
    rec_d(a3.m7.m0);
    rec_s8(a3.m8);
    rec_d(a3.m9.m0);
    rec_s8(a3.m10);
    rec_d(a3.m11.m0);
    rec_s8(a3.m12);
    rec_d(a3.m13.m0);
    rec_s8(a3.m14);
    rec_d(a3.m15.m0);
    let mut r: Stbodcbodcbodcbodcbodcbodcbodcbodc = zeroed_st();
    st_result(&mut r, ST_OBODCBODCBODCBODCBODCBODCBODCBODCC);
    r
}
extern "C" fn sfn_90(a0: Stooooooodccccccc) -> Stooooooodccccccc {
    enter();
    rec_d(a0.m0.m0.m0.m0.m0.m0.m0.m0);
    let mut r: Stooooooodccccccc = zeroed_st();
    st_result(&mut r, ST_OOOOOOOODCCCCCCCC);
    r
}
extern "C" fn sfn_91(a0: u64, a1: Stooooooodccccccc, a2: f64, a3: Stooooooodccccccc) -> Stooooooodccccccc {
    enter();
    rec(a0);
    rec_d(a1.m0.m0.m0.m0.m0.m0.m0.m0);
    rec_d(a2);
    rec_d(a3.m0.m0.m0.m0.m0.m0.m0.m0);
    let mut r: Stooooooodccccccc = zeroed_st();
    st_result(&mut r, ST_OOOOOOOODCCCCCCCC);
    r
}
extern "C" fn sfn_92(a0: Stodbcodbcb) -> Stodbcodbcb {
    enter();
    rec_d(a0.m0.m0);
    rec_s8(a0.m0.m1);
    rec_d(a0.m1.m0);
    rec_s8(a0.m1.m1);
    rec_s8(a0.m2);
    let mut r: Stodbcodbcb = zeroed_st();
    st_result(&mut r, ST_OODBCODBCBC);
    r
}
extern "C" fn sfn_93(a0: u64, a1: Stodbcodbcb, a2: f64, a3: Stodbcodbcb) -> Stodbcodbcb {
    enter();
    rec(a0);
    rec_d(a1.m0.m0);
    rec_s8(a1.m0.m1);
    rec_d(a1.m1.m0);
    rec_s8(a1.m1.m1);
    rec_s8(a1.m2);
    rec_d(a2);
    rec_d(a3.m0.m0);
    rec_s8(a3.m0.m1);
    rec_d(a3.m1.m0);
    rec_s8(a3.m1.m1);
    rec_s8(a3.m2);
    let mut r: Stodbcodbcb = zeroed_st();
    st_result(&mut r, ST_OODBCODBCBC);
    r
}
extern "C" fn sfn_94(a0: StobhbcoLbc) -> StobhbcoLbc {
    enter();
    rec_s8(a0.m0.m0);
    rec_s16(a0.m0.m1);
    rec_s8(a0.m0.m2);
    rec(a0.m1.m0);
    rec_s8(a0.m1.m1);
    let mut r: StobhbcoLbc = zeroed_st();
    st_result(&mut r, ST_OOBHBCOLBCC);
    r
}
extern "C" fn sfn_95(a0: u64, a1: StobhbcoLbc, a2: f64, a3: StobhbcoLbc) -> StobhbcoLbc {
    enter();
    rec(a0);
    rec_s8(a1.m0.m0);
    rec_s16(a1.m0.m1);
    rec_s8(a1.m0.m2);
    rec(a1.m1.m0);
    rec_s8(a1.m1.m1);
    rec_d(a2);
    rec_s8(a3.m0.m0);
    rec_s16(a3.m0.m1);
    rec_s8(a3.m0.m2);
    rec(a3.m1.m0);
    rec_s8(a3.m1.m1);
    let mut r: StobhbcoLbc = zeroed_st();
    st_result(&mut r, ST_OOBHBCOLBCC);
    r
}
extern "C" fn sfn_96(a0: StuLb) -> StuLb {
    enter();
    rec(a0.m0);
    rec(a0.m1);
    rec_s8(a0.m2);
    let mut r: StuLb = zeroed_st();
    st_result(&mut r, ST_OULBC);
    r
}
extern "C" fn sfn_97(a0: u64, a1: StuLb, a2: f64, a3: StuLb) -> StuLb {
    enter();
    rec(a0);
    rec(a1.m0);
    rec(a1.m1);
    rec_s8(a1.m2);
    rec_d(a2);
    rec(a3.m0);
    rec(a3.m1);
    rec_s8(a3.m2);
    let mut r: StuLb = zeroed_st();
    st_result(&mut r, ST_OULBC);
    r
}
extern "C" fn sfn_98(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: StLL, a6: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5.m0);
    rec(a5.m1);
    rec(a6);
    RES_LU
}
extern "C" fn sfn_99(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: StLL, a7: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6.m0);
    rec(a6.m1);
    rec(a7);
    RES_LU
}
extern "C" fn sfn_100(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: StLL, a8: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7.m0);
    rec(a7.m1);
    rec(a8);
    RES_LU
}
extern "C" fn sfn_101(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: StiL, a8: i32) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(u64::from(a7.m0 as u32));
    rec(a7.m1);
    rec(u64::from(a8 as u32));
    RES_LU
}
extern "C" fn sfn_102(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64, a6: f64, a7: Stdd, a8: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7.m0);
    rec_d(a7.m1);
    rec_d(a8);
    res_d()
}
extern "C" fn sfn_103(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64, a6: Stdd, a7: f64) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6.m0);
    rec_d(a6.m1);
    rec_d(a7);
    res_d()
}
extern "C" fn sfn_104(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64, a6: Stfff, a7: f32) -> f32 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_f(a6.m0);
    rec_f(a6.m1);
    rec_f(a6.m2);
    rec_f(a7);
    res_f()
}
extern "C" fn sfn_105(a0: f64, a1: f64, a2: f64, a3: f64, a4: f64, a5: f64, a6: f64, a7: Stfff, a8: f32) -> f32 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_f(a7.m0);
    rec_f(a7.m1);
    rec_f(a7.m2);
    rec_f(a8);
    res_f()
}
extern "C" fn sfn_106(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: StdL, a6: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec_d(a5.m0);
    rec(a5.m1);
    rec(a6);
    RES_LU
}
extern "C" fn sfn_107(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: StdL, a7: f64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec_d(a6.m0);
    rec(a6.m1);
    rec_d(a7);
    RES_LU
}
extern "C" fn sfn_108(
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    a4: f64,
    a5: f64,
    a6: f64,
    a7: f64,
    a8: StdL,
    a9: u64,
) -> u64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec_d(a8.m0);
    rec(a8.m1);
    rec(a9);
    RES_LU
}
extern "C" fn sfn_109(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: StB,
    a9: Sth,
    a10: Sti,
    a11: StB,
    a12: i8,
    a13: Stbhb,
    a14: Stfi,
    a15: StBBB,
) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec_u8(a8.m0);
    rec_s16(a9.m0);
    rec(u64::from(a10.m0 as u32));
    rec_u8(a11.m0);
    rec_s8(a12);
    rec_s8(a13.m0);
    rec_s16(a13.m1);
    rec_s8(a13.m2);
    rec_f(a14.m0);
    rec(u64::from(a14.m1 as u32));
    rec_u8(a15.m0);
    rec_u8(a15.m1);
    rec_u8(a15.m2);
    RES_LU
}
extern "C" fn sfn_110(
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    a4: f64,
    a5: f64,
    a6: f64,
    a7: f64,
    a8: Stff,
    a9: Stf,
    a10: Stdd,
    a11: f32,
    a12: Stfff,
    a13: i8,
    a14: Std,
) -> u64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec_f(a8.m0);
    rec_f(a8.m1);
    rec_f(a9.m0);
    rec_d(a10.m0);
    rec_d(a10.m1);
    rec_f(a11);
    rec_f(a12.m0);
    rec_f(a12.m1);
    rec_f(a12.m2);
    rec_s8(a13);
    rec_d(a14.m0);
    RES_LU
}
extern "C" fn sfn_111(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: i32,
    a9: StLi,
    a10: i8,
    a11: Stfff,
    a12: i8,
    a13: Stdf,
) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec(u64::from(a8 as u32));
    rec(a9.m0);
    rec(u64::from(a9.m1 as u32));
    rec_s8(a10);
    rec_f(a11.m0);
    rec_f(a11.m1);
    rec_f(a11.m2);
    rec_s8(a12);
    rec_d(a13.m0);
    rec_f(a13.m1);
    RES_LU
}
extern "C" fn sfn_112(
    a0: StLL,
    a1: StLL,
    a2: StLL,
    a3: StLL,
    a4: Stdddd,
    a5: Stdddd,
    a6: i8,
    a7: Stff,
    a8: i8,
    a9: Stdd,
    a10: f32,
) -> u64 {
    enter();
    rec(a0.m0);
    rec(a0.m1);
    rec(a1.m0);
    rec(a1.m1);
    rec(a2.m0);
    rec(a2.m1);
    rec(a3.m0);
    rec(a3.m1);
    rec_d(a4.m0);
    rec_d(a4.m1);
    rec_d(a4.m2);
    rec_d(a4.m3);
    rec_d(a5.m0);
    rec_d(a5.m1);
    rec_d(a5.m2);
    rec_d(a5.m3);
    rec_s8(a6);
    rec_f(a7.m0);
    rec_f(a7.m1);
    rec_s8(a8);
    rec_d(a9.m0);
    rec_d(a9.m1);
    rec_f(a10);
    RES_LU
}
extern "C" fn sfn_113(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: StLLL, a8: u64) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7.m0);
    rec(a7.m1);
    rec(a7.m2);
    rec(a8);
    RES_LU
}
extern "C" fn sfn_114(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: i8,
    a9: StLLL,
    a10: i8,
) -> u64 {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec_s8(a8);
    rec(a9.m0);
    rec(a9.m1);
    rec(a9.m2);
    rec_s8(a10);
    RES_LU
}
extern "C" fn sfn_115(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> StLLL {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    let mut r: StLLL = zeroed_st();
    st_result(&mut r, ST_OLLLC);
    r
}
extern "C" fn sfn_116(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64, a8: StLLL) -> StLLL {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec(a7);
    rec(a8.m0);
    rec(a8.m1);
    rec(a8.m2);
    let mut r: StLLL = zeroed_st();
    st_result(&mut r, ST_OLLLC);
    r
}
extern "C" fn sfn_117(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: StLL) -> StLL {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6.m0);
    rec(a6.m1);
    let mut r: StLL = zeroed_st();
    st_result(&mut r, ST_OLLC);
    r
}
extern "C" fn sfn_118(a0: Stoddcoddc, a1: Stoddcoddc, a2: f64) -> Stoddcoddc {
    enter();
    rec_d(a0.m0.m0);
    rec_d(a0.m0.m1);
    rec_d(a0.m1.m0);
    rec_d(a0.m1.m1);
    rec_d(a1.m0.m0);
    rec_d(a1.m0.m1);
    rec_d(a1.m1.m0);
    rec_d(a1.m1.m1);
    rec_d(a2);
    let mut r: Stoddcoddc = zeroed_st();
    st_result(&mut r, ST_OODDCODDCC);
    r
}
extern "C" fn sfn_119(a0: Stddddd, a1: u64) -> Stddddd {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    rec_d(a0.m3);
    rec_d(a0.m4);
    rec(a1);
    let mut r: Stddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDC);
    r
}
extern "C" fn sfn_120(a0: *mut c_void, a1: *mut c_void, a2: Stoddcoddc, a3: *mut c_void) -> Stoddcoddc {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    rec_d(a2.m0.m0);
    rec_d(a2.m0.m1);
    rec_d(a2.m1.m0);
    rec_d(a2.m1.m1);
    rec(a3 as u64);
    let mut r: Stoddcoddc = zeroed_st();
    st_result(&mut r, ST_OODDCODDCC);
    r
}
extern "C" fn sfn_121(a0: *mut c_void, a1: *mut c_void, a2: *mut c_void, a3: u64, a4: StLL) -> StLL {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    rec(a2 as u64);
    rec(a3);
    rec(a4.m0);
    rec(a4.m1);
    let mut r: StLL = zeroed_st();
    st_result(&mut r, ST_OLLC);
    r
}
extern "C" fn sfn_122(a0: *mut c_void, a1: *mut c_void, a2: Stdd, a3: *mut c_void) -> Stdd {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    rec_d(a2.m0);
    rec_d(a2.m1);
    rec(a3 as u64);
    let mut r: Stdd = zeroed_st();
    st_result(&mut r, ST_ODDC);
    r
}
extern "C" fn sfn_123(a0: *mut c_void, a1: *mut c_void, a2: Stoddcoddc) {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    rec_d(a2.m0.m0);
    rec_d(a2.m0.m1);
    rec_d(a2.m1.m0);
    rec_d(a2.m1.m1);
}
extern "C" fn sfn_124(a0: *mut c_void, a1: *mut c_void) -> Stdddddd {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    let mut r: Stdddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDDC);
    r
}
extern "C" fn sfn_125(a0: *mut c_void, a1: *mut c_void) -> Stdddd {
    enter();
    rec(a0 as u64);
    rec(a1 as u64);
    let mut r: Stdddd = zeroed_st();
    st_result(&mut r, ST_ODDDDC);
    r
}
extern "C" fn sfn_126(
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    a4: f64,
    a5: f64,
    a6: f64,
    a7: f64,
    a8: Std,
    a9: Stf,
    a10: Stff,
) -> f64 {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec_d(a8.m0);
    rec_f(a9.m0);
    rec_f(a10.m0);
    rec_f(a10.m1);
    res_d()
}
extern "C" fn sfn_127(a0: f32, a1: f32, a2: f32, a3: f32, a4: f32, a5: f32, a6: Stfff, a7: f32) -> Stff {
    enter();
    rec_f(a0);
    rec_f(a1);
    rec_f(a2);
    rec_f(a3);
    rec_f(a4);
    rec_f(a5);
    rec_f(a6.m0);
    rec_f(a6.m1);
    rec_f(a6.m2);
    rec_f(a7);
    let mut r: Stff = zeroed_st();
    st_result(&mut r, ST_OFFC);
    r
}
extern "C" fn sfn_128(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: Stfi, a7: Stfi) -> Stfi {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec_f(a6.m0);
    rec(u64::from(a6.m1 as u32));
    rec_f(a7.m0);
    rec(u64::from(a7.m1 as u32));
    let mut r: Stfi = zeroed_st();
    st_result(&mut r, ST_OFIC);
    r
}
extern "C" fn sfn_129(a0: i8, a1: Stbf, a2: Stfd) -> Stbf {
    enter();
    rec_s8(a0);
    rec_s8(a1.m0);
    rec_f(a1.m1);
    rec_f(a2.m0);
    rec_d(a2.m1);
    let mut r: Stbf = zeroed_st();
    st_result(&mut r, ST_OBFC);
    r
}
extern "C" fn sfn_130(
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    a4: f64,
    a5: f64,
    a6: f64,
    a7: f64,
    a8: StLd,
    a9: StdL,
    a10: u64,
) -> StLd {
    enter();
    rec_d(a0);
    rec_d(a1);
    rec_d(a2);
    rec_d(a3);
    rec_d(a4);
    rec_d(a5);
    rec_d(a6);
    rec_d(a7);
    rec(a8.m0);
    rec_d(a8.m1);
    rec_d(a9.m0);
    rec(a9.m1);
    rec(a10);
    let mut r: StLd = zeroed_st();
    st_result(&mut r, ST_OLDC);
    r
}
extern "C" fn sfn_131(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: StdL, a7: StLd, a8: f64) -> StdL {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec_d(a6.m0);
    rec(a6.m1);
    rec(a7.m0);
    rec_d(a7.m1);
    rec_d(a8);
    let mut r: StdL = zeroed_st();
    st_result(&mut r, ST_ODLC);
    r
}
extern "C" fn sfn_132(a0: Stdf, a1: Stdf, a2: Stdf, a3: Stdf, a4: Stdf) -> Stdf {
    enter();
    rec_d(a0.m0);
    rec_f(a0.m1);
    rec_d(a1.m0);
    rec_f(a1.m1);
    rec_d(a2.m0);
    rec_f(a2.m1);
    rec_d(a3.m0);
    rec_f(a3.m1);
    rec_d(a4.m0);
    rec_f(a4.m1);
    let mut r: Stdf = zeroed_st();
    st_result(&mut r, ST_ODFC);
    r
}
extern "C" fn sfn_133(a0: i8, a1: u8, a2: i16, a3: u16, a4: StB, a5: Sth, a6: Stbhb, a7: i32, a8: u32) -> StB {
    enter();
    rec_s8(a0);
    rec_u8(a1);
    rec_s16(a2);
    rec_u16(a3);
    rec_u8(a4.m0);
    rec_s16(a5.m0);
    rec_s8(a6.m0);
    rec_s16(a6.m1);
    rec_s8(a6.m2);
    rec(u64::from(a7 as u32));
    rec(a8 as u64);
    let mut r: StB = zeroed_st();
    st_result(&mut r, ST_OBC);
    r
}
extern "C" fn sfn_134(a0: Stdddddddddddddddd, a1: Stdddddddddddddddd) -> Stdddddddddddddddd {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    rec_d(a0.m3);
    rec_d(a0.m4);
    rec_d(a0.m5);
    rec_d(a0.m6);
    rec_d(a0.m7);
    rec_d(a0.m8);
    rec_d(a0.m9);
    rec_d(a0.m10);
    rec_d(a0.m11);
    rec_d(a0.m12);
    rec_d(a0.m13);
    rec_d(a0.m14);
    rec_d(a0.m15);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a1.m2);
    rec_d(a1.m3);
    rec_d(a1.m4);
    rec_d(a1.m5);
    rec_d(a1.m6);
    rec_d(a1.m7);
    rec_d(a1.m8);
    rec_d(a1.m9);
    rec_d(a1.m10);
    rec_d(a1.m11);
    rec_d(a1.m12);
    rec_d(a1.m13);
    rec_d(a1.m14);
    rec_d(a1.m15);
    let mut r: Stdddddddddddddddd = zeroed_st();
    st_result(&mut r, ST_ODDDDDDDDDDDDDDDDC);
    r
}
extern "C" fn sfn_135(a0: Stdddd, a1: Stdddd, a2: f64, a3: Std) -> f64 {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    rec_d(a0.m3);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a1.m2);
    rec_d(a1.m3);
    rec_d(a2);
    rec_d(a3.m0);
    res_d()
}
extern "C" fn sfn_136(a0: Stddd, a1: Stddd, a2: Stdd, a3: f64) -> f64 {
    enter();
    rec_d(a0.m0);
    rec_d(a0.m1);
    rec_d(a0.m2);
    rec_d(a1.m0);
    rec_d(a1.m1);
    rec_d(a1.m2);
    rec_d(a2.m0);
    rec_d(a2.m1);
    rec_d(a3);
    res_d()
}
extern "C" fn sfn_137(a0: Stffff, a1: Stffff, a2: Stf, a3: f32) -> f32 {
    enter();
    rec_f(a0.m0);
    rec_f(a0.m1);
    rec_f(a0.m2);
    rec_f(a0.m3);
    rec_f(a1.m0);
    rec_f(a1.m1);
    rec_f(a1.m2);
    rec_f(a1.m3);
    rec_f(a2.m0);
    rec_f(a3);
    res_f()
}
extern "C" fn sfn_138(a0: *mut c_void, a1: Stpdi, a2: *mut c_void, a3: Stp) -> Stpdi {
    enter();
    rec(a0 as u64);
    rec(a1.m0 as u64);
    rec_d(a1.m1);
    rec(u64::from(a1.m2 as u32));
    rec(a2 as u64);
    rec(a3.m0 as u64);
    let mut r: Stpdi = zeroed_st();
    st_result(&mut r, ST_OPDIC);
    r
}
extern "C" fn sfn_139(
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: Stodbcb,
    a8: Stodbcb,
) -> Stodbcb {
    enter();
    rec(a0);
    rec(a1);
    rec(a2);
    rec(a3);
    rec(a4);
    rec(a5);
    rec(a6);
    rec_d(a7.m0.m0);
    rec_s8(a7.m0.m1);
    rec_s8(a7.m1);
    rec_d(a8.m0.m0);
    rec_s8(a8.m0.m1);
    rec_s8(a8.m1);
    let mut r: Stodbcb = zeroed_st();
    st_result(&mut r, ST_OODBCBC);
    r
}
extern "C" fn sfn_140(
    a0: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    a4: f32,
    a5: f32,
    a6: f32,
    a7: f32,
    a8: f32,
    a9: StHu,
    a10: Sthb,
    a11: i16,
) -> u16 {
    enter();
    rec_f(a0);
    rec_f(a1);
    rec_f(a2);
    rec_f(a3);
    rec_f(a4);
    rec_f(a5);
    rec_f(a6);
    rec_f(a7);
    rec_f(a8);
    rec_u16(a9.m0);
    rec(a9.m1);
    rec_s16(a10.m0);
    rec_s8(a10.m1);
    rec_s16(a11);
    RES_U16
}
fn cases() -> [Case; 77] {
    [
        case("L()", fn_L0 as *const (), false, false),
        case("L(L)", fn_L1 as *const (), false, false),
        case("L(LL)", fn_L2 as *const (), false, false),
        case("L(LLL)", fn_L3 as *const (), false, false),
        case("L(LLLL)", fn_L4 as *const (), false, false),
        case("L(LLLLL)", fn_L5 as *const (), false, false),
        case("L(LLLLLL)", fn_L6 as *const (), false, false),
        case("L(LLLLLLL)", fn_L7 as *const (), false, false),
        case("L(LLLLLLLL)", fn_L8 as *const (), false, false),
        case("L(LLLLLLLLL)", fn_L9 as *const (), false, false),
        case("L(LLLLLLLLLL)", fn_L10 as *const (), false, false),
        case("L(LLLLLLLLLLL)", fn_L11 as *const (), false, false),
        case("L(LLLLLLLLLLLL)", fn_L12 as *const (), false, false),
        case("d()", fn_D0 as *const (), false, false),
        case("d(d)", fn_D1 as *const (), false, false),
        case("d(dd)", fn_D2 as *const (), false, false),
        case("d(ddd)", fn_D3 as *const (), false, false),
        case("d(dddd)", fn_D4 as *const (), false, false),
        case("d(ddddd)", fn_D5 as *const (), false, false),
        case("d(dddddd)", fn_D6 as *const (), false, false),
        case("d(ddddddd)", fn_D7 as *const (), false, false),
        case("d(dddddddd)", fn_D8 as *const (), false, false),
        case("d(ddddddddd)", fn_D9 as *const (), false, false),
        case("d(dddddddddd)", fn_D10 as *const (), false, false),
        case("d(dddddddd)", fn_D8 as *const (), true, false),
        case("d(dddddddddd)", fn_D10 as *const (), true, false),
        case("l(llllllll)", fn_l8 as *const (), false, false),
        case("i(iiiiiiiiiiii)", fn_i12 as *const (), false, false),
        case("u(uuuuuuuu)", fn_u8 as *const (), false, false),
        case("l(LLLLLLLLiiL)", fn_mixw as *const (), false, false),
        case("f(ffffffff)", fn_F8 as *const (), false, false),
        case("f(ffffffff)", fn_F8 as *const (), true, false),
        case("f(ffffffffffff)", fn_F12 as *const (), false, false),
        case("f(fdfdfdfdfdfd)", fn_FD12 as *const (), false, false),
        case("f(fdfdfdfdfdfd)", fn_FD12 as *const (), true, false),
        case("d(ffffffffdd)", fn_F8D2 as *const (), false, false),
        case("L(LdLdLdLdLdLd)", fn_ALT12 as *const (), false, false),
        case("L(LLLLLLLLdd)", fn_I8D2 as *const (), false, false),
        case("d(LLdddddddddd)", fn_I2D10 as *const (), false, false),
        case("L(ddddLLLLLLLL)", fn_D4I8 as *const (), false, false),
        case("L(LLLLLLLLdddd)", fn_I8D4 as *const (), false, false),
        case("L(ddddddddLLLLLLLL)", fn_D8I8 as *const (), false, false),
        case("l(LdLdLdLdLdLdLddd)", fn_7I9D as *const (), false, false),
        case("l(LdLdLdLdLdLdLddd)", fn_7I9D as *const (), true, false),
        case("d(ddddddddifi)", fn_D8IFI as *const (), false, false),
        case("v(ffffffffffii)", fn_F10I2 as *const (), false, false),
        case("b(b)", fn_b1 as *const (), false, false),
        case("b(b)", fn_b1 as *const (), true, false),
        case("B(B)", fn_B1 as *const (), false, false),
        case("B(B)", fn_B1 as *const (), true, false),
        case("h(h)", fn_h1 as *const (), false, false),
        case("h(h)", fn_h1 as *const (), true, false),
        case("H(H)", fn_H1 as *const (), false, false),
        case("H(H)", fn_H1 as *const (), true, false),
        case("B(bBhH)", fn_B4 as *const (), false, false),
        case("B(bBhH)", fn_B4 as *const (), true, false),
        case("L(bBhHbBhH)", fn_bBhH8 as *const (), false, false),
        case("L(bBhHbBhH)", fn_bBhH8 as *const (), true, false),
        case("l(iiiiiiiibhBHi)", fn_i8bhBHi as *const (), false, false),
        case("l(iiiiiiiibhBHi)", fn_i8bhBHi as *const (), true, false),
        case("h(bhBHbhBHbhBHbhBH)", fn_n16 as *const (), false, false),
        case("h(bhBHbhBHbhBHbhBH)", fn_n16 as *const (), true, false),
        case("L(LLLLLLLLbiBlhL)", fn_align as *const (), false, false),
        case("L(LLLLLLLLbiBlhL)", fn_align as *const (), true, false),
        case("d(bdBdhfHf)", fn_nfp as *const (), false, false),
        case("d(bdBdhfHf)", fn_nfp as *const (), true, false),
        case("H(fffffffffhBbHlBh)", fn_F9h as *const (), false, false),
        case("H(fffffffffhBbHlBh)", fn_F9h as *const (), true, false),
        case("v()", fn_V0 as *const (), false, false),
        case("v(pLd)", fn_V as *const (), false, false),
        case("i(pp)", fn_I as *const (), false, false),
        case("i(pp)", fn_I as *const (), true, false),
        case("u(L)", fn_U as *const (), false, false),
        case("p(pLL)", fn_P as *const (), false, false),
        case("p(p)", fn_PNULL as *const (), false, true),
        case("p(pppppppp)", fn_P8 as *const (), false, false),
        case("p(pppppppp)", fn_P8 as *const (), true, false),
    ]
}
fn st_cases() -> Vec<StCase> {
    vec![
        st("{B}({B})", sfn_0 as *const (), b'{', ST_OBC, b"{", &[ST_OBC]),
        st(
            "{B}(L{B}d{B})",
            sfn_1 as *const (),
            b'{',
            ST_OBC,
            b"L{d{",
            &[-1, ST_OBC, -1, ST_OBC],
        ),
        st("{h}({h})", sfn_2 as *const (), b'{', ST_OHC, b"{", &[ST_OHC]),
        st(
            "{h}(L{h}d{h})",
            sfn_3 as *const (),
            b'{',
            ST_OHC,
            b"L{d{",
            &[-1, ST_OHC, -1, ST_OHC],
        ),
        st("{i}({i})", sfn_4 as *const (), b'{', ST_OIC, b"{", &[ST_OIC]),
        st(
            "{i}(L{i}d{i})",
            sfn_5 as *const (),
            b'{',
            ST_OIC,
            b"L{d{",
            &[-1, ST_OIC, -1, ST_OIC],
        ),
        st("{L}({L})", sfn_6 as *const (), b'{', ST_OLC, b"{", &[ST_OLC]),
        st(
            "{L}(L{L}d{L})",
            sfn_7 as *const (),
            b'{',
            ST_OLC,
            b"L{d{",
            &[-1, ST_OLC, -1, ST_OLC],
        ),
        st("{p}({p})", sfn_8 as *const (), b'{', ST_OPC, b"{", &[ST_OPC]),
        st(
            "{p}(L{p}d{p})",
            sfn_9 as *const (),
            b'{',
            ST_OPC,
            b"L{d{",
            &[-1, ST_OPC, -1, ST_OPC],
        ),
        st("{LL}({LL})", sfn_10 as *const (), b'{', ST_OLLC, b"{", &[ST_OLLC]),
        st(
            "{LL}(L{LL}d{LL})",
            sfn_11 as *const (),
            b'{',
            ST_OLLC,
            b"L{d{",
            &[-1, ST_OLLC, -1, ST_OLLC],
        ),
        st("{iL}({iL})", sfn_12 as *const (), b'{', ST_OILC, b"{", &[ST_OILC]),
        st(
            "{iL}(L{iL}d{iL})",
            sfn_13 as *const (),
            b'{',
            ST_OILC,
            b"L{d{",
            &[-1, ST_OILC, -1, ST_OILC],
        ),
        st("{Li}({Li})", sfn_14 as *const (), b'{', ST_OLIC, b"{", &[ST_OLIC]),
        st(
            "{Li}(L{Li}d{Li})",
            sfn_15 as *const (),
            b'{',
            ST_OLIC,
            b"L{d{",
            &[-1, ST_OLIC, -1, ST_OLIC],
        ),
        st("{f}({f})", sfn_16 as *const (), b'{', ST_OFC, b"{", &[ST_OFC]),
        st(
            "{f}(L{f}d{f})",
            sfn_17 as *const (),
            b'{',
            ST_OFC,
            b"L{d{",
            &[-1, ST_OFC, -1, ST_OFC],
        ),
        st("{ff}({ff})", sfn_18 as *const (), b'{', ST_OFFC, b"{", &[ST_OFFC]),
        st(
            "{ff}(L{ff}d{ff})",
            sfn_19 as *const (),
            b'{',
            ST_OFFC,
            b"L{d{",
            &[-1, ST_OFFC, -1, ST_OFFC],
        ),
        st("{fff}({fff})", sfn_20 as *const (), b'{', ST_OFFFC, b"{", &[ST_OFFFC]),
        st(
            "{fff}(L{fff}d{fff})",
            sfn_21 as *const (),
            b'{',
            ST_OFFFC,
            b"L{d{",
            &[-1, ST_OFFFC, -1, ST_OFFFC],
        ),
        st(
            "{ffff}({ffff})",
            sfn_22 as *const (),
            b'{',
            ST_OFFFFC,
            b"{",
            &[ST_OFFFFC],
        ),
        st(
            "{ffff}(L{ffff}d{ffff})",
            sfn_23 as *const (),
            b'{',
            ST_OFFFFC,
            b"L{d{",
            &[-1, ST_OFFFFC, -1, ST_OFFFFC],
        ),
        st(
            "{fffff}({fffff})",
            sfn_24 as *const (),
            b'{',
            ST_OFFFFFC,
            b"{",
            &[ST_OFFFFFC],
        ),
        st(
            "{fffff}(L{fffff}d{fffff})",
            sfn_25 as *const (),
            b'{',
            ST_OFFFFFC,
            b"L{d{",
            &[-1, ST_OFFFFFC, -1, ST_OFFFFFC],
        ),
        st("{d}({d})", sfn_26 as *const (), b'{', ST_ODC, b"{", &[ST_ODC]),
        st(
            "{d}(L{d}d{d})",
            sfn_27 as *const (),
            b'{',
            ST_ODC,
            b"L{d{",
            &[-1, ST_ODC, -1, ST_ODC],
        ),
        st("{dd}({dd})", sfn_28 as *const (), b'{', ST_ODDC, b"{", &[ST_ODDC]),
        st(
            "{dd}(L{dd}d{dd})",
            sfn_29 as *const (),
            b'{',
            ST_ODDC,
            b"L{d{",
            &[-1, ST_ODDC, -1, ST_ODDC],
        ),
        st("{ddd}({ddd})", sfn_30 as *const (), b'{', ST_ODDDC, b"{", &[ST_ODDDC]),
        st(
            "{ddd}(L{ddd}d{ddd})",
            sfn_31 as *const (),
            b'{',
            ST_ODDDC,
            b"L{d{",
            &[-1, ST_ODDDC, -1, ST_ODDDC],
        ),
        st(
            "{dddd}({dddd})",
            sfn_32 as *const (),
            b'{',
            ST_ODDDDC,
            b"{",
            &[ST_ODDDDC],
        ),
        st(
            "{dddd}(L{dddd}d{dddd})",
            sfn_33 as *const (),
            b'{',
            ST_ODDDDC,
            b"L{d{",
            &[-1, ST_ODDDDC, -1, ST_ODDDDC],
        ),
        st(
            "{ddddd}({ddddd})",
            sfn_34 as *const (),
            b'{',
            ST_ODDDDDC,
            b"{",
            &[ST_ODDDDDC],
        ),
        st(
            "{ddddd}(L{ddddd}d{ddddd})",
            sfn_35 as *const (),
            b'{',
            ST_ODDDDDC,
            b"L{d{",
            &[-1, ST_ODDDDDC, -1, ST_ODDDDDC],
        ),
        st("{df}({df})", sfn_36 as *const (), b'{', ST_ODFC, b"{", &[ST_ODFC]),
        st(
            "{df}(L{df}d{df})",
            sfn_37 as *const (),
            b'{',
            ST_ODFC,
            b"L{d{",
            &[-1, ST_ODFC, -1, ST_ODFC],
        ),
        st("{dL}({dL})", sfn_38 as *const (), b'{', ST_ODLC, b"{", &[ST_ODLC]),
        st(
            "{dL}(L{dL}d{dL})",
            sfn_39 as *const (),
            b'{',
            ST_ODLC,
            b"L{d{",
            &[-1, ST_ODLC, -1, ST_ODLC],
        ),
        st("{Ld}({Ld})", sfn_40 as *const (), b'{', ST_OLDC, b"{", &[ST_OLDC]),
        st(
            "{Ld}(L{Ld}d{Ld})",
            sfn_41 as *const (),
            b'{',
            ST_OLDC,
            b"L{d{",
            &[-1, ST_OLDC, -1, ST_OLDC],
        ),
        st(
            "{{dd}{dd}}({{dd}{dd}})",
            sfn_42 as *const (),
            b'{',
            ST_OODDCODDCC,
            b"{",
            &[ST_OODDCODDCC],
        ),
        st(
            "{{dd}{dd}}(L{{dd}{dd}}d{{dd}{dd}})",
            sfn_43 as *const (),
            b'{',
            ST_OODDCODDCC,
            b"L{d{",
            &[-1, ST_OODDCODDCC, -1, ST_OODDCODDCC],
        ),
        st("{LLL}({LLL})", sfn_44 as *const (), b'{', ST_OLLLC, b"{", &[ST_OLLLC]),
        st(
            "{LLL}(L{LLL}d{LLL})",
            sfn_45 as *const (),
            b'{',
            ST_OLLLC,
            b"L{d{",
            &[-1, ST_OLLLC, -1, ST_OLLLC],
        ),
        st(
            "{bBhHiu}({bBhHiu})",
            sfn_46 as *const (),
            b'{',
            ST_OBBHHIUC,
            b"{",
            &[ST_OBBHHIUC],
        ),
        st(
            "{bBhHiu}(L{bBhHiu}d{bBhHiu})",
            sfn_47 as *const (),
            b'{',
            ST_OBBHHIUC,
            b"L{d{",
            &[-1, ST_OBBHHIUC, -1, ST_OBBHHIUC],
        ),
        st("{pdi}({pdi})", sfn_48 as *const (), b'{', ST_OPDIC, b"{", &[ST_OPDIC]),
        st(
            "{pdi}(L{pdi}d{pdi})",
            sfn_49 as *const (),
            b'{',
            ST_OPDIC,
            b"L{d{",
            &[-1, ST_OPDIC, -1, ST_OPDIC],
        ),
        st("{bd}({bd})", sfn_50 as *const (), b'{', ST_OBDC, b"{", &[ST_OBDC]),
        st(
            "{bd}(L{bd}d{bd})",
            sfn_51 as *const (),
            b'{',
            ST_OBDC,
            b"L{d{",
            &[-1, ST_OBDC, -1, ST_OBDC],
        ),
        st("{bhb}({bhb})", sfn_52 as *const (), b'{', ST_OBHBC, b"{", &[ST_OBHBC]),
        st(
            "{bhb}(L{bhb}d{bhb})",
            sfn_53 as *const (),
            b'{',
            ST_OBHBC,
            b"L{d{",
            &[-1, ST_OBHBC, -1, ST_OBHBC],
        ),
        st("{Lb}({Lb})", sfn_54 as *const (), b'{', ST_OLBC, b"{", &[ST_OLBC]),
        st(
            "{Lb}(L{Lb}d{Lb})",
            sfn_55 as *const (),
            b'{',
            ST_OLBC,
            b"L{d{",
            &[-1, ST_OLBC, -1, ST_OLBC],
        ),
        st("{fd}({fd})", sfn_56 as *const (), b'{', ST_OFDC, b"{", &[ST_OFDC]),
        st(
            "{fd}(L{fd}d{fd})",
            sfn_57 as *const (),
            b'{',
            ST_OFDC,
            b"L{d{",
            &[-1, ST_OFDC, -1, ST_OFDC],
        ),
        st("{bf}({bf})", sfn_58 as *const (), b'{', ST_OBFC, b"{", &[ST_OBFC]),
        st(
            "{bf}(L{bf}d{bf})",
            sfn_59 as *const (),
            b'{',
            ST_OBFC,
            b"L{d{",
            &[-1, ST_OBFC, -1, ST_OBFC],
        ),
        st("{fi}({fi})", sfn_60 as *const (), b'{', ST_OFIC, b"{", &[ST_OFIC]),
        st(
            "{fi}(L{fi}d{fi})",
            sfn_61 as *const (),
            b'{',
            ST_OFIC,
            b"L{d{",
            &[-1, ST_OFIC, -1, ST_OFIC],
        ),
        st(
            "{{db}b}({{db}b})",
            sfn_62 as *const (),
            b'{',
            ST_OODBCBC,
            b"{",
            &[ST_OODBCBC],
        ),
        st(
            "{{db}b}(L{{db}b}d{{db}b})",
            sfn_63 as *const (),
            b'{',
            ST_OODBCBC,
            b"L{d{",
            &[-1, ST_OODBCBC, -1, ST_OODBCBC],
        ),
        st(
            "{{bh}i}({{bh}i})",
            sfn_64 as *const (),
            b'{',
            ST_OOBHCIC,
            b"{",
            &[ST_OOBHCIC],
        ),
        st(
            "{{bh}i}(L{{bh}i}d{{bh}i})",
            sfn_65 as *const (),
            b'{',
            ST_OOBHCIC,
            b"L{d{",
            &[-1, ST_OOBHCIC, -1, ST_OOBHCIC],
        ),
        st("{BBB}({BBB})", sfn_66 as *const (), b'{', ST_OBBBC, b"{", &[ST_OBBBC]),
        st(
            "{BBB}(L{BBB}d{BBB})",
            sfn_67 as *const (),
            b'{',
            ST_OBBBC,
            b"L{d{",
            &[-1, ST_OBBBC, -1, ST_OBBBC],
        ),
        st(
            "{{ff}{dd}}({{ff}{dd}})",
            sfn_68 as *const (),
            b'{',
            ST_OOFFCODDCC,
            b"{",
            &[ST_OOFFCODDCC],
        ),
        st(
            "{{ff}{dd}}(L{{ff}{dd}}d{{ff}{dd}})",
            sfn_69 as *const (),
            b'{',
            ST_OOFFCODDCC,
            b"L{d{",
            &[-1, ST_OOFFCODDCC, -1, ST_OOFFCODDCC],
        ),
        st(
            "{dddddd}({dddddd})",
            sfn_70 as *const (),
            b'{',
            ST_ODDDDDDC,
            b"{",
            &[ST_ODDDDDDC],
        ),
        st(
            "{dddddd}(L{dddddd}d{dddddd})",
            sfn_71 as *const (),
            b'{',
            ST_ODDDDDDC,
            b"L{d{",
            &[-1, ST_ODDDDDDC, -1, ST_ODDDDDDC],
        ),
        st(
            "{dddddddddddddddd}({dddddddddddddddd})",
            sfn_72 as *const (),
            b'{',
            ST_ODDDDDDDDDDDDDDDDC,
            b"{",
            &[ST_ODDDDDDDDDDDDDDDDC],
        ),
        st(
            "{dddddddddddddddd}(L{dddddddddddddddd}d{dddddddddddddddd})",
            sfn_73 as *const (),
            b'{',
            ST_ODDDDDDDDDDDDDDDDC,
            b"L{d{",
            &[-1, ST_ODDDDDDDDDDDDDDDDC, -1, ST_ODDDDDDDDDDDDDDDDC],
        ),
        st(
            "{{f}{f}}({{f}{f}})",
            sfn_74 as *const (),
            b'{',
            ST_OOFCOFCC,
            b"{",
            &[ST_OOFCOFCC],
        ),
        st(
            "{{f}{f}}(L{{f}{f}}d{{f}{f}})",
            sfn_75 as *const (),
            b'{',
            ST_OOFCOFCC,
            b"L{d{",
            &[-1, ST_OOFCOFCC, -1, ST_OOFCOFCC],
        ),
        st(
            "{{{d}}}({{{d}}})",
            sfn_76 as *const (),
            b'{',
            ST_OOODCCC,
            b"{",
            &[ST_OOODCCC],
        ),
        st(
            "{{{d}}}(L{{{d}}}d{{{d}}})",
            sfn_77 as *const (),
            b'{',
            ST_OOODCCC,
            b"L{d{",
            &[-1, ST_OOODCCC, -1, ST_OOODCCC],
        ),
        st("{Hu}({Hu})", sfn_78 as *const (), b'{', ST_OHUC, b"{", &[ST_OHUC]),
        st(
            "{Hu}(L{Hu}d{Hu})",
            sfn_79 as *const (),
            b'{',
            ST_OHUC,
            b"L{d{",
            &[-1, ST_OHUC, -1, ST_OHUC],
        ),
        st("{lH}({lH})", sfn_80 as *const (), b'{', ST_OLHC, b"{", &[ST_OLHC]),
        st(
            "{lH}(L{lH}d{lH})",
            sfn_81 as *const (),
            b'{',
            ST_OLHC,
            b"L{d{",
            &[-1, ST_OLHC, -1, ST_OLHC],
        ),
        st(
            "{{ff}f}({{ff}f})",
            sfn_82 as *const (),
            b'{',
            ST_OOFFCFC,
            b"{",
            &[ST_OOFFCFC],
        ),
        st(
            "{{ff}f}(L{{ff}f}d{{ff}f})",
            sfn_83 as *const (),
            b'{',
            ST_OOFFCFC,
            b"L{d{",
            &[-1, ST_OOFFCFC, -1, ST_OOFFCFC],
        ),
        st("{hb}({hb})", sfn_84 as *const (), b'{', ST_OHBC, b"{", &[ST_OHBC]),
        st(
            "{hb}(L{hb}d{hb})",
            sfn_85 as *const (),
            b'{',
            ST_OHBC,
            b"L{d{",
            &[-1, ST_OHBC, -1, ST_OHBC],
        ),
        st("{ub}({ub})", sfn_86 as *const (), b'{', ST_OUBC, b"{", &[ST_OUBC]),
        st(
            "{ub}(L{ub}d{ub})",
            sfn_87 as *const (),
            b'{',
            ST_OUBC,
            b"L{d{",
            &[-1, ST_OUBC, -1, ST_OUBC],
        ),
        st(
            "{b{d}b{d}b{d}b{d}b{d}b{d}b{d}b{d}}({b{d}b{d}b{d}b{d}b{d}b{d}b{d}b{d}})",
            sfn_88 as *const (),
            b'{',
            ST_OBODCBODCBODCBODCBODCBODCBODCBODCC,
            b"{",
            &[ST_OBODCBODCBODCBODCBODCBODCBODCBODCC],
        ),
        st(
            "{b{d}b{d}b{d}b{d}b{d}b{d}b{d}b{d}}(L{b{d}b{d}b{d}b{d}b{d}b{d}b{d}b{d}}d{b{d}b{d}b{d}b{d}b{d}b{d}b{d}b{d}})",
            sfn_89 as *const (),
            b'{',
            ST_OBODCBODCBODCBODCBODCBODCBODCBODCC,
            b"L{d{",
            &[
                -1,
                ST_OBODCBODCBODCBODCBODCBODCBODCBODCC,
                -1,
                ST_OBODCBODCBODCBODCBODCBODCBODCBODCC,
            ],
        ),
        st(
            "{{{{{{{{d}}}}}}}}({{{{{{{{d}}}}}}}})",
            sfn_90 as *const (),
            b'{',
            ST_OOOOOOOODCCCCCCCC,
            b"{",
            &[ST_OOOOOOOODCCCCCCCC],
        ),
        st(
            "{{{{{{{{d}}}}}}}}(L{{{{{{{{d}}}}}}}}d{{{{{{{{d}}}}}}}})",
            sfn_91 as *const (),
            b'{',
            ST_OOOOOOOODCCCCCCCC,
            b"L{d{",
            &[-1, ST_OOOOOOOODCCCCCCCC, -1, ST_OOOOOOOODCCCCCCCC],
        ),
        st(
            "{{db}{db}b}({{db}{db}b})",
            sfn_92 as *const (),
            b'{',
            ST_OODBCODBCBC,
            b"{",
            &[ST_OODBCODBCBC],
        ),
        st(
            "{{db}{db}b}(L{{db}{db}b}d{{db}{db}b})",
            sfn_93 as *const (),
            b'{',
            ST_OODBCODBCBC,
            b"L{d{",
            &[-1, ST_OODBCODBCBC, -1, ST_OODBCODBCBC],
        ),
        st(
            "{{bhb}{Lb}}({{bhb}{Lb}})",
            sfn_94 as *const (),
            b'{',
            ST_OOBHBCOLBCC,
            b"{",
            &[ST_OOBHBCOLBCC],
        ),
        st(
            "{{bhb}{Lb}}(L{{bhb}{Lb}}d{{bhb}{Lb}})",
            sfn_95 as *const (),
            b'{',
            ST_OOBHBCOLBCC,
            b"L{d{",
            &[-1, ST_OOBHBCOLBCC, -1, ST_OOBHBCOLBCC],
        ),
        st("{uLb}({uLb})", sfn_96 as *const (), b'{', ST_OULBC, b"{", &[ST_OULBC]),
        st(
            "{uLb}(L{uLb}d{uLb})",
            sfn_97 as *const (),
            b'{',
            ST_OULBC,
            b"L{d{",
            &[-1, ST_OULBC, -1, ST_OULBC],
        ),
        st(
            "L(LLLLL{LL}L)",
            sfn_98 as *const (),
            b'L',
            -1,
            b"LLLLL{L",
            &[-1, -1, -1, -1, -1, ST_OLLC, -1],
        ),
        st(
            "L(LLLLLL{LL}L)",
            sfn_99 as *const (),
            b'L',
            -1,
            b"LLLLLL{L",
            &[-1, -1, -1, -1, -1, -1, ST_OLLC, -1],
        ),
        st(
            "L(LLLLLLL{LL}L)",
            sfn_100 as *const (),
            b'L',
            -1,
            b"LLLLLLL{L",
            &[-1, -1, -1, -1, -1, -1, -1, ST_OLLC, -1],
        ),
        st(
            "L(LLLLLLL{iL}i)",
            sfn_101 as *const (),
            b'L',
            -1,
            b"LLLLLLL{i",
            &[-1, -1, -1, -1, -1, -1, -1, ST_OILC, -1],
        ),
        st(
            "d(ddddddd{dd}d)",
            sfn_102 as *const (),
            b'd',
            -1,
            b"ddddddd{d",
            &[-1, -1, -1, -1, -1, -1, -1, ST_ODDC, -1],
        ),
        st(
            "d(dddddd{dd}d)",
            sfn_103 as *const (),
            b'd',
            -1,
            b"dddddd{d",
            &[-1, -1, -1, -1, -1, -1, ST_ODDC, -1],
        ),
        st(
            "f(dddddd{fff}f)",
            sfn_104 as *const (),
            b'f',
            -1,
            b"dddddd{f",
            &[-1, -1, -1, -1, -1, -1, ST_OFFFC, -1],
        ),
        st(
            "f(ddddddd{fff}f)",
            sfn_105 as *const (),
            b'f',
            -1,
            b"ddddddd{f",
            &[-1, -1, -1, -1, -1, -1, -1, ST_OFFFC, -1],
        ),
        st(
            "L(LLLLL{dL}L)",
            sfn_106 as *const (),
            b'L',
            -1,
            b"LLLLL{L",
            &[-1, -1, -1, -1, -1, ST_ODLC, -1],
        ),
        st(
            "L(LLLLLL{dL}d)",
            sfn_107 as *const (),
            b'L',
            -1,
            b"LLLLLL{d",
            &[-1, -1, -1, -1, -1, -1, ST_ODLC, -1],
        ),
        st(
            "L(dddddddd{dL}L)",
            sfn_108 as *const (),
            b'L',
            -1,
            b"dddddddd{L",
            &[-1, -1, -1, -1, -1, -1, -1, -1, ST_ODLC, -1],
        ),
        st(
            "L(LLLLLLLL{B}{h}{i}{B}b{bhb}{fi}{BBB})",
            sfn_109 as *const (),
            b'L',
            -1,
            b"LLLLLLLL{{{{b{{{",
            &[
                -1, -1, -1, -1, -1, -1, -1, -1, ST_OBC, ST_OHC, ST_OIC, ST_OBC, -1, ST_OBHBC, ST_OFIC, ST_OBBBC,
            ],
        ),
        st(
            "L(dddddddd{ff}{f}{dd}f{fff}b{d})",
            sfn_110 as *const (),
            b'L',
            -1,
            b"dddddddd{{{f{b{",
            &[
                -1, -1, -1, -1, -1, -1, -1, -1, ST_OFFC, ST_OFC, ST_ODDC, -1, ST_OFFFC, -1, ST_ODC,
            ],
        ),
        st(
            "L(LLLLLLLLi{Li}b{fff}b{df})",
            sfn_111 as *const (),
            b'L',
            -1,
            b"LLLLLLLLi{b{b{",
            &[-1, -1, -1, -1, -1, -1, -1, -1, -1, ST_OLIC, -1, ST_OFFFC, -1, ST_ODFC],
        ),
        st(
            "L({LL}{LL}{LL}{LL}{dddd}{dddd}b{ff}b{dd}f)",
            sfn_112 as *const (),
            b'L',
            -1,
            b"{{{{{{b{b{f",
            &[
                ST_OLLC, ST_OLLC, ST_OLLC, ST_OLLC, ST_ODDDDC, ST_ODDDDC, -1, ST_OFFC, -1, ST_ODDC, -1,
            ],
        ),
        st(
            "L(LLLLLLL{LLL}L)",
            sfn_113 as *const (),
            b'L',
            -1,
            b"LLLLLLL{L",
            &[-1, -1, -1, -1, -1, -1, -1, ST_OLLLC, -1],
        ),
        st(
            "L(LLLLLLLLb{LLL}b)",
            sfn_114 as *const (),
            b'L',
            -1,
            b"LLLLLLLLb{b",
            &[-1, -1, -1, -1, -1, -1, -1, -1, -1, ST_OLLLC, -1],
        ),
        st(
            "{LLL}(LLLLLL)",
            sfn_115 as *const (),
            b'{',
            ST_OLLLC,
            b"LLLLLL",
            &[-1, -1, -1, -1, -1, -1],
        ),
        st(
            "{LLL}(LLLLLLLL{LLL})",
            sfn_116 as *const (),
            b'{',
            ST_OLLLC,
            b"LLLLLLLL{",
            &[-1, -1, -1, -1, -1, -1, -1, -1, ST_OLLLC],
        ),
        st(
            "{LL}(LLLLLL{LL})",
            sfn_117 as *const (),
            b'{',
            ST_OLLC,
            b"LLLLLL{",
            &[-1, -1, -1, -1, -1, -1, ST_OLLC],
        ),
        st(
            "{{dd}{dd}}({{dd}{dd}}{{dd}{dd}}d)",
            sfn_118 as *const (),
            b'{',
            ST_OODDCODDCC,
            b"{{d",
            &[ST_OODDCODDCC, ST_OODDCODDCC, -1],
        ),
        st(
            "{ddddd}({ddddd}L)",
            sfn_119 as *const (),
            b'{',
            ST_ODDDDDC,
            b"{L",
            &[ST_ODDDDDC, -1],
        ),
        st(
            "{{dd}{dd}}(pp{{dd}{dd}}p)",
            sfn_120 as *const (),
            b'{',
            ST_OODDCODDCC,
            b"pp{p",
            &[-1, -1, ST_OODDCODDCC, -1],
        ),
        st(
            "{LL}(pppL{LL})",
            sfn_121 as *const (),
            b'{',
            ST_OLLC,
            b"pppL{",
            &[-1, -1, -1, -1, ST_OLLC],
        ),
        st(
            "{dd}(pp{dd}p)",
            sfn_122 as *const (),
            b'{',
            ST_ODDC,
            b"pp{p",
            &[-1, -1, ST_ODDC, -1],
        ),
        st(
            "v(pp{{dd}{dd}})",
            sfn_123 as *const (),
            b'v',
            -1,
            b"pp{",
            &[-1, -1, ST_OODDCODDCC],
        ),
        st(
            "{dddddd}(pp)",
            sfn_124 as *const (),
            b'{',
            ST_ODDDDDDC,
            b"pp",
            &[-1, -1],
        ),
        st("{dddd}(pp)", sfn_125 as *const (), b'{', ST_ODDDDC, b"pp", &[-1, -1]),
        st(
            "d(dddddddd{d}{f}{ff})",
            sfn_126 as *const (),
            b'd',
            -1,
            b"dddddddd{{{",
            &[-1, -1, -1, -1, -1, -1, -1, -1, ST_ODC, ST_OFC, ST_OFFC],
        ),
        st(
            "{ff}(ffffff{fff}f)",
            sfn_127 as *const (),
            b'{',
            ST_OFFC,
            b"ffffff{f",
            &[-1, -1, -1, -1, -1, -1, ST_OFFFC, -1],
        ),
        st(
            "{fi}(LLLLLL{fi}{fi})",
            sfn_128 as *const (),
            b'{',
            ST_OFIC,
            b"LLLLLL{{",
            &[-1, -1, -1, -1, -1, -1, ST_OFIC, ST_OFIC],
        ),
        st(
            "{bf}(b{bf}{fd})",
            sfn_129 as *const (),
            b'{',
            ST_OBFC,
            b"b{{",
            &[-1, ST_OBFC, ST_OFDC],
        ),
        st(
            "{Ld}(dddddddd{Ld}{dL}L)",
            sfn_130 as *const (),
            b'{',
            ST_OLDC,
            b"dddddddd{{L",
            &[-1, -1, -1, -1, -1, -1, -1, -1, ST_OLDC, ST_ODLC, -1],
        ),
        st(
            "{dL}(LLLLLL{dL}{Ld}d)",
            sfn_131 as *const (),
            b'{',
            ST_ODLC,
            b"LLLLLL{{d",
            &[-1, -1, -1, -1, -1, -1, ST_ODLC, ST_OLDC, -1],
        ),
        st(
            "{df}({df}{df}{df}{df}{df})",
            sfn_132 as *const (),
            b'{',
            ST_ODFC,
            b"{{{{{",
            &[ST_ODFC, ST_ODFC, ST_ODFC, ST_ODFC, ST_ODFC],
        ),
        st(
            "{B}(bBhH{B}{h}{bhb}iu)",
            sfn_133 as *const (),
            b'{',
            ST_OBC,
            b"bBhH{{{iu",
            &[-1, -1, -1, -1, ST_OBC, ST_OHC, ST_OBHBC, -1, -1],
        ),
        st(
            "{dddddddddddddddd}({dddddddddddddddd}{dddddddddddddddd})",
            sfn_134 as *const (),
            b'{',
            ST_ODDDDDDDDDDDDDDDDC,
            b"{{",
            &[ST_ODDDDDDDDDDDDDDDDC, ST_ODDDDDDDDDDDDDDDDC],
        ),
        st(
            "d({dddd}{dddd}d{d})",
            sfn_135 as *const (),
            b'd',
            -1,
            b"{{d{",
            &[ST_ODDDDC, ST_ODDDDC, -1, ST_ODC],
        ),
        st(
            "d({ddd}{ddd}{dd}d)",
            sfn_136 as *const (),
            b'd',
            -1,
            b"{{{d",
            &[ST_ODDDC, ST_ODDDC, ST_ODDC, -1],
        ),
        st(
            "f({ffff}{ffff}{f}f)",
            sfn_137 as *const (),
            b'f',
            -1,
            b"{{{f",
            &[ST_OFFFFC, ST_OFFFFC, ST_OFC, -1],
        ),
        st(
            "{pdi}(p{pdi}p{p})",
            sfn_138 as *const (),
            b'{',
            ST_OPDIC,
            b"p{p{",
            &[-1, ST_OPDIC, -1, ST_OPC],
        ),
        st(
            "{{db}b}(LLLLLLL{{db}b}{{db}b})",
            sfn_139 as *const (),
            b'{',
            ST_OODBCBC,
            b"LLLLLLL{{",
            &[-1, -1, -1, -1, -1, -1, -1, ST_OODBCBC, ST_OODBCBC],
        ),
        st(
            "H(fffffffff{Hu}{hb}h)",
            sfn_140 as *const (),
            b'H',
            -1,
            b"fffffffff{{h",
            &[-1, -1, -1, -1, -1, -1, -1, -1, -1, ST_OHUC, ST_OHBC, -1],
        ),
    ]
}
fn test_struct_frames() {
    let cases = st_cases();
    st_frame(
        &cases,
        "L(LLLLLLL{LL}L)",
        &[
            (b'x', 0, 0, 0),
            (b'x', 1, 1, 0),
            (b'x', 2, 2, 0),
            (b'x', 3, 3, 0),
            (b'x', 4, 4, 0),
            (b'x', 5, 5, 0),
            (b'x', 6, 6, 0),
            (b's', 0, 7, 0),
            (b's', 16, 8, 0),
        ],
        3,
    );
    st_frame(
        &cases,
        "L(LLLLLLL{iL}i)",
        &[(b'x', 0, 0, 0), (b'x', 6, 6, 0), (b's', 0, 7, 0), (b's', 16, 8, 0)],
        3,
    );
    st_frame(
        &cases,
        "d(ddddddd{dd}d)",
        &[(b'v', 0, 0, 0), (b'v', 6, 6, 0), (b's', 0, 7, 0), (b's', 16, 8, 0)],
        3,
    );
    st_frame(
        &cases,
        "f(dddddd{fff}f)",
        &[(b'v', 0, 0, 0), (b'v', 5, 5, 0), (b's', 0, 6, 0), (b's', 12, 7, 0)],
        2,
    );
    st_frame(
        &cases,
        "L(LLLLLLLL{B}{h}{i}{B}b{bhb}{fi}{BBB})",
        &[
            (b'x', 7, 7, 0),
            (b's', 0, 8, 0),
            (b's', 8, 9, 0),
            (b's', 16, 10, 0),
            (b's', 24, 11, 0),
            (b's', 32, 12, 0),
            (b's', 40, 13, 0),
            (b's', 48, 14, 0),
            (b's', 56, 15, 0),
        ],
        8,
    );
    st_frame(
        &cases,
        "L(dddddddd{ff}{f}{dd}f{fff}b{d})",
        &[
            (b'v', 7, 7, 0),
            (b's', 0, 8, 0),
            (b's', 8, 9, 0),
            (b's', 16, 10, 0),
            (b's', 32, 11, 0),
            (b's', 36, 12, 0),
            (b'x', 0, 13, 0),
            (b's', 48, 14, 0),
        ],
        7,
    );
    st_frame(
        &cases,
        "L(LLLLLLLLi{Li}b{fff}b{df})",
        &[
            (b'x', 7, 7, 0),
            (b's', 0, 8, 0),
            (b's', 8, 9, 0),
            (b's', 24, 10, 0),
            (b'v', 0, 11, 0),
            (b'v', 1, 11, 1),
            (b'v', 2, 11, 2),
            (b's', 25, 12, 0),
            (b's', 32, 13, 0),
        ],
        6,
    );
    st_frame(
        &cases,
        "L(LLLLLLLLb{LLL}b)",
        &[(b'x', 7, 7, 0), (b's', 0, 8, 0), (b'Q', 8, 9, 0), (b's', 16, 10, 0)],
        3,
    );
    st_frame(
        &cases,
        "L(LLLLLLL{LLL}L)",
        &[(b'x', 6, 6, 0), (b'P', 7, 7, 0), (b's', 0, 8, 0)],
        1,
    );
    st_frame(
        &cases,
        "{LLL}(LLLLLLLL{LLL})",
        &[(b'x', 0, 0, 0), (b'x', 7, 7, 0), (b'Q', 0, 8, 0)],
        1,
    );
    st_frame(
        &cases,
        "{{dd}{dd}}({{dd}{dd}}{{dd}{dd}}d)",
        &[
            (b'v', 0, 0, 0),
            (b'v', 1, 0, 1),
            (b'v', 2, 0, 2),
            (b'v', 3, 0, 3),
            (b'v', 4, 1, 0),
            (b'v', 5, 1, 1),
            (b'v', 6, 1, 2),
            (b'v', 7, 1, 3),
            (b's', 0, 2, 0),
        ],
        1,
    );
    st_frame(
        &cases,
        "L(LLLLLL{dL}d)",
        &[(b'x', 5, 5, 0), (b'x', 6, 6, 0), (b'x', 7, 6, 1), (b'v', 0, 7, 0)],
        0,
    );
    st_frame(
        &cases,
        "L(LLLLL{dL}L)",
        &[(b'x', 4, 4, 0), (b'x', 5, 5, 0), (b'x', 6, 5, 1), (b'x', 7, 6, 0)],
        0,
    );
    st_frame(
        &cases,
        "{LL}(pppL{LL})",
        &[
            (b'x', 0, 0, 0),
            (b'x', 1, 1, 0),
            (b'x', 2, 2, 0),
            (b'x', 3, 3, 0),
            (b'x', 4, 4, 0),
            (b'x', 5, 4, 1),
        ],
        0,
    );
    st_frame(
        &cases,
        "L({LL}{LL}{LL}{LL}{dddd}{dddd}b{ff}b{dd}f)",
        &[
            (b'x', 0, 0, 0),
            (b'x', 1, 0, 1),
            (b'x', 2, 1, 0),
            (b'x', 3, 1, 1),
            (b'x', 4, 2, 0),
            (b'x', 5, 2, 1),
            (b'x', 6, 3, 0),
            (b'x', 7, 3, 1),
            (b'v', 0, 4, 0),
            (b'v', 3, 4, 3),
            (b'v', 4, 5, 0),
            (b'v', 7, 5, 3),
            (b's', 0, 6, 0),
            (b's', 4, 7, 0),
            (b's', 12, 8, 0),
            (b's', 16, 9, 0),
            (b's', 32, 10, 0),
        ],
        5,
    );
    st_frame(
        &cases,
        "d(dddddddd{d}{f}{ff})",
        &[(b'v', 7, 7, 0), (b's', 0, 8, 0), (b's', 8, 9, 0), (b's', 12, 10, 0)],
        3,
    );
    st_frame(
        &cases,
        "{ff}(ffffff{fff}f)",
        &[(b'v', 5, 5, 0), (b's', 0, 6, 0), (b's', 12, 7, 0)],
        2,
    );
    st_frame(&cases, "{ddddd}({ddddd}L)", &[(b'P', 0, 0, 0), (b'x', 1, 1, 0)], 0);
    st_frame(
        &cases,
        "{pdi}(p{pdi}p{p})",
        &[(b'x', 0, 0, 0), (b'P', 1, 1, 0), (b'x', 2, 2, 0), (b'x', 3, 3, 0)],
        0,
    );
    st_frame(
        &cases,
        "{B}(bBhH{B}{h}{bhb}iu)",
        &[
            (b'x', 0, 0, 0),
            (b'x', 1, 1, 0),
            (b'x', 2, 2, 0),
            (b'x', 3, 3, 0),
            (b'x', 4, 4, 0),
            (b'x', 5, 5, 0),
            (b'x', 6, 6, 0),
            (b'x', 7, 7, 0),
            (b's', 0, 8, 0),
        ],
        1,
    );
}
#[rustfmt::skip]
const BAD_SIGS: [&CStr; 62] = [c"", c"v", c"L", c"(", c")", c"()", c"(pp)", c"ipp", c"i(pp", c"ipp)", c"i(", c"i)", c"i(pp))", c"i(pp)x", c"i()x", c"i((p))", c"z()", c"x(i)", c"n(i)", c"V()", c"I()", c"U(i)", c"P(p)", c"F(f)", c"i(v)", c"v(v)", c"d(vd)", c"d(dv)", c"i(V)", c"i(I)", c"i(U)", c"i(F)", c"s()", c"s(s)", c"S(i)", c"i(s)", c"i(S)", c"{}()", c"i(t)", c"i(0)", c"i(p,p)", c"i(p p)", c" i(p)", c"i (p)", c"L(LLLLLLLLLLLLLLLLL)", c"b(", c"B(bB", c"h(hH))", c"H(H)x", c"b(s)", c"i(bv)", c"v(Hh", c"bh(i)", c"(bBhH)", c"b()h", c"B(b h)", c"H(b,h)", c"g()", c"i(k)", c"c(b)", c"C()", c"h(bBhHbBhHbBhHbBhHb)"];
#[rustfmt::skip]
const STRUCT_ACCEPT: [&CStr; 8] = [c"{d}()", c"v({d})", c"{{{{{{{{d}}}}}}}}({{{{{{{{d}}}}}}}})", c"v({LLLLLLLLLLLLLLLL})", c"{{dddddddd}{dddddddd}}()", c"{b{d}b{d}b{d}b{d}b{d}b{d}b{d}b{d}}(p)", c"v(c{v({dd})}{dd})", c"{bBhHiulLpfd}({bBhHiulLpfd})"];
#[rustfmt::skip]
const STRUCT_REJECT: [&CStr; 48] = [c"{}()", c"v({})", c"v({{}})", c"v({d{}})", c"v({{}d})", c"{}(d)", c"v({dd)", c"v({dd", c"{dd(v)", c"{dd", c"{", c"v({", c"v({{dd})", c"{{dd}(p)", c"v({dv})", c"v({vd})", c"v({v})", c"{v}()", c"v({{v}})", c"v({c})", c"v({dc})", c"v({c{v()}})", c"{c}()", c"v({{c}})", c"v({LLLLLLLLLLLLLLLLL})", c"v({{LLLLLLLL}{LLLLLLLLL}})", c"{{dddddddd}{ddddddddd}}()", c"v({b{d}b{d}b{d}b{d}b{d}b{d}b{d}b{d}b})", c"v({{{{{{{{{d}}}}}}}}})", c"{{{{{{{{{d}}}}}}}}}()", c"v({d}})", c"v(})", c"}(d)", c"{d}}(d)", c"v({d)}", c"v({(d)})", c"v({d,d})", c"v({ d})", c"v({s})", c"v({x})", c"v({D})", c"{dd}", c"{dd}()x", c"v({[d]})", c"v([d])", c"v({d}[d])", c"{d}{d}()", c"v({d}}{d})"];
#[rustfmt::skip]
const BLOCK_REJECT: [&CStr; 19] = [c"v(k)", c"v(kp)", c"k(p)", c"k()", c"v(k{v()}", c"v(k{", c"v(k{x})", c"v(k{v(v)})", c"v(k{v(c{v()})})", c"v({k})", c"v({dk{}})", c"{k{}}()", c"v(k{v()})x", c"v(k{v(pppppppppppppppppppppppppppppppppppppppppppp)})", c"v(k{i})", c"v(k{()})", c"v(k{v(k)})", c"v(k})", c"v(k{{}})"];
#[rustfmt::skip]
const BLOCK_ACCEPT: [(&CStr, u8, &str, i32, i32, &str); 12] = [
    (c"v(pk{v()})", b'v', "", 2, 1, "v()"),
    (c"v(Lpk{v(L)})", b'v', "", 3, 2, "v(L)"),
    (c"k{v()}(Lk{v()})", b'k', "v()", 2, 1, "v()"),
    (c"v(k{})", b'v', "", 1, 0, ""),
    (c"k{}(pp)", b'k', "", 2, -1, ""),
    (c"v(k{v(k{})})", b'v', "", 1, 0, "v(k{})"),
    (c"v(k{v(k{v(L)})})", b'v', "", 1, 0, "v(k{v(L)})"),
    (c"v(k{{dd}(p{dd})}d)", b'v', "", 2, 0, "{dd}(p{dd})"),
    (c"v(pLLk{i(pp)})", b'v', "", 4, 3, "i(pp)"),
    (c"p(pLBlk{v(pL)})", b'p', "", 5, 4, "v(pL)"),
    (c"v(c{v(k{v()})})", b'v', "", 1, -1, ""),
    (c"v(k{v()}{dd})", b'v', "", 2, 0, "v()"),
];

fn is_fp(c: u8) -> bool {
    c == b'f' || c == b'd'
}

fn arg_bits32(i: usize) -> u32 {
    0xc0de_0100u32.wrapping_add(i as u32 * 0x11)
}

fn arg_bits64(i: usize) -> u64 {
    0x5eed_0000_face_0000 | (i as u64 + 1) << 40 | (i as u64 + 1) << 8
}

fn arg_fbits(i: usize) -> u32 {
    0x4caf_0100u32.wrapping_add(i as u32 * 0x11)
}

fn arg_dbits(i: usize) -> u64 {
    0x41d0_face_0000_0100 + i as u64 * 0x11
}

fn garbage32(i: usize) -> u64 {
    0xbad0_f00d ^ ((i as u64 + 1) * 0x0101_0101)
}

fn garbage64(i: usize) -> u64 {
    0xc0ff_ee00_badc_0de0 + i as u64
}

fn arg_bits8(i: usize) -> u8 {
    if i & 1 != 0 {
        0x7fu8.wrapping_sub(i as u8)
    } else {
        0x80u8.wrapping_add((3 * i) as u8)
    }
}

fn arg_bits16(i: usize) -> u16 {
    if i & 1 != 0 {
        0x7fffu16.wrapping_sub((0x0101 * i) as u16)
    } else {
        0x8000u16.wrapping_add((0x0203 * i) as u16)
    }
}

fn garbage_above(i: usize, bits: u32) -> u64 {
    let g = 0xdead_beef_cafe_1234 ^ ((i as u64 + 1).wrapping_mul(0x0101_0101_0101_0101));
    (g >> bits) << bits
}

fn extend(c: u8, v: u64) -> u64 {
    match c {
        b'b' => i64::from(v as u8 as i8) as u64,
        b'B' => u64::from(v as u8),
        b'h' => i64::from(v as u16 as i16) as u64,
        b'H' => u64::from(v as u16),
        _ => v,
    }
}

fn sig_classes(s: &str) -> Option<&[u8]> {
    let b = s.as_bytes();
    if b.len() < 3 || b[1] != b'(' || b[b.len() - 1] != b')' {
        return None;
    }
    let cls = &b[2..b.len() - 1];
    (cls.len() <= MAX_ARGS && !cls.contains(&b')')).then_some(cls)
}

fn parse(notation: &[u8]) -> (i32, AbiSig) {
    let n = std::ffi::CString::new(notation).unwrap();
    // SAFETY: a record of integers; 0xa5 bytes are valid for it.
    let mut sig: AbiSig = unsafe {
        let mut s = core::mem::MaybeUninit::<AbiSig>::uninit();
        core::ptr::write_bytes(s.as_mut_ptr().cast::<u8>(), 0xa5, size_of::<AbiSig>());
        s.assume_init()
    };
    // SAFETY: a C string and a writable record.
    let r = unsafe { abi_parse(n.as_ptr(), &mut sig) };
    (r, sig)
}

fn ch(c: c_char) -> char {
    if c == 0 { '?' } else { c as u8 as char }
}

fn text(p: &[c_char]) -> String {
    p.iter().take_while(|&&c| c != 0).map(|&c| c as u8 as char).collect()
}

fn gpr(cpu: &Cpu, r: u32) -> u64 {
    cpu.gpr[r as usize]
}

fn set_gpr(cpu: &mut Cpu, r: u32, v: u64) {
    cpu.gpr[r as usize] = v;
}

/// Puts `slots` above the return address: rsp.
fn put_stack(sp: u64, slots: &[u64]) {
    ocerz_st(sp, 8, RET_ADDR);
    for (i, &v) in slots.iter().enumerate() {
        ocerz_st(sp + 8 + 8 * i as u64, 8, v);
    }
    for i in slots.len()..slots.len() + 4 {
        ocerz_st(sp + 8 + 8 * i as u64, 8, 0xfeed_c0de_0000_0000 + i as u64);
    }
}

struct Call {
    cpu: Box<Cpu>,
    sp: u64,
    slots: Vec<u64>,
    want: Vec<u64>,
}

fn poisoned_cpu(mxcsr: u32) -> Box<Cpu> {
    let mut cpu = common::new_cpu();
    cpu.mxcsr = mxcsr;
    set_gpr(&mut cpu, RAX, RAX_POISON);
    for i in 0..16 {
        cpu.xmm.0[i].lo = XMM_LO_POISON + i as u64;
        cpu.xmm.0[i].hi = XMM_HI_POISON + i as u64;
    }
    cpu
}

/// A guest about to call with the scalar classes `cls`.
fn setup_call(cls: &[u8], edge: bool, mxcsr: u32) -> Call {
    let (mut ni, mut nf, mut nn) = (0, 0, 0);
    let mut cpu = poisoned_cpu(mxcsr);
    let mut slots = Vec::new();
    let mut want = Vec::new();
    for (i, &c) in cls.iter().enumerate() {
        let (w, raw) = match c {
            b'f' => {
                let b = if edge { EDGE_F[nf & 7] } else { arg_fbits(i) };
                (b.into(), garbage32(i) << 32 | u64::from(b))
            }
            b'd' => {
                let b = if edge { EDGE_D[nf & 7] } else { arg_dbits(i) };
                (b, b)
            }
            b'i' | b'u' => {
                let b = arg_bits32(i);
                (b.into(), garbage32(i) << 32 | u64::from(b))
            }
            b'b' | b'B' => {
                let b = if edge {
                    nn += 1;
                    EDGE_8[(nn - 1) & 7]
                } else {
                    arg_bits8(i)
                };
                (extend(c, b.into()), garbage_above(i, 8) | u64::from(b))
            }
            b'h' | b'H' => {
                let b = if edge {
                    nn += 1;
                    EDGE_16[(nn - 1) & 7]
                } else {
                    arg_bits16(i)
                };
                (extend(c, b.into()), garbage_above(i, 16) | u64::from(b))
            }
            b'p' => {
                let b = if edge && i & 1 == 0 {
                    0
                } else {
                    ptr_base() + 0x40 * (i as u64 + 1)
                };
                (b, b)
            }
            _ => (arg_bits64(i), arg_bits64(i)),
        };
        want.push(w);
        if is_fp(c) {
            if nf < 8 {
                cpu.xmm.0[nf].lo = raw;
                cpu.xmm.0[nf].hi = garbage64(i);
                nf += 1;
            } else {
                slots.push(raw);
            }
        } else if ni < 6 {
            set_gpr(&mut cpu, INT_REG[ni], raw);
            ni += 1;
        } else {
            slots.push(raw);
        }
    }
    let sp = stack_base() - 8;
    put_stack(sp, &slots);
    set_gpr(&mut cpu, RSP, sp);
    cpu.rip = TRAP_RIP;
    Call { cpu, sp, slots, want }
}

type Perform = unsafe fn(*const AbiSig, *const c_void, *mut Cpu) -> i32;

fn perform_with(p: Perform, sig: &AbiSig, f: *const (), cpu: &mut Cpu) -> i32 {
    // SAFETY: a parsed signature, the matching host function and a CPU set up for it.
    unsafe { p(sig, f.cast(), cpu) }
}

fn read_guest(sig: &AbiSig, cpu: &Cpu, call: &mut AbiCall) -> i32 {
    // SAFETY: a signature, the CPU and a writable record.
    unsafe { abi_read_guest(sig, cpu, call) }
}

fn frame_call(byte: u8) -> Box<AbiCall> {
    let mut c = Box::new(core::mem::MaybeUninit::<AbiCall>::uninit());
    // SAFETY: a record of integers and pointers, any bytes valid.
    unsafe {
        core::ptr::write_bytes(c.as_mut_ptr().cast::<u8>(), byte, size_of::<AbiCall>());
        Box::from_raw(Box::into_raw(c).cast::<AbiCall>())
    }
}

fn check_result(sig: &str, nullret: bool, cpu: &Cpu) {
    let rax = gpr(cpu, RAX);
    let xmm = cpu.xmm.0[0].lo;
    let want_rax = |w: u64| {
        check!(rax == w, "{sig}: rax is {rax:#x} after the crossing, want {w:#x}");
    };
    match sig.as_bytes()[0] {
        b'v' => {}
        b'i' => {
            check!(
                rax as u32 == RES_I as u32,
                "{sig}: eax is {:#x}, want {RES_I:#x}",
                rax as u32
            );
        }
        b'u' => {
            check!(rax as u32 == RES_U, "{sig}: eax is {:#x}, want {RES_U:#x}", rax as u32);
        }
        b'b' => want_rax(i64::from(RES_I8) as u64),
        b'B' => want_rax(RES_U8.into()),
        b'h' => want_rax(i64::from(RES_I16) as u64),
        b'H' => want_rax(RES_U16.into()),
        b'l' => want_rax(RES_L as u64),
        b'L' => want_rax(RES_LU),
        b'p' => want_rax(if nullret { 0 } else { res_ptr() as u64 }),
        b'f' => {
            check!(
                xmm as u32 == RES_FBITS,
                "{sig}: xmm0 holds {:#x}, want the float {RES_FBITS:#x}",
                xmm as u32
            );
        }
        b'd' => {
            check!(
                xmm == RES_DBITS,
                "{sig}: xmm0 holds {xmm:#x}, want the double {RES_DBITS:#x}"
            );
        }
        c => {
            check!(false, "{sig}: the test does not know result class '{}'", c as char);
        }
    }
}

fn check_slots(sig: &str, sp: u64, slots: &[u64]) {
    for (i, &v) in slots.iter().enumerate() {
        let got = ld(sp + 8 + 8 * i as u64, 8);
        check!(
            got == v,
            "{sig}: the crossing changed guest stack slot {i} from {v:#x} to {got:#x}"
        );
    }
}

fn run_case_with(c: &Case, perform: Perform, mxcsr: u32) {
    let s = c.sig;
    let Some(cls) = sig_classes(s) else {
        check!(false, "{s}: the test's own table entry is not a signature");
        return;
    };
    let (r, sig) = parse(s.as_bytes());
    check!(r == OK, "{s}: abi_parse returned {r}");
    if r != OK {
        return;
    }
    check!(
        sig.ret as u8 == s.as_bytes()[0],
        "{s}: parsed result class '{}'",
        ch(sig.ret)
    );
    check!(
        sig.nargs as usize == cls.len(),
        "{s}: parsed {} arguments, want {}",
        sig.nargs,
        cls.len()
    );
    if sig.nargs as usize != cls.len() {
        return;
    }
    for (i, &k) in cls.iter().enumerate() {
        check!(
            sig.arg[i] as u8 == k,
            "{s}: parsed argument {i} as '{}', want '{}'",
            ch(sig.arg[i]),
            k as char
        );
    }
    *record() = Record {
        words: [0; REC_MAX],
        n: -1,
        entered: 0,
        fpcr_in: !0,
    };
    DEREF.store(0, Relaxed);
    let mut call = setup_call(cls, c.edge, mxcsr);
    apply_mxcsr_round(call.cpu.mxcsr);
    let before = rd_fpcr();
    let r = perform_with(perform, &sig, c.f, &mut call.cpu);
    let after = rd_fpcr();
    check!(r == OK, "{s}: abi_perform returned {r}");
    let (words, n, entered, fpcr_in) = {
        let r = record();
        (r.words, r.n, r.entered, r.fpcr_in)
    };
    check!(entered == 1, "{s}: the host function ran {entered} times, want once");
    if entered != 1 {
        return;
    }
    check!(
        n == cls.len() as i64,
        "{s}: the host function saw {n} arguments, want {}",
        cls.len()
    );
    for (i, &w) in call.want.iter().enumerate().take(n.max(0) as usize) {
        let k = cls[i] as char;
        check!(
            words[i] == w,
            "{s}: argument {i} (class '{k}') arrived as {:#x}, want {w:#x}",
            words[i]
        );
    }
    check!(
        after == before,
        "{s}: fpcr is {after:#x} after the crossing, want the guest's {before:#x}"
    );
    check!(
        (fpcr_in >> 22) & 3 == 0,
        "{s}: the host function ran with rounding mode {}",
        (fpcr_in >> 22) & 3
    );
    check!(
        call.cpu.mxcsr == mxcsr,
        "{s}: mxcsr is {:#x} after the crossing, want {mxcsr:#x}",
        call.cpu.mxcsr
    );
    check_result(s, c.nullret, &call.cpu);
    check!(
        call.cpu.rip == RET_ADDR,
        "{s}: rip is {:#x} after the crossing",
        call.cpu.rip
    );
    let rsp = gpr(&call.cpu, RSP);
    check!(rsp == call.sp + 8, "{s}: rsp is {rsp:#x}, want {:#x}", call.sp + 8);
    check_slots(s, call.sp, &call.slots);
}

fn run_case(c: &Case) {
    run_case_with(c, abi_perform, MXCSR_DEFAULT);
}

fn check_host_map(notation: &str, xi: &[usize], vi: &[usize]) {
    let Some(cls) = sig_classes(notation) else {
        check!(false, "{notation}: the test's own entry is not a signature");
        return;
    };
    let (r, sig) = parse(notation.as_bytes());
    check!(r == OK, "{notation}: abi_parse returned {r}");
    if r != OK {
        return;
    }
    let s = setup_call(cls, false, MXCSR_DEFAULT);
    let mut call = frame_call(0);
    let r = read_guest(&sig, &s.cpu, &mut call);
    check!(r == OK, "{notation}: abi_read_guest returned {r}");
    if r != OK {
        return;
    }
    for (i, &a) in xi.iter().enumerate() {
        check!(
            call.x[i] == s.want[a],
            "{notation}: x{i} holds {:#x}, want argument {a}'s {:#x}",
            call.x[i],
            s.want[a]
        );
    }
    for (i, &a) in vi.iter().enumerate() {
        check!(
            call.v[i] == s.want[a],
            "{notation}: v{i} holds {:#x}, want argument {a}'s {:#x}",
            call.v[i],
            s.want[a]
        );
    }
    check!(
        call.nstack == 0,
        "{notation}: the host side spilled {} arguments",
        call.nstack
    );
}

fn test_host_registers() {
    check_host_map("L(LLLLLL)", &[0, 1, 2, 3, 4, 5], &[]);
    check_host_map("d(dddddddd)", &[], &[0, 1, 2, 3, 4, 5, 6, 7]);
    check_host_map("L(LdLdLdLd)", &[0, 2, 4, 6], &[1, 3, 5, 7]);
    check_host_map("L(ddddLLLLLLLL)", &[4, 5, 6, 7, 8, 9, 10, 11], &[0, 1, 2, 3]);
    check_host_map("L(bBhHbBhH)", &[0, 1, 2, 3, 4, 5, 6, 7], &[]);
    check_host_map("B(dbdBdhdH)", &[1, 3, 5, 7], &[0, 2, 4, 6]);
}

fn call_stack_bytes(call: &AbiCall) -> &[u8] {
    // SAFETY: the record's stack words as bytes.
    unsafe { core::slice::from_raw_parts(call.stack.as_ptr().cast(), size_of_val(&call.stack)) }
}

/// `place` is (argument, byte offset, size).
fn check_host_stack(notation: &str, place: &[(usize, usize, usize)], nstack: i32) {
    let cls = sig_classes(notation);
    let (r, sig) = parse(notation.as_bytes());
    check!(cls.is_some() && r == OK, "{notation}: abi_parse returned {r}");
    let Some(cls) = cls.filter(|_| r == OK) else { return };
    for edge in [false, true] {
        let s = setup_call(cls, edge, MXCSR_DEFAULT);
        let mut call = frame_call(0x5a);
        let r = read_guest(&sig, &s.cpu, &mut call);
        check!(r == OK, "{notation}: abi_read_guest returned {r}");
        if r != OK {
            return;
        }
        let got = call_stack_bytes(&call);
        let mut expect = vec![0u8; got.len()];
        for &(arg, at, size) in place {
            expect[at..at + size].copy_from_slice(&s.want[arg].to_le_bytes()[..size]);
        }
        check!(
            call.nstack == nstack,
            "{notation}: the host side spilled {} eightbytes, want {nstack}",
            call.nstack
        );
        for (k, (&g, &e)) in got.iter().zip(&expect).enumerate() {
            check!(
                g == e,
                "{notation} (edge {edge}): host stack byte {k} is {g:#x}, want {e:#x}"
            );
        }
    }
}

fn test_host_stack() {
    let mix = [(8, 0, 1), (9, 2, 2), (10, 4, 1), (11, 6, 2), (12, 8, 4)];
    let align = [(8, 0, 1), (9, 4, 4), (10, 8, 1), (11, 16, 8), (12, 24, 2), (13, 32, 8)];
    let all = [
        (8, 0, 1),
        (9, 2, 2),
        (10, 4, 1),
        (11, 6, 2),
        (12, 8, 1),
        (13, 10, 2),
        (14, 12, 1),
        (15, 14, 2),
    ];
    check_host_stack("l(iiiiiiiibhBHi)", &mix, 2);
    check_host_stack("L(LLLLLLLLbiBlhL)", &align, 5);
    check_host_stack("h(bhBHbhBHbhBHbhBH)", &all, 2);
    check_host_stack("H(fffffffffhBbHlBh)", &[(8, 0, 4)], 1);
}

/// Crosses with the integer registers and stack slots given: rax.
fn narrow_call(notation: &str, f: *const (), reg: &[u64], slots: &[u64]) -> u64 {
    let (r, sig) = parse(notation.as_bytes());
    check!(r == OK, "{notation}: abi_parse returned {r}");
    if r != OK {
        return RAX_POISON;
    }
    let mut cpu = common::new_cpu();
    cpu.mxcsr = MXCSR_DEFAULT;
    set_gpr(&mut cpu, RAX, RAX_POISON);
    for (&r, &v) in INT_REG.iter().zip(reg) {
        set_gpr(&mut cpu, r, v);
    }
    let sp = stack_base() - 8;
    ocerz_st(sp, 8, RET_ADDR);
    for (i, &v) in slots.iter().enumerate() {
        ocerz_st(sp + 8 + 8 * i as u64, 8, v);
    }
    set_gpr(&mut cpu, RSP, sp);
    cpu.rip = TRAP_RIP;
    record().entered = 0;
    let r = perform_with(abi_perform, &sig, f, &mut cpu);
    let entered = record().entered;
    check!(
        r == OK && entered == 1,
        "{notation}: abi_perform returned {r} and ran the host function {entered} times"
    );
    check!(
        cpu.rip == RET_ADDR && gpr(&cpu, RSP) == sp + 8,
        "{notation}: rip {:#x} rsp wrong",
        cpu.rip
    );
    gpr(&cpu, RAX)
}

fn test_narrow_native() {
    let (eb, ebu) = (echo_b as *const (), echo_B as *const ());
    let (eh, ehu) = (echo_h as *const (), echo_H as *const ());
    let echo: [(&str, *const (), u64, u64); 10] = [
        ("B(B)", ebu, 0xdead_beef_cafe_12ff, 0xff),
        ("b(b)", eb, 0xdead_beef_cafe_12ff, u64::MAX),
        ("B(B)", ebu, 0xdead_beef_cafe_1280, 0x80),
        ("b(b)", eb, 0xdead_beef_cafe_1280, 0xffff_ffff_ffff_ff80),
        ("b(b)", eb, 0xdead_beef_cafe_807f, 0x7f),
        ("H(H)", ehu, 0xdead_beef_cafe_80ff, 0x80ff),
        ("h(h)", eh, 0xdead_beef_cafe_80ff, 0xffff_ffff_ffff_80ff),
        ("H(H)", ehu, 0xdead_beef_0000_8000, 0x8000),
        ("h(h)", eh, 0xdead_beef_0000_8000, 0xffff_ffff_ffff_8000),
        ("h(h)", eh, 0xdead_beef_caff_7fff, 0x7fff),
    ];
    for (s, f, input, out) in echo {
        let got = narrow_call(s, f, &[input], &[]);
        check!(got == out, "{s}: passed {input:#x}, left rax {got:#x}, want {out:#x}");
    }
    for (s, out) in [
        ("b()", 0xffff_ffff_ffff_ff80),
        ("B()", 0x80),
        ("h()", 0xffff_ffff_ffff_8080),
        ("H()", 0x8080),
    ] {
        let got = narrow_call(s, garbage_result as *const (), &[], &[]);
        check!(
            got == out,
            "{s}: left rax {got:#x}, want only the low bits extended, {out:#x}"
        );
    }
    let sum_reg = [
        0xdead_beef_cafe_12ffu64,
        0xdead_beef_cafe_8001,
        0x0123_4567_89ab_cdfe,
        0xfedc_ba98_7654_8001,
    ];
    let want = i64::from(sum_reg[0] as i8)
        + 3 * i64::from(sum_reg[1] as i16)
        + 5 * i64::from(sum_reg[2] as u8)
        + 7 * i64::from(sum_reg[3] as u16);
    let got = narrow_call("l(bhBH)", sum_bhBH as *const (), &sum_reg, &[]);
    check!(
        got == want as u64,
        "l(bhBH): a host checksum returned {}, want {want}",
        got as i64
    );

    let spill_reg = [
        0xdead_beef_8000_0001u64,
        0x0123_4567_0000_0002,
        0xffff_ffff_7fff_fffd,
        0x0000_0001_ffff_fffc,
        0xa5a5_a5a5_8000_0005,
        0x5a5a_5a5a_0000_0006,
    ];
    let s = [
        0xdead_beef_8000_0007u64,
        0xfeed_face_ffff_fff8,
        0xdead_beef_cafe_12fe,
        0xdead_beef_cafe_8002,
        0xdead_beef_cafe_12fe,
        0xdead_beef_cafe_8002,
        0xdead_beef_8000_0009,
    ];
    let mut want: i64 = spill_reg
        .iter()
        .zip(1i64..)
        .map(|(&r, k)| k * i64::from(r as i32))
        .sum();
    want += 7 * i64::from(s[0] as i32)
        + 8 * i64::from(s[1] as i32)
        + 11 * i64::from(s[2] as i8)
        + 13 * i64::from(s[3] as i16)
        + 17 * i64::from(s[4] as u8)
        + 19 * i64::from(s[5] as u16)
        + 23 * i64::from(s[6] as i32);
    let got = narrow_call("l(iiiiiiiibhBHi)", sum_spill as *const (), &spill_reg, &s);
    check!(
        got == want as u64,
        "l(iiiiiiiibhBHi): a host checksum returned {}, want {want}",
        got as i64
    );
}

fn test_accept_classes() {
    let scalar = b"bBhHiulLTpfd";
    for r in 0..=scalar.len() {
        for &a in scalar {
            let n = [*scalar.get(r).unwrap_or(&b'v'), b'(', a, b')'];
            let (rc, sig) = parse(&n);
            check!(
                rc == OK && sig.ret as u8 == n[0] && sig.nargs == 1 && sig.arg[0] as u8 == a,
                "abi_parse(\"{}\") returned {rc} with result '{}' and {} argument(s)",
                String::from_utf8_lossy(&n),
                ch(sig.ret),
                sig.nargs
            );
        }
    }
}

fn test_long_double_parse() {
    for s in ["D(D)", "D(pp)", "i(DD)", "v(pDiD)", "l(D)"] {
        check!(parse(s.as_bytes()).0 == OK, "abi_parse(\"{s}\") refused a long double");
    }
}

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_timebase_info(info: *mut Timebase) -> i32;
}

fn test_dispatch_time() {
    let (mono, wall) = (1u64 << 63, 1u64 << 62);
    let mut tb = Timebase { numer: 1, denom: 1 };
    // SAFETY: a writable record.
    unsafe { mach_timebase_info(&mut tb) };
    let ns = 123_456_789_000u64;
    let ticks = (u128::from(ns) * u128::from(tb.denom) / u128::from(tb.numer)) as u64;
    let walltime = -1_700_000_000_123_456_789i64 as u64;
    let (host, guest) = (abi_dtime_to_host, abi_dtime_to_guest);
    check!(host(0) == 0 && guest(0) == 0, "DISPATCH_TIME_NOW crosses unchanged");
    check!(
        host(!0) == !0 && guest(!0) == !0,
        "DISPATCH_TIME_FOREVER crosses unchanged"
    );
    check!(host(!1) == !1, "DISPATCH_WALLTIME_NOW crosses unchanged");
    check!(
        host(walltime) == walltime && guest(walltime) == walltime,
        "a wall-clock time crosses unchanged"
    );
    check!(
        host(ns) == ticks,
        "an uptime of {ns} ns is {ticks} host ticks, got {}",
        host(ns)
    );
    check!(host(ns | mono) == ticks | mono, "a continuous time keeps its clock bit");
    check!(
        guest(ticks) == (u128::from(ticks) * u128::from(tb.numer) / u128::from(tb.denom)) as u64,
        "ticks to ns"
    );
    check!(
        host(wall - 1) & wall == 0 && guest(wall - 1) & wall == 0,
        "the largest value spills into the clock bits"
    );

    let rax = narrow_call("T(T)", fn_dtime as *const (), &[ns | mono], &[]);
    let seen = DTIME_SEEN.load(Relaxed);
    check!(
        seen == ticks | mono,
        "T(T): the host was handed {seen:#x}, want {:#x}",
        ticks | mono
    );
    check!(rax == guest((ticks | mono) + 1000), "T(T): the guest got {rax:#x} back");
    let rax = narrow_call("T(LLLLLLLT)", fn_dtime8 as *const (), &[1, 2, 3, 4, 5, 6], &[7, ns]);
    let seen = DTIME_SEEN.load(Relaxed);
    check!(
        seen == ticks,
        "T(LLLLLLLT): a stacked T reached the host as {seen:#x}, want {ticks:#x}"
    );
    check!(rax == guest(ticks + 28), "T(LLLLLLLT): the guest got {rax:#x} back");
}

fn small_case() -> Case {
    case("d(dd)", fn_D2 as *const (), false, false)
}

fn test_rounding() {
    let wide = case("l(LdLdLdLdLdLdLddd)", fn_7I9D as *const (), false, false);
    let fpcr_rmode = [0, 2, 1, 3];
    for (rc, want) in fpcr_rmode.into_iter().enumerate() {
        let mxcsr = MXCSR_DEFAULT | (rc as u32) << 13;
        apply_mxcsr_round(mxcsr);
        let got = (rd_fpcr() >> 22) & 3;
        check!(
            got == want,
            "mxcsr rounding {rc} drove fpcr rounding mode {got}, want {want}"
        );
        run_case_with(&small_case(), abi_perform, mxcsr);
        run_case_with(&wide, abi_perform, mxcsr);
    }
    apply_mxcsr_round(MXCSR_DEFAULT);
}

fn indep_register_only(cls: &[u8], ret: u8) -> bool {
    if !b"vbBhHiulLTpfd".contains(&ret) {
        return false;
    }
    let scalars = cls.iter().all(|c| b"bBhHiulLTpfd".contains(c));
    let nf = cls.iter().filter(|&&c| is_fp(c)).count();
    scalars && nf <= 8 && cls.len() - nf <= 6
}

fn register_only(sig: &AbiSig) -> i32 {
    // SAFETY: a parsed signature.
    unsafe { abi_register_only(sig) }
}

fn xmm_contract(sig: &AbiSig) -> (u16, u16) {
    let (mut i, mut o) = (0xeeee, 0xeeee);
    // SAFETY: a parsed signature and two writable masks.
    unsafe { abi_xmm_contract(sig, &mut i, &mut o) };
    (i, o)
}

fn test_register_lane() {
    let mut lane = 0;
    for c in cases() {
        let Some(cls) = sig_classes(c.sig) else { continue };
        let (r, sig) = parse(c.sig.as_bytes());
        if r != OK {
            continue;
        }
        let expect = indep_register_only(cls, c.sig.as_bytes()[0]);
        let got = register_only(&sig);
        check!(
            got == i32::from(expect),
            "{}: abi_register_only answered {got}, want {expect}",
            c.sig
        );
        if !expect {
            continue;
        }
        run_case_with(&c, abi_perform_registers, MXCSR_DEFAULT);
        lane += 1;
    }
    check!(
        lane >= 20,
        "only {lane} signatures took the register path, so it is barely tested"
    );

    for rc in 0..4u32 {
        let mxcsr = MXCSR_DEFAULT | rc << 13;
        apply_mxcsr_round(mxcsr);
        let mask = ABI_ROUND_MASK;
        check!(
            rd_fpcr() & mask == abi_round_of_mxcsr(mxcsr),
            "mxcsr rounding {rc}: abi_round_of_mxcsr disagrees"
        );
        let before = rd_fpcr();
        let got = abi_round_swap(ABI_ROUND_NEAREST);
        let inside = rd_fpcr();
        check!(
            got == before,
            "mxcsr rounding {rc}: abi_round_swap returned {got:#x}, want {before:#x}"
        );
        check!(
            inside == before & !mask,
            "mxcsr rounding {rc}: fpcr is {inside:#x} inside the swap"
        );
        abi_round_swap(got & mask);
        let back = rd_fpcr();
        check!(
            back == before,
            "mxcsr rounding {rc}: fpcr is {back:#x} after swapping back, want {before:#x}"
        );

        run_case_with(&small_case(), abi_perform_registers, mxcsr);

        for s in ["v()", "v(LLLLLLL)"] {
            let cls = sig_classes(s);
            let (r, sig) = parse(s.as_bytes());
            let Some(cls) = cls.filter(|_| r == OK) else {
                check!(false, "{s}: the test's own rounding signature does not parse");
                continue;
            };
            {
                let mut r = record();
                r.entered = 0;
                r.fpcr_in = !0;
            }
            let mut call = setup_call(cls, false, MXCSR_DEFAULT);
            apply_mxcsr_round(mxcsr);
            let before = rd_fpcr();
            let r = perform_with(abi_perform, &sig, fn_ROUNDZ as *const (), &mut call.cpu);
            let after = rd_fpcr();
            let (entered, fpcr_in) = {
                let r = record();
                (r.entered, r.fpcr_in)
            };
            check!(
                r == OK && entered == 1,
                "{s} under rounding {rc}: returned {r}, ran {entered} times"
            );
            check!(
                (fpcr_in >> 22) & 3 == 0,
                "{s} under rounding {rc}: the callee ran rounding {}",
                (fpcr_in >> 22) & 3
            );
            check!(
                after == before,
                "{s} under rounding {rc}: left fpcr {after:#x}, want {before:#x}"
            );
            check!(
                call.cpu.rip == RET_ADDR,
                "{s} under rounding {rc}: rip is {:#x}",
                call.cpu.rip
            );
        }
    }
    apply_mxcsr_round(MXCSR_DEFAULT);

    for (s, win, wout) in [
        ("v()", 0x00, 0x0),
        ("i(pp)", 0x00, 0x0),
        ("d(d)", 0x01, 0x1),
        ("f(if)", 0x01, 0x1),
        ("d(dLdLd)", 0x07, 0x1),
        ("L(pLpdd)", 0x03, 0x0),
        ("v(ddddddddd)", 0xff, 0x0),
        ("v(p{dd})", 0xff, 0x0),
        ("{LL}(dL)", 0x01, 0x3),
        ("p(ppLLc{i(pp)})", 0x00, 0x0),
    ] {
        let (r, sig) = parse(s.as_bytes());
        if r != OK {
            check!(false, "{s}: the test's own contract signature does not parse");
            continue;
        }
        let (i, o) = xmm_contract(&sig);
        check!(
            i == win && o == wout,
            "{s}: abi_xmm_contract gives read {i:#x} written {o:#x}"
        );
    }
}

fn test_reject_parse() {
    for s in BAD_SIGS {
        check!(
            parse(s.to_bytes()).0 != OK,
            "abi_parse({s:?}) accepted a notation it does not support"
        );
    }
}

fn chars<const N: usize>(s: &[u8]) -> [c_char; N] {
    core::array::from_fn(|i| s.get(i).map_or(0, |&c| c as c_char))
}

fn bad(ret: u8, args: &[u8], nargs: i32) -> AbiSig {
    AbiSig {
        ret: ret as c_char,
        arg: chars(args),
        nargs,
        ..AbiSig::default()
    }
}

fn layout(size: u16, align: u8, member: &[u8], offset: &[u8]) -> AbiStruct {
    AbiStruct {
        size,
        align,
        nmember: member.len() as u8,
        member: chars(member),
        offset: core::array::from_fn(|i| offset.get(i).copied().unwrap_or(0)),
    }
}

fn bad_calls() -> Vec<AbiSig> {
    let ret = |s: AbiStruct| {
        let mut c = bad(b'{', b"", 0);
        c.ret_struct = s;
        c
    };
    let arg = |s: AbiStruct| {
        let mut c = bad(b'v', b"{", 1);
        c.arg_struct[0] = s;
        c
    };
    let mut too_many = layout(136, 8, b"", b"");
    too_many.nmember = ABI_STRUCT_MEMBERS as u8 + 1;
    let mut nested = bad(b'v', b"p{", 2);
    nested.arg_struct[1] = layout(4, 4, b"{", b"");
    vec![
        bad(b'i', b"s", 1),
        bad(b's', b"", 0),
        bad(b'S', b"p", 1),
        bad(b'i', b"v", 1),
        bad(b'v', b"pS", 2),
        bad(b'v', b"{", 1),
        bad(b'i', b"p", ABI_MAX_ARGS as i32 + 1),
        bad(b'{', b"", 0),
        ret(layout(8, 8, b"c", b"")),
        ret(layout(24, 8, b"LLL", &[0, 8, 8])),
        arg(layout(16, 8, b"dd", &[0, 4])),
        arg(layout(16, 8, b"d", b"")),
        arg(layout(8, 4, b"ii", &[0, 2])),
        arg(layout(8, 8, b"v", b"")),
        arg(layout(8, 4, b"d", b"")),
        arg(layout(8, 8, b"dd", &[0, 8])),
        arg(layout(264, 8, b"d", b"")),
        arg(layout(12, 4, b"ff", &[0, 4])),
        arg(too_many),
        nested,
    ]
}

fn test_reject_perform() {
    for sig in bad_calls() {
        record().entered = 0;
        let mut s = setup_call(b"", false, MXCSR_DEFAULT);
        let mut call = frame_call(0);
        let what = format!("result '{}', first argument '{}'", ch(sig.ret), ch(sig.arg[0]));
        check!(
            read_guest(&sig, &s.cpu, &mut call) != OK,
            "abi_read_guest read a bad signature: {what}"
        );
        let r = perform_with(abi_perform, &sig, fn_V0 as *const (), &mut s.cpu);
        check!(r != OK, "abi_perform ran a bad signature: {what}");
        let entered = record().entered;
        check!(
            entered == 0,
            "abi_perform called the host function for a rejected signature: {what}"
        );
        check!(
            s.cpu.rip == TRAP_RIP,
            "a rejected signature moved rip to {:#x}",
            s.cpu.rip
        );
        check!(gpr(&s.cpu, RSP) == s.sp, "a rejected signature moved rsp");
        check!(gpr(&s.cpu, RAX) == RAX_POISON, "a rejected signature wrote rax");
    }
}

fn cls_size(c: u8) -> usize {
    match c {
        b'b' | b'B' => 1,
        b'h' | b'H' => 2,
        b'i' | b'u' | b'f' => 4,
        _ => 8,
    }
}

fn res_member_bits(c: u8, m: usize) -> u64 {
    let m64 = m as u64;
    match c {
        b'f' => u64::from(0x3dca_fe01u32.wrapping_add(m as u32 * 0x10101)),
        b'd' => 0x40dc_afe0_0000_0001 + m64 * 0x0101_0101,
        b'b' | b'B' => u64::from((0x91 + 3 * m) as u8),
        b'h' | b'H' => u64::from((0x9123 + 0x111 * m) as u16),
        b'i' | b'u' => u64::from(0x9abc_0123u32.wrapping_add(0x1011u32.wrapping_mul(m as u32))),
        b'p' => res_ptr() as u64 + 8 * m64,
        _ => 0x7e57_a11c_0000_0000 + m64 * 0x0001_0001_0001_0001,
    }
}

fn st_result_bytes(ty: i32) -> Vec<u8> {
    let t = &ST_TYPES[ty as usize];
    let mut out = vec![0; t.size];
    for (m, &c) in t.cls.iter().enumerate() {
        out[t.off[m]..t.off[m] + cls_size(c)].copy_from_slice(&res_member_bits(c, m).to_le_bytes()[..cls_size(c)]);
    }
    out
}

/// Fills `r` with the structure result of type `ty`.
fn st_result<T: Copy>(r: &mut T, ty: i32) {
    let bytes = st_result_bytes(ty);
    assert_eq!(bytes.len(), size_of::<T>());
    // SAFETY: a repr(C) record of integers, floats and pointers of that size.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), (r as *mut T).cast(), bytes.len()) };
}

fn member_bits(c: u8, arg: usize, m: usize, edge: bool, ne: &mut usize) -> u64 {
    let k = arg * 16 + m;
    let mut next = || {
        *ne += 1;
        (*ne - 1) & 7
    };
    match c {
        b'f' => u64::from(if edge { EDGE_F[next()] } else { arg_fbits(k) }),
        b'd' => {
            if edge {
                EDGE_D[next()]
            } else {
                arg_dbits(k)
            }
        }
        b'b' | b'B' => u64::from(if edge { EDGE_8[next()] } else { arg_bits8(k) }),
        b'h' | b'H' => u64::from(if edge { EDGE_16[next()] } else { arg_bits16(k) }),
        b'i' | b'u' => u64::from(arg_bits32(k)),
        b'p' => {
            if edge && k & 1 == 0 {
                0
            } else {
                ptr_base() + 0x40 * (k as u64 + 1)
            }
        }
        _ => arg_bits64(k),
    }
}

/// The System V eightbytes a structure travels in (0: in memory) and their classes.
fn sysv_class(t: &StType) -> (usize, [u8; 2]) {
    if t.size > 16 {
        return (0, [0; 2]);
    }
    let mut cls = [b'S'; 2];
    for (m, &c) in t.cls.iter().enumerate() {
        if !is_fp(c) {
            cls[t.off[m] / 8] = b'I';
        }
    }
    (t.size.div_ceil(8), cls)
}

fn hfa(t: &StType) -> bool {
    t.cls.len() <= 4 && is_fp(t.cls[0]) && t.cls.iter().all(|&c| c == t.cls[0])
}

fn word_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

struct StCall {
    cpu: Box<Cpu>,
    sp: u64,
    slots: Vec<u64>,
    want: Vec<u64>,
    bytes: Vec<[u8; STRUCT_BYTES]>,
    host: [u64; MAX_ARGS],
    ret_buf: u64,
}

fn st_setup(c: &StCase, edge: bool) -> StCall {
    let (mut ni, mut nf, mut ne) = (0, 0, 0);
    let mut cpu = poisoned_cpu(MXCSR_DEFAULT);
    for i in 0..16 {
        cpu.gpr[i] = garbage64(0x40 + i);
    }
    set_gpr(&mut cpu, RAX, RAX_POISON);
    let mut slots = Vec::new();
    let mut want = Vec::new();
    let mut structs = vec![[0u8; STRUCT_BYTES]; MAX_ARGS];
    let mut host = [0; MAX_ARGS];
    let mut ret_buf = 0;
    if c.ret == b'{' && ST_TYPES[c.ret_type as usize].size > 16 {
        ret_buf = scratch() + ST_RET_OFF;
        for k in 0..ST_RET_SPAN {
            ocerz_st(ret_buf + k as u64, 1, u64::from(0xe1 ^ k as u8));
        }
        set_gpr(&mut cpu, INT_REG[ni], ret_buf);
        ni += 1;
    }
    for (i, &a) in c.args.iter().enumerate() {
        if a != b'{' {
            let bits = member_bits(a, i, 15, edge, &mut ne);
            let raw = match a {
                b'f' | b'i' | b'u' => garbage32(i) << 32 | bits,
                b'b' | b'B' => garbage_above(i, 8) | bits,
                b'h' | b'H' => garbage_above(i, 16) | bits,
                _ => bits,
            };
            want.push(extend(a, bits));
            host[i] = if a == b'i' {
                i64::from(bits as u32 as i32) as u64
            } else {
                extend(a, bits)
            };
            if if is_fp(a) { nf < 8 } else { ni < 6 } {
                if is_fp(a) {
                    cpu.xmm.0[nf].lo = raw;
                    cpu.xmm.0[nf].hi = garbage64(i);
                    nf += 1;
                } else {
                    set_gpr(&mut cpu, INT_REG[ni], raw);
                    ni += 1;
                }
            } else {
                slots.push(raw);
            }
            continue;
        }
        let t = &ST_TYPES[c.types[i] as usize];
        let words = t.size.div_ceil(8);
        let (n, cls) = sysv_class(t);
        let bytes = &mut structs[i];
        for (m, &k) in t.cls.iter().enumerate() {
            let bits = member_bits(k, i, m, edge, &mut ne);
            want.push(extend(k, bits));
            bytes[t.off[m]..t.off[m] + cls_size(k)].copy_from_slice(&bits.to_le_bytes()[..cls_size(k)]);
        }
        let mut placed = *bytes;
        for (k, b) in placed.iter_mut().enumerate().take(words * 8).skip(t.size) {
            *b = 0xb0 | k as u8;
        }
        let need_i = cls[..n].iter().filter(|&&k| k == b'I').count();
        if n != 0 && ni + need_i <= 6 && nf + (n - need_i) <= 8 {
            for (k, &class) in cls[..n].iter().enumerate() {
                if class == b'I' {
                    set_gpr(&mut cpu, INT_REG[ni], word_at(&placed, 8 * k));
                    ni += 1;
                } else {
                    cpu.xmm.0[nf].lo = word_at(&placed, 8 * k);
                    cpu.xmm.0[nf].hi = garbage64(i + k);
                    nf += 1;
                }
            }
        } else {
            slots.extend((0..words).map(|k| word_at(&placed, 8 * k)));
        }
    }
    let sp = scratch() + ST_STACK_OFF - 8;
    put_stack(sp, &slots);
    set_gpr(&mut cpu, RSP, sp);
    cpu.rip = TRAP_RIP;
    StCall {
        cpu,
        sp,
        slots,
        want,
        bytes: structs,
        host,
        ret_buf,
    }
}

fn st_check_layout(sig: &str, what: &str, got: &AbiStruct, t: &StType) {
    check!(
        got.size as usize == t.size && got.align as usize == t.align && got.nmember as usize == t.cls.len(),
        "{sig}: {what} parsed as {} bytes aligned to {} with {} members, but the compiler lays {} out as {} bytes \
         aligned to {} with {}",
        got.size,
        got.align,
        got.nmember,
        t.notation,
        t.size,
        t.align,
        t.cls.len()
    );
    for (m, &c) in t.cls.iter().enumerate().take(got.nmember as usize) {
        check!(
            got.member[m] as u8 == c && got.offset[m] as usize == t.off[m],
            "{sig}: {what} member {m} parsed as '{}' at {}, but the compiler puts '{}' at {}",
            ch(got.member[m]),
            got.offset[m],
            c as char,
            t.off[m]
        );
    }
}

fn st_check_result(c: &StCase, s: &StCall) {
    if c.ret != b'{' {
        check_result(c.sig, false, &s.cpu);
        return;
    }
    let sig = c.sig;
    let t = &ST_TYPES[c.ret_type as usize];
    let want = st_result_bytes(c.ret_type);
    let mut got = [0u8; ST_RET_SPAN];
    let (n, cls) = sysv_class(t);
    if n == 0 {
        let rax = gpr(&s.cpu, RAX);
        check!(
            rax == s.ret_buf,
            "{sig}: rax is {rax:#x} after a MEMORY result, want {:#x}",
            s.ret_buf
        );
        for (k, b) in got.iter_mut().enumerate() {
            *b = ld(s.ret_buf + k as u64, 1) as u8;
        }
        let past = (t.size..ST_RET_SPAN).find(|&k| got[k] != 0xe1 ^ k as u8);
        check!(
            past.is_none(),
            "{sig}: the crossing wrote byte {past:?} past the {}-byte structure",
            t.size
        );
    } else {
        let (mut ri, mut si) = (0, 0);
        for (k, &class) in cls[..n].iter().enumerate() {
            let w = if class == b'I' {
                ri += 1;
                gpr(&s.cpu, if ri == 1 { RAX } else { RDX })
            } else {
                let x = s.cpu.xmm.0[si];
                check!(
                    x.hi == 0,
                    "{sig}: xmm{si}'s upper half is {:#x} after a structure result",
                    x.hi
                );
                si += 1;
                x.lo
            };
            got[8 * k..8 * k + 8].copy_from_slice(&w.to_le_bytes());
        }
    }
    for (m, &k) in t.cls.iter().enumerate() {
        let r = t.off[m]..t.off[m] + cls_size(k);
        let (g, w) = (&got[r.clone()], &want[r]);
        check!(
            g == w,
            "{sig}: result member {m} ('{}') reached the guest as {g:02x?}, want {w:02x?}",
            k as char
        );
    }
}

fn st_run(c: &StCase, edge: bool) {
    let s = c.sig;
    let (r, sig) = parse(s.as_bytes());
    check!(r == OK, "{s}: abi_parse returned {r}");
    if r != OK {
        return;
    }
    check!(
        sig.ret as u8 == c.ret && sig.nargs as usize == c.args.len(),
        "{s}: parsed result '{}' and {} arguments",
        ch(sig.ret),
        sig.nargs
    );
    if sig.nargs as usize != c.args.len() {
        return;
    }
    if c.ret == b'{' {
        st_check_layout(s, "the result", &sig.ret_struct, &ST_TYPES[c.ret_type as usize]);
    }
    for (i, &a) in c.args.iter().enumerate() {
        check!(
            sig.arg[i] as u8 == a,
            "{s}: parsed argument {i} as '{}', want '{}'",
            ch(sig.arg[i]),
            a as char
        );
        if a == b'{' {
            st_check_layout(
                s,
                &format!("argument {i}"),
                &sig.arg_struct[i],
                &ST_TYPES[c.types[i] as usize],
            );
        }
    }
    *record() = Record {
        words: [0; REC_MAX],
        n: -1,
        entered: 0,
        fpcr_in: 0,
    };
    let mut call = st_setup(c, edge);
    apply_mxcsr_round(call.cpu.mxcsr);
    let r = perform_with(abi_perform, &sig, c.f, &mut call.cpu);
    check!(r == OK, "{s}: abi_perform returned {r}");
    let (words, n, entered) = {
        let r = record();
        (r.words, r.n, r.entered)
    };
    check!(entered == 1, "{s}: the host function ran {entered} times, want once");
    if entered != 1 {
        return;
    }
    check!(
        n == call.want.len() as i64,
        "{s}: the host function recorded {n} values, want {}",
        call.want.len()
    );
    for (i, &w) in call.want.iter().enumerate().take(n.clamp(0, REC_MAX as i64) as usize) {
        check!(
            words[i] == w,
            "{s} (edge {edge}): value {i} the host read is {:#x}, want {w:#x}",
            words[i]
        );
    }
    st_check_result(c, &call);
    let rsp = gpr(&call.cpu, RSP);
    check!(
        call.cpu.rip == RET_ADDR && rsp == call.sp + 8,
        "{s}: rip {:#x} rsp {rsp:#x}",
        call.cpu.rip
    );
    check_slots(s, call.sp, &call.slots);
}

fn test_structs() {
    for c in st_cases() {
        st_run(&c, false);
        st_run(&c, true);
    }
}

fn st_check_copy(sig: &str, c: &StCase, s: &StCall, arg: usize, ptr: u64, call: &AbiCall) {
    let t = &ST_TYPES[c.types[arg] as usize];
    let lo = (call as *const AbiCall) as u64;
    let hi = lo + size_of::<AbiCall>() as u64;
    let inside = ptr >= lo && ptr + t.size as u64 <= hi;
    check!(
        inside,
        "{sig}: argument {arg} reaches the host as {ptr:#x}, not a copy inside the AbiCall"
    );
    if inside {
        // SAFETY: inside the call record.
        let got = unsafe { core::slice::from_raw_parts(ptr as *const u8, t.size) };
        check!(
            got == &s.bytes[arg][..t.size],
            "{sig}: the copy of argument {arg} does not hold its bytes"
        );
    }
}

/// `put` is (kind, register or byte offset, argument, part).
fn st_frame(cases: &[StCase], notation: &str, put: &[(u8, usize, usize, usize)], nstack: i32) {
    let c = cases.iter().find(|c| c.sig == notation);
    check!(
        c.is_some(),
        "{notation}: the frame table names a signature with no generated case"
    );
    let Some(c) = c else { return };
    let (r, sig) = parse(c.sig.as_bytes());
    check!(r == OK, "{notation}: abi_parse returned {r}");
    if r != OK {
        return;
    }
    let s = st_setup(c, false);
    let mut call = frame_call(0x5a);
    let r = read_guest(&sig, &s.cpu, &mut call);
    check!(r == OK, "{notation}: abi_read_guest returned {r}");
    if r != OK {
        return;
    }
    let mut expect = vec![0u8; call_stack_bytes(&call).len()];
    for &(kind, at, arg, part) in put {
        let t = (c.args[arg] == b'{').then(|| &ST_TYPES[c.types[arg] as usize]);
        let bytes = &s.bytes[arg];
        match kind {
            b'x' => {
                let w = if t.is_some() {
                    word_at(bytes, 8 * part)
                } else {
                    s.host[arg]
                };
                check!(
                    call.x[at] == w,
                    "{notation}: x{at} holds {:#x}, want {w:#x} from argument {arg}",
                    call.x[at]
                );
            }
            b'v' => {
                let w = match t {
                    Some(t) => {
                        let mut w = [0u8; 8];
                        let n = cls_size(t.cls[part]);
                        w[..n].copy_from_slice(&bytes[t.off[part]..t.off[part] + n]);
                        u64::from_le_bytes(w)
                    }
                    None => s.host[arg],
                };
                check!(
                    call.v[at] == w,
                    "{notation}: v{at} holds {:#x}, want {w:#x} from argument {arg}",
                    call.v[at]
                );
            }
            b's' => match t {
                Some(t) => {
                    let n = if hfa(t) { t.size } else { t.size.div_ceil(8) * 8 };
                    expect[at..at + n].copy_from_slice(&bytes[..n]);
                }
                None => {
                    let n = cls_size(c.args[arg]);
                    expect[at..at + n].copy_from_slice(&s.host[arg].to_le_bytes()[..n]);
                }
            },
            b'P' => st_check_copy(notation, c, &s, arg, call.x[at], &call),
            b'Q' => {
                let w = word_at(call_stack_bytes(&call), at);
                st_check_copy(notation, c, &s, arg, w, &call);
                expect[at..at + 8].copy_from_slice(&w.to_le_bytes());
            }
            _ => {
                check!(
                    false,
                    "{notation}: the frame table has a placement of kind '{}'",
                    kind as char
                );
            }
        }
    }
    check!(
        call.nstack == nstack,
        "{notation}: the host side stacked {} eightbytes, want {nstack}",
        call.nstack
    );
    for (k, (&g, &e)) in call_stack_bytes(&call).iter().zip(&expect).enumerate() {
        check!(g == e, "{notation}: host stack byte {k} is {g:#x}, want {e:#x}");
    }
    let own = call.ret.as_ptr() as u64;
    if c.ret == b'{' && ST_TYPES[c.ret_type as usize].size > 16 && !hfa(&ST_TYPES[c.ret_type as usize]) {
        check!(
            call.x8 as u64 == own,
            "{notation}: x8 is {:p}, want the AbiCall's own result buffer",
            call.x8
        );
    } else {
        check!(
            call.x8.is_null(),
            "{notation}: x8 is {:p} for a result that does not use it",
            call.x8
        );
    }
}

fn test_struct_parse() {
    for s in STRUCT_ACCEPT {
        let r = parse(s.to_bytes()).0;
        check!(r == OK, "abi_parse({s:?}) returned {r}");
    }
    for s in STRUCT_REJECT {
        check!(
            parse(s.to_bytes()).0 != OK,
            "abi_parse({s:?}) accepted a structure notation that is not well formed"
        );
    }
}

fn test_block_parse() {
    for (s, ret, ret_cb, nargs, karg, cb) in BLOCK_ACCEPT {
        let (r, sig) = parse(s.to_bytes());
        let got_cb = if sig.ret as u8 == b'k' {
            text(&sig.ret_cb)
        } else {
            String::new()
        };
        check!(
            r == OK && sig.ret as u8 == ret && sig.nargs == nargs && got_cb == ret_cb,
            "abi_parse({s:?}) returned {r} with result '{}', {} argument(s) and result block {got_cb}",
            ch(sig.ret),
            sig.nargs
        );
        if r == OK && karg >= 0 {
            let k = karg as usize;
            check!(
                sig.arg[k] as u8 == b'k' && text(&sig.cb[k]) == cb,
                "abi_parse({s:?}) gave argument {k} class '{}' declared {}, want k declared {cb}",
                ch(sig.arg[k]),
                text(&sig.cb[k])
            );
        }
    }
    for s in BLOCK_REJECT {
        check!(
            parse(s.to_bytes()).0 != OK,
            "abi_parse({s:?}) accepted a block notation that is not well formed"
        );
    }
    let (r, sig) = parse(b"k{v()}(dk{v()}d)");
    check!(
        r == OK && register_only(&sig) == 0,
        "a signature with a block argument is taken for register-only"
    );
    let (i, o) = xmm_contract(&sig);
    check!(
        i == 0x3 && o == 0,
        "k{{v()}}(dk{{v()}}d) reads xmm mask {i:#x} and writes {o:#x}, want 0x3 and 0"
    );
}

fn main() {
    assert_eq!(ocerz::mem::mem_init_identity(ARENA), OK, "identity mem init");
    let at = ocerz_map_anywhere(SCRATCH_LEN, libc::PROT_READ | libc::PROT_WRITE);
    assert_ne!(at, 0, "scratch alloc failed");
    SCRATCH.store(at, Relaxed);

    for c in cases() {
        run_case(&c);
    }
    let word = 0x0123_4567_89ab_cdef;
    ocerz_st(ptr_base() + 0x40, 8, word);
    run_case(&case("L(p)", fn_DEREF as *const (), false, false));
    let read = DEREF.load(Relaxed);
    check!(
        read == word,
        "L(p): the host function read {read:#x} through its pointer argument"
    );

    test_host_registers();
    test_host_stack();
    test_narrow_native();
    test_accept_classes();
    test_dispatch_time();
    test_long_double_parse();
    test_rounding();
    test_register_lane();
    test_reject_parse();
    test_reject_perform();
    test_structs();
    test_struct_frames();
    test_struct_parse();
    test_block_parse();
    common::report("abi");
}
