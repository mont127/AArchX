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

use crate::prelude::*;
use core::ffi::c_char;
use core::sync::atomic::Ordering;

use crate::flags::sext;
use crate::types::{ETOOLONG, ETRUNC, EUNDEF, OK};
use core::sync::atomic::AtomicI32;

pub const OPK_NONE: u32 = 0;

pub const OPK_REG: u32 = 1;

pub const OPK_XMM: u32 = 2;

pub const OPK_ST: u32 = 3;

pub const OPK_MEM: u32 = 4;

pub const OPK_IMM: u32 = 5;

pub const OPK_MMX: u32 = 6;

pub const REP_NONE: u32 = 0;

pub const REP_REP: u32 = 1;

pub const REP_REPNE: u32 = 2;

pub const CC_O: u32 = 0;

pub const CC_NO: u32 = 1;

pub const CC_B: u32 = 2;

pub const CC_AE: u32 = 3;

pub const CC_E: u32 = 4;

pub const CC_NE: u32 = 5;

pub const CC_BE: u32 = 6;

pub const CC_A: u32 = 7;

pub const CC_S: u32 = 8;

pub const CC_NS: u32 = 9;

pub const CC_P: u32 = 10;

pub const CC_NP: u32 = 11;

pub const CC_L: u32 = 12;

pub const CC_GE: u32 = 13;

pub const CC_LE: u32 = 14;

pub const CC_G: u32 = 15;

pub const OP_INVALID: u32 = 0;

pub const OP_MOV: u32 = 1;

pub const OP_MOVZX: u32 = 2;

pub const OP_MOVSX: u32 = 3;

pub const OP_MOVSXD: u32 = 4;

pub const OP_LEA: u32 = 5;

pub const OP_XCHG: u32 = 6;

pub const OP_BSWAP: u32 = 7;

pub const OP_PUSH: u32 = 8;

pub const OP_POP: u32 = 9;

pub const OP_PUSHF: u32 = 10;

pub const OP_POPF: u32 = 11;

pub const OP_LAHF: u32 = 12;

pub const OP_SAHF: u32 = 13;

pub const OP_CBW: u32 = 14;

pub const OP_CWD: u32 = 15;

pub const OP_CMOVCC: u32 = 16;

pub const OP_SETCC: u32 = 17;

pub const OP_ADD: u32 = 18;

pub const OP_ADC: u32 = 19;

pub const OP_SUB: u32 = 20;

pub const OP_SBB: u32 = 21;

pub const OP_AND: u32 = 22;

pub const OP_OR: u32 = 23;

pub const OP_XOR: u32 = 24;

pub const OP_CMP: u32 = 25;

pub const OP_TEST: u32 = 26;

pub const OP_INC: u32 = 27;

pub const OP_DEC: u32 = 28;

pub const OP_NEG: u32 = 29;

pub const OP_NOT: u32 = 30;

pub const OP_MUL: u32 = 31;

pub const OP_IMUL: u32 = 32;

pub const OP_DIV: u32 = 33;

pub const OP_IDIV: u32 = 34;

pub const OP_SHL: u32 = 35;

pub const OP_SHR: u32 = 36;

pub const OP_SAR: u32 = 37;

pub const OP_ROL: u32 = 38;

pub const OP_ROR: u32 = 39;

pub const OP_RCL: u32 = 40;

pub const OP_RCR: u32 = 41;

pub const OP_SHLD: u32 = 42;

pub const OP_SHRD: u32 = 43;

pub const OP_BT: u32 = 44;

pub const OP_BTS: u32 = 45;

pub const OP_BTR: u32 = 46;

pub const OP_BTC: u32 = 47;

pub const OP_BSF: u32 = 48;

pub const OP_BSR: u32 = 49;

pub const OP_POPCNT: u32 = 50;

pub const OP_TZCNT: u32 = 51;

pub const OP_LZCNT: u32 = 52;

pub const OP_JMP: u32 = 53;

pub const OP_JCC: u32 = 54;

pub const OP_JRCXZ: u32 = 55;

pub const OP_LOOP: u32 = 56;

pub const OP_LOOPE: u32 = 57;

pub const OP_LOOPNE: u32 = 58;

pub const OP_CALL: u32 = 59;

pub const OP_RET: u32 = 60;

pub const OP_IRET: u32 = 61;

pub const OP_JMPF: u32 = 62;

pub const OP_CALLF: u32 = 63;

pub const OP_RETF: u32 = 64;

pub const OP_MOVSEG: u32 = 65;

pub const OP_LEAVE: u32 = 66;

pub const OP_INT3: u32 = 67;

pub const OP_INT: u32 = 68;

pub const OP_UD2: u32 = 69;

pub const OP_HLT: u32 = 70;

pub const OP_MOVS: u32 = 71;

pub const OP_STOS: u32 = 72;

pub const OP_LODS: u32 = 73;

pub const OP_SCAS: u32 = 74;

pub const OP_CMPS: u32 = 75;

pub const OP_XADD: u32 = 76;

pub const OP_CMPXCHG: u32 = 77;

pub const OP_CMPXCHGXB: u32 = 78;

pub const OP_CLC: u32 = 79;

pub const OP_STC: u32 = 80;

pub const OP_CMC: u32 = 81;

pub const OP_CLD: u32 = 82;

pub const OP_STD: u32 = 83;

pub const OP_SYSCALL: u32 = 84;

pub const OP_CPUID: u32 = 85;

pub const OP_RDTSC: u32 = 86;

pub const OP_RDTSCP: u32 = 87;

pub const OP_PAUSE: u32 = 88;

pub const OP_NOP: u32 = 89;

pub const OP_MFENCE: u32 = 90;

pub const OP_LFENCE: u32 = 91;

pub const OP_SFENCE: u32 = 92;

pub const OP_XGETBV: u32 = 93;

pub const OP_SGDT: u32 = 94;

pub const OP_SIDT: u32 = 95;

pub const OP_FXSAVE: u32 = 96;

pub const OP_FXRSTOR: u32 = 97;

pub const OP_LDMXCSR: u32 = 98;

pub const OP_STMXCSR: u32 = 99;

pub const OP_PREFETCH: u32 = 100;

pub const OP_CLFLUSH: u32 = 101;

pub const OP_EMMS: u32 = 102;

pub const OP_X87_FIRST: u32 = 103;

pub const OP_FLD: u32 = 104;

pub const OP_FST: u32 = 105;

pub const OP_FSTP: u32 = 106;

pub const OP_FILD: u32 = 107;

pub const OP_FIST: u32 = 108;

pub const OP_FISTP: u32 = 109;

pub const OP_FLDCW: u32 = 110;

pub const OP_FNSTCW: u32 = 111;

pub const OP_FNSTSW: u32 = 112;

pub const OP_FNSTENV: u32 = 113;

pub const OP_FLDENV: u32 = 114;

pub const OP_FXCH: u32 = 115;

pub const OP_FCHS: u32 = 116;

pub const OP_FABS: u32 = 117;

pub const OP_FADD: u32 = 118;

pub const OP_FADDP: u32 = 119;

pub const OP_FIADD: u32 = 120;

pub const OP_FSUB: u32 = 121;

pub const OP_FSUBR: u32 = 122;

pub const OP_FSUBP: u32 = 123;

pub const OP_FSUBRP: u32 = 124;

pub const OP_FISUB: u32 = 125;

pub const OP_FISUBR: u32 = 126;

pub const OP_FMUL: u32 = 127;

pub const OP_FMULP: u32 = 128;

pub const OP_FIMUL: u32 = 129;

pub const OP_FDIV: u32 = 130;

pub const OP_FDIVR: u32 = 131;

pub const OP_FDIVP: u32 = 132;

pub const OP_FDIVRP: u32 = 133;

pub const OP_FIDIV: u32 = 134;

pub const OP_FIDIVR: u32 = 135;

pub const OP_FCOM: u32 = 136;

pub const OP_FCOMP: u32 = 137;

pub const OP_FCOMPP: u32 = 138;

pub const OP_FCOMI: u32 = 139;

pub const OP_FCOMIP: u32 = 140;

pub const OP_FUCOM: u32 = 141;

pub const OP_FUCOMP: u32 = 142;

pub const OP_FUCOMPP: u32 = 143;

pub const OP_FUCOMI: u32 = 144;

pub const OP_FUCOMIP: u32 = 145;

pub const OP_FCMOVCC: u32 = 146;

pub const OP_FTST: u32 = 147;

pub const OP_FLDZ: u32 = 148;

pub const OP_FLD1: u32 = 149;

pub const OP_FLDPI: u32 = 150;

pub const OP_FLDL2E: u32 = 151;

pub const OP_FLDL2T: u32 = 152;

pub const OP_FLDLG2: u32 = 153;

pub const OP_FLDLN2: u32 = 154;

pub const OP_FSQRT: u32 = 155;

pub const OP_FRNDINT: u32 = 156;

pub const OP_F2XM1: u32 = 157;

pub const OP_FYL2X: u32 = 158;

pub const OP_FPTAN: u32 = 159;

pub const OP_FPATAN: u32 = 160;

pub const OP_FPREM: u32 = 161;

pub const OP_FPREM1: u32 = 162;

pub const OP_FSCALE: u32 = 163;

pub const OP_FSIN: u32 = 164;

pub const OP_FCOS: u32 = 165;

pub const OP_FSINCOS: u32 = 166;

pub const OP_FNINIT: u32 = 167;

pub const OP_FNCLEX: u32 = 168;

pub const OP_FFREE: u32 = 169;

pub const OP_FINCSTP: u32 = 170;

pub const OP_FDECSTP: u32 = 171;

pub const OP_FWAIT: u32 = 172;

pub const OP_FICOM: u32 = 173;

pub const OP_FICOMP: u32 = 174;

pub const OP_FISTTP: u32 = 175;

pub const OP_FBLD: u32 = 176;

pub const OP_FBSTP: u32 = 177;

pub const OP_FXAM: u32 = 178;

pub const OP_FXTRACT: u32 = 179;

pub const OP_FYL2XP1: u32 = 180;

pub const OP_FNSAVE: u32 = 181;

pub const OP_FRSTOR: u32 = 182;

pub const OP_FFREEP: u32 = 183;

pub const OP_SSE_FIRST: u32 = 184;

pub const OP_MOVUPS: u32 = 185;

pub const OP_MOVAPS: u32 = 186;

pub const OP_MOVDQA: u32 = 187;

pub const OP_MOVDQU: u32 = 188;

pub const OP_MOVSS: u32 = 189;

pub const OP_MOVSDX: u32 = 190;

pub const OP_MOVD: u32 = 191;

pub const OP_MOVQX: u32 = 192;

pub const OP_MOVLPS: u32 = 193;

pub const OP_MOVHPS: u32 = 194;

pub const OP_MOVLHPS: u32 = 195;

pub const OP_MOVHLPS: u32 = 196;

pub const OP_MOVMSKPS: u32 = 197;

pub const OP_MOVMSKPD: u32 = 198;

pub const OP_PMOVMSKB: u32 = 199;

pub const OP_MOVSHDUP: u32 = 200;

pub const OP_MOVSLDUP: u32 = 201;

pub const OP_MOVDDUP: u32 = 202;

pub const OP_MOVNTI: u32 = 203;

pub const OP_ADDPS: u32 = 204;

pub const OP_ADDPD: u32 = 205;

pub const OP_ADDSS: u32 = 206;

pub const OP_ADDSD: u32 = 207;

pub const OP_SUBPS: u32 = 208;

pub const OP_SUBPD: u32 = 209;

pub const OP_SUBSS: u32 = 210;

pub const OP_SUBSD: u32 = 211;

pub const OP_MULPS: u32 = 212;

pub const OP_MULPD: u32 = 213;

pub const OP_MULSS: u32 = 214;

pub const OP_MULSD: u32 = 215;

pub const OP_DIVPS: u32 = 216;

pub const OP_DIVPD: u32 = 217;

pub const OP_DIVSS: u32 = 218;

pub const OP_DIVSD: u32 = 219;

pub const OP_MINPS: u32 = 220;

pub const OP_MINPD: u32 = 221;

pub const OP_MINSS: u32 = 222;

pub const OP_MINSD: u32 = 223;

pub const OP_MAXPS: u32 = 224;

pub const OP_MAXPD: u32 = 225;

pub const OP_MAXSS: u32 = 226;

pub const OP_MAXSD: u32 = 227;

pub const OP_SQRTPS: u32 = 228;

pub const OP_SQRTPD: u32 = 229;

pub const OP_SQRTSS: u32 = 230;

pub const OP_SQRTSD: u32 = 231;

pub const OP_HADDPS: u32 = 232;

pub const OP_HADDPD: u32 = 233;

pub const OP_HSUBPS: u32 = 234;

pub const OP_HSUBPD: u32 = 235;

pub const OP_ADDSUBPS: u32 = 236;

pub const OP_ADDSUBPD: u32 = 237;

pub const OP_RSQRTPS: u32 = 238;

pub const OP_RSQRTSS: u32 = 239;

pub const OP_RCPPS: u32 = 240;

pub const OP_RCPSS: u32 = 241;

pub const OP_ANDPS: u32 = 242;

pub const OP_ANDNPS: u32 = 243;

pub const OP_ORPS: u32 = 244;

pub const OP_XORPS: u32 = 245;

pub const OP_PAND: u32 = 246;

pub const OP_PANDN: u32 = 247;

pub const OP_POR: u32 = 248;

pub const OP_PXOR: u32 = 249;

pub const OP_CMPPS: u32 = 250;

pub const OP_CMPPD: u32 = 251;

pub const OP_CMPSS: u32 = 252;

pub const OP_CMPSDX: u32 = 253;

pub const OP_COMISS: u32 = 254;

pub const OP_COMISD: u32 = 255;

pub const OP_UCOMISS: u32 = 256;

pub const OP_UCOMISD: u32 = 257;

pub const OP_PCMPEQB: u32 = 258;

pub const OP_PCMPEQW: u32 = 259;

pub const OP_PCMPEQD: u32 = 260;

pub const OP_PCMPEQQ: u32 = 261;

pub const OP_PCMPGTB: u32 = 262;

pub const OP_PCMPGTW: u32 = 263;

pub const OP_PCMPGTD: u32 = 264;

pub const OP_PCMPGTQ: u32 = 265;

pub const OP_CVTSI2SS: u32 = 266;

pub const OP_CVTSI2SD: u32 = 267;

pub const OP_CVTSS2SI: u32 = 268;

pub const OP_CVTSD2SI: u32 = 269;

pub const OP_CVTTSS2SI: u32 = 270;

pub const OP_CVTTSD2SI: u32 = 271;

pub const OP_CVTSS2SD: u32 = 272;

pub const OP_CVTSD2SS: u32 = 273;

pub const OP_CVTPS2PD: u32 = 274;

pub const OP_CVTPD2PS: u32 = 275;

pub const OP_CVTDQ2PS: u32 = 276;

pub const OP_CVTPS2DQ: u32 = 277;

pub const OP_CVTTPS2DQ: u32 = 278;

pub const OP_CVTDQ2PD: u32 = 279;

pub const OP_CVTPD2DQ: u32 = 280;

pub const OP_CVTTPD2DQ: u32 = 281;

pub const OP_PADDB: u32 = 282;

pub const OP_PADDW: u32 = 283;

pub const OP_PADDD: u32 = 284;

pub const OP_PADDQ: u32 = 285;

pub const OP_PSUBB: u32 = 286;

pub const OP_PSUBW: u32 = 287;

pub const OP_PSUBD: u32 = 288;

pub const OP_PSUBQ: u32 = 289;

pub const OP_PADDSB: u32 = 290;

pub const OP_PADDSW: u32 = 291;

pub const OP_PADDUSB: u32 = 292;

pub const OP_PADDUSW: u32 = 293;

pub const OP_PSUBSB: u32 = 294;

pub const OP_PSUBSW: u32 = 295;

pub const OP_PSUBUSB: u32 = 296;

pub const OP_PSUBUSW: u32 = 297;

pub const OP_PMULLW: u32 = 298;

pub const OP_PMULLD: u32 = 299;

pub const OP_PMULHW: u32 = 300;

pub const OP_PMULHUW: u32 = 301;

pub const OP_PMULUDQ: u32 = 302;

pub const OP_PMADDWD: u32 = 303;

pub const OP_PAVGB: u32 = 304;

pub const OP_PAVGW: u32 = 305;

pub const OP_PMAXUB: u32 = 306;

pub const OP_PMAXSW: u32 = 307;

pub const OP_PMINUB: u32 = 308;

pub const OP_PMINSW: u32 = 309;

pub const OP_PMAXSB: u32 = 310;

pub const OP_PMAXSD: u32 = 311;

pub const OP_PMAXUW: u32 = 312;

pub const OP_PMAXUD: u32 = 313;

pub const OP_PMINSB: u32 = 314;

pub const OP_PMINSD: u32 = 315;

pub const OP_PMINUW: u32 = 316;

pub const OP_PMINUD: u32 = 317;

pub const OP_PSADBW: u32 = 318;

pub const OP_PABSB: u32 = 319;

pub const OP_PABSW: u32 = 320;

pub const OP_PABSD: u32 = 321;

pub const OP_PACKSSWB: u32 = 322;

pub const OP_PACKSSDW: u32 = 323;

pub const OP_PACKUSWB: u32 = 324;

pub const OP_PACKUSDW: u32 = 325;

pub const OP_PUNPCKLBW: u32 = 326;

pub const OP_PUNPCKLWD: u32 = 327;

pub const OP_PUNPCKLDQ: u32 = 328;

pub const OP_PUNPCKLQDQ: u32 = 329;

pub const OP_PUNPCKHBW: u32 = 330;

pub const OP_PUNPCKHWD: u32 = 331;

pub const OP_PUNPCKHDQ: u32 = 332;

pub const OP_PUNPCKHQDQ: u32 = 333;

pub const OP_PSHUFD: u32 = 334;

pub const OP_PSHUFLW: u32 = 335;

pub const OP_PSHUFHW: u32 = 336;

pub const OP_PSHUFB: u32 = 337;

pub const OP_PHADDW: u32 = 338;

pub const OP_PHADDD: u32 = 339;

pub const OP_PHADDSW: u32 = 340;

pub const OP_PHSUBW: u32 = 341;

pub const OP_PHSUBD: u32 = 342;

pub const OP_PHSUBSW: u32 = 343;

pub const OP_PSIGNB: u32 = 344;

pub const OP_PSIGNW: u32 = 345;

pub const OP_PSIGND: u32 = 346;

pub const OP_PMADDUBSW: u32 = 347;

pub const OP_PMULHRSW: u32 = 348;

pub const OP_PALIGNR: u32 = 349;

pub const OP_SHUFPS: u32 = 350;

pub const OP_SHUFPD: u32 = 351;

pub const OP_UNPCKLPS: u32 = 352;

pub const OP_UNPCKHPS: u32 = 353;

pub const OP_UNPCKLPD: u32 = 354;

pub const OP_UNPCKHPD: u32 = 355;

pub const OP_PSLLW: u32 = 356;

pub const OP_PSLLD: u32 = 357;

pub const OP_PSLLQ: u32 = 358;

pub const OP_PSRLW: u32 = 359;

pub const OP_PSRLD: u32 = 360;

pub const OP_PSRLQ: u32 = 361;

pub const OP_PSRAW: u32 = 362;

pub const OP_PSRAD: u32 = 363;

pub const OP_PSLLDQ: u32 = 364;

pub const OP_PSRLDQ: u32 = 365;

pub const OP_PEXTRB: u32 = 366;

pub const OP_PEXTRW: u32 = 367;

pub const OP_PEXTRD: u32 = 368;

pub const OP_PEXTRQ: u32 = 369;

pub const OP_PINSRB: u32 = 370;

pub const OP_PINSRW: u32 = 371;

pub const OP_PINSRD: u32 = 372;

pub const OP_PINSRQ: u32 = 373;

pub const OP_EXTRACTPS: u32 = 374;

pub const OP_INSERTPS: u32 = 375;

pub const OP_PTEST: u32 = 376;

pub const OP_PMOVZXBW: u32 = 377;

pub const OP_PMOVZXBD: u32 = 378;

pub const OP_PMOVZXBQ: u32 = 379;

pub const OP_PMOVZXWD: u32 = 380;

pub const OP_PMOVZXWQ: u32 = 381;

pub const OP_PMOVZXDQ: u32 = 382;

pub const OP_PMOVSXBW: u32 = 383;

pub const OP_PMOVSXBD: u32 = 384;

pub const OP_PMOVSXBQ: u32 = 385;

pub const OP_PMOVSXWD: u32 = 386;

pub const OP_PMOVSXWQ: u32 = 387;

pub const OP_PMOVSXDQ: u32 = 388;

pub const OP_ROUNDPS: u32 = 389;

pub const OP_ROUNDPD: u32 = 390;

pub const OP_ROUNDSS: u32 = 391;

pub const OP_ROUNDSD: u32 = 392;

pub const OP_PBLENDW: u32 = 393;

pub const OP_BLENDPS: u32 = 394;

pub const OP_BLENDPD: u32 = 395;

pub const OP_BLENDVPS: u32 = 396;

pub const OP_BLENDVPD: u32 = 397;

pub const OP_PBLENDVB: u32 = 398;

pub const OP_AESENC: u32 = 399;

pub const OP_AESENCLAST: u32 = 400;

pub const OP_AESDEC: u32 = 401;

pub const OP_AESDECLAST: u32 = 402;

pub const OP_AESIMC: u32 = 403;

pub const OP_AESKEYGENASSIST: u32 = 404;

pub const OP_PCLMULQDQ: u32 = 405;

pub const OP_PUSHA: u32 = 406;

pub const OP_POPA: u32 = 407;

pub const OP_PUSHSEG: u32 = 408;

pub const OP_POPSEG: u32 = 409;

pub const OP_DAA: u32 = 410;

pub const OP_DAS: u32 = 411;

pub const OP_AAA: u32 = 412;

pub const OP_AAS: u32 = 413;

pub const OP_AAM: u32 = 414;

pub const OP_AAD: u32 = 415;

pub const OP_BOUND: u32 = 416;

pub const OP_LES: u32 = 417;

pub const OP_LDS: u32 = 418;

pub const OP_INTO: u32 = 419;

pub const OP_SALC: u32 = 420;

pub const OP_PMULDQ: u32 = 421;

pub const OP_MPSADBW: u32 = 422;

pub const OP_PHMINPOSUW: u32 = 423;

pub const OP_DPPS: u32 = 424;

pub const OP_DPPD: u32 = 425;

pub const OP_CRC32: u32 = 426;

pub const OP_PCMPESTRM: u32 = 427;

pub const OP_PCMPESTRI: u32 = 428;

pub const OP_PCMPISTRM: u32 = 429;

pub const OP_PCMPISTRI: u32 = 430;

pub const OP_MOVFROMSEG: u32 = 431;

pub const OP_VBROADCASTSS: u32 = 432;

pub const OP_VBROADCASTSD: u32 = 433;

pub const OP_VBROADCASTF128: u32 = 434;

pub const OP_VPERMILPS: u32 = 435;

pub const OP_VPERMILPD: u32 = 436;

pub const OP_VTESTPS: u32 = 437;

pub const OP_VTESTPD: u32 = 438;

pub const OP_VCVTPH2PS: u32 = 439;

pub const OP_VCVTPS2PH: u32 = 440;

pub const OP_VINSERTF128: u32 = 441;

pub const OP_VEXTRACTF128: u32 = 442;

pub const OP_VPERM2F128: u32 = 443;

pub const OP_VZEROUPPER: u32 = 444;

pub const OP_VZEROALL: u32 = 445;

pub const OP_CVTPI2PS: u32 = 446;

pub const OP_CVTPI2PD: u32 = 447;

pub const OP_CVTPS2PI: u32 = 448;

pub const OP_CVTTPS2PI: u32 = 449;

pub const OP_CVTPD2PI: u32 = 450;

pub const OP_CVTTPD2PI: u32 = 451;

pub const OP_VPBROADCASTB: u32 = 452;

pub const OP_VPBROADCASTW: u32 = 453;

pub const OP_VPBROADCASTD: u32 = 454;

pub const OP_VPBROADCASTQ: u32 = 455;

pub const OP_VBROADCASTI128: u32 = 456;

pub const OP_VINSERTI128: u32 = 457;

pub const OP_VEXTRACTI128: u32 = 458;

pub const OP_VPERM2I128: u32 = 459;

pub const OP_VPBLENDD: u32 = 460;

pub const OP_VPERMD: u32 = 461;

pub const OP_VPERMPS: u32 = 462;

pub const OP_VPERMQ: u32 = 463;

pub const OP_VPERMPD: u32 = 464;

pub const OP_VPSLLVD: u32 = 465;

pub const OP_VPSLLVQ: u32 = 466;

pub const OP_VPSRLVD: u32 = 467;

pub const OP_VPSRLVQ: u32 = 468;

pub const OP_VPSRAVD: u32 = 469;

pub const OP_VPMASKMOVD: u32 = 470;

pub const OP_VPMASKMOVQ: u32 = 471;

pub const OP_VMASKMOVPS: u32 = 472;

pub const OP_VMASKMOVPD: u32 = 473;

