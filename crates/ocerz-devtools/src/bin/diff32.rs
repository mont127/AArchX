//! diff32 -- the 32-bit JIT-vs-interpreter differential.
//!
//! `tests/run_diff_test.sh` is the 64-bit differential: it runs whole guest binaries under `-no-jit` and under the
//! JIT and compares the output.  There is no 32-bit equivalent, because there is no i386 Mach-O to load, so the 32-bit
//! JIT would otherwise have nothing able to catch a codegen bug.
//!
//! This builds 32-bit x86 instruction sequences in guest memory instead, runs each one TWICE from the same initial
//! architectural state - once with the JIT off (pure interpreter) and once with it on, through the same dispatcher
//! `vm` uses - and compares the FULL architectural result: all 16 GPR slots at 64 bits wide, EFLAGS after
//! materialization, EIP, the mode, the segment selectors, the FP/SSE file, and every byte of the memory regions a
//! sequence is allowed to touch.
//!
//! Every sequence ends with the 32->64 edge from the WoW64 handshake - `ff 2d <disp32>`, which in 32-bit mode is an
//! ABSOLUTE far jump through an m16:32 holding a flat 64-bit CS.  The driver stops the moment the mode goes back to
//! 64-bit, so the terminator is both the stop condition and a test of the edge itself.  Unreached code is filled with
//! 0xf4 (HLT), which is fatal in the interpreter, so a sequence that runs off its end is loud rather than silent.
//!
//! ## Why generated code cannot crash
//! EBP is pinned to the middle of a mapped scratch region and is never a destination - and in 32-bit mode the 8-bit
//! register numbers are AL CL DL BL AH CH DH BH, so no byte write can reach EBP either, which is precisely why EBP
//! rather than EBX is the pin and why AH/CH/DH/BH stay free.  ESP is never written except by a bounded add/sub, with
//! stack traffic depth-tracked so it stays inside its mapped window.  Every memory operand is one of a fixed set of
//! forms that provably lands inside the scratch region, the stack window or the low-64K window.  DIV/IDIV carry their
//! own prologue so #DE is impossible.  Branches are self-contained, and loops bring their own counter with a body that
//! cannot write it.  PUSHA/POPA and ENTER/LEAVE appear only as matched pairs.
//!
//! ## Keeping the gate honest
//! `--jit-required` makes "the JIT translated 0 blocks" (or fewer blocks than sequences) a FAILURE.  A translated block
//! arms the page it came from, so `load_case` retires every block and disarms before it writes; the code arena is 2 MB
//! because retiring everything synchronises the instruction cache over all the code emitted since the last flush.
//! `--selftest` injects a deliberate one-field corruption into the JIT-side result for each class of compared state and
//! requires the comparator to catch every one.  `--bug N` makes the JIT side deliberately wrong in one realistic way.
//! The RNG is splitmix64 so that a seed plus a case index reproduces a failing sequence exactly.
//!
//! ## Memory layouts
//! By default guest memory is an offset arena.  Wine runs with an identity arena and the low shadow window instead, so
//! `--low` lays memory out the way Wine does; `tests/run_diff32.sh` runs the corpus in both layouts.
//!
//! `--bench` is not part of the gate.  It times a few loops of the shapes 32-bit Windows code is made of under the JIT.
//!
//! ## x87
//! The x87 families start from a register file the case chooses rather than from reset, their operands come from a
//! table of values chosen to leave the translated fast path, and the comparison covers every fpr bit for bit, the
//! images and their validity bits, the tag word, TOP, fsw, fcw and MXCSR.
//!
//! If a new 32-bit instruction becomes JIT-able, add it to the template table, and give it its own template if its
//! encoding means something different in 32-bit mode than in 64-bit.

use core::cell::{Cell, RefCell};
use std::process::ExitCode;

