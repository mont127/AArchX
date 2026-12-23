//! Differential JIT-vs-interpreter test for i386 (32-bit) blocks.
//!
//! Every case is one straight-line 32-bit fragment ending in `jmp DONE`, run TWICE from bit-identical starting state: once
//! instruction-by-instruction through the interpreter, and once through the JIT, which compiles the whole fragment into one
//! arm64 block and runs it.  Then the entire architectural state the fragment could have touched - all sixteen GPRs
//! including their high halves, the materialized RFLAGS, EIP, the guest mode, the xmm registers and every byte of the
//! data, stack and 4 GB-boundary windows - is compared.  A disagreement is a codegen bug; the interpreter is the oracle.
//!
//! The cases are the five places where 32-bit mode is a DIFFERENT machine:
//!
//!   1. the effective address wraps at 4 GB.  A page is mapped at 0x100500000 holding a sentinel, so an address computed
//!      64-bit-wide reads or writes a real, mapped, WRONG location instead of faulting.
//!   2. the stack slot is 4 bytes and ESP wraps at 32 bits (the ESP=0 case pushes across the 4 GB boundary and pops back).
//!   3. ESP itself may arrive with a dirty high half, and every stack access must ignore it.
//!   4. the return address a CALL pushes is EIP, so it wraps: the call planted at 0xfffffffb ends exactly at 2^32.
//!   5. a 32-bit write to a register zero-extends into the 64-bit slot - every GPR starts with a nonzero high half.
//!
//! The memory-source ADC/SBB chain, register double shifts with an immediate count, a div with edx not zero and the single
//! string instructions also check that no instruction calls the interpreter.  The one-bit right shifts pin OF to a Rosetta
//! run.  The last group is the opcodes the JIT refuses to compile (PUSHA/POPA, the BCD adjusts, SALC, XCHG, BTS), which
//! must still run through the interpreter callout and leave the same state.

mod common;

use ocerz::cpu::{OF, RAX, RBP, RBX, RDI, RSI, RSP};
use ocerz::decode::SREG_CS;
use ocerz::interp::{STEP_OK, interp_step};
use ocerz::jit::{jit_blocks, jit_invalidate_all};
use ocerz::mem::g2h;
use ocerz::vm::Vm;

const M32_CODE: u64 = 0x40_0000;
const DONE: u64 = 0x40_4000;
const M32_DATA: u64 = 0x50_0000;
const M32_STACK: u64 = 0x50_8000;
const ALIAS: u64 = 0x1_0050_0000;
const WRAP_PAGE: u64 = 0xffff_f000;
const CS32: u16 = 0x0f;
const DATA_WIN: usize = 0x1000;
const NAMES: [&str; 16] = [
    "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15",
];

#[derive(PartialEq)]
struct Snapshot {
    gpr: [u64; 16],
    rip: u64,
    rflags: u64,
    mode32: u8,
    xmm: [(u64, u64); 4],
    data: Vec<u8>,
    stack: Vec<u8>,
    wrap: Vec<u8>,
}

fn guest(at: u64, len: usize) -> &'static mut [u8] {
    // SAFETY: a mapped guest window, one test thread, each use a short borrow.
    unsafe { core::slice::from_raw_parts_mut(g2h(at).cast::<u8>(), len) }
}

struct T {
    vm: Box<Vm>,
    wrapcode: Option<[u8; 5]>,
    skip_flags: bool,
    fails: Vec<String>,
}

impl T {
    fn load_start_state(&mut self, esp: u64) {
        // SAFETY: the VM's cpu.
        unsafe { ocerz::cpu::cpu_reset(&mut self.vm.cpu) };
        let c = &mut self.vm.cpu;
        for i in 0..16 {
            c.gpr[i] = (0xdead_0000u64 << 32) | (0x1111_1111 * (i as u64 + 1));
        }
        c.gpr[RSP as usize] = esp;
        c.gpr[RBP as usize] = M32_STACK - 0x40;
        c.gpr[RBX as usize] = M32_DATA;
        c.gpr[RSI as usize] = 0x10;
        c.gpr[RDI as usize] = 4;
        c.rflags = 0x202;
        c.mode32 = 1;
        c.cs_sel = CS32;
        c.seg_sel[SREG_CS as usize] = CS32;
        c.xmm.0[0] = ocerz::types::Vec128 {
            lo: 0x5a5a_5a5a_5a5a_5a5a,
            hi: 0x5a5a_5a5a_5a5a_5a5a,
        };
        c.xmm.0[1] = ocerz::types::Vec128 {
            lo: 0xa5a5_a5a5_a5a5_a5a5,
            hi: 0xa5a5_a5a5_a5a5_a5a5,
        };
    }

