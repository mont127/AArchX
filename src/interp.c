/*
 * The core single-step interpreter: reference semantics for x86_64, and the
 * oracle the JIT is checked against by the differential gates. A double
 * right shift takes its overflow from the change in sign for a count of one.
 *
 * x86 makes a LOCK-prefixed access atomic at any alignment - the bus or
 * cache-line lock covers a split access - while ARM64's LSE atomics fault on a
 * misaligned address, as does clang's __atomic_*.  Wine's CRITICAL_SECTION
 * inside a packed Valve struct sits at +0x446, so every EnterCriticalSection in
 * Steam's CEF host is a `lock cmpxchg` on a dword that is 2 mod 4.  The JIT
 * sends those here, and a misaligned access takes a lock striped by address and
 * does the read-modify-write with plain unaligned copies: atomic against every
 * other misaligned access to the same location, which is the guarantee that
 * actually matters.  cmpxchg's flags follow Rosetta, the golden oracle for the
 * guest tests: flags as (dest - accumulator), and the accumulator written in
 * both cases, so the 32-bit form zero-extends rax on a match too.
 *
 * A divide fault is delivered as a real fault - rip stays at the div and the
 * guest handler sees SIGFPE with FPE_INTDIV/FPE_INTOVF, as on Darwin - and
 * stays fatal when no handler is installed.  Windows' int $0x29 (__fastfail)
 * dies here instead of being handed to the guest as a #GP: dispatching the
 * exception so Wine can raise STATUS_STACK_BUFFER_OVERRUN was tried and
 * measured worse, because the thread that fast-fails is already deep, the
 * dispatch overflows its stack, and it wedges holding ntdll's loader_section so
 * the process can never exit.
 *
 * ---- the i386 slice ----
 * The CPU is never asked "am I in 32-bit mode?" at each instruction: the
 * interpreter chooses a decode mode in exactly one place, and every far
 * transfer - JMPF, CALLF, RETF, IRET - funnels through a single helper, so the
 * mode, the selector and EIP/RIP can never disagree.  EIP is re-wrapped after
 * execution keyed on the mode the CPU is in NOW, because a far transfer that
 * just left 32-bit mode has already produced a full 64-bit rip.
 *
 * The details that bite are the ones the SDM states and that are easy to miss.
 * With (E)SP as a base or index of a POP's memory destination the effective
 * address is computed AFTER the pop adjusts (E)SP: V8's TailCallRuntime
 * trampoline moves its return address with `pop qword [rsp+0x98]`, and computed
 * with the old rsp it lands one slot low and CEntry returns into a stale heap
 * pointer.  POP ESP takes its new value from the slot, not the adjustment.  A
 * selector slot holds 16 bits and hardware ignores the rest - Wine's
 * I386_CONTEXT stores SegCs/SegSs as DWORDs that RtlCaptureContext fills with a
 * 16-bit store, so their upper halves are stack garbage by the time wow64cpu
 * pushes them for an iretq - and a zero CS or SS on the stack is a frame this
 * emulator built itself, not a mode decision, so the current selector is kept.
 * DAS's second test has no ELSE, so a CF raised by the first adjustment
 * survives when the second does not fire.  The BCD and adjust handlers leave
 * every flag the SDM calls UNDEFINED untouched.  FS and GS are the two segments
 * whose base is applied to addresses, so loading one moves the base; ES/SS/DS
 * are flat and carry no base.
 *
 * ---- diagnostics ----
 * Being the slow path makes this the right place to watch from.  OCERZ_EXCLOG
 * traps the guest's _objc_exception_throw and __cxa_throw and recovers the
 * exception name, reason and throw-site chain straight out of guest memory,
 * falling back to raw words so an unfamiliar string class is still decodable by
 * hand rather than lost.  OCERZ_REGTRAP dumps every register at chosen guest
 * addresses, prefixed by the frame-pointer return chain that got there (with
 * OCERZ_REGTRAP_DEREF for the memory behind them, because a heap address is
 * never the same twice and a watch cannot be aimed at it in a later run, and
 * OCERZ_REGTRAP_MAX to stop after that many hits, since a trap on a recursing
 * function otherwise prints until the stack runs out), OCERZ_RIPTRAP is the
 * older fixed-field form, and OCERZ_V8DUMP
 * reads V8's Ignition dispatch table and bytecode header.  These are interpreter
 * only, so they are paired with OCERZ_INTERP_LO/HI to bring chosen code here.
 */
#include <unistd.h>
#include <string.h>
#include "ocerz/interp.h"
#include "ocerz/interp_common.h"
#include "ocerz/vm.h"
#include "ocerz/syscall.h"
#include "ocerz/dyldapi.h"
#include "ocerz/dyld.h"
#include "ocerz/m32.h"
#include <stdlib.h>
#include <signal.h>

static int far_transfer(OcerzCPU *cpu, uint32_t sel, uint64_t off);

static void dump_raw_bytes(FILE *out, uint64_t rip, unsigned len)
{
    const uint8_t *p = (const uint8_t *)ocerz_g2h(rip);
    if (len == 0 || len > 15)
        len = 15;
    for (unsigned i = 0; i < len; i++)
        fprintf(out, "%02x ", p[i]);
}

int ocerz_unimpl(struct OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn, const char *why)
{
    (void)vm;
    (void)cpu;
    fprintf(stderr, "ocerz: fatal: unimplemented instruction %s at rip=%#llx (%s)\n  bytes: ",
            ocerz_op_name(insn->op), (unsigned long long)insn->rip, why ? why : "");
    dump_raw_bytes(stderr, insn->rip, insn->len);
    fprintf(stderr, "\n");
    return OCERZ_STEP_FATAL;
}

int ocerz_cftrap_on;

void ocerz_cftrap(const OcerzCPU *cpu, uint64_t src, uint64_t target, const char *kind)
{
    fprintf(stderr, "ocerz: CFTRAP %s cpu=%d src=%#llx target=%#llx "
            "rax=%#llx rcx=%#llx rdx=%#llx rsi=%#llx rdi=%#llx r10=%#llx r11=%#llx [rsp]=%#llx\n",
            kind, cpu->cpu_number, (unsigned long long)src, (unsigned long long)target,
            (unsigned long long)cpu->gpr[OCERZ_RAX], (unsigned long long)cpu->gpr[OCERZ_RCX],
            (unsigned long long)cpu->gpr[OCERZ_RDX], (unsigned long long)cpu->gpr[OCERZ_RSI],
            (unsigned long long)cpu->gpr[OCERZ_RDI], (unsigned long long)cpu->gpr[OCERZ_R10],
            (unsigned long long)cpu->gpr[OCERZ_R11],
            (unsigned long long)ocerz_ld(cpu->gpr[OCERZ_RSP], 8));
}

static int trap_fatal(const X86Insn *insn, const char *msg)
{
    fprintf(stderr, "ocerz: fatal: %s at rip=%#llx\n  bytes: ",
            msg, (unsigned long long)insn->rip);
    dump_raw_bytes(stderr, insn->rip, insn->len);
    fprintf(stderr, "\n");
    return OCERZ_STEP_FATAL;
}

static int div_trap(OcerzCPU *cpu, const X86Insn *insn, int code, const char *msg)
{
    uint64_t next = cpu->rip;
    cpu->rip = insn->rip;
    if (ocerz_signal_deliver(cpu, OCERZ_SIGFPE, insn->rip, code, 0))
        return OCERZ_STEP_REDIRECT;
    cpu->rip = next;
    return trap_fatal(insn, msg);
}

static uint64_t lea_addr(const OcerzCPU *cpu, const X86Insn *insn, const X86Operand *op)
{
    uint64_t a = (uint64_t)op->disp;
    if (op->riprel)
        return a;
    if (op->base != OCERZ_REG_NONE)
        a += cpu->gpr[op->base];
    if (op->index != OCERZ_REG_NONE)
        a += cpu->gpr[op->index] << op->scale;
    if (insn->addrsize == 4)
        a = (uint32_t)a;
    else if (insn->addrsize == 2)
        a = (uint16_t)a;
    return a;
}

static uint64_t read_acc(const OcerzCPU *cpu, int size)
{
    return ocerz_read_gpr(cpu, OCERZ_RAX, size, 0);
}

static void write_acc(OcerzCPU *cpu, int size, uint64_t v)
{
    ocerz_write_gpr(cpu, OCERZ_RAX, size, 0, v);
}

static uint32_t g_unal_lock[256];

static inline uint32_t *unal_lock_for(uint64_t gaddr)
{
    return &g_unal_lock[(gaddr >> 3) & 255];
}
static inline void unal_lock(uint32_t *l)
{
    while (__atomic_exchange_n(l, 1u, __ATOMIC_ACQUIRE))
        while (__atomic_load_n(l, __ATOMIC_RELAXED)) __builtin_arm_yield();
}
static inline void unal_unlock(uint32_t *l) { __atomic_store_n(l, 0u, __ATOMIC_RELEASE); }
static inline int unal_misaligned(uint64_t gaddr, int size) { return (gaddr & (uint64_t)(size - 1)) != 0; }
static inline uint64_t unal_load(const void *p, int size)
{
    uint64_t v = 0;
    memcpy(&v, p, (size_t)size);
    return v;
}
static inline void unal_store(void *p, int size, uint64_t v)
{
    memcpy(p, &v, (size_t)size);
}

static uint64_t ocerz_atomic_xchg(uint64_t gaddr, int size, uint64_t v)
{
    void *p = ocerz_g2h(gaddr);
    uint64_t old;
    if (unal_misaligned(gaddr, size)) {
        uint32_t *l = unal_lock_for(gaddr);
        unal_lock(l);
        old = unal_load(p, size);
        unal_store(p, size, v);
        unal_unlock(l);
    } else switch (size) {
    case 1: { uint8_t  x = (uint8_t)v;  old = __atomic_exchange_n((uint8_t  *)p, x, __ATOMIC_SEQ_CST); break; }
    case 2: { uint16_t x = (uint16_t)v; old = __atomic_exchange_n((uint16_t *)p, x, __ATOMIC_SEQ_CST); break; }
    case 4: { uint32_t x = (uint32_t)v; old = __atomic_exchange_n((uint32_t *)p, x, __ATOMIC_SEQ_CST); break; }
    default:{ uint64_t x = v;           old = __atomic_exchange_n((uint64_t *)p, x, __ATOMIC_SEQ_CST); break; }
    }
    if (ocerz_watch_addr && gaddr < ocerz_watch_addr + ocerz_watch_len &&
        gaddr + (uint64_t)size > ocerz_watch_addr)
        ocerz_watch_hit(gaddr, size, v, 0);
    return old;
}

static uint64_t ocerz_atomic_fetch_add(uint64_t gaddr, int size, uint64_t v)
{
    void *p = ocerz_g2h(gaddr);
    uint64_t old;
    if (unal_misaligned(gaddr, size)) {
        uint32_t *l = unal_lock_for(gaddr);
        unal_lock(l);
        old = unal_load(p, size);
        unal_store(p, size, ocerz_trunc(old + v, size));
        unal_unlock(l);
    } else switch (size) {
    case 1: old = __atomic_fetch_add((uint8_t  *)p, (uint8_t)v,  __ATOMIC_SEQ_CST); break;
    case 2: old = __atomic_fetch_add((uint16_t *)p, (uint16_t)v, __ATOMIC_SEQ_CST); break;
    case 4: old = __atomic_fetch_add((uint32_t *)p, (uint32_t)v, __ATOMIC_SEQ_CST); break;
    default:old = __atomic_fetch_add((uint64_t *)p, v,           __ATOMIC_SEQ_CST); break;
    }
    if (ocerz_watch_addr && gaddr < ocerz_watch_addr + ocerz_watch_len &&
        gaddr + (uint64_t)size > ocerz_watch_addr)
        ocerz_watch_hit(gaddr, size, ocerz_trunc(old + v, size), 0);
    return old;
}

