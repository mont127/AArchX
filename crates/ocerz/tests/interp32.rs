//! Unit tests for the interpreter running i386 code.

mod common;
#[macro_use]
#[path = "common/stmt.rs"]
mod stmt;

use common::put_guest as common_emit;
use stmt::*;
use ocerz::cpu::{CF, AF, ZF, OF};
use ocerz::mem::{ld, ocerz_st as st};

const STEP_FATAL: u64 = ocerz::interp::STEP_FATAL as u64;
const STEP_OK: u64 = ocerz::interp::STEP_OK as u64;
const RAX: usize = ocerz::cpu::RAX as usize;
const RBX: usize = ocerz::cpu::RBX as usize;
const RCX: usize = ocerz::cpu::RCX as usize;
const RDX: usize = ocerz::cpu::RDX as usize;
const RSI: usize = ocerz::cpu::RSI as usize;
const RDI: usize = ocerz::cpu::RDI as usize;
const RSP: usize = ocerz::cpu::RSP as usize;
const RBP: usize = ocerz::cpu::RBP as usize;
const SREG_CS: usize = ocerz::decode::SREG_CS as usize;
const SREG_DS: usize = ocerz::decode::SREG_DS as usize;
const SREG_ES: usize = ocerz::decode::SREG_ES as usize;
const SREG_FS: usize = ocerz::decode::SREG_FS as usize;
const M64_CODE: u64 = 0x30_0000;
const M32_CODE: u64 = 0x40_0000;
const M32_DATA: u64 = 0x50_0000;
const M32_STACK: u64 = 0x50_8000;
const WRAP_PAGE: u64 = 0xffff_f000;
const CS32: u64 = 0x0f;
const CS64: u64 = 0x33;
const CS64L: u64 = 0x17;

/// (note, bytes, ax in, cf in, af in, ax out, [cf, af, zf, sf, pf] out).
type BcdCase = (&'static str, &'static [u8], u64, u8, u8, u64, [u8; 5]);