use ocerz::cpu::{Cpu, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use ocerz::decode::{OP_COUNT, SREG_CS, X86Insn};
use ocerz::interp::{STEP_EXIT, STEP_FATAL, STEP_OK};
use ocerz::types::{EUNSUP, OK};
use ocerz::vm::Vm;

const ARENA_LO: u64 = 0;
const ARENA_HI: u64 = 0xc000_0000;

const LOW_CODE: u64 = 0x4000;
const LOW_CODE_LEN: u64 = 0x1000;
const LOW16: u64 = 0x8000;
const LOW16_LEN: u64 = 0x1000;

const CODE64: u64 = 0x0020_0000;
const CODE64_LEN: u64 = 0x1000;
const HALT64: u64 = CODE64;

const CODE32: u64 = 0x0020_4000;
const CODE32_LEN: u64 = 0x8000;

const FARPTR: u64 = 0x0020_c000;
const FARPTR_LEN: u64 = 0x4000;

const SCRATCH: u64 = 0x0021_0000;
const SCRATCH_LEN: u64 = 0x2000;
const SCRATCH_MID: u64 = SCRATCH + 0x1000;
const TEB: u64 = SCRATCH_MID + 0x600;
const MID: u32 = SCRATCH_MID as u32;

const STACK_LO: u64 = 0x0022_0000;
const STACK_LEN: u64 = 0x0002_0000;
const ESP0: u64 = STACK_LO + 0x10000;
const STACK_CMP_LO: u64 = ESP0 - 0x1000;
const STACK_CMP_LEN: u64 = 0x2000;

const CS32: u16 = 0x0f;
const CS64: u16 = 0x33;

/// The regions a sequence may write, which the comparison covers.
const REGIONS: [(u64, u64, &str); 3] = [
    (SCRATCH, SCRATCH_LEN, "scratch"),
    (STACK_CMP_LO, STACK_CMP_LEN, "stack"),
    (LOW16, LOW16_LEN, "low16"),
];
const SNAPLEN: usize = (SCRATCH_LEN + STACK_CMP_LEN + LOW16_LEN) as usize;

const FIXED_IF: u64 = ocerz::cpu::FLAG_FIXED1 | ocerz::cpu::IF_;

fn sm64(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

const CODE_MAX: usize = 2048;
const NPLANT: usize = 8;
const DEPTH_MAX: i32 = 512;

/// Bytes written elsewhere than the sequence before it runs.
struct Plant {
    addr: u64,
    bytes: Vec<u8>,
}

/// One sequence and the state it starts from.
#[derive(Default)]
struct Case {
    name: String,
    code: Vec<u8>,
    gpr: [u64; 16],
    rflags: u64,
    memseed: u64,
    fs_base: u64,
    gs_base: u64,
    plant: Vec<Plant>,
    x87: bool,
    fcw: u16,
    fsw: u16,
    ftw: u8,
    ftop: u8,
    x_ok: u8,
    fpr: [u64; 8],
    xm: [u64; 8],
    xe: [u16; 8],
    mxcsr: u32,
}

/// The generator: a case being built, its RNG, the stack depth and the register a loop body must not write.
struct Gen {
    c: RefCell<Case>,
    rng: Cell<u64>,
    depth: Cell<i32>,
    avoid: Cell<u32>,
    x87tab: [u64; X87TAB_N + 6],
}

const NO_AVOID: u32 = 0xff;
const DST: [u32; 6] = [0, 1, 2, 3, 6, 7];

/// A memory operand: the ModRM fields, SIB and displacement.
#[derive(Clone, Copy, Default)]
struct Mf {
    a16: bool,
    md: u32,
    rm: u32,
    sib: u32,
    has_sib: bool,
    disp: u32,
    dispn: u32,
}

fn mf_abs32(addr: u32) -> Mf {
    Mf {
        md: 0,
        rm: 5,
        disp: addr,
        dispn: 4,
        ..Mf::default()
    }
}

fn mf_ebp8(d: i32) -> Mf {
    Mf {
        md: 1,
        rm: 5,
        disp: d as u32,
        dispn: 1,
        ..Mf::default()
    }
}

impl Gen {
    fn new(name: String, rng: u64) -> Self {
        Gen {
            c: RefCell::new(Case {
                name,
                ..Case::default()
            }),
            rng: Cell::new(rng),
            depth: Cell::new(0),
            avoid: Cell::new(NO_AVOID),
            x87tab: X87TAB_VALUES,
        }
    }

    fn finish(self) -> Case {
        self.c.into_inner()
    }

    fn sm(&self) -> u64 {
        let mut s = self.rng.get();
        let v = sm64(&mut s);
        self.rng.set(s);
        v
    }

    fn rnd(&self) -> u32 {
        self.sm() as u32
    }

    fn rndn(&self, n: u32) -> u32 {
        self.rnd() % n
    }

    fn rndi(&self, lo: i32, hi: i32) -> i32 {
        lo + self.rndn((hi - lo + 1) as u32) as i32
    }

    fn len(&self) -> usize {
        self.c.borrow().code.len()
    }

    fn eb(&self, b: u32) {
        let mut c = self.c.borrow_mut();
        if c.code.len() < CODE_MAX {
            c.code.push(b as u8);
        }
    }

    fn ebs(&self, bytes: &[u32]) {
        bytes.iter().for_each(|&b| self.eb(b));
    }

    fn ew(&self, v: u32) {
        self.eb(v);
        self.eb(v >> 8);
    }

    fn ed(&self, v: u32) {
        self.ew(v);
        self.ew(v >> 16);
    }

    fn patch(&self, at: usize, b: u8) {
        if let Some(p) = self.c.borrow_mut().code.get_mut(at) {
            *p = b;
        }
    }

    fn patch32(&self, at: usize, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.patch(at + i, b);
        }
    }

    /// Writes the 8-bit displacement at `at` that reaches the current end from `after`.
    fn land(&self, at: usize, after: usize) {
        self.patch(at, (self.len() - after) as u8);
    }

    /// An 8-bit branch displacement back to `top`, from the byte about to be emitted.
    fn back(&self, top: usize) {
        self.eb((top as i64 - (self.len() as i64 + 1)) as u32);
    }

    fn room(&self) -> usize {
        (CODE_MAX - 16).saturating_sub(self.len())
    }

    fn rdst(&self) -> u32 {
        DST[self.rndn(6) as usize]
    }

    fn rany(&self) -> u32 {
        self.rndn(8)
    }

    fn pick_mem(&self, allow16: bool) -> Mf {
        match self.rndn(if allow16 { 10 } else { 8 }) {
            0 | 1 => mf_abs32(MID + self.rndn(0x400)),
            2 => mf_ebp8(self.rndi(-120, 120)),
            3 => Mf {
                md: 2,
                rm: 5,
                dispn: 4,
                disp: self.rndi(-0x400, 0x400) as u32,
                ..Mf::default()
            },
            4 => {
                let idx = DST[self.rndn(6) as usize];
                self.ebs(&[0x83, 0xe0 | idx, 0x1f]);
                let sib = (self.rndn(4) << 6) | (idx << 3) | 5;
                let disp = self.rndi(-64, 64) as u32;
                Mf {
                    md: 1,
                    rm: 4,
                    has_sib: true,
                    sib,
                    disp,
                    dispn: 1,
                    ..Mf::default()
                }
            }
            5 => {
                let disp = self.rndi(0, 120) as u32;
                Mf {
                    md: 1,
                    rm: 4,
                    has_sib: true,
                    sib: (4 << 3) | 4,
                    disp,
                    dispn: 1,
                    ..Mf::default()
                }
            }
            6 => {
                let base = DST[self.rndn(6) as usize];
                self.eb(0xb8 | base);
                self.ed(MID + self.rndn(0x400));
                if self.rndn(2) != 0 {
                    Mf {
                        md: 0,
                        rm: base,
                        ..Mf::default()
                    }
                } else {
                    Mf {
                        md: 1,
                        rm: base,
                        disp: self.rndi(-64, 64) as u32,
                        dispn: 1,
                        ..Mf::default()
                    }
                }
            }
            7 => {
                let idx = DST[self.rndn(6) as usize];
                self.ebs(&[0x83, 0xe0 | idx, 0x1f]);
                let sib = (self.rndn(4) << 6) | (idx << 3) | 5;
                Mf {
                    md: 0,
                    rm: 4,
                    has_sib: true,
                    sib,
                    disp: MID,
                    dispn: 4,
                    ..Mf::default()
                }
            }
            8 => Mf {
                a16: true,
                md: 0,
                rm: 6,
                disp: LOW16 as u32 + self.rndn(0x100),
                dispn: 2,
                ..Mf::default()
            },
            _ => {
                const RM16: [u32; 4] = [0, 1, 4, 5];
                let r = RM16[self.rndn(4) as usize];
                self.ebs(&[0x66, 0xbb]);
                self.ew(LOW16 as u32 + self.rndn(0x80));
                self.ebs(&[0x66, 0xbe]);
                self.ew(self.rndn(0x40));
                self.ebs(&[0x66, 0xbf]);
                self.ew(self.rndn(0x40));
                let mut m = Mf {
                    a16: true,
                    md: 1,
                    rm: r,
                    disp: self.rndi(0, 60) as u32,
                    dispn: 1,
                    ..Mf::default()
                };
                if r == 4 || r == 5 {
                    m.md = 2;
                    m.dispn = 2;
                    m.disp = LOW16 as u32 + self.rndn(0x40);
                }
                m
            }
        }
    }

    fn pick_mem_aligned(&self, align: u32) -> Mf {
        let off = self.rndn(0x80) * align;
        match self.rndn(3) {
            0 => mf_abs32(MID + off),
            1 => {
                let d = self.rndi(-30, 30) * align as i32;
                let (md, dispn) = if (-128..=127).contains(&d) { (1, 1) } else { (2, 4) };
                Mf {
                    md,
                    rm: 5,
                    disp: d as u32,
                    dispn,
                    ..Mf::default()
                }
            }
            _ => {
                let base = DST[self.rndn(6) as usize];
                self.eb(0xb8 | base);
                self.ed(MID + off);
                Mf {
                    md: 0,
                    rm: base,
                    ..Mf::default()
                }
            }
        }
    }

    fn emit_modrm(&self, reg: u32, m: &Mf) {
        self.eb((m.md << 6) | ((reg & 7) << 3) | m.rm);
        if m.has_sib {
            self.eb(m.sib);
        }
        for i in 0..m.dispn {
            self.eb((m.disp >> (8 * i)) & 0xff);
        }
    }

    fn emit_prefixes(&self, opsize16: bool, m: Option<&Mf>, allow_seg: bool) {
        if allow_seg && self.rndn(16) == 0 {
            const SEG: [u32; 6] = [0x2e, 0x36, 0x3e, 0x26, 0x64, 0x65];
            self.eb(SEG[self.rndn(6) as usize]);
        }
        if opsize16 {
            self.eb(0x66);
        }
        if m.is_some_and(|m| m.a16) {
            self.eb(0x67);
        }
    }

    /// A ModRM byte naming memory `m` or register `reg_rm`.
    fn modrm_or_reg(&self, reg: u32, m: Option<&Mf>, reg_rm: impl FnOnce() -> u32) {
        match m {
            Some(m) => self.emit_modrm(reg, m),
            None => {
                let rm = reg_rm();
                self.eb(0xc0 | (reg << 3) | rm);
            }
        }
    }

    fn rdst_avoid(&self) -> u32 {
        let r = self.rdst();
        if r != self.avoid.get() {
            return r;
        }
        DST.into_iter().find(|&d| d != self.avoid.get()).unwrap_or(0)
    }

    fn rbyte_avoid(&self) -> u32 {
        let br = self.rndn(8);
        let avoid = self.avoid.get();
        if avoid != NO_AVOID && (br & 3) == avoid {
            (br & 4) | ((avoid + 1) & 3)
        } else {
            br
        }
    }

    fn blob(&self, n: i32) {
        let mut i = 0;
        while i < n && self.room() > 12 {
            i += 1;
            let d = self.rdst_avoid();
            let s = self.rndn(8);
            match self.rndn(10) {
                0 => {
                    self.eb(0xb8 | d);
                    self.ed(self.rnd());
                }
                1 => self.ebs(&[0x01, 0xc0 | (s << 3) | d]),
                2 => self.ebs(&[0x31, 0xc0 | (s << 3) | d]),
                3 => self.eb(0x40 | d),
                4 => self.eb(0x48 | d),
                5 => {
                    self.ebs(&[0xc1, 0xe0 | d]);
                    self.eb(self.rndn(40));
                }
                6 => self.ebs(&[0xf7, 0xd0 | d]),
                7 => {
                    self.ebs(&[0x0f, 0xb6]);
                    self.eb(0xc0 | (d << 3) | self.rndn(8));
                }
                8 => {
                    self.eb(0x0f);
                    self.eb(0x90 | self.rndn(16));
                    self.eb(0xc0 | self.rbyte_avoid());
                }
                _ => self.eb(0x90),
            }
        }
    }

    /// An immediate of the operand size.
    fn imm(&self, sz8: bool, op16: bool) {
        if sz8 {
            self.eb(self.rnd());
        } else if op16 {
            self.ew(self.rnd());
        } else {
            self.ed(self.rnd());
        }
    }

    fn t_alu(&self) {
        const ALU: [u32; 8] = [0x00, 0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x38];
        let a = ALU[self.rndn(8) as usize];
        let form = self.rndn(6);
        let sz8 = form == 0 || form == 2 || form == 4;
        let op16 = !sz8 && self.rndn(4) == 0;
        if form >= 4 {
            self.emit_prefixes(op16, None, false);
            self.eb(a + form);
            self.imm(sz8, op16);
            return;
        }
        let dir = form == 2 || form == 3;
        let use_mem = self.rndn(2) != 0;
        let lock = use_mem && !dir && a != 0x38 && self.rndn(8) == 0;
        let asz = if sz8 {
            1
        } else if op16 {
            2
        } else {
            4
        };
        let m = use_mem.then(|| {
            if lock {
                self.pick_mem_aligned(asz)
            } else {
                self.pick_mem(true)
            }
        });
        let reg = if sz8 {
            self.rany()
        } else if dir {
            self.rdst()
        } else {
            self.rany()
        };
        if lock {
            self.eb(0xf0);
        }
        self.emit_prefixes(op16, m.as_ref(), true);
        self.eb(a + form);
        self.modrm_or_reg(reg, m.as_ref(), || if sz8 || dir { self.rany() } else { self.rdst() });
    }

    fn t_grp1(&self) {
        let n = self.rndn(8);
        let kind = self.rndn(3);
        let sz8 = kind == 0;
        let op16 = !sz8 && self.rndn(4) == 0;
        let use_mem = self.rndn(2) != 0;
        let lock = use_mem && n != 7 && self.rndn(8) == 0;
        let asz = if sz8 {
            1
        } else if op16 {
            2
        } else {
            4
        };
        let m = use_mem.then(|| {
            if lock {
                self.pick_mem_aligned(asz)
            } else {
                self.pick_mem(true)
            }
        });
        if lock {
            self.eb(0xf0);
        }
        self.emit_prefixes(op16, m.as_ref(), true);
        self.eb(match kind {
            0 => 0x80,
            1 => 0x81,
            _ => 0x83,
        });
        self.modrm_or_reg(n, m.as_ref(), || if sz8 { self.rany() } else { self.rdst() });
        if kind == 1 {
            self.imm(false, op16);
        } else {
            self.eb(self.rnd());
        }
    }

    fn t_incdec(&self) {
        match self.rndn(4) {
            0 => {
                if self.rndn(4) == 0 {
                    self.eb(0x66);
                }
                let base = if self.rndn(2) != 0 { 0x40 } else { 0x48 };
                self.eb(base | self.rdst());
            }
            1 => {
                let use_mem = self.rndn(2) != 0;
                let lock = use_mem && self.rndn(8) == 0;
                let m = use_mem.then(|| {
                    if lock {
                        self.pick_mem_aligned(1)
                    } else {
                        self.pick_mem(true)
                    }
                });
                if lock {
                    self.eb(0xf0);
                }
                self.emit_prefixes(false, m.as_ref(), true);
                self.eb(0xfe);
                let ext = self.rndn(2);
                self.modrm_or_reg(ext, m.as_ref(), || self.rany());
            }
            _ => {
                let op16 = self.rndn(4) == 0;
                let use_mem = self.rndn(2) != 0;
                let lock = use_mem && self.rndn(8) == 0;
                let asz = if op16 { 2 } else { 4 };
                let m = use_mem.then(|| {
                    if lock {
                        self.pick_mem_aligned(asz)
                    } else {
                        self.pick_mem(true)
                    }
                });
                if lock {
                    self.eb(0xf0);
                }
                self.emit_prefixes(op16, m.as_ref(), true);
                self.eb(0xff);
                let ext = self.rndn(2);
                self.modrm_or_reg(ext, m.as_ref(), || self.rdst());
            }
        }
    }

    fn t_mov(&self) {
        match self.rndn(8) {
            0 | 1 => {
                let form = self.rndn(4);
                let sz8 = form & 1 == 0;
                let op16 = !sz8 && self.rndn(4) == 0;
                let dir = form >= 2;
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                let reg = if sz8 {
                    self.rany()
                } else if dir {
                    self.rdst()
                } else {
                    self.rany()
                };
                self.emit_prefixes(op16, m.as_ref(), true);
                self.eb(0x88 + form);
                self.modrm_or_reg(reg, m.as_ref(), || if sz8 || dir { self.rany() } else { self.rdst() });
            }
            2 => {
                self.eb(0xb0 | self.rany());
                self.eb(self.rnd());
            }
            3 => {
                let op16 = self.rndn(4) == 0;
                if op16 {
                    self.eb(0x66);
                }
                self.eb(0xb8 | self.rdst());
                self.imm(false, op16);
            }
            4 | 5 => {
                let sz8 = self.rndn(2) != 0;
                let op16 = !sz8 && self.rndn(4) == 0;
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                self.emit_prefixes(op16, m.as_ref(), true);
                self.eb(if sz8 { 0xc6 } else { 0xc7 });
                self.modrm_or_reg(0, m.as_ref(), || if sz8 { self.rany() } else { self.rdst() });
                self.imm(sz8, op16);
            }
            _ => {
                let k = self.rndn(4);
                let op16 = k & 1 != 0 && self.rndn(4) == 0;
                if op16 {
                    self.eb(0x66);
                }
                self.eb(0xa0 + k);
                self.ed(MID + self.rndn(0x400));
            }
        }
    }

    fn t_lea(&self) {
        let m = self.pick_mem(true);
        self.emit_prefixes(self.rndn(4) == 0, Some(&m), false);
        self.eb(0x8d);
        let r = self.rdst();
        self.emit_modrm(r, &m);
    }

    fn t_test(&self) {
        match self.rndn(4) {
            0 => {
                let sz8 = self.rndn(2) != 0;
                let op16 = !sz8 && self.rndn(4) == 0;
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                self.emit_prefixes(op16, m.as_ref(), true);
                self.eb(if sz8 { 0x84 } else { 0x85 });
                match m {
                    Some(m) => self.emit_modrm(self.rany(), &m),
                    None => {
                        let a = self.rany();
                        let b = self.rany();
                        self.eb(0xc0 | (a << 3) | b);
                    }
                }
            }
            1 => {
                if self.rndn(2) != 0 {
                    self.eb(0xa8);
                    self.eb(self.rnd());
                } else {
                    self.eb(0xa9);
                    self.ed(self.rnd());
                }
            }
            _ => {
                let sz8 = self.rndn(2) != 0;
                let op16 = !sz8 && self.rndn(4) == 0;
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                self.emit_prefixes(op16, m.as_ref(), true);
                self.eb(if sz8 { 0xf6 } else { 0xf7 });
                self.modrm_or_reg(0, m.as_ref(), || self.rany());
                self.imm(sz8, op16);
            }
        }
    }

    fn t_xchg(&self) {
        if self.rndn(3) == 0 {
            if self.rndn(4) == 0 {
                self.eb(0x66);
            }
            self.eb(0x90 | self.rdst());
            return;
        }
        let sz8 = self.rndn(2) != 0;
        let op16 = !sz8 && self.rndn(4) == 0;
        let use_mem = self.rndn(2) != 0;
        let m = use_mem.then(|| {
            self.pick_mem_aligned(if sz8 {
                1
            } else if op16 {
                2
            } else {
                4
            })
        });
        let reg = if sz8 { self.rany() } else { self.rdst() };
        self.emit_prefixes(op16, m.as_ref(), true);
        self.eb(if sz8 { 0x86 } else { 0x87 });
        self.modrm_or_reg(reg, m.as_ref(), || if sz8 { self.rany() } else { self.rdst() });
    }

    fn t_shift(&self) {
        let n = self.rndn(8);
        let kind = self.rndn(3);
        let sz8 = self.rndn(2) != 0;
        let op16 = !sz8 && self.rndn(4) == 0;
        let use_mem = self.rndn(2) != 0;
        let m = use_mem.then(|| self.pick_mem(true));
        self.emit_prefixes(op16, m.as_ref(), true);
        let base = match kind {
            0 => 0xc0,
            1 => 0xd0,
            _ => 0xd2,
        };
        self.eb(base + u32::from(!sz8));
        self.modrm_or_reg(n, m.as_ref(), || if sz8 { self.rany() } else { self.rdst() });
        if kind == 0 {
            self.eb(self.rndn(40));
        }
    }

    fn t_grp3(&self) {
        let n = self.rndn(6) + 2;
        if n >= 6 {
            let sz = self.rndn(3);
            let d = self.rndi(1, 0x7f) as u32;
            if sz == 0 {
                if n == 6 {
                    self.ebs(&[0xb4, 0x00]);
                } else {
                    self.ebs(&[0x66, 0x98]);
                }
                self.ebs(&[0xb1, d, 0xf6, 0xc0 | (n << 3) | 1]);
            } else if sz == 1 {
                self.ebs(&[0x66, if n == 6 { 0x31 } else { 0x99 }]);
                if n == 6 {
                    self.eb(0xd2);
                }
                self.ebs(&[0x66, 0xb9]);
                self.ew(d);
                self.ebs(&[0x66, 0xf7, 0xc0 | (n << 3) | 1]);
            } else {
                if n == 6 {
                    self.ebs(&[0x31, 0xd2]);
                } else {
                    self.eb(0x99);
                }
                self.eb(0xb9);
                self.ed(d);
                self.ebs(&[0xf7, 0xc0 | (n << 3) | 1]);
            }
            return;
        }
        let sz8 = self.rndn(2) != 0;
        let op16 = !sz8 && self.rndn(4) == 0;
        let use_mem = self.rndn(2) != 0;
        let lock = use_mem && n <= 3 && self.rndn(8) == 0;
        let asz = if sz8 {
            1
        } else if op16 {
            2
        } else {
            4
        };
        let m = use_mem.then(|| {
            if lock {
                self.pick_mem_aligned(asz)
            } else {
                self.pick_mem(true)
            }
        });
        if lock {
            self.eb(0xf0);
        }
        self.emit_prefixes(op16, m.as_ref(), true);
        self.eb(if sz8 { 0xf6 } else { 0xf7 });
        self.modrm_or_reg(n, m.as_ref(), || if sz8 { self.rany() } else { self.rdst() });
    }

    fn t_imul(&self) {
        let op16 = self.rndn(4) == 0;
        let use_mem = self.rndn(2) != 0;
        let m = use_mem.then(|| self.pick_mem(true));
        let k = self.rndn(3);
        self.emit_prefixes(op16, m.as_ref(), true);
        if k == 0 {
            self.ebs(&[0x0f, 0xaf]);
        } else {
            self.eb(if k == 1 { 0x69 } else { 0x6b });
        }
        match m {
            Some(m) => self.emit_modrm(self.rdst(), &m),
            None => {
                let a = self.rdst();
                let b = self.rany();
                self.eb(0xc0 | (a << 3) | b);
            }
        }
        if k == 1 {
            self.imm(false, op16);
        } else if k == 2 {
            self.eb(self.rnd());
        }
    }

    fn t_misc1(&self) {
        const ONE: [u32; 13] = [
            0x98, 0x99, 0x27, 0x2f, 0x37, 0x3f, 0xd6, 0xf5, 0xf8, 0xf9, 0xfc, 0xfd, 0x9e,
        ];
        match self.rndn(6) {
            0 => {
                self.eb(0x66);
                self.eb(if self.rndn(2) != 0 { 0x98 } else { 0x99 });
            }
            1 => {
                self.eb(0xd4);
                self.eb(self.rndi(1, 255) as u32);
            }
            2 => {
                self.eb(0xd5);
                self.eb(self.rnd());
            }
            3 => self.eb(0x9f),
            _ => self.eb(ONE[self.rndn(13) as usize]),
        }
    }

    fn deeper(&self, n: i32) {
        self.depth.set(self.depth.get() + n);
    }

    fn t_stack(&self) {
        let op16 = self.rndn(4) == 0;
        let slot = if op16 { 2 } else { 4 };
        let p16 = || {
            if op16 {
                self.eb(0x66);
            }
        };
        let depth = self.depth.get();
        match self.rndn(8) {
            0 => {
                if depth + slot > DEPTH_MAX {
                    return;
                }
                p16();
                self.eb(0x50 | self.rany());
                self.deeper(slot);
            }
            1 => {
                if depth - slot < -DEPTH_MAX {
                    return;
                }
                p16();
                self.eb(0x58 | self.rdst());
                self.deeper(-slot);
            }
            2 => {
                if depth + slot > DEPTH_MAX {
                    return;
                }
                p16();
                self.eb(0x6a);
                self.eb(self.rnd());
                self.deeper(slot);
            }
            3 => {
                if depth + slot > DEPTH_MAX {
                    return;
                }
                p16();
                self.eb(0x68);
                self.imm(false, op16);
                self.deeper(slot);
            }
            4 => {
                let pop = self.rndn(2) != 0;
                if if pop {
                    depth - slot < -DEPTH_MAX
                } else {
                    depth + slot > DEPTH_MAX
                } {
                    return;
                }
                let m = self.pick_mem(false);
                self.emit_prefixes(op16, Some(&m), true);
                self.eb(if pop { 0x8f } else { 0xff });
                self.emit_modrm(if pop { 0 } else { 6 }, &m);
                self.deeper(if pop { -slot } else { slot });
            }
            5 => {
                if depth + slot > DEPTH_MAX {
                    return;
                }
                p16();
                self.eb(0x9c);
                p16();
                self.eb(0x9d);
            }
            6 => {
                if depth + 4 > DEPTH_MAX {
                    return;
                }
                self.eb(0x68);
                self.ed((self.rnd() & 0x0000_0cd5) | 2);
                self.eb(0x9d);
            }
            _ => {
                let n = self.rndi(4, 64) & !3;
                let sub = self.rndn(2) != 0;
                if if sub {
                    depth + n > DEPTH_MAX
                } else {
                    depth - n < -DEPTH_MAX
                } {
                    return;
                }
                self.ebs(&[0x83, if sub { 0xec } else { 0xc4 }, n as u32]);
                self.deeper(if sub { n } else { -n });
            }
        }
    }

    fn t_pusha(&self) {
        let op16 = self.rndn(4) == 0;
        let slot = if op16 { 16 } else { 32 };
        if self.depth.get() + slot > DEPTH_MAX || self.room() < 80 {
            return;
        }
        if op16 {
            self.eb(0x66);
        }
        self.eb(0x60);
        self.deeper(slot);
        self.blob(self.rndi(2, 5));
        if op16 {
            self.eb(0x66);
        }
        self.eb(0x61);
        self.deeper(-slot);
    }

    fn t_enter(&self) {
        let frame = self.rndi(0, 64) & !3;
        if self.depth.get() + 4 + frame > DEPTH_MAX || self.room() < 80 {
            return;
        }
        self.ebs(&[0x55, 0x89, 0xe5]);
        if frame != 0 {
            self.ebs(&[0x83, 0xec, frame as u32]);
        }
        self.blob(self.rndi(2, 5));
        self.eb(0xc9);
    }

    /// A jcc on `cc` over a blob, with an 8 or 32 bit displacement.
    fn jcc_over_blob(&self, cc: u32) {
        let rel32 = self.rndn(2) != 0;
        let at;
        if rel32 {
            self.ebs(&[0x0f, 0x80 | cc]);
            at = self.len();
            self.ed(0);
        } else {
            self.eb(0x70 | cc);
            at = self.len();
            self.eb(0);
        }
        let after = self.len();
        self.blob(self.rndi(1, 4));
        self.land(at, after);
    }

    fn t_jcc(&self) {
        if self.room() < 48 {
            return;
        }
        self.eb(if self.rndn(2) != 0 { 0x39 } else { 0x85 });
        let a = self.rany();
        let b = self.rany();
        self.eb(0xc0 | (a << 3) | b);
        let cc = self.rndn(16);
        self.jcc_over_blob(cc);
    }

    fn t_jmp(&self) {
        if self.room() < 48 {
            return;
        }
        let rel32 = self.rndn(2) != 0;
        let at;
        if rel32 {
            self.eb(0xe9);
            at = self.len();
            self.ed(0);
        } else {
            self.eb(0xeb);
            at = self.len();
            self.eb(0);
        }
        let after = self.len();
        self.blob(self.rndi(1, 4));
        self.land(at, after);
    }

    fn t_loop(&self) {
        if self.room() < 56 {
            return;
        }
        let n = self.rndi(1, 6) as u32;
        self.eb(0xb9);
        self.ed(n);
        let top = self.len();
        let save = self.avoid.replace(1);
        self.blob(self.rndi(1, 3));
        self.avoid.set(save);
        if self.rndn(4) == 0 {
            self.eb(0x67);
        }
        self.eb(0xe0 + self.rndn(3));
        self.back(top);
    }

    fn t_jecxz(&self) {
        if self.room() < 40 {
            return;
        }
        if self.rndn(2) != 0 {
            self.ebs(&[0x31, 0xc9]);
        } else {
            self.eb(0xb9);
            self.ed(self.rnd() | 1);
        }
        if self.rndn(4) == 0 {
            self.eb(0x67);
        }
        self.eb(0xe3);
        let at = self.len();
        self.eb(0);
        let after = self.len();
        self.blob(self.rndi(1, 3));
        self.land(at, after);
    }

    fn t_call(&self) {
        if self.room() < 80 {
            return;
        }
        let mut retn = if self.rndn(4) == 0 { self.rndi(1, 4) * 4 } else { 0 };
        if self.depth.get() + retn + 4 > DEPTH_MAX {
            retn = 0;
        }
        if self.depth.get() + 4 > DEPTH_MAX {
            return;
        }
        self.eb(0xeb);
        let jat = self.len();
        self.eb(0);
        let sub = self.len();
        self.blob(self.rndi(1, 3));
        if retn != 0 {
            self.eb(0xc2);
            self.ew(retn as u32);
        } else {
            self.eb(0xc3);
        }
        self.land(jat, jat + 1);
        for _ in 0..retn / 4 {
            self.eb(0x6a);
            self.eb(self.rnd());
        }
        self.eb(0xe8);
        let at = self.len();
        self.ed(0);
        self.patch32(at, (sub as i64 - self.len() as i64) as u32);
    }

    /// An indirect call or jmp in a loop that alternates between two targets, so the site's cache misses, fills and hits
    /// on both: through a register, a dword, a two-entry table indexed by the register, or push/ret as a computed jump.
    fn t_icall(&self) {
        if self.room() < 140 || self.depth.get() + 8 > DEPTH_MAX {
            return;
        }
        let mut r = self.rdst();
        if r == 1 {
            r = 0;
        }
        let call = self.rndn(2) != 0;
        let form = self.rndn(4);
        let ext = if call { 2 } else { 4 };
        let slot = MID + 4 * self.rndn(0xf0);
        let (mut t1, mut t2, mut d_at, mut base_at, mut jat) = (0, 0, 0, 0, 0);
        let (mut p1, mut p2) = (0, 0);
        let save = self.avoid.replace(1);
        if form == 3 {
            self.ebs(&[0xc7, 0x05]);
            self.ed(slot);
            t1 = self.len();
            self.ed(0);
            self.ebs(&[0xc7, 0x05]);
            self.ed(slot + 4);
            t2 = self.len();
            self.ed(0);
        }
        self.eb(0xb9);
        self.ed(self.rndi(2, 6) as u32);
        if call {
            self.eb(0xeb);
            jat = self.len();
            self.eb(0);
            p1 = self.len();
            self.blob(self.rndi(1, 2));
            self.eb(0xc3);
            p2 = self.len();
            self.blob(self.rndi(1, 2));
            self.eb(0xc3);
            self.land(jat, jat + 1);
        }
        let top = self.len();
        self.ebs(&[0x89, 0xc8 | r, 0x83, 0xe0 | r, 1]);
        if form != 3 {
            self.ebs(&[0x6b, 0xc0 | (r << 3) | r]);
            d_at = self.len();
            self.eb(0);
            self.ebs(&[0x81, 0xc0 | r]);
            base_at = self.len();
            self.ed(0);
        }
        match form {
            0 => self.ebs(&[0xff, 0xc0 | (ext << 3) | r]),
            1 => {
                self.ebs(&[0x89, 0x05 | (r << 3)]);
                self.ed(slot);
                self.ebs(&[0xff, 0x05 | (ext << 3)]);
                self.ed(slot);
            }
            2 => {
                let mut ret_at = 0;
                if call {
                    self.eb(0x68);
                    ret_at = self.len();
                    self.ed(0);
                }
                self.ebs(&[0x50 | r, 0xc3]);
                if call {
                    self.patch32(ret_at, (CODE32 as usize + self.len()) as u32);
                }
            }
            _ => {
                self.ebs(&[0xff, 0x04 | (ext << 3), 0x85 | (r << 3)]);
                self.ed(slot);
            }
        }
        if !call {
            p1 = self.len();
            self.blob(self.rndi(1, 2));
            self.eb(0xeb);
            jat = self.len();
            self.eb(0);
            p2 = self.len();
            self.blob(self.rndi(1, 2));
            self.land(jat, jat + 1);
        }
        self.eb(0xe2);
        self.back(top);
        self.avoid.set(save);
        let a1 = (CODE32 as usize + p1) as u32;
        let a2 = (CODE32 as usize + p2) as u32;
        if form == 3 {
            self.patch32(t1, a1);
            self.patch32(t2, a2);
        } else {
            self.patch(d_at, p2.wrapping_sub(p1) as u8);
            self.patch32(base_at, a1);
        }
    }

    fn t_string(&self) {
        if self.room() < 48 {
            return;
        }
        const OPS: [u32; 10] = [0xa4, 0xa5, 0xaa, 0xab, 0xac, 0xad, 0xae, 0xaf, 0xa6, 0xa7];
        let opc = OPS[self.rndn(10) as usize];
        let cmp_or_scas = (0xa6..=0xa7).contains(&opc) || (0xae..=0xaf).contains(&opc);
        let a16 = self.rndn(6) == 0;
        let src = if a16 { LOW16 as u32 + 0x100 } else { MID + 0x80 };
        let dst = if a16 { LOW16 as u32 + 0x200 } else { MID + 0x200 };
        self.eb(if self.rndn(4) == 0 { 0xfd } else { 0xfc });
        self.eb(0xb9);
        self.ed(self.rndi(1, 8) as u32);
        self.eb(0xbe);
        self.ed(src + self.rndn(0x40));
        self.eb(0xbf);
        self.ed(dst + self.rndn(0x40));
        let rep = self.rndn(3);
        if rep == 1 {
            self.eb(0xf3);
        } else if rep == 2 {
            self.eb(if cmp_or_scas { 0xf2 } else { 0xf3 });
        }
        if opc & 1 != 0 && self.rndn(3) == 0 {
            self.eb(0x66);
        }
        if a16 {
            self.eb(0x67);
        }
        self.eb(opc);
    }

    fn t_0f(&self) {
        let op16 = self.rndn(5) == 0;
        match self.rndn(9) {
            0 => {
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                self.emit_prefixes(false, m.as_ref(), true);
                self.eb(0x0f);
                self.eb(0x90 | self.rndn(16));
                self.modrm_or_reg(0, m.as_ref(), || self.rany());
            }
            1 => {
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                self.emit_prefixes(op16, m.as_ref(), true);
                self.eb(0x0f);
                self.eb(0x40 | self.rndn(16));
                match m {
                    Some(m) => self.emit_modrm(self.rdst(), &m),
                    None => {
                        let a = self.rdst();
                        let b = self.rany();
                        self.eb(0xc0 | (a << 3) | b);
                    }
                }
            }
            2 => {
                const BT: [u32; 4] = [0xa3, 0xab, 0xb3, 0xbb];
                self.emit_prefixes(op16, None, false);
                self.eb(0x0f);
                self.eb(BT[self.rndn(4) as usize]);
                let a = self.rany();
                let b = self.rdst();
                self.eb(0xc0 | (a << 3) | b);
            }
            3 => {
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(false));
                self.emit_prefixes(op16, m.as_ref(), true);
                self.ebs(&[0x0f, 0xba]);
                let ext = 4 + self.rndn(4);
                self.modrm_or_reg(ext, m.as_ref(), || self.rdst());
                self.eb(self.rnd());
            }
            4 => {
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                self.emit_prefixes(op16, m.as_ref(), true);
                self.eb(0x0f);
                self.eb(if self.rndn(2) != 0 { 0xbc } else { 0xbd });
                match m {
                    Some(m) => self.emit_modrm(self.rdst(), &m),
                    None => {
                        let a = self.rdst();
                        let b = self.rany();
                        self.eb(0xc0 | (a << 3) | b);
                    }
                }
            }
            5 => {
                const MX: [u32; 4] = [0xb6, 0xb7, 0xbe, 0xbf];
                let k = self.rndn(4);
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                self.emit_prefixes(op16, m.as_ref(), true);
                self.ebs(&[0x0f, MX[k as usize]]);
                match m {
                    Some(m) => self.emit_modrm(self.rdst(), &m),
                    None => {
                        let a = self.rdst();
                        let b = self.rany();
                        self.eb(0xc0 | (a << 3) | b);
                    }
                }
            }
            6 => {
                self.eb(0x0f);
                self.eb(0xc8 | self.rdst());
            }
            7 => {
                let cl = self.rndn(2);
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| self.pick_mem(true));
                self.emit_prefixes(op16, m.as_ref(), true);
                self.eb(0x0f);
                let base = if self.rndn(2) != 0 { 0xa4 } else { 0xac };
                self.eb(base + u32::from(cl != 0));
                match m {
                    Some(m) => self.emit_modrm(self.rany(), &m),
                    None => {
                        let a = self.rany();
                        let b = self.rdst();
                        self.eb(0xc0 | (a << 3) | b);
                    }
                }
                if cl == 0 {
                    self.eb(self.rndn(40));
                }
            }
            _ => {
                let sz8 = self.rndn(2) != 0;
                let xadd = self.rndn(2) != 0;
                let use_mem = self.rndn(2) != 0;
                let m = use_mem.then(|| {
                    self.pick_mem_aligned(if sz8 {
                        1
                    } else if op16 {
                        2
                    } else {
                        4
                    })
                });
                let reg = if sz8 { self.rany() } else { self.rdst() };
                if use_mem && self.rndn(4) == 0 {
                    self.eb(0xf0);
                }
                self.emit_prefixes(!sz8 && op16, m.as_ref(), true);
                self.ebs(&[0x0f, (if xadd { 0xc0 } else { 0xb0 }) + u32::from(!sz8)]);
                self.modrm_or_reg(reg, m.as_ref(), || if sz8 { self.rany() } else { self.rdst() });
            }
        }
    }

    fn imm_for(&self, sz8: bool, op16: bool, wide: bool, is_test: bool) {
        let mut v = self.rnd();
        match self.rndn(4) {
            0 => v = 0,
            1 => {
                if is_test {
                    v = 1
                        << self.rndn(if sz8 {
                            8
                        } else if op16 {
                            16
                        } else {
                            32
                        });
                } else {
                    v &= 0xff;
                }
            }
            _ => {}
        }
        if !wide {
            self.eb(v);
        } else if op16 {
            self.ew(v);
        } else {
            self.ed(v);
        }
    }

    /// cmp or test against an immediate, of the register `reg_modrm` or memory `m`.
    fn cmp_test_imm(&self, cmp: bool, sz8: bool, op16: bool, m: Option<&Mf>) {
        if cmp {
            let k = if sz8 {
                0x80
            } else if self.rndn(2) != 0 {
                0x81
            } else {
                0x83
            };
            self.eb(k);
            match m {
                Some(m) => self.emit_modrm(7, m),
                None => self.eb(0xc0 | (7 << 3) | self.rany()),
            }
            self.imm_for(sz8, op16, k == 0x81, false);
        } else {
            self.eb(if sz8 { 0xf6 } else { 0xf7 });
            match m {
                Some(m) => self.emit_modrm(0, m),
                None => self.eb(0xc0 | self.rany()),
            }
            self.imm_for(sz8, op16, !sz8, true);
        }
    }

    fn t_cmpjcc(&self) {
        if self.room() < 72 {
            return;
        }
        let sz = self.rndn(4);
        let (sz8, op16) = (sz == 0, sz == 1);
        let cmp = self.rndn(2) != 0;
        let p16 = || {
            if op16 {
                self.eb(0x66);
            }
        };
        match self.rndn(5) {
            0 => {
                p16();
                self.eb((if cmp { 0x38 } else { 0x84 }) + u32::from(!sz8));
                let a = self.rany();
                let b = self.rany();
                self.eb(0xc0 | (a << 3) | b);
            }
            1 => {
                p16();
                self.cmp_test_imm(cmp, sz8, op16, None);
            }
            2 => {
                let m = self.pick_mem(false);
                self.emit_prefixes(op16, Some(&m), true);
                self.eb(if cmp {
                    if sz8 { 0x3a } else { 0x3b }
                } else if sz8 {
                    0x84
                } else {
                    0x85
                });
                self.emit_modrm(self.rany(), &m);
            }
            3 => {
                let m = self.pick_mem(false);
                self.emit_prefixes(op16, Some(&m), true);
                self.eb((if cmp { 0x38 } else { 0x84 }) + u32::from(!sz8));
                self.emit_modrm(self.rany(), &m);
            }
            _ => {
                let m = self.pick_mem(false);
                self.emit_prefixes(op16, Some(&m), true);
                self.cmp_test_imm(cmp, sz8, op16, Some(&m));
            }
        }
        if self.rndn(4) == 0 {
            let d = self.rdst();
            if self.rndn(2) != 0 {
                self.eb(0xb8 | d);
                self.ed(self.rnd());
            } else {
                self.eb(0x89);
                self.eb(0xc0 | (self.rany() << 3) | d);
            }
        }
        let cc = self.rndn(16);
        self.jcc_over_blob(cc);
    }

    fn t_ccuse(&self) {
        if self.room() < 80 {
            return;
        }
        const ALU: [u32; 7] = [0x38, 0x84, 0x00, 0x28, 0x20, 0x08, 0x30];
        let d = self.rdst();
        let sz = self.rndn(5);
        let (sz8, op16) = (sz == 0, sz == 1);
        let p16 = || {
            if op16 {
                self.eb(0x66);
            }
        };
        match self.rndn(5) {
            0 | 1 => {
                let a = ALU[self.rndn(7) as usize];
                p16();
                self.eb(a + u32::from(!sz8));
                let r = self.rany();
                let rm = if sz8 {
                    self.rany()
                } else if a == 0x38 || a == 0x84 {
                    self.rany()
                } else {
                    d
                };
                self.eb(0xc0 | (r << 3) | rm);
            }
            2 => {
                p16();
                if sz8 {
                    self.eb(0x80);
                    let ext = self.rndn(8);
                    let r = self.rany();
                    self.eb(0xc0 | (ext << 3) | r);
                    self.eb(self.rnd());
                } else {
                    self.eb(0x83);
                    self.eb(0xc0 | (self.rndn(8) << 3) | d);
                    let imm = if self.rndn(3) != 0 { self.rnd() } else { 0 };
                    self.eb(imm);
                }
            }
            3 => {
                p16();
                match self.rndn(4) {
                    0 => self.eb(0x40 | d),
                    1 => self.eb(0x48 | d),
                    2 => self.ebs(&[0xf7, 0xd8 | d]),
                    _ => {
                        self.eb(0xc1);
                        let a = self.rndn(2);
                        let b = if self.rndn(2) != 0 { 1 } else { 3 };
                        self.eb(0xc0 | ((4 + a * b) << 3) | d);
                        self.eb(self.rndn(40));
                    }
                }
            }
            _ => {
                const PICK: [u32; 4] = [0x2e, 0x2f, 0x2e, 0x2f];
                let x = self.rndn(8);
                let y = self.rndn(8);
                let a = MID + self.rndn(0x100) * 8;
                if self.rndn(2) != 0 {
                    self.eb(0x66);
                }
                self.ebs(&[0x0f, 0x10, (x << 3) | 5]);
                self.ed(a);
                if self.rndn(2) != 0 {
                    self.ebs(&[0x0f, 0x10, (y << 3) | 5]);
                    self.ed(a + 8);
                }
                if self.rndn(2) != 0 {
                    self.eb(0x66);
                }
                self.eb(0x0f);
                self.eb(PICK[self.rndn(4) as usize]);
                self.eb(0xc0 | (x << 3) | y);
            }
        }
        let gaps = self.rndn(3);
        for _ in 0..gaps {
            let r = self.rdst();
            match self.rndn(4) {
                0 => {
                    self.eb(0xb8 | r);
                    self.ed(self.rnd());
                }
                1 => {
                    self.eb(0x89);
                    self.eb(0xc0 | (self.rany() << 3) | r);
                }
                2 => {
                    self.eb(0x0f);
                    self.eb(0x90 | self.rndn(16));
                    self.eb(0xc0 | self.rbyte_avoid());
                }
                _ => {
                    self.eb(0x0f);
                    self.eb(0x40 | self.rndn(16));
                    self.eb(0xc0 | (r << 3) | self.rany());
                }
            }
        }
        let r = self.rdst();
        match self.rndn(5) {
            0 => {
                self.eb(0x0f);
                self.eb(0x90 | self.rndn(16));
                self.eb(0xc0 | self.rbyte_avoid());
            }
            1 => {
                self.eb(0x0f);
                self.eb(0x40 | self.rndn(16));
                self.eb(0xc0 | (r << 3) | self.rany());
            }
            2 => {
                let m = self.pick_mem(false);
                self.emit_prefixes(false, Some(&m), true);
                self.eb(0x0f);
                self.eb(0x40 | self.rndn(16));
                self.emit_modrm(self.rdst(), &m);
            }
            3 => {
                if self.rndn(2) != 0 {
                    self.eb(if self.rndn(2) != 0 { 0x11 } else { 0x19 });
                    self.eb(0xc0 | (self.rany() << 3) | r);
                } else {
                    self.eb(0x83);
                    let ext = if self.rndn(2) != 0 { 2 } else { 3 };
                    self.eb(0xc0 | (ext << 3) | r);
                    self.eb(self.rnd());
                }
            }
            _ => {
                let cc = self.rndn(16);
                self.jcc_over_blob(cc);
            }
        }
    }

    fn t_pairs(&self) {
        if self.room() < 40 {
            return;
        }
        let d = self.rdst();
        if self.rndn(2) != 0 {
            const LG: [u32; 3] = [0x21, 0x09, 0x31];
            self.eb(0x89);
            self.eb(0xc0 | (self.rany() << 3) | d);
            if self.rndn(2) != 0 {
                self.eb(LG[self.rndn(3) as usize]);
                self.eb(0xc0 | (self.rany() << 3) | d);
            } else {
                self.eb(0x81);
                let ext = if self.rndn(3) == 0 {
                    4
                } else if self.rndn(2) != 0 {
                    1
                } else {
                    6
                };
                self.eb(0xc0 | (ext << 3) | d);
                self.ed(self.rnd());
            }
            self.eb(if self.rndn(2) != 0 { 0x39 } else { 0x85 });
            let a = self.rany();
            let b = self.rany();
            self.eb(0xc0 | (a << 3) | b);
        } else {
            if self.rndn(2) != 0 {
                self.eb(0x01);
                self.eb(0xc0 | (self.rany() << 3) | d);
            } else {
                self.ebs(&[0x83, 0xc0 | d]);
                self.eb(self.rnd());
            }
            self.eb(0x40 | d);
            let r = self.rdst();
            match self.rndn(3) {
                0 => {
                    self.eb(0x11);
                    self.eb(0xc0 | (self.rany() << 3) | r);
                }
                1 => {
                    self.ebs(&[0x0f, 0x92]);
                    self.eb(0xc0 | self.rbyte_avoid());
                }
                _ => {
                    let cc = 2 + self.rndn(2);
                    self.jcc_over_blob(cc);
                }
            }
        }
    }

    /// add, adc and sbb into memory, as i386 code adds 64-bit values (add [m], lo; adc [m+4], hi): the JIT translates an
    /// adc or sbb into memory whose flags are dead, so half the time a cmp kills them and half the time a setc or an adc
    /// reads them (`emit_rmw_mem`).
    fn t_adcmem(&self) {
        if self.room() < 48 {
            return;
        }
        let n = 1 + self.rndn(3);
        for _ in 0..n {
            let m = self.pick_mem(false);
            let w = self.rndn(4); // 0: byte, 1: word, else dword
            self.emit_prefixes(w == 1, Some(&m), false);
            let kind = self.rndn(4);
            let ext = if self.rndn(2) != 0 { 2 } else { 3 }; // /2 adc, /3 sbb
            if kind == 0 {
                self.eb(if w == 0 { 0x00 } else { 0x01 });
                self.emit_modrm(self.rany(), &m);
            } else if kind == 1 {
                self.eb((if w == 0 { 0x10 } else { 0x11 }) | if ext == 3 { 0x08 } else { 0 });
                self.emit_modrm(self.rany(), &m);
            } else if kind == 2 || w == 0 {
                self.eb(if w == 0 { 0x80 } else { 0x83 });
                self.emit_modrm(ext, &m);
                self.eb(self.rnd());
            } else {
                self.eb(0x81);
                self.emit_modrm(ext, &m);
                self.imm(false, w == 1);
            }
        }
        if self.rndn(2) != 0 {
            // cmp r, r: flags dead
            self.eb(0x39);
            let a = self.rany();
            let b = self.rany();
            self.eb(0xc0 | (a << 3) | b);
        } else if self.rndn(2) != 0 {
            // setc: CF read
            self.ebs(&[0x0f, 0x92]);
            self.eb(0xc0 | self.rbyte_avoid());
        } else {
            // adc r, r: CF read
            self.eb(0x11);
            let a = self.rany();
            let b = self.rdst();
            self.eb(0xc0 | (a << 3) | b);
        }
    }

    fn t_movshift(&self) {
        if self.room() < 40 {
            return;
        }
        let d = self.rdst();
        let mut sr = self.rdst();
        let mut r = self.rdst();
        while sr == d {
            sr = self.rdst();
        }
        while r == d || r == sr {
            r = self.rdst();
        }
        self.ebs(&[0x89, 0xc0 | (sr << 3) | d]);
        let gaps = self.rndi(1, 2);
        for _ in 0..gaps {
            if self.rndn(2) != 0 {
                self.eb(0xb8 | r);
                self.ed(self.rnd());
            } else {
                self.eb(if self.rndn(2) != 0 { 0x01 } else { 0x31 });
                let src = if self.rndn(2) != 0 { sr } else { r };
                self.eb(0xc0 | (src << 3) | r);
            }
        }
        const SH: [u32; 3] = [4, 5, 7];
        self.eb(0xc1);
        self.eb(0xc0 | (SH[self.rndn(3) as usize] << 3) | d);
        self.eb(self.rndi(1, 31) as u32);
        if self.rndn(4) != 0 {
            self.eb(if self.rndn(2) != 0 { 0x39 } else { 0x85 });
            let a = self.rany();
            let b = self.rany();
            self.eb(0xc0 | (a << 3) | b);
        }
    }

    fn t_cntloop(&self) {
        if self.room() < 72 {
            return;
        }
        let r = self.rdst();
        let n = self.rndi(1, 5) as u32;
        let save = self.avoid.get();
        let kind = self.rndn(4);
        let r16 = kind < 2 && self.rndn(6) == 0;
        self.eb(0xb8 | r);
        self.ed(match kind {
            1 => n.wrapping_neg(),
            2 => 0,
            _ => n,
        });
        let top = self.len();
        self.avoid.set(r);
        if kind == 3 {
            self.ebs(&[0x48 | r, 0x74]);
            let at = self.len();
            self.eb(0);
            self.blob(self.rndi(1, 3));
            self.eb(0xeb);
            self.back(top);
            self.land(at, at + 1);
            self.avoid.set(save);
            return;
        }
        self.blob(self.rndi(1, 3));
        self.avoid.set(save);
        if r16 {
            self.eb(0x66);
        }
        if kind == 0 {
            self.eb(0x48 | r);
        } else {
            self.eb(0x40 | r);
        }
        if kind == 2 {
            self.ebs(&[0x83, 0xf8 | r, n]);
        }
        let cc = if kind == 2 {
            if self.rndn(2) != 0 { 0x5 } else { 0x2 }
        } else {
            0x5
        };
        if self.rndn(2) != 0 {
            self.eb(0x70 | cc);
            self.back(top);
        } else {
            self.ebs(&[0x0f, 0x80 | cc]);
            self.ed((top as i64 - (self.len() as i64 + 4)) as u32);
        }
    }

    fn t_btmem(&self) {
        const BT: [u32; 4] = [0xa3, 0xab, 0xb3, 0xbb];
        let r = self.rdst();
        let op16 = self.rndn(4) == 0;
        let k = self.rndn(4);
        self.eb(0xb8 | r);
        self.ed(self.rndn(0x400));
        self.ebs(&[0x81, 0xe8 | r]);
        self.ed(0x200);
        let m = if self.rndn(2) != 0 {
            mf_abs32(MID + self.rndn(0x400))
        } else {
            mf_ebp8(self.rndi(-120, 120))
        };
        if k != 0 && self.rndn(4) == 0 {
            self.eb(0xf0);
        }
        self.emit_prefixes(op16, Some(&m), true);
        self.ebs(&[0x0f, BT[k as usize]]);
        self.emit_modrm(r, &m);
    }

    fn t_cx8(&self) {
        let m = if self.rndn(3) == 0 {
            let base = MID + self.rndn(0x80) * 8;
            let a = base + if self.rndn(4) == 0 { self.rndn(8) } else { 0 };
            self.eb(0xa1);
            self.ed(a);
            self.ebs(&[0x8b, 0x15]);
            self.ed(a + 4);
            if self.rndn(3) == 0 {
                self.eb(0x40 | if self.rndn(2) != 0 { 0 } else { 2 });
            }
            mf_abs32(a)
        } else if self.rndn(2) != 0 {
            self.pick_mem_aligned(8)
        } else {
            self.pick_mem(false)
        };
        if self.rndn(4) != 0 {
            self.eb(0xf0);
        }
        self.emit_prefixes(false, Some(&m), true);
        self.ebs(&[0x0f, 0xc7]);
        self.emit_modrm(1, &m);
    }

    fn t_seg(&self) {
        const ALU: [u32; 8] = [0x00, 0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x38];
        let seg = if self.rndn(3) != 0 { 0x64 } else { 0x65 };
        let sz8 = self.rndn(4) == 0;
        let op16 = !sz8 && self.rndn(4) == 0;
        let asz = if sz8 {
            1
        } else if op16 {
            2
        } else {
            4
        };
        let wide = u32::from(!sz8);
        match self.rndn(9) {
            0 | 1 => {
                let dir = self.rndn(2) != 0;
                let m = self.pick_mem(false);
                self.eb(seg);
                self.emit_prefixes(op16, Some(&m), false);
                self.eb(0x88 + if dir { 2 } else { 0 } + wide);
                let reg = if sz8 || !dir { self.rany() } else { self.rdst() };
                self.emit_modrm(reg, &m);
            }
            2 => {
                self.eb(seg);
                if op16 {
                    self.eb(0x66);
                }
                self.eb(0xa0 + self.rndn(4));
                self.ed(MID + self.rndn(0x400));
            }
            3 => {
                let a = ALU[self.rndn(8) as usize];
                let dir = self.rndn(2) != 0;
                let lock = !dir && a != 0x38 && self.rndn(4) == 0;
                let m = if lock {
                    self.pick_mem_aligned(asz)
                } else {
                    self.pick_mem(false)
                };
                if lock {
                    self.eb(0xf0);
                }
                self.eb(seg);
                self.emit_prefixes(op16, Some(&m), false);
                self.eb(a + if dir { 2 } else { 0 } + wide);
                let reg = if sz8 || !dir { self.rany() } else { self.rdst() };
                self.emit_modrm(reg, &m);
            }
            4 => {
                let pop = self.rndn(2) != 0;
                let depth = self.depth.get();
                if if pop {
                    depth - 4 < -DEPTH_MAX
                } else {
                    depth + 4 > DEPTH_MAX
                } {
                    return;
                }
                let m = self.pick_mem(false);
                self.eb(seg);
                self.eb(if pop { 0x8f } else { 0xff });
                self.emit_modrm(if pop { 0 } else { 6 }, &m);
                self.deeper(if pop { -4 } else { 4 });
            }
            5 => {
                const MX: [u32; 4] = [0xb6, 0xb7, 0xbe, 0xbf];
                let m = self.pick_mem(false);
                self.eb(seg);
                self.emit_prefixes(op16, Some(&m), false);
                self.eb(0x0f);
                self.eb(MX[self.rndn(4) as usize]);
                self.emit_modrm(self.rdst(), &m);
            }
            6 => {
                let n = if self.rndn(2) != 0 { 7 } else { 0 };
                let m = self.pick_mem(false);
                self.eb(seg);
                self.emit_prefixes(op16, Some(&m), false);
                if n == 7 {
                    let k = if sz8 {
                        0x80
                    } else if self.rndn(2) != 0 {
                        0x81
                    } else {
                        0x83
                    };
                    self.eb(k);
                    self.emit_modrm(7, &m);
                    if k == 0x81 {
                        self.imm(false, op16);
                    } else {
                        self.eb(self.rnd());
                    }
                } else {
                    self.eb(if sz8 { 0xf6 } else { 0xf7 });
                    self.emit_modrm(0, &m);
                    self.imm(sz8, op16);
                }
            }
            7 => {
                let m = self.pick_mem(false);
                self.eb(seg);
                self.emit_prefixes(op16, Some(&m), false);
                self.eb(if sz8 { 0xc6 } else { 0xc7 });
                self.emit_modrm(0, &m);
                self.imm(sz8, op16);
            }
            _ => {
                let m = self.pick_mem(false);
                self.eb(seg);
                self.emit_prefixes(self.rndn(4) == 0, Some(&m), false);
                self.ebs(&[0x0f, 0xaf]);
                self.emit_modrm(self.rdst(), &m);
            }
        }
    }
}

