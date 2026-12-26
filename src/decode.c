/*
 * The x86_64 and i386 instruction decoder: bytes in, one X86Insn out.
 *
 * ---- the mode32 seam ----
 * The i386 additions had to be made without moving 64-bit decode by a single
 * bit, because the decodiff gate compares the two decoders' 64-bit output and
 * must print IDENTICAL.  So rather than sprinkling `if (s->mode32)` through the
 * one-byte map - where one misplaced test would silently change long-mode
 * decode - the whole i386-only slice lives in one function that the main
 * dispatcher calls only when mode32 is set.  Every byte it owns is UNDEFINED in
 * long mode, and it sets *handled even for the architecturally invalid forms
 * (BOUND/LES/LDS with a register r/m), which must report OCERZ_EUNDEF from
 * there rather than fall through to a generic path.  Where a width differs
 * between the modes, the 64-bit arm keeps the literal the decoder has always
 * written and only the 32-bit arm is new.
 *
 * The widths themselves split three ways.  Ops with an EXPLICIT stack operand
 * (PUSH/POP r, PUSH imm, PUSH/POP r/m) take 0x66 as the 16-bit form in both
 * modes.  Ops whose stack traffic is IMPLICIT (RET, LEAVE, PUSHF/POPF) are
 * unconditionally 8 in long mode: the RETW/PUSHFW forms are not implemented and
 * the gate requires that stay so.  Near branches (JMP/CALL rel and r/m, Jcc,
 * LOOP, JrCXZ) have their operand size FORCED to 64 in long mode with 0x66
 * ignored, per the SDM, so only the 32-bit arm is live there.
 *
 * ---- things the reference tools get wrong ----
 * With a 16-bit operand size the SDM has the near branch clear the upper two
 * bytes of EIP outright, which capstone does not model; a target-level diff
 * against it therefore disagrees for a 0x66-prefixed branch whose target
 * crosses 64K, which is why the capstone-checked corpus rows sit below that
 * boundary.  LES/LDS load a far pointer, so their memory operand is 2+opsize -
 * 6 bytes for the 32-bit form - while capstone reports 4 for both and prints no
 * size keyword, which is capstone declining to model m16:32 rather than a fact
 * about the ISA.
 *
 * ---- prefixes and encodings ----
 * 0x40-0x4f are REX only in long mode; in 32-bit mode they are INC/DEC r32 and
 * the prefix loop must leave them intact.  0x67 swaps a mode's default address
 * size for the other size that mode can name: 64<->32 in long mode, 32<->16 in
 * 32-bit mode - and the 16-bit addressing table is nothing like the other one,
 * with no SIB byte, a fixed set of BX/BP bases optionally paired with SI/DI,
 * and the displacement-only form at mod=00 rm=110 instead of rm=101.  0x82 is
 * the i386-only alias of 0x80.  VEX (C5 two-byte, C4 three-byte) is decoded
 * onto the legacy SSE opcode maps and the result tagged, so the interpreter can
 * apply the AVX semantics - non-destructive first source, upper zeroing,
 * 256-bit forms - while the JIT simply declines every VEX instruction.
 *
 * ---- representation ----
 * There is no OCERZ_OPK_SREG: MOVSEG already encodes its destination segment
 * register as a size-1 immediate holding the sreg index, and PUSHSEG/POPSEG
 * follow that convention, with the width actually moved on the stack recorded
 * in insn.opsize.  `mov r/m, Sreg` used to fold the selector into an immediate
 * (CS=0x2b, SS=0x23), which is only true in long mode: 32-bit code in a WoW64
 * process has an LDT code selector, and Wine's RtlCaptureContext stores what it
 * reads here into the context that later decides which mode an iretq returns
 * to.  The direct far CALL/JMP ptr16:32 form is encoded offset-then-selector
 * but recorded selector-first, matching how a far pointer reads as seg:off.
 *
 * A NULL code pointer here is an emulator bug upstream, since every caller goes
 * through ocerz_g2h: say so once and fail the decode rather than fault.  And a
 * missing opcode is not academic - LDDQU is just an unaligned 16-byte load, but
 * Chromium's renderer uses it for SIMD UTF-8 scanning and failing to decode it
 * killed every renderer Steam launched.
 *
 * ---- cost ----
 * The interpreter decodes every instruction it runs, and a translation decodes
 * its block and then, for flag liveness, splicing and fusion, the blocks
 * around it, so this runs several times for each instruction translated.  The
 * shape follows from that.  One table lookup (prefix_kind) says whether a byte
 * is a prefix, so an instruction without one leaves the prefix loop at its
 * first test.  The prefixes are gathered in locals and DecState, all bytes, is
 * built once after them.  The RIP-relative fixup runs only when decode_modrm
 * produced a RIP-relative operand.  The one-byte map is a single switch, so a
 * common opcode is one indirect branch away rather than at the end of a run of
 * range tests.  None of it may change a decode, and decodiff is the gate.
 */
#include <stdio.h>
#include <unistd.h>
#include "ocerz/decode.h"
#include "ocerz/mem.h"
#include "ocerz/cpu.h"
#include "ocerz/flags.h"

typedef struct DecState {
    const uint8_t *base;
    const uint8_t *p;
    const uint8_t *end;
    uint64_t rip;
    X86Insn *out;
    uint8_t has_66;
    uint8_t rep;
    uint8_t mand;
    uint8_t rex_present;
    uint8_t rex_w;
    uint8_t rex_r;
    uint8_t rex_x;
    uint8_t rex_b;
    uint8_t mode32;
    uint8_t addr16;
    uint8_t vex;
    uint8_t vex_l;
    uint8_t vex_w;
    uint8_t vex_vvvv;
    uint8_t riprel;
} DecState;

enum {
    MAND_NONE = 0,
    MAND_66 = 1,
    MAND_F3 = 2,
    MAND_F2 = 3,
};

static int fetch8(DecState *s, uint8_t *v)
{
    if (s->p >= s->end)
        return OCERZ_ETRUNC;
    *v = *s->p++;
    return OCERZ_OK;
}

static int fetch16(DecState *s, uint16_t *v)
{
    if (s->end - s->p < 2)
        return OCERZ_ETRUNC;
    *v = (uint16_t)(s->p[0] | (s->p[1] << 8));
    s->p += 2;
    return OCERZ_OK;
}

static int fetch32(DecState *s, uint32_t *v)
{
    if (s->end - s->p < 4)
        return OCERZ_ETRUNC;
    *v = (uint32_t)s->p[0] | ((uint32_t)s->p[1] << 8) |
         ((uint32_t)s->p[2] << 16) | ((uint32_t)s->p[3] << 24);
    s->p += 4;
    return OCERZ_OK;
}

static int fetch64(DecState *s, uint64_t *v)
{
    if (s->end - s->p < 8)
        return OCERZ_ETRUNC;
    uint64_t r = 0;
    for (int i = 0; i < 8; i++)
        r |= (uint64_t)s->p[i] << (8 * i);
    s->p += 8;
    *v = r;
    return OCERZ_OK;
}

static void set_reg(X86Operand *op, int reg, int size)
{
    op->kind = OCERZ_OPK_REG;
    op->reg = (uint8_t)reg;
    op->size = (uint8_t)size;
    op->high8 = 0;
    op->base = OCERZ_REG_NONE;
    op->index = OCERZ_REG_NONE;
    op->scale = 0;
    op->riprel = 0;
    op->disp = 0;
    op->imm = 0;
}

static void set_reg8(DecState *s, X86Operand *op, int enc)
{
    op->kind = OCERZ_OPK_REG;
    op->size = 1;
    op->base = OCERZ_REG_NONE;
    op->index = OCERZ_REG_NONE;
    op->scale = 0;
    op->riprel = 0;
    op->disp = 0;
    op->imm = 0;
    if (!s->rex_present && enc >= 4 && enc <= 7) {
        op->reg = (uint8_t)(enc - 4);
        op->high8 = 1;
    } else {
        op->reg = (uint8_t)enc;
        op->high8 = 0;
    }
}

static void set_xmm(X86Operand *op, int reg, int size)
{
    op->kind = OCERZ_OPK_XMM;
    op->reg = (uint8_t)reg;
    op->size = (uint8_t)size;
    op->high8 = 0;
    op->base = OCERZ_REG_NONE;
    op->index = OCERZ_REG_NONE;
    op->scale = 0;
    op->riprel = 0;
    op->disp = 0;
    op->imm = 0;
}

static void set_mmx(X86Operand *op, int reg)
{
    set_xmm(op, reg & 7, 8);
    op->kind = OCERZ_OPK_MMX;
}

static void set_st(X86Operand *op, int i)
{
    op->kind = OCERZ_OPK_ST;
    op->reg = (uint8_t)i;
    op->size = 10;
    op->high8 = 0;
    op->base = OCERZ_REG_NONE;
    op->index = OCERZ_REG_NONE;
    op->scale = 0;
    op->riprel = 0;
    op->disp = 0;
    op->imm = 0;
}

static void set_imm(X86Operand *op, uint64_t imm, int size)
{
    op->kind = OCERZ_OPK_IMM;
    op->reg = 0;
    op->size = (uint8_t)size;
    op->high8 = 0;
    op->base = OCERZ_REG_NONE;
    op->index = OCERZ_REG_NONE;
    op->scale = 0;
    op->riprel = 0;
    op->disp = 0;
    op->imm = imm;
}

static int read_imm8s(DecState *s, X86Operand *op, int size)
{
    uint8_t b;
    int e = fetch8(s, &b);
    if (e)
        return e;
    set_imm(op, (uint64_t)ocerz_sext(b, 1), size);
    return OCERZ_OK;
}

static int read_imm16(DecState *s, X86Operand *op)
{
    uint16_t w;
    int e = fetch16(s, &w);
    if (e)
        return e;
    set_imm(op, w, 2);
    return OCERZ_OK;
}

static int read_imm32s(DecState *s, X86Operand *op, int size)
{
    uint32_t d;
    int e = fetch32(s, &d);
    if (e)
        return e;
    set_imm(op, (uint64_t)ocerz_sext(d, 4), size);
    return OCERZ_OK;
}

static int read_imm_sized(DecState *s, X86Operand *op, int opsize)
{
    if (opsize == 2)
        return read_imm16(s, op);
    return read_imm32s(s, op, opsize);
}

static int read_imm64(DecState *s, X86Operand *op)
{
    uint64_t q;
    int e = fetch64(s, &q);
    if (e)
        return e;
    set_imm(op, q, 8);
    return OCERZ_OK;
}

static int cur_len(DecState *s)
{
    return (int)(s->p - s->base);
}

typedef struct ModRM {
    int mod;
    int reg;
    int rm;
    X86Operand mem;
} ModRM;

static int decode_modrm16(DecState *s, ModRM *m, int rm)
{
    static const uint8_t base16[8] = {
        OCERZ_RBX, OCERZ_RBX, OCERZ_RBP, OCERZ_RBP,
        OCERZ_RSI, OCERZ_RDI, OCERZ_RBP, OCERZ_RBX,
    };
    static const uint8_t index16[8] = {
        OCERZ_RSI, OCERZ_RDI, OCERZ_RSI, OCERZ_RDI,
        OCERZ_REG_NONE, OCERZ_REG_NONE, OCERZ_REG_NONE, OCERZ_REG_NONE,
    };
    X86Operand *mo = &m->mem;
    int e;

    if (m->mod == 0 && rm == 6) {
        uint16_t d16;
        e = fetch16(s, &d16);
        if (e)
            return e;
        mo->disp = ocerz_sext(d16, 2);
        return OCERZ_OK;
    }

    mo->base = base16[rm];
    mo->index = index16[rm];
    if (m->mod == 1) {
        uint8_t d8;
        e = fetch8(s, &d8);
        if (e)
            return e;
        mo->disp = ocerz_sext(d8, 1);
    } else if (m->mod == 2) {
        uint16_t d16;
        e = fetch16(s, &d16);
        if (e)
            return e;
        mo->disp = ocerz_sext(d16, 2);
    }
    return OCERZ_OK;
}

static int decode_modrm(DecState *s, ModRM *m, int mem_size)
{
    uint8_t b;
    int e = fetch8(s, &b);
    if (e)
        return e;
    m->mod = (b >> 6) & 3;
    m->reg = ((b >> 3) & 7) | (s->rex_r ? 8 : 0);
    int rm = b & 7;

    if (m->mod == 3) {
        m->rm = rm | (s->rex_b ? 8 : 0);
        m->mem.kind = OCERZ_OPK_NONE;
        return OCERZ_OK;
    }

    X86Operand *mo = &m->mem;
    mo->kind = OCERZ_OPK_MEM;
    mo->reg = 0;
    mo->size = (uint8_t)mem_size;
    mo->high8 = 0;
    mo->base = OCERZ_REG_NONE;
    mo->index = OCERZ_REG_NONE;
    mo->scale = 0;
    mo->riprel = 0;
    mo->disp = 0;
    mo->imm = 0;
    m->rm = -1;

    if (s->addr16)
        return decode_modrm16(s, m, rm);

    int base = -1;
    int has_disp8 = 0;
    int has_disp32 = 0;
    int riprel = 0;

    if (rm == 4) {
        uint8_t sib;
        e = fetch8(s, &sib);
        if (e)
            return e;
        int scale = (sib >> 6) & 3;
        int index = ((sib >> 3) & 7) | (s->rex_x ? 8 : 0);
        int sbase = (sib & 7) | (s->rex_b ? 8 : 0);
        mo->scale = (uint8_t)scale;
        if (((sib >> 3) & 7) == 4 && !s->rex_x)
            mo->index = OCERZ_REG_NONE;
        else
            mo->index = (uint8_t)index;
        if ((sib & 7) == 5 && m->mod == 0) {
            mo->base = OCERZ_REG_NONE;
            has_disp32 = 1;
        } else {
            base = sbase;
        }
    } else if (rm == 5 && m->mod == 0) {
        riprel = !s->mode32;
        has_disp32 = 1;
    } else {
        base = rm | (s->rex_b ? 8 : 0);
    }

    if (m->mod == 1)
        has_disp8 = 1;
    else if (m->mod == 2)
        has_disp32 = 1;

    if (base >= 0)
        mo->base = (uint8_t)base;

    int64_t disp = 0;
    if (has_disp8) {
        uint8_t d8;
        e = fetch8(s, &d8);
        if (e)
            return e;
        disp = ocerz_sext(d8, 1);
    } else if (has_disp32) {
        uint32_t d32;
        e = fetch32(s, &d32);
        if (e)
            return e;
        disp = ocerz_sext(d32, 4);
    }

    if (riprel) {
        s->riprel = 1;
        mo->riprel = 1;
        mo->base = OCERZ_REG_NONE;
        mo->index = OCERZ_REG_NONE;
        mo->disp = disp;
    } else {
        mo->disp = disp;
    }
    return OCERZ_OK;
}

static void fixup_riprel(DecState *s)
{
    for (int i = 0; i < s->out->nops; i++) {
        X86Operand *op = &s->out->ops[i];
        if (op->kind == OCERZ_OPK_MEM && op->riprel)
            op->disp = (int64_t)(s->rip + (uint64_t)cur_len(s) + (uint64_t)op->disp);
    }
}

static void modrm_to_reg(const ModRM *m, X86Operand *op, int size)
{
    set_reg(op, m->rm, size);
}

static void modrm_to_xmm(const ModRM *m, X86Operand *op, int size)
{
    set_xmm(op, m->rm, size);
}

static int rm_is_reg(const ModRM *m)
{
    return m->mod == 3;
}

static void place_rm(DecState *s, const ModRM *m, X86Operand *op, int size, int gpr)
{
    if (rm_is_reg(m)) {
        if (gpr)
            modrm_to_reg(m, op, size);
        else
            modrm_to_xmm(m, op, size);
    } else {
        *op = m->mem;
        op->size = (uint8_t)size;
    }
}

static void place_rm8(DecState *s, const ModRM *m, X86Operand *op)
{
    if (rm_is_reg(m)) {
        set_reg8(s, op, m->rm);
    } else {
        *op = m->mem;
        op->size = 1;
    }
}

static int opsize_default(DecState *s)
{
    if (s->rex_w)
        return 8;
    if (s->has_66)
        return 2;
    return 4;
}

static int opsize_stack(DecState *s)
{
    if (s->has_66)
        return 2;
    return s->mode32 ? 4 : 8;
}

static int opsize_stack_implicit(DecState *s)
{
    if (!s->mode32)
        return 8;
    return s->has_66 ? 2 : 4;
}

static int opsize_nearbranch(DecState *s)
{
    if (!s->mode32)
        return 8;
    return s->has_66 ? 2 : 4;
}

static void set_op(DecState *s, int op)
{
    s->out->op = (uint16_t)op;
}

static int alu_op_for(int idx)
{
    switch (idx) {
    case 0: return OCERZ_OP_ADD;
    case 1: return OCERZ_OP_OR;
    case 2: return OCERZ_OP_ADC;
    case 3: return OCERZ_OP_SBB;
    case 4: return OCERZ_OP_AND;
    case 5: return OCERZ_OP_SUB;
    case 6: return OCERZ_OP_XOR;
    default: return OCERZ_OP_CMP;
    }
}

static int shift_op_for(int idx)
{
    switch (idx) {
    case 0: return OCERZ_OP_ROL;
    case 1: return OCERZ_OP_ROR;
    case 2: return OCERZ_OP_RCL;
    case 3: return OCERZ_OP_RCR;
    case 4: return OCERZ_OP_SHL;
    case 5: return OCERZ_OP_SHR;
    case 6: return OCERZ_OP_SHL;
    default: return OCERZ_OP_SAR;
    }
}

static int alu_rm_r(DecState *s, int idx, int byte_form, int reg_is_dst)
{
    ModRM m;
    int size = byte_form ? 1 : opsize_default(s);
    int e = decode_modrm(s, &m, size);
    if (e)
        return e;
    set_op(s, alu_op_for(idx));
    s->out->opsize = (uint8_t)size;
    s->out->nops = 2;
    if (reg_is_dst) {
        if (byte_form)
            set_reg8(s, &s->out->ops[0], m.reg);
        else
            set_reg(&s->out->ops[0], m.reg, size);
        if (byte_form)
            place_rm8(s, &m, &s->out->ops[1]);
        else
            place_rm(s, &m, &s->out->ops[1], size, 1);
    } else {
        if (byte_form)
            place_rm8(s, &m, &s->out->ops[0]);
        else
            place_rm(s, &m, &s->out->ops[0], size, 1);
        if (byte_form)
            set_reg8(s, &s->out->ops[1], m.reg);
        else
            set_reg(&s->out->ops[1], m.reg, size);
    }
    return OCERZ_OK;
}

static int alu_acc_imm(DecState *s, int idx, int byte_form)
{
    int size = byte_form ? 1 : opsize_default(s);
    set_op(s, alu_op_for(idx));
    s->out->opsize = (uint8_t)size;
    s->out->nops = 2;
    if (byte_form)
        set_reg8(s, &s->out->ops[0], 0);
    else
        set_reg(&s->out->ops[0], 0, size);
    if (byte_form)
        return read_imm8s(s, &s->out->ops[1], 1);
    return read_imm_sized(s, &s->out->ops[1], size);
}

static int set_cc_from_low(DecState *s, int lo4)
{
    s->out->cc = (uint8_t)lo4;
    return OCERZ_OK;
}

static int branch_rel(DecState *s, int op, int rel_size, int lo4_for_cc)
{
    int e;
    X86Operand tmp;
    int osize = opsize_nearbranch(s);
    if (rel_size == 1) {
        e = read_imm8s(s, &tmp, 8);
    } else if (osize == 2) {
        uint16_t w;
        e = fetch16(s, &w);
        if (!e)
            set_imm(&tmp, (uint64_t)ocerz_sext(w, 2), 2);
    } else {
        e = read_imm32s(s, &tmp, 8);
    }
    if (e)
        return e;
    set_op(s, op);
    s->out->opsize = (uint8_t)osize;
    if (lo4_for_cc >= 0)
        set_cc_from_low(s, lo4_for_cc);
    uint64_t target = s->rip + (uint64_t)cur_len(s) + tmp.imm;
    if (osize == 4)
        target &= 0xffffffffull;
    else if (osize == 2)
        target &= 0xffffull;
    set_imm(&s->out->ops[0], target, osize);
    s->out->nops = 1;
    return OCERZ_OK;
}

static int decode_0f(DecState *s, uint8_t op2);
static int decode_0f38(DecState *s);
static int decode_0f3a(DecState *s);
static int decode_x87(DecState *s, uint8_t op);

static int decode_one_byte(DecState *s, uint8_t op);

static int vex_finish(DecState *s);

static int decode_vex(DecState *s, uint8_t op)
{
    uint8_t p1, p2;
    int e = fetch8(s, &p1);
    if (e)
        return e;
    int map = 1, w = 0;
    if (op == 0xc4) {
        e = fetch8(s, &p2);
        if (e)
            return e;
        s->rex_r = !((p1 >> 7) & 1);
        s->rex_x = !((p1 >> 6) & 1);
        s->rex_b = !((p1 >> 5) & 1);
        map = p1 & 0x1f;
        w = (p2 >> 7) & 1;
    } else {
        s->rex_r = !((p1 >> 7) & 1);
        s->rex_x = 0;
        s->rex_b = 0;
        p2 = p1;
    }
    s->rex_present = 1;
    s->rex_w = w;
    s->vex = 1;
    s->vex_w = w;
    s->vex_l = (p2 >> 2) & 1;
    s->vex_vvvv = (~p2 >> 3) & 0xf;
    int pp = p2 & 3;
    s->mand = pp == 0 ? MAND_NONE : pp == 1 ? MAND_66 : pp == 2 ? MAND_F3 : MAND_F2;
    s->has_66 = (pp == 1);
    s->rep = pp == 2 ? OCERZ_REP_REP : pp == 3 ? OCERZ_REP_REPNE : OCERZ_REP_NONE;
    int r;
    if (map == 1) {
        uint8_t op2;
        e = fetch8(s, &op2);
        if (e)
            return e;
        r = decode_0f(s, op2);
    } else if (map == 2) {
        r = decode_0f38(s);
    } else if (map == 3) {
        r = decode_0f3a(s);
    } else {
        return OCERZ_EUNDEF;
    }
    if (r != OCERZ_OK)
        return r;
    return vex_finish(s);
}