    fn seed_memory(&self) {
        for (i, b) in guest(M32_DATA, DATA_WIN).iter_mut().enumerate() {
            *b = (0x40 + i * 7) as u8;
        }
        for (i, b) in guest(M32_STACK - 0x100, 0x200).iter_mut().enumerate() {
            *b = (0x80 + i) as u8;
        }
        guest(ALIAS, 0x1000).fill(0xee);
        guest(WRAP_PAGE, 0x2000).fill(0xcc);
        if let Some(w) = self.wrapcode {
            guest(0xffff_fffb, 5).copy_from_slice(&w);
        }
    }

    fn snap(&mut self) -> Snapshot {
        // SAFETY: the VM's cpu.
        unsafe { ocerz::flags::ocerz_flags_materialize(&mut self.vm.cpu) };
        let c = &self.vm.cpu;
        Snapshot {
            gpr: c.gpr,
            rip: c.rip,
            rflags: c.rflags,
            mode32: c.mode32,
            xmm: core::array::from_fn(|i| (c.xmm.0[i].lo, c.xmm.0[i].hi)),
            data: guest(M32_DATA, DATA_WIN).to_vec(),
            stack: guest(M32_STACK - 0x100, 0x200).to_vec(),
            wrap: guest(0xffff_ffe0, 0x20).to_vec(),
        }
    }

    fn compare(&mut self, name: &str, a: &Snapshot, b: &Snapshot) -> bool {
        let before = self.fails.len();
        let mut fail = |s: String| self.fails.push(format!("{name}: {s}"));
        for i in 0..16 {
            if a.gpr[i] != b.gpr[i] {
                fail(format!("{} interp={:#x} jit={:#x}", NAMES[i], a.gpr[i], b.gpr[i]));
            }
        }
        if a.rip != b.rip {
            fail(format!("eip interp={:#x} jit={:#x}", a.rip, b.rip));
        }
        if !self.skip_flags && a.rflags != b.rflags {
            fail(format!("rflags interp={:#x} jit={:#x}", a.rflags, b.rflags));
        }
        if a.mode32 != b.mode32 {
            fail(format!("mode32 interp={} jit={}", a.mode32, b.mode32));
        }
        if a.xmm != b.xmm {
            fail("xmm differs".into());
        }
        if let Some(i) = (0..DATA_WIN).find(|&i| a.data[i] != b.data[i]) {
            fail(format!("data[{i:#x}] interp={:#x} jit={:#x}", a.data[i], b.data[i]));
        }
        if a.stack != b.stack {
            fail("stack window differs".into());
        }
        if a.wrap != b.wrap {
            fail("4G-boundary window differs".into());
        }
        self.fails.len() == before
    }

    /// Runs from `at` until DONE, at most 64 steps.
    fn run(&mut self, at: u64, esp: u64, jit: bool) -> bool {
        self.seed_memory();
        self.load_start_state(esp);
        self.vm.cpu.rip = at;
        for _ in 0..64 {
            if self.vm.cpu.rip == DONE {
                return true;
            }
            let rc = if jit {
                common::step(&mut self.vm)
            } else {
                let vm: *mut Vm = &mut *self.vm;
                // SAFETY: an initialized VM and its cpu.
                unsafe { interp_step(vm, &raw mut (*vm).cpu) }
            };
            if rc != STEP_OK as i32 {
                return false;
            }
        }
        false
    }

    fn invalidate(&mut self) {
        // SAFETY: the VM's JIT.
        unsafe { jit_invalidate_all(&mut *self.vm) };
    }

    fn plant(at: u64, code: &[u8]) {
        common::put_guest(at, code);
        common::put_rel32(at + code.len() as u64, 0xe9, DONE);
    }