pub const OP_VPGATHERDD: u32 = 474;

pub const OP_VPGATHERDQ: u32 = 475;

pub const OP_VPGATHERQD: u32 = 476;

pub const OP_VPGATHERQQ: u32 = 477;

pub const OP_VGATHERDPS: u32 = 478;

pub const OP_VGATHERDPD: u32 = 479;

pub const OP_VGATHERQPS: u32 = 480;

pub const OP_VGATHERQPD: u32 = 481;

pub const OP_VFMA_FIRST: u32 = 482;

pub const OP_VFMA_LAST: u32 = 541;

pub const OP_ANDN: u32 = 542;

pub const OP_BLSR: u32 = 543;

pub const OP_BLSMSK: u32 = 544;

pub const OP_BLSI: u32 = 545;

pub const OP_BZHI: u32 = 546;

pub const OP_BEXTR: u32 = 547;

pub const OP_PDEP: u32 = 548;

pub const OP_PEXT: u32 = 549;

pub const OP_MULX: u32 = 550;

pub const OP_RORX: u32 = 551;

pub const OP_SARX: u32 = 552;

pub const OP_SHLX: u32 = 553;

pub const OP_SHRX: u32 = 554;

pub const OP_MOVBE: u32 = 555;

pub const OP_XSAVE: u32 = 556;

pub const OP_XRSTOR: u32 = 557;

pub const OP_RDRAND: u32 = 558;

pub const OP_SYSENTER: u32 = 559;

pub const OP_COUNT: u32 = 560;

pub const SREG_ES: u32 = 0;

pub const SREG_CS: u32 = 1;

pub const SREG_SS: u32 = 2;

pub const SREG_DS: u32 = 3;

pub const SREG_FS: u32 = 4;

pub const SREG_GS: u32 = 5;

pub const VEX_PRESENT: u64 = 0x01u64;

pub const VEX_L: u64 = 0x02u64;

pub const VEX_W: u64 = 0x04u64;

pub const VEX_NDS: u64 = 0x08u64;

pub const VEX_NDD: u64 = 0x10u64;