static int vex_finish(DecState *s)
{
    X86Insn *o = s->out;
    o->vex = (uint8_t)(OCERZ_VEX_PRESENT | (s->vex_l ? OCERZ_VEX_L : 0) | (s->vex_w ? OCERZ_VEX_W : 0));
    o->vvvv = (uint8_t)s->vex_vvvv;
    switch (o->op) {
    case OCERZ_OP_ADDPS: case OCERZ_OP_ADDPD: case OCERZ_OP_ADDSS: case OCERZ_OP_ADDSD:
    case OCERZ_OP_SUBPS: case OCERZ_OP_SUBPD: case OCERZ_OP_SUBSS: case OCERZ_OP_SUBSD:
    case OCERZ_OP_MULPS: case OCERZ_OP_MULPD: case OCERZ_OP_MULSS: case OCERZ_OP_MULSD:
    case OCERZ_OP_DIVPS: case OCERZ_OP_DIVPD: case OCERZ_OP_DIVSS: case OCERZ_OP_DIVSD:
    case OCERZ_OP_MINPS: case OCERZ_OP_MINPD: case OCERZ_OP_MINSS: case OCERZ_OP_MINSD:
    case OCERZ_OP_MAXPS: case OCERZ_OP_MAXPD: case OCERZ_OP_MAXSS: case OCERZ_OP_MAXSD:
    case OCERZ_OP_SQRTSS: case OCERZ_OP_SQRTSD: case OCERZ_OP_RSQRTSS: case OCERZ_OP_RCPSS:
    case OCERZ_OP_HADDPS: case OCERZ_OP_HADDPD: case OCERZ_OP_HSUBPS: case OCERZ_OP_HSUBPD:
    case OCERZ_OP_ADDSUBPS: case OCERZ_OP_ADDSUBPD:
    case OCERZ_OP_ANDPS: case OCERZ_OP_ANDNPS: case OCERZ_OP_ORPS: case OCERZ_OP_XORPS:
    case OCERZ_OP_PAND: case OCERZ_OP_PANDN: case OCERZ_OP_POR: case OCERZ_OP_PXOR:
    case OCERZ_OP_CMPPS: case OCERZ_OP_CMPPD: case OCERZ_OP_CMPSS: case OCERZ_OP_CMPSDX:
    case OCERZ_OP_PCMPEQB: case OCERZ_OP_PCMPEQW: case OCERZ_OP_PCMPEQD: case OCERZ_OP_PCMPEQQ:
    case OCERZ_OP_PCMPGTB: case OCERZ_OP_PCMPGTW: case OCERZ_OP_PCMPGTD: case OCERZ_OP_PCMPGTQ:
    case OCERZ_OP_CVTSI2SS: case OCERZ_OP_CVTSI2SD: case OCERZ_OP_CVTSS2SD: case OCERZ_OP_CVTSD2SS:
    case OCERZ_OP_PADDB: case OCERZ_OP_PADDW: case OCERZ_OP_PADDD: case OCERZ_OP_PADDQ:
    case OCERZ_OP_PSUBB: case OCERZ_OP_PSUBW: case OCERZ_OP_PSUBD: case OCERZ_OP_PSUBQ:
    case OCERZ_OP_PADDSB: case OCERZ_OP_PADDSW: case OCERZ_OP_PADDUSB: case OCERZ_OP_PADDUSW:
    case OCERZ_OP_PSUBSB: case OCERZ_OP_PSUBSW: case OCERZ_OP_PSUBUSB: case OCERZ_OP_PSUBUSW:
    case OCERZ_OP_PMULLW: case OCERZ_OP_PMULLD: case OCERZ_OP_PMULHW: case OCERZ_OP_PMULHUW:
    case OCERZ_OP_PMULUDQ: case OCERZ_OP_PMULDQ: case OCERZ_OP_PMADDWD: case OCERZ_OP_PAVGB: case OCERZ_OP_PAVGW:
    case OCERZ_OP_PMAXUB: case OCERZ_OP_PMAXSW: case OCERZ_OP_PMINUB: case OCERZ_OP_PMINSW:
    case OCERZ_OP_PMAXSB: case OCERZ_OP_PMAXSD: case OCERZ_OP_PMAXUW: case OCERZ_OP_PMAXUD:
    case OCERZ_OP_PMINSB: case OCERZ_OP_PMINSD: case OCERZ_OP_PMINUW: case OCERZ_OP_PMINUD:
    case OCERZ_OP_PSADBW: case OCERZ_OP_PHADDW: case OCERZ_OP_PHADDD: case OCERZ_OP_PHADDSW:
    case OCERZ_OP_PHSUBW: case OCERZ_OP_PHSUBD: case OCERZ_OP_PHSUBSW:
    case OCERZ_OP_PSIGNB: case OCERZ_OP_PSIGNW: case OCERZ_OP_PSIGND:
    case OCERZ_OP_PMADDUBSW: case OCERZ_OP_PMULHRSW:
    case OCERZ_OP_PACKSSWB: case OCERZ_OP_PACKSSDW: case OCERZ_OP_PACKUSWB: case OCERZ_OP_PACKUSDW:
    case OCERZ_OP_PUNPCKLBW: case OCERZ_OP_PUNPCKLWD: case OCERZ_OP_PUNPCKLDQ: case OCERZ_OP_PUNPCKLQDQ:
    case OCERZ_OP_PUNPCKHBW: case OCERZ_OP_PUNPCKHWD: case OCERZ_OP_PUNPCKHDQ: case OCERZ_OP_PUNPCKHQDQ:
    case OCERZ_OP_PSHUFB: case OCERZ_OP_PALIGNR: case OCERZ_OP_SHUFPS: case OCERZ_OP_SHUFPD:
    case OCERZ_OP_UNPCKLPS: case OCERZ_OP_UNPCKHPS: case OCERZ_OP_UNPCKLPD: case OCERZ_OP_UNPCKHPD:
    case OCERZ_OP_PINSRB: case OCERZ_OP_PINSRW: case OCERZ_OP_PINSRD: case OCERZ_OP_PINSRQ: case OCERZ_OP_INSERTPS:
    case OCERZ_OP_PBLENDW: case OCERZ_OP_BLENDPS: case OCERZ_OP_BLENDPD:
    case OCERZ_OP_ROUNDSS: case OCERZ_OP_ROUNDSD: case OCERZ_OP_DPPS: case OCERZ_OP_DPPD: case OCERZ_OP_MPSADBW:
    case OCERZ_OP_PCLMULQDQ: case OCERZ_OP_AESENC: case OCERZ_OP_AESENCLAST: case OCERZ_OP_AESDEC: case OCERZ_OP_AESDECLAST:
    case OCERZ_OP_MOVLHPS: case OCERZ_OP_MOVHLPS:
    case OCERZ_OP_VINSERTF128: case OCERZ_OP_VPERM2F128:
    case OCERZ_OP_VINSERTI128: case OCERZ_OP_VPERM2I128: case OCERZ_OP_VPBLENDD:
    case OCERZ_OP_VPERMD: case OCERZ_OP_VPERMPS:
    case OCERZ_OP_VPSLLVD: case OCERZ_OP_VPSLLVQ: case OCERZ_OP_VPSRLVD: case OCERZ_OP_VPSRLVQ: case OCERZ_OP_VPSRAVD:
    case OCERZ_OP_VPMASKMOVD: case OCERZ_OP_VPMASKMOVQ: case OCERZ_OP_VMASKMOVPS: case OCERZ_OP_VMASKMOVPD:
        o->vex |= OCERZ_VEX_NDS;
        break;
    case OCERZ_OP_VPERMILPS: case OCERZ_OP_VPERMILPD:
        if (o->ops[2].kind != OCERZ_OPK_IMM)
            o->vex |= OCERZ_VEX_NDS;
        break;
    case OCERZ_OP_MOVSS: case OCERZ_OP_MOVSDX:
        if (o->ops[0].kind == OCERZ_OPK_XMM && o->ops[1].kind == OCERZ_OPK_XMM)
            o->vex |= OCERZ_VEX_NDS;
        break;
    case OCERZ_OP_MOVLPS: case OCERZ_OP_MOVHPS:
        if (o->ops[0].kind == OCERZ_OPK_XMM)
            o->vex |= OCERZ_VEX_NDS;
        break;
    case OCERZ_OP_PSLLW: case OCERZ_OP_PSLLD: case OCERZ_OP_PSLLQ:
    case OCERZ_OP_PSRLW: case OCERZ_OP_PSRLD: case OCERZ_OP_PSRLQ:
    case OCERZ_OP_PSRAW: case OCERZ_OP_PSRAD:
    case OCERZ_OP_PSLLDQ: case OCERZ_OP_PSRLDQ:
        if (o->ops[1].kind == OCERZ_OPK_IMM) {
            o->ops[2] = o->ops[0];
            set_xmm(&o->ops[0], s->vex_vvvv, 16);
            o->nops = 3;
            o->vex |= OCERZ_VEX_NDD;
        } else {
            o->vex |= OCERZ_VEX_NDS;
        }
        break;
    case OCERZ_OP_BLENDVPS: case OCERZ_OP_BLENDVPD: case OCERZ_OP_PBLENDVB:
        o->vex |= OCERZ_VEX_NDS | OCERZ_VEX_IS4;
        break;
    case OCERZ_OP_VPBROADCASTB:
        if (o->ops[1].kind == OCERZ_OPK_MEM) o->ops[1].size = 1;
        break;
    case OCERZ_OP_VPBROADCASTW:
        if (o->ops[1].kind == OCERZ_OPK_MEM) o->ops[1].size = 2;
        break;
    case OCERZ_OP_VBROADCASTSS: case OCERZ_OP_VPBROADCASTD:
        if (o->ops[1].kind == OCERZ_OPK_MEM) o->ops[1].size = 4;
        break;
    case OCERZ_OP_VBROADCASTSD: case OCERZ_OP_VPBROADCASTQ:
        if (o->ops[1].kind == OCERZ_OPK_MEM) o->ops[1].size = 8;
        break;
    case OCERZ_OP_VCVTPH2PS:
        if (o->ops[1].kind == OCERZ_OPK_MEM) o->ops[1].size = (uint8_t)(s->vex_l ? 16 : 8);
        break;
    case OCERZ_OP_VCVTPS2PH:
        if (o->ops[0].kind == OCERZ_OPK_MEM) o->ops[0].size = (uint8_t)(s->vex_l ? 16 : 8);
        break;
    default:
        if (o->op >= OCERZ_OP_VFMA_FIRST && o->op <= OCERZ_OP_VFMA_LAST)
            o->vex |= OCERZ_VEX_NDS;
        break;
    }
    return OCERZ_OK;
}

enum {
    PFX_LEGACY = 1,
    PFX_REX = 2,
};

static const uint8_t prefix_kind[256] = {
    [0x26] = PFX_LEGACY, [0x2e] = PFX_LEGACY, [0x36] = PFX_LEGACY, [0x3e] = PFX_LEGACY,
    [0x40] = PFX_REX, [0x41] = PFX_REX, [0x42] = PFX_REX, [0x43] = PFX_REX,
    [0x44] = PFX_REX, [0x45] = PFX_REX, [0x46] = PFX_REX, [0x47] = PFX_REX,
    [0x48] = PFX_REX, [0x49] = PFX_REX, [0x4a] = PFX_REX, [0x4b] = PFX_REX,
    [0x4c] = PFX_REX, [0x4d] = PFX_REX, [0x4e] = PFX_REX, [0x4f] = PFX_REX,
    [0x64] = PFX_LEGACY, [0x65] = PFX_LEGACY, [0x66] = PFX_LEGACY, [0x67] = PFX_LEGACY,
    [0xf0] = PFX_LEGACY, [0xf2] = PFX_LEGACY, [0xf3] = PFX_LEGACY,
};

int ocerz_decode_mode(const uint8_t *code, size_t avail, uint64_t rip,
                      X86Insn *out, int mode32)
{
    if (!code) {
        static int said;
        if (!said) {
            said = 1;
            fprintf(stderr, "ocerz: DECODE-NULL[%d] rip=%#llx mode32=%d avail=%zu low_base=%#llx top_base=%#llx guest_base=%#llx\n",
                    (int)getpid(), (unsigned long long)rip, mode32, avail,
                    (unsigned long long)ocerz_low_base, (unsigned long long)ocerz_top_base,
                    (unsigned long long)ocerz_guest_base);
        }
        return OCERZ_ETRUNC;
    }
    memset(out, 0, sizeof(*out));
    out->rip = rip;
    out->mode32 = (uint8_t)(mode32 ? 1 : 0);
    for (int i = 0; i < 3; i++) {
        out->ops[i].base = OCERZ_REG_NONE;
        out->ops[i].index = OCERZ_REG_NONE;
    }

    const uint8_t *p = code;
    const uint8_t *end = code + (avail > 16 ? 16 : avail);
    unsigned kinds = mode32 ? PFX_LEGACY : PFX_LEGACY | PFX_REX;
    int has_66 = 0, has_67 = 0, has_f0 = 0, last_f23 = 0;
    int rep = OCERZ_REP_NONE, mand = MAND_NONE, seg = OCERZ_SEG_NONE;
    int rex = 0;
    for (;;) {
        if (p >= end)
            return avail >= 16 ? OCERZ_ETOOLONG : OCERZ_ETRUNC;
        uint8_t b = *p;
        unsigned kind = prefix_kind[b] & kinds;
        if (!kind)
            break;
        p++;
        if (kind == PFX_REX) {
            rex = b;
            continue;
        }
        rex = 0;
        switch (b) {
        case 0x66:
            has_66 = 1;
            if (last_f23 == 0)
                mand = MAND_66;
            break;
        case 0x67:
            has_67 = 1;
            break;
        case 0xf0:
            has_f0 = 1;
            break;
        case 0xf2:
            rep = OCERZ_REP_REPNE;
            mand = MAND_F2;
            last_f23 = 1;
            break;
        case 0xf3:
            rep = OCERZ_REP_REP;
            mand = MAND_F3;
            last_f23 = 1;
            break;
        case 0x64:
            seg = OCERZ_SEG_FS;
            break;
        case 0x65:
            seg = OCERZ_SEG_GS;
            break;
        case 0x26:
        case 0x2e:
        case 0x36:
        case 0x3e:
            seg = OCERZ_SEG_NONE;
            break;
        }
    }

    DecState s = {
        .base = code,
        .p = p,
        .end = end,
        .rip = rip,
        .has_66 = has_66,
        .rep = rep,
        .mand = mand,
        .rex_present = rex != 0,
        .rex_w = (rex >> 3) & 1,
        .rex_r = (rex >> 2) & 1,
        .rex_x = (rex >> 1) & 1,
        .rex_b = rex & 1,
        .mode32 = mode32 ? 1 : 0,
        .out = out,
    };
    out->addrsize = s.mode32 ? (has_67 ? 2 : 4) : (has_67 ? 4 : 8);
    s.addr16 = (out->addrsize == 2);
    out->seg = (uint8_t)seg;
    out->lock = (uint8_t)(has_f0 ? 1 : 0);
    out->rep = (uint8_t)OCERZ_REP_NONE;

    uint8_t op;
    int e = fetch8(&s, &op);
    int r;
    if (e) {
        r = e;
    } else if (!s.mode32 && (op == 0xc4 || op == 0xc5)) {
        r = decode_vex(&s, op);
    } else if (op == 0x0f) {
        uint8_t op2;
        e = fetch8(&s, &op2);
        if (e)
            r = e;
        else if (op2 == 0x38)
            r = decode_0f38(&s);
        else if (op2 == 0x3a)
            r = decode_0f3a(&s);
        else
            r = decode_0f(&s, op2);
    } else if (op >= 0xd8 && op <= 0xdf) {
        r = decode_x87(&s, op);
    } else {
        r = decode_one_byte(&s, op);
    }

    if (r == OCERZ_ETRUNC && avail >= 16)
        return OCERZ_ETOOLONG;
    if (r != OCERZ_OK)
        return r;

    if (s.riprel)
        fixup_riprel(&s);

    int len = cur_len(&s);
    if (len > 15)
        return OCERZ_ETOOLONG;
    out->len = (uint8_t)len;
    return OCERZ_OK;
}

static int group1(DecState *s, uint8_t op)
{
    ModRM m;
    int byte_form = (op == 0x80 || op == 0x82);
    int size = byte_form ? 1 : opsize_default(s);
    int e = decode_modrm(s, &m, size);
    if (e)
        return e;
    set_op(s, alu_op_for(m.reg & 7));
    s->out->opsize = (uint8_t)size;
    s->out->nops = 2;
    if (byte_form)
        place_rm8(s, &m, &s->out->ops[0]);
    else
        place_rm(s, &m, &s->out->ops[0], size, 1);
    if (op == 0x80 || op == 0x82)
        return read_imm8s(s, &s->out->ops[1], 1);
    if (op == 0x83)
        return read_imm8s(s, &s->out->ops[1], size);
    return read_imm_sized(s, &s->out->ops[1], size);
}

static int group2(DecState *s, uint8_t op)
{
    ModRM m;
    int byte_form = (op == 0xc0 || op == 0xd0 || op == 0xd2);
    int size = byte_form ? 1 : opsize_default(s);
    int e = decode_modrm(s, &m, size);
    if (e)
        return e;
    set_op(s, shift_op_for(m.reg & 7));
    s->out->opsize = (uint8_t)size;
    s->out->nops = 2;
    if (byte_form)
        place_rm8(s, &m, &s->out->ops[0]);
    else
        place_rm(s, &m, &s->out->ops[0], size, 1);
    if (op == 0xc0 || op == 0xc1) {
        return read_imm8s(s, &s->out->ops[1], 1);
    } else if (op == 0xd0 || op == 0xd1) {
        set_imm(&s->out->ops[1], 1, 1);
        return OCERZ_OK;
    } else {
        set_reg(&s->out->ops[1], OCERZ_RCX, 1);
        return OCERZ_OK;
    }
}

static int group3(DecState *s, uint8_t op)
{
    ModRM m;
    int byte_form = (op == 0xf6);
    int size = byte_form ? 1 : opsize_default(s);
    int e = decode_modrm(s, &m, size);
    if (e)
        return e;
    int idx = m.reg & 7;
    s->out->opsize = (uint8_t)size;
    switch (idx) {
    case 0:
    case 1:
        set_op(s, OCERZ_OP_TEST);
        s->out->nops = 2;
        if (byte_form) {
            place_rm8(s, &m, &s->out->ops[0]);
            return read_imm8s(s, &s->out->ops[1], 1);
        }
        place_rm(s, &m, &s->out->ops[0], size, 1);
        return read_imm_sized(s, &s->out->ops[1], size);
    case 2:
        set_op(s, OCERZ_OP_NOT);
        break;
    case 3:
        set_op(s, OCERZ_OP_NEG);
        break;
    case 4:
        set_op(s, OCERZ_OP_MUL);
        break;
    case 5:
        set_op(s, OCERZ_OP_IMUL);
        break;
    case 6:
        set_op(s, OCERZ_OP_DIV);
        break;
    default:
        set_op(s, OCERZ_OP_IDIV);
        break;
    }
    s->out->nops = 1;
    if (byte_form)
        place_rm8(s, &m, &s->out->ops[0]);
    else
        place_rm(s, &m, &s->out->ops[0], size, 1);
    return OCERZ_OK;
}

static int group45(DecState *s, uint8_t op)
{
    ModRM m;
    if (op == 0xfe) {
        int e = decode_modrm(s, &m, 1);
        if (e)
            return e;
        int idx = m.reg & 7;
        if (idx == 0)
            set_op(s, OCERZ_OP_INC);
        else if (idx == 1)
            set_op(s, OCERZ_OP_DEC);
        else
            return OCERZ_EUNDEF;
        s->out->opsize = 1;
        s->out->nops = 1;
        place_rm8(s, &m, &s->out->ops[0]);
        return OCERZ_OK;
    }

    int size = opsize_default(s);
    int e = decode_modrm(s, &m, size);
    if (e)
        return e;
    int idx = m.reg & 7;
    switch (idx) {
    case 0:
        set_op(s, OCERZ_OP_INC);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        place_rm(s, &m, &s->out->ops[0], size, 1);
        return OCERZ_OK;
    case 1:
        set_op(s, OCERZ_OP_DEC);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        place_rm(s, &m, &s->out->ops[0], size, 1);
        return OCERZ_OK;
    case 2: {
        int bsize = opsize_nearbranch(s);
        set_op(s, OCERZ_OP_CALL);
        s->out->opsize = (uint8_t)bsize;
        s->out->nops = 1;
        place_rm(s, &m, &s->out->ops[0], bsize, 1);
        return OCERZ_OK;
    }
    case 4: {
        int bsize = opsize_nearbranch(s);
        set_op(s, OCERZ_OP_JMP);
        s->out->opsize = (uint8_t)bsize;
        s->out->nops = 1;
        place_rm(s, &m, &s->out->ops[0], bsize, 1);
        return OCERZ_OK;
    }
    case 6: {
        int psize = opsize_stack(s);
        set_op(s, OCERZ_OP_PUSH);
        s->out->opsize = (uint8_t)psize;
        s->out->nops = 1;
        place_rm(s, &m, &s->out->ops[0], psize, 1);
        return OCERZ_OK;
    }
    case 3:
    case 5: {

        if (rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, idx == 3 ? OCERZ_OP_CALLF : OCERZ_OP_JMPF);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        place_rm(s, &m, &s->out->ops[0], size, 1);
        return OCERZ_OK;
    }
    default:
        return OCERZ_EUNDEF;
    }
}

static int decode_i386_only(DecState *s, uint8_t op, int *handled)
{
    int e;

    *handled = 1;

    if (op >= 0x40 && op <= 0x4f) {
        int size = opsize_default(s);
        set_op(s, (op < 0x48) ? OCERZ_OP_INC : OCERZ_OP_DEC);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        set_reg(&s->out->ops[0], op & 7, size);
        return OCERZ_OK;
    }

    switch (op) {

    case 0x06: case 0x0e: case 0x16: case 0x1e:
    case 0x07:            case 0x17: case 0x1f: {
        static const uint8_t sreg_of[4] = {
            OCERZ_SREG_ES, OCERZ_SREG_CS, OCERZ_SREG_SS, OCERZ_SREG_DS,
        };
        int is_pop = (op & 1);
        set_op(s, is_pop ? OCERZ_OP_POPSEG : OCERZ_OP_PUSHSEG);
        s->out->opsize = (uint8_t)opsize_stack(s);
        s->out->nops = 1;
        set_imm(&s->out->ops[0], sreg_of[(op >> 3) & 3], 1);
        return OCERZ_OK;
    }

    case 0x27:
        set_op(s, OCERZ_OP_DAA);
        s->out->opsize = 1;
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x2f:
        set_op(s, OCERZ_OP_DAS);
        s->out->opsize = 1;
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x37:
        set_op(s, OCERZ_OP_AAA);
        s->out->opsize = 2;
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x3f:
        set_op(s, OCERZ_OP_AAS);
        s->out->opsize = 2;
        s->out->nops = 0;
        return OCERZ_OK;

    case 0x60:
        set_op(s, OCERZ_OP_PUSHA);
        s->out->opsize = (uint8_t)opsize_stack(s);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x61:
        set_op(s, OCERZ_OP_POPA);
        s->out->opsize = (uint8_t)opsize_stack(s);
        s->out->nops = 0;
        return OCERZ_OK;

    case 0x62: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size * 2);
        if (e)
            return e;
        if (rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_BOUND);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size * 2, 1);
        return OCERZ_OK;
    }

    case 0x82:
        return group1(s, op);

    case 0x9a:
    case 0xea: {
        int size = opsize_default(s);
        X86Operand off, sel;
        e = read_imm_sized(s, &off, size);
        if (e)
            return e;
        e = read_imm16(s, &sel);
        if (e)
            return e;
        set_op(s, (op == 0x9a) ? OCERZ_OP_CALLF : OCERZ_OP_JMPF);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        s->out->ops[0] = sel;
        s->out->ops[1] = off;
        return OCERZ_OK;
    }

    case 0xc4:
    case 0xc5: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size + 2);
        if (e)
            return e;
        if (rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, (op == 0xc4) ? OCERZ_OP_LES : OCERZ_OP_LDS);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size + 2, 1);
        return OCERZ_OK;
    }

    case 0xce:
        set_op(s, OCERZ_OP_INTO);
        s->out->nops = 0;
        return OCERZ_OK;

    case 0xd4:
    case 0xd5: {
        set_op(s, (op == 0xd4) ? OCERZ_OP_AAM : OCERZ_OP_AAD);
        s->out->opsize = 2;
        s->out->nops = 1;
        uint8_t b;
        e = fetch8(s, &b);
        if (e)
            return e;
        set_imm(&s->out->ops[0], b, 1);
        return OCERZ_OK;
    }

    case 0xd6:
        set_op(s, OCERZ_OP_SALC);
        s->out->opsize = 1;
        s->out->nops = 0;
        return OCERZ_OK;
    }

    *handled = 0;
    return OCERZ_EUNDEF;
}

