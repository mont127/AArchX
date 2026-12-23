//! The way back from native code into guest code, and the question of whether a function pointer needs to take it.
//!
//! Before any guest code runs: the callback bank is exactly 65536 slots of eight bytes; the braced callback notation
//! parses and every way of getting it wrong is refused; interning gives one address per guest function and signature;
//! a slot reached on a thread with no guest cpu returns zero in every result word; and conversion leaves native
//! functions alone while turning guest code into a slot.
//!
//! Narrow and structure callbacks run guest code: two x86_64 recorders, assembled by clang and copied into guest memory,
//! store the registers and stack they were entered with and load their result from memory.  Slots are called both as
//! native function pointers of the matching prototype, so the arm64 caller places every argument, and through
//! ocerz_abi_callback_dispatch with hand-built words carrying garbage above their low bits.  Each structure is a real
//! `repr(C)` type, so its layout is the compiler's.  The VM runs with the JIT off on threads the test attaches itself.
//!
//! Exhaustion runs last among the interning checks because it cannot be undone: the bank must refuse at exactly 65536
//! slots, and a refused notation that quietly consumed a slot shows up here.  A guest callback doing real work is
//! covered end to end by the callback_* cases in tests/run_native_tests.sh.
//!
//! The map is the identity one native mode runs in.  `harness = false`.

mod common;

use core::ffi::{CStr, c_char, c_void};
use core::mem::{offset_of, size_of};
use ocerz::abi::*;
use ocerz::cpu::{Cpu, RCX, RDI, RDX, RSI, RSP};
use ocerz::mem::{g2h, h2g, ld, ocerz_st};
use ocerz::vm::{Vm, thread_attach, thread_detach, vm_current_cpu};
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

const ARENA: u64 = 4 << 30;
const BANK_SLOTS: usize = 65536;
const BANK_STRIDE: usize = 8;
const FN_A: u64 = 0x1_0000_4000;
const FN_B: u64 = 0x1_0000_4010;
const FN_C: u64 = 0x1_0000_4020;
const FN_EXHAUST: u64 = 0x1_8000_0000;
const OUT_POISON: u64 = 0xfeed_face_cafe_beef;
const FN_ADJ_1: u64 = 0x1_0000_5000;
const FN_ADJ_2: u64 = 0x1_0000_5010;
const GUEST_SPAN: u64 = 0x10000;
const REC_OFF: u64 = 0x200;
const RES_OFF: u64 = 0x300;
const REC_XMM: usize = 6;
const REC_STACK: usize = 14;
const REC_COUNT: usize = 24;
const RET_ADDR: u64 = 0x4433_2200;
const SREC_OFF: u64 = 0x2000;
const SREC_REC: u64 = SREC_OFF + 0x400;
const SREC_RES: u64 = SREC_OFF + 0x600;
const SREC_XMM: usize = 6;
const SREC_STACK: usize = 14;
const SREC_SLOTS: usize = 16;
const SREC_COUNT: usize = 30;
const SREC_MEM: u64 = 0x28;
const CB_RES_ARG: usize = 20;
const STRUCT_BYTES: usize = ABI_STRUCT_BYTES as usize;
const OK: i32 = ocerz::types::OK;

static GUEST: AtomicU64 = AtomicU64::new(0);
static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());
static CMP_ADDR: AtomicUsize = AtomicUsize::new(0);
static DBL_ADDR: AtomicUsize = AtomicUsize::new(0);
static NATIVE_CMP_CALLS: AtomicU32 = AtomicU32::new(0);
static USED: Mutex<Vec<bool>> = Mutex::new(Vec::new());
static CB_OUT: Mutex<[u8; STRUCT_BYTES]> = Mutex::new([0; STRUCT_BYTES]);

struct StType {
    notation: &'static str,
    size: usize,
    cls: &'static [u8],
    off: &'static [usize],
}

struct StCase {
    sig: &'static str,
    call: unsafe fn(*mut c_void),
    ret: u8,
    ret_type: i32,
    args: &'static [u8],
    types: &'static [i32],
}