pub const VEX_IS4: u64 = 0x20u64;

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

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpKind {
    None = 0,
    Reg = 1,
    Xmm = 2,
    St = 3,
    Mem = 4,
    Imm = 5,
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

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rep {
    None = 0,
    Rep = 1,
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

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cc {
    O = 0,
    No = 1,
    B = 2,
    Ae = 3,
    E = 4,
    Ne = 5,
    Be = 6,
    A = 7,
    S = 8,
    Ns = 9,
    P = 10,
    Np = 11,
    L = 12,
    Ge = 13,
    Le = 14,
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

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Invalid = 0,
    Mov = 1,
    Movzx = 2,
    Movsx = 3,
    Movsxd = 4,
    Lea = 5,
    Xchg = 6,
    Bswap = 7,
    Push = 8,
    Pop = 9,
    Pushf = 10,
    Popf = 11,
    Lahf = 12,
    Sahf = 13,
    Cbw = 14,
    Cwd = 15,
    Cmovcc = 16,
    Setcc = 17,
    Add = 18,
    Adc = 19,
    Sub = 20,
    Sbb = 21,
    And = 22,
    Or = 23,
    Xor = 24,
    Cmp = 25,
    Test = 26,
    Inc = 27,
    Dec = 28,
    Neg = 29,
    Not = 30,
    Mul = 31,
    Imul = 32,
    Div = 33,
    Idiv = 34,
    Shl = 35,
    Shr = 36,
    Sar = 37,
    Rol = 38,
    Ror = 39,
    Rcl = 40,
    Rcr = 41,
    Shld = 42,
    Shrd = 43,
    Bt = 44,
    Bts = 45,
    Btr = 46,
    Btc = 47,
    Bsf = 48,
    Bsr = 49,
    Popcnt = 50,
    Tzcnt = 51,
    Lzcnt = 52,
    Jmp = 53,
    Jcc = 54,
    Jrcxz = 55,
    Loop = 56,
    Loope = 57,
    Loopne = 58,
    Call = 59,
    Ret = 60,
    Iret = 61,
    Jmpf = 62,
    Callf = 63,
    Retf = 64,
    Movseg = 65,
    Leave = 66,
    Int3 = 67,
    Int = 68,
    Ud2 = 69,
    Hlt = 70,
    Movs = 71,
    Stos = 72,
    Lods = 73,
    Scas = 74,
    Cmps = 75,
    Xadd = 76,
    Cmpxchg = 77,
    Cmpxchgxb = 78,
    Clc = 79,
    Stc = 80,
    Cmc = 81,
    Cld = 82,
    Std = 83,
    Syscall = 84,
    Cpuid = 85,
    Rdtsc = 86,
    Rdtscp = 87,
    Pause = 88,
    Nop = 89,
    Mfence = 90,
    Lfence = 91,
    Sfence = 92,
    Xgetbv = 93,
    Sgdt = 94,
    Sidt = 95,
    Fxsave = 96,
    Fxrstor = 97,
    Ldmxcsr = 98,
    Stmxcsr = 99,
    Prefetch = 100,
    Clflush = 101,
    Emms = 102,
    X87First = 103,
    Fld = 104,
    Fst = 105,
    Fstp = 106,
    Fild = 107,
    Fist = 108,
    Fistp = 109,
    Fldcw = 110,
    Fnstcw = 111,
    Fnstsw = 112,
    Fnstenv = 113,
    Fldenv = 114,
    Fxch = 115,
    Fchs = 116,
    Fabs = 117,
    Fadd = 118,
    Faddp = 119,
    Fiadd = 120,
    Fsub = 121,
    Fsubr = 122,
    Fsubp = 123,
    Fsubrp = 124,
    Fisub = 125,
    Fisubr = 126,
    Fmul = 127,
    Fmulp = 128,
    Fimul = 129,
    Fdiv = 130,
    Fdivr = 131,
    Fdivp = 132,
    Fdivrp = 133,
    Fidiv = 134,
    Fidivr = 135,
    Fcom = 136,
    Fcomp = 137,
    Fcompp = 138,
    Fcomi = 139,
    Fcomip = 140,
    Fucom = 141,
    Fucomp = 142,
    Fucompp = 143,
    Fucomi = 144,
    Fucomip = 145,
    Fcmovcc = 146,
    Ftst = 147,
    Fldz = 148,
    Fld1 = 149,
    Fldpi = 150,
    Fldl2E = 151,
    Fldl2T = 152,
    Fldlg2 = 153,
    Fldln2 = 154,
    Fsqrt = 155,
    Frndint = 156,
    F2Xm1 = 157,
    Fyl2X = 158,
    Fptan = 159,
    Fpatan = 160,
    Fprem = 161,
    Fprem1 = 162,
    Fscale = 163,
    Fsin = 164,
    Fcos = 165,
    Fsincos = 166,
    Fninit = 167,
    Fnclex = 168,
    Ffree = 169,
    Fincstp = 170,
    Fdecstp = 171,
    Fwait = 172,
    Ficom = 173,
    Ficomp = 174,
    Fisttp = 175,
    Fbld = 176,
    Fbstp = 177,
    Fxam = 178,
    Fxtract = 179,
    Fyl2Xp1 = 180,
    Fnsave = 181,
    Frstor = 182,
    Ffreep = 183,
    SseFirst = 184,
    Movups = 185,
    Movaps = 186,
    Movdqa = 187,
    Movdqu = 188,
    Movss = 189,
    Movsdx = 190,
    Movd = 191,
    Movqx = 192,
    Movlps = 193,
    Movhps = 194,
    Movlhps = 195,
    Movhlps = 196,
    Movmskps = 197,
    Movmskpd = 198,
    Pmovmskb = 199,
    Movshdup = 200,
    Movsldup = 201,
    Movddup = 202,
    Movnti = 203,
    Addps = 204,
    Addpd = 205,
    Addss = 206,
    Addsd = 207,
    Subps = 208,
    Subpd = 209,
    Subss = 210,
    Subsd = 211,
    Mulps = 212,
    Mulpd = 213,
    Mulss = 214,
    Mulsd = 215,
    Divps = 216,
    Divpd = 217,
    Divss = 218,
    Divsd = 219,
    Minps = 220,
    Minpd = 221,
    Minss = 222,
    Minsd = 223,
    Maxps = 224,
    Maxpd = 225,
    Maxss = 226,
    Maxsd = 227,
    Sqrtps = 228,
    Sqrtpd = 229,
    Sqrtss = 230,
    Sqrtsd = 231,
    Haddps = 232,
    Haddpd = 233,
    Hsubps = 234,
    Hsubpd = 235,
    Addsubps = 236,
    Addsubpd = 237,
    Rsqrtps = 238,
    Rsqrtss = 239,
    Rcpps = 240,
    Rcpss = 241,
    Andps = 242,
    Andnps = 243,
    Orps = 244,
    Xorps = 245,
    Pand = 246,
    Pandn = 247,
    Por = 248,
    Pxor = 249,
    Cmpps = 250,
    Cmppd = 251,
    Cmpss = 252,
    Cmpsdx = 253,
    Comiss = 254,
    Comisd = 255,
    Ucomiss = 256,
    Ucomisd = 257,
    Pcmpeqb = 258,
    Pcmpeqw = 259,
    Pcmpeqd = 260,
    Pcmpeqq = 261,
    Pcmpgtb = 262,
    Pcmpgtw = 263,
    Pcmpgtd = 264,
    Pcmpgtq = 265,
    Cvtsi2Ss = 266,
    Cvtsi2Sd = 267,
    Cvtss2Si = 268,
    Cvtsd2Si = 269,
    Cvttss2Si = 270,
    Cvttsd2Si = 271,
    Cvtss2Sd = 272,
    Cvtsd2Ss = 273,
    Cvtps2Pd = 274,
    Cvtpd2Ps = 275,
    Cvtdq2Ps = 276,
    Cvtps2Dq = 277,
    Cvttps2Dq = 278,
    Cvtdq2Pd = 279,
    Cvtpd2Dq = 280,
    Cvttpd2Dq = 281,
    Paddb = 282,
    Paddw = 283,
    Paddd = 284,
    Paddq = 285,
    Psubb = 286,
    Psubw = 287,
    Psubd = 288,
    Psubq = 289,
    Paddsb = 290,
    Paddsw = 291,
    Paddusb = 292,
    Paddusw = 293,
    Psubsb = 294,
    Psubsw = 295,
    Psubusb = 296,
    Psubusw = 297,
    Pmullw = 298,
    Pmulld = 299,
    Pmulhw = 300,
    Pmulhuw = 301,
    Pmuludq = 302,
    Pmaddwd = 303,
    Pavgb = 304,
    Pavgw = 305,
    Pmaxub = 306,
    Pmaxsw = 307,
    Pminub = 308,
    Pminsw = 309,
    Pmaxsb = 310,
    Pmaxsd = 311,
    Pmaxuw = 312,
    Pmaxud = 313,
    Pminsb = 314,
    Pminsd = 315,
    Pminuw = 316,
    Pminud = 317,
    Psadbw = 318,
    Pabsb = 319,
    Pabsw = 320,
    Pabsd = 321,
    Packsswb = 322,
    Packssdw = 323,
    Packuswb = 324,
    Packusdw = 325,
    Punpcklbw = 326,
    Punpcklwd = 327,
    Punpckldq = 328,
    Punpcklqdq = 329,
    Punpckhbw = 330,
    Punpckhwd = 331,
    Punpckhdq = 332,
    Punpckhqdq = 333,
    Pshufd = 334,
    Pshuflw = 335,
    Pshufhw = 336,
    Pshufb = 337,
    Phaddw = 338,
    Phaddd = 339,
    Phaddsw = 340,
    Phsubw = 341,
    Phsubd = 342,
    Phsubsw = 343,
    Psignb = 344,
    Psignw = 345,
    Psignd = 346,
    Pmaddubsw = 347,
    Pmulhrsw = 348,
    Palignr = 349,
    Shufps = 350,
    Shufpd = 351,
    Unpcklps = 352,
    Unpckhps = 353,
    Unpcklpd = 354,
    Unpckhpd = 355,
    Psllw = 356,
    Pslld = 357,
    Psllq = 358,
    Psrlw = 359,
    Psrld = 360,
    Psrlq = 361,
    Psraw = 362,
    Psrad = 363,
    Pslldq = 364,
    Psrldq = 365,
    Pextrb = 366,
    Pextrw = 367,
    Pextrd = 368,
    Pextrq = 369,
    Pinsrb = 370,
    Pinsrw = 371,
    Pinsrd = 372,
    Pinsrq = 373,
    Extractps = 374,
    Insertps = 375,
    Ptest = 376,
    Pmovzxbw = 377,
    Pmovzxbd = 378,
    Pmovzxbq = 379,
    Pmovzxwd = 380,
    Pmovzxwq = 381,
    Pmovzxdq = 382,
    Pmovsxbw = 383,
    Pmovsxbd = 384,
    Pmovsxbq = 385,
    Pmovsxwd = 386,
    Pmovsxwq = 387,
    Pmovsxdq = 388,
    Roundps = 389,
    Roundpd = 390,
    Roundss = 391,
    Roundsd = 392,
    Pblendw = 393,
    Blendps = 394,
    Blendpd = 395,
    Blendvps = 396,
    Blendvpd = 397,
    Pblendvb = 398,
    Aesenc = 399,
    Aesenclast = 400,
    Aesdec = 401,
    Aesdeclast = 402,
    Aesimc = 403,
    Aeskeygenassist = 404,
    Pclmulqdq = 405,
    Pusha = 406,
    Popa = 407,
    Pushseg = 408,
    Popseg = 409,
    Daa = 410,
    Das = 411,
    Aaa = 412,
    Aas = 413,
    Aam = 414,
    Aad = 415,
    Bound = 416,
    Les = 417,
    Lds = 418,
    Into = 419,
    Salc = 420,
    Pmuldq = 421,
    Mpsadbw = 422,
    Phminposuw = 423,
    Dpps = 424,
    Dppd = 425,
    Crc32 = 426,
    Pcmpestrm = 427,
    Pcmpestri = 428,
    Pcmpistrm = 429,
    Pcmpistri = 430,
    Movfromseg = 431,
    Vbroadcastss = 432,
    Vbroadcastsd = 433,
    Vbroadcastf128 = 434,
    Vpermilps = 435,
    Vpermilpd = 436,
    Vtestps = 437,
    Vtestpd = 438,
    Vcvtph2Ps = 439,
    Vcvtps2Ph = 440,
    Vinsertf128 = 441,
    Vextractf128 = 442,
    Vperm2F128 = 443,
    Vzeroupper = 444,
    Vzeroall = 445,
    Cvtpi2Ps = 446,
    Cvtpi2Pd = 447,
    Cvtps2Pi = 448,
    Cvttps2Pi = 449,
    Cvtpd2Pi = 450,
    Cvttpd2Pi = 451,
    Vpbroadcastb = 452,
    Vpbroadcastw = 453,
    Vpbroadcastd = 454,
    Vpbroadcastq = 455,
    Vbroadcasti128 = 456,
    Vinserti128 = 457,
    Vextracti128 = 458,
    Vperm2I128 = 459,
    Vpblendd = 460,
    Vpermd = 461,
    Vpermps = 462,
    Vpermq = 463,
    Vpermpd = 464,
    Vpsllvd = 465,
    Vpsllvq = 466,
    Vpsrlvd = 467,
    Vpsrlvq = 468,
    Vpsravd = 469,
    Vpmaskmovd = 470,
    Vpmaskmovq = 471,
    Vmaskmovps = 472,
    Vmaskmovpd = 473,
    Vpgatherdd = 474,
    Vpgatherdq = 475,
    Vpgatherqd = 476,
    Vpgatherqq = 477,
    Vgatherdps = 478,
    Vgatherdpd = 479,
    Vgatherqps = 480,
    Vgatherqpd = 481,
    VfmaFirst = 482,
    VfmaLast = 541,
    Andn = 542,
    Blsr = 543,
    Blsmsk = 544,
    Blsi = 545,
    Bzhi = 546,
    Bextr = 547,
    Pdep = 548,
    Pext = 549,
    Mulx = 550,
    Rorx = 551,
    Sarx = 552,
    Shlx = 553,
    Shrx = 554,
    Movbe = 555,
    Xsave = 556,
    Xrstor = 557,
    Rdrand = 558,
    Sysenter = 559,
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

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sreg {
    Es = 0,
    Cs = 1,
    Ss = 2,
    Ds = 3,
    Fs = 4,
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

/// # Safety
///
/// `insn` must point to a valid `X86Insn`.
pub unsafe fn insn_has_mmx(insn: *const X86Insn) -> i32 {
    // SAFETY: caller guarantees `insn` is valid.
    let insn = unsafe { &*insn };
    insn.ops[..insn.nops as usize]
        .iter()
        .any(|op| u32::from(op.kind) == OPK_MMX) as i32
}

/// Operand register value meaning "no register" (C `OCERZ_REG_NONE`).
const REG_NONE: u8 = 0xff;

/// Decode result: `OCERZ_OK` as `Ok`, the error codes as `Err`.
type R = Result<(), i32>;

/// The code window is a slice, so `p`/`end`/`base` of the C
/// become one position.
struct DecState<'a> {
    code: &'a [u8],
    pos: usize,
    rip: u64,
    out: *mut X86Insn,
    has_66: bool,
    rep: u8,
    mand: u8,
    rex_present: bool,
    rex_w: bool,
    rex_r: bool,
    rex_x: bool,
    rex_b: bool,
    mode32: bool,
    addr16: bool,
    vex: bool,
    vex_l: bool,
    vex_w: bool,
    vex_vvvv: u8,
    riprel: bool,
}

impl DecState<'_> {
    /// The instruction being filled in.  `out` is the caller's exclusive `&mut X86Insn` for the
    /// whole decode and is never part of the `DecState` itself, so this reference does not alias
    /// any borrow of `self`.
    fn insn<'o>(&mut self) -> &'o mut X86Insn {
        // SAFETY: `out` was made from a live `&mut X86Insn` in `decode_mode`, which outlives every
        // `DecState` and is only reached through here.
        unsafe { &mut *self.out }
    }
}

const MAND_NONE: u8 = 0;
const MAND_66: u8 = 1;
const MAND_F3: u8 = 2;
const MAND_F2: u8 = 3;

fn fetch8(s: &mut DecState) -> Result<u8, i32> {
    match s.code.get(s.pos) {
        Some(&b) => {
            s.pos += 1;
            Ok(b)
        }
        None => Err(ETRUNC),
    }
}

fn fetch16(s: &mut DecState) -> Result<u16, i32> {
    match s.code.get(s.pos..s.pos + 2) {
        Some(b) => {
            s.pos += 2;
            Ok(u16::from_le_bytes([b[0], b[1]]))
        }
        None => Err(ETRUNC),
    }
}

fn fetch32(s: &mut DecState) -> Result<u32, i32> {
    match s.code.get(s.pos..s.pos + 4) {
        Some(b) => {
            s.pos += 4;
            Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }
        None => Err(ETRUNC),
    }
}

fn fetch64(s: &mut DecState) -> Result<u64, i32> {
    match s.code.get(s.pos..s.pos + 8) {
        Some(b) => {
            s.pos += 8;
            Ok(u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
        }
        None => Err(ETRUNC),
    }
}

fn set_reg(op: &mut X86Operand, reg: i32, size: i32) {
    op.kind = OPK_REG as u8;
    op.reg = reg as u8;
    op.size = size as u8;
    op.high8 = 0;
    op.base = REG_NONE;
    op.index = REG_NONE;
    op.scale = 0;
    op.riprel = 0;
    op.disp = 0;
    op.imm = 0;
}

fn set_reg8(s: &DecState, op: &mut X86Operand, enc: i32) {
    op.kind = OPK_REG as u8;
    op.size = 1;
    op.base = REG_NONE;
    op.index = REG_NONE;
    op.scale = 0;
    op.riprel = 0;
    op.disp = 0;
    op.imm = 0;
    if !s.rex_present && (4..=7).contains(&enc) {
        op.reg = (enc - 4) as u8;
        op.high8 = 1;
    } else {
        op.reg = enc as u8;
        op.high8 = 0;
    }
}

fn set_xmm(op: &mut X86Operand, reg: i32, size: i32) {
    op.kind = OPK_XMM as u8;
    op.reg = reg as u8;
    op.size = size as u8;
    op.high8 = 0;
    op.base = REG_NONE;
    op.index = REG_NONE;
    op.scale = 0;
    op.riprel = 0;
    op.disp = 0;
    op.imm = 0;
}

fn set_mmx(op: &mut X86Operand, reg: i32) {
    set_xmm(op, reg & 7, 8);
    op.kind = OPK_MMX as u8;
}

fn set_st(op: &mut X86Operand, i: i32) {
    op.kind = OPK_ST as u8;
    op.reg = i as u8;
    op.size = 10;
    op.high8 = 0;
    op.base = REG_NONE;
    op.index = REG_NONE;
    op.scale = 0;
    op.riprel = 0;
    op.disp = 0;
    op.imm = 0;
}

fn set_imm(op: &mut X86Operand, imm: u64, size: i32) {
    op.kind = OPK_IMM as u8;
    op.reg = 0;
    op.size = size as u8;
    op.high8 = 0;
    op.base = REG_NONE;
    op.index = REG_NONE;
    op.scale = 0;
    op.riprel = 0;
    op.disp = 0;
    op.imm = imm;
}

fn read_imm8s(s: &mut DecState, op: &mut X86Operand, size: i32) -> R {
    let b = fetch8(s)?;
    set_imm(op, sext(u64::from(b), 1) as u64, size);
    Ok(())
}

fn read_imm16(s: &mut DecState, op: &mut X86Operand) -> R {
    let w = fetch16(s)?;
    set_imm(op, u64::from(w), 2);
    Ok(())
}

fn read_imm32s(s: &mut DecState, op: &mut X86Operand, size: i32) -> R {
    let d = fetch32(s)?;
    set_imm(op, sext(u64::from(d), 4) as u64, size);
    Ok(())
}

fn read_imm_sized(s: &mut DecState, op: &mut X86Operand, opsize: i32) -> R {
    if opsize == 2 {
        return read_imm16(s, op);
    }
    read_imm32s(s, op, opsize)
}

fn read_imm64(s: &mut DecState, op: &mut X86Operand) -> R {
    let q = fetch64(s)?;
    set_imm(op, q, 8);
    Ok(())
}

fn cur_len(s: &DecState) -> i32 {
    s.pos as i32
}

#[derive(Clone, Copy, Default)]
struct ModRm {
    mod_: i32,
    reg: i32,
    rm: i32,
    mem: X86Operand,
}

fn decode_modrm16(s: &mut DecState, m: &mut ModRm, rm: i32) -> R {
    use crate::cpu::{RBP, RBX, RDI, RSI};
    const BASE16: [u8; 8] = [
        RBX as u8, RBX as u8, RBP as u8, RBP as u8, RSI as u8, RDI as u8, RBP as u8, RBX as u8,
    ];
    const INDEX16: [u8; 8] = [
        RSI as u8, RDI as u8, RSI as u8, RDI as u8, REG_NONE, REG_NONE, REG_NONE, REG_NONE,
    ];

    if m.mod_ == 0 && rm == 6 {
        let d16 = fetch16(s)?;
        m.mem.disp = sext(u64::from(d16), 2);
        return Ok(());
    }

    m.mem.base = BASE16[rm as usize];
    m.mem.index = INDEX16[rm as usize];
    if m.mod_ == 1 {
        let d8 = fetch8(s)?;
        m.mem.disp = sext(u64::from(d8), 1);
    } else if m.mod_ == 2 {
        let d16 = fetch16(s)?;
        m.mem.disp = sext(u64::from(d16), 2);
    }
    Ok(())
}

/// Returns the decoded ModRM; `mem` is the memory
/// operand when `mod != 3`.
fn decode_modrm(s: &mut DecState, mem_size: i32) -> Result<ModRm, i32> {
    let mut m = ModRm::default();
    let b = fetch8(s)?;
    m.mod_ = i32::from((b >> 6) & 3);
    m.reg = i32::from((b >> 3) & 7) | if s.rex_r { 8 } else { 0 };
    let rm = i32::from(b & 7);

    if m.mod_ == 3 {
        m.rm = rm | if s.rex_b { 8 } else { 0 };
        m.mem.kind = OPK_NONE as u8;
        return Ok(m);
    }

    {
        let mo = &mut m.mem;
        mo.kind = OPK_MEM as u8;
        mo.reg = 0;
        mo.size = mem_size as u8;
        mo.high8 = 0;
        mo.base = REG_NONE;
        mo.index = REG_NONE;
        mo.scale = 0;
        mo.riprel = 0;
        mo.disp = 0;
        mo.imm = 0;
    }
    m.rm = -1;

    if s.addr16 {
        decode_modrm16(s, &mut m, rm)?;
        return Ok(m);
    }

    let mut base: i32 = -1;
    let mut has_disp8 = false;
    let mut has_disp32 = false;
    let mut riprel = false;

    if rm == 4 {
        let sib = fetch8(s)?;
        let scale = (sib >> 6) & 3;
        let index = i32::from((sib >> 3) & 7) | if s.rex_x { 8 } else { 0 };
        let sbase = i32::from(sib & 7) | if s.rex_b { 8 } else { 0 };
        m.mem.scale = scale;
        if ((sib >> 3) & 7) == 4 && !s.rex_x {
            m.mem.index = REG_NONE;
        } else {
            m.mem.index = index as u8;
        }
        if (sib & 7) == 5 && m.mod_ == 0 {
            m.mem.base = REG_NONE;
            has_disp32 = true;
        } else {
            base = sbase;
        }
    } else if rm == 5 && m.mod_ == 0 {
        riprel = !s.mode32;
        has_disp32 = true;
    } else {
        base = rm | if s.rex_b { 8 } else { 0 };
    }

    if m.mod_ == 1 {
        has_disp8 = true;
    } else if m.mod_ == 2 {
        has_disp32 = true;
    }

    if base >= 0 {
        m.mem.base = base as u8;
    }

    let mut disp: i64 = 0;
    if has_disp8 {
        let d8 = fetch8(s)?;
        disp = sext(u64::from(d8), 1);
    } else if has_disp32 {
        let d32 = fetch32(s)?;
        disp = sext(u64::from(d32), 4);
    }

    if riprel {
        s.riprel = true;
        m.mem.riprel = 1;
        m.mem.base = REG_NONE;
        m.mem.index = REG_NONE;
        m.mem.disp = disp;
    } else {
        m.mem.disp = disp;
    }
    Ok(m)
}

fn fixup_riprel(s: &mut DecState) {
    let len = cur_len(s);
    let rip = s.rip;
    let o = s.insn();
    for i in 0..o.nops as usize {
        let op = &mut o.ops[i];
        if u32::from(op.kind) == OPK_MEM && op.riprel != 0 {
            op.disp = rip.wrapping_add(len as u64).wrapping_add(op.disp as u64) as i64;
        }
    }
}

fn modrm_to_reg(m: &ModRm, op: &mut X86Operand, size: i32) {
    set_reg(op, m.rm, size);
}

fn modrm_to_xmm(m: &ModRm, op: &mut X86Operand, size: i32) {
    set_xmm(op, m.rm, size);
}

fn rm_is_reg(m: &ModRm) -> bool {
    m.mod_ == 3
}

fn place_rm(m: &ModRm, op: &mut X86Operand, size: i32, gpr: bool) {
    if rm_is_reg(m) {
        if gpr {
            modrm_to_reg(m, op, size);
        } else {
            modrm_to_xmm(m, op, size);
        }
    } else {
        *op = m.mem;
        op.size = size as u8;
    }
}

fn place_rm8(s: &DecState, m: &ModRm, op: &mut X86Operand) {
    if rm_is_reg(m) {
        set_reg8(s, op, m.rm);
    } else {
        *op = m.mem;
        op.size = 1;
    }
}

fn opsize_default(s: &DecState) -> i32 {
    if s.rex_w {
        return 8;
    }
    if s.has_66 {
        return 2;
    }
    4
}

fn opsize_stack(s: &DecState) -> i32 {
    if s.has_66 {
        return 2;
    }
    if s.mode32 { 4 } else { 8 }
}

fn opsize_stack_implicit(s: &DecState) -> i32 {
    if !s.mode32 {
        return 8;
    }
    if s.has_66 { 2 } else { 4 }
}

fn opsize_nearbranch(s: &DecState) -> i32 {
    if !s.mode32 {
        return 8;
    }
    if s.has_66 { 2 } else { 4 }
}

fn set_op(s: &mut DecState, op: u32) {
    s.insn().op = op as u16;
}

fn alu_op_for(idx: i32) -> u32 {
    match idx {
        0 => OP_ADD,
        1 => OP_OR,
        2 => OP_ADC,
        3 => OP_SBB,
        4 => OP_AND,
        5 => OP_SUB,
        6 => OP_XOR,
        _ => OP_CMP,
    }
}

fn shift_op_for(idx: i32) -> u32 {
    match idx {
        0 => OP_ROL,
        1 => OP_ROR,
        2 => OP_RCL,
        3 => OP_RCR,
        4 => OP_SHL,
        5 => OP_SHR,
        6 => OP_SHL,
        _ => OP_SAR,
    }
}

fn alu_rm_r(s: &mut DecState, idx: i32, byte_form: bool, reg_is_dst: bool) -> R {
    let size = if byte_form { 1 } else { opsize_default(s) };
    let m = decode_modrm(s, size)?;
    set_op(s, alu_op_for(idx));
    let o = s.insn();
    o.opsize = size as u8;
    o.nops = 2;
    if reg_is_dst {
        if byte_form {
            set_reg8(s, &mut o.ops[0], m.reg);
            place_rm8(s, &m, &mut o.ops[1]);
        } else {
            set_reg(&mut o.ops[0], m.reg, size);
            place_rm(&m, &mut o.ops[1], size, true);
        }
    } else if byte_form {
        place_rm8(s, &m, &mut o.ops[0]);
        set_reg8(s, &mut o.ops[1], m.reg);
    } else {
        place_rm(&m, &mut o.ops[0], size, true);
        set_reg(&mut o.ops[1], m.reg, size);
    }
    Ok(())
}

fn alu_acc_imm(s: &mut DecState, idx: i32, byte_form: bool) -> R {
    let size = if byte_form { 1 } else { opsize_default(s) };
    set_op(s, alu_op_for(idx));
    let o = s.insn();
    o.opsize = size as u8;
    o.nops = 2;
    if byte_form {
        set_reg8(s, &mut o.ops[0], 0);
    } else {
        set_reg(&mut o.ops[0], 0, size);
    }
    if byte_form {
        return read_imm8s(s, &mut o.ops[1], 1);
    }
    read_imm_sized(s, &mut o.ops[1], size)
}

fn set_cc_from_low(s: &mut DecState, lo4: i32) {
    s.insn().cc = lo4 as u8;
}

fn branch_rel(s: &mut DecState, op: u32, rel_size: i32, lo4_for_cc: i32) -> R {
    let mut tmp = X86Operand::default();
    let osize = opsize_nearbranch(s);
    if rel_size == 1 {
        read_imm8s(s, &mut tmp, 8)?;
    } else if osize == 2 {
        let w = fetch16(s)?;
        set_imm(&mut tmp, sext(u64::from(w), 2) as u64, 2);
    } else {
        read_imm32s(s, &mut tmp, 8)?;
    }
    set_op(s, op);
    s.insn().opsize = osize as u8;
    if lo4_for_cc >= 0 {
        set_cc_from_low(s, lo4_for_cc);
    }
    let mut target = s.rip.wrapping_add(cur_len(s) as u64).wrapping_add(tmp.imm);
    if osize == 4 {
        target &= 0xffff_ffff;
    } else if osize == 2 {
        target &= 0xffff;
    }
    let o = s.insn();
    set_imm(&mut o.ops[0], target, osize);
    o.nops = 1;
    Ok(())
}

fn decode_vex(s: &mut DecState, op: u8) -> R {
    let p1 = fetch8(s)?;
    let mut map = 1;
    let mut w = false;
    let p2;
    if op == 0xc4 {
        p2 = fetch8(s)?;
        s.rex_r = (p1 >> 7) & 1 == 0;
        s.rex_x = (p1 >> 6) & 1 == 0;
        s.rex_b = (p1 >> 5) & 1 == 0;
        map = p1 & 0x1f;
        w = (p2 >> 7) & 1 != 0;
    } else {
        s.rex_r = (p1 >> 7) & 1 == 0;
        s.rex_x = false;
        s.rex_b = false;
        p2 = p1;
    }
    s.rex_present = true;
    s.rex_w = w;
    s.vex = true;
    s.vex_w = w;
    s.vex_l = (p2 >> 2) & 1 != 0;
    s.vex_vvvv = (!p2 >> 3) & 0xf;
    let pp = p2 & 3;
    s.mand = match pp {
        0 => MAND_NONE,
        1 => MAND_66,
        2 => MAND_F3,
        _ => MAND_F2,
    };
    s.has_66 = pp == 1;
    s.rep = match pp {
        2 => REP_REP as u8,
        3 => REP_REPNE as u8,
        _ => REP_NONE as u8,
    };
    match map {
        1 => {
            let op2 = fetch8(s)?;
            decode_0f(s, op2)?;
        }
        2 => decode_0f38(s)?,
        3 => decode_0f3a(s)?,
        _ => return Err(EUNDEF),
    }
    vex_finish(s)
}

fn vex_finish(s: &mut DecState) -> R {
    let vex_l = s.vex_l;
    let vex_w = s.vex_w;
    let vvvv = s.vex_vvvv;
    let o = s.insn();
    o.vex = (VEX_PRESENT | if vex_l { VEX_L } else { 0 } | if vex_w { VEX_W } else { 0 }) as u8;
    o.vvvv = vvvv;
    let nds = VEX_NDS as u8;
    match u32::from(o.op) {
        OP_ADDPS | OP_ADDPD | OP_ADDSS | OP_ADDSD | OP_SUBPS | OP_SUBPD | OP_SUBSS | OP_SUBSD | OP_MULPS | OP_MULPD
        | OP_MULSS | OP_MULSD | OP_DIVPS | OP_DIVPD | OP_DIVSS | OP_DIVSD | OP_MINPS | OP_MINPD | OP_MINSS
        | OP_MINSD | OP_MAXPS | OP_MAXPD | OP_MAXSS | OP_MAXSD | OP_SQRTSS | OP_SQRTSD | OP_RSQRTSS | OP_RCPSS
        | OP_HADDPS | OP_HADDPD | OP_HSUBPS | OP_HSUBPD | OP_ADDSUBPS | OP_ADDSUBPD | OP_ANDPS | OP_ANDNPS
        | OP_ORPS | OP_XORPS | OP_PAND | OP_PANDN | OP_POR | OP_PXOR | OP_CMPPS | OP_CMPPD | OP_CMPSS | OP_CMPSDX
        | OP_PCMPEQB | OP_PCMPEQW | OP_PCMPEQD | OP_PCMPEQQ | OP_PCMPGTB | OP_PCMPGTW | OP_PCMPGTD | OP_PCMPGTQ
        | OP_CVTSI2SS | OP_CVTSI2SD | OP_CVTSS2SD | OP_CVTSD2SS | OP_PADDB | OP_PADDW | OP_PADDD | OP_PADDQ
        | OP_PSUBB | OP_PSUBW | OP_PSUBD | OP_PSUBQ | OP_PADDSB | OP_PADDSW | OP_PADDUSB | OP_PADDUSW | OP_PSUBSB
        | OP_PSUBSW | OP_PSUBUSB | OP_PSUBUSW | OP_PMULLW | OP_PMULLD | OP_PMULHW | OP_PMULHUW | OP_PMULUDQ
        | OP_PMULDQ | OP_PMADDWD | OP_PAVGB | OP_PAVGW | OP_PMAXUB | OP_PMAXSW | OP_PMINUB | OP_PMINSW | OP_PMAXSB
        | OP_PMAXSD | OP_PMAXUW | OP_PMAXUD | OP_PMINSB | OP_PMINSD | OP_PMINUW | OP_PMINUD | OP_PSADBW | OP_PHADDW
        | OP_PHADDD | OP_PHADDSW | OP_PHSUBW | OP_PHSUBD | OP_PHSUBSW | OP_PSIGNB | OP_PSIGNW | OP_PSIGND
        | OP_PMADDUBSW | OP_PMULHRSW | OP_PACKSSWB | OP_PACKSSDW | OP_PACKUSWB | OP_PACKUSDW | OP_PUNPCKLBW
        | OP_PUNPCKLWD | OP_PUNPCKLDQ | OP_PUNPCKLQDQ | OP_PUNPCKHBW | OP_PUNPCKHWD | OP_PUNPCKHDQ | OP_PUNPCKHQDQ
        | OP_PSHUFB | OP_PALIGNR | OP_SHUFPS | OP_SHUFPD | OP_UNPCKLPS | OP_UNPCKHPS | OP_UNPCKLPD | OP_UNPCKHPD
        | OP_PINSRB | OP_PINSRW | OP_PINSRD | OP_PINSRQ | OP_INSERTPS | OP_PBLENDW | OP_BLENDPS | OP_BLENDPD
        | OP_ROUNDSS | OP_ROUNDSD | OP_DPPS | OP_DPPD | OP_MPSADBW | OP_PCLMULQDQ | OP_AESENC | OP_AESENCLAST
        | OP_AESDEC | OP_AESDECLAST | OP_MOVLHPS | OP_MOVHLPS | OP_VINSERTF128 | OP_VPERM2F128 | OP_VINSERTI128
        | OP_VPERM2I128 | OP_VPBLENDD | OP_VPERMD | OP_VPERMPS | OP_VPSLLVD | OP_VPSLLVQ | OP_VPSRLVD | OP_VPSRLVQ
        | OP_VPSRAVD | OP_VPMASKMOVD | OP_VPMASKMOVQ | OP_VMASKMOVPS | OP_VMASKMOVPD => {
            o.vex |= nds;
        }
        OP_VPERMILPS | OP_VPERMILPD => {
            if u32::from(o.ops[2].kind) != OPK_IMM {
                o.vex |= nds;
            }
        }
        OP_MOVSS | OP_MOVSDX => {
            if u32::from(o.ops[0].kind) == OPK_XMM && u32::from(o.ops[1].kind) == OPK_XMM {
                o.vex |= nds;
            }
        }
        OP_MOVLPS | OP_MOVHPS => {
            if u32::from(o.ops[0].kind) == OPK_XMM {
                o.vex |= nds;
            }
        }
        OP_PSLLW | OP_PSLLD | OP_PSLLQ | OP_PSRLW | OP_PSRLD | OP_PSRLQ | OP_PSRAW | OP_PSRAD | OP_PSLLDQ
        | OP_PSRLDQ => {
            if u32::from(o.ops[1].kind) == OPK_IMM {
                o.ops[2] = o.ops[0];
                set_xmm(&mut o.ops[0], i32::from(vvvv), 16);
                o.nops = 3;
                o.vex |= VEX_NDD as u8;
            } else {
                o.vex |= nds;
            }
        }
        OP_BLENDVPS | OP_BLENDVPD | OP_PBLENDVB => {
            o.vex |= nds | VEX_IS4 as u8;
        }
        OP_VPBROADCASTB => {
            if u32::from(o.ops[1].kind) == OPK_MEM {
                o.ops[1].size = 1;
            }
        }
        OP_VPBROADCASTW => {
            if u32::from(o.ops[1].kind) == OPK_MEM {
                o.ops[1].size = 2;
            }
        }
        OP_VBROADCASTSS | OP_VPBROADCASTD => {
            if u32::from(o.ops[1].kind) == OPK_MEM {
                o.ops[1].size = 4;
            }
        }
        OP_VBROADCASTSD | OP_VPBROADCASTQ => {
            if u32::from(o.ops[1].kind) == OPK_MEM {
                o.ops[1].size = 8;
            }
        }
        OP_VCVTPH2PS => {
            if u32::from(o.ops[1].kind) == OPK_MEM {
                o.ops[1].size = if vex_l { 16 } else { 8 };
            }
        }
        OP_VCVTPS2PH => {
            if u32::from(o.ops[0].kind) == OPK_MEM {
                o.ops[0].size = if vex_l { 16 } else { 8 };
            }
        }
        op => {
            if (OP_VFMA_FIRST..=OP_VFMA_LAST).contains(&op) {
                o.vex |= nds;
            }
        }
    }
    Ok(())
}

const PFX_LEGACY: u8 = 1;

const PFX_REX: u8 = 2;

static PREFIX_KIND: [u8; 256] = {
    let mut t = [0u8; 256];
    t[0x26] = PFX_LEGACY;
    t[0x2e] = PFX_LEGACY;
    t[0x36] = PFX_LEGACY;
    t[0x3e] = PFX_LEGACY;
    let mut i = 0x40;
    while i <= 0x4f {
        t[i] = PFX_REX;
        i += 1;
    }
    t[0x64] = PFX_LEGACY;
    t[0x65] = PFX_LEGACY;
    t[0x66] = PFX_LEGACY;
    t[0x67] = PFX_LEGACY;
    t[0xf0] = PFX_LEGACY;
    t[0xf2] = PFX_LEGACY;
    t[0xf3] = PFX_LEGACY;
    t
};

/// # Safety
///
/// `code` must be null or valid for reading `min(avail, 16)` bytes, and `out` must be valid for
/// writing an `X86Insn`.
pub unsafe fn decode_mode(code: *const u8, avail: usize, rip: u64, out: *mut X86Insn, mode32: i32) -> i32 {
    static SAID: AtomicI32 = AtomicI32::new(0);
    if code.is_null() {
        if SAID.swap(1, Ordering::Relaxed) == 0 {
            diag!(
                "ocerz: DECODE-NULL[{}] rip={:#x} mode32={} avail={} low_base={:#x} top_base={:#x} guest_base={:#x}\n",
                // SAFETY: getpid has no preconditions.
                unsafe { libc::getpid() },
                rip,
                mode32,
                avail,
                crate::mem::LOW_BASE.load(Ordering::Relaxed),
                crate::mem::TOP_BASE.load(Ordering::Relaxed),
                crate::mem::GUEST_BASE.load(Ordering::Relaxed)
            );
        }
        return ETRUNC;
    }
    // SAFETY: `out` is valid for writing an X86Insn per the contract; all-zero is a valid X86Insn.
    unsafe { out.write(X86Insn::default()) };
    {
        // SAFETY: `out` was just initialised and the caller owns it exclusively for this call.
        let o = unsafe { &mut *out };
        o.rip = rip;
        o.mode32 = u8::from(mode32 != 0);
        for op in &mut o.ops {
            op.base = REG_NONE;
            op.index = REG_NONE;
        }
    }

    let window = if avail > 16 { 16 } else { avail };
    // SAFETY: the caller guarantees `window` bytes at `code` are readable.
    let bytes = unsafe { core::slice::from_raw_parts(code, window) };
    let mut p = 0usize;
    let kinds = if mode32 != 0 { PFX_LEGACY } else { PFX_LEGACY | PFX_REX };
    let (mut has_66, mut has_67, mut has_f0, mut last_f23) = (false, false, false, false);
    let mut rep = REP_NONE as u8;
    let mut mand = MAND_NONE;
    let mut seg = crate::cpu::SEG_NONE as u8;
    let mut rex = 0u8;
    loop {
        if p >= bytes.len() {
            return if avail >= 16 { ETOOLONG } else { ETRUNC };
        }
        let b = bytes[p];
        let kind = PREFIX_KIND[b as usize] & kinds;
        if kind == 0 {
            break;
        }
        p += 1;
        if kind == PFX_REX {
            rex = b;
            continue;
        }
        rex = 0;
        match b {
            0x66 => {
                has_66 = true;
                if !last_f23 {
                    mand = MAND_66;
                }
            }
            0x67 => has_67 = true,
            0xf0 => has_f0 = true,
            0xf2 => {
                rep = REP_REPNE as u8;
                mand = MAND_F2;
                last_f23 = true;
            }
            0xf3 => {
                rep = REP_REP as u8;
                mand = MAND_F3;
                last_f23 = true;
            }
            0x64 => seg = crate::cpu::SEG_FS as u8,
            0x65 => seg = crate::cpu::SEG_GS as u8,
            0x26 | 0x2e | 0x36 | 0x3e => seg = crate::cpu::SEG_NONE as u8,
            _ => {}
        }
    }

    let mut s = DecState {
        code: bytes,
        pos: p,
        rip,
        out,
        has_66,
        rep,
        mand,
        rex_present: rex != 0,
        rex_w: (rex >> 3) & 1 != 0,
        rex_r: (rex >> 2) & 1 != 0,
        rex_x: (rex >> 1) & 1 != 0,
        rex_b: rex & 1 != 0,
        mode32: mode32 != 0,
        addr16: false,
        vex: false,
        vex_l: false,
        vex_w: false,
        vex_vvvv: 0,
        riprel: false,
    };
    let o = s.insn();
    o.addrsize = if s.mode32 {
        if has_67 { 2 } else { 4 }
    } else if has_67 {
        4
    } else {
        8
    };
    s.addr16 = o.addrsize == 2;
    o.seg = seg;
    o.lock = u8::from(has_f0);
    o.rep = REP_NONE as u8;

    let r = (|| -> R {
        let op = fetch8(&mut s)?;
        if !s.mode32 && (op == 0xc4 || op == 0xc5) {
            decode_vex(&mut s, op)
        } else if op == 0x0f {
            let op2 = fetch8(&mut s)?;
            if op2 == 0x38 {
                decode_0f38(&mut s)
            } else if op2 == 0x3a {
                decode_0f3a(&mut s)
            } else {
                decode_0f(&mut s, op2)
            }
        } else if (0xd8..=0xdf).contains(&op) {
            decode_x87(&mut s, op)
        } else {
            decode_one_byte(&mut s, op)
        }
    })();

    if let Err(e) = r {
        if e == ETRUNC && avail >= 16 {
            return ETOOLONG;
        }
        return e;
    }

    if s.riprel {
        fixup_riprel(&mut s);
    }

    let len = cur_len(&s);
    if len > 15 {
        return ETOOLONG;
    }
    s.insn().len = len as u8;
    OK
}

fn group1(s: &mut DecState, op: u8) -> R {
    let byte_form = op == 0x80 || op == 0x82;
    let size = if byte_form { 1 } else { opsize_default(s) };
    let m = decode_modrm(s, size)?;
    set_op(s, alu_op_for(m.reg & 7));
    let o = s.insn();
    o.opsize = size as u8;
    o.nops = 2;
    if byte_form {
        place_rm8(s, &m, &mut o.ops[0]);
    } else {
        place_rm(&m, &mut o.ops[0], size, true);
    }
    if op == 0x80 || op == 0x82 {
        return read_imm8s(s, &mut o.ops[1], 1);
    }
    if op == 0x83 {
        return read_imm8s(s, &mut o.ops[1], size);
    }
    read_imm_sized(s, &mut o.ops[1], size)
}

fn group2(s: &mut DecState, op: u8) -> R {
    let byte_form = op == 0xc0 || op == 0xd0 || op == 0xd2;
    let size = if byte_form { 1 } else { opsize_default(s) };
    let m = decode_modrm(s, size)?;
    set_op(s, shift_op_for(m.reg & 7));
    let o = s.insn();
    o.opsize = size as u8;
    o.nops = 2;
    if byte_form {
        place_rm8(s, &m, &mut o.ops[0]);
    } else {
        place_rm(&m, &mut o.ops[0], size, true);
    }
    if op == 0xc0 || op == 0xc1 {
        read_imm8s(s, &mut o.ops[1], 1)
    } else if op == 0xd0 || op == 0xd1 {
        set_imm(&mut o.ops[1], 1, 1);
        Ok(())
    } else {
        set_reg(&mut o.ops[1], crate::cpu::RCX as i32, 1);
        Ok(())
    }
}

fn group3(s: &mut DecState, op: u8) -> R {
    let byte_form = op == 0xf6;
    let size = if byte_form { 1 } else { opsize_default(s) };
    let m = decode_modrm(s, size)?;
    let idx = m.reg & 7;
    let o = s.insn();
    o.opsize = size as u8;
    match idx {
        0 | 1 => {
            set_op(s, OP_TEST);
            o.nops = 2;
            if byte_form {
                place_rm8(s, &m, &mut o.ops[0]);
                return read_imm8s(s, &mut o.ops[1], 1);
            }
            place_rm(&m, &mut o.ops[0], size, true);
            return read_imm_sized(s, &mut o.ops[1], size);
        }
        2 => set_op(s, OP_NOT),
        3 => set_op(s, OP_NEG),
        4 => set_op(s, OP_MUL),
        5 => set_op(s, OP_IMUL),
        6 => set_op(s, OP_DIV),
        _ => set_op(s, OP_IDIV),
    }
    o.nops = 1;
    if byte_form {
        place_rm8(s, &m, &mut o.ops[0]);
    } else {
        place_rm(&m, &mut o.ops[0], size, true);
    }
    Ok(())
}

fn group45(s: &mut DecState, op: u8) -> R {
    if op == 0xfe {
        let m = decode_modrm(s, 1)?;
        let idx = m.reg & 7;
        if idx == 0 {
            set_op(s, OP_INC);
        } else if idx == 1 {
            set_op(s, OP_DEC);
        } else {
            return Err(EUNDEF);
        }
        let o = s.insn();
        o.opsize = 1;
        o.nops = 1;
        place_rm8(s, &m, &mut o.ops[0]);
        return Ok(());
    }

    let size = opsize_default(s);
    let m = decode_modrm(s, size)?;
    let idx = m.reg & 7;
    let o = s.insn();
    match idx {
        0 | 1 => {
            set_op(s, if idx == 0 { OP_INC } else { OP_DEC });
            o.opsize = size as u8;
            o.nops = 1;
            place_rm(&m, &mut o.ops[0], size, true);
            Ok(())
        }
        2 | 4 => {
            let bsize = opsize_nearbranch(s);
            set_op(s, if idx == 2 { OP_CALL } else { OP_JMP });
            o.opsize = bsize as u8;
            o.nops = 1;
            place_rm(&m, &mut o.ops[0], bsize, true);
            Ok(())
        }
        6 => {
            let psize = opsize_stack(s);
            set_op(s, OP_PUSH);
            o.opsize = psize as u8;
            o.nops = 1;
            place_rm(&m, &mut o.ops[0], psize, true);
            Ok(())
        }
        3 | 5 => {
            if rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, if idx == 3 { OP_CALLF } else { OP_JMPF });
            o.opsize = size as u8;
            o.nops = 1;
            place_rm(&m, &mut o.ops[0], size, true);
            Ok(())
        }
        _ => Err(EUNDEF),
    }
}

/// `Ok(None)` is C's `*handled = 0`.
fn decode_i386_only(s: &mut DecState, op: u8) -> Option<R> {
    let o = s.insn();

    if (0x40..=0x4f).contains(&op) {
        let size = opsize_default(s);
        set_op(s, if op < 0x48 { OP_INC } else { OP_DEC });
        o.opsize = size as u8;
        o.nops = 1;
        set_reg(&mut o.ops[0], i32::from(op & 7), size);
        return Some(Ok(()));
    }

    Some(match op {
        0x06 | 0x0e | 0x16 | 0x1e | 0x07 | 0x17 | 0x1f => {
            const SREG_OF: [u8; 4] = [SREG_ES as u8, SREG_CS as u8, SREG_SS as u8, SREG_DS as u8];
            let is_pop = op & 1;
            set_op(s, if is_pop != 0 { OP_POPSEG } else { OP_PUSHSEG });
            o.opsize = opsize_stack(s) as u8;
            o.nops = 1;
            set_imm(&mut o.ops[0], u64::from(SREG_OF[((op >> 3) & 3) as usize]), 1);
            Ok(())
        }
        0x27 => {
            set_op(s, OP_DAA);
            o.opsize = 1;
            o.nops = 0;
            Ok(())
        }
        0x2f => {
            set_op(s, OP_DAS);
            o.opsize = 1;
            o.nops = 0;
            Ok(())
        }
        0x37 => {
            set_op(s, OP_AAA);
            o.opsize = 2;
            o.nops = 0;
            Ok(())
        }
        0x3f => {
            set_op(s, OP_AAS);
            o.opsize = 2;
            o.nops = 0;
            Ok(())
        }
        0x60 => {
            set_op(s, OP_PUSHA);
            o.opsize = opsize_stack(s) as u8;
            o.nops = 0;
            Ok(())
        }
        0x61 => {
            set_op(s, OP_POPA);
            o.opsize = opsize_stack(s) as u8;
            o.nops = 0;
            Ok(())
        }
        0x62 => (|| -> R {
            let size = opsize_default(s);
            let m = decode_modrm(s, size * 2)?;
            if rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, OP_BOUND);
            o.opsize = size as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, size);
            place_rm(&m, &mut o.ops[1], size * 2, true);
            Ok(())
        })(),
        0x82 => group1(s, op),
        0x9a | 0xea => (|| -> R {
            let size = opsize_default(s);
            let mut off = X86Operand::default();
            let mut sel = X86Operand::default();
            read_imm_sized(s, &mut off, size)?;
            read_imm16(s, &mut sel)?;
            set_op(s, if op == 0x9a { OP_CALLF } else { OP_JMPF });
            o.opsize = size as u8;
            o.nops = 2;
            o.ops[0] = sel;
            o.ops[1] = off;
            Ok(())
        })(),
        0xc4 | 0xc5 => (|| -> R {
            let size = opsize_default(s);
            let m = decode_modrm(s, size + 2)?;
            if rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, if op == 0xc4 { OP_LES } else { OP_LDS });
            o.opsize = size as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, size);
            place_rm(&m, &mut o.ops[1], size + 2, true);
            Ok(())
        })(),
        0xce => {
            set_op(s, OP_INTO);
            o.nops = 0;
            Ok(())
        }
        0xd4 | 0xd5 => (|| -> R {
            set_op(s, if op == 0xd4 { OP_AAM } else { OP_AAD });
            o.opsize = 2;
            o.nops = 1;
            let b = fetch8(s)?;
            set_imm(&mut o.ops[0], u64::from(b), 1);
            Ok(())
        })(),
        0xd6 => {
            set_op(s, OP_SALC);
            o.opsize = 1;
            o.nops = 0;
            Ok(())
        }
        _ => return None,
    })
}