static int decode_one_byte(DecState *s, uint8_t op)
{
    int e;

    if (s->mode32) {
        int handled = 0;
        e = decode_i386_only(s, op, &handled);
        if (handled)
            return e;
    }

    switch (op) {
    case 0x00: case 0x01: case 0x02: case 0x03: case 0x04: case 0x05:
    case 0x08: case 0x09: case 0x0a: case 0x0b: case 0x0c: case 0x0d:
    case 0x10: case 0x11: case 0x12: case 0x13: case 0x14: case 0x15:
    case 0x18: case 0x19: case 0x1a: case 0x1b: case 0x1c: case 0x1d:
    case 0x20: case 0x21: case 0x22: case 0x23: case 0x24: case 0x25:
    case 0x28: case 0x29: case 0x2a: case 0x2b: case 0x2c: case 0x2d:
    case 0x30: case 0x31: case 0x32: case 0x33: case 0x34: case 0x35:
    case 0x38: case 0x39: case 0x3a: case 0x3b: case 0x3c: case 0x3d: {
        int hi = op >> 3;
        switch (op & 7) {
        case 0:
            return alu_rm_r(s, hi, 1, 0);
        case 1:
            return alu_rm_r(s, hi, 0, 0);
        case 2:
            return alu_rm_r(s, hi, 1, 1);
        case 3:
            return alu_rm_r(s, hi, 0, 1);
        case 4:
            return alu_acc_imm(s, hi, 1);
        default:
            return alu_acc_imm(s, hi, 0);
        }
    }
    case 0x50: case 0x51: case 0x52: case 0x53: case 0x54: case 0x55: case 0x56: case 0x57: {
        int reg = (op - 0x50) | (s->rex_b ? 8 : 0);
        int size = opsize_stack(s);
        set_op(s, OCERZ_OP_PUSH);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        set_reg(&s->out->ops[0], reg, size);
        return OCERZ_OK;
    }
    case 0x58: case 0x59: case 0x5a: case 0x5b: case 0x5c: case 0x5d: case 0x5e: case 0x5f: {
        int reg = (op - 0x58) | (s->rex_b ? 8 : 0);
        int size = opsize_stack(s);
        set_op(s, OCERZ_OP_POP);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        set_reg(&s->out->ops[0], reg, size);
        return OCERZ_OK;
    }
    case 0x63: {
        ModRM m;
        int dsize = s->rex_w ? 8 : 4;
        e = decode_modrm(s, &m, 4);
        if (e)
            return e;
        set_op(s, OCERZ_OP_MOVSXD);
        s->out->opsize = (uint8_t)dsize;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, dsize);
        place_rm(s, &m, &s->out->ops[1], 4, 1);
        return OCERZ_OK;
    }
    case 0x68: {
        int size = opsize_stack(s);
        set_op(s, OCERZ_OP_PUSH);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        return read_imm_sized(s, &s->out->ops[0], size);
    }
    case 0x6a: {
        int size = opsize_stack(s);
        set_op(s, OCERZ_OP_PUSH);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        return read_imm8s(s, &s->out->ops[0], size);
    }
    case 0x69:
    case 0x6b: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_IMUL);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 3;
        set_reg(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size, 1);
        if (op == 0x6b)
            return read_imm8s(s, &s->out->ops[2], size);
        return read_imm_sized(s, &s->out->ops[2], size);
    }
    case 0x70: case 0x71: case 0x72: case 0x73: case 0x74: case 0x75: case 0x76: case 0x77:
    case 0x78: case 0x79: case 0x7a: case 0x7b: case 0x7c: case 0x7d: case 0x7e: case 0x7f:
        return branch_rel(s, OCERZ_OP_JCC, 1, op & 0xf);
    case 0x80:
    case 0x81:
    case 0x83:
        return group1(s, op);
    case 0x84:
    case 0x85: {
        ModRM m;
        int byte_form = (op == 0x84);
        int size = byte_form ? 1 : opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_TEST);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        if (byte_form) {
            place_rm8(s, &m, &s->out->ops[0]);
            set_reg8(s, &s->out->ops[1], m.reg);
        } else {
            place_rm(s, &m, &s->out->ops[0], size, 1);
            set_reg(&s->out->ops[1], m.reg, size);
        }
        return OCERZ_OK;
    }
    case 0x86:
    case 0x87: {
        ModRM m;
        int byte_form = (op == 0x86);
        int size = byte_form ? 1 : opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_XCHG);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        if (byte_form) {
            place_rm8(s, &m, &s->out->ops[0]);
            set_reg8(s, &s->out->ops[1], m.reg);
        } else {
            place_rm(s, &m, &s->out->ops[0], size, 1);
            set_reg(&s->out->ops[1], m.reg, size);
        }
        return OCERZ_OK;
    }
    case 0x88:
    case 0x89:
    case 0x8a:
    case 0x8b: {
        ModRM m;
        int byte_form = (op == 0x88 || op == 0x8a);
        int reg_is_dst = (op == 0x8a || op == 0x8b);
        int size = byte_form ? 1 : opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_MOV);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        if (reg_is_dst) {
            if (byte_form) {
                set_reg8(s, &s->out->ops[0], m.reg);
                place_rm8(s, &m, &s->out->ops[1]);
            } else {
                set_reg(&s->out->ops[0], m.reg, size);
                place_rm(s, &m, &s->out->ops[1], size, 1);
            }
        } else {
            if (byte_form) {
                place_rm8(s, &m, &s->out->ops[0]);
                set_reg8(s, &s->out->ops[1], m.reg);
            } else {
                place_rm(s, &m, &s->out->ops[0], size, 1);
                set_reg(&s->out->ops[1], m.reg, size);
            }
        }
        return OCERZ_OK;
    }
    case 0x8c: {
        ModRM m;
        e = decode_modrm(s, &m, 2);
        if (e)
            return e;
        if ((m.reg & 7) > 5)
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_MOVFROMSEG);
        s->out->nops = 2;
        if (rm_is_reg(&m)) {
            int size = opsize_default(s);
            s->out->opsize = (uint8_t)size;
            place_rm(s, &m, &s->out->ops[0], size, 1);
        } else {
            s->out->opsize = 2;
            place_rm(s, &m, &s->out->ops[0], 2, 1);
        }
        set_imm(&s->out->ops[1], m.reg & 7, 1);
        return OCERZ_OK;
    }
    case 0x8e: {

        ModRM m;
        e = decode_modrm(s, &m, 2);
        if (e)
            return e;
        set_op(s, OCERZ_OP_MOVSEG);
        s->out->opsize = 2;
        s->out->nops = 2;
        place_rm(s, &m, &s->out->ops[0], 2, 1);
        set_imm(&s->out->ops[1], (uint64_t)(m.reg & 7), 1);
        return OCERZ_OK;
    }
    case 0x8d: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        if (rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_LEA);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, size);
        s->out->ops[1] = m.mem;
        s->out->ops[1].size = (uint8_t)size;
        return OCERZ_OK;
    }
    case 0x8f: {
        ModRM m;
        int size = opsize_stack(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        if ((m.reg & 7) != 0)
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_POP);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        place_rm(s, &m, &s->out->ops[0], size, 1);
        return OCERZ_OK;
    }
    case 0x90:
        if (s->mand == MAND_F3) {
            set_op(s, OCERZ_OP_PAUSE);
            s->out->nops = 0;
            return OCERZ_OK;
        }
        if (s->rex_b) {
            int size = opsize_default(s);
            set_op(s, OCERZ_OP_XCHG);
            s->out->opsize = (uint8_t)size;
            s->out->nops = 2;
            set_reg(&s->out->ops[0], OCERZ_RAX, size);
            set_reg(&s->out->ops[1], 8, size);
            return OCERZ_OK;
        }
        set_op(s, OCERZ_OP_NOP);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x91:
    case 0x92:
    case 0x93:
    case 0x94:
    case 0x95:
    case 0x96:
    case 0x97: {
        int size = opsize_default(s);
        int reg = (op - 0x90) | (s->rex_b ? 8 : 0);
        set_op(s, OCERZ_OP_XCHG);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], OCERZ_RAX, size);
        set_reg(&s->out->ops[1], reg, size);
        return OCERZ_OK;
    }
    case 0x98: {
        int size = opsize_default(s);
        set_op(s, OCERZ_OP_CBW);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0x99: {
        int size = opsize_default(s);
        set_op(s, OCERZ_OP_CWD);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0x9b:
        set_op(s, OCERZ_OP_FWAIT);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x9c:
        set_op(s, OCERZ_OP_PUSHF);
        s->out->opsize = (uint8_t)opsize_stack_implicit(s);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x9d:
        set_op(s, OCERZ_OP_POPF);
        s->out->opsize = (uint8_t)opsize_stack_implicit(s);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x9e:
        set_op(s, OCERZ_OP_SAHF);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x9f:
        set_op(s, OCERZ_OP_LAHF);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xa0:
    case 0xa1:
    case 0xa2:
    case 0xa3: {
        int byte_form = (op == 0xa0 || op == 0xa2);
        int size = byte_form ? 1 : opsize_default(s);
        int store = (op == 0xa2 || op == 0xa3);
        uint64_t off;
        if (s->out->addrsize == 2) { uint16_t o16; e = fetch16(s, &o16); off = o16; }
        else if (s->out->addrsize == 4) { uint32_t o32; e = fetch32(s, &o32); off = o32; }
        else e = fetch64(s, &off);
        if (e)
            return e;
        set_op(s, OCERZ_OP_MOV);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        X86Operand mem;
        mem.kind = OCERZ_OPK_MEM;
        mem.reg = 0;
        mem.size = (uint8_t)size;
        mem.high8 = 0;
        mem.base = OCERZ_REG_NONE;
        mem.index = OCERZ_REG_NONE;
        mem.scale = 0;
        mem.riprel = 0;
        mem.disp = (int64_t)off;
        mem.imm = 0;
        X86Operand acc;
        if (byte_form)
            set_reg8(s, &acc, 0);
        else
            set_reg(&acc, 0, size);
        if (store) {
            s->out->ops[0] = mem;
            s->out->ops[1] = acc;
        } else {
            s->out->ops[0] = acc;
            s->out->ops[1] = mem;
        }
        return OCERZ_OK;
    }
    case 0xa4:
    case 0xa5: {
        int size = (op == 0xa4) ? 1 : opsize_default(s);
        set_op(s, OCERZ_OP_MOVS);
        s->out->opsize = (uint8_t)size;
        s->out->rep = (uint8_t)s->rep;
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0xa6:
    case 0xa7: {
        int size = (op == 0xa6) ? 1 : opsize_default(s);
        set_op(s, OCERZ_OP_CMPS);
        s->out->opsize = (uint8_t)size;
        s->out->rep = (uint8_t)s->rep;
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0xa8:
    case 0xa9: {
        int byte_form = (op == 0xa8);
        int size = byte_form ? 1 : opsize_default(s);
        set_op(s, OCERZ_OP_TEST);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        if (byte_form) {
            set_reg8(s, &s->out->ops[0], 0);
            return read_imm8s(s, &s->out->ops[1], 1);
        }
        set_reg(&s->out->ops[0], 0, size);
        return read_imm_sized(s, &s->out->ops[1], size);
    }
    case 0xaa:
    case 0xab: {
        int size = (op == 0xaa) ? 1 : opsize_default(s);
        set_op(s, OCERZ_OP_STOS);
        s->out->opsize = (uint8_t)size;
        s->out->rep = (uint8_t)s->rep;
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0xac:
    case 0xad: {
        int size = (op == 0xac) ? 1 : opsize_default(s);
        set_op(s, OCERZ_OP_LODS);
        s->out->opsize = (uint8_t)size;
        s->out->rep = (uint8_t)s->rep;
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0xae:
    case 0xaf: {
        int size = (op == 0xae) ? 1 : opsize_default(s);
        set_op(s, OCERZ_OP_SCAS);
        s->out->opsize = (uint8_t)size;
        s->out->rep = (uint8_t)s->rep;
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0xb0: case 0xb1: case 0xb2: case 0xb3: case 0xb4: case 0xb5: case 0xb6: case 0xb7: {
        int reg = (op - 0xb0) | (s->rex_b ? 8 : 0);
        set_op(s, OCERZ_OP_MOV);
        s->out->opsize = 1;
        s->out->nops = 2;
        if (s->rex_present || reg >= 8)
            set_reg(&s->out->ops[0], reg, 1);
        else
            set_reg8(s, &s->out->ops[0], op - 0xb0);
        return read_imm8s(s, &s->out->ops[1], 1);
    }
    case 0xb8: case 0xb9: case 0xba: case 0xbb: case 0xbc: case 0xbd: case 0xbe: case 0xbf: {
        int reg = (op - 0xb8) | (s->rex_b ? 8 : 0);
        int size = opsize_default(s);
        set_op(s, OCERZ_OP_MOV);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], reg, size);
        if (size == 8)
            return read_imm64(s, &s->out->ops[1]);
        if (size == 2)
            return read_imm16(s, &s->out->ops[1]);
        uint32_t d;
        e = fetch32(s, &d);
        if (e)
            return e;
        set_imm(&s->out->ops[1], d, 4);
        return OCERZ_OK;
    }
    case 0xc0:
    case 0xc1:
        return group2(s, op);
    case 0xc2: {
        set_op(s, OCERZ_OP_RET);
        s->out->opsize = (uint8_t)opsize_stack_implicit(s);
        s->out->nops = 1;
        uint16_t w;
        e = fetch16(s, &w);
        if (e)
            return e;
        set_imm(&s->out->ops[0], w, 2);
        return OCERZ_OK;
    }
    case 0xc3:
        set_op(s, OCERZ_OP_RET);
        s->out->opsize = (uint8_t)opsize_stack_implicit(s);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xca:
        set_op(s, OCERZ_OP_RETF);
        s->out->opsize = (uint8_t)opsize_default(s);
        s->out->nops = 1;
        return read_imm16(s, &s->out->ops[0]);
    case 0xcb:
        set_op(s, OCERZ_OP_RETF);
        s->out->opsize = (uint8_t)opsize_default(s);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xcf:

        set_op(s, OCERZ_OP_IRET);
        s->out->opsize = (uint8_t)opsize_default(s);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xc6:
    case 0xc7: {
        ModRM m;
        int byte_form = (op == 0xc6);
        int size = byte_form ? 1 : opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        if ((m.reg & 7) != 0)
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_MOV);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        if (byte_form) {
            place_rm8(s, &m, &s->out->ops[0]);
            return read_imm8s(s, &s->out->ops[1], 1);
        }
        place_rm(s, &m, &s->out->ops[0], size, 1);
        return read_imm_sized(s, &s->out->ops[1], size);
    }
    case 0xc8: {
        uint8_t level;
        set_op(s, OCERZ_OP_ENTER);
        s->out->opsize = s->has_66 ? 2 : s->mode32 ? 4 : 8;
        s->out->nops = 2;
        e = read_imm16(s, &s->out->ops[0]);
        if (e)
            return e;
        e = fetch8(s, &level);
        if (e)
            return e;
        set_imm(&s->out->ops[1], level & 31, 1);
        return OCERZ_OK;
    }
    case 0xc9:
        set_op(s, OCERZ_OP_LEAVE);
        s->out->opsize = (uint8_t)opsize_stack_implicit(s);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xcc:
        set_op(s, OCERZ_OP_INT3);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xcd: {
        set_op(s, OCERZ_OP_INT);
        s->out->nops = 1;
        uint8_t b;
        e = fetch8(s, &b);
        if (e)
            return e;
        set_imm(&s->out->ops[0], b, 1);
        return OCERZ_OK;
    }
    case 0xd0:
    case 0xd1:
    case 0xd2:
    case 0xd3:
        return group2(s, op);
    case 0xe0:
        return branch_rel(s, OCERZ_OP_LOOPNE, 1, -1);
    case 0xe1:
        return branch_rel(s, OCERZ_OP_LOOPE, 1, -1);
    case 0xe2:
        return branch_rel(s, OCERZ_OP_LOOP, 1, -1);
    case 0xe3:
        return branch_rel(s, OCERZ_OP_JRCXZ, 1, -1);
    case 0xe8:
        return branch_rel(s, OCERZ_OP_CALL, 4, -1);
    case 0xe9:
        return branch_rel(s, OCERZ_OP_JMP, 4, -1);
    case 0xeb:
        return branch_rel(s, OCERZ_OP_JMP, 1, -1);
    case 0xf4:
        set_op(s, OCERZ_OP_HLT);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xf5:
        set_op(s, OCERZ_OP_CMC);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xf6:
    case 0xf7:
        return group3(s, op);
    case 0xf8:
        set_op(s, OCERZ_OP_CLC);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xf9:
        set_op(s, OCERZ_OP_STC);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xfc:
        set_op(s, OCERZ_OP_CLD);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xfd:
        set_op(s, OCERZ_OP_STD);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xfe:
    case 0xff:
        return group45(s, op);
    }

    return OCERZ_EUNDEF;
}

static int sse_prefix(DecState *s)
{
    return s->mand;
}

static int decode_sse_rr(DecState *s, int op, int size, int reg_is_dst)
{
    ModRM m;
    int e = decode_modrm(s, &m, size);
    if (e)
        return e;
    set_op(s, op);
    s->out->opsize = (uint8_t)size;
    s->out->nops = 2;
    if (reg_is_dst) {
        set_xmm(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size, 0);
    } else {
        place_rm(s, &m, &s->out->ops[0], size, 0);
        set_xmm(&s->out->ops[1], m.reg, size);
    }
    return OCERZ_OK;
}

static int decode_sse_rri(DecState *s, int op, int size, int reg_is_dst)
{
    int e = decode_sse_rr(s, op, size, reg_is_dst);
    if (e)
        return e;
    s->out->nops = 3;
    return read_imm8s(s, &s->out->ops[2], 1);
}

static int decode_mmx_rr(DecState *s, int op, int reg_is_dst)
{
    ModRM m;
    int e = decode_modrm(s, &m, 8);
    if (e)
        return e;
    set_op(s, op);
    s->out->opsize = 8;
    s->out->nops = 2;
    X86Operand *r = &s->out->ops[reg_is_dst ? 0 : 1];
    X86Operand *x = &s->out->ops[reg_is_dst ? 1 : 0];
    set_mmx(r, m.reg);
    if (rm_is_reg(&m)) {
        set_mmx(x, m.rm);
    } else {
        *x = m.mem;
        x->size = 8;
    }
    return OCERZ_OK;
}

static int decode_mmx_rri(DecState *s, int op)
{
    int e = decode_mmx_rr(s, op, 1);
    if (e)
        return e;
    s->out->nops = 3;
    return read_imm8s(s, &s->out->ops[2], 1);
}

static int select_packed(DecState *s, int ps, int pd, int ss, int sd)
{
    switch (sse_prefix(s)) {
    case MAND_NONE: return ps;
    case MAND_66: return pd;
    case MAND_F3: return ss;
    default: return sd;
    }
}

static int sse_scalar_size(DecState *s, int packed_def)
{
    switch (sse_prefix(s)) {
    case MAND_F3: return 4;
    case MAND_F2: return 8;
    default: return packed_def;
    }
}

static int decode_arith_sse(DecState *s, int ps, int pd, int ss, int sd)
{
    int op = select_packed(s, ps, pd, ss, sd);
    if (op < 0)
        return OCERZ_EUNDEF;
    int size = sse_scalar_size(s, 16);
    return decode_sse_rr(s, op, size, 1);
}

static int decode_pint(DecState *s, int op, int reg_is_dst)
{
    if (sse_prefix(s) == MAND_NONE && !s->vex && op != OCERZ_OP_PUNPCKLQDQ && op != OCERZ_OP_PUNPCKHQDQ)
        return decode_mmx_rr(s, op, reg_is_dst);
    if (sse_prefix(s) != MAND_66)
        return OCERZ_EUNDEF;
    return decode_sse_rr(s, op, 16, reg_is_dst);
}

static int decode_pint_imm(DecState *s, int op)
{
    if (sse_prefix(s) != MAND_66)
        return OCERZ_EUNDEF;
    return decode_sse_rri(s, op, 16, 1);
}

static int decode_0f(DecState *s, uint8_t op2)
{
    int e;
    int mand = sse_prefix(s);

    switch (op2) {
    case 0x01: {
        uint8_t modrm;
        e = fetch8(s, &modrm);
        if (e)
            return e;
        if (modrm == 0xd0) {
            s->out->nops = 0;
            set_op(s, OCERZ_OP_XGETBV);
            return OCERZ_OK;
        }
        if (modrm == 0xf9) {
            s->out->nops = 0;
            set_op(s, OCERZ_OP_RDTSCP);
            return OCERZ_OK;
        }
        int grpreg = (modrm >> 3) & 7;
        if (modrm < 0xc0 && (grpreg == 0 || grpreg == 1)) {
            ModRM m;
            int psize = s->mode32 ? 6 : 10;
            s->p -= 1;
            e = decode_modrm(s, &m, psize);
            if (e)
                return e;
            set_op(s, grpreg == 0 ? OCERZ_OP_SGDT : OCERZ_OP_SIDT);
            s->out->nops = 1;
            s->out->ops[0] = m.mem;
            s->out->ops[0].size = (uint8_t)psize;
            return OCERZ_OK;
        }
        s->out->nops = 0;
        return OCERZ_EUNDEF;
    }
    case 0x05:
        set_op(s, OCERZ_OP_SYSCALL);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x34:
        set_op(s, OCERZ_OP_SYSENTER);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x0b:
        set_op(s, OCERZ_OP_UD2);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xb9: {
        ModRM m;
        e = decode_modrm(s, &m, 4);
        if (e)
            return e;
        set_op(s, OCERZ_OP_UD2);
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0x0d: {
        ModRM m;
        e = decode_modrm(s, &m, 1);
        if (e)
            return e;
        set_op(s, OCERZ_OP_PREFETCH);
        s->out->nops = 1;
        if (rm_is_reg(&m)) {
            set_reg(&s->out->ops[0], m.rm, 1);
        } else {
            s->out->ops[0] = m.mem;
            s->out->ops[0].size = 1;
        }
        return OCERZ_OK;
    }
    case 0x18:
    case 0x19:
    case 0x1a:
    case 0x1b:
    case 0x1c:
    case 0x1d:
    case 0x1e:
    case 0x1f: {
        ModRM m;
        e = decode_modrm(s, &m, 1);
        if (e)
            return e;
        set_op(s, OCERZ_OP_NOP);
        s->out->nops = 0;
        return OCERZ_OK;
    }
    case 0x10:
    case 0x11: {
        int reg_is_dst = (op2 == 0x10);
        int op;
        int size;
        switch (mand) {
        case MAND_F3:
            op = OCERZ_OP_MOVSS;
            size = 4;
            break;
        case MAND_F2:
            op = OCERZ_OP_MOVSDX;
            size = 8;
            break;
        default:
            op = OCERZ_OP_MOVUPS;
            size = 16;
            break;
        }
        return decode_sse_rr(s, op, size, reg_is_dst);
    }
    case 0x12: {
        ModRM m;
        int op;
        int size = (mand == MAND_F2) ? 8 : 16;
        switch (mand) {
        case MAND_66:
            op = OCERZ_OP_MOVLPS;
            break;
        case MAND_F2:
            op = OCERZ_OP_MOVDDUP;
            break;
        case MAND_F3:
            op = OCERZ_OP_MOVSLDUP;
            break;
        default:
            op = OCERZ_OP_MOVLPS;
            break;
        }
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        if (mand == MAND_NONE && rm_is_reg(&m))
            op = OCERZ_OP_MOVHLPS;
        set_op(s, op);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_xmm(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size, 0);
        return OCERZ_OK;
    }
    case 0x13: {
        if (mand != MAND_NONE && mand != MAND_66)
            return OCERZ_EUNDEF;
        return decode_sse_rr(s, OCERZ_OP_MOVLPS, 16, 0);
    }
    case 0x14:
        return decode_sse_rr(s, (mand == MAND_66) ? OCERZ_OP_UNPCKLPD : OCERZ_OP_UNPCKLPS, 16, 1);
    case 0x15:
        return decode_sse_rr(s, (mand == MAND_66) ? OCERZ_OP_UNPCKHPD : OCERZ_OP_UNPCKHPS, 16, 1);
    case 0x16: {
        ModRM m;
        int op;
        switch (mand) {
        case MAND_66:
            op = OCERZ_OP_MOVHPS;
            break;
        case MAND_F3:
            op = OCERZ_OP_MOVSHDUP;
            break;
        default:
            op = OCERZ_OP_MOVHPS;
            break;
        }
        e = decode_modrm(s, &m, 16);
        if (e)
            return e;
        if (mand == MAND_NONE && rm_is_reg(&m))
            op = OCERZ_OP_MOVLHPS;
        set_op(s, op);
        s->out->opsize = 16;
        s->out->nops = 2;
        set_xmm(&s->out->ops[0], m.reg, 16);
        place_rm(s, &m, &s->out->ops[1], 16, 0);
        return OCERZ_OK;
    }
    case 0x17:
        if (mand != MAND_NONE && mand != MAND_66)
            return OCERZ_EUNDEF;
        return decode_sse_rr(s, OCERZ_OP_MOVHPS, 16, 0);
    case 0x28:
        return decode_sse_rr(s, OCERZ_OP_MOVAPS, 16, 1);
    case 0x29:
        return decode_sse_rr(s, OCERZ_OP_MOVAPS, 16, 0);
    case 0x2a: {
        if ((mand == MAND_NONE || mand == MAND_66) && !s->vex) {
            ModRM m;
            e = decode_modrm(s, &m, 8);
            if (e)
                return e;
            set_op(s, mand == MAND_NONE ? OCERZ_OP_CVTPI2PS : OCERZ_OP_CVTPI2PD);
            s->out->opsize = 8;
            s->out->nops = 2;
            set_xmm(&s->out->ops[0], m.reg, 16);
            if (rm_is_reg(&m)) {
                set_mmx(&s->out->ops[1], m.rm);
            } else {
                s->out->ops[1] = m.mem;
                s->out->ops[1].size = 8;
            }
            return OCERZ_OK;
        }
        if (mand != MAND_F3 && mand != MAND_F2)
            return OCERZ_EUNDEF;
        ModRM m;
        int gsize = s->rex_w ? 8 : 4;
        e = decode_modrm(s, &m, gsize);
        if (e)
            return e;
        set_op(s, (mand == MAND_F3) ? OCERZ_OP_CVTSI2SS : OCERZ_OP_CVTSI2SD);
        s->out->opsize = (mand == MAND_F3) ? 4 : 8;
        s->out->nops = 2;
        set_xmm(&s->out->ops[0], m.reg, (mand == MAND_F3) ? 4 : 8);
        place_rm(s, &m, &s->out->ops[1], gsize, 1);
        return OCERZ_OK;
    }
    case 0x2c:
    case 0x2d: {
        if ((mand == MAND_NONE || mand == MAND_66) && !s->vex) {
            ModRM m;
            int msize = mand == MAND_NONE ? 8 : 16;
            e = decode_modrm(s, &m, msize);
            if (e)
                return e;
            if (op2 == 0x2c)
                set_op(s, mand == MAND_NONE ? OCERZ_OP_CVTTPS2PI : OCERZ_OP_CVTTPD2PI);
            else
                set_op(s, mand == MAND_NONE ? OCERZ_OP_CVTPS2PI : OCERZ_OP_CVTPD2PI);
            s->out->opsize = 8;
            s->out->nops = 2;
            set_mmx(&s->out->ops[0], m.reg);
            place_rm(s, &m, &s->out->ops[1], msize, 0);
            return OCERZ_OK;
        }
        if (mand != MAND_F3 && mand != MAND_F2)
            return OCERZ_EUNDEF;
        ModRM m;
        int gsize = s->rex_w ? 8 : 4;
        int ssize = (mand == MAND_F3) ? 4 : 8;
        e = decode_modrm(s, &m, ssize);
        if (e)
            return e;
        int op;
        if (op2 == 0x2c)
            op = (mand == MAND_F3) ? OCERZ_OP_CVTTSS2SI : OCERZ_OP_CVTTSD2SI;
        else
            op = (mand == MAND_F3) ? OCERZ_OP_CVTSS2SI : OCERZ_OP_CVTSD2SI;
        set_op(s, op);
        s->out->opsize = (uint8_t)gsize;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, gsize);
        place_rm(s, &m, &s->out->ops[1], ssize, 0);
        return OCERZ_OK;
    }
    case 0x2e:
        return decode_sse_rr(s, (mand == MAND_66) ? OCERZ_OP_UCOMISD : OCERZ_OP_UCOMISS,
                             (mand == MAND_66) ? 8 : 4, 1);
    case 0x2f:
        return decode_sse_rr(s, (mand == MAND_66) ? OCERZ_OP_COMISD : OCERZ_OP_COMISS,
                             (mand == MAND_66) ? 8 : 4, 1);
    case 0x31:
        set_op(s, OCERZ_OP_RDTSC);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0xa2:
        set_op(s, OCERZ_OP_CPUID);
        s->out->nops = 0;
        return OCERZ_OK;
    }

    if (op2 >= 0x40 && op2 <= 0x4f) {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_CMOVCC);
        s->out->opsize = (uint8_t)size;
        s->out->cc = (uint8_t)(op2 & 0xf);
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size, 1);
        return OCERZ_OK;
    }

    if (op2 >= 0x80 && op2 <= 0x8f)
        return branch_rel(s, OCERZ_OP_JCC, 4, op2 & 0xf);

    if (op2 >= 0x90 && op2 <= 0x9f) {
        ModRM m;
        e = decode_modrm(s, &m, 1);
        if (e)
            return e;
        set_op(s, OCERZ_OP_SETCC);
        s->out->opsize = 1;
        s->out->cc = (uint8_t)(op2 & 0xf);
        s->out->nops = 1;
        place_rm8(s, &m, &s->out->ops[0]);
        return OCERZ_OK;
    }

    switch (op2) {
    case 0x1e:
        if (mand == MAND_F3) {
            uint8_t b;
            if (s->p < s->end && *s->p == 0xfa) {
                e = fetch8(s, &b);
                if (e)
                    return e;
                set_op(s, OCERZ_OP_NOP);
                s->out->nops = 0;
                return OCERZ_OK;
            }
        }
        return OCERZ_EUNDEF;
    case 0x50: {
        ModRM m;
        e = decode_modrm(s, &m, 4);
        if (e)
            return e;
        if (!rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, (mand == MAND_66) ? OCERZ_OP_MOVMSKPD : OCERZ_OP_MOVMSKPS);
        s->out->opsize = 4;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, s->rex_w ? 8 : 4);
        set_xmm(&s->out->ops[1], m.rm, 16);
        return OCERZ_OK;
    }
    case 0x51:
        return decode_arith_sse(s, OCERZ_OP_SQRTPS, OCERZ_OP_SQRTPD, OCERZ_OP_SQRTSS, OCERZ_OP_SQRTSD);
    case 0x52:
        if (mand == MAND_F3)
            return decode_sse_rr(s, OCERZ_OP_RSQRTSS, 4, 1);
        if (mand == MAND_NONE)
            return decode_sse_rr(s, OCERZ_OP_RSQRTPS, 16, 1);
        return OCERZ_EUNDEF;
    case 0x53:
        if (mand == MAND_F3)
            return decode_sse_rr(s, OCERZ_OP_RCPSS, 4, 1);
        if (mand == MAND_NONE)
            return decode_sse_rr(s, OCERZ_OP_RCPPS, 16, 1);
        return OCERZ_EUNDEF;
    case 0x54:
        return decode_sse_rr(s, OCERZ_OP_ANDPS, 16, 1);
    case 0x55:
        return decode_sse_rr(s, OCERZ_OP_ANDNPS, 16, 1);
    case 0x56:
        return decode_sse_rr(s, OCERZ_OP_ORPS, 16, 1);
    case 0x57:
        return decode_sse_rr(s, OCERZ_OP_XORPS, 16, 1);
    case 0x58:
        return decode_arith_sse(s, OCERZ_OP_ADDPS, OCERZ_OP_ADDPD, OCERZ_OP_ADDSS, OCERZ_OP_ADDSD);
    case 0x59:
        return decode_arith_sse(s, OCERZ_OP_MULPS, OCERZ_OP_MULPD, OCERZ_OP_MULSS, OCERZ_OP_MULSD);
    case 0x5c:
        return decode_arith_sse(s, OCERZ_OP_SUBPS, OCERZ_OP_SUBPD, OCERZ_OP_SUBSS, OCERZ_OP_SUBSD);
    case 0x5d:
        return decode_arith_sse(s, OCERZ_OP_MINPS, OCERZ_OP_MINPD, OCERZ_OP_MINSS, OCERZ_OP_MINSD);
    case 0x5e:
        return decode_arith_sse(s, OCERZ_OP_DIVPS, OCERZ_OP_DIVPD, OCERZ_OP_DIVSS, OCERZ_OP_DIVSD);
    case 0x5f:
        return decode_arith_sse(s, OCERZ_OP_MAXPS, OCERZ_OP_MAXPD, OCERZ_OP_MAXSS, OCERZ_OP_MAXSD);
    case 0x7c:
        if (mand == MAND_66)
            return decode_sse_rr(s, OCERZ_OP_HADDPD, 16, 1);
        if (mand == MAND_F2)
            return decode_sse_rr(s, OCERZ_OP_HADDPS, 16, 1);
        return OCERZ_EUNDEF;
    case 0x7d:
        if (mand == MAND_66)
            return decode_sse_rr(s, OCERZ_OP_HSUBPD, 16, 1);
        if (mand == MAND_F2)
            return decode_sse_rr(s, OCERZ_OP_HSUBPS, 16, 1);
        return OCERZ_EUNDEF;
    case 0xd0:
        if (mand == MAND_66)
            return decode_sse_rr(s, OCERZ_OP_ADDSUBPD, 16, 1);
        if (mand == MAND_F2)
            return decode_sse_rr(s, OCERZ_OP_ADDSUBPS, 16, 1);
        return OCERZ_EUNDEF;
    case 0x5a: {
        int op;
        int isize, osize;
        switch (mand) {
        case MAND_66:
            op = OCERZ_OP_CVTPD2PS;
            isize = osize = 16;
            break;
        case MAND_F3:
            op = OCERZ_OP_CVTSS2SD;
            isize = 4;
            osize = 8;
            break;
        case MAND_F2:
            op = OCERZ_OP_CVTSD2SS;
            isize = 8;
            osize = 4;
            break;
        default:
            op = OCERZ_OP_CVTPS2PD;
            isize = osize = 16;
            break;
        }
        ModRM m;
        e = decode_modrm(s, &m, isize);
        if (e)
            return e;
        set_op(s, op);
        s->out->opsize = (uint8_t)osize;
        s->out->nops = 2;
        set_xmm(&s->out->ops[0], m.reg, osize);
        place_rm(s, &m, &s->out->ops[1], isize, 0);
        return OCERZ_OK;
    }
    case 0x5b: {
        int op;
        switch (mand) {
        case MAND_66:
            op = OCERZ_OP_CVTPS2DQ;
            break;
        case MAND_F3:
            op = OCERZ_OP_CVTTPS2DQ;
            break;
        case MAND_NONE:
            op = OCERZ_OP_CVTDQ2PS;
            break;
        default:
            return OCERZ_EUNDEF;
        }
        return decode_sse_rr(s, op, 16, 1);
    }
    }

    if (op2 >= 0x60 && op2 <= 0x6d) {
        int op;
        switch (op2) {
        case 0x60: op = OCERZ_OP_PUNPCKLBW; break;
        case 0x61: op = OCERZ_OP_PUNPCKLWD; break;
        case 0x62: op = OCERZ_OP_PUNPCKLDQ; break;
        case 0x63: op = OCERZ_OP_PACKSSWB; break;
        case 0x64: op = OCERZ_OP_PCMPGTB; break;
        case 0x65: op = OCERZ_OP_PCMPGTW; break;
        case 0x66: op = OCERZ_OP_PCMPGTD; break;
        case 0x67: op = OCERZ_OP_PACKUSWB; break;
        case 0x68: op = OCERZ_OP_PUNPCKHBW; break;
        case 0x69: op = OCERZ_OP_PUNPCKHWD; break;
        case 0x6a: op = OCERZ_OP_PUNPCKHDQ; break;
        case 0x6b: op = OCERZ_OP_PACKSSDW; break;
        case 0x6c: op = OCERZ_OP_PUNPCKLQDQ; break;
        default:   op = OCERZ_OP_PUNPCKHQDQ; break;
        }
        return decode_pint(s, op, 1);
    }

    switch (op2) {
    case 0x6e: {
        if (mand != MAND_66 && (mand != MAND_NONE || s->vex))
            return OCERZ_EUNDEF;
        ModRM m;
        int gsize = s->rex_w ? 8 : 4;
        e = decode_modrm(s, &m, gsize);
        if (e)
            return e;
        set_op(s, s->rex_w ? OCERZ_OP_MOVQX : OCERZ_OP_MOVD);
        s->out->opsize = (uint8_t)gsize;
        s->out->nops = 2;
        if (mand == MAND_NONE)
            set_mmx(&s->out->ops[0], m.reg);
        else
            set_xmm(&s->out->ops[0], m.reg, 16);
        place_rm(s, &m, &s->out->ops[1], gsize, 1);
        return OCERZ_OK;
    }
    case 0x6f:
        if (mand == MAND_66)
            return decode_sse_rr(s, OCERZ_OP_MOVDQA, 16, 1);
        if (mand == MAND_F3)
            return decode_sse_rr(s, OCERZ_OP_MOVDQU, 16, 1);
        if (mand == MAND_NONE && !s->vex)
            return decode_mmx_rr(s, OCERZ_OP_MOVQX, 1);
        return OCERZ_EUNDEF;
    case 0xf0:
        if (mand == MAND_F2)
            return decode_sse_rr(s, OCERZ_OP_MOVDQU, 16, 1);
        return OCERZ_EUNDEF;
    case 0x70: {
        int op;
        switch (mand) {
        case MAND_66: op = OCERZ_OP_PSHUFD; break;
        case MAND_F2: op = OCERZ_OP_PSHUFLW; break;
        case MAND_F3: op = OCERZ_OP_PSHUFHW; break;
        case MAND_NONE: if (s->vex) return OCERZ_EUNDEF; return decode_mmx_rri(s, OCERZ_OP_PSHUFLW);
        default: return OCERZ_EUNDEF;
        }
        return decode_sse_rri(s, op, 16, 1);
    }
    case 0x71:
    case 0x72:
    case 0x73: {
        int mmx = mand == MAND_NONE && !s->vex;
        if (mand != MAND_66 && !mmx)
            return OCERZ_EUNDEF;
        ModRM m;
        e = decode_modrm(s, &m, 16);
        if (e)
            return e;
        if (!rm_is_reg(&m))
            return OCERZ_EUNDEF;
        int idx = m.reg & 7;
        int op = OCERZ_OP_INVALID;
        if (op2 == 0x71) {
            if (idx == 2) op = OCERZ_OP_PSRLW;
            else if (idx == 4) op = OCERZ_OP_PSRAW;
            else if (idx == 6) op = OCERZ_OP_PSLLW;
        } else if (op2 == 0x72) {
            if (idx == 2) op = OCERZ_OP_PSRLD;
            else if (idx == 4) op = OCERZ_OP_PSRAD;
            else if (idx == 6) op = OCERZ_OP_PSLLD;
        } else {
            if (idx == 2) op = OCERZ_OP_PSRLQ;
            else if (idx == 3) op = OCERZ_OP_PSRLDQ;
            else if (idx == 6) op = OCERZ_OP_PSLLQ;
            else if (idx == 7) op = OCERZ_OP_PSLLDQ;
        }
        if (op == OCERZ_OP_INVALID || (mmx && (op == OCERZ_OP_PSRLDQ || op == OCERZ_OP_PSLLDQ)))
            return OCERZ_EUNDEF;
        set_op(s, op);
        s->out->opsize = (uint8_t)(mmx ? 8 : 16);
        s->out->nops = 2;
        if (mmx)
            set_mmx(&s->out->ops[0], m.rm);
        else
            set_xmm(&s->out->ops[0], m.rm, 16);
        return read_imm8s(s, &s->out->ops[1], 1);
    }
    case 0x74:
        return decode_pint(s, OCERZ_OP_PCMPEQB, 1);
    case 0x75:
        return decode_pint(s, OCERZ_OP_PCMPEQW, 1);
    case 0x76:
        return decode_pint(s, OCERZ_OP_PCMPEQD, 1);
    case 0x2b: {
        if (mand != MAND_NONE && mand != MAND_66)
            return OCERZ_EUNDEF;
        e = decode_sse_rr(s, OCERZ_OP_MOVUPS, 16, 0);
        if (e)
            return e;
        if (s->out->ops[0].kind != OCERZ_OPK_MEM)
            return OCERZ_EUNDEF;
        return OCERZ_OK;
    }
    case 0x77:
        set_op(s, s->vex ? (s->vex_l ? OCERZ_OP_VZEROALL : OCERZ_OP_VZEROUPPER) : OCERZ_OP_EMMS);
        s->out->nops = 0;
        return OCERZ_OK;
    case 0x7e: {
        if (mand == MAND_F3) {
            ModRM m;
            e = decode_modrm(s, &m, 8);
            if (e)
                return e;
            set_op(s, OCERZ_OP_MOVQX);
            s->out->opsize = 8;
            s->out->nops = 2;
            set_xmm(&s->out->ops[0], m.reg, 8);
            place_rm(s, &m, &s->out->ops[1], 8, 0);
            return OCERZ_OK;
        }
        if (mand == MAND_66 || (mand == MAND_NONE && !s->vex)) {
            ModRM m;
            int gsize = s->rex_w ? 8 : 4;
            e = decode_modrm(s, &m, gsize);
            if (e)
                return e;
            set_op(s, s->rex_w ? OCERZ_OP_MOVQX : OCERZ_OP_MOVD);
            s->out->opsize = (uint8_t)gsize;
            s->out->nops = 2;
            place_rm(s, &m, &s->out->ops[0], gsize, 1);
            if (mand == MAND_NONE)
                set_mmx(&s->out->ops[1], m.reg);
            else
                set_xmm(&s->out->ops[1], m.reg, 16);
            return OCERZ_OK;
        }
        return OCERZ_EUNDEF;
    }
    case 0x7f:
        if (mand == MAND_66)
            return decode_sse_rr(s, OCERZ_OP_MOVDQA, 16, 0);
        if (mand == MAND_F3)
            return decode_sse_rr(s, OCERZ_OP_MOVDQU, 16, 0);
        if (mand == MAND_NONE && !s->vex)
            return decode_mmx_rr(s, OCERZ_OP_MOVQX, 0);
        return OCERZ_EUNDEF;
    case 0xa3: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_BT);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        place_rm(s, &m, &s->out->ops[0], size, 1);
        set_reg(&s->out->ops[1], m.reg, size);
        return OCERZ_OK;
    }
    case 0xab:
    case 0xb3:
    case 0xbb: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, op2 == 0xab ? OCERZ_OP_BTS : (op2 == 0xb3 ? OCERZ_OP_BTR : OCERZ_OP_BTC));
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        place_rm(s, &m, &s->out->ops[0], size, 1);
        set_reg(&s->out->ops[1], m.reg, size);
        return OCERZ_OK;
    }
    case 0xa4:
    case 0xa5:
    case 0xac:
    case 0xad: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, (op2 == 0xa4 || op2 == 0xa5) ? OCERZ_OP_SHLD : OCERZ_OP_SHRD);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 3;
        place_rm(s, &m, &s->out->ops[0], size, 1);
        set_reg(&s->out->ops[1], m.reg, size);
        if (op2 == 0xa4 || op2 == 0xac)
            return read_imm8s(s, &s->out->ops[2], 1);
        set_reg(&s->out->ops[2], OCERZ_RCX, 1);
        return OCERZ_OK;
    }
    case 0xae: {
        ModRM m;
        e = decode_modrm(s, &m, 0);
        if (e)
            return e;
        int idx = m.reg & 7;
        if (rm_is_reg(&m)) {
            uint8_t lo = (uint8_t)((m.rm & 7));
            if (idx == 5 && lo == 0) {
                set_op(s, OCERZ_OP_LFENCE);
                s->out->nops = 0;
                return OCERZ_OK;
            }
            if (idx == 6 && lo == 0) {
                set_op(s, OCERZ_OP_MFENCE);
                s->out->nops = 0;
                return OCERZ_OK;
            }
            if (idx == 7 && lo == 0) {
                set_op(s, OCERZ_OP_SFENCE);
                s->out->nops = 0;
                return OCERZ_OK;
            }
            return OCERZ_EUNDEF;
        }
        switch (idx) {
        case 0:
            set_op(s, OCERZ_OP_FXSAVE);
            break;
        case 1:
            set_op(s, OCERZ_OP_FXRSTOR);
            break;
        case 2:
            if (mand == MAND_F3)
                return OCERZ_EUNDEF;
            set_op(s, OCERZ_OP_LDMXCSR);
            break;
        case 3:
            if (mand == MAND_F3)
                return OCERZ_EUNDEF;
            set_op(s, OCERZ_OP_STMXCSR);
            break;
        case 4:
        case 5:
            if (mand != MAND_NONE || s->vex)
                return OCERZ_EUNDEF;
            set_op(s, idx == 4 ? OCERZ_OP_XSAVE : OCERZ_OP_XRSTOR);
            break;
        case 7:
            set_op(s, OCERZ_OP_CLFLUSH);
            break;
        default:
            return OCERZ_EUNDEF;
        }
        s->out->nops = 1;
        s->out->ops[0] = m.mem;
        s->out->ops[0].size = 0;
        return OCERZ_OK;
    }
    case 0xaf: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_IMUL);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size, 1);
        return OCERZ_OK;
    }
    case 0xb0:
    case 0xb1: {
        ModRM m;
        int byte_form = (op2 == 0xb0);
        int size = byte_form ? 1 : opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_CMPXCHG);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        if (byte_form) {
            place_rm8(s, &m, &s->out->ops[0]);
            set_reg8(s, &s->out->ops[1], m.reg);
        } else {
            place_rm(s, &m, &s->out->ops[0], size, 1);
            set_reg(&s->out->ops[1], m.reg, size);
        }
        return OCERZ_OK;
    }
    case 0xb6:
    case 0xb7: {
        ModRM m;
        int ssize = (op2 == 0xb6) ? 1 : 2;
        int dsize = opsize_default(s);
        e = decode_modrm(s, &m, ssize);
        if (e)
            return e;
        set_op(s, OCERZ_OP_MOVZX);
        s->out->opsize = (uint8_t)dsize;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, dsize);
        if (ssize == 1)
            place_rm8(s, &m, &s->out->ops[1]);
        else
            place_rm(s, &m, &s->out->ops[1], ssize, 1);
        return OCERZ_OK;
    }
    case 0xbe:
    case 0xbf: {
        ModRM m;
        int ssize = (op2 == 0xbe) ? 1 : 2;
        int dsize = opsize_default(s);
        e = decode_modrm(s, &m, ssize);
        if (e)
            return e;
        set_op(s, OCERZ_OP_MOVSX);
        s->out->opsize = (uint8_t)dsize;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, dsize);
        if (ssize == 1)
            place_rm8(s, &m, &s->out->ops[1]);
        else
            place_rm(s, &m, &s->out->ops[1], ssize, 1);
        return OCERZ_OK;
    }
    case 0xb8: {
        if (mand != MAND_F3)
            return OCERZ_EUNDEF;
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_POPCNT);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size, 1);
        return OCERZ_OK;
    }
    case 0xba: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        int idx = m.reg & 7;
        int op;
        switch (idx) {
        case 4: op = OCERZ_OP_BT; break;
        case 5: op = OCERZ_OP_BTS; break;
        case 6: op = OCERZ_OP_BTR; break;
        case 7: op = OCERZ_OP_BTC; break;
        default: return OCERZ_EUNDEF;
        }
        set_op(s, op);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        place_rm(s, &m, &s->out->ops[0], size, 1);
        return read_imm8s(s, &s->out->ops[1], 1);
    }
    case 0xbc:
    case 0xbd: {
        ModRM m;
        int size = opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        int op;
        if (op2 == 0xbc)
            op = (mand == MAND_F3) ? OCERZ_OP_TZCNT : OCERZ_OP_BSF;
        else
            op = (mand == MAND_F3) ? OCERZ_OP_LZCNT : OCERZ_OP_BSR;
        set_op(s, op);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size, 1);
        return OCERZ_OK;
    }
    case 0xc0:
    case 0xc1: {
        ModRM m;
        int byte_form = (op2 == 0xc0);
        int size = byte_form ? 1 : opsize_default(s);
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_XADD);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        if (byte_form) {
            place_rm8(s, &m, &s->out->ops[0]);
            set_reg8(s, &s->out->ops[1], m.reg);
        } else {
            place_rm(s, &m, &s->out->ops[0], size, 1);
            set_reg(&s->out->ops[1], m.reg, size);
        }
        return OCERZ_OK;
    }
    case 0xc2: {
        int op = select_packed(s, OCERZ_OP_CMPPS, OCERZ_OP_CMPPD, OCERZ_OP_CMPSS, OCERZ_OP_CMPSDX);
        int size = sse_scalar_size(s, 16);
        return decode_sse_rri(s, op, size, 1);
    }
    case 0xc3: {
        ModRM m;
        int size = opsize_default(s);
        if (size < 4)
            size = 4;
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        if (rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_MOVNTI);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 2;
        s->out->ops[0] = m.mem;
        s->out->ops[0].size = (uint8_t)size;
        set_reg(&s->out->ops[1], m.reg, size);
        return OCERZ_OK;
    }
    case 0xc4: {
        if (mand != MAND_66 && (mand != MAND_NONE || s->vex))
            return OCERZ_EUNDEF;
        ModRM m;
        e = decode_modrm(s, &m, 4);
        if (e)
            return e;
        set_op(s, OCERZ_OP_PINSRW);
        s->out->opsize = (uint8_t)(mand == MAND_NONE ? 8 : 16);
        s->out->nops = 3;
        if (mand == MAND_NONE)
            set_mmx(&s->out->ops[0], m.reg);
        else
            set_xmm(&s->out->ops[0], m.reg, 16);
        if (rm_is_reg(&m))
            set_reg(&s->out->ops[1], m.rm, 4);
        else {
            s->out->ops[1] = m.mem;
            s->out->ops[1].size = 2;
        }
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    case 0xc5: {
        if (mand != MAND_66 && (mand != MAND_NONE || s->vex))
            return OCERZ_EUNDEF;
        ModRM m;
        e = decode_modrm(s, &m, 4);
        if (e)
            return e;
        if (!rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_PEXTRW);
        s->out->opsize = 4;
        s->out->nops = 3;
        set_reg(&s->out->ops[0], m.reg, s->rex_w ? 8 : 4);
        if (mand == MAND_NONE)
            set_mmx(&s->out->ops[1], m.rm);
        else
            set_xmm(&s->out->ops[1], m.rm, 16);
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    case 0xc6:
        return decode_sse_rri(s, (mand == MAND_66) ? OCERZ_OP_SHUFPD : OCERZ_OP_SHUFPS, 16, 1);
    case 0xc7: {
        ModRM m;
        e = decode_modrm(s, &m, 8);
        if (e)
            return e;
        int idx = m.reg & 7;
        if (idx == 6 && rm_is_reg(&m)) {
            if (mand == MAND_F3 || mand == MAND_F2 || s->vex)
                return OCERZ_EUNDEF;
            int size = opsize_default(s);
            set_op(s, OCERZ_OP_RDRAND);
            s->out->opsize = (uint8_t)size;
            s->out->nops = 1;
            set_reg(&s->out->ops[0], m.rm, size);
            return OCERZ_OK;
        }
        if (idx != 1)
            return OCERZ_EUNDEF;
        if (rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_CMPXCHGXB);
        s->out->opsize = (uint8_t)(s->rex_w ? 16 : 8);
        s->out->nops = 1;
        s->out->ops[0] = m.mem;
        s->out->ops[0].size = (uint8_t)(s->rex_w ? 16 : 8);
        return OCERZ_OK;
    }
    }

    if (op2 >= 0xc8 && op2 <= 0xcf) {
        int reg = (op2 - 0xc8) | (s->rex_b ? 8 : 0);
        int size = s->rex_w ? 8 : 4;
        set_op(s, OCERZ_OP_BSWAP);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 1;
        set_reg(&s->out->ops[0], reg, size);
        return OCERZ_OK;
    }

    switch (op2) {
    case 0xd1:
        return decode_pint(s, OCERZ_OP_PSRLW, 1);
    case 0xd2:
        return decode_pint(s, OCERZ_OP_PSRLD, 1);
    case 0xd3:
        return decode_pint(s, OCERZ_OP_PSRLQ, 1);
    case 0xd4:
        return decode_pint(s, OCERZ_OP_PADDQ, 1);
    case 0xd5:
        return decode_pint(s, OCERZ_OP_PMULLW, 1);
    case 0xd6: {
        if (mand == MAND_66)
            return decode_sse_rr(s, OCERZ_OP_MOVQX, 8, 0);
        if ((mand != MAND_F3 && mand != MAND_F2) || s->vex)
            return OCERZ_EUNDEF;
        ModRM m;
        e = decode_modrm(s, &m, 8);
        if (e)
            return e;
        if (!rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_MOVQX);
        s->out->opsize = 8;
        s->out->nops = 2;
        if (mand == MAND_F3) {
            set_xmm(&s->out->ops[0], m.reg, 16);
            set_mmx(&s->out->ops[1], m.rm);
        } else {
            set_mmx(&s->out->ops[0], m.reg);
            set_xmm(&s->out->ops[1], m.rm, 16);
        }
        return OCERZ_OK;
    }
    case 0xd7: {
        if (mand != MAND_66 && (mand != MAND_NONE || s->vex))
            return OCERZ_EUNDEF;
        ModRM m;
        e = decode_modrm(s, &m, 16);
        if (e)
            return e;
        if (!rm_is_reg(&m))
            return OCERZ_EUNDEF;
        set_op(s, OCERZ_OP_PMOVMSKB);
        s->out->opsize = 4;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, s->rex_w ? 8 : 4);
        if (mand == MAND_NONE)
            set_mmx(&s->out->ops[1], m.rm);
        else
            set_xmm(&s->out->ops[1], m.rm, 16);
        return OCERZ_OK;
    }
    case 0xd8:
        return decode_pint(s, OCERZ_OP_PSUBUSB, 1);
    case 0xd9:
        return decode_pint(s, OCERZ_OP_PSUBUSW, 1);
    case 0xda:
        return decode_pint(s, OCERZ_OP_PMINUB, 1);
    case 0xdb:
        return decode_pint(s, OCERZ_OP_PAND, 1);
    case 0xdc:
        return decode_pint(s, OCERZ_OP_PADDUSB, 1);
    case 0xdd:
        return decode_pint(s, OCERZ_OP_PADDUSW, 1);
    case 0xde:
        return decode_pint(s, OCERZ_OP_PMAXUB, 1);
    case 0xdf:
        return decode_pint(s, OCERZ_OP_PANDN, 1);
    case 0xe0:
        return decode_pint(s, OCERZ_OP_PAVGB, 1);
    case 0xe1:
        return decode_pint(s, OCERZ_OP_PSRAW, 1);
    case 0xe2:
        return decode_pint(s, OCERZ_OP_PSRAD, 1);
    case 0xe3:
        return decode_pint(s, OCERZ_OP_PAVGW, 1);
    case 0xe4:
        return decode_pint(s, OCERZ_OP_PMULHUW, 1);
    case 0xe5:
        return decode_pint(s, OCERZ_OP_PMULHW, 1);
    case 0xe6: {
        int op;
        switch (mand) {
        case MAND_66: op = OCERZ_OP_CVTTPD2DQ; break;
        case MAND_F3: op = OCERZ_OP_CVTDQ2PD; break;
        case MAND_F2: op = OCERZ_OP_CVTPD2DQ; break;
        default: return OCERZ_EUNDEF;
        }
        return decode_sse_rr(s, op, 16, 1);
    }
    case 0xe7: {
        if (mand == MAND_NONE && !s->vex) {
            e = decode_mmx_rr(s, OCERZ_OP_MOVQX, 0);
            if (e)
                return e;
            return s->out->ops[0].kind == OCERZ_OPK_MEM ? OCERZ_OK : OCERZ_EUNDEF;
        }
        if (mand != MAND_66)
            return OCERZ_EUNDEF;
        return decode_sse_rr(s, OCERZ_OP_MOVDQA, 16, 0);
    }
    case 0xe8:
        return decode_pint(s, OCERZ_OP_PSUBSB, 1);
    case 0xe9:
        return decode_pint(s, OCERZ_OP_PSUBSW, 1);
    case 0xea:
        return decode_pint(s, OCERZ_OP_PMINSW, 1);
    case 0xeb:
        return decode_pint(s, OCERZ_OP_POR, 1);
    case 0xec:
        return decode_pint(s, OCERZ_OP_PADDSB, 1);
    case 0xed:
        return decode_pint(s, OCERZ_OP_PADDSW, 1);
    case 0xee:
        return decode_pint(s, OCERZ_OP_PMAXSW, 1);
    case 0xef:
        return decode_pint(s, OCERZ_OP_PXOR, 1);
    case 0xf1:
        return decode_pint(s, OCERZ_OP_PSLLW, 1);
    case 0xf2:
        return decode_pint(s, OCERZ_OP_PSLLD, 1);
    case 0xf3:
        return decode_pint(s, OCERZ_OP_PSLLQ, 1);
    case 0xf4:
        return decode_pint(s, OCERZ_OP_PMULUDQ, 1);
    case 0xf5:
        return decode_pint(s, OCERZ_OP_PMADDWD, 1);
    case 0xf6:
        return decode_pint(s, OCERZ_OP_PSADBW, 1);
    case 0xf8:
        return decode_pint(s, OCERZ_OP_PSUBB, 1);
    case 0xf9:
        return decode_pint(s, OCERZ_OP_PSUBW, 1);
    case 0xfa:
        return decode_pint(s, OCERZ_OP_PSUBD, 1);
    case 0xfb:
        return decode_pint(s, OCERZ_OP_PSUBQ, 1);
    case 0xfc:
        return decode_pint(s, OCERZ_OP_PADDB, 1);
    case 0xfd:
        return decode_pint(s, OCERZ_OP_PADDW, 1);
    case 0xfe:
        return decode_pint(s, OCERZ_OP_PADDD, 1);
    }

    return OCERZ_EUNDEF;
}

