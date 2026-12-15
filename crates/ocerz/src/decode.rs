//! The x86_64 and i386 instruction decoder: bytes in, one X86Insn out.
//!
//! ---- the mode32 seam ----
//! The i386 additions had to be made without moving 64-bit decode by a single
//! bit, because the decodiff gate compares the two decoders' 64-bit output and
//! must print IDENTICAL.  So rather than sprinkling `if (s->mode32)` through the
//! one-byte map - where one misplaced test would silently change long-mode
//! decode - the whole i386-only slice lives in one function that the main
//! dispatcher calls only when mode32 is set.  Every byte it owns is UNDEFINED in
//! long mode, and it sets *handled even for the architecturally invalid forms
//! (BOUND/LES/LDS with a register r/m), which must report OCERZ_EUNDEF from
//! there rather than fall through to a generic path.  Where a width differs
//! between the modes, the 64-bit arm keeps the literal the decoder has always
//! written and only the 32-bit arm is new.
//!
//! The widths themselves split three ways.  Ops with an EXPLICIT stack operand
//! (PUSH/POP r, PUSH imm, PUSH/POP r/m) take 0x66 as the 16-bit form in both
//! modes.  Ops whose stack traffic is IMPLICIT (RET, LEAVE, PUSHF/POPF) are
//! unconditionally 8 in long mode: the RETW/PUSHFW forms are not implemented and
//! the gate requires that stay so.  Near branches (JMP/CALL rel and r/m, Jcc,
//! LOOP, JrCXZ) have their operand size FORCED to 64 in long mode with 0x66
//! ignored, per the SDM, so only the 32-bit arm is live there.
//!
//! ---- things the reference tools get wrong ----
//! With a 16-bit operand size the SDM has the near branch clear the upper two
//! bytes of EIP outright, which capstone does not model; a target-level diff
//! against it therefore disagrees for a 0x66-prefixed branch whose target
//! crosses 64K, which is why the capstone-checked corpus rows sit below that
//! boundary.  LES/LDS load a far pointer, so their memory operand is 2+opsize -
//! 6 bytes for the 32-bit form - while capstone reports 4 for both and prints no
//! size keyword, which is capstone declining to model m16:32 rather than a fact
//! about the ISA.
//!
//! ---- prefixes and encodings ----
//! 0x40-0x4f are REX only in long mode; in 32-bit mode they are INC/DEC r32 and
//! the prefix loop must leave them intact.  0x67 swaps a mode's default address
//! size for the other size that mode can name: 64<->32 in long mode, 32<->16 in
//! 32-bit mode - and the 16-bit addressing table is nothing like the other one,
//! with no SIB byte, a fixed set of BX/BP bases optionally paired with SI/DI,
//! and the displacement-only form at mod=00 rm=110 instead of rm=101.  0x82 is
//! the i386-only alias of 0x80.  VEX (C5 two-byte, C4 three-byte) is decoded
//! onto the legacy SSE opcode maps and the result tagged, so the interpreter can
//! apply the AVX semantics - non-destructive first source, upper zeroing,
//! 256-bit forms - while the JIT simply declines every VEX instruction.
//!
//! ---- representation ----
//! There is no OCERZ_OPK_SREG: MOVSEG already encodes its destination segment
//! register as a size-1 immediate holding the sreg index, and PUSHSEG/POPSEG
//! follow that convention, with the width actually moved on the stack recorded
//! in insn.opsize.  `mov r/m, Sreg` used to fold the selector into an immediate
//! (CS=0x2b, SS=0x23), which is only true in long mode: 32-bit code in a WoW64
//! process has an LDT code selector, and Wine's RtlCaptureContext stores what it
//! reads here into the context that later decides which mode an iretq returns
//! to.  The direct far CALL/JMP ptr16:32 form is encoded offset-then-selector
//! but recorded selector-first, matching how a far pointer reads as seg:off.
//!
//! A NULL code pointer here is an emulator bug upstream, since every caller goes
//! through ocerz_g2h: say so once and fail the decode rather than fault.  And a
//! missing opcode is not academic - LDDQU is just an unaligned 16-byte load, but
//! Chromium's renderer uses it for SIMD UTF-8 scanning and failing to decode it
//! killed every renderer Steam launched.
//!
//! ---- cost ----
//! The interpreter decodes every instruction it runs, and a translation decodes
//! its block and then, for flag liveness, splicing and fusion, the blocks
//! around it, so this runs several times for each instruction translated.  The
//! shape follows from that.  One table lookup (prefix_kind) says whether a byte
//! is a prefix, so an instruction without one leaves the prefix loop at its
//! first test.  The prefixes are gathered in locals and DecState, all bytes, is
//! built once after them.  The RIP-relative fixup runs only when decode_modrm
//! produced a RIP-relative operand.  The one-byte map is a single switch, so a
//! common opcode is one indirect branch away rather than at the end of a run of
//! range tests.  None of it may change a decode, and decodiff is the gate.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OCERZ_OPK_NONE`.
pub const OPK_NONE: u32 = 0;

/// C `OCERZ_OPK_REG`.
pub const OPK_REG: u32 = 1;

/// C `OCERZ_OPK_XMM`.
pub const OPK_XMM: u32 = 2;

/// C `OCERZ_OPK_ST`.
pub const OPK_ST: u32 = 3;

/// C `OCERZ_OPK_MEM`.
pub const OPK_MEM: u32 = 4;

/// C `OCERZ_OPK_IMM`.
pub const OPK_IMM: u32 = 5;

/// C `OCERZ_OPK_MMX`.
pub const OPK_MMX: u32 = 6;

/// C `OCERZ_REP_NONE`.
pub const REP_NONE: u32 = 0;

/// C `OCERZ_REP_REP`.
pub const REP_REP: u32 = 1;

/// C `OCERZ_REP_REPNE`.
pub const REP_REPNE: u32 = 2;

/// C `OCERZ_CC_O`.
pub const CC_O: u32 = 0;

/// C `OCERZ_CC_NO`.
pub const CC_NO: u32 = 1;

/// C `OCERZ_CC_B`.
pub const CC_B: u32 = 2;

/// C `OCERZ_CC_AE`.
pub const CC_AE: u32 = 3;

/// C `OCERZ_CC_E`.
pub const CC_E: u32 = 4;

/// C `OCERZ_CC_NE`.
pub const CC_NE: u32 = 5;

/// C `OCERZ_CC_BE`.
pub const CC_BE: u32 = 6;

/// C `OCERZ_CC_A`.
pub const CC_A: u32 = 7;

/// C `OCERZ_CC_S`.
pub const CC_S: u32 = 8;

/// C `OCERZ_CC_NS`.
pub const CC_NS: u32 = 9;

/// C `OCERZ_CC_P`.
pub const CC_P: u32 = 10;

/// C `OCERZ_CC_NP`.
pub const CC_NP: u32 = 11;

/// C `OCERZ_CC_L`.
pub const CC_L: u32 = 12;

/// C `OCERZ_CC_GE`.
pub const CC_GE: u32 = 13;

/// C `OCERZ_CC_LE`.
pub const CC_LE: u32 = 14;

/// C `OCERZ_CC_G`.
pub const CC_G: u32 = 15;

/// C `OCERZ_OP_INVALID`.
pub const OP_INVALID: u32 = 0;

/// C `OCERZ_OP_MOV`.
pub const OP_MOV: u32 = 1;

/// C `OCERZ_OP_MOVZX`.
pub const OP_MOVZX: u32 = 2;

/// C `OCERZ_OP_MOVSX`.
pub const OP_MOVSX: u32 = 3;

/// C `OCERZ_OP_MOVSXD`.
pub const OP_MOVSXD: u32 = 4;

/// C `OCERZ_OP_LEA`.
pub const OP_LEA: u32 = 5;

/// C `OCERZ_OP_XCHG`.
pub const OP_XCHG: u32 = 6;

/// C `OCERZ_OP_BSWAP`.
pub const OP_BSWAP: u32 = 7;

/// C `OCERZ_OP_PUSH`.
pub const OP_PUSH: u32 = 8;

/// C `OCERZ_OP_POP`.
pub const OP_POP: u32 = 9;

/// C `OCERZ_OP_PUSHF`.
pub const OP_PUSHF: u32 = 10;

/// C `OCERZ_OP_POPF`.
pub const OP_POPF: u32 = 11;

/// C `OCERZ_OP_LAHF`.
pub const OP_LAHF: u32 = 12;

/// C `OCERZ_OP_SAHF`.
pub const OP_SAHF: u32 = 13;

/// C `OCERZ_OP_CBW`.
pub const OP_CBW: u32 = 14;

/// C `OCERZ_OP_CWD`.
pub const OP_CWD: u32 = 15;

/// C `OCERZ_OP_CMOVCC`.
pub const OP_CMOVCC: u32 = 16;

/// C `OCERZ_OP_SETCC`.
pub const OP_SETCC: u32 = 17;

/// C `OCERZ_OP_ADD`.
pub const OP_ADD: u32 = 18;

/// C `OCERZ_OP_ADC`.
pub const OP_ADC: u32 = 19;

/// C `OCERZ_OP_SUB`.
pub const OP_SUB: u32 = 20;

/// C `OCERZ_OP_SBB`.
pub const OP_SBB: u32 = 21;

/// C `OCERZ_OP_AND`.
pub const OP_AND: u32 = 22;

/// C `OCERZ_OP_OR`.
pub const OP_OR: u32 = 23;

/// C `OCERZ_OP_XOR`.
pub const OP_XOR: u32 = 24;

/// C `OCERZ_OP_CMP`.
pub const OP_CMP: u32 = 25;

/// C `OCERZ_OP_TEST`.
pub const OP_TEST: u32 = 26;

/// C `OCERZ_OP_INC`.
pub const OP_INC: u32 = 27;

/// C `OCERZ_OP_DEC`.
pub const OP_DEC: u32 = 28;

/// C `OCERZ_OP_NEG`.
pub const OP_NEG: u32 = 29;

/// C `OCERZ_OP_NOT`.
pub const OP_NOT: u32 = 30;

/// C `OCERZ_OP_MUL`.
pub const OP_MUL: u32 = 31;

/// C `OCERZ_OP_IMUL`.
pub const OP_IMUL: u32 = 32;

/// C `OCERZ_OP_DIV`.
pub const OP_DIV: u32 = 33;

/// C `OCERZ_OP_IDIV`.
pub const OP_IDIV: u32 = 34;

/// C `OCERZ_OP_SHL`.
pub const OP_SHL: u32 = 35;

/// C `OCERZ_OP_SHR`.
pub const OP_SHR: u32 = 36;

/// C `OCERZ_OP_SAR`.
pub const OP_SAR: u32 = 37;

/// C `OCERZ_OP_ROL`.
pub const OP_ROL: u32 = 38;

/// C `OCERZ_OP_ROR`.
pub const OP_ROR: u32 = 39;

/// C `OCERZ_OP_RCL`.
pub const OP_RCL: u32 = 40;

/// C `OCERZ_OP_RCR`.
pub const OP_RCR: u32 = 41;

/// C `OCERZ_OP_SHLD`.
pub const OP_SHLD: u32 = 42;

/// C `OCERZ_OP_SHRD`.
pub const OP_SHRD: u32 = 43;

/// C `OCERZ_OP_BT`.
pub const OP_BT: u32 = 44;

/// C `OCERZ_OP_BTS`.
pub const OP_BTS: u32 = 45;

/// C `OCERZ_OP_BTR`.
pub const OP_BTR: u32 = 46;

/// C `OCERZ_OP_BTC`.
pub const OP_BTC: u32 = 47;

/// C `OCERZ_OP_BSF`.
pub const OP_BSF: u32 = 48;

/// C `OCERZ_OP_BSR`.
pub const OP_BSR: u32 = 49;

/// C `OCERZ_OP_POPCNT`.
pub const OP_POPCNT: u32 = 50;

/// C `OCERZ_OP_TZCNT`.
pub const OP_TZCNT: u32 = 51;

/// C `OCERZ_OP_LZCNT`.
pub const OP_LZCNT: u32 = 52;

/// C `OCERZ_OP_JMP`.
pub const OP_JMP: u32 = 53;

/// C `OCERZ_OP_JCC`.
pub const OP_JCC: u32 = 54;

/// C `OCERZ_OP_JRCXZ`.
pub const OP_JRCXZ: u32 = 55;

/// C `OCERZ_OP_LOOP`.
pub const OP_LOOP: u32 = 56;

/// C `OCERZ_OP_LOOPE`.
pub const OP_LOOPE: u32 = 57;

/// C `OCERZ_OP_LOOPNE`.
pub const OP_LOOPNE: u32 = 58;

/// C `OCERZ_OP_CALL`.
pub const OP_CALL: u32 = 59;

/// C `OCERZ_OP_RET`.
pub const OP_RET: u32 = 60;

/// C `OCERZ_OP_IRET`.
pub const OP_IRET: u32 = 61;

/// C `OCERZ_OP_JMPF`.
pub const OP_JMPF: u32 = 62;

/// C `OCERZ_OP_CALLF`.
pub const OP_CALLF: u32 = 63;

/// C `OCERZ_OP_RETF`.
pub const OP_RETF: u32 = 64;

/// C `OCERZ_OP_MOVSEG`.
pub const OP_MOVSEG: u32 = 65;

/// C `OCERZ_OP_LEAVE`.
pub const OP_LEAVE: u32 = 66;

/// C `OCERZ_OP_INT3`.
pub const OP_INT3: u32 = 67;

/// C `OCERZ_OP_INT`.
pub const OP_INT: u32 = 68;

/// C `OCERZ_OP_UD2`.
pub const OP_UD2: u32 = 69;

/// C `OCERZ_OP_HLT`.
pub const OP_HLT: u32 = 70;

/// C `OCERZ_OP_MOVS`.
pub const OP_MOVS: u32 = 71;

/// C `OCERZ_OP_STOS`.
pub const OP_STOS: u32 = 72;

/// C `OCERZ_OP_LODS`.
pub const OP_LODS: u32 = 73;

/// C `OCERZ_OP_SCAS`.
pub const OP_SCAS: u32 = 74;

/// C `OCERZ_OP_CMPS`.
pub const OP_CMPS: u32 = 75;

/// C `OCERZ_OP_XADD`.
pub const OP_XADD: u32 = 76;

/// C `OCERZ_OP_CMPXCHG`.
pub const OP_CMPXCHG: u32 = 77;

/// C `OCERZ_OP_CMPXCHGXB`.
pub const OP_CMPXCHGXB: u32 = 78;

/// C `OCERZ_OP_CLC`.
pub const OP_CLC: u32 = 79;

/// C `OCERZ_OP_STC`.
pub const OP_STC: u32 = 80;

/// C `OCERZ_OP_CMC`.
pub const OP_CMC: u32 = 81;

/// C `OCERZ_OP_CLD`.
pub const OP_CLD: u32 = 82;

/// C `OCERZ_OP_STD`.
pub const OP_STD: u32 = 83;

/// C `OCERZ_OP_SYSCALL`.
pub const OP_SYSCALL: u32 = 84;

/// C `OCERZ_OP_CPUID`.
pub const OP_CPUID: u32 = 85;

/// C `OCERZ_OP_RDTSC`.
pub const OP_RDTSC: u32 = 86;

/// C `OCERZ_OP_RDTSCP`.
pub const OP_RDTSCP: u32 = 87;

/// C `OCERZ_OP_PAUSE`.
pub const OP_PAUSE: u32 = 88;

/// C `OCERZ_OP_NOP`.
pub const OP_NOP: u32 = 89;

/// C `OCERZ_OP_MFENCE`.
pub const OP_MFENCE: u32 = 90;

/// C `OCERZ_OP_LFENCE`.
pub const OP_LFENCE: u32 = 91;

/// C `OCERZ_OP_SFENCE`.
pub const OP_SFENCE: u32 = 92;

/// C `OCERZ_OP_XGETBV`.
pub const OP_XGETBV: u32 = 93;

/// C `OCERZ_OP_SGDT`.
pub const OP_SGDT: u32 = 94;

/// C `OCERZ_OP_SIDT`.
pub const OP_SIDT: u32 = 95;

/// C `OCERZ_OP_FXSAVE`.
pub const OP_FXSAVE: u32 = 96;

/// C `OCERZ_OP_FXRSTOR`.
pub const OP_FXRSTOR: u32 = 97;

/// C `OCERZ_OP_LDMXCSR`.
pub const OP_LDMXCSR: u32 = 98;

/// C `OCERZ_OP_STMXCSR`.
pub const OP_STMXCSR: u32 = 99;

/// C `OCERZ_OP_PREFETCH`.
pub const OP_PREFETCH: u32 = 100;

/// C `OCERZ_OP_CLFLUSH`.
pub const OP_CLFLUSH: u32 = 101;

/// C `OCERZ_OP_EMMS`.
pub const OP_EMMS: u32 = 102;

/// C `OCERZ_OP_X87_FIRST`.
pub const OP_X87_FIRST: u32 = 103;

/// C `OCERZ_OP_FLD`.
pub const OP_FLD: u32 = 104;

/// C `OCERZ_OP_FST`.
pub const OP_FST: u32 = 105;

/// C `OCERZ_OP_FSTP`.
pub const OP_FSTP: u32 = 106;

/// C `OCERZ_OP_FILD`.
pub const OP_FILD: u32 = 107;

/// C `OCERZ_OP_FIST`.
pub const OP_FIST: u32 = 108;

/// C `OCERZ_OP_FISTP`.
pub const OP_FISTP: u32 = 109;

/// C `OCERZ_OP_FLDCW`.
pub const OP_FLDCW: u32 = 110;

/// C `OCERZ_OP_FNSTCW`.
pub const OP_FNSTCW: u32 = 111;

/// C `OCERZ_OP_FNSTSW`.
pub const OP_FNSTSW: u32 = 112;

/// C `OCERZ_OP_FNSTENV`.
pub const OP_FNSTENV: u32 = 113;

/// C `OCERZ_OP_FLDENV`.
pub const OP_FLDENV: u32 = 114;

/// C `OCERZ_OP_FXCH`.
pub const OP_FXCH: u32 = 115;

/// C `OCERZ_OP_FCHS`.
pub const OP_FCHS: u32 = 116;

/// C `OCERZ_OP_FABS`.
pub const OP_FABS: u32 = 117;

/// C `OCERZ_OP_FADD`.
pub const OP_FADD: u32 = 118;

/// C `OCERZ_OP_FADDP`.
pub const OP_FADDP: u32 = 119;

/// C `OCERZ_OP_FIADD`.
pub const OP_FIADD: u32 = 120;

/// C `OCERZ_OP_FSUB`.
pub const OP_FSUB: u32 = 121;