static int ocerz_atomic_cmpxchg(uint64_t gaddr, int size, uint64_t *expected, uint64_t desired)
{
    void *p = ocerz_g2h(gaddr);
    int ok;
    if (unal_misaligned(gaddr, size)) {
        uint32_t *l = unal_lock_for(gaddr);
        unal_lock(l);
        uint64_t cur = unal_load(p, size);
        ok = cur == ocerz_trunc(*expected, size);
        if (ok) unal_store(p, size, desired);
        unal_unlock(l);
        *expected = cur;
    } else switch (size) {
    case 1: { uint8_t  e = (uint8_t)*expected;  ok = __atomic_compare_exchange_n((uint8_t  *)p, &e, (uint8_t)desired,  0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST); *expected = e; break; }
    case 2: { uint16_t e = (uint16_t)*expected; ok = __atomic_compare_exchange_n((uint16_t *)p, &e, (uint16_t)desired, 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST); *expected = e; break; }
    case 4: { uint32_t e = (uint32_t)*expected; ok = __atomic_compare_exchange_n((uint32_t *)p, &e, (uint32_t)desired, 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST); *expected = e; break; }
    default:{ uint64_t e = *expected;           ok = __atomic_compare_exchange_n((uint64_t *)p, &e, desired,           0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST); *expected = e; break; }
    }
    if (ocerz_watch_addr && gaddr < ocerz_watch_addr + ocerz_watch_len &&
        gaddr + (uint64_t)size > ocerz_watch_addr)
        ocerz_watch_hit(gaddr, size, desired, ok ? 0xCA5 : 0xFA11);
    return ok;
}

static uint64_t ocerz_atomic_load(uint64_t gaddr, int size)
{
    void *p = ocerz_g2h(gaddr);
    if (unal_misaligned(gaddr, size)) {
        uint32_t *l = unal_lock_for(gaddr);
        unal_lock(l);
        uint64_t v = unal_load(p, size);
        unal_unlock(l);
        return v;
    }
    switch (size) {
    case 1:  return __atomic_load_n((uint8_t  *)p, __ATOMIC_SEQ_CST);
    case 2:  return __atomic_load_n((uint16_t *)p, __ATOMIC_SEQ_CST);
    case 4:  return __atomic_load_n((uint32_t *)p, __ATOMIC_SEQ_CST);
    default: return __atomic_load_n((uint64_t *)p, __ATOMIC_SEQ_CST);
    }
}