#[rustfmt::skip]
const RECORDER: [u8; 207] = [
    0x48, 0x8d, 0x05, 0xf9, 0x01, 0x00, 0x00, 0x48, 0x89, 0x38, 0x48, 0x89,
    0x70, 0x08, 0x48, 0x89, 0x50, 0x10, 0x48, 0x89, 0x48, 0x18, 0x4c, 0x89,
    0x40, 0x20, 0x4c, 0x89, 0x48, 0x28, 0x66, 0x0f, 0xd6, 0x40, 0x30, 0x66,
    0x0f, 0xd6, 0x48, 0x38, 0x66, 0x0f, 0xd6, 0x50, 0x40, 0x66, 0x0f, 0xd6,
    0x58, 0x48, 0x66, 0x0f, 0xd6, 0x60, 0x50, 0x66, 0x0f, 0xd6, 0x68, 0x58,
    0x66, 0x0f, 0xd6, 0x70, 0x60, 0x66, 0x0f, 0xd6, 0x78, 0x68, 0x48, 0x8b,
    0x4c, 0x24, 0x08, 0x48, 0x89, 0x48, 0x70, 0x48, 0x8b, 0x4c, 0x24, 0x10,
    0x48, 0x89, 0x48, 0x78, 0x48, 0x8b, 0x4c, 0x24, 0x18, 0x48, 0x89, 0x88,
    0x80, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x4c, 0x24, 0x20, 0x48, 0x89, 0x88,
    0x88, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x4c, 0x24, 0x28, 0x48, 0x89, 0x88,
    0x90, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x4c, 0x24, 0x30, 0x48, 0x89, 0x88,
    0x98, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x4c, 0x24, 0x38, 0x48, 0x89, 0x88,
    0xa0, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x4c, 0x24, 0x40, 0x48, 0x89, 0x88,
    0xa8, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x4c, 0x24, 0x48, 0x48, 0x89, 0x88,
    0xb0, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x4c, 0x24, 0x50, 0x48, 0x89, 0x88,
    0xb8, 0x00, 0x00, 0x00, 0x48, 0xff, 0x80, 0xc0, 0x00, 0x00, 0x00, 0x48,
    0x8b, 0x05, 0x3a, 0x02, 0x00, 0x00, 0xf3, 0x0f, 0x7e, 0x05, 0x3a, 0x02,
    0x00, 0x00, 0xc3,
];
#[rustfmt::skip]
const STRUCT_RECORDER: [u8; 156] = [
    0x48, 0x8d, 0x05, 0xf9, 0x03, 0x00, 0x00, 0x48, 0x89, 0x38, 0x48, 0x89,
    0x70, 0x08, 0x48, 0x89, 0x50, 0x10, 0x48, 0x89, 0x48, 0x18, 0x4c, 0x89,
    0x40, 0x20, 0x4c, 0x89, 0x48, 0x28, 0x66, 0x0f, 0xd6, 0x40, 0x30, 0x66,
    0x0f, 0xd6, 0x48, 0x38, 0x66, 0x0f, 0xd6, 0x50, 0x40, 0x66, 0x0f, 0xd6,
    0x58, 0x48, 0x66, 0x0f, 0xd6, 0x60, 0x50, 0x66, 0x0f, 0xd6, 0x68, 0x58,
    0x66, 0x0f, 0xd6, 0x70, 0x60, 0x66, 0x0f, 0xd6, 0x78, 0x68, 0x31, 0xc9,
    0x4c, 0x8b, 0x54, 0xcc, 0x08, 0x4c, 0x89, 0x54, 0xc8, 0x70, 0x48, 0xff,
    0xc1, 0x48, 0x83, 0xf9, 0x10, 0x72, 0xed, 0x48, 0xff, 0x80, 0xf0, 0x00,
    0x00, 0x00, 0x48, 0x8d, 0x0d, 0x97, 0x05, 0x00, 0x00, 0x4c, 0x8b, 0x41,
    0x20, 0x4d, 0x85, 0xc0, 0x74, 0x18, 0x45, 0x31, 0xc9, 0x46, 0x8a, 0x54,
    0x09, 0x28, 0x46, 0x88, 0x14, 0x0f, 0x49, 0xff, 0xc1, 0x4d, 0x39, 0xc1,
    0x72, 0xef, 0x48, 0x89, 0xf8, 0xc3, 0x48, 0x8b, 0x01, 0x48, 0x8b, 0x51,
    0x08, 0xf3, 0x0f, 0x7e, 0x41, 0x10, 0xf3, 0x0f, 0x7e, 0x49, 0x18, 0xc3,
];
const ST_OLLC: i32 = 0;
const ST_OILC: i32 = 1;
const ST_OLIC: i32 = 2;
const ST_ODDC: i32 = 3;
const ST_OFFC: i32 = 4;
const ST_OFFFC: i32 = 5;
const ST_OFFFFC: i32 = 6;
const ST_OFFFFFC: i32 = 7;
const ST_OODDCODDCC: i32 = 8;
const ST_OLLLC: i32 = 9;
const ST_ODFC: i32 = 10;
const ST_ODLC: i32 = 11;
const ST_OLDC: i32 = 12;
const ST_OBBHHIUC: i32 = 13;
const ST_OBHBC: i32 = 14;
const ST_OPDIC: i32 = 15;
const ST_OBC: i32 = 16;
const ST_OHC: i32 = 17;
const ST_OIC: i32 = 18;
const ST_OLC: i32 = 19;
const ST_OPC: i32 = 20;
const ST_OFC: i32 = 21;
const ST_ODC: i32 = 22;
const ST_OFIC: i32 = 23;
const ST_OBBBC: i32 = 24;
const ST_ODDDDC: i32 = 25;
const ST_ODDDC: i32 = 26;
const ST_OODBCBC: i32 = 27;
const ST_ODDDDDDC: i32 = 28;
const ST_OBDC: i32 = 29;
const ST_OFDC: i32 = 30;
const ST_OBFC: i32 = 31;
const ST_OOFFCFC: i32 = 32;
const ST_OOFCOFCC: i32 = 33;
const ST_OOODCCC: i32 = 34;
const ST_OLHC: i32 = 35;
const ST_ODDDDDDDDDDDDDDDDC: i32 = 36;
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
    _p0: [u8; 4],
    m1: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct StLi {
    m0: u64,
    m1: i32,
    _p0: [u8; 4],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stdd {
    m0: f64,
    m1: f64,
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
struct Stdf {
    m0: f64,
    m1: f32,
    _p0: [u8; 4],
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
struct StbBhHiu {
    m0: i8,
    m1: u8,
    m2: i16,
    m3: u16,
    _p0: [u8; 2],
    m4: i32,
    m5: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stbhb {
    m0: i8,
    _p0: [u8; 1],
    m1: i16,
    m2: i8,
    _p1: [u8; 1],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stpdi {
    m0: *mut c_void,
    m1: f64,
    m2: i32,
    _p0: [u8; 4],
}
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
struct Stf {
    m0: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Std {
    m0: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stfi {
    m0: f32,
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
struct Stdddd {
    m0: f64,
    m1: f64,
    m2: f64,
    m3: f64,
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
struct StodbcbM0 {
    m0: f64,
    m1: i8,
    _p0: [u8; 7],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stodbcb {
    m0: StodbcbM0,
    m1: i8,
    _p0: [u8; 7],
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
struct Stbd {
    m0: i8,
    _p0: [u8; 7],
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stfd {
    m0: f32,
    _p0: [u8; 4],
    m1: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Stbf {
    m0: i8,
    _p0: [u8; 3],
    m1: f32,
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
struct StlH {
    m0: i64,
    m1: u16,
    _p0: [u8; 6],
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
#[rustfmt::skip]
const ST_TYPES: [StType; 37] = [
    StType { notation: "{LL}", size: size_of::<StLL>(), cls: b"LL", off: &[offset_of!(StLL, m0), offset_of!(StLL, m1)] },
    StType { notation: "{iL}", size: size_of::<StiL>(), cls: b"iL", off: &[offset_of!(StiL, m0), offset_of!(StiL, m1)] },
    StType { notation: "{Li}", size: size_of::<StLi>(), cls: b"Li", off: &[offset_of!(StLi, m0), offset_of!(StLi, m1)] },
    StType { notation: "{dd}", size: size_of::<Stdd>(), cls: b"dd", off: &[offset_of!(Stdd, m0), offset_of!(Stdd, m1)] },
    StType { notation: "{ff}", size: size_of::<Stff>(), cls: b"ff", off: &[offset_of!(Stff, m0), offset_of!(Stff, m1)] },
    StType { notation: "{fff}", size: size_of::<Stfff>(), cls: b"fff", off: &[offset_of!(Stfff, m0), offset_of!(Stfff, m1), offset_of!(Stfff, m2)] },
    StType { notation: "{ffff}", size: size_of::<Stffff>(), cls: b"ffff", off: &[offset_of!(Stffff, m0), offset_of!(Stffff, m1), offset_of!(Stffff, m2), offset_of!(Stffff, m3)] },
    StType { notation: "{fffff}", size: size_of::<Stfffff>(), cls: b"fffff", off: &[offset_of!(Stfffff, m0), offset_of!(Stfffff, m1), offset_of!(Stfffff, m2), offset_of!(Stfffff, m3), offset_of!(Stfffff, m4)] },
    StType { notation: "{{dd}{dd}}", size: size_of::<Stoddcoddc>(), cls: b"dddd", off: &[offset_of!(Stoddcoddc, m0.m0), offset_of!(Stoddcoddc, m0.m1), offset_of!(Stoddcoddc, m1.m0), offset_of!(Stoddcoddc, m1.m1)] },
    StType { notation: "{LLL}", size: size_of::<StLLL>(), cls: b"LLL", off: &[offset_of!(StLLL, m0), offset_of!(StLLL, m1), offset_of!(StLLL, m2)] },
    StType { notation: "{df}", size: size_of::<Stdf>(), cls: b"df", off: &[offset_of!(Stdf, m0), offset_of!(Stdf, m1)] },
    StType { notation: "{dL}", size: size_of::<StdL>(), cls: b"dL", off: &[offset_of!(StdL, m0), offset_of!(StdL, m1)] },
    StType { notation: "{Ld}", size: size_of::<StLd>(), cls: b"Ld", off: &[offset_of!(StLd, m0), offset_of!(StLd, m1)] },
    StType { notation: "{bBhHiu}", size: size_of::<StbBhHiu>(), cls: b"bBhHiu", off: &[offset_of!(StbBhHiu, m0), offset_of!(StbBhHiu, m1), offset_of!(StbBhHiu, m2), offset_of!(StbBhHiu, m3), offset_of!(StbBhHiu, m4), offset_of!(StbBhHiu, m5)] },
    StType { notation: "{bhb}", size: size_of::<Stbhb>(), cls: b"bhb", off: &[offset_of!(Stbhb, m0), offset_of!(Stbhb, m1), offset_of!(Stbhb, m2)] },
    StType { notation: "{pdi}", size: size_of::<Stpdi>(), cls: b"pdi", off: &[offset_of!(Stpdi, m0), offset_of!(Stpdi, m1), offset_of!(Stpdi, m2)] },
    StType { notation: "{B}", size: size_of::<StB>(), cls: b"B", off: &[offset_of!(StB, m0)] },
    StType { notation: "{h}", size: size_of::<Sth>(), cls: b"h", off: &[offset_of!(Sth, m0)] },
    StType { notation: "{i}", size: size_of::<Sti>(), cls: b"i", off: &[offset_of!(Sti, m0)] },
    StType { notation: "{L}", size: size_of::<StL>(), cls: b"L", off: &[offset_of!(StL, m0)] },
    StType { notation: "{p}", size: size_of::<Stp>(), cls: b"p", off: &[offset_of!(Stp, m0)] },
    StType { notation: "{f}", size: size_of::<Stf>(), cls: b"f", off: &[offset_of!(Stf, m0)] },
    StType { notation: "{d}", size: size_of::<Std>(), cls: b"d", off: &[offset_of!(Std, m0)] },
    StType { notation: "{fi}", size: size_of::<Stfi>(), cls: b"fi", off: &[offset_of!(Stfi, m0), offset_of!(Stfi, m1)] },
    StType { notation: "{BBB}", size: size_of::<StBBB>(), cls: b"BBB", off: &[offset_of!(StBBB, m0), offset_of!(StBBB, m1), offset_of!(StBBB, m2)] },
    StType { notation: "{dddd}", size: size_of::<Stdddd>(), cls: b"dddd", off: &[offset_of!(Stdddd, m0), offset_of!(Stdddd, m1), offset_of!(Stdddd, m2), offset_of!(Stdddd, m3)] },
    StType { notation: "{ddd}", size: size_of::<Stddd>(), cls: b"ddd", off: &[offset_of!(Stddd, m0), offset_of!(Stddd, m1), offset_of!(Stddd, m2)] },
    StType { notation: "{{db}b}", size: size_of::<Stodbcb>(), cls: b"dbb", off: &[offset_of!(Stodbcb, m0.m0), offset_of!(Stodbcb, m0.m1), offset_of!(Stodbcb, m1)] },
    StType { notation: "{dddddd}", size: size_of::<Stdddddd>(), cls: b"dddddd", off: &[offset_of!(Stdddddd, m0), offset_of!(Stdddddd, m1), offset_of!(Stdddddd, m2), offset_of!(Stdddddd, m3), offset_of!(Stdddddd, m4), offset_of!(Stdddddd, m5)] },
    StType { notation: "{bd}", size: size_of::<Stbd>(), cls: b"bd", off: &[offset_of!(Stbd, m0), offset_of!(Stbd, m1)] },
    StType { notation: "{fd}", size: size_of::<Stfd>(), cls: b"fd", off: &[offset_of!(Stfd, m0), offset_of!(Stfd, m1)] },
    StType { notation: "{bf}", size: size_of::<Stbf>(), cls: b"bf", off: &[offset_of!(Stbf, m0), offset_of!(Stbf, m1)] },
    StType { notation: "{{ff}f}", size: size_of::<Stoffcf>(), cls: b"fff", off: &[offset_of!(Stoffcf, m0.m0), offset_of!(Stoffcf, m0.m1), offset_of!(Stoffcf, m1)] },
    StType { notation: "{{f}{f}}", size: size_of::<Stofcofc>(), cls: b"ff", off: &[offset_of!(Stofcofc, m0.m0), offset_of!(Stofcofc, m1.m0)] },
    StType { notation: "{{{d}}}", size: size_of::<Stoodcc>(), cls: b"d", off: &[offset_of!(Stoodcc, m0.m0.m0)] },
    StType { notation: "{lH}", size: size_of::<StlH>(), cls: b"lH", off: &[offset_of!(StlH, m0), offset_of!(StlH, m1)] },
    StType { notation: "{dddddddddddddddd}", size: size_of::<Stdddddddddddddddd>(), cls: b"dddddddddddddddd", off: &[offset_of!(Stdddddddddddddddd, m0), offset_of!(Stdddddddddddddddd, m1), offset_of!(Stdddddddddddddddd, m2), offset_of!(Stdddddddddddddddd, m3), offset_of!(Stdddddddddddddddd, m4), offset_of!(Stdddddddddddddddd, m5), offset_of!(Stdddddddddddddddd, m6), offset_of!(Stdddddddddddddddd, m7), offset_of!(Stdddddddddddddddd, m8), offset_of!(Stdddddddddddddddd, m9), offset_of!(Stdddddddddddddddd, m10), offset_of!(Stdddddddddddddddd, m11), offset_of!(Stdddddddddddddddd, m12), offset_of!(Stdddddddddddddddd, m13), offset_of!(Stdddddddddddddddd, m14), offset_of!(Stdddddddddddddddd, m15)] },
];
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_0(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(StLL) -> StLL>(addr) };
    let a0: StLL = build(ST_OLLC, 0);
    keep(f(a0));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_1(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(i8, StiL, i16) -> StiL>(addr) };
    let a1: StiL = build(ST_OILC, 1);
    keep(f(cb_scalar(b'b', 0) as i8, a1, cb_scalar(b'h', 2) as i16));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_2(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(StLi, u64) -> StLi>(addr) };
    let a0: StLi = build(ST_OLIC, 0);
    keep(f(a0, cb_scalar(b'L', 1)));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_3(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stdd, f64) -> Stdd>(addr) };
    let a0: Stdd = build(ST_ODDC, 0);
    keep(f(a0, cb_double(1)));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_4(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stff, Stfff) -> Stff>(addr) };
    let a0: Stff = build(ST_OFFC, 0);
    let a1: Stfff = build(ST_OFFFC, 1);
    keep(f(a0, a1));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_5(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stffff) -> Stffff>(addr) };
    let a0: Stffff = build(ST_OFFFFC, 0);
    keep(f(a0));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_6(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stfffff, u64) -> Stfffff>(addr) };
    let a0: Stfffff = build(ST_OFFFFFC, 0);
    keep(f(a0, cb_scalar(b'L', 1)));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_7(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<
            *mut c_void,
            extern "C" fn(*mut c_void, *mut c_void, Stoddcoddc, *mut c_void) -> Stoddcoddc,
        >(addr)
    };
    let a2: Stoddcoddc = build(ST_OODDCODDCC, 2);
    keep(f(
        cb_scalar(b'p', 0) as *mut c_void,
        cb_scalar(b'p', 1) as *mut c_void,
        a2,
        cb_scalar(b'p', 3) as *mut c_void,
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_8(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(StLLL, StLLL) -> StLLL>(addr) };
    let a0: StLLL = build(ST_OLLLC, 0);
    let a1: StLLL = build(ST_OLLLC, 1);
    keep(f(a0, a1));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_9(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stdf, StdL, StLd) -> Stdf>(addr) };
    let a0: Stdf = build(ST_ODFC, 0);
    let a1: StdL = build(ST_ODLC, 1);
    let a2: StLd = build(ST_OLDC, 2);
    keep(f(a0, a1, a2));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_10(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(StdL, f64) -> StdL>(addr) };
    let a0: StdL = build(ST_ODLC, 0);
    keep(f(a0, cb_double(1)));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_11(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(u64, StLd) -> StLd>(addr) };
    let a1: StLd = build(ST_OLDC, 1);
    keep(f(cb_scalar(b'L', 0), a1));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_12(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(StbBhHiu, Stbhb) -> StbBhHiu>(addr) };
    let a0: StbBhHiu = build(ST_OBBHHIUC, 0);
    let a1: Stbhb = build(ST_OBHBC, 1);
    keep(f(a0, a1));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_13(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stpdi, *mut c_void) -> Stpdi>(addr) };
    let a0: Stpdi = build(ST_OPDIC, 0);
    keep(f(a0, cb_scalar(b'p', 1) as *mut c_void));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_14(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(StB, Sth, Sti, StL, Stp) -> StB>(addr) };
    let a0: StB = build(ST_OBC, 0);
    let a1: Sth = build(ST_OHC, 1);
    let a2: Sti = build(ST_OIC, 2);
    let a3: StL = build(ST_OLC, 3);
    let a4: Stp = build(ST_OPC, 4);
    keep(f(a0, a1, a2, a3, a4));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_15(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stf, Std) -> Sth>(addr) };
    let a0: Stf = build(ST_OFC, 0);
    let a1: Std = build(ST_ODC, 1);
    keep(f(a0, a1));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_16(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<*mut c_void, extern "C" fn(u64, u64, u64, u64, u64, u64, u64, StLL, u64) -> u64>(addr)
    };
    let a7: StLL = build(ST_OLLC, 7);
    keep(f(
        cb_scalar(b'L', 0),
        cb_scalar(b'L', 1),
        cb_scalar(b'L', 2),
        cb_scalar(b'L', 3),
        cb_scalar(b'L', 4),
        cb_scalar(b'L', 5),
        cb_scalar(b'L', 6),
        a7,
        cb_scalar(b'L', 8),
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_17(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<*mut c_void, extern "C" fn(f64, f64, f64, f64, f64, f64, f64, Stdd, f64) -> f64>(addr)
    };
    let a7: Stdd = build(ST_ODDC, 7);
    keep(f(
        cb_double(0),
        cb_double(1),
        cb_double(2),
        cb_double(3),
        cb_double(4),
        cb_double(5),
        cb_double(6),
        a7,
        cb_double(8),
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_18(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<*mut c_void, extern "C" fn(f64, f64, f64, f64, f64, f64, Stfff, f32) -> f64>(addr)
    };
    let a6: Stfff = build(ST_OFFFC, 6);
    keep(f(
        cb_double(0),
        cb_double(1),
        cb_double(2),
        cb_double(3),
        cb_double(4),
        cb_double(5),
        a6,
        cb_float(7),
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_19(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<
            *mut c_void,
            extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64, StB, Sth, Sti, StB, i8, Stbhb, Stfi, StBBB) -> u64,
        >(addr)
    };
    let a8: StB = build(ST_OBC, 8);
    let a9: Sth = build(ST_OHC, 9);
    let a10: Sti = build(ST_OIC, 10);
    let a11: StB = build(ST_OBC, 11);
    let a13: Stbhb = build(ST_OBHBC, 13);
    let a14: Stfi = build(ST_OFIC, 14);
    let a15: StBBB = build(ST_OBBBC, 15);
    keep(f(
        cb_scalar(b'L', 0),
        cb_scalar(b'L', 1),
        cb_scalar(b'L', 2),
        cb_scalar(b'L', 3),
        cb_scalar(b'L', 4),
        cb_scalar(b'L', 5),
        cb_scalar(b'L', 6),
        cb_scalar(b'L', 7),
        a8,
        a9,
        a10,
        a11,
        cb_scalar(b'b', 12) as i8,
        a13,
        a14,
        a15,
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_20(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<
            *mut c_void,
            extern "C" fn(f64, f64, f64, f64, f64, f64, f64, f64, Stff, Stf, Stdd, f32, Stfff, i8, Std) -> u64,
        >(addr)
    };
    let a8: Stff = build(ST_OFFC, 8);
    let a9: Stf = build(ST_OFC, 9);
    let a10: Stdd = build(ST_ODDC, 10);
    let a12: Stfff = build(ST_OFFFC, 12);
    let a14: Std = build(ST_ODC, 14);
    keep(f(
        cb_double(0),
        cb_double(1),
        cb_double(2),
        cb_double(3),
        cb_double(4),
        cb_double(5),
        cb_double(6),
        cb_double(7),
        a8,
        a9,
        a10,
        cb_float(11),
        a12,
        cb_scalar(b'b', 13) as i8,
        a14,
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_21(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<
            *mut c_void,
            extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64, i32, StLi, i8, Stfff, i8, Stdf) -> u64,
        >(addr)
    };
    let a9: StLi = build(ST_OLIC, 9);
    let a11: Stfff = build(ST_OFFFC, 11);
    let a13: Stdf = build(ST_ODFC, 13);
    keep(f(
        cb_scalar(b'L', 0),
        cb_scalar(b'L', 1),
        cb_scalar(b'L', 2),
        cb_scalar(b'L', 3),
        cb_scalar(b'L', 4),
        cb_scalar(b'L', 5),
        cb_scalar(b'L', 6),
        cb_scalar(b'L', 7),
        cb_scalar(b'i', 8) as i32,
        a9,
        cb_scalar(b'b', 10) as i8,
        a11,
        cb_scalar(b'b', 12) as i8,
        a13,
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_22(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<*mut c_void, extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64, i8, StLLL, i8) -> u64>(
            addr,
        )
    };
    let a9: StLLL = build(ST_OLLLC, 9);
    keep(f(
        cb_scalar(b'L', 0),
        cb_scalar(b'L', 1),
        cb_scalar(b'L', 2),
        cb_scalar(b'L', 3),
        cb_scalar(b'L', 4),
        cb_scalar(b'L', 5),
        cb_scalar(b'L', 6),
        cb_scalar(b'L', 7),
        cb_scalar(b'b', 8) as i8,
        a9,
        cb_scalar(b'b', 10) as i8,
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_23(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<*mut c_void, extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64, StLLL) -> StLLL>(addr)
    };
    let a8: StLLL = build(ST_OLLLC, 8);
    keep(f(
        cb_scalar(b'L', 0),
        cb_scalar(b'L', 1),
        cb_scalar(b'L', 2),
        cb_scalar(b'L', 3),
        cb_scalar(b'L', 4),
        cb_scalar(b'L', 5),
        cb_scalar(b'L', 6),
        cb_scalar(b'L', 7),
        a8,
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_24(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<*mut c_void, extern "C" fn(f64, f64, f64, f64, f64, f64, f64, f64, Stdddd) -> Stdddd>(
            addr,
        )
    };
    let a8: Stdddd = build(ST_ODDDDC, 8);
    keep(f(
        cb_double(0),
        cb_double(1),
        cb_double(2),
        cb_double(3),
        cb_double(4),
        cb_double(5),
        cb_double(6),
        cb_double(7),
        a8,
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_25(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(u64, Stddd, f64) -> Stddd>(addr) };
    let a1: Stddd = build(ST_ODDDC, 1);
    keep(f(cb_scalar(b'L', 0), a1, cb_double(2)));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_26(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stodbcb, i8) -> Stodbcb>(addr) };
    let a0: Stodbcb = build(ST_OODBCBC, 0);
    keep(f(a0, cb_scalar(b'b', 1) as i8));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_27(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(*mut c_void, *mut c_void) -> Stdddddd>(addr) };
    keep(f(cb_scalar(b'p', 0) as *mut c_void, cb_scalar(b'p', 1) as *mut c_void));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_28(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(*mut c_void, *mut c_void, Stoddcoddc)>(addr) };
    let a2: Stoddcoddc = build(ST_OODDCODDCC, 2);
    f(cb_scalar(b'p', 0) as *mut c_void, cb_scalar(b'p', 1) as *mut c_void, a2);
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_29(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<*mut c_void, extern "C" fn(u64, u64, u64, u64, u64, u64, Stfi, Stfi) -> Stfi>(addr)
    };
    let a6: Stfi = build(ST_OFIC, 6);
    let a7: Stfi = build(ST_OFIC, 7);
    keep(f(
        cb_scalar(b'L', 0),
        cb_scalar(b'L', 1),
        cb_scalar(b'L', 2),
        cb_scalar(b'L', 3),
        cb_scalar(b'L', 4),
        cb_scalar(b'L', 5),
        a6,
        a7,
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_30(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stbd, Stfd, Stbf) -> Stbd>(addr) };
    let a0: Stbd = build(ST_OBDC, 0);
    let a1: Stfd = build(ST_OFDC, 1);
    let a2: Stbf = build(ST_OBFC, 2);
    keep(f(a0, a1, a2));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_31(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe {
        core::mem::transmute::<
            *mut c_void,
            extern "C" fn(StLL, StLL, StLL, StLL, Stdddd, Stdddd, i8, Stff, i8, Stdd, f32) -> u64,
        >(addr)
    };
    let a0: StLL = build(ST_OLLC, 0);
    let a1: StLL = build(ST_OLLC, 1);
    let a2: StLL = build(ST_OLLC, 2);
    let a3: StLL = build(ST_OLLC, 3);
    let a4: Stdddd = build(ST_ODDDDC, 4);
    let a5: Stdddd = build(ST_ODDDDC, 5);
    let a7: Stff = build(ST_OFFC, 7);
    let a9: Stdd = build(ST_ODDC, 9);
    keep(f(
        a0,
        a1,
        a2,
        a3,
        a4,
        a5,
        cb_scalar(b'b', 6) as i8,
        a7,
        cb_scalar(b'b', 8) as i8,
        a9,
        cb_float(10),
    ));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_32(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f = unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stofcofc, Stoodcc, StlH) -> Stoffcf>(addr) };
    let a0: Stofcofc = build(ST_OOFCOFCC, 0);
    let a1: Stoodcc = build(ST_OOODCCC, 1);
    let a2: StlH = build(ST_OLHC, 2);
    keep(f(a0, a1, a2));
}
/// # Safety
/// `addr` is a slot bound under the matching notation.
unsafe fn scall_33(addr: *mut c_void) {
    // SAFETY: per the contract.
    let f =
        unsafe { core::mem::transmute::<*mut c_void, extern "C" fn(Stdddddddddddddddd) -> Stdddddddddddddddd>(addr) };
    let a0: Stdddddddddddddddd = build(ST_ODDDDDDDDDDDDDDDDC, 0);
    keep(f(a0));
}
#[rustfmt::skip]
const ST_CASES: [StCase; 34] = [
    StCase { sig: "{LL}({LL})", call: scall_0, ret: b'{', ret_type: ST_OLLC, args: b"{", types: &[ST_OLLC] },
    StCase { sig: "{iL}(b{iL}h)", call: scall_1, ret: b'{', ret_type: ST_OILC, args: b"b{h", types: &[-1, ST_OILC, -1] },
    StCase { sig: "{Li}({Li}L)", call: scall_2, ret: b'{', ret_type: ST_OLIC, args: b"{L", types: &[ST_OLIC, -1] },
    StCase { sig: "{dd}({dd}d)", call: scall_3, ret: b'{', ret_type: ST_ODDC, args: b"{d", types: &[ST_ODDC, -1] },
    StCase { sig: "{ff}({ff}{fff})", call: scall_4, ret: b'{', ret_type: ST_OFFC, args: b"{{", types: &[ST_OFFC, ST_OFFFC] },
    StCase { sig: "{ffff}({ffff})", call: scall_5, ret: b'{', ret_type: ST_OFFFFC, args: b"{", types: &[ST_OFFFFC] },
    StCase { sig: "{fffff}({fffff}L)", call: scall_6, ret: b'{', ret_type: ST_OFFFFFC, args: b"{L", types: &[ST_OFFFFFC, -1] },
    StCase { sig: "{{dd}{dd}}(pp{{dd}{dd}}p)", call: scall_7, ret: b'{', ret_type: ST_OODDCODDCC, args: b"pp{p", types: &[-1, -1, ST_OODDCODDCC, -1] },
    StCase { sig: "{LLL}({LLL}{LLL})", call: scall_8, ret: b'{', ret_type: ST_OLLLC, args: b"{{", types: &[ST_OLLLC, ST_OLLLC] },
    StCase { sig: "{df}({df}{dL}{Ld})", call: scall_9, ret: b'{', ret_type: ST_ODFC, args: b"{{{", types: &[ST_ODFC, ST_ODLC, ST_OLDC] },
    StCase { sig: "{dL}({dL}d)", call: scall_10, ret: b'{', ret_type: ST_ODLC, args: b"{d", types: &[ST_ODLC, -1] },
    StCase { sig: "{Ld}(L{Ld})", call: scall_11, ret: b'{', ret_type: ST_OLDC, args: b"L{", types: &[-1, ST_OLDC] },
    StCase { sig: "{bBhHiu}({bBhHiu}{bhb})", call: scall_12, ret: b'{', ret_type: ST_OBBHHIUC, args: b"{{", types: &[ST_OBBHHIUC, ST_OBHBC] },
    StCase { sig: "{pdi}({pdi}p)", call: scall_13, ret: b'{', ret_type: ST_OPDIC, args: b"{p", types: &[ST_OPDIC, -1] },
    StCase { sig: "{B}({B}{h}{i}{L}{p})", call: scall_14, ret: b'{', ret_type: ST_OBC, args: b"{{{{{", types: &[ST_OBC, ST_OHC, ST_OIC, ST_OLC, ST_OPC] },
    StCase { sig: "{h}({f}{d})", call: scall_15, ret: b'{', ret_type: ST_OHC, args: b"{{", types: &[ST_OFC, ST_ODC] },
    StCase { sig: "L(LLLLLLL{LL}L)", call: scall_16, ret: b'L', ret_type: -1, args: b"LLLLLLL{L", types: &[-1, -1, -1, -1, -1, -1, -1, ST_OLLC, -1] },
    StCase { sig: "d(ddddddd{dd}d)", call: scall_17, ret: b'd', ret_type: -1, args: b"ddddddd{d", types: &[-1, -1, -1, -1, -1, -1, -1, ST_ODDC, -1] },
    StCase { sig: "d(dddddd{fff}f)", call: scall_18, ret: b'd', ret_type: -1, args: b"dddddd{f", types: &[-1, -1, -1, -1, -1, -1, ST_OFFFC, -1] },
    StCase { sig: "L(LLLLLLLL{B}{h}{i}{B}b{bhb}{fi}{BBB})", call: scall_19, ret: b'L', ret_type: -1, args: b"LLLLLLLL{{{{b{{{", types: &[-1, -1, -1, -1, -1, -1, -1, -1, ST_OBC, ST_OHC, ST_OIC, ST_OBC, -1, ST_OBHBC, ST_OFIC, ST_OBBBC] },
    StCase { sig: "L(dddddddd{ff}{f}{dd}f{fff}b{d})", call: scall_20, ret: b'L', ret_type: -1, args: b"dddddddd{{{f{b{", types: &[-1, -1, -1, -1, -1, -1, -1, -1, ST_OFFC, ST_OFC, ST_ODDC, -1, ST_OFFFC, -1, ST_ODC] },
    StCase { sig: "L(LLLLLLLLi{Li}b{fff}b{df})", call: scall_21, ret: b'L', ret_type: -1, args: b"LLLLLLLLi{b{b{", types: &[-1, -1, -1, -1, -1, -1, -1, -1, -1, ST_OLIC, -1, ST_OFFFC, -1, ST_ODFC] },
    StCase { sig: "L(LLLLLLLLb{LLL}b)", call: scall_22, ret: b'L', ret_type: -1, args: b"LLLLLLLLb{b", types: &[-1, -1, -1, -1, -1, -1, -1, -1, -1, ST_OLLLC, -1] },
    StCase { sig: "{LLL}(LLLLLLLL{LLL})", call: scall_23, ret: b'{', ret_type: ST_OLLLC, args: b"LLLLLLLL{", types: &[-1, -1, -1, -1, -1, -1, -1, -1, ST_OLLLC] },
    StCase { sig: "{dddd}(dddddddd{dddd})", call: scall_24, ret: b'{', ret_type: ST_ODDDDC, args: b"dddddddd{", types: &[-1, -1, -1, -1, -1, -1, -1, -1, ST_ODDDDC] },
    StCase { sig: "{ddd}(L{ddd}d)", call: scall_25, ret: b'{', ret_type: ST_ODDDC, args: b"L{d", types: &[-1, ST_ODDDC, -1] },
    StCase { sig: "{{db}b}({{db}b}b)", call: scall_26, ret: b'{', ret_type: ST_OODBCBC, args: b"{b", types: &[ST_OODBCBC, -1] },
    StCase { sig: "{dddddd}(pp)", call: scall_27, ret: b'{', ret_type: ST_ODDDDDDC, args: b"pp", types: &[-1, -1] },
    StCase { sig: "v(pp{{dd}{dd}})", call: scall_28, ret: b'v', ret_type: -1, args: b"pp{", types: &[-1, -1, ST_OODDCODDCC] },
    StCase { sig: "{fi}(LLLLLL{fi}{fi})", call: scall_29, ret: b'{', ret_type: ST_OFIC, args: b"LLLLLL{{", types: &[-1, -1, -1, -1, -1, -1, ST_OFIC, ST_OFIC] },
    StCase { sig: "{bd}({bd}{fd}{bf})", call: scall_30, ret: b'{', ret_type: ST_OBDC, args: b"{{{", types: &[ST_OBDC, ST_OFDC, ST_OBFC] },
    StCase { sig: "L({LL}{LL}{LL}{LL}{dddd}{dddd}b{ff}b{dd}f)", call: scall_31, ret: b'L', ret_type: -1, args: b"{{{{{{b{b{f", types: &[ST_OLLC, ST_OLLC, ST_OLLC, ST_OLLC, ST_ODDDDC, ST_ODDDDC, -1, ST_OFFC, -1, ST_ODDC, -1] },
    StCase { sig: "{{ff}f}({{f}{f}}{{{d}}}{lH})", call: scall_32, ret: b'{', ret_type: ST_OOFFCFC, args: b"{{{", types: &[ST_OOFCOFCC, ST_OOODCCC, ST_OLHC] },
    StCase { sig: "{dddddddddddddddd}({dddddddddddddddd})", call: scall_33, ret: b'{', ret_type: ST_ODDDDDDDDDDDDDDDDC, args: b"{", types: &[ST_ODDDDDDDDDDDDDDDDC] },
];
#[rustfmt::skip]
#[allow(clippy::type_complexity)] // one table's rows
const ACCEPT: [(&CStr, u8, &str, &[(usize, &str)]); 10] = [
    (c"v(pLLc{i(pp)})", b'v', "pLLc", &[(3, "i(pp)")]),
    (c"p(ppLLc{i(pp)})", b'p', "ppLLc", &[(4, "i(pp)")]),
    (c"v(c{v()})", b'v', "c", &[(0, "v()")]),
    (c"i(c{d(dd)}pc{L(LLLLLLLLLLLLLLLL)})", b'i', "cpc", &[(0, "d(dd)"), (2, "L(LLLLLLLLLLLLLLLL)")]),
    (c"B(Hc{b(BhH)}h)", b'B', "Hch", &[(1, "b(BhH)")]),
    (c"h(bc{H()}Bc{B(bhBHi)})", b'h', "bcBc", &[(1, "H()"), (3, "B(bhBHi)")]),
    (c"v(c{v({dd})})", b'v', "c", &[(0, "v({dd})")]),
    (c"c{i(pp)}(pp)", b'c', "pp", &[]),
    (c"c{p(ppp)}()", b'c', "", &[]),
    (c"{dd}(c{{{dd}{dd}}(pp{{dd}{dd}}p)}{dd})", b'{', "c{", &[(0, "{{dd}{dd}}(pp{{dd}{dd}}p)")]),
];
const REJECT: [&CStr; 44] = [
    c"c()",
    c"c(pp)",
    c"c{i(c{v()})}(pp)",
    c"c{c{v()}()}()",
    c"v(c)",
    c"v(pLLc)",
    c"v(cp)",
    c"p(ppLLc)",
    c"v(c())",
    c"v(ci(pp))",
    c"v(c{",
    c"v(c{i(pp)",
    c"v(c{i(pp))",
    c"v(pLLc{i(pp))",
    c"v(c{i(pp)}",
    c"v(c{v(c{i(pp)})})",
    c"v(c{i(pc{i(pp)})})",
    c"v(c{i(c)})",
    c"v(c{c()})",
    c"v(c{})",
    c"v(c{i(pp})",
    c"v(c{x(p)})",
    c"v(c{i(v)})",
    c"v(c{i(pp)x})",
    c"v(c{i(s)})",
    c"v(c{(pp)})",
    c"v(c{i})",
    c"v(p{i(pp)})",
    c"v(pLLc{i(pp)}})",
    c"v(c})",
    c"v({i(pp)})",
    c"v(b{B(h)})",
    c"v(c{b(c{H()})})",
    c"v(c{B(hv)})",
    c"v(c{h(H)b})",
    c"v(c{v({dd)})",
    c"v(c{v({})})",
    c"v(c{v({c})})",
    c"v(c{{v}()})",
    c"v(c{v({dd}})})",
    c"v(c{v({dd})}",
    c"v({c{v()}})",
    c"v(c{v({{dd})})",
    c"v(c{{dd}(c{v()})})",
];

fn guest() -> u64 {
    GUEST.load(Relaxed)
}

fn bank_lo() -> usize {
    ocerz::abicall::ocerz_abi_callback_bank.as_ptr() as usize
}

fn bank_hi() -> usize {
    ocerz::abicall::ocerz_abi_callback_bank_end.as_ptr() as usize
}

fn slot_of(addr: usize) -> Option<u32> {
    if addr < bank_lo() || addr >= bank_hi() || !(addr - bank_lo()).is_multiple_of(BANK_STRIDE) {
        return None;
    }
    let slot = (addr - bank_lo()) / BANK_STRIDE;
    (slot < BANK_SLOTS).then_some(slot as u32)
}

fn used_slots() -> usize {
    USED.lock().unwrap().iter().filter(|&&u| u).count()
}

fn note_new(addr: usize, what: &str) {
    let slot = slot_of(addr);
    check!(
        slot.is_some(),
        "{what}: {addr:#x} is not a slot of the bank on an 8-byte boundary"
    );
    let Some(slot) = slot else { return };
    let mut used = USED.lock().unwrap();
    check!(
        !used[slot as usize],
        "{what}: slot {slot} at {addr:#x} was already handed out"
    );
    used[slot as usize] = true;
}

fn text(p: &[c_char]) -> Option<String> {
    let end = p.iter().position(|&c| c == 0)?;
    Some(p[..end].iter().map(|&c| c as u8 as char).collect())
}

fn parse(notation: &CStr) -> (i32, AbiSig) {
    // SAFETY: a record of integers; a byte pattern of 0xa5 is valid for it.
    let mut sig: AbiSig = unsafe {
        let mut s = core::mem::MaybeUninit::<AbiSig>::uninit();
        core::ptr::write_bytes(s.as_mut_ptr().cast::<u8>(), 0xa5, size_of::<AbiSig>());
        s.assume_init()
    };
    // SAFETY: a C string and a writable record.
    let r = unsafe { abi_parse(notation.as_ptr(), &mut sig) };
    (r, sig)
}

fn intern(guest_fn: u64, notation: &str) -> usize {
    let n = std::ffi::CString::new(notation).unwrap();
    // SAFETY: a C string.
    unsafe { abi_callback_intern(guest_fn, n.as_ptr()) as usize }
}

fn test_bank() {
    check!(bank_hi() > bank_lo(), "the bank ends before it starts");
    let span = bank_hi() - bank_lo();
    check!(span == 65536 * 8, "the bank spans {span} bytes, want 65536 slots of 8");
    check!(
        ABI_CALLBACK_SLOTS == 65536 && ABI_CALLBACK_STRIDE == 8,
        "the declared slot count or stride is wrong"
    );
}

fn check_accept(notation: &CStr, ret: u8, args: &str, nested: &[(usize, &str)]) {
    let n = notation.to_str().unwrap();
    let (r, sig) = parse(notation);
    check!(r == OK, "{n}: abi_parse returned {r}");
    if r != OK {
        return;
    }
    check!(
        sig.ret as u8 == ret,
        "{n}: parsed result class '{}', want '{}'",
        sig.ret as u8 as char,
        ret as char
    );
    check!(
        sig.nargs as usize == args.len(),
        "{n}: parsed {} arguments, want {}",
        sig.nargs,
        args.len()
    );
    for (i, c) in args.bytes().enumerate().take(sig.nargs.max(0) as usize) {
        check!(
            sig.arg[i] as u8 == c,
            "{n}: argument {i} is '{}', want '{}'",
            sig.arg[i] as u8 as char,
            c as char
        );
    }
    for i in 0..ABI_MAX_ARGS as usize {
        let want = nested.iter().find(|(at, _)| *at == i).map(|(_, s)| *s);
        match want {
            Some(w) => {
                check!(text(&sig.cb[i]).as_deref() == Some(w), "{n}: cb[{i}] is not \"{w}\"");
            }
            None => {
                check!(
                    sig.cb[i][0] == 0,
                    "{n}: cb[{i}] is set, but argument {i} names no callback"
                );
            }
        }
    }
}

fn check_reject(notation: &CStr, why: &str) {
    let (r, _) = parse(notation);
    check!(r != OK, "abi_parse({notation:?}) accepted {why}");
}

fn test_parse() {
    for (notation, ret, args, nested) in ACCEPT {
        check_accept(notation, ret, args, nested);
    }
    for notation in REJECT {
        check_reject(notation, "a callback notation that is not well formed");
    }
    let (r, sig) = parse(c"c{p(ppp)}(i)");
    check!(
        r == OK && sig.ret as u8 == b'c' && text(&sig.ret_cb).as_deref() == Some("p(ppp)"),
        "a function result of class c does not keep its callback notation"
    );
    let long = c"L({LL}{LL}{LL}{LL}{dddd}{dddd}b{ff}b{dd}f{ff}ff)";
    check!(
        parse(long).0 == OK,
        "the 48-character notation does not parse on its own"
    );
    let nested = std::ffi::CString::new(format!("v(c{{{}}})", long.to_str().unwrap())).unwrap();
    check_reject(&nested, "a nested notation of 48 characters and 14 arguments");
    for len in [ABI_CB_MAX as usize, ABI_CB_MAX as usize + 1, 64] {
        let longer = std::ffi::CString::new(format!("v(c{{L({})}})", "L".repeat(len - 3))).unwrap();
        check_reject(&longer, "a nested notation longer than ABI_CB_MAX can hold");
    }
}

fn test_intern() {
    let a = intern(FN_A, "i(pp)");
    check!(a != 0, "interning {FN_A:#x} as i(pp) returned null");
    if a != 0 {
        note_new(a, "FN_A i(pp)");
    }
    check!(
        intern(FN_A, "i(pp)") == a,
        "a second interning from a different string moved"
    );
    let b = intern(FN_B, "i(pp)");
    check!(b != 0 && b != a, "a different function got {b:#x}");
    if b != 0 && b != a {
        note_new(b, "FN_B i(pp)");
    }
    let c = intern(FN_A, "l(pp)");
    check!(c != 0 && c != a && c != b, "a different signature got {c:#x}");
    if c != 0 && c != a && c != b {
        note_new(c, "FN_A l(pp)");
    }
    let d = intern(FN_C, "d(dd)");
    check!(d != 0 && d != a && d != b && d != c, "d(dd) got {d:#x}");
    if d != 0 && d != a && d != b && d != c {
        note_new(d, "FN_C d(dd)");
    }
    check!(intern(FN_A, "i(pp)") == a, "after three other bindings the first moved");
    check!(intern(FN_B, "i(pp)") == b, "re-interning FN_B moved");
    for n in ["", "i(pp", "q(pp)", "i(pp)x", "i(s)", "(pp)", "i(v)"] {
        check!(intern(FN_A, n) == 0, "interning the malformed \"{n}\" succeeded");
    }
    for n in ["v(c{i(pp)})", "v(pLLc{i(pp)})", "i(pc{v()})"] {
        check!(
            intern(FN_B, n) == 0,
            "interning \"{n}\", which takes a callback, succeeded"
        );
    }
    CMP_ADDR.store(a, Relaxed);
    DBL_ADDR.store(d, Relaxed);
}

fn zero(w: &[u64]) -> bool {
    w.iter().all(|&w| w == 0)
}

/// Dispatches a bank slot with hand-built words: (out_x, out_v), poisoned first.
fn dispatch8(addr: usize, x: &[u64; 8], v: &[u64; 8], stack: *const u8, x8: *mut u8) -> Option<([u64; 2], [u64; 4])> {
    let slot = slot_of(addr)?;
    let (mut ox, mut ov) = ([OUT_POISON; 2], [OUT_POISON; 4]);
    // SAFETY: eight words each, the stack and x8 the case needs (or null, to be refused), and result buffers.
    unsafe {
        ocerz_abi_callback_dispatch(
            slot,
            x.as_ptr(),
            v.as_ptr(),
            stack,
            x8.cast(),
            ox.as_mut_ptr(),
            ov.as_mut_ptr(),
        );
    }
    Some((ox, ov))
}

fn refuse_here(place: &str) {
    let (ka, kb) = (1i32, 2i32);
    check!(vm_current_cpu().is_null(), "{place}: this thread has a guest cpu");
    let stack = [0u8; 64];
    let mut x = [0u64; 8];
    let mut v = [0u64; 8];
    let cmp_addr = CMP_ADDR.load(Relaxed);
    if slot_of(cmp_addr).is_some() {
        x[0] = (&raw const ka) as u64;
        x[1] = (&raw const kb) as u64;
        let r = dispatch8(cmp_addr, &x, &v, stack.as_ptr(), core::ptr::null_mut());
        check!(
            r.is_some_and(|(ox, ov)| zero(&ox) && zero(&ov)),
            "{place}: a refused i(pp) left {r:x?}"
        );
        // SAFETY: the slot bound as i(pp).
        let f = unsafe { core::mem::transmute::<usize, extern "C" fn(*const i32, *const i32) -> i32>(cmp_addr) };
        let r = f(&ka, &kb);
        check!(
            r == 0,
            "{place}: calling the i(pp) slot returned {r}, want the refusal's 0"
        );
    } else {
        check!(false, "{place}: no i(pp) slot was interned");
    }
    let dbl_addr = DBL_ADDR.load(Relaxed);
    if slot_of(dbl_addr).is_some() {
        x = [0; 8];
        v[0] = 0x3ff8_0000_0000_0000;
        v[1] = 0xc002_0000_0000_0000;
        let r = dispatch8(dbl_addr, &x, &v, stack.as_ptr(), core::ptr::null_mut());
        check!(
            r.is_some_and(|(ox, ov)| zero(&ox) && zero(&ov)),
            "{place}: a refused d(dd) left {r:x?}"
        );
        // SAFETY: the slot bound as d(dd).
        let f = unsafe { core::mem::transmute::<usize, extern "C" fn(f64, f64) -> f64>(dbl_addr) };
        let bits = f(1.5, -2.25).to_bits();
        check!(bits == 0, "{place}: the d(dd) slot returned {bits:#x}, want +0.0");
    } else {
        check!(false, "{place}: no d(dd) slot was interned");
    }
}

fn test_refusal() {
    refuse_here("the test's main thread");
    let t = std::thread::spawn(|| refuse_here("a thread the test created"));
    check!(t.join().is_ok(), "the refusal thread failed");
}

fn rec_word(i: usize) -> u64 {
    ld(guest() + REC_OFF + 8 * i as u64, 8)
}

fn fill(at: u64, byte: u8, len: usize) {
    // SAFETY: mapped guest memory.
    unsafe { core::ptr::write_bytes(g2h(at).cast::<u8>(), byte, len) };
}

fn guest_prime(rax: u64, xmm0: u64) {
    fill(guest() + REC_OFF, 0, 0x100);
    ocerz_st(guest() + RES_OFF, 8, rax);
    ocerz_st(guest() + RES_OFF + 8, 8, xmm0);
}

fn bind(at: u64, notation: &str) -> usize {
    let addr = intern(at, notation);
    check!(addr != 0, "interning the recorder {at:#x} as {notation} returned null");
    if addr != 0 {
        note_new(addr, notation);
    }
    addr
}

fn bind_recorder(notation: &str) -> usize {
    bind(guest(), notation)
}

fn place_of(word: usize, xmm: usize, stack: usize) -> String {
    if word < xmm {
        format!("integer register {word}")
    } else if word < stack {
        format!("xmm {}", word - xmm)
    } else {
        format!("stack slot {}", word - stack)
    }
}

fn expect_word(what: &str, word: usize, want: u64) {
    let got = rec_word(word);
    check!(
        got == want,
        "{what}: the guest's {} held {got:#x}, want {want:#x}",
        place_of(word, REC_XMM, REC_STACK)
    );
}

fn expect_ran(what: &str) {
    let n = rec_word(REC_COUNT);
    check!(n == 1, "{what}: the guest recorder ran {n} times, want once");
}

/// The slot as a function pointer of type `F`.
///
/// # Safety
/// `F` is the `extern "C"` function pointer type matching the notation the slot was bound under.
unsafe fn slot_fn<F: Copy>(addr: usize) -> F {
    // SAFETY: a function pointer is an address.
    unsafe { core::mem::transmute_copy::<usize, F>(&addr) }
}

fn narrow_results() {
    let cases: [(&str, u32, u64); 4] = [
        ("b()", 0xffff_ff80, 0xffff_ffff_ffff_ff80),
        ("B()", 0x80, 0x80),
        ("h()", 0xffff_8080, 0xffff_ffff_ffff_8080),
        ("H()", 0x8080, 0x8080),
    ];
    let addr = cases.map(|c| bind_recorder(c.0));
    for (i, (notation, w0, x0)) in cases.into_iter().enumerate() {
        if addr[i] == 0 {
            continue;
        }
        guest_prime(0xdead_beef_cafe_8080, 0);
        // SAFETY: each slot's matching prototype.
        let got = unsafe {
            match i {
                0 => slot_fn::<extern "C" fn() -> i8>(addr[i])() as i32 as u32,
                1 => u32::from(slot_fn::<extern "C" fn() -> u8>(addr[i])()),
                2 => slot_fn::<extern "C" fn() -> i16>(addr[i])() as i32 as u32,
                _ => u32::from(slot_fn::<extern "C" fn() -> u16>(addr[i])()),
            }
        };
        expect_ran(notation);
        check!(got == w0, "{notation}: a native caller read w0 {got:#x}, want {w0:#x}");
        guest_prime(0xdead_beef_cafe_8080, 0x4010_0000_0000_0000);
        let stack = [0u8; 16];
        if let Some((ox, ov)) = dispatch8(addr[i], &[0; 8], &[0; 8], stack.as_ptr(), core::ptr::null_mut()) {
            expect_ran(notation);
            check!(
                ox == [x0, 0] && zero(&ov),
                "{notation}: dispatch left x {ox:x?} v {ov:x?}, want x0 {x0:#x}"
            );
        }
    }
}

fn narrow_registers() {
    let garbage: [u64; 8] = [
        0xdead_beef_cafe_12ff,
        0xdead_beef_cafe_12ff,
        0xdead_beef_cafe_80ff,
        0xdead_beef_cafe_80ff,
        0x0123_4567_89ab_cd80,
        0x0123_4567_89ab_cd80,
        0x0123_4567_89ab_8f80,
        0x0123_4567_89ab_8f80,
    ];
    let want: [u64; 8] = [
        0xffff_ffff_ffff_ffff,
        0xff,
        0xffff_ffff_ffff_80ff,
        0x80ff,
        0xffff_ffff_ffff_ff80,
        0x80,
        0xffff_ffff_ffff_8f80,
        0x8f80,
    ];
    let a4 = bind_recorder("B(bBhH)");
    let a8 = bind_recorder("l(bBhHbBhH)");
    let afp = bind_recorder("d(bdBdhfHf)");

    if a4 != 0 {
        let what = "B(bBhH) called natively";
        // SAFETY: the matching prototype.
        let f = unsafe { slot_fn::<extern "C" fn(i8, u8, i16, u16) -> u8>(a4) };
        guest_prime(0xdead_beef_cafe_1280, 0);
        let w0 = f(-128, 0x80, -32768, 0x8000);
        expect_ran(what);
        expect_word(what, 0, 0xffff_ffff_ffff_ff80);
        expect_word(what, 1, 0x80);
        expect_word(what, 2, 0xffff_ffff_ffff_8000);
        expect_word(what, 3, 0x8000);
        check!(w0 == 0x80, "{what}: w0 is {w0:#x}, want 0x80");
    }
    if a8 != 0 {
        let what = "l(bBhHbBhH) dispatched with garbage above the low bits";
        let stack = [0xa5u8; 16];
        guest_prime(0xfedc_ba98_7654_3210, 0);
        if let Some((ox, _)) = dispatch8(a8, &garbage, &[0; 8], stack.as_ptr(), core::ptr::null_mut()) {
            expect_ran(what);
            for (i, &w) in want.iter().enumerate().take(6) {
                expect_word(what, i, w);
            }
            expect_word(what, REC_STACK, want[6]);
            expect_word(what, REC_STACK + 1, want[7]);
            check!(
                ox[0] == 0xfedc_ba98_7654_3210,
                "{what}: x0 is {:#x}, want the guest's whole rax",
                ox[0]
            );
        }
    }
    if afp != 0 {
        let what = "d(bdBdhfHf) called natively";
        // SAFETY: the matching prototype.
        let f = unsafe { slot_fn::<extern "C" fn(i8, f64, u8, f64, i16, f32, u16, f32) -> f64>(afp) };
        guest_prime(0xdead_beef_cafe_8080, 0x4008_8000_0000_0000);
        let bits = f(-1, 1.5, 0xff, -2.25, -1, 0.5, 0xffff, -0.75).to_bits();
        expect_ran(what);
        expect_word(what, 0, u64::MAX);
        expect_word(what, 1, 0xff);
        expect_word(what, 2, u64::MAX);
        expect_word(what, 3, 0xffff);
        expect_word(what, REC_XMM, 0x3ff8_0000_0000_0000);
        expect_word(what, REC_XMM + 1, 0xc002_0000_0000_0000);
        expect_word(what, REC_XMM + 2, 0x3f00_0000);
        expect_word(what, REC_XMM + 3, 0xbf40_0000);
        check!(
            bits == 0x4008_8000_0000_0000,
            "{what}: returned {bits:#x}, want the guest's xmm0"
        );
    }
}

fn narrow_stack() {
    let ints: [i32; 8] = [
        0x8000_0001u32 as i32,
        2,
        -3,
        0x7fff_fffc,
        0x8000_0005u32 as i32,
        6,
        -7,
        0xffff_fff8u32 as i32,
    ];
    let packed: [u8; 16] = [
        0x80, 0xa5, 0x01, 0x80, 0xff, 0xa5, 0xfe, 0xff, 0x09, 0, 0, 0x80, 0xa5, 0xa5, 0xa5, 0xa5,
    ];
    let want16: [u64; 16] = [
        0xffff_ffff_ffff_ff81,
        0xffff_ffff_ffff_8002,
        0x83,
        0x8004,
        0x05,
        0x06,
        0xf7,
        0xfff8,
        0xffff_ffff_ffff_ff89,
        0x700a,
        0x8b,
        0x800c,
        0x7f,
        0x7fff,
        0xff,
        0xffff,
    ];
    let a13 = bind_recorder("l(iiiiiiiibhBHi)");
    let a16 = bind_recorder("h(bhBHbhBHbhBHbhBH)");
    let wide = |v: i32| i64::from(v) as u64;

    if a13 != 0 {
        let what = "l(iiiiiiiibhBHi) called natively";
        type F13 = extern "C" fn(i32, i32, i32, i32, i32, i32, i32, i32, i8, i16, u8, u16, i32) -> i64;
        // SAFETY: the matching prototype.
        let f = unsafe { slot_fn::<F13>(a13) };
        guest_prime(0x0123_4567_89ab_cdef, 0);
        let [a, b, c, d, e, g, h, i] = ints;
        let r = f(
            a,
            b,
            c,
            d,
            e,
            g,
            h,
            i,
            -2,
            0x8001u16 as i16,
            0xfe,
            0x8001,
            0x8000_0009u32 as i32,
        );
        expect_ran(what);
        for k in 0..6 {
            expect_word(what, k, wide(ints[k]));
        }
        expect_word(what, REC_STACK, wide(ints[6]));
        expect_word(what, REC_STACK + 1, wide(ints[7]));
        expect_word(what, REC_STACK + 2, 0xffff_ffff_ffff_fffe);
        expect_word(what, REC_STACK + 3, 0xffff_ffff_ffff_8001);
        expect_word(what, REC_STACK + 4, 0xfe);
        expect_word(what, REC_STACK + 5, 0x8001);
        expect_word(what, REC_STACK + 6, 0xffff_ffff_8000_0009);
        check!(
            r == 0x0123_4567_89ab_cdef,
            "{what}: returned {r:#x}, want the guest's whole rax"
        );

        let what = "l(iiiiiiiibhBHi) dispatched with a hand-packed stack";
        let x = ints.map(|v| 0xdead_beef_0000_0000 | u64::from(v as u32));
        guest_prime(0xdead_beef_cafe_1280, 0);
        if let Some((ox, _)) = dispatch8(a13, &x, &[0; 8], packed.as_ptr(), core::ptr::null_mut()) {
            expect_ran(what);
            for k in 0..6 {
                expect_word(what, k, wide(ints[k]));
            }
            expect_word(what, REC_STACK, wide(ints[6]));
            expect_word(what, REC_STACK + 1, wide(ints[7]));
            expect_word(what, REC_STACK + 2, 0xffff_ffff_ffff_ff80);
            expect_word(what, REC_STACK + 3, 0xffff_ffff_ffff_8001);
            expect_word(what, REC_STACK + 4, 0xff);
            expect_word(what, REC_STACK + 5, 0xfffe);
            expect_word(what, REC_STACK + 6, 0xffff_ffff_8000_0009);
            check!(
                ox[0] == 0xdead_beef_cafe_1280,
                "{what}: x0 is {:#x}, want the guest's whole rax",
                ox[0]
            );
        }
    }
    if a16 != 0 {
        let what = "h(bhBHbhBHbhBHbhBH) called natively";
        type F16 = extern "C" fn(i8, i16, u8, u16, i8, i16, u8, u16, i8, i16, u8, u16, i8, i16, u8, u16) -> i16;
        // SAFETY: the matching prototype.
        let f = unsafe { slot_fn::<F16>(a16) };
        guest_prime(0xdead_beef_cafe_7ffe, 0);
        let w0 = f(
            0x81u8 as i8,
            0x8002u16 as i16,
            0x83,
            0x8004,
            5,
            6,
            0xf7,
            0xfff8,
            0x89u8 as i8,
            0x700a,
            0x8b,
            0x800c,
            0x7f,
            0x7fff,
            0xff,
            0xffff,
        ) as i32 as u32;
        expect_ran(what);
        for (i, &w) in want16.iter().enumerate().take(6) {
            expect_word(what, i, w);
        }
        for (i, &w) in want16.iter().enumerate().skip(6) {
            expect_word(what, REC_STACK + i - 6, w);
        }
        check!(w0 == 0x7ffe, "{what}: w0 is {w0:#x}, want 0x7ffe");
    }
}

/// Runs `f` on a new thread attached to the test's VM.
fn attached(what: &'static str, f: fn()) {
    let t = std::thread::spawn(move || {
        // SAFETY: the harness VM, which lives for the process.
        let cpu = unsafe { thread_attach(VM.load(Relaxed)) };
        check!(
            !cpu.is_null(),
            "attaching a created thread returned null, so no {what} callback reaches guest code"
        );
        if cpu.is_null() {
            return;
        }
        f();
        thread_detach();
    });
    check!(t.join().is_ok(), "the {what} thread failed");
}

fn cls_size(c: u8) -> usize {
    match c {
        b'b' | b'B' => 1,
        b'h' | b'H' => 2,
        b'i' | b'u' | b'f' => 4,
        _ => 8,
    }
}

fn is_fp(c: u8) -> bool {
    c == b'f' || c == b'd'
}

fn member_bits(c: u8, arg: usize, m: usize) -> u64 {
    let k = (arg * 16 + m) as u64;
    match c {
        b'f' => u64::from(0x3fa0_0000u32.wrapping_add((k as u32).wrapping_mul(0x1001))),
        b'd' => 0x3ff4_0000_0000_0000 + k * 0x0000_0100_0000_0001,
        b'b' | b'B' => u64::from((0x81 + 7 * k) as u8),
        b'h' | b'H' => u64::from((0x8123 + 0x301 * k) as u16),
        b'i' | b'u' => u64::from(0x8000_1234u32.wrapping_add(0x10101u32.wrapping_mul(k as u32))),
        b'p' => guest() + 0x3000 + 8 * k,
        _ => 0xc0de_0000_0000_0000 + k * 0x0000_0001_0001_0001,
    }
}

/// Writes structure `ty` as argument `arg` into `out`, which holds at least its size.
fn build_into(out: &mut [u8], ty: i32, arg: usize) {
    let t = &ST_TYPES[ty as usize];
    out[..t.size].fill(0);
    for (m, &c) in t.cls.iter().enumerate() {
        let bits = member_bits(c, arg, m).to_le_bytes();
        out[t.off[m]..t.off[m] + cls_size(c)].copy_from_slice(&bits[..cls_size(c)]);
    }
}

fn build<T: Copy>(ty: i32, arg: usize) -> T {
    assert_eq!(size_of::<T>(), ST_TYPES[ty as usize].size);
    let mut bytes = [0u8; STRUCT_BYTES];
    build_into(&mut bytes, ty, arg);
    // SAFETY: T is a repr(C) record of integers, floats and pointers, of that size.
    unsafe { bytes.as_ptr().cast::<T>().read_unaligned() }
}

fn keep<T: Copy>(r: T) {
    let mut out = CB_OUT.lock().unwrap();
    // SAFETY: T's bytes, fewer than the buffer's; every byte read back is compared member by member.
    unsafe { core::ptr::copy_nonoverlapping((&raw const r).cast::<u8>(), out.as_mut_ptr(), size_of::<T>()) };
}

fn cb_scalar(c: u8, i: usize) -> u64 {
    member_bits(c, i, 15)
}

fn cb_float(i: usize) -> f32 {
    f32::from_bits(cb_scalar(b'f', i) as u32)
}

fn cb_double(i: usize) -> f64 {
    f64::from_bits(cb_scalar(b'd', i))
}

fn guest_scalar(c: u8, bits: u64) -> u64 {
    match c {
        b'b' => i64::from(bits as u8 as i8) as u64,
        b'B' => u64::from(bits as u8),
        b'h' => i64::from(bits as u16 as i16) as u64,
        b'H' => u64::from(bits as u16),
        b'i' => i64::from(bits as u32 as i32) as u64,
        b'u' | b'f' => u64::from(bits as u32),
        _ => bits,
    }
}

/// The number of System V eightbytes a structure travels in registers as (0: in memory), and each one's class.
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

fn srec_word(i: usize) -> u64 {
    ld(guest() + SREC_REC + 8 * i as u64, 8)
}

fn srec_clear() {
    fill(guest() + SREC_REC, 0, 0x100);
    fill(guest() + SREC_RES, 0, 0x140);
}

fn srec_memory_result(bytes: &[u8]) {
    ocerz_st(guest() + SREC_RES + 32, 8, bytes.len() as u64);
    common::put_guest(guest() + SREC_RES + SREC_MEM, bytes);
}

fn bind_struct(notation: &str) -> usize {
    bind(guest() + SREC_OFF, notation)
}

#[derive(Default)]
struct CbWant {
    gpr: Vec<u64>,
    xmm: Vec<u64>,
    stack: Vec<u64>,
    hidden: usize,
}

fn word_at(b: &[u8], k: usize) -> u64 {
    u64::from_le_bytes(b[8 * k..8 * k + 8].try_into().unwrap())
}

fn expect(c: &StCase) -> CbWant {
    let mut w = CbWant::default();
    if c.ret == b'{' && ST_TYPES[c.ret_type as usize].size > 16 {
        w.hidden = 1;
        w.gpr.push(0);
    }
    let push_stack = |s: &mut Vec<u64>, v| {
        if s.len() < SREC_SLOTS {
            s.push(v);
        }
    };
    for (i, &a) in c.args.iter().enumerate() {
        if a != b'{' {
            let v = guest_scalar(a, cb_scalar(a, i));
            if is_fp(a) && w.xmm.len() < 8 {
                w.xmm.push(v);
            } else if !is_fp(a) && w.gpr.len() < 6 {
                w.gpr.push(v);
            } else {
                push_stack(&mut w.stack, v);
            }
            continue;
        }
        let t = &ST_TYPES[c.types[i] as usize];
        let mut bytes = [0u8; STRUCT_BYTES];
        let (n, cls) = sysv_class(t);
        build_into(&mut bytes, c.types[i], i);
        let ni = cls[..n].iter().filter(|&&k| k == b'I').count();
        if n != 0 && w.gpr.len() + ni <= 6 && w.xmm.len() + (n - ni) <= 8 {
            for (k, &class) in cls[..n].iter().enumerate() {
                if class == b'I' {
                    w.gpr.push(word_at(&bytes, k));
                } else {
                    w.xmm.push(word_at(&bytes, k));
                }
            }
        } else {
            for k in 0..t.size.div_ceil(8) {
                push_stack(&mut w.stack, word_at(&bytes, k));
            }
        }
    }
    w
}

/// Loads the recorder's result block for `c`: what the native caller should receive.
fn prime(c: &StCase) -> [u8; STRUCT_BYTES] {
    srec_clear();
    let mut want = [0u8; STRUCT_BYTES];
    let res = guest() + SREC_RES;
    if c.ret == b'L' {
        let v = 0x0123_4567_89ab_cdefu64;
        ocerz_st(res, 8, v);
        want[..8].copy_from_slice(&v.to_le_bytes());
    } else if c.ret == b'd' {
        let v = 0x4009_21fb_5444_2d18u64;
        ocerz_st(res + 16, 8, v);
        want[..8].copy_from_slice(&v.to_le_bytes());
    } else if c.ret == b'{' {
        let t = &ST_TYPES[c.ret_type as usize];
        let (n, cls) = sysv_class(t);
        build_into(&mut want, c.ret_type, CB_RES_ARG);
        if n == 0 {
            srec_memory_result(&want[..t.size]);
            return want;
        }
        let mut words = [0u8; 16];
        words.copy_from_slice(&want[..16]);
        for (k, b) in words.iter_mut().enumerate().skip(t.size) {
            *b = 0xc0 | k as u8;
        }
        let (mut ri, mut si) = (0, 0);
        for (k, &class) in cls[..n].iter().enumerate() {
            if class == b'I' {
                ocerz_st(res + 8 * ri, 8, word_at(&words, k));
                ri += 1;
            } else {
                ocerz_st(res + 16 + 8 * si, 8, word_at(&words, k));
                si += 1;
            }
        }
    }
    want
}

fn run_native(c: &StCase) {
    let addr = bind_struct(c.sig);
    if addr == 0 {
        return;
    }
    let w = expect(c);
    let want = prime(c);
    CB_OUT.lock().unwrap().fill(0x5a);
    // SAFETY: a slot bound under the case's notation.
    unsafe { (c.call)(addr as *mut c_void) };
    let sig = c.sig;
    let ran = srec_word(SREC_COUNT);
    check!(ran == 1, "{sig} called natively: the guest recorder ran {ran} times");
    if ran != 1 {
        return;
    }
    if w.hidden != 0 {
        check!(
            srec_word(0) != 0,
            "{sig}: rdi is null, want space for the MEMORY result"
        );
    }
    for (k, &v) in w.gpr.iter().enumerate().skip(w.hidden) {
        check!(
            srec_word(k) == v,
            "{sig}: guest integer register {k} held {:#x}, want {v:#x}",
            srec_word(k)
        );
    }
    for (k, &v) in w.xmm.iter().enumerate() {
        let got = srec_word(SREC_XMM + k);
        check!(got == v, "{sig}: guest xmm{k} held {got:#x}, want {v:#x}");
    }
    for (k, &v) in w.stack.iter().enumerate() {
        let got = srec_word(SREC_STACK + k);
        check!(got == v, "{sig}: guest stack eightbyte {k} held {got:#x}, want {v:#x}");
    }
    let out = *CB_OUT.lock().unwrap();
    if c.ret == b'{' {
        let t = &ST_TYPES[c.ret_type as usize];
        for (m, &cls) in t.cls.iter().enumerate() {
            let range = t.off[m]..t.off[m] + cls_size(cls);
            let (g, e) = (&out[range.clone()], &want[range]);
            check!(
                g == e,
                "{sig}: result member {m} ({}) of {} is {g:02x?}, want {e:02x?}",
                cls as char,
                t.notation
            );
        }
    } else if c.ret != b'v' {
        let (g, e) = (word_at(&out, 0), word_at(&want, 0));
        check!(
            g == e,
            "{sig}: the result reached the native caller as {g:#x}, want {e:#x}"
        );
    }
}

fn expect_srec(what: &str, word: usize, want: u64) {
    let got = srec_word(word);
    check!(
        got == want,
        "{what}: the guest's {} held {got:#x}, want {want:#x}",
        place_of(word, SREC_XMM, SREC_STACK)
    );
}

fn expect_srec_ran(what: &str, times: u64) {
    let n = srec_word(SREC_COUNT);
    check!(n == times, "{what}: the guest recorder ran {n} times, want {times}");
}

fn put_bytes(at: &mut [u8], off: usize, v: u64, len: usize) {
    at[off..off + len].copy_from_slice(&v.to_le_bytes()[..len]);
}

const NULL8: *mut u8 = core::ptr::null_mut();

fn struct_dispatch_small() {
    let junk = [0xdead_beef_cafe_f00du64; 8];
    let vjunk = [0x7ff8_dead_0000_beefu64; 8];
    let mut stack = [0xa5u8; 64];

    let what = "{B}({B}{h}{fi}) dispatched with garbage above each structure";
    let a = bind_struct("{B}({B}{h}{fi})");
    let mut x = junk;
    x[..3].copy_from_slice(&[0xdead_beef_cafe_12b1, 0xdead_beef_cafe_8002, 0x0000_0009_4049_0fdb]);
    srec_clear();
    ocerz_st(guest() + SREC_RES, 8, 0xdead_beef_cafe_12c3);
    ocerz_st(guest() + SREC_RES + 8, 8, 0x1122_3344_5566_7788);
    if let Some((ox, ov)) = dispatch8(a, &x, &vjunk, stack.as_ptr(), NULL8) {
        expect_srec_ran(what, 1);
        expect_srec(what, 0, 0xb1);
        expect_srec(what, 1, 0x8002);
        expect_srec(what, 2, 0x0000_0009_4049_0fdb);
        check!(
            ox == [0xc3, 0] && zero(&ov),
            "{what}: x {ox:x?} v {ov:x?}, want x0 0xc3 alone"
        );
    }

    let what = "{fff}(dddddd{fff}f) dispatched with the aggregate spilled";
    let a = bind_struct("{fff}(dddddd{fff}f)");
    let v: [u64; 8] = core::array::from_fn(|k| 0x4000_0000_0000_0000 + k as u64);
    for k in 0..4 {
        put_bytes(&mut stack, 4 * k, 0x3fa0_0001 + k as u64, 4);
    }
    srec_clear();
    ocerz_st(guest() + SREC_RES + 16, 8, 0x40a0_0001_40a0_0002);
    ocerz_st(guest() + SREC_RES + 24, 8, 0xdead_beef_40a0_0003);
    if let Some((ox, ov)) = dispatch8(a, &junk, &v, stack.as_ptr(), NULL8) {
        expect_srec_ran(what, 1);
        for k in 0..6 {
            expect_srec(what, SREC_XMM + k, 0x4000_0000_0000_0000 + k as u64);
        }
        expect_srec(what, SREC_XMM + 6, 0x3fa0_0002_3fa0_0001);
        expect_srec(what, SREC_XMM + 7, 0x3fa0_0003);
        expect_srec(what, SREC_STACK, 0x3fa0_0004);
        check!(
            ov == [0x40a0_0002, 0x40a0_0001, 0x40a0_0003, 0] && zero(&ox),
            "{what}: d0..d3 are {ov:x?}"
        );
    }

    let what = "{dddd}(ddddddd{dddd}d) dispatched with the aggregate and the double after it stacked";
    let a = bind_struct("{dddd}(ddddddd{dddd}d)");
    let v: [u64; 8] = core::array::from_fn(|k| 0x4010_0000_0000_0000 + k as u64);
    stack.fill(0xa5);
    for k in 0..4 {
        put_bytes(&mut stack, 8 * k, 0x4020_0000_0000_0000 + k as u64, 8);
    }
    put_bytes(&mut stack, 32, 0x4030_0000_0000_0009, 8);
    srec_clear();
    let mut res = [0u8; 32];
    for k in 0..4 {
        put_bytes(&mut res, 8 * k, 0x4040_0000_0000_0000 + k as u64, 8);
    }
    srec_memory_result(&res);
    if let Some((ox, ov)) = dispatch8(a, &junk, &v, stack.as_ptr(), NULL8) {
        expect_srec_ran(what, 1);
        check!(
            srec_word(0) != 0,
            "{what}: rdi is null, want space for the MEMORY result"
        );
        for k in 0..7 {
            expect_srec(what, SREC_XMM + k, 0x4010_0000_0000_0000 + k as u64);
        }
        expect_srec(what, SREC_XMM + 7, 0x4030_0000_0000_0009);
        for k in 0..4 {
            expect_srec(what, SREC_STACK + k, 0x4020_0000_0000_0000 + k as u64);
        }
        for (k, &got) in ov.iter().enumerate() {
            check!(got == 0x4040_0000_0000_0000 + k as u64, "{what}: d{k} is {got:#x}");
        }
        check!(zero(&ox), "{what}: x0 or x1 is not zero after an aggregate result");
    }

    let what = "{LL}(LLLLLLL{LL}L) dispatched with the structure and the long after it stacked";
    let a = bind_struct("{LL}(LLLLLLL{LL}L)");
    let x: [u64; 8] = core::array::from_fn(|k| 0x1000 + k as u64);
    stack.fill(0xa5);
    put_bytes(&mut stack, 0, 0xaaaa_aaaa_aaaa_aaa1, 8);
    put_bytes(&mut stack, 8, 0xbbbb_bbbb_bbbb_bbb2, 8);
    put_bytes(&mut stack, 16, 0xcccc_cccc_cccc_ccc3, 8);
    srec_clear();
    ocerz_st(guest() + SREC_RES, 8, 0x0102_0304_0506_0708);
    ocerz_st(guest() + SREC_RES + 8, 8, 0x1112_1314_1516_1718);
    if let Some((ox, ov)) = dispatch8(a, &x, &vjunk, stack.as_ptr(), NULL8) {
        expect_srec_ran(what, 1);
        for k in 0..6 {
            expect_srec(what, k, 0x1000 + k as u64);
        }
        expect_srec(what, SREC_STACK, 0x1006);
        expect_srec(what, SREC_STACK + 1, 0xaaaa_aaaa_aaaa_aaa1);
        expect_srec(what, SREC_STACK + 2, 0xbbbb_bbbb_bbbb_bbb2);
        expect_srec(what, SREC_STACK + 3, 0xcccc_cccc_cccc_ccc3);
        check!(
            ox == [0x0102_0304_0506_0708, 0x1112_1314_1516_1718] && zero(&ov),
            "{what}: x0 and x1 are {ox:x?}, want rax and rdx"
        );
    }
    let what = "{LL}(LLLLLLL{LL}L) dispatched with no stack";
    srec_clear();
    if let Some((ox, ov)) = dispatch8(a, &x, &vjunk, core::ptr::null(), NULL8) {
        expect_srec_ran(what, 0);
        check!(
            zero(&ox) && zero(&ov),
            "{what}: a refused callback left {ox:x?} {ov:x?}"
        );
    }
}

fn struct_dispatch_memory() {
    let cpu = vm_current_cpu();
    let junk = [0xdead_beef_cafe_f00du64; 8];
    let vjunk = [0x7ff8_dead_0000_beefu64; 8];
    let stack = [0xa5u8; 64];

    let what = "{LLL}({LLL}) dispatched with a buffer in x8";
    let a = bind_struct("{LLL}({LLL})");
    let src = [0x1111_1111_1111_1111u64, 0x2222_2222_2222_2222, 0x3333_3333_3333_3333];
    let mut x = junk;
    x[0] = src.as_ptr() as u64;
    let mut buf = [0x77u8; 64];
    let mut res = [0u8; 24];
    for k in 0..3 {
        put_bytes(&mut res, 8 * k, 0xa0a0_a0a0_a0a0_a0a1 + k as u64, 8);
    }
    srec_clear();
    srec_memory_result(&res);
    if let Some((ox, ov)) = dispatch8(a, &x, &vjunk, stack.as_ptr(), buf.as_mut_ptr()) {
        expect_srec_ran(what, 1);
        let rdi = srec_word(0);
        // SAFETY: this thread's cpu.
        let top = unsafe { cpu.as_ref() }.map_or(0, |c| c.gpr[RSP as usize] - 128);
        check!(
            !cpu.is_null() && rdi + 24 <= top && rdi + 64 > top,
            "{what}: the result pointer {rdi:#x} is not just below the stack top {top:#x}"
        );
        for (k, &v) in src.iter().enumerate() {
            expect_srec(what, SREC_STACK + k, v);
        }
        check!(
            buf[..24] == res,
            "{what}: the x8 buffer does not hold the structure the guest wrote"
        );
        check!(
            buf[24..].iter().all(|&b| b == 0x77),
            "{what}: bytes past the structure were written"
        );
        check!(
            zero(&ox) && zero(&ov),
            "{what}: x {ox:x?} v {ov:x?}, want zero beside an x8 result"
        );
    }

    let what = "{LLL}({LLL}) dispatched with x8 null";
    srec_clear();
    srec_memory_result(&res);
    if let Some((ox, ov)) = dispatch8(a, &x, &vjunk, stack.as_ptr(), NULL8) {
        expect_srec_ran(what, 0);
        check!(
            zero(&ox) && zero(&ov),
            "{what}: a refused callback left {ox:x?} {ov:x?}"
        );
    }
    let what = "{LLL}({LLL}) dispatched with a null copy address";
    x[0] = 0;
    buf.fill(0x77);
    srec_clear();
    srec_memory_result(&res);
    if let Some((ox, ov)) = dispatch8(a, &x, &vjunk, stack.as_ptr(), buf.as_mut_ptr()) {
        expect_srec_ran(what, 0);
        check!(
            buf.iter().all(|&b| b == 0x77) && zero(&ox) && zero(&ov),
            "{what}: a refused callback left something"
        );
    }

    let what = "{pdi}({pdi}) dispatched through a copy and an x8 buffer";
    let a = bind_struct("{pdi}({pdi})");
    let mut pdi = [0u8; 24];
    put_bytes(&mut pdi, 0, guest() + 0x40, 8);
    put_bytes(&mut pdi, 8, 0x3ff8_0000_0000_0000, 8);
    put_bytes(&mut pdi, 16, 0x7fff_ffff, 4);
    let mut x = junk;
    x[0] = pdi.as_ptr() as u64;
    let mut res = [0u8; 24];
    put_bytes(&mut res, 0, guest() + 0x48, 8);
    put_bytes(&mut res, 8, 0x4000_0000_0000_0000, 8);
    put_bytes(&mut res, 16, 0x8000_0000, 4);
    buf.fill(0x77);
    srec_clear();
    srec_memory_result(&res);
    if dispatch8(a, &x, &vjunk, stack.as_ptr(), buf.as_mut_ptr()).is_some() {
        expect_srec_ran(what, 1);
        expect_srec(what, SREC_STACK, guest() + 0x40);
        expect_srec(what, SREC_STACK + 1, 0x3ff8_0000_0000_0000);
        expect_srec(what, SREC_STACK + 2, 0x7fff_ffff);
        check!(
            buf[..24] == res,
            "{what}: the x8 buffer does not hold what the guest returned"
        );
    }
}

extern "C" fn native_cmp(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: qsort's two elements.
    let (x, y) = unsafe { (*a.cast::<i32>(), *b.cast::<i32>()) };
    NATIVE_CMP_CALLS.fetch_add(1, Relaxed);
    x.cmp(&y) as i32
}

fn guest_sp() -> u64 {
    ((guest() + GUEST_SPAN - 0x100) & !0xf) - 8
}

fn new_cpu_for_qsort(comparator: u64) -> Box<Cpu> {
    let mut cpu = common::new_cpu();
    cpu.gpr[RDI as usize] = guest() + 0x1000;
    cpu.gpr[RSI as usize] = 8;
    cpu.gpr[RDX as usize] = 4;
    cpu.gpr[RCX as usize] = comparator;
    cpu.gpr[RSP as usize] = guest_sp();
    cpu
}

fn qsort_crossing(comparator: u64, place: &str) {
    let unsorted: [i32; 8] = [5, -3, 9, 0, 7, -8, 2, 2];
    let sorted: [i32; 8] = [-8, -3, 0, 2, 2, 5, 7, 9];
    let (r, sig) = parse(c"v(pLLc{i(pp)})");
    check!(r == OK, "{place}: v(pLLc{{i(pp)}}) does not parse ({r})");
    if r != OK {
        return;
    }
    let array = guest() + 0x1000;
    let sp = guest_sp();
    // SAFETY: eight ints of guest memory.
    unsafe { g2h(array).cast::<[i32; 8]>().write(unsorted) };
    let mut cpu = new_cpu_for_qsort(comparator);
    cpu.mxcsr = 0x1f80;
    ocerz_st(sp, 8, RET_ADDR);
    NATIVE_CMP_CALLS.store(0, Relaxed);
    // SAFETY: a parsed signature, the host's qsort and a CPU set up for it.
    let r = unsafe { abi_perform(&sig, libc::qsort as *const c_void, &mut *cpu) };
    // SAFETY: the same eight ints.
    let is_sorted = unsafe { g2h(array).cast::<[i32; 8]>().read() } == sorted;
    check!(
        r == OK && cpu.rip == RET_ADDR && cpu.gpr[RSP as usize] == sp + 8,
        "{place}: a bridged qsort returned {r} with rip {:#x}",
        cpu.rip
    );
    let calls = NATIVE_CMP_CALLS.load(Relaxed);
    check!(
        is_sorted && calls > 0,
        "{place}: sorted {is_sorted}, the native comparator ran {calls} times"
    );
}

/// (status, result) of abi_callback_convert.
fn convert(gptr: u64, notation: &CStr) -> (i32, u64) {
    let mut out = OUT_POISON;
    // SAFETY: a C string and a writable word.
    let r = unsafe { abi_callback_convert(gptr, notation.as_ptr(), &mut out) };
    (r, out)
}

fn test_convert() {
    let native = native_cmp as *const () as u64;
    let cached = libc::strcmp as *const () as u64;
    let bank = CMP_ADDR.load(Relaxed) as u64;
    let guest_fn = guest() + 0x40;
    let is_guest = |p| abi_is_guest_code(p) != 0;

    check!(
        !is_guest(native),
        "a function of the test binary, {native:#x}, is classed as guest code"
    );
    check!(
        !is_guest(cached) && !is_guest(libc::qsort as *const () as u64),
        "strcmp or qsort is classed as guest code"
    );
    check!(
        bank != 0 && !is_guest(bank),
        "the bank slot {bank:#x} is classed as guest code"
    );
    check!(
        is_guest(guest()) && is_guest(guest() + GUEST_SPAN - 1),
        "the guest mapping is not classed as guest code"
    );
    let (lo, hi) = (ocerz::mem::ARENA_LO.load(Relaxed), ocerz::mem::ARENA_HI.load(Relaxed));
    check!(
        is_guest(lo) && is_guest(hi - 1),
        "the ends of the reservation [{lo:#x}, {hi:#x}) are not guest code"
    );
    // SAFETY: a new anonymous page, unmapped below.
    unsafe {
        let (prot, flags) = (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON);
        let host = libc::mmap(core::ptr::null_mut(), 0x4000, prot, flags, -1, 0);
        if host != libc::MAP_FAILED {
            check!(
                is_guest(host as u64),
                "anonymous memory {host:p} is classed as host code"
            );
            libc::munmap(host, 0x4000);
        }
    }

    let (r, out) = convert(0, c"i(pp)");
    check!(r == OK && out == 0, "converting null returned {r} and {out:#x}");
    let (r, out) = convert(native, c"i(pp)");
    check!(
        r == OK && out == native,
        "converting a native function returned {r} and {out:#x}"
    );
    let (r, out) = convert(cached, c"i(pp)");
    check!(r == OK && out == cached, "converting strcmp returned {r} and {out:#x}");
    let (r, out) = convert(bank, c"i(pp)");
    check!(
        r == OK && out == bank,
        "converting a bank slot returned {r} and {out:#x}"
    );
    let (r, out) = convert(guest_fn, c"i(pp)");
    check!(
        r == OK && out != 0 && out != guest_fn,
        "converting guest code returned {r} and {out:#x}"
    );
    if r == OK && out != 0 && out != guest_fn {
        note_new(g2h(out) as usize, "converted guest function");
        let (r, again) = convert(guest_fn, c"i(pp)");
        // SAFETY: identity map.
        let interned = unsafe { h2g(intern(guest_fn, "i(pp)") as *const c_void) };
        check!(
            r == OK && again == out && out == interned,
            "converting again gave {again:#x}, want {interned:#x}"
        );
    }
    let (r, out) = convert(guest_fn + 8, c"i(pp");
    check!(r != OK && out == 0, "a malformed notation returned {r} and {out:#x}");
    // SAFETY: nowhere to put the result, which is refused.
    let r = unsafe { abi_callback_convert(native, c"i(pp)".as_ptr(), core::ptr::null_mut()) };
    check!(r != OK, "converting with nowhere to put the result succeeded");

    let before = intern(FN_ADJ_1, "i(pp)");
    if before != 0 {
        note_new(before, "slot before the native qsort");
    }
    let (r, sig) = parse(c"v(pLLc{i(pp)})");
    check!(r == OK, "v(pLLc{{i(pp)}}) does not parse ({r})");
    if r == OK {
        let want = [native, 0, intern(guest_fn, "i(pp)") as u64];
        for (comparator, want) in [native, 0, guest_fn].into_iter().zip(want) {
            let cpu = new_cpu_for_qsort(comparator);
            // SAFETY: a record of integers and pointers.
            let mut call: Box<AbiCall> = unsafe { Box::new(core::mem::zeroed()) };
            // SAFETY: a parsed signature, the CPU and a writable record.
            let r = unsafe { abi_read_guest(&sig, &*cpu, &mut *call) };
            check!(
                r == OK && call.x[3] == want,
                "rcx {comparator:#x} gave x3 {:#x} ({r}), want {want:#x}",
                call.x[3]
            );
        }
    }
    qsort_crossing(native, "with a free bank");
    let after = intern(FN_ADJ_2, "i(pp)");
    if after != 0 {
        note_new(after, "slot after the native qsort");
    }
    check!(
        before != 0 && after == before + BANK_STRIDE,
        "the slots either side of a bridged qsort are {before:#x} and {after:#x}, want adjacent"
    );
}

fn test_convert_full() {
    let native = native_cmp as *const () as u64;
    let (r, out) = convert(guest() + 0x80, c"i(pp)");
    check!(
        r != OK && out == 0,
        "converting guest code with the bank full returned {r} and {out:#x}"
    );
    let (r, out) = convert(native, c"i(pp)");
    check!(
        r == OK && out == native,
        "converting a native function with the bank full returned {r} and {out:#x}"
    );
    qsort_crossing(native, "with the bank full");
}

fn test_exhaustion() {
    let limit = BANK_SLOTS as u64 + 64;
    let before = used_slots();
    let (mut addr, mut first, mut handed) = (0, 0, 0);
    for i in 0..limit {
        addr = intern(FN_EXHAUST + 16 * i, "i(pp)");
        if addr == 0 {
            break;
        }
        if first == 0 {
            first = addr;
        }
        handed += 1;
        note_new(addr, "exhaustion");
    }
    check!(addr == 0, "interning {limit} functions never returned null");
    let used = used_slots();
    check!(
        used == BANK_SLOTS && before + handed == BANK_SLOTS,
        "the bank refused after {used} slots, {before} earlier and {handed} here"
    );
    check!(
        intern(FN_EXHAUST + 16 * (limit + 1), "i(pp)") == 0,
        "a new function after the refusal got a slot"
    );
    let cmp = CMP_ADDR.load(Relaxed);
    let again = intern(FN_A, "i(pp)");
    check!(
        again != 0 && again == cmp,
        "re-interning FN_A with the bank full gave {again:#x}, want {cmp:#x}"
    );
    if first != 0 {
        check!(
            intern(FN_EXHAUST, "i(pp)") == first,
            "re-interning the first exhaustion function moved"
        );
    }
}

fn main() {
    USED.lock().unwrap().resize(BANK_SLOTS, false);
    assert_eq!(ocerz::mem::mem_init_identity(ARENA), OK, "identity mem init");
    let at = ocerz::mem::ocerz_map_anywhere(GUEST_SPAN, libc::PROT_READ | libc::PROT_WRITE);
    assert_ne!(at, 0, "guest page alloc failed");
    GUEST.store(at, Relaxed);
    common::put_guest(at, &RECORDER);
    common::put_guest(at + SREC_OFF, &STRUCT_RECORDER);
    let mut vm = common::new_vm();
    vm.jit_enabled = 0;
    vm.jit_plain_mem.store(1, Relaxed);
    VM.store(Box::into_raw(vm), Relaxed);

    test_bank();
    test_parse();
    test_intern();
    test_refusal();
    test_convert();
    attached("narrow", || {
        narrow_results();
        narrow_registers();
        narrow_stack();
    });
    attached("structure", || {
        for c in &ST_CASES {
            run_native(c);
        }
        struct_dispatch_small();
        struct_dispatch_memory();
    });
    test_exhaustion();
    test_convert_full();
    common::report("callback");
}
