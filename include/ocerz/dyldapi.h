/*
 * The dyld runtime API shim: the entry points libdyld's trampolines dispatch
 * through.
 */
#ifndef OCERZ_DYLDAPI_H
#define OCERZ_DYLDAPI_H

#include "ocerz/cpu.h"

#define OCERZ_DYLDAPI_LO 0x00000000dda00000ull
#define OCERZ_DYLDAPI_HI 0x00000000dda10000ull
#define OCERZ_BRIDGE_OFF 0x8000

struct OcerzVM;
struct OcerzCache;

int ocerz_dyldapi_setup(struct OcerzCache *cache);
int ocerz_dyldapi_dispatch(struct OcerzVM *vm, OcerzCPU *cpu);
void ocerz_dyldapi_run_image_loads(struct OcerzVM *vm, uint64_t mh, uint64_t stack_top);
void ocerz_dyldapi_register_image(uint64_t mh, const char *path);
void ocerz_dyldapi_register_cache_image(uint64_t mh);
int ocerz_dyldapi_cache_image_loaded(uint64_t mh);
int ocerz_dyldapi_loaded_images(const uint64_t **mh);
uint64_t ocerz_dyldapi_image_holding(uint64_t addr, uint64_t *path);
/* NSVersionOfLinkTimeLibrary and NSVersionOfRunTimeLibrary, in both modes */
int32_t ocerz_dyldapi_link_time_version(const char *library_name);
int32_t ocerz_dyldapi_runtime_version(const char *library_name);
int ocerz_dylib_dep_delayed(const uint8_t *lc);
void ocerz_dyldapi_notify_added(struct OcerzVM *vm, uint64_t stack_top);
void ocerz_dyldapi_objc_map_one(struct OcerzVM *vm, uint64_t mh);
uint64_t ocerz_dyldapi_canonical_selector(const char *name);
int ocerz_dyldapi_memfn(uint64_t rip);
const void *ocerz_dyldapi_leaf_entry(uint64_t rip, int *writes);
void ocerz_dyldapi_dump_method(uint64_t cls, const char *sel);

#endif