fn decode_one_byte(s: &mut DecState, op: u8) -> R {
    if s.mode32
        && let Some(r) = decode_i386_only(s, op)
    {
        return r;
    }

    let o = s.insn();
    match op {
        0x00..=0x3f if (op & 7) < 6 => {
            let hi = i32::from(op >> 3);
            match op & 7 {
                0 => alu_rm_r(s, hi, true, false),
                1 => alu_rm_r(s, hi, false, false),
                2 => alu_rm_r(s, hi, true, true),
                3 => alu_rm_r(s, hi, false, true),
                4 => alu_acc_imm(s, hi, true),
                _ => alu_acc_imm(s, hi, false),
            }
        }
        0x50..=0x57 => {
            let reg = i32::from(op - 0x50) | if s.rex_b { 8 } else { 0 };
            let size = opsize_stack(s);
            set_op(s, OP_PUSH);
            o.opsize = size as u8;
            o.nops = 1;
            set_reg(&mut o.ops[0], reg, size);
            Ok(())
        }
        0x58..=0x5f => {
            let reg = i32::from(op - 0x58) | if s.rex_b { 8 } else { 0 };
            let size = opsize_stack(s);
            set_op(s, OP_POP);
            o.opsize = size as u8;
            o.nops = 1;
            set_reg(&mut o.ops[0], reg, size);
            Ok(())
        }
        0x63 => {
            let dsize = if s.rex_w { 8 } else { 4 };
            let m = decode_modrm(s, 4)?;
            set_op(s, OP_MOVSXD);
            o.opsize = dsize as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, dsize);
            place_rm(&m, &mut o.ops[1], 4, true);
            Ok(())
        }
        0x68 => {
            let size = opsize_stack(s);
            set_op(s, OP_PUSH);
            o.opsize = size as u8;
            o.nops = 1;
            read_imm_sized(s, &mut o.ops[0], size)
        }
        0x6a => {
            let size = opsize_stack(s);
            set_op(s, OP_PUSH);
            o.opsize = size as u8;
            o.nops = 1;
            read_imm8s(s, &mut o.ops[0], size)
        }
        0x69 | 0x6b => {
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            set_op(s, OP_IMUL);
            o.opsize = size as u8;
            o.nops = 3;
            set_reg(&mut o.ops[0], m.reg, size);
            place_rm(&m, &mut o.ops[1], size, true);
            if op == 0x6b {
                return read_imm8s(s, &mut o.ops[2], size);
            }
            read_imm_sized(s, &mut o.ops[2], size)
        }
        0x70..=0x7f => branch_rel(s, OP_JCC, 1, i32::from(op & 0xf)),
        0x80 | 0x81 | 0x83 => group1(s, op),
        0x84 | 0x85 => {
            let byte_form = op == 0x84;
            let size = if byte_form { 1 } else { opsize_default(s) };
            let m = decode_modrm(s, size)?;
            set_op(s, OP_TEST);
            o.opsize = size as u8;
            o.nops = 2;
            if byte_form {
                place_rm8(s, &m, &mut o.ops[0]);
                set_reg8(s, &mut o.ops[1], m.reg);
            } else {
                place_rm(&m, &mut o.ops[0], size, true);
                set_reg(&mut o.ops[1], m.reg, size);
            }
            Ok(())
        }
        0x86 | 0x87 => {
            let byte_form = op == 0x86;
            let size = if byte_form { 1 } else { opsize_default(s) };
            let m = decode_modrm(s, size)?;
            set_op(s, OP_XCHG);
            o.opsize = size as u8;
            o.nops = 2;
            if byte_form {
                place_rm8(s, &m, &mut o.ops[0]);
                set_reg8(s, &mut o.ops[1], m.reg);
            } else {
                place_rm(&m, &mut o.ops[0], size, true);
                set_reg(&mut o.ops[1], m.reg, size);
            }
            Ok(())
        }
        0x88..=0x8b => {
            let byte_form = op == 0x88 || op == 0x8a;
            let reg_is_dst = op == 0x8a || op == 0x8b;
            let size = if byte_form { 1 } else { opsize_default(s) };
            let m = decode_modrm(s, size)?;
            set_op(s, OP_MOV);
            o.opsize = size as u8;
            o.nops = 2;
            if reg_is_dst {
                if byte_form {
                    set_reg8(s, &mut o.ops[0], m.reg);
                    place_rm8(s, &m, &mut o.ops[1]);
                } else {
                    set_reg(&mut o.ops[0], m.reg, size);
                    place_rm(&m, &mut o.ops[1], size, true);
                }
            } else if byte_form {
                place_rm8(s, &m, &mut o.ops[0]);
                set_reg8(s, &mut o.ops[1], m.reg);
            } else {
                place_rm(&m, &mut o.ops[0], size, true);
                set_reg(&mut o.ops[1], m.reg, size);
            }
            Ok(())
        }
        0x8c => {
            let m = decode_modrm(s, 2)?;
            if (m.reg & 7) > 5 {
                return Err(EUNDEF);
            }
            set_op(s, OP_MOVFROMSEG);
            o.nops = 2;
            if rm_is_reg(&m) {
                let size = opsize_default(s);
                o.opsize = size as u8;
                place_rm(&m, &mut o.ops[0], size, true);
            } else {
                o.opsize = 2;
                place_rm(&m, &mut o.ops[0], 2, true);
            }
            set_imm(&mut o.ops[1], (m.reg & 7) as u64, 1);
            Ok(())
        }
        0x8e => {
            let m = decode_modrm(s, 2)?;
            set_op(s, OP_MOVSEG);
            o.opsize = 2;
            o.nops = 2;
            place_rm(&m, &mut o.ops[0], 2, true);
            set_imm(&mut o.ops[1], (m.reg & 7) as u64, 1);
            Ok(())
        }
        0x8d => {
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            if rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, OP_LEA);
            o.opsize = size as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, size);
            o.ops[1] = m.mem;
            o.ops[1].size = size as u8;
            Ok(())
        }
        0x8f => {
            let size = opsize_stack(s);
            let m = decode_modrm(s, size)?;
            if (m.reg & 7) != 0 {
                return Err(EUNDEF);
            }
            set_op(s, OP_POP);
            o.opsize = size as u8;
            o.nops = 1;
            place_rm(&m, &mut o.ops[0], size, true);
            Ok(())
        }
        0x90 => {
            if s.mand == MAND_F3 {
                set_op(s, OP_PAUSE);
                o.nops = 0;
                return Ok(());
            }
            if s.rex_b {
                let size = opsize_default(s);
                set_op(s, OP_XCHG);
                o.opsize = size as u8;
                o.nops = 2;
                set_reg(&mut o.ops[0], crate::cpu::RAX as i32, size);
                set_reg(&mut o.ops[1], 8, size);
                return Ok(());
            }
            set_op(s, OP_NOP);
            o.nops = 0;
            Ok(())
        }
        0x91..=0x97 => {
            let size = opsize_default(s);
            let reg = i32::from(op - 0x90) | if s.rex_b { 8 } else { 0 };
            set_op(s, OP_XCHG);
            o.opsize = size as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], crate::cpu::RAX as i32, size);
            set_reg(&mut o.ops[1], reg, size);
            Ok(())
        }
        0x98 => {
            let size = opsize_default(s);
            set_op(s, OP_CBW);
            o.opsize = size as u8;
            o.nops = 0;
            Ok(())
        }
        0x99 => {
            let size = opsize_default(s);
            set_op(s, OP_CWD);
            o.opsize = size as u8;
            o.nops = 0;
            Ok(())
        }
        0x9b => {
            set_op(s, OP_FWAIT);
            o.nops = 0;
            Ok(())
        }
        0x9c => {
            set_op(s, OP_PUSHF);
            o.opsize = opsize_stack_implicit(s) as u8;
            o.nops = 0;
            Ok(())
        }
        0x9d => {
            set_op(s, OP_POPF);
            o.opsize = opsize_stack_implicit(s) as u8;
            o.nops = 0;
            Ok(())
        }
        0x9e => {
            set_op(s, OP_SAHF);
            o.nops = 0;
            Ok(())
        }
        0x9f => {
            set_op(s, OP_LAHF);
            o.nops = 0;
            Ok(())
        }
        0xa0..=0xa3 => {
            let byte_form = op == 0xa0 || op == 0xa2;
            let size = if byte_form { 1 } else { opsize_default(s) };
            let store = op == 0xa2 || op == 0xa3;
            let off: u64 = if o.addrsize == 2 {
                u64::from(fetch16(s)?)
            } else if o.addrsize == 4 {
                u64::from(fetch32(s)?)
            } else {
                fetch64(s)?
            };
            set_op(s, OP_MOV);
            o.opsize = size as u8;
            o.nops = 2;
            let mem = X86Operand {
                kind: OPK_MEM as u8,
                reg: 0,
                size: size as u8,
                high8: 0,
                base: REG_NONE,
                index: REG_NONE,
                scale: 0,
                riprel: 0,
                disp: off as i64,
                imm: 0,
            };
            let mut acc = X86Operand::default();
            if byte_form {
                set_reg8(s, &mut acc, 0);
            } else {
                set_reg(&mut acc, 0, size);
            }
            if store {
                o.ops[0] = mem;
                o.ops[1] = acc;
            } else {
                o.ops[0] = acc;
                o.ops[1] = mem;
            }
            Ok(())
        }
        0xa4 | 0xa5 => {
            let size = if op == 0xa4 { 1 } else { opsize_default(s) };
            set_op(s, OP_MOVS);
            o.opsize = size as u8;
            o.rep = s.rep;
            o.nops = 0;
            Ok(())
        }
        0xa6 | 0xa7 => {
            let size = if op == 0xa6 { 1 } else { opsize_default(s) };
            set_op(s, OP_CMPS);
            o.opsize = size as u8;
            o.rep = s.rep;
            o.nops = 0;
            Ok(())
        }
        0xa8 | 0xa9 => {
            let byte_form = op == 0xa8;
            let size = if byte_form { 1 } else { opsize_default(s) };
            set_op(s, OP_TEST);
            o.opsize = size as u8;
            o.nops = 2;
            if byte_form {
                set_reg8(s, &mut o.ops[0], 0);
                return read_imm8s(s, &mut o.ops[1], 1);
            }
            set_reg(&mut o.ops[0], 0, size);
            read_imm_sized(s, &mut o.ops[1], size)
        }
        0xaa | 0xab => {
            let size = if op == 0xaa { 1 } else { opsize_default(s) };
            set_op(s, OP_STOS);
            o.opsize = size as u8;
            o.rep = s.rep;
            o.nops = 0;
            Ok(())
        }
        0xac | 0xad => {
            let size = if op == 0xac { 1 } else { opsize_default(s) };
            set_op(s, OP_LODS);
            o.opsize = size as u8;
            o.rep = s.rep;
            o.nops = 0;
            Ok(())
        }
        0xae | 0xaf => {
            let size = if op == 0xae { 1 } else { opsize_default(s) };
            set_op(s, OP_SCAS);
            o.opsize = size as u8;
            o.rep = s.rep;
            o.nops = 0;
            Ok(())
        }
        0xb0..=0xb7 => {
            let reg = i32::from(op - 0xb0) | if s.rex_b { 8 } else { 0 };
            set_op(s, OP_MOV);
            o.opsize = 1;
            o.nops = 2;
            if s.rex_present || reg >= 8 {
                set_reg(&mut o.ops[0], reg, 1);
            } else {
                set_reg8(s, &mut o.ops[0], i32::from(op - 0xb0));
            }
            read_imm8s(s, &mut o.ops[1], 1)
        }
        0xb8..=0xbf => {
            let reg = i32::from(op - 0xb8) | if s.rex_b { 8 } else { 0 };
            let size = opsize_default(s);
            set_op(s, OP_MOV);
            o.opsize = size as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], reg, size);
            if size == 8 {
                return read_imm64(s, &mut o.ops[1]);
            }
            if size == 2 {
                return read_imm16(s, &mut o.ops[1]);
            }
            let d = fetch32(s)?;
            set_imm(&mut o.ops[1], u64::from(d), 4);
            Ok(())
        }
        0xc0 | 0xc1 => group2(s, op),
        0xc2 => {
            set_op(s, OP_RET);
            o.opsize = opsize_stack_implicit(s) as u8;
            o.nops = 1;
            let w = fetch16(s)?;
            set_imm(&mut o.ops[0], u64::from(w), 2);
            Ok(())
        }
        0xc3 => {
            set_op(s, OP_RET);
            o.opsize = opsize_stack_implicit(s) as u8;
            o.nops = 0;
            Ok(())
        }
        0xca => {
            set_op(s, OP_RETF);
            o.opsize = opsize_default(s) as u8;
            o.nops = 1;
            read_imm16(s, &mut o.ops[0])
        }
        0xcb => {
            set_op(s, OP_RETF);
            o.opsize = opsize_default(s) as u8;
            o.nops = 0;
            Ok(())
        }
        0xcf => {
            set_op(s, OP_IRET);
            o.opsize = opsize_default(s) as u8;
            o.nops = 0;
            Ok(())
        }
        0xc6 | 0xc7 => {
            let byte_form = op == 0xc6;
            let size = if byte_form { 1 } else { opsize_default(s) };
            let m = decode_modrm(s, size)?;
            if (m.reg & 7) != 0 {
                return Err(EUNDEF);
            }
            set_op(s, OP_MOV);
            o.opsize = size as u8;
            o.nops = 2;
            if byte_form {
                place_rm8(s, &m, &mut o.ops[0]);
                return read_imm8s(s, &mut o.ops[1], 1);
            }
            place_rm(&m, &mut o.ops[0], size, true);
            read_imm_sized(s, &mut o.ops[1], size)
        }
        0xc9 => {
            set_op(s, OP_LEAVE);
            o.opsize = opsize_stack_implicit(s) as u8;
            o.nops = 0;
            Ok(())
        }
        0xcc => {
            set_op(s, OP_INT3);
            o.nops = 0;
            Ok(())
        }
        0xcd => {
            set_op(s, OP_INT);
            o.nops = 1;
            let b = fetch8(s)?;
            set_imm(&mut o.ops[0], u64::from(b), 1);
            Ok(())
        }
        0xd0..=0xd3 => group2(s, op),
        0xe0 => branch_rel(s, OP_LOOPNE, 1, -1),
        0xe1 => branch_rel(s, OP_LOOPE, 1, -1),
        0xe2 => branch_rel(s, OP_LOOP, 1, -1),
        0xe3 => branch_rel(s, OP_JRCXZ, 1, -1),
        0xe8 => branch_rel(s, OP_CALL, 4, -1),
        0xe9 => branch_rel(s, OP_JMP, 4, -1),
        0xeb => branch_rel(s, OP_JMP, 1, -1),
        0xf4 => {
            set_op(s, OP_HLT);
            o.nops = 0;
            Ok(())
        }
        0xf5 => {
            set_op(s, OP_CMC);
            o.nops = 0;
            Ok(())
        }
        0xf6 | 0xf7 => group3(s, op),
        0xf8 => {
            set_op(s, OP_CLC);
            o.nops = 0;
            Ok(())
        }
        0xf9 => {
            set_op(s, OP_STC);
            o.nops = 0;
            Ok(())
        }
        0xfc => {
            set_op(s, OP_CLD);
            o.nops = 0;
            Ok(())
        }
        0xfd => {
            set_op(s, OP_STD);
            o.nops = 0;
            Ok(())
        }
        0xfe | 0xff => group45(s, op),
        _ => Err(EUNDEF),
    }
}

fn sse_prefix(s: &DecState) -> u8 {
    s.mand
}

fn decode_sse_rr(s: &mut DecState, op: u32, size: i32, reg_is_dst: bool) -> R {
    let m = decode_modrm(s, size)?;
    set_op(s, op);
    let o = s.insn();
    o.opsize = size as u8;
    o.nops = 2;
    if reg_is_dst {
        set_xmm(&mut o.ops[0], m.reg, size);
        place_rm(&m, &mut o.ops[1], size, false);
    } else {
        place_rm(&m, &mut o.ops[0], size, false);
        set_xmm(&mut o.ops[1], m.reg, size);
    }
    Ok(())
}

fn decode_sse_rri(s: &mut DecState, op: u32, size: i32, reg_is_dst: bool) -> R {
    decode_sse_rr(s, op, size, reg_is_dst)?;
    let o = s.insn();
    o.nops = 3;
    read_imm8s(s, &mut o.ops[2], 1)
}

fn decode_mmx_rr(s: &mut DecState, op: u32, reg_is_dst: bool) -> R {
    let m = decode_modrm(s, 8)?;
    set_op(s, op);
    let o = s.insn();
    o.opsize = 8;
    o.nops = 2;
    let (ri, xi) = if reg_is_dst { (0, 1) } else { (1, 0) };
    set_mmx(&mut o.ops[ri], m.reg);
    if rm_is_reg(&m) {
        set_mmx(&mut o.ops[xi], m.rm);
    } else {
        o.ops[xi] = m.mem;
        o.ops[xi].size = 8;
    }
    Ok(())
}

fn decode_mmx_rri(s: &mut DecState, op: u32) -> R {
    decode_mmx_rr(s, op, true)?;
    let o = s.insn();
    o.nops = 3;
    read_imm8s(s, &mut o.ops[2], 1)
}

fn select_packed(s: &DecState, ps: u32, pd: u32, ss: u32, sd: u32) -> u32 {
    match sse_prefix(s) {
        MAND_NONE => ps,
        MAND_66 => pd,
        MAND_F3 => ss,
        _ => sd,
    }
}

fn sse_scalar_size(s: &DecState, packed_def: i32) -> i32 {
    match sse_prefix(s) {
        MAND_F3 => 4,
        MAND_F2 => 8,
        _ => packed_def,
    }
}

fn decode_arith_sse(s: &mut DecState, ps: u32, pd: u32, ss: u32, sd: u32) -> R {
    let op = select_packed(s, ps, pd, ss, sd);
    let size = sse_scalar_size(s, 16);
    decode_sse_rr(s, op, size, true)
}

fn decode_pint(s: &mut DecState, op: u32, reg_is_dst: bool) -> R {
    if sse_prefix(s) == MAND_NONE && !s.vex && op != OP_PUNPCKLQDQ && op != OP_PUNPCKHQDQ {
        return decode_mmx_rr(s, op, reg_is_dst);
    }
    if sse_prefix(s) != MAND_66 {
        return Err(EUNDEF);
    }
    decode_sse_rr(s, op, 16, reg_is_dst)
}

fn decode_pint_imm(s: &mut DecState, op: u32) -> R {
    if sse_prefix(s) != MAND_66 {
        return Err(EUNDEF);
    }
    decode_sse_rri(s, op, 16, true)
}

