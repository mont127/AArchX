//! The wine-free proof that the WoW64 mode switch works.
//!
//! wine-11.8 picks its WoW64 CPU backend from the NATIVE machine: ARM64 selects xtajit.dll, anything else selects
//! wow64cpu.dll.  Under ocerz wine is an x86_64 Mach-O, so wine believes the native machine is AMD64 and loads its own
//! wow64cpu - the backend written for a CPU that has hardware compatibility mode.  There is no BTCpuSimulate contract for
//! an emulator to implement; wow64cpu's BTCpuSimulate is a dozen x86_64 instructions and ocerz's entire obligation is to
//! execute them correctly.  So what is tested here is not an interface, it is four exact instruction encodings and the
//! register invariants around them.
//!
//! Every encoding below was produced by clang's own assembler and cross-checked against capstone 5.0.7 as a black-box
//! disassembler oracle in both modes.  The pair that matters most is `ff 2d disp32`: a ModRM with mod=00 rm=101, which
//! means RIP-relative in long mode and ABSOLUTE disp32 in 32-bit mode - the one encoding whose meaning inverts between
//! the two modes - and it is exactly what wine's 32->64 thunk uses for every WoW64 syscall, because wine fills the thunk
//! with an absolute address.  A decoder that got this backwards would send every 32-bit syscall to a wild address.
//!
//! wow64cpu keeps r12 (TEB), r13 (the WOW64 context) and r14 (the 64-bit stack) live across the whole 32-bit run.  32-bit
//! code cannot name r8..r15 at all - there is no REX prefix outside long mode, and 0x40..0x4f are INC/DEC there - so the
//! invariant asserted is the strong one: the ENTIRE high half of the register file is untouched from mode entry to mode
//! exit.  One section runs a stretch of 32-bit code that would write r8 if a single byte were decoded under 64-bit rules
//! (41 50 is "push r8" in long mode and "inc ecx; push eax" in i386 mode) and then checks all eight.
//!
//! The LDT descriptor 0x00cffb000000ffff is the canonical flat 32-bit user code descriptor: base 0, limit 0xfffff with
//! G=1 (so 4 GB), type 0xfb = present | DPL 3 | code | readable | accessed, D/B=1 and L=0.  wine installs its WoW64 CS
//! through i386_set_ldt; its LDT_SIZE is 8192 and the entry typically lands at index 32, which is selector
//! (32 << 3) | TI | RPL = 0x107.

mod common;

use ocerz::cpu::{CF, R8, R12, R13, R14, RAX, RBP, RCX, RDI, RDX, RSI, RSP, cpu_reset};
use ocerz::decode::{OP_JMPF, OPK_MEM, SREG_CS, SREG_SS, X86Insn, decode, decode_mode};
use ocerz::interp::{STEP_OK, interp_step};
use ocerz::interp_common::ea;
use ocerz::mem::{ld, ocerz_st};
use ocerz::syscall::{ldt_base, ldt_installed, ldt_is_big, ldt_is_long, ocerz_handle_syscall, ocerz_signal_deliver};
use ocerz::vm::Vm;

const THUNK32: u64 = 0x1000;
const M64_CODE: u64 = 0x10_0000;
const M32_CODE: u64 = 0x20_0000;
const FARPTR64: u64 = 0x30_0000;
const STACK32: u64 = 0x38_0000;
const STACK64: u64 = 0x40_0000;
const ARENA_END: u64 = 0x60_0000;

const CS32_SEL: u64 = 0x107;
const CS64_SEL: u64 = 0x2b;
const DS64_SEL: u64 = 0x23;
const FLAT32_CODE_DESC: u64 = 0x00cf_fb00_0000_ffff;

const SC_MACHDEP_SET_LDT: u64 = 0x0300_0005;
const SC_BSD_SIGACTION: u64 = 0x0200_002e;
const SC_BSD_SIGRETURN: u64 = 0x0200_00b8;
const REG_NONE: u8 = 0xff;

const HIGH_SEED: [u64; 8] = [
    0x8888_8888_8888_8888,
    0x9999_9999_9999_9999,
    0xaaaa_aaaa_aaaa_aaaa,
    0xbbbb_bbbb_bbbb_bbbb,
    0x0000_7ffe_0000_1000,
    0x0000_7ffe_0000_2000,
    STACK64,
    0xffff_ffff_ffff_ffff,
];

