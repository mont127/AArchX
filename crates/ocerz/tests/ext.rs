//! String, bit, scan, cpuid, x87 and fxsave instructions, through `interp_ext`.

mod common;

use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering::Relaxed};
use ocerz::cpu::Cpu;
use ocerz::decode::{X86Insn, X86Operand};
use ocerz::interp_ext::interp_ext;
use ocerz::mem::{ld, ocerz_st as st};
use ocerz::types::Vec128;
use ocerz::vm::Vm;
use std::sync::Mutex;
const RAX: usize = ocerz::cpu::RAX as usize;
const RBX: usize = ocerz::cpu::RBX as usize;
const RCX: usize = ocerz::cpu::RCX as usize;
const RDX: usize = ocerz::cpu::RDX as usize;
const RSI: usize = ocerz::cpu::RSI as usize;
const RDI: usize = ocerz::cpu::RDI as usize;
use ocerz::cpu::{CF, DF, OF, PF, SF, ZF};
use ocerz::decode::{
    OP_BSF, OP_BSR, OP_BT, OP_BTC, OP_BTR, OP_BTS, OP_CMPS, OP_CPUID, OP_FADDP, OP_FCOMI, OP_FILD, OP_FISTP, OP_FLD,
    OP_FLD1, OP_FLDPI, OP_FNINIT, OP_FNSTSW, OP_FSQRT, OP_FSTP, OP_FXRSTOR, OP_FXSAVE, OP_LODS, OP_LZCNT, OP_MOVS,
    OP_POPCNT, OP_RDTSC, OP_RDTSCP, OP_SCAS, OP_STOS, OP_TZCNT, OP_XGETBV, OPK_IMM, OPK_MEM, OPK_REG, OPK_ST, REP_REP,
    REP_REPNE,
};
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

/// A zeroed VM and reset CPU, as the C harness's `setup`.
fn setup() {
    // SAFETY: the harness VM, zeroed and reset.
    unsafe {
        core::ptr::write_bytes(vm(), 0, 1);
        cpu().vm = vm().cast();
        ocerz::cpu::cpu_reset(cpu());
    }
}

fn reg_op(reg: usize, size: i32) -> X86Operand {
    none(operand(OPK_REG, reg, size))
}

fn imm_op(v: u64, size: i32) -> X86Operand {
    let mut o = none(operand(OPK_IMM, 0, size));
    o.imm = v;
    o
}

fn mem_abs(gaddr: u64, size: i32) -> X86Operand {
    let mut o = none(operand(OPK_MEM, 0, size));
    o.disp = gaddr as i64;
    o
}

fn st_op(i: usize) -> X86Operand {
    none(operand(OPK_ST, i, 0))
}

fn mk(op: u32, opsize: i32) -> X86Insn {
    let mut i = insn();
    i.op = op as u16;
    i.opsize = opsize as u8;
    i.addrsize = 8;
    i
}

fn ext(i: &X86Insn) -> i32 {
    // SAFETY: the harness VM and CPU and a built instruction.
    unsafe { interp_ext(vm(), cpu(), i) }
}

fn x87_push_helper(v: f64) {
    let c = cpu();
    c.ftop = c.ftop.wrapping_sub(1) & 7;
    c.fpr[usize::from(c.ftop)] = v;
    c.ftw = 0xff;
}

