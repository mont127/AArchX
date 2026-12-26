/* ENTER, which Apple's JPEG code on macOS 27 begins its inner functions with.
 *
 * Each form runs often enough to be translated: frame sizes on both sides of
 * 4096, nesting levels 0 to 3 and one above 31 (only the low five bits count).
 * For each the pushed slots, the new rbp and the new rsp
 * are folded into one number; levels above 1 copy frame pointers out of the
 * frame rbp points at.  Then the push faults: rsp stands at the bottom of a
 * mapped page, the handler must see rsp and rbp as they were before the
 * instruction, and once it has mapped the page below, the instruction runs
 * whole.  Goldens come from the native binary.  Rosetta stops on a fault in a
 * nested form and on the 16-bit form, so neither is here.
 */
#include "gsys.h"

#define SYS_sigaction   46
#define SYS_sigaltstack 53
#define SYS_mprotect    74
#define SIGSEGV 11
#define SIGBUS  10
#define PG 16384

struct k_sigaction { g_u64 handler, tramp; g_u32 mask, flags; };
struct g_sigaltstack { g_u64 ss_sp, ss_size; g_i64 ss_flags; };

__asm__(
    ".text\n"
    ".globl _sig_tramp\n"
    "_sig_tramp:\n"
    "    pushq %rbp\n    movq %rsp, %rbp\n    movq %r8, %rbx\n    movq %r9, %r12\n"
    "    movq %rdi, %rax\n    movl %edx, %edi\n    movq %rcx, %rsi\n    movq %r8, %rdx\n    callq *%rax\n"
    "    movq %rbx, %rdi\n    movl $0x1e, %esi\n    movq %r12, %rdx\n    movl $0x20000b8, %eax\n    syscall\n    ud2\n");
extern void sig_tramp(void);

static g_u64 g_stack[4096] __attribute__((aligned(16)));
static volatile g_u64 g_lo, g_nfault, g_rsp, g_rbp;

/* rsp and rbp in a ucontext: uc_mcontext is its seventh word, and there the exception state's two words come first */
static void handler(int signo, void *info, void *uc)
{
    (void)signo; (void)info;
    g_u64 *mc = (g_u64 *)((g_u64 *)uc)[6];
    g_nfault++;
    g_rbp = mc[2 + 6];
    g_rsp = mc[2 + 7];
    g_syscall3(SYS(SYS_mprotect), (g_i64)g_lo, PG, PROT_READ | PROT_WRITE);
}

#define FORM(name, insn)                                                                        \
    static g_u64 name(g_u64 sp, g_u64 bp, g_u64 *nsp, g_u64 *nbp)                                \
    {                                                                                           \
        g_u64 flags;                                                                            \
        __asm__ volatile(                                                                       \
            "movq %%rsp, %%r14\n\t" "movq %%rbp, %%r15\n\t"                                     \
            "movq %[sp], %%rsp\n\t" "movq %[bp], %%rbp\n\t"                                     \
            "xorl %%ecx, %%ecx\n\t" "cmpl $3, %%ecx\n\t" insn "\n\t" "movq %%rsp, %%r12\n\t" "movq %%rbp, %%r13\n\t"    \
            "movq %%r14, %%rsp\n\t" "movq %%r15, %%rbp\n\t" "pushfq\n\t" "popq %%rcx\n\t"       \
            : "=c"(flags) : [sp] "a"(sp), [bp] "d"(bp) : "r12", "r13", "r14", "r15", "cc", "memory"); \
        __asm__ volatile("movq %%r12, %0\n\tmovq %%r13, %1" : "=r"(*nsp), "=r"(*nbp));          \
        return flags & 0x8d5;                                                                   \
    }

FORM(f0, "enter $0, $0")
FORM(f32, "enter $32, $0")
FORM(f4095, "enter $4095, $0")
FORM(f4096, "enter $4096, $0")
FORM(f9000, "enter $9000, $0")
FORM(l1, "enter $16, $1")
FORM(l2, "enter $16, $2")
FORM(l3, "enter $48, $3")
FORM(l34, "enter $8, $34")

typedef g_u64 (*form)(g_u64, g_u64, g_u64 *, g_u64 *);
static const form forms[] = { f0, f32, f4095, f4096, f9000, l1, l2, l3, l34 };
static const char *const names[] = { "0,0", "32,0", "4095,0", "4096,0", "9000,0", "16,1", "16,2", "48,3", "8,34" };

int main(void)
{
    g_u64 base = (g_u64)g_stack;
    for (unsigned f = 0; f < sizeof forms / sizeof forms[0]; f++) {
        g_u64 acc = 0;
        for (unsigned k = 0; k < 400; k++) {
            for (unsigned i = 2000; i < 2100; i++)
                g_stack[i] = i * 0x0101010101ul + k;
            g_u64 sp = base + 8 * (2060 + k % 7), bp = base + 8 * (2080 + k % 5), nsp = 0, nbp = 0;
            g_u64 flags = forms[f](sp, bp, &nsp, &nbp);
            acc = acc * 31 + (sp - nsp);
            acc = acc * 31 + (sp - nbp);
            acc = acc * 31 + flags;
            for (unsigned i = 2000; i < 2100; i++) {
                g_u64 v = g_stack[i];
                if (v - base < sizeof g_stack)
                    v -= base;
                acc = acc * 31 + v;
            }
        }
        g_puts("enter "); g_puts(names[f]); g_puts(" "); g_puthex64(acc);
    }

    static char alt[65536] __attribute__((aligned(16)));
    struct g_sigaltstack ss = { (g_u64)alt, sizeof alt, 0 };
    g_syscall3(SYS(SYS_sigaltstack), (g_i64)&ss, 0, 0);
    struct k_sigaction sa = { (g_u64)&handler, (g_u64)&sig_tramp, 0, 0x41 };
    g_syscall3(SYS(SYS_sigaction), SIGSEGV, (g_i64)&sa, 0);
    g_syscall3(SYS(SYS_sigaction), SIGBUS, (g_i64)&sa, 0);
    g_u64 map = (g_u64)sys_mmap(0, 4 * PG, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0);
    g_u64 lo = (map + PG - 1) & ~(g_u64)(PG - 1), hi = lo + PG;
    g_lo = lo;
    for (unsigned f = 0; f < 5; f++) {
        g_u64 bp = hi + 1024, nsp = 0, nbp = 0, sp = hi;
        for (unsigned i = 0; i < 256; i++)
            ((g_u64 *)hi)[i] = i;
        g_nfault = g_rsp = g_rbp = 0;
        g_syscall3(SYS(SYS_mprotect), (g_i64)lo, PG, 0);
        forms[f](sp, bp, &nsp, &nbp);
        g_puts("fault "); g_puts(names[f]);
        g_puts(g_nfault == 1 ? " once" : " COUNT WRONG");
        g_puts(g_rsp == sp && g_rbp == bp ? ", registers exact" : ", REGISTERS WRONG");
        g_puts(", rsp -"); g_putu64_nonl(sp - nsp);
        g_puts(" rbp -"); g_putu64_nonl(sp - nbp);
        g_puts(*(g_u64 *)(sp - 8) == bp ? ", frame linked\n" : ", FRAME WRONG\n");
    }
    return 0;
}
