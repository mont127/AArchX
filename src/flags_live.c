/*
 * The per-instruction flag def/use table behind flags_live.h.
 *
 * The table drives the JIT's decision to skip computing flags nothing reads, so
 * every entry is a claim about what an instruction may do, and the safe
 * direction is always "defines less, uses more".  DIV/IDIV leave the flags
 * architecturally UNDEFINED, but undefined is not killed: ocerz's interpreter
 * produces specific values there and the differential gate compares them, so
 * they are treated as defined.  Variable shifts and rotates by %cl, RCL/RCR
 * and variable SHLD/SHRD are MAY-define, because a count that masks to zero
 * preserves the flags while any other count writes them - a distinction that
 * cannot be made statically.  With an immediate count it can: ROL and ROR by a
 * nonzero count write CF and OF (OF with the count-1 formula for every count,
 * as x86 hardware and Rosetta do) and pass the rest through, as the
 * interpreter and emit_rot do.  Modelling them as using every
 * flag kept the flags of the add before SHA-256's rotates alive through each
 * round, which then called out to materialize them.  SSE compares define everything (they write ZF/PF/CF and clear
 * OF/SF/AF), bsf/bsr write only ZF and leave the rest, tzcnt/lzcnt write CF and
 * ZF, popcnt writes all.  Outside the compare-into-RFLAGS forms, FCMOVcc and
 * PTEST, the x87 and SSE regions are flag-neutral.
 *
 * Memory-touching instructions are fault barriers: every flag is forced live
 * across them so a guest fault handler observes the flags the hardware would
 * have left.
 */
#include "ocerz/flags_live.h"
#include <stdlib.h>

static int insn_touches_memory(const X86Insn *insn)
{
    switch (insn->op) {
    case OCERZ_OP_LEA: case OCERZ_OP_PREFETCH: case OCERZ_OP_CLFLUSH:
    case OCERZ_OP_NOP:
        return 0;
    case OCERZ_OP_PUSH: case OCERZ_OP_POP: case OCERZ_OP_PUSHF: case OCERZ_OP_POPF:
    case OCERZ_OP_CALL: case OCERZ_OP_RET: case OCERZ_OP_ENTER: case OCERZ_OP_LEAVE:
    case OCERZ_OP_MOVS: case OCERZ_OP_STOS: case OCERZ_OP_LODS:
    case OCERZ_OP_SCAS: case OCERZ_OP_CMPS:
        return 1;
    default:
        break;
    }
    for (int i = 0; i < insn->nops; i++)
        if (insn->ops[i].kind == OCERZ_OPK_MEM)
            return 1;
    return 0;
}

static int fault_barrier_enabled(void)
{
    static int en = -1;
    if (en < 0)
        en = getenv("OCERZ_FAULT_FLAG_BARRIER") ? 1 : 0;
    return en;
}