#[rustfmt::skip]
const BCD_CASES: &[BcdCase] = &[
    ("daa 05 no adjust", &[0x27], 0x0005, 0, 0, 0x0005, [0, 0, 0, 0, 1]),
    ("daa 0a low nibble >9", &[0x27], 0x000a, 0, 0, 0x0010, [0, 1, 0, 0, 0]),
    ("daa 9a both adjusts", &[0x27], 0x009a, 0, 0, 0x0000, [1, 1, 1, 0, 1]),
    ("daa 99 with CF in", &[0x27], 0x0099, 1, 0, 0x00f9, [1, 0, 0, 1, 1]),
    ("daa 2f", &[0x27], 0x002f, 0, 0, 0x0035, [0, 1, 0, 0, 1]),
    ("daa ff", &[0x27], 0x00ff, 0, 0, 0x0065, [1, 1, 0, 0, 1]),
    ("daa 1a with AF in", &[0x27], 0x001a, 0, 1, 0x0020, [0, 1, 0, 0, 0]),
    ("daa fa CF+AF in", &[0x27], 0x00fa, 1, 1, 0x0060, [1, 1, 0, 0, 1]),
    ("das 05 no adjust", &[0x2f], 0x0005, 0, 0, 0x0005, [0, 0, 0, 0, 1]),
    ("das 0a low nibble >9", &[0x2f], 0x000a, 0, 0, 0x0004, [0, 1, 0, 0, 0]),
    ("das 9a both adjusts", &[0x2f], 0x009a, 0, 0, 0x0034, [1, 1, 0, 0, 0]),
    ("das 03 AF in borrows", &[0x2f], 0x0003, 0, 1, 0x00fd, [1, 1, 0, 1, 0]),
    ("das 00 CF in", &[0x2f], 0x0000, 1, 0, 0x00a0, [1, 0, 0, 1, 1]),
    ("das ff", &[0x2f], 0x00ff, 0, 0, 0x0099, [1, 1, 0, 1, 1]),
    ("das 1a AF in", &[0x2f], 0x001a, 0, 1, 0x0014, [0, 1, 0, 0, 1]),
    ("das 05 CF+AF in", &[0x2f], 0x0005, 1, 1, 0x009f, [1, 1, 0, 1, 1]),
    ("aaa 1205 no adjust", &[0x37], 0x1205, 0, 0, 0x1205, [0, 0, 0, 0, 0]),
    ("aaa 120a adjusts", &[0x37], 0x120a, 0, 0, 0x1300, [1, 1, 0, 0, 0]),
    ("aaa 12ff", &[0x37], 0x12ff, 0, 0, 0x1405, [1, 1, 0, 0, 0]),
    ("aaa 1205 AF in", &[0x37], 0x1205, 0, 1, 0x130b, [1, 1, 0, 0, 0]),
    ("aaa 12fa carry into AH", &[0x37], 0x12fa, 0, 0, 0x1400, [1, 1, 0, 0, 0]),
    ("aaa ff0b AH wraps", &[0x37], 0xff0b, 0, 0, 0x0001, [1, 1, 0, 0, 0]),
    ("aas 1205 no adjust", &[0x3f], 0x1205, 0, 0, 0x1205, [0, 0, 0, 0, 0]),
    ("aas 120a adjusts", &[0x3f], 0x120a, 0, 0, 0x1104, [1, 1, 0, 0, 0]),
    ("aas 12ff", &[0x3f], 0x12ff, 0, 0, 0x1109, [1, 1, 0, 0, 0]),
    ("aas 1205 AF in", &[0x3f], 0x1205, 0, 1, 0x100f, [1, 1, 0, 0, 0]),
    ("aas 000a AH wraps", &[0x3f], 0x000a, 0, 0, 0xff04, [1, 1, 0, 0, 0]),
    ("aas 1203 AF in", &[0x3f], 0x1203, 0, 1, 0x100d, [1, 1, 0, 0, 0]),
    ("salc CF=0", &[0xd6], 0x00aa, 0, 0, 0x0000, [0, 0, 0, 0, 0]),
    ("salc CF=1", &[0xd6], 0x00aa, 1, 0, 0x00ff, [1, 0, 0, 0, 0]),
    ("aam 10 of 0x4d", &[0xd4, 0x0a], 0x004d, 0, 0, 0x0707, [0, 0, 0, 0, 0]),
    ("aam 10 of 0x00", &[0xd4, 0x0a], 0x1200, 0, 0, 0x0000, [0, 0, 1, 0, 1]),
    ("aam 10 of 0x63", &[0xd4, 0x0a], 0x0063, 0, 0, 0x0909, [0, 0, 0, 0, 1]),
    ("aad 10 of 0x0707", &[0xd5, 0x0a], 0x0707, 0, 0, 0x004d, [0, 0, 0, 0, 1]),
    ("aad 10 of 0x0000", &[0xd5, 0x0a], 0x0000, 0, 0, 0x0000, [0, 0, 1, 0, 1]),
    ("aad 16 of 0x0102", &[0xd5, 0x10], 0x0102, 0, 0, 0x0012, [0, 0, 0, 0, 1]),
];

fn run_bcd_cases() {
    for &(note, bytes, in_ax, in_cf, in_af, out_ax, flags) in BCD_CASES {
        reset32();
        cpu().gpr[RAX] = in_ax;
        if in_cf != 0 {
            cpu().rflags |= CF;
        }
        if in_af != 0 {
            cpu().rflags |= AF;
        }
        common_emit(M32_CODE, bytes);
        eu!(format!("{note}.rc"), STEP_OK, step_at(M32_CODE));
        eu!(format!("{note}.rip"), M32_CODE + bytes.len() as u64, cpu().rip);
        eu!(format!("{note}.ax"), out_ax, cpu().gpr[RAX] & 0xffff);
        let got = [cf(), af(), zf(), sf(), pf()].map(u8::from);
        assert_eq!(got, flags, "{note}: [cf, af, zf, sf, pf]");
        ef!(format!("{note}.of_untouched"), false, of());
    }
}