static int decode_bmi(DecState *s, uint8_t op3)
{
    if (s->vex_l)
        return OCERZ_EUNDEF;
    int mand = sse_prefix(s);
    int size = s->vex_w ? 8 : 4;
    int op = OCERZ_OP_INVALID, form = 0;
    switch (op3) {
    case 0xf2:
        if (mand != MAND_NONE)
            return OCERZ_EUNDEF;
        op = OCERZ_OP_ANDN;
        break;
    case 0xf3:
        if (mand != MAND_NONE)
            return OCERZ_EUNDEF;
        form = 1;
        break;
    case 0xf5:
        if (mand == MAND_NONE) {
            op = OCERZ_OP_BZHI;
            form = 2;
        } else if (mand == MAND_F2) {
            op = OCERZ_OP_PDEP;
        } else if (mand == MAND_F3) {
            op = OCERZ_OP_PEXT;
        } else {
            return OCERZ_EUNDEF;
        }
        break;
    case 0xf6:
        if (mand != MAND_F2)
            return OCERZ_EUNDEF;
        op = OCERZ_OP_MULX;
        break;
    case 0xf7:
        op = mand == MAND_NONE ? OCERZ_OP_BEXTR : mand == MAND_66 ? OCERZ_OP_SHLX
           : mand == MAND_F3 ? OCERZ_OP_SARX : OCERZ_OP_SHRX;
        form = 2;
        break;
    default:
        return OCERZ_EUNDEF;
    }
    ModRM m;
    int e = decode_modrm(s, &m, size);
    if (e)
        return e;
    if (form == 1) {
        switch (m.reg & 7) {
        case 1: op = OCERZ_OP_BLSR; break;
        case 2: op = OCERZ_OP_BLSMSK; break;
        case 3: op = OCERZ_OP_BLSI; break;
        default: return OCERZ_EUNDEF;
        }
    }
    set_op(s, op);
    s->out->opsize = (uint8_t)size;
    if (form == 1) {
        s->out->nops = 2;
        set_reg(&s->out->ops[0], s->vex_vvvv, size);
        place_rm(s, &m, &s->out->ops[1], size, 1);
        return OCERZ_OK;
    }
    s->out->nops = 3;
    set_reg(&s->out->ops[0], m.reg, size);
    if (form == 0) {
        set_reg(&s->out->ops[1], s->vex_vvvv, size);
        place_rm(s, &m, &s->out->ops[2], size, 1);
    } else {
        place_rm(s, &m, &s->out->ops[1], size, 1);
        set_reg(&s->out->ops[2], s->vex_vvvv, size);
    }
    return OCERZ_OK;
}