    /// Both engines from the same state: the number of instructions the JIT run interpreted.
    fn case(&mut self, name: &str, at: u64, esp: u64, code: &[u8]) -> u64 {
        Self::plant(at, code);
        self.invalidate();
        if !self.run(at, esp, false) {
            self.fails.push(format!(
                "{name}: interpreter did not reach DONE (eip={:#x})",
                self.vm.cpu.rip
            ));
            return 0;
        }
        let si = self.snap();
        // SAFETY: the VM's JIT.
        let before = unsafe { jit_blocks(self.vm.jit) };
        let interpreted = self.vm.insn_count;
        if !self.run(at, esp, true) {
            self.fails
                .push(format!("{name}: jit did not reach DONE (eip={:#x})", self.vm.cpu.rip));
            return 0;
        }
        let sj = self.snap();
        // SAFETY: the VM's JIT.
        if unsafe { jit_blocks(self.vm.jit) } == before {
            self.fails.push(format!("{name}: no block was compiled"));
            return 0;
        }
        self.compare(name, &si, &sj);
        self.vm.insn_count - interpreted
    }

    fn compiled(&mut self, name: &str, code: &[u8]) {
        if self.case(name, M32_CODE, M32_STACK, code) != 0 {
            self.fails.push(format!("{name} called the interpreter"));
        }
    }
}

