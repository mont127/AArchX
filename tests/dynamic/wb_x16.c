/*
 * In the Wine layout a base register's host address is settled once per block
 * and reused by the accesses after it (wine_base_ea in src/jit.c).  The
 * address is kept in x16 when the block leaves x16 free, so that the
 * rip-relative operands between two accesses, which load their own address
 * into the JIT's other scratch register, do not throw it away.  These
 * functions put rip-relative loads between accesses on one base, and are
 * called with a base below 12 GB (in the low window) and above it (malloc),
 * in both orders, so each side is first seen at translation and then taken
 * through the guard's other arm.  nested keeps three pushed registers across
 * such accesses, and loop2 walks two arrays whose bases a loop keeps in
 * registers of their own, x16 among them, beside a third base used around a
 * rip-relative load.  Link it as Wine's loader is.  Prints OK.
 */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

uint64_t mixed(uint64_t *base);
uint64_t nested(uint64_t *base, uint64_t *saved);
double fp_mixed(double *base);
uint64_t loop2(uint64_t *a, uint64_t *b, uint64_t *ctx, uint64_t n);

__asm__(
    ".text\n"
    ".p2align 4\n"
    "_mixed:\n"
    "    mov rax, [rdi + 8]\n"
    "    mov rcx, [rip + Lk1]\n"
    "    add rax, [rdi + 16]\n"
    "    xor rax, rcx\n"
    "    mov rdx, [rip + Lk2]\n"
    "    add rax, [rdi + 24]\n"
    "    imul rax, rdx\n"
    "    mov [rdi + 32], rax\n"
    "    add rax, [rdi]\n"
    "    ret\n"
    ".p2align 4\n"
    "_nested:\n"
    "    push rbx\n"
    "    push r12\n"
    "    push r13\n"
    "    mov rbx, 0x1111\n"
    "    mov r12, 0x2222\n"
    "    mov r13, 0x3333\n"
    "    mov rax, [rdi + 8]\n"
    "    add rax, [rip + Lk1]\n"
    "    add rbx, [rdi + 16]\n"
    "    add r12, [rip + Lk2]\n"
    "    add r12, [rdi + 24]\n"
    "    add r13, [rdi + 32]\n"
    "    mov [rsi], rbx\n"
    "    mov [rsi + 8], r12\n"
    "    mov [rsi + 16], r13\n"
    "    add rax, rbx\n"
    "    add rax, [rdi]\n"
    "    pop r13\n"
    "    pop r12\n"
    "    pop rbx\n"
    "    ret\n"
    ".p2align 4\n"
    "_fp_mixed:\n"
    "    movsd xmm0, [rdi]\n"
    "    mulsd xmm0, [rip + Lf1]\n"
    "    addsd xmm0, [rdi + 8]\n"
    "    mulsd xmm0, [rip + Lf2]\n"
    "    addsd xmm0, [rdi + 16]\n"
    "    movsd [rdi + 24], xmm0\n"
    "    ret\n"
    ".p2align 4\n"
    "_loop2:\n"
    "    xor eax, eax\n"
    "Lloop2:\n"
    "    mov r8, [rdi + 8*rcx - 8]\n"
    "    add r8, [rsi + 8*rcx - 8]\n"
    "    add r8, [rdx + 8]\n"
    "    add r8, [rip + Lk1]\n"
    "    mov r9, [rdi + 8*rcx - 16]\n"
    "    add r9, [rsi + 8*rcx - 16]\n"
    "    xor r8, [rdx + 24]\n"
    "    mov [rdx + 16], r8\n"
    "    add rax, r8\n"
    "    add rax, r9\n"
    "    sub rcx, 1\n"
    "    cmp rcx, 1\n"
    "    ja Lloop2\n"
    "    ret\n"
    ".p2align 3\n"
    "Lk1: .quad 0x123456789abcdef1\n"
    "Lk2: .quad 0x0fedcba987654321\n"
    "Lf1: .double 1.5\n"
    "Lf2: .double 0.25\n");