// x87.  A table of operands sits at X87TAB in every case's scratch image: doubles that hit each fast-path exit (NaNs
// quiet and signalling, infinities, zeros of both signs, denormals, values at the integer and float range edges),
// floats in the low dword of the next twelve, integers up to 64 bits (eight of them above 2^53, which only an exact
// FILD keeps), control words and MXCSR values, then four doubles that fall halfway between two floats, which precision
// control 24 must round to even.  Stores go to X87OUT, the save images to X87ENV.
const X87TAB: u32 = MID + 0x400;
const X87TAB_N: usize = 64;
const X87MXCSR: u32 = X87TAB + 8 * X87TAB_N as u32;
const X87OUT: u32 = MID + 0x640;
const X87ENV: u32 = X87OUT + 0x100;

#[derive(Clone, Copy, PartialEq)]
enum X87Kind {
    R64,
    R32,
    I16,
    I32,
    I64,
}

#[rustfmt::skip]
const X87TAB_VALUES: [u64; X87TAB_N + 6] = [
    0x0000000000000000, 0x8000000000000000, 0x3ff0000000000000, 0xbff0000000000000,
    0x4000000000000000, 0x3fe0000000000000, 0x3fb999999999999a, 0x400921fb54442d18,
    0x7ff0000000000000, 0xfff0000000000000, 0x7ff8000000000000, 0xfff8000000000000,
    0x7ff4000000000001, 0x7ff800000000beef, 0x0000000000000001, 0x800fffffffffffff,
    0x0010000000000000, 0x7fefffffffffffff, 0x4340000000000001, 0x4330000000000000,
    0x43e0000000000000, 0xc3e0000000000000, 0x41dfffffffc00000, 0xc1e0000000000000,
    0x40dfffc000000000, 0xc0e0000000000000, 0x4004000000000000, 0xc00c000000000000,
    0x7e37e43c8800759c, 0x01a56e1fc2f8f359, 0x3ff0000000000001, 0x3810000000000000,
    0x9e3779b97fc00000, 0x5bd1e9957fa00000, 0x000000007f800000, 0xffffffffff800000,
    0x1234567800000000, 0x8765432180000000, 0x0000000000000001, 0x00000000007fffff,
    0x0000000000800000, 0x000000007f7fffff, 0x000000003fc00000, 0x00000000bdcccccd,
    0x0000000000000000, 0x0000000000000001, 0xffffffffffffffff, 0x0020000000000001,
    0x0123456789abcdef, 0x7fffffffffffffff, 0x8000000000000000, 0x4142434445464748,
    0x00ff00ff00ff00ff, 0xffdfffffffffffff, 0xffffffff80000000, 0x0000000000007fff,
    0x0000000000007fff, 0x0000000000008000, 0x000000007fffffff, 0x0000000080000000,
    0x00000000ffffffff, 0x000000003b9aca00,
    0x0f7f007f027f037f, 0x0c7f13320b7f077f,
    0x00003f8000001f80, 0x00007f8000005f80,
    0x3ff0000010000000, 0xbff0000030000000, 0x4000000010000000, 0x3810000008000000,
];

