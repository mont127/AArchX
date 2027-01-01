/*
 * NSIsSymbolNameDefined, NSAddImage, NSLinkModule and the rest of dyld's first
 * API, which programs from before 10.5 and the engines that grew out of them
 * still call: Unity 5 asks NSIsSymbolNameDefined for OpenGL's functions as it
 * starts.  Native mode stopped at the first of them by name, and cache mode
 * answered each with 0, so nothing was ever defined and a program that called
 * what NSAddressOfSymbol gave it jumped to 0.
 *
 * Both modes land here, cache mode from libdyld's table (src/dyldapi.c) and
 * native mode from the bridge (src/bridge.c), and the answers are Rosetta's,
 * recorded by the dynamic test nsmodule:
 *
 * - Names carry their leading underscore.  A name is defined when an image that
 *   is loaded exports it, one loaded RTLD_LOCAL too; hints are not used, and a
 *   framework nothing loaded is not searched, which dlsym would load in native
 *   mode.
 * - An NSSymbol is the symbol's address.  An NSModule is the mach_header of the
 *   image, and stays valid, since ocerz unloads nothing: NSUnLinkModule
 *   succeeds and the module's symbols remain.
 * - An NSObjectFileImage is only a name until NSLinkModule loads it: any file
 *   there is will make one, and its symbols and sections answer once it is
 *   linked.  One made from memory must be an x86_64 bundle, and is linked
 *   through a temporary file, which is gone afterwards; each link of it is
 *   another copy.
 * - NSLinkEditError knows nothing but NSLinkEditOtherError.
 */
#include <mach-o/dyld.h>
#include <mach-o/fat.h>
#include <mach-o/loader.h>

#include <dlfcn.h>
#include <libkern/OSByteOrder.h>
#include <limits.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "ocerz/dyld.h"
#include "ocerz/interp.h"
#include "ocerz/mem.h"
#include "ocerz/mode.h"
#include "ocerz/nsmodule.h"
#include "ocerz/vm.h"

typedef struct ObjectFile {
    struct ObjectFile *next;
    char path[PATH_MAX];      /* "" for one made from memory */
    uint64_t bytes, size;     /* that memory */
    uint64_t module;          /* as last linked */
} ObjectFile;

static ObjectFile *g_files;
static pthread_mutex_t g_files_lock = PTHREAD_MUTEX_INITIALIZER;

static ObjectFile *file_for(uint64_t handle)
{
    pthread_mutex_lock(&g_files_lock);
    ObjectFile *f = g_files;
    while (f && (uint64_t)(uintptr_t)f != handle)
        f = f->next;
    pthread_mutex_unlock(&g_files_lock);
    return f;
}

static ObjectFile *file_new(uint64_t out)
{
    ObjectFile *f = calloc(1, sizeof *f);
    if (!f)
        return NULL;
    pthread_mutex_lock(&g_files_lock);
    f->next = g_files;
    g_files = f;
    pthread_mutex_unlock(&g_files_lock);
    if (out)
        ocerz_st(out, 8, (uint64_t)(uintptr_t)f);
    return f;
}

static uint64_t file_destroy(uint64_t handle)
{
    ObjectFile *f = NULL;
    pthread_mutex_lock(&g_files_lock);
    for (ObjectFile **at = &g_files; *at && !f; at = f ? at : &(*at)->next)
        if ((uint64_t)(uintptr_t)*at == handle) {
            f = *at;
            *at = f->next;
        }
    pthread_mutex_unlock(&g_files_lock);
    free(f);
    return f != NULL;
}

static uint64_t file_from_path(const char *path, uint64_t out)
{
    if (!path || access(path, R_OK) != 0)
        return NSObjectFileImageFailure;
    ObjectFile *f = file_new(out);
    if (!f)
        return NSObjectFileImageFailure;
    snprintf(f->path, sizeof f->path, "%s", path);
    return NSObjectFileImageSuccess;
}

