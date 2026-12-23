//! SSE instruction semantics, through `interp_sse` on a bare CPU.

mod common;

use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering::Relaxed};
use ocerz::cpu::Cpu;
use ocerz::decode::{X86Insn, X86Operand};
use ocerz::interp_sse::interp_sse;
use ocerz::mem::{ld, ocerz_st as st};
use ocerz::types::Vec128;
use ocerz::vm::Vm;
use std::sync::Mutex;
const RAX: usize = ocerz::cpu::RAX as usize;
const RCX: usize = ocerz::cpu::RCX as usize;
const RDX: usize = ocerz::cpu::RDX as usize;
use ocerz::cpu::{AF, CF, FLAG_FIXED1, IF_, OF, PF, SF, ZF};
use ocerz::decode::{
    OP_ADDPS, OP_ADDSS, OP_ANDNPS, OP_BLENDPS, OP_CMPPS, OP_COMISS, OP_CVTDQ2PS, OP_CVTSI2SD, OP_CVTSS2SI,
    OP_CVTTPS2DQ, OP_CVTTSD2SI, OP_CVTTSS2SI, OP_EXTRACTPS, OP_FWAIT, OP_INSERTPS, OP_MAXPS, OP_MINPS, OP_MOVAPS,
    OP_MOVD, OP_MOVDDUP, OP_MOVHLPS, OP_MOVLHPS, OP_MOVMSKPS, OP_MOVQX, OP_MOVSDX, OP_MOVSHDUP, OP_MOVSLDUP, OP_MOVSS,
    OP_PABSD, OP_PACKSSWB, OP_PADDD, OP_PADDSW, OP_PALIGNR, OP_PAVGB, OP_PBLENDW, OP_PCMPEQD, OP_PCMPGTB, OP_PEXTRB,
    OP_PEXTRD, OP_PINSRW, OP_PMOVMSKB, OP_PMOVSXBW, OP_PMOVZXBW, OP_PMULHW, OP_PSADBW, OP_PSHUFB, OP_PSHUFD, OP_PSLLD,
    OP_PSLLDQ, OP_PSRAD, OP_PSRLDQ, OP_PSUBUSB, OP_PTEST, OP_PUNPCKLBW, OP_PXOR, OP_RCPPS, OP_ROUNDPS, OP_ROUNDSD,
    OP_SHUFPS, OP_SQRTSD, OP_UCOMISD, OP_UCOMISS, OPK_IMM, OPK_MEM, OPK_REG, OPK_XMM,
};
use ocerz::types::EUNSUP;
const STEP_OK: i32 = ocerz::interp::STEP_OK as i32;

static SCRATCH: AtomicU64 = AtomicU64::new(0);
static FAILS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CHECKS: AtomicU64 = AtomicU64::new(0);

fn scratch() -> u64 {
    SCRATCH.load(Relaxed)
}

/// Records a failed check and goes on, as the C harness did.
macro_rules! check {
    ($c:expr) => {{
        CHECKS.fetch_add(1, Relaxed);
        if !($c) {
            FAILS
                .lock()
                .unwrap()
                .push(format!("{}:{}: {}", file!(), line!(), stringify!($c)));
        }
    }};
}

fn report() {
    let fails = FAILS.lock().unwrap();
    assert!(
        fails.is_empty(),
        "{} checks, failures:\n{}",
        CHECKS.load(Relaxed),
        fails.join("\n")
    );
}

/// The VM and CPU the harness runs on.
static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());

fn vm() -> *mut Vm {
    VM.load(Relaxed)
}

fn cpu() -> &'static mut Cpu {
    // SAFETY: the leaked VM; one test thread.
    unsafe { &mut (*vm()).cpu }
}

fn operand(kind: u32, reg: usize, size: i32) -> X86Operand {
    // SAFETY: a record of integers, valid zeroed.
    let mut o: X86Operand = unsafe { core::mem::zeroed() };
    o.kind = kind as u8;
    o.reg = reg as u8;
    o.size = size as u8;
    o
}

fn none(mut o: X86Operand) -> X86Operand {
    o.base = 0xff; // OCERZ_REG_NONE
    o.index = 0xff;
    o
}

fn insn() -> X86Insn {
    // SAFETY: a record of integers, valid zeroed.
    unsafe { core::mem::zeroed() }
}

fn reset_cpu() {
    let c = cpu();
    // SAFETY: a zeroed CPU, as the C harness's memset.
    unsafe { core::ptr::write_bytes(c, 0, 1) };
    c.rflags = FLAG_FIXED1 | IF_;
    c.mxcsr = 0x1f80;
}

fn xreg(r: usize, size: i32) -> X86Operand {
    operand(OPK_XMM, r, size)
}

fn greg(r: usize, size: i32) -> X86Operand {
    none(operand(OPK_REG, r, size))
}

fn imm(v: u64) -> X86Operand {
    let mut o = operand(OPK_IMM, 0, 1);
    o.imm = v;
    o
}

fn mem(gaddr: u64, size: i32) -> X86Operand {
    let mut o = none(operand(OPK_MEM, 0, size));
    o.disp = gaddr as i64;
    o
}

fn xi(op: u32, nops: i32, a: X86Operand, b: X86Operand, c: X86Operand) -> X86Insn {
    let mut i = insn();
    i.op = op as u16;
    i.nops = nops as u8;
    i.opsize = 16;
    i.ops[0] = a;
    i.ops[1] = b;
    i.ops[2] = c;
    i
}