/// int_to_f80, for the images the initial state hands the engines.
fn x87_int_image(x: i64) -> (u64, u16) {
    if x == 0 {
        return (0, 0);
    }
    let m = x.unsigned_abs();
    let lz = m.leading_zeros();
    ((m << lz), (if x < 0 { 0x8000 } else { 0 }) | (16383 + 63 - lz) as u16)
}

impl Gen {
    fn x87_src(&self, kind: X87Kind) -> u32 {
        let n = X87TAB_N as u32;
        let k = if self.rndn(4) == 0 {
            self.rndn(n - 2)
        } else {
            match kind {
                X87Kind::R64 => {
                    let k = self.rndn(36);
                    if k >= 32 { k + n + 2 - 32 } else { k }
                }
                X87Kind::R32 => 32 + self.rndn(12),
                X87Kind::I64 => 44 + self.rndn(12),
                _ => {
                    if self.rndn(2) != 0 {
                        56 + self.rndn(6)
                    } else {
                        44 + self.rndn(12)
                    }
                }
            }
        };
        X87TAB + 8 * k + if self.rndn(16) == 0 { 4 } else { 0 }
    }

    fn x87_dst(&self) -> u32 {
        X87OUT + 8 * self.rndn(30)
    }

    fn x87_mf(&self, addr: u32) -> Mf {
        match self.rndn(4) {
            0 => mf_abs32(addr),
            1 => Mf {
                md: 2,
                rm: 5,
                dispn: 4,
                disp: addr.wrapping_sub(MID),
                ..Mf::default()
            },
            2 => {
                let base = self.rdst_avoid();
                let d = self.rndi(-64, 64);
                self.eb(0xb8 | base);
                self.ed(addr.wrapping_sub(d as u32));
                Mf {
                    md: 1,
                    rm: base,
                    disp: d as u32,
                    dispn: 1,
                    ..Mf::default()
                }
            }
            _ => {
                let idx = self.rdst_avoid();
                let sc = self.rndn(4);
                let k = self.rndn(8);
                self.eb(0xb8 | idx);
                self.ed(k);
                Mf {
                    md: 2,
                    rm: 4,
                    has_sib: true,
                    sib: (sc << 6) | (idx << 3) | 5,
                    disp: addr.wrapping_sub(MID).wrapping_sub(k << sc),
                    dispn: 4,
                    ..Mf::default()
                }
            }
        }
    }

    /// An x87 instruction on the memory at `addr`: a mapped address, then the opcode and `digit`.
    fn x87_at(&self, addr: u32, opc: u32, digit: u32) {
        let m = self.x87_mf(addr);
        self.eb(opc);
        self.emit_modrm(digit, &m);
    }

    /// A short forward branch on cc over one or two x87 instructions.
    fn x87_skip(&self, cc: u32, depth: i32) {
        self.eb(0x70 | cc);
        let at = self.len();
        self.eb(0);
        let after = self.len();
        let n = self.rndi(1, 2);
        let mut k = 0;
        while k < n && self.room() > 48 {
            k += 1;
            self.x87_op(depth + 1);
        }
        self.land(at, after);
    }

    fn x87_op(&self, depth: i32) {
        const ARITH: [u32; 6] = [0, 1, 4, 5, 6, 7];
        const FCC: [u32; 8] = [0x2, 0x3, 0x4, 0x5, 0x6, 0x7, 0xa, 0xb];
        use X87Kind::{I16, I32, I64, R32, R64};
        let i = self.rndn(8);
        let r = self.rndn(2) != 0;
        if self.room() < 64 {
            return;
        }
        let pick2 = |a: u32, b: u32| if r { a } else { b };
        let src_f = || self.x87_src(if r { R64 } else { R32 });
        let src_i = || self.x87_src(if r { I16 } else { I32 });
        let arith = || ARITH[self.rndn(6) as usize];
        match self.rndn(32) {
            0 | 1 => {
                let a = src_f();
                self.x87_at(a, pick2(0xdd, 0xd9), 0);
            }
            2 => self.ebs(&[0xd9, 0xc0 | i]),
            3 | 4 => {
                let m = self.x87_mf(self.x87_dst());
                self.eb(pick2(0xdd, 0xd9));
                self.emit_modrm(2 + self.rndn(2), &m);
            }
            5 => {
                self.eb(0xdd);
                self.eb((if self.rndn(2) != 0 { 0xd0 } else { 0xd8 }) | i);
            }
            6 => {
                let w = self.rndn(3);
                let a = self.x87_src(match w {
                    0 => I16,
                    1 => I32,
                    _ => I64,
                });
                self.x87_at(a, if w == 1 { 0xdb } else { 0xdf }, if w == 2 { 5 } else { 0 });
            }
            7 => {
                let w = self.rndn(3);
                let m = self.x87_mf(self.x87_dst());
                if w == 2 {
                    if self.rndn(2) != 0 {
                        self.eb(0xdf);
                        self.emit_modrm(7, &m);
                    } else {
                        self.eb(0xdd);
                        self.emit_modrm(1, &m);
                    }
                } else {
                    self.eb(if w == 0 { 0xdf } else { 0xdb });
                    self.emit_modrm(1 + self.rndn(3), &m);
                }
            }
            8 => {
                self.eb(0xd9);
                self.eb(0xe8 + self.rndn(7));
            }
            9..=12 => {
                let o = self.rndn(3);
                self.eb(match o {
                    0 => 0xd8,
                    1 => 0xdc,
                    _ => 0xde,
                });
                let a = arith();
                self.eb(0xc0 | (a << 3) | i);
            }
            13..=15 => {
                let m = self.x87_mf(src_f());
                self.eb(pick2(0xdc, 0xd8));
                self.emit_modrm(arith(), &m);
            }
            16 => {
                let m = self.x87_mf(src_i());
                self.eb(pick2(0xde, 0xda));
                self.emit_modrm(arith(), &m);
            }
            17 => {
                const U: [u32; 4] = [0xe0, 0xe1, 0xfa, 0xfc];
                self.eb(0xd9);
                self.eb(U[self.rndn(4) as usize]);
            }
            18 => self.ebs(&[0xd9, 0xc8 | i]),
            19 | 20 => match self.rndn(6) {
                0 => self.ebs(&[0xd8, pick2(0xd0, 0xd8) | i]),
                1 => self.ebs(&[0xdd, pick2(0xe0, 0xe8) | i]),
                2 => self.ebs(if r { &[0xde, 0xd9] } else { &[0xda, 0xe9] }),
                3 => self.ebs(&[0xd9, 0xe4]),
                4 => {
                    let m = self.x87_mf(src_f());
                    self.eb(pick2(0xdc, 0xd8));
                    self.emit_modrm(2 + self.rndn(2), &m);
                }
                _ => {
                    let m = self.x87_mf(src_i());
                    self.eb(pick2(0xde, 0xda));
                    self.emit_modrm(2 + self.rndn(2), &m);
                }
            },
            21 | 22 => {
                self.eb(if self.rndn(2) != 0 { 0xdb } else { 0xdf });
                self.eb((if self.rndn(2) != 0 { 0xe8 } else { 0xf0 }) | i);
                let cc = FCC[self.rndn(8) as usize];
                match if depth > 1 { 3 } else { self.rndn(4) } {
                    0 => {
                        self.eb(if self.rndn(2) != 0 { 0xda } else { 0xdb });
                        let a = self.rndn(4);
                        let b = self.rndn(8);
                        self.eb(0xc0 | (a << 3) | b);
                    }
                    1 => {
                        self.ebs(&[0x0f, 0x90 | cc]);
                        self.eb(0xc0 | self.rbyte_avoid());
                    }
                    2 => self.x87_skip(cc, depth),
                    _ => {}
                }
            }
            23 => {
                const MASK: [u32; 6] = [0x01, 0x40, 0x41, 0x45, 0x05, 0x44];
                self.ebs(&[0xdf, 0xe0]);
                match if depth > 1 { 2 } else { self.rndn(3) } {
                    0 => {
                        self.eb(0x9e);
                        let cc = FCC[self.rndn(8) as usize];
                        self.x87_skip(cc, depth);
                    }
                    1 => {
                        self.ebs(&[0xf6, 0xc4]);
                        self.eb(MASK[self.rndn(6) as usize]);
                        let cc = 4 + self.rndn(2);
                        self.x87_skip(cc, depth);
                    }
                    _ => {}
                }
            }
            24 => {
                self.eb(if self.rndn(2) != 0 { 0xda } else { 0xdb });
                self.eb(0xc0 | (self.rndn(4) << 3) | i);
            }
            25 => {
                let a = self.x87_dst();
                self.x87_at(a, pick2(0xdd, 0xd9), 7);
            }
            26 => {
                let a = X87TAB + 8 * 62 + 2 * self.rndn(8);
                self.x87_at(a, 0xd9, 5);
            }
            27 => match self.rndn(7) {
                0 => {
                    self.eb(0xdb);
                    self.eb(if self.rndn(4) != 0 { 0xe2 } else { 0xe3 });
                }
                1 => self.eb(0x9b),
                2 => self.ebs(&[0xdd, 0xc0 | i]),
                3 => self.ebs(&[0xdf, 0xc0 | i]),
                4 => self.ebs(&[0xd9, 0xf6]),
                _ => self.ebs(&[0xd9, 0xf7]),
            },
            28 => {
                let a = self.x87_src(I64);
                self.x87_at(a, 0xdf, 5);
                let d = self.x87_dst();
                self.x87_at(d, 0xdf, 7);
            }
            29 => {
                const U: [u32; 6] = [0xe5, 0xf8, 0xfd, 0xf0, 0xf5, 0xf4];
                match self.rndn(4) {
                    0 => {
                        self.eb(0xd9);
                        self.eb(U[self.rndn(6) as usize]);
                    }
                    1 => {
                        let a = if r { self.x87_src(R64) } else { self.x87_dst() };
                        self.x87_at(a, 0xdb, if r { 5 } else { 7 });
                    }
                    k => {
                        let opc = if k == 2 { 0xd9 } else { 0xdd };
                        self.x87_at(X87ENV, opc, 6);
                        if r {
                            self.x87_at(X87ENV, opc, 4);
                        }
                    }
                }
            }
            30 => {
                let a = X87MXCSR + 4 * self.rndn(4);
                let m = self.x87_mf(a);
                self.ebs(&[0x0f, 0xae]);
                self.emit_modrm(2, &m);
            }
            _ => self.blob(1),
        }
    }

    /// x87 in the integer soup, from the reset state and over random scratch bytes.
    fn t_x87(&self) {
        if self.room() < 96 {
            return;
        }
        let n = self.rndi(1, 4);
        for _ in 0..n {
            if self.rndn(3) == 0 {
                let m = self.pick_mem(false);
                self.emit_prefixes(false, Some(&m), false);
                self.eb(if self.rndn(2) != 0 { 0xdd } else { 0xd9 });
                self.emit_modrm(0, &m);
            } else {
                self.x87_op(1);
            }
        }
    }

    /// The register file an x87 case starts from (the module docs say what varies).
    fn x87_state(&self) {
        const CWS: [u16; 12] = [
            0x037f, 0x037f, 0x037f, 0x027f, 0x007f, 0x007f, 0x1332, 0x0f7f, 0x077f, 0x0b7f, 0x0c7f, 0x027f,
        ];
        let fcw = CWS[self.rndn(12) as usize];
        let mxcsr = if self.rndn(10) != 0 {
            0x1f80
        } else {
            0x1f80 | ((self.rndi(1, 3) as u32) << 13)
        };
        let fsw = if self.rndn(2) != 0 {
            0
        } else {
            let v = self.rnd();
            (v & if self.rndn(4) != 0 { 0x473f } else { 0x7f3f }) as u16
        };
        let ftop = self.rndn(8) as u8;
        let mut depth = self.rndi(1, 9);
        if depth > 8 {
            depth = if self.rndn(2) != 0 { 8 } else { 0 };
        }
        {
            let mut c = self.c.borrow_mut();
            c.x87 = true;
            c.fcw = fcw;
            c.mxcsr = mxcsr;
            c.fsw = fsw;
            c.ftop = ftop;
        }
        for k in 0..8 {
            let p = (usize::from(ftop) + k) & 7;
            let t = self.rndn(36) as usize;
            let v = if self.rndn(4) != 0 {
                self.x87tab[if t < 32 { t } else { t + X87TAB_N + 2 - 32 }]
            } else {
                self.sm()
            };
            let held = (k as i32) < depth;
            let keep = held || self.rndn(3) == 0;
            let xm = self.sm();
            let xe = self.rnd() as u16;
            let mut c = self.c.borrow_mut();
            c.fpr[p] = if keep { v } else { 0 };
            if held {
                c.ftw |= 1 << p;
            }
            c.xm[p] = xm;
            c.xe[p] = xe;
            drop(c);
            if self.rndn(4) == 0 {
                self.c.borrow_mut().x_ok |= 1 << p;
                if self.rndn(3) != 0 {
                    let (xm, xe) = x87_int_image(self.x87tab[44 + self.rndn(18) as usize] as i64);
                    let mut c = self.c.borrow_mut();
                    c.xm[p] = xm;
                    c.xe[p] = xe;
                    c.fpr[p] = ocerz::x87::x87_f80_dbits(xm, u32::from(xe));
                }
            }
        }
    }
}

type Tmpl = fn(&Gen);

const TEMPLATES: [(Tmpl, u32); 32] = [
    (Gen::t_alu, 22),
    (Gen::t_grp1, 12),
    (Gen::t_incdec, 8),
    (Gen::t_mov, 18),
    (Gen::t_lea, 6),
    (Gen::t_test, 7),
    (Gen::t_xchg, 5),
    (Gen::t_shift, 12),
    (Gen::t_grp3, 8),
    (Gen::t_imul, 5),
    (Gen::t_misc1, 7),
    (Gen::t_stack, 14),
    (Gen::t_pusha, 3),
    (Gen::t_enter, 2),
    (Gen::t_jcc, 8),
    (Gen::t_jmp, 3),
    (Gen::t_loop, 4),
    (Gen::t_jecxz, 2),
    (Gen::t_call, 4),
    (Gen::t_string, 5),
    (Gen::t_0f, 14),
    (Gen::t_seg, 10),
    (Gen::t_cx8, 4),
    (Gen::t_btmem, 4),
    (Gen::t_cmpjcc, 10),
    (Gen::t_cntloop, 5),
    (Gen::t_ccuse, 10),
    (Gen::t_pairs, 5),
    (Gen::t_movshift, 3),
    (Gen::t_x87, 6),
    (Gen::t_icall, 4),
    (Gen::t_adcmem, 5),
];

impl Gen {
    /// The starting registers of a generated case.
    fn start_state(&self) {
        let mut gpr = [0; 16];
        gpr.iter_mut().for_each(|r| *r = self.sm());
        gpr[RSP as usize] = ESP0;
        gpr[RBP as usize] = SCRATCH_MID;
        let rflags = FIXED_IF | (self.sm() & 0x8d5);
        let memseed = self.sm();
        let mut c = self.c.borrow_mut();
        c.gpr = gpr;
        c.rflags = rflags;
        c.memseed = memseed;
    }
}

fn gen_random(seed: u64, index: u64) -> Case {
    let g = Gen::new(format!("soup#{index}"), seed ^ index.wrapping_mul(0x100_0000_01b3));
    let total: u32 = TEMPLATES.iter().map(|t| t.1).sum();
    let n = g.rndi(3, 14);
    let mut i = 0;
    while i < n && g.room() > 96 {
        i += 1;
        let mut pick = g.rndn(total);
        let mut k = 0;
        while pick >= TEMPLATES[k].1 {
            pick -= TEMPLATES[k].1;
            k += 1;
        }
        TEMPLATES[k].0(&g);
    }
    let depth = g.depth.get();
    if depth > 0 {
        g.ebs(&[0x81, 0xc4]);
        g.ed(depth as u32);
    } else if depth < 0 {
        g.ebs(&[0x81, 0xec]);
        g.ed((-depth) as u32);
    }
    g.start_state();
    let fs = u64::from(g.rndn(0x40)) * 16;
    let gs = u64::from(g.rndn(0x40)) * 16;
    let mut c = g.finish();
    c.fs_base = fs;
    c.gs_base = gs;
    c
}

fn gen_x87(seed: u64, index: u64) -> Case {
    let g = Gen::new(
        format!("x87#{index}"),
        seed ^ index.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ 0x87,
    );
    g.x87_state();
    let n = g.rndi(4, 28);
    let mut i = 0;
    while i < n && g.room() > 96 {
        i += 1;
        g.x87_op(0);
    }
    let mut i = g.rndi(0, 3);
    while i > 0 && g.room() > 32 {
        i -= 1;
        let m = g.x87_mf(g.x87_dst());
        g.eb(0xdd);
        g.emit_modrm(3, &m);
    }
    g.start_state();
    g.finish()
}

fn plant_bytes(g: &Gen, addr: u64, bytes: Vec<u8>) {
    let mut c = g.c.borrow_mut();
    if c.plant.len() < NPLANT && bytes.len() <= 40 {
        c.plant.push(Plant { addr, bytes });
    }
}

fn plant_mark_term(g: &Gen, addr: u64, mark: u32) {
    let mut b = vec![0xb8];
    b.extend(mark.to_le_bytes());
    b.extend([0xff, 0x2d]);
    b.extend((FARPTR as u32).to_le_bytes());
    plant_bytes(g, addr, b);
}

fn plant_mark_retw(g: &Gen, addr: u64, mark: u32) {
    let mut b = vec![0xb8];
    b.extend(mark.to_le_bytes());
    b.extend([0x66, 0xc3]);
    plant_bytes(g, addr, b);
}

impl Gen {
    fn set_flags(&self, f: u32) {
        self.eb(0x68);
        self.ed((f & 0xcd5) | 2);
        self.eb(0x9d);
    }

    fn mov32(&self, r: u32, v: u32) {
        self.eb(0xb8 | r);
        self.ed(v);
    }

    /// `op` then a 32-bit value.
    fn op32(&self, op: &[u32], v: u32) {
        self.ebs(op);
        self.ed(v);
    }

    /// `op` then a ModRM for `m` with `reg`.
    fn opm(&self, op: &[u32], reg: u32, m: Mf) {
        self.ebs(op);
        self.emit_modrm(reg, &m);
    }
}

fn h_highbyte(g: &Gen) {
    g.ebs(&[
        0xb4, 0x5a, 0xb5, 0xa5, 0xb6, 0x7f, 0xb7, 0x80, 0x00, 0xec, 0x28, 0xf7, 0x86, 0xe3, 0xfe, 0xc6,
    ]);
    g.ebs(&[
        0xfe, 0xcf, 0x8a, 0xc4, 0x0f, 0xb6, 0xc7, 0x0f, 0xbe, 0xce, 0x84, 0xfc, 0x38, 0xf5, 0x80, 0xc4, 0x01,
    ]);
    g.ebs(&[
        0xc0, 0xe5, 0x03, 0xf6, 0xde, 0xf6, 0xd7, 0x0f, 0x94, 0xc4, 0x0f, 0x9f, 0xc7,
    ]);
}

