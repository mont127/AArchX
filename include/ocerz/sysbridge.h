/*
 * The libSystem functions native mode answers itself because no generic
 * crossing can: the variadic file and IPC calls whose optional argument is
 * fixed, memory mapping, non-local jumps and process creation.
 *
 * Each function here is the handler of a special record in the libSystem
 * database (apidb.h), entered the way every special is: the guest has just made
 * a System V call, its arguments are in the x86 registers and on its stack
 * above the return address, and the handler consumes that return address and
 * leaves its result in rax through ocerz_bridge_return, then lets any pending
 * guest signal in through ocerz_bridge_settle.  The functions that can fail the
 * POSIX way leave the host's errno as the call they made left it.  The guest
 * does not read that variable: its errno lives in a slot of its own thread
 * block (OCERZ_ERRNO_SLOT, dyld.h), because ocerz's own code changes the host's
 * between any two guest instructions, and src/vdylib.c copies the slot into
 * the host's errno on the way into every handler and back out on the way out.
 *
 * src/sysbridge.c says what each group does, where it takes ocerz's own
 * implementation rather than the host's, and what it refuses.
 */
#ifndef OCERZ_SYSBRIDGE_H
#define OCERZ_SYSBRIDGE_H

#include "ocerz/types.h"
#include "ocerz/cpu.h"
#include <pthread.h>

struct OcerzVM;

int ocerz_sys_open(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_open_nocancel(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_openat(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_openat_nocancel(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_open_dprotected_np(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_openat_dprotected_np(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_guarded_open_np(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_guarded_open_dprotected_np(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fcntl(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fcntl_nocancel(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_ioctl(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sem_open(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_shm_open(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_semctl(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_ulimit(struct OcerzVM *vm, OcerzCPU *cpu);

int ocerz_sys_mmap(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_munmap(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_mprotect(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_madvise(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_vm_allocate(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_vm_deallocate(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_vm_protect(struct OcerzVM *vm, OcerzCPU *cpu);

int ocerz_sys_setjmp(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys__setjmp(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sigsetjmp(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_longjmp(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys__longjmp(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_siglongjmp(struct OcerzVM *vm, OcerzCPU *cpu);

int ocerz_sys_fork(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_syscall(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_execve(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_execv(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_execvp(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_execvP(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_execl(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_execle(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_execlp(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_posix_spawn(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_posix_spawnp(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_system(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_popen(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pclose(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_key_create(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_key_delete(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_key_init_np(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_dispatch_main(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_glob(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_udivti3(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_umodti3(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_udivmodti4(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_divti3(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_modti3(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_clzti2(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fixdfti(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fixsfti(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fixunsdfti(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fixunssfti(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_feclearexcept(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_feraiseexcept(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fetestexcept(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fegetexceptflag(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fesetexceptflag(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fegetround(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fesetround(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fegetenv(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_fesetenv(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_feholdexcept(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_feupdateenv(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_globfree(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_mach_vm_region(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_vm_region_64(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_setspecific(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_getspecific(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_create(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_exit(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_testcancel(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_cancel(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_setcancelstate(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_setcanceltype(struct OcerzVM *vm, OcerzCPU *cpu);
/*
 * The length of one bridged call that waits in the kernel, during which the host may cancel the thread: open puts
 * a cleanup record of ocerz's on the thread's list and enables the host's cancel state, close undoes both
 * (sysbridge.c, "Thread cancellation").  ocerz_sys_cancel_enabled is the guest's own cancel state.
 */
struct OcerzCancelScope {
    struct __darwin_pthread_handler_rec rec;
    struct OcerzVM *vm;
    OcerzCPU *cpu;
};
int ocerz_sys_cancel_enabled(void);
void ocerz_sys_cancel_open(struct OcerzVM *vm, OcerzCPU *cpu, struct OcerzCancelScope *s);
void ocerz_sys_cancel_close(struct OcerzCancelScope *s);
int ocerz_sys_mach_vm_map(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_mach_vm_remap(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_get_stackaddr_np(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_pthread_get_stacksize_np(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_getpagesize(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sysconf(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_host_page_size(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sysctl(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sysctlbyname(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sysctlnametomib(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_uname(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_host_info(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sandbox_check(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sandbox_init(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sandbox_init_with_parameters(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sandbox_apply(struct OcerzVM *vm, OcerzCPU *cpu);
int ocerz_sys_sandbox_ms(struct OcerzVM *vm, OcerzCPU *cpu);

#define OCERZ_JB_MASK 80
#define OCERZ_JB_SAVEMASK 84
#define OCERZ_JB_ONSSTACK 88
#define OCERZ_JB_OCERZ_MAGIC 96
#define OCERZ_JB_OCERZ_LEVEL 104
#define OCERZ_JB_MAGIC 0x4a4d50427a65636full

#endif
