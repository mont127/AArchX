/*
 * A fault in the first 12 GB belongs to the program, whatever the host process has at the same address
 * (src/syscall.c, ocerz_host_region_is_device).  From 0x180000000 up that is the host's own arm64 shared
 * cache, which must not be shown to the program in place of its page.  At addresses on both sides of
 * that line: a page is filled and protected, and the read must reach the handler and then find the data
 * that was there; a page never mapped must fault too, and hold zeroes once the handler has mapped it.
 * Prints each outcome, against Rosetta.
 */
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>

#define PAGE 0x4000

static uint8_t *g_page;
static volatile int g_faults, g_unmapped;

static void on_fault(int sig, siginfo_t *si, void *uc)
{
    (void)sig; (void)uc;
    g_faults++;
    if ((uint8_t *)si->si_addr < g_page || (uint8_t *)si->si_addr >= g_page + PAGE)
        g_faults += 100;
    if (g_unmapped)
        mmap(g_page, PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0);
    else
        mprotect(g_page, PAGE, PROT_READ | PROT_WRITE);
}

static int all_are(const uint8_t *p, uint8_t want)
{
    for (int i = 0; i < PAGE; i++)
        if (p[i] != want)
            return 0;
    return 1;
}

int main(void)
{
    static const uint64_t at[] = { 0x90000000ull, 0x170000000ull, 0x190000000ull, 0x1c0000000ull,
                                   0x250000000ull, 0x2a0000000ull, 0x2f0200000ull };
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = on_fault;
    sa.sa_flags = SA_SIGINFO;
    sigaction(SIGSEGV, &sa, NULL);
    sigaction(SIGBUS, &sa, NULL);

    for (unsigned i = 0; i < sizeof at / sizeof at[0]; i++) {
        g_page = mmap((void *)at[i], PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0);
        if (g_page != (void *)at[i]) {
            printf("%#llx not mapped\n", (unsigned long long)at[i]);
            continue;
        }
        memset(g_page, 0x5a, PAGE);
        g_faults = g_unmapped = 0;
        mprotect(g_page, PAGE, PROT_NONE);
        uint8_t first = *(volatile uint8_t *)(g_page + 0x123);
        printf("%#llx protected: faults %d read %02x data %s\n", (unsigned long long)at[i], g_faults, first,
               all_are(g_page, 0x5a) ? "kept" : "lost");

        munmap(g_page, PAGE);
        g_page += 0x100000;
        g_faults = 0;
        g_unmapped = 1;
        first = *(volatile uint8_t *)(g_page + 0x456);
        printf("%#llx unmapped: faults %d read %02x data %s\n", (unsigned long long)at[i], g_faults, first,
               all_are(g_page, 0) ? "zero" : "not zero");
        munmap(g_page, PAGE);
    }
    return 0;
}