static int bad;

static uint64_t mixed_ref(uint64_t *b)
{
    uint64_t rax = b[1] + b[2];
    rax ^= 0x123456789abcdef1ull;
    rax += b[3];
    rax *= 0x0fedcba987654321ull;
    return rax + b[0];
}

static int check_one(uint64_t *b, double *d, long round)
{
    for (int k = 0; k < 5; k++)
        b[k] = (uint64_t)(round * 0x9e3779b97f4a7c15ull) + (uint64_t)k * 77;
    uint64_t want = mixed_ref(b);
    uint64_t want_store = want - b[0];
    uint64_t got = mixed(b);
    if (got != want || b[4] != want_store)
        return 1;

    for (int k = 0; k < 5; k++)
        b[k] = (uint64_t)round + (uint64_t)k * 1000;
    uint64_t saved[3] = { 0, 0, 0 };
    uint64_t rbx_want = 0x1111 + b[2], r12_want = 0x2222 + 0x0fedcba987654321ull + b[3], r13_want = 0x3333 + b[4];
    uint64_t nwant = b[1] + 0x123456789abcdef1ull + rbx_want + b[0];
    uint64_t rbx, r12, r13, ngot;
    __asm__ volatile("mov rbx, 0xb0b0\n mov r12, 0xc1c1\n mov r13, 0xd2d2\n"
                     "call _nested\n"
                     "mov %1, rbx\n mov %2, r12\n mov %3, r13\n"
                     : "=a"(ngot), "=r"(rbx), "=r"(r12), "=r"(r13)
                     : "D"(b), "S"(saved)
                     : "rbx", "r12", "r13", "rcx", "rdx", "r8", "r9", "r10", "r11", "memory");
    if (ngot != nwant || saved[0] != rbx_want || saved[1] != r12_want || saved[2] != r13_want ||
        rbx != 0xb0b0 || r12 != 0xc1c1 || r13 != 0xd2d2)
        return 2;

    d[0] = (double)round;
    d[1] = 3.0;
    d[2] = -1.25;
    double dw = ((d[0] * 1.5 + d[1]) * 0.25) + d[2];
    if (fp_mixed(d) != dw || d[3] != dw)
        return 3;

    uint64_t *a = b + 8, *c = b + 8 + 40, *ctx = b + 8 + 80;
    for (int k = 0; k < 40; k++) {
        a[k] = (uint64_t)round * 3 + (uint64_t)k;
        c[k] = (uint64_t)k * 0x10001;
    }
    ctx[1] = (uint64_t)round;
    ctx[3] = 0x5555;
    uint64_t lw = 0, last = 0;
    for (uint64_t i = 40; i > 1; i--) {
        uint64_t r8 = a[i - 1] + c[i - 1] + ctx[1] + 0x123456789abcdef1ull;
        uint64_t r9 = a[i - 2] + c[i - 2];
        r8 ^= ctx[3];
        last = r8;
        lw += r8 + r9;
    }
    if (loop2(a, c, ctx, 40) != lw || ctx[2] != last)
        return 4;
    return 0;
}

int main(void)
{
    char *low = mmap((void *)0x30000000, 1 << 16, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0);
    char *high = malloc(1 << 16);
    if (low == MAP_FAILED || !high) {
        puts("no memory");
        return 1;
    }
    char *order[2][2] = { { low, high }, { high, low } };
    for (int o = 0; o < 2; o++)
        for (long round = 0; round < 200000; round++) {
            char *m = order[o][round < 100000 ? 0 : 1];
            int rc = check_one((uint64_t *)(m + 1024 * (round & 7)), (double *)(m + 16384), round);
            if (rc && bad++ < 5)
                printf("bad: check %d, %s base, order %d, round %ld\n", rc, m == low ? "low" : "high", o, round);
        }
    puts(bad ? "BAD" : "OK");
    return bad != 0;
}
