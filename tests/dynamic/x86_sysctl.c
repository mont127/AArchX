/*
 * The x86 CPU sysctls an x86_64 process sees under Rosetta - hw.optional.* and
 * machdep.cpu.*, by name and through sysctlnametomib() - which must agree with
 * CPUID.  The arm64 kernel has none of these nodes, so passed through, every
 * one of them failed with ENOENT, as did the clock speeds, which Rosetta
 * answers in 8 bytes by name and 4 by the legacy mib.
 */
#include <errno.h>
#include <mach-o/arch.h>
#include <mach/mach.h>
#include <cpuid.h>
#include <stdio.h>
#include <string.h>
#include <sys/sysctl.h>

static int get(const char *n)
{
    int v = -1;
    size_t s = sizeof v;
    return sysctlbyname(n, &v, &s, NULL, 0) ? -2 : v;
}

int main(void)
{
    unsigned a, b, c, d;
    __cpuid(1, a, b, c, d);
    struct { const char *n; int bit; unsigned reg; } m[] = {
        { "hw.optional.sse2", 26, d },           { "hw.optional.sse3", 0, c },
        { "hw.optional.supplementalsse3", 9, c }, { "hw.optional.sse4_1", 19, c },
        { "hw.optional.sse4_2", 20, c },         { "hw.optional.aes", 25, c },
        { "hw.optional.avx1_0", 28, c },         { "hw.optional.f16c", 29, c },
    };
    for (unsigned i = 0; i < sizeof m / sizeof m[0]; i++) {
        int want = (int)((m[i].reg >> m[i].bit) & 1), got = get(m[i].n);
        if (got != want) {
            printf("BAD %s=%d but CPUID says %d\n", m[i].n, got, want);
            return 1;
        }
    }
    if (get("hw.optional.x86_64") != 1) {
        printf("BAD hw.optional.x86_64\n");
        return 2;
    }
    char f[512] = { 0 };
    size_t fs = sizeof f - 1;
    if (sysctlbyname("machdep.cpu.features", f, &fs, NULL, 0) != 0 || !strstr(f, "SSE2") ||
        ((c >> 20) & 1) != (strstr(f, "SSE4.2") != NULL)) {
        printf("BAD machdep.cpu.features '%s'\n", f);
        return 3;
    }
    int mib[8], iv = -1;
    size_t ml = 8, is = sizeof iv;
    if (sysctlnametomib("hw.optional.sse4_1", mib, &ml) != 0 ||
        sysctl(mib, (unsigned)ml, &iv, &is, NULL, 0) != 0 || iv != (int)((c >> 19) & 1)) {
        printf("BAD sysctlnametomib path: %d\n", iv);
        return 4;
    }
    static const struct { const char *name; int mib; unsigned long long hz; } clock[] = {
        { "hw.cpufrequency", HW_CPU_FREQ, 2400000000ull }, { "hw.busfrequency", HW_BUS_FREQ, 100000000ull },
        { "hw.cpufrequency_max", 0, 2400000000ull },       { "hw.busfrequency_min", 0, 100000000ull },
    };
    for (unsigned i = 0; i < sizeof clock / sizeof clock[0]; i++) {
        unsigned long long hz = ~0ull;
        unsigned hz32 = 0;
        size_t l = sizeof hz;
        if (sysctlbyname(clock[i].name, &hz, &l, NULL, 0) != 0 || l != 8 || hz != clock[i].hz) {
            printf("BAD %s: %llu in %zu bytes\n", clock[i].name, hz, l);
            return 5;
        }
        int old[2] = { CTL_HW, clock[i].mib };
        l = sizeof hz32;
        if (clock[i].mib && (sysctl(old, 2, &hz32, &l, NULL, 0) != 0 || l != 4 || hz32 != clock[i].hz)) {
            printf("BAD %s by its mib: %u in %zu bytes\n", clock[i].name, hz32, l);
            return 6;
        }
    }
    int page = 0;
    size_t pl = sizeof page, sl = 2;
    if (sysctlbyname("hw.pagesize", &page, &pl, NULL, 0) != 0 || pl != 4 || page != 4096) {
        printf("BAD hw.pagesize in 4 bytes: %d, %zu\n", page, pl);
        return 7;
    }
    if (sysctlbyname("hw.cpufrequency", &page, &sl, NULL, 0) != -1 || errno != ENOMEM || sl != 0) {
        printf("BAD short buffer: errno %d, length %zu\n", errno, sl);
        return 8;
    }
    /* host_info names the processor as well, and NXGetLocalArchInfo believes it */
    host_basic_info_data_t basic;
    mach_msg_type_number_t n = HOST_BASIC_INFO_COUNT;
    int arch[2] = { 0, 0 };
    mach_msg_type_number_t na = 2;
    if (host_info(mach_host_self(), HOST_BASIC_INFO, (host_info_t)&basic, &n) != 0 || basic.cpu_type != CPU_TYPE_X86 ||
        basic.cpu_subtype != CPU_SUBTYPE_X86_ARCH1 || basic.max_cpus < 1 || basic.max_mem < 1u << 30 ||
        host_info(mach_host_self(), HOST_PREFERRED_USER_ARCH, arch, &na) != 0 || arch[0] != CPU_TYPE_X86) {
        printf("BAD host_info: type %d subtype %d, prefers %d\n", basic.cpu_type, basic.cpu_subtype, arch[0]);
        return 9;
    }
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    const NXArchInfo *local = NXGetLocalArchInfo();
    if (!local || strcmp(local->name, "i486") != 0) {
        printf("BAD NXGetLocalArchInfo: %s\n", local ? local->name : "none");
        return 10;
    }
    printf("OK\n");
    return 0;
}