/* the x86_64 mach_header_64 in the n bytes at p, a fat file's slice included */
static const struct mach_header_64 *x86_header(const uint8_t *p, uint64_t n)
{
    const struct fat_header *fat = (const void *)p;
    if (n >= sizeof *fat && fat->magic == OSSwapHostToBigInt32(FAT_MAGIC)) {
        const struct fat_arch *arch = (const void *)(fat + 1);
        uint32_t count = OSSwapBigToHostInt32(fat->nfat_arch);
        uint64_t off = 0;
        for (uint32_t i = 0; i < count && !off && (i + 1) * sizeof *arch + sizeof *fat <= n; i++)
            if (arch[i].cputype == (cpu_type_t)OSSwapHostToBigInt32(CPU_TYPE_X86_64))
                off = OSSwapBigToHostInt32(arch[i].offset);
        if (!off || off > n)
            return NULL;
        p += off;
        n -= off;
    }
    const struct mach_header_64 *h = (const void *)p;
    return n >= sizeof *h && h->magic == MH_MAGIC_64 && h->cputype == CPU_TYPE_X86_64 ? h : NULL;
}

static uint64_t file_from_memory(uint64_t bytes, uint64_t size, uint64_t out)
{
    const struct mach_header_64 *h = bytes ? x86_header(ocerz_g2h(bytes), size) : NULL;
    if (!h)
        return NSObjectFileImageFailure;
    if (h->filetype != MH_BUNDLE)
        return NSObjectFileImageInappropriateFile;
    ObjectFile *f = file_new(out);
    if (!f)
        return NSObjectFileImageFailure;
    f->bytes = bytes;
    f->size = size;
    return NSObjectFileImageSuccess;
}

/* dlopen as each mode's own: the initializers run on this thread, and the guest's registers are as they were after */
static uint64_t load(struct OcerzVM *vm, OcerzCPU *cpu, const char *path, int mode, uint64_t caller, uint64_t stack_top)
{
    if (ocerz_mode == OCERZ_MODE_NATIVE)
        return ocerz_dyld_native_dlopen(vm, path, mode, caller, stack_top);
    OcerzCPU saved = *cpu;
    uint64_t mh = ocerz_dlopen_from(vm, path, mode, caller);
    ocerz_cpu_restore_saved(cpu, &saved);
    if (vm->jit_ordered_required)
        cpu->ras_top = 0;
    return mh;
}

static uint64_t link_module(struct OcerzVM *vm, OcerzCPU *cpu, ObjectFile *f, unsigned options, uint64_t caller,
                            uint64_t stack_top)
{
    if (!f)
        return 0;
    int mode = (options & NSLINKMODULE_OPTION_BINDNOW ? RTLD_NOW : RTLD_LAZY) |
               (options & NSLINKMODULE_OPTION_PRIVATE ? RTLD_LOCAL : RTLD_GLOBAL);
    if (f->path[0]) {
        f->module = load(vm, cpu, f->path, mode, caller, stack_top);
        return f->module;
    }
    const char *tmp = getenv("TMPDIR");
    char path[PATH_MAX];
    snprintf(path, sizeof path, "%s/NSCreateObjectFileImageFromMemory-XXXXXXXX", tmp && tmp[0] ? tmp : "/tmp");
    int fd = mkstemp(path);
    if (fd < 0)
        return 0;
    const uint8_t *p = ocerz_g2h(f->bytes);
    uint64_t done = 0;
    ssize_t n = 1;
    while (done < f->size && n > 0)
        if ((n = write(fd, p + done, f->size - done)) > 0)
            done += (uint64_t)n;
    close(fd);
    if (done == f->size)
        f->module = load(vm, cpu, path, mode, caller, stack_top);
    unlink(path);
    return f->module;
}

static uint64_t section_data(uint64_t mh, const char *segment, const char *section, uint64_t size_out)
{
    if (!mh || !segment || !section)
        return 0;
    const struct mach_header_64 *h = ocerz_g2h(mh);
    const uint8_t *lc = (const uint8_t *)(h + 1);
    uint64_t addr = 0, size = 0, text = 0;
    for (uint32_t i = 0; i < h->ncmds; i++, lc += ((const struct load_command *)lc)->cmdsize) {
        const struct segment_command_64 *s = (const void *)lc;
        if (s->cmd != LC_SEGMENT_64)
            continue;
        if (!strncmp(s->segname, SEG_TEXT, sizeof s->segname))
            text = s->vmaddr;
        const struct section_64 *sec = (const void *)(s + 1);
        for (uint32_t k = 0; k < s->nsects && !addr; k++)
            if (!strncmp(sec[k].segname, segment, sizeof sec[k].segname) &&
                !strncmp(sec[k].sectname, section, sizeof sec[k].sectname)) {
                addr = sec[k].addr;
                size = sec[k].size;
            }
    }
    if (!addr)
        return 0;
    if (size_out)
        ocerz_st(size_out, 8, size);
    return addr - text + mh;
}