macro_rules! eq {
    ($name:expr, $want:expr, $got:expr) => {
        assert_eq!(($got) as u64, ($want) as u64, "{}", $name)
    };
}

struct T(Box<Vm>);

impl T {
    fn gpr(&mut self, r: u32) -> &mut u64 {
        &mut self.0.cpu.gpr[r as usize]
    }

    fn seed_high(&mut self) {
        for (i, &v) in HIGH_SEED.iter().enumerate() {
            *self.gpr(R8 + i as u32) = v;
        }
    }

    fn check_high(&mut self, tag: &str) {
        for (i, &v) in HIGH_SEED.iter().enumerate() {
            assert_eq!(*self.gpr(R8 + i as u32), v, "{tag}.r{}", 8 + i);
        }
    }

    fn reset64(&mut self) {
        // SAFETY: the VM's cpu.
        unsafe { cpu_reset(&mut self.0.cpu) };
        *self.gpr(RSP) = STACK64;
        *self.gpr(RBP) = STACK64;
    }

    fn step(&mut self) -> u64 {
        let vm: *mut Vm = &mut *self.0;
        // SAFETY: an initialized VM and its cpu.
        unsafe { interp_step(vm, &raw mut (*vm).cpu) as u64 }
    }

    fn step_at(&mut self, rip: u64) -> u64 {
        self.0.cpu.rip = rip;
        self.step()
    }

    fn syscall(&mut self) {
        let vm: *mut Vm = &mut *self.0;
        // SAFETY: an initialized VM and its cpu.
        unsafe { ocerz_handle_syscall(vm, &raw mut (*vm).cpu) };
    }

    fn call(&mut self, num: u64, rdi: u64, rsi: u64, rdx: u64) {
        *self.gpr(RAX) = num;
        *self.gpr(RDI) = rdi;
        *self.gpr(RSI) = rsi;
        *self.gpr(RDX) = rdx;
        self.syscall();
    }

    fn set_ldt(&mut self, index: i32, desc: u64) -> u64 {
        ocerz_st(FARPTR64 + 0x100, 8, desc);
        self.reset64();
        self.call(SC_MACHDEP_SET_LDT, i64::from(index) as u64, FARPTR64 + 0x100, 1);
        *self.gpr(RAX)
    }

    fn ldt_failed(&self) -> u64 {
        u64::from(self.0.cpu.rflags & CF != 0)
    }

    fn deliver(&mut self, addr: u64, code: i32, err: u32) -> u64 {
        // SAFETY: the VM's cpu.
        unsafe { ocerz_signal_deliver(&mut self.0.cpu, libc::SIGSEGV, addr, code, err) as u64 }
    }

    /// An iretq frame to 32-bit code, run from `at` in long mode.
    fn iretq_to(&mut self, at: u64, rip32: u64) -> u64 {
        for (i, v) in [rip32, CS32_SEL, 0x202, STACK32, DS64_SEL].into_iter().enumerate() {
            ocerz_st(STACK64 + 8 * i as u64, 8, v);
        }
        common::put_guest(at, &[0x48, 0xcf]);
        self.step_at(at)
    }
}