/// C `OCERZ_OP_FSUBR`.
pub const OP_FSUBR: u32 = 122;

/// C `OCERZ_OP_FSUBP`.
pub const OP_FSUBP: u32 = 123;

/// C `OCERZ_OP_FSUBRP`.
pub const OP_FSUBRP: u32 = 124;

/// C `OCERZ_OP_FISUB`.
pub const OP_FISUB: u32 = 125;

/// C `OCERZ_OP_FISUBR`.
pub const OP_FISUBR: u32 = 126;

/// C `OCERZ_OP_FMUL`.
pub const OP_FMUL: u32 = 127;

/// C `OCERZ_OP_FMULP`.
pub const OP_FMULP: u32 = 128;

/// C `OCERZ_OP_FIMUL`.
pub const OP_FIMUL: u32 = 129;

/// C `OCERZ_OP_FDIV`.
pub const OP_FDIV: u32 = 130;

/// C `OCERZ_OP_FDIVR`.
pub const OP_FDIVR: u32 = 131;

/// C `OCERZ_OP_FDIVP`.
pub const OP_FDIVP: u32 = 132;

/// C `OCERZ_OP_FDIVRP`.
pub const OP_FDIVRP: u32 = 133;

/// C `OCERZ_OP_FIDIV`.
pub const OP_FIDIV: u32 = 134;

/// C `OCERZ_OP_FIDIVR`.
pub const OP_FIDIVR: u32 = 135;

/// C `OCERZ_OP_FCOM`.
pub const OP_FCOM: u32 = 136;

/// C `OCERZ_OP_FCOMP`.
pub const OP_FCOMP: u32 = 137;

/// C `OCERZ_OP_FCOMPP`.
pub const OP_FCOMPP: u32 = 138;

/// C `OCERZ_OP_FCOMI`.
pub const OP_FCOMI: u32 = 139;

/// C `OCERZ_OP_FCOMIP`.
pub const OP_FCOMIP: u32 = 140;

/// C `OCERZ_OP_FUCOM`.
pub const OP_FUCOM: u32 = 141;

/// C `OCERZ_OP_FUCOMP`.
pub const OP_FUCOMP: u32 = 142;

/// C `OCERZ_OP_FUCOMPP`.
pub const OP_FUCOMPP: u32 = 143;

/// C `OCERZ_OP_FUCOMI`.
pub const OP_FUCOMI: u32 = 144;

/// C `OCERZ_OP_FUCOMIP`.
pub const OP_FUCOMIP: u32 = 145;

/// C `OCERZ_OP_FCMOVCC`.
pub const OP_FCMOVCC: u32 = 146;

/// C `OCERZ_OP_FTST`.
pub const OP_FTST: u32 = 147;

/// C `OCERZ_OP_FLDZ`.
pub const OP_FLDZ: u32 = 148;

/// C `OCERZ_OP_FLD1`.
pub const OP_FLD1: u32 = 149;

/// C `OCERZ_OP_FLDPI`.
pub const OP_FLDPI: u32 = 150;

/// C `OCERZ_OP_FLDL2E`.
pub const OP_FLDL2E: u32 = 151;

/// C `OCERZ_OP_FLDL2T`.
pub const OP_FLDL2T: u32 = 152;

/// C `OCERZ_OP_FLDLG2`.
pub const OP_FLDLG2: u32 = 153;

/// C `OCERZ_OP_FLDLN2`.
pub const OP_FLDLN2: u32 = 154;

/// C `OCERZ_OP_FSQRT`.
pub const OP_FSQRT: u32 = 155;

/// C `OCERZ_OP_FRNDINT`.
pub const OP_FRNDINT: u32 = 156;

/// C `OCERZ_OP_F2XM1`.
pub const OP_F2XM1: u32 = 157;

/// C `OCERZ_OP_FYL2X`.
pub const OP_FYL2X: u32 = 158;

/// C `OCERZ_OP_FPTAN`.
pub const OP_FPTAN: u32 = 159;

/// C `OCERZ_OP_FPATAN`.
pub const OP_FPATAN: u32 = 160;

/// C `OCERZ_OP_FPREM`.
pub const OP_FPREM: u32 = 161;

/// C `OCERZ_OP_FPREM1`.
pub const OP_FPREM1: u32 = 162;

/// C `OCERZ_OP_FSCALE`.
pub const OP_FSCALE: u32 = 163;

/// C `OCERZ_OP_FSIN`.
pub const OP_FSIN: u32 = 164;

/// C `OCERZ_OP_FCOS`.
pub const OP_FCOS: u32 = 165;

/// C `OCERZ_OP_FSINCOS`.
pub const OP_FSINCOS: u32 = 166;

/// C `OCERZ_OP_FNINIT`.
pub const OP_FNINIT: u32 = 167;

/// C `OCERZ_OP_FNCLEX`.
pub const OP_FNCLEX: u32 = 168;

/// C `OCERZ_OP_FFREE`.
pub const OP_FFREE: u32 = 169;

/// C `OCERZ_OP_FINCSTP`.
pub const OP_FINCSTP: u32 = 170;

/// C `OCERZ_OP_FDECSTP`.
pub const OP_FDECSTP: u32 = 171;

/// C `OCERZ_OP_FWAIT`.
pub const OP_FWAIT: u32 = 172;

/// C `OCERZ_OP_FICOM`.
pub const OP_FICOM: u32 = 173;

/// C `OCERZ_OP_FICOMP`.
pub const OP_FICOMP: u32 = 174;

/// C `OCERZ_OP_FISTTP`.
pub const OP_FISTTP: u32 = 175;

/// C `OCERZ_OP_FBLD`.
pub const OP_FBLD: u32 = 176;

/// C `OCERZ_OP_FBSTP`.
pub const OP_FBSTP: u32 = 177;

/// C `OCERZ_OP_FXAM`.
pub const OP_FXAM: u32 = 178;

/// C `OCERZ_OP_FXTRACT`.
pub const OP_FXTRACT: u32 = 179;

/// C `OCERZ_OP_FYL2XP1`.
pub const OP_FYL2XP1: u32 = 180;

/// C `OCERZ_OP_FNSAVE`.
pub const OP_FNSAVE: u32 = 181;

/// C `OCERZ_OP_FRSTOR`.
pub const OP_FRSTOR: u32 = 182;

/// C `OCERZ_OP_FFREEP`.
pub const OP_FFREEP: u32 = 183;

/// C `OCERZ_OP_SSE_FIRST`.
pub const OP_SSE_FIRST: u32 = 184;

/// C `OCERZ_OP_MOVUPS`.
pub const OP_MOVUPS: u32 = 185;

/// C `OCERZ_OP_MOVAPS`.
pub const OP_MOVAPS: u32 = 186;

/// C `OCERZ_OP_MOVDQA`.
pub const OP_MOVDQA: u32 = 187;

/// C `OCERZ_OP_MOVDQU`.
pub const OP_MOVDQU: u32 = 188;

/// C `OCERZ_OP_MOVSS`.
pub const OP_MOVSS: u32 = 189;

/// C `OCERZ_OP_MOVSDX`.
pub const OP_MOVSDX: u32 = 190;

/// C `OCERZ_OP_MOVD`.
pub const OP_MOVD: u32 = 191;

/// C `OCERZ_OP_MOVQX`.
pub const OP_MOVQX: u32 = 192;

/// C `OCERZ_OP_MOVLPS`.
pub const OP_MOVLPS: u32 = 193;

/// C `OCERZ_OP_MOVHPS`.
pub const OP_MOVHPS: u32 = 194;

/// C `OCERZ_OP_MOVLHPS`.
pub const OP_MOVLHPS: u32 = 195;

/// C `OCERZ_OP_MOVHLPS`.
pub const OP_MOVHLPS: u32 = 196;

/// C `OCERZ_OP_MOVMSKPS`.
pub const OP_MOVMSKPS: u32 = 197;

/// C `OCERZ_OP_MOVMSKPD`.
pub const OP_MOVMSKPD: u32 = 198;

/// C `OCERZ_OP_PMOVMSKB`.
pub const OP_PMOVMSKB: u32 = 199;

/// C `OCERZ_OP_MOVSHDUP`.
pub const OP_MOVSHDUP: u32 = 200;

/// C `OCERZ_OP_MOVSLDUP`.
pub const OP_MOVSLDUP: u32 = 201;

/// C `OCERZ_OP_MOVDDUP`.
pub const OP_MOVDDUP: u32 = 202;

/// C `OCERZ_OP_MOVNTI`.
pub const OP_MOVNTI: u32 = 203;

/// C `OCERZ_OP_ADDPS`.
pub const OP_ADDPS: u32 = 204;

/// C `OCERZ_OP_ADDPD`.
pub const OP_ADDPD: u32 = 205;

/// C `OCERZ_OP_ADDSS`.
pub const OP_ADDSS: u32 = 206;

/// C `OCERZ_OP_ADDSD`.
pub const OP_ADDSD: u32 = 207;

/// C `OCERZ_OP_SUBPS`.
pub const OP_SUBPS: u32 = 208;

/// C `OCERZ_OP_SUBPD`.
pub const OP_SUBPD: u32 = 209;

/// C `OCERZ_OP_SUBSS`.
pub const OP_SUBSS: u32 = 210;

/// C `OCERZ_OP_SUBSD`.
pub const OP_SUBSD: u32 = 211;

/// C `OCERZ_OP_MULPS`.
pub const OP_MULPS: u32 = 212;

/// C `OCERZ_OP_MULPD`.
pub const OP_MULPD: u32 = 213;

/// C `OCERZ_OP_MULSS`.
pub const OP_MULSS: u32 = 214;

/// C `OCERZ_OP_MULSD`.
pub const OP_MULSD: u32 = 215;

/// C `OCERZ_OP_DIVPS`.
pub const OP_DIVPS: u32 = 216;

/// C `OCERZ_OP_DIVPD`.
pub const OP_DIVPD: u32 = 217;

/// C `OCERZ_OP_DIVSS`.
pub const OP_DIVSS: u32 = 218;

/// C `OCERZ_OP_DIVSD`.
pub const OP_DIVSD: u32 = 219;

/// C `OCERZ_OP_MINPS`.
pub const OP_MINPS: u32 = 220;

/// C `OCERZ_OP_MINPD`.
pub const OP_MINPD: u32 = 221;

/// C `OCERZ_OP_MINSS`.
pub const OP_MINSS: u32 = 222;

/// C `OCERZ_OP_MINSD`.
pub const OP_MINSD: u32 = 223;

/// C `OCERZ_OP_MAXPS`.
pub const OP_MAXPS: u32 = 224;

/// C `OCERZ_OP_MAXPD`.
pub const OP_MAXPD: u32 = 225;

/// C `OCERZ_OP_MAXSS`.
pub const OP_MAXSS: u32 = 226;

/// C `OCERZ_OP_MAXSD`.
pub const OP_MAXSD: u32 = 227;

/// C `OCERZ_OP_SQRTPS`.
pub const OP_SQRTPS: u32 = 228;

/// C `OCERZ_OP_SQRTPD`.
pub const OP_SQRTPD: u32 = 229;

/// C `OCERZ_OP_SQRTSS`.
pub const OP_SQRTSS: u32 = 230;

/// C `OCERZ_OP_SQRTSD`.
pub const OP_SQRTSD: u32 = 231;

/// C `OCERZ_OP_HADDPS`.
pub const OP_HADDPS: u32 = 232;

/// C `OCERZ_OP_HADDPD`.
pub const OP_HADDPD: u32 = 233;

/// C `OCERZ_OP_HSUBPS`.
pub const OP_HSUBPS: u32 = 234;

/// C `OCERZ_OP_HSUBPD`.
pub const OP_HSUBPD: u32 = 235;

/// C `OCERZ_OP_ADDSUBPS`.
pub const OP_ADDSUBPS: u32 = 236;

/// C `OCERZ_OP_ADDSUBPD`.
pub const OP_ADDSUBPD: u32 = 237;

/// C `OCERZ_OP_RSQRTPS`.
pub const OP_RSQRTPS: u32 = 238;

/// C `OCERZ_OP_RSQRTSS`.
pub const OP_RSQRTSS: u32 = 239;

/// C `OCERZ_OP_RCPPS`.
pub const OP_RCPPS: u32 = 240;

/// C `OCERZ_OP_RCPSS`.
pub const OP_RCPSS: u32 = 241;

/// C `OCERZ_OP_ANDPS`.
pub const OP_ANDPS: u32 = 242;

/// C `OCERZ_OP_ANDNPS`.
pub const OP_ANDNPS: u32 = 243;

/// C `OCERZ_OP_ORPS`.
pub const OP_ORPS: u32 = 244;

/// C `OCERZ_OP_XORPS`.
pub const OP_XORPS: u32 = 245;

/// C `OCERZ_OP_PAND`.
pub const OP_PAND: u32 = 246;

/// C `OCERZ_OP_PANDN`.
pub const OP_PANDN: u32 = 247;

/// C `OCERZ_OP_POR`.
pub const OP_POR: u32 = 248;

/// C `OCERZ_OP_PXOR`.
pub const OP_PXOR: u32 = 249;

/// C `OCERZ_OP_CMPPS`.
pub const OP_CMPPS: u32 = 250;

/// C `OCERZ_OP_CMPPD`.
pub const OP_CMPPD: u32 = 251;

/// C `OCERZ_OP_CMPSS`.
pub const OP_CMPSS: u32 = 252;

/// C `OCERZ_OP_CMPSDX`.
pub const OP_CMPSDX: u32 = 253;

/// C `OCERZ_OP_COMISS`.
pub const OP_COMISS: u32 = 254;

/// C `OCERZ_OP_COMISD`.
pub const OP_COMISD: u32 = 255;

/// C `OCERZ_OP_UCOMISS`.
pub const OP_UCOMISS: u32 = 256;

/// C `OCERZ_OP_UCOMISD`.
pub const OP_UCOMISD: u32 = 257;

/// C `OCERZ_OP_PCMPEQB`.
pub const OP_PCMPEQB: u32 = 258;

/// C `OCERZ_OP_PCMPEQW`.
pub const OP_PCMPEQW: u32 = 259;

/// C `OCERZ_OP_PCMPEQD`.
pub const OP_PCMPEQD: u32 = 260;

/// C `OCERZ_OP_PCMPEQQ`.
pub const OP_PCMPEQQ: u32 = 261;

/// C `OCERZ_OP_PCMPGTB`.
pub const OP_PCMPGTB: u32 = 262;

/// C `OCERZ_OP_PCMPGTW`.
pub const OP_PCMPGTW: u32 = 263;

/// C `OCERZ_OP_PCMPGTD`.
pub const OP_PCMPGTD: u32 = 264;

/// C `OCERZ_OP_PCMPGTQ`.
pub const OP_PCMPGTQ: u32 = 265;

/// C `OCERZ_OP_CVTSI2SS`.
pub const OP_CVTSI2SS: u32 = 266;

/// C `OCERZ_OP_CVTSI2SD`.
pub const OP_CVTSI2SD: u32 = 267;

/// C `OCERZ_OP_CVTSS2SI`.
pub const OP_CVTSS2SI: u32 = 268;

/// C `OCERZ_OP_CVTSD2SI`.
pub const OP_CVTSD2SI: u32 = 269;

/// C `OCERZ_OP_CVTTSS2SI`.
pub const OP_CVTTSS2SI: u32 = 270;

/// C `OCERZ_OP_CVTTSD2SI`.
pub const OP_CVTTSD2SI: u32 = 271;

/// C `OCERZ_OP_CVTSS2SD`.
pub const OP_CVTSS2SD: u32 = 272;

/// C `OCERZ_OP_CVTSD2SS`.
pub const OP_CVTSD2SS: u32 = 273;

/// C `OCERZ_OP_CVTPS2PD`.
pub const OP_CVTPS2PD: u32 = 274;

/// C `OCERZ_OP_CVTPD2PS`.
pub const OP_CVTPD2PS: u32 = 275;

/// C `OCERZ_OP_CVTDQ2PS`.
pub const OP_CVTDQ2PS: u32 = 276;

/// C `OCERZ_OP_CVTPS2DQ`.
pub const OP_CVTPS2DQ: u32 = 277;

/// C `OCERZ_OP_CVTTPS2DQ`.
pub const OP_CVTTPS2DQ: u32 = 278;

/// C `OCERZ_OP_CVTDQ2PD`.
pub const OP_CVTDQ2PD: u32 = 279;

/// C `OCERZ_OP_CVTPD2DQ`.
pub const OP_CVTPD2DQ: u32 = 280;

/// C `OCERZ_OP_CVTTPD2DQ`.
pub const OP_CVTTPD2DQ: u32 = 281;

/// C `OCERZ_OP_PADDB`.
pub const OP_PADDB: u32 = 282;

/// C `OCERZ_OP_PADDW`.
pub const OP_PADDW: u32 = 283;

/// C `OCERZ_OP_PADDD`.
pub const OP_PADDD: u32 = 284;

/// C `OCERZ_OP_PADDQ`.
pub const OP_PADDQ: u32 = 285;

/// C `OCERZ_OP_PSUBB`.
pub const OP_PSUBB: u32 = 286;

/// C `OCERZ_OP_PSUBW`.
pub const OP_PSUBW: u32 = 287;

/// C `OCERZ_OP_PSUBD`.
pub const OP_PSUBD: u32 = 288;

/// C `OCERZ_OP_PSUBQ`.
pub const OP_PSUBQ: u32 = 289;

/// C `OCERZ_OP_PADDSB`.
pub const OP_PADDSB: u32 = 290;

/// C `OCERZ_OP_PADDSW`.
pub const OP_PADDSW: u32 = 291;

/// C `OCERZ_OP_PADDUSB`.
pub const OP_PADDUSB: u32 = 292;

/// C `OCERZ_OP_PADDUSW`.
pub const OP_PADDUSW: u32 = 293;

/// C `OCERZ_OP_PSUBSB`.
pub const OP_PSUBSB: u32 = 294;

/// C `OCERZ_OP_PSUBSW`.
pub const OP_PSUBSW: u32 = 295;

/// C `OCERZ_OP_PSUBUSB`.
pub const OP_PSUBUSB: u32 = 296;

/// C `OCERZ_OP_PSUBUSW`.
pub const OP_PSUBUSW: u32 = 297;

/// C `OCERZ_OP_PMULLW`.
pub const OP_PMULLW: u32 = 298;

/// C `OCERZ_OP_PMULLD`.
pub const OP_PMULLD: u32 = 299;

/// C `OCERZ_OP_PMULHW`.
pub const OP_PMULHW: u32 = 300;

/// C `OCERZ_OP_PMULHUW`.
pub const OP_PMULHUW: u32 = 301;

