//! Unit tests for the core interpreter.

mod common;
#[macro_use]
#[path = "common/stmt.rs"]
mod stmt;

use common::put_guest as common_emit;
use ocerz::cpu::{CF, DF, FLAG_FIXED1, IF_, OF, SF, ZF};
use ocerz::mem::{ld, ocerz_st as st};
use stmt::*;

const STEP_FATAL: u64 = ocerz::interp::STEP_FATAL as u64;
const STEP_OK: u64 = ocerz::interp::STEP_OK as u64;
const RAX: usize = ocerz::cpu::RAX as usize;
const RBX: usize = ocerz::cpu::RBX as usize;
const RCX: usize = ocerz::cpu::RCX as usize;
const RDX: usize = ocerz::cpu::RDX as usize;
const RSI: usize = ocerz::cpu::RSI as usize;
const RSP: usize = ocerz::cpu::RSP as usize;
const RBP: usize = ocerz::cpu::RBP as usize;
const CODE_BASE: u64 = 0x2_0000_0000;
const DATA_BASE: u64 = 0x2_0100_0000;

#[test]
fn instructions() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    common::map_guest(CODE_BASE, 0x10000);
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    assert_eq!(ocerz::mem::map_fixed(DATA_BASE, 0x10000, rw), ocerz::types::OK);
    let mut vm = common::new_vm();
    vm.jit_enabled = 0;
    adopt(vm);

    let mut rc;

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xffffffffffffffff;
    common_emit(CODE_BASE, &[0xb8, 0x78, 0x56, 0x34, 0x12]);
    rc = step_at(CODE_BASE);
    eu!("mov_eax_imm.rc", STEP_OK, rc);
    eu!("mov_eax_imm.rax", 0x12345678, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    common_emit(CODE_BASE, &[0x48, 0xb8, 0xf0, 0xde, 0xbc, 0x9a, 0x78, 0x56, 0x34, 0x12]);
    rc = step_at(CODE_BASE);
    eu!("movabs_rax.rax", 0x123456789abcdef0, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0;
    common_emit(CODE_BASE, &[0xb4, 0xab]);
    step_at(CODE_BASE);
    eu!("mov_ah.rax", 0xab00, cpu().gpr[RAX]);
    common_emit(CODE_BASE, &[0xb3, 0x00]);
    step_at(CODE_BASE);
    cpu().gpr[RBX] = 0;
    common_emit(CODE_BASE, &[0x88, 0xe3]);
    step_at(CODE_BASE);
    eu!("mov_bl_ah.rbx", 0xab, cpu().gpr[RBX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xffffffff;
    cpu().gpr[RBX] = 1;
    common_emit(CODE_BASE, &[0x01, 0xd8]);
    step_at(CODE_BASE);
    eu!("add_wrap.rax", 0, cpu().gpr[RAX]);
    ef!("add_wrap.cf", 1, cf());
    ef!("add_wrap.zf", 1, zf());
    ef!("add_wrap.of", 0, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x7fffffff;
    common_emit(CODE_BASE, &[0x83, 0xc0, 0x01]);
    step_at(CODE_BASE);
    eu!("add_of.rax", 0x80000000, cpu().gpr[RAX]);
    ef!("add_of.of", 1, of());
    ef!("add_of.sf", 1, sf());
    ef!("add_of.cf", 0, cf());
    ef!("add_of.af", 1, af());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xffffffff;
    cpu().gpr[RDX] = 0;
    common_emit(CODE_BASE, &[0x83, 0xc0, 0x01]);
    step_at(CODE_BASE);
    ef!("adc_chain.cf1", 1, cf());
    common_emit(CODE_BASE, &[0x83, 0xd2, 0x00]);
    step_at(CODE_BASE);
    eu!("adc_chain.edx", 1, cpu().gpr[RDX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0;
    cpu().gpr[RDX] = 0;
    common_emit(CODE_BASE, &[0x83, 0xe8, 0x01]);
    step_at(CODE_BASE);
    eu!("sbb_chain.eax", 0xffffffff, cpu().gpr[RAX]);
    ef!("sbb_chain.cf1", 1, cf());
    common_emit(CODE_BASE, &[0x83, 0xda, 0x00]);
    step_at(CODE_BASE);
    eu!("sbb_chain.edx", 0xffffffff, cpu().gpr[RDX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xf0f0;
    common_emit(CODE_BASE, &[0x25, 0x0f, 0x0f, 0x00, 0x00]);
    step_at(CODE_BASE);
    eu!("and.rax", 0, cpu().gpr[RAX]);
    ef!("and.zf", 1, zf());
    ef!("and.cf", 0, cf());
    ef!("and.of", 0, of());
    ef!("and.pf", 1, pf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x7fffffff;
    common_emit(CODE_BASE, &[0xf9]);
    step_at(CODE_BASE);
    ef!("inc.precf", 1, cf());
    common_emit(CODE_BASE, &[0xff, 0xc0]);
    step_at(CODE_BASE);
    eu!("inc.rax", 0x80000000, cpu().gpr[RAX]);
    ef!("inc.of", 1, of());
    ef!("inc.cf_preserved", 1, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 1;
    common_emit(CODE_BASE, &[0xf8]);
    step_at(CODE_BASE);
    common_emit(CODE_BASE, &[0xff, 0xc8]);
    step_at(CODE_BASE);
    eu!("dec.rax", 0, cpu().gpr[RAX]);
    ef!("dec.zf", 1, zf());
    ef!("dec.cf0", 0, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x80;
    common_emit(CODE_BASE, &[0xf6, 0xd8]);
    step_at(CODE_BASE);
    eu!("neg.al", 0x80, cpu().gpr[RAX] & 0xff);
    ef!("neg.cf", 1, cf());
    ef!("neg.of", 1, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0;
    common_emit(CODE_BASE, &[0xf6, 0xd8]);
    step_at(CODE_BASE);
    ef!("neg0.cf", 0, cf());
    ef!("neg0.zf", 1, zf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x0f0f0f0f;
    cpu().rflags |= CF | OF | ZF;
    common_emit(CODE_BASE, &[0xf7, 0xd0]);
    step_at(CODE_BASE);
    eu!("not.rax", 0xf0f0f0f0, cpu().gpr[RAX]);
    ef!("not.cf_kept", 1, cf());
    ef!("not.zf_kept", 1, zf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0;
    cpu().gpr[RBX] = 0xff;
    common_emit(CODE_BASE, &[0x0f, 0xb6, 0xc3]);
    step_at(CODE_BASE);
    eu!("movzx.rax", 0xff, cpu().gpr[RAX]);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RBX] = 0xff;
    common_emit(CODE_BASE, &[0x48, 0x0f, 0xbe, 0xc3]);
    step_at(CODE_BASE);
    eu!("movsx.rax", 0xffffffffffffffff, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RBX] = 0x80000000;
    common_emit(CODE_BASE, &[0x48, 0x63, 0xc3]);
    step_at(CODE_BASE);
    eu!("movsxd.rax", 0xffffffff80000000, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RBX] = 0x1000;
    cpu().gpr[RCX] = 4;
    common_emit(CODE_BASE, &[0x48, 0x8d, 0x44, 0x8b, 0x10]);
    step_at(CODE_BASE);
    eu!("lea.rax", 0x1000 + 4 * 4 + 0x10, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x1111;
    cpu().gpr[RBX] = 0x2222;
    common_emit(CODE_BASE, &[0x48, 0x87, 0xd8]);
    step_at(CODE_BASE);
    eu!("xchg.rax", 0x2222, cpu().gpr[RAX]);
    eu!("xchg.rbx", 0x1111, cpu().gpr[RBX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xdeadbeef;
    common_emit(CODE_BASE, &[0x0f, 0xc8]);
    step_at(CODE_BASE);
    eu!("bswap32.rax", 0xefbeadde, cpu().gpr[RAX]);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x0102030405060708;
    common_emit(CODE_BASE, &[0x48, 0x0f, 0xc8]);
    step_at(CODE_BASE);
    eu!("bswap64.rax", 0x0807060504030201, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xffffffffffffffff;
    cpu().gpr[RBX] = 0x55;
    cpu().rflags |= ZF;
    common_emit(CODE_BASE, &[0x0f, 0x44, 0xc3]);
    step_at(CODE_BASE);
    eu!("cmove_taken.rax", 0x55, cpu().gpr[RAX]);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xffffffff12345678;
    cpu().gpr[RBX] = 0x99;
    cpu().rflags &= !ZF;
    common_emit(CODE_BASE, &[0x0f, 0x44, 0xc3]);
    step_at(CODE_BASE);
    eu!("cmove_false.rax", 0x12345678, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xff;
    cpu().rflags |= ZF;
    common_emit(CODE_BASE, &[0x0f, 0x94, 0xc0]);
    step_at(CODE_BASE);
    eu!("sete.al", 1, cpu().gpr[RAX] & 0xff);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xff;
    cpu().rflags &= !ZF;
    common_emit(CODE_BASE, &[0x0f, 0x95, 0xc0]);
    step_at(CODE_BASE);
    eu!("setne.al", 1, cpu().gpr[RAX] & 0xff);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x80000000;
    common_emit(CODE_BASE, &[0xd1, 0xe0]);
    step_at(CODE_BASE);
    eu!("shl1.rax", 0, cpu().gpr[RAX]);
    ef!("shl1.cf", 1, cf());
    ef!("shl1.zf", 1, zf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x1234;
    cpu().gpr[RCX] = 0;
    cpu().rflags |= CF;
    common_emit(CODE_BASE, &[0xd3, 0xe0]);
    step_at(CODE_BASE);
    eu!("shl0.rax", 0x1234, cpu().gpr[RAX]);
    ef!("shl0.cf_kept", 1, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 1;
    cpu().gpr[RCX] = 33;
    common_emit(CODE_BASE, &[0xd3, 0xe0]);
    step_at(CODE_BASE);
    eu!("shl_big.rax", 2, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x80000000;
    cpu().gpr[RCX] = 4;
    common_emit(CODE_BASE, &[0xd3, 0xf8]);
    step_at(CODE_BASE);
    eu!("sar.rax", 0xf8000000, cpu().gpr[RAX]);
    ef!("sar.cf", 0, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x3;
    common_emit(CODE_BASE, &[0xd1, 0xe8]);
    step_at(CODE_BASE);
    eu!("shr.rax", 1, cpu().gpr[RAX]);
    ef!("shr.cf", 1, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x80;
    common_emit(CODE_BASE, &[0xd0, 0xc0]);
    step_at(CODE_BASE);
    eu!("rol.al", 1, cpu().gpr[RAX] & 0xff);
    ef!("rol.cf", 1, cf());
    ef!("rol.of", 1, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x01;
    common_emit(CODE_BASE, &[0xd0, 0xc8]);
    step_at(CODE_BASE);
    eu!("ror.al", 0x80, cpu().gpr[RAX] & 0xff);
    ef!("ror.cf", 1, cf());
    ef!("ror.of", 1, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x80;
    cpu().rflags |= CF;
    common_emit(CODE_BASE, &[0xd0, 0xd0]);
    step_at(CODE_BASE);
    eu!("rcl.al", 0x01, cpu().gpr[RAX] & 0xff);
    ef!("rcl.cf", 1, cf());
    ef!("rcl.of", 1, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 1;
    cpu().rflags |= CF;
    common_emit(CODE_BASE, &[0xd1, 0xd8]);
    step_at(CODE_BASE);
    eu!("rcr.eax", 0x80000000, cpu().gpr[RAX]);
    ef!("rcr.cf", 1, cf());
    ef!("rcr.of", 1, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x12345678;
    cpu().gpr[RDX] = 0x9abcdef0;
    common_emit(CODE_BASE, &[0x0f, 0xa4, 0xd0, 0x08]);
    step_at(CODE_BASE);
    eu!("shld.eax", 0x3456789a, cpu().gpr[RAX]);
    ef!("shld.cf", 0, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x12345678;
    cpu().gpr[RDX] = 0x9abcdef0;
    common_emit(CODE_BASE, &[0x0f, 0xac, 0xd0, 0x04]);
    step_at(CODE_BASE);
    eu!("shrd.eax", 0x01234567, cpu().gpr[RAX]);
    ef!("shrd.cf", 1, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 200;
    cpu().gpr[RBX] = 2;
    common_emit(CODE_BASE, &[0xf6, 0xe3]);
    step_at(CODE_BASE);
    eu!("mul8.ax", 400, cpu().gpr[RAX] & 0xffff);
    ef!("mul8.cf", 1, cf());
    ef!("mul8.of", 1, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x10000;
    cpu().gpr[RBX] = 0x10000;
    common_emit(CODE_BASE, &[0xf7, 0xe3]);
    step_at(CODE_BASE);
    eu!("mul32.eax", 0, cpu().gpr[RAX]);
    eu!("mul32.edx", 1, cpu().gpr[RDX]);
    ef!("mul32.cf", 1, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x8000000000000000;
    cpu().gpr[RBX] = 0x8000000000000000;
    common_emit(CODE_BASE, &[0x48, 0xf7, 0xe3]);
    step_at(CODE_BASE);
    eu!("mul64.rax", 0, cpu().gpr[RAX]);
    eu!("mul64.rdx", 0x4000000000000000, cpu().gpr[RDX]);
    ef!("mul64.cf", 1, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = (((-3i64) as u8) as u64);
    cpu().gpr[RBX] = 5;
    common_emit(CODE_BASE, &[0xf6, 0xeb]);
    step_at(CODE_BASE);
    eu!("imul8.ax", ((-15i64) as u16), cpu().gpr[RAX] & 0xffff);
    ef!("imul8.of", 0, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RBX] = (((-3i64) as u32) as u64);
    common_emit(CODE_BASE, &[0x6b, 0xc3, 0x05]);
    step_at(CODE_BASE);
    eu!("imul3.eax", ((-15i64) as u32), cpu().gpr[RAX]);
    ef!("imul3.of", 0, of());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RBX] = 0x40000000;
    common_emit(CODE_BASE, &[0x6b, 0xc3, 0x04]);
    step_at(CODE_BASE);
    ef!("imul_of.of", 1, of());
    ef!("imul_of.cf", 1, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 400;
    cpu().gpr[RBX] = 7;
    common_emit(CODE_BASE, &[0xf6, 0xf3]);
    step_at(CODE_BASE);
    eu!("div8.al", 57, cpu().gpr[RAX] & 0xff);
    eu!("div8.ah", 1, (cpu().gpr[RAX] >> 8) & 0xff);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RDX] = 1;
    cpu().gpr[RAX] = 1;
    cpu().gpr[RCX] = 0x10;
    common_emit(CODE_BASE, &[0x66, 0xf7, 0xf1]);
    step_at(CODE_BASE);
    eu!("div16.ax", 0x1000, cpu().gpr[RAX] & 0xffff);
    eu!("div16.dx", 1, cpu().gpr[RDX] & 0xffff);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = ((-7i64) as u16).into();
    cpu().gpr[RBX] = 2;
    common_emit(CODE_BASE, &[0xf6, 0xfb]);
    step_at(CODE_BASE);
    eu!("idiv8.al", ((-3i64) as u8), cpu().gpr[RAX] & 0xff);
    eu!("idiv8.ah", ((-1i64) as u8), (cpu().gpr[RAX] >> 8) & 0xff);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RDX] = 0xffff;
    cpu().gpr[RAX] = 0xff9c;
    cpu().gpr[RCX] = 7;
    common_emit(CODE_BASE, &[0x66, 0xf7, 0xf9]);
    step_at(CODE_BASE);
    eu!("idiv16.ax", ((-14i64) as u16), cpu().gpr[RAX] & 0xffff);
    eu!("idiv16.dx", ((-2i64) as u16), cpu().gpr[RDX] & 0xffff);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = ((-10i64) as u64);
    cpu().gpr[RDX] = ((-1i64) as u64);
    cpu().gpr[RBX] = 3;
    common_emit(CODE_BASE, &[0x48, 0xf7, 0xfb]);
    step_at(CODE_BASE);
    eu!("idiv64.rax", ((-3i64) as u64), cpu().gpr[RAX]);
    eu!("idiv64.rdx", ((-1i64) as u64), cpu().gpr[RDX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 10;
    cpu().gpr[RBX] = 0;
    common_emit(CODE_BASE, &[0xf6, 0xf3]);
    rc = step_at(CODE_BASE);
    eu!("div0.fatal", STEP_FATAL, rc);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RSP] = DATA_BASE + 0x800;
    cpu().gpr[RAX] = 0xcafef00d;
    common_emit(CODE_BASE, &[0x50]);
    step_at(CODE_BASE);
    eu!("push.rsp", DATA_BASE + 0x800 - 8, cpu().gpr[RSP]);
    eu!("push.mem", 0xcafef00d, ld(cpu().gpr[RSP], 8));
    common_emit(CODE_BASE, &[0x5b]);
    step_at(CODE_BASE);
    eu!("pop.rbx", 0xcafef00d, cpu().gpr[RBX]);
    eu!("pop.rsp", DATA_BASE + 0x800, cpu().gpr[RSP]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RSP] = DATA_BASE + 0x800;
    cpu().rflags |= CF | ZF;
    common_emit(CODE_BASE, &[0x9c]);
    step_at(CODE_BASE);
    cpu().rflags &= !(CF | ZF);
    common_emit(CODE_BASE, &[0x9d]);
    step_at(CODE_BASE);
    ef!("popf.cf", 1, cf());
    ef!("popf.zf", 1, zf());
    ef!("popf.if_kept", 1, (cpu().rflags & IF_) != 0);
    ef!("popf.fixed1", 1, (cpu().rflags & FLAG_FIXED1) != 0);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().rflags |= CF | SF | ZF;
    common_emit(CODE_BASE, &[0x9f]);
    step_at(CODE_BASE);
    ef!("lahf.ah_cf", 1, (cpu().gpr[RAX] >> 8) & CF);
    ef!("lahf.ah_fixed", 1, ((cpu().gpr[RAX] >> 8) >> 1) & 1);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = ((CF | ZF | FLAG_FIXED1) as u64) << 8;
    common_emit(CODE_BASE, &[0x9e]);
    step_at(CODE_BASE);
    ef!("sahf.cf", 1, cf());
    ef!("sahf.zf", 1, zf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x80;
    common_emit(CODE_BASE, &[0x66, 0x98]);
    step_at(CODE_BASE);
    eu!("cbw.ax", 0xff80, cpu().gpr[RAX] & 0xffff);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x8000;
    common_emit(CODE_BASE, &[0x98]);
    step_at(CODE_BASE);
    eu!("cwde.eax", 0xffff8000, cpu().gpr[RAX]);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x80000000;
    common_emit(CODE_BASE, &[0x48, 0x98]);
    step_at(CODE_BASE);
    eu!("cdqe.rax", 0xffffffff80000000, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x80000000;
    cpu().gpr[RDX] = 0x1234;
    common_emit(CODE_BASE, &[0x99]);
    step_at(CODE_BASE);
    eu!("cdq.edx", 0xffffffff, cpu().gpr[RDX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    common_emit(CODE_BASE, &[0xeb, 0x05]);
    rc = step_at(CODE_BASE);
    eu!("jmp.rip", CODE_BASE + 2 + 5, cpu().rip);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().rflags |= ZF;
    common_emit(CODE_BASE, &[0x74, 0x10]);
    step_at(CODE_BASE);
    eu!("je_taken.rip", CODE_BASE + 2 + 0x10, cpu().rip);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().rflags &= !ZF;
    common_emit(CODE_BASE, &[0x74, 0x10]);
    step_at(CODE_BASE);
    eu!("je_nottaken.rip", CODE_BASE + 2, cpu().rip);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RCX] = 0;
    common_emit(CODE_BASE, &[0xe3, 0x08]);
    step_at(CODE_BASE);
    eu!("jrcxz.rip", CODE_BASE + 2 + 8, cpu().rip);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RCX] = 3;
    common_emit(CODE_BASE, &[0xe2, 0x10]);
    step_at(CODE_BASE);
    eu!("loop.rcx", 2, cpu().gpr[RCX]);
    eu!("loop.taken", CODE_BASE + 2 + 0x10, cpu().rip);
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RCX] = 1;
    common_emit(CODE_BASE, &[0xe2, 0x10]);
    step_at(CODE_BASE);
    eu!("loop.fall", CODE_BASE + 2, cpu().rip);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RSP] = DATA_BASE + 0x800;
    common_emit(CODE_BASE, &[0xe8, 0x00, 0x01, 0x00, 0x00]);
    step_at(CODE_BASE);
    eu!("call.rip", CODE_BASE + 5 + 0x100, cpu().rip);
    eu!("call.ret_on_stack", CODE_BASE + 5, ld(cpu().gpr[RSP], 8));
    eu!("call.rsp", DATA_BASE + 0x800 - 8, cpu().gpr[RSP]);
    common_emit(CODE_BASE, &[0xc3]);
    step_at(CODE_BASE);
    eu!("ret.rip", CODE_BASE + 5, cpu().rip);
    eu!("ret.rsp", DATA_BASE + 0x800, cpu().gpr[RSP]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RSP] = DATA_BASE + 0x800;
    st(cpu().gpr[RSP], 8, 0xaabbccdd);
    common_emit(CODE_BASE, &[0xc2, 0x10, 0x00]);
    step_at(CODE_BASE);
    eu!("retn.rip", 0xaabbccdd, cpu().rip);
    eu!("retn.rsp", DATA_BASE + 0x800 + 8 + 0x10, cpu().gpr[RSP]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RBP] = DATA_BASE + 0x900;
    st(DATA_BASE + 0x900, 8, 0x1234567890);
    common_emit(CODE_BASE, &[0xc9]);
    step_at(CODE_BASE);
    eu!("leave.rbp", 0x1234567890, cpu().gpr[RBP]);
    eu!("leave.rsp", DATA_BASE + 0x900 + 8, cpu().gpr[RSP]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 5;
    cpu().gpr[RBX] = 10;
    common_emit(CODE_BASE, &[0x0f, 0xc1, 0xc3]);
    step_at(CODE_BASE);
    eu!("xadd.dst", 15, cpu().gpr[RBX]);
    eu!("xadd.src", 10, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x100;
    cpu().gpr[RBX] = 0x100;
    cpu().gpr[RCX] = 0x999;
    common_emit(CODE_BASE, &[0x0f, 0xb1, 0xcb]);
    step_at(CODE_BASE);
    ef!("cmpxchg_eq.zf", 1, zf());
    eu!("cmpxchg_eq.dst", 0x999, cpu().gpr[RBX]);
    eu!("cmpxchg_eq.acc", 0x100, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0xffffffffffffffff;
    cpu().gpr[RBX] = 0x100;
    cpu().gpr[RCX] = 0x999;
    common_emit(CODE_BASE, &[0x0f, 0xb1, 0xcb]);
    step_at(CODE_BASE);
    ef!("cmpxchg_ne.zf", 0, zf());
    eu!("cmpxchg_ne.acc", 0x100, cpu().gpr[RAX]);
    eu!("cmpxchg_ne.dst", 0x100, cpu().gpr[RBX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    st(DATA_BASE + 0x40, 8, 0x1111111122222222);
    cpu().gpr[RAX] = 0x22222222;
    cpu().gpr[RDX] = 0x11111111;
    cpu().gpr[RBX] = 0xbbbbbbbb;
    cpu().gpr[RCX] = 0xcccccccc;
    cpu().gpr[RSI] = DATA_BASE + 0x40;
    common_emit(CODE_BASE, &[0x0f, 0xc7, 0x0e]);
    step_at(CODE_BASE);
    ef!("cmpxchg8b.zf", 1, zf());
    eu!("cmpxchg8b.mem", 0xccccccccbbbbbbbb, ld(DATA_BASE + 0x40, 8));

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    st(DATA_BASE + 0x40, 8, 0xdeadbeefcafef00d);
    cpu().gpr[RAX] = 0;
    cpu().gpr[RDX] = 0;
    cpu().gpr[RSI] = DATA_BASE + 0x40;
    common_emit(CODE_BASE, &[0x0f, 0xc7, 0x0e]);
    step_at(CODE_BASE);
    ef!("cmpxchg8b_ne.zf", 0, zf());
    eu!("cmpxchg8b_ne.eax", 0xcafef00d, cpu().gpr[RAX]);
    eu!("cmpxchg8b_ne.edx", 0xdeadbeef, cpu().gpr[RDX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RSI] = DATA_BASE + 0x100;
    cpu().gpr[RAX] = 0x4142434445464748;
    common_emit(CODE_BASE, &[0x48, 0x89, 0x06]);
    step_at(CODE_BASE);
    eu!("mov_store.mem", 0x4142434445464748, ld(DATA_BASE + 0x100, 8));
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RSI] = DATA_BASE + 0x100;
    common_emit(CODE_BASE, &[0x8b, 0x06]);
    step_at(CODE_BASE);
    eu!("mov_load.rax", 0x45464748, cpu().gpr[RAX]);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    common_emit(CODE_BASE, &[0xf9]);
    step_at(CODE_BASE);
    ef!("stc.cf", 1, cf());
    common_emit(CODE_BASE, &[0xf5]);
    step_at(CODE_BASE);
    ef!("cmc.cf", 0, cf());
    common_emit(CODE_BASE, &[0xfd]);
    step_at(CODE_BASE);
    ef!("std.df", 1, (cpu().rflags & DF) != 0);
    common_emit(CODE_BASE, &[0xfc]);
    step_at(CODE_BASE);
    ef!("cld.df", 0, (cpu().rflags & DF) != 0);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    common_emit(CODE_BASE, &[0x90]);
    rc = step_at(CODE_BASE);
    eu!("nop.rc", STEP_OK, rc);
    eu!("nop.rip", CODE_BASE + 1, cpu().rip);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    common_emit(CODE_BASE, &[0x0f, 0x0b]);
    rc = step_at(CODE_BASE);
    eu!("ud2.fatal", STEP_FATAL, rc);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    common_emit(CODE_BASE, &[0xcc]);
    rc = step_at(CODE_BASE);
    eu!("int3.fatal", STEP_FATAL, rc);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 5;
    cpu().gpr[RBX] = 5;
    common_emit(CODE_BASE, &[0x39, 0xd8]);
    step_at(CODE_BASE);
    eu!("cmp.rax", 5, cpu().gpr[RAX]);
    ef!("cmp.zf", 1, zf());
    ef!("cmp.cf", 0, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RAX] = 0x8;
    common_emit(CODE_BASE, &[0xa9, 0x08, 0x00, 0x00, 0x00]);
    step_at(CODE_BASE);
    ef!("test.zf", 0, zf());
    ef!("test.cf", 0, cf());

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    st(DATA_BASE, 4, 0x12340000);
    st(DATA_BASE + 4, 2, 0x33);
    cpu().gpr[RAX] = DATA_BASE;
    common_emit(CODE_BASE, &[0xff, 0x28]);
    rc = step_at(CODE_BASE);
    eu!("jmpf.rc", STEP_OK, rc);
    eu!("jmpf.rip", 0x12340000, cpu().rip);
    eu!("jmpf.mode32", 0, cpu().mode32);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    st(DATA_BASE, 4, 0x5000);
    st(DATA_BASE + 4, 2, 0x33);
    cpu().gpr[RAX] = DATA_BASE;
    cpu().gpr[RSP] = DATA_BASE + 0x1000;
    common_emit(CODE_BASE, &[0xff, 0x18]);
    rc = step_at(CODE_BASE);
    eu!("callf.rc", STEP_OK, rc);
    eu!("callf.rip", 0x5000, cpu().rip);
    eu!("callf.retaddr", CODE_BASE + 2, ld(cpu().gpr[RSP], 8));

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RSP] = DATA_BASE + 0x2000;
    st(DATA_BASE + 0x2000, 8, 0x9abc0000);
    st(DATA_BASE + 0x2008, 8, 0x33);
    common_emit(CODE_BASE, &[0xcb]);
    rc = step_at(CODE_BASE);
    eu!("retf.rc", STEP_OK, rc);
    eu!("retf.rip", 0x9abc0000, cpu().rip);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().gpr[RSP] = DATA_BASE + 0x3000;
    st(DATA_BASE + 0x3000, 8, 0x777000);
    st(DATA_BASE + 0x3008, 8, 0x33);
    st(DATA_BASE + 0x3010, 8, 0x202);
    st(DATA_BASE + 0x3018, 8, DATA_BASE + 0x4000);
    common_emit(CODE_BASE, &[0x48, 0xcf]);
    rc = step_at(CODE_BASE);
    eu!("iretq.rc", STEP_OK, rc);
    eu!("iretq.rip", 0x777000, cpu().rip);
    eu!("iretq.rsp", DATA_BASE + 0x4000, cpu().gpr[RSP]);
    eu!("iretq.mode32", 0, cpu().mode32);

    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().fs_base = 0xfeed0000;
    cpu().gpr[RAX] = 0x33;
    common_emit(CODE_BASE, &[0x8e, 0xe0]);
    rc = step_at(CODE_BASE);
    eu!("movseg.rc", STEP_OK, rc);
    eu!("movseg.fs_base_unchanged", 0xfeed0000, cpu().fs_base);
}
