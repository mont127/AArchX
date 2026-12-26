/*
 * Thread-local variables of system frameworks opened while the program runs (src/dyld.c, image_first_run).  Only the
 * images started at launch used to have theirs set up; any other's still named libdyld's _tlv_bootstrap_error, which
 * aborts.  VFX is where Skype for Business died; it and what it links hold about 200 of them.  Every one is reached
 * through its descriptor, as compiled code does, on the main thread and on another, which must get its own copy.
 */
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>

#define MAX 4096
static void *g_main[MAX];
static int g_images, g_vars, g_same;

static void *address_of(void *descriptor)
{
    void *r;
    __asm__ volatile("call *(%%rdi)" : "=a"(r) : "D"(descriptor) : "cc", "memory");
    return r;
}

static void *walk(void *second)
{
    int n = 0;
    for (uint32_t i = 0; i < _dyld_image_count(); i++) {
        const struct mach_header_64 *mh = (const void *)_dyld_get_image_header(i);
        const uint8_t *lc = (const uint8_t *)(mh + 1);
        int before = n;
        for (uint32_t c = 0; c < mh->ncmds; c++, lc += ((const struct load_command *)lc)->cmdsize) {
            const struct segment_command_64 *sg = (const void *)lc;
            const struct section_64 *sc = (const void *)(sg + 1);
            for (uint32_t k = 0; sg->cmd == LC_SEGMENT_64 && k < sg->nsects; k++) {
                if ((sc[k].flags & SECTION_TYPE) != S_THREAD_LOCAL_VARIABLES)
                    continue;
                for (uint64_t at = 0; at + 24 <= sc[k].size && n < MAX; at += 24, n++) {
                    volatile char *v = address_of((void *)(sc[k].addr + _dyld_get_image_vmaddr_slide(i) + at));
                    (void)*v;
                    if (!second)
                        g_main[n] = (void *)v;
                    else if (g_main[n] == (void *)v)
                        g_same++;
                }
            }
        }
        if (!second && n > before)
            g_images++;
    }
    g_vars = n;
    return NULL;
}

int main(void)
{
    if (!dlopen("/System/Library/PrivateFrameworks/VFX.framework/VFX", RTLD_NOW) &&
        !dlopen("/System/Library/Frameworks/SceneKit.framework/SceneKit", RTLD_NOW)) {
        printf("no framework to open: %s\n", dlerror());
        return 1;
    }
    walk(NULL);
    int vars = g_vars;
    pthread_t t;
    pthread_create(&t, NULL, walk, &t);
    pthread_join(t, NULL);
    if (g_images < 5 || vars != g_vars || g_same)
        printf("images %d variables %d then %d, shared between threads %d\n", g_images, vars, g_vars, g_same);
    else
        printf("OK\n");
    return 0;
}