/// C `OCERZ_OP_PMULUDQ`.
pub const OP_PMULUDQ: u32 = 302;

/// C `OCERZ_OP_PMADDWD`.
pub const OP_PMADDWD: u32 = 303;

/// C `OCERZ_OP_PAVGB`.
pub const OP_PAVGB: u32 = 304;

/// C `OCERZ_OP_PAVGW`.
pub const OP_PAVGW: u32 = 305;

/// C `OCERZ_OP_PMAXUB`.
pub const OP_PMAXUB: u32 = 306;

/// C `OCERZ_OP_PMAXSW`.
pub const OP_PMAXSW: u32 = 307;

/// C `OCERZ_OP_PMINUB`.
pub const OP_PMINUB: u32 = 308;

/// C `OCERZ_OP_PMINSW`.
pub const OP_PMINSW: u32 = 309;

/// C `OCERZ_OP_PMAXSB`.
pub const OP_PMAXSB: u32 = 310;

/// C `OCERZ_OP_PMAXSD`.
pub const OP_PMAXSD: u32 = 311;

/// C `OCERZ_OP_PMAXUW`.
pub const OP_PMAXUW: u32 = 312;

/// C `OCERZ_OP_PMAXUD`.
pub const OP_PMAXUD: u32 = 313;

/// C `OCERZ_OP_PMINSB`.
pub const OP_PMINSB: u32 = 314;

/// C `OCERZ_OP_PMINSD`.
pub const OP_PMINSD: u32 = 315;

/// C `OCERZ_OP_PMINUW`.
pub const OP_PMINUW: u32 = 316;

/// C `OCERZ_OP_PMINUD`.
pub const OP_PMINUD: u32 = 317;

/// C `OCERZ_OP_PSADBW`.
pub const OP_PSADBW: u32 = 318;

/// C `OCERZ_OP_PABSB`.
pub const OP_PABSB: u32 = 319;

/// C `OCERZ_OP_PABSW`.
pub const OP_PABSW: u32 = 320;

/// C `OCERZ_OP_PABSD`.
pub const OP_PABSD: u32 = 321;

/// C `OCERZ_OP_PACKSSWB`.
pub const OP_PACKSSWB: u32 = 322;

/// C `OCERZ_OP_PACKSSDW`.
pub const OP_PACKSSDW: u32 = 323;

/// C `OCERZ_OP_PACKUSWB`.
pub const OP_PACKUSWB: u32 = 324;

/// C `OCERZ_OP_PACKUSDW`.
pub const OP_PACKUSDW: u32 = 325;

/// C `OCERZ_OP_PUNPCKLBW`.
pub const OP_PUNPCKLBW: u32 = 326;

/// C `OCERZ_OP_PUNPCKLWD`.
pub const OP_PUNPCKLWD: u32 = 327;

/// C `OCERZ_OP_PUNPCKLDQ`.
pub const OP_PUNPCKLDQ: u32 = 328;

/// C `OCERZ_OP_PUNPCKLQDQ`.
pub const OP_PUNPCKLQDQ: u32 = 329;

/// C `OCERZ_OP_PUNPCKHBW`.
pub const OP_PUNPCKHBW: u32 = 330;

/// C `OCERZ_OP_PUNPCKHWD`.
pub const OP_PUNPCKHWD: u32 = 331;

/// C `OCERZ_OP_PUNPCKHDQ`.
pub const OP_PUNPCKHDQ: u32 = 332;

/// C `OCERZ_OP_PUNPCKHQDQ`.
pub const OP_PUNPCKHQDQ: u32 = 333;

/// C `OCERZ_OP_PSHUFD`.
pub const OP_PSHUFD: u32 = 334;

/// C `OCERZ_OP_PSHUFLW`.
pub const OP_PSHUFLW: u32 = 335;

/// C `OCERZ_OP_PSHUFHW`.
pub const OP_PSHUFHW: u32 = 336;

/// C `OCERZ_OP_PSHUFB`.
pub const OP_PSHUFB: u32 = 337;

/// C `OCERZ_OP_PHADDW`.
pub const OP_PHADDW: u32 = 338;

/// C `OCERZ_OP_PHADDD`.
pub const OP_PHADDD: u32 = 339;

/// C `OCERZ_OP_PHADDSW`.
pub const OP_PHADDSW: u32 = 340;

/// C `OCERZ_OP_PHSUBW`.
pub const OP_PHSUBW: u32 = 341;

/// C `OCERZ_OP_PHSUBD`.
pub const OP_PHSUBD: u32 = 342;

/// C `OCERZ_OP_PHSUBSW`.
pub const OP_PHSUBSW: u32 = 343;

/// C `OCERZ_OP_PSIGNB`.
pub const OP_PSIGNB: u32 = 344;

/// C `OCERZ_OP_PSIGNW`.
pub const OP_PSIGNW: u32 = 345;

/// C `OCERZ_OP_PSIGND`.
pub const OP_PSIGND: u32 = 346;

/// C `OCERZ_OP_PMADDUBSW`.
pub const OP_PMADDUBSW: u32 = 347;

/// C `OCERZ_OP_PMULHRSW`.
pub const OP_PMULHRSW: u32 = 348;

/// C `OCERZ_OP_PALIGNR`.
pub const OP_PALIGNR: u32 = 349;

/// C `OCERZ_OP_SHUFPS`.
pub const OP_SHUFPS: u32 = 350;

/// C `OCERZ_OP_SHUFPD`.
pub const OP_SHUFPD: u32 = 351;

/// C `OCERZ_OP_UNPCKLPS`.
pub const OP_UNPCKLPS: u32 = 352;

/// C `OCERZ_OP_UNPCKHPS`.
pub const OP_UNPCKHPS: u32 = 353;

/// C `OCERZ_OP_UNPCKLPD`.
pub const OP_UNPCKLPD: u32 = 354;

/// C `OCERZ_OP_UNPCKHPD`.
pub const OP_UNPCKHPD: u32 = 355;

/// C `OCERZ_OP_PSLLW`.
pub const OP_PSLLW: u32 = 356;

/// C `OCERZ_OP_PSLLD`.
pub const OP_PSLLD: u32 = 357;

/// C `OCERZ_OP_PSLLQ`.
pub const OP_PSLLQ: u32 = 358;

/// C `OCERZ_OP_PSRLW`.
pub const OP_PSRLW: u32 = 359;

/// C `OCERZ_OP_PSRLD`.
pub const OP_PSRLD: u32 = 360;

/// C `OCERZ_OP_PSRLQ`.
pub const OP_PSRLQ: u32 = 361;

/// C `OCERZ_OP_PSRAW`.
pub const OP_PSRAW: u32 = 362;

/// C `OCERZ_OP_PSRAD`.
pub const OP_PSRAD: u32 = 363;

/// C `OCERZ_OP_PSLLDQ`.
pub const OP_PSLLDQ: u32 = 364;

/// C `OCERZ_OP_PSRLDQ`.
pub const OP_PSRLDQ: u32 = 365;

/// C `OCERZ_OP_PEXTRB`.
pub const OP_PEXTRB: u32 = 366;

/// C `OCERZ_OP_PEXTRW`.
pub const OP_PEXTRW: u32 = 367;

/// C `OCERZ_OP_PEXTRD`.
pub const OP_PEXTRD: u32 = 368;

/// C `OCERZ_OP_PEXTRQ`.
pub const OP_PEXTRQ: u32 = 369;

/// C `OCERZ_OP_PINSRB`.
pub const OP_PINSRB: u32 = 370;

/// C `OCERZ_OP_PINSRW`.
pub const OP_PINSRW: u32 = 371;

/// C `OCERZ_OP_PINSRD`.
pub const OP_PINSRD: u32 = 372;

/// C `OCERZ_OP_PINSRQ`.
pub const OP_PINSRQ: u32 = 373;

/// C `OCERZ_OP_EXTRACTPS`.
pub const OP_EXTRACTPS: u32 = 374;

/// C `OCERZ_OP_INSERTPS`.
pub const OP_INSERTPS: u32 = 375;

/// C `OCERZ_OP_PTEST`.
pub const OP_PTEST: u32 = 376;

/// C `OCERZ_OP_PMOVZXBW`.
pub const OP_PMOVZXBW: u32 = 377;

/// C `OCERZ_OP_PMOVZXBD`.
pub const OP_PMOVZXBD: u32 = 378;

/// C `OCERZ_OP_PMOVZXBQ`.
pub const OP_PMOVZXBQ: u32 = 379;

/// C `OCERZ_OP_PMOVZXWD`.
pub const OP_PMOVZXWD: u32 = 380;

/// C `OCERZ_OP_PMOVZXWQ`.
pub const OP_PMOVZXWQ: u32 = 381;

/// C `OCERZ_OP_PMOVZXDQ`.
pub const OP_PMOVZXDQ: u32 = 382;

/// C `OCERZ_OP_PMOVSXBW`.
pub const OP_PMOVSXBW: u32 = 383;

/// C `OCERZ_OP_PMOVSXBD`.
pub const OP_PMOVSXBD: u32 = 384;

/// C `OCERZ_OP_PMOVSXBQ`.
pub const OP_PMOVSXBQ: u32 = 385;

/// C `OCERZ_OP_PMOVSXWD`.
pub const OP_PMOVSXWD: u32 = 386;

/// C `OCERZ_OP_PMOVSXWQ`.
pub const OP_PMOVSXWQ: u32 = 387;

/// C `OCERZ_OP_PMOVSXDQ`.
pub const OP_PMOVSXDQ: u32 = 388;

/// C `OCERZ_OP_ROUNDPS`.
pub const OP_ROUNDPS: u32 = 389;

/// C `OCERZ_OP_ROUNDPD`.
pub const OP_ROUNDPD: u32 = 390;

/// C `OCERZ_OP_ROUNDSS`.
pub const OP_ROUNDSS: u32 = 391;

/// C `OCERZ_OP_ROUNDSD`.
pub const OP_ROUNDSD: u32 = 392;

/// C `OCERZ_OP_PBLENDW`.
pub const OP_PBLENDW: u32 = 393;

/// C `OCERZ_OP_BLENDPS`.
pub const OP_BLENDPS: u32 = 394;

/// C `OCERZ_OP_BLENDPD`.
pub const OP_BLENDPD: u32 = 395;

/// C `OCERZ_OP_BLENDVPS`.
pub const OP_BLENDVPS: u32 = 396;

/// C `OCERZ_OP_BLENDVPD`.
pub const OP_BLENDVPD: u32 = 397;

/// C `OCERZ_OP_PBLENDVB`.
pub const OP_PBLENDVB: u32 = 398;

/// C `OCERZ_OP_AESENC`.
pub const OP_AESENC: u32 = 399;

/// C `OCERZ_OP_AESENCLAST`.
pub const OP_AESENCLAST: u32 = 400;

/// C `OCERZ_OP_AESDEC`.
pub const OP_AESDEC: u32 = 401;

/// C `OCERZ_OP_AESDECLAST`.
pub const OP_AESDECLAST: u32 = 402;

/// C `OCERZ_OP_AESIMC`.
pub const OP_AESIMC: u32 = 403;

/// C `OCERZ_OP_AESKEYGENASSIST`.
pub const OP_AESKEYGENASSIST: u32 = 404;

/// C `OCERZ_OP_PCLMULQDQ`.
pub const OP_PCLMULQDQ: u32 = 405;

/// C `OCERZ_OP_PUSHA`.
pub const OP_PUSHA: u32 = 406;

/// C `OCERZ_OP_POPA`.
pub const OP_POPA: u32 = 407;

/// C `OCERZ_OP_PUSHSEG`.
pub const OP_PUSHSEG: u32 = 408;

/// C `OCERZ_OP_POPSEG`.
pub const OP_POPSEG: u32 = 409;

/// C `OCERZ_OP_DAA`.
pub const OP_DAA: u32 = 410;

/// C `OCERZ_OP_DAS`.
pub const OP_DAS: u32 = 411;

/// C `OCERZ_OP_AAA`.
pub const OP_AAA: u32 = 412;

/// C `OCERZ_OP_AAS`.
pub const OP_AAS: u32 = 413;

/// C `OCERZ_OP_AAM`.
pub const OP_AAM: u32 = 414;

/// C `OCERZ_OP_AAD`.
pub const OP_AAD: u32 = 415;

/// C `OCERZ_OP_BOUND`.
pub const OP_BOUND: u32 = 416;

/// C `OCERZ_OP_LES`.
pub const OP_LES: u32 = 417;

/// C `OCERZ_OP_LDS`.
pub const OP_LDS: u32 = 418;

/// C `OCERZ_OP_INTO`.
pub const OP_INTO: u32 = 419;

/// C `OCERZ_OP_SALC`.
pub const OP_SALC: u32 = 420;

/// C `OCERZ_OP_PMULDQ`.
pub const OP_PMULDQ: u32 = 421;

/// C `OCERZ_OP_MPSADBW`.
pub const OP_MPSADBW: u32 = 422;

/// C `OCERZ_OP_PHMINPOSUW`.
pub const OP_PHMINPOSUW: u32 = 423;

/// C `OCERZ_OP_DPPS`.
pub const OP_DPPS: u32 = 424;

/// C `OCERZ_OP_DPPD`.
pub const OP_DPPD: u32 = 425;

/// C `OCERZ_OP_CRC32`.
pub const OP_CRC32: u32 = 426;

/// C `OCERZ_OP_PCMPESTRM`.
pub const OP_PCMPESTRM: u32 = 427;

/// C `OCERZ_OP_PCMPESTRI`.
pub const OP_PCMPESTRI: u32 = 428;

/// C `OCERZ_OP_PCMPISTRM`.
pub const OP_PCMPISTRM: u32 = 429;

/// C `OCERZ_OP_PCMPISTRI`.
pub const OP_PCMPISTRI: u32 = 430;

/// C `OCERZ_OP_MOVFROMSEG`.
pub const OP_MOVFROMSEG: u32 = 431;

/// C `OCERZ_OP_VBROADCASTSS`.
pub const OP_VBROADCASTSS: u32 = 432;

/// C `OCERZ_OP_VBROADCASTSD`.
pub const OP_VBROADCASTSD: u32 = 433;

/// C `OCERZ_OP_VBROADCASTF128`.
pub const OP_VBROADCASTF128: u32 = 434;

/// C `OCERZ_OP_VPERMILPS`.
pub const OP_VPERMILPS: u32 = 435;

/// C `OCERZ_OP_VPERMILPD`.
pub const OP_VPERMILPD: u32 = 436;

/// C `OCERZ_OP_VTESTPS`.
pub const OP_VTESTPS: u32 = 437;

/// C `OCERZ_OP_VTESTPD`.
pub const OP_VTESTPD: u32 = 438;

/// C `OCERZ_OP_VCVTPH2PS`.
pub const OP_VCVTPH2PS: u32 = 439;

/// C `OCERZ_OP_VCVTPS2PH`.
pub const OP_VCVTPS2PH: u32 = 440;

/// C `OCERZ_OP_VINSERTF128`.
pub const OP_VINSERTF128: u32 = 441;

/// C `OCERZ_OP_VEXTRACTF128`.
pub const OP_VEXTRACTF128: u32 = 442;

/// C `OCERZ_OP_VPERM2F128`.
pub const OP_VPERM2F128: u32 = 443;

/// C `OCERZ_OP_VZEROUPPER`.
pub const OP_VZEROUPPER: u32 = 444;

/// C `OCERZ_OP_VZEROALL`.
pub const OP_VZEROALL: u32 = 445;

/// C `OCERZ_OP_CVTPI2PS`.
pub const OP_CVTPI2PS: u32 = 446;

/// C `OCERZ_OP_CVTPI2PD`.
pub const OP_CVTPI2PD: u32 = 447;

/// C `OCERZ_OP_CVTPS2PI`.
pub const OP_CVTPS2PI: u32 = 448;

/// C `OCERZ_OP_CVTTPS2PI`.
pub const OP_CVTTPS2PI: u32 = 449;

/// C `OCERZ_OP_CVTPD2PI`.
pub const OP_CVTPD2PI: u32 = 450;

/// C `OCERZ_OP_CVTTPD2PI`.
pub const OP_CVTTPD2PI: u32 = 451;

/// C `OCERZ_OP_VPBROADCASTB`.
pub const OP_VPBROADCASTB: u32 = 452;

/// C `OCERZ_OP_VPBROADCASTW`.
pub const OP_VPBROADCASTW: u32 = 453;

/// C `OCERZ_OP_VPBROADCASTD`.
pub const OP_VPBROADCASTD: u32 = 454;

/// C `OCERZ_OP_VPBROADCASTQ`.
pub const OP_VPBROADCASTQ: u32 = 455;

/// C `OCERZ_OP_VBROADCASTI128`.
pub const OP_VBROADCASTI128: u32 = 456;

/// C `OCERZ_OP_VINSERTI128`.
pub const OP_VINSERTI128: u32 = 457;

/// C `OCERZ_OP_VEXTRACTI128`.
pub const OP_VEXTRACTI128: u32 = 458;

/// C `OCERZ_OP_VPERM2I128`.
pub const OP_VPERM2I128: u32 = 459;

/// C `OCERZ_OP_VPBLENDD`.
pub const OP_VPBLENDD: u32 = 460;

/// C `OCERZ_OP_VPERMD`.
pub const OP_VPERMD: u32 = 461;

/// C `OCERZ_OP_VPERMPS`.
pub const OP_VPERMPS: u32 = 462;

/// C `OCERZ_OP_VPERMQ`.
pub const OP_VPERMQ: u32 = 463;

/// C `OCERZ_OP_VPERMPD`.
pub const OP_VPERMPD: u32 = 464;

/// C `OCERZ_OP_VPSLLVD`.
pub const OP_VPSLLVD: u32 = 465;

/// C `OCERZ_OP_VPSLLVQ`.
pub const OP_VPSLLVQ: u32 = 466;

/// C `OCERZ_OP_VPSRLVD`.
pub const OP_VPSRLVD: u32 = 467;

/// C `OCERZ_OP_VPSRLVQ`.
pub const OP_VPSRLVQ: u32 = 468;

/// C `OCERZ_OP_VPSRAVD`.
pub const OP_VPSRAVD: u32 = 469;

/// C `OCERZ_OP_VPMASKMOVD`.
pub const OP_VPMASKMOVD: u32 = 470;

/// C `OCERZ_OP_VPMASKMOVQ`.
pub const OP_VPMASKMOVQ: u32 = 471;

/// C `OCERZ_OP_VMASKMOVPS`.
pub const OP_VMASKMOVPS: u32 = 472;

/// C `OCERZ_OP_VMASKMOVPD`.
pub const OP_VMASKMOVPD: u32 = 473;