static int decode_movbe(DecState *s, uint8_t op3)
{
    if (sse_prefix(s) != MAND_NONE && sse_prefix(s) != MAND_66)
        return OCERZ_EUNDEF;
    int size = opsize_default(s);
    ModRM m;
    int e = decode_modrm(s, &m, size);
    if (e)
        return e;
    if (rm_is_reg(&m))
        return OCERZ_EUNDEF;
    int load = op3 == 0xf0;
    set_op(s, OCERZ_OP_MOVBE);
    s->out->opsize = (uint8_t)size;
    s->out->nops = 2;
    set_reg(&s->out->ops[load ? 0 : 1], m.reg, size);
    s->out->ops[load ? 1 : 0] = m.mem;
    s->out->ops[load ? 1 : 0].size = (uint8_t)size;
    return OCERZ_OK;
}

static int decode_maskmov(DecState *s, uint8_t op3)
{
    int op;
    if (op3 == 0x8c || op3 == 0x8e)
        op = s->vex_w ? OCERZ_OP_VPMASKMOVQ : OCERZ_OP_VPMASKMOVD;
    else if (s->vex_w)
        return OCERZ_EUNDEF;
    else
        op = (op3 & 1) ? OCERZ_OP_VMASKMOVPD : OCERZ_OP_VMASKMOVPS;
    int store = op3 == 0x2e || op3 == 0x2f || op3 == 0x8e;
    int e = decode_sse_rr(s, op, 16, !store);
    if (e)
        return e;
    return s->out->ops[store ? 0 : 1].kind == OCERZ_OPK_MEM ? OCERZ_OK : OCERZ_EUNDEF;
}

static int decode_gather(DecState *s, uint8_t op3)
{
    static const int gather_ops[8] = {
        OCERZ_OP_VPGATHERDD, OCERZ_OP_VPGATHERDQ, OCERZ_OP_VPGATHERQD, OCERZ_OP_VPGATHERQQ,
        OCERZ_OP_VGATHERDPS, OCERZ_OP_VGATHERDPD, OCERZ_OP_VGATHERQPS, OCERZ_OP_VGATHERQPD,
    };
    if (s->end - s->p < 2)
        return OCERZ_ETRUNC;
    if ((s->p[0] >> 6) == 3 || (s->p[0] & 7) != 4)
        return OCERZ_EUNDEF;
    int index = ((s->p[1] >> 3) & 7) | (s->rex_x ? 8 : 0);
    ModRM m;
    int e = decode_modrm(s, &m, 16);
    if (e)
        return e;
    set_op(s, gather_ops[(op3 - 0x90) * 2 + (s->vex_w ? 1 : 0)]);
    s->out->opsize = 16;
    s->out->nops = 2;
    set_xmm(&s->out->ops[0], m.reg, 16);
    s->out->ops[1] = m.mem;
    s->out->ops[1].index = (uint8_t)index;
    return OCERZ_OK;
}

