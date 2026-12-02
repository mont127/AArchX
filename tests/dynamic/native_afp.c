/*
 * Native mode sets FPCR.AH for translated code lazily: a block with SSE
 * arithmetic sets it at its body entry, a crossing into the host clears it,
 * and a callback gives the host its FPCR back.  The guest's own arithmetic must
 * give x86's NaN, the negative default, everywhere: before a host call, inside
 * a callback the host makes (qsort's comparator), after the host has returned,
 * and right after each of many sin calls.  libm runs with the bit as the guest
 * left it, so the host's log(-1) is x86's NaN with the mode on (argv[1]
 * "keep") and arm64's positive one with it off or with libm made to clear it
 * ("clear").  Prints OK.
 */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static volatile double zero = 0.0, minus_one = -1.0;
static uint64_t host_want;
static uint64_t bits(double d) { uint64_t u; memcpy(&u, &d, 8); return u; }
__attribute__((noinline)) static uint64_t guest_nan(void) { return bits(zero / zero); }
__attribute__((noinline)) static uint64_t host_nan(void) { return bits(log(minus_one)); }

static int bad;
static void want(const char *what, uint64_t got, uint64_t expect)
{
    if (got != expect && bad++ < 4)
        printf("%s: %016llx, want %016llx\n", what, (unsigned long long)got, (unsigned long long)expect);
}

static int compare(const void *a, const void *b)
{
    want("guest NaN inside the callback", guest_nan(), 0xfff8000000000000ull);
    want("host NaN from inside the callback", host_nan(), host_want);
    int x = *(const int *)a, y = *(const int *)b;
    return (x > y) - (x < y);
}

int main(int argc, char **argv)
{
    host_want = argc > 1 && !strcmp(argv[1], "keep") ? 0xfff8000000000000ull : 0x7ff8000000000000ull;
    want("guest NaN before", guest_nan(), 0xfff8000000000000ull);
    want("host NaN before", host_nan(), host_want);
    int v[64];
    for (int i = 0; i < 64; i++) v[i] = (i * 37) % 64;
    for (int round = 0; round < 2000 && !bad; round++) {
        qsort(v, 64, sizeof v[0], compare);
        want("guest NaN after the host returned", guest_nan(), 0xfff8000000000000ull);
        want("host NaN after a callback", host_nan(), host_want);
        for (int i = 0; i < 64; i++) v[i] = (i * 37 + round) % 64;
    }
    double s = 0.5;
    for (int i = 0; i < 200000 && !bad; i++) {
        s = sin(s) + 0.5;
        want("guest NaN right after sin", bits(zero / zero), 0xfff8000000000000ull);
    }
    if (!bad)
        printf("OK\n");
    return bad != 0;
}