fn test_strings() {
    let mut src: u64 = scratch();
    let mut dst: u64 = scratch() + 0x100;

    for i in (0..8) {
        st(src + i, 1, ((0x10 + i) as u64));
    }

    setup();
    cpu().rflags &= !DF;
    cpu().gpr[RSI] = src;
    cpu().gpr[RDI] = dst;
    cpu().gpr[RCX] = 8;
    let mut movs = mk(OP_MOVS, 1);
    movs.rep = REP_REP as u8;
    check!(ext(&movs) == STEP_OK);
    check!(cpu().gpr[RCX] == 0);
    check!(cpu().gpr[RSI] == src + 8);
    check!(cpu().gpr[RDI] == dst + 8);
    let mut ok: i32 = 1;
    for i in (0..8) {
        if ld(dst + i, 1) != ((0x10 + i) as u64) {
            ok = 0;
        }
    }
    check!(ok != 0);

    setup();
    cpu().rflags |= DF;
    cpu().gpr[RSI] = src + 7;
    cpu().gpr[RDI] = dst + 0x80 + 7;
    cpu().gpr[RCX] = 8;
    movs = mk(OP_MOVS, 1);
    movs.rep = REP_REP as u8;
    check!(ext(&movs) == STEP_OK);
    check!(cpu().gpr[RSI] == src - 1);
    check!(cpu().gpr[RDI] == dst + 0x80 - 1);
    ok = 1;
    for i in (0..8) {
        if ld(dst + 0x80 + i, 1) != ((0x10 + i) as u64) {
            ok = 0;
        }
    }
    check!(ok != 0);

    setup();
    cpu().rflags &= !DF;
    cpu().gpr[RDI] = dst + 0x200;
    cpu().gpr[RAX] = 0xdeadbeefcafef00d;
    cpu().gpr[RCX] = 4;
    let mut stos = mk(OP_STOS, 8);
    stos.rep = REP_REP as u8;
    check!(ext(&stos) == STEP_OK);
    check!(cpu().gpr[RCX] == 0);
    check!(cpu().gpr[RDI] == dst + 0x200 + 32);
    check!(ld(dst + 0x200, 8) == 0xdeadbeefcafef00d);
    check!(ld(dst + 0x200 + 24, 8) == 0xdeadbeefcafef00d);

    for i in (0..8) {
        st(src + 0x40 + i, 1, ((if i == 5 { 0x99 } else { 0x11 }) as u64));
    }
    setup();
    cpu().rflags &= !DF;
    cpu().gpr[RDI] = src + 0x40;
    cpu().gpr[RAX] = 0x99;
    cpu().gpr[RCX] = 8;
    let mut scas = mk(OP_SCAS, 1);
    scas.rep = REP_REPNE as u8;
    check!(ext(&scas) == STEP_OK);
    check!((cpu().rflags & ZF) != 0);
    check!(cpu().gpr[RCX] == 2);
    check!(cpu().gpr[RDI] == src + 0x40 + 6);

    for i in (0..8) {
        st(src + 0x60 + i, 1, 0x22);
    }
    setup();
    cpu().rflags &= !DF;
    cpu().gpr[RDI] = src + 0x60;
    cpu().gpr[RAX] = 0x77;
    cpu().gpr[RCX] = 8;
    scas = mk(OP_SCAS, 1);
    scas.rep = REP_REPNE as u8;
    check!(ext(&scas) == STEP_OK);
    check!((cpu().rflags & ZF) == 0);
    check!(cpu().gpr[RCX] == 0);

    st(src + 0x80, 1, 0x41);
    st(dst + 0x80 + 0x300, 1, 0x42);
    setup();
    cpu().rflags &= !DF;
    cpu().gpr[RSI] = src + 0x80;
    cpu().gpr[RDI] = dst + 0x80 + 0x300;
    let mut cmps = mk(OP_CMPS, 1);
    check!(ext(&cmps) == STEP_OK);
    check!((cpu().rflags & CF) != 0);
    check!((cpu().rflags & ZF) == 0);
    check!(cpu().gpr[RSI] == src + 0x81);

    st(src + 0x90, 1, 0x55);
    st(dst + 0x90 + 0x300, 1, 0x55);
    setup();
    cpu().rflags &= !DF;
    cpu().gpr[RSI] = src + 0x90;
    cpu().gpr[RDI] = dst + 0x90 + 0x300;
    cmps = mk(OP_CMPS, 1);
    check!(ext(&cmps) == STEP_OK);
    check!((cpu().rflags & ZF) != 0);
    check!((cpu().rflags & CF) == 0);

    setup();
    cpu().rflags &= !DF;
    cpu().gpr[RSI] = src;
    cpu().gpr[RAX] = 0;
    let mut lods = mk(OP_LODS, 1);
    check!(ext(&lods) == STEP_OK);
    check!((cpu().gpr[RAX] & 0xff) == 0x10);
    check!(cpu().gpr[RSI] == src + 1);
}
fn test_bits() {
    setup();
    cpu().gpr[RAX] = ((1) as u64) << 40;
    let mut bt = mk(OP_BT, 8);
    bt.nops = 2;
    bt.ops[0] = reg_op(RAX, 8);
    bt.ops[1] = imm_op(40, 1);
    check!(ext(&bt) == STEP_OK);
    check!((cpu().rflags & CF) != 0);

    setup();
    cpu().gpr[RAX] = ((1) as u64) << 40;
    bt = mk(OP_BT, 8);
    bt.nops = 2;
    bt.ops[0] = reg_op(RAX, 8);
    bt.ops[1] = imm_op(41, 1);
    check!(ext(&bt) == STEP_OK);
    check!((cpu().rflags & CF) == 0);

    setup();
    cpu().gpr[RAX] = 0;
    let mut bts = mk(OP_BTS, 8);
    bts.nops = 2;
    bts.ops[0] = reg_op(RAX, 8);
    bts.ops[1] = imm_op(70, 1);
    check!(ext(&bts) == STEP_OK);
    check!((cpu().rflags & CF) == 0);
    check!(cpu().gpr[RAX] == (((1) as u64) << (70 & 63)));

    setup();
    cpu().gpr[RBX] = 0xff;
    let mut btr = mk(OP_BTR, 4);
    btr.nops = 2;
    btr.ops[0] = reg_op(RBX, 4);
    btr.ops[1] = imm_op(3, 1);
    check!(ext(&btr) == STEP_OK);
    check!((cpu().rflags & CF) != 0);
    check!(cpu().gpr[RBX] == 0xf7);

    let mut base: u64 = scratch() + 0x400;
    for i in (0..64) {
        st(base + i, 1, 0);
    }
    st(base + 16, 1, ((1 << 3) as u64));

    setup();
    cpu().gpr[RDX] = 16 * 8 + 3;
    let mut btm = mk(OP_BT, 4);
    btm.nops = 2;
    btm.ops[0] = mem_abs(base, 4);
    btm.ops[1] = reg_op(RDX, 4);
    check!(ext(&btm) == STEP_OK);
    check!((cpu().rflags & CF) != 0);

    st(base + 40, 1, 0);
    setup();
    cpu().gpr[RDX] = 40 * 8 + 5;
    let mut btsm = mk(OP_BTS, 4);
    btsm.nops = 2;
    btsm.ops[0] = mem_abs(base, 4);
    btsm.ops[1] = reg_op(RDX, 4);
    check!(ext(&btsm) == STEP_OK);
    check!((cpu().rflags & CF) == 0);
    check!(ld(base + 40, 1) == ((1 << 5) as u64));

    st(base - 8, 1, ((1 << 2) as u64));
    setup();
    cpu().gpr[RDX] = (((-8 * 8 + 2) as i64) as u64);
    let mut btneg = mk(OP_BT, 4);
    btneg.nops = 2;
    btneg.ops[0] = mem_abs(base, 4);
    btneg.ops[1] = reg_op(RDX, 8);
    check!(ext(&btneg) == STEP_OK);
    check!((cpu().rflags & CF) != 0);

    st(base + 48, 4, 0x50000000);
    setup();
    let mut btgi = mk(OP_BT, 4);
    btgi.nops = 2;
    btgi.ops[0] = mem_abs(base + 48, 4);
    btgi.ops[1] = imm_op(0x1c, 1);
    check!(ext(&btgi) == STEP_OK);
    check!((cpu().rflags & CF) != 0);

    setup();
    btgi.ops[1] = imm_op(0x18, 1);
    check!(ext(&btgi) == STEP_OK);
    check!((cpu().rflags & CF) == 0);

    setup();
    let mut btri = mk(OP_BTR, 4);
    btri.nops = 2;
    btri.ops[0] = mem_abs(base + 48, 4);
    btri.ops[1] = imm_op(0x1e, 1);
    check!(ext(&btri) == STEP_OK);
    check!((cpu().rflags & CF) != 0);
    check!(ld(base + 48, 4) == 0x10000000);

    setup();
    cpu().gpr[RAX] = 0x100;
    let mut btc = mk(OP_BTC, 8);
    btc.nops = 2;
    btc.ops[0] = reg_op(RAX, 8);
    btc.ops[1] = imm_op(8, 1);
    check!(ext(&btc) == STEP_OK);
    check!((cpu().rflags & CF) != 0);
    check!(cpu().gpr[RAX] == 0);
}
fn test_scans() {
    setup();
    cpu().gpr[RAX] = 0x1234;
    cpu().gpr[RBX] = 0xabc0;
    let mut bsf = mk(OP_BSF, 8);
    bsf.nops = 2;
    bsf.ops[0] = reg_op(RAX, 8);
    bsf.ops[1] = reg_op(RBX, 8);
    check!(ext(&bsf) == STEP_OK);
    check!((cpu().rflags & ZF) == 0);
    check!(cpu().gpr[RAX] == 6);

    setup();
    cpu().gpr[RAX] = 0x9999;
    cpu().gpr[RBX] = 0;
    bsf = mk(OP_BSF, 8);
    bsf.nops = 2;
    bsf.ops[0] = reg_op(RAX, 8);
    bsf.ops[1] = reg_op(RBX, 8);
    check!(ext(&bsf) == STEP_OK);
    check!((cpu().rflags & ZF) != 0);
    check!(cpu().gpr[RAX] == 0x9999);

    setup();
    cpu().gpr[RAX] = 0x5555;
    cpu().gpr[RBX] = 0x8000;
    let mut bsr = mk(OP_BSR, 8);
    bsr.nops = 2;
    bsr.ops[0] = reg_op(RAX, 8);
    bsr.ops[1] = reg_op(RBX, 8);
    check!(ext(&bsr) == STEP_OK);
    check!((cpu().rflags & ZF) == 0);
    check!(cpu().gpr[RAX] == 15);

    setup();
    cpu().gpr[RAX] = 0x7777;
    cpu().gpr[RBX] = 0;
    bsr = mk(OP_BSR, 8);
    bsr.nops = 2;
    bsr.ops[0] = reg_op(RAX, 8);
    bsr.ops[1] = reg_op(RBX, 8);
    check!(ext(&bsr) == STEP_OK);
    check!((cpu().rflags & ZF) != 0);
    check!(cpu().gpr[RAX] == 0x7777);

    setup();
    cpu().rflags |= CF | OF | SF;
    cpu().gpr[RBX] = 0xf0f0;
    let mut pc = mk(OP_POPCNT, 8);
    pc.nops = 2;
    pc.ops[0] = reg_op(RAX, 8);
    pc.ops[1] = reg_op(RBX, 8);
    check!(ext(&pc) == STEP_OK);
    check!(cpu().gpr[RAX] == 8);
    check!((cpu().rflags & CF) == 0);
    check!((cpu().rflags & OF) == 0);
    check!((cpu().rflags & SF) == 0);
    check!((cpu().rflags & ZF) == 0);

    setup();
    cpu().gpr[RBX] = 0;
    pc = mk(OP_POPCNT, 8);
    pc.nops = 2;
    pc.ops[0] = reg_op(RAX, 8);
    pc.ops[1] = reg_op(RBX, 8);
    check!(ext(&pc) == STEP_OK);
    check!(cpu().gpr[RAX] == 0);
    check!((cpu().rflags & ZF) != 0);

    setup();
    cpu().gpr[RBX] = 0x80;
    let mut tz = mk(OP_TZCNT, 4);
    tz.nops = 2;
    tz.ops[0] = reg_op(RAX, 4);
    tz.ops[1] = reg_op(RBX, 4);
    check!(ext(&tz) == STEP_OK);
    check!(cpu().gpr[RAX] == 7);
    check!((cpu().rflags & CF) == 0);

    setup();
    cpu().gpr[RBX] = 0;
    tz = mk(OP_TZCNT, 4);
    tz.nops = 2;
    tz.ops[0] = reg_op(RAX, 4);
    tz.ops[1] = reg_op(RBX, 4);
    check!(ext(&tz) == STEP_OK);
    check!(cpu().gpr[RAX] == 32);
    check!((cpu().rflags & CF) != 0);
    check!((cpu().rflags & ZF) == 0);

    setup();
    cpu().gpr[RBX] = 1;
    let mut lz = mk(OP_LZCNT, 4);
    lz.nops = 2;
    lz.ops[0] = reg_op(RAX, 4);
    lz.ops[1] = reg_op(RBX, 4);
    check!(ext(&lz) == STEP_OK);
    check!(cpu().gpr[RAX] == 31);
    check!((cpu().rflags & CF) == 0);

    setup();
    cpu().gpr[RBX] = 0;
    lz = mk(OP_LZCNT, 4);
    lz.nops = 2;
    lz.ops[0] = reg_op(RAX, 4);
    lz.ops[1] = reg_op(RBX, 4);
    check!(ext(&lz) == STEP_OK);
    check!(cpu().gpr[RAX] == 32);
    check!((cpu().rflags & CF) != 0);
}
fn test_cpuid_rdtsc() {
    setup();
    cpu().gpr[RAX] = 0;
    let mut cid = mk(OP_CPUID, 4);
    check!(ext(&cid) == STEP_OK);
    check!(((cpu().gpr[RAX]) as u32) == 0xd);
    check!(((cpu().gpr[RBX]) as u32) == 0x756e6547);
    check!(((cpu().gpr[RDX]) as u32) == 0x49656e69);
    check!(((cpu().gpr[RCX]) as u32) == 0x6c65746e);

    setup();
    cpu().gpr[RAX] = 1;
    cid = mk(OP_CPUID, 4);
    check!(ext(&cid) == STEP_OK);
    check!(((cpu().gpr[RAX]) as u32) == 0x000306a9);
    check!(((cpu().gpr[RCX]) as u32) == 0x00982201);
    check!(((cpu().gpr[RDX]) as u32) == 0x078bfbff);

    let mut brand = [0 as u8; 49];
    brand.fill(0);
    for leaf in (0x80000002..=0x80000004) {
        setup();
        cpu().gpr[RAX] = leaf;
        cid = mk(OP_CPUID, 4);
        check!(ext(&cid) == STEP_OK);
        let idx = (leaf - 0x80000002) as u32;
        let mut w0: u32 = ((cpu().gpr[RAX]) as u32);
        let mut w1: u32 = ((cpu().gpr[RBX]) as u32);
        let mut w2: u32 = ((cpu().gpr[RCX]) as u32);
        let mut w3: u32 = ((cpu().gpr[RDX]) as u32);
        brand[(idx * 16 + 0) as usize..][..4].copy_from_slice(&w0.to_le_bytes());
        brand[(idx * 16 + 4) as usize..][..4].copy_from_slice(&w1.to_le_bytes());
        brand[(idx * 16 + 8) as usize..][..4].copy_from_slice(&w2.to_le_bytes());
        brand[(idx * 16 + 12) as usize..][..4].copy_from_slice(&w3.to_le_bytes());
    }
    check!(brand.starts_with(b"Ocerz x86_64 Emulated CPU\0"));

    setup();
    cpu().gpr[RAX] = 0x80000000;
    cid = mk(OP_CPUID, 4);
    check!(ext(&cid) == STEP_OK);
    check!(((cpu().gpr[RAX]) as u32) == 0x80000004);

    setup();
    cpu().gpr[RAX] = 0x80000001;
    cid = mk(OP_CPUID, 4);
    check!(ext(&cid) == STEP_OK);
    check!(((cpu().gpr[RCX]) as u32) == 0x00000001);
    check!(((cpu().gpr[RDX]) as u32) == 0x28100800);

    setup();
    cpu().gpr[RAX] = 2;
    cid = mk(OP_CPUID, 4);
    check!(ext(&cid) == STEP_OK);
    check!(cpu().gpr[RAX] == 0 && cpu().gpr[RBX] == 0 && cpu().gpr[RCX] == 0 && cpu().gpr[RDX] == 0);

    setup();
    let mut ts = mk(OP_RDTSC, 8);
    check!(ext(&ts) == STEP_OK);
    let mut t1: u64 = ((((cpu().gpr[RDX]) as u32) as u64) << 32) | u64::from((cpu().gpr[RAX]) as u32);
    check!((cpu().gpr[RDX] >> 32) == 0);
    check!((cpu().gpr[RAX] >> 32) == 0);
    let mut tsp = mk(OP_RDTSCP, 8);
    check!(ext(&tsp) == STEP_OK);
    let mut t2: u64 = ((((cpu().gpr[RDX]) as u32) as u64) << 32) | u64::from((cpu().gpr[RAX]) as u32);
    check!(t2 >= t1);
    check!(cpu().gpr[RCX] == 0);

    setup();
    cpu().gpr[RCX] = 0;
    let mut xg = mk(OP_XGETBV, 4);
    check!(ext(&xg) == STEP_OK);
    check!(cpu().gpr[RAX] == 7);
    check!(cpu().gpr[RDX] == 0);

    setup();
    cpu().gpr[RAX] = 0xd;
    cpu().gpr[RCX] = 0;
    cid = mk(OP_CPUID, 4);
    check!(ext(&cid) == STEP_OK);
    check!(cpu().gpr[RAX] == 7 && cpu().gpr[RBX] == 0x340 && cpu().gpr[RCX] == 0x340);

    setup();
    cpu().gpr[RAX] = 0xd;
    cpu().gpr[RCX] = 2;
    cid = mk(OP_CPUID, 4);
    check!(ext(&cid) == STEP_OK);
    check!(cpu().gpr[RAX] == 0x100 && cpu().gpr[RBX] == 0x240);
}
fn test_fxsave_xmm() {
    let mut m: u64 = scratch() + 0x1000;

    setup();
    for i in (0..16) {
        cpu().xmm.0[i].lo = 0x1111111100000000 + ((i) as u64);
        cpu().xmm.0[i].hi = 0x2222222200000000 + ((i) as u64);
    }
    cpu().mxcsr = 0x1f80;
    for off in (0..512).step_by(8) {
        st(m + off, 8, 0xAAAAAAAAAAAAAAAA);
    }

    let mut fxs = mk(OP_FXSAVE, 8);
    fxs.nops = 1;
    fxs.ops[0] = mem_abs(m, 8);
    check!(ext(&fxs) == STEP_OK);
    for i in (0..16) {
        check!(ld(m + 160 + ((i) as u64) * 16 + 0, 8) == cpu().xmm.0[i].lo);
        check!(ld(m + 160 + ((i) as u64) * 16 + 8, 8) == cpu().xmm.0[i].hi);
    }
    check!(ld(m + 24, 4) == 0x1f80);
    check!(ld(m + 28, 4) == 0x0000ffff);

    for i in (0..16) {
        cpu().xmm.0[i].lo = 0;
        cpu().xmm.0[i].hi = 0;
    }
    let mut fxr = mk(OP_FXRSTOR, 8);
    fxr.nops = 1;
    fxr.ops[0] = mem_abs(m, 8);
    check!(ext(&fxr) == STEP_OK);
    for i in (0..16) {
        check!(cpu().xmm.0[i].lo == 0x1111111100000000 + ((i) as u64));
        check!(cpu().xmm.0[i].hi == 0x2222222200000000 + ((i) as u64));
    }
}
fn test_x87() {
    let mut m: u64 = scratch() + 0x800;

    setup();
    let mut fld1 = mk(OP_FLD1, 8);
    check!(ext(&fld1) == STEP_OK);
    check!(cpu().fpr[usize::from(cpu().ftop)] == 1.0);

    let mut fldpi = mk(OP_FLDPI, 8);
    check!(ext(&fldpi) == STEP_OK);
    check!((cpu().fpr[usize::from(cpu().ftop)] - core::f64::consts::PI).abs() < 1e-12);

    let mut faddp = mk(OP_FADDP, 8);
    faddp.nops = 0;
    check!(ext(&faddp) == STEP_OK);
    check!((cpu().fpr[usize::from(cpu().ftop)] - (1.0 + core::f64::consts::PI)).abs() < 1e-12);

    let mut fstp = mk(OP_FSTP, 8);
    fstp.nops = 1;
    fstp.ops[0] = mem_abs(m, 8);
    check!(ext(&fstp) == STEP_OK);
    let mut back: f64;
    let mut bits: u64 = ld(m, 8);
    back = f64::from_bits(bits);
    check!((back - (1.0 + core::f64::consts::PI)).abs() < 1e-12);

    setup();
    st(m, 4, 0x42280000);
    let mut fldm = mk(OP_FLD, 4);
    fldm.nops = 1;
    fldm.ops[0] = mem_abs(m, 4);
    check!(ext(&fldm) == STEP_OK);
    check!(cpu().fpr[usize::from(cpu().ftop)] == 42.0);

    setup();
    st(m, 8, (((-1234i64) as i64) as u64));
    let mut fild = mk(OP_FILD, 8);
    fild.nops = 1;
    fild.ops[0] = mem_abs(m, 8);
    check!(ext(&fild) == STEP_OK);
    check!(cpu().fpr[usize::from(cpu().ftop)] == -1234.0);

    setup();
    cpu().fcw = (((cpu().fcw & !0x0c00) | 0x0c00) as u16);
    x87_push_helper(2.7);
    let mut fistp = mk(OP_FISTP, 4);
    fistp.nops = 1;
    fistp.ops[0] = mem_abs(m, 4);
    check!(ext(&fistp) == STEP_OK);
    check!(((ld(m, 4)) as i32) == 2);

    setup();
    cpu().fcw = ((cpu().fcw & !0x0c00) as u16);
    x87_push_helper(2.7);
    fistp = mk(OP_FISTP, 4);
    fistp.nops = 1;
    fistp.ops[0] = mem_abs(m, 4);
    check!(ext(&fistp) == STEP_OK);
    check!(((ld(m, 4)) as i32) == 3);

    setup();
    x87_push_helper(1.0);
    x87_push_helper(2.0);
    let mut fcomi = mk(OP_FCOMI, 8);
    fcomi.nops = 1;
    fcomi.ops[0] = st_op(1);
    check!(ext(&fcomi) == STEP_OK);
    check!((cpu().rflags & CF) == 0);
    check!((cpu().rflags & ZF) == 0);

    setup();
    x87_push_helper(2.0);
    x87_push_helper(1.0);
    fcomi = mk(OP_FCOMI, 8);
    fcomi.nops = 1;
    fcomi.ops[0] = st_op(1);
    check!(ext(&fcomi) == STEP_OK);
    check!((cpu().rflags & CF) != 0);
    check!((cpu().rflags & ZF) == 0);

    setup();
    x87_push_helper(3.0);
    x87_push_helper(3.0);
    fcomi = mk(OP_FCOMI, 8);
    fcomi.nops = 1;
    fcomi.ops[0] = st_op(1);
    check!(ext(&fcomi) == STEP_OK);
    check!((cpu().rflags & ZF) != 0);
    check!((cpu().rflags & CF) == 0);

    setup();
    x87_push_helper(f64::NAN);
    x87_push_helper(1.0);
    fcomi = mk(OP_FCOMI, 8);
    fcomi.nops = 1;
    fcomi.ops[0] = st_op(1);
    check!(ext(&fcomi) == STEP_OK);
    check!((cpu().rflags & ZF) != 0);
    check!((cpu().rflags & PF) != 0);
    check!((cpu().rflags & CF) != 0);

    setup();
    x87_push_helper(1.5);
    let mut fstp80 = mk(OP_FSTP, 10);
    fstp80.nops = 1;
    fstp80.ops[0] = mem_abs(m, 10);
    check!(ext(&fstp80) == STEP_OK);
    let mut fld80 = mk(OP_FLD, 10);
    fld80.nops = 1;
    fld80.ops[0] = mem_abs(m, 10);
    check!(ext(&fld80) == STEP_OK);
    check!(cpu().fpr[usize::from(cpu().ftop)] == 1.5);

    setup();
    x87_push_helper(-0.0);
    fstp80 = mk(OP_FSTP, 10);
    fstp80.nops = 1;
    fstp80.ops[0] = mem_abs(m, 10);
    check!(ext(&fstp80) == STEP_OK);
    fld80 = mk(OP_FLD, 10);
    fld80.nops = 1;
    fld80.ops[0] = mem_abs(m, 10);
    check!(ext(&fld80) == STEP_OK);
    check!(cpu().fpr[usize::from(cpu().ftop)] == 0.0);
    check!(cpu().fpr[usize::from(cpu().ftop)].is_sign_negative());

    setup();
    x87_push_helper(9.0);
    let mut fsqrt = mk(OP_FSQRT, 8);
    check!(ext(&fsqrt) == STEP_OK);
    check!(cpu().fpr[usize::from(cpu().ftop)] == 3.0);

    setup();
    let mut fninit = mk(OP_FNINIT, 8);
    check!(ext(&fninit) == STEP_OK);
    check!(cpu().fcw == 0x037f);
    check!(cpu().fsw == 0);
    check!(cpu().ftop == 0);

    setup();
    x87_push_helper(7.0);
    let mut fnstsw = mk(OP_FNSTSW, 2);
    fnstsw.nops = 1;
    fnstsw.ops[0] = reg_op(RAX, 2);
    check!(ext(&fnstsw) == STEP_OK);
    check!(((cpu().gpr[RAX] >> 11) & 7) == u64::from(cpu().ftop));
}

#[test]
fn instructions() {
    let _serial = common::serial();
    let len = 0x20000;
    // SAFETY: a fresh anonymous mapping used as the guest's scratch.
    let host = unsafe {
        libc::mmap(
            core::ptr::null_mut(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        )
    };
    assert!(host != libc::MAP_FAILED, "scratch map");
    SCRATCH.store(0x1000, Relaxed);
    ocerz::mem::GUEST_BASE.store(host as u64 - 0x1000, Relaxed);
    VM.store(Box::into_raw(common::new_vm()), Relaxed);
    test_strings();
    test_bits();
    test_scans();
    test_cpuid_rdtsc();
    test_x87();
    test_fxsave_xmm();
    report();
}