static int decode_0f38(DecState *s)
{
    uint8_t op3;
    int e = fetch8(s, &op3);
    if (e)
        return e;
    if (s->vex && op3 >= 0xf0)
        return decode_bmi(s, op3);
    if (op3 == 0xf0 || op3 == 0xf1) {
        if (sse_prefix(s) != MAND_F2)
            return decode_movbe(s, op3);
        int dsize = s->rex_w ? 8 : 4;
        int ssize = op3 == 0xf0 ? 1 : (s->rex_w ? 8 : (s->has_66 ? 2 : 4));
        ModRM m;
        e = decode_modrm(s, &m, ssize);
        if (e)
            return e;
        set_op(s, OCERZ_OP_CRC32);
        s->out->opsize = (uint8_t)dsize;
        s->out->nops = 2;
        set_reg(&s->out->ops[0], m.reg, dsize);
        if (ssize == 1)
            place_rm8(s, &m, &s->out->ops[1]);
        else
            place_rm(s, &m, &s->out->ops[1], ssize, 1);
        return OCERZ_OK;
    }
    int mmx = sse_prefix(s) == MAND_NONE && !s->vex && (op3 <= 0x0b || (op3 >= 0x1c && op3 <= 0x1e));
    if (sse_prefix(s) != MAND_66 && !mmx)
        return OCERZ_EUNDEF;

    int op;
    switch (op3) {
    case 0x00: op = OCERZ_OP_PSHUFB; break;
    case 0x01: op = OCERZ_OP_PHADDW; break;
    case 0x02: op = OCERZ_OP_PHADDD; break;
    case 0x03: op = OCERZ_OP_PHADDSW; break;
    case 0x04: op = OCERZ_OP_PMADDUBSW; break;
    case 0x05: op = OCERZ_OP_PHSUBW; break;
    case 0x06: op = OCERZ_OP_PHSUBD; break;
    case 0x07: op = OCERZ_OP_PHSUBSW; break;
    case 0x08: op = OCERZ_OP_PSIGNB; break;
    case 0x09: op = OCERZ_OP_PSIGNW; break;
    case 0x0a: op = OCERZ_OP_PSIGND; break;
    case 0x0b: op = OCERZ_OP_PMULHRSW; break;
    case 0x0c: if (!s->vex) return OCERZ_EUNDEF; op = OCERZ_OP_VPERMILPS; break;
    case 0x0d: if (!s->vex) return OCERZ_EUNDEF; op = OCERZ_OP_VPERMILPD; break;
    case 0x0e: if (!s->vex) return OCERZ_EUNDEF; op = OCERZ_OP_VTESTPS; break;
    case 0x0f: if (!s->vex) return OCERZ_EUNDEF; op = OCERZ_OP_VTESTPD; break;
    case 0x13: if (!s->vex) return OCERZ_EUNDEF; op = OCERZ_OP_VCVTPH2PS; break;
    case 0x18: if (!s->vex) return OCERZ_EUNDEF; op = OCERZ_OP_VBROADCASTSS; break;
    case 0x19: if (!s->vex) return OCERZ_EUNDEF; op = OCERZ_OP_VBROADCASTSD; break;
    case 0x1a: if (!s->vex) return OCERZ_EUNDEF; op = OCERZ_OP_VBROADCASTF128; break;
    case 0x16: if (!s->vex || !s->vex_l || s->vex_w) return OCERZ_EUNDEF; op = OCERZ_OP_VPERMPS; break;
    case 0x36: if (!s->vex || !s->vex_l || s->vex_w) return OCERZ_EUNDEF; op = OCERZ_OP_VPERMD; break;
    case 0x45: if (!s->vex) return OCERZ_EUNDEF; op = s->vex_w ? OCERZ_OP_VPSRLVQ : OCERZ_OP_VPSRLVD; break;
    case 0x46: if (!s->vex || s->vex_w) return OCERZ_EUNDEF; op = OCERZ_OP_VPSRAVD; break;
    case 0x47: if (!s->vex) return OCERZ_EUNDEF; op = s->vex_w ? OCERZ_OP_VPSLLVQ : OCERZ_OP_VPSLLVD; break;
    case 0x58: if (!s->vex || s->vex_w) return OCERZ_EUNDEF; op = OCERZ_OP_VPBROADCASTD; break;
    case 0x59: if (!s->vex || s->vex_w) return OCERZ_EUNDEF; op = OCERZ_OP_VPBROADCASTQ; break;
    case 0x5a: if (!s->vex || !s->vex_l || s->vex_w) return OCERZ_EUNDEF; op = OCERZ_OP_VBROADCASTI128; break;
    case 0x78: if (!s->vex || s->vex_w) return OCERZ_EUNDEF; op = OCERZ_OP_VPBROADCASTB; break;
    case 0x79: if (!s->vex || s->vex_w) return OCERZ_EUNDEF; op = OCERZ_OP_VPBROADCASTW; break;
    case 0x2c: case 0x2d: case 0x2e: case 0x2f: case 0x8c: case 0x8e:
        if (!s->vex) return OCERZ_EUNDEF;
        return decode_maskmov(s, op3);
    case 0x90: case 0x91: case 0x92: case 0x93:
        if (!s->vex) return OCERZ_EUNDEF;
        return decode_gather(s, op3);
    case 0x10: op = OCERZ_OP_PBLENDVB; break;
    case 0x14: op = OCERZ_OP_BLENDVPS; break;
    case 0x15: op = OCERZ_OP_BLENDVPD; break;
    case 0x17: op = OCERZ_OP_PTEST; break;
    case 0x1c: op = OCERZ_OP_PABSB; break;
    case 0x1d: op = OCERZ_OP_PABSW; break;
    case 0x1e: op = OCERZ_OP_PABSD; break;
    case 0x20: op = OCERZ_OP_PMOVSXBW; break;
    case 0x21: op = OCERZ_OP_PMOVSXBD; break;
    case 0x22: op = OCERZ_OP_PMOVSXBQ; break;
    case 0x23: op = OCERZ_OP_PMOVSXWD; break;
    case 0x24: op = OCERZ_OP_PMOVSXWQ; break;
    case 0x25: op = OCERZ_OP_PMOVSXDQ; break;
    case 0x28: op = OCERZ_OP_PMULDQ; break;
    case 0x29: op = OCERZ_OP_PCMPEQQ; break;
    case 0x2a: op = OCERZ_OP_MOVDQA; break;
    case 0x30: op = OCERZ_OP_PMOVZXBW; break;
    case 0x31: op = OCERZ_OP_PMOVZXBD; break;
    case 0x32: op = OCERZ_OP_PMOVZXBQ; break;
    case 0x33: op = OCERZ_OP_PMOVZXWD; break;
    case 0x34: op = OCERZ_OP_PMOVZXWQ; break;
    case 0x35: op = OCERZ_OP_PMOVZXDQ; break;
    case 0x37: op = OCERZ_OP_PCMPGTQ; break;
    case 0x38: op = OCERZ_OP_PMINSB; break;
    case 0x39: op = OCERZ_OP_PMINSD; break;
    case 0x3a: op = OCERZ_OP_PMINUW; break;
    case 0x3b: op = OCERZ_OP_PMINUD; break;
    case 0x3c: op = OCERZ_OP_PMAXSB; break;
    case 0x3d: op = OCERZ_OP_PMAXSD; break;
    case 0x3e: op = OCERZ_OP_PMAXUW; break;
    case 0x3f: op = OCERZ_OP_PMAXUD; break;
    case 0x40: op = OCERZ_OP_PMULLD; break;
    case 0x41: op = OCERZ_OP_PHMINPOSUW; break;
    case 0x2b: op = OCERZ_OP_PACKUSDW; break;
    case 0xdb: op = OCERZ_OP_AESIMC; break;
    case 0xdc: op = OCERZ_OP_AESENC; break;
    case 0xdd: op = OCERZ_OP_AESENCLAST; break;
    case 0xde: op = OCERZ_OP_AESDEC; break;
    case 0xdf: op = OCERZ_OP_AESDECLAST; break;
    default:
        if (s->vex && op3 >= 0x96 && op3 <= 0xbf && (op3 & 0x0f) >= 6) {
            int lo = op3 & 0x0f;
            op = OCERZ_OP_VFMA_FIRST + ((((op3 >> 4) - 9) * 10 + lo - 6) * 2 + (s->vex_w ? 1 : 0));
            return decode_sse_rr(s, op, (lo >= 9 && (lo & 1)) ? (s->vex_w ? 8 : 4) : 16, 1);
        }
        return OCERZ_EUNDEF;
    }
    if (mmx)
        return decode_mmx_rr(s, op, 1);
    return decode_sse_rr(s, op, 16, 1);
}