/// C `OCERZ_OP_VPGATHERDD`.
pub const OP_VPGATHERDD: u32 = 474;

/// C `OCERZ_OP_VPGATHERDQ`.
pub const OP_VPGATHERDQ: u32 = 475;

/// C `OCERZ_OP_VPGATHERQD`.
pub const OP_VPGATHERQD: u32 = 476;

/// C `OCERZ_OP_VPGATHERQQ`.
pub const OP_VPGATHERQQ: u32 = 477;

/// C `OCERZ_OP_VGATHERDPS`.
pub const OP_VGATHERDPS: u32 = 478;

/// C `OCERZ_OP_VGATHERDPD`.
pub const OP_VGATHERDPD: u32 = 479;

/// C `OCERZ_OP_VGATHERQPS`.
pub const OP_VGATHERQPS: u32 = 480;

/// C `OCERZ_OP_VGATHERQPD`.
pub const OP_VGATHERQPD: u32 = 481;

/// C `OCERZ_OP_VFMA_FIRST`.
pub const OP_VFMA_FIRST: u32 = 482;

/// C `OCERZ_OP_VFMA_LAST`.
pub const OP_VFMA_LAST: u32 = 541;

/// C `OCERZ_OP_ANDN`.
pub const OP_ANDN: u32 = 542;

/// C `OCERZ_OP_BLSR`.
pub const OP_BLSR: u32 = 543;

/// C `OCERZ_OP_BLSMSK`.
pub const OP_BLSMSK: u32 = 544;

/// C `OCERZ_OP_BLSI`.
pub const OP_BLSI: u32 = 545;

/// C `OCERZ_OP_BZHI`.
pub const OP_BZHI: u32 = 546;

/// C `OCERZ_OP_BEXTR`.
pub const OP_BEXTR: u32 = 547;

/// C `OCERZ_OP_PDEP`.
pub const OP_PDEP: u32 = 548;

/// C `OCERZ_OP_PEXT`.
pub const OP_PEXT: u32 = 549;

/// C `OCERZ_OP_MULX`.
pub const OP_MULX: u32 = 550;

/// C `OCERZ_OP_RORX`.
pub const OP_RORX: u32 = 551;

/// C `OCERZ_OP_SARX`.
pub const OP_SARX: u32 = 552;

/// C `OCERZ_OP_SHLX`.
pub const OP_SHLX: u32 = 553;

/// C `OCERZ_OP_SHRX`.
pub const OP_SHRX: u32 = 554;

/// C `OCERZ_OP_MOVBE`.
pub const OP_MOVBE: u32 = 555;

/// C `OCERZ_OP_XSAVE`.
pub const OP_XSAVE: u32 = 556;

/// C `OCERZ_OP_XRSTOR`.
pub const OP_XRSTOR: u32 = 557;

/// C `OCERZ_OP_RDRAND`.
pub const OP_RDRAND: u32 = 558;

/// C `OCERZ_OP_SYSENTER`.
pub const OP_SYSENTER: u32 = 559;

/// C `OCERZ_OP_COUNT`.
pub const OP_COUNT: u32 = 560;

/// C `OCERZ_SREG_ES`.
pub const SREG_ES: u32 = 0;

/// C `OCERZ_SREG_CS`.
pub const SREG_CS: u32 = 1;

/// C `OCERZ_SREG_SS`.
pub const SREG_SS: u32 = 2;

/// C `OCERZ_SREG_DS`.
pub const SREG_DS: u32 = 3;

/// C `OCERZ_SREG_FS`.
pub const SREG_FS: u32 = 4;

/// C `OCERZ_SREG_GS`.
pub const SREG_GS: u32 = 5;

/// C `OCERZ_VEX_PRESENT`.
pub const VEX_PRESENT: u64 = 0x01u64;

/// C `OCERZ_VEX_L`.
pub const VEX_L: u64 = 0x02u64;

/// C `OCERZ_VEX_W`.
pub const VEX_W: u64 = 0x04u64;

/// C `OCERZ_VEX_NDS`.
pub const VEX_NDS: u64 = 0x08u64;

/// C `OCERZ_VEX_NDD`.
pub const VEX_NDD: u64 = 0x10u64;

/// C `OCERZ_VEX_IS4`.
pub const VEX_IS4: u64 = 0x20u64;

/// C `X86Operand` (decode.h:604).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct X86Operand {
    pub kind: u8,
    pub reg: u8,
    pub size: u8,
    pub high8: u8,
    pub base: u8,
    pub index: u8,
    pub scale: u8,
    pub riprel: u8,
    pub disp: i64,
    pub imm: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(X86Operand, kind) == 0);
    assert!(core::mem::offset_of!(X86Operand, reg) == 1);
    assert!(core::mem::offset_of!(X86Operand, size) == 2);
    assert!(core::mem::offset_of!(X86Operand, high8) == 3);
    assert!(core::mem::offset_of!(X86Operand, base) == 4);
    assert!(core::mem::offset_of!(X86Operand, index) == 5);
    assert!(core::mem::offset_of!(X86Operand, scale) == 6);
    assert!(core::mem::offset_of!(X86Operand, riprel) == 7);
    assert!(core::mem::offset_of!(X86Operand, disp) == 8);
    assert!(core::mem::offset_of!(X86Operand, imm) == 16);
    assert!(core::mem::size_of::<X86Operand>() == 24);
    assert!(core::mem::align_of::<X86Operand>() == 8);
};

impl Default for X86Operand {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `X86Insn` (decode.h:617).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct X86Insn {
    pub rip: u64,
    pub len: u8,
    pub op: u16,
    pub opsize: u8,
    pub addrsize: u8,
    pub rep: u8,
    pub lock: u8,
    pub seg: u8,
    pub cc: u8,
    pub nops: u8,
    pub mode32: u8,
    pub vex: u8,
    pub vvvv: u8,
    pub ops: [X86Operand; 3],
}

const _: () = {
    assert!(core::mem::offset_of!(X86Insn, rip) == 0);
    assert!(core::mem::offset_of!(X86Insn, len) == 8);
    assert!(core::mem::offset_of!(X86Insn, op) == 10);
    assert!(core::mem::offset_of!(X86Insn, opsize) == 12);
    assert!(core::mem::offset_of!(X86Insn, addrsize) == 13);
    assert!(core::mem::offset_of!(X86Insn, rep) == 14);
    assert!(core::mem::offset_of!(X86Insn, lock) == 15);
    assert!(core::mem::offset_of!(X86Insn, seg) == 16);
    assert!(core::mem::offset_of!(X86Insn, cc) == 17);
    assert!(core::mem::offset_of!(X86Insn, nops) == 18);
    assert!(core::mem::offset_of!(X86Insn, mode32) == 19);
    assert!(core::mem::offset_of!(X86Insn, vex) == 20);
    assert!(core::mem::offset_of!(X86Insn, vvvv) == 21);
    assert!(core::mem::offset_of!(X86Insn, ops) == 24);
    assert!(core::mem::size_of::<X86Insn>() == 96);
    assert!(core::mem::align_of::<X86Insn>() == 8);
};

impl Default for X86Insn {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `enum OcerzOpKind`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpKind {
    /// C `OCERZ_OPK_NONE`.
    None = 0,
    /// C `OCERZ_OPK_REG`.
    Reg = 1,
    /// C `OCERZ_OPK_XMM`.
    Xmm = 2,
    /// C `OCERZ_OPK_ST`.
    St = 3,
    /// C `OCERZ_OPK_MEM`.
    Mem = 4,
    /// C `OCERZ_OPK_IMM`.
    Imm = 5,
    /// C `OCERZ_OPK_MMX`.
    Mmx = 6,
}

impl OpKind {
    /// The variant whose C value is `raw`, if any.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::Reg),
            2 => Some(Self::Xmm),
            3 => Some(Self::St),
            4 => Some(Self::Mem),
            5 => Some(Self::Imm),
            6 => Some(Self::Mmx),
            _ => None,
        }
    }
}

/// C `enum OcerzRep`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rep {
    /// C `OCERZ_REP_NONE`.
    None = 0,
    /// C `OCERZ_REP_REP`.
    Rep = 1,
    /// C `OCERZ_REP_REPNE`.
    Repne = 2,
}

impl Rep {
    /// The variant whose C value is `raw`, if any.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::Rep),
            2 => Some(Self::Repne),
            _ => None,
        }
    }
}

/// C `enum OcerzCC`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cc {
    /// C `OCERZ_CC_O`.
    O = 0,
    /// C `OCERZ_CC_NO`.
    No = 1,
    /// C `OCERZ_CC_B`.
    B = 2,
    /// C `OCERZ_CC_AE`.
    Ae = 3,
    /// C `OCERZ_CC_E`.
    E = 4,
    /// C `OCERZ_CC_NE`.
    Ne = 5,
    /// C `OCERZ_CC_BE`.
    Be = 6,
    /// C `OCERZ_CC_A`.
    A = 7,
    /// C `OCERZ_CC_S`.
    S = 8,
    /// C `OCERZ_CC_NS`.
    Ns = 9,
    /// C `OCERZ_CC_P`.
    P = 10,
    /// C `OCERZ_CC_NP`.
    Np = 11,
    /// C `OCERZ_CC_L`.
    L = 12,
    /// C `OCERZ_CC_GE`.
    Ge = 13,
    /// C `OCERZ_CC_LE`.
    Le = 14,
    /// C `OCERZ_CC_G`.
    G = 15,
}

impl Cc {
    /// The variant whose C value is `raw`, if any.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::O),
            1 => Some(Self::No),
            2 => Some(Self::B),
            3 => Some(Self::Ae),
            4 => Some(Self::E),
            5 => Some(Self::Ne),
            6 => Some(Self::Be),
            7 => Some(Self::A),
            8 => Some(Self::S),
            9 => Some(Self::Ns),
            10 => Some(Self::P),
            11 => Some(Self::Np),
            12 => Some(Self::L),
            13 => Some(Self::Ge),
            14 => Some(Self::Le),
            15 => Some(Self::G),
            _ => None,
        }
    }
}