fn decode_0f(s: &mut DecState, op2: u8) -> R {
    let mand = sse_prefix(s);
    let o = s.insn();

    match op2 {
        0x01 => {
            let modrm = fetch8(s)?;
            if modrm == 0xd0 {
                o.nops = 0;
                set_op(s, OP_XGETBV);
                return Ok(());
            }
            if modrm == 0xf9 {
                o.nops = 0;
                set_op(s, OP_RDTSCP);
                return Ok(());
            }
            let grpreg = (modrm >> 3) & 7;
            if modrm < 0xc0 && (grpreg == 0 || grpreg == 1) {
                let psize = if s.mode32 { 6 } else { 10 };
                s.pos -= 1;
                let m = decode_modrm(s, psize)?;
                set_op(s, if grpreg == 0 { OP_SGDT } else { OP_SIDT });
                o.nops = 1;
                o.ops[0] = m.mem;
                o.ops[0].size = psize as u8;
                return Ok(());
            }
            o.nops = 0;
            return Err(EUNDEF);
        }
        0x05 => {
            set_op(s, OP_SYSCALL);
            o.nops = 0;
            return Ok(());
        }
        0x34 => {
            set_op(s, OP_SYSENTER);
            o.nops = 0;
            return Ok(());
        }
        0x0b => {
            set_op(s, OP_UD2);
            o.nops = 0;
            return Ok(());
        }
        0xb9 => {
            decode_modrm(s, 4)?;
            set_op(s, OP_UD2);
            o.nops = 0;
            return Ok(());
        }
        0x0d => {
            let m = decode_modrm(s, 1)?;
            set_op(s, OP_PREFETCH);
            o.nops = 1;
            if rm_is_reg(&m) {
                set_reg(&mut o.ops[0], m.rm, 1);
            } else {
                o.ops[0] = m.mem;
                o.ops[0].size = 1;
            }
            return Ok(());
        }
        0x18..=0x1f => {
            decode_modrm(s, 1)?;
            set_op(s, OP_NOP);
            o.nops = 0;
            return Ok(());
        }
        0x10 | 0x11 => {
            let reg_is_dst = op2 == 0x10;
            let (op, size) = match mand {
                MAND_F3 => (OP_MOVSS, 4),
                MAND_F2 => (OP_MOVSDX, 8),
                _ => (OP_MOVUPS, 16),
            };
            return decode_sse_rr(s, op, size, reg_is_dst);
        }
        0x12 => {
            let size = if mand == MAND_F2 { 8 } else { 16 };
            let mut op = match mand {
                MAND_66 => OP_MOVLPS,
                MAND_F2 => OP_MOVDDUP,
                MAND_F3 => OP_MOVSLDUP,
                _ => OP_MOVLPS,
            };
            let m = decode_modrm(s, size)?;
            if mand == MAND_NONE && rm_is_reg(&m) {
                op = OP_MOVHLPS;
            }
            set_op(s, op);
            o.opsize = size as u8;
            o.nops = 2;
            set_xmm(&mut o.ops[0], m.reg, size);
            place_rm(&m, &mut o.ops[1], size, false);
            return Ok(());
        }
        0x13 => {
            if mand != MAND_NONE && mand != MAND_66 {
                return Err(EUNDEF);
            }
            return decode_sse_rr(s, OP_MOVLPS, 16, false);
        }
        0x14 => return decode_sse_rr(s, if mand == MAND_66 { OP_UNPCKLPD } else { OP_UNPCKLPS }, 16, true),
        0x15 => return decode_sse_rr(s, if mand == MAND_66 { OP_UNPCKHPD } else { OP_UNPCKHPS }, 16, true),
        0x16 => {
            let mut op = match mand {
                MAND_66 => OP_MOVHPS,
                MAND_F3 => OP_MOVSHDUP,
                _ => OP_MOVHPS,
            };
            let m = decode_modrm(s, 16)?;
            if mand == MAND_NONE && rm_is_reg(&m) {
                op = OP_MOVLHPS;
            }
            set_op(s, op);
            o.opsize = 16;
            o.nops = 2;
            set_xmm(&mut o.ops[0], m.reg, 16);
            place_rm(&m, &mut o.ops[1], 16, false);
            return Ok(());
        }
        0x17 => {
            if mand != MAND_NONE && mand != MAND_66 {
                return Err(EUNDEF);
            }
            return decode_sse_rr(s, OP_MOVHPS, 16, false);
        }
        0x28 => return decode_sse_rr(s, OP_MOVAPS, 16, true),
        0x29 => return decode_sse_rr(s, OP_MOVAPS, 16, false),
        0x2a => {
            if (mand == MAND_NONE || mand == MAND_66) && !s.vex {
                let m = decode_modrm(s, 8)?;
                set_op(s, if mand == MAND_NONE { OP_CVTPI2PS } else { OP_CVTPI2PD });
                o.opsize = 8;
                o.nops = 2;
                set_xmm(&mut o.ops[0], m.reg, 16);
                if rm_is_reg(&m) {
                    set_mmx(&mut o.ops[1], m.rm);
                } else {
                    o.ops[1] = m.mem;
                    o.ops[1].size = 8;
                }
                return Ok(());
            }
            if mand != MAND_F3 && mand != MAND_F2 {
                return Err(EUNDEF);
            }
            let gsize = if s.rex_w { 8 } else { 4 };
            let m = decode_modrm(s, gsize)?;
            set_op(s, if mand == MAND_F3 { OP_CVTSI2SS } else { OP_CVTSI2SD });
            o.opsize = if mand == MAND_F3 { 4 } else { 8 };
            o.nops = 2;
            set_xmm(&mut o.ops[0], m.reg, if mand == MAND_F3 { 4 } else { 8 });
            place_rm(&m, &mut o.ops[1], gsize, true);
            return Ok(());
        }
        0x2c | 0x2d => {
            if (mand == MAND_NONE || mand == MAND_66) && !s.vex {
                let msize = if mand == MAND_NONE { 8 } else { 16 };
                let m = decode_modrm(s, msize)?;
                if op2 == 0x2c {
                    set_op(s, if mand == MAND_NONE { OP_CVTTPS2PI } else { OP_CVTTPD2PI });
                } else {
                    set_op(s, if mand == MAND_NONE { OP_CVTPS2PI } else { OP_CVTPD2PI });
                }
                o.opsize = 8;
                o.nops = 2;
                set_mmx(&mut o.ops[0], m.reg);
                place_rm(&m, &mut o.ops[1], msize, false);
                return Ok(());
            }
            if mand != MAND_F3 && mand != MAND_F2 {
                return Err(EUNDEF);
            }
            let gsize = if s.rex_w { 8 } else { 4 };
            let ssize = if mand == MAND_F3 { 4 } else { 8 };
            let m = decode_modrm(s, ssize)?;
            let op = if op2 == 0x2c {
                if mand == MAND_F3 { OP_CVTTSS2SI } else { OP_CVTTSD2SI }
            } else if mand == MAND_F3 {
                OP_CVTSS2SI
            } else {
                OP_CVTSD2SI
            };
            set_op(s, op);
            o.opsize = gsize as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, gsize);
            place_rm(&m, &mut o.ops[1], ssize, false);
            return Ok(());
        }
        0x2e => {
            return decode_sse_rr(
                s,
                if mand == MAND_66 { OP_UCOMISD } else { OP_UCOMISS },
                if mand == MAND_66 { 8 } else { 4 },
                true,
            );
        }
        0x2f => {
            return decode_sse_rr(
                s,
                if mand == MAND_66 { OP_COMISD } else { OP_COMISS },
                if mand == MAND_66 { 8 } else { 4 },
                true,
            );
        }
        0x31 => {
            set_op(s, OP_RDTSC);
            o.nops = 0;
            return Ok(());
        }
        0xa2 => {
            set_op(s, OP_CPUID);
            o.nops = 0;
            return Ok(());
        }
        _ => {}
    }

    if (0x40..=0x4f).contains(&op2) {
        let size = opsize_default(s);
        let m = decode_modrm(s, size)?;
        set_op(s, OP_CMOVCC);
        o.opsize = size as u8;
        o.cc = op2 & 0xf;
        o.nops = 2;
        set_reg(&mut o.ops[0], m.reg, size);
        place_rm(&m, &mut o.ops[1], size, true);
        return Ok(());
    }

    if (0x80..=0x8f).contains(&op2) {
        return branch_rel(s, OP_JCC, 4, i32::from(op2 & 0xf));
    }

    if (0x90..=0x9f).contains(&op2) {
        let m = decode_modrm(s, 1)?;
        set_op(s, OP_SETCC);
        o.opsize = 1;
        o.cc = op2 & 0xf;
        o.nops = 1;
        place_rm8(s, &m, &mut o.ops[0]);
        return Ok(());
    }

    match op2 {
        0x1e => {
            if mand == MAND_F3 && s.code.get(s.pos) == Some(&0xfa) {
                fetch8(s)?;
                set_op(s, OP_NOP);
                o.nops = 0;
                return Ok(());
            }
            return Err(EUNDEF);
        }
        0x50 => {
            let m = decode_modrm(s, 4)?;
            if !rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, if mand == MAND_66 { OP_MOVMSKPD } else { OP_MOVMSKPS });
            o.opsize = 4;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, if s.rex_w { 8 } else { 4 });
            set_xmm(&mut o.ops[1], m.rm, 16);
            return Ok(());
        }
        0x51 => return decode_arith_sse(s, OP_SQRTPS, OP_SQRTPD, OP_SQRTSS, OP_SQRTSD),
        0x52 => {
            if mand == MAND_F3 {
                return decode_sse_rr(s, OP_RSQRTSS, 4, true);
            }
            if mand == MAND_NONE {
                return decode_sse_rr(s, OP_RSQRTPS, 16, true);
            }
            return Err(EUNDEF);
        }
        0x53 => {
            if mand == MAND_F3 {
                return decode_sse_rr(s, OP_RCPSS, 4, true);
            }
            if mand == MAND_NONE {
                return decode_sse_rr(s, OP_RCPPS, 16, true);
            }
            return Err(EUNDEF);
        }
        0x54 => return decode_sse_rr(s, OP_ANDPS, 16, true),
        0x55 => return decode_sse_rr(s, OP_ANDNPS, 16, true),
        0x56 => return decode_sse_rr(s, OP_ORPS, 16, true),
        0x57 => return decode_sse_rr(s, OP_XORPS, 16, true),
        0x58 => return decode_arith_sse(s, OP_ADDPS, OP_ADDPD, OP_ADDSS, OP_ADDSD),
        0x59 => return decode_arith_sse(s, OP_MULPS, OP_MULPD, OP_MULSS, OP_MULSD),
        0x5c => return decode_arith_sse(s, OP_SUBPS, OP_SUBPD, OP_SUBSS, OP_SUBSD),
        0x5d => return decode_arith_sse(s, OP_MINPS, OP_MINPD, OP_MINSS, OP_MINSD),
        0x5e => return decode_arith_sse(s, OP_DIVPS, OP_DIVPD, OP_DIVSS, OP_DIVSD),
        0x5f => return decode_arith_sse(s, OP_MAXPS, OP_MAXPD, OP_MAXSS, OP_MAXSD),
        0x7c => {
            if mand == MAND_66 {
                return decode_sse_rr(s, OP_HADDPD, 16, true);
            }
            if mand == MAND_F2 {
                return decode_sse_rr(s, OP_HADDPS, 16, true);
            }
            return Err(EUNDEF);
        }
        0x7d => {
            if mand == MAND_66 {
                return decode_sse_rr(s, OP_HSUBPD, 16, true);
            }
            if mand == MAND_F2 {
                return decode_sse_rr(s, OP_HSUBPS, 16, true);
            }
            return Err(EUNDEF);
        }
        0xd0 => {
            if mand == MAND_66 {
                return decode_sse_rr(s, OP_ADDSUBPD, 16, true);
            }
            if mand == MAND_F2 {
                return decode_sse_rr(s, OP_ADDSUBPS, 16, true);
            }
            return Err(EUNDEF);
        }
        0x5a => {
            let (op, isize, osize) = match mand {
                MAND_66 => (OP_CVTPD2PS, 16, 16),
                MAND_F3 => (OP_CVTSS2SD, 4, 8),
                MAND_F2 => (OP_CVTSD2SS, 8, 4),
                _ => (OP_CVTPS2PD, 16, 16),
            };
            let m = decode_modrm(s, isize)?;
            set_op(s, op);
            o.opsize = osize as u8;
            o.nops = 2;
            set_xmm(&mut o.ops[0], m.reg, osize);
            place_rm(&m, &mut o.ops[1], isize, false);
            return Ok(());
        }
        0x5b => {
            let op = match mand {
                MAND_66 => OP_CVTPS2DQ,
                MAND_F3 => OP_CVTTPS2DQ,
                MAND_NONE => OP_CVTDQ2PS,
                _ => return Err(EUNDEF),
            };
            return decode_sse_rr(s, op, 16, true);
        }
        _ => {}
    }

    if (0x60..=0x6d).contains(&op2) {
        let op = match op2 {
            0x60 => OP_PUNPCKLBW,
            0x61 => OP_PUNPCKLWD,
            0x62 => OP_PUNPCKLDQ,
            0x63 => OP_PACKSSWB,
            0x64 => OP_PCMPGTB,
            0x65 => OP_PCMPGTW,
            0x66 => OP_PCMPGTD,
            0x67 => OP_PACKUSWB,
            0x68 => OP_PUNPCKHBW,
            0x69 => OP_PUNPCKHWD,
            0x6a => OP_PUNPCKHDQ,
            0x6b => OP_PACKSSDW,
            0x6c => OP_PUNPCKLQDQ,
            _ => OP_PUNPCKHQDQ,
        };
        return decode_pint(s, op, true);
    }

    match op2 {
        0x6e => {
            if mand != MAND_66 && (mand != MAND_NONE || s.vex) {
                return Err(EUNDEF);
            }
            let gsize = if s.rex_w { 8 } else { 4 };
            let m = decode_modrm(s, gsize)?;
            set_op(s, if s.rex_w { OP_MOVQX } else { OP_MOVD });
            o.opsize = gsize as u8;
            o.nops = 2;
            if mand == MAND_NONE {
                set_mmx(&mut o.ops[0], m.reg);
            } else {
                set_xmm(&mut o.ops[0], m.reg, 16);
            }
            place_rm(&m, &mut o.ops[1], gsize, true);
            return Ok(());
        }
        0x6f => {
            if mand == MAND_66 {
                return decode_sse_rr(s, OP_MOVDQA, 16, true);
            }
            if mand == MAND_F3 {
                return decode_sse_rr(s, OP_MOVDQU, 16, true);
            }
            if mand == MAND_NONE && !s.vex {
                return decode_mmx_rr(s, OP_MOVQX, true);
            }
            return Err(EUNDEF);
        }
        0xf0 => {
            if mand == MAND_F2 {
                return decode_sse_rr(s, OP_MOVDQU, 16, true);
            }
            return Err(EUNDEF);
        }
        0x70 => {
            let op = match mand {
                MAND_66 => OP_PSHUFD,
                MAND_F2 => OP_PSHUFLW,
                MAND_F3 => OP_PSHUFHW,
                _ => {
                    if s.vex {
                        return Err(EUNDEF);
                    }
                    return decode_mmx_rri(s, OP_PSHUFLW);
                }
            };
            return decode_sse_rri(s, op, 16, true);
        }
        0x71..=0x73 => {
            let mmx = mand == MAND_NONE && !s.vex;
            if mand != MAND_66 && !mmx {
                return Err(EUNDEF);
            }
            let m = decode_modrm(s, 16)?;
            if !rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            let idx = m.reg & 7;
            let mut op = OP_INVALID;
            if op2 == 0x71 {
                if idx == 2 {
                    op = OP_PSRLW;
                } else if idx == 4 {
                    op = OP_PSRAW;
                } else if idx == 6 {
                    op = OP_PSLLW;
                }
            } else if op2 == 0x72 {
                if idx == 2 {
                    op = OP_PSRLD;
                } else if idx == 4 {
                    op = OP_PSRAD;
                } else if idx == 6 {
                    op = OP_PSLLD;
                }
            } else if idx == 2 {
                op = OP_PSRLQ;
            } else if idx == 3 {
                op = OP_PSRLDQ;
            } else if idx == 6 {
                op = OP_PSLLQ;
            } else if idx == 7 {
                op = OP_PSLLDQ;
            }
            if op == OP_INVALID || (mmx && (op == OP_PSRLDQ || op == OP_PSLLDQ)) {
                return Err(EUNDEF);
            }
            set_op(s, op);
            o.opsize = if mmx { 8 } else { 16 };
            o.nops = 2;
            if mmx {
                set_mmx(&mut o.ops[0], m.rm);
            } else {
                set_xmm(&mut o.ops[0], m.rm, 16);
            }
            return read_imm8s(s, &mut o.ops[1], 1);
        }
        0x74 => return decode_pint(s, OP_PCMPEQB, true),
        0x75 => return decode_pint(s, OP_PCMPEQW, true),
        0x76 => return decode_pint(s, OP_PCMPEQD, true),
        0x2b => {
            if mand != MAND_NONE && mand != MAND_66 {
                return Err(EUNDEF);
            }
            decode_sse_rr(s, OP_MOVUPS, 16, false)?;
            if u32::from(o.ops[0].kind) != OPK_MEM {
                return Err(EUNDEF);
            }
            return Ok(());
        }
        0x77 => {
            set_op(
                s,
                if s.vex {
                    if s.vex_l { OP_VZEROALL } else { OP_VZEROUPPER }
                } else {
                    OP_EMMS
                },
            );
            o.nops = 0;
            return Ok(());
        }
        0x7e => {
            if mand == MAND_F3 {
                let m = decode_modrm(s, 8)?;
                set_op(s, OP_MOVQX);
                o.opsize = 8;
                o.nops = 2;
                set_xmm(&mut o.ops[0], m.reg, 8);
                place_rm(&m, &mut o.ops[1], 8, false);
                return Ok(());
            }
            if mand == MAND_66 || (mand == MAND_NONE && !s.vex) {
                let gsize = if s.rex_w { 8 } else { 4 };
                let m = decode_modrm(s, gsize)?;
                set_op(s, if s.rex_w { OP_MOVQX } else { OP_MOVD });
                o.opsize = gsize as u8;
                o.nops = 2;
                place_rm(&m, &mut o.ops[0], gsize, true);
                if mand == MAND_NONE {
                    set_mmx(&mut o.ops[1], m.reg);
                } else {
                    set_xmm(&mut o.ops[1], m.reg, 16);
                }
                return Ok(());
            }
            return Err(EUNDEF);
        }
        0x7f => {
            if mand == MAND_66 {
                return decode_sse_rr(s, OP_MOVDQA, 16, false);
            }
            if mand == MAND_F3 {
                return decode_sse_rr(s, OP_MOVDQU, 16, false);
            }
            if mand == MAND_NONE && !s.vex {
                return decode_mmx_rr(s, OP_MOVQX, false);
            }
            return Err(EUNDEF);
        }
        0xa3 => {
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            set_op(s, OP_BT);
            o.opsize = size as u8;
            o.nops = 2;
            place_rm(&m, &mut o.ops[0], size, true);
            set_reg(&mut o.ops[1], m.reg, size);
            return Ok(());
        }
        0xab | 0xb3 | 0xbb => {
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            set_op(
                s,
                if op2 == 0xab {
                    OP_BTS
                } else if op2 == 0xb3 {
                    OP_BTR
                } else {
                    OP_BTC
                },
            );
            o.opsize = size as u8;
            o.nops = 2;
            place_rm(&m, &mut o.ops[0], size, true);
            set_reg(&mut o.ops[1], m.reg, size);
            return Ok(());
        }
        0xa4 | 0xa5 | 0xac | 0xad => {
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            set_op(s, if op2 == 0xa4 || op2 == 0xa5 { OP_SHLD } else { OP_SHRD });
            o.opsize = size as u8;
            o.nops = 3;
            place_rm(&m, &mut o.ops[0], size, true);
            set_reg(&mut o.ops[1], m.reg, size);
            if op2 == 0xa4 || op2 == 0xac {
                return read_imm8s(s, &mut o.ops[2], 1);
            }
            set_reg(&mut o.ops[2], crate::cpu::RCX as i32, 1);
            return Ok(());
        }
        0xae => {
            let m = decode_modrm(s, 0)?;
            let idx = m.reg & 7;
            if rm_is_reg(&m) {
                let lo = m.rm & 7;
                if idx == 5 && lo == 0 {
                    set_op(s, OP_LFENCE);
                    o.nops = 0;
                    return Ok(());
                }
                if idx == 6 && lo == 0 {
                    set_op(s, OP_MFENCE);
                    o.nops = 0;
                    return Ok(());
                }
                if idx == 7 && lo == 0 {
                    set_op(s, OP_SFENCE);
                    o.nops = 0;
                    return Ok(());
                }
                return Err(EUNDEF);
            }
            match idx {
                0 => set_op(s, OP_FXSAVE),
                1 => set_op(s, OP_FXRSTOR),
                2 => {
                    if mand == MAND_F3 {
                        return Err(EUNDEF);
                    }
                    set_op(s, OP_LDMXCSR);
                }
                3 => {
                    if mand == MAND_F3 {
                        return Err(EUNDEF);
                    }
                    set_op(s, OP_STMXCSR);
                }
                4 | 5 => {
                    if mand != MAND_NONE || s.vex {
                        return Err(EUNDEF);
                    }
                    set_op(s, if idx == 4 { OP_XSAVE } else { OP_XRSTOR });
                }
                7 => set_op(s, OP_CLFLUSH),
                _ => return Err(EUNDEF),
            }
            o.nops = 1;
            o.ops[0] = m.mem;
            o.ops[0].size = 0;
            return Ok(());
        }
        0xaf => {
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            set_op(s, OP_IMUL);
            o.opsize = size as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, size);
            place_rm(&m, &mut o.ops[1], size, true);
            return Ok(());
        }
        0xb0 | 0xb1 => {
            let byte_form = op2 == 0xb0;
            let size = if byte_form { 1 } else { opsize_default(s) };
            let m = decode_modrm(s, size)?;
            set_op(s, OP_CMPXCHG);
            o.opsize = size as u8;
            o.nops = 2;
            if byte_form {
                place_rm8(s, &m, &mut o.ops[0]);
                set_reg8(s, &mut o.ops[1], m.reg);
            } else {
                place_rm(&m, &mut o.ops[0], size, true);
                set_reg(&mut o.ops[1], m.reg, size);
            }
            return Ok(());
        }
        0xb6 | 0xb7 | 0xbe | 0xbf => {
            let ssize = if op2 == 0xb6 || op2 == 0xbe { 1 } else { 2 };
            let dsize = opsize_default(s);
            let m = decode_modrm(s, ssize)?;
            set_op(s, if op2 < 0xb8 { OP_MOVZX } else { OP_MOVSX });
            o.opsize = dsize as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, dsize);
            if ssize == 1 {
                place_rm8(s, &m, &mut o.ops[1]);
            } else {
                place_rm(&m, &mut o.ops[1], ssize, true);
            }
            return Ok(());
        }
        0xb8 => {
            if mand != MAND_F3 {
                return Err(EUNDEF);
            }
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            set_op(s, OP_POPCNT);
            o.opsize = size as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, size);
            place_rm(&m, &mut o.ops[1], size, true);
            return Ok(());
        }
        0xba => {
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            let op = match m.reg & 7 {
                4 => OP_BT,
                5 => OP_BTS,
                6 => OP_BTR,
                7 => OP_BTC,
                _ => return Err(EUNDEF),
            };
            set_op(s, op);
            o.opsize = size as u8;
            o.nops = 2;
            place_rm(&m, &mut o.ops[0], size, true);
            return read_imm8s(s, &mut o.ops[1], 1);
        }
        0xbc | 0xbd => {
            let size = opsize_default(s);
            let m = decode_modrm(s, size)?;
            let op = if op2 == 0xbc {
                if mand == MAND_F3 { OP_TZCNT } else { OP_BSF }
            } else if mand == MAND_F3 {
                OP_LZCNT
            } else {
                OP_BSR
            };
            set_op(s, op);
            o.opsize = size as u8;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, size);
            place_rm(&m, &mut o.ops[1], size, true);
            return Ok(());
        }
        0xc0 | 0xc1 => {
            let byte_form = op2 == 0xc0;
            let size = if byte_form { 1 } else { opsize_default(s) };
            let m = decode_modrm(s, size)?;
            set_op(s, OP_XADD);
            o.opsize = size as u8;
            o.nops = 2;
            if byte_form {
                place_rm8(s, &m, &mut o.ops[0]);
                set_reg8(s, &mut o.ops[1], m.reg);
            } else {
                place_rm(&m, &mut o.ops[0], size, true);
                set_reg(&mut o.ops[1], m.reg, size);
            }
            return Ok(());
        }
        0xc2 => {
            let op = select_packed(s, OP_CMPPS, OP_CMPPD, OP_CMPSS, OP_CMPSDX);
            let size = sse_scalar_size(s, 16);
            return decode_sse_rri(s, op, size, true);
        }
        0xc3 => {
            let mut size = opsize_default(s);
            if size < 4 {
                size = 4;
            }
            let m = decode_modrm(s, size)?;
            if rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, OP_MOVNTI);
            o.opsize = size as u8;
            o.nops = 2;
            o.ops[0] = m.mem;
            o.ops[0].size = size as u8;
            set_reg(&mut o.ops[1], m.reg, size);
            return Ok(());
        }
        0xc4 => {
            if mand != MAND_66 && (mand != MAND_NONE || s.vex) {
                return Err(EUNDEF);
            }
            let m = decode_modrm(s, 4)?;
            set_op(s, OP_PINSRW);
            o.opsize = if mand == MAND_NONE { 8 } else { 16 };
            o.nops = 3;
            if mand == MAND_NONE {
                set_mmx(&mut o.ops[0], m.reg);
            } else {
                set_xmm(&mut o.ops[0], m.reg, 16);
            }
            if rm_is_reg(&m) {
                set_reg(&mut o.ops[1], m.rm, 4);
            } else {
                o.ops[1] = m.mem;
                o.ops[1].size = 2;
            }
            return read_imm8s(s, &mut o.ops[2], 1);
        }
        0xc5 => {
            if mand != MAND_66 && (mand != MAND_NONE || s.vex) {
                return Err(EUNDEF);
            }
            let m = decode_modrm(s, 4)?;
            if !rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, OP_PEXTRW);
            o.opsize = 4;
            o.nops = 3;
            set_reg(&mut o.ops[0], m.reg, if s.rex_w { 8 } else { 4 });
            if mand == MAND_NONE {
                set_mmx(&mut o.ops[1], m.rm);
            } else {
                set_xmm(&mut o.ops[1], m.rm, 16);
            }
            return read_imm8s(s, &mut o.ops[2], 1);
        }
        0xc6 => return decode_sse_rri(s, if mand == MAND_66 { OP_SHUFPD } else { OP_SHUFPS }, 16, true),
        0xc7 => {
            let m = decode_modrm(s, 8)?;
            let idx = m.reg & 7;
            if idx == 6 && rm_is_reg(&m) {
                if mand == MAND_F3 || mand == MAND_F2 || s.vex {
                    return Err(EUNDEF);
                }
                let size = opsize_default(s);
                set_op(s, OP_RDRAND);
                o.opsize = size as u8;
                o.nops = 1;
                set_reg(&mut o.ops[0], m.rm, size);
                return Ok(());
            }
            if idx != 1 {
                return Err(EUNDEF);
            }
            if rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, OP_CMPXCHGXB);
            o.opsize = if s.rex_w { 16 } else { 8 };
            o.nops = 1;
            o.ops[0] = m.mem;
            o.ops[0].size = if s.rex_w { 16 } else { 8 };
            return Ok(());
        }
        _ => {}
    }

    if (0xc8..=0xcf).contains(&op2) {
        let reg = i32::from(op2 - 0xc8) | if s.rex_b { 8 } else { 0 };
        let size = if s.rex_w { 8 } else { 4 };
        set_op(s, OP_BSWAP);
        o.opsize = size as u8;
        o.nops = 1;
        set_reg(&mut o.ops[0], reg, size);
        return Ok(());
    }

    match op2 {
        0xd1 => decode_pint(s, OP_PSRLW, true),
        0xd2 => decode_pint(s, OP_PSRLD, true),
        0xd3 => decode_pint(s, OP_PSRLQ, true),
        0xd4 => decode_pint(s, OP_PADDQ, true),
        0xd5 => decode_pint(s, OP_PMULLW, true),
        0xd6 => {
            if mand == MAND_66 {
                return decode_sse_rr(s, OP_MOVQX, 8, false);
            }
            if (mand != MAND_F3 && mand != MAND_F2) || s.vex {
                return Err(EUNDEF);
            }
            let m = decode_modrm(s, 8)?;
            if !rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, OP_MOVQX);
            o.opsize = 8;
            o.nops = 2;
            if mand == MAND_F3 {
                set_xmm(&mut o.ops[0], m.reg, 16);
                set_mmx(&mut o.ops[1], m.rm);
            } else {
                set_mmx(&mut o.ops[0], m.reg);
                set_xmm(&mut o.ops[1], m.rm, 16);
            }
            Ok(())
        }
        0xd7 => {
            if mand != MAND_66 && (mand != MAND_NONE || s.vex) {
                return Err(EUNDEF);
            }
            let m = decode_modrm(s, 16)?;
            if !rm_is_reg(&m) {
                return Err(EUNDEF);
            }
            set_op(s, OP_PMOVMSKB);
            o.opsize = 4;
            o.nops = 2;
            set_reg(&mut o.ops[0], m.reg, if s.rex_w { 8 } else { 4 });
            if mand == MAND_NONE {
                set_mmx(&mut o.ops[1], m.rm);
            } else {
                set_xmm(&mut o.ops[1], m.rm, 16);
            }
            Ok(())
        }
        0xd8 => decode_pint(s, OP_PSUBUSB, true),
        0xd9 => decode_pint(s, OP_PSUBUSW, true),
        0xda => decode_pint(s, OP_PMINUB, true),
        0xdb => decode_pint(s, OP_PAND, true),
        0xdc => decode_pint(s, OP_PADDUSB, true),
        0xdd => decode_pint(s, OP_PADDUSW, true),
        0xde => decode_pint(s, OP_PMAXUB, true),
        0xdf => decode_pint(s, OP_PANDN, true),
        0xe0 => decode_pint(s, OP_PAVGB, true),
        0xe1 => decode_pint(s, OP_PSRAW, true),
        0xe2 => decode_pint(s, OP_PSRAD, true),
        0xe3 => decode_pint(s, OP_PAVGW, true),
        0xe4 => decode_pint(s, OP_PMULHUW, true),
        0xe5 => decode_pint(s, OP_PMULHW, true),
        0xe6 => {
            let op = match mand {
                MAND_66 => OP_CVTTPD2DQ,
                MAND_F3 => OP_CVTDQ2PD,
                MAND_F2 => OP_CVTPD2DQ,
                _ => return Err(EUNDEF),
            };
            decode_sse_rr(s, op, 16, true)
        }
        0xe7 => {
            if mand == MAND_NONE && !s.vex {
                decode_mmx_rr(s, OP_MOVQX, false)?;
                return if u32::from(o.ops[0].kind) == OPK_MEM {
                    Ok(())
                } else {
                    Err(EUNDEF)
                };
            }
            if mand != MAND_66 {
                return Err(EUNDEF);
            }
            decode_sse_rr(s, OP_MOVDQA, 16, false)
        }
        0xe8 => decode_pint(s, OP_PSUBSB, true),
        0xe9 => decode_pint(s, OP_PSUBSW, true),
        0xea => decode_pint(s, OP_PMINSW, true),
        0xeb => decode_pint(s, OP_POR, true),
        0xec => decode_pint(s, OP_PADDSB, true),
        0xed => decode_pint(s, OP_PADDSW, true),
        0xee => decode_pint(s, OP_PMAXSW, true),
        0xef => decode_pint(s, OP_PXOR, true),
        0xf1 => decode_pint(s, OP_PSLLW, true),
        0xf2 => decode_pint(s, OP_PSLLD, true),
        0xf3 => decode_pint(s, OP_PSLLQ, true),
        0xf4 => decode_pint(s, OP_PMULUDQ, true),
        0xf5 => decode_pint(s, OP_PMADDWD, true),
        0xf6 => decode_pint(s, OP_PSADBW, true),
        0xf8 => decode_pint(s, OP_PSUBB, true),
        0xf9 => decode_pint(s, OP_PSUBW, true),
        0xfa => decode_pint(s, OP_PSUBD, true),
        0xfb => decode_pint(s, OP_PSUBQ, true),
        0xfc => decode_pint(s, OP_PADDB, true),
        0xfd => decode_pint(s, OP_PADDW, true),
        0xfe => decode_pint(s, OP_PADDD, true),
        _ => Err(EUNDEF),
    }
}