static int op_arith(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    int size = insn->ops[0].size;
    (void)vm;
    if (insn->lock && insn->ops[0].kind == OCERZ_OPK_MEM) {
        uint64_t addr = ocerz_ea(cpu, insn, &insn->ops[0]);
        uint64_t b = ocerz_read_op(cpu, insn, &insn->ops[1]);

        int cin = (cpu->rflags & OCERZ_CF) ? 1 : 0;
        for (;;) {
            uint64_t a = ocerz_atomic_load(addr, size);
            uint64_t res;
            switch (insn->op) {
            case OCERZ_OP_ADD: res = a + b; ocerz_flags_add(cpu, size, a, b, 0, res); break;
            case OCERZ_OP_ADC: res = a + b + (uint64_t)cin; ocerz_flags_add(cpu, size, a, b, cin, res); break;
            case OCERZ_OP_SUB: res = a - b; ocerz_flags_sub(cpu, size, a, b, 0, res); break;
            case OCERZ_OP_SBB: res = a - b - (uint64_t)cin; ocerz_flags_sub(cpu, size, a, b, cin, res); break;
            case OCERZ_OP_AND: res = a & b; ocerz_flags_logic(cpu, size, res); break;
            case OCERZ_OP_OR:  res = a | b; ocerz_flags_logic(cpu, size, res); break;
            case OCERZ_OP_XOR: res = a ^ b; ocerz_flags_logic(cpu, size, res); break;
            default: return ocerz_unimpl(vm, cpu, insn, "locked-arith");
            }
            uint64_t seen = a;
            if (ocerz_atomic_cmpxchg(addr, size, &seen, res))
                break;
        }
        return OCERZ_STEP_OK;
    }
    uint64_t a = ocerz_read_op(cpu, insn, &insn->ops[0]);
    uint64_t b = ocerz_read_op(cpu, insn, &insn->ops[1]);
    int cin = (cpu->rflags & OCERZ_CF) ? 1 : 0;
    uint64_t res;
    switch (insn->op) {
    case OCERZ_OP_ADD:
        res = a + b;
        ocerz_flags_add(cpu, size, a, b, 0, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_ADC:
        res = a + b + (uint64_t)cin;
        ocerz_flags_add(cpu, size, a, b, cin, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_SUB:
        res = a - b;
        ocerz_flags_sub(cpu, size, a, b, 0, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_SBB:
        res = a - b - (uint64_t)cin;
        ocerz_flags_sub(cpu, size, a, b, cin, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_AND:
        res = a & b;
        ocerz_flags_logic(cpu, size, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_OR:
        res = a | b;
        ocerz_flags_logic(cpu, size, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_XOR:
        res = a ^ b;
        ocerz_flags_logic(cpu, size, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_CMP:
        res = a - b;
        ocerz_flags_sub(cpu, size, a, b, 0, res);
        break;
    case OCERZ_OP_TEST:
        res = a & b;
        ocerz_flags_logic(cpu, size, res);
        break;
    default:
        return ocerz_unimpl(vm, cpu, insn, "arith");
    }
    return OCERZ_STEP_OK;
}

static int op_incdecnegnot(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    int size = insn->ops[0].size;
    (void)vm;
    if (insn->lock && insn->ops[0].kind == OCERZ_OPK_MEM) {
        uint64_t addr = ocerz_ea(cpu, insn, &insn->ops[0]);
        for (;;) {
            uint64_t a = ocerz_atomic_load(addr, size);
            uint64_t res;
            switch (insn->op) {
            case OCERZ_OP_INC: res = a + 1; ocerz_flags_inc(cpu, size, res); break;
            case OCERZ_OP_DEC: res = a - 1; ocerz_flags_dec(cpu, size, res); break;
            case OCERZ_OP_NEG: res = (uint64_t)0 - a; ocerz_flags_sub(cpu, size, 0, a, 0, res); break;
            case OCERZ_OP_NOT: res = ~a; break;
            default: return ocerz_unimpl(vm, cpu, insn, "locked-incdec");
            }
            uint64_t seen = a;
            if (ocerz_atomic_cmpxchg(addr, size, &seen, res))
                break;
        }
        return OCERZ_STEP_OK;
    }
    uint64_t a = ocerz_read_op(cpu, insn, &insn->ops[0]);
    uint64_t res;
    switch (insn->op) {
    case OCERZ_OP_INC:
        res = a + 1;
        ocerz_flags_inc(cpu, size, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_DEC:
        res = a - 1;
        ocerz_flags_dec(cpu, size, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_NEG:
        res = (uint64_t)0 - a;
        ocerz_flags_sub(cpu, size, 0, a, 0, res);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    case OCERZ_OP_NOT:
        res = ~a;
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        break;
    default:
        return ocerz_unimpl(vm, cpu, insn, "incdec");
    }
    return OCERZ_STEP_OK;
}

static int op_mul(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    int size = insn->ops[0].size;
    (void)vm;
    if (insn->op == OCERZ_OP_MUL) {
        uint64_t src = ocerz_read_op(cpu, insn, &insn->ops[0]);
        uint64_t acc = read_acc(cpu, size);
        if (size == 8) {
            __uint128_t p = (__uint128_t)acc * (__uint128_t)src;
            uint64_t lo = (uint64_t)p;
            uint64_t hi = (uint64_t)(p >> 64);
            cpu->gpr[OCERZ_RAX] = lo;
            cpu->gpr[OCERZ_RDX] = hi;
            ocerz_flags_mul(cpu, size, lo, hi);
        } else {
            uint64_t p = ocerz_trunc(acc, size) * ocerz_trunc(src, size);
            uint64_t lo = ocerz_trunc(p, size);
            uint64_t hi = ocerz_trunc(p >> (size * 8), size);
            if (size == 1) {
                ocerz_write_gpr(cpu, OCERZ_RAX, 2, 0, p & 0xffff);
            } else {
                write_acc(cpu, size, lo);
                ocerz_write_gpr(cpu, OCERZ_RDX, size, 0, hi);
            }
            ocerz_flags_mul(cpu, size, lo, hi);
        }
        return OCERZ_STEP_OK;
    }

    if (insn->nops == 1) {
        int64_t src = ocerz_sext(ocerz_read_op(cpu, insn, &insn->ops[0]), size);
        int64_t acc = ocerz_sext(read_acc(cpu, size), size);
        if (size == 8) {
            __int128_t p = (__int128_t)acc * (__int128_t)src;
            uint64_t lo = (uint64_t)p;
            uint64_t hi = (uint64_t)(p >> 64);
            cpu->gpr[OCERZ_RAX] = lo;
            cpu->gpr[OCERZ_RDX] = hi;
            ocerz_flags_imul(cpu, size, lo, hi);
        } else {
            int64_t p = acc * src;
            uint64_t lo = ocerz_trunc((uint64_t)p, size);
            uint64_t hi = ocerz_trunc((uint64_t)p >> (size * 8), size);
            if (size == 1) {
                ocerz_write_gpr(cpu, OCERZ_RAX, 2, 0, (uint64_t)p & 0xffff);
            } else {
                write_acc(cpu, size, lo);
                ocerz_write_gpr(cpu, OCERZ_RDX, size, 0, hi);
            }
            ocerz_flags_imul(cpu, size, lo, hi);
        }
        return OCERZ_STEP_OK;
    }

    int64_t a, b;
    if (insn->nops == 3) {
        a = ocerz_sext(ocerz_read_op(cpu, insn, &insn->ops[1]), insn->ops[1].size);
        b = ocerz_sext(ocerz_read_op(cpu, insn, &insn->ops[2]), insn->ops[2].size);
    } else {
        a = ocerz_sext(ocerz_read_op(cpu, insn, &insn->ops[0]), size);
        b = ocerz_sext(ocerz_read_op(cpu, insn, &insn->ops[1]), size);
    }
    if (size == 8) {
        __int128_t p = (__int128_t)a * (__int128_t)b;
        uint64_t lo = (uint64_t)p;
        uint64_t hi = (uint64_t)(p >> 64);
        ocerz_flags_imul(cpu, size, lo, hi);
        ocerz_write_op(cpu, insn, &insn->ops[0], lo);
    } else {
        int64_t p = a * b;
        uint64_t lo = ocerz_trunc((uint64_t)p, size);
        uint64_t hi = ocerz_trunc((uint64_t)p >> (size * 8), size);
        ocerz_flags_imul(cpu, size, lo, hi);
        ocerz_write_op(cpu, insn, &insn->ops[0], lo);
    }
    return OCERZ_STEP_OK;
}

static int op_div(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    int size = insn->ops[0].size;
    uint64_t divisor = ocerz_read_op(cpu, insn, &insn->ops[0]);
    (void)vm;
    if (ocerz_trunc(divisor, size) == 0)
        return div_trap(cpu, insn, OCERZ_FPE_INTDIV, "integer divide by zero");

    if (insn->op == OCERZ_OP_DIV) {
        if (size == 1) {
            uint64_t num = ocerz_read_gpr(cpu, OCERZ_RAX, 2, 0);
            uint64_t d = divisor & 0xff;
            uint64_t q = num / d;
            uint64_t r = num % d;
            if (q > 0xff)
                return div_trap(cpu, insn, OCERZ_FPE_INTDIV, "divide quotient overflow");
            ocerz_write_gpr(cpu, OCERZ_RAX, 1, 0, q);
            ocerz_write_gpr(cpu, OCERZ_RAX, 1, 1, r);
        } else if (size == 8) {
            __uint128_t num = ((__uint128_t)cpu->gpr[OCERZ_RDX] << 64) | cpu->gpr[OCERZ_RAX];
            __uint128_t d = divisor;
            __uint128_t q = num / d;
            __uint128_t r = num % d;
            if (q > (__uint128_t)~(uint64_t)0)
                return div_trap(cpu, insn, OCERZ_FPE_INTDIV, "divide quotient overflow");
            cpu->gpr[OCERZ_RAX] = (uint64_t)q;
            cpu->gpr[OCERZ_RDX] = (uint64_t)r;
        } else {
            uint64_t lo = read_acc(cpu, size);
            uint64_t hi = ocerz_read_gpr(cpu, OCERZ_RDX, size, 0);
            uint64_t num = (hi << (size * 8)) | lo;
            uint64_t d = ocerz_trunc(divisor, size);
            uint64_t q = num / d;
            uint64_t r = num % d;
            if (q > ocerz_mask(size))
                return div_trap(cpu, insn, OCERZ_FPE_INTDIV, "divide quotient overflow");
            write_acc(cpu, size, q);
            ocerz_write_gpr(cpu, OCERZ_RDX, size, 0, r);
        }
        return OCERZ_STEP_OK;
    }

    if (size == 1) {
        int64_t num = ocerz_sext(ocerz_read_gpr(cpu, OCERZ_RAX, 2, 0), 2);
        int64_t d = ocerz_sext(divisor, 1);
        int64_t q = num / d;
        int64_t r = num % d;
        if (q < -128 || q > 127)
            return div_trap(cpu, insn, OCERZ_FPE_INTDIV, "divide quotient overflow");
        ocerz_write_gpr(cpu, OCERZ_RAX, 1, 0, (uint64_t)q);
        ocerz_write_gpr(cpu, OCERZ_RAX, 1, 1, (uint64_t)r);
    } else if (size == 8) {
        __int128_t num = ((__int128_t)(int64_t)cpu->gpr[OCERZ_RDX] << 64) | cpu->gpr[OCERZ_RAX];
        __int128_t d = (int64_t)divisor;
        __int128_t q = num / d;
        __int128_t r = num % d;
        if (q < -(__int128_t)1 - (__int128_t)((__uint128_t)~(uint64_t)0 >> 1) || q > (__int128_t)((__uint128_t)~(uint64_t)0 >> 1))
            return div_trap(cpu, insn, OCERZ_FPE_INTDIV, "divide quotient overflow");
        cpu->gpr[OCERZ_RAX] = (uint64_t)q;
        cpu->gpr[OCERZ_RDX] = (uint64_t)r;
    } else {
        uint64_t lo = read_acc(cpu, size);
        uint64_t hi = ocerz_read_gpr(cpu, OCERZ_RDX, size, 0);
        int64_t num = ocerz_sext((hi << (size * 8)) | lo, size * 2);
        int64_t d = ocerz_sext(divisor, size);
        int64_t q = num / d;
        int64_t r = num % d;
        int64_t qmin = -(int64_t)1 - (int64_t)(ocerz_mask(size) >> 1);
        int64_t qmax = (int64_t)(ocerz_mask(size) >> 1);
        if (q < qmin || q > qmax)
            return div_trap(cpu, insn, OCERZ_FPE_INTDIV, "divide quotient overflow");
        write_acc(cpu, size, (uint64_t)q);
        ocerz_write_gpr(cpu, OCERZ_RDX, size, 0, (uint64_t)r);
    }
    return OCERZ_STEP_OK;
}

/*
 * A 32-bit shift or rotate whose count masks to 0 changes no flag, but it
 * still writes its register, and a 32-bit write clears the upper half; x86
 * hardware and Rosetta both do.  Code goes on to use the whole register: a
 * bit buffer shifted by a count that happens to be 0 kept its stale upper
 * half here.
 */
static void zero_count_write(OcerzCPU *cpu, const X86Insn *insn, uint64_t val)
{
    if (insn->ops[0].size == 4 && insn->ops[0].kind == OCERZ_OPK_REG && !insn->mode32)
        ocerz_write_op(cpu, insn, &insn->ops[0], ocerz_trunc(val, 4));
}

static int op_shift(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    int size = insn->ops[0].size;
    int bits = size * 8;
    unsigned mask = (size == 8) ? 63u : 31u;
    uint64_t val = ocerz_read_op(cpu, insn, &insn->ops[0]);
    unsigned cnt = (unsigned)(ocerz_read_op(cpu, insn, &insn->ops[1]) & mask);
    uint64_t res;
    (void)vm;
    if (cnt == 0) {
        zero_count_write(cpu, insn, val);
        return OCERZ_STEP_OK;
    }
    switch (insn->op) {
    case OCERZ_OP_SHL:
        res = ocerz_trunc(val << cnt, size);
        ocerz_flags_shl(cpu, size, val, cnt, res);
        break;
    case OCERZ_OP_SHR:
        res = ocerz_trunc(val, size) >> cnt;
        ocerz_flags_shr(cpu, size, val, cnt, res);
        break;
    case OCERZ_OP_SAR:
        res = ocerz_trunc((uint64_t)(ocerz_sext(val, size) >> cnt), size);
        ocerz_flags_sar(cpu, size, val, cnt, res);
        break;
    default:
        return ocerz_unimpl(vm, cpu, insn, "shift");
    }
    (void)bits;
    ocerz_write_op(cpu, insn, &insn->ops[0], res);
    return OCERZ_STEP_OK;
}

static int op_rotate(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    int size = insn->ops[0].size;
    int bits = size * 8;
    unsigned mask = (size == 8) ? 63u : 31u;
    uint64_t val = ocerz_trunc(ocerz_read_op(cpu, insn, &insn->ops[0]), size);
    unsigned masked = (unsigned)(ocerz_read_op(cpu, insn, &insn->ops[1]) & mask);
    int cin = (cpu->rflags & OCERZ_CF) ? 1 : 0;
    (void)vm;

    if (insn->op == OCERZ_OP_ROL || insn->op == OCERZ_OP_ROR) {
        unsigned rc = masked % (unsigned)bits;
        if (masked == 0) {
            zero_count_write(cpu, insn, val);
            return OCERZ_STEP_OK;
        }
        uint64_t res;
        if (rc == 0)
            res = val;
        else if (insn->op == OCERZ_OP_ROL)
            res = ocerz_trunc((val << rc) | (val >> (bits - rc)), size);
        else
            res = ocerz_trunc((val >> rc) | (val << (bits - rc)), size);
        /* OF is architecturally undefined past a count of 1; x86 hardware and Rosetta
           give the count-1 formula for every count, so that is what is set. */
        int cf, of;
        if (insn->op == OCERZ_OP_ROL)
            cf = (int)(res & 1);
        else
            cf = ocerz_msb(res, size);
        if (insn->op == OCERZ_OP_ROL)
            of = cf ^ ocerz_msb(res, size);
        else
            of = ocerz_msb(res, size) ^ (int)((res >> (bits - 2)) & 1);
        ocerz_flag_assign(cpu, OCERZ_CF, cf);
        ocerz_flag_assign(cpu, OCERZ_OF, of);
        ocerz_write_op(cpu, insn, &insn->ops[0], res);
        return OCERZ_STEP_OK;
    }

    if (masked == 0) {
        zero_count_write(cpu, insn, val);
        return OCERZ_STEP_OK;
    }
    uint64_t res = val;
    int carry = cin;
    for (unsigned i = 0; i < masked; i++) {
        if (insn->op == OCERZ_OP_RCL) {
            int top = ocerz_msb(res, size);
            res = ocerz_trunc((res << 1) | (uint64_t)carry, size);
            carry = top;
        } else {
            int bot = (int)(res & 1);
            res = ocerz_trunc((res >> 1) | ((uint64_t)carry << (bits - 1)), size);
            carry = bot;
        }
    }
    int of = 0;
    if (masked == 1) {
        if (insn->op == OCERZ_OP_RCL)
            of = carry ^ ocerz_msb(res, size);
        else
            of = ocerz_msb(res, size) ^ (int)((res >> (bits - 2)) & 1);
    }
    ocerz_flag_assign(cpu, OCERZ_CF, carry);
    if (masked == 1)
        ocerz_flag_assign(cpu, OCERZ_OF, of);
    ocerz_write_op(cpu, insn, &insn->ops[0], res);
    return OCERZ_STEP_OK;
}

static int op_shiftd(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    int size = insn->ops[0].size;
    int bits = size * 8;
    unsigned mask = (size == 8) ? 63u : 31u;
    uint64_t dst = ocerz_trunc(ocerz_read_op(cpu, insn, &insn->ops[0]), size);
    uint64_t src = ocerz_trunc(ocerz_read_op(cpu, insn, &insn->ops[1]), size);
    unsigned cnt = (unsigned)(ocerz_read_op(cpu, insn, &insn->ops[2]) & mask);
    (void)vm;
    if (cnt == 0)
        return OCERZ_STEP_OK;
    uint64_t res;
    if (insn->op == OCERZ_OP_SHLD) {
        __uint128_t big = ((__uint128_t)dst << bits) | src;
        big <<= cnt;
        res = ocerz_trunc((uint64_t)(big >> bits), size);
        ocerz_flags_shl(cpu, size, dst, cnt, res);
    } else {
        __uint128_t big = ((__uint128_t)src << bits) | dst;
        big >>= cnt;
        res = ocerz_trunc((uint64_t)big, size);
        ocerz_flags_shrd(cpu, size, dst, cnt, res);
    }
    ocerz_write_op(cpu, insn, &insn->ops[0], res);
    return OCERZ_STEP_OK;
}

static int op_mov_family(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    (void)vm;
    switch (insn->op) {
    case OCERZ_OP_MOV: {
        uint64_t v = ocerz_read_op(cpu, insn, &insn->ops[1]);
        ocerz_write_op(cpu, insn, &insn->ops[0], v);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_MOVZX: {
        uint64_t v = ocerz_trunc(ocerz_read_op(cpu, insn, &insn->ops[1]), insn->ops[1].size);
        ocerz_write_op(cpu, insn, &insn->ops[0], v);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_MOVSX:
    case OCERZ_OP_MOVSXD: {
        uint64_t v = (uint64_t)ocerz_sext(ocerz_read_op(cpu, insn, &insn->ops[1]), insn->ops[1].size);
        ocerz_write_op(cpu, insn, &insn->ops[0], v);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_LEA: {
        uint64_t a = lea_addr(cpu, insn, &insn->ops[1]);
        ocerz_write_op(cpu, insn, &insn->ops[0], a);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_XCHG: {
        if (insn->ops[0].kind == OCERZ_OPK_MEM) {
            uint64_t b = ocerz_read_op(cpu, insn, &insn->ops[1]);
            uint64_t addr = ocerz_ea(cpu, insn, &insn->ops[0]);
            uint64_t a = ocerz_atomic_xchg(addr, insn->ops[0].size, b);
            ocerz_write_op(cpu, insn, &insn->ops[1], a);
            return OCERZ_STEP_OK;
        }
        if (insn->ops[1].kind == OCERZ_OPK_MEM) {
            uint64_t a = ocerz_read_op(cpu, insn, &insn->ops[0]);
            uint64_t addr = ocerz_ea(cpu, insn, &insn->ops[1]);
            uint64_t b = ocerz_atomic_xchg(addr, insn->ops[1].size, a);
            ocerz_write_op(cpu, insn, &insn->ops[0], b);
            return OCERZ_STEP_OK;
        }
        uint64_t a = ocerz_read_op(cpu, insn, &insn->ops[0]);
        uint64_t b = ocerz_read_op(cpu, insn, &insn->ops[1]);
        ocerz_write_op(cpu, insn, &insn->ops[0], b);
        ocerz_write_op(cpu, insn, &insn->ops[1], a);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_BSWAP: {
        int size = insn->ops[0].size;
        uint64_t v = ocerz_read_op(cpu, insn, &insn->ops[0]);
        uint64_t r = (size == 8) ? __builtin_bswap64(v) : __builtin_bswap32((uint32_t)v);
        ocerz_write_op(cpu, insn, &insn->ops[0], r);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_CMOVCC: {
        uint64_t src = ocerz_read_op(cpu, insn, &insn->ops[1]);
        int take = ocerz_cc_eval(cpu, insn->cc);
        uint64_t dst = ocerz_read_op(cpu, insn, &insn->ops[0]);
        ocerz_write_op(cpu, insn, &insn->ops[0], take ? src : dst);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_SETCC: {
        int take = ocerz_cc_eval(cpu, insn->cc);
        ocerz_write_op(cpu, insn, &insn->ops[0], take ? 1u : 0u);
        return OCERZ_STEP_OK;
    }
    default:
        return ocerz_unimpl(vm, cpu, insn, "mov-family");
    }
}

static int op_stack(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    (void)vm;
    switch (insn->op) {
    case OCERZ_OP_PUSH: {
        int size = insn->opsize;
        uint64_t v = ocerz_read_op(cpu, insn, &insn->ops[0]);
        ocerz_push_mode(cpu, size, v, insn->mode32);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_POP: {

        int size = insn->opsize;
        uint64_t v = ocerz_ld(cpu->gpr[OCERZ_RSP], size);
        const X86Operand *d = &insn->ops[0];
        if (d->kind == OCERZ_OPK_MEM && (d->base == OCERZ_RSP || d->index == OCERZ_RSP)) {
            uint64_t old = cpu->gpr[OCERZ_RSP];
            uint64_t bumped = ocerz_stack_wrap(old + (uint64_t)size, insn->mode32);
            cpu->gpr[OCERZ_RSP] = bumped;
            uint64_t ea = ocerz_ea(cpu, insn, d);
            cpu->gpr[OCERZ_RSP] = old;
            ocerz_st(ea, size, v);
            cpu->gpr[OCERZ_RSP] = bumped;
            return OCERZ_STEP_OK;
        }
        ocerz_write_op(cpu, insn, d, v);
        if (!(insn->ops[0].kind == OCERZ_OPK_REG && insn->ops[0].reg == OCERZ_RSP))
            cpu->gpr[OCERZ_RSP] = ocerz_stack_wrap(cpu->gpr[OCERZ_RSP] + (uint64_t)size,
                                                   insn->mode32);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_PUSHF:
        ocerz_push_mode(cpu, insn->opsize ? insn->opsize : 8, cpu->rflags, insn->mode32);
        return OCERZ_STEP_OK;
    case OCERZ_OP_POPF: {
        uint64_t v = ocerz_pop_mode(cpu, insn->opsize ? insn->opsize : 8, insn->mode32);
        uint64_t writable = OCERZ_CF | OCERZ_PF | OCERZ_AF | OCERZ_ZF | OCERZ_SF |
                            OCERZ_TF | OCERZ_DF | OCERZ_OF | ((uint64_t)1 << 18) | ((uint64_t)1 << 21);
        cpu->rflags = (v & writable) | OCERZ_FLAG_FIXED1 | OCERZ_IF;
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_LAHF: {
        uint64_t ah = (cpu->rflags & (OCERZ_CF | OCERZ_PF | OCERZ_AF | OCERZ_ZF | OCERZ_SF))
                      | OCERZ_FLAG_FIXED1;
        ocerz_write_gpr(cpu, OCERZ_RAX, 1, 1, ah);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_SAHF: {
        uint64_t ah = ocerz_read_gpr(cpu, OCERZ_RAX, 1, 1);
        uint64_t m = OCERZ_CF | OCERZ_PF | OCERZ_AF | OCERZ_ZF | OCERZ_SF;
        cpu->rflags = (cpu->rflags & ~m) | (ah & m);
        return OCERZ_STEP_OK;
    }
    /* rsp and rbp move only once every slot is written, so a fault leaves the instruction to run again whole */
    case OCERZ_OP_ENTER: {
        int m32 = insn->mode32, size = insn->opsize;
        unsigned level = (unsigned)insn->ops[1].imm;
        uint64_t sp = ocerz_stack_wrap(cpu->gpr[OCERZ_RSP] - (uint64_t)size, m32);
        uint64_t bp = m32 ? (uint32_t)cpu->gpr[OCERZ_RBP] : cpu->gpr[OCERZ_RBP];
        ocerz_st(sp, size, bp);
        uint64_t frame = sp;
        for (unsigned i = 1; i <= level; i++) {
            bp = ocerz_stack_wrap(bp - (uint64_t)size, m32);
            uint64_t v = i < level ? ocerz_ld(bp, size) : frame;
            sp = ocerz_stack_wrap(sp - (uint64_t)size, m32);
            ocerz_st(sp, size, v);
        }
        cpu->gpr[OCERZ_RBP] = frame;
        cpu->gpr[OCERZ_RSP] = ocerz_stack_wrap(sp - (uint64_t)insn->ops[0].imm, m32);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_LEAVE: {
        int m32 = insn->mode32;
        int size = insn->opsize ? insn->opsize : 8;
        uint64_t bp = m32 ? (uint32_t)cpu->gpr[OCERZ_RBP] : cpu->gpr[OCERZ_RBP];
        uint64_t v = ocerz_ld(bp, size);
        cpu->gpr[OCERZ_RSP] = ocerz_stack_wrap(bp + (uint64_t)size, m32);
        ocerz_write_gpr(cpu, OCERZ_RBP, size, 0, v);
        return OCERZ_STEP_OK;
    }
    default:
        return ocerz_unimpl(vm, cpu, insn, "stack");
    }
}

static int op_cbw_cwd(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    (void)vm;
    if (insn->op == OCERZ_OP_CBW) {
        if (insn->opsize == 2) {
            int64_t v = ocerz_sext(ocerz_read_gpr(cpu, OCERZ_RAX, 1, 0), 1);
            ocerz_write_gpr(cpu, OCERZ_RAX, 2, 0, (uint64_t)v);
        } else if (insn->opsize == 4) {
            int64_t v = ocerz_sext(ocerz_read_gpr(cpu, OCERZ_RAX, 2, 0), 2);
            ocerz_write_gpr(cpu, OCERZ_RAX, 4, 0, (uint64_t)v);
        } else {
            int64_t v = ocerz_sext(ocerz_read_gpr(cpu, OCERZ_RAX, 4, 0), 4);
            cpu->gpr[OCERZ_RAX] = (uint64_t)v;
        }
        return OCERZ_STEP_OK;
    }
    if (insn->opsize == 2) {
        int v = ocerz_msb(ocerz_read_gpr(cpu, OCERZ_RAX, 2, 0), 2);
        ocerz_write_gpr(cpu, OCERZ_RDX, 2, 0, v ? 0xffff : 0);
    } else if (insn->opsize == 4) {
        int v = ocerz_msb(ocerz_read_gpr(cpu, OCERZ_RAX, 4, 0), 4);
        ocerz_write_gpr(cpu, OCERZ_RDX, 4, 0, v ? 0xffffffffu : 0);
    } else {
        int v = ocerz_msb(cpu->gpr[OCERZ_RAX], 8);
        cpu->gpr[OCERZ_RDX] = v ? ~(uint64_t)0 : 0;
    }
    return OCERZ_STEP_OK;
}

static int op_branch(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    (void)vm;
    switch (insn->op) {
    case OCERZ_OP_JMP: {
        if (insn->ops[0].kind == OCERZ_OPK_IMM)
            cpu->rip = insn->ops[0].imm;
        else {
            cpu->rip = ocerz_read_op(cpu, insn, &insn->ops[0]);
            if (ocerz_cftrap_on && cpu->rip - 0x7ff840000000ull < 0x10000000ull)
                ocerz_cftrap(cpu, insn->rip, cpu->rip, "jmp");
        }
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_JCC:
        if (ocerz_cc_eval(cpu, insn->cc))
            cpu->rip = insn->ops[0].imm;
        return OCERZ_STEP_OK;
    case OCERZ_OP_JRCXZ: {
        uint64_t c = cpu->gpr[OCERZ_RCX];
        if (insn->addrsize == 4)
            c = (uint32_t)c;
        else if (insn->addrsize == 2)
            c = (uint16_t)c;
        if (c == 0)
            cpu->rip = insn->ops[0].imm;
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_LOOP:
    case OCERZ_OP_LOOPE:
    case OCERZ_OP_LOOPNE: {
        uint64_t c;
        if (insn->addrsize == 4) {
            c = (uint32_t)cpu->gpr[OCERZ_RCX] - 1;
            ocerz_write_gpr(cpu, OCERZ_RCX, 4, 0, c);
            c = (uint32_t)c;
        } else if (insn->addrsize == 2) {
            c = (uint16_t)((uint16_t)cpu->gpr[OCERZ_RCX] - 1);
            ocerz_write_gpr(cpu, OCERZ_RCX, 2, 0, c);
        } else {
            c = cpu->gpr[OCERZ_RCX] - 1;
            cpu->gpr[OCERZ_RCX] = c;
        }
        int zf = (cpu->rflags & OCERZ_ZF) ? 1 : 0;
        int branch = (c != 0);
        if (insn->op == OCERZ_OP_LOOPE)
            branch = branch && zf;
        else if (insn->op == OCERZ_OP_LOOPNE)
            branch = branch && !zf;
        if (branch)
            cpu->rip = insn->ops[0].imm;
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_CALL: {
        uint64_t target;
        if (insn->ops[0].kind == OCERZ_OPK_IMM)
            target = insn->ops[0].imm;
        else {
            target = ocerz_read_op(cpu, insn, &insn->ops[0]);
            if (ocerz_cftrap_on && target - 0x7ff840000000ull < 0x10000000ull)
                ocerz_cftrap(cpu, insn->rip, target, "call");
        }
        ocerz_push_mode(cpu, insn->opsize ? insn->opsize : 8, cpu->rip, insn->mode32);
        cpu->rip = target;
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_RET: {
        int size = insn->opsize ? insn->opsize : 8;
        uint64_t ret = ocerz_pop_mode(cpu, size, insn->mode32);
        if (insn->nops == 1)
            cpu->gpr[OCERZ_RSP] = ocerz_stack_wrap(
                cpu->gpr[OCERZ_RSP] + ocerz_trunc(insn->ops[0].imm, 2), insn->mode32);
        cpu->rip = ret;
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_MOVSEG: {

        uint32_t sel = (uint16_t)ocerz_read_op(cpu, insn, &insn->ops[0]);
        unsigned seg = (unsigned)insn->ops[1].imm;
        uint64_t base = ocerz_ldt_base(sel);
        if (base) {
            if (seg == 4)
                cpu->fs_base = base;
            else if (seg == 5)
                cpu->gs_base = base;
        }
        if (seg < 6)
            cpu->seg_sel[seg] = (uint16_t)sel;
        if (seg == 1)
            cpu->cs_sel = (uint16_t)sel;
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_MOVFROMSEG: {
        unsigned seg = (unsigned)insn->ops[1].imm;
        uint64_t sel = seg == OCERZ_SREG_CS ? cpu->cs_sel : seg < 6 ? cpu->seg_sel[seg] : 0;
        ocerz_write_op(cpu, insn, &insn->ops[0], sel);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_JMPF:
    case OCERZ_OP_CALLF: {
        int m32 = insn->mode32;
        int sz = insn->opsize ? insn->opsize : 4;
        int ssz = m32 ? sz : 8;
        uint64_t off;
        uint32_t sel;
        if (insn->nops == 2) {
            sel = (uint16_t)insn->ops[0].imm;
            off = ocerz_trunc(insn->ops[1].imm, sz);
        } else {
            uint64_t ea = ocerz_ea(cpu, insn, &insn->ops[0]);
            off = ocerz_ld(ea, sz);
            sel = (uint32_t)ocerz_ld(ea + (uint64_t)sz, 2);
        }
        if (insn->op == OCERZ_OP_CALLF) {
            ocerz_push_mode(cpu, ssz, cpu->cs_sel, m32);
            ocerz_push_mode(cpu, ssz, insn->rip + insn->len, m32);
        }
        return far_transfer(cpu, sel, off);
    }
    case OCERZ_OP_RETF: {
        int m32 = insn->mode32;
        int ssz = m32 ? (insn->opsize ? insn->opsize : 4) : 8;
        uint64_t off = ocerz_pop_mode(cpu, ssz, m32);
        uint32_t sel = (uint16_t)ocerz_pop_mode(cpu, ssz, m32);
        if (insn->nops == 1)
            cpu->gpr[OCERZ_RSP] = ocerz_stack_wrap(
                cpu->gpr[OCERZ_RSP] + ocerz_trunc(insn->ops[0].imm, 2), m32);
        return far_transfer(cpu, sel, off);
    }
    case OCERZ_OP_IRET: {
        int m32 = insn->mode32;
        int sz = insn->opsize ? insn->opsize : 8;
        uint64_t sp = cpu->gpr[OCERZ_RSP];
        uint64_t rip = ocerz_ld(sp, sz);

        uint32_t cs = (uint16_t)ocerz_ld(sp + (uint64_t)sz, sz);
        uint64_t flags = ocerz_ld(sp + (uint64_t)sz * 2, sz);
        cpu->rflags = flags | 0x2;
        if (m32) {
            /* 32-bit code returning to its own privilege level, which user code always does, pops EIP, CS and
             * EFLAGS and no more; only 64-bit mode (wow64cpu's iretq) pops SS:RSP as well.  Wine's i386
             * set_full_cpu_context stacks just those three under the new ESP, and five pops left ESP 0. */
            cpu->gpr[OCERZ_RSP] = ocerz_stack_wrap(sp + (uint64_t)sz * 3, m32);
        } else {
            uint64_t newsp = ocerz_ld(sp + (uint64_t)sz * 3, sz);
            uint32_t ss = (uint16_t)ocerz_ld(sp + (uint64_t)sz * 4, sz);
            cpu->gpr[OCERZ_RSP] = ocerz_stack_wrap(newsp, m32);
            if (ss)
                cpu->seg_sel[OCERZ_SREG_SS] = (uint16_t)ss;
        }
        if (!cs) {
            cpu->rip = m32 ? (uint32_t)rip : rip;
            return OCERZ_STEP_OK;
        }
        return far_transfer(cpu, cs, rip);
    }
    default:
        return ocerz_unimpl(vm, cpu, insn, "branch");
    }
}

static int cs_is_32bit(uint32_t sel)
{
    if (ocerz_ldt_is_long(sel))
        return 0;
    return ocerz_ldt_is_big(sel) ? 1 : 0;
}

static int far_transfer(OcerzCPU *cpu, uint32_t sel, uint64_t off)
{
    int to32 = cs_is_32bit(sel);
    cpu->cs_sel = (uint16_t)sel;
    cpu->seg_sel[OCERZ_SREG_CS] = (uint16_t)sel;
    cpu->mode32 = (uint8_t)to32;
    cpu->rip = to32 ? (uint64_t)(uint32_t)off : off;
    { static int modelog = -1;
      if (modelog < 0) modelog = getenv("OCERZ_MODELOG") ? 1 : 0;
      if (modelog)
          fprintf(stderr, "ocerz: far transfer cs=%#x -> %s eip=%#llx\n",
                  sel, to32 ? "i386" : "long", (unsigned long long)cpu->rip); }
    return OCERZ_STEP_OK;
}

static uint8_t  get_al(const OcerzCPU *cpu) { return (uint8_t)cpu->gpr[OCERZ_RAX]; }
static uint8_t  get_ah(const OcerzCPU *cpu) { return (uint8_t)(cpu->gpr[OCERZ_RAX] >> 8); }
static uint16_t get_ax(const OcerzCPU *cpu) { return (uint16_t)cpu->gpr[OCERZ_RAX]; }
static void set_al(OcerzCPU *cpu, uint8_t v)  { ocerz_write_gpr(cpu, OCERZ_RAX, 1, 0, v); }
static void set_ah(OcerzCPU *cpu, uint8_t v)  { ocerz_write_gpr(cpu, OCERZ_RAX, 1, 1, v); }
static void set_ax(OcerzCPU *cpu, uint16_t v) { ocerz_write_gpr(cpu, OCERZ_RAX, 2, 0, v); }

static int i386_trap(OcerzCPU *cpu, const X86Insn *insn, const char *msg)
{
    uint64_t next = cpu->rip;
    cpu->rip = insn->rip;
    if (ocerz_signal_deliver(cpu, OCERZ_SIGTRAP, insn->rip, 0, 0))
        return OCERZ_STEP_REDIRECT;
    cpu->rip = next;
    return trap_fatal(insn, msg);
}

static int op_pusha(OcerzCPU *cpu, const X86Insn *insn)
{
    static const uint8_t order[8] = {
        OCERZ_RAX, OCERZ_RCX, OCERZ_RDX, OCERZ_RBX,
        OCERZ_RSP, OCERZ_RBP, OCERZ_RSI, OCERZ_RDI,
    };
    int size = insn->opsize ? insn->opsize : 4;
    uint64_t saved_sp = cpu->gpr[OCERZ_RSP];
    for (int i = 0; i < 8; i++) {
        uint64_t v = (order[i] == OCERZ_RSP) ? saved_sp : cpu->gpr[order[i]];
        ocerz_push_mode(cpu, size, v, insn->mode32);
    }
    return OCERZ_STEP_OK;
}

static int op_popa(OcerzCPU *cpu, const X86Insn *insn)
{
    static const uint8_t order[8] = {
        OCERZ_RDI, OCERZ_RSI, OCERZ_RBP, OCERZ_RSP,
        OCERZ_RBX, OCERZ_RDX, OCERZ_RCX, OCERZ_RAX,
    };
    int size = insn->opsize ? insn->opsize : 4;
    for (int i = 0; i < 8; i++) {
        uint64_t v = ocerz_pop_mode(cpu, size, insn->mode32);
        if (order[i] == OCERZ_RSP)
            continue;
        ocerz_write_gpr(cpu, order[i], size, 0, v);
    }
    return OCERZ_STEP_OK;
}

static int op_i386(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    switch (insn->op) {

    case OCERZ_OP_PUSHA:
        return op_pusha(cpu, insn);
    case OCERZ_OP_POPA:
        return op_popa(cpu, insn);

    case OCERZ_OP_PUSHSEG: {
        unsigned seg = (unsigned)insn->ops[0].imm;
        int size = insn->opsize ? insn->opsize : 4;
        ocerz_push_mode(cpu, size, seg < 6 ? cpu->seg_sel[seg] : 0, insn->mode32);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_POPSEG: {
        unsigned seg = (unsigned)insn->ops[0].imm;
        int size = insn->opsize ? insn->opsize : 4;
        uint32_t sel = (uint16_t)ocerz_pop_mode(cpu, size, insn->mode32);
        uint64_t base;
        if (seg < 6)
            cpu->seg_sel[seg] = (uint16_t)sel;
        base = ocerz_ldt_base(sel);
        if (base) {
            if (seg == OCERZ_SREG_FS)
                cpu->fs_base = base;
            else if (seg == OCERZ_SREG_GS)
                cpu->gs_base = base;
        }
        return OCERZ_STEP_OK;
    }

    case OCERZ_OP_DAA: {
        uint8_t old_al = get_al(cpu);
        int old_cf = (cpu->rflags & OCERZ_CF) != 0;
        uint8_t al = old_al;
        int carry;
        ocerz_flag_assign(cpu, OCERZ_CF, 0);
        if ((al & 0x0f) > 9 || (cpu->rflags & OCERZ_AF)) {
            unsigned t = (unsigned)al + 6;
            al = (uint8_t)t;
            carry = old_cf || (t > 0xff);
            ocerz_flag_assign(cpu, OCERZ_AF, 1);
        } else {
            carry = 0;
            ocerz_flag_assign(cpu, OCERZ_AF, 0);
        }
        ocerz_flag_assign(cpu, OCERZ_CF, carry);
        if (old_al > 0x99 || old_cf) {
            al = (uint8_t)(al + 0x60);
            ocerz_flag_assign(cpu, OCERZ_CF, 1);
        } else {
            ocerz_flag_assign(cpu, OCERZ_CF, 0);
        }
        set_al(cpu, al);
        ocerz_flags_szp(cpu, 1, al);
        return OCERZ_STEP_OK;
    }

    case OCERZ_OP_DAS: {
        uint8_t old_al = get_al(cpu);
        int old_cf = (cpu->rflags & OCERZ_CF) != 0;
        uint8_t al = old_al;
        ocerz_flag_assign(cpu, OCERZ_CF, 0);
        if ((al & 0x0f) > 9 || (cpu->rflags & OCERZ_AF)) {
            int borrow = (al < 6);
            al = (uint8_t)(al - 6);
            ocerz_flag_assign(cpu, OCERZ_CF, old_cf || borrow);
            ocerz_flag_assign(cpu, OCERZ_AF, 1);
        } else {
            ocerz_flag_assign(cpu, OCERZ_AF, 0);
        }
        if (old_al > 0x99 || old_cf) {
            al = (uint8_t)(al - 0x60);
            ocerz_flag_assign(cpu, OCERZ_CF, 1);
        }
        set_al(cpu, al);
        ocerz_flags_szp(cpu, 1, al);
        return OCERZ_STEP_OK;
    }

    case OCERZ_OP_AAA: {
        if ((get_al(cpu) & 0x0f) > 9 || (cpu->rflags & OCERZ_AF)) {
            set_ax(cpu, (uint16_t)(get_ax(cpu) + 0x106));
            ocerz_flag_assign(cpu, OCERZ_AF, 1);
            ocerz_flag_assign(cpu, OCERZ_CF, 1);
        } else {
            ocerz_flag_assign(cpu, OCERZ_AF, 0);
            ocerz_flag_assign(cpu, OCERZ_CF, 0);
        }
        set_al(cpu, (uint8_t)(get_al(cpu) & 0x0f));
        return OCERZ_STEP_OK;
    }

    case OCERZ_OP_AAS: {
        if ((get_al(cpu) & 0x0f) > 9 || (cpu->rflags & OCERZ_AF)) {
            set_ax(cpu, (uint16_t)(get_ax(cpu) - 6));
            set_ah(cpu, (uint8_t)(get_ah(cpu) - 1));
            ocerz_flag_assign(cpu, OCERZ_AF, 1);
            ocerz_flag_assign(cpu, OCERZ_CF, 1);
        } else {
            ocerz_flag_assign(cpu, OCERZ_AF, 0);
            ocerz_flag_assign(cpu, OCERZ_CF, 0);
        }
        set_al(cpu, (uint8_t)(get_al(cpu) & 0x0f));
        return OCERZ_STEP_OK;
    }

    case OCERZ_OP_AAM: {
        unsigned base = (unsigned)(insn->ops[0].imm & 0xff);
        uint8_t al;
        if (base == 0)
            return div_trap(cpu, insn, OCERZ_FPE_INTDIV, "AAM with base 0");
        al = get_al(cpu);
        set_ah(cpu, (uint8_t)(al / base));
        set_al(cpu, (uint8_t)(al % base));
        ocerz_flags_szp(cpu, 1, get_al(cpu));
        return OCERZ_STEP_OK;
    }

    case OCERZ_OP_AAD: {
        unsigned base = (unsigned)(insn->ops[0].imm & 0xff);
        uint8_t al = (uint8_t)(get_al(cpu) + (unsigned)get_ah(cpu) * base);
        set_ax(cpu, al);
        ocerz_flags_szp(cpu, 1, al);
        return OCERZ_STEP_OK;
    }

    case OCERZ_OP_SALC:
        set_al(cpu, (cpu->rflags & OCERZ_CF) ? 0xff : 0x00);
        return OCERZ_STEP_OK;

    case OCERZ_OP_BOUND: {
        int size = insn->opsize ? insn->opsize : 4;
        uint64_t ea = ocerz_ea(cpu, insn, &insn->ops[1]);
        int64_t idx = ocerz_sext(ocerz_read_op(cpu, insn, &insn->ops[0]), size);
        int64_t lo = ocerz_sext(ocerz_ld(ea, size), size);
        int64_t hi = ocerz_sext(ocerz_ld(ea + (uint64_t)size, size), size);
        if (idx < lo || idx > hi)
            return i386_trap(cpu, insn, "BOUND range exceeded (#BR)");
        return OCERZ_STEP_OK;
    }

    case OCERZ_OP_INTO:
        if (cpu->rflags & OCERZ_OF)
            return i386_trap(cpu, insn, "INTO with OF set (#OF)");
        return OCERZ_STEP_OK;

    case OCERZ_OP_LES:
    case OCERZ_OP_LDS: {
        int size = insn->opsize ? insn->opsize : 4;
        uint64_t ea = ocerz_ea(cpu, insn, &insn->ops[1]);
        uint64_t off = ocerz_ld(ea, size);
        uint32_t sel = (uint32_t)ocerz_ld(ea + (uint64_t)size, 2);
        unsigned seg = (insn->op == OCERZ_OP_LES) ? OCERZ_SREG_ES : OCERZ_SREG_DS;
        ocerz_write_gpr(cpu, insn->ops[0].reg, size, 0, off);
        cpu->seg_sel[seg] = (uint16_t)sel;
        return OCERZ_STEP_OK;
    }

    default:
        return ocerz_unimpl(vm, cpu, insn, "i386-only");
    }
}

static int op_atomic(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    (void)vm;
    int mem = (insn->ops[0].kind == OCERZ_OPK_MEM);
    switch (insn->op) {
    case OCERZ_OP_XADD: {
        int size = insn->ops[0].size;
        uint64_t src = ocerz_read_op(cpu, insn, &insn->ops[1]);
        if (mem) {
            uint64_t addr = ocerz_ea(cpu, insn, &insn->ops[0]);
            uint64_t dst = ocerz_atomic_fetch_add(addr, size, src);
            uint64_t sum = dst + src;
            ocerz_flags_add(cpu, size, dst, src, 0, sum);
            ocerz_write_op(cpu, insn, &insn->ops[1], dst);
            return OCERZ_STEP_OK;
        }
        uint64_t dst = ocerz_read_op(cpu, insn, &insn->ops[0]);
        uint64_t sum = dst + src;
        ocerz_flags_add(cpu, size, dst, src, 0, sum);
        ocerz_write_op(cpu, insn, &insn->ops[1], dst);
        ocerz_write_op(cpu, insn, &insn->ops[0], sum);
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_CMPXCHG: {
        int size = insn->ops[0].size;
        uint64_t acc = read_acc(cpu, size);
        if (mem) {
            uint64_t addr = ocerz_ea(cpu, insn, &insn->ops[0]);
            uint64_t src = ocerz_read_op(cpu, insn, &insn->ops[1]);
            uint64_t seen = acc;
            int ok = ocerz_atomic_cmpxchg(addr, size, &seen, src);
            ocerz_flags_sub(cpu, size, seen, acc, 0, seen - acc);
            write_acc(cpu, size, ok ? acc : seen);
            return OCERZ_STEP_OK;
        }
        uint64_t d = ocerz_read_op(cpu, insn, &insn->ops[0]);
        ocerz_flags_sub(cpu, size, d, acc, 0, d - acc);
        if (ocerz_trunc(acc, size) == ocerz_trunc(d, size)) {
            uint64_t src = ocerz_read_op(cpu, insn, &insn->ops[1]);
            ocerz_write_op(cpu, insn, &insn->ops[0], src);
            write_acc(cpu, size, acc);
        } else {
            write_acc(cpu, size, d);
        }
        return OCERZ_STEP_OK;
    }
    case OCERZ_OP_CMPXCHGXB: {
        uint64_t addr = ocerz_ea(cpu, insn, &insn->ops[0]);
        if (insn->opsize == 8) {
            uint64_t expected = ((uint64_t)(uint32_t)cpu->gpr[OCERZ_RDX] << 32) |
                                (uint32_t)cpu->gpr[OCERZ_RAX];
            uint64_t store = ((uint64_t)(uint32_t)cpu->gpr[OCERZ_RCX] << 32) |
                             (uint32_t)cpu->gpr[OCERZ_RBX];
            uint64_t seen = expected;
            int ok = ocerz_atomic_cmpxchg(addr, 8, &seen, store);
            if (ok) {
                ocerz_flag_assign(cpu, OCERZ_ZF, 1);
            } else {
                ocerz_write_gpr(cpu, OCERZ_RAX, 4, 0, (uint32_t)seen);
                ocerz_write_gpr(cpu, OCERZ_RDX, 4, 0, (uint32_t)(seen >> 32));
                ocerz_flag_assign(cpu, OCERZ_ZF, 0);
            }
        } else {
            if ((addr & 15) && getenv("OCERZ_CASLOG")) {
                fprintf(stderr, "ocerz: CMPXCHG16B MISALIGNED addr=%#llx rip=%#llx\n",
                        (unsigned long long)addr, (unsigned long long)insn->rip);
                static int once16 = 0;
                if (!once16) {
                    once16 = 1;
#define ULL(x) (unsigned long long)(x)
                    fprintf(stderr, "ocerz: CAS16DUMP rax=%#llx rdx=%#llx rbx=%#llx rcx=%#llx r9=%#llx r10=%#llx r11=%#llx rsi=%#llx rsp=%#llx rbp=%#llx\n",
                        ULL(cpu->gpr[OCERZ_RAX]), ULL(cpu->gpr[OCERZ_RDX]), ULL(cpu->gpr[OCERZ_RBX]), ULL(cpu->gpr[OCERZ_RCX]),
                        ULL(cpu->gpr[OCERZ_R9]), ULL(cpu->gpr[OCERZ_R10]), ULL(cpu->gpr[OCERZ_R11]), ULL(cpu->gpr[OCERZ_RSI]),
                        ULL(cpu->gpr[OCERZ_RSP]), ULL(cpu->gpr[OCERZ_RBP]));
                    uint64_t base = addr & ~15ull;
                    for (int i = 0; i <= 4; i++) { uint64_t a = base + (uint64_t)i * 8;
                        if (ocerz_addr_committed(a) == 1) fprintf(stderr, "  mem[%#llx]=%#llx\n", ULL(a), ULL(ocerz_ld(a, 8)));
                        else fprintf(stderr, "  mem[%#llx]=<unc>\n", ULL(a)); }
                    uint64_t fp = cpu->gpr[OCERZ_RBP];
                    fprintf(stderr, "  bt:");
                    for (int d = 0; d < 16 && fp > 0x300000000ull; d++) {
                        if (ocerz_addr_committed(fp + 8) != 1) break;
                        fprintf(stderr, " %#llx", ULL(ocerz_ld(fp + 8, 8)));
                        if (ocerz_addr_committed(fp) != 1) break;
                        uint64_t nf = ocerz_ld(fp, 8); if (nf <= fp) break; fp = nf; }
                    fprintf(stderr, "\n");
#undef ULL
                }
            }
            __uint128_t expected = ((__uint128_t)cpu->gpr[OCERZ_RDX] << 64) | cpu->gpr[OCERZ_RAX];
            __uint128_t store = ((__uint128_t)cpu->gpr[OCERZ_RCX] << 64) | cpu->gpr[OCERZ_RBX];
            __uint128_t e = expected;
            int ok = __atomic_compare_exchange_n((__uint128_t *)ocerz_g2h(addr), &e, store,
                                                 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST);
            if (ok) {
                if (ocerz_watch_addr && ocerz_watch_addr - addr < 16)
                    ocerz_watch_hit(addr, 16, (uint64_t)store, (uint64_t)(store >> 64));
                ocerz_flag_assign(cpu, OCERZ_ZF, 1);
            } else {
                cpu->gpr[OCERZ_RAX] = (uint64_t)e;
                cpu->gpr[OCERZ_RDX] = (uint64_t)(e >> 64);
                ocerz_flag_assign(cpu, OCERZ_ZF, 0);
            }
        }
        return OCERZ_STEP_OK;
    }
    default:
        return ocerz_unimpl(vm, cpu, insn, "atomic");
    }
}

static int op_flagctl(OcerzVM *vm, OcerzCPU *cpu, const X86Insn *insn)
{
    (void)vm;
    switch (insn->op) {
    case OCERZ_OP_CLC:
        ocerz_flag_assign(cpu, OCERZ_CF, 0);
        return OCERZ_STEP_OK;
    case OCERZ_OP_STC:
        ocerz_flag_assign(cpu, OCERZ_CF, 1);
        return OCERZ_STEP_OK;
    case OCERZ_OP_CMC:
        cpu->rflags ^= OCERZ_CF;
        return OCERZ_STEP_OK;
    case OCERZ_OP_CLD:
        ocerz_flag_assign(cpu, OCERZ_DF, 0);
        return OCERZ_STEP_OK;
    case OCERZ_OP_STD:
        ocerz_flag_assign(cpu, OCERZ_DF, 1);
        return OCERZ_STEP_OK;
    default:
        return ocerz_unimpl(vm, cpu, insn, "flagctl");
    }
}

static const char *ocerz_exc_read_cfstr(uint64_t slot, char *out, size_t cap)
{
    if (!ocerz_addr_readable(slot)) return NULL;
    uint64_t obj = ocerz_ld(slot, 8);
    if (!obj || (obj & 7u) != 0 || !ocerz_addr_readable(obj + 0x18)) return NULL;
    uint64_t cstr = ocerz_ld(obj + 0x10, 8);
    uint64_t len  = ocerz_ld(obj + 0x18, 8);
    if (cstr && len && len < cap &&
        ocerz_addr_readable(cstr) && ocerz_addr_readable(cstr + len)) {
        uint64_t i = 0;
        for (; i < len; i++) {
            uint64_t c = ocerz_ld(cstr + i, 1);
            if (c < 0x20 || c > 0x7e) break;
            out[i] = (char)c;
        }
        if (i == len) { out[len] = 0; return out; }
    }
    if (ocerz_addr_readable(obj + 0x11)) {
        uint64_t ilen = ocerz_ld(obj + 0x10, 1);
        if (ilen && ilen < cap && ocerz_addr_readable(obj + 0x11 + ilen)) {
            uint64_t i = 0;
            for (; i < ilen; i++) {
                uint64_t c = ocerz_ld(obj + 0x11 + i, 1);
                if (c < 0x20 || c > 0x7e) break;
                out[i] = (char)c;
            }
            if (i == ilen) { out[ilen] = 0; return out; }
        }
    }
    return NULL;
}

int ocerz_interp_step(struct OcerzVM *vm, OcerzCPU *cpu)
{
    {
        static int exclog = -1;
        if (exclog < 0) {
            exclog = getenv("OCERZ_EXCLOG") ? 1 : 0;
            if (exclog) {
                ocerz_exc_trap_rip = ocerz_dyld_resolve_guest_sym("_objc_exception_throw");
                extern uint64_t ocerz_cxa_throw_rip;
                ocerz_cxa_throw_rip = ocerz_dyld_resolve_guest_sym("___cxa_throw");
                fprintf(stderr, "ocerz: EXCLOG _objc_exception_throw=%#llx ___cxa_throw=%#llx\n",
                        (unsigned long long)ocerz_exc_trap_rip, (unsigned long long)ocerz_cxa_throw_rip);
            }
        }
        {
            extern uint64_t ocerz_cxa_throw_rip;
            if (exclog && ocerz_cxa_throw_rip && (uint64_t)cpu->rip == ocerz_cxa_throw_rip) {
                uint64_t obj = cpu->gpr[7], tinfo = cpu->gpr[6];
                char tn[200]; tn[0] = 0;
                if (ocerz_addr_readable(tinfo + 8)) {
                    uint64_t np = ocerz_ld(tinfo + 8, 8);
                    for (int k = 0; k < 199 && ocerz_addr_readable(np + (uint64_t)k); k++) {
                        uint64_t c = ocerz_ld(np + (uint64_t)k, 1); if (!c) break; tn[k] = (char)c; tn[k + 1] = 0;
                    }
                }
                uint64_t sp = cpu->gpr[4], fp = cpu->gpr[5];
                fprintf(stderr, "ocerz: CXATHROW[%d] obj=%#llx type=\"%s\" ret=%#llx chain:",
                        (int)getpid(), (unsigned long long)obj, tn,
                        (unsigned long long)(ocerz_addr_readable(sp) ? ocerz_ld(sp, 8) : 0));
                for (int d = 0; d < 10 && fp > 0x1000 && ocerz_addr_readable(fp + 8); d++) {
                    fprintf(stderr, " %#llx", (unsigned long long)ocerz_ld(fp + 8, 8));
                    uint64_t nf = ocerz_addr_readable(fp) ? ocerz_ld(fp, 8) : 0;
                    if (nf <= fp) break;
                    fp = nf;
                }
                fprintf(stderr, " obj-words:");
                for (int w = 0; w < 4; w++)
                    fprintf(stderr, " %#llx", (unsigned long long)(ocerz_addr_readable(obj + 8 * (uint64_t)w) ? ocerz_ld(obj + 8 * (uint64_t)w, 8) : 0));
                fprintf(stderr, "\n");
                uint64_t nsexc = ocerz_addr_readable(obj) ? ocerz_ld(obj, 8) : 0;
                if (nsexc && ocerz_addr_readable(nsexc + 16)) {
                    char nb[192]; const char *nm = ocerz_exc_read_cfstr(nsexc + 8, nb, sizeof nb);
                    uint64_t reason = ocerz_ld(nsexc + 16, 8);
                    fprintf(stderr, "ocerz: CXATHROW-NS[%d] nsexc=%#llx name=%s reason_obj=%#llx\n",
                            (int)getpid(), (unsigned long long)nsexc, nm ? nm : "?", (unsigned long long)reason);
                    uint64_t tg[5] = { reason, 0, 0, 0, 0 }; int nt = 1;
                    for (int w = 1; w < 5 && nt < 5; w++) {
                        uint64_t q = ocerz_addr_readable(reason + 8 * (uint64_t)w) ? ocerz_ld(reason + 8 * (uint64_t)w, 8) : 0;
                        if (q > 0x1000 && ocerz_addr_readable(q)) tg[nt++] = q;
                    }
                    for (int t = 0; t < nt; t++) {
                        fprintf(stderr, "ocerz: CXATHROW-HEX[%d] %#llx:", (int)getpid(), (unsigned long long)tg[t]);
                        for (int k = 0; k < 160 && ocerz_addr_readable(tg[t] + (uint64_t)k); k++)
                            fprintf(stderr, "%02x", (unsigned)ocerz_ld(tg[t] + (uint64_t)k, 1));
                        fprintf(stderr, "\n");
                    }
                }
                fflush(stderr);
            }
        }
        if (exclog && ocerz_exc_trap_rip && (uint64_t)cpu->rip == ocerz_exc_trap_rip) {
            uint64_t exc = cpu->gpr[7];
            char nbuf[192], rbuf[384];
            const char *nm = ocerz_exc_read_cfstr(exc + 8, nbuf, sizeof nbuf);
            const char *rs = ocerz_exc_read_cfstr(exc + 16, rbuf, sizeof rbuf);
            fprintf(stderr, "ocerz: EXCTHROW exc=%#llx name=%s reason=%s\n",
                    (unsigned long long)exc, nm ? nm : "<unreadable>",
                    rs ? rs : "<unreadable>");
            if (!nm || !rs) {
                for (int w = 0; w < 3; w++) {
                    uint64_t slot = exc + 8 + (uint64_t)w * 8;
                    if (!ocerz_addr_readable(slot)) continue;
                    uint64_t o = ocerz_ld(slot, 8);
                    fprintf(stderr, "ocerz: EXCTHROW   ivar+%d=%#llx", 8 + w * 8,
                            (unsigned long long)o);
                    if (o && (o & 7u) == 0 && ocerz_addr_readable(o + 0x20)) {
                        for (int q = 0; q < 4; q++)
                            fprintf(stderr, " [%d]=%#llx", q * 8,
                                    (unsigned long long)ocerz_ld(o + (uint64_t)q * 8, 8));
                    }
                    fprintf(stderr, "\n");
                }
            }
            fflush(stderr);
        }
    }

    {
        static uint64_t rtr[8];
        static int nrtr = -1;
        static long rtr_left = -1;
        if (nrtr < 0) {
            const char *e = getenv("OCERZ_REGTRAP");
            const char *mx = getenv("OCERZ_REGTRAP_MAX");
            rtr_left = mx ? strtol(mx, NULL, 0) : -1;
            nrtr = 0;
            while (e && *e && nrtr < 8) {
                rtr[nrtr++] = strtoull(e, NULL, 0);
                e = strchr(e, 44);
                if (e) e++;
            }
        }
        for (int ti = 0; ti < nrtr && rtr_left != 0; ti++)
            if (rtr[ti] && cpu->rip == rtr[ti]) {
                if (rtr_left > 0)
                    rtr_left--;
                fprintf(stderr, "ocerz: REGTRAP[%d] rip=%#llx ret-chain: %#llx", (int)getpid(),
                        (unsigned long long)cpu->rip,
                        (unsigned long long)(ocerz_addr_readable(cpu->gpr[OCERZ_RSP])
                                             ? ocerz_ld(cpu->gpr[OCERZ_RSP], 8) : 0));
                for (uint64_t fp = cpu->gpr[OCERZ_RBP], d = 0;
                     d < 40 && fp >= 0x10000 && ocerz_addr_readable(fp) && ocerz_addr_readable(fp + 8); d++) {
                    fprintf(stderr, " %#llx", (unsigned long long)ocerz_ld(fp + 8, 8));
                    uint64_t nf = ocerz_ld(fp, 8);
                    if (nf <= fp)
                        break;
                    fp = nf;
                }
                fprintf(stderr, "\n");
                ocerz_cpu_dump(cpu, stderr);
                if (getenv("OCERZ_REGTRAP_DEREF")) {
                    static const char *const rn[16] = {
                        "rax","rcx","rdx","rbx","rsp","rbp","rsi","rdi",
                        "r8","r9","r10","r11","r12","r13","r14","r15" };
                    for (int g = 0; g < 16; g++) {
                        uint64_t base = cpu->gpr[g];
                        if (base < 0x1000 || !ocerz_addr_readable(base))
                            continue;
                        fprintf(stderr, "  [%s=%#llx]", rn[g], (unsigned long long)base);
                        for (int o = -0x20; o < 0x40; o += 8) {
                            uint64_t at = base + (uint64_t)(int64_t)o;
                            if (o == 0) fprintf(stderr, " |");
                            if (ocerz_addr_readable(at))
                                fprintf(stderr, " %+d:%016llx", o,
                                        (unsigned long long)ocerz_ld(at, 8));
                        }
                        fprintf(stderr, "\n");
                    }
                }
                break;
            }
    }

    {
        static uint64_t traps[8];
        static int ntraps = -1;
        if (ntraps < 0) {
            const char *e = getenv("OCERZ_RIPTRAP");
            ntraps = 0;
            while (e && *e && ntraps < 8) {
                traps[ntraps++] = strtoull(e, NULL, 0);
                e = strchr(e, 44);
                if (e) e++;
            }
        }
        int traphit = 0;
        for (int ti = 0; ti < ntraps; ti++)
            if (traps[ti] && cpu->rip == traps[ti]) { traphit = 1; break; }
        if (traphit) {
            fprintf(stderr,
                    "ocerz: RIPTRAP rip=%#llx tid=%#llx acnt=%#llx fwd2=%#llx blk=%#llx c20=%#llx c28=%#llx inv=%#llx dst=%#llx dstv=%#llx rdi=%#llx r13=%#llx byref=%#llx user=%#llx rsi=%#llx rdx=%#llx rax=%#llx rbx=%#llx rsp=%#llx ret0=%#llx ic=%#llx\n",
                    (unsigned long long)cpu->rip,
                    (unsigned long long)(ocerz_addr_readable(cpu->gs_base + 0x18)
                                         ? ocerz_ld(cpu->gs_base + 0x18, 8) : 0),
                    (unsigned long long)({
                        uint64_t _c = 0;
                        const char *_mb = getenv("OCERZ_MACDRVDUMP");
                        if (_mb) {
                            uint64_t _base = strtoull(_mb, NULL, 0);
                            uint64_t _slot = _base + 0x560f0;
                            if (ocerz_addr_readable(_slot)) {
                                uint64_t _ctrl = ocerz_ld(_slot, 8);
                                if (_ctrl && ocerz_addr_readable(_ctrl + 0x10)) {
                                    uint64_t _arr = ocerz_ld(_ctrl + 0x10, 8);
                                    if (_arr && ocerz_addr_readable(_arr + 0x20))
                                        _c = ocerz_ld(_arr + 0x20, 8) >> 32;
                                }
                            }
                        }
                        _c;
                    }),
                    (unsigned long long)({
                        uint64_t _f = ocerz_addr_readable(cpu->gpr[OCERZ_RBP] - 0x58)
                                      ? ocerz_ld(cpu->gpr[OCERZ_RBP] - 0x58, 8) : 0;
                        _f;
                    }),
                    (unsigned long long)({
                        uint64_t _f = ocerz_addr_readable(cpu->gpr[OCERZ_RBP] - 0x58)
                                      ? ocerz_ld(cpu->gpr[OCERZ_RBP] - 0x58, 8) : 0;
                        (_f && ocerz_addr_readable(_f + 0x28)) ? ocerz_ld(_f + 0x28, 8) : 0;
                    }),
                    (unsigned long long)(ocerz_addr_readable(cpu->gpr[OCERZ_RDI] + 0x20)
                                         ? ocerz_ld(cpu->gpr[OCERZ_RDI] + 0x20, 8) : 0),
                    (unsigned long long)(ocerz_addr_readable(cpu->gpr[OCERZ_RDI] + 0x28)
                                         ? ocerz_ld(cpu->gpr[OCERZ_RDI] + 0x28, 8) : 0),
                    (unsigned long long)({
                        uint64_t _b = ocerz_addr_readable(cpu->gpr[OCERZ_RDI] + 0x28)
                                      ? ocerz_ld(cpu->gpr[OCERZ_RDI] + 0x28, 8) : 0;
                        (_b && ocerz_addr_readable(_b + 0x10)) ? ocerz_ld(_b + 0x10, 8) : 0;
                    }),
                    (unsigned long long)cpu->gpr[OCERZ_RAX],
                    (unsigned long long)(ocerz_addr_readable(cpu->gpr[OCERZ_RAX] + 0x18)
                                         ? ocerz_ld(cpu->gpr[OCERZ_RAX] + 0x18, 1) : 0xff),
                    (unsigned long long)cpu->gpr[OCERZ_RDI],
                    (unsigned long long)cpu->gpr[OCERZ_R13],
                    (unsigned long long)(ocerz_addr_readable(cpu->gpr[OCERZ_RDI] + 0x38)
                                         ? ocerz_ld(cpu->gpr[OCERZ_RDI] + 0x38, 8) : 0),
                    (unsigned long long)(ocerz_addr_readable(cpu->gpr[OCERZ_RDI] + 0x30)
                                         ? ocerz_ld(cpu->gpr[OCERZ_RDI] + 0x30, 8) : 0),
                    (unsigned long long)cpu->gpr[OCERZ_RSI],
                    (unsigned long long)cpu->gpr[OCERZ_RDX],
                    (unsigned long long)cpu->gpr[OCERZ_RAX],
                    (unsigned long long)cpu->gpr[OCERZ_RBX],
                    (unsigned long long)cpu->gpr[OCERZ_RSP],
                    (unsigned long long)ocerz_ld(cpu->gpr[OCERZ_RSP], 8),
                    (unsigned long long)vm->insn_count);
        }
    }

    ocerz_flags_materialize(cpu);
    if (cpu->rip - OCERZ_DYLDAPI_LO < (OCERZ_DYLDAPI_HI - OCERZ_DYLDAPI_LO))
        return ocerz_dyldapi_dispatch(vm, cpu);

    X86Insn insn;
    const uint8_t *code = (const uint8_t *)ocerz_g2h(cpu->rip);
    int rc = ocerz_decode_mode(code, 15, cpu->rip, &insn, cpu->mode32);
    if (rc != OCERZ_OK) {
        fprintf(stderr, "ocerz: fatal: decode failed (%d, %s mode) at rip=%#llx\n  bytes: ",
                rc, cpu->mode32 ? "i386" : "long", (unsigned long long)cpu->rip);
        dump_raw_bytes(stderr, cpu->rip, 15);
        fprintf(stderr, "\n  [rsp]=%#llx [rsp+8]=%#llx rbp-ret=%#llx\n",
                (unsigned long long)ocerz_ld(cpu->gpr[OCERZ_RSP], 8),
                (unsigned long long)ocerz_ld(cpu->gpr[OCERZ_RSP] + 8, 8),
                (unsigned long long)ocerz_ld(cpu->gpr[OCERZ_RBP] + 8, 8));
        {
            uint64_t base = 0;
            const char *mod = ocerz_dyld_name_for_addr(cpu->rip, &base);
            fprintf(stderr, "  rip committed=%d prot=%d module=%s+%#llx\n",
                    ocerz_addr_committed(cpu->rip), ocerz_addr_prot(cpu->rip),
                    mod ? mod : "(none)", mod ? (unsigned long long)(cpu->rip - base) : 0ull);
            extern unsigned ocerz_vm_riphist(uint64_t *out, unsigned max);
            uint64_t h[16]; unsigned nh = ocerz_vm_riphist(h, 16);
            fprintf(stderr, "  guest riphist:");
            for (unsigned i = 0; i < nh; i++) fprintf(stderr, " %#llx", (unsigned long long)h[i]);
            fprintf(stderr, "\n");
            const char *fd = getenv("OCERZ_FAULTDUMP");
            int dreg = fd ? atoi(fd) : -1;
            if (dreg >= 0 && dreg < 16) {
                uint64_t base = cpu->gpr[dreg] & ~0x7ull;
                fprintf(stderr, "  FAULTDUMP r%d=%#llx:", dreg, (unsigned long long)cpu->gpr[dreg]);
                for (int i = 0; i < 32; i++) {
                    uint64_t a = base + (uint64_t)i * 8;
                    if ((i & 3) == 0) fprintf(stderr, "\n    %#llx:", (unsigned long long)a);
                    if (ocerz_addr_readable(a) && ocerz_addr_readable(a + 7)) fprintf(stderr, " %016llx", (unsigned long long)ocerz_ld(a, 8));
                    else fprintf(stderr, " ????????????????");
                }
                fprintf(stderr, "\n");
            }
            fprintf(stderr, "  signals: usr1 rcvd=%u delivered=%u  usr2 rcvd=%u  in_handler=%u  cpu#%u\n",
                    cpu->sig_host_rcvd[SIGUSR1], cpu->sig_delivered[SIGUSR1], cpu->sig_host_rcvd[SIGUSR2],
                    cpu->in_sighandler, cpu->cpu_number);
            if (cpu->btrace) {
                uint32_t bn = cpu->btrace_n, m = (1u << 16) - 1;
                fprintf(stderr, "  BTRACE n=%u:", bn);
                for (uint32_t k = 1; k <= 96 && k <= bn; k++) fprintf(stderr, " %#llx", (unsigned long long)cpu->btrace[(bn - k) & m]);
                fprintf(stderr, "\n");
            }
            if (getenv("OCERZ_V8DUMP")) {
                uint64_t r13 = cpu->gpr[13], r12 = cpu->gpr[12];
                uint64_t tp = ocerz_addr_readable(r13 + 0x4c40) ? ocerz_ld(r13 + 0x4c40, 8) : 0;
                fprintf(stderr, "  V8DUMP [r13+0x4c40]=%#llx", (unsigned long long)tp);
                for (int i = 0; i < 24; i++) {
                    uint64_t a = tp + (uint64_t)i * 8;
                    if ((i & 3) == 0) fprintf(stderr, "\n    table[%2d]:", i);
                    if (tp && ocerz_addr_readable(a) && ocerz_addr_readable(a + 7)) fprintf(stderr, " %016llx", (unsigned long long)ocerz_ld(a, 8));
                    else fprintf(stderr, " ????????????????");
                }
                fprintf(stderr, "\n  V8DUMP bytecode array r12=%#llx:", (unsigned long long)r12);
                for (int i = -1; i < 8; i++) {
                    uint64_t a = r12 + (uint64_t)(int64_t)i * 8 - 1;
                    if (ocerz_addr_readable(a) && ocerz_addr_readable(a + 7)) fprintf(stderr, " %016llx", (unsigned long long)ocerz_ld(a, 8));
                    else fprintf(stderr, " ????????????????");
                }
                fprintf(stderr, "\n");
            }
        }
        return OCERZ_STEP_FATAL;
    }

    vm->insn_count++;

    if (vm->trace) {
        char buf[128];
        ocerz_format_insn(&insn, buf, sizeof buf);
        fprintf(stderr, "ocerz: %#llx: %s\n", (unsigned long long)cpu->rip, buf);
    }
    { static int sl = -1; if (sl < 0) sl = getenv("OCERZ_STEPLOG") ? 1 : 0;
      if (sl) { fprintf(stderr, "STEP %#llx", (unsigned long long)cpu->rip);
                for (int i = 0; i < 16; i++) fprintf(stderr, " %llx", (unsigned long long)cpu->gpr[i]);
                fprintf(stderr, "\n"); } }

    cpu->cur_rip = cpu->rip;
    cpu->rip += insn.len;
    if (insn.mode32)
        cpu->rip = (uint32_t)cpu->rip;
    rc = ocerz_interp_exec(vm, cpu, &insn);
    if (cpu->mode32)
        cpu->rip = (uint32_t)cpu->rip;
    return rc;
}

int ocerz_interp_exec(struct OcerzVM *vm, OcerzCPU *cpu, const X86Insn * restrict insnp)
{
    int rc;

    switch (insnp->op) {
    case OCERZ_OP_MOV:
    case OCERZ_OP_MOVZX:
    case OCERZ_OP_MOVSX:
    case OCERZ_OP_MOVSXD:
    case OCERZ_OP_LEA:
    case OCERZ_OP_XCHG:
    case OCERZ_OP_BSWAP:
    case OCERZ_OP_CMOVCC:
    case OCERZ_OP_SETCC:
        return op_mov_family(vm, cpu, insnp);

    case OCERZ_OP_PUSH:
    case OCERZ_OP_POP:
    case OCERZ_OP_PUSHF:
    case OCERZ_OP_POPF:
    case OCERZ_OP_LAHF:
    case OCERZ_OP_SAHF:
    case OCERZ_OP_ENTER:
    case OCERZ_OP_LEAVE:
        return op_stack(vm, cpu, insnp);

    case OCERZ_OP_CBW:
    case OCERZ_OP_CWD:
        return op_cbw_cwd(vm, cpu, insnp);

    case OCERZ_OP_ADD:
    case OCERZ_OP_ADC:
    case OCERZ_OP_SUB:
    case OCERZ_OP_SBB:
    case OCERZ_OP_AND:
    case OCERZ_OP_OR:
    case OCERZ_OP_XOR:
    case OCERZ_OP_CMP:
    case OCERZ_OP_TEST:
        return op_arith(vm, cpu, insnp);

    case OCERZ_OP_INC:
    case OCERZ_OP_DEC:
    case OCERZ_OP_NEG:
    case OCERZ_OP_NOT:
        return op_incdecnegnot(vm, cpu, insnp);

    case OCERZ_OP_MUL:
    case OCERZ_OP_IMUL:
        return op_mul(vm, cpu, insnp);

    case OCERZ_OP_DIV:
    case OCERZ_OP_IDIV:
        return op_div(vm, cpu, insnp);

    case OCERZ_OP_SHL:
    case OCERZ_OP_SHR:
    case OCERZ_OP_SAR:
        return op_shift(vm, cpu, insnp);

    case OCERZ_OP_ROL:
    case OCERZ_OP_ROR:
    case OCERZ_OP_RCL:
    case OCERZ_OP_RCR:
        return op_rotate(vm, cpu, insnp);

    case OCERZ_OP_SHLD:
    case OCERZ_OP_SHRD:
        return op_shiftd(vm, cpu, insnp);

    case OCERZ_OP_JMP:
    case OCERZ_OP_JCC:
    case OCERZ_OP_JRCXZ:
    case OCERZ_OP_LOOP:
    case OCERZ_OP_LOOPE:
    case OCERZ_OP_LOOPNE:
    case OCERZ_OP_CALL:
    case OCERZ_OP_RET:
    case OCERZ_OP_IRET:
    case OCERZ_OP_JMPF:
    case OCERZ_OP_CALLF:
    case OCERZ_OP_RETF:
    case OCERZ_OP_MOVSEG:
    case OCERZ_OP_MOVFROMSEG:
        return op_branch(vm, cpu, insnp);

    case OCERZ_OP_XADD:
    case OCERZ_OP_CMPXCHG:
    case OCERZ_OP_CMPXCHGXB:
        return op_atomic(vm, cpu, insnp);

    case OCERZ_OP_PUSHA:
    case OCERZ_OP_POPA:
    case OCERZ_OP_PUSHSEG:
    case OCERZ_OP_POPSEG:
    case OCERZ_OP_DAA:
    case OCERZ_OP_DAS:
    case OCERZ_OP_AAA:
    case OCERZ_OP_AAS:
    case OCERZ_OP_AAM:
    case OCERZ_OP_AAD:
    case OCERZ_OP_SALC:
    case OCERZ_OP_BOUND:
    case OCERZ_OP_INTO:
    case OCERZ_OP_LES:
    case OCERZ_OP_LDS:
        return op_i386(vm, cpu, insnp);

    case OCERZ_OP_CLC:
    case OCERZ_OP_STC:
    case OCERZ_OP_CMC:
    case OCERZ_OP_CLD:
    case OCERZ_OP_STD:
        return op_flagctl(vm, cpu, insnp);

    case OCERZ_OP_NOP:
    case OCERZ_OP_PAUSE:
    case OCERZ_OP_PREFETCH:
    case OCERZ_OP_CLFLUSH:
        return OCERZ_STEP_OK;

    case OCERZ_OP_MFENCE:
    case OCERZ_OP_LFENCE:
    case OCERZ_OP_SFENCE:
        __atomic_thread_fence(__ATOMIC_SEQ_CST);
        return OCERZ_STEP_OK;

    case OCERZ_OP_INT3:

        {
            static int tl = -1;
            if (tl < 0) tl = getenv("OCERZ_TRAPLOG") ? 1 : 0;
            if (tl) {
                const unsigned char *ip = (const unsigned char *)(uintptr_t)(cpu->rip + ocerz_guest_base);
                fprintf(stderr, "ocerz: INT3 pid=%d rip=%#llx bytes=%02x %02x %02x %02x %02x %02x %02x %02x\n",
                        (int)getpid(), (unsigned long long)cpu->rip,
                        ip[0], ip[1], ip[2], ip[3], ip[4], ip[5], ip[6], ip[7]);
            }
        }
        if (ocerz_signal_deliver(cpu, OCERZ_SIGTRAP, cpu->rip, 0, 0))
            return OCERZ_STEP_OK;
        return trap_fatal(insnp, "guest breakpoint/interrupt");
    case OCERZ_OP_INT:
        if (insnp->mode32 && m32_active && insnp->ops[0].imm == 0x80)
            return m32_raw_syscall(vm, cpu, 0);
        return trap_fatal(insnp, "guest breakpoint/interrupt");

    case OCERZ_OP_SYSENTER:
        if (insnp->mode32 && m32_active)
            return m32_raw_syscall(vm, cpu, 1);
        return ocerz_unimpl(vm, cpu, insnp, "sysenter outside an i386 program");

    case OCERZ_OP_UD2:

        if (ocerz_is_wqthread_exit(insnp->rip)) {
            cpu->terminated = 1;
            return OCERZ_STEP_OK;
        }
        if (getenv("OCERZ_UD2DUMP")) {
            extern void ocerz_recov_dump(FILE *);
            ocerz_recov_dump(stderr);
            uint64_t gs = cpu->gs_base;
            uint64_t gate = cpu->gpr[OCERZ_RDX];
            fprintf(stderr, "ocerz: UD2DUMP rip=%#llx gs_base=%#llx gs+0x18=%#llx "
                    "gate=%#llx gate[0]=%#llx rdi=%#llx rsi=%#llx r14=%#llx\n",
                    (unsigned long long)insnp->rip, (unsigned long long)gs,
                    (unsigned long long)ocerz_ld(gs + 0x18, 8),
                    (unsigned long long)gate,
                    (unsigned long long)(gate ? ocerz_ld(gate, 8) : 0),
                    (unsigned long long)cpu->gpr[OCERZ_RDI],
                    (unsigned long long)cpu->gpr[OCERZ_RSI],
                    (unsigned long long)cpu->gpr[OCERZ_R14]);
            uint64_t fp = cpu->gpr[OCERZ_RBP];
            fprintf(stderr, "ocerz: UD2DUMP bt:");
            for (int d = 0; d < 16 && fp >= 0x300000000ull; d++) {
                fprintf(stderr, " %#llx", (unsigned long long)ocerz_ld(fp + 8, 8));
                uint64_t nf = ocerz_ld(fp, 8);
                if (nf <= fp) break;
                fp = nf;
            }
            fprintf(stderr, "\n");
        }
        return trap_fatal(insnp, "guest UD2 (undefined instruction)");

    case OCERZ_OP_HLT:
        return trap_fatal(insnp, "guest HLT");

    case OCERZ_OP_SYSCALL:
        if (insnp->mode32)
            return ocerz_unimpl(vm, cpu, insnp, "syscall in 32-bit mode");
        if (ocerz_signal_before_syscall(cpu, insnp->rip))
            return OCERZ_STEP_OK;
        cpu->gpr[OCERZ_RCX] = cpu->rip;
        cpu->gpr[OCERZ_R11] = cpu->rflags & 0x3c7fd7ull;
        return ocerz_handle_syscall(vm, cpu);

    default:
        break;
    }

    rc = ocerz_interp_ext(vm, cpu, insnp);
    if (rc == OCERZ_EUNSUP && insnp->op >= OCERZ_OP_SSE_FIRST)
        rc = ocerz_interp_sse(vm, cpu, insnp);
    if (rc == OCERZ_EUNSUP)
        return ocerz_unimpl(vm, cpu, insnp, "no handler");
    return rc;
}