static int decode_0f3a(DecState *s)
{
    uint8_t op3;
    int e = fetch8(s, &op3);
    if (e)
        return e;
    if (op3 == 0x0f && sse_prefix(s) == MAND_NONE && !s->vex)
        return decode_mmx_rri(s, OCERZ_OP_PALIGNR);
    if (op3 == 0xf0 && s->vex) {
        if (sse_prefix(s) != MAND_F2 || s->vex_l)
            return OCERZ_EUNDEF;
        int size = s->vex_w ? 8 : 4;
        ModRM m;
        e = decode_modrm(s, &m, size);
        if (e)
            return e;
        set_op(s, OCERZ_OP_RORX);
        s->out->opsize = (uint8_t)size;
        s->out->nops = 3;
        set_reg(&s->out->ops[0], m.reg, size);
        place_rm(s, &m, &s->out->ops[1], size, 1);
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    if (sse_prefix(s) != MAND_66)
        return OCERZ_EUNDEF;

    switch (op3) {
    case 0x00: case 0x01:
        if (!s->vex || !s->vex_l || !s->vex_w) return OCERZ_EUNDEF;
        return decode_pint_imm(s, op3 ? OCERZ_OP_VPERMPD : OCERZ_OP_VPERMQ);
    case 0x02: if (!s->vex || s->vex_w) return OCERZ_EUNDEF; return decode_pint_imm(s, OCERZ_OP_VPBLENDD);
    case 0x38: if (!s->vex || !s->vex_l || s->vex_w) return OCERZ_EUNDEF; return decode_pint_imm(s, OCERZ_OP_VINSERTI128);
    case 0x39: if (!s->vex || !s->vex_l || s->vex_w) return OCERZ_EUNDEF; return decode_sse_rri(s, OCERZ_OP_VEXTRACTI128, 16, 0);
    case 0x46: if (!s->vex || !s->vex_l || s->vex_w) return OCERZ_EUNDEF; return decode_pint_imm(s, OCERZ_OP_VPERM2I128);
    case 0x04: if (!s->vex) return OCERZ_EUNDEF; return decode_pint_imm(s, OCERZ_OP_VPERMILPS);
    case 0x05: if (!s->vex) return OCERZ_EUNDEF; return decode_pint_imm(s, OCERZ_OP_VPERMILPD);
    case 0x06: if (!s->vex) return OCERZ_EUNDEF; return decode_pint_imm(s, OCERZ_OP_VPERM2F128);
    case 0x18: if (!s->vex) return OCERZ_EUNDEF; return decode_pint_imm(s, OCERZ_OP_VINSERTF128);
    case 0x19: if (!s->vex) return OCERZ_EUNDEF; return decode_sse_rri(s, OCERZ_OP_VEXTRACTF128, 16, 0);
    case 0x1d: if (!s->vex) return OCERZ_EUNDEF; return decode_sse_rri(s, OCERZ_OP_VCVTPS2PH, 16, 0);
    case 0x4a: case 0x4b: case 0x4c: {
        if (!s->vex) return OCERZ_EUNDEF;
        int bop = op3 == 0x4a ? OCERZ_OP_BLENDVPS : op3 == 0x4b ? OCERZ_OP_BLENDVPD : OCERZ_OP_PBLENDVB;
        e = decode_pint_imm(s, bop);
        if (e)
            return e;
        set_xmm(&s->out->ops[2], (int)((s->out->ops[2].imm >> 4) & 0xf), 16);
        return OCERZ_OK;
    }
    case 0x08:
        return decode_pint_imm(s, OCERZ_OP_ROUNDPS);
    case 0x09:
        return decode_pint_imm(s, OCERZ_OP_ROUNDPD);
    case 0x0a:
        return decode_sse_rri(s, OCERZ_OP_ROUNDSS, 4, 1);
    case 0x0b:
        return decode_sse_rri(s, OCERZ_OP_ROUNDSD, 8, 1);
    case 0x0c:
        return decode_pint_imm(s, OCERZ_OP_BLENDPS);
    case 0x0d:
        return decode_pint_imm(s, OCERZ_OP_BLENDPD);
    case 0x0e:
        return decode_pint_imm(s, OCERZ_OP_PBLENDW);
    case 0x0f:
        return decode_pint_imm(s, OCERZ_OP_PALIGNR);
    case 0x40:
        return decode_pint_imm(s, OCERZ_OP_DPPS);
    case 0x41:
        return decode_pint_imm(s, OCERZ_OP_DPPD);
    case 0x42:
        return decode_pint_imm(s, OCERZ_OP_MPSADBW);
    case 0x60:
        return decode_pint_imm(s, OCERZ_OP_PCMPESTRM);
    case 0x61:
        return decode_pint_imm(s, OCERZ_OP_PCMPESTRI);
    case 0x62:
        return decode_pint_imm(s, OCERZ_OP_PCMPISTRM);
    case 0x63:
        return decode_pint_imm(s, OCERZ_OP_PCMPISTRI);
    case 0x14: {
        ModRM m;
        e = decode_modrm(s, &m, 1);
        if (e)
            return e;
        set_op(s, OCERZ_OP_PEXTRB);
        s->out->opsize = 1;
        s->out->nops = 3;
        if (rm_is_reg(&m))
            set_reg(&s->out->ops[0], m.rm, s->rex_w ? 8 : 4);
        else {
            s->out->ops[0] = m.mem;
            s->out->ops[0].size = 1;
        }
        set_xmm(&s->out->ops[1], m.reg, 16);
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    case 0x15: {
        ModRM m;
        e = decode_modrm(s, &m, 2);
        if (e)
            return e;
        set_op(s, OCERZ_OP_PEXTRW);
        s->out->opsize = 2;
        s->out->nops = 3;
        if (rm_is_reg(&m))
            set_reg(&s->out->ops[0], m.rm, s->rex_w ? 8 : 4);
        else {
            s->out->ops[0] = m.mem;
            s->out->ops[0].size = 2;
        }
        set_xmm(&s->out->ops[1], m.reg, 16);
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    case 0x16: {
        ModRM m;
        int gsize = s->rex_w ? 8 : 4;
        e = decode_modrm(s, &m, gsize);
        if (e)
            return e;
        set_op(s, s->rex_w ? OCERZ_OP_PEXTRQ : OCERZ_OP_PEXTRD);
        s->out->opsize = (uint8_t)gsize;
        s->out->nops = 3;
        place_rm(s, &m, &s->out->ops[0], gsize, 1);
        set_xmm(&s->out->ops[1], m.reg, 16);
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    case 0x17: {
        ModRM m;
        e = decode_modrm(s, &m, 4);
        if (e)
            return e;
        set_op(s, OCERZ_OP_EXTRACTPS);
        s->out->opsize = 4;
        s->out->nops = 3;
        place_rm(s, &m, &s->out->ops[0], 4, 1);
        set_xmm(&s->out->ops[1], m.reg, 16);
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    case 0x20: {
        ModRM m;
        e = decode_modrm(s, &m, 1);
        if (e)
            return e;
        set_op(s, OCERZ_OP_PINSRB);
        s->out->opsize = 16;
        s->out->nops = 3;
        set_xmm(&s->out->ops[0], m.reg, 16);
        if (rm_is_reg(&m))
            set_reg(&s->out->ops[1], m.rm, 4);
        else {
            s->out->ops[1] = m.mem;
            s->out->ops[1].size = 1;
        }
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    case 0x21:
        return decode_sse_rri(s, OCERZ_OP_INSERTPS, 4, 1);
    case 0x44:
        return decode_pint_imm(s, OCERZ_OP_PCLMULQDQ);
    case 0xdf:
        return decode_pint_imm(s, OCERZ_OP_AESKEYGENASSIST);
    case 0x22: {
        ModRM m;
        int gsize = s->rex_w ? 8 : 4;
        e = decode_modrm(s, &m, gsize);
        if (e)
            return e;
        set_op(s, s->rex_w ? OCERZ_OP_PINSRQ : OCERZ_OP_PINSRD);
        s->out->opsize = 16;
        s->out->nops = 3;
        set_xmm(&s->out->ops[0], m.reg, 16);
        place_rm(s, &m, &s->out->ops[1], gsize, 1);
        return read_imm8s(s, &s->out->ops[2], 1);
    }
    }

    return OCERZ_EUNDEF;
}

static int x87_mem(DecState *s, ModRM *m, int op, int size)
{
    set_op(s, op);
    s->out->opsize = (uint8_t)size;
    s->out->nops = 1;
    s->out->ops[0] = m->mem;
    s->out->ops[0].size = (uint8_t)size;
    return OCERZ_OK;
}

/* FLDENV, FNSTENV, FNSAVE and FRSTOR take the 16-bit image under a 66 prefix. */
static int x87_env(DecState *s, ModRM *m, int op, int size16, int size32)
{
    return x87_mem(s, m, op, s->has_66 ? size16 : size32);
}

/* One register operand: the compares, loads, stores and exchanges with ST(i). */
static int x87_st1(DecState *s, int op, int i)
{
    set_op(s, op);
    s->out->opsize = 10;
    s->out->nops = 1;
    set_st(&s->out->ops[0], i);
    return OCERZ_OK;
}

/* Destination first: arithmetic, FCMOVcc and FCOMI read ops[1] into ops[0]. */
static int x87_st2(DecState *s, int op, int dst, int src)
{
    set_op(s, op);
    s->out->opsize = 10;
    s->out->nops = 2;
    set_st(&s->out->ops[0], dst);
    set_st(&s->out->ops[1], src);
    return OCERZ_OK;
}

static int x87_bare(DecState *s, int op)
{
    set_op(s, op);
    s->out->nops = 0;
    return OCERZ_OK;
}

static const uint16_t x87_real_ops[8] = {
    OCERZ_OP_FADD, OCERZ_OP_FMUL, OCERZ_OP_FCOM, OCERZ_OP_FCOMP,
    OCERZ_OP_FSUB, OCERZ_OP_FSUBR, OCERZ_OP_FDIV, OCERZ_OP_FDIVR,
};
static const uint16_t x87_int_ops[8] = {
    OCERZ_OP_FIADD, OCERZ_OP_FIMUL, OCERZ_OP_FICOM, OCERZ_OP_FICOMP,
    OCERZ_OP_FISUB, OCERZ_OP_FISUBR, OCERZ_OP_FIDIV, OCERZ_OP_FIDIVR,
};

static int x87_fcmov(DecState *s, int idx, int i, int negate)
{
    static const uint8_t cc[4] = { OCERZ_CC_B, OCERZ_CC_E, OCERZ_CC_BE, OCERZ_CC_P };
    static const uint8_t ncc[4] = { OCERZ_CC_AE, OCERZ_CC_NE, OCERZ_CC_A, OCERZ_CC_NP };
    x87_st2(s, OCERZ_OP_FCMOVCC, 0, i);
    s->out->cc = negate ? ncc[idx] : cc[idx];
    return OCERZ_OK;
}

static int x87_d8(DecState *s, ModRM *m)
{
    int idx = m->reg & 7;
    if (!rm_is_reg(m))
        return x87_mem(s, m, x87_real_ops[idx], 4);
    int i = m->rm & 7;
    if (idx == 2 || idx == 3)
        return x87_st1(s, x87_real_ops[idx], i);
    return x87_st2(s, x87_real_ops[idx], 0, i);
}

static int x87_d9(DecState *s, ModRM *m)
{
    int idx = m->reg & 7;
    if (!rm_is_reg(m)) {
        switch (idx) {
        case 0: return x87_mem(s, m, OCERZ_OP_FLD, 4);
        case 2: return x87_mem(s, m, OCERZ_OP_FST, 4);
        case 3: return x87_mem(s, m, OCERZ_OP_FSTP, 4);
        case 4: return x87_env(s, m, OCERZ_OP_FLDENV, 14, 28);
        case 5: return x87_mem(s, m, OCERZ_OP_FLDCW, 2);
        case 6: return x87_env(s, m, OCERZ_OP_FNSTENV, 14, 28);
        case 7: return x87_mem(s, m, OCERZ_OP_FNSTCW, 2);
        default: return OCERZ_EUNDEF;
        }
    }
    int i = m->rm & 7;
    uint8_t modrm = (uint8_t)(0xc0 | ((m->reg & 7) << 3) | (m->rm & 7));
    switch (idx) {
    case 0: return x87_st1(s, OCERZ_OP_FLD, i);
    case 1: return x87_st1(s, OCERZ_OP_FXCH, i);
    case 3: return x87_st1(s, OCERZ_OP_FSTP, i);
    default: break;
    }
    switch (modrm) {
    case 0xd0: return x87_bare(s, OCERZ_OP_NOP);
    case 0xe0: return x87_bare(s, OCERZ_OP_FCHS);
    case 0xe1: return x87_bare(s, OCERZ_OP_FABS);
    case 0xe4: return x87_bare(s, OCERZ_OP_FTST);
    case 0xe5: return x87_bare(s, OCERZ_OP_FXAM);
    case 0xe8: return x87_bare(s, OCERZ_OP_FLD1);
    case 0xe9: return x87_bare(s, OCERZ_OP_FLDL2T);
    case 0xea: return x87_bare(s, OCERZ_OP_FLDL2E);
    case 0xeb: return x87_bare(s, OCERZ_OP_FLDPI);
    case 0xec: return x87_bare(s, OCERZ_OP_FLDLG2);
    case 0xed: return x87_bare(s, OCERZ_OP_FLDLN2);
    case 0xee: return x87_bare(s, OCERZ_OP_FLDZ);
    case 0xf0: return x87_bare(s, OCERZ_OP_F2XM1);
    case 0xf1: return x87_bare(s, OCERZ_OP_FYL2X);
    case 0xf2: return x87_bare(s, OCERZ_OP_FPTAN);
    case 0xf3: return x87_bare(s, OCERZ_OP_FPATAN);
    case 0xf4: return x87_bare(s, OCERZ_OP_FXTRACT);
    case 0xf5: return x87_bare(s, OCERZ_OP_FPREM1);
    case 0xf6: return x87_bare(s, OCERZ_OP_FDECSTP);
    case 0xf7: return x87_bare(s, OCERZ_OP_FINCSTP);
    case 0xf8: return x87_bare(s, OCERZ_OP_FPREM);
    case 0xf9: return x87_bare(s, OCERZ_OP_FYL2XP1);
    case 0xfa: return x87_bare(s, OCERZ_OP_FSQRT);
    case 0xfb: return x87_bare(s, OCERZ_OP_FSINCOS);
    case 0xfc: return x87_bare(s, OCERZ_OP_FRNDINT);
    case 0xfd: return x87_bare(s, OCERZ_OP_FSCALE);
    case 0xfe: return x87_bare(s, OCERZ_OP_FSIN);
    case 0xff: return x87_bare(s, OCERZ_OP_FCOS);
    default: return OCERZ_EUNDEF;
    }
}

static int x87_da(DecState *s, ModRM *m)
{
    int idx = m->reg & 7;
    if (!rm_is_reg(m))
        return x87_mem(s, m, x87_int_ops[idx], 4);
    int i = m->rm & 7;
    uint8_t modrm = (uint8_t)(0xc0 | ((m->reg & 7) << 3) | (m->rm & 7));
    if (modrm == 0xe9)
        return x87_bare(s, OCERZ_OP_FUCOMPP);
    if (idx < 4)
        return x87_fcmov(s, idx, i, 0);
    return OCERZ_EUNDEF;
}

static int x87_db(DecState *s, ModRM *m)
{
    int idx = m->reg & 7;
    if (!rm_is_reg(m)) {
        switch (idx) {
        case 0: return x87_mem(s, m, OCERZ_OP_FILD, 4);
        case 1: return x87_mem(s, m, OCERZ_OP_FISTTP, 4);
        case 2: return x87_mem(s, m, OCERZ_OP_FIST, 4);
        case 3: return x87_mem(s, m, OCERZ_OP_FISTP, 4);
        case 5: return x87_mem(s, m, OCERZ_OP_FLD, 10);
        case 7: return x87_mem(s, m, OCERZ_OP_FSTP, 10);
        default: return OCERZ_EUNDEF;
        }
    }
    int i = m->rm & 7;
    uint8_t modrm = (uint8_t)(0xc0 | ((m->reg & 7) << 3) | (m->rm & 7));
    switch (modrm) {
    case 0xe0: case 0xe1: case 0xe4:
        /* FNENI, FNDISI and FNSETPM: 8087 and 287 controls a 387 ignores. */
        return x87_bare(s, OCERZ_OP_NOP);
    case 0xe2: return x87_bare(s, OCERZ_OP_FNCLEX);
    case 0xe3: return x87_bare(s, OCERZ_OP_FNINIT);
    default: break;
    }
    if (idx < 4)
        return x87_fcmov(s, idx, i, 1);
    if (idx == 5)
        return x87_st2(s, OCERZ_OP_FUCOMI, 0, i);
    if (idx == 6)
        return x87_st2(s, OCERZ_OP_FCOMI, 0, i);
    return OCERZ_EUNDEF;
}

static int x87_dc(DecState *s, ModRM *m)
{
    static const uint16_t reg_ops[8] = {
        OCERZ_OP_FADD, OCERZ_OP_FMUL, OCERZ_OP_FCOM, OCERZ_OP_FCOMP,
        OCERZ_OP_FSUBR, OCERZ_OP_FSUB, OCERZ_OP_FDIVR, OCERZ_OP_FDIV,
    };
    int idx = m->reg & 7;
    if (!rm_is_reg(m))
        return x87_mem(s, m, x87_real_ops[idx], 8);
    int i = m->rm & 7;
    if (idx == 2 || idx == 3)
        return x87_st1(s, reg_ops[idx], i);
    return x87_st2(s, reg_ops[idx], i, 0);
}

static int x87_dd(DecState *s, ModRM *m)
{
    int idx = m->reg & 7;
    if (!rm_is_reg(m)) {
        switch (idx) {
        case 0: return x87_mem(s, m, OCERZ_OP_FLD, 8);
        case 1: return x87_mem(s, m, OCERZ_OP_FISTTP, 8);
        case 2: return x87_mem(s, m, OCERZ_OP_FST, 8);
        case 3: return x87_mem(s, m, OCERZ_OP_FSTP, 8);
        case 4: return x87_env(s, m, OCERZ_OP_FRSTOR, 94, 108);
        case 6: return x87_env(s, m, OCERZ_OP_FNSAVE, 94, 108);
        case 7: return x87_mem(s, m, OCERZ_OP_FNSTSW, 2);
        default: return OCERZ_EUNDEF;
        }
    }
    int i = m->rm & 7;
    switch (idx) {
    case 0: return x87_st1(s, OCERZ_OP_FFREE, i);
    case 1: return x87_st1(s, OCERZ_OP_FXCH, i);
    case 2: return x87_st1(s, OCERZ_OP_FST, i);
    case 3: return x87_st1(s, OCERZ_OP_FSTP, i);
    case 4: return x87_st1(s, OCERZ_OP_FUCOM, i);
    case 5: return x87_st1(s, OCERZ_OP_FUCOMP, i);
    default: return OCERZ_EUNDEF;
    }
}

static int x87_de(DecState *s, ModRM *m)
{
    static const uint16_t reg_ops[8] = {
        OCERZ_OP_FADDP, OCERZ_OP_FMULP, OCERZ_OP_FCOMP, OCERZ_OP_FCOMP,
        OCERZ_OP_FSUBRP, OCERZ_OP_FSUBP, OCERZ_OP_FDIVRP, OCERZ_OP_FDIVP,
    };
    int idx = m->reg & 7;
    if (!rm_is_reg(m))
        return x87_mem(s, m, x87_int_ops[idx], 2);
    int i = m->rm & 7;
    uint8_t modrm = (uint8_t)(0xc0 | ((m->reg & 7) << 3) | (m->rm & 7));
    if (modrm == 0xd9)
        return x87_bare(s, OCERZ_OP_FCOMPP);
    if (idx == 2 || idx == 3)
        return x87_st1(s, OCERZ_OP_FCOMP, i);
    return x87_st2(s, reg_ops[idx], i, 0);
}

static int x87_df(DecState *s, ModRM *m)
{
    int idx = m->reg & 7;
    if (!rm_is_reg(m)) {
        switch (idx) {
        case 0: return x87_mem(s, m, OCERZ_OP_FILD, 2);
        case 1: return x87_mem(s, m, OCERZ_OP_FISTTP, 2);
        case 2: return x87_mem(s, m, OCERZ_OP_FIST, 2);
        case 3: return x87_mem(s, m, OCERZ_OP_FISTP, 2);
        case 4: return x87_mem(s, m, OCERZ_OP_FBLD, 10);
        case 5: return x87_mem(s, m, OCERZ_OP_FILD, 8);
        case 6: return x87_mem(s, m, OCERZ_OP_FBSTP, 10);
        case 7: return x87_mem(s, m, OCERZ_OP_FISTP, 8);
        default: return OCERZ_EUNDEF;
        }
    }
    int i = m->rm & 7;
    uint8_t modrm = (uint8_t)(0xc0 | ((m->reg & 7) << 3) | (m->rm & 7));
    if (modrm == 0xe0) {
        set_op(s, OCERZ_OP_FNSTSW);
        s->out->opsize = 2;
        s->out->nops = 1;
        set_reg(&s->out->ops[0], OCERZ_RAX, 2);
        return OCERZ_OK;
    }
    switch (idx) {
    case 0: return x87_st1(s, OCERZ_OP_FFREEP, i);
    case 1: return x87_st1(s, OCERZ_OP_FXCH, i);
    case 2: case 3: return x87_st1(s, OCERZ_OP_FSTP, i);
    case 5: return x87_st2(s, OCERZ_OP_FUCOMIP, 0, i);
    case 6: return x87_st2(s, OCERZ_OP_FCOMIP, 0, i);
    default: return OCERZ_EUNDEF;
    }
}

static int decode_x87(DecState *s, uint8_t op)
{
    ModRM m;
    int e = decode_modrm(s, &m, 4);
    if (e)
        return e;
    switch (op) {
    case 0xd8: return x87_d8(s, &m);
    case 0xd9: return x87_d9(s, &m);
    case 0xda: return x87_da(s, &m);
    case 0xdb: return x87_db(s, &m);
    case 0xdc: return x87_dc(s, &m);
    case 0xdd: return x87_dd(s, &m);
    case 0xde: return x87_de(s, &m);
    default: return x87_df(s, &m);
    }
}

static const char *op_names[OCERZ_OP_COUNT];
static int op_names_init;

static void init_op_names(void)
{
    if (op_names_init)
        return;
    op_names_init = 1;
    for (int i = 0; i < OCERZ_OP_COUNT; i++)
        op_names[i] = "?";
    op_names[OCERZ_OP_INVALID] = "(invalid)";
    op_names[OCERZ_OP_MOV] = "mov";
    op_names[OCERZ_OP_MOVZX] = "movzx";
    op_names[OCERZ_OP_MOVSX] = "movsx";
    op_names[OCERZ_OP_MOVSXD] = "movsxd";
    op_names[OCERZ_OP_LEA] = "lea";
    op_names[OCERZ_OP_XCHG] = "xchg";
    op_names[OCERZ_OP_BSWAP] = "bswap";
    op_names[OCERZ_OP_PUSH] = "push";
    op_names[OCERZ_OP_POP] = "pop";
    op_names[OCERZ_OP_PUSHF] = "pushf";
    op_names[OCERZ_OP_POPF] = "popf";
    op_names[OCERZ_OP_LAHF] = "lahf";
    op_names[OCERZ_OP_SAHF] = "sahf";
    op_names[OCERZ_OP_CBW] = "cbw";
    op_names[OCERZ_OP_CWD] = "cwd";
    op_names[OCERZ_OP_CMOVCC] = "cmovcc";
    op_names[OCERZ_OP_SETCC] = "setcc";
    op_names[OCERZ_OP_ADD] = "add";
    op_names[OCERZ_OP_ADC] = "adc";
    op_names[OCERZ_OP_SUB] = "sub";
    op_names[OCERZ_OP_SBB] = "sbb";
    op_names[OCERZ_OP_AND] = "and";
    op_names[OCERZ_OP_OR] = "or";
    op_names[OCERZ_OP_XOR] = "xor";
    op_names[OCERZ_OP_CMP] = "cmp";
    op_names[OCERZ_OP_TEST] = "test";
    op_names[OCERZ_OP_INC] = "inc";
    op_names[OCERZ_OP_DEC] = "dec";
    op_names[OCERZ_OP_NEG] = "neg";
    op_names[OCERZ_OP_NOT] = "not";
    op_names[OCERZ_OP_MUL] = "mul";
    op_names[OCERZ_OP_IMUL] = "imul";
    op_names[OCERZ_OP_DIV] = "div";
    op_names[OCERZ_OP_IDIV] = "idiv";
    op_names[OCERZ_OP_SHL] = "shl";
    op_names[OCERZ_OP_SHR] = "shr";
    op_names[OCERZ_OP_SAR] = "sar";
    op_names[OCERZ_OP_ROL] = "rol";
    op_names[OCERZ_OP_ROR] = "ror";
    op_names[OCERZ_OP_RCL] = "rcl";
    op_names[OCERZ_OP_RCR] = "rcr";
    op_names[OCERZ_OP_SHLD] = "shld";
    op_names[OCERZ_OP_SHRD] = "shrd";
    op_names[OCERZ_OP_BT] = "bt";
    op_names[OCERZ_OP_BTS] = "bts";
    op_names[OCERZ_OP_BTR] = "btr";
    op_names[OCERZ_OP_BTC] = "btc";
    op_names[OCERZ_OP_BSF] = "bsf";
    op_names[OCERZ_OP_BSR] = "bsr";
    op_names[OCERZ_OP_POPCNT] = "popcnt";
    op_names[OCERZ_OP_TZCNT] = "tzcnt";
    op_names[OCERZ_OP_LZCNT] = "lzcnt";
    op_names[OCERZ_OP_JMP] = "jmp";
    op_names[OCERZ_OP_JCC] = "jcc";
    op_names[OCERZ_OP_JRCXZ] = "jrcxz";
    op_names[OCERZ_OP_LOOP] = "loop";
    op_names[OCERZ_OP_LOOPE] = "loope";
    op_names[OCERZ_OP_LOOPNE] = "loopne";
    op_names[OCERZ_OP_CALL] = "call";
    op_names[OCERZ_OP_RET] = "ret";
    op_names[OCERZ_OP_IRET] = "iret";
    op_names[OCERZ_OP_JMPF] = "jmpf";
    op_names[OCERZ_OP_CALLF] = "callf";
    op_names[OCERZ_OP_RETF] = "retf";
    op_names[OCERZ_OP_MOVSEG] = "mov_sreg";
    op_names[OCERZ_OP_MOVFROMSEG] = "mov_from_sreg";
    op_names[OCERZ_OP_ENTER] = "enter";
    op_names[OCERZ_OP_LEAVE] = "leave";
    op_names[OCERZ_OP_INT3] = "int3";
    op_names[OCERZ_OP_INT] = "int";
    op_names[OCERZ_OP_UD2] = "ud2";
    op_names[OCERZ_OP_HLT] = "hlt";
    op_names[OCERZ_OP_MOVS] = "movs";
    op_names[OCERZ_OP_STOS] = "stos";
    op_names[OCERZ_OP_LODS] = "lods";
    op_names[OCERZ_OP_SCAS] = "scas";
    op_names[OCERZ_OP_CMPS] = "cmps";
    op_names[OCERZ_OP_XADD] = "xadd";
    op_names[OCERZ_OP_CMPXCHG] = "cmpxchg";
    op_names[OCERZ_OP_CMPXCHGXB] = "cmpxchgxb";
    op_names[OCERZ_OP_CLC] = "clc";
    op_names[OCERZ_OP_STC] = "stc";
    op_names[OCERZ_OP_CMC] = "cmc";
    op_names[OCERZ_OP_CLD] = "cld";
    op_names[OCERZ_OP_STD] = "std";
    op_names[OCERZ_OP_SYSCALL] = "syscall";
    op_names[OCERZ_OP_SYSENTER] = "sysenter";
    op_names[OCERZ_OP_CPUID] = "cpuid";
    op_names[OCERZ_OP_RDTSC] = "rdtsc";
    op_names[OCERZ_OP_RDTSCP] = "rdtscp";
    op_names[OCERZ_OP_PAUSE] = "pause";
    op_names[OCERZ_OP_NOP] = "nop";
    op_names[OCERZ_OP_MFENCE] = "mfence";
    op_names[OCERZ_OP_LFENCE] = "lfence";
    op_names[OCERZ_OP_SFENCE] = "sfence";
    op_names[OCERZ_OP_XGETBV] = "xgetbv";
    op_names[OCERZ_OP_SGDT] = "sgdt";
    op_names[OCERZ_OP_SIDT] = "sidt";
    op_names[OCERZ_OP_FXSAVE] = "fxsave";
    op_names[OCERZ_OP_FXRSTOR] = "fxrstor";
    op_names[OCERZ_OP_LDMXCSR] = "ldmxcsr";
    op_names[OCERZ_OP_STMXCSR] = "stmxcsr";
    op_names[OCERZ_OP_PREFETCH] = "prefetch";
    op_names[OCERZ_OP_CLFLUSH] = "clflush";
    op_names[OCERZ_OP_EMMS] = "emms";
    op_names[OCERZ_OP_FLD] = "fld";
    op_names[OCERZ_OP_FST] = "fst";
    op_names[OCERZ_OP_FSTP] = "fstp";
    op_names[OCERZ_OP_FILD] = "fild";
    op_names[OCERZ_OP_FIST] = "fist";
    op_names[OCERZ_OP_FISTP] = "fistp";
    op_names[OCERZ_OP_FLDCW] = "fldcw";
    op_names[OCERZ_OP_FNSTCW] = "fnstcw";
    op_names[OCERZ_OP_FNSTSW] = "fnstsw";
    op_names[OCERZ_OP_FNSTENV] = "fnstenv";
    op_names[OCERZ_OP_FLDENV] = "fldenv";
    op_names[OCERZ_OP_FXCH] = "fxch";
    op_names[OCERZ_OP_FCHS] = "fchs";
    op_names[OCERZ_OP_FABS] = "fabs";
    op_names[OCERZ_OP_FADD] = "fadd";
    op_names[OCERZ_OP_FADDP] = "faddp";
    op_names[OCERZ_OP_FIADD] = "fiadd";
    op_names[OCERZ_OP_FSUB] = "fsub";
    op_names[OCERZ_OP_FSUBR] = "fsubr";
    op_names[OCERZ_OP_FSUBP] = "fsubp";
    op_names[OCERZ_OP_FSUBRP] = "fsubrp";
    op_names[OCERZ_OP_FISUB] = "fisub";
    op_names[OCERZ_OP_FISUBR] = "fisubr";
    op_names[OCERZ_OP_FMUL] = "fmul";
    op_names[OCERZ_OP_FMULP] = "fmulp";
    op_names[OCERZ_OP_FIMUL] = "fimul";
    op_names[OCERZ_OP_FDIV] = "fdiv";
    op_names[OCERZ_OP_FDIVR] = "fdivr";
    op_names[OCERZ_OP_FDIVP] = "fdivp";
    op_names[OCERZ_OP_FDIVRP] = "fdivrp";
    op_names[OCERZ_OP_FIDIV] = "fidiv";
    op_names[OCERZ_OP_FIDIVR] = "fidivr";
    op_names[OCERZ_OP_FCOM] = "fcom";
    op_names[OCERZ_OP_FCOMP] = "fcomp";
    op_names[OCERZ_OP_FCOMPP] = "fcompp";
    op_names[OCERZ_OP_FCOMI] = "fcomi";
    op_names[OCERZ_OP_FCOMIP] = "fcomip";
    op_names[OCERZ_OP_FUCOM] = "fucom";
    op_names[OCERZ_OP_FUCOMP] = "fucomp";
    op_names[OCERZ_OP_FUCOMPP] = "fucompp";
    op_names[OCERZ_OP_FUCOMI] = "fucomi";
    op_names[OCERZ_OP_FUCOMIP] = "fucomip";
    op_names[OCERZ_OP_FCMOVCC] = "fcmovcc";
    op_names[OCERZ_OP_FTST] = "ftst";
    op_names[OCERZ_OP_FLDZ] = "fldz";
    op_names[OCERZ_OP_FLD1] = "fld1";
    op_names[OCERZ_OP_FLDPI] = "fldpi";
    op_names[OCERZ_OP_FLDL2E] = "fldl2e";
    op_names[OCERZ_OP_FLDL2T] = "fldl2t";
    op_names[OCERZ_OP_FLDLG2] = "fldlg2";
    op_names[OCERZ_OP_FLDLN2] = "fldln2";
    op_names[OCERZ_OP_FSQRT] = "fsqrt";
    op_names[OCERZ_OP_FRNDINT] = "frndint";
    op_names[OCERZ_OP_F2XM1] = "f2xm1";
    op_names[OCERZ_OP_FYL2X] = "fyl2x";
    op_names[OCERZ_OP_FPTAN] = "fptan";
    op_names[OCERZ_OP_FPATAN] = "fpatan";
    op_names[OCERZ_OP_FPREM] = "fprem";
    op_names[OCERZ_OP_FPREM1] = "fprem1";
    op_names[OCERZ_OP_FSCALE] = "fscale";
    op_names[OCERZ_OP_FSIN] = "fsin";
    op_names[OCERZ_OP_FCOS] = "fcos";
    op_names[OCERZ_OP_FSINCOS] = "fsincos";
    op_names[OCERZ_OP_FNINIT] = "fninit";
    op_names[OCERZ_OP_FNCLEX] = "fnclex";
    op_names[OCERZ_OP_FFREE] = "ffree";
    op_names[OCERZ_OP_FINCSTP] = "fincstp";
    op_names[OCERZ_OP_FDECSTP] = "fdecstp";
    op_names[OCERZ_OP_FWAIT] = "fwait";
    op_names[OCERZ_OP_FICOM] = "ficom";
    op_names[OCERZ_OP_FICOMP] = "ficomp";
    op_names[OCERZ_OP_FISTTP] = "fisttp";
    op_names[OCERZ_OP_FBLD] = "fbld";
    op_names[OCERZ_OP_FBSTP] = "fbstp";
    op_names[OCERZ_OP_FXAM] = "fxam";
    op_names[OCERZ_OP_FXTRACT] = "fxtract";
    op_names[OCERZ_OP_FYL2XP1] = "fyl2xp1";
    op_names[OCERZ_OP_FNSAVE] = "fnsave";
    op_names[OCERZ_OP_FRSTOR] = "frstor";
    op_names[OCERZ_OP_FFREEP] = "ffreep";
    op_names[OCERZ_OP_MOVUPS] = "movups";
    op_names[OCERZ_OP_MOVAPS] = "movaps";
    op_names[OCERZ_OP_MOVDQA] = "movdqa";
    op_names[OCERZ_OP_MOVDQU] = "movdqu";
    op_names[OCERZ_OP_MOVSS] = "movss";
    op_names[OCERZ_OP_MOVSDX] = "movsd";
    op_names[OCERZ_OP_MOVD] = "movd";
    op_names[OCERZ_OP_MOVQX] = "movq";
    op_names[OCERZ_OP_MOVLPS] = "movlps";
    op_names[OCERZ_OP_MOVHPS] = "movhps";
    op_names[OCERZ_OP_MOVLHPS] = "movlhps";
    op_names[OCERZ_OP_MOVHLPS] = "movhlps";
    op_names[OCERZ_OP_MOVMSKPS] = "movmskps";
    op_names[OCERZ_OP_MOVMSKPD] = "movmskpd";
    op_names[OCERZ_OP_PMOVMSKB] = "pmovmskb";
    op_names[OCERZ_OP_MOVSHDUP] = "movshdup";
    op_names[OCERZ_OP_MOVSLDUP] = "movsldup";
    op_names[OCERZ_OP_MOVDDUP] = "movddup";
    op_names[OCERZ_OP_MOVNTI] = "movnti";
    op_names[OCERZ_OP_ADDPS] = "addps";
    op_names[OCERZ_OP_ADDPD] = "addpd";
    op_names[OCERZ_OP_ADDSS] = "addss";
    op_names[OCERZ_OP_ADDSD] = "addsd";
    op_names[OCERZ_OP_HADDPS] = "haddps";
    op_names[OCERZ_OP_HADDPD] = "haddpd";
    op_names[OCERZ_OP_HSUBPS] = "hsubps";
    op_names[OCERZ_OP_HSUBPD] = "hsubpd";
    op_names[OCERZ_OP_SUBPS] = "subps";
    op_names[OCERZ_OP_SUBPD] = "subpd";
    op_names[OCERZ_OP_SUBSS] = "subss";
    op_names[OCERZ_OP_SUBSD] = "subsd";
    op_names[OCERZ_OP_MULPS] = "mulps";
    op_names[OCERZ_OP_MULPD] = "mulpd";
    op_names[OCERZ_OP_MULSS] = "mulss";
    op_names[OCERZ_OP_MULSD] = "mulsd";
    op_names[OCERZ_OP_DIVPS] = "divps";
    op_names[OCERZ_OP_DIVPD] = "divpd";
    op_names[OCERZ_OP_DIVSS] = "divss";
    op_names[OCERZ_OP_DIVSD] = "divsd";
    op_names[OCERZ_OP_MINPS] = "minps";
    op_names[OCERZ_OP_MINPD] = "minpd";
    op_names[OCERZ_OP_MINSS] = "minss";
    op_names[OCERZ_OP_MINSD] = "minsd";
    op_names[OCERZ_OP_MAXPS] = "maxps";
    op_names[OCERZ_OP_MAXPD] = "maxpd";
    op_names[OCERZ_OP_MAXSS] = "maxss";
    op_names[OCERZ_OP_MAXSD] = "maxsd";
    op_names[OCERZ_OP_SQRTPS] = "sqrtps";
    op_names[OCERZ_OP_SQRTPD] = "sqrtpd";
    op_names[OCERZ_OP_SQRTSS] = "sqrtss";
    op_names[OCERZ_OP_SQRTSD] = "sqrtsd";
    op_names[OCERZ_OP_RSQRTPS] = "rsqrtps";
    op_names[OCERZ_OP_RSQRTSS] = "rsqrtss";
    op_names[OCERZ_OP_RCPPS] = "rcpps";
    op_names[OCERZ_OP_RCPSS] = "rcpss";
    op_names[OCERZ_OP_ANDPS] = "andps";
    op_names[OCERZ_OP_ANDNPS] = "andnps";
    op_names[OCERZ_OP_ORPS] = "orps";
    op_names[OCERZ_OP_XORPS] = "xorps";
    op_names[OCERZ_OP_PAND] = "pand";
    op_names[OCERZ_OP_PANDN] = "pandn";
    op_names[OCERZ_OP_POR] = "por";
    op_names[OCERZ_OP_PXOR] = "pxor";
    op_names[OCERZ_OP_CMPPS] = "cmpps";
    op_names[OCERZ_OP_CMPPD] = "cmppd";
    op_names[OCERZ_OP_CMPSS] = "cmpss";
    op_names[OCERZ_OP_CMPSDX] = "cmpsd";
    op_names[OCERZ_OP_COMISS] = "comiss";
    op_names[OCERZ_OP_COMISD] = "comisd";
    op_names[OCERZ_OP_UCOMISS] = "ucomiss";
    op_names[OCERZ_OP_UCOMISD] = "ucomisd";
    op_names[OCERZ_OP_PCMPEQB] = "pcmpeqb";
    op_names[OCERZ_OP_PCMPEQW] = "pcmpeqw";
    op_names[OCERZ_OP_PCMPEQD] = "pcmpeqd";
    op_names[OCERZ_OP_PCMPEQQ] = "pcmpeqq";
    op_names[OCERZ_OP_PCMPGTB] = "pcmpgtb";
    op_names[OCERZ_OP_PCMPGTW] = "pcmpgtw";
    op_names[OCERZ_OP_PCMPGTD] = "pcmpgtd";
    op_names[OCERZ_OP_PCMPGTQ] = "pcmpgtq";
    op_names[OCERZ_OP_PMULDQ] = "pmuldq";
    op_names[OCERZ_OP_MPSADBW] = "mpsadbw";
    op_names[OCERZ_OP_PHMINPOSUW] = "phminposuw";
    op_names[OCERZ_OP_DPPS] = "dpps";
    op_names[OCERZ_OP_DPPD] = "dppd";
    op_names[OCERZ_OP_CRC32] = "crc32";
    op_names[OCERZ_OP_PCMPESTRM] = "pcmpestrm";
    op_names[OCERZ_OP_PCMPESTRI] = "pcmpestri";
    op_names[OCERZ_OP_PCMPISTRM] = "pcmpistrm";
    op_names[OCERZ_OP_PCMPISTRI] = "pcmpistri";
    op_names[OCERZ_OP_CVTSI2SS] = "cvtsi2ss";
    op_names[OCERZ_OP_CVTSI2SD] = "cvtsi2sd";
    op_names[OCERZ_OP_CVTSS2SI] = "cvtss2si";
    op_names[OCERZ_OP_CVTSD2SI] = "cvtsd2si";
    op_names[OCERZ_OP_CVTTSS2SI] = "cvttss2si";
    op_names[OCERZ_OP_CVTTSD2SI] = "cvttsd2si";
    op_names[OCERZ_OP_CVTSS2SD] = "cvtss2sd";
    op_names[OCERZ_OP_CVTSD2SS] = "cvtsd2ss";
    op_names[OCERZ_OP_CVTPS2PD] = "cvtps2pd";
    op_names[OCERZ_OP_CVTPD2PS] = "cvtpd2ps";
    op_names[OCERZ_OP_CVTDQ2PS] = "cvtdq2ps";
    op_names[OCERZ_OP_CVTPS2DQ] = "cvtps2dq";
    op_names[OCERZ_OP_CVTTPS2DQ] = "cvttps2dq";
    op_names[OCERZ_OP_CVTDQ2PD] = "cvtdq2pd";
    op_names[OCERZ_OP_CVTPD2DQ] = "cvtpd2dq";
    op_names[OCERZ_OP_CVTTPD2DQ] = "cvttpd2dq";
    op_names[OCERZ_OP_PADDB] = "paddb";
    op_names[OCERZ_OP_PADDW] = "paddw";
    op_names[OCERZ_OP_PADDD] = "paddd";
    op_names[OCERZ_OP_PADDQ] = "paddq";
    op_names[OCERZ_OP_PSUBB] = "psubb";
    op_names[OCERZ_OP_PSUBW] = "psubw";
    op_names[OCERZ_OP_PSUBD] = "psubd";
    op_names[OCERZ_OP_PSUBQ] = "psubq";
    op_names[OCERZ_OP_PADDSB] = "paddsb";
    op_names[OCERZ_OP_PADDSW] = "paddsw";
    op_names[OCERZ_OP_PADDUSB] = "paddusb";
    op_names[OCERZ_OP_PADDUSW] = "paddusw";
    op_names[OCERZ_OP_PSUBSB] = "psubsb";
    op_names[OCERZ_OP_PSUBSW] = "psubsw";
    op_names[OCERZ_OP_PSUBUSB] = "psubusb";
    op_names[OCERZ_OP_PSUBUSW] = "psubusw";
    op_names[OCERZ_OP_PMULLW] = "pmullw";
    op_names[OCERZ_OP_PMULLD] = "pmulld";
    op_names[OCERZ_OP_PMULHW] = "pmulhw";
    op_names[OCERZ_OP_PMULHUW] = "pmulhuw";
    op_names[OCERZ_OP_PMULUDQ] = "pmuludq";
    op_names[OCERZ_OP_PMADDWD] = "pmaddwd";
    op_names[OCERZ_OP_PAVGB] = "pavgb";
    op_names[OCERZ_OP_PAVGW] = "pavgw";
    op_names[OCERZ_OP_PMAXUB] = "pmaxub";
    op_names[OCERZ_OP_PMAXSW] = "pmaxsw";
    op_names[OCERZ_OP_PMINUB] = "pminub";
    op_names[OCERZ_OP_PMINSW] = "pminsw";
    op_names[OCERZ_OP_PMAXSB] = "pmaxsb";
    op_names[OCERZ_OP_PMAXSD] = "pmaxsd";
    op_names[OCERZ_OP_PMAXUW] = "pmaxuw";
    op_names[OCERZ_OP_PMAXUD] = "pmaxud";
    op_names[OCERZ_OP_PMINSB] = "pminsb";
    op_names[OCERZ_OP_PMINSD] = "pminsd";
    op_names[OCERZ_OP_PMINUW] = "pminuw";
    op_names[OCERZ_OP_PMINUD] = "pminud";
    op_names[OCERZ_OP_VBROADCASTSS] = "vbroadcastss";
    op_names[OCERZ_OP_VBROADCASTSD] = "vbroadcastsd";
    op_names[OCERZ_OP_VBROADCASTF128] = "vbroadcastf128";
    op_names[OCERZ_OP_VPERMILPS] = "vpermilps";
    op_names[OCERZ_OP_VPERMILPD] = "vpermilpd";
    op_names[OCERZ_OP_VTESTPS] = "vtestps";
    op_names[OCERZ_OP_VTESTPD] = "vtestpd";
    op_names[OCERZ_OP_VCVTPH2PS] = "vcvtph2ps";
    op_names[OCERZ_OP_VCVTPS2PH] = "vcvtps2ph";
    op_names[OCERZ_OP_VINSERTF128] = "vinsertf128";
    op_names[OCERZ_OP_VEXTRACTF128] = "vextractf128";
    op_names[OCERZ_OP_VPERM2F128] = "vperm2f128";
    op_names[OCERZ_OP_VZEROUPPER] = "vzeroupper";
    op_names[OCERZ_OP_VZEROALL] = "vzeroall";
    op_names[OCERZ_OP_PSADBW] = "psadbw";
    op_names[OCERZ_OP_PABSB] = "pabsb";
    op_names[OCERZ_OP_PABSW] = "pabsw";
    op_names[OCERZ_OP_PABSD] = "pabsd";
    op_names[OCERZ_OP_PACKSSWB] = "packsswb";
    op_names[OCERZ_OP_PACKSSDW] = "packssdw";
    op_names[OCERZ_OP_PACKUSWB] = "packuswb";
    op_names[OCERZ_OP_PACKUSDW] = "packusdw";
    op_names[OCERZ_OP_PUNPCKLBW] = "punpcklbw";
    op_names[OCERZ_OP_PUNPCKLWD] = "punpcklwd";
    op_names[OCERZ_OP_PUNPCKLDQ] = "punpckldq";
    op_names[OCERZ_OP_PUNPCKLQDQ] = "punpcklqdq";
    op_names[OCERZ_OP_PUNPCKHBW] = "punpckhbw";
    op_names[OCERZ_OP_PUNPCKHWD] = "punpckhwd";
    op_names[OCERZ_OP_PUNPCKHDQ] = "punpckhdq";
    op_names[OCERZ_OP_PUNPCKHQDQ] = "punpckhqdq";
    op_names[OCERZ_OP_PSHUFD] = "pshufd";
    op_names[OCERZ_OP_PSHUFLW] = "pshuflw";
    op_names[OCERZ_OP_PSHUFHW] = "pshufhw";
    op_names[OCERZ_OP_PSHUFB] = "pshufb";
    op_names[OCERZ_OP_PHADDW] = "phaddw";
    op_names[OCERZ_OP_PHADDD] = "phaddd";
    op_names[OCERZ_OP_PHADDSW] = "phaddsw";
    op_names[OCERZ_OP_PHSUBW] = "phsubw";
    op_names[OCERZ_OP_PHSUBD] = "phsubd";
    op_names[OCERZ_OP_PHSUBSW] = "phsubsw";
    op_names[OCERZ_OP_PSIGNB] = "psignb";
    op_names[OCERZ_OP_PSIGNW] = "psignw";
    op_names[OCERZ_OP_PSIGND] = "psignd";
    op_names[OCERZ_OP_PMADDUBSW] = "pmaddubsw";
    op_names[OCERZ_OP_PMULHRSW] = "pmulhrsw";
    op_names[OCERZ_OP_PALIGNR] = "palignr";
    op_names[OCERZ_OP_SHUFPS] = "shufps";
    op_names[OCERZ_OP_SHUFPD] = "shufpd";
    op_names[OCERZ_OP_UNPCKLPS] = "unpcklps";
    op_names[OCERZ_OP_UNPCKHPS] = "unpckhps";
    op_names[OCERZ_OP_UNPCKLPD] = "unpcklpd";
    op_names[OCERZ_OP_UNPCKHPD] = "unpckhpd";
    op_names[OCERZ_OP_PSLLW] = "psllw";
    op_names[OCERZ_OP_PSLLD] = "pslld";
    op_names[OCERZ_OP_PSLLQ] = "psllq";
    op_names[OCERZ_OP_PSRLW] = "psrlw";
    op_names[OCERZ_OP_PSRLD] = "psrld";
    op_names[OCERZ_OP_PSRLQ] = "psrlq";
    op_names[OCERZ_OP_PSRAW] = "psraw";
    op_names[OCERZ_OP_PSRAD] = "psrad";
    op_names[OCERZ_OP_PSLLDQ] = "pslldq";
    op_names[OCERZ_OP_PSRLDQ] = "psrldq";
    op_names[OCERZ_OP_PEXTRB] = "pextrb";
    op_names[OCERZ_OP_PEXTRW] = "pextrw";
    op_names[OCERZ_OP_PEXTRD] = "pextrd";
    op_names[OCERZ_OP_PEXTRQ] = "pextrq";
    op_names[OCERZ_OP_PINSRB] = "pinsrb";
    op_names[OCERZ_OP_PINSRW] = "pinsrw";
    op_names[OCERZ_OP_PINSRD] = "pinsrd";
    op_names[OCERZ_OP_PINSRQ] = "pinsrq";
    op_names[OCERZ_OP_EXTRACTPS] = "extractps";
    op_names[OCERZ_OP_INSERTPS] = "insertps";
    op_names[OCERZ_OP_PTEST] = "ptest";
    op_names[OCERZ_OP_PMOVZXBW] = "pmovzxbw";
    op_names[OCERZ_OP_PMOVZXBD] = "pmovzxbd";
    op_names[OCERZ_OP_PMOVZXBQ] = "pmovzxbq";
    op_names[OCERZ_OP_PMOVZXWD] = "pmovzxwd";
    op_names[OCERZ_OP_PMOVZXWQ] = "pmovzxwq";
    op_names[OCERZ_OP_PMOVZXDQ] = "pmovzxdq";
    op_names[OCERZ_OP_PMOVSXBW] = "pmovsxbw";
    op_names[OCERZ_OP_PMOVSXBD] = "pmovsxbd";
    op_names[OCERZ_OP_PMOVSXBQ] = "pmovsxbq";
    op_names[OCERZ_OP_PMOVSXWD] = "pmovsxwd";
    op_names[OCERZ_OP_PMOVSXWQ] = "pmovsxwq";
    op_names[OCERZ_OP_PMOVSXDQ] = "pmovsxdq";
    op_names[OCERZ_OP_ROUNDPS] = "roundps";
    op_names[OCERZ_OP_ROUNDPD] = "roundpd";
    op_names[OCERZ_OP_ROUNDSS] = "roundss";
    op_names[OCERZ_OP_ROUNDSD] = "roundsd";
    op_names[OCERZ_OP_PBLENDW] = "pblendw";
    op_names[OCERZ_OP_BLENDPS] = "blendps";
    op_names[OCERZ_OP_BLENDPD] = "blendpd";
    op_names[OCERZ_OP_BLENDVPS] = "blendvps";
    op_names[OCERZ_OP_BLENDVPD] = "blendvpd";
    op_names[OCERZ_OP_PBLENDVB] = "pblendvb";
    op_names[OCERZ_OP_AESENC] = "aesenc";
    op_names[OCERZ_OP_AESENCLAST] = "aesenclast";
    op_names[OCERZ_OP_AESDEC] = "aesdec";
    op_names[OCERZ_OP_AESDECLAST] = "aesdeclast";
    op_names[OCERZ_OP_AESIMC] = "aesimc";
    op_names[OCERZ_OP_AESKEYGENASSIST] = "aeskeygenassist";
    op_names[OCERZ_OP_PCLMULQDQ] = "pclmulqdq";

    op_names[OCERZ_OP_PUSHA] = "pusha";
    op_names[OCERZ_OP_POPA] = "popa";
    op_names[OCERZ_OP_PUSHSEG] = "push_sreg";
    op_names[OCERZ_OP_POPSEG] = "pop_sreg";
    op_names[OCERZ_OP_DAA] = "daa";
    op_names[OCERZ_OP_DAS] = "das";
    op_names[OCERZ_OP_AAA] = "aaa";
    op_names[OCERZ_OP_AAS] = "aas";
    op_names[OCERZ_OP_AAM] = "aam";
    op_names[OCERZ_OP_AAD] = "aad";
    op_names[OCERZ_OP_BOUND] = "bound";
    op_names[OCERZ_OP_LES] = "les";
    op_names[OCERZ_OP_LDS] = "lds";
    op_names[OCERZ_OP_INTO] = "into";
    op_names[OCERZ_OP_SALC] = "salc";
    op_names[OCERZ_OP_CVTPI2PS] = "cvtpi2ps";
    op_names[OCERZ_OP_CVTPI2PD] = "cvtpi2pd";
    op_names[OCERZ_OP_CVTPS2PI] = "cvtps2pi";
    op_names[OCERZ_OP_CVTTPS2PI] = "cvttps2pi";
    op_names[OCERZ_OP_CVTPD2PI] = "cvtpd2pi";
    op_names[OCERZ_OP_CVTTPD2PI] = "cvttpd2pi";
    op_names[OCERZ_OP_VPBROADCASTB] = "vpbroadcastb";
    op_names[OCERZ_OP_VPBROADCASTW] = "vpbroadcastw";
    op_names[OCERZ_OP_VPBROADCASTD] = "vpbroadcastd";
    op_names[OCERZ_OP_VPBROADCASTQ] = "vpbroadcastq";
    op_names[OCERZ_OP_VBROADCASTI128] = "vbroadcasti128";
    op_names[OCERZ_OP_VINSERTI128] = "vinserti128";
    op_names[OCERZ_OP_VEXTRACTI128] = "vextracti128";
    op_names[OCERZ_OP_VPERM2I128] = "vperm2i128";
    op_names[OCERZ_OP_VPBLENDD] = "vpblendd";
    op_names[OCERZ_OP_VPERMD] = "vpermd";
    op_names[OCERZ_OP_VPERMPS] = "vpermps";
    op_names[OCERZ_OP_VPERMQ] = "vpermq";
    op_names[OCERZ_OP_VPERMPD] = "vpermpd";
    op_names[OCERZ_OP_VPSLLVD] = "vpsllvd";
    op_names[OCERZ_OP_VPSLLVQ] = "vpsllvq";
    op_names[OCERZ_OP_VPSRLVD] = "vpsrlvd";
    op_names[OCERZ_OP_VPSRLVQ] = "vpsrlvq";
    op_names[OCERZ_OP_VPSRAVD] = "vpsravd";
    op_names[OCERZ_OP_VPMASKMOVD] = "vpmaskmovd";
    op_names[OCERZ_OP_VPMASKMOVQ] = "vpmaskmovq";
    op_names[OCERZ_OP_VMASKMOVPS] = "vmaskmovps";
    op_names[OCERZ_OP_VMASKMOVPD] = "vmaskmovpd";
    op_names[OCERZ_OP_VPGATHERDD] = "vpgatherdd";
    op_names[OCERZ_OP_VPGATHERDQ] = "vpgatherdq";
    op_names[OCERZ_OP_VPGATHERQD] = "vpgatherqd";
    op_names[OCERZ_OP_VPGATHERQQ] = "vpgatherqq";
    op_names[OCERZ_OP_VGATHERDPS] = "vgatherdps";
    op_names[OCERZ_OP_VGATHERDPD] = "vgatherdpd";
    op_names[OCERZ_OP_VGATHERQPS] = "vgatherqps";
    op_names[OCERZ_OP_VGATHERQPD] = "vgatherqpd";
    op_names[OCERZ_OP_ANDN] = "andn";
    op_names[OCERZ_OP_BLSR] = "blsr";
    op_names[OCERZ_OP_BLSMSK] = "blsmsk";
    op_names[OCERZ_OP_BLSI] = "blsi";
    op_names[OCERZ_OP_BZHI] = "bzhi";
    op_names[OCERZ_OP_BEXTR] = "bextr";
    op_names[OCERZ_OP_PDEP] = "pdep";
    op_names[OCERZ_OP_PEXT] = "pext";
    op_names[OCERZ_OP_MULX] = "mulx";
    op_names[OCERZ_OP_RORX] = "rorx";
    op_names[OCERZ_OP_SARX] = "sarx";
    op_names[OCERZ_OP_SHLX] = "shlx";
    op_names[OCERZ_OP_SHRX] = "shrx";
    op_names[OCERZ_OP_MOVBE] = "movbe";
    op_names[OCERZ_OP_XSAVE] = "xsave";
    op_names[OCERZ_OP_XRSTOR] = "xrstor";
    op_names[OCERZ_OP_RDRAND] = "rdrand";
    static const char *const fma_kind[10] = { "fmaddsub", "fmsubadd", "fmadd", "fmadd", "fmsub",
                                              "fmsub", "fnmadd", "fnmadd", "fnmsub", "fnmsub" };
    static const int fma_order[3] = { 132, 213, 231 };
    static char fma_names[60][16];
    for (int i = 0; i < 60; i++) {
        int k = (i >> 1) % 10;
        snprintf(fma_names[i], sizeof fma_names[i], "v%s%d%c%c", fma_kind[k], fma_order[(i >> 1) / 10],
                 (k >= 3 && (k & 1)) ? 's' : 'p', (i & 1) ? 'd' : 's');
        op_names[OCERZ_OP_VFMA_FIRST + i] = fma_names[i];
    }
}

int ocerz_decode(const uint8_t *code, size_t avail, uint64_t rip, X86Insn *out)
{
    return ocerz_decode_mode(code, avail, rip, out, 0);
}

const char *ocerz_op_name(unsigned op)
{
    init_op_names();
    if (op >= OCERZ_OP_COUNT)
        return "?";
    const char *n = op_names[op];
    return n ? n : "?";
}

static const char *gpr_name(int reg, int size, int high8)
{
    static const char *n64[16] = { "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi",
                                   "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15" };
    static const char *n32[16] = { "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi",
                                   "r8d", "r9d", "r10d", "r11d", "r12d", "r13d", "r14d", "r15d" };
    static const char *n16[16] = { "ax", "cx", "dx", "bx", "sp", "bp", "si", "di",
                                   "r8w", "r9w", "r10w", "r11w", "r12w", "r13w", "r14w", "r15w" };
    static const char *n8[16] = { "al", "cl", "dl", "bl", "spl", "bpl", "sil", "dil",
                                  "r8b", "r9b", "r10b", "r11b", "r12b", "r13b", "r14b", "r15b" };
    static const char *nh8[4] = { "ah", "ch", "dh", "bh" };
    if (reg < 0 || reg > 15)
        return "?";
    if (high8 && reg < 4)
        return nh8[reg];
    switch (size) {
    case 1: return n8[reg];
    case 2: return n16[reg];
    case 4: return n32[reg];
    default: return n64[reg];
    }
}

static void fmt_reg(char *b, size_t cap, size_t *n, const X86Operand *op)
{
    int written;
    if (op->kind == OCERZ_OPK_XMM)
        written = snprintf(b + *n, cap > *n ? cap - *n : 0, "xmm%u", op->reg);
    else if (op->kind == OCERZ_OPK_MMX)
        written = snprintf(b + *n, cap > *n ? cap - *n : 0, "mm%u", op->reg);
    else if (op->kind == OCERZ_OPK_ST)
        written = snprintf(b + *n, cap > *n ? cap - *n : 0, "st%u", op->reg);
    else
        written = snprintf(b + *n, cap > *n ? cap - *n : 0, "%s",
                           gpr_name(op->reg, op->size, op->high8));
    if (written > 0)
        *n += (size_t)written;
}

static const char *size_kw(int size)
{
    switch (size) {
    case 1: return "byte";
    case 2: return "word";
    case 4: return "dword";
    case 8: return "qword";
    case 10: return "tword";
    case 16: return "xmmword";
    default: return "";
    }
}

static void fmt_mem(char *b, size_t cap, size_t *n, const X86Insn *insn, const X86Operand *op)
{
    int written;
    const char *seg = "";
    if (insn->seg == OCERZ_SEG_FS)
        seg = "fs:";
    else if (insn->seg == OCERZ_SEG_GS)
        seg = "gs:";
    if (op->riprel) {
        written = snprintf(b + *n, cap > *n ? cap - *n : 0, "%s [0x%llx]",
                           size_kw(op->size), (unsigned long long)(uint64_t)op->disp);
        if (written > 0)
            *n += (size_t)written;
        return;
    }
    written = snprintf(b + *n, cap > *n ? cap - *n : 0, "%s %s[", size_kw(op->size), seg);
    if (written > 0)
        *n += (size_t)written;
    int aw = insn->mode32 ? insn->addrsize : 8;
    int any = 0;
    if (op->base != OCERZ_REG_NONE) {
        written = snprintf(b + *n, cap > *n ? cap - *n : 0, "%s", gpr_name(op->base, aw, 0));
        if (written > 0)
            *n += (size_t)written;
        any = 1;
    }
    if (op->index != OCERZ_REG_NONE) {
        written = snprintf(b + *n, cap > *n ? cap - *n : 0, "%s%s*%d", any ? "+" : "",
                           gpr_name(op->index, aw, 0), 1 << op->scale);
        if (written > 0)
            *n += (size_t)written;
        any = 1;
    }
    if (op->disp != 0 || !any) {
        long long d = (long long)op->disp;
        if (d < 0)
            written = snprintf(b + *n, cap > *n ? cap - *n : 0, "-0x%llx", (unsigned long long)(-d));
        else
            written = snprintf(b + *n, cap > *n ? cap - *n : 0, "%s0x%llx", any ? "+" : "",
                               (unsigned long long)d);
        if (written > 0)
            *n += (size_t)written;
    }
    written = snprintf(b + *n, cap > *n ? cap - *n : 0, "]");
    if (written > 0)
        *n += (size_t)written;
}

static void fmt_operand(char *b, size_t cap, size_t *n, const X86Insn *insn, const X86Operand *op)
{
    int written;
    switch (op->kind) {
    case OCERZ_OPK_REG:
    case OCERZ_OPK_XMM:
    case OCERZ_OPK_ST:
    case OCERZ_OPK_MMX:
        fmt_reg(b, cap, n, op);
        break;
    case OCERZ_OPK_MEM:
        fmt_mem(b, cap, n, insn, op);
        break;
    case OCERZ_OPK_IMM:
        written = snprintf(b + *n, cap > *n ? cap - *n : 0, "0x%llx",
                           (unsigned long long)op->imm);
        if (written > 0)
            *n += (size_t)written;
        break;
    default:
        break;
    }
}

void ocerz_format_insn(const X86Insn *insn, char *buf, size_t cap)
{
    if (cap == 0)
        return;
    size_t n = 0;
    int written = snprintf(buf, cap, "%s", ocerz_op_name(insn->op));
    if (written > 0)
        n += (size_t)written;
    if (insn->rep == OCERZ_REP_REP) {
        char tmp[64];
        snprintf(tmp, sizeof(tmp), "rep %s", ocerz_op_name(insn->op));
        n = (size_t)snprintf(buf, cap, "%s", tmp);
    } else if (insn->rep == OCERZ_REP_REPNE) {
        char tmp[64];
        snprintf(tmp, sizeof(tmp), "repne %s", ocerz_op_name(insn->op));
        n = (size_t)snprintf(buf, cap, "%s", tmp);
    }
    for (int i = 0; i < insn->nops; i++) {
        written = snprintf(buf + n, cap > n ? cap - n : 0, "%s", i == 0 ? " " : ", ");
        if (written > 0)
            n += (size_t)written;
        fmt_operand(buf, cap, &n, insn, &insn->ops[i]);
    }
    if (n >= cap)
        buf[cap - 1] = '\0';
}