fn decode_bmi(s: &mut DecState, op3: u8) -> R {
    if s.vex_l {
        return Err(EUNDEF);
    }
    let mand = sse_prefix(s);
    let size = if s.vex_w { 8 } else { 4 };
    let mut op = OP_INVALID;
    let mut form = 0;
    match op3 {
        0xf2 => {
            if mand != MAND_NONE {
                return Err(EUNDEF);
            }
            op = OP_ANDN;
        }
        0xf3 => {
            if mand != MAND_NONE {
                return Err(EUNDEF);
            }
            form = 1;
        }
        0xf5 => {
            if mand == MAND_NONE {
                op = OP_BZHI;
                form = 2;
            } else if mand == MAND_F2 {
                op = OP_PDEP;
            } else if mand == MAND_F3 {
                op = OP_PEXT;
            } else {
                return Err(EUNDEF);
            }
        }
        0xf6 => {
            if mand != MAND_F2 {
                return Err(EUNDEF);
            }
            op = OP_MULX;
        }
        0xf7 => {
            op = if mand == MAND_NONE {
                OP_BEXTR
            } else if mand == MAND_66 {
                OP_SHLX
            } else if mand == MAND_F3 {
                OP_SARX
            } else {
                OP_SHRX
            };
            form = 2;
        }
        _ => return Err(EUNDEF),
    }
    let m = decode_modrm(s, size)?;
    if form == 1 {
        op = match m.reg & 7 {
            1 => OP_BLSR,
            2 => OP_BLSMSK,
            3 => OP_BLSI,
            _ => return Err(EUNDEF),
        };
    }
    set_op(s, op);
    let vvvv = i32::from(s.vex_vvvv);
    let o = s.insn();
    o.opsize = size as u8;
    if form == 1 {
        o.nops = 2;
        set_reg(&mut o.ops[0], vvvv, size);
        place_rm(&m, &mut o.ops[1], size, true);
        return Ok(());
    }
    o.nops = 3;
    set_reg(&mut o.ops[0], m.reg, size);
    if form == 0 {
        set_reg(&mut o.ops[1], vvvv, size);
        place_rm(&m, &mut o.ops[2], size, true);
    } else {
        place_rm(&m, &mut o.ops[1], size, true);
        set_reg(&mut o.ops[2], vvvv, size);
    }
    Ok(())
}

fn decode_movbe(s: &mut DecState, op3: u8) -> R {
    if sse_prefix(s) != MAND_NONE && sse_prefix(s) != MAND_66 {
        return Err(EUNDEF);
    }
    let size = opsize_default(s);
    let m = decode_modrm(s, size)?;
    if rm_is_reg(&m) {
        return Err(EUNDEF);
    }
    let load = op3 == 0xf0;
    set_op(s, OP_MOVBE);
    let o = s.insn();
    o.opsize = size as u8;
    o.nops = 2;
    set_reg(&mut o.ops[if load { 0 } else { 1 }], m.reg, size);
    o.ops[if load { 1 } else { 0 }] = m.mem;
    o.ops[if load { 1 } else { 0 }].size = size as u8;
    Ok(())
}

fn decode_maskmov(s: &mut DecState, op3: u8) -> R {
    let op = if op3 == 0x8c || op3 == 0x8e {
        if s.vex_w { OP_VPMASKMOVQ } else { OP_VPMASKMOVD }
    } else if s.vex_w {
        return Err(EUNDEF);
    } else if op3 & 1 != 0 {
        OP_VMASKMOVPD
    } else {
        OP_VMASKMOVPS
    };
    let store = op3 == 0x2e || op3 == 0x2f || op3 == 0x8e;
    decode_sse_rr(s, op, 16, !store)?;
    if u32::from(s.insn().ops[if store { 0 } else { 1 }].kind) == OPK_MEM {
        Ok(())
    } else {
        Err(EUNDEF)
    }
}

fn decode_gather(s: &mut DecState, op3: u8) -> R {
    const GATHER_OPS: [u32; 8] = [
        OP_VPGATHERDD,
        OP_VPGATHERDQ,
        OP_VPGATHERQD,
        OP_VPGATHERQQ,
        OP_VGATHERDPS,
        OP_VGATHERDPD,
        OP_VGATHERQPS,
        OP_VGATHERQPD,
    ];
    let (b0, b1) = match s.code.get(s.pos..s.pos + 2) {
        Some(b) => (b[0], b[1]),
        None => return Err(ETRUNC),
    };
    if (b0 >> 6) == 3 || (b0 & 7) != 4 {
        return Err(EUNDEF);
    }
    let index = i32::from((b1 >> 3) & 7) | if s.rex_x { 8 } else { 0 };
    let m = decode_modrm(s, 16)?;
    set_op(s, GATHER_OPS[usize::from(op3 - 0x90) * 2 + usize::from(s.vex_w)]);
    let o = s.insn();
    o.opsize = 16;
    o.nops = 2;
    set_xmm(&mut o.ops[0], m.reg, 16);
    o.ops[1] = m.mem;
    o.ops[1].index = index as u8;
    Ok(())
}

fn decode_0f38(s: &mut DecState) -> R {
    let op3 = fetch8(s)?;
    if s.vex && op3 >= 0xf0 {
        return decode_bmi(s, op3);
    }
    if op3 == 0xf0 || op3 == 0xf1 {
        if sse_prefix(s) != MAND_F2 {
            return decode_movbe(s, op3);
        }
        let dsize = if s.rex_w { 8 } else { 4 };
        let ssize = if op3 == 0xf0 {
            1
        } else if s.rex_w {
            8
        } else if s.has_66 {
            2
        } else {
            4
        };
        let m = decode_modrm(s, ssize)?;
        set_op(s, OP_CRC32);
        let o = s.insn();
        o.opsize = dsize as u8;
        o.nops = 2;
        set_reg(&mut o.ops[0], m.reg, dsize);
        if ssize == 1 {
            place_rm8(s, &m, &mut o.ops[1]);
        } else {
            place_rm(&m, &mut o.ops[1], ssize, true);
        }
        return Ok(());
    }
    let mmx = sse_prefix(s) == MAND_NONE && !s.vex && (op3 <= 0x0b || (0x1c..=0x1e).contains(&op3));
    if sse_prefix(s) != MAND_66 && !mmx {
        return Err(EUNDEF);
    }

    let vex = s.vex;
    let vex_w = s.vex_w;
    let vex_l = s.vex_l;
    let op = match op3 {
        0x00 => OP_PSHUFB,
        0x01 => OP_PHADDW,
        0x02 => OP_PHADDD,
        0x03 => OP_PHADDSW,
        0x04 => OP_PMADDUBSW,
        0x05 => OP_PHSUBW,
        0x06 => OP_PHSUBD,
        0x07 => OP_PHSUBSW,
        0x08 => OP_PSIGNB,
        0x09 => OP_PSIGNW,
        0x0a => OP_PSIGND,
        0x0b => OP_PMULHRSW,
        0x0c | 0x0d | 0x0e | 0x0f | 0x13 | 0x18 | 0x19 | 0x1a if !vex => return Err(EUNDEF),
        0x0c => OP_VPERMILPS,
        0x0d => OP_VPERMILPD,
        0x0e => OP_VTESTPS,
        0x0f => OP_VTESTPD,
        0x13 => OP_VCVTPH2PS,
        0x18 => OP_VBROADCASTSS,
        0x19 => OP_VBROADCASTSD,
        0x1a => OP_VBROADCASTF128,
        0x16 => {
            if !vex || !vex_l || vex_w {
                return Err(EUNDEF);
            }
            OP_VPERMPS
        }
        0x36 => {
            if !vex || !vex_l || vex_w {
                return Err(EUNDEF);
            }
            OP_VPERMD
        }
        0x45 => {
            if !vex {
                return Err(EUNDEF);
            }
            if vex_w { OP_VPSRLVQ } else { OP_VPSRLVD }
        }
        0x46 => {
            if !vex || vex_w {
                return Err(EUNDEF);
            }
            OP_VPSRAVD
        }
        0x47 => {
            if !vex {
                return Err(EUNDEF);
            }
            if vex_w { OP_VPSLLVQ } else { OP_VPSLLVD }
        }
        0x58 => {
            if !vex || vex_w {
                return Err(EUNDEF);
            }
            OP_VPBROADCASTD
        }
        0x59 => {
            if !vex || vex_w {
                return Err(EUNDEF);
            }
            OP_VPBROADCASTQ
        }
        0x5a => {
            if !vex || !vex_l || vex_w {
                return Err(EUNDEF);
            }
            OP_VBROADCASTI128
        }
        0x78 => {
            if !vex || vex_w {
                return Err(EUNDEF);
            }
            OP_VPBROADCASTB
        }
        0x79 => {
            if !vex || vex_w {
                return Err(EUNDEF);
            }
            OP_VPBROADCASTW
        }
        0x2c | 0x2d | 0x2e | 0x2f | 0x8c | 0x8e => {
            if !vex {
                return Err(EUNDEF);
            }
            return decode_maskmov(s, op3);
        }
        0x90..=0x93 => {
            if !vex {
                return Err(EUNDEF);
            }
            return decode_gather(s, op3);
        }
        0x10 => OP_PBLENDVB,
        0x14 => OP_BLENDVPS,
        0x15 => OP_BLENDVPD,
        0x17 => OP_PTEST,
        0x1c => OP_PABSB,
        0x1d => OP_PABSW,
        0x1e => OP_PABSD,
        0x20 => OP_PMOVSXBW,
        0x21 => OP_PMOVSXBD,
        0x22 => OP_PMOVSXBQ,
        0x23 => OP_PMOVSXWD,
        0x24 => OP_PMOVSXWQ,
        0x25 => OP_PMOVSXDQ,
        0x28 => OP_PMULDQ,
        0x29 => OP_PCMPEQQ,
        0x2a => OP_MOVDQA,
        0x30 => OP_PMOVZXBW,
        0x31 => OP_PMOVZXBD,
        0x32 => OP_PMOVZXBQ,
        0x33 => OP_PMOVZXWD,
        0x34 => OP_PMOVZXWQ,
        0x35 => OP_PMOVZXDQ,
        0x37 => OP_PCMPGTQ,
        0x38 => OP_PMINSB,
        0x39 => OP_PMINSD,
        0x3a => OP_PMINUW,
        0x3b => OP_PMINUD,
        0x3c => OP_PMAXSB,
        0x3d => OP_PMAXSD,
        0x3e => OP_PMAXUW,
        0x3f => OP_PMAXUD,
        0x40 => OP_PMULLD,
        0x41 => OP_PHMINPOSUW,
        0x2b => OP_PACKUSDW,
        0xdb => OP_AESIMC,
        0xdc => OP_AESENC,
        0xdd => OP_AESENCLAST,
        0xde => OP_AESDEC,
        0xdf => OP_AESDECLAST,
        _ => {
            if vex && (0x96..=0xbf).contains(&op3) && (op3 & 0x0f) >= 6 {
                let lo = u32::from(op3 & 0x0f);
                let op = OP_VFMA_FIRST + ((((u32::from(op3) >> 4) - 9) * 10 + lo - 6) * 2 + u32::from(vex_w));
                let size = if lo >= 9 && (lo & 1) != 0 {
                    if vex_w { 8 } else { 4 }
                } else {
                    16
                };
                return decode_sse_rr(s, op, size, true);
            }
            return Err(EUNDEF);
        }
    };
    if mmx {
        return decode_mmx_rr(s, op, true);
    }
    decode_sse_rr(s, op, 16, true)
}

fn decode_0f3a(s: &mut DecState) -> R {
    let op3 = fetch8(s)?;
    if op3 == 0x0f && sse_prefix(s) == MAND_NONE && !s.vex {
        return decode_mmx_rri(s, OP_PALIGNR);
    }
    if op3 == 0xf0 && s.vex {
        if sse_prefix(s) != MAND_F2 || s.vex_l {
            return Err(EUNDEF);
        }
        let size = if s.vex_w { 8 } else { 4 };
        let m = decode_modrm(s, size)?;
        set_op(s, OP_RORX);
        let o = s.insn();
        o.opsize = size as u8;
        o.nops = 3;
        set_reg(&mut o.ops[0], m.reg, size);
        place_rm(&m, &mut o.ops[1], size, true);
        return read_imm8s(s, &mut o.ops[2], 1);
    }
    if sse_prefix(s) != MAND_66 {
        return Err(EUNDEF);
    }

    let vex = s.vex;
    let vex_w = s.vex_w;
    let vex_l = s.vex_l;
    let o = s.insn();
    match op3 {
        0x00 | 0x01 => {
            if !vex || !vex_l || !vex_w {
                return Err(EUNDEF);
            }
            decode_pint_imm(s, if op3 != 0 { OP_VPERMPD } else { OP_VPERMQ })
        }
        0x02 => {
            if !vex || vex_w {
                return Err(EUNDEF);
            }
            decode_pint_imm(s, OP_VPBLENDD)
        }
        0x38 => {
            if !vex || !vex_l || vex_w {
                return Err(EUNDEF);
            }
            decode_pint_imm(s, OP_VINSERTI128)
        }
        0x39 => {
            if !vex || !vex_l || vex_w {
                return Err(EUNDEF);
            }
            decode_sse_rri(s, OP_VEXTRACTI128, 16, false)
        }
        0x46 => {
            if !vex || !vex_l || vex_w {
                return Err(EUNDEF);
            }
            decode_pint_imm(s, OP_VPERM2I128)
        }
        0x04 => {
            if !vex {
                return Err(EUNDEF);
            }
            decode_pint_imm(s, OP_VPERMILPS)
        }
        0x05 => {
            if !vex {
                return Err(EUNDEF);
            }
            decode_pint_imm(s, OP_VPERMILPD)
        }
        0x06 => {
            if !vex {
                return Err(EUNDEF);
            }
            decode_pint_imm(s, OP_VPERM2F128)
        }
        0x18 => {
            if !vex {
                return Err(EUNDEF);
            }
            decode_pint_imm(s, OP_VINSERTF128)
        }
        0x19 => {
            if !vex {
                return Err(EUNDEF);
            }
            decode_sse_rri(s, OP_VEXTRACTF128, 16, false)
        }
        0x1d => {
            if !vex {
                return Err(EUNDEF);
            }
            decode_sse_rri(s, OP_VCVTPS2PH, 16, false)
        }
        0x4a..=0x4c => {
            if !vex {
                return Err(EUNDEF);
            }
            let bop = if op3 == 0x4a {
                OP_BLENDVPS
            } else if op3 == 0x4b {
                OP_BLENDVPD
            } else {
                OP_PBLENDVB
            };
            decode_pint_imm(s, bop)?;
            let reg = ((o.ops[2].imm >> 4) & 0xf) as i32;
            set_xmm(&mut o.ops[2], reg, 16);
            Ok(())
        }
        0x08 => decode_pint_imm(s, OP_ROUNDPS),
        0x09 => decode_pint_imm(s, OP_ROUNDPD),
        0x0a => decode_sse_rri(s, OP_ROUNDSS, 4, true),
        0x0b => decode_sse_rri(s, OP_ROUNDSD, 8, true),
        0x0c => decode_pint_imm(s, OP_BLENDPS),
        0x0d => decode_pint_imm(s, OP_BLENDPD),
        0x0e => decode_pint_imm(s, OP_PBLENDW),
        0x0f => decode_pint_imm(s, OP_PALIGNR),
        0x40 => decode_pint_imm(s, OP_DPPS),
        0x41 => decode_pint_imm(s, OP_DPPD),
        0x42 => decode_pint_imm(s, OP_MPSADBW),
        0x60 => decode_pint_imm(s, OP_PCMPESTRM),
        0x61 => decode_pint_imm(s, OP_PCMPESTRI),
        0x62 => decode_pint_imm(s, OP_PCMPISTRM),
        0x63 => decode_pint_imm(s, OP_PCMPISTRI),
        0x14 => {
            let m = decode_modrm(s, 1)?;
            set_op(s, OP_PEXTRB);
            o.opsize = 1;
            o.nops = 3;
            if rm_is_reg(&m) {
                set_reg(&mut o.ops[0], m.rm, if s.rex_w { 8 } else { 4 });
            } else {
                o.ops[0] = m.mem;
                o.ops[0].size = 1;
            }
            set_xmm(&mut o.ops[1], m.reg, 16);
            read_imm8s(s, &mut o.ops[2], 1)
        }
        0x15 => {
            let m = decode_modrm(s, 2)?;
            set_op(s, OP_PEXTRW);
            o.opsize = 2;
            o.nops = 3;
            if rm_is_reg(&m) {
                set_reg(&mut o.ops[0], m.rm, if s.rex_w { 8 } else { 4 });
            } else {
                o.ops[0] = m.mem;
                o.ops[0].size = 2;
            }
            set_xmm(&mut o.ops[1], m.reg, 16);
            read_imm8s(s, &mut o.ops[2], 1)
        }
        0x16 => {
            let gsize = if s.rex_w { 8 } else { 4 };
            let m = decode_modrm(s, gsize)?;
            set_op(s, if s.rex_w { OP_PEXTRQ } else { OP_PEXTRD });
            o.opsize = gsize as u8;
            o.nops = 3;
            place_rm(&m, &mut o.ops[0], gsize, true);
            set_xmm(&mut o.ops[1], m.reg, 16);
            read_imm8s(s, &mut o.ops[2], 1)
        }
        0x17 => {
            let m = decode_modrm(s, 4)?;
            set_op(s, OP_EXTRACTPS);
            o.opsize = 4;
            o.nops = 3;
            place_rm(&m, &mut o.ops[0], 4, true);
            set_xmm(&mut o.ops[1], m.reg, 16);
            read_imm8s(s, &mut o.ops[2], 1)
        }
        0x20 => {
            let m = decode_modrm(s, 1)?;
            set_op(s, OP_PINSRB);
            o.opsize = 16;
            o.nops = 3;
            set_xmm(&mut o.ops[0], m.reg, 16);
            if rm_is_reg(&m) {
                set_reg(&mut o.ops[1], m.rm, 4);
            } else {
                o.ops[1] = m.mem;
                o.ops[1].size = 1;
            }
            read_imm8s(s, &mut o.ops[2], 1)
        }
        0x21 => decode_sse_rri(s, OP_INSERTPS, 4, true),
        0x44 => decode_pint_imm(s, OP_PCLMULQDQ),
        0xdf => decode_pint_imm(s, OP_AESKEYGENASSIST),
        0x22 => {
            let gsize = if s.rex_w { 8 } else { 4 };
            let m = decode_modrm(s, gsize)?;
            set_op(s, if s.rex_w { OP_PINSRQ } else { OP_PINSRD });
            o.opsize = 16;
            o.nops = 3;
            set_xmm(&mut o.ops[0], m.reg, 16);
            place_rm(&m, &mut o.ops[1], gsize, true);
            read_imm8s(s, &mut o.ops[2], 1)
        }
        _ => Err(EUNDEF),
    }
}

fn x87_mem(s: &mut DecState, m: &ModRm, op: u32, size: i32) -> R {
    set_op(s, op);
    let o = s.insn();
    o.opsize = size as u8;
    o.nops = 1;
    o.ops[0] = m.mem;
    o.ops[0].size = size as u8;
    Ok(())
}

/// FLDENV, FNSTENV, FNSAVE and FRSTOR take the 16-bit image under a 66 prefix.
fn x87_env(s: &mut DecState, m: &ModRm, op: u32, size16: i32, size32: i32) -> R {
    let size = if s.has_66 { size16 } else { size32 };
    x87_mem(s, m, op, size)
}