#[test]
fn mode_switches() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    assert_eq!(ocerz::mem::mem_init(0, 0x9_0000_0000), ocerz::types::OK, "mem_init");
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    assert_eq!(ocerz::mem::map_fixed(0, ARENA_END, rw), ocerz::types::OK, "map_fixed");
    let mut t = T(common::new_vm());
    t.0.jit_enabled = 0;
    let ok = STEP_OK;

    eq!("pre.ldt_installed", 0, ldt_installed());
    // sigaction(SIGSEGV, {handler, tramp, mask, flags})
    let act = FARPTR64 + 0x200;
    ocerz_st(act, 8, M64_CODE + 0x800);
    ocerz_st(act + 8, 8, M64_CODE + 0x900);
    ocerz_st(act + 16, 4, 0);
    ocerz_st(act + 20, 4, 0);
    t.reset64();
    t.call(SC_BSD_SIGACTION, libc::SIGSEGV as u64, act, 0);

    t.reset64();
    *t.gpr(RSP) = STACK32;
    t.0.cpu.mxcsr = 0x1fa0;
    t.0.cpu.xmm.0[0].lo = 0x0011_2233_4455_6677;
    t.0.cpu.xmm.0[0].hi = 0x8899_aabb_ccdd_eeff;
    t.0.cpu.rip = M64_CODE + 0x30;
    eq!("plain.delivered", 1, t.deliver(0xdead_0000, 1, 4));
    let uc = *t.gpr(R8);
    let mc = ld(uc + 48, 8);
    eq!("plain.uc_mcsize", 1032, ld(uc + 40, 8));
    eq!("plain.cs", 0x2b, ld(mc + 160, 8));
    eq!("plain.rip", M64_CODE + 0x30, ld(mc + 144, 8));
    eq!("plain.mxcsr_at_216", 0x1fa0, ld(mc + 216, 4));
    eq!("plain.xmm0_lo_at_352", 0x0011_2233_4455_6677u64, ld(mc + 352, 8));
    eq!("plain.mode32", 0, t.0.cpu.mode32);
    eq!("plain.tramp", M64_CODE + 0x900, t.0.cpu.rip);
    t.0.cpu.mxcsr = 0;
    t.0.cpu.xmm.0[0].lo = 0;
    *t.gpr(RAX) = SC_BSD_SIGRETURN;
    *t.gpr(RDI) = uc;
    t.syscall();
    eq!("plain.ret_rip", M64_CODE + 0x30, t.0.cpu.rip);
    eq!("plain.ret_mxcsr", 0x1fa0, t.0.cpu.mxcsr);
    eq!("plain.ret_xmm0", 0x0011_2233_4455_6677u64, t.0.cpu.xmm.0[0].lo);
    eq!("plain.ret_cs", 0x2b, t.0.cpu.cs_sel);
    eq!("plain.ret_mode32", 0, t.0.cpu.mode32);

    eq!("ldt.set32.ret", 32, t.set_ldt(32, FLAT32_CODE_DESC));
    eq!("ldt.set32.ok", 0, t.ldt_failed());
    eq!("ldt.installed", 1, ldt_installed());
    eq!("ldt.sel_arith", CS32_SEL, (32u32 << 3) | 4 | 3);
    eq!("ldt.is_big", 1, ldt_is_big(CS32_SEL as u32));
    eq!("ldt.is_long", 0, ldt_is_long(CS32_SEL as u32));
    eq!("ldt.base", 0, ldt_base(CS32_SEL as u32));
    eq!("ldt.set0.ret", 0, t.set_ldt(0, FLAT32_CODE_DESC));
    eq!("ldt.set0.ok", 0, t.ldt_failed());
    eq!("ldt.idx0_is_big", 1, ldt_is_big(0x07));
    eq!("ldt.sel0_rejected", 0, ldt_is_big(0));
    eq!("ldt.set8191.ret", 8191, t.set_ldt(8191, FLAT32_CODE_DESC));
    eq!("ldt.set8191.ok", 0, t.ldt_failed());
    eq!("ldt.idx8191_is_big", 1, ldt_is_big(0xffff));
    t.set_ldt(8192, FLAT32_CODE_DESC);
    eq!("ldt.set8192_rejected", 1, t.ldt_failed());

    t.reset64();
    t.seed_high();
    eq!("iretq.rc", ok, t.iretq_to(M64_CODE, M32_CODE));
    eq!("iretq.mode32", 1, t.0.cpu.mode32);
    eq!("iretq.cs_sel", CS32_SEL, t.0.cpu.cs_sel);
    eq!("iretq.seg_cs", CS32_SEL, t.0.cpu.seg_sel[SREG_CS as usize]);
    eq!("iretq.rip", M32_CODE, t.0.cpu.rip);
    eq!("iretq.rsp", STACK32, *t.gpr(RSP));
    eq!("iretq.rflags", 0x202, t.0.cpu.rflags);
    eq!("iretq.seg_ss", DS64_SEL, t.0.cpu.seg_sel[SREG_SS as usize]);
    t.check_high("iretq");

    *t.gpr(RAX) = 0x41;
    common::put_guest(M32_CODE, &[0x40, 0x90]);
    eq!("iretq.next_rc", ok, t.step());
    eq!("iretq.next_eax", 0x42, *t.gpr(RAX));
    eq!("iretq.next_rip", M32_CODE + 1, t.0.cpu.rip);

    t.reset64();
    t.seed_high();
    ocerz_st(FARPTR64, 4, M32_CODE + 0x40);
    ocerz_st(FARPTR64 + 4, 2, CS32_SEL);
    *t.gpr(R14) = FARPTR64;
    common::put_guest(M64_CODE + 0x10, &[0x41, 0xff, 0x2e]);
    eq!("ljmp.rc", ok, t.step_at(M64_CODE + 0x10));
    eq!("ljmp.mode32", 1, t.0.cpu.mode32);
    eq!("ljmp.cs_sel", CS32_SEL, t.0.cpu.cs_sel);
    eq!("ljmp.rip", M32_CODE + 0x40, t.0.cpu.rip);
    eq!("ljmp.r14", FARPTR64, *t.gpr(R14));
    eq!("ljmp.r12", HIGH_SEED[4], *t.gpr(R12));
    eq!("ljmp.r13", HIGH_SEED[5], *t.gpr(R13));

    let bytes = [0xff, 0x2d, 0x00, 0x10, 0x00, 0x00];
    let insn = |mode32| {
        // SAFETY: a record of integers, valid zeroed; 6 readable bytes.
        unsafe {
            let mut i: X86Insn = core::mem::zeroed();
            let rc = decode_mode(bytes.as_ptr(), bytes.len(), M32_CODE + 0x80, &mut i, mode32);
            assert_eq!(rc, ocerz::types::OK, "decode");
            i
        }
    };
    let (i32_, i64_) = (insn(1), insn(0));
    eq!("inv.dec32.op", OP_JMPF, i32_.op);
    eq!("inv.dec32.len", 6, i32_.len);
    eq!("inv.dec32.opsize", 4, i32_.opsize);
    eq!("inv.dec32.kind", OPK_MEM, i32_.ops[0].kind);
    eq!("inv.dec32.riprel", 0, i32_.ops[0].riprel);
    eq!("inv.dec32.base", REG_NONE, i32_.ops[0].base);
    eq!("inv.dec32.index", REG_NONE, i32_.ops[0].index);
    eq!("inv.dec32.disp", 0x1000, i32_.ops[0].disp);
    // SAFETY: the decoded instruction's own operand.
    eq!("inv.dec32.ea", THUNK32, unsafe { ea(&t.0.cpu, &i32_, &i32_.ops[0]) });
    eq!("inv.dec64.op", OP_JMPF, i64_.op);
    eq!("inv.dec64.len", 6, i64_.len);
    eq!("inv.dec64.riprel", 1, i64_.ops[0].riprel);
    // SAFETY: as above.
    eq!("inv.dec64.ea", M32_CODE + 0x80 + 6 + 0x1000, unsafe {
        ea(&t.0.cpu, &i64_, &i64_.ops[0])
    });
    // SAFETY: as above.
    unsafe {
        let mut ip: X86Insn = core::mem::zeroed();
        decode(bytes.as_ptr(), bytes.len(), M32_CODE + 0x80, &mut ip);
        eq!("inv.plain64.riprel", 1, ip.ops[0].riprel);
        eq!("inv.plain64.disp", i64_.ops[0].disp, ip.ops[0].disp);
    }

    eq!("inv.pre_mode32", 1, t.0.cpu.mode32);
    t.seed_high();
    *t.gpr(RSP) = STACK32;
    ocerz_st(THUNK32, 4, M64_CODE + 0x40);
    ocerz_st(THUNK32 + 4, 2, CS64_SEL);
    common::put_guest(M32_CODE + 0x80, &bytes);
    eq!("inv.exec.rc", ok, t.step_at(M32_CODE + 0x80));
    eq!("inv.exec.mode32", 0, t.0.cpu.mode32);
    eq!("inv.exec.cs_sel", CS64_SEL, t.0.cpu.cs_sel);
    eq!("inv.exec.rip", M64_CODE + 0x40, t.0.cpu.rip);
    t.check_high("inv.exec");

    common::put_guest(
        M64_CODE + 0x40,
        &[0x48, 0xb8, 0xf0, 0xde, 0xbc, 0x9a, 0x78, 0x56, 0x34, 0x12],
    );
    eq!("inv.movabs.rc", ok, t.step());
    eq!("inv.movabs.rax", 0x1234_5678_9abc_def0u64, *t.gpr(RAX));
    eq!("inv.movabs.rip", M64_CODE + 0x4a, t.0.cpu.rip);

    t.reset64();
    t.seed_high();
    eq!("trip.enter_rc", ok, t.iretq_to(M64_CODE + 0x20, M32_CODE + 0x100));
    eq!("trip.enter_mode32", 1, t.0.cpu.mode32);
    *t.gpr(RCX) = 0x10;
    *t.gpr(RAX) = 0xcafe_f00d;
    common::put_guest(M32_CODE + 0x100, &[0x41, 0x50, 0xff, 0x2d, 0x00, 0x10, 0x00, 0x00]);
    eq!("trip.inc_rc", ok, t.step());
    eq!("trip.inc_ecx", 0x11, *t.gpr(RCX));
    eq!("trip.inc_rip", M32_CODE + 0x101, t.0.cpu.rip);
    eq!("trip.push_rc", ok, t.step());
    eq!("trip.push_esp", STACK32 - 4, *t.gpr(RSP));
    eq!("trip.push_mem", 0xcafe_f00du64, ld(STACK32 - 4, 4));
    eq!("trip.exit_rc", ok, t.step());
    eq!("trip.exit_mode32", 0, t.0.cpu.mode32);
    eq!("trip.exit_cs", CS64_SEL, t.0.cpu.cs_sel);
    eq!("trip.exit_rip", M64_CODE + 0x40, t.0.cpu.rip);
    t.check_high("trip");

    t.reset64();
    t.seed_high();
    t.0.cpu.gs_base = 0x0000_7ffe_0000_3000;
    t.iretq_to(M64_CODE + 0x28, M32_CODE + 0x200);
    eq!("sig.enter_mode32", 1, t.0.cpu.mode32);
    t.0.cpu.mxcsr = 0x1fc0;
    t.0.cpu.xmm.0[3].lo = 0x1122_3344_5566_7788;
    eq!("sig.delivered", 1, t.deliver(0xbeef_0000, 2, 6));
    let uc = *t.gpr(R8);
    let mc = ld(uc + 48, 8);
    eq!("sig.uc_mcsize", 1064, ld(uc + 40, 8));
    eq!("sig.saved_cs", CS32_SEL, ld(mc + 160, 8));
    eq!("sig.saved_rip", M32_CODE + 0x200, ld(mc + 144, 8));
    eq!("sig.__ds", DS64_SEL, ld(mc + 184, 8));
    eq!("sig.__es", DS64_SEL, ld(mc + 192, 8));
    eq!("sig.__ss", DS64_SEL, ld(mc + 200, 8));
    eq!("sig.__gsbase", 0x0000_7ffe_0000_3000u64, ld(mc + 208, 8));
    eq!("sig.mxcsr_at_248", 0x1fc0, ld(mc + 248, 4));
    eq!("sig.xmm3_at_384", 0x1122_3344_5566_7788u64, ld(mc + 384 + 48, 8));
    eq!("sig.handler_mode32", 0, t.0.cpu.mode32);
    eq!("sig.handler_cs", CS64_SEL, t.0.cpu.cs_sel);
    eq!("sig.handler_rip", M64_CODE + 0x900, t.0.cpu.rip);
    t.0.cpu.mxcsr = 0;
    t.0.cpu.xmm.0[3].lo = 0;
    *t.gpr(RAX) = SC_BSD_SIGRETURN;
    *t.gpr(RDI) = uc;
    t.syscall();
    eq!("sig.ret_mode32", 1, t.0.cpu.mode32);
    eq!("sig.ret_cs", CS32_SEL, t.0.cpu.cs_sel);
    eq!("sig.ret_rip", M32_CODE + 0x200, t.0.cpu.rip);
    eq!("sig.ret_rsp", STACK32, *t.gpr(RSP));
    eq!("sig.ret_mxcsr", 0x1fc0, t.0.cpu.mxcsr);
    eq!("sig.ret_xmm3", 0x1122_3344_5566_7788u64, t.0.cpu.xmm.0[3].lo);
    t.check_high("sig.ret");
}