static void flags_defuse(const X86Insn *insn, uint64_t *def, uint64_t *use,
                         int fault_barrier)
{

    uint64_t d = 0;
    uint64_t u = OCERZ_FL_ALL;

    switch (insn->op) {

    case OCERZ_OP_MOV:
    case OCERZ_OP_MOVZX:
    case OCERZ_OP_MOVSX:
    case OCERZ_OP_MOVSXD:
    case OCERZ_OP_LEA:
    case OCERZ_OP_NOP:
    case OCERZ_OP_PAUSE:
    case OCERZ_OP_PREFETCH:
    case OCERZ_OP_CLFLUSH:
    case OCERZ_OP_MFENCE:
    case OCERZ_OP_LFENCE:
    case OCERZ_OP_SFENCE:
    case OCERZ_OP_BSWAP:
    case OCERZ_OP_NOT:
    case OCERZ_OP_PUSH: case OCERZ_OP_POP: case OCERZ_OP_CALL: case OCERZ_OP_RET:
    case OCERZ_OP_ENTER: case OCERZ_OP_LEAVE: case OCERZ_OP_XCHG: case OCERZ_OP_CBW: case OCERZ_OP_CWD:
    case OCERZ_OP_MOVS: case OCERZ_OP_STOS: case OCERZ_OP_LODS:
    case OCERZ_OP_CLD: case OCERZ_OP_STD:
    case OCERZ_OP_CPUID: case OCERZ_OP_RDTSC: case OCERZ_OP_RDTSCP:
    case OCERZ_OP_MOVSEG: case OCERZ_OP_FXSAVE: case OCERZ_OP_FXRSTOR:
    case OCERZ_OP_LDMXCSR: case OCERZ_OP_STMXCSR: case OCERZ_OP_XGETBV:
    case OCERZ_OP_XSAVE: case OCERZ_OP_XRSTOR: case OCERZ_OP_MOVBE:
    case OCERZ_OP_PDEP: case OCERZ_OP_PEXT: case OCERZ_OP_MULX:
    case OCERZ_OP_RORX: case OCERZ_OP_SARX: case OCERZ_OP_SHLX: case OCERZ_OP_SHRX:
        d = 0;
        u = 0;
        break;
    case OCERZ_OP_POPF:
        d = OCERZ_FL_ALL;
        u = 0;
        break;
    case OCERZ_OP_LAHF:
        d = 0;
        u = OCERZ_SF | OCERZ_ZF | OCERZ_AF | OCERZ_PF | OCERZ_CF;
        break;
    /* The JIT translates these and keeps CF in the deferred record, so the instruction that last set the flags,
       whose record kind the next reader specializes on, must be them, not the compare before. */
    case OCERZ_OP_CLC: case OCERZ_OP_STC:
        d = OCERZ_CF;
        u = 0;
        break;
    case OCERZ_OP_CMC:
        d = OCERZ_CF;
        u = OCERZ_CF;
        break;
    case OCERZ_OP_SAHF:
        d = OCERZ_SF | OCERZ_ZF | OCERZ_AF | OCERZ_PF | OCERZ_CF;
        u = 0;
        break;

    case OCERZ_OP_ADD:
    case OCERZ_OP_SUB:
    case OCERZ_OP_CMP:
    case OCERZ_OP_AND:
    case OCERZ_OP_OR:
    case OCERZ_OP_XOR:
    case OCERZ_OP_TEST:
    case OCERZ_OP_NEG:
        d = OCERZ_FL_ALL;
        u = 0;
        break;

    case OCERZ_OP_MUL:
    case OCERZ_OP_IMUL:
        d = OCERZ_FL_ALL;
        u = 0;
        break;

    case OCERZ_OP_DIV:
    case OCERZ_OP_IDIV:
        d = 0;
        u = 0;
        break;

    case OCERZ_OP_ADC:
    case OCERZ_OP_SBB:
        d = OCERZ_FL_ALL;
        u = OCERZ_CF;
        break;

    case OCERZ_OP_UCOMISS:
    case OCERZ_OP_UCOMISD:
    case OCERZ_OP_COMISS:
    case OCERZ_OP_COMISD:
        d = OCERZ_FL_ALL;
        u = 0;
        break;

    case OCERZ_OP_SETCC:
    case OCERZ_OP_CMOVCC:
        d = 0;
        switch (insn->cc >> 1) {
        case 0: u = OCERZ_OF; break;
        case 1: u = OCERZ_CF; break;
        case 2: u = OCERZ_ZF; break;
        case 3: u = OCERZ_CF | OCERZ_ZF; break;
        case 4: u = OCERZ_SF; break;
        case 5: u = OCERZ_PF; break;
        case 6: u = OCERZ_SF | OCERZ_OF; break;
        default: u = OCERZ_ZF | OCERZ_SF | OCERZ_OF; break;
        }
        break;

    case OCERZ_OP_INC:
    case OCERZ_OP_DEC:
        d = OCERZ_FL_ALL & ~(uint64_t)OCERZ_CF;
        u = 0;
        break;

    case OCERZ_OP_SHL:
    case OCERZ_OP_SHR:
    case OCERZ_OP_SAR:
        if (insn->nops >= 2 && insn->ops[1].kind == OCERZ_OPK_IMM) {
            unsigned cnt = (unsigned)(insn->ops[1].imm &
                                      (insn->ops[0].size == 8 ? 63u : 31u));
            if (cnt == 0) {
                d = 0;
                u = 0;
            } else {
                d = OCERZ_FL_ALL;
                u = 0;
            }
        } else {
            d = OCERZ_FL_ALL;
            u = OCERZ_FL_ALL;
        }
        break;

    case OCERZ_OP_ROL:
    case OCERZ_OP_ROR:
        if (insn->nops >= 2 && insn->ops[1].kind == OCERZ_OPK_IMM) {
            unsigned rcnt = (unsigned)(insn->ops[1].imm &
                                       (insn->ops[0].size == 8 ? 63u : 31u));
            d = rcnt == 0 ? 0 : OCERZ_CF | OCERZ_OF;
            u = 0;
        } else {
            d = OCERZ_FL_ALL;
            u = OCERZ_FL_ALL;
        }
        break;
    case OCERZ_OP_RCL:
    case OCERZ_OP_RCR:
        d = OCERZ_FL_ALL;
        u = OCERZ_FL_ALL;
        break;

    case OCERZ_OP_SCAS:
    case OCERZ_OP_CMPS:
        d = OCERZ_FL_ALL;
        u = OCERZ_FL_ALL;
        break;

    case OCERZ_OP_JCC:
        d = 0;
        switch (insn->cc >> 1) {
        case 0: u = OCERZ_OF; break;
        case 1: u = OCERZ_CF; break;
        case 2: u = OCERZ_ZF; break;
        case 3: u = OCERZ_CF | OCERZ_ZF; break;
        case 4: u = OCERZ_SF; break;
        case 5: u = OCERZ_PF; break;
        case 6: u = OCERZ_SF | OCERZ_OF; break;
        default: u = OCERZ_ZF | OCERZ_SF | OCERZ_OF; break;
        }
        break;

    case OCERZ_OP_JMP:
    case OCERZ_OP_JRCXZ:
    case OCERZ_OP_LOOP:
        d = 0;
        u = 0;
        break;

    case OCERZ_OP_LOOPE:
    case OCERZ_OP_LOOPNE:
        d = 0;
        u = OCERZ_ZF;
        break;

    case OCERZ_OP_FCOMI: case OCERZ_OP_FCOMIP:
    case OCERZ_OP_FUCOMI: case OCERZ_OP_FUCOMIP:
    case OCERZ_OP_PTEST: case OCERZ_OP_VTESTPS: case OCERZ_OP_VTESTPD:
    case OCERZ_OP_PCMPESTRM: case OCERZ_OP_PCMPESTRI: case OCERZ_OP_PCMPISTRM: case OCERZ_OP_PCMPISTRI:
        d = OCERZ_FL_ALL;
        u = 0;
        break;
    case OCERZ_OP_FCMOVCC:
        d = 0;
        u = OCERZ_CF | OCERZ_ZF | OCERZ_PF;
        break;

    case OCERZ_OP_BSF: case OCERZ_OP_BSR:
        d = OCERZ_ZF; u = 0;
        break;
    case OCERZ_OP_TZCNT: case OCERZ_OP_LZCNT:
        d = OCERZ_CF | OCERZ_ZF; u = 0;
        break;
    case OCERZ_OP_POPCNT: case OCERZ_OP_RDRAND:
        d = OCERZ_FL_ALL; u = 0;
        break;
    case OCERZ_OP_ANDN: case OCERZ_OP_BLSR: case OCERZ_OP_BLSMSK: case OCERZ_OP_BLSI: case OCERZ_OP_BZHI:
        d = OCERZ_CF | OCERZ_ZF | OCERZ_SF | OCERZ_OF; u = 0;
        break;
    case OCERZ_OP_BEXTR:
        d = OCERZ_CF | OCERZ_ZF | OCERZ_OF; u = 0;
        break;
    case OCERZ_OP_BT: case OCERZ_OP_BTS: case OCERZ_OP_BTR: case OCERZ_OP_BTC:
        d = OCERZ_CF; u = 0;
        break;
    case OCERZ_OP_SHLD: case OCERZ_OP_SHRD:
        if (insn->nops >= 3 && insn->ops[2].kind == OCERZ_OPK_IMM) {
            unsigned scnt = (unsigned)(insn->ops[2].imm &
                                       (insn->ops[0].size == 8 ? 63u : 31u));
            if (scnt == 0) { d = 0; u = 0; }
            else           { d = OCERZ_FL_ALL; u = 0; }
        } else {
            d = OCERZ_FL_ALL; u = OCERZ_FL_ALL;
        }
        break;
    case OCERZ_OP_XADD: case OCERZ_OP_CMPXCHG:
        d = OCERZ_FL_ALL; u = 0;
        break;

    default:
        if ((insn->op >= OCERZ_OP_X87_FIRST && insn->op < OCERZ_OP_PUSHA) || insn->vex) {
            d = 0;
            u = 0;
        }
        break;
    }

    if (fault_barrier && fault_barrier_enabled() && insn_touches_memory(insn))
        u = OCERZ_FL_ALL;

    *def = d;
    *use = u;
}

void ocerz_flags_defuse(const X86Insn *insn, uint64_t *def, uint64_t *use)
{
    flags_defuse(insn, def, use, 1);
}

void ocerz_flags_defuse_nofault(const X86Insn *insn, uint64_t *def, uint64_t *use)
{
    flags_defuse(insn, def, use, 0);
}