fn q4f(a: f32, b: f32, c: f32, d: f32) -> Vec128 {
    let w = |x: f32, y: f32| u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32;
    Vec128 {
        lo: w(a, b),
        hi: w(c, d),
    }
}

fn q2d(a: f64, b: f64) -> Vec128 {
    Vec128 {
        lo: a.to_bits(),
        hi: b.to_bits(),
    }
}

fn bytes(q: Vec128) -> [u8; 16] {
    let mut b = [0; 16];
    b[..8].copy_from_slice(&q.lo.to_le_bytes());
    b[8..].copy_from_slice(&q.hi.to_le_bytes());
    b
}

fn lane_u8(q: Vec128, i: usize) -> u8 {
    bytes(q)[i]
}

fn lane_u16(q: Vec128, i: usize) -> u16 {
    u16::from_le_bytes(bytes(q)[2 * i..2 * i + 2].try_into().unwrap())
}

fn lane_u32(q: Vec128, i: usize) -> u32 {
    u32::from_le_bytes(bytes(q)[4 * i..4 * i + 4].try_into().unwrap())
}

fn lane_f(q: Vec128, i: usize) -> f32 {
    f32::from_bits(lane_u32(q, i))
}

fn lane_d(q: Vec128, i: usize) -> f64 {
    f64::from_bits(if i == 0 { q.lo } else { q.hi })
}

fn q16b(b: &[u8; 16]) -> Vec128 {
    let w = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    Vec128 {
        lo: w(&b[..8]),
        hi: w(&b[8..]),
    }
}

fn sse(i: &X86Insn) -> i32 {
    // SAFETY: the harness CPU and a built instruction; no VM, as in C.
    unsafe { interp_sse(core::ptr::null_mut(), cpu(), i) }
}

fn run(i: &X86Insn) {
    check!(sse(i) == STEP_OK);
}

