/*
 * dyld's first API, NSModule and NSSymbol: what a program written before
 * dlopen came to macOS looks symbols up and loads bundles with.
 */
#ifndef OCERZ_NSMODULE_H
#define OCERZ_NSMODULE_H

#include "ocerz/cpu.h"

struct OcerzVM;

/* in the order of libdyld's table, +0x90 to +0x138 (tools/dyldslots.sh) */
enum OcerzNs {
    OCERZ_NS_CREATE_FROM_FILE,
    OCERZ_NS_CREATE_FROM_MEMORY,
    OCERZ_NS_DESTROY,
    OCERZ_NS_IS_DEFINED_IN_FILE,
    OCERZ_NS_SECTION_DATA,
    OCERZ_NS_NAME_OF_MODULE,
    OCERZ_NS_LIBRARY_NAME,
    OCERZ_NS_LINK,
    OCERZ_NS_UNLINK,
    OCERZ_NS_IS_DEFINED,
    OCERZ_NS_IS_DEFINED_HINT,
    OCERZ_NS_IS_DEFINED_IN_IMAGE,
    OCERZ_NS_BIND,
    OCERZ_NS_BIND_HINT,
    OCERZ_NS_LOOKUP_IN_MODULE,
    OCERZ_NS_LOOKUP_IN_IMAGE,
    OCERZ_NS_ADDRESS,
    OCERZ_NS_MODULE_FOR_SYMBOL,
    OCERZ_NS_LINKEDIT_ERROR,
    OCERZ_NS_ADD_LIBRARY,
    OCERZ_NS_ADD_LIBRARY_SEARCHING,
    OCERZ_NS_ADD_IMAGE,
};

/* fn's answer for the guest arguments a; caller and stack_top are dlopen's (ocerz/dyld.h) */
uint64_t ocerz_nsmodule(struct OcerzVM *vm, OcerzCPU *cpu, enum OcerzNs fn, const uint64_t a[4],
                        uint64_t caller, uint64_t stack_top);

#endif