/// C `enum OcerzOp`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// C `OCERZ_OP_INVALID`.
    Invalid = 0,
    /// C `OCERZ_OP_MOV`.
    Mov = 1,
    /// C `OCERZ_OP_MOVZX`.
    Movzx = 2,
    /// C `OCERZ_OP_MOVSX`.
    Movsx = 3,
    /// C `OCERZ_OP_MOVSXD`.
    Movsxd = 4,
    /// C `OCERZ_OP_LEA`.
    Lea = 5,
    /// C `OCERZ_OP_XCHG`.
    Xchg = 6,
    /// C `OCERZ_OP_BSWAP`.
    Bswap = 7,
    /// C `OCERZ_OP_PUSH`.
    Push = 8,
    /// C `OCERZ_OP_POP`.
    Pop = 9,
    /// C `OCERZ_OP_PUSHF`.
    Pushf = 10,
    /// C `OCERZ_OP_POPF`.
    Popf = 11,
    /// C `OCERZ_OP_LAHF`.
    Lahf = 12,
    /// C `OCERZ_OP_SAHF`.
    Sahf = 13,
    /// C `OCERZ_OP_CBW`.
    Cbw = 14,
    /// C `OCERZ_OP_CWD`.
    Cwd = 15,
    /// C `OCERZ_OP_CMOVCC`.
    Cmovcc = 16,
    /// C `OCERZ_OP_SETCC`.
    Setcc = 17,
    /// C `OCERZ_OP_ADD`.
    Add = 18,
    /// C `OCERZ_OP_ADC`.
    Adc = 19,
    /// C `OCERZ_OP_SUB`.
    Sub = 20,
    /// C `OCERZ_OP_SBB`.
    Sbb = 21,
    /// C `OCERZ_OP_AND`.
    And = 22,
    /// C `OCERZ_OP_OR`.
    Or = 23,
    /// C `OCERZ_OP_XOR`.
    Xor = 24,
    /// C `OCERZ_OP_CMP`.
    Cmp = 25,
    /// C `OCERZ_OP_TEST`.
    Test = 26,
    /// C `OCERZ_OP_INC`.
    Inc = 27,
    /// C `OCERZ_OP_DEC`.
    Dec = 28,
    /// C `OCERZ_OP_NEG`.
    Neg = 29,
    /// C `OCERZ_OP_NOT`.
    Not = 30,
    /// C `OCERZ_OP_MUL`.
    Mul = 31,
    /// C `OCERZ_OP_IMUL`.
    Imul = 32,
    /// C `OCERZ_OP_DIV`.
    Div = 33,
    /// C `OCERZ_OP_IDIV`.
    Idiv = 34,
    /// C `OCERZ_OP_SHL`.
    Shl = 35,
    /// C `OCERZ_OP_SHR`.
    Shr = 36,
    /// C `OCERZ_OP_SAR`.
    Sar = 37,
    /// C `OCERZ_OP_ROL`.
    Rol = 38,
    /// C `OCERZ_OP_ROR`.
    Ror = 39,
    /// C `OCERZ_OP_RCL`.
    Rcl = 40,
    /// C `OCERZ_OP_RCR`.
    Rcr = 41,
    /// C `OCERZ_OP_SHLD`.
    Shld = 42,
    /// C `OCERZ_OP_SHRD`.
    Shrd = 43,
    /// C `OCERZ_OP_BT`.
    Bt = 44,
    /// C `OCERZ_OP_BTS`.
    Bts = 45,
    /// C `OCERZ_OP_BTR`.
    Btr = 46,
    /// C `OCERZ_OP_BTC`.
    Btc = 47,
    /// C `OCERZ_OP_BSF`.
    Bsf = 48,
    /// C `OCERZ_OP_BSR`.
    Bsr = 49,
    /// C `OCERZ_OP_POPCNT`.
    Popcnt = 50,
    /// C `OCERZ_OP_TZCNT`.
    Tzcnt = 51,
    /// C `OCERZ_OP_LZCNT`.
    Lzcnt = 52,
    /// C `OCERZ_OP_JMP`.
    Jmp = 53,
    /// C `OCERZ_OP_JCC`.
    Jcc = 54,
    /// C `OCERZ_OP_JRCXZ`.
    Jrcxz = 55,
    /// C `OCERZ_OP_LOOP`.
    Loop = 56,
    /// C `OCERZ_OP_LOOPE`.
    Loope = 57,
    /// C `OCERZ_OP_LOOPNE`.
    Loopne = 58,
    /// C `OCERZ_OP_CALL`.
    Call = 59,
    /// C `OCERZ_OP_RET`.
    Ret = 60,
    /// C `OCERZ_OP_IRET`.
    Iret = 61,
    /// C `OCERZ_OP_JMPF`.
    Jmpf = 62,
    /// C `OCERZ_OP_CALLF`.
    Callf = 63,
    /// C `OCERZ_OP_RETF`.
    Retf = 64,
    /// C `OCERZ_OP_MOVSEG`.
    Movseg = 65,
    /// C `OCERZ_OP_LEAVE`.
    Leave = 66,
    /// C `OCERZ_OP_INT3`.
    Int3 = 67,
    /// C `OCERZ_OP_INT`.
    Int = 68,
    /// C `OCERZ_OP_UD2`.
    Ud2 = 69,
    /// C `OCERZ_OP_HLT`.
    Hlt = 70,
    /// C `OCERZ_OP_MOVS`.
    Movs = 71,
    /// C `OCERZ_OP_STOS`.
    Stos = 72,
    /// C `OCERZ_OP_LODS`.
    Lods = 73,
    /// C `OCERZ_OP_SCAS`.
    Scas = 74,
    /// C `OCERZ_OP_CMPS`.
    Cmps = 75,
    /// C `OCERZ_OP_XADD`.
    Xadd = 76,
    /// C `OCERZ_OP_CMPXCHG`.
    Cmpxchg = 77,
    /// C `OCERZ_OP_CMPXCHGXB`.
    Cmpxchgxb = 78,
    /// C `OCERZ_OP_CLC`.
    Clc = 79,
    /// C `OCERZ_OP_STC`.
    Stc = 80,
    /// C `OCERZ_OP_CMC`.
    Cmc = 81,
    /// C `OCERZ_OP_CLD`.
    Cld = 82,
    /// C `OCERZ_OP_STD`.
    Std = 83,
    /// C `OCERZ_OP_SYSCALL`.
    Syscall = 84,
    /// C `OCERZ_OP_CPUID`.
    Cpuid = 85,
    /// C `OCERZ_OP_RDTSC`.
    Rdtsc = 86,
    /// C `OCERZ_OP_RDTSCP`.
    Rdtscp = 87,
    /// C `OCERZ_OP_PAUSE`.
    Pause = 88,
    /// C `OCERZ_OP_NOP`.
    Nop = 89,
    /// C `OCERZ_OP_MFENCE`.
    Mfence = 90,
    /// C `OCERZ_OP_LFENCE`.
    Lfence = 91,
    /// C `OCERZ_OP_SFENCE`.
    Sfence = 92,
    /// C `OCERZ_OP_XGETBV`.
    Xgetbv = 93,
    /// C `OCERZ_OP_SGDT`.
    Sgdt = 94,
    /// C `OCERZ_OP_SIDT`.
    Sidt = 95,
    /// C `OCERZ_OP_FXSAVE`.
    Fxsave = 96,
    /// C `OCERZ_OP_FXRSTOR`.
    Fxrstor = 97,
    /// C `OCERZ_OP_LDMXCSR`.
    Ldmxcsr = 98,
    /// C `OCERZ_OP_STMXCSR`.
    Stmxcsr = 99,
    /// C `OCERZ_OP_PREFETCH`.
    Prefetch = 100,
    /// C `OCERZ_OP_CLFLUSH`.
    Clflush = 101,
    /// C `OCERZ_OP_EMMS`.
    Emms = 102,
    /// C `OCERZ_OP_X87_FIRST`.
    X87First = 103,
    /// C `OCERZ_OP_FLD`.
    Fld = 104,
    /// C `OCERZ_OP_FST`.
    Fst = 105,
    /// C `OCERZ_OP_FSTP`.
    Fstp = 106,
    /// C `OCERZ_OP_FILD`.
    Fild = 107,
    /// C `OCERZ_OP_FIST`.
    Fist = 108,
    /// C `OCERZ_OP_FISTP`.
    Fistp = 109,
    /// C `OCERZ_OP_FLDCW`.
    Fldcw = 110,
    /// C `OCERZ_OP_FNSTCW`.
    Fnstcw = 111,
    /// C `OCERZ_OP_FNSTSW`.
    Fnstsw = 112,
    /// C `OCERZ_OP_FNSTENV`.
    Fnstenv = 113,
    /// C `OCERZ_OP_FLDENV`.
    Fldenv = 114,
    /// C `OCERZ_OP_FXCH`.
    Fxch = 115,
    /// C `OCERZ_OP_FCHS`.
    Fchs = 116,
    /// C `OCERZ_OP_FABS`.
    Fabs = 117,
    /// C `OCERZ_OP_FADD`.
    Fadd = 118,
    /// C `OCERZ_OP_FADDP`.
    Faddp = 119,
    /// C `OCERZ_OP_FIADD`.
    Fiadd = 120,
    /// C `OCERZ_OP_FSUB`.
    Fsub = 121,
    /// C `OCERZ_OP_FSUBR`.
    Fsubr = 122,
    /// C `OCERZ_OP_FSUBP`.
    Fsubp = 123,
    /// C `OCERZ_OP_FSUBRP`.
    Fsubrp = 124,
    /// C `OCERZ_OP_FISUB`.
    Fisub = 125,
    /// C `OCERZ_OP_FISUBR`.
    Fisubr = 126,
    /// C `OCERZ_OP_FMUL`.
    Fmul = 127,
    /// C `OCERZ_OP_FMULP`.
    Fmulp = 128,
    /// C `OCERZ_OP_FIMUL`.
    Fimul = 129,
    /// C `OCERZ_OP_FDIV`.
    Fdiv = 130,
    /// C `OCERZ_OP_FDIVR`.
    Fdivr = 131,
    /// C `OCERZ_OP_FDIVP`.
    Fdivp = 132,
    /// C `OCERZ_OP_FDIVRP`.
    Fdivrp = 133,
    /// C `OCERZ_OP_FIDIV`.
    Fidiv = 134,
    /// C `OCERZ_OP_FIDIVR`.
    Fidivr = 135,
    /// C `OCERZ_OP_FCOM`.
    Fcom = 136,
    /// C `OCERZ_OP_FCOMP`.
    Fcomp = 137,
    /// C `OCERZ_OP_FCOMPP`.
    Fcompp = 138,
    /// C `OCERZ_OP_FCOMI`.
    Fcomi = 139,
    /// C `OCERZ_OP_FCOMIP`.
    Fcomip = 140,
    /// C `OCERZ_OP_FUCOM`.
    Fucom = 141,
    /// C `OCERZ_OP_FUCOMP`.
    Fucomp = 142,
    /// C `OCERZ_OP_FUCOMPP`.
    Fucompp = 143,
    /// C `OCERZ_OP_FUCOMI`.
    Fucomi = 144,
    /// C `OCERZ_OP_FUCOMIP`.
    Fucomip = 145,
    /// C `OCERZ_OP_FCMOVCC`.
    Fcmovcc = 146,
    /// C `OCERZ_OP_FTST`.
    Ftst = 147,
    /// C `OCERZ_OP_FLDZ`.
    Fldz = 148,
    /// C `OCERZ_OP_FLD1`.
    Fld1 = 149,
    /// C `OCERZ_OP_FLDPI`.
    Fldpi = 150,
    /// C `OCERZ_OP_FLDL2E`.
    Fldl2E = 151,
    /// C `OCERZ_OP_FLDL2T`.
    Fldl2T = 152,
    /// C `OCERZ_OP_FLDLG2`.
    Fldlg2 = 153,
    /// C `OCERZ_OP_FLDLN2`.
    Fldln2 = 154,
    /// C `OCERZ_OP_FSQRT`.
    Fsqrt = 155,
    /// C `OCERZ_OP_FRNDINT`.
    Frndint = 156,
    /// C `OCERZ_OP_F2XM1`.
    F2Xm1 = 157,
    /// C `OCERZ_OP_FYL2X`.
    Fyl2X = 158,
    /// C `OCERZ_OP_FPTAN`.
    Fptan = 159,
    /// C `OCERZ_OP_FPATAN`.
    Fpatan = 160,
    /// C `OCERZ_OP_FPREM`.
    Fprem = 161,
    /// C `OCERZ_OP_FPREM1`.
    Fprem1 = 162,
    /// C `OCERZ_OP_FSCALE`.
    Fscale = 163,
    /// C `OCERZ_OP_FSIN`.
    Fsin = 164,
    /// C `OCERZ_OP_FCOS`.
    Fcos = 165,
    /// C `OCERZ_OP_FSINCOS`.
    Fsincos = 166,
    /// C `OCERZ_OP_FNINIT`.
    Fninit = 167,
    /// C `OCERZ_OP_FNCLEX`.
    Fnclex = 168,
    /// C `OCERZ_OP_FFREE`.
    Ffree = 169,
    /// C `OCERZ_OP_FINCSTP`.
    Fincstp = 170,
    /// C `OCERZ_OP_FDECSTP`.
    Fdecstp = 171,
    /// C `OCERZ_OP_FWAIT`.
    Fwait = 172,
    /// C `OCERZ_OP_FICOM`.
    Ficom = 173,
    /// C `OCERZ_OP_FICOMP`.
    Ficomp = 174,
    /// C `OCERZ_OP_FISTTP`.
    Fisttp = 175,
    /// C `OCERZ_OP_FBLD`.
    Fbld = 176,
    /// C `OCERZ_OP_FBSTP`.
    Fbstp = 177,
    /// C `OCERZ_OP_FXAM`.
    Fxam = 178,
    /// C `OCERZ_OP_FXTRACT`.
    Fxtract = 179,
    /// C `OCERZ_OP_FYL2XP1`.
    Fyl2Xp1 = 180,
    /// C `OCERZ_OP_FNSAVE`.
    Fnsave = 181,
    /// C `OCERZ_OP_FRSTOR`.
    Frstor = 182,
    /// C `OCERZ_OP_FFREEP`.
    Ffreep = 183,
    /// C `OCERZ_OP_SSE_FIRST`.
    SseFirst = 184,
    /// C `OCERZ_OP_MOVUPS`.
    Movups = 185,
    /// C `OCERZ_OP_MOVAPS`.
    Movaps = 186,
    /// C `OCERZ_OP_MOVDQA`.
    Movdqa = 187,
    /// C `OCERZ_OP_MOVDQU`.
    Movdqu = 188,
    /// C `OCERZ_OP_MOVSS`.
    Movss = 189,
    /// C `OCERZ_OP_MOVSDX`.
    Movsdx = 190,
    /// C `OCERZ_OP_MOVD`.
    Movd = 191,
    /// C `OCERZ_OP_MOVQX`.
    Movqx = 192,
    /// C `OCERZ_OP_MOVLPS`.
    Movlps = 193,
    /// C `OCERZ_OP_MOVHPS`.
    Movhps = 194,
    /// C `OCERZ_OP_MOVLHPS`.
    Movlhps = 195,
    /// C `OCERZ_OP_MOVHLPS`.
    Movhlps = 196,
    /// C `OCERZ_OP_MOVMSKPS`.
    Movmskps = 197,
    /// C `OCERZ_OP_MOVMSKPD`.
    Movmskpd = 198,
    /// C `OCERZ_OP_PMOVMSKB`.
    Pmovmskb = 199,
    /// C `OCERZ_OP_MOVSHDUP`.
    Movshdup = 200,
    /// C `OCERZ_OP_MOVSLDUP`.
    Movsldup = 201,
    /// C `OCERZ_OP_MOVDDUP`.
    Movddup = 202,
    /// C `OCERZ_OP_MOVNTI`.
    Movnti = 203,
    /// C `OCERZ_OP_ADDPS`.
    Addps = 204,
    /// C `OCERZ_OP_ADDPD`.
    Addpd = 205,
    /// C `OCERZ_OP_ADDSS`.
    Addss = 206,
    /// C `OCERZ_OP_ADDSD`.
    Addsd = 207,
    /// C `OCERZ_OP_SUBPS`.
    Subps = 208,
    /// C `OCERZ_OP_SUBPD`.
    Subpd = 209,
    /// C `OCERZ_OP_SUBSS`.
    Subss = 210,
    /// C `OCERZ_OP_SUBSD`.
    Subsd = 211,
    /// C `OCERZ_OP_MULPS`.
    Mulps = 212,
    /// C `OCERZ_OP_MULPD`.
    Mulpd = 213,
    /// C `OCERZ_OP_MULSS`.
    Mulss = 214,
    /// C `OCERZ_OP_MULSD`.
    Mulsd = 215,
    /// C `OCERZ_OP_DIVPS`.
    Divps = 216,
    /// C `OCERZ_OP_DIVPD`.
    Divpd = 217,
    /// C `OCERZ_OP_DIVSS`.
    Divss = 218,
    /// C `OCERZ_OP_DIVSD`.
    Divsd = 219,
    /// C `OCERZ_OP_MINPS`.
    Minps = 220,
    /// C `OCERZ_OP_MINPD`.
    Minpd = 221,
    /// C `OCERZ_OP_MINSS`.
    Minss = 222,
    /// C `OCERZ_OP_MINSD`.
    Minsd = 223,
    /// C `OCERZ_OP_MAXPS`.
    Maxps = 224,
    /// C `OCERZ_OP_MAXPD`.
    Maxpd = 225,
    /// C `OCERZ_OP_MAXSS`.
    Maxss = 226,
    /// C `OCERZ_OP_MAXSD`.
    Maxsd = 227,
    /// C `OCERZ_OP_SQRTPS`.
    Sqrtps = 228,
    /// C `OCERZ_OP_SQRTPD`.
    Sqrtpd = 229,
    /// C `OCERZ_OP_SQRTSS`.
    Sqrtss = 230,
    /// C `OCERZ_OP_SQRTSD`.
    Sqrtsd = 231,
    /// C `OCERZ_OP_HADDPS`.
    Haddps = 232,
    /// C `OCERZ_OP_HADDPD`.
    Haddpd = 233,
    /// C `OCERZ_OP_HSUBPS`.
    Hsubps = 234,
    /// C `OCERZ_OP_HSUBPD`.
    Hsubpd = 235,
    /// C `OCERZ_OP_ADDSUBPS`.
    Addsubps = 236,
    /// C `OCERZ_OP_ADDSUBPD`.
    Addsubpd = 237,
    /// C `OCERZ_OP_RSQRTPS`.
    Rsqrtps = 238,
    /// C `OCERZ_OP_RSQRTSS`.
    Rsqrtss = 239,
    /// C `OCERZ_OP_RCPPS`.
    Rcpps = 240,
    /// C `OCERZ_OP_RCPSS`.
    Rcpss = 241,
    /// C `OCERZ_OP_ANDPS`.
    Andps = 242,
    /// C `OCERZ_OP_ANDNPS`.
    Andnps = 243,
    /// C `OCERZ_OP_ORPS`.
    Orps = 244,
    /// C `OCERZ_OP_XORPS`.
    Xorps = 245,
    /// C `OCERZ_OP_PAND`.
    Pand = 246,
    /// C `OCERZ_OP_PANDN`.
    Pandn = 247,
    /// C `OCERZ_OP_POR`.
    Por = 248,
    /// C `OCERZ_OP_PXOR`.
    Pxor = 249,
    /// C `OCERZ_OP_CMPPS`.
    Cmpps = 250,
    /// C `OCERZ_OP_CMPPD`.
    Cmppd = 251,
    /// C `OCERZ_OP_CMPSS`.
    Cmpss = 252,
    /// C `OCERZ_OP_CMPSDX`.
    Cmpsdx = 253,
    /// C `OCERZ_OP_COMISS`.
    Comiss = 254,
    /// C `OCERZ_OP_COMISD`.
    Comisd = 255,
    /// C `OCERZ_OP_UCOMISS`.
    Ucomiss = 256,
    /// C `OCERZ_OP_UCOMISD`.
    Ucomisd = 257,
    /// C `OCERZ_OP_PCMPEQB`.
    Pcmpeqb = 258,
    /// C `OCERZ_OP_PCMPEQW`.
    Pcmpeqw = 259,
    /// C `OCERZ_OP_PCMPEQD`.
    Pcmpeqd = 260,
    /// C `OCERZ_OP_PCMPEQQ`.
    Pcmpeqq = 261,
    /// C `OCERZ_OP_PCMPGTB`.
    Pcmpgtb = 262,
    /// C `OCERZ_OP_PCMPGTW`.
    Pcmpgtw = 263,
    /// C `OCERZ_OP_PCMPGTD`.
    Pcmpgtd = 264,
    /// C `OCERZ_OP_PCMPGTQ`.
    Pcmpgtq = 265,
    /// C `OCERZ_OP_CVTSI2SS`.
    Cvtsi2Ss = 266,
    /// C `OCERZ_OP_CVTSI2SD`.
    Cvtsi2Sd = 267,
    /// C `OCERZ_OP_CVTSS2SI`.
    Cvtss2Si = 268,
    /// C `OCERZ_OP_CVTSD2SI`.
    Cvtsd2Si = 269,
    /// C `OCERZ_OP_CVTTSS2SI`.
    Cvttss2Si = 270,
    /// C `OCERZ_OP_CVTTSD2SI`.
    Cvttsd2Si = 271,
    /// C `OCERZ_OP_CVTSS2SD`.
    Cvtss2Sd = 272,
    /// C `OCERZ_OP_CVTSD2SS`.
    Cvtsd2Ss = 273,
    /// C `OCERZ_OP_CVTPS2PD`.
    Cvtps2Pd = 274,
    /// C `OCERZ_OP_CVTPD2PS`.
    Cvtpd2Ps = 275,
    /// C `OCERZ_OP_CVTDQ2PS`.
    Cvtdq2Ps = 276,
    /// C `OCERZ_OP_CVTPS2DQ`.
    Cvtps2Dq = 277,
    /// C `OCERZ_OP_CVTTPS2DQ`.
    Cvttps2Dq = 278,
    /// C `OCERZ_OP_CVTDQ2PD`.
    Cvtdq2Pd = 279,
    /// C `OCERZ_OP_CVTPD2DQ`.
    Cvtpd2Dq = 280,
    /// C `OCERZ_OP_CVTTPD2DQ`.
    Cvttpd2Dq = 281,
    /// C `OCERZ_OP_PADDB`.
    Paddb = 282,
    /// C `OCERZ_OP_PADDW`.
    Paddw = 283,
    /// C `OCERZ_OP_PADDD`.
    Paddd = 284,
    /// C `OCERZ_OP_PADDQ`.
    Paddq = 285,
    /// C `OCERZ_OP_PSUBB`.
    Psubb = 286,
    /// C `OCERZ_OP_PSUBW`.
    Psubw = 287,
    /// C `OCERZ_OP_PSUBD`.
    Psubd = 288,
    /// C `OCERZ_OP_PSUBQ`.
    Psubq = 289,
    /// C `OCERZ_OP_PADDSB`.
    Paddsb = 290,
    /// C `OCERZ_OP_PADDSW`.
    Paddsw = 291,
    /// C `OCERZ_OP_PADDUSB`.
    Paddusb = 292,
    /// C `OCERZ_OP_PADDUSW`.
    Paddusw = 293,
    /// C `OCERZ_OP_PSUBSB`.
    Psubsb = 294,
    /// C `OCERZ_OP_PSUBSW`.
    Psubsw = 295,
    /// C `OCERZ_OP_PSUBUSB`.
    Psubusb = 296,
    /// C `OCERZ_OP_PSUBUSW`.
    Psubusw = 297,
    /// C `OCERZ_OP_PMULLW`.
    Pmullw = 298,
    /// C `OCERZ_OP_PMULLD`.
    Pmulld = 299,
    /// C `OCERZ_OP_PMULHW`.
    Pmulhw = 300,
    /// C `OCERZ_OP_PMULHUW`.
    Pmulhuw = 301,
    /// C `OCERZ_OP_PMULUDQ`.
    Pmuludq = 302,
    /// C `OCERZ_OP_PMADDWD`.
    Pmaddwd = 303,
    /// C `OCERZ_OP_PAVGB`.
    Pavgb = 304,
    /// C `OCERZ_OP_PAVGW`.
    Pavgw = 305,
    /// C `OCERZ_OP_PMAXUB`.
    Pmaxub = 306,
    /// C `OCERZ_OP_PMAXSW`.
    Pmaxsw = 307,
    /// C `OCERZ_OP_PMINUB`.
    Pminub = 308,
    /// C `OCERZ_OP_PMINSW`.
    Pminsw = 309,
    /// C `OCERZ_OP_PMAXSB`.
    Pmaxsb = 310,
    /// C `OCERZ_OP_PMAXSD`.
    Pmaxsd = 311,
    /// C `OCERZ_OP_PMAXUW`.
    Pmaxuw = 312,
    /// C `OCERZ_OP_PMAXUD`.
    Pmaxud = 313,
    /// C `OCERZ_OP_PMINSB`.
    Pminsb = 314,
    /// C `OCERZ_OP_PMINSD`.
    Pminsd = 315,
    /// C `OCERZ_OP_PMINUW`.
    Pminuw = 316,
    /// C `OCERZ_OP_PMINUD`.
    Pminud = 317,
    /// C `OCERZ_OP_PSADBW`.
    Psadbw = 318,
    /// C `OCERZ_OP_PABSB`.
    Pabsb = 319,
    /// C `OCERZ_OP_PABSW`.
    Pabsw = 320,
    /// C `OCERZ_OP_PABSD`.
    Pabsd = 321,
    /// C `OCERZ_OP_PACKSSWB`.
    Packsswb = 322,
    /// C `OCERZ_OP_PACKSSDW`.
    Packssdw = 323,
    /// C `OCERZ_OP_PACKUSWB`.
    Packuswb = 324,
    /// C `OCERZ_OP_PACKUSDW`.
    Packusdw = 325,
    /// C `OCERZ_OP_PUNPCKLBW`.
    Punpcklbw = 326,
    /// C `OCERZ_OP_PUNPCKLWD`.
    Punpcklwd = 327,
    /// C `OCERZ_OP_PUNPCKLDQ`.
    Punpckldq = 328,
    /// C `OCERZ_OP_PUNPCKLQDQ`.
    Punpcklqdq = 329,
    /// C `OCERZ_OP_PUNPCKHBW`.
    Punpckhbw = 330,
    /// C `OCERZ_OP_PUNPCKHWD`.
    Punpckhwd = 331,
    /// C `OCERZ_OP_PUNPCKHDQ`.
    Punpckhdq = 332,
    /// C `OCERZ_OP_PUNPCKHQDQ`.
    Punpckhqdq = 333,
    /// C `OCERZ_OP_PSHUFD`.
    Pshufd = 334,
    /// C `OCERZ_OP_PSHUFLW`.
    Pshuflw = 335,
    /// C `OCERZ_OP_PSHUFHW`.
    Pshufhw = 336,
    /// C `OCERZ_OP_PSHUFB`.
    Pshufb = 337,
    /// C `OCERZ_OP_PHADDW`.
    Phaddw = 338,
    /// C `OCERZ_OP_PHADDD`.
    Phaddd = 339,
    /// C `OCERZ_OP_PHADDSW`.
    Phaddsw = 340,
    /// C `OCERZ_OP_PHSUBW`.
    Phsubw = 341,
    /// C `OCERZ_OP_PHSUBD`.
    Phsubd = 342,
    /// C `OCERZ_OP_PHSUBSW`.
    Phsubsw = 343,
    /// C `OCERZ_OP_PSIGNB`.
    Psignb = 344,
    /// C `OCERZ_OP_PSIGNW`.
    Psignw = 345,
    /// C `OCERZ_OP_PSIGND`.
    Psignd = 346,
    /// C `OCERZ_OP_PMADDUBSW`.
    Pmaddubsw = 347,
    /// C `OCERZ_OP_PMULHRSW`.
    Pmulhrsw = 348,
    /// C `OCERZ_OP_PALIGNR`.
    Palignr = 349,
    /// C `OCERZ_OP_SHUFPS`.
    Shufps = 350,
    /// C `OCERZ_OP_SHUFPD`.
    Shufpd = 351,
    /// C `OCERZ_OP_UNPCKLPS`.
    Unpcklps = 352,
    /// C `OCERZ_OP_UNPCKHPS`.
    Unpckhps = 353,
    /// C `OCERZ_OP_UNPCKLPD`.
    Unpcklpd = 354,
    /// C `OCERZ_OP_UNPCKHPD`.
    Unpckhpd = 355,
    /// C `OCERZ_OP_PSLLW`.
    Psllw = 356,
    /// C `OCERZ_OP_PSLLD`.
    Pslld = 357,
    /// C `OCERZ_OP_PSLLQ`.
    Psllq = 358,
    /// C `OCERZ_OP_PSRLW`.
    Psrlw = 359,
    /// C `OCERZ_OP_PSRLD`.
    Psrld = 360,
    /// C `OCERZ_OP_PSRLQ`.
    Psrlq = 361,
    /// C `OCERZ_OP_PSRAW`.
    Psraw = 362,
    /// C `OCERZ_OP_PSRAD`.
    Psrad = 363,
    /// C `OCERZ_OP_PSLLDQ`.
    Pslldq = 364,
    /// C `OCERZ_OP_PSRLDQ`.
    Psrldq = 365,
    /// C `OCERZ_OP_PEXTRB`.
    Pextrb = 366,
    /// C `OCERZ_OP_PEXTRW`.
    Pextrw = 367,
    /// C `OCERZ_OP_PEXTRD`.
    Pextrd = 368,
    /// C `OCERZ_OP_PEXTRQ`.
    Pextrq = 369,
    /// C `OCERZ_OP_PINSRB`.
    Pinsrb = 370,
    /// C `OCERZ_OP_PINSRW`.
    Pinsrw = 371,
    /// C `OCERZ_OP_PINSRD`.
    Pinsrd = 372,
    /// C `OCERZ_OP_PINSRQ`.
    Pinsrq = 373,
    /// C `OCERZ_OP_EXTRACTPS`.
    Extractps = 374,
    /// C `OCERZ_OP_INSERTPS`.
    Insertps = 375,
    /// C `OCERZ_OP_PTEST`.
    Ptest = 376,
    /// C `OCERZ_OP_PMOVZXBW`.
    Pmovzxbw = 377,
    /// C `OCERZ_OP_PMOVZXBD`.
    Pmovzxbd = 378,
    /// C `OCERZ_OP_PMOVZXBQ`.
    Pmovzxbq = 379,
    /// C `OCERZ_OP_PMOVZXWD`.
    Pmovzxwd = 380,
    /// C `OCERZ_OP_PMOVZXWQ`.
    Pmovzxwq = 381,
    /// C `OCERZ_OP_PMOVZXDQ`.
    Pmovzxdq = 382,
    /// C `OCERZ_OP_PMOVSXBW`.
    Pmovsxbw = 383,
    /// C `OCERZ_OP_PMOVSXBD`.
    Pmovsxbd = 384,
    /// C `OCERZ_OP_PMOVSXBQ`.
    Pmovsxbq = 385,
    /// C `OCERZ_OP_PMOVSXWD`.
    Pmovsxwd = 386,
    /// C `OCERZ_OP_PMOVSXWQ`.
    Pmovsxwq = 387,
    /// C `OCERZ_OP_PMOVSXDQ`.
    Pmovsxdq = 388,
    /// C `OCERZ_OP_ROUNDPS`.
    Roundps = 389,
    /// C `OCERZ_OP_ROUNDPD`.
    Roundpd = 390,
    /// C `OCERZ_OP_ROUNDSS`.
    Roundss = 391,
    /// C `OCERZ_OP_ROUNDSD`.
    Roundsd = 392,
    /// C `OCERZ_OP_PBLENDW`.
    Pblendw = 393,
    /// C `OCERZ_OP_BLENDPS`.
    Blendps = 394,
    /// C `OCERZ_OP_BLENDPD`.
    Blendpd = 395,
    /// C `OCERZ_OP_BLENDVPS`.
    Blendvps = 396,
    /// C `OCERZ_OP_BLENDVPD`.
    Blendvpd = 397,
    /// C `OCERZ_OP_PBLENDVB`.
    Pblendvb = 398,
    /// C `OCERZ_OP_AESENC`.
    Aesenc = 399,
    /// C `OCERZ_OP_AESENCLAST`.
    Aesenclast = 400,
    /// C `OCERZ_OP_AESDEC`.
    Aesdec = 401,
    /// C `OCERZ_OP_AESDECLAST`.
    Aesdeclast = 402,
    /// C `OCERZ_OP_AESIMC`.
    Aesimc = 403,
    /// C `OCERZ_OP_AESKEYGENASSIST`.
    Aeskeygenassist = 404,
    /// C `OCERZ_OP_PCLMULQDQ`.
    Pclmulqdq = 405,
    /// C `OCERZ_OP_PUSHA`.
    Pusha = 406,
    /// C `OCERZ_OP_POPA`.
    Popa = 407,
    /// C `OCERZ_OP_PUSHSEG`.
    Pushseg = 408,
    /// C `OCERZ_OP_POPSEG`.
    Popseg = 409,
    /// C `OCERZ_OP_DAA`.
    Daa = 410,
    /// C `OCERZ_OP_DAS`.
    Das = 411,
    /// C `OCERZ_OP_AAA`.
    Aaa = 412,
    /// C `OCERZ_OP_AAS`.
    Aas = 413,
    /// C `OCERZ_OP_AAM`.
    Aam = 414,
    /// C `OCERZ_OP_AAD`.
    Aad = 415,
    /// C `OCERZ_OP_BOUND`.
    Bound = 416,
    /// C `OCERZ_OP_LES`.
    Les = 417,
    /// C `OCERZ_OP_LDS`.
    Lds = 418,
    /// C `OCERZ_OP_INTO`.
    Into = 419,
    /// C `OCERZ_OP_SALC`.
    Salc = 420,
    /// C `OCERZ_OP_PMULDQ`.
    Pmuldq = 421,
    /// C `OCERZ_OP_MPSADBW`.
    Mpsadbw = 422,
    /// C `OCERZ_OP_PHMINPOSUW`.
    Phminposuw = 423,
    /// C `OCERZ_OP_DPPS`.
    Dpps = 424,
    /// C `OCERZ_OP_DPPD`.
    Dppd = 425,
    /// C `OCERZ_OP_CRC32`.
    Crc32 = 426,
    /// C `OCERZ_OP_PCMPESTRM`.
    Pcmpestrm = 427,
    /// C `OCERZ_OP_PCMPESTRI`.
    Pcmpestri = 428,
    /// C `OCERZ_OP_PCMPISTRM`.
    Pcmpistrm = 429,
    /// C `OCERZ_OP_PCMPISTRI`.
    Pcmpistri = 430,
    /// C `OCERZ_OP_MOVFROMSEG`.
    Movfromseg = 431,
    /// C `OCERZ_OP_VBROADCASTSS`.
    Vbroadcastss = 432,
    /// C `OCERZ_OP_VBROADCASTSD`.
    Vbroadcastsd = 433,
    /// C `OCERZ_OP_VBROADCASTF128`.
    Vbroadcastf128 = 434,
    /// C `OCERZ_OP_VPERMILPS`.
    Vpermilps = 435,
    /// C `OCERZ_OP_VPERMILPD`.
    Vpermilpd = 436,
    /// C `OCERZ_OP_VTESTPS`.
    Vtestps = 437,
    /// C `OCERZ_OP_VTESTPD`.
    Vtestpd = 438,
    /// C `OCERZ_OP_VCVTPH2PS`.
    Vcvtph2Ps = 439,
    /// C `OCERZ_OP_VCVTPS2PH`.
    Vcvtps2Ph = 440,
    /// C `OCERZ_OP_VINSERTF128`.
    Vinsertf128 = 441,
    /// C `OCERZ_OP_VEXTRACTF128`.
    Vextractf128 = 442,
    /// C `OCERZ_OP_VPERM2F128`.
    Vperm2F128 = 443,
    /// C `OCERZ_OP_VZEROUPPER`.
    Vzeroupper = 444,
    /// C `OCERZ_OP_VZEROALL`.
    Vzeroall = 445,
    /// C `OCERZ_OP_CVTPI2PS`.
    Cvtpi2Ps = 446,
    /// C `OCERZ_OP_CVTPI2PD`.
    Cvtpi2Pd = 447,
    /// C `OCERZ_OP_CVTPS2PI`.
    Cvtps2Pi = 448,
    /// C `OCERZ_OP_CVTTPS2PI`.
    Cvttps2Pi = 449,
    /// C `OCERZ_OP_CVTPD2PI`.
    Cvtpd2Pi = 450,
    /// C `OCERZ_OP_CVTTPD2PI`.
    Cvttpd2Pi = 451,
    /// C `OCERZ_OP_VPBROADCASTB`.
    Vpbroadcastb = 452,
    /// C `OCERZ_OP_VPBROADCASTW`.
    Vpbroadcastw = 453,
    /// C `OCERZ_OP_VPBROADCASTD`.
    Vpbroadcastd = 454,
    /// C `OCERZ_OP_VPBROADCASTQ`.
    Vpbroadcastq = 455,
    /// C `OCERZ_OP_VBROADCASTI128`.
    Vbroadcasti128 = 456,
    /// C `OCERZ_OP_VINSERTI128`.
    Vinserti128 = 457,
    /// C `OCERZ_OP_VEXTRACTI128`.
    Vextracti128 = 458,
    /// C `OCERZ_OP_VPERM2I128`.
    Vperm2I128 = 459,
    /// C `OCERZ_OP_VPBLENDD`.
    Vpblendd = 460,
    /// C `OCERZ_OP_VPERMD`.
    Vpermd = 461,
    /// C `OCERZ_OP_VPERMPS`.
    Vpermps = 462,
    /// C `OCERZ_OP_VPERMQ`.
    Vpermq = 463,
    /// C `OCERZ_OP_VPERMPD`.
    Vpermpd = 464,
    /// C `OCERZ_OP_VPSLLVD`.
    Vpsllvd = 465,
    /// C `OCERZ_OP_VPSLLVQ`.
    Vpsllvq = 466,
    /// C `OCERZ_OP_VPSRLVD`.
    Vpsrlvd = 467,
    /// C `OCERZ_OP_VPSRLVQ`.
    Vpsrlvq = 468,
    /// C `OCERZ_OP_VPSRAVD`.
    Vpsravd = 469,
    /// C `OCERZ_OP_VPMASKMOVD`.
    Vpmaskmovd = 470,
    /// C `OCERZ_OP_VPMASKMOVQ`.
    Vpmaskmovq = 471,
    /// C `OCERZ_OP_VMASKMOVPS`.
    Vmaskmovps = 472,
    /// C `OCERZ_OP_VMASKMOVPD`.
    Vmaskmovpd = 473,
    /// C `OCERZ_OP_VPGATHERDD`.
    Vpgatherdd = 474,
    /// C `OCERZ_OP_VPGATHERDQ`.
    Vpgatherdq = 475,
    /// C `OCERZ_OP_VPGATHERQD`.
    Vpgatherqd = 476,
    /// C `OCERZ_OP_VPGATHERQQ`.
    Vpgatherqq = 477,
    /// C `OCERZ_OP_VGATHERDPS`.
    Vgatherdps = 478,
    /// C `OCERZ_OP_VGATHERDPD`.
    Vgatherdpd = 479,
    /// C `OCERZ_OP_VGATHERQPS`.
    Vgatherqps = 480,
    /// C `OCERZ_OP_VGATHERQPD`.
    Vgatherqpd = 481,
    /// C `OCERZ_OP_VFMA_FIRST`.
    VfmaFirst = 482,
    /// C `OCERZ_OP_VFMA_LAST`.
    VfmaLast = 541,
    /// C `OCERZ_OP_ANDN`.
    Andn = 542,
    /// C `OCERZ_OP_BLSR`.
    Blsr = 543,
    /// C `OCERZ_OP_BLSMSK`.
    Blsmsk = 544,
    /// C `OCERZ_OP_BLSI`.
    Blsi = 545,
    /// C `OCERZ_OP_BZHI`.
    Bzhi = 546,
    /// C `OCERZ_OP_BEXTR`.
    Bextr = 547,
    /// C `OCERZ_OP_PDEP`.
    Pdep = 548,
    /// C `OCERZ_OP_PEXT`.
    Pext = 549,
    /// C `OCERZ_OP_MULX`.
    Mulx = 550,
    /// C `OCERZ_OP_RORX`.
    Rorx = 551,
    /// C `OCERZ_OP_SARX`.
    Sarx = 552,
    /// C `OCERZ_OP_SHLX`.
    Shlx = 553,
    /// C `OCERZ_OP_SHRX`.
    Shrx = 554,
    /// C `OCERZ_OP_MOVBE`.
    Movbe = 555,
    /// C `OCERZ_OP_XSAVE`.
    Xsave = 556,
    /// C `OCERZ_OP_XRSTOR`.
    Xrstor = 557,
    /// C `OCERZ_OP_RDRAND`.
    Rdrand = 558,
    /// C `OCERZ_OP_SYSENTER`.
    Sysenter = 559,
    /// C `OCERZ_OP_COUNT`.
    Count = 560,
}