fn test_below_sse_first() {
    let ins = xi(OP_FWAIT, 0, greg(0, 8), greg(1, 8), imm(0));
    let r: i32 = sse(&ins);
    check!(r == EUNSUP);
}
fn test_moves() {
    reset_cpu();
    cpu().xmm.0[1] = q4f(1.0, 2.0, 3.0, 4.0);
    let mut ins = xi(OP_MOVAPS, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(cpu().xmm.0[0].lo == cpu().xmm.0[1].lo && cpu().xmm.0[0].hi == cpu().xmm.0[1].hi);

    reset_cpu();
    cpu().xmm.0[0].lo = 0xaaaaaaaabbbbbbbb;
    cpu().xmm.0[0].hi = 0xccccccccdddddddd;
    cpu().xmm.0[1].lo = 0x1111111122222222;
    cpu().xmm.0[1].hi = 0x3333333344444444;
    ins = xi(OP_MOVSS, 2, xreg(0, 4), xreg(1, 4), imm(0));
    run(&ins);
    check!(lane_u32(cpu().xmm.0[0], 0) == 0x22222222);
    check!(lane_u32(cpu().xmm.0[0], 1) == 0xaaaaaaaa);
    check!(cpu().xmm.0[0].hi == 0xccccccccdddddddd);

    reset_cpu();
    cpu().xmm.0[0].lo = !0;
    cpu().xmm.0[0].hi = !0;
    st(scratch(), 4, 0x40490fdb);
    ins = xi(OP_MOVSS, 2, xreg(0, 4), mem(scratch(), 4), imm(0));
    run(&ins);
    check!(lane_u32(cpu().xmm.0[0], 0) == 0x40490fdb);
    check!(lane_u32(cpu().xmm.0[0], 1) == 0);
    check!(cpu().xmm.0[0].hi == 0);

    reset_cpu();
    cpu().xmm.0[0].lo = 1;
    cpu().xmm.0[0].hi = 0x99;
    cpu().xmm.0[1].lo = 0xdeadbeefcafebabe;
    cpu().xmm.0[1].hi = 0x7;
    ins = xi(OP_MOVSDX, 2, xreg(0, 8), xreg(1, 8), imm(0));
    run(&ins);
    check!(cpu().xmm.0[0].lo == 0xdeadbeefcafebabe);
    check!(cpu().xmm.0[0].hi == 0x99);

    reset_cpu();
    cpu().xmm.0[0].hi = !0;
    cpu().xmm.0[1].lo = 0x123456789a;
    cpu().xmm.0[1].hi = !0;
    ins = xi(OP_MOVQX, 2, xreg(0, 8), xreg(1, 8), imm(0));
    run(&ins);
    check!(cpu().xmm.0[0].lo == 0x123456789a);
    check!(cpu().xmm.0[0].hi == 0);

    reset_cpu();
    cpu().xmm.0[0].lo = !0;
    cpu().xmm.0[0].hi = !0;
    cpu().gpr[RAX] = 0xfeedface12345678;
    ins = xi(OP_MOVD, 2, xreg(0, 4), greg(RAX, 4), imm(0));
    run(&ins);
    check!(cpu().xmm.0[0].lo == 0x12345678);
    check!(cpu().xmm.0[0].hi == 0);

    reset_cpu();
    cpu().xmm.0[2] = q4f(-1.0, 2.0, -3.0, -4.0);
    cpu().gpr[RAX] = 0xffffffffffffffff;
    ins = xi(OP_MOVMSKPS, 2, greg(RAX, 4), xreg(2, 16), imm(0));
    run(&ins);
    check!(cpu().gpr[RAX] == 0xd);

    reset_cpu();
    cpu().xmm.0[0].lo = 0xA;
    cpu().xmm.0[0].hi = 0xB;
    cpu().xmm.0[1].lo = 0xC;
    cpu().xmm.0[1].hi = 0xD;
    ins = xi(OP_MOVLHPS, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(cpu().xmm.0[0].lo == 0xA && cpu().xmm.0[0].hi == 0xC);
    ins = xi(OP_MOVHLPS, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(cpu().xmm.0[0].lo == 0xD);

    reset_cpu();
    st(scratch(), 8, 0x0102030405060708);
    ins = xi(OP_MOVDDUP, 2, xreg(0, 16), mem(scratch(), 8), imm(0));
    run(&ins);
    check!(cpu().xmm.0[0].lo == 0x0102030405060708);
    check!(cpu().xmm.0[0].hi == 0x0102030405060708);

    reset_cpu();
    cpu().xmm.0[1] = q4f(1.0, 2.0, 3.0, 4.0);
    ins = xi(OP_MOVSHDUP, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(lane_f(cpu().xmm.0[0], 0) == 2.0 && lane_f(cpu().xmm.0[0], 1) == 2.0);
    check!(lane_f(cpu().xmm.0[0], 2) == 4.0 && lane_f(cpu().xmm.0[0], 3) == 4.0);
    ins = xi(OP_MOVSLDUP, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(lane_f(cpu().xmm.0[0], 0) == 1.0 && lane_f(cpu().xmm.0[0], 1) == 1.0);
    check!(lane_f(cpu().xmm.0[0], 2) == 3.0 && lane_f(cpu().xmm.0[0], 3) == 3.0);
}
fn test_fp_arith() {
    reset_cpu();
    cpu().xmm.0[0] = q4f(1.0, 2.0, 3.0, 4.0);
    cpu().xmm.0[1] = q4f(10.0, 20.0, 30.0, 40.0);
    let mut ins = xi(OP_ADDPS, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(lane_f(cpu().xmm.0[0], 0) == 11.0 && lane_f(cpu().xmm.0[0], 3) == 44.0);

    reset_cpu();
    cpu().xmm.0[0] = q4f(1.0, 2.0, 3.0, 4.0);
    cpu().xmm.0[1] = q4f(100.0, 200.0, 300.0, 400.0);
    ins = xi(OP_ADDSS, 2, xreg(0, 4), xreg(1, 4), imm(0));
    run(&ins);
    check!(lane_f(cpu().xmm.0[0], 0) == 101.0);
    check!(lane_f(cpu().xmm.0[0], 1) == 2.0 && lane_f(cpu().xmm.0[0], 3) == 4.0);

    reset_cpu();
    cpu().xmm.0[0] = q2d(7.0, 9.0);
    cpu().xmm.0[1] = q2d(16.0, 25.0);
    ins = xi(OP_SQRTSD, 2, xreg(0, 8), xreg(1, 8), imm(0));
    run(&ins);
    check!(lane_d(cpu().xmm.0[0], 0) == 4.0);
    check!(lane_d(cpu().xmm.0[0], 1) == 9.0);

    reset_cpu();
    cpu().xmm.0[1] = q4f(2.0, 4.0, 8.0, 0.5);
    ins = xi(OP_RCPPS, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(lane_f(cpu().xmm.0[0], 0) == 0.5 && lane_f(cpu().xmm.0[0], 3) == 2.0);
}
fn test_minmax_nan() {
    let nan: f32 = f32::NAN;
    reset_cpu();
    cpu().xmm.0[0] = q4f(nan, 1.0, 5.0, 2.0);
    cpu().xmm.0[1] = q4f(3.0, nan, 2.0, 5.0);
    let mut ins = xi(OP_MINPS, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(lane_f(cpu().xmm.0[0], 0) == 3.0);
    check!(lane_f(cpu().xmm.0[0], 1) != lane_f(cpu().xmm.0[0], 1));
    check!(lane_f(cpu().xmm.0[0], 2) == 2.0);
    check!(lane_f(cpu().xmm.0[0], 3) == 2.0);

    reset_cpu();
    cpu().xmm.0[0] = q4f(nan, 5.0, 2.0, 0.0);
    cpu().xmm.0[1] = q4f(3.0, 2.0, 5.0, -0.0);
    ins = xi(OP_MAXPS, 2, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(lane_f(cpu().xmm.0[0], 0) == 3.0);
    check!(lane_f(cpu().xmm.0[0], 1) == 5.0);
    check!(lane_f(cpu().xmm.0[0], 2) == 5.0);
    check!(lane_u32(cpu().xmm.0[0], 3) == 0x80000000);
}
fn test_cmpps() {
    let nan: f32 = f32::NAN;

    reset_cpu();
    cpu().xmm.0[0] = q4f(1.0, 2.0, nan, 4.0);
    cpu().xmm.0[1] = q4f(1.0, 9.0, nan, 4.0);
    let mut ins = xi(OP_CMPPS, 3, xreg(0, 16), xreg(1, 16), imm(0));
    run(&ins);
    check!(lane_u32(cpu().xmm.0[0], 0) == 0xffffffff);
    check!(lane_u32(cpu().xmm.0[0], 1) == 0);
    check!(lane_u32(cpu().xmm.0[0], 2) == 0);
    check!(lane_u32(cpu().xmm.0[0], 3) == 0xffffffff);

    reset_cpu();
    cpu().xmm.0[0] = q4f(1.0, nan, 3.0, nan);
    cpu().xmm.0[1] = q4f(2.0, 2.0, nan, nan);
    ins = xi(OP_CMPPS, 3, xreg(0, 16), xreg(1, 16), imm(3));
    run(&ins);
    check!(lane_u32(cpu().xmm.0[0], 0) == 0);
    check!(lane_u32(cpu().xmm.0[0], 1) == 0xffffffff);
    check!(lane_u32(cpu().xmm.0[0], 2) == 0xffffffff);
    check!(lane_u32(cpu().xmm.0[0], 3) == 0xffffffff);

    reset_cpu();
    cpu().xmm.0[0] = q4f(1.0, 2.0, nan, 4.0);
    cpu().xmm.0[1] = q4f(1.0, 9.0, 5.0, 4.0);
    ins = xi(OP_CMPPS, 3, xreg(0, 16), xreg(1, 16), imm(4));
    run(&ins);
    check!(lane_u32(cpu().xmm.0[0], 0) == 0);
    check!(lane_u32(cpu().xmm.0[0], 1) == 0xffffffff);
    check!(lane_u32(cpu().xmm.0[0], 2) == 0xffffffff);

    reset_cpu();
    cpu().xmm.0[0] = q4f(1.0, nan, 5.0, 2.0);
    cpu().xmm.0[1] = q4f(2.0, 3.0, 1.0, 2.0);
    ins = xi(OP_CMPPS, 3, xreg(0, 16), xreg(1, 16), imm(1));
    run(&ins);
    check!(lane_u32(cpu().xmm.0[0], 0) == 0xffffffff);
    check!(lane_u32(cpu().xmm.0[0], 1) == 0);
    check!(lane_u32(cpu().xmm.0[0], 2) == 0);
    reset_cpu();
    cpu().xmm.0[0] = q4f(1.0, nan, 5.0, 2.0);
    cpu().xmm.0[1] = q4f(2.0, 3.0, 1.0, 2.0);
    ins = xi(OP_CMPPS, 3, xreg(0, 16), xreg(1, 16), imm(5));
    run(&ins);
    check!(lane_u32(cpu().xmm.0[0], 0) == 0);
    check!(lane_u32(cpu().xmm.0[0], 1) == 0xffffffff);
    check!(lane_u32(cpu().xmm.0[0], 2) == 0xffffffff);
}
fn test_comiss() {
    let nan: f32 = f32::NAN;

    reset_cpu();
    cpu().xmm.0[0] = q4f(3.0, 0.0, 0.0, 0.0);
    cpu().xmm.0[1] = q4f(3.0, 0.0, 0.0, 0.0);
    let mut ins = xi(OP_COMISS, 2, xreg(0, 4), xreg(1, 4), imm(0));
    run(&ins);
    check!((cpu().rflags & ZF) != 0);
    check!((cpu().rflags & PF) == 0);
    check!((cpu().rflags & CF) == 0);
    check!((cpu().rflags & (OF | SF | AF)) == 0);

    reset_cpu();
    cpu().xmm.0[0] = q4f(1.0, 0.0, 0.0, 0.0);
    cpu().xmm.0[1] = q4f(2.0, 0.0, 0.0, 0.0);
    ins = xi(OP_COMISS, 2, xreg(0, 4), xreg(1, 4), imm(0));
    run(&ins);
    check!((cpu().rflags & CF) != 0);
    check!((cpu().rflags & ZF) == 0);
    check!((cpu().rflags & PF) == 0);

    reset_cpu();
    cpu().xmm.0[0] = q4f(5.0, 0.0, 0.0, 0.0);
    cpu().xmm.0[1] = q4f(2.0, 0.0, 0.0, 0.0);
    ins = xi(OP_COMISS, 2, xreg(0, 4), xreg(1, 4), imm(0));
    run(&ins);
    check!((cpu().rflags & (ZF | PF | CF)) == 0);

    reset_cpu();
    cpu().xmm.0[0] = q4f(nan, 0.0, 0.0, 0.0);
    cpu().xmm.0[1] = q4f(2.0, 0.0, 0.0, 0.0);
    ins = xi(OP_UCOMISS, 2, xreg(0, 4), xreg(1, 4), imm(0));
    run(&ins);
    check!((cpu().rflags & ZF) != 0);
    check!((cpu().rflags & PF) != 0);
    check!((cpu().rflags & CF) != 0);

    reset_cpu();
    cpu().xmm.0[0] = q2d(2.5, 0.0);
    cpu().xmm.0[1] = q2d(2.5, 0.0);
    ins = xi(OP_UCOMISD, 2, xreg(0, 8), xreg(1, 8), imm(0));
    run(&ins);
    check!((cpu().rflags & ZF) != 0);
    check!((cpu().rflags & CF) == 0);
}
fn test_converts() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        cpu().xmm.0[1] = q4f(3.9, 0.0, 0.0, 0.0);
        let mut ins = xi(OP_CVTTSS2SI, 2, greg(RAX, 4), xreg(1, 4), imm(0));
        run(&ins);
        check!(((cpu().gpr[RAX]) as i32) == 3);
        reset_cpu();
        cpu().xmm.0[1] = q4f(-3.9, 0.0, 0.0, 0.0);
        ins = xi(OP_CVTTSS2SI, 2, greg(RAX, 4), xreg(1, 4), imm(0));
        run(&ins);
        check!(((cpu().gpr[RAX]) as i32) == -3);

        reset_cpu();
        cpu().xmm.0[1] = q4f(2.5, 0.0, 0.0, 0.0);
        ins = xi(OP_CVTSS2SI, 2, greg(RAX, 4), xreg(1, 4), imm(0));
        run(&ins);
        check!(((cpu().gpr[RAX]) as i32) == 2);

        reset_cpu();
        cpu().xmm.0[1] = q2d(1e300, 0.0);
        ins = xi(OP_CVTTSD2SI, 2, greg(RAX, 4), xreg(1, 8), imm(0));
        run(&ins);
        check!(((cpu().gpr[RAX]) as u32) == 0x80000000);

        reset_cpu();
        cpu().xmm.0[1] = q2d(f64::NAN, 0.0);
        ins = xi(OP_CVTTSD2SI, 2, greg(RAX, 8), xreg(1, 8), imm(0));
        run(&ins);
        check!(cpu().gpr[RAX] == 0x8000000000000000);

        reset_cpu();
        cpu().gpr[RCX] = (-5i64) as u64;
        ins = xi(OP_CVTSI2SD, 2, xreg(0, 8), greg(RCX, 8), imm(0));
        run(&ins);
        check!(lane_d(cpu().xmm.0[0], 0) == -5.0);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union Lu {
                q: Vec128,
                i: [i32; 4],
            }
            let mut u = Lu {
                q: Vec128 { lo: 0, hi: 0 },
            };

            u.i[0] = 1;
            u.i[1] = -2;
            u.i[2] = 100;
            u.i[3] = -7;
            cpu().xmm.0[1] = u.q;
        }
        ins = xi(OP_CVTDQ2PS, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_f(cpu().xmm.0[0], 1) == -2.0 && lane_f(cpu().xmm.0[0], 2) == 100.0);

        reset_cpu();
        cpu().xmm.0[1] = q4f(1.9, -1.9, 1e30, 0.0);
        ins = xi(OP_CVTTPS2DQ, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(((lane_u32(cpu().xmm.0[0], 0)) as i32) == 1);
        check!(((lane_u32(cpu().xmm.0[0], 1)) as i32) == -1);
        check!(lane_u32(cpu().xmm.0[0], 2) == 0x80000000);
    }
}
fn test_int_arith() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u32; 4],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.u[0] = 0xffffffff;
            a.u[1] = 1;
            a.u[2] = 0;
            a.u[3] = 7;
            b.u[0] = 1;
            b.u[1] = 2;
            b.u[2] = 3;
            b.u[3] = 4;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        let mut ins = xi(OP_PADDD, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u32(cpu().xmm.0[0], 0) == 0);
        check!(lane_u32(cpu().xmm.0[0], 3) == 11);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                i: [i16; 8],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.q = Vec128 { lo: 0, hi: 0 };
            b.q = Vec128 { lo: 0, hi: 0 };
            a.i[0] = 0x7fff;
            b.i[0] = 1;
            a.i[1] = -0x8000;
            b.i[1] = -1;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PADDSW, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(((lane_u16(cpu().xmm.0[0], 0)) as i16) == 0x7fff);
        check!(((lane_u16(cpu().xmm.0[0], 1)) as i16) == -0x8000);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.q = Vec128 { lo: 0, hi: 0 };
            b.q = Vec128 { lo: 0, hi: 0 };
            a.u[0] = 0x10;
            b.u[0] = 0x80;
            a.u[1] = 0xff;
            b.u[1] = 0x01;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PSUBUSB, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u8(cpu().xmm.0[0], 0) == 0);
        check!(lane_u8(cpu().xmm.0[0], 1) == 0xfe);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                i: [i16; 8],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.q = Vec128 { lo: 0, hi: 0 };
            b.q = Vec128 { lo: 0, hi: 0 };
            a.i[0] = 0x4000;
            b.i[0] = 0x4000;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PMULHW, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u16(cpu().xmm.0[0], 0) == 0x1000);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.q = Vec128 { lo: 0, hi: 0 };
            b.q = Vec128 { lo: 0, hi: 0 };
            a.u[0] = 3;
            b.u[0] = 4;
            a.u[1] = 255;
            b.u[1] = 255;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PAVGB, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u8(cpu().xmm.0[0], 0) == 4);
        check!(lane_u8(cpu().xmm.0[0], 1) == 255);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..16 {
                a.u[i] = (i + 10) as u8;
                b.u[i] = (i) as u8;
            }
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PSADBW, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u16(cpu().xmm.0[0], 0) == 80);
        check!(lane_u16(cpu().xmm.0[0], 4) == 80);
        check!(lane_u16(cpu().xmm.0[0], 1) == 0);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union Lb {
                q: Vec128,
                i: [i32; 4],
            }
            let mut b = Lb {
                q: Vec128 { lo: 0, hi: 0 },
            };

            b.i[0] = -5;
            b.i[1] = 6;
            b.i[2] = -2147483647;
            b.i[3] = 0;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PABSD, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u32(cpu().xmm.0[0], 0) == 5);
        check!(lane_u32(cpu().xmm.0[0], 2) == 2147483647);
    }
}
fn test_pack_shuffle() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                i: [i16; 8],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..8 {
                a.i[i] = 0;
                b.i[i] = 0;
            }
            a.i[0] = 200;
            a.i[1] = -200;
            a.i[2] = 50;
            b.i[0] = 1000;
            b.i[1] = -1000;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        let mut ins = xi(OP_PACKSSWB, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(((lane_u8(cpu().xmm.0[0], 0)) as i8) == 127);
        check!(((lane_u8(cpu().xmm.0[0], 1)) as i8) == -128);
        check!(((lane_u8(cpu().xmm.0[0], 2)) as i8) == 50);
        check!(((lane_u8(cpu().xmm.0[0], 8)) as i8) == 127);
        check!(((lane_u8(cpu().xmm.0[0], 9)) as i8) == -128);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..16 {
                a.u[i] = (0x10 + i) as u8;
                b.u[i] = (0xa0 + i) as u8;
            }
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PUNPCKLBW, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u8(cpu().xmm.0[0], 0) == 0x10);
        check!(lane_u8(cpu().xmm.0[0], 1) == 0xa0);
        check!(lane_u8(cpu().xmm.0[0], 2) == 0x11);
        check!(lane_u8(cpu().xmm.0[0], 3) == 0xa1);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union Lb {
                q: Vec128,
                u: [u32; 4],
            }
            let mut b = Lb {
                q: Vec128 { lo: 0, hi: 0 },
            };

            b.u[0] = 0xA;
            b.u[1] = 0xB;
            b.u[2] = 0xC;
            b.u[3] = 0xD;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PSHUFD, 3, xreg(0, 16), xreg(1, 16), imm(0x1B));
        run(&ins);
        check!(lane_u32(cpu().xmm.0[0], 0) == 0xD);
        check!(lane_u32(cpu().xmm.0[0], 1) == 0xC);
        check!(lane_u32(cpu().xmm.0[0], 2) == 0xB);
        check!(lane_u32(cpu().xmm.0[0], 3) == 0xA);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut ctl = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..16 {
                a.u[i] = (0xf0 + i) as u8;
                ctl.u[i] = 0;
            }
            ctl.u[0] = 0x03;
            ctl.u[1] = 0x80;
            ctl.u[2] = 0x1f;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = ctl.q;
        }
        ins = xi(OP_PSHUFB, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u8(cpu().xmm.0[0], 0) == 0xf3);
        check!(lane_u8(cpu().xmm.0[0], 1) == 0x00);
        check!(lane_u8(cpu().xmm.0[0], 2) == 0xff);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..16 {
                a.u[i] = (0x80 + i) as u8;
                b.u[i] = (i) as u8;
            }
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PALIGNR, 3, xreg(0, 16), xreg(1, 16), imm(3));
        run(&ins);

        check!(lane_u8(cpu().xmm.0[0], 0) == 3);

        check!(lane_u8(cpu().xmm.0[0], 13) == 0x80);

        check!(lane_u8(cpu().xmm.0[0], 15) == 0x82);

        reset_cpu();
        cpu().xmm.0[0] = q4f(1.0, 2.0, 3.0, 4.0);
        cpu().xmm.0[1] = q4f(5.0, 6.0, 7.0, 8.0);
        ins = xi(OP_SHUFPS, 3, xreg(0, 16), xreg(1, 16), imm(0x88));
        run(&ins);

        check!(lane_f(cpu().xmm.0[0], 0) == 1.0);
        check!(lane_f(cpu().xmm.0[0], 1) == 3.0);
        check!(lane_f(cpu().xmm.0[0], 2) == 5.0);
        check!(lane_f(cpu().xmm.0[0], 3) == 7.0);
    }
}
fn test_shifts() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u32; 4],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.u[0] = 1;
            a.u[1] = 0x80000000;
            a.u[2] = 0xff;
            a.u[3] = 2;
            cpu().xmm.0[0] = a.q;
        }
        let mut ins = xi(OP_PSLLD, 2, xreg(0, 16), imm(4), imm(0));
        run(&ins);
        check!(lane_u32(cpu().xmm.0[0], 0) == 0x10);
        check!(lane_u32(cpu().xmm.0[0], 1) == 0);

        reset_cpu();
        cpu().xmm.0[0].lo = 0x1111111122222222;
        cpu().xmm.0[0].hi = 0x3333333344444444;
        ins = xi(OP_PSLLD, 2, xreg(0, 16), imm(40), imm(0));
        run(&ins);
        check!(cpu().xmm.0[0].lo == 0 && cpu().xmm.0[0].hi == 0);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                i: [i32; 4],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.i[0] = -16;
            a.i[1] = 16;
            a.i[2] = -1;
            a.i[3] = 0;
            cpu().xmm.0[0] = a.q;
        }
        ins = xi(OP_PSRAD, 2, xreg(0, 16), imm(2), imm(0));
        run(&ins);
        check!(((lane_u32(cpu().xmm.0[0], 0)) as i32) == -4);
        check!(((lane_u32(cpu().xmm.0[0], 1)) as i32) == 4);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                i: [i32; 4],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.i[0] = -1;
            a.i[1] = 5;
            a.i[2] = 0;
            a.i[3] = 0;
            cpu().xmm.0[0] = a.q;
        }
        ins = xi(OP_PSRAD, 2, xreg(0, 16), imm(50), imm(0));
        run(&ins);
        check!(lane_u32(cpu().xmm.0[0], 0) == 0xffffffff);
        check!(lane_u32(cpu().xmm.0[0], 1) == 0);

        reset_cpu();
        {
            let mut bb = [0_u8; 16];
            for i in 0..16 {
                bb[i] = (i + 1) as u8;
            }
            cpu().xmm.0[0] = q16b(&bb);
        }
        ins = xi(OP_PSLLDQ, 2, xreg(0, 16), imm(3), imm(0));
        run(&ins);
        check!(lane_u8(cpu().xmm.0[0], 0) == 0);
        check!(lane_u8(cpu().xmm.0[0], 2) == 0);
        check!(lane_u8(cpu().xmm.0[0], 3) == 1);
        check!(lane_u8(cpu().xmm.0[0], 15) == 13);

        reset_cpu();
        {
            let mut bb = [0_u8; 16];
            for i in 0..16 {
                bb[i] = (i + 1) as u8;
            }
            cpu().xmm.0[0] = q16b(&bb);
        }
        ins = xi(OP_PSRLDQ, 2, xreg(0, 16), imm(5), imm(0));
        run(&ins);
        check!(lane_u8(cpu().xmm.0[0], 0) == 6);
        check!(lane_u8(cpu().xmm.0[0], 10) == 16);
        check!(lane_u8(cpu().xmm.0[0], 11) == 0);
        check!(lane_u8(cpu().xmm.0[0], 15) == 0);

        reset_cpu();
        cpu().xmm.0[0].lo = !0;
        cpu().xmm.0[0].hi = !0;
        ins = xi(OP_PSLLDQ, 2, xreg(0, 16), imm(20), imm(0));
        run(&ins);
        check!(cpu().xmm.0[0].lo == 0 && cpu().xmm.0[0].hi == 0);
    }
}
fn test_logic_pcmp() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        cpu().xmm.0[0].lo = 0xff00ff00ff00ff00;
        cpu().xmm.0[0].hi = 0;
        cpu().xmm.0[1].lo = 0x0f0f0f0f0f0f0f0f;
        cpu().xmm.0[1].hi = !0;
        let mut ins = xi(OP_ANDNPS, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(cpu().xmm.0[0].lo == (!0xff00ff00ff00ff00 & 0x0f0f0f0f0f0f0f0f));
        check!(cpu().xmm.0[0].hi == !0);

        reset_cpu();
        cpu().xmm.0[3].lo = 0x123;
        cpu().xmm.0[3].hi = 0x456;
        ins = xi(OP_PXOR, 2, xreg(3, 16), xreg(3, 16), imm(0));
        run(&ins);
        check!(cpu().xmm.0[3].lo == 0 && cpu().xmm.0[3].hi == 0);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                i: [i8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.q = Vec128 { lo: 0, hi: 0 };
            b.q = Vec128 { lo: 0, hi: 0 };
            a.i[0] = -1;
            b.i[0] = 0;
            a.i[1] = 5;
            b.i[1] = -3;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PCMPGTB, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u8(cpu().xmm.0[0], 0) == 0);
        check!(lane_u8(cpu().xmm.0[0], 1) == 0xff);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u32; 4],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.u[0] = 5;
            a.u[1] = 6;
            a.u[2] = 7;
            a.u[3] = 8;
            b.u[0] = 5;
            b.u[1] = 0;
            b.u[2] = 7;
            b.u[3] = 0;
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PCMPEQD, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u32(cpu().xmm.0[0], 0) == 0xffffffff);
        check!(lane_u32(cpu().xmm.0[0], 1) == 0);
        check!(lane_u32(cpu().xmm.0[0], 2) == 0xffffffff);
    }
}
fn test_pmovmskb() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..16 {
                a.u[i] = match (i % 2) != 0 {
                    true => 0x80,
                    false => 0x00,
                };
            }
            cpu().xmm.0[2] = a.q;
        }
        cpu().gpr[RDX] = !0;
        let ins = xi(OP_PMOVMSKB, 2, greg(RDX, 4), xreg(2, 16), imm(0));
        run(&ins);
        check!(cpu().gpr[RDX] == 0xAAAA);
    }
}
fn test_insert_extract() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..16 {
                a.u[i] = (0x10 + i) as u8;
            }
            cpu().xmm.0[1] = a.q;
        }
        cpu().gpr[RAX] = !0;
        let mut ins = xi(OP_PEXTRB, 3, greg(RAX, 4), xreg(1, 16), imm(5));
        run(&ins);
        check!(cpu().gpr[RAX] == 0x15);

        reset_cpu();
        cpu().gpr[RCX] = 0xdeadbeef;
        cpu().xmm.0[0].lo = 0;
        cpu().xmm.0[0].hi = 0;
        ins = xi(OP_PINSRW, 3, xreg(0, 16), greg(RCX, 4), imm(2));
        run(&ins);
        check!(lane_u16(cpu().xmm.0[0], 2) == 0xbeef);
        check!(lane_u16(cpu().xmm.0[0], 0) == 0);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u32; 4],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.u[0] = 1;
            a.u[1] = 2;
            a.u[2] = 0xcafef00d;
            a.u[3] = 4;
            cpu().xmm.0[1] = a.q;
        }
        ins = xi(OP_PEXTRD, 3, mem(scratch(), 4), xreg(1, 16), imm(2));
        run(&ins);
        check!(((ld(scratch(), 4)) as u32) == 0xcafef00d);

        reset_cpu();
        cpu().xmm.0[0] = q4f(1.0, 2.0, 3.0, 4.0);
        cpu().xmm.0[1] = q4f(10.0, 20.0, 30.0, 40.0);

        ins = xi(OP_INSERTPS, 3, xreg(0, 16), xreg(1, 16), imm((2 << 6) | (1 << 4) | 0x1));
        run(&ins);
        check!(lane_u32(cpu().xmm.0[0], 0) == 0);
        check!(lane_f(cpu().xmm.0[0], 1) == 30.0);
        check!(lane_f(cpu().xmm.0[0], 2) == 3.0);
        check!(lane_f(cpu().xmm.0[0], 3) == 4.0);

        reset_cpu();
        cpu().xmm.0[1] = q4f(1.0, 2.0, 3.0, 4.0);
        cpu().gpr[RAX] = !0;
        ins = xi(OP_EXTRACTPS, 3, greg(RAX, 4), xreg(1, 16), imm(3));
        run(&ins);
        check!(((cpu().gpr[RAX]) as u32) == 0x40800000);
        check!(cpu().gpr[RAX] == 0x40800000);
    }
}
fn test_ptest_blend() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        cpu().xmm.0[0].lo = 0x0f;
        cpu().xmm.0[0].hi = 0;
        cpu().xmm.0[1].lo = 0xf0;
        cpu().xmm.0[1].hi = 0;
        let mut ins = xi(OP_PTEST, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!((cpu().rflags & ZF) != 0);
        check!((cpu().rflags & CF) == 0);

        reset_cpu();
        cpu().xmm.0[0].lo = !0;
        cpu().xmm.0[0].hi = !0;
        cpu().xmm.0[1].lo = 0x55;
        cpu().xmm.0[1].hi = 0;
        ins = xi(OP_PTEST, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!((cpu().rflags & ZF) == 0);
        check!((cpu().rflags & CF) != 0);

        reset_cpu();
        cpu().xmm.0[0] = q4f(1.0, 2.0, 3.0, 4.0);
        cpu().xmm.0[1] = q4f(5.0, 6.0, 7.0, 8.0);
        ins = xi(OP_BLENDPS, 3, xreg(0, 16), xreg(1, 16), imm(0x5));
        run(&ins);
        check!(lane_f(cpu().xmm.0[0], 0) == 5.0);
        check!(lane_f(cpu().xmm.0[0], 1) == 2.0);
        check!(lane_f(cpu().xmm.0[0], 2) == 7.0);
        check!(lane_f(cpu().xmm.0[0], 3) == 4.0);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u16; 8],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };
            let mut b = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..8 {
                a.u[i] = (0x100 + i) as u16;
                b.u[i] = (0x200 + i) as u16;
            }
            cpu().xmm.0[0] = a.q;
            cpu().xmm.0[1] = b.q;
        }
        ins = xi(OP_PBLENDW, 3, xreg(0, 16), xreg(1, 16), imm(0x81));
        run(&ins);
        check!(lane_u16(cpu().xmm.0[0], 0) == 0x200);
        check!(lane_u16(cpu().xmm.0[0], 1) == 0x101);
        check!(lane_u16(cpu().xmm.0[0], 7) == 0x207);
    }
}
fn test_pmovzx_round() {
    // SAFETY: the harness's one cpu and its scratch memory, on this thread alone.
    unsafe {
        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                u: [u8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            for i in 0..16 {
                a.u[i] = (0x80 + i) as u8;
            }
            cpu().xmm.0[1] = a.q;
        }
        let mut ins = xi(OP_PMOVZXBW, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(lane_u16(cpu().xmm.0[0], 0) == 0x80);
        check!(lane_u16(cpu().xmm.0[0], 7) == 0x87);

        reset_cpu();
        {
            #[repr(C)]
            #[derive(Clone, Copy)]
            union La {
                q: Vec128,
                i: [i8; 16],
            }
            let mut a = La {
                q: Vec128 { lo: 0, hi: 0 },
            };

            a.q = Vec128 { lo: 0, hi: 0 };
            a.i[0] = -1;
            a.i[1] = 127;
            a.i[2] = -128;
            cpu().xmm.0[1] = a.q;
        }
        ins = xi(OP_PMOVSXBW, 2, xreg(0, 16), xreg(1, 16), imm(0));
        run(&ins);
        check!(((lane_u16(cpu().xmm.0[0], 0)) as i16) == -1);
        check!(((lane_u16(cpu().xmm.0[0], 1)) as i16) == 127);
        check!(((lane_u16(cpu().xmm.0[0], 2)) as i16) == -128);

        reset_cpu();
        cpu().xmm.0[0] = q2d(7.0, 8.0);
        cpu().xmm.0[1] = q2d(-2.5, 99.0);
        ins = xi(OP_ROUNDSD, 3, xreg(0, 16), xreg(1, 16), imm(1));
        run(&ins);
        check!(lane_d(cpu().xmm.0[0], 0) == -3.0);
        check!(lane_d(cpu().xmm.0[0], 1) == 8.0);

        reset_cpu();
        cpu().xmm.0[0] = q2d(0.0, 0.0);
        cpu().xmm.0[1] = q2d(-2.9, 0.0);
        ins = xi(OP_ROUNDSD, 3, xreg(0, 16), xreg(1, 16), imm(3));
        run(&ins);
        check!(lane_d(cpu().xmm.0[0], 0) == -2.0);

        reset_cpu();
        cpu().xmm.0[1] = q4f(1.1, -1.1, 2.5, -2.5);
        ins = xi(OP_ROUNDPS, 3, xreg(0, 16), xreg(1, 16), imm(2));
        run(&ins);
        check!(lane_f(cpu().xmm.0[0], 0) == 2.0);
        check!(lane_f(cpu().xmm.0[0], 1) == -1.0);
        check!(lane_f(cpu().xmm.0[0], 3) == -2.0);
    }
}

#[test]
fn instructions() {
    let _serial = common::serial();
    assert_eq!(ocerz::mem::mem_init(0x1_0000_0000, 0x9_0000_0000), ocerz::types::OK);
    let at = ocerz::mem::ocerz_map_anywhere(0x4000, libc::PROT_READ | libc::PROT_WRITE);
    assert_ne!(at, 0);
    SCRATCH.store(at, Relaxed);
    VM.store(Box::into_raw(common::new_vm()), Relaxed);
    test_below_sse_first();
    test_moves();
    test_fp_arith();
    test_minmax_nan();
    test_cmpps();
    test_comiss();
    test_converts();
    test_int_arith();
    test_pack_shuffle();
    test_shifts();
    test_logic_pcmp();
    test_pmovmskb();
    test_insert_extract();
    test_ptest_blend();
    test_pmovzx_round();
    report();
}