#[test]
fn jit_matches_the_interpreter() {
    let _serial = common::serial();
    common::require_no_arm_exec();
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    assert_eq!(ocerz::mem::mem_init(0x10000, 0x9_0000_0000), ocerz::types::OK);
    for (at, len) in [(M32_CODE, 0x200000), (ALIAS, 0x1000), (WRAP_PAGE, 0x2000)] {
        assert_eq!(ocerz::mem::map_fixed(at, len, rw), ocerz::types::OK, "map {at:#x}");
    }
    let mut vm = common::new_vm();
    // SAFETY: an initialized VM.
    unsafe { ocerz::vm::vm_install_handlers(&mut *vm) };
    assert!(!vm.jit.is_null(), "jit unavailable");
    ocerz::syscall::ldt_install(CS32.into(), 0, 0xfffff, 0xfb, 1, 0, 1);
    guest(DONE, 1)[0] = 0xf4;
    let mut t = T {
        vm,
        wrapcode: None,
        skip_flags: false,
        fails: Vec::new(),
    };

    t.compiled(
        "memory-source carry chain: add eax,[esp+24]; adc ecx,[esp+28]; sbb edx,[ebx+1]",
        &[
            0xb8, 0xff, 0xff, 0xff, 0xff, 0x03, 0x44, 0x24, 0x18, 0x13, 0x4c, 0x24, 0x1c, 0x1b, 0x53, 0x01,
        ],
    );

    // (name, code, OF as Rosetta leaves it)
    let shifts: [(&str, [u8; 4], Option<bool>); 5] = [
        ("shrd ecx,edx,16", [0x0f, 0xac, 0xd1, 16], None),
        ("shld ecx,edx,31", [0x0f, 0xa4, 0xd1, 31], None),
        ("shrd eax,eax,33", [0x0f, 0xac, 0xc0, 33], Some(true)),
        ("shrd eax,ecx,1", [0x0f, 0xac, 0xc8, 1], Some(false)),
        ("shld eax,edx,32", [0x0f, 0xa4, 0xd0, 32], None),
    ];
    for (name, code, of) in shifts {
        t.compiled(name, &code);
        if of.is_some_and(|of| (t.vm.cpu.rflags & OF != 0) != of) {
            t.fails.push(format!("{name} overflow differs from Rosetta"));
        }
    }
    t.case(
        "sub ecx,edx; shrd eax,eax,0; adc eax,eax",
        M32_CODE,
        M32_STACK,
        &[0x29, 0xd1, 0x0f, 0xac, 0xc0, 0, 0x11, 0xc0],
    );
    t.case("mov [ebx], eax", M32_CODE, M32_STACK, &[0x89, 0x03]);
    t.case("mov eax, [ebx+0x24]", M32_CODE, M32_STACK, &[0x8b, 0x43, 0x24]);
    t.case(
        "mov eax, [ebx+esi*4+0x30]",
        M32_CODE,
        M32_STACK,
        &[0x8b, 0x44, 0xb3, 0x30],
    );
    t.case("mov eax, [ebx+esi*8]", M32_CODE, M32_STACK, &[0x8b, 0x04, 0xf3]);
    t.case(
        "mov eax, [esi*4+M32_DATA]",
        M32_CODE,
        M32_STACK,
        &[0x8b, 0x04, 0xb5, 0x00, 0x00, 0x50, 0x00],
    );
    t.case(
        "mov eax, [M32_DATA+8] (absolute disp32)",
        M32_CODE,
        M32_STACK,
        &[0xa1, 0x08, 0x00, 0x50, 0x00],
    );
    t.case(
        "movzx/movsx from [ebx]",
        M32_CODE,
        M32_STACK,
        &[0x0f, 0xb6, 0x03, 0x0f, 0xbf, 0x4b, 0x02, 0x0f, 0xbe, 0x53, 0x04],
    );
    t.case(
        "add/sub/cmp reg,[mem] + setcc + cmov",
        M32_CODE,
        M32_STACK,
        &[
            0x03, 0x43, 0x08, 0x2b, 0x4b, 0x0c, 0x3b, 0x53, 0x10, 0x0f, 0x9c, 0xc0, 0x0f, 0x4f, 0xf9,
        ],
    );
    t.case(
        "lea + shift + imul",
        M32_CODE,
        M32_STACK,
        &[0x8d, 0x44, 0xb3, 0x20, 0xc1, 0xe0, 0x03, 0x0f, 0xaf, 0xc6],
    );

    t.skip_flags = true;
    t.case(
        "div / idiv",
        M32_CODE,
        M32_STACK,
        &[0xb8, 0x39, 0x30, 0x00, 0x00, 0x31, 0xd2, 0xf7, 0xf6, 0x99, 0xf7, 0xfe],
    );
    let wide: [(&str, &[u8]); 4] = [
        (
            "div ecx, edx:eax = 1:5 by 3",
            &[0xba, 1, 0, 0, 0, 0xb8, 5, 0, 0, 0, 0xb9, 3, 0, 0, 0, 0xf7, 0xf1],
        ),
        (
            "div ecx, quotient 0xffffffff",
            &[
                0xba, 2, 0, 0, 0, 0xb8, 0xff, 0xff, 0xff, 0xff, 0xb9, 3, 0, 0, 0, 0xf7, 0xf1,
            ],
        ),
        (
            "div ecx, divisor 0xffffffff",
            &[
                0xba, 0xfe, 0xff, 0xff, 0xff, 0xb8, 0x34, 0x12, 0, 0, 0xb9, 0xff, 0xff, 0xff, 0xff, 0xf7, 0xf1,
            ],
        ),
        (
            "div edi, dirty high halves",
            &[
                0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0xba, 3, 0, 0, 0, 0xf7, 0xf7,
            ],
        ),
    ];
    for (name, code) in wide {
        t.compiled(name, code);
    }
    t.skip_flags = false;
    t.compiled(
        "single string instructions: movsd/movsw/movsb, stos and lods through esi and edi",
        &[
            0xbe, 0x10, 0x00, 0x50, 0x00, 0xbf, 0x80, 0x00, 0x50, 0x00, 0xa5, 0x66, 0xa5, 0xa4, 0xab, 0x66, 0xab, 0xaa,
            0xad, 0x66, 0xad, 0xac,
        ],
    );
    t.case(
        "movsd ends at 4G: esi and edi wrap",
        M32_CODE,
        M32_STACK,
        &[0xbe, 0xfc, 0xff, 0xff, 0xff, 0xbf, 0xf8, 0xff, 0xff, 0xff, 0xa5],
    );
    t.case(
        "std; movsd; movsb; stosd; cld",
        M32_CODE,
        M32_STACK,
        &[
            0xbe, 0x10, 0x00, 0x50, 0x00, 0xbf, 0x80, 0x00, 0x50, 0x00, 0xfd, 0xa5, 0xa4, 0xab, 0xfc,
        ],
    );
    t.case(
        "32-bit writes zero-extend",
        M32_CODE,
        M32_STACK,
        &[
            0xb8, 0x78, 0x56, 0x34, 0x12, 0x89, 0xc1, 0x01, 0xc1, 0xf7, 0xd9, 0x0f, 0xc8,
        ],
    );
    t.case(
        "EA wraps at 4G (load)",
        M32_CODE,
        M32_STACK,
        &[0xbb, 0xf0, 0xff, 0xff, 0xff, 0x8b, 0x83, 0x10, 0x00, 0x50, 0x00],
    );
    t.case(
        "EA wraps at 4G (store)",
        M32_CODE,
        M32_STACK,
        &[
            0xbb, 0xf0, 0xff, 0xff, 0xff, 0xb8, 0x21, 0x43, 0x65, 0x87, 0x89, 0x83, 0x20, 0x00, 0x50, 0x00,
        ],
    );
    t.case(
        "EA wraps at 4G (index)",
        M32_CODE,
        M32_STACK,
        &[
            0xbb, 0xf0, 0xff, 0xff, 0xff, 0xbe, 0x04, 0x00, 0x14, 0x00, 0x8b, 0x04, 0xb3,
        ],
    );
    t.case(
        "push/pop/leave",
        M32_CODE,
        M32_STACK,
        &[0x53, 0x68, 0x11, 0x22, 0x33, 0x44, 0x58, 0x5a, 0x89, 0xe5, 0x51, 0xc9],
    );
    t.case("esp wraps at 4G", M32_CODE, 0x00000000, &[0x53, 0x56, 0x5f, 0x58]);
    t.case(
        "dirty high half of esp is ignored",
        M32_CODE,
        0x0000000100507f00,
        &[0x53, 0x58, 0x8b, 0x0c, 0x24],
    );
    t.case("push esp / pop esp", M32_CODE, M32_STACK, &[0x54, 0x5c]);
    t.case(
        "jcc taken / not taken",
        M32_CODE,
        M32_STACK,
        &[
            0x31, 0xc0, 0x85, 0xc0, 0x74, 0x05, 0xb8, 0xff, 0xff, 0xff, 0xff, 0x83, 0xc0, 0x07,
        ],
    );

    // add eax,5; ret
    common::put_guest(M32_CODE + 0x100, &[0x83, 0xc0, 0x05, 0xc3]);
    t.case(
        "call/ret (4-byte return address)",
        M32_CODE,
        M32_STACK,
        &[
            0xb8, 0x01, 0x00, 0x00, 0x00, 0xe8, 0xf6, 0x00, 0x00, 0x00, 0x83, 0xc0, 0x09,
        ],
    );
    // ret 8
    common::put_guest(M32_CODE + 0x100, &[0xc2, 0x08, 0x00]);
    t.case(
        "ret imm16",
        M32_CODE,
        M32_STACK,
        &[
            0x68, 0xaa, 0xbb, 0xcc, 0xdd, 0x68, 0x55, 0x66, 0x77, 0x88, 0xe8, 0xf1, 0x00, 0x00, 0x00, 0x83, 0xc0, 0x09,
        ],
    );

    let mut call = [0xe8u8; 5];
    call[1..].copy_from_slice(&(M32_CODE as u32 + 0x100).to_le_bytes());
    t.wrapcode = Some(call);
    // pop eax; jmp DONE
    common::put_guest(M32_CODE + 0x100, &[0x58]);
    common::put_rel32(M32_CODE + 0x101, 0xe9, DONE);
    t.invalidate();
    let oki = t.run(0xffff_fffb, M32_STACK, false);
    let si = t.snap();
    let okj = t.run(0xffff_fffb, M32_STACK, true);
    let sj = t.snap();
    if !oki || !okj {
        t.fails
            .push(format!("call at 4G-5: interp={oki} jit={okj} eip={:#x}", t.vm.cpu.rip));
    } else if t.compare("call return address wraps at 4G", &si, &sj) && si.gpr[RAX as usize] != 0 {
        t.fails
            .push(format!("call at 4G-5: pushed eip={:#x} (want 0)", si.gpr[RAX as usize]));
    }
    t.case(
        "sse load/store/arith via 32-bit EA",
        M32_CODE,
        M32_STACK,
        &[
            0x0f, 0x10, 0x03, 0x0f, 0x10, 0x4b, 0x10, 0x66, 0x0f, 0xfe, 0xc1, 0x0f, 0x11, 0x43, 0x40, 0xf3, 0x0f, 0x10,
            0x53, 0x20, 0x0f, 0x28, 0xd8,
        ],
    );
    t.case(
        "punted i386 opcodes still execute",
        M32_CODE,
        M32_STACK,
        &[0x60, 0x61, 0x27, 0x37, 0xd6, 0x87, 0xd8, 0x0f, 0xab, 0xc1],
    );
    t.case(
        "mixed compiled and punted",
        M32_CODE,
        M32_STACK,
        &[0x8b, 0x43, 0x08, 0x60, 0x01, 0xc1, 0x61, 0x89, 0x4b, 0x0c],
    );

    assert!(
        t.fails.is_empty(),
        "{} failures:\n{}",
        t.fails.len(),
        t.fails.join("\n")
    );
}