impl Op {
    /// The variant whose C value is `raw`, if any.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Invalid),
            1 => Some(Self::Mov),
            2 => Some(Self::Movzx),
            3 => Some(Self::Movsx),
            4 => Some(Self::Movsxd),
            5 => Some(Self::Lea),
            6 => Some(Self::Xchg),
            7 => Some(Self::Bswap),
            8 => Some(Self::Push),
            9 => Some(Self::Pop),
            10 => Some(Self::Pushf),
            11 => Some(Self::Popf),
            12 => Some(Self::Lahf),
            13 => Some(Self::Sahf),
            14 => Some(Self::Cbw),
            15 => Some(Self::Cwd),
            16 => Some(Self::Cmovcc),
            17 => Some(Self::Setcc),
            18 => Some(Self::Add),
            19 => Some(Self::Adc),
            20 => Some(Self::Sub),
            21 => Some(Self::Sbb),
            22 => Some(Self::And),
            23 => Some(Self::Or),
            24 => Some(Self::Xor),
            25 => Some(Self::Cmp),
            26 => Some(Self::Test),
            27 => Some(Self::Inc),
            28 => Some(Self::Dec),
            29 => Some(Self::Neg),
            30 => Some(Self::Not),
            31 => Some(Self::Mul),
            32 => Some(Self::Imul),
            33 => Some(Self::Div),
            34 => Some(Self::Idiv),
            35 => Some(Self::Shl),
            36 => Some(Self::Shr),
            37 => Some(Self::Sar),
            38 => Some(Self::Rol),
            39 => Some(Self::Ror),
            40 => Some(Self::Rcl),
            41 => Some(Self::Rcr),
            42 => Some(Self::Shld),
            43 => Some(Self::Shrd),
            44 => Some(Self::Bt),
            45 => Some(Self::Bts),
            46 => Some(Self::Btr),
            47 => Some(Self::Btc),
            48 => Some(Self::Bsf),
            49 => Some(Self::Bsr),
            50 => Some(Self::Popcnt),
            51 => Some(Self::Tzcnt),
            52 => Some(Self::Lzcnt),
            53 => Some(Self::Jmp),
            54 => Some(Self::Jcc),
            55 => Some(Self::Jrcxz),
            56 => Some(Self::Loop),
            57 => Some(Self::Loope),
            58 => Some(Self::Loopne),
            59 => Some(Self::Call),
            60 => Some(Self::Ret),
            61 => Some(Self::Iret),
            62 => Some(Self::Jmpf),
            63 => Some(Self::Callf),
            64 => Some(Self::Retf),
            65 => Some(Self::Movseg),
            66 => Some(Self::Leave),
            67 => Some(Self::Int3),
            68 => Some(Self::Int),
            69 => Some(Self::Ud2),
            70 => Some(Self::Hlt),
            71 => Some(Self::Movs),
            72 => Some(Self::Stos),
            73 => Some(Self::Lods),
            74 => Some(Self::Scas),
            75 => Some(Self::Cmps),
            76 => Some(Self::Xadd),
            77 => Some(Self::Cmpxchg),
            78 => Some(Self::Cmpxchgxb),
            79 => Some(Self::Clc),
            80 => Some(Self::Stc),
            81 => Some(Self::Cmc),
            82 => Some(Self::Cld),
            83 => Some(Self::Std),
            84 => Some(Self::Syscall),
            85 => Some(Self::Cpuid),
            86 => Some(Self::Rdtsc),
            87 => Some(Self::Rdtscp),
            88 => Some(Self::Pause),
            89 => Some(Self::Nop),
            90 => Some(Self::Mfence),
            91 => Some(Self::Lfence),
            92 => Some(Self::Sfence),
            93 => Some(Self::Xgetbv),
            94 => Some(Self::Sgdt),
            95 => Some(Self::Sidt),
            96 => Some(Self::Fxsave),
            97 => Some(Self::Fxrstor),
            98 => Some(Self::Ldmxcsr),
            99 => Some(Self::Stmxcsr),
            100 => Some(Self::Prefetch),
            101 => Some(Self::Clflush),
            102 => Some(Self::Emms),
            103 => Some(Self::X87First),
            104 => Some(Self::Fld),
            105 => Some(Self::Fst),
            106 => Some(Self::Fstp),
            107 => Some(Self::Fild),
            108 => Some(Self::Fist),
            109 => Some(Self::Fistp),
            110 => Some(Self::Fldcw),
            111 => Some(Self::Fnstcw),
            112 => Some(Self::Fnstsw),
            113 => Some(Self::Fnstenv),
            114 => Some(Self::Fldenv),
            115 => Some(Self::Fxch),
            116 => Some(Self::Fchs),
            117 => Some(Self::Fabs),
            118 => Some(Self::Fadd),
            119 => Some(Self::Faddp),
            120 => Some(Self::Fiadd),
            121 => Some(Self::Fsub),
            122 => Some(Self::Fsubr),
            123 => Some(Self::Fsubp),
            124 => Some(Self::Fsubrp),
            125 => Some(Self::Fisub),
            126 => Some(Self::Fisubr),
            127 => Some(Self::Fmul),
            128 => Some(Self::Fmulp),
            129 => Some(Self::Fimul),
            130 => Some(Self::Fdiv),
            131 => Some(Self::Fdivr),
            132 => Some(Self::Fdivp),
            133 => Some(Self::Fdivrp),
            134 => Some(Self::Fidiv),
            135 => Some(Self::Fidivr),
            136 => Some(Self::Fcom),
            137 => Some(Self::Fcomp),
            138 => Some(Self::Fcompp),
            139 => Some(Self::Fcomi),
            140 => Some(Self::Fcomip),
            141 => Some(Self::Fucom),
            142 => Some(Self::Fucomp),
            143 => Some(Self::Fucompp),
            144 => Some(Self::Fucomi),
            145 => Some(Self::Fucomip),
            146 => Some(Self::Fcmovcc),
            147 => Some(Self::Ftst),
            148 => Some(Self::Fldz),
            149 => Some(Self::Fld1),
            150 => Some(Self::Fldpi),
            151 => Some(Self::Fldl2E),
            152 => Some(Self::Fldl2T),
            153 => Some(Self::Fldlg2),
            154 => Some(Self::Fldln2),
            155 => Some(Self::Fsqrt),
            156 => Some(Self::Frndint),
            157 => Some(Self::F2Xm1),
            158 => Some(Self::Fyl2X),
            159 => Some(Self::Fptan),
            160 => Some(Self::Fpatan),
            161 => Some(Self::Fprem),
            162 => Some(Self::Fprem1),
            163 => Some(Self::Fscale),
            164 => Some(Self::Fsin),
            165 => Some(Self::Fcos),
            166 => Some(Self::Fsincos),
            167 => Some(Self::Fninit),
            168 => Some(Self::Fnclex),
            169 => Some(Self::Ffree),
            170 => Some(Self::Fincstp),
            171 => Some(Self::Fdecstp),
            172 => Some(Self::Fwait),
            173 => Some(Self::Ficom),
            174 => Some(Self::Ficomp),
            175 => Some(Self::Fisttp),
            176 => Some(Self::Fbld),
            177 => Some(Self::Fbstp),
            178 => Some(Self::Fxam),
            179 => Some(Self::Fxtract),
            180 => Some(Self::Fyl2Xp1),
            181 => Some(Self::Fnsave),
            182 => Some(Self::Frstor),
            183 => Some(Self::Ffreep),
            184 => Some(Self::SseFirst),
            185 => Some(Self::Movups),
            186 => Some(Self::Movaps),
            187 => Some(Self::Movdqa),
            188 => Some(Self::Movdqu),
            189 => Some(Self::Movss),
            190 => Some(Self::Movsdx),
            191 => Some(Self::Movd),
            192 => Some(Self::Movqx),
            193 => Some(Self::Movlps),
            194 => Some(Self::Movhps),
            195 => Some(Self::Movlhps),
            196 => Some(Self::Movhlps),
            197 => Some(Self::Movmskps),
            198 => Some(Self::Movmskpd),
            199 => Some(Self::Pmovmskb),
            200 => Some(Self::Movshdup),
            201 => Some(Self::Movsldup),
            202 => Some(Self::Movddup),
            203 => Some(Self::Movnti),
            204 => Some(Self::Addps),
            205 => Some(Self::Addpd),
            206 => Some(Self::Addss),
            207 => Some(Self::Addsd),
            208 => Some(Self::Subps),
            209 => Some(Self::Subpd),
            210 => Some(Self::Subss),
            211 => Some(Self::Subsd),
            212 => Some(Self::Mulps),
            213 => Some(Self::Mulpd),
            214 => Some(Self::Mulss),
            215 => Some(Self::Mulsd),
            216 => Some(Self::Divps),
            217 => Some(Self::Divpd),
            218 => Some(Self::Divss),
            219 => Some(Self::Divsd),
            220 => Some(Self::Minps),
            221 => Some(Self::Minpd),
            222 => Some(Self::Minss),
            223 => Some(Self::Minsd),
            224 => Some(Self::Maxps),
            225 => Some(Self::Maxpd),
            226 => Some(Self::Maxss),
            227 => Some(Self::Maxsd),
            228 => Some(Self::Sqrtps),
            229 => Some(Self::Sqrtpd),
            230 => Some(Self::Sqrtss),
            231 => Some(Self::Sqrtsd),
            232 => Some(Self::Haddps),
            233 => Some(Self::Haddpd),
            234 => Some(Self::Hsubps),
            235 => Some(Self::Hsubpd),
            236 => Some(Self::Addsubps),
            237 => Some(Self::Addsubpd),
            238 => Some(Self::Rsqrtps),
            239 => Some(Self::Rsqrtss),
            240 => Some(Self::Rcpps),
            241 => Some(Self::Rcpss),
            242 => Some(Self::Andps),
            243 => Some(Self::Andnps),
            244 => Some(Self::Orps),
            245 => Some(Self::Xorps),
            246 => Some(Self::Pand),
            247 => Some(Self::Pandn),
            248 => Some(Self::Por),
            249 => Some(Self::Pxor),
            250 => Some(Self::Cmpps),
            251 => Some(Self::Cmppd),
            252 => Some(Self::Cmpss),
            253 => Some(Self::Cmpsdx),
            254 => Some(Self::Comiss),
            255 => Some(Self::Comisd),
            256 => Some(Self::Ucomiss),
            257 => Some(Self::Ucomisd),
            258 => Some(Self::Pcmpeqb),
            259 => Some(Self::Pcmpeqw),
            260 => Some(Self::Pcmpeqd),
            261 => Some(Self::Pcmpeqq),
            262 => Some(Self::Pcmpgtb),
            263 => Some(Self::Pcmpgtw),
            264 => Some(Self::Pcmpgtd),
            265 => Some(Self::Pcmpgtq),
            266 => Some(Self::Cvtsi2Ss),
            267 => Some(Self::Cvtsi2Sd),
            268 => Some(Self::Cvtss2Si),
            269 => Some(Self::Cvtsd2Si),
            270 => Some(Self::Cvttss2Si),
            271 => Some(Self::Cvttsd2Si),
            272 => Some(Self::Cvtss2Sd),
            273 => Some(Self::Cvtsd2Ss),
            274 => Some(Self::Cvtps2Pd),
            275 => Some(Self::Cvtpd2Ps),
            276 => Some(Self::Cvtdq2Ps),
            277 => Some(Self::Cvtps2Dq),
            278 => Some(Self::Cvttps2Dq),
            279 => Some(Self::Cvtdq2Pd),
            280 => Some(Self::Cvtpd2Dq),
            281 => Some(Self::Cvttpd2Dq),
            282 => Some(Self::Paddb),
            283 => Some(Self::Paddw),
            284 => Some(Self::Paddd),
            285 => Some(Self::Paddq),
            286 => Some(Self::Psubb),
            287 => Some(Self::Psubw),
            288 => Some(Self::Psubd),
            289 => Some(Self::Psubq),
            290 => Some(Self::Paddsb),
            291 => Some(Self::Paddsw),
            292 => Some(Self::Paddusb),
            293 => Some(Self::Paddusw),
            294 => Some(Self::Psubsb),
            295 => Some(Self::Psubsw),
            296 => Some(Self::Psubusb),
            297 => Some(Self::Psubusw),
            298 => Some(Self::Pmullw),
            299 => Some(Self::Pmulld),
            300 => Some(Self::Pmulhw),
            301 => Some(Self::Pmulhuw),
            302 => Some(Self::Pmuludq),
            303 => Some(Self::Pmaddwd),
            304 => Some(Self::Pavgb),
            305 => Some(Self::Pavgw),
            306 => Some(Self::Pmaxub),
            307 => Some(Self::Pmaxsw),
            308 => Some(Self::Pminub),
            309 => Some(Self::Pminsw),
            310 => Some(Self::Pmaxsb),
            311 => Some(Self::Pmaxsd),
            312 => Some(Self::Pmaxuw),
            313 => Some(Self::Pmaxud),
            314 => Some(Self::Pminsb),
            315 => Some(Self::Pminsd),
            316 => Some(Self::Pminuw),
            317 => Some(Self::Pminud),
            318 => Some(Self::Psadbw),
            319 => Some(Self::Pabsb),
            320 => Some(Self::Pabsw),
            321 => Some(Self::Pabsd),
            322 => Some(Self::Packsswb),
            323 => Some(Self::Packssdw),
            324 => Some(Self::Packuswb),
            325 => Some(Self::Packusdw),
            326 => Some(Self::Punpcklbw),
            327 => Some(Self::Punpcklwd),
            328 => Some(Self::Punpckldq),
            329 => Some(Self::Punpcklqdq),
            330 => Some(Self::Punpckhbw),
            331 => Some(Self::Punpckhwd),
            332 => Some(Self::Punpckhdq),
            333 => Some(Self::Punpckhqdq),
            334 => Some(Self::Pshufd),
            335 => Some(Self::Pshuflw),
            336 => Some(Self::Pshufhw),
            337 => Some(Self::Pshufb),
            338 => Some(Self::Phaddw),
            339 => Some(Self::Phaddd),
            340 => Some(Self::Phaddsw),
            341 => Some(Self::Phsubw),
            342 => Some(Self::Phsubd),
            343 => Some(Self::Phsubsw),
            344 => Some(Self::Psignb),
            345 => Some(Self::Psignw),
            346 => Some(Self::Psignd),
            347 => Some(Self::Pmaddubsw),
            348 => Some(Self::Pmulhrsw),
            349 => Some(Self::Palignr),
            350 => Some(Self::Shufps),
            351 => Some(Self::Shufpd),
            352 => Some(Self::Unpcklps),
            353 => Some(Self::Unpckhps),
            354 => Some(Self::Unpcklpd),
            355 => Some(Self::Unpckhpd),
            356 => Some(Self::Psllw),
            357 => Some(Self::Pslld),
            358 => Some(Self::Psllq),
            359 => Some(Self::Psrlw),
            360 => Some(Self::Psrld),
            361 => Some(Self::Psrlq),
            362 => Some(Self::Psraw),
            363 => Some(Self::Psrad),
            364 => Some(Self::Pslldq),
            365 => Some(Self::Psrldq),
            366 => Some(Self::Pextrb),
            367 => Some(Self::Pextrw),
            368 => Some(Self::Pextrd),
            369 => Some(Self::Pextrq),
            370 => Some(Self::Pinsrb),
            371 => Some(Self::Pinsrw),
            372 => Some(Self::Pinsrd),
            373 => Some(Self::Pinsrq),
            374 => Some(Self::Extractps),
            375 => Some(Self::Insertps),
            376 => Some(Self::Ptest),
            377 => Some(Self::Pmovzxbw),
            378 => Some(Self::Pmovzxbd),
            379 => Some(Self::Pmovzxbq),
            380 => Some(Self::Pmovzxwd),
            381 => Some(Self::Pmovzxwq),
            382 => Some(Self::Pmovzxdq),
            383 => Some(Self::Pmovsxbw),
            384 => Some(Self::Pmovsxbd),
            385 => Some(Self::Pmovsxbq),
            386 => Some(Self::Pmovsxwd),
            387 => Some(Self::Pmovsxwq),
            388 => Some(Self::Pmovsxdq),
            389 => Some(Self::Roundps),
            390 => Some(Self::Roundpd),
            391 => Some(Self::Roundss),
            392 => Some(Self::Roundsd),
            393 => Some(Self::Pblendw),
            394 => Some(Self::Blendps),
            395 => Some(Self::Blendpd),
            396 => Some(Self::Blendvps),
            397 => Some(Self::Blendvpd),
            398 => Some(Self::Pblendvb),
            399 => Some(Self::Aesenc),
            400 => Some(Self::Aesenclast),
            401 => Some(Self::Aesdec),
            402 => Some(Self::Aesdeclast),
            403 => Some(Self::Aesimc),
            404 => Some(Self::Aeskeygenassist),
            405 => Some(Self::Pclmulqdq),
            406 => Some(Self::Pusha),
            407 => Some(Self::Popa),
            408 => Some(Self::Pushseg),
            409 => Some(Self::Popseg),
            410 => Some(Self::Daa),
            411 => Some(Self::Das),
            412 => Some(Self::Aaa),
            413 => Some(Self::Aas),
            414 => Some(Self::Aam),
            415 => Some(Self::Aad),
            416 => Some(Self::Bound),
            417 => Some(Self::Les),
            418 => Some(Self::Lds),
            419 => Some(Self::Into),
            420 => Some(Self::Salc),
            421 => Some(Self::Pmuldq),
            422 => Some(Self::Mpsadbw),
            423 => Some(Self::Phminposuw),
            424 => Some(Self::Dpps),
            425 => Some(Self::Dppd),
            426 => Some(Self::Crc32),
            427 => Some(Self::Pcmpestrm),
            428 => Some(Self::Pcmpestri),
            429 => Some(Self::Pcmpistrm),
            430 => Some(Self::Pcmpistri),
            431 => Some(Self::Movfromseg),
            432 => Some(Self::Vbroadcastss),
            433 => Some(Self::Vbroadcastsd),
            434 => Some(Self::Vbroadcastf128),
            435 => Some(Self::Vpermilps),
            436 => Some(Self::Vpermilpd),
            437 => Some(Self::Vtestps),
            438 => Some(Self::Vtestpd),
            439 => Some(Self::Vcvtph2Ps),
            440 => Some(Self::Vcvtps2Ph),
            441 => Some(Self::Vinsertf128),
            442 => Some(Self::Vextractf128),
            443 => Some(Self::Vperm2F128),
            444 => Some(Self::Vzeroupper),
            445 => Some(Self::Vzeroall),
            446 => Some(Self::Cvtpi2Ps),
            447 => Some(Self::Cvtpi2Pd),
            448 => Some(Self::Cvtps2Pi),
            449 => Some(Self::Cvttps2Pi),
            450 => Some(Self::Cvtpd2Pi),
            451 => Some(Self::Cvttpd2Pi),
            452 => Some(Self::Vpbroadcastb),
            453 => Some(Self::Vpbroadcastw),
            454 => Some(Self::Vpbroadcastd),
            455 => Some(Self::Vpbroadcastq),
            456 => Some(Self::Vbroadcasti128),
            457 => Some(Self::Vinserti128),
            458 => Some(Self::Vextracti128),
            459 => Some(Self::Vperm2I128),
            460 => Some(Self::Vpblendd),
            461 => Some(Self::Vpermd),
            462 => Some(Self::Vpermps),
            463 => Some(Self::Vpermq),
            464 => Some(Self::Vpermpd),
            465 => Some(Self::Vpsllvd),
            466 => Some(Self::Vpsllvq),
            467 => Some(Self::Vpsrlvd),
            468 => Some(Self::Vpsrlvq),
            469 => Some(Self::Vpsravd),
            470 => Some(Self::Vpmaskmovd),
            471 => Some(Self::Vpmaskmovq),
            472 => Some(Self::Vmaskmovps),
            473 => Some(Self::Vmaskmovpd),
            474 => Some(Self::Vpgatherdd),
            475 => Some(Self::Vpgatherdq),
            476 => Some(Self::Vpgatherqd),
            477 => Some(Self::Vpgatherqq),
            478 => Some(Self::Vgatherdps),
            479 => Some(Self::Vgatherdpd),
            480 => Some(Self::Vgatherqps),
            481 => Some(Self::Vgatherqpd),
            482 => Some(Self::VfmaFirst),
            541 => Some(Self::VfmaLast),
            542 => Some(Self::Andn),
            543 => Some(Self::Blsr),
            544 => Some(Self::Blsmsk),
            545 => Some(Self::Blsi),
            546 => Some(Self::Bzhi),
            547 => Some(Self::Bextr),
            548 => Some(Self::Pdep),
            549 => Some(Self::Pext),
            550 => Some(Self::Mulx),
            551 => Some(Self::Rorx),
            552 => Some(Self::Sarx),
            553 => Some(Self::Shlx),
            554 => Some(Self::Shrx),
            555 => Some(Self::Movbe),
            556 => Some(Self::Xsave),
            557 => Some(Self::Xrstor),
            558 => Some(Self::Rdrand),
            559 => Some(Self::Sysenter),
            560 => Some(Self::Count),
            _ => None,
        }
    }
}