/// One register operand: the compares, loads, stores and exchanges with ST(i).
fn x87_st1(s: &mut DecState, op: u32, i: i32) -> R {
    set_op(s, op);
    let o = s.insn();
    o.opsize = 10;
    o.nops = 1;
    set_st(&mut o.ops[0], i);
    Ok(())
}

/// Destination first: arithmetic, FCMOVcc and FCOMI read `ops[1]` into `ops[0]`.
fn x87_st2(s: &mut DecState, op: u32, dst: i32, src: i32) -> R {
    set_op(s, op);
    let o = s.insn();
    o.opsize = 10;
    o.nops = 2;
    set_st(&mut o.ops[0], dst);
    set_st(&mut o.ops[1], src);
    Ok(())
}

fn x87_bare(s: &mut DecState, op: u32) -> R {
    set_op(s, op);
    s.insn().nops = 0;
    Ok(())
}

const X87_REAL_OPS: [u32; 8] = [
    OP_FADD, OP_FMUL, OP_FCOM, OP_FCOMP, OP_FSUB, OP_FSUBR, OP_FDIV, OP_FDIVR,
];

const X87_INT_OPS: [u32; 8] = [
    OP_FIADD, OP_FIMUL, OP_FICOM, OP_FICOMP, OP_FISUB, OP_FISUBR, OP_FIDIV, OP_FIDIVR,
];

fn x87_fcmov(s: &mut DecState, idx: i32, i: i32, negate: bool) -> R {
    const CC: [u8; 4] = [CC_B as u8, CC_E as u8, CC_BE as u8, CC_P as u8];
    const NCC: [u8; 4] = [CC_AE as u8, CC_NE as u8, CC_A as u8, CC_NP as u8];
    x87_st2(s, OP_FCMOVCC, 0, i)?;
    s.insn().cc = if negate { NCC[idx as usize] } else { CC[idx as usize] };
    Ok(())
}

fn x87_d8(s: &mut DecState, m: &ModRm) -> R {
    let idx = (m.reg & 7) as usize;
    if !rm_is_reg(m) {
        return x87_mem(s, m, X87_REAL_OPS[idx], 4);
    }
    let i = m.rm & 7;
    if idx == 2 || idx == 3 {
        return x87_st1(s, X87_REAL_OPS[idx], i);
    }
    x87_st2(s, X87_REAL_OPS[idx], 0, i)
}

/// The ModRM byte of a register-form x87 instruction, reassembled from the decoded fields.
fn x87_modrm_byte(m: &ModRm) -> u8 {
    (0xc0 | ((m.reg & 7) << 3) | (m.rm & 7)) as u8
}

fn x87_d9(s: &mut DecState, m: &ModRm) -> R {
    let idx = m.reg & 7;
    if !rm_is_reg(m) {
        return match idx {
            0 => x87_mem(s, m, OP_FLD, 4),
            2 => x87_mem(s, m, OP_FST, 4),
            3 => x87_mem(s, m, OP_FSTP, 4),
            4 => x87_env(s, m, OP_FLDENV, 14, 28),
            5 => x87_mem(s, m, OP_FLDCW, 2),
            6 => x87_env(s, m, OP_FNSTENV, 14, 28),
            7 => x87_mem(s, m, OP_FNSTCW, 2),
            _ => Err(EUNDEF),
        };
    }
    let i = m.rm & 7;
    let modrm = x87_modrm_byte(m);
    match idx {
        0 => return x87_st1(s, OP_FLD, i),
        1 => return x87_st1(s, OP_FXCH, i),
        3 => return x87_st1(s, OP_FSTP, i),
        _ => {}
    }
    match modrm {
        0xd0 => x87_bare(s, OP_NOP),
        0xe0 => x87_bare(s, OP_FCHS),
        0xe1 => x87_bare(s, OP_FABS),
        0xe4 => x87_bare(s, OP_FTST),
        0xe5 => x87_bare(s, OP_FXAM),
        0xe8 => x87_bare(s, OP_FLD1),
        0xe9 => x87_bare(s, OP_FLDL2T),
        0xea => x87_bare(s, OP_FLDL2E),
        0xeb => x87_bare(s, OP_FLDPI),
        0xec => x87_bare(s, OP_FLDLG2),
        0xed => x87_bare(s, OP_FLDLN2),
        0xee => x87_bare(s, OP_FLDZ),
        0xf0 => x87_bare(s, OP_F2XM1),
        0xf1 => x87_bare(s, OP_FYL2X),
        0xf2 => x87_bare(s, OP_FPTAN),
        0xf3 => x87_bare(s, OP_FPATAN),
        0xf4 => x87_bare(s, OP_FXTRACT),
        0xf5 => x87_bare(s, OP_FPREM1),
        0xf6 => x87_bare(s, OP_FDECSTP),
        0xf7 => x87_bare(s, OP_FINCSTP),
        0xf8 => x87_bare(s, OP_FPREM),
        0xf9 => x87_bare(s, OP_FYL2XP1),
        0xfa => x87_bare(s, OP_FSQRT),
        0xfb => x87_bare(s, OP_FSINCOS),
        0xfc => x87_bare(s, OP_FRNDINT),
        0xfd => x87_bare(s, OP_FSCALE),
        0xfe => x87_bare(s, OP_FSIN),
        0xff => x87_bare(s, OP_FCOS),
        _ => Err(EUNDEF),
    }
}

fn x87_da(s: &mut DecState, m: &ModRm) -> R {
    let idx = m.reg & 7;
    if !rm_is_reg(m) {
        return x87_mem(s, m, X87_INT_OPS[idx as usize], 4);
    }
    let i = m.rm & 7;
    let modrm = x87_modrm_byte(m);
    if modrm == 0xe9 {
        return x87_bare(s, OP_FUCOMPP);
    }
    if idx < 4 {
        return x87_fcmov(s, idx, i, false);
    }
    Err(EUNDEF)
}

fn x87_db(s: &mut DecState, m: &ModRm) -> R {
    let idx = m.reg & 7;
    if !rm_is_reg(m) {
        return match idx {
            0 => x87_mem(s, m, OP_FILD, 4),
            1 => x87_mem(s, m, OP_FISTTP, 4),
            2 => x87_mem(s, m, OP_FIST, 4),
            3 => x87_mem(s, m, OP_FISTP, 4),
            5 => x87_mem(s, m, OP_FLD, 10),
            7 => x87_mem(s, m, OP_FSTP, 10),
            _ => Err(EUNDEF),
        };
    }
    let i = m.rm & 7;
    let modrm = x87_modrm_byte(m);
    match modrm {
        // FNENI, FNDISI and FNSETPM: 8087 and 287 controls a 387 ignores.
        0xe0 | 0xe1 | 0xe4 => return x87_bare(s, OP_NOP),
        0xe2 => return x87_bare(s, OP_FNCLEX),
        0xe3 => return x87_bare(s, OP_FNINIT),
        _ => {}
    }
    if idx < 4 {
        return x87_fcmov(s, idx, i, true);
    }
    if idx == 5 {
        return x87_st2(s, OP_FUCOMI, 0, i);
    }
    if idx == 6 {
        return x87_st2(s, OP_FCOMI, 0, i);
    }
    Err(EUNDEF)
}

fn x87_dc(s: &mut DecState, m: &ModRm) -> R {
    const REG_OPS: [u32; 8] = [
        OP_FADD, OP_FMUL, OP_FCOM, OP_FCOMP, OP_FSUBR, OP_FSUB, OP_FDIVR, OP_FDIV,
    ];
    let idx = (m.reg & 7) as usize;
    if !rm_is_reg(m) {
        return x87_mem(s, m, X87_REAL_OPS[idx], 8);
    }
    let i = m.rm & 7;
    if idx == 2 || idx == 3 {
        return x87_st1(s, REG_OPS[idx], i);
    }
    x87_st2(s, REG_OPS[idx], i, 0)
}

fn x87_dd(s: &mut DecState, m: &ModRm) -> R {
    let idx = m.reg & 7;
    if !rm_is_reg(m) {
        return match idx {
            0 => x87_mem(s, m, OP_FLD, 8),
            1 => x87_mem(s, m, OP_FISTTP, 8),
            2 => x87_mem(s, m, OP_FST, 8),
            3 => x87_mem(s, m, OP_FSTP, 8),
            4 => x87_env(s, m, OP_FRSTOR, 94, 108),
            6 => x87_env(s, m, OP_FNSAVE, 94, 108),
            7 => x87_mem(s, m, OP_FNSTSW, 2),
            _ => Err(EUNDEF),
        };
    }
    let i = m.rm & 7;
    match idx {
        0 => x87_st1(s, OP_FFREE, i),
        1 => x87_st1(s, OP_FXCH, i),
        2 => x87_st1(s, OP_FST, i),
        3 => x87_st1(s, OP_FSTP, i),
        4 => x87_st1(s, OP_FUCOM, i),
        5 => x87_st1(s, OP_FUCOMP, i),
        _ => Err(EUNDEF),
    }
}

fn x87_de(s: &mut DecState, m: &ModRm) -> R {
    const REG_OPS: [u32; 8] = [
        OP_FADDP, OP_FMULP, OP_FCOMP, OP_FCOMP, OP_FSUBRP, OP_FSUBP, OP_FDIVRP, OP_FDIVP,
    ];
    let idx = (m.reg & 7) as usize;
    if !rm_is_reg(m) {
        return x87_mem(s, m, X87_INT_OPS[idx], 2);
    }
    let i = m.rm & 7;
    let modrm = x87_modrm_byte(m);
    if modrm == 0xd9 {
        return x87_bare(s, OP_FCOMPP);
    }
    if idx == 2 || idx == 3 {
        return x87_st1(s, OP_FCOMP, i);
    }
    x87_st2(s, REG_OPS[idx], i, 0)
}

fn x87_df(s: &mut DecState, m: &ModRm) -> R {
    let idx = m.reg & 7;
    if !rm_is_reg(m) {
        return match idx {
            0 => x87_mem(s, m, OP_FILD, 2),
            1 => x87_mem(s, m, OP_FISTTP, 2),
            2 => x87_mem(s, m, OP_FIST, 2),
            3 => x87_mem(s, m, OP_FISTP, 2),
            4 => x87_mem(s, m, OP_FBLD, 10),
            5 => x87_mem(s, m, OP_FILD, 8),
            6 => x87_mem(s, m, OP_FBSTP, 10),
            7 => x87_mem(s, m, OP_FISTP, 8),
            _ => Err(EUNDEF),
        };
    }
    let i = m.rm & 7;
    let modrm = x87_modrm_byte(m);
    if modrm == 0xe0 {
        set_op(s, OP_FNSTSW);
        let o = s.insn();
        o.opsize = 2;
        o.nops = 1;
        set_reg(&mut o.ops[0], crate::cpu::RAX as i32, 2);
        return Ok(());
    }
    match idx {
        0 => x87_st1(s, OP_FFREEP, i),
        1 => x87_st1(s, OP_FXCH, i),
        2 | 3 => x87_st1(s, OP_FSTP, i),
        5 => x87_st2(s, OP_FUCOMIP, 0, i),
        6 => x87_st2(s, OP_FCOMIP, 0, i),
        _ => Err(EUNDEF),
    }
}

fn decode_x87(s: &mut DecState, op: u8) -> R {
    let m = decode_modrm(s, 4)?;
    match op {
        0xd8 => x87_d8(s, &m),
        0xd9 => x87_d9(s, &m),
        0xda => x87_da(s, &m),
        0xdb => x87_db(s, &m),
        0xdc => x87_dc(s, &m),
        0xdd => x87_dd(s, &m),
        0xde => x87_de(s, &m),
        _ => x87_df(s, &m),
    }
}

/// Built on first use.
static OP_NAMES: std::sync::OnceLock<Vec<std::ffi::CString>> = std::sync::OnceLock::new();