fn reset32() {
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().mode32 = 1;
    cpu().cs_sel = CS32 as u16;
    cpu().seg_sel[SREG_CS] = CS32 as u16;
    cpu().gpr[RSP] = M32_STACK;
}

fn reset64() {
    // SAFETY: the VM's cpu.
    unsafe { ocerz::cpu::cpu_reset(cpu()) };
    cpu().cs_sel = CS64 as u16;
    cpu().gpr[RSP] = M32_STACK;
    cpu().gpr[RBP] = M32_STACK;
}

#[test]
fn instructions() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    assert_eq!(ocerz::mem::mem_init(0x10000, 0x9_0000_0000), ocerz::types::OK);
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    assert_eq!(ocerz::mem::map_fixed(M64_CODE, 0x300000, rw), ocerz::types::OK);
    assert_eq!(ocerz::mem::map_fixed(WRAP_PAGE, 0x2000, rw), ocerz::types::OK);
    let mut vm = common::new_vm();
    vm.jit_enabled = 0;
    adopt(vm);
    let mut rc;


    ocerz::syscall::ldt_install(CS32 as u32,  0, 0xfffff, 0xfb, 1, 0, 1);
    ocerz::syscall::ldt_install(CS64L as u32, 0, 0xfffff, 0xfb, 0, 1, 1);

    reset64();
    st(M32_DATA, 4, M32_CODE);
    st(M32_DATA + 4, 2, CS32);
    cpu().gpr[RAX] = M32_DATA;
    common_emit(M64_CODE, &[ 0xff, 0x28]);
    rc = step_at(M64_CODE);
    eu!("entry.rc", STEP_OK, rc);
    eu!("entry.mode32", 1, cpu().mode32);
    eu!("entry.rip", M32_CODE, cpu().rip);
    eu!("entry.cs", CS32, cpu().cs_sel);

    cpu().gpr[RSP] = M32_STACK;
    cpu().gpr[RAX] = 0x41;
    common_emit(M32_CODE, &[0x40, 0x90]);
    rc = interp();
    eu!("entry.inc_rc", STEP_OK, rc);
    eu!("entry.inc_eax", 0x42, cpu().gpr[RAX]);
    eu!("entry.inc_len1", M32_CODE + 1, cpu().rip);

    cpu().gpr[RSP] = M32_STACK;
    st(M32_STACK, 4, M64_CODE + 0x10);
    st(M32_STACK + 4, 4, CS64);
    common_emit(M32_CODE, &[0xcb]);
    rc = step_at(M32_CODE);
    eu!("exit.rc", STEP_OK, rc);
    eu!("exit.mode32", 0, cpu().mode32);
    eu!("exit.rip", M64_CODE + 0x10, cpu().rip);
    eu!("exit.cs", CS64, cpu().cs_sel);
    eu!("exit.esp", M32_STACK + 8, cpu().gpr[RSP]);

    common_emit(M64_CODE + 0x10, &[
            0x48, 0xb8, 0xf0, 0xde, 0xbc, 0x9a, 0x78, 0x56, 0x34, 0x12]);
    rc = interp();
    eu!("exit.movabs_rc", STEP_OK, rc);
    eu!("exit.movabs_rax", 0x123456789abcdef0, cpu().gpr[RAX]);
    eu!("exit.movabs_rip", M64_CODE + 0x1a, cpu().rip);

    reset32();
    st(M32_DATA + 0x40, 4, M64_CODE + 0x10);
    st(M32_DATA + 0x44, 2, CS64L);
    cpu().gpr[RAX] = M32_DATA + 0x40;
    common_emit(M32_CODE, &[0xff, 0x28]);
    rc = step_at(M32_CODE);
    eu!("exit_ldtlong.rc", STEP_OK, rc);
    eu!("exit_ldtlong.mode32", 0, cpu().mode32);
    eu!("exit_ldtlong.rip", M64_CODE + 0x10, cpu().rip);

    reset32();
    cpu().gpr[RAX] = 0xffffffffffffffff;
    common_emit(M32_CODE, &[0xb8, 0x78, 0x56, 0x34, 0x12]);
    rc = step_at(M32_CODE);
    eu!("zext.rc", STEP_OK, rc);
    eu!("zext.rax", 0x12345678, cpu().gpr[RAX]);

    reset32();
    cpu().gpr[RAX] = 0xffffffff;
    common_emit(M32_CODE, &[0xb4, 0xab]);
    rc = step_at(M32_CODE);
    eu!("high8.write_rax", 0xffffabff, cpu().gpr[RAX]);

    cpu().gpr[RBX] = 0x11223344;
    common_emit(M32_CODE, &[0x88, 0xe3]);
    rc = step_at(M32_CODE);
    eu!("high8.read_rbx", 0x112233ab, cpu().gpr[RBX]);

    common_emit(M32_CODE, &[0x8a, 0xc4]);
    rc = step_at(M32_CODE);
    eu!("high8.al_from_ah", 0xffffabab, cpu().gpr[RAX]);

    reset32();
    cpu().gpr[RAX] = 0xdeadbeef;
    common_emit(M32_CODE, &[0x50]);
    rc = step_at(M32_CODE);
    eu!("push32.esp", M32_STACK - 4, cpu().gpr[RSP]);
    eu!("push32.slot", 0xdeadbeef, ld(M32_STACK - 4, 4));
    common_emit(M32_CODE, &[0x59]);
    rc = step_at(M32_CODE);
    eu!("pop32.ecx", 0xdeadbeef, cpu().gpr[RCX]);
    eu!("pop32.esp", M32_STACK, cpu().gpr[RSP]);

    reset32();
    common_emit(M32_CODE, &[0xe8, 0x00, 0x00, 0x00, 0x00]);
    rc = step_at(M32_CODE);
    eu!("call32.rc", STEP_OK, rc);
    eu!("call32.rip", M32_CODE + 5, cpu().rip);
    eu!("call32.esp", M32_STACK - 4, cpu().gpr[RSP]);
    eu!("call32.ret", M32_CODE + 5, ld(M32_STACK - 4, 4));
    common_emit(M32_CODE + 5, &[ 0xc3]);
    rc = interp();
    eu!("ret32.rip", M32_CODE + 5, cpu().rip);
    eu!("ret32.esp", M32_STACK, cpu().gpr[RSP]);

    reset32();
    cpu().rflags |= CF | ZF;
    common_emit(M32_CODE, &[0x9c]);
    rc = step_at(M32_CODE);
    eu!("pushfd.esp", M32_STACK - 4, cpu().gpr[RSP]);
    ef!("pushfd.cf_in_slot", 1, ld(M32_STACK - 4, 4) & CF);
    cpu().rflags &= !(((CF | ZF)) as u64);
    common_emit(M32_CODE, &[0x9d]);
    rc = step_at(M32_CODE);
    eu!("popfd.esp", M32_STACK, cpu().gpr[RSP]);
    ef!("popfd.cf", 1, cf());
    ef!("popfd.zf", 1, zf());

    reset32();
    cpu().gpr[RBP] = M32_STACK - 0x40;
    st(M32_STACK - 0x40, 4, 0xcafe0000);
    common_emit(M32_CODE, &[0xc9]);
    rc = step_at(M32_CODE);
    eu!("leave32.esp", M32_STACK - 0x3c, cpu().gpr[RSP]);
    eu!("leave32.ebp", 0xcafe0000, cpu().gpr[RBP]);

    reset32();
    cpu().gpr[RAX] = 0xa0000000;
    cpu().gpr[RCX] = 0xc1000000;
    cpu().gpr[RDX] = 0xd2000000;
    cpu().gpr[RBX] = 0xb3000000;
    cpu().gpr[RBP] = 0x55000000;
    cpu().gpr[RSI] = 0x66000000;
    cpu().gpr[RDI] = 0x77000000;
    common_emit(M32_CODE, &[0x60]);
    rc = step_at(M32_CODE);
    eu!("pusha.rc", STEP_OK, rc);
    eu!("pusha.esp", M32_STACK - 32, cpu().gpr[RSP]);
    eu!("pusha.edi", 0x77000000, ld(M32_STACK - 32, 4));
    eu!("pusha.esi", 0x66000000, ld(M32_STACK - 28, 4));
    eu!("pusha.ebp", 0x55000000, ld(M32_STACK - 24, 4));
    eu!("pusha.esp_slot", M32_STACK, ld(M32_STACK - 20, 4));
    eu!("pusha.ebx", 0xb3000000, ld(M32_STACK - 16, 4));
    eu!("pusha.edx", 0xd2000000, ld(M32_STACK - 12, 4));
    eu!("pusha.ecx", 0xc1000000, ld(M32_STACK - 8, 4));
    eu!("pusha.eax", 0xa0000000, ld(M32_STACK - 4, 4));

    cpu().gpr[RAX] = 0;
    cpu().gpr[RCX] = 0;
    cpu().gpr[RDX] = 0;
    cpu().gpr[RBX] = 0;
    cpu().gpr[RBP] = 0;
    cpu().gpr[RSI] = 0;
    cpu().gpr[RDI] = 0;
    st(M32_STACK - 20, 4, 0xdeadbeef);
    common_emit(M32_CODE, &[0x61]);
    rc = step_at(M32_CODE);
    eu!("popa.rc", STEP_OK, rc);
    eu!("popa.eax", 0xa0000000, cpu().gpr[RAX]);
    eu!("popa.ecx", 0xc1000000, cpu().gpr[RCX]);
    eu!("popa.edx", 0xd2000000, cpu().gpr[RDX]);
    eu!("popa.ebx", 0xb3000000, cpu().gpr[RBX]);
    eu!("popa.ebp", 0x55000000, cpu().gpr[RBP]);
    eu!("popa.esi", 0x66000000, cpu().gpr[RSI]);
    eu!("popa.edi", 0x77000000, cpu().gpr[RDI]);
    eu!("popa.esp_discarded", M32_STACK, cpu().gpr[RSP]);

    run_bcd_cases();

    reset32();
    cpu().gpr[RAX] = 0x0044;
    common_emit(M32_CODE, &[0xd4, 0x00]);
    
    rc = step_at(M32_CODE);
    eu!("aam0.fatal", STEP_FATAL, rc);

    reset32();
    cpu().gpr[RBP] = M32_DATA;
    st(M32_DATA + 8, 4, 0xfffffff0);
    st(M32_DATA + 12, 4, 0x00000010);
    cpu().gpr[RAX] = 0;
    common_emit(M32_CODE, &[0x62, 0x45, 0x08]);
    rc = step_at(M32_CODE);
    eu!("bound.in_range_rc", STEP_OK, rc);
    eu!("bound.in_range_rip", M32_CODE + 3, cpu().rip);

    cpu().gpr[RAX] = 0x20;
    
    rc = step_at(M32_CODE);
    eu!("bound.above_fatal", STEP_FATAL, rc);

    reset32();
    cpu().gpr[RBP] = M32_DATA;
    cpu().gpr[RAX] = 0xffffffe0;
    
    rc = step_at(M32_CODE);
    eu!("bound.below_fatal", STEP_FATAL, rc);

    reset32();
    common_emit(M32_CODE, &[0xce]);
    rc = step_at(M32_CODE);
    eu!("into.of0_rc", STEP_OK, rc);
    eu!("into.of0_rip", M32_CODE + 1, cpu().rip);

    reset32();
    cpu().rflags |= OF;
    
    rc = step_at(M32_CODE);
    eu!("into.of1_fatal", STEP_FATAL, rc);

    reset32();
    cpu().seg_sel[SREG_DS] = 0x2b;
    common_emit(M32_CODE, &[0x1e]);
    rc = step_at(M32_CODE);
    eu!("pushds.rc", STEP_OK, rc);
    eu!("pushds.esp", M32_STACK - 4, cpu().gpr[RSP]);
    eu!("pushds.slot", 0x2b, ld(M32_STACK - 4, 4));
    cpu().seg_sel[SREG_DS] = 0;
    common_emit(M32_CODE, &[0x1f]);
    rc = step_at(M32_CODE);
    eu!("popds.sel", 0x2b, cpu().seg_sel[SREG_DS]);
    eu!("popds.esp", M32_STACK, cpu().gpr[RSP]);

    ocerz::syscall::ldt_install(0x27, 0x7ffe0000, 0xfffff, 0xf3, 1, 0, 1);
    reset32();
    cpu().gpr[RAX] = 0x27;
    common_emit(M32_CODE, &[0x8e, 0xe0]);
    rc = step_at(M32_CODE);
    eu!("movfs.rc", STEP_OK, rc);
    eu!("movfs.sel", 0x27, cpu().seg_sel[SREG_FS]);
    eu!("movfs.fs_base", 0x7ffe0000, cpu().fs_base);

    reset32();
    cpu().gpr[RBP] = M32_DATA;
    st(M32_DATA + 8, 4, 0x11223344);
    st(M32_DATA + 12, 2, 0x0033);
    cpu().gpr[RAX] = 0xffffffffffffffff;
    common_emit(M32_CODE, &[0xc4, 0x45, 0x08]);
    rc = step_at(M32_CODE);
    eu!("les.rc", STEP_OK, rc);
    eu!("les.eax", 0x11223344, cpu().gpr[RAX]);
    eu!("les.es", 0x0033, cpu().seg_sel[SREG_ES]);

    reset32();
    cpu().gpr[RBP] = M32_DATA;
    common_emit(M32_CODE, &[0xc5, 0x45, 0x08]);
    rc = step_at(M32_CODE);
    eu!("lds.eax", 0x11223344, cpu().gpr[RAX]);
    eu!("lds.ds", 0x0033, cpu().seg_sel[SREG_DS]);

    reset32();
    cpu().fs_base = M32_DATA;
    st(M32_DATA + 0x18, 4, 0x5eb00000);
    cpu().gpr[RAX] = 0;
    common_emit(M32_CODE, &[0x64, 0xa1, 0x18, 0x00, 0x00, 0x00]);
    rc = step_at(M32_CODE);
    eu!("teb.rc", STEP_OK, rc);
    eu!("teb.rip", M32_CODE + 6, cpu().rip);
    eu!("teb.eax", 0x5eb00000, cpu().gpr[RAX]);

    reset32();
    st(M32_DATA + 0x20, 4, 0xabcd1234);
    common_emit(M32_CODE, &[0x8b, 0x05, 0x20, 0x00, 0x50, 0x00]);
    rc = step_at(M32_CODE);
    eu!("abs.rc", STEP_OK, rc);
    eu!("abs.eax", 0xabcd1234, cpu().gpr[RAX]);

    reset32();
    cpu().fs_base = M32_DATA;
    st(M32_DATA + 0x1234, 4, 0x0f0f0f0f);
    cpu().gpr[RBX] = 0xdead1234;
    common_emit(M32_CODE, &[0x64, 0x67, 0x8b, 0x07]);
    rc = step_at(M32_CODE);
    eu!("addr16.rc", STEP_OK, rc);
    eu!("addr16.rip", M32_CODE + 4, cpu().rip);
    eu!("addr16.eax", 0x0f0f0f0f, cpu().gpr[RAX]);

    reset32();
    cpu().gpr[RAX] = 0xdead4000;
    common_emit(M32_CODE, &[0x66, 0xff, 0xe0]);
    rc = step_at(M32_CODE);
    eu!("jmp16.rc", STEP_OK, rc);
    eu!("jmp16.rip", 0x4000, cpu().rip);

    reset32();
    cpu().gpr[RSP] = 0;
    cpu().gpr[RAX] = 0x1234abcd;
    common_emit(M32_CODE, &[0x50]);
    rc = step_at(M32_CODE);
    eu!("espwrap.rc", STEP_OK, rc);
    eu!("espwrap.esp", 0xfffffffc, cpu().gpr[RSP]);
    eu!("espwrap.slot", 0x1234abcd, ld(0xfffffffc, 4));

    common_emit(M32_CODE, &[0x5b]);
    rc = step_at(M32_CODE);
    eu!("espwrap.pop_ebx", 0x1234abcd, cpu().gpr[RBX]);
    eu!("espwrap.pop_esp", 0, cpu().gpr[RSP]);

    reset32();
    common_emit(0xffffffff, &[ 0x90]);
    rc = step_at(0xffffffff);
    eu!("eipwrap.rc", STEP_OK, rc);
    eu!("eipwrap.rip", 0, cpu().rip);

    reset32();
    common_emit(M32_CODE, &[0xea, 0x10, 0x00, 0x30, 0x00, 0x33, 0x00]);
    rc = step_at(M32_CODE);
    eu!("ljmp.rc", STEP_OK, rc);
    eu!("ljmp.mode32", 0, cpu().mode32);
    eu!("ljmp.rip", M64_CODE + 0x10, cpu().rip);
    eu!("ljmp.cs", CS64, cpu().cs_sel);

    reset32();
    common_emit(M32_CODE, &[0x9a, 0x20, 0x00, 0x40, 0x00, 0x0f, 0x00]);
    rc = step_at(M32_CODE);
    eu!("lcall.rc", STEP_OK, rc);
    eu!("lcall.mode32", 1, cpu().mode32);
    eu!("lcall.rip", M32_CODE + 0x20, cpu().rip);
    eu!("lcall.esp", M32_STACK - 8, cpu().gpr[RSP]);
    eu!("lcall.saved_cs", CS32, ld(M32_STACK - 4, 4));
    eu!("lcall.retaddr", M32_CODE + 7, ld(M32_STACK - 8, 4));

    common_emit(M32_CODE + 0x20, &[ 0xca, 0x08, 0x00]);
    rc = interp();
    eu!("lretf.rc", STEP_OK, rc);
    eu!("lretf.mode32", 1, cpu().mode32);
    eu!("lretf.rip", M32_CODE + 7, cpu().rip);
    eu!("lretf.esp", M32_STACK + 8, cpu().gpr[RSP]);

    reset64();
    common_emit(M64_CODE, &[ 0x40, 0x90]);
    rc = step_at(M64_CODE);
    eu!("long.rex_nop_rc", STEP_OK, rc);
    eu!("long.rex_nop_len", M64_CODE + 2, cpu().rip);

    reset64();
    cpu().gpr[RSP] = M32_STACK;
    cpu().gpr[RAX] = 0x1122334455667788;
    common_emit(M64_CODE, &[ 0x50]);
    rc = step_at(M64_CODE);
    eu!("long.push_rsp", M32_STACK - 8, cpu().gpr[RSP]);
    eu!("long.push_slot", 0x1122334455667788, ld(M32_STACK - 8, 8));

    reset64();
    common_emit(M64_CODE, &[ 0x60]);
    
    rc = step_at(M64_CODE);
    eu!("long.pusha_undefined", STEP_FATAL, rc);

    }