/// C `enum OcerzSreg`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sreg {
    /// C `OCERZ_SREG_ES`.
    Es = 0,
    /// C `OCERZ_SREG_CS`.
    Cs = 1,
    /// C `OCERZ_SREG_SS`.
    Ss = 2,
    /// C `OCERZ_SREG_DS`.
    Ds = 3,
    /// C `OCERZ_SREG_FS`.
    Fs = 4,
    /// C `OCERZ_SREG_GS`.
    Gs = 5,
}

impl Sreg {
    /// The variant whose C value is `raw`, if any.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Es),
            1 => Some(Self::Cs),
            2 => Some(Self::Ss),
            3 => Some(Self::Ds),
            4 => Some(Self::Fs),
            5 => Some(Self::Gs),
            _ => None,
        }
    }
}

/// Port of C `ocerz_insn_has_mmx` (include/ocerz/decode.h).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn insn_has_mmx(insn: *const X86Insn) -> i32 {
    todo!("port ocerz_insn_has_mmx")
}

/// C `DecState` (decode.c:83).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DecState {
    pub base: *const u8,
    pub p: *const u8,
    pub end: *const u8,
    pub rip: u64,
    pub out: *mut X86Insn,
    pub has_66: u8,
    pub rep: u8,
    pub mand: u8,
    pub rex_present: u8,
    pub rex_w: u8,
    pub rex_r: u8,
    pub rex_x: u8,
    pub rex_b: u8,
    pub mode32: u8,
    pub addr16: u8,
    pub vex: u8,
    pub vex_l: u8,
    pub vex_w: u8,
    pub vex_vvvv: u8,
    pub riprel: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(DecState, base) == 0);
    assert!(core::mem::offset_of!(DecState, p) == 8);
    assert!(core::mem::offset_of!(DecState, end) == 16);
    assert!(core::mem::offset_of!(DecState, rip) == 24);
    assert!(core::mem::offset_of!(DecState, out) == 32);
    assert!(core::mem::offset_of!(DecState, has_66) == 40);
    assert!(core::mem::offset_of!(DecState, rep) == 41);
    assert!(core::mem::offset_of!(DecState, mand) == 42);
    assert!(core::mem::offset_of!(DecState, rex_present) == 43);
    assert!(core::mem::offset_of!(DecState, rex_w) == 44);
    assert!(core::mem::offset_of!(DecState, rex_r) == 45);
    assert!(core::mem::offset_of!(DecState, rex_x) == 46);
    assert!(core::mem::offset_of!(DecState, rex_b) == 47);
    assert!(core::mem::offset_of!(DecState, mode32) == 48);
    assert!(core::mem::offset_of!(DecState, addr16) == 49);
    assert!(core::mem::offset_of!(DecState, vex) == 50);
    assert!(core::mem::offset_of!(DecState, vex_l) == 51);
    assert!(core::mem::offset_of!(DecState, vex_w) == 52);
    assert!(core::mem::offset_of!(DecState, vex_vvvv) == 53);
    assert!(core::mem::offset_of!(DecState, riprel) == 54);
    assert!(core::mem::size_of::<DecState>() == 56);
    assert!(core::mem::align_of::<DecState>() == 8);
};