static uint64_t add_image(struct OcerzVM *vm, OcerzCPU *cpu, const char *path, uint32_t options, uint64_t caller,
                          uint64_t stack_top)
{
    if (!path)
        return 0;
    uint64_t mh = ocerz_dyld_loaded_library(path, (options & NSADDIMAGE_OPTION_MATCH_FILENAME_BY_INSTALLNAME) != 0);
    if (mh || (options & NSADDIMAGE_OPTION_RETURN_ONLY_IF_LOADED))
        return mh;
    mh = load(vm, cpu, path, RTLD_LAZY | RTLD_GLOBAL, caller, stack_top);
    if (!mh && !vm->exited && !(options & NSADDIMAGE_OPTION_RETURN_ON_ERROR)) {
        fprintf(stderr, "ocerz: NSAddImage(\"%s\"): image not found\n", path);
        signal(SIGABRT, SIG_DFL);   /* as dyld ends a program that did not ask for errors */
        abort();
    }
    return mh;
}

static uint64_t module_path(uint64_t module)
{
    uint64_t path = 0;
    return module && ocerz_dyld_image_holding(module, &path) == module ? path : 0;
}

uint64_t ocerz_nsmodule(struct OcerzVM *vm, OcerzCPU *cpu, enum OcerzNs fn, const uint64_t a[4],
                        uint64_t caller, uint64_t stack_top)
{
    const char *s0 = a[0] ? ocerz_g2h(a[0]) : NULL, *s1 = a[1] ? ocerz_g2h(a[1]) : NULL;
    ObjectFile *f;
    switch (fn) {
    case OCERZ_NS_CREATE_FROM_FILE:
        return file_from_path(s0, a[1]);
    case OCERZ_NS_CREATE_FROM_MEMORY:
        return file_from_memory(a[0], a[1], a[2]);
    case OCERZ_NS_DESTROY:
        return file_destroy(a[0]);
    case OCERZ_NS_IS_DEFINED_IN_FILE:
        f = file_for(a[0]);
        return f && f->module && s1 && ocerz_dyld_image_symbol(f->module, s1) != 0;
    case OCERZ_NS_SECTION_DATA:
        f = file_for(a[0]);
        return f ? section_data(f->module, s1, a[2] ? ocerz_g2h(a[2]) : NULL, a[3]) : 0;
    case OCERZ_NS_NAME_OF_MODULE:
    case OCERZ_NS_LIBRARY_NAME:
        return module_path(a[0]);
    case OCERZ_NS_LINK:
        return link_module(vm, cpu, file_for(a[0]), (unsigned)a[2], caller, stack_top);
    case OCERZ_NS_UNLINK:
        return module_path(a[0]) != 0;
    case OCERZ_NS_IS_DEFINED:
    case OCERZ_NS_IS_DEFINED_HINT:
        return s0 && ocerz_dyld_flat_symbol(s0) != 0;
    case OCERZ_NS_BIND:
    case OCERZ_NS_BIND_HINT:
        return s0 ? ocerz_dyld_flat_symbol(s0) : 0;
    case OCERZ_NS_IS_DEFINED_IN_IMAGE:
        return s1 && ocerz_dyld_image_symbol(a[0], s1) != 0;
    case OCERZ_NS_LOOKUP_IN_MODULE:
    case OCERZ_NS_LOOKUP_IN_IMAGE:
        return s1 ? ocerz_dyld_image_symbol(a[0], s1) : 0;
    case OCERZ_NS_ADDRESS:
        return a[0];
    case OCERZ_NS_MODULE_FOR_SYMBOL:
        return a[0] ? ocerz_dyld_image_holding(a[0], NULL) : 0;
    case OCERZ_NS_LINKEDIT_ERROR:
        if (a[0])
            ocerz_st(a[0], 4, NSLinkEditOtherError);
        if (a[1])
            ocerz_st(a[1], 4, 0);
        if (a[2])
            ocerz_st(a[2], 8, 0);
        if (a[3])
            ocerz_st(a[3], 8, 0);
        return 0;
    case OCERZ_NS_ADD_LIBRARY:
    case OCERZ_NS_ADD_LIBRARY_SEARCHING:
        return s0 && load(vm, cpu, s0, RTLD_LAZY | RTLD_GLOBAL, caller, stack_top) != 0;
    case OCERZ_NS_ADD_IMAGE:
        return add_image(vm, cpu, s0, (uint32_t)a[1], caller, stack_top);
    }
    return 0;
}