fn h_mov_sreg(g: &Gen) {
    g.ebs(&[
        0x8c, 0xc8, 0x8c, 0xd3, 0x8c, 0xd9, 0x8c, 0xc2, 0x8c, 0xe6, 0x8c, 0xef, 0x66, 0x8c, 0xcf,
    ]);
    let m = mf_abs32(MID);
    g.opm(&[0x8c], 1, m);
    g.opm(&[0x8b], 5, m);
}

fn h_highbyte_mem(g: &Gen) {
    g.opm(&[0x8a], 4, mf_abs32(MID));
    g.opm(&[0x88], 7, mf_abs32(MID + 1));
    g.opm(&[0x02], 6, mf_ebp8(4));
    g.opm(&[0x30], 5, mf_ebp8(-8));
    g.opm(&[0x86], 4, mf_ebp8(12));
    g.opm(&[0x0f, 0xb6], 3, mf_ebp8(16));
}

fn h_disp32_abs(g: &Gen) {
    g.opm(&[0x8b], 0, mf_abs32(MID));
    g.opm(&[0x01], 1, mf_abs32(MID + 4));
    g.opm(&[0xc6], 0, mf_abs32(MID + 8));
    g.eb(0x5a);
    g.opm(&[0xff], 0, mf_abs32(MID + 12));
    g.opm(&[0x66, 0x89], 3, mf_abs32(MID + 16));
    g.opm(&[0xf0, 0x01], 6, mf_abs32(MID + 20));
    g.ebs(&[0x83, 0xe7, 0x1f]);
    g.op32(&[0x8b, 0x04, 0xbd], MID);
    g.op32(&[0x8d, 0x14, 0x7d], MID);
}

fn h_moffs(g: &Gen) {
    g.op32(&[0xa1], MID);
    g.op32(&[0xa3], MID + 4);
    g.op32(&[0xa0], MID + 8);
    g.op32(&[0xa2], MID + 9);
    g.op32(&[0x66, 0xa1], MID + 12);
    g.op32(&[0x66, 0xa3], MID + 14);
}

fn h_stack4(g: &Gen) {
    DST.iter().for_each(|&d| g.eb(0x50 | d));
    g.ebs(&[0x54, 0x55, 0x58, 0x59]);
    DST.iter().rev().for_each(|&d| g.eb(0x58 | d));
    g.ebs(&[0x6a, 0xff]);
    g.op32(&[0x68], 0xdead_beef);
    g.ebs(&[0x8f, 0xc0, 0x5b]);
    g.opm(&[0xff], 6, mf_ebp8(32));
    g.opm(&[0x8f], 0, mf_ebp8(36));
}

fn h_stack2(g: &Gen) {
    g.ebs(&[0x66, 0x50, 0x66, 0x51, 0x53, 0x66, 0x68]);
    g.ew(0x1234);
    g.ebs(&[0x66, 0x6a, 0xf0, 0x66, 0x5e, 0x66, 0x5f, 0x5b, 0x66, 0x59, 0x66, 0x58]);
}

fn h_pushf_popf(g: &Gen) {
    g.set_flags(0x8d5);
    g.ebs(&[0x9c, 0x9d, 0x66, 0x9c, 0x66, 0x9d]);
    g.set_flags(0x001);
    g.ebs(&[0x9f, 0x9e]);
    g.set_flags(0x400);
    g.eb(0xfc);
    g.set_flags(0x0c5);
}

fn h_pusha_popa(g: &Gen) {
    g.eb(0x60);
    for (i, &d) in DST.iter().enumerate() {
        g.mov32(d, 0xa5a5_a500 | i as u32);
    }
    g.ebs(&[0x83, 0xec, 0x10, 0x83, 0xc4, 0x10, 0x61, 0x66, 0x60]);
    for (i, &d) in DST.iter().enumerate() {
        g.mov32(d, 0x5a5a_0000 | i as u32);
    }
    g.ebs(&[0x66, 0x61]);
}

fn h_bcd(g: &Gen) {
    #[rustfmt::skip]
    const ROWS: [(u32, u32, u32); 26] = [
        (0x0005, 0x000, 0x27), (0x000a, 0x000, 0x27), (0x009a, 0x000, 0x27),
        (0x0099, 0x001, 0x27), (0x00ff, 0x000, 0x27), (0x00fa, 0x011, 0x27),
        (0x0005, 0x000, 0x2f), (0x000a, 0x000, 0x2f), (0x009a, 0x000, 0x2f),
        (0x0003, 0x010, 0x2f), (0x0000, 0x001, 0x2f), (0x0005, 0x011, 0x2f),
        (0x1205, 0x000, 0x37), (0x120a, 0x000, 0x37), (0x12ff, 0x000, 0x37),
        (0x12fa, 0x000, 0x37), (0xff0b, 0x000, 0x37), (0x1205, 0x010, 0x37),
        (0x1205, 0x000, 0x3f), (0x120a, 0x000, 0x3f), (0x12ff, 0x000, 0x3f),
        (0x000a, 0x000, 0x3f), (0x1203, 0x010, 0x3f), (0x1205, 0x010, 0x3f),
        (0x00aa, 0x000, 0xd6), (0x00aa, 0x001, 0xd6),
    ];
    for (i, &(ax, fl, op)) in ROWS.iter().enumerate() {
        let i = i as u32;
        g.ebs(&[0x66, 0xb8]);
        g.ew(ax);
        g.set_flags(fl);
        g.eb(op);
        g.op32(&[0x66, 0xa3], MID + 0x100 + 4 * i);
        g.ebs(&[0x9c, 0x59]);
        g.op32(&[0x89, 0x0d], MID + 0x200 + 4 * i);
    }
}

fn h_aam_aad(g: &Gen) {
    const BASES: [u32; 6] = [0x0a, 0x01, 0x02, 0x10, 0x7f, 0xff];
    for (i, &base) in BASES.iter().enumerate() {
        let i = i as u32;
        g.ebs(&[0x66, 0xb8]);
        g.ew(0x1234 + 0x1111 * i);
        g.ebs(&[0xd4, base]);
        g.op32(&[0x66, 0xa3], MID + 0x300 + 4 * i);
        g.ebs(&[0x66, 0xb8]);
        g.ew(0x0509 + 0x0101 * i);
        g.ebs(&[0xd5, base]);
        g.op32(&[0x66, 0xa3], MID + 0x340 + 4 * i);
    }
}

fn h_jmp16(g: &Gen) {
    g.ebs(&[0x66, 0xe9]);
    g.ew(0x0400);
    plant_mark_term(g, 0x4404, 0x1111_1111);
    plant_mark_term(g, CODE32 + 0x404, 0x2222_2222);
}

fn h_jcc16(g: &Gen) {
    g.ebs(&[0x31, 0xc0, 0x66, 0x0f, 0x84]);
    g.ew(0x0400);
    plant_mark_term(g, 0x4407, 0x1111_1111);
    plant_mark_term(g, CODE32 + 0x407, 0x2222_2222);
}

fn h_call16(g: &Gen) {
    g.ebs(&[0x66, 0xe8]);
    g.ew(0x0100);
    g.op32(&[0xb8], 0x4444_4444);
    plant_mark_retw(g, 0x4104, 0x1111_1111);
    plant_mark_retw(g, CODE32 + 0x104, 0x2222_2222);
    plant_mark_term(g, 0x4004, 0x3333_3333);
}

fn h_near32(g: &Gen) {
    g.ebs(&[0x31, 0xc0, 0xeb, 0x02, 0x90, 0x90, 0x83, 0xf8, 0x00, 0x74, 0x05]);
    g.op32(&[0xb8], 0xbadb_ad00);
    g.op32(&[0x0f, 0x85], 5);
    g.op32(&[0xb9], 0xbadb_ad01);
    g.op32(&[0xe9], 5);
    g.op32(&[0xba], 0xbadb_ad02);
    g.op32(&[0xe8], 7);
    g.op32(&[0xbb], 0xbadb_ad03);
    g.ebs(&[0xeb, 0x01, 0xc3]);
}

fn h_loops(g: &Gen) {
    g.ebs(&[0x31, 0xd2]);
    g.op32(&[0xb9], 5);
    g.ebs(&[0x42, 0xe2, 0xfd]);
    g.op32(&[0xb9], 4);
    g.ebs(&[0x42, 0x85, 0xd2, 0xe1, 0xfb]);
    g.op32(&[0xb9], 4);
    g.ebs(&[0x42, 0x85, 0xd2, 0xe0, 0xfb]);
    g.op32(&[0xb9], 0x0001_0003);
    g.ebs(&[0x42, 0x67, 0xe2, 0xfc, 0x31, 0xc9, 0xe3, 0x05]);
    g.op32(&[0xb8], 0xbadb_ad04);
    g.op32(&[0xb9], 0x0001_0000);
    g.ebs(&[0x67, 0xe3, 0x05]);
    g.op32(&[0xb8], 0xbadb_ad05);
}

fn h_string(g: &Gen) {
    let count = |n: u32, rest: &[u32]| {
        g.op32(&[0xb9], n);
        g.ebs(rest);
    };
    g.mov32(RSI, MID + 0x40);
    g.mov32(RDI, MID + 0x80);
    g.eb(0xfc);
    count(8, &[0xf3, 0xa4]);
    count(4, &[0xf3, 0xa5]);
    count(4, &[0xf3, 0x66, 0xa5]);
    count(4, &[0xf3, 0xab]);
    g.ebs(&[0xac, 0xad]);
    count(8, &[0xf2, 0xae]);
    count(4, &[0xf3, 0xa7]);
    g.mov32(RSI, MID + 0x140);
    g.mov32(RDI, MID + 0x180);
    g.eb(0xfd);
    count(8, &[0xf3, 0xa4]);
    count(4, &[0xf3, 0xa5]);
    count(4, &[0xf3, 0xaa]);
    g.ebs(&[0xa6, 0xa7, 0xfc]);
    g.mov32(RSI, LOW16 as u32 + 0x100);
    g.mov32(RDI, LOW16 as u32 + 0x200);
    count(4, &[0x67, 0xf3, 0xa5]);
    count(6, &[0x67, 0xf3, 0xa4]);
    g.ebs(&[0x67, 0xac, 0x67, 0xaa]);
}

fn h_shift32(g: &Gen) {
    const CNT: [u32; 9] = [0, 1, 7, 8, 15, 16, 31, 32, 33];
    for n in 0..8 {
        for (i, &cnt) in CNT.iter().enumerate() {
            g.mov32(RBX, 0x8765_4321);
            g.ebs(&[0xc1, 0xc0 | (n << 3) | 3, cnt]);
            g.op32(&[0x89, 0x1d], MID + 0x400 + 4 * (n * 9 + i as u32));
        }
    }
}

fn h_shift8_16(g: &Gen) {
    const CNT: [u32; 6] = [0, 1, 7, 8, 16, 33];
    for n in 0..8 {
        for cnt in CNT {
            g.ebs(&[0xb3, 0x9c, 0xc0, 0xc0 | (n << 3) | 3, cnt, 0x66, 0xbb]);
            g.ew(0x8421);
            g.ebs(&[0x66, 0xc1, 0xc0 | (n << 3) | 3, cnt]);
        }
    }
    g.ebs(&[0xb1, 0x21, 0xd3, 0xe0, 0xd3, 0xf8, 0xd2, 0xd8, 0xd1, 0xe3, 0xd0, 0xd7]);
}

fn h_shld_shrd(g: &Gen) {
    g.mov32(RAX, 0x1234_5678);
    g.mov32(RBX, 0xfedc_ba98);
    g.ebs(&[
        0xb1, 0x0c, 0x0f, 0xa4, 0xd8, 0x00, 0x0f, 0xa4, 0xd8, 0x10, 0x0f, 0xa5, 0xd8, 0x0f, 0xac, 0xd8, 0x07,
    ]);
    g.ebs(&[0x0f, 0xad, 0xd8, 0x66, 0x0f, 0xa4, 0xd8, 0x05, 0x66, 0x0f, 0xad, 0xd8]);
    g.op32(&[0x0f, 0xa4, 0x1d], MID + 0x40);
    g.eb(0x09);
}

fn h_muldiv(g: &Gen) {
    g.mov32(RAX, 0x0000_fedc);
    g.ebs(&[0xb1, 0x07, 0xb4, 0x00, 0xf6, 0xf1, 0x66, 0x98, 0xf6, 0xf9]);
    g.mov32(RAX, 0x89ab_cdef);
    g.ebs(&[0x31, 0xd2]);
    g.op32(&[0xb9], 0x1234);
    g.ebs(&[0xf7, 0xf1]);
    g.mov32(RAX, 0x89ab_cdef);
    g.eb(0x99);
    g.op32(&[0xb9], 0x0123);
    g.ebs(&[0xf7, 0xf9, 0x66, 0x31, 0xd2, 0x66, 0xb9]);
    g.ew(0x0037);
    g.ebs(&[0x66, 0xf7, 0xf1, 0x66, 0x99, 0x66, 0xf7, 0xf9]);
    g.mov32(RAX, 0xdead_beef);
    g.ebs(&[0xf7, 0xe3]);
    g.mov32(RAX, 0xdead_beef);
    g.ebs(&[0xf7, 0xeb, 0xf6, 0xe3, 0xf6, 0xeb, 0x66, 0xf7, 0xe3, 0x0f, 0xaf, 0xc3]);
    g.op32(&[0x69, 0xc3], 0x1234);
    g.ebs(&[0x6b, 0xc3, 0xf0, 0xf7, 0xd8, 0xf7, 0xd0]);
}

fn h_bt(g: &Gen) {
    const BT: [u32; 4] = [0xa3, 0xab, 0xb3, 0xbb];
    for (i, &op) in BT.iter().enumerate() {
        g.mov32(RCX, 0x1f + i as u32 * 8);
        g.ebs(&[0x0f, op, 0xcb, 0x66, 0x0f, op, 0xcb]);
    }
    for i in 0..4 {
        g.ebs(&[0x0f, 0xba, 0xc0 | ((4 + i) << 3) | 3, 0x25]);
        g.op32(&[0x0f, 0xba, ((4 + i) << 3) | 5], MID + 0x60);
        g.eb(0x11);
    }
    g.ebs(&[
        0x0f, 0xbc, 0xc3, 0x0f, 0xbd, 0xc3, 0x31, 0xdb, 0x0f, 0xbc, 0xc3, 0x0f, 0xc8, 0x0f, 0xcb,
    ]);
}

fn h_setcc_cmov(g: &Gen) {
    g.ebs(&[0x39, 0xd8]);
    for cc in 0..16 {
        g.ebs(&[
            0x0f,
            0x90 | cc,
            0xc0 | (cc & 7),
            0x0f,
            0x40 | cc,
            0xd6,
            0x66,
            0x0f,
            0x40 | cc,
            0xd7,
        ]);
    }
    for cc in 0..16 {
        g.op32(&[0x0f, 0x90 | cc, 0x05], MID + 0x80 + cc);
        g.op32(&[0x0f, 0x40 | cc, 0x1d], MID + 0xa0);
    }
}

fn h_movzx_movsx(g: &Gen) {
    for r in 0..8 {
        g.ebs(&[0x0f, 0xb6, 0xc0 | r, 0x0f, 0xbe, 0xc8 | r]);
    }
    g.ebs(&[0x0f, 0xb7, 0xc3, 0x0f, 0xbf, 0xcb]);
    g.op32(&[0x0f, 0xb6, 0x05], MID + 0x10);
    g.op32(&[0x0f, 0xbf, 0x0d], MID + 0x14);
    g.ebs(&[0x66, 0x0f, 0xb6, 0xc3]);
}

fn h_zeroext(g: &Gen) {
    {
        let mut c = g.c.borrow_mut();
        for (r, v) in [
            (RAX, 0x11),
            (RCX, 0x22),
            (RDX, 0x33),
            (RBX, 0x44),
            (RSI, 0x55),
            (RDI, 0x66),
        ] {
            c.gpr[r as usize] = v * 0x0101_0101_0000_0000;
        }
    }
    g.mov32(RAX, 0xff);
    g.ebs(&[0x66, 0xb9]);
    g.ew(0xbeef);
    g.ebs(&[
        0xb2, 0x7f, 0xb7, 0x33, 0x01, 0xc6, 0x31, 0xff, 0x0f, 0xb6, 0xc3, 0x8d, 0x0c, 0x24, 0x89, 0xe0,
    ]);
}

fn h_addr16(g: &Gen) {
    let low = LOW16 as u32;
    g.ebs(&[0x66, 0xbb]);
    g.ew(low + 0x20);
    g.ebs(&[0x66, 0xbe]);
    g.ew(0x0010);
    g.ebs(&[0x66, 0xbf]);
    g.ew(0x0020);
    g.ebs(&[0x67, 0x8b, 0x40, 0x04, 0x67, 0x89, 0x49, 0x08, 0x67, 0x8a, 0x94]);
    g.ew(low);
    g.ebs(&[0x67, 0x8b, 0x1e]);
    g.ew(low + 0x40);
    g.ebs(&[0x67, 0x66, 0x89, 0x85]);
    g.ew(low);
    g.ebs(&[0x67, 0xc6, 0x85]);
    g.ew(low + 0x10);
    g.ebs(&[0x5a, 0x67, 0x8d, 0x41, 0x7f, 0x67, 0x8d, 0x1e]);
    g.ew(0xffff);
    g.ebs(&[0x67, 0x8b, 0x86]);
    g.ew(low.wrapping_sub(MID & 0xffff) & 0xffff);
}

fn h_lea(g: &Gen) {
    g.ebs(&[0x83, 0xe1, 0x0f]);
    g.op32(&[0x8d, 0x05], 0x1234_5678);
    g.op32(&[0x8d, 0x04, 0x8d], 0x1000);
    g.ebs(&[
        0x8d, 0x44, 0x8d, 0x10, 0x8d, 0x04, 0x24, 0x8d, 0x44, 0x24, 0x08, 0x8d, 0x45, 0x00,
    ]);
    g.ebs(&[0x66, 0x8d, 0x45, 0x04, 0x8d, 0x0c, 0x49]);
}

fn h_seg_prefix(g: &Gen) {
    for seg in [0x2e, 0x36, 0x3e, 0x26] {
        g.ebs(&[seg, 0x8b, 0x45, 0x00, seg, 0x89, 0x4d, 0x04]);
    }
    g.op32(&[0x64, 0x8b, 0x05], MID);
    g.op32(&[0x65, 0x8b, 0x0d], MID);
}

fn h_enter_leave(g: &Gen) {
    g.ebs(&[
        0x55, 0x89, 0xe5, 0x83, 0xec, 0x20, 0x89, 0x45, 0xfc, 0x8b, 0x4d, 0xfc, 0xc9,
    ]);
    g.ebs(&[
        0x55, 0x89, 0xe5, 0x83, 0xec, 0x10, 0x89, 0x5d, 0xf8, 0x66, 0x8b, 0x55, 0xf8, 0xc9,
    ]);
    g.ebs(&[0x55, 0x89, 0xe5, 0xc9]);
}

fn h_xchg_lock(g: &Gen) {
    g.op32(&[0x87, 0x1d], MID + 0x10);
    g.op32(&[0x86, 0x0d], MID + 0x14);
    g.op32(&[0xf0, 0x01, 0x1d], MID + 0x18);
    g.op32(&[0xf0, 0x0f, 0xc1, 0x1d], MID + 0x1c);
    g.op32(&[0x8b, 0x05], MID + 0x20);
    g.op32(&[0xf0, 0x0f, 0xb1, 0x1d], MID + 0x20);
    g.op32(&[0xb8], 0xdead_beef);
    g.op32(&[0xf0, 0x0f, 0xb1, 0x1d], MID + 0x20);
    g.ebs(&[0x91, 0x93, 0x97, 0x66, 0x91, 0x90]);
}

fn h_conv_flags(g: &Gen) {
    g.mov32(RAX, 0xffff_8000);
    g.ebs(&[
        0x98, 0x99, 0x66, 0x98, 0x66, 0x99, 0xf8, 0xf5, 0xf9, 0xf5, 0xfd, 0xfc, 0x9f, 0x9e, 0xd6, 0xf9, 0xd6,
    ]);
}

fn h_esp_sib(g: &Gen) {
    g.ebs(&[
        0x50, 0x51, 0x52, 0x53, 0x8b, 0x04, 0x24, 0x8b, 0x4c, 0x24, 0x04, 0x89, 0x54, 0x24, 0x08,
    ]);
    g.ebs(&[0x83, 0x44, 0x24, 0x0c, 0x01]);
    g.op32(&[0x8b, 0x84, 0x24], 0x10);
    g.ebs(&[0x83, 0xe1, 0x03, 0x8b, 0x04, 0x8c, 0x83, 0xc4, 0x10]);
}