impl Default for DecState {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `MAND_NONE` (src/decode.c).
const MAND_NONE: i64 = 0;

/// C `MAND_66` (src/decode.c).
const MAND_66: i64 = 1;

/// C `MAND_F3` (src/decode.c).
const MAND_F3: i64 = 2;

/// C `MAND_F2` (src/decode.c).
const MAND_F2: i64 = 3;

/// Port of C `fetch8` (src/decode.c:113).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fetch8(s: *mut DecState, v: *mut u8) -> i32 {
    todo!("port fetch8")
}

/// Port of C `fetch16` (src/decode.c:121).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fetch16(s: *mut DecState, v: *mut u16) -> i32 {
    todo!("port fetch16")
}

/// Port of C `fetch32` (src/decode.c:130).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fetch32(s: *mut DecState, v: *mut u32) -> i32 {
    todo!("port fetch32")
}

/// Port of C `fetch64` (src/decode.c:140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fetch64(s: *mut DecState, v: *mut u64) -> i32 {
    todo!("port fetch64")
}

/// Port of C `set_reg` (src/decode.c:152).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_reg(op: *mut X86Operand, reg: i32, size: i32) {
    todo!("port set_reg")
}

/// Port of C `set_reg8` (src/decode.c:166).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_reg8(s: *mut DecState, op: *mut X86Operand, enc: i32) {
    todo!("port set_reg8")
}

/// Port of C `set_xmm` (src/decode.c:185).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_xmm(op: *mut X86Operand, reg: i32, size: i32) {
    todo!("port set_xmm")
}

/// Port of C `set_mmx` (src/decode.c:199).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_mmx(op: *mut X86Operand, reg: i32) {
    todo!("port set_mmx")
}

/// Port of C `set_st` (src/decode.c:205).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_st(op: *mut X86Operand, i: i32) {
    todo!("port set_st")
}

/// Port of C `set_imm` (src/decode.c:219).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_imm(op: *mut X86Operand, imm: u64, size: i32) {
    todo!("port set_imm")
}

/// Port of C `read_imm8s` (src/decode.c:233).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_imm8s(s: *mut DecState, op: *mut X86Operand, size: i32) -> i32 {
    todo!("port read_imm8s")
}

/// Port of C `read_imm16` (src/decode.c:243).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_imm16(s: *mut DecState, op: *mut X86Operand) -> i32 {
    todo!("port read_imm16")
}

/// Port of C `read_imm32s` (src/decode.c:253).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_imm32s(s: *mut DecState, op: *mut X86Operand, size: i32) -> i32 {
    todo!("port read_imm32s")
}

/// Port of C `read_imm_sized` (src/decode.c:263).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_imm_sized(s: *mut DecState, op: *mut X86Operand, opsize: i32) -> i32 {
    todo!("port read_imm_sized")
}

/// Port of C `read_imm64` (src/decode.c:270).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_imm64(s: *mut DecState, op: *mut X86Operand) -> i32 {
    todo!("port read_imm64")
}

/// Port of C `cur_len` (src/decode.c:280).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cur_len(s: *mut DecState) -> i32 {
    todo!("port cur_len")
}

/// C `ModRM` (decode.c:285).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ModRm {
    pub mod_: i32,
    pub reg: i32,
    pub rm: i32,
    pub mem: X86Operand,
}

const _: () = {
    assert!(core::mem::offset_of!(ModRm, mod_) == 0);
    assert!(core::mem::offset_of!(ModRm, reg) == 4);
    assert!(core::mem::offset_of!(ModRm, rm) == 8);
    assert!(core::mem::offset_of!(ModRm, mem) == 16);
    assert!(core::mem::size_of::<ModRm>() == 40);
    assert!(core::mem::align_of::<ModRm>() == 8);
};

impl Default for ModRm {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `decode_modrm16` (src/decode.c:292).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_modrm16(s: *mut DecState, m: *mut ModRm, rm: i32) -> i32 {
    todo!("port decode_modrm16")
}

/// Port of C `decode_modrm` (src/decode.c:332).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_modrm(s: *mut DecState, m: *mut ModRm, mem_size: i32) -> i32 {
    todo!("port decode_modrm")
}

/// Port of C `fixup_riprel` (src/decode.c:430).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fixup_riprel(s: *mut DecState) {
    todo!("port fixup_riprel")
}

/// Port of C `modrm_to_reg` (src/decode.c:439).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn modrm_to_reg(m: *const ModRm, op: *mut X86Operand, size: i32) {
    todo!("port modrm_to_reg")
}

/// Port of C `modrm_to_xmm` (src/decode.c:444).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn modrm_to_xmm(m: *const ModRm, op: *mut X86Operand, size: i32) {
    todo!("port modrm_to_xmm")
}

/// Port of C `rm_is_reg` (src/decode.c:449).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rm_is_reg(m: *const ModRm) -> i32 {
    todo!("port rm_is_reg")
}

/// Port of C `place_rm` (src/decode.c:454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn place_rm(s: *mut DecState, m: *const ModRm, op: *mut X86Operand, size: i32, gpr: i32) {
    todo!("port place_rm")
}

/// Port of C `place_rm8` (src/decode.c:467).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn place_rm8(s: *mut DecState, m: *const ModRm, op: *mut X86Operand) {
    todo!("port place_rm8")
}

/// Port of C `opsize_default` (src/decode.c:477).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn opsize_default(s: *mut DecState) -> i32 {
    todo!("port opsize_default")
}

/// Port of C `opsize_stack` (src/decode.c:486).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn opsize_stack(s: *mut DecState) -> i32 {
    todo!("port opsize_stack")
}

/// Port of C `opsize_stack_implicit` (src/decode.c:493).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn opsize_stack_implicit(s: *mut DecState) -> i32 {
    todo!("port opsize_stack_implicit")
}

/// Port of C `opsize_nearbranch` (src/decode.c:500).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn opsize_nearbranch(s: *mut DecState) -> i32 {
    todo!("port opsize_nearbranch")
}

/// Port of C `set_op` (src/decode.c:507).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_op(s: *mut DecState, op: i32) {
    todo!("port set_op")
}

/// Port of C `alu_op_for` (src/decode.c:512).
fn alu_op_for(idx: i32) -> i32 {
    todo!("port alu_op_for")
}

/// Port of C `shift_op_for` (src/decode.c:526).
fn shift_op_for(idx: i32) -> i32 {
    todo!("port shift_op_for")
}

/// Port of C `alu_rm_r` (src/decode.c:540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn alu_rm_r(s: *mut DecState, idx: i32, byte_form: i32, reg_is_dst: i32) -> i32 {
    todo!("port alu_rm_r")
}

/// Port of C `alu_acc_imm` (src/decode.c:572).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn alu_acc_imm(s: *mut DecState, idx: i32, byte_form: i32) -> i32 {
    todo!("port alu_acc_imm")
}

/// Port of C `set_cc_from_low` (src/decode.c:587).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_cc_from_low(s: *mut DecState, lo4: i32) -> i32 {
    todo!("port set_cc_from_low")
}

/// Port of C `branch_rel` (src/decode.c:593).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn branch_rel(s: *mut DecState, op: i32, rel_size: i32, lo4_for_cc: i32) -> i32 {
    todo!("port branch_rel")
}

/// Port of C `decode_vex` (src/decode.c:633).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_vex(s: *mut DecState, op: u8) -> i32 {
    todo!("port decode_vex")
}

/// Port of C `vex_finish` (src/decode.c:684).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vex_finish(s: *mut DecState) -> i32 {
    todo!("port vex_finish")
}

/// C `PFX_LEGACY` (src/decode.c).
const PFX_LEGACY: i64 = 1;

/// C `PFX_REX` (src/decode.c).
const PFX_REX: i64 = 2;

// TODO(port): initializer at src/decode.c:794
/// C `static const uint8_t[256] prefix_kind` (src/decode.c:794).
static PREFIX_KIND: crate::util::RacyCell<[u8; 256]> =
    // SAFETY: all-zero bytes are a valid `[u8; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_decode_mode` (src/decode.c:804).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn decode_mode(code: *const u8, avail: usize, rip: u64, out: *mut X86Insn, mode32: i32) -> i32 {
    todo!("port ocerz_decode_mode")
}

/// Port of C `group1` (src/decode.c:943).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn group1(s: *mut DecState, op: u8) -> i32 {
    todo!("port group1")
}

/// Port of C `group2` (src/decode.c:965).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn group2(s: *mut DecState, op: u8) -> i32 {
    todo!("port group2")
}

/// Port of C `group3` (src/decode.c:991).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn group3(s: *mut DecState, op: u8) -> i32 {
    todo!("port group3")
}

/// Port of C `group45` (src/decode.c:1039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn group45(s: *mut DecState, op: u8) -> i32 {
    todo!("port group45")
}

/// Port of C `decode_i386_only` (src/decode.c:1117).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_i386_only(s: *mut DecState, op: u8, handled: *mut i32) -> i32 {
    todo!("port decode_i386_only")
}

/// Port of C `decode_one_byte` (src/decode.c:1262).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_one_byte(s: *mut DecState, op: u8) -> i32 {
    todo!("port decode_one_byte")
}

/// Port of C `sse_prefix` (src/decode.c:1829).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sse_prefix(s: *mut DecState) -> i32 {
    todo!("port sse_prefix")
}

/// Port of C `decode_sse_rr` (src/decode.c:1834).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_sse_rr(s: *mut DecState, op: i32, size: i32, reg_is_dst: i32) -> i32 {
    todo!("port decode_sse_rr")
}

/// Port of C `decode_sse_rri` (src/decode.c:1853).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_sse_rri(s: *mut DecState, op: i32, size: i32, reg_is_dst: i32) -> i32 {
    todo!("port decode_sse_rri")
}

/// Port of C `decode_mmx_rr` (src/decode.c:1862).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_mmx_rr(s: *mut DecState, op: i32, reg_is_dst: i32) -> i32 {
    todo!("port decode_mmx_rr")
}

/// Port of C `decode_mmx_rri` (src/decode.c:1883).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_mmx_rri(s: *mut DecState, op: i32) -> i32 {
    todo!("port decode_mmx_rri")
}

/// Port of C `select_packed` (src/decode.c:1892).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn select_packed(s: *mut DecState, ps: i32, pd: i32, ss: i32, sd: i32) -> i32 {
    todo!("port select_packed")
}

/// Port of C `sse_scalar_size` (src/decode.c:1902).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sse_scalar_size(s: *mut DecState, packed_def: i32) -> i32 {
    todo!("port sse_scalar_size")
}

/// Port of C `decode_arith_sse` (src/decode.c:1911).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_arith_sse(s: *mut DecState, ps: i32, pd: i32, ss: i32, sd: i32) -> i32 {
    todo!("port decode_arith_sse")
}

/// Port of C `decode_pint` (src/decode.c:1920).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_pint(s: *mut DecState, op: i32, reg_is_dst: i32) -> i32 {
    todo!("port decode_pint")
}

/// Port of C `decode_pint_imm` (src/decode.c:1929).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_pint_imm(s: *mut DecState, op: i32) -> i32 {
    todo!("port decode_pint_imm")
}

/// Port of C `decode_0f` (src/decode.c:1936).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_0f(s: *mut DecState, op2: u8) -> i32 {
    todo!("port decode_0f")
}

/// Port of C `decode_bmi` (src/decode.c:3035).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_bmi(s: *mut DecState, op3: u8) -> i32 {
    todo!("port decode_bmi")
}

/// Port of C `decode_movbe` (src/decode.c:3110).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_movbe(s: *mut DecState, op3: u8) -> i32 {
    todo!("port decode_movbe")
}

/// Port of C `decode_maskmov` (src/decode.c:3131).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_maskmov(s: *mut DecState, op3: u8) -> i32 {
    todo!("port decode_maskmov")
}

/// Port of C `decode_gather` (src/decode.c:3147).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_gather(s: *mut DecState, op3: u8) -> i32 {
    todo!("port decode_gather")
}

/// Port of C `decode_0f38` (src/decode.c:3171).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_0f38(s: *mut DecState) -> i32 {
    todo!("port decode_0f38")
}

/// Port of C `decode_0f3a` (src/decode.c:3292).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_0f3a(s: *mut DecState) -> i32 {
    todo!("port decode_0f3a")
}

/// Port of C `x87_mem` (src/decode.c:3471).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_mem(s: *mut DecState, m: *mut ModRm, op: i32, size: i32) -> i32 {
    todo!("port x87_mem")
}

/// Port of C `x87_env` (src/decode.c:3482).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_env(s: *mut DecState, m: *mut ModRm, op: i32, size16: i32, size32: i32) -> i32 {
    todo!("port x87_env")
}

/// Port of C `x87_st1` (src/decode.c:3488).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_st1(s: *mut DecState, op: i32, i: i32) -> i32 {
    todo!("port x87_st1")
}

/// Port of C `x87_st2` (src/decode.c:3498).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_st2(s: *mut DecState, op: i32, dst: i32, src: i32) -> i32 {
    todo!("port x87_st2")
}

/// Port of C `x87_bare` (src/decode.c:3508).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_bare(s: *mut DecState, op: i32) -> i32 {
    todo!("port x87_bare")
}

// TODO(port): initializer at src/decode.c:3515
/// C `static const uint16_t[8] x87_real_ops` (src/decode.c:3515).
static X87_REAL_OPS: crate::util::RacyCell<[u16; 8]> =
    // SAFETY: all-zero bytes are a valid `[u16; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/decode.c:3519
/// C `static const uint16_t[8] x87_int_ops` (src/decode.c:3519).
static X87_INT_OPS: crate::util::RacyCell<[u16; 8]> =
    // SAFETY: all-zero bytes are a valid `[u16; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `x87_fcmov` (src/decode.c:3524).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_fcmov(s: *mut DecState, idx: i32, i: i32, negate: i32) -> i32 {
    todo!("port x87_fcmov")
}

/// Port of C `x87_d8` (src/decode.c:3533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_d8(s: *mut DecState, m: *mut ModRm) -> i32 {
    todo!("port x87_d8")
}

/// Port of C `x87_d9` (src/decode.c:3544).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_d9(s: *mut DecState, m: *mut ModRm) -> i32 {
    todo!("port x87_d9")
}

/// Port of C `x87_da` (src/decode.c:3600).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_da(s: *mut DecState, m: *mut ModRm) -> i32 {
    todo!("port x87_da")
}

/// Port of C `x87_db` (src/decode.c:3614).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_db(s: *mut DecState, m: *mut ModRm) -> i32 {
    todo!("port x87_db")
}

/// Port of C `x87_dc` (src/decode.c:3647).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_dc(s: *mut DecState, m: *mut ModRm) -> i32 {
    todo!("port x87_dc")
}

/// Port of C `x87_dd` (src/decode.c:3662).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_dd(s: *mut DecState, m: *mut ModRm) -> i32 {
    todo!("port x87_dd")
}

/// Port of C `x87_de` (src/decode.c:3689).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_de(s: *mut DecState, m: *mut ModRm) -> i32 {
    todo!("port x87_de")
}

/// Port of C `x87_df` (src/decode.c:3707).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn x87_df(s: *mut DecState, m: *mut ModRm) -> i32 {
    todo!("port x87_df")
}

/// Port of C `decode_x87` (src/decode.c:3742).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn decode_x87(s: *mut DecState, op: u8) -> i32 {
    todo!("port decode_x87")
}

/// C `static const char *[560] op_names` (src/decode.c:3760).
static OP_NAMES: crate::util::RacyCell<[*const c_char; 560]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 560]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int op_names_init` (src/decode.c:3761).
static OP_NAMES_INIT: AtomicI32 = AtomicI32::new(0);

/// Port of C `init_op_names` (src/decode.c:3763).
fn init_op_names() {
    todo!("port init_op_names")
}

/// Port of C `ocerz_decode` (src/decode.c:4279).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn decode(code: *const u8, avail: usize, rip: u64, out: *mut X86Insn) -> i32 {
    todo!("port ocerz_decode")
}

/// Port of C `ocerz_op_name` (src/decode.c:4284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn op_name(op: u32) -> *const c_char {
    todo!("port ocerz_op_name")
}

/// Port of C `gpr_name` (src/decode.c:4293).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn gpr_name(reg: i32, size: i32, high8: i32) -> *const c_char {
    todo!("port gpr_name")
}

/// Port of C `fmt_reg` (src/decode.c:4316).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fmt_reg(b: *mut c_char, cap: usize, n: *mut usize, op: *const X86Operand) {
    todo!("port fmt_reg")
}

/// Port of C `size_kw` (src/decode.c:4332).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn size_kw(size: i32) -> *const c_char {
    todo!("port size_kw")
}

/// Port of C `fmt_mem` (src/decode.c:4345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fmt_mem(b: *mut c_char, cap: usize, n: *mut usize, insn: *const X86Insn, op: *const X86Operand) {
    todo!("port fmt_mem")
}

/// Port of C `fmt_operand` (src/decode.c:4393).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fmt_operand(b: *mut c_char, cap: usize, n: *mut usize, insn: *const X86Insn, op: *const X86Operand) {
    todo!("port fmt_operand")
}

/// Port of C `ocerz_format_insn` (src/decode.c:4417).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn format_insn(insn: *const X86Insn, buf: *mut c_char, cap: usize) {
    todo!("port ocerz_format_insn")
}