fn init_op_names() -> &'static [std::ffi::CString] {
    OP_NAMES.get_or_init(|| {
        fn set(n: &mut [std::ffi::CString], op: u32, name: &str) {
            n[op as usize] = std::ffi::CString::new(name).unwrap_or_default();
        }
        let mut n: Vec<std::ffi::CString> = (0..OP_COUNT).map(|_| std::ffi::CString::from(c"?")).collect();
        set(&mut n, OP_INVALID, "(invalid)");
        set(&mut n, OP_MOV, "mov");
        set(&mut n, OP_MOVZX, "movzx");
        set(&mut n, OP_MOVSX, "movsx");
        set(&mut n, OP_MOVSXD, "movsxd");
        set(&mut n, OP_LEA, "lea");
        set(&mut n, OP_XCHG, "xchg");
        set(&mut n, OP_BSWAP, "bswap");
        set(&mut n, OP_PUSH, "push");
        set(&mut n, OP_POP, "pop");
        set(&mut n, OP_PUSHF, "pushf");
        set(&mut n, OP_POPF, "popf");
        set(&mut n, OP_LAHF, "lahf");
        set(&mut n, OP_SAHF, "sahf");
        set(&mut n, OP_CBW, "cbw");
        set(&mut n, OP_CWD, "cwd");
        set(&mut n, OP_CMOVCC, "cmovcc");
        set(&mut n, OP_SETCC, "setcc");
        set(&mut n, OP_ADD, "add");
        set(&mut n, OP_ADC, "adc");
        set(&mut n, OP_SUB, "sub");
        set(&mut n, OP_SBB, "sbb");
        set(&mut n, OP_AND, "and");
        set(&mut n, OP_OR, "or");
        set(&mut n, OP_XOR, "xor");
        set(&mut n, OP_CMP, "cmp");
        set(&mut n, OP_TEST, "test");
        set(&mut n, OP_INC, "inc");
        set(&mut n, OP_DEC, "dec");
        set(&mut n, OP_NEG, "neg");
        set(&mut n, OP_NOT, "not");
        set(&mut n, OP_MUL, "mul");
        set(&mut n, OP_IMUL, "imul");
        set(&mut n, OP_DIV, "div");
        set(&mut n, OP_IDIV, "idiv");
        set(&mut n, OP_SHL, "shl");
        set(&mut n, OP_SHR, "shr");
        set(&mut n, OP_SAR, "sar");
        set(&mut n, OP_ROL, "rol");
        set(&mut n, OP_ROR, "ror");
        set(&mut n, OP_RCL, "rcl");
        set(&mut n, OP_RCR, "rcr");
        set(&mut n, OP_SHLD, "shld");
        set(&mut n, OP_SHRD, "shrd");
        set(&mut n, OP_BT, "bt");
        set(&mut n, OP_BTS, "bts");
        set(&mut n, OP_BTR, "btr");
        set(&mut n, OP_BTC, "btc");
        set(&mut n, OP_BSF, "bsf");
        set(&mut n, OP_BSR, "bsr");
        set(&mut n, OP_POPCNT, "popcnt");
        set(&mut n, OP_TZCNT, "tzcnt");
        set(&mut n, OP_LZCNT, "lzcnt");
        set(&mut n, OP_JMP, "jmp");
        set(&mut n, OP_JCC, "jcc");
        set(&mut n, OP_JRCXZ, "jrcxz");
        set(&mut n, OP_LOOP, "loop");
        set(&mut n, OP_LOOPE, "loope");
        set(&mut n, OP_LOOPNE, "loopne");
        set(&mut n, OP_CALL, "call");
        set(&mut n, OP_RET, "ret");
        set(&mut n, OP_IRET, "iret");
        set(&mut n, OP_JMPF, "jmpf");
        set(&mut n, OP_CALLF, "callf");
        set(&mut n, OP_RETF, "retf");
        set(&mut n, OP_MOVSEG, "mov_sreg");
        set(&mut n, OP_MOVFROMSEG, "mov_from_sreg");
        set(&mut n, OP_LEAVE, "leave");
        set(&mut n, OP_INT3, "int3");
        set(&mut n, OP_INT, "int");
        set(&mut n, OP_UD2, "ud2");
        set(&mut n, OP_HLT, "hlt");
        set(&mut n, OP_MOVS, "movs");
        set(&mut n, OP_STOS, "stos");
        set(&mut n, OP_LODS, "lods");
        set(&mut n, OP_SCAS, "scas");
        set(&mut n, OP_CMPS, "cmps");
        set(&mut n, OP_XADD, "xadd");
        set(&mut n, OP_CMPXCHG, "cmpxchg");
        set(&mut n, OP_CMPXCHGXB, "cmpxchgxb");
        set(&mut n, OP_CLC, "clc");
        set(&mut n, OP_STC, "stc");
        set(&mut n, OP_CMC, "cmc");
        set(&mut n, OP_CLD, "cld");
        set(&mut n, OP_STD, "std");
        set(&mut n, OP_SYSCALL, "syscall");
        set(&mut n, OP_SYSENTER, "sysenter");
        set(&mut n, OP_CPUID, "cpuid");
        set(&mut n, OP_RDTSC, "rdtsc");
        set(&mut n, OP_RDTSCP, "rdtscp");
        set(&mut n, OP_PAUSE, "pause");
        set(&mut n, OP_NOP, "nop");
        set(&mut n, OP_MFENCE, "mfence");
        set(&mut n, OP_LFENCE, "lfence");
        set(&mut n, OP_SFENCE, "sfence");
        set(&mut n, OP_XGETBV, "xgetbv");
        set(&mut n, OP_SGDT, "sgdt");
        set(&mut n, OP_SIDT, "sidt");
        set(&mut n, OP_FXSAVE, "fxsave");
        set(&mut n, OP_FXRSTOR, "fxrstor");
        set(&mut n, OP_LDMXCSR, "ldmxcsr");
        set(&mut n, OP_STMXCSR, "stmxcsr");
        set(&mut n, OP_PREFETCH, "prefetch");
        set(&mut n, OP_CLFLUSH, "clflush");
        set(&mut n, OP_EMMS, "emms");
        set(&mut n, OP_FLD, "fld");
        set(&mut n, OP_FST, "fst");
        set(&mut n, OP_FSTP, "fstp");
        set(&mut n, OP_FILD, "fild");
        set(&mut n, OP_FIST, "fist");
        set(&mut n, OP_FISTP, "fistp");
        set(&mut n, OP_FLDCW, "fldcw");
        set(&mut n, OP_FNSTCW, "fnstcw");
        set(&mut n, OP_FNSTSW, "fnstsw");
        set(&mut n, OP_FNSTENV, "fnstenv");
        set(&mut n, OP_FLDENV, "fldenv");
        set(&mut n, OP_FXCH, "fxch");
        set(&mut n, OP_FCHS, "fchs");
        set(&mut n, OP_FABS, "fabs");
        set(&mut n, OP_FADD, "fadd");
        set(&mut n, OP_FADDP, "faddp");
        set(&mut n, OP_FIADD, "fiadd");
        set(&mut n, OP_FSUB, "fsub");
        set(&mut n, OP_FSUBR, "fsubr");
        set(&mut n, OP_FSUBP, "fsubp");
        set(&mut n, OP_FSUBRP, "fsubrp");
        set(&mut n, OP_FISUB, "fisub");
        set(&mut n, OP_FISUBR, "fisubr");
        set(&mut n, OP_FMUL, "fmul");
        set(&mut n, OP_FMULP, "fmulp");
        set(&mut n, OP_FIMUL, "fimul");
        set(&mut n, OP_FDIV, "fdiv");
        set(&mut n, OP_FDIVR, "fdivr");
        set(&mut n, OP_FDIVP, "fdivp");
        set(&mut n, OP_FDIVRP, "fdivrp");
        set(&mut n, OP_FIDIV, "fidiv");
        set(&mut n, OP_FIDIVR, "fidivr");
        set(&mut n, OP_FCOM, "fcom");
        set(&mut n, OP_FCOMP, "fcomp");
        set(&mut n, OP_FCOMPP, "fcompp");
        set(&mut n, OP_FCOMI, "fcomi");
        set(&mut n, OP_FCOMIP, "fcomip");
        set(&mut n, OP_FUCOM, "fucom");
        set(&mut n, OP_FUCOMP, "fucomp");
        set(&mut n, OP_FUCOMPP, "fucompp");
        set(&mut n, OP_FUCOMI, "fucomi");
        set(&mut n, OP_FUCOMIP, "fucomip");
        set(&mut n, OP_FCMOVCC, "fcmovcc");
        set(&mut n, OP_FTST, "ftst");
        set(&mut n, OP_FLDZ, "fldz");
        set(&mut n, OP_FLD1, "fld1");
        set(&mut n, OP_FLDPI, "fldpi");
        set(&mut n, OP_FLDL2E, "fldl2e");
        set(&mut n, OP_FLDL2T, "fldl2t");
        set(&mut n, OP_FLDLG2, "fldlg2");
        set(&mut n, OP_FLDLN2, "fldln2");
        set(&mut n, OP_FSQRT, "fsqrt");
        set(&mut n, OP_FRNDINT, "frndint");
        set(&mut n, OP_F2XM1, "f2xm1");
        set(&mut n, OP_FYL2X, "fyl2x");
        set(&mut n, OP_FPTAN, "fptan");
        set(&mut n, OP_FPATAN, "fpatan");
        set(&mut n, OP_FPREM, "fprem");
        set(&mut n, OP_FPREM1, "fprem1");
        set(&mut n, OP_FSCALE, "fscale");
        set(&mut n, OP_FSIN, "fsin");
        set(&mut n, OP_FCOS, "fcos");
        set(&mut n, OP_FSINCOS, "fsincos");
        set(&mut n, OP_FNINIT, "fninit");
        set(&mut n, OP_FNCLEX, "fnclex");
        set(&mut n, OP_FFREE, "ffree");
        set(&mut n, OP_FINCSTP, "fincstp");
        set(&mut n, OP_FDECSTP, "fdecstp");
        set(&mut n, OP_FWAIT, "fwait");
        set(&mut n, OP_FICOM, "ficom");
        set(&mut n, OP_FICOMP, "ficomp");
        set(&mut n, OP_FISTTP, "fisttp");
        set(&mut n, OP_FBLD, "fbld");
        set(&mut n, OP_FBSTP, "fbstp");
        set(&mut n, OP_FXAM, "fxam");
        set(&mut n, OP_FXTRACT, "fxtract");
        set(&mut n, OP_FYL2XP1, "fyl2xp1");
        set(&mut n, OP_FNSAVE, "fnsave");
        set(&mut n, OP_FRSTOR, "frstor");
        set(&mut n, OP_FFREEP, "ffreep");
        set(&mut n, OP_MOVUPS, "movups");
        set(&mut n, OP_MOVAPS, "movaps");
        set(&mut n, OP_MOVDQA, "movdqa");
        set(&mut n, OP_MOVDQU, "movdqu");
        set(&mut n, OP_MOVSS, "movss");
        set(&mut n, OP_MOVSDX, "movsd");
        set(&mut n, OP_MOVD, "movd");
        set(&mut n, OP_MOVQX, "movq");
        set(&mut n, OP_MOVLPS, "movlps");
        set(&mut n, OP_MOVHPS, "movhps");
        set(&mut n, OP_MOVLHPS, "movlhps");
        set(&mut n, OP_MOVHLPS, "movhlps");
        set(&mut n, OP_MOVMSKPS, "movmskps");
        set(&mut n, OP_MOVMSKPD, "movmskpd");
        set(&mut n, OP_PMOVMSKB, "pmovmskb");
        set(&mut n, OP_MOVSHDUP, "movshdup");
        set(&mut n, OP_MOVSLDUP, "movsldup");
        set(&mut n, OP_MOVDDUP, "movddup");
        set(&mut n, OP_MOVNTI, "movnti");
        set(&mut n, OP_ADDPS, "addps");
        set(&mut n, OP_ADDPD, "addpd");
        set(&mut n, OP_ADDSS, "addss");
        set(&mut n, OP_ADDSD, "addsd");
        set(&mut n, OP_HADDPS, "haddps");
        set(&mut n, OP_HADDPD, "haddpd");
        set(&mut n, OP_HSUBPS, "hsubps");
        set(&mut n, OP_HSUBPD, "hsubpd");
        set(&mut n, OP_SUBPS, "subps");
        set(&mut n, OP_SUBPD, "subpd");
        set(&mut n, OP_SUBSS, "subss");
        set(&mut n, OP_SUBSD, "subsd");
        set(&mut n, OP_MULPS, "mulps");
        set(&mut n, OP_MULPD, "mulpd");
        set(&mut n, OP_MULSS, "mulss");
        set(&mut n, OP_MULSD, "mulsd");
        set(&mut n, OP_DIVPS, "divps");
        set(&mut n, OP_DIVPD, "divpd");
        set(&mut n, OP_DIVSS, "divss");
        set(&mut n, OP_DIVSD, "divsd");
        set(&mut n, OP_MINPS, "minps");
        set(&mut n, OP_MINPD, "minpd");
        set(&mut n, OP_MINSS, "minss");
        set(&mut n, OP_MINSD, "minsd");
        set(&mut n, OP_MAXPS, "maxps");
        set(&mut n, OP_MAXPD, "maxpd");
        set(&mut n, OP_MAXSS, "maxss");
        set(&mut n, OP_MAXSD, "maxsd");
        set(&mut n, OP_SQRTPS, "sqrtps");
        set(&mut n, OP_SQRTPD, "sqrtpd");
        set(&mut n, OP_SQRTSS, "sqrtss");
        set(&mut n, OP_SQRTSD, "sqrtsd");
        set(&mut n, OP_RSQRTPS, "rsqrtps");
        set(&mut n, OP_RSQRTSS, "rsqrtss");
        set(&mut n, OP_RCPPS, "rcpps");
        set(&mut n, OP_RCPSS, "rcpss");
        set(&mut n, OP_ANDPS, "andps");
        set(&mut n, OP_ANDNPS, "andnps");
        set(&mut n, OP_ORPS, "orps");
        set(&mut n, OP_XORPS, "xorps");
        set(&mut n, OP_PAND, "pand");
        set(&mut n, OP_PANDN, "pandn");
        set(&mut n, OP_POR, "por");
        set(&mut n, OP_PXOR, "pxor");
        set(&mut n, OP_CMPPS, "cmpps");
        set(&mut n, OP_CMPPD, "cmppd");
        set(&mut n, OP_CMPSS, "cmpss");
        set(&mut n, OP_CMPSDX, "cmpsd");
        set(&mut n, OP_COMISS, "comiss");
        set(&mut n, OP_COMISD, "comisd");
        set(&mut n, OP_UCOMISS, "ucomiss");
        set(&mut n, OP_UCOMISD, "ucomisd");
        set(&mut n, OP_PCMPEQB, "pcmpeqb");
        set(&mut n, OP_PCMPEQW, "pcmpeqw");
        set(&mut n, OP_PCMPEQD, "pcmpeqd");
        set(&mut n, OP_PCMPEQQ, "pcmpeqq");
        set(&mut n, OP_PCMPGTB, "pcmpgtb");
        set(&mut n, OP_PCMPGTW, "pcmpgtw");
        set(&mut n, OP_PCMPGTD, "pcmpgtd");
        set(&mut n, OP_PCMPGTQ, "pcmpgtq");
        set(&mut n, OP_PMULDQ, "pmuldq");
        set(&mut n, OP_MPSADBW, "mpsadbw");
        set(&mut n, OP_PHMINPOSUW, "phminposuw");
        set(&mut n, OP_DPPS, "dpps");
        set(&mut n, OP_DPPD, "dppd");
        set(&mut n, OP_CRC32, "crc32");
        set(&mut n, OP_PCMPESTRM, "pcmpestrm");
        set(&mut n, OP_PCMPESTRI, "pcmpestri");
        set(&mut n, OP_PCMPISTRM, "pcmpistrm");
        set(&mut n, OP_PCMPISTRI, "pcmpistri");
        set(&mut n, OP_CVTSI2SS, "cvtsi2ss");
        set(&mut n, OP_CVTSI2SD, "cvtsi2sd");
        set(&mut n, OP_CVTSS2SI, "cvtss2si");
        set(&mut n, OP_CVTSD2SI, "cvtsd2si");
        set(&mut n, OP_CVTTSS2SI, "cvttss2si");
        set(&mut n, OP_CVTTSD2SI, "cvttsd2si");
        set(&mut n, OP_CVTSS2SD, "cvtss2sd");
        set(&mut n, OP_CVTSD2SS, "cvtsd2ss");
        set(&mut n, OP_CVTPS2PD, "cvtps2pd");
        set(&mut n, OP_CVTPD2PS, "cvtpd2ps");
        set(&mut n, OP_CVTDQ2PS, "cvtdq2ps");
        set(&mut n, OP_CVTPS2DQ, "cvtps2dq");
        set(&mut n, OP_CVTTPS2DQ, "cvttps2dq");
        set(&mut n, OP_CVTDQ2PD, "cvtdq2pd");
        set(&mut n, OP_CVTPD2DQ, "cvtpd2dq");
        set(&mut n, OP_CVTTPD2DQ, "cvttpd2dq");
        set(&mut n, OP_PADDB, "paddb");
        set(&mut n, OP_PADDW, "paddw");
        set(&mut n, OP_PADDD, "paddd");
        set(&mut n, OP_PADDQ, "paddq");
        set(&mut n, OP_PSUBB, "psubb");
        set(&mut n, OP_PSUBW, "psubw");
        set(&mut n, OP_PSUBD, "psubd");
        set(&mut n, OP_PSUBQ, "psubq");
        set(&mut n, OP_PADDSB, "paddsb");
        set(&mut n, OP_PADDSW, "paddsw");
        set(&mut n, OP_PADDUSB, "paddusb");
        set(&mut n, OP_PADDUSW, "paddusw");
        set(&mut n, OP_PSUBSB, "psubsb");
        set(&mut n, OP_PSUBSW, "psubsw");
        set(&mut n, OP_PSUBUSB, "psubusb");
        set(&mut n, OP_PSUBUSW, "psubusw");
        set(&mut n, OP_PMULLW, "pmullw");
        set(&mut n, OP_PMULLD, "pmulld");
        set(&mut n, OP_PMULHW, "pmulhw");
        set(&mut n, OP_PMULHUW, "pmulhuw");
        set(&mut n, OP_PMULUDQ, "pmuludq");
        set(&mut n, OP_PMADDWD, "pmaddwd");
        set(&mut n, OP_PAVGB, "pavgb");
        set(&mut n, OP_PAVGW, "pavgw");
        set(&mut n, OP_PMAXUB, "pmaxub");
        set(&mut n, OP_PMAXSW, "pmaxsw");
        set(&mut n, OP_PMINUB, "pminub");
        set(&mut n, OP_PMINSW, "pminsw");
        set(&mut n, OP_PMAXSB, "pmaxsb");
        set(&mut n, OP_PMAXSD, "pmaxsd");
        set(&mut n, OP_PMAXUW, "pmaxuw");
        set(&mut n, OP_PMAXUD, "pmaxud");
        set(&mut n, OP_PMINSB, "pminsb");
        set(&mut n, OP_PMINSD, "pminsd");
        set(&mut n, OP_PMINUW, "pminuw");
        set(&mut n, OP_PMINUD, "pminud");
        set(&mut n, OP_VBROADCASTSS, "vbroadcastss");
        set(&mut n, OP_VBROADCASTSD, "vbroadcastsd");
        set(&mut n, OP_VBROADCASTF128, "vbroadcastf128");
        set(&mut n, OP_VPERMILPS, "vpermilps");
        set(&mut n, OP_VPERMILPD, "vpermilpd");
        set(&mut n, OP_VTESTPS, "vtestps");
        set(&mut n, OP_VTESTPD, "vtestpd");
        set(&mut n, OP_VCVTPH2PS, "vcvtph2ps");
        set(&mut n, OP_VCVTPS2PH, "vcvtps2ph");
        set(&mut n, OP_VINSERTF128, "vinsertf128");
        set(&mut n, OP_VEXTRACTF128, "vextractf128");
        set(&mut n, OP_VPERM2F128, "vperm2f128");
        set(&mut n, OP_VZEROUPPER, "vzeroupper");
        set(&mut n, OP_VZEROALL, "vzeroall");
        set(&mut n, OP_PSADBW, "psadbw");
        set(&mut n, OP_PABSB, "pabsb");
        set(&mut n, OP_PABSW, "pabsw");
        set(&mut n, OP_PABSD, "pabsd");
        set(&mut n, OP_PACKSSWB, "packsswb");
        set(&mut n, OP_PACKSSDW, "packssdw");
        set(&mut n, OP_PACKUSWB, "packuswb");
        set(&mut n, OP_PACKUSDW, "packusdw");
        set(&mut n, OP_PUNPCKLBW, "punpcklbw");
        set(&mut n, OP_PUNPCKLWD, "punpcklwd");
        set(&mut n, OP_PUNPCKLDQ, "punpckldq");
        set(&mut n, OP_PUNPCKLQDQ, "punpcklqdq");
        set(&mut n, OP_PUNPCKHBW, "punpckhbw");
        set(&mut n, OP_PUNPCKHWD, "punpckhwd");
        set(&mut n, OP_PUNPCKHDQ, "punpckhdq");
        set(&mut n, OP_PUNPCKHQDQ, "punpckhqdq");
        set(&mut n, OP_PSHUFD, "pshufd");
        set(&mut n, OP_PSHUFLW, "pshuflw");
        set(&mut n, OP_PSHUFHW, "pshufhw");
        set(&mut n, OP_PSHUFB, "pshufb");
        set(&mut n, OP_PHADDW, "phaddw");
        set(&mut n, OP_PHADDD, "phaddd");
        set(&mut n, OP_PHADDSW, "phaddsw");
        set(&mut n, OP_PHSUBW, "phsubw");
        set(&mut n, OP_PHSUBD, "phsubd");
        set(&mut n, OP_PHSUBSW, "phsubsw");
        set(&mut n, OP_PSIGNB, "psignb");
        set(&mut n, OP_PSIGNW, "psignw");
        set(&mut n, OP_PSIGND, "psignd");
        set(&mut n, OP_PMADDUBSW, "pmaddubsw");
        set(&mut n, OP_PMULHRSW, "pmulhrsw");
        set(&mut n, OP_PALIGNR, "palignr");
        set(&mut n, OP_SHUFPS, "shufps");
        set(&mut n, OP_SHUFPD, "shufpd");
        set(&mut n, OP_UNPCKLPS, "unpcklps");
        set(&mut n, OP_UNPCKHPS, "unpckhps");
        set(&mut n, OP_UNPCKLPD, "unpcklpd");
        set(&mut n, OP_UNPCKHPD, "unpckhpd");
        set(&mut n, OP_PSLLW, "psllw");
        set(&mut n, OP_PSLLD, "pslld");
        set(&mut n, OP_PSLLQ, "psllq");
        set(&mut n, OP_PSRLW, "psrlw");
        set(&mut n, OP_PSRLD, "psrld");
        set(&mut n, OP_PSRLQ, "psrlq");
        set(&mut n, OP_PSRAW, "psraw");
        set(&mut n, OP_PSRAD, "psrad");
        set(&mut n, OP_PSLLDQ, "pslldq");
        set(&mut n, OP_PSRLDQ, "psrldq");
        set(&mut n, OP_PEXTRB, "pextrb");
        set(&mut n, OP_PEXTRW, "pextrw");
        set(&mut n, OP_PEXTRD, "pextrd");
        set(&mut n, OP_PEXTRQ, "pextrq");
        set(&mut n, OP_PINSRB, "pinsrb");
        set(&mut n, OP_PINSRW, "pinsrw");
        set(&mut n, OP_PINSRD, "pinsrd");
        set(&mut n, OP_PINSRQ, "pinsrq");
        set(&mut n, OP_EXTRACTPS, "extractps");
        set(&mut n, OP_INSERTPS, "insertps");
        set(&mut n, OP_PTEST, "ptest");
        set(&mut n, OP_PMOVZXBW, "pmovzxbw");
        set(&mut n, OP_PMOVZXBD, "pmovzxbd");
        set(&mut n, OP_PMOVZXBQ, "pmovzxbq");
        set(&mut n, OP_PMOVZXWD, "pmovzxwd");
        set(&mut n, OP_PMOVZXWQ, "pmovzxwq");
        set(&mut n, OP_PMOVZXDQ, "pmovzxdq");
        set(&mut n, OP_PMOVSXBW, "pmovsxbw");
        set(&mut n, OP_PMOVSXBD, "pmovsxbd");
        set(&mut n, OP_PMOVSXBQ, "pmovsxbq");
        set(&mut n, OP_PMOVSXWD, "pmovsxwd");
        set(&mut n, OP_PMOVSXWQ, "pmovsxwq");
        set(&mut n, OP_PMOVSXDQ, "pmovsxdq");
        set(&mut n, OP_ROUNDPS, "roundps");
        set(&mut n, OP_ROUNDPD, "roundpd");
        set(&mut n, OP_ROUNDSS, "roundss");
        set(&mut n, OP_ROUNDSD, "roundsd");
        set(&mut n, OP_PBLENDW, "pblendw");
        set(&mut n, OP_BLENDPS, "blendps");
        set(&mut n, OP_BLENDPD, "blendpd");
        set(&mut n, OP_BLENDVPS, "blendvps");
        set(&mut n, OP_BLENDVPD, "blendvpd");
        set(&mut n, OP_PBLENDVB, "pblendvb");
        set(&mut n, OP_AESENC, "aesenc");
        set(&mut n, OP_AESENCLAST, "aesenclast");
        set(&mut n, OP_AESDEC, "aesdec");
        set(&mut n, OP_AESDECLAST, "aesdeclast");
        set(&mut n, OP_AESIMC, "aesimc");
        set(&mut n, OP_AESKEYGENASSIST, "aeskeygenassist");
        set(&mut n, OP_PCLMULQDQ, "pclmulqdq");
        set(&mut n, OP_PUSHA, "pusha");
        set(&mut n, OP_POPA, "popa");
        set(&mut n, OP_PUSHSEG, "push_sreg");
        set(&mut n, OP_POPSEG, "pop_sreg");
        set(&mut n, OP_DAA, "daa");
        set(&mut n, OP_DAS, "das");
        set(&mut n, OP_AAA, "aaa");
        set(&mut n, OP_AAS, "aas");
        set(&mut n, OP_AAM, "aam");
        set(&mut n, OP_AAD, "aad");
        set(&mut n, OP_BOUND, "bound");
        set(&mut n, OP_LES, "les");
        set(&mut n, OP_LDS, "lds");
        set(&mut n, OP_INTO, "into");
        set(&mut n, OP_SALC, "salc");
        set(&mut n, OP_CVTPI2PS, "cvtpi2ps");
        set(&mut n, OP_CVTPI2PD, "cvtpi2pd");
        set(&mut n, OP_CVTPS2PI, "cvtps2pi");
        set(&mut n, OP_CVTTPS2PI, "cvttps2pi");
        set(&mut n, OP_CVTPD2PI, "cvtpd2pi");
        set(&mut n, OP_CVTTPD2PI, "cvttpd2pi");
        set(&mut n, OP_VPBROADCASTB, "vpbroadcastb");
        set(&mut n, OP_VPBROADCASTW, "vpbroadcastw");
        set(&mut n, OP_VPBROADCASTD, "vpbroadcastd");
        set(&mut n, OP_VPBROADCASTQ, "vpbroadcastq");
        set(&mut n, OP_VBROADCASTI128, "vbroadcasti128");
        set(&mut n, OP_VINSERTI128, "vinserti128");
        set(&mut n, OP_VEXTRACTI128, "vextracti128");
        set(&mut n, OP_VPERM2I128, "vperm2i128");
        set(&mut n, OP_VPBLENDD, "vpblendd");
        set(&mut n, OP_VPERMD, "vpermd");
        set(&mut n, OP_VPERMPS, "vpermps");
        set(&mut n, OP_VPERMQ, "vpermq");
        set(&mut n, OP_VPERMPD, "vpermpd");
        set(&mut n, OP_VPSLLVD, "vpsllvd");
        set(&mut n, OP_VPSLLVQ, "vpsllvq");
        set(&mut n, OP_VPSRLVD, "vpsrlvd");
        set(&mut n, OP_VPSRLVQ, "vpsrlvq");
        set(&mut n, OP_VPSRAVD, "vpsravd");
        set(&mut n, OP_VPMASKMOVD, "vpmaskmovd");
        set(&mut n, OP_VPMASKMOVQ, "vpmaskmovq");
        set(&mut n, OP_VMASKMOVPS, "vmaskmovps");
        set(&mut n, OP_VMASKMOVPD, "vmaskmovpd");
        set(&mut n, OP_VPGATHERDD, "vpgatherdd");
        set(&mut n, OP_VPGATHERDQ, "vpgatherdq");
        set(&mut n, OP_VPGATHERQD, "vpgatherqd");
        set(&mut n, OP_VPGATHERQQ, "vpgatherqq");
        set(&mut n, OP_VGATHERDPS, "vgatherdps");
        set(&mut n, OP_VGATHERDPD, "vgatherdpd");
        set(&mut n, OP_VGATHERQPS, "vgatherqps");
        set(&mut n, OP_VGATHERQPD, "vgatherqpd");
        set(&mut n, OP_ANDN, "andn");
        set(&mut n, OP_BLSR, "blsr");
        set(&mut n, OP_BLSMSK, "blsmsk");
        set(&mut n, OP_BLSI, "blsi");
        set(&mut n, OP_BZHI, "bzhi");
        set(&mut n, OP_BEXTR, "bextr");
        set(&mut n, OP_PDEP, "pdep");
        set(&mut n, OP_PEXT, "pext");
        set(&mut n, OP_MULX, "mulx");
        set(&mut n, OP_RORX, "rorx");
        set(&mut n, OP_SARX, "sarx");
        set(&mut n, OP_SHLX, "shlx");
        set(&mut n, OP_SHRX, "shrx");
        set(&mut n, OP_MOVBE, "movbe");
        set(&mut n, OP_XSAVE, "xsave");
        set(&mut n, OP_XRSTOR, "xrstor");
        set(&mut n, OP_RDRAND, "rdrand");
        const FMA_KIND: [&str; 10] = [
            "fmaddsub", "fmsubadd", "fmadd", "fmadd", "fmsub", "fmsub", "fnmadd", "fnmadd", "fnmsub", "fnmsub",
        ];
        const FMA_ORDER: [u32; 3] = [132, 213, 231];
        for i in 0..60u32 {
            let k = ((i >> 1) % 10) as usize;
            let name = format!(
                "v{}{}{}{}",
                FMA_KIND[k],
                FMA_ORDER[((i >> 1) / 10) as usize],
                if k >= 3 && (k & 1) != 0 { 's' } else { 'p' },
                if i & 1 != 0 { 'd' } else { 's' }
            );
            set(&mut n, OP_VFMA_FIRST + i, &name);
        }
        n
    })
}

/// # Safety
///
/// `code` must be null or valid for reading `min(avail, 16)` bytes, and `out` must be valid for
/// writing an `X86Insn`.
pub unsafe fn decode(code: *const u8, avail: usize, rip: u64, out: *mut X86Insn) -> i32 {
    // SAFETY: same contract as `decode_mode`.
    unsafe { decode_mode(code, avail, rip, out, 0) }
}

/// The returned string is static.
///
/// # Safety
///
/// Always sound to call; `unsafe` is kept for signature compatibility with the other modules.
pub unsafe fn op_name(op: u32) -> *const c_char {
    let names = init_op_names();
    if op >= OP_COUNT {
        return c"?".as_ptr();
    }
    names[op as usize].as_ptr()
}

fn gpr_name(reg: i32, size: i32, high8: i32) -> &'static str {
    const N64: [&str; 16] = [
        "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15",
    ];
    const N32: [&str; 16] = [
        "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8d", "r9d", "r10d", "r11d", "r12d", "r13d", "r14d",
        "r15d",
    ];
    const N16: [&str; 16] = [
        "ax", "cx", "dx", "bx", "sp", "bp", "si", "di", "r8w", "r9w", "r10w", "r11w", "r12w", "r13w", "r14w", "r15w",
    ];
    const N8: [&str; 16] = [
        "al", "cl", "dl", "bl", "spl", "bpl", "sil", "dil", "r8b", "r9b", "r10b", "r11b", "r12b", "r13b", "r14b",
        "r15b",
    ];
    const NH8: [&str; 4] = ["ah", "ch", "dh", "bh"];
    if !(0..=15).contains(&reg) {
        return "?";
    }
    if high8 != 0 && reg < 4 {
        return NH8[reg as usize];
    }
    match size {
        1 => N8[reg as usize],
        2 => N16[reg as usize],
        4 => N32[reg as usize],
        _ => N64[reg as usize],
    }
}

/// Appends as snprintf(3) would: copies as much
/// of `text` as fits (leaving room for the terminator) and advance `n` by the full length.
///
/// # Safety
///
/// `b` must be valid for writing `cap` bytes.
unsafe fn put(b: *mut c_char, cap: usize, n: &mut usize, text: &str) {
    let avail = cap.saturating_sub(*n);
    if avail > 0 {
        let copy = text.len().min(avail - 1);
        // SAFETY: `*n + copy + 1 <= cap`, so the writes stay inside the caller's buffer.
        unsafe {
            core::ptr::copy_nonoverlapping(text.as_ptr(), b.add(*n).cast::<u8>(), copy);
            *b.add(*n + copy) = 0;
        }
    }
    *n += text.len();
}

/// # Safety
///
/// `b` must be valid for writing `cap` bytes.
unsafe fn fmt_reg(b: *mut c_char, cap: usize, n: &mut usize, op: &X86Operand) {
    let text = match u32::from(op.kind) {
        OPK_XMM => format!("xmm{}", op.reg),
        OPK_MMX => format!("mm{}", op.reg),
        OPK_ST => format!("st{}", op.reg),
        _ => gpr_name(i32::from(op.reg), i32::from(op.size), i32::from(op.high8)).to_string(),
    };
    // SAFETY: forwarded contract.
    unsafe { put(b, cap, n, &text) };
}

fn size_kw(size: i32) -> &'static str {
    match size {
        1 => "byte",
        2 => "word",
        4 => "dword",
        8 => "qword",
        10 => "tword",
        16 => "xmmword",
        _ => "",
    }
}

/// # Safety
///
/// `b` must be valid for writing `cap` bytes.
unsafe fn fmt_mem(b: *mut c_char, cap: usize, n: &mut usize, insn: &X86Insn, op: &X86Operand) {
    let mut seg = "";
    if u32::from(insn.seg) == crate::cpu::SEG_FS {
        seg = "fs:";
    } else if u32::from(insn.seg) == crate::cpu::SEG_GS {
        seg = "gs:";
    }
    // SAFETY (all `put` calls below): `b` is valid for `cap` bytes by this function's contract.
    if op.riprel != 0 {
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        unsafe {
            put(
                b,
                cap,
                n,
                &format!("{} [0x{:x}]", size_kw(i32::from(op.size)), op.disp as u64),
            )
        };
        return;
    }
    // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
    unsafe { put(b, cap, n, &format!("{} {}[", size_kw(i32::from(op.size)), seg)) };
    let aw = if insn.mode32 != 0 { i32::from(insn.addrsize) } else { 8 };
    let mut any = false;
    if op.base != REG_NONE {
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        unsafe { put(b, cap, n, gpr_name(i32::from(op.base), aw, 0)) };
        any = true;
    }
    if op.index != REG_NONE {
        let text = format!(
            "{}{}*{}",
            if any { "+" } else { "" },
            gpr_name(i32::from(op.index), aw, 0),
            1 << op.scale
        );
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        unsafe { put(b, cap, n, &text) };
        any = true;
    }
    if op.disp != 0 || !any {
        let d = op.disp;
        let text = if d < 0 {
            format!("-0x{:x}", d.wrapping_neg() as u64)
        } else {
            format!("{}0x{:x}", if any { "+" } else { "" }, d as u64)
        };
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        unsafe { put(b, cap, n, &text) };
    }
    // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
    unsafe { put(b, cap, n, "]") };
}

/// # Safety
///
/// `b` must be valid for writing `cap` bytes.
unsafe fn fmt_operand(b: *mut c_char, cap: usize, n: &mut usize, insn: &X86Insn, op: &X86Operand) {
    // SAFETY (all calls below): `b` is valid for `cap` bytes by this function's contract.
    match u32::from(op.kind) {
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        OPK_REG | OPK_XMM | OPK_ST | OPK_MMX => unsafe { fmt_reg(b, cap, n, op) },
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        OPK_MEM => unsafe { fmt_mem(b, cap, n, insn, op) },
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        OPK_IMM => unsafe { put(b, cap, n, &format!("0x{:x}", op.imm)) },
        _ => {}
    }
}

/// # Safety
///
/// `insn` must be valid and `buf` must be valid for writing `cap` bytes.
pub unsafe fn format_insn(insn: *const X86Insn, buf: *mut c_char, cap: usize) {
    if cap == 0 {
        return;
    }
    // SAFETY: caller guarantees `insn` is valid.
    let insn = unsafe { &*insn };
    // SAFETY: `op_name` returns a NUL-terminated static string.
    let name = unsafe { core::ffi::CStr::from_ptr(op_name(u32::from(insn.op))) }
        .to_string_lossy()
        .into_owned();
    let mut n = 0usize;
    // SAFETY (all `put`/`fmt_operand` calls below): the caller guarantees `buf` is valid for `cap` bytes.
    // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
    unsafe { put(buf, cap, &mut n, &name) };
    if u32::from(insn.rep) == REP_REP {
        let mut tmp = format!("rep {name}");
        tmp.truncate(63);
        n = 0;
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        unsafe { put(buf, cap, &mut n, &tmp) };
    } else if u32::from(insn.rep) == REP_REPNE {
        let mut tmp = format!("repne {name}");
        tmp.truncate(63);
        n = 0;
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        unsafe { put(buf, cap, &mut n, &tmp) };
    }
    for i in 0..insn.nops as usize {
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        unsafe { put(buf, cap, &mut n, if i == 0 { " " } else { ", " }) };
        // SAFETY: per the contract, the buffer is valid for `cap` bytes, and `put` stays within them.
        unsafe { fmt_operand(buf, cap, &mut n, insn, &insn.ops[i]) };
    }
    if n >= cap {
        // SAFETY: `cap >= 1`.
        unsafe { *buf.add(cap - 1) = 0 };
    }
}