fn h_callret(g: &Gen) {
    // A short jmp over `body`, then a call of it.
    let skip = |g: &Gen, body: &[u32]| {
        g.eb(0xeb);
        let j = g.len();
        g.eb(0);
        let at = g.len();
        g.ebs(body);
        g.land(j, j + 1);
        at
    };
    let call = |g: &Gen, target: usize| {
        g.eb(0xe8);
        let at = g.len();
        g.ed(0);
        g.patch32(at, (target as i64 - g.len() as i64) as u32);
    };
    let c1 = skip(g, &[0x40, 0xc3]);
    call(g, c1);
    let c2 = skip(g, &[0x41, 0xc2, 0x08, 0x00]);
    g.ebs(&[0x6a, 0x11, 0x6a, 0x22]);
    call(g, c2);
    let c3 = skip(g, &[0x42, 0xc3]);
    g.op32(&[0xbb], (CODE32 as usize + c3) as u32);
    g.op32(&[0x89, 0x1d], MID + 0x30);
    g.ebs(&[0xff, 0xd3]);
    g.op32(&[0xff, 0x15], MID + 0x30);
    g.eb(0x68);
    let at = g.len();
    g.ed(0);
    g.ebs(&[0xff, 0xe3]);
    g.patch32(at, (CODE32 as usize + g.len()) as u32);
}

fn fs_op(g: &Gen, seg: u32, op: u32, reg: u32, off: u32) {
    g.op32(&[seg, op, (reg << 3) | 5], off);
}

fn h_seh_teb(g: &Gen) {
    let teb = TEB as u32;
    {
        let mut c = g.c.borrow_mut();
        c.fs_base = TEB;
        c.gs_base = TEB + 0x200;
    }
    for (off, v) in [(0x18, teb), (0x2c, teb + 0x100), (0x00, 0xffff_ffff)] {
        g.op32(&[0x64, 0xc7, 0x05], off);
        g.ed(v);
    }
    for f in 0..2 {
        g.op32(&[0x68], 0x0040_1000 + 0x1000 * f);
        fs_op(g, 0x64, 0xff, 6, 0);
        fs_op(g, 0x64, 0x89, 4, 0);
    }
    g.op32(&[0x64, 0xa1], 0x18);
    g.ebs(&[0x8b, 0x50, 0x2c]);
    fs_op(g, 0x64, 0x8b, 1, 0x2c);
    g.ebs(&[0x8b, 0x59, 0x04]);
    g.mov32(RSI, 0x10);
    g.ebs(&[0x64, 0x8b, 0x7e, 0x20]);
    g.op32(&[0x64, 0x01, 0x3c, 0x75], 0x08);
    fs_op(g, 0x64, 0x39, 0, 0x18);
    fs_op(g, 0x64, 0xff, 0, 0x40);
    g.op32(&[0x64, 0xf0, 0x0f, 0xc1, 0x05], 0x48);
    g.op32(&[0xf0, 0x64, 0x0f, 0xb1, 0x0d], 0x4c);
    fs_op(g, 0x64, 0x87, 2, 0x50);
    g.op32(&[0x65, 0xa1], 0x10);
    g.op32(&[0x65, 0xa3], 0x14);
    fs_op(g, 0x65, 0x89, 3, 0x18);
    g.op32(&[0x65, 0x66, 0x89, 0x0d], 0x1c);
    g.op32(&[0x65, 0x88, 0x2d], 0x1f);
    g.ebs(&[0x8b, 0x04, 0x24]);
    g.op32(&[0x64, 0xa3], 0);
    g.ebs(&[0x83, 0xc4, 0x08]);
    fs_op(g, 0x64, 0x8f, 0, 0);
    g.ebs(&[0x83, 0xc4, 0x04]);
    g.op32(&[0x64, 0x0f, 0xb6, 0x05], 0x2c);
    g.op32(&[0x64, 0x0f, 0xbf, 0x0d], 0x18);
    g.op32(&[0x64, 0x0f, 0xaf, 0x15], 0x18);
    fs_op(g, 0x64, 0xff, 6, 0x18);
    g.eb(0x58);
}

/// `op` on [ebp+d] with register or extension `reg`.
fn bp8(g: &Gen, op: &[u32], reg: u32, d: i32) {
    g.ebs(op);
    g.eb(0x45 | (reg << 3));
    g.eb(d as u32);
}

fn h_atomics32(g: &Gen) {
    const XADD: &[u32] = &[0xf0, 0x0f, 0xc1];
    const XADDW: &[u32] = &[0xf0, 0x66, 0x0f, 0xc1];
    const XADDB: &[u32] = &[0xf0, 0x0f, 0xc0];
    const XADDN: &[u32] = &[0x0f, 0xc1];
    const CX: &[u32] = &[0xf0, 0x0f, 0xb1];
    const CXB: &[u32] = &[0xf0, 0x0f, 0xb0];
    const CXW: &[u32] = &[0xf0, 0x66, 0x0f, 0xb1];
    const XCHG: &[u32] = &[0x87];
    const XCHGB: &[u32] = &[0x86];
    const MOVL: &[u32] = &[0x8b];
    const MOVW: &[u32] = &[0x66, 0x8b];
    const LSUB: &[u32] = &[0xf0, 0x29];
    const LAND: &[u32] = &[0xf0, 0x21];
    const LINC: &[u32] = &[0xf0, 0xff];
    const LDECW: &[u32] = &[0xf0, 0x66, 0xff];
    const LNOT: &[u32] = &[0xf0, 0xf7];
    const ADD: &[u32] = &[0x01];
    const TEST: &[u32] = &[0x85];
    const INCB: &[u32] = &[0xfe];
    const NOTW: &[u32] = &[0x66, 0xf7];
    const CX8: &[u32] = &[0xf0, 0x0f, 0xc7];
    const CX8N: &[u32] = &[0x0f, 0xc7];
    g.mov32(RAX, 0x1122_3344);
    g.mov32(RCX, 0x5566_7788);
    g.ebs(&[
        0x87, 0xc1, 0x87, 0xc9, 0x66, 0x87, 0xd3, 0x86, 0xe0, 0x86, 0xf7, 0x86, 0xc3, 0x86, 0xe4, 0x93,
    ]);
    g.ebs(&[0x66, 0x96]);
    g.mov32(RAX, 5);
    for (op, reg, d) in [
        (XADD, 0, 0x10),
        (XADDW, 0, 0x14),
        (XADDB, 5, 0x17),
        (XADDN, 2, 0x18),
        (MOVL, 0, 0x20),
        (CX, 3, 0x20),
        (CX, 1, 0x20),
        (CXB, 2, 0x24),
        (MOVW, 0, 0x26),
        (CXW, 6, 0x26),
        (XCHG, 6, 0x28),
        (XCHGB, 1, 0x2c),
    ] {
        bp8(g, op, reg, d);
    }
    g.ebs(&[0xf0, 0x83, 0x45, 0x30, 0x07]);
    bp8(g, LSUB, 0, 0x30);
    bp8(g, LAND, 1, 0x34);
    g.ebs(&[0xf0, 0x66, 0x81, 0x4d, 0x38]);
    g.ew(0x0101);
    g.ebs(&[0xf0, 0x80, 0x75, 0x3a, 0x5a]);
    for (op, reg, d) in [
        (LINC, 0, 0x3c),
        (LDECW, 1, 0x40),
        (LNOT, 2, 0x44),
        (LNOT, 3, 0x48),
        (ADD, 7, 0x4c),
    ] {
        bp8(g, op, reg, d);
    }
    g.ebs(&[0x83, 0x7d, 0x4c, 0x03]);
    for (op, reg, d) in [
        (TEST, 0, 0x4c),
        (INCB, 0, 0x50),
        (NOTW, 2, 0x52),
        (XADD, 0, 0x59),
        (CX, 3, 0x5e),
        (XCHG, 2, 0x63),
        (LINC, 0, 0x67),
        (MOVL, 0, -0x10),
        (MOVL, 2, -0x0c),
    ] {
        bp8(g, op, reg, d);
    }
    g.mov32(RBX, 0x1234_5678);
    g.mov32(RCX, 0x9abc_def0);
    bp8(g, CX8, 1, -0x10);
    g.ebs(&[0x9c, 0x5f]);
    bp8(g, CX8, 1, -0x10);
    g.ebs(&[0x9c, 0x5e]);
    bp8(g, CX8N, 1, -0x10);
    bp8(g, CX8, 1, -0x1d);
    g.op32(&[0x64, 0xf0, 0x0f, 0xc7, 0x0d], MID + 0x58);
}

fn h_lock_many(g: &Gen) {
    const XADD: &[u32] = &[0xf0, 0x0f, 0xc1];
    const CX8: &[u32] = &[0xf0, 0x0f, 0xc7];
    g.mov32(RAX, 3);
    for k in 0..40 {
        g.ebs(&[0xf0, 0x83, 0x45, (-0x80 + 4 * k) as u32, 0x01]);
    }
    bp8(g, XADD, 0, 0x31);
    bp8(g, XADD, 0, 0x40);
    bp8(g, CX8, 1, 0x48);
    bp8(g, CX8, 1, 0x53);
}

fn h_bt32(g: &Gen) {
    const BT: [u32; 4] = [0xa3, 0xab, 0xb3, 0xbb];
    {
        let mut c = g.c.borrow_mut();
        c.gpr[RDX as usize] = 0xa5a5_a5a5_f0f0_f0f0;
        c.gpr[RBX as usize] = 0x5a5a_5a5a_0f0f_0f0f;
    }
    for i in 0..4u32 {
        let op = BT[i as usize];
        g.mov32(RCX, 0x40 + 9 * i);
        g.ebs(&[0x0f, op, 0xca, 0x9c, 0x5e, 0x66, 0x0f, op, 0xcb]);
        g.ebs(&[0x0f, 0xba, 0xc0 | ((4 + i) << 3) | 2, 0x3f - 5 * i]);
        g.ebs(&[0x66, 0x0f, 0xba, 0xc0 | ((4 + i) << 3) | 3, 0x1d]);
    }
    const OFFS: [i32; 6] = [0, 7, 8, 0x1ff, -1, -0x200];
    for (i, &off) in OFFS.iter().enumerate() {
        g.mov32(RCX, off as u32);
        g.ebs(&[0x0f, 0xa3, 0x4d, 0x40, 0x9c, 0x5f]);
        g.op32(&[0x66, 0x0f, 0xa3, 0x0d], MID + 0x100);
        g.ebs(&[0x0f, 0xba, 0x65, 0x44, 3 + 11 * i as u32]);
    }
    g.ebs(&[0x0f, 0xa3, 0xc8, 0x0f, 0x92, 0xc0, 0x0f, 0xab, 0xcb]);
}

fn h_comis_cc(g: &Gen) {
    const PAIRS: [[u32; 2]; 5] = [
        [0x3f80_0000, 0x3f80_0000],
        [0x3f80_0000, 0x4000_0000],
        [0x4000_0000, 0x3f80_0000],
        [0x7fc0_0000, 0x3f80_0000],
        [0x8000_0000, 0x0000_0000],
    ];
    const CCS: [u32; 8] = [0x7, 0x3, 0x2, 0x6, 0x4, 0x5, 0xa, 0xb];
    const IV: [[u32; 2]; 5] = [[1, 1], [1, 2], [2, 1], [0, 0], [0, 0]];
    for p in 0..10u32 {
        let dbl = p >= 5;
        let case = (p % 5) as usize;
        if !dbl {
            g.mov32(RAX, PAIRS[case][0]);
            g.ebs(&[0x66, 0x0f, 0x6e, 0xc0]);
            g.mov32(RAX, PAIRS[case][1]);
            g.ebs(&[0x66, 0x0f, 0x6e, 0xc8]);
        } else if case == 3 {
            g.ebs(&[0x66, 0x0f, 0x76, 0xc0]);
            g.mov32(RAX, 1);
            g.ebs(&[0xf2, 0x0f, 0x2a, 0xc8]);
        } else {
            g.mov32(RAX, IV[case][0]);
            g.ebs(&[0xf2, 0x0f, 0x2a, 0xc0]);
            g.mov32(RAX, IV[case][1]);
            g.ebs(&[0xf2, 0x0f, 0x2a, 0xc8]);
        }
        if dbl {
            g.eb(0x66);
        }
        g.ebs(&[0x0f, if p & 1 != 0 { 0x2f } else { 0x2e }, 0xc1]);
        for half in 0..2u32 {
            for k in 0..4 {
                g.ebs(&[0x0f, 0x90 | CCS[(4 * half + k) as usize], 0xc0 | k]);
            }
            for r in 0..4u32 {
                g.op32(&[0x89, 0x05 | (r << 3)], MID + 0x300 + 32 * p + 16 * half + 4 * r);
            }
        }
        g.ebs(&[0x0f, 0x47, 0xf3, 0x0f, 0x42, 0xfa]);
    }
}

const fn tab(k: u32) -> u32 {
    X87TAB + 8 * k
}

const fn out(k: u32) -> u32 {
    X87OUT + 8 * k
}

fn x87m(g: &Gen, opc: u32, digit: u32, addr: u32) {
    g.op32(&[opc, (digit << 3) | 5], addr);
}

fn x87_hand_state(g: &Gen, fcw: u16, fsw: u16) {
    let mut c = g.c.borrow_mut();
    c.x87 = true;
    c.fcw = fcw;
    c.fsw = fsw;
    c.mxcsr = 0x1f80;
}

/// Delphi's Move(): fild qword / fistp qword must copy all eight bytes.
fn h_x87_courier(g: &Gen) {
    x87_hand_state(g, 0x037f, 0);
    for k in 0..12 {
        x87m(g, 0xdf, 5, tab(44 + k));
        x87m(g, 0xdf, 7, out(k));
    }
    g.op32(&[0xbe], tab(48));
    g.op32(&[0xbf], out(20));
    g.ebs(&[0xdf, 0x2e, 0xdf, 0x3f, 0xdf, 0x6e, 8, 0xdf, 0x7f, 8]);
    x87m(g, 0xdf, 5, tab(49));
    x87m(g, 0xdf, 5, tab(53));
    x87m(g, 0xdf, 7, out(24));
    x87m(g, 0xdf, 7, out(25));
}

/// Delphi's Trunc(): chop through a control word saved and restored around fistp.
fn h_x87_trunc(g: &Gen) {
    const VALS: [u32; 5] = [26, 27, 6, 22, 21];
    x87_hand_state(g, 0x1332, 0);
    for v in VALS {
        x87m(g, 0xdd, 0, tab(v));
        g.ebs(&[
            0x83, 0xec, 12, 0xd9, 0x3c, 0x24, 0xd9, 0x7c, 0x24, 2, 0x66, 0x81, 0x4c, 0x24, 2,
        ]);
        g.ew(0x0f00);
        g.ebs(&[
            0xd9, 0x6c, 0x24, 2, 0xdf, 0x7c, 0x24, 4, 0xd9, 0x2c, 0x24, 0x59, 0x58, 0x5a,
        ]);
    }
}

/// Direct3D 9's precision control 24 and back, through results that leave the fast path.
fn h_x87_pc24(g: &Gen) {
    x87_hand_state(g, 0x037f, 0);
    for pass in 0..2u32 {
        let o = |k: u32| out(pass * 8 + k);
        x87m(g, 0xd9, 5, tab(62) + if pass != 0 { 0 } else { 4 });
        x87m(g, 0xdd, 0, tab(6));
        x87m(g, 0xdc, 1, tab(7));
        x87m(g, 0xdc, 0, tab(2));
        x87m(g, 0xdc, 6, tab(4));
        g.ebs(&[0xd9, 0xfa]);
        x87m(g, 0xdd, 3, o(0));
        x87m(g, 0xdd, 0, tab(28));
        g.ebs(&[0xd8, 0xc8]);
        x87m(g, 0xdd, 3, o(1));
        x87m(g, 0xdd, 0, tab(29));
        g.ebs(&[0xd9, 0xc0, 0xde, 0xc9]);
        x87m(g, 0xdd, 3, o(2));
        g.ebs(&[0xd9, 0xe8]);
        x87m(g, 0xdd, 0, tab(30));
        g.ebs(&[0xd8, 0xe1]);
        x87m(g, 0xdd, 3, o(3));
        x87m(g, 0xdd, 0, tab(17));
        x87m(g, 0xdc, 0, tab(17));
        x87m(g, 0xdd, 3, o(4));
        x87m(g, 0xdd, 0, tab(16));
        x87m(g, 0xdc, 4, tab(14));
        x87m(g, 0xdd, 3, o(5));
        g.ebs(&[0xdd, 0xd8]);
    }
}

/// fcom + fnstsw + sahf, fcomi + fcmovcc, over ordered, equal and unordered pairs.
fn h_x87_compare(g: &Gen) {
    const PAIRS: [[u32; 2]; 7] = [[2, 3], [3, 2], [2, 2], [1, 0], [10, 2], [8, 17], [14, 0]];
    x87_hand_state(g, 0x037f, 0);
    for (k, p) in PAIRS.iter().enumerate() {
        let k = k as u32;
        x87m(g, 0xdd, 0, tab(p[1]));
        x87m(g, 0xdd, 0, tab(p[0]));
        g.ebs(&[
            0xd8, 0xd1, 0xdf, 0xe0, 0x9e, 0x0f, 0x92, 0xc1, 0x0f, 0x9a, 0xc2, 0xdb, 0xf1, 0x0f, 0x97, 0xc3,
        ]);
        g.ebs(&[
            0xda,
            0xc1 | ((k & 3) << 3),
            0xdb,
            0xe9,
            0xdb,
            0xc1 | (((k + 1) & 3) << 3),
            0xdf,
            0xe9,
            0xdd,
            0xd8,
        ]);
    }
}

/// More than eight pushes, exchanges and stores across the wrap, and the status word.
fn h_x87_wrap(g: &Gen) {
    x87_hand_state(g, 0x027f, 0x0020);
    for k in 0..10 {
        x87m(g, 0xdd, 0, tab(k * 3));
    }
    g.ebs(&[
        0xd9, 0xcf, 0xdd, 0xd5, 0xd9, 0xc7, 0xd9, 0xf6, 0xd9, 0xf7, 0xdd, 0xc3, 0xdf, 0xe0,
    ]);
    for _ in 0..9 {
        g.ebs(&[0xdd, 0xd8]);
    }
    x87m(g, 0xdd, 7, out(1));
}

/// PE from clear: exact and inexact arithmetic, conversions and fnclex between them.
fn h_x87_inexact(g: &Gen) {
    x87_hand_state(g, 0x037f, 0);
    let fnclex = || g.ebs(&[0xdb, 0xe2]);
    let store = |k: u32| x87m(g, 0xdd, 7, out(k));
    g.ebs(&[0xd9, 0xe8]);
    x87m(g, 0xdc, 0, tab(2));
    store(0);
    x87m(g, 0xdc, 0, tab(6));
    store(1);
    fnclex();
    x87m(g, 0xdc, 1, tab(4));
    store(2);
    x87m(g, 0xdc, 6, tab(26));
    store(3);
    fnclex();
    x87m(g, 0xdd, 0, tab(26));
    x87m(g, 0xdb, 2, out(4));
    store(5);
    fnclex();
    x87m(g, 0xd9, 2, out(6));
    store(7);
    x87m(g, 0xdd, 0, tab(6));
    x87m(g, 0xd9, 3, out(8));
    store(9);
    fnclex();
    x87m(g, 0xdd, 0, tab(4));
    g.ebs(&[0xd9, 0xfa]);
    store(10);
    g.ebs(&[0xd9, 0xfa]);
    store(11);
    fnclex();
    g.ebs(&[0xd9, 0xfc]);
    store(12);
    x87m(g, 0xdd, 0, tab(6));
    g.ebs(&[0xd9, 0xfc]);
    store(13);
}

const HANDS: [(&str, Tmpl); 44] = [
    ("highbyte", h_highbyte),
    ("highbyte-mem", h_highbyte_mem),
    ("mov-sreg", h_mov_sreg),
    ("disp32-abs", h_disp32_abs),
    ("moffs", h_moffs),
    ("stack4", h_stack4),
    ("stack2", h_stack2),
    ("pushf-popf", h_pushf_popf),
    ("pusha-popa", h_pusha_popa),
    ("bcd", h_bcd),
    ("aam-aad", h_aam_aad),
    ("jmp16-trunc", h_jmp16),
    ("jcc16-trunc", h_jcc16),
    ("call16-trunc", h_call16),
    ("near32", h_near32),
    ("loops", h_loops),
    ("string", h_string),
    ("shift32", h_shift32),
    ("shift8-16", h_shift8_16),
    ("shld-shrd", h_shld_shrd),
    ("muldiv", h_muldiv),
    ("bt-bsf-bswap", h_bt),
    ("setcc-cmov", h_setcc_cmov),
    ("movzx-movsx", h_movzx_movsx),
    ("zero-extend", h_zeroext),
    ("addr16", h_addr16),
    ("lea", h_lea),
    ("seg-prefix", h_seg_prefix),
    ("enter-leave", h_enter_leave),
    ("xchg-lock", h_xchg_lock),
    ("conv-flags", h_conv_flags),
    ("esp-sib", h_esp_sib),
    ("call-ret", h_callret),
    ("seh-teb", h_seh_teb),
    ("atomics32", h_atomics32),
    ("lock-many", h_lock_many),
    ("bt32", h_bt32),
    ("comis-cc", h_comis_cc),
    ("x87-courier", h_x87_courier),
    ("x87-trunc", h_x87_trunc),
    ("x87-pc24", h_x87_pc24),
    ("x87-compare", h_x87_compare),
    ("x87-wrap", h_x87_wrap),
    ("x87-inexact", h_x87_inexact),
];

fn gen_hand(i: usize, seed: u64) -> Case {
    let g = Gen::new(
        format!("hand/{}", HANDS[i].0),
        seed ^ 0x5bf0_3635u64.wrapping_mul(i as u64 + 1),
    );
    {
        let mut gpr = [0; 16];
        gpr.iter_mut().for_each(|r| *r = g.sm());
        gpr[RSP as usize] = ESP0;
        gpr[RBP as usize] = SCRATCH_MID;
        let mut c = g.c.borrow_mut();
        c.gpr = gpr;
        c.rflags = FIXED_IF;
        c.memseed = 0x9e37_79b9_7f4a_7c15 ^ i as u64;
    }
    HANDS[i].1(&g);
    g.finish()
}

/// What one side left.
#[derive(Clone)]
struct Snap {
    gpr: [u64; 16],
    rip: u64,
    rflags: u64,
    seg_sel: [u16; 6],
    cs_sel: u16,
    mode32: u8,
    rc: i32,
    xmm: [(u64, u64); 16],
    fpr: [u64; 8],
    fpr_xm: [u64; 8],
    fpr_xe: [u16; 8],
    fpr_x_ok: u8,
    mxcsr: u32,
    fcw: u16,
    fsw: u16,
    ftw: u8,
    ftop: u8,
    steps: u64,
    mem: Vec<u8>,
}

/// Guest memory as a slice.
///
/// # Safety
///
/// `addr..addr+len` mapped and not otherwise borrowed while the slice lives.
unsafe fn guest<'a>(addr: u64, len: u64) -> &'a mut [u8] {
    // SAFETY: per the contract.
    unsafe { core::slice::from_raw_parts_mut(ocerz::mem::g2h(addr).cast(), len as usize) }
}

fn st(addr: u64, size: usize, v: u64) {
    // SAFETY: the address is in a mapped region.
    unsafe { guest(addr, size as u64) }.copy_from_slice(&v.to_le_bytes()[..size]);
}

struct Harness {
    vm: &'static mut Vm,
    golden: Vec<u8>,
    budget: u64,
    bug: u32,
    insns_emitted: u64,
    insns_executed: u64,
    opseen: Vec<bool>,
}

/// The mode32 instructions of the sequence at CODE32, up to `limit` bytes.
fn decode_code(limit: usize) -> impl Iterator<Item = (u64, Option<X86Insn>)> {
    let mut rip = CODE32;
    let mut done = false;
    core::iter::from_fn(move || {
        if done || rip >= CODE32 + limit as u64 {
            return None;
        }
        let mut insn = X86Insn::default();
        // SAFETY: CODE32 is mapped far past any sequence.
        let ok = unsafe { ocerz::decode::decode_mode(ocerz::mem::g2h(rip).cast(), 15, rip, &raw mut insn, 1) } == OK;
        let at = rip;
        if ok {
            rip += u64::from(insn.len);
        } else {
            done = true;
        }
        Some((at, ok.then_some(insn)))
    })
}

impl Harness {
    fn invalidate(&mut self) {
        // SAFETY: the harness's VM, on its only thread.
        unsafe { ocerz::jit::jit_invalidate_all(&raw mut *self.vm) };
    }

    fn blocks(&self) -> u64 {
        // SAFETY: the VM's JIT.
        unsafe { ocerz::jit::jit_blocks(self.vm.jit) }
    }

    fn tally(&mut self, c: &Case) {
        for (_, insn) in decode_code(c.code.len()) {
            let Some(insn) = insn else { break };
            if let Some(seen) = self.opseen.get_mut(usize::from(insn.op)) {
                *seen = true;
            }
            self.insns_emitted += 1;
        }
    }

    fn build_golden(&mut self, c: &Case) {
        let mut s = if c.memseed != 0 {
            c.memseed
        } else {
            0x0123_4567_89ab_cdef
        };
        for chunk in self.golden.chunks_mut(8) {
            chunk.copy_from_slice(&sm64(&mut s).to_le_bytes()[..chunk.len()]);
        }
        let at = X87TAB as usize - SCRATCH as usize;
        for (k, v) in X87TAB_VALUES.iter().enumerate() {
            self.golden[at + 8 * k..at + 8 * k + 8].copy_from_slice(&v.to_le_bytes());
        }
    }

    fn restore_memory(&self) {
        let mut off = 0;
        for (addr, len, _) in REGIONS {
            // SAFETY: the mapped region.
            unsafe { guest(addr, len) }.copy_from_slice(&self.golden[off..off + len as usize]);
            off += len as usize;
        }
    }

    fn load_case(&mut self, c: &Case) {
        let mut term = [0xff, 0x2d, 0, 0, 0, 0];
        term[2..].copy_from_slice(&(FARPTR as u32).to_le_bytes());

        self.invalidate();
        let mut pages = [0u64; 64];
        // SAFETY: the buffer holds 64.
        while unsafe { ocerz::mem::mem_disarm_all(pages.as_mut_ptr(), 64) } == 64 {}
        // SAFETY: the mapped code and planted regions.
        unsafe {
            let code = guest(CODE32, CODE32_LEN);
            code.fill(0xf4);
            guest(LOW_CODE, LOW_CODE_LEN).fill(0xf4);
            code[..c.code.len()].copy_from_slice(&c.code);
            code[c.code.len()..c.code.len() + term.len()].copy_from_slice(&term);
            for p in &c.plant {
                guest(p.addr, p.bytes.len() as u64).copy_from_slice(&p.bytes);
            }
        }
        self.invalidate();
        self.build_golden(c);
    }

    /// Sets up the CPU for a 32-bit run of the sequence.
    fn enter32(cpu: &mut Cpu, c: &Case) {
        cpu.gpr[..16].copy_from_slice(&c.gpr);
        cpu.rflags = c.rflags;
        cpu.fs_base = c.fs_base;
        cpu.gs_base = c.gs_base;
        cpu.mode32 = 1;
        cpu.cs_sel = CS32;
        cpu.seg_sel[SREG_CS as usize] = CS32;
        cpu.rip = CODE32;
    }

    fn run_side(&mut self, c: &Case, use_jit: bool) -> Snap {
        self.restore_memory();
        let vm: *mut Vm = &raw mut *self.vm;
        // SAFETY: the harness's VM and its CPU, used only on this thread.
        let cpu: *mut Cpu = unsafe { &raw mut (*vm).cpu };
        // SAFETY: as above.
        unsafe {
            ocerz::cpu::cpu_reset(cpu);
            Self::enter32(&mut *cpu, c);
            if c.x87 {
                let r = &mut *cpu;
                r.fcw = c.fcw;
                r.fsw = c.fsw;
                r.ftw = c.ftw;
                r.ftop = c.ftop;
                r.fpr_x_ok = c.x_ok;
                for (d, s) in r.fpr.iter_mut().zip(c.fpr) {
                    *d = f64::from_bits(s);
                }
                r.fpr_xm = c.xm;
                r.fpr_xe = c.xe;
                r.mxcsr = c.mxcsr;
            }
            ocerz::cpu::apply_mxcsr_round((*cpu).mxcsr);
            (*vm).jit_enabled = i32::from(use_jit);
            (*vm).exited = 0;
        }

        let mut steps = 0;
        let mut rc = STEP_OK as i32;
        // SAFETY: as above; the steppers run the code just loaded.
        unsafe {
            while (*cpu).mode32 != 0 && steps < self.budget {
                let prev_rax = (*cpu).gpr[RAX as usize];
                let mut prev_zf = 0;
                if use_jit && self.bug == 2 {
                    ocerz::flags::ocerz_flags_materialize(cpu);
                    prev_zf = i32::from((*cpu).rflags & ocerz::cpu::ZF != 0);
                }
                steps += 1;
                if use_jit && !(*vm).jit.is_null() {
                    rc = ocerz::jit::jit_step(vm, cpu);
                    if rc == EUNSUP {
                        rc = ocerz::interp::interp_step(vm, cpu);
                    }
                } else {
                    rc = ocerz::interp::interp_step(vm, cpu);
                }
                if use_jit {
                    match self.bug {
                        0 => {}
                        1 => {
                            let now = (*cpu).gpr[RAX as usize];
                            if now as u32 != prev_rax as u32 {
                                (*cpu).gpr[RAX as usize] = (prev_rax & 0xffff_ffff_0000_0000) | u64::from(now as u32);
                            }
                        }
                        2 => {
                            ocerz::flags::ocerz_flags_materialize(cpu);
                            ocerz::flags::flag_assign(cpu, ocerz::cpu::ZF, prev_zf);
                        }
                        _ => {
                            if steps == 2 {
                                ocerz::flags::ocerz_flags_materialize(cpu);
                                (*cpu).rflags ^= ocerz::cpu::CF;
                            }
                        }
                    }
                }
                if rc == STEP_FATAL as i32 || rc == STEP_EXIT as i32 {
                    break;
                }
                if (*cpu).terminated != 0 || (*cpu).interrupt != 0 {
                    break;
                }
            }
            ocerz::flags::ocerz_flags_materialize(cpu);
        }

        let mut mem = Vec::with_capacity(SNAPLEN);
        for (addr, len, _) in REGIONS {
            // SAFETY: the mapped region.
            mem.extend_from_slice(unsafe { guest(addr, len) });
        }
        // SAFETY: the run is over.
        let r = unsafe { &*cpu };
        let mut gpr = [0; 16];
        gpr.copy_from_slice(&r.gpr[..16]);
        Snap {
            gpr,
            rip: r.rip,
            rflags: r.rflags,
            seg_sel: r.seg_sel,
            cs_sel: r.cs_sel,
            mode32: r.mode32,
            rc,
            xmm: core::array::from_fn(|i| (r.xmm.0[i].lo, r.xmm.0[i].hi)),
            fpr: r.fpr.map(f64::to_bits),
            fpr_xm: r.fpr_xm,
            fpr_xe: r.fpr_xe,
            fpr_x_ok: r.fpr_x_ok,
            mxcsr: r.mxcsr,
            fcw: r.fcw,
            fsw: r.fsw,
            ftw: r.ftw,
            ftop: r.ftop,
            steps,
            mem,
        }
    }

    /// Runs a case on the interpreter and twice under the JIT; returns the first difference.
    fn check(&mut self, c: &Case) -> (Option<String>, i32) {
        self.load_case(c);
        self.tally(c);
        let si = self.run_side(c, false);
        let sj = self.run_side(c, true);
        let sw = self.run_side(c, true);
        self.insns_executed += si.steps;
        let d = incomplete(&si)
            .or_else(|| diff_snaps(&si, &sj))
            .or_else(|| diff_snaps(&si, &sw));
        (d, si.rc)
    }
}

const EFLAGS_MASK: u64 = 0xcd5;

const REGNAME: [&str; 16] = [
    "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15",
];

fn incomplete(s: &Snap) -> Option<String> {
    if s.mode32 != 0 {
        return Some(format!(
            "sequence never left 32-bit mode (rc={}, {} steps, eip={:#x}) -- budget exhausted or the terminator was not \
             reached",
            s.rc, s.steps, s.rip
        ));
    }
    if s.rc != STEP_OK as i32 {
        return Some(format!("sequence trapped: step result {} at eip={:#x}", s.rc, s.rip));
    }
    if s.rip != HALT64 {
        return Some(format!(
            "left 32-bit mode at {:#x}, expected the terminator target {HALT64:#x}",
            s.rip
        ));
    }
    None
}

fn diff_snaps(a: &Snap, b: &Snap) -> Option<String> {
    if a.rc != b.rc {
        return Some(format!("step result: interp={} jit={}", a.rc, b.rc));
    }
    if a.mode32 != b.mode32 {
        return Some(format!("mode32: interp={} jit={}", a.mode32, b.mode32));
    }
    if a.rip != b.rip {
        return Some(format!("rip: interp={:#x} jit={:#x}", a.rip, b.rip));
    }
    for i in 0..16 {
        if a.gpr[i] != b.gpr[i] {
            return Some(format!(
                "{}: interp={:016x} jit={:016x}",
                REGNAME[i], a.gpr[i], b.gpr[i]
            ));
        }
    }
    if (a.rflags & EFLAGS_MASK) != (b.rflags & EFLAGS_MASK) {
        return Some(format!(
            "eflags: interp={:#x} jit={:#x} (differ in {:#x})",
            a.rflags & EFLAGS_MASK,
            b.rflags & EFLAGS_MASK,
            (a.rflags ^ b.rflags) & EFLAGS_MASK
        ));
    }
    if a.cs_sel != b.cs_sel {
        return Some(format!("cs: interp={:#x} jit={:#x}", a.cs_sel, b.cs_sel));
    }
    for i in 0..6 {
        if a.seg_sel[i] != b.seg_sel[i] {
            return Some(format!(
                "seg_sel[{i}]: interp={:#x} jit={:#x}",
                a.seg_sel[i], b.seg_sel[i]
            ));
        }
    }
    if let Some(i) = (0..16).find(|&i| a.xmm[i] != b.xmm[i]) {
        return Some(format!("xmm{i} differs"));
    }
    for p in 0..8 {
        if a.fpr[p] != b.fpr[p] {
            return Some(format!("fpr[{p}]: interp={:016x} jit={:016x}", a.fpr[p], b.fpr[p]));
        }
        // An image whose bit is clear is never read, and the JIT moves its bytes only while it is valid.
        if (a.fpr_x_ok >> p) & 1 != 0 && (a.fpr_xm[p] != b.fpr_xm[p] || a.fpr_xe[p] != b.fpr_xe[p]) {
            return Some(format!(
                "x87 image {p}: interp={:04x}:{:016x} jit={:04x}:{:016x}",
                a.fpr_xe[p], a.fpr_xm[p], b.fpr_xe[p], b.fpr_xm[p]
            ));
        }
    }
    if a.fpr_x_ok != b.fpr_x_ok || a.ftw != b.ftw || a.ftop != b.ftop {
        return Some(format!(
            "x87 image bits/tags/top: interp={:02x}/{:02x}/{} jit={:02x}/{:02x}/{}",
            a.fpr_x_ok, a.ftw, a.ftop, b.fpr_x_ok, b.ftw, b.ftop
        ));
    }
    if a.fcw != b.fcw || a.fsw != b.fsw {
        return Some(format!(
            "x87 fcw/fsw: interp={:04x}/{:04x} jit={:04x}/{:04x}",
            a.fcw, a.fsw, b.fcw, b.fsw
        ));
    }
    if a.mxcsr != b.mxcsr {
        return Some(format!("mxcsr: interp={:08x} jit={:08x}", a.mxcsr, b.mxcsr));
    }
    let i = (0..SNAPLEN).find(|&i| a.mem[i] != b.mem[i])?;
    let mut off = i;
    let (region, addr) = REGIONS
        .iter()
        .find_map(|&(addr, len, name)| {
            if off < len as usize {
                return Some((name, addr + off as u64));
            }
            off -= len as usize;
            None
        })
        .unwrap_or(("?", 0));
    Some(format!(
        "memory {region} {addr:#x}: interp={:02x} jit={:02x}",
        a.mem[i], b.mem[i]
    ))
}

fn dump_case(c: &Case, why: &str, seed: u64) {
    eprintln!("FAIL {}: {why}", c.name);
    eprintln!("  reproduce: diff32 --seed {seed:#x} --only {}", c.name);
    let regs: String = (0..8).map(|i| format!(" {}={:016x}", REGNAME[i], c.gpr[i])).collect();
    eprintln!("  initial:{regs}\n  eflags={:#x}  memseed={:#x}", c.rflags, c.memseed);
    if c.x87 {
        eprintln!(
            "  x87: fcw={:04x} fsw={:04x} top={} ftw={:02x} x_ok={:02x} mxcsr={:08x}",
            c.fcw, c.fsw, c.ftop, c.ftw, c.x_ok, c.mxcsr
        );
        for p in 0..8 {
            eprintln!("    fpr[{p}]={:016x} image={:04x}:{:016x}", c.fpr[p], c.xe[p], c.xm[p]);
        }
    }
    let bytes: String = c.code.iter().take(96).map(|b| format!(" {b:02x}")).collect();
    let more = if c.code.len() > 96 {
        format!(" ...({} total)", c.code.len())
    } else {
        String::new()
    };
    eprintln!("  bytes:{bytes}{more}");
    for (rip, insn) in decode_code(c.code.len() + 6).take(64) {
        let Some(insn) = insn else {
            eprintln!("    {rip:#x}: <undecodable>");
            break;
        };
        let mut text = [0 as core::ffi::c_char; 128];
        // SAFETY: the buffer's length is passed; the result is NUL-terminated.
        let text = unsafe {
            ocerz::decode::format_insn(&raw const insn, text.as_mut_ptr(), text.len());
            core::ffi::CStr::from_ptr(text.as_ptr()).to_string_lossy()
        };
        eprintln!("    {rip:#x}: {text}");
    }
}

const INJECT: [&str; 21] = [
    "gpr-low32",
    "gpr-high32",
    "eflags",
    "eip",
    "mode32",
    "cs",
    "xmm",
    "scratch-byte",
    "stack-byte",
    "low16-byte",
    "x87-fpr-lsb",
    "x87-fpr-sign",
    "x87-ftop",
    "x87-ftw",
    "x87-image-bit",
    "x87-image",
    "x87-fsw-c1",
    "x87-fsw-pe",
    "x87-fcw",
    "mxcsr",
    "step-result",
];

fn inject(s: &mut Snap, which: usize) {
    let off_stack = SCRATCH_LEN as usize;
    let off_low16 = (SCRATCH_LEN + STACK_CMP_LEN) as usize;
    match which {
        0 => s.gpr[RAX as usize] ^= 1,
        1 => s.gpr[RSI as usize] ^= 0x1_0000_0000,
        2 => s.rflags ^= ocerz::cpu::CF,
        3 => s.rip ^= 4,
        4 => s.mode32 ^= 1,
        5 => s.cs_sel ^= 8,
        6 => s.xmm[3].1 ^= 1,
        7 => s.mem[0x123] ^= 0xff,
        8 => s.mem[off_stack + 0x45] ^= 0xff,
        9 => s.mem[off_low16 + 0x7] ^= 0xff,
        10 => s.fpr[5] ^= 1,
        11 => s.fpr[0] ^= 1 << 63,
        12 => s.ftop = (s.ftop + 1) & 7,
        13 => s.ftw ^= 0x10,
        14 => s.fpr_x_ok ^= 0x04,
        15 => s.fpr_xm[6] ^= 1 << 20,
        16 => s.fsw ^= 0x0200,
        17 => s.fsw ^= 0x0020,
        18 => s.fcw ^= 0x0c00,
        19 => s.mxcsr ^= 0x6000,
        _ => s.rc = STEP_FATAL as i32,
    }
}

impl Harness {
    fn jit_plumbing(&mut self) -> u32 {
        let mut bad = 0;
        let vm: *mut Vm = &raw mut *self.vm;
        for round in 0..2u64 {
            let mut code = [0x48, 0x83, 0xc0, round as u8 + 1, 0xe9, 0, 0, 0, 0];
            code[5..].copy_from_slice(&(0x80i32 - 9).to_le_bytes());
            // SAFETY: the mapped 64-bit code region.
            unsafe {
                let p = guest(CODE64, CODE64_LEN);
                p.fill(0xf4);
                p[..code.len()].copy_from_slice(&code);
            }
            self.invalidate();
            let before = self.blocks();
            // SAFETY: the harness's VM and CPU.
            let (rc, rax, rip) = unsafe {
                let cpu = &raw mut (*vm).cpu;
                ocerz::cpu::cpu_reset(cpu);
                (*cpu).rip = CODE64;
                (*cpu).gpr[RAX as usize] = 41;
                (*cpu).gpr[RSP as usize] = ESP0;
                (*vm).jit_enabled = 1;
                let rc = ocerz::jit::jit_step(vm, cpu);
                (rc, (*cpu).gpr[RAX as usize], (*cpu).rip)
            };
            let after = self.blocks();
            let (tag, what) = if round == 0 {
                (
                    "reached",
                    "ocerz_jit_step translated and ran a block through this dispatcher",
                )
            } else {
                ("invalidate", "a rewritten block at the same address was retranslated")
            };
            if rc != STEP_OK as i32 || after == before || rax != 41 + round + 1 || rip != CODE64 + 0x80 {
                eprintln!("FAIL selftest/jit-{tag}: rc={rc} blocks {before}->{after} rax={rax} rip={rip:#x}");
                bad += 1;
            } else {
                println!("PASS selftest/jit-{tag:<8} ({what})");
            }
        }
        // SAFETY: the mapped 64-bit code region.
        unsafe { guest(CODE64, CODE64_LEN) }.fill(0xf4);
        self.invalidate();
        bad
    }

    fn selftest(&mut self, seed: u64) -> u32 {
        let mut bad = 0;
        let c = gen_hand(0, seed);
        self.load_case(&c);
        let mut a = self.run_side(&c, false);
        let mut b = self.run_side(&c, false);
        match diff_snaps(&a, &b) {
            Some(d) => {
                eprintln!("FAIL selftest/determinism: two identical runs differ ({d})");
                bad += 1;
            }
            None => println!("PASS selftest/determinism (two identical runs agree)"),
        }
        bad += self.jit_plumbing();
        // Image bytes are compared only where the bit says valid, so make register 6's valid on both sides.
        a.fpr_x_ok |= 0x40;
        b.fpr_x_ok |= 0x40;
        for (i, name) in INJECT.iter().enumerate() {
            let mut m = b.clone();
            inject(&mut m, i);
            match diff_snaps(&a, &m) {
                None => {
                    eprintln!("FAIL selftest/{name}: the comparator did NOT see the injected difference");
                    bad += 1;
                }
                Some(d) => println!("PASS selftest/{name:<12} caught: {d}"),
            }
        }
        bad
    }
}

fn setup_memory(low: bool) -> bool {
    use ocerz::mem::{map_fixed, mem_init, mem_init_identity, ocerz_mem_init_low_shadow};
    let failed = if low {
        mem_init_identity(1 << 30) != OK || ocerz_mem_init_low_shadow() != OK
    } else {
        mem_init(ARENA_LO, ARENA_HI) != OK
    };
    if failed {
        eprintln!("diff32: mem_init failed");
        return false;
    }
    const MAPS: [(u64, u64); 7] = [
        (LOW_CODE, LOW_CODE_LEN),
        (LOW16, LOW16_LEN),
        (CODE64, CODE64_LEN),
        (CODE32, CODE32_LEN),
        (FARPTR, FARPTR_LEN),
        (SCRATCH, SCRATCH_LEN),
        (STACK_LO, STACK_LEN),
    ];
    for (a, l) in MAPS {
        if map_fixed(a, l, libc::PROT_READ | libc::PROT_WRITE) != OK {
            eprintln!("diff32: map_fixed({a:#x}, {l:#x}) failed");
            return false;
        }
    }
    st(FARPTR, 4, HALT64);
    st(FARPTR + 4, 2, u64::from(CS64));
    // SAFETY: the mapped 64-bit code region.
    unsafe { guest(CODE64, CODE64_LEN) }.fill(0xf4);
    ocerz::syscall::ldt_install(u32::from(CS32), 0, 0xfffff, 0xfb, 1, 0, 1);
    true
}

fn kb_base(g: &Gen) {
    g.ebs(&[0x01, 0xd8]);
}

fn kb_seh(g: &Gen) {
    g.op32(&[0x68], 0x0040_1000);
    g.op32(&[0x64, 0xff, 0x35], 0);
    g.op32(&[0x64, 0x89, 0x25], 0);
    g.ebs(&[0x8b, 0x04, 0x24]);
    g.op32(&[0x64, 0xa3], 0);
    g.ebs(&[0x83, 0xc4, 0x08]);
}

fn kb_teb(g: &Gen) {
    g.op32(&[0x64, 0xa1], 0x18);
    g.ebs(&[0x8b, 0x50, 0x2c]);
    g.op32(&[0x64, 0x8b, 0x1d], 0x2c);
    g.ebs(&[0x8b, 0x1b]);
}

fn kb_xadd(g: &Gen) {
    g.op32(&[0xb8], 1);
    g.ebs(&[0xf0, 0x0f, 0xc1, 0x45, 0x10]);
}

fn kb_cmpxchg(g: &Gen) {
    g.ebs(&[0x31, 0xc0]);
    g.op32(&[0xba], 1);
    g.ebs(&[0xf0, 0x0f, 0xb1, 0x55, 0x20]);
    g.op32(&[0xc7, 0x45, 0x20], 0);
}

fn kb_xchg(g: &Gen) {
    g.ebs(&[0x89, 0xf8, 0x87, 0x45, 0x30]);
}

fn kb_cx8(g: &Gen) {
    g.ebs(&[
        0x8b, 0x45, 0x40, 0x8b, 0x55, 0x44, 0x8d, 0x58, 0x01, 0x89, 0xd1, 0xf0, 0x0f, 0xc7, 0x4d, 0x40,
    ]);
}

fn kb_bt(g: &Gen) {
    g.ebs(&[0x0f, 0xba, 0xe0, 0x03, 0x0f, 0xab, 0xfa, 0x0f, 0xba, 0xf2, 0x05]);
}

fn kb_cc(g: &Gen) {
    g.ebs(&[
        0x39, 0xf8, 0x0f, 0x92, 0xc1, 0x0f, 0x4c, 0xd3, 0x01, 0xce, 0x40, 0x0f, 0x94, 0xc3,
    ]);
}

fn kb_rmw(g: &Gen) {
    g.ebs(&[0x01, 0x45, 0x50, 0xff, 0x45, 0x54, 0x83, 0x4d, 0x58, 0x01]);
}

fn kb_x87(g: &Gen) {
    x87m(g, 0xdd, 0, tab(5));
    x87m(g, 0xdc, 1, tab(4));
    x87m(g, 0xdc, 0, out(0));
    x87m(g, 0xdb, 0, tab(45));
    x87m(g, 0xdc, 1, tab(5));
    g.ebs(&[0xde, 0xc1, 0xd9, 0xc0]);
    x87m(g, 0xdc, 4, tab(24));
    g.ebs(&[0xd9, 0xee, 0xdf, 0xf1, 0xdb, 0xc1, 0xdd, 0xd9, 0xd9, 0xc0]);
    x87m(g, 0xdb, 3, out(1));
    x87m(g, 0xdd, 3, out(0));
}

// The loop of winbench's double kernel as mingw's i686 gcc -O2 compiles it, byte for byte, with its .rdata constants
// at XDBL instead of 0x4050d0: three values carried on the x87 stack, two clamps on fcomi and fcomip.
const XDBL: u32 = MID + 0x300;

fn kb_x87dbl_pre(g: &Gen) {
    const RDATA: [u32; 14] = [
        0x3f00_0000,
        0x3e80_0000,
        0x42c8_0000,
        0xc2c8_0000,
        0x3fa0_0000,
        0x0000_0000,
        0x1ad7_f29b,
        0x3ff0_0000,
        0xca50_1acb,
        0x3fef_ffff,
        0x4974_2400,
        0xc974_2400,
        0x5f00_0000,
        0x447a_0000,
    ];
    for (i, v) in RDATA.iter().enumerate() {
        g.op32(&[0xc7, 0x05], XDBL + 4 * i as u32);
        g.ed(*v);
    }
    g.ebs(&[0xd9, 0xee]);
    g.op32(&[0xd9, 0x05], XDBL + 0x10);
    g.op32(&[0xd9, 0x05], XDBL);
    g.op32(&[0xdd, 0x05], XDBL + 0x18);
    g.ebs(&[0xd9, 0xca]);
}

fn kb_x87dbl(g: &Gen) {
    g.ebs(&[0xd9, 0xca, 0xdc, 0xc9, 0xd9, 0xc2]);
    g.op32(&[0xd8, 0x0d], XDBL);
    g.ebs(&[0xde, 0xc2, 0xd9, 0xca]);
    g.op32(&[0xdc, 0x0d], XDBL + 0x20);
    g.ebs(&[0xd9, 0xc1]);
    g.op32(&[0xd8, 0x0d], XDBL + 0x04);
    g.ebs(&[0xde, 0xe9]);
    g.op32(&[0xd9, 0x05], XDBL + 0x28);
    g.ebs(&[
        0xd9, 0xca, 0xdb, 0xf2, 0xdd, 0xda, 0x76, 0x06, 0xdd, 0xd9, 0xd9, 0xe8, 0xd9, 0xc9,
    ]);
    g.op32(&[0xd9, 0x05], XDBL + 0x2c);
    g.ebs(&[0xdf, 0xf1, 0x76, 0x08, 0xdd, 0xd8]);
    g.op32(&[0xd9, 0x05], XDBL);
    g.ebs(&[0xd9, 0xc1, 0x83, 0xc0, 0x01, 0xd8, 0xc9, 0xde, 0xc4]);
}

struct Kernel {
    name: &'static str,
    body: Tmpl,
    what: &'static str,
    pre: Option<Tmpl>,
}

const fn kernel(name: &'static str, body: Tmpl, what: &'static str) -> Kernel {
    Kernel {
        name,
        body,
        what,
        pre: None,
    }
}

const KERNELS: [Kernel; 12] = [
    kernel("base", kb_base, "add eax, ebx"),
    kernel(
        "seh",
        kb_seh,
        "push handler; push fs:[0]; mov fs:[0], esp; ...; mov fs:[0], eax; add esp, 8",
    ),
    kernel(
        "teb",
        kb_teb,
        "mov eax, fs:[0x18]; mov edx, [eax+0x2c]; mov ebx, fs:[0x2c]; mov ebx, [ebx]",
    ),
    kernel("xadd", kb_xadd, "mov eax, 1; lock xadd [ebp+0x10], eax"),
    kernel(
        "cmpxchg",
        kb_cmpxchg,
        "xor eax, eax; mov edx, 1; lock cmpxchg [ebp+0x20], edx; mov dword [ebp+0x20], 0",
    ),
    kernel("xchg", kb_xchg, "mov eax, edi; xchg [ebp+0x30], eax"),
    kernel(
        "cmpxchg8b",
        kb_cx8,
        "mov eax/edx, [ebp+0x40/0x44]; lea ebx, [eax+1]; mov ecx, edx; lock cmpxchg8b [ebp+0x40]",
    ),
    kernel("bt", kb_bt, "bt eax, 3; bts edx, edi; btr edx, 5"),
    kernel(
        "rmw",
        kb_rmw,
        "add [ebp+0x50], eax; inc dword [ebp+0x54]; or dword [ebp+0x58], 1",
    ),
    kernel(
        "cc",
        kb_cc,
        "cmp eax, edi; setb cl; cmovl edx, ebx; add esi, ecx; inc eax; sete bl",
    ),
    kernel(
        "x87",
        kb_x87,
        "fld/fmul/fadd/fild/faddp, a clamp of fld/fsub/fldz/fcomip/fcmovnb/fstp, fistp, fstp",
    ),
    Kernel {
        name: "x87dbl",
        body: kb_x87dbl,
        what: "winbench's double kernel: fxch, fmul, fld st(i), m32/m64 operands, faddp, fsubrp, fcomi(p)",
        pre: Some(kb_x87dbl_pre),
    },
];

fn gen_kernel(k: &Kernel, iters: u32) -> Case {
    let g = Gen::new(format!("bench/{}", k.name), 1);
    g.mov32(RDI, iters);
    if let Some(pre) = k.pre {
        pre(&g);
    }
    let top = g.len();
    (k.body)(&g);
    g.ebs(&[0x4f, 0x0f, 0x85]);
    g.ed((top as i64 - (g.len() as i64 + 4)) as u32);
    let mut c = g.finish();
    c.gpr[RSP as usize] = ESP0;
    c.gpr[RBP as usize] = SCRATCH_MID;
    c.rflags = FIXED_IF;
    c.fs_base = TEB;
    c.memseed = 1;
    c
}

impl Harness {
    fn bench(&mut self, iters: u32, low: bool) -> ExitCode {
        println!(
            "diff32 --bench: {iters} iterations per kernel, best of 3 timed runs under the JIT ({} layout)",
            if low { "Wine low-shadow" } else { "offset arena" }
        );
        for k in &KERNELS {
            let c = gen_kernel(k, iters);
            self.load_case(&c);
            let mut best = u128::MAX;
            for r in 0..4 {
                self.restore_memory();
                st(TEB, 4, 0);
                st(TEB + 0x18, 4, TEB);
                st(TEB + 0x2c, 4, TEB + 0x100);
                st(SCRATCH_MID + 0x20, 4, 0);
                st(u64::from(X87OUT), 8, 0);
                let vm: *mut Vm = &raw mut *self.vm;
                // SAFETY: the harness's VM and CPU, running the code just loaded.
                unsafe {
                    let cpu = &raw mut (*vm).cpu;
                    ocerz::cpu::cpu_reset(cpu);
                    Self::enter32(&mut *cpu, &c);
                    (*vm).jit_enabled = 1;
                    (*vm).exited = 0;
                    let mut rc = STEP_OK as i32;
                    let t0 = std::time::Instant::now();
                    while (*cpu).mode32 != 0 && rc != STEP_FATAL as i32 && rc != STEP_EXIT as i32 {
                        rc = ocerz::jit::jit_step(vm, cpu);
                        if rc == EUNSUP {
                            rc = ocerz::interp::interp_step(vm, cpu);
                        }
                    }
                    let t = t0.elapsed().as_nanos();
                    if rc != STEP_OK as i32 || (*cpu).rip != HALT64 {
                        eprintln!("bench/{}: stopped with rc={rc} at {:#x}", k.name, (*cpu).rip);
                        return ExitCode::FAILURE;
                    }
                    if r > 0 {
                        best = best.min(t);
                    }
                }
            }
            println!(
                "  {:<10} {:8.2} ns/iter   {}",
                k.name,
                best as f64 / f64::from(iters),
                k.what
            );
        }
        ExitCode::SUCCESS
    }
}

fn usage() {
    print!(
        "usage: diff32 [options]\n\
         \x20 --seed N          RNG seed (default 1); a failure prints the seed that reproduces it\n\
         \x20 --cases N         random sequences to generate (default 20000)\n\
         \x20 --x87-cases N     x87 sequences, from generated register files (default: as --cases)\n\
         \x20 --budget N        instruction/block budget per run (default 200000)\n\
         \x20 --only SUBSTR     run only cases whose name contains SUBSTR\n\
         \x20 --list            list the hand-written cases and exit\n\
         \x20 --selftest        prove the comparator catches an injected difference, then exit\n\
         \x20 --jit-required    fail if the JIT translated no 32-bit blocks (the gate passes this)\n\
         \x20 --bug N           sensitivity probe: make the JIT side deliberately wrong\n\
         \x20                   (1 no-zeroext, 2 stale-zf, 3 cf-flip) and report the catch rate\n\
         \x20 --bench [N]       time each 32-bit kernel in KERNELS under the JIT, N iterations\n\
         \x20 --low             lay guest memory out as a Wine process does: an identity\n\
         \x20                   arena and the low shadow window the 32-bit code lives in\n\
         \x20 --verbose         print a line per random case as well\n"
    );
}

/// A number in C's `strtoull` base-0 form.
fn number(s: &str) -> u64 {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).unwrap_or(0)
    } else if s.len() > 1 && s.starts_with('0') {
        u64::from_str_radix(&s[1..], 8).unwrap_or(0)
    } else {
        s.parse().unwrap_or(0)
    }
}

struct Options {
    seed: u64,
    ncases: u64,
    nx87: Option<u64>,
    budget: u64,
    only: Option<String>,
    selftest: bool,
    jit_required: bool,
    verbose: bool,
    low: bool,
    bench: Option<u32>,
    bug: u32,
}

fn main() -> ExitCode {
    let mut o = Options {
        seed: 1,
        ncases: 20000,
        nx87: None,
        budget: 200_000,
        only: None,
        selftest: false,
        jit_required: false,
        verbose: false,
        low: false,
        bench: None,
        bug: 0,
    };
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        let mut value = || args.next();
        match a.as_str() {
            "--seed" => o.seed = value().map_or(o.seed, |v| number(&v)),
            "--cases" => o.ncases = value().map_or(o.ncases, |v| number(&v)),
            "--x87-cases" => o.nx87 = value().map(|v| number(&v)),
            "--budget" => o.budget = value().map_or(o.budget, |v| number(&v)),
            "--only" => o.only = value(),
            "--selftest" => o.selftest = true,
            "--jit-required" => o.jit_required = true,
            "--verbose" => o.verbose = true,
            "--low" => o.low = true,
            "--bench" => {
                o.bench = Some(
                    args.next_if(|v| !v.starts_with('-'))
                        .map_or(1_000_000, |v| number(&v) as u32),
                );
            }
            "--bug" => o.bug = value().map_or(0, |v| number(&v) as u32),
            "--list" => {
                HANDS.iter().for_each(|h| println!("hand/{}", h.0));
                return ExitCode::SUCCESS;
            }
            _ => {
                usage();
                return ExitCode::from(if a == "--help" { 0 } else { 2 });
            }
        }
    }
    run(&o)
}

fn run(o: &Options) -> ExitCode {
    let nx87 = o.nx87.unwrap_or(o.ncases);
    // SAFETY: no other thread exists yet.
    unsafe {
        std::env::set_var("OCERZ_NO_UNSTICK", "1");
        if std::env::var_os("OCERZ_JIT_CODE_MB").is_none() {
            std::env::set_var("OCERZ_JIT_CODE_MB", "2");
        }
    }

    if !setup_memory(o.low) {
        return ExitCode::from(2);
    }
    let vm: &'static mut Vm = Box::leak(Box::new(Vm::default()));
    // SAFETY: a fresh VM.
    unsafe {
        ocerz::vm::vm_init(vm);
        ocerz::vm::vm_install_handlers(vm);
    }
    if vm.jit.is_null() {
        eprintln!("diff32: the JIT could not be created; there is nothing to differ against");
        return ExitCode::from(2);
    }
    let mut h = Harness {
        vm,
        golden: vec![0; SNAPLEN],
        budget: o.budget,
        bug: o.bug,
        insns_emitted: 0,
        insns_executed: 0,
        opseen: vec![false; OP_COUNT as usize],
    };
    let blocks0 = h.blocks();

    if let Some(iters) = o.bench {
        return h.bench(iters, o.low);
    }
    if o.selftest {
        let bad = h.selftest(o.seed);
        println!("----------------------------------------");
        println!("differential32 selftest: {bad} failed");
        return if bad != 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS };
    }

    let (mut pass, mut fail, mut shown) = (0u64, 0u64, 0u64);
    let wanted = |c: &Case| o.only.as_deref().is_none_or(|s| c.name.contains(s));

    for i in 0..HANDS.len() {
        let c = gen_hand(i, o.seed);
        if !wanted(&c) {
            continue;
        }
        let (d, rc) = h.check(&c);
        match d {
            Some(d) => {
                if o.bug == 0 {
                    dump_case(&c, &d, o.seed);
                } else {
                    println!("CAUGHT {:<22} {d}", c.name);
                }
                fail += 1;
            }
            None => {
                println!("PASS {:<24} ({} bytes, interp==jit, rc={rc})", c.name, c.code.len());
                pass += 1;
            }
        }
    }

    for i in 0..o.ncases + nx87 {
        let c = if i < o.ncases {
            gen_random(o.seed, i)
        } else {
            gen_x87(o.seed, i - o.ncases)
        };
        if !wanted(&c) {
            continue;
        }
        let (d, rc) = h.check(&c);
        match d {
            Some(d) => {
                if o.bug == 0 {
                    shown += 1;
                    if shown <= 10 {
                        dump_case(&c, &d, o.seed);
                    }
                }
                fail += 1;
            }
            None => {
                if o.verbose {
                    println!("PASS {:<24} ({} bytes, rc={rc})", c.name, c.code.len());
                }
                pass += 1;
            }
        }
    }
    if shown > 10 {
        eprintln!("  ... {} more random failures not shown", shown - 10);
    }
    summary(o, &h, blocks0, pass, fail, nx87)
}

fn summary(o: &Options, h: &Harness, blocks0: u64, pass: u64, fail: u64, nx87: u64) -> ExitCode {
    let nops = h.opseen.iter().filter(|&&s| s).count();
    let translated = h.blocks() - blocks0;
    println!("----------------------------------------");
    println!(
        "differential32: {pass} passed, {fail} failed ({} hand-written + {} random + {nx87} x87, seed {:#x})",
        HANDS.len(),
        o.ncases,
        o.seed
    );
    println!(
        "differential32: corpus {} instructions in {} sequences, {nops} distinct opcodes;\n                \
         {} guest steps executed per side",
        h.insns_emitted,
        pass + fail,
        h.insns_executed
    );
    if o.bug != 0 {
        const BUGNAME: [&str; 4] = ["none", "no-zeroext", "stale-zf", "cf-flip"];
        println!(
            "differential32: SENSITIVITY PROBE --bug {} ({}): the JIT side was made wrong\n                on purpose \
             and {fail} of {} sequences ({:.1}%) caught it.",
            o.bug,
            BUGNAME.get(o.bug as usize).copied().unwrap_or(BUGNAME[0]),
            pass + fail,
            100.0 * fail as f64 / (pass + fail).max(1) as f64
        );
        return ExitCode::SUCCESS;
    }
    if translated == 0 {
        println!(
            "differential32: CALIBRATION -- the JIT translated 0 blocks, so both sides\n                interpreted.  \
             jit_step still returns unsupported for\n                32-bit mode; this run proves the harness, not \
             the\n                JIT.  Run --selftest for the comparator's own evidence."
        );
    } else {
        println!("differential32: the JIT translated {translated} blocks -- this is a real differential");
    }
    if o.jit_required && translated == 0 {
        println!("differential32: --jit-required and 0 blocks translated: FAIL");
        return ExitCode::FAILURE;
    }
    if o.jit_required && translated < pass + fail {
        println!(
            "differential32: --jit-required and fewer blocks translated than sequences run:\n                FAIL, the \
             JIT side ran most sequences in the interpreter"
        );
        return ExitCode::FAILURE;
    }
    if fail != 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
